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
//! - fitted: the share of a millisecond the first command begins with ([`Commands`]);
//! - set once, from the first picture: the client's clock and the pitch along the ground.
//!
//! The last command is never in a demo, so the comparison ends in front of it.

use super::*;
use crate::entities::LastMove;
use crate::weapon_menu::WeaponMenu;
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

/// After this many answers that no rounding explains the others are not looked into: on a lift the
/// server moves the player as well, so every answer is another one.
const LOOKED_INTO: usize = 20;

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
        !conn.process_stream(now, &packet.msg, packet.msg.len()),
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

/// `kbutton_t`: held, pressed in this frame, let go in this frame; the two keys that hold it.
#[derive(Default, Clone, Copy)]
struct Key(bool, bool, bool, [i32; 2]);

impl Key {
    /// `KeyDown` and `KeyUp` with the number behind the command.
    fn press(&mut self, down: bool, number: Option<i32>) {
        let at = |keys: &[i32; 2], key| keys.iter().position(|k| *k == key);
        if down {
            let number = number.unwrap_or(-1);
            if let (None, Some(free)) = (at(&self.3, number), at(&self.3, 0)) {
                self.3[free] = number;
                self.1 |= !self.0;
                self.0 = true;
            }
        } else if let Some(number) = number {
            if let Some(held) = at(&self.3, number) {
                self.3[held] = 0;
                if self.3 == [0; 2] && self.0 {
                    (self.0, self.2) = (false, true);
                }
            }
        } else {
            *self = Self(false, false, true, [0; 2]);
        }
    }
}

/// The action keys with their buttons (`IN_*`), 0 for those that have none.
const KEYS: [(&str, u16); 19] = [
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
    ("alt1", 0x4000),
    ("score", 0x8000),
    ("speed", 0),
    ("strafe", 0),
    ("klook", 0),
    ("moveup", 0),
    ("movedown", 0),
];
const ATTACK: usize = 0;

/// The command of every frame. Only frames with a packet have theirs in the demo; between them it
/// is put together from the key lines, the view angles and the times, which every frame has, the
/// way client.dll does (`CL_KeyState`, `CL_CreateMove`, `CL_ButtonBits`, `CHudAmmo::Think`).
struct Commands {
    recorded: Vec<Option<GoldSrcUserCmd>>,
    /// The share of a millisecond the first command begins with.
    fit: f64,
    keys: [Key; KEYS.len()],
    menu: WeaponMenu,
    last: Option<GoldSrcUserCmd>,
    /// How many are put together.
    made_up: usize,
    /// The frames with a recorded command for which the rule gives another one.
    off: Vec<String>,
}

impl Commands {
    fn new(hosts: &[HostFrame]) -> Self {
        let recorded: Vec<Option<GoldSrcUserCmd>> = (0..hosts.len())
            .map(|n| Some(command(&hosts.get(n + 1)?.packets.first()?.info.cmd)))
            .collect();
        // A command counts the whole milliseconds that have gone by. Where in one the demo begins
        // is not in it; the recorded commands leave only one place.
        let wrong = |part: f64| {
            let known = recorded.iter().enumerate().skip(1);
            known
                .filter_map(|(n, c)| Some((n, c.as_ref()?.msec)))
                .filter(|&(n, msec)| msec_of(hosts, n, part) != msec)
                .count()
        };
        let fit = (0..1000)
            .map(|i| f64::from(i) / 1000.0)
            .min_by_key(|&part| wrong(part))
            .expect("a share");
        Self {
            recorded,
            fit,
            keys: Default::default(),
            menu: WeaponMenu::default(),
            last: None,
            made_up: 0,
            off: Vec::new(),
        }
    }

    /// The first frame, from `first` on, whose command is not known.
    fn end(&self, first: usize) -> usize {
        let last = self.recorded.iter().rposition(Option::is_some);
        last.expect("a command").max(first) + 1
    }

