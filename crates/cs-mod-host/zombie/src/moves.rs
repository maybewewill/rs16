//! The movements, in the order in which every player model of the game has them.

use crate::skeleton::{Arm, Leg, Pose};
use glam::{Vec3, vec3};
use std::f32::consts::{PI, TAU};

/// How high the middle of a standing and of a crouching player is over the feet.
const STANDING: Vec3 = vec3(0.0, 0.0, 36.0);
const CROUCHING: Vec3 = vec3(0.0, 0.0, 18.0);

pub struct Move<P = Pose> {
    pub name: &'static str,
    pub fps: f32,
    pub looped: bool,
    /// The number and the weight of the activity by which the game looks for it.
    pub activity: (usize, usize),
    /// How far one round brings the player.
    pub stride: f32,
    /// The point of the body that is the middle of the model in the game.
    pub middle: Vec3,
    /// Nothing may be below the floor (somebody lies on it).
    pub lies: bool,
    /// One row of poses, or nine: looking up, ahead and down, each to the left, ahead and to
    /// the right.
    pub blends: Vec<Vec<P>>,
}

/// The arms stretched out for the next victim, the back bent, one foot dragged behind.
pub fn stand() -> Pose {
    Pose {
        hips: vec3(-2.5, 0.0, 34.4),
        pelvis: vec3(2.0, 9.0, 0.0),
        back: vec3(5.0, 27.0, 0.0),
        yaw: 0.0,
        head: vec3(8.0, 4.0, 0.0),
        jaw: -12.0,
        aim: 0.0,
        loose: 0.0,
        arms: [
            Arm {
                at: vec3(21.5, 8.0, -1.5),
                elbow: vec3(-0.2, 0.7, -0.8),
                hand: vec3(62.0, -46.0, 0.0),
                curl: 26.0,
                collar: vec3(0.0, 0.0, -12.0),
            },
            Arm {
                at: vec3(16.0, 9.5, -9.0),
                elbow: vec3(-0.5, 0.8, -0.5),
                hand: vec3(48.0, -38.0, 0.0),
                curl: 32.0,
                collar: vec3(-9.0, 0.0, -8.0),
            },
        ],
        legs: [
            Leg {
                at: vec3(8.0, 5.0, 0.0),
                pitch: 0.0,
                yaw: 8.0,
                toes: 0.0,
                knee: vec3(1.0, 0.15, 0.0),
            },
            Leg {
                at: vec3(-5.0, -6.0, 0.0),
                pitch: 0.0,
                yaw: 36.0,
                toes: 0.0,
                knee: vec3(1.0, 0.35, 0.0),
            },
        ],
    }
}

fn crouch() -> Pose {
    let mut p = stand();
    p.hips = vec3(-5.0, 0.0, 18.5);
    p.pelvis = vec3(2.0, 26.0, 0.0);
    p.back = vec3(4.0, 30.0, 0.0);
    p.head = vec3(8.0, -30.0, 0.0);
    p.aim = -22.0;
    p.arms[0].at = vec3(21.0, 8.5, -6.0);
    p.arms[1].at = vec3(16.5, 10.0, -11.0);
    p.legs[0] = Leg {
        at: vec3(9.0, 6.4, 0.0),
        pitch: 0.0,
        yaw: 14.0,
        toes: 0.0,
        knee: vec3(1.0, 0.5, 0.4),
    };
    p.legs[1] = Leg {
        at: vec3(-10.0, -6.6, 0.0),
        pitch: 42.0,
        yaw: 12.0,
        toes: 42.0,
        knee: vec3(1.0, 0.5, -0.3),
    };
    p
}

/// `count` poses of a round that ends where it begins.
fn round(count: usize, pose: impl Fn(f32) -> Pose) -> Vec<Pose> {
    (0..count)
        .map(|n| pose(n as f32 / (count - 1) as f32))
        .collect()
}

fn wave(t: f32, later: f32) -> f32 {
    ((t + later) * TAU).sin()
}

