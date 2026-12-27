//! The server a test runs on, with players that have the original client. It runs as fast as it can.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use cs_engine::precache::ModelLoader;
use cs_engine::{ConsoleOutcome, Server, ServerAssets, ServerConfig, ServerMap};
use cs_game::{CsGame, GameState};
use cs_mod_host::live::{LiveError, LiveHost, LiveValue};
use cs_mod_host::natives::EngineOp;
use cs_mod_host::view::Refresh;
use cs_mod_host::{ModCallOutcome, ModdedGame, ServerModHost};
use cs_mod_py::runtime::testing::{Acted, Stage};
use cs_probe::plain::{PlainCheck, shown};
use cs_probe::{ProbeClient, ProbeConfig, ProbeState};
use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::{DeltaRegistry, GoldSrcUserCmd};
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::CsUserMsg;
use cs_transport::{LoopbackEndpoint, LoopbackHub, PacketTransport, PeerAddr, TransportError};
use glam::Vec3;

/// Seconds of game time in one frame.
const FRAME: f64 = 0.01;
/// After so much game time or real time a test is ended. A server built without `--release` is many
/// times slower.
const MAX_GAME_TIME: f64 = if cfg!(test) { 300.0 } else { 3600.0 };
const MAX_REAL_TIME: Duration = Duration::from_secs(if cfg!(debug_assertions) { 600 } else { 60 });
/// The longest wait for a player to be in the game, in seconds.
const JOIN: f64 = 10.0;
/// The game drops a line of the chat that comes sooner after the last one of the same player.
const CHAT_PAUSE: f64 = 0.7;

/// What the host writes before every error of a plugin.
const TRAPPED: &str = "WASM mod trapped or exceeded limits: ";

type Loader = dyn Fn(&str) -> Result<ServerMap, String>;

/// Each player has an address of their own, as on a server on the internet. The server makes the
/// Steam id from it, so the players of a test do not share one id as players on this computer do.
struct Homes(LoopbackHub);

impl PacketTransport for Homes {
    fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
        let (from, data) = self.0.recv()?;
        let PeerAddr::Loopback(id) = from else {
            return Some((from, data));
        };
        let [_, a, b, c] = id.to_be_bytes();
        Some((PeerAddr::Udp(([10, a, b, c], 27005).into()), data))
    }

    fn send(&mut self, to: PeerAddr, data: &[u8]) -> Result<(), TransportError> {
        let PeerAddr::Udp(SocketAddr::V4(home)) = to else {
            return self.0.send(to, data);
        };
        let [_, a, b, c] = home.ip().octets();
        let id = u32::from_be_bytes([0, a, b, c]);
        self.0.send(PeerAddr::Loopback(id), data)
    }
}

pub struct World {
    server: Server<ModdedGame<CsGame>>,
    hub: Homes,
    players: BTreeMap<u8, Player>,
    maps: Box<Loader>,
    now: f64,
    started: Instant,
    /// Errors of plugins that were told already.
    faults: usize,
    /// Real milliseconds of the frames since `measure`.
    pub frames: Vec<f64>,
}

struct Player {
    name: String,
    probe: ProbeClient<LoopbackEndpoint>,
    check: PlainCheck,
    /// What the player was told since the last thing they did.
    seen: Vec<String>,
    /// The parts of a long menu, until the last one is there.
    menu: String,
    angles: Vec3,
    keys: u16,
    /// When they wrote into the chat the last time.
    wrote: f64,
}

/// A failed step in words; the test shows it with its line.
type Step = Result<LiveValue, LiveError>;

fn failed(why: impl Into<String>) -> LiveError {
    LiveError::Now(why.into())
}

impl World {
    pub fn new(
        host: ServerModHost,
        map: &str,
        maps: Box<Loader>,
        models: Option<ModelLoader>,
    ) -> Result<Self, String> {
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        for (name, value) in [
            ("mp_freezetime", "0"),
            ("mp_autoteambalance", "0"),
            ("mp_limitteams", "0"),
            ("mp_buy_anywhere", "1"),
            // The players of a test have no files of the game to answer for.
            ("mp_consistency", "0"),
        ] {
            cvars.set(name, value);
        }
        let config = ServerConfig {
            max_clients: 32,
            ..ServerConfig::default()
        };
        let server = Server::new_with_assets(
            config,
            maps(map)?,
            ModdedGame::new(CsGame::new(), host),
            DeltaRegistry::cs16_default(),
            cvars,
            ServerAssets {
                model_loader: models,
                ..ServerAssets::default()
            },
        );
        Ok(Self {
            server,
            hub: Homes(LoopbackHub::new()),
            players: BTreeMap::new(),
            maps,
            now: 0.0,
            started: Instant::now(),
            faults: 0,
            frames: Vec::new(),
        })
    }

