//! The arms that the zombie sees of itself: their shape, skin and rags.
//!
//! Each arm is built in the pose in which it is seen most, half closed, so that its joints and
//! the shade between its fingers are right there. A hand has a space of its own: X goes from the
//! wrist to the knuckles, Y to the thumb, Z out of the back of the hand, and the wrist is at 0. The
//! left hand is the same with Y turned round. One unit is about an inch, and the eye that sees the
//! arms is at 0 0 0 and looks along X, with Y to the left.

use crate::shape::{self, Rgb, egg, join, lines, noise, normal, rod, rough, step};
use crate::skeleton::{Bone, frame};
use crate::skin::{Corner, HOLE, Skin, Texture};
use glam::{Mat3, Quat, Vec2, Vec3, vec2, vec3};
use std::f32::consts::{PI, TAU};

/// The bones of an arm, from the first one of its side. Each finger has three.
pub const FORE: usize = 0;
/// Turns half as far as the wrist and holds the skin around it.
pub const HALF: usize = 1;
pub const HAND: usize = 2;
pub const FINGERS: usize = 3;
const BONES: usize = 18;

pub fn bone(right: bool, bone: usize) -> usize {
    1 + right as usize * BONES + bone
}

/// How long the forearms are: so long that their ends are never on the screen.
const ELBOW: f32 = 19.0;

/// The number of the thumb; the others are 0 (next to it) to 3.
pub const THUMB: usize = 4;

/// One finger from the knuckle to the tip, and its nail.
#[derive(Clone, Copy)]
pub struct Finger {
    pub joints: [Vec3; 4],
    /// Out of the back of the finger, for each of its three parts.
    backs: [Vec3; 3],
    thick: [f32; 4],
    nail: Nail,
}

#[derive(Clone, Copy)]
struct Nail {
    long: f32,
    /// How far it bends from its root to its tip.
    bend: f32,
    /// The tip has broken off.
    broken: bool,
}

pub struct Arm {
    pub right: bool,
    wrist: Vec3,
    turn: Quat,
    elbow: Vec3,
    pub fingers: [Finger; 5],
}

/// How far a finger is bent at its three joints, and to the side, in degrees.
struct Bend([f32; 3], f32);

const KNUCKLES: [Vec3; 4] = [
    vec3(3.55, 1.16, 0.06),
    vec3(3.75, 0.38, 0.2),
    vec3(3.52, -0.42, 0.12),
    vec3(3.12, -1.15, -0.1),
];
/// The three parts of each finger.
const LONG: [[f32; 3]; 5] = [
    [1.95, 1.25, 0.9],
    [2.15, 1.4, 0.95],
    [2.0, 1.3, 0.92],
    [1.6, 1.0, 0.8],
    [1.95, 1.5, 1.05],
];

fn finger(n: usize, bend: &Bend, nail: Nail) -> Finger {
    let (at, ahead, back) = if n == THUMB {
        let ahead = vec3(0.70, 0.62, -0.36).normalize();
        (vec3(0.45, 0.72, -0.3), ahead, vec3(-0.25, 0.75, 0.6))
    } else {
        let side = bend.1.to_radians();
        (KNUCKLES[n], vec3(side.cos(), side.sin(), 0.0), Vec3::Z)
    };
    let back = (back - ahead * back.dot(ahead)).normalize();
    let mut joints = [at; 4];
    let mut backs = [back; 3];
    let mut turn = 0.0_f32;
    for k in 0..3 {
        turn += bend.0[k].to_radians();
        joints[k + 1] = joints[k] + (ahead * turn.cos() - back * turn.sin()) * LONG[n][k];
        backs[k] = back * turn.cos() + ahead * turn.sin();
    }
    let thick = match n {
        THUMB => [0.64, 0.5, 0.47, 0.34],
        3 => [0.45, 0.4, 0.35, 0.26],
        _ => [0.52, 0.47, 0.41, 0.3],
    };
    Finger {
        joints,
        backs,
        thick,
        nail,
    }
}

/// Both arms, the left one first.
pub fn arms() -> [Arm; 2] {
    let nail = |long, bend, broken| Nail { long, bend, broken };
    let left = [
        (Bend([30.0, 52.0, 34.0], 7.0), nail(1.25, 46.0, false)),
        (Bend([38.0, 56.0, 36.0], 1.0), nail(0.6, 14.0, true)),
        (Bend([46.0, 60.0, 38.0], -5.0), nail(1.3, 50.0, false)),
        (Bend([48.0, 58.0, 36.0], -13.0), nail(1.0, 46.0, false)),
        (Bend([0.0, 20.0, 26.0], 0.0), nail(1.05, 40.0, false)),
    ];
    let right = [
        (Bend([4.0, 46.0, 40.0], 9.0), nail(1.95, 60.0, false)),
        (Bend([0.0, 40.0, 38.0], 1.0), nail(2.1, 60.0, false)),
        (Bend([8.0, 42.0, 40.0], -7.0), nail(0.95, 24.0, true)),
        (Bend([12.0, 44.0, 40.0], -18.0), nail(1.45, 56.0, false)),
        (Bend([-6.0, 24.0, 34.0], 0.0), nail(1.45, 52.0, false)),
    ];
    let arm = |right, wrist, out: Vec3, back: Vec3, to_elbow: Vec3, fingers: [(Bend, Nail); 5]| {
        let turn = frame(out, back);
        let mut arm = Arm {
            right,
            wrist,
            turn,
            elbow: Vec3::ZERO,
            fingers: std::array::from_fn(|n| finger(n, &fingers[n].0, fingers[n].1)),
        };
        arm.elbow = arm.own_way(to_elbow.normalize() * ELBOW);
        arm
    };
    [
        arm(
            false,
            vec3(12.6, 6.3, -8.6),
            vec3(0.42, -0.62, 0.66),
            vec3(-0.62, 0.3, 0.72),
            vec3(-0.42, 0.62, -0.66),
            left,
        ),
        arm(
            true,
            vec3(12.0, -7.1, -7.7),
            vec3(0.22, 0.2, 0.95),
            vec3(-0.78, -0.6, 0.2),
            vec3(-0.36, -0.88, -0.33),
            right,
        ),
    ]
}

