//! The client's entity store: one [`ClientEntity`] per entity number with the current and the
//! previous state, the position history interpolation reads and the latched variables the
//! studio renderer lerps with.
//!
//! Ported from Xash3D FWGS `engine/client/cl_frame.c` (GPL-3.0-or-later; read 2026-11-23):
//! `CL_UpdatePositions`, `CL_ResetPositions`, `CL_EntityTeleported`, `CL_CompareTimestamps`,
//! `CL_EntityIgnoreLerp`, `CL_EntityCustomLerp`, `CL_UpdateLatchedVars`, `CL_ResetLatchedVars`,
//! `CL_ProcessEntityUpdate`, `CL_ResetLatchedState` and `CL_ProcessPacket`; the baseline part of
//! `CL_ParseBaseline` (`cl_parse.c`).
//!
//! What the engine does with a model and this store has no access to is taken from the model's
//! name instead: [`ModelKind::from_name`] tells brush, sprite and studio models apart the way
//! `Mod_*` does by the file's header; Xash3D's `mod_alias` (Quake models) does not exist in
//! GoldSrc and is left out.

use std::collections::BTreeMap;

use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};
use cs_proto48::messages::ENTITY_NORMAL;
use glam::Vec3;

use crate::frames::Frame;
use crate::interp::InterpSettings;
use crate::precache::PrecacheTables;

/// `clgame.maxEntities` for GoldSrc: the entity number is 11 bits on the wire.
pub const MAX_ENTITIES: u16 = 2048;
/// `HISTORY_MAX` (`common/cl_entity.h:62`, Xash3D FWGS): the number of positions an entity remembers.
pub const HISTORY_MAX: usize = 64;
pub const HISTORY_MASK: u32 = HISTORY_MAX as u32 - 1;

/// `entity_state_t::effects` bits (`const.h`).
pub mod ef {
    pub const BRIGHTFIELD: u32 = 1;
    pub const MUZZLEFLASH: u32 = 2;
    pub const BRIGHTLIGHT: u32 = 4;
    pub const DIMLIGHT: u32 = 8;
    pub const INVLIGHT: u32 = 16;
    pub const NOINTERP: u32 = 32;
    pub const LIGHT: u32 = 64;
    pub const NODRAW: u32 = 128;
}

/// `MOVETYPE_*` (`ReHLDS common/const.h:95-108`; `MOVETYPE_COMPOUND` in Xash3D FWGS
/// `common/const.h:83`).
pub mod movetype {
    pub const NONE: u8 = 0;
    pub const WALK: u8 = 3;
    pub const STEP: u8 = 4;
    pub const FLY: u8 = 5;
    pub const TOSS: u8 = 6;
    pub const PUSH: u8 = 7;
    pub const NOCLIP: u8 = 8;
    pub const FLYMISSILE: u8 = 9;
    pub const BOUNCE: u8 = 10;
    pub const BOUNCEMISSILE: u8 = 11;
    pub const FOLLOW: u8 = 12;
    pub const COMPOUND: u8 = 14;
}

/// `EFLAG_SLERP` of `entity_state_t::eflags`.
pub const EFLAG_SLERP: u8 = 1;

/// What kind of model an entity shows (`model_t::type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    /// A map or a submodel (`maps/x.bsp`, `*3`): `mod_brush`.
    Brush,
    /// A sprite: `mod_sprite`.
    Sprite,
    /// A studio model: `mod_studio`.
    Studio,
}

impl ModelKind {
    /// The kind of the model the server calls `name` in its precache list. A name that is none
    /// of the three (an empty slot, a generic file) has no kind: the entity is not drawn, as
    /// Xash3D does for an entity whose `model` is `NULL`.
    pub fn from_name(name: &str) -> Option<Self> {
        if name.starts_with('*') {
            return Some(Self::Brush);
        }
        let ext = name.rsplit_once('.')?.1;
        if ext.eq_ignore_ascii_case("bsp") {
            Some(Self::Brush)
        } else if ext.eq_ignore_ascii_case("spr") {
            Some(Self::Sprite)
        } else if ext.eq_ignore_ascii_case("mdl") {
            Some(Self::Studio)
        } else {
            None
        }
    }
}

