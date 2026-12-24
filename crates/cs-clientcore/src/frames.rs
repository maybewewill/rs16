//! The frame ring, the client clock and the dispatch of the messages that feed the entity
//! store: `svc_time`, `svc_clientdata`, `svc_packetentities` / `svc_deltapacketentities`,
//! `svc_spawnbaseline` (and `svc_serverinfo`, `svc_newmovevars`, `svc_setpause`, which carry
//! values the store needs).
//!
//! Ported from Xash3D FWGS (GPL-3.0-or-later; read 2026-11-23): `engine/client/cl_frame.c`
//! (`CL_ValidateDeltaPacket`, `CL_ParsePacketEntities`, `CL_EmitEntities`),
//! `engine/client/cl_parse_gs.c` (`CL_ParsePacketEntitiesGS`, `CL_FlushEntityPacketGS`: the
//! GoldSrc wire path), `engine/client/cl_parse.c` (`CL_ParseServerTime`, `CL_ParseClientData`'s
//! frame bookkeeping) and `engine/client/cl_main.c` (`CL_AdjustClock`, `CL_ReadPackets`).
//!
//! Instanced baselines (`svc_spawnbaseline`'s second list) are applied by the parser: it keeps
//! them in `SvcParseContext::instance_baselines` and uses them as the base of an entity that
//! asks for one, so the entity set that arrives here is already complete.
//!
//! The bit-level delta decoding of an entity packet is done by `cs_proto48::messages` when it
//! parses the message: what arrives here is the complete entity set of the new frame. This
//! module owns what Xash3D keeps around it: the 64-slot ring of frames, the check that a delta
//! is based on a frame the client really holds, which entities are new in a frame (their
//! interpolation starts over), and the clock the interpolation reads.

use std::collections::BTreeMap;
use std::sync::Arc;

use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState, GoldSrcWeaponData};
use cs_proto48::messages::{PacketEntitiesMsg, SvcMessage, SvcParseContext, entity_schema_name};

use crate::cvars::ClientCvars;
use crate::entities::{EntityStore, ProcessContext};
use crate::interp::{EmitInputs, EmitResult, InterpSettings};
use crate::precache::PrecacheTables;

/// `MULTIPLAYER_BACKUP` (`netchan.h`): the number of frames the client keeps. Xash3D uses 16
/// in a single-player game; this client only plays multiplayer protocol.
pub const UPDATE_BACKUP: usize = 64;
/// `CL_UPDATE_MASK`.
pub const UPDATE_MASK: u32 = UPDATE_BACKUP as u32 - 1;
/// `cl_clockreset`: the gap between the client clock and the server time that resets it.
pub const CLOCK_RESET: f64 = 0.1;
/// `cl_fixtimerate`: how many milliseconds a frame may move the client clock towards the
/// server time.
pub const FIX_TIME_RATE: f64 = 7.5;

/// One entity of a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameEntity {
    pub state: GoldSrcEntityState,
    /// The entity was not in the frame the update was based on (all of them in a full
    /// update): its interpolation starts over (`SETVISBIT( frame->flags, pack )`).
    pub is_new: bool,
}

/// `frame_t`: what one server packet carried.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    /// The netchan sequence of the packet; 0 for a slot never used.
    pub sequence: u32,
    /// The frame holds a usable entity set (`frame->valid`).
    pub valid: bool,
    /// `cl.mtime[0]` when the packet was parsed (`frame->time`).
    pub time: f64,
    /// The client's clock when it was parsed (`frame->receivedtime`).
    pub received_time: f64,
    /// The entities, by entity number.
    pub entities: Vec<FrameEntity>,
    pub clientdata: Option<GoldSrcClientData>,
    pub weapon_data: BTreeMap<u8, GoldSrcWeaponData>,
}

impl Frame {
    fn empty(sequence: u32) -> Self {
        Self {
            sequence,
            ..Self::default()
        }
    }

    pub fn entity(&self, number: u16) -> Option<&FrameEntity> {
        self.entities
            .binary_search_by_key(&number, |e| e.state.number)
            .ok()
            .map(|i| &self.entities[i])
    }