/// The lamp of the painter: above and to the left, behind the eye.
const LAMP: Vec3 = vec3(-0.42, 0.42, 0.8);

impl Arm {
    fn flip(&self, p: Vec3) -> Vec3 {
        if self.right { p } else { vec3(p.x, -p.y, p.z) }
    }

    /// A point of the hand's own space as the eye sees it.
    pub fn seen(&self, p: Vec3) -> Vec3 {
        self.wrist + self.seen_way(p)
    }

    pub fn seen_way(&self, way: Vec3) -> Vec3 {
        self.turn * self.flip(way)
    }

    pub fn elbow(&self) -> Vec3 {
        self.elbow
    }

    fn own_way(&self, way: Vec3) -> Vec3 {
        self.flip(self.turn.inverse() * way)
    }

    // ---- Shape ---------------------------------------------------------------------------------

    fn finger_far(&self, n: usize, p: Vec3) -> f32 {
        let f = &self.fingers[n];
        let mut d = f32::MAX;
        for k in 0..3 {
            let (a, b) = (f.joints[k], f.joints[k + 1]);
            // Thin between the joints: skin over bones.
            let waist = (f.thick[k] + f.thick[k + 1]) * 0.5 * 0.88;
            let middle = a.lerp(b, 0.5) - f.backs[k] * 0.05;
            d = join(d, rod(p, a, middle, f.thick[k], waist), 0.08);
            d = join(d, rod(p, middle, b, waist, f.thick[k + 1]), 0.08);
        }
        // The knobs of the joints stand out at the back.
        for k in 1..3 {
            let back = (f.backs[k - 1] + f.backs[k]).normalize();
            let knob = f.joints[k] + back * 0.09;
            d = join(d, (p - knob).length() - f.thick[k] * 0.98, 0.12);
        }
        d
    }

    fn palm_far(&self, p: Vec3) -> f32 {
        let mut d = f32::MAX;
        for (n, k) in KNUCKLES.iter().enumerate() {
            let root = vec3(0.1, 0.62 - n as f32 * 0.42, 0.05);
            d = join(d, rod(p, root, *k - Vec3::Z * 0.1, 0.68, 0.52), 0.35);
            d = join(d, (p - *k).length() - 0.53, 0.15);
        }
        let thumb = &self.fingers[THUMB];
        let ball = rod(p, vec3(0.5, 0.6, -0.4), thumb.joints[1], 0.78, 0.48);
        d = join(d, ball, 0.45);
        // The web between the thumb and the first finger, and the outer edge of the hand.
        let web = rod(
            p,
            thumb.joints[0].lerp(thumb.joints[1], 0.45),
            vec3(2.5, 0.95, -0.1),
            0.3,
            0.3,
        );
        d = join(d, web, 0.5);
        let edge = rod(p, vec3(0.5, -0.7, -0.3), vec3(2.6, -1.1, -0.35), 0.55, 0.5);
        join(d, edge, 0.4)
    }

    fn fore_far(&self, p: Vec3) -> f32 {
        let along = self.elbow.normalize();
        let side = (Vec3::Y - along * along.y).normalize();
        let back = side.cross(along);
        let at = |far: f32, s: f32, b: f32| along * far + side * s + back * b;
        // Two bones at the wrist, and the muscles that grow from them to the elbow.
        let mut d = rod(p, at(-0.2, 0.42, 0.0), at(4.5, 0.5, 0.0), 0.75, 1.05);
        d = join(
            d,
            rod(p, at(-0.2, -0.42, 0.0), at(4.5, -0.5, 0.0), 0.71, 1.02),
            0.5,
        );
        d = join(
            d,
            rod(p, at(4.0, 0.0, 0.0), at(ELBOW, 0.0, 0.0), 1.2, 1.9),
            1.2,
        );
        d = join(
            d,
            egg(
                rotated(p - at(5.2, 0.75, 0.3), along, side),
                vec3(3.0, 0.9, 0.95),
            ),
            0.6,
        );
        d = join(
            d,
            egg(
                rotated(p - at(5.6, -0.8, -0.2), along, side),
                vec3(3.2, 0.8, 0.95),
            ),
            0.6,
        );
        // The knob over the little finger's side of the wrist.
        join(d, (p - at(0.55, -0.62, 0.42)).length() - 0.42, 0.35)
    }

    /// Without the fingers.
    fn trunk_far(&self, p: Vec3) -> f32 {
        join(self.palm_far(p), self.fore_far(p), 0.55)
    }

    fn far(&self, p: Vec3) -> f32 {
        let fingers = (0..5).map(|n| self.finger_far(n, p));
        fingers.fold(self.trunk_far(p), |d, finger| join(d, finger, 0.22))
    }
}

/// `p` in a space with X along `along` and Y along `side`.
fn rotated(p: Vec3, along: Vec3, side: Vec3) -> Vec3 {
    vec3(p.dot(along), p.dot(side), p.dot(along.cross(side)))
}

// ---- The net of triangles ----------------------------------------------------------------------

/// What a piece of the net shows.
#[derive(Clone, Copy, PartialEq)]
enum Piece {
    Palm,
    Fore,
    Finger(usize),
    Nail(usize),
    /// The torn sleeve of the shirt.
    Sleeve,
    Bandage,
}

/// A ring around a piece: its middle, and the half axes to the inner side and to the thumb. The
/// seam lies on the inner side.
#[derive(Clone, Copy)]
struct Row {
    at: Vec3,
    inner: Vec3,
    side: Vec3,
    bone: usize,
    /// How far along the piece, in units; for a finger 0 to 3, one for each of its parts.
    along: f32,
}

impl Row {
    fn mix(a: &Row, b: &Row, t: f32) -> Row {
        Row {
            at: a.at.lerp(b.at, t),
            inner: a.inner.lerp(b.inner, t),
            side: a.side.lerp(b.side, t),
            bone: a.bone,
            along: a.along + (b.along - a.along) * t,
        }
    }
}

