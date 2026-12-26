//! Moving brush entities ported from ReGameDLL_CS (`plats.cpp` & `func_break.cpp` pushables):
//! `func_pushable`, `func_conveyor`, `func_plat`, `path_corner`, and `func_train`.

use cs_engine::consts::{
    FL_CONVEYOR, FL_FLOAT, FL_ONGROUND, FL_ONTRAIN, FL_WORLDBRUSH, MOVETYPE_NONE, MOVETYPE_PUSH,
    MOVETYPE_PUSHSTEP, SOLID_BBOX, SOLID_BSP, SOLID_NOT,
};
use cs_engine::{EdictId, EngineApi, EntTrace, MoveFilter, MsgDest};
use cs_proto48::tempent::{self, BeamParams, explflag};
use glam::Vec3;

use crate::GameState;
use crate::bullets::MultiDamage;
use crate::entity::{
    FCAP_ACROSS_TRANSITION, FCAP_CONTINUOUS_USE, FCAP_IMPULSE_USE, GameEntity, UseType,
};
use crate::grenade::radius_damage;
use crate::menus::atoi;
use crate::messages;
use crate::player::{self, dmg, player_slot};
use crate::targets::{find_by_targetname, use_targets};
use crate::tracktrain::SF_PATH_DISABLED;
use crate::world::{atof, brush_model_number, set_movedir};

const SF_PUSH_BREAKABLE: u32 = 1 << 7;
const SF_CONVEYOR_VISUAL: u32 = 1;
const SF_CONVEYOR_NOTSOLID: u32 = 2;
const CHAN_WEAPON: u8 = 1;
const PUSHBOX_SOUNDS: [&str; 3] = [
    "debris/pushbox1.wav",
    "debris/pushbox2.wav",
    "debris/pushbox3.wav",
];

fn key_str<'a>(keys: &'a [(String, String)], name: &str) -> Option<&'a str> {
    keys.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn mover_solid_kind(eng: &EngineApi<'_>, id: EdictId) -> Option<u8> {
    let v = eng.ent(id)?;
    if brush_model_number(&v.model).is_some() {
        Some(SOLID_BSP)
    } else if !eng.has_world_collision() || (v.maxs - v.mins).length_squared() > 0.0 {
        Some(SOLID_BBOX)
    } else {
        None
    }
}

/// `func_pushable` (`CPushable`, vtable `0x100DF984`): a crate that players shove by walking
/// into it and drag with `+use`. With `SF_PUSH_BREAKABLE` it is a `func_breakable` as well. It
/// has the breakable's `Restart`, but `CleanUpMap` does not call it: the crate stays where the
/// last round left it.
#[derive(Default, Clone)]
pub(crate) struct FuncPushable {
    breakable: crate::breakables::FuncBreakable,
    /// `m_maxSpeed`: 400 minus the `friction` key.
    max_speed: f32,
    /// `m_lastSound`, the last one played, and `m_soundTime`.
    last_sound: usize,
    sound_time: f64,
}

impl FuncPushable {
    /// `CPushable::Move(pMover, push)` (`0x100771E0`).
    fn shove(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        mover: EdictId,
        push: bool,
    ) {
        let is_player = player_slot(g, eng, mover).is_some();
        let frametime = eng.frametime();
        let fudge = eng.cvar_f32("sv_pushable_fixed_tick_fudge");
        let Some((mover_velocity, flags, buttons, ground)) = eng
            .ent(mover)
            .map(|v| (v.velocity, v.flags, v.button, v.groundentity))
        else {
            return;
        };
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        let on_ground = flags & FL_ONGROUND != 0;
        // "is entity stood on this pushable?"
        if on_ground && ground == Some(id) {
            // "only push if floating"
            if v.waterlevel > 0 {
                v.velocity.z += mover_velocity.z * 0.1;
            }
            return;
        }
        let mut factor = 0.25;
        if is_player {
            // "don't push unless the player is pushing forward and NOT use (pull)"
            if push && buttons & cs_pm::pm::consts::IN_USE != 0 {
                return;
            }
            if on_ground {
                factor = 1.0;
            } else if v.waterlevel < 1 {
                return;
            } else {
                factor = 0.1;
            }
        }
        if push {
            v.velocity.x += factor * mover_velocity.x;
            v.velocity.y += factor * mover_velocity.y;
        } else {
            // Pulling is worth the same at any frame rate.
            if fudge >= 0.0 {
                factor *= frametime * fudge;
            }
            for axis in 0..2 {
                let from = mover_velocity[axis];
                if (from - from * factor).abs() > v.velocity[axis].abs() {
                    v.velocity[axis] += factor * from;
                }
            }
        }
        let speed = v.velocity.truncate().length();
        if speed > self.max_speed {
            v.velocity.x = v.velocity.x * self.max_speed / speed;
            v.velocity.y = v.velocity.y * self.max_speed / speed;
        }
        if !is_player {
            return;
        }
        let (velocity, crate_on_ground) = (v.velocity, v.flags & FL_ONGROUND != 0);
        if push && let Some(m) = eng.ent_mut(mover) {
            m.velocity.x = velocity.x;
            m.velocity.y = velocity.y;
        }
        let now = eng.time();
        if now - self.sound_time <= 0.7 {
            return;
        }
        self.sound_time = now;
        if speed > 0.0 && crate_on_ground {
            self.last_sound = g.random_range(0, 2) as usize;
            eng.emit_sound(
                id,
                CHAN_WEAPON,
                PUSHBOX_SOUNDS[self.last_sound],
                0.5,
                player::ATTN_NORM,
                player::PITCH_NORM,
            );
        } else {
            eng.stop_sound(id, CHAN_WEAPON, PUSHBOX_SOUNDS[self.last_sound]);
        }
    }

