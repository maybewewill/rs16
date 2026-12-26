//! `func_plat` (`CFuncPlat`) with its trigger, `func_platrot` (`CFuncPlatRot`) and `func_train`
//! (`CFuncTrain`) with its `path_corner`, ported from retail `mp.dll` (build 10210; addresses at
//! the functions).

use cs_engine::consts::{
    MOVETYPE_NONE, MOVETYPE_PUSH, SOLID_BBOX, SOLID_BSP, SOLID_NOT, SOLID_TRIGGER,
};
use cs_engine::{EdictId, EngineApi, EntVars};
use glam::Vec3;

use crate::GameState;
use crate::entity::{GameEntity, UseType, attach, take_damage_of, with_entity};
use crate::player::{self, DEAD_NO, dmg};
use crate::targets::{find_by_targetname, fire_targets};
use crate::toggle::{axis_dir, linear_move, linear_move_done};
use crate::world::{atof, atof_byte, brush_model_number};

const SF_PLAT_TOGGLE: u32 = 1;
const SF_CORNER_WAITFORTRIG: u32 = 1;
const SF_CORNER_TELEPORT: u32 = 2;
const SF_CORNER_FIREONCE: u32 = 4;
/// `SF_TRAIN_WAIT_RETRIGGER`: the train stands still until it is used.
const SF_TRAIN_WAIT_RETRIGGER: u32 = 1;
/// `SF_TRAIN_PASSABLE`.
const SF_TRAIN_PASSABLE: u32 = 8;
/// Corners a train may go through at the same moment. Corners in a ring without a way between them
/// have no end: the original goes round until its stack is full.
const CORNERS_AT_ONCE: u32 = 100;
/// `CHAN_STATIC` (the movement sound of a plat or train) and `CHAN_WEAPON` (its stop sound).
const CHAN_STATIC: u8 = 6;
const CHAN_WEAPON: u8 = 1;

/// `CBasePlatTrain::Precache` `m_bMoveSnd` table (`pev->noise`); 0 and anything past the table
/// is `common/null.wav`, silence that is sent like any other sound (`CWorld` precaches it).
fn plat_move_sound(code: u8) -> &'static str {
    match code {
        1 => "plats/bigmove1.wav",
        2 => "plats/bigmove2.wav",
        3 => "plats/elevmove1.wav",
        4 => "plats/elevmove2.wav",
        5 => "plats/elevmove3.wav",
        6 => "plats/freightmove1.wav",
        7 => "plats/freightmove2.wav",
        8 => "plats/heavymove1.wav",
        9 => "plats/rackmove1.wav",
        10 => "plats/railmove1.wav",
        11 => "plats/squeekmove1.wav",
        12 => "plats/talkmove1.wav",
        13 => "plats/talkmove2.wav",
        _ => "common/null.wav",
    }
}

/// `CBasePlatTrain::Precache` `m_bStopSnd` table (`pev->noise1`).
fn plat_stop_sound(code: u8) -> &'static str {
    match code {
        1 => "plats/bigstop1.wav",
        2 => "plats/bigstop2.wav",
        3 => "plats/freightstop1.wav",
        4 => "plats/heavystop2.wav",
        5 => "plats/rackstop1.wav",
        6 => "plats/railstop1.wav",
        7 => "plats/squeekstop1.wav",
        8 => "plats/talkstop1.wav",
        _ => "common/null.wav",
    }
}

/// The `movesnd` / `stopsnd` / `volume` keys of `CBasePlatTrain::KeyValue` and the sounds they
/// pick (`m_volume` defaults to 0.85 at `Spawn`).
#[derive(Clone, Copy)]
struct PlatSounds {
    movement: &'static str,
    stop: &'static str,
    volume: f32,
}

impl Default for PlatSounds {
    fn default() -> Self {
        Self {
            movement: "common/null.wav",
            stop: "common/null.wav",
            volume: 0.85,
        }
    }
}

