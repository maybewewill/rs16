//! GoldSrc client particle, weather (`ReceiveW`), and beam (`TE_BEAM*` / `TE_KILLBEAM`)
//! simulation systems emitting geometry batches for [`FxRenderer`].

use cs_clientcore::tempents::{FxRandom, ParticleEffect};
use cs_pm::collision::{
    CONTENTS_EMPTY, CONTENTS_SKY, CONTENTS_SOLID, CONTENTS_WATER, Hull, WorldCollision,
};
use cs_proto48::tempent::{BeamParams, TempEffect};
use glam::Vec3;

use crate::render::beam_geom::{
    BeamGeomSpec, beam_v_span, build_beam_pieces, decode_beam_attachment,
};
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
enum BeamShape {
    Segment {
        start: Vec3,
        end: Vec3,
        start_ent: Option<(u16, u8)>,
        end_ent: Option<(u16, u8)>,
    },
    Ring {
        center: Vec3,
        axis_radius: Vec3,
        mode: RingMode,
    },
    FollowTrail {
        entity: (u16, u8),
        points: Vec<Vec3>,
    },
    /// `TE_TRACER`: the retail tracer particle (`R_TracerEffect` / `CL_DrawTracers`). `org` is the
    /// tail, which advances with `vel`; the streak is drawn ahead of it.
    Tracer { org: Vec3, vel: Vec3, last: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RingMode {
    Torus,
    Disk,
    Cylinder,
    EntityRing,
}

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
    shape: BeamShape,
    /// Full ribbon width in world units.
    width: f32,
    /// Noise amplitude as a fraction of the beam length.
    amplitude: f32,
    color: [f32; 4],
    born: f64,
    die: f64,
    additive: bool,
    seed: u32,
    /// Precache index of the beam sprite (`BeamParams::sprite`); `0` draws a flat colour.
    model: u16,
    /// `V` units per second (`speed * 0.1`).
    scroll_speed: f32,
    start_frame: f32,
    frame_rate: f32,
    /// Beams that fade out with their remaining life (follow trails, rings).
    fades: bool,
}

/// Manages client temporary and entity beams (`TE_BEAM*`, `TE_LIGHTNING`, `TE_KILLBEAM`,
/// `TE_TRACER`).
#[derive(Debug, Clone, Default)]
pub struct BeamSystem {
    beams: Vec<ActiveClientBeam>,
    seed_counter: u32,
    tracer: TracerParams,
}

fn beam_color_from_params(b: &BeamParams) -> [f32; 4] {
    [
        f32::from(b.color[0]) / 255.0,
        f32::from(b.color[1]) / 255.0,
        f32::from(b.color[2]) / 255.0,
        (f32::from(b.brightness) / 255.0).max(0.08),
    ]
}

/// Retail ribbon width: the `TE` width byte is in tenths of a world unit.
pub fn te_beam_width(width: u8) -> f32 {
    f32::from(width) * 0.1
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
    }

    pub fn len(&self) -> usize {
        self.beams.len()
    }

    pub fn is_empty(&self) -> bool {
        self.beams.is_empty()
    }

    pub fn kill_entity_beams(&mut self, entity: u16) {
        self.beams.retain(|b| match &b.shape {
            BeamShape::Segment {
                start_ent, end_ent, ..
            } => {
                start_ent.is_none_or(|(e, _)| e != entity)
                    && end_ent.is_none_or(|(e, _)| e != entity)
            }
            BeamShape::FollowTrail { entity: e, .. } => e.0 != entity,
            BeamShape::Ring { .. } | BeamShape::Tracer { .. } => true,
        });
    }

    fn base_beam(shape: BeamShape, now: f64, die: f64, seed: u32) -> ActiveClientBeam {
        ActiveClientBeam {
            shape,
            width: 1.0,
            amplitude: 0.0,
            color: [1.0; 4],
            born: now,
            die,
            additive: true,
            seed,
            model: 0,
            scroll_speed: 0.0,
            start_frame: 0.0,
            frame_rate: 0.0,
            fades: false,
        }
    }

