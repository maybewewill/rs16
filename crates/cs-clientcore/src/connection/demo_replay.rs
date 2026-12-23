//! Replays demos recorded by the original through the live connection and compares what the
//! prediction makes of them with what the original recorded.
//!
//! The demos are no part of the repository: `CS16_DEMOS` names the folder they are in, and the
//! maps come from the installed game. Without either the test skips itself. `CS16_DEMO` picks the
//! demos with that in their name.
//!
//! What a demo does not hold is taken from what it does, and is no result of the comparison:
//! - the state before the first packet (weapon timers, the foot of the next step): the comparison
//!   begins [`START`] frames after it;
//! - fitted: the random numbers behind the sample of a step and the idle, reload and draw
//!   animations of the Glock, and which foot steps first ([`take_the_same_chance`]);
//! - fitted: the share of a millisecond the first command begins with ([`commands`]);
//! - set once, from the first picture: the client's clock.
//!
//! The last command is never in a demo, so the comparison ends in front of it.

use super::*;
use crate::entities::LastMove;
use cs_assets::bsp::BspMap;
use cs_pm::collision::WorldCollision;
use cs_proto48::demo::{DemoClientData, DemoFrameData, DemoNetMsgFrame, DemoUserCmd, parse_demo};
use cs_vfs::{Vfs, VfsConfig};
use std::sync::Arc;

/// The frames after the first packet that are not compared.
const START: usize = 3;

/// More than the rounding of the server's numbers (1/128 of a unit, 1/8 of a unit per second)
/// makes of a free command.
const NEAR: f32 = 0.02;

type Replay = Connection<cs_transport::LoopbackEndpoint>;

/// What the original recorded in one of its frames.
#[derive(Default)]
struct HostFrame {
    time: f64,
    client_data: Option<DemoClientData>,
    keys: Vec<String>,
    calls: Vec<DemoFrameData>,
    packets: Vec<DemoNetMsgFrame>,
}

fn command(c: &DemoUserCmd) -> GoldSrcUserCmd {
    GoldSrcUserCmd {
        lerp_msec: c.lerp_msec,
        msec: c.msec,
        viewangles: c.viewangles,
        forwardmove: c.forwardmove,
        sidemove: c.sidemove,
        upmove: c.upmove,
        lightlevel: c.lightlevel as u8,
        buttons: c.buttons,
        impulse: c.impulse,
        weaponselect: c.weaponselect as u8,
        impact_index: c.impact_index,
        impact_position: c.impact_position,
    }
}

/// Hands the client a recorded packet the way `handle_netchan` does.
fn feed(conn: &mut Replay, now: f64, packet: &DemoNetMsgFrame, first: bool) {
    let chan = conn.chan.as_mut().expect("a channel");
    chan.incoming_sequence = packet.incoming_sequence as u32;
    chan.incoming_acknowledged = packet.incoming_acknowledged as u32;
    conn.last_received = now;
    conn.ctx.last_incoming_seq = (packet.incoming_sequence & 0xFF) as u8;
    if first {
        conn.frames.start_message(packet.incoming_sequence as u32);
    }
    assert!(
        !conn.process_stream(now, &packet.msg),
        "packet {} parses to its end",
        packet.incoming_sequence
    );
}

fn host_frames(frames: Vec<cs_proto48::demo::DemoFrame>) -> Vec<HostFrame> {
    let mut hosts: Vec<HostFrame> = Vec::new();
    for f in frames {
        let n = usize::try_from(f.frame).expect("a frame number");
        if hosts.len() <= n {
            hosts.resize_with(n + 1, HostFrame::default);
        }
        let host = &mut hosts[n];
        host.time = f64::from(f.time);
        match f.data {
            DemoFrameData::NetMsg(m) => host.packets.push(*m),
            DemoFrameData::ConsoleCommand(line) => host.keys.push(line),
            DemoFrameData::ClientData(cd) => host.client_data = Some(cd),
            data @ (DemoFrameData::Event(_)
            | DemoFrameData::WeaponAnim { .. }
            | DemoFrameData::Sound { .. }) => host.calls.push(data),
            _ => {}
        }
    }
    hosts
}

