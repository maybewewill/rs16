//! What mods put on the screen of a player, and what a spawn does to it: the `ResetHUD` of the next
//! client data update, which waits for a command of the player, closes the menu and empties every
//! text slot. The engine throws away what is said to a player who is just being put in the server;
//! that waits, too. The ops of a spawn hook wait for it, and the status lines of clients without client mods come again.

use std::collections::{BTreeMap, BTreeSet};

use cs_mod_api::{HudMessageSpec, PlainHudSpec};

use crate::natives::EngineOp;

const REFRESH_SECS: f64 = 2.0;
/// Longer than the refresh, so that a line does not blink.
const HOLD_SECS: f32 = 3.0;

#[derive(Default)]
pub(crate) struct Screens {
    /// The player whose spawn hook runs.
    pub spawning: Option<u8>,
    /// The player whose `client_put_in_server` hooks run.
    pub entering: Option<u8>,
    waiting: Vec<(String, EngineOp)>,
    lines: BTreeMap<(u8, u8), Line>,
    /// The mods whose own panel a player's client has taken; it draws what the lines would tell.
    panels: BTreeSet<(u8, String)>,
}

struct Line {
    mod_id: String,
    spec: PlainHudSpec,
    due: f64,
}

/// Whose screen the op writes on, when `ResetHUD` clears it there.
fn screen_of(op: &EngineOp) -> Option<u8> {
    match op {
        EngineOp::ShowMenu { slot, .. } => Some(*slot),
        EngineOp::MenuDisplay(s) => Some(s.slot),
        EngineOp::BarTime(s) => Some(s.slot),
        EngineOp::HudMessage(s) => s.slot,
        EngineOp::DhudMessage(s) => s.slot,
        EngineOp::ScreenFade(s) => s.slot,
        EngineOp::CenterPrint { slot, .. } => *slot,
        _ => None,
    }
}

/// The only player who gets a message of the op.
fn reader_of(op: &EngineOp) -> Option<u8> {
    match op {
        EngineOp::PrintClient { slot, .. } => Some(*slot),
        EngineOp::PlainHud(s) => Some(s.slot),
        EngineOp::ShowMotd(s) => Some(s.slot),
        EngineOp::SayText { slot, .. } | EngineOp::SendCustomUserMsg { slot, .. } => *slot,
        EngineOp::ScreenShake(s) => s.slot,
        op => screen_of(op),
    }
}

/// Whether the time has come; a new map starts its clock again.
fn reached(due: f64, now: f64) -> bool {
    due <= now || due > now + REFRESH_SECS
}

impl Screens {
    /// Keeps back the ops of a spawn hook that the `ResetHUD` would clear, and all that is told to
    /// a player who is being put in the server; gives the others.
    pub fn hold_back(&mut self, mod_id: &str, ops: Vec<EngineOp>) -> Vec<EngineOp> {
        if self.spawning.is_none() && self.entering.is_none() {
            return ops;
        }
        let is_for = |slot: Option<u8>, reader: Option<u8>| slot.is_some() && slot == reader;
        let (held, rest) = ops.into_iter().partition(|op| {
            is_for(self.spawning, screen_of(op)) || is_for(self.entering, reader_of(op))
        });
        let held: Vec<EngineOp> = held;
        self.waiting
            .extend(held.into_iter().map(|op| (mod_id.to_string(), op)));
        rest
    }

