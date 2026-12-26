//! Client-side GoldSrc `HLDEMO` Protocol 5 recording, playback, `timedemo`, and seeking.
//!
//! Works platform-freely on both native and `wasm32-unknown-unknown`.

use std::collections::{BTreeMap, VecDeque};

use cs_proto48::bitbuf::ProtoError;
use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState, GoldSrcWeaponData};
use cs_proto48::demo::{
    DEMO_PROTOCOL, DemoClientData, DemoDirectoryEntry, DemoEvent, DemoFile, DemoFrame,
    DemoFrameData, DemoHeader, DemoMoveVars, DemoNetMsgFrame, DemoNetMsgInfo, DemoUserCmd,
    parse_demo, write_demo,
};
use cs_proto48::event::EventArgs;
use cs_proto48::messages::{
    MoveVarsMsg, ServerInfoMsg, SvcMessage, SvcParseContext, drc, parse_svc_stream_partial,
};
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

use crate::commands::{FilteredCommands, stufftext_allowed};
use crate::connection::ViewAngleUpdate;
use crate::cvars::ClientCvars;
use crate::events::{FiredEvent, FxEnv, watched_player};
use crate::frames::ClientFrames;
use crate::hud::{ClientEffects, HudClientData, HudState};
use crate::precache::PrecacheTables;
use crate::predict::PredictedSound;
use crate::sound::{SoundCommand, SoundStart};
use crate::tempents::{FxWorld, NoWorld};
use crate::weapons_predict::DEFAULT_FOV;

const KEYFRAME_INTERVAL_SECS: f64 = 2.0;
/// With more, every second one goes and the next ones are twice as far apart.
const MAX_KEYFRAMES: usize = 256;
const MAX_DEMO_CONSOLE_LINES: usize = 256;

/// Live `.dem` recorder fed from inbound `svc_*` packets.
#[derive(Debug, Clone)]
pub struct DemoRecorder {
    map_name: String,
    game_dir: String,
    map_crc: u32,
    net_protocol: i32,
    start_time: Option<f64>,
    signon_frames: Vec<DemoFrame>,
    playback_frames: Vec<DemoFrame>,
    signon_complete: bool,
    frame_counter: i32,
    /// The frame clock of a `record` typed in game; without one every frame gets a number of its
    /// own (the recorders of the servers).
    host: Option<HostClock>,
    /// `record <name> <cd>`: the track that plays along, -1 for none.
    cd_track: i32,
    /// A mid-game `record`: nothing but the signon section is written until the first
    /// uncompressed (non-delta) entity update arrives, so playback never starts on a delta
    /// against a frame the demo does not hold.
    waiting_full_update: bool,
}

/// The clock of a recording (hw.dll `0x1140e6cc`, `0x1140e6d0`): all frames written in one frame of
/// the game have its time and number, both counted from the frame that began the recording.
#[derive(Debug, Clone, Copy, Default)]
struct HostClock {
    start: f64,
    base: i32,
    now: f64,
    frame: i32,
    /// How long the last frame of the game took.
    frametime: f64,
}

impl HostClock {
    fn stamp(&self) -> (f32, i32) {
        // The original subtracts floats.
        (
            (self.now as f32 - self.start as f32).max(0.0),
            self.frame.wrapping_sub(self.base),
        )
    }
}

/// The signon messages (`svc_serverinfo` .. the first full update) of the current connection
/// as `DEMO_STARTUP` frames. The retail engine spools them into `demoheader.dmf` for every
/// connection (`CL_ParseServerInfo` reopens the file) so that `record` typed in game can still
/// write the `LOADING` section of the `.dem`.
#[derive(Debug, Clone, Default)]
pub struct SignonSpool {
    frames: Vec<DemoFrame>,
    /// The start of the last recording, 0 before the first one: the spool uses the same clock.
    clock: HostClock,
}

impl SignonSpool {
    /// `CL_ParseServerInfo`: the header file is reopened empty.
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// A new frame of the game: `realtime` and `host_framecount`.
    pub fn begin_host_frame(&mut self, now: f64, frame: i32) {
        (self.clock.now, self.clock.frame) = (now, frame);
    }

    /// Appends one raw `svc_*` stream (type 0, time, frame, netmsg info, sequence block, data;
    /// hw.dll `0x1019c970`).
    pub fn record(&mut self, raw_svc_bytes: &[u8], info: DemoNetMsgInfo, seq: [i32; 7]) {
        if raw_svc_bytes.is_empty() {
            return;
        }
        let (time, frame) = self.clock.stamp();
        self.frames
            .push(netmsg_frame(0, time, frame, raw_svc_bytes, info, seq));
    }

    /// `record` ends the section in the spool itself (hw.dll `0x1019a740`), so a second recording
    /// of the same connection has two of these frames.
    fn end_section(&mut self) {
        let (time, frame) = self.clock.stamp();
        self.frames.push(DemoFrame {
            frame_type_raw: 5,
            time,
            frame,
            data: DemoFrameData::NextSection,
        });
    }

    /// The frame that begins a recording is number 0 at time 0 from now on.
    pub fn start_at(&mut self, now: f64, frame: i32) {
        (self.clock.start, self.clock.base) = (now, frame);
        self.begin_host_frame(now, frame);
    }
}

/// What a network frame tells of the picture before the first one was drawn: nothing (hw.dll
/// `0x1145e700`).
pub(crate) fn no_picture() -> DemoNetMsgInfo {
    DemoNetMsgInfo {
        movevars: DemoMoveVars {
            gravity: 0.0,
            stopspeed: 0.0,
            maxspeed: 0.0,
            spectatormaxspeed: 0.0,
            accelerate: 0.0,
            airaccelerate: 0.0,
            wateraccelerate: 0.0,
            friction: 0.0,
            edgefriction: 0.0,
            waterfriction: 0.0,
            entgravity: 0.0,
            bounce: 0.0,
            stepsize: 0.0,
            maxvelocity: 0.0,
            zmax: 0.0,
            wave_height: 0.0,
            footsteps: 0,
            sky_name: String::new(),
            rollangle: 0.0,
            rollspeed: 0.0,
            skycolor: [0.0; 3],
            skyvec: [0.0; 3],
        },
        ..Default::default()
    }
}

fn netmsg_frame(
    frame_type_raw: u8,
    time: f32,
    frame: i32,
    raw_svc_bytes: &[u8],
    info: DemoNetMsgInfo,
    sequences: [i32; 7],
) -> DemoFrame {
    DemoFrame {
        frame_type_raw,
        time,
        frame,
        data: DemoFrameData::NetMsg(Box::new(DemoNetMsgFrame {
            info,
            incoming_sequence: sequences[0],
            incoming_acknowledged: sequences[1],
            incoming_reliable_acknowledged: sequences[2],
            incoming_reliable_sequence: sequences[3],
            outgoing_sequence: sequences[4],
            reliable_sequence: sequences[5],
            last_reliable_sequence: sequences[6],
            msg: raw_svc_bytes.to_vec(),
        })),
    }
}

impl DemoRecorder {
    pub fn new(
        map_name: impl Into<String>,
        game_dir: impl Into<String>,
        map_crc: u32,
        net_protocol: i32,
    ) -> Self {
        Self {
            map_name: map_name.into(),
            game_dir: game_dir.into(),
            map_crc,
            net_protocol,
            start_time: None,
            signon_frames: Vec::new(),
            playback_frames: Vec::new(),
            signon_complete: false,
            frame_counter: 0,
            host: None,
            cd_track: -1,
            waiting_full_update: false,
        }
    }

    /// `CL_Record_f` typed in game (hw.dll `0x1019a740`): the `LOADING` section is the spooled
    /// signon followed by a `DEMO_NEXT_SECTION` frame, and the `Playback` section opens with a
    /// `DEMO_START` frame (`type 2, time, frame`). Network frames wait for the first full entity
    /// update (see [`Self::release_full_update_wait`]) so the demo never opens on a delta.
    pub fn from_spool(
        map_name: impl Into<String>,
        game_dir: impl Into<String>,
        map_crc: u32,
        net_protocol: i32,
        cd_track: i32,
        spool: &mut SignonSpool,
    ) -> Self {
        spool.end_section();
        let mut rec = Self::new(map_name, game_dir, map_crc, net_protocol);
        rec.signon_frames = spool.frames.clone();
        rec.signon_complete = true;
        rec.cd_track = cd_track;
        let HostClock { now, frame, .. } = spool.clock;
        rec.host = Some(HostClock::default());
        rec.start_at(now, frame);
        rec.push(now, 2, DemoFrameData::DemoStart);
        rec.waiting_full_update = true;
        rec
    }

    /// The frame that begins the recording: `record` runs before anything else in it.
    pub fn start_at(&mut self, now: f64, frame: i32) {
        if let Some(host) = &mut self.host {
            *host = HostClock {
                start: now,
                base: frame,
                now,
                frame,
                frametime: 0.0,
            };
        }
    }

    /// A new frame of the game: `realtime` and `host_framecount`.
    pub fn begin_host_frame(&mut self, now: f64, frame: i32) {
        if let Some(host) = &mut self.host {
            host.frametime = (now - host.now).max(0.0);
            (host.now, host.frame) = (now, frame);
        }
    }

    /// `stop` is typed between two frames of ours but runs at the start of the next one in the
    /// original.
    pub fn stop_in_next_frame(&mut self) {
        if let Some(host) = &mut self.host {
            host.now += host.frametime;
            host.frame = host.frame.wrapping_add(1);
        }
    }

    fn stamp(&mut self, now: f64) -> (f32, i32) {
        if let Some(host) = &self.host {
            return host.stamp();
        }
        let time = self.rel_time(now);
        let frame = self.frame_counter;
        self.frame_counter = self.frame_counter.saturating_add(1);
        (time, frame)
    }

    /// Appends a frame of the `Playback` section.
    fn push(&mut self, now: f64, frame_type_raw: u8, data: DemoFrameData) {
        let (time, frame) = self.stamp(now);
        self.playback_frames.push(DemoFrame {
            frame_type_raw,
            time,
            frame,
            data,
        });
    }

    /// True while a mid-game recording still waits for its first full entity update.
    pub fn is_waiting_full_update(&self) -> bool {
        self.waiting_full_update
    }

    /// The first uncompressed entity update arrived: packets are recorded from now on.
    pub fn release_full_update_wait(&mut self) {
        self.waiting_full_update = false;
    }

    pub fn set_map_info(&mut self, map_name: &str, game_dir: &str, map_crc: u32) {
        // `record` has written the header already.
        if self.host.is_some() {
            return;
        }
        if !map_name.is_empty() {
            self.map_name = map_name.to_string();
        }
        if !game_dir.is_empty() {
            self.game_dir = game_dir.to_string();
        }
        if map_crc != 0 {
            self.map_crc = map_crc;
        }
    }

    fn rel_time(&mut self, now: f64) -> f32 {
        let base = *self.start_time.get_or_insert(now);
        (now - base).max(0.0) as f32
    }

    pub fn mark_signon_complete(&mut self, now: f64) {
        if self.signon_complete {
            return;
        }
        self.signon_complete = true;
        if !self.signon_frames.is_empty() {
            let t = self.rel_time(now);
            self.signon_frames.push(DemoFrame {
                frame_type_raw: 5,
                time: t,
                frame: self.frame_counter,
                data: DemoFrameData::NextSection,
            });
        }
    }

    pub fn record_svc_packet(
        &mut self,
        now: f64,
        is_signon: bool,
        raw_svc_bytes: &[u8],
        info: DemoNetMsgInfo,
        sequences: [i32; 7],
    ) {
        // The original writes a packet without messages too (hw.dll `0x1019c840`).
        if (raw_svc_bytes.is_empty() && self.host.is_none()) || self.waiting_full_update {
            return;
        }
        let (time, frame_num) = self.stamp(now);
        let signon = is_signon && !self.signon_complete;
        let frame = netmsg_frame(
            u8::from(!signon),
            time,
            frame_num,
            raw_svc_bytes,
            info,
            sequences,
        );
        if signon {
            self.signon_frames.push(frame);
        } else {
            self.playback_frames.push(frame);
        }
    }