/// Swaying of the upper body, one round.
fn sway(mut p: Pose, t: f32) -> Pose {
    p.back += vec3(3.0 * wave(t, 0.0), 2.0 * wave(t, 0.2), 2.5 * wave(t, 0.6));
    p.head += vec3(5.0 * wave(t, 0.15), 3.0 * wave(t, 0.4), 4.0 * wave(t, 0.7));
    p.jaw += 4.0 * wave(t, 0.3);
    p.arms[0].at += vec3(wave(t, 0.1), 0.6 * wave(t, 0.5), 1.4 * wave(t, 0.0));
    p.arms[1].at += vec3(1.2 * wave(t, 0.6), 0.6 * wave(t, 0.1), 1.6 * wave(t, 0.45));
    p.arms[0].curl += 9.0 * wave(t, 0.25);
    p.arms[1].curl += 9.0 * wave(t, 0.8);
    p
}

/// The nine directions to look to.
fn aimed(poses: Vec<Pose>) -> Vec<Vec<Pose>> {
    let mut all = Vec::new();
    for down in [-45.0, 0.0, 45.0_f32] {
        for left in [90.0, 0.0, -90.0_f32] {
            let look = |p: &Pose| {
                let mut p = *p;
                p.yaw += left;
                p.back += vec3(0.0, down * 0.3, left * 0.74);
                p.head.y += down * 0.85;
                p.aim += down * 0.85;
                p
            };
            all.push(poses.iter().map(look).collect());
        }
    }
    all
}

/// A foot of somebody who walks: how far in front it is, how high, and how it is turned.
struct Gait {
    stride: f32,
    /// The part of a round that the foot stands on the floor, and where it comes down.
    stands: f32,
    front: f32,
    lift: f32,
    /// How the foot leaves the floor and comes down on it.
    leaves: f32,
    comes: f32,
}

impl Gait {
    fn foot(&self, t: f32, leg: &mut Leg) {
        let t = t.rem_euclid(1.0);
        let back = self.front - self.stride * self.stands;
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t.clamp(0.0, 1.0);
        if t < self.stands {
            let s = t / self.stands;
            leg.at.x = self.front - self.stride * t;
            leg.at.z = 0.0;
            leg.pitch = if s < 0.5 {
                mix(self.comes, 0.0, s / 0.22)
            } else {
                mix(0.0, self.leaves, (s - 0.62) / 0.38)
            };
            leg.toes = leg.pitch.max(0.0);
            return;
        }
        let long = 1.0 - self.stands;
        let s = (t - self.stands) / long;
        // The foot leaves and meets the floor as fast as the floor goes by.
        let speed = -self.stride * long;
        let (s2, s3) = (s * s, s * s * s);
        leg.at.x = (2.0 * s3 - 3.0 * s2 + 1.0) * back
            + (s3 - 2.0 * s2 + s) * speed
            + (3.0 * s2 - 2.0 * s3) * self.front
            + (s3 - s2) * speed;
        leg.at.z = self.lift * (PI * s.powf(0.8)).sin().max(0.0);
        leg.pitch = if s < 0.35 {
            mix(self.leaves, self.leaves * 1.35, s / 0.35)
        } else {
            mix(self.leaves * 1.35, self.comes, (s - 0.35) / 0.6)
        };
        leg.toes = mix(self.leaves, 0.0, s / 0.3).max(0.0);
    }
}

/// Seen from a player who moves, the floor goes by one stride in `count` pictures, but a round
/// has one picture less, because the last one is the first one again.
fn stride(whole: f32, count: usize) -> f32 {
    whole * (count - 1) as f32 / count as f32
}

const WALK: f32 = 64.0;
const RUN: f32 = 160.0;
const CREEP: f32 = 72.0;

fn walk(t: f32) -> Pose {
    let mut p = sway(stand(), t);
    let stride = stride(WALK, 33);
    let good = Gait {
        stride,
        stands: 0.62,
        front: 17.0,
        lift: 4.5,
        leaves: 48.0,
        comes: -14.0,
    };
    // The other foot is dragged over the floor.
    let lame = Gait {
        stride,
        stands: 0.52,
        front: 9.0,
        lift: 0.7,
        leaves: 34.0,
        comes: 0.0,
    };
    good.foot(t, &mut p.legs[0]);
    lame.foot(t + 0.46, &mut p.legs[1]);
    let sunk = wave(t, 0.42);
    p.hips = vec3(
        -1.5,
        1.6 * wave(t, 0.02),
        33.4 + 0.9 * wave(2.0 * t, 0.55) - 0.7 * sunk,
    );
    p.pelvis = vec3(
        -4.5 * sunk,
        11.0 + 2.5 * wave(2.0 * t, 0.2),
        9.0 * wave(t, 0.7),
    );
    p.arms[0].at += vec3(2.0 * wave(t, 0.7), 0.0, 1.0 * wave(2.0 * t, 0.0));
    p.arms[1].at += vec3(2.0 * wave(t, 0.2), 0.0, 1.0 * wave(2.0 * t, 0.3));
    p
}

