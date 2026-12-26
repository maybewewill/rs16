//! `cargo xtask map-damage`: breaks maps in many ways and tries each one with a server and players
//! on it. A number of a case always gives the same broken file, so a fault found can be run again.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use cs_assets::test_maps::{self, damage};
use cs_local::map_check::many::{STACK, peak_memory};
use cs_local::map_check::{CheckOptions, LogLines, check};

/// The word that makes this process try some of the cases.
pub const SOME: &str = "map-damage-some";

/// Seconds without a new line after which a case counts as hanging. The mesh of a big map alone
/// takes a debug build more than thirty.
const HANGS: Duration = Duration::from_secs(90);
/// A case that takes longer is told of, it does not count as a fault.
const SLOW: Duration = Duration::from_secs(15);
/// Memory a broken map may bring a server to.
const MEMORY: usize = 1536 * 1024 * 1024;

const USAGE: &str = "usage: cargo xtask map-damage [map file]... [--count 1000] [--from 0] [--jobs 4] \
                     [--seconds 1]\nWithout a map the ones made in code are taken.";

struct Options {
    maps: Vec<PathBuf>,
    from: u64,
    count: u64,
    jobs: u64,
    seconds: u32,
    folder: PathBuf,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        maps: Vec::new(),
        from: 0,
        count: 1000,
        jobs: 4,
        seconds: 1,
        folder: std::env::temp_dir().join(format!("map_damage_{}", std::process::id())),
    };
    let mut args = args;
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            options.maps.push(arg.into());
            continue;
        }
        let value = args.next().ok_or(format!("{arg} needs a value\n{USAGE}"))?;
        let number = || {
            let number = value.parse::<u32>();
            number.map_err(|_| format!("{value} is not a number\n{USAGE}"))
        };
        match arg.as_str() {
            "--from" => options.from = number()?.into(),
            "--count" => options.count = number()?.into(),
            "--jobs" => options.jobs = number()?.clamp(1, 64).into(),
            "--seconds" => options.seconds = number()?,
            "--folder" => options.folder = value.into(),
            _ => return Err(format!("unknown argument `{arg}`\n{USAGE}")),
        }
    }
    Ok(options)
}

/// `map-damage`: every job is a process that is started again after a case that ended it.
pub fn run(args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let options = parse(args)?;
    if let Some(missing) = options.maps.iter().find(|path| !path.is_file()) {
        return Err(format!("{}: no such file", missing.display()));
    }
    let program = std::env::current_exe().map_err(|e| format!("cannot start myself: {e}"))?;
    std::fs::create_dir_all(&options.folder).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let (sender, faults) = mpsc::channel();
    std::thread::scope(|scope| {
        for job in 0..options.jobs {
            let (sender, program, options) = (sender.clone(), &program, &options);
            scope.spawn(move || {
                let mut next = options.from + job;
                while next < options.from + options.count {
                    let child = start(program, options, next, job);
                    let (done, fault) = match child {
                        Ok(child) => watch(child, next),
                        Err(error) => (u64::MAX, Some(error.to_string())),
                    };
                    if let Some(fault) = fault {
                        println!("case {done}: {fault}");
                        let _ = sender.send((done, fault));
                    } else {
                        break;
                    }
                    next = done.saturating_add(options.jobs);
                }
            });
        }
        drop(sender);
    });
    let faults: BTreeMap<u64, String> = faults.into_iter().collect();
    println!(
        "{} broken maps in {:.0} s, {} stopped the program{}",
        options.count,
        started.elapsed().as_secs_f64(),
        faults.len(),
        faults.keys().map(|n| format!(" {n}")).collect::<String>(),
    );
    let _ = std::fs::remove_dir_all(&options.folder);
    Ok(ExitCode::from(u8::from(!faults.is_empty())))
}