impl PlatSounds {
    /// Reads the keys and precaches what they name (`CBasePlatTrain::Precache` `0x100919D0`).
    fn from_keys(eng: &mut EngineApi<'_>, keys: &[(String, String)]) -> Self {
        let volume = key_str(keys, "volume").map_or(0.0, atof);
        let sounds = Self {
            movement: plat_move_sound(key_str(keys, "movesnd").map_or(0, atof_byte)),
            stop: plat_stop_sound(key_str(keys, "stopsnd").map_or(0, atof_byte)),
            volume: if volume == 0.0 { 0.85 } else { volume },
        };
        for s in [sounds.movement, sounds.stop] {
            if s != "common/null.wav" {
                let _ = eng.precache_sound(s);
            }
        }
        sounds
    }

    fn play(&self, eng: &mut EngineApi<'_>, id: EdictId, channel: u8, sample: &str) {
        eng.emit_sound(
            id,
            channel,
            sample,
            self.volume,
            player::ATTN_NORM,
            player::PITCH_NORM,
        );
    }

    /// `EMIT_SOUND(ENT(pev), CHAN_STATIC, pev->noise, m_volume, ATTN_NORM)` when it starts to
    /// move.
    fn start_moving(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.play(eng, id, CHAN_STATIC, self.movement);
    }

    /// `STOP_SOUND(CHAN_STATIC, pev->noise)`.
    fn stop_moving(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        eng.stop_sound(id, CHAN_STATIC, self.movement);
    }

    /// `EMIT_SOUND(ENT(pev), CHAN_WEAPON, pev->noise1, m_volume, ATTN_NORM)` (a plat arriving).
    fn arrived(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.play(eng, id, CHAN_WEAPON, self.stop);
    }

    /// `EMIT_SOUND(ENT(pev), CHAN_VOICE, pev->noise1, m_volume, ATTN_NORM)` (a train stopping).
    fn train_stopped(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.play(eng, id, player::CHAN_VOICE, self.stop);
    }
}

fn key_str<'a>(keys: &'a [(String, String)], name: &str) -> Option<&'a str> {
    keys.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// `SOLID_BSP`, or its box for a mover without a brush model (as tests make them).
pub(crate) fn mover_solid(v: &EntVars) -> u8 {
    if brush_model_number(&v.model).is_some() {
        SOLID_BSP
    } else {
        SOLID_BBOX
    }
}

/// `SET_MODEL` for a brush.
fn set_brush_model(eng: &mut EngineApi<'_>, id: EdictId) {
    let model = eng.ent(id).map(|v| v.model.clone()).unwrap_or_default();
    if !model.is_empty() {
        eng.set_model(id, &model);
    }
}

/// `m_toggle_state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PlatState {
    AtTop,
    #[default]
    AtBottom,
    GoingUp,
    GoingDown,
}

/// `func_plat` (`CFuncPlat`, vtable `0x100E44A8`) and, with angles, `func_platrot`
/// (`CFuncPlatRot`, `0x100E46AC`).
#[derive(Default, Clone)]
pub(crate) struct FuncPlat {
    /// `m_vecPosition1` (top) and `m_vecPosition2`.
    pos1: Vec3,
    pos2: Vec3,
    speed: f32,
    state: PlatState,
    /// The use function is `PlatUse` (a named plat; one that is not a toggle forgets it when
    /// it has been used once).
    usable: bool,
    sounds: PlatSounds,
    /// `IsTogglePlat` of a `func_trackchange`: always.
    always_toggle: bool,
    /// `m_end` and `m_start` of a `func_platrot`.
    rotation: Option<(Vec3, Vec3)>,
}

impl FuncPlat {
    fn is_toggle(&self, eng: &EngineApi<'_>, id: EdictId) -> bool {
        self.always_toggle
            || eng
                .ent(id)
                .is_some_and(|v| v.spawnflags & SF_PLAT_TOGGLE != 0)
    }

