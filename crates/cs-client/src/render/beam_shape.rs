//! The outline of a beam as the original builds it every frame (`hw.dll` `0x101e95d0`): a row of
//! points that noise pushes aside, each widened across the way the beam runs on the screen.

use std::f32::consts::TAU;
use std::f64::consts::PI;

use cs_clientcore::tempents::FxRandom;
use glam::{Vec2, Vec3};

use crate::render::beam_geom::{BEAM_FSHADEIN, BEAM_FSHADEOUT, BEAM_FSINE};
use crate::render::fx_renderer::{FxBeam, FxDrawParams};

/// What a beam runs along (`TE_BEAM*`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BeamKind {
    /// From the start to the end.
    Line,
    /// Circles around the start that grow with the time; the end is only looked at for its height
    /// above the start, which is how far they grow in a second at speed 1.
    Torus,
    Disk,
    Cylinder,
    /// A circle through the start and the end.
    Ring,
    /// One piece of the trail behind an entity. The side it starts with is the one the piece
    /// before it, from `before` to the start, has ended with. `fade` is the brightness of the ends.
    Trail {
        before: Option<Vec3>,
        fade: [f32; 2],
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeamShape {
    pub kind: BeamKind,
    /// `BEAM_FSINE`, `BEAM_FSHADEIN` and `BEAM_FSHADEOUT`; they work on a line only.
    pub flags: u8,
    /// How far the noise reaches (the byte of the message / 100).
    pub amplitude: f32,
    pub speed: f32,
    /// `speed` * the time the beam was made at, and one more for each second it has been drawn.
    pub freq: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeamVertex {
    pub position: Vec3,
    pub uv: [f32; 2],
    /// Multiplies the colour of the beam.
    pub brightness: f32,
}

/// How the vertices of a beam form its surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeamSurface {
    /// Four vertices for each piece.
    Quads,
    /// Two vertices for each edge between two pieces.
    Strip,
}

impl BeamSurface {
    /// The corners of the pieces, two triangles each, cut like the driver cuts a four-cornered
    /// piece: from its first corner to the one across. The last corner is the vertex that gives a
    /// solid beam its one colour (`GL_FLAT`).
    pub fn pieces(self, vertices: &[BeamVertex]) -> impl Iterator<Item = [BeamVertex; 6]> + '_ {
        let step = match self {
            Self::Quads => 4,
            Self::Strip => 2,
        };
        vertices.windows(4).step_by(step).map(move |v| match self {
            Self::Quads => [v[0], v[1], v[2], v[0], v[2], v[3]],
            Self::Strip => [v[0], v[1], v[3], v[2], v[0], v[3]],
        })
    }
}

/// The numbers that push the points aside, new ones for each beam in each frame.
struct Noise([f32; 129]);

impl Noise {
    /// `amplitude` 0 leaves them all at 0.
    fn new(amplitude: f32, sine: bool, random: &mut FxRandom) -> Self {
        let mut noise = Self([0.0; 129]);
        if amplitude == 0.0 {
            return noise;
        }
        if sine {
            let mut angle = 0.0f32;
            for value in &mut noise.0[..128] {
                *value = f64::from(angle).sin() as f32;
                angle += TAU / 256.0;
            }
        } else {
            noise.roll(random);
        }
        noise
    }

    /// Both ends stay; each half is split again and again, and moves half as far each time.
    fn roll(&mut self, random: &mut FxRandom) {
        fn split(row: &mut [f32], random: &mut FxRandom) {
            let n = row.len() - 1;
            row[n / 2] = (row[0] + row[n]) * 0.5 + random.float(-0.125, 0.125) * n as f32;
            if n > 2 {
                split(&mut row[n / 2..], random);
                split(&mut row[..=n / 2], random);
            }
        }
        split(&mut self.0, random);
    }

    /// `index` counts in 65536ths.
    fn at(&self, index: i32) -> f32 {
        self.0[(index >> 16 & 0x7F) as usize]
    }
}

/// The picture the beam is widened for.
struct Screen<'a> {
    view: &'a FxDrawParams,
    /// Where the point before was.
    last: Vec2,
}

