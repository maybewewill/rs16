//! The session layer between the window and `cs-clientcore`: no session, a local game (the
//! engine and the game in this process over loopback) or a connection to a server over UDP.
//! Both run the same [`Connection`]; only the transport differs. Nothing here touches a window
//! or a GPU, so the tests run headless.

use cs_clientcore::console_dumps;
use std::collections::{BTreeMap, BTreeSet};
use std::net::ToSocketAddrs;
use std::sync::Arc;

use cs_clientcore::cvars::sort_userinfo;
use cs_clientcore::events::FiredEvent;
use cs_clientcore::hud::{ClientEffects, HudClientData, HudState};
use cs_clientcore::tempents::{FxRandom, fresh_seed};
use cs_clientcore::{
    Asking, ConnState, Connection, ConnectionConfig, ConsoleCommand, CrosshairBody, DemoPlayer,
    MIRRORED_CVARS, SoundCommand, ViewAngleUpdate, VoiceEvent,
};
use cs_cvar::CVarRegistry;
use cs_local::{LocalGame, LocalOptions};
use cs_pm::collision::WorldCollision;
use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::info::InfoString;
use cs_transport::{PeerAddr, UdpTransport};
use cs_vfs::Vfs;
use glam::Vec3;

use cs_client::resource_files::VfsResourceFiles;
use cs_client::view::{FrameView, MapFxWorld, ViewBuilder, ViewInputs};

/// The port a server listens on when the address has none.
pub const DEFAULT_PORT: u16 = 27015;
/// The own player as the pitch drift sees it ([`Session::pitch_drift_body`]).
#[derive(Debug, Clone, Copy)]
pub struct DriftBody {
    pub onground: bool,
    pub idealpitch: f32,
}

/// Predicted local player kinematics sample used by client-side `cl_ljstats`.
#[derive(Debug, Clone, Copy)]
pub struct LocalLjSample {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub on_ground: bool,
    pub ducking: bool,
    pub waterlevel: i32,
    pub teleported: bool,
    pub maxspeed: f32,
    pub gravity: f32,
    pub airaccelerate: f32,
}

enum Kind {
    None,
    Local {
        game: Box<LocalGame>,
    },
    Remote {
        conn: Box<Connection<UdpTransport>>,
        now: f64,
    },
    Demo {
        player: Box<DemoPlayer>,
        fired: Vec<FiredEvent>,
    },
}

/// Runs `$body` with `$conn` bound to the session's connection, whichever transport it has.
macro_rules! with_conn {
    ($self:expr, $conn:ident => $body:expr, else $none:expr) => {
        match &$self.kind {
            Kind::None | Kind::Demo { .. } => $none,
            Kind::Local { game, .. } => {
                let $conn = game.connection();
                $body
            }
            Kind::Remote { conn, .. } => {
                let $conn = &**conn;
                $body
            }
        }
    };
}

macro_rules! with_conn_mut {
    ($self:expr, $conn:ident => $body:expr, else $none:expr) => {
        match &mut $self.kind {
            Kind::None | Kind::Demo { .. } => $none,
            Kind::Local { game, .. } => {
                let $conn = game.connection_mut();
                $body
            }
            Kind::Remote { conn, .. } => {
                let $conn = &mut **conn;
                $body
            }
        }
    };
}

/// Where the client sends from: the cvars `ip`, `ip_clientport` and `clientport` (hw.dll
/// `0x101df6d0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAddress {
    ip: String,
    port: u16,
}

impl LocalAddress {
    /// Any port of any network card.
    #[cfg(test)]
    pub fn any() -> Self {
        Self {
            ip: "localhost".into(),
            port: 0,
        }
    }

    pub fn from_cvars(cvars: &CVarRegistry) -> Self {
        let port = ["ip_clientport", "clientport"]
            .into_iter()
            .map(|name| cvars.get_f32(name) as u16)
            .find(|&port| port != 0);
        Self {
            ip: cvars.get_str("ip").to_owned(),
            port: port.unwrap_or(0),
        }
    }

    /// Opens the port, or any other one when it is taken.
    fn open(&self) -> Result<UdpTransport, String> {
        let ip = if self.ip.is_empty() || self.ip.eq_ignore_ascii_case("localhost") {
            "0.0.0.0"
        } else {
            &self.ip
        };
        UdpTransport::bind(&format!("{ip}:{}", self.port))
            .or_else(|_| UdpTransport::bind(&format!("{ip}:0")))
            .map_err(|e| format!("no port at {ip}: {e}"))
    }
}

/// A session and the things the shell keeps for it.
pub struct Session {
    kind: Kind,
    pub view: ViewBuilder,
    map_name: Option<String>,
    collision: Option<Arc<WorldCollision>>,
    vfs: Option<Vfs>,
    hud_client_data: HudClientData,
    /// When the last frame of the even clock ended, and how many there were since the last picture.
    even_frame_at: f64,
    even_frames: u32,
    /// The versions of the shell's and the session's cvars when their values last agreed.
    mirrored: Option<(u64, u64)>,
}

/// The console line that gives a cvar this value, in quotes so that all its words arrive.
pub fn cvar_line(name: &str, value: &str) -> String {
    format!("{name} \"{}\"", value.replace('"', ""))
}

impl Session {
    pub fn none() -> Self {
        let mut view = ViewBuilder::new();
        view.seed_effects(fresh_seed());
        Self {
            kind: Kind::None,
            view,
            map_name: None,
            collision: None,
            vfs: None,
            hud_client_data: HudClientData::default(),
            even_frame_at: f64::NEG_INFINITY,
            even_frames: 0,
            mirrored: None,
        }
    }

    /// Starts a local game on `map` and signs the client on.
    #[inline(never)]
    pub fn start_local(vfs: &Vfs, map: &str, opts: &LocalOptions) -> Result<Self, String> {
        let game = LocalGame::start_boxed(vfs, map, opts)?;
        let mut s = Self::none();
        s.kind = Kind::Local { game };
        s.vfs = Some(vfs.clone());
        s.map_name = Some(map.to_string());
        s.setup_connection(opts.player_name.as_str(), true);
        Ok(s)
    }

    #[inline(never)]
    fn build_remote_connection(
        transport: UdpTransport,
        peer: std::net::SocketAddr,
        cfg: ConnectionConfig,
        vfs: Option<&Vfs>,
        vgui_menus: bool,
    ) -> Box<Connection<UdpTransport>> {
        let mut conn = Box::new(Connection::new(transport, PeerAddr::Udp(peer), cfg));
        conn.set_http_fetcher(Box::new(cs_client::http_dl::NativeHttpFetcher::new()));
        if let Some(v) = vfs {
            conn.set_files(Box::new(VfsResourceFiles::new(v.clone())));
            if let Ok(wad) = v.read_bytes("tempdecal.wad")
                && cs_assets::hpak::validate_spray_wad(&wad, 65536).is_ok()
            {
                let _ = conn.set_custom_spray(wad);
            }
        }
        conn.set_userinfo("_vgui_menus", if vgui_menus { "1" } else { "0" });
        conn.set_userinfo(cs_mod_api::MOD_CAPABILITY_KEY, "1");
        conn.connect();
        conn
    }

    /// Connects to the server at `addr` (`host`, `host:port`); the answer comes in the frames.
    #[inline(never)]
    pub fn connect_remote(
        vfs: Option<&Vfs>,
        addr: &str,
        name: &str,
        vgui_menus: bool,
        local: &LocalAddress,
    ) -> Result<Self, String> {
        let target = if addr.contains(':') {
            addr.to_string()
        } else {
            format!("{addr}:{DEFAULT_PORT}")
        };
        let peer = target
            .to_socket_addrs()
            .map_err(|e| format!("cannot resolve {addr}: {e}"))?
            .find(std::net::SocketAddr::is_ipv4)
            .ok_or(format!("{addr} has no IPv4 address"))?;
        let transport = local.open()?;
        let steam_id = 76_561_197_960_265_728 + u64::from(std::process::id());
        let mut cfg = ConnectionConfig::new(name, steam_id, &md5_hex(b"cs16-rs client"));
        cfg.asking = Asking::FourTimes;
        let conn = Self::build_remote_connection(transport, peer, cfg, vfs, vgui_menus);
        let mut s = Self::none();
        s.kind = Kind::Remote { conn, now: 0.0 };
        s.vfs = vfs.cloned();
        s.setup_connection(name, false);
        Ok(s)
    }

    fn setup_connection(&mut self, _name: &str, local: bool) {
        let vfs = self.vfs.clone();
        let link = self.view.fx_link();
        let collision = self.collision.clone();
        with_conn_mut!(self, c => {
            c.frames_mut().set_remote_is_local(local);
            c.fx_mut().rng = FxRandom::new(fresh_seed());
            c.set_fx_world(Box::new(MapFxWorld::new(collision, vfs, link)));
        }, else ());
    }