    /// `CFuncPlatRot::RotMove`, part of its `GoUp` and `GoDown`: it turns to `angles` in the
    /// time the way takes.
    fn rot_move(eng: &mut EngineApi<'_>, id: EdictId, angles: Vec3) {
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        let delta = angles - v.angles;
        let time = (v.nextthink - v.ltime) as f32;
        if time >= 0.1 {
            v.avelocity = delta / time;
        } else {
            v.avelocity = delta;
            v.nextthink = v.ltime + 1.0;
        }
    }

    /// `GoUp` (`0x1008F8C0`, `0x1008F960`).
    fn go_up(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.sounds.start_moving(eng, id);
        self.state = PlatState::GoingUp;
        if linear_move(eng, id, self.pos1, self.speed) {
            self.hit_top(eng, id);
        }
        if let Some((end, _)) = self.rotation {
            Self::rot_move(eng, id, end);
        }
    }

    /// `GoDown` (`0x1008F630`, `0x1008F6D0`).
    fn go_down(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.sounds.start_moving(eng, id);
        self.state = PlatState::GoingDown;
        if linear_move(eng, id, self.pos2, self.speed) {
            self.hit_bottom(eng, id);
        }
        if let Some((_, start)) = self.rotation {
            Self::rot_move(eng, id, start);
        }
    }

    fn stop_turning(eng: &mut EngineApi<'_>, id: EdictId, angles: Vec3) {
        if let Some(v) = eng.ent_mut(id) {
            v.avelocity = Vec3::ZERO;
            v.angles = angles;
        }
    }

    /// `HitTop` (`0x1008FE00`, `0x1008FED0`): unless it is a toggle it goes down after 3 s.
    fn hit_top(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.sounds.stop_moving(eng, id);
        self.sounds.arrived(eng, id);
        self.state = PlatState::AtTop;
        if !self.is_toggle(eng, id)
            && let Some(v) = eng.ent_mut(id)
        {
            v.nextthink = v.ltime + 3.0;
        }
        if let Some((end, _)) = self.rotation {
            Self::stop_turning(eng, id, end);
        }
    }

    /// `HitBottom` (`0x1008FB50`, `0x1008FBF0`).
    fn hit_bottom(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.sounds.stop_moving(eng, id);
        self.sounds.arrived(eng, id);
        self.state = PlatState::AtBottom;
        if let Some((_, start)) = self.rotation {
            Self::stop_turning(eng, id, start);
        }
    }

    /// `PlatSpawnInsideTrigger` (`0x10091760`, `CPlatTrigger::SpawnInsideTrigger`): the trigger
    /// that calls the plat, a box over the way of its upper side.
    fn spawn_trigger(&self, eng: &mut EngineApi<'_>, plat: EdictId) {
        let Some((origin, mins, maxs, size)) =
            eng.ent(plat).map(|v| (v.origin, v.mins, v.maxs, v.size))
        else {
            return;
        };
        // `CREATE_ENTITY`: it has no classname.
        let Some(id) = eng.create_entity("") else {
            return;
        };
        attach(eng, id, Box::new(PlatTrigger { plat }));
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_TRIGGER;
            v.movetype = MOVETYPE_NONE;
            v.origin = origin;
        }
        // The original adds to the upper corner as well where it means to subtract.
        let mut tmin = mins + Vec3::new(25.0, 25.0, 0.0);
        let mut tmax = maxs + Vec3::new(25.0, 25.0, 8.0);
        tmin.z = tmax.z - (self.pos1.z - self.pos2.z + 8.0);
        if size.x <= 50.0 {
            tmin.x = (mins.x + maxs.x) * 0.5;
            tmax.x = tmin.x + 1.0;
        }
        if size.y <= 50.0 {
            tmin.y = (mins.y + maxs.y) * 0.5;
            tmax.y = tmin.y + 1.0;
        }
        eng.set_size(id, tmin, tmax);
    }

    /// `Setup` (`0x10092450`), `Precache` (`0x10091D10`) and `Spawn` (`0x10092690`).
    fn spawn_plat(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) {
        let height = key_str(keys, "height").map_or(0.0, atof);
        self.speed = key_str(keys, "speed").map_or(0.0, atof);
        if self.speed == 0.0 {
            self.speed = 150.0;
        }
        if let Some(v) = eng.ent_mut(id) {
            v.angles = Vec3::ZERO;
            v.solid = mover_solid(v);
            v.movetype = MOVETYPE_PUSH;
        }
        set_brush_model(eng, id);
        let Some((origin, size, named)) = eng
            .ent(id)
            .map(|v| (v.origin, v.size, !v.targetname.is_empty()))
        else {
            return;
        };
        self.pos1 = origin;
        self.pos2 = origin;
        self.pos2.z = if height == 0.0 {
            origin.z - size.z + 8.0
        } else {
            origin.z - height
        };
        self.sounds = PlatSounds::from_keys(eng, keys);
        if !self.is_toggle(eng, id) {
            self.spawn_trigger(eng, id);
        }
        self.usable = named;
        if named {
            eng.set_origin(id, self.pos1);
            self.state = PlatState::AtTop;
        } else {
            eng.set_origin(id, self.pos2);
            self.state = PlatState::AtBottom;
        }
    }
}

