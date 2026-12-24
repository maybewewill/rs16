//! The chase cameras of `client.dll` (build 10210): `V_GetChasePos` (`0x1006c660`) picks the plain
//! camera, the auto director's (`0x1006c9c0`) or the one of the own death (`0x1006c840`), and
//! `V_GetChaseOrigin` (`0x1006c510`) keeps each of them in front of walls.
//!
//! The director's flags come with `svc_director` events, which only a proxy sends. Without one
//! they are 0 until the local player dies, which leaves the two flags of [`AFTER_DEATH`] set. The
//! director's camera on two players (`0x1006cc90`) needs a proxy as well and is not here.

use glam::Vec3;

use crate::render::scene::angle_vectors;

/// `cl_chasedist`'s default.
pub const DEFAULT_CHASE_DISTANCE: f32 = 112.0;

/// Director flag: the camera looks up at the player instead of down, from closer.
const DRC_FLAG_DRAMATIC: u32 = 0x20;
/// Director flag: twice as far, and 22.5 degrees down whatever the player's pitch.
const DRC_FLAG_FINAL: u32 = 0x200;
/// What a `DeathMsg` for the local player leaves behind (`0x10054b00`).
pub const AFTER_DEATH: u32 = DRC_FLAG_DRAMATIC | DRC_FLAG_FINAL;

/// Degrees a second the director's camera and the death camera turn with.
const TURN_RATE: f32 = 120.0;

/// `chase_active`: the engine's own camera behind the player of a single-player game, who is drawn
/// and has no gun (hw.dll `0x10197b90`). It keeps no distance to walls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineChase {
    back: f32,
    right: f32,
    up: f32,
}

impl EngineChase {
    pub fn from_cvars(cvars: &cs_cvar::CVarRegistry) -> Option<Self> {
        (cvars.get_f32("chase_active") != 0.0).then(|| Self {
            back: cvars.get_f32("chase_back"),
            right: cvars.get_f32("chase_right"),
            up: cvars.get_f32("chase_up"),
        })
    }

    /// The eye and the angles of the camera for those of the player. `look` is where the player
    /// aims; `trace` finds the wall in front of the eye.
    pub fn place(
        &self,
        eye: Vec3,
        angles: Vec3,
        look: Vec3,
        trace: impl Fn(Vec3, Vec3) -> Vec3,
    ) -> (Vec3, Vec3) {
        let (forward, right, _) = angle_vectors(look);
        let place = eye - forward * self.back - right * self.right;
        let seen = trace(eye, eye + forward * 4096.0) - eye;
        let pitch = -(seen.z / seen.dot(forward).max(1.0)).atan().to_degrees();
        (place.with_z(eye.z + self.up), angles.with_x(pitch))
    }
}

/// Where a trace towards the camera ended, and the wall's normal (zero without one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChaseTrace {
    pub end: Vec3,
    pub normal: Vec3,
}

/// The entity a chase camera follows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChaseTarget {
    pub origin: Vec3,
    /// The model's angles: a player's pitch is minus a third of where it looks.
    pub angles: Vec3,
    pub player: bool,
    pub solid: bool,
}

/// What the camera remembers between frames.
#[derive(Debug, Clone)]
pub struct ChaseCamera {
    last_angles: Vec3,
    distance: f32,
    restart: bool,
    flags: u32,
    own_death: bool,
}

impl Default for ChaseCamera {
    fn default() -> Self {
        Self {
            last_angles: Vec3::ZERO,
            distance: 0.0,
            restart: true,
            flags: 0,
            own_death: false,
        }
    }
}

impl ChaseCamera {
    /// The first-person view leaves its angles behind for the next camera to turn from.
    pub fn first_person(&mut self, angles: Vec3) {
        self.last_angles = angles;
        self.own_death = false;
    }

    /// The camera without the director: `steer` are the spectator's own angles, `None` looks where
    /// the player looks. Returns the eye and its angles.
    pub fn plain(
        &mut self,
        target: &ChaseTarget,
        steer: Option<Vec3>,
        distance: f32,
        trace: impl FnOnce(Vec3, Vec3) -> ChaseTrace,
    ) -> (Vec3, Vec3) {
        self.own_death = false;
        let angles =
            steer.unwrap_or_else(|| Vec3::new(-target.angles.x, target.angles.y, target.angles.z));
        let from = target.origin + Vec3::Z * 17.0;
        (self.place(from, angles, distance, trace), angles)
    }

