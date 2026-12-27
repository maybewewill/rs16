//! The client's connection to a server: the connectionless handshake, the netchan, the sign-on
//! sequence and the commands the client sends.
//!
//! The state machine is `cs-probe`'s `ProbeClient` (it reaches `InGame` on stock HLDS build
//! 10210 and on `cs-engine`), moved here and extended with what a real client does and the
//! probe skipped: resource tables, file consistency, downloads, stufftext execution with
//! Xash's filter, cvar-driven userinfo and rates, `svc_sendcvarvalue` answers. The sequence is
//! checked against Xash3D FWGS `engine/client/cl_main.c` and `cl_parse.c` (read 2026-11-23):
//!
//! ```text
//! getchallenge -> challenge -> connect -> connection
//!   -> "new" -> svc_serverinfo -> "sendres" -> svc_resourcerequest (clc_resourcelist)
//!   -> svc_resourcelist -> [dlfile ..., clc_fileconsistency] -> "spawn <count> <crc>"
//!   -> svc_signonnum 1 -> "sendents" -> first svc_packetentities (InGame)
//! ```
//!
//! The core never reads a clock: the caller passes `now` to [`Connection::pump`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cs_proto48::CONNECTIONLESS_HEADER;
use cs_proto48::bitbuf::MsgWriter;
use cs_proto48::crypto::{com_munge2, md5_digest, md5_digest_hex};
use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState, GoldSrcUserCmd, GoldSrcWeaponData};
use cs_proto48::handshake::{
    OobPacket, USERINFO_SIZE, default_cs16_protinfo, default_cs16_userinfo, encode_connect_48,
    encode_getchallenge, lan_steam_auth_ticket, parse_oob_packet, set_info_value,
    set_star_info_value,
};
use cs_proto48::info::InfoString;
use cs_proto48::messages::{
    MoveVarsMsg, PacketEntitiesMsg, ResourceEntry, ServerInfoMsg, SvcMessage, SvcParseContext,
    UpdateLoad, WeaponRecords, clc, entity_schema_name, parse_svc_stream_partial,
    write_clc_cvarvalue2, write_clc_delta, write_clc_fileconsistency, write_clc_move_ex,
    write_clc_resourcelist, write_clc_stringcmd, write_clc_voicedata,
};
use cs_proto48::netchan::{
    FRAGMENT_C2S_SIZE, FRAGMENT_S2C_MAX_SIZE, NetChan, SplitPacketAssembler,
};
use cs_transport::{PacketTransport, PeerAddr};

use crate::commands::{
    CommandRegistry, ConsoleCommand, FilteredCommands, split_lines, stufftext_allowed, tokenize,
};

/// How deep alias bodies may call aliases before the buffer refuses (loop guard).
const MAX_ALIAS_DEPTH: u8 = 32;
use crate::cvars::{
    CVAR_PRIVILEGED, CVAR_PROTECTED, CVAR_SERVER_ONLY, CVAR_USERINFO, ClientCvars,
    RETAIL_BUILD_NUMBER,
};
use crate::demo::{DemoRecorder, SignonSpool, no_picture};
use crate::events::{EventFx, FiredEvent, FxEnv, angle_vectors, fev, watched_player};
use crate::frames::{ClientFrames, Frame, FrameOutcome};
use crate::hud::ClientEffects;
use crate::interp::{MAX_UPDATERATE, MIN_UPDATERATE, interp_bounds, interp_refused};
use crate::net_graph::NetGraphTelemetry;
use crate::precache::PrecacheTables;
use crate::predict::{self, PredictInputs, PredictedCall, Predictor, SOLID_BBOX};
use crate::quick_buy::{self, QuickBuy};
use crate::resources::{
    AllFilesPresent, HttpFetcher, ResourceFiles, ResourceManager, parse_file_stream,
    parse_md5_filename,
};
use crate::tempents::{FxWorld, NoWorld};
use crate::weapons_predict::{DEFAULT_FOV, PredictedViewAnim};
use cs_proto48::demo::{
    DemoClientData, DemoEvent, DemoEventArgs, DemoMoveVars, DemoNetMsgInfo, DemoRefParams,
    DemoUserCmd,
};
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

/// Reliable bytes the connection lets pile up unacknowledged before it gives the server up:
/// stuffed commands forwarded to a server that does not answer, mostly.
pub const MAX_RELIABLE_BACKLOG: usize = 64 * 1024;
/// Console commands waiting for the shell before the connection gives up on it.
pub const MAX_SHELL_COMMANDS: usize = 1024;
/// Sprays of players kept at most, of 64 KB each.
const MAX_CUSTOM_SPRAYS: usize = 1024;
/// Opcodes [`Connection::opcode_log`] keeps at least (it drops the oldest half past twice this).
pub const OPCODE_LOG_CAPACITY: usize = 65536;
/// Datagrams read in one frame. The rest wait for the next.
const MAX_DATAGRAMS_PER_FRAME: usize = 2048;
/// Seconds a sign-on may go without the server taking a step (server info, resource list,
/// sign-on number, a file) before the client leaves; any datagram counts while a download
/// is pending.
pub const SIGNON_TIMEOUT: f64 = 30.0;
/// Size of `cls.datagram`.
const MAX_CLIENT_DATAGRAM: usize = 6000;
/// Size of the buffer `CL_Move` builds the unreliable part of a packet in.
const MAX_MOVE_PACKET: usize = 2048;
/// The longest voice frame a server takes (`SV_ParseVoiceData`).
const MAX_VOICE_DATA: usize = 4096;
/// Seconds between two checks of what the game knows about this client's voice settings.
const VOICE_STATE_INTERVAL: f64 = 1.0;
/// `#GameUI_ServerConnectionTimeout`: why a server silent for `cl_timeout` seconds is left.
pub const SERVER_TIMEOUT_REASON: &str = "Connection to server timed out.";
/// `#GameUI_CouldNotContactGameServer`: why a server is given up that never answered.
pub const NO_ANSWER_REASON: &str = "Failed to contact game server";
/// What retail prints at the top right while [`Connection::connection_problem`] (hw.dll
/// `0x101a3a40`).
pub const CONNECTION_PROBLEM_TEXT: &str = "WARNING:  Connection Problem";
/// Printed when an entity update cannot be used (hw.dll `0x1019d8e0`).
const FLUSH_TEXT: &str = "WARNING:  CL_FlushEntityPacket";
/// The colour of both.
const WARNING_COLOR: [f32; 3] = [1.0, 0.2, 0.0];
/// Lines of `Con_NPrintf`.
const NOTIFY_SLOTS: usize = 32;
/// Seconds of silence before that, with 63 commands unanswered.
const CONNECTION_PROBLEM_SECS: f64 = 15.0;
/// The longest frame, in seconds (hw.dll `0x101d43d0`).
const MAX_FRAMETIME: f64 = 0.25;
/// Where a frame runs the prediction (`Host_Frame`, hw.dll `0x101d43d0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// `CL_Move`: the new command, before anything is read.
    Move,
    /// A packet was read: the check against it.
    Packet,
    /// `CL_RedoPrediction`, after the last packet.
    Redo,
}

/// The smallest error `cl_showerror` prints.
const SHOWN_ERROR: f32 = 0.5;
/// `CL_UPDATE_MASK`: the commands that may be unanswered.
const UPDATE_MASK: u32 = 63;
/// Seconds the downloads of one sign-on may take beyond the time their bytes give them, see
/// [`SLOWEST_DOWNLOAD`]. The original waits for ever; this only ends what a server draws out.
pub const DOWNLOAD_TIMEOUT: f64 = 300.0;
/// Bytes of files per second at which a download may go on without end, whatever its length.
pub const SLOWEST_DOWNLOAD: f64 = 1000.0;
/// A connectionless handshake packet is resent when no answer arrived within this time
/// ([`Asking::Always`]).
const HANDSHAKE_RESEND: f64 = 1.0;
/// How often [`Asking::FourTimes`] asks.
const MAX_TRIES: u8 = 4;
/// Commands the connection remembers (`cl.commands`, `CMD_BACKUP`).
const CMD_HISTORY: usize = 64;
/// New and backup commands one `clc_move` may carry (`CMD_MAXBACKUP`).
const MAX_MOVE_CMDS: usize = 62;
/// Largest `cl_cmdbackup`.
const MAX_CMDBACKUP: usize = 8;
/// `chan.rate` of the client's channel, bytes per second (`Netchan_Setup`, hw.dll `0x101dca20`;
/// nothing on the client changes it, the `rate` cvar is for the server).
const CLIENT_RATE: f64 = 30000.0;
/// What a packet costs beyond its bytes in `Netchan_Transmit`.
const UDP_HEADER_BYTES: usize = 28;

/// Reason shown when the server rejects the `sv_password` (retail client prints this line).
pub const BAD_PASSWORD_REJECT_REASON: &str = "Invalid server password.";
/// Smallest `cl_cmdrate`; retail has no largest (hw.dll `0x101a3a40`).
pub const MIN_CMDRATE: f32 = 10.0;
/// Reason given when the server demands file consistency checks and the policy refuses them.
pub const CONSISTENCY_REASON: &str = "consistency required: set mp_consistency 0";
/// Messages [`Connection::messages`] keeps.
pub const MESSAGE_LOG_CAPACITY: usize = 1024;
/// Console lines [`Connection::console_log`] keeps.
pub const CONSOLE_LOG_CAPACITY: usize = 256;
/// Draining console buffer capacity ([`Connection::take_console_lines`]).
const PENDING_CONSOLE_CAPACITY: usize = 1024;
/// Reason given when `svc_resourcelist` arrives before `svc_serverinfo`.
pub const NO_SERVERINFO_REASON: &str = "resourcelist before serverinfo";

/// The userinfo key a client with the mod extensions sets (`cs_mod_api::MOD_CAPABILITY_KEY`).
/// The original client has no such key, so it is not in the `connect` packet and does not take
/// up room there: a server that registers [`MOD_MANIFEST_USERMSG`] gets it with `setinfo`.
pub const MOD_CAPABILITY_KEY: &str = "_cs16rs_mods";
/// The user message only a server with mods registers (`cs_mod_api::USERMSG_MOD_MANIFEST`).
pub const MOD_MANIFEST_USERMSG: &str = "CsModManifest";

/// A view-angle change forced by the server (`svc_setangle` / `svc_addangle`) for the shell camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewAngleUpdate {
    Set(glam::Vec3),
    AddYaw(f32),
}

/// Identity and settings a connection starts with.
#[derive(Debug, Clone)]
pub struct ConnectionConfig {
    pub name: String,
    pub steam_id: u64,
    pub cdkey_md5_hex: String,
    pub cvars: ClientCvars,
    pub consistency: ConsistencyPolicy,
    /// Send the server a stuffed command the client does not know (`Cmd_ForwardToServer`), as
    /// the original client does: a server that stuffs `kill` makes the player kill itself. A
    /// tool that only observes (the probe) turns it off.
    pub forward_stufftext: bool,
    pub asking: Asking,
}

/// How a server is asked for the connection while it does not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asking {
    /// Every second without an end, for a server or a transport that may start later than the
    /// client: tools, tests, a game that hosts itself, a page that opens its socket.
    Always,
    /// As the original (hw.dll `0x101a14c0`): every `cl_resend` seconds, four times.
    FourTimes,
}

impl ConnectionConfig {
    pub fn new(name: &str, steam_id: u64, cdkey_md5_hex: &str) -> Self {
        Self {
            name: name.to_string(),
            steam_id,
            cdkey_md5_hex: cdkey_md5_hex.to_string(),
            cvars: ClientCvars::new(),
            consistency: ConsistencyPolicy::Answer,
            forward_stufftext: true,
            asking: Asking::Always,
        }
    }
}

/// What to do when the server asks for file consistency checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsistencyPolicy {
    /// Answer with `clc_fileconsistency`, as the original does.
    Answer,
    /// Leave the server ("consistency required"): for a client with no game files to hash.
    Refuse,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConnState {
    Idle,
    AwaitChallenge,
    AwaitConnection,
    Signon,
    InGame,
    Rejected(String),
    /// The server answered `L<address>`: connect to `address` instead.
    Redirect(String),
    Disconnected(String),
}

impl ConnState {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            ConnState::Rejected(_) | ConnState::Redirect(_) | ConnState::Disconnected(_)
        )
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct ConnStats {
    pub datagrams_in: u64,
    pub bytes_in: u64,
    pub largest_datagram: usize,
    pub full_updates: u64,
    pub delta_updates: u64,
    /// Entity updates received during the last second of the caller's clock.
    pub frames_in_last_second: u32,
    /// Size in bytes of the most recent datagram received from the server.
    pub last_datagram: usize,
    /// Datagrams from the server that could not be parsed (or were not understood).
    pub parse_errors: u64,
}

/// Records every datagram of a connection (the probe's capture files).
pub trait DatagramTap: Send {
    /// `sent` is `true` for a datagram going to the server. An error ends the recording.
    fn record(&mut self, sent: bool, time: f64, data: &[u8]) -> std::io::Result<()>;
}

/// A line of `Con_NPrintf`, at the top right of the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct NotifyLine {
    pub text: String,
    /// Red, green and blue, 0 to 1.
    pub color: [f32; 3],
    /// When it goes, on the clock of [`Connection::pump`].
    pub until: f64,
}

/// Client connection over any [`PacketTransport`].
pub struct Connection<T: PacketTransport> {
    transport: T,
    server: PeerAddr,
    cfg: ConnectionConfig,
    cvars: ClientCvars,
    commands: CommandRegistry,
    userinfo: InfoString,
    state: ConnState,
    signon_num: u8,
    chan: Option<NetChan>,
    /// `connect` ran at least once (`cls.servername` is set: `retry` has somewhere to go).
    has_connected: bool,
    ctx: SvcParseContext,
    splits: SplitPacketAssembler,
    challenge: u32,
    /// When the current connectionless handshake packet was last sent; `None` sends it on the
    /// next pump.
    handshake_sent_at: Option<f64>,
    /// When the server was last asked for a challenge, and how often ([`Asking::FourTimes`]).
    asked_at: Option<f64>,
    tries: u8,
    /// Earliest time the next netchan packet may go out.
    next_send_at: f64,
    /// `chan.cleartime`: until when the packets already sent fill [`CLIENT_RATE`].
    cleartime: f64,
    /// `chan.last_received`: when the last packet of the server was accepted.
    last_received: f64,
    /// The lines of `Con_NPrintf` and `Con_NXPrintf`, by slot.
    notify: BTreeMap<usize, NotifyLine>,
    /// Counts the lines of `cl_showerror`, which take turns in four slots.
    error_lines: usize,
    /// `cl.packet_loss`, counted once a second, and when it is due again.
    packet_loss: u8,
    packet_loss_at: f64,
    /// The cvars this client corrected, for the shell that owns them.
    cvar_resets: Vec<(&'static str, String)>,
    /// The refused values whose correction was already printed.
    refused: BTreeMap<&'static str, String>,
    server_info: Option<ServerInfoMsg>,
    entities: BTreeMap<u16, GoldSrcEntityState>,
    /// Task 4 hook: frame ring, entity store and interpolation (`frames.rs`).
    frames: ClientFrames,
    /// The movement prediction of the local player (`predict.rs`).
    predict: Predictor,
    client_data: Option<GoldSrcClientData>,
    /// The `weapon_data_t` list of the last `svc_clientdata` received.
    weapon_records: WeaponRecords,
    userinfos: BTreeMap<u8, String>,
    movevars: Option<MoveVarsMsg>,
    opcode_log: Vec<u8>,
    /// The last [`MESSAGE_LOG_CAPACITY`] messages received, without the per-update ones.
    messages: VecDeque<SvcMessage>,
    stats: ConnStats,
    /// The time of the last [`pump`](Self::pump), for what is sent between two of them.
    now: f64,
    /// `host_frametime` of that pump, until its packets are read.
    frametime: f64,
    /// Arrival times of entity updates within the last second.
    frame_times: VecDeque<f64>,
    cmd_queue: VecDeque<GoldSrcUserCmd>,
    /// `cl.commands`: the last [`CMD_HISTORY`] numbered commands, oldest first, by sequence.
    history: VecDeque<(u32, GoldSrcUserCmd)>,
    /// `cl.last_command_sequence`: the sequence of the last packet sent.
    last_sent_sequence: u32,
    /// `cls.datagram`: unreliable messages (voice, `vban`) that ride behind the next `clc_move`.
    datagram: Vec<u8>,
    /// What came complete in fragments since the last frame: read after all packets.
    late_streams: Vec<Vec<u8>>,
    late_files: Vec<Vec<u8>>,
    /// The first entities came in this frame.
    signed_on: bool,
    /// The resource list of this map is here (`cls.state` 4): from now on commands go out.
    resources_listed: bool,
    /// `datagram` holds a `clc_voicedata`.
    voice_queued: bool,
    voice: VoiceStatus,
    /// Most recent command taken from the queue; repeated with `msec = 0` when the queue is empty.
    last_cmd: GoldSrcUserCmd,
    /// Low byte of the netchan sequence of the last entity update.
    last_entity_seq: Option<u8>,
    files: Box<dyn ResourceFiles>,
    resources: ResourceManager,
    precache: PrecacheTables,
    /// Events, temp entities, sounds and the HUD state the svc stream builds (task 6).
    fx: ClientEffects,
    /// What temp entities and events see of the world and the local weapon; the shell sets it.
    fx_local: FxLocal,
    fx_world: Box<dyn FxWorld>,
    /// The resource list arrived and a download or the `spawn` still waits.
    awaiting_resources: bool,
    console: VecDeque<String>,
    pending_console: VecDeque<String>,
    /// `svc_print` text still waiting for the end of its line.
    print_line: String,
    shell_commands: VecDeque<ConsoleCommand>,
    /// Allowed `(cvar, value)` assignments executed from unprivileged `svc_stufftext`, drained by
    /// the host shell (`cs-client` / `cs-web`) into `CVarRegistry::set_from_stufftext`.
    stuffed_cvars: Vec<(String, String)>,
    /// The user's aliases (`Cmd_Alias_f` table), lower-case name to body, mirrored by the shell
    /// with [`set_aliases`](Connection::set_aliases). Aliases run before commands and cvars.
    aliases: BTreeMap<String, String>,
    /// The command buffer (`Cbuf`) of the user: `(line, alias depth)`.
    cbuf: VecDeque<(String, u8)>,
    /// What the server sent and has yet to run.
    sent: FilteredCommands,
    /// This frame has had its command of `sent`.
    sent_ran: bool,
    /// `wait` was executed: the rest of the buffer runs on the next frame.
    cbuf_wait: bool,
    view_angle_updates: Vec<ViewAngleUpdate>,
    /// See [`take_spectator_resets`](Self::take_spectator_resets).
    spectator_resets: Vec<i32>,
    /// Active `svc_setview` entity override (`Some(ent)` for security cameras / `trigger_camera`,
    /// `None` when viewing the local player).
    view_entity: Option<u16>,
    /// When the sign-on last advanced; `None` until the next pump stamps it.
    signon_progress: Option<f64>,
    /// When the downloads of this sign-on started waiting, moved on by what has arrived since;
    /// `None` when none wait.
    download_started: Option<f64>,
    /// Bytes the netchan had buffered of unfinished fragment streams at the last packet.
    buffered_fragments: usize,
    full_server_info: String,
    tap: Option<Box<dyn DatagramTap>>,
    tap_error: Option<std::io::Error>,
    forced_delta_seq: Option<u8>,
    /// Test hook: `clc_delta` is left out of outgoing packets.
    delta_suppressed: bool,
    /// Test hook: the reliable acknowledgement bit outgoing packets carry instead of the
    /// channel's own.
    withheld_reliable_ack: Option<u32>,
    /// Outgoing `clc_move` messages still to be sent with a corrupted checksum (test hook).
    corrupt_moves: u32,
    /// Test hook: no `clc_move` in outgoing packets, not even the `msec` 0 placeholder.
    moves_suppressed: bool,
    recorder: Option<DemoRecorder>,
    /// The current connection's signon messages, kept for a `record` typed in game.
    signon_spool: SignonSpool,
    /// `host_framecount`: the frames since the connection began.
    host_frame: i32,
    /// `record` was typed since the last frame: the recording begins with the next one.
    demo_starting: bool,
    /// Commands of the client DLL that ran since the last frame, for the demo.
    demo_commands: Vec<String>,
    /// `scr_fov`: the field of view the HUD gave back in the last frame.
    view_fov: f32,
    /// The last picture had the own player in it (`CL_IsThirdPerson`).
    picture_from_outside: bool,
    /// A recording that ended with the connection, until the shell takes it.
    finished_demo: Option<Vec<u8>>,
    /// What the last drawn picture leaves for the network frames of a demo.
    picture: DemoNetMsgInfo,
    /// `record` typed in game: the next uncompressed entity update is answered with
    /// `fullupdate` so the server resends the HUD state into the demo.
    record_fullupdate_pending: bool,
    http_fetcher: Option<Box<dyn HttpFetcher>>,
    custom_spray: Option<(Vec<u8>, [u8; 16])>,
    requested_sprays: BTreeSet<[u8; 16]>,
    net_graph: NetGraphTelemetry,
}

impl<T: PacketTransport> Connection<T> {
    pub fn new(transport: T, server: PeerAddr, mut cfg: ConnectionConfig) -> Self {
        cfg.cvars.set("name", &cfg.name.clone());
        let cvars = cfg.cvars.clone();
        let mut conn = Self {
            transport,
            server,
            cfg,
            cvars,
            commands: CommandRegistry::new(),
            aliases: BTreeMap::new(),
            cbuf: VecDeque::new(),
            sent: FilteredCommands::default(),
            sent_ran: false,
            cbuf_wait: false,
            userinfo: InfoString::new(),
            state: ConnState::Idle,
            signon_num: 0,
            chan: None,
            has_connected: false,
            ctx: SvcParseContext::new(),
            splits: SplitPacketAssembler::default(),
            challenge: 0,
            handshake_sent_at: None,
            asked_at: None,
            tries: 0,
            next_send_at: f64::NEG_INFINITY,
            cleartime: f64::NEG_INFINITY,
            last_received: f64::NEG_INFINITY,
            notify: BTreeMap::new(),
            error_lines: 0,
            packet_loss: 0,
            packet_loss_at: f64::NEG_INFINITY,
            cvar_resets: Vec::new(),
            refused: BTreeMap::new(),
            server_info: None,
            entities: BTreeMap::new(),
            frames: ClientFrames::new(),
            predict: Predictor::new(),
            client_data: None,
            weapon_records: WeaponRecords::new(),
            userinfos: BTreeMap::new(),
            movevars: None,
            opcode_log: Vec::new(),
            messages: VecDeque::new(),
            stats: ConnStats::default(),
            frame_times: VecDeque::new(),
            cmd_queue: VecDeque::new(),
            history: VecDeque::new(),
            last_sent_sequence: 0,
            datagram: Vec::new(),
            late_streams: Vec::new(),
            late_files: Vec::new(),
            signed_on: false,
            resources_listed: false,
            voice_queued: false,
            voice: VoiceStatus::default(),
            last_cmd: GoldSrcUserCmd::default(),
            last_entity_seq: None,
            files: Box::new(AllFilesPresent),
            resources: ResourceManager::default(),
            precache: PrecacheTables::default(),
            fx: ClientEffects::default(),
            fx_local: FxLocal::default(),
            fx_world: Box::new(NoWorld),
            awaiting_resources: false,
            console: VecDeque::new(),
            pending_console: VecDeque::new(),
            print_line: String::new(),
            now: 0.0,
            frametime: 0.0,
            shell_commands: VecDeque::new(),
            stuffed_cvars: Vec::new(),
            view_angle_updates: Vec::new(),
            spectator_resets: Vec::new(),
            view_entity: None,
            signon_progress: None,
            download_started: None,
            buffered_fragments: 0,
            full_server_info: String::new(),
            tap: None,
            tap_error: None,
            forced_delta_seq: None,
            delta_suppressed: false,
            withheld_reliable_ack: None,
            corrupt_moves: 0,
            moves_suppressed: false,
            recorder: None,
            signon_spool: SignonSpool::default(),
            host_frame: 0,
            demo_starting: false,
            demo_commands: Vec::new(),
            view_fov: DEFAULT_FOV,
            picture_from_outside: false,
            picture: no_picture(),
            finished_demo: None,
            record_fullupdate_pending: false,
            http_fetcher: None,
            custom_spray: None,
            requested_sprays: BTreeSet::new(),
            net_graph: NetGraphTelemetry::default(),
        };
        conn.userinfo = conn.base_userinfo();
        conn
    }