    /// Whether this menu is still to be shown.
    pub fn waits_with_menu(&self, menu_id: u32) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|(_, op)| matches!(op, EngineOp::MenuDisplay(s) if s.menu_id == menu_id))
    }

    pub fn spawned(&mut self, slot: u8, now: f64) {
        for (_, line) in self.lines.range_mut((slot, 0)..=(slot, u8::MAX)) {
            line.due = now;
        }
    }

    /// Takes a new status line; an unchanged one waits for its refresh.
    pub fn set_line(
        &mut self,
        mod_id: &str,
        spec: PlainHudSpec,
        now: f64,
    ) -> Option<HudMessageSpec> {
        let key = (spec.slot, spec.channel);
        if self.lines.get(&key).is_some_and(|l| l.spec == spec) {
            return None;
        }
        let message = message(&spec);
        if spec.text.is_empty() {
            return self.lines.remove(&key).map(|_| message);
        }
        let due = match self.spawning {
            Some(slot) if slot == spec.slot => now,
            _ => now + REFRESH_SECS,
        };
        let mod_id = mod_id.to_string();
        self.lines.insert(key, Line { mod_id, spec, due });
        Some(message)
    }

    /// Whether a status line is on this channel of a player.
    pub fn has_line(&self, slot: u8, channel: u8) -> bool {
        self.lines.contains_key(&(slot, channel))
    }

    /// The client of a player has asked for the panel of a mod, so the lines of that mod go.
    /// Before that, or when the player says no to the mod, they show as in the original client.
    pub fn take_panel(&mut self, slot: u8, mod_id: &str) -> Vec<HudMessageSpec> {
        if !self.panels.insert((slot, mod_id.to_string())) {
            return Vec::new();
        }
        let theirs = |(s, _): &(u8, u8), line: &mut Line| *s == slot && line.mod_id == mod_id;
        let gone = self.lines.extract_if(.., theirs);
        gone.map(|(_, mut line)| {
            line.spec.text.clear();
            message(&line.spec)
        })
        .collect()
    }

    pub fn has_panel(&self, slot: u8, mod_id: &str) -> bool {
        self.panels.contains(&(slot, mod_id.to_string()))
    }

    pub fn clear_slot(&mut self, slot: u8) {
        self.panels.retain(|(s, _)| *s != slot);
        self.lines.retain(|(s, _), _| *s != slot);
        self.waiting.retain(|(_, op)| reader_of(op) != Some(slot));
    }

    /// A mod that is gone shows nothing any more.
    pub fn clear_mod(&mut self, mod_id: &str) {
        self.lines.retain(|_, line| line.mod_id != mod_id);
        self.waiting.retain(|(owner, _)| owner != mod_id);
    }

    /// What is due: the ops that were held back with their mod, and the status lines. `resetting`
    /// tells whether the `ResetHUD` of a player is still to come, `here` who is in the game.
    pub fn due(
        &mut self,
        now: f64,
        resetting: impl Fn(u8) -> bool,
        here: impl Fn(u8) -> bool,
    ) -> (Vec<(String, EngineOp)>, Vec<HudMessageSpec>) {
        let can_come = |op: &EngineOp| {
            reader_of(op).is_none_or(&here) && !screen_of(op).is_some_and(&resetting)
        };
        let ops = self.waiting.extract_if(.., |(_, op)| can_come(op));
        let ops = ops.collect();
        let mut lines = Vec::new();
        for line in self.lines.values_mut() {
            if reached(line.due, now) && !resetting(line.spec.slot) {
                line.due = now + REFRESH_SECS;
                lines.push(message(&line.spec));
            }
        }
        (ops, lines)
    }
}