    fn from_params(shape: BeamShape, now: f64, beam: &BeamParams, seed: u32) -> ActiveClientBeam {
        // `life 0` is a beam that lasts until it is killed.
        let life = if beam.life == 0 {
            f64::from(u32::MAX)
        } else {
            f64::from(beam.life) * 0.1
        };
        let mut b = Self::base_beam(shape, now, now + life, seed);
        b.width = te_beam_width(beam.width);
        b.amplitude = f32::from(beam.noise) * 0.01;
        b.color = beam_color_from_params(beam);
        b.model = beam.sprite;
        b.scroll_speed = f32::from(beam.speed) * 0.1;
        b.start_frame = f32::from(beam.start_frame);
        b.frame_rate = f32::from(beam.frame_rate);
        b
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
        let mut b = Self::base_beam(
            BeamShape::Tracer {
                org,
                vel: dir * speed,
                last: now,
            },
            now,
            now + f64::from(len / speed),
            0,
        );
        b.width = TRACER_WIDTH;
        // `tracer{red,green,blue} * traceralpha` bytes, additive, alpha 255.
        let a = self.tracer.alpha;
        b.color = [
            self.tracer.color[0] * a,
            self.tracer.color[1] * a,
            self.tracer.color[2] * a,
            1.0,
        ];
        self.beams.push(b);
    }

    pub fn spawn_from_temp_effect(
        &mut self,
        now: f64,
        effect: &TempEffect,
        point: &mut dyn FnMut(u16, u8) -> Option<Vec3>,
    ) {
        self.seed_counter = self.seed_counter.wrapping_add(1);
        let seed = self.seed_counter;

        match effect {
            TempEffect::KillBeam { entity } => {
                self.kill_entity_beams(decode_beam_attachment(*entity).0)
            }
            TempEffect::BeamPoints { start, end, beam } => {
                self.beams.push(Self::from_params(
                    BeamShape::Segment {
                        start: *start,
                        end: *end,
                        start_ent: None,
                        end_ent: None,
                    },
                    now,
                    beam,
                    seed,
                ));
            }
            TempEffect::BeamEntPoint {
                start_entity,
                end,
                beam,
            } => {
                let se = decode_beam_attachment(*start_entity);
                let start = point(se.0, se.1).unwrap_or(*end);
                self.beams.push(Self::from_params(
                    BeamShape::Segment {
                        start,
                        end: *end,
                        start_ent: Some(se),
                        end_ent: None,
                    },
                    now,
                    beam,
                    seed,
                ));
            }
            TempEffect::BeamEnts {
                start_entity,
                end_entity,
                beam,
            } => {
                let se = decode_beam_attachment(*start_entity);
                let ee = decode_beam_attachment(*end_entity);
                let start = point(se.0, se.1).unwrap_or(Vec3::ZERO);
                let end = point(ee.0, ee.1).unwrap_or(start);
                self.beams.push(Self::from_params(
                    BeamShape::Segment {
                        start,
                        end,
                        start_ent: Some(se),
                        end_ent: Some(ee),
                    },
                    now,
                    beam,
                    seed,
                ));
            }
            TempEffect::BeamFollow {
                entity,
                sprite,
                life,
                width,
                color,
                brightness,
            } => {
                let ent = decode_beam_attachment(*entity);
                let pts = point(ent.0, ent.1).into_iter().collect();
                let mut b = Self::base_beam(
                    BeamShape::FollowTrail {
                        entity: ent,
                        points: pts,
                    },
                    now,
                    now + f64::from(*life).max(1.0) * 0.1,
                    seed,
                );
                b.width = te_beam_width(*width);
                b.color = [
                    f32::from(color[0]) / 255.0,
                    f32::from(color[1]) / 255.0,
                    f32::from(color[2]) / 255.0,
                    (f32::from(*brightness) / 255.0).max(0.1),
                ];
                b.model = *sprite;
                b.fades = true;
                self.beams.push(b);
            }
            TempEffect::BeamTorus {
                center,
                axis_radius,
                beam,
            }
            | TempEffect::BeamDisk {
                center,
                axis_radius,
                beam,
            }
            | TempEffect::BeamCylinder {
                center,
                axis_radius,
                beam,
            } => {
                let mode = match effect {
                    TempEffect::BeamTorus { .. } => RingMode::Torus,
                    TempEffect::BeamDisk { .. } => RingMode::Disk,
                    _ => RingMode::Cylinder,
                };
                let mut b = Self::from_params(
                    BeamShape::Ring {
                        center: *center,
                        axis_radius: *axis_radius,
                        mode,
                    },
                    now,
                    beam,
                    seed,
                );
                b.fades = true;
                self.beams.push(b);
            }
            TempEffect::BeamRing {
                start_entity,
                end_entity,
                beam,
            } => {
                let sa = decode_beam_attachment(*start_entity);
                let eb = decode_beam_attachment(*end_entity);
                let a = point(sa.0, sa.1).unwrap_or(Vec3::ZERO);
                let b_pos = point(eb.0, eb.1).unwrap_or(a + Vec3::X * 32.0);
                let mid = (a + b_pos) * 0.5;
                let rad = ((b_pos - a).length() * 0.5).max(8.0);
                let mut b = Self::from_params(
                    BeamShape::Ring {
                        center: mid,
                        axis_radius: Vec3::new(0.0, 0.0, rad),
                        mode: RingMode::EntityRing,
                    },
                    now,
                    beam,
                    seed,
                );
                b.fades = true;
                self.beams.push(b);
            }
            TempEffect::Lightning {
                start,
                end,
                life,
                width,
                amplitude,
                sprite,
            } => {
                // `TE_LIGHTNING`: white, full brightness, scroll speed 1.
                let mut b = Self::base_beam(
                    BeamShape::Segment {
                        start: *start,
                        end: *end,
                        start_ent: None,
                        end_ent: None,
                    },
                    now,
                    now + f64::from(*life).max(1.0) * 0.1,
                    seed,
                );
                b.width = te_beam_width(*width);
                b.amplitude = f32::from(*amplitude) * 0.01;
                b.model = *sprite;
                b.scroll_speed = 1.0;
                self.beams.push(b);
            }
            TempEffect::BeamSprite {
                start,
                end,
                beam_sprite,
                ..
            } => {
                let mut b = Self::base_beam(
                    BeamShape::Segment {
                        start: *start,
                        end: *end,
                        start_ent: None,
                        end_ent: None,
                    },
                    now,
                    now + 0.25,
                    seed,
                );
                b.width = 2.0;
                b.model = *beam_sprite;
                self.beams.push(b);
            }
            TempEffect::Tracer { start, end } => {
                // `RandomLong(-10, 9)`, derived from the effect seed (deterministic).
                let span = (TRACER_OFFSET_JITTER.1 - TRACER_OFFSET_JITTER.0 + 1) as u32;
                let jitter = TRACER_OFFSET_JITTER.0
                    + (seed.wrapping_mul(2_654_435_761).rotate_left(11) % span) as i32;
                self.spawn_tracer(now, *start, *end, jitter);
            }
            _ => {}
        }
    }

