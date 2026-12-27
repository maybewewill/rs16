//! Entities of the game that a body moves for a while, a dropped weapon for example. They stay what
//! they are: their class, model, owner and touch are not from here.

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::{Entity, HostBridge, Ignore, trace_lines};
use glam::{Quat, Vec3};

use crate::angles::turn_of;
use crate::body::Body;
use crate::world::{NOCLIP, ON_GROUND, TOSS};

/// The map is seen with lines from the middle of a body, so none is thinner than twice this.
const THIN: f32 = 1.2;
/// Bodies lie this deep in the ground, see `SLOP` of the solver, and pictures shall not.
const SUNK: f32 = 0.25;

/// Where the picture of an entity is: a box that lies askew in its model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// The middle of the box, from the origin of the entity.
    middle: Vec3,
    turn: Quat,
    /// How much more the body has on each side.
    more: Vec3,
    half: Vec3,
}

impl Default for Fit {
    /// The body is what the entity shows.
    fn default() -> Self {
        Self {
            middle: Vec3::ZERO,
            turn: Quat::IDENTITY,
            more: Vec3::ZERO,
            half: Vec3::ZERO,
        }
    }
}

impl Fit {
    /// The box from `mins` to `maxs` in a model, after it was turned by `yaw` degrees around z.
    pub fn new(mins: Vec3, maxs: Vec3, yaw: f32) -> Option<Self> {
        // The origin of the entity has to stay outside of the map, too.
        let (mins, maxs) = (mins.min(Vec3::ZERO), maxs.max(Vec3::ZERO));
        let half = (maxs - mins) / 2.0;
        if !half.is_finite() || half.max_element() > 128.0 || half.min_element() < 0.05 {
            return None;
        }
        let turn = Quat::from_rotation_z(yaw.to_radians());
        let whole = (half + SUNK).max(Vec3::splat(THIN));
        Some(Self {
            middle: turn * ((mins + maxs) / 2.0),
            turn,
            more: whole - half - SUNK,
            half: whole,
        })
    }

    /// Half the size of the body.
    pub fn half(&self) -> Vec3 {
        self.half
    }

    /// Where the body is when the entity is at a place.
    pub fn body(&self, (at, turn): (Vec3, Quat)) -> (Vec3, Quat) {
        (at + turn * self.middle, (turn * self.turn).normalize())
    }

    /// Where the entity is when the body is at a place. What a thin body has more than the picture is
    /// left out below it, whichever side that is.
    pub fn entity(&self, (at, turn): (Vec3, Quat)) -> (Vec3, Quat) {
        if self.half == Vec3::ZERO {
            return (at, turn);
        }
        let mut down = Vec3::ZERO;
        for n in 0..3 {
            let axis = turn * Vec3::AXES[n];
            down -= axis * (self.more[n] * (axis.z * 2.0).clamp(-1.0, 1.0));
        }
        let own = (turn * self.turn.inverse()).normalize();
        (at + down - own * self.middle, own)
    }
}

/// What was said of an entity when it was taken over.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub index: u16,
    /// Without one the box of the model counts.
    pub fit: Option<Fit>,
    /// What is heard when it falls.
    pub sound: String,
}

/// How an entity is and moves.
pub struct Pose {
    pub at: Vec3,
    pub angles: Vec3,
    pub vel: Vec3,
    pub turning: Vec3,
}

pub fn pose_of(host: &mut impl HostBridge, e: Entity) -> Option<Pose> {
    let mut field = |name| e.get(host, name).ok().map(Vec3::from_array);
    Some(Pose {
        at: field("origin")?,
        vel: field("velocity")?,
        angles: field("angles")?,
        turning: field("avelocity")?,
    })
}