    /// Starts offline `.dem` playback from parsed `HLDEMO` Protocol 5 bytes.
    pub fn start_demo(vfs: Option<&Vfs>, bytes: &[u8]) -> Result<Self, String> {
        let mut player = DemoPlayer::from_bytes(bytes).map_err(|e| format!("bad demo: {e}"))?;
        player.fx_mut().rng = FxRandom::new(fresh_seed());
        let mut s = Self::none();
        s.vfs = vfs.cloned();
        s.kind = Kind::Demo {
            player: Box::new(player),
            fired: Vec::new(),
        };
        Ok(s)
    }

    pub fn is_demo(&self) -> bool {
        matches!(self.kind, Kind::Demo { .. })
    }

    /// A demo that is played as one of HLTV: the user is a spectator in it (`IsSpectateOnly`).
    pub fn watches_hltv(&self) -> bool {
        self.demo_player().is_some_and(DemoPlayer::force_hltv)
    }

    pub fn demo_player(&self) -> Option<&DemoPlayer> {
        match &self.kind {
            Kind::Demo { player, .. } => Some(player),
            _ => None,
        }
    }

    pub fn demo_player_mut(&mut self) -> Option<&mut DemoPlayer> {
        match &mut self.kind {
            Kind::Demo { player, .. } => Some(player),
            _ => None,
        }
    }

    pub fn is_recording(&self) -> bool {
        with_conn!(self, c => c.is_recording(), else false)
    }

    /// `record <name> <cd>` (`cd_track` -1: no track).
    pub fn start_recording(&mut self, game_dir: &str, cd_track: i32) {
        with_conn_mut!(self, c => c.start_recording_with_track(game_dir, cd_track), else ());
    }

    /// The counts of `cl_messages`.
    pub fn message_load(&self) -> cs_proto48::messages::MessageLoad {
        with_conn!(self, c => c.parse_context().load.clone(), else Default::default())
    }

    /// Where the player's own entity is and how it is turned.
    pub fn own_entity(&self) -> Option<(Vec3, Vec3)> {
        with_conn!(self, c => c.own_entity(), else None)
    }

    /// A key of the userinfo the next `connect` sends, the engine's own (`*hltv`) included.
    pub fn set_userinfo(&mut self, key: &str, value: &str) {
        with_conn_mut!(self, c => c.set_userinfo(key, value), else ());
    }

    /// The commands of the client DLL that ran in the shell, for a running recording.
    pub fn note_client_commands(&mut self, names: Vec<String>) {
        with_conn_mut!(self, c => names.into_iter().for_each(|n| c.note_client_command(n)), else ());
    }

    /// The third-person camera of the picture just built, for a running recording.
    pub fn picture_from_behind(&mut self, eye: Vec3, angles: Vec3) {
        with_conn_mut!(self, c => c.picture_from_behind(eye, angles), else ());
    }

