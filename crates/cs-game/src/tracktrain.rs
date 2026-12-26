//! `func_tracktrain` (`CFuncTrackTrain`), the `path_track` nodes it runs on (`CPathTrack`) and
//! its `func_traincontrols` (`CFuncTrainControls`), ported from retail `mp.dll` (build 10210;
//! addresses at the functions). Not ported: `OverrideReset` and `NearestPath` (they run only
//! after a level change or for a `func_trackchange`).

use cs_engine::consts::{
    FL_ALWAYSTHINK, FL_ONGROUND, FL_ONTRAIN, MOVETYPE_NONE, MOVETYPE_PUSH, SOLID_NOT, SOLID_TRIGGER,
};
use cs_engine::event_flags::{FEV_RELIABLE, FEV_UPDATE};
use cs_engine::{EdictId, EngineApi};
use cs_pm::pm::consts::{IN_BACK, IN_FORWARD, IN_JUMP};
use glam::Vec3;

use crate::GameState;
use crate::entity::{
    FCAP_DIRECTIONAL_USE, GameEntity, UseType, object_caps_of, on_controls_of, use_entity,
    util_remove,
};
use crate::menus::atoi;
use crate::player::{ATTN_NORM, PITCH_NORM};
use crate::targets::{find_by_targetname, fire_targets};
use crate::world::atof;

pub(crate) const SF_PATH_DISABLED: u32 = 1 << 0;
const SF_PATH_FIREONCE: u32 = 1 << 1;
/// The alternate path is the one a train running backwards takes.
const SF_PATH_ALTREVERSE: u32 = 1 << 2;
/// A train that passes loses its controls.
const SF_PATH_DISABLE_TRAIN: u32 = 1 << 3;
/// Set while the path is switched to its `altpath`.
const SF_PATH_ALTERNATE: u32 = 1 << 15;

const SF_TRACKTRAIN_NOPITCH: u32 = 1 << 0;
/// A player cannot take the controls, and the nodes set the speed.
const SF_TRACKTRAIN_NOCONTROL: u32 = 1 << 1;
const SF_TRACKTRAIN_FORWARDONLY: u32 = 1 << 2;
const SF_TRACKTRAIN_PASSABLE: u32 = 1 << 3;

const CHAN_ITEM: u8 = 3;
const CHAN_STATIC: u8 = 6;

/// `path_track` (`CPathTrack`): a node of a track.
#[derive(Debug, Clone, Default)]
pub struct PathTrack {
    /// `m_altName` (`altpath`).
    alt_name: String,
    /// `pev->message`: fired by a train that passes; `pev->netname`: by one that stops at this
    /// end of the track.
    message: String,
    netname: String,
    /// `m_pnext`, `m_pprevious`, `m_paltpath`.
    next: Option<EdictId>,
    previous: Option<EdictId>,
    alt_path: Option<EdictId>,
}

/// What the train's walk needs of a node.
struct Node {
    origin: Vec3,
    flags: u32,
    next: Option<EdictId>,
    previous: Option<EdictId>,
    alt_path: Option<EdictId>,
}

impl Node {
    fn read(eng: &mut EngineApi<'_>, id: EdictId) -> Option<Self> {
        let (origin, flags) = eng.ent(id).map(|v| (v.origin, v.spawnflags))?;
        let track = with_track(eng, id, |t| (t.next, t.previous, t.alt_path))?;
        Some(Self {
            origin,
            flags,
            next: track.0,
            previous: track.1,
            alt_path: track.2,
        })
    }

    /// `GetNext` (`0x1008DA20`).
    fn get_next(&self) -> Option<EdictId> {
        let alternate = self.flags & (SF_PATH_ALTERNATE | SF_PATH_ALTREVERSE) == SF_PATH_ALTERNATE;
        self.alt_path.filter(|_| alternate).or(self.next)
    }

    /// `GetPrevious` (`0x1008DA50`).
    fn get_previous(&self) -> Option<EdictId> {
        let both = SF_PATH_ALTERNATE | SF_PATH_ALTREVERSE;
        self.alt_path
            .filter(|_| self.flags & both == both)
            .or(self.previous)
    }
}

