//! Many maps one after the other, for `cs-server --check-maps` and `cargo xtask map-check`.
//!
//! Every map runs in a process of its own with a time limit, so that a map that stops the
//! program, or never ends, is one line of the list and not the end of it.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use cs_vfs::{Vfs, VfsConfig};
use serde_json::{Value, json};

use super::{CheckOptions, LogLines, check};

/// The program this runs in.
pub struct Program {
    /// The words before the maps, for the help text.
    pub command: &'static str,
    /// The word that makes the program call [`run_one`]: check one map and print what it found.
    pub one: &'static str,
    /// Whether the sentences about each map are printed below its line.
    pub sentences: bool,
    /// Where the details go when nothing is said.
    pub out: Option<&'static str>,
}

/// The stack a server has too (`cs-server`).
pub const STACK: usize = 8 * 1024 * 1024;

impl Program {
    fn usage(&self) -> String {
        format!(
            "usage: {} <map file or folder>... [--gamedir <Half-Life folder>] [--jobs 4] \
             [--seconds 30] [--bots 10] [--players 16] [--limit 300] [--out <file.json>]",
            self.command
        )
    }
}

#[derive(Debug, Clone)]
struct Options {
    maps: Vec<PathBuf>,
    gamedir: Option<PathBuf>,
    jobs: usize,
    /// Seconds one map may take.
    limit: u64,
    out: Option<PathBuf>,
    check: CheckOptions,
}

fn parse(program: &Program, args: impl Iterator<Item = String>) -> Result<Options, String> {
    let usage = program.usage();
    let mut options = Options {
        maps: Vec::new(),
        gamedir: None,
        jobs: 4,
        limit: 300,
        out: program.out.map(PathBuf::from),
        check: CheckOptions::default(),
    };
    let mut args = args;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value\n{usage}"));
        let number = |text: String| {
            text.parse::<u32>()
                .map_err(|_| format!("{text} is not a number\n{usage}"))
        };
        match arg.as_str() {
            "--gamedir" | "-g" => options.gamedir = Some(value()?.into()),
            "--jobs" => options.jobs = number(value()?)?.clamp(1, 64) as usize,
            "--limit" => options.limit = number(value()?)?.max(1).into(),
            "--seconds" => options.check.seconds = number(value()?)?.into(),
            "--bots" => options.check.bots = number(value()?)?,
            "--players" => options.check.max_clients = number(value()?)?.clamp(1, 32) as u8,
            "--out" => options.out = Some(value()?.into()),
            other if other.starts_with('-') => {
                return Err(format!("unknown argument `{other}`\n{usage}"));
            }
            _ => options.maps.push(arg.into()),
        }
    }
    if options.maps.is_empty() {
        return Err(usage);
    }
    Ok(options)
}

/// The map files of `paths`; a folder stands for the maps right in it.
fn map_files(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for path in paths {
        if !path.is_dir() {
            files.push(path.clone());
            continue;
        }
        let entries = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut maps: Vec<PathBuf> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("bsp")))
            .collect();
        maps.sort();
        files.append(&mut maps);
    }
    Ok(files)
}