    /// The `connect` userinfo: the CS 1.6 defaults, then every userinfo cvar.
    fn base_userinfo(&self) -> InfoString {
        let mut userinfo = default_cs16_userinfo(&self.cfg.name);
        for (key, value) in self.cvars.userinfo_pairs() {
            let _ = set_info_value(&mut userinfo, key, value, USERINFO_SIZE);
        }
        userinfo
    }

    /// The userinfo as the `connect` packet carries it: without [`MOD_CAPABILITY_KEY`].
    fn connect_userinfo(&self) -> InfoString {
        let mut userinfo = self.userinfo.clone();
        userinfo.remove(MOD_CAPABILITY_KEY);
        userinfo
    }

    /// `Info_SetValueForStarKey( cls.userinfo, .. )`, with the engine's limits and its
    /// complaints on the console: a proxy sets `*hltv` ([`set_userinfo_live`] refuses `*` keys
    /// from the user). [`MOD_CAPABILITY_KEY`] does not count towards the length.
    ///
    /// [`set_userinfo_live`]: Self::set_userinfo_live
    fn set_info(&mut self, key: &str, value: &str) {
        if key == MOD_CAPABILITY_KEY {
            self.userinfo.set(key, value);
            return;
        }
        let capability = self.userinfo.get(MOD_CAPABILITY_KEY).map(str::to_string);
        self.userinfo.remove(MOD_CAPABILITY_KEY);
        let result = set_star_info_value(&mut self.userinfo, key, value, USERINFO_SIZE);
        if let Some(v) = capability {
            self.userinfo.set(MOD_CAPABILITY_KEY, v);
        }
        if let Err(line) = result {
            self.print(line);
        }
    }

    /// Sets up a connectionless `getchallenge` on the next [`pump`](Self::pump). Like the
    /// engine's `connect` (`CL_Disconnect` first) it drops whatever an earlier session left
    /// behind: the netchannel, the other players' userinfos and the map state.
    pub fn connect(&mut self) {
        self.send_dropclient();
        self.has_connected = true;
        self.chan = None;
        self.splits = SplitPacketAssembler::default();
        self.userinfos.clear();
        self.forget_map();
        self.challenge = 0;
        self.next_send_at = f64::NEG_INFINITY;
        self.cleartime = f64::NEG_INFINITY;
        self.notify.clear();
        self.packet_loss = 0;
        self.packet_loss_at = f64::NEG_INFINITY;
        self.state = ConnState::AwaitChallenge;
        self.handshake_sent_at = None;
        self.asked_at = None;
        self.tries = 0;
    }

    /// hw.dll `CL_Retry_f` (`0x101a5100`): `retry` runs `connect <server>` again, or says
    /// there is nothing to retry.
    fn retry(&mut self) {
        if !self.has_connected {
            self.print("Can't retry, no previous connection");
            return;
        }
        self.print(format!("Commencing connection retry to {}", self.server));
        self.end_recording();
        self.connect();
    }

    /// One client frame against a remote server. In the game it goes in the order of
    /// `Host_Frame` (hw.dll `0x101d43d0`): sends the commands, then receives everything waiting.
    /// Before that it answers what it received in the same call.
    pub fn pump(&mut self, now: f64) {
        self.pump_send(now);
        self.pump_read(now);
    }

    /// The first half of a frame against the server of this process, up to the server's own
    /// frame: the console, what goes out, and the first run of the new command. Its answer is
    /// read in [`pump_read`](Self::pump_read), so this is the only run it gets, the one that
    /// makes the player's own sounds and weapon effects.
    pub fn pump_send(&mut self, now: f64) {
        self.begin_frame(now);
        if !self.in_handshake() {
            self.send_due(now);
        }
        self.voice_frame();
        self.run_prediction(now, Pass::Move);
    }

    /// A frame of the even clock (`cl_cmd_100hz`) against a remote server: [`pump`](Self::pump)
    /// without the reading, which belongs to the picture ([`pump_picture`](Self::pump_picture)).
    /// `now` is the time of the command, a little before the picture's.
    pub fn pump_command(&mut self, now: f64) {
        self.pump_send(now);
        let frametime = std::mem::take(&mut self.frametime);
        self.frames.clock.advance(frametime);
    }

    /// A picture between two commands of the even clock: the time goes on and what came in is
    /// read. It is no frame of the game, so the server hears nothing of it: no command, not even
    /// a repeated one, and the clock takes no step towards the server's.
    pub fn pump_picture(&mut self, now: f64) {
        self.frametime = (now - self.now).clamp(0.0, MAX_FRAMETIME);
        self.now = now;
        self.pump_read(now);
    }

    /// The view between two commands of the even clock ([`Predictor::look_ahead`]).
    pub fn look_ahead(&mut self, cmd: &GoldSrcUserCmd, share: f32) {
        let ride = self
            .ride(f64::from(cmd.msec) / 1000.0)
            .unwrap_or(Vec3::ZERO);
        self.with_predictor(self.now, true, |predictor, inputs| {
            predictor.look_ahead(inputs, cmd, share, ride);
            None
        });
    }

    /// How far the train or lift under the player came in the last `length` seconds. Only a server
    /// on this machine has moved it once with every command; the news of another one come unevenly.
    fn ride(&self, length: f64) -> Option<Vec3> {
        if !self.frames.settings.remote_is_local || self.predict.unacked() > 0 {
            return None;
        }
        let under = self.predict.prediction().standing_on()?;
        let new = self.frames.current_frame()?;
        let old = self.frames.ring.get(new.sequence.wrapping_sub(1))?;
        if !old.valid || (new.time - old.time - length).abs() > length * 0.5 {
            return None;
        }
        let state = |frame: &Frame| {
            let ent = frame.entity(under)?;
            Some((ent.state.origin, angle_vectors(ent.state.angles)))
        };
        let ((new, axes), (old, before)) = (state(new)?, state(old)?);
        // A train that turns takes him round its origin.
        let arm = self.predict.prediction().simorg - new;
        let (forward, right, up) = before;
        let on_it = Vec3::new(arm.dot(forward), arm.dot(right), arm.dot(up));
        let turned = axes.0 * on_it.x + axes.1 * on_it.y + axes.2 * on_it.z;
        let way = new - old + turned - arm;
        // Further than that it did not drive.
        (way.is_finite() && way.length() < 64.0).then_some(way)
    }

    /// `CVoiceStatus::Frame` (client.dll `0x1006e0e0`), which `HUD_Frame` runs between the sending
    /// and the reading of a frame (hw.dll `0x10196de0`): from the first update of a map on, so at a
    /// join `VModEnable` is ahead of what the HUD's first messages set off.
    fn voice_frame(&mut self) {
        let on_a_map = match self.state {
            ConnState::InGame => true,
            // `cl.mtime` starts at 1, and so does the time of a server.
            ConnState::Signon => self.frames.clock.mtime[0] > 1.0,
            _ => false,
        };
        if on_a_map && self.now - self.voice.checked_at > VOICE_STATE_INTERVAL {
            self.sync_voice_state(false);
        }
    }

    /// Still asking for the connection. These packets go out after the frame has read what came
    /// in (hw.dll `0x101a14c0`, behind `0x101a4d50`).
    fn in_handshake(&self) -> bool {
        matches!(
            self.state,
            ConnState::AwaitChallenge | ConnState::AwaitConnection
        )
    }

    /// The second half, after the server's frame: what it answered, and the prediction from it
    /// when there was a packet (`CL_RedoPrediction`, hw.dll `0x101ac270`).
    pub fn pump_read(&mut self, now: f64) {
        let before = self.chan.as_ref().map(|c| c.incoming_sequence);
        self.receive(now);
        if self.chan.as_ref().map(|c| c.incoming_sequence) != before {
            self.run_prediction(now, Pass::Redo);
        }
        self.note_picture();
        if self.in_handshake() {
            self.send_due(now);
        }
    }

    fn begin_frame(&mut self, now: f64) {
        self.enter_game(now);
        self.frametime = (now - self.now).clamp(0.0, MAX_FRAMETIME);
        self.now = now;
        self.host_frame = self.host_frame.wrapping_add(1);
        // The last thing of the frame before (`CL_AdjustClock`, called at the end of hw.dll
        // `0x101d43d0`): `CL_Move` sees the other players at the new time already.
        self.frames.clock.adjust();
        self.signon_spool.begin_host_frame(now, self.host_frame);
        if let Some(rec) = self.recorder.as_mut() {
            if std::mem::take(&mut self.demo_starting) {
                rec.start_at(now, self.host_frame);
                self.signon_spool.start_at(now, self.host_frame);
            }
            rec.begin_host_frame(now, self.host_frame);
        }
        // `Cbuf_Execute` of the new frame: a `wait` of the last one ends here.
        self.cbuf_wait = false;
        self.run_cbuf();
        if !std::mem::take(&mut self.sent_ran) {
            self.run_sent();
        }
        self.flush_demo_commands();
        self.update_client_data();
        // The clock the prediction stamps new commands with.
        self.predict.set_now(now);
    }

    /// `CL_UpdateClientData` (hw.dll `0x10197400`): in every frame of an active client the demo
    /// gets the zoom of the client DLL and then what the engine handed it: the place of the view
    /// entity in the newest packet, the view angles, the weapons and the field of view, which is
    /// still the answer of the frame before. The answer to it, the zoom the HUD has by now, is the
    /// field of view of the coming picture.
    fn update_client_data(&mut self) {
        if self.state != ConnState::InGame {
            return;
        }
        let zoom = f32::from(self.fx.hud.fov);
        if let Some(rec) = self.recorder.as_mut() {
            // `cl_entity_t::origin`. The own entity has the place of the client data
            // (`HUD_TxferLocalOverrides`); only when the player is seen from outside
            // `CL_LinkPlayers` (hw.dll `0x1019e5e0`) puts it where the prediction has the player.
            let origin = match self.view_entity {
                Some(n) => self.frames.entities.get(n).map(|e| e.origin),
                None if self.picture_from_outside => Some(self.predict.drawn().simorg),
                None => self.client_data.as_ref().map(|cd| cd.origin),
            };
            let data = DemoClientData {
                origin: origin.unwrap_or(Vec3::ZERO),
                viewangles: self.picture.ref_params.cl_viewangles,
                weapon_bits: self.client_data.as_ref().map_or(0, |cd| cd.weapons as i32),
                fov: self.view_fov,
            };
            rec.record_zoom(self.now, zoom);
            rec.record_client_data(self.now, data);
        }
        let default_fov = self.cvars.float("default_fov");
        self.view_fov = self.fx.hud.field_of_view(default_fov) as f32;
    }

    /// `scr_fov`: the field of view of the picture of the world. A zoom the server sent in this
    /// frame shows in the next.
    pub fn view_fov(&self) -> f32 {
        self.view_fov
    }

    fn receive(&mut self, now: f64) {
        let frametime = std::mem::take(&mut self.frametime);
        self.frames.clock.advance(frametime);
        for _ in 0..MAX_DATAGRAMS_PER_FRAME {
            let Some((from, data)) = self.transport.recv() else {
                break;
            };
            if from != self.server {
                continue;
            }
            self.record(false, now, &data);
            self.stats.datagrams_in += 1;
            self.stats.bytes_in += data.len() as u64;
            self.stats.largest_datagram = self.stats.largest_datagram.max(data.len());
            self.stats.last_datagram = data.len();
            self.handle_datagram(&data, now);
            self.run_prediction(now, Pass::Packet);
        }
        self.read_fragments(now);

        while self.frame_times.front().is_some_and(|&t| t <= now - 1.0) {
            self.frame_times.pop_front();
        }
        self.stats.frames_in_last_second = self.frame_times.len() as u32;
        // `CL_ReadPackets` (hw.dll `0x101a4d50`).
        if matches!(self.state, ConnState::Signon | ConnState::InGame)
            && now - self.last_received > f64::from(self.cvars.float("cl_timeout"))
        {
            self.disconnect_with(SERVER_TIMEOUT_REASON.to_string());
        }
        self.poll_http_downloads(now);
    }

    /// `CL_CheckForResend` (hw.dll `0x101a14c0`). A server that has given its challenge but no
    /// connection is asked for a challenge again.
    fn ask_server(&mut self, now: f64) {
        let due = |sent: Option<f64>, after: f64| sent.is_none_or(|t| now - t >= after);
        match self.cfg.asking {
            Asking::Always if !due(self.handshake_sent_at, HANDSHAKE_RESEND) => return,
            Asking::Always => {}
            Asking::FourTimes => {
                let after = self.cvars.float("cl_resend").clamp(1.5, 20.0);
                if due(self.asked_at, f64::from(after)) {
                    if self.tries == MAX_TRIES {
                        self.state = ConnState::Rejected(NO_ANSWER_REASON.to_string());
                        return;
                    }
                    self.tries += 1;
                    if self.tries > 1 {
                        self.print(format!("Retrying {}...", self.server));
                    }
                    self.asked_at = Some(now);
                    self.state = ConnState::AwaitChallenge;
                } else if self.handshake_sent_at.is_some() {
                    return;
                }
            }
        }
        let packet = if self.state == ConnState::AwaitChallenge {
            encode_getchallenge(true)
        } else {
            encode_connect_48(
                self.challenge,
                &default_cs16_protinfo(&self.cfg.cdkey_md5_hex),
                &self.connect_userinfo(),
                &lan_steam_auth_ticket(self.cfg.steam_id),
            )
        };
        self.send(&packet, now);
        self.handshake_sent_at = Some(now);
    }

    /// How often the server was asked for this connection ([`Asking::FourTimes`]).
    pub fn tries(&self) -> u8 {
        self.tries
    }

    /// The server has had a `connect` packet: its answer may come after the next question.
    fn wants_in(&self) -> bool {
        self.state == ConnState::AwaitConnection
            || self.state == ConnState::AwaitChallenge && self.challenge != 0
    }

    /// Sends what is due in the current state.
    fn send_due(&mut self, now: f64) {
        match self.state {
            ConnState::AwaitChallenge | ConnState::AwaitConnection => self.ask_server(now),
            ConnState::Signon | ConnState::InGame => {
                if self.state == ConnState::Signon {
                    if self
                        .download_started
                        .is_some_and(|t| self.awaiting_resources && now - t > DOWNLOAD_TIMEOUT)
                    {
                        self.disconnect_with(format!(
                            "downloads did not finish: next to nothing came for {DOWNLOAD_TIMEOUT} seconds"
                        ));
                        return;
                    }
                    let since = *self.signon_progress.get_or_insert(now);
                    if now - since > SIGNON_TIMEOUT {
                        self.disconnect_with(format!(
                            "signon timed out after {SIGNON_TIMEOUT} seconds without progress"
                        ));
                        return;
                    }
                }
                if self.state == ConnState::Signon && !self.resources_listed {
                    self.send_empty_packet(now);
                } else {
                    self.send_commands(now);
                }
            }
            ConnState::Idle
            | ConnState::Rejected(_)
            | ConnState::Redirect(_)
            | ConnState::Disconnected(_) => {}
        }
    }

    /// `cl.paused`: the server told this client (`svc_setpause`) that the game is paused.
    pub fn server_paused(&self) -> bool {
        self.frames.paused
    }

    /// The server's `sv_cheats`, once it said (`svc_sendextrainfo`).
    pub fn server_cheats(&self) -> Option<bool> {
        self.frames.server_cheats
    }

    /// The prediction's part of a [`Pass`].
    fn run_prediction(&mut self, now: f64, pass: Pass) {
        self.with_predictor(now, pass != Pass::Packet, |predictor, inputs| match pass {
            Pass::Packet => predictor.packet(inputs),
            Pass::Move => predictor.update(inputs),
            Pass::Redo => predictor.redo(inputs),
        });
    }

