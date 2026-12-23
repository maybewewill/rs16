//! GoldSrc client particle, weather (`ReceiveW`), and beam (`TE_BEAM*` / `TE_KILLBEAM`)
//! simulation systems emitting geometry batches for [`FxRenderer`].

use cs_clientcore::tempents::{FxRandom, ParticleEffect};
use cs_pm::collision::{
    CONTENTS_EMPTY, CONTENTS_SKY, CONTENTS_SOLID, CONTENTS_WATER, Hull, WorldCollision,
};
use cs_proto48::tempent::{BeamParams, TempEffect};
use glam::Vec3;

use crate::render::beam_geom::decode_beam_attachment;
use crate::render::beam_shape::{BeamKind, BeamShape};
use crate::render::fx_renderer::{FxBeam, FxPoint, FxTex};

pub mod retail;

use retail::{ParticleFrame, RetailParticles};

/// Rain, snow and debug lines kept at once.
const MAX_PARTICLES: usize = 4096;

#[derive(Debug, Clone)]
pub struct Particle {
    pub origin: Vec3,
    pub vel: Vec3,
    pub accel: Vec3,
    pub color: [f32; 4],
    pub size: f32,
    pub born: f64,
    pub die: f64,
    pub additive: bool,
    pub streak_len: f32,
    /// Optional vertical kill plane Z (used by sky-clipped weather drops so rain/snow terminates
    /// cleanly on roofs, ground, or water surfaces without leaking indoors).
    pub kill_z: f32,
    /// Weather particle kind (`0` = normal FX, `1` = rain, `2` = snow).
    pub weather_kind: u8,
    /// Whether `kill_z` represents a water surface (for `wsplash3.spr` impact rings).
    pub hits_water: bool,
}

/// World-space rain impact event emitted when a sky-clipped rain drop hits ground/roof/water
/// (consumed by client sprite/tempent layers to spawn `sprites/wsplash3.spr` impact rings).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherSplash {
    pub origin: Vec3,
    pub on_water: bool,
}

fn push_particle(particles: &mut Vec<Particle>, p: Particle) {
    if particles.len() >= MAX_PARTICLES {
        particles.remove(0);
    }
    particles.push(p);
}

/// A line drawn for `life` seconds at full brightness (`TE_LINE`, `TE_BOX`).
fn debug_line(start: Vec3, end: Vec3, color: [u8; 3], now: f64, life: f32) -> Particle {
    let c = color.map(|v| f32::from(v) / 255.0);
    Particle {
        origin: start,
        vel: end - start,
        accel: Vec3::ZERO,
        color: [c[0], c[1], c[2], 1.0],
        size: 1.2,
        born: now,
        die: now + f64::from(life.max(0.1)),
        additive: true,
        streak_len: 1.0,
        kill_z: f32::NEG_INFINITY,
        weather_kind: 0,
        hits_water: false,
    }
}