fn with_track<R>(
    eng: &mut EngineApi<'_>,
    id: EdictId,
    f: impl FnOnce(&mut PathTrack) -> R,
) -> Option<R> {
    eng.private_mut::<Box<dyn GameEntity>>(id)
        .and_then(|e| e.path_track())
        .map(f)
}

/// `ValidPath(ppath, testFlag)` (`0x1008E770`): `test` leaves out the disabled nodes.
fn valid_path(eng: &EngineApi<'_>, path: Option<EdictId>, test: bool) -> Option<EdictId> {
    path.filter(|&p| {
        eng.ent(p)
            .is_some_and(|v| !test || v.spawnflags & SF_PATH_DISABLED == 0)
    })
}

/// `Project(pstart, pend, origin, dist)`: `dist` past `end`, on the line from `start`.
fn project(eng: &EngineApi<'_>, start: Option<EdictId>, end: Vec3, dist: f32) -> Option<Vec3> {
    let start = start.and_then(|s| eng.ent(s))?.origin;
    Some(end + crate::bullets::normalize_reciprocal(end - start) * dist)
}

/// `CPathTrack::LookAhead` (`0x1008DBC0`): moves `origin` by `dist` along the track from node
/// `from` and returns the node it has passed last; `None` at the end of the track. With `move_`
/// disabled nodes end it as well, without it `origin` runs on past the end.
fn look_ahead(
    eng: &mut EngineApi<'_>,
    from: EdictId,
    origin: &mut Vec3,
    dist: f32,
    move_: bool,
) -> Option<EdictId> {
    let mut current = from;
    let mut pos = *origin;
    if dist < 0.0 {
        // Travelling backwards along the path.
        let mut left = -dist;
        while left > 0.0 {
            let node = Node::read(eng, current)?;
            let dir = node.origin - pos;
            let length = dir.length();
            if length == 0.0 {
                let Some(previous) = valid_path(eng, node.get_previous(), move_) else {
                    if !move_ && let Some(p) = project(eng, node.get_next(), node.origin, left) {
                        *origin = p;
                    }
                    return None;
                };
                current = previous;
            } else if length > left {
                *origin = pos + dir * (left / length);
                return Some(current);
            } else {
                left -= length;
                pos = node.origin;
                *origin = pos;
                current = valid_path(eng, node.get_previous(), move_)?;
            }
        }
    } else {
        let mut left = dist;
        while left > 0.0 {
            let node = Node::read(eng, current)?;
            let Some(next) = valid_path(eng, node.get_next(), move_) else {
                if !move_ && let Some(p) = project(eng, node.get_previous(), node.origin, left) {
                    *origin = p;
                }
                return None;
            };
            let next_node = Node::read(eng, next)?;
            let dir = next_node.origin - pos;
            let length = dir.length();
            if length == 0.0 && valid_path(eng, next_node.get_next(), move_).is_none() {
                // "HACK -- up against a dead end"
                return (left != dist).then_some(current);
            }
            if length > left {
                *origin = pos + dir * (left / length);
                return Some(current);
            }
            left -= length;
            pos = next_node.origin;
            current = next;
            *origin = pos;
        }
    }
    *origin = pos;
    Some(current)
}