    fn can_break(eng: &EngineApi<'_>, id: EdictId) -> bool {
        eng.ent(id)
            .is_some_and(|v| v.spawnflags & SF_PUSH_BREAKABLE != 0)
    }
}

impl GameEntity for FuncPushable {
    fn classname(&self) -> &'static str {
        "func_pushable"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn takes_damage(&self) -> bool {
        self.breakable.takes_damage()
    }

    fn object_caps(&self) -> i32 {
        FCAP_CONTINUOUS_USE
    }

    /// `CPushable::Spawn` (`0x10077BB0`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        if mover_solid_kind(eng, id).is_none() {
            return false;
        }
        for sample in PUSHBOX_SOUNDS {
            let _ = eng.precache_sound(sample);
        }
        let can_break = Self::can_break(eng, id);
        if can_break && !self.breakable.spawn(eng, id, keys) {
            return false;
        }
        let buoyancy = key_str(keys, "buoyancy").map(atof);
        self.max_speed = 400.0 - key_str(keys, "friction").map_or(0.0, atof).min(399.0);
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.movetype = MOVETYPE_PUSHSTEP;
        v.solid = SOLID_BBOX;
        v.flags |= FL_FLOAT;
        v.friction = 0.0;
        // "Pick up off of the floor".
        v.origin.z += 1.0;
        // "Multiply by area of the box's cross-section (assume 1000 units^3 standard volume)".
        let buoyancy = buoyancy.map_or(i32::from(v.skin), |b| b as i32);
        let area = (v.maxs.x - v.mins.x) * buoyancy as f32 * (v.maxs.y - v.mins.y);
        v.skin = (f64::from(area) * 0.0005) as i32 as i16;
        if !can_break && let Some(health) = key_str(keys, "health") {
            v.health = atof(health);
        }
        eng.link_entity(id, false);
        true
    }

    /// `CPushable::Touch` (`0x100780A0`): anything but the world shoves it.
    fn touch(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        if eng.ent(other).is_some_and(|v| v.classname != "worldspawn") {
            self.shove(g, eng, id, other, true);
        }
    }

    /// `CPushable::Use` (`0x100782B0`): a player who moves drags it along; anything else breaks
    /// a breakable one.
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        match activator.filter(|&a| player_slot(g, eng, a).is_some()) {
            Some(player) => {
                if eng.ent(player).is_some_and(|v| v.velocity != Vec3::ZERO) {
                    self.shove(g, eng, id, player, false);
                }
            }
            None if Self::can_break(eng, id) => self.breakable.break_by_use(g, eng, id),
            None => {}
        }
    }

    fn trace_attack(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        attacker: Option<EdictId>,
        mm: &mut MultiDamage,
        damage: f32,
        dir: Vec3,
        tr: &EntTrace,
        bits: u32,
    ) {
        self.breakable
            .trace_attack(g, eng, id, attacker, mm, damage, dir, tr, bits);
    }

    /// `CPushable::TakeDamage` (`0x10078060`).
    fn take_damage(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        inflictor: Option<EdictId>,
        attacker: Option<EdictId>,
        damage: f32,
        bits: u32,
    ) -> bool {
        !Self::can_break(eng, id)
            || self
                .breakable
                .take_damage(g, eng, id, inflictor, attacker, damage, bits)
    }
}