impl GameEntity for FuncPlat {
    fn classname(&self) -> &'static str {
        "func_plat"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.spawn_plat(eng, id, keys);
        true
    }

    /// `CPlatTrigger::Touch` (`0x10092E20`).
    fn stood_on(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        match self.state {
            PlatState::AtBottom => self.go_up(eng, id),
            PlatState::AtTop => {
                // "Delay going down".
                if let Some(v) = eng.ent_mut(id) {
                    v.nextthink = v.ltime + 1.0;
                }
            }
            PlatState::GoingUp | PlatState::GoingDown => {}
        }
    }

    /// `PlatUse` (`0x10091960`).
    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        if !self.usable {
            return;
        }
        if self.is_toggle(eng, id) {
            if !use_type.should_toggle(self.state == PlatState::AtBottom) {
                return;
            }
            match self.state {
                PlatState::AtTop => self.go_down(eng, id),
                PlatState::AtBottom => self.go_up(eng, id),
                PlatState::GoingUp | PlatState::GoingDown => {}
            }
        } else {
            self.usable = false;
            if self.state == PlatState::AtTop {
                self.go_down(eng, id);
            }
        }
    }

    /// `LinearMoveDone`, then `CallHitTop` or `CallHitBottom`; at the top `CallGoDown`.
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        match self.state {
            PlatState::GoingUp => {
                linear_move_done(eng, id, self.pos1);
                self.hit_top(eng, id);
            }
            PlatState::GoingDown => {
                linear_move_done(eng, id, self.pos2);
                self.hit_bottom(eng, id);
            }
            PlatState::AtTop => self.go_down(eng, id),
            PlatState::AtBottom => {}
        }
    }

    /// `Blocked` (`0x1008EA50`): "Hurt the blocker a little", then back.
    fn blocked(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        take_damage_of(g, eng, other, Some(id), Some(id), 1.0, dmg::CRUSH);
        self.sounds.stop_moving(eng, id);
        match self.state {
            PlatState::GoingUp => self.go_down(eng, id),
            PlatState::GoingDown => self.go_up(eng, id),
            PlatState::AtTop | PlatState::AtBottom => {}
        }
    }
}

/// `CPlatTrigger` (vtable `0x100E45AC`): calls the plat it lies over.
#[derive(Clone)]
struct PlatTrigger {
    /// `m_pPlatform`.
    plat: EdictId,
}

impl GameEntity for PlatTrigger {
    fn classname(&self) -> &'static str {
        ""
    }

    fn spawn(&mut self, _: &mut EngineApi<'_>, _: EdictId, _: &[(String, String)]) -> bool {
        true
    }

    fn touch(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, _id: EdictId, other: EdictId) {
        let player = player::player_slot(g, eng, other).is_some()
            && eng
                .ent(other)
                .is_some_and(|v| v.deadflag == DEAD_NO && v.health > 0.0);
        if player {
            with_entity(g, eng, self.plat, |e, _, eng| e.stood_on(eng, self.plat));
        }
    }
}

