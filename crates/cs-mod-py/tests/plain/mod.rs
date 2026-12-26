//! A server with plugins and players with the original client.

// Not every test uses all of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use cs_assets::bsp::Entity;
use cs_cvar::CVarRegistry;
use cs_engine::game::MOD_CAPABILITY_KEY;
use cs_engine::walk_game::buttons::IN_USE;
use cs_engine::{Server, ServerAssets, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_mod_api::CMD_MOD_REQUEST;
use cs_mod_api::services::AdminRegistry;
use cs_mod_host::{ModStatus, ModdedGame, ServerModHost, load_package_dir};
use cs_mod_py::attach_python_runtime;
use cs_probe::plain::{PlainCheck, shown};
use cs_probe::{ProbeClient, ProbeConfig, ProbeState};
use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::{DeltaRegistry, GoldSrcUserCmd};
use cs_proto48::messages::SvcMessage;
use cs_proto48::query::{A2sInfoReply, decode_a2s_info_reply, encode_a2s_info_request};
use cs_transport::{LoopbackEndpoint, LoopbackHub, PacketTransport, PeerAddr, TransportError};

/// The longest name there is.
pub const LONG_NAME: &str = "abcdefghijklmnopqrstuvwxyz-long";
/// Where no menu, chat, radar or kill feed is.
pub const FREE_PLACE: &str = "hud 4 at -1.00 0.02: ";

pub struct Player {
    pub probe: ProbeClient<LoopbackEndpoint>,
    pub check: PlainCheck,
    pub seen: Vec<String>,
    /// What it holds in each command.
    pub buttons: u16,
    /// Where the player looks: pitch, yaw, roll.
    pub angles: [f32; 3],
    /// How fast they want to walk to where they look.
    pub forward: f32,
    /// Everything the server sends, word for word, when a test wants it.
    pub all: Option<Vec<String>>,
}

/// The way of the packets. Who joins while it is `afar` comes from the network, all from one house.
#[derive(Default)]
pub struct Net {
    hub: LoopbackHub,
    afar: bool,
    far: Vec<u32>,
}

/// The address of an endpoint: one house, and a port of its own.
fn far_address(id: u32) -> PeerAddr {
    PeerAddr::Udp((std::net::Ipv4Addr::new(10, 0, 0, 3), 27005 + id as u16).into())
}

impl PacketTransport for Net {
    fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
        let (from, data) = self.hub.recv()?;
        let PeerAddr::Loopback(id) = from else {
            return Some((from, data));
        };
        let from = if self.far.contains(&id) {
            far_address(id)
        } else {
            from
        };
        Some((from, data))
    }

    fn send(&mut self, to: PeerAddr, data: &[u8]) -> Result<(), TransportError> {
        let far = self.far.iter().find(|id| far_address(**id) == to);
        self.hub
            .send(far.map_or(to, |id| PeerAddr::Loopback(*id)), data)
    }
}

pub struct Bench {
    pub server: Server<ModdedGame<CsGame>>,
    pub net: Net,
    pub players: Vec<Player>,
    pub now: f64,
}

fn entity(class: &str, origin: &str) -> Entity {
    let pair = |k: &str, v: &str| (k.to_string(), v.to_string());
    Entity {
        properties: vec![pair("classname", class), pair("origin", origin)],
    }
}

