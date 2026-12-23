//! Runs a script against a live server: the scripted player and an observer on its team, one
//! command a packet on a virtual 10 ms clock paced against real time.

use std::collections::{BTreeMap, VecDeque};
use std::io::Write as _;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::GoldSrcUserCmd;
use cs_transport::{PeerAddr, UdpTransport};

use crate::script::{Act, CMD_MSEC, Script, Step, Team, Waypoint};
use crate::trace::{Meta, Trace};
use crate::{CaptureWriter, ProbeClient, ProbeConfig, ProbeState, read_capture};

/// The `goto` radius at and under which arriving means standing still inside it.
const PRECISE: f32 = 2.0;
/// Virtual seconds between ticks: just over the `cl_cmdrate` 100 interval, so every tick sends
/// exactly one packet.
const DT: f64 = 0.010_001;
/// Ticks between two setup string commands.
const JOIN_GAP: u32 = 30;
/// Ticks a player may take to join and walk to its place.
const SETUP_LIMIT: u32 = 2000;
/// Commands before the sync in which the step sound timer (41 commands long) is caught and set.
const STEP_TIMER: u32 = 90;
/// Step sound timer at the sync.
const STEP_TIMER_START: i32 = 300;
/// Commands to stay in the spawn when both teams get their first player.
const COMMENCE: u32 = 800;
/// Ticks a player stands at a waypoint before it presses the use key, and after it.
const USE_AT: u32 = 20;
/// Ticks from one jump to the next on the way to a `hop` waypoint.
const HOP: u32 = 90;
/// Ticks at rest before a player counts as settled.
const SETTLE: u32 = 30;
/// Idle ticks after the last scripted command.
const TAIL: u32 = 50;
const FL_ONGROUND: u32 = 1 << 9;

/// The capture of the observer that belongs to `capture`.
pub fn observer_path(capture: &Path) -> PathBuf {
    capture.with_extension("obs.cs48cap")
}

pub fn meta_path(capture: &Path) -> PathBuf {
    capture.with_extension("meta")
}

fn read_records(path: &Path) -> Result<Vec<crate::CaptureRecord>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    read_capture(&bytes).map_err(|e| format!("{}: unreadable capture: {e}", path.display()))
}

/// The trace of a capture that [`record`] wrote.
pub fn load_trace(capture: &Path) -> Result<(Trace, Meta), String> {
    let meta_file = meta_path(capture);
    let meta = std::fs::read_to_string(&meta_file)
        .map_err(|e| format!("{}: {e} (not a scripted capture?)", meta_file.display()))?;
    let meta = Meta::parse(&meta)?;
    let records = read_records(capture)?;
    let observer = if meta.observer_slot == 0 {
        Vec::new()
    } else {
        read_records(&observer_path(capture))?
    };
    Ok((crate::trace::extract(&records, &meta, &observer), meta))
}

/// One remote console command (`challenge rcon`, then `rcon`); returns the reply.
pub fn rcon(server: SocketAddr, password: &str, command: &str) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("rcon {server}: {e}");
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(fail)?;
    socket.connect(server).map_err(fail)?;
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(fail)?;
    socket
        .send(b"\xff\xff\xff\xffchallenge rcon\n")
        .map_err(fail)?;
    let mut buf = [0u8; 8192];
    let n = socket.recv(&mut buf).map_err(fail)?;
    let text = String::from_utf8_lossy(buf.get(4..n).unwrap_or_default()).into_owned();
    let challenge = text
        .split_whitespace()
        .nth(2)
        .map(|w| w.trim_end_matches('\0'))
        .ok_or(format!("rcon {server}: no challenge"))?;
    let mut packet = b"\xff\xff\xff\xff".to_vec();
    writeln!(packet, "rcon {challenge} \"{password}\" {command}").map_err(fail)?;
    socket.send(&packet).map_err(fail)?;
    socket
        .set_read_timeout(Some(Duration::from_millis(300)))
        .map_err(fail)?;
    let mut reply = String::new();
    while let Ok(n) = socket.recv(&mut buf) {
        reply.push_str(&String::from_utf8_lossy(buf.get(5..n).unwrap_or_default()));
    }
    if reply.contains("Bad rcon_password") {
        return Err(format!("rcon {server}: bad password"));
    }
    Ok(reply)
}

#[derive(PartialEq)]
enum Phase {
    Connecting,
    Joining,
    Walking,
    Ready,
}

