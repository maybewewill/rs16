//! A player looks from a place that flies along a curve.

use cs_mod_api::LiveValue;

use super::call::{Args, Reply, with_func};
use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// The view of a player on a way through the map.
///
/// ```ignore
/// const INTRO: Camera = Camera("intro");
/// // While the module is loaded:
/// INTRO.open(host)?;
/// // Later: eight seconds along a curve, with the eyes on one place.
/// let way = [[0.0, 0.0, 500.0], [800.0, 0.0, 400.0]];
/// INTRO.fly(host, player, &way, 8.0, Some([400.0, 0.0, 0.0].into()), false)?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Camera(pub &'static str);

impl Camera {
    pub fn open(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "camera_open", &[self.0.into()])
    }

    /// The way is over and the player has their own view again.
    pub fn on_end<H: HostBridge, R: Into<Reply>>(
        self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<()> {
        let func = move |host: &mut H, args: &mut Args| func(host, args.player()).into();
        with_func(host, "camera_end", vec![self.0.into()], 1, func).map(|_| ())
    }

    /// Along a curve through these places in this time; with one place it stays there. `look_at`
    /// is a place or an entity, without it the camera looks where it flies. False when a plugin
    /// was against it.
    pub fn fly(
        self,
        host: &mut impl HostBridge,
        player: Player,
        points: &[[f32; 3]],
        seconds: f32,
        look_at: Option<LiveValue>,
        again: bool,
    ) -> Answer<bool> {
        let points: Vec<LiveValue> = points.iter().map(|p| (*p).into()).collect();
        let args = [
            self.0.into(),
            player.into(),
            points.into(),
            seconds.into(),
            look_at.unwrap_or(LiveValue::None),
            again.into(),
        ];
        ask(host, "camera_fly", &args)
    }

    /// The player has their own view again. False when this camera did not fly.
    pub fn stop(self, host: &mut impl HostBridge, player: Player) -> Answer<bool> {
        ask(host, "camera_stop", &[self.0.into(), player.into()])
    }
}