    /// The auto director's camera on one player.
    pub fn directed(
        &mut self,
        target: &ChaseTarget,
        frametime: f32,
        trace: impl FnOnce(Vec3, Vec3) -> ChaseTrace,
    ) -> (Vec3, Vec3) {
        self.own_death = false;
        if self.restart {
            self.distance = 4096.0;
        }
        let far = self.flags & DRC_FLAG_FINAL != 0;
        let sign = if self.flags & DRC_FLAG_DRAMATIC != 0 {
            -1.0
        } else {
            1.0
        };
        let dead = target.player && !target.solid;
        let mut furthest = sign * 16.0 + 112.0;
        if far {
            furthest *= 2.0;
        } else if dead {
            furthest *= 1.5;
        }
        let up = match (target.player, dead) {
            (false, _) => 8.0,
            (true, true) => 2.0,
            (true, false) => 17.0,
        };
        self.distance += frametime * 32.0;
        let pitch = if far {
            22.5
        } else {
            sign * 12.5 + target.angles.x
        };
        let wanted = Vec3::new(pitch, target.angles.y - 22.5, target.angles.z);
        let angles = smooth_angles(self.last_angles, wanted, TURN_RATE, frametime);
        let distance = self.distance.min(furthest);
        let eye = self.place(target.origin + Vec3::Z * up, angles, distance, trace);
        self.last_angles = angles;
        (eye, angles)
    }

    /// The camera of the own death: it moves away from the body and turns to the killer, or
    /// straight down without one.
    pub fn death(
        &mut self,
        body: &ChaseTarget,
        killer: Option<Vec3>,
        frametime: f32,
        trace: impl FnOnce(Vec3, Vec3) -> ChaseTrace,
    ) -> (Vec3, Vec3) {
        if !self.own_death {
            // The `DeathMsg` comes with the camera.
            self.own_death = true;
            self.restart = true;
            self.flags = AFTER_DEATH;
        }
        self.distance += frametime * 96.0;
        if self.restart {
            self.distance = 64.0;
        }
        let wanted = killer.map_or(Vec3::new(90.0, 0.0, 0.0), |at| {
            let (pitch, yaw) = direction_angles(at - body.origin);
            Vec3::new(-pitch, yaw, 0.0)
        });
        let angles = smooth_angles(self.last_angles, wanted, TURN_RATE, frametime);
        let distance = self.distance.min(168.0);
        let from = body.origin + Vec3::Z * if body.player { 17.0 } else { 0.0 };
        let eye = self.place(from, angles, distance, trace);
        self.last_angles = angles;
        (eye, angles)
    }

    fn place(
        &mut self,
        from: Vec3,
        angles: Vec3,
        distance: f32,
        trace: impl FnOnce(Vec3, Vec3) -> ChaseTrace,
    ) -> Vec3 {
        self.restart = false;
        let (forward, _, _) = angle_vectors(angles);
        let hit = trace(from, from - forward * distance);
        self.distance = hit.end.distance(from);
        hit.end + hit.normal * 4.0
    }
}

/// What follows from a change of `spec_autodirector_internal` while observing.
#[derive(Debug, Clone, PartialEq)]
pub struct DirectorChange {
    /// The command that tells the server.
    pub command: String,
    /// The main mode to ask for: the director needs the locked camera, the free one is without it.
    pub mode: Option<i32>,
}

/// The director's switch as the server last heard it (`0x100552d0`).
#[derive(Debug, Clone, Default)]
pub struct DirectorSwitch {
    sent: Option<f32>,
}

impl DirectorSwitch {
    /// Once a frame with the observer mode (0 while playing) and the cvar.
    pub fn check(&mut self, mode: i32, value: f32) -> Option<DirectorChange> {
        if mode == 0 || self.sent == Some(value) {
            return None;
        }
        self.sent = Some(value);
        let mode = match (value != 0.0, mode) {
            (false, 1) => Some(2),
            (true, 2) => Some(1),
            _ => None,
        };
        Some(DirectorChange {
            command: format!("spec_set_ad {value:.6}"),
            mode,
        })
    }
}

/// `VectorAngles` (`0x1006a990`): pitch (up is positive) and yaw, both 0 to 360.
fn direction_angles(v: Vec3) -> (f32, f32) {
    if v.x == 0.0 && v.y == 0.0 {
        return (if v.z > 0.0 { 90.0 } else { 270.0 }, 0.0);
    }
    let turn = |a: f32| if a < 0.0 { a + 360.0 } else { a };
    let yaw = turn(v.y.atan2(v.x).to_degrees());
    let pitch = turn(v.z.atan2(v.truncate().length()).to_degrees());
    (pitch, yaw)
}