/// All maps, several at a time.
pub fn run_many(program: &Program, args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let options = parse(program, args)?;
    let files = map_files(&options.maps)?;
    let myself = std::env::current_exe().map_err(|e| format!("cannot start myself: {e}"))?;
    let queue = Mutex::new(VecDeque::from(files.clone()));
    let results = Mutex::new(Vec::new());
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..options.jobs.min(files.len()) {
            scope.spawn(|| {
                loop {
                    let next = queue
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .pop_front();
                    let Some(file) = next else { break };
                    let result = check_in_process(&myself, program.one, &file, &options);
                    let mut text = line(&result);
                    if program.sentences {
                        text.push_str(&sentences(&result));
                    }
                    println!("{}", printable(&text));
                    results
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(result);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    results.sort_by_key(|r| r["file"].as_str().unwrap_or_default().to_string());
    let bad = |r: &&Value| worst(r) == "error";
    println!(
        "{} in {:.0} s, {} cannot be played as meant.",
        super::count(results.len(), "map", "maps"),
        started.elapsed().as_secs_f64(),
        results.iter().filter(bad).count(),
    );
    if let Some(out) = &options.out {
        let folder = out.parent().unwrap_or(Path::new(""));
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let text = serde_json::to_string_pretty(&results).map_err(|e| e.to_string())?;
        std::fs::write(out, text).map_err(|e| format!("{}: {e}", out.display()))?;
        println!("Details: {}", out.display());
    }
    let failed = results.iter().any(|r| bad(&r));
    Ok(ExitCode::from(u8::from(failed)))
}

/// Starts this program again for one map and reads what it says.
fn check_in_process(program: &Path, one: &str, file: &Path, options: &Options) -> Value {
    let started = Instant::now();
    let mut command = Command::new(program);
    command
        .arg(one)
        .arg(file)
        .arg("--seconds")
        .arg(options.check.seconds.to_string())
        .arg("--bots")
        .arg(options.check.bots.to_string())
        .arg("--players")
        .arg(options.check.max_clients.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(gamedir) = &options.gamedir {
        command.arg("--gamedir").arg(gamedir);
    }
    let mut result = match command.spawn() {
        Ok(child) => watch(child, Duration::from_secs(options.limit)),
        Err(error) => stopped("start", &format!("the check did not start: {error}")),
    };
    result["file"] = json!(file.display().to_string());
    result["map"] = json!(file.file_stem().map(|s| s.to_string_lossy()));
    result["seconds"] = json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    result
}

/// What is known of a map whose check did not come to its end.
fn stopped(stage: &str, why: &str) -> Value {
    json!({
        "numbers": {},
        "log": [],
        "problems": [{
            "severity": "error",
            "topic": "crash",
            "text": format!("The check stopped at the step \"{stage}\". A server would stop too."),
            "details": [why],
        }],
    })
}

fn watch(mut child: Child, limit: Duration) -> Value {
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        return stopped("start", "no output");
    };
    let stage = Mutex::new(String::from("start"));
    std::thread::scope(|scope| {
        let report = scope.spawn(|| {
            let mut report = None;
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(name) = line.strip_prefix("stage ") {
                    *stage.lock().unwrap_or_else(PoisonError::into_inner) = name.to_string();
                } else if let Some(text) = line.strip_prefix("report ") {
                    report = serde_json::from_str::<Value>(text).ok();
                }
            }
            report
        });
        let errors = scope.spawn(|| {
            let mut text = Vec::new();
            // A program that writes without end is cut off, and the rest thrown away.
            let mut err = err;
            let _ = err.by_ref().take(64 * 1024).read_to_end(&mut text);
            let _ = std::io::copy(&mut err, &mut std::io::sink());
            String::from_utf8_lossy(&text).into_owned()
        });
        let end = Instant::now() + limit;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let report = report.join().ok().flatten();
        let errors = errors.join().unwrap_or_default();
        let stage = stage.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match (report, status) {
            (Some(report), _) => report,
            (None, None) => stopped(&stage, &format!("no end after {} s", limit.as_secs())),
            (None, Some(status)) => stopped(&stage, &format!("{status}: {}", errors.trim())),
        }
    })
}

/// This process checks one map.
pub fn run_one(program: &Program, args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let options = parse(program, args)?;
    let log = LogLines::default();
    let subscriber = log.clone();
    tracing::subscriber::set_global_default(subscriber).map_err(|e| e.to_string())?;
    let game = Vfs::discover(options.gamedir.as_deref(), VfsConfig::default())
        .map_err(|e| e.to_string())?;
    let work = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let mut stage = |name: &str| {
                println!("stage {name}");
                let _ = std::io::stdout().flush();
            };
            check(&game, &options.maps[0], &options.check, &log, &mut stage)
        })
        .map_err(|e| e.to_string())?;
    // A panic has written its text already.
    let report = work.join().map_err(|_| String::from("the check failed"))?;
    let mut report = report.to_json();
    if let Some(bytes) = peak_memory() {
        report["numbers"]["memory_mb"] = json!(bytes / (1024 * 1024));
    }
    println!("report {report}");
    Ok(ExitCode::SUCCESS)
}

/// The most memory this process ever held.
#[cfg(windows)]
pub fn peak_memory() -> Option<usize> {
    let counters = winsafe::HPROCESS::GetCurrentProcess()
        .GetProcessMemoryInfo()
        .ok()?;
    Some(counters.PeakWorkingSetSize)
}

#[cfg(not(windows))]
pub fn peak_memory() -> Option<usize> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"))?;
    let kib: usize = line.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kib * 1024)
}