/// `kbutton_t`: held, pressed in this frame, let go in this frame.
#[derive(Default, Clone, Copy)]
struct Key(bool, bool, bool);

/// The command of every frame. Only frames with a packet have theirs in the demo; between them it
/// is put together from the key lines, the view angles and the times, which every frame has, the
/// way client.dll does (`CL_KeyState`, `CL_CreateMove`, `CL_ButtonBits`). Also how many are put
/// together, and in how many frames with a recorded command the rule gives another one.
fn commands(hosts: &[HostFrame]) -> (Vec<Option<GoldSrcUserCmd>>, usize, usize) {
    const KEYS: [(&str, u16); 12] = [
        ("attack", 0x1),
        ("jump", 0x2),
        ("duck", 0x4),
        ("forward", 0x8),
        ("back", 0x10),
        ("use", 0x20),
        ("left", 0x80),
        ("right", 0x100),
        ("moveleft", 0x200),
        ("moveright", 0x400),
        ("attack2", 0x800),
        ("reload", 0x2000),
    ];
    let recorded: Vec<Option<GoldSrcUserCmd>> = (0..hosts.len())
        .map(|n| Some(command(&hosts.get(n + 1)?.packets.first()?.info.cmd)))
        .collect();
    // A command counts the whole milliseconds that have gone by. Where in one the demo begins is
    // not in it; the recorded commands leave only one place.
    let whole = |n: usize, part: f64| (hosts[n].time * 1000.0 + part).floor();
    let wrong = |part: f64| {
        let known = recorded.iter().enumerate().skip(1);
        known
            .filter_map(|(n, c)| Some((n, f64::from(c.as_ref()?.msec))))
            .filter(|&(n, msec)| whole(n, part) - whole(n - 1, part) != msec)
            .count()
    };
    let fit = (0..1000)
        .map(|i| f64::from(i) / 1000.0)
        .min_by_key(|&part| wrong(part))
        .expect("a share");

    let mut keys = [Key::default(); KEYS.len()];
    let mut last: Option<GoldSrcUserCmd> = None;
    let (mut made_up, mut off) = (0, 0);
    let mut all = Vec::new();
    for n in 0..hosts.len() {
        for line in &hosts[n].keys {
            let (down, name) = line.split_at(1);
            let name = name.split(' ').next().unwrap_or("");
            if let Some(k) = KEYS.iter().position(|k| k.0 == name) {
                match down {
                    "+" => (keys[k].0, keys[k].1) = (true, true),
                    "-" => (keys[k].0, keys[k].2) = (false, true),
                    _ => {}
                }
            }
        }
        let share = |name: &str| {
            let k = KEYS.iter().position(|k| k.0 == name).expect("a key");
            match keys[k] {
                Key(true, false, _) => 1.0,
                Key(true, true, false) => 0.5,
                Key(true, true, true) => 0.75,
                Key(false, true, true) => 0.25,
                Key(false, ..) => 0.0,
            }
        };
        let (forward, side) = (
            400.0 * (share("forward") - share("back")),
            400.0 * (share("moveright") - share("moveleft")),
        );
        let buttons = KEYS
            .iter()
            .zip(&keys)
            .filter(|(_, k)| k.0 || k.1)
            .fold(0, |b, (k, _)| b | k.1);
        let maxspeed = 250.0f32;
        let length = f32::hypot(forward, side);
        let scale = if length > maxspeed {
            maxspeed / length
        } else {
            1.0
        };
        keys.iter_mut().for_each(|k| (k.1, k.2) = (false, false));

        let next = recorded[n..].iter().flatten().next();
        let made = last.as_ref().zip(next).map(|(last, next)| GoldSrcUserCmd {
            msec: if n == 0 {
                0
            } else {
                (whole(n, fit) - whole(n - 1, fit)) as u8
            },
            viewangles: match &hosts.get(n + 1).and_then(|h| h.client_data.as_ref()) {
                Some(cd) if last.viewangles != next.viewangles => cd.viewangles,
                _ => last.viewangles,
            },
            forwardmove: forward * scale,
            sidemove: side * scale,
            buttons,
            impulse: 0,
            weaponselect: 0,
            ..last.clone()
        });
        if let (Some(made), Some(real)) = (&made, &recorded[n]) {
            let close = |a: f32, b: f32| (a - b).abs() < 0.001;
            let same = made.msec == real.msec
                && (made.viewangles - real.viewangles).length() < 0.001
                && close(made.forwardmove, real.forwardmove)
                && close(made.sidemove, real.sidemove)
                && made.buttons == real.buttons;
            off += usize::from(!same);
        }
        made_up += usize::from(recorded[n].is_none() && made.is_some());
        last = recorded[n].clone().or(last);
        all.push(recorded[n].clone().or(made));
    }
    (all, made_up, off)
}