impl GameEntity for PathTrack {
    fn classname(&self) -> &'static str {
        "path_track"
    }

    fn path_track(&mut self) -> Option<&mut PathTrack> {
        Some(self)
    }

    /// `KeyValue` (`0x1008DB50`) and `Spawn` (`0x1008E660`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        for (key, value) in keys {
            match key.as_str() {
                "altpath" => self.alt_name.clone_from(value),
                "message" => self.message.clone_from(value),
                "netname" => self.netname.clone_from(value),
                _ => {}
            }
        }
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_TRIGGER;
        }
        eng.set_size(id, Vec3::splat(-8.0), Vec3::splat(8.0));
        true
    }

    /// `Activate` (`0x1008D880`) and `SetPrevious` (`0x1008E5F0`): links the named nodes.
    fn activate(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some((name, target)) = eng
            .ent(id)
            .map(|v| (v.targetname.clone(), v.target.clone()))
        else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let link = |eng: &mut EngineApi<'_>, to: &str| {
            let node = find_by_targetname(eng, None, to)?;
            // "Back around to the first": the node the other one's `altpath` names is not its
            // previous one.
            with_track(eng, node, |t| {
                if t.alt_name != name {
                    t.previous = Some(id);
                }
            })?;
            Some(node)
        };
        if !target.is_empty() {
            self.next = link(eng, &target);
        }
        if !self.alt_name.is_empty() {
            let alt = self.alt_name.clone();
            self.alt_path = link(eng, &alt);
        }
    }

    /// `Use` (`0x1008E6D0`): switches between the two paths, or the node on and off.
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
        let flag = if self.alt_path.is_some() {
            SF_PATH_ALTERNATE
        } else {
            SF_PATH_DISABLED
        };
        if let Some(v) = eng.ent_mut(id)
            && use_type.should_toggle(v.spawnflags & flag == 0)
        {
            v.spawnflags ^= flag;
        }
    }
}

/// The think function of a train.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TrainThink {
    #[default]
    None,
    Find,
    Next,
    DeadEnd,
}

/// `func_tracktrain` (`CFuncTrackTrain`, vtable `0x100E41D8`).
#[derive(Default, Clone)]
pub(crate) struct FuncTrackTrain {
    /// `m_ppath`: the node it has passed last.
    path: Option<EdictId>,
    /// `m_length` (`wheels`), `m_height`, `m_speed` (the full speed), `m_startSpeed`.
    length: f32,
    height: f32,
    max_speed: f32,
    start_speed: f32,
    /// `m_controlMins`, `m_controlMaxs`.
    control_mins: Vec3,
    control_maxs: Vec3,
    /// `pev->oldorigin`: where the map has it.
    spawn_origin: Vec3,
    /// `m_soundPlaying`, `m_sounds`, `m_flVolume`, `pev->noise`.
    sound_playing: bool,
    sounds: i32,
    volume: f32,
    noise: &'static str,
    /// `m_flBank`, `m_oldSpeed`.
    bank: f32,
    old_speed: f32,
    /// `m_usAdjustPitch`.
    event: u16,
    think: TrainThink,
}

/// `UTIL_AngleDistance` (`0x100B7890`).
fn angle_distance(next: f32, cur: f32) -> f32 {
    let delta = next - cur;
    if delta < -180.0 {
        delta + 360.0
    } else if delta > 180.0 {
        delta - 360.0
    } else {
        delta
    }
}

/// `UTIL_AngleMod` of the game.
fn angle_mod(a: f32) -> f32 {
    if a < 0.0 {
        a + (360 * (1 - (a / -360.0) as i32)) as f32
    } else if a >= 360.0 {
        a - (360 * (a / 360.0) as i32) as f32
    } else {
        a
    }
}

/// `CFuncTrackTrain::Fix`: an angle in 0 to 360.
fn fix_angle(mut a: f32) -> f32 {
    while a < 0.0 {
        a += 360.0;
    }
    while a > 360.0 {
        a -= 360.0;
    }
    a
}

impl FuncTrackTrain {
    /// `NextThink(ltime + delay, alwaysThink)`.
    fn next_think(eng: &mut EngineApi<'_>, id: EdictId, delay: f32, always: bool) {
        if let Some(v) = eng.ent_mut(id) {
            if always {
                v.flags |= FL_ALWAYSTHINK;
            } else {
                v.flags &= !FL_ALWAYSTHINK;
            }
            v.nextthink = f64::from(v.ltime as f32 + delay);
        }
    }

    fn event(&self, eng: &mut EngineApi<'_>, id: EdictId, flags: i32, params: i32, stop: bool) {
        eng.playback_event(
            flags,
            Some(id),
            self.event,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            0.0,
            0.0,
            params,
            0,
            false,
            stop,
        );
    }

