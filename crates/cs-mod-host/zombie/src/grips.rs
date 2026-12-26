//! The movements of the arms that the zombie sees of itself.

use crate::claws::{self, Arm, FINGERS, FORE, HALF, HAND};
use crate::moves::{Move, Moves};
use crate::skeleton::Placed;
use glam::{Quat, Vec3, vec3};
use std::f32::consts::TAU;

/// How one arm is moved away from the pose in which it was built.
#[derive(Clone, Copy, Default)]
pub struct Hold {
    /// Where the wrist goes, as the eye sees it: ahead, to the left, up.
    at: Vec3,
    /// Added to the way from the wrist to the elbow (which is 1 long): turns the whole arm.
    elbow: Vec3,
    /// Turns the hand alone: around the forearm, back (down is below 0), to the thumb.
    hand: Vec3,
    /// Bends the fingers, in degrees at each joint.
    curl: f32,
    /// Spreads them.
    fan: f32,
    /// Bends one finger more than the others.
    each: [f32; 5],
}

/// The left arm and the right one.
#[derive(Clone, Copy, Default)]
pub struct Grip([Hold; 2]);

fn arm(arm: &Arm, h: &Hold, out: &mut Placed) {
    let own = |n: usize| claws::bone(arm.right, n);
    let space = claws::space(arm);
    let down = arm.seen_way(arm.elbow()).normalize();
    let fore = Quat::from_rotation_arc(down, (down + h.elbow).normalize());
    let around = |axis: Vec3, degrees: f32| Quat::from_axis_angle(axis, degrees.to_radians());
    // The left hand turns the other way round.
    let own_way = if arm.right { 1.0 } else { -1.0 };
    let hand = fore
        * around(space.x_axis, h.hand.x * own_way)
        * around(space.y_axis, -h.hand.y * own_way)
        * around(space.z_axis, h.hand.z * own_way);
    let wrist = arm.seen(Vec3::ZERO);
    let at = wrist + h.at;
    out[own(FORE)] = (at + fore * arm.seen_way(arm.elbow()), fore);
    out[own(HALF)] = (at, fore.slerp(hand, 0.5));
    out[own(HAND)] = (at, hand);
    for (n, finger) in arm.fingers.iter().enumerate() {
        let side = [1.0, 0.3, -0.4, -1.1, 0.8][n] * h.fan;
        let mut turn = hand * around(space.z_axis, side * own_way);
        let mut joint = at + hand * (arm.seen(finger.joints[0]) - wrist);
        for k in 0..3 {
            let much = (h.curl + h.each[n]) * [0.75, 1.0, 0.7][k];
            turn *= around(claws::axis(arm, n, k), much);
            out[own(FINGERS + n * 3 + k)] = (joint, turn);
            joint += turn * arm.seen_way(finger.joints[k + 1] - finger.joints[k]);
        }
    }
}

pub fn place(grip: &Grip) -> Placed {
    let count = claws::bone(true, claws::FINGERS + 15);
    let mut out = vec![(Vec3::ZERO, Quat::IDENTITY); count];
    for (own, hold) in claws::arms().iter().zip(&grip.0) {
        arm(own, hold, &mut out);
    }
    out
}

impl Hold {
    fn mix(a: &Hold, b: &Hold, t: f32) -> Hold {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Hold {
            at: a.at.lerp(b.at, t),
            elbow: a.elbow.lerp(b.elbow, t),
            hand: a.hand.lerp(b.hand, t),
            curl: mix(a.curl, b.curl),
            fan: mix(a.fan, b.fan),
            each: std::array::from_fn(|n| mix(a.each[n], b.each[n])),
        }
    }
}

impl Grip {
    fn mix(a: &Grip, b: &Grip, t: f32) -> Grip {
        Grip([0, 1].map(|n| Hold::mix(&a.0[n], &b.0[n], t)))
    }
}

/// `count` pictures of a movement that goes through these poses at these times, with round
/// corners.
fn through(keys: &[(f32, Grip)], count: usize, fps: f32) -> Vec<Grip> {
    let at = |t: f32| {
        let next = keys.iter().position(|k| k.0 >= t).unwrap_or(keys.len() - 1);
        let (a, b) = (&keys[next.saturating_sub(1)], &keys[next]);
        let long = (b.0 - a.0).max(0.001);
        Grip::mix(&a.1, &b.1, ((t - a.0) / long).clamp(0.0, 1.0))
    };
    let picture = |n: usize| {
        let t = n as f32 / fps;
        // It begins and ends where the keys do.
        let soft = 0.024_f32.min(t);
        let mut sum = at(t - soft);
        for (n, side) in [-0.5, 0.0, 0.5, 1.0].into_iter().enumerate() {
            sum = Grip::mix(&sum, &at(t + soft * side), 1.0 / (n + 2) as f32);
        }
        sum
    };
    (0..count).map(picture).collect()
}