    /// The name of a command of the client DLL that ran (hw.dll `0x1019a6a0`).
    pub fn record_console_command(&mut self, now: f64, cmd: &str) {
        self.push(now, 3, DemoFrameData::ConsoleCommand(cmd.to_string()));
    }

    pub fn record_client_data(&mut self, now: f64, cd: DemoClientData) {
        self.push(now, 4, DemoFrameData::ClientData(cd));
    }

    /// An animation of the gun the client asked the engine for (hw.dll `0x101986d0`).
    pub fn record_weapon_anim(&mut self, now: f64, anim: i32, body: i32) {
        self.push(now, 7, DemoFrameData::WeaponAnim { anim, body });
    }

    /// A sound of the player's movement (hw.dll `0x10198bf0`).
    pub fn record_sound(&mut self, now: f64, sound: &PredictedSound) {
        self.push(
            now,
            8,
            DemoFrameData::Sound {
                channel: sound.channel,
                sample: sound.sample.clone().into_bytes(),
                // The original writes the volume first, but its reader (`0x10198920`) takes the
                // first number for the attenuation, and the fields are named after the reader.
                attenuation: sound.volume,
                volume: sound.attenuation,
                flags: sound.flags,
                pitch: sound.pitch,
            },
        );
    }

    /// The zoom of the client DLL (`Demo_WriteBuffer`, hw.dll `0x10197f70`; client.dll
    /// `0x100506a0`): kind 1 and `g_lastFOV`.
    pub fn record_zoom(&mut self, now: f64, zoom: f32) {
        let mut data = 1i32.to_le_bytes().to_vec();
        data.extend(zoom.to_le_bytes());
        self.push(now, 9, DemoFrameData::DemoBuffer(data));
    }

    /// Records a GoldSrc `DemoFrameData::Event` (opcode 6) frame (e.g. a locally predicted
    /// weapon/effect event fired during `cl_lw 1` gameplay).
    pub fn record_event(&mut self, now: f64, event: DemoEvent) {
        self.push(now, 6, DemoFrameData::Event(event));
    }

    pub fn frame_count(&self) -> usize {
        self.signon_frames.len() + self.playback_frames.len()
    }

    pub fn finish(mut self) -> Result<Vec<u8>, ProtoError> {
        let last_t = self
            .playback_frames
            .last()
            .or_else(|| self.signon_frames.last())
            .map(|f| f.time)
            .unwrap_or(0.0);
        let (last_t, last_frame) = match &self.host {
            Some(host) => host.stamp(),
            None => (last_t, self.frame_counter),
        };

        if !self.playback_frames.is_empty()
            && !matches!(
                self.playback_frames.last().map(|f| &f.data),
                Some(DemoFrameData::NextSection)
            )
        {
            self.playback_frames.push(DemoFrame {
                frame_type_raw: 5,
                time: last_t,
                frame: last_frame,
                data: DemoFrameData::NextSection,
            });
        }

        let mut directory = Vec::new();
        if !self.signon_frames.is_empty() {
            if !matches!(
                self.signon_frames.last().map(|f| &f.data),
                Some(DemoFrameData::NextSection)
            ) {
                let st = self.signon_frames.last().map(|f| f.time).unwrap_or(0.0);
                self.signon_frames.push(DemoFrame {
                    frame_type_raw: 5,
                    time: st,
                    frame: self.frame_counter,
                    data: DemoFrameData::NextSection,
                });
            }
            directory.push(DemoDirectoryEntry {
                entry_type: 0,
                description: "LOADING".into(),
                flags: 0,
                cd_track: self.cd_track,
                track_time: 0.0,
                frame_count: 0,
                offset: 0,
                file_length: 0,
                frames: self.signon_frames,
            });
        }

        let play_frames = if self.playback_frames.is_empty() {
            vec![DemoFrame {
                frame_type_raw: 5,
                time: 0.0,
                frame: 0,
                data: DemoFrameData::NextSection,
            }]
        } else {
            self.playback_frames
        };
        directory.push(DemoDirectoryEntry {
            entry_type: 1,
            description: "Playback".into(),
            flags: 0,
            cd_track: self.cd_track,
            track_time: last_t,
            // The network frames only.
            frame_count: play_frames.iter().filter(|f| f.frame_type_raw == 1).count() as i32,
            offset: 0,
            file_length: 0,
            frames: play_frames,
        });

        let demo = DemoFile {
            header: DemoHeader {
                demo_protocol: DEMO_PROTOCOL,
                net_protocol: self.net_protocol,
                map_name: self.map_name,
                game_dir: self.game_dir,
                map_crc: self.map_crc,
                directory_offset: 0,
            },
            directory,
        };
        write_demo(&demo)
    }
}

/// Queue of demo filenames for `startdemos` / `demos`.
#[derive(Debug, Default, Clone)]
pub struct DemoPlaylist {
    demos: Vec<String>,
    index: usize,
}

impl DemoPlaylist {
    pub fn start(&mut self, names: Vec<String>) -> Option<&str> {
        self.demos = names;
        self.index = 0;
        self.current()
    }

    pub fn current(&self) -> Option<&str> {
        self.demos.get(self.index).map(String::as_str)
    }

    pub fn advance(&mut self) -> Option<&str> {
        if self.demos.is_empty() {
            return None;
        }
        self.index = (self.index + 1) % self.demos.len();
        self.current()
    }

    pub fn clear(&mut self) {
        self.demos.clear();
        self.index = 0;
    }
}

#[derive(Debug, Clone)]
struct TimelineFrame {
    /// Where the section of the frame starts.
    section_start: f64,
    time: f64,
    frame: DemoFrame,
}

#[derive(Debug, Clone)]
struct DemoSnapshotState {
    ctx: SvcParseContext,
    frames: ClientFrames,
    precache: PrecacheTables,
    fx: ClientEffects,
    latest_entities: BTreeMap<u16, GoldSrcEntityState>,
    server_info: Option<ServerInfoMsg>,
    movevars: Option<MoveVarsMsg>,
    client_data: Option<GoldSrcClientData>,
    weapon_data: BTreeMap<u8, GoldSrcWeaponData>,
    userinfos: BTreeMap<u8, String>,
    view_angles: Option<Vec3>,
    view_entity: Option<u16>,
    latest_cmd: Option<DemoUserCmd>,
    demo_client_data: Option<DemoClientData>,
    /// The last recorded client data as the HUD took it.
    hud_client_data: Option<HudClientData>,
    /// The zoom of the recording client (`Demo_ReadBuffer` kind 1).
    zoom: f32,
    /// `scr_fov`: the field of view of the picture of the world.
    view_fov: f32,
    /// The cameras of the last network messages, newest first.
    cameras: VecDeque<RecordedCamera>,
    /// Where the gun was drawn last: it stays there while two cameras are not yet known.
    gun_origin: Vec3,
    /// The gun of the next picture (`cl.viewmodel`): only the cameras name one in a demo.
    gun_model: i32,
    /// The own place of the last picture's camera (`cl.simorg`).
    simorg: Option<Vec3>,
    /// Network messages read in the running section.
    section_messages: u32,
    /// The real time since the start of the playback, which the time of the demo is measured on.
    clock: f64,
    /// The clock at which the time of the demo was 0.
    clock_start: f64,
    /// The player the auto director looks at (`DRC_CMD_EVENT`), 0 before the first.
    director_target: u16,
    /// How many people watch over HLTV (`DRC_CMD_STATUS`).
    hltv_spectators: i32,
    cursor: usize,
    playback_time: f64,
    finished: bool,
}

/// How many cameras `CL_ReadDemoMessage` keeps.
const RECORDED_CAMERAS: usize = 31;

/// The view a client had drawn when it recorded a network message (`demo_info_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RecordedCamera {
    /// The time of the demo at which the message was read.
    time: f32,
    pub eye: Vec3,
    pub angles: Vec3,
    pub gun_origin: Vec3,
    pub gun_model: i32,
    /// Where the player stood (`simorg`).
    simorg: Vec3,
    /// The world was not drawn, only the overview map (`onlyClientDraw`).
    pub map_only: bool,
    pub intermission: bool,
}

impl RecordedCamera {
    /// The camera of demo time `now` (hw.dll `0x10198e90`): 0.02 s late, between the two
    /// recorded ones around it, with what else the newest one tells. The flag says whether there
    /// were two; without them the camera is the newest one and the gun stays as it was.
    fn at(cameras: &VecDeque<Self>, now: f32) -> Option<(Self, bool)> {
        let newest = *cameras.front()?;
        let target = now - 0.02;
        let mut newer = newest;
        let mut older = Self::default();
        for k in 1..RECORDED_CAMERAS {
            older = cameras.get(k).copied().unwrap_or_default();
            if older.time == 0.0 || target > older.time {
                break;
            }
            newer = older;
        }
        if older.time == 0.0 || older.time == newer.time {
            return Some((newest, false));
        }
        let part = ((target - older.time) / (newer.time - older.time)).clamp(0.0, 1.0);
        let between = |a: Vec3, b: Vec3| a + (b - a) * part;
        let turn = |a: f32, b: f32| {
            let by = match b - a {
                d if d > 180.0 => d - 360.0,
                d if d < -180.0 => d + 360.0,
                d => d,
            };
            match by * part + a {
                d if d > 180.0 => d - 360.0,
                d if d < -180.0 => d + 360.0,
                d => d,
            }
        };
        let camera = Self {
            time: now,
            eye: between(older.eye, newer.eye),
            angles: Vec3::new(
                turn(older.angles.x, newer.angles.x),
                turn(older.angles.y, newer.angles.y),
                turn(older.angles.z, newer.angles.z),
            ),
            gun_origin: between(older.gun_origin, newer.gun_origin),
            gun_model: newer.gun_model,
            simorg: between(older.simorg, newer.simorg),
            map_only: newest.map_only,
            intermission: newest.intermission,
        };
        Some((camera, true))
    }
}

impl Default for DemoSnapshotState {
    fn default() -> Self {
        Self {
            ctx: SvcParseContext::new(),
            frames: ClientFrames {
                playback: true,
                ..ClientFrames::new()
            },
            precache: PrecacheTables::default(),
            fx: ClientEffects::default(),
            latest_entities: BTreeMap::new(),
            server_info: None,
            movevars: None,
            client_data: None,
            weapon_data: BTreeMap::new(),
            userinfos: BTreeMap::new(),
            view_angles: None,
            view_entity: None,
            latest_cmd: None,
            demo_client_data: None,
            hud_client_data: None,
            zoom: 0.0,
            view_fov: DEFAULT_FOV,
            cameras: VecDeque::new(),
            gun_origin: Vec3::ZERO,
            gun_model: 0,
            simorg: None,
            section_messages: 0,
            clock: 0.0,
            clock_start: 0.0,
            director_target: 0,
            hltv_spectators: 0,
            cursor: 0,
            playback_time: 0.0,
            finished: false,
        }
    }
}