/// One connected player.
struct Bot {
    probe: ProbeClient<UdpTransport>,
    name: &'static str,
    phase: Phase,
    join: VecDeque<String>,
    path: VecDeque<Waypoint>,
    /// What to do at a waypoint, by its number; `reached` of them are behind.
    acts: BTreeMap<usize, Act>,
    reached: usize,
    /// Ticks since the act of the next waypoint began.
    acting: u32,
    /// Ticks in game.
    ticks: u32,
    still: u32,
    /// Best distance to the waypoint and ticks since it improved.
    best: (f32, u32),
    angles: [f32; 3],
    /// Virtual time of the last pump.
    now: f64,
    /// Commands of 0 ms since the last one with a time, see [`Bot::hold_step_timer`].
    frozen: Option<u32>,
}

/// Leaves the server however the run ended: a client that just stops sending stays in the game
/// until the server times it out, in the way of the next run.
impl Drop for Bot {
    fn drop(&mut self) {
        self.probe.send_stringcmd("dropclient");
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(10));
            self.now += DT;
            self.probe.pump(self.now);
        }
    }
}

impl Bot {
    fn pump(&mut self, now: f64) {
        self.now = now;
        self.probe.pump(now);
    }

    fn new(
        server: SocketAddr,
        name: &'static str,
        capture: &Path,
        team: Team,
        angles: [f32; 3],
        path: &[Waypoint],
    ) -> Result<Self, String> {
        let transport = UdpTransport::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
        let cfg = ProbeConfig {
            name: name.to_string(),
            steam_id: 76_561_197_960_265_729 + u64::from(name == "observer"),
            cdkey_md5_hex: md5_hex(name.as_bytes()),
        };
        let mut probe = ProbeClient::new(transport, PeerAddr::Udp(server), cfg);
        probe.set_userinfo("cl_updaterate", "101");
        probe.set_userinfo("rate", "100000");
        let writer =
            CaptureWriter::create(capture).map_err(|e| format!("{}: {e}", capture.display()))?;
        probe.set_capture(writer);
        probe.connect();
        Ok(Self {
            probe,
            name,
            phase: Phase::Connecting,
            join: team.join_commands().map(String::from).into(),
            path: path.iter().copied().collect(),
            acts: BTreeMap::new(),
            reached: 0,
            acting: 0,
            ticks: 0,
            still: 0,
            best: (f32::INFINITY, 0),
            angles,
            now: 0.0,
            frozen: None,
        })
    }

    fn alive(&self) -> bool {
        self.probe
            .client_data()
            .is_some_and(|c| c.health > 0.0 && c.deadflag == 0 && c.weapons != 0 && c.iuser1 == 0)
    }

    fn idle(&self) -> GoldSrcUserCmd {
        GoldSrcUserCmd {
            msec: CMD_MSEC,
            lerp_msec: 10,
            lightlevel: 128,
            viewangles: self.angles.into(),
            ..Default::default()
        }
    }

    /// Joins the team but does not walk yet.
    fn wait_in_spawn(&mut self) -> GoldSrcUserCmd {
        if self.phase == Phase::Walking {
            self.ticks += 1;
            self.idle()
        } else {
            self.setup()
        }
    }

    /// The command of this tick while getting into place; advances the phase.
    fn setup(&mut self) -> GoldSrcUserCmd {
        let mut cmd = self.idle();
        self.ticks += 1;
        match self.phase {
            Phase::Connecting => {
                self.phase = Phase::Joining;
            }
            Phase::Joining => {
                if self.ticks.is_multiple_of(JOIN_GAP)
                    && let Some(line) = self.join.pop_front()
                {
                    self.probe.send_stringcmd(&line);
                }
                if self.join.is_empty() && self.alive() {
                    self.phase = Phase::Walking;
                }
            }
            Phase::Walking => self.walk(&mut cmd),
            Phase::Ready => {}
        }
        cmd
    }

    /// The step sound timer starts again every 400 ms while a player stands, so its phase says
    /// how long the walk took. This lets it start afresh, stops the clock with commands of 0 ms
    /// and takes it to [`STEP_TIMER_START`], so every run begins with the same value.
    fn hold_step_timer(&mut self, cmd: &mut GoldSrcUserCmd) {
        let Some(timer) = self.probe.client_data().map(|c| c.fl_time_step_sound) else {
            return;
        };
        match &mut self.frozen {
            None if timer < 380 => {}
            None => {
                self.frozen = Some(0);
                cmd.msec = 0;
            }
            // Long enough for the server's answer to the last command with a time.
            Some(idle) if *idle >= 5 && timer > STEP_TIMER_START => {
                *idle = 0;
                cmd.msec = (timer - STEP_TIMER_START).min(50) as u8;
            }
            Some(idle) => {
                *idle += 1;
                cmd.msec = 0;
            }
        }
    }

