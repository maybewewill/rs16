//! What the server says about itself, and its maps.

use cs_proto48::query::GAME_NAME;

use super::*;

/// What fits into the column of the list of servers, and more.
const MAX_GAME_NAME: usize = 63;

/// The names that plugins give the game in the list of servers; the last one counts.
#[derive(Default)]
pub(in crate::server_host) struct GameName(Vec<(String, String)>);

impl GameName {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.0.retain(|(owner, _)| owner != mod_id);
    }

    /// An empty name takes the plugin's back.
    fn set(&mut self, mod_id: &str, name: String) {
        self.forget_mod(mod_id);
        if !name.is_empty() {
            self.0.push((mod_id.to_string(), name));
        }
    }

    pub fn current(&self) -> Option<String> {
        self.0.last().map(|(_, name)| name.clone())
    }
}

/// What every plugin may ask without a permission.
pub(super) const READS: &[Function] = &[
    ("server_dedicated", Permission::Cvars, Live, |c| {
        Ok(c.eng.is_dedicated().into())
    }),
    ("game_name", Permission::Cvars, Live, |c| {
        let named = c.classes(|classes| classes.game_name.current());
        Ok(named.unwrap_or_else(|| GAME_NAME.to_string()).into())
    }),
];

pub(super) fn is_read(name: &str) -> bool {
    READS.iter().any(|f| f.0 == name)
}

pub(super) const FUNCTIONS: &[Function] = &[
    ("game_name_set", Permission::Cvars, Load, |c| {
        let name = match c.arg(0) {
            LiveValue::None => String::new(),
            _ => c.text(0)?,
        };
        if name.len() > MAX_GAME_NAME || name.contains(char::is_control) {
            let why = format!("the name of the game has at most {MAX_GAME_NAME} bytes on one line");
            return Err(LiveError::value(why));
        }
        c.classes(|classes| classes.game_name.set(c.mod_id, name));
        Ok(LiveValue::None)
    }),
    ("server_info", Permission::Cvars, Live, |c| {
        let key = c.text(0)?;
        Ok(or_none(c.eng.server_info(&key)))
    }),
    ("server_info_set", Permission::Cvars, Load, |c| {
        let (key, value) = (c.text(0)?, c.text(1)?);
        let set = c.eng.set_server_info(&key, &value);
        c.touched.cvars = true;
        done(set)
    }),
    ("local_info", Permission::Cvars, Live, |c| {
        let key = c.text(0)?;
        Ok(or_none(c.eng.local_info(&key)))
    }),
    ("local_info_set", Permission::Cvars, Load, |c| {
        let (key, value) = (c.text(0)?, c.text(1)?);
        done(c.eng.set_local_info(&key, &value))
    }),
    ("map_valid", Permission::Cvars, Live, |c| {
        let name = c.text(0)?;
        Ok(c.eng.map_exists(&name).into())
    }),
];

fn or_none(value: Option<&str>) -> LiveValue {
    value.map_or(LiveValue::None, |v| v.to_string().into())
}

fn done(result: Result<(), &'static str>) -> Answer {
    result.map_err(|why| LiveError::value(why.trim_end()))?;
    Ok(LiveValue::None)
}