    pub fn host(&mut self) -> &mut ServerModHost {
        &mut self.server.game_mut().host
    }

    /// The new errors of plugins, in words.
    pub fn new_faults(&mut self) -> Option<String> {
        let all = self.server.game().host.list_faults();
        let new = all.len().saturating_sub(self.faults);
        self.faults = all.len();
        let texts = all.iter().take(new);
        let texts: Vec<_> = texts
            .map(|f| {
                let error = f.error.strip_prefix(TRAPPED).unwrap_or(&f.error);
                format!("{} made an error in {}:\n{error}", f.mod_id, f.trigger)
            })
            .collect();
        (!texts.is_empty()).then(|| texts.join("\n"))
    }

    pub fn run(&mut self, seconds: f64) -> Result<(), LiveError> {
        for _ in 0..(seconds / FRAME).round().max(1.0) as u64 {
            self.frame()?;
        }
        Ok(())
    }

    fn frame(&mut self) -> Result<(), LiveError> {
        for p in self.players.values_mut() {
            p.pump(self.now)?;
        }
        self.now += FRAME;
        let start = Instant::now();
        self.server.frame(&mut self.hub, self.now);
        self.frames.push(start.elapsed().as_secs_f64() * 1000.0);
        if let Some(map) = self.server.take_pending_change_level() {
            self.change_map(&map)?;
        }
        Ok(())
    }

    fn cs(&self) -> &GameState {
        self.server.game().inner.state()
    }

    /// Runs until everybody can move and no new round is about to begin: a map starts with two
    /// seconds in which nobody can, and the first player of the second team starts the round anew.
    fn round_goes_on(&mut self) -> Result<(), LiveError> {
        let end = self.now + JOIN;
        loop {
            let rules = &self.cs().rules;
            let waits = rules.is_freeze_period() || rules.restart_round_time() > 0.0;
            if !waits || self.now > end {
                return Ok(());
            }
            self.frame()?;
        }
    }

    fn over(&self) -> bool {
        self.now > MAX_GAME_TIME || self.started.elapsed() > MAX_REAL_TIME
    }

    fn change_map(&mut self, name: &str) -> Result<(), LiveError> {
        let map = (self.maps)(name).map_err(failed)?;
        self.server.change_map(map);
        Ok(())
    }

    /// Runs until every player is on the map that was started.
    fn all_back(&mut self) -> Result<(), LiveError> {
        self.run(0.5)?;
        let end = self.now + JOIN;
        while let Some(p) = self.players.values().find(|p| !p.is_in()) {
            if self.now > end {
                return Err(failed(format!("{} did not come to the new map", p.name)));
            }
            self.frame()?;
        }
        Ok(())
    }

    fn console(&mut self, line: &str) -> Step {
        match self.server.console_command(line) {
            ConsoleOutcome::Output(text) => {
                self.run(FRAME)?;
                Ok(text.trim_end().into())
            }
            ConsoleOutcome::ChangeLevel(map) => {
                self.change_map(&map)?;
                self.all_back()?;
                Ok("".into())
            }
            ConsoleOutcome::Quit => Err(failed("this line would end the server")),
        }
    }

    fn slots(&self) -> Vec<u8> {
        self.server.client_names().map(|(slot, ..)| slot).collect()
    }

    pub fn add_bot(&mut self, team: &str) -> Step {
        let line = match team {
            "" => "bot_add",
            "t" => "bot_add_t",
            "ct" => "bot_add_ct",
            _ => return Err(LiveError::value("a bot is in the team \"t\" or \"ct\"")),
        };
        let before = self.slots();
        self.console(line)?;
        self.run(0.1)?;
        self.round_goes_on()?;
        let new = self.slots().into_iter().find(|s| !before.contains(s));
        new.map(player_value).ok_or_else(|| failed("no bot came"))
    }

