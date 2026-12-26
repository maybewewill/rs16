//! Entities and traces.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask, decode, unreadable};
use crate::bridge::HostBridge;
use crate::player::Player;

/// One entity: the place in the server's table with a number that no other entity had there. When
/// the entity is gone every call is an error, also when the place has a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Entity(pub i64);

impl From<Entity> for LiveValue {
    fn from(x: Entity) -> Self {
        Self::Entity(x.0)
    }
}

impl From<Player> for LiveValue {
    fn from(x: Player) -> Self {
        Self::Entity(x.edict_index().into())
    }
}

impl From<Player> for Entity {
    fn from(x: Player) -> Self {
        Self(x.edict_index().into())
    }
}

pub(super) fn or_none(entity: Option<Entity>) -> LiveValue {
    entity.map_or(LiveValue::None, LiveValue::from)
}

impl Entity {
    /// A new entity of a class; `None` if another plugin forbids it, and while the module is loaded.
    pub fn create(host: &mut impl HostBridge, classname: &str) -> Answer<Option<Self>> {
        ask(host, "ent_create", &[classname.into()])
    }

    /// The entity that is at `index` now.
    pub fn at(host: &mut impl HostBridge, index: u16) -> Answer<Option<Self>> {
        ask(host, "ent_handle", &[i32::from(index).into()])
    }

    pub fn by_class(host: &mut impl HostBridge, classname: &str) -> Answer<Vec<Self>> {
        ask(host, "ents_by_class", &[classname.into()])
    }

    /// The entities within `radius` units, of one class or of all.
    pub fn in_sphere(
        host: &mut impl HostBridge,
        origin: [f32; 3],
        radius: f32,
        classname: Option<&str>,
    ) -> Answer<Vec<Self>> {
        let class = classname.map_or(LiveValue::None, LiveValue::from);
        ask(
            host,
            "ents_in_sphere",
            &[origin.into(), radius.into(), class],
        )
    }

    pub fn index(self) -> u16 {
        (self.0 & 0xffff) as u16
    }

    /// Whether it is still there.
    pub fn valid(self, host: &mut impl HostBridge) -> bool {
        ask(host, "ent_valid", &[self.into()]).unwrap_or(false)
    }

    /// A field by its name in the original's `entvars_t`: `health`, `velocity`, `iuser1`.
    pub fn get<T: FromLive>(self, host: &mut impl HostBridge, field: &str) -> Answer<T> {
        ask(host, "ent_get", &[self.into(), field.into()])
    }

    /// Sets a field. `model`, `viewmodel` and `weaponmodel` need a file that was precached.
    pub fn set(
        self,
        host: &mut impl HostBridge,
        field: &str,
        value: impl Into<LiveValue>,
    ) -> Answer<()> {
        ask(host, "ent_set", &[self.into(), field.into(), value.into()])
    }

    pub fn set_size(
        self,
        host: &mut impl HostBridge,
        mins: [f32; 3],
        maxs: [f32; 3],
    ) -> Answer<()> {
        ask(
            host,
            "ent_set_size",
            &[self.into(), mins.into(), maxs.into()],
        )
    }

    /// A key and value as in a map, before [`spawn`](Self::spawn).
    pub fn key_value(self, host: &mut impl HostBridge, key: &str, value: &str) -> Answer<()> {
        ask(
            host,
            "ent_key_value",
            &[self.into(), key.into(), value.into()],
        )
    }

    /// The entity goes when the plugin goes: when it is unloaded, loaded anew or stopped by an error.
    pub fn tie(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "ent_tie", &[self.into()])
    }

    /// The entity goes back in time with the game, see [`Rewind`](super::Rewind). What a plugin made
    /// stays as it is without this.
    pub fn goes_back(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "ent_goes_back", &[self.into()])
    }

    /// Lets the game start the entity; `false` if it did not want to live.
    pub fn spawn(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "ent_spawn", &[self.into()])
    }

    pub fn remove(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "ent_remove", &[self.into()])
    }
}

/// Sets the same fields of many entities with one call, which is much cheaper than one call for each
/// value: `set_entities(host, ["origin", "health"], [(e, [origin.into(), 100.0.into()])])`. Gives
/// back the entities that are not there any more.
pub fn set_entities<const N: usize>(
    host: &mut impl HostBridge,
    fields: [&str; N],
    rows: &[(Entity, [LiveValue; N])],
) -> Answer<Vec<Entity>> {
    let mut args = Vec::with_capacity(32 * (rows.len() + 1) * (N + 1));
    LiveValue::encode_list(N, &mut args);
    for field in fields {
        LiveValue::from(field).encode(&mut args);
    }
    LiveValue::encode_list(rows.len(), &mut args);
    for (entity, values) in rows {
        LiveValue::encode_list(N + 1, &mut args);
        LiveValue::from(*entity).encode(&mut args);
        values.iter().for_each(|value| value.encode(&mut args));
    }
    let gone = decode(&host.live_bytes("ents_set", &args)?)?;
    Vec::from_live(gone).ok_or_else(unreadable)
}

