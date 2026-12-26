//! Texts on the screen that do not overwrite those of other plugins.

use cs_mod_api::LiveValue;

use super::{Answer, ask, or_none};
use crate::bridge::HostBridge;
use crate::player::Player;

/// A text with a name. The original client shows four at once; the server gives out the places.
///
/// ```ignore
/// const SCORE: Hud = Hud {
///     y: 0.1,
///     color: [0, 255, 0],
///     ..Hud::named("score")
/// };
/// SCORE.show(host, player, "3 : 1", 5.0)?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hud {
    pub name: &'static str,
    /// From 0 (left) to 1, or -1 for the middle.
    pub x: f32,
    /// From 0 (top) to 1, or -1 for the middle.
    pub y: f32,
    pub color: [u8; 3],
    /// Who gets a place when all four are taken: the higher one.
    pub priority: i64,
    /// `"flicker"`, or `"type"` for letter by letter with `fade_in` as the time of one letter.
    pub effect: &'static str,
    pub fade_in: f32,
    pub fade_out: f32,
}

impl Hud {
    /// White, in the middle.
    pub const fn named(name: &'static str) -> Self {
        Self {
            name,
            x: -1.0,
            y: -1.0,
            color: [255; 3],
            priority: 0,
            effect: "",
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }

    fn args(&self) -> Vec<LiveValue> {
        vec![
            self.name.into(),
            self.x.into(),
            self.y.into(),
            self.color.map(f32::from).into(),
            self.priority.into(),
            or_none(self.effect),
            self.fade_in.into(),
            self.fade_out.into(),
        ]
    }

    /// Shows the text to a player, or to all. It takes the place of the one before with this name.
    /// Without a time (0) it stays until `clear`. False while all four places have texts of higher
    /// priority; it comes when there is one.
    pub fn show(
        &self,
        host: &mut impl HostBridge,
        player: impl Into<Option<Player>>,
        text: &str,
        seconds: f32,
    ) -> Answer<bool> {
        let mut args = self.args();
        args.push(player.into().map_or(LiveValue::None, Into::into));
        args.push(text.into());
        args.push(if seconds > 0.0 {
            seconds.into()
        } else {
            LiveValue::None
        });
        ask(host, "hud_show", &args)
    }

    pub fn clear(
        &self,
        host: &mut impl HostBridge,
        player: impl Into<Option<Player>>,
    ) -> Answer<()> {
        let mut args = self.args();
        args.push(player.into().map_or(LiveValue::None, Into::into));
        ask(host, "hud_clear", &args)
    }
}
