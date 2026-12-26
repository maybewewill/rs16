//! What the server says about itself, and its maps.

use super::call::{Reply, with_func};
use super::{Answer, ask};
use crate::bridge::HostBridge;

/// A key of `serverinfo`, which everybody can ask the server for.
pub fn get(host: &mut impl HostBridge, key: &str) -> Answer<Option<String>> {
    ask(host, "server_info", &[key.into()])
}

/// Changes the cvar of this name, too, if there is one. An empty value takes the key out.
pub fn set(host: &mut impl HostBridge, key: &str, value: &str) -> Answer<()> {
    ask(host, "server_info_set", &[key.into(), value.into()])
}

/// A key of `localinfo`, which only the server and its plugins see. It lasts until the server ends.
pub fn local(host: &mut impl HostBridge, key: &str) -> Answer<Option<String>> {
    ask(host, "local_info", &[key.into()])
}

/// An empty value takes the key out.
pub fn set_local(host: &mut impl HostBridge, key: &str, value: &str) -> Answer<()> {
    ask(host, "local_info_set", &[key.into(), value.into()])
}

/// Whether the server has this map.
pub fn is_map_valid(host: &mut impl HostBridge, name: &str) -> Answer<bool> {
    ask(host, "map_valid", &[name.into()])
}

/// False in a game that a player hosts in its own client.
pub fn is_dedicated(host: &mut impl HostBridge) -> Answer<bool> {
    ask(host, "server_dedicated", &[])
}

/// What the list of servers shows as the game.
pub fn game_name(host: &mut impl HostBridge) -> Answer<String> {
    ask(host, "game_name", &[])
}

/// At most 63 bytes, until the module is unloaded. An empty name gives the game its own again.
pub fn set_game_name(host: &mut impl HostBridge, name: &str) -> Answer<()> {
    ask(host, "game_name_set", &[name.into()])
}

/// `func(host)` before this module is paused.
pub fn on_pause<H: HostBridge>(host: &mut H, func: impl FnMut(&mut H) + 'static) -> Answer<()> {
    hear(host, "on_pause", func)
}

/// `func(host)` when this module goes on after a pause.
pub fn on_unpause<H: HostBridge>(host: &mut H, func: impl FnMut(&mut H) + 'static) -> Answer<()> {
    hear(host, "on_unpause", func)
}

fn hear<H: HostBridge>(
    host: &mut H,
    name: &str,
    mut func: impl FnMut(&mut H) + 'static,
) -> Answer<()> {
    let call = move |host: &mut H, _: &mut _| {
        func(host);
        Reply::Nothing
    };
    with_func(host, name, Vec::new(), 0, call).map(drop)
}
