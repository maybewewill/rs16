//! What the movement keys do for a spectator (`CHudSpectator::HandleButtonsDown`, client.dll
//! `0x10057070`). The commands run it when a key goes down, after `KeyDown`.

use cs_cvar::CVarRegistry;

use crate::spectator_inset::{OBS_MAP_FREE, SpecState};

/// So long after a key every other one is ignored.
const PAUSE: f64 = 0.2;

/// The keys that reach `HandleButtonsDown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecKey {
    Forward,
    Back,
    MoveLeft,
    MoveRight,
    Jump,
    Attack,
    Attack2,
    Duck,
    Use,
}

impl SpecKey {
    /// The key behind the command `+name`.
    pub fn from_action(name: &str) -> Option<Self> {
        Some(match name {
            "forward" => Self::Forward,
            "back" => Self::Back,
            "moveleft" => Self::MoveLeft,
            "moveright" => Self::MoveRight,
            "jump" => Self::Jump,
            "attack" => Self::Attack,
            "attack2" => Self::Attack2,
            "duck" => Self::Duck,
            "use" => Self::Use,
            _ => return None,
        })
    }
}

/// What a key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecPress {
    /// The bottom bar becomes the menu.
    pub opens_menu: bool,
    /// The little picture for `SetModes(-1, pip)`, which every key runs.
    pub pip: i32,
    /// The key is one for the free map, see `MapCamera::press`.
    pub moves_map: bool,
}

/// The time of the next key.
#[derive(Debug, Clone, Default)]
pub struct SpecKeys {
    next: f64,
}

impl SpecKeys {
    /// A key goes down at `now` seconds. A demo that is played back has no such keys.
    pub fn press(&mut self, key: SpecKey, state: SpecState, now: f64) -> Option<SpecPress> {
        // A clock that starts again does not lock the keys.
        let waits = now < self.next && now >= self.next - PAUSE;
        if state.intermission || state.main_mode == 0 || waits {
            return None;
        }
        self.next = now + PAUSE;
        Some(SpecPress {
            opens_menu: key == SpecKey::Duck,
            pip: if key == SpecKey::Use {
                next_inset(state.main_mode, state.pip)
            } else {
                state.pip
            },
            moves_map: state.main_mode == OBS_MAP_FREE,
        })
    }
}

/// What jump and the attacks do for the watcher of an HLTV recording (`IsSpectateOnly`), where no
/// server answers them: the next main mode, or `follownext` with this argument (1 goes back).
pub fn watcher_key(key: SpecKey, main_mode: i32) -> Option<(&'static str, i32)> {
    match key {
        SpecKey::Jump => Some((
            "specmode",
            [2, 4, 5, 3, 6, 2][(main_mode - 1).clamp(0, 5) as usize],
        )),
        SpecKey::Attack => Some(("follownext", 0)),
        SpecKey::Attack2 => Some(("follownext", 1)),
        _ => None,
    }
}

/// The key is bound to duck, so it closes the menu it opened (`0x100b05d0`).
pub fn is_duck_key(cvars: &CVarRegistry, key: &str) -> bool {
    let bound = cvars.bind_for_key(key);
    bound.is_some_and(|command| command.trim().eq_ignore_ascii_case("+duck"))
}

