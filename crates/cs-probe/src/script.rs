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
//! use PITCH YAW        at the last `goto`: stand still, look there and press the use key once
//! hop                  the last `goto` is reached with a jump
//! park X Y             where the observer walks to (repeatable)
//! expect weapon ID     the run is void unless the player held this weapon id
//! expect damage        the run is void unless the player lost health
//! map NAME             play on this map instead of de_dust2
//! other t|ct           the observer's team; it may differ from the player's
//! othersync N          netchan sequence of the observer's packet of command 0
//! cvar NAME VALUE BACK a server setting for this script, and what it is set back to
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
//! impulse N            impulse N (100: flashlight) with the next command
//! weapon NAME          `weapon_NAME` and `weaponselect` with the next command
//! repeat N ... end
//! other WHAT ...       `hold`, `release`, `look`, `turn`, `cmd` or `weapon` of the observer,
//!                      from the next command on
//! other tap B.. N      the observer holds the buttons for the next N commands
//! ```
//!
//! Buttons: attack attack2 reload jump duck use forward back left right, and the modifier
//! `walk` (the walk key: smaller move values, no button bit).

use std::collections::{BTreeMap, BTreeSet};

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
const MAX_COMMANDS: usize = 8000;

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

/// What the player does at a `goto` besides going there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// Stands still, looks at pitch and yaw and presses the use key.
    Use(f32, f32),
    /// Jumps on the way.
    Hop,
}

/// One scripted command and the string commands that go out in the same packet.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub cmd: GoldSrcUserCmd,
    pub strings: Vec<String>,
    /// The observer's command and string commands of the same moment.
    pub other: (GoldSrcUserCmd, Vec<String>),
}