    fn add_player(&mut self, name: &str, team: &str, admin: bool) -> Step {
        let team = match team {
            "t" => 1,
            "ct" => 2,
            "spectator" => 6,
            _ => {
                return Err(LiveError::value(
                    "the team is \"t\", \"ct\" or \"spectator\"",
                ));
            }
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || " _-".contains(c);
        if name.is_empty() || name.len() > 31 || !name.chars().all(plain) {
            let why = "a name has 1 to 31 letters, digits, spaces, `_` and `-`";
            return Err(LiveError::value(why));
        }
        if self.server.client_names().any(|(_, n, _)| n == name) {
            return Err(LiveError::value(format!(
                "there is a player {name} already"
            )));
        }
        if admin {
            let services = self.host().services();
            services.lock().admins.load_admins_toml_str(&format!(
                "[[admins]]\nauth = \"{name}\"\naccess = \"abcdefghijklmnopqrstu\"\n"
            ));
        }
        let endpoint = self.hub.0.connect();
        let config = ProbeConfig {
            name: name.to_string(),
            steam_id: 76_561_197_960_265_728 + u64::from(endpoint.id()),
            cdkey_md5_hex: md5_hex(name.as_bytes()),
        };
        let mut player = Player {
            name: name.to_string(),
            probe: ProbeClient::new(endpoint, PeerAddr::Loopback(0), config),
            check: PlainCheck::default(),
            seen: Vec::new(),
            menu: String::new(),
            angles: Vec3::ZERO,
            keys: 0,
            wrote: -CHAT_PAUSE,
        };
        player.probe.connect();
        let end = self.now + JOIN;
        while !player.is_in() {
            if self.now > end {
                let told = player.told();
                return Err(failed(format!("{name} could not join; {told}")));
            }
            player.pump(self.now)?;
            self.frame()?;
        }
        let slot = self.server.client_names().find(|(_, n, _)| *n == name);
        let slot = slot.map(|(slot, ..)| slot);
        let slot = slot.ok_or_else(|| failed(format!("{name} was sent away")))?;
        self.players.insert(slot, player);
        // What plugins told the player on the way in stays: a test may ask for the greeting.
        self.write(slot, &format!("jointeam {team}"))?;
        if team != 6 {
            self.write(slot, "joinclass 1")?;
            self.run(0.3)?;
            self.round_goes_on()?;
        }
        Ok(player_value(slot))
    }

    fn player(&mut self, slot: u8) -> Result<&mut Player, LiveError> {
        let why = "this works only for players that `t.player` made, not for bots";
        self.players
            .get_mut(&slot)
            .ok_or_else(|| LiveError::value(why))
    }

    /// Sends a command as the console of the player would, and waits until the answer is there.
    fn send(&mut self, slot: u8, line: &str) -> Step {
        self.player(slot)?.seen.clear();
        self.write(slot, line)
    }

    /// The same, and what the player was told before still counts.
    fn write(&mut self, slot: u8, line: &str) -> Step {
        self.player(slot)?.probe.send_stringcmd(line);
        self.run(0.1)?;
        Ok(LiveValue::None)
    }

    fn press(&mut self, slot: u8, keys: &str, seconds: f64) -> Step {
        let mut mask = 0;
        for key in keys.split_whitespace() {
            let found = KEYS.iter().find(|(name, _)| *name == key);
            let Some((_, bit)) = found else {
                let names: Vec<_> = KEYS.iter().map(|(name, _)| *name).collect();
                let why = format!("there is no key `{key}`, only {}", names.join(", "));
                return Err(LiveError::value(why));
            };
            mask |= bit;
        }
        let player = self.player(slot)?;
        player.seen.clear();
        player.keys = mask;
        let done = self.run(seconds);
        self.player(slot)?.keys = 0;
        done?;
        self.run(0.03)?;
        Ok(LiveValue::None)
    }

    fn look_at(&mut self, slot: u8, target: &LiveValue) -> Step {
        let place = |world: &Self, index: u16| {
            let edicts = world.server.edicts().iter_live();
            let mut found = edicts.filter(|(id, _)| id.index == index);
            found.next().map(|(_, e)| (e.vars.origin, e.vars.view_ofs))
        };
        let to = match target {
            LiveValue::Vec3(to) => Vec3::from_array(*to),
            LiveValue::Entity(handle) => {
                let found = place(self, (handle & 0xffff) as u16);
                found.ok_or_else(|| failed("it is gone"))?.0
            }
            _ => return Err(LiveError::value("look at a place or at an entity")),
        };
        let own = place(self, u16::from(slot) + 1).ok_or_else(|| failed("nobody is there"))?;
        let way = to - (own.0 + own.1);
        let pitch = -way.z.atan2(way.truncate().length()).to_degrees();
        let yaw = way.y.atan2(way.x).to_degrees();
        self.player(slot)?.angles = Vec3::new(pitch, yaw, 0.0);
        self.run(0.03)?;
        Ok(LiveValue::None)
    }

    fn expect(&mut self, slot: u8, text: &str, seconds: f64) -> Step {
        let end = self.now + seconds;
        loop {
            let now = self.now;
            let player = self.player(slot)?;
            if let Some(line) = player.seen.iter().find(|l| l.contains(text)) {
                return Ok(line.as_str().into());
            }
            if end <= now {
                let (name, told) = (&player.name, player.told());
                return Err(failed(format!("{name} saw no {text:?}; {told}")));
            }
            self.frame()?;
        }
    }

    fn step(&mut self, name: &str, args: &[LiveValue]) -> Step {
        let arg = |at: usize| args.get(at).unwrap_or(&LiveValue::None);
        let wrong = |at: usize, wanted: &str| {
            LiveError::value(format!("argument {} must be {wanted}", at + 1))
        };
        let text = |at: usize, usual: Option<&str>| match (arg(at), usual) {
            (LiveValue::Text(x), _) => Ok(x.clone()),
            (LiveValue::None, Some(usual)) => Ok(usual.to_string()),
            _ => Err(wrong(at, "a text")),
        };
        let seconds = |at: usize, usual: Option<f64>| match (arg(at), usual) {
            (LiveValue::Int(x), _) if *x >= 0 => Ok(*x as f64),
            (LiveValue::Float(x), _) if *x >= 0.0 => Ok(f64::from(*x)),
            (LiveValue::None, Some(usual)) => Ok(usual),
            _ => Err(wrong(at, "a number of seconds")),
        };
        let slot = || match arg(0) {
            LiveValue::Entity(x @ 1..=32) => Ok((*x - 1) as u8),
            _ => Err(wrong(0, "a player")),
        };
        match name {
            "test_begin" | "test_end" => self.run(FRAME)?,
            "test_player" => {
                let admin = !matches!(arg(2), LiveValue::None | LiveValue::Int(0));
                let (name, team) = (text(0, Some("Tester"))?, text(1, Some("ct"))?);
                return self.add_player(&name, &team, admin);
            }
            "test_bot" => return self.add_bot(&text(0, Some(""))?),
            "test_wait" => self.run(seconds(0, None)?)?,
            "test_say" => {
                let text = text(1, None)?;
                if text.contains(['"', '\n', ';']) {
                    return Err(wrong(1, "a text without quotes, semicolons and line ends"));
                }
                let slot = slot()?;
                while self.now < self.player(slot)?.wrote + CHAT_PAUSE {
                    self.frame()?;
                }
                self.player(slot)?.wrote = self.now;
                return self.send(slot, &format!("say \"{text}\""));
            }
            "test_command" => return self.send(slot()?, &text(1, None)?),
            "test_choose" => match arg(1) {
                LiveValue::Int(n @ 0..=9) => {
                    // The client sends 10 for the key 0.
                    let key = if *n == 0 { 10 } else { *n };
                    return self.send(slot()?, &format!("menuselect {key}"));
                }
                _ => return Err(wrong(1, "a key from 0 to 9")),
            },
            "test_press" => return self.press(slot()?, &text(1, None)?, seconds(2, Some(0.1))?),
            "test_look_at" => return self.look_at(slot()?, arg(1)),
            "test_expect" => {
                let wait = seconds(2, Some(2.0))?;
                return self.expect(slot()?, &text(1, None)?, wait);
            }
            "test_saw" => {
                let text = text(1, None)?;
                let seen = &self.player(slot()?)?.seen;
                return Ok(seen.iter().any(|l| l.contains(&text)).into());
            }
            "test_texts" => {
                let seen = &self.player(slot()?)?.seen;
                return Ok(LiveValue::List(
                    seen.iter().map(|l| l.as_str().into()).collect(),
                ));
            }
            "test_clear" => self.player(slot()?)?.seen.clear(),
            "test_console" => return self.console(&text(0, None)?),
            "test_new_round" => {
                self.console("sv_restartround 1")?;
                // The game looks at this cvar once a second.
                let end = self.now + JOIN;
                while self.cs().rules.restart_round_time() == 0.0 && self.now < end {
                    self.frame()?;
                }
                self.round_goes_on()?;
                self.run(0.1)?;
            }
            "test_change_map" => {
                self.change_map(&text(0, None)?)?;
                self.all_back()?;
            }
            _ => return Err(LiveError::value(format!("there is no `{name}`"))),
        }
        Ok(LiveValue::None)
    }
}

/// The keys of `t.press`: the bits of `usercmd_t::buttons` (HLSDK `in_buttons.h`).
const KEYS: &[(&str, u16)] = &[
    ("attack", 1 << 0),
    ("jump", 1 << 1),
    ("duck", 1 << 2),
    ("forward", FORWARD),
    ("back", BACK),
    ("use", 1 << 5),
    ("left", LEFT),
    ("right", RIGHT),
    ("attack2", 1 << 11),
    ("reload", 1 << 13),
];
const FORWARD: u16 = 1 << 3;
const BACK: u16 = 1 << 4;
const LEFT: u16 = 1 << 9;
const RIGHT: u16 = 1 << 10;

fn player_value(slot: u8) -> LiveValue {
    LiveValue::Entity(i64::from(slot) + 1)
}

impl Player {
    fn is_in(&self) -> bool {
        self.probe.state() == &ProbeState::InGame
    }

