//! `gameconfig.inc`: the offsets and keys of the data files under `data/gamedata`.
//!
//! The offsets are those for Windows, as everywhere in this crate. Signatures and addresses are
//! places in the code of the original game, which is not here: no address is ever found.

use std::collections::HashMap;

use crate::containers::Handles;
use crate::files::AmxxFs;
use crate::natives::AmxxHostState;
use crate::players::put;
use crate::table::StateFn;
use crate::textparse::{Event, read_smc, smc_error_text};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

const DATA: &str = "addons/amxmodx/data";
const MASTER: &str = "master.games.txt";
const GAME: &str = "cstrike";
const PLATFORM: &str = "windows";
/// A dedicated and a listen server.
const ENGINES: [&str; 2] = ["engine_ds", "engine_ls"];

#[derive(Debug, Default)]
pub(crate) struct GameConfig {
    offsets: HashMap<String, i32>,
    class_offsets: HashMap<(String, String), i32>,
    keys: HashMap<String, String>,
}

#[derive(Debug)]
pub(crate) struct GameConfigs(Handles<GameConfig>);

impl Default for GameConfigs {
    fn default() -> Self {
        Self(Handles::new("game config"))
    }
}

/// What the `game` and `engine` lines of a section say about this server.
#[derive(Debug, Default)]
struct Conditions {
    game: Option<bool>,
    engine: Option<bool>,
}

impl Conditions {
    fn line(&mut self, key: &str, value: &str) {
        match key {
            "game" => *self.game.get_or_insert(false) |= value == GAME,
            "engine" => *self.engine.get_or_insert(false) |= ENGINES.contains(&value),
            _ => {}
        }
    }

    /// Whether one was given and none was missed.
    fn met(&self) -> bool {
        self.game != Some(false)
            && self.engine != Some(false)
            && (self.game.is_some() || self.engine.is_some())
    }
}

/// An open section of a data file.
#[derive(Debug)]
enum Section {
    Games,
    Game { default: bool, skipped: bool },
    Supported(Conditions),
    Class(String),
    Classes,
    Offsets,
    Offset { name: String, at: Option<i32> },
    Keys,
    Ignored,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `atoi`: also `0x` numbers, for the original reads these with `strtol`.
fn number(value: &str) -> i32 {
    match value.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).unwrap_or(0) as i32,
        None => value.trim().parse().unwrap_or(0),
    }
}

impl GameConfig {
    fn open(files: &AmxxFs, data: &str, name: &str) -> Result<Self, String> {
        let mut config = Self::default();
        let folder = format!("{data}/gamedata/{name}");
        let Some(master) = files.read(&format!("{folder}/{MASTER}")) else {
            config.read(files, &format!("{folder}.txt"))?;
            let custom = format!("{data}/gamedata/custom/{name}.txt");
            if files.read_path(&custom).is_some() {
                config.read(files, &custom)?;
            }
            return Ok(config);
        };
        for file in listed_files(&master)? {
            config.read(files, &format!("{folder}/{file}"))?;
        }
        let custom = format!("{folder}/custom");
        for file in files.names(&custom) {
            if file.ends_with(".txt") {
                config.read(files, &format!("{custom}/{file}"))?;
            }
        }
        Ok(config)
    }

    fn read(&mut self, files: &AmxxFs, path: &str) -> Result<(), String> {
        let data = files.read(path).ok_or_else(|| smc_error_text(1))?;
        self.parse(&data)
    }

    fn parse(&mut self, data: &[u8]) -> Result<(), String> {
        let mut open: Vec<Section> = Vec::new();
        let (error, ..) = read_smc(data, |event, _| {
            match event {
                Event::RawLine(_) => {}
                Event::Section(name) => {
                    let next = Self::enter(&mut open, &text(&name));
                    open.push(next);
                }
                Event::Pair(key, value) => self.pair(&mut open, &text(&key), &text(&value)),
                Event::End => self.leave(&mut open),
            }
            Ok(true)
        });
        match error {
            0 => Ok(()),
            error => Err(smc_error_text(error)),
        }
    }

    /// The section `name` inside the open ones.
    fn enter(open: &mut [Section], name: &str) -> Section {
        let class = matches!(open, [.., Section::Class(_)]);
        match (open.last_mut(), name) {
            (None, "Games") => Section::Games,
            (Some(Section::Games), "*" | "#default" | GAME) => Section::Game {
                default: name == "#default",
                skipped: false,
            },
            (Some(Section::Game { skipped, .. }), _) if *skipped => Section::Ignored,
            (Some(Section::Game { default: true, .. }), "#supported") => {
                Section::Supported(Conditions::default())
            }
            // The rest of the section is for one build of the original game, by its checksum.
            (Some(Section::Game { skipped, .. }), "CRC") => {
                *skipped = true;
                Section::Ignored
            }
            (Some(Section::Game { .. }), "Classes") => Section::Classes,
            (Some(Section::Classes), _) => Section::Class(name.to_string()),
            (Some(Section::Game { .. } | Section::Class(_)), "Offsets") => Section::Offsets,
            (Some(Section::Game { .. }), "Keys") if !class => Section::Keys,
            (Some(Section::Offsets), _) => Section::Offset {
                name: name.to_string(),
                at: None,
            },
            _ => Section::Ignored,
        }
    }

    fn pair(&mut self, open: &mut [Section], key: &str, value: &str) {
        match open.last_mut() {
            Some(Section::Supported(conditions)) => conditions.line(key, value),
            Some(Section::Offset { at, .. }) if key == PLATFORM => *at = Some(number(value)),
            Some(Section::Keys) => {
                self.keys.insert(key.to_string(), value.to_string());
            }
            _ => {}
        }
    }