fn message(spec: &PlainHudSpec) -> HudMessageSpec {
    let [r, g, b] = spec.rgb;
    HudMessageSpec {
        slot: Some(spec.slot),
        channel: spec.channel,
        x: spec.x,
        y: spec.y,
        rgba1: [r, g, b, 255],
        rgba2: [r, g, b, 255],
        effect: 0,
        fadein: 0.0,
        hold: if spec.text.is_empty() { 0.0 } else { HOLD_SECS },
        fadeout: 0.0,
        fxtime: 0.0,
        text: spec.text.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(slot: u8, text: &str) -> PlainHudSpec {
        PlainHudSpec {
            slot,
            channel: 4,
            x: 0.02,
            y: 0.3,
            rgb: [255, 176, 0],
            text: text.to_string(),
        }
    }

    fn texts(s: &mut Screens, now: f64) -> Vec<String> {
        s.due(now, |_| false, |_| true)
            .1
            .into_iter()
            .map(|m| m.text)
            .collect()
    }

    #[test]
    fn a_line_is_sent_when_it_changes_and_again_before_it_ends() {
        let mut s = Screens::default();
        assert_eq!(s.set_line("m", line(0, "A"), 10.0).unwrap().text, "A");
        assert!(s.set_line("m", line(0, "A"), 10.5).is_none());
        assert!(texts(&mut s, 11.0).is_empty());
        assert_eq!(texts(&mut s, 12.0), ["A"]);
        assert!(texts(&mut s, 12.5).is_empty());
        s.spawned(0, 12.5);
        s.spawned(1, 12.5);
        assert_eq!(texts(&mut s, 12.7), ["A"], "after the ResetHUD of a spawn");
        s.spawned(0, 12.8);
        assert!(
            s.due(13.0, |slot| slot == 0, |_| true).1.is_empty(),
            "before it"
        );
        assert_eq!(texts(&mut s, 13.5), ["A"]);
        assert_eq!(texts(&mut s, 1.0), ["A"], "the clock of a new map");
        let gone = s.set_line("m", line(0, ""), 2.0).unwrap();
        assert_eq!((gone.text.as_str(), gone.hold), ("", 0.0));
        assert!(s.set_line("m", line(0, ""), 2.0).is_none());
        assert!(texts(&mut s, 9.0).is_empty());
    }

    #[test]
    fn a_taken_panel_replaces_the_lines_of_its_mod_only() {
        let mut s = Screens::default();
        for (mod_id, slot, channel) in [("m", 0, 1), ("other", 0, 2), ("m", 1, 1)] {
            let spec = PlainHudSpec {
                channel,
                ..line(slot, mod_id)
            };
            assert!(s.set_line(mod_id, spec, 1.0).is_some());
        }
        assert!(!s.has_panel(0, "m"));
        let gone = s.take_panel(0, "m");
        assert_eq!(gone.len(), 1);
        let cleared = (gone[0].slot, gone[0].channel, gone[0].text.as_str());
        assert_eq!(cleared, (Some(0), 1, ""));
        assert!(
            s.take_panel(0, "m").is_empty(),
            "the next piece of the file"
        );
        assert!(s.has_panel(0, "m") && !s.has_panel(1, "m"));
        assert_eq!(texts(&mut s, 4.0), ["other", "m"]);
        // The next player in the slot has not taken anything.
        s.clear_slot(0);
        assert!(!s.has_panel(0, "m"));
    }

    #[test]
    fn the_menu_of_a_spawn_hook_waits_for_the_reset() {
        let menu = |slot| EngineOp::ShowMenu {
            slot,
            keys: 1,
            time_sec: -1,
            text: "guns".to_string(),
        };
        let mut s = Screens::default();
        assert_eq!(s.hold_back("m", vec![menu(3)]).len(), 1);
        s.spawning = Some(3);
        let now = s.hold_back("m", vec![menu(3), menu(4)]);
        assert!(matches!(now[..], [EngineOp::ShowMenu { slot: 4, .. }]));
        s.spawning = None;
        assert!(s.due(9.0, |slot| slot == 3, |_| true).0.is_empty());
        let late = s.due(9.1, |_| false, |_| true).0;
        assert!(matches!(&late[..], [(id, EngineOp::ShowMenu { slot: 3, .. })] if id == "m"));
        assert!(s.due(9.2, |_| false, |_| true).0.is_empty());
    }

    #[test]
    fn what_is_said_to_a_player_who_enters_waits_until_they_are_in() {
        let say = |slot| EngineOp::SayText {
            slot,
            text: "hello".to_string(),
        };
        let mut s = Screens {
            entering: Some(2),
            ..Screens::default()
        };
        let now = s.hold_back("m", vec![say(Some(2)), say(None), say(Some(1))]);
        assert_eq!(now.len(), 2);
        s.entering = None;
        assert!(s.due(1.0, |_| false, |slot| slot != 2).0.is_empty());
        assert_eq!(s.due(1.1, |_| false, |_| true).0.len(), 1);
    }

    #[test]
    fn a_mod_that_is_gone_shows_nothing_any_more() {
        let mut s = Screens::default();
        s.set_line("m", line(0, "A"), 1.0);
        s.set_line("other", line(1, "B"), 1.0);
        s.spawning = Some(0);
        let text = "guns".to_string();
        let op = EngineOp::CenterPrint {
            slot: Some(0),
            text,
        };
        assert!(s.hold_back("m", vec![op]).is_empty());
        s.clear_mod("m");
        let (ops, lines) = s.due(5.0, |_| false, |_| true);
        assert!(ops.is_empty());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "B");
    }
}