/// `func_platrot` (`CFuncPlatRot`): a plat that turns on its way.
#[derive(Default, Clone)]
pub(crate) struct FuncPlatRot(FuncPlat);

impl FuncPlatRot {
    /// The part of `CFuncTrackChange::Spawn` (`0x10092760`) that is the plat's: always a toggle,
    /// at the top unless `SF_TRACK_STARTBOTTOM`, and without a way of its own with
    /// `SF_TRACK_DONT_MOVE`.
    pub(crate) fn spawn_track_change(
        &mut self,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        keys: &[(String, String)],
    ) {
        self.0.always_toggle = true;
        self.spawn(eng, id, keys);
        self.0.usable = true;
        let flags = eng.ent(id).map_or(0, |v| v.spawnflags);
        if flags & 0x10 != 0 {
            self.0.pos2.z = self.0.pos1.z;
        }
        let (end, start) = self.0.rotation.unwrap_or_default();
        let (state, origin, angles) = if flags & 8 != 0 {
            (PlatState::AtBottom, self.0.pos2, start)
        } else {
            (PlatState::AtTop, self.0.pos1, end)
        };
        self.0.state = state;
        eng.set_origin(id, origin);
        if let Some(v) = eng.ent_mut(id) {
            v.angles = angles;
        }
    }

    /// Whether it stands at the top, or `None` on its way.
    pub(crate) fn at_top(&self) -> Option<bool> {
        match self.0.state {
            PlatState::AtTop => Some(true),
            PlatState::AtBottom => Some(false),
            PlatState::GoingUp | PlatState::GoingDown => None,
        }
    }
}

impl GameEntity for FuncPlatRot {
    fn classname(&self) -> &'static str {
        "func_platrot"
    }

    /// `Spawn` (`0x100926F0`) and `SetupRotation` (`0x100925B0`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.0.spawn_plat(eng, id, keys);
        let rotation = key_str(keys, "rotation").map_or(0.0, atof);
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        let (start, end) = if rotation == 0.0 {
            (Vec3::ZERO, Vec3::ZERO)
        } else {
            v.movedir = axis_dir(v.spawnflags);
            (v.angles, v.angles + v.movedir * rotation)
        };
        if !v.targetname.is_empty() {
            v.angles = end;
        }
        self.0.rotation = Some((end, start));
        true
    }

    fn stood_on(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.0.stood_on(eng, id);
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        self.0.use_(g, eng, id, activator, caller, use_type, value);
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.0.think(g, eng, id);
    }

    fn blocked(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        self.0.blocked(g, eng, id, other);
    }
}

/// Waypoint for `func_train` (`path_corner`, `CPathCorner`).
#[derive(Default, Clone)]
pub struct PathCorner {
    pub(crate) target: String,
    pub(crate) speed: f32,
    /// `m_flWait` (`GetDelay` of a corner): how long a train waits here, -1 for ever.
    pub(crate) wait: f32,
    /// `pev->message`: the targets a passing train fires.
    pub(crate) message: String,
}

impl GameEntity for PathCorner {
    fn classname(&self) -> &'static str {
        "path_corner"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.target = key_str(keys, "target").unwrap_or("").to_string();
        self.speed = key_str(keys, "speed").map(atof).unwrap_or(0.0);
        self.wait = key_str(keys, "wait").map(atof).unwrap_or(0.0);
        self.message = key_str(keys, "message").unwrap_or("").to_string();
        if let Some(v) = eng.ent_mut(id) {
            if v.target.is_empty() {
                v.target = self.target.clone();
            }
            v.speed = self.speed;
            v.movetype = MOVETYPE_NONE;
            v.solid = SOLID_NOT;
        }
        true
    }

    fn path_corner(&mut self) -> Option<&mut PathCorner> {
        Some(self)
    }
}