    /// The command of frame `n`, before which `conn` has everything of the frames before.
    fn next(&mut self, n: usize, hosts: &[HostFrame], conn: &Replay) -> Option<GoldSrcUserCmd> {
        let hud = &conn.fx.hud;
        let bits = conn.client_data.as_ref().map_or(0, |cd| cd.weapons);
        for line in &hosts[n].keys {
            let mut words = line.split(' ');
            let name = words.next().unwrap_or("");
            // The owner of the recordings has `hud_fastswitch 0`.
            match name {
                "invnext" | "invprev" => {
                    self.menu.cycle(hud, bits, name == "invnext", 0.0);
                }
                "cancelselect" => {
                    self.menu.cancel();
                }
                _ => {}
            }
            if let Some(slot) = name.strip_prefix("slot").and_then(|s| s.parse().ok()) {
                self.menu.on_slot(hud, bits, slot, 0.0);
            }
            let Some((down, name)) = name.split_at_checked(1) else {
                continue;
            };
            if let Some(k) = KEYS.iter().position(|k| k.0 == name) {
                let number = words.next().and_then(|n| n.parse().ok());
                self.keys[k].press(down == "+", number);
            }
        }
        let attack = self.keys[ATTACK].0 || self.keys[ATTACK].1;
        let mut weaponselect = 0;
        if let Some(step) = self.menu.think(hud, bits, attack) {
            weaponselect = step.weaponselect;
            let key = &mut self.keys[ATTACK];
            (key.0, key.1, key.2) = (false, false, false);
        }

        let key = |name: &str| {
            let k = KEYS.iter().position(|k| k.0 == name).expect("a key");
            self.keys[k]
        };
        let share = |name: &str| match key(name) {
            Key(true, false, false, _) => 1.0,
            Key(true, true, false, _) => 0.5,
            Key(true, true, true, _) => 0.75,
            Key(false, true, true, _) => 0.25,
            Key(..) => 0.0,
        };
        let mut wish = Vec3::new(
            400.0 * share("forward") - 400.0 * share("back"),
            400.0 * share("moveright") - 400.0 * share("moveleft"),
            320.0 * share("moveup") - 320.0 * share("movedown"),
        );
        if key("strafe").0 {
            wish.y += 400.0 * share("right") - 400.0 * share("left");
        }
        if key("klook").0 {
            wish.x = 0.0;
        }
        let max = conn.client_data.as_ref().map_or(0.0, |cd| cd.maxspeed);
        if max != 0.0 && wish.length() > max {
            wish *= max / wish.length();
        }
        if key("speed").0 {
            wish *= 0.52;
        }
        let mut buttons = 0;
        for ((name, bit), key) in KEYS.iter().zip(&self.keys) {
            // A tap of a key that moves or turns is used up before the buttons are asked for.
            let moves = matches!(
                *name,
                "forward" | "back" | "left" | "right" | "moveleft" | "moveright"
            );
            if key.0 || key.1 && !moves {
                buttons |= bit;
            }
        }
        // The owner has `joystick 1`.
        if wish.x != 0.0 {
            buttons |= if wish.x > 0.0 { 0x8 } else { 0x10 };
        }
        if hud.health == 0 || hud.intermission {
            buttons |= 0x8000;
        }
        self.keys
            .iter_mut()
            .for_each(|k| (k.1, k.2) = (false, false));

        let next = self.recorded[n..].iter().flatten().next();
        let made = self.last.as_ref().zip(next).map(|(last, next)| {
            let data = hosts.get(n + 1).and_then(|h| h.client_data.as_ref());
            GoldSrcUserCmd {
                msec: if n == 0 {
                    0
                } else {
                    msec_of(hosts, n, self.fit)
                },
                viewangles: match data {
                    Some(cd) if last.viewangles != next.viewangles => cd.viewangles,
                    _ => last.viewangles,
                },
                forwardmove: wish.x,
                sidemove: wish.y,
                upmove: wish.z,
                buttons,
                impulse: 0,
                weaponselect,
                ..last.clone()
            }
        });
        let real = self.recorded[n].clone();
        if let (Some(made), Some(real)) = (&made, &real) {
            let moves = |c: &GoldSrcUserCmd| Vec3::new(c.forwardmove, c.sidemove, c.upmove);
            let same = made.msec == real.msec
                && (made.viewangles - real.viewangles).length() < 0.001
                && (moves(made) - moves(real)).length() < 0.001
                && (made.buttons, made.weaponselect) == (real.buttons, real.weaponselect);
            if !same {
                let words = |c: &GoldSrcUserCmd| {
                    format!(
                        "{} ms {} move {} buttons {:#x} weapon {}",
                        c.msec,
                        c.viewangles,
                        moves(c),
                        c.buttons,
                        c.weaponselect
                    )
                };
                self.off
                    .push(format!("    {n}: {} recorded {}", words(made), words(real)));
            }
        }
        self.made_up += usize::from(real.is_none() && made.is_some());
        self.last = real.clone().or(self.last.take());
        real.or(made)
    }
}

/// The length of the command of frame `n`.
fn msec_of(hosts: &[HostFrame], n: usize, part: f64) -> u8 {
    let whole = |n: usize| (hosts[n].time * 1000.0 + part).floor();
    (whole(n) - whole(n - 1)) as u8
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

    let mut commands = Commands::new(&hosts);
    let first = hosts.iter().position(|h| !h.packets.is_empty());
    let first = first.expect("a packet");
    let from = first + START;
    let end = commands.end(first);
    conn.start_recording("cstrike");
    // Walked up before the recording began.
    let ground = hosts[first].packets[0].info.ref_params.idealpitch;
    conn.predict.set_idealpitch(ground);

    const NAMES: [&str; 10] = [
        "simorg",
        "simorg of the dead and of observers",
        "simvel",
        "viewheight",
        "punchangle",
        "onground, waterlevel",
        "view angles",
        "client data origin",
        "client data fov",
        "ideal pitch",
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
                let pitch = |p: f32| Vec3::new(p, 0.0, 0.0);
                tallies[9].add(n, pitch(p.idealpitch), pitch(r.idealpitch));
            }
        }
        let cmd = commands.next(n, &hosts, &conn);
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
                if answers.other.len() < LOOKED_INTO
                    && after.is_some_and(|cd| is_rounding(&mut conn, now, cd.origin))
                {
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
            carried: Vec3::ZERO,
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

    let Commands { made_up, off, .. } = &commands;
    println!(
        "{name} {map}: frames {} to {}, {made_up} commands put together",
        from + 1,
        end - 1
    );
    println!(
        "  put together otherwise than recorded: {}, clock off by {clock_off:.6}",
        off.len()
    );
    for line in off.iter().take(12) {
        println!("{line}");
    }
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
            i < 2 || t.frames > 0 || (matches!(i, 6 | 9) && tallies[1].frames > 0),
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