    /// `StopSound` (`0x10092CB0`).
    fn stop_sound(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.sound_playing && !self.noise.is_empty() {
            let params = (self.sounds & 7) << 12;
            self.event(eng, id, FEV_UPDATE | FEV_RELIABLE, params, true);
            let brake = "plats/ttrain_brake1.wav";
            eng.emit_sound(id, CHAN_ITEM, brake, self.volume, ATTN_NORM, 100);
        }
        self.sound_playing = false;
    }

    /// `UpdateSound` (`0x10092FE0`): the pitch follows the speed.
    fn update_sound(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.noise.is_empty() {
            return;
        }
        let speed = eng.ent(id).map_or(0.0, |v| v.speed);
        let pitch = speed.abs() * 140.0 / 1000.0 + 60.0;
        if self.sound_playing {
            let params = ((self.sounds & 7) << 12)
                | (((pitch / 10.0) as i32 & 0x3F) << 6)
                | ((self.volume * 40.0) as i32 & 0x3F);
            self.event(eng, id, FEV_UPDATE, params, false);
        } else {
            let start = "plats/ttrain_start1.wav";
            eng.emit_sound(id, CHAN_ITEM, start, self.volume, ATTN_NORM, 100);
            eng.emit_sound(
                id,
                CHAN_STATIC,
                self.noise,
                self.volume,
                ATTN_NORM,
                pitch as i32 as u8,
            );
            self.sound_playing = true;
        }
    }

    /// `Find` (`0x1008F270`): puts the train on its first node.
    fn find(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        let target = eng.ent(id).map(|v| v.target.clone()).unwrap_or_default();
        // `Instance` of anything but a `path_track` is null.
        self.path = find_by_targetname(eng, None, &target)
            .filter(|&p| with_track(eng, p, |_| ()).is_some());
        let Some(path) = self.path else {
            return;
        };
        let Some(node) = eng.ent(path).map(|v| v.origin) else {
            return;
        };
        let up = Vec3::new(0.0, 0.0, self.height);
        let mut look = node;
        look_ahead(eng, path, &mut look, self.length, false);
        let mut angles = crate::intro::vec_to_angles(look - node);
        // "The train actually points west".
        angles.y += 180.0;
        if let Some(v) = eng.ent_mut(id) {
            if v.spawnflags & SF_TRACKTRAIN_NOPITCH != 0 {
                angles.x = 0.0;
            }
            v.angles = angles;
        }
        eng.set_origin(id, node + up);
        Self::next_think(eng, id, 0.1, false);
        self.think = TrainThink::Next;
        if let Some(v) = eng.ent_mut(id) {
            v.speed = self.start_speed;
        }
        self.update_sound(eng, id);
    }

    /// `Next` (`0x10090980`): every frame, half a second at most. Where the train will be in
    /// 0.1 s gives its velocity, the track a `wheels` length ahead its angles.
    fn next(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some((origin, speed)) = eng.ent(id).map(|v| (v.origin, v.speed)) else {
            return;
        };
        let Some(path) = self.path.filter(|_| speed != 0.0) else {
            self.stop_sound(eng, id);
            return;
        };
        self.update_sound(eng, id);
        let up = Vec3::new(0.0, 0.0, self.height);
        let mut next_pos = origin - up;
        let next = look_ahead(eng, path, &mut next_pos, speed * 0.1, true);
        next_pos += up;
        let wheels = if self.length > 0.0 {
            self.length
        } else {
            100.0
        };
        let mut front = origin - up;
        look_ahead(eng, path, &mut front, wheels, false);
        let delta = front + up - origin;
        let mut angles = crate::intro::vec_to_angles(delta);
        angles.y += 180.0;
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.velocity = (next_pos - origin) * 10.0;
        v.angles = Vec3::new(
            fix_angle(v.angles.x),
            fix_angle(v.angles.y),
            fix_angle(v.angles.z),
        );
        let angles = if next.is_none() || (delta.x == 0.0 && delta.y == 0.0) {
            v.angles
        } else {
            Vec3::new(fix_angle(angles.x), fix_angle(angles.y), angles.z)
        };
        let pitch = if v.spawnflags & SF_TRACKTRAIN_NOPITCH == 0 {
            angle_distance(angles.x, v.angles.x)
        } else {
            0.0
        };
        v.avelocity.y = angle_distance(angles.y, v.angles.y) * 10.0;
        v.avelocity.x = pitch * 10.0;
        if self.bank != 0.0 {
            // `UTIL_ApproachAngle` compares the wanted roll with itself, so it is taken at once.
            let roll = v.angles.z;
            v.avelocity.z = if v.avelocity.y < -5.0 {
                angle_distance(angle_mod(-self.bank), roll)
            } else if v.avelocity.y > 5.0 {
                angle_distance(angle_mod(self.bank), roll)
            } else {
                angle_distance(0.0, roll) * 4.0
            };
        }
        let Some(next) = next else {
            self.end_of_track(g, eng, id, next_pos);
            return;
        };
        if next != path {
            self.path = Some(next);
            // The node it has reached: the one ahead, or the one it comes back over.
            self.pass(g, eng, id, if speed >= 0.0 { next } else { path });
        }
        self.think = TrainThink::Next;
        Self::next_think(eng, id, 0.5, true);
    }