/// Moving conveyor belt (`func_conveyor`, `CFuncConveyor`).
#[derive(Clone)]
pub(crate) struct FuncConveyor {
    speed: f32,
}

impl Default for FuncConveyor {
    fn default() -> Self {
        Self { speed: 100.0 }
    }
}

impl GameEntity for FuncConveyor {
    fn classname(&self) -> &'static str {
        "func_conveyor"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let Some(solid) = mover_solid_kind(eng, id) else {
            return false;
        };
        let parsed_speed = key_str(keys, "speed").map(atof).unwrap_or(100.0);
        self.speed = if parsed_speed != 0.0 {
            parsed_speed
        } else {
            100.0
        };
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        set_movedir(v);
        v.movetype = MOVETYPE_PUSH;
        v.solid = solid;
        // It is a `CFuncWall` first: "really part of the world".
        v.flags |= FL_WORLDBRUSH;
        if v.spawnflags & SF_CONVEYOR_NOTSOLID != 0 {
            v.solid = SOLID_NOT;
            v.skin = 0;
        }
        v.speed = self.speed;
        // Retail `CFuncConveyor::Spawn`: the visual-only flag skips `FL_CONVEYOR` (no ground push).
        if v.spawnflags & SF_CONVEYOR_VISUAL == 0 {
            v.flags |= FL_CONVEYOR;
        }
        conveyor_update_speed(v, self.speed);
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        if let Some(v) = eng.ent_mut(id) {
            v.speed = -v.speed;
            let speed = v.speed;
            conveyor_update_speed(v, speed);
        }
    }
}

/// `CFuncConveyor::UpdateSpeed`: the client scrolls `scroll*` textures from `rendercolor`
/// = (negative flag, `|speed| * 16` high byte, low byte).
fn conveyor_update_speed(v: &mut cs_engine::edict::EntVars, speed: f32) {
    let code = (speed.abs() * 16.0) as i32;
    v.rendercolor = [
        u8::from(speed < 0.0),
        ((code >> 8) & 0xFF) as u8,
        (code & 0xFF) as u8,
    ];
}

const GEAR_SPEEDS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// Retail `CFuncVehicle::Precache` (`mp.dll` `0x100bc8f0..0x100bc98a`): `sounds 1..=6` map to
/// `vehicle1..4`, `vehicle6`, `vehicle7` (`vehicle5.wav` does not exist in retail Half-Life / CS).
const VEHICLE_SOUNDS: [&str; 6] = [
    "plats/vehicle1.wav",
    "plats/vehicle2.wav",
    "plats/vehicle3.wav",
    "plats/vehicle4.wav",
    "plats/vehicle6.wav",
    "plats/vehicle7.wav",
];

/// Resolves a `func_vehicle` `sounds` key (`CFuncVehicle::Spawn` `0x100bcbe3` defaults `0` to `3`,
/// `CFuncVehicle::Precache` `0x100bc918..0x100bc98a` maps `1..=5` to `vehicle1..4,6` and `6`/other
/// to `vehicle7`).
pub(crate) fn vehicle_sound_for_index(sounds: i32) -> &'static str {
    let s = if sounds == 0 { 3 } else { sounds };
    match s {
        1 => VEHICLE_SOUNDS[0],
        2 => VEHICLE_SOUNDS[1],
        3 => VEHICLE_SOUNDS[2],
        4 => VEHICLE_SOUNDS[3],
        5 => VEHICLE_SOUNDS[4],
        _ => VEHICLE_SOUNDS[5],
    }
}

/// CS 1.6 drivable brush vehicle (`func_vehicle`, `CFuncVehicle`, used on `cs_siege`, `de_jeepathon2k`).
#[derive(Clone)]
pub(crate) struct FuncVehicle {
    initial_target: String,
    max_speed: f32,
    speed: f32,
    damage: f32,
    length: f32,
    width: f32,
    gear: u8,
    driver_slot: Option<u8>,
    engine_sound: Option<&'static str>,
    engine_playing: bool,
    spawn_origin: Vec3,
    spawn_angles: Vec3,
}

impl Default for FuncVehicle {
    fn default() -> Self {
        Self {
            initial_target: String::new(),
            max_speed: 165.0,
            speed: 0.0,
            damage: 0.0,
            length: 0.0,
            width: 0.0,
            gear: 0,
            driver_slot: None,
            engine_sound: None,
            engine_playing: false,
            spawn_origin: Vec3::ZERO,
            spawn_angles: Vec3::ZERO,
        }
    }
}

