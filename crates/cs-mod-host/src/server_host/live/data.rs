//! What plugins keep about players: values with names, by the id of the player.

use std::collections::BTreeMap;

use cs_mod_api::Permission::Storage;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("data_open", Storage, Load, |c| c.data_open()),
    ("data_get", Storage, Live, |c| c.data_get()),
    ("data_set", Storage, Live, |c| c.data_set()),
    ("data_add", Storage, Live, |c| c.data_add()),
    ("data_saved", Storage, Live, |c| c.data_saved()),
];

const MAX_FIELDS: usize = 64;

/// The fields of one store with their defaults, which also give the types.
type Fields = BTreeMap<String, LiveValue>;

#[derive(Default)]
pub(in crate::server_host) struct Data {
    /// By the plugin that declared them and the start of the storage keys.
    fields: BTreeMap<(String, String), Fields>,
    /// The values of those without an id, by their slot and the number of their connection.
    guests: BTreeMap<(u8, i32), BTreeMap<String, String>>,
    /// Under which id the values of a player are, by their slot, with the number of their
    /// connection.
    records: BTreeMap<u8, (i32, String)>,
}

/// Where the names of those are who share their id with somebody.
const SAME_ID: &str = "same-id";

impl Data {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.fields.retain(|(owner, _), _| owner != mod_id);
    }

    pub fn client_left(&mut self, slot: u8) {
        self.guests.retain(|(of, _), _| *of != slot);
        self.records.remove(&slot);
    }

    pub fn open(&mut self, mod_id: &str, store: &str, new: Fields) -> Result<(), String> {
        for (name, default) in &new {
            let all = self.fields.iter().filter(|((_, of), _)| of == store);
            for ((owner, _), fields) in all {
                if fields.get(name).is_some_and(|old| !same_kind(old, default)) {
                    return Err(format!(
                        "`{name}` is {} in the plugin `{owner}`",
                        kind(&fields[name])
                    ));
                }
            }
        }
        let key = (mod_id.to_string(), store.to_string());
        let fields = self.fields.entry(key).or_default();
        fields.extend(new);
        Ok(())
    }

    pub fn default(&self, mod_id: &str, store: &str, field: &str) -> Result<LiveValue, String> {
        let key = (mod_id.to_string(), store.to_string());
        let Some(fields) = self.fields.get(&key) else {
            return Err(
                "this data has no fields yet: declare them while the plugin is loaded, \
                        with their defaults"
                    .to_string(),
            );
        };
        fields.get(field).cloned().ok_or_else(|| {
            let names: Vec<&str> = fields.keys().map(String::as_str).collect();
            format!("there is no field `{field}`, only {}", names.join(", "))
        })
    }
}

fn kind(value: &LiveValue) -> &'static str {
    match value {
        LiveValue::Int(_) => "a whole number",
        LiveValue::Float(_) => "a number",
        _ => "a text",
    }
}

fn same_kind(a: &LiveValue, b: &LiveValue) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// `value` as the kind of `default`; a whole number is a number, too.
fn fit(value: &LiveValue, default: &LiveValue) -> Option<LiveValue> {
    match (value, default) {
        (LiveValue::Int(x), LiveValue::Float(_)) => Some(LiveValue::Float(*x as f32)),
        (LiveValue::Float(x), _) if !x.is_finite() => None,
        (LiveValue::Text(x), _) if x.len() > 255 => None,
        _ => same_kind(value, default).then(|| value.clone()),
    }
}

fn to_text(value: &LiveValue) -> String {
    match value {
        LiveValue::Int(x) => x.to_string(),
        LiveValue::Float(x) => x.to_string(),
        LiveValue::Text(x) => x.clone(),
        _ => String::new(),
    }
}

/// What was stored as another kind, by an older version of the plugin, is not read.
fn from_text(text: &str, default: &LiveValue) -> Option<LiveValue> {
    match default {
        LiveValue::Int(_) => text.parse().ok().map(LiveValue::Int),
        LiveValue::Float(_) => {
            let x = text.parse().ok().filter(|x: &f32| x.is_finite());
            x.map(LiveValue::Float)
        }
        _ => Some(LiveValue::Text(text.to_string())),
    }
}

/// `STEAM_0:1:23` and `VALVE_0:1:23`: ids of one player. Bots, everybody on a LAN server and the
/// player at this machine have others.
fn is_player_id(id: &str) -> bool {
    let number = id.strip_prefix("STEAM_").or(id.strip_prefix("VALVE_"));
    number.is_some_and(|rest| {
        let mut parts = rest.split(':');
        let number = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
        parts.by_ref().take(3).filter(|x| number(x)).count() == 3 && parts.next().is_none()
    })
}