fn run(t: f32) -> Pose {
    let mut p = sway(stand(), t);
    let stride = stride(RUN, 37);
    let left = Gait {
        stride,
        stands: 0.23,
        front: 16.5,
        lift: 12.0,
        leaves: 52.0,
        comes: -10.0,
    };
    let right = Gait {
        stride,
        stands: 0.22,
        front: 14.0,
        lift: 8.5,
        leaves: 46.0,
        comes: 0.0,
    };
    left.foot(t, &mut p.legs[0]);
    right.foot(t + 0.5, &mut p.legs[1]);
    p.legs[1].yaw = 22.0;
    p.legs[0].at.y = 3.6;
    p.legs[1].at.y = -4.4;
    // Low on each foot, high between the steps.
    p.hips = vec3(-1.0, 1.0 * wave(t, 0.13), 34.0 + 1.7 * wave(2.0 * t, 0.52));
    p.pelvis = vec3(
        5.0 * wave(t, 0.6),
        17.0 + 3.0 * wave(2.0 * t, 0.3),
        12.0 * wave(t, 0.7),
    );
    p.arms[0].at += vec3(2.4 * wave(t, 0.7), 0.0, 1.6 * wave(2.0 * t, 0.1));
    p.arms[1].at += vec3(2.4 * wave(t, 0.2), 0.0, 1.6 * wave(2.0 * t, 0.4));
    p
}

fn creep(t: f32) -> Pose {
    let mut p = sway(crouch(), t);
    let stride = stride(CREEP, 31);
    let left = Gait {
        stride,
        stands: 0.56,
        front: 17.0,
        lift: 5.0,
        leaves: 50.0,
        comes: -6.0,
    };
    let right = Gait {
        stride,
        stands: 0.54,
        front: 15.0,
        lift: 3.0,
        leaves: 50.0,
        comes: 0.0,
    };
    left.foot(t, &mut p.legs[0]);
    right.foot(t + 0.5, &mut p.legs[1]);
    for (leg, y) in p.legs.iter_mut().zip([5.6, -5.6]) {
        leg.at.y = y;
        leg.knee = vec3(1.0, 0.45, 0.3);
    }
    p.hips = vec3(-3.0, 1.5 * wave(t, 0.05), 19.5 + 0.8 * wave(2.0 * t, 0.5));
    p.pelvis = vec3(5.0 * wave(t, 0.55), 27.0, 10.0 * wave(t, 0.7));
    p
}

/// The pose at a time between keys, with the corners rounded over `soft` seconds.
fn between(keys: &[(f32, Pose)], t: f32, soft: f32) -> Pose {
    let at = |t: f32| {
        let next = keys.iter().position(|k| k.0 > t).unwrap_or(keys.len());
        let (a, b) = (&keys[next.max(1) - 1], &keys[next.min(keys.len() - 1)]);
        let long = (b.0 - a.0).max(1e-3);
        Pose::mix(&a.1, &b.1, ((t - a.0) / long).clamp(0.0, 1.0))
    };
    let mut p = at(t - soft);
    for n in 1..7 {
        p = Pose::mix(
            &p,
            &at(t + soft * (n as f32 / 3.0 - 1.0)),
            1.0 / (n + 1) as f32,
        );
    }
    p
}

/// `count` poses at `fps` through the keys.
fn keyed(keys: &[(f32, Pose)], count: usize, fps: f32, soft: f32) -> Vec<Pose> {
    (0..count)
        .map(|n| between(keys, n as f32 / fps, soft))
        .collect()
}

