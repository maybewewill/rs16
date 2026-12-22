//! The input script of a measurement: a text file of timed steps that drive user commands.
//!
//! Time is counted in user commands (10 ms each), never in wall clock, so two servers are sent
//! the same command sequence. `#` starts a comment.
//!
//! Header (before the first timeline line):
//!
//! ```text
//! team t|ct            join this team (jointeam + joinclass)
//! sync 700             netchan sequence of the packet that carries command 0
//! goto X Y [R]         walk there before the sync (repeatable: waypoints); R is how near
//!                      counts as there (8 for the last one, 24 for the ones before)
//! park X Y             where the observer walks to (repeatable)
//! expect weapon ID     the run is void unless the player held this weapon id
//! expect damage        the run is void unless the player lost health
//! ```
//!
//! Timeline:
//!
//! ```text
//! wait N               send N commands with the current input
//! hold B.. / release B..|all
//! press B.. N          hold, wait N, release
//! look PITCH YAW       absolute view angles
//! turn DPITCH DYAW     degrees added per command (`turn 0 0` stops)
//! cmd TEXT             string command, sent with the next command
//! weapon NAME          `weapon_NAME` and `weaponselect` with the next command
//! repeat N ... end
//! ```
//!
//! Buttons: attack attack2 reload jump duck use forward back left right, and the modifier
//! `walk` (the walk key: smaller move values, no button bit).

use std::collections::BTreeSet;

use cs_proto48::delta::GoldSrcUserCmd;

/// `msec` of every scripted command.
pub const CMD_MSEC: u8 = 10;
/// `cl_forwardspeed` / `cl_backspeed` / `cl_sidespeed`.
const MOVE_SPEED: f32 = 400.0;
/// Move value with the walk key held: 0.52 of the 250 u/s a knife or pistol runs at.
const WALK_SPEED: f32 = 130.0;
/// Default netchan sequence of command 0.
pub const DEFAULT_SYNC: u32 = 700;
/// Most commands a script may emit (60 s).
const MAX_COMMANDS: usize = 6000;

const IN_ATTACK: u16 = 1;
const IN_JUMP: u16 = 1 << 1;
const IN_DUCK: u16 = 1 << 2;
const IN_FORWARD: u16 = 1 << 3;
const IN_BACK: u16 = 1 << 4;
const IN_USE: u16 = 1 << 5;
const IN_MOVELEFT: u16 = 1 << 9;
const IN_MOVERIGHT: u16 = 1 << 10;
const IN_ATTACK2: u16 = 1 << 11;
const IN_RELOAD: u16 = 1 << 13;

