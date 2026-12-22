//! `WalkGame`: a minimal game behind the server engine's [`GameDll`] boundary. Players spawn
//! at the map's spawn points and move with [`step_player_move`]; there are no weapons, rounds
//! or animations. Used by the `--walk-game` CLI flag and engine/mod/relay test harnesses.

use std::cell::RefCell;
use std::collections::BTreeMap;

use cs_assets::bsp::{SpawnPoint, SpawnTeam};
use cs_proto48::delta::{GoldSrcClientData, GoldSrcUserCmd};
use cs_proto48::usermsg::UserMsgRegistry;
use glam::Vec3;

use crate::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, Hull, TraceResult};
use crate::consts::{MOVETYPE_PUSH, MOVETYPE_WALK, SOLID_BSP, SOLID_SLIDEBOX};
use crate::{EdictId, EngineApi, GameDll};

/// `usercmd_t::buttons` bits.
pub mod buttons {
    pub const IN_ATTACK: u16 = 1;
    pub const IN_JUMP: u16 = 2;
    pub const IN_DUCK: u16 = 4;
    pub const IN_USE: u16 = 32;
    pub const IN_ATTACK2: u16 = 2048;
    pub const IN_RELOAD: u16 = 8192;
    pub const IN_SCORE: u16 = 32768;
}

/// `entvars_t::flags` bits.
pub mod ent_flags {
    pub const FL_CLIENT: u32 = 1 << 3;
    pub const FL_ONGROUND: u32 = 1 << 9;
    pub const FL_DUCKING: u32 = 1 << 14;
}

/// Running speed of every player: there are no weapons to slow anyone down.
pub const WALK_MAX_SPEED: f32 = 250.0;

/// `PM_Jump`'s impulse, `sqrt(2 * 800 * 45)`.
pub const PM_JUMP_HEIGHT: f32 = 268.328_16;
pub const VEC_VIEW: f32 = 17.0;
pub const VEC_DUCK_VIEW: f32 = 12.0;
const STOP_EPSILON: f32 = 0.1;
const MAX_CLIP_PLANES: usize = 5;
const OVERCLIP: f32 = 1.0;
const FALL_SAFE_SPEED: f32 = 580.0;
const FALL_FATAL_SPEED: f32 = 1024.0;

const PLAYER_MODEL: &str = "models/player.mdl";
const PLAYER_SKINS: [&str; 8] = [
    "urban", "gsg9", "sas", "gign", "terror", "leet", "arctic", "guerilla",
];
const STANDING_MINS: Vec3 = Vec3::new(-16.0, -16.0, -36.0);
const STANDING_MAXS: Vec3 = Vec3::new(16.0, 16.0, 36.0);
const DUCKED_MINS: Vec3 = Vec3::new(-16.0, -16.0, -18.0);
const DUCKED_MAXS: Vec3 = Vec3::new(16.0, 16.0, 18.0);
const FOV: f32 = 90.0;

/// Classnames of the brush entities players cannot walk through.
const SOLID_BRUSH_CLASSES: [&str; 8] = [
    "func_wall",
    "func_door",
    "func_door_rotating",
    "func_breakable",
    "func_button",
    "func_plat",
    "func_train",
    "func_pushable",
];

/// World queries required by [`step_player_move`].
pub trait MoveWorld {
    fn trace_hull(&self, start: Vec3, end: Vec3, hull: Hull) -> TraceResult;
    fn is_on_ladder(&self, pos: Vec3, hull: Hull) -> bool;
    fn point_contents(&self, point: Vec3, hull: Hull) -> i32;
}

#[derive(Debug, Clone, Copy)]
pub struct MoveParams {
    pub gravity: f32,
    pub accelerate: f32,
    pub air_accelerate: f32,
    pub friction: f32,
    pub stop_speed: f32,
    pub step_size: f32,
    pub max_speed: f32,
}