/// A blow with the right claws from above, and one with the left ones after it.
fn slash(base: Pose) -> Vec<Pose> {
    let blow = |arm: usize, at: Vec3, turn: f32, bend: f32| {
        let mut p = base;
        p.arms[arm].at = at;
        p.arms[arm].curl = 34.0;
        p.arms[arm].hand = vec3(if at.x < 10.0 { 80.0 } else { 40.0 }, -14.0, 0.0);
        p.arms[arm].collar = vec3(0.0, 0.0, -14.0 - turn.abs() * 0.3);
        let other = &mut p.arms[1 - arm];
        other.at += vec3(-5.0, 1.5, -2.0);
        let way = if arm == 1 { 1.0 } else { -1.0 };
        p.back += vec3(-turn * way * 0.2, bend, turn * way);
        p.head += vec3(-8.0 * way, -4.0, 6.0 * way);
        p.jaw = 6.0;
        p
    };
    let raised = vec3(7.0, 11.0, 13.0);
    let ahead = vec3(23.0, 4.0, 3.0);
    let through = vec3(15.0, -7.0, -11.0);
    let mut keys = vec![
        (0.0, blow(1, raised, -26.0, -6.0)),
        (0.12, blow(1, ahead, 6.0, 8.0)),
        (0.22, blow(1, through, 32.0, 14.0)),
        (0.36, blow(1, through + vec3(-2.0, 2.0, -1.0), 28.0, 12.0)),
        (0.52, blow(0, raised, -20.0, -4.0)),
        (0.64, blow(0, ahead, 6.0, 8.0)),
        (0.74, blow(0, through, 28.0, 13.0)),
        (0.9, blow(0, through + vec3(-1.0, 3.0, 0.0), 22.0, 10.0)),
        (1.2, base),
    ];
    // The other hand is up again before its blow.
    keys[3].1.arms[0].at = vec3(12.0, 10.0, 6.0);
    keyed(&keys, 21, 15.0, 0.03)
}

fn jump(t: f32) -> Pose {
    let tucked = |high: f32, back: f32| {
        let mut p = stand();
        p.hips = vec3(-1.0, 0.0, 35.0);
        p.pelvis = vec3(0.0, 14.0, 0.0);
        p.legs[0].at = vec3(11.0 - back, 4.4, high);
        p.legs[1].at = vec3(-7.0 - back, -5.0, high * 0.62);
        for (leg, pitch) in p.legs.iter_mut().zip([18.0, 52.0]) {
            leg.pitch = pitch;
            leg.toes = 0.0;
        }
        p
    };
    let keys = [
        (0.0, tucked(1.0, 6.0)),
        (0.22, tucked(15.0, 0.0)),
        (0.5, tucked(12.0, 0.0)),
        (0.8, tucked(3.0, -2.0)),
        (1.7, tucked(2.0, -1.0)),
    ];
    between(&keys, t, 0.06)
}

fn swim(t: f32, strokes: f32) -> Pose {
    let mut p = stand();
    p.hips = vec3(-6.0, 0.0, 36.0 + 0.8 * wave(t, 0.0));
    p.pelvis = vec3(
        6.0 * wave(t, 0.0),
        14.0 + 34.0 * strokes,
        8.0 * wave(t, 0.25),
    );
    p.back = vec3(4.0 * wave(t, 0.5), 16.0, 8.0 * wave(t, 0.0));
    p.head = vec3(0.0, -34.0 * strokes, 0.0);
    for (n, arm) in p.arms.iter_mut().enumerate() {
        let a = (t + n as f32 * 0.5) * TAU;
        let wide = vec3(9.0 * a.cos(), 0.0, 8.0 * a.sin()) * (0.4 + 0.6 * strokes);
        arm.at = vec3(13.0, 9.0, -3.0) + wide;
        arm.curl = 14.0;
    }
    for (n, leg) in p.legs.iter_mut().enumerate() {
        let a = wave(t, n as f32 * 0.5);
        let y = [4.6, -4.6][n];
        leg.at = vec3(
            -14.0 - 14.0 * strokes + 8.0 * a,
            y,
            8.0 + 9.0 * strokes + 2.0 * a,
        );
        leg.pitch = 62.0 + 14.0 * a;
        leg.yaw = 8.0;
        leg.toes = 0.0;
    }
    p
}

// ---- Dying -------------------------------------------------------------------------------------

/// Limbs that hang on the body.
fn limp(mut p: Pose, hands: [Vec3; 2], curl: f32) -> Pose {
    p.loose = 1.0;
    p.jaw = 2.0;
    for (arm, at) in p.arms.iter_mut().zip(hands) {
        arm.at = at;
        arm.hand = vec3(40.0, 12.0, 0.0);
        arm.curl = curl;
        arm.collar = Vec3::ZERO;
        arm.elbow = vec3(-0.6, 0.6, -0.3);
    }
    p
}

