//! Movement prediction: the commands the server has not answered yet are run again, on top of
//! the newest server frame, through the same `pm_shared` code the server runs ([`cs_pm::pm`]).
//!
//! Ported from Xash3D FWGS (GPL-3.0-or-later; read 2026-11-23) `engine/client/dll_int/cl_pmove.c`:
//! `CL_PredictMovement` (the replay loop and the final blend), `CL_RunUsercmd` (a command longer
//! than 50 ms is run as two halves), `CL_SetupPMove` and `CL_FinishPMove` (the mapping between the
//! frame's player state and `playermove_t`), `CL_CheckPredictionError`, `CL_PlayerTeleported`,
//! `CL_SetUpPlayerPrediction`, `CL_SetSolidPlayers`, `CL_AddLinksToPmove`,
//! `CL_CopyEntityToPhysEnt` (the physents of the frame) and `CL_SetSolidEntities`. The movement is
//! `cs-pm`; the world it walks in is the BSP ([`cs_pm::collision::WorldCollision`], given by the
//! shell) plus the entities of the newest frame, so doors, platforms and other players are
//! solid for the prediction as they are for the server.
//!
//! What differs from Xash3D, on purpose (each is also named where it happens):
//! - Commands are numbered by the netchan packet they travel in (the server acknowledges a
//!   packet, and a packet carries up to 16 commands; Xash3D sends one command per packet). A
//!   command not sent yet belongs to the next packet. The error check compares the server's
//!   origin with the predicted origin after the last command of the acknowledged packet.
//! - Loss: the predictor assumes every command of an acknowledged packet ran. When a client
//!   packet is lost the server replays only `min(dropped, 2)` backups (and repeats its last
//!   command beyond that), and the client cannot tell a lost packet from a lost server frame
//!   (both show as an acknowledgement that skips). The original client has the same blind
//!   spot: the error check flags it once (bounded by the commands of the lost packet) and the
//!   next frame, which the prediction restarts from, is exact again. Accepted transient,
//!   tested by `prediction_recovers_from_loss`.
//! - `TxferPredictionData`: `oldbuttons`, `flFallVelocity` and `iStepLeft`, see [`Carried`].
//!   Everything else follows the server's `clientdata`.
//! - Weapon prediction is bookkeeping (plan, Global Constraints): the clip, animation and
//!   timers come from `weapon_data`/`clientdata`, time passes through the timers by each
//!   command's `msec` ([`WeaponState::post_run_cmd`]); no `ItemPostFrame` runs on the client.
//! - A correction is smoothed unless `cl.maxclients` is 1, with a local server too (hw.dll
//!   `0x101ac270`).
//! - `cl.intermission`, `cls.spectator` and the demo paths are not modelled: no intermission is
//!   tracked ([`PredictInputs::intermission`] is the caller's), and a spectator is not predicted.
//!
//! The behaviour of the weapon post-run bookkeeping comes from the survey of the client DLL's
//! data flow (read-only; the Valve-headed `cs_weapons.cpp` is not copied).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use cs_pm::collision::{NO_COLLISION, WorldCollision, in_world};
use cs_pm::physent::{
    self, CONTENTS_LADDER, MAX_MOVEENTS, MAX_PHYSENTS, PM_PLAYER_MAXS, PM_PLAYER_MINS,
    PM_STUDIO_BOX, PhysEnt, PhysEntView, PhysModel, PmPhysEnts, PmTraceResult, world_physent,
};
use cs_pm::pm::consts::{CONTENTS_EMPTY, FL_DUCKING, FL_ONGROUND, MOVETYPE_WALK};
use cs_pm::pm::{MoveVars, PlayerMove, PmCmd, PmShared, PmTrace, PmWorld, pm_init, pm_move};
use cs_pm::studio::{Shown, hitboxes_for_moves};
use cs_proto48::delta::{GoldSrcEntityState, GoldSrcUserCmd, GoldSrcWeaponData};
use cs_proto48::messages::MoveVarsMsg;
use glam::Vec3;

use crate::cvars::ClientCvars;
use crate::entities::{EntityStore, ModelKind};
use crate::events::angle_vectors;
use crate::frames::{ClientFrames, Frame, UPDATE_BACKUP, UPDATE_MASK};
use crate::interp::compute_player_origin;
use crate::precache::{PrecacheEntry, PrecacheTables};
use crate::weapons_predict::{
    PLAYER_HOLDING_SHIELD, PredictWeaponExtras, PredictedViewAnim, PredictedWeaponEvent,
    apply_weapon_deploy_ex, can_deploy, has_weapon_step, holster, run_weapon_step,
    view_model_for_weapon, weapon_id, weapon_step_punch,
};

/// `MAX_PREDICTION_ERROR`: a larger error is a teleport (or a pause): nothing is smoothed.
pub const MAX_PREDICTION_ERROR: f32 = 64.0;
/// Units along one axis that make a command's movement a teleport.
const TELEPORT_DISTANCE: f32 = 128.0;
/// `cl_smoothtime` when it is below 0.
const DEFAULT_SMOOTHTIME: f32 = 0.1;
/// `MIN_CORRECTION_DISTANCE`: a smaller error is not worth a correction.
pub const MIN_CORRECTION_DISTANCE: f32 = 0.25;
/// A command longer than this is run as two halves (`CL_RunUsercmd`).
pub const MAX_USERCMD_MSEC: u8 = 50;
/// Commands the predictor keeps while the server does not answer; the oldest go first.
pub const MAX_PENDING_CMDS: usize = 512;
/// Sounds waiting for the shell; the oldest go first.
pub const MAX_PENDING_SOUNDS: usize = 256;
/// Prediction errors [`Predictor::checks`] keeps.
pub const CHECK_LOG_CAPACITY: usize = 512;

const SOLID_NOT: u8 = 0;
const SOLID_TRIGGER: u8 = 1;
pub(crate) const SOLID_BBOX: u8 = 2;

/// `CL_RunUsercmd`'s split: a command over [`MAX_USERCMD_MSEC`] becomes two of half the `msec`
/// (integer division), the second without `impulse` and `weaponselect`; each half is split the
/// same way. The server's `SV_RunCmd` splits alike (`cs_engine::usercmd::split_usercmd`), so the
/// two simulate the same time.
pub fn split_usercmd(cmd: &GoldSrcUserCmd) -> Vec<GoldSrcUserCmd> {
    fn push(cmd: GoldSrcUserCmd, out: &mut Vec<GoldSrcUserCmd>) {
        if cmd.msec <= MAX_USERCMD_MSEC {
            out.push(cmd);
            return;
        }
        let mut half = cmd;
        half.msec /= 2;
        push(half.clone(), out);
        half.impulse = 0;
        half.weaponselect = 0;
        push(half, out);
    }
    let mut out = Vec::new();
    push(cmd.clone(), &mut out);
    out
}

/// The movevars the movement reads, field by field (the sky is not the movement's).
pub fn movevars_from_msg(m: &MoveVarsMsg) -> MoveVars {
    MoveVars {
        gravity: m.gravity,
        stopspeed: m.stopspeed,
        maxspeed: m.maxspeed,
        spectatormaxspeed: m.spectatormaxspeed,
        accelerate: m.accelerate,
        airaccelerate: m.airaccelerate,
        wateraccelerate: m.wateraccelerate,
        friction: m.friction,
        edgefriction: m.edgefriction,
        waterfriction: m.waterfriction,
        entgravity: m.entgravity,
        bounce: m.bounce,
        stepsize: m.stepsize,
        maxvelocity: m.maxvelocity,
        zmax: m.zmax,
        wave_height: m.wave_height,
        footsteps: m.footsteps,
        rollangle: m.rollangle,
        rollspeed: m.rollspeed,
    }
}

/// `cl_nopred`, `cl_nosmooth`, `cl_smoothtime`, `cl_solid_players` and `cl_idealpitchscale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PredictSettings {
    pub nopred: bool,
    pub nosmooth: bool,
    pub smoothtime: f32,
    /// `cl_solid_players`: the other players are solid for the prediction.
    pub solid_players: bool,
    pub idealpitchscale: f32,
}

impl Default for PredictSettings {
    fn default() -> Self {
        Self {
            nopred: false,
            nosmooth: false,
            smoothtime: 0.1,
            solid_players: true,
            idealpitchscale: 0.8,
        }
    }
}

impl PredictSettings {
    pub fn from_cvars(cvars: &ClientCvars) -> Self {
        Self {
            nopred: cvars.float("cl_nopred") != 0.0,
            nosmooth: cvars.float("cl_nosmooth") != 0.0,
            smoothtime: cvars.float("cl_smoothtime"),
            solid_players: cvars.float("cl_solid_players") != 0.0,
            idealpitchscale: cvars.float("cl_idealpitchscale"),
        }
    }
}

/// Where another player is drawn this frame (`CL_SetUpPlayerPrediction`): the prediction
/// collides with it there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerPose {
    pub number: u16,
    pub origin: Vec3,
    pub angles: Vec3,
}

/// `CL_SetUpPlayerPrediction` for every player of `frames` but the local one: the interpolated
/// origin and angles (`CL_ComputePlayerOrigin`), taken from the entity's current state.
pub fn player_poses(frames: &mut ClientFrames) -> Vec<PlayerPose> {
    let ClientFrames {
        ring,
        clock,
        entities,
        settings,
        parsecount,
        ..
    } = frames;
    let Some(frame) = ring.get(*parsecount).filter(|f| f.valid) else {
        return Vec::new();
    };
    let local = entities.local_entity_number();
    let max_clients = entities.max_clients;
    let mut poses = Vec::new();
    for fe in &frame.entities {
        let number = fe.state.number;
        if number == local || number == 0 || number > u16::from(max_clients) {
            continue;
        }
        if fe.state.modelindex == 0 {
            continue;
        }
        let Some(ent) = entities.ents.get_mut(&number) else {
            continue;
        };
        ent.origin = ent.curstate.origin;
        ent.angles = ent.curstate.angles;
        compute_player_origin(ent, clock.time, settings);
        poses.push(PlayerPose {
            number,
            origin: ent.origin,
            angles: ent.angles,
        });
    }
    poses
}

/// The weapon bookkeeping of the prediction: what the server's `clientdata` and `weapon_data`
/// say, with time passing through the timers. See the module doc: no client-side
/// `ItemPostFrame`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeaponState {
    /// `clientdata.m_flNextAttack`: the player cannot attack until it is 0.
    pub next_attack: f32,
    /// `clientdata.m_iId`: the weapon in hand.
    pub weapon_id: i32,
    pub viewmodel: i32,
    /// `clientdata.weaponanim`.
    pub weaponanim: i32,
    pub fov: f32,
    /// `weapon_data_t` by weapon index.
    pub weapons: BTreeMap<u8, GoldSrcWeaponData>,
}

/// `m_flPumpTime` when no pump is pending (`-9999.0`).
pub const PUMP_TIME_IDLE: f32 = -9999.0;

impl WeaponState {
    /// The timers one command lets run out, exactly as `HUD_PostRunCmd`'s weapon think
    /// (client.dll `0x10013d10`, the loop over the weapon slots near its end) does: every timer
    /// is lowered by `msec / 1000` and then raised to its floor when it fell below it (a timer
    /// already under the floor therefore jumps up to it): `m_flNextPrimaryAttack` -1.0,
    /// `m_flNextSecondaryAttack`, `m_flTimeWeaponIdle`, `m_flNextReload`, `m_flPumpTime` and the
    /// player's `m_flNextAttack` -0.001, `m_fNextAimBonus` -1.0. `m_flPumpTime` keeps the
    /// sentinel `-9999.0` (no pump pending) untouched.
    pub fn post_run_cmd(&mut self, msec: u8) {
        let dt = f64::from(msec) / 1000.0;
        let lower = |v: &mut f32, floor: f32| {
            *v = ((f64::from(*v) - dt) as f32).max(floor);
        };
        lower(&mut self.next_attack, -0.001);
        for w in self.weapons.values_mut() {
            lower(&mut w.m_fl_next_primary_attack, -1.0);
            lower(&mut w.m_fl_next_secondary_attack, -0.001);
            lower(&mut w.m_fl_time_weapon_idle, -0.001);
            lower(&mut w.m_fl_next_reload, -0.001);
            if w.m_fl_pump_time != PUMP_TIME_IDLE {
                lower(&mut w.m_fl_pump_time, -0.001);
            }
            lower(&mut w.m_f_next_aim_bonus, -1.0);
        }
    }

    /// Whether the weapon in hand may attack now: the player's timer and the weapon's primary
    /// timer have run out.
    pub fn can_attack(&self) -> bool {
        self.next_attack <= 0.0
            && u8::try_from(self.weapon_id)
                .ok()
                .and_then(|id| self.weapons.get(&id))
                .is_none_or(|w| w.m_fl_next_primary_attack <= 0.0)
    }
}

/// `local_state_t`: the part of the player the movement reads and writes between commands
/// (`entity_state_t` of the player plus `clientdata_t`) and the weapon bookkeeping.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalState {
    pub origin: Vec3,
    pub velocity: Vec3,
    /// `playerstate.angles`: those of the player's entity in the server's frame. The movement
    /// starts from them (a dead player keeps them), and `CL_RunUsercmd` (hw.dll `0x101ac460`)
    /// does not take its own back.
    pub angles: Vec3,
    pub basevelocity: Vec3,
    pub view_ofs: Vec3,
    pub punchangle: Vec3,
    pub flags: i32,
    pub movetype: i32,
    pub onground: i32,
    pub usehull: i32,
    pub waterlevel: i32,
    pub watertype: i32,
    pub effects: i32,
    pub friction: f32,
    pub gravity: f32,
    /// Not sent by the server; kept from the prediction (`TxferPredictionData`).
    pub oldbuttons: i32,
    pub fl_fall_velocity: f32,
    pub i_step_left: i32,
    /// `clientdata`'s `flDuckTime`, `flSwimTime` and `waterjumptime` are `int`: the movement's
    /// float is truncated each time it is stored (`CL_FinishPMove`).
    pub fl_duck_time: i32,
    pub fl_swim_time: i32,
    pub waterjumptime: i32,
    pub b_in_duck: bool,
    pub fl_time_step_sound: i32,
    pub maxspeed: f32,
    pub deadflag: i32,
    pub health: f32,
    pub iuser: [i32; 4],
    pub fuser: [f32; 4],
    pub vuser: [Vec3; 4],
    pub weapon: WeaponState,
}

impl Default for LocalState {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            velocity: Vec3::ZERO,
            angles: Vec3::ZERO,
            basevelocity: Vec3::ZERO,
            view_ofs: Vec3::new(0.0, 0.0, 17.0),
            punchangle: Vec3::ZERO,
            flags: 0,
            movetype: MOVETYPE_WALK,
            onground: -1,
            usehull: 0,
            waterlevel: 0,
            watertype: CONTENTS_EMPTY,
            effects: 0,
            friction: 1.0,
            gravity: 1.0,
            oldbuttons: 0,
            fl_fall_velocity: 0.0,
            i_step_left: 0,
            fl_duck_time: 0,
            fl_swim_time: 0,
            waterjumptime: 0,
            b_in_duck: false,
            fl_time_step_sound: 0,
            maxspeed: 0.0,
            deadflag: 0,
            health: 100.0,
            iuser: [0; 4],
            fuser: [0.0; 4],
            vuser: [Vec3::ZERO; 4],
            weapon: WeaponState::default(),
        }
    }
}

/// What the prediction keeps of its own result across a server frame (`HUD_TxferPredictionData`,
/// client.dll `0x100498a0`). The original copies the predicted state into the new frame before
/// the delta is decoded, so only what no delta describes stays: `delta.lst` has the stamina, the
/// duck timer and the step timer, and those are the server's, rounded as they were sent.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Carried {
    pub oldbuttons: i32,
    pub fl_fall_velocity: f32,
    pub i_step_left: i32,
}

impl LocalState {
    /// The player as the server's frame says: `clientdata` (origin, velocity, timers, ...) and
    /// the local player's entity state (`usehull`, `friction`, `gravity`, `movetype`, ...),
    /// with what the prediction carries (`TxferPredictionData`). `None` without `clientdata`.
    /// A frame that does not hold the local player's entity state gets sensible defaults, as
    /// Xash3D's workaround for a server that "refuses to send our local player in delta".
    pub fn from_frame(frame: &Frame, local: u16, carried: Option<&Carried>) -> Option<Self> {
        let cd = frame.clientdata.as_ref()?;
        let ps: Option<&GoldSrcEntityState> = frame.entity(local).map(|e| &e.state);
        let flags = cd.flags as i32;
        let carried = carried.copied().unwrap_or_default();
        Some(Self {
            origin: cd.origin,
            velocity: cd.velocity,
            angles: ps.map_or(Vec3::ZERO, |p| p.angles),
            basevelocity: ps.map_or(Vec3::ZERO, |p| p.basevelocity),
            view_ofs: cd.view_ofs,
            punchangle: cd.punchangle,
            flags,
            movetype: ps.map_or(MOVETYPE_WALK, |p| i32::from(p.movetype)),
            // The server does not send it; the movement finds the ground again before it
            // reads it (`PM_CategorizePosition`). The world is the likeliest ground.
            onground: if flags & FL_ONGROUND != 0 { 0 } else { -1 },
            usehull: ps.map_or(i32::from(flags & FL_DUCKING != 0), |p| i32::from(p.usehull)),
            waterlevel: cd.waterlevel,
            watertype: CONTENTS_EMPTY,
            effects: ps.map_or(0, |p| p.effects as i32),
            friction: ps.map_or(1.0, |p| p.friction),
            gravity: ps.map_or(1.0, |p| p.gravity),
            oldbuttons: carried.oldbuttons,
            fl_fall_velocity: carried.fl_fall_velocity,
            i_step_left: carried.i_step_left,
            fl_duck_time: cd.fl_duck_time,
            fl_swim_time: cd.fl_swim_time,
            waterjumptime: cd.waterjumptime,
            b_in_duck: cd.b_in_duck != 0,
            fl_time_step_sound: cd.fl_time_step_sound,
            maxspeed: cd.maxspeed,
            deadflag: cd.deadflag,
            health: cd.health,
            iuser: [cd.iuser1, cd.iuser2, cd.iuser3, cd.iuser4],
            fuser: [cd.fuser1, cd.fuser2, cd.fuser3, 0.0],
            vuser: [Vec3::ZERO, cd.vuser2, cd.vuser3, cd.vuser4],
            weapon: WeaponState {
                next_attack: cd.m_fl_next_attack,
                weapon_id: cd.m_i_id,
                viewmodel: cd.viewmodel,
                weaponanim: cd.weaponanim,
                fov: cd.fov,
                weapons: frame.weapon_data.clone(),
            },
        })
    }