impl FuncVehicle {
    fn clear_driver(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        g.vehicle_drivers.remove(&id);
        if let Some(slot) = self.driver_slot.take() {
            messages::train(g, eng, slot, 0);
            let pid = eng.client_edict(slot);
            if let Some(pv) = eng.ent_mut(pid) {
                pv.flags &= !FL_ONTRAIN;
            }
        }
        self.stop_engine_sound(eng, id);
    }

    fn update_engine_sound(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some(sample) = self.engine_sound else {
            return;
        };
        if self.speed.abs() < 1.0 {
            self.stop_engine_sound(eng, id);
            return;
        }
        let frac = (self.speed.abs() / self.max_speed.max(1.0)).clamp(0.0, 1.0);
        let pitch = (85.0 + frac * 55.0).clamp(80.0, 160.0) as u8;
        eng.emit_sound(id, 6, sample, 0.85, player::ATTN_NORM, pitch);
        self.engine_playing = true;
    }

    fn stop_engine_sound(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        if !self.engine_playing {
            return;
        }
        self.engine_playing = false;
        if let Some(sample) = self.engine_sound
            && let Some(origin) = eng.ent(id).map(|v| v.origin)
        {
            eng.emit_ambient_sound(
                id,
                origin,
                sample,
                0.0,
                0.0,
                cs_proto48::messages::SND_FL_STOP as i32,
                i32::from(player::PITCH_NORM),
            );
        }
    }
}