#[derive(Debug, Clone, Default)]
pub struct Script {
    /// What the player does at a waypoint, by its index in `goto`.
    pub acts: BTreeMap<usize, Act>,
    pub team: Team,
    pub sync: u32,
    pub goto: Vec<Waypoint>,
    pub park: Vec<Waypoint>,
    pub expect: Vec<Expect>,
    pub map: Option<String>,
    /// The observer's team; the player's when `None`.
    pub other_team: Option<Team>,
    pub other_sync: Option<u32>,
    /// Name, value during the script, value afterwards.
    pub cvars: Vec<[String; 3]>,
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
    /// `impulse` of the next command.
    impulse: u8,
    select: u8,
    /// Buttons held for a number of further commands.
    taps: BTreeMap<String, usize>,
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
    fn emit(&mut self) -> (GoldSrcUserCmd, Vec<String>) {
        let taps = &self.taps;
        let held = |n: &str| self.held.contains(n) || taps.contains_key(n);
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
                .chain(self.taps.keys())
                .filter_map(|n| button(n))
                .fold(0, |a, b| a | b),
            weaponselect: std::mem::take(&mut self.select),
            impulse: std::mem::take(&mut self.impulse),
            ..Default::default()
        };
        self.pitch += self.turn.0;
        self.yaw = (self.yaw + self.turn.1).rem_euclid(360.0);
        self.taps.retain(|_, left| {
            *left -= 1;
            *left > 0
        });
        (cmd, std::mem::take(&mut self.strings))
    }

    /// The lines that change the input and send nothing by themselves; `false` for others.
    fn change(&mut self, word: &str, rest: &[&str]) -> Result<bool, String> {
        match word {
            "hold" => self.held.extend(buttons(rest)?),
            "release" => {
                if rest == ["all"] {
                    self.held.clear();
                } else {
                    for b in buttons(rest)? {
                        self.held.remove(&b);
                    }
                }
            }
            "look" => {
                self.pitch = float(rest.first().copied())?;
                self.yaw = float(rest.get(1).copied())?;
            }
            "turn" => {
                self.turn = (float(rest.first().copied())?, float(rest.get(1).copied())?);
            }
            "cmd" => {
                let text = rest.join(" ");
                if text.is_empty() || text.len() > 255 {
                    return Err("cmd needs 1 to 255 bytes".to_string());
                }
                self.strings.push(text);
            }
            "impulse" => self.impulse = number(rest.first().copied())?,
            "weapon" => {
                let name = rest.first().copied().unwrap_or("");
                let id = WEAPONS
                    .iter()
                    .find(|(n, _)| *n == name)
                    .ok_or_else(|| format!("unknown weapon `{name}`"))?
                    .1;
                self.strings.push(format!("weapon_{name}"));
                self.select = id;
            }
            _ => return Ok(false),
        }
        Ok(true)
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

fn team(name: Option<&str>) -> Result<Team, String> {
    match name {
        Some("t") => Ok(Team::Terrorist),
        Some("ct") => Ok(Team::Ct),
        other => Err(format!("unknown team {other:?}")),
    }
}

/// A map or cvar word that goes into a console line: nothing that could end it or start another.
fn console_word(word: Option<&str>) -> Result<String, String> {
    let word = word.ok_or("a word is missing")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if word.chars().all(plain) {
        Ok(word.to_string())
    } else {
        Err(format!("not a plain word: {word}"))
    }
}

fn wait(
    input: &mut Input,
    other: &mut Input,
    n: usize,
    steps: &mut Vec<Step>,
) -> Result<(), String> {
    if steps.len().saturating_add(n) > MAX_COMMANDS {
        return Err(format!("more than {MAX_COMMANDS} commands"));
    }
    for _ in 0..n {
        let (cmd, strings) = input.emit();
        steps.push(Step {
            cmd,
            strings,
            other: other.emit(),
        });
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
    let mut other = Input::default();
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
        if matches!(
            word,
            "team"
                | "sync"
                | "goto"
                | "use"
                | "hop"
                | "park"
                | "expect"
                | "map"
                | "othersync"
                | "cvar"
        ) || (word == "other" && matches!(rest, ["t" | "ct"]))
        {
            if timeline {
                return Err(fail(format!("`{word}` after the timeline began")));
            }
            match word {
                "team" => script.team = team(rest.first().copied()).map_err(fail)?,
                "other" => script.other_team = Some(team(rest.first().copied()).map_err(fail)?),
                "map" => script.map = Some(console_word(rest.first().copied()).map_err(fail)?),
                "othersync" => {
                    script.other_sync = Some(number(rest.first().copied()).map_err(fail)?);
                }
                "cvar" => {
                    let word = |i: usize| console_word(rest.get(i).copied());
                    let line = [word(0), word(1), word(2)];
                    let [name, value, back] = line;
                    script.cvars.push([
                        name.map_err(fail)?,
                        value.map_err(fail)?,
                        back.map_err(fail)?,
                    ]);
                }
                "sync" => script.sync = number(rest.first().copied()).map_err(fail)?,
                "use" | "hop" => {
                    let act = if word == "hop" {
                        Act::Hop
                    } else {
                        let pitch = float(rest.first().copied()).map_err(fail)?;
                        let yaw = float(rest.get(1).copied()).map_err(fail)?;
                        Act::Use(pitch, yaw)
                    };
                    let at = script.goto.len().checked_sub(1);
                    let at = at.ok_or_else(|| fail(format!("`{word}` before any `goto`")))?;
                    script.acts.insert(at, act);
                }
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
        if input.change(word, rest).map_err(fail)? {
            continue;
        }
        match word {
            "other" => {
                let (what, rest) = rest
                    .split_first()
                    .ok_or_else(|| fail("`other` needs what the observer does".to_string()))?;
                if *what == "tap" {
                    let (count, names) = rest
                        .split_last()
                        .ok_or_else(|| fail("tap needs buttons and a count".to_string()))?;
                    let n: usize = number(Some(count)).map_err(fail)?;
                    if n == 0 {
                        return Err(fail("tap needs at least 1".to_string()));
                    }
                    let names = buttons(names).map_err(fail)?;
                    other.taps.extend(names.into_iter().map(|b| (b, n)));
                } else if !other.change(what, rest).map_err(fail)? {
                    return Err(fail(format!("unknown line `other {what}`")));
                }
            }
            "wait" => {
                let n = number(rest.first().copied()).map_err(fail)?;
                wait(&mut input, &mut other, n, &mut script.steps).map_err(fail)?;
            }
            "press" => {
                let (count, names) = rest
                    .split_last()
                    .ok_or_else(|| fail("press needs buttons and a count".to_string()))?;
                let n = number(Some(count)).map_err(fail)?;
                let names = buttons(names).map_err(fail)?;
                input.held.extend(names.iter().cloned());
                wait(&mut input, &mut other, n, &mut script.steps).map_err(fail)?;
                for b in &names {
                    input.held.remove(b);
                }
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
    fn the_observer_has_its_own_team_place_and_input() {
        let s = parse(
            "team t\nother ct\nmap de_nuke\nothersync 2000\n\
             cvar sv_gravity 200 800\nlook 0 90\nother look 5 180\nother cmd usp\n\
             other tap attack 2\npress jump 3\n",
        )
        .unwrap();
        assert_eq!(s.other_team, Some(Team::Ct));
        assert_eq!(s.map.as_deref(), Some("de_nuke"));
        assert_eq!(s.other_sync, Some(2000));
        assert_eq!(s.cvars[0], ["sv_gravity", "200", "800"]);
        let buttons: Vec<u16> = s.steps.iter().map(|s| s.other.0.buttons).collect();
        assert_eq!(buttons, [IN_ATTACK, IN_ATTACK, 0]);
        assert_eq!(s.steps[0].other.0.viewangles.y, 180.0);
        assert_eq!(s.steps[0].other.1, ["usp"]);
        assert_eq!(s.steps[0].cmd.buttons, IN_JUMP);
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
    fn an_impulse_goes_out_once() {
        let s = parse("wait 1\nimpulse 100\nwait 2\n").unwrap();
        let sent: Vec<u8> = s.steps.iter().map(|s| s.cmd.impulse).collect();
        assert_eq!(sent, [0, 100, 0]);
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
            ("wait 8001", "more than"),
            ("repeat 100000\nend\nwait 1", "does not end"),
            ("weapon spoon", "unknown weapon"),
            ("look nan 0", "finite"),
            ("fly 1", "unknown line"),
            ("other fly 1\nwait 1", "unknown line `other fly`"),
            ("map a;quit\nwait 1", "plain word"),
        ] {
            let err = parse(text).unwrap_err();
            assert!(err.contains(needle), "{text:?}: {err}");
        }
    }
}