    fn carried(&self) -> Carried {
        Carried {
            oldbuttons: self.oldbuttons,
            fl_fall_velocity: self.fl_fall_velocity,
            i_step_left: self.i_step_left,
        }
    }
}

/// A sound the movement asked for (`PM_PlaySound`): footsteps, water, jumps. Played by the
/// shell, only for a command the prediction runs for the first time.
#[derive(Debug, Clone, PartialEq)]
pub struct PredictedSound {
    pub channel: i32,
    pub sample: String,
    pub volume: f32,
    pub attenuation: f32,
    pub flags: i32,
    pub pitch: i32,
}

/// What a command that runs for the first time asks of the engine and a demo keeps, in the order
/// of the calls: `PM_PlaySound`, `pfnPlaybackEvent`, `pfnWeaponAnim`.
#[derive(Debug, Clone, PartialEq)]
pub enum PredictedCall {
    Sound(PredictedSound),
    /// With `cl.simvel` and `cl.usehull == 1`, which `pfnPlaybackEvent` (hw.dll `0x10196260`) adds
    /// itself: both are still those of the prediction before this one.
    Event {
        event: PredictedWeaponEvent,
        velocity: Vec3,
        ducking: bool,
    },
    Anim(PredictedViewAnim),
}

/// One check of the prediction against the server (`CL_CheckPredictionError`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PredictionCheck {
    /// The packet the server acknowledged.
    pub ack: u32,
    /// The distance between the server's origin and the one predicted for that packet.
    pub error: f32,
    /// The Euclidean distance between server velocity and predicted velocity at `ack`.
    pub velocity_error: f32,
    /// The error was larger than [`MAX_PREDICTION_ERROR`]: a teleport, nothing is smoothed.
    pub teleport: bool,
}

/// What the prediction left for the view and the renderer (`cl.simorg` and friends).
#[derive(Debug, Clone, PartialEq)]
pub struct Prediction {
    /// The values come from the prediction; otherwise they are the server's.
    pub predicted: bool,
    /// `cl.simorg`: where the local player is.
    pub simorg: Vec3,
    pub simvel: Vec3,
    pub punchangle: Vec3,
    /// `cl.viewheight`: `view_ofs`.
    pub viewheight: Vec3,
    pub onground: i32,
    /// The entity number of the ground (`cl.local.lastground`); -1 in the air.
    pub lastground: i32,
    /// The ground moves in the plane (`cl.local.moving`): the player rides it.
    pub moving: bool,
    pub usehull: i32,
    pub waterlevel: i32,
    pub watertype: i32,
    pub flags: i32,
    pub effects: i32,
    pub angles: Vec3,
    pub viewmodel: i32,
    /// `cl.local.prediction_error`: the server's origin minus the predicted one at the last
    /// check (0 after a teleport).
    pub prediction_error: Vec3,
    /// The player moved further in one command than `maxvelocity` allows in a frame
    /// (`CL_PlayerTeleported`): the view takes the new place at once.
    pub teleported: bool,
    /// The weapon bookkeeping after the last predicted command.
    pub weapon: WeaponState,
    /// Whether the local player holds a tactical shield (`PLAYER_HOLDING_SHIELD` in `iuser3`).
    pub holding_shield: bool,
    /// `cl.idealpitch`: the pitch that looks along the slope or the stairs ahead. It stays what
    /// it was where the ground has no answer.
    pub idealpitch: f32,
}

impl Default for Prediction {
    fn default() -> Self {
        Self {
            predicted: false,
            simorg: Vec3::ZERO,
            simvel: Vec3::ZERO,
            punchangle: Vec3::ZERO,
            viewheight: Vec3::ZERO,
            onground: -1,
            lastground: -1,
            moving: false,
            usehull: 0,
            waterlevel: 0,
            watertype: -1,
            flags: 0,
            effects: 0,
            angles: Vec3::ZERO,
            viewmodel: 0,
            prediction_error: Vec3::ZERO,
            teleported: false,
            weapon: WeaponState::default(),
            holding_shield: false,
            idealpitch: 0.0,
        }
    }
}

impl Prediction {
    /// The entity the local player rides, for `EmitInputs::standing_on`
    /// (`cl.local.moving && cl.local.onground`).
    pub fn standing_on(&self) -> Option<u16> {
        if self.moving && self.onground > 0 {
            u16::try_from(self.lastground).ok()
        } else {
            None
        }
    }
}

/// Whether the entity a player stands on went sideways with the last update of the server.
fn ground_moves(inp: &PredictInputs<'_>, ground: i32) -> bool {
    let number = u16::try_from(ground).ok();
    let ent = number.and_then(|n| inp.entities.and_then(|e| e.get(n)));
    ent.is_some_and(|e| (e.curstate.origin - e.prevstate.origin).truncate().length() > 0.0)
}

/// Where a picture between two commands shows the player ([`Predictor::look_ahead`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawn {
    pub simorg: Vec3,
    pub simvel: Vec3,
    pub punchangle: Vec3,
    pub viewheight: Vec3,
    /// How far the train or lift he rides is on its way since the last command. It carries him.
    pub carried: Vec3,
}

impl Drawn {
    fn of(p: &Prediction) -> Self {
        Self {
            simorg: p.simorg,
            simvel: p.simvel,
            punchangle: p.punchangle,
            viewheight: p.viewheight,
            carried: Vec3::ZERO,
        }
    }
}

/// The player after the last command, where the next one goes on.
#[derive(Clone)]
struct Tip {
    state: LocalState,
    /// The time of the next command, in the server's clock.
    time: f64,
}

/// A command the prediction knows: from [`Predictor::push_cmd`] until the server acknowledged
/// the packet it went out in.
#[derive(Debug, Clone)]
struct PendingCmd {
    cmd: GoldSrcUserCmd,
    /// Strictly monotonic local command ID (`1, 2, 3, ...`) guarding one-shot sound emission.
    cmd_seq: u64,
    /// When the command was made (`senttime`).
    created_at: f64,
    /// The netchan sequence of the packet it went out in; `None` until it is sent.
    sequence: Option<u32>,
    /// Shared RNG seed (`select_cmds_with_seeds`), initialized on send.
    random_seed: u32,
    /// `processedfuncs`: the command has run once, so its sounds and weapon events were played.
    processed: bool,
}

/// What the caller hands the predictor each frame.
pub struct PredictInputs<'a> {
    pub now: f64,
    /// `cls.netchan.incoming_acknowledged`.
    pub incoming_acknowledged: u32,
    /// `cls.netchan.outgoing_sequence`.
    pub outgoing_sequence: u32,
    /// The newest frame, when it is usable (`cl.validsequence`, `frame->valid`).
    pub frame: Option<&'a Frame>,
    /// The local player's slot (`cl.playernum`).
    pub playernum: u8,
    pub max_clients: u8,
    pub precache: &'a PrecacheTables,
    pub movevars: MoveVars,
    /// `clgame.movevars.maxvelocity`.
    pub max_velocity: f32,
    pub poses: &'a [PlayerPose],
    /// The entity store, to see whether the ground the player stands on moves.
    pub entities: Option<&'a EntityStore>,
    /// The server runs in this process (`SV_Active()`): a wrong prediction is not smoothed.
    pub remote_is_local: bool,
    /// `cl.intermission`.
    pub intermission: bool,
}

/// The movement prediction of the local player.
#[derive(Clone)]
pub struct Predictor {
    settings: PredictSettings,
    world: Option<Arc<WorldCollision>>,
    pm_shared: PmShared,
    now: f64,
    last_update: f64,
    cmds: VecDeque<PendingCmd>,
    /// The local state after the last command of packet `s`, by `s & UPDATE_MASK` (the sequence is
    /// kept to tell a stale slot).
    predicted: Vec<Option<(u32, LocalState)>>,
    /// `cl.predicted_origins`, by `sequence & UPDATE_MASK`. As in the original nothing tells a
    /// stale slot, and an accepted check writes the slot of the server's frame.
    predicted_origins: Vec<Option<Vec3>>,
    /// `cl.predicted_frames`: slot `frame + n` is the state `n` commands after the server's frame.
    predicted_frames: Vec<Option<Carried>>,
    carried: Option<Carried>,
    /// The server's frame of the last [`packet`](Self::packet) and what it acknowledged.
    last_frame: u32,
    last_ack: u32,
    /// `pmove->movedir`: the client has one `playermove_t`, and nothing else writes the direction
    /// of a water jump, so it lives on from one command to the next.
    movedir: Vec3,
    /// When the last command the server acknowledged was made.
    last_acked_time: f64,
    out: Prediction,
    /// `None` while the last prediction stands or is the server's word.
    tip: Option<Tip>,
    /// The last picture, when it was one between two commands.
    drawn: Option<Drawn>,
    /// When `out.punchangle` changed last.
    punched_at: f64,
    /// `cl.correction_time`: what is left of the smoothing of a correction.
    correction_time: f64,
    /// `cl.local.lastorigin`: the view origin the last call left.
    last_origin: Vec3,
    smoothtime_reset: bool,
    rng: u32,
    sounds: Vec<PredictedSound>,
    weapon_events: Vec<PredictedWeaponEvent>,
    /// While a demo is recorded: what goes into it.
    calls: Option<Vec<PredictedCall>>,
    /// The client's weapon objects, by weapon id: like the original's they belong to no state,
    /// so what the server does not send carries over from one replayed command to the next.
    weapon_objects: BTreeMap<i32, PredictWeaponExtras>,
    /// The angles of the last view that was drawn.
    view_angles: Option<Vec3>,
    /// The yaw of `cl.viewangles`.
    look_yaw: f32,
    /// The zoom the server sent last (`g_lastFOV`).
    zoom: f32,
    view_anims: Vec<PredictedViewAnim>,
    /// The animation the weapon code sent last and the weapon it was for (`client.dll`
    /// `0x10047c00`).
    sent_anim: (i32, i32),
    /// The health after the last new command, to see the player come back to life.
    last_health: f32,
    /// `iJumpSpectator`.
    observer_jump: bool,
    crosshair_body: Option<CrosshairBody>,
    /// Next monotonic local command sequence number assigned in [`push_cmd`](Self::push_cmd).
    next_cmd_seq: u64,
    /// Highest `cmd_seq` already simulated once (`runfuncs = true`); replays never re-emit.
    last_processed_cmd_seq: u64,
    /// Highest `cmd_seq` that emitted a predicted footstep sound (`cmd_seq > last_step_emitted_seq`).
    last_step_emitted_seq: u64,
    /// Mirrors `cl_lw` (`1` by default): when true, weapon prediction emits local events/sounds.
    pub cl_lw: bool,
    checks: VecDeque<PredictionCheck>,
    /// Test hook: every command the movement ran, in order (split halves apart), as `(msec,
    /// impulse)`; empty unless [`record_steps`](Self::record_steps) is on.
    steps: Vec<(u8, u8)>,
    record_steps: bool,
    /// `cl.paused`: the server told the client it is paused (`svc_setpause`); the prediction
    /// stands still (see [`set_paused`](Self::set_paused)).
    paused: bool,
}

/// What the crosshair knows of the player: the state **before** the last command that was
/// predicted, while a weapon is in hand (`client.dll` `0x10013d10`). Without prediction it
/// stays what it was.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CrosshairBody {
    /// `clientdata.flags`: `FL_ONGROUND` and `FL_DUCKING` matter.
    pub flags: i32,
    /// `m_iWeaponState` of the weapon in hand.
    pub weapon_state: i32,
    /// The length of the velocity, up and down included.
    pub speed: f32,
}

impl CrosshairBody {
    pub fn on_ground(self) -> bool {
        self.flags & FL_ONGROUND != 0
    }

    pub fn ducking(self) -> bool {
        self.flags & FL_DUCKING != 0
    }

    fn of(from: &LocalState) -> Option<Self> {
        let weapon = u8::try_from(from.weapon.weapon_id).ok()?;
        matches!(weapon, 1 | 3..=30).then(|| Self {
            flags: from.flags,
            weapon_state: from
                .weapon
                .weapons
                .get(&weapon)
                .map_or(0, |w| w.m_i_weapon_state),
            speed: from.velocity.length(),
        })
    }
}

impl Default for Predictor {
    fn default() -> Self {
        Self::new()
    }
}

impl Predictor {
    pub fn new() -> Self {
        Self {
            settings: PredictSettings::default(),
            world: None,
            pm_shared: pm_init(None),
            now: 0.0,
            last_update: 0.0,
            cmds: VecDeque::new(),
            predicted: vec![None; UPDATE_BACKUP],
            predicted_origins: vec![None; UPDATE_BACKUP],
            predicted_frames: vec![None; UPDATE_BACKUP],
            carried: None,
            last_frame: 0,
            last_ack: 0,
            movedir: Vec3::ZERO,
            last_acked_time: 0.0,
            out: Prediction::default(),
            tip: None,
            drawn: None,
            punched_at: 0.0,
            correction_time: 0.0,
            last_origin: Vec3::ZERO,
            smoothtime_reset: false,
            rng: 0x2545_f491,
            sounds: Vec::new(),
            weapon_events: Vec::new(),
            calls: None,
            crosshair_body: None,
            weapon_objects: BTreeMap::new(),
            view_angles: None,
            look_yaw: 0.0,
            zoom: 0.0,
            view_anims: Vec::new(),
            sent_anim: (0, 0),
            last_health: 0.0,
            observer_jump: false,
            next_cmd_seq: 1,
            last_processed_cmd_seq: 0,
            last_step_emitted_seq: 0,
            cl_lw: true,
            checks: VecDeque::new(),
            steps: Vec::new(),
            record_steps: false,
            paused: false,
        }
    }

    /// Forgets everything that belongs to the map, the world's collision included: the shell
    /// gives the new map's with [`set_world`](Self::set_world), and until it does the player is
    /// not predicted (a prediction in empty space would be wrong). The settings and the
    /// materials stay.
    pub fn reset(&mut self) {
        let settings = self.settings;
        let cl_lw = self.cl_lw;
        let pm_shared = std::mem::replace(&mut self.pm_shared, pm_init(None));
        let record = self.record_steps;
        *self = Self::new();
        self.settings = settings;
        self.cl_lw = cl_lw;
        self.pm_shared = pm_shared;
        self.record_steps = record;
    }

    /// The map's collision (the BSP's hulls): the world the prediction walks in. Without it the
    /// player is not predicted (the server's state is shown).
    pub fn set_world(&mut self, world: Option<Arc<WorldCollision>>) {
        self.world = world;
        self.reset_observer();
    }

    /// `CHudSpectator::Reset` (client.dll `0x10057ca0`), at the start of a map and of every life:
    /// the first command as a free observer begins at the map's observer spot.
    pub(crate) fn reset_observer(&mut self) {
        self.observer_jump = true;
    }

    /// Whether the map's collision is known, so the player is predicted.
    pub fn has_world(&self) -> bool {
        self.world.is_some()
    }

    /// `sound/materials.txt`: the texture table the footsteps read (`PM_Init`).
    pub fn set_materials(&mut self, materials_txt: &[u8]) {
        self.pm_shared = pm_init(Some(materials_txt));
    }

    pub fn apply_cvars(&mut self, cvars: &ClientCvars) {
        self.settings = PredictSettings::from_cvars(cvars);
        self.cl_lw = cvars.float("cl_lw") != 0.0;
    }

    pub fn settings(&self) -> PredictSettings {
        self.settings
    }

    pub fn set_settings(&mut self, settings: PredictSettings) {
        self.settings = settings;
    }

    /// The client's clock of the frame (`host.realtime`), the time a command made now gets.
    pub fn set_now(&mut self, now: f64) {
        self.now = now;
    }

    /// A command the input layer made; the prediction runs it at once, before it is sent.
    pub fn push_cmd(&mut self, cmd: GoldSrcUserCmd) {
        self.look_yaw = cmd.viewangles.y;
        if self.cmds.len() >= MAX_PENDING_CMDS {
            self.cmds.pop_front();
        }
        let cmd_seq = self.next_cmd_seq;
        self.next_cmd_seq = self.next_cmd_seq.saturating_add(1);
        self.cmds.push_back(PendingCmd {
            cmd,
            cmd_seq,
            created_at: self.now,
            sequence: None,
            random_seed: 0,
            processed: false,
        });
    }

