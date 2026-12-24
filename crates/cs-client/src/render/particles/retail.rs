//! The original engine's particles: coloured dots and the streaks it calls tracers.
//!
//! Both come from one pool of [`POOL_SIZE`]; when it is empty nothing more is spawned. A frame
//! drops what has died, draws what is left, and only then moves it, so a particle is seen once
//! exactly where it was made (build 10210, `hw.dll` `0x101ebd80` and `0x101ef930`).

use cs_clientcore::tempents::{FxRandom, ParticleEffect, goldsrc_palette_rgb};
use glam::Vec3;

use super::TracerParams;
use crate::render::fx_renderer::{FxBeam, FxPoint, FxTex};

/// Dots and streaks alive at once.
pub const POOL_SIZE: usize = 2048;

/// Palette indices a particle steps through while it burns.
const RAMP_EXPLODE: [u8; 8] = [111, 109, 107, 105, 103, 101, 99, 97];
const RAMP_EXPLODE2: [u8; 8] = [111, 110, 109, 108, 107, 106, 104, 102];
const RAMP_FIRE: [u8; 6] = [109, 107, 6, 5, 4, 3];
const RAMP_SPARK: [u8; 9] = [254, 253, 252, 111, 110, 109, 108, 103, 96];

/// The streak colours a message or a spawner picks by number; number 4 is the tracer cvars.
const STREAK_COLORS: [[u8; 3]; 13] = [
    [255, 255, 255],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [0, 0, 0],
    [255, 167, 17],
    [255, 130, 90],
    [55, 60, 144],
    [255, 130, 90],
    [255, 140, 90],
    [200, 130, 90],
    [255, 120, 70],
    [0, 0, 128],
];
/// The number of the colour made from `tracerred`, `tracergreen`, `tracerblue`, `traceralpha`.
const TRACER_COLOR: u8 = 4;
/// The orange of ricochet streaks.
const SPARK_COLOR: u8 = 5;

/// Side of a dot's triangle before the distance scale. The dot fills the corner of it.
pub const DOT_SIZE: f32 = 1.5;

/// How a dot moves and changes colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotKind {
    Static,
    Gravity,
    /// Falls at a constant speed set each frame, whatever speed it was given.
    SlowGravity,
    Fire,
    Explode,
    Explode2,
    /// A flickering spark in the half that is not drawn.
    BlobHidden,
    /// The same spark in the half that is.
    Blob,
    VoxGravity,
    VoxSlowGravity,
}

/// How a streak moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreakKind {
    Static,
    Gravity,
    SlowGravity,
}