impl GameEntity for FuncVehicle {
    fn classname(&self) -> &'static str {
        "func_vehicle"
    }

    fn classify(&self) -> i32 {
        crate::entity::CLASS_VEHICLE
    }

    fn vehicle_driver(&self) -> Option<u8> {
        self.driver_slot
    }

    fn object_caps(&self) -> i32 {
        FCAP_ACROSS_TRANSITION | FCAP_IMPULSE_USE
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let Some(solid) = mover_solid_kind(eng, id) else {
            return false;
        };
        let speed = key_str(keys, "speed").map(atof).unwrap_or(165.0);
        self.max_speed = if speed > 0.0 { speed } else { 165.0 };
        self.damage = key_str(keys, "dmg").map(atof).unwrap_or(0.0);
        self.length = key_str(keys, "length").map(atof).unwrap_or(0.0);
        self.width = key_str(keys, "width").map(atof).unwrap_or(0.0);
        self.initial_target = key_str(keys, "target").unwrap_or("").to_string();
        let snd_idx = key_str(keys, "sounds").map(atoi).unwrap_or(0);
        let sample = vehicle_sound_for_index(snd_idx);
        self.engine_sound = Some(sample);
        let _ = eng.precache_sound(sample);
        let _ = eng.precache_sound("plats/vehicle_brake1.wav");
        let _ = eng.precache_sound("plats/vehicle_start1.wav");
        self.speed = 0.0;
        self.gear = 0;
        self.driver_slot = None;
        self.engine_playing = false;

        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        self.spawn_origin = v.origin;
        self.spawn_angles = v.angles;
        v.speed = 0.0;
        v.movetype = MOVETYPE_PUSH;
        v.solid = solid;
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        if use_type == UseType::Off {
            self.clear_driver(g, eng, id);
            self.speed = 0.0;
            self.gear = 0;
            if let Some(v) = eng.ent_mut(id) {
                v.velocity = Vec3::ZERO;
                v.avelocity = Vec3::ZERO;
                v.nextthink = 0.0;
            }
            return;
        }
        let Some(act) = activator else {
            return;
        };
        let Some(slot) = player_slot(g, eng, act) else {
            return;
        };
        let slot_u8 = slot as u8;
        if let Some(old_slot) = self.driver_slot
            && old_slot != slot_u8
        {
            self.clear_driver(g, eng, id);
        }
        self.driver_slot = Some(slot_u8);
        g.vehicle_drivers.insert(id, slot_u8);
        if let Some(pv) = eng.ent_mut(act) {
            pv.flags |= FL_ONTRAIN;
        }
        self.gear = if use_type == UseType::Set && (0.0..=5.0).contains(&value) {
            value as u8
        } else if self.gear >= 4 {
            1
        } else {
            (self.gear + 1).max(2)
        };
        let idx = usize::from(self.gear.saturating_sub(1)).min(4);
        self.speed = self.max_speed * GEAR_SPEEDS[idx];
        messages::train(g, eng, slot_u8, self.gear);

        let forward = eng
            .ent(id)
            .map_or(Vec3::X, |v| cs_pm::pm::math::angle_vectors(v.angles).0);
        let vel = forward * self.speed;
        if let Some(v) = eng.ent_mut(id) {
            v.speed = self.speed;
            v.velocity = vel;
            v.nextthink = v.ltime + 0.05;
        }
        self.update_engine_sound(eng, id);
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let mut turn_yaw = 0.0_f32;
        if let Some(slot) = self.driver_slot {
            let alive = g
                .players
                .get(usize::from(slot))
                .and_then(Option::as_ref)
                .is_some_and(|p| p.alive);
            if !alive {
                self.clear_driver(g, eng, id);
                self.speed = 0.0;
                self.gear = 0;
            } else if let Some(btn) = eng.ent(eng.client_edict(slot)).map(|v| v.button) {
                if btn & cs_pm::pm::consts::IN_FORWARD != 0 {
                    self.speed = (self.speed + self.max_speed * 0.15).min(self.max_speed);
                } else if btn & cs_pm::pm::consts::IN_BACK != 0 {
                    self.speed = (self.speed - self.max_speed * 0.15).max(-self.max_speed * 0.4);
                }
                let steer_sign = if self.speed < -1.0 { -1.0 } else { 1.0 };
                if btn & cs_pm::pm::consts::IN_MOVELEFT != 0 {
                    turn_yaw = 60.0 * steer_sign;
                } else if btn & cs_pm::pm::consts::IN_MOVERIGHT != 0 {
                    turn_yaw = -60.0 * steer_sign;
                }
            }
        }
        if self.speed.abs() < 1.0 && self.driver_slot.is_none() {
            if let Some(v) = eng.ent_mut(id) {
                v.speed = 0.0;
                v.velocity = Vec3::ZERO;
                v.avelocity = Vec3::ZERO;
                v.nextthink = 0.0;
            }
            self.stop_engine_sound(eng, id);
            return;
        }
        let forward = eng
            .ent(id)
            .map_or(Vec3::X, |v| cs_pm::pm::math::angle_vectors(v.angles).0);
        let vel = forward * self.speed;
        let avel = if self.speed.abs() >= 1.0 {
            Vec3::new(0.0, turn_yaw, 0.0)
        } else {
            Vec3::ZERO
        };
        if let Some(v) = eng.ent_mut(id) {
            v.speed = self.speed;
            v.velocity = vel;
            v.avelocity = avel;
            v.nextthink = v.ltime + 0.05;
        }
        self.update_engine_sound(eng, id);
    }

    /// `CFuncVehicle::Blocked` (`mp.dll` `0x100ba5f0..0x100ba8da`):
    /// 1. Standing riders (`FL_ONGROUND && groundentity == Some(id)`) inherit vehicle velocity
    ///    and return unharmed (`0x100ba607..0x100ba641`).
    /// 2. Otherwise knocks the blocker away (`dir * pev->dmg`, `velocity.z += 300.0`,
    ///    `0x100ba648..0x100ba733`, `+0x1e0 = pev->dmg`) and slows only `pev->velocity`
    ///    (`velocity *= 0.85`, `0x100ba73a..0x100ba76a`; `pev->speed` untouched).
    /// 3. Checks the oriented bounding box (`length * 0.5`, `width * 0.5`, `origin.z..origin.z + 2*|maxs.z-mins.z|`);
    ///    if outside (`0x100ba857..0x100ba8d2`), deals `150.0` `DMG_CRUSH` (`TakeDamage(pev, pev, 150.0, DMG_CRUSH)`).
    fn blocked(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        let Some((v_origin, v_vel, v_angles, v_mins, v_maxs)) = eng
            .ent(id)
            .map(|v| (v.origin, v.velocity, v.angles, v.mins, v.maxs))
        else {
            return;
        };
        let Some((o_origin, o_flags, o_ground)) =
            eng.ent(other).map(|o| (o.origin, o.flags, o.groundentity))
        else {
            return;
        };

        // 1. Standing on top of the vehicle: carry passenger without crushing.
        if (o_flags & cs_engine::consts::FL_ONGROUND != 0) && o_ground == Some(id) {
            if let Some(o) = eng.ent_mut(other) {
                o.velocity = v_vel;
            }
            return;
        }

        // 2. Collision knockback (`dir * pev->dmg + (0, 0, 300)`) & 0.85x `pev->velocity` slowdown.
        let diff = o_origin - v_origin;
        let len = diff.length();
        let dir = if len > 0.0 { diff / len } else { Vec3::ZERO };
        if let Some(o) = eng.ent_mut(other) {
            let mut push = dir * self.damage;
            push.z += 300.0;
            o.velocity = push;
        }
        if let Some(v) = eng.ent_mut(id) {
            v.velocity *= 0.85;
        }

        // 3. Oriented cabin box check (`0x100ba7a9..0x100ba8c2`).
        let (fwd, right, _) = cs_pm::pm::math::angle_vectors(v_angles);
        let half_len = self.length * 0.5;
        let half_wid = self.width * 0.5;
        let c1_x = v_origin.x + fwd.x * half_len - right.x * half_wid;
        let c2_x = v_origin.x - fwd.x * half_len + right.x * half_wid;
        let c1_y = v_origin.y + fwd.y * half_len - right.y * half_wid;
        let c2_y = v_origin.y - fwd.y * half_len + right.y * half_wid;
        let min_x = c1_x.min(c2_x);
        let max_x = c1_x.max(c2_x);
        let min_y = c1_y.min(c2_y);
        let max_y = c1_y.max(c2_y);
        let min_z = v_origin.z;
        let max_z = v_origin.z + 2.0 * (v_maxs.z - v_mins.z).abs();

        let outside = o_origin.x < min_x
            || o_origin.x > max_x
            || o_origin.y < min_y
            || o_origin.y > max_y
            || o_origin.z < min_z
            || o_origin.z > max_z;
        if outside {
            const VEHICLE_CRUSH_DAMAGE: f32 = 150.0;
            if let Some(slot) = player_slot(g, eng, other) {
                player::take_damage(
                    g,
                    eng,
                    slot as u8,
                    Some(id),
                    Some(id),
                    VEHICLE_CRUSH_DAMAGE,
                    dmg::CRUSH,
                );
            } else {
                crate::entity::with_entity(g, eng, other, |ent, g, eng| {
                    ent.take_damage(
                        g,
                        eng,
                        other,
                        Some(id),
                        Some(id),
                        VEHICLE_CRUSH_DAMAGE,
                        dmg::CRUSH,
                    );
                });
            }
        }
    }

    fn restart(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.clear_driver(g, eng, id);
        self.speed = 0.0;
        self.gear = 0;
        let (org, ang) = (self.spawn_origin, self.spawn_angles);
        if let Some(v) = eng.ent_mut(id) {
            v.velocity = Vec3::ZERO;
            v.avelocity = Vec3::ZERO;
            v.angles = ang;
            v.nextthink = 0.0;
        }
        eng.set_origin(id, org);
    }
}