    /// `take` queued commands went out in the packet `sequence`; when the packet carried none
    /// the connection sent `placeholder` (the last command again, `msec` 0), which the server
    /// runs as a command of its own.
    pub fn packet_sent(&mut self, sequence: u32, take: usize, placeholder: Option<GoldSrcUserCmd>) {
        let count = self
            .cmds
            .iter()
            .filter(|c| c.sequence.is_none())
            .take(take)
            .count();
        for (idx, c) in self
            .cmds
            .iter_mut()
            .filter(|c| c.sequence.is_none())
            .take(take)
            .enumerate()
        {
            c.sequence = Some(sequence);
            c.random_seed = sequence.wrapping_sub((count - 1 - idx) as u32);
        }
        if let Some(cmd) = placeholder {
            if self.cmds.len() >= MAX_PENDING_CMDS {
                self.cmds.pop_front();
            }
            let cmd_seq = self.next_cmd_seq;
            self.next_cmd_seq = self.next_cmd_seq.saturating_add(1);
            self.cmds.push_back(PendingCmd {
                cmd,
                cmd_seq,
                created_at: self.now,
                sequence: Some(sequence),
                random_seed: sequence,
                processed: false,
            });
        }
    }

    /// Highest local command sequence that emitted a predicted footstep sound.
    pub fn last_step_emitted_seq(&self) -> u64 {
        self.last_step_emitted_seq
    }

    /// What the last update computed.
    pub fn prediction(&self) -> &Prediction {
        &self.out
    }

    /// The player in the picture: between two commands where [`look_ahead`](Self::look_ahead) put
    /// him, else where the prediction has him.
    pub fn drawn(&self) -> Drawn {
        self.drawn.unwrap_or_else(|| Drawn::of(&self.out))
    }

    /// The commands the server has not acknowledged (sent or not).
    pub fn unacked(&self) -> usize {
        self.cmds.len()
    }

    /// The checks against the server, oldest first (the last [`CHECK_LOG_CAPACITY`]).
    pub fn checks(&self) -> &VecDeque<PredictionCheck> {
        &self.checks
    }

    /// The sounds of the commands run for the first time since the last call.
    pub fn take_sounds(&mut self) -> Vec<PredictedSound> {
        std::mem::take(&mut self.sounds)
    }

    /// The yaw the player looks at, where the last command does not tell it: a dead player's
    /// commands keep the angles of its life, and a server may turn the view after them.
    pub fn set_look_yaw(&mut self, yaw: f32) {
        self.look_yaw = yaw;
    }

    /// The last zoom of the server (`SetFOV`), which every predicted command ends with.
    pub fn set_zoom(&mut self, fov: f32) {
        self.zoom = fov;
    }

    /// The angles of the view just drawn, punch and roll included. The shots of the next commands
    /// leave along them, not along the command's own (`client.dll` `0x10047b70`).
    pub fn set_view_angles(&mut self, angles: Vec3) {
        self.view_angles = angles.is_finite().then_some(angles);
    }

    /// See [`CrosshairBody`]; `None` until a command was predicted.
    pub fn crosshair_body(&self) -> Option<CrosshairBody> {
        self.crosshair_body
    }

    /// Local weapon events emitted for `runfuncs && cl_lw` steps since the last call.
    pub fn take_weapon_events(&mut self) -> Vec<PredictedWeaponEvent> {
        std::mem::take(&mut self.weapon_events)
    }

    /// Whether a demo is recorded and [`take_calls`](Self::take_calls) has something to give.
    pub fn log_calls(&mut self, on: bool) {
        if on != self.calls.is_some() {
            self.calls = on.then(Vec::new);
        }
    }

    /// The calls for the demo since the last time.
    pub fn take_calls(&mut self) -> Vec<PredictedCall> {
        self.calls.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Predicted viewmodel animations (`EV_WeaponAnimation`) emitted on first-time prediction
    /// (`runfuncs && cl_lw`) since the last drain.
    pub fn drain_view_anims(&mut self) -> Vec<PredictedViewAnim> {
        std::mem::take(&mut self.view_anims)
    }

    /// Alias for [`drain_view_anims`](Self::drain_view_anims).
    pub fn take_view_anims(&mut self) -> Vec<PredictedViewAnim> {
        self.drain_view_anims()
    }

    /// Pending predicted viewmodel animations (`EV_WeaponAnimation`) awaiting consumption.
    pub fn predicted_view_anims(&self) -> &[PredictedViewAnim] {
        &self.view_anims
    }

    /// Predicted `m_iWeaponState` bits of the active weapon (`WPNSTATE_*`).
    pub fn predicted_weapon_state(&self) -> i32 {
        u8::try_from(self.out.weapon.weapon_id)
            .ok()
            .and_then(|id| self.out.weapon.weapons.get(&id))
            .map_or(0, |w| w.m_i_weapon_state)
    }

    /// Whether the predicted local state is carrying a tactical shield (`PLAYER_HOLDING_SHIELD`).
    pub fn predicted_holding_shield(&self) -> bool {
        self.out.holding_shield
    }

    /// Predicted active weapon FOV (`clientdata.fov`).
    pub fn predicted_fov(&self) -> f32 {
        self.out.weapon.fov
    }

    /// Predicted clip count of the active weapon.
    pub fn predicted_clip(&self) -> i32 {
        u8::try_from(self.out.weapon.weapon_id)
            .ok()
            .and_then(|id| self.out.weapon.weapons.get(&id))
            .map_or(0, |w| w.m_i_clip)
    }

    /// The origin predicted after the last command of packet `sequence`, while the ring holds it.
    pub fn predicted_origin(&self, sequence: u32) -> Option<Vec3> {
        self.predicted_origins[(sequence & UPDATE_MASK) as usize]
    }

    /// The velocity predicted after the last command of packet `sequence`, while the ring holds it.
    pub fn predicted_velocity(&self, sequence: u32) -> Option<Vec3> {
        match &self.predicted[(sequence & UPDATE_MASK) as usize] {
            Some((s, st)) if *s == sequence => Some(st.velocity),
            _ => None,
        }
    }

    /// The pitch along the ground a recording begins with.
    #[cfg(test)]
    pub(crate) fn set_idealpitch(&mut self, pitch: f32) {
        self.out.idealpitch = pitch;
    }

    /// Test hook: where the random numbers go on from, and the foot the next step is made with.
    #[cfg(test)]
    pub(crate) fn set_chance(&mut self, rng: u32, other_foot: bool) {
        self.rng = rng;
        let frames = self.predicted_frames.iter_mut();
        for kept in frames.chain([&mut self.carried]).flatten() {
            kept.i_step_left ^= i32::from(other_foot);
        }
    }

    /// Test hook: keeps the `(msec, impulse)` of every step the movement runs.
    #[doc(hidden)]
    pub fn record_steps(&mut self, on: bool) {
        self.record_steps = on;
        self.steps.clear();
    }

    /// The steps recorded since [`record_steps`](Self::record_steps) or the last call.
    #[doc(hidden)]
    pub fn take_steps(&mut self) -> Vec<(u8, u8)> {
        std::mem::take(&mut self.steps)
    }

    /// `cl.paused` (`svc_setpause`): while set, [`update`](Self::update) still checks each new
    /// frame against the earlier prediction but replays nothing, so the predicted player,
    /// view and weapon freeze where the pause caught them. Clearing it resumes from the next
    /// update.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Whether the prediction is frozen by a pause.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    fn is_predicted(&self, intermission: bool) -> bool {
        !self.settings.nopred && !intermission
    }