struct Chart {
    piece: Piece,
    rows: Vec<Row>,
    sides: usize,
    texture: usize,
    corner: [usize; 2],
    size: [usize; 2],
}

fn row(at: Vec3, along: Vec3, out: Vec3, wide: [f32; 2], bone: usize, far: f32) -> Row {
    let along = along.normalize();
    let out = (out - along * out.dot(along)).normalize();
    Row {
        at,
        inner: -out * wide[0],
        side: out.cross(along) * wide[1],
        bone,
        along: far,
    }
}

impl Arm {
    fn charts(&self) -> Vec<Chart> {
        let own = self.right as usize;
        let mut all = Vec::new();
        let mut add = |piece, rows, sides, texture, corner, size| {
            all.push(Chart {
                piece,
                rows,
                sides,
                texture,
                corner,
                size,
            });
        };
        let down = self.elbow.normalize();
        let across = KNUCKLES[0] - KNUCKLES[3];
        let last = across.cross(Vec3::Z);
        let palm = |x: f32, y: f32, z: f32, along: Vec3, wide, bone| {
            row(vec3(x, y, z), along, Vec3::Z, wide, bone, x)
        };
        let bend = (Vec3::X - down).normalize();
        let rows = vec![
            palm(0.0, 0.0, 0.0, bend, [0.8, 1.1], HALF),
            palm(0.9, 0.05, -0.1, Vec3::X, [0.9, 1.4], HAND),
            palm(1.9, 0.05, -0.05, Vec3::X, [0.85, 1.6], HAND),
            palm(3.22, 0.0, 0.05, last, [0.7, 1.7], HAND),
            palm(3.85, 0.0, -0.05, last, [0.02, 1.3], HAND),
        ];
        add(Piece::Palm, rows, 11, own, [0, 112], [144, 104]);
        let fore = |far: f32, bone| row(down * far, -down, Vec3::Z, [1.0, 1.0], bone, far);
        let mut rows = vec![row(Vec3::ZERO, bend, Vec3::Z, [0.8, 1.1], HALF, 0.0)];
        let rings: &[f32] = if self.right {
            &[2.2]
        } else {
            &[2.6, 5.4, ELBOW - 1.0]
        };
        rows.extend(rings.iter().map(|far| fore(*far, FORE)));
        if !self.right {
            // What the bandage hides is left out.
            rows.remove(0);
        }
        // At the right wrist, which is seen, it needs the corners of the hand: else light shines
        // through between them.
        let sides = if self.right { 11 } else { 8 };
        add(Piece::Fore, rows, sides, own, [144, 112], [112, 144]);
        for n in 0..5 {
            let f = &self.fingers[n];
            let rows = [-0.06_f32, 0.5, 1.0, 1.5, 2.0, 3.0].map(|s| {
                let k = (s.max(0.0) as usize).min(2);
                let way = |k: usize| (f.joints[k + 1] - f.joints[k]).normalize();
                let (along, out) = if s < 0.0 {
                    // Half way to the palm, and hidden in it.
                    let palm = if n == THUMB { way(0) } else { Vec3::X };
                    (
                        way(0) + palm,
                        f.backs[0] + if n == THUMB { f.backs[0] } else { Vec3::Z },
                    )
                } else if s == 1.0 || s == 2.0 {
                    (way(k - 1) + way(k), f.backs[k - 1] + f.backs[k])
                } else {
                    (way(k), f.backs[k])
                };
                let at = f.joints[k].lerp(f.joints[k + 1], s - k as f32);
                row(at, along, out, [1.0, 1.0], FINGERS + n * 3 + k, s)
            });
            let sides = if n == THUMB { 7 } else { 6 };
            let corner = [n * 51, 0];
            add(
                Piece::Finger(n),
                rows.to_vec(),
                sides,
                own,
                corner,
                [51, 112],
            );
            add(
                Piece::Nail(n),
                self.nail(n),
                3,
                2,
                [n * 25 + own * 128, 208],
                [25, 48],
            );
        }
        if self.right {
            let mut rows = vec![fore(INSIDE, FORE)];
            rows.extend([HEM, 1.6, 3.6, 7.5, ELBOW - 1.0].map(|far| fore(far, FORE)));
            // The first ring is the inner side behind the hem.
            rows[0].along = 0.0;
            add(Piece::Sleeve, rows, 11, 2, [0, 0], [256, 112]);
        } else {
            let mut rows = vec![
                palm(1.5, 0.0, -0.05, Vec3::X, [0.85, 1.5], HAND),
                palm(0.8, 0.0, -0.1, Vec3::X, [0.9, 1.35], HAND),
                row(Vec3::ZERO, bend, Vec3::Z, [0.8, 1.1], HALF, 0.0),
            ];
            rows.extend([1.4, 3.2].map(|far| fore(far, FORE)));
            for r in &mut rows[..2] {
                r.along = -r.along;
            }
            add(Piece::Bandage, rows, 10, 2, [0, 112], [256, 96]);
        }
        all
    }