    /// What passing a node does: its message, its flags and its speed.
    fn pass(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, node: EdictId) {
        let message = with_track(eng, node, |t| t.message.clone()).unwrap_or_default();
        if !message.is_empty() {
            let me = Some(id);
            fire_targets(g, eng, &message, me, me, UseType::Toggle, 0.0);
            let flags = eng.ent(node).map_or(0, |v| v.spawnflags);
            if flags & SF_PATH_FIREONCE != 0 {
                with_track(eng, node, |t| t.message.clear());
            }
        }
        let Some((flags, speed)) = eng.ent(node).map(|v| (v.spawnflags, v.speed)) else {
            return;
        };
        if let Some(v) = eng.ent_mut(id) {
            if flags & SF_PATH_DISABLE_TRAIN != 0 {
                v.spawnflags |= SF_TRACKTRAIN_NOCONTROL;
            }
            // "Don't override speed if under user control".
            if v.spawnflags & SF_TRACKTRAIN_NOCONTROL != 0 && speed != 0.0 {
                v.speed = speed;
            }
        }
    }

    /// The end of the path: the rest of the way at the old speed, then `DeadEnd`.
    fn end_of_track(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        next_pos: Vec3,
    ) {
        self.stop_sound(eng, id);
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.velocity = next_pos - v.origin;
        v.avelocity = Vec3::ZERO;
        let distance = v.velocity.length();
        self.old_speed = v.speed;
        v.speed = 0.0;
        if distance > 0.0 {
            v.velocity *= self.old_speed / distance;
            self.think = TrainThink::DeadEnd;
            Self::next_think(eng, id, distance / self.old_speed, false);
        } else {
            self.dead_end(g, eng, id);
        }
    }

    /// `DeadEnd` (`0x1008ED60`): stops, and the last node of the track fires its `netname`.
    fn dead_end(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let mut track = self.path;
        while let Some(node) = track.and_then(|t| Node::read(eng, t)) {
            let further = if self.old_speed < 0.0 {
                node.get_previous()
            } else {
                node.get_next()
            };
            let Some(further) = valid_path(eng, further, true).filter(|&f| Some(f) != self.path)
            else {
                break;
            };
            track = Some(further);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.velocity = Vec3::ZERO;
            v.avelocity = Vec3::ZERO;
        }
        let netname = track
            .and_then(|t| with_track(eng, t, |t| t.netname.clone()))
            .unwrap_or_default();
        if !netname.is_empty() {
            fire_targets(g, eng, &netname, Some(id), Some(id), UseType::Toggle, 0.0);
        }
    }
}

