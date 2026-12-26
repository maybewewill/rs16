//! Grenades: where one lands, thrown like this, and how to throw one that lands there.

use glam::Vec3;

use super::Smart;
use crate::nav_gen::NavWorld;
use crate::profile::BotWeapon;

/// Seconds from the throw until a grenade goes off.
pub const FUSE: f32 = 1.5;
/// Seconds a grenade still flies after its fuse: it looks at its clock ten times a second, and then
/// once more.
const LATE: f32 = 0.15;
const STEP: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    /// Where it goes off.
    pub end: Vec3,
    pub secs: f32,
}

/// Where a grenade starts and how fast, thrown by a player who looks at `yaw` and `pitch`.
pub fn start(eye: Vec3, vel: Vec3, yaw: f32, pitch: f32) -> (Vec3, Vec3) {
    let bent = -10.0
        + pitch
            * if pitch < 0.0 {
                80.0 / 90.0
            } else {
                100.0 / 90.0
            };
    let speed = ((90.0 - bent) * 6.0).min(750.0);
    let (sp, cp) = bent.to_radians().sin_cos();
    let (sy, cy) = yaw.to_radians().sin_cos();
    let ahead = Vec3::new(cp * cy, cp * sy, -sp);
    (eye + ahead * 16.0, ahead * speed + vel)
}

/// The flight of a `kind` of grenade from `at` with `vel`, as the server makes it.
pub fn fly(world: &dyn NavWorld, kind: BotWeapon, mut at: Vec3, mut vel: Vec3) -> Flight {
    let (gravity, back) = match kind {
        BotWeapon::HeGrenade => (0.55 * 800.0, 1.3),
        _ => (0.5 * 800.0, 1.2),
    };
    let smoke = kind == BotWeapon::SmokeGrenade;
    let mut secs = 0.0;
    let mut ground = false;
    while secs < 6.0 {
        // A smoke grenade waits until it lies on the floor.
        if secs >= FUSE + LATE && (ground || !smoke) {
            break;
        }
        secs += STEP;
        if !ground {
            vel.z -= gravity * STEP;
        }
        let to = at + vel * STEP;
        let hit = world.trace_line(at, to);
        if hit.all_solid || hit.start_solid {
            break;
        }
        at = hit.end_pos;
        if hit.fraction >= 1.0 {
            if ground {
                ground = world.trace_line(at, at - Vec3::Z * 2.0).fraction < 1.0;
            }
            continue;
        }
        let normal = hit.plane_normal;
        vel -= normal * vel.dot(normal) * back;
        at += normal * 0.03;
        if normal.z > 0.7 {
            // Every touch of the floor takes some of the speed once it rolls.
            if vel.z < gravity * 0.02 || ground {
                ground = true;
                vel *= 0.8;
                vel.z = 0.0;
            }
            if vel.length_squared() < 900.0 {
                vel = Vec3::ZERO;
                ground = true;
            } else {
                let rest = vel * (1.0 - hit.fraction) * STEP * 0.9;
                at = world.trace_line(at, at + rest).end_pos;
            }
        }
    }
    Flight { end: at, secs }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Throw {
    pub kind: BotWeapon,
    pub yaw: f32,
    pub pitch: f32,
    pub flight: Flight,
    /// How far from where it should go off.
    pub off: f32,
}

/// How to throw a `kind` from `eye`, standing, so that it goes off within `near` of `want`. Costs
/// about ten flights.
pub fn aim(
    world: &dyn NavWorld,
    kind: BotWeapon,
    eye: Vec3,
    want: Vec3,
    near: f32,
) -> Option<Throw> {
    let (yaw, _) = Smart::angles(eye, want);
    let mut best: Option<Throw> = None;
    let test = |best: &mut Option<Throw>, yaw: f32, pitch: f32| -> f32 {
        let (at, vel) = start(eye, Vec3::ZERO, yaw, pitch);
        let flight = fly(world, kind, at, vel);
        let off = flight.end.distance(want);
        if best.is_none_or(|b| off < b.off) {
            *best = Some(Throw {
                kind,
                yaw,
                pitch,
                flight,
                off,
            });
        }
        // Too far or too short, along the throw.
        (flight.end - want)
            .truncate()
            .dot(glam::Vec2::from_angle(yaw.to_radians()))
    };
    // High throws over things, and low ones: each a search for the right pitch.
    let pitches = [-62.0, -46.0, -32.0, -20.0, -9.0, 4.0, 18.0, 34.0];
    let mut last: Option<(f32, f32)> = None;
    for pitch in pitches {
        let far = test(&mut best, yaw, pitch);
        if let Some((p, f)) = last.filter(|(_, f)| f.signum() != far.signum()) {
            let mid = p + (pitch - p) * f / (f - far);
            test(&mut best, yaw, mid);
        }
        last = Some((pitch, far));
    }
    let b = best?;
    if b.off > near {
        for (dy, dp) in [(-3.0, 0.0), (3.0, 0.0), (0.0, -2.5), (0.0, 2.5)] {
            test(&mut best, b.yaw + dy, b.pitch + dp);
        }
    }
    best.filter(|b| b.off <= near)
}