impl Screen<'_> {
    fn project(&self, p: Vec3) -> Vec2 {
        let c = self.view.view_proj * p.extend(1.0);
        let k = if c.w != 0.0 { 1.0 / c.w } else { 1.0 };
        Vec2::new(c.x * k, c.y * k)
    }

    /// Across the way from the last point to `p`; also for points behind the eye.
    fn side(&self, p: Vec3) -> Vec3 {
        let way = (self.project(p) - self.last).normalize_or_zero();
        self.view.cam_up * way.x - self.view.cam_right * way.y
    }

    /// [`side`](Self::side), after which `p` is the last point.
    fn step(&mut self, p: Vec3) -> Vec3 {
        let side = self.side(p);
        self.last = self.project(p);
        side
    }

    fn push(&self, p: Vec3, up: f32, right: f64) -> Vec3 {
        p + self.view.cam_up * up + self.view.cam_right * right as f32
    }
}

/// Into how many pieces a beam of this length is cut.
fn segments(length: f32, amplitude: f32) -> i32 {
    let per_unit = if amplitude < 0.5 { 0.075 } else { 0.25 };
    (f64::from(length) * per_unit + 3.0) as i32
}

/// How often the picture of the beam fits on this length, at least half of it.
fn picture_length(length: f64) -> f32 {
    ((length * 0.01) as f32).max(0.5)
}

/// Appends the vertices of `beam` in the order of the original.
pub fn beam_vertices(
    beam: &FxBeam,
    shape: &BeamShape,
    view: &FxDrawParams,
    random: &mut FxRandom,
    out: &mut Vec<BeamVertex>,
) -> BeamSurface {
    let mut noise = Noise::new(shape.amplitude, shape.flags & BEAM_FSINE != 0, random);
    let mut screen = Screen {
        view,
        last: Vec2::ZERO,
    };
    screen.last = screen.project(beam.start);
    match shape.kind {
        BeamKind::Line => {
            line(beam, shape, &noise, screen, out);
            BeamSurface::Quads
        }
        BeamKind::Trail { before, fade } => {
            trail(beam, before, fade, screen, out);
            BeamSurface::Quads
        }
        BeamKind::Torus | BeamKind::Disk | BeamKind::Cylinder => {
            wave(beam, shape, &noise, screen, out);
            BeamSurface::Strip
        }
        BeamKind::Ring => {
            ring(beam, shape, &mut noise, random, screen, out);
            BeamSurface::Strip
        }
    }
}

/// The box the original looks for in the picture before it draws the beam; `None` for the kinds
/// it always draws. Of a line it is the box of the two ends (`0x101e9480`), of a ring one around
/// the circle that is only as high as the noise reaches (`0x101ec460`).
pub fn cull_box(beam: &FxBeam) -> Option<(Vec3, Vec3)> {
    let shape = beam.shape.as_ref()?;
    match shape.kind {
        BeamKind::Line => Some(line_box(beam.start, beam.end)),
        BeamKind::Ring => {
            let delta = beam.end - beam.start;
            let picture = picture_length(f64::from(delta.length()) * PI);
            let half = delta * 0.5;
            let radius = half.length();
            let reach = Vec3::new(radius, radius, picture * shape.amplitude * 0.125);
            let center = beam.start + half;
            Some((center - reach, center + reach))
        }
        BeamKind::Torus | BeamKind::Disk | BeamKind::Cylinder | BeamKind::Trail { .. } => None,
    }
}

/// The box of two points, 1 unit thick where it would be flat (`0x101e9480`).
pub fn line_box(start: Vec3, end: Vec3) -> (Vec3, Vec3) {
    let (mins, mut maxs) = (start.min(end), start.max(end));
    for axis in 0..3 {
        if mins[axis] == maxs[axis] {
            maxs[axis] += 1.0;
        }
    }
    (mins, maxs)
}