fn start(program: &Path, options: &Options, from: u64, job: u64) -> std::io::Result<Child> {
    let left = options.from + options.count - from;
    Command::new(program)
        .arg(SOME)
        .args(&options.maps)
        .args(["--from", &from.to_string()])
        .args(["--count", &left.to_string()])
        .args(["--jobs", &options.jobs.to_string()])
        .args(["--seconds", &options.seconds.to_string()])
        .arg("--folder")
        .arg(options.folder.join(job.to_string()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// Reads along until the process ends: the last case, and what went wrong with it.
fn watch(mut child: Child, first: u64) -> (u64, Option<String>) {
    let (Some(out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) else {
        return (first, Some("no output".to_string()));
    };
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = err.by_ref().take(64 * 1024).read_to_end(&mut text);
        let _ = std::io::copy(&mut err, &mut std::io::sink());
        String::from_utf8_lossy(&text).trim().to_string()
    });
    let (sender, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let (mut case, mut stage) = (first, String::new());
    let hangs = loop {
        match lines.recv_timeout(HANGS) {
            Ok(line) => {
                if let Some(number) = line.strip_prefix("case ") {
                    case = number.parse().unwrap_or(case);
                } else if let Some(name) = line.strip_prefix("stage ") {
                    stage = name.to_string();
                } else {
                    println!("{line}");
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break true,
            Err(mpsc::RecvTimeoutError::Disconnected) => break false,
        }
    };
    if hangs {
        let _ = child.kill();
    }
    let status = child.wait();
    let errors = errors.join().unwrap_or_default();
    let fault = match status {
        _ if hangs => Some(format!("no end at \"{stage}\"")),
        Ok(status) if status.success() => None,
        Ok(status) => Some(format!("{status} at \"{stage}\": {errors}")),
        Err(error) => Some(error.to_string()),
    };
    (case, fault)
}

/// `map-damage-some`: this process tries every `jobs`th case. The first that panics ends it.
pub fn run_some(args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let options = parse(args)?;
    let mut maps = Vec::new();
    for path in &options.maps {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        maps.push((name.into_owned(), bytes));
    }
    if maps.is_empty() {
        let own = test_maps::all();
        maps.extend(own.iter().map(|m| (m.name.to_string(), m.source.compile())));
    }
    std::fs::create_dir_all(&options.folder).map_err(|e| e.to_string())?;
    let game = test_maps::game_with([]);
    let work = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let step = usize::try_from(options.jobs).unwrap_or(1);
            for case in (options.from..options.from + options.count).step_by(step) {
                say(&format!("case {case}"));
                let (name, whole) = &maps[(case % maps.len() as u64) as usize];
                let file = options.folder.join(format!("{name}.bsp"));
                if std::fs::write(&file, damage(whole, case)).is_err() {
                    continue;
                }
                let started = Instant::now();
                let options = CheckOptions {
                    seconds: options.seconds.into(),
                    bots: 4,
                    max_clients: 8,
                };
                let log = LogLines::default();
                let _guard = tracing::subscriber::set_default(log.clone());
                check(&game, &file, &options, &log, &mut |name| {
                    say(&format!("stage {name}"));
                });
                let _ = std::fs::remove_file(&file);
                if started.elapsed() > SLOW {
                    let seconds = started.elapsed().as_secs();
                    say(&format!("{name}, case {case}, took {seconds} s"));
                }
                if peak_memory().is_some_and(|bytes| bytes > MEMORY) {
                    eprintln!("more than {} MB of memory", MEMORY >> 20);
                    return false;
                }
            }
            true
        })
        .map_err(|e| e.to_string())?;
    // A panic has written its text already.
    Ok(ExitCode::from(u8::from(!work.join().unwrap_or(false))))
}

/// `made-maps`: writes the maps made in code to a folder, to walk through them in a game.
pub fn write_made(mut args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let folder = args.next().ok_or("usage: cargo xtask made-maps <folder>")?;
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    for map in test_maps::all() {
        let file = folder.join(format!("{}.bsp", map.name));
        std::fs::write(&file, map.source.compile())
            .map_err(|e| format!("{}: {e}", file.display()))?;
        say(&file.display().to_string());
    }
    Ok(ExitCode::SUCCESS)
}

fn say(line: &str) {
    println!("{line}");
    let _ = std::io::stdout().flush();
}
