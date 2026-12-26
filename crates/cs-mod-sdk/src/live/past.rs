//! The last seconds of the game.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// Sends the whole server back in time, or shows one player the last seconds through other eyes.
/// The server keeps the past from [`Rewind::keep`] on.
///
/// ```ignore
/// Rewind::keep(host, 30.0)?; // while the module is loaded
/// Rewind::back(host, 6.0, 2.0)?; // six seconds, twice as fast
/// ```
pub struct Rewind;

impl Rewind {
    /// How many seconds the server keeps for this module, at most 60; 0 for none any more.
    pub fn keep(host: &mut impl HostBridge, seconds: f32) -> Answer<()> {
        ask(host, "past_keep", &[seconds.into()])
    }

    /// How many seconds the game could go back now.
    pub fn kept(host: &mut impl HostBridge) -> Answer<f32> {
        ask(host, "past_kept", &[])
    }

    /// Everybody sees the game run backwards, `speed` seconds in each, then it goes on from there.
    /// The answer is how far it goes back, which may be half a second more, or none when it
    /// cannot.
    pub fn back(host: &mut impl HostBridge, seconds: f32, speed: f32) -> Answer<Option<f32>> {
        ask(host, "past_back", &[seconds.into(), speed.into()])
    }

    /// The seconds that are left on the way back; none when the game runs forwards.
    pub fn left(host: &mut impl HostBridge) -> Answer<Option<f32>> {
        ask(host, "past_left", &[])
    }

    /// The way back ends here, and the game goes on.
    pub fn stop(host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "past_stop", &[])
    }

    /// Shows `player`, who should be dead or a spectator, `seconds` of the past that began `ago`
    /// seconds before now through the eyes of `through`. Attack and jump end it.
    pub fn watch(
        host: &mut impl HostBridge,
        player: Player,
        through: Player,
        seconds: f32,
        ago: f32,
        speed: f32,
    ) -> Answer<bool> {
        let times = [seconds, ago, speed].map(LiveValue::from);
        let mut args = vec![player.into(), through.into()];
        args.extend(times);
        ask(host, "past_watch", &args)
    }

    /// The seconds that `player` will still see of the past; none for one who sees the present.
    pub fn watching(host: &mut impl HostBridge, player: Player) -> Answer<Option<f32>> {
        ask(host, "past_watching", &[player.into()])
    }

    /// `player` sees the present again.
    pub fn unwatch(host: &mut impl HostBridge, player: Player) -> Answer<bool> {
        ask(host, "past_unwatch", &[player.into()])
    }
}