/// `position_history_t`: one remembered position of an entity.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PositionHistory {
    pub animtime: f32,
    pub origin: Vec3,
    pub angles: Vec3,
}

/// What the frame of an animation is worked out from, and the client's time it was asked at.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AnimState {
    pub sequence: u16,
    pub frame: f32,
    pub animtime: f32,
    pub framerate: f32,
    pub time: f32,
}

/// `cl_entity_t::latched`: the previous values the studio renderer interpolates from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Latched {
    pub prevorigin: Vec3,
    pub prevangles: Vec3,
    /// How often [`ClientEntity::reset_latched_vars`] started the entity anew. The engine then
    /// sets `prevframe`, the frame an old sequence fades out from, to the current one; after that
    /// only the bone set-up of a picture writes it, so whoever draws the entity keeps it.
    pub resets: u32,
    /// The animation at the last of them.
    pub reset_anim: AnimState,
    pub prevanimtime: f32,
    pub prevsequence: u16,
    pub sequencetime: f32,
    pub prevseqblending: [u8; 2],
    pub prevcontroller: [u8; 4],
    pub prevblending: [u8; 2],
    pub gaitsequence: i32,
    pub gaitframe: f32,
    pub gaityaw: f32,
    pub prevgaitorigin: Vec3,
}

/// The way back from the last update of an entity to the one before, and the time between their
/// packets (`msg_time`, not `animtime`).
#[derive(Debug, Clone, Copy)]
pub struct LastMove {
    back: Vec3,
    time: f32,
}

impl LastMove {
    pub fn of(e: &ClientEntity) -> Self {
        Self {
            back: e.prevstate.origin - e.curstate.origin,
            time: e.cur_msg_time - e.prev_msg_time,
        }
    }

    /// The velocity the view through this player's eyes bobs with (client.dll `0x1006bdb0`):
    /// smoothed by a tenth each frame and, like the original, pointing backwards. `None` leaves
    /// the view its own.
    pub fn watched_velocity(self, smoothed: &mut Vec3) -> Option<Vec3> {
        if self.time <= 0.0 {
            return None;
        }
        let v = self.back * (1.0 / self.time);
        if v.is_finite() {
            *smoothed = *smoothed * 0.9 + v * 0.1;
        }
        Some(*smoothed)
    }
}

/// `cl_entity_t`.
#[derive(Debug, Clone)]
pub struct ClientEntity {
    pub index: u16,
    /// `cl_entity_t::player`: the number is a player slot.
    pub player: bool,
    /// The model `curstate.modelindex` names; `None` when the index is unknown.
    pub model: Option<ModelKind>,
    pub baseline: GoldSrcEntityState,
    pub curstate: GoldSrcEntityState,
    pub prevstate: GoldSrcEntityState,
    /// `curstate.msg_time`: the server time of the packet `curstate` came in.
    pub cur_msg_time: f32,
    /// `prevstate.msg_time`.
    pub prev_msg_time: f32,
    /// `curstate.messagenum`: the sequence of the packet `curstate` came in (0: never).
    pub messagenum: u32,
    pub latched: Latched,
    pub ph: [PositionHistory; HISTORY_MAX],
    pub current_position: u32,
    /// `cl_entity_t::lastmove` (`common/cl_entity.h:86`, Xash3D FWGS).
    pub lastmove: f32,
    /// The position the entity is drawn at after interpolation.
    pub origin: Vec3,
    pub angles: Vec3,
    pub attachment: [Vec3; 4],
}

impl ClientEntity {
    pub(crate) fn new(index: u16) -> Self {
        Self {
            index,
            player: false,
            model: None,
            baseline: GoldSrcEntityState::default(),
            curstate: GoldSrcEntityState::default(),
            prevstate: GoldSrcEntityState::default(),
            cur_msg_time: 0.0,
            prev_msg_time: 0.0,
            messagenum: 0,
            latched: Latched::default(),
            ph: [PositionHistory::default(); HISTORY_MAX],
            current_position: 0,
            lastmove: 0.0,
            origin: Vec3::ZERO,
            angles: Vec3::ZERO,
            attachment: [Vec3::ZERO; 4],
        }
    }