/// Flat on the back, the head away from where the body looked.
fn on_back(at: Vec3) -> Pose {
    let mut p = limp(
        stand(),
        [vec3(-3.5, 23.0, 5.0), vec3(-3.5, 19.0, -11.0)],
        20.0,
    );
    p.hips = at + vec3(0.0, 0.0, 3.0);
    p.pelvis = vec3(0.0, -88.0, 4.0);
    p.back = vec3(3.0, 4.0, 5.0);
    p.head = vec3(16.0, -4.0, 22.0);
    p.legs[0] = Leg {
        at: at + vec3(36.0, 9.0, 0.0),
        pitch: -62.0,
        yaw: 24.0,
        toes: 0.0,
        knee: vec3(0.1, 0.5, 1.0),
    };
    p.legs[1] = Leg {
        at: at + vec3(27.0, -11.0, 0.0),
        pitch: -40.0,
        yaw: 34.0,
        toes: 0.0,
        knee: vec3(0.1, 0.5, 1.0),
    };
    p
}

/// Flat on the face.
fn on_face(at: Vec3) -> Pose {
    let mut p = limp(stand(), [vec3(1.0, 15.0, 19.0), vec3(1.0, 19.0, 4.0)], 18.0);
    p.hips = at + vec3(0.0, 0.0, 3.0);
    p.pelvis = vec3(0.0, 88.0, -5.0);
    p.back = vec3(-3.0, 2.0, 4.0);
    p.head = vec3(14.0, -12.0, 40.0);
    p.legs[0] = Leg {
        at: at + vec3(-36.0, 6.0, 0.0),
        pitch: 78.0,
        yaw: 10.0,
        toes: -30.0,
        knee: vec3(0.1, 0.4, -1.0),
    };
    p.legs[1] = Leg {
        at: at + vec3(-29.0, -10.0, 0.0),
        pitch: 76.0,
        yaw: 30.0,
        toes: -30.0,
        knee: vec3(0.1, 1.0, -0.6),
    };
    p
}

/// On the side: 1 on the right one, -1 on the left one.
fn on_side(at: Vec3, way: f32) -> Pose {
    let mut p = limp(
        stand(),
        [vec3(15.0, 5.0, -3.0), vec3(13.0, 4.0, -7.0)],
        34.0,
    );
    // The upper arm lies in front of the body.
    let upper = &mut p.arms[(way < 0.0) as usize];
    upper.at = vec3(14.0, -9.0, -5.0);
    upper.elbow = vec3(0.4, -0.6, -1.0);
    p.hips = at + vec3(0.0, 0.0, 5.0);
    p.pelvis = vec3(82.0 * way, 0.0, -10.0 * way);
    p.back = vec3(5.0 * way, 26.0, 0.0);
    p.head = vec3(10.0 * way, 14.0, 0.0);
    for (n, leg) in p.legs.iter_mut().enumerate() {
        let below = (n == 1) == (way > 0.0);
        let x = if below { 14.0 } else { 20.0 };
        leg.at = at + vec3(x, 26.0 * way, if below { 0.0 } else { 3.0 });
        leg.pitch = 20.0;
        leg.yaw = if n == 0 { 70.0 * way } else { -70.0 * way };
        leg.knee = vec3(1.0, 0.0, 0.2);
        leg.toes = 0.0;
    }
    p
}

/// Struck, with the weight going to `way`.
fn struck(way: Vec3, bend: Vec3) -> Pose {
    let mut p = stand();
    p.hips += way * 0.35;
    p.pelvis += vec3(-way.y, way.x, 0.0) * 1.6;
    p.back += bend;
    p.head += bend * 0.6;
    p.jaw = 6.0;
    p.arms[0].at += vec3(-6.0, 5.0, 4.0) - way * 0.8;
    p.arms[1].at += vec3(-4.0, 6.0, 7.0) - way * 0.8;
    p
}