    pub fn contains(&self, number: u16) -> bool {
        self.entity(number).is_some()
    }
}

/// Why a delta update was not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaRefusal {
    /// The update is based on the frame it arrived in or on one that is `UPDATE_MASK` or more
    /// packets old (`CL_ValidateDeltaPacket`: "update too old", "delta frame is too old").
    TooOld,
    /// The update is based on a frame the client does not hold: never received or lost. The
    /// original takes whatever its ring has in that place (hw.dll `0x1019f0d0`).
    UnknownFrame,
}

/// What [`ClientFrames::handle`] did with a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOutcome {
    /// Not a message the frames care about, or one that changes no frame.
    Ignored,
    /// An entity update became the current frame.
    Applied,
    /// An entity update was read and thrown away. The caller must stop acknowledging frames
    /// (`cl.validsequence = 0`, so no `clc_delta` goes out) and the server then sends a full
    /// update.
    Refused(DeltaRefusal),
}

/// `CL_ValidateDeltaPacket` for the ring `frames`: may an update that arrived in packet
/// `incoming_sequence` be based on packet `old_packet` (the low byte of its sequence)?
/// The full base sequence is rebuilt from the byte (`incoming - ((incoming - old) & 0xFF)`)
/// and the ring must hold exactly that packet. Whether that frame may be drawn does not matter:
/// a demo stores the parts of one packet as messages of their own, and every one of them takes
/// the frame back (see [`ClientFrames::start_message`]).
pub fn validate_delta_packet(
    frames: &FrameRing,
    incoming_sequence: u32,
    old_packet: u8,
) -> Result<(), DeltaRefusal> {
    let subtracted = incoming_sequence.wrapping_sub(u32::from(old_packet)) & 0xFF;
    if subtracted == 0 || subtracted >= UPDATE_MASK {
        return Err(DeltaRefusal::TooOld);
    }
    let base = incoming_sequence
        .checked_sub(subtracted)
        .ok_or(DeltaRefusal::UnknownFrame)?;
    match frames.get(base) {
        Some(_) => Ok(()),
        None => Err(DeltaRefusal::UnknownFrame),
    }
}

/// `cl.frames`.
#[derive(Debug, Clone)]
pub struct FrameRing {
    /// Shared with the copies of the ring (the keyframes of a demo) until one side writes.
    frames: Vec<Arc<Frame>>,
}

impl Default for FrameRing {
    fn default() -> Self {
        Self {
            frames: vec![Arc::default(); UPDATE_BACKUP],
        }
    }
}

impl FrameRing {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The slot `sequence` maps to, whatever it holds.
    fn slot(&self, sequence: u32) -> &Frame {
        &self.frames[(sequence & UPDATE_MASK) as usize]
    }

    /// The frame of packet `sequence`, if the ring still holds it.
    pub fn get(&self, sequence: u32) -> Option<&Frame> {
        let f = self.slot(sequence);
        (f.sequence == sequence && sequence != 0).then_some(f)
    }

    /// The slot of `sequence` for writing; a slot that held another packet starts empty
    /// (`cl.frames[...].valid = false` at the start of every packet).
    pub(crate) fn begin(&mut self, sequence: u32) -> &mut Frame {
        let f = &mut self.frames[(sequence & UPDATE_MASK) as usize];
        if f.sequence != sequence {
            *f = Arc::new(Frame::empty(sequence));
        }
        Arc::make_mut(f)
    }
}

/// The client's clock: `cl.time`, `cl.oldtime`, `cl.mtime[]` and `cl.timedelta`.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientClock {
    pub time: f64,
    pub oldtime: f64,
    /// The server times of the last two `svc_time` messages, newest first.
    pub mtime: [f64; 2],
    pub timedelta: f64,
}

impl Default for ClientClock {
    fn default() -> Self {
        // "because level starts from 1.0f second" (`CL_ParseServerData`).
        Self {
            time: 0.0,
            oldtime: 0.0,
            mtime: [1.0, 1.0],
            timedelta: 0.0,
        }
    }
}

