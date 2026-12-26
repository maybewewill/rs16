//! The body as a formula: how far a point is from the skin, and what colour the skin has there.
//!
//! The zombie stands upright with its arms held away from the body. X is forward, Y is left, Z is
//! up, and the floor is at 0. One unit is about an inch.

use glam::{Quat, Vec3, vec3};

pub type Rgb = Vec3;

/// The middle of the head.
pub const HEAD: Vec3 = vec3(9.6, 0.0, 66.0);
pub const SHOULDER: Vec3 = vec3(2.4, 6.9, 56.5);
pub const ELBOW: Vec3 = vec3(1.2, 15.0, 48.0);
pub const WRIST: Vec3 = vec3(3.4, 23.4, 38.6);
pub const KNUCKLES: Vec3 = vec3(4.4, 26.0, 35.4);
pub const HIP: Vec3 = vec3(0.0, 3.4, 37.5);
pub const KNEE: Vec3 = vec3(1.0, 4.7, 20.5);
pub const ANKLE: Vec3 = vec3(-1.0, 5.2, 4.2);
pub const BALL: Vec3 = vec3(4.6, 6.0, 1.3);

// ---- Noise -------------------------------------------------------------------------------------

fn hash(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ (z as u32).wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

/// Smooth noise from 0 to 1, with one bump per unit.
pub fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let f = f * f * (3.0 - 2.0 * f);
    let (x, y, z) = (cell.x as i32, cell.y as i32, cell.z as i32);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let edge = |y: i32, z: i32| mix(hash(x, y, z), hash(x + 1, y, z), f.x);
    let side = |z: i32| mix(edge(y, z), edge(y + 1, z), f.y);
    mix(side(z), side(z + 1), f.z)
}

/// Noise with finer noise on top, 0 to 1.
pub fn rough(p: Vec3) -> f32 {
    noise(p) * 0.5
        + noise(p * 2.03 + 7.1) * 0.25
        + noise(p * 4.1 + 3.7) * 0.15
        + noise(p * 8.3 + 1.9) * 0.1
}

/// Thin crooked lines: 1 on a line, 0 away from it.
pub fn lines(p: Vec3, thin: f32) -> f32 {
    let bent = p + 1.4 * vec3(noise(p * 0.7), noise(p * 0.7 + 31.0), noise(p * 0.7 + 57.0));
    (1.0 - (noise(bent) - 0.5).abs() * thin).clamp(0.0, 1.0)
}

