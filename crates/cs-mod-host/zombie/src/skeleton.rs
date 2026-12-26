//! The bones: their names, their places in the upright body, and how they follow a [`Pose`].
//!
//! The names are the ones that the game looks for: it takes `Bip01 Pelvis` and everything from
//! `Bip01 L Thigh` on from the sequence of the legs, and the rest from the one of the body.

use crate::shape::{ANKLE, BALL, ELBOW, HEAD, HIP, KNEE, KNUCKLES, Part, SHOULDER, WRIST};
use glam::{Mat3, Quat, Vec3, vec3};

pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub at: Vec3,
    /// X goes along the bone.
    pub turn: Quat,
}

pub const PELVIS: usize = 1;
pub const CHEST: usize = 5;
pub const NECK: usize = 6;
pub const SKULL: usize = 7;
const JAW: usize = 8;
const LEFT_ARM: usize = 9;
/// Bones of an arm with its hand.
const ARM: usize = 17;
const LEFT_LEG: usize = LEFT_ARM + 2 * ARM;
const LEG: usize = 7;
pub const COUNT: usize = LEFT_LEG + 2 * LEG;

/// The bones of an arm, from the first one of its side. The last three turn half as far as the
/// joint that they lie in, and hold the skin around it.
pub mod arm {
    pub const COLLAR: usize = 0;
    pub const UPPER: usize = 1;
    pub const FORE: usize = 2;
    pub const HAND: usize = 3;
    /// The thumb and four fingers, two bones each.
    pub const FINGERS: usize = 4;
    pub const SHOULDER: usize = 14;
    pub const ELBOW: usize = 15;
    pub const WRIST: usize = 16;
}

pub mod leg {
    pub const THIGH: usize = 0;
    pub const CALF: usize = 1;
    pub const FOOT: usize = 2;
    pub const TOES: usize = 3;
    pub const HIP: usize = 4;
    pub const KNEE: usize = 5;
    pub const ANKLE: usize = 6;
}

pub fn arm(right: bool, bone: usize) -> usize {
    LEFT_ARM + right as usize * ARM + bone
}

pub fn leg(right: bool, bone: usize) -> usize {
    LEFT_LEG + right as usize * LEG + bone
}

fn flip(p: Vec3, right: bool) -> Vec3 {
    if right { vec3(p.x, -p.y, p.z) } else { p }
}

/// The turn that brings X to `along` and Z as near to `up` as it can.
pub fn frame(along: Vec3, up: Vec3) -> Quat {
    let x = along.normalize();
    let y = up.cross(x).normalize();
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)))
}