/// Steering/throttle wheel brush for a `func_vehicle` (`func_vehiclecontrols`, `CFuncVehicleControls`).
#[derive(Default, Clone)]
pub(crate) struct FuncVehicleControls {
    target: String,
}

impl GameEntity for FuncVehicleControls {
    fn classname(&self) -> &'static str {
        "func_vehiclecontrols"
    }

    fn object_caps(&self) -> i32 {
        FCAP_ACROSS_TRANSITION | FCAP_IMPULSE_USE
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.target = key_str(keys, "target").unwrap_or("").to_string();
        let has_coll = eng.has_world_collision();
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        if brush_model_number(&v.model).is_none()
            && has_coll
            && (v.maxs - v.mins).length_squared() <= 0.0
        {
            return false;
        }
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        if let Some(vehicle) = find_by_targetname(eng, None, &self.target) {
            crate::entity::use_entity(g, eng, vehicle, activator, Some(id), use_type, value);
        }
    }
}

/// Firing mode for mounted turret brush entities (`func_tank*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TankKind {
    Bullet,
    Laser,
    Mortar,
    Rocket,
}

/// Mounted brush turret (`func_tank`, `func_tanklaser`, `func_tankmortar`, `func_tankrocket`).
#[derive(Clone)]
pub(crate) struct FuncTank {
    class: &'static str,
    kind: TankKind,
    fire_rate: f32,
    damage: f32,
    next_fire: f64,
    active: bool,
    start_on: bool,
    spawn_angles: Vec3,
    controller: Option<EdictId>,
}

impl FuncTank {
    pub(crate) fn new(class: &'static str, kind: TankKind) -> Self {
        Self {
            class,
            kind,
            fire_rate: 1.0,
            damage: 25.0,
            next_fire: 0.0,
            active: false,
            start_on: false,
            spawn_angles: Vec3::ZERO,
            controller: None,
        }
    }