    /// What a real client does in a frame: send the keys, read what came.
    fn pump(&mut self, now: f64) -> Result<(), LiveError> {
        let way = |ahead: u16, back: u16| {
            let on = |bit| f32::from(self.keys & bit != 0);
            250.0 * (on(ahead) - on(back))
        };
        if self.is_in() {
            let cmd = GoldSrcUserCmd {
                msec: (FRAME * 1000.0) as u8,
                viewangles: self.angles,
                buttons: self.keys,
                forwardmove: way(FORWARD, BACK),
                sidemove: way(RIGHT, LEFT),
                ..GoldSrcUserCmd::default()
            };
            self.probe.queue_cmd(cmd);
        }
        self.probe.pump(now);
        let mut wrong = None;
        for msg in self.probe.messages() {
            if let SvcMessage::SetAngle(angles) = msg {
                self.angles = *angles;
            }
            let line = match msg {
                SvcMessage::UserMsg {
                    decoded:
                        CsUserMsg::ShowMenu {
                            multipart, text, ..
                        },
                    ..
                } => {
                    self.menu.push_str(text);
                    (!multipart).then(|| format!("menu: {}", std::mem::take(&mut self.menu)))
                }
                _ => shown(msg),
            };
            self.seen.extend(line.map(|line| without_colors(&line)));
            wrong = wrong.or(self.check.problem(msg));
        }
        self.probe.clear_messages();
        match wrong {
            Some(why) => {
                let name = &self.name;
                Err(failed(format!(
                    "the original client of {name} cannot read {why}"
                )))
            }
            None => Ok(()),
        }
    }