    /// Hands the predictor what it needs, the places of the other `players` too when it moves
    /// among them, and takes what came of it.
    fn with_predictor(
        &mut self,
        now: f64,
        players: bool,
        run: impl FnOnce(&mut Predictor, &PredictInputs<'_>) -> Option<f32>,
    ) {
        if self.state != ConnState::InGame {
            return;
        }
        let Some(chan) = self.chan.as_ref() else {
            return;
        };
        let (ack, outgoing) = (chan.incoming_acknowledged, chan.outgoing_sequence);
        self.predict.apply_cvars(&self.cvars);
        self.predict.set_paused(self.frames.paused);
        self.predict.set_zoom(f32::from(self.fx.hud.fov));
        self.predict.log_calls(self.recorder.is_some());
        let poses = if players {
            predict::player_poses(&mut self.frames)
        } else {
            Vec::new()
        };
        let movevars = self
            .movevars
            .as_ref()
            .map(predict::movevars_from_msg)
            .unwrap_or_default();
        let frames = &self.frames;
        let inputs = PredictInputs {
            now,
            incoming_acknowledged: ack,
            outgoing_sequence: outgoing,
            frame: if frames.valid_sequence != 0 {
                frames.current_frame()
            } else {
                None
            },
            playernum: frames.entities.playernum,
            max_clients: frames.entities.max_clients,
            precache: &self.precache,
            movevars,
            max_velocity: frames.entities.max_velocity,
            poses: &poses,
            entities: Some(&frames.entities),
            remote_is_local: frames.settings.remote_is_local,
            intermission: false,
        };
        let checked = run(&mut self.predict, &inputs);
        // `CL_CheckPredictionError` (hw.dll `0x101ab510`).
        if let Some(error) = checked.filter(|e| *e > SHOWN_ERROR)
            && self.cvars.float("cl_showerror") != 0.0
        {
            self.error_lines += 1;
            let slot = (self.error_lines & 3) + 10;
            self.notify(slot, format!("pred. error {error:.3} units"), 4.0, [1.0; 3]);
        }
        if self.predict.take_smoothtime_reset() {
            self.correct_cvar("cl_smoothtime", "0.1");
        }
        if self.predict.cl_lw && self.predict.prediction().predicted {
            self.fx_local.weapon_state = self.predict.predicted_weapon_state();
            self.fx_local.holding_shield = self.predict.predicted_holding_shield();
        }
        let local_ent = self
            .server_info
            .as_ref()
            .map_or(0, |i| i32::from(i.player_slot) + 1);
        self.record_predicted_calls(local_ent);
        for mut ev in self.predict.take_weapon_events() {
            if let Some(idx) = self.precache.event_index(ev.event_name) {
                if ev.args.entindex == 0 {
                    ev.args.entindex = local_ent;
                }
                self.fx.events.push_local(idx, ev.args);
            }
        }
    }

    /// Writes what the prediction asked of the engine into the demo.
    fn record_predicted_calls(&mut self, local_ent: i32) {
        let calls = self.predict.take_calls();
        let Some(rec) = self.recorder.as_mut() else {
            return;
        };
        for call in calls {
            match call {
                PredictedCall::Sound(sound) => rec.record_sound(self.now, &sound),
                PredictedCall::Anim(anim) => rec.record_weapon_anim(self.now, anim.seq, anim.body),
                PredictedCall::Event {
                    event,
                    velocity,
                    ducking,
                } => {
                    let Some(index) = self.precache.event_index(event.event_name) else {
                        continue;
                    };
                    let args = event.args;
                    // hw.dll `0x10196260`; every weapon of the client DLL passes `FEV_NOTHOST`.
                    let event = DemoEvent {
                        flags: fev::NOTHOST as i32,
                        index: i32::from(index),
                        delay: 0.0,
                        args: DemoEventArgs {
                            flags: 0,
                            entity_index: local_ent,
                            origin: args.origin,
                            angles: args.angles,
                            velocity,
                            ducking: i32::from(ducking),
                            fparam1: args.fparam1,
                            fparam2: args.fparam2,
                            iparam1: args.iparam1,
                            iparam2: args.iparam2,
                            bparam1: args.bparam1,
                            bparam2: args.bparam2,
                        },
                    };
                    rec.record_event(self.now, event);
                }
            }
        }
    }

    /// `CL_Move` (hw.dll `0x101a3a40`). Every command takes the next number of the channel's
    /// outgoing sequence, whether a packet carries it or not; a packet goes out when the
    /// `cl_cmdrate` interval is over and the channel is clear, or in every frame to the server
    /// of this process (`host_limitlocal 0`) and in a game for one player. It brings all the
    /// commands numbered since the previous packet. Without a command there is only the
    /// repeated one that keeps the channel alive, always at `cl_cmdrate`.
    fn send_commands(&mut self, now: f64) {
        self.check_update_cvars();
        let in_process = matches!(self.server, PeerAddr::Loopback(_))
            && self.cvars.float("host_limitlocal") == 0.0;
        let due = now >= self.next_send_at && (in_process || now > self.cleartime);
        if !self.can_move() || self.cmd_queue.is_empty() {
            if due {
                self.send_netchan_packet(now);
                self.next_send_at = now + self.command_interval();
            }
            return;
        }
        while self.cmd_queue.len() > 1 {
            self.number_command();
            self.choke_command(now);
        }
        // A frame too short for a millisecond makes a command that is not worth a packet.
        let empty = self.state == ConnState::InGame && self.cmd_queue[0].msec == 0;
        let every_frame = in_process || self.frames.entities.max_clients == 1;
        if !empty && (due || every_frame) {
            self.send_netchan_packet(now);
            self.next_send_at = now + self.command_interval();
        } else {
            self.number_command();
            self.choke_command(now);
        }
    }

    /// Corrects `cl_updaterate` and `ex_interp` out of their limits, with a console line (hw.dll
    /// `0x101a3a40`).
    fn check_update_cvars(&mut self) {
        let rate = self.cvars.float("cl_updaterate");
        if rate < MIN_UPDATERATE {
            self.refuse_cvar(
                "cl_updaterate",
                format!("cl_updaterate minimum is {MIN_UPDATERATE:.6}, resetting to default (20)"),
                "20",
            );
        } else if rate > MAX_UPDATERATE {
            self.refuse_cvar(
                "cl_updaterate",
                format!("cl_updaterate maximum is {MAX_UPDATERATE:.6}, resetting to maximum (102)"),
                "102",
            );
        } else {
            self.refused.remove("cl_updaterate");
        }
        let bounds = interp_bounds(
            self.cvars.float("cl_updaterate"),
            self.frames.settings.spectator_or_hltv,
        );
        if let Some(ms) = interp_refused(self.cvars.float("ex_interp"), bounds) {
            let way = if ms == bounds.0 { "up" } else { "down" };
            self.refuse_cvar(
                "ex_interp",
                format!("ex_interp forced {way} to {ms} msec"),
                &format!("{:.6}", ms as f32 / 1000.0),
            );
        } else {
            self.refused.remove("ex_interp");
        }
    }

    /// Prints `line` and sets the cvar to `value`. A shell that puts the refused value back in
    /// every frame is told once.
    fn refuse_cvar(&mut self, name: &'static str, line: String, value: &str) {
        let refused = self.cvars.find(name).map(|c| c.value.clone());
        if self.refused.get(name) != refused.as_ref() {
            self.print(line);
            self.refused.insert(name, refused.unwrap_or_default());
        }
        self.correct_cvar(name, value);
    }

    fn correct_cvar(&mut self, name: &'static str, value: &str) {
        self.set_cvar(name, value);
        self.cvar_resets.retain(|(n, _)| *n != name);
        self.cvar_resets.push((name, value.to_string()));
    }

    /// The cvars this client corrected since the last call, with their new values: the shell
    /// that owns the cvars takes them over.
    pub fn take_cvar_resets(&mut self) -> Vec<(&'static str, String)> {
        std::mem::take(&mut self.cvar_resets)
    }

    /// Whether "WARNING:  Connection Problem" ([`CONNECTION_PROBLEM_TEXT`]) is to be shown: the
    /// server has been silent for over 15 s.
    pub fn connection_problem(&self) -> bool {
        self.state == ConnState::InGame
            && self
                .notify_lines()
                .any(|(_, l)| l.text == CONNECTION_PROBLEM_TEXT)
    }

    /// The lines at the top right of the screen now, by slot: slot `n` is `n` lines down.
    pub fn notify_lines(&self) -> impl Iterator<Item = (usize, &NotifyLine)> {
        self.notify
            .iter()
            .filter(|(_, l)| l.until > self.now)
            .map(|(&slot, l)| (slot, l))
    }

    /// `Con_NXPrintf` (hw.dll `0x101bbfa0`).
    fn notify(&mut self, slot: usize, text: String, seconds: f64, color: [f32; 3]) {
        if slot < NOTIFY_SLOTS {
            let until = self.now + seconds;
            self.notify.insert(slot, NotifyLine { text, color, until });
        }
    }

    /// Whether a packet can carry a `clc_move`: the server described `usercmd_t`.
    fn can_move(&self) -> bool {
        !self.moves_suppressed && self.ctx.deltas.get("usercmd_t").is_some()
    }

    /// Stores the oldest queued command as `commands[outgoing_sequence]`.
    fn number_command(&mut self) {
        let Some(sequence) = self.chan.as_ref().map(|c| c.outgoing_sequence) else {
            return;
        };
        if let Some(cmd) = self.cmd_queue.pop_front() {
            self.predict.packet_sent(sequence, 1, None);
            self.last_cmd = cmd.clone();
            self.remember_command(sequence, cmd);
        }
    }

    fn remember_command(&mut self, sequence: u32, cmd: GoldSrcUserCmd) {
        if self.history.len() >= CMD_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back((sequence, cmd));
    }

    /// The numbered command goes out with a later packet: its sequence is used up all the same.
    fn choke_command(&mut self, now: f64) {
        let Some(chan) = self.chan.as_mut() else {
            return;
        };
        let sequence = chan.outgoing_sequence;
        chan.outgoing_sequence = sequence.wrapping_add(1);
        self.net_graph.command_made(sequence, now, None);
    }

    /// `cl_cmdbackup` as `CL_Move` reads it: truncated, 0..=8.
    fn command_backups(&self) -> usize {
        (self.cvars.float("cl_cmdbackup") as usize).min(MAX_CMDBACKUP)
    }

    /// Seconds between two netchan packets: `1 / cl_cmdrate`, with a cvar under 10 raised to it
    /// and written back (hw.dll `0x101a3a40`; there is no upper limit).
    fn command_interval(&mut self) -> f64 {
        let rate = self.cvars.float("cl_cmdrate");
        if rate < MIN_CMDRATE {
            self.correct_cvar("cl_cmdrate", "10");
        }
        1.0 / f64::from(self.cvars.float("cl_cmdrate"))
    }

    /// Sets a userinfo key sent in the `connect` packet in place of the default (call before
    /// [`connect`](Self::connect)), e.g. `_vgui_menus` `0` for a client that wants text menus.
    pub fn set_userinfo(&mut self, key: &str, value: &str) {
        self.set_info(key, value);
    }

    /// Updates a userinfo key (`_ah`, `_pw`, `_vgui_menus`, `name`, ...) locally and, if already
    /// connected and the value actually changed, notifies the server once with
    /// `setinfo "<key>" "<value>"` (`Setinfo_f`). Idempotent when called again with the same value
    /// so `execute_local("setinfo ...")` + `take_dirty_userinfo()` never double-send.
    pub fn set_userinfo_live(&mut self, key: &str, value: &str) {
        if key.is_empty()
            || key.starts_with('*')
            || key.contains(['\\', '"'])
            || value.contains(['\\', '"'])
        {
            return;
        }
        if let Some(var) = self.cvars.find(key)
            && var.flags & CVAR_USERINFO != 0
        {
            let name = var.name.clone();
            self.set_cvar(&name, value);
            return;
        }
        let changed = self.userinfo.get(key).unwrap_or("") != value;
        self.set_info(key, value);
        if changed && self.chan.is_some() {
            self.send_stringcmd(&format!("setinfo \"{key}\" \"{value}\"\n"));
        }
    }

    pub fn queue_cmd(&mut self, cmd: GoldSrcUserCmd) {
        // The prediction runs the command before it is sent.
        self.predict.push_cmd(cmd.clone());
        if self.cmd_queue.len() >= crate::predict::MAX_PENDING_CMDS {
            self.cmd_queue.pop_front();
        }
        self.cmd_queue.push_back(cmd);
    }

    /// Queues a reliable string command. Ignored before the server accepted the connection
    /// (there is no channel to carry it yet). `autobuy` and `rebuy` are commands of the client and
    /// go out as what they stand for ([`quick_buy`](crate::quick_buy)).
    pub fn send_stringcmd(&mut self, cmd: &str) {
        let quick_buy = quick_buy::command(cmd, &mut self.fx.hud, self.files.as_ref());
        let cmd = match &quick_buy {
            QuickBuy::Other => cmd,
            QuickBuy::Send(command) => command,
            QuickBuy::NoList => return,
        };
        let mut w = MsgWriter::new();
        write_clc_stringcmd(&mut w, cmd);
        self.queue_reliable(&w.into_bytes());
    }

    /// `CL_SendVoice` (hw.dll `0x101d24f0`): a `clc_voicedata` for the next packet, dropped when
    /// [`MAX_CLIENT_DATAGRAM`] has no room for it.
    pub fn send_voice_data(&mut self, data: &[u8]) {
        if self.chan.is_none() || data.is_empty() || data.len() > MAX_VOICE_DATA {
            return;
        }
        if data.len() + self.datagram.len() + 3 < MAX_CLIENT_DATAGRAM {
            let mut w = MsgWriter::new();
            write_clc_voicedata(&mut w, data);
            self.datagram.extend_from_slice(&w.into_bytes());
            self.voice_queued = true;
        }
    }

    /// Voice still waits for a packet. The original asks for the recorded voice once per packet,
    /// so the shell holds newer frames back until this is over.
    pub fn voice_queued(&self) -> bool {
        self.voice_queued
    }

    /// Queues an unreliable string command (`pfnServerCmdUnreliable`).
    pub fn send_stringcmd_unreliable(&mut self, cmd: &str) {
        let mut w = MsgWriter::new();
        write_clc_stringcmd(&mut w, cmd);
        let bytes = w.into_bytes();
        if self.chan.is_some() && self.datagram.len() + bytes.len() <= MAX_CLIENT_DATAGRAM {
            self.datagram.extend_from_slice(&bytes);
        }
    }

    /// The players the user muted, one bit per slot. The server hears of it within a second
    /// ([`sync_voice_state`](Self::sync_voice_state)).
    pub fn set_voice_bans(&mut self, mask: u32) {
        self.voice.local_bans = mask;
    }

    /// The user has just muted or unmuted a player: tells the server now.
    pub fn voice_bans_changed(&mut self, mask: u32) {
        self.voice.local_bans = mask;
        if self.state == ConnState::InGame {
            self.sync_voice_state(false);
        }
    }

    /// `CVoiceStatus::UpdateServerState` (client.dll `0x1006e590`): tells the game what it has
    /// wrong about `voice_modenable` and the muted players, or both in any case when `forced`.
    fn sync_voice_state(&mut self, forced: bool) {
        let enabled = i32::from(self.cvars.float("voice_modenable") != 0.0);
        if forced || self.voice.mod_enable != Some(enabled) {
            self.voice.mod_enable = Some(enabled);
            self.send_stringcmd(&format!("VModEnable {enabled}"));
        }
        let present = self
            .userinfos
            .iter()
            .filter(|(_, info)| !info.is_empty())
            .filter_map(|(&slot, _)| 1u32.checked_shl(u32::from(slot)))
            .fold(0, |mask, bit| mask | bit);
        let bans = self.voice.local_bans & present;
        if forced || self.voice.server_bans & present != bans {
            self.send_stringcmd_unreliable(&format!("vban {bans:x}"));
        }
        self.voice.checked_at = self.now;
    }

    fn queue_reliable(&mut self, bytes: &[u8]) {
        let piece_size = self.piece_size();
        let Some(chan) = self.chan.as_mut() else {
            return;
        };
        chan.fragment_size = piece_size;
        if chan.pending_reliable_bytes() + bytes.len() > MAX_RELIABLE_BACKLOG {
            self.disconnect_with("reliable message queue overflow".to_string());
            return;
        }
        chan.write_reliable(bytes);
    }

    /// Ends the connection with `reason` unless it already ended. Every way out of the engine
    /// (`disconnect`, `Host_Error`, `Host_EndGame`) goes through `CL_Disconnect`, so the server
    /// is told in all of them.
    fn disconnect_with(&mut self, reason: String) {
        if !self.state.is_terminal() {
            self.end_recording();
            self.send_dropclient();
            self.state = ConnState::Disconnected(reason);
        }
    }

    /// The goodbye of `CL_Disconnect` (hw.dll `0x101a2a50`): `dropclient` as the unreliable
    /// part of three packets, sent at once because no later pump may come. Without it the
    /// server keeps the player until it times out.
    fn send_dropclient(&mut self) {
        if !matches!(self.state, ConnState::Signon | ConnState::InGame) {
            return;
        }
        let mut w = MsgWriter::new();
        write_clc_stringcmd(&mut w, "dropclient\n");
        let message = w.into_bytes();
        for _ in 0..3 {
            let Some(chan) = self.chan.as_mut() else {
                return;
            };
            let packet = chan.build_packet(&message);
            self.send(&packet, self.now);
        }
        self.chan = None;
    }

    // ---- cvars and console -------------------------------------------------------------

    pub fn cvars(&self) -> &ClientCvars {
        &self.cvars
    }

    /// Sets a cvar as the local user (`Cvar_DirectSet`, hw.dll `0x101bdb80`). A userinfo cvar
    /// is set in the userinfo, which moves it to the end even when its value is the same; once
    /// connected, the server is told of a changed value with `setinfo "<key>" "<value>"`.
    pub fn set_cvar(&mut self, name: &str, value: &str) {
        let Some(var) = self.cvars.find(name) else {
            return;
        };
        let changed = var.value != value;
        if !changed && var.flags & CVAR_USERINFO == 0 {
            return;
        }
        let _ = self.cvars.set(name, value);
        // Keep `cl_allow_download`/`cl_allowdownload` and `cl_allow_upload`/`cl_allowupload` mirrored.
        if name.eq_ignore_ascii_case("cl_allow_download") {
            let _ = self.cvars.set("cl_allowdownload", value);
        } else if name.eq_ignore_ascii_case("cl_allowdownload") {
            let _ = self.cvars.set("cl_allow_download", value);
        } else if name.eq_ignore_ascii_case("cl_allow_upload") {
            let _ = self.cvars.set("cl_allowupload", value);
        } else if name.eq_ignore_ascii_case("cl_allowupload") {
            let _ = self.cvars.set("cl_allow_upload", value);
        }
        // Task 4 hook: ex_interp / cl_nointerp / cl_updaterate may have changed.
        self.frames.apply_cvars(&self.cvars);
        let Some(var) = self.cvars.find(name) else {
            return;
        };
        if var.flags & CVAR_USERINFO != 0 {
            let key = var.name.clone();
            self.set_info(&key, value);
            if changed && self.chan.is_some() {
                self.send_stringcmd(&format!("setinfo \"{key}\" \"{value}\"\n"));
            }
        }
    }

    /// `CL_FullUpdate_f`: resets delta sequence so the next outgoing packet requests an
    /// uncompressed snapshot, and notifies the server with `fullupdate`.
    pub fn request_full_update(&mut self) {
        self.last_entity_seq = None;
        self.forced_delta_seq = None;
        self.frames.reset();
        if self.chan.is_some() {
            self.send_stringcmd("fullupdate");
        }
    }

    /// `delta_stats`: how often each field came and went.
    pub fn delta_stats_summary(&self) -> String {
        crate::console_dumps::delta_stats(Some(&self.ctx.deltas))
    }

    /// `delta_clear`: starts those counts again.
    pub fn delta_clear(&mut self) {
        crate::console_dumps::clear_delta_stats(&self.ctx.deltas);
    }

    pub fn userinfo(&self) -> &InfoString {
        &self.userinfo
    }

    pub fn commands(&self) -> &CommandRegistry {
        &self.commands
    }

    /// Registers a command the shell handles; it runs as [`ConsoleCommand`] in
    /// [`take_shell_commands`](Self::take_shell_commands).
    pub fn register_command(&mut self, name: &str, flags: u32) {
        self.commands.register(name, flags);
    }

    /// Replaces the alias table (`alias name body`) the command buffer resolves names against.
    /// Bodies are command text (`"echo hi\n"`); names are case-insensitive.
    pub fn set_aliases<'a>(&mut self, aliases: impl IntoIterator<Item = (&'a str, &'a str)>) {
        self.aliases = aliases
            .into_iter()
            .map(|(n, b)| (n.to_ascii_lowercase(), b.to_string()))
            .collect();
    }

    /// Runs a console line typed by the local user: no filtering.
    pub fn execute_local(&mut self, line: &str) {
        for line in split_lines(line) {
            self.cbuf.push_back((line, 0));
        }
        self.run_cbuf();
    }

    /// Runs the next command the server sent, at the start of a frame. A shell calls this before
    /// it makes the user command, which has to see the effect; else the frame does it itself.
    pub fn run_server_command(&mut self) {
        if !std::mem::replace(&mut self.sent_ran, true) {
            self.run_sent();
        }
    }

    /// Commands the connection does not run itself, in arrival order.
    pub fn take_shell_commands(&mut self) -> Vec<ConsoleCommand> {
        self.shell_commands.drain(..).collect()
    }

    /// Drains allowed `(cvar, value)` assignments originating from `svc_stufftext` so the host
    /// shell can mirror them into `CVarRegistry::set_from_stufftext`.
    pub fn take_stuffed_cvars(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.stuffed_cvars)
    }

    /// The console output (`Con_Printf`) of the connection: server prints, `echo`, refusals.
    pub fn console_log(&self) -> &VecDeque<String> {
        &self.console
    }

    /// Drains new console lines since the last call without losing prints once `console_log`
    /// reaches capacity.
    pub fn take_console_lines(&mut self) -> Vec<String> {
        self.pending_console.drain(..).collect()
    }

    /// Server-forced view angle updates (`svc_setangle`, `svc_addangle`) since the last call.
    pub fn take_view_angle_updates(&mut self) -> Vec<ViewAngleUpdate> {
        std::mem::take(&mut self.view_angle_updates)
    }

    /// Text of `svc_print`: the console starts a line only at a newline, so the pieces a server
    /// sends one by one (a `status` row) make one line.
    fn print_piece(&mut self, text: &str) {
        self.print_line.push_str(text);
        while let Some(end) = self.print_line.find('\n') {
            let line: String = self.print_line.drain(..=end).collect();
            self.print(&line[..end]);
        }
    }

    /// What is left of a line when the server's message ends.
    fn end_print_line(&mut self) {
        if !self.print_line.is_empty() {
            let line = std::mem::take(&mut self.print_line);
            self.print(line);
        }
    }