    /// The nail grows out of the end of the finger and bends to the palm.
    fn nail(&self, n: usize) -> Vec<Row> {
        let f = &self.fingers[n];
        let way = (f.joints[3] - f.joints[2]).normalize();
        let back = f.backs[2];
        let mut at = f.joints[3] - way * 0.3 + back * f.thick[3] * 0.4;
        let mut turn = -0.12_f32;
        let steps = 3;
        let mut rows = Vec::new();
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let ahead = way * turn.cos() - back * turn.sin();
            let end = if f.nail.broken { 0.62 } else { 0.03 };
            let wide = f.thick[3] * (1.3 + (end - 1.3) * t.powf(1.7));
            let bone = FINGERS + n * 3 + 2;
            let out = back * turn.cos() + way * turn.sin();
            rows.push(row(at, ahead, out, [wide * 0.72, wide], bone, t));
            at += ahead * (f.nail.long + 0.3) / steps as f32;
            turn += f.nail.bend.to_radians() / steps as f32;
        }
        rows
    }

    /// The point of the surface at the angle `u` (0 to 1, 0.5 is the back of the hand).
    fn point(&self, piece: Piece, row: &Row, u: f32) -> Vec3 {
        let turn = u * TAU;
        if let Piece::Nail(n) = piece {
            // The seam is the ridge on its back; it is flat below, and the break slants.
            let turn = turn + PI;
            let flat = if turn.cos() > 0.0 { 0.7 } else { 1.0 };
            let slant = if self.fingers[n].nail.broken {
                step(0.7, 1.0, row.along) * turn.sin() * 0.22
            } else {
                0.0
            };
            let ahead = row.inner.cross(row.side).normalize_or_zero();
            return row.at + row.inner * turn.cos() * flat + row.side * turn.sin() + ahead * slant;
        }
        let way = row.inner * turn.cos() + row.side * turn.sin();
        let far = |p: Vec3| match piece {
            Piece::Finger(n) => self.finger_far(n, p),
            _ => self.trunk_far(p),
        };
        let size = way.length();
        let way = way / size;
        let most = if size < 0.95 && piece == Piece::Palm && row.inner.length() < 0.5 {
            size
        } else if let Piece::Finger(n) = piece {
            self.fingers[n].thick[0] * 1.3
        } else {
            4.0
        };
        let mut out = 0.0;
        for _ in 0..60 {
            let d = far(row.at + way * out);
            if d > -0.002 || out > most {
                break;
            }
            out -= d * 0.9;
        }
        let out = out.min(most);
        match piece {
            Piece::Finger(_) if row.along < 0.0 => row.at + way * out * 0.8,
            Piece::Sleeve => {
                let folds = (noise(vec3(u_round(u, 2.6).x, u_round(u, 2.6).y, row.along * 0.5))
                    - 0.5)
                    * 0.75
                    + 0.1 * (turn * 5.0 + row.along * 1.3).sin();
                let open = (0.34 + 0.16 * step(3.0, HEM, row.along)) * step(0.0, HEM, row.along);
                row.at + way * (out + (open + folds * 0.5).max(0.04))
            }
            Piece::Bandage => {
                let loose = 0.17 + 0.05 * (turn * 2.0 + row.along * 3.0).sin();
                row.at + way * (out + loose)
            }
            _ => row.at + way * out,
        }
    }

    /// Above 0 where there is still cloth: the hem of the sleeve is torn, and threads hang out.
    fn torn(&self, s: &Spot) -> f32 {
        let far = if s.along < HEM {
            INSIDE + (HEM - INSIDE) * s.along / HEM
        } else {
            s.along
        };
        let (wide, fine) = (u_round(s.u, 2.2), u_round(s.u, 9.0));
        let hem = 0.95
            + (noise(vec3(wide.x, wide.y, 4.0)) - 0.5) * 1.5
            + (noise(vec3(fine.x, fine.y, 2.0)) - 0.5) * 0.7;
        let thread = step(0.7, 0.8, noise(vec3(fine.x * 4.0, fine.y * 4.0, far * 0.7)));
        far - hem + thread * 0.45
    }
}

/// Where the net of the sleeve begins, and how far its inner side goes back.
const HEM: f32 = 0.3;
const INSIDE: f32 = 1.7;

/// `u` on a circle, so that noise closes at the seam.
fn u_round(u: f32, wide: f32) -> Vec2 {
    Vec2::from_angle(u * TAU) * wide
}

// ---- Paint -------------------------------------------------------------------------------------

/// A point of a chart with all that the painter must know of it.
struct Spot {
    /// In the space of the hand.
    p: Vec3,
    normal: Vec3,
    u: f32,
    along: f32,
}

const RAW: Rgb = vec3(138.0, 98.0, 74.0);
const MEAT: Rgb = vec3(126.0, 24.0, 17.0);
const DARK_BLOOD: Rgb = vec3(46.0, 14.0, 11.0);
const BLOOD: Rgb = vec3(84.0, 20.0, 14.0);
const DIRT: Rgb = vec3(50.0, 40.0, 28.0);

/// The painter makes each dot of the texture out of so many squared.
const FINER: usize = 2;

/// 1 on the line `x` = 0, and softly 0 at the distance `wide`.
fn line(x: f32, wide: f32) -> f32 {
    (1.0 - (x / wide).powi(2)).max(0.0).powi(2)
}

/// How far `p` is from the line from `a` to `b`, seen from above the back of the hand; and how
/// far along it.
fn beside(p: Vec3, a: Vec2, b: Vec2) -> (f32, f32) {
    let (p, way) = (vec2(p.x, p.y), b - a);
    let t = ((p - a).dot(way) / way.length_squared()).clamp(0.0, 1.0);
    ((p - a - way * t).length(), t)
}

impl Arm {
    fn grain(&self) -> f32 {
        if self.right { 0.0 } else { 37.0 }
    }

    /// Above 0 in the open wound on the back of the right hand.
    fn wound(&self, p: Vec3) -> f32 {
        if !self.right || p.z < 0.0 {
            return -1.0;
        }
        let q = vec2(p.x - 1.9, p.y - 0.25);
        let q = vec2(q.x * 0.94 + q.y * 0.34, q.y * 0.94 - q.x * 0.34) / vec2(1.0, 0.52);
        1.0 - q.length() + (rough(p * 2.4) - 0.5) * 0.8
    }

    /// Above 0 in the scratches: across the first two fingers' knuckles and the forearm.
    fn scratch(&self, s: &Spot, piece: Piece) -> f32 {
        let cut = |a: Vec2, b: Vec2, q: Vec3| {
            let (d, t) = beside(q, a, b);
            let wide = 0.085 * (t * (1.0 - t) * 4.0).sqrt() * (0.7 + 0.6 * noise(q * 5.0));
            wide - d
        };
        match piece {
            Piece::Fore if !self.right => {
                let q = vec3(s.along, (s.u - 0.5) * 8.0, 0.0);
                let one = |n: f32| {
                    cut(
                        vec2(4.0 + n * 0.3, -1.6 + n * 0.62),
                        vec2(7.0, -0.6 + n * 0.6),
                        q,
                    )
                };
                one(0.0).max(one(1.0)).max(one(2.0))
            }
            Piece::Palm if !self.right && s.normal.z > 0.1 => cut(
                vec2(2.2, 0.9),
                vec2(3.3, -0.1),
                s.p,
            )
            .max(cut(vec2(2.4, 0.3), vec2(3.2, -0.6), s.p)),
            _ => -1.0,
        }
    }