/// Breath, the weight of the hands, and fingers that twitch. `t` goes from 0 to 1.
fn idle(t: f32) -> Grip {
    let wave = |later: f32| ((t - later) * TAU).sin();
    let twitch = |at: f32| (1.0 - ((t - at) / 0.035).powi(2)).max(0.0);
    let hold = |n: usize| {
        let late = n as f32 * 0.13;
        let mut each = std::array::from_fn(|k| 2.6 * wave(late + k as f32 * 0.11));
        if n == 1 {
            each[0] += 11.0 * twitch(0.56);
            each[1] += 8.0 * twitch(0.6);
        } else {
            each[2] += 10.0 * twitch(0.22);
            each[4] += 7.0 * twitch(0.8);
        }
        Hold {
            at: vec3(
                0.12 * wave(late + 0.2),
                0.1 * wave(late + 0.35),
                0.2 * wave(late),
            ),
            hand: vec3(
                1.2 * wave(late + 0.3),
                2.4 * wave(late + 0.12),
                0.8 * wave(late + 0.4),
            ),
            curl: 1.8 * wave(late + 0.05),
            ..Hold::default()
        }
        .with(each)
    };
    Grip([hold(0), hold(1)])
}

impl Hold {
    fn with(self, each: [f32; 5]) -> Hold {
        Hold { each, ..self }
    }
}

fn hold(at: Vec3, elbow: Vec3, hand: Vec3, curl: f32, fan: f32) -> Hold {
    Hold {
        at,
        elbow,
        hand,
        curl,
        fan,
        each: [0.0; 5],
    }
}

/// One claw strikes in a bow from above its shoulder down to the other side; the other hand draws
/// back a little.
fn slash(right: bool) -> Vec<Grip> {
    let side = if right { 1.0 } else { -1.0 };
    let still = vec3(0.0, 6.0, 0.0);
    let away = hold(vec3(-1.4, 1.8 * side, -3.2), Vec3::ZERO, still, 8.0, 0.0);
    // For the right hand. The left one does the same, seen in a mirror.
    let blow = |at: [f32; 3], elbow: [f32; 3], hand: [f32; 3], curl: f32, fan: f32| {
        let mut both = [away; 2];
        both[right as usize] = hold(
            vec3(at[0], at[1] * side, at[2]),
            vec3(elbow[0], elbow[1] * side, elbow[2]),
            Vec3::from_array(hand),
            curl,
            fan,
        );
        Grip(both)
    };
    let rest = Grip::default();
    let keys = [
        (0.0, rest),
        (
            0.09,
            blow(
                [-1.6, -1.4, 5.0],
                [-0.1, 0.1, -0.3],
                [6.0, 26.0, 0.0],
                -16.0,
                9.0,
            ),
        ),
        (
            0.165,
            blow(
                [-0.8, 2.8, 6.2],
                [-0.45, 0.2, -0.3],
                [22.0, 4.0, 6.0],
                -12.0,
                10.0,
            ),
        ),
        (
            0.21,
            blow(
                [-0.6, 7.4, 4.0],
                [-0.6, 0.35, -0.3],
                [36.0, -8.0, 16.0],
                -2.0,
                8.0,
            ),
        ),
        (
            0.255,
            blow(
                [-1.4, 11.4, -0.8],
                [-0.7, 0.45, -0.4],
                [40.0, -18.0, 24.0],
                12.0,
                4.0,
            ),
        ),
        (
            0.33,
            blow(
                [-2.4, 11.6, -6.6],
                [-0.7, 0.45, -0.6],
                [30.0, -20.0, 18.0],
                18.0,
                0.0,
            ),
        ),
        (
            0.48,
            blow(
                [-3.0, 5.0, -8.4],
                [-0.4, 0.2, -0.4],
                [8.0, -10.0, 0.0],
                16.0,
                0.0,
            ),
        ),
        (
            0.68,
            blow([-1.0, 0.4, -2.0], [0.0; 3], [0.0, 5.0, 0.0], 7.0, 0.0),
        ),
        (0.9, rest),
        (1.3, rest),
    ];
    through(&keys, 48, 40.0)
}