    /// `ent->curstate.starttime != 0 && ent->curstate.impacttime != 0`.
    pub fn is_parametric(&self) -> bool {
        self.curstate.starttime != 0.0 && self.curstate.impacttime != 0.0
    }

    /// `CL_UpdatePositions` (hw.dll `0x101a0ce0`): stores the current state in the interpolation
    /// ring.
    pub fn update_positions(&mut self) {
        self.current_position = (self.current_position + 1) & HISTORY_MASK;
        self.ph[self.current_position as usize] = PositionHistory {
            animtime: self.curstate.animtime,
            origin: self.curstate.origin,
            angles: self.curstate.angles,
        };
    }

    /// `CL_ResetPositions`: forgets the history after a teleport and starts it again from the
    /// newest entry.
    pub fn reset_positions(&mut self) {
        let store = self.ph[(self.current_position & HISTORY_MASK) as usize];
        self.current_position = 1;
        self.ph = [PositionHistory::default(); HISTORY_MAX];
        self.ph[1] = store;
        self.ph[0] = store;
    }

    /// `CL_EntityTeleported` (hw.dll `0x1019d840`): the entity moved more than 128 units along
    /// an axis in one update. Quirk kept: only a move in the positive direction counts.
    pub fn teleported(&self) -> bool {
        (self.curstate.origin - self.prevstate.origin).max_element() > 128.0
    }

    /// `CL_ResetLatchedVars` (hw.dll `0x101f6100`; studio models only: the source returns early
    /// for the others).
    pub fn reset_latched_vars(&mut self, full_reset: bool, mtime: f64, time: f64) {
        if self.model != Some(ModelKind::Studio) {
            return;
        }
        if full_reset {
            self.latched.prevblending = self.curstate.blending;
            self.latched.sequencetime = self.curstate.animtime;
            self.latched.prevcontroller = self.curstate.controller;
            self.latched.resets = self.latched.resets.wrapping_add(1);
            self.latched.reset_anim = AnimState {
                sequence: self.curstate.sequence,
                frame: self.curstate.frame,
                animtime: self.curstate.animtime,
                framerate: self.curstate.framerate,
                time: time as f32,
            };
            self.prevstate = self.curstate.clone();
            self.prev_msg_time = self.cur_msg_time;
        }
        self.latched.prevanimtime = mtime as f32;
        self.curstate.animtime = mtime as f32;
        self.latched.prevorigin = self.curstate.origin;
        self.latched.prevangles = self.curstate.angles;
        self.latched.prevsequence = self.curstate.sequence;
    }

    /// `CL_UpdateLatchedVars` (studio models only).
    fn update_latched_vars(&mut self) {
        if self.model != Some(ModelKind::Studio) {
            return;
        }
        self.latched.prevorigin = self.prevstate.origin;
        self.latched.prevangles = self.prevstate.angles;
        self.latched.prevanimtime = self.prevstate.animtime;
        if self.curstate.sequence != self.prevstate.sequence {
            self.latched.prevseqblending = self.prevstate.blending;
            self.latched.prevsequence = self.prevstate.sequence;
            self.latched.sequencetime = self.curstate.animtime;
        }
        self.latched.prevcontroller = self.prevstate.controller;
        self.latched.prevblending = self.prevstate.blending;
    }
}

/// `CL_CompareTimestamps` (in hw.dll `0x1019fd20`): whether two animtimes are the same to within
/// a millisecond.
fn compare_timestamps(t1: f32, t2: f32) -> bool {
    let i1 = (f64::from(t1) * 1000.0) as i32;
    let i2 = (f64::from(t2) * 1000.0) as i32;
    i1.wrapping_sub(i2).wrapping_abs() <= 1
}

/// `CL_EntityIgnoreLerp`: `cl_nointerp`, or an entity that never moves by itself.
fn entity_ignore_lerp(e: &ClientEntity, settings: &InterpSettings) -> bool {
    if settings.nointerp {
        return true;
    }
    e.curstate.movetype == movetype::NONE
}

/// `CL_EntityCustomLerp`: the movetypes whose position the server does not step, so the
/// client interpolates their history.
pub fn entity_custom_lerp(e: &ClientEntity) -> bool {
    !matches!(
        e.curstate.movetype,
        movetype::NONE | movetype::STEP | movetype::WALK | movetype::FLY | movetype::COMPOUND
    )
}

