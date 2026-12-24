//! The `setpause` and `unpause` the original sends by itself. A server without `pausable` ignores
//! them.
//!
//! The menu of the game (GameUI.dll `0x1002a820`, `0x1002abd0`) runs them as console commands, so
//! they are forwarded with a space and a line feed; the buy menu (client.dll `0x10025bd0`,
//! `0x100264d0`) sends them as written.

/// What was up in the frame before.
#[derive(Debug, Default)]
pub struct PauseNotices {
    in_game: bool,
    game_ui: bool,
    buy_menu: bool,
}

impl PauseNotices {
    /// The commands of this frame. `game_ui`: the game menu or the console is up; `buy_menu`: the
    /// buy menu is.
    pub fn update(&mut self, in_game: bool, game_ui: bool, buy_menu: bool) -> Vec<&'static str> {
        let mut out = Vec::new();
        if !in_game {
            *self = Self::default();
            return out;
        }
        // The loading screen closes.
        if !std::mem::replace(&mut self.in_game, true) {
            out.push("unpause \n");
        }
        if std::mem::replace(&mut self.buy_menu, buy_menu) != buy_menu {
            out.push(if buy_menu { "setpause\n" } else { "unpause\n" });
        }
        if std::mem::replace(&mut self.game_ui, game_ui) != game_ui {
            out.push(if game_ui { "setpause \n" } else { "unpause \n" });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menus_and_the_loading_screen_pause_and_unpause() {
        let mut p = PauseNotices::default();
        assert!(p.update(false, true, false).is_empty());
        assert_eq!(p.update(true, false, false), ["unpause \n"]);
        assert!(p.update(true, false, false).is_empty());
        assert_eq!(p.update(true, false, true), ["setpause\n"]);
        assert_eq!(p.update(true, true, false), ["unpause\n", "setpause \n"]);
        assert_eq!(p.update(true, false, false), ["unpause \n"]);
        // The next map loads anew.
        assert!(p.update(false, false, false).is_empty());
        assert_eq!(p.update(true, false, false), ["unpause \n"]);
    }
}