impl ClientClock {
    /// `CL_ParseServerTime`.
    pub fn on_server_time(&mut self, server_time: f32, max_clients: u8) {
        if !server_time.is_finite() {
            return;
        }
        self.mtime[1] = self.mtime[0];
        self.mtime[0] = f64::from(server_time);
        if max_clients == 1 {
            self.time = self.mtime[0];
        }
        let dt = self.time - self.mtime[0];
        if dt.abs() > CLOCK_RESET {
            self.time = self.mtime[0];
            self.timedelta = 0.0;
        } else if dt != 0.0 {
            self.timedelta = dt;
        }
        if self.oldtime > self.time {
            self.oldtime = self.time;
        }
    }

    /// `CL_ReadPackets` (hw.dll `0x101a4d50`): the clock runs by the frame time, before the
    /// packets of the frame are read.
    pub fn advance(&mut self, frametime: f64) {
        self.oldtime = self.time;
        if frametime.is_finite() {
            self.time += frametime;
        }
    }

    /// `CL_LerpPoint` in a `timedemo` (hw.dll `0x1019d660`): the clock stands at the newest update,
    /// the length of the frame stays.
    pub fn stand_at_update(&mut self) {
        let frametime = self.time - self.oldtime;
        self.time = self.mtime[0];
        self.oldtime = self.time - frametime;
    }

    /// `CL_AdjustClock` (hw.dll `0x101a9350`): moves the clock a little towards the server's,
    /// by whole milliseconds unless [`FIX_TIME_RATE`] is less, so lag does not stretch it.
    pub fn adjust(&mut self) {
        if self.timedelta == 0.0 {
            return;
        }
        if self.timedelta.abs() >= 0.001 {
            let msec = (self.timedelta * 1000.0).trunc();
            let sign = if msec < 0.0 { 1.0 } else { -1.0 };
            let msec = FIX_TIME_RATE.min(msec.abs());
            let adjust = sign * (msec / 1000.0);
            if adjust.abs() < self.timedelta.abs() {
                self.timedelta += adjust;
                self.time += adjust;
            }
            if self.oldtime > self.time {
                self.oldtime = self.time;
            }
        }
    }
}

/// Everything the client keeps between server packets for the world it sees.
#[derive(Debug, Clone)]
pub struct ClientFrames {
    pub ring: FrameRing,
    pub clock: ClientClock,
    pub entities: EntityStore,
    pub settings: InterpSettings,
    /// `cl.validsequence`: the sequence of the last good entity update, 0 when the client
    /// cannot render a frame and must not acknowledge one.
    pub valid_sequence: u32,
    /// The messages come from a demo (`cls.demoplayback`).
    pub playback: bool,
    /// `cl.parsecount`: the sequence of the newest packet any message came from.
    pub parsecount: u32,
    /// `cl.paused` (`svc_setpause`).
    pub paused: bool,
    /// The server's `sv_cheats`, once it said (`svc_sendextrainfo`, hw.dll 0x101aa9d0).
    pub server_cheats: Option<bool>,
}

impl Default for ClientFrames {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientFrames {
    pub fn new() -> Self {
        Self {
            ring: FrameRing::default(),
            clock: ClientClock::default(),
            entities: EntityStore::default(),
            settings: InterpSettings::default(),
            valid_sequence: 0,
            playback: false,
            parsecount: 0,
            paused: false,
            server_cheats: None,
        }
    }

    /// Forgets the map: frames, entities and the clock (the settings stay).
    pub fn reset(&mut self) {
        let settings = self.settings.clone();
        let playback = self.playback;
        *self = Self::new();
        self.settings = settings;
        self.playback = playback;
    }

    /// Reads `ex_interp`, `cl_nointerp` and `cl_updaterate`.
    pub fn apply_cvars(&mut self, cvars: &ClientCvars) {
        self.settings.apply_cvars(cvars);
    }

    /// The frame of the newest packet (`cl.frames[cl.parsecountmod]`), if it is usable.
    pub fn current_frame(&self) -> Option<&Frame> {
        self.ring.get(self.parsecount).filter(|f| f.valid)
    }