/// `func_train` (`CFuncTrain`, vtable `0x100E47C0`).
#[derive(Default, Clone)]
pub(crate) struct FuncTrain {
    /// `m_pevCurrentTarget`: the corner it is at or heads for.
    current: Option<EdictId>,
    /// `pev->enemy`: the same corner, for a use that stops the train.
    enemy: Option<EdictId>,
    /// `m_flWait`: the wait of that corner.
    wait: f32,
    /// `m_activated`.
    activated: bool,
    /// `m_vecFinalDest` while it moves (its think is `LinearMoveDone`, then `Wait`); otherwise
    /// the think is `Next`.
    dest: Option<Vec3>,
    start: Vec3,
    sounds: PlatSounds,
    /// `m_flActivateFinished`: `Blocked` hurts at most every 0.5 s.
    blocked_until: f64,
    /// Corners it went through since its last think or use.
    at_once: u32,
}

impl FuncTrain {
    /// `pTarg->pev->origin - (pev->mins + pev->maxs) * 0.5`.
    fn corner_origin(eng: &EngineApi<'_>, train: EdictId, corner: EdictId) -> Option<Vec3> {
        let t = eng.ent(train)?;
        Some(eng.ent(corner)?.origin - (t.mins + t.maxs) * 0.5)
    }

    fn stop_sounds(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.sounds.stop_moving(eng, id);
        self.sounds.train_stopped(eng, id);
    }

    /// `Next` (`0x100910D0`): to the next corner, with the speed of the one it leaves.
    fn next(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let target = eng.ent(id).map(|v| v.target.clone()).unwrap_or_default();
        let corner = find_by_targetname(eng, None, &target).filter(|_| !target.is_empty());
        let Some(corner) = corner else {
            self.stop_sounds(eng, id);
            return;
        };
        self.wait = eng
            .private_mut::<Box<dyn GameEntity>>(corner)
            .and_then(|e| e.path_corner())
            .map_or(0.0, |c| c.wait);
        let left = self
            .current
            .and_then(|c| eng.ent(c))
            .map_or(0.0, |v| v.speed);
        let (next, flags) = eng
            .ent(corner)
            .map(|v| (v.target.clone(), v.spawnflags))
            .unwrap_or_default();
        self.current = Some(corner);
        self.enemy = Some(corner);
        let dest = Self::corner_origin(eng, id, corner).unwrap_or_default();
        let teleport = flags & SF_CORNER_TELEPORT != 0;
        if !teleport {
            self.sounds.stop_moving(eng, id);
            self.sounds.start_moving(eng, id);
        }
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.target = next;
        // "Don't copy speed from target if it is 0 (uninitialized)".
        if left != 0.0 {
            v.speed = left;
        }
        let speed = v.speed;
        if teleport {
            v.effects |= player::EF_NOINTERP;
            eng.set_origin(id, dest);
            self.wait(g, eng, id);
        } else {
            v.effects &= !player::EF_NOINTERP;
            self.dest = Some(dest);
            if linear_move(eng, id, dest, speed) {
                self.wait(g, eng, id);
            }
        }
    }