    /// Small heights of the surface that the triangles do not have.
    fn relief(&self, piece: Piece, s: &Spot) -> f32 {
        let p = s.p + self.grain();
        let fine = (noise(p * 9.0) - 0.5) * 0.022 + (noise(p * 4.0) - 0.5) * 0.03;
        match piece {
            Piece::Finger(n) => {
                let f = &self.fingers[n];
                let mut h = fine;
                let back = 0.5 - 0.5 * (s.u * TAU).cos();
                // Folds of skin over the joints, more of them at the back.
                for k in 1..3 {
                    let k_long = if s.along < k as f32 {
                        LONG[n][k - 1]
                    } else {
                        LONG[n][k]
                    };
                    let x = (s.along - k as f32) * k_long;
                    let bow = 0.05 * (s.u * TAU * 2.0).cos() + (noise(p * 3.0) - 0.5) * 0.09;
                    for (at, deep) in [(-0.21, 0.6), (-0.06, 1.0), (0.07, 0.8), (0.2, 0.5)] {
                        let torn = step(0.25, 0.6, noise(vec3(s.u * 14.0, at * 40.0, p.x)));
                        let wide = 0.04 + 0.02 * deep;
                        h -= 0.045 * deep * torn * line(x - at - bow, wide) * step(0.3, 0.75, back);
                    }
                    h -= 0.07 * line(x + bow, 0.09) * step(0.45, 0.1, back);
                }
                // The sinew along the back.
                let side = (s.u - 0.5) * TAU * f.thick[1];
                h += 0.05 * line(side, 0.16) * step(1.0, 0.6, (s.along - 0.5).abs() * 2.0);
                // A wall of skin around the root of the nail.
                h + 0.06 * line((s.along - 2.86) * LONG[n][2], 0.12) * back
            }
            Piece::Palm => {
                let mut h = fine;
                let above = step(0.0, 0.5, s.normal.z);
                for (n, k) in KNUCKLES.iter().enumerate() {
                    let root = vec2(0.0, 0.3 - n as f32 * 0.2);
                    let (d, t) = beside(s.p, root, vec2(k.x, k.y));
                    h += 0.12 * line(d, 0.2) * above * step(0.12, 0.45, t) * step(1.0, 0.86, t);
                    // Wrinkles before the knuckles.
                    let x = s.p.x - k.x + (noise(p * 3.0) - 0.5) * 0.12;
                    let near = step(0.55, 0.3, (s.p.y - k.y).abs());
                    for at in [-0.24, -0.06, 0.1] {
                        h -= 0.025 * line(x - at, 0.05) * near * above;
                    }
                }
                h += 0.05 * self.vein(&s.p) * above;
                let below = 1.0 - above;
                for (a, b) in [
                    (vec2(0.6, 0.3), vec2(2.9, 0.2)),
                    (vec2(2.4, 1.2), vec2(2.2, -1.2)),
                    (vec2(3.0, 0.8), vec2(2.9, -1.3)),
                ] {
                    let d = beside(s.p + (noise(p * 1.5) - 0.5) * 0.3, a, b).0;
                    h -= 0.06 * line(d, 0.09) * below;
                }
                let open = self.wound(s.p);
                h += 0.07 * line(open + 0.12, 0.16) - 0.16 * step(-0.02, 0.2, open);
                h += 0.1 * step(0.1, 0.3, open) * self.strings(s.p);
                h - 0.07 * step(0.0, 0.05, self.scratch(s, piece))
            }
            Piece::Fore => {
                let mut h = fine;
                let around = (s.u - 0.5) * 7.0;
                for (at, slant) in [(0.35, 0.1), (-0.45, -0.05), (1.35, 0.16), (-1.3, -0.1)] {
                    let bow = (noise(vec3(s.along * 0.5, at, 7.0)) - 0.5) * 0.5;
                    h += 0.09
                        * line(around - at - s.along * slant - bow, 0.22)
                        * step(7.0, 3.0, s.along);
                }
                let bent = around + (noise(vec3(s.along * 0.9, 3.0, self.grain())) - 0.5) * 1.6;
                h += 0.04 * line(bent + 0.9 - s.along * 0.25, 0.16).max(line(bent - 1.7, 0.15));
                // The folds of the wrist.
                for at in [0.12, 0.4] {
                    let bow = (noise(p * 1.6) - 0.5) * 0.4;
                    let torn = step(0.35, 0.65, noise(p * 2.0 + 9.0));
                    h -= 0.03 * line(s.along - at + bow, 0.07) * torn;
                }
                h - 0.08 * step(0.0, 0.05, self.scratch(s, piece))
            }
            Piece::Nail(_) => {
                let side = (s.u * TAU).cos();
                0.02 * (side * 21.0 + noise(s.p * 3.0) * 2.0).sin()
                    + 0.02 * noise(vec3(s.along * 14.0, 1.0, self.grain()))
            }
            Piece::Sleeve => {
                let c = u_round(s.u, 3.0);
                let folds = rough(vec3(c.x, c.y, s.along * 0.55 + c.x * 0.4));
                let deep = lines(vec3(c.x * 0.6, c.y * 0.6, s.along * 0.35 + 5.0), 9.0);
                folds * 0.24 - deep * 0.05 + 0.012 * weave(s, 38.0)
                    - 0.05 * line(s.along - 1.6, 0.05)
            }
            Piece::Bandage => {
                let (at, n) = wrap(s);
                // Each turn lies over the one before it.
                let edge = 0.17 * (1.0 - at) * step(0.0, 0.1, at) + 0.05 * line(at - 0.13, 0.07);
                let pull = noise(vec3(s.u * 26.0, n, at * 2.0)) * 0.06;
                edge + pull + 0.014 * weave(s, 32.0)
            }
        }
    }

