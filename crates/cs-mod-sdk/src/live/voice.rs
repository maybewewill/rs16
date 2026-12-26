//! Who hears whose voice, past the rules of the game (`sv_alltalk`, teams, the dead). What a player
//! muted with its own client stays muted. It counts from the next look of the game on, every 0.3
//! seconds.

use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

pub const NORMAL: u8 = 0;
/// Nobody hears the player.
pub const MUTED: u8 = 1;
/// Everybody hears the player.
pub const ALL: u8 = 2;
/// The player hears everybody.
pub const LISTEN_ALL: u8 = 4;

pub fn flags(host: &mut impl HostBridge, player: Player) -> Answer<i32> {
    ask(host, "voice_get", &[player.into()])
}

/// A sum of the flags of this module.
pub fn set_flags(host: &mut impl HostBridge, player: Player, flags: u8) -> Answer<()> {
    ask(host, "voice_set", &[player.into(), flags.into()])
}

/// For these two, before the flags. `None`: as the rules say.
pub fn let_hear(
    host: &mut impl HostBridge,
    listener: Player,
    talker: Player,
    yes: Option<bool>,
) -> Answer<()> {
    let yes = yes.map_or(cs_mod_api::LiveValue::None, Into::into);
    ask(
        host,
        "voice_let_hear",
        &[listener.into(), talker.into(), yes],
    )
}