/// Finds the entity and what its picture needs. From now on the server moves it as it is told, and
/// not by its own rules.
pub fn take(host: &mut impl HostBridge, taken: &Taken) -> Answer<Option<(Entity, Fit, Pose)>> {
    let Some(e) = Entity::at(host, taken.index)? else {
        return Ok(None);
    };
    let fit = match taken.fit {
        Some(fit) => Some(fit),
        None => {
            let corners = e.model_box(host, Some(0))?;
            corners.and_then(|(mins, maxs)| Fit::new(mins.into(), maxs.into(), 0.0))
        }
    };
    let (Some(fit), Some(mut pose)) = (fit, pose_of(host, e)) else {
        return Ok(None);
    };
    e.set(host, "movetype", NOCLIP)?;
    e.set(host, "avelocity", [0.0; 3])?;
    pose.turning = Vec3::ZERO;
    Ok(Some((e, fit, pose)))
}

/// Puts a body where its entity is. Its middle may be in a wall there, the origin is not.
pub fn put(host: &mut impl HostBridge, b: &mut Body, fit: &Fit, pose: &Pose) {
    let (at, turn) = fit.body((pose.at, turn_of(pose.angles)));
    b.half = fit.half();
    let line = [(pose.at.to_array(), at.to_array())];
    let hits = trace_lines(host, &line, Ignore::Monsters, None).unwrap_or_default();
    let blocked = hits.first().is_some_and(|hit| hit.fraction < 1.0);
    b.put(if blocked { pose.at } else { at }, turn);
    b.vel = pose.vel;
}

/// Whether nobody else moves it by now.
pub fn is_ours(host: &mut impl HostBridge, e: Entity) -> bool {
    e.valid(host) && e.get(host, "movetype") == Ok(NOCLIP)
}

/// The game has it again: it falls from where it is and lies as it always did.
pub fn give_back(host: &mut impl HostBridge, e: Entity, body: Option<&Body>) {
    if !is_ours(host, e) {
        return;
    }
    let yaw = e.get(host, "angles").map_or(0.0, |a: [f32; 3]| a[1]);
    let flags = host.ent_get_flags(e.index()) & !ON_GROUND;
    host.ent_set_flags(e.index(), flags as u32);
    let mut set = |field, value: [f32; 3]| {
        // It is there, so none of these is refused.
        let _ = e.set(host, field, value);
    };
    set("angles", [0.0, yaw, 0.0]);
    set("avelocity", [0.0; 3]);
    if let Some(b) = body {
        set("velocity", b.vel.to_array());
        set("origin", b.free.to_array());
    }
    let _ = e.set(host, "movetype", TOSS);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_touches_the_ground_on_all_of_its_sides() {
        // A pistol: thinner than a body may be.
        let (mins, maxs) = (Vec3::new(-6.2, -1.7, -0.1), Vec3::new(3.4, 3.5, 0.8));
        let fit = Fit::new(mins, maxs, -71.5).unwrap();
        let sides = [
            Quat::IDENTITY,
            Quat::from_rotation_x(std::f32::consts::PI),
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2),
        ];
        for side in sides {
            let turn = Quat::from_rotation_z(1.0) * side;
            // It lies on the floor as the solver lets it.
            let reach = (0..3).map(|n| (turn * Vec3::AXES[n]).z.abs() * fit.half()[n]);
            let at = Vec3::new(5.0, 6.0, reach.sum::<f32>() - 0.2);
            let (origin, own) = fit.entity((at, turn));
            let corner = |n: i32| {
                let part = Vec3::new((n & 1) as f32, (n >> 1 & 1) as f32, (n >> 2) as f32);
                origin + own * (fit.turn * (mins + (maxs - mins) * part))
            };
            let low = (0..8).map(|n| corner(n).z).fold(f32::MAX, f32::min);
            assert!((0.0..0.1).contains(&low), "{side}: {low}");
            let (back, same) = fit.body((origin, own));
            assert!((back - at).length() < 1.3 && same.dot(turn).abs() > 0.9999);
        }
    }

    #[test]
    fn a_box_without_a_size_is_none() {
        assert_eq!(Fit::new(Vec3::ZERO, Vec3::ZERO, 0.0), None);
        assert_eq!(Fit::new(Vec3::ZERO, Vec3::splat(f32::NAN), 0.0), None);
        assert_eq!(Fit::new(Vec3::ZERO, Vec3::splat(1e6), 0.0), None);
    }
}