/// What a trace goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ignore {
    #[default]
    Nothing,
    /// Players and everything else that is no brush.
    Monsters,
    /// Like the flight of a missile, with a larger box for monsters.
    Missile,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trace {
    /// How far it came: 1 is the whole way.
    pub fraction: f32,
    pub end: [f32; 3],
    pub normal: [f32; 3],
    /// What was hit; the world is entity 0.
    pub entity: Option<Entity>,
    pub hitgroup: i32,
    pub all_solid: bool,
    pub start_solid: bool,
}

impl Trace {
    fn from_values(mut next: impl FnMut() -> Option<LiveValue>) -> Option<Self> {
        Some(Self {
            fraction: f32::from_live(next()?)?,
            end: FromLive::from_live(next()?)?,
            normal: FromLive::from_live(next()?)?,
            entity: FromLive::from_live(next()?)?,
            hitgroup: i32::from_live(next()?)?,
            all_solid: bool::from_live(next()?)?,
            start_solid: bool::from_live(next()?)?,
        })
    }

    /// The same from the bytes at once: a plugin may ask for hundreds of them in a frame.
    fn read(bytes: &mut &[u8]) -> Option<Self> {
        fn take<const N: usize>(bytes: &mut &[u8], tag: u8) -> Option<[u8; N]> {
            let (head, rest) = bytes.split_first()?;
            let (value, rest) = rest.split_first_chunk().filter(|_| *head == tag)?;
            *bytes = rest;
            Some(*value)
        }
        fn vec3(bytes: &mut &[u8]) -> Option<[f32; 3]> {
            let [a, b, c, d, e, f, g, h, i, j, k, l] = take(bytes, 4)?;
            Some([[a, b, c, d], [e, f, g, h], [i, j, k, l]].map(f32::from_le_bytes))
        }
        let number = |bytes: &mut &[u8]| take(bytes, 1).map(i64::from_le_bytes);
        LiveValue::decode_list(bytes).filter(|len| *len == 7)?;
        Some(Self {
            fraction: f32::from_le_bytes(take(bytes, 2)?),
            end: vec3(bytes)?,
            normal: vec3(bytes)?,
            entity: match take(bytes, 6) {
                Some(entity) => Some(Entity(i64::from_le_bytes(entity))),
                None => take::<0>(bytes, 0).map(|_| None)?,
            },
            hitgroup: number(bytes)? as i32,
            all_solid: number(bytes)? != 0,
            start_solid: number(bytes)? != 0,
        })
    }
}

impl FromLive for Trace {
    fn from_live(value: LiveValue) -> Option<Self> {
        let mut all = Vec::<LiveValue>::from_live(value)?.into_iter();
        Self::from_values(|| all.next())
    }
}

/// A line from `start` to `end`, past the entity `skip`.
pub fn trace_line(
    host: &mut impl HostBridge,
    start: [f32; 3],
    end: [f32; 3],
    ignore: Ignore,
    skip: Option<Entity>,
) -> Answer<Trace> {
    let ignore = LiveValue::Int(ignore as i64);
    let args = [start.into(), end.into(), ignore, or_none(skip)];
    ask(host, "trace_line", &args)
}

/// In the hook `bullet`: the bullet does not hit, it goes on from another place in this direction with
/// the distance it has left. The hook comes again for what it hits there, 8 times at most.
pub fn redirect_bullet(
    host: &mut impl HostBridge,
    start: [f32; 3],
    direction: [f32; 3],
) -> Answer<()> {
    ask(host, "redirect_bullet", &[start.into(), direction.into()])
}

/// Many lines from start to end with one call, which is much cheaper than one call for each.
pub fn trace_lines(
    host: &mut impl HostBridge,
    lines: &[([f32; 3], [f32; 3])],
    ignore: Ignore,
    skip: Option<Entity>,
) -> Answer<Vec<Trace>> {
    let mut args = Vec::with_capacity(32 * (lines.len() + 1));
    LiveValue::encode_list(lines.len(), &mut args);
    for (start, end) in lines {
        LiveValue::encode_list(2, &mut args);
        LiveValue::encode_vec3(*start, &mut args);
        LiveValue::encode_vec3(*end, &mut args);
    }
    LiveValue::Int(ignore as i64).encode(&mut args);
    or_none(skip).encode(&mut args);
    let answer = host.live_bytes("trace_lines", &args)?;
    let mut bytes = &answer[..];
    let mut read = || {
        let len = LiveValue::decode_list(&mut bytes)?;
        let mut hits = Vec::with_capacity(len);
        for _ in 0..len {
            hits.push(Trace::read(&mut bytes)?);
        }
        Some(hits)
    };
    read().ok_or_else(unreadable)
}