    pub fn stop_recording(&mut self) -> Result<Option<Vec<u8>>, String> {
        with_conn_mut!(
            self,
            c => c.stop_recording().map_err(|e| format!("demo encode error: {e}")),
            else Ok(None)
        )
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.kind, Kind::None)
    }

    pub fn is_local(&self) -> bool {
        matches!(self.kind, Kind::Local { .. })
    }

    /// The number of the map the player's own server runs (`spawncount`).
    pub fn own_server_map(&self) -> Option<u32> {
        match &self.kind {
            Kind::Local { game, .. } => game.connection().server_info().map(|i| i.spawn_count),
            _ => None,
        }
    }

    pub fn with_local_game_mut<R>(&mut self, f: impl FnOnce(&mut LocalGame) -> R) -> Option<R> {
        match &mut self.kind {
            Kind::Local { game, .. } => Some(f(game)),
            _ => None,
        }
    }

    pub fn state(&self) -> Option<ConnState> {
        match &self.kind {
            Kind::Demo { .. } => Some(ConnState::InGame),
            _ => with_conn!(self, c => Some(c.state().clone()), else None),
        }
    }

    pub fn in_game(&self) -> bool {
        self.state() == Some(ConnState::InGame)
    }

    /// How often the server was asked for the connection.
    pub fn connect_tries(&self) -> u8 {
        with_conn!(self, c => c.tries(), else 0)
    }

    pub fn download_progress(&self) -> Option<(usize, Option<String>)> {
        with_conn!(self, c => Some(c.download_progress()), else None)
    }

    pub fn remote_udp_addr(&self) -> Option<std::net::SocketAddr> {
        match &self.kind {
            Kind::Remote { conn, .. } => match conn.server_addr() {
                PeerAddr::Udp(sa) => Some(sa),
                _ => None,
            },
            _ => None,
        }
    }

    /// The session clock: what the connection is pumped with and the effects run on.
    pub fn now(&self) -> f64 {
        match &self.kind {
            Kind::None => 0.0,
            Kind::Local { game } => game.time(),
            Kind::Remote { now, .. } => *now,
            Kind::Demo { player, .. } => player.clock(),
        }
    }

    /// Steps the session by `dt` real seconds: a local game runs one frame of the
    /// server and the client, as long as the rendered one, a remote one pumps the socket.
    pub fn advance(&mut self, dt: f64) {
        self.note_hud_client_data();
        match &mut self.kind {
            Kind::None => {}
            Kind::Local { game } => game.frame(dt),
            Kind::Remote { conn, now } => {
                *now += dt;
                conn.pump(*now);
            }
            Kind::Demo { player, fired } => {
                fired.extend(player.advance(dt));
                self.hud_client_data = player.hud_client_data();
            }
        }
    }

    /// One frame of the even clock (`cl_cmd_100hz`), `step` seconds after the last one or the last
    /// picture: the frame of a client that runs at exactly 100 frames a second.
    pub fn advance_command(&mut self, step: f64) {
        self.note_hud_client_data();
        self.even_frames += 1;
        let at = self.now() + step;
        // The frames are exactly as far apart as their commands are long, whatever the pictures
        // between them add up to.
        let even = self.even_frame_at + cs_client::input::EVEN_CMD_SECS;
        let at = if (at - even).abs() < 1e-6 { even } else { at };
        self.even_frame_at = at;
        match &mut self.kind {
            Kind::Local { game } => game.frame_until(at),
            Kind::Remote { conn, now } => {
                *now = at;
                conn.pump_command(at);
            }
            Kind::None | Kind::Demo { .. } => {}
        }
    }

    /// The rest of a picture after the frames of the even clock it held.
    pub fn advance_picture(&mut self, rest: f64) {
        if std::mem::take(&mut self.even_frames) == 0 {
            self.note_hud_client_data();
        }
        match &mut self.kind {
            Kind::Local { game } => game.picture(rest),
            Kind::Remote { conn, now } => {
                *now += rest;
                conn.pump_picture(*now);
            }
            Kind::None | Kind::Demo { .. } => {}
        }
    }

    /// The view between two commands of the even clock: `cmd` is the next one as the input is now,
    /// `share` how much of its time has passed. After [`Self::advance_picture`].
    pub fn look_ahead(&mut self, cmd: &GoldSrcUserCmd, share: f32) {
        with_conn_mut!(self, c => c.look_ahead(cmd, share), else ());
    }

    fn note_hud_client_data(&mut self) {
        let told = with_conn!(self, c => c.client_data(), else None);
        self.hud_client_data = told.map_or(HudClientData::default(), |d| {
            HudClientData::new(d.weapons, d.iuser1)
        });
    }

    /// What the HUD knows of the client data in this frame.
    pub fn hud_client_data(&self) -> HudClientData {
        self.hud_client_data
    }

    /// The map the server runs, once the resource list named it and its files are here.
    pub fn server_map(&self) -> Option<String> {
        match &self.kind {
            Kind::Demo { player, .. } => {
                let m = player
                    .precache()
                    .world_model()
                    .unwrap_or_else(|| player.map_name());
                (!m.is_empty()).then(|| {
                    m.trim_start_matches("maps/")
                        .trim_end_matches(".bsp")
                        .to_string()
                })
            }
            _ => with_conn!(self, c => c
                .map_to_load()
                .map(|m| m.trim_start_matches("maps/").trim_end_matches(".bsp").to_string()),
                else None),
        }
    }

    pub fn loaded_map(&self) -> Option<&str> {
        self.map_name.as_deref()
    }

    pub fn map_bsp(&self) -> Option<&Arc<cs_assets::bsp::BspMap>> {
        self.view.map_bsp()
    }

    pub fn set_map_bsp(&mut self, bsp: Option<Arc<cs_assets::bsp::BspMap>>) {
        self.view.set_map_bsp(bsp);
    }

    pub fn collision(&self) -> Option<&Arc<WorldCollision>> {
        self.collision.as_ref()
    }

    /// Gives the prediction and the temp entities the map's collision (after each map change).
    pub fn set_map(&mut self, name: &str, collision: Option<Arc<WorldCollision>>) {
        self.map_name = Some(name.to_string());
        self.collision = collision.clone();
        self.view.reset_map();
        self.view.set_map_bounds(collision.as_deref());
        self.view
            .set_world_context(collision.clone(), self.vfs.clone());
        let vfs = self.vfs.clone();
        let link = self.view.fx_link();
        match &mut self.kind {
            Kind::Demo { player, .. } => {
                player.set_fx_world(Box::new(MapFxWorld::new(collision, vfs, link)));
            }
            _ => with_conn_mut!(self, c => {
                c.set_world_collision(collision.clone());
                c.set_fx_world(Box::new(MapFxWorld::new(collision, vfs, link)));
            }, else ()),
        }
    }

    pub fn send_stringcmd(&mut self, cmd: &str) {
        // No server is there in a demo; an HLTV-mode demo answers the spectator commands itself.
        if let Kind::Demo { player, .. } = &mut self.kind {
            player.hltv_command(cmd);
            return;
        }
        with_conn_mut!(self, c => c.send_stringcmd(cmd), else ());
    }

    /// A line of the connection's own console (`cmd`, `setinfo`).
    pub fn execute_local(&mut self, line: &str) {
        with_conn_mut!(self, c => c.execute_local(line), else ());
    }

    /// `ex_interp` after the bounds of `CL_ComputeClientInterpolationAmount`, in seconds.
    pub fn interp(&self) -> f32 {
        with_conn!(self, c => c.frames().settings.interp, else 0.1)
    }

    pub fn queue_cmd(&mut self, cmd: GoldSrcUserCmd) {
        // An HLTV-mode demo has no server to send commands to: its free camera flies on them.
        if let Kind::Demo { player, .. } = &mut self.kind {
            player.hltv_fly(&cmd);
            return;
        }
        with_conn_mut!(self, c => c.queue_cmd(cmd), else ());
    }

    /// The yaw of the view, where the last command does not tell it.
    pub fn set_look_yaw(&mut self, yaw: f32) {
        with_conn_mut!(self, c => c.predictor_mut().set_look_yaw(yaw), else ());
    }

    /// Mirrors the user's `alias` table into the connection's command buffer (stuffed text may
    /// call an alias; retail resolves aliases before commands).
    pub fn set_aliases<'a>(&mut self, aliases: impl IntoIterator<Item = (&'a str, &'a str)>) {
        with_conn_mut!(self, c => c.set_aliases(aliases), else ());
    }

    pub fn take_shell_commands(&mut self) -> Vec<ConsoleCommand> {
        with_conn_mut!(self, c => c.take_shell_commands(), else Vec::new())
    }

    /// See `Connection::run_server_command`.
    pub fn run_server_command(&mut self) {
        with_conn_mut!(self, c => c.run_server_command(), else ());
    }

    /// Drains allowed `(cvar, value)` assignments originating from `svc_stufftext`.
    pub fn take_stuffed_cvars(&mut self) -> Vec<(String, String)> {
        with_conn_mut!(self, c => c.take_stuffed_cvars(), else Vec::new())
    }

    /// The server console of a local game; `None` when the server is somewhere else.
    pub fn server_console(&mut self, line: &str) -> Option<String> {
        match &mut self.kind {
            Kind::Local { game, .. } => Some(game.console(line)),
            _ => None,
        }
    }

    /// Ends the session: a local server is shut down, a remote one is told `dropclient` before
    /// this returns.
    pub fn close(&mut self) {
        match &mut self.kind {
            Kind::Local { game, .. } => game.shutdown(),
            Kind::Remote { conn, .. } => conn.execute_local("disconnect"),
            Kind::None | Kind::Demo { .. } => {}
        }
        *self = Self::none();
    }

    /// The sound commands since the last call.
    pub fn take_sounds(&mut self) -> Vec<SoundCommand> {
        match &mut self.kind {
            Kind::Demo { player, .. } => player.take_sounds(),
            _ => with_conn_mut!(self, c => c.fx_mut().sounds.drain(), else Vec::new()),
        }
    }

    /// Incoming `svc_voiceinit` and `svc_voicedata` events since the last call.
    pub fn take_voice_events(&mut self) -> Vec<VoiceEvent> {
        with_conn_mut!(self, c => c.fx_mut().voice.drain(), else Vec::new())
    }

    /// Queues an encoded outgoing `clc_voicedata` packet for the server.
    pub fn send_voice_data(&mut self, data: &[u8]) {
        with_conn_mut!(self, c => c.send_voice_data(data), else ());
    }

    /// Recorded voice still waits for a packet.
    pub fn voice_queued(&self) -> bool {
        with_conn!(self, c => c.voice_queued(), else false)
    }

    /// The players the user muted; `now` when the user has just changed it.
    pub fn set_voice_bans(&mut self, mask: u32, now: bool) {
        with_conn_mut!(self, c => if now {
            c.voice_bans_changed(mask);
        } else {
            c.set_voice_bans(mask);
        }, else ());
    }

    pub fn with_hud<R>(&self, f: impl FnOnce(&HudState) -> R) -> Option<R> {
        match &self.kind {
            Kind::Demo { player, .. } => Some(f(player.hud())),
            _ => with_conn!(self, c => Some(f(&c.fx().hud)), else None),
        }
    }

    /// Whether the server the session is on is paused (`cl.paused`; `svc_setpause`).
    pub fn server_paused(&self) -> bool {
        match &self.kind {
            Kind::Demo { .. } => false,
            _ => with_conn!(self, c => c.server_paused(), else false),
        }
    }

    /// The `sv_cheats` of the server or of the demo's server, once it said.
    pub fn server_cheats(&self) -> Option<bool> {
        match &self.kind {
            Kind::Demo { player, .. } => player.server_cheats(),
            _ => with_conn!(self, c => c.server_cheats(), else None),
        }
    }

    pub fn with_hud_mut<R>(&mut self, f: impl FnOnce(&mut HudState) -> R) -> Option<R> {
        match &mut self.kind {
            Kind::Demo { player, .. } => Some(f(player.hud_mut())),
            _ => with_conn_mut!(self, c => Some(f(&mut c.fx_mut().hud)), else None),
        }
    }

    /// Player names by slot, from the userinfo strings.
    pub fn player_names(&self) -> BTreeMap<u8, String> {
        let map = match &self.kind {
            Kind::Demo { player, .. } => player.userinfos(),
            _ => {
                return with_conn!(self, c => c
                    .userinfos()
                    .iter()
                    .filter_map(|(slot, raw)| {
                        InfoString::value_in(raw, "name")
                            .map(|n| (*slot, n.to_string()))
                    })
                    .collect(),
                    else BTreeMap::new());
            }
        };
        map.iter()
            .filter_map(|(slot, raw)| {
                InfoString::value_in(raw, "name").map(|n| (*slot, n.to_string()))
            })
            .collect()
    }

    /// Stable per-slot identity (`*sid` userinfo) used for the voice ban list.
    pub fn player_identities(&self) -> BTreeMap<u8, String> {
        let pick = |map: &BTreeMap<u8, String>| -> BTreeMap<u8, String> {
            map.iter()
                .filter_map(|(slot, raw)| {
                    InfoString::value_in(raw, "*sid")
                        .filter(|s| !s.is_empty())
                        .map(|s| (*slot, s.to_string()))
                })
                .collect()
        };
        match &self.kind {
            Kind::Demo { player, .. } => pick(player.userinfos()),
            _ => with_conn!(self, c => pick(c.userinfos()), else BTreeMap::new()),
        }
    }

    /// Slots whose userinfo carries `*bot` > 0 (the scoreboard shows `BOT` instead of a ping).
    pub fn bot_slots(&self) -> BTreeSet<u8> {
        let is_bot = |raw: &str| {
            InfoString::parse(raw)
                .get("*bot")
                .and_then(|v| v.trim().parse::<i32>().ok())
                .is_some_and(|v| v > 0)
        };
        match &self.kind {
            Kind::Demo { player, .. } => player
                .userinfos()
                .iter()
                .filter(|(_, raw)| is_bot(raw))
                .map(|(slot, _)| *slot)
                .collect(),
            _ => with_conn!(self, c => c
                .userinfos()
                .iter()
                .filter(|(_, raw)| is_bot(raw))
                .map(|(slot, _)| *slot)
                .collect(),
                else BTreeSet::new()),
        }
    }

    pub fn local_slot(&self) -> Option<u8> {
        match &self.kind {
            // An HLTV demo has no local player.
            Kind::Demo { player, .. } if player.force_hltv() => None,
            Kind::Demo { player, .. } => player.server_info().map(|i| i.player_slot),
            _ => with_conn!(self, c => c.player_slot(), else None),
        }
    }

    /// The weapons the player carries, as `weapon_id` bits of the client data.
    pub fn owned_weapons(&self) -> u32 {
        match &self.kind {
            Kind::Demo { player, .. } => player.client_data().map_or(0, |d| d.weapons),
            _ => with_conn!(self, c => c.client_data().map_or(0, |d| d.weapons), else 0),
        }
    }

    /// Whether the local player has a tactical shield.
    pub fn holds_shield(&self) -> bool {
        let shield = |d: &cs_proto48::delta::GoldSrcClientData| {
            d.iuser3 & cs_clientcore::weapons_predict::PLAYER_HOLDING_SHIELD != 0
        };
        match &self.kind {
            Kind::Demo { player, .. } => player.client_data().is_some_and(shield),
            _ => with_conn!(self, c => c.client_data().is_some_and(shield), else false),
        }
    }

    /// See [`LocalGame::buy_time_left`]; a server elsewhere does not tell it.
    pub fn buy_time_left(&self) -> Option<f32> {
        match &self.kind {
            Kind::Local { game, .. } => game.buy_time_left(),
            _ => None,
        }
    }

    /// The footsteps and other sounds the prediction made.
    pub fn take_predicted_sounds(&mut self) -> Vec<cs_clientcore::predict::PredictedSound> {
        with_conn_mut!(self, c => c.predictor_mut().take_sounds(), else Vec::new())
    }

    /// `sound/materials.txt`, for the texture sounds of the prediction.
    pub fn connection_predictor_materials(&mut self, txt: &[u8]) {
        with_conn_mut!(self, c => c.predictor_mut().set_materials(txt), else ());
    }

    /// The horizontal speed of the local player, from the prediction.
    pub fn local_speed(&self) -> f32 {
        with_conn!(self, c => {
            let v = c.predictor().prediction().simvel;
            Vec3::new(v.x, v.y, 0.0).length()
        }, else 0.0)
    }

    /// What the crosshair is drawn from: the weapon the server named last (`CurWeapon`), how
    /// often the own guns fired, and the body, `None` when nothing was predicted.
    pub fn local_crosshair_state(&self) -> (u8, u32, Option<CrosshairBody>) {
        let state = |fx: &ClientEffects| {
            let weapon = fx.hud.current_weapon.map_or(0, |w| w.weapon_id);
            (weapon, fx.local_shots)
        };
        if let Kind::Demo { player, .. } = &self.kind {
            let (weapon, shots) = state(player.fx());
            return (weapon, shots, None);
        }
        with_conn!(self, c => {
            let (weapon, shots) = state(c.fx());
            (weapon, shots, c.predictor().crosshair_body())
        }, else (0, 0, None))
    }

    /// `GetClientMaxspeed` (hw.dll `0x10196430`): what the last client data of the server says; 0
    /// before the first.
    pub fn client_maxspeed(&self) -> f32 {
        with_conn!(self, c => {
            c.client_data().map_or(0.0, |cd| cd.maxspeed)
        }, else 0.0)
    }

    /// What [`crate::pitch_drift`] needs of the own player; `None` in a demo, before the first
    /// frame, while paused, and in the cameras that do not go through the normal view.
    pub fn pitch_drift_body(&self) -> Option<DriftBody> {
        if self.server_paused() {
            return None;
        }
        with_conn!(self, c => {
            let cd = c.client_data()?;
            if !matches!(cd.iuser1, 0 | 4) {
                return None;
            }
            let p = c.predictor().prediction();
            let onground = if p.predicted {
                p.onground >= 0
            } else {
                (cd.flags & 0x200) != 0
            };
            Some(DriftBody {
                onground,
                idealpitch: p.idealpitch,
            })
        }, else None)
    }

    /// Snapshot of predicted local player kinematics for client-side `cl_ljstats`.
    pub fn local_lj_sample(&self) -> Option<LocalLjSample> {
        with_conn!(self, c => {
            let p = c.predictor().prediction();
            if !p.predicted {
                return None;
            }
            let cd = c.client_data();
            let (gravity, airaccelerate) = c
                .movevars()
                .map_or((800.0, 10.0), |m| (m.gravity, m.airaccelerate));
            let on_ground = p.onground >= 0 || cd.is_some_and(|d| (d.flags & 0x200) != 0);
            let ducking = (p.flags & 0x4000) != 0 || cd.is_some_and(|d| (d.flags & 0x4000) != 0);
            let maxspeed = cd.map_or(250.0, |d| d.maxspeed);
            Some(LocalLjSample {
                origin: p.simorg,
                velocity: p.simvel,
                on_ground,
                ducking,
                waterlevel: p.waterlevel,
                teleported: p.teleported,
                maxspeed,
                gravity,
                airaccelerate,
            })
        }, else None)
    }

    /// Drains new console lines (`Con_Printf`) since the last call.
    pub fn take_console_lines(&mut self) -> Vec<String> {
        match &mut self.kind {
            Kind::Demo { player, .. } => player.take_console_lines(),
            _ => with_conn_mut!(self, c => c.take_console_lines(), else Vec::new()),
        }
    }

    /// Drains server-forced view angle updates (`svc_setangle`, `svc_addangle`) since the last call.
    pub fn take_view_angle_updates(&mut self) -> Vec<ViewAngleUpdate> {
        match &mut self.kind {
            Kind::Demo { player, .. } => player.take_view_angle_updates(),
            _ => with_conn_mut!(self, c => c.take_view_angle_updates(), else Vec::new()),
        }
    }

    /// The resets of the spectator HUD since the last call. A demo has no server to tell.
    pub fn take_spectator_resets(&mut self) -> Vec<i32> {
        with_conn_mut!(self, c => c.take_spectator_resets(), else Vec::new())
    }

    /// The view angles the demo recorded; `None` when the view is not the recorded one.
    pub fn demo_view_angles(&self) -> Option<Vec3> {
        self.demo_player()
            .filter(|p| !p.force_hltv())
            .and_then(DemoPlayer::view_angles)
    }

    /// The console commands the demo recorded, reached since the last call.
    pub fn next_demo_command(&mut self) -> Option<String> {
        self.demo_player_mut().and_then(DemoPlayer::next_command)
    }

    /// See [`DemoPlayer::take_client_data_read`]; `false` without a demo.
    pub fn take_demo_client_data_read(&mut self) -> bool {
        self.demo_player_mut()
            .is_some_and(DemoPlayer::take_client_data_read)
    }

    /// The demo is over (`End of demo.`).
    pub fn demo_finished(&self) -> bool {
        self.demo_player().is_some_and(DemoPlayer::is_finished)
    }

    /// Drains raw custom `UserMsg` packets not handled by built-in GoldSrc HUD reducers.
    pub fn drain_unknown_usermsgs(&mut self) -> Vec<cs_clientcore::hud::UnknownUserMsg> {
        match &mut self.kind {
            Kind::Demo { player, .. } => player.hud_mut().unknown_messages.drain(..).collect(),
            _ => {
                with_conn_mut!(self, c => c.fx_mut().hud.unknown_messages.drain(..).collect(), else Vec::new())
            }
        }
    }

    pub fn has_client_cvar(&self, name: &str) -> bool {
        with_conn!(self, c => c.cvars().find(name).is_some(), else false)
    }

    pub fn client_cvar(&self, name: &str) -> Option<String> {
        with_conn!(self, c => c.cvars().find(name).map(|v| v.value.clone()), else None)
    }

    pub fn set_client_cvar(&mut self, name: &str, value: &str) {
        with_conn_mut!(self, c => {
            if c.cvars().find(name).is_some() {
                c.set_cvar(name, value);
            } else {
                c.set_userinfo_live(name, value);
            }
        }, else ());
    }

    /// Brings the connection's cvars and userinfo in line with the shell's `cvars`: everything
    /// when `full` (a session was just started), otherwise what changed.
    pub fn sync_cvars(&mut self, cvars: &mut CVarRegistry, full: bool) {
        if let Kind::Demo { player, .. } = &mut self.kind
            && self.mirrored != Some((cvars.version(), player.cvars().version()))
        {
            for name in MIRRORED_CVARS {
                let desired = cvars.get_str(name);
                if player
                    .cvars()
                    .find(name)
                    .is_some_and(|v| v.value != desired)
                {
                    player.set_cvar(name, desired);
                }
            }
            self.mirrored = Some((cvars.version(), player.cvars().version()));
        }
        if !self.is_active() {
            return;
        }
        // What the connection corrected (hw.dll `Cvar_DirectSet`) is the shell's value now.
        let resets = with_conn_mut!(self, c => c.take_cvar_resets(), else Vec::new());
        for (name, value) in resets {
            cvars.set(name, &value);
        }
        if full {
            let mut vars: Vec<(String, String)> = cvars
                .userinfo_vars()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            sort_userinfo(&mut vars, |k| cvars.setinfo().contains_key(k));
            for (k, v) in vars {
                self.set_client_cvar(&k, &v);
            }
            let _ = cvars.take_dirty_userinfo();
        } else {
            for (k, v) in cvars.take_dirty_userinfo() {
                self.set_client_cvar(&k, &v);
            }
        }
        let dirty_server = cvars.take_dirty_server();
        if self.is_local() {
            for (k, v) in dirty_server {
                let _ = self.server_console(&cvar_line(&k, &v));
            }
        }
        let theirs = with_conn!(self, c => Some(c.cvars().version()), else None);
        let agreed = theirs.is_none_or(|v| self.mirrored == Some((cvars.version(), v)));
        if agreed && !full {
            return;
        }
        for name in MIRRORED_CVARS {
            let desired = cvars.get_str(name);
            // Not `set_client_cvar`: a name the connection lacks must not become a userinfo key.
            with_conn_mut!(self, c => {
                if full || c.cvars().find(name).is_some_and(|v| v.value != desired) {
                    c.set_cvar(name, desired);
                }
            }, else ());
        }
        if let Some(v) = with_conn!(self, c => Some(c.cvars().version()), else None) {
            self.mirrored = Some((cvars.version(), v));
        }
    }

    pub fn request_full_update(&mut self) {
        with_conn_mut!(self, c => c.request_full_update(), else ());
    }

    pub fn delta_clear(&mut self) {
        with_conn_mut!(self, c => c.delta_clear(), else ());
    }

    pub fn delta_stats_summary(&self) -> String {
        with_conn!(self, c => c.delta_stats_summary(), else console_dumps::delta_stats(None))
    }

    pub fn with_net_graph<R>(
        &self,
        f: impl FnOnce(&cs_clientcore::NetGraphTelemetry) -> R,
    ) -> Option<R> {
        with_conn!(self, c => Some(f(c.net_graph())), else None)
    }

    /// Runs `f` on the lines of `Con_NPrintf` now on the screen (empty without a connection).
    pub fn with_notify_lines<R>(
        &self,
        f: impl FnOnce(&mut dyn Iterator<Item = (usize, &cs_clientcore::NotifyLine)>) -> R,
    ) -> Option<R> {
        with_conn!(self, c => Some(f(&mut c.notify_lines())), else None)
    }

    /// Active `svc_setview` camera entity (`None` or local player entity uses 1st-person eye).
    pub fn view_entity(&self) -> Option<u16> {
        match &self.kind {
            Kind::Demo { player, .. } => player.view_entity(),
            _ => with_conn!(self, c => c.view_entity(), else None),
        }
    }

    /// Drains predicted `EV_WeaponAnimation(seq, body)` events emitted on first-time client
    /// weapon prediction (`cl_lw 1`).
    pub fn drain_view_anims(&mut self) -> Vec<(i32, i32)> {
        with_conn_mut!(
            self,
            c => c
                .drain_view_anims()
                .into_iter()
                .map(|a| (a.seq, a.body))
                .collect(),
            else Vec::new()
        )
    }

    /// Updates `cl_corpsestay` corpse retention duration on the session's `ClientEffects`.
    pub fn set_corpse_stay(&mut self, secs: f64) {
        match &mut self.kind {
            Kind::Demo { player, .. } => player.fx_mut().set_corpse_stay(secs),
            _ => with_conn_mut!(self, c => c.fx_mut().set_corpse_stay(secs), else ()),
        }
    }

    /// Whether the gun on the screen smokes (`gunsmoke`).
    pub fn set_gun_smoke(&mut self, on: bool) {
        match &mut self.kind {
            Kind::Demo { player, .. } => player.fx_mut().gun_smoke = on,
            _ => with_conn_mut!(self, c => c.fx_mut().gun_smoke = on, else ()),
        }
    }

    /// `httpstop`: abandons running HTTP FastDL transfers of the active connection.
    pub fn http_stop(&mut self) {
        with_conn_mut!(self, c => c.http_stop(), else ());
    }

    /// Returns `(movevars.zmax, movevars.wave_height)` once `svc_newmovevars` arrived.
    pub fn movevars_world_range(&self) -> Option<(f32, f32)> {
        match &self.kind {
            Kind::Demo { player, .. } => player.movevars().map(|m| (m.zmax, m.wave_height)),
            _ => with_conn!(self, c => c.movevars().map(|m| (m.zmax, m.wave_height)), else None),
        }
    }

    /// Returns server sun lighting `(sky_vec, sky_color)` from `svc_newmovevars` when populated.
    pub fn movevars_sky_lighting(&self) -> Option<(Vec3, Option<[f32; 3]>)> {
        match &self.kind {
            Kind::Demo { player, .. } => player.movevars().and_then(|m| m.sky_light()),
            _ => with_conn!(self, c => c.movevars().and_then(|m| m.sky_light()), else None),
        }
    }

    /// The server gets this spray the next time it asks: at its next map.
    pub fn set_own_spray(&mut self, wad: &[u8]) {
        with_conn_mut!(self, c => { let _ = c.set_custom_spray(wad.to_vec()); }, else {});
    }

    /// Inspects in-memory `!MD5` custom spray WADs received via `svc_customization`.
    pub fn with_custom_sprays<R>(
        &self,
        f: impl FnOnce(&BTreeMap<[u8; 16], Vec<u8>>) -> R,
    ) -> Option<R> {
        match &self.kind {
            Kind::Demo { player, .. } => Some(f(&player.hud().custom_sprays)),
            _ => with_conn!(self, c => Some(f(&c.fx().hud.custom_sprays)), else None),
        }
    }

    pub fn with_precache<R>(
        &self,
        f: impl FnOnce(&cs_clientcore::PrecacheTables) -> R,
    ) -> Option<R> {
        match &self.kind {
            Kind::Demo { player, .. } => Some(f(player.precache())),
            _ => with_conn!(self, c => Some(f(c.precache())), else None),
        }
    }

    /// `mcache`.
    pub fn model_list(&self) -> String {
        self.with_precache(console_dumps::model_list)
            .unwrap_or_else(|| console_dumps::model_list(&Default::default()))
    }

    /// `entities`: empty without a game.
    pub fn entity_list(&self) -> String {
        match &self.kind {
            Kind::Demo { player, .. } => {
                console_dumps::entity_list(&player.frames().entities, player.precache())
            }
            _ => with_conn!(
                self,
                c => console_dumps::entity_list(&c.frames().entities, c.precache()),
                else String::new()
            ),
        }
    }

    /// The `fullserverinfo` typed at the console.
    pub fn set_full_server_info(&mut self, info: &str) {
        with_conn_mut!(self, c => c.set_full_server_info(info), else ());
    }

    /// `upload` typed at the console.
    pub fn upload_custom_decal(&mut self) {
        with_conn_mut!(self, c => c.upload_custom_decal(), else ());
    }

    #[cfg(test)]
    fn precache_model_names(&self) -> Vec<String> {
        match &self.kind {
            Kind::Demo { player, .. } => player
                .precache()
                .models
                .values()
                .map(|e| e.name.clone())
                .collect(),
            _ => {
                with_conn!(self, c => c.precache().models.values().map(|e| e.name.clone()).collect(), else Vec::new())
            }
        }
    }

    pub fn max_clients(&self) -> u8 {
        match &self.kind {
            Kind::Demo { player, .. } => player.server_info().map_or(0, |i| i.max_clients),
            _ => with_conn!(self, c => c.server_info().map_or(0, |i| i.max_clients), else 0),
        }
    }

    /// Builds the frame: advances the client clock, runs the effects, interpolates. `None`
    /// without a session or before the client is in the game.
    #[allow(dead_code)]
    pub fn build_view(
        &mut self,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> Option<(FrameView, Option<cs_client::render::scene::ModelRegistry>)> {
        let mut out = FrameView::default();
        let reg = self.build_view_into(&mut out, view_angles, inputs)?;
        Some((out, reg))
    }

    /// Zero-alloc variant of [`Self::build_view`] that reuses `out`'s internal `Vec` buffers
    /// across frames. Returns `None` without an active session; otherwise returns
    /// `Some(updated_registry)`.
    pub fn build_view_into(
        &mut self,
        out: &mut FrameView,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> Option<Option<cs_client::render::scene::ModelRegistry>> {
        let Session { kind, view, .. } = self;
        match kind {
            Kind::None => None,
            Kind::Local { game, .. } => {
                Some(view.build_into(out, game.connection_mut(), view_angles, inputs))
            }
            Kind::Remote { conn, .. } => {
                Some(view.build_into(out, &mut **conn, view_angles, inputs))
            }
            Kind::Demo { player, fired } => {
                let events = std::mem::take(fired);
                Some(view.build_demo_into(out, player, events, view_angles, inputs))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_assets::bsp::BspMap;
    use cs_client::input::{CmdParams, Held, MoveSpeeds, build_usercmd};
    use cs_client::view::ViewInputs;
    use cs_local::FRAME_SECS;
    use cs_vfs::VfsConfig;
    use std::collections::HashSet;

    /// The `connect` userinfo a server gets after the app started a session to it with the cvars
    /// an installed `cstrike/config.cfg` sets, then those of `changed`.
    #[test]
    fn the_client_sends_from_the_port_of_its_cvars_or_from_another_one() {
        let mut cvars = CVarRegistry::new_with_defaults();
        assert_eq!(
            LocalAddress::from_cvars(&cvars),
            LocalAddress {
                ip: "localhost".into(),
                port: 27005
            }
        );
        let taken = std::net::UdpSocket::bind("127.0.0.1:0").expect("socket");
        let port = taken.local_addr().expect("address").port();
        cvars.set("ip", "127.0.0.1");
        cvars.set("clientport", port.to_string());
        let other = LocalAddress::from_cvars(&cvars)
            .open()
            .expect("another port");
        assert_ne!(other.local_addr().port(), port);
        assert!(other.local_addr().ip().is_loopback());
        drop(taken);
        cvars.set("clientport", "1");
        cvars.set("ip_clientport", port.to_string());
        let own = LocalAddress::from_cvars(&cvars).open().expect("the port");
        assert_eq!(own.local_addr().port(), port);
        drop(own);
        cvars.set("ip", "no such address");
        assert!(LocalAddress::from_cvars(&cvars).open().is_err());
    }

    fn connect_userinfo_sent(name: &str, changed: &[(&str, &str)]) -> String {
        use cs_proto48::handshake::{OobPacket, encode_s2c_challenge, parse_oob_packet};
        let server = std::net::UdpSocket::bind("127.0.0.1:0").expect("socket");
        server
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .expect("timeout");
        let addr = server.local_addr().expect("address").to_string();
        let mut cvars = CVarRegistry::new_with_defaults();
        for (k, v) in [
            ("name", name),
            ("rate", "30000"),
            ("cl_updaterate", "60"),
            ("model", "gordon"),
            ("topcolor", "30"),
            ("bottomcolor", "6"),
            ("mp_decals", "300.000000"),
            ("cl_corpsestay", "600.000000"),
        ] {
            cvars.set(k, v);
        }
        for (k, v) in changed {
            cvars.set(k, *v);
        }
        let mut s = Session::connect_remote(None, &addr, name, true, &LocalAddress::any())
            .expect("session");
        s.sync_cvars(&mut cvars, true);
        let mut buf = [0u8; 2048];
        loop {
            s.advance(0.01);
            let (n, from) = server.recv_from(&mut buf).expect("a handshake packet");
            match parse_oob_packet(&buf[..n]) {
                Ok(OobPacket::Connect { userinfo_raw, .. }) => return userinfo_raw,
                _ => {
                    server
                        .send_to(&encode_s2c_challenge(7, 1, false), from)
                        .expect("send");
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        }
    }

    #[test]
    fn a_mirrored_cvar_follows_the_shell_whoever_changed_it() {
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut s = Session::connect_remote(None, "127.0.0.1:9", "a", true, &LocalAddress::any())
            .expect("session");
        s.sync_cvars(&mut cvars, true);
        let theirs = |s: &Session| with_conn!(s, c => c.cvars().string("ex_interp").to_string(), else String::new());
        assert_eq!(theirs(&s), cvars.get_str("ex_interp"));
        s.sync_cvars(&mut cvars, false);
        cvars.set("ex_interp", "0.05");
        s.sync_cvars(&mut cvars, false);
        assert_eq!(theirs(&s), "0.05");
        with_conn_mut!(s, c => { c.set_cvar("ex_interp", "0.07"); }, else ());
        assert_eq!(theirs(&s), "0.07");
        s.sync_cvars(&mut cvars, false);
        assert_eq!(theirs(&s), "0.05", "the shell's value holds");
    }

    /// The order of the userinfo in `connect` packets captured from hl.exe 10210, with the
    /// installed config and with one that sets three keys to values that are not the defaults
    /// (there with our `rate`, see [`Session::sync_cvars`]). HLDS refuses more than 256 bytes.
    #[test]
    fn the_connect_userinfo_is_the_one_retail_sends() {
        for len in [15, 16, 31] {
            let name = &"Abcdefghij Klmnopqrst Uvwxyz123"[..len];
            let expected = |lc: &str, updaterate: &str, rate: &str| {
                format!(
                    "\\_cl_autowepswitch\\1\\bottomcolor\\6\\cl_dlmax\\512\\cl_lc\\{lc}\\cl_lw\\1\
                     \\cl_updaterate\\{updaterate}\\model\\gordon\\name\\{name}\\topcolor\\30\
                     \\_vgui_menus\\1\\_ah\\1\\rate\\{rate}"
                )
            };
            let sent = connect_userinfo_sent(name, &[]);
            assert_eq!(sent, expected("1", "60", "30000"), "{} bytes", sent.len());
            assert!(sent.len() <= 256);

            let changed = [("rate", "25000"), ("cl_lc", "0"), ("cl_updaterate", "80")];
            let sent = connect_userinfo_sent(name, &changed);
            assert_eq!(sent, expected("0", "80", "25000"));
        }
    }

    /// The app's way onto a real server with the installed `cstrike/config.cfg`, except for its
    /// name: HLDS takes names of 15, 16 and 31 characters.
    #[test]
    #[ignore = "needs a running HLDS (CS16_HLDS_ADDR) and the game files"]
    fn live_hlds_takes_the_installed_config_with_long_names() {
        let addr = std::env::var("CS16_HLDS_ADDR").expect("CS16_HLDS_ADDR");
        let vfs = Vfs::discover(None, VfsConfig::default()).expect("game files installed");
        let config = vfs.read_bytes("config.cfg").expect("config.cfg");
        for len in [15, 16, 31] {
            let name = &"Abcdefghij Klmnopqrst Uvwxyz123"[..len];
            let mut cvars = CVarRegistry::new_with_defaults();
            let _ = cvars.execute_script(&String::from_utf8_lossy(&config));
            cvars.set("name", name);
            let vgui = cvars.get_bool("_vgui_menus");
            let mut s =
                Session::connect_remote(Some(&vfs), &addr, name, vgui, &LocalAddress::any())
                    .expect("session");
            s.sync_cvars(&mut cvars, true);
            let bytes = with_conn!(&s, c => c.userinfo().to_wire_string().len(), else 0);
            let started = std::time::Instant::now();
            while !s.in_game() {
                assert!(started.elapsed().as_secs() < 20, "{len}: not in the game");
                let state = with_conn!(&s, c => c.state().clone(), else ConnState::Idle);
                assert!(!state.is_terminal(), "{len}: {state:?}");
                s.sync_cvars(&mut cvars, false);
                s.advance(0.01);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            println!("{len} characters: in the game, {bytes} bytes with the mod key");
            s.close();
        }
    }

    /// The engine writes a refused value over in the cvar itself, so the console shows it.
    #[test]
    fn a_cvar_the_connection_corrects_is_corrected_in_the_shell() {
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        let map = cs_assets::demo_pack::DEMO_MAP_NAME;
        let mut s = Session::start_local(&vfs, map, &LocalOptions::repeatable()).expect("local");
        let mut cvars = CVarRegistry::new_with_defaults();
        s.sync_cvars(&mut cvars, true);
        for (name, value) in [
            ("cl_updaterate", "5"),
            ("cl_cmdrate", "3"),
            ("ex_interp", "1"),
        ] {
            cvars.set(name, value);
        }
        for _ in 0..200 {
            s.sync_cvars(&mut cvars, false);
            s.advance(0.01);
        }
        assert_eq!(cvars.get_str("cl_updaterate"), "20");
        assert_eq!(cvars.get_str("cl_cmdrate"), "10");
        assert_eq!(cvars.get_f32("ex_interp"), 0.1);
    }

    #[test]
    fn a_demo_takes_the_settings_of_the_viewer() {
        let mut rec = cs_clientcore::DemoRecorder::new("de_dust2", "cstrike", 1, 48);
        let mut print = cs_proto48::bitbuf::MsgWriter::new();
        cs_proto48::messages::write_svc_print(&mut print, "x\n");
        let info = cs_proto48::demo::DemoNetMsgInfo::default();
        rec.record_svc_packet(1.0, false, print.as_slice(), info, [1; 7]);
        let mut s = Session::start_demo(None, &rec.finish().unwrap()).expect("start demo");
        let mut cvars = CVarRegistry::new_with_defaults();
        let set = [("max_shells", "3"), ("spec_autodirector_internal", "0")];
        for (name, value) in set {
            cvars.set(name, value);
        }
        s.sync_cvars(&mut cvars, true);
        cvars.set("cl_chasedist", "64");
        s.sync_cvars(&mut cvars, false);
        let demo = s.demo_player().expect("a demo").cvars();
        for (name, value) in set.into_iter().chain([("cl_chasedist", "64")]) {
            assert_eq!(demo.find(name).expect(name).value, value, "{name}");
        }
    }

    /// Every mirrored cvar exists on the connection, and the mod key and message are the ones
    /// `cs-mod-api` defines (`cs-clientcore` does not depend on it).
    #[test]
    fn the_connection_knows_the_mirrored_cvars_and_the_mod_names() {
        let known = cs_clientcore::ClientCvars::new();
        for name in MIRRORED_CVARS {
            assert!(known.find(name).is_some(), "{name}");
        }
        use cs_clientcore::connection::{MOD_CAPABILITY_KEY, MOD_MANIFEST_USERMSG};
        assert_eq!(MOD_CAPABILITY_KEY, cs_mod_api::MOD_CAPABILITY_KEY);
        assert_eq!(MOD_MANIFEST_USERMSG, cs_mod_api::USERMSG_MOD_MANIFEST);
    }

    /// The app's session layer plays a local game headless: sign-on, map, usercmds, frames,
    /// the scene with the bots, the HUD and the camera that follows the predicted player.
    #[test]
    fn a_local_game_plays_through_the_session_layer() {
        let Ok(vfs) = Vfs::discover(None, VfsConfig::default()) else {
            eprintln!("SKIPPED: no game directory (set CS16_GAMEDIR)");
            return;
        };
        let opts = LocalOptions {
            bots: 3,
            max_clients: 8,
            text_menus: true,
            ..LocalOptions::repeatable()
        };
        let mut s = Session::start_local(&vfs, "de_dust2", &opts).expect("local game");
        assert!(s.in_game());
        let map = BspMap::load(&vfs, "de_dust2").expect("map");
        s.set_map("de_dust2", Some(Arc::new(WorldCollision::from_bsp(&map))));
        s.view.set_map_bsp(Some(Arc::new(map)));
        assert_eq!(s.server_map().as_deref(), Some("de_dust2"));
        assert_eq!(s.loaded_map(), Some("de_dust2"));

        let inputs = |now: f64| ViewInputs {
            now,
            frametime: 0.01,
            right_hand: true,
            draw_viewmodel: true,
            default_fov: 90.0,
            ..ViewInputs::default()
        };
        // The server shows the team menu as a text menu (`_vgui_menus 0` was in the userinfo
        // before the sign-on); the shell answers it with `menuselect`, as a key press does.
        let mut answered = Vec::new();
        for choice in ["2", "1"] {
            let mut text = None;
            for _ in 0..600 {
                s.advance(0.01);
                text = s
                    .with_hud(|h| h.menu.as_ref().map(|m| m.text.clone()))
                    .flatten();
                if text.is_some() {
                    break;
                }
            }
            let text = text.unwrap_or_else(|| panic!("no menu appeared before choice {choice}"));
            answered.push(text);
            s.send_stringcmd(&format!("menuselect {choice}"));
            s.with_hud_mut(|h| h.menu = None);
        }
        assert_eq!(answered.len(), 2, "the team and the class menu");
        let walk: HashSet<String> = ["forward".to_string()].into_iter().collect();
        let mut first_eye = None;
        let mut last_eye = Vec3::ZERO;
        let mut farthest = 0.0f32;
        let mut most_studio = 0;
        let mut had_viewmodel = false;
        // 15 s covers freezetime and forward movement before enemy ZBots cross de_dust2 to kill the unarmed player.
        let mut light_levels = std::collections::BTreeSet::new();
        for frame in 0..1500 {
            // Freeze time first so the bots and the round start; then walk.
            let held = Held {
                actions: Some(&walk),
                ..Held::default()
            };
            // Turning while walking keeps the player off the walls.
            let angles = Vec3::new(0.0, (frame as f32 * 0.4) % 360.0, 0.0);
            let p = CmdParams {
                msec: 10,
                ..CmdParams::default()
            };
            s.queue_cmd(build_usercmd(&held, angles, p, &MoveSpeeds::default()));
            s.advance(0.01);
            let (view, _) = s.build_view(angles, &inputs(s.now())).expect("a view");
            if frame == 100 {
                first_eye = Some(view.eye);
            }
            if let Some(e0) = first_eye {
                farthest = farthest.max((view.eye - e0).length());
            }
            last_eye = view.eye;
            most_studio = most_studio.max(view.stats.studio);
            had_viewmodel |= view.viewmodel.is_some();
            light_levels.insert(view.light_level);
            assert!(view.eye.is_finite());
        }
        assert!(
            light_levels.len() > 5,
            "the light at the gun: {light_levels:?}"
        );
        let hp = s.with_hud(|h| h.health).expect("hud");
        assert!(hp > 0, "the player is alive");
        assert!(
            most_studio > 0,
            "the bots are in the scene as studio models"
        );
        // `viewmodel` of the client data names the weapon in hand. The game sets it from the
        // precache table; the shell shows it when it is there (see the report: the game
        // precaches no `v_*.mdl`, so the local server sends 0 until it does).
        let v_models = s
            .precache_model_names()
            .iter()
            .filter(|n| n.contains("/v_"))
            .count();
        eprintln!("view models precached by the server: {v_models}, shown: {had_viewmodel}");
        assert!(
            had_viewmodel || v_models == 0,
            "a precached view model was not shown"
        );
        assert!(s.local_slot().is_some());
        // The camera follows the predicted player: walking forward moved it away
        // from where it stood at frame 100 (the freeze time ends before the walk is over).
        let _ = last_eye;
        assert!(
            farthest > 100.0,
            "the camera did not follow the walking player: {farthest}"
        );
        s.close();
        assert!(!s.is_active());
    }

    #[test]
    fn loopback_demo_record_playback_seek_and_timedemo() {
        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            return;
        };
        if !vfs.exists("maps/de_dust2.bsp") {
            return;
        }
        let mut s = Session::start_local(&vfs, "de_dust2", &LocalOptions::repeatable())
            .expect("local de_dust2");
        s.start_recording("cstrike", -1);
        assert!(s.is_recording());
        let angles = Vec3::new(0.0, 45.0, 0.0);
        for _ in 0..80 {
            s.queue_cmd(build_usercmd(
                &Default::default(),
                angles,
                // A command without time in it is not sent, and the server stops answering a silent client.
                CmdParams {
                    msec: 10,
                    ..CmdParams::default()
                },
                &MoveSpeeds::default(),
            ));
            s.advance(0.01);
        }
        assert!(s.in_game());
        let bytes = s.stop_recording().expect("finish").expect("demo bytes");
        assert!(!s.is_recording());
        s.close();

        let parsed = cs_proto48::demo::parse_demo(&bytes).expect("valid HLDEMO v5");
        assert!(!parsed.directory.is_empty());

        let mut demo = Session::start_demo(Some(&vfs), &bytes).expect("start demo");
        assert!(demo.is_demo());
        assert!(demo.in_game());
        let demo_inputs = |now: f64| ViewInputs {
            now,
            frametime: 0.01,
            right_hand: true,
            draw_viewmodel: true,
            default_fov: 90.0,
            ..ViewInputs::default()
        };
        for _ in 0..10 {
            demo.advance(0.05);
            let _ = demo.build_view(angles, &demo_inputs(demo.now()));
        }
        // The position in the demo; `now` is the time of the game that was recorded.
        let player = demo.demo_player_mut().unwrap();
        let mid_t = player.current_time();
        player.seek(mid_t * 0.5);
        assert!(player.current_time() <= mid_t * 0.5 + 1e-4);
        let clock = demo.now();
        demo.demo_player_mut().unwrap().start_timedemo();
        demo.advance(0.0001);
        assert!(
            demo.now() > clock + 0.005,
            "a whole update in one short frame"
        );
        let mut frames = 1;
        while !demo.demo_finished() {
            demo.advance(0.0001);
            frames += 1;
            assert!(frames < 100_000);
        }
        demo.close();
    }

    #[test]
    fn gap_121_loopback_record_typed_in_game_plays_back_from_a_full_update() {
        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            if std::env::var("CS16_REQUIRE_RETAIL").is_ok_and(|v| v == "1") {
                panic!("CS16_REQUIRE_RETAIL=1 but no retail install was found");
            }
            eprintln!("skipped: no retail install");
            return;
        };
        if !vfs.exists("maps/de_dust2.bsp") {
            if std::env::var("CS16_REQUIRE_RETAIL").is_ok_and(|v| v == "1") {
                panic!("CS16_REQUIRE_RETAIL=1 but maps/de_dust2.bsp is missing");
            }
            eprintln!("skipped: maps/de_dust2.bsp missing");
            return;
        }
        let mut s = Session::start_local(&vfs, "de_dust2", &LocalOptions::repeatable())
            .expect("local de_dust2");
        let angles = Vec3::new(0.0, 45.0, 0.0);
        let step = |s: &mut Session| {
            s.queue_cmd(build_usercmd(
                &Default::default(),
                angles,
                // A command without time in it is not sent, and the server stops answering a silent client.
                CmdParams {
                    msec: 10,
                    ..CmdParams::default()
                },
                &MoveSpeeds::default(),
            ));
            s.advance(0.01);
        };
        // Play on until the client is active and the sign-on is long over, then `record`.
        for _ in 0..200 {
            step(&mut s);
        }
        assert!(s.in_game(), "the loopback client is active");
        s.start_recording("cstrike", -1);
        assert!(s.is_recording());
        for _ in 0..200 {
            step(&mut s);
        }
        let bytes = s.stop_recording().expect("finish").expect("demo bytes");
        s.close();

        let parsed = cs_proto48::demo::parse_demo(&bytes).expect("valid HLDEMO v5");
        let loading = parsed
            .directory
            .iter()
            .find(|e| e.description == "LOADING")
            .expect("a record typed in game still writes the LOADING signon section");
        assert!(loading.frames.len() > 1, "the spooled signon is in LOADING");
        let playback = parsed
            .directory
            .iter()
            .find(|e| e.description == "Playback")
            .expect("Playback section");
        assert!(matches!(
            playback.frames[0].data,
            cs_proto48::demo::DemoFrameData::DemoStart
        ));
        assert!(
            playback.frames.len() > 3,
            "frames follow the first uncompressed update"
        );

        // The demo is playable and decodes entities without any frame from before `record`.
        let mut player = cs_clientcore::DemoPlayer::from_bytes(&bytes).expect("playable");
        assert!(!player.map_name().is_empty());
        // The clock of the demo starts again with a section, so it takes more than one frame.
        for _ in 0..50 {
            player.advance(0.01);
        }
        let frame = player.frames().current_frame().expect("a decoded frame");
        assert!(
            !frame.entities.is_empty(),
            "the first recorded update is uncompressed, so entities decode"
        );
    }

    /// A recorded game holds what a demo of the original holds: in every frame of the client the
    /// zoom and the client data, the commands before them, everything else after them, and in a
    /// network frame the camera of the picture before it.
    #[test]
    fn a_recorded_game_has_the_frames_of_the_original() {
        use cs_proto48::demo::{DemoFrameData, parse_demo};
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        let map = cs_assets::demo_pack::DEMO_MAP_NAME;
        let opts = LocalOptions {
            bots: 1,
            max_clients: 8,
            text_menus: true,
            ..LocalOptions::repeatable()
        };
        let mut s = Session::start_local(&vfs, map, &opts).expect("local game");
        let bsp = BspMap::load(&vfs, map).expect("map");
        s.set_map(map, Some(Arc::new(WorldCollision::from_bsp(&bsp))));
        for choice in ["2", "1"] {
            for _ in 0..600 {
                s.advance(0.01);
                if s.with_hud(|h| h.menu.is_some()) == Some(true) {
                    break;
                }
            }
            s.send_stringcmd(&format!("menuselect {choice}"));
            s.with_hud_mut(|h| h.menu = None);
        }
        let walk = |more: &str| HashSet::from(["forward", more].map(String::from));
        // A pistol fires again only after a command without attack and reload.
        let (attack, reload, none) = (walk("attack"), walk("reload"), walk("forward"));
        let mut cameras = Vec::new();
        // The first round is over after three seconds, the freeze time of the second after six more.
        // Seven seconds hold a shot and the reload after it, wherever in them the first one falls.
        for frame in 0..1700 {
            if frame == 1000 {
                s.start_recording("cstrike", -1);
                s.note_client_commands(vec!["+attack".into()]);
            }
            let held = Held {
                actions: Some(match frame % 200 {
                    0..90 => &attack,
                    100..190 => &reload,
                    _ => &none,
                }),
                ..Held::default()
            };
            let angles = Vec3::new(3.0, frame as f32 * 0.25, 0.0);
            let p = CmdParams {
                msec: 10,
                ..CmdParams::default()
            };
            s.queue_cmd(build_usercmd(&held, angles, p, &MoveSpeeds::default()));
            s.advance(0.01);
            let inputs = ViewInputs {
                now: s.now(),
                frametime: 0.01,
                ..ViewInputs::default()
            };
            let (view, _) = s.build_view(angles, &inputs).expect("a view");
            if frame >= 999 {
                cameras.push(view.refdef);
            }
        }
        let bytes = s.stop_recording().unwrap().expect("demo bytes");
        s.close();

        let demo = parse_demo(&bytes).unwrap();
        let play = &demo.directory[1].frames;
        let mut seen = std::collections::BTreeMap::<u8, usize>::new();
        for f in play {
            *seen.entry(f.frame_type_raw).or_default() += 1;
        }
        eprintln!("frames by type: {seen:?}");
        assert_eq!((seen[&9], seen[&4], seen[&3]), (700, 700, 1));
        assert!(seen[&1] > 50 && seen[&6] > 0 && seen[&8] > 0, "{seen:?}");
        // An idle gun does not start its animation again and again.
        assert!((1..10).contains(&seen[&7]), "{seen:?}");
        let rank = |kind: u8| match kind {
            2 => 0,
            3 => 1,
            9 => 2,
            4 => 3,
            6..=8 => 4,
            1 => 5,
            _ => 6,
        };
        for pair in play.windows(2) {
            let key = |f: &cs_proto48::demo::DemoFrame| (f.frame, rank(f.frame_type_raw));
            assert!(key(&pair[0]) <= key(&pair[1]), "{pair:?}");
            assert_eq!(pair[0].frame == pair[1].frame, pair[0].time == pair[1].time);
        }
        let (mut angles, mut origin, mut gun) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        for f in play {
            match &f.data {
                DemoFrameData::ClientData(cd) => (angles, origin) = (cd.viewangles, cd.origin),
                DemoFrameData::NetMsg(m) => {
                    let (r, camera) = (&m.info.ref_params, &cameras[f.frame as usize]);
                    assert_eq!((r.vieworg, r.viewangles), (camera.eye, camera.angles));
                    // The camera of a dead player leaves the gun where the player's own had it.
                    if r.health > 0 {
                        gun = camera.gun_origin;
                    }
                    assert_eq!(m.info.view, gun);
                    // One place is the server's, the other the prediction's.
                    assert!(r.simorg.distance(origin) < 16.0, "{} {origin}", r.simorg);
                    assert_eq!((r.cl_viewangles, m.info.cmd.viewangles), (angles, angles));
                }
                _ => {}
            }
        }
    }

    /// Regression test for the Windows 1 MiB default main-thread stack overflow when entering a
    /// local map in unoptimized `dev` or `--release` builds. Spawns a strict 1 MiB thread (no
    /// `RUST_MIN_STACK` override) and runs `Session::start_local` with 9 ZBots + 50 steps across
    /// `dm_rusthouse` (clean-room instant demo) and retail `de_dust2` + `cs_office`.
    #[test]
    fn session_start_local_fits_within_1mib_stack_with_9_bots() {
        const ONE_MIB: usize = 1024 * 1024;
        let require_retail = std::env::var("CS16_REQUIRE_RETAIL").is_ok_and(|v| v == "1");

        // 1. Always exercise clean-room `dm_rusthouse` on a strict 1 MiB thread.
        let demo_handle = std::thread::Builder::new()
            .name("session-1mib-dm_rusthouse".to_string())
            .stack_size(ONE_MIB)
            .spawn(|| {
                let pack = cs_assets::demo_pack::build_instant_demo_pack();
                let vfs = pack.to_vfs();
                let opts = LocalOptions {
                    bots: 9,
                    max_clients: 16,
                    text_menus: true,
                    ..LocalOptions::repeatable()
                };
                let mut s = Session::start_local(&vfs, cs_assets::demo_pack::DEMO_MAP_NAME, &opts)
                    .expect("Session::start_local(dm_rusthouse) on 1 MiB stack");
                assert!(s.in_game(), "dm_rusthouse should reach InGame");
                for _ in 0..50 {
                    s.advance(FRAME_SECS);
                }
                assert!(s.in_game(), "dm_rusthouse still InGame after 50 steps");
                s.close();
            })
            .expect("spawn 1 MiB thread for dm_rusthouse");
        demo_handle
            .join()
            .expect("1 MiB dm_rusthouse thread must not panic or overflow stack");

        // 2. Exercise retail `de_dust2` and `cs_office` when Steam Half-Life is present
        //    (mandatory when `CS16_REQUIRE_RETAIL=1`).
        let vfs = match Vfs::discover(None, VfsConfig::default()) {
            Ok(v) => v,
            Err(err) => {
                assert!(
                    !require_retail,
                    "CS16_REQUIRE_RETAIL=1 but no retail install was found: {err}"
                );
                eprintln!("SKIPPED retail 1 MiB stack check: {err}");
                return;
            }
        };

        for map_name in ["de_dust2", "cs_office"] {
            let map_path = format!("maps/{map_name}.bsp");
            if !vfs.exists(&map_path) {
                assert!(
                    !require_retail,
                    "CS16_REQUIRE_RETAIL=1 but {map_path} is missing"
                );
                eprintln!("SKIPPED retail 1 MiB stack check: {map_path} missing");
                continue;
            }
            let thread_vfs = vfs.clone();
            let map_owned = map_name.to_string();
            let handle = std::thread::Builder::new()
                .name(format!("session-1mib-{map_name}"))
                .stack_size(ONE_MIB)
                .spawn(move || {
                    let opts = LocalOptions {
                        bots: 9,
                        max_clients: 16,
                        text_menus: true,
                        ..LocalOptions::repeatable()
                    };
                    let mut s = Session::start_local(&thread_vfs, &map_owned, &opts)
                        .unwrap_or_else(|e| {
                            panic!("Session::start_local({map_owned}) on 1 MiB stack failed: {e}")
                        });
                    assert!(s.in_game(), "{map_owned} should reach InGame");
                    for _ in 0..50 {
                        s.advance(FRAME_SECS);
                    }
                    assert!(s.in_game(), "{map_owned} still InGame after 50 steps");
                    s.close();
                })
                .expect("spawn 1 MiB thread");
            handle
                .join()
                .unwrap_or_else(|_| panic!("1 MiB {map_name} thread panicked"));
        }
    }
}