impl Default for MoveParams {
    fn default() -> Self {
        Self {
            gravity: 800.0,
            accelerate: 5.0,
            air_accelerate: 10.0,
            friction: 4.0,
            stop_speed: 100.0,
            step_size: 18.0,
            max_speed: 320.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MoveInputCmd {
    pub forward: f32,
    pub right: f32,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub jump: bool,
    pub duck: bool,
    pub walk: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct PlayerMoveState {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub view_ofs_z: f32,
    pub on_ground: bool,
    pub ducking: bool,
    pub on_ladder: bool,
    pub noclip: bool,
    pub old_jump_held: bool,
    pub fall_velocity: f32,
    pub step_distance: f32,
    pub fuser2: f32,
}

impl Default for PlayerMoveState {
    fn default() -> Self {
        Self {
            origin: Vec3::new(0.0, 0.0, 64.0),
            velocity: Vec3::ZERO,
            view_ofs_z: VEC_VIEW,
            on_ground: false,
            ducking: false,
            on_ladder: false,
            noclip: false,
            old_jump_held: false,
            fall_velocity: 0.0,
            step_distance: 0.0,
            fuser2: 0.0,
        }
    }
}

impl PlayerMoveState {
    pub fn at_spawn(origin: Vec3) -> Self {
        Self {
            origin,
            view_ofs_z: VEC_VIEW,
            ..Self::default()
        }
    }

    pub fn hull(&self) -> Hull {
        if self.ducking {
            Hull::Crouched
        } else {
            Hull::Standing
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MoveStepEvents {
    pub jumped: bool,
    pub landed: bool,
    pub fall_damage: f32,
    pub footstep: bool,
    pub ladder_step: bool,
}

fn stamina_ratio(fuser2: f32) -> f32 {
    ((100.0 - f64::from(fuser2) * 0.001 * 19.0) * 0.01) as f32
}

pub fn step_player_move<W: MoveWorld + ?Sized>(
    state: &mut PlayerMoveState,
    cmd: &MoveInputCmd,
    weapon_max_speed: f32,
    params: &MoveParams,
    world: &W,
    dt: f32,
) -> MoveStepEvents {
    let mut events = MoveStepEvents::default();

    if state.fuser2 > 0.0 {
        state.fuser2 = (state.fuser2 - dt * 1000.0).max(0.0);
    }

    if state.noclip {
        let yaw = cmd.yaw_deg.to_radians();
        let pitch = cmd.pitch_deg.to_radians();
        let fwd = Vec3::new(
            yaw.cos() * pitch.cos(),
            yaw.sin() * pitch.cos(),
            -pitch.sin(),
        );
        let right = Vec3::new(yaw.sin(), -yaw.cos(), 0.0);
        let mut wish = fwd * cmd.forward + right * cmd.right;
        if cmd.jump {
            wish.z += 1.0;
        }
        if cmd.duck {
            wish.z -= 1.0;
        }
        let spd = if cmd.walk { 180.0 } else { 480.0 };
        state.velocity = if wish.length_squared() > 1e-6 {
            wish.normalize() * spd
        } else {
            Vec3::ZERO
        };
        state.origin += state.velocity * dt;
        state.on_ground = false;
        state.on_ladder = false;
        state.view_ofs_z = VEC_VIEW;
        return events;
    }

    pm_duck(state, cmd.duck, world, dt);
    categorize_position(state, world, &mut events);

    if state.on_ladder {
        pm_ladder_move(state, cmd, world, dt, &mut events);
        state.old_jump_held = cmd.jump;
        return events;
    }

    let mut max_speed = weapon_max_speed.min(params.max_speed);
    if cmd.walk && state.on_ground {
        max_speed *= 0.52;
    }
    if state.ducking {
        max_speed *= 0.333;
    }

    if cmd.jump && state.on_ground && !state.old_jump_held {
        state.on_ground = false;
        state.velocity.z = PM_JUMP_HEIGHT;
        if state.fuser2 > 0.0 {
            state.velocity.z *= stamina_ratio(state.fuser2);
        }
        state.fuser2 = 1_315.789_4;
        state.velocity.z -= params.gravity * 0.5 * dt;
        events.jumped = true;
    }
    state.old_jump_held = cmd.jump;

    let yaw = cmd.yaw_deg.to_radians();
    let forward = Vec3::new(yaw.cos(), yaw.sin(), 0.0);
    let right = Vec3::new(yaw.sin(), -yaw.cos(), 0.0);
    let wish_raw = forward * cmd.forward + right * cmd.right;
    let wish_len = wish_raw.length();
    let wish_dir = if wish_len > 1e-5 {
        wish_raw / wish_len
    } else {
        Vec3::ZERO
    };
    let wish_speed = max_speed * wish_len.min(1.0);
    let prev_pos = state.origin;

    if state.on_ground {
        if state.fuser2 > 0.0 {
            let ratio = stamina_ratio(state.fuser2);
            state.velocity.x *= ratio;
            state.velocity.y *= ratio;
        }
        state.velocity.z = 0.0;
        pm_friction(state, params, dt);
        pm_accelerate(state, wish_dir, wish_speed, params.accelerate, dt);
        state.velocity.z = 0.0;
        if state.velocity.length_squared() > 1e-4 {
            pm_step_slide_move(state, params.step_size, world, dt);
        }
    } else {
        state.velocity.z -= params.gravity * 0.5 * dt;
        pm_air_accelerate(state, wish_dir, wish_speed, params.air_accelerate, dt);
        pm_fly_move(state, world, dt);
        state.velocity.z -= params.gravity * 0.5 * dt;
    }

    if !state.on_ground && state.velocity.z < 0.0 {
        state.fall_velocity = state.fall_velocity.max(-state.velocity.z);
    }

    categorize_position(state, world, &mut events);

    if state.on_ground && !state.ducking && !cmd.walk {
        let horiz_vel = Vec3::new(state.velocity.x, state.velocity.y, 0.0).length();
        if horiz_vel > 135.0 {
            let moved = Vec3::new(
                state.origin.x - prev_pos.x,
                state.origin.y - prev_pos.y,
                0.0,
            )
            .length();
            state.step_distance += moved;
            if state.step_distance >= 108.0 {
                state.step_distance -= 108.0;
                events.footstep = true;
            }
        }
    }

    events
}

fn pm_duck<W: MoveWorld + ?Sized>(
    state: &mut PlayerMoveState,
    want_duck: bool,
    world: &W,
    dt: f32,
) {
    if want_duck {
        if !state.ducking {
            state.ducking = true;
            if state.on_ground {
                state.origin.z -= 18.0;
            } else {
                state.origin.z += 18.0;
            }
        }
    } else if state.ducking {
        let candidate = if state.on_ground {
            state.origin + Vec3::new(0.0, 0.0, 18.0)
        } else {
            state.origin - Vec3::new(0.0, 0.0, 18.0)
        };
        let tr = world.trace_hull(candidate, candidate, Hull::Standing);
        if !tr.start_solid && !tr.all_solid {
            state.ducking = false;
            state.origin = candidate;
        }
    }

    let target_eye = if state.ducking {
        VEC_DUCK_VIEW
    } else {
        VEC_VIEW
    };
    let blend = (dt * 18.0).min(1.0);
    state.view_ofs_z += (target_eye - state.view_ofs_z) * blend;
}

fn categorize_position<W: MoveWorld + ?Sized>(
    state: &mut PlayerMoveState,
    world: &W,
    events: &mut MoveStepEvents,
) {
    state.on_ladder = world.is_on_ladder(state.origin, state.hull());
    if state.on_ladder {
        state.on_ground = false;
        state.fall_velocity = 0.0;
        return;
    }

    if state.velocity.z > 180.0 {
        state.on_ground = false;
        return;
    }

    let down = state.origin - Vec3::new(0.0, 0.0, 2.0);
    let tr = world.trace_hull(state.origin, down, state.hull());
    let was_grounded = state.on_ground;

    if tr.fraction < 1.0 && !tr.all_solid && tr.plane_normal.z >= 0.7 {
        state.on_ground = true;
        if !was_grounded {
            events.landed = true;
            if state.fall_velocity > FALL_SAFE_SPEED {
                let ratio =
                    (state.fall_velocity - FALL_SAFE_SPEED) / (FALL_FATAL_SPEED - FALL_SAFE_SPEED);
                events.fall_damage = (ratio * 100.0).clamp(1.0, 100.0);
            }
            state.fall_velocity = 0.0;
        }
        if !tr.start_solid && tr.fraction > 0.0 {
            state.origin = tr.end_pos;
        }
    } else {
        state.on_ground = false;
    }
}

fn pm_friction(state: &mut PlayerMoveState, params: &MoveParams, dt: f32) {
    let speed = Vec3::new(state.velocity.x, state.velocity.y, 0.0).length();
    if speed < 0.1 {
        state.velocity.x = 0.0;
        state.velocity.y = 0.0;
        return;
    }
    let control = speed.max(params.stop_speed);
    let drop = control * params.friction * dt;
    let new_speed = (speed - drop).max(0.0);
    let scale = new_speed / speed;
    state.velocity.x *= scale;
    state.velocity.y *= scale;
}

fn pm_accelerate(
    state: &mut PlayerMoveState,
    wish_dir: Vec3,
    wish_speed: f32,
    accel: f32,
    dt: f32,
) {
    let current_speed = state.velocity.dot(wish_dir);
    let add_speed = wish_speed - current_speed;
    if add_speed <= 0.0 {
        return;
    }
    let accel_speed = (accel * dt * wish_speed).min(add_speed);
    state.velocity += wish_dir * accel_speed;
}

fn pm_air_accelerate(
    state: &mut PlayerMoveState,
    wish_dir: Vec3,
    wish_speed: f32,
    air_accel: f32,
    dt: f32,
) {
    let capped = wish_speed.min(30.0);
    let current_speed = state.velocity.dot(wish_dir);
    let add_speed = capped - current_speed;
    if add_speed <= 0.0 {
        return;
    }
    let accel_speed = (air_accel * wish_speed * dt).min(add_speed);
    state.velocity += wish_dir * accel_speed;
}

fn pm_ladder_move<W: MoveWorld + ?Sized>(
    state: &mut PlayerMoveState,
    cmd: &MoveInputCmd,
    world: &W,
    dt: f32,
    events: &mut MoveStepEvents,
) {
    let yaw = cmd.yaw_deg.to_radians();
    let pitch = cmd.pitch_deg.to_radians();
    let fwd = Vec3::new(
        yaw.cos() * pitch.cos(),
        yaw.sin() * pitch.cos(),
        -pitch.sin(),
    );
    let right = Vec3::new(yaw.sin(), -yaw.cos(), 0.0);

    if cmd.jump && !state.old_jump_held {
        state.velocity = Vec3::new(yaw.cos() * 200.0, yaw.sin() * 200.0, 220.0);
        state.on_ladder = false;
        pm_fly_move(state, world, dt);
        events.jumped = true;
        return;
    }

    let climb_speed = if cmd.walk { 100.0 } else { 200.0 };
    let mut vel = fwd * (cmd.forward * climb_speed) + right * (cmd.right * climb_speed * 0.75);
    if cmd.forward.abs() < 0.05 && cmd.right.abs() < 0.05 {
        vel = Vec3::ZERO;
    } else if cmd.forward > 0.1 && pitch < 0.3 {
        vel.z = vel.z.max(climb_speed * 0.75);
    }

    let prev = state.origin;
    state.velocity = vel;
    pm_fly_move(state, world, dt);
    state.step_distance += (state.origin - prev).length();
    if state.step_distance >= 85.0 && !cmd.walk {
        state.step_distance -= 85.0;
        events.ladder_step = true;
    }
}

fn pm_fly_move<W: MoveWorld + ?Sized>(state: &mut PlayerMoveState, world: &W, dt: f32) {
    let mut time_left = dt;
    let primal_vel = state.velocity;
    let mut planes = [Vec3::ZERO; MAX_CLIP_PLANES];
    let mut num_planes = 0usize;
    let hull = state.hull();

    for _bump in 0..4 {
        if state.velocity.length_squared() < 1e-6 {
            break;
        }
        let end = state.origin + state.velocity * time_left;
        let tr = world.trace_hull(state.origin, end, hull);

        if tr.all_solid {
            state.velocity = Vec3::ZERO;
            return;
        }
        if tr.fraction > 0.0 {
            state.origin = tr.end_pos;
            num_planes = 0;
        }
        if tr.fraction >= 1.0 {
            break;
        }

        time_left -= time_left * tr.fraction;
        if num_planes >= MAX_CLIP_PLANES {
            state.velocity = Vec3::ZERO;
            break;
        }
        planes[num_planes] = tr.plane_normal;
        num_planes += 1;

        let mut solved = false;
        for i in 0..num_planes {
            let mut v = clip_velocity(state.velocity, planes[i], OVERCLIP);
            let mut ok = true;
            for &pl in &planes[..num_planes] {
                if v.dot(pl) < 0.0 {
                    ok = false;
                    break;
                }
            }
            if ok {
                state.velocity = v;
                solved = true;
                break;
            }
            if num_planes == 2 {
                let crease = planes[0].cross(planes[1]);
                let len_sq = crease.length_squared();
                if len_sq > 1e-6 {
                    let dir = crease / len_sq.sqrt();
                    v = dir * dir.dot(state.velocity);
                    state.velocity = v;
                    solved = true;
                    break;
                }
            }
        }

        if !solved {
            state.velocity = Vec3::ZERO;
            break;
        }

        if state.velocity.dot(primal_vel) <= 0.0 {
            state.velocity = Vec3::ZERO;
            break;
        }
    }
}

fn pm_step_slide_move<W: MoveWorld + ?Sized>(
    state: &mut PlayerMoveState,
    step_size: f32,
    world: &W,
    dt: f32,
) {
    let orig_pos = state.origin;
    let orig_vel = state.velocity;

    pm_fly_move(state, world, dt);
    let down_pos = state.origin;
    let down_vel = state.velocity;

    let hull = state.hull();
    let up_target = orig_pos + Vec3::new(0.0, 0.0, step_size);
    let up_tr = world.trace_hull(orig_pos, up_target, hull);
    if up_tr.all_solid || up_tr.start_solid {
        return;
    }

    state.origin = up_tr.end_pos;
    state.velocity = orig_vel;
    pm_fly_move(state, world, dt);

    let down_target = state.origin - Vec3::new(0.0, 0.0, step_size + 2.0);
    let down_tr = world.trace_hull(state.origin, down_target, hull);
    if !down_tr.all_solid {
        state.origin = down_tr.end_pos;
    }

    let down_dist = (down_pos.x - orig_pos.x).powi(2) + (down_pos.y - orig_pos.y).powi(2);
    let up_dist = (state.origin.x - orig_pos.x).powi(2) + (state.origin.y - orig_pos.y).powi(2);

    if down_dist >= up_dist {
        state.origin = down_pos;
        state.velocity = down_vel;
    } else {
        state.velocity.z = down_vel.z;
    }
}

#[inline]
fn clip_velocity(v: Vec3, normal: Vec3, overbounce: f32) -> Vec3 {
    let backoff = v.dot(normal) * overbounce;
    let mut out = v - normal * backoff;
    if out.x.abs() < STOP_EPSILON {
        out.x = 0.0;
    }
    if out.y.abs() < STOP_EPSILON {
        out.y = 0.0;
    }
    if out.z.abs() < STOP_EPSILON {
        out.z = 0.0;
    }
    out
}

pub fn snap_spawn_to_floor<W: MoveWorld + ?Sized>(raw_spawn: Vec3, world: &W) -> Vec3 {
    let mut start = raw_spawn;
    for lift in [0.0f32, 8.0, 18.0, 36.0] {
        let candidate = raw_spawn + Vec3::new(0.0, 0.0, lift);
        if world.point_contents(candidate, Hull::Standing) != CONTENTS_SOLID {
            start = candidate;
            break;
        }
    }
    let tr = world.trace_hull(start, start - Vec3::new(0.0, 0.0, 128.0), Hull::Standing);
    if !tr.all_solid && tr.fraction < 1.0 {
        tr.end_pos + Vec3::new(0.0, 0.0, 0.5)
    } else {
        start
    }
}

fn touches_ladder(ladders: &[(Vec3, Vec3)], pos: Vec3, hull: Hull) -> bool {
    let ext = hull.half_extents() + Vec3::new(3.0, 3.0, 0.0);
    let (lo, hi) = (pos - ext, pos + ext);
    ladders
        .iter()
        .any(|&(mins, maxs)| lo.cmple(maxs).all() && hi.cmpge(mins).all())
}

pub struct EngineWorld<'a, 'e> {
    eng: &'a EngineApi<'e>,
    player: EdictId,
    ladders: &'a [(Vec3, Vec3)],
    touched: RefCell<Vec<EdictId>>,
}

impl<'a, 'e> EngineWorld<'a, 'e> {
    pub fn new(eng: &'a EngineApi<'e>, player: EdictId, ladders: &'a [(Vec3, Vec3)]) -> Self {
        Self {
            eng,
            player,
            ladders,
            touched: RefCell::new(Vec::new()),
        }
    }

    pub fn into_touched(self) -> Vec<EdictId> {
        self.touched.into_inner()
    }
}

impl MoveWorld for EngineWorld<'_, '_> {
    fn trace_hull(&self, start: Vec3, end: Vec3, hull: Hull) -> TraceResult {
        let hit = self.eng.trace_player_move(self.player, start, end, hull);
        if let Some(ent) = hit.ent
            && ent != self.eng.world()
        {
            let mut touched = self.touched.borrow_mut();
            if !touched.contains(&ent) {
                touched.push(ent);
            }
        }
        hit.trace
    }

    fn is_on_ladder(&self, pos: Vec3, hull: Hull) -> bool {
        touches_ladder(self.ladders, pos, hull)
    }

    fn point_contents(&self, point: Vec3, hull: Hull) -> i32 {
        let c = self.eng.point_contents(point, hull);
        if c == CONTENTS_SOLID {
            return c;
        }
        if self
            .eng
            .trace_player_move(self.player, point, point, hull)
            .trace
            .start_solid
        {
            return CONTENTS_SOLID;
        }
        match self.eng.point_contents_ents(point) {
            CONTENTS_EMPTY => c,
            in_entity => in_entity,
        }
    }
}

#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum WorldQuery {
    Trace { start: Vec3, end: Vec3, hull: Hull },
    Contents { point: Vec3, hull: Hull },
    Snap(Vec3),
}

#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum WorldAnswer {
    Trace(TraceResult),
    Contents(i32),
    Snap(Vec3),
}

pub struct WalkGame {
    spawns: Vec<SpawnPoint>,
    ladders: Vec<(Vec3, Vec3)>,
    params: MoveParams,
    player_model: u16,
    players: BTreeMap<u8, PlayerMoveState>,
    #[cfg(feature = "test-hooks")]
    queries: Vec<WorldQuery>,
    #[cfg(feature = "test-hooks")]
    answers: Vec<WorldAnswer>,
    #[cfg(feature = "test-hooks")]
    touches: Vec<(EdictId, EdictId)>,
}

impl WalkGame {
    pub fn new(params: MoveParams) -> Self {
        Self {
            spawns: Vec::new(),
            ladders: Vec::new(),
            params,
            player_model: 0,
            players: BTreeMap::new(),
            #[cfg(feature = "test-hooks")]
            queries: Vec::new(),
            #[cfg(feature = "test-hooks")]
            answers: Vec::new(),
            #[cfg(feature = "test-hooks")]
            touches: Vec::new(),
        }
    }

    pub fn is_on_ladder(&self, pos: Vec3, hull: Hull) -> bool {
        touches_ladder(&self.ladders, pos, hull)
    }

    pub fn spawns(&self) -> &[SpawnPoint] {
        &self.spawns
    }

    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn query_world(&mut self, query: WorldQuery) {
        self.queries.push(query);
    }

    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn take_answers(&mut self) -> Vec<WorldAnswer> {
        std::mem::take(&mut self.answers)
    }

    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn touches(&self) -> &[(EdictId, EdictId)] {
        &self.touches
    }

    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn set_player_origin(&mut self, slot: u8, origin: Vec3) -> bool {
        let Some(state) = self.players.get_mut(&slot) else {
            return false;
        };
        state.origin = origin;
        state.velocity = Vec3::ZERO;
        true
    }
}

fn brush_model_number(model: &str) -> Option<usize> {
    model
        .strip_prefix('*')?
        .parse::<usize>()
        .ok()
        .filter(|&n| n > 0)
}

fn team_spawns(spawns: &[SpawnPoint], slot: u8) -> Vec<&SpawnPoint> {
    let (team, other) = if slot.is_multiple_of(2) {
        (SpawnTeam::CounterTerrorist, SpawnTeam::Terrorist)
    } else {
        (SpawnTeam::Terrorist, SpawnTeam::CounterTerrorist)
    };
    let of = |t: SpawnTeam| -> Vec<&SpawnPoint> { spawns.iter().filter(|s| s.team == t).collect() };
    let candidates = of(team);
    if candidates.is_empty() {
        of(other)
    } else {
        candidates
    }
}

fn spawn_for(spawns: &[SpawnPoint], slot: u8) -> Option<&SpawnPoint> {
    let candidates = team_spawns(spawns, slot);
    if candidates.is_empty() {
        return None;
    }
    Some(candidates[usize::from(slot / 2) % candidates.len()])
}

fn free_spawn_for(
    spawns: &[SpawnPoint],
    slot: u8,
    occupied: impl Fn(&SpawnPoint) -> bool,
) -> Option<&SpawnPoint> {
    team_spawns(spawns, slot)
        .into_iter()
        .find(|s| !occupied(s))
        .or_else(|| spawn_for(spawns, slot))
}

pub fn usercmd_to_move_input(cmd: &GoldSrcUserCmd, max_speed: f32) -> MoveInputCmd {
    MoveInputCmd {
        forward: (cmd.forwardmove / max_speed).clamp(-1.0, 1.0),
        right: (cmd.sidemove / max_speed).clamp(-1.0, 1.0),
        yaw_deg: cmd.viewangles.y,
        pitch_deg: cmd.viewangles.x,
        jump: cmd.buttons & buttons::IN_JUMP != 0,
        duck: cmd.buttons & buttons::IN_DUCK != 0,
        walk: false,
    }
}

impl GameDll for WalkGame {
    fn usermsgs(&self) -> UserMsgRegistry {
        UserMsgRegistry::cs16_default()
    }

    fn server_activate(&mut self, eng: &mut EngineApi<'_>) {
        let models = std::iter::once(PLAYER_MODEL.to_string()).chain(
            PLAYER_SKINS
                .iter()
                .map(|m| format!("models/player/{m}/{m}.mdl")),
        );
        for name in models {
            match eng.precache_model(&name) {
                Ok(index) if name == PLAYER_MODEL => self.player_model = index,
                Ok(_) => {}
                Err(err) if name == PLAYER_MODEL => {
                    self.player_model = 0;
                    tracing::error!(
                        model = PLAYER_MODEL,
                        ?err,
                        "player model not precached; players get model index 0 and are invisible"
                    );
                }
                Err(err) => tracing::error!(model = %name, ?err, "model not precached"),
            }
        }
    }

    fn server_deactivate(&mut self, _eng: &mut EngineApi<'_>) {
        self.players.clear();
        self.spawns.clear();
        self.ladders.clear();
    }

    fn spawn_entity(
        &mut self,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        classname: &str,
        keys: &[(String, String)],
    ) -> bool {
        let Some(vars) = eng.ent(id) else {
            return false;
        };
        let team = match classname {
            "info_player_start" => Some(SpawnTeam::CounterTerrorist),
            "info_player_deathmatch" => Some(SpawnTeam::Terrorist),
            _ => None,
        };
        if let Some(team) = team {
            if keys.iter().any(|(k, _)| k == "origin") {
                self.spawns.push(SpawnPoint {
                    position: vars.origin,
                    yaw_deg: vars.angles.y,
                    team,
                });
            }
            return false;
        }
        let solid = SOLID_BRUSH_CLASSES.contains(&classname);
        if !solid && classname != "func_ladder" {
            return false;
        }
        if brush_model_number(&vars.model).is_none() {
            return false;
        }
        if solid {
            if let Some(v) = eng.ent_mut(id) {
                v.solid = SOLID_BSP;
                v.movetype = MOVETYPE_PUSH;
                v.velocity = Vec3::ZERO;
            }
            eng.link_entity(id, false);
            return true;
        }
        let origin = vars.origin;
        if vars.maxs != vars.mins {
            self.ladders.push((origin + vars.mins, origin + vars.maxs));
        }
        false
    }

    fn client_connect(&mut self, _eng: &mut EngineApi<'_>, _slot: u8) -> Result<(), String> {
        Ok(())
    }

    fn client_put_in_server(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        let (origin, yaw) = {
            let player = eng.client_edict(slot);
            let world = EngineWorld::new(eng, player, &self.ladders);
            let taken = |spawn: &SpawnPoint| {
                let hit =
                    eng.trace_player_move(player, spawn.position, spawn.position, Hull::Standing);
                hit.trace.start_solid
                    && hit.ent.is_some_and(|e| {
                        e != eng.world()
                            && eng
                                .ent(e)
                                .is_some_and(|v| v.flags & ent_flags::FL_CLIENT != 0)
                    })
            };
            match free_spawn_for(&self.spawns, slot, taken) {
                Some(spawn) => (snap_spawn_to_floor(spawn.position, &world), spawn.yaw_deg),
                None => (Vec3::ZERO, 0.0),
            }
        };
        self.players.insert(slot, PlayerMoveState::at_spawn(origin));
        let model = if slot.is_multiple_of(2) {
            "gign"
        } else {
            "leet"
        };
        eng.set_client_key(slot, "model", model);

        let id = eng.client_edict(slot);
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.origin = origin;
        v.velocity = Vec3::ZERO;
        v.v_angle = Vec3::new(0.0, yaw, 0.0);
        v.angles = Vec3::new(0.0, yaw, 0.0);
        v.modelindex = self.player_model;
        v.solid = SOLID_SLIDEBOX;
        v.movetype = MOVETYPE_WALK;
        v.health = 100.0;
        v.flags = ent_flags::FL_CLIENT;
        v.mins = STANDING_MINS;
        v.maxs = STANDING_MAXS;
        v.size = STANDING_MAXS - STANDING_MINS;
        v.view_ofs = Vec3::new(0.0, 0.0, VEC_VIEW);
        v.max_speed = WALK_MAX_SPEED;
        v.fov = FOV;
    }

    fn client_disconnect(&mut self, _eng: &mut EngineApi<'_>, slot: u8) {
        self.players.remove(&slot);
    }

    fn client_command(&mut self, _eng: &mut EngineApi<'_>, _slot: u8, _argv: &[String]) {}

    fn client_userinfo_changed(&mut self, _eng: &mut EngineApi<'_>, _slot: u8) {}

    fn run_usercmd(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        cmd: &GoldSrcUserCmd,
        _random_seed: u32,
    ) {
        if cmd.msec == 0 {
            return;
        }
        let Some(state) = self.players.get_mut(&slot) else {
            return;
        };
        let input = usercmd_to_move_input(cmd, WALK_MAX_SPEED);
        let dt = f32::from(cmd.msec) / 1000.0;
        let id = eng.client_edict(slot);
        let world = EngineWorld::new(eng, id, &self.ladders);
        step_player_move(state, &input, WALK_MAX_SPEED, &self.params, &world, dt);
        for other in world.touched.into_inner() {
            eng.player_touched(id, other);
        }

        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.v_angle = cmd.viewangles;
        v.angles.y = v.v_angle.y;
        v.origin = state.origin;
        v.velocity = state.velocity;
        v.view_ofs.z = state.view_ofs_z;
        v.flags &= !(ent_flags::FL_ONGROUND | ent_flags::FL_DUCKING);
        if state.on_ground {
            v.flags |= ent_flags::FL_ONGROUND;
        }
        if state.ducking {
            v.flags |= ent_flags::FL_DUCKING;
            v.mins = DUCKED_MINS;
            v.maxs = DUCKED_MAXS;
        } else {
            v.mins = STANDING_MINS;
            v.maxs = STANDING_MAXS;
        }
        v.size = v.maxs - v.mins;
    }

    #[cfg(feature = "test-hooks")]
    fn touch(&mut self, _eng: &mut EngineApi<'_>, toucher: EdictId, other: EdictId) {
        self.touches.push((toucher, other));
    }

    #[cfg(not(feature = "test-hooks"))]
    fn start_frame(&mut self, _eng: &mut EngineApi<'_>, _frametime: f32) {}

    #[cfg(feature = "test-hooks")]
    fn start_frame(&mut self, eng: &mut EngineApi<'_>, _frametime: f32) {
        if self.queries.is_empty() {
            return;
        }
        let world = EngineWorld::new(eng, eng.client_edict(0), &self.ladders);
        for query in self.queries.drain(..) {
            self.answers.push(match query {
                WorldQuery::Trace { start, end, hull } => {
                    WorldAnswer::Trace(world.trace_hull(start, end, hull))
                }
                WorldQuery::Contents { point, hull } => {
                    WorldAnswer::Contents(world.point_contents(point, hull))
                }
                WorldQuery::Snap(raw) => WorldAnswer::Snap(snap_spawn_to_floor(raw, &world)),
            });
        }
    }

    fn update_client_data(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> GoldSrcClientData {
        let Some(v) = eng.ent(eng.client_edict(slot)) else {
            return GoldSrcClientData::default();
        };
        GoldSrcClientData {
            origin: v.origin,
            velocity: v.velocity,
            view_ofs: v.view_ofs,
            flags: v.flags,
            health: v.health,
            maxspeed: WALK_MAX_SPEED,
            fov: FOV,
            waterlevel: 0,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(x: f32, team: SpawnTeam) -> SpawnPoint {
        SpawnPoint {
            position: Vec3::new(x, 0.0, 0.0),
            yaw_deg: 0.0,
            team,
        }
    }

    fn spawn_x(spawns: &[SpawnPoint], slot: u8) -> Option<f32> {
        spawn_for(spawns, slot).map(|s| s.position.x)
    }

    #[test]
    fn spawns_alternate_teams_and_wrap() {
        let spawns = [
            spawn(1.0, SpawnTeam::Terrorist),
            spawn(10.0, SpawnTeam::CounterTerrorist),
            spawn(2.0, SpawnTeam::Terrorist),
            spawn(20.0, SpawnTeam::CounterTerrorist),
        ];
        let xs: Vec<_> = (0..6).map(|slot| spawn_x(&spawns, slot)).collect();
        assert_eq!(xs, [10.0, 1.0, 20.0, 2.0, 10.0, 1.0].map(Some).to_vec());
    }

    #[test]
    fn spawns_of_one_team_serve_both_teams() {
        let spawns = [
            spawn(1.0, SpawnTeam::Terrorist),
            spawn(2.0, SpawnTeam::Terrorist),
        ];
        let xs: Vec<_> = (0..4).map(|slot| spawn_x(&spawns, slot)).collect();
        assert_eq!(xs, [1.0, 1.0, 2.0, 2.0].map(Some).to_vec());
    }

    #[test]
    fn a_taken_spawn_is_skipped_for_the_next_free_one_of_the_team() {
        let spawns = [
            spawn(10.0, SpawnTeam::CounterTerrorist),
            spawn(20.0, SpawnTeam::CounterTerrorist),
            spawn(30.0, SpawnTeam::CounterTerrorist),
        ];
        let x = |taken: &[f32], slot| {
            free_spawn_for(&spawns, slot, |s| taken.contains(&s.position.x)).map(|s| s.position.x)
        };
        assert_eq!(x(&[], 4), Some(10.0));
        assert_eq!(x(&[10.0], 4), Some(20.0));
        assert_eq!(x(&[10.0, 20.0], 0), Some(30.0));
        assert_eq!(x(&[10.0, 20.0, 30.0], 2), Some(20.0));
    }

    #[test]
    fn no_spawns_give_no_spawn() {
        assert_eq!(spawn_x(&[], 0), None);
        assert_eq!(spawn_x(&[], 1), None);
    }

    #[test]
    fn usercmd_maps_to_move_input() {
        let cmd = GoldSrcUserCmd {
            forwardmove: 130.0,
            sidemove: -500.0,
            buttons: buttons::IN_JUMP | buttons::IN_DUCK,
            viewangles: Vec3::new(10.0, 90.0, 0.0),
            ..Default::default()
        };
        let m = usercmd_to_move_input(&cmd, 250.0);
        assert!((m.forward - 0.52).abs() < 1e-6);
        assert_eq!(m.right, -1.0);
        assert_eq!(
            (m.yaw_deg, m.pitch_deg, m.jump, m.duck),
            (90.0, 10.0, true, true)
        );
        assert!(!m.walk);
    }
}