/// What is in each of these places, as the numbers `CONTENTS_*`: -1 is air, -2 solid, -3 water, -4
/// slime, -5 lava, -6 the sky.
pub fn contents_at(host: &mut impl HostBridge, places: &[[f32; 3]]) -> Answer<Vec<i32>> {
    let mut args = Vec::with_capacity(16 * (places.len() + 1));
    LiveValue::encode_list(places.len(), &mut args);
    for place in places {
        LiveValue::encode_vec3(*place, &mut args);
    }
    let kinds = decode(&host.live_bytes("contents_at", &args)?)?;
    Vec::from_live(kinds).ok_or_else(unreadable)
}

/// The same with a box: `hull` 0 is a point, 1 a standing player, 2 a large monster, 3 a crouched
/// player.
pub fn trace_hull(
    host: &mut impl HostBridge,
    start: [f32; 3],
    end: [f32; 3],
    hull: u8,
    ignore: Ignore,
    skip: Option<Entity>,
) -> Answer<Trace> {
    let ignore = LiveValue::Int(ignore as i64);
    let args = [start.into(), end.into(), hull.into(), ignore, or_none(skip)];
    ask(host, "trace_hull", &args)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::MockHostBridge;

    #[test]
    fn a_plugin_can_be_tested_without_a_server() {
        let mut host = MockHostBridge::default();
        let answer = Ok(LiveValue::Entity(5 << 16 | 40));
        host.live_answers.insert("ent_create".to_string(), answer);
        let e = Entity::create(&mut host, "info_target").unwrap().unwrap();
        assert_eq!(e.index(), 40);
        e.set(&mut host, "origin", [1.0, 2.0, 3.0]).unwrap();
        assert_eq!(e.get(&mut host, "origin"), Ok([1.0, 2.0, 3.0]));
        assert!(e.get::<f32>(&mut host, "origin").is_err());
        assert_eq!(host.live_calls[0].0, "ent_create");

        let why = "the entity 40 is not there any more".to_string();
        host.live_answers
            .insert("ent_remove".to_string(), Err(why.clone()));
        assert_eq!(e.remove(&mut host), Err(why));
    }

    #[test]
    fn a_trace_is_read_from_its_list() {
        let all = [
            LiveValue::Float(0.5),
            LiveValue::Vec3([1.0; 3]),
            LiveValue::Vec3([0.0, 0.0, 1.0]),
            LiveValue::None,
            LiveValue::Int(2),
            LiveValue::Int(0),
            LiveValue::Int(1),
        ];
        let t = Trace::from_live(LiveValue::List(all.to_vec())).unwrap();
        assert_eq!((t.fraction, t.entity, t.hitgroup), (0.5, None, 2));
        assert!(!t.all_solid && t.start_solid);
        assert_eq!(Trace::from_live(LiveValue::List(all[1..].to_vec())), None);

        let mut host = MockHostBridge::default();
        let two = LiveValue::List(vec![LiveValue::List(all.to_vec()); 2]);
        host.live_answers.insert("trace_lines".to_string(), Ok(two));
        let lines = [([1.0; 3], [2.0; 3]), ([3.0; 3], [4.0; 3])];
        let hits = trace_lines(&mut host, &lines, Ignore::Monsters, None).unwrap();
        assert_eq!(hits, [t, t]);
        let line = LiveValue::List(vec![[3.0; 3].into(), [4.0; 3].into()]);
        let [LiveValue::List(sent), LiveValue::Int(1), LiveValue::None] = &host.live_calls[0].1[..]
        else {
            panic!("{:?}", host.live_calls);
        };
        assert_eq!(sent[1], line);
    }

    #[test]
    fn a_row_is_an_entity_and_its_values() {
        let mut host = MockHostBridge::default();
        let gone = LiveValue::List(vec![LiveValue::Entity(5)]);
        host.live_answers.insert("ents_set".to_string(), Ok(gone));
        let rows = [(Entity(4), [[1.0; 3].into(), 2.into()])];
        let gone = set_entities(&mut host, ["origin", "solid"], &rows);
        assert_eq!(gone, Ok(vec![Entity(5)]));
        let row = vec![Entity(4).into(), [1.0; 3].into(), 2.into()];
        let sent = [
            vec!["origin".into(), "solid".into()].into(),
            vec![LiveValue::List(row)].into(),
        ];
        assert_eq!(host.live_calls[0].1, sent);
    }
}
