//! The client's particles, debug lines and beams (`TE_BEAM*` / `TE_KILLBEAM`), which give
//! geometry to [`FxRenderer`].
//!
//! [`FxRenderer`]: crate::render::fx_renderer::FxRenderer

use cs_clientcore::tempents::{FxRandom, ParticleEffect};
use cs_proto48::tempent::{BeamParams, TempEffect};
use glam::Vec3;

use crate::render::beam_geom::decode_beam_attachment;
use crate::render::beam_shape::{BeamKind, BeamShape};
use crate::render::fx_renderer::{FxBeam, FxPoint, FxTex};

pub mod retail;

use retail::{ParticleFrame, RetailParticles};

/// Debug lines kept at once.
const MAX_LINES: usize = 4096;

/// A line drawn for some seconds (`TE_LINE`, `TE_BOX`).
#[derive(Debug, Clone)]
struct DebugLine {
    start: Vec3,
    end: Vec3,
    color: [f32; 3],
    born: f64,
    die: f64,
}

#[derive(Debug, Clone)]
pub struct ParticleSystem {
    lines: Vec<DebugLine>,
    /// Everything a shot, a hit or an explosion throws.
    retail: RetailParticles,
    tracer: TracerParams,
    /// Where the last frame was seen from: an impact far away throws fewer grains.
    eye: Vec3,
    /// Client time of the last [`Self::draw_retail`].
    last_drawn: Option<f64>,
    rng: FxRandom,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticleSystem {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            retail: RetailParticles::default(),
            tracer: TracerParams::default(),
            eye: Vec3::ZERO,
            last_drawn: None,
            rng: FxRandom::new(0x5EED_C516_9E37_79B9),
        }
    }

    pub fn seed(&mut self, seed: u64) {
        self.rng = FxRandom::new(seed);
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.retail.clear();
        self.last_drawn = None;
    }

    pub fn len(&self) -> usize {
        self.lines.len() + self.retail.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.retail.is_empty()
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
            } => self.add_line(now, [start, end], color, life),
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
                            self.add_line(now, [corner(a), corner(a | bit)], color, life);
                        }
                    }
                }
            }
            _ => self
                .retail
                .spawn(now, effect, self.eye, &self.tracer, &mut self.rng),
        }
    }

    fn add_line(&mut self, now: f64, [start, end]: [Vec3; 2], color: [u8; 3], life: f32) {
        if self.lines.len() >= MAX_LINES {
            self.lines.remove(0);
        }
        self.lines.push(DebugLine {
            start,
            end,
            color: color.map(|v| f32::from(v) / 255.0),
            born: now,
            die: now + f64::from(life.max(0.1)),
        });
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

    /// Takes away the debug lines whose time is over.
    pub fn step(&mut self, now: f64) {
        self.lines.retain(|l| now < l.die);
    }

    /// The debug lines.
    pub fn emit_fx(&self, now: f64, beams: &mut Vec<FxBeam>) {
        for l in &self.lines {
            let total = (l.die - l.born).max(0.01);
            let left = (1.0 - (now - l.born) / total).clamp(0.0, 1.0) as f32;
            let [r, g, b] = l.color;
            beams.push(FxBeam::flat(l.start, l.end, 1.2, [r, g, b, left], true));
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
    fn particles_and_debug_lines_live_and_go() {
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
        ps.spawn_effect(
            1.0,
            &ParticleEffect::Box {
                min: Vec3::ZERO,
                max: Vec3::ONE,
                life: 1.0,
                color: [255, 0, 0],
            },
        );
        assert_eq!(ps.len(), 35);

        let grey = |i: u8| [i; 3];
        let mut beams = Vec::new();
        let mut points = Vec::new();
        ps.draw_retail(1.0, 800.0, &grey, &mut beams, &mut points);
        assert_eq!((beams.len(), points.len()), (12, 11));
        beams.clear();
        ps.emit_fx(1.5, &mut beams);
        assert_eq!(beams.len(), 12);
        assert_eq!(beams[0].color, [1.0, 0.0, 0.0, 0.5]);

        ps.step(5.0);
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