    /// The resets of the spectator HUD (`CHudSpectator::Reset`, client.dll `0x10057ca0`) since the
    /// last call: one for every `ResetHUD` and one for every `InitHUD`, each with the observer
    /// mode it found (`g_iUser1`). The client then asks the server for the mode it remembers.
    pub fn take_spectator_resets(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.spectator_resets)
    }

    /// Nobody may listen (a probe), so the list ends somewhere.
    fn note_spectator_reset(&mut self, mode: i32) {
        if self.spectator_resets.len() < 64 {
            self.spectator_resets.push(mode);
        }
    }

    fn print(&mut self, line: impl Into<String>) {
        let text = line.into();
        if self.console.len() >= CONSOLE_LOG_CAPACITY {
            self.console.pop_front();
        }
        self.console.push_back(text.clone());
        if self.pending_console.len() >= PENDING_CONSOLE_CAPACITY {
            self.pending_console.pop_front();
        }
        self.pending_console.push_back(text);
    }

    /// `svc_stufftext` (`sub_101AA3E0`): `allow_autoaim` / `allow_shaders` set their cvar, any
    /// other text must pass [`stufftext_allowed`] or is refused with `Server tried to send
    /// invalid command`; allowed text waits for its turn in [`FilteredCommands`].
    fn stufftext(&mut self, text: &str) {
        if self.cvars.float("cl_trace_stufftext") > 0.0 {
            self.print(format!("Stufftext: {}", text.trim_end_matches('\n')));
        }
        if let Some(first) = split_lines(text).first().and_then(|l| tokenize(l))
            && (first.name.eq_ignore_ascii_case("allow_autoaim")
                || first.name.eq_ignore_ascii_case("allow_shaders"))
        {
            if let Some(arg) = first.args.first() {
                let value = if arg.starts_with('0') { "0" } else { "1" };
                let name = first.name.to_ascii_lowercase();
                self.cvars.register(&name, value, 0);
            }
            return;
        }
        let filter = self.cvars.float("cl_filterstuffcmd");
        if !stufftext_allowed(text, filter) {
            self.print(format!("Server tried to send invalid command:\"{text}\""));
            return;
        }
        if !self.sent.add(text) {
            self.print("Cbuf_AddTextToBuffer: overflow");
        }
    }

    /// `Cbuf_Execute`: runs what the user typed until it is empty or a `wait` defers the rest.
    fn run_cbuf(&mut self) {
        while !self.cbuf_wait {
            let Some((line, depth)) = self.cbuf.pop_front() else {
                break;
            };
            self.execute_line(&line, true, depth);
        }
    }

    /// The other half of `Cbuf_Execute` (hw.dll `0x101b4cf0`): one command of the server's.
    fn run_sent(&mut self) {
        if let Some(line) = self.sent.next_command() {
            self.execute_line(&line, false, 0);
        }
    }

    /// `Cmd_ExecuteString` (retail `hw.dll:0x101b5f54..0x101b5fc6`): command (`cmd_functions`,
    /// including `wait`), then alias (`cmd_alias`), then cvar (`Cvar_Command`), then the server.
    fn execute_line(&mut self, line: &str, privileged: bool, depth: u8) {
        let Some(cmd) = tokenize(line) else {
            return;
        };
        let filter = self.cvars.float("cl_filterstuffcmd") > 0.0;
        if cmd.name.eq_ignore_ascii_case("wait") {
            // A server's text waits after every command anyway.
            self.cbuf_wait |= privileged;
            return;
        }
        if self.commands.flags(&cmd.name).is_some() {
            if privileged || self.commands.stufftext_may_run(&cmd.name, filter) {
                let recorded = cs_cvar::client_dll_command(&cmd.name);
                self.run_command(cmd);
                if let Some(name) = recorded {
                    self.note_client_command(name);
                }
            } else {
                self.print(format!("Could not execute privileged command {}", cmd.name));
            }
            return;
        }
        if let Some(body) = self.aliases.get(&cmd.name.to_ascii_lowercase()).cloned() {
            if !privileged {
                if !self
                    .sent
                    .insert(&format!("{}\n", body.trim_end_matches('\n')))
                {
                    self.print("Cbuf_InsertText: overflow");
                }
                return;
            }
            // `Cbuf_InsertText`: the body runs before whatever followed the alias. The depth
            // cap only stops an alias that expands to itself from growing the buffer forever.
            if depth >= MAX_ALIAS_DEPTH {
                self.print(format!("Alias \"{}\" nests too deeply", cmd.name));
                return;
            }
            for l in split_lines(&body).into_iter().rev() {
                self.cbuf.push_front((l, depth + 1));
            }
            return;
        }
        if let Some(cvar) = self.cvars.find(&cmd.name).cloned() {
            if cmd.args.is_empty() {
                self.print(format!("\"{}\" is \"{}\"", cvar.name, cvar.value));
            } else if privileged || self.cvars.stufftext_may_set(&cvar) {
                self.set_cvar(&cvar.name, &cmd.args[0]);
                if !privileged && self.stuffed_cvars.len() < MAX_SHELL_COMMANDS {
                    self.stuffed_cvars.push((cvar.name, cmd.args[0].clone()));
                }
            } else {
                self.print(format!("{} is a privileged variable", cvar.name));
            }
            return;
        }
        // Engine/client CVars outside `ClientCvars` (e.g. `gl_*`, `m_*`, `r_*`, `hud_*` when
        // expanded from an alias): refuse privileged/filtered assignments instead of forwarding.
        if !privileged
            && !cmd.args.is_empty()
            && crate::cvars::is_engine_cvar_privileged_for_stufftext(&cmd.name, filter)
        {
            self.print(format!(
                "{} is a privileged variable",
                cmd.name.to_ascii_lowercase()
            ));
            return;
        }
        // `Cmd_ForwardToServer`: the game DLL parses what the engine does not know.
        if self.chan.is_some()
            && !self.state.is_terminal()
            && (privileged || self.cfg.forward_stufftext)
        {
            self.send_stringcmd(&cmd.forward_text());
        } else {
            self.print(format!("Unknown command \"{}\"", cmd.name));
        }
    }

    fn run_command(&mut self, cmd: ConsoleCommand) {
        match cmd.name.to_ascii_lowercase().as_str() {
            "reconnect" => {
                if matches!(self.state, ConnState::Signon | ConnState::InGame) {
                    self.state = ConnState::Signon;
                    self.forget_map();
                    self.send_stringcmd("new");
                }
            }
            "retry" => self.retry(),
            "disconnect" => {
                self.disconnect_with("disconnected".to_string());
            }
            "echo" => self.print(cmd.args.join(" ")),
            "cmd" => {
                if self.chan.is_some() {
                    self.send_stringcmd(&cmd.forward_text());
                }
            }
            "fullserverinfo" => match cmd.args.as_slice() {
                [info] => self.full_server_info = info.clone(),
                _ => self.print("usage: fullserverinfo <complete info string>"),
            },
            "setinfo" | "userinfo" => self.setinfo(&cmd),
            "upload" => self.upload_custom_decal(),
            _ => {
                if self.shell_commands.len() >= MAX_SHELL_COMMANDS {
                    self.disconnect_with(
                        "console command flood: the shell does not take them".to_string(),
                    );
                } else {
                    self.shell_commands.push_back(cmd);
                }
            }
        }
    }

    /// Sends the custom decal, as `upload` does.
    pub fn upload_custom_decal(&mut self) {
        let piece_size = self.piece_size();
        if self.cvars.float("cl_allowupload") > 0.0
            && let Some((bytes, md5)) = &self.custom_spray
            && let Some(chan) = self.chan.as_mut()
        {
            let name = format!("!MD5{}", md5_digest_hex(md5));
            let packed = cs_proto48::compress::compress_bz2(bytes, bytes.len());
            chan.fragment_size = piece_size;
            let _ = chan.create_file_fragments(&name, bytes, packed.as_deref());
        }
    }

    /// The `fullserverinfo` typed at the console.
    pub fn set_full_server_info(&mut self, info: &str) {
        self.full_server_info = info.to_string();
    }

    /// `CL_SetInfo_f`.
    fn setinfo(&mut self, cmd: &ConsoleCommand) {
        match cmd.args.as_slice() {
            [] => {
                let text = self.userinfo.to_wire_string();
                self.print(format!("User info settings: {text}"));
            }
            [key, value] => {
                // `set_userinfo_live` routes `CVAR_USERINFO` CVars through `set_cvar` and
                // deduplicates live `setinfo` wire emission on unchanged keys.
                self.set_userinfo_live(key, value);
            }
            _ => self.print("Usage: setinfo [ <key> <value> ]"),
        }
    }

    /// What `svc_sendcvarvalue` / `svc_sendcvarvalue2` are answered with
    /// (`CL_ParseCvarValue` / `CL_ParseCvarValue2`, hw.dll `0x101aa830` / `0x101aa8f0`).
    ///
    /// Retail looks the name up in the engine-wide cvar list: names of 255 bytes or more and
    /// unknown names answer `"Bad CVAR request"`, `FCVAR_PRIVILEGED` (0x400) `"CVAR is
    /// privileged"`, `FCVAR_SERVER` (4) `"CVAR is server-only"`, `FCVAR_PROTECTED` (0x20)
    /// `"CVAR is protected"` (checked in that order), anything else the current string. The
    /// connection's own table answers first; every other engine/client.dll cvar the
    /// standard registry (`cs-cvar`) carries answers with its registration default.
    fn cvar_report(&self, name: &str) -> String {
        if name.len() >= 255 {
            return "Bad CVAR request".to_string();
        }
        if name.eq_ignore_ascii_case("sv_version") {
            // `"%s,%i,%i"` of version string, protocol 48 and the build number (`0x101d2e5e`).
            return format!("1.1.2.2/Stdio,48,{RETAIL_BUILD_NUMBER}");
        }
        if let Some(c) = self.cvars.find(name) {
            return if c.flags & CVAR_PRIVILEGED != 0 {
                "CVAR is privileged".to_string()
            } else if c.flags & CVAR_SERVER_ONLY != 0 {
                "CVAR is server-only".to_string()
            } else if c.flags & CVAR_PROTECTED != 0 {
                "CVAR is protected".to_string()
            } else {
                c.value.clone()
            };
        }
        crate::cvars::engine_cvar_report(name)
    }

    // ---- test hooks --------------------------------------------------------------------

    /// Overrides the sequence sent in `clc_delta`; `None` restores the last entity update's.
    pub fn force_delta_seq(&mut self, seq: Option<u8>) {
        self.forced_delta_seq = seq;
    }

    /// Test hook: while `true`, outgoing packets carry no `clc_delta`, which asks the server for
    /// full updates.
    pub fn suppress_delta(&mut self, suppress: bool) {
        self.delta_suppressed = suppress;
    }

    /// Test hook: while `true`, outgoing packets keep acknowledging the reliable message state
    /// of the moment the hook was set, so the server never sees later reliable messages
    /// acknowledged and keeps resending them. `None` before the server accepted the connection.
    pub fn withhold_reliable_ack(&mut self, withhold: bool) {
        self.withheld_reliable_ack = if withhold {
            self.chan.as_ref().map(|c| c.incoming_reliable_sequence)
        } else {
            None
        };
    }

    /// Test hook: flips the checksum byte of the next `n` outgoing `clc_move` messages, so the
    /// server cannot parse the packets that carry them.
    pub fn corrupt_next_moves(&mut self, n: u32) {
        self.corrupt_moves = n;
    }

    /// Test hook: while `suppressed`, outgoing packets carry no `clc_move` at all (by default
    /// every packet has one: the queued commands, or the last one again with `msec` 0), so the
    /// server runs no command of this client. Queued commands wait.
    pub fn suppress_moves(&mut self, suppressed: bool) {
        self.moves_suppressed = suppressed;
    }

    /// Test hook: sequence number the next netchan packet will carry; `None` before the server
    /// accepted the connection.
    pub fn outgoing_sequence(&self) -> Option<u32> {
        self.chan.as_ref().map(|c| c.outgoing_sequence)
    }

    /// Test hook: sequence number of the last netchan packet received from the server; `None`
    /// before the server accepted the connection.
    pub fn incoming_sequence(&self) -> Option<u32> {
        self.chan.as_ref().map(|c| c.incoming_sequence)
    }

    /// The message parser's state (baselines, frame history), for tests.
    pub fn parse_context(&self) -> &SvcParseContext {
        &self.ctx
    }

    /// Low byte of the netchan sequence of the last entity update, for tests.
    pub fn last_entity_seq(&self) -> Option<u8> {
        self.last_entity_seq
    }

    // ---- accessors ---------------------------------------------------------------------

    pub fn state(&self) -> &ConnState {
        &self.state
    }

    /// The last `svc_signonnum` the server sent (0 before any).
    pub fn signon_num(&self) -> u8 {
        self.signon_num
    }

    pub fn server_info(&self) -> Option<&ServerInfoMsg> {
        self.server_info.as_ref()
    }

    pub fn player_slot(&self) -> Option<u8> {
        self.server_info.as_ref().map(|info| info.player_slot)
    }

    pub fn entities(&self) -> &BTreeMap<u16, GoldSrcEntityState> {
        &self.entities
    }

    /// Where the player's own entity is and how it is turned (`spec_pos 2`).
    pub fn own_entity(&self) -> Option<(Vec3, Vec3)> {
        let own = u16::from(self.player_slot()?) + 1;
        self.entities.get(&own).map(|e| (e.origin, e.angles))
    }

    /// Task 4 hook: the frame ring, the entity store and the clock.
    pub fn frames(&self) -> &ClientFrames {
        &self.frames
    }

    /// Task 4 hook: advance the clock (`advance`) and list the visible entities (`emit`).
    pub fn frames_mut(&mut self) -> &mut ClientFrames {
        &mut self.frames
    }

    /// The movement prediction (`cl.simorg`, the error checks, the sounds).
    pub fn predictor(&self) -> &Predictor {
        &self.predict
    }

    pub fn predictor_mut(&mut self) -> &mut Predictor {
        &mut self.predict
    }

    /// Active `svc_setview` camera entity override (`None` when viewing the local player).
    pub fn view_entity(&self) -> Option<u16> {
        self.view_entity
    }

    /// Drains predicted viewmodel animations (`EV_WeaponAnimation`) emitted on first-time
    /// `cl_lw` prediction steps for consumption by the viewmodel renderer.
    pub fn drain_view_anims(&mut self) -> Vec<PredictedViewAnim> {
        self.predict.drain_view_anims()
    }

    /// Pending predicted viewmodel animations (`EV_WeaponAnimation`) awaiting drain.
    pub fn predicted_view_anims(&self) -> &[PredictedViewAnim] {
        self.predict.predicted_view_anims()
    }

    /// The map's collision hulls, which the prediction walks in (the shell loads the BSP and
    /// calls this after each map change: `forget_map` clears it, and without it the player is
    /// not predicted).
    pub fn set_world_collision(
        &mut self,
        world: Option<std::sync::Arc<cs_pm::collision::WorldCollision>>,
    ) {
        self.predict.set_world(world);
    }

    /// Spawn baselines received for the current map, decoded, by entity number.
    pub fn baselines(&self) -> BTreeMap<u16, GoldSrcEntityState> {
        let deltas = &self.ctx.deltas;
        let max_clients = self.ctx.max_clients;
        self.ctx
            .baselines
            .iter()
            .filter_map(|(&number, (ent_type, rec))| {
                let schema = deltas.get(entity_schema_name(number, *ent_type, max_clients))?;
                Some((
                    number,
                    GoldSrcEntityState::from_delta(number, *ent_type, rec, schema),
                ))
            })
            .collect()
    }

    pub fn client_data(&self) -> Option<&GoldSrcClientData> {
        self.client_data.as_ref()
    }

    /// The `weapon_data_t` list of the last `svc_clientdata` the server sent, as the client
    /// rebuilds it from the deltas, by weapon index; an index not listed is all zero.
    pub fn weapon_data(&self) -> BTreeMap<u8, GoldSrcWeaponData> {
        let Some(schema) = self.ctx.deltas.get("weapon_data_t") else {
            return BTreeMap::new();
        };
        self.weapon_records
            .iter()
            .map(|(&index, record)| (index, GoldSrcWeaponData::from_delta(record, schema)))
            .collect()
    }

    /// The server's view of every player's userinfo, by slot.
    pub fn userinfos(&self) -> &BTreeMap<u8, String> {
        &self.userinfos
    }

    /// The movement variables of the last `svc_newmovevars`.
    pub fn movevars(&self) -> Option<&MoveVarsMsg> {
        self.movevars.as_ref()
    }

    /// The server info string of the last `fullserverinfo`.
    pub fn full_server_info(&self) -> &str {
        &self.full_server_info
    }

    /// The events, temp entities, sounds and HUD state built from the svc stream.
    pub fn fx(&self) -> &ClientEffects {
        &self.fx
    }

    pub fn fx_mut(&mut self) -> &mut ClientEffects {
        &mut self.fx
    }

    /// Gives the effects the world they collide with and the models they animate with (the
    /// shell's map and model cache); the default is [`NoWorld`].
    pub fn set_fx_world(&mut self, world: Box<dyn FxWorld>) {
        self.fx_world = world;
    }

    /// The local player's current weapon state bits (`m_iWeaponState`), whether a shield is
    /// held, and `cl_righthand`: what the weapon events consult.
    pub fn set_fx_local(&mut self, weapon_state: i32, holding_shield: bool, right_hand: bool) {
        self.fx_local = FxLocal {
            weapon_state,
            holding_shield,
            right_hand,
        };
    }

    /// Runs what the engine runs right before a frame is drawn: fires the due events and steps
    /// the temp entities (`CL_FireEvents`, `CL_TempEntUpdate`), at client time `now`.
    /// The gravity is the server's (`movevars.gravity`), 800 before the movevars arrive.
    pub fn update_effects(&mut self, now: f64) -> Vec<FiredEvent> {
        let gravity = self.movevars.as_ref().map_or(800.0, |v| v.gravity);
        let env = fx_env(
            now,
            &self.precache,
            &self.entities,
            self.ctx.max_clients,
            self.server_info.as_ref().map(|i| i.player_slot),
            self.client_data.as_ref(),
            self.fx_world.as_ref(),
            self.fx_local,
            &self.cvars,
        );
        let fired = self.fx.update(&env, gravity);
        for ev in &fired {
            if matches!(ev.fx, EventFx::DecalReset) {
                self.view_entity = None;
            }
        }
        fired
    }

    pub fn precache(&self) -> &PrecacheTables {
        &self.precache
    }

    pub fn resources(&self) -> &ResourceManager {
        &self.resources
    }

    /// Replaces the file view used for the missing-file check, the consistency answer and the
    /// downloads (default: every file exists).
    pub fn set_files(&mut self, files: Box<dyn ResourceFiles>) {
        self.files = files;
    }

    /// Installs an HTTP FastDL client used when `sv_downloadurl` provides HTTP locations.
    pub fn set_http_fetcher(&mut self, fetcher: Box<dyn HttpFetcher>) {
        self.http_fetcher = Some(fetcher);
    }

    /// `httpstop`: stops every HTTP FastDL transfer (they fail and fall back to the server).
    pub fn http_stop(&mut self) {
        if let Some(f) = self.http_fetcher.as_mut() {
            f.stop_all();
        }
    }

    /// Whether a custom spray (`tempdecal.wad`) is set for upload.
    #[must_use]
    pub fn has_custom_spray(&self) -> bool {
        self.custom_spray.is_some()
    }

    /// Sets the client's `tempdecal.wad` payload for custom spray upload (`cl_allowupload`).
    pub fn set_custom_spray(&mut self, wad_bytes: Vec<u8>) -> Result<(), String> {
        if wad_bytes.len() < 12 || !wad_bytes.starts_with(b"WAD3") {
            return Err("custom spray must be a valid WAD3 decal file".into());
        }
        if wad_bytes.len() > 65536 {
            return Err("custom spray exceeds 65536 byte GoldSrc limit".into());
        }
        let md5 = md5_digest(&wad_bytes);
        self.custom_spray = Some((wad_bytes, md5));
        Ok(())
    }

    /// The map of the server (`maps/NAME.bsp`), once every file that had to be fetched for it is
    /// here: the map itself may be among them, or a wad with its textures. The original loads it
    /// at that point too (`CL_PrecacheResources`, hw.dll `0x101a44c0`).
    pub fn map_to_load(&self) -> Option<&str> {
        let waits = self.awaiting_resources && self.state == ConnState::Signon;
        self.precache.world_model().filter(|_| !waits)
    }

    /// Returns `(pending_downloads, active_filename)` for `scr_downloading` overlays.
    pub fn download_progress(&self) -> (usize, Option<String>) {
        self.resources.download_summary()
    }

    /// Forgets the logged messages, so a test can tell what arrives from now on.
    pub fn clear_messages(&mut self) {
        self.messages.clear();
    }

    /// The last 1024 messages received, oldest first, without `svc_nop`, `svc_time`,
    /// `svc_clientdata` and the entity updates that every frame carries. User messages are
    /// decoded. A map change does not clear it.
    pub fn messages(&self) -> &VecDeque<SvcMessage> {
        &self.messages
    }

    /// Opcode of every decoded server message in arrival order; a user message by its id.
    pub fn opcode_log(&self) -> &[u8] {
        &self.opcode_log
    }

    pub fn stats(&self) -> ConnStats {
        self.stats
    }

    pub fn net_graph(&self) -> &NetGraphTelemetry {
        &self.net_graph
    }

    pub fn server_addr(&self) -> PeerAddr {
        self.server
    }

    /// The transport the connection talks through.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Records every datagram exchanged with the server from now on.
    pub fn set_tap(&mut self, tap: Box<dyn DatagramTap>) {
        self.tap = Some(tap);
    }

    /// The error that stopped the recording, if writing failed.
    pub fn tap_error(&self) -> Option<&std::io::Error> {
        self.tap_error.as_ref()
    }

    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    /// Starts recording inbound `svc_*` frames to a Protocol 5 `.dem` (`HLDEMO`) buffer.
    pub fn start_recording(&mut self, game_dir: &str) {
        self.start_recording_with_track(game_dir, -1);
    }

    /// `record <name> <cd>`: like [`start_recording`](Self::start_recording), and the playback
    /// plays CD track `cd_track` along (-1 for none).
    pub fn start_recording_with_track(&mut self, game_dir: &str, cd_track: i32) {
        let (map_path, dir, map_crc) = match &self.server_info {
            Some(info) => (info.map_path.as_str(), info.game_dir.as_str(), info.map_crc),
            None => ("", game_dir, 0),
        };
        self.demo_commands.clear();
        if self.state == ConnState::InGame && !self.signon_spool.is_empty() {
            // `CL_Record_f`: LOADING = the spooled signon, Playback opens with DEMO_START, and
            // the next uncompressed entity update triggers `fullupdate` (`CL_ParsePacketEntities`).
            // The header names the map without its folder and ending.
            let map_name = map_path.rsplit('/').next().unwrap_or_default();
            let rec = DemoRecorder::from_spool(
                map_name.strip_suffix(".bsp").unwrap_or(map_name),
                dir,
                map_crc,
                48,
                cd_track,
                &mut self.signon_spool,
            );
            self.recorder = Some(rec);
            self.demo_starting = true;
            // No `clc_delta` is sent until the uncompressed update arrives, so the server keeps
            // sending uncompressed entity updates (see `send_netchan_packet`).
            self.record_fullupdate_pending = true;
            self.last_entity_seq = None;
            self.forced_delta_seq = None;
            return;
        }
        let mut rec = DemoRecorder::new(map_path, dir, map_crc, 48);
        if self.state == ConnState::InGame {
            rec.mark_signon_complete(0.0);
        }
        self.recorder = Some(rec);
    }

    /// Stops any active `.dem` recording and serializes it into valid `HLDEMO` v5 bytes.
    pub fn stop_recording(&mut self) -> Result<Option<Vec<u8>>, cs_proto48::bitbuf::ProtoError> {
        if let Some(rec) = self.recorder.as_mut() {
            rec.stop_in_next_frame();
        }
        self.finish_recording()
    }

    fn finish_recording(&mut self) -> Result<Option<Vec<u8>>, cs_proto48::bitbuf::ProtoError> {
        self.record_fullupdate_pending = false;
        self.flush_demo_commands();
        self.demo_starting = false;
        let Some(rec) = self.recorder.take() else {
            return Ok(self.finished_demo.take());
        };
        rec.finish().map(Some)
    }

    /// `CL_Disconnect` (hw.dll `0x101a2a50`) stops the recording. The shell gets the demo from
    /// [`stop_recording`](Self::stop_recording).
    fn end_recording(&mut self) {
        if self.recorder.is_some() {
            match self.finish_recording() {
                Ok(bytes) => self.finished_demo = bytes,
                Err(e) => self.print(format!("demo encode error: {e}")),
            }
        }
    }

    /// A command of the client DLL ran in the shell; the demo keeps its name at the start of the
    /// next frame.
    pub fn note_client_command(&mut self, name: String) {
        if self.recorder.is_some() {
            self.demo_commands.push(name);
        }
    }

    fn flush_demo_commands(&mut self) {
        for name in std::mem::take(&mut self.demo_commands) {
            if let Some(rec) = self.recorder.as_mut() {
                rec.record_console_command(self.now, &name);
            }
        }
    }

    /// `V_RenderView` (hw.dll `0x102318a0`) keeps the camera of every picture for the demo
    /// (`0x1019b9e0`), so a network frame tells of the picture before it: `ref_params` as
    /// `V_CalcRefdef` left it, the place of the gun, and the last command and movement variables.
    pub fn picture_drawn(&mut self, ref_params: DemoRefParams, gun: Vec3, viewmodel: i32) {
        let maxclients = self
            .server_info
            .as_ref()
            .map_or(0, |i| i32::from(i.max_clients));
        let playernum = self
            .server_info
            .as_ref()
            .map_or(0, |i| i32::from(i.player_slot));
        // client.dll `0x1005a390`: an observer whose target is itself, as in the first seconds
        // after its death.
        self.picture_from_outside = self
            .client_data
            .as_ref()
            .is_some_and(|cd| cd.iuser1 != 0 && cd.iuser2 == playernum + 1);
        self.picture = DemoNetMsgInfo {
            // Never written.
            timestamp: 0.0,
            ref_params: DemoRefParams {
                paused: i32::from(self.frames.paused),
                health: self.client_data.as_ref().map_or(0, |cd| cd.health as i32),
                viewsize: 120.0,
                maxclients,
                viewentity: self.view_entity.map_or(playernum + 1, i32::from),
                playernum,
                // hw.dll `0x101b76e0` with the `edicts` of cstrike's `liblist.gam`.
                max_entities: 1800 + 15 * (maxclients - 1).max(0),
                hardware: 1,
                ..ref_params
            },
            cmd: DemoUserCmd::from(&self.last_cmd),
            movevars: match &self.movevars {
                Some(mv) => DemoMoveVars::from(mv),
                None => no_picture().movevars,
            },
            view: gun,
            viewmodel,
        };
    }

    /// The camera behind the player, which the shell puts there after the picture was set up. The
    /// original does it in `V_CalcNormalRefdef`, before the engine keeps the camera.
    pub fn picture_from_behind(&mut self, eye: Vec3, angles: Vec3) {
        self.picture.ref_params.vieworg = eye;
        self.picture.ref_params.viewangles = angles;
        self.picture_from_outside = true;
    }

    /// Parses, handles and records one inbound `svc_*` stream; true when it did not parse to
    /// its end.
    /// Reads the messages of `stream`; for the net graph it is `bytes` long.
    fn process_stream(&mut self, now: f64, stream: &[u8], bytes: usize) -> bool {
        self.ctx.update_load = UpdateLoad::default();
        let (messages, error) = parse_svc_stream_partial(stream, &mut self.ctx);
        // While `record` waits for its first uncompressed entity update no network frame is
        // written; `CL_ParsePacketEntities` and `CL_ParseServerInfo` (hw.dll `0x1019f0d0`,
        // `0x101a78c0`) clear the flag.
        if let Some(rec) = self.recorder.as_mut()
            && messages.iter().any(|m| {
                matches!(m, SvcMessage::PacketEntities(p) if !p.is_delta)
                    || matches!(m, SvcMessage::ServerInfo(_))
            })
        {
            rec.release_full_update_wait();
        }
        let signon = self.state != ConnState::InGame;
        for message in messages {
            self.opcode_log.push(message.opcode());
            self.log_message(&message);
            self.handle_svc(message, now);
        }
        self.end_print_line();
        let in_game = self.state == ConnState::InGame;
        self.net_graph
            .end_update(&self.ctx.update_load, bytes, in_game);
        // A stream that ended the connection never gets here in the original.
        if self.state.is_terminal() {
            return error.is_some();
        }
        // The end of `CL_ParseServerMessage` (hw.dll `0x101a7cb0`): the stream is kept after it was
        // handled, in the signon spool (`demoheader.dmf`) while the client is not yet active, so
        // the frame that completes the sign-on is still spooled, and in a running recording.
        let sequences = self.demo_sequences();
        if self.state != ConnState::InGame {
            self.signon_spool
                .record(stream, self.picture.clone(), sequences);
        }
        if let Some(rec) = self.recorder.as_mut() {
            rec.record_svc_packet(now, signon, stream, self.picture.clone(), sequences);
        }
        error.is_some()
    }

    /// The seven numbers of the channel a network frame begins with.
    fn demo_sequences(&self) -> [i32; 7] {
        match &self.chan {
            Some(c) => [
                c.incoming_sequence as i32,
                c.incoming_acknowledged as i32,
                c.incoming_reliable_acknowledged as i32,
                c.incoming_reliable_sequence as i32,
                c.outgoing_sequence as i32,
                c.reliable_sequence as i32,
                c.last_reliable_sequence as i32,
            ],
            None => [0; 7],
        }
    }

    fn record(&mut self, sent: bool, time: f64, data: &[u8]) {
        if let Some(tap) = self.tap.as_mut()
            && let Err(e) = tap.record(sent, time, data)
        {
            self.tap = None;
            self.tap_error = Some(e);
        }
    }

    /// Sends one datagram to the server. A send error is treated like a datagram lost on the
    /// network: handshake packets are resent and netchan reliable data is retransmitted.
    fn send(&mut self, data: &[u8], now: f64) {
        self.record(true, now, data);
        let _ = self.transport.send(self.server, data);
    }

    // ---- receiving ---------------------------------------------------------------------

    fn handle_datagram(&mut self, data: &[u8], now: f64) {
        let Some(datagram) = self.splits.push(data) else {
            return;
        };
        if datagram.starts_with(&CONNECTIONLESS_HEADER.to_le_bytes()) {
            self.handle_connectionless(&datagram);
        } else {
            self.handle_netchan(&datagram, now);
        }
    }

    fn handle_connectionless(&mut self, datagram: &[u8]) {
        match parse_oob_packet(datagram) {
            Err(_) | Ok(OobPacket::Unknown(_)) => self.stats.parse_errors += 1,
            Ok(OobPacket::S2cChallenge { challenge, .. })
                if self.state == ConnState::AwaitChallenge =>
            {
                self.challenge = challenge;
                self.state = ConnState::AwaitConnection;
                self.handshake_sent_at = None;
            }
            Ok(OobPacket::S2cConnection { .. }) if self.wants_in() => {
                self.state = ConnState::Signon;
                self.signon_num = 0;
                if !matches!(self.server, PeerAddr::Loopback(_)) {
                    self.print(format!("Connection accepted by {}", self.server));
                }
                let mut chan = NetChan::new(FRAGMENT_C2S_SIZE);
                chan.set_max_incoming_file(crate::resources::MAX_FILE_STREAM);
                self.chan = Some(chan);
                self.last_received = self.now;
                self.net_graph = NetGraphTelemetry::default();
                self.next_send_at = f64::NEG_INFINITY;
                self.send_stringcmd("new");
            }
            Ok(OobPacket::S2cReject(reason))
                if matches!(
                    self.state,
                    ConnState::AwaitChallenge | ConnState::AwaitConnection
                ) =>
            {
                self.state = ConnState::Rejected(reason.trim_end_matches('\n').to_string());
            }
            // `S2C_CONNREJECT` (retail `swds.dll`): the only reply is `BADPASSWORD`, which the
            // client prints as "Invalid server password." and opens its password prompt for.
            Ok(OobPacket::S2cConnReject(_)) if self.wants_in() => {
                self.state = ConnState::Rejected(BAD_PASSWORD_REJECT_REASON.to_string());
            }
            // `S2C_REDIRECT`: refused when the target could smuggle a second console command.
            Ok(OobPacket::S2cRedirect(address)) if self.wants_in() => {
                self.state = if address.contains('\n') || address.contains(';') {
                    ConnState::Rejected(
                        "Invalid command separator in redirect server name, disconnecting."
                            .to_string(),
                    )
                } else {
                    ConnState::Redirect(address)
                };
            }
            // Late duplicates of handshake answers, prints and the like.
            Ok(_) => {}
        }
    }

    fn handle_netchan(&mut self, datagram: &[u8], now: f64) {
        // `CL_ReadPackets` throws away what still comes from a server the client has left.
        if self.state.is_terminal() {
            return;
        }
        let Some(chan) = self.chan.as_mut() else {
            self.stats.parse_errors += 1;
            return;
        };
        let incoming = match chan.process_packet(datagram) {
            Ok(Some(incoming)) => incoming,
            // Duplicate or out-of-order packet.
            Ok(None) => return,
            Err(_) => {
                self.stats.parse_errors += 1;
                return;
            }
        };
        self.last_received = now;
        self.ctx.last_incoming_seq = (incoming.sequence & 0xFF) as u8;
        self.net_graph.packet_in(datagram.len(), now);

        // While a download is pending, progress is fragment bytes arriving (or a finished
        // file), not just any datagram: a server that sends nothing useful times out.
        let buffered = self
            .chan
            .as_ref()
            .map_or(0, |c| c.incoming_buffered_bytes());
        if self.resources.pending_downloads() > 0 && buffered > self.buffered_fragments {
            self.signon_progress = Some(now);
            let bytes = (buffered - self.buffered_fragments) as f64;
            self.download_started = self
                .download_started
                .map(|since| (since + bytes / SLOWEST_DOWNLOAD).min(now));
        }
        self.buffered_fragments = buffered;
        // A stream that does not parse to its end still yields the messages before the bad
        // one; the rest of that stream is lost (no message boundary), the connection goes on.
        self.frames.start_message(incoming.sequence);
        let in_game = self.state == ConnState::InGame;
        self.net_graph.begin_update(incoming.sequence, in_game);
        let failed = self.process_stream(now, &incoming.payload, datagram.len());
        self.late_streams.extend(incoming.completed_normal_stream);
        self.late_files.extend(incoming.completed_file_stream);
        if self.opcode_log.len() > 2 * OPCODE_LOG_CAPACITY {
            self.opcode_log.drain(..OPCODE_LOG_CAPACITY);
        }
        if failed {
            self.stats.parse_errors += 1;
        }
    }

    /// `CL_ReadPackets` (hw.dll `0x101a4d50`) reads what came in fragments when no packet is left:
    /// first the messages, then the file.
    fn read_fragments(&mut self, now: f64) {
        for stream in std::mem::take(&mut self.late_streams) {
            if self.process_stream(now, &stream, stream.len()) {
                self.stats.parse_errors += 1;
            }
        }
        for file in std::mem::take(&mut self.late_files) {
            self.on_file_stream(&file, now);
        }
    }

    /// Keeps `message` in the bounded message log unless it is one of the per-update ones.
    pub fn log_message(&mut self, message: &SvcMessage) {
        if matches!(
            message,
            SvcMessage::Nop
                | SvcMessage::Time(_)
                | SvcMessage::ClientData { .. }
                | SvcMessage::PacketEntities(_)
        ) {
            return;
        }
        if self.messages.len() >= MESSAGE_LOG_CAPACITY {
            self.messages.pop_front();
        }
        self.messages.push_back(message.clone());
    }

    fn handle_svc(&mut self, message: SvcMessage, now: f64) {
        // Task 6 hook: every parsed message also goes to the effect modules (events, temp
        // entities, sound, HUD). They run before the match below, so an event sees the entity
        // update of the message before it, which `apply_entities` stored.
        let env = fx_env(
            now,
            &self.precache,
            &self.entities,
            self.ctx.max_clients,
            self.server_info.as_ref().map(|i| i.player_slot),
            self.client_data.as_ref(),
            self.fx_world.as_ref(),
            self.fx_local,
            &self.cvars,
        );
        let req_states = self.fx.hud.req_state_count;
        self.fx.handle(&message, &env);
        // `ReqState` of the game's voice manager: without the answer the game never lets the
        // client hear anybody (`CVoiceGameMgr::ClientCommand`).
        if self.fx.hud.req_state_count != req_states {
            self.sync_voice_state(true);
        }
        if let SvcMessage::UserMsg {
            decoded:
                CsUserMsg::VoiceMask {
                    server_banned_mask,
                    server_mod_enable,
                    ..
                },
            ..
        } = &message
        {
            // client.dll `0x1006ead0`. The game sends no third field, so the read of it fails and
            // `VModEnable` goes out again at the next check.
            self.voice.server_bans = *server_banned_mask as u32;
            self.voice.mod_enable = server_mod_enable.map(i32::from);
        }

        let signon = self.state == ConnState::Signon;
        // Task 4 hook: every parsed message goes to the frame store first.
        if matches!(message, SvcMessage::PacketEntities(_)) {
            self.frames.apply_cvars(&self.cvars);
        }
        let sequence = self.chan.as_ref().map_or(0, |c| c.incoming_sequence);
        let frame_outcome = self
            .frames
            .handle(&message, &self.ctx, &self.precache, sequence, now);
        match message {
            SvcMessage::Disconnect(reason) if !self.state.is_terminal() => {
                self.disconnect_with(reason.trim_end_matches('\n').to_string());
            }
            SvcMessage::ServerInfo(info) => {
                // A server that changes level without the `reconnect` stufftext sends a fresh
                // `svc_serverinfo` while we are in game: start a new sign-on (drop the old
                // map's state, answer with `sendres`) instead of wedging in `InGame`.
                let restart = self.state == ConnState::InGame;
                if restart {
                    self.forget_map();
                    self.state = ConnState::Signon;
                }
                self.signon_progress = Some(now);
                self.view_entity = None;
                // `CL_ParseServerInfo` reopens `demoheader.dmf` empty.
                self.signon_spool.clear();
                if let Some(rec) = self.recorder.as_mut() {
                    rec.set_map_info(&info.map_path, &info.game_dir, info.map_crc);
                }
                self.server_info = Some(*info);
                if signon || restart {
                    self.send_stringcmd("sendres");
                }
            }
            // The server has mods: tell it that this client takes them. The sign-on goes on to
            // `spawn` after this, so the server knows before it puts the player in the game.
            SvcMessage::NewUserMsg(desc) if desc.name == MOD_MANIFEST_USERMSG => {
                if let Some(value) = self.userinfo.get(MOD_CAPABILITY_KEY) {
                    let line = format!("setinfo \"{MOD_CAPABILITY_KEY}\" \"{value}\"\n");
                    self.send_stringcmd(&line);
                }
            }
            // `CL_ParseResourceRequest`: announce client custom decal spray if `cl_allowupload` is on.
            SvcMessage::ResourceRequest { .. } if signon => {
                let mut entries = Vec::new();
                if self.cvars.float("cl_allowupload") > 0.0
                    && let Some((bytes, md5)) = &self.custom_spray
                {
                    entries.push(ResourceEntry {
                        res_type: crate::resources::res_type::DECAL,
                        filename: format!("!MD5{}", md5_digest_hex(md5)),
                        index: 0,
                        download_size: bytes.len() as u32,
                        flags: 4,
                        md5: Some(*md5),
                        reserved: None,
                    });
                }
                let mut w = MsgWriter::new();
                write_clc_resourcelist(&mut w, &entries);
                self.queue_reliable(&w.into_bytes());
            }
            SvcMessage::ResourceList {
                resources,
                consistency_indices,
            } if signon => {
                self.signon_progress = Some(now);
                self.on_resource_list(&resources, &consistency_indices, now);
            }
            SvcMessage::ResourceLocation(text) => {
                if let Err(reason) = self.resources.add_download_locations(&text) {
                    self.disconnect_with(reason);
                }
            }
            SvcMessage::FileTxferFailed(path) => {
                // What it means is said once: by the end of the connection, or by the line about
                // all the files that are missing.
                if self.resources.file_failed(&path) {
                    self.signon_progress = Some(now);
                    if self.awaiting_resources && self.state == ConnState::Signon {
                        self.request_missing();
                    }
                }
            }
            SvcMessage::SignonNum(n) => {
                self.signon_progress = Some(now);
                self.signon_num = n;
                if signon && n == 1 {
                    self.send_stringcmd("sendents");
                }
            }
            // Task 4 hook: an update the frame store refused is not acknowledged (the server
            // then sends a full one).
            SvcMessage::PacketEntities(_) if matches!(frame_outcome, FrameOutcome::Refused(_)) => {
                self.last_entity_seq = None;
                self.notify(0, FLUSH_TEXT.to_string(), 1.0, WARNING_COLOR);
                self.net_graph.entities(false);
            }
            SvcMessage::Choke => self.net_graph.mark_choked(),
            SvcMessage::PacketEntities(update) => {
                self.net_graph.entities(true);
                self.apply_entities(&update, now);
            }
            SvcMessage::ClientData { parsed, .. } => {
                let acknowledged = self.chan.as_ref().map_or(0, |c| c.incoming_acknowledged);
                self.net_graph.client_data(acknowledged, now);
                self.client_data = Some(parsed);
                self.weapon_records = self
                    .ctx
                    .weapondata_history
                    .get(&self.ctx.last_incoming_seq)
                    .cloned()
                    .unwrap_or_default();
            }
            // `svc_setview`: switches camera view to `ent` (e.g. `trigger_camera` monitors),
            // resetting back to `None` when `ent == 0` or `ent == local_player`.
            SvcMessage::SetView(ent) => {
                let local_ent = self
                    .server_info
                    .as_ref()
                    .map(|i| u16::from(i.player_slot) + 1);
                self.view_entity = if ent == 0 || local_ent == Some(ent) {
                    None
                } else {
                    Some(ent)
                };
            }
            SvcMessage::UserMsg {
                decoded:
                    decoded @ (CsUserMsg::ResetHud
                    | CsUserMsg::Hltv {
                        client: 0,
                        flags: 0,
                    }),
                ..
            } => {
                self.view_entity = None;
                if decoded == CsUserMsg::ResetHud {
                    // The mode of the packet before: this one's client data comes after.
                    let mode = self.client_data.as_ref().map_or(0, |cd| cd.iuser1);
                    self.note_spectator_reset(mode);
                    self.predict.reset_observer();
                }
            }
            // `CHudSpectator::InitHUDData` (`0x10057530`) forgets the mode before the reset.
            SvcMessage::UserMsg {
                decoded: CsUserMsg::InitHud,
                ..
            } => self.note_spectator_reset(0),
            // The client takes the view the server forces (`svc_setangle`), as the engine's
            // client does: the commands it sends from then on look that way.
            SvcMessage::SetAngle(angles) => {
                let clean = glam::Vec3::new(
                    if angles.x.is_finite() { angles.x } else { 0.0 },
                    if angles.y.is_finite() { angles.y } else { 0.0 },
                    if angles.z.is_finite() { angles.z } else { 0.0 },
                );
                self.last_cmd.viewangles = clean;
                self.predict.set_look_yaw(clean.y);
                self.view_angle_updates.push(ViewAngleUpdate::Set(clean));
            }
            // `svc_addangle` turns the view by a yaw.
            SvcMessage::AddAngle(yaw) => {
                if yaw.is_finite() {
                    self.last_cmd.viewangles.y += yaw;
                    self.view_angle_updates.push(ViewAngleUpdate::AddYaw(yaw));
                }
            }
            SvcMessage::UpdateUserInfo { slot, userinfo, .. } => {
                self.userinfos.insert(slot, userinfo);
            }
            SvcMessage::StuffText(text)
                if matches!(self.state, ConnState::Signon | ConnState::InGame) =>
            {
                self.stufftext(&text);
            }
            SvcMessage::Exec(text)
                if matches!(self.state, ConnState::Signon | ConnState::InGame) =>
            {
                self.stufftext(&text);
            }
            SvcMessage::Director(bytes)
                if matches!(self.state, ConnState::Signon | ConnState::InGame)
                    && bytes.first() == Some(&cs_proto48::messages::drc::CMD_STUFFTEXT)
                    && bytes.len() > 1 =>
            {
                let body = &bytes[1..];
                let end = body.iter().position(|&b| b == 0).unwrap_or(body.len());
                let cmd = String::from_utf8_lossy(&body[..end]);
                self.stufftext(&cmd);
            }
            SvcMessage::Print(text) => self.print_piece(&text),
            SvcMessage::NewMoveVars(vars) => self.movevars = Some(sanitize_movevars(*vars)),
            SvcMessage::DecalName { index, name } => {
                self.precache.decals.insert(
                    u16::from(index),
                    crate::precache::PrecacheEntry {
                        name,
                        download_size: 0,
                        flags: 0,
                    },
                );
            }
            SvcMessage::Customization(c)
                if self.state == ConnState::InGame
                    && self.cvars.float("cl_download_ingame") > 0.0
                    && c.res_type == crate::resources::res_type::DECAL =>
            {
                if let Some(md5) = parse_md5_filename(&c.filename)
                    && !self.fx.hud.custom_sprays.contains_key(&md5)
                    && self.requested_sprays.insert(md5)
                {
                    self.send_stringcmd(&format!("dlfile {}", c.filename));
                }
            }
            SvcMessage::SendCvarValue(name) => {
                let mut w = MsgWriter::new();
                w.write_u8(clc::CVARVALUE);
                w.write_str(&self.cvar_report(&name));
                self.queue_reliable(&w.into_bytes());
            }
            SvcMessage::SendCvarValue2 {
                request_id,
                cvar_name,
            } => {
                let mut w = MsgWriter::new();
                write_clc_cvarvalue2(
                    &mut w,
                    request_id,
                    &cvar_name,
                    &self.cvar_report(&cvar_name),
                );
                self.queue_reliable(&w.into_bytes());
            }
            _ => {}
        }
    }

    /// `CL_ParseResourceList` and `CL_StartResourceDownloading`: fill the precache tables, work
    /// out what files are missing and either wait for their downloads or go on to `spawn`.
    fn on_resource_list(
        &mut self,
        resources: &[cs_proto48::messages::ResourceEntry],
        consistency_indices: &[u16],
        now: f64,
    ) {
        self.download_started = Some(now);
        if self.cfg.consistency == ConsistencyPolicy::Refuse && !consistency_indices.is_empty() {
            self.disconnect_with(CONSISTENCY_REASON.to_string());
            return;
        }
        if self.server_info.is_none() {
            self.disconnect_with(NO_SERVERINFO_REASON.to_string());
            return;
        }
        self.precache.add(resources);
        let spawn_count = self.server_info.as_ref().map_or(0, |i| i.spawn_count);
        if let Err(reason) = self
            .resources
            .begin(resources, consistency_indices, spawn_count)
        {
            self.disconnect_with(reason);
            return;
        }
        self.resources.estimate_missing(self.files.as_ref());
        self.awaiting_resources = true;
        self.resources_listed = true;
        self.request_missing();
    }

    fn poll_http_downloads(&mut self, now: f64) {
        let Some(mut fetcher) = self.http_fetcher.take() else {
            return;
        };
        let (downloaded, activity) = self
            .resources
            .poll_http(fetcher.as_mut(), self.files.as_mut());
        let needs_fallback = self.resources.take_http_needs_fallback();
        let has_pending = fetcher.has_pending();
        self.http_fetcher = Some(fetcher);
        for path in &downloaded {
            self.print(format!("Downloaded {path} via HTTP"));
        }
        if activity || has_pending {
            // The fetcher gives a silent web server up by itself.
            self.signon_progress = Some(now);
            self.download_started = self.download_started.map(|_| now);
        }
        if (!downloaded.is_empty() || needs_fallback)
            && self.awaiting_resources
            && self.state == ConnState::Signon
        {
            self.request_missing();
        }
    }

    /// `CL_BatchResourceRequest`: ask for the files still missing; when none is, finish.
    fn request_missing(&mut self) {
        let allow = self.cvars.float("cl_allowdownload") > 0.0;
        let mut fetcher = self.http_fetcher.take();
        let outcome = match fetcher.as_deref_mut() {
            Some(f) => self.resources.batch_request_with_http(allow, true, Some(f)),
            None => self.resources.batch_request_with_http(allow, true, None),
        };
        self.http_fetcher = fetcher;
        for line in outcome.skipped {
            self.print(line);
        }
        if let Some(path) = outcome.fatal {
            self.disconnect_with(format!(
                "missing required file {path} (the server does not allow it to be fetched, or downloads are off)"
            ));
            self.awaiting_resources = false;
            return;
        }
        for path in outcome.dlfiles {
            self.send_stringcmd(&format!("dlfile {path}"));
        }
        if outcome.done {
            if let Some(line) = self.resources.take_missing_line() {
                self.print(line);
            }
            self.finish_resources();
        }
    }

    /// `CL_RegisterResources`: the consistency answer when one is owed, then `spawn`.
    fn finish_resources(&mut self) {
        self.awaiting_resources = false;
        let Some(spawn_count) = self.server_info.as_ref().map(|i| i.spawn_count) else {
            self.disconnect_with(NO_SERVERINFO_REASON.to_string());
            return;
        };
        if let Some(payload) = self
            .resources
            .consistency_answer(self.files.as_ref(), spawn_count)
        {
            let mut w = MsgWriter::new();
            write_clc_fileconsistency(&mut w, &payload);
            self.queue_reliable(&w.into_bytes());
        }
        self.send_spawn();
    }

    /// A file arrived through the file stream (`CL_ProcessFile`). Only a file this client asked
    /// for with `dlfile` is kept: the name must match a pending request, which settles it
    /// before anything is stored. Anything else a server sends is dropped.
    fn on_file_stream(&mut self, stream: &[u8], now: f64) {
        let Some(file) = parse_file_stream(stream) else {
            self.print("file fragment received with a bad header, name or size, ignoring");
            return;
        };
        if let Some(md5) = parse_md5_filename(&file.name) {
            self.signon_progress = Some(now);
            if md5_digest(&file.data) == md5 {
                let sprays = &mut self.fx.hud.custom_sprays;
                // Any one makes room. It is asked for again when it is shown again.
                if sprays.len() >= MAX_CUSTOM_SPRAYS
                    && let Some((old, _)) = sprays.pop_first()
                {
                    self.requested_sprays.remove(&old);
                }
                sprays.insert(md5, file.data);
            }
            return;
        }
        if !self.resources.file_received(&file.name) {
            self.print(format!("unrequested file {} ignored", file.name));
            return;
        }
        self.signon_progress = Some(now);
        if !self.files.store(&file.name, &file.data) && !self.files.exists(&file.name) {
            self.print(format!("could not keep downloaded file {}", file.name));
        }
        if self.awaiting_resources && self.state == ConnState::Signon {
            self.request_missing();
        }
    }

    /// `spawn <spawn_count> <crc>`: the map CRC munged with `COM_Munge2` keyed by
    /// `(-1 - spawn_count) & 0xFF`, printed as a signed 32-bit integer.
    /// Without `svc_serverinfo` there is no spawn count or map CRC to answer with, so the client
    /// stops instead of waiting in `Signon` forever.
    ///
    /// The map CRC is the server's word: the client does not check it against a loaded BSP yet
    /// (the shell loads the map; the check belongs with it).
    fn send_spawn(&mut self) {
        let Some(info) = self.server_info.as_ref() else {
            self.disconnect_with(NO_SERVERINFO_REASON.to_string());
            return;
        };
        let spawn_count = info.spawn_count;
        let mut crc = info.map_crc.to_le_bytes();
        com_munge2(&mut crc, (-1i32).wrapping_sub(spawn_count as i32) & 0xFF);
        let crc = i32::from_le_bytes(crc);
        self.send_stringcmd(&format!("spawn {spawn_count} {crc}"));
    }

    /// Drops everything that belongs to the previous map before a `reconnect` sign-on. The
    /// channel, user infos, stats, opcode log, cvars and the caller's `force_delta_seq` stay.
    fn forget_map(&mut self) {
        self.record_fullupdate_pending = false;
        self.entities.clear();
        self.frames.reset();
        self.predict.reset();
        self.fx.clear_effects();
        self.ctx.baselines.clear();
        self.ctx.instance_baselines.clear();
        self.ctx.entity_frames.clear();
        self.ctx.clientdata_history.clear();
        self.ctx.weapondata_history.clear();
        self.weapon_records.clear();
        self.server_info = None;
        self.client_data = None;
        self.movevars = None;
        self.frame_times.clear();
        self.cmd_queue.clear();
        self.history.clear();
        self.last_sent_sequence = 0;
        self.datagram.clear();
        self.voice_queued = false;
        self.voice = VoiceStatus {
            local_bans: self.voice.local_bans,
            ..VoiceStatus::default()
        };
        self.view_angle_updates.clear();
        self.spectator_resets.clear();
        self.view_entity = None;
        self.last_entity_seq = None;
        self.resources.clear();
        self.precache.clear();
        self.awaiting_resources = false;
        self.resources_listed = false;
        self.signon_num = 0;
        self.signon_progress = None;
        self.download_started = None;
        self.buffered_fragments = 0;
        self.late_streams.clear();
        self.late_files.clear();
        self.signed_on = false;
    }

    /// Replaces the entity view with the complete frame the parser rebuilt from this update.
    fn apply_entities(&mut self, update: &PacketEntitiesMsg, now: f64) {
        let deltas = &self.ctx.deltas;
        let max_clients = self.ctx.max_clients;
        self.entities = update
            .entities
            .iter()
            .filter_map(|(&number, (ent_type, rec))| {
                let schema = deltas.get(entity_schema_name(number, *ent_type, max_clients))?;
                let state = GoldSrcEntityState::from_delta(number, *ent_type, rec, schema);
                Some((number, state))
            })
            .collect();

        if update.is_delta {
            self.stats.delta_updates += 1;
        } else {
            self.stats.full_updates += 1;
            if self.record_fullupdate_pending {
                // `CL_ParsePacketEntities`: the first uncompressed update after `record`.
                self.record_fullupdate_pending = false;
                self.send_stringcmd("fullupdate");
            }
        }
        self.frame_times.push_back(now);
        self.last_entity_seq = Some(self.ctx.last_incoming_seq);
        self.signed_on |= self.state == ConnState::Signon;
        for state in self.entities.values().filter(|e| e.solid == SOLID_BBOX) {
            let index = state.modelindex;
            if !self.precache.boxes.knows(index) {
                let name = self.precache.model(index).filter(|n| n.ends_with(".mdl"));
                let model = name.and_then(|name| self.files.model_with_hitboxes(name));
                self.precache.boxes.insert(index, model);
            }
        }
    }

    /// The first entities complete the sign-on, but the client is active only from the next frame
    /// on (hw.dll `0x101a13b0`). What else came in this frame still belongs to the sign-on, also
    /// in a recording: the server sends most of it together with the first entities.
    fn enter_game(&mut self, now: f64) {
        if std::mem::take(&mut self.signed_on) && self.state == ConnState::Signon {
            self.state = ConnState::InGame;
            if let Some(rec) = self.recorder.as_mut() {
                rec.mark_signon_complete(now);
            }
        }
    }

    // ---- sending -----------------------------------------------------------------------

    /// How long the pieces of what does not fit in one packet are (hw.dll `0x101a2f60`): 128
    /// bytes until the client is in the game, then `cl_dlmax`.
    fn piece_size(&self) -> usize {
        if self.state != ConnState::InGame {
            return FRAGMENT_C2S_SIZE;
        }
        let limit = self.cvars.float("cl_dlmax");
        if limit < 16.0 {
            256
        } else {
            limit.min(FRAGMENT_S2C_MAX_SIZE as f32) as usize
        }
    }

    /// How far the coming picture is between two updates, for the net graph (hw.dll `0x1019d660`).
    fn note_picture(&mut self) {
        if self.state != ConnState::InGame || self.frames.valid_sequence == 0 {
            return;
        }
        let clock = &self.frames.clock;
        let interp = self.frames.settings.interp;
        let lerp = if clock.mtime[0] == clock.mtime[1] || interp <= 0.001 {
            1.0
        } else {
            ((clock.time - clock.mtime[0]) / f64::from(interp)) as f32
        };
        self.net_graph.picture(lerp);
    }

    /// `CL_Move` (hw.dll `0x101a3a40`) before the resource list is here: in every frame a packet
    /// with nothing but what is reliable, and no command.
    fn send_empty_packet(&mut self, now: f64) {
        self.cmd_queue.clear();
        self.transmit(&[], 0, now);
    }

    /// One netchan packet: `clc_move` with every command numbered since the previous packet (or
    /// the last command repeated with `msec = 0`) and `cl_cmdbackup` older ones, then
    /// `clc_delta` when there is a delta base.
    fn send_netchan_packet(&mut self, now: f64) {
        if self.can_move() {
            while self.cmd_queue.len() > 1 {
                self.number_command();
                self.choke_command(now);
            }
            if self.cmd_queue.is_empty() {
                let held = GoldSrcUserCmd {
                    msec: 0,
                    ..self.last_cmd.clone()
                };
                if let Some(sequence) = self.chan.as_ref().map(|c| c.outgoing_sequence) {
                    self.predict.packet_sent(sequence, 0, Some(held.clone()));
                    self.remember_command(sequence, held);
                }
            } else {
                self.number_command();
            }
        }
        let backups = self.command_backups();
        if now >= self.packet_loss_at {
            self.packet_loss = self.net_graph.recent_loss();
            self.packet_loss_at = now + 1.0;
        }
        let Some(chan) = self.chan.as_mut() else {
            return;
        };
        if self.state == ConnState::InGame
            && chan
                .outgoing_sequence
                .wrapping_sub(chan.incoming_acknowledged)
                >= UPDATE_MASK
            && now - self.last_received > CONNECTION_PROBLEM_SECS
        {
            // No update to ask a delta from any more: the next one comes whole.
            self.last_entity_seq = None;
            self.frames.valid_sequence = 0;
            self.notify(0, CONNECTION_PROBLEM_TEXT.to_string(), 1.0, WARNING_COLOR);
        }
        let Some(chan) = self.chan.as_mut() else {
            return;
        };
        let mut unreliable = MsgWriter::new();

        if let Some(schema) = self
            .ctx
            .deltas
            .get("usercmd_t")
            .filter(|_| !self.moves_suppressed)
        {
            let new = self
                .history
                .iter()
                .filter(|(sequence, _)| *sequence > self.last_sent_sequence)
                .count()
                .min(MAX_MOVE_CMDS - backups);
            let cmds_newest_first: Vec<GoldSrcUserCmd> = self
                .history
                .iter()
                .rev()
                .take(new + backups)
                .map(|(_, cmd)| cmd.clone())
                .collect();
            let mut mv = MsgWriter::new();
            write_clc_move_ex(
                &mut mv,
                schema,
                chan.outgoing_sequence,
                self.packet_loss,
                self.cvars.float("voice_loopback") != 0.0,
                (cmds_newest_first.len() - new) as u8,
                &cmds_newest_first,
            );
            let mut mv = mv.into_bytes();
            if self.corrupt_moves > 0 {
                self.corrupt_moves -= 1;
                // Opcode, length, then the checksum byte.
                mv[2] ^= 0xFF;
            }
            unreliable.write_bytes(&mv);
        }
        self.last_sent_sequence = chan.outgoing_sequence;

        if let Some(seq) = self.forced_delta_seq.or(self.last_entity_seq)
            && !self.delta_suppressed
            && !self.record_fullupdate_pending
        {
            write_clc_delta(&mut unreliable, seq);
        }
        let own = unreliable.as_slice().len();
        // All of it or nothing; what does not fit is lost.
        if self.datagram.len() + unreliable.as_slice().len() <= MAX_MOVE_PACKET {
            unreliable.write_bytes(&self.datagram);
        }
        self.datagram.clear();
        self.voice_queued = false;
        self.transmit(unreliable.as_slice(), own, now);
    }

    /// `Netchan_Transmit` with this payload beside the reliable part; `own` bytes of it are the
    /// commands.
    fn transmit(&mut self, unreliable: &[u8], own: usize, now: f64) {
        let Some(chan) = self.chan.as_mut() else {
            return;
        };
        let outgoing_seq = chan.outgoing_sequence;
        let packet = match self.withheld_reliable_ack {
            Some(ack) => {
                let own = std::mem::replace(&mut chan.incoming_reliable_sequence, ack);
                let packet = chan.build_packet(unreliable);
                chan.incoming_reliable_sequence = own;
                packet
            }
            None => chan.build_packet(unreliable),
        };
        self.send(&packet, now);
        self.cleartime =
            self.cleartime.max(now) + (packet.len() + UDP_HEADER_BYTES) as f64 / CLIENT_RATE;
        self.net_graph.command_made(outgoing_seq, now, Some(own));
        self.net_graph.packet_out(packet.len(), now);
    }
}