    pub fn step(&mut self, now: f64, point: &mut dyn FnMut(u16, u8) -> Option<Vec3>) {
        self.beams.retain_mut(|b| {
            if now >= b.die {
                return false;
            }
            match &mut b.shape {
                BeamShape::Segment {
                    start,
                    end,
                    start_ent,
                    end_ent,
                } => {
                    if let Some((se, sa)) = *start_ent
                        && let Some(p) = point(se, sa)
                    {
                        *start = p;
                    }
                    if let Some((ee, ea)) = *end_ent
                        && let Some(p) = point(ee, ea)
                    {
                        *end = p;
                    }
                }
                BeamShape::FollowTrail { entity, points } => {
                    if let Some(p) = point(entity.0, entity.1)
                        && points
                            .last()
                            .is_none_or(|last| last.distance_squared(p) > 4.0)
                    {
                        if points.len() >= 32 {
                            points.remove(0);
                        }
                        points.push(p);
                    }
                }
                BeamShape::Tracer { org, vel, last } => {
                    let dt = (now - *last).max(0.0) as f32;
                    *org += *vel * dt;
                    *last = now;
                }
                BeamShape::Ring { .. } => {}
            }
            true
        });
    }

    pub fn emit_fx(&self, now: f64, out: &mut Vec<FxBeam>) {
        for b in &self.beams {
            let total = (b.die - b.born).max(0.01);
            let frac = if b.fades {
                (1.0 - (now - b.born) / total).clamp(0.0, 1.0) as f32
            } else {
                1.0
            };
            let mut color = b.color;
            color[3] *= frac;
            let age = (now - b.born) as f32;
            let tex = if b.model == 0 {
                FxTex::White
            } else {
                FxTex::Model(b.model)
            };
            let frame = b.start_frame + age * b.frame_rate;
            let scroll = (now as f32 * b.scroll_speed).fract();
            let mk = |start: Vec3, end: Vec3, v0: f32, v1: f32, color: [f32; 4]| FxBeam {
                start,
                end,
                width: b.width,
                color,
                color_end: color,
                additive: b.additive,
                tex,
                frame,
                v0,
                v1,
                entity: false,
                solid: false,
            };
            match &b.shape {
                BeamShape::Segment { start, end, .. } => {
                    // The noise pattern re-rolls ~30 times a second like the retail per-frame noise.
                    let pieces = build_beam_pieces(&BeamGeomSpec {
                        start: *start,
                        end: *end,
                        amplitude: b.amplitude,
                        scroll,
                        flags: 0,
                        seed: b.seed.wrapping_add((now * 30.0) as u32),
                    });
                    for p in pieces {
                        out.push(mk(p.start, p.end, p.v0, p.v1, color));
                    }
                }
                BeamShape::Ring {
                    center,
                    axis_radius,
                    mode,
                } => {
                    let progress = ((now - b.born) / total).clamp(0.0, 1.0) as f32;
                    let max_r = axis_radius.length().max(16.0);
                    let cur_r = match mode {
                        RingMode::EntityRing => max_r,
                        _ => 4.0 + (max_r - 4.0) * progress,
                    };
                    let segs = 24usize;
                    let circumference = std::f32::consts::TAU * cur_r;
                    let v_span = beam_v_span(circumference);
                    for i in 0..segs {
                        let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
                        let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
                        let p0 = *center + Vec3::new(a0.cos() * cur_r, a0.sin() * cur_r, 0.0);
                        let p1 = *center + Vec3::new(a1.cos() * cur_r, a1.sin() * cur_r, 0.0);
                        out.push(mk(
                            p0,
                            p1,
                            scroll + v_span * i as f32 / segs as f32,
                            scroll + v_span * (i + 1) as f32 / segs as f32,
                            color,
                        ));
                    }
                }
                BeamShape::FollowTrail { points, .. } => {
                    let n = points.len().saturating_sub(1).max(1) as f32;
                    for (i, w) in points.windows(2).enumerate() {
                        out.push(mk(w[0], w[1], i as f32 / n, (i + 1) as f32 / n, color));
                    }
                }
                BeamShape::Tracer { org, vel, .. } => {
                    // `CL_DrawTracers`: the streak runs from the particle along its velocity for
                    // `tracerlength * 0.1` seconds, shortened to `(die - now) * tracerlength` in
                    // the last tenth of a second.
                    let remaining = (b.die - now) as f32;
                    let dt = if remaining <= 0.1 {
                        remaining * self.tracer.length
                    } else {
                        self.tracer.length * 0.1
                    };
                    let mut beam = mk(*org, *org + *vel * dt, 0.0, 1.0, color);
                    beam.tex = FxTex::Dot;
                    // The tail is black: an additive streak fades in towards its head.
                    beam.color = [0.0, 0.0, 0.0, 1.0];
                    out.push(beam);
                }
            }
        }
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
        // 100 units at 12 units per division, textured with the lightning sprite.
        assert_eq!(out.len(), 9);
        assert!(out.iter().all(|b| b.tex == FxTex::Model(1)));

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
        bs.kill_entity_beams(7);
        assert_eq!(bs.len(), 1);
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
        bs.emit_fx(0.25, &mut a);
        // speed byte 10 = 1.0 V per second: scroll fract(0.25).
        assert!((a[0].v0 - 0.25).abs() < 1e-5);
        // frame = start_frame + age * frame_rate.
        assert!((a[0].frame - 4.5).abs() < 1e-4);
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
        // TE_KILLBEAM carries the same raw field and kills by the masked entity.
        bs.spawn_from_temp_effect(
            1.2,
            &TempEffect::KillBeam {
                entity: (1 << 12) | 4,
            },
            &mut moved,
        );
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