    /// `Wait` (`0x10093800`): the corner's `message` fires, then the train waits for a use or
    /// for the corner's time.
    fn wait(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.dest = None;
        if let Some(corner) = self.current {
            let message = eng
                .private_mut::<Box<dyn GameEntity>>(corner)
                .and_then(|e| e.path_corner().map(|c| c.message.clone()))
                .unwrap_or_default();
            if !message.is_empty() {
                let me = Some(id);
                fire_targets(g, eng, &message, me, me, UseType::Toggle, 0.0);
            }
            let flags = eng.ent(corner).map_or(0, |v| v.spawnflags);
            if flags & SF_CORNER_FIREONCE != 0
                && let Some(c) = eng
                    .private_mut::<Box<dyn GameEntity>>(corner)
                    .and_then(|e| e.path_corner())
            {
                c.message.clear();
            }
            let Some(v) = eng.ent_mut(id) else {
                return;
            };
            if flags & SF_CORNER_WAITFORTRIG != 0 || v.spawnflags & SF_TRAIN_WAIT_RETRIGGER != 0 {
                v.spawnflags |= SF_TRAIN_WAIT_RETRIGGER;
                v.nextthink = 0.0;
                self.stop_sounds(eng, id);
                return;
            }
        }
        if self.wait == 0.0 {
            self.at_once += 1;
            if self.at_once < CORNERS_AT_ONCE {
                self.next(g, eng, id);
            } else if let Some(v) = eng.ent_mut(id) {
                v.nextthink = v.ltime + 0.1;
            }
            return;
        }
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = v.ltime + f64::from(self.wait);
        }
        self.stop_sounds(eng, id);
    }
}

impl GameEntity for FuncTrain {
    fn classname(&self) -> &'static str {
        "func_train"
    }

    /// `Spawn` (`0x10092A10`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.sounds = PlatSounds::from_keys(eng, keys);
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        if v.speed == 0.0 {
            v.speed = 100.0;
        }
        if v.dmg == 0.0 {
            v.dmg = 2.0;
        }
        self.start = v.origin;
        v.movetype = MOVETYPE_PUSH;
        v.solid = if v.spawnflags & SF_TRAIN_PASSABLE != 0 {
            SOLID_NOT
        } else {
            mover_solid(v)
        };
        set_brush_model(eng, id);
        eng.set_origin(id, self.start);
        true
    }

    /// `Activate` (`0x1008E860`): the train jumps to its first corner. One without a name sets
    /// off, a named one waits for a use.
    fn activate(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.activated {
            return;
        }
        self.activated = true;
        let target = eng.ent(id).map(|v| v.target.clone()).unwrap_or_default();
        let Some(first) = find_by_targetname(eng, None, &target) else {
            return;
        };
        let next = eng.ent(first).map(|v| v.target.clone()).unwrap_or_default();
        self.current = Some(first);
        if let Some(pos) = Self::corner_origin(eng, id, first) {
            eng.set_origin(id, pos);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.target = next;
            if v.targetname.is_empty() {
                v.nextthink = v.ltime + 0.1;
            } else {
                v.spawnflags |= SF_TRAIN_WAIT_RETRIGGER;
            }
        }
    }

    /// `Use` (`0x10093690`): starts and stops it, whatever the use type.
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        // "Pop back to last target if it's available".
        let back = self
            .enemy
            .and_then(|e| eng.ent(e))
            .map(|v| v.targetname.clone());
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        self.at_once = 0;
        v.spawnflags ^= SF_TRAIN_WAIT_RETRIGGER;
        if v.spawnflags & SF_TRAIN_WAIT_RETRIGGER == 0 {
            // "Move toward my target".
            self.next(g, eng, id);
        } else {
            if let Some(back) = back {
                v.target = back;
            }
            v.nextthink = 0.0;
            v.velocity = Vec3::ZERO;
            self.sounds.train_stopped(eng, id);
        }
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.at_once = 0;
        if let Some(dest) = self.dest {
            linear_move_done(eng, id, dest);
            self.wait(g, eng, id);
        } else {
            self.next(g, eng, id);
        }
    }

    /// `Blocked` (`0x1008ECB0`).
    fn blocked(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        let now = eng.time();
        if now < self.blocked_until {
            return;
        }
        self.blocked_until = now + 0.5;
        let damage = eng.ent(id).map_or(0.0, |v| v.dmg);
        take_damage_of(g, eng, other, Some(id), Some(id), damage, dmg::CRUSH);
    }

    /// `Restart` (`0x10092010`): back to where the map has it. Its way, its target and its
    /// velocity stay, so a train on the move goes on from there.
    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.current = None;
        self.activated = false;
        eng.set_origin(id, self.start);
    }
}