/// Complete platform-free GoldSrc `.dem` player with speed control, `timedemo`, and seeking.
pub struct DemoPlayer {
    demo: DemoFile,
    timeline: Vec<TimelineFrame>,
    state: DemoSnapshotState,
    keyframes: Vec<DemoSnapshotState>,
    keyframe_interval: f64,
    /// The viewer's own settings, as a connection has them.
    cvars: ClientCvars,
    /// `cl_righthand`: to which side the shells leave.
    right_hand: bool,
    fx_world: Box<dyn FxWorld>,
    paused: bool,
    speed: f32,
    total_duration: f64,
    console_lines: VecDeque<String>,
    /// Recorded console commands the client has yet to run.
    commands: FilteredCommands,
    /// The client data of a recorded frame was read since the last question.
    client_data_read: bool,
    pending_view_angles: Vec<ViewAngleUpdate>,
    /// `cls.timedemo`: every frame reads one message of the server, however long it took.
    timedemo: bool,
    /// Messages of the server before the recorded game.
    signon_messages: usize,
    /// How many of them a `timedemo` still takes a frame for.
    signon_left: usize,
    /// `dem_forcehltv`: the demo plays as an HLTV (spectator) demo.
    hltv: Option<HltvCamera>,
}

/// The spectator camera of a demo played in HLTV mode (`DemoPlayer.dll` forcehltv: the demo
/// server is told to treat the demo as an HLTV one, so the viewer is a spectator).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HltvCamera {
    /// `OBS_*` main mode: 1 chase locked, 2 chase free, 3 roaming, 4 in eye, 5 map free, 6 map chase.
    pub mode: i32,
    /// Entity number followed (0 until a player is chosen).
    pub target: u16,
    /// Roaming (`OBS_ROAMING`) position and velocity of the free camera.
    pub free_origin: Vec3,
    pub free_velocity: Vec3,
}

impl Default for HltvCamera {
    fn default() -> Self {
        Self {
            mode: 2,
            target: 0,
            free_origin: Vec3::ZERO,
            free_velocity: Vec3::ZERO,
        }
    }
}

fn make_fx_env<'a>(
    precache: &'a PrecacheTables,
    latest_entities: &'a BTreeMap<u16, GoldSrcEntityState>,
    server_info: Option<&'a ServerInfoMsg>,
    client_data: Option<&'a GoldSrcClientData>,
    world: &'a dyn FxWorld,
    (cvars, right_hand): (&ClientCvars, bool),
    time: f64,
) -> FxEnv<'a> {
    let mut env = FxEnv::new(time, precache, latest_entities, world);
    env.max_clients = server_info.map(|i| u16::from(i.max_clients)).unwrap_or(32);
    env.local_player = server_info
        .map(|i| u16::from(i.player_slot) + 1)
        .unwrap_or(0);
    env.watched = watched_player(client_data, cvars);
    env.right_hand = right_hand;
    // Demo playback replays server sound packets directly without local movement prediction.
    env.prediction_active = false;
    if let Some(cd) = client_data {
        env.local_origin = cd.origin;
        env.local_view_ofs = cd.view_ofs;
        env.local_velocity = cd.velocity;
    }
    env
}

impl DemoPlayer {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ProtoError> {
        let demo = parse_demo(bytes)?;
        // `CL_ReadDemoMessage` waits for the time a frame has in its section, and starts the clock
        // again for each section: here a section goes on where the one before it ended.
        let mut signon_frames = Vec::new();
        let mut timeline = Vec::new();
        let mut section_start = 0.0f64;
        let only_signon = demo.directory.iter().all(|e| e.entry_type == 0);
        for entry in &demo.directory {
            if entry.entry_type == 0 && !only_signon {
                signon_frames.extend(entry.frames.iter().cloned());
                continue;
            }
            let mut end = section_start;
            for frame in &entry.frames {
                let time = if frame.time.is_finite() && frame.data != DemoFrameData::NextSection {
                    section_start + f64::from(frame.time.max(0.0))
                } else {
                    end
                };
                end = end.max(time);
                timeline.push(TimelineFrame {
                    time,
                    section_start,
                    frame: frame.clone(),
                });
            }
            section_start = end;
        }
        let max_t = section_start;

        let mut player = Self {
            demo,
            timeline,
            state: DemoSnapshotState::default(),
            keyframes: Vec::new(),
            keyframe_interval: KEYFRAME_INTERVAL_SECS,
            cvars: ClientCvars::new(),
            right_hand: true,
            fx_world: Box::new(NoWorld),
            paused: false,
            speed: 1.0,
            total_duration: max_t,
            console_lines: VecDeque::new(),
            commands: FilteredCommands::default(),
            client_data_read: false,
            pending_view_angles: Vec::new(),
            timedemo: false,
            signon_messages: 0,
            signon_left: 0,
            hltv: None,
        };

        for f in &signon_frames {
            if !matches!(f.data, DemoFrameData::NextSection) {
                player.apply_demo_frame(f, 0.0, false);
            }
        }
        let is_message = |f: &&DemoFrame| matches!(f.data, DemoFrameData::NetMsg(_));
        player.signon_messages = signon_frames.iter().filter(is_message).count();
        player.state.finished = false;
        player.keyframes.push(player.state.clone());
        Ok(player)
    }

    pub fn set_fx_world(&mut self, world: Box<dyn FxWorld>) {
        self.fx_world = world;
    }

    pub fn header(&self) -> &DemoHeader {
        &self.demo.header
    }

    pub fn map_name(&self) -> &str {
        if let Some(info) = &self.state.server_info {
            &info.map_path
        } else {
            &self.demo.header.map_name
        }
    }

    /// Whether the demo plays in HLTV (spectator) mode.
    pub fn force_hltv(&self) -> bool {
        self.hltv.is_some()
    }

    /// `dem_forcehltv` as the demo loads: spectator camera (chase free) instead of the
    /// recorded player's own view.
    ///
    /// A recording of HLTV (or of a round, by our server) always plays so (`svc_hltv`).
    pub fn set_force_hltv(&mut self, force: bool) {
        let on = force || self.state.ctx.is_watching();
        if on != self.hltv.is_some() {
            self.hltv = on.then(HltvCamera::default);
        }
    }

    /// With the auto director on, the camera goes where it looks (client.dll `0x10054b70`).
    fn follow_director(&mut self) {
        if self.cvars.float("spec_autodirector_internal") != 0.0
            && self.state.director_target != 0
            && let Some(cam) = self.hltv.as_mut()
        {
            cam.target = self.state.director_target;
        }
    }

    /// Those of [`Self::hltv_players`] that are alive: a dead one is not solid (client.dll
    /// `0x100575d0`).
    fn living_players(&self) -> Vec<u16> {
        let mut players = self.hltv_players();
        players.retain(|n| self.state.latest_entities[n].solid != 0);
        players
    }

    /// How many people watch over HLTV, `None` for a demo that is not watched like that.
    pub fn hltv_spectators(&self) -> Option<i32> {
        self.hltv.map(|_| self.state.hltv_spectators)
    }

    pub fn hltv_camera(&self) -> Option<HltvCamera> {
        self.hltv
    }

    /// The player entities (1..=maxclients) in the latest entity update, in order.
    pub fn hltv_players(&self) -> Vec<u16> {
        let max = self
            .state
            .server_info
            .as_ref()
            .map_or(32, |i| u16::from(i.max_clients));
        self.state
            .latest_entities
            .keys()
            .copied()
            .filter(|&n| n >= 1 && n <= max)
            .collect()
    }

    /// The entity the camera follows: the chosen one while it is still around, else the first
    /// living player.
    pub fn hltv_target(&self) -> Option<u16> {
        let cam = self.hltv?;
        let players = self.hltv_players();
        if players.contains(&cam.target) {
            Some(cam.target)
        } else {
            self.living_players().first().or(players.first()).copied()
        }
    }

    /// `specmode N`: an `OBS_*` main mode (1..=6).
    pub fn hltv_set_mode(&mut self, mode: i32) -> bool {
        if self.hltv.is_none() || !(1..=6).contains(&mode) {
            return false;
        }
        // Roaming starts in the eyes of the watched player (client.dll `0x1006d000`).
        let watched = self.hltv_target();
        let start = watched.and_then(|t| self.state.latest_entities.get(&t));
        if let Some(cam) = self.hltv.as_mut() {
            if mode == 3
                && cam.mode != 3
                && let Some(player) = start
            {
                cam.free_origin = player.origin;
                cam.free_velocity = Vec3::ZERO;
                let angles = player.angles * Vec3::new(-3.0, 1.0, 1.0);
                self.pending_view_angles.push(ViewAngleUpdate::Set(angles));
            }
            cam.mode = mode;
        }
        self.hide_free_look_crosshair();
        true
    }

    /// Who only watches never sees the crosshair of the free look, whatever the messages for the
    /// recorded player say: the HUD takes it away with every picture (client.dll `0x10043a60`).
    fn hide_free_look_crosshair(&mut self) {
        if self.hltv.is_some() {
            self.state.fx.hud.crosshair = 0;
        }
    }

    /// One movement command of the HLTV free camera (`OBS_ROAMING`): the retail spectator
    /// flight (`PM_SpectatorMove`, shared with the server and the client prediction in
    /// `cs-pm`) driven by the `+forward/+back/+moveleft/+moveright/+moveup/+movedown` command,
    /// at `sv_spectatormaxspeed`, with the demo's movevars. Does nothing in any other mode.
    pub fn hltv_fly(&mut self, cmd: &cs_proto48::delta::GoldSrcUserCmd) {
        let Some(cam) = self.hltv.as_mut() else {
            return;
        };
        if cam.mode != 3 {
            return;
        }
        let mv = self.state.movevars.as_ref();
        let params = cs_pm::pm::RoamParams {
            fmove: cmd.forwardmove,
            smove: cmd.sidemove,
            upmove: cmd.upmove,
            frametime: f32::from(cmd.msec) / 1000.0,
            friction: mv.map_or(4.0, |m| m.friction),
            stopspeed: mv.map_or(75.0, |m| m.stopspeed),
            accelerate: mv.map_or(5.0, |m| m.accelerate),
            spectatormaxspeed: mv.map_or(500.0, |m| m.spectatormaxspeed),
        };
        let (mut forward, mut right, _) = crate::events::angle_vectors(cmd.viewangles);
        cs_pm::pm::spectator_roam(
            &mut cam.free_origin,
            &mut cam.free_velocity,
            &mut forward,
            &mut right,
            &params,
        );
    }

    /// `follownext` / `followprev`: the next or previous living player.
    pub fn hltv_follow(&mut self, forward: bool) {
        let players = self.living_players();
        let cur = self.hltv_target().unwrap_or(0);
        let next = if forward {
            players.iter().find(|&&n| n > cur).or(players.first())
        } else {
            players.iter().rfind(|&&n| n < cur).or(players.last())
        };
        if let (Some(cam), Some(&next)) = (self.hltv.as_mut(), next) {
            cam.target = next;
            // The free camera jumps to the player.
            if cam.mode == 3 {
                cam.free_origin = self.state.latest_entities[&next].origin;
            }
        }
    }