/// `CVoiceStatus` (client.dll): what the game was told and what it last said of this client.
#[derive(Debug, Clone, Default)]
struct VoiceStatus {
    /// The `voice_modenable` the game knows; `None` when it has to be told.
    mod_enable: Option<i32>,
    /// `m_ServerBannedPlayers`.
    server_bans: u32,
    local_bans: u32,
    checked_at: f64,
}

/// The local weapon facts the shell supplies to the weapon events.
#[derive(Debug, Clone, Copy, Default)]
struct FxLocal {
    weapon_state: i32,
    holding_shield: bool,
    right_hand: bool,
}

/// The environment of the effect modules, from the connection's fields (a function, not a
/// method, so the caller can borrow `fx` mutably beside it).
#[allow(clippy::too_many_arguments)]
fn fx_env<'a>(
    now: f64,
    precache: &'a PrecacheTables,
    entities: &'a BTreeMap<u16, GoldSrcEntityState>,
    max_clients: u8,
    player_slot: Option<u8>,
    client_data: Option<&GoldSrcClientData>,
    world: &'a dyn FxWorld,
    local: FxLocal,
    cvars: &ClientCvars,
) -> FxEnv<'a> {
    let mut env = FxEnv::new(now, precache, entities, world);
    env.weapon_state = local.weapon_state;
    env.holding_shield = local.holding_shield;
    env.right_hand = local.right_hand;
    env.prediction_active = cvars.float("cl_nopred") == 0.0;
    env.watched = watched_player(client_data, cvars);
    env.max_clients = u16::from(max_clients);
    env.local_player = player_slot.map_or(0, |slot| u16::from(slot) + 1);
    if let Some(cd) = client_data {
        env.local_origin = cd.origin;
        env.local_view_ofs = cd.view_ofs;
        env.local_velocity = cd.velocity;
    }
    env
}