impl GameEntity for FuncTrackTrain {
    fn classname(&self) -> &'static str {
        "func_tracktrain"
    }

    /// `ObjectCaps`: `(CBaseEntity::ObjectCaps() & ~FCAP_ACROSS_TRANSITION) |
    /// FCAP_DIRECTIONAL_USE`; no use key, the train is driven by its controls.
    fn object_caps(&self) -> i32 {
        FCAP_DIRECTIONAL_USE
    }

    fn set_controls(&mut self, origin: Vec3, mins: Vec3, maxs: Vec3) {
        let offset = origin - self.spawn_origin;
        self.control_mins = offset + mins;
        self.control_maxs = offset + maxs;
    }

    /// `OnControls` (`0x10091510`): `tester`'s origin in the train's own axes against the control
    /// box (`AngleVectors` has `right = (0, -1, 0)` at zero angles, so the local Y is
    /// `-offset.dot(right)`).
    fn on_controls(&self, eng: &EngineApi<'_>, id: EdictId, tester: EdictId) -> bool {
        let (Some(train), Some(test)) = (eng.ent(id), eng.ent(tester)) else {
            return false;
        };
        if train.spawnflags & SF_TRACKTRAIN_NOCONTROL != 0 {
            return false;
        }
        let offset = test.origin - train.origin;
        let (forward, right, up) = cs_pm::pm::math::angle_vectors(train.angles);
        let local = Vec3::new(offset.dot(forward), -offset.dot(right), offset.dot(up));
        local.cmpge(self.control_mins).all() && local.cmple(self.control_maxs).all()
    }

    /// `KeyValue` (`0x10090490`), `Spawn` (`0x10092840`) and `Precache` (`0x10091D80`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        for (key, value) in keys {
            match key.as_str() {
                "wheels" => self.length = atof(value),
                "height" => self.height = atof(value),
                "startspeed" => self.start_speed = atof(value),
                "sounds" => self.sounds = atoi(value),
                "volume" => self.volume = (f64::from(atoi(value) as f32) * 0.1) as f32,
                "bank" => self.bank = atof(value),
                "speed" => self.max_speed = atof(value),
                _ => {}
            }
        }
        if self.max_speed == 0.0 {
            self.max_speed = 165.0;
        }
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.speed = 0.0;
        v.velocity = Vec3::ZERO;
        v.avelocity = Vec3::ZERO;
        v.impulse = self.max_speed as i32;
        v.solid = if v.spawnflags & SF_TRACKTRAIN_PASSABLE != 0 {
            SOLID_NOT
        } else {
            crate::plats::mover_solid(v)
        };
        v.movetype = MOVETYPE_PUSH;
        let (model, origin) = (v.model.clone(), v.origin);
        if !model.is_empty() {
            eng.set_model(id, &model);
        }
        eng.set_origin(id, origin);
        if let Some(v) = eng.ent_mut(id) {
            self.spawn_origin = v.origin;
            self.control_mins = v.mins;
            self.control_maxs = v.maxs + Vec3::new(0.0, 0.0, 72.0);
        }
        Self::next_think(eng, id, 0.1, false);
        self.think = TrainThink::Find;
        // `Precache`.
        if self.volume == 0.0 {
            self.volume = 1.0;
        }
        self.noise = match self.sounds {
            1 => "plats/ttrain1.wav",
            2 => "plats/ttrain2.wav",
            3 => "plats/ttrain3.wav",
            4 => "plats/ttrain4.wav",
            5 => "plats/ttrain6.wav",
            6 => "plats/ttrain7.wav",
            _ => "",
        };
        let sounds = [
            self.noise,
            "plats/ttrain_brake1.wav",
            "plats/ttrain_start1.wav",
        ];
        for sound in sounds {
            if !sound.is_empty() {
                let _ = eng.precache_sound(sound);
            }
        }
        self.event = eng.precache_event("events/train.sc");
        true
    }

    /// `Use` (`0x10093500`): on and off, or a quarter of the speed up or down for `USE_SET`.
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        if use_type == UseType::Set {
            // The original divides by `(int)m_speed`.
            let step = ((v.speed * 4.0) as i32)
                .checked_div(self.max_speed as i32)
                .unwrap_or(0);
            let mut scale = (f64::from(step) * 0.25 + f64::from(value) * 0.25) as f32;
            scale = scale.clamp(-1.0, 1.0);
            if v.spawnflags & SF_TRACKTRAIN_FORWARDONLY != 0 {
                scale = scale.max(0.0);
            }
            v.speed = self.max_speed * scale;
            self.next(g, eng, id);
        } else if use_type.should_toggle(v.speed != 0.0) {
            if v.speed == 0.0 {
                // Times `m_dir`, which is always 1.
                v.speed = self.max_speed;
                self.next(g, eng, id);
            } else {
                v.speed = 0.0;
                v.velocity = Vec3::ZERO;
                v.avelocity = Vec3::ZERO;
                self.stop_sound(eng, id);
                self.think = TrainThink::None;
            }
        }
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        match self.think {
            TrainThink::None => {}
            TrainThink::Find => self.find(eng, id),
            TrainThink::Next => self.next(g, eng, id),
            TrainThink::DeadEnd => self.dead_end(g, eng, id),
        }
    }

    /// `Blocked` (`0x1008EB10`): whoever stands on it is lifted, anything else is pushed away
    /// at a speed of `dmg`. It hurts nobody.
    fn blocked(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        other: EdictId,
    ) {
        let Some((origin, speed, dmg)) = eng.ent(id).map(|v| (v.origin, v.speed, v.dmg)) else {
            return;
        };
        let Some(o) = eng.ent_mut(other) else {
            return;
        };
        if o.flags & FL_ONGROUND != 0 && o.groundentity == Some(id) {
            // "A little hack for a rider that is stuck".
            if o.velocity.z == 0.0 {
                o.velocity.z = speed.abs().min(50.0);
            }
            return;
        }
        o.velocity = crate::bullets::normalize_reciprocal(o.origin - origin) * dmg;
    }

    /// `Restart` (`0x10091F20`): it stops where it is and goes to its first node 0.1 s later.
    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.speed = 0.0;
        v.velocity = Vec3::ZERO;
        v.avelocity = Vec3::ZERO;
        v.impulse = self.max_speed as i32;
        let origin = v.origin;
        eng.set_origin(id, origin);
        Self::next_think(eng, id, 0.1, false);
        self.think = TrainThink::Find;
    }
}