    /// The prediction of one frame as `CL_Move` runs it: [`packet`](Self::packet) for a frame of
    /// the server not seen yet, then `CL_PredictMovement(false)`: the unacknowledged commands on
    /// top of the newest frame.
    pub fn update(&mut self, inp: &PredictInputs<'_>) -> Option<f32> {
        let raw_dt = inp.now - self.last_update;
        let frametime = if raw_dt.is_finite() {
            raw_dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.last_update = inp.now;
        self.now = inp.now;
        self.drawn = None;
        // Without a usable frame (`!cl.validsequence`) the last prediction stands (hw.dll
        // `0x101ab760`): a lost connection does not throw the view back.
        let frame = inp.frame?;
        let error = self.packet(inp);
        self.predict(inp, frame, inp.outgoing_sequence, frametime);
        error
    }

    /// `CL_RedoPrediction` (hw.dll `0x101ac270`), once in a frame that read a new packet:
    /// `CL_PredictMovement(true)`, which leaves the time of a correction alone, and the check once
    /// more. The error is found again, so `cl_showerror` prints every one twice.
    pub fn redo(&mut self, inp: &PredictInputs<'_>) -> Option<f32> {
        self.now = inp.now;
        let shown = self.drawn.take();
        let frame = inp.frame?;
        // A correction goes on from what the last picture showed.
        if let Some(shown) = shown.filter(|_| self.correction_time > 0.0) {
            self.last_origin = shown.simorg;
        }
        // The command of this frame has its number already, unlike in `CL_Move`.
        self.predict(inp, frame, inp.outgoing_sequence.wrapping_add(1), 0.0);
        self.check_prediction_error(inp, frame, false)
    }

    /// A picture between two commands of an even clock: `cmd` is the next command, made of the
    /// present input, and `share` how much of its time has passed (0 to 1). The movement tries it
    /// once from the state after the last command, and [`drawn`](Self::drawn) is the point between
    /// both. The try leaves no trace: no sound, no event, no weapon, no random number, and the
    /// next command starts from the same state as without it. `ride` is the way of the thing he
    /// stands on in the time of a command.
    pub fn look_ahead(
        &mut self,
        inp: &PredictInputs<'_>,
        cmd: &GoldSrcUserCmd,
        share: f32,
        ride: Vec3,
    ) {
        self.drawn = None;
        if self.paused || !self.is_predicted(inp.intermission) || !share.is_finite() {
            return;
        }
        let (Some(frame), Some(world)) = (inp.frame, self.world.clone()) else {
            return;
        };
        let Some(tip) = self.tip.take() else {
            return;
        };
        let physents = build_physents(inp, frame, &world, true, self.settings.solid_players);
        let ctx = RunCtx {
            coll: &world,
            physents: &physents,
            player_index: i32::from(inp.playernum),
            multiplayer: inp.max_clients > 1,
            movevars: inp.movevars,
            server_origin: tip.state.origin,
            precache: inp.precache,
        };
        let mut pm = setup_pmove(&ctx, &tip.state, cmd, false, tip.time, self.movedir);
        let (mut rng, mut step, mut sounds) = (self.rng, 0, Vec::new());
        let mut around = ClientPmWorld {
            coll: ctx.coll,
            physents: ctx.physents,
            rng: &mut rng,
            now: self.now,
            cmd_seq: 0,
            runfuncs: false,
            last_step_emitted_seq: &mut step,
            sounds: &mut sounds,
        };
        let jump = self.observer_jump.then(|| ctx.coll.observer_spot());
        self.pm_shared.try_out(|shared| {
            shared.jump_spectator = jump;
            pm_move(&mut pm, shared, &mut around, false);
        });
        if !player_teleported(&tip.state, pm.origin) {
            let share = share.clamp(0.0, 1.0);
            let length = f64::from(cmd.msec) / 1000.0;
            let ground = ctx.physents.physent(pm.onground).map_or(0, |p| p.info);
            let rides = pm.onground > 0 && ground_moves(inp, ground);
            // The command ends a correction there, as `finish` does.
            let place = match rides {
                true => pm.origin,
                false => self.corrected(pm.origin, length).1,
            };
            // The kick goes back with every update of the server, not with every command, so it has
            // a time of its own.
            let since = ((inp.now - self.punched_at) / length.max(0.001)).clamp(0.0, 1.0);
            let from = &self.out;
            let carried = ride * share;
            self.drawn = Some(Drawn {
                carried,
                simorg: from.simorg.lerp(place, share) + carried,
                simvel: from.simvel.lerp(pm.velocity, share),
                punchangle: from.punchangle.lerp(pm.punchangle, since as f32),
                viewheight: from.viewheight.lerp(pm.view_ofs, share),
            });
        }
        self.tip = Some(tip);
    }

    /// One packet of the server, when its frame is new (`CL_ParseClientdata`,
    /// `CL_LinkPacketEntities`): what survives of the prediction, the check of it, and the
    /// commands it acknowledged are done with. The error, unless it was a teleport.
    pub fn packet(&mut self, inp: &PredictInputs<'_>) -> Option<f32> {
        let frame = inp.frame.filter(|f| f.sequence != self.last_frame)?;
        let ack = inp.incoming_acknowledged;
        let slot = self
            .last_frame
            .wrapping_add(ack.wrapping_sub(self.last_ack));
        if let Some(kept) = self.predicted_frames[(slot & UPDATE_MASK) as usize] {
            self.carried = Some(kept);
        }
        (self.last_frame, self.last_ack) = (frame.sequence, ack);
        let error = self.check_prediction_error(inp, frame, true);

        while let Some(front) = self.cmds.front() {
            match front.sequence {
                Some(s) if s <= ack => {
                    self.last_acked_time = front.created_at;
                    self.cmds.pop_front();
                }
                _ => break,
            }
        }
        error
    }

    /// `CL_CheckPredictionError` (hw.dll `0x101ab510`): the error, unless it was a teleport.
    fn check_prediction_error(
        &mut self,
        inp: &PredictInputs<'_>,
        frame: &Frame,
        log: bool,
    ) -> Option<f32> {
        if !self.is_predicted(inp.intermission) {
            return None;
        }
        let cd = frame.clientdata.as_ref()?;
        let ack = inp.incoming_acknowledged;
        let predicted = self.predicted_origin(ack)?;
        let delta = cd.origin - predicted;
        let dist = delta.length();
        let teleport = dist > MAX_PREDICTION_ERROR;
        if teleport {
            // A teleport or something, or a paused game.
            self.out.prediction_error = Vec3::ZERO;
        } else {
            // `cl.predicted_origins[cl.parsecountmod]`: the slot of the server's frame, not of
            // the command.
            self.predicted_origins[(frame.sequence & UPDATE_MASK) as usize] = Some(cd.origin);
            self.out.prediction_error = delta;
            // `cl.maxclients != 1`: also with the server in this process (hw.dll `0x101ac270`).
            if dist > MIN_CORRECTION_DISTANCE && inp.max_clients != 1 {
                self.correction_time = f64::from(self.settings.smoothtime);
            }
        }
        if log {
            if self.checks.len() >= CHECK_LOG_CAPACITY {
                self.checks.pop_front();
            }
            self.checks.push_back(PredictionCheck {
                ack,
                error: dist,
                velocity_error: self
                    .predicted_velocity(ack)
                    .map_or(0.0, |v| (cd.velocity - v).length()),
                teleport,
            });
        }
        (!teleport).then_some(dist)
    }

    /// `CL_PredictMovement` (hw.dll `0x101ab760`); `outgoing` is one more than the sequence of
    /// the last command, `frametime` what a correction loses.
    fn predict(&mut self, inp: &PredictInputs<'_>, frame: &Frame, outgoing: u32, frametime: f64) {
        self.tip = None;
        let punch = self.out.punchangle;
        self.replay(inp, frame, outgoing, frametime);
        if self.out.punchangle != punch {
            self.punched_at = self.now;
        }
    }

    fn replay(&mut self, inp: &PredictInputs<'_>, frame: &Frame, outgoing: u32, frametime: f64) {
        // A paused game stands still: the server runs no command, so there is nothing to
        // replay, and the prediction keeps the state it last had (`cl.paused`).
        if self.paused {
            return;
        }
        let ack = inp.incoming_acknowledged;
        // "net hasn't delivered packets in a long time"
        if outgoing.wrapping_sub(ack) >= UPDATE_MASK || inp.intermission {
            return;
        }
        let local = u16::from(inp.playernum) + 1;
        let Some(base) = LocalState::from_frame(frame, local, self.carried.as_ref()) else {
            self.out.predicted = false;
            return;
        };

        if !self.is_predicted(inp.intermission) || self.world.is_none() {
            // The server's word: `CL_PredictMovement` copies the frame's clientdata.
            self.set_from_server(&base);
            return;
        }

        let world = self.world.clone();
        let coll: &WorldCollision = world.as_deref().unwrap_or(&NO_COLLISION);
        let physents = build_physents(
            inp,
            frame,
            coll,
            world.is_some(),
            self.settings.solid_players,
        );
        let ctx = RunCtx {
            coll,
            physents: &physents,
            player_index: i32::from(inp.playernum),
            multiplayer: inp.max_clients > 1,
            movevars: inp.movevars,
            server_origin: base.origin,
            precache: inp.precache,
        };

        self.predicted_frames[(frame.sequence & UPDATE_MASK) as usize] = Some(base.carried());
        let mut time = frame.time;
        let mut from = base.clone();
        let mut prev = base.clone();
        let mut prev_time = self.last_acked_time;
        let mut to_time = self.last_acked_time;
        let mut ran = false;
        let mut lastground = self.out.lastground;
        for i in 0..self.cmds.len() {
            let (cmd, cmd_seq, runfuncs, random_seed, created_at) = {
                let c = &mut self.cmds[i];
                let is_new = !c.processed && c.cmd_seq > self.last_processed_cmd_seq;
                if is_new {
                    // `frames[].senttime` (hw.dll `0x101a3a40`): the time of the frame that runs
                    // it, which the caller may not have told yet when it handed the command over.
                    c.created_at = self.now;
                }
                (
                    c.cmd.clone(),
                    c.cmd_seq,
                    is_new,
                    c.random_seed,
                    c.created_at,
                )
            };
            let to = self.run_usercmd(
                &ctx,
                &from,
                &cmd,
                cmd_seq,
                runfuncs,
                random_seed,
                &mut time,
                &mut lastground,
            );
            if let Some(seq) = self.cmds[i].sequence {
                let slot = (seq & UPDATE_MASK) as usize;
                self.predicted_origins[slot] = Some(to.origin);
                self.predicted[slot] = Some((seq, to.clone()));
            }
            let slot = frame.sequence.wrapping_add(i as u32 + 1) & UPDATE_MASK;
            self.predicted_frames[slot as usize] = Some(to.carried());
            self.cmds[i].processed = true;
            if cmd_seq > self.last_processed_cmd_seq {
                self.last_processed_cmd_seq = cmd_seq;
            }
            prev = std::mem::replace(&mut from, to);
            prev_time = to_time;
            to_time = created_at;
            ran = true;
        }
        let to = from;
        if !ran {
            // Nothing is in flight: the server's state stands, through the same smoothing. This
            // is every frame of a listen server, whose answer to the command of a frame is read
            // in that frame (hw.dll `0x101ac270`).
            self.finish(inp, &base, &base, prev_time, prev_time, frametime);
        } else {
            self.out.lastground = lastground;
            self.finish(inp, &prev, &to, prev_time, to_time, frametime);
        }
        self.tip = Some(Tip { state: to, time });
        self.look_along_the_slope(coll, &physents);
    }

    /// The end of `CL_PredictMovement`: `cl.idealpitch` from the ground ahead, onto which the
    /// player's own hull falls. The world and the solid entities stop it, players do not.
    fn look_along_the_slope(&mut self, coll: &WorldCollision, physents: &PmPhysEnts) {
        if self.out.onground == -1 {
            return;
        }
        let ents = physents.physents_slice();
        let players = ents.iter().position(|pe| pe.view.player != 0);
        let ents = &ents[..players.unwrap_or(ents.len())];
        let (hull, eye) = (
            self.out.usehull,
            self.out.simorg + self.out.viewheight.z * Vec3::Z,
        );
        let slope = slope_ahead(eye, self.look_yaw, |top, bottom| {
            if !in_world(top) || !in_world(bottom) {
                return None;
            }
            let t = physent::player_trace(coll, ents, top, bottom, hull, PM_STUDIO_BOX, -1);
            (!t.allsolid && t.fraction != 1.0).then_some(t.fraction)
        });
        if let Some(step) = slope {
            self.out.idealpitch = -step as f32 * self.settings.idealpitchscale;
        }
    }

    /// `cl.simorg` and the rest from the server's frame.
    fn set_from_server(&mut self, s: &LocalState) {
        self.out.predicted = false;
        self.out.simorg = s.origin;
        self.out.simvel = s.velocity;
        self.out.punchangle = s.punchangle;
        self.out.viewheight = s.view_ofs;
        self.out.usehull = s.usehull;
        self.out.waterlevel = s.waterlevel;
        self.out.watertype = s.watertype;
        self.out.flags = s.flags;
        self.out.effects = s.effects;
        self.out.angles = s.angles;
        self.out.onground = if s.flags & FL_ONGROUND != 0 {
            s.onground
        } else {
            -1
        };
        self.out.moving = false;
        self.out.teleported = false;
        self.out.viewmodel = s.weapon.viewmodel;
        self.out.weapon = s.weapon.clone();
        self.out.holding_shield = s.iuser[2] & PLAYER_HOLDING_SHIELD != 0;
        self.last_origin = s.origin;
        self.correction_time = 0.0;
    }

    /// The end of `CL_PredictMovement`: a blend between the last two states by the time since
    /// the last-but-one command was made, the ground, and the smoothing of a correction.
    fn finish(
        &mut self,
        inp: &PredictInputs<'_>,
        from: &LocalState,
        to: &LocalState,
        from_time: f64,
        to_time: f64,
        frametime: f64,
    ) {
        // The original measures with floats, and in the frame of a command the share is 1.
        let (now, first, last) = (inp.now as f32, from_time as f32, to_time as f32);
        let f = if first != last && now <= last {
            Some(((now - first) / (last - first)).max(0.0))
        } else {
            None
        };
        // `(to - from) * f + from`, whose rounding shows even with a share of 1.
        let mix = |a: Vec3, b: Vec3| f.map_or(b, |f| (b - a) * f + a);
        let teleported = player_teleported(from, to.origin);
        self.out.predicted = true;
        self.out.teleported = teleported;
        if teleported {
            self.out.simvel = to.velocity;
            self.out.simorg = to.origin;
            self.out.punchangle = to.punchangle;
            self.out.viewheight = to.view_ofs;
        } else {
            self.out.simorg = mix(from.origin, to.origin);
            self.out.simvel = mix(from.velocity, to.velocity);
            self.out.punchangle = mix(from.punchangle, to.punchangle);
            self.out.viewheight = if from.usehull == to.usehull {
                mix(from.view_ofs, to.view_ofs)
            } else {
                to.view_ofs
            };
        }
        self.out.waterlevel = to.waterlevel;
        self.out.watertype = to.watertype;
        self.out.flags = to.flags;
        self.out.effects = to.effects;
        self.out.angles = to.angles;
        self.out.usehull = to.usehull;
        self.out.viewmodel = to.weapon.viewmodel;
        self.out.weapon = to.weapon.clone();
        self.out.holding_shield = to.iuser[2] & PLAYER_HOLDING_SHIELD != 0;

        if to.flags & FL_ONGROUND != 0 {
            self.out.onground = self.out.lastground;
            self.out.moving = false;
            if ground_moves(inp, self.out.lastground) {
                self.correction_time = 0.0;
                self.out.moving = true;
            }
        } else {
            self.out.onground = -1;
            self.out.moving = false;
        }

        self.smooth_correction(frametime);
    }

    /// The end of `CL_PredictMovement` (hw.dll `0x101ab760`): while a correction lasts, the view
    /// goes only a part of the way from where the last call left it to the predicted place, at
    /// first none of it and in the end all. The player's own movement lags with it.
    fn smooth_correction(&mut self, frametime: f64) {
        if self.correction_time > 0.0 && self.settings.smoothtime < 0.0 && !self.settings.nosmooth {
            // `Cvar_DirectSet(&cl_smoothtime, "0.1")`.
            self.settings.smoothtime = DEFAULT_SMOOTHTIME;
            self.smoothtime_reset = true;
        }
        (self.correction_time, self.out.simorg) = self.corrected(self.out.simorg, frametime);
        self.last_origin = self.out.simorg;
    }

    /// What is left of a correction after `frametime`, and where the view is then on its way to
    /// `place`.
    fn corrected(&self, place: Vec3, frametime: f64) -> (f64, Vec3) {
        let smooth = f64::from(self.settings.smoothtime);
        if self.correction_time <= 0.0
            || self.settings.nosmooth
            || !smooth.is_finite()
            || smooth == 0.0
        {
            return (self.correction_time, place);
        }
        let passed = if frametime.is_finite() {
            frametime.max(0.0)
        } else {
            0.0
        };
        let left = (self.correction_time - passed).clamp(0.0, smooth.max(0.0));
        let share = (1.0 - f64::from((left / smooth) as f32)) as f32;
        (left, self.last_origin + (place - self.last_origin) * share)
    }

    /// Whether `cl_smoothtime` was below 0 and is 0.1 now, once.
    pub(crate) fn take_smoothtime_reset(&mut self) -> bool {
        std::mem::take(&mut self.smoothtime_reset)
    }

    /// `CL_RunUsercmd`: one command from `from`; a long one is run as halves.
    #[allow(clippy::too_many_arguments)]
    fn run_usercmd(
        &mut self,
        ctx: &RunCtx<'_>,
        from: &LocalState,
        cmd: &GoldSrcUserCmd,
        cmd_seq: u64,
        runfuncs: bool,
        random_seed: u32,
        time: &mut f64,
        lastground: &mut i32,
    ) -> LocalState {
        let mut state = from.clone();
        // `hw.dll` `0x101ac460` hands `runfuncs` to both halves.
        for step in split_usercmd(cmd) {
            state = self.run_step(
                ctx,
                &state,
                &step,
                cmd_seq,
                runfuncs,
                random_seed,
                time,
                lastground,
            );
        }
        state
    }

    /// The Glock asks the engine for random numbers (client.dll `0x1010a150`, `0x1010a154`), each
    /// time it draws, reloads or idles, in a replay too; the server's Glock picks its own.
    fn throw_glock_picks(&mut self) {
        let glock = self.weapon_objects.entry(weapon_id::GLOCK18).or_default();
        glock.second_draw = random_in(&mut self.rng, 0, 1) == 0;
        glock.second_reload = random_in(&mut self.rng, 0, 1) == 0;
        glock.idle_pick = random_in(&mut self.rng, 0, 0xFFFF) as f32 / 65536.0;
    }

    /// The end of `HUD_WeaponsPostThink` (`client.dll` `0x10013d10`): when the animation of the
    /// state or the weapon the command began with is not what was sent last, it is sent again.
    /// After a switch that happens at the end of the command itself and once more in the next one.
    /// The animations of this command start at `first`, the last one is of the weapon `drawn`.
    fn settle_view_anim(&mut self, began_with: i32, drawn: i32, anim: i32, first: usize) {
        if let Some(last) = self.view_anims[first..].last() {
            self.sent_anim = (last.seq, drawn);
        }
        let want = (anim, began_with);
        if self.sent_anim != want {
            self.view_anims
                .push(PredictedViewAnim { seq: anim, body: 2 });
            self.sent_anim = want;
        }
    }

    /// One command of at most 50 ms: setup, `PM_Move`, finish, client weapon prediction (`cl_lw`),
    /// timer decay, and advancing time.
    #[allow(clippy::too_many_arguments)]
    fn run_step(
        &mut self,
        ctx: &RunCtx<'_>,
        from: &LocalState,
        cmd: &GoldSrcUserCmd,
        cmd_seq: u64,
        runfuncs: bool,
        random_seed: u32,
        time: &mut f64,
        lastground: &mut i32,
    ) -> LocalState {
        if self.record_steps {
            self.steps.push((cmd.msec, cmd.impulse));
        }
        let old_buttons = from.oldbuttons as u16;
        let mut to = from.clone();
        let mut pm = setup_pmove(ctx, from, cmd, runfuncs, *time, self.movedir);
        // Only what the movement plays goes into a demo, not the clicks of the weapons.
        let earlier = self
            .calls
            .is_some()
            .then(|| std::mem::take(&mut self.sounds));
        {
            let mut world = ClientPmWorld {
                coll: ctx.coll,
                physents: ctx.physents,
                rng: &mut self.rng,
                now: self.now,
                cmd_seq,
                runfuncs,
                last_step_emitted_seq: &mut self.last_step_emitted_seq,
                sounds: &mut self.sounds,
            };
            self.pm_shared.jump_spectator = self.observer_jump.then(|| ctx.coll.observer_spot());
            pm_move(&mut pm, &mut self.pm_shared, &mut world, false);
            self.observer_jump = self.pm_shared.jump_spectator.is_some();
        }
        if let (Some(mut sounds), Some(calls)) = (earlier, &mut self.calls) {
            calls.extend(self.sounds.iter().cloned().map(PredictedCall::Sound));
            sounds.append(&mut self.sounds);
            let excess = sounds.len().saturating_sub(MAX_PENDING_SOUNDS);
            sounds.drain(..excess);
            self.sounds = sounds;
        }
        self.movedir = pm.movedir;
        finish_pmove(&pm, &mut to);
        *lastground = if pm.onground > 0 {
            // `physents[FL_ONGROUND]`, when the movement left what `setup_pmove` gave it, was
            // never filled.
            ctx.physents.physent(pm.onground).map_or(0, |p| p.info)
        } else {
            pm.onground
        };
        to.punchangle = weapon_step_punch(from, &to);
        let new_command = runfuncs && self.cl_lw;
        if let Some(body) = CrosshairBody::of(from) {
            self.crosshair_body = Some(body);
        }
        // `HUD_WeaponsPostThink` (client.dll `0x10013d10`) returns at once without a weapon in hand,
        // so an observer does not even count as alive for the weapon it gets at its respawn.
        let armed = has_weapon_step(from.weapon.weapon_id);
        let first_new = self.weapon_events.len();
        let first_anim = self.view_anims.len();
        if let Some(ex) = self.weapon_objects.get_mut(&from.weapon.weapon_id) {
            ex.retired_to = 0;
        }
        if armed && to.deadflag == 0 && to.health > 0.0 && to.iuser[0] == 0 {
            // The gun sees the player as the command found it, not as the movement left it.
            let on_ground = from.flags & FL_ONGROUND != 0;
            let ducking = from.flags & FL_DUCKING != 0;
            let velocity = std::mem::replace(&mut to.velocity, from.velocity);
            self.throw_glock_picks();
            // `client.dll` `0x10014b50`: from the server's last position and the eye height on
            // screen along the drawn view, and with the hull of a standing player, not a line.
            let eye = ctx.server_origin + self.out.viewheight;
            let aim = self.view_angles.unwrap_or(cmd.viewangles + from.punchangle);
            let forward = angle_vectors(aim).0;
            let mut knife_trace = |range: f32| {
                let end = eye + forward * range;
                if !in_world(eye) || !in_world(end) {
                    return 1.0;
                }
                let physents = ctx.physents.physents_slice();
                physent::player_trace(ctx.coll, physents, eye, end, 0, 0, -1).fraction
            };
            run_weapon_step(
                &mut to,
                &mut self.weapon_objects,
                *time,
                &mut knife_trace,
                cmd,
                old_buttons,
                random_seed,
                on_ground,
                ducking,
                runfuncs,
                self.cl_lw,
                &mut self.weapon_events,
                &mut self.sounds,
                &mut self.view_anims,
            );
            to.velocity = velocity;
            if let Some(angles) = self.view_angles {
                for ev in &mut self.weapon_events[first_new..] {
                    ev.args.angles = angles;
                }
            }
            if let Some(calls) = &mut self.calls {
                // The knife of the original only sends an animation (client.dll `0x1001ca10`,
                // `0x1001c740`): its event comes from the server alone.
                let events = self.weapon_events[first_new..]
                    .iter()
                    .filter(|_| from.weapon.weapon_id != weapon_id::KNIFE);
                calls.extend(events.map(|event| PredictedCall::Event {
                    event: event.clone(),
                    velocity: self.out.simvel,
                    ducking: self.out.usehull == 1,
                }));
            }
        }
        if armed {
            // A weapon that was used up made way for another one, though the state still names it.
            let used_up = self.weapon_objects.get(&from.weapon.weapon_id);
            let next = used_up.map_or(0, |ex| ex.retired_to);
            let drawn = if next != 0 && to.weapon.weapon_id == from.weapon.weapon_id {
                next
            } else {
                to.weapon.weapon_id
            };
            let switched = drawn != from.weapon.weapon_id;
            let back_to_life = new_command && self.last_health <= 0.0 && to.health > 0.0;
            if new_command && self.last_health > 0.0 && to.health <= 0.0 {
                holster(&mut to, &mut self.weapon_objects);
            }
            if back_to_life && !switched {
                // The weapon in hand comes up again; the speed is the server's.
                let maxspeed = to.maxspeed;
                apply_weapon_deploy_ex(
                    &mut to,
                    &mut self.weapon_objects,
                    from.weapon.weapon_id,
                    true,
                    true,
                    &mut self.view_anims,
                );
                to.maxspeed = maxspeed;
            }
            if (switched || back_to_life) && can_deploy(&self.weapon_objects, drawn) {
                let shield = to.iuser[2] & PLAYER_HOLDING_SHIELD != 0;
                let model = view_model_for_weapon(drawn, shield);
                if let Some(index) = model.and_then(|m| model_index(ctx.precache, m)) {
                    to.weapon.viewmodel = index;
                }
            }
            if new_command {
                self.settle_view_anim(
                    from.weapon.weapon_id,
                    drawn,
                    to.weapon.weaponanim,
                    first_anim,
                );
            }
            if let Some(calls) = &mut self.calls {
                let anims = self.view_anims[first_anim..].iter().copied();
                calls.extend(anims.map(PredictedCall::Anim));
            }
            if new_command {
                self.last_health = to.health;
            }
        }
        // `pfnPostRunCmd`: decay timers after `ItemPostFrame`.
        to.weapon.post_run_cmd(cmd.msec);
        // `HUD_PostRunCmd` (client.dll `0x10014c20`) puts the zoom of the server over what the
        // weapon made of it: the scope is not predicted.
        to.weapon.fov = self.zoom;
        *time += f64::from(cmd.msec) / 1000.0;
        to
    }
}

/// The height in whole units of one step of an even slope or stairs 36 to 96 units ahead of `eye`,
/// `None` where the ground has no answer: a hole, a single step, or uneven ones. `ground` tells
/// how much of the way from one place to the other is free.
fn slope_ahead(
    eye: Vec3,
    yaw_deg: f32,
    mut ground: impl FnMut(Vec3, Vec3) -> Option<f32>,
) -> Option<i32> {
    // The original has its own arithmetic here, not that of `AngleVectors`.
    let half_turns = f64::from(yaw_deg) * std::f64::consts::PI;
    let (sin, cos) = f64::from(((half_turns + half_turns) / 360.0) as f32).sin_cos();
    let (sin, cos) = (sin as f32, cos as f32);
    let mut z = [0.0f32; 6];
    for (i, z) in z.iter_mut().enumerate() {
        let steps = (i + 3) as f32;
        let top = eye + Vec3::new(steps * cos * 12.0, steps * sin * 12.0, 0.0);
        let bottom = top - Vec3::Z * 160.0;
        *z = (bottom.z - top.z) * ground(top, bottom)? + top.z;
    }
    let (mut dir, mut steps) = (0, 0);
    for pair in z.windows(2) {
        let step = (pair[1] - pair[0]) as i32;
        if step == 0 {
            continue;
        }
        if dir != 0 && step != dir {
            return None;
        }
        steps += 1;
        dir = step;
    }
    (steps != 1).then_some(dir)
}

/// The number the server gave a model.
fn model_index(precache: &PrecacheTables, name: &str) -> Option<i32> {
    let found = |e: &&PrecacheEntry| e.name.eq_ignore_ascii_case(name);
    let entry = precache.models.iter().find(|(_, e)| found(e))?;
    Some(i32::from(*entry.0))
}

/// What a replay shares between its commands.
struct RunCtx<'a> {
    coll: &'a WorldCollision,
    physents: &'a PmPhysEnts,
    player_index: i32,
    multiplayer: bool,
    movevars: MoveVars,
    /// Where the server had the player in the frame the replay starts from.
    server_origin: Vec3,
    precache: &'a PrecacheTables,
}