/// `0x101ecb60`.
fn line(
    beam: &FxBeam,
    shape: &BeamShape,
    noise: &Noise,
    mut screen: Screen<'_>,
    out: &mut Vec<BeamVertex>,
) {
    let delta = beam.end - beam.start;
    let length = delta.length();
    let mut n = segments(length, shape.amplitude).min(128);
    let div = (1.0 / f64::from(n - 1)) as f32;
    let picture = picture_length(f64::from(length));
    let v_step = div * picture;
    let sine = shape.flags & BEAM_FSINE != 0;
    let mut scale = picture * shape.amplitude;
    if sine {
        // A short beam gets more pieces, but they are not made shorter: it runs on past its end.
        n = n.max(16);
        scale = 100.0 * shape.amplitude;
    }
    let turns = f64::from(n) * 0.1;
    let noise_step = (div * 128.0 * 65536.0) as i32;
    let mut noise_index = if sine { 0 } else { noise_step };

    let mut v = shape.freq * shape.speed % 1.0;
    let side = screen.side(beam.start + delta * div) * beam.width;
    let mut edge = [beam.start + side, beam.start - side];
    let mut brightness = if shape.flags & BEAM_FSHADEIN != 0 {
        0.0
    } else {
        1.0
    };
    let mut add = |position: Vec3, u: f32, v: f32, brightness: f32| {
        out.push(BeamVertex {
            position,
            uv: [u, v],
            brightness,
        });
    };
    for i in 1..n {
        let frac = i as f32 * div;
        add(edge[0], 0.0, v, brightness);
        add(edge[1], 1.0, v, brightness);
        if shape.flags & BEAM_FSHADEIN != 0 {
            brightness = frac;
        } else if shape.flags & BEAM_FSHADEOUT != 0 {
            brightness = 1.0 - frac;
        }
        let mut p = beam.start + delta * frac;
        if scale != 0.0 {
            let reach = scale * noise.at(noise_index);
            let angle = f64::from(frac) * PI;
            let freq = f64::from(shape.freq);
            p = if sine {
                let (sin, cos) = (angle * turns + freq).sin_cos();
                screen.push(p, (sin * f64::from(reach)) as f32, cos * f64::from(reach))
            } else {
                screen.push(p, reach, (angle * 3.0 + freq).cos() * f64::from(reach))
            };
        }
        let side = screen.step(p) * beam.width;
        edge = [p + side, p - side];
        v += v_step;
        add(edge[1], 1.0, v, brightness);
        add(edge[0], 0.0, v, brightness);
        noise_index = noise_index.wrapping_add(noise_step);
        v %= 1.0;
    }
}

/// `0x101eb7d0`.
fn trail(
    beam: &FxBeam,
    before: Option<Vec3>,
    fade: [f32; 2],
    screen: Screen<'_>,
    out: &mut Vec<BeamVertex>,
) {
    let side = screen.side(beam.end) * beam.width;
    let first = match before {
        None => side,
        Some(before) => {
            let screen = Screen {
                last: screen.project(before),
                ..screen
            };
            screen.side(beam.start) * beam.width
        }
    };
    let corners = [
        (beam.start + first, [0.0, 0.0], fade[0]),
        (beam.start - first, [1.0, 0.0], fade[0]),
        (beam.end - side, [1.0, 1.0], fade[1]),
        (beam.end + side, [0.0, 1.0], fade[1]),
    ];
    out.extend(corners.map(|(position, uv, brightness)| BeamVertex {
        position,
        uv,
        brightness,
    }));
}