    /// Whether the server is on this machine (loopback): `MOVETYPE_STEP` entities are then
    /// not lerped from the position history.
    pub fn set_remote_is_local(&mut self, local: bool) {
        self.settings.remote_is_local = local;
    }

    /// See [`InterpSettings::timedemo`].
    pub fn set_timedemo(&mut self, on: bool) {
        self.settings.timedemo = on;
    }

    /// The client's frame step, before the packets of the frame are read: eases the clock
    /// towards the server's, which is the end of the last frame (`CL_AdjustClock`), and advances
    /// it by `frametime` seconds.
    pub fn advance(&mut self, frametime: f64) {
        self.clock.adjust();
        self.clock.advance(frametime);
    }

    /// Takes one parsed server message of the packet with the netchan sequence
    /// `incoming_sequence`; `now` is the caller's clock (`host.realtime`).
    pub fn handle(
        &mut self,
        msg: &SvcMessage,
        ctx: &SvcParseContext,
        models: &PrecacheTables,
        incoming_sequence: u32,
        now: f64,
    ) -> FrameOutcome {
        match msg {
            SvcMessage::ServerInfo(info) => {
                self.reset();
                self.entities.max_clients = info.max_clients;
                self.entities.playernum = info.player_slot;
                FrameOutcome::Ignored
            }
            SvcMessage::Time(t) => {
                self.clock.on_server_time(*t, self.entities.max_clients);
                FrameOutcome::Ignored
            }
            SvcMessage::SendExtraInfo { cheats, .. } => {
                self.server_cheats = Some(*cheats);
                FrameOutcome::Ignored
            }
            SvcMessage::SetPause(paused) => {
                self.paused = *paused;
                FrameOutcome::Ignored
            }
            SvcMessage::NewMoveVars(mv) => {
                self.entities.max_velocity = mv.maxvelocity;
                FrameOutcome::Ignored
            }
            SvcMessage::SpawnBaseline { baselines, .. } => {
                for (&number, (ent_type, rec)) in baselines {
                    let name = entity_schema_name(number, *ent_type, ctx.max_clients);
                    if let Some(schema) = ctx.deltas.get(name) {
                        self.entities.set_baseline(GoldSrcEntityState::from_delta(
                            number, *ent_type, rec, schema,
                        ));
                    }
                }
                FrameOutcome::Ignored
            }
            SvcMessage::ClientData { parsed, .. } => {
                let weapon_data = ctx
                    .deltas
                    .get("weapon_data_t")
                    .map(|schema| {
                        ctx.weapondata_history
                            .get(&ctx.last_incoming_seq)
                            .into_iter()
                            .flatten()
                            .map(|(&i, rec)| (i, GoldSrcWeaponData::from_delta(rec, schema)))
                            .collect()
                    })
                    .unwrap_or_default();
                let frame = self.begin_packet(incoming_sequence, now);
                frame.clientdata = Some(parsed.clone());
                frame.weapon_data = weapon_data;
                FrameOutcome::Ignored
            }
            SvcMessage::PacketEntities(update) => {
                self.on_packet_entities(update, ctx, models, incoming_sequence, now)
            }
            _ => FrameOutcome::Ignored,
        }
    }

    /// The start of `CL_ParseServerMessage` (hw.dll `0x101a7cb0`): the frame of the packet cannot
    /// be drawn until an entity update of the message fills it. In a demo a packet that came in
    /// parts is several messages with one sequence, and after the last one nothing is drawn
    /// until the next update.
    pub fn start_message(&mut self, incoming_sequence: u32) {
        let frame = &mut self.ring.frames[(incoming_sequence & UPDATE_MASK) as usize];
        if frame.valid {
            Arc::make_mut(frame).valid = false;
        }
    }

    /// `CL_ParseClientData` / `CL_ParsePacketEntitiesGS` start of frame: `cl.parsecount =
    /// incoming_sequence`, `frame->time`, `frame->receivedtime` (`cl_parse.c`, in
    /// `CL_ParseClientData`). Only these two messages do it, not every message of a packet.
    fn begin_packet(&mut self, incoming_sequence: u32, now: f64) -> &mut Frame {
        self.parsecount = incoming_sequence;
        let time = self.clock.mtime[0];
        let frame = self.ring.begin(incoming_sequence);
        if frame.received_time == 0.0 {
            frame.received_time = now;
        }
        frame.time = time;
        frame
    }