/// `TrainSpeed` (`0x100A3AF0`): the gear the HUD shows, 1 for a train that stands, 5 for one that
/// goes back.
fn gear(speed: f32, full: i32) -> u8 {
    let speed = speed as i32;
    let share = speed as f32 / full as f32;
    match speed {
        ..0 => 5,
        0 => 1,
        _ if share >= 0.66 => 4,
        _ if share >= 0.33 => 3,
        _ => 2,
    }
}

/// `m_iTrain` and `PFLAG_ONTRAIN`: whether the player drives, and the gear the client is told
/// with its next update.
fn set_driving(g: &mut GameState, slot: u8, driving: bool, gear: u8) {
    if let Some(Some(p)) = g.players.get_mut(usize::from(slot)) {
        (p.on_train, p.train, p.train_new) = (driving, gear, true);
    }
}

fn drives(g: &GameState, slot: u8) -> bool {
    matches!(g.players.get(usize::from(slot)), Some(Some(p)) if p.on_train)
}

/// The part of `CBasePlayer::PlayerUse` (`0x1009B970`) for trains: a driver leaves the controls,
/// somebody else takes those of the train below. Whether the press of the key is used up.
pub(crate) fn use_controls(g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8) -> bool {
    if drives(g, slot) {
        set_driving(g, slot, false, 0);
        return true;
    }
    let id = eng.client_edict(slot);
    let below = eng.ent(id).and_then(|v| {
        let stands = v.button & IN_JUMP == 0 && v.flags & FL_ONGROUND != 0;
        v.groundentity.filter(|_| stands)
    });
    let train = below.filter(|&train| {
        object_caps_of(eng, train) & FCAP_DIRECTIONAL_USE != 0 && on_controls_of(eng, train, id)
    });
    let Some(v) = train.and_then(|train| eng.ent(train)) else {
        return false;
    };
    let gear = gear(v.speed, v.impulse);
    set_driving(g, slot, true, gear);
    let sound = "plats/train_use1.wav";
    eng.emit_sound(id, CHAN_ITEM, sound, 0.8, ATTN_NORM, PITCH_NORM);
    true
}