    fn walk(&mut self, cmd: &mut GoldSrcUserCmd) {
        let Some(data) = self.probe.client_data() else {
            return;
        };
        let speed = data.velocity.x.hypot(data.velocity.y);
        let resting = speed < 0.1 && data.flags & FL_ONGROUND != 0;
        let Some(&(x, y, near)) = self.path.front() else {
            self.still = if resting { self.still + 1 } else { 0 };
            if self.still >= SETTLE {
                self.phase = Phase::Ready;
            }
            return;
        };
        let (dx, dy) = (x - data.origin.x, y - data.origin.y);
        let distance = dx.hypot(dy);
        let near = near.unwrap_or(if self.path.len() > 1 { 24.0 } else { 8.0 });
        // A radius this small asks for a start position other runs can repeat: the player
        // creeps the last units and stands still there before it counts.
        let act = self.acts.get(&self.reached).copied();
        let precise = near <= PRECISE || matches!(act, Some(Act::Use(..)));
        if distance < near {
            if !precise || data.velocity.x.hypot(data.velocity.y) < 1.0 {
                if let Some(Act::Use(pitch, yaw)) = act {
                    self.acting += 1;
                    self.angles = [pitch, yaw, 0.0];
                    cmd.viewangles = self.angles.into();
                    if (USE_AT..USE_AT + 3).contains(&self.acting) {
                        cmd.buttons = 1 << 5;
                    }
                    if self.acting < USE_AT * 2 {
                        return;
                    }
                }
                self.reached += 1;
                self.acting = 0;
                self.path.pop_front();
                self.best = (f32::INFINITY, 0);
            }
            return;
        }
        if distance < self.best.0 - 4.0 {
            self.best = (distance, 0);
        } else {
            self.best.1 += 1;
        }
        cmd.viewangles = [0.0, dy.atan2(dx).to_degrees(), 0.0].into();
        // Friction stops a player `speed / 4` units further on, so this arrives.
        cmd.forwardmove = (distance * 4.0).clamp(if precise { 40.0 } else { 100.0 }, 250.0);
        cmd.buttons = 1 << 3;
        // A jump with the legs drawn in, again and again until it is up there.
        if act == Some(Act::Hop) {
            match self.acting % HOP {
                0..3 => cmd.buttons |= 1 << 1,
                3..40 => cmd.buttons |= 1 << 2,
                _ => {}
            }
            self.acting += 1;
        }
        // Somebody or something in the way: step around it.
        if self.best.1 % 200 > 100 && distance > 16.0 {
            cmd.sidemove = if (self.best.1 / 200).is_multiple_of(2) {
                250.0
            } else {
                -250.0
            };
        }
    }

    fn check(&self) -> Result<(), String> {
        match self.probe.state() {
            ProbeState::Rejected(r) => Err(format!("{}: rejected: {r}", self.name)),
            ProbeState::Disconnected(r) => Err(format!("{}: disconnected: {r}", self.name)),
            _ => match self.probe.capture_error() {
                Some(e) => Err(format!("{}: capture failed: {e}", self.name)),
                None => Ok(()),
            },
        }
    }

    fn describe(&self) -> String {
        let at = self.probe.client_data().map_or_else(
            || "no client data".to_string(),
            |c| {
                format!(
                    "at ({:.0} {:.0} {:.0}) health {}",
                    c.origin.x, c.origin.y, c.origin.z, c.health
                )
            },
        );
        let phase = match self.phase {
            Phase::Connecting => "connecting",
            Phase::Joining => "joining",
            Phase::Walking => "walking",
            Phase::Ready => "ready",
        };
        format!(
            "{} {phase} {at}, {} waypoints left",
            self.name,
            self.path.len()
        )
    }
}