impl StreakKind {
    fn half_width(self) -> f32 {
        match self {
            Self::Static => 1.5,
            Self::Gravity => 0.5,
            Self::SlowGravity => 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub color: u8,
    pub ramp: f32,
    pub die: f64,
    pub kind: DotKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Streak {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub color: u8,
    /// Brightness, 0 to 255.
    pub alpha: i32,
    /// Seconds of travel the streak shows are a tenth of this.
    pub length: f32,
    pub die: f64,
    pub kind: StreakKind,
}

impl Streak {
    /// The streak runs from its origin this far along its velocity, less in its last 0.1 s.
    fn reach(&self, now: f64) -> f32 {
        if self.die - 0.1 <= now {
            ((self.die - now) * f64::from(self.length)) as f32
        } else {
            self.length * 0.1
        }
    }
}

/// What one frame of the particles needs to know.
#[derive(Debug, Clone, Copy)]
pub struct ParticleFrame<'a> {
    pub now: f64,
    /// Client time since the last frame.
    pub dt: f32,
    /// `sv_gravity`.
    pub gravity: f32,
    pub tracer: &'a TracerParams,
}

#[derive(Debug, Clone, Default)]
pub struct RetailParticles {
    pub dots: Vec<Dot>,
    pub streaks: Vec<Streak>,
    /// For each dot of a bright field where it sits on the ball and how fast its yaw and its pitch
    /// turn, in radians a second. Made with the first field.
    field: Vec<(Vec3, [f32; 2])>,
    /// The game's palette, for [`nearest_color`].
    pub palette: Vec<[u8; 3]>,
}

/// Every side of a box as four of its corners (`hw.dll` `0x1031be18`): bit 0 takes x of the first
/// point, bit 1 y and bit 2 z.
const BOX_SIDES: [[usize; 4]; 6] = [
    [0, 4, 6, 2],
    [0, 1, 5, 4],
    [0, 2, 3, 1],
    [7, 5, 1, 3],
    [7, 3, 2, 6],
    [7, 6, 4, 5],
];

/// The first colour of the palette that comes nearest (`hw.dll` `0x101ee260`).
fn nearest_color(palette: &[[u8; 3]], color: [u8; 3]) -> u8 {
    let mut best = (999_999.0, 0);
    for index in 0..=255u8 {
        let entry = palette.get(usize::from(index)).copied();
        let entry = entry.unwrap_or_else(|| goldsrc_palette_rgb(index));
        let [r, g, b] = [0, 1, 2].map(|i| f32::from(color[i]) - f32::from(entry[i]));
        let far = r * 0.3 * r + g * 0.5 * g + b * 0.2 * b;
        if far < best.0 {
            best = (far, index);
        }
    }
    best.1
}

/// The directions of the dots of a bright field (`hw.dll` `0x1031e3d0`): the corners of an
/// icosahedron whose edges are cut in four, pushed out to the ball around it.
fn ball_directions() -> Vec<Vec3> {
    let long = (1.0 + 5.0f32.sqrt()) / 2.0;
    let mut corners = Vec::with_capacity(12);
    for (a, b) in [(1.0, long), (-1.0, long), (1.0, -long), (-1.0, -long)] {
        corners.extend([
            Vec3::new(a, 0.0, b),
            Vec3::new(0.0, b, a),
            Vec3::new(b, a, 0.0),
        ]);
    }
    let joined = |a: Vec3, b: Vec3| (a.distance(b) - 2.0).abs() < 1e-3;
    let mut out: Vec<Vec3> = Vec::with_capacity(162);
    for (i, &a) in corners.iter().enumerate() {
        for (j, &b) in corners.iter().enumerate().skip(i + 1) {
            for &c in &corners[j + 1..] {
                if !(joined(a, b) && joined(b, c) && joined(c, a)) {
                    continue;
                }
                for u in 0..=4u8 {
                    for v in 0..=4 - u {
                        let w = 4 - u - v;
                        let p = a * f32::from(u) + b * f32::from(v) + c * f32::from(w);
                        let p = p.normalize();
                        if out.iter().all(|q| q.distance(p) > 1e-3) {
                            out.push(p);
                        }
                    }
                }
            }
        }
    }
    out
}

/// `v` with each axis moved by its own random amount, x first.
fn jitter(rng: &mut FxRandom, v: Vec3, half: f32) -> Vec3 {
    let x = rng.float(-half, half);
    let y = rng.float(-half, half);
    let z = rng.float(-half, half);
    v + Vec3::new(x, y, z)
}

fn palette_step(base: u8, rng: &mut FxRandom, last: i32) -> u8 {
    base.wrapping_add(rng.long(0, last) as u8)
}

impl RetailParticles {
    pub fn clear(&mut self) {
        self.dots.clear();
        self.streaks.clear();
    }

    pub fn len(&self) -> usize {
        self.dots.len() + self.streaks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dots.is_empty() && self.streaks.is_empty()
    }

    /// `false` when the pool is empty; the spawners stop there.
    fn dot(&mut self, dot: Dot) -> bool {
        let room = self.len() < POOL_SIZE;
        if room {
            self.dots.push(dot);
        }
        room
    }

    fn streak(&mut self, streak: Streak) -> bool {
        let room = self.len() < POOL_SIZE;
        if room {
            self.streaks.push(streak);
        }
        room
    }

    /// `eye` is where the last frame was seen from.
    pub fn spawn(
        &mut self,
        now: f64,
        effect: &ParticleEffect,
        eye: Vec3,
        tracer: &TracerParams,
        rng: &mut FxRandom,
    ) {
        match *effect {
            ParticleEffect::Gunshot { position, count } => {
                self.run_particle_effect(now, position, Vec3::ZERO, 0, u32::from(count), rng);
            }
            ParticleEffect::SvcParticle {
                origin,
                direction,
                count,
                color,
            } => self.run_particle_effect(now, origin, direction, color, count, rng),
            ParticleEffect::Flicker { position } => self.flicker(now, position, rng),
            ParticleEffect::BrightField { position } => self.bright_field(now, position, rng),
            ParticleEffect::Explosion2 {
                position,
                color,
                count,
            } => self.explosion2(now, position, color, count, rng),
            ParticleEffect::BloodStream {
                origin,
                direction,
                color,
                count,
            } => self.blood_stream(now, origin, direction, color, i32::from(count), rng),
            ParticleEffect::Blood {
                origin,
                direction,
                color,
                speed,
            } => self.blood(now, origin, direction, color, i32::from(speed), rng),
            ParticleEffect::StreakSplash {
                start,
                direction,
                color,
                count,
                speed,
                random_velocity,
            } => {
                let base = direction * speed;
                let spread = f32::from(random_velocity);
                for _ in 0..count {
                    let die = now + f64::from(rng.float(0.1, 0.5));
                    let velocity = jitter(rng, base, spread);
                    if !self.streak(Streak {
                        origin: start,
                        velocity,
                        color,
                        alpha: 255,
                        length: 1.0,
                        die,
                        kind: StreakKind::Gravity,
                    }) {
                        break;
                    }
                }
            }
            ParticleEffect::BulletImpact { position } => {
                self.bullet_impact(now, position, eye, rng);
            }
            ParticleEffect::Sparks { position } => self.sparks(now, position, 8, 200.0, rng),
            ParticleEffect::TarExplosion { position } => self.tar_explosion(now, position, rng),
            ParticleEffect::LavaSplash { position } => self.lava_splash(now, position, rng),
            ParticleEffect::Teleport { position } => self.teleport_splash(now, position, rng),
            ParticleEffect::Implosion {
                position,
                radius,
                count,
                life,
            } => self.implosion(now, position, radius, count, life, tracer, rng),
            ParticleEffect::LargeFunnel { position, flags } => {
                self.large_funnel(now, position, flags != 0, rng);
            }
            ParticleEffect::ParticleBurst {
                position,
                radius,
                color,
                duration,
            } => self.burst(now, position, f32::from(radius), color, duration, rng),
            ParticleEffect::UserTracer {
                origin,
                velocity,
                life,
                color,
                length,
            } => {
                if usize::from(color) < STREAK_COLORS.len() {
                    self.streak(Streak {
                        origin,
                        velocity,
                        color,
                        alpha: 255,
                        length: f32::from(length) / 10.0,
                        die: now + f64::from(life),
                        kind: StreakKind::Static,
                    });
                }
            }
            ParticleEffect::ShowLine { start, end } => {
                let step = (end - start).normalize_or_zero() * 5.0;
                let mut left = (end - start).length();
                let mut origin = start;
                while left > 0.0 {
                    left -= 5.0;
                    if !self.dot(Dot {
                        origin,
                        velocity: Vec3::ZERO,
                        color: 75,
                        ramp: 0.0,
                        die: now + 30.0,
                        kind: DotKind::Static,
                    }) {
                        break;
                    }
                    origin += step;
                }
            }
            ParticleEffect::SmokeTrail { start, end } => self.smoke_trail(now, start, end, rng),
            ParticleEffect::Line {
                start,
                end,
                life,
                color,
            } => {
                let color = nearest_color(&self.palette, color);
                self.dotted_line(start, end, color, now + f64::from(life));
            }
            ParticleEffect::Box {
                min,
                max,
                life,
                color,
            } => {
                let color = nearest_color(&self.palette, color);
                let corner = |i: usize| {
                    Vec3::new(
                        if i & 1 != 0 { min.x } else { max.x },
                        if i & 2 != 0 { min.y } else { max.y },
                        if i & 4 != 0 { min.z } else { max.z },
                    )
                };
                for [a, b, c, d] in BOX_SIDES {
                    for (from, to) in [(b, a), (a, d), (d, c), (c, b)] {
                        self.dotted_line(corner(from), corner(to), color, now + f64::from(life));
                    }
                }
            }
        }
    }

    /// A grain every two units (`R_ParticleLine`, `hw.dll` `0x101e1db0`).
    fn dotted_line(&mut self, start: Vec3, end: Vec3, color: u8, die: f64) {
        let length = (end - start).length();
        let way = (end - start).normalize_or_zero();
        let mut at = 0.0;
        while at <= length {
            if !self.dot(Dot {
                origin: start + way * at,
                velocity: Vec3::ZERO,
                color,
                ramp: 0.0,
                die,
                kind: DotKind::Static,
            }) {
                break;
            }
            at += 2.0;
        }
    }

    fn run_particle_effect(
        &mut self,
        now: f64,
        origin: Vec3,
        direction: Vec3,
        color: u8,
        count: u32,
        rng: &mut FxRandom,
    ) {
        for i in 0..count {
            let dot = if count == 1024 {
                let ramp = rng.long(0, 3) as f32;
                let (x, vx) = (rng.float(-16.0, 16.0), rng.float(-256.0, 256.0));
                let (y, vy) = (rng.float(-16.0, 16.0), rng.float(-256.0, 256.0));
                let (z, vz) = (rng.float(-16.0, 16.0), rng.float(-256.0, 256.0));
                Dot {
                    origin: origin + Vec3::new(x, y, z),
                    velocity: Vec3::new(vx, vy, vz),
                    color: RAMP_EXPLODE[0],
                    ramp,
                    die: now + 5.0,
                    kind: if i & 1 == 1 {
                        DotKind::Explode
                    } else {
                        DotKind::Explode2
                    },
                }
            } else {
                let die = now + f64::from(rng.float(0.0, 0.4));
                Dot {
                    color: palette_step(color & !7, rng, 7),
                    origin: jitter(rng, origin, 8.0),
                    velocity: direction * 15.0,
                    ramp: 0.0,
                    die,
                    kind: DotKind::SlowGravity,
                }
            };
            if !self.dot(dot) {
                break;
            }
        }
    }

    fn flicker(&mut self, now: f64, origin: Vec3, rng: &mut FxRandom) {
        for _ in 0..15 {
            let side = jitter(rng, Vec3::ZERO, 32.0);
            // The upward speed is thrown twice, the first is lost.
            let z = rng.float(80.0, 143.0);
            if !self.dot(Dot {
                origin,
                velocity: side.truncate().extend(z),
                color: 254,
                ramp: 0.0,
                die: now + 2.0,
                kind: DotKind::Blob,
            }) {
                break;
            }
        }
    }

    /// `R_EntityParticles` (`hw.dll` `0x101ed720`): dots on a ball of 64 units, each circling
    /// 16 units around its place, made anew for every picture.
    fn bright_field(&mut self, now: f64, origin: Vec3, rng: &mut FxRandom) {
        if self.field.is_empty() {
            self.field = ball_directions()
                .into_iter()
                .map(|direction| {
                    let turn = [rng.float(0.0, 2.55), rng.float(0.0, 2.55)];
                    // A third number is thrown and never used.
                    rng.float(0.0, 2.55);
                    (direction, turn)
                })
                .collect();
        }
        for i in 0..self.field.len() {
            let (direction, turn) = self.field[i];
            let [(sy, cy), (sp, cp)] = turn.map(|t| (f64::from(t) * now).sin_cos());
            let around = Vec3::new((cp * cy) as f32, (cp * sy) as f32, -sp as f32);
            if !self.dot(Dot {
                origin: origin + direction * 64.0 + around * 16.0,
                velocity: Vec3::ZERO,
                color: 111,
                ramp: 0.0,
                die: now + 0.01,
                kind: DotKind::Explode,
            }) {
                break;
            }
        }
    }

    fn explosion2(&mut self, now: f64, origin: Vec3, color: u8, count: u8, rng: &mut FxRandom) {
        let count = i32::from(count.max(1));
        for i in 0..512 {
            let (org, velocity) = Self::cube_burst(origin, rng);
            if !self.dot(Dot {
                origin: org,
                velocity,
                color: color.wrapping_add((i % count) as u8),
                ramp: 0.0,
                die: now + 0.3,
                kind: DotKind::BlobHidden,
            }) {
                break;
            }
        }
    }

    /// A start within 16 units and a speed within 256 units a second, axis by axis.
    fn cube_burst(origin: Vec3, rng: &mut FxRandom) -> (Vec3, Vec3) {
        let mut org = origin;
        let mut velocity = Vec3::ZERO;
        for axis in 0..3 {
            org[axis] += rng.float(-16.0, 16.0);
            velocity[axis] = rng.float(-256.0, 256.0);
        }
        (org, velocity)
    }

    fn tar_explosion(&mut self, now: f64, origin: Vec3, rng: &mut FxRandom) {
        for i in 0..1024 {
            let die = now + f64::from(rng.float(1.0, 1.4));
            let (kind, color) = if i & 1 == 1 {
                (DotKind::BlobHidden, rng.long(66, 71))
            } else {
                (DotKind::Blob, rng.long(150, 155))
            };
            let (org, velocity) = Self::cube_burst(origin, rng);
            if !self.dot(Dot {
                origin: org,
                velocity,
                color: color as u8,
                ramp: 0.0,
                die,
                kind,
            }) {
                break;
            }
        }
    }

    fn blood_stream(
        &mut self,
        now: f64,
        origin: Vec3,
        direction: Vec3,
        color: u8,
        speed: i32,
        rng: &mut FxRandom,
    ) {
        let dir = direction.normalize_or_zero();
        let mut arc = 0.05f32;
        let mut left = speed;
        for _ in 0..100 {
            let color = palette_step(color, rng, 9);
            if !self.dot(Dot {
                origin,
                velocity: (dir - Vec3::Z * arc) * left as f32,
                color,
                ramp: 0.0,
                die: now + 2.0,
                kind: DotKind::VoxGravity,
            }) {
                return;
            }
            arc -= 0.005;
            left = (f64::from(left) - 0.00001) as i32;
        }
        let mut arc = 0.075f32;
        for _ in 0..speed / 5 {
            let first = palette_step(color, rng, 9);
            let num = rng.float(0.0, 1.0);
            let scale = num * 1.7;
            let whole = (speed as f32 * num) as i32 as f32;
            let mut dot = Dot {
                origin,
                velocity: (dir - Vec3::Z * arc) * scale * whole,
                color: first,
                ramp: 0.0,
                die: now + 3.0,
                kind: DotKind::VoxSlowGravity,
            };
            if !self.dot(dot) {
                return;
            }
            arc -= 0.005;
            for _ in 0..2 {
                dot.color = palette_step(color, rng, 9);
                dot.origin = jitter(rng, origin, 1.0);
                dot.velocity = (dir - Vec3::Z * arc) * scale * whole;
                if !self.dot(dot) {
                    return;
                }
            }
        }
    }

    fn blood(
        &mut self,
        now: f64,
        origin: Vec3,
        direction: Vec3,
        color: u8,
        speed: i32,
        rng: &mut FxRandom,
    ) {
        let dir = direction.normalize_or_zero();
        let mut left = 3 * speed;
        for _ in 0..speed / 2 {
            let base = jitter(rng, origin, 3.0);
            let d = jitter(rng, dir, 0.06);
            for _ in 0..8 {
                let color = palette_step(color, rng, 9);
                let org = jitter(rng, base, 1.0);
                if !self.dot(Dot {
                    origin: org,
                    velocity: d * left as f32,
                    color,
                    ramp: 0.0,
                    die: now + 1.5,
                    kind: DotKind::VoxGravity,
                }) {
                    return;
                }
            }
            left -= speed;
        }
    }

    /// Streaks thrown in every direction at up to `spread` units a second on each axis.
    fn sparks(&mut self, now: f64, origin: Vec3, count: u32, spread: f32, rng: &mut FxRandom) {
        for _ in 0..count {
            let die = now + f64::from(rng.float(0.1, 0.5));
            let velocity = jitter(rng, Vec3::ZERO, spread);
            if !self.streak(Streak {
                origin,
                velocity,
                color: SPARK_COLOR,
                alpha: 255,
                length: 0.5,
                die,
                kind: StreakKind::Gravity,
            }) {
                break;
            }
        }
    }

    /// Fewer and darker grains the further away the hole is: none of it changes past 1000 units.
    fn bullet_impact(&mut self, now: f64, origin: Vec3, eye: Vec3, rng: &mut FxRandom) {
        let near = (1000.0 - (origin - eye).length().min(1000.0)) / 100.0;
        let quality = (near as i32).max(1);
        self.sparks(now, origin, 2, 200.0, rng);
        for _ in 0..4 * quality {
            let velocity = jitter(rng, Vec3::ZERO, 1.0);
            let speed = rng.float(50.0, 100.0);
            if !self.dot(Dot {
                origin,
                velocity: velocity * speed,
                color: (30 * quality / 100) as u8,
                ramp: 0.0,
                die: now + 0.5,
                kind: DotKind::Gravity,
            }) {
                break;
            }
        }
    }

    fn lava_splash(&mut self, now: f64, position: Vec3, rng: &mut FxRandom) {
        for row in (-128..128).step_by(8) {
            for column in (-128..128).step_by(8) {
                let die = now + f64::from(rng.float(2.0, 2.62));
                let color = rng.long(224, 231) as u8;
                let x = column as f32 + rng.float(0.0, 7.0);
                let y = row as f32 + rng.float(0.0, 7.0);
                let z = rng.float(0.0, 63.0);
                let speed = rng.float(50.0, 113.0);
                if !self.dot(Dot {
                    origin: position + Vec3::new(x, y, z),
                    velocity: Vec3::new(x, y, 256.0).normalize_or_zero() * speed,
                    color,
                    ramp: 0.0,
                    die,
                    kind: DotKind::SlowGravity,
                }) {
                    return;
                }
            }
        }
    }

    fn teleport_splash(&mut self, now: f64, position: Vec3, rng: &mut FxRandom) {
        for i in (-16..16).step_by(4) {
            for j in (-16..16).step_by(4) {
                for k in (-24..32).step_by(4) {
                    let die = now + f64::from(rng.float(0.2, 0.34));
                    let color = rng.long(7, 14) as u8;
                    let (i, j, k) = (i as f32, j as f32, k as f32);
                    let x = i + rng.float(0.0, 3.0);
                    let y = j + rng.float(0.0, 3.0);
                    let z = k + rng.float(0.0, 3.0);
                    let speed = rng.float(50.0, 113.0);
                    let dir = Vec3::new(j * 8.0, i * 8.0, k * 8.0).normalize_or_zero();
                    if !self.dot(Dot {
                        origin: position + Vec3::new(x, y, z),
                        velocity: dir * speed,
                        color,
                        ramp: 0.0,
                        die,
                        kind: DotKind::SlowGravity,
                    }) {
                        return;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn implosion(
        &mut self,
        now: f64,
        position: Vec3,
        radius: u8,
        count: u8,
        life: f32,
        tracer: &TracerParams,
        rng: &mut FxRandom,
    ) {
        let r = f32::from(radius) / 100.0;
        for _ in 0..count {
            let x = rng.float(-100.0, 100.0) * r;
            let y = rng.float(-100.0, 100.0) * r;
            let z = rng.float(0.0, 100.0) * r;
            let out = Vec3::new(x, y, z);
            self.streak(Streak {
                origin: position + out,
                velocity: out * (-1.0 / life),
                color: TRACER_COLOR,
                alpha: 255,
                length: tracer.length,
                die: now + f64::from(life),
                kind: StreakKind::Static,
            });
        }
    }

    fn large_funnel(&mut self, now: f64, position: Vec3, reverse: bool, rng: &mut FxRandom) {
        for x in (-256..=256).step_by(32) {
            for y in (-256..=256).step_by(32) {
                let height = rng.float(100.0, 800.0);
                let far = position + Vec3::new(x as f32, y as f32, height);
                let (from, to) = if reverse {
                    (position, far)
                } else {
                    (far, position)
                };
                let path = to - from;
                let speed = rng.float(64.0, 128.0) + (far.z * 0.125).max(64.0);
                if !self.dot(Dot {
                    origin: from,
                    velocity: path.normalize_or_zero() * speed,
                    color: 244,
                    ramp: 0.0,
                    die: now + f64::from(path.length() / speed),
                    kind: DotKind::Static,
                }) {
                    return;
                }
            }
        }
    }

    fn burst(
        &mut self,
        now: f64,
        position: Vec3,
        size: f32,
        color: u8,
        life: f32,
        rng: &mut FxRandom,
    ) {
        for _ in 0..32 * 32 {
            let color = palette_step(color, rng, 10);
            let to = jitter(rng, Vec3::ZERO, size);
            let die = now + f64::from(life + rng.float(-0.5, 0.5));
            if !self.dot(Dot {
                origin: position,
                velocity: to / life,
                color,
                ramp: 0.0,
                die,
                kind: DotKind::Static,
            }) {
                return;
            }
        }
    }

    /// The grey trail of a smoking piece: a dot every 3 units of the way it came.
    fn smoke_trail(&mut self, now: f64, start: Vec3, end: Vec3, rng: &mut FxRandom) {
        let step = (end - start).normalize_or_zero() * 3.0;
        let mut left = (end - start).length();
        let mut origin = start;
        while left > 0.0 {
            left -= 3.0;
            let ramp = rng.long(2, 5);
            if !self.dot(Dot {
                origin: jitter(rng, origin, 3.0),
                velocity: Vec3::ZERO,
                color: RAMP_FIRE[ramp as usize],
                ramp: ramp as f32,
                die: now + 2.0,
                kind: DotKind::Fire,
            }) {
                return;
            }
            origin += step;
        }
    }

    /// Drops the dead, draws the rest, then moves them.
    pub fn frame(
        &mut self,
        frame: ParticleFrame<'_>,
        rng: &mut FxRandom,
        palette: &dyn Fn(u8) -> [u8; 3],
        beams: &mut Vec<FxBeam>,
        points: &mut Vec<FxPoint>,
    ) {
        let ParticleFrame {
            now,
            dt,
            gravity,
            tracer,
        } = frame;
        self.streaks.retain(|s| now <= s.die);
        self.dots.retain(|d| now <= d.die);
        for s in &mut self.streaks {
            beams.push(streak_beam(s, now, tracer));
            move_streak(s, now, dt, gravity);
        }
        for d in &mut self.dots {
            if d.kind != DotKind::BlobHidden {
                let c = palette(d.color).map(|v| f32::from(v) / 255.0);
                points.push(FxPoint {
                    origin: d.origin,
                    size: DOT_SIZE,
                    color: [c[0], c[1], c[2], 1.0],
                    additive: false,
                    dot: true,
                });
            }
            move_dot(d, dt, gravity, rng);
        }
    }
}

/// The quad of a streak: black at the tail, its colour at the head.
pub fn streak_beam(s: &Streak, now: f64, tracer: &TracerParams) -> FxBeam {
    let rgb = if s.color == TRACER_COLOR {
        tracer
            .color
            .map(|c| f32::from((c * tracer.alpha * 255.0) as i32 as u8))
    } else {
        STREAK_COLORS[usize::from(s.color).min(STREAK_COLORS.len() - 1)].map(f32::from)
    };
    let a = s.alpha.clamp(0, 255) as f32 / 255.0;
    let head = rgb.map(|c| c / 255.0 * a);
    FxBeam {
        start: s.origin,
        end: s.origin + s.velocity * s.reach(now),
        width: s.kind.half_width() * 2.0,
        color: [0.0, 0.0, 0.0, 1.0],
        color_end: [head[0], head[1], head[2], 1.0],
        additive: true,
        tex: FxTex::Dot,
        frame: 0.0,
        v0: 0.0,
        v1: 1.0,
        entity: false,
        solid: false,
        shape: None,
        seen: [true; 2],
    }
}

pub fn move_streak(s: &mut Streak, now: f64, dt: f32, gravity: f32) {
    s.origin += s.velocity * dt;
    match s.kind {
        StreakKind::Static => {}
        StreakKind::Gravity => {
            let drag = (1.0 - dt * 0.9).max(0.0);
            s.velocity.x *= drag;
            s.velocity.y *= drag;
            s.velocity.z -= dt * gravity;
            s.alpha = (((s.die - now) * 2.0 * 255.0) as i32).min(255);
        }
        StreakKind::SlowGravity => s.velocity.z = dt * gravity * 0.05,
    }
}

fn move_dot(d: &mut Dot, dt: f32, gravity: f32, rng: &mut FxRandom) {
    d.origin += d.velocity * dt;
    let grav = dt * gravity * 0.05;
    // Steps the colour along a ramp; past its end the dot is over.
    let mut burn = |rate: f32, colors: &[u8]| {
        d.ramp += dt * rate;
        match colors.get(d.ramp as usize) {
            Some(&c) => d.color = c,
            None => d.die = -1.0,
        }
    };
    match d.kind {
        DotKind::Static => {}
        DotKind::Gravity => d.velocity.z -= grav * 20.0,
        DotKind::SlowGravity => d.velocity.z = grav,
        DotKind::Fire => {
            burn(5.0, &RAMP_FIRE);
            d.velocity.z += grav;
        }
        DotKind::Explode => {
            burn(10.0, &RAMP_EXPLODE);
            d.velocity += d.velocity * (dt * 4.0);
            d.velocity.z -= grav;
        }
        DotKind::Explode2 => {
            burn(15.0, &RAMP_EXPLODE2);
            d.velocity -= d.velocity * dt;
            d.velocity.z -= grav;
        }
        DotKind::BlobHidden | DotKind::Blob => {
            d.ramp += dt * 10.0;
            if d.ramp >= RAMP_SPARK.len() as f32 {
                d.ramp = 0.0;
            }
            d.color = RAMP_SPARK[d.ramp as usize];
            d.velocity.x -= d.velocity.x * 0.5 * dt;
            d.velocity.y -= d.velocity.y * 0.5 * dt;
            d.velocity.z -= grav * 5.0;
            d.kind = if rng.long(0, 3) != 0 {
                DotKind::BlobHidden
            } else {
                DotKind::Blob
            };
        }
        DotKind::VoxSlowGravity => d.velocity.z -= grav * 4.0,
        DotKind::VoxGravity => d.velocity.z -= grav * 8.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.01;
    const GRAVITY: f32 = 800.0;

    #[test]
    fn lines_and_boxes_are_rows_of_grains_in_the_nearest_colour_of_the_palette() {
        let mut rig = Rig::new();
        rig.particles.palette = vec![[0, 0, 0]; 256];
        rig.particles.palette[9] = [250, 40, 40];
        rig.spawn(
            ParticleEffect::Line {
                start: Vec3::ZERO,
                end: Vec3::X * 5.0,
                life: 0.8,
                color: [255, 48, 40],
            },
            Vec3::ZERO,
        );
        let at: Vec<f32> = rig.particles.dots.iter().map(|d| d.origin.x).collect();
        assert_eq!(at, [0.0, 2.0, 4.0]);
        let dot = rig.particles.dots[0];
        assert_eq!((dot.color, dot.kind), (9, DotKind::Static));
        assert!((dot.die - 1.8).abs() < 1e-6);

        // Every edge belongs to two sides and is drawn for both.
        let mut rig = Rig::new();
        rig.spawn(
            ParticleEffect::Box {
                min: Vec3::ZERO,
                max: Vec3::splat(4.0),
                life: 1.0,
                color: [0, 255, 255],
            },
            Vec3::ZERO,
        );
        assert_eq!(rig.particles.dots.len(), 24 * 3);
        for d in &rig.particles.dots {
            let on_edge = d.origin.to_array().map(|v| v == 0.0 || v == 4.0);
            assert!(on_edge.iter().filter(|&&e| e).count() >= 2, "{d:?}");
        }
    }

    struct Rig {
        particles: RetailParticles,
        rng: FxRandom,
        tracer: TracerParams,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                particles: RetailParticles::default(),
                rng: FxRandom::new(7),
                tracer: TracerParams::default(),
            }
        }

        fn spawn(&mut self, effect: ParticleEffect, eye: Vec3) {
            self.particles
                .spawn(1.0, &effect, eye, &self.tracer, &mut self.rng);
        }

        fn frame(&mut self, now: f64) -> (Vec<FxBeam>, Vec<FxPoint>) {
            let (mut beams, mut points) = (Vec::new(), Vec::new());
            let frame = ParticleFrame {
                now,
                dt: DT,
                gravity: GRAVITY,
                tracer: &self.tracer,
            };
            // The palette index comes back as the red of the point.
            self.particles.frame(
                frame,
                &mut self.rng,
                &|i| [i, 0, 0],
                &mut beams,
                &mut points,
            );
            (beams, points)
        }
    }

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} is not {b}");
    }

    fn near3(a: Vec3, b: Vec3) {
        assert!((a - b).abs().max_element() < 1e-4, "{a:?} is not {b:?}");
    }

    fn dot(kind: DotKind, velocity: Vec3, ramp: f32) -> Dot {
        Dot {
            origin: Vec3::ZERO,
            velocity,
            color: 200,
            ramp,
            die: 100.0,
            kind,
        }
    }

    #[test]
    fn a_bullet_throws_fewer_and_darker_grains_far_away() {
        // (distance, grains, palette index): quality = trunc((1000 - d) / 100), at least 1;
        // 4 grains each, index 30 * quality / 100.
        for (d, grains, color) in [
            (0.0, 40, 3),
            (99.0, 36, 2),
            (320.0, 24, 1),
            (450.0, 20, 1),
            (690.0, 12, 0),
            (950.0, 4, 0),
            (4000.0, 4, 0),
        ] {
            let mut rig = Rig::new();
            let position = Vec3::new(d, 0.0, 0.0);
            rig.spawn(ParticleEffect::BulletImpact { position }, Vec3::ZERO);
            assert_eq!(rig.particles.streaks.len(), 2);
            assert_eq!(rig.particles.dots.len(), grains, "at {d}");
            for g in &rig.particles.dots {
                assert_eq!((g.color, g.kind), (color, DotKind::Gravity));
                assert_eq!((g.origin, g.die), (position, 1.5));
                assert!(g.velocity.abs().max_element() <= 100.0);
            }
            for s in &rig.particles.streaks {
                assert_eq!((s.color, s.alpha, s.length), (SPARK_COLOR, 255, 0.5));
                assert!(s.velocity.abs().max_element() <= 200.0);
                assert!((1.1..=1.5).contains(&s.die), "{}", s.die);
            }
        }
    }

    #[test]
    fn a_particle_is_drawn_where_it_was_made_and_moves_after() {
        let mut rig = Rig::new();
        let v = Vec3::new(10.0, -20.0, 30.0);
        rig.particles.dots.push(dot(DotKind::Gravity, v, 0.0));
        let (_, points) = rig.frame(1.0);
        assert!(points[0].dot && !points[0].additive);
        near3(points[0].origin, Vec3::ZERO);
        near(points[0].color[0], 200.0 / 255.0);
        near(points[0].color[3], 1.0);
        // Moved with the speed it had; the fall of 8 units a second counts from the next frame.
        let (_, points) = rig.frame(1.01);
        near3(points[0].origin, Vec3::new(0.1, -0.2, 0.3));
        let (_, points) = rig.frame(1.02);
        near3(points[0].origin, Vec3::new(0.2, -0.4, 0.52));
    }

    #[test]
    fn each_kind_of_dot_changes_its_speed_like_the_original() {
        // 0.01 s at gravity 800: the base step is 800 * 0.01 * 0.05 = 0.4.
        let v = Vec3::new(100.0, -50.0, 20.0);
        for (kind, want) in [
            (DotKind::Static, v),
            (DotKind::Gravity, Vec3::new(100.0, -50.0, 12.0)),
            (DotKind::SlowGravity, Vec3::new(100.0, -50.0, 0.4)),
            (DotKind::Fire, Vec3::new(100.0, -50.0, 20.4)),
            (DotKind::Explode, Vec3::new(104.0, -52.0, 20.4)),
            (DotKind::Explode2, Vec3::new(99.0, -49.5, 19.4)),
            (DotKind::Blob, Vec3::new(99.5, -49.75, 18.0)),
            (DotKind::VoxSlowGravity, Vec3::new(100.0, -50.0, 18.4)),
            (DotKind::VoxGravity, Vec3::new(100.0, -50.0, 16.8)),
        ] {
            let mut d = dot(kind, v, 0.0);
            move_dot(&mut d, DT, GRAVITY, &mut FxRandom::new(3));
            near3(d.velocity, want);
            near3(d.origin, v * 0.01);
        }
    }

    #[test]
    fn burning_dots_walk_their_ramp_and_end() {
        let mut rng = FxRandom::new(3);
        // Fire: 5 steps a second of 109 107 6 5 4 3.
        let mut d = dot(DotKind::Fire, Vec3::ZERO, 2.0);
        let mut seen = Vec::new();
        for _ in 0..100 {
            move_dot(&mut d, 0.05, 0.0, &mut rng);
            if d.die < 0.0 {
                break;
            }
            seen.push(d.color);
        }
        assert_eq!(seen.first(), Some(&6));
        seen.dedup();
        assert_eq!(seen, [6, 5, 4, 3]);
        // Explosions: 10 and 15 steps a second.
        for (kind, want) in [(DotKind::Explode, 107), (DotKind::Explode2, 109)] {
            let mut d = dot(kind, Vec3::ZERO, 0.0);
            move_dot(&mut d, 0.21, 0.0, &mut rng);
            let steps = if kind == DotKind::Explode { 2.1 } else { 3.15 };
            near(d.ramp, steps);
            assert_eq!(d.color, if kind == DotKind::Explode { want } else { 108 });
            move_dot(&mut d, 0.6, 0.0, &mut rng);
            assert_eq!(d.die, -1.0);
        }
        // A spark starts its ramp again after nine steps.
        let mut d = dot(DotKind::Blob, Vec3::ZERO, 8.95);
        move_dot(&mut d, DT, 0.0, &mut rng);
        assert_eq!((d.ramp, d.color), (0.0, 254));
    }

    #[test]
    fn a_flickering_spark_is_hidden_three_frames_in_four() {
        let mut rig = Rig::new();
        rig.spawn(
            ParticleEffect::Flicker {
                position: Vec3::ZERO,
            },
            Vec3::ZERO,
        );
        assert_eq!(rig.particles.dots.len(), 15);
        for d in &rig.particles.dots {
            assert!((80.0..=143.0).contains(&d.velocity.z));
            assert!(d.velocity.truncate().abs().max_element() <= 32.0);
        }
        let mut shown = rig.frame(1.0).1.len();
        assert_eq!(shown, 15);
        shown = (1..=150)
            .map(|i| rig.frame(1.0 + f64::from(i) * 0.01).1.len())
            .sum();
        let share = shown as f32 / (150.0 * 15.0);
        assert!((share - 0.25).abs() < 0.04, "{share}");
    }

    #[test]
    fn a_ricochet_streak_slows_falls_and_fades() {
        let mut s = Streak {
            origin: Vec3::ZERO,
            velocity: Vec3::new(100.0, -50.0, 10.0),
            color: SPARK_COLOR,
            alpha: 255,
            length: 0.5,
            die: 1.3,
            kind: StreakKind::Gravity,
        };
        // More than 0.1 s left: 0.05 s of travel, 1 unit wide, bright only at the head.
        let b = streak_beam(&s, 1.0, &TracerParams::default());
        near3(b.end, Vec3::new(5.0, -2.5, 0.5));
        near(b.width, 1.0);
        assert_eq!(b.color, [0.0, 0.0, 0.0, 1.0]);
        for (got, want) in b
            .color_end
            .into_iter()
            .zip([1.0, 0.654_902, 0.066_667, 1.0])
        {
            near(got, want);
        }
        move_streak(&mut s, 1.0, DT, GRAVITY);
        near3(s.origin, Vec3::new(1.0, -0.5, 0.1));
        near3(s.velocity, Vec3::new(99.1, -49.55, 2.0));
        // 0.3 s left: 0.3 * 2 * 255 = 153.
        assert!((152..=153).contains(&s.alpha), "{}", s.alpha);
        // 0.04 s left: 0.04 * 0.5 = 0.02 s of travel.
        near(
            streak_beam(&s, 1.26, &TracerParams::default()).end.x,
            1.0 + 1.982,
        );
    }

    #[test]
    fn colour_four_is_the_tracer_cvars() {
        let s = Streak {
            origin: Vec3::ZERO,
            velocity: Vec3::X,
            color: TRACER_COLOR,
            alpha: 255,
            length: 0.8,
            die: 5.0,
            kind: StreakKind::Static,
        };
        // 0.8 * 0.5 * 255 = 102 and 0.4 * 0.5 * 255 = 51, whole bytes.
        let b = streak_beam(&s, 1.0, &TracerParams::default());
        near(b.color_end[0], 0.4);
        near(b.color_end[2], 0.2);
        near(b.width, 3.0);
    }

    #[test]
    fn blood_falls_apart_in_the_original_order() {
        let mut rig = Rig::new();
        rig.spawn(
            ParticleEffect::BloodStream {
                origin: Vec3::ZERO,
                direction: Vec3::X * 3.0,
                color: 70,
                count: 100,
            },
            Vec3::ZERO,
        );
        let dots = &rig.particles.dots;
        // 100 in an arc, then 100 / 5 times three drops.
        assert_eq!(dots.len(), 160);
        near3(dots[0].velocity, Vec3::new(100.0, 0.0, -5.0));
        // The second is one unit slower and aims 0.005 higher.
        near3(dots[1].velocity, Vec3::new(99.0, 0.0, -4.455));
        near3(dots[99].velocity, Vec3::new(1.0, 0.0, 0.445));
        assert!(dots[..100].iter().all(|d| d.kind == DotKind::VoxGravity));
        assert!(
            dots[100..]
                .iter()
                .all(|d| d.kind == DotKind::VoxSlowGravity)
        );
        assert!(dots.iter().all(|d| (70..=79).contains(&d.color)));
        // Of one group the last two fly alike and a little higher than the first.
        for g in dots[100..].as_chunks::<3>().0 {
            assert_eq!(g[1].velocity, g[2].velocity);
            near(g[0].velocity.x, g[1].velocity.x);
            assert!(g[1].velocity.z >= g[0].velocity.z);
        }

        let mut rig = Rig::new();
        rig.spawn(
            ParticleEffect::Blood {
                origin: Vec3::ZERO,
                direction: Vec3::X,
                color: 70,
                speed: 10,
            },
            Vec3::ZERO,
        );
        // Five clouds of eight, each 10 units a second slower than the one before.
        let dots = &rig.particles.dots;
        assert_eq!(dots.len(), 40);
        for (i, cloud) in dots.as_chunks::<8>().0.iter().enumerate() {
            let speed = 30.0 - 10.0 * i as f32;
            assert!((cloud[0].velocity.x - speed).abs() <= speed.abs() * 0.06 + 1e-4);
        }
    }

    #[test]
    fn message_effects_have_the_original_counts() {
        let p = Vec3::ZERO;
        for (effect, dots, streaks) in [
            (
                ParticleEffect::Gunshot {
                    position: p,
                    count: 20,
                },
                20,
                0,
            ),
            (ParticleEffect::Sparks { position: p }, 0, 8),
            (ParticleEffect::TarExplosion { position: p }, 1024, 0),
            (ParticleEffect::LavaSplash { position: p }, 1024, 0),
            (ParticleEffect::Teleport { position: p }, 8 * 8 * 14, 0),
            (
                ParticleEffect::LargeFunnel {
                    position: p,
                    flags: 0,
                },
                17 * 17,
                0,
            ),
            (
                ParticleEffect::Explosion2 {
                    position: p,
                    color: 10,
                    count: 0,
                },
                512,
                0,
            ),
            (
                ParticleEffect::ParticleBurst {
                    position: p,
                    radius: 50,
                    color: 0,
                    duration: 1.0,
                },
                1024,
                0,
            ),
            (
                ParticleEffect::SmokeTrail {
                    start: p,
                    end: Vec3::X * 10.0,
                },
                4,
                0,
            ),
            (
                ParticleEffect::ShowLine {
                    start: p,
                    end: Vec3::X * 100.0,
                },
                20,
                0,
            ),
        ] {
            let mut rig = Rig::new();
            rig.spawn(effect.clone(), p);
            let got = (rig.particles.dots.len(), rig.particles.streaks.len());
            assert_eq!(got, (dots, streaks), "{effect:?}");
        }
    }

    #[test]
    fn wall_sparks_leave_around_the_given_speed() {
        let mut rig = Rig::new();
        rig.spawn(
            ParticleEffect::StreakSplash {
                start: Vec3::ZERO,
                direction: Vec3::new(6.0, 0.0, 0.0),
                color: 4,
                count: 200,
                speed: 7.5,
                random_velocity: 75,
            },
            Vec3::ZERO,
        );
        assert_eq!(rig.particles.streaks.len(), 200);
        for s in &rig.particles.streaks {
            assert!((s.velocity.x - 45.0).abs() <= 75.0);
            assert_eq!((s.color, s.length), (4, 1.0));
        }
    }

    #[test]
    fn a_bright_field_is_a_ball_of_circling_dots_for_one_picture() {
        let at = Vec3::new(10.0, 20.0, 30.0);
        let mut rig = Rig::new();
        rig.spawn(ParticleEffect::BrightField { position: at }, Vec3::ZERO);
        let field = rig.particles.field.clone();
        assert_eq!((field.len(), rig.particles.dots.len()), (162, 162));
        // The first and the last direction of the original, and one in between.
        for known in [
            Vec3::new(-0.525731, 0.0, 0.850651),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(-0.688191, -0.587785, -0.425325),
        ] {
            assert!(field.iter().any(|(d, _)| d.distance(known) < 1e-3));
        }
        for (dot, (direction, turn)) in rig.particles.dots.iter().zip(&field) {
            assert_eq!((dot.color, dot.kind), (111, DotKind::Explode));
            assert_eq!(dot.die, 1.01);
            assert!(turn.iter().all(|t| (0.0..2.55).contains(t)));
            let from_place = dot.origin - at - *direction * 64.0;
            assert!((from_place.length() - 16.0).abs() < 1e-3);
            let yaw = from_place.y.atan2(from_place.x);
            let pitch = -from_place.z;
            assert!((pitch - 16.0 * turn[1].sin()).abs() < 1e-3);
            if turn[1] < 1.5 {
                assert!((yaw - turn[0]).abs() < 1e-3);
            }
        }
        // Seen in this picture, gone in the next, and the places stay.
        assert_eq!(rig.frame(1.0).1.len(), 162);
        rig.frame(1.02);
        assert!(rig.particles.is_empty());
        rig.spawn(ParticleEffect::BrightField { position: at }, Vec3::ZERO);
        assert_eq!(rig.particles.field, field);
    }

    #[test]
    fn a_lava_splash_fills_its_rows_along_x_first() {
        let mut rig = Rig::new();
        rig.spawn(
            ParticleEffect::LavaSplash {
                position: Vec3::ZERO,
            },
            Vec3::ZERO,
        );
        for (i, dot) in rig.particles.dots.iter().enumerate() {
            let corner = Vec3::new(((i % 32) * 8) as f32, ((i / 32) * 8) as f32, 0.0);
            let from_corner = dot.origin + Vec3::new(128.0, 128.0, 0.0) - corner;
            assert!((0.0..=7.0).contains(&from_corner.x));
            assert!((0.0..=7.0).contains(&from_corner.y));
        }
    }

    #[test]
    fn sparks_of_an_explosion_throw_four_numbers_each() {
        let mut rig = Rig::new();
        rig.spawn(
            ParticleEffect::Flicker {
                position: Vec3::ZERO,
            },
            Vec3::ZERO,
        );
        let mut rng = FxRandom::new(7);
        assert_eq!(rig.particles.dots.len(), 15);
        for dot in &rig.particles.dots {
            let side = jitter(&mut rng, Vec3::ZERO, 32.0);
            let up = rng.float(80.0, 143.0);
            assert_eq!(dot.velocity, Vec3::new(side.x, side.y, up));
        }
    }

    #[test]
    fn a_full_pool_takes_nothing_more() {
        let mut rig = Rig::new();
        for _ in 0..3 {
            rig.spawn(
                ParticleEffect::TarExplosion {
                    position: Vec3::ZERO,
                },
                Vec3::ZERO,
            );
        }
        assert_eq!(rig.particles.len(), POOL_SIZE);
        rig.spawn(
            ParticleEffect::Sparks {
                position: Vec3::ZERO,
            },
            Vec3::ZERO,
        );
        assert_eq!(rig.particles.len(), POOL_SIZE);
        // Dead ones make room.
        rig.frame(3.0);
        assert!(rig.particles.is_empty());
    }
}