    /// The last lines for a message about a missing one.
    fn told(&self) -> String {
        let lines = self.seen.iter().filter(|l| !l.starts_with("effect: "));
        let lines: Vec<_> = lines
            .map(|l| format!("  {}", l.replace('\n', " / ")))
            .collect();
        match lines.len() {
            0 => "they were told nothing".to_string(),
            n => format!(
                "they were told:\n{}",
                lines[n.saturating_sub(12)..].join("\n")
            ),
        }
    }
}

/// Without the signs that color a line of the chat or of a menu.
fn without_colors(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some('y' | 'w' | 'r' | 'd' | 'R')) => {
                chars.next();
            }
            '\u{1}'..='\u{4}' => {}
            _ => out.push(c),
        }
    }
    out
}

/// The world as the plugin `mod_id` with the running test sees it.
pub struct Play<'a> {
    pub world: &'a RefCell<World>,
    pub mod_id: &'a str,
}

impl LiveHost for Play<'_> {
    fn call(
        &self,
        ops: Vec<EngineOp>,
        name: &str,
        args: &[LiveValue],
    ) -> (Result<LiveValue, LiveError>, Refresh) {
        let mut world = self.world.borrow_mut();
        let id = self.mod_id;
        let server = &mut world.server;
        server.outside_frame(|game, eng| game.call_for(eng, id, ops, name, args))
    }
}

impl Stage for Play<'_> {
    fn act(&self, asked: ModCallOutcome, name: &str, args: &[LiveValue]) -> Acted {
        let world = &mut *self.world.borrow_mut();
        let id = self.mod_id;
        let settle = |world: &mut World, outcome| {
            let server = &mut world.server;
            server.outside_frame(|game, eng| game.settle(eng, id, outcome))
        };
        settle(world, asked);
        let running = world.host().running(id);
        let mut answer = world.step(name, args);
        if let Some(why) = world.new_faults() {
            answer = Err(failed(why));
        }
        let over = world.over();
        if over {
            answer = Err(failed("stopped: the test runs for too long"));
        }
        let same = match (&running, &world.host().running(id)) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            _ => false,
        };
        if !same && answer.is_ok() {
            let why = format!("{id} was loaded anew or stopped during the test");
            answer = Err(failed(why));
        }
        let now = settle(world, ModCallOutcome::default());
        Acted {
            answer,
            now,
            storage: world.server.game().host.stored(id).unwrap_or_default(),
            over: over || !same,
        }
    }
}