/// What `CL_ProcessPacket` needs of the client's clock and settings.
pub struct ProcessContext<'a> {
    /// `cl.parsecount`: the sequence of the packet being processed.
    pub parsecount: u32,
    /// `cl.mtime[0]`.
    pub mtime: f64,
    /// `cl.time`.
    pub time: f64,
    pub models: &'a PrecacheTables,
    pub settings: &'a InterpSettings,
}

/// The entities the client knows, by number.
#[derive(Debug, Clone)]
pub struct EntityStore {
    pub(crate) ents: BTreeMap<u16, ClientEntity>,
    /// `cl.maxclients`.
    pub max_clients: u8,
    /// `cl.playernum`: the local player's slot, from 0; its entity number is one more.
    pub playernum: u8,
    /// `clgame.movevars.maxvelocity`; the default is the server's `sv_maxvelocity`.
    pub max_velocity: f32,
}

impl Default for EntityStore {
    fn default() -> Self {
        Self {
            ents: BTreeMap::new(),
            max_clients: 32,
            playernum: 0,
            max_velocity: 2000.0,
        }
    }
}

impl EntityStore {
    /// Forgets every entity (a new map).
    pub fn reset(&mut self) {
        self.ents.clear();
    }

    /// `CL_IsPlayerIndex`.
    pub fn is_player_index(&self, number: u16) -> bool {
        number >= 1 && number <= u16::from(self.max_clients)
    }

    /// The entity number of the local player.
    pub fn local_entity_number(&self) -> u16 {
        u16::from(self.playernum) + 1
    }

    pub fn get(&self, number: u16) -> Option<&ClientEntity> {
        self.ents.get(&number)
    }

    pub fn iter(&self) -> impl Iterator<Item = &ClientEntity> {
        self.ents.values()
    }

    pub fn len(&self) -> usize {
        self.ents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ents.is_empty()
    }

    /// `CL_ParseBaseline`: stores a baseline and clears the previous state of its entity.
    pub fn set_baseline(&mut self, state: GoldSrcEntityState) {
        let number = state.number;
        if number >= MAX_ENTITIES {
            return;
        }
        let ent = self
            .ents
            .entry(number)
            .or_insert_with(|| ClientEntity::new(number));
        ent.index = number;
        ent.prevstate = GoldSrcEntityState::default();
        ent.baseline = state;
    }

    /// `CL_ProcessPacket`: applies a frame to the entities it names.
    ///
    /// The local player's new state goes through `pfnTxferLocalOverrides` (`clientdata` origin
    /// and `iuser4`). `CL_CheckPredictionError` lives with the prediction.
    pub fn process_packet(&mut self, frame: &Frame, cx: &ProcessContext<'_>) {
        let local_number = u16::from(self.playernum) + 1;
        for fe in &frame.entities {
            let number = fe.state.number;
            if number >= MAX_ENTITIES {
                continue;
            }
            let mut new_state = fe.state.clone();
            if number == local_number
                && let Some(cd) = frame.clientdata.as_ref()
            {
                txfer_local_overrides(&mut new_state, cd);
            }
            // `CL_ProcessEntityUpdate` reads the origin of the entity this one follows.
            let aiment_origin = (fe.state.movetype == movetype::FOLLOW
                && fe.state.origin == Vec3::ZERO
                && fe.state.aiment != 0)
                .then(|| self.ents.get(&fe.state.aiment).map(|e| e.origin))
                .flatten();
            let player = self.is_player_index(number);
            let ent = self
                .ents
                .entry(number)
                .or_insert_with(|| ClientEntity::new(number));
            ent.player = player;

            // Shuffle the states.
            ent.prevstate = std::mem::replace(&mut ent.curstate, new_state);
            ent.prev_msg_time = ent.cur_msg_time;
            ent.cur_msg_time = cx.mtime as f32;
            ent.messagenum = cx.parsecount;

            process_entity_update(ent, aiment_origin, fe.is_new, cx);
            if fe.is_new {
                reset_latched_state(ent, cx);
            }
        }
    }
}