/// `ToggleInset`: the `use` key goes through the little pictures of the main view and off, which
/// the command `spec_toggleinset` never does.
fn next_inset(main_mode: i32, pip: i32) -> i32 {
    let next = pip.saturating_add(1);
    if main_mode >= OBS_MAP_FREE {
        if next > 2 { 0 } else { next }
    } else if next == 1 {
        3
    } else if next > 4 {
        0
    } else {
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(main_mode: i32, pip: i32) -> SpecState {
        SpecState {
            main_mode,
            pip,
            intermission: false,
        }
    }

    #[test]
    fn duck_opens_the_menu_of_a_spectator_only() {
        let mut keys = SpecKeys::default();
        let duck = SpecKey::from_action("duck").unwrap();
        assert_eq!(keys.press(duck, state(0, 0), 1.0), None, "playing");
        let over = SpecState {
            intermission: true,
            ..state(4, 0)
        };
        assert_eq!(keys.press(duck, over, 1.0), None);
        let press = keys.press(duck, state(4, 3), 1.0).unwrap();
        assert!(press.opens_menu && !press.moves_map);
        assert_eq!(press.pip, 3, "the little picture stays");
        assert!(SpecKey::from_action("reload").is_none());
    }

    #[test]
    fn a_watcher_of_hltv_goes_through_the_modes_and_players_alone() {
        let mut mode = 1;
        let modes = [2, 4, 3, 5, 6, 2].map(|next| {
            let (command, to) = watcher_key(SpecKey::Jump, mode).unwrap();
            mode = to;
            command == "specmode" && to == next
        });
        assert_eq!(modes, [true; 6]);
        let follow = |key| watcher_key(key, 4);
        assert_eq!(follow(SpecKey::Attack), Some(("follownext", 0)));
        assert_eq!(follow(SpecKey::Attack2), Some(("follownext", 1)));
        assert_eq!(follow(SpecKey::Duck), None);
    }

    #[test]
    fn use_goes_through_the_little_pictures_and_off() {
        let run = |mode: i32, mut pip: i32| {
            let mut keys = SpecKeys::default();
            let mut seen = Vec::new();
            for i in 1..=4 {
                let press = keys.press(SpecKey::Use, state(mode, pip), f64::from(i));
                let press = press.unwrap();
                assert!(!press.opens_menu);
                pip = press.pip;
                seen.push(pip);
            }
            seen
        };
        for mode in 1..=4 {
            assert_eq!(run(mode, 0), [3, 4, 0, 3], "mode {mode}");
        }
        for mode in 5..=6 {
            assert_eq!(run(mode, 0), [1, 2, 0, 1], "mode {mode}");
        }
        // A picture left over from the other kind of view.
        assert_eq!(run(4, 1)[0], 2);
        assert_eq!(run(5, 4)[0], 0);
    }

    #[test]
    fn all_nine_keys_share_one_pause() {
        let names = [
            "forward",
            "back",
            "moveleft",
            "moveright",
            "jump",
            "attack",
            "attack2",
            "duck",
            "use",
        ];
        for name in names {
            let mut keys = SpecKeys::default();
            let key = SpecKey::from_action(name).unwrap();
            assert!(keys.press(key, state(4, 0), 10.0).is_some());
            assert!(keys.press(SpecKey::Duck, state(4, 0), 10.19).is_none());
            assert!(keys.press(SpecKey::Duck, state(4, 0), 10.21).is_some());
        }
        // A key that is ignored starts no pause, and neither does one while playing.
        let mut keys = SpecKeys::default();
        assert!(keys.press(SpecKey::Jump, state(0, 0), 5.0).is_none());
        assert!(keys.press(SpecKey::Duck, state(1, 0), 5.0).is_some());
        assert!(keys.press(SpecKey::Use, state(1, 0), 5.15).is_none());
        assert!(keys.press(SpecKey::Use, state(1, 0), 5.25).is_some());
        // The clock starts again.
        assert!(keys.press(SpecKey::Use, state(1, 0), 0.5).is_some());
    }

    #[test]
    fn the_key_that_closes_the_menu_follows_the_binds() {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.execute_script("bind c +duck; bind ctrl say");
        assert!(is_duck_key(&cvars, "c"));
        assert!(!is_duck_key(&cvars, "ctrl"));
        assert!(!is_duck_key(&cvars, "f12"));
    }

    #[test]
    fn only_the_free_map_is_moved() {
        for mode in 1..=6 {
            let press = SpecKeys::default().press(SpecKey::Forward, state(mode, 0), 1.0);
            assert_eq!(press.unwrap().moves_map, mode == 5, "mode {mode}");
        }
    }
}