fn sanitize_movevars(mut mv: MoveVarsMsg) -> MoveVarsMsg {
    let def = MoveVarsMsg::default();
    for (v, d) in [
        (&mut mv.gravity, def.gravity),
        (&mut mv.stopspeed, def.stopspeed),
        (&mut mv.maxspeed, def.maxspeed),
        (&mut mv.spectatormaxspeed, def.spectatormaxspeed),
        (&mut mv.accelerate, def.accelerate),
        (&mut mv.airaccelerate, def.airaccelerate),
        (&mut mv.wateraccelerate, def.wateraccelerate),
        (&mut mv.friction, def.friction),
        (&mut mv.edgefriction, def.edgefriction),
        (&mut mv.waterfriction, def.waterfriction),
        (&mut mv.entgravity, def.entgravity),
        (&mut mv.bounce, def.bounce),
        (&mut mv.stepsize, def.stepsize),
        (&mut mv.maxvelocity, def.maxvelocity),
        (&mut mv.zmax, def.zmax),
        (&mut mv.wave_height, def.wave_height),
        (&mut mv.rollangle, def.rollangle),
        (&mut mv.rollspeed, def.rollspeed),
    ] {
        if !v.is_finite() {
            *v = d;
        }
    }
    for (c, d) in mv.skycolor.iter_mut().zip(def.skycolor) {
        if !c.is_finite() {
            *c = d;
        }
    }
    for (v, d) in mv.skyvec.iter_mut().zip(def.skyvec) {
        if !v.is_finite() {
            *v = d;
        }
    }
    mv
}