    /// The veins on the back of the hand: 1 on them.
    fn vein(&self, p: &Vec3) -> f32 {
        let q = *p + (noise(*p * 1.4 + self.grain()) - 0.5) * vec3(0.3, 0.5, 0.0);
        let mut v = 0.0_f32;
        for (a, b) in [
            (vec2(0.3, 0.9), vec2(1.3, 0.3)),
            (vec2(1.3, 0.3), vec2(2.7, 0.75)),
            (vec2(1.3, 0.3), vec2(2.9, -0.02)),
            (vec2(0.2, -0.7), vec2(1.7, -0.5)),
            (vec2(1.7, -0.5), vec2(2.8, -0.8)),
            (vec2(1.7, -0.5), vec2(2.4, -0.05)),
        ] {
            v = v.max(line(beside(q, a, b).0, 0.12));
        }
        v
    }

    /// The bare sinews in the wound.
    fn strings(&self, p: Vec3) -> f32 {
        let q = p.y - 0.25 + (noise(p * 1.7) - 0.5) * 0.25 - (p.x - 1.9) * 0.1;
        line(q - 0.13, 0.11).max(line(q + 0.17, 0.1))
    }

    /// The colour without any light, and how wet or hard it shines.
    fn colour(&self, piece: Piece, s: &Spot) -> (Rgb, f32) {
        let q = s.p + self.grain();
        match piece {
            Piece::Nail(_) => {
                let c = vec3(128.0, 104.0, 62.0)
                    .lerp(vec3(66.0, 50.0, 32.0), step(0.1, 0.45, s.along))
                    .lerp(vec3(26.0, 22.0, 18.0), step(0.35, 0.8, s.along));
                let blood = step(0.3, 0.05, s.along + (rough(q * 3.0) - 0.5) * 0.3);
                (
                    c.lerp(DARK_BLOOD, blood * 0.8) * (0.8 + 0.4 * noise(q * 6.0)),
                    0.75,
                )
            }
            Piece::Sleeve => (self.shirt(s), 0.0),
            Piece::Bandage => (self.linen(s), 0.0),
            _ => self.skin(piece, s, q),
        }
    }

    fn skin(&self, piece: Piece, s: &Spot, q: Vec3) -> (Rgb, f32) {
        // The skin of the body, with its spots as small as a hand needs them.
        let mut c = shape::skin(q * 2.2) * vec3(0.9, 0.94, 0.86);
        let mut gloss = 0.12;
        let mut bloody = 0.0_f32;
        match piece {
            Piece::Finger(n) => {
                let back = 0.5 - 0.5 * (s.u * TAU).cos();
                for k in 0..3 {
                    let x = (s.along - k as f32) * LONG[n][k.min(2)];
                    c = c.lerp(RAW, line(x, 0.45) * back * 0.45);
                }
                let tip = s.along + (rough(q * 2.0) - 0.5) * 0.7;
                c = c.lerp(DIRT, step(1.7, 2.9, tip) * 0.72);
                bloody = step(2.35, 2.95, tip) * 0.75;
                bloody = bloody.max(step(0.64, 0.72, rough(q * 1.3 + 8.0)) * 0.7);
            }
            Piece::Palm => {
                for k in KNUCKLES {
                    c = c.lerp(
                        RAW,
                        line((s.p - k - vec3(0.0, 0.0, 0.4)).length(), 0.6) * 0.45,
                    );
                }
                if s.normal.z > 0.0 {
                    c = c.lerp(vec3(66.0, 80.0, 84.0), self.vein(&s.p) * 0.5);
                } else {
                    c = c.lerp(DIRT, 0.35);
                }
            }
            Piece::Fore => {
                let around = (s.u - 0.5) * 7.0;
                let bent = around + (noise(vec3(s.along * 0.9, 3.0, self.grain())) - 0.5) * 1.6;
                let vein = line(bent + 0.9 - s.along * 0.25, 0.16).max(line(bent - 1.7, 0.14));
                c = c.lerp(vec3(66.0, 80.0, 84.0), vein * 0.5);
            }
            _ => {}
        }
        let open = self.wound(s.p);
        if piece == Piece::Palm && open > -0.7 {
            c = c.lerp(vec3(108.0, 56.0, 54.0), step(-0.7, -0.15, open) * 0.6);
            c = c.lerp(vec3(44.0, 16.0, 14.0), line(open + 0.02, 0.12));
            let inside = step(0.02, 0.12, open);
            let meat = MEAT.lerp(DARK_BLOOD, step(0.35, 0.7, rough(q * 2.6)));
            let meat = meat.lerp(
                vec3(196.0, 172.0, 134.0),
                self.strings(s.p) * step(0.1, 0.3, open),
            );
            c = c.lerp(meat, inside);
            gloss += inside * 0.5;
            // It ran down to the wrist.
            let run = line(s.p.y - 0.1 + (noise(q * 1.5) - 0.5) * 0.5, 0.42);
            bloody = bloody.max(run * step(2.0, 1.6, s.p.x) * step(0.1, 1.0, s.p.x) * 0.7);
        }
        let cut = self.scratch(s, piece);
        c = c.lerp(vec3(120.0, 58.0, 52.0), step(-0.22, -0.02, cut) * 0.55);
        c = c.lerp(BLOOD, step(-0.01, 0.03, cut));
        c = c.lerp(DARK_BLOOD.lerp(BLOOD, noise(q * 1.9)), bloody);
        (c, gloss + bloody * 0.2)
    }

