//! Which players are really to be seen in the picture. The custom radar marks enemies by it, so
//! in doubt the answer is no: it must not tell more than the picture does.

use cs_pm::collision::{CONTENTS_LAVA, CONTENTS_SLIME, CONTENTS_WATER, Hull, WorldCollision};
use cs_pm::physent::{PM_NORMAL, PhysEnt, player_trace, point_contents};
use glam::Vec3;

use crate::camera::SidePlanes;
use crate::render::scene::POINT_HULL;

/// Points well inside of a standing and of a ducking player, up from the origin, and how far
/// beside the middle of the chest two more are.
const STANDING: [f32; 3] = [6.0, 14.0, -8.0];
const DUCKING: [f32; 3] = [0.0, 6.0, -8.0];
const SHOULDER: f32 = 5.0;
/// How much of what is behind it a cloud leaves to be seen for the player to be recognized, and
/// the fog. The clouds count as thick up to their edges.
const CLEAR: f32 = 0.7;

/// A sprite of smoke: a round picture that faces the eye.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cloud {
    pub at: Vec3,
    pub radius: f32,
    /// The most it covers, 0 to 1.
    pub cover: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Body {
    pub number: u16,
    pub origin: Vec3,
    pub ducking: bool,
}

/// The picture and what can be in front of a player in it.
pub(crate) struct Sight<'a> {
    pub planes: SidePlanes,
    pub forward: Vec3,
    /// Through a sniper scope: the tangent of half the round picture.
    pub scope: Option<f32>,
    pub world: &'a WorldCollision,
    /// The world first, then every opaque brush.
    pub blockers: &'a [PhysEnt],
    pub clouds: &'a [Cloud],
    /// Players hide each other.
    pub bodies: &'a [Body],
    /// The lowest and the highest corner of solid models: hostages, and the things of a map that
    /// are no brushes.
    pub things: &'a [[Vec3; 2]],
    pub fog_density: f32,
}

impl Sight<'_> {
    pub fn shows(&self, body: &Body) -> bool {
        if !body.origin.is_finite() {
            return false;
        }
        let beside = (body.origin - self.planes.eye).cross(Vec3::Z);
        let beside = beside.normalize_or_zero() * SHOULDER;
        let [chest, neck, hips] = if body.ducking { DUCKING } else { STANDING };
        let up = |z: f32| body.origin + Vec3::Z * z;
        [
            up(chest),
            up(neck),
            up(hips),
            up(chest) + beside,
            up(chest) - beside,
        ]
        .into_iter()
        .any(|at| self.shows_point(at, body.number))
    }

    fn shows_point(&self, at: Vec3, number: u16) -> bool {
        // Not at the very edge.
        self.planes.show_ball(at, -1.0)
            && self.is_in_scope(at)
            && self.is_clear(at)
            && self.is_free(at, number)
    }

    fn is_in_scope(&self, at: Vec3) -> bool {
        self.scope.is_none_or(|half| {
            let to = at - self.planes.eye;
            let ahead = to.dot(self.forward);
            (to - self.forward * ahead).length() < ahead * half * 0.95
        })
    }

    /// Neither fog nor smoke is before it.
    fn is_clear(&self, at: Vec3) -> bool {
        let eye = self.planes.eye;
        let way = at - eye;
        let distance = way.length();
        let ahead = way.normalize_or_zero();
        let fog = distance * self.fog_density.max(0.0);
        let mut left = (-fog * fog).exp();
        for cloud in self.clouds {
            let to = cloud.at - eye;
            let along = to.dot(ahead);
            let before = along > -cloud.radius && along < distance;
            if before && (to - ahead * along).length() < cloud.radius {
                left *= 1.0 - cloud.cover.clamp(0.0, 1.0);
            }
        }
        left >= CLEAR
    }

    fn is_free(&self, at: Vec3, number: u16) -> bool {
        let eye = self.planes.eye;
        let hidden = |b: &Body| b.number != number && crosses(eye, at, b.bounds());
        let bodies = self.bodies.iter().any(hidden);
        if bodies || self.things.iter().any(|thing| crosses(eye, at, *thing)) {
            return false;
        }
        // The surface of water hides what is on its other side.
        let wet = |p: Vec3| {
            let (contents, _) = point_contents(self.world, self.blockers, p);
            [CONTENTS_WATER, CONTENTS_SLIME, CONTENTS_LAVA].contains(&contents)
        };
        if wet(eye) != wet(at) {
            return false;
        }
        // The world alone is quicker and mostly enough.
        self.world.trace_world(eye, at, Hull::Point).fraction >= 1.0 && {
            let hit = player_trace(
                self.world,
                self.blockers,
                eye,
                at,
                POINT_HULL,
                PM_NORMAL,
                -1,
            );
            hit.fraction >= 1.0 && !hit.startsolid
        }
    }
}