    fn fire_once(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        attacker: Option<EdictId>,
    ) {
        let Some((origin, angles)) = eng.ent(id).map(|v| (v.origin, v.angles)) else {
            return;
        };
        let (fwd, _, _) = cs_pm::pm::math::angle_vectors(angles);
        let start = origin + fwd * 32.0;
        let end = start + fwd * 4096.0;
        let tr = eng.trace_line(start, end, MoveFilter::Normal, Some(id));
        match self.kind {
            TankKind::Bullet => {
                if let Some(hit) = tr.ent {
                    crate::entity::take_damage_of(
                        g,
                        eng,
                        hit,
                        Some(id),
                        attacker.or(Some(id)),
                        self.damage,
                        dmg::BULLET,
                    );
                }
                eng.send_temp_entity(
                    MsgDest::Pvs(tr.trace.end_pos),
                    &tempent::sparks(tr.trace.end_pos),
                );
            }
            TankKind::Laser => {
                let sprite = eng.model_index("sprites/laserbeam.spr").unwrap_or(0);
                let params = BeamParams {
                    sprite,
                    start_frame: 0,
                    frame_rate: 10,
                    life: 2,
                    width: 12,
                    noise: 0,
                    color: [255, 64, 32],
                    brightness: 255,
                    speed: 0,
                };
                eng.send_temp_entity(
                    MsgDest::Pvs(start),
                    &tempent::beam_points(start, tr.trace.end_pos, &params),
                );
                if let Some(hit) = tr.ent {
                    crate::entity::take_damage_of(
                        g,
                        eng,
                        hit,
                        Some(id),
                        attacker.or(Some(id)),
                        self.damage,
                        dmg::BURN,
                    );
                }
            }
            TankKind::Mortar | TankKind::Rocket => {
                let spr = eng.model_index("sprites/fexplo.spr").unwrap_or(0);
                let hit = tr.trace.end_pos;
                eng.send_temp_entity(
                    MsgDest::Pvs(hit),
                    &tempent::explosion(hit, spr, 25, 15, explflag::NONE),
                );
                radius_damage(
                    g,
                    eng,
                    hit,
                    Some(id),
                    None,
                    attacker.or(Some(id)),
                    self.damage.max(60.0),
                    180.0,
                    dmg::BLAST,
                );
            }
        }
        use_targets(g, eng, id, attacker, UseType::Toggle, 0.0);
    }
}

impl GameEntity for FuncTank {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn object_caps(&self) -> i32 {
        FCAP_ACROSS_TRANSITION | FCAP_IMPULSE_USE
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let Some(solid) = mover_solid_kind(eng, id) else {
            return false;
        };
        if self.kind == TankKind::Laser {
            let _ = eng.precache_model("sprites/laserbeam.spr");
        }
        self.fire_rate = key_str(keys, "firerate").map(atof).unwrap_or(1.0).max(0.1);
        self.damage = key_str(keys, "bullet_damage")
            .or_else(|| key_str(keys, "iMagnitude"))
            .map(atof)
            .unwrap_or(match self.kind {
                TankKind::Bullet => 15.0,
                TankKind::Laser => 25.0,
                TankKind::Mortar | TankKind::Rocket => 80.0,
            });
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        self.spawn_angles = v.angles;
        self.start_on = v.spawnflags & 1 != 0;
        self.active = self.start_on;
        self.controller = None;
        self.next_fire = 0.0;
        v.solid = solid;
        v.movetype = MOVETYPE_PUSH;
        if self.active {
            v.nextthink = v.ltime + 0.1;
        }
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        if let Some(act) = activator
            && player_slot(g, eng, act).is_some()
        {
            if use_type == UseType::Off || self.controller == Some(act) {
                self.controller = None;
                self.active = false;
                if let Some(v) = eng.ent_mut(id) {
                    v.nextthink = 0.0;
                }
                return;
            }
            self.controller = Some(act);
            self.active = true;
            if let Some(act_ang) = eng.ent(act).map(|v| v.v_angle)
                && let Some(v) = eng.ent_mut(id)
            {
                v.angles = act_ang;
            }
            self.fire_once(g, eng, id, Some(act));
            self.next_fire = eng.time() + f64::from(1.0 / self.fire_rate);
            if let Some(v) = eng.ent_mut(id) {
                v.nextthink = v.ltime + 0.1;
            }
            return;
        }
        self.active = match use_type {
            UseType::On => true,
            UseType::Off => false,
            _ => !self.active,
        };
        if self.active {
            self.fire_once(g, eng, id, activator);
            self.next_fire = eng.time() + f64::from(1.0 / self.fire_rate);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = if self.active { v.ltime + 0.1 } else { 0.0 };
        }
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if !self.active {
            return;
        }
        if let Some(ctrl) = self.controller {
            let Some((ang, btn)) = eng.ent(ctrl).map(|v| (v.v_angle, v.button)) else {
                self.controller = None;
                self.active = false;
                return;
            };
            if let Some(v) = eng.ent_mut(id) {
                v.angles = ang;
            }
            if btn & cs_pm::pm::consts::IN_ATTACK != 0 && eng.time() >= self.next_fire {
                self.fire_once(g, eng, id, Some(ctrl));
                self.next_fire = eng.time() + f64::from(1.0 / self.fire_rate);
            }
        } else if eng.time() >= self.next_fire {
            self.fire_once(g, eng, id, None);
            self.next_fire = eng.time() + f64::from(1.0 / self.fire_rate);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = v.ltime + 0.1;
        }
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.active = self.start_on;
        self.controller = None;
        self.next_fire = 0.0;
        let ang = self.spawn_angles;
        if let Some(v) = eng.ent_mut(id) {
            v.angles = ang;
            v.avelocity = Vec3::ZERO;
            v.nextthink = if self.active { v.ltime + 0.1 } else { 0.0 };
        }
    }
}