    /// The checked red shirt of the body.
    fn shirt(&self, s: &Spot) -> Rgb {
        let c = u_round(s.u, 3.0);
        let slack = (noise(vec3(c.x, c.y, s.along * 0.5)) - 0.5) * 0.3;
        // Whole squares around the arm.
        let band = |x: f32| {
            let x = (x + slack).rem_euclid(1.0);
            step(0.0, 0.08, x) * step(0.54, 0.46, x)
        };
        let (a, b) = (band(s.u * 9.0), band(s.along / 1.2));
        let mut red = vec3(142.0, 42.0, 34.0);
        red *= (1.0 - 0.45 * a) * (1.0 - 0.45 * b);
        red *= 0.84 + 0.32 * weave(s, 38.0);
        let q = vec3(c.x, c.y, s.along);
        let gray = Vec3::splat(red.element_sum() / 3.0) * vec3(1.05, 1.0, 0.9);
        red = red.lerp(gray, 0.28 + 0.3 * rough(q * 0.6));
        red = red.lerp(DIRT, step(0.46, 0.72, rough(q * 0.7 + 3.0)) * 0.65);
        let torn = self.torn(s);
        if torn < 0.0 {
            return HOLE;
        }
        if s.along < HEM {
            return red * 0.3;
        }
        // The hem is dark with old blood, and its last threads are pale.
        let hem = s.along + (rough(q * 1.4 + 9.0) - 0.5) * 1.2;
        red = red.lerp(DARK_BLOOD, step(2.2, 1.1, hem) * 0.55);
        red.lerp(
            vec3(150.0, 112.0, 88.0),
            step(0.16, 0.0, torn) * noise(q * 7.0),
        )
    }

    /// A strip of linen, wound around wrist and hand.
    fn linen(&self, s: &Spot) -> Rgb {
        let c = u_round(s.u, 2.4);
        let q = vec3(c.x, c.y, s.along);
        let (at, n) = wrap(s);
        let mut c = vec3(170.0, 156.0, 118.0) * (0.86 + 0.14 * noise(vec3(n * 5.0, 1.0, 1.0)));
        c *= 0.9 + 0.2 * weave(s, 32.0);
        c = c.lerp(
            vec3(112.0, 94.0, 62.0),
            step(0.38, 0.72, rough(q * 0.8 + 21.0)) * 0.7,
        );
        // Dirt has gathered under the edges.
        c = c.lerp(DIRT, step(0.7, 1.0, at) * 0.7 + line(at, 0.04) * 0.5);
        // Blood came through at the back of the hand: a brown rim, red inside.
        let far = vec2((s.u - 0.56) * 6.5, s.along + 0.15).length() + (rough(q * 1.5) - 0.5) * 0.9;
        c = c.lerp(vec3(92.0, 46.0, 30.0), step(1.0, 0.85, far) * 0.6);
        c.lerp(BLOOD, step(0.8, 0.3, far) * 0.75)
    }
}

/// Threads up and down, 0 to 1.
fn weave(s: &Spot, fine: f32) -> f32 {
    0.5 + 0.25 * (s.u * TAU * fine).sin() + 0.25 * (s.along * fine * 0.8).sin()
}

/// Where a point lies across the strip of the bandage (0 to 1), and on which turn of it.
fn wrap(s: &Spot) -> (f32, f32) {
    let bent = 0.16 * (s.u * TAU).sin() + 0.1 * (s.u * TAU * 2.0 + 1.0).sin();
    // One turn climbs by one strip, so that it closes at the seam.
    let x = s.along / 0.92 + s.u + bent;
    (x.rem_euclid(1.0), x.floor())
}

// ---- All together ------------------------------------------------------------------------------

/// The same on `threads` cores; the parts in their order.
fn each<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = 8;
    let chunk = count.div_ceil(threads).max(1);
    let work = &work;
    std::thread::scope(|scope| {
        let running: Vec<_> = (0..count)
            .step_by(chunk)
            .map(|from| {
                let part = from..(from + chunk).min(count);
                scope.spawn(move || part.map(work).collect::<Vec<T>>())
            })
            .collect();
        running
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    })
}

impl Chart {
    /// The ring at `v` (0 to 1).
    fn at(&self, v: f32) -> Row {
        let count = (self.rows.len() - 1) as f32;
        let n = (v * count).clamp(0.0, count - 0.0001);
        let k = n as usize;
        Row::mix(&self.rows[k], &self.rows[k + 1], n.fract())
    }

    fn cloth(&self) -> bool {
        matches!(self.piece, Piece::Nail(_) | Piece::Sleeve | Piece::Bandage)
    }

    fn spot(&self, arm: &Arm, u: f32, v: f32) -> Spot {
        let row = self.at(v);
        let p = arm.point(self.piece, &row, u);
        let normal = if self.cloth() {
            let e = 0.004;
            let on = |u: f32, v: f32| arm.point(self.piece, &self.at(v.clamp(0.0, 1.0)), u);
            let round = on(u + e, v) - on(u - e, v);
            let up = on(u, v + e) - on(u, v - e);
            let n = round.cross(up).normalize_or(Vec3::Z);
            if n.dot(p - row.at) < 0.0 { -n } else { n }
        } else {
            normal(p, 0.12, |p| arm.far(p))
        };
        Spot {
            p,
            normal,
            u,
            along: row.along,
        }
    }