/// On the knees, upright for a last moment.
fn kneeling(at: Vec3) -> Pose {
    let mut p = limp(
        stand(),
        [vec3(7.0, 10.0, -19.0), vec3(4.0, 11.0, -20.0)],
        26.0,
    );
    p.hips = at + vec3(0.0, 0.0, 17.5);
    p.pelvis = vec3(0.0, 4.0, 0.0);
    p.back = vec3(5.0, 22.0, 0.0);
    p.head = vec3(8.0, 18.0, 0.0);
    for (leg, y) in p.legs.iter_mut().zip([5.0, -5.4]) {
        *leg = Leg {
            at: at + vec3(-12.0, y, 0.0),
            pitch: 74.0,
            yaw: 6.0,
            toes: 60.0,
            knee: vec3(1.0, 0.2, -0.5),
        };
    }
    p
}

fn shaken(mut p: Pose, by: f32) -> Pose {
    p.hips.z += by * 1.6;
    p.head.x -= by * 9.0;
    p.back.y += by * 7.0;
    for arm in &mut p.arms {
        arm.at.x += by * 4.0;
    }
    p
}

/// The keys of a fall that ends in `end` after `long` seconds.
fn fall(hit: Pose, down: &[(f32, Pose)], end: Pose, long: f32) -> Vec<(f32, Pose)> {
    let mut keys = vec![(0.0, stand()), (0.09, hit)];
    keys.extend_from_slice(down);
    keys.push((long, end));
    keys.push((long + 0.1, shaken(end, 1.0)));
    keys.push((long + 0.24, end));
    keys
}

fn deaths() -> Vec<Move> {
    let none = Vec3::ZERO;
    let half = |a: Pose, b: Pose, t: f32, up: f32| {
        let mut p = Pose::mix(&a, &b, t);
        p.hips.z += up;
        p
    };
    let back_hit = struck(vec3(-9.0, 0.0, 0.0), vec3(0.0, -24.0, 8.0));
    let side_hit = |way: f32| struck(vec3(0.0, -7.0 * way, 0.0), vec3(12.0 * way, 4.0, 0.0));
    let front_hit = struck(vec3(8.0, 0.0, 0.0), vec3(0.0, 20.0, 0.0));
    let far_back = on_back(vec3(-12.0, 0.0, 0.0));
    let near_back = on_back(vec3(-5.0, 1.0, 0.0));
    let face = on_face(vec3(6.0, 0.0, 0.0));
    let kneel = kneeling(vec3(2.0, 0.0, 0.0));
    let after = on_face(vec3(3.0, 0.0, 0.0));
    let mut folded = struck(none, vec3(0.0, 34.0, 0.0));
    folded.hips.z -= 6.0;
    folded.arms = [stand().arms[0], stand().arms[1]].map(|mut a| {
        a.at = vec3(9.0, 1.0, -17.0);
        a
    });
    let mut crouch_hit = crouch();
    crouch_hit.back.y -= 18.0;
    let mut crouch_end = on_back(vec3(-8.0, 0.0, 0.0));
    crouch_end.legs[1].at.x -= 6.0;
    let falls = [
        (
            "death1",
            36,
            (67, 1),
            fall(
                back_hit,
                &[(0.3, half(back_hit, far_back, 0.42, 5.0))],
                far_back,
                0.62,
            ),
        ),
        (
            "death2",
            41,
            (36, 2),
            fall(
                side_hit(1.0),
                &[(0.42, half(side_hit(1.0), on_side(none, 1.0), 0.5, 4.0))],
                on_side(vec3(0.0, -8.0, 0.0), 1.0),
                0.75,
            ),
        ),
        (
            "death3",
            106,
            (69, 1),
            fall(
                front_hit,
                &[
                    (0.55, kneel),
                    (1.15, sunk(kneel)),
                    (1.6, half(kneel, after, 0.45, 3.0)),
                ],
                after,
                1.95,
            ),
        ),
        (
            "head",
            56,
            (66, 1),
            fall(
                struck(vec3(-6.0, 0.0, 0.0), vec3(0.0, -34.0, 12.0)),
                &[(0.4, half(back_hit, near_back, 0.4, 3.0))],
                near_back,
                0.78,
            ),
        ),
        (
            "gutshot",
            54,
            (68, 1),
            fall(folded, &[(0.5, kneel), (0.85, sunk(kneel))], after, 1.25),
        ),
        (
            "left",
            66,
            (36, 1),
            fall(
                side_hit(-1.0),
                &[(0.45, half(side_hit(-1.0), on_side(none, -1.0), 0.5, 4.0))],
                on_side(vec3(0.0, 8.0, 0.0), -1.0),
                0.8,
            ),
        ),
        (
            "back",
            56,
            (37, 1),
            fall(
                back_hit,
                &[(0.34, half(back_hit, far_back, 0.4, 5.0))],
                far_back,
                0.7,
            ),
        ),
        (
            "right",
            66,
            (36, 1),
            fall(
                side_hit(1.0),
                &[(0.45, half(side_hit(1.0), on_side(none, 1.0), 0.5, 4.0))],
                on_side(vec3(0.0, -8.0, 0.0), 1.0),
                0.8,
            ),
        ),
        (
            "forward",
            37,
            (38, 1),
            fall(
                front_hit,
                &[(0.34, half(front_hit, face, 0.45, 3.0))],
                face,
                0.62,
            ),
        ),
        ("crouch_die", 31, (0, 0), {
            let mut keys = fall(
                crouch_hit,
                &[(0.28, half(crouch_hit, crouch_end, 0.45, 2.0))],
                crouch_end,
                0.5,
            );
            keys[0].1 = crouch();
            keys
        }),
    ];
    let of = |(name, frames, activity, keys): (&'static str, usize, _, Vec<(f32, Pose)>)| {
        let count = frames / 2 + 1;
        let fps = 30.0 * (count - 1) as f32 / (frames - 1) as f32;
        let middle = if name == "crouch_die" {
            CROUCHING
        } else {
            STANDING
        };
        let blends = vec![keyed(&keys, count, fps, 0.05)];
        Move {
            name,
            fps,
            looped: false,
            activity,
            stride: 0.0,
            middle,
            lies: true,
            blends,
        }
    };
    falls.into_iter().map(of).collect()
}

