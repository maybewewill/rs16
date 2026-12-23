//! `cs-probe --feel`: every script against retail and our server at the same time, retail twice
//! for the noise floor, one comparison per script and a summary.

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::compare::{self, Report};
use crate::run::{load_trace, meta_path, rcon, record};
use crate::script::{self, Script};
use crate::trace::Meta;

/// Server settings both sides get before the first script. The update rate is raised so that
/// (almost) every command is answered.
const CVARS: &[&str] = &[
    "sys_ticrate 1000",
    "sv_maxupdaterate 101",
    "sv_maxrate 0",
    "mp_consistency 0",
    "mp_startmoney 16000",
    "mp_freezetime 0",
    "mp_buytime 9",
    "mp_roundtime 9",
    "mp_autoteambalance 0",
    "mp_limitteams 0",
    "mp_friendlyfire 0",
    "bot_quota 0",
];
/// Retail runs per script: the first is compared, the rest are the noise floor.
pub const DEFAULT_RETAIL_RUNS: usize = 2;

pub struct Options {
    pub retail: SocketAddr,
    pub ours: SocketAddr,
    pub scripts: PathBuf,
    pub out: PathBuf,
    /// File with the retail server's rcon password.
    pub rcon_file: PathBuf,
    /// Start this `cs-server` on the port of `ours` and stop it afterwards.
    pub server_exe: Option<PathBuf>,
    pub gamedir: PathBuf,
    /// Keep the retail captures already in `out` when their script has not changed.
    pub reuse_retail: bool,
    /// Only these script names; all when empty.
    pub only: Vec<String>,
    pub retail_runs: usize,
}

/// Our server, stopped when this goes.
struct OurServer(Child);