/// The engine's random numbers choose between the sounds of a foot and between the animations of
/// the Glock. Finds numbers with which the prediction makes the choice the original made, so that
/// everything else can be compared; without any the frame differs for another reason. The foot
/// the player begins with is not in a demo either.
fn take_the_same_chance(conn: &mut Replay, now: f64, host: &HostFrame) {
    let mut wanted = (Vec::new(), Vec::new());
    for call in &host.calls {
        match call {
            DemoFrameData::Sound { sample, .. } => {
                wanted.0.push(String::from_utf8_lossy(sample).into_owned());
            }
            DemoFrameData::WeaponAnim { anim, body } => wanted.1.push((*anim, *body)),
            // Has an effect right away, so it can not be tried.
            _ => return,
        }
    }
    if host.calls.is_empty() {
        return;
    }
    let before = conn.predict.clone();
    let recorder = conn.recorder.take();
    let tries = [false, true]
        .into_iter()
        .flat_map(|foot| (1..200u32).map(move |n| (n, foot)));
    let chance = tries
        .map(|(n, foot)| (n.wrapping_mul(0x9E37_79B9), foot))
        .find(|&(rng, foot)| {
            conn.predict = before.clone();
            conn.predict.take_sounds();
            conn.predict.take_view_anims();
            conn.predict.set_chance(rng, foot);
            conn.run_prediction(now, Pass::Move);
            let sounds = conn.predict.take_sounds().into_iter().map(|s| s.sample);
            let sounds = sounds.collect::<Vec<_>>();
            let anims = conn.predict.take_view_anims();
            let anims = anims.iter().map(|a| (a.seq, a.body)).collect::<Vec<_>>();
            (sounds, anims) == wanted
        });
    conn.predict = before;
    conn.recorder = recorder;
    if let Some((rng, other_foot)) = chance {
        conn.predict.set_chance(rng, other_foot);
    }
}

/// Whether the newest command, run again from a place and a speed the server may have meant with
/// its rounded ones, ends where the server's did. `conn` is as it was when the command first ran,
/// and stays so.
fn is_rounding(conn: &mut Replay, now: f64, server: Vec3) -> bool {
    let before = conn.predict.clone();
    let recorder = conn.recorder.take();
    let newest = conn.chan.as_ref().expect("a channel").outgoing_sequence - 1;
    let sequence = conn.frames.parsecount;
    let sent = conn.frames.ring.begin(sequence).clientdata.clone();
    let mut state = 1;
    let mut some = |most: f32| {
        Vec3::from_array([(); 3].map(|()| {
            state = u32::wrapping_mul(state, 1_664_525).wrapping_add(1_013_904_223);
            ((state >> 8) as f32 / 8_388_608.0 - 1.0) * most
        }))
    };
    let found = (0..2000).any(|_| {
        conn.predict = before.clone();
        conn.frames.ring.begin(sequence).clientdata = sent.clone().map(|mut cd| {
            cd.origin += some(1.0 / 128.0);
            cd.velocity += some(1.0 / 8.0);
            cd
        });
        conn.run_prediction(now, Pass::Move);
        let ours = conn.predict.predicted_origin(newest);
        ours.is_some_and(|o| (o - server).length() < 3.0f32.sqrt() / 128.0)
    });
    conn.frames.ring.begin(sequence).clientdata = sent;
    conn.predict = before;
    conn.recorder = recorder;
    found
}