/// The last strength goes: the back sinks.
fn sunk(mut p: Pose) -> Pose {
    p.back.y += 14.0;
    p.head.y += 12.0;
    p.head.x += 8.0;
    p
}

/// The names of the sequences 10 to 98, in which a player holds something. Claws need only the
/// ones of the knife; the others look the same.
const HELD: [(&str, &[&str]); 18] = [
    ("carbine", &["aim", "shoot", "reload"]),
    ("onehanded", &["aim", "shoot", "reload"]),
    ("dualpistols", &["aim", "shoot", "shoot2", "reload"]),
    ("rifle", &["aim", "shoot", "reload"]),
    ("mp5", &["aim", "shoot", "reload"]),
    ("shotgun", &["aim", "shoot", "reload"]),
    ("m249", &["aim", "shoot", "reload"]),
    ("", &[]),
    ("grenade", &["aim", "shoot"]),
    ("c4", &["aim", "shoot", "reload"]),
    ("dualpistols", &["aim", "shoot", "shoot2", "reload"]),
    ("knife", &["aim", "shoot"]),
    ("ak47", &["aim", "shoot", "reload"]),
    ("shieldgren", &["aim", "shoot"]),
    ("shieldknife", &["aim", "shoot"]),
    ("shieldgun", &["aim", "shoot", "reload"]),
    ("shielded", &["aim"]),
    ("", &[]),
];

/// The names of all sequences between the legs and the deaths, and which of the four real ones
/// each shows: 0 and 1 standing, 2 and 3 crouching, the odd ones with a blow.
fn held() -> Vec<(String, usize)> {
    let mut all = Vec::new();
    for (what, does) in HELD {
        // Grenades stand first and crouch then, and nobody reloads a bomb while crouching.
        let stances = if what == "grenade" {
            ["ref", "crouch"]
        } else {
            ["crouch", "ref"]
        };
        for stance in stances {
            for action in does {
                if what == "c4" && stance == "crouch" && *action == "reload" {
                    continue;
                }
                let blow = action.starts_with("shoot") as usize;
                let own = if stance == "crouch" { 2 } else { 0 } + blow;
                all.push((format!("{stance}_{action}_{what}"), own));
            }
        }
        if what.is_empty() && all.len() < 50 {
            all.push(("I_am_a_stupid_placeholder".into(), 0));
            all.push(("so_am_I".into(), 0));
        }
    }
    all
}

