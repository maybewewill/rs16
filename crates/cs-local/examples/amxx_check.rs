//! Runs a complete AMX Mod X folder, or our own plugins, on a real map without a network, faster
//! than real time, and prints what the plugins say: whether each loads, the error log, the
//! console, what a player with the original client sees and what that client could not read.
//!
//! `amxx_check <plugins> <game folder> [--map NAME] [--bots N] [--seconds N] [LINE ...]`
//!
//! `<plugins>` is an `addons/amxmodx` folder, a `plugins.toml`, a mod folder or a `.py` file
//! (Python needs `--features mod-py`). Every LINE is typed into the server console; one that
//! starts with `client:` is sent by a client that stands in the game, `wait:N` lets N seconds
//! pass and `soak:N` does the same with one line of figures per minute instead of the messages,
//! while the player walks about and shoots.

use std::path::{Path, PathBuf};

use cs_engine::{ConsoleOutcome, Server, ServerConfig};
use cs_game::CsGame;
use cs_local::{load_server_map, new_server};
use cs_mod_host::{ModdedGame, ServerModHost};
use cs_probe::plain::{PlainCheck, shown};
use cs_probe::{ProbeClient, ProbeConfig, ProbeState};
use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::GoldSrcUserCmd;
use cs_transport::{LoopbackEndpoint, LoopbackHub, PeerAddr};
use cs_vfs::{Vfs, VfsConfig};

const FRAME: f64 = 0.01;
const IN_ATTACK: u16 = 1;
const IN_FORWARD: u16 = 8;

struct Bench {
    vfs: Vfs,
    server: Server<ModdedGame<CsGame>>,
    hub: LoopbackHub,
    probe: ProbeClient<LoopbackEndpoint>,
    now: f64,
    /// Lines of the error log already shown.
    errors: usize,
    prints: usize,
    check: PlainCheck,
    /// Messages the original client could not read.
    problems: usize,
    /// What the player saw since the last command.
    seen: Vec<String>,
    /// The player walks in a circle and shoots now and then.
    playing: bool,
    frame_time: std::time::Duration,
    frames: u32,
}

impl Bench {
    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME) as u32 {
            self.now += FRAME;
            if self.playing && self.probe.state() == &ProbeState::InGame {
                self.play();
            }
            self.probe.pump(self.now);
            let start = std::time::Instant::now();
            self.server.frame(&mut self.hub, self.now);
            self.frame_time += start.elapsed();
            self.frames += 1;
            self.show_log();
            self.read_messages();
        }
    }

    fn play(&mut self) {
        let mut cmd = GoldSrcUserCmd {
            msec: (FRAME * 1000.0) as u8,
            forwardmove: 250.0,
            buttons: IN_FORWARD,
            ..GoldSrcUserCmd::default()
        };
        cmd.viewangles.y = (self.now * 40.0 % 360.0) as f32;
        if self.frames % 300 < 30 {
            cmd.buttons |= IN_ATTACK;
        }
        self.probe.queue_cmd(cmd);
    }

    fn show_log(&mut self) {
        let Some(amxx) = self.server.game().host.amxx_runtime() else {
            return;
        };
        let amxx = amxx.lock().unwrap_or_else(|e| e.into_inner());
        for (kind, lines, shown) in [
            ("error", amxx.state.error_logs(), &mut self.errors),
            ("print", amxx.state.server_prints(), &mut self.prints),
        ] {
            for line in lines.get(*shown..).unwrap_or(lines) {
                println!("{:8.2} {kind}: {}", self.now, line.trim_end());
            }
            *shown = lines.len();
        }
    }

    fn read_messages(&mut self) {
        for msg in self.probe.messages() {
            self.seen.extend(shown(msg));
            if let Some(why) = self.check.problem(msg) {
                println!("{:8.2} NOT READABLE: {why}", self.now);
                self.problems += 1;
            }
        }
        self.probe.clear_messages();
    }

    /// Prints what the player saw; the same line only once, with its count.
    fn show_messages(&mut self) {
        let mut lines: Vec<(String, usize)> = Vec::new();
        for line in self.seen.drain(..) {
            match lines.iter_mut().find(|(l, _)| *l == line) {
                Some((_, count)) => *count += 1,
                None => lines.push((line, 1)),
            }
        }
        for (line, count) in lines {
            println!("         < {count}x {line:?}");
        }
    }

    fn soak(&mut self, seconds: f64) {
        let end = self.now + seconds;
        self.playing = true;
        while self.now + FRAME < end {
            let (frames, spent) = (self.frames, self.frame_time);
            self.run((end - self.now).min(60.0));
            let resmon = self.server.game().host.resmon_snapshot();
            let memory: usize = resmon.iter().map(|m| m.memory_bytes).sum();
            let faults: u64 = resmon.iter().map(|m| m.fault_count).sum();
            let us = (self.frame_time - spent).as_secs_f64() * 1e6;
            println!(
                "{:8.2} {:.0} us a frame, {memory} bytes in {} plugins, {faults} faults, {} edicts, {} lines seen, client {:?}",
                self.now,
                us / f64::from((self.frames - frames).max(1)),
                resmon.len(),
                self.server.edicts().iter_live().count(),
                self.seen.len(),
                self.probe.state(),
            );
            self.seen.clear();
        }
        self.playing = false;
    }

    fn command(&mut self, line: &str) {
        println!("{:8.2} > {line}", self.now);
        if let Some(seconds) = line.strip_prefix("wait:") {
            self.seen.clear();
            self.run(seconds.parse().unwrap_or(1.0));
            self.show_messages();
            return;
        }
        if let Some(seconds) = line.strip_prefix("soak:") {
            self.soak(seconds.parse().unwrap_or(60.0));
            return;
        }
        if let Some(line) = line.strip_prefix("client:") {
            self.seen.clear();
            self.probe.send_stringcmd(line);
            self.run(1.0);
            self.show_messages();
            return;
        }
        match self.server.console_command(line) {
            ConsoleOutcome::Output(text) => print!("{text}"),
            ConsoleOutcome::ChangeLevel(map) => match load_server_map(&self.vfs, &map) {
                Ok(map) => self.server.change_map(map),
                Err(e) => println!("{e}"),
            },
            ConsoleOutcome::Quit => {}
        }
        self.show_log();
        self.run(0.2);
    }
}