fn problems(result: &Value) -> &[Value] {
    result["problems"].as_array().map_or(&[], Vec::as_slice)
}

fn worst(result: &Value) -> &str {
    let has = |level: &str| problems(result).iter().any(|p| p["severity"] == level);
    ["error", "warning", "note"]
        .into_iter()
        .find(|level| has(level))
        .unwrap_or("ok")
}

/// The names in a map are written by strangers: none of them may steer the terminal.
fn printable(text: &str) -> String {
    let keep = |c: char| c == '\n' || !c.is_control();
    text.chars()
        .map(|c| if keep(c) { c } else { '?' })
        .collect()
}

/// What is wrong, in words, below the line of the map.
fn sentences(result: &Value) -> String {
    let mut text = String::new();
    for problem in problems(result) {
        let word = |name: &str| problem[name].as_str().unwrap_or_default().to_string();
        text.push_str(&format!("\n    {}: {}", word("severity"), word("text")));
        let details = problem["details"].as_array().map_or(&[][..], Vec::as_slice);
        let some: Vec<&str> = details.iter().filter_map(Value::as_str).take(8).collect();
        if !some.is_empty() {
            let more = if details.len() > some.len() {
                ", ..."
            } else {
                ""
            };
            text.push_str(&format!("\n        {}{more}", some.join(", ")));
        }
    }
    text
}

/// One line for one map: how it went, the numbers a server owner asks for, what is wrong.
fn line(result: &Value) -> String {
    let number = |name: &str| result["numbers"][name].as_f64().unwrap_or(0.0);
    let mut topics: Vec<&str> = problems(result)
        .iter()
        .filter(|p| p["severity"] != "note")
        .filter_map(|p| p["topic"].as_str())
        .collect();
    topics.dedup();
    format!(
        "{:8} {:20} {:5.1} s {:4.0} MB | load {:.2} start {:.2} nav {:.2} s, {} areas | {} things, {} models, {} sounds | {} of {} bots walked | {:.0} us a frame | {}",
        worst(result),
        result["map"].as_str().unwrap_or_default(),
        result["seconds"].as_f64().unwrap_or(0.0),
        number("memory_mb"),
        number("load_s"),
        number("start_s"),
        number("nav_s"),
        number("nav_areas"),
        number("entities"),
        number("models"),
        number("sounds"),
        number("bots_walked"),
        number("bots"),
        number("frame_us"),
        topics.join(", "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_say_what_is_wrong_and_cannot_steer_the_terminal() {
        let result = json!({"problems": [{
            "severity": "warning",
            "topic": "sounds",
            "text": "2 sounds are missing.",
            "details": ["a\u{1b}[2J.wav", "b.wav"],
        }]});
        let text = printable(&sentences(&result));
        assert_eq!(
            text,
            "\n    warning: 2 sounds are missing.\n        a?[2J.wav, b.wav"
        );
        assert_eq!(worst(&result), "warning");
    }

    #[test]
    fn arguments_are_files_and_numbers() {
        let program = Program {
            command: "x",
            one: "one",
            sentences: true,
            out: None,
        };
        let parse = |line: &str| parse(&program, line.split(' ').map(String::from));
        let options = parse("a.bsp maps --jobs 0 --bots 3").expect("fine");
        assert_eq!((options.maps.len(), options.jobs), (2, 1));
        assert_eq!(options.check.bots, 3);
        for wrong in [
            "--jobs 2",
            "a.bsp --jobs",
            "a.bsp --bots many",
            "a.bsp --port 1",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