/// `PreThink` (`0x1009C5C0`) sets `FL_ONTRAIN` for whoever drives and takes it from everybody
/// else, dead or alive. The movement then ignores the keys to walk, on the client as well.
pub(crate) fn mark_driver(g: &GameState, eng: &mut EngineApi<'_>, slot: u8) {
    let driving = drives(g, slot) || g.vehicle_drivers.values().any(|&driver| driver == slot);
    if let Some(v) = eng.ent_mut(eng.client_edict(slot)) {
        if driving {
            v.flags |= FL_ONTRAIN;
        } else {
            v.flags &= !FL_ONTRAIN;
        }
    }
}

/// The part of `PreThink` for the driver of a train: it stands still, and a press of forward or
/// back changes the speed by a quarter. Whether the driver has lost the controls, by a jump or
/// because they are dead now: `PreThink` ends there. A step aside does not do it, unlike in
/// Half-Life.
pub(crate) fn drive(g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8) -> bool {
    let Some(Some(p)) = g.players.get(usize::from(slot)) else {
        return false;
    };
    if !p.on_train {
        return false;
    }
    let pressed = i32::from(p.buttons_pressed);
    let id = eng.client_edict(slot);
    let below = eng
        .ent(id)
        .filter(|v| v.flags & FL_ONGROUND != 0)
        .map(|v| v.groundentity.unwrap_or(eng.world()));
    let train = below.filter(|&train| {
        let v = eng.ent(train);
        v.is_some_and(|v| v.spawnflags & SF_TRACKTRAIN_NOCONTROL == 0)
    });
    let Some(train) = train else {
        set_driving(g, slot, false, 0);
        return true;
    };
    if let Some(v) = eng.ent_mut(id) {
        v.velocity = Vec3::ZERO;
    }
    let change = if pressed & IN_FORWARD != 0 {
        1.0
    } else if pressed & IN_BACK != 0 {
        -1.0
    } else {
        return false;
    };
    use_entity(g, eng, train, Some(id), Some(id), UseType::Set, change);
    if let Some(v) = eng.ent(train) {
        let gear = gear(v.speed, v.impulse);
        set_driving(g, slot, true, gear);
    }
    false
}

/// `func_traincontrols` (`CFuncTrainControls`): gives its box to the train it names and goes away.
#[derive(Default, Clone)]
pub(crate) struct FuncTrainControls;

impl GameEntity for FuncTrainControls {
    fn classname(&self) -> &'static str {
        "func_traincontrols"
    }

    /// `ObjectCaps` (`0x10001AF0`).
    fn object_caps(&self) -> i32 {
        0
    }

    /// `Spawn` (`0x10092B30`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        let now = eng.time();
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        v.nextthink = now;
        let (model, origin) = (v.model.clone(), v.origin);
        if !model.is_empty() {
            eng.set_model(id, &model);
        }
        eng.set_origin(id, origin);
        true
    }

    /// `Find` (`0x1008F460`).
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some((target, origin, mins, maxs)) = eng
            .ent(id)
            .map(|v| (v.target.clone(), v.origin, v.mins, v.maxs))
        else {
            return;
        };
        let mut found = None;
        while let Some(train) = find_by_targetname(eng, found, &target) {
            found = Some(train);
            if eng
                .ent(train)
                .is_none_or(|v| v.classname != "func_tracktrain")
            {
                continue;
            }
            if let Some(e) = eng.private_mut::<Box<dyn GameEntity>>(train) {
                e.set_controls(origin, mins, maxs);
            }
            util_remove(eng, id);
            return;
        }
        tracing::warn!(target_name = %target, "No train");
    }
}