    /// `CL_ParsePacketEntitiesGS` after the wire decoding.
    fn on_packet_entities(
        &mut self,
        update: &PacketEntitiesMsg,
        ctx: &SvcParseContext,
        models: &PrecacheTables,
        incoming_sequence: u32,
        now: f64,
    ) -> FrameOutcome {
        self.begin_packet(incoming_sequence, now);
        // `delta` without a base frame number cannot be told from a corrupt message.
        let old_packet = if update.is_delta {
            match update.delta_from_seq {
                Some(seq) => Some(seq),
                None => return self.refuse(incoming_sequence, DeltaRefusal::UnknownFrame),
            }
        } else {
            None
        };
        if let Some(old_packet) = old_packet
            && let Err(why) = validate_delta_packet(&self.ring, incoming_sequence, old_packet)
        {
            return self.refuse(incoming_sequence, why);
        }

        // Which entities were in the frame this update is based on: those that are not are
        // new (the first update has no base, so all of them are).
        let old = old_packet.and_then(|seq| {
            let base = incoming_sequence
                .checked_sub(incoming_sequence.wrapping_sub(u32::from(seq)) & 0xFF)?;
            self.ring.get(base)
        });
        let mut entities = Vec::with_capacity(update.entities.len());
        for (&number, (ent_type, rec)) in &update.entities {
            let name = entity_schema_name(number, *ent_type, ctx.max_clients);
            let Some(schema) = ctx.deltas.get(name) else {
                continue;
            };
            entities.push(FrameEntity {
                state: GoldSrcEntityState::from_delta(number, *ent_type, rec, schema),
                is_new: old.is_none_or(|f| !f.contains(number)),
            });
        }

        let frame = self.ring.begin(incoming_sequence);
        frame.entities = entities;
        frame.valid = true;
        frame.time = self.clock.mtime[0];
        // "mark current delta state"
        self.valid_sequence = incoming_sequence;

        let cx = ProcessContext {
            parsecount: incoming_sequence,
            mtime: self.clock.mtime[0],
            time: self.clock.time,
            models,
            settings: &self.settings,
        };
        if let Some(frame) = self.ring.get(incoming_sequence) {
            self.entities.process_packet(frame, &cx);
        }
        FrameOutcome::Applied
    }

    /// `CL_FlushEntityPacketGS`: the update is dropped, the frame is invalid, and
    /// `cl.validsequence = 0` ("can't render a frame").
    fn refuse(&mut self, incoming_sequence: u32, why: DeltaRefusal) -> FrameOutcome {
        let frame = self.ring.begin(incoming_sequence);
        frame.valid = false;
        frame.entities.clear();
        self.valid_sequence = 0;
        FrameOutcome::Refused(why)
    }