/// A session thrown away or a closed window: the server is told as by `disconnect`.
impl<T: PacketTransport> Drop for Connection<T> {
    fn drop(&mut self) {
        self.send_dropclient();
    }
}

#[cfg(test)]
mod demo_replay;

#[cfg(test)]
mod fx_tests {
    use super::*;
    use crate::tempents::ModelRef;
    use cs_proto48::messages::ResourceEntry;
    use cs_transport::LoopbackHub;

    struct Frames(u32);

    impl FxWorld for Frames {
        fn frame_count(&self, _model: &ModelRef) -> u32 {
            self.0
        }
    }

    fn connection() -> Connection<cs_transport::LoopbackEndpoint> {
        let hub = LoopbackHub::new();
        let cfg = ConnectionConfig::new("t", 1, "0123456789abcdef0123456789abcdef");
        let mut conn = Connection::new(hub.connect(), PeerAddr::Loopback(0), cfg);
        conn.precache.add(&[ResourceEntry {
            res_type: crate::resources::res_type::MODEL,
            filename: "sprites/smoke.spr".into(),
            index: 4,
            download_size: 0,
            flags: 0,
            md5: None,
            reserved: None,
        }]);
        conn
    }

    fn smoke() -> SvcMessage {
        let te = cs_proto48::tempent::smoke(glam::Vec3::ZERO, 4, 20, 10);
        SvcMessage::TempEntity {
            te_type: te.te_type,
            raw: te.payload,
        }
    }

    #[test]
    fn the_shells_world_gives_sprites_their_frames() {
        // `hw.dll` `R_DefaultSprite`: a sprite of n frames lives n / framerate seconds, and the
        // update after the one its animation ends in frees it (`HUD_TempEntUpdate`).
        // Without a world every sprite has one frame: a tenth of a second here.
        let mut bare = connection();
        bare.handle_svc(smoke(), 0.0);
        assert_eq!(bare.fx().tempents.active().len(), 1);
        bare.update_effects(0.05);
        bare.update_effects(0.15);
        assert!(bare.fx().tempents.active().is_empty());

        // With a world that reports five frames the smoke lives its 0.5 seconds.
        let mut conn = connection();
        conn.set_fx_world(Box::new(Frames(5)));
        conn.handle_svc(smoke(), 0.0);
        conn.update_effects(0.05);
        assert_eq!(conn.fx().tempents.active().len(), 1);
        assert_eq!(conn.fx().tempents.active()[0].frame_max, 4);
        conn.update_effects(0.55);
        assert!(conn.fx().tempents.active().is_empty());
    }

    #[test]
    fn the_local_weapon_facts_reach_the_events() {
        let mut conn = connection();
        conn.set_fx_local(2, true, true);
        let env = fx_env(
            0.0,
            &conn.precache,
            &conn.entities,
            32,
            Some(0),
            None,
            conn.fx_world.as_ref(),
            conn.fx_local,
            &conn.cvars,
        );
        assert_eq!(
            (
                env.weapon_state,
                env.holding_shield,
                env.right_hand,
                env.local_player
            ),
            (2, true, true, 1)
        );
    }

    #[test]
    fn forget_map_clears_map_state_while_keeping_hud_and_queue_cmd_is_capped() {
        let mut conn = connection();
        conn.fx.hud.health = 77;
        conn.handle_svc(smoke(), 0.0);
        conn.frame_times.push_back(1.0);
        conn.buffered_fragments = 42;
        conn.movevars = Some(sanitize_movevars(MoveVarsMsg {
            gravity: f32::NAN,
            stepsize: f32::INFINITY,
            ..MoveVarsMsg::default()
        }));
        assert_eq!(conn.movevars.as_ref().unwrap().gravity, 800.0);
        assert_eq!(conn.movevars.as_ref().unwrap().stepsize, 18.0);

        for i in 0..(crate::predict::MAX_PENDING_CMDS + 10) {
            conn.queue_cmd(GoldSrcUserCmd {
                msec: 10,
                impulse: (i & 0xFF) as u8,
                ..Default::default()
            });
        }
        assert_eq!(conn.cmd_queue.len(), crate::predict::MAX_PENDING_CMDS);
        assert_eq!(conn.fx.tempents.active().len(), 1);

        conn.forget_map();
        assert!(conn.cmd_queue.is_empty());
        assert!(conn.frame_times.is_empty());
        assert_eq!(conn.buffered_fragments, 0);
        assert!(conn.movevars.is_none());
        assert!(conn.fx.tempents.active().is_empty());
        assert_eq!(conn.fx.hud.health, 77);
    }

    fn serverinfo_for(map: &str) -> ServerInfoMsg {
        ServerInfoMsg {
            protocol: 48,
            spawn_count: 2,
            map_crc: 0xABCD,
            client_dll_md5: [0; 16],
            max_clients: 32,
            player_slot: 0,
            is_deathmatch: true,
            game_dir: "cstrike".into(),
            hostname: "t".into(),
            map_path: map.into(),
            map_cycle: String::new(),
            vac_secure: false,
        }
    }

    #[test]
    fn gap_108_serverinfo_while_ingame_restarts_signon_and_sends_sendres() {
        let mut conn = connection();
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        conn.handle_svc(
            SvcMessage::ServerInfo(Box::new(serverinfo_for("maps/a.bsp"))),
            0.0,
        );
        conn.state = ConnState::InGame;
        conn.view_entity = Some(9);
        conn.frame_times.push_back(1.0);
        conn.signon_num = 3;
        let before = conn.chan.as_ref().unwrap().pending_reliable_bytes();

        conn.handle_svc(
            SvcMessage::ServerInfo(Box::new(serverinfo_for("maps/b.bsp"))),
            5.0,
        );

        assert_eq!(conn.state, ConnState::Signon, "must re-enter sign-on");
        assert_eq!(conn.view_entity, None);
        assert!(conn.frame_times.is_empty(), "old map frames forgotten");
        assert_eq!(conn.signon_num, 0);
        assert_eq!(conn.server_info().unwrap().map_path, "maps/b.bsp");
        let after = conn.chan.as_ref().unwrap().pending_reliable_bytes();
        assert!(after > before, "`sendres` must be queued for the new map");
    }

    #[test]
    fn gap_108_setview_switches_and_resets_camera_entity() {
        let mut conn = connection();
        conn.handle_svc(
            SvcMessage::ServerInfo(Box::new(serverinfo_for("maps/a.bsp"))),
            0.0,
        );
        conn.handle_svc(SvcMessage::SetView(77), 0.1);
        assert_eq!(conn.view_entity(), Some(77));
        // Local player is slot 0 -> entity 1: resets to the own view.
        conn.handle_svc(SvcMessage::SetView(1), 0.2);
        assert_eq!(conn.view_entity(), None);
        conn.handle_svc(SvcMessage::SetView(5), 0.3);
        conn.handle_svc(SvcMessage::SetView(0), 0.4);
        assert_eq!(conn.view_entity(), None);
    }

    /// One frame of the client that reads one inbound stream.
    fn client_frame(conn: &mut Connection<cs_transport::LoopbackEndpoint>, now: f64, bytes: &[u8]) {
        conn.begin_frame(now);
        gap121_feed(conn, now, bytes);
    }

    /// `CL_AdjustClock` (hw.dll `0x101a9350`) ends a frame, `CL_ReadPackets` (`0x101a4d50`) lets
    /// the clock run on: between the two the new command sees where the others are.
    #[test]
    fn the_clock_is_adjusted_before_the_command_and_runs_on_after_it() {
        let mut conn = connection();
        conn.begin_frame(1.0);
        conn.receive(1.0);
        (conn.frames.clock.time, conn.frames.clock.timedelta) = (10.0, 0.0035);
        conn.begin_frame(1.01);
        assert!((conn.frames.clock.time - 9.997).abs() < 1e-9);
        conn.receive(1.01);
        assert!((conn.frames.clock.time - 10.007).abs() < 1e-9);
    }

    /// hw.dll `0x10197400`: the place in a demo's client data is the own entity's, which is where
    /// the prediction has the player only when the picture showed it from outside.
    #[test]
    fn the_client_data_of_a_demo_has_the_place_the_picture_drew_the_player_at() {
        let (mut conn, _) = client_in_game();
        let server = Vec3::new(7.0, 8.0, 9.0);
        conn.client_data = Some(GoldSrcClientData {
            origin: server,
            iuser1: 2,
            iuser2: 5,
            ..Default::default()
        });
        conn.start_recording("cstrike");
        let predicted = conn.predict.prediction().simorg;
        assert_ne!(predicted, server);
        let own = conn.server_info().map_or(0, |i| i32::from(i.player_slot)) + 1;
        let mut now = 110.0;
        let mut frame = |conn: &mut Connection<_>, target: i32, behind: bool| {
            conn.client_data.as_mut().unwrap().iuser2 = target;
            now += 0.01;
            conn.begin_frame(now);
            conn.picture_drawn(DemoRefParams::default(), Vec3::ZERO, 0);
            if behind {
                conn.picture_from_behind(Vec3::ZERO, Vec3::ZERO);
            }
        };
        assert_ne!(own, 5);
        frame(&mut conn, 5, false); // watches another player
        frame(&mut conn, own, false); // sees itself lie there
        frame(&mut conn, 5, true); // third person
        frame(&mut conn, 5, false);
        frame(&mut conn, 5, false);
        let demo = cs_proto48::demo::parse_demo(&conn.stop_recording().unwrap().unwrap()).unwrap();
        let places: Vec<_> = demo.directory[1]
            .frames
            .iter()
            .filter_map(|f| match &f.data {
                cs_proto48::demo::DemoFrameData::ClientData(cd) => Some(cd.origin),
                _ => None,
            })
            .collect();
        // Every frame tells of the picture before it.
        assert_eq!(places, [server, server, predicted, predicted, server]);
    }

    /// Parses one inbound stream the way `handle_netchan` does: handle it, then archive it.
    fn gap121_feed(conn: &mut Connection<cs_transport::LoopbackEndpoint>, now: f64, bytes: &[u8]) {
        assert!(
            !conn.process_stream(now, bytes, bytes.len()),
            "fixture stream parses to its end"
        );
    }

    fn gap121_serverinfo_stream() -> Vec<u8> {
        let mut w = MsgWriter::new();
        cs_proto48::messages::write_svc_serverinfo(
            &mut w,
            &ServerInfoMsg {
                protocol: 48,
                spawn_count: 1,
                map_crc: 0x1234_5678,
                client_dll_md5: [0; 16],
                max_clients: 16,
                player_slot: 0,
                is_deathmatch: true,
                game_dir: "cstrike".into(),
                hostname: "Gap121".into(),
                map_path: "maps/de_dust2.bsp".into(),
                map_cycle: String::new(),
                vac_secure: false,
            },
        );
        w.into_bytes()
    }

    /// An empty uncompressed (`svc_packetentities`) or delta (`svc_deltapacketentities`)
    /// entity update: count 0, then the 16-bit zero terminator.
    fn gap121_entity_stream(delta: bool) -> Vec<u8> {
        if delta {
            vec![
                cs_proto48::messages::svc::DELTAPACKETENTITIES,
                0,
                0,
                0,
                0,
                0,
            ]
        } else {
            vec![cs_proto48::messages::svc::PACKETENTITIES, 0, 0, 0, 0]
        }
    }