/// One kind of numbers, compared.
#[derive(Default)]
struct Tally {
    frames: usize,
    equal: usize,
    worst: f32,
    first: Vec<String>,
}

impl Tally {
    fn add(&mut self, frame: usize, ours: Vec3, theirs: Vec3) {
        self.frames += 1;
        let off = (ours - theirs).length();
        if off == 0.0 {
            self.equal += 1;
            return;
        }
        self.worst = self.worst.max(off);
        if self.first.len() < 12 {
            self.first
                .push(format!("    {frame}: ours {ours} original {theirs}"));
        }
    }
}

/// What the server made of the commands the prediction ran.
#[derive(Default)]
struct Answers {
    near: usize,
    rounded: usize,
    /// The player is dead, watches or starts a life (`ResetHUD`): the server moves it.
    moved: usize,
    other: Vec<(usize, f32)>,
}

/// The calls of a frame in words.
fn calls(host: &HostFrame) -> Vec<String> {
    let calls = host.calls.iter().map(|c| match c {
        DemoFrameData::Sound {
            channel,
            sample,
            attenuation,
            volume,
            flags,
            pitch,
        } => format!(
            "{} {channel} {attenuation} {volume} {flags} {pitch}",
            String::from_utf8_lossy(sample)
        ),
        other => format!("{other:?}"),
    });
    calls.collect()
}