pub fn step(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---- Simple bodies -----------------------------------------------------------------------------

/// Both together, with a soft edge of the width `k`.
pub fn join(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// `a` without `b`.
fn cut(a: f32, b: f32, k: f32) -> f32 {
    -join(-a, b, k)
}

pub fn egg(p: Vec3, r: Vec3) -> f32 {
    let far = (p / r).length();
    let slope = (p / (r * r)).length();
    if slope < 1e-6 {
        return -r.min_element();
    }
    far * (far - 1.0) / slope
}

/// A rod from `a` to `b`, `ra` thick at one end and `rb` at the other.
pub fn rod(p: Vec3, a: Vec3, b: Vec3, ra: f32, rb: f32) -> f32 {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
    (p - a - along * t).length() - (ra + (rb - ra) * t)
}

fn side(p: Vec3) -> Vec3 {
    vec3(p.x, p.y.abs(), p.z)
}

// ---- What covers what --------------------------------------------------------------------------

/// Above 0 inside of a ragged spot around `at`.
fn spot(p: Vec3, at: Vec3, r: Vec3, ragged: f32) -> f32 {
    let far = ((p - at) / r).length();
    1.0 - far + (rough(p * 0.9) - 0.5) * ragged
}

/// The big wound over the ribs.
pub fn flank(p: Vec3) -> f32 {
    spot(p, vec3(5.0, 3.9, 47.6), vec3(4.4, 3.2, 4.3), 0.9)
}

/// Above 0 where the shirt is.
pub fn shirt(p: Vec3) -> f32 {
    let around = p.y.atan2(p.x);
    let ragged = (noise(vec3(around * 4.0, 0.0, 3.0)) - 0.5) * 7.0
        + (noise(vec3(around * 13.0, 5.0, 3.0)) - 0.5) * 3.0;
    let hem = p.z - (41.2 + ragged);
    // The neck, deeper in front, and the shirt has slipped from the left shoulder.
    let neck = 60.8 - p.x * 0.32 - p.z + p.y.abs() * 0.16 - (p.y - 3.0).max(0.0) * 0.9
        + (rough(p) - 0.5) * 1.6;
    let tear = -spot(p, vec3(5.0, 4.2, 47.2), vec3(5.0, 4.1, 5.6), 1.3) * 4.0;
    let back = -spot(p, vec3(-5.5, -3.2, 52.0), vec3(3.0, 2.0, 4.6), 1.2) * 4.0;
    let right = -spot(p, vec3(6.0, -3.4, 43.6), vec3(3.0, 1.3, 2.4), 1.2) * 3.0;
    hem.min(neck).min(tear).min(back).min(right)
}

/// Above 0 where the right sleeve is.
pub fn sleeve(p: Vec3) -> f32 {
    let along = (p - vec3(SHOULDER.x, -SHOULDER.y, SHOULDER.z)).dot(
        (vec3(ELBOW.x, -ELBOW.y, ELBOW.z) - vec3(SHOULDER.x, -SHOULDER.y, SHOULDER.z)).normalize(),
    );
    7.4 + (rough(p * 1.3) - 0.5) * 8.0 - along
}

/// Above 0 where the trousers are.
pub fn trousers(p: Vec3) -> f32 {
    let ragged = (rough(vec3(p.x * 1.1, p.y * 1.1, p.z * 0.25)) - 0.5) * 11.0;
    let hem = p.z - if p.y > 0.0 { 8.6 } else { 14.2 } - ragged;
    let holes = [
        (vec3(4.6, -4.6, 21.6), vec3(3.2, 2.6, 3.4)),
        (vec3(4.6, 5.2, 29.6), vec3(3.0, 1.9, 3.6)),
        (vec3(-4.5, 5.0, 17.0), vec3(3.0, 1.8, 3.0)),
        (vec3(-4.5, -4.6, 31.0), vec3(3.0, 1.4, 2.6)),
    ];
    let whole = holes
        .iter()
        .map(|(at, r)| -spot(p, *at, *r, 1.3) * 3.0)
        .fold(hem, f32::min);
    whole.min(42.0 - p.z)
}

/// The height of the ribs under the skin, 0 to 1.
fn ribs(p: Vec3) -> f32 {
    let q = p - vec3(0.4, 0.0, 0.0);
    // Ribs fall towards the front.
    let level = q.z + q.x * 0.38 + 0.02 * q.y * q.y;
    let wave = (level * std::f32::consts::TAU / 2.15).sin() * 0.5 + 0.5;
    let sides = step(1.1, 2.6, q.y.abs());
    wave * sides * step(43.5, 45.5, p.z) * step(57.0, 54.0, p.z)
}

// ---- The parts ---------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Body,
    Head,
    /// Of the left side; the right one is its mirror image, with its own skin.
    Arm,
    Leg,
    Foot,
    Hand,
    Finger,
}

fn body(p: Vec3, fine: bool) -> f32 {
    let s = side(p);
    let tilt = Quat::from_rotation_y(0.16);
    let mut d = egg(
        tilt.inverse() * (p - vec3(0.4, 0.0, 51.4)),
        vec3(4.5, 5.7, 7.6),
    );
    d = join(d, egg(p - vec3(-0.5, 0.0, 43.0), vec3(2.6, 3.9, 7.5)), 2.2);
    d = join(d, egg(p - vec3(-0.3, 0.0, 38.4), vec3(3.8, 5.8, 4.6)), 2.0);
    // The bent back, the shoulders and the muscles beside the neck.
    d = join(d, egg(p - vec3(-1.9, 0.0, 55.6), vec3(3.4, 5.2, 4.6)), 2.4);
    d = join(d, rod(s, vec3(1.0, 2.6, 57.6), SHOULDER, 1.9, 2.0), 1.8);
    d = join(
        d,
        rod(s, vec3(4.2, 0.5, 59.6), vec3(1.4, 5.2, 57.4), 1.7, 1.2),
        1.4,
    );
    // Collar bones, breast and shoulder blades.
    d = join(
        d,
        rod(s, vec3(5.0, 0.9, 56.6), vec3(3.6, 6.2, 57.6), 0.55, 0.55),
        0.9,
    );
    d = join(d, egg(s - vec3(4.2, 2.9, 53.8), vec3(1.4, 2.4, 1.9)), 1.6);
    d = join(
        d,
        rod(s, vec3(-4.4, 2.2, 57.0), vec3(-4.0, 4.4, 52.4), 0.9, 0.7),
        1.0,
    );
    if !fine {
        return d - 0.3 * step(0.0, 0.8, shirt(p)) - 0.45 * step(-0.5, 0.5, trousers(p));
    }
    d -= 0.45 * ribs(p) * step(0.5, -0.5, trousers(p));
    // The spine.
    let knobs = 0.4 + 0.35 * (p.z * std::f32::consts::TAU / 1.9).sin();
    d -= knobs * step(1.0, 0.2, p.y.abs()) * step(0.0, -2.0, p.x);
    // The wound: flesh inside, the ribs across it.
    let open = step(0.0, 0.35, flank(p));
    d += open * (1.5 - 1.5 * step(0.45, 0.8, ribs(p)));
    d + clothes(p, shirt(p), 0.0)
}

/// How far cloth lifts the surface (below 0 = outwards).
fn clothes(p: Vec3, shirt: f32, more: f32) -> f32 {
    let folds = rough(vec3(p.x * 0.5, p.y * 0.5, p.z * 0.22 + p.y * 0.12)) - 0.5;
    let on_shirt = step(0.0, 0.25, shirt);
    let hangs = (noise(vec3(p.y.atan2(p.x) * 3.2, 9.0, p.z * 0.07)) - 0.5) * step(52.0, 43.0, p.z);
    let legs = step(0.0, 0.25, trousers(p));
    let knee = (p.z * 1.25 + p.y * 0.6 + noise(p * 0.35) * 5.0).sin()
        * (step(6.0, 1.0, (p.z - 20.5).abs()) * 0.35 + step(8.0, 1.0, (p.z - 10.0).abs()) * 0.45);
    -on_shirt * (0.42 + folds * 0.7 + hangs * 1.1 + more) - legs * (0.45 + folds * 1.1 + knee)
}

fn head(p: Vec3, fine: bool) -> f32 {
    let q = p - HEAD;
    let s = side(q);
    let mut d = egg(q - vec3(-0.5, 0.0, 1.2), vec3(4.5, 3.35, 3.85));
    d = join(d, egg(q - vec3(1.7, 0.0, -1.7), vec3(2.5, 2.2, 3.0)), 0.9);
    // Brow, cheek bones, nose.
    d = join(
        d,
        rod(s, vec3(3.85, 0.4, 0.75), vec3(2.6, 2.55, 1.35), 0.8, 0.7),
        0.6,
    );
    d = join(
        d,
        rod(s, vec3(3.1, 1.95, -1.45), vec3(0.2, 3.0, -0.9), 0.8, 0.55),
        0.5,
    );
    d = join(
        d,
        rod(q, vec3(4.0, 0.0, 0.3), vec3(4.75, 0.0, -1.3), 0.5, 0.62),
        0.6,
    );
    // The upper jaw.
    d = join(
        d,
        egg(q - vec3(2.5, 0.0, -2.6), vec3(2.25, 1.75, 1.35)),
        0.8,
    );
    // Hollow temples, cheeks and eyes.
    d = cut(d, egg(s - vec3(2.0, 3.9, 1.6), vec3(2.2, 1.25, 1.7)), 0.7);
    d = cut(d, egg(s - vec3(1.7, 3.6, -3.7), vec3(2.0, 1.5, 1.7)), 0.8);
    d = cut(
        d,
        egg(s - vec3(4.1, 1.38, -0.25), vec3(1.7, 0.95, 0.72)),
        0.45,
    );
    // The neck.
    d = join(
        d,
        rod(q, vec3(-6.8, 0.0, -9.6), vec3(-1.7, 0.0, -2.4), 2.05, 1.85),
        1.1,
    );
    d = join(
        d,
        rod(s, vec3(-4.2, 0.9, -9.2), vec3(-1.0, 2.4, -2.4), 0.6, 0.55),
        0.7,
    );
    // The open lower jaw.
    let (turn, chin) = (vec3(-0.6, 2.15, -5.4), vec3(2.5, 0.8, -7.7));
    let mut jaw = rod(s, vec3(-0.7, 2.6, -2.2), turn, 0.65, 0.75);
    jaw = join(jaw, rod(s, turn, chin, 0.75, 0.85), 0.5);
    jaw = join(jaw, rod(s, chin, vec3(2.7, 0.0, -7.7), 0.85, 0.95), 0.6);
    jaw = join(jaw, egg(q - vec3(0.4, 0.0, -6.9), vec3(2.5, 1.9, 0.8)), 0.6);
    d = join(d, jaw, 0.4);
    // Torn cheeks, stretched between the jaws.
    d = join(d, egg(s - vec3(0.9, 1.85, -4.9), vec3(1.7, 0.5, 2.6)), 0.5);
    d = cut(d, mouth(q), 0.25);
    d = d.min(gums(q));
    if !fine {
        return d;
    }
    d = d.max(-(gums(q) + 0.35)).min(teeth(q));
    for y in [-1.0, 1.0_f32] {
        d = d.min((q - vec3(2.85, 1.34 * y, -0.25)).length() - 0.66);
        // Nostrils.
        d = cut(
            d,
            egg(q - vec3(5.2, 0.32 * y, -1.65), vec3(0.6, 0.2, 0.42)),
            0.12,
        );
    }
    // Ears lie flat against the skull; the left one is bitten off.
    let ear = egg(s - vec3(-0.6, 3.1, -0.6), vec3(0.95, 0.55, 1.4));
    let ear = cut(
        ear,
        egg(s - vec3(-0.4, 3.6, -0.6), vec3(0.45, 0.35, 0.8)),
        0.15,
    );
    d = join(d, if q.y > 0.0 { ear.max(q.z + 0.7) } else { ear }, 0.25);
    // Wrinkles over the brow and beside the mouth; a gash over the skull.
    let wrinkle =
        (q.z * 6.5 + noise(p * 0.8) * 3.0).sin() * step(2.5, 4.0, q.x) * step(1.2, 2.2, q.z);
    d -= 0.05 * wrinkle * step(4.2, 3.0, q.z);
    d += 0.3 * step(0.0, 0.3, gash(p));
    d - (rough(p * 1.4) - 0.5) * 0.22
}

fn mouth(q: Vec3) -> f32 {
    egg(q - vec3(3.3, 0.0, -5.0), vec3(3.3, 1.55, 1.75))
}

/// The two rows in which the teeth stand: the upper and the lower one.
const ROWS: [(usize, Vec3, f32); 2] = [
    (10, vec3(2.0, 0.0, -3.1), -1.0),
    (9, vec3(1.0, 0.0, -7.2), 1.0),
];

/// The rows as two smooth bands.
fn gums(q: Vec3) -> f32 {
    let band = |at: Vec3, up: f32| {
        let p = q - at;
        let around = (vec3(p.x.max(0.0), p.y, 0.0).length() - 1.7).abs() - 0.28;
        around.max((p.z * up - 0.5).abs() - 0.5).max(-p.x)
    };
    band(ROWS[0].1, -1.0).min(band(ROWS[1].1, 1.0))
}

fn teeth(q: Vec3) -> f32 {
    let mut d = f32::MAX;
    for (n, at, up) in ROWS {
        for i in 0..n {
            if hash(i as i32, n as i32, 8) < 0.14 {
                continue;
            }
            let a = (i as f32 - (n - 1) as f32 * 0.5) / n as f32 * 3.0;
            let root = at + vec3(a.cos(), a.sin(), 0.0) * 1.71;
            let long = 0.72 + 0.4 * hash(i as i32, n as i32, 3);
            let tip = root + vec3(0.0, 0.0, long * up);
            d = d.min(rod(q, root, tip, 0.27, 0.16));
        }
    }
    d
}

/// The open spot on the head.
fn gash(p: Vec3) -> f32 {
    spot(p, HEAD + vec3(0.9, -2.6, 4.0), vec3(2.6, 1.3, 1.6), 1.0)
}

fn arm(p: Vec3, fine: bool, right: bool) -> f32 {
    let down = (ELBOW - SHOULDER).normalize();
    let fore = (WRIST - ELBOW).normalize();
    let mut d = rod(p, SHOULDER, SHOULDER + down * 4.0, 2.15, 1.75);
    d = join(d, rod(p, SHOULDER + down * 3.0, ELBOW, 1.8, 1.3), 0.8);
    d = join(
        d,
        egg(
            p - (SHOULDER + down * 6.4 + vec3(0.7, 0.0, 0.2)),
            vec3(1.6, 1.9, 2.0),
        ),
        1.0,
    );
    d = join(d, (p - ELBOW - vec3(-0.35, 0.1, 0.0)).length() - 1.5, 0.7);
    d = join(d, rod(p, ELBOW, ELBOW + fore * 3.6, 1.4, 1.85), 0.7);
    d = join(d, rod(p, ELBOW + fore * 3.6, WRIST, 1.85, 1.08), 0.8);
    d = join(d, rod(p, WRIST, WRIST + fore * 2.0, 1.1, 1.0), 0.6);
    let own = vec3(p.x, if right { -p.y } else { p.y }, p.z);
    let on = if right {
        step(0.0, 0.3, sleeve(own))
    } else {
        0.0
    };
    let folds = rough(own * vec3(0.7, 0.7, 0.7)) - 0.5;
    if !fine {
        return d - on * 0.5;
    }
    d -= on * (0.5 + folds * 1.1);
    // Sinews and the bite in the left forearm.
    let along = (p - ELBOW).dot(fore);
    let sinew = (p.x * 5.0 + noise(own * 0.6) * 4.0).sin() * step(3.0, 6.0, along);
    d -= 0.07 * sinew * (1.0 - on);
    if !right {
        d += 0.5 * step(0.0, 0.4, bite(p)) * (0.6 + 0.8 * rough(p * 2.0));
    }
    d - (rough(own * 1.2) - 0.5) * 0.3
}

fn bite(p: Vec3) -> f32 {
    spot(
        p,
        ELBOW.lerp(WRIST, 0.42) + vec3(1.0, 0.8, 1.0),
        vec3(2.3, 2.3, 2.6),
        1.1,
    )
}

fn leg(p: Vec3, fine: bool, right: bool) -> f32 {
    let mut d = rod(
        p,
        HIP + vec3(-0.2, -0.6, 1.6),
        HIP.lerp(KNEE, 0.16),
        2.4,
        2.9,
    );
    d = join(
        d,
        rod(p, HIP.lerp(KNEE, 0.16), HIP.lerp(KNEE, 0.4), 2.9, 2.4),
        1.0,
    );
    d = join(d, rod(p, HIP.lerp(KNEE, 0.35), KNEE, 2.45, 1.6), 1.4);
    d = join(
        d,
        egg(p - KNEE - vec3(0.7, 0.0, 0.2), vec3(1.6, 1.65, 2.0)),
        0.8,
    );
    d = join(
        d,
        rod(
            p,
            KNEE,
            KNEE.lerp(ANKLE, 0.35) + vec3(-0.6, 0.0, 0.0),
            1.55,
            1.75,
        ),
        0.9,
    );
    d = join(d, rod(p, KNEE.lerp(ANKLE, 0.3), ANKLE, 1.5, 1.05), 0.9);
    let own = vec3(p.x, if right { -p.y } else { p.y }, p.z);
    // Trousers hang around the shin.
    let wide = 0.5 + 0.95 * step(19.5, 11.0, p.z) + 0.35 * step(24.0, 31.0, p.z);
    let on = step(0.0, 0.25, trousers(own));
    if !fine {
        return d - on * wide;
    }
    d += clothes(own, -1.0, 0.0) - on * (wide - 0.45);
    d + (rough(own * 1.3) - 0.5) * 0.25 * (1.0 - on)
}

fn foot(p: Vec3, fine: bool) -> f32 {
    let heel = vec3(-2.6, 4.9, 1.5);
    let mut d = rod(p, ANKLE + vec3(0.0, 0.0, 2.0), ANKLE, 1.2, 1.35);
    d = join(d, rod(p, ANKLE, heel, 1.3, 1.45), 0.8);
    d = join(
        d,
        rod(
            p,
            ANKLE + vec3(0.6, 0.0, -0.8),
            BALL + vec3(0.0, 0.0, 0.2),
            1.45,
            1.35,
        ),
        1.0,
    );
    d = join(d, rod(p, heel, BALL, 1.35, 1.3), 0.8);
    d = join(
        d,
        rod(
            p,
            BALL + vec3(0.0, -1.2, -0.1),
            BALL + vec3(-0.2, 1.3, -0.3),
            1.2,
            1.0,
        ),
        0.6,
    );
    let front = BALL + vec3(2.6, 0.2, -0.3);
    if !fine {
        d = join(
            d,
            rod(
                p,
                front + vec3(0.2, -1.4, 0.0),
                front + vec3(-0.9, 1.5, -0.1),
                0.95,
                0.75,
            ),
            0.8,
        );
        return d.max(-p.z);
    }
    for toe in 0..5 {
        let y = toe as f32 / 4.0;
        let end = front + vec3(0.6 - 1.7 * y * y, -1.6 + 3.2 * y, -0.05);
        let thick = 0.78 - 0.3 * y.sqrt();
        d = join(
            d,
            rod(
                p,
                BALL + vec3(0.4, -1.2 + 2.4 * y, 0.0),
                end,
                thick + 0.1,
                thick,
            ),
            0.25,
        );
    }
    (d - (rough(p * 1.6) - 0.5) * 0.2).max(-p.z)
}

/// The palm. The hand hangs from the wrist to the knuckles.
fn hand(p: Vec3, fine: bool) -> f32 {
    let mut d = f32::MAX;
    for n in 0..4 {
        let k = finger(n)[0];
        d = join(d, rod(p, WRIST + (k - KNUCKLES) * 0.35, k, 0.95, 0.72), 0.7);
    }
    d = join(d, rod(p, WRIST, finger(4)[0], 0.9, 0.7), 0.7);
    if fine {
        d -= (rough(p * 1.7) - 0.5) * 0.25;
    }
    d
}

/// The joints of a finger, from the knuckle to the root of the claw and its tip. 4 is the thumb.
pub fn finger(n: usize) -> [Vec3; 4] {
    let out = (KNUCKLES - WRIST).normalize();
    // Across the hand to the thumb, and to the side of the palm.
    let across = (Vec3::X - out * out.x).normalize();
    let palm = out.cross(across);
    let (at, way) = if n == 4 {
        (
            WRIST + out * 1.6 + across * 1.5 + palm * 0.3,
            (out * 0.7 + across * 0.75 + palm * 0.35).normalize(),
        )
    } else {
        let y = 1.5 - n as f32;
        (
            WRIST + out * (4.2 - 0.25 * (y - 0.5) * (y - 0.5)) + across * y * 0.98,
            (out + across * y * 0.13).normalize(),
        )
    };
    let long = [2.5, 2.8, 2.6, 2.1, 1.9][n];
    let middle = at + way * long;
    let end = middle + (way + palm * 0.35).normalize() * long * 0.85;
    [at, middle, end, end + (way + palm * 0.75).normalize() * 4.0]
}

/// One finger stretched along X: 0 is the knuckle, 1 the joint, 2 the root of the claw, 3 its tip.
fn stretched(p: Vec3, fine: bool) -> f32 {
    let mut d = rod(p, Vec3::ZERO, Vec3::X, 0.62, 0.55);
    d = join(d, rod(p, Vec3::X, vec3(2.0, 0.0, 0.0), 0.56, 0.48), 0.1);
    if fine {
        d -= 0.1 * step(0.3, 0.0, (p.x - 1.0).abs());
    }
    d.min(rod(p, vec3(1.9, 0.0, 0.0), vec3(3.0, 0.0, 0.0), 0.42, 0.02))
}

/// How far `p` is from the part's surface: below 0 inside. With `fine` the ribs, folds, teeth and
/// wounds that are too small for the triangles.
pub fn far(part: Part, p: Vec3, fine: bool) -> f32 {
    let mirrored = side(p);
    let right = p.y < 0.0;
    match part {
        Part::Body => body(p, fine),
        Part::Head => head(p, fine),
        Part::Arm => arm(mirrored, fine, right),
        Part::Leg => leg(mirrored, fine, right),
        Part::Foot => foot(mirrored, fine),
        Part::Hand => hand(mirrored, fine),
        Part::Finger => stretched(p, fine),
    }
}

/// All parts together, softly joined, for the light in the corners between them.
pub fn whole(p: Vec3) -> f32 {
    let mut d = far(Part::Body, p, false);
    for part in [Part::Head, Part::Arm, Part::Leg] {
        d = join(d, far(part, p, false), 1.6);
    }
    d.min(far(Part::Foot, p, false))
        .min(far(Part::Hand, p, false))
}

pub fn normal(p: Vec3, wide: f32, far: impl Fn(Vec3) -> f32) -> Vec3 {
    let along = |axis: Vec3| far(p + axis * wide) - far(p - axis * wide);
    vec3(along(Vec3::X), along(Vec3::Y), along(Vec3::Z)).normalize_or(Vec3::Z)
}

// ---- Colours -----------------------------------------------------------------------------------

const BLOOD: Rgb = vec3(70.0, 16.0, 11.0);
const OLD_BLOOD: Rgb = vec3(46.0, 21.0, 14.0);
const BONE: Rgb = vec3(188.0, 176.0, 138.0);

/// Dead skin with its spots and veins.
pub fn skin(p: Vec3) -> Rgb {
    let green = vec3(106.0, 112.0, 84.0);
    let pale = vec3(142.0, 138.0, 108.0);
    let dead = vec3(68.0, 70.0, 60.0);
    let purple = vec3(100.0, 76.0, 82.0);
    let mut c = green.lerp(pale, step(0.4, 0.7, rough(p * 0.32)));
    c = c.lerp(dead, step(0.5, 0.75, rough(p * 0.5 + 40.0)) * 0.7);
    c = c.lerp(purple, step(0.55, 0.78, rough(p * 0.27 + 90.0)) * 0.75);
    let vein = lines(p * 0.42, 26.0) * step(0.35, 0.6, noise(p * 0.21 + 12.0));
    c = c.lerp(vec3(62.0, 72.0, 74.0), vein * 0.5);
    c *= 0.86 + 0.28 * noise(p * 5.0);
    let sore = step(
        0.62,
        0.86,
        noise(p * 0.8 + 5.0) * 0.8 + rough(p * 2.0) * 0.25,
    );
    c = c.lerp(vec3(92.0, 42.0, 34.0), sore * 0.6);
    let dirt = step(0.48, 0.72, rough(p * 0.45 + 66.0));
    // Light enough to be seen in the shade.
    c.lerp(vec3(52.0, 44.0, 32.0), dirt * 0.55) * 1.18
}

fn flannel(p: Vec3) -> Rgb {
    let around = if p.y.abs() > 8.0 {
        p.x * 0.5 + p.z * 0.35
    } else {
        p.y.atan2(p.x) * 5.6
    };
    let height = if p.y.abs() > 8.0 {
        p.y * 0.8 - p.z * 0.6
    } else {
        p.z
    };
    let slack = (noise(p * 0.4) - 0.5) * 0.9;
    let band = |x: f32| {
        let x = ((x + slack) / 3.3).rem_euclid(1.0);
        (
            step(0.02, 0.06, x) * step(0.50, 0.46, x),
            step(0.03, 0.0, (x - 0.76).abs()),
        )
    };
    let (a, b) = (band(around), band(height));
    let mut c = vec3(150.0, 41.0, 33.0);
    c *= 1.0 - 0.36 * a.0;
    c *= 1.0 - 0.36 * b.0;
    c = c.lerp(vec3(172.0, 142.0, 98.0), (a.1 + b.1).min(1.0) * 0.5);
    // Threads, fading and dirt.
    c *= 0.9 + 0.2 * noise(p * 7.0);
    let gray = Vec3::splat(c.element_sum() / 3.0);
    c = c.lerp(
        gray * vec3(1.04, 1.0, 0.92),
        0.25 + 0.3 * rough(p * 0.4 + 11.0),
    );
    c.lerp(
        vec3(58.0, 48.0, 36.0),
        step(0.45, 0.75, rough(p * 0.35 + 3.0)) * 0.6,
    )
}

fn denim(p: Vec3) -> Rgb {
    let mut c = vec3(60.0, 67.0, 80.0);
    let worn = step(5.5, 1.0, (p.z - 21.5).abs()) * step(0.5, 3.0, p.x);
    c = c.lerp(
        vec3(120.0, 124.0, 126.0),
        worn * 0.45 + 0.25 * rough(p * vec3(1.0, 1.0, 0.3)),
    );
    c *= 0.84 + 0.3 * noise(p * vec3(9.0, 9.0, 3.0));
    // The seam at the side.
    let seam =
        step(0.35, 0.1, (p.x + 0.2).abs()) * step(6.5, 7.5, p.y.abs()) * step(26.0, 30.0, p.z);
    c *= 1.0 - 0.3 * seam;
    let dirt = step(0.38, 0.66, rough(p * 0.3 + 23.0)) * 0.75 + step(24.0, 8.0, p.z) * 0.5;
    c.lerp(vec3(56.0, 46.0, 33.0), dirt.min(0.88)) * 1.15
}

/// Blood that ran down from the wounds and from the mouth.
fn stains(p: Vec3) -> f32 {
    let run = |at: Vec3, wide: f32, long: f32| {
        let below = at.z - p.z;
        let streak = noise(vec3(p.x * 1.3, p.y * 1.3, 2.0 + at.y)) * long;
        step(
            wide,
            wide * 0.3,
            vec3(p.x - at.x, p.y - at.y, 0.0).length() + (rough(p) - 0.5) * 2.0,
        ) * step(streak, streak * 0.55, below)
            * step(-2.0, 0.3, below)
    };
    let mut much = run(vec3(5.2, 3.8, 45.0), 4.6, 15.0);
    much = much.max(run(vec3(9.0, 0.0, 61.0), 4.4, 14.0) * 0.95);
    much.max(step(0.66, 0.74, rough(p * 0.6 + 70.0)) * 0.7)
}

/// The colour of the skin or cloth at a point of the surface.
pub fn colour(part: Part, p: Vec3) -> Rgb {
    let bloody = |c: Rgb, much: f32| {
        let blood = OLD_BLOOD.lerp(BLOOD, noise(p * 0.9));
        c.lerp(
            blood,
            (much * (0.7 + 0.4 * rough(p * 2.2))).clamp(0.0, 0.92),
        )
    };
    // Flesh, dark in the depth, with a torn dark rim.
    let flesh = |c: Rgb, open: f32| {
        let meat = vec3(118.0, 26.0, 20.0).lerp(vec3(52.0, 10.0, 10.0), rough(p * 1.7));
        let rim = c.lerp(vec3(58.0, 24.0, 22.0), step(-0.3, -0.02, open) * 0.8);
        rim.lerp(meat, step(-0.02, 0.1, open))
    };
    let edge = |c: Rgb, on: f32| c * (0.55 + 0.45 * step(0.05, 0.7, on));
    match part {
        Part::Body => {
            let mut c = flesh(skin(p), flank(p));
            if flank(p) > 0.05 {
                let rib = step(0.55, 0.8, ribs(p));
                c = c.lerp(BONE * (0.75 + 0.4 * noise(p * 2.5)), rib * 0.9);
            }
            c = bloody(c, stains(p) * 0.8);
            let trousers = trousers(p);
            if trousers > 0.0 {
                c = edge(denim(p), trousers);
            }
            let shirt = shirt(p);
            if shirt > 0.0 {
                c = bloody(edge(flannel(p), shirt), stains(p));
            }
            c
        }
        Part::Head => face(p, bloody, flesh),
        Part::Arm => {
            let mut c = skin(p);
            if p.y > 0.0 {
                c = bloody(flesh(c, bite(p)), step(-0.9, 0.0, bite(p)) * 0.6);
            } else if sleeve(p) > 0.0 {
                c = edge(flannel(p), sleeve(p));
            }
            // Dirty and bloody towards the hands.
            bloody(
                c,
                step(44.0, 37.0, p.z) * step(0.35, 0.65, rough(p * 0.8)) * 0.8,
            )
        }
        Part::Leg => {
            let on = trousers(p);
            if on > 0.0 {
                return bloody(edge(denim(p), on), stains(p) * step(20.0, 34.0, p.z) * 0.8);
            }
            let knee = spot(p, vec3(3.4, -4.7, 21.4), vec3(2.0, 1.4, 1.7), 1.0);
            bloody(flesh(skin(p) * 0.92, knee), step(-1.0, 0.0, knee) * 0.5)
        }
        Part::Foot => {
            let c = skin(p) * 0.85;
            let mut c = c.lerp(vec3(54.0, 44.0, 34.0), 0.25 + 0.6 * step(3.4, 0.6, p.z));
            if p.x > 6.7 && p.z > 1.1 {
                c = c.lerp(vec3(40.0, 34.0, 24.0), 0.7);
            }
            c
        }
        Part::Hand => bloody(skin(p) * 0.9, step(0.45, 0.7, rough(p * 0.9)) * 0.8),
        Part::Finger => {
            let own = vec3(p.x * 2.0, p.y, p.z);
            if p.x > 1.97 {
                let c = vec3(66.0, 54.0, 38.0).lerp(vec3(30.0, 25.0, 19.0), step(2.1, 2.6, p.x));
                return bloody(
                    c * (0.8 + 0.4 * noise(own * 4.0)),
                    step(2.4, 2.0, p.x) * 0.5,
                );
            }
            let c = skin(own + 60.0) * (1.0 - 0.3 * step(0.2, 0.05, (p.x - 1.0).abs()));
            bloody(c * 0.9, step(0.8, 2.0, p.x) * 0.75)
        }
    }
}

fn face(p: Vec3, bloody: impl Fn(Rgb, f32) -> Rgb, flesh: impl Fn(Rgb, f32) -> Rgb) -> Rgb {
    let q = p - HEAD;
    let s = side(q);
    let mut c = skin(p) * 1.05;
    // Thin rests of hair, in strands from the crown down.
    let around = q.y.atan2(q.x + 0.4);
    let strand = noise(vec3(around * 7.0, q.z * 0.35, 3.0)) * 0.55
        + noise(vec3(around * 19.0, q.z * 0.5, 8.0)) * 0.45;
    let hair = step(0.0, 1.6, q.z - 0.6 - 0.95 * (q.x - 0.6).max(-3.4)) * step(0.48, 0.57, strand);
    c = c.lerp(vec3(36.0, 31.0, 25.0), hair * 0.85);
    c = flesh(c, gash(p));
    if gash(p) > 0.35 {
        c = c.lerp(BONE, 0.7);
    }
    // Dark round the eyes.
    let eye = vec3(3.8, 1.38, -0.2);
    c = c.lerp(
        vec3(40.0, 28.0, 28.0),
        step(2.2, 0.8, ((s - eye) * vec3(0.5, 1.0, 1.15)).length()) * 0.85,
    );
    let ball = s - vec3(2.85, 1.34, -0.25);
    if ball.length() < 0.72 && q.x > 2.8 {
        // Milky eyes under heavy lids.
        let milk =
            vec3(206.0, 208.0, 172.0).lerp(vec3(150.0, 90.0, 66.0), lines(p * 2.4, 12.0) * 0.3);
        let pupil = step(0.3, 0.16, vec3(0.0, ball.y, ball.z + 0.06).length());
        let eye = milk.lerp(vec3(120.0, 126.0, 112.0), pupil * 0.7);
        let lid = ball.z - 0.12 - 0.22 * ball.y;
        c = eye.lerp(
            vec3(58.0, 46.0, 42.0),
            step(-0.05, 0.05, lid).max(step(-0.32, -0.42, ball.z)),
        );
    }
    // The mouth and the raw skin around it.
    c = bloody(c, step(1.3, 0.1, mouth(q)) * step(-1.5, 1.0, q.x) * 0.95);
    // The throat is so deep that a ray may end in it without meeting anything.
    let throat = q.x.abs() < 0.8 && q.y.abs() < 0.5 && (q.z + 5.0).abs() < 1.7;
    if (mouth(q) < 0.12 && q.x > -1.4) || throat {
        c = vec3(96.0, 26.0, 24.0).lerp(vec3(16.0, 5.0, 5.0), step(3.6, 1.4, q.x));
    }
    if gums(q) < 0.0 {
        c = vec3(44.0, 12.0, 11.0);
    }
    if teeth(q) < 0.09 {
        let yellow = vec3(190.0, 172.0, 112.0) * (0.8 + 0.3 * noise(p * 3.0));
        let root = step(0.55, 0.0, (q.z + 3.1).abs().min((q.z + 7.2).abs()));
        c = yellow.lerp(vec3(84.0, 40.0, 28.0), root * 0.8);
    }
    // The chin drips.
    let drip = step(-6.8, -7.6, q.z) * step(0.4, 0.62, noise(vec3(q.y * 1.6, 4.0, q.z * 0.2)));
    let c = bloody(c, drip * step(1.0, 3.0, q.x) * 0.85);
    c * (1.0 - 0.25 * step(-6.0, -9.0, q.z))
}