    #[test]
    fn gap_121_mid_game_record_writes_loading_signon_then_waits_for_full_update() {
        use cs_proto48::demo::{DemoFrameData, parse_demo};
        let mut conn = connection();
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        // Sign-on: serverinfo, then a console print standing for the resource traffic.
        conn.state = ConnState::Signon;
        gap121_feed(&mut conn, 100.0, &gap121_serverinfo_stream());
        let mut pw = MsgWriter::new();
        cs_proto48::messages::write_svc_print(&mut pw, "signon resources\n");
        gap121_feed(&mut conn, 100.2, pw.as_slice());
        // The first uncompressed update ends the sign-on, but the client is active only from the
        // next frame on: what else this frame brings is spooled like the update itself.
        gap121_feed(&mut conn, 100.4, &gap121_entity_stream(false));
        assert_eq!(conn.state, ConnState::Signon);
        gap121_feed(&mut conn, 100.4, pw.as_slice());
        assert_eq!(conn.signon_spool.len(), 4);
        conn.begin_frame(100.5);
        assert_eq!(conn.state, ConnState::InGame);
        gap121_feed(&mut conn, 100.5, pw.as_slice());
        assert_eq!(conn.signon_spool.len(), 4);
        let pending_before = conn.chan.as_ref().unwrap().pending_reliable_bytes();

        // `record` typed in game.
        conn.start_recording("cstrike");
        assert!(conn.is_recording());
        // A delta update before the first full one is not recorded (it would open the demo
        // on a delta against a frame the file does not hold).
        let mut dw = MsgWriter::new();
        cs_proto48::messages::write_svc_print(&mut dw, "before full\n");
        gap121_feed(&mut conn, 110.0, dw.as_slice());
        gap121_feed(&mut conn, 110.1, &gap121_entity_stream(true));
        assert_eq!(
            conn.chan.as_ref().unwrap().pending_reliable_bytes(),
            pending_before,
            "no fullupdate before an uncompressed update arrives"
        );
        // The first uncompressed update after `record` is recorded and answered with
        // `fullupdate`, whose HUD resend follows into the demo.
        gap121_feed(&mut conn, 110.2, &gap121_entity_stream(false));
        assert!(
            conn.chan.as_ref().unwrap().pending_reliable_bytes() > pending_before,
            "fullupdate queued on the first uncompressed update"
        );
        let mut hw = MsgWriter::new();
        cs_proto48::messages::write_svc_print(&mut hw, "hud resend\n");
        gap121_feed(&mut conn, 110.3, hw.as_slice());

        let bytes = conn.stop_recording().unwrap().expect("demo bytes");
        let demo = parse_demo(&bytes).expect("valid HLDEMO v5");
        assert_eq!(demo.directory.len(), 2);
        let loading = &demo.directory[0];
        assert_eq!(loading.description, "LOADING");
        assert_eq!(loading.entry_type, 0);
        // serverinfo, print, the first entities and what came with them, then the terminator.
        assert_eq!(loading.frames.len(), 5);
        assert!(
            loading.frames[..4]
                .iter()
                .all(|f| f.frame_type_raw == 0 && matches!(f.data, DemoFrameData::NetMsg(_)))
        );
        assert!(matches!(loading.frames[4].data, DemoFrameData::NextSection));
        let play = &demo.directory[1];
        assert_eq!(play.description, "Playback");
        assert!(matches!(play.frames[0].data, DemoFrameData::DemoStart));
        let netmsgs: Vec<_> = play
            .frames
            .iter()
            .filter_map(|f| match &f.data {
                DemoFrameData::NetMsg(m) => Some(m.msg.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            netmsgs,
            vec![gap121_entity_stream(false), hw.as_slice().to_vec()],
            "only the full update and what follows are recorded"
        );
        assert!(matches!(
            play.frames.last().unwrap().data,
            DemoFrameData::NextSection
        ));

        // The result is a playable demo: the map comes from the spooled `svc_serverinfo`.
        let player = crate::demo::DemoPlayer::from_bytes(&bytes).expect("playable");
        assert_eq!(player.map_name(), "maps/de_dust2.bsp");
    }

    /// A client in the game with a sign-on in the spool, and a stream with a print.
    fn client_in_game() -> (Connection<cs_transport::LoopbackEndpoint>, Vec<u8>) {
        let mut conn = connection();
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        conn.state = ConnState::Signon;
        client_frame(&mut conn, 100.0, &gap121_serverinfo_stream());
        client_frame(&mut conn, 100.5, &gap121_entity_stream(false));
        conn.enter_game(100.5);
        let mut w = MsgWriter::new();
        cs_proto48::messages::write_svc_print(&mut w, "x\n");
        (conn, w.into_bytes())
    }

    /// The HUD takes a zoom with the server's message, the picture of the world with the start of
    /// the next frame (`CL_UpdateClientData`). Without a zoom both have `default_fov`.
    #[test]
    fn the_world_zooms_a_frame_after_the_hud() {
        let (mut conn, _) = client_in_game();
        conn.cvars.set("default_fov", "100").unwrap();
        conn.begin_frame(101.0);
        assert_eq!(conn.view_fov(), 100.0);
        conn.fx.hud.fov = 40;
        assert_eq!(
            (conn.fx.hud.field_of_view(100.0), conn.view_fov()),
            (40, 100.0)
        );
        conn.begin_frame(101.01);
        assert_eq!(conn.view_fov(), 40.0);
    }

    /// The order inside one frame of the game, its shared time and number, and the values that are
    /// one frame old: the camera of the last picture, the field of view.
    #[test]
    fn a_recording_has_the_frames_of_every_client_frame_in_their_order() {
        use cs_proto48::demo::{DemoFrameData, parse_demo};
        let (mut conn, print) = client_in_game();
        conn.fx.hud.fov = 40;
        conn.client_data = Some(GoldSrcClientData {
            origin: Vec3::new(7.0, 8.0, 9.0),
            weapons: 0xA000_0010,
            ..Default::default()
        });
        conn.note_client_command("+left".into());
        conn.start_recording("cstrike");
        conn.note_client_command("+attack".into());
        client_frame(&mut conn, 110.0, &gap121_entity_stream(false));
        let picture = DemoRefParams {
            vieworg: Vec3::new(1.0, 2.0, 3.0),
            cl_viewangles: Vec3::new(4.0, 5.0, 0.0),
            only_client_draw: 1,
            ..Default::default()
        };
        conn.picture_drawn(picture, Vec3::X, 7);
        client_frame(&mut conn, 110.5, &print);
        // A frame without a packet, and one with an empty one.
        conn.begin_frame(110.75);
        client_frame(&mut conn, 111.0, &[]);
        conn.note_client_command("-attack".into());

        let demo = parse_demo(&conn.stop_recording().unwrap().unwrap()).unwrap();
        assert_eq!(demo.header.map_name, "de_dust2");
        assert_eq!(demo.header.map_crc, 0x1234_5678);
        let play = &demo.directory[1];
        let order: Vec<_> = play
            .frames
            .iter()
            .map(|f| (f.frame_type_raw, f.time, f.frame))
            .collect();
        let expected = [
            (2, 0.0, 0),
            (3, 0.0, 0),
            (9, 0.0, 0),
            (4, 0.0, 0),
            (1, 0.0, 0),
            (9, 0.5, 1),
            (4, 0.5, 1),
            (1, 0.5, 1),
            (9, 0.75, 2),
            (4, 0.75, 2),
            (9, 1.0, 3),
            (4, 1.0, 3),
            (1, 1.0, 3),
            (3, 1.25, 4),
            (5, 1.25, 4),
        ];
        assert_eq!(order, expected);
        assert_eq!((play.track_time, play.frame_count), (1.25, 3));

        let data = |n: usize| &play.frames[n].data;
        assert_eq!(*data(1), DemoFrameData::ConsoleCommand("+attack".into()));
        assert_eq!(*data(13), DemoFrameData::ConsoleCommand("-attack".into()));
        let (DemoFrameData::ClientData(first), DemoFrameData::ClientData(second)) =
            (data(3), data(6))
        else {
            panic!("client data");
        };
        assert_eq!((first.fov, first.viewangles), (90.0, Vec3::ZERO));
        assert_eq!(first.origin, Vec3::new(7.0, 8.0, 9.0));
        assert_eq!(first.weapon_bits as u32, 0xA000_0010);
        assert_eq!(
            (second.fov, second.viewangles),
            (40.0, Vec3::new(4.0, 5.0, 0.0))
        );
        let (DemoFrameData::NetMsg(first), DemoFrameData::NetMsg(second)) = (data(4), data(7))
        else {
            panic!("network frames");
        };
        assert_eq!(first.info, no_picture());
        let r = &second.info.ref_params;
        assert_eq!(
            (r.vieworg, r.only_client_draw),
            (Vec3::new(1.0, 2.0, 3.0), 1)
        );
        assert_eq!((r.maxclients, r.viewentity, r.playernum), (16, 1, 0));
        assert_eq!((r.max_entities, r.hardware, r.viewsize), (2025, 1, 120.0));
        assert_eq!((second.info.view, second.info.viewmodel), (Vec3::X, 7));
    }

    /// `CL_Disconnect` stops the recording in the frame it happens in; the demo waits for the shell.
    #[test]
    fn a_disconnect_ends_the_recording() {
        use cs_proto48::demo::parse_demo;
        let (mut conn, print) = client_in_game();
        conn.start_recording("cstrike");
        client_frame(&mut conn, 110.0, &gap121_entity_stream(false));
        client_frame(&mut conn, 110.5, &print);
        conn.disconnect_with("over".into());
        assert!(!conn.is_recording());
        let demo = parse_demo(&conn.stop_recording().unwrap().unwrap()).unwrap();
        let last = demo.directory[1].frames.last().unwrap();
        assert_eq!((last.frame_type_raw, last.time, last.frame), (5, 0.5, 1));
        assert!(conn.stop_recording().unwrap().is_none());
    }

    #[test]
    fn gap_121_new_serverinfo_reopens_the_signon_spool() {
        let mut conn = connection();
        conn.state = ConnState::Signon;
        gap121_feed(&mut conn, 1.0, &gap121_serverinfo_stream());
        let mut pw = MsgWriter::new();
        cs_proto48::messages::write_svc_print(&mut pw, "old map\n");
        gap121_feed(&mut conn, 1.1, pw.as_slice());
        gap121_feed(&mut conn, 1.2, &gap121_entity_stream(false));
        conn.enter_game(1.3);
        assert_eq!(conn.signon_spool.len(), 3);
        // A level change while in game: the next serverinfo clears the spool first.
        gap121_feed(&mut conn, 50.0, &gap121_serverinfo_stream());
        assert_eq!(conn.signon_spool.len(), 1);
    }

    #[test]
    fn send_netchan_packet_packs_cmds_within_255_byte_limit() {
        let mut conn = connection();
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        let ucmd_schema = cs_proto48::delta::DeltaRegistry::cs16_default()
            .get("usercmd_t")
            .unwrap()
            .clone();
        conn.ctx.deltas.insert(ucmd_schema);
        for i in 0..16u8 {
            conn.queue_cmd(GoldSrcUserCmd {
                msec: 10 + i,
                viewangles: glam::Vec3::new((i as f32) * 3.1, (i as f32) * 19.7, (i as f32) * 1.3),
                forwardmove: 250.0 - (i as f32) * 15.0,
                sidemove: if i % 2 == 0 { 250.0 } else { -250.0 },
                upmove: (i as f32) * 12.0,
                buttons: 1u16 << (i % 12),
                impulse: 100 + i,
                weaponselect: i + 1,
                impact_index: i32::from(i) * 7,
                impact_position: glam::Vec3::new(i as f32, -(i as f32), (i as f32) * 2.0),
                ..Default::default()
            });
        }
        conn.send_netchan_packet(1.0);
        // Every command has its number (hw.dll `0x101a3a40`), so the ones the one-byte length
        // leaves no room for are lost, not sent later under a number of another command.
        assert!(conn.cmd_queue.is_empty());
        assert_eq!(conn.chan.as_ref().unwrap().outgoing_sequence, 17);
        assert!(conn.net_graph().command(15).held);
        assert!((100..400).contains(&conn.net_graph().command(16).bytes));
    }

    #[test]
    fn voice_waits_in_the_client_datagram_and_goes_whole_or_not_at_all() {
        let mut hub = LoopbackHub::new();
        let cfg = ConnectionConfig::new("t", 1, "0123456789abcdef0123456789abcdef");
        let mut conn = Connection::new(hub.connect(), PeerAddr::Loopback(0), cfg);
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        let mut bytes = || std::iter::from_fn(|| hub.recv()).last().unwrap().1.len();
        // The first packets have fewer backup commands.
        for i in 0..4 {
            conn.send_netchan_packet(0.5 + 0.1 * f64::from(i));
        }
        let empty = bytes();
        conn.send_voice_data(&[7; 100]);
        assert!(conn.voice_queued());
        conn.send_netchan_packet(1.1);
        assert_eq!(bytes(), empty + 103);
        assert!(!conn.voice_queued() && conn.datagram.is_empty());
        // The packet has 2048 bytes for moves and datagram together, after a header of 8.
        let room = 2048 - (empty - 8) - 3;
        conn.send_voice_data(&vec![7; room]);
        conn.send_netchan_packet(1.2);
        assert_eq!(bytes(), 8 + 2048);
        conn.send_voice_data(&vec![7; room + 1]);
        conn.send_netchan_packet(1.3);
        assert_eq!(bytes(), empty, "too long: lost with everything beside it");
        assert!(conn.datagram.is_empty());
        // `cls.datagram` has 6000 bytes; a frame that does not fit is the one that is lost.
        conn.send_voice_data(&[7; 4000]);
        conn.send_voice_data(&[7; 1994]);
        assert_eq!(conn.datagram.len(), 4003);
        conn.send_voice_data(&[7; 1993]);
        assert_eq!(conn.datagram.len(), 5999);
        conn.send_voice_data(&[7; 4097]);
        assert_eq!(conn.datagram.len(), 5999);
    }

    #[test]
    fn the_game_is_told_of_voice_modenable_and_mutes_when_it_has_them_wrong() {
        let mut conn = connection();
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        conn.state = ConnState::InGame;
        let vban = |text: &str| {
            let mut w = MsgWriter::new();
            write_clc_stringcmd(&mut w, text);
            w.into_bytes()
        };
        let reliable = |conn: &Connection<_>| conn.chan.as_ref().unwrap().pending_reliable_bytes();
        let mask = |banned: i32| SvcMessage::UserMsg {
            id: 146,
            name: "VoiceMask".to_string(),
            decoded: CsUserMsg::VoiceMask {
                audible_mask: 0,
                server_banned_mask: banned,
                server_mod_enable: None,
            },
        };
        for slot in [0, 2] {
            conn.userinfos.insert(slot, "\\name\\x".to_string());
        }
        conn.begin_frame(1.0);
        conn.voice_frame();
        assert_eq!(reliable(&conn), 0, "the first check comes after a second");
        conn.begin_frame(1.01);
        conn.voice_frame();
        let one = reliable(&conn);
        assert_eq!(one, "VModEnable 1".len() + 2);
        assert!(conn.datagram.is_empty(), "no mutes on either side");
        conn.begin_frame(3.0);
        conn.voice_frame();
        assert_eq!(reliable(&conn), one, "the game knows");
        // Slot 5 is empty: only the player that is there counts.
        conn.set_voice_bans(0b10_0100);
        conn.begin_frame(4.0);
        conn.voice_frame();
        assert!(conn.datagram.is_empty(), "exactly a second is not enough");
        conn.begin_frame(4.1);
        conn.voice_frame();
        assert_eq!(conn.datagram, vban("vban 4"));
        conn.datagram.clear();
        conn.handle_svc(mask(4), 4.2);
        conn.begin_frame(5.2);
        conn.voice_frame();
        assert!(conn.datagram.is_empty(), "the server confirmed the mute");
        // The mask has no third field, so `VModEnable` goes out again.
        assert_eq!(reliable(&conn), 2 * one);
        // `ReqState` asks for both, whatever they are.
        conn.sync_voice_state(true);
        assert_eq!(reliable(&conn), 3 * one);
        assert_eq!(conn.datagram, vban("vban 4"));
        conn.datagram.clear();
        conn.voice_bans_changed(0);
        assert_eq!(conn.datagram, vban("vban 0"), "unmuting does not wait");
    }

    /// Seen on the wire of a join: `VModEnable 1` is ahead of the `specmode` that `ResetHUD` and
    /// `InitHUD` set off, because the first update already starts the check.
    #[test]
    fn the_voice_state_is_told_from_the_first_update_of_a_map_on() {
        let mut conn = connection();
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        conn.state = ConnState::Signon;
        let reliable = |conn: &Connection<_>| conn.chan.as_ref().unwrap().pending_reliable_bytes();
        conn.begin_frame(5.0);
        conn.voice_frame();
        assert_eq!(reliable(&conn), 0, "still loading");
        conn.frames.clock.time = 3.0;
        conn.begin_frame(5.1);
        conn.voice_frame();
        assert_eq!(reliable(&conn), 0, "the clock runs, no update yet");
        conn.frames.clock.mtime[0] = 40.0;
        conn.begin_frame(5.2);
        conn.voice_frame();
        assert_eq!(reliable(&conn), "VModEnable 1".len() + 2);
    }

    /// `ResetHUD` finds the mode of the packet before, `InitHUD` has just forgotten it.
    #[test]
    fn every_hud_reset_is_told_with_the_mode_it_found() {
        let mut conn = connection();
        let hud = |name: &str, decoded: CsUserMsg| SvcMessage::UserMsg {
            id: 79,
            name: name.to_string(),
            decoded,
        };
        conn.handle_svc(hud("ResetHUD", CsUserMsg::ResetHud), 0.0);
        conn.handle_svc(hud("InitHUD", CsUserMsg::InitHud), 0.0);
        assert_eq!(conn.take_spectator_resets(), [0, 0], "the join");
        assert!(conn.take_spectator_resets().is_empty());
        conn.client_data = Some(GoldSrcClientData {
            iuser1: 4,
            ..Default::default()
        });
        conn.handle_svc(hud("ResetHUD", CsUserMsg::ResetHud), 1.0);
        conn.handle_svc(hud("InitHUD", CsUserMsg::InitHud), 1.0);
        assert_eq!(conn.take_spectator_resets(), [4, 0]);
        for _ in 0..200 {
            conn.handle_svc(hud("ResetHUD", CsUserMsg::ResetHud), 2.0);
        }
        assert_eq!(conn.take_spectator_resets().len(), 64);
    }

    #[test]
    fn setangle_and_console_lines_drain_past_ring_capacity() {
        let mut conn = connection();
        conn.handle_svc(
            SvcMessage::SetAngle(glam::Vec3::new(12.5, 90.0, f32::NAN)),
            0.0,
        );
        conn.handle_svc(SvcMessage::AddAngle(15.0), 0.0);
        assert_eq!(
            conn.take_view_angle_updates(),
            vec![
                ViewAngleUpdate::Set(glam::Vec3::new(12.5, 90.0, 0.0)),
                ViewAngleUpdate::AddYaw(15.0),
            ]
        );
        assert!(conn.take_view_angle_updates().is_empty());

        for i in 0..(CONSOLE_LOG_CAPACITY + 20) {
            conn.handle_svc(SvcMessage::Print(format!("line {i}\n")), 0.0);
        }
        let drained = conn.take_console_lines();
        assert_eq!(drained.len(), CONSOLE_LOG_CAPACITY + 20);
        assert_eq!(drained.last().map(String::as_str), Some("line 275"));
        conn.handle_svc(SvcMessage::Print("after full\n".to_string()), 0.0);
        assert_eq!(conn.take_console_lines(), vec!["after full".to_string()]);
    }

    #[test]
    fn packets_after_the_goodbye_are_thrown_away() {
        let mut conn = connection();
        conn.disconnect_with("bye".to_string());
        conn.handle_datagram(&[1, 0, 0, 0, 0, 0, 0, 0, 2], 0.1);
        assert_eq!(conn.stats().parse_errors, 0);
    }

    #[test]
    fn printed_pieces_make_one_line_until_its_newline() {
        let mut conn = connection();
        for piece in ["# 1 \"a\" 2 BOT", "   0", " 00:05\n", "\n", "1 users"] {
            conn.handle_svc(SvcMessage::Print(piece.to_string()), 0.0);
        }
        conn.end_print_line();
        assert_eq!(
            conn.take_console_lines(),
            ["# 1 \"a\" 2 BOT   0 00:05", "", "1 users"]
        );
    }

    #[test]
    fn pieces_are_128_long_until_the_client_is_in_the_game() {
        let mut conn = connection();
        conn.set_cvar("cl_dlmax", "512");
        conn.state = ConnState::Signon;
        assert_eq!(conn.piece_size(), 128);
        conn.state = ConnState::InGame;
        for (asked, size) in [("512", 512), ("15", 256), ("20", 20), ("5000", 1024)] {
            conn.set_cvar("cl_dlmax", asked);
            assert_eq!(conn.piece_size(), size, "{asked}");
        }
    }

    #[test]
    fn the_net_graph_hears_of_every_update_and_command() {
        use cs_proto48::messages::{
            write_svc_choke, write_svc_clientdata, write_svc_packetentities_delta, write_svc_time,
        };

        let mut conn = connection();
        conn.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        let reg = cs_proto48::delta::DeltaRegistry::cs16_default();
        conn.ctx.deltas = reg.clone();
        conn.state = ConnState::InGame;
        conn.queue_cmd(GoldSrcUserCmd::default());
        conn.queue_cmd(GoldSrcUserCmd::default());
        conn.send_netchan_packet(1.0);
        assert!(conn.net_graph().command(1).held);
        assert!(!conn.net_graph().command(2).held && conn.net_graph().command(2).bytes > 0);

        // The update answers the second command after 40 ms.
        let mut srv = NetChan::new(FRAGMENT_S2C_MAX_SIZE);
        srv.incoming_sequence = 2;
        let mut update = |choked: bool| {
            let mut w = MsgWriter::new();
            write_svc_time(&mut w, 1.04);
            if choked {
                write_svc_choke(&mut w);
            }
            let schema = reg.get("clientdata_t").unwrap();
            write_svc_clientdata(&mut w, schema, None, &GoldSrcClientData::default(), 1.04);
            srv.build_packet(&w.into_bytes())
        };
        let first = update(false);
        let _lost = update(false);
        let third = update(true);
        conn.handle_datagram(&first, 1.04);
        let seen = *conn.net_graph().update(1);
        assert_eq!(usize::from(seen.bytes), first.len());
        assert!(seen.load.client > 0 && (seen.latency - 0.04).abs() < 1e-6);
        assert!(seen.refused && !seen.lost, "it had no entities");
        conn.handle_datagram(&third, 1.06);
        assert!(conn.net_graph().update(2).lost);
        assert!(conn.net_graph().update(3).choked);

        // Entities against an update nobody has.
        let none: BTreeMap<u16, (u8, cs_proto48::delta::DeltaRecord)> = BTreeMap::new();
        let mut w = MsgWriter::new();
        write_svc_packetentities_delta(&mut w, &reg, 32, 99, &none, &none, &[], 1.06);
        let refused = srv.build_packet(&w.into_bytes());
        conn.handle_datagram(&refused, 1.08);
        let seen = conn.net_graph().update(4);
        assert!(seen.refused && seen.load.entities > 0);
    }

    #[test]
    fn gap_229_connreject_and_redirect_replies_drive_the_connection_state() {
        use cs_proto48::handshake::{encode_s2c_badpassword, encode_s2c_redirect};
        let mut conn = connection();
        conn.state = ConnState::AwaitConnection;
        conn.handle_connectionless(&encode_s2c_badpassword());
        assert_eq!(
            conn.state,
            ConnState::Rejected(BAD_PASSWORD_REJECT_REASON.to_string())
        );

        let mut conn = connection();
        conn.state = ConnState::AwaitConnection;
        conn.handle_connectionless(&encode_s2c_redirect("203.0.113.9:27016"));
        assert_eq!(conn.state, ConnState::Redirect("203.0.113.9:27016".into()));
        assert!(conn.state.is_terminal());

        // A target that could smuggle a second console command is refused.
        let mut conn = connection();
        conn.state = ConnState::AwaitConnection;
        conn.handle_connectionless(&encode_s2c_redirect("1.2.3.4;quit"));
        assert!(matches!(conn.state, ConnState::Rejected(_)));

        // Only while connecting: a stray reject in game changes nothing.
        let mut conn = connection();
        conn.state = ConnState::InGame;
        conn.handle_connectionless(&encode_s2c_badpassword());
        assert_eq!(conn.state, ConnState::InGame);
    }
}

#[cfg(test)]
mod gap_107_tests {
    use super::*;
    use cs_transport::LoopbackHub;

    fn connection() -> Connection<cs_transport::LoopbackEndpoint> {
        let hub = LoopbackHub::new();
        let cfg = ConnectionConfig::new("t", 1, "0123456789abcdef0123456789abcdef");
        Connection::new(hub.connect(), PeerAddr::Loopback(0), cfg)
    }

    /// A sender who is faster than the reader would keep the program in one frame for ever.
    #[test]
    fn a_flood_of_packets_does_not_keep_a_frame() {
        struct Flood(u32);
        impl PacketTransport for Flood {
            fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
                self.0 += 1;
                (self.0 < 100_000).then(|| (PeerAddr::Loopback(self.0 % 2), vec![9; 3]))
            }
            fn send(&mut self, _: PeerAddr, _: &[u8]) -> Result<(), cs_transport::TransportError> {
                Ok(())
            }
        }
        let cfg = ConnectionConfig::new("t", 1, "0123456789abcdef0123456789abcdef");
        let mut conn = Connection::new(Flood(0), PeerAddr::Loopback(0), cfg);
        conn.connect();
        conn.pump(1.0);
        let first = conn.transport.0;
        assert!((1000..5000).contains(&first), "{first}");
        conn.pump(1.1);
        assert!(conn.transport.0 > first);
    }

    /// A packed file of nothing is a hundred bytes on the way and 64 KB here.
    #[test]
    fn sprays_nobody_asked_for_fill_no_memory() {
        let mut c = connection();
        for n in 0..3000u32 {
            let data = n.to_le_bytes();
            let name = format!("!MD5{}", cs_proto48::crypto::md5_hex(&data));
            let mut stream = format!("{name}\0uncompressed\0").into_bytes();
            stream.extend(4u32.to_le_bytes());
            stream.extend(data);
            c.on_file_stream(&stream, 1.0);
        }
        let kept = c.fx.hud.custom_sprays.len();
        assert!((1..=1024).contains(&kept), "{kept}");
    }

    #[test]
    fn gap_107_sv_version_reports_build_10210() {
        let c = connection();
        assert_eq!(c.cvar_report("sv_version"), "1.1.2.2/Stdio,48,10210");
        assert_eq!(c.cvar_report("SV_VERSION"), "1.1.2.2/Stdio,48,10210");
    }

    #[test]
    fn gap_107_cmdrate_and_updaterate_defaults_come_from_dll_registration() {
        // hw.dll: `cl_cmdrate` (0x1031a080) and `cl_updaterate` (0x1031a15c) both register "60".
        let c = connection();
        assert_eq!(c.cvar_report("cl_cmdrate"), "60");
        assert_eq!(c.cvar_report("cl_updaterate"), "60");
    }

    #[test]
    fn gap_107_engine_cvars_beyond_the_connection_table_are_answered() {
        let c = connection();
        assert!(c.cvars().find("fps_override").is_none());
        assert_eq!(c.cvar_report("fps_max"), "100");
        assert_eq!(c.cvar_report("fps_override"), "0");
        assert_eq!(c.cvar_report("gamma"), "2.2");
        assert_eq!(c.cvar_report("brightness"), "0.0");
        assert_eq!(c.cvar_report("no_such_cvar_at_all"), "Bad CVAR request");
        assert_eq!(c.cvar_report(&"x".repeat(255)), "Bad CVAR request");
    }

    #[test]
    fn gap_107_privileged_server_only_and_protected_flags_answer_like_retail() {
        let mut c = connection();
        c.cvars.register("t_priv", "1", CVAR_PRIVILEGED);
        c.cvars
            .register("t_both", "1", CVAR_PRIVILEGED | CVAR_PROTECTED);
        c.cvars
            .register("t_srv", "1", CVAR_SERVER_ONLY | CVAR_PROTECTED);
        c.cvars.register("t_prot", "1", CVAR_PROTECTED);
        assert_eq!(c.cvar_report("t_priv"), "CVAR is privileged");
        assert_eq!(c.cvar_report("t_both"), "CVAR is privileged");
        assert_eq!(c.cvar_report("t_srv"), "CVAR is server-only");
        assert_eq!(c.cvar_report("t_prot"), "CVAR is protected");
        // Engine `sv_*` cvars are `FCVAR_SERVER`; game-DLL `mp_*` cvars do not exist client-side.
        assert_eq!(c.cvar_report("sv_gravity"), "CVAR is server-only");
        assert_eq!(c.cvar_report("mp_timelimit"), "Bad CVAR request");
    }

    #[test]
    fn gap_034_set_userinfo_live_propagates_non_cvar_setinfo_keys() {
        let mut c = connection();
        c.chan = Some(NetChan::new(FRAGMENT_C2S_SIZE));
        c.state = ConnState::InGame;

        c.set_userinfo_live("_pw", "secret");
        c.set_userinfo_live("_ah", "0");
        assert_eq!(c.userinfo().get("_pw"), Some("secret"));
        assert_eq!(c.userinfo().get("_ah"), Some("0"));
        // Repeat identical call (as `execute_local` + `take_dirty_userinfo`) must not duplicate wire sends.
        c.set_userinfo_live("_pw", "secret");
        c.execute_local("setinfo _pw secret");
        // Removing `_pw` via empty value removes from local userinfo and sends clear once.
        c.set_userinfo_live("_pw", "");
        assert_eq!(c.userinfo().get("_pw"), None);

        let pkt = c.chan.as_mut().unwrap().build_packet(&[]);
        let mut srv_chan = NetChan::new(FRAGMENT_C2S_SIZE);
        let incoming = srv_chan.process_packet(&pkt).unwrap().unwrap();
        let mut sent = Vec::new();
        let mut r = cs_proto48::bitbuf::MsgReader::new(&incoming.payload);
        while r.remaining() > 0 {
            if r.read_u8().unwrap() == cs_proto48::messages::clc::STRINGCMD {
                sent.push(r.read_str().unwrap());
            } else {
                break;
            }
        }
        assert_eq!(
            sent,
            vec![
                "setinfo \"_pw\" \"secret\"\n".to_string(),
                "setinfo \"_ah\" \"0\"\n".to_string(),
                "setinfo \"_pw\" \"\"\n".to_string(),
            ],
            "connected set_userinfo_live must emit exact deduplicated clc_stringcmd wire frames"
        );
    }
}