impl Body {
    fn bounds(&self) -> [Vec3; 2] {
        let half = Vec3::new(14.0, 14.0, if self.ducking { 18.0 } else { 34.0 });
        [self.origin - half, self.origin + half]
    }
}

/// Whether the line goes through the box. The one of somebody watched is around the eye and does
/// not count.
fn crosses(from: Vec3, to: Vec3, [mins, maxs]: [Vec3; 2]) -> bool {
    let way = to - from;
    let (mut enter, mut leave) = (0.0f32, 1.0f32);
    for axis in 0..3 {
        let (min, max) = (mins[axis] - from[axis], maxs[axis] - from[axis]);
        if way[axis].abs() < 1e-6 {
            if min > 0.0 || max < 0.0 {
                return false;
            }
            continue;
        }
        let (a, b) = (min / way[axis], max / way[axis]);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    enter > 0.0 && enter < leave
}

#[cfg(test)]
mod tests {
    use cs_pm::physent::world_physent;

    use super::*;

    /// Whether a player 800 units ahead is to be seen.
    fn shows(clouds: &[Cloud], fog_density: f32) -> bool {
        let bsp = crate::view::tests::slab_bsp(5000.0, 5100.0);
        let world = WorldCollision::from_bsp(&bsp);
        let sight = Sight {
            planes: SidePlanes::new(Vec3::ZERO, Vec3::ZERO, 90.0, 1.6, false),
            forward: Vec3::X,
            scope: None,
            world: &world,
            blockers: &[world_physent(Some(&world))],
            clouds,
            bodies: &[],
            things: &[],
            fog_density,
        };
        sight.shows(&Body {
            number: 2,
            origin: Vec3::X * 800.0,
            ducking: false,
        })
    }

    #[test]
    fn who_is_behind_a_cloud_is_not_seen() {
        let cloud = |x: f32, y: f32, cover: f32| Cloud {
            at: Vec3::new(x, y, 0.0),
            radius: 64.0,
            cover,
        };
        assert!(shows(&[], 0.0));
        for (what, seen, clouds) in [
            ("thick", false, vec![cloud(400.0, 0.0, 1.0)]),
            ("one thin", true, vec![cloud(400.0, 0.0, 0.2)]),
            ("three thin", false, vec![cloud(400.0, 0.0, 0.2); 3]),
            ("before the eye", false, vec![cloud(0.0, 0.0, 1.0)]),
            ("around them", false, vec![cloud(800.0, 0.0, 1.0)]),
            ("behind them", true, vec![cloud(1000.0, 0.0, 1.0)]),
            ("behind the eye", true, vec![cloud(-100.0, 0.0, 1.0)]),
            ("beside", true, vec![cloud(400.0, 100.0, 1.0)]),
        ] {
            assert_eq!(shows(&clouds, 0.0), seen, "{what}");
        }
        assert!(shows(&[], 0.0003) && !shows(&[], 0.002), "fog");
    }
}