pub struct Moves<P = Pose> {
    pub all: Vec<Move<P>>,
    /// The names of the sequences in their order, and which movement each of them shows.
    pub list: Vec<(String, usize)>,
}

/// The movements of the whole body: 111 names, as the game has them.
pub fn body() -> Moves {
    let whole = |name, fps, looped, activity, stride, middle, poses| Move {
        name,
        fps,
        looped,
        activity: (activity, (activity > 0) as usize),
        stride,
        middle,
        lies: false,
        blends: vec![poses],
    };
    let idle = |t: f32| {
        let mut p = sway(stand(), t);
        p.hips += vec3(
            0.5 * wave(t, 0.3),
            1.2 * wave(t, 0.0),
            0.35 * wave(2.0 * t, 0.1),
        );
        p.pelvis += vec3(2.5 * wave(t, 0.0), 1.5 * wave(t, 0.3), 3.0 * wave(t, 0.6));
        p
    };
    let low = |t: f32| {
        let mut p = sway(crouch(), t);
        p.hips += vec3(
            0.4 * wave(t, 0.3),
            0.8 * wave(t, 0.0),
            0.3 * wave(2.0 * t, 0.1),
        );
        p
    };
    let leap = || (0..31).map(|n| jump(n as f32 / 18.0)).collect::<Vec<_>>();
    // The legs of these ten carry all the others.
    let mut all = vec![
        whole("dummy", 24.0, true, 0, 0.0, STANDING, round(2, |_| stand())),
        whole("idle1", 5.0, true, 1, 0.0, STANDING, round(21, idle)),
        whole("crouch_idle", 5.0, true, 18, 0.0, CROUCHING, round(16, low)),
        whole("walk", 30.0, true, 3, WALK, STANDING, round(33, walk)),
        whole("run", 60.0, true, 4, RUN, STANDING, round(37, run)),
        whole(
            "crouchrun",
            30.0,
            true,
            17,
            CREEP,
            CROUCHING,
            round(31, creep),
        ),
        whole("jump", 18.0, false, 7, 0.0, STANDING, leap()),
        whole("longjump", 18.0, false, 8, 0.0, STANDING, leap()),
        whole(
            "swim",
            15.0,
            true,
            6,
            0.0,
            STANDING,
            round(26, |t| swim(t, 1.0)),
        ),
        whole(
            "treadwater",
            8.0,
            true,
            50,
            0.0,
            STANDING,
            round(21, |t| swim(t, 0.15)),
        ),
    ];
    let nine = |name, fps, looped, middle, poses| Move {
        blends: aimed(poses),
        ..whole(name, fps, looped, 0, 0.0, middle, Vec::new())
    };
    let mut list: Vec<(String, usize)> = Vec::new();
    list.extend(all.iter().enumerate().map(|(n, m)| (m.name.to_string(), n)));
    list.extend(
        held()
            .into_iter()
            .map(|(name, own)| (name, all.len() + own)),
    );
    all.extend([
        nine("ref", 6.0, true, STANDING, round(16, |t| sway(stand(), t))),
        nine("ref", 15.0, false, STANDING, slash(stand())),
        nine(
            "crouch",
            6.0,
            true,
            CROUCHING,
            round(16, |t| sway(crouch(), t)),
        ),
        nine("crouch", 15.0, false, CROUCHING, slash(crouch())),
    ]);
    let hurt_from = all.len();
    let flinch = |bend: Vec3, head: Vec3| {
        let mut p = stand();
        p.back += bend;
        p.head += head;
        p.jaw = 6.0;
        p.arms[0].at += vec3(-7.0, 3.0, 5.0);
        p.arms[1].at += vec3(-3.0, 3.0, 6.0);
        vec![p, Pose::mix(&p, &stand(), 0.4)]
    };
    all.extend([
        nine(
            "gut_flinch",
            30.0,
            false,
            STANDING,
            flinch(vec3(-6.0, 20.0, 0.0), vec3(0.0, 8.0, 0.0)),
        ),
        nine(
            "head_flinch",
            30.0,
            false,
            STANDING,
            flinch(vec3(4.0, -12.0, 0.0), vec3(18.0, -26.0, 20.0)),
        ),
    ]);
    all.extend(deaths());
    list.extend((hurt_from..all.len()).map(|n| (all[n].name.to_string(), n)));
    Moves { all, list }
}
