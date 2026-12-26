//! The menu a player looks at, whoever shows it (permission `menus`).

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenMenu {
    /// The id of the plugin that shows it, the file name of an AMX Mod X plugin, or `None` for a
    /// menu of the game.
    pub plugin: Option<String>,
    /// Of a menu of the game it is `team`, `class`, `buy`, `buy_pistol`, `buy_shotgun`, `buy_smg`,
    /// `buy_rifle`, `buy_machinegun`, `buy_item`, `buy_window`, `radio1`, `radio2` or `radio3`.
    pub title: String,
    pub page: i32,
}

impl FromLive for OpenMenu {
    fn from_live(value: LiveValue) -> Option<Self> {
        let all = Vec::<LiveValue>::from_live(value)?;
        let [plugin, title, page] = <[_; 3]>::try_from(all).ok()?;
        Some(Self {
            plugin: FromLive::from_live(plugin)?,
            title: FromLive::from_live(title)?,
            page: FromLive::from_live(page)?,
        })
    }
}

impl Player {
    /// One that is shown for some seconds counts until a key is pressed.
    pub fn open_menu(self, host: &mut impl HostBridge) -> Answer<Option<OpenMenu>> {
        ask(host, "player_open_menu", &[self.into()])
    }

    /// Its plugin hears it as if the player had left the menu. False if none is open, and for the
    /// panels of the game: `team`, `class` and `buy_window`.
    pub fn close_menu(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "player_close_menu", &[self.into()])
    }
}