    fn leave(&mut self, open: &mut Vec<Section>) {
        match open.pop() {
            Some(Section::Supported(conditions)) if !conditions.met() => {
                if let Some(Section::Game { skipped, .. }) = open.last_mut() {
                    *skipped = true;
                }
            }
            Some(Section::Offset { name, at: Some(at) }) => {
                let class = open.iter().rev().find_map(|s| match s {
                    Section::Class(class) => Some(class.clone()),
                    _ => None,
                });
                match class {
                    Some(class) => self.class_offsets.insert((class, name), at),
                    None => self.offsets.insert(name, at),
                };
            }
            _ => {}
        }
    }
}

/// The files a `master.games.txt` names for this game and engine.
fn listed_files(master: &[u8]) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    let mut level = 0;
    let mut current = (String::new(), Conditions::default());
    let (error, ..) = read_smc(master, |event, _| {
        match event {
            Event::RawLine(_) => {}
            Event::Section(name) => {
                level += 1;
                if level == 2 {
                    current = (text(&name), Conditions::default());
                }
            }
            Event::Pair(key, value) if level == 2 => current.1.line(&text(&key), &text(&value)),
            Event::Pair(..) => {}
            Event::End => {
                if level == 2 && current.1.met() {
                    files.push(std::mem::take(&mut current.0));
                }
                level -= 1;
            }
        }
        Ok(true)
    });
    match error {
        0 => Ok(files),
        error => Err(smc_error_text(error)),
    }
}

fn fail<T>(text: String) -> Result<T, AmxError> {
    Err(AmxError::Native(text))
}

fn config<'s>(s: &'s mut AmxxHostState, vm: &PawnVm, p: i32) -> Result<&'s GameConfig, AmxError> {
    let handle = vm.param(p, 1)?;
    match s.game_configs.0.get(handle) {
        Ok(config) => Ok(config),
        Err(_) => fail(format!("Invalid game config handle {handle}")),
    }
}

fn load(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    let name = vm.param_string(p, 1)?;
    let data = s.localinfo.get("amxx_datadir").map_or(DATA, String::as_str);
    match GameConfig::open(&s.fs, data, &name) {
        Ok(config) => Ok(s.game_configs.0.add(config)),
        Err(why) => fail(format!("Unable to open {name}: {why}")),
    }
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("LoadGameConfigFile", load),
    ("GameConfGetOffset", |s, vm, p| {
        let key = vm.param_string(p, 2)?;
        Ok(config(s, vm, p)?.offsets.get(&key).copied().unwrap_or(-1))
    }),
    ("GameConfGetClassOffset", |s, vm, p| {
        let member = (vm.param_string(p, 2)?, vm.param_string(p, 3)?);
        let offsets = &config(s, vm, p)?.class_offsets;
        Ok(offsets.get(&member).copied().unwrap_or(-1))
    }),
    ("GameConfGetKeyValue", |s, vm, p| {
        let key = vm.param_string(p, 2)?;
        let Some(value) = config(s, vm, p)?.keys.get(&key) else {
            return Ok(0);
        };
        put(vm, p, 3, value.as_bytes())?;
        Ok(1)
    }),
    // 0: not found.
    ("GameConfGetAddress", |s, vm, p| config(s, vm, p).map(|_| 0)),
    ("CloseGameConfigFile", |s, vm, p| {
        s.game_configs.0.destroy(vm, p)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with every brace on its own line, and `;` for the end of a line.
    fn lines(text: &str) -> Vec<u8> {
        let text = text.replace('{', "\n{\n").replace('}', "\n}\n");
        text.replace(';', "\n").into_bytes()
    }

    #[test]
    fn the_parts_for_this_game_are_read() {
        let mut c = GameConfig::default();
        let data = lines(
            r##""Games" {
            "#default" {
                "#supported" { "game" "cstrike" ; "game" "czero" ; }
                "Offsets" { "one" { "windows" "4" ; "linux" "9" ; } "two" { "linux" "5" ; } }
                "Classes" { "CThing" { "Offsets" { "m_iOne" { "type" "integer" ; "windows" "0x10" ; } } } }
            }
            "dod" { "Offsets" { "one" { "windows" "7" ; } } }
            "cstrike" { "Keys" { "Name" "Value" ; } }
            "*" { "CRC" { "server" { "windows" "6BF63A24" ; } } "Offsets" { "one" { "windows" "8" ; } } }
        }"##,
        );
        assert_eq!(c.parse(&data), Ok(()));
        assert_eq!(c.offsets.len(), 1);
        assert_eq!(c.offsets["one"], 4);
        assert_eq!(c.class_offsets[&("CThing".into(), "m_iOne".into())], 16);
        assert_eq!(c.keys["Name"], "Value");
        let other = lines(
            r##""Games" { "#default" { "#supported" { "game" "dod" ; }
            "Offsets" { "one" { "windows" "4" ; } } } }"##,
        );
        let mut c = GameConfig::default();
        assert_eq!(c.parse(&other), Ok(()));
        assert!(c.offsets.is_empty());
        assert!(c.parse(&lines("\"Games\" {")).is_err());
    }

    #[test]
    fn a_master_file_names_the_files_of_a_game() {
        let data = lines(
            r#""Game Master" {
            "a.txt" { "game" "cstrike" ; "game" "czero" ; }
            "b.txt" { "game" "dod" ; }
            "c.txt" { "engine" "engine_ds" ; "engine" "engine_ls" ; }
        }"#,
        );
        assert_eq!(
            listed_files(&data),
            Ok(vec!["a.txt".into(), "c.txt".into()])
        );
    }
}