/// Control console brush linked to a `func_tank*` (`func_tankcontrols`).
#[derive(Default, Clone)]
pub(crate) struct FuncTankControls {
    target: String,
}

impl GameEntity for FuncTankControls {
    fn classname(&self) -> &'static str {
        "func_tankcontrols"
    }

    fn object_caps(&self) -> i32 {
        FCAP_ACROSS_TRANSITION | FCAP_IMPULSE_USE
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.target = key_str(keys, "target").unwrap_or("").to_string();
        let has_coll = eng.has_world_collision();
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        if brush_model_number(&v.model).is_none()
            && has_coll
            && (v.maxs - v.mins).length_squared() <= 0.0
        {
            return false;
        }
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        if let Some(tank) = find_by_targetname(eng, None, &self.target) {
            crate::entity::use_entity(g, eng, tank, activator, Some(id), use_type, value);
        }
    }
}

/// Track-switching vertical/rotating platform (`func_trackchange` & `func_trackautochange`). An
/// approximation: the original (`CFuncTrackChange`) also takes the train on it along and waits
/// while one is half on it.
#[derive(Clone)]
pub(crate) struct FuncTrackChange {
    class: &'static str,
    plat: crate::plats::FuncPlatRot,
    top_track: String,
    bottom_track: String,
}

impl FuncTrackChange {
    pub(crate) fn new(class: &'static str) -> Self {
        Self {
            class,
            plat: crate::plats::FuncPlatRot::default(),
            top_track: String::new(),
            bottom_track: String::new(),
        }
    }

    fn toggle_tracks(&self, eng: &mut EngineApi<'_>, at_top: bool) {
        if let Some(top) = find_by_targetname(eng, None, &self.top_track)
            && let Some(v) = eng.ent_mut(top)
        {
            if at_top {
                v.spawnflags &= !SF_PATH_DISABLED;
            } else {
                v.spawnflags |= SF_PATH_DISABLED;
            }
        }
        if let Some(bot) = find_by_targetname(eng, None, &self.bottom_track)
            && let Some(v) = eng.ent_mut(bot)
        {
            if at_top {
                v.spawnflags |= SF_PATH_DISABLED;
            } else {
                v.spawnflags &= !SF_PATH_DISABLED;
            }
        }
    }
}

impl GameEntity for FuncTrackChange {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.top_track = key_str(keys, "top").unwrap_or("").to_string();
        self.bottom_track = key_str(keys, "bottom").unwrap_or("").to_string();
        let _ = eng.precache_sound("buttons/button11.wav");
        self.plat.spawn_track_change(eng, id, keys);
        self.toggle_tracks(eng, self.plat.at_top() == Some(true));
        true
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
        self.plat
            .use_(g, eng, id, activator, caller, use_type, value);
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.plat.think(g, eng, id);
        if let Some(at_top) = self.plat.at_top() {
            self.toggle_tracks(eng, at_top);
        }
    }
}
