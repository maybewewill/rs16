//! Places on a map that know who is in them.

use cs_mod_api::LiveValue;

use super::call::{Args, Reply, with_func};
use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// The places of this module with one name: boxes and round ones.
///
/// ```ignore
/// const HEAL: Zone = Zone("heal");
/// // While the module is loaded:
/// HEAL.on_inside(host, 1.0, |host, player| { /* once a second */ })?;
/// // Later:
/// HEAL.add(host, [0.0, 0.0, 0.0], [128.0, 128.0, 96.0])?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Zone(pub &'static str);

impl Zone {
    pub fn on_enter<H: HostBridge, R: Into<Reply>>(
        self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<()> {
        let args = vec![self.0.into()];
        let func = move |host: &mut H, args: &mut Args| func(host, args.player()).into();
        with_func(host, "zone_enter", args, 1, func).map(|_| ())
    }

    /// Also when the player dies or leaves the server.
    pub fn on_leave<H: HostBridge, R: Into<Reply>>(
        self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<()> {
        let args = vec![self.0.into()];
        let func = move |host: &mut H, args: &mut Args| func(host, args.player()).into();
        with_func(host, "zone_leave", args, 1, func).map(|_| ())
    }

    /// Again and again for each player inside, the first time when they come.
    pub fn on_inside<H: HostBridge, R: Into<Reply>>(
        self,
        host: &mut H,
        every: f32,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<()> {
        let args = vec![self.0.into(), every.into()];
        let func = move |host: &mut H, args: &mut Args| func(host, args.player()).into();
        with_func(host, "zone_inside", args, 1, func).map(|_| ())
    }

    /// A box between two corners until the map ends; gives its number.
    pub fn add(self, host: &mut impl HostBridge, a: [f32; 3], b: [f32; 3]) -> Answer<i64> {
        ask(host, "zone_add", &[self.0.into(), a.into(), b.into()])
    }

    /// A round place. Up and down it has no end without `height`.
    pub fn add_round(
        self,
        host: &mut impl HostBridge,
        center: [f32; 3],
        radius: f32,
        height: Option<f32>,
    ) -> Answer<i64> {
        let args = [
            self.0.into(),
            center.into(),
            radius.into(),
            height.map_or(LiveValue::None, Into::into),
        ];
        ask(host, "zone_add_round", &args)
    }

    /// A round place grows or shrinks to this radius in this time, and moves to `center` if there
    /// is one. False when it is gone.
    pub fn resize(
        self,
        host: &mut impl HostBridge,
        place: i64,
        radius: f32,
        seconds: f32,
        center: Option<[f32; 3]>,
    ) -> Answer<bool> {
        let args = [
            self.0.into(),
            place.into(),
            radius.into(),
            seconds.into(),
            center.map_or(LiveValue::None, Into::into),
        ];
        ask(host, "zone_resize", &args)
    }

    pub fn remove(self, host: &mut impl HostBridge, place: i64) -> Answer<bool> {
        ask(host, "zone_remove", &[self.0.into(), place.into()])
    }

    pub fn has(self, host: &mut impl HostBridge, player: Player) -> Answer<bool> {
        ask(host, "zone_has", &[self.0.into(), player.into()])
    }

    pub fn players(self, host: &mut impl HostBridge) -> Answer<Vec<Player>> {
        ask(host, "zone_players", &[self.0.into()])
    }

    /// In `on_enter` and `on_leave`: when the player crossed the edge, in seconds of the server's
    /// time and exact to a thousandth, however fast they are. Elsewhere the time now.
    pub fn time(self, host: &mut impl HostBridge) -> Answer<f64> {
        let time: i64 = ask(host, "zone_time", &[self.0.into()])?;
        Ok(time as f64 / 1e6)
    }

    /// Draws the edges that are near the player, for nobody else.
    pub fn show(
        self,
        host: &mut impl HostBridge,
        player: Player,
        seconds: f32,
        color: [u8; 3],
    ) -> Answer<()> {
        let color = color.map(f32::from);
        let args = [self.0.into(), player.into(), seconds.into(), color.into()];
        ask(host, "zone_show", &args)
    }
}
