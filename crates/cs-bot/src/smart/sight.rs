//! What eyes can see: the only way from the enemies of the game to the brain.

use glam::Vec3;

use super::{Me, Other, Smart};
use crate::combat::angle_diff;
use crate::nav_gen::NavWorld;
use crate::tactics::{SmokeCloud, segment_blocked_by_smoke};

/// What can be seen of an enemy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glimpse {
    pub head: bool,
    pub chest: bool,
    /// A place on the body that can be hit.
    pub spot: Vec3,
    /// How far from the middle of the screen, in degrees.
    pub aside: f32,
    pub far: f32,
}

/// Whether a line of sight is free: no wall and not through smoke.
pub fn free(world: &dyn NavWorld, a: Vec3, b: Vec3, smokes: &[SmokeCloud]) -> bool {
    !segment_blocked_by_smoke(a, b, smokes) && world.trace_line(a, b).fraction >= 1.0
}

/// Whether `spot` is on the screen, and how far from its middle.
pub fn on_screen(me: &Me, spot: Vec3) -> Option<f32> {
    let (yaw, pitch) = Smart::angles(me.eye, spot);
    let (dy, dp) = (angle_diff(me.yaw, yaw).abs(), (pitch - me.pitch).abs());
    let half = me.fov * 0.5;
    (dy <= half && dp <= half * 0.78).then(|| dy.hypot(dp))
}

pub fn chest(o: &Other) -> Vec3 {
    o.pos + Vec3::Z * if o.ducked { 2.0 } else { 9.0 }
}

pub fn head(o: &Other) -> Vec3 {
    o.eye + Vec3::Z * 2.0
}

/// What `me` sees of `o` right now, if anything.
pub fn look(world: &dyn NavWorld, me: &Me, o: &Other, smokes: &[SmokeCloud]) -> Option<Glimpse> {
    if me.blind() {
        return None;
    }
    let (head, chest) = (head(o), chest(o));
    let aside = on_screen(me, chest).or_else(|| on_screen(me, head))?;
    let far = me.eye.distance(chest);
    let sees = |spot: Vec3| free(world, me.eye, spot, smokes);
    let (see_head, see_chest) = (sees(head), sees(chest));
    let spot = if see_chest {
        chest
    } else if see_head {
        head
    } else {
        if far > 1800.0 {
            return None;
        }
        // Half a body beside a wall, or legs below something.
        let to = (chest - me.eye).truncate().normalize_or_zero();
        let side = Vec3::new(-to.y, to.x, 0.0) * 13.0;
        let legs = o.pos - Vec3::Z * if o.ducked { 10.0 } else { 24.0 };
        [chest + side, chest - side, legs]
            .into_iter()
            .find(|s| sees(*s))?
    };
    Some(Glimpse {
        head: see_head,
        chest: see_chest,
        spot,
        aside,
        far,
    })
}
