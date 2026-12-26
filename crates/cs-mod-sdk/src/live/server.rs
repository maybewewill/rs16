//! What the server says about itself, and its maps.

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