/// The three that grow: `0x101ed2c0` and two cases of `0x101e95d0`.
fn wave(
    beam: &FxBeam,
    shape: &BeamShape,
    noise: &Noise,
    mut screen: Screen<'_>,
    out: &mut Vec<BeamVertex>,
) {
    let length = (beam.end - beam.start).length();
    let n = segments(length, shape.amplitude).min(128);
    let div = (1.0 / f64::from(n - 1)) as f32;
    let picture = picture_length(f64::from(length));
    let v_step = div * picture;
    let mut v = shape.freq * shape.speed % 1.0;
    let height = beam.end.z - beam.start.z;
    let around = |i: i32, radius: f32, z: f32| {
        let (sin, cos) = (f64::from(i as f32 * div) * PI * 2.0).sin_cos();
        let radius = f64::from(radius);
        beam.start + Vec3::new((sin * radius) as f32, (cos * radius) as f32, z)
    };
    let radius = shape.freq * height;
    let mut add = |position: Vec3, u: f32, v: f32, brightness: f32| {
        out.push(BeamVertex {
            position,
            uv: [u, v],
            brightness,
        });
    };
    match shape.kind {
        BeamKind::Disk => {
            for i in 0..n {
                add(beam.start, 1.0, v, 1.0);
                add(around(i, radius, 0.0), 0.0, v, 1.0);
                v = (v + v_step) % 1.0;
            }
        }
        BeamKind::Cylinder => {
            let outer = shape.freq * (height + beam.width);
            for i in 0..n {
                add(around(i, radius, beam.width), 1.0, v, 0.0);
                add(around(i, outer, -beam.width), 0.0, v, 1.0);
                v = (v + v_step) % 1.0;
            }
        }
        _ => {
            let scale = picture * shape.amplitude;
            let noise_step = (div * 128.0 * 65536.0) as i32;
            for i in 0..=n {
                let reach = scale * noise.at(noise_step.wrapping_mul(i));
                let angle = f64::from(i as f32 * div) * PI * 3.0 + f64::from(shape.freq);
                let p = around(i, radius, 0.0);
                let p = screen.push(p, reach, angle.cos() * f64::from(reach));
                let side = screen.step(p) * beam.width;
                if i > 0 {
                    v += v_step;
                    add(p - side, 1.0, v, 1.0);
                    add(p + side, 0.0, v, 1.0);
                }
                v %= 1.0;
            }
        }
    }
}