/// Clip a candidate weather drop column `(x, y)` against world BSP collision:
/// - Rejects any column inside solid geometry or underneath a non-sky roof/ceiling/overhang.
/// - Requires unobstructed upward visibility to `CONTENTS_SKY` (or a `"sky"` face).
/// - Returns `Some((spawn_z, kill_z, hits_water))` where `spawn_z` is guaranteed `CONTENTS_EMPTY`
///   below the sky ceiling and `kill_z` is the exact ground/roof/water surface Z below it.
pub fn clip_outdoor_weather_column(
    coll: &WorldCollision,
    x: f32,
    y: f32,
    cam_z: f32,
    desired_spawn_z: f32,
) -> Option<(f32, f32, bool)> {
    let probe = Vec3::new(x, y, cam_z + 16.0);
    let probe_contents = coll.point_contents(probe, Hull::Point);
    if probe_contents == CONTENTS_SOLID || probe_contents == CONTENTS_SKY {
        return None;
    }

    // 1. Upward trace: must reach unobstructed sky (`CONTENTS_SKY` or `"sky"` brush face).
    let sky_target = Vec3::new(x, y, probe.z + 4096.0);
    let up = coll.trace_world(probe, sky_target, Hull::Point);
    if up.all_solid || up.start_solid {
        return None;
    }
    let sky_above = up.hit_sky
        || coll.point_contents(up.end_pos + Vec3::new(0.0, 0.0, 2.0), Hull::Point) == CONTENTS_SKY
        || coll
            .trace_texture(0, probe, up.end_pos + Vec3::new(0.0, 0.0, 4.0))
            .is_some_and(|t| t.eq_ignore_ascii_case("sky"));
    if !sky_above {
        return None;
    }

    // 2. Choose `spawn_z` strictly inside `CONTENTS_EMPTY` below the sky ceiling.
    let mut spawn_z = desired_spawn_z.min(up.end_pos.z - 8.0);
    if spawn_z <= probe.z {
        spawn_z = (probe.z + up.end_pos.z) * 0.5;
    }
    if coll.point_contents(Vec3::new(x, y, spawn_z), Hull::Point) != CONTENTS_EMPTY {
        // Walk/binary-search down from `spawn_z` toward `probe.z` to stay below any `CONTENTS_SKY`
        // volume (since `trace_world` traverses through `CONTENTS_SKY` leaves).
        let mut lo = probe.z;
        let mut hi = spawn_z;
        if coll.point_contents(Vec3::new(x, y, lo), Hull::Point) != CONTENTS_EMPTY {
            let mut found = None;
            let mut z = probe.z + 16.0;
            while z <= spawn_z {
                if coll.point_contents(Vec3::new(x, y, z), Hull::Point) == CONTENTS_EMPTY {
                    found = Some(z);
                    break;
                }
                z += 16.0;
            }
            lo = found?;
        }
        for _ in 0..10 {
            let mid = 0.5 * (lo + hi);
            if coll.point_contents(Vec3::new(x, y, mid), Hull::Point) == CONTENTS_EMPTY {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        spawn_z = lo - 2.0;
        if coll.point_contents(Vec3::new(x, y, spawn_z), Hull::Point) != CONTENTS_EMPTY {
            return None;
        }
    }

    // 3. Downward trace from `spawn_z` to find exact roof/ground impact Z.
    let start = Vec3::new(x, y, spawn_z);
    let floor_target = Vec3::new(x, y, spawn_z - 2048.0);
    let down = coll.trace_world(start, floor_target, Hull::Point);
    if down.all_solid || down.start_solid {
        return None;
    }
    let mut kill_z = down.end_pos.z;
    let mut hits_water = false;

    // 4. Water surface clipping: `trace_world` passes through `CONTENTS_WATER`, so detect water
    // along `[kill_z, spawn_z]` and binary-search the exact water surface Z for `wsplash3.spr`.
    let water_check_z = (kill_z + 2.0).min(spawn_z);
    let mut water_lo =
        if coll.point_contents(Vec3::new(x, y, water_check_z), Hull::Point) == CONTENTS_WATER {
            Some(water_check_z)
        } else {
            let mut found = None;
            let span = (spawn_z - kill_z).max(0.0);
            if span > 4.0 {
                let steps = ((span / 32.0).ceil() as usize).clamp(4, 32);
                for i in 1..steps {
                    let t = i as f32 / steps as f32;
                    let z = spawn_z - span * t;
                    if coll.point_contents(Vec3::new(x, y, z), Hull::Point) == CONTENTS_WATER {
                        found = Some(z);
                        break;
                    }
                }
            }
            found
        };
    if let Some(mut lo) = water_lo.take() {
        let mut hi = spawn_z;
        for _ in 0..12 {
            let mid = 0.5 * (lo + hi);
            if coll.point_contents(Vec3::new(x, y, mid), Hull::Point) == CONTENTS_WATER {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        kill_z = lo;
        hits_water = true;
    }

    if spawn_z <= kill_z + 4.0 {
        return None;
    }
    Some((spawn_z, kill_z, hits_water))
}

#[derive(Debug, Clone)]
pub struct ParticleSystem {
    /// Rain, snow and debug lines.
    particles: Vec<Particle>,
    /// Everything a shot, a hit or an explosion throws.
    retail: RetailParticles,
    tracer: TracerParams,
    /// Where the last frame was seen from: an impact far away throws fewer grains.
    eye: Vec3,
    /// Client time of the last [`Self::draw_retail`].
    last_drawn: Option<f64>,
    rng: FxRandom,
    weather_accum: f32,
    pending_splashes: Vec<WeatherSplash>,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticleSystem {
    pub fn new() -> Self {
        Self {
            particles: Vec::new(),
            retail: RetailParticles::default(),
            tracer: TracerParams::default(),
            eye: Vec3::ZERO,
            last_drawn: None,
            rng: FxRandom::new(0x5EED_C516_9E37_79B9),
            weather_accum: 0.0,
            pending_splashes: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.particles.clear();
        self.retail.clear();
        self.last_drawn = None;
        self.weather_accum = 0.0;
        self.pending_splashes.clear();
    }

    /// Drain raindrop impact ring events (`sprites/wsplash3.spr`) recorded during [`Self::step`].
    pub fn drain_weather_splashes(&mut self) -> Vec<WeatherSplash> {
        std::mem::take(&mut self.pending_splashes)
    }

    /// Count of active weather (`rain`/`snow`) particles currently alive.
    pub fn weather_particle_count(&self) -> usize {
        self.particles
            .iter()
            .filter(|p| p.weather_kind != 0)
            .count()
    }

    /// Iterate over currently active particles (for diagnostics and outdoor-clipping assertions).
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    pub fn len(&self) -> usize {
        self.particles.len() + self.retail.len()
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty() && self.retail.is_empty()
    }

    /// The dots and streaks of shots, hits and explosions.
    pub fn retail(&self) -> &RetailParticles {
        &self.retail
    }

    /// The tracer cvars; streaks of colour 4 follow them while they fly.
    pub fn set_tracer_params(&mut self, params: TracerParams) {
        self.tracer = params;
    }

    /// Where the frame just built is seen from.
    pub fn set_eye(&mut self, eye: Vec3) {
        self.eye = eye;
    }

    /// Starts a [`ParticleEffect`].
    pub fn spawn_effect(&mut self, now: f64, effect: &ParticleEffect) {
        match *effect {
            ParticleEffect::Line {
                start,
                end,
                life,
                color,
            } => push_particle(
                &mut self.particles,
                debug_line(start, end, color, now, life),
            ),
            ParticleEffect::Box {
                min,
                max,
                life,
                color,
            } => {
                let corner = |i: usize| {
                    Vec3::new(
                        if i & 1 == 0 { min.x } else { max.x },
                        if i & 2 == 0 { min.y } else { max.y },
                        if i & 4 == 0 { min.z } else { max.z },
                    )
                };
                for a in 0..8usize {
                    for bit in [1, 2, 4] {
                        if a & bit == 0 {
                            push_particle(
                                &mut self.particles,
                                debug_line(corner(a), corner(a | bit), color, now, life),
                            );
                        }
                    }
                }
            }
            _ => self
                .retail
                .spawn(now, effect, self.eye, &self.tracer, &mut self.rng),
        }
    }

    /// One frame of the dots and streaks: what died goes, the rest is drawn and then moved.
    pub fn draw_retail(
        &mut self,
        now: f64,
        gravity: f32,
        palette: &dyn Fn(u8) -> [u8; 3],
        beams: &mut Vec<FxBeam>,
        points: &mut Vec<FxPoint>,
    ) {
        let dt = self.last_drawn.map_or(0.0, |last| (now - last).max(0.0)) as f32;
        self.last_drawn = Some(now);
        let frame = ParticleFrame {
            now,
            dt,
            gravity,
            tracer: &self.tracer,
        };
        self.retail
            .frame(frame, &mut self.rng, palette, beams, points);
    }

    /// Spawn client-side weather particles around the camera from `ReceiveW` (`0` off, `1` rain, `2` snow).
    /// Prefer [`Self::step_weather_world`] whenever [`WorldCollision`] is available so indoor
    /// rooms/tunnels receive zero rain or snow.
    pub fn step_weather(&mut self, now: f64, dt: f32, weather: u8, camera_pos: Vec3) {
        self.step_weather_world(now, dt, weather, 1, camera_pos, None);
    }

    /// Spawn sky-clipped outdoor weather particles (`cl_weather 1/2/3`, `ReceiveW` `1` = rain,
    /// `2` = snow, `3` = heavy rain) using `WorldCollision`:
    /// 1. Traces upward from `(x, y)` to require unobstructed `CONTENTS_SKY` overhead (rejecting
    ///    all indoor rooms, tunnels, and under-roof spaces).
    /// 2. Traces downward to record exact roof/ground/water `kill_z` and water contact so drops
    ///    terminate cleanly and emit `wsplash3.spr` impact rings on impact.
    pub fn step_weather_world(
        &mut self,
        now: f64,
        dt: f32,
        weather: u8,
        density: u8,
        camera_pos: Vec3,
        collision: Option<&WorldCollision>,
    ) {
        if weather == 0 || density == 0 || dt <= 0.0 {
            return;
        }
        let is_snow = weather == 2;
        let density_scale = match density.min(3) {
            1 => 1.0,
            2 => 1.5,
            _ => 2.0,
        };
        let heavy_mul = if weather >= 3 { 1.35 } else { 1.0 };
        let base_rate = if is_snow { 90.0 } else { 180.0 };
        let rate = base_rate * density_scale * heavy_mul;
        self.weather_accum += dt * rate;
        let count = (self.weather_accum.floor() as usize).min(64);
        self.weather_accum -= count as f32;
        let rng = &mut self.rng;
        let particles = &mut self.particles;

        for _ in 0..count {
            let ox = rng.float(-384.0, 384.0);
            let oy = rng.float(-384.0, 384.0);
            let oz = rng.float(64.0, 256.0);
            let x = camera_pos.x + ox;
            let y = camera_pos.y + oy;
            let mut spawn_z = camera_pos.z + oz;
            let mut kill_z = f32::NEG_INFINITY;
            let mut hits_water = false;

            if let Some(coll) = collision {
                let Some((clamped_z, surface_z, on_water)) =
                    clip_outdoor_weather_column(coll, x, y, camera_pos.z, spawn_z)
                else {
                    continue;
                };
                spawn_z = clamped_z;
                kill_z = surface_z;
                hits_water = on_water;
            }

            if !is_snow {
                let vx = rng.float(-18.0, 18.0);
                let vy = rng.float(-18.0, 18.0);
                let vz = -650.0f32;
                let max_life = if kill_z.is_finite() {
                    ((spawn_z - kill_z) / (-vz) + 0.05).clamp(0.05, 1.5)
                } else {
                    0.65
                };
                push_particle(
                    particles,
                    Particle {
                        origin: Vec3::new(x, y, spawn_z),
                        vel: Vec3::new(vx, vy, vz),
                        accel: Vec3::ZERO,
                        color: [0.68, 0.78, 0.9, 0.5],
                        size: 0.9,
                        born: now,
                        die: now + f64::from(max_life),
                        additive: false,
                        streak_len: 0.03,
                        kill_z,
                        weather_kind: 1,
                        hits_water,
                    },
                );
            } else {
                let vx = rng.float(-28.0, 28.0);
                let vy = rng.float(-28.0, 28.0);
                let vz = -75.0f32;
                let max_life = if kill_z.is_finite() {
                    ((spawn_z - kill_z) / (-vz) + 0.1).clamp(0.1, 4.0)
                } else {
                    2.5
                };
                push_particle(
                    particles,
                    Particle {
                        origin: Vec3::new(x, y, spawn_z),
                        vel: Vec3::new(vx, vy, vz),
                        accel: Vec3::ZERO,
                        color: [0.95, 0.97, 1.0, 0.75],
                        size: 1.8,
                        born: now,
                        die: now + f64::from(max_life),
                        additive: false,
                        streak_len: 0.0,
                        kill_z,
                        weather_kind: 2,
                        hits_water,
                    },
                );
            }
        }
    }

    /// Moves the rain, the snow and the debug lines.
    pub fn step(&mut self, now: f64, dt: f32) {
        let step_dt = dt.max(0.0);
        let mut new_splashes = Vec::new();
        self.particles.retain_mut(|p| {
            if now >= p.die {
                return false;
            }
            if p.streak_len < 0.99 {
                p.vel += p.accel * step_dt;
                p.origin += p.vel * step_dt;
            }
            if p.kill_z.is_finite() && p.origin.z <= p.kill_z {
                if p.weather_kind == 1 && new_splashes.len() < 32 {
                    new_splashes.push(WeatherSplash {
                        origin: Vec3::new(p.origin.x, p.origin.y, p.kill_z),
                        on_water: p.hits_water,
                    });
                }
                return false;
            }
            true
        });

        for splash in new_splashes {
            if self.pending_splashes.len() < 128 {
                self.pending_splashes.push(splash);
            }
            // Also emit a subtle immediate impact droplet/ring FX so rain hits sparkle even
            // before external `wsplash3.spr` tempent hooks drain `pending_splashes`.
            let col = if splash.on_water {
                [0.78, 0.88, 0.98, 0.55]
            } else {
                [0.72, 0.80, 0.90, 0.40]
            };
            push_particle(
                &mut self.particles,
                Particle {
                    origin: splash.origin + Vec3::new(0.0, 0.0, 0.5),
                    vel: Vec3::new(0.0, 0.0, 12.0),
                    accel: Vec3::new(0.0, 0.0, -90.0),
                    color: col,
                    size: if splash.on_water { 2.4 } else { 1.4 },
                    born: now,
                    die: now + 0.14,
                    additive: false,
                    streak_len: 0.0,
                    kill_z: f32::NEG_INFINITY,
                    weather_kind: 0,
                    hits_water: false,
                },
            );
        }
    }

    pub fn emit_fx(&self, now: f64, beams: &mut Vec<FxBeam>, points: &mut Vec<FxPoint>) {
        for p in &self.particles {
            let total = (p.die - p.born).max(0.01);
            let frac = (1.0 - (now - p.born) / total).clamp(0.0, 1.0) as f32;
            let mut color = p.color;
            color[3] *= frac;
            if p.streak_len > 0.0 {
                let end = if p.streak_len >= 0.99 {
                    p.origin + p.vel
                } else {
                    p.origin + p.vel * p.streak_len
                };
                beams.push(FxBeam::flat(p.origin, end, p.size, color, p.additive));
            } else {
                points.push(FxPoint {
                    origin: p.origin,
                    size: p.size,
                    color,
                    additive: p.additive,
                    dot: false,
                });
            }
        }
    }
}

#[derive(Debug, Clone)]
enum ClientBeamShape {
    Beam {
        kind: BeamKind,
        start: Vec3,
        end: Vec3,
        ends: [Option<BeamEnd>; 2],
    },
    /// `TE_BEAMFOLLOW`, newest point first.
    Trail {
        at: Vec3,
        entity: Option<BeamEnd>,
        points: Vec<TrailPoint>,
        /// The way from the entity to the newest point is a piece of its own.
        to_entity: bool,
    },
    /// `TE_TRACER`: the retail tracer particle (`R_TracerEffect` / `CL_DrawTracers`). `org` is the
    /// tail, which advances with `vel`; the streak is drawn ahead of it.
    Tracer { org: Vec3, vel: Vec3, last: f64 },
}

/// The entity a beam is tied to.
#[derive(Debug, Clone, Copy)]
struct BeamEnd {
    /// The field of the message, attachment bits and all.
    raw: u16,
    seen: bool,
}

#[derive(Debug, Clone, Copy)]
struct TrailPoint {
    at: Vec3,
    die: f64,
}

/// How far an entity moves before its trail gets a new point.
const TRAIL_STEP: f32 = 32.0;
/// The original has this many beams for messages.
const MAX_BEAMS: usize = 128;

/// The retail tracer cvars (`tracerspeed`, `traceroffset`, `tracerlength`, `tracerred`,
/// `tracergreen`, `tracerblue`, `traceralpha`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TracerParams {
    pub speed: f32,
    pub offset: f32,
    pub length: f32,
    pub color: [f32; 3],
    pub alpha: f32,
}

impl Default for TracerParams {
    /// The Build 10210 cvar defaults.
    fn default() -> Self {
        Self {
            speed: 6000.0,
            offset: 30.0,
            length: 0.8,
            color: [0.8, 0.8, 0.4],
            alpha: 0.5,
        }
    }
}

impl TracerParams {
    /// Reads the seven cvars.
    pub fn from_cvars(cvars: &cs_cvar::CVarRegistry) -> Self {
        let f = |name: &str, default: f32| {
            let v = cvars.get_f32(name);
            if v.is_finite() { v } else { default }
        };
        let d = Self::default();
        Self {
            speed: f("tracerspeed", d.speed),
            offset: f("traceroffset", d.offset),
            length: f("tracerlength", d.length),
            color: [
                f("tracerred", d.color[0]),
                f("tracergreen", d.color[1]),
                f("tracerblue", d.color[2]),
            ],
            alpha: f("traceralpha", d.alpha),
        }
    }
}

/// Half width of a tracer quad (`dword_1031C0C4[type 0]`, full width `3`).
const TRACER_WIDTH: f32 = 3.0;
/// `R_TracerEffect` start offset jitter: `RandomLong(-10, 9)`.
const TRACER_OFFSET_JITTER: (i32, i32) = (-10, 9);

#[derive(Debug, Clone)]
struct ActiveClientBeam {
    shape: ClientBeamShape,
    /// To each side.
    width: f32,
    amplitude: f32,
    color: [f32; 4],
    /// Infinite for a beam that lasts until it is killed.
    die: f64,
    /// How long a point of a trail lasts.
    life: f64,
    /// Precache index of the beam sprite.
    model: u16,
    speed: f32,
    freq: f32,
    start_frame: u8,
    frame_rate: f64,
}

/// Manages client temporary and entity beams (`TE_BEAM*`, `TE_LIGHTNING`, `TE_KILLBEAM`,
/// `TE_TRACER`; `hw.dll` `0x101ea110` and the functions around it).
#[derive(Debug, Clone, Default)]
pub struct BeamSystem {
    beams: Vec<ActiveClientBeam>,
    /// The colours of the beams that are over, last one last. `TE_LIGHTNING` sets no colour, so
    /// it gets the one of the beam whose place it takes, and black on a fresh map.
    old_colors: Vec<[f32; 3]>,
    /// `cl.time` of the last step.
    stepped: Option<f64>,
    random: FxRandom,
    tracer: TracerParams,
}

fn unit_color(color: [u8; 3]) -> [f32; 3] {
    color.map(|c| f32::from(c) / 255.0)
}

/// When something that lasts `life` seconds from `now` on is over. The original keeps it as a
/// 32 bit number, which decides whether it is there for one more frame.
fn dies(now: f64, life: f64) -> f64 {
    f64::from((now + life) as f32)
}

/// A byte of a message in tenths.
fn tenths(byte: u8) -> f32 {
    (f64::from(byte) * 0.1) as f32
}

impl BeamSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// The tracer cvars used by newly spawned `TE_TRACER` effects.
    pub fn set_tracer_params(&mut self, params: TracerParams) {
        self.tracer = params;
    }

    pub fn clear(&mut self) {
        self.beams.clear();
        self.old_colors.clear();
        self.stepped = None;
    }

    pub fn len(&self) -> usize {
        self.beams.len()
    }

    pub fn is_empty(&self) -> bool {
        self.beams.is_empty()
    }

    /// Takes out the beams `over` is true for.
    fn remove(&mut self, mut over: impl FnMut(&mut ActiveClientBeam) -> bool) {
        let old_colors = &mut self.old_colors;
        self.beams.retain_mut(|b| {
            let over = over(b);
            if over && !matches!(b.shape, ClientBeamShape::Tracer { .. }) {
                old_colors.push([b.color[0], b.color[1], b.color[2]]);
            }
            !over
        });
    }

    /// `TE_KILLBEAM` (`0x101ea800`): `raw` has to be the same field the beam was made with, with
    /// its attachment. A trail only gets no new points.
    pub fn kill_entity_beams(&mut self, raw: u16) {
        let is = |end: &Option<BeamEnd>| end.is_some_and(|end| end.raw == raw);
        self.remove(|b| match &mut b.shape {
            ClientBeamShape::Beam { ends, .. } => ends.iter().any(is),
            ClientBeamShape::Trail { entity, .. } => {
                if is(entity) {
                    *entity = None;
                }
                false
            }
            ClientBeamShape::Tracer { .. } => false,
        });
    }

    /// A beam that lasts `life` seconds (`0x101eab70`). There is none when all are in use.
    fn add(
        &mut self,
        shape: ClientBeamShape,
        now: f64,
        life: f32,
        speed: f32,
        set: impl FnOnce(&mut ActiveClientBeam),
    ) {
        let in_use = |b: &&ActiveClientBeam| !matches!(b.shape, ClientBeamShape::Tracer { .. });
        if self.beams.iter().filter(in_use).count() >= MAX_BEAMS {
            return;
        }
        let [r, g, b] = self.old_colors.pop().unwrap_or_default();
        let mut beam = ActiveClientBeam {
            shape,
            width: 0.0,
            amplitude: 0.0,
            color: [r, g, b, 1.0],
            die: dies(now, f64::from(life)),
            life: f64::from(life),
            model: 0,
            speed,
            freq: (f64::from(speed) * now) as f32,
            start_frame: 0,
            frame_rate: 0.0,
        };
        set(&mut beam);
        self.beams.push(beam);
    }

    fn add_with_params(&mut self, shape: ClientBeamShape, now: f64, beam: &BeamParams) {
        // The three that grow take the width as it is.
        let grows = matches!(
            shape,
            ClientBeamShape::Beam {
                kind: BeamKind::Torus | BeamKind::Disk | BeamKind::Cylinder,
                ..
            }
        );
        let speed = f32::from(beam.speed / 10);
        self.add(shape, now, tenths(beam.life), speed, |b| {
            if beam.life == 0 {
                b.die = f64::INFINITY;
            }
            b.width = if grows {
                f32::from(beam.width)
            } else {
                tenths(beam.width)
            };
            b.amplitude = (f64::from(beam.noise) * 0.01) as f32;
            let [red, green, blue] = unit_color(beam.color);
            b.color = [red, green, blue, f32::from(beam.brightness) / 255.0];
            b.model = beam.sprite;
            b.start_frame = beam.start_frame;
            b.frame_rate = f64::from(tenths(beam.frame_rate));
        });
    }

    /// A beam between points or entities. One to an entity the client does not know is not made,
    /// unless it lasts forever: then it waits for the entity.
    fn add_tied(
        &mut self,
        kind: BeamKind,
        [start, end]: [BeamSpot; 2],
        now: f64,
        beam: &BeamParams,
        point: &mut dyn FnMut(u16, u8) -> Option<Vec3>,
    ) {
        let mut find = |spot: BeamSpot| match spot {
            BeamSpot::Point(p) => (Some(p), None),
            BeamSpot::Entity(raw) => {
                let (entity, attachment) = decode_beam_attachment(raw);
                let p = point(entity, attachment);
                let seen = p.is_some();
                (p, Some(BeamEnd { raw, seen }))
            }
        };
        let ((start, start_end), (end, end_end)) = (find(start), find(end));
        if beam.life != 0 && (start.is_none() || end.is_none()) {
            return;
        }
        let shape = ClientBeamShape::Beam {
            kind,
            start: start.unwrap_or_default(),
            end: end.unwrap_or_default(),
            ends: [start_end, end_end],
        };
        self.add_with_params(shape, now, beam);
    }

    /// `R_TracerEffect`: start offset by `traceroffset + RandomLong(-10, 9)` along the shot, travel
    /// at `tracerspeed` for `distance / tracerspeed` seconds.
    pub fn spawn_tracer(&mut self, now: f64, start: Vec3, end: Vec3, jitter: i32) {
        let delta = end - start;
        let len = delta.length();
        if len <= 0.0 {
            return;
        }
        let speed = if self.tracer.speed > 0.0 {
            self.tracer.speed
        } else {
            3.0
        };
        let dir = delta / len;
        let offset = jitter as f32 + self.tracer.offset;
        let org = start + dir * offset;
        // `tracer{red,green,blue} * traceralpha` bytes, additive, alpha 255.
        let [r, g, b] = self.tracer.color.map(|c| c * self.tracer.alpha);
        let life = f64::from(len / speed);
        self.beams.push(ActiveClientBeam {
            shape: ClientBeamShape::Tracer {
                org,
                vel: dir * speed,
                last: now,
            },
            width: TRACER_WIDTH,
            amplitude: 0.0,
            color: [r, g, b, 1.0],
            die: now + life,
            life,
            model: 0,
            speed: 0.0,
            freq: 0.0,
            start_frame: 0,
            frame_rate: 0.0,
        });
    }

    pub fn spawn_from_temp_effect(
        &mut self,
        now: f64,
        effect: &TempEffect,
        point: &mut dyn FnMut(u16, u8) -> Option<Vec3>,
    ) {
        use BeamSpot::{Entity, Point};
        match effect {
            TempEffect::KillBeam { entity } => self.kill_entity_beams(*entity),
            TempEffect::BeamPoints { start, end, beam } => {
                let spots = [Point(*start), Point(*end)];
                self.add_tied(BeamKind::Line, spots, now, beam, point);
            }
            TempEffect::BeamEntPoint {
                start_entity,
                end,
                beam,
            } => {
                let spots = [Entity(*start_entity), Point(*end)];
                self.add_tied(BeamKind::Line, spots, now, beam, point);
            }
            TempEffect::BeamEnts {
                start_entity,
                end_entity,
                beam,
            } => {
                let spots = [Entity(*start_entity), Entity(*end_entity)];
                self.add_tied(BeamKind::Line, spots, now, beam, point);
            }
            TempEffect::BeamRing {
                start_entity,
                end_entity,
                beam,
            } => {
                let spots = [Entity(*start_entity), Entity(*end_entity)];
                self.add_tied(BeamKind::Ring, spots, now, beam, point);
            }
            TempEffect::BeamTorus {
                center,
                axis_radius,
                beam,
            } => {
                let spots = [Point(*center), Point(*axis_radius)];
                self.add_tied(BeamKind::Torus, spots, now, beam, point);
            }
            TempEffect::BeamDisk {
                center,
                axis_radius,
                beam,
            } => {
                let spots = [Point(*center), Point(*axis_radius)];
                self.add_tied(BeamKind::Disk, spots, now, beam, point);
            }
            TempEffect::BeamCylinder {
                center,
                axis_radius,
                beam,
            } => {
                let spots = [Point(*center), Point(*axis_radius)];
                self.add_tied(BeamKind::Cylinder, spots, now, beam, point);
            }
            TempEffect::BeamFollow {
                entity,
                sprite,
                life,
                width,
                color,
                brightness,
            } => {
                let (number, attachment) = decode_beam_attachment(*entity);
                let Some(at) = point(number, attachment) else {
                    return;
                };
                let shape = ClientBeamShape::Trail {
                    at,
                    entity: Some(BeamEnd {
                        raw: *entity,
                        seen: true,
                    }),
                    points: Vec::new(),
                    to_entity: false,
                };
                self.add(shape, now, tenths(*life), 1.0, |b| {
                    b.width = f32::from(*width);
                    let [red, green, blue] = unit_color(*color);
                    b.color = [red, green, blue, f32::from(*brightness) / 255.0];
                    b.model = *sprite;
                    b.frame_rate = 1.0;
                });
            }
            TempEffect::Lightning {
                start,
                end,
                life,
                width,
                amplitude,
                sprite,
            } => {
                self.add(line(*start, *end), now, tenths(*life), 3.5, |b| {
                    if *life == 0 {
                        b.die = f64::INFINITY;
                    }
                    b.width = tenths(*width);
                    b.amplitude = (f64::from(*amplitude) * 0.01) as f32;
                    b.color[3] = 0.6;
                    b.model = *sprite;
                });
            }
            TempEffect::BeamSprite {
                start,
                end,
                beam_sprite,
                ..
            } => {
                let brightness = self.random.float(0.5, 0.655);
                self.add(line(*start, *end), now, 0.01, 5.0, |b| {
                    b.width = 0.4;
                    b.color = [1.0, 0.0, 0.0, brightness];
                    b.model = *beam_sprite;
                });
            }
            TempEffect::Tracer { start, end } => {
                let (low, high) = TRACER_OFFSET_JITTER;
                let jitter = self.random.long(low, high);
                self.spawn_tracer(now, *start, *end, jitter);
            }
            _ => {}
        }
    }

    /// Moves the beams on to `now` (`cl.time`) and to where their entities are.
    pub fn step(&mut self, now: f64, point: &mut dyn FnMut(u16, u8) -> Option<Vec3>) {
        let dt = (now - self.stepped.replace(now).unwrap_or(now)).max(0.0);
        self.remove(|b| {
            let over = match b.shape {
                ClientBeamShape::Tracer { .. } => now >= b.die,
                _ => now > b.die,
            };
            if over {
                return true;
            }
            b.freq += dt as f32;
            match &mut b.shape {
                ClientBeamShape::Beam {
                    start, end, ends, ..
                } => {
                    let way = *end - *start;
                    for (i, spot) in [&mut *start, &mut *end].into_iter().enumerate() {
                        let Some(tied) = &mut ends[i] else {
                            continue;
                        };
                        let (entity, attachment) = decode_beam_attachment(tied.raw);
                        if let Some(p) = point(entity, attachment) {
                            *spot = p;
                            tied.seen = true;
                        } else if i == 0 && tied.seen && attachment == 0 {
                            // The start entity is gone (`0x101edd10`): so is the beam, or it
                            // stays where it is if it lasts forever.
                            *ends = [None; 2];
                            return b.die.is_finite();
                        }
                    }
                    if (*end - *start).length() <= 1e-7 {
                        *end = *start + way;
                    }
                }
                ClientBeamShape::Trail {
                    at,
                    entity,
                    points,
                    to_entity,
                } => {
                    points.retain(|p| now <= p.die);
                    *to_entity = false;
                    let Some(tied) = *entity else {
                        return false;
                    };
                    let (number, attachment) = decode_beam_attachment(tied.raw);
                    match point(number, attachment) {
                        Some(p) => *at = p,
                        None if attachment == 0 => {
                            *entity = None;
                            return false;
                        }
                        None => {}
                    }
                    let distance = points.first().map(|p| (p.at - *at).length());
                    if distance.is_none_or(|d| d >= TRAIL_STEP) {
                        b.die = dies(now, b.life);
                        let newest = TrailPoint {
                            at: *at,
                            die: b.die,
                        };
                        points.insert(0, newest);
                    } else {
                        *to_entity = distance != Some(0.0);
                    }
                }
                ClientBeamShape::Tracer { org, vel, last } => {
                    let dt = (now - *last).max(0.0) as f32;
                    *org += *vel * dt;
                    *last = now;
                }
            }
            false
        });
    }

    /// The newest beam is drawn first.
    pub fn emit_fx(&self, now: f64, out: &mut Vec<FxBeam>) {
        for b in self.beams.iter().rev() {
            let beam = |start: Vec3, end: Vec3, kind: BeamKind| FxBeam {
                tex: FxTex::Model(b.model),
                // By the clock, not by the age of the beam.
                frame: (b.frame_rate * now + f64::from(b.start_frame)).trunc() as f32,
                shape: Some(BeamShape {
                    kind,
                    flags: 0,
                    amplitude: b.amplitude,
                    speed: b.speed,
                    freq: b.freq,
                }),
                ..FxBeam::flat(start, end, b.width, b.color, true)
            };
            match &b.shape {
                ClientBeamShape::Beam {
                    kind,
                    start,
                    end,
                    ends,
                } => {
                    if ends.iter().flatten().all(|end| end.seen) {
                        out.push(beam(*start, *end, *kind));
                    }
                }
                ClientBeamShape::Trail {
                    at,
                    points,
                    to_entity,
                    ..
                } => {
                    let fade = |die: f64| ((die - now) / b.life) as f32;
                    let mut start = (*at, fade(b.die));
                    let mut left = &points[..];
                    if !to_entity {
                        let Some((first, others)) = points.split_first() else {
                            continue;
                        };
                        start.0 = first.at;
                        left = others;
                    }
                    let mut before = None;
                    for (i, p) in left.iter().enumerate() {
                        let last = i + 1 == left.len();
                        let end = (p.at, if last { 0.0 } else { fade(p.die) });
                        let kind = BeamKind::Trail {
                            before,
                            fade: [start.1, end.1],
                        };
                        out.push(beam(start.0, end.0, kind));
                        before = Some(start.0);
                        start = end;
                    }
                }
                ClientBeamShape::Tracer { org, vel, .. } => {
                    // `CL_DrawTracers`: the streak runs from the particle along its velocity for
                    // `tracerlength * 0.1` seconds, shortened to `(die - now) * tracerlength` in
                    // the last tenth of a second.
                    let remaining = (b.die - now) as f32;
                    let dt = if remaining <= 0.1 {
                        remaining * self.tracer.length
                    } else {
                        self.tracer.length * 0.1
                    };
                    out.push(FxBeam {
                        tex: FxTex::Dot,
                        // The tail is black: an additive streak fades in towards its head.
                        color: [0.0, 0.0, 0.0, 1.0],
                        ..FxBeam::flat(*org, *org + *vel * dt, b.width, b.color, true)
                    });
                }
            }
        }
    }
}

/// Where a beam of a message starts or ends.
#[derive(Clone, Copy)]
enum BeamSpot {
    Point(Vec3),
    /// The field of the message.
    Entity(u16),
}

fn line(start: Vec3, end: Vec3) -> ClientBeamShape {
    ClientBeamShape::Beam {
        kind: BeamKind::Line,
        start,
        end,
        ends: [None; 2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_system_spawns_decays_and_weather_works() {
        let mut ps = ParticleSystem::new();
        ps.spawn_effect(
            1.0,
            &ParticleEffect::Gunshot {
                position: Vec3::ZERO,
                count: 10,
            },
        );
        ps.spawn_effect(
            1.0,
            &ParticleEffect::Implosion {
                position: Vec3::new(50.0, 0.0, 0.0),
                radius: 40,
                count: 12,
                life: 0.5,
            },
        );
        ps.spawn_effect(
            1.0,
            &ParticleEffect::SmokeTrail {
                start: Vec3::ZERO,
                end: Vec3::X,
            },
        );
        // 10 grains, 12 streaks and one puff of smoke.
        assert_eq!(ps.len(), 23);
        ps.step_weather(1.0, 0.1, 1, Vec3::ZERO);
        assert!(ps.weather_particle_count() > 0);

        let grey = |i: u8| [i; 3];
        let mut beams = Vec::new();
        let mut points = Vec::new();
        ps.draw_retail(1.0, 800.0, &grey, &mut beams, &mut points);
        assert_eq!((beams.len(), points.len()), (12, 11));
        beams.clear();
        ps.emit_fx(1.1, &mut beams, &mut points);
        assert!(!beams.is_empty());

        ps.step(5.0, 0.1);
        ps.draw_retail(5.0, 800.0, &grey, &mut beams, &mut points);
        assert!(ps.is_empty());
    }

    #[test]
    fn beam_system_subdivides_and_kills() {
        let mut bs = BeamSystem::new();
        bs.spawn_from_temp_effect(
            1.0,
            &TempEffect::Lightning {
                start: Vec3::ZERO,
                end: Vec3::new(100.0, 0.0, 0.0),
                life: 5,
                width: 10,
                amplitude: 8,
                sprite: 1,
            },
            &mut |_, _| None,
        );
        let mut out = Vec::new();
        bs.emit_fx(1.1, &mut out);
        // It has no colour of its own and is 1.0 wide to each side.
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].tex, out[0].width), (FxTex::Model(1), 1.0));
        assert_eq!(out[0].color, [0.0, 0.0, 0.0, 0.6]);
        let shape = out[0].shape.unwrap();
        assert_eq!((shape.amplitude, shape.speed), (0.08, 3.5));

        bs.spawn_from_temp_effect(
            1.0,
            &TempEffect::BeamFollow {
                entity: 7,
                sprite: 1,
                life: 10,
                width: 5,
                color: [255, 100, 50],
                brightness: 255,
            },
            &mut |_, _| Some(Vec3::new(10.0, 0.0, 0.0)),
        );
        assert_eq!(bs.len(), 2);
        // The trail stays without new points until its time is over, one second here.
        bs.kill_entity_beams(7);
        let far = &mut |_: u16, _: u8| Some(Vec3::splat(500.0));
        bs.step(1.4, far);
        assert_eq!(bs.len(), 2);
        out.clear();
        bs.emit_fx(1.4, &mut out);
        assert_eq!(out.len(), 1);
        bs.step(2.1, far);
        assert!(bs.is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_outdoor_weather_zero_indoor_particles_under_roofs_on_cs_office_and_de_aztec() {
        let root = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if !root.join("cstrike").is_dir() {
            return;
        }
        let Ok(vfs) = cs_vfs::Vfs::discover(Some(root), cs_vfs::VfsConfig::default()) else {
            return;
        };

        for (map_name, weather_mode) in [("cs_office", 2u8), ("de_aztec", 1u8)] {
            let Ok(map) = cs_assets::bsp::BspMap::load(&vfs, map_name) else {
                continue;
            };
            let coll = WorldCollision::from_bsp(&map);
            let mut indoor_points = Vec::new();
            let mut outdoor_points = Vec::new();
            for ent in &map.entities {
                let Some(origin) = ent.get_vec3("origin") else {
                    continue;
                };
                let probe = origin + Vec3::new(0.0, 0.0, 16.0);
                if coll.point_contents(probe, Hull::Point) != CONTENTS_EMPTY {
                    continue;
                }
                let up = coll.trace_world(probe, probe + Vec3::new(0.0, 0.0, 4096.0), Hull::Point);
                if up.all_solid || up.start_solid {
                    continue;
                }
                let has_sky = up.hit_sky
                    || coll.point_contents(up.end_pos + Vec3::new(0.0, 0.0, 2.0), Hull::Point)
                        == CONTENTS_SKY
                    || coll
                        .trace_texture(0, probe, up.end_pos + Vec3::new(0.0, 0.0, 4.0))
                        .is_some_and(|t| t.eq_ignore_ascii_case("sky"));
                if has_sky {
                    outdoor_points.push(origin);
                } else {
                    indoor_points.push(origin);
                }
            }
            assert!(
                !indoor_points.is_empty() && !outdoor_points.is_empty(),
                "{map_name}: expected both indoor ({}) and outdoor ({}) entity points",
                indoor_points.len(),
                outdoor_points.len()
            );

            // 1. Every single indoor column under a roof MUST be rejected (`None`).
            for &p in &indoor_points {
                assert!(
                    clip_outdoor_weather_column(&coll, p.x, p.y, p.z, p.z + 160.0).is_none(),
                    "{map_name}: indoor point {p:?} under roof must never spawn weather"
                );
            }

            // 2. Stepping weather from both indoor & outdoor camera origins must NEVER spawn any
            //    particle underneath a roof, and outdoor drops must terminate & emit splashes.
            let mut ps = ParticleSystem::new();
            let indoor_cam = indoor_points[0];
            for step in 0..10 {
                ps.step_weather_world(
                    step as f64 * 0.05,
                    0.05,
                    weather_mode,
                    2,
                    indoor_cam,
                    Some(&coll),
                );
            }
            for p in ps.particles() {
                if p.weather_kind != 0 {
                    let up = coll.trace_world(
                        p.origin,
                        p.origin + Vec3::new(0.0, 0.0, 4096.0),
                        Hull::Point,
                    );
                    let under_sky = up.hit_sky
                        || coll.point_contents(up.end_pos + Vec3::new(0.0, 0.0, 2.0), Hull::Point)
                            == CONTENTS_SKY
                        || coll
                            .trace_texture(0, p.origin, up.end_pos + Vec3::new(0.0, 0.0, 4.0))
                            .is_some_and(|t| t.eq_ignore_ascii_case("sky"));
                    assert!(
                        under_sky,
                        "{map_name}: weather particle spawned indoors at {:?}",
                        p.origin
                    );
                    assert!(p.kill_z.is_finite() && p.origin.z > p.kill_z);
                }
            }

            ps.clear();
            let outdoor_cam = outdoor_points[0];
            let mut splashes = Vec::new();
            for step in 0..25 {
                let now = step as f64 * 0.05;
                ps.step_weather_world(now, 0.05, weather_mode, 2, outdoor_cam, Some(&coll));
                ps.step(now + 0.05, 0.05);
                splashes.extend(ps.drain_weather_splashes());
            }
            assert!(
                ps.weather_particle_count() > 0,
                "{map_name}: expected outdoor weather particles around {outdoor_cam:?}"
            );
            if weather_mode == 1 {
                assert!(
                    !splashes.is_empty(),
                    "{map_name}: falling outdoor rain should emit wsplash3 impact events"
                );
            }
        }
    }
}

#[cfg(test)]
mod gap_152_tests {
    use super::*;

    #[test]
    fn gap_152_tracer_cvar_defaults_are_the_retail_ones() {
        let cv = cs_cvar::CVarRegistry::new_with_defaults();
        let p = TracerParams::from_cvars(&cv);
        assert_eq!(p, TracerParams::default());
        assert_eq!(p.speed, 6000.0);
        assert_eq!(p.offset, 30.0);
        assert!((p.length - 0.8).abs() < 1e-6);
        assert_eq!(p.color, [0.8, 0.8, 0.4]);
        assert!((p.alpha - 0.5).abs() < 1e-6);
        let mut cv = cv;
        cv.set("tracerspeed", "3000");
        cv.set("tracerred", "1");
        assert_eq!(TracerParams::from_cvars(&cv).speed, 3000.0);
        assert_eq!(TracerParams::from_cvars(&cv).color[0], 1.0);
    }

    #[test]
    fn gap_152_tracer_travels_at_tracerspeed_with_retail_offset_length_and_colour() {
        let mut bs = BeamSystem::new();
        let params = TracerParams::default();
        bs.set_tracer_params(params);
        // 6000 units along +X, jitter 0: starts 30 units out, lives 6000 / 6000 = 1 s.
        bs.spawn_tracer(10.0, Vec3::ZERO, Vec3::new(6000.0, 0.0, 0.0), 0);
        let mut out = Vec::new();
        bs.emit_fx(10.0, &mut out);
        assert_eq!(out.len(), 1);
        let b = out[0];
        assert_eq!(b.tex, FxTex::Dot);
        assert!(b.additive);
        assert!((b.start.x - 30.0).abs() < 1e-3);
        // Streak: tracerlength * 0.1 s * speed = 480 units ahead of the particle.
        assert!((b.end.x - b.start.x - 480.0).abs() < 1e-2);
        // Colour is tracer rgb * traceralpha at alpha 1.
        assert!((b.color_end[0] - 0.4).abs() < 1e-6 && (b.color_end[2] - 0.2).abs() < 1e-6);
        assert_eq!(b.color_end[3], 1.0);
        // The tail adds nothing.
        assert_eq!(b.color, [0.0, 0.0, 0.0, 1.0]);
        // After 0.5 s the particle is 3000 units further on.
        bs.step(10.5, &mut |_, _| None);
        out.clear();
        bs.emit_fx(10.5, &mut out);
        assert!((out[0].start.x - 3030.0).abs() < 1.0, "{}", out[0].start.x);
        // Past `len / speed` it is gone.
        bs.step(11.1, &mut |_, _| None);
        assert!(bs.is_empty());
    }

    #[test]
    fn gap_152_tracer_streak_shortens_in_its_last_tenth_of_a_second() {
        let mut bs = BeamSystem::new();
        bs.spawn_tracer(0.0, Vec3::ZERO, Vec3::new(6000.0, 0.0, 0.0), 0);
        let mut out = Vec::new();
        bs.step(0.95, &mut |_, _| None);
        bs.emit_fx(0.95, &mut out);
        // 0.05 s left: (die - now) * tracerlength * speed = 0.05 * 0.8 * 6000 = 240 units.
        assert!((out[0].end.x - out[0].start.x - 240.0).abs() < 1.0);
    }

    #[test]
    fn gap_152_beam_follows_scroll_and_frame_animation() {
        let mut bs = BeamSystem::new();
        let beam = BeamParams {
            sprite: 3,
            start_frame: 2,
            frame_rate: 10,
            life: 20,
            width: 10,
            noise: 0,
            color: [255; 3],
            brightness: 255,
            speed: 10,
        };
        bs.spawn_from_temp_effect(
            0.0,
            &TempEffect::BeamPoints {
                start: Vec3::ZERO,
                end: Vec3::new(100.0, 0.0, 0.0),
                beam,
            },
            &mut |_, _| None,
        );
        let mut a = Vec::new();
        let none = &mut |_: u16, _: u8| None;
        bs.step(0.0, none);
        bs.step(3.5, none);
        bs.emit_fx(3.5, &mut a);
        // Only the time since it was made is in here; the renderer multiplies it by the speed.
        assert!(a.is_empty(), "it lasts two seconds");

        let long = BeamParams {
            life: 0,
            speed: 19,
            ..beam
        };
        let points = TempEffect::BeamPoints {
            start: Vec3::ZERO,
            end: Vec3::X,
            beam: long,
        };
        bs.spawn_from_temp_effect(4.0, &points, none);
        bs.step(4.0, none);
        bs.step(104.25, none);
        bs.emit_fx(104.25, &mut a);
        // Life 0 is forever, and the speed is a whole number: 19 tenths are 1.
        let shape = a[0].shape.unwrap();
        assert_eq!((shape.speed, shape.freq), (1.0, 4.0 + 0.5 + 100.25));
        // The frame goes by the clock: 2 + 104.25 * 1.
        assert_eq!(a[0].frame, 106.0);
    }

    fn follow(entity: u16) -> TempEffect {
        TempEffect::BeamFollow {
            entity,
            sprite: 1,
            life: 5,
            width: 5,
            color: [255; 3],
            brightness: 255,
        }
    }

    #[test]
    fn a_trail_gets_a_point_every_32_units_and_fades_to_its_end() {
        let mut bs = BeamSystem::new();
        let at = |x: f32| move |_: u16, _: u8| Some(Vec3::new(x, 0.0, 0.0));
        bs.spawn_from_temp_effect(8.0, &follow(3), &mut at(0.0));
        let drawn = |bs: &BeamSystem, now: f64| {
            let mut out = Vec::new();
            bs.emit_fx(now, &mut out);
            out
        };
        bs.step(8.0, &mut at(0.0));
        assert!(drawn(&bs, 8.0).is_empty());
        // 31 units: from the entity to the point at 0.
        bs.step(8.125, &mut at(31.0));
        let out = drawn(&bs, 8.125);
        assert_eq!(out.len(), 1);
        assert_eq!(
            (out[0].start.x, out[0].end.x, out[0].width),
            (31.0, 0.0, 5.0)
        );
        // 40 units: a new point, which the trail starts from.
        bs.step(8.25, &mut at(40.0));
        assert_eq!(drawn(&bs, 8.25)[0].start.x, 40.0);
        // Then from the entity to it and on to the first one.
        bs.step(8.375, &mut at(50.0));
        let out = drawn(&bs, 8.375);
        let parts: Vec<_> = out.iter().map(|b| (b.start.x, b.end.x)).collect();
        assert_eq!(parts, [(50.0, 40.0), (40.0, 0.0)]);
        let fade = |b: &FxBeam| match b.shape.unwrap().kind {
            BeamKind::Trail { fade, .. } => fade,
            _ => panic!("not a trail"),
        };
        assert_eq!((fade(&out[0]), fade(&out[1])), ([0.75, 0.75], [0.75, 0.0]));
        // The first point is over after half a second; an entity that stands still then has a
        // trail until the last one is.
        bs.step(8.625, &mut at(50.0));
        assert_eq!(drawn(&bs, 8.625).len(), 1);
        bs.step(8.76, &mut at(50.0));
        assert!(bs.is_empty());
    }

    #[test]
    fn a_beam_ends_with_its_start_entity() {
        let ents = |start_entity: u16, life: u8| TempEffect::BeamEnts {
            start_entity,
            end_entity: 4,
            beam: BeamParams {
                sprite: 3,
                start_frame: 0,
                frame_rate: 0,
                life,
                width: 10,
                noise: 0,
                color: [255; 3],
                brightness: 255,
                speed: 0,
            },
        };
        let count = |bs: &BeamSystem| {
            let mut out = Vec::new();
            bs.emit_fx(1.0, &mut out);
            out.len()
        };
        let here = &mut |e: u16, _: u8| Some(Vec3::X * f32::from(e));
        let none = &mut |_: u16, _: u8| None;
        let only_start = &mut |e: u16, _: u8| (e == 3).then_some(Vec3::Y);

        let mut bs = BeamSystem::new();
        // Not made without its entities, unless it is there for good: then it waits for them.
        bs.spawn_from_temp_effect(1.0, &ents(3, 10), only_start);
        assert!(bs.is_empty());
        bs.spawn_from_temp_effect(1.0, &ents(3, 0), none);
        assert_eq!((bs.len(), count(&bs)), (1, 0));
        bs.step(1.0, here);
        assert_eq!(count(&bs), 1);
        // The end entity leaves: the beam stays where it was. The start entity leaves: one for
        // good stays as well, one with a life does not.
        bs.spawn_from_temp_effect(1.0, &ents(3, 10), here);
        bs.step(1.1, only_start);
        assert_eq!(count(&bs), 2);
        bs.step(1.2, none);
        assert_eq!(count(&bs), 1);
        // With an attachment in the field the original does not find it.
        bs.clear();
        bs.spawn_from_temp_effect(1.0, &ents((1 << 12) | 3, 10), here);
        bs.step(1.1, none);
        assert_eq!(count(&bs), 1);
    }

    #[test]
    fn a_torus_takes_its_width_as_it_is_and_the_newest_beam_is_first() {
        let mut bs = BeamSystem::new();
        let beam = BeamParams {
            sprite: 3,
            start_frame: 0,
            frame_rate: 0,
            life: 10,
            width: 10,
            noise: 0,
            color: [255; 3],
            brightness: 255,
            speed: 0,
        };
        let (center, axis_radius) = (Vec3::ZERO, Vec3::Z);
        let torus = TempEffect::BeamTorus {
            center,
            axis_radius,
            beam,
        };
        let points = TempEffect::BeamPoints {
            start: center,
            end: axis_radius,
            beam,
        };
        let none = &mut |_: u16, _: u8| None;
        bs.spawn_from_temp_effect(1.0, &points, none);
        bs.spawn_from_temp_effect(1.0, &torus, none);
        let mut out = Vec::new();
        bs.emit_fx(1.0, &mut out);
        assert_eq!((out[0].width, out[1].width), (10.0, 1.0));
        assert_eq!(out[0].shape.unwrap().kind, BeamKind::Torus);
        for _ in 0..200 {
            bs.spawn_from_temp_effect(1.0, &points, none);
        }
        assert_eq!(bs.len(), 128);
    }
}

#[cfg(test)]
mod gap_152_endpoint_tests {
    use super::*;

    fn params() -> BeamParams {
        BeamParams {
            sprite: 1,
            start_frame: 0,
            frame_rate: 0,
            life: 10,
            width: 10,
            noise: 0,
            color: [255; 3],
            brightness: 255,
            speed: 0,
        }
    }

    #[test]
    fn gap_152_te_beam_entities_are_masked_and_attachment_decoded() {
        let mut bs = BeamSystem::new();
        let mut asked = Vec::new();
        let mut point = |e: u16, a: u8| {
            asked.push((e, a));
            Some(Vec3::new(f32::from(e), f32::from(a), 0.0))
        };
        // Raw u16 fields: attachment 2 of entity 3, attachment 0 of entity 4.
        bs.spawn_from_temp_effect(
            1.0,
            &TempEffect::BeamEnts {
                start_entity: (2 << 12) | 3,
                end_entity: 4,
                beam: params(),
            },
            &mut point,
        );
        assert_eq!(asked, vec![(3, 2), (4, 0)]);
        let mut out = Vec::new();
        bs.emit_fx(1.0, &mut out);
        assert_eq!(out[0].start, Vec3::new(3.0, 2.0, 0.0));
        assert_eq!(out[0].end, Vec3::new(4.0, 0.0, 0.0));
        // The beam keeps following the attachment every frame.
        let mut moved = |e: u16, a: u8| Some(Vec3::new(f32::from(e) * 10.0, f32::from(a), 5.0));
        bs.step(1.1, &mut moved);
        out.clear();
        bs.emit_fx(1.1, &mut out);
        assert_eq!(out[0].start, Vec3::new(30.0, 2.0, 5.0));
        // TE_KILLBEAM has to carry the same field, attachment and all.
        bs.spawn_from_temp_effect(
            1.2,
            &TempEffect::KillBeam {
                entity: (1 << 12) | 4,
            },
            &mut moved,
        );
        assert_eq!(bs.len(), 1);
        bs.spawn_from_temp_effect(1.2, &TempEffect::KillBeam { entity: 4 }, &mut moved);
        assert!(bs.is_empty());
    }

    #[test]
    fn gap_152_beament_point_and_follow_decode_their_entity_field() {
        let mut bs = BeamSystem::new();
        let mut asked = Vec::new();
        let mut point = |e: u16, a: u8| {
            asked.push((e, a));
            Some(Vec3::ZERO)
        };
        bs.spawn_from_temp_effect(
            0.0,
            &TempEffect::BeamEntPoint {
                start_entity: (3 << 12) | 7,
                end: Vec3::X,
                beam: params(),
            },
            &mut point,
        );
        bs.spawn_from_temp_effect(
            0.0,
            &TempEffect::BeamFollow {
                entity: (1 << 12) | 9,
                sprite: 1,
                life: 5,
                width: 5,
                color: [255; 3],
                brightness: 255,
            },
            &mut point,
        );
        assert_eq!(asked, vec![(7, 3), (9, 1)]);
    }
}