pub fn bones() -> Vec<Bone> {
    let mut bones = Vec::new();
    let mut add = |name: String, parent: Option<usize>, at: Vec3, to: Vec3, up: Vec3| {
        bones.push(Bone {
            name,
            parent,
            at,
            turn: frame(to - at, up),
        });
    };
    let root = vec3(-0.2, 0.0, 38.0);
    add("Bip01".into(), None, root, root + Vec3::X, Vec3::Z);
    let back = [
        ("Pelvis", root),
        ("Spine", vec3(-0.2, 0.0, 41.5)),
        ("Spine1", vec3(-0.2, 0.0, 45.0)),
        ("Spine2", vec3(0.0, 0.0, 49.0)),
        ("Spine3", vec3(0.4, 0.0, 53.5)),
        ("Neck", vec3(2.9, 0.0, 56.8)),
        ("Head", HEAD + vec3(-1.6, 0.0, -2.6)),
    ];
    for (n, (name, at)) in back.iter().enumerate() {
        let to = back
            .get(n + 1)
            .map_or(HEAD + vec3(0.0, 0.0, 6.0), |next| next.1);
        add(format!("Bip01 {name}"), Some(n), *at, to, Vec3::Y);
    }
    let hinge = HEAD + vec3(-0.7, 0.0, -2.4);
    add(
        "Jaw".into(),
        Some(SKULL),
        hinge,
        hinge + vec3(1.0, 0.0, -1.2),
        Vec3::Y,
    );
    for (right, s) in [(false, "L"), (true, "R")] {
        let own = |bone| arm(right, bone);
        let at = |p| flip(p, right);
        let up = Vec3::X;
        let collar = vec3(2.6, 1.6, 57.0);
        let tip = KNUCKLES * 2.0 - WRIST;
        add(
            format!("Bip01 {s} Clavicle"),
            Some(NECK),
            at(collar),
            at(SHOULDER),
            up,
        );
        add(
            format!("Bip01 {s} UpperArm"),
            Some(own(0)),
            at(SHOULDER),
            at(ELBOW),
            up,
        );
        add(
            format!("Bip01 {s} Forearm"),
            Some(own(1)),
            at(ELBOW),
            at(WRIST),
            up,
        );
        add(
            format!("Bip01 {s} Hand"),
            Some(own(2)),
            at(WRIST),
            at(tip),
            up,
        );
        for finger in 0..5 {
            // The thumb comes first.
            let j = crate::shape::finger((finger + 4) % 5);
            let first = own(arm::FINGERS + finger * 2);
            add(
                format!("Bip01 {s} Finger{finger}"),
                Some(own(3)),
                at(j[0]),
                at(j[1]),
                up,
            );
            add(
                format!("Bip01 {s} Finger{finger}1"),
                Some(first),
                at(j[1]),
                at(j[2]),
                up,
            );
        }
        add(
            format!("{s} Shoulder"),
            Some(own(0)),
            at(SHOULDER),
            at(ELBOW),
            up,
        );
        add(format!("{s} Elbow"), Some(own(1)), at(ELBOW), at(WRIST), up);
        add(format!("{s} Wrist"), Some(own(2)), at(WRIST), at(tip), up);
    }
    for (right, s) in [(false, "L"), (true, "R")] {
        let own = |bone| leg(right, bone);
        let at = |p| flip(p, right);
        let up = Vec3::Y;
        let toes = BALL + vec3(3.0, 0.0, 0.0);
        add(
            format!("Bip01 {s} Thigh"),
            Some(PELVIS),
            at(HIP),
            at(KNEE),
            up,
        );
        add(
            format!("Bip01 {s} Calf"),
            Some(own(0)),
            at(KNEE),
            at(ANKLE),
            up,
        );
        add(
            format!("Bip01 {s} Foot"),
            Some(own(1)),
            at(ANKLE),
            at(BALL),
            up,
        );
        add(
            format!("Bip01 {s} Toe0"),
            Some(own(2)),
            at(BALL),
            at(toes),
            up,
        );
        add(format!("{s} Hip"), Some(PELVIS), at(HIP), at(KNEE), up);
        add(format!("{s} Knee"), Some(own(0)), at(KNEE), at(ANKLE), up);
        add(format!("{s} Ankle"), Some(own(1)), at(ANKLE), at(BALL), up);
    }
    bones
}

/// The bone that holds the skin at `p`, on the ring `n` of its part.
pub fn holds(part: Part, p: Vec3, n: usize) -> usize {
    let right = p.y < 0.0;
    let q = p - HEAD;
    match part {
        Part::Body if p.z > 54.0 && p.y.abs() > 4.8 => arm(right, arm::COLLAR),
        Part::Body => match p.z {
            z if z > 53.5 => CHEST,
            z if z > 49.0 => 4,
            z if z > 45.0 => 3,
            z if z > 42.0 => 2,
            _ => PELVIS,
        },
        Part::Head if n == 17 => CHEST,
        Part::Head if n == 16 || (n > 12 && q.x < -1.0) => NECK,
        Part::Head if n > 10 && q.x > -1.4 => JAW,
        Part::Head => SKULL,
        Part::Arm => {
            let of = [arm::SHOULDER, arm::UPPER, arm::ELBOW, arm::FORE, arm::WRIST];
            arm(right, of[[0, 0, 1, 1, 1, 1, 2, 3, 3, 3, 3, 4][n]])
        }
        Part::Hand => arm(right, if n == 0 { arm::WRIST } else { arm::HAND }),
        Part::Leg => {
            let of = [leg::HIP, leg::THIGH, leg::KNEE, leg::CALF];
            leg(right, of[[0, 0, 1, 1, 1, 2, 3, 3, 3, 3, 3][n]])
        }
        Part::Foot => leg(
            right,
            [leg::ANKLE, leg::FOOT, leg::TOES][[0, 0, 1, 1, 2, 2, 2][n]],
        ),
        Part::Finger => arm(right, arm::HAND),
    }
}