/// Both arms shoot forward and the fingers snap shut. If they `hit`, they tear the victim apart.
fn stab(hit: bool) -> Vec<Grip> {
    let both = |at: [f32; 3], elbow: [f32; 3], hand: [f32; 3], curl: f32, fan: f32| {
        Grip([-1.0, 1.0].map(|side| {
            hold(
                // The right hand goes a little further.
                vec3(at[0] + side * 0.6, at[1] * side, at[2] + side * 0.3),
                vec3(elbow[0], elbow[1] * side, elbow[2]),
                Vec3::from_array(hand),
                curl,
                fan,
            )
        }))
    };
    let rest = Grip::default();
    let torn = if hit {
        both(
            [1.6, -2.4, 0.4],
            [-0.4, 0.0, -0.4],
            [14.0, -10.0, 0.0],
            32.0,
            0.0,
        )
    } else {
        both(
            [-0.6, 2.0, -4.6],
            [-0.4, 0.1, -0.3],
            [0.0, -10.0, 0.0],
            22.0,
            0.0,
        )
    };
    let keys = [
        (0.0, rest),
        (
            0.1,
            both(
                [-2.6, -0.8, 1.6],
                [0.0, 0.0, -0.2],
                [0.0, 22.0, 0.0],
                -18.0,
                10.0,
            ),
        ),
        (
            0.19,
            both(
                [3.4, 2.8, 4.8],
                [-0.8, 0.4, -0.35],
                [-4.0, -10.0, 0.0],
                -14.0,
                11.0,
            ),
        ),
        (
            0.23,
            both(
                [4.4, 3.4, 4.4],
                [-0.9, 0.45, -0.4],
                [-8.0, -20.0, 0.0],
                20.0,
                2.0,
            ),
        ),
        (
            0.33,
            both(
                [3.8, 3.2, 3.4],
                [-0.9, 0.45, -0.4],
                [-8.0, -22.0, 0.0],
                30.0,
                0.0,
            ),
        ),
        (0.48, torn),
        (
            0.7,
            both([-2.0, 0.0, -4.0], [0.0; 3], [0.0, -4.0, 0.0], 14.0, 0.0),
        ),
        (1.03, rest),
        (1.4, rest),
    ];
    through(&keys, 54, 40.0)
}

/// Both arms come up from below, the right one first.
fn draw() -> Vec<Grip> {
    let low = |far: f32, curl: f32| {
        let arm = |n: f32| {
            hold(
                vec3(-3.0 * far, -0.6 * n * far, -11.0 * far),
                vec3(0.0, 0.0, -0.3 * far),
                vec3(0.0, -24.0 * far, 0.0),
                curl,
                0.0,
            )
        };
        [arm(-1.0), arm(1.0)]
    };
    let two = |left: [Hold; 2], right: [Hold; 2]| Grip([left[0], right[1]]);
    let keys = [
        (0.0, two(low(1.0, 34.0), low(1.0, 34.0))),
        (0.12, two(low(0.8, 34.0), low(0.45, 30.0))),
        (0.24, two(low(0.3, 26.0), low(-0.03, 6.0))),
        (0.36, two(low(-0.03, 4.0), low(-0.05, -14.0))),
        (0.48, two(low(-0.03, -10.0), low(-0.02, -6.0))),
        (0.68, Grip::default()),
        (1.0, Grip::default()),
    ];
    through(&keys, 28, 30.0)
}

/// The movements in the order of the game's knife.
pub fn moves() -> Moves<Grip> {
    let own = |name, fps, looped, poses| Move {
        name,
        fps,
        looped,
        activity: (0, 0),
        stride: 0.0,
        // The game holds the model one unit lower.
        middle: vec3(0.0, 0.0, -1.0),
        lies: false,
        blends: vec![poses],
    };
    let breath = (0..=40).map(|n| idle(n as f32 / 40.0)).collect();
    let all = vec![
        own("idle", 10.0, true, breath),
        own("slash1", 40.0, false, slash(true)),
        own("slash2", 40.0, false, slash(false)),
        own("draw", 30.0, false, draw()),
        own("stab", 40.0, false, stab(true)),
        own("stab_miss", 40.0, false, stab(false)),
        own("midslash1", 40.0, false, slash(true)),
        own("midslash2", 40.0, false, slash(false)),
    ];
    let names = all.iter().enumerate();
    let list = names.map(|(n, m)| (m.name.to_string(), n)).collect();
    Moves { all, list }
}