/// The last command moved the player over [`TELEPORT_DISTANCE`] along an axis (hw.dll
/// `0x101ab760`): the view does not pass through the places between.
fn player_teleported(from: &LocalState, to: Vec3) -> bool {
    (to - from.origin).abs().max_element() > TELEPORT_DISTANCE
}

/// `CL_SetupPMove`: the movement's state from the player's.
fn setup_pmove(
    ctx: &RunCtx<'_>,
    from: &LocalState,
    cmd: &GoldSrcUserCmd,
    runfuncs: bool,
    time: f64,
    movedir: Vec3,
) -> PlayerMove {
    PlayerMove {
        player_index: ctx.player_index,
        multiplayer: ctx.multiplayer,
        runfuncs,
        // `pmove->time = time * 1000.0f` (a float).
        time: (time * 1000.0) as f32,
        frametime: (f64::from(cmd.msec) / 1000.0) as f32,
        origin: from.origin,
        angles: from.angles,
        oldangles: from.angles,
        velocity: from.velocity,
        basevelocity: from.basevelocity,
        view_ofs: from.view_ofs,
        movedir,
        fl_duck_time: from.fl_duck_time as f32,
        b_in_duck: from.b_in_duck,
        usehull: from.usehull,
        fl_time_step_sound: from.fl_time_step_sound,
        i_step_left: from.i_step_left,
        fl_fall_velocity: from.fl_fall_velocity,
        fl_swim_time: from.fl_swim_time as f32,
        punchangle: from.punchangle,
        effects: from.effects,
        flags: from.flags,
        gravity: from.gravity,
        friction: from.friction,
        oldbuttons: from.oldbuttons,
        waterjumptime: from.waterjumptime as f32,
        dead: from.health <= 0.0,
        deadflag: from.deadflag,
        spectator: 0,
        movetype: from.movetype,
        // hw.dll `0x101ac460` stores the flag itself: an index no physent has.
        onground: from.flags & FL_ONGROUND,
        waterlevel: from.waterlevel,
        watertype: from.watertype,
        oldwaterlevel: from.waterlevel,
        maxspeed: ctx.movevars.maxspeed,
        clientmaxspeed: from.maxspeed,
        iuser1: from.iuser[0],
        iuser2: from.iuser[1],
        iuser3: from.iuser[2],
        iuser4: from.iuser[3],
        fuser1: from.fuser[0],
        fuser2: from.fuser[1],
        fuser3: from.fuser[2],
        fuser4: from.fuser[3],
        vuser1: from.vuser[0],
        vuser2: from.vuser[1],
        vuser3: from.vuser[2],
        vuser4: from.vuser[3],
        cmd: PmCmd {
            msec: cmd.msec,
            viewangles: cmd.viewangles,
            forwardmove: cmd.forwardmove,
            sidemove: cmd.sidemove,
            upmove: cmd.upmove,
            buttons: cmd.buttons,
            impulse: cmd.impulse,
        },
        movevars: ctx.movevars,
        server: false,
        ..PlayerMove::default()
    }
}

/// `CL_FinishPMove`. Quirks kept: `flDuckTime`, `flSwimTime` and `waterjumptime` are stored as
/// `int` (truncated); `oldbuttons` is the command's buttons; the angles are not taken back.
fn finish_pmove(pm: &PlayerMove, to: &mut LocalState) {
    to.flags = pm.flags;
    to.b_in_duck = pm.b_in_duck;
    to.fl_time_step_sound = pm.fl_time_step_sound;
    to.fl_duck_time = pm.fl_duck_time as i32;
    to.fl_swim_time = pm.fl_swim_time as i32;
    to.waterjumptime = pm.waterjumptime as i32;
    to.watertype = pm.watertype;
    to.waterlevel = pm.waterlevel;
    to.maxspeed = pm.clientmaxspeed;
    to.deadflag = pm.deadflag;
    to.velocity = pm.velocity;
    to.view_ofs = pm.view_ofs;
    to.origin = pm.origin;
    to.basevelocity = pm.basevelocity;
    to.punchangle = pm.punchangle;
    to.oldbuttons = i32::from(pm.cmd.buttons);
    to.friction = pm.friction;
    to.movetype = pm.movetype;
    to.onground = pm.onground;
    to.effects = pm.effects;
    to.usehull = pm.usehull;
    to.i_step_left = pm.i_step_left;
    to.fl_fall_velocity = pm.fl_fall_velocity;
    to.iuser = [pm.iuser1, pm.iuser2, pm.iuser3, pm.iuser4];
    to.fuser = [pm.fuser1, pm.fuser2, pm.fuser3, pm.fuser4];
    to.vuser = [pm.vuser1, pm.vuser2, pm.vuser3, pm.vuser4];
}

/// `CL_SetSolidEntities` (hw.dll `0x101a00c0`): the world and the entities of the frame that have
/// a hull or are a studio model (`visents`, whatever they are), the solid ones among them and the
/// ladders (`physents`, `moveents`). The other players are not there: outside of the movement and
/// the shots the engine's traces go through them.
pub fn solid_entities(
    entities: &EntityStore,
    precache: &PrecacheTables,
    frame: &Frame,
    world: Option<&WorldCollision>,
) -> PmPhysEnts {
    let (playernum, max_clients) = (entities.playernum, entities.max_clients);
    solid_entities_of(playernum, max_clients, precache, frame, world)
}

fn solid_entities_of(
    playernum: u8,
    max_clients: u8,
    precache: &PrecacheTables,
    frame: &Frame,
    world: Option<&WorldCollision>,
) -> PmPhysEnts {
    let mut out = PmPhysEnts::default();
    out.push_physent(world_physent(world));
    out.push_visent(world_physent(world));
    let local = u16::from(playernum) + 1;
    let max_clients = u16::from(max_clients);

    for fe in &frame.entities {
        let state = &fe.state;
        let number = state.number;
        if (1..=max_clients).contains(&number) || state.modelindex == 0 {
            continue;
        }
        let Some(name) = precache.model(state.modelindex) else {
            continue;
        };
        let Some(kind) = ModelKind::from_name(name) else {
            continue;
        };
        // An entity the local player owns (its own shots) is not in its way.
        if state.owner != 0 && state.owner == local {
            continue;
        }
        let brush = world.zip(
            match (
                kind,
                name.strip_prefix('*').and_then(|n| n.parse::<usize>().ok()),
            ) {
                (ModelKind::Brush, Some(m)) => Some(m),
                (ModelKind::Brush, None) if state.modelindex == 1 => Some(0),
                _ => None,
            },
        );
        let brush = brush.filter(|&(coll, m)| m < coll.model_count());
        // A brush model the map does not have has no hull, and a sprite never has one.
        if brush.is_none() && kind != ModelKind::Studio {
            continue;
        }
        let skin = i32::from(state.skin);
        // `CL_CopyEntityToPhysEnt` (`0x1019d3b0`): a box and a studio model have no hulls.
        let model = match brush {
            Some((_, m)) if state.solid != SOLID_BBOX => PhysModel::Brush(m),
            _ => PhysModel::None,
        };
        let (model_mins, model_maxs) = match (model, brush) {
            (PhysModel::Brush(m), Some((coll, _))) => {
                coll.model_bounds(m).unwrap_or((Vec3::ZERO, Vec3::ZERO))
            }
            _ => (Vec3::ZERO, Vec3::ZERO),
        };
        // `CL_CopyEntityToPhysEnt` keeps the studio model of a box for its hitboxes.
        let boxed = precache.boxes.get(state.modelindex);
        let boxed = boxed.filter(|_| state.solid == SOLID_BBOX);
        let hitboxes = boxed.and_then(|model| {
            let shown = Shown {
                origin: state.origin,
                angles: state.angles,
                frame: state.frame,
                sequence: i32::from(state.sequence),
                controller: state.controller,
                blending: state.blending,
            };
            hitboxes_for_moves(model, &shown)
        });
        let pe = PhysEnt {
            view: PhysEntView {
                info: i32::from(number),
                player: 0,
                origin: state.origin,
                angles: state.angles,
                mins: state.mins,
                maxs: state.maxs,
                solid: i32::from(state.solid),
                skin,
                rendermode: i32::from(state.rendermode),
                movetype: i32::from(state.movetype),
                is_brush_model: matches!(model, PhysModel::Brush(_)),
                model_mins,
                model_maxs,
            },
            model,
            hitboxes,
        };
        if out.num_visents() < MAX_PHYSENTS {
            out.push_visent(pe.clone());
        }

        if state.solid == SOLID_TRIGGER || (state.solid == SOLID_NOT && skin >= CONTENTS_EMPTY) {
            continue;
        }
        // A dead body.
        if state.mins.z == 0.0 && state.maxs.z == 1.0 {
            continue;
        }
        // Can't collide with a zeroed hull.
        if (state.maxs - state.mins).length() == 0.0 {
            continue;
        }
        if state.solid == SOLID_NOT && skin == CONTENTS_LADDER {
            if out.num_moveents() < MAX_MOVEENTS {
                out.push_moveent(pe);
            }
        } else if out.num_physents() < MAX_PHYSENTS {
            out.push_physent(pe);
        }
    }
    out
}

/// [`solid_entities`] and `CL_SetSolidPlayers` (`0x101a0450`): the other players where they are
/// drawn, with the hull they stand or duck in.
pub fn build_physents(
    inp: &PredictInputs<'_>,
    frame: &Frame,
    coll: &WorldCollision,
    has_world: bool,
    solid_players: bool,
) -> PmPhysEnts {
    let mut out = solid_entities_of(
        inp.playernum,
        inp.max_clients,
        inp.precache,
        frame,
        has_world.then_some(coll),
    );
    if !solid_players {
        return out;
    }
    for pose in inp.poses {
        let Some(fe) = frame.entity(pose.number) else {
            continue;
        };
        if out.num_physents() < MAX_PHYSENTS
            && let Some(player) = solid_player(pose.number, &fe.state, pose.origin, pose.angles)
        {
            out.push_physent(player);
        }
    }
    out
}

/// `CL_SetSolidPlayers` (`0x101a0450`) for one player: the hull it stands or ducks in where it is
/// drawn, `None` when it is not present or a dead body.
pub fn solid_player(
    number: u16,
    state: &GoldSrcEntityState,
    origin: Vec3,
    angles: Vec3,
) -> Option<PhysEnt> {
    if state.modelindex == 0 || state.solid == SOLID_NOT {
        return None;
    }
    let hull = usize::from(state.usehull).min(PM_PLAYER_MINS.len() - 1);
    Some(PhysEnt {
        view: PhysEntView {
            info: i32::from(number),
            player: i32::from(number),
            origin,
            angles,
            mins: PM_PLAYER_MINS[hull],
            maxs: PM_PLAYER_MAXS[hull],
            solid: i32::from(state.solid),
            skin: 0,
            rendermode: 0,
            movetype: i32::from(state.movetype),
            is_brush_model: false,
            model_mins: Vec3::ZERO,
            model_maxs: Vec3::ZERO,
        },
        model: PhysModel::None,
        hitboxes: None,
    })
}

/// The world as the movement sees it: the physents of the frame and the callbacks.
struct ClientPmWorld<'a> {
    coll: &'a WorldCollision,
    physents: &'a PmPhysEnts,
    rng: &'a mut u32,
    now: f64,
    cmd_seq: u64,
    runfuncs: bool,
    last_step_emitted_seq: &'a mut u64,
    sounds: &'a mut Vec<PredictedSound>,
}

fn to_pm_trace(t: PmTraceResult) -> PmTrace {
    PmTrace {
        allsolid: t.allsolid,
        startsolid: t.startsolid,
        inopen: t.inopen,
        inwater: t.inwater,
        fraction: t.fraction,
        endpos: t.endpos,
        plane_normal: t.plane_normal,
        plane_dist: t.plane_dist,
        ent: t.ent,
        deltavelocity: Vec3::ZERO,
        hitgroup: t.hitgroup,
    }
}

/// A xorshift step: the client's own stream of `RandomLong` (the server's and the client's
/// streams are independent in the original too: only the variant of a footstep sound).
fn random_in(state: &mut u32, low: i32, high: i32) -> i32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    if high <= low {
        return low;
    }
    let span = (i64::from(high) - i64::from(low) + 1) as u64;
    (i64::from(low) + i64::from(x) % span as i64) as i32
}