/// One turn at most, as `0x1005d590` does it.
fn normalize(a: Vec3) -> Vec3 {
    let one = |a: f32| {
        if a > 180.0 {
            a - 360.0
        } else if a < -180.0 {
            a + 360.0
        } else {
            a
        }
    };
    Vec3::new(one(a.x), one(a.y), one(a.z))
}

/// `V_SmoothInterpolateAngles` (`0x1006d460`): turns `start` towards `end` with `rate` degrees a
/// second, slower within a quarter of `rate`.
fn smooth_angles(start: Vec3, end: Vec3, rate: f32, frametime: f32) -> Vec3 {
    let (start, end) = (normalize(start), normalize(end));
    let axis = |from: f32, to: f32| {
        let mut d = to - from;
        if d > 180.0 {
            d -= 360.0;
        } else if d < -180.0 {
            d += 360.0;
        }
        let left = d.abs();
        if left <= 0.01 {
            return to;
        }
        let slow = rate * 0.25;
        let mut step = rate * frametime;
        if slow > left {
            step *= (left / slow) * (left / slow);
        }
        if step <= left {
            from + step.copysign(d)
        } else {
            to
        }
    };
    normalize(Vec3::new(
        axis(start.x, end.x),
        axis(start.y, end.y),
        axis(start.z, end.z),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_camera_keeps_the_yaw_and_looks_at_what_the_player_aims_at() {
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        assert_eq!(EngineChase::from_cvars(&cvars), None);
        cvars.set("chase_active", "1");
        cvars.set("chase_right", "10");
        let chase = EngineChase::from_cvars(&cvars).expect("on");
        let look = Vec3::new(30.0, 0.0, 0.0);
        let eye = Vec3::new(0.0, 0.0, 64.0);
        let (place, angles) = chase.place(eye, Vec3::new(1.0, 2.0, 3.0), look, |_, to| to);
        let cos = 30f32.to_radians().cos();
        assert!((place - Vec3::new(-100.0 * cos, 10.0, 80.0)).length() < 1e-3);
        // Not 30: the original divides by the way along the view, not by the one on the ground.
        assert!((angles.x - 0.5f32.atan().to_degrees()).abs() < 1e-3);
        assert_eq!((angles.y, angles.z), (2.0, 3.0));
        // A wall right in front of the eye: the way counts as one unit at least.
        let near = |from: Vec3, _| from + Vec3::new(0.0, 0.0, -0.5);
        let (_, angles) = chase.place(eye, Vec3::ZERO, look, near);
        assert!((angles.x - 0.5f32.atan().to_degrees()).abs() < 1e-3);
    }

    fn open(_: Vec3, end: Vec3) -> ChaseTrace {
        ChaseTrace {
            end,
            normal: Vec3::ZERO,
        }
    }

    fn near(a: Vec3, b: [f32; 3]) -> bool {
        (a - Vec3::from(b)).abs().max_element() < 1e-3
    }

    fn player(origin: Vec3, angles: Vec3) -> ChaseTarget {
        ChaseTarget {
            origin,
            angles,
            player: true,
            solid: true,
        }
    }

    // The numbers in these tests come from a separate evaluation of the client's formulas.

    #[test]
    fn the_turn_is_120_degrees_a_second_and_slows_down_near_the_end() {
        let to = Vec3::new(7.5, -22.5, 0.0);
        let one = smooth_angles(Vec3::ZERO, to, TURN_RATE, 0.01);
        assert!(near(one, [0.075, -0.675, 0.0]), "{one:?}");
        // Far away: the whole 1.2 degrees, the short way round.
        let far = smooth_angles(
            Vec3::new(0.0, 170.0, 0.0),
            Vec3::new(0.0, -90.0, 0.0),
            TURN_RATE,
            0.01,
        );
        assert!(near(far, [0.0, 171.2, 0.0]), "{far:?}");
        // A long frame ends on the target.
        assert_eq!(smooth_angles(Vec3::ZERO, to, TURN_RATE, 1.0), to);
    }

    #[test]
    fn the_director_camera_after_one_and_eight_seconds() {
        let at = player(Vec3::new(256.0, 2180.0, 0.0), Vec3::new(-5.0, 0.0, 0.0));
        let mut camera = ChaseCamera::default();
        let mut views = Vec::new();
        for _ in 0..800 {
            views.push(camera.directed(&at, 0.01, open));
        }
        for (frame, eye, angles) in [
            (
                1,
                [128.008_99, 2_181.507_9, 17.167_552],
                [0.075, -0.675, 0.0],
            ),
            (
                100,
                [133.813_84, 2_217.201_7, 25.400_722],
                [3.763_064, -16.933_796, 0.0],
            ),
            (
                800,
                [137.796_66, 2_226.808_3, 31.864_416],
                [6.668_705, -21.603_481, 0.0],
            ),
        ] {
            let (e, a) = views[frame - 1];
            assert!(near(e, eye) && near(a, angles), "{frame}: {e:?} {a:?}");
        }
    }

    #[test]
    fn the_director_goes_further_from_the_dead_and_after_the_own_death() {
        let origin = Vec3::new(256.0, 2180.0, 0.0);
        let mut dead = player(origin, Vec3::ZERO);
        dead.solid = false;
        let mut camera = ChaseCamera::default();
        camera.first_person(Vec3::new(12.5, -22.5, 0.0));
        let (eye, angles) = camera.directed(&dead, 0.01, open);
        assert!(near(angles, [12.5, -22.5, 0.0]), "{angles:?}");
        assert!(near(eye, [82.819_86, 2_251.733_6, 43.556_406]), "{eye:?}");

        let mut camera = ChaseCamera::default();
        camera.death(&player(origin, Vec3::ZERO), None, 0.01, open);
        camera.first_person(Vec3::new(22.5, -22.5, 0.0));
        camera.restart = true;
        let at = player(origin, Vec3::new(-5.0, 0.0, 0.0));
        let (eye, angles) = camera.directed(&at, 0.01, open);
        assert!(near(angles, [22.5, -22.5, 0.0]), "{angles:?}");
        assert!(near(eye, [92.117_75, 2_247.882_3, 90.475_22]), "{eye:?}");
    }

    #[test]
    fn a_wall_pulls_the_camera_in_and_it_backs_off_slowly() {
        let at = player(Vec3::ZERO, Vec3::new(-12.5, 22.5, 0.0));
        let mut camera = ChaseCamera::default();
        let (eye, _) = camera.directed(&at, 0.01, |from, _| ChaseTrace {
            end: from - Vec3::X * 40.0,
            normal: Vec3::X,
        });
        assert_eq!(eye, Vec3::new(-36.0, 0.0, 17.0), "4 units off the wall");
        let (eye, _) = camera.directed(&at, 0.01, open);
        assert!(near(eye, [-40.32, 0.0, 17.0]), "32 units a second: {eye:?}");
        // The plain camera jumps out again.
        let (eye, _) = camera.plain(&at, Some(Vec3::ZERO), DEFAULT_CHASE_DISTANCE, open);
        assert!(near(eye, [-112.0, 0.0, 17.0]), "{eye:?}");
    }

    #[test]
    fn the_death_camera_stops_at_168_units() {
        let body = player(Vec3::ZERO, Vec3::ZERO);
        let killer = Some(Vec3::new(300.0, 400.0, 50.0));
        let mut camera = ChaseCamera::default();
        let mut view = (Vec3::ZERO, Vec3::ZERO);
        for _ in 0..300 {
            view = camera.death(&body, killer, 0.01, open);
        }
        assert!(near(view.0, [-106.158_6, -129.686_6, 5.349_34]), "{view:?}");
        assert!(near(view.1, [-3.976_606, 50.697, 0.0]), "{view:?}");

        // Killed by the world, or by itself: down.
        let mut camera = ChaseCamera::default();
        camera.first_person(Vec3::new(5.0, 90.0, 0.0));
        for _ in 0..100 {
            view = camera.death(&body, None, 0.01, open);
        }
        assert!(near(view.1, [80.664_98, 9.851_904, 0.0]), "{view:?}");
        assert!(
            near(view.0, [-25.416_976, -4.413_99, 173.933_79]),
            "{view:?}"
        );
        let mut own = ChaseCamera::default();
        own.first_person(Vec3::new(5.0, 90.0, 0.0));
        for _ in 0..100 {
            view.1 = own.death(&body, Some(body.origin), 0.01, open).1;
        }
        assert!(near(view.1, [80.664_98, 9.851_904, 0.0]), "{view:?}");
    }

    #[test]
    fn the_director_switch_tells_the_server_and_changes_the_camera_once() {
        let mut switch = DirectorSwitch::default();
        assert_eq!(switch.check(0, 1.0), None, "not while playing");
        let first = switch.check(1, 1.0).unwrap();
        assert_eq!(first.command, "spec_set_ad 1.000000");
        assert_eq!(first.mode, None);
        assert_eq!(switch.check(2, 1.0), None);
        let off = switch.check(1, 0.0).unwrap();
        assert_eq!(
            (off.command.as_str(), off.mode),
            ("spec_set_ad 0.000000", Some(2))
        );
        assert_eq!(switch.check(2, 1.0).unwrap().mode, Some(1));
        assert_eq!(switch.check(4, 0.0).unwrap().mode, None);
    }
}
