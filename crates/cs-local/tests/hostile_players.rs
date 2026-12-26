//! Players who send what no client sends: the server with the real rules goes on, does not take
//! long over anything and does not fill the memory. The same numbers always send the same.

mod hostile;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use cs_assets::bsp::BspMap;
use cs_assets::test_maps;
use cs_engine::{Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_local::map_check::many::peak_memory;
use cs_mod_host::{ModdedGame, ServerModHost};
use cs_probe::{ProbeClient, ProbeConfig, ProbeState};
use cs_proto48::crypto::{com_block_sequence_crc_byte, com_munge, md5_digest, md5_hex};
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::handshake::{encode_challenge_rcon, encode_getchallenge, encode_rcon};
use cs_proto48::messages::clc;
use cs_proto48::netchan::make_frag_id;
use cs_proto48::query::{
    encode_a2a_ping, encode_a2s_info_request, encode_a2s_player_request, encode_a2s_rules_request,
};
use cs_transport::{LoopbackHub, PeerAddr};
use cs_vfs::Vfs;
use glam::Vec3;

use hostile::{Faults, LETTERS, Rng, Twist, message, odd_arguments, odd_word, shown, spoil};

const PLAYERS: usize = 16;
/// The time between two frames: long, for a server takes only so many commands a second.
const STEP: f64 = 0.25;

type Game = Server<ModdedGame<CsGame>>;

struct Rig {
    server: Box<Game>,
    hub: LoopbackHub,
    now: f64,
    players: Vec<ProbeClient<Twist>>,
    faults: Faults,
    map: Arc<BspMap>,
    raw: Vec<u8>,
    files: Vfs,
    /// How often a player was in the game when a frame began.
    played: usize,
}

fn new_server(raw: &[u8], map: &Arc<BspMap>, files: &Vfs) -> Box<Game> {
    let map = ServerMap::from_bsp("de_hostile", raw, map.clone()).expect("a map with a header");
    let mut game = CsGame::new();
    game.load_motd(files);
    game.load_map_cycle(files);
    let cfg = ServerConfig {
        max_clients: PLAYERS as u8,
        ..ServerConfig::default()
    };
    let game = ModdedGame::new(game, ServerModHost::new());
    let mut server = cs_local::new_server_boxed(cfg, map, game, files);
    for line in [
        "mp_consistency 0",
        "mp_startmoney 16000",
        "mp_buytime 999",
        "mp_freezetime 0",
        "mp_limitteams 0",
        "mp_autoteambalance 0",
        "mp_autokick 0",
        "mp_timelimit 0",
        "mp_chattime 0",
        "rcon_password hostile",
        "sv_allowupload 1",
        "sv_voiceenable 1",
    ] {
        server.console_command(line);
    }
    server
}

impl Rig {
    fn new() -> Self {
        let source = test_maps::four_bombs();
        let raw = source.compile();
        let files = test_maps::game_with([]);
        let map = BspMap::parse("de_hostile", &raw, &files).expect("a map that loads");
        let map = Arc::new(map);
        let mut rig = Self {
            server: new_server(&raw, &map, &files),
            hub: LoopbackHub::new(),
            now: 0.0,
            players: Vec::new(),
            faults: Faults::default(),
            map,
            raw,
            files,
            played: 0,
        };
        for _ in 0..PLAYERS {
            rig.join("player");
        }
        rig.settle();
        rig
    }

    fn client(&mut self, name: &str) -> ProbeClient<Twist> {
        let end = Twist::new(self.hub.connect());
        let cfg = ProbeConfig {
            name: name.to_string(),
            steam_id: 76_561_197_960_265_728 + u64::from(end.id()),
            cdkey_md5_hex: md5_hex(format!("player {}", end.id()).as_bytes()),
        };
        let mut client = ProbeClient::new(end, PeerAddr::Loopback(0), cfg);
        client.connect();
        client
    }

    fn join(&mut self, name: &str) {
        let client = self.client(name);
        self.players.push(client);
    }

    /// Everybody plays, without anything odd.
    fn settle(&mut self) {
        for _ in 0..60 {
            self.now += 0.05;
            for client in &mut self.players {
                client.pump(self.now);
            }
            self.server.frame(&mut self.hub, self.now);
        }
        for (n, client) in self.players.iter_mut().enumerate() {
            client.send_stringcmd(&format!("jointeam {}", n % 2 + 1));
        }
        for _ in 0..10 {
            self.now += 0.05;
            for client in &mut self.players {
                client.pump(self.now);
                client.send_stringcmd("joinclass 1");
            }
            self.server.frame(&mut self.hub, self.now);
        }
        for client in &self.players {
            assert!(in_game(client), "{:?}", client.state());
        }
    }

    /// One frame. Who is out comes in again, and after a fault there is a new server.
    fn frame(&mut self, tell: impl FnOnce() -> String) {
        self.now += STEP;
        for n in 0..self.players.len() {
            if self.players[n].state().is_terminal() {
                self.players[n] = self.client("again");
            }
            self.played += usize::from(in_game(&self.players[n]));
            let now = self.now;
            // The end of the player itself is not what this is about.
            self.players[n].pump(now);
        }
        let (server, hub, now) = (&mut self.server, &mut self.hub, self.now);
        if !self.faults.watch(tell, || server.frame(hub, now)) {
            self.server = new_server(&self.raw, &self.map, &self.files);
            self.hub = LoopbackHub::new();
            let count = self.players.len();
            self.players.clear();
            for _ in 0..count {
                self.join("again");
            }
            self.settle();
        }
    }

    fn check(&self, frames: usize) {
        self.faults.check();
        let share = self.played as f64 / (frames * self.players.len()) as f64;
        println!("{share:.2} of the players in the game");
        assert!(share > 0.5, "only {share:.2} of the players in the game");
        if let Some(bytes) = peak_memory() {
            println!("{} MB at most", bytes >> 20);
            assert!(bytes < 2 << 30, "{bytes} bytes of memory");
        }
    }
}

fn in_game(client: &ProbeClient<Twist>) -> bool {
    matches!(client.state(), ProbeState::InGame)
}

/// Commands whose arguments are read, and some that open what others need.
const KNOWN: [&str; 84] = [
    "menuselect",
    "chooseteam",
    "showbriefing",
    "jointeam",
    "joinclass",
    "say",
    "say_team",
    "ignoremsg",
    "timeleft",
    "listmaps",
    "listplayers",
    "votemap",
    "vote",
    "become_vip",
    "specmode",
    "spec_mode",
    "spec_set_ad",
    "follow",
    "follownext",
    "client_buy_open",
    "client_buy_close",
    "buy",
    "buyequip",
    "buyammo1",
    "buyammo2",
    "cl_setautobuy",
    "cl_setrebuy",
    "cl_autobuy",
    "cl_rebuy",
    "primammo",
    "vesthelm",
    "hegren",
    "flash",
    "ak47",
    "m4a1",
    "shield",
    "nightvision",
    "radio1",
    "radio2",
    "radio3",
    "drop",
    "use",
    "lastinv",
    "weapon_knife",
    "give",
    "give_all",
    "ammo_full",
    "rethrow",
    "kill",
    "kz_checkpoint",
    "kz_teleport",
    "kz_start",
    "vban",
    "VModEnable",
    "setinfo",
    "fullinfo",
    "fullupdate",
    "dlfile",
    "god",
    "notarget",
    "fly",
    "noclip",
    "pause",
    "setpause",
    "unpause",
    "status",
    "ping",
    "stat",
    "tell",
    "showinfo",
    "kick",
    "new",
    "sendres",
    "spawn",
    "sendents",
    "begin",
    "coverme",
    "!votemap",
    "impulse",
    "fov",
    "/lang",
    "amx_menu",
    "+attack",
    "say /lang",
];

/// Every word in the source of the server that could be the name of a command.
fn names_in_the_source() -> BTreeSet<String> {
    fn walk(dir: &Path, names: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).expect("a folder of the source") {
            let path = entry.expect("a file").path();
            if path.is_dir() {
                walk(&path, names);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source file");
                let is_name = |s: &&str| {
                    (2..32).contains(&s.len())
                        && s.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                };
                names.extend(text.split('"').filter(is_name).map(str::to_string));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut names = BTreeSet::new();
    for part in ["cs-game/src", "cs-engine/src", "cs-mod-host/src"] {
        walk(&crates.join(part), &mut names);
    }
    names
}

fn stringcmd(line: &[u8]) -> Vec<u8> {
    let mut out = vec![clc::STRINGCMD];
    out.extend(line.iter().filter(|&&b| b != 0));
    out.push(0);
    out
}

/// The words as they come from the client, a few to each player and frame.
fn send_lines(rig: &mut Rig, lines: Vec<Vec<u8>>) -> usize {
    const EACH: usize = 18;
    let mut frames = 0;
    for part in lines.chunks(EACH * PLAYERS) {
        for (client, lines) in rig.players.iter_mut().zip(part.chunks(EACH)) {
            client.transport_mut().more = lines.iter().flat_map(|l| stringcmd(l)).collect();
        }
        let tell = || {
            let lines: Vec<_> = part.iter().map(|l| shown(l)).collect();
            lines.join("\n       ")
        };
        rig.frame(tell);
        frames += 1;
    }
    frames
}

/// A letter that is longer than a byte at each place of the argument.
#[test]
fn a_long_letter_at_any_place_of_a_command_stops_no_server() {
    let mut rig = Rig::new();
    let mut lines = Vec::new();
    for place in 0..44 {
        for letter in LETTERS {
            for name in KNOWN {
                if ["kick", "new"].contains(&name) && place > 4 {
                    continue;
                }
                let mut line = name.as_bytes().to_vec();
                line.push(b' ');
                line.resize(line.len() + place, b'a');
                line.extend(letter);
                line.extend(b"aaaaaaaa");
                lines.push(line);
            }
            // A name of a spray has 32 letters.
            if place < 32 {
                let mut line = [b"dlfile !MD5", &b"a".repeat(place)[..], letter].concat();
                line.resize("dlfile !MD5".len() + 32, b'a');
                lines.push(line);
            }
        }
    }
    let mut rng = Rng(1);
    for n in (1..lines.len()).rev() {
        lines.swap(n, rng.below(n + 1));
    }
    let frames = send_lines(&mut rig, lines);
    rig.check(frames);
}

#[test]
fn odd_words_behind_any_command_stop_no_server() {
    let mut rig = Rig::new();
    let mut rng = Rng(2);
    let mut lines = Vec::new();
    let names = names_in_the_source();
    assert!(names.len() > 1000 && names.contains("votemap"));
    for name in &names {
        for _ in 0..2 {
            lines.push([name.as_bytes(), &odd_arguments(&mut rng)].concat());
        }
    }
    for _ in 0..90 {
        for name in KNOWN {
            lines.push([name.as_bytes(), &odd_arguments(&mut rng)].concat());
        }
    }
    for n in (1..lines.len()).rev() {
        lines.swap(n, rng.below(n + 1));
    }
    let half = lines.split_off(lines.len() / 2);
    let mut frames = send_lines(&mut rig, lines);
    rig.server.console_command("sv_cheats 1");
    frames += send_lines(&mut rig, half);
    rig.check(frames);
}

#[test]
fn odd_names_and_settings_stop_no_server() {
    const KEYS: [&str; 20] = [
        "name",
        "model",
        "topcolor",
        "bottomcolor",
        "rate",
        "cl_updaterate",
        "cl_lw",
        "cl_lc",
        "cl_dlmax",
        "_vgui_menus",
        "_cl_autowepswitch",
        "_ah",
        "lang",
        "team",
        "*hltv",
        "*sid",
        "password",
        "hud_classautokill",
        "friends",
        "x",
    ];
    let mut rig = Rig::new();
    let mut rng = Rng(3);
    let frames = 500;
    for n in 0..frames {
        let mut sent = Vec::new();
        for client in &mut rig.players {
            let key = rng.pick(&KEYS);
            let word = odd_word(&mut rng);
            let line = match rng.below(4) {
                0 => [
                    b"fullinfo \"\\name\\x\\",
                    key.as_bytes(),
                    b"\\",
                    &word,
                    b"\"",
                ]
                .concat(),
                1 => [b"setinfo ", &word[..], b" ", key.as_bytes()].concat(),
                _ => [b"setinfo ", key.as_bytes(), b" \"", &word, b"\""].concat(),
            };
            // The name is used by these.
            let mut more = stringcmd(&line);
            let use_it = rng.pick(&["say x", "status", "say_team x", "votemap 1", "vote 1"]);
            more.extend(stringcmd(use_it.as_bytes()));
            client.transport_mut().more = more;
            sent.push(shown(&line));
        }
        // The name somebody comes with.
        let word = odd_word(&mut rng);
        sent.push(format!("connect as {}", shown(&word)));
        let place = n % PLAYERS;
        let mut newcomer = rig.client("newcomer");
        newcomer.transport_mut().out_packet = Some(Box::new(move |data| {
            let old = b"\\name\\newcomer";
            if let Some(at) = data.windows(old.len()).position(|w| w == old) {
                data.splice(at + 6..at + old.len(), word.iter().copied());
            }
        }));
        if n % 4 == 0 {
            rig.players[place].send_stringcmd("dropclient");
            rig.players[place] = newcomer;
        }
        if n % 9 == 0 {
            rig.server.console_command("status");
            rig.server.console_command("users");
            rig.server.console_command(&format!("kick # {n}"));
        }
        rig.frame(|| sent.join("\n       "));
    }
    rig.check(frames);
}

/// Requests without a connection as programs send them.
fn requests(rig: &mut Rig) -> Vec<Vec<u8>> {
    let mut client = rig.client("asks");
    client.transport_mut().seen = Some(Vec::new());
    for _ in 0..12 {
        rig.now += 0.05;
        client.pump(rig.now);
        rig.server.frame(&mut rig.hub, rig.now);
    }
    client.send_stringcmd("dropclient");
    let seen = client.transport_mut().seen.take().unwrap_or_default();
    let mut all: Vec<_> = seen
        .into_iter()
        .filter(|d| d.starts_with(&[0xff; 4]))
        .collect();
    assert!(all.iter().any(|d| d.windows(7).any(|w| w == b"connect")));
    all.extend([
        encode_getchallenge(true),
        encode_getchallenge(false),
        encode_challenge_rcon(),
        encode_rcon(1234, "hostile", "status"),
        encode_rcon(1234, "wrong", "say \"hello there\""),
        encode_a2s_info_request(None),
        encode_a2s_info_request(Some(77)),
        encode_a2s_player_request(-1),
        encode_a2s_rules_request(-1),
        encode_a2a_ping(),
    ]);
    for text in [
        "info",
        "info 48",
        "details",
        "infostring",
        "players",
        "rules",
        "ping",
        "log",
        "rcon",
        "rcon \"\" \"\"",
        "getchallenge valve",
        "connect 48 1 \"\\prot\\3\\unique\\-1\\raw\\steam\" \"\\name\\x\"",
    ] {
        all.push([&[0xff; 4], text.as_bytes(), b"\n"].concat());
    }
    all
}

#[test]
fn odd_requests_without_a_connection_stop_no_server() {
    let mut rig = Rig::new();
    let mut rng = Rng(4);
    let whole = requests(&mut rig);
    let frames = 160;
    for _ in 0..frames {
        let mut sent = Vec::new();
        for _ in 0..240 {
            let mut data = whole[rng.below(whole.len())].clone();
            if !rng.one_in(8) {
                spoil(&mut rng, &mut data, 4);
            }
            data.truncate(4000);
            // Each from somewhere else, for one address gets only so many answers.
            rig.hub.inject(1000 + rng.below(4000) as u32, &data);
            sent.push(shown(&data));
        }
        rig.frame(|| sent.join("\n       "));
    }
    let denied = rig.server.net_stats().oob_denied;
    println!("{denied} of {} not answered", frames * 240);
    assert!(denied < 20_000, "{denied} requests were not even read");
    rig.check(frames);
}

/// A movement message with a right checksum around any numbers.
fn odd_move(rng: &mut Rng, sequence: u32) -> Vec<u8> {
    let mut body = vec![rng.next() as u8, rng.below(3) as u8, rng.below(6) as u8];
    let len = rng.below(200);
    body.extend(rng.bytes(len));
    let crc = com_block_sequence_crc_byte(&body, sequence);
    com_munge(&mut body, sequence as i32);
    let mut out = vec![clc::MOVE, body.len() as u8, crc];
    out.extend(body);
    out
}

/// One message of a client with any contents.
fn odd_message(rng: &mut Rng) -> Vec<u8> {
    match rng.below(12) {
        0 | 1 => stringcmd(&[b"say", &odd_arguments(rng)[..]].concat()),
        2 => vec![clc::DELTA, rng.next() as u8],
        3 | 4 => message(|w| {
            let count = rng.below(5);
            w.write_u8(clc::RESOURCELIST);
            let lie = rng.whole() as u16;
            w.write_u16(if rng.one_in(6) { lie } else { count as u16 });
            for _ in 0..count {
                w.write_bytes(&odd_word(rng));
                w.write_u8(0);
                w.write_u8(rng.below(7) as u8);
                w.write_u16(rng.whole() as u16);
                w.write_u32(rng.whole() as u32);
                let flags = rng.pick(&[0, 4, 4, 255, 1]);
                w.write_u8(flags);
                if flags & 4 != 0 {
                    w.write_bytes(&rng.bytes(16));
                }
            }
        }),
        5 => message(|w| {
            w.write_u8(clc::TMOVE);
            (0..3).for_each(|_| w.write_f32(rng.float()));
        }),
        6 => message(|w| {
            let len = rng.below(100);
            w.write_u8(clc::FILECONSISTENCY);
            w.write_u16(len as u16);
            w.write_bytes(&rng.bytes(len));
        }),
        7 | 8 => message(|w| {
            let voice = odd_voice(rng);
            w.write_u8(clc::VOICEDATA);
            w.write_u16(voice.len() as u16);
            w.write_bytes(&voice);
        }),
        9 => vec![clc::HLTV, rng.below(5) as u8],
        10 => message(|w| {
            w.write_u8(clc::CVARVALUE);
            w.write_bytes(&odd_word(rng));
            w.write_u8(0);
        }),
        _ => message(|w| {
            w.write_u8(clc::CVARVALUE2);
            w.write_i32(rng.whole());
            for _ in 0..2 {
                w.write_bytes(&odd_word(rng));
                w.write_u8(0);
            }
        }),
    }
}

/// A packet of the voice of Steam with a right checksum, or anything.
fn odd_voice(rng: &mut Rng) -> Vec<u8> {
    let len = rng.below(300);
    if rng.one_in(3) {
        return rng.bytes(len);
    }
    let mut out = (76_561_197_960_265_728u64 + 5).to_le_bytes().to_vec();
    for _ in 0..rng.below(5) {
        let tag = rng.pick(&[0u8, 6, 11, 3, 4, 7]);
        out.push(tag);
        let size = rng.below(60);
        let lie = if rng.one_in(4) {
            rng.whole() as u16
        } else {
            size as u16
        };
        out.extend(lie.to_le_bytes());
        if tag == 6 {
            out.extend(((size / 2) as u16).to_le_bytes());
            out.extend(rng.bytes(size));
        }
    }
    let mut crc = !0u32;
    for byte in &out {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    out.extend((!crc).to_le_bytes());
    out
}

/// The head of a fragment, and its piece, in front of the messages.
fn put_fragment(rng: &mut Rng, body: &mut Vec<u8>, file: bool) {
    let total = rng.pick(&[1u16, 1, 2, 3, 40, 1000, 65_535, 0]);
    let id = if rng.one_in(6) {
        rng.whole() as u16
    } else {
        (rng.below(usize::from(total)) + 1) as u16
    };
    let len = rng.below(700);
    let piece = if file {
        odd_file(rng)
    } else {
        let mut piece = odd_message(rng);
        piece.resize(piece.len().max(len), clc::STRINGCMD);
        piece
    };
    let head = message(|w| {
        if file {
            w.write_u8(0);
        }
        w.write_u8(1);
        w.write_u32(make_frag_id(id, total));
        let lie = |rng: &mut Rng, n: usize| {
            if rng.one_in(8) {
                rng.whole() as u16
            } else {
                n as u16
            }
        };
        w.write_u16(lie(rng, 0));
        w.write_u16(lie(rng, piece.len()));
        if !file {
            w.write_u8(0);
        }
    });
    body.splice(0..0, head.into_iter().chain(piece));
}

/// A spray as the client uploads it, mostly not a whole one.
fn odd_file(rng: &mut Rng) -> Vec<u8> {
    let logo = cs_assets::spray::test_logo(16);
    let mut wad = cs_assets::spray::spray_wad(&logo, [255, 160, 0]).expect("a spray");
    if !rng.one_in(4) {
        spoil(rng, &mut wad, 0);
    }
    let name = if rng.one_in(5) {
        odd_word(rng)
    } else {
        format!("!MD5{}", md5_hex(&wad)).into_bytes()
    };
    message(|w| {
        w.write_bytes(&name);
        w.write_u8(0);
        w.write_str(rng.pick(&["uncompressed", "bz2", "", "BZ2"]));
        let size = wad.len() as u32;
        w.write_u32(if rng.one_in(5) {
            rng.whole() as u32
        } else {
            size
        });
        w.write_bytes(&wad);
    })
}

/// Tells the server of the spray that comes next.
fn announce(wad: &[u8]) -> Vec<u8> {
    message(|w| {
        w.write_u8(clc::RESOURCELIST);
        w.write_u16(1);
        w.write_str("tempdecal.wad");
        w.write_u8(3);
        w.write_u16(0);
        w.write_u32(wad.len() as u32);
        w.write_u8(4);
        w.write_bytes(&md5_digest(wad));
    })
}

#[test]
fn odd_packets_of_players_stop_no_server() {
    let mut rig = Rig::new();
    let frames = 700;
    for n in 0..frames {
        for (place, client) in rig.players.iter_mut().enumerate() {
            let mut rng = Rng((n * PLAYERS + place) as u64);
            let sequence = client.outgoing_sequence().unwrap_or(0);
            let kind = rng.below(10);
            let cmd = GoldSrcUserCmd {
                lerp_msec: rng.whole() as i16,
                msec: rng.next() as u8,
                viewangles: Vec3::new(rng.float(), rng.float(), rng.float()),
                forwardmove: rng.float(),
                sidemove: rng.float(),
                upmove: rng.float(),
                lightlevel: rng.next() as u8,
                buttons: rng.next() as u16,
                impulse: rng.next() as u8,
                weaponselect: rng.next() as u8,
                impact_index: rng.whole(),
                impact_position: Vec3::new(rng.float(), rng.float(), rng.float()),
            };
            client.queue_cmd(cmd);
            let net = client.transport_mut();
            (net.out_messages, net.out_packet) = (None, None);
            match kind {
                0..=2 => net.more = (0..4).flat_map(|_| odd_message(&mut rng)).collect(),
                3 => net.more = odd_move(&mut rng, sequence),
                4 => net.more = announce(&odd_file(&mut rng)),
                5 | 6 => {
                    net.out_packet = Some(Box::new(move |data| {
                        if data.len() < 9 || data[..4] == [0xff; 4] || data[3] & 0x40 != 0 {
                            return;
                        }
                        data[3] |= 0x40;
                        let key = i32::from(data[0]);
                        let mut body = data.split_off(8);
                        cs_proto48::crypto::com_unmunge2(&mut body, key);
                        let file = rng.one_in(3);
                        put_fragment(&mut rng, &mut body, file);
                        body.truncate(3900);
                        cs_proto48::crypto::com_munge2(&mut body, key);
                        data.extend(body);
                    }));
                }
                7 => net.out_messages = Some(Box::new(move |body| spoil(&mut rng, body, 0))),
                8 => net.out_packet = Some(Box::new(move |data| spoil(&mut rng, data, 0))),
                _ => {}
            }
        }
        if n % 5 == 0 {
            for slot in 0..PLAYERS as u8 {
                rig.server.query_client_cvar(slot, "rate");
                rig.server.query_client_cvar2(slot, 7, "fps_max");
            }
        }
        rig.frame(|| format!("frame {n}"));
        for slot in 0..PLAYERS as u8 {
            rig.server.take_cvar_responses(slot);
        }
    }
    let stats = rig.server.net_stats();
    println!("{stats:?}");
    assert!(stats.payloads_rejected > 100 && stats.datagrams_rejected > 100);
    rig.check(frames);
}