fn main() -> Result<(), String> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .init();
    let mut args = std::env::args().skip(1);
    let mut dirs = Vec::new();
    let (mut map, mut bots, mut seconds) = ("de_dust2".to_string(), 4u8, 10.0);
    let mut lines = Vec::new();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--map" => map = value()?,
            "--bots" => bots = value()?.parse().map_err(|_| "--bots: not a number")?,
            "--seconds" => seconds = value()?.parse().map_err(|_| "--seconds: not a number")?,
            _ if dirs.len() < 2 => dirs.push(PathBuf::from(arg)),
            _ => lines.push(arg),
        }
    }
    let [plugins, game] = &dirs[..] else {
        return Err("usage: amxx_check <plugins> <game folder> [LINE ...]".to_string());
    };
    let mut bench = start(plugins, game, &map, bots)?;
    bench.show_log();
    bench.probe.connect();
    while bench.now < 5.0 && bench.probe.state() != &ProbeState::InGame {
        bench.run(FRAME);
    }
    println!("client: {:?}", bench.probe.state());
    bench.probe.send_stringcmd("jointeam 2");
    bench.run(0.5);
    bench.probe.send_stringcmd("joinclass 1");
    bench.run(seconds);
    bench.show_messages();
    for line in &lines {
        bench.command(line);
    }
    println!(
        "{} frames, {:.0} us each",
        bench.frames,
        bench.frame_time.as_secs_f64() * 1e6 / f64::from(bench.frames.max(1))
    );
    println!(
        "{} messages the original client could not read, {} parse errors",
        bench.problems,
        bench.probe.stats().parse_errors
    );
    for m in bench.server.game().host.list_mods() {
        println!("{} {}: {:?}", m.id, m.version, m.status);
    }
    Ok(())
}

fn load(host: &mut ServerModHost, plugins: &Path, vfs: &Vfs) -> Result<(), String> {
    #[cfg(feature = "mod-py")]
    cs_mod_py::attach_python_runtime(host);
    let is = |e: &str| plugins.extension().is_some_and(|x| x == e);
    if is("toml") {
        host.load_plugins_toml(plugins)?;
    } else if is("py") {
        host.load_python_file(plugins)?;
    } else if plugins.join("mod.toml").is_file() {
        let package = cs_mod_host::load_package_dir(plugins).map_err(|e| e.to_string())?;
        host.load_package(package)?;
    } else {
        let game_dirs = ["cstrike", "valve"].map(|d| vfs.root().join(d));
        let listed = host.load_amxx_install(plugins, game_dirs.to_vec());
        println!("plugins in the list: {listed}");
    }
    Ok(())
}

fn start(plugins: &Path, game: &Path, map: &str, bots: u8) -> Result<Bench, String> {
    let vfs = Vfs::discover(Some(game), VfsConfig::default()).map_err(|e| e.to_string())?;
    let mut host = ServerModHost::new();
    load(&mut host, plugins, &vfs)?;
    let mut cs = CsGame::new();
    cs.enable_cvar_bot_quota();
    let cfg = ServerConfig {
        max_clients: 16,
        ..ServerConfig::default()
    };
    let mut server = new_server(
        cfg,
        load_server_map(&vfs, map)?,
        ModdedGame::new(cs, host),
        &vfs,
    );
    server.set_cvar("bot_quota", &bots.to_string());
    // The probe has no files to check.
    server.set_cvar("mp_consistency", "0");
    let hub = LoopbackHub::new();
    let endpoint = hub.connect();
    let probe = ProbeConfig {
        name: "Tester".to_string(),
        steam_id: 76_561_197_960_265_728 + u64::from(endpoint.id()),
        cdkey_md5_hex: md5_hex(b"tester"),
    };
    let mut probe = ProbeClient::new(endpoint, PeerAddr::Loopback(0), probe);
    probe.set_userinfo("_vgui_menus", "0");
    Ok(Bench {
        vfs,
        server,
        hub,
        probe,
        now: 0.0,
        errors: 0,
        prints: 0,
        check: PlainCheck::default(),
        problems: 0,
        seen: Vec::new(),
        playing: false,
        frame_time: std::time::Duration::ZERO,
        frames: 0,
    })
}