/// Runs `script` against `server` and writes `capture`, the observer's capture and the sidecar.
pub fn record(
    server: SocketAddr,
    script: &Script,
    name: &str,
    capture: &Path,
) -> Result<Meta, String> {
    // A sidecar of an earlier run must not describe this one if it fails.
    let _ = std::fs::remove_file(meta_path(capture));
    let start = Instant::now();
    let mut tick = 0u32;
    let step_clock = |tick: &mut u32, bots: &mut [&mut Bot]| -> Result<(), String> {
        let due = start + Duration::from_secs_f64(f64::from(*tick) * DT);
        while Instant::now() < due {
            std::thread::sleep(Duration::from_millis(1));
        }
        for bot in bots {
            bot.pump(f64::from(*tick) * DT);
            bot.check()?;
        }
        *tick += 1;
        Ok(())
    };

    let first = |angles: fn(&Step) -> [f32; 3]| script.steps.first().map_or([0.0; 3], angles);
    let mut observer = Bot::new(
        server,
        "observer",
        &observer_path(capture),
        script.other_team.unwrap_or(script.team),
        first(|s| s.other.0.viewangles.into()),
        &script.park,
    )?;
    let in_game = |b: &Bot| *b.probe.state() == ProbeState::InGame;
    for _ in 0..SETUP_LIMIT {
        step_clock(&mut tick, &mut [&mut observer])?;
        if in_game(&observer) {
            break;
        }
    }
    if !in_game(&observer) {
        return Err("observer: never got in game".to_string());
    }
    let mut player = Bot::new(
        server,
        "feel",
        capture,
        script.team,
        first(|s| s.cmd.viewangles.into()),
        &script.goto,
    )?;
    player.acts = script.acts.clone();

    // The first player of the second team makes the game commence: everybody spawns again.
    let stay = match script.other_team {
        Some(team) if team != script.team => COMMENCE,
        _ => 0,
    };
    let mut waited = 0;
    let mut next = 0usize;
    let commands = script.steps.len();
    loop {
        if next == 0 {
            waited += 1;
            if waited > SETUP_LIMIT * 2 + script.sync {
                return Err(format!(
                    "setup did not finish: {}; {}",
                    player.describe(),
                    observer.describe()
                ));
            }
        }
        let ready = in_game(&player)
            && in_game(&observer)
            && player.phase == Phase::Ready
            && observer.phase == Phase::Ready;
        let seq = player.probe.outgoing_sequence().unwrap_or(0);
        // The observer's packets reach `othersync` when the player's reach `sync`: whoever is
        // ahead of that sends nothing for a tick.
        if let Some(sync) = script.other_sync.filter(|_| ready && next == 0) {
            let theirs = observer.probe.outgoing_sequence().unwrap_or(0);
            let ahead = i64::from(theirs) - i64::from(seq);
            let wanted = i64::from(sync) - i64::from(script.sync);
            if ahead != wanted {
                let cmd = if ahead > wanted {
                    &mut player
                } else {
                    &mut observer
                };
                let idle = cmd.setup();
                cmd.probe.queue_cmd(idle);
                step_clock(&mut tick, &mut [cmd])?;
                continue;
            }
        }
        if in_game(&observer) {
            let begins = next > 0 || (ready && seq == script.sync);
            let cmd = match script.steps.get(next).filter(|_| begins) {
                Some(step) => {
                    for line in &step.other.1 {
                        observer.probe.send_stringcmd(line);
                    }
                    observer.angles = step.other.0.viewangles.into();
                    step.other.0.clone()
                }
                None if player.ticks < stay => observer.wait_in_spawn(),
                None => observer.setup(),
            };
            observer.probe.queue_cmd(cmd);
        }
        if in_game(&player) {
            if next == 0 && seq > script.sync {
                return Err(format!(
                    "setup took until packet {seq}, past `sync {}`: {}; {}",
                    script.sync,
                    player.describe(),
                    observer.describe()
                ));
            }
            let cmd = if next < commands && (next > 0 || (ready && seq == script.sync)) {
                let step = &script.steps[next];
                if seq != script.sync + next as u32 {
                    return Err(format!("command {next} would go out in packet {seq}"));
                }
                for line in &step.strings {
                    player.probe.send_stringcmd(line);
                }
                player.angles = step.cmd.viewangles.into();
                next += 1;
                step.cmd.clone()
            } else if next == 0 {
                let mut cmd = if player.ticks < stay {
                    player.wait_in_spawn()
                } else {
                    player.setup()
                };
                if ready && seq + STEP_TIMER >= script.sync {
                    player.hold_step_timer(&mut cmd);
                }
                cmd
            } else {
                player.idle()
            };
            player.probe.queue_cmd(cmd);
        }
        step_clock(&mut tick, &mut [&mut observer, &mut player])?;
        if next == commands {
            break;
        }
    }
    for _ in 0..TAIL {
        player.probe.queue_cmd(player.idle());
        observer.probe.queue_cmd(observer.idle());
        step_clock(&mut tick, &mut [&mut observer, &mut player])?;
    }
    let slot = |b: &Bot| b.probe.player_slot().map_or(0, |s| u16::from(s) + 1);
    let meta = Meta {
        script: name.to_string(),
        sync: script.sync,
        commands: commands as u32,
        slot: slot(&player),
        observer_slot: slot(&observer),
    };
    std::fs::write(meta_path(capture), meta.format()).map_err(|e| e.to_string())?;
    Ok(meta)
}