/// A player comes into the game. The server makes ids from the addresses of the players, so all
/// behind one address have the same one. The first of them has the values of that id. Who comes
/// while the first is there has values of their own, and finds them by their name from then on.
pub(in crate::server_host) fn joined(core: &mut ServerModHostCore, eng: &EngineApi<'_>, slot: u8) {
    let (id, connection) = (eng.client_auth_id(slot), eng.client_userid(slot));
    let records = &core.classes.data.records;
    if !is_player_id(id) || records.get(&slot).is_some_and(|(of, _)| *of == connection) {
        return;
    }
    let taken = |record: &str| {
        let mut others = records.iter().filter(|(of, _)| **of != slot);
        others.any(|(_, (_, other))| other == record)
    };
    let name = eng.client_key(slot, "name").unwrap_or_default();
    let mut record = format!("{id}#{:08x}", hash(name));
    let known = core.storage.load(&same_id(&record)).is_some();
    if !known && !taken(id) {
        record = id.to_string();
    } else if !known {
        while taken(&record) {
            record.push('+');
        }
        info!(
            "{name} has the same address as another player on the server: what plugins keep about \
             them is under their name"
        );
        if let Err(why) = core.storage.save(&same_id(&record), name) {
            warn!("the name is not saved: {why}");
        }
    }
    let records = &mut core.classes.data.records;
    records.insert(slot, (connection, record));
}

fn same_id(record: &str) -> String {
    format!("shared:{SAME_ID}:{record}")
}

/// FNV-1a: the same with every version of the server.
pub(super) fn hash(name: &str) -> u32 {
    let step = |hash: u32, byte: u8| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    name.bytes().fold(0x811c_9dc5, step)
}

/// The start of the storage keys: of the plugin's own values, or of those with a name, which every
/// plugin can open.
pub(super) fn store(mod_id: &str, name: &LiveValue) -> Result<String, String> {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b);
    match name {
        LiveValue::None => Ok(format!("players:{mod_id}:")),
        LiveValue::Text(name)
            if (1..=32).contains(&name.len()) && name.bytes().all(plain) && name != SAME_ID =>
        {
            Ok(format!("shared:{name}:"))
        }
        _ => Err("the name must have 1 to 32 small letters, digits, `_` and `-`".to_string()),
    }
}

/// Who a value belongs to, and which one it is.
pub(super) struct Place {
    slot: u8,
    connection: i32,
    /// The id, when the value is saved.
    id: Option<String>,
    store: String,
    field: String,
    default: LiveValue,
}

impl Place {
    pub fn find(
        core: &ServerModHostCore,
        eng: &EngineApi<'_>,
        mod_id: &str,
        store: &str,
        slot: u8,
        field: &str,
    ) -> Result<Self, String> {
        let default = core.classes.data.default(mod_id, store, field)?;
        Ok(Self::of(core, eng, store, slot, field, default))
    }

    /// Of a value that nobody has to declare.
    pub fn of(
        core: &ServerModHostCore,
        eng: &EngineApi<'_>,
        store: &str,
        slot: u8,
        field: &str,
        default: LiveValue,
    ) -> Self {
        let data = &core.classes.data;
        let (id, connection) = (eng.client_auth_id(slot), eng.client_userid(slot));
        let record = data.records.get(&slot).filter(|(of, _)| *of == connection);
        let id = record.map_or(id, |(_, record)| record);
        Self {
            slot,
            connection,
            id: (record.is_some() || is_player_id(id)).then(|| id.to_string()),
            store: store.to_string(),
            field: field.to_string(),
            default,
        }
    }

    fn key(&self) -> String {
        let who = self.id.as_deref().unwrap_or("");
        format!("{}{who} {}", self.store, self.field)
    }

    pub fn read(&self, core: &ServerModHostCore) -> LiveValue {
        let text = match self.id {
            Some(_) => core.storage.load(&self.key()),
            None => {
                let guests = &core.classes.data.guests;
                let of_guest = guests.get(&(self.slot, self.connection));
                of_guest.and_then(|all| all.get(&self.key()).cloned())
            }
        };
        text.and_then(|text| from_text(&text, &self.default))
            .unwrap_or_else(|| self.default.clone())
    }

    pub fn write(
        &self,
        core: &mut ServerModHostCore,
        eng: &EngineApi<'_>,
        value: &LiveValue,
    ) -> Result<(), String> {
        let (key, text) = (self.key(), to_text(value));
        if self.id.is_some() {
            return core.storage.save(&key, &text);
        }
        let guests = &mut core.classes.data.guests;
        let guest = (self.slot, self.connection);
        let new = !guests.contains_key(&guest);
        guests.entry(guest).or_default().insert(key, text);
        if new && eng.client_auth_id(self.slot) != cs_engine::bans::BOT_AUTH_ID {
            info!(
                "the player in slot {} has no id of their own (a LAN server, or this machine): \
                 what plugins keep about them ends when they leave",
                self.slot + 1
            );
        }
        Ok(())
    }
}