/// Weapon ids of CS 1.6 (`WEAPON_*`).
const WEAPONS: &[(&str, u8)] = &[
    ("p228", 1),
    ("scout", 3),
    ("hegrenade", 4),
    ("xm1014", 5),
    ("c4", 6),
    ("mac10", 7),
    ("aug", 8),
    ("smokegrenade", 9),
    ("elite", 10),
    ("fiveseven", 11),
    ("ump45", 12),
    ("sg550", 13),
    ("galil", 14),
    ("famas", 15),
    ("usp", 16),
    ("glock18", 17),
    ("awp", 18),
    ("mp5navy", 19),
    ("m249", 20),
    ("m3", 21),
    ("m4a1", 22),
    ("tmp", 23),
    ("g3sg1", 24),
    ("flashbang", 25),
    ("deagle", 26),
    ("sg552", 27),
    ("ak47", 28),
    ("knife", 29),
    ("p90", 30),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Team {
    #[default]
    Terrorist,
    Ct,
}

impl Team {
    /// The string commands that join the team with its first class.
    pub fn join_commands(self) -> [&'static str; 2] {
        match self {
            Team::Terrorist => ["jointeam 1", "joinclass 1"],
            Team::Ct => ["jointeam 2", "joinclass 1"],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expect {
    Weapon(u8),
    Damage,
}

/// A place to walk to and, when the script names it, how near counts as there.
pub type Waypoint = (f32, f32, Option<f32>);

/// One scripted command and the string commands that go out in the same packet.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub cmd: GoldSrcUserCmd,
    pub strings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Script {
    pub team: Team,
    pub sync: u32,
    pub goto: Vec<Waypoint>,
    pub park: Vec<Waypoint>,
    pub expect: Vec<Expect>,
    /// The timeline, one entry per user command.
    pub steps: Vec<Step>,
}

/// Input state the timeline lines change.
#[derive(Default)]
struct Input {
    held: BTreeSet<String>,
    pitch: f32,
    yaw: f32,
    turn: (f32, f32),
    strings: Vec<String>,
    select: u8,
}

fn button(name: &str) -> Option<u16> {
    Some(match name {
        "attack" => IN_ATTACK,
        "attack2" => IN_ATTACK2,
        "reload" => IN_RELOAD,
        "jump" => IN_JUMP,
        "duck" => IN_DUCK,
        "use" => IN_USE,
        "forward" => IN_FORWARD,
        "back" => IN_BACK,
        "left" => IN_MOVELEFT,
        "right" => IN_MOVERIGHT,
        "walk" => 0,
        _ => return None,
    })
}

impl Input {
    fn emit(&mut self) -> Step {
        let held = |n: &str| self.held.contains(n);
        let speed = if held("walk") { WALK_SPEED } else { MOVE_SPEED };
        let axis = |plus: &str, minus: &str| {
            speed * f32::from(i8::from(held(plus)) - i8::from(held(minus)))
        };
        let cmd = GoldSrcUserCmd {
            msec: CMD_MSEC,
            lerp_msec: 10,
            lightlevel: 128,
            viewangles: [self.pitch, self.yaw, 0.0].into(),
            forwardmove: axis("forward", "back"),
            sidemove: axis("right", "left"),
            buttons: self
                .held
                .iter()
                .filter_map(|n| button(n))
                .fold(0, |a, b| a | b),
            weaponselect: std::mem::take(&mut self.select),
            ..Default::default()
        };
        self.pitch += self.turn.0;
        self.yaw = (self.yaw + self.turn.1).rem_euclid(360.0);
        Step {
            cmd,
            strings: std::mem::take(&mut self.strings),
        }
    }
}

fn number<T: std::str::FromStr>(word: Option<&str>) -> Result<T, String> {
    let word = word.ok_or("a number is missing")?;
    word.parse().map_err(|_| format!("not a number: {word}"))
}

fn float(word: Option<&str>) -> Result<f32, String> {
    let v: f32 = number(word)?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err("not a finite number".to_string())
    }
}

fn buttons(words: &[&str]) -> Result<Vec<String>, String> {
    if words.is_empty() {
        return Err("a button is missing".to_string());
    }
    words
        .iter()
        .map(|w| {
            button(w)
                .map(|_| w.to_string())
                .ok_or(format!("unknown button `{w}`"))
        })
        .collect()
}

fn wait(input: &mut Input, n: usize, steps: &mut Vec<Step>) -> Result<(), String> {
    if steps.len().saturating_add(n) > MAX_COMMANDS {
        return Err(format!("more than {MAX_COMMANDS} commands"));
    }
    for _ in 0..n {
        let step = input.emit();
        steps.push(step);
    }
    Ok(())
}

/// Parses a script; an error names the line.
pub fn parse(text: &str) -> Result<Script, String> {
    let lines: Vec<(usize, Vec<&str>)> = text
        .lines()
        .enumerate()
        .filter_map(|(i, l)| {
            let l = l.split('#').next().unwrap_or("");
            let words: Vec<&str> = l.split_whitespace().collect();
            (!words.is_empty()).then_some((i + 1, words))
        })
        .collect();
    let mut script = Script {
        sync: DEFAULT_SYNC,
        ..Script::default()
    };
    let mut input = Input::default();
    let mut timeline = false;
    // Open `repeat` blocks: index of the first line of the block and passes left.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    let mut executed = 0usize;
    while at < lines.len() {
        let (line, words) = &lines[at];
        at += 1;
        executed += 1;
        if executed > MAX_COMMANDS {
            return Err(format!("line {line}: the script does not end"));
        }
        let fail = |e: String| format!("line {line}: {e}");
        let (word, rest) = (words[0], &words[1..]);
        if matches!(word, "team" | "sync" | "goto" | "park" | "expect") {
            if timeline {
                return Err(fail(format!("`{word}` after the timeline began")));
            }
            match word {
                "team" => {
                    script.team = match rest.first().copied() {
                        Some("t") => Team::Terrorist,
                        Some("ct") => Team::Ct,
                        other => return Err(fail(format!("unknown team {other:?}"))),
                    }
                }
                "sync" => script.sync = number(rest.first().copied()).map_err(fail)?,
                "goto" | "park" => {
                    let x = float(rest.first().copied()).map_err(fail)?;
                    let y = float(rest.get(1).copied()).map_err(fail)?;
                    let near = rest.get(2).map(|r| float(Some(r))).transpose();
                    let near = near.map_err(fail)?;
                    if word == "goto" {
                        script.goto.push((x, y, near));
                    } else {
                        script.park.push((x, y, near));
                    }
                }
                _ => script.expect.push(match rest.first().copied() {
                    Some("damage") => Expect::Damage,
                    Some("weapon") => Expect::Weapon(number(rest.get(1).copied()).map_err(fail)?),
                    other => return Err(fail(format!("unknown expectation {other:?}"))),
                }),
            }
            continue;
        }
        timeline = true;
        match word {
            "wait" => {
                let n = number(rest.first().copied()).map_err(fail)?;
                wait(&mut input, n, &mut script.steps).map_err(fail)?;
            }
            "hold" => input.held.extend(buttons(rest).map_err(fail)?),
            "release" => {
                if rest == ["all"] {
                    input.held.clear();
                } else {
                    for b in buttons(rest).map_err(fail)? {
                        input.held.remove(&b);
                    }
                }
            }
            "press" => {
                let (count, names) = rest
                    .split_last()
                    .ok_or_else(|| fail("press needs buttons and a count".to_string()))?;
                let n = number(Some(count)).map_err(fail)?;
                let names = buttons(names).map_err(fail)?;
                input.held.extend(names.iter().cloned());
                wait(&mut input, n, &mut script.steps).map_err(fail)?;
                for b in &names {
                    input.held.remove(b);
                }
            }
            "look" => {
                input.pitch = float(rest.first().copied()).map_err(fail)?;
                input.yaw = float(rest.get(1).copied()).map_err(fail)?;
            }
            "turn" => {
                input.turn = (
                    float(rest.first().copied()).map_err(fail)?,
                    float(rest.get(1).copied()).map_err(fail)?,
                );
            }
            "cmd" => {
                let text = rest.join(" ");
                if text.is_empty() || text.len() > 255 {
                    return Err(fail("cmd needs 1 to 255 bytes".to_string()));
                }
                input.strings.push(text);
            }
            "weapon" => {
                let name = rest.first().copied().unwrap_or("");
                let id = WEAPONS
                    .iter()
                    .find(|(n, _)| *n == name)
                    .ok_or_else(|| fail(format!("unknown weapon `{name}`")))?
                    .1;
                input.strings.push(format!("weapon_{name}"));
                input.select = id;
            }
            "repeat" => {
                let n: usize = number(rest.first().copied()).map_err(fail)?;
                if n == 0 {
                    return Err(fail("repeat needs at least 1".to_string()));
                }
                stack.push((at, n - 1));
            }
            "end" => {
                let top = stack
                    .last_mut()
                    .ok_or_else(|| fail("`end` without `repeat`".to_string()))?;
                if top.1 == 0 {
                    stack.pop();
                } else {
                    top.1 -= 1;
                    at = top.0;
                }
            }
            other => return Err(fail(format!("unknown line `{other}`"))),
        }
    }
    if !stack.is_empty() {
        return Err("`repeat` without `end`".to_string());
    }
    if script.steps.is_empty() {
        return Err("the script sends no command".to_string());
    }
    Ok(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_timeline_become_one_step_per_command() {
        let s = parse(
            "# c\nteam ct\nsync 900\ngoto 1 -2\npark 3 4 6\nexpect weapon 28\nexpect damage\n\
             look 5 90\nhold forward left\ncmd ak47\nwait 2\nrelease left\nturn 0 2\n\
             press attack reload 2\nweapon knife\nwait 1\n",
        )
        .unwrap();
        assert_eq!(s.team, Team::Ct);
        assert_eq!((s.sync, s.goto[0]), (900, (1.0, -2.0, None)));
        assert_eq!(s.park[0], (3.0, 4.0, Some(6.0)));
        assert_eq!(s.expect, [Expect::Weapon(28), Expect::Damage]);
        assert_eq!(s.steps.len(), 5);
        let first = &s.steps[0];
        assert_eq!(first.strings, ["ak47"]);
        assert_eq!(first.cmd.forwardmove, 400.0);
        assert_eq!(first.cmd.sidemove, -400.0);
        assert_eq!(first.cmd.buttons, IN_FORWARD | IN_MOVELEFT);
        assert_eq!(first.cmd.msec, 10);
        assert!(s.steps[1].strings.is_empty());
        assert_eq!(s.steps[2].cmd.buttons, IN_FORWARD | IN_ATTACK | IN_RELOAD);
        assert_eq!(s.steps[2].cmd.viewangles.y, 90.0);
        assert_eq!(s.steps[3].cmd.viewangles.y, 92.0);
        let last = &s.steps[4];
        assert_eq!(last.cmd.buttons, IN_FORWARD);
        assert_eq!(last.cmd.weaponselect, 29);
        assert_eq!(last.strings, ["weapon_knife"]);
        assert_eq!(s.steps[3].cmd.weaponselect, 0);
    }

    #[test]
    fn walk_scales_the_move_and_repeat_nests() {
        let s = parse("hold forward walk\nrepeat 2\nrepeat 3\nwait 1\nend\npress jump 1\nend\n")
            .unwrap();
        assert_eq!(s.steps.len(), 8);
        assert_eq!(s.steps[0].cmd.forwardmove, 130.0);
        assert_eq!(s.steps[3].cmd.buttons, IN_FORWARD | IN_JUMP);
        assert_eq!(s.steps[4].cmd.buttons, IN_FORWARD);
    }

    #[test]
    fn bad_scripts_are_refused_with_the_line() {
        for (text, needle) in [
            ("", "no command"),
            ("wait x", "line 1"),
            ("hold fly\nwait 1", "unknown button"),
            ("wait 1\ngoto 1 2", "after the timeline"),
            ("repeat 2\nwait 1", "without `end`"),
            ("end", "without `repeat`"),
            ("wait 7000", "more than"),
            ("repeat 100000\nend\nwait 1", "does not end"),
            ("weapon spoon", "unknown weapon"),
            ("look nan 0", "finite"),
            ("fly 1", "unknown line"),
        ] {
            let err = parse(text).unwrap_err();
            assert!(err.contains(needle), "{text:?}: {err}");
        }
    }
}