impl PmWorld for ClientPmWorld<'_> {
    fn player_trace(
        &mut self,
        start: Vec3,
        end: Vec3,
        usehull: i32,
        trace_flags: i32,
        ignore_pe: i32,
    ) -> PmTrace {
        if !in_world(start) || !in_world(end) {
            return to_pm_trace(PmTraceResult::miss(if in_world(end) {
                end
            } else {
                Vec3::ZERO
            }));
        }
        to_pm_trace(physent::player_trace(
            self.coll,
            self.physents.physents_slice(),
            start,
            end,
            usehull,
            trace_flags,
            ignore_pe,
        ))
    }

    fn test_player_position(&mut self, pm_origin: Vec3, pos: Vec3, usehull: i32) -> (i32, PmTrace) {
        if !in_world(pm_origin) || !in_world(pos) {
            return (-1, to_pm_trace(PmTraceResult::miss(Vec3::ZERO)));
        }
        let (ent, trace) = physent::test_player_position(
            self.coll,
            self.physents.physents_slice(),
            pm_origin,
            pos,
            usehull,
        );
        (ent, to_pm_trace(trace))
    }

    fn point_contents(&mut self, p: Vec3) -> (i32, i32) {
        if !in_world(p) {
            return (CONTENTS_EMPTY, CONTENTS_EMPTY);
        }
        physent::point_contents(self.coll, self.physents.physents_slice(), p)
    }

    fn num_moveents(&self) -> usize {
        self.physents.num_moveents()
    }

    fn ladder_contains(&mut self, moveent: usize, origin: Vec3, usehull: i32) -> bool {
        if !in_world(origin) {
            return false;
        }
        self.physents
            .moveent_at(moveent)
            .is_some_and(|m| physent::ladder_contains(self.coll, m, origin, usehull))
    }

    fn moveent_bounds(&self, moveent: usize) -> (Vec3, Vec3) {
        self.physents
            .moveent(moveent)
            .map_or((Vec3::ZERO, Vec3::ZERO), |m| (m.model_mins, m.model_maxs))
    }

    fn trace_model(&mut self, moveent: usize, start: Vec3, end: Vec3) -> (f32, Vec3) {
        if !in_world(start) || !in_world(end) {
            return (1.0, Vec3::ZERO);
        }
        match self.physents.moveent_at(moveent) {
            Some(pe) => physent::trace_model(self.coll, pe, start, end),
            None => (1.0, Vec3::ZERO),
        }
    }

    /// `PM_CL_TraceTexture` (Xash3D FWGS `engine/client/cl_pmove.c`, read 2026-11-25): traces
    /// the surface under `start..end` on physent `ground` (world or brush submodel).
    fn trace_texture(&mut self, ground: i32, start: Vec3, end: Vec3) -> Option<String> {
        if !in_world(start) || !in_world(end) {
            return None;
        }
        physent::trace_texture(
            self.coll,
            self.physents.physents_slice(),
            ground,
            start,
            end,
        )
    }

    fn play_sound(
        &mut self,
        channel: i32,
        sample: &str,
        volume: f32,
        attenuation: f32,
        flags: i32,
        pitch: i32,
    ) {
        // `PM_PlaySound` (hw.dll `0x101ab020`): every sound of a command that runs for the first
        // time, also two of them, a step in the command that comes out of the water.
        if self.runfuncs {
            if crate::sound::is_player_footstep_sound(sample) {
                *self.last_step_emitted_seq = self.cmd_seq;
            }
            if self.sounds.len() >= MAX_PENDING_SOUNDS {
                self.sounds.remove(0);
            }
            self.sounds.push(PredictedSound {
                channel,
                sample: sample.to_string(),
                volume,
                attenuation,
                flags,
                pitch,
            });
        }
    }

    fn random_long(&mut self, low: i32, high: i32) -> i32 {
        random_in(self.rng, low, high)
    }

    fn sys_float_time(&mut self) -> f64 {
        self.now
    }

    fn physent_by_info(&self, info: i32) -> Option<(Vec3, Vec3)> {
        (0..self.physents.num_physents())
            .filter_map(|i| self.physents.physent(i as i32))
            .find(|pe| pe.info == info)
            .map(|pe| (pe.origin, pe.angles))
    }

    fn physent_is_player(&self, ent: i32) -> bool {
        self.physents.physent(ent).is_some_and(|pe| pe.player != 0)
    }

    fn physent_has_model(&self, ent: i32) -> bool {
        self.physents
            .physent(ent)
            .is_some_and(|pe| pe.is_brush_model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(msec: u8) -> GoldSrcUserCmd {
        GoldSrcUserCmd {
            msec,
            impulse: 7,
            weaponselect: 3,
            ..GoldSrcUserCmd::default()
        }
    }

    #[test]
    fn a_short_command_is_not_split() {
        let steps = split_usercmd(&cmd(50));
        assert_eq!(steps.len(), 1);
        assert_eq!((steps[0].msec, steps[0].impulse), (50, 7));
    }

    #[test]
    fn a_long_command_is_halved_and_only_the_first_half_keeps_the_impulse() {
        let steps = split_usercmd(&cmd(100));
        let got: Vec<_> = steps
            .iter()
            .map(|c| (c.msec, c.impulse, c.weaponselect))
            .collect();
        assert_eq!(got, vec![(50, 7, 3), (50, 0, 0)]);
        // 255 is halved three times, an odd millisecond is lost at every level.
        let steps = split_usercmd(&cmd(255));
        assert!(steps.iter().all(|c| c.msec == 31));
        assert_eq!(steps.len(), 8);
        assert_eq!(steps.iter().filter(|c| c.impulse != 0).count(), 1);
    }

    #[test]
    fn gap_111_pump_time_decays_like_the_other_timers_and_keeps_its_idle_sentinel() {
        // HUD_PostRunCmd's weapon think (client.dll `0x10013d10`): `m_flPumpTime` is lowered by
        // `msec / 1000` and floored at -0.001, except `-9999.0` which is left alone.
        let mut w = WeaponState::default();
        w.weapons.insert(
            25,
            GoldSrcWeaponData {
                m_fl_pump_time: 0.025,
                ..GoldSrcWeaponData::default()
            },
        );
        w.weapons.insert(
            21,
            GoldSrcWeaponData {
                m_fl_pump_time: PUMP_TIME_IDLE,
                ..GoldSrcWeaponData::default()
            },
        );
        w.post_run_cmd(10);
        assert!((w.weapons[&25].m_fl_pump_time - 0.015).abs() < 1e-6);
        w.post_run_cmd(10);
        w.post_run_cmd(10);
        w.post_run_cmd(10);
        assert_eq!(
            w.weapons[&25].m_fl_pump_time, -0.001,
            "floored, not negative drift"
        );
        assert_eq!(w.weapons[&21].m_fl_pump_time, PUMP_TIME_IDLE);
        // A timer already below its floor is raised to it (the original clamps after the
        // subtraction without testing the old value).
        w.weapons.get_mut(&25).unwrap().m_fl_time_weapon_idle = -5.0;
        w.post_run_cmd(10);
        assert_eq!(w.weapons[&25].m_fl_time_weapon_idle, -0.001);
    }

    #[test]
    fn gap_233_the_direction_of_a_water_jump_lives_in_the_clients_playermove() {
        // Neither `HUD_TxferPredictionData` (client.dll `0x100498a0`) nor `CL_RunUsercmd`
        // (hw.dll `0x101ac460`) touches `movedir`. The test kept it in the state of a command
        // before; it belongs to the one `playermove_t`.
        let coll = &NO_COLLISION;
        let physents = PmPhysEnts::default();
        let precache = PrecacheTables::default();
        let ctx = RunCtx {
            coll,
            physents: &physents,
            player_index: 0,
            multiplayer: true,
            movevars: MoveVars::default(),
            server_origin: Vec3::ZERO,
            precache: &precache,
        };
        let mut p = Predictor::new();
        p.movedir = Vec3::new(0.6, -0.8, 0.0);
        let from = LocalState {
            waterjumptime: 1000,
            waterlevel: 1,
            maxspeed: 250.0,
            ..LocalState::default()
        };
        let cmd = GoldSrcUserCmd {
            msec: 10,
            ..GoldSrcUserCmd::default()
        };
        let to = p.run_step(&ctx, &from, &cmd, 1, false, 0, &mut 0.0, &mut 0);
        assert_eq!(to.velocity.truncate(), Vec3::new(0.6, -0.8, 0.0).truncate());
        assert_eq!(p.movedir, Vec3::new(0.6, -0.8, 0.0));
    }

    #[test]
    fn weapon_timers_run_down_to_their_floors() {
        let mut w = WeaponState {
            next_attack: 0.015,
            weapon_id: 7,
            ..WeaponState::default()
        };
        w.weapons.insert(
            7,
            GoldSrcWeaponData {
                m_fl_next_primary_attack: 0.5,
                m_fl_next_secondary_attack: 0.004,
                m_fl_time_weapon_idle: -0.0005,
                m_fl_next_reload: 0.0,
                m_f_next_aim_bonus: -0.99,
                ..GoldSrcWeaponData::default()
            },
        );
        w.post_run_cmd(10);
        assert!((w.next_attack - 0.005).abs() < 1e-6);
        assert!(!w.can_attack());
        w.post_run_cmd(10);
        w.post_run_cmd(10);
        // Floors: -0.001 for the player's timer.
        assert_eq!(w.next_attack, -0.001);
        let d = &w.weapons[&7];
        assert!((d.m_fl_next_primary_attack - 0.47).abs() < 1e-5);
        assert_eq!(d.m_fl_next_secondary_attack, -0.001);
        assert_eq!(d.m_fl_time_weapon_idle, -0.001);
        assert_eq!(d.m_f_next_aim_bonus, -1.0);
    }

    #[test]
    fn a_teleport_is_over_128_units_along_an_axis() {
        // hw.dll `0x101ab760`; the test had the rule of other engines, `maxvelocity` / 20.
        let from = LocalState::default();
        let at = |x: f32, y: f32| LocalState {
            origin: Vec3::new(x, y, 0.0),
            ..LocalState::default()
        };
        assert!(!player_teleported(&from, at(128.0, -128.0).origin));
        assert!(player_teleported(&from, at(0.0, -128.5).origin));
    }

    #[test]
    fn random_stays_in_range() {
        let mut s = 1;
        for _ in 0..1000 {
            let v = random_in(&mut s, 2, 5);
            assert!((2..=5).contains(&v));
        }
    }

    #[test]
    fn finish_uses_to_state_when_timestamps_match_and_survives_non_finite_smooth() {
        let mut p = Predictor::new();
        p.last_origin = Vec3::new(10.0, 0.0, 0.0);
        p.correction_time = 0.05;
        p.settings.smoothtime = f32::INFINITY;
        let from = LocalState {
            origin: Vec3::new(10.0, 0.0, 0.0),
            ..LocalState::default()
        };
        let to = LocalState {
            origin: Vec3::new(20.0, 0.0, 0.0),
            ..LocalState::default()
        };
        let precache = PrecacheTables::default();
        let inp = PredictInputs {
            now: 5.0,
            incoming_acknowledged: 1,
            outgoing_sequence: 2,
            frame: None,
            playernum: 0,
            max_clients: 16,
            precache: &precache,
            movevars: MoveVars::default(),
            max_velocity: 2000.0,
            poses: &[],
            entities: None,
            remote_is_local: false,
            intermission: false,
        };
        p.finish(&inp, &from, &to, 5.0, 5.0, f64::NAN);
        assert_eq!(p.prediction().simorg, Vec3::new(20.0, 0.0, 0.0));
        assert!(p.prediction().simorg.is_finite());
    }

    /// Two calls of hw.dll `0x101ab760` in the middle of a correction, run in an emulator: the
    /// view before, the last two states, the frame time with the times of the two commands, and
    /// the view and the rest of the correction after.
    #[test]
    fn a_correction_ends_on_the_bits_of_the_original() {
        let v = |b: [u32; 3]| Vec3::from_array(b.map(f32::from_bits));
        for (last, a, b, times, view, left) in [
            (
                [0x4367e39d, 0x449613da, 0xc2c76a0d],
                [0x4367b5ca, 0x449601ac, 0xc2ca1bf7],
                [0x436b6f37, 0x44962ff3, 0xc2c9e4aa],
                [0x3f9a78e2a247df1f, 0x40a15a22d5eb20e1, 0x40a15a30125c7205],
                [0x4368ce3f, 0x44961b1e, 0xc2c80e1c],
                0x3fb2fb60f76e0838,
            ),
            (
                [0x4480e241, 0xc305f4c2, 0xc3273e00],
                [0x4480db4a, 0xc3067f9d, 0xc324c03a],
                [0x4480f484, 0xc3047269, 0xc326252b],
                [0x3fb999999999999a, 0x409e43e8e77cf755, 0x409e444f4de35dbb],
                [0x4480f484, 0xc3047269, 0xc326252b],
                0x3e19999998000000,
            ),
        ] {
            let precache = PrecacheTables::default();
            let [frametime, from, to] = times.map(f64::from_bits);
            let inp = PredictInputs {
                now: to,
                incoming_acknowledged: 0,
                outgoing_sequence: 0,
                frame: None,
                playernum: 0,
                max_clients: 32,
                precache: &precache,
                movevars: MoveVars::default(),
                max_velocity: 2000.0,
                poses: &[],
                entities: None,
                remote_is_local: false,
                intermission: false,
            };
            let at = |origin| LocalState {
                origin,
                ..LocalState::default()
            };
            let mut p = Predictor::new();
            p.last_origin = v(last);
            p.correction_time = f64::from(0.1f32);
            p.finish(&inp, &at(v(a)), &at(v(b)), from, to, frametime);
            assert_eq!(p.out.simorg.to_array().map(f32::to_bits), view);
            assert_eq!(p.correction_time.to_bits(), left);
        }
    }

    /// `CL_RunUsercmd` (hw.dll `0x101ac460`) takes no angles back from the movement.
    #[test]
    fn the_angles_stay_those_of_the_servers_frame() {
        let mut to = LocalState {
            angles: Vec3::new(1.0, 2.0, 3.0),
            ..LocalState::default()
        };
        let pm = PlayerMove {
            angles: Vec3::new(10.0, 20.0, 0.0),
            ..PlayerMove::default()
        };
        finish_pmove(&pm, &mut to);
        assert_eq!(to.angles, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn a_belts_basevelocity_moves_the_player_and_stays() {
        // `CL_RunUsercmd` (hw.dll `0x101ac460`) hands the server's `basevelocity` to the movement
        // and takes it back; only the server has `SV_CheckMovingGround`. The test had the
        // server's fold into the velocity on the client.
        let mut pred = Predictor::new();
        let physents = PmPhysEnts::default();
        let ctx = RunCtx {
            coll: &NO_COLLISION,
            physents: &physents,
            player_index: 0,
            multiplayer: true,
            movevars: MoveVars::default(),
            server_origin: Vec3::ZERO,
            precache: &PrecacheTables::default(),
        };
        let mut state = LocalState {
            basevelocity: Vec3::new(100.0, 0.0, 0.0),
            maxspeed: 250.0,
            ..LocalState::default()
        };
        let cmd = GoldSrcUserCmd {
            msec: 10,
            ..GoldSrcUserCmd::default()
        };
        for step in 1..=2u32 {
            state = pred.run_step(&ctx, &state, &cmd, 1, true, 1, &mut 1.0, &mut -1);
            assert_eq!(state.basevelocity.x, 100.0);
            assert_eq!(state.velocity.x, 0.0);
            assert!(
                (state.origin.x - step as f32).abs() < 1e-4,
                "{}",
                state.origin.x
            );
        }
    }

    #[test]
    fn client_pm_world_trace_texture_world_and_rotated_submodel() {
        use cs_assets::bsp::{BspMap, BspModel, Face, Leaf, LightmapAtlas, Node, Plane, TexInfo};
        use cs_assets::wad::DecodedTexture;

        let bsp = BspMap {
            name: "tex_unit".into(),
            skyname: String::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: vec![
                Plane {
                    normal: Vec3::Z,
                    dist: 0.0,
                    plane_type: 2,
                },
                Plane {
                    normal: Vec3::X,
                    dist: 16.0,
                    plane_type: 0,
                },
            ],
            vertices_raw: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(64.0, 0.0, 0.0),
                Vec3::new(64.0, 64.0, 0.0),
                Vec3::new(0.0, 64.0, 0.0),
                Vec3::new(16.0, -32.0, 0.0),
                Vec3::new(16.0, 32.0, 0.0),
                Vec3::new(16.0, 32.0, 64.0),
                Vec3::new(16.0, -32.0, 64.0),
            ],
            visibility: Vec::new(),
            nodes: vec![
                Node {
                    plane: 0,
                    children: [-1, -1],
                    mins: [0; 3],
                    maxs: [0; 3],
                    first_face: 0,
                    num_faces: 1,
                },
                Node {
                    plane: 1,
                    children: [-1, -1],
                    mins: [0; 3],
                    maxs: [0; 3],
                    first_face: 1,
                    num_faces: 1,
                },
            ],
            texinfos: vec![
                TexInfo {
                    s_vec: Vec3::X,
                    s_shift: 0.0,
                    t_vec: Vec3::Y,
                    t_shift: 0.0,
                    miptex: 0,
                    flags: 0,
                },
                TexInfo {
                    s_vec: Vec3::Y,
                    s_shift: 0.0,
                    t_vec: Vec3::Z,
                    t_shift: 0.0,
                    miptex: 1,
                    flags: 0,
                },
            ],
            faces: vec![
                Face {
                    plane: 0,
                    plane_side: 0,
                    first_edge: 0,
                    num_edges: 4,
                    texinfo: 0,
                    styles: [0; 4],
                    lightmap_offset: -1,
                },
                Face {
                    plane: 1,
                    plane_side: 0,
                    first_edge: 4,
                    num_edges: 4,
                    texinfo: 1,
                    styles: [0; 4],
                    lightmap_offset: -1,
                },
            ],
            lighting: Vec::new(),
            clipnodes: Vec::new(),
            leafs: vec![Leaf {
                contents: CONTENTS_EMPTY,
                vis_offset: -1,
                mins: [0; 3],
                maxs: [0; 3],
                first_mark_surface: 0,
                num_mark_surfaces: 0,
                ambient_levels: [0; 4],
            }],
            mark_surfaces: Vec::new(),
            edges: vec![
                [0, 1],
                [1, 2],
                [2, 3],
                [3, 0],
                [4, 5],
                [5, 6],
                [6, 7],
                [7, 4],
            ],
            surf_edges: vec![0, 1, 2, 3, 4, 5, 6, 7],
            models: vec![
                BspModel {
                    mins: Vec3::splat(-64.0),
                    maxs: Vec3::splat(64.0),
                    origin: Vec3::ZERO,
                    head_nodes: [0, -1, -1, -1],
                    vis_leafs: 0,
                    first_face: 0,
                    num_faces: 1,
                },
                BspModel {
                    mins: Vec3::new(-16.0, -32.0, 0.0),
                    maxs: Vec3::new(16.0, 32.0, 64.0),
                    origin: Vec3::ZERO,
                    head_nodes: [1, -1, -1, -1],
                    vis_leafs: 0,
                    first_face: 1,
                    num_faces: 1,
                },
            ],
            textures: vec![
                DecodedTexture {
                    name: "{snow_01".to_string(),
                    width: 16,
                    height: 16,
                    rgba: Vec::new(),
                    alpha_test: false,
                },
                DecodedTexture {
                    name: "duct_door".to_string(),
                    width: 16,
                    height: 16,
                    rgba: Vec::new(),
                    alpha_test: false,
                },
            ],
            lightmap_atlas: LightmapAtlas {
                width: 0,
                height: 0,
                rgba: Vec::new(),
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        };

        let coll = WorldCollision::from_bsp(&bsp);
        let mut physents = PmPhysEnts::default();
        physents.push_physent(world_physent(Some(&coll)));
        physents.push_physent(PhysEnt {
            view: PhysEntView {
                info: 10,
                player: 0,
                origin: Vec3::new(200.0, 0.0, 0.0),
                angles: Vec3::new(0.0, 90.0, 0.0),
                mins: Vec3::ZERO,
                maxs: Vec3::ZERO,
                solid: 4,
                skin: 0,
                rendermode: 0,
                movetype: 7,
                is_brush_model: true,
                model_mins: Vec3::ZERO,
                model_maxs: Vec3::ZERO,
            },
            model: PhysModel::Brush(1),
            hitboxes: None,
        });
        let mut rng = 1u32;
        let mut last_step_seq = 0u64;
        let mut sounds = Vec::new();
        let mut pm_world = ClientPmWorld {
            coll: &coll,
            physents: &physents,
            rng: &mut rng,
            now: 0.0,
            cmd_seq: 1,
            runfuncs: true,
            last_step_emitted_seq: &mut last_step_seq,
            sounds: &mut sounds,
        };

        assert_eq!(
            pm_world
                .trace_texture(0, Vec3::new(16.0, 16.0, 10.0), Vec3::new(16.0, 16.0, -10.0))
                .as_deref(),
            Some("{snow_01")
        );
        assert_eq!(
            pm_world
                .trace_texture(1, Vec3::new(200.0, 32.0, 32.0), Vec3::new(200.0, 0.0, 32.0))
                .as_deref(),
            Some("duct_door")
        );
        assert_eq!(
            pm_world.trace_texture(0, Vec3::new(200.0, 0.0, 10.0), Vec3::new(200.0, 0.0, -10.0)),
            None
        );
    }

    fn flat_floor_world() -> Arc<WorldCollision> {
        use cs_assets::bsp::{BspMap, BspModel, ClipNode, Leaf, LightmapAtlas, Node, Plane};
        use cs_pm::pm::consts::CONTENTS_SOLID;

        let bsp = BspMap {
            name: "flat_floor".into(),
            skyname: String::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: vec![
                // Hull 0 point floor at z = 0
                Plane {
                    normal: Vec3::Z,
                    dist: 0.0,
                    plane_type: 2,
                },
                // Hull 1 standing player floor (mins.z = -36 -> origin.z = 36)
                Plane {
                    normal: Vec3::Z,
                    dist: 36.0,
                    plane_type: 2,
                },
                // Hull 3 ducking player floor (mins.z = -18 -> origin.z = 18)
                Plane {
                    normal: Vec3::Z,
                    dist: 18.0,
                    plane_type: 2,
                },
            ],
            vertices_raw: Vec::new(),
            visibility: Vec::new(),
            nodes: vec![Node {
                plane: 0,
                children: [-1, -2],
                mins: [-4096; 3],
                maxs: [4096; 3],
                first_face: 0,
                num_faces: 0,
            }],
            texinfos: Vec::new(),
            faces: Vec::new(),
            lighting: Vec::new(),
            clipnodes: vec![
                ClipNode {
                    plane: 1,
                    children: [CONTENTS_EMPTY as i16, CONTENTS_SOLID as i16],
                },
                ClipNode {
                    plane: 2,
                    children: [CONTENTS_EMPTY as i16, CONTENTS_SOLID as i16],
                },
            ],
            leafs: vec![
                Leaf {
                    contents: CONTENTS_EMPTY,
                    vis_offset: -1,
                    mins: [0; 3],
                    maxs: [0; 3],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
                Leaf {
                    contents: CONTENTS_SOLID,
                    vis_offset: -1,
                    mins: [0; 3],
                    maxs: [0; 3],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
            ],
            mark_surfaces: Vec::new(),
            edges: Vec::new(),
            surf_edges: Vec::new(),
            models: vec![BspModel {
                mins: Vec3::new(-4096.0, -4096.0, -64.0),
                maxs: Vec3::new(4096.0, 4096.0, 512.0),
                origin: Vec3::ZERO,
                head_nodes: [0, 0, -1, 1],
                vis_leafs: 1,
                first_face: 0,
                num_faces: 0,
            }],
            textures: Vec::new(),
            lightmap_atlas: LightmapAtlas {
                width: 0,
                height: 0,
                rgba: Vec::new(),
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        };
        Arc::new(WorldCollision::from_bsp(&bsp))
    }

    /// `client.dll` `0x10013d10`, with what `0x10047c00` was given last: the draw animation is
    /// sent by `Deploy`, at the end of the command, and at the end of the next one.
    #[test]
    fn a_switch_draws_the_new_weapon_and_the_servers_answer_does_not_draw_it_again() {
        let physents = PmPhysEnts::default();
        let coll = flat_floor_world();
        let mut precache = PrecacheTables::default();
        for (index, name) in [(40, "models/v_knife.mdl"), (41, "models/v_glock18.mdl")] {
            let entry = PrecacheEntry {
                name: name.into(),
                download_size: 0,
                flags: 0,
            };
            precache.models.insert(index, entry);
        }
        let ctx = RunCtx {
            coll: &coll,
            physents: &physents,
            player_index: 0,
            multiplayer: true,
            movevars: MoveVars::default(),
            server_origin: Vec3::ZERO,
            precache: &precache,
        };
        let mut from = LocalState {
            health: 100.0,
            ..LocalState::default()
        };
        for id in [weapon_id::KNIFE, weapon_id::GLOCK18] {
            let slot = GoldSrcWeaponData {
                m_i_id: id,
                m_i_clip: 20,
                m_fl_time_weapon_idle: 5.0,
                ..GoldSrcWeaponData::default()
            };
            from.weapon.weapons.insert(id as u8, slot);
        }
        from.weapon.weapon_id = weapon_id::GLOCK18;
        (from.weapon.weaponanim, from.weapon.viewmodel) = (8, 41);
        (from.weapon.fov, from.maxspeed) = (90.0, 123.0);
        let mut p = Predictor::default();
        p.set_zoom(40.0);
        let run = |p: &mut Predictor, from: &LocalState, select: i32, new: bool| {
            let cmd = GoldSrcUserCmd {
                msec: 10,
                weaponselect: select as u8,
                ..GoldSrcUserCmd::default()
            };
            let (mut time, mut ground) = (1.0, 0);
            let to = p.run_usercmd(&ctx, from, &cmd, 1, new, 7, &mut time, &mut ground);
            let sent: Vec<_> = p
                .drain_view_anims()
                .iter()
                .map(|a| (a.seq, a.body))
                .collect();
            (to, sent)
        };
        // The first command of a life draws the weapon in hand, the next one is quiet.
        let (alive, sent) = run(&mut p, &from, 0, true);
        assert!(
            [(8, 0), (11, 0)].contains(&sent[0]) && sent.len() == 1,
            "{sent:?}"
        );
        assert!((alive.weapon.next_attack - 0.74).abs() < 1e-4);
        assert_eq!((alive.weapon.fov, alive.maxspeed), (40.0, 123.0));
        // A weapon picked in that first command is the one that comes up.
        let mut other = Predictor::default();
        let (picked, _) = run(&mut other, &from, weapon_id::KNIFE, true);
        assert_eq!((picked.weapon.weapon_id, picked.weapon.weaponanim), (29, 3));
        let (_, sent) = run(&mut p, &alive, 0, true);
        assert_eq!(sent, []);

        let (knife, sent) = run(&mut p, &alive, weapon_id::KNIFE, true);
        assert_eq!(sent, [(3, 0), (3, 2)]);
        assert_eq!((knife.weapon.weapon_id, knife.weapon.viewmodel), (29, 40));
        assert!((knife.weapon.next_attack - 0.74).abs() < 1e-4);
        // The replay of the switch gives the same state and sends nothing.
        let (again, sent) = run(&mut p, &alive, weapon_id::KNIFE, false);
        assert_eq!((again.weapon.viewmodel, sent.len()), (40, 0));
        let (next, sent) = run(&mut p, &again, 0, true);
        assert_eq!(sent, [(3, 2)]);
        // The server's answer: the same animation is not started again, another one is.
        let mut answer = next.clone();
        assert_eq!(run(&mut p, &answer, 0, true).1, []);
        answer.weapon.weaponanim = 0;
        assert_eq!(run(&mut p, &answer, 0, true).1, [(0, 2)]);
        // A weapon the server put in the hands comes with the server's animation.
        (answer.weapon.weapon_id, answer.weapon.weaponanim) = (weapon_id::GLOCK18, 11);
        assert_eq!(run(&mut p, &answer, 0, true).1, [(11, 2)]);

        // The client does not know that there is a grenade before it was in hand once: the knife
        // goes away and nothing comes up.
        let grenade = weapon_id::HEGRENADE;
        let slot = GoldSrcWeaponData {
            m_i_id: grenade,
            m_i_clip: -1,
            ..GoldSrcWeaponData::default()
        };
        let mut from = knife.clone();
        from.weapon.weapons.insert(grenade as u8, slot);
        (from.weapon.next_attack, from.weapon.weaponanim) = (0.0, 3);
        from.vuser[3] = Vec3::new(-1.0, 0.0, 0.0);
        let _ = run(&mut p, &from, 0, true);
        let _ = run(&mut p, &from, 0, true);
        let (first, sent) = run(&mut p, &from, grenade, true);
        assert_eq!(sent, []);
        assert_eq!(
            (first.weapon.weapon_id, first.weapon.viewmodel),
            (grenade, 40)
        );
        assert!((first.weapon.next_attack - 0.49).abs() < 1e-4);
        // The knife's animation is started once more for the weapon that is now in hand.
        assert_eq!(run(&mut p, &first, 0, true).1, [(3, 2)]);
        // The server's answer tells of the grenade. From then on it comes up at once.
        let mut answer = first.clone();
        answer.vuser[3] = Vec3::new(12.0, 1.0, 0.0);
        let _ = run(&mut p, &answer, 0, true);
        let _ = run(&mut p, &from, 0, true);
        let (second, sent) = run(&mut p, &from, grenade, true);
        assert_eq!(sent, [(3, 0), (3, 2)]);
        assert!((second.weapon.next_attack - 0.74).abs() < 1e-4);

        // The Glock has two draw animations.
        let drawn: std::collections::BTreeSet<i32> = (0..40)
            .map(|_| {
                run(&mut p, &next, weapon_id::GLOCK18, false)
                    .0
                    .weapon
                    .weaponanim
            })
            .collect();
        assert_eq!(drawn.into_iter().collect::<Vec<_>>(), [8, 11]);
    }

    /// What a demo keeps of a command: the movement's sounds, then the shot, then the animations,
    /// only the first time the command runs, and of the knife no event.
    #[test]
    fn the_calls_for_a_demo_are_in_their_order() {
        use cs_pm::pm::consts::IN_FORWARD;
        let coll = flat_floor_world();
        let mut physents = PmPhysEnts::default();
        physents.push_physent(world_physent(Some(&coll)));
        let ctx = RunCtx {
            coll: &coll,
            physents: &physents,
            player_index: 0,
            multiplayer: true,
            movevars: MoveVars {
                footsteps: true,
                accelerate: 5.0,
                friction: 4.0,
                stopspeed: 75.0,
                maxspeed: 320.0,
                ..MoveVars::default()
            },
            server_origin: Vec3::ZERO,
            precache: &PrecacheTables::default(),
        };
        let run = |weapon: i32, runfuncs: bool| {
            let mut from = LocalState {
                origin: Vec3::new(0.0, 0.0, 36.03125),
                velocity: Vec3::new(250.0, 0.0, 0.0),
                onground: 0,
                health: 100.0,
                ..LocalState::default()
            };
            from.weapon.weapon_id = weapon;
            from.weapon.weaponanim = 1;
            from.weapon.weapons.insert(
                weapon as u8,
                GoldSrcWeaponData {
                    m_i_id: weapon,
                    m_i_clip: 30,
                    ..GoldSrcWeaponData::default()
                },
            );
            let mut p = Predictor {
                last_health: 100.0,
                ..Predictor::default()
            };
            p.log_calls(true);
            p.out.simvel = Vec3::X;
            p.out.usehull = 1;
            let cmd = GoldSrcUserCmd {
                msec: 10,
                buttons: crate::weapons_predict::IN_ATTACK | IN_FORWARD as u16,
                forwardmove: 250.0,
                ..GoldSrcUserCmd::default()
            };
            let (mut time, mut ground) = (1.0, 0);
            p.run_usercmd(&ctx, &from, &cmd, 1, runfuncs, 7, &mut time, &mut ground);
            let calls = p.take_calls();
            let sounds = calls
                .iter()
                .filter(|c| matches!(c, PredictedCall::Sound(_)));
            // The shell still gets every sound itself.
            assert!(p.take_sounds().len() >= sounds.count());
            calls
        };
        let order = |calls: &[PredictedCall]| {
            let mut kinds: Vec<_> = calls
                .iter()
                .map(|c| match c {
                    PredictedCall::Sound(_) => 8,
                    PredictedCall::Event { .. } => 6,
                    PredictedCall::Anim(_) => 7,
                })
                .collect();
            kinds.dedup();
            kinds
        };
        let ak47 = run(weapon_id::AK47, true);
        assert_eq!(order(&ak47), [8, 6, 7], "{ak47:?}");
        assert!(ak47.iter().any(|c| matches!(
            c,
            PredictedCall::Event { velocity, ducking: true, .. } if *velocity == Vec3::X
        )));
        assert_eq!(order(&run(weapon_id::KNIFE, true)), [8, 7]);
        assert_eq!(run(weapon_id::AK47, false), []);
    }

    /// One command on the flat floor, with what it sent to the gun on the screen.
    fn floor_command(
        p: &mut Predictor,
        from: &LocalState,
        cmd: &GoldSrcUserCmd,
        runfuncs: bool,
    ) -> (LocalState, Vec<(i32, i32)>) {
        let coll = flat_floor_world();
        let mut physents = PmPhysEnts::default();
        physents.push_physent(world_physent(Some(&coll)));
        let ctx = RunCtx {
            coll: &coll,
            physents: &physents,
            player_index: 0,
            multiplayer: true,
            movevars: MoveVars::default(),
            server_origin: Vec3::ZERO,
            precache: &PrecacheTables::default(),
        };
        let (mut time, mut ground) = (1.0, 0);
        let to = p.run_usercmd(&ctx, from, cmd, 1, runfuncs, 7, &mut time, &mut ground);
        let anims = p.drain_view_anims();
        (to, anims.iter().map(|a| (a.seq, a.body)).collect())
    }

    /// A living player on the floor with these weapons and 90 rounds, the first one in hand.
    fn armed(weapons: &[i32]) -> LocalState {
        let mut s = LocalState {
            origin: Vec3::new(0.0, 0.0, 36.03125),
            flags: FL_ONGROUND,
            onground: 0,
            usehull: 0,
            health: 100.0,
            ..LocalState::default()
        };
        s.iuser[2] = crate::weapons_predict::PLAYER_CAN_SHOOT;
        s.vuser[3] = Vec3::new(1.0, 90.0, 0.0);
        s.weapon.weapon_id = weapons[0];
        for &id in weapons {
            let slot = GoldSrcWeaponData {
                m_i_id: id,
                m_i_clip: 20,
                ..GoldSrcWeaponData::default()
            };
            s.weapon.weapons.insert(id as u8, slot);
        }
        s
    }

    /// `PM_PlaySound` (hw.dll `0x101ab020`) asks for nothing but a first run.
    #[test]
    fn a_new_command_plays_every_sound_and_a_repeated_one_none() {
        for (runfuncs, expected) in [(true, 2), (false, 0)] {
            let (mut rng, mut last, mut sounds) = (1, 0, Vec::new());
            let mut world = ClientPmWorld {
                coll: &NO_COLLISION,
                physents: &PmPhysEnts::default(),
                rng: &mut rng,
                now: 1.0,
                cmd_seq: 1,
                runfuncs,
                last_step_emitted_seq: &mut last,
                sounds: &mut sounds,
            };
            for sample in ["player/pl_wade1.wav", "player/pl_step1.wav"] {
                world.play_sound(4, sample, 0.5, 0.8, 0, 100);
            }
            assert_eq!(sounds.len(), expected);
        }
    }

    /// client.dll `0x10014c20` gives the gun the flags and the speed the command began with.
    #[test]
    fn the_shot_of_the_command_that_jumps_is_one_from_the_ground() {
        use cs_pm::pm::consts::IN_JUMP;
        let from = armed(&[weapon_id::AK47]);
        let shoot = |buttons: u16| {
            let mut p = Predictor {
                last_health: 100.0,
                ..Predictor::default()
            };
            let cmd = GoldSrcUserCmd {
                msec: 10,
                buttons: crate::weapons_predict::IN_ATTACK | buttons,
                ..GoldSrcUserCmd::default()
            };
            let (to, _) = floor_command(&mut p, &from, &cmd, true);
            let shots = p.take_weapon_events();
            assert_eq!(shots.len(), 1);
            let args = &shots[0].args;
            (to, args.fparam1, args.fparam2, args.iparam1, args.iparam2)
        };
        let (standing, jumping) = (shoot(0), shoot(IN_JUMP as u16));
        assert_ne!(standing.0.flags & FL_ONGROUND, 0);
        assert_eq!(jumping.0.flags & FL_ONGROUND, 0);
        assert!(jumping.0.velocity.z > 200.0, "the movement keeps its speed");
        assert_eq!(
            (standing.1, standing.2, standing.3, standing.4),
            (jumping.1, jumping.2, jumping.3, jumping.4)
        );
    }

    /// `HUD_WeaponsPostThink` (client.dll `0x10013d10`) returns at once without a weapon, so the
    /// first weapon after watching is drawn, and it puts the weapon of a dead player away.
    #[test]
    fn only_commands_with_a_weapon_see_the_player_live_and_die() {
        let cmd = GoldSrcUserCmd {
            msec: 10,
            ..GoldSrcUserCmd::default()
        };
        let mut p = Predictor::default();
        let mut watching = armed(&[weapon_id::USP]);
        watching.weapon.weapon_id = 0;
        assert_eq!(floor_command(&mut p, &watching, &cmd, true).1, []);
        let mut alive = armed(&[weapon_id::USP]);
        let usp = alive.weapon.weapons.get_mut(&16).unwrap();
        (usp.m_f_in_reload, usp.m_fl_time_weapon_idle) = (1, 5.0);
        let (_, sent) = floor_command(&mut p, &alive, &cmd, true);
        assert_eq!(sent.len(), 1, "drawn: {sent:?}");
        assert_eq!(sent[0].1, 0);

        let mut dead = alive.clone();
        dead.health = 0.0;
        dead.weapon.weaponanim = 5;
        let (to, sent) = floor_command(&mut p, &dead, &cmd, true);
        assert_eq!(to.weapon.weapons[&16].m_f_in_reload, 0);
        assert_eq!(sent, [(5, 2)], "the server's animation still settles");
        assert_eq!(p.last_health, 0.0);
    }

    /// client.dll `0x1001b7a0` and `0x1001b900` ask the engine for a random number, not the seed
    /// that the server shares.
    #[test]
    fn the_glocks_animations_are_not_chosen_by_the_shared_seed() {
        use std::collections::BTreeSet;
        let from = armed(&[weapon_id::GLOCK18]);
        let (mut idle, mut reload) = (BTreeSet::new(), BTreeSet::new());
        for n in 1..60_u32 {
            for (buttons, seen) in [(0, &mut idle), (1 << 13, &mut reload)] {
                let mut p = Predictor {
                    last_health: 100.0,
                    ..Predictor::default()
                };
                p.set_chance(n.wrapping_mul(0x9E37_79B9), false);
                let mut from = from.clone();
                from.weapon.weapons.get_mut(&17).unwrap().m_i_clip = 5;
                let cmd = GoldSrcUserCmd {
                    msec: 10,
                    buttons,
                    ..GoldSrcUserCmd::default()
                };
                let (_, sent) = floor_command(&mut p, &from, &cmd, true);
                seen.insert(sent[0].0);
            }
        }
        assert_eq!(idle.into_iter().collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(reload.len(), 2);
    }

    /// `RetireWeapon` (client.dll `0x10012570`): the weapon with the most weight comes up, while
    /// the state names the grenade until the server answers.
    #[test]
    fn the_last_grenade_makes_way_for_the_best_weapon() {
        let mut p = Predictor {
            last_health: 100.0,
            ..Predictor::default()
        };
        let grenade = weapon_id::HEGRENADE;
        let mut from = armed(&[grenade, weapon_id::KNIFE, weapon_id::USP]);
        from.vuser[3].y = 0.0;
        from.weapon.weaponanim = 2;
        p.sent_anim = (2, grenade);
        // The server's word for a grenade that has left the hand.
        from.weapon.weapons.get_mut(&4).unwrap().fuser3 = 1.0;
        let cmd = GoldSrcUserCmd {
            msec: 10,
            ..GoldSrcUserCmd::default()
        };
        let (to, sent) = floor_command(&mut p, &from, &cmd, true);
        // The draw of the USP without a silencer, and once more by the settling rule.
        assert_eq!(sent, [(14, 0), (14, 2)]);
        assert_eq!((to.weapon.weapon_id, to.weapon.weaponanim), (grenade, 14));
        assert!((to.weapon.next_attack - 0.74).abs() < 1e-4);
    }

    /// `frames[].senttime` (hw.dll `0x101a3a40`).
    #[test]
    fn a_command_has_the_time_of_the_frame_that_runs_it() {
        let mut p = Predictor::new();
        p.set_world(Some(flat_floor_world()));
        p.set_now(1.0);
        p.push_cmd(cmd(10));
        let frame = Frame {
            valid: true,
            clientdata: Some(cs_proto48::delta::GoldSrcClientData {
                origin: Vec3::new(0.0, 0.0, 36.03125),
                health: 100.0,
                ..Default::default()
            }),
            sequence: 1,
            ..Frame::default()
        };
        let precache = PrecacheTables::default();
        let mut run = |now: f64| {
            p.update(&PredictInputs {
                now,
                incoming_acknowledged: 0,
                outgoing_sequence: 2,
                frame: Some(&frame),
                playernum: 0,
                max_clients: 4,
                precache: &precache,
                movevars: MoveVars::default(),
                max_velocity: 2000.0,
                poses: &[],
                entities: None,
                remote_is_local: false,
                intermission: false,
            });
            p.cmds.back().expect("the command").created_at
        };
        assert_eq!(run(1.01), 1.01);
        assert_eq!(run(1.02), 1.01, "a second run changes nothing");
    }

    #[test]
    fn both_halves_of_a_long_command_fire() {
        let physents = PmPhysEnts::default();
        let coll = flat_floor_world();
        let ctx = RunCtx {
            coll: &coll,
            physents: &physents,
            player_index: 0,
            multiplayer: true,
            movevars: MoveVars::default(),
            server_origin: Vec3::ZERO,
            precache: &PrecacheTables::default(),
        };
        let ak47 = crate::weapons_predict::weapon_id::AK47;
        let mut from = LocalState {
            health: 100.0,
            ..LocalState::default()
        };
        from.weapon.weapon_id = ak47;
        from.weapon.weapons.insert(
            ak47 as u8,
            GoldSrcWeaponData {
                m_i_id: ak47,
                m_i_clip: 30,
                ..GoldSrcWeaponData::default()
            },
        );
        let long = GoldSrcUserCmd {
            msec: 200,
            buttons: crate::weapons_predict::IN_ATTACK,
            ..GoldSrcUserCmd::default()
        };
        // Four steps of 50 ms; the rifle fires again after 95.5 ms, in the second half.
        for (runfuncs, shots) in [(true, 2), (false, 0)] {
            // Not the first command of a life, which draws the weapon.
            let mut p = Predictor {
                last_health: 100.0,
                ..Predictor::default()
            };
            let (mut time, mut ground) = (1.0, 0);
            let to = p.run_usercmd(&ctx, &from, &long, 1, runfuncs, 7, &mut time, &mut ground);
            assert_eq!(to.weapon.weapons[&(ak47 as u8)].m_i_clip, 28);
            assert_eq!(p.take_weapon_events().len(), shots, "runfuncs {runfuncs}");
            assert!((time - 1.2).abs() < 1e-9);
        }
    }

    #[test]
    fn footstep_prediction_240fps_50ms_rtt_300ms_rhythm_zero_echo_and_silent_walk() {
        use crate::frames::FrameEntity;
        use cs_pm::pm::consts::{IN_DUCK, IN_FORWARD};
        use cs_proto48::delta::GoldSrcClientData;

        let world = flat_floor_world();
        let precache = PrecacheTables::default();
        let mv = MoveVars {
            footsteps: true,
            accelerate: 5.0,
            friction: 4.0,
            stopspeed: 75.0,
            maxspeed: 320.0,
            ..MoveVars::default()
        };

        // Simulates 3.0s at 240 FPS (720 frames) with 50 ms RTT (12 frames ack lag) + extra
        // render-only replay calls inside the RTT window. `server_step_mode`:
        // 0 = exact server flTimeStepSound, 1 = +/-6ms tick jitter, 2 = server omits timer (0).
        let simulate = |buttons: i32, forwardmove: f32, server_step_mode: u8| {
            let mut pred = Predictor::new();
            pred.set_world(Some(Arc::clone(&world)));

            // Authoritative server-side movement state running the same commands 50ms behind.
            let mut srv_state = LocalState {
                origin: Vec3::new(0.0, 0.0, 36.03125),
                velocity: Vec3::ZERO,
                view_ofs: Vec3::new(0.0, 0.0, 17.0),
                flags: FL_ONGROUND,
                movetype: MOVETYPE_WALK,
                onground: 0,
                usehull: 0,
                friction: 1.0,
                gravity: 1.0,
                maxspeed: 250.0,
                health: 100.0,
                ..LocalState::default()
            };
            let mut srv_pm_shared = pm_init(None);
            let mut srv_physents = PmPhysEnts::default();
            srv_physents.push_physent(world_physent(Some(&world)));

            let make_frame =
                |seq: u32, time: f64, st: &LocalState, step_override: Option<i32>| Frame {
                    sequence: seq,
                    valid: true,
                    time,
                    received_time: time,
                    entities: vec![FrameEntity {
                        state: GoldSrcEntityState {
                            number: 1,
                            modelindex: 1,
                            movetype: st.movetype as u8,
                            solid: 3,
                            usehull: st.usehull as u8,
                            friction: st.friction,
                            gravity: st.gravity,
                            origin: st.origin,
                            mins: Vec3::new(-16.0, -16.0, -36.0),
                            maxs: Vec3::new(16.0, 16.0, 36.0),
                            ..GoldSrcEntityState::default()
                        },
                        is_new: false,
                    }],
                    clientdata: Some(GoldSrcClientData {
                        origin: st.origin,
                        velocity: st.velocity,
                        view_ofs: st.view_ofs,
                        flags: st.flags as u32,
                        maxspeed: st.maxspeed,
                        health: st.health,
                        b_in_duck: i32::from(st.b_in_duck),
                        fl_duck_time: st.fl_duck_time,
                        fl_time_step_sound: step_override.unwrap_or(st.fl_time_step_sound),
                        ..GoldSrcClientData::default()
                    }),
                    weapon_data: Default::default(),
                };

            let fps = 240.0f64;
            let dt = 1.0 / fps;
            let rtt_frames: usize = 12; // 12 / 240s = 50.0 ms RTT
            let total_frames: usize = 720; // 3.0 seconds

            let mut in_flight: VecDeque<(u32, f64, GoldSrcUserCmd)> = VecDeque::new();
            let mut current_frame = make_frame(1, 0.0, &srv_state, None);
            let mut frame_seq = 1u32;
            let mut ack_seq = 0u32;
            let mut msec_rem = 0.0f64;
            let mut step_events: Vec<(f64, String)> = Vec::new();
            let mut replay_extra_steps = 0usize;
            let mut last_seq_seen = 0u64;
            let mut srv_rng = 7u32;
            let mut srv_last_step = 0u64;
            let mut srv_sounds = Vec::new();

            for f in 1..=total_frames {
                let now = (f as f64) * dt;
                msec_rem += dt * 1000.0;
                let msec = msec_rem.floor() as u8;
                msec_rem -= f64::from(msec);

                let usercmd = GoldSrcUserCmd {
                    msec,
                    buttons: buttons as u16,
                    forwardmove,
                    ..GoldSrcUserCmd::default()
                };
                let pkt_seq = f as u32;
                pred.set_now(now);
                pred.push_cmd(usercmd.clone());
                pred.packet_sent(pkt_seq, 1, None);
                in_flight.push_back((pkt_seq, now, usercmd));

                // Deliver delayed server frame after 50 ms RTT.
                if in_flight.len() > rtt_frames {
                    let (acked, ack_time, srv_cmd) = in_flight.pop_front().unwrap();
                    let ctx = RunCtx {
                        coll: &world,
                        physents: &srv_physents,
                        player_index: 0,
                        multiplayer: true,
                        movevars: mv,
                        server_origin: Vec3::ZERO,
                        precache: &PrecacheTables::default(),
                    };
                    let mut pm =
                        setup_pmove(&ctx, &srv_state, &srv_cmd, true, ack_time, Vec3::ZERO);
                    {
                        let mut sw = ClientPmWorld {
                            coll: &world,
                            physents: &srv_physents,
                            rng: &mut srv_rng,
                            now: ack_time,
                            cmd_seq: u64::from(acked),
                            runfuncs: true,
                            last_step_emitted_seq: &mut srv_last_step,
                            sounds: &mut srv_sounds,
                        };
                        pm_move(&mut pm, &mut srv_pm_shared, &mut sw, true);
                    }
                    finish_pmove(&pm, &mut srv_state);
                    ack_seq = acked;
                    frame_seq += 1;
                    let step_override = match server_step_mode {
                        1 => Some(
                            (srv_state.fl_time_step_sound + if f % 2 == 0 { 6 } else { -6 }).max(0),
                        ),
                        2 => Some(0),
                        _ => None,
                    };
                    current_frame = make_frame(frame_seq, ack_time, &srv_state, step_override);
                }

                let inp = PredictInputs {
                    now,
                    incoming_acknowledged: ack_seq,
                    outgoing_sequence: pkt_seq + 1,
                    frame: Some(&current_frame),
                    playernum: 0,
                    max_clients: 10,
                    precache: &precache,
                    movevars: mv,
                    max_velocity: 2000.0,
                    poses: &[],
                    entities: None,
                    remote_is_local: false,
                    intermission: false,
                };
                pred.update(&inp);
                for s in pred.take_sounds() {
                    if crate::sound::is_player_footstep_sound(&s.sample) {
                        assert!(
                            pred.last_step_emitted_seq() > last_seq_seen,
                            "step emitted without advancing cmd_seq"
                        );
                        last_seq_seen = pred.last_step_emitted_seq();
                        step_events.push((now, s.sample));
                    }
                }

                // Extra render-only replay call inside the RTT window (no new usercmd): must emit 0 steps.
                pred.update(&inp);
                replay_extra_steps += pred
                    .take_sounds()
                    .into_iter()
                    .filter(|s| crate::sound::is_player_footstep_sound(&s.sample))
                    .count();
            }

            (step_events, replay_extra_steps, pred.prediction().simorg)
        };

        // The step timer is the server's (`clientdata_t::flTimeStepSound`, which
        // `CL_TxferPredictionData` does not carry over), so with one that is always wrong the step
        // falls on a command that has run before and is silent. The test before kept a timer of
        // the client's own and stepped on.
        for mode in [1u8, 2] {
            let (steps, replay_dups, _) = simulate(IN_FORWARD, 250.0, mode);
            assert_eq!((steps.len(), replay_dups), (0, 0), "mode {mode}: {steps:?}");
        }

        // 1. Running at 250 u/s for 3.0s at 240 FPS + 50 ms RTT with the server's exact timer.
        for mode in [0u8] {
            let (steps, replay_dups, final_org) = simulate(IN_FORWARD, 250.0, mode);
            assert_eq!(
                replay_dups, 0,
                "mode {mode}: replay must emit 0 duplicate/echo steps"
            );
            assert!(
                final_org.x > 650.0,
                "mode {mode}: runner should cover ~720u in 3s, got {}",
                final_org.x
            );
            assert!(
                (8..=10).contains(&steps.len()),
                "mode {mode}: expected ~9 footsteps in 3.0s at 300ms cadence, got {} ({steps:?})",
                steps.len()
            );

            // Check exact ~300 ms rhythm and strict alternating left ({2,4}) / right ({1,3}) feet.
            let mut prev_is_left: Option<bool> = None;
            for pair in steps.windows(2) {
                let dt_ms = (pair[1].0 - pair[0].0) * 1000.0;
                assert!(
                    (290.0..=315.0).contains(&dt_ms),
                    "mode {mode}: expected ~300ms step interval, got {dt_ms:.2}ms between {:?} and {:?}",
                    pair[0],
                    pair[1]
                );
            }
            for (_, sample) in &steps {
                let is_left = sample.ends_with("2.wav") || sample.ends_with("4.wav");
                let is_right = sample.ends_with("1.wav") || sample.ends_with("3.wav");
                assert!(is_left ^ is_right, "unexpected step sample {sample}");
                if let Some(prev) = prev_is_left {
                    assert_ne!(
                        is_left, prev,
                        "mode {mode}: footsteps must strictly alternate left/right ({steps:?})"
                    );
                }
                prev_is_left = Some(is_left);
            }
        }

        // 2. +speed walking (250 * 0.52 = 130 u/s <= 150 u/s): 0 footsteps over 3.0s.
        let (walk_steps, walk_dups, walk_org) = simulate(IN_FORWARD, 130.0, 0);
        assert!(
            walk_org.x > 300.0,
            "walker must actually move forward: {}",
            walk_org.x
        );
        assert_eq!(
            walk_steps.len(),
            0,
            "+speed walking <= 150 u/s must be silent: {walk_steps:?}"
        );
        assert_eq!(walk_dups, 0);

        // 3. Crouch-walking (+duck + +forward -> ~46 u/s steady-state <= 150 u/s): 0 footsteps over 3.0s.
        let (duck_steps, duck_dups, duck_org) = simulate(IN_FORWARD | IN_DUCK, 250.0, 0);
        assert!(
            duck_org.x > 100.0,
            "crouch-walker must actually move forward: {}",
            duck_org.x
        );
        assert_eq!(
            duck_steps.len(),
            0,
            "crouch-walking must be silent: {duck_steps:?}"
        );
        assert_eq!(duck_dups, 0);
    }

    #[test]
    fn the_ground_ahead_answers_for_an_even_slope_only() {
        let eye = Vec3::new(100.0, 50.0, 64.0);
        // Heights by the distance ahead, looking along +y.
        let along = |height: &dyn Fn(f32) -> Option<f32>| {
            slope_ahead(eye, 90.0, |top, bottom| {
                assert!((top.x - 100.0).abs() < 1e-3);
                assert_eq!((top.z, bottom.z), (64.0, -96.0));
                height(top.y - 50.0).map(|z| (top.z - z) / 160.0)
            })
        };
        assert_eq!(along(&|_| Some(0.0)), Some(0));
        // A little over 6 in 12 units: six whole units a step.
        assert_eq!(along(&|d| Some(d * 0.52)), Some(6));
        assert_eq!(along(&|d| Some(d * -0.52)), Some(-6));
        // One stair, stairs of two heights, and a hole.
        assert_eq!(along(&|d| Some(if d > 65.0 { 16.0 } else { 0.0 })), None);
        assert_eq!(along(&|d| Some((d / 24.0).floor() * d / 4.0)), None);
        assert_eq!(along(&|d| (d < 90.0).then_some(0.0)), None);
    }
}
