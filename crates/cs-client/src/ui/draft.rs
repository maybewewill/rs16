//! The settings as an open dialog of the menu shows them.

use std::collections::BTreeMap;

use cs_cvar::{CVarFlags, CVarRegistry};

/// The controls of the original write their cvar only when OK, Apply or Start is pressed. So the
/// game gets just what changed, and only then.
pub(super) struct Draft {
    pub(super) cvars: CVarRegistry,
    /// What the game has of the settings the dialog knows.
    given: Vec<(String, String)>,
    given_binds: BTreeMap<String, String>,
}

/// A setting of the game. The options that a script marks with `SetInfo` are no cvars but entries
/// of the player's info; the dialog has them among its cvars.
fn setting<'a>(game: &'a CVarRegistry, name: &str) -> Option<&'a str> {
    match game.get(name) {
        Some(cvar) => Some(cvar.value.as_str()),
        None => game.get_setinfo(name),
    }
}

impl Draft {
    /// `names` are the settings of the dialog. Those the game does not know are left out.
    pub(super) fn new<'a>(game: &CVarRegistry, names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut cvars = game.copy_of_settings();
        let given: Vec<(String, String)> = (names.into_iter())
            .filter_map(|name| Some((name.to_string(), setting(game, name)?.to_string())))
            .collect();
        for (name, value) in &given {
            if cvars.get(name).is_none() {
                cvars.register(name, value, CVarFlags::NONE, "");
            }
        }
        Self {
            cvars,
            given,
            given_binds: game.binds().clone(),
        }
    }

    /// Hands over the changed settings that `wanted` picks.
    pub(super) fn give(&mut self, game: &mut CVarRegistry, wanted: impl Fn(&str) -> bool) {
        for (name, given) in &mut self.given {
            let value = self.cvars.get_str(name);
            if value != given.as_str() && wanted(name) {
                *given = value.to_string();
                if game.get(name).is_some() {
                    game.set(name, value);
                } else {
                    game.set_setinfo(name, value);
                }
            }
        }
    }

    pub(super) fn give_binds(&mut self, game: &mut CVarRegistry) {
        let binds = self.cvars.binds();
        for key in self.given_binds.keys() {
            if !binds.contains_key(key) {
                game.unbind(key);
            }
        }
        for (key, command) in binds {
            if self.given_binds.get(key) != Some(command) {
                game.bind(key, command);
            }
        }
        self.given_binds = binds.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_gets_what_changed_and_the_info_of_the_player_too() {
        let mut game = CVarRegistry::new_with_defaults();
        assert_eq!(game.get_setinfo("_ah"), Some("1"));
        let mut draft = Draft::new(&game, ["_ah", "volume", "sensitivity", "no_such_setting"]);
        assert!(draft.cvars.get_bool("_ah"));
        draft.cvars.set("_ah", "0");
        draft.cvars.set("sensitivity", "7");
        game.set("volume", "0.3");
        draft.give(&mut game, |name| name != "sensitivity");
        assert_eq!(game.get_setinfo("_ah"), Some("0"));
        assert!(game.get("_ah").is_none(), "it is still no cvar");
        assert_eq!(game.get_str("volume"), "0.3", "the dialog left it alone");
        assert_ne!(game.get_str("sensitivity"), "7");
        draft.give(&mut game, |_| true);
        assert_eq!(game.get_str("sensitivity"), "7");
    }
}