    fn paint(&self, arm: &Arm, texture: &mut Texture) {
        let [w, h] = self.size.map(|n| n * FINER);
        let spots = each(w * h, |n| {
            let (x, y) = (n % w, n / w);
            self.spot(arm, x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32)
        });
        let high = each(w * h, |n| arm.relief(self.piece, &spots[n]));
        let lamp = arm.own_way(LAMP).normalize();
        let eye = arm.own_way(-arm.wrist).normalize();
        let done = each(w * h, |n| {
            let (x, y) = (n % w, n / w);
            // The seam: the first and the last dot are the same place.
            let left = y * w + if x == 0 { w - 2 } else { x - 1 };
            let right = y * w + if x == w - 1 { 1 } else { x + 1 };
            let (up, down) = (y.saturating_sub(1) * w + x, (y + 1).min(h - 1) * w + x);
            let (a, b) = (spots[right].p - spots[left].p, spots[down].p - spots[up].p);
            let (ha, hb) = (high[right] - high[left], high[down] - high[up]);
            let (e, f, g) = (a.dot(a), a.dot(b), b.dot(b));
            let whole = e * g - f * f;
            let slope = if whole > 1e-9 {
                a * ((ha * g - hb * f) / whole) + b * ((hb * e - ha * f) / whole)
            } else {
                Vec3::ZERO
            };
            let s = &spots[n];
            let fine = (s.normal - slope.clamp_length_max(1.6)).normalize();
            let mut open = 1.0;
            for (far, much) in [(0.12, 0.25), (0.35, 0.35), (0.9, 0.3), (1.8, 0.2)] {
                let free = arm.far(s.p + s.normal * far) + if self.cloth() { 0.2 } else { 0.0 };
                open -= ((far - free) / far).clamp(0.0, 1.0) * much;
            }
            // Hollows between the heights are dark, too.
            let around = [left, right, up, down].map(|n| high[n]);
            let hollow = around.iter().sum::<f32>() / 4.0 - high[n];
            // Cloth is matte: less light where the lamp shines, and more in the shade.
            let (dark, bright) = if self.piece == Piece::Sleeve {
                (0.6, 0.42)
            } else {
                (0.42, 0.66)
            };
            let light = dark + bright * fine.dot(lamp).max(0.0) + 0.1 * fine.dot(eye).max(0.0);
            let (colour, gloss) = arm.colour(self.piece, s);
            let half = (lamp + eye).normalize();
            let shine = fine.dot(half).max(0.0).powi(18) * gloss;
            // The hand between thumb and finger is not as dark as the gaps between the fingers.
            let least = if self.piece == Piece::Palm { 0.55 } else { 0.3 };
            let shade = (least + (1.0 - least) * open.max(0.0))
                * (1.0 - (hollow * 14.0).clamp(-0.25, 0.45));
            if colour == HOLE {
                return HOLE;
            }
            colour * light * shade + vec3(190.0, 184.0, 160.0) * shine * open.max(0.0)
        });
        for y in 0..self.size[1] {
            for x in 0..self.size[0] {
                let from = |n: usize| (y * FINER + n / FINER) * w + x * FINER + n % FINER;
                let all = (0..FINER * FINER).map(|n| done[from(n)]);
                let whole: Vec<Rgb> = all.filter(|c| *c != HOLE).collect();
                let at = (self.corner[1] + y) * texture.size[0] + self.corner[0] + x;
                texture.pixels[at] = if whole.len() * 2 > FINER * FINER {
                    whole.iter().sum::<Rgb>() / whole.len() as f32
                } else {
                    HOLE
                };
            }
        }
    }

    fn lay(&self, arm: &Arm, skin: &mut Skin) {
        let mut before: Option<Vec<Corner>> = None;
        let count = self.rows.len() - 1;
        for n in 0..=count {
            let v = n as f32 / count as f32;
            let corners = (0..=self.sides).map(|k| {
                let u = k as f32 / self.sides as f32;
                let s = self.spot(arm, u, v);
                let on =
                    |n: usize, t: f32| self.corner[n] as f32 + 0.5 + t * (self.size[n] - 1) as f32;
                let held = bone(arm.right, self.rows[n].bone);
                let normal = arm.seen_way(s.normal);
                (
                    skin.vertex(arm.seen(s.p), normal, held),
                    vec2(on(0, u), on(1, v)),
                )
            });
            let corners: Vec<Corner> = corners.collect();
            if let Some(before) = before {
                skin.band(self.texture, &before, &corners);
            }
            before = Some(corners);
        }
    }
}

pub fn skin() -> Skin {
    let mut skin = Skin::default();
    for name in ["claw_left.bmp", "claw_right.bmp", "rags.bmp"] {
        let size = [256, 256];
        let pixels = vec![DIRT; size[0] * size[1]];
        skin.textures.push(Texture { name, size, pixels });
    }
    for arm in arms() {
        for chart in arm.charts() {
            chart.lay(&arm, &mut skin);
            chart.paint(&arm, &mut skin.textures[chart.texture]);
        }
    }
    skin
}

/// All bones in the pose in which the arms are built.
pub fn bones() -> Vec<Bone> {
    let mut all = vec![Bone {
        name: "Claws".into(),
        parent: None,
        at: Vec3::ZERO,
        turn: Quat::IDENTITY,
    }];
    for arm in arms() {
        let side = if arm.right { "R" } else { "L" };
        let mut add = |name: &str, parent: Option<usize>, at: Vec3, along: Vec3, up: Vec3| {
            all.push(Bone {
                name: format!("{side} {name}"),
                parent: Some(parent.map_or(0, |n| bone(arm.right, n))),
                at: arm.seen(at),
                turn: frame(arm.seen_way(along), arm.seen_way(up)),
            });
        };
        add("Forearm", None, arm.elbow, -arm.elbow, Vec3::Z);
        add("Wrist", Some(FORE), Vec3::ZERO, Vec3::X, Vec3::Z);
        add("Hand", Some(FORE), Vec3::ZERO, Vec3::X, Vec3::Z);
        for (n, f) in arm.fingers.iter().enumerate() {
            for k in 0..3 {
                let own = FINGERS + n * 3 + k;
                let parent = if k == 0 { HAND } else { own - 1 };
                let way = f.joints[k + 1] - f.joints[k];
                add(
                    &format!("Finger{n}{k}"),
                    Some(parent),
                    f.joints[k],
                    way,
                    f.backs[k],
                );
            }
        }
    }
    all
}

/// The axis around which each part of a finger bends to the palm.
pub fn axis(arm: &Arm, n: usize, k: usize) -> Vec3 {
    let f = &arm.fingers[n];
    let way = arm.seen_way(f.joints[k + 1] - f.joints[k]);
    arm.seen_way(f.backs[k]).cross(way).normalize()
}

/// The space of the hand as the eye sees it: its X, Y and Z.
pub fn space(arm: &Arm) -> Mat3 {
    Mat3::from_cols(
        arm.seen_way(Vec3::X),
        arm.seen_way(Vec3::Y),
        arm.seen_way(Vec3::Z),
    )
}