/// `HUD_TxferLocalOverrides`: the local player's entity state takes what the server sent in
/// `clientdata` (full-precision origin, and the `iuser4` fire-prevention flag).
pub fn txfer_local_overrides(state: &mut GoldSrcEntityState, client: &GoldSrcClientData) {
    state.origin = client.origin;
    state.iuser4 = client.iuser4;
}

/// `CL_ProcessEntityUpdate`: changes since a new frame arrived.
fn process_entity_update(
    ent: &mut ClientEntity,
    aiment_origin: Option<Vec3>,
    is_new: bool,
    cx: &ProcessContext<'_>,
) {
    ent.model = cx
        .models
        .model(ent.curstate.modelindex)
        .and_then(ModelKind::from_name);
    ent.index = ent.curstate.number;

    if ent.curstate.entity_type & ENTITY_NORMAL != 0 {
        ent.curstate.angles = normalize_angles(ent.curstate.angles);
    }

    // The source's own remark: follow entities come with a null origin, and the origin of
    // the entity they follow stands in, "it's probably should be done somewhere else, as
    // goldsrc doesn't do this here".
    if let Some(origin) = aiment_origin {
        ent.curstate.origin = origin;
    }

    let parametric = ent.is_parametric();

    // Allow interpolation on bmodels and custom-lerp entities (`MOVETYPE_TOSS` weaponboxes,
    // `MOVETYPE_BOUNCE` grenades) whose wire `state.animtime` is `0.0`.
    if ent.model == Some(ModelKind::Brush) {
        ent.curstate.animtime = ent.cur_msg_time;
    }
    if entity_custom_lerp(ent) && !parametric {
        ent.curstate.animtime = ent.cur_msg_time;
    }

    if is_new
        || !compare_timestamps(ent.curstate.animtime, ent.prevstate.animtime)
        || ent.curstate.movetype == movetype::NONE
        || entity_ignore_lerp(ent, cx.settings)
    {
        ent.update_latched_vars();
        ent.update_positions();
    }

    // hw.dll `0x1019fd20`: after the history took the pitch as it came. So other players, which
    // are drawn from the history, have the pitch of the server; the own body and one that the
    // server froze have this.
    if ent.player {
        ent.curstate.angles.x /= -3.0;
    }

    ent.origin = ent.curstate.origin;
    ent.angles = ent.curstate.angles;
    ent.attachment = [ent.origin; 4];
}

/// `CL_ResetLatchedState` for an entity that is new in the frame (or `EF_NOINTERP`).
fn reset_latched_state(ent: &mut ClientEntity, cx: &ProcessContext<'_>) {
    ent.latched.prevorigin = ent.curstate.origin;
    ent.latched.prevangles = ent.curstate.angles;
    ent.reset_latched_vars(true, cx.mtime, cx.time);
    ent.reset_positions();
    // Parametric interpolation starts at this point.
    if ent.is_parametric() {
        ent.lastmove = cx.time as f32;
    }
}