fn replay(name: &str, bytes: &[u8], vfs: &Vfs, faults: &mut Vec<String>) {
    let demo = parse_demo(bytes).expect("a demo");
    let map = demo.header.map_name.clone();
    let bsp = BspMap::load(vfs, &map).expect("the map");
    let world = Arc::new(WorldCollision::from_bsp(&bsp));
    let mut sections = demo.directory.into_iter();
    let loading = sections.next().expect("the sign-on").frames;
    let hosts = host_frames(sections.next().expect("the game").frames);

    let hub = cs_transport::LoopbackHub::new();
    let cfg = ConnectionConfig::new("t", 1, "0123456789abcdef0123456789abcdef");
    let mut conn: Replay = Connection::new(hub.connect(), PeerAddr::Loopback(0), cfg);
    let in_process = hosts
        .iter()
        .flat_map(|h| &h.packets)
        .all(|p| p.outgoing_sequence - p.incoming_acknowledged == 1);
    conn.frames.set_remote_is_local(in_process);
    conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
    conn.state = ConnState::Signon;
    if let Ok(txt) = vfs.read_bytes("sound/materials.txt") {
        conn.predict.set_materials(&txt);
    }
    conn.begin_frame(1.0);
    for f in &loading {
        if let DemoFrameData::NetMsg(m) = &f.data {
            feed(&mut conn, 1.0, m, true);
        }
    }
    conn.enter_game(1.0);
    conn.set_world_collision(Some(world));

    let (commands, made_up, wrong_commands) = commands(&hosts);
    let first = hosts.iter().position(|h| !h.packets.is_empty());
    let first = first.expect("a packet");
    let from = first + START;
    let end = (first..hosts.len())
        .find(|&n| commands[n].is_none())
        .expect("a last command");
    conn.start_recording("cstrike");

    const NAMES: [&str; 9] = [
        "simorg",
        "simorg of the dead and of observers",
        "simvel",
        "viewheight",
        "punchangle",
        "onground, waterlevel",
        "view angles",
        "client data origin",
        "client data fov",
    ];
    let mut tallies: [Tally; NAMES.len()] = Default::default();
    let mut answers = Answers::default();
    let mut watched_velocity = Vec3::ZERO;
    let mut picture: Option<(crate::predict::Prediction, Vec3, bool)> = None;
    let mut clock_off: f64 = 0.0;
    let start = 2.0;
    let mut now = start;
    for (n, host) in hosts.iter().enumerate().take(end) {
        // The time of a frame is a float since the start of the demo; the length of a frame, which
        // the next picture has, is exact.
        let next = hosts[n + 1].packets.first();
        now = match next {
            _ if n == 0 => start,
            Some(next) => now + f64::from(next.info.ref_params.frametime),
            None => start + host.time - hosts[0].time,
        };
        // A network frame tells of the picture before it.
        if let (Some(packet), Some((p, view, moved))) = (host.packets.first(), &picture)
            && n > from
        {
            let r = &packet.info.ref_params;
            let ground = |g: i32, w: i32| Vec3::new(g as f32, w as f32, 0.0);
            tallies[usize::from(*moved)].add(n, p.simorg, r.simorg);
            tallies[2].add(n, p.simvel, r.simvel);
            tallies[3].add(n, p.viewheight, r.viewheight);
            tallies[4].add(n, p.punchangle, r.punchangle);
            // `V_CalcRefdef` gets a flag, not the number.
            tallies[5].add(
                n,
                ground(i32::from(p.onground != -1), p.waterlevel),
                ground(r.onground, r.waterlevel),
            );
            // The cameras of the dead and of observers are no part of this crate, and a player
            // that comes back to life is turned by the server.
            if !*moved {
                tallies[6].add(n, *view, r.viewangles);
            }
        }
        let cmd = commands[n].clone();
        let angles = cmd.as_ref().map_or(Vec3::ZERO, |c| c.viewangles);
        if let Some(cmd) = cmd {
            conn.queue_cmd(cmd);
        }
        conn.begin_frame(now);
        conn.send_due(now);
        take_the_same_chance(&mut conn, now, host);
        let unrun = conn.predict.clone();
        conn.run_prediction(now, Pass::Move);
        let (sequence, before) = (conn.frames.parsecount, conn.client_data.clone());
        let lives = conn.fx.hud.hud_resets;
        conn.receive(now);
        for (i, packet) in host.packets.iter().enumerate() {
            let chan = conn.chan.as_mut().expect("a channel");
            if n == first {
                chan.outgoing_sequence = packet.outgoing_sequence as u32;
            }
            assert_eq!(
                chan.outgoing_sequence, packet.outgoing_sequence as u32,
                "{name}: every frame sends one packet, frame {n}"
            );
            feed(&mut conn, now, packet, i == 0);
        }
        let after = conn.client_data.clone();
        let moved = [&before, &after]
            .into_iter()
            .flatten()
            .any(|cd| cd.health <= 0.0 || cd.iuser1 != 0)
            || conn.fx.hud.hud_resets != lives;
        if !host.packets.is_empty() {
            conn.run_prediction(now, Pass::Packet);
            let error = conn.predict.checks().back().map_or(0.0, |c| c.error);
            if n <= from {
            } else if moved {
                answers.moved += 1;
            } else if error <= NEAR {
                answers.near += 1;
            } else {
                // Back to where the command ran.
                let chan = conn.chan.as_mut().expect("a channel");
                let ack =
                    std::mem::replace(&mut chan.incoming_acknowledged, chan.outgoing_sequence - 2);
                let newest = std::mem::replace(&mut conn.frames.parsecount, sequence);
                let run = std::mem::replace(&mut conn.predict, unrun);
                if after.is_some_and(|cd| is_rounding(&mut conn, now, cd.origin)) {
                    answers.rounded += 1;
                } else {
                    answers.other.push((n, error));
                }
                conn.predict = run;
                conn.frames.parsecount = newest;
                conn.chan.as_mut().expect("a channel").incoming_acknowledged = ack;
            }
            conn.run_prediction(now, Pass::Redo);
        }
        conn.update_effects(now);
        let mut p = conn.predict.prediction().clone();
        conn.frames.emit(&crate::interp::EmitInputs {
            simorg: Some(p.simorg),
            standing_on: None,
        });
        let cd = conn.client_data.as_ref();
        let target = cd
            .filter(|cd| cd.iuser1 == 4)
            .and_then(|cd| conn.frames.entities.get(cd.iuser2 as u16));
        if let Some(v) =
            target.and_then(|e| LastMove::of(e).watched_velocity(&mut watched_velocity))
        {
            p.simvel = v;
        }
        // `V_CalcNormalRefdef`: `sv_rollangle` is 0.
        let view = angles + p.punchangle;
        conn.predict.set_view_angles(view);
        conn.picture_drawn(DemoRefParams::default(), Vec3::ZERO, 0);
        picture = p.predicted.then_some((p, view, moved));
        if let Some(next) = next {
            let time = f64::from(next.info.ref_params.time);
            let clock = &mut conn.frames.clock;
            if n < from {
                clock.time = time;
            }
            let off = (clock.time - time).abs();
            // `CL_AdjustClock` (hw.dll `0x101a9350`) moves it by whole milliseconds. The clock is
            // only known as a float, so a step that was only just due may be a frame off.
            let due = clock.timedelta.abs() < 1e-5;
            clock_off = clock_off.max(if due {
                off.min((off - 0.001).abs())
            } else {
                off
            });
        }
    }

    let ours = parse_demo(&conn.stop_recording().unwrap().unwrap()).expect("our demo");
    let ours = host_frames(ours.directory.into_iter().nth(1).expect("the game").frames);
    let fov = |cd: &DemoClientData| Vec3::new(cd.fov, 0.0, 0.0);
    let (mut same_calls, mut other_calls) = (0, Vec::new());
    for n in from + 1..end {
        if let (Some(a), Some(b)) = (&ours[n].client_data, &hosts[n].client_data) {
            tallies[7].add(n, a.origin, b.origin);
            tallies[8].add(n, fov(a), fov(b));
        }
        let (a, b) = (calls(&ours[n]), calls(&hosts[n]));
        if a == b {
            same_calls += a.len();
        } else {
            other_calls.push(format!("    {n}: ours {a:?} original {b:?}"));
        }
    }

    println!(
        "{name} {map}: frames {} to {}, {made_up} commands put together",
        from + 1,
        end - 1
    );
    println!(
        "  put together otherwise than recorded: {wrong_commands}, clock off by {clock_off:.6}"
    );
    let Answers {
        near,
        rounded,
        moved,
        other,
    } = &answers;
    println!(
        "  commands like the server's: {near}, within its rounding: {rounded}, \
         player moved by the server: {moved}, other: {other:?}"
    );
    for (what, t) in NAMES.iter().zip(&tallies) {
        println!(
            "  {what}: {} of {} equal, worst {}",
            t.equal, t.frames, t.worst
        );
        for line in &t.first {
            println!("{line}");
        }
    }
    println!(
        "  calls: {same_calls} equal, {} frames differ",
        other_calls.len()
    );
    for line in &other_calls {
        println!("{line}");
    }

    let mut check = |ok: bool, what: &str| {
        if !ok {
            faults.push(format!("{name}: {what}"));
        }
    };
    check(same_calls > 0 && other_calls.is_empty(), "calls");
    check(
        near + rounded + moved > 0 && other.is_empty(),
        "answers of the server",
    );
    check(clock_off < 1e-4, "clock");
    let pictures = tallies[0].frames + tallies[1].frames;
    check(pictures > 0, "no picture compared");
    for (i, (what, t)) in NAMES.iter().zip(&tallies).enumerate() {
        match i {
            // Follows the watched player by the clock, which a demo has as a float only.
            1 => check(t.worst < 0.01, what),
            _ => check(t.equal == t.frames, what),
        }
        check(
            i < 2 || t.frames > 0 || (i == 6 && tallies[1].frames > 0),
            what,
        );
    }
}

#[test]
fn the_originals_demos_replay_through_the_live_prediction() {
    let Some(dir) = std::env::var_os("CS16_DEMOS") else {
        println!("skipped: CS16_DEMOS is not set");
        return;
    };
    let Ok(vfs) = Vfs::discover(None, VfsConfig::default()) else {
        println!("skipped: no installed game");
        return;
    };
    let only = std::env::var("CS16_DEMO").unwrap_or_default();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("the folder")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dem"))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains(&only))
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no demos");
    let mut faults = Vec::new();
    for f in files {
        let name = f
            .file_stem()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        replay(
            &name,
            &std::fs::read(&f).expect("a file"),
            &vfs,
            &mut faults,
        );
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
