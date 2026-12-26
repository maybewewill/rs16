//! Tries a map as a server owner would: loads it, starts a server on it, lets bots play and says
//! in plain sentences what is wrong with it.
//!
//! A map comes from strangers, so whoever calls this for many maps should do it in a process of
//! its own for each: what the map breaks in the program is then one more line of the report.

mod files;
mod log;
pub mod many;
mod play;
mod shape;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use cs_assets::bsp::BspMap;
use cs_engine::ServerMap;
use cs_vfs::Vfs;
use serde_json::{Map, Value, json};

pub use log::LogLines;

/// How bad a problem is for a server owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Worth knowing, nothing to do.
    Note,
    /// The map can be played, something of it is missing or wrong.
    Warning,
    /// The map cannot be played as it is meant.
    Error,
}

/// Something that is wrong with the map.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub severity: Severity,
    /// One word for lists: `entities`, `sounds`, `limits`, ...
    pub topic: &'static str,
    /// A sentence for the owner of the server.
    pub text: String,
    /// Names and places.
    pub details: Vec<String>,
}

/// What the check found.
#[derive(Debug, Default)]
pub struct Report {
    pub problems: Vec<Problem>,
    /// Counts and times, by name.
    pub numbers: Map<String, Value>,
    /// Lines of the log with how often they came.
    pub log: Vec<(String, usize)>,
}

impl Report {
    fn number(&mut self, name: &str, value: impl Into<Value>) {
        self.numbers.insert(name.to_string(), value.into());
    }

    fn seconds(&mut self, name: &str, since: Instant) {
        let millis = since.elapsed().as_secs_f64() * 1000.0;
        self.number(name, millis.round() / 1000.0);
    }

    fn problem(
        &mut self,
        severity: Severity,
        topic: &'static str,
        text: impl Into<String>,
        details: Vec<String>,
    ) {
        self.problems.push(Problem {
            severity,
            topic,
            text: text.into(),
            details,
        });
    }

    pub fn to_json(&self) -> Value {
        let problems: Vec<Value> = self
            .problems
            .iter()
            .map(|p| {
                json!({
                    "severity": match p.severity {
                        Severity::Note => "note",
                        Severity::Warning => "warning",
                        Severity::Error => "error",
                    },
                    "topic": p.topic,
                    "text": p.text,
                    "details": p.details,
                })
            })
            .collect();
        json!({ "problems": problems, "numbers": self.numbers, "log": self.log })
    }
}

/// `1 texture is`, `2 textures are`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[derive(Debug, Clone)]
pub struct CheckOptions {
    /// Seconds of the game that are played.
    pub seconds: f64,
    pub bots: u32,
    pub max_clients: u8,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            seconds: 30.0,
            bots: 10,
            max_clients: 16,
        }
    }
}

/// Checks the map in `file`. `game` has the files of the game. `stage` hears what is being done,
/// so that a caller knows where it was when it stopped.
pub fn check(
    game: &Vfs,
    file: &Path,
    options: &CheckOptions,
    log: &LogLines,
    stage: &mut dyn FnMut(&str),
) -> Report {
    let mut report = Report::default();
    stage("read");
    let name = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let raw = match std::fs::read(file) {
        Ok(raw) => raw,
        Err(error) => {
            let text = format!("The file cannot be read: {error}.");
            report.problem(Severity::Error, "file", text, Vec::new());
            return report;
        }
    };
    report.number("bytes", raw.len());

    stage("load");
    let start = Instant::now();
    let bsp = match BspMap::parse(&name, &raw, game) {
        Ok(bsp) => Arc::new(bsp),
        Err(error) => {
            let text = format!("The file is not a map this game can load: {error}.");
            report.problem(Severity::Error, "file", text, Vec::new());
            return report;
        }
    };
    let server_map = ServerMap::from_bsp(&name, &raw, Arc::clone(&bsp));
    report.seconds("load_s", start);

    stage("shape");
    shape::check(&bsp, &raw, &mut report);
    stage("files");
    files::check_map(game, &bsp, &mut report);
    files::check_loading(log.take(), &mut report);
    let Some(server_map) = server_map else {
        let text = "The file is not a map this game can load: its header is damaged.";
        report.problem(Severity::Error, "file", text, Vec::new());
        return report;
    };
    play::check(game, server_map, &bsp, options, &mut report, stage);
    report.log = log.take();
    report
}