/// `VectorNormalizeAngles` (hw.dll `0x101b8cb0`): each angle into -180 to 180.
///
/// Quirk kept: a whole turn is taken off or added even when the remainder is small already, so
/// 370 becomes -350.
pub(crate) fn normalize_angles(angles: Vec3) -> Vec3 {
    let wrap = |a: f32| {
        if a > 180.0 {
            a % 360.0 - 360.0
        } else if a < -180.0 {
            a % 360.0 + 360.0
        } else {
            a
        }
    };
    Vec3::new(wrap(angles.x), wrap(angles.y), wrap(angles.z))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// client.dll `0x1006bdb0`: the times of the packets count, whatever the animation times say.
    #[test]
    fn the_watched_players_speed_is_taken_from_the_packet_times() {
        let mut e = ClientEntity::new(3);
        e.prevstate.origin = Vec3::new(100.0, 0.0, 0.0);
        e.curstate.origin = Vec3::new(110.0, 0.0, 0.0);
        (e.prev_msg_time, e.cur_msg_time) = (1.0, 1.0625);
        (e.latched.prevanimtime, e.curstate.animtime) = (1.0, 1.04);
        let mut smoothed = Vec3::ZERO;
        let v = LastMove::of(&e).watched_velocity(&mut smoothed);
        assert_eq!(v, Some(smoothed));
        assert!((smoothed.x + 16.0).abs() < 1e-4, "{smoothed}");
        let before = smoothed;
        e.prev_msg_time = e.cur_msg_time;
        assert_eq!(LastMove::of(&e).watched_velocity(&mut smoothed), None);
        assert_eq!(smoothed, before);
    }

    #[test]
    fn gap_109_local_player_state_takes_clientdata_origin() {
        let mut store = EntityStore {
            max_clients: 8,
            playernum: 2, // entity number 3
            ..EntityStore::default()
        };
        let local = GoldSrcEntityState {
            number: 3,
            origin: Vec3::new(1.0, 2.0, 3.0),
            ..GoldSrcEntityState::default()
        };
        let other = GoldSrcEntityState {
            number: 4,
            ..local.clone()
        };
        let cd = GoldSrcClientData {
            origin: Vec3::new(10.25, 20.5, 30.75),
            iuser4: 5,
            ..GoldSrcClientData::default()
        };
        let frame = Frame {
            valid: true,
            entities: vec![
                crate::frames::FrameEntity {
                    state: local,
                    is_new: true,
                },
                crate::frames::FrameEntity {
                    state: other,
                    is_new: true,
                },
            ],
            clientdata: Some(cd.clone()),
            ..Frame::default()
        };
        let models = PrecacheTables::default();
        let settings = InterpSettings::default();
        let cx = ProcessContext {
            parsecount: 1,
            mtime: 1.0,
            time: 1.0,
            models: &models,
            settings: &settings,
        };
        store.process_packet(&frame, &cx);
        let me = store.ents.get(&3).expect("local");
        assert_eq!(me.curstate.origin, cd.origin);
        assert_eq!(me.curstate.iuser4, 5);
        // Another player keeps its own wire origin.
        assert_eq!(
            store.ents.get(&4).unwrap().curstate.origin,
            Vec3::new(1.0, 2.0, 3.0)
        );
    }

    #[test]
    fn model_kind_follows_the_name() {
        assert_eq!(
            ModelKind::from_name("maps/de_dust2.bsp"),
            Some(ModelKind::Brush)
        );
        assert_eq!(ModelKind::from_name("*12"), Some(ModelKind::Brush));
        assert_eq!(
            ModelKind::from_name("models/w_ak47.MDL"),
            Some(ModelKind::Studio)
        );
        assert_eq!(
            ModelKind::from_name("sprites/muzzleflash1.spr"),
            Some(ModelKind::Sprite)
        );
        assert_eq!(ModelKind::from_name("sprites/hud.txt"), None);
        assert_eq!(ModelKind::from_name(""), None);
    }

    #[test]
    fn timestamps_within_a_millisecond_are_equal() {
        assert!(compare_timestamps(1.0, 1.0));
        assert!(compare_timestamps(1.001, 1.0));
        assert!(!compare_timestamps(1.05, 1.0));
        // Also when the time goes back: hw.dll takes the absolute difference.
        assert!(!compare_timestamps(0.5, 1.0));
        assert!(compare_timestamps(1.0, 1.001));
    }

    #[test]
    fn positions_ring_wraps_and_reset_keeps_the_newest() {
        let mut e = ClientEntity::new(7);
        for i in 0..70u32 {
            e.curstate.origin = Vec3::new(i as f32, 0.0, 0.0);
            e.curstate.animtime = 1.0 + i as f32 * 0.1;
            e.cur_msg_time = e.curstate.animtime;
            e.update_positions();
        }
        let newest = e.ph[(e.current_position & HISTORY_MASK) as usize];
        assert_eq!(newest.origin.x, 69.0);
        e.reset_positions();
        assert_eq!(e.current_position, 1);
        assert_eq!(e.ph[0], newest);
        assert_eq!(e.ph[1], newest);
        assert_eq!(e.ph[2], PositionHistory::default());
    }

    #[test]
    fn angles_come_into_half_a_turn() {
        let a = normalize_angles(Vec3::new(190.0, -270.0, 180.0));
        assert_eq!(a, Vec3::new(-170.0, 90.0, 180.0));
        assert_eq!(normalize_angles(Vec3::new(370.0, 0.0, 0.0)).x, -350.0);
    }
}