    /// The stringcmds a spectator sends (`specmode N`, `follownext [1]`, `followprev`,
    /// `follow <name>`), answered by the demo itself since no server is there.
    pub fn hltv_command(&mut self, cmd: &str) -> bool {
        if self.hltv.is_none() {
            return false;
        }
        let mut words = cmd.split_whitespace();
        match words.next().map(str::to_ascii_lowercase).as_deref() {
            Some("specmode") => words
                .next()
                .and_then(|m| m.parse::<i32>().ok())
                .is_some_and(|m| self.hltv_set_mode(m)),
            Some("follownext") => {
                // `follownext 1` goes backwards (ReGameDLL `follownext <prev>`).
                let prev = words
                    .next()
                    .and_then(|w| w.parse::<i32>().ok())
                    .unwrap_or(0)
                    != 0;
                self.hltv_follow(!prev);
                true
            }
            Some("followprev") => {
                self.hltv_follow(false);
                true
            }
            Some("follow") => {
                let name = words.collect::<Vec<_>>().join(" ");
                let slot = self.state.userinfos.iter().find_map(|(&slot, info)| {
                    let trimmed = info.strip_prefix('\\').unwrap_or(info);
                    let mut parts = trimmed.split('\\');
                    while let Some(k) = parts.next() {
                        let v = parts.next().unwrap_or("");
                        if k.eq_ignore_ascii_case("name") {
                            return v.eq_ignore_ascii_case(&name).then_some(slot);
                        }
                    }
                    None
                });
                match slot {
                    Some(slot) if self.hltv_players().contains(&(u16::from(slot) + 1)) => {
                        if let Some(cam) = self.hltv.as_mut() {
                            cam.target = u16::from(slot) + 1;
                        }
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// The `clientdata` the spectator view is built from (`iuser1` = mode, `iuser2` = target,
    /// not alive, positioned on the followed entity): `None` when the demo is not in HLTV mode.
    pub fn hltv_client_data(&self) -> Option<GoldSrcClientData> {
        let cam = self.hltv?;
        let mut cd = self.state.client_data.clone().unwrap_or_default();
        cd.iuser1 = cam.mode;
        let target = self.hltv_target();
        cd.iuser2 = target.map_or(0, i32::from);
        cd.deadflag = 0;
        cd.health = 0.0;
        cd.punchangle = Vec3::ZERO;
        cd.viewmodel = 0;
        cd.weaponanim = 0;
        cd.fov = 90.0;
        if cam.mode == 4
            && let Some(t) = target
        {
            cd.viewmodel = self.gun_of(t).map_or(0, i32::from);
            // client.dll `0x100545a0`: the zoom of the player whose eyes these are.
            if let Some(&fov) = self.hud().player_fov.get(&(t as u8))
                && fov != 0
            {
                cd.fov = f32::from(fov);
            }
        }
        if cd.view_ofs == Vec3::ZERO {
            cd.view_ofs = Vec3::new(0.0, 0.0, 17.0);
        }
        if cam.mode == 3 {
            cd.origin = cam.free_origin;
        } else if let Some(e) = target.and_then(|t| self.state.latest_entities.get(&t)) {
            cd.origin = e.origin;
        }
        Some(cd)
    }

    /// The gun in the hands of player `number` as that player sees it: the `v_` model beside the
    /// `p_` model the others see (client.dll `0x1006bdb0`).
    fn gun_of(&self, number: u16) -> Option<u16> {
        let held = self.state.latest_entities.get(&number)?.weaponmodel;
        let models = &self.state.precache;
        let (folder, name) = models.model(held)?.split_once("/p_")?;
        let gun = format!("{folder}/v_{name}");
        let mut all = models.models.iter();
        all.find(|(_, m)| m.name == gun).map(|(&index, _)| index)
    }

    /// `dem_save`: the demo as `HLDEMO` bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ProtoError> {
        write_demo(&self.demo)
    }

    /// The `sv_cheats` of the recorded server, once it said (`svc_sendextrainfo`).
    pub fn server_cheats(&self) -> Option<bool> {
        self.state.frames.server_cheats
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.clamp(0.1, 8.0);
        }
    }

    pub fn current_time(&self) -> f64 {
        self.state.playback_time
    }

    pub fn total_duration(&self) -> f64 {
        self.total_duration
    }

    pub fn cursor(&self) -> usize {
        self.state.cursor
    }

    pub fn total_frames(&self) -> usize {
        self.timeline.len()
    }

    pub fn is_finished(&self) -> bool {
        self.state.finished
    }

    /// `CL_TimeDemo_f` (hw.dll `0x1019c530`): from now on every [`Self::advance`] shows the next
    /// message of the server, so the demo runs as fast as it is drawn.
    pub fn start_timedemo(&mut self) {
        self.timedemo = true;
        self.state.frames.set_timedemo(true);
        self.paused = false;
        if self.state.cursor == 0 {
            self.signon_left = self.signon_messages;
        }
    }

    pub fn is_timedemo(&self) -> bool {
        self.timedemo
    }

    /// The frame of a `timedemo`: `CL_ReadDemoMessage` (hw.dll `0x10199cc0`) waits for nothing
    /// but stops before the second message of the server.
    fn advance_timedemo(&mut self, dt: f64) -> Vec<FiredEvent> {
        // They are read since the start, but the original counts a frame for each.
        if self.signon_left > 0 {
            self.signon_left -= 1;
            return Vec::new();
        }
        self.state.clock += dt;
        self.state.frames.advance(dt);
        let mut message_read = false;
        while let Some(entry) = self.timeline.get(self.state.cursor) {
            if matches!(entry.frame.data, DemoFrameData::NetMsg(_)) {
                if message_read {
                    break;
                }
                message_read = true;
            }
            let TimelineFrame { time, frame, .. } = entry.clone();
            self.state.playback_time = time;
            self.apply_demo_frame(&frame, self.state.clock, true);
            self.state.cursor += 1;
        }
        self.state.clock_start = self.state.clock - self.state.playback_time;
        self.state.frames.clock.stand_at_update();
        self.state.finished = self.state.cursor >= self.timeline.len();
        self.update_effects(self.clock())
    }

    /// Advances demo playback by `dt` real seconds (scaled by `speed`, no-op when `paused`).
    pub fn advance(&mut self, dt: f64) -> Vec<FiredEvent> {
        if self.paused || self.state.finished || !dt.is_finite() || dt <= 0.0 {
            return Vec::new();
        }
        if self.timedemo {
            return self.advance_timedemo(dt);
        }
        let scaled = dt * f64::from(self.speed);
        self.state.clock += scaled;
        self.state.playback_time = self.state.clock - self.state.clock_start;
        self.state.frames.advance(scaled);
        while let Some(entry) = self.timeline.get(self.state.cursor) {
            // A frame of the very time that is reached waits for the next picture. The end of a
            // section never waits.
            if entry.time >= self.state.playback_time
                && entry.frame.data != DemoFrameData::NextSection
            {
                break;
            }
            let TimelineFrame {
                section_start,
                frame,
                ..
            } = entry.clone();
            self.apply_demo_frame(&frame, self.state.clock, true);
            self.state.cursor += 1;
            self.restart_clock(&frame.data, section_start);
            self.maybe_store_keyframe();
        }
        if self.state.cursor >= self.timeline.len() {
            self.state.finished = true;
        }
        self.update_effects(self.clock())
    }

    /// Starts the time of the demo again where `CL_ReadDemoMessage` does: at the start frame, at a
    /// new section, and at the second network message of a section.
    fn restart_clock(&mut self, read: &DemoFrameData, section_start: f64) {
        let at = match read {
            DemoFrameData::DemoStart => section_start,
            DemoFrameData::NextSection => {
                let Some(next) = self.timeline.get(self.state.cursor) else {
                    return;
                };
                self.state.section_messages = 0;
                next.section_start
            }
            DemoFrameData::NetMsg(_) => {
                self.state.section_messages = self.state.section_messages.saturating_add(1);
                if self.state.section_messages != 2 {
                    return;
                }
                section_start
            }
            _ => return,
        };
        self.state.clock_start = self.state.clock - at;
        self.state.playback_time = at;
    }

    /// Advances playback by exactly one demo frame.
    pub fn step_frame(&mut self) -> Vec<FiredEvent> {
        if self.state.cursor >= self.timeline.len() {
            self.state.finished = true;
            return Vec::new();
        }
        let entry = self.timeline[self.state.cursor].clone();
        let dt = (entry.time - self.state.playback_time).max(0.0);
        self.state.frames.advance(dt.max(1.0 / 100.0));
        self.state.clock += dt;
        self.state.playback_time = entry.time;
        self.state.clock_start = self.state.clock - entry.time;
        self.apply_demo_frame(&entry.frame, self.state.clock, true);
        self.state.cursor += 1;
        if self.state.cursor >= self.timeline.len() {
            self.state.finished = true;
        }
        self.maybe_store_keyframe();
        self.update_effects(self.clock())
    }

    /// Seeks forward or backward to `target_secs` using the nearest preceding keyframe.
    pub fn seek(&mut self, target_secs: f64) {
        let clamped = if target_secs.is_finite() {
            target_secs.clamp(0.0, self.total_duration)
        } else {
            0.0
        };
        let kf = self
            .keyframes
            .iter()
            .rfind(|k| k.playback_time <= clamped)
            .cloned()
            .unwrap_or_else(|| self.keyframes[0].clone());
        self.state = kf;
        self.state.frames.apply_cvars(&self.cvars);
        self.state.frames.set_timedemo(self.timedemo);
        self.state.clock_start = 0.0;
        while self.state.cursor < self.timeline.len() {
            let ft = self.timeline[self.state.cursor].time;
            if ft > clamped {
                break;
            }
            let frame = self.timeline[self.state.cursor].frame.clone();
            self.state.playback_time = ft;
            self.state.clock = ft;
            self.apply_demo_frame(&frame, ft, false);
            if matches!(frame.data, DemoFrameData::NetMsg(_)) {
                self.state.section_messages = self.state.section_messages.saturating_add(1);
            }
            self.state.cursor += 1;
            self.maybe_store_keyframe();
        }
        self.state.playback_time = clamped;
        self.state.clock = clamped;
        self.state.finished = self.state.cursor >= self.timeline.len();
        self.follow_director();
        self.hide_free_look_crosshair();
    }

    fn maybe_store_keyframe(&mut self) {
        let last_t = self
            .keyframes
            .last()
            .map(|k| k.playback_time)
            .unwrap_or(-10.0);
        if self.state.playback_time - last_t >= self.keyframe_interval {
            self.keyframes.push(self.state.clone());
        }
        if self.keyframes.len() > MAX_KEYFRAMES {
            let mut odd = false;
            self.keyframes.retain(|_| {
                odd = !odd;
                odd
            });
            self.keyframe_interval *= 2.0;
        }
    }

    fn update_effects(&mut self, now: f64) -> Vec<FiredEvent> {
        self.hide_free_look_crosshair();
        let gravity = self
            .state
            .movevars
            .as_ref()
            .map(|m| m.gravity)
            .unwrap_or(800.0);
        let watching = self.hltv_client_data();
        let mut env = make_fx_env(
            &self.state.precache,
            &self.state.latest_entities,
            self.state.server_info.as_ref(),
            watching.as_ref().or(self.state.client_data.as_ref()),
            self.fx_world.as_ref(),
            (&self.cvars, self.right_hand),
            now,
        );
        // `hw.dll` `0x101b11b0`: `cl.time - cl.oldtime`.
        env.oldtime = Some(self.state.frames.clock.oldtime);
        self.state.fx.update(&env, gravity)
    }

    fn apply_demo_frame(&mut self, frame: &DemoFrame, now: f64, record_lines: bool) {
        match &frame.data {
            DemoFrameData::NetMsg(nm) => {
                if self.state.demo_client_data.is_none() {
                    self.state.view_angles = Some(nm.info.ref_params.viewangles);
                }
                self.state.cameras.push_front(RecordedCamera {
                    time: self.state.playback_time as f32,
                    eye: nm.info.ref_params.vieworg,
                    angles: nm.info.ref_params.viewangles,
                    gun_origin: nm.info.view,
                    gun_model: nm.info.viewmodel,
                    simorg: nm.info.ref_params.simorg,
                    map_only: nm.info.ref_params.only_client_draw != 0,
                    intermission: nm.info.ref_params.intermission != 0,
                });
                self.state.cameras.truncate(RECORDED_CAMERAS);
                self.state.latest_cmd = Some(nm.info.cmd.clone());
                self.state.ctx.last_incoming_seq = nm.incoming_sequence as u8;
                let (msgs, _err) = parse_svc_stream_partial(&nm.msg, &mut self.state.ctx);
                let seq = u32::try_from(nm.incoming_sequence).unwrap_or(0);
                self.state.frames.start_message(seq);
                for msg in msgs {
                    self.handle_svc(msg, seq, now, record_lines);
                }
            }
            DemoFrameData::ConsoleCommand(cmd) => {
                if record_lines {
                    self.send_text(&format!("{cmd}\n"));
                }
            }
            DemoFrameData::ClientData(cd) => {
                self.state.demo_client_data = Some(*cd);
                self.client_data_read = true;
                let mode = self.state.client_data.as_ref().map_or(0, |d| d.iuser1);
                self.state.hud_client_data = Some(HudClientData::new(cd.weapon_bits as u32, mode));
                self.state.view_angles = Some(cd.viewangles);
                // The HUD thinks (client.dll `0x100545a0`) and takes the recorded zoom.
                self.state.fx.hud.fov = self.state.zoom as u8;
                let default_fov = self.cvars.float("default_fov");
                self.state.view_fov = self.state.fx.hud.field_of_view(default_fov) as f32;
            }
            DemoFrameData::WeaponAnim { anim, body } => {
                let msg = SvcMessage::WeaponAnim {
                    anim: (*anim).clamp(0, 255) as u8,
                    body: (*body).clamp(0, 255) as u8,
                };
                self.handle_svc(msg, self.state.frames.parsecount, now, record_lines);
            }
            DemoFrameData::Sound {
                channel,
                sample,
                attenuation,
                volume,
                pitch,
                ..
            } => {
                if record_lines {
                    let name =
                        String::from_utf8_lossy(sample.split(|&b| b == 0).next().unwrap_or(sample))
                            .into_owned();
                    let origin = self
                        .state
                        .client_data
                        .as_ref()
                        .map(|c| c.origin)
                        .unwrap_or(Vec3::ZERO);
                    let sound = SoundStart::by_name(
                        &name,
                        self.state
                            .server_info
                            .as_ref()
                            .map_or(0, |i| u16::from(i.player_slot) + 1),
                        (*channel).clamp(0, 255) as u8,
                        origin,
                        volume.clamp(0.0, 1.0),
                        *attenuation,
                        (*pitch).clamp(2, 255) as u8,
                    );
                    self.state.fx.sounds.push(SoundCommand::Start(SoundStart {
                        from_demo: true,
                        ..sound
                    }));
                }
            }
            DemoFrameData::Event(ev) => {
                let idx = u16::try_from(ev.index).unwrap_or(0);
                let is_decal_reset = self
                    .state
                    .precache
                    .event(idx)
                    .is_some_and(|n| n.eq_ignore_ascii_case("events/decal_reset.sc"));
                if is_decal_reset {
                    self.state.view_entity = None;
                }
                if idx != 0 && (record_lines || is_decal_reset) {
                    let args = EventArgs {
                        flags: ev.args.flags,
                        entindex: ev.args.entity_index,
                        origin: ev.args.origin,
                        angles: ev.args.angles,
                        ducking: ev.args.ducking,
                        fparam1: ev.args.fparam1,
                        fparam2: ev.args.fparam2,
                        iparam1: ev.args.iparam1,
                        iparam2: ev.args.iparam2,
                        bparam1: ev.args.bparam1,
                        bparam2: ev.args.bparam2,
                    };
                    let delay = if ev.delay.is_finite() {
                        ev.delay.max(0.0)
                    } else {
                        0.0
                    };
                    self.state.fx.events.queue(
                        ev.flags as u32,
                        idx,
                        delay,
                        self.state.frames.clock.time,
                        args,
                        ev.args.velocity,
                    );
                }
            }
            DemoFrameData::DemoBuffer(data) => {
                // `Demo_ReadBuffer` (client.dll `0x10048830`): kind 1 is the zoom.
                if let Some((kind, rest)) = data.split_first_chunk::<4>()
                    && i32::from_le_bytes(*kind) == 1
                    && let Some(zoom) = rest.first_chunk::<4>()
                {
                    self.state.zoom = f32::from_le_bytes(*zoom);
                }
            }
            DemoFrameData::DemoStart | DemoFrameData::NextSection => {}
        }
    }

    fn handle_svc(
        &mut self,
        msg: SvcMessage,
        incoming_sequence: u32,
        now: f64,
        record_lines: bool,
    ) {
        let _ = self.state.frames.handle(
            &msg,
            &self.state.ctx,
            &self.state.precache,
            incoming_sequence,
            now,
        );
        // The HUD, the effects and the events live in the time of the game (`cl.time`).
        let now = self.clock();
        if matches!(msg, SvcMessage::PacketEntities(_))
            && let Some(frame) = self.state.frames.current_frame()
        {
            self.state.latest_entities.clear();
            for fe in &frame.entities {
                self.state
                    .latest_entities
                    .insert(fe.state.number, fe.state.clone());
            }
        }

        let watching = self.hltv_client_data();
        let env = make_fx_env(
            &self.state.precache,
            &self.state.latest_entities,
            self.state.server_info.as_ref(),
            watching.as_ref().or(self.state.client_data.as_ref()),
            self.fx_world.as_ref(),
            (&self.cvars, self.right_hand),
            now,
        );
        self.state.fx.handle(&msg, &env);

        match msg {
            SvcMessage::ServerInfo(info) => {
                self.state.precache.clear();
                self.state.userinfos.clear();
                self.state.latest_entities.clear();
                self.state.view_entity = None;
                self.state.gun_model = 0;
                self.state.server_info = Some(*info);
            }
            SvcMessage::StuffText(text) | SvcMessage::Exec(text) if record_lines => {
                self.send_text(&text);
            }
            SvcMessage::SetView(ent) => {
                let local_ent = self
                    .state
                    .server_info
                    .as_ref()
                    .map(|i| u16::from(i.player_slot) + 1);
                self.state.view_entity = if ent == 0 || local_ent == Some(ent) {
                    None
                } else {
                    Some(ent)
                };
            }
            SvcMessage::UserMsg {
                decoded:
                    CsUserMsg::ResetHud
                    | CsUserMsg::Hltv {
                        client: 0,
                        flags: 0,
                    },
                ..
            } => {
                self.state.view_entity = None;
            }
            SvcMessage::NewMoveVars(mv) => {
                self.state.movevars = Some(*mv);
            }
            SvcMessage::Hltv(drc::HLTV_ACTIVE) => self.set_force_hltv(self.force_hltv()),
            SvcMessage::Director(cmd) => match cmd[..] {
                [drc::CMD_EVENT, lo, hi, ..] => {
                    self.state.director_target = u16::from_le_bytes([lo, hi]);
                    self.follow_director();
                }
                // The places come before it, the relays after it.
                [drc::CMD_STATUS, _, _, _, _, a, b, c, d, ..] => {
                    self.state.hltv_spectators = i32::from_le_bytes([a, b, c, d]);
                }
                [drc::CMD_MODE, mode, ..]
                    if self.cvars.float("spec_autodirector_internal") != 0.0 =>
                {
                    self.hltv_set_mode(i32::from(mode));
                }
                _ => {}
            },
            SvcMessage::ClientData { parsed, .. } => {
                self.state.client_data = Some(parsed);
            }
            SvcMessage::UpdateUserInfo { slot, userinfo, .. } => {
                if userinfo.is_empty() {
                    self.state.userinfos.remove(&slot);
                } else {
                    self.state.userinfos.insert(slot, userinfo);
                }
            }
            SvcMessage::ResourceList { resources, .. } => {
                self.state.precache.add(&resources);
            }
            SvcMessage::SetAngle(ang) => {
                self.state.view_angles = Some(ang);
                if record_lines {
                    self.pending_view_angles.push(ViewAngleUpdate::Set(ang));
                }
            }
            // `svc_addangle` turns the view by a yaw (`CL_ParseAddAngle`).
            SvcMessage::AddAngle(yaw) if yaw.is_finite() => {
                if let Some(angles) = self.state.view_angles.as_mut() {
                    angles.y += yaw;
                }
                if record_lines {
                    self.pending_view_angles.push(ViewAngleUpdate::AddYaw(yaw));
                }
            }
            // `svc_decalname`: the decal table entry the `Decal` messages refer to.
            SvcMessage::DecalName { index, name } => {
                self.state.precache.decals.insert(
                    u16::from(index),
                    crate::precache::PrecacheEntry {
                        name,
                        download_size: 0,
                        flags: 0,
                    },
                );
            }
            SvcMessage::Print(text) if record_lines => {
                self.push_console_line(text);
            }
            _ => {}
        }
    }

    fn push_console_line(&mut self, line: String) {
        while self.console_lines.len() >= MAX_DEMO_CONSOLE_LINES {
            self.console_lines.pop_front();
        }
        self.console_lines.push_back(line);
    }

    pub fn hud(&self) -> &HudState {
        &self.state.fx.hud
    }

    pub fn view_entity(&self) -> Option<u16> {
        self.state.view_entity
    }

    pub fn hud_mut(&mut self) -> &mut HudState {
        &mut self.state.fx.hud
    }

    pub fn frames(&self) -> &ClientFrames {
        &self.state.frames
    }

    pub fn cvars(&self) -> &ClientCvars {
        &self.cvars
    }

    pub fn set_right_hand(&mut self, right_hand: bool) {
        self.right_hand = right_hand;
    }

    /// Takes a setting of the viewer; one the client does not know changes nothing.
    pub fn set_cvar(&mut self, name: &str, value: &str) {
        if self.cvars.find(name).is_some() {
            let _ = self.cvars.set(name, value);
            self.state.frames.apply_cvars(&self.cvars);
        }
    }

    pub fn frames_mut(&mut self) -> &mut ClientFrames {
        &mut self.state.frames
    }

    pub fn precache(&self) -> &PrecacheTables {
        &self.state.precache
    }

    pub fn fx(&self) -> &ClientEffects {
        &self.state.fx
    }

    pub fn fx_mut(&mut self) -> &mut ClientEffects {
        &mut self.state.fx
    }

    pub fn server_info(&self) -> Option<&ServerInfoMsg> {
        self.state.server_info.as_ref()
    }

    pub fn movevars(&self) -> Option<&MoveVarsMsg> {
        self.state.movevars.as_ref()
    }

    pub fn client_data(&self) -> Option<&GoldSrcClientData> {
        self.state.client_data.as_ref()
    }

    pub fn weapon_data(&self) -> &BTreeMap<u8, GoldSrcWeaponData> {
        &self.state.weapon_data
    }

    pub fn userinfos(&self) -> &BTreeMap<u8, String> {
        &self.state.userinfos
    }

    pub fn view_angles(&self) -> Option<Vec3> {
        self.state.view_angles
    }

    pub fn demo_client_data(&self) -> Option<DemoClientData> {
        self.state.demo_client_data
    }

    /// What the HUD knows of the client data. A demo without recorded client data and one shown as
    /// a spectator tell it with every message.
    pub fn hud_client_data(&self) -> HudClientData {
        let live = |cd: &GoldSrcClientData| HudClientData::new(cd.weapons, cd.iuser1);
        if let Some(cd) = self.hltv_client_data() {
            return live(&cd);
        }
        let state = &self.state;
        state
            .hud_client_data
            .or(state.client_data.as_ref().map(live))
            .unwrap_or_default()
    }

    /// The view to draw: what the recording client had drawn, not one worked out again. `None` for
    /// a demo without cameras (a server's replay) and for one shown as a spectator.
    pub fn camera(&mut self) -> Option<RecordedCamera> {
        if self.hltv.is_some()
            || self
                .state
                .cameras
                .iter()
                .all(|c| c.eye == Vec3::ZERO && c.angles == Vec3::ZERO)
        {
            return None;
        }
        // `V_RenderView` (hw.dll `0x102318a0`) takes the model before it reads the camera: a gun
        // the camera names is drawn from the next picture on. No message of a demo changes it.
        let shown = self.state.gun_model;
        let now = self.state.playback_time as f32;
        let (mut camera, between) = if self.timedemo {
            (*self.state.cameras.front()?, true)
        } else {
            RecordedCamera::at(&self.state.cameras, now)?
        };
        if between {
            self.state.gun_origin = camera.gun_origin;
            self.state.gun_model = camera.gun_model;
        } else {
            camera.gun_origin = self.state.gun_origin;
        }
        camera.gun_model = shown;
        self.state.simorg = Some(camera.simorg);
        Some(camera)
    }

    /// `cl.simorg`, where the own body is linked: `V_RenderView` (hw.dll `0x102318a0`) leaves there
    /// what the recorded camera says, after the entities of its picture were placed. So to be asked
    /// before [`Self::camera`]. `None` before the first picture and for a demo without cameras.
    pub fn simorg(&self) -> Option<Vec3> {
        self.state.simorg
    }

    /// The field of view of the picture of the world. It follows the recorded client data, the
    /// scope the server's message, which comes a frame earlier.
    pub fn view_fov(&self) -> f32 {
        self.state.view_fov
    }

    /// The time of the game (`cl.time`), which the HUD, the gun and the effects run on.
    pub fn clock(&self) -> f64 {
        self.state.frames.clock.time
    }

    /// Whether the client data of a recorded frame was read since the last call. The original runs
    /// `HUD_UpdateClientData` there (`hw.dll` `0x10199cc0`), and with it the thinking of the HUD.
    pub fn take_client_data_read(&mut self) -> bool {
        std::mem::take(&mut self.client_data_read)
    }

    /// The next command of the recording, or of the server in it, that is due. A frame runs one.
    pub fn next_command(&mut self) -> Option<String> {
        self.commands.next_command()
    }

    /// `CL_ReadDemoMessage` (hw.dll `0x10199cc0`) and `svc_stufftext` (`0x101aa3e0`).
    fn send_text(&mut self, text: &str) {
        if !stufftext_allowed(text, self.cvars.float("cl_filterstuffcmd")) {
            return;
        }
        if !self.commands.add(text) {
            self.push_console_line("Cbuf_AddTextToBuffer: overflow".into());
        }
    }

    pub fn take_console_lines(&mut self) -> Vec<String> {
        self.console_lines.drain(..).collect()
    }

    pub fn take_sounds(&mut self) -> Vec<SoundCommand> {
        self.state.fx.sounds.drain()
    }

    /// Server-forced view changes (`svc_setangle`, `svc_addangle`) since the last call.
    pub fn take_view_angle_updates(&mut self) -> Vec<ViewAngleUpdate> {
        std::mem::take(&mut self.pending_view_angles)
    }

    /// The absolute angles of [`Self::take_view_angle_updates`] only.
    pub fn take_view_angles(&mut self) -> Vec<Vec3> {
        self.take_view_angle_updates()
            .into_iter()
            .filter_map(|u| match u {
                ViewAngleUpdate::Set(a) => Some(a),
                ViewAngleUpdate::AddYaw(_) => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_proto48::bitbuf::MsgWriter;
    use cs_proto48::messages::{
        write_svc_print, write_svc_serverinfo, write_svc_setangle, write_svc_time,
    };

    fn frame(time: f32, data: DemoFrameData) -> DemoFrame {
        let frame_type_raw = match &data {
            DemoFrameData::NetMsg(_) => 1,
            DemoFrameData::DemoStart => 2,
            DemoFrameData::ConsoleCommand(_) => 3,
            DemoFrameData::ClientData(_) => 4,
            DemoFrameData::NextSection => 5,
            DemoFrameData::Event(_) => 6,
            DemoFrameData::WeaponAnim { .. } => 7,
            DemoFrameData::Sound { .. } => 8,
            DemoFrameData::DemoBuffer(_) => 9,
        };
        DemoFrame {
            frame_type_raw,
            time,
            frame: 0,
            data,
        }
    }

    /// A network message without content, recorded with the camera at `x` looking along `yaw`.
    fn message(time: f32, x: f32, yaw: f32, viewmodel: i32) -> DemoFrame {
        let mut info = DemoNetMsgInfo {
            view: Vec3::new(x, 1.0, 0.0),
            viewmodel,
            ..Default::default()
        };
        info.ref_params.vieworg = Vec3::new(x, 0.0, 0.0);
        info.ref_params.viewangles = Vec3::new(0.0, yaw, 0.0);
        frame(
            time,
            DemoFrameData::NetMsg(Box::new(DemoNetMsgFrame {
                info,
                incoming_sequence: 1,
                incoming_acknowledged: 0,
                incoming_reliable_acknowledged: 0,
                incoming_reliable_sequence: 0,
                outgoing_sequence: 0,
                reliable_sequence: 0,
                last_reliable_sequence: 0,
                msg: Vec::new(),
            })),
        )
    }

    fn command(time: f32, text: &str) -> DemoFrame {
        frame(time, DemoFrameData::ConsoleCommand(text.into()))
    }

    fn player_of(sections: Vec<Vec<DemoFrame>>) -> DemoPlayer {
        let mut demo = parse_demo(
            &DemoRecorder::new("de_dust2", "cstrike", 1, 48)
                .finish()
                .unwrap(),
        )
        .unwrap();
        let entry = demo.directory[0].clone();
        demo.directory = sections
            .into_iter()
            .enumerate()
            .map(|(i, frames)| cs_proto48::demo::DemoDirectoryEntry {
                entry_type: i32::from(i > 0),
                frames,
                ..entry.clone()
            })
            .collect();
        DemoPlayer::from_bytes(&cs_proto48::demo::write_demo(&demo).unwrap()).unwrap()
    }

    fn next_section(time: f32) -> DemoFrame {
        frame(time, DemoFrameData::NextSection)
    }

    /// Each frame of a demo may say that it is much later than the last, and a keyframe holds all
    /// the player knows.
    #[test]
    fn a_demo_of_many_hours_has_few_keyframes() {
        let frames = (0..5000).map(|n| command(n as f32 * 60.0, "echo"));
        let mut player = player_of(vec![vec![], frames.collect()]);
        player.seek(f64::MAX);
        assert!(player.is_finished());
        assert!((64..=257).contains(&player.keyframes.len()));
        let times = player.keyframes.iter().map(|k| k.playback_time);
        let last = times.clone().fold(0.0, f64::max);
        assert!(times.is_sorted() && last > 4000.0 * 60.0, "{last}");
        player.seek(150_000.0);
        assert_eq!(player.state.cursor, 2501);
    }

    /// hw.dll `0x10199cc0`: a frame is read once its time is past, not when it is reached, and the
    /// recorded commands are left for the console.
    /// The bytes of every kind of frame a recording typed in the game can have.
    #[test]
    fn every_frame_type_has_the_bytes_of_the_original() {
        use cs_proto48::demo::DemoEventArgs;
        let mut spool = SignonSpool::default();
        spool.begin_host_frame(10.0, 7);
        spool.record(b"\x01", no_picture(), [0; 7]);
        let mut rec = DemoRecorder::from_spool("de_x", "cstrike", 0x1234, 48, 3, &mut spool);
        rec.start_at(20.0, 100);
        rec.release_full_update_wait();
        let now = 20.5;
        rec.begin_host_frame(now, 103);
        rec.record_console_command(now, "+attack");
        rec.record_zoom(now, 40.0);
        rec.record_client_data(
            now,
            DemoClientData {
                origin: Vec3::new(1.0, 2.0, 3.0),
                viewangles: Vec3::new(4.0, 5.0, 6.0),
                weapon_bits: 0xA001_4010u32 as i32,
                fov: 90.0,
            },
        );
        rec.record_sound(
            now,
            &PredictedSound {
                channel: 4,
                sample: "a.wav".into(),
                volume: 0.25,
                attenuation: 0.8,
                flags: 0,
                pitch: 100,
            },
        );
        rec.record_event(
            now,
            DemoEvent {
                flags: 1,
                index: 9,
                delay: 0.0,
                args: DemoEventArgs {
                    flags: 0,
                    entity_index: 2,
                    origin: Vec3::new(1.5, 2.5, 3.5),
                    angles: Vec3::new(4.5, 5.5, 6.5),
                    velocity: Vec3::new(7.5, 8.5, 9.5),
                    ducking: 1,
                    fparam1: 0.5,
                    fparam2: 0.75,
                    iparam1: 11,
                    iparam2: 12,
                    bparam1: 1,
                    bparam2: 0,
                },
            },
        );
        rec.record_weapon_anim(now, 14, 2);
        let mut info = no_picture();
        info.ref_params.vieworg = Vec3::new(10.0, 11.0, 12.0);
        info.ref_params.only_client_draw = 1;
        info.view = Vec3::new(13.0, 14.0, 15.0);
        info.viewmodel = 16;
        rec.record_svc_packet(now, false, b"\x01\x02", info, [1, 2, 3, 4, 5, 6, 7]);
        rec.begin_host_frame(20.75, 104);
        rec.stop_in_next_frame();
        let bytes = rec.finish().unwrap();
        let dir = parse_demo(&bytes).unwrap().directory;
        let head = |e: &DemoDirectoryEntry| (e.cd_track, e.track_time, e.frame_count);
        assert_eq!(head(&dir[0]), (3, 0.0, 0));
        assert_eq!(head(&dir[1]), (3, 1.0, 1));

        fn frame(kind: u8, time: f32, frame: i32) -> Vec<u8> {
            let mut b = vec![kind];
            b.extend(time.to_le_bytes());
            b.extend(frame.to_le_bytes());
            b
        }
        let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let ints = |v: &[i32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let mut want = frame(2, 0.0, 0);
        want.extend(frame(3, 0.5, 3));
        want.extend(b"+attack");
        want.extend([0; 57]);
        want.extend(frame(9, 0.5, 3));
        want.extend(ints(&[8, 1]));
        want.extend(floats(&[40.0]));
        want.extend(frame(4, 0.5, 3));
        want.extend(floats(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]));
        want.extend(0xA001_4010u32.to_le_bytes());
        want.extend(floats(&[90.0]));
        want.extend(frame(8, 0.5, 3));
        want.extend(ints(&[4, 5]));
        want.extend(b"a.wav");
        // The volume first.
        want.extend(floats(&[0.25, 0.8]));
        want.extend(ints(&[0, 100]));
        want.extend(frame(6, 0.5, 3));
        want.extend(ints(&[1, 9, 0, 0, 2]));
        want.extend(floats(&[1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5, 9.5]));
        want.extend(ints(&[1]));
        want.extend(floats(&[0.5, 0.75]));
        want.extend(ints(&[11, 12, 1, 0]));
        want.extend(frame(7, 0.5, 3));
        want.extend(ints(&[14, 2]));
        want.extend(frame(1, 0.5, 3));
        let mut demo_info = [0u8; 436];
        demo_info[4..16].copy_from_slice(&floats(&[10.0, 11.0, 12.0]));
        demo_info[232..236].copy_from_slice(&ints(&[1]));
        demo_info[420..436].copy_from_slice(&[floats(&[13.0, 14.0, 15.0]), ints(&[16])].concat());
        want.extend(demo_info);
        want.extend(ints(&[1, 2, 3, 4, 5, 6, 7, 2, 0x201]));
        want.truncate(want.len() - 2);
        want.extend(frame(5, 1.0, 5));
        let at = dir[1].offset as usize;
        assert_eq!(bytes[at..at + dir[1].file_length as usize], want);
    }

    #[test]
    fn a_demo_frame_waits_until_its_time_is_past() {
        let mut p = player_of(vec![
            vec![next_section(9.0)],
            vec![
                frame(0.0, DemoFrameData::DemoStart),
                command(0.25, "+attack"),
                command(0.5, "-attack"),
                next_section(0.5),
            ],
        ]);
        p.advance(0.25);
        assert_eq!(p.next_command(), None, "clock restarted");
        p.advance(0.25);
        assert_eq!(p.next_command(), None, "at its very time");
        p.advance(0.125);
        assert_eq!(p.next_command().as_deref(), Some("+attack"));
        assert_eq!(p.next_command(), None);
        assert!(!p.is_finished());
        p.advance(0.25);
        assert_eq!(p.next_command().as_deref(), Some("-attack"));
        assert!(p.is_finished());
    }

    /// The second network message of a section starts the time of the demo again, the clock of the
    /// client goes on; the next section starts at 0 too.
    #[test]
    fn the_demo_clock_starts_again_at_the_second_message_and_at_a_new_section() {
        let mut p = player_of(vec![
            vec![next_section(9.0)],
            vec![
                message(0.0, 1.0, 0.0, 0),
                message(0.25, 2.0, 0.0, 0),
                command(0.5, "first"),
                next_section(0.5),
            ],
            vec![command(0.25, "second"), next_section(0.25)],
        ]);
        p.advance(0.375);
        assert_eq!(p.current_time(), 0.0);
        assert_eq!(p.clock(), 0.375);
        p.advance(0.5);
        assert_eq!(p.next_command(), None);
        p.advance(0.125);
        assert_eq!(p.next_command().as_deref(), Some("first"));
        assert_eq!(p.current_time(), 0.5, "the next section goes on from here");
        assert!(!p.is_finished());
        p.advance(0.25);
        assert_eq!(p.next_command(), None);
        p.advance(0.125);
        assert_eq!(p.next_command().as_deref(), Some("second"));
        assert!(p.is_finished());
        assert_eq!(p.clock(), 1.375);
    }

    /// hw.dll `0x10198e90`: 0.02 s late between the two recorded cameras, the short way round.
    #[test]
    fn the_camera_is_the_recorded_one_between_two_messages() {
        let camera = |time, x, yaw, gun_model| RecordedCamera {
            time,
            eye: Vec3::new(x, 0.0, 0.0),
            angles: Vec3::new(0.0, yaw, 0.0),
            gun_origin: Vec3::new(x, 1.0, 0.0),
            gun_model,
            simorg: Vec3::new(x, 0.0, -17.0),
            map_only: time == 3.0,
            intermission: false,
        };
        let list = VecDeque::from([
            camera(3.0, 30.0, -170.0, 3),
            camera(2.0, 20.0, 170.0, 2),
            camera(1.0, 10.0, 0.0, 1),
        ]);
        let (c, between) = RecordedCamera::at(&list, 2.52).unwrap();
        assert!(between);
        assert!((c.eye.x - 25.0).abs() < 1e-3, "{c:?}");
        assert!((c.gun_origin - Vec3::new(25.0, 1.0, 0.0)).length() < 1e-3);
        assert!((c.simorg - Vec3::new(25.0, 0.0, -17.0)).length() < 1e-3);
        assert!((c.angles.y.abs() - 180.0).abs() < 0.01, "{c:?}");
        assert_eq!(c.gun_model, 3);

        let (c, _) = RecordedCamera::at(&list, 1.52).unwrap();
        assert!((c.eye.x - 15.0).abs() < 1e-3);
        assert_eq!(c.gun_model, 2);
        assert!(
            c.map_only,
            "the newest one tells whether the world is drawn"
        );

        // Never past the newest one.
        assert_eq!(RecordedCamera::at(&list, 9.0).unwrap().0.eye.x, 30.0);
        // Older than all of them: the newest one, and the gun stays.
        assert_eq!(
            RecordedCamera::at(&list, 0.5).unwrap(),
            (camera(3.0, 30.0, -170.0, 3), false)
        );
        assert_eq!(RecordedCamera::at(&VecDeque::new(), 1.0), None);
    }

    /// The server's message puts the scope up; the world waits for the next recorded client data,
    /// with which the HUD takes the zoom of the recording client.
    #[test]
    fn the_scope_comes_before_the_view_zooms() {
        let zoom = |fov: f32| {
            let mut d = 1i32.to_le_bytes().to_vec();
            d.extend(fov.to_le_bytes());
            DemoFrameData::DemoBuffer(d)
        };
        let data = || {
            DemoFrameData::ClientData(DemoClientData {
                origin: Vec3::ZERO,
                viewangles: Vec3::ZERO,
                weapon_bits: 0,
                fov: 90.0,
            })
        };
        let mut p = player_of(vec![
            vec![next_section(9.0)],
            vec![
                frame(0.0, zoom(90.0)),
                frame(0.0, data()),
                message(0.0, 1.0, 0.0, 5),
                message(0.0, 2.0, 0.0, 5),
                message(0.25, 3.0, 0.0, 6),
                frame(0.5, zoom(40.0)),
                frame(0.5, data()),
                command(5.0, "later"),
                next_section(5.0),
            ],
        ]);
        p.advance(0.125);
        let zooms = |p: &DemoPlayer| (p.fx().hud.field_of_view(90.0), p.view_fov());
        assert_eq!(zooms(&p), (90, 90.0));
        p.advance(0.25);
        p.state.fx.hud.fov = 40;
        assert_eq!(zooms(&p), (40, 90.0));
        p.advance(0.5);
        assert_eq!(zooms(&p), (40, 40.0));
    }

    /// The gun a camera names is drawn from the next picture on.
    #[test]
    fn the_recorded_gun_is_shown() {
        let mut p = player_of(vec![
            vec![next_section(9.0)],
            vec![
                message(0.0, 1.0, 0.0, 5),
                message(0.0, 2.0, 0.0, 5),
                message(0.25, 3.0, 0.0, 6),
                message(0.5, 4.0, 0.0, 7),
                command(5.0, "later"),
                next_section(5.0),
            ],
        ]);
        p.advance(0.125);
        p.advance(0.375);
        p.advance(0.25);
        let c = p.camera().unwrap();
        assert!((3.0..4.0).contains(&c.eye.x), "{c:?}");
        assert_eq!(c.gun_origin, Vec3::new(c.eye.x, 1.0, 0.0));
        assert_eq!(c.gun_model, 0, "not in the picture yet");
        assert_eq!(p.camera().unwrap().gun_model, 7);
        p.set_force_hltv(true);
        assert_eq!(p.camera(), None);
    }

    #[test]
    fn recorder_and_player_support_playback_timedemo_and_rewind_seek() {
        let mut rec = DemoRecorder::new("de_dust2", "cstrike", 0xABCD_1234, 48);

        let mut sw = MsgWriter::new();
        write_svc_serverinfo(
            &mut sw,
            &ServerInfoMsg {
                protocol: 48,
                spawn_count: 1,
                map_crc: 0xABCD_1234,
                client_dll_md5: [0; 16],
                max_clients: 16,
                player_slot: 0,
                is_deathmatch: true,
                game_dir: "cstrike".into(),
                hostname: "DemoTest".into(),
                map_path: "maps/de_dust2.bsp".into(),
                map_cycle: String::new(),
                vac_secure: false,
            },
        );
        rec.record_svc_packet(10.0, true, sw.as_slice(), DemoNetMsgInfo::default(), [1; 7]);
        rec.mark_signon_complete(10.05);

        for i in 0..=6 {
            let t = 11.0 + (i as f64) * 1.0;
            let mut pw = MsgWriter::new();
            write_svc_time(&mut pw, (i + 1) as f32);
            write_svc_setangle(&mut pw, Vec3::new(0.0, (i as f32) * 30.0, 0.0));
            write_svc_print(&mut pw, &format!("tick {i}\n"));
            let mut info = DemoNetMsgInfo::default();
            info.ref_params.viewangles = Vec3::new(0.0, (i as f32) * 30.0, 0.0);
            rec.record_svc_packet(t, false, pw.as_slice(), info, [i + 2; 7]);
        }

        let dem_bytes = rec.finish().unwrap();
        // From the start a timedemo has as many frames as there are messages of the server, also
        // of those before the game.
        let mut player = DemoPlayer::from_bytes(&dem_bytes).unwrap();
        player.start_timedemo();
        let mut frames = 0;
        while !player.is_finished() {
            player.advance(0.0005);
            frames += 1;
            assert_eq!(player.take_console_lines().is_empty(), frames <= 1);
        }
        assert_eq!(frames, 1 + 7);

        let mut player = DemoPlayer::from_bytes(&dem_bytes).unwrap();
        assert_eq!(player.map_name(), "maps/de_dust2.bsp");
        assert!(player.total_duration() >= 5.9);

        // The start frame and the second message start the time of the demo again.
        for dt in [0.1, 2.1, 4.2] {
            player.advance(dt);
        }
        assert!((player.current_time() - 4.2).abs() < 1e-6);
        assert!((player.view_angles().unwrap().y - 90.0).abs() < 0.01);

        // Seek backward to 2.2s -> must rewind viewangles back to ~30 deg (16-bit wire angle).
        player.seek(2.2);
        assert!((player.current_time() - 2.2).abs() < 1e-6);
        assert!((player.view_angles().unwrap().y - 30.0).abs() < 0.01);

        // From there a timedemo shows one message with every frame, however short the frame is.
        let _ = player.take_console_lines();
        player.start_timedemo();
        for (tick, seconds) in [(2, 3.0), (3, 4.0), (4, 5.0), (5, 6.0), (6, 7.0)] {
            assert!(!player.is_finished());
            player.advance(0.0005);
            assert_eq!(player.take_console_lines(), [format!("tick {tick}\n")]);
            assert_eq!(player.clock(), seconds, "the clock of the server");
            let yaw = f64::from(player.camera().unwrap().angles.y);
            assert_eq!(yaw, f64::from(tick) * 30.0, "the camera of that message");
        }
        assert!(player.is_finished());
    }

    #[test]
    fn gap_160_demo_playback_accumulates_every_additive_view_turn() {
        // `svc_addangle` after `svc_setangle`, twice: the playback view is the sum and the
        // session gets the updates in order (`Set`, `AddYaw`, `AddYaw`) so the shell can turn
        // the camera the same way.
        let mut rec = DemoRecorder::new("de_dust2", "cstrike", 1, 48);
        let mut sw = MsgWriter::new();
        write_svc_serverinfo(
            &mut sw,
            &ServerInfoMsg {
                protocol: 48,
                spawn_count: 1,
                map_crc: 1,
                client_dll_md5: [0; 16],
                max_clients: 1,
                player_slot: 0,
                is_deathmatch: false,
                game_dir: "cstrike".into(),
                hostname: "t".into(),
                map_path: "maps/de_dust2.bsp".into(),
                map_cycle: String::new(),
                vac_secure: false,
            },
        );
        rec.record_svc_packet(1.0, true, sw.as_slice(), DemoNetMsgInfo::default(), [1; 7]);
        rec.mark_signon_complete(1.05);
        let mut pw = MsgWriter::new();
        write_svc_setangle(&mut pw, Vec3::new(0.0, 100.0, 0.0));
        cs_proto48::messages::write_svc_addangle(&mut pw, 15.0);
        cs_proto48::messages::write_svc_addangle(&mut pw, -40.0);
        rec.record_svc_packet(2.0, false, pw.as_slice(), DemoNetMsgInfo::default(), [2; 7]);
        let mut player = DemoPlayer::from_bytes(&rec.finish().unwrap()).unwrap();
        // The start frame starts the clock.
        player.advance(0.1);
        player.advance(1.1);
        assert!((player.view_angles().unwrap().y - 75.0).abs() < 0.2);
        let updates = player.take_view_angle_updates();
        assert_eq!(updates.len(), 3);
        assert!(matches!(updates[0], ViewAngleUpdate::Set(_)));
        let yaws: Vec<f32> = updates
            .iter()
            .filter_map(|u| match u {
                ViewAngleUpdate::AddYaw(y) => Some(*y),
                _ => None,
            })
            .collect();
        assert_eq!(yaws.len(), 2);
        assert!((yaws[0] - 15.0).abs() < 0.01 && (yaws[1] + 40.0).abs() < 0.01);
    }

    #[test]
    fn gap_121_playback_applies_addangle_and_decalname() {
        let mut rec = DemoRecorder::new("de_dust2", "cstrike", 1, 48);
        let mut sw = MsgWriter::new();
        write_svc_serverinfo(
            &mut sw,
            &ServerInfoMsg {
                protocol: 48,
                spawn_count: 1,
                map_crc: 1,
                client_dll_md5: [0; 16],
                max_clients: 16,
                player_slot: 0,
                is_deathmatch: true,
                game_dir: "cstrike".into(),
                hostname: "t".into(),
                map_path: "maps/de_dust2.bsp".into(),
                map_cycle: String::new(),
                vac_secure: false,
            },
        );
        rec.record_svc_packet(1.0, true, sw.as_slice(), DemoNetMsgInfo::default(), [1; 7]);
        rec.mark_signon_complete(1.05);
        let mut pw = MsgWriter::new();
        write_svc_setangle(&mut pw, Vec3::new(0.0, 10.0, 0.0));
        cs_proto48::messages::write_svc_addangle(&mut pw, 30.0);
        let mut decal = vec![cs_proto48::messages::svc::DECALNAME, 7];
        decal.extend_from_slice(b"{shot1\0");
        pw.write_bytes(&decal);
        rec.record_svc_packet(2.0, false, pw.as_slice(), DemoNetMsgInfo::default(), [2; 7]);
        let mut player = DemoPlayer::from_bytes(&rec.finish().unwrap()).unwrap();
        // The start frame starts the clock.
        player.advance(0.1);
        player.advance(1.1);
        assert!((player.view_angles().unwrap().y - 40.0).abs() < 0.1);
        let updates = player.take_view_angle_updates();
        assert_eq!(updates.len(), 2);
        assert!(matches!(updates[0], ViewAngleUpdate::Set(_)));
        let ViewAngleUpdate::AddYaw(yaw) = updates[1] else {
            panic!("second update is the additive yaw");
        };
        assert!((yaw - 30.0).abs() < 0.01);
        assert_eq!(
            player.precache().decals.get(&7).map(|e| e.name.as_str()),
            Some("{shot1")
        );
    }

    #[test]
    fn gap_121_dem_save_roundtrips_and_dem_forcehltv_is_held_by_the_player() {
        let mut rec = DemoRecorder::new("de_dust2", "cstrike", 1, 48);
        let mut sw = MsgWriter::new();
        write_svc_serverinfo(
            &mut sw,
            &ServerInfoMsg {
                protocol: 48,
                spawn_count: 1,
                map_crc: 1,
                client_dll_md5: [0; 16],
                max_clients: 16,
                player_slot: 0,
                is_deathmatch: true,
                game_dir: "cstrike".into(),
                hostname: "t".into(),
                map_path: "maps/de_dust2.bsp".into(),
                map_cycle: String::new(),
                vac_secure: false,
            },
        );
        rec.record_svc_packet(1.0, true, sw.as_slice(), DemoNetMsgInfo::default(), [1; 7]);
        rec.mark_signon_complete(1.05);
        let mut pw = MsgWriter::new();
        write_svc_print(&mut pw, "hello\n");
        rec.record_svc_packet(2.0, false, pw.as_slice(), DemoNetMsgInfo::default(), [2; 7]);
        let mut player = DemoPlayer::from_bytes(&rec.finish().unwrap()).unwrap();
        assert!(!player.force_hltv());
        player.set_force_hltv(true);
        assert!(player.force_hltv());
        let saved = player.to_bytes().expect("dem_save bytes");
        let again = DemoPlayer::from_bytes(&saved).expect("the saved demo plays");
        assert_eq!(again.map_name(), "maps/de_dust2.bsp");
        assert!((again.total_duration() - player.total_duration()).abs() < 1e-6);
    }

    fn gap121_hltv_player() -> DemoPlayer {
        let mut rec = DemoRecorder::new("de_dust2", "cstrike", 1, 48);
        let mut sw = MsgWriter::new();
        write_svc_serverinfo(
            &mut sw,
            &ServerInfoMsg {
                protocol: 48,
                spawn_count: 1,
                map_crc: 1,
                client_dll_md5: [0; 16],
                max_clients: 16,
                player_slot: 0,
                is_deathmatch: true,
                game_dir: "cstrike".into(),
                hostname: "t".into(),
                map_path: "maps/de_dust2.bsp".into(),
                map_cycle: String::new(),
                vac_secure: false,
            },
        );
        rec.record_svc_packet(1.0, true, sw.as_slice(), DemoNetMsgInfo::default(), [1; 7]);
        rec.mark_signon_complete(1.05);
        let mut pw = MsgWriter::new();
        write_svc_print(&mut pw, "x\n");
        rec.record_svc_packet(2.0, false, pw.as_slice(), DemoNetMsgInfo::default(), [2; 7]);
        let mut player = DemoPlayer::from_bytes(&rec.finish().unwrap()).unwrap();
        for (n, x) in [(1u16, 10.0f32), (3, 30.0), (5, 50.0), (40, 400.0)] {
            player.state.latest_entities.insert(
                n,
                GoldSrcEntityState {
                    number: n,
                    origin: Vec3::new(x, 0.0, 0.0),
                    solid: 3,
                    ..Default::default()
                },
            );
        }
        player
    }

    #[test]
    fn gap_121_forcehltv_off_keeps_the_recorded_players_own_view() {
        let mut player = gap121_hltv_player();
        assert!(!player.force_hltv());
        assert!(player.hltv_client_data().is_none());
        assert!(!player.hltv_command("specmode 4"));
    }

    #[test]
    fn gap_121_forcehltv_makes_a_spectator_camera_over_the_recorded_players() {
        let mut player = gap121_hltv_player();
        player.set_force_hltv(true);
        // Only player entities (1..=maxclients) can be followed, not entity 40.
        assert_eq!(player.hltv_players(), vec![1, 3, 5]);
        let cd = player.hltv_client_data().expect("spectator clientdata");
        // Chase free on the first player, not alive (iuser1 != 0), positioned on the target.
        assert_eq!((cd.iuser1, cd.iuser2), (2, 1));
        assert_eq!(cd.origin, Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(cd.health, 0.0);

        // follownext walks the players and wraps; `follownext 1` goes back.
        assert!(player.hltv_command("follownext"));
        assert_eq!(player.hltv_target(), Some(3));
        assert!(player.hltv_command("follownext"));
        assert!(player.hltv_command("follownext"));
        assert_eq!(player.hltv_target(), Some(1));
        assert!(player.hltv_command("follownext 1"));
        assert_eq!(player.hltv_target(), Some(5));

        // specmode: in eye, roaming, and an invalid mode is refused.
        assert!(player.hltv_command("specmode 4"));
        assert_eq!(player.hltv_client_data().unwrap().iuser1, 4);
        assert_eq!(player.hltv_client_data().unwrap().fov, 90.0);
        player.fx_mut().hud.player_fov.insert(5, 40);
        assert_eq!(player.hltv_client_data().unwrap().fov, 40.0);
        assert_eq!(player.hud().crosshair, 0);
        let model = |index, name: &str| {
            let entry = crate::precache::PrecacheEntry {
                name: name.into(),
                download_size: 0,
                flags: 0,
            };
            (index, entry)
        };
        player
            .state
            .precache
            .models
            .extend([model(8, "models/v_ak47.mdl"), model(9, "models/p_ak47.mdl")]);
        let watched = player.state.latest_entities.get_mut(&5).unwrap();
        (watched.weaponmodel, watched.angles) = (9, Vec3::new(-10.0, 50.0, 0.0));
        assert_eq!(player.hltv_client_data().unwrap().viewmodel, 8);
        assert!(player.hltv_command("specmode 3"));
        assert_eq!(player.take_view_angles(), [Vec3::new(30.0, 50.0, 0.0)]);
        assert_eq!(player.hltv_client_data().unwrap().viewmodel, 0);
        assert_eq!(player.hltv_camera().unwrap().mode, 3);
        assert_eq!(player.hltv_client_data().unwrap().fov, 90.0);
        assert_eq!(player.hud().crosshair, 0, "nor has the free look");
        assert!(!player.hltv_command("specmode 9"));
        assert_eq!(player.hltv_camera().unwrap().mode, 3);

        // A target that left the frame falls back to the first player.
        player.state.latest_entities.remove(&5);
        assert_eq!(player.hltv_target(), Some(1));
    }

    #[test]
    fn gap_121_forcehltv_follow_by_name_uses_the_recorded_userinfo() {
        let mut player = gap121_hltv_player();
        player.set_force_hltv(true);
        // Slot 2 is entity 3.
        player
            .state
            .userinfos
            .insert(2, "\\name\\Alice\\model\\gign".to_string());
        assert!(player.hltv_command("follow alice"));
        assert_eq!(player.hltv_target(), Some(3));
        assert!(!player.hltv_command("follow nobody"));
    }

    #[test]
    fn gap_121_forcehltv_roaming_flies_on_the_movement_commands() {
        use cs_proto48::delta::GoldSrcUserCmd;
        let mut player = gap121_hltv_player();
        player.set_force_hltv(true);
        let cmd = |fwd: f32, side: f32, up: f32, yaw: f32| GoldSrcUserCmd {
            msec: 10,
            forwardmove: fwd,
            sidemove: side,
            upmove: up,
            viewangles: Vec3::new(0.0, yaw, 0.0),
            ..Default::default()
        };
        // Not roaming: movement commands do nothing (chase camera sits on its target).
        player.hltv_fly(&cmd(400.0, 0.0, 0.0, 0.0));
        assert_eq!(
            player.hltv_client_data().unwrap().origin,
            Vec3::new(10.0, 0.0, 0.0)
        );

        // Roaming starts where the chase camera was and flies with +forward along the view.
        assert!(player.hltv_command("specmode 3"));
        let start = player.hltv_client_data().unwrap().origin;
        assert_eq!(start, Vec3::new(10.0, 0.0, 0.0));
        for _ in 0..50 {
            player.hltv_fly(&cmd(400.0, 0.0, 0.0, 90.0));
        }
        let o = player.hltv_client_data().unwrap().origin;
        assert!(o.y > start.y + 20.0, "flew along +y (yaw 90): {o:?}");
        assert!((o.x - start.x).abs() < 1.0 && (o.z - start.z).abs() < 1.0);
        // Speed is capped at the movevars' spectator max speed (default 500 u/s).
        // The messages for the recorded player do not touch the crosshair.
        player.state.fx.hud.crosshair = 1;
        let _ = player.update_effects(0.0);
        assert_eq!(player.hud().crosshair, 0);
        let v = player.hltv_camera().unwrap().free_velocity.length();
        assert!(v <= 500.0 + 1.0, "{v}");

        // +moveup climbs, +moveleft strafes against the right vector.
        let before = player.hltv_client_data().unwrap().origin;
        for _ in 0..20 {
            player.hltv_fly(&cmd(0.0, 0.0, 400.0, 0.0));
        }
        assert!(player.hltv_client_data().unwrap().origin.z > before.z + 5.0);

        // Friction brings the camera to rest when the keys are released.
        for _ in 0..600 {
            player.hltv_fly(&cmd(0.0, 0.0, 0.0, 0.0));
        }
        assert_eq!(player.hltv_camera().unwrap().free_velocity, Vec3::ZERO);

        // Leaving and re-entering roaming restarts at the followed player, not the old spot.
        assert!(player.hltv_command("specmode 2"));
        assert_eq!(
            player.hltv_client_data().unwrap().origin,
            Vec3::new(10.0, 0.0, 0.0)
        );
    }
}
