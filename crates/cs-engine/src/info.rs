//! `serverinfo` and `localinfo`: what the console commands, the game and plugins set there.

use std::collections::BTreeMap;

use cs_cvar::{CVarFlags, CVarRegistry};

use crate::game::EngineApi;

/// Together at most this many bytes when plugins set them (`MAX_SERVERINFO_STRING`,
/// `MAX_LOCALINFO_STRING`).
const MAX_SERVER_INFO: usize = 512;
const MAX_LOCAL_INFO: usize = 32768;

/// The keys are lower case.
#[derive(Debug, Default)]
pub(crate) struct InfoSettings {
    pub game_dir: String,
    /// A server in the process of a player's game. It runs `lservercfgfile` again on every map.
    pub listen: bool,
    pub server: BTreeMap<String, String>,
    pub local: BTreeMap<String, String>,
}

fn put(map: &mut BTreeMap<String, String>, key: String, value: &str) {
    if value.is_empty() {
        map.remove(&key);
    } else {
        map.insert(key, value.to_string());
    }
}

fn fits(map: &BTreeMap<String, String>, key: &str, value: &str, max: usize) -> bool {
    let others = map.iter().filter(|(k, _)| !k.eq_ignore_ascii_case(key));
    let used: usize = others.map(|(k, v)| k.len() + v.len() + 2).sum();
    used + key.len() + value.len() + 2 <= max
}

fn invalid(text: &str) -> bool {
    text.contains(['\\', '"'])
}

/// Keys and values of the original are shorter than this (`Info_SetValueForStarKey`, hw.dll
/// `0x101d5671`).
const MAX_PAIR: usize = 128;

/// Whether a plugin may put this pair into an info string: what the original refuses, and what
/// would break the lines and lists that others make of it.
pub(crate) fn check_pair(key: &str, value: &str) -> Result<(), &'static str> {
    let broken = |t: &str| invalid(t) || t.contains("..") || t.contains(char::is_control);
    if key.starts_with('*') {
        Err("a key with a * belongs to the server")
    } else if key.is_empty() || key.len() >= MAX_PAIR || value.len() >= MAX_PAIR {
        Err("a key has 1 to 127 bytes, a value at most 127")
    } else if broken(key) || broken(value) {
        Err("no key or value has a quote, a backslash, two dots in a row or a control character")
    } else {
        Ok(())
    }
}

impl InfoSettings {
    /// `SV_Serverinfo_f` (hw.dll `0x1020e220`); the error is what the console says. An empty value
    /// takes the key out. Whether there is a cvar of this name, which is to change, too.
    pub fn set_server(
        &mut self,
        cvars: &CVarRegistry,
        key: &str,
        value: &str,
    ) -> Result<bool, &'static str> {
        if key.starts_with('*') {
            return Err("Star variables cannot be changed.\n");
        }
        if key.is_empty() || invalid(key) || invalid(value) {
            return Err("Can't set serverinfo key with invalid characters.\n");
        }
        let key = key.to_ascii_lowercase();
        let cvar = cvars.get(&key);
        if cvar.is_some_and(|c| c.flags.contains(CVarFlags::PROTECTED)) {
            return Err("Protected variables cannot be changed via serverinfo.\n");
        }
        put(&mut self.server, key, value);
        Ok(cvar.is_some())
    }

    /// `SV_Localinfo_f` (hw.dll `0x1020bfa0`).
    pub fn set_local(&mut self, key: &str, value: &str) -> Result<(), &'static str> {
        if key.starts_with('*') {
            return Err("Star variables cannot be changed.\n");
        }
        put(&mut self.local, key.to_ascii_lowercase(), value);
        Ok(())
    }
}

fn text(map: &BTreeMap<String, String>) -> String {
    map.iter().map(|(k, v)| format!("\\{k}\\{v}")).collect()
}

/// For plugins.
impl EngineApi<'_> {
    /// `GET_INFOKEYBUFFER` of the world: the whole info string of the server.
    pub fn server_info_text(&self) -> String {
        let info = self.info.as_ref();
        info.map_or_else(String::new, |i| {
            format!("\\*gamedir\\{}{}", i.game_dir, text(&i.server))
        })
    }

    /// `GET_INFOKEYBUFFER` of nobody: all of `localinfo`.
    pub fn local_info_text(&self) -> String {
        self.info
            .as_ref()
            .map_or_else(String::new, |i| text(&i.local))
    }

    /// Whether the server runs by itself, not in the game of one of its players.
    pub fn is_dedicated(&self) -> bool {
        self.info.as_ref().is_none_or(|info| !info.listen)
    }

    pub fn server_info(&self, key: &str) -> Option<&str> {
        let info = self.info.as_ref()?;
        info.server
            .get(&key.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// As the console command `serverinfo`; the error is what that would print.
    pub fn set_server_info(&mut self, key: &str, value: &str) -> Result<(), &'static str> {
        let Some(info) = &mut self.info else {
            return Ok(());
        };
        check_pair(key, value)?;
        // `*gamedir` is in it, too, and a zero ends it.
        let most = MAX_SERVER_INFO - "\\*gamedir\\".len() - info.game_dir.len() - 1;
        if !fits(&info.server, key, value, most) {
            return Err("the server info is full");
        }
        if info.set_server(self.cvars, key, value)? {
            self.set_cvar(key, value);
        }
        Ok(())
    }

    pub fn local_info(&self, key: &str) -> Option<&str> {
        let info = self.info.as_ref()?;
        info.local
            .get(&key.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// As the console command `localinfo`; the error is what that would print.
    pub fn set_local_info(&mut self, key: &str, value: &str) -> Result<(), &'static str> {
        let Some(info) = &mut self.info else {
            return Ok(());
        };
        check_pair(key, value)?;
        if !fits(&info.local, key, value, MAX_LOCAL_INFO) {
            return Err("the local info is full");
        }
        info.set_local(key, value)
    }

    /// Whether the server has the map `name`.
    pub fn map_exists(&self, name: &str) -> bool {
        crate::console::valid_map_name(name) && self.has_file(&format!("maps/{name}.bsp"))
    }
}