pub fn map(path: &str) -> ServerMap {
    let entities = vec![
        entity("worldspawn", "0 0 0"),
        entity("info_player_start", "0 0 64"),
        entity("info_player_start", "0 128 64"),
        entity("info_player_deathmatch", "128 0 64"),
        entity("info_player_deathmatch", "128 128 64"),
    ];
    ServerMap::stub_with_entities(path, entities)
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

impl Bench {
    /// A server with the plugins of `paths` (under the repository) and an admin called "Admin".
    pub fn new(paths: &[&str]) -> Self {
        Self::with_files(paths, ServerAssets::default())
    }

    pub fn with_files(paths: &[&str], files: ServerAssets) -> Self {
        let mut host = ServerModHost::new();
        attach_python_runtime(&mut host);
        Self::with_host(host, paths, files)
    }

    pub fn with_host(host: ServerModHost, paths: &[&str], files: ServerAssets) -> Self {
        let configs = root().join("configs");
        Self::on_map(host, paths, files, map("de_dust2"), &configs)
    }

    pub fn on_map(
        host: ServerModHost,
        paths: &[&str],
        files: ServerAssets,
        map: ServerMap,
        configs: &Path,
    ) -> Self {
        Self::with_game(CsGame::new(), host, paths, files, map, configs)
    }

    pub fn with_game(
        game: CsGame,
        mut host: ServerModHost,
        paths: &[&str],
        files: ServerAssets,
        map: ServerMap,
        configs: &Path,
    ) -> Self {
        let root = root();
        host.load_configs_dir(configs);
        // Without the example entry that makes every player of this machine an admin.
        let mut admins = AdminRegistry::new();
        admins.load_admins_toml_str(
            "[[admins]]\nauth = \"Admin\"\naccess = \"abcdefghijklmnopqrstu\"\n",
        );
        admins.load_admins_toml_str(&format!(
            "[[admins]]\nauth = \"{LONG_NAME}\"\naccess = \"t\"\n"
        ));
        host.services().lock().admins = admins;
        for path in paths {
            let path = root.join(path);
            if path.is_dir() {
                host.load_package(load_package_dir(&path).unwrap()).unwrap();
            } else {
                host.load_python_file(&path).unwrap();
            }
        }
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("mp_freezetime", "0");
        // The stub map has no buy zone.
        cvars.set("mp_buy_anywhere", "1");
        // The clients of the test have no game files to answer for.
        cvars.set("mp_consistency", "0");
        let server = Server::new_with_assets(
            ServerConfig {
                max_clients: 32,
                ..ServerConfig::default()
            },
            map,
            ModdedGame::new(game, host),
            DeltaRegistry::cs16_default(),
            cvars,
            files,
        );
        Self {
            server,
            net: Net::default(),
            players: Vec::new(),
            now: 0.0,
        }
    }

    /// A player with the original client who comes from the network, and so has an id. It is the
    /// same for all of them.
    pub fn join_from_afar(&mut self, name: &str, team: u8) -> usize {
        self.net.afar = true;
        let who = self.join(name, team, false);
        self.net.afar = false;
        who
    }

    pub fn leave(&mut self, who: usize) {
        let name = self.players[who].probe.core().userinfo().get("name");
        let kick = format!("kick \"{}\"", name.unwrap());
        let _ = self.server.console_command(&kick);
        self.run(0.5);
    }

    /// What a list of servers shows as the game.
    pub fn game_in_list(&mut self) -> String {
        let mut browser = self.net.hub.connect();
        let mut challenge = None;
        for _ in 0..3 {
            let query = encode_a2s_info_request(challenge);
            browser.send(PeerAddr::Loopback(0), &query).unwrap();
            self.run(0.5);
            let (_, reply) = browser.recv().unwrap();
            match decode_a2s_info_reply(&reply, "", 0).unwrap() {
                A2sInfoReply::Challenge(number) => challenge = Some(number),
                A2sInfoReply::Info(info) => return info.game,
            }
        }
        panic!("the server does not say what it is");
    }

    /// A player with the original client, or with ours, which takes the panels of the mods.
    pub fn join(&mut self, name: &str, team: u8, client_mods: bool) -> usize {
        self.join_with(name, team, client_mods, client_mods)
    }

    pub fn join_with(
        &mut self,
        name: &str,
        team: u8,
        client_mods: bool,
        takes_panel: bool,
    ) -> usize {
        let endpoint = self.net.hub.connect();
        if self.net.afar {
            self.net.far.push(endpoint.id());
        }
        let config = ProbeConfig {
            name: name.to_string(),
            steam_id: 76_561_197_960_265_728 + u64::from(endpoint.id()),
            cdkey_md5_hex: md5_hex(name.as_bytes()),
        };
        let mut probe = ProbeClient::new(endpoint, PeerAddr::Loopback(0), config);
        if client_mods {
            probe.set_userinfo(MOD_CAPABILITY_KEY, "1");
        }
        probe.connect();
        self.players.push(Player {
            probe,
            check: PlainCheck::default(),
            seen: Vec::new(),
            buttons: 0,
            angles: [0.0; 3],
            forward: 0.0,
            all: None,
        });
        let who = self.players.len() - 1;
        for _ in 0..500 {
            self.run(0.01);
            if self.players[who].probe.state() == &ProbeState::InGame {
                break;
            }
        }
        assert_eq!(self.players[who].probe.state(), &ProbeState::InGame);
        if takes_panel {
            self.send(who, &format!("{CMD_MOD_REQUEST} 0 0"));
            self.players[who].seen.clear();
        }
        self.send(who, &format!("jointeam {team}"));
        self.send(who, "joinclass 1");
        who
    }

    pub fn run(&mut self, seconds: f64) {
        self.frames((seconds * 100.0).round() as u32, 1);
    }

    /// Each player sends one command for every `each` frames, as with a low `fps_max`.
    pub fn frames(&mut self, count: u32, each: u8) {
        for frame in 0..count {
            for p in &mut self.players {
                let sends = frame % u32::from(each) == 0;
                if sends && p.probe.state() == &ProbeState::InGame {
                    p.probe.queue_cmd(GoldSrcUserCmd {
                        msec: 10 * each,
                        buttons: p.buttons,
                        viewangles: p.angles.into(),
                        forwardmove: p.forward,
                        ..GoldSrcUserCmd::default()
                    });
                }
                p.probe.pump(self.now);
                if let Some(all) = &mut p.all {
                    // The log of the client leaves these two out.
                    let others = p.probe.entities().values();
                    all.extend(others.map(|state| format!("Entity {state:?}")));
                    all.push(format!("Own {:?}", p.probe.client_data()));
                }
                let plain = p.probe.core().userinfo().get(MOD_CAPABILITY_KEY).is_none();
                for msg in p.probe.messages() {
                    if let Some(all) = &mut p.all {
                        all.push(format!("{msg:?}"));
                    }
                    p.seen.extend(shown(msg));
                    if let SvcMessage::ResourceList { resources, .. } = msg {
                        let names = resources.iter().map(|r| format!("file {}", r.filename));
                        p.seen.extend(names);
                        // 1 is `RES_FATALIFMISSING`: a client without the file leaves.
                        let needed = resources.iter().filter(|r| r.flags & 1 != 0);
                        p.seen
                            .extend(needed.map(|r| format!("needs {}", r.filename)));
                    }
                    if plain && let Some(why) = p.check.problem(msg) {
                        panic!("the original client cannot read {why}");
                    }
                }
                p.probe.clear_messages();
                assert_eq!(p.probe.stats().parse_errors, 0);
            }
            self.now += 0.01;
            self.server.frame(&mut self.net, self.now);
        }
    }

    pub fn send(&mut self, who: usize, command: &str) {
        self.players[who].probe.send_stringcmd(command);
        self.run(0.4);
    }

    /// Holds these keys for a moment.
    pub fn press(&mut self, who: usize, buttons: u16) {
        for buttons in [buttons, 0] {
            self.players[who].buttons = buttons;
            self.run(0.1);
        }
    }

    /// Looks a little down and presses the key to use things.
    pub fn use_key(&mut self, who: usize) {
        let angles = std::mem::replace(&mut self.players[who].angles, [40.0, 0.0, 0.0]);
        self.press(who, IN_USE);
        self.players[who].angles = angles;
    }

    /// Sends the command and expects a line that starts with `kind` and has `text` in it.
    pub fn expect(&mut self, who: usize, command: &str, kind: &str, text: &str) {
        self.players[who].seen.clear();
        self.send(who, command);
        self.expect_seen(who, command, kind, text);
    }

    pub fn expect_seen(&self, who: usize, after: &str, kind: &str, text: &str) {
        let seen = &self.players[who].seen;
        assert!(
            seen.iter().any(|l| l.starts_with(kind) && l.contains(text)),
            "after `{after}` no {kind} with {text:?}: {seen:#?}, faults: {:#?}",
            self.server.game().host.list_faults()
        );
    }

    pub fn finish(&self) {
        let host = &self.server.game().host;
        for m in host.list_mods() {
            assert_eq!(m.status, ModStatus::Active, "{}", m.id);
        }
        let faults = host.list_faults();
        assert!(faults.is_empty(), "{faults:#?}");
    }
}

/// The last line an AMXX plugin wrote into the console of `who`.
pub fn console_line(b: &Bench, who: usize) -> String {
    let lines = seen(b, who, "text 2: %s [\"");
    let line = lines.last().expect("a line in the console");
    let text = line.split('"').nth(1).unwrap();
    text.split("\\n").next().unwrap().to_string()
}

/// A test that has failed also says what went wrong inside of the plugins.
impl Drop for Bench {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for fault in self.server.game().host.list_faults() {
                println!("{} at {}: {}", fault.mod_id, fault.trigger, fault.error);
            }
        }
    }
}

/// The lines of `who` since the last command that start with `kind`.
pub fn seen<'a>(b: &'a Bench, who: usize, kind: &str) -> Vec<&'a str> {
    let lines = b.players[who].seen.iter().map(String::as_str);
    lines.filter(|l| l.starts_with(kind)).collect()
}