impl Call<'_, '_> {
    fn store(&self, at: usize) -> Result<String, LiveError> {
        store(self.mod_id, self.arg(at)).map_err(LiveError::value)
    }

    /// `store, field, default, field, default, ...`
    fn data_open(&mut self) -> Answer {
        let store = self.store(0)?;
        let mut fields = Fields::new();
        for at in (1..self.args.len()).step_by(2) {
            let name = self.text(at)?;
            let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
            if name.is_empty() || name.len() > 32 || !name.bytes().all(plain) {
                return Err(self.wrong(at, "a field name of 1 to 32 letters, digits and `_`"));
            }
            let default = self.arg(at + 1);
            let good = matches!(
                default,
                LiveValue::Int(_) | LiveValue::Float(_) | LiveValue::Text(_)
            );
            let Some(default) = fit(default, default).filter(|_| good) else {
                return Err(LiveError::value(format!(
                    "the default of `{name}` must be a number, a text of at most 255 bytes, or \
                     yes or no"
                )));
            };
            fields.insert(name, default);
        }
        if fields.is_empty() || fields.len() > MAX_FIELDS {
            return Err(LiveError::value(format!(
                "this needs 1 to {MAX_FIELDS} fields with their defaults"
            )));
        }
        self.classes(|c| c.data.open(self.mod_id, &store, fields))
            .map_err(LiveError::value)?;
        Ok(LiveValue::None)
    }

    /// `store, player, field`
    fn data_place(&self) -> Result<Place, LiveError> {
        let (store, slot, field) = (self.store(0)?, self.player(1)?, self.text(2)?);
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        Place::find(&core, self.eng, self.mod_id, &store, slot, &field).map_err(LiveError::value)
    }

    fn data_read(&self, place: &Place) -> LiveValue {
        place.read(&self.core.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn data_write(&self, place: &Place, value: &LiveValue) -> Result<(), LiveError> {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let done = place.write(&mut core, self.eng, value);
        done.map_err(LiveError::value)
    }

    fn data_get(&mut self) -> Answer {
        let place = self.data_place()?;
        Ok(self.data_read(&place))
    }

    /// `store, player, field, value`
    fn data_set(&mut self) -> Answer {
        let place = self.data_place()?;
        let Some(value) = fit(self.arg(3), &place.default) else {
            return Err(LiveError::value(format!(
                "`{}` must be {}",
                place.field,
                match &place.default {
                    LiveValue::Text(_) => "a text of at most 255 bytes",
                    default => kind(default),
                }
            )));
        };
        self.data_write(&place, &value)?;
        Ok(LiveValue::None)
    }

    /// `store, player, field, amount`: adds and gives the new value.
    fn data_add(&mut self) -> Answer {
        let place = self.data_place()?;
        let old = self.data_read(&place);
        let sum = match (&old, fit(self.arg(3), &place.default)) {
            (LiveValue::Int(x), Some(LiveValue::Int(y))) => LiveValue::Int(x.saturating_add(y)),
            (LiveValue::Float(x), Some(LiveValue::Float(y))) => {
                LiveValue::Float((x + y).clamp(f32::MIN, f32::MAX))
            }
            (LiveValue::Text(_), _) => {
                let why = format!("`{}` is a text: there is nothing to add", place.field);
                return Err(LiveError::value(why));
            }
            _ => return Err(self.wrong(3, kind(&place.default))),
        };
        self.data_write(&place, &sum)?;
        Ok(sum)
    }

    /// `store, player`: whether the values are there when the player comes again.
    fn data_saved(&mut self) -> Answer {
        self.store(0)?;
        let slot = self.player(1)?;
        Ok(is_player_id(self.eng.client_auth_id(slot)).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ids_of_one_player_are_ids() {
        for good in ["STEAM_0:1:23", "VALVE_0:0:4000000000"] {
            assert!(is_player_id(good), "{good}");
        }
        for other in [
            "",
            "BOT",
            "STEAM_ID_LAN",
            "VALVE_ID_LOOPBACK",
            "STEAM_0:1:",
            "STEAM_0:1",
            "STEAM_0:1:2:3",
            "STEAM_0:1:2 x",
        ] {
            assert!(!is_player_id(other), "{other}");
        }
    }

    #[test]
    fn values_go_through_text() {
        for value in [
            LiveValue::Int(i64::MIN),
            LiveValue::Float(0.1),
            LiveValue::Text("a \"b\"\n".to_string()),
        ] {
            assert_eq!(from_text(&to_text(&value), &value), Some(value));
        }
        assert_eq!(from_text("red", &LiveValue::Int(3)), None);
        assert_eq!(from_text("NaN", &LiveValue::Float(3.0)), None);
    }
}