/// `0x101ec460`.
fn ring(
    beam: &FxBeam,
    shape: &BeamShape,
    noise: &mut Noise,
    random: &mut FxRandom,
    mut screen: Screen<'_>,
    out: &mut Vec<BeamVertex>,
) {
    let delta = beam.end - beam.start;
    let length = delta.length();
    let n = ((f64::from(segments(length, shape.amplitude)) * PI) as i32).min(1024);
    let div = (1.0 / f64::from(n - 1)) as f32;
    let picture = picture_length(f64::from(length) * PI);
    let v_step = div * picture * 0.125;
    let mut v = shape.freq * shape.speed % 1.0;
    let scale = picture * shape.amplitude * 0.125;
    let noise_step = 8 * (div * 128.0 * 65536.0) as i32;

    let x_axis = delta * 0.5;
    let center = beam.start + x_axis;
    let y_axis = Vec3::new(x_axis.y, -x_axis.x, 0.0).normalize_or_zero() * x_axis.length();
    for i in 0..=n {
        let frac = f64::from(i as f32 * div);
        let (sin, cos) = (frac * PI * 2.0).sin_cos();
        let reach = scale * noise.at(noise_step.wrapping_mul(i));
        let p = y_axis * cos as f32 + x_axis * sin as f32 + center;
        let angle = frac * PI * 3.0 * 8.0 + f64::from(shape.freq);
        let p = screen.push(p, reach, angle.cos() * f64::from(reach));
        let side = screen.step(p) * beam.width;
        if i > 0 {
            v += v_step;
            for (position, u) in [(p - side, 1.0), (p + side, 0.0)] {
                out.push(BeamVertex {
                    position,
                    uv: [u, v],
                    brightness: 1.0,
                });
            }
        }
        v %= 1.0;
        if shape.amplitude != 0.0 && (i + 1) % (n / 8) == 0 {
            noise.roll(random);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A beam as the original makes it: `picked` are its first, middle and last vertex (position,
    /// picture, brightness). They come from running the functions of `hw.dll` build 10210 with
    /// this eye and with [`FxRandom::default`] for the random numbers.
    struct Case {
        name: &'static str,
        kind: BeamKind,
        ends: [[f32; 3]; 2],
        width: f32,
        amplitude: f32,
        speed: f32,
        clock: [f64; 2],
        flags: u8,
        count: usize,
        picked: [[f32; 6]; 3],
    }

    const CASES: &[Case] = &[
        Case {
            name: "plain",
            kind: BeamKind::Line,
            ends: [[300.0, 150.0, 10.0], [520.0, 420.0, 90.0]],
            width: 2.0,
            amplitude: 0.0,
            speed: 1.0,
            clock: [37.25, 0.0125],
            flags: 0x00,
            count: 112,
            picked: [
                [298.876_62, 151.171_14, 8.831_041, 0.0, 0.262_500_76, 1.0],
                [408.876_62, 286.171_14, 48.831_043, 0.0, 0.049_257_517, 1.0],
                [518.876_65, 421.171_14, 88.831_03, 0.0, 0.836_014_3, 1.0],
            ],
        },
        Case {
            name: "short",
            kind: BeamKind::Line,
            ends: [[300.0, 150.0, 10.0], [302.0, 151.0, 12.0]],
            width: 1.0,
            amplitude: 0.0,
            speed: 0.0,
            clock: [37.25, 0.0125],
            flags: 0x00,
            count: 8,
            picked: [
                [299.436_4, 150.824_37, 10.052_576, 0.0, 0.0, 1.0],
                [300.436_4, 151.324_37, 11.052_576, 0.0, 0.25, 1.0],
                [301.436_4, 151.824_37, 12.052_589, 0.0, 0.5, 1.0],
            ],
        },
        Case {
            name: "noise",
            kind: BeamKind::Line,
            ends: [[300.0, 150.0, 10.0], [520.0, 420.0, 90.0]],
            width: 2.0,
            amplitude: 0.2,
            speed: 3.0,
            clock: [37.25, 0.0125],
            flags: 0x00,
            count: 112,
            picked: [
                [298.876_62, 151.171_14, 8.831_041, 0.0, 0.287_475_6, 1.0],
                [412.876_1, 276.710_36, 38.714_607, 0.0, 0.074_232_34, 1.0],
                [518.828_55, 421.336_73, 89.092_71, 0.0, 0.860_989_1, 1.0],
            ],
        },
        Case {
            name: "noise_big",
            kind: BeamKind::Line,
            ends: [[300.0, 150.0, 10.0], [520.0, 420.0, 90.0]],
            width: 1.5,
            amplitude: 0.75,
            speed: 0.0,
            clock: [37.25, 0.0125],
            flags: 0x00,
            count: 364,
            picked: [
                [299.157_47, 150.878_36, 9.123_273, 0.0, 0.0, 1.0],
                [403.821_4, 283.635_38, 14.284_349, 1.0, 0.806_391_66, 1.0],
                [519.117_9, 420.979_3, 89.243_21, 0.0, 0.573_514, 1.0],
            ],
        },
        Case {
            name: "sine",
            kind: BeamKind::Line,
            ends: [[300.0, 150.0, 10.0], [520.0, 420.0, 90.0]],
            width: 2.0,
            amplitude: 0.1,
            speed: 3.0,
            clock: [37.25, 0.0125],
            flags: 0x10,
            count: 112,
            picked: [
                [298.876_62, 151.171_14, 8.831_041, 0.0, 0.287_475_6, 1.0],
                [404.238_04, 292.259, 47.382_545, 0.0, 0.074_232_34, 1.0],
                [519.497_4, 420.493_96, 89.395_874, 0.0, 0.860_989_1, 1.0],
            ],
        },
        Case {
            name: "both",
            kind: BeamKind::Line,
            ends: [[300.0, 150.0, 10.0], [520.0, 420.0, 90.0]],
            width: 2.0,
            amplitude: 0.0,
            speed: 1.0,
            clock: [37.25, 0.0125],
            flags: 0xC0,
            count: 112,
            picked: [
                [298.876_62, 151.171_14, 8.831_041, 0.0, 0.262_500_76, 0.0],
                [408.876_62, 286.171_14, 48.831_043, 0.0, 0.049_257_517, 0.5],
                [518.876_65, 421.171_14, 88.831_03, 0.0, 0.836_014_3, 1.0],
            ],
        },
        Case {
            name: "solid_in",
            kind: BeamKind::Line,
            ends: [[300.0, 150.0, 10.0], [520.0, 420.0, 90.0]],
            width: 2.0,
            amplitude: 0.0,
            speed: 1.0,
            clock: [37.25, 0.0125],
            flags: 0x60,
            count: 112,
            picked: [
                [298.876_62, 151.171_14, 8.831_041, 0.0, 0.262_500_76, 0.0],
                [408.876_62, 286.171_14, 48.831_043, 0.0, 0.049_257_517, 0.5],
                [518.876_65, 421.171_14, 88.831_03, 0.0, 0.836_014_3, 1.0],
            ],
        },
        Case {
            name: "behind",
            kind: BeamKind::Line,
            ends: [[-50.0, -40.0, 0.0], [520.0, 420.0, 90.0]],
            width: 2.0,
            amplitude: 0.05,
            speed: 1.0,
            clock: [37.25, 0.0125],
            flags: 0x00,
            count: 228,
            picked: [
                [
                    -50.823_498,
                    -38.461_69,
                    0.977_470_46,
                    0.0,
                    0.262_500_76,
                    1.0,
                ],
                [241.283_74, 190.256_09, 40.539_246, 1.0, 1.017_085_9, 1.0],
                [518.943_54, 421.66, 90.408_17, 0.0, 0.642_202_6, 1.0],
            ],
        },
        Case {
            name: "torus_noise",
            kind: BeamKind::Torus,
            ends: [[300.0, 150.0, 10.0], [300.0, 150.0, 510.0]],
            width: 12.0,
            amplitude: 0.3,
            speed: 1.0,
            clock: [37.25, 0.0125],
            flags: 0x00,
            count: 80,
            picked: [
                [
                    3_286.786_9,
                    18_538.387,
                    -1.526_815_4,
                    1.0,
                    0.390_705_88,
                    1.0,
                ],
                [-4163.596, -17_945.182, -23.022_12, 1.0, 0.954_808_5, 1.0],
                [3290.619, 18_541.623, 21.948_704, 0.0, 0.390_706_06, 1.0],
            ],
        },
        Case {
            name: "disk",
            kind: BeamKind::Disk,
            ends: [[300.0, 150.0, 10.0], [300.0, 150.0, 510.0]],
            width: 12.0,
            amplitude: 0.0,
            speed: 0.0,
            clock: [37.25, 0.4],
            flags: 0x00,
            count: 80,
            picked: [
                [300.0, 150.0, 10.0, 1.0, 0.0, 1.0],
                [300.0, 150.0, 10.0, 1.0, 0.564_102_7, 1.0],
                [300.0, 350.0, 10.0, 0.0, 0.000_000_238_418_58, 1.0],
            ],
        },
        Case {
            name: "cylinder",
            kind: BeamKind::Cylinder,
            ends: [[300.0, 150.0, 10.0], [300.0, 150.0, 510.0]],
            width: 12.0,
            amplitude: 0.0,
            speed: 0.0,
            clock: [37.25, 0.4],
            flags: 0x00,
            count: 80,
            picked: [
                [300.0, 350.0, 22.0, 1.0, 0.0, 0.0],
                [283.906_65, -49.351_463, 22.0, 1.0, 0.564_102_7, 0.0],
                [300.0, 354.8, -2.0, 0.0, 0.000_000_238_418_58, 1.0],
            ],
        },
        Case {
            name: "ring_noise",
            kind: BeamKind::Ring,
            ends: [[300.0, 150.0, 10.0], [520.0, 420.0, 90.0]],
            width: 2.0,
            amplitude: 0.2,
            speed: 1.0,
            clock: [37.25, 0.0125],
            flags: 0x00,
            count: 182,
            picked: [
                [556.289_37, 181.693_68, 54.117_035, 1.0, 0.278_093_16, 1.0],
                [265.364_2, 386.365_5, 47.018_467, 0.0, 0.979_751, 1.0],
                [555.530_76, 182.102_57, 52.296_65, 0.0, 0.681_408_8, 1.0],
            ],
        },
    ];

    fn eye() -> FxDrawParams {
        let view_proj = [
            0.430_182_34,
            0.204_373_54,
            0.802_818_06,
            0.801_251_6,
            -0.614_364,
            0.143_103_9,
            0.562_139_3,
            0.561_042_4,
            0.0,
            1.173_777_1,
            -0.208_318_16,
            -0.207_911_69,
            -16.589_104,
            -34.394_97,
            1.456_329_5,
            9.445_683,
        ];
        FxDrawParams {
            view_proj: glam::Mat4::from_cols_array(&view_proj),
            cam_pos: Vec3::ZERO,
            cam_up: Vec3::new(0.170_311_29, 0.119_253_25, 0.978_147_6),
            cam_right: Vec3::new(0.573_576_45, -0.819_152_06, 0.0),
            gamma: 2.5,
            texgamma: 2.0,
            brightness: 1.0,
            software_mode: false,
            fog: None,
        }
    }

    #[test]
    fn a_line_and_a_ring_have_a_box_to_look_for() {
        let of = |kind, amplitude| {
            let shape = BeamShape {
                kind,
                flags: 0,
                amplitude,
                speed: 0.0,
                freq: 0.0,
            };
            cull_box(&FxBeam {
                shape: Some(shape),
                ..FxBeam::flat(
                    Vec3::new(400.0, 10.0, 5.0),
                    Vec3::new(0.0, 310.0, 5.0),
                    1.0,
                    [1.0; 4],
                    true,
                )
            })
        };
        // Flat in z, so 1 unit is added there.
        let line = (Vec3::new(0.0, 10.0, 5.0), Vec3::new(400.0, 310.0, 6.0));
        assert_eq!(of(BeamKind::Line, 4.0), Some(line));
        // 500 long: a radius of 250 around the middle, and `500 * PI / 100 * 4 / 8` high.
        let (mins, maxs) = of(BeamKind::Ring, 4.0).unwrap();
        let reach = Vec3::new(250.0, 250.0, 2.5 * std::f32::consts::PI);
        let center = Vec3::new(200.0, 160.0, 5.0);
        assert!((mins - (center - reach)).length() < 1e-3, "{mins}");
        assert!((maxs - (center + reach)).length() < 1e-3, "{maxs}");
        let trail = BeamKind::Trail {
            before: None,
            fade: [1.0; 2],
        };
        for kind in [BeamKind::Torus, BeamKind::Disk, BeamKind::Cylinder, trail] {
            assert_eq!(of(kind, 4.0), None);
        }
        assert_eq!(cull_box(&FxBeam::default()), None, "a tracer");
    }

    #[test]
    fn beams_have_the_vertices_of_the_original() {
        for c in CASES {
            let beam = FxBeam::flat(c.ends[0].into(), c.ends[1].into(), c.width, [1.0; 4], true);
            let shape = BeamShape {
                kind: c.kind,
                flags: c.flags,
                amplitude: c.amplitude,
                speed: c.speed,
                freq: (f64::from(c.speed) * c.clock[0]) as f32 + c.clock[1] as f32,
            };
            let mut out = Vec::new();
            beam_vertices(&beam, &shape, &eye(), &mut FxRandom::default(), &mut out);
            assert_eq!(out.len(), c.count, "{}", c.name);
            for (i, want) in [0, c.count / 2, c.count - 1].into_iter().zip(c.picked) {
                let v = out[i];
                let near = (v.position - Vec3::from_slice(&want)).abs().max_element() < 0.003
                    && (v.uv[0] - want[3]).abs() < 1e-5
                    && (v.uv[1] - want[4]).abs() < 1e-5
                    && (v.brightness - want[5]).abs() < 1e-5;
                assert!(near, "{} vertex {i}: {v:?} instead of {want:?}", c.name);
            }
        }
    }

    #[test]
    fn a_solid_quad_ends_with_the_vertex_that_colours_it() {
        let quad: Vec<BeamVertex> = (0..4)
            .map(|i| BeamVertex {
                position: Vec3::X * i as f32,
                uv: [0.0; 2],
                brightness: i as f32,
            })
            .collect();
        let pieces: Vec<_> = BeamSurface::Quads.pieces(&quad).collect();
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0][5].brightness, 3.0);
    }

    #[test]
    fn a_piece_of_a_strip_is_cut_from_its_first_corner_to_the_one_across() {
        let strip: Vec<BeamVertex> = (0..6)
            .map(|i| BeamVertex {
                position: Vec3::X * i as f32,
                uv: [0.0; 2],
                brightness: i as f32,
            })
            .collect();
        let corners: Vec<_> = BeamSurface::Strip
            .pieces(&strip)
            .map(|piece| piece.map(|v| v.brightness as i32))
            .collect();
        assert_eq!(corners, [[0, 1, 3, 2, 0, 3], [2, 3, 5, 4, 2, 5]]);
    }
}