impl Drop for OurServer {
    fn drop(&mut self) {
        // Only the process started here.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_ours(exe: &Path, opts: &Options, password: &str) -> Result<OurServer, String> {
    let log = std::fs::File::create(opts.out.join("cs-server.log")).map_err(|e| e.to_string())?;
    let errors = log.try_clone().map_err(|e| e.to_string())?;
    let child = Command::new(exe)
        .args(["--map", "de_dust2", "--maxplayers", "8", "-nomaster"])
        .args(["--port", &opts.ours.port().to_string()])
        .args(["-ip", &opts.ours.ip().to_string()])
        .arg("--gamedir")
        .arg(&opts.gamedir)
        .args(["+rcon_password", password, "+sv_lan", "1"])
        .args(["+mp_consistency", "0", "+mp_startmoney", "16000"])
        .args(["+mp_freezetime", "0"])
        .current_dir(&opts.out)
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(errors))
        .spawn()
        .map_err(|e| format!("{}: {e}", exe.display()))?;
    println!("started cs-server, pid {}", child.id());
    let mut server = OurServer(child);
    let start = Instant::now();
    loop {
        if let Ok(Some(status)) = server.0.try_wait() {
            return Err(format!("cs-server ended: {status} (see cs-server.log)"));
        }
        if rcon(opts.ours, password, "status").is_ok_and(|r| !r.is_empty()) {
            return Ok(server);
        }
        if start.elapsed() > Duration::from_secs(60) {
            return Err("cs-server did not answer rcon within 60 s".to_string());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// FNV-1a of the script text: a capture records which version of its script it ran.
fn fingerprint(text: &str) -> u32 {
    text.bytes()
        .filter(|&b| b != b'\r')
        .fold(0x811c_9dc5, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
}

/// Whether `capture` is a finished run of the script tagged `tag`.
fn recorded(capture: &Path, tag: &str) -> bool {
    std::fs::read_to_string(meta_path(capture))
        .ok()
        .and_then(|t| Meta::parse(&t).ok())
        .is_some_and(|m| m.script == tag)
}

/// The scripts to run as (name, tag of this version, script).
fn scripts(opts: &Options) -> Result<Vec<(String, String, Script)>, String> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&opts.scripts)
        .map_err(|e| format!("{}: {e}", opts.scripts.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        if !opts.only.is_empty() && !opts.only.contains(&name) {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let script = script::parse(&text).map_err(|e| format!("{name}: {e}"))?;
        let tag = format!("{name}@{:08x}", fingerprint(&text));
        out.push((name, tag, script));
    }
    if out.is_empty() {
        return Err("no script to run".to_string());
    }
    Ok(out)
}

/// Players the server says are connected (`players :  N active (M max)`).
fn players(status: &str) -> Option<u32> {
    let line = status
        .lines()
        .find(|l| l.trim_start().starts_with("players"))?;
    line.split_once(':')?
        .1
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// A fresh round with nobody left in it, so money, weapons, buy time, entities and what stands
/// in the way are the same for every run.
fn restart(server: SocketAddr, password: &str) -> Result<(), String> {
    let start = Instant::now();
    loop {
        match players(&rcon(server, password, "status")?) {
            Some(0) => break,
            // Our server's `status` names no count over rcon: the probes' `dropclient` has to do.
            None => break,
            Some(n) if start.elapsed() > Duration::from_secs(70) => {
                return Err(format!("{server}: {n} players are still connected"));
            }
            Some(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
    rcon(server, password, "sv_restart 1")?;
    std::thread::sleep(Duration::from_millis(2000));
    Ok(())
}

/// The map a script without a `map` line plays on.
const MAP: &str = "de_dust2";

/// Loads `map` and waits until the server answers from it.
fn load_map(server: SocketAddr, password: &str, map: &str) -> Result<(), String> {
    // The connection may not survive the change; what counts is the map afterwards.
    let _ = rcon(server, password, &format!("changelevel {map}"));
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if rcon(server, password, "status")
            .is_ok_and(|s| s.lines().any(|l| l.starts_with("map") && l.contains(map)))
        {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(60) {
            return Err(format!("{server}: {map} did not load within 60 s"));
        }
    }
}

/// Runs `f` with the settings of `script` on `server`, and puts them back whatever `f` returns.
fn with_cvars<T>(
    server: SocketAddr,
    password: &str,
    script: &Script,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let set = |at: usize| -> Result<(), String> {
        for cvar in &script.cvars {
            rcon(server, password, &format!("{} {}", cvar[0], cvar[at]))?;
        }
        Ok(())
    };
    let result = set(1).and_then(|()| f());
    set(2)?;
    result
}

/// Runs of one capture before giving it up.
const ATTEMPTS: usize = 3;

/// A fresh round and a recorded run, again when the player did not reach its place in time
/// (the spawn is random, and now and then one is awkward to walk from).
fn attempt(
    server: SocketAddr,
    password: &str,
    script: &Script,
    tag: &str,
    capture: &Path,
) -> Result<(), String> {
    let mut tries = 1;
    loop {
        let recorded = with_cvars(server, password, script, || {
            restart(server, password)?;
            record(server, script, tag, capture)
        });
        match recorded {
            Ok(_) => return Ok(()),
            Err(e) if tries < ATTEMPTS && e.starts_with("setup") => {
                println!("{tag}: again: {e}");
                tries += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// The comparison of one script's captures, or why there is none.
fn judge(script: &Script, retail: &[PathBuf], ours: &Path) -> Result<Report, String> {
    let traces = retail
        .iter()
        .map(|p| load_trace(p).map(|t| t.0))
        .collect::<Result<Vec<_>, _>>()?;
    let (ours, _) = load_trace(ours)?;
    let [first, noise @ ..] = traces.as_slice() else {
        return Err("no retail capture".to_string());
    };
    let noise: Vec<_> = noise.iter().collect();
    let mut report = compare::compare(first, &ours, &noise);
    for why in compare::unmet(first, &script.expect) {
        report
            .not_checked
            .push(format!("script precondition failed on retail: {why}"));
    }
    for why in compare::unmet(&ours, &script.expect) {
        report.not_checked.push(format!("on our server: {why}"));
    }
    for (side, trace) in [("retail", first), ("ours", &ours)] {
        for e in trace.errors.iter().take(3) {
            report.not_checked.push(format!("{side} decode error: {e}"));
        }
        let answered = trace.samples.len();
        if (answered as i64) < trace.commands / 2 {
            report.not_checked.push(format!(
                "{side} answered only {answered} of {} commands",
                trace.commands
            ));
        }
    }
    Ok(report)
}

pub fn run(opts: &Options) -> Result<u8, String> {
    let started = Instant::now();
    std::fs::create_dir_all(&opts.out).map_err(|e| format!("{}: {e}", opts.out.display()))?;
    let scripts = scripts(opts)?;
    let password = std::fs::read_to_string(&opts.rcon_file)
        .map_err(|e| format!("{}: {e}", opts.rcon_file.display()))?
        .trim()
        .to_string();
    // Ours gets a password of this run only.
    let ours_password = if opts.server_exe.is_some() {
        format!("feel{}", std::process::id())
    } else {
        password.clone()
    };
    let _server = match &opts.server_exe {
        Some(exe) => Some(start_ours(exe, opts, &ours_password)?),
        None => None,
    };
    for cvar in CVARS {
        rcon(opts.retail, &password, cvar)?;
        rcon(opts.ours, &ours_password, cvar)?;
    }

    let mut summary = String::new();
    let mut worst = 0;
    let mut loaded = MAP.to_string();
    for (name, tag, script) in &scripts {
        let path = |tag: &str| opts.out.join(format!("{name}.{tag}.cs48cap"));
        let retail: Vec<PathBuf> = (1..=opts.retail_runs)
            .map(|i| path(&format!("retail{i}")))
            .collect();
        let ours = path("ours");
        let map = script.map.as_deref().unwrap_or(MAP);
        if loaded != map {
            load_map(opts.retail, &password, map)?;
            load_map(opts.ours, &ours_password, map)?;
            loaded = map.to_string();
        }
        let reuse = opts.reuse_retail && retail.iter().all(|p| recorded(p, tag));
        // The first retail run and ours at the same time, the noise runs after.
        let (first, ours_result) = std::thread::scope(|sc| {
            let mine = sc.spawn(|| attempt(opts.ours, &ours_password, script, tag, &ours));
            let theirs = retail
                .first()
                .filter(|_| !reuse)
                .map(|p| attempt(opts.retail, &password, script, tag, p));
            (theirs, mine.join())
        });
        let mut problems = Vec::new();
        if let Some(Err(e)) = first {
            problems.push(format!("retail: {e}"));
        }
        match ours_result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => problems.push(format!("ours: {e}")),
            Err(_) => problems.push("ours: the run panicked".to_string()),
        }
        for p in retail.iter().skip(1).filter(|_| !reuse) {
            if let Err(e) = attempt(opts.retail, &password, script, tag, p) {
                problems.push(format!("retail noise run: {e}"));
            }
        }
        let report = if problems.is_empty() {
            judge(script, &retail, &ours)
        } else {
            Err(problems.join("; "))
        };
        match report {
            Ok(report) => {
                let text = compare::format(&report);
                let write = |ext: &str, body: &str| {
                    std::fs::write(opts.out.join(format!("{name}.{ext}")), body)
                        .map_err(|e| e.to_string())
                };
                write("diff.txt", &text)?;
                write("diff.json", &compare::to_json(&report))?;
                let line = format!(
                    "{name}: {} rows differ, {} not checked, {} common samples",
                    report.differences(),
                    report.not_checked.len(),
                    report.common
                );
                println!("{line}");
                let _ = writeln!(summary, "{line}");
                worst = worst.max(report.exit_code());
            }
            Err(e) => {
                println!("{name}: NOT CHECKED: {e}");
                let _ = writeln!(summary, "{name}: NOT CHECKED: {e}");
                worst = 2;
            }
        }
    }
    if loaded != MAP {
        load_map(opts.retail, &password, MAP)?;
    }
    let _ = writeln!(
        summary,
        "wall time {:.0} s",
        started.elapsed().as_secs_f64()
    );
    std::fs::write(opts.out.join("summary.txt"), &summary).map_err(|e| e.to_string())?;
    println!(
        "wall time {:.0} s, reports in {}",
        started.elapsed().as_secs_f64(),
        opts.out.display()
    );
    Ok(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_count_is_read_from_status() {
        assert_eq!(
            players("hostname: x\nplayers :  2 active (8 max)\n"),
            Some(2)
        );
        assert_eq!(players("nothing"), None);
    }

    #[test]
    fn the_shipped_scripts_parse_and_stay_short() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts");
        let mut count = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let script = script::parse(&text).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            // Under 20 s of commands each, but for those that wait for a round or the 2 s of a slash.
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let long = ["c4_", "round", "knife_stab", "swim"]
                .iter()
                .any(|p| name.starts_with(p));
            assert!(
                script.steps.len() <= if long { 8000 } else { 2400 },
                "{path:?}: {}",
                script.steps.len()
            );
            count += 1;
        }
        assert!(count >= 13);
    }
}
