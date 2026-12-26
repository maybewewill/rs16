//! The plugins of the server, in every language.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    /// The id, or the file name of an AMX Mod X plugin.
    pub id: String,
    pub title: String,
    pub version: String,
    /// `python`, `rust`, `c++`, `go` or `amxx`.
    pub language: String,
    /// `running`, `paused`, `stopped` or `error`.
    pub status: String,
    /// The names of the cvars it made.
    pub cvars: Vec<String>,
}

impl FromLive for PluginInfo {
    fn from_live(value: LiveValue) -> Option<Self> {
        let mut all = Vec::<LiveValue>::from_live(value)?.into_iter();
        Some(Self {
            id: String::from_live(all.next()?)?,
            title: String::from_live(all.next()?)?,
            version: String::from_live(all.next()?)?,
            language: String::from_live(all.next()?)?,
            status: String::from_live(all.next()?)?,
            cvars: Vec::from_live(all.next()?)?,
        })
    }
}

/// Every plugin in the order they were loaded, those of AMX Mod X last.
pub fn plugins(host: &mut impl HostBridge) -> Answer<Vec<PluginInfo>> {
    ask(host, "plugins", &[])
}
