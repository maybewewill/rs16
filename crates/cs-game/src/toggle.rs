//! `CBaseToggle`: the moves that doors, buttons, plats and trains share (mp.dll `LinearMove`
//! `0x100B0010`, `LinearMoveDone` `0x100B0170`, `AngularMove` `0x100AF9B0`, `AngularMoveDone`
//! `0x100AFAD0`).
//!
//! The original keeps what to do on arrival in `m_pfnCallWhenMoveDone`; here a move answers
//! `true` when it is over at once (the brush already stands there), and the entity does that
//! itself. Otherwise the entity's think is due on arrival, and it calls the `..._done` function
//! first.

use cs_engine::{EdictId, EngineApi};
use glam::Vec3;

/// `CBaseToggle::LinearMove(vecDest, flSpeed)`.
pub(crate) fn linear_move(eng: &mut EngineApi<'_>, id: EdictId, dest: Vec3, speed: f32) -> bool {
    let Some(v) = eng.ent_mut(id) else {
        return false;
    };
    if v.origin == dest {
        linear_move_done(eng, id, dest);
        return true;
    }
    let delta = dest - v.origin;
    let time = delta.length() / speed;
    v.nextthink = v.ltime + f64::from(time);
    v.velocity = delta / time;
    false
}

/// `CBaseToggle::LinearMoveDone`: the brush stands exactly at its destination and thinks no
/// more, until its class says so.
pub(crate) fn linear_move_done(eng: &mut EngineApi<'_>, id: EdictId, dest: Vec3) {
    eng.set_origin(id, dest);
    if let Some(v) = eng.ent_mut(id) {
        v.velocity = Vec3::ZERO;
        v.nextthink = -1.0;
    }
}

/// `CBaseToggle::AngularMove(vecDestAngle, flSpeed)`.
pub(crate) fn angular_move(eng: &mut EngineApi<'_>, id: EdictId, dest: Vec3, speed: f32) -> bool {
    let Some(v) = eng.ent_mut(id) else {
        return false;
    };
    if v.angles == dest {
        angular_move_done(eng, id, dest);
        return true;
    }
    let delta = dest - v.angles;
    let time = delta.length() / speed;
    v.nextthink = v.ltime + f64::from(time);
    v.avelocity = delta / time;
    false
}

/// `CBaseToggle::AngularMoveDone`.
pub(crate) fn angular_move_done(eng: &mut EngineApi<'_>, id: EdictId, dest: Vec3) {
    if let Some(v) = eng.ent_mut(id) {
        v.angles = dest;
        v.avelocity = Vec3::ZERO;
        v.nextthink = -1.0;
    }
}

/// `CBaseToggle::AxisDir`: the axis the spawn flags pick (`0x40` roll, `0x80` pitch, else yaw).
pub(crate) fn axis_dir(spawnflags: u32) -> Vec3 {
    if spawnflags & 0x40 != 0 {
        Vec3::Z
    } else if spawnflags & 0x80 != 0 {
        Vec3::X
    } else {
        Vec3::Y
    }
}

/// `CBaseToggle::AxisDelta`: how far `a` is from `b` about that axis.
pub(crate) fn axis_delta(spawnflags: u32, a: Vec3, b: Vec3) -> f32 {
    if spawnflags & 0x40 != 0 {
        a.z - b.z
    } else if spawnflags & 0x80 != 0 {
        a.x - b.x
    } else {
        a.y - b.y
    }
}
