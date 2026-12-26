//! What a hook is about, field by field: in `RunUsercmd` the command of the player, in
//! `UpdateClientData` what a client is told of its own player, in `AddToFullPack` what it is told of
//! an entity. The guide has the names.
//!
//! The command can be changed in the hook before, the others in the hook after. The server refuses
//! what the original client could not draw.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;

pub fn get<T: FromLive>(host: &mut impl HostBridge, name: &str) -> Answer<T> {
    ask(host, "field_get", &[name.into()])
}

/// A model can be given by its name.
pub fn set(host: &mut impl HostBridge, name: &str, value: impl Into<LiveValue>) -> Answer<()> {
    ask(host, "field_set", &[name.into(), value.into()])
}