    /// `CL_EmitEntities` (hw.dll `0x1019d660`): interpolates the newest frame and lists what the
    /// renderer draws. Empty before the first good update or when the newest packet had no
    /// entity update.
    pub fn emit(&mut self, inputs: &EmitInputs) -> EmitResult {
        let nothing = EmitResult {
            no_frame: true,
            ..EmitResult::default()
        };
        if self.valid_sequence == 0 {
            return nothing;
        }
        let Some(frame) = self.ring.get(self.parsecount).filter(|f| f.valid) else {
            return nothing;
        };
        // The server's time stands still, as in a paused game: so does the client's. A demo keeps
        // the length of the frame.
        if self.clock.mtime[0] == self.clock.mtime[1] {
            let step = self.clock.time - self.clock.oldtime;
            self.clock.time = self.clock.mtime[0];
            if self.playback {
                self.clock.oldtime = self.clock.time - step;
            }
        }
        crate::interp::emit_entities(
            &mut self.entities,
            frame,
            &self.clock,
            &self.settings,
            inputs,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timedemo_stands_at_the_update_and_keeps_the_length_of_the_frame() {
        let mut c = ClientClock::default();
        c.on_server_time(5.0, 2);
        for update in 1..=4u8 {
            c.advance(0.0005);
            c.on_server_time(5.0 + f32::from(update) * 0.0625, 2);
            c.stand_at_update();
            assert_eq!(c.time, 5.0 + f64::from(update) * 0.0625);
            assert!((c.time - c.oldtime - 0.0005).abs() < 1e-9);
        }
    }

    #[test]
    fn a_copy_of_the_ring_keeps_its_frames_while_the_ring_goes_on() {
        let mut frames = ClientFrames::default();
        for sequence in 1..=3 {
            let frame = frames.ring.begin(sequence);
            frame.valid = true;
            frame.time = f64::from(sequence);
        }
        let kept = frames.clone();
        frames.start_message(3);
        frames.ring.begin(2).time = 20.0;
        frames.ring.begin(1 + UPDATE_BACKUP as u32).time = 30.0;
        for sequence in 1..=3u32 {
            let frame = &kept.ring.frames[sequence as usize];
            assert_eq!(frame.sequence, sequence);
            assert!(frame.valid);
            assert_eq!(frame.time, f64::from(sequence));
        }
        assert!(!frames.ring.frames[3].valid);
        assert_eq!(frames.ring.frames[2].time, 20.0);
        assert_eq!(frames.ring.frames[1].sequence, 1 + UPDATE_BACKUP as u32);
    }

    #[test]
    fn server_time_resets_a_clock_that_ran_off() {
        let mut c = ClientClock::default();
        c.on_server_time(10.0, 8);
        assert_eq!(c.time, 10.0);
        assert_eq!(c.timedelta, 0.0);
        // Small gap: the clock stays, the difference is remembered.
        c.time = 10.05;
        c.on_server_time(10.01, 8);
        assert_eq!(c.time, 10.05);
        assert!((c.timedelta - 0.04).abs() < 1e-6);
        // Large gap: reset.
        c.time = 12.0;
        c.on_server_time(10.1, 8);
        assert_eq!(c.time, f64::from(10.1f32));
        assert_eq!(c.timedelta, 0.0);
    }

    #[test]
    fn the_clock_is_eased_towards_the_server() {
        let mut c = ClientClock {
            time: 10.05,
            mtime: [10.0, 9.9],
            timedelta: 0.05,
            ..ClientClock::default()
        };
        c.adjust();
        // Moves back by at most 7.5 ms.
        assert!((c.time - 10.0425).abs() < 1e-9);
        assert!((c.timedelta - 0.0425).abs() < 1e-9);
        // Whole milliseconds of a smaller gap.
        c.timedelta = 0.0035;
        c.adjust();
        assert!((c.time - 10.0395).abs() < 1e-9);
        assert!((c.timedelta - 0.0005).abs() < 1e-9);
        c.adjust();
        assert!((c.time - 10.0395).abs() < 1e-9);
    }

    #[test]
    fn a_paused_clock_stands_still() {
        let mut f = ClientFrames::new();
        f.valid_sequence = 1;
        f.parsecount = 1;
        f.ring.begin(1).valid = true;
        f.clock.on_server_time(4.99, 8);
        f.clock.on_server_time(5.0, 8);
        f.advance(0.01);
        f.emit(&EmitInputs::default());
        assert!((f.clock.time - 5.0).abs() < 0.02 && f.clock.time != 5.0);
        // A paused server keeps sending the same time.
        for _ in 0..5 {
            f.advance(0.01);
            f.clock.on_server_time(5.0, 8);
            f.emit(&EmitInputs::default());
            assert_eq!(f.clock.time, 5.0);
        }
    }

    #[test]
    fn delta_refusal_and_non_finite_clock_do_not_panic_or_poison() {
        let ring = FrameRing::default();
        assert_eq!(
            validate_delta_packet(&ring, 5, 250),
            Err(DeltaRefusal::UnknownFrame)
        );
        let mut c = ClientClock::default();
        c.on_server_time(5.0, 8);
        c.on_server_time(f32::NAN, 8);
        c.advance(f64::INFINITY);
        assert!(c.time.is_finite() && c.mtime[0].is_finite());
    }
}
