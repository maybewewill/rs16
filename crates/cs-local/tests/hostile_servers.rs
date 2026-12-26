//! Servers and demos that say what no server says: the client goes on, does not take long over
//! anything and does not fill the memory. The same numbers always say the same.

mod hostile;

use std::sync::Arc;

use cs_assets::bsp::BspMap;
use cs_assets::test_maps;
use cs_clientcore::resources::ResourceFiles;
use cs_clientcore::{ConnState, Connection, ConnectionConfig, DemoPlayer};
use cs_engine::{Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_local::map_check::many::peak_memory;
use cs_proto48::crypto::{md5_digest, md5_hex};
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::messages::{SvcParseContext, parse_svc_stream, svc};
use cs_transport::{LoopbackHub, PacketTransport, PeerAddr};
use cs_vfs::Vfs;
use glam::Vec3;

use hostile::{Faults, Rng, Twist, odd_word, shown, spoil};

const STEP: f64 = 0.03;

const MAP: &str = "maps/de_hostile.bsp";

/// The game without a folder of its own: it says that nothing is missing, and what comes from a
/// server is not kept.
struct Files(Vfs, Arc<Vec<u8>>);

impl ResourceFiles for Files {
    fn exists(&self, _: &str) -> bool {
        true
    }

    fn md5(&self, path: &str) -> Option<[u8; 16]> {
        self.read(path).map(|bytes| md5_digest(&bytes))
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        if path == MAP {
            return Some(self.1.to_vec());
        }
        self.0.read_bytes(path).ok()
    }
}

struct Rig {
    server: Box<Server<CsGame>>,
    hub: LoopbackHub,
    now: f64,
    files: Vfs,
    raw: Arc<Vec<u8>>,
    client: Connection<Twist>,
    faults: Faults,
    /// Clients that were made after the first.
    again: usize,
}

impl Rig {
    fn new() -> Self {
        let raw = test_maps::four_bombs().compile();
        let files = test_maps::game_with([]);
        let map = BspMap::parse("de_hostile", &raw, &files).expect("a map that loads");
        let map = ServerMap::from_bsp("de_hostile", &raw, Arc::new(map)).expect("a header");
        let cfg = ServerConfig {
            max_clients: 32,
            // Who fell over says no goodbye.
            timeout_secs: 5.0,
            ..ServerConfig::default()
        };
        let mut server = cs_local::new_server_boxed(cfg, map, CsGame::new(), &files);
        for line in ["mp_consistency 0", "mp_freezetime 0", "mp_buytime 99"] {
            server.console_command(line);
        }
        let hub = LoopbackHub::new();
        let raw = Arc::new(raw);
        let client = client(&hub, &files, &raw);
        let mut rig = Self {
            server,
            hub,
            now: 0.0,
            files,
            raw,
            client,
            faults: Faults::default(),
            again: 0,
        };
        rig.play();
        rig
    }

    fn exchange(&mut self) {
        self.now += STEP;
        self.client.pump(self.now);
        self.server.frame(&mut self.hub, self.now);
    }

    /// Into the game, without anything odd.
    fn play(&mut self) {
        for _ in 0..400 {
            self.exchange();
            if self.client.state() == &ConnState::InGame {
                break;
            }
        }
        assert_eq!(self.client.state(), &ConnState::InGame);
        self.client.send_stringcmd("jointeam 1");
        self.client.send_stringcmd("joinclass 1");
        (0..10).for_each(|_| self.exchange());
    }

    fn come_again(&mut self) {
        self.client = client(&self.hub, &self.files, &self.raw);
        self.again += 1;
        self.play();
    }

    /// One picture of a client that may not like what it was sent.
    fn picture(&mut self, tell: impl FnOnce() -> String) {
        self.now += STEP;
        self.server.frame(&mut self.hub, self.now);
        let (client, now) = (&mut self.client, self.now);
        let fine = self.faults.watch(tell, || {
            client.queue_cmd(GoldSrcUserCmd {
                msec: 30,
                forwardmove: 250.0,
                buttons: 1,
                ..GoldSrcUserCmd::default()
            });
            client.pump(now);
            client.update_effects(now);
            client.take_shell_commands();
            client.take_stuffed_cvars();
            client.take_console_lines();
            client.take_cvar_resets();
            client.take_view_angle_updates();
            client.fx_mut().take_render_effects();
            client.drain_view_anims();
            client.view_fov();
            client.baselines();
            client.weapon_data();
            let hud = &client.fx().hud;
            hud.field_of_view(90.0);
            hud.round_seconds_label(now);
            hud.status_bar.parts(hud.status_bar.format());
        });
        if !fine || self.client.state() != &ConnState::InGame {
            self.come_again();
        }
    }

    fn check(&self) {
        self.faults.check();
        println!("{} clients one after the other", self.again + 1);
        if let Some(bytes) = peak_memory() {
            println!("{} MB at most", bytes >> 20);
            assert!(bytes < 2 << 30, "{bytes} bytes of memory");
        }
    }
}

fn client(hub: &LoopbackHub, files: &Vfs, raw: &Arc<Vec<u8>>) -> Connection<Twist> {
    let end = Twist::new(hub.connect());
    let id = 76_561_197_960_265_728 + u64::from(end.id());
    let cfg = ConnectionConfig::new("guest", id, &md5_hex(b"guest"));
    let mut client = Connection::new(end, PeerAddr::Loopback(0), cfg);
    client.set_files(Box::new(Files(files.clone(), Arc::clone(raw))));
    client.connect();
    client
}

/// Messages that end the visit of a client or begin another one: not in every packet.
const ENDS: [u8; 6] = [
    svc::BAD,
    svc::DISCONNECT,
    svc::SERVERINFO,
    svc::RESOURCELIST,
    svc::DELTADESCRIPTION,
    svc::NEWUSERMSG,
];

/// A body for a message: words, small and odd numbers, or anything.
fn odd_body(rng: &mut Rng) -> Vec<u8> {
    let mut body = Vec::new();
    let kind = rng.below(4);
    while body.len() < 240 {
        match (kind, rng.below(4)) {
            (0, _) | (3, 0) => {
                body.extend(odd_word(rng));
                body.push(0);
            }
            (1, _) | (3, 1) => body.push(rng.below(34) as u8),
            (2, _) | (3, 2) => body.extend(rng.whole().to_le_bytes()),
            _ => body.extend(rng.bytes(4)),
        }
    }
    body
}

/// One message as long as the reader takes it: any of the engine's, or one of the game's.
fn odd_message(rng: &mut Rng, ctx: &SvcParseContext) -> Option<Vec<u8>> {
    let body = odd_body(rng);
    if rng.one_in(2) {
        let all: Vec<_> = ctx.usermsgs.iter().map(|d| (d.id, d.size)).collect();
        let (id, size) = rng.pick(&all);
        let mut out = vec![id];
        if let Ok(size) = usize::try_from(size) {
            out.extend(&body[..size.min(body.len())]);
        } else {
            let most = rng.pick(&[4, 40, 200]);
            let len = rng.below(most);
            out.push(len as u8);
            out.extend(&body[..len]);
        }
        return Some(out);
    }
    let op = rng.below(usize::from(svc::EXEC) + 1) as u8;
    if ENDS.contains(&op) && !rng.one_in(30) {
        return None;
    }
    // The temporary entities are many messages.
    let op = if rng.one_in(3) { svc::TEMP_ENTITY } else { op };
    let mut out = vec![op];
    out.extend(body);
    if op == svc::TEMP_ENTITY {
        out[1] = rng.below(130) as u8;
    }
    let whole = |end: &usize| parse_svc_stream(&out[..*end], &mut ctx.clone()).is_ok();
    let end = (1..200).find(whole)?;
    out.truncate(end);
    Some(out)
}

#[test]
fn odd_messages_of_a_server_stop_no_client() {
    let mut rig = Rig::new();
    let mut rng = Rng(11);
    let mut kinds = std::collections::BTreeMap::<u8, u32>::new();
    for _ in 0..2200 {
        // Without the entities, which are most of it to copy.
        let from = rig.client.parse_context();
        let mut ctx = SvcParseContext::new();
        ctx.usermsgs = from.usermsgs.clone();
        ctx.max_clients = from.max_clients;
        let sent: Vec<_> = (0..8).filter_map(|_| odd_message(&mut rng, &ctx)).collect();
        for message in &sent {
            *kinds.entry(message[0]).or_default() += 1;
        }
        let more = sent.concat();
        let mut once = Some(more);
        rig.client.transport_mut().in_messages = Some(Box::new(move |body| {
            body.extend(once.take().unwrap_or_default());
        }));
        let tell = || {
            let sent: Vec<_> = sent.iter().map(|m| shown(m)).collect();
            sent.join("\n       ")
        };
        rig.picture(tell);
    }
    println!("{kinds:?}");
    assert!(kinds.len() > 100, "{kinds:?}");
    rig.check();
}

#[test]
fn changed_messages_of_a_server_stop_no_client() {
    let mut rig = Rig::new();
    for n in 0..1500u64 {
        let mut rng = Rng(n + 5_000);
        let net = rig.client.transport_mut();
        (net.in_messages, net.in_packet) = (None, None);
        match n % 6 {
            0..=3 => net.in_messages = Some(Box::new(move |body| spoil(&mut rng, body, 0))),
            4 => net.in_packet = Some(Box::new(move |data| spoil(&mut rng, data, 0))),
            _ => {}
        }
        rig.picture(|| format!("round {n}"));
    }
    rig.check();
}

/// While the client comes in it reads the most: every part of the sign-on, changed.
#[test]
fn a_changed_sign_on_stops_no_client() {
    let mut rig = Rig::new();
    for n in 0..70u64 {
        let mut rng = Rng(n + 9_000);
        rig.client = client(&rig.hub, &rig.files, &rig.raw);
        let mut left = 1 + rng.below(12);
        let whole = rng.one_in(3);
        rig.client.transport_mut().in_messages = Some(Box::new(move |body| {
            left = left.saturating_sub(1);
            if left == 0 || whole {
                spoil(&mut rng, body, 0);
            }
        }));
        for _ in 0..60 {
            rig.now += STEP;
            rig.server.frame(&mut rig.hub, rig.now);
            let (client, now) = (&mut rig.client, rig.now);
            let tell = || format!("sign-on {n}");
            if !rig.faults.watch(tell, || {
                client.pump(now);
                client.update_effects(now);
            }) {
                break;
            }
        }
    }
    rig.check();
}

/// Answers of a server before there is a connection, and what anybody may send to a client.
#[test]
fn odd_answers_without_a_connection_stop_no_client() {
    let files = test_maps::game_with([]);
    let mut faults = Faults::default();
    let answers: [&[u8]; 9] = [
        b"A00000000 1234 3 1234567890 0m",
        b"B 1 \"127.0.0.1:27005\" 0 10210",
        b"9Server is full\n",
        b"8",
        b"L127.0.0.1:27015\0",
        b"lrcon answer\n",
        b"challenge rcon 77\n",
        b"nboot",
        b"j\0",
    ];
    for n in 0..1500u64 {
        let mut rng = Rng(n + 12_000);
        let mut hub = LoopbackHub::new();
        let mut client = client(&hub, &files, &Arc::default());
        let to = PeerAddr::Loopback(client.transport_mut().id());
        let mut sent = Vec::new();
        let fine = faults.watch(
            || format!("round {n}"),
            || {
                for step in 1..8 {
                    client.pump(f64::from(step) * 0.1);
                    let at = if rng.one_in(3) {
                        rng.below(9)
                    } else {
                        step as usize / 3
                    };
                    let mut data = [&[0xff; 4], answers[at]].concat();
                    if !rng.one_in(3) {
                        spoil(&mut rng, &mut data, 4);
                    }
                    let _ = hub.send(to, &data[..data.len().min(4000)]);
                    sent.push(data);
                }
            },
        );
        assert!(fine || !sent.is_empty());
    }
    faults.check();
}

#[test]
fn a_changed_demo_stops_no_client() {
    let mut rig = Rig::new();
    rig.client.start_recording("cstrike");
    for n in 0..60 {
        rig.client.queue_cmd(GoldSrcUserCmd {
            msec: 30,
            forwardmove: 250.0,
            viewangles: Vec3::new(0.0, n as f32, 0.0),
            buttons: 1,
            ..GoldSrcUserCmd::default()
        });
        rig.exchange();
    }
    let whole = rig.client.stop_recording();
    let whole = whole.expect("a recording").expect("a demo");
    println!("{} bytes", whole.len());
    let mut read = 0;
    for n in 0..500u64 {
        let mut rng = Rng(n + 20_000);
        let mut demo = whole.clone();
        // The head, the list at the end, or the frames.
        let from = match rng.below(4) {
            0 => rng.below(544),
            1 => demo.len() - 1 - rng.below(190),
            _ => 544,
        };
        for _ in 0..=rng.below(6) {
            if rng.one_in(5) {
                spoil(&mut rng, &mut demo, from);
            } else if demo.len() > from + 4 {
                // Lengths stay right, the numbers do not.
                let at = from + rng.below(demo.len() - from - 4);
                let bytes = if rng.one_in(2) {
                    rng.whole().to_le_bytes()
                } else {
                    rng.float().to_le_bytes()
                };
                demo[at..at + 4].copy_from_slice(&bytes);
            }
        }
        rig.faults.watch(
            || format!("demo {n}"),
            || {
                let Ok(mut player) = DemoPlayer::from_bytes(&demo) else {
                    return;
                };
                read += 1;
                for _ in 0..12 {
                    player.advance(0.05);
                }
                for _ in 0..12 {
                    player.step_frame();
                }
                player.seek(1.0);
                player.set_force_hltv(true);
                player.hltv_command("follownext");
                player.hltv_command("specmode 3");
                player.advance(0.3);
                player.seek(f64::MAX);
                player.seek(0.2);
                player.camera();
                player.hud_client_data();
                player.start_timedemo();
                (0..5).for_each(|_| drop(player.advance(0.05)));
            },
        );
    }
    println!("{read} of 500 can be played");
    assert!(read > 150, "only {read} of 500 can be played");
    rig.check();
}