/// The bone of a finger of `shape::finger`, or of its outer half.
pub fn finger(n: usize, outer: bool, right: bool) -> usize {
    arm(right, arm::FINGERS + (n + 1) % 5 * 2 + outer as usize)
}

// ---- Poses -------------------------------------------------------------------------------------

/// Angles are in degrees, written as roll (to the right), pitch (forward) and yaw (to the left).
/// What belongs to the right side is written as if it were the left one.
#[derive(Clone, Copy, Debug)]
pub struct Arm {
    /// Where the wrist goes, seen from between the shoulders.
    pub at: Vec3,
    /// Where the elbow points.
    pub elbow: Vec3,
    /// How the hand is turned against the forearm: around it, to the palm, to the thumb.
    pub hand: Vec3,
    /// How far the fingers are bent.
    pub curl: f32,
    pub collar: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Leg {
    /// Where the ball of the foot is, on the floor of Z 0. The right one has its real place.
    pub at: Vec3,
    /// Below 0 the toes are up and the foot stands on its heel, above it on its ball.
    pub pitch: f32,
    pub yaw: f32,
    pub toes: f32,
    pub knee: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub hips: Vec3,
    pub pelvis: Vec3,
    /// From the pelvis to the chest.
    pub back: Vec3,
    /// Where the body looks to: head and arms turn there, the back turns as far as it can.
    pub yaw: f32,
    /// Against the direction in which the body looks.
    pub head: Vec3,
    pub jaw: f32,
    /// How far the arms are raised or lowered with the view.
    pub aim: f32,
    /// 0: head and hands keep their direction whatever the back does. 1: they hang on it.
    pub loose: f32,
    pub arms: [Arm; 2],
    pub legs: [Leg; 2],
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Pose {
    pub fn mix(a: &Pose, b: &Pose, t: f32) -> Pose {
        let arm = |n: usize| {
            let (a, b) = (&a.arms[n], &b.arms[n]);
            Arm {
                at: a.at.lerp(b.at, t),
                elbow: a.elbow.lerp(b.elbow, t),
                hand: a.hand.lerp(b.hand, t),
                curl: mix(a.curl, b.curl, t),
                collar: a.collar.lerp(b.collar, t),
            }
        };
        let leg = |n: usize| {
            let (a, b) = (&a.legs[n], &b.legs[n]);
            Leg {
                at: a.at.lerp(b.at, t),
                pitch: mix(a.pitch, b.pitch, t),
                yaw: mix(a.yaw, b.yaw, t),
                toes: mix(a.toes, b.toes, t),
                knee: a.knee.lerp(b.knee, t),
            }
        };
        Pose {
            hips: a.hips.lerp(b.hips, t),
            pelvis: a.pelvis.lerp(b.pelvis, t),
            back: a.back.lerp(b.back, t),
            yaw: mix(a.yaw, b.yaw, t),
            head: a.head.lerp(b.head, t),
            jaw: mix(a.jaw, b.jaw, t),
            aim: mix(a.aim, b.aim, t),
            loose: mix(a.loose, b.loose, t),
            arms: [arm(0), arm(1)],
            legs: [leg(0), leg(1)],
        }
    }
}

/// Where each bone is, and how far it has turned from the upright body.
pub type Placed = Vec<(Vec3, Quat)>;

pub fn turned(angles: Vec3) -> Quat {
    let a = angles * std::f32::consts::PI / 180.0;
    Quat::from_rotation_z(a.z) * Quat::from_rotation_y(a.y) * Quat::from_rotation_x(a.x)
}

/// Two bones from `from` to `to` that bend towards `pole`: where the joint and the end are, and
/// the turns of both. `rest` are the three points in the upright body, `forward` is its pole.
fn bent(
    rest: [Vec3; 3],
    forward: Vec3,
    from: Vec3,
    to: Vec3,
    pole: Vec3,
) -> (Vec3, Vec3, [Quat; 2]) {
    let (a, b) = (rest[0].distance(rest[1]), rest[1].distance(rest[2]));
    let far = from
        .distance(to)
        .clamp((a - b).abs() + 0.5, (a + b) * 0.998);
    let way = (to - from).normalize_or(Vec3::NEG_Z);
    let along = (far * far + a * a - b * b) / (2.0 * far);
    let out = (pole - way * pole.dot(way)).normalize_or(way.any_orthonormal_vector());
    let joint = from + way * along + out * (a * a - along * along).max(0.0).sqrt();
    let end = from + way * far;
    let level = out.cross(way);
    let rest_way = (rest[2] - rest[0]).normalize();
    let rest_out = (forward - rest_way * forward.dot(rest_way)).normalize();
    let rest_level = rest_out.cross(rest_way);
    let turn = |now: Vec3, was: Vec3| frame(now, level) * frame(was, rest_level).inverse();
    let upper = turn(joint - from, rest[1] - rest[0]);
    (joint, end, [upper, turn(end - joint, rest[2] - rest[1])])
}

/// Where the heel touches the floor.
const HEEL: Vec3 = vec3(-3.0, 4.9, 0.2);

pub fn place(bones: &[Bone], pose: &Pose) -> Placed {
    let mut out: Placed = vec![(Vec3::ZERO, Quat::IDENTITY); COUNT];
    let rest = |n: usize| bones[n].at;
    let pelvis = turned(pose.pelvis);
    out[0] = (pose.hips, Quat::IDENTITY);
    out[PELVIS] = (pose.hips, pelvis);
    for (n, part) in [(2, 0.2), (3, 0.45), (4, 0.75), (CHEST, 1.0)] {
        let (at, turn) = out[n - 1];
        out[n] = (
            at + turn * (rest(n) - rest(n - 1)),
            pelvis * turned(pose.back * part),
        );
    }
    let (at, chest) = out[CHEST];
    let view = pelvis * turned(vec3(0.0, 0.0, pose.yaw));
    let look = |turn: Quat| (view * turn).slerp(chest * turn, pose.loose);
    let head = look(turned(pose.head));
    let neck = chest.slerp(head, 0.5);
    out[NECK] = (at + chest * (rest(NECK) - rest(CHEST)), neck);
    out[SKULL] = (out[NECK].0 + neck * (rest(SKULL) - rest(NECK)), head);
    let jaw = head * turned(vec3(0.0, pose.jaw, 0.0));
    out[JAW] = (out[SKULL].0 + head * (rest(JAW) - rest(SKULL)), jaw);

    let between = at + chest * (vec3(SHOULDER.x, 0.0, SHOULDER.z) - rest(CHEST));
    for (p, right) in [(&pose.arms[0], false), (&pose.arms[1], true)] {
        let mirror = |a: Vec3| if right { vec3(-a.x, a.y, -a.z) } else { a };
        let own = |bone| arm(right, bone);
        let collar = own(arm::COLLAR);
        let from = at + chest * (rest(collar) - rest(CHEST));
        out[collar] = (from, chest * turned(mirror(p.collar)));
        let shoulder = from + out[collar].1 * (rest(own(arm::UPPER)) - rest(collar));
        let mut wrist = between + look(turned(vec3(0.0, pose.aim, 0.0))) * flip(p.at, right);
        wrist.z = wrist.z.max(1.6);
        let joints = [arm::UPPER, arm::FORE, arm::HAND].map(|n| rest(own(n)));
        let pole = look(Quat::IDENTITY) * flip(p.elbow, right);
        let (elbow, wrist, [upper, fore]) = bent(joints, Vec3::NEG_X, shoulder, wrist, pole);
        out[own(arm::UPPER)] = (shoulder, upper);
        out[own(arm::FORE)] = (elbow, fore);
        // X along the forearm, Z to the thumb.
        let along = frame(joints[2] - joints[1], Vec3::X);
        let palm = if right { p.hand.y } else { -p.hand.y };
        let bend = Quat::from_rotation_x(mirror(p.hand).x.to_radians())
            * Quat::from_rotation_z(palm.to_radians())
            * Quat::from_rotation_y(-p.hand.z.to_radians());
        let hand = fore * along * bend * along.inverse();
        out[own(arm::HAND)] = (wrist, hand);
        for n in 0..5 {
            let first = own(arm::FINGERS + n * 2);
            let way = (rest(first + 1) - rest(first)).normalize();
            let palm = flip((KNUCKLES - WRIST).cross(Vec3::X), right);
            let axis = way.cross(palm).normalize();
            let much = p.curl.to_radians() * [0.4, 0.75, 0.95, 1.1, 1.35][n];
            let at = wrist + hand * (rest(first) - joints[2]);
            let turn = hand * Quat::from_axis_angle(axis, much);
            out[first] = (at, turn);
            let at = at + turn * (rest(first + 1) - rest(first));
            out[first + 1] = (at, turn * Quat::from_axis_angle(axis, much));
        }
        out[own(arm::SHOULDER)] = (shoulder, out[collar].1.slerp(upper, 0.5));
        out[own(arm::ELBOW)] = (elbow, upper.slerp(fore, 0.5));
        out[own(arm::WRIST)] = (wrist, fore.slerp(hand, 0.5));
    }
    for (p, right) in [(&pose.legs[0], false), (&pose.legs[1], true)] {
        let own = |bone| leg(right, bone);
        let from = |p: Vec3| flip(p, right);
        let hip = pose.hips + pelvis * (rest(own(leg::THIGH)) - rest(PELVIS));
        let yaw = if right { -p.yaw } else { p.yaw };
        let foot = turned(vec3(0.0, p.pitch, yaw));
        let ball = p.at + vec3(0.0, 0.0, BALL.z);
        let ankle = if p.pitch < 0.0 {
            let heel = ball + turned(vec3(0.0, 0.0, yaw)) * from(HEEL - BALL);
            heel + foot * from(ANKLE - HEEL)
        } else {
            ball + foot * from(ANKLE - BALL)
        };
        let joints = [leg::THIGH, leg::CALF, leg::FOOT].map(|n| rest(own(n)));
        let (knee, ankle, [thigh, calf]) = bent(joints, Vec3::X, hip, ankle, from(p.knee));
        out[own(leg::THIGH)] = (hip, thigh);
        out[own(leg::CALF)] = (knee, calf);
        out[own(leg::FOOT)] = (ankle, foot);
        let toes = foot * turned(vec3(0.0, -p.toes, 0.0));
        out[own(leg::TOES)] = (ankle + foot * from(BALL - ANKLE), toes);
        out[own(leg::HIP)] = (hip, pelvis.slerp(thigh, 0.5));
        out[own(leg::KNEE)] = (knee, thigh.slerp(calf, 0.5));
        out[own(leg::ANKLE)] = (ankle, calf.slerp(foot, 0.5));
    }
    out
}
