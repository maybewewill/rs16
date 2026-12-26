//! Lays rings of triangles around the parts of the body and paints their skin.

use crate::shape::{self, HEAD, Part, Rgb, WRIST, finger};
use crate::skeleton;
use glam::{Vec2, Vec3, vec2, vec3};
use std::f32::consts::TAU;

/// One ring around a part, seen from its middle: `front` is where the picture's left and right
/// edges... meet at the back of it, so that no seam is seen from the front.
#[derive(Clone, Copy)]
struct Ring {
    at: Vec3,
    front: Vec3,
    side: Vec3,
    /// Lets the rays rise or fall, for the ends of a part.
    lift: Vec3,
}

/// Where a part lies on its texture.
struct Place {
    texture: usize,
    corner: [usize; 2],
    size: [usize; 2],
    /// The rings go from left to right and not from top to bottom.
    lying: bool,
}

struct Chart {
    part: Part,
    rings: Vec<Ring>,
    /// The number of the first ring in the whole part.
    first: usize,
    sides: usize,
    place: Place,
    mirrored: bool,
}

pub struct Vertex {
    pub at: Vec3,
    pub normal: Vec3,
    pub bone: usize,
}

/// One corner of a triangle: the number of the vertex and the point on the texture.
pub type Corner = (usize, Vec2);

/// The colour of a dot of a texture that cannot be seen.
pub const HOLE: Rgb = Vec3::NEG_ONE;

pub struct Texture {
    pub name: &'static str,
    pub size: [usize; 2],
    pub pixels: Vec<Rgb>,
}

#[derive(Default)]
pub struct Skin {
    pub vertices: Vec<Vertex>,
    /// Each with its texture.
    pub strips: Vec<(usize, Vec<Corner>)>,
    pub textures: Vec<Texture>,
}

impl Ring {
    fn mix(a: &Ring, b: &Ring, t: f32) -> Ring {
        Ring {
            at: a.at.lerp(b.at, t),
            front: a.front.lerp(b.front, t),
            side: a.side.lerp(b.side, t),
            lift: a.lift.lerp(b.lift, t),
        }
    }

    /// The point of the surface at the angle `u` (0 to 1, 0.5 is the front).
    fn meets(&self, part: Part, u: f32, fine: bool, mirrored: bool) -> Vec3 {
        let turn = (u - 0.5) * TAU;
        let way = (self.front * turn.cos() + self.side * turn.sin() + self.lift).normalize();
        let flip = |p: Vec3| if mirrored { vec3(p.x, -p.y, p.z) } else { p };
        // Not so far out that the ray meets the other leg.
        let mut out = match part {
            Part::Body | Part::Head => 13.0,
            Part::Leg | Part::Foot => 4.7,
            _ => 7.0,
        };
        for _ in 0..90 {
            let d = shape::far(part, flip(self.at + way * out), fine);
            if d < 0.004 || out < 0.02 {
                break;
            }
            out -= (d * 0.7).max(0.004);
        }
        flip(self.at + way * out.max(0.0))
    }
}

/// Rings around a path. `front` is the side that looks away from the seam.
fn tube(path: &[(Vec3, Vec3)], front: Vec3) -> Vec<Ring> {
    path.iter()
        .map(|(at, along)| {
            let along = along.normalize();
            let front = (front - along * front.dot(along)).normalize();
            Ring {
                at: *at,
                front,
                side: along.cross(front),
                lift: Vec3::ZERO,
            }
        })
        .collect()
}

fn torso() -> Vec<Ring> {
    let ring = |x: f32, z: f32, lift: f32, flat: f32| Ring {
        at: vec3(x, 0.0, z),
        front: Vec3::X * flat,
        side: Vec3::NEG_Y * flat,
        lift: Vec3::Z * lift,
    };
    vec![
        ring(1.8, 57.0, 1.0, 0.02),
        ring(1.4, 57.2, 0.9, 1.0),
        ring(1.0, 56.8, 0.4, 1.0),
        ring(0.6, 55.6, 0.0, 1.0),
        ring(0.4, 53.4, 0.0, 1.0),
        ring(0.2, 51.0, 0.0, 1.0),
        ring(0.0, 48.6, 0.0, 1.0),
        ring(-0.2, 46.2, 0.0, 1.0),
        ring(-0.2, 43.8, 0.0, 1.0),
        ring(-0.2, 41.4, 0.0, 1.0),
        ring(-0.2, 39.0, 0.0, 1.0),
        ring(-0.2, 38.0, -0.6, 1.0),
        ring(-0.2, 38.0, -1.0, 0.02),
    ]
}

fn head() -> Vec<Ring> {
    let ring = |x: f32, z: f32, lift: f32, flat: f32| Ring {
        at: HEAD + vec3(x, 0.0, z),
        front: Vec3::X * flat,
        side: Vec3::NEG_Y * flat,
        lift: Vec3::Z * lift,
    };
    vec![
        ring(-0.4, 1.6, 1.0, 0.02),
        ring(-0.4, 1.5, 1.4, 1.0),
        ring(-0.3, 1.4, 0.62, 1.0),
        ring(-0.1, 1.3, 0.16, 1.0),
        ring(0.0, 0.95, 0.0, 1.0),
        ring(0.0, -0.1, 0.0, 1.0),
        ring(0.0, -1.3, 0.0, 1.0),
        ring(0.0, -2.3, 0.0, 1.0),
        ring(0.0, -3.0, 0.0, 1.0),
        ring(0.0, -4.0, 0.0, 1.0),
        ring(0.0, -4.35, 0.0, 1.0),
        ring(-0.3, -5.9, 0.0, 1.0),
        ring(-0.5, -6.25, 0.0, 1.0),
        ring(-0.6, -7.1, 0.0, 1.0),
        ring(-0.7, -7.7, -0.1, 1.0),
        ring(-1.0, -7.6, -0.9, 1.0),
        ring(-3.8, -7.3, -0.4, 1.0),
        ring(-6.6, -10.2, 0.0, 1.0),
    ]
}

/// The ring drawn together to a point that lies further along `way`.
fn closed(ring: Ring, way: Vec3) -> Ring {
    Ring {
        front: ring.front * 0.02,
        side: ring.side * 0.02,
        lift: way,
        ..ring
    }
}

fn arm() -> Vec<Ring> {
    let (a, b, c) = (shape::SHOULDER, shape::ELBOW, shape::WRIST);
    let (upper, fore) = ((b - a).normalize(), (c - b).normalize());
    let mut path = Vec::new();
    for t in [-0.13, 0.12, 0.4, 0.68, 0.9] {
        path.push((a.lerp(b, t), upper));
    }
    path.push((b, upper + fore));
    for t in [0.1, 0.32, 0.6, 0.84, 1.0] {
        path.push((b.lerp(c, t), fore));
    }
    let mut rings = tube(&path, vec3(0.5, 0.6, 0.6));
    rings.insert(0, closed(rings[0], -upper));
    rings
}

fn leg() -> Vec<Ring> {
    let (a, b, c) = (shape::HIP, shape::KNEE, shape::ANKLE);
    let (thigh, calf) = ((b - a).normalize(), (c - b).normalize());
    let mut path = Vec::new();
    for t in [-0.13, 0.08, 0.32, 0.58, 0.84] {
        path.push((a.lerp(b, t), thigh));
    }
    path.push((b, thigh + calf));
    for t in [0.16, 0.38, 0.62, 0.82, 1.0] {
        path.push((b.lerp(c, t), calf));
    }
    tube(&path, Vec3::X)
}

fn foot() -> Vec<Ring> {
    let ring = |x: f32, z: f32, down: f32, flat: f32| {
        // The rings turn from lying around the ankle to standing before the toes.
        let front = vec3(down, 0.0, 1.0 - down).normalize() * flat;
        let along = vec3(1.0 - down, 0.0, -down).normalize();
        Ring {
            at: vec3(x, 5.2 + (x + 1.0) * 0.12, z),
            front,
            side: along.cross(front.normalize()) * flat,
            lift: along * if flat < 0.5 { 1.0 } else { 0.0 },
        }
    };
    vec![
        ring(-1.0, 5.2, 1.0, 1.0),
        ring(-1.1, 3.4, 0.8, 1.0),
        ring(0.8, 1.7, 0.35, 1.0),
        ring(3.4, 1.4, 0.0, 1.0),
        ring(5.4, 1.2, 0.0, 1.0),
        ring(7.0, 1.0, 0.0, 1.0),
        ring(7.0, 1.0, 0.0, 0.02),
    ]
}

fn hand() -> Vec<Ring> {
    let out = shape::KNUCKLES - WRIST;
    let mut rings: Vec<Ring> = tube(
        &[-0.1, 0.35, 0.75, 1.0].map(|t| (WRIST + out * t, out)),
        Vec3::X,
    );
    rings.push(closed(rings[3], out.normalize()));
    rings
}

fn body() -> Vec<Chart> {
    let mut all = Vec::new();
    let mut add = |part, rings: Vec<Ring>, sides, texture, corner, size, lying, mirrored| {
        let place = Place {
            texture,
            corner,
            size,
            lying,
        };
        all.push(Chart {
            part,
            rings,
            first: 0,
            sides,
            place,
            mirrored,
        });
    };
    add(Part::Body, torso(), 16, 0, [0, 0], [256, 216], false, false);
    add(Part::Head, head(), 18, 1, [0, 0], [256, 256], false, false);
    add(Part::Arm, arm(), 8, 0, [256, 0], [256, 108], true, false);
    add(Part::Arm, arm(), 8, 0, [256, 108], [256, 108], true, true);
    add(Part::Leg, leg(), 9, 0, [0, 216], [256, 160], true, false);
    add(Part::Leg, leg(), 9, 0, [256, 216], [256, 160], true, true);
    for mirrored in [false, true] {
        add(
            Part::Foot,
            foot(),
            8,
            0,
            [0, 376],
            [160, 136],
            true,
            mirrored,
        );
        add(
            Part::Hand,
            hand(),
            8,
            0,
            [160, 376],
            [140, 136],
            true,
            mirrored,
        );
    }
    all
}

impl Place {
    /// The texel of a point of the part: `u` around it, `v` along it.
    fn on(&self, u: f32, v: f32) -> Vec2 {
        let (x, y) = if self.lying { (v, u) } else { (u, v) };
        let at = |n: usize, t: f32| self.corner[n] as f32 + 0.5 + t * (self.size[n] - 1) as f32;
        vec2(at(0, x), at(1, y))
    }

    fn texels(&self) -> impl Iterator<Item = (usize, usize, f32, f32)> + use<'_> {
        let [w, h] = self.size;
        (0..w * h).map(move |n| {
            let (x, y) = (n % w, n / w);
            let (a, b) = (x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32);
            let (u, v) = if self.lying { (b, a) } else { (a, b) };
            (self.corner[0] + x, self.corner[1] + y, u, v)
        })
    }
}

/// The light that the painter puts into the skin: from above, a little from the front.
const LAMP: Vec3 = vec3(0.37, 0.18, 0.91);

/// How a point of the fine surface looks: its colour, the small folds lit from above, and the
/// corners dark.
fn painted(part: Part, p: Vec3, around: impl Fn(Vec3) -> f32) -> Rgb {
    let own = |fine: bool| move |q: Vec3| shape::far(part, q, fine);
    let fine = shape::normal(p, 0.07, own(true));
    let plain = shape::normal(p, 0.5, own(false));
    let relief = (1.0 + 0.8 * (fine.dot(LAMP) - plain.dot(LAMP))).clamp(0.4, 1.5);
    let mut open = 1.0;
    for (far, much) in [(0.35, 0.5), (0.9, 0.35), (2.0, 0.2)] {
        let free = shape::far(part, p + fine * far, true).min(around(p + plain * far) + 0.3);
        open -= ((far - free) / far).clamp(0.0, 1.0) * much;
    }
    shape::colour(part, p) * relief * (0.3 + 0.7 * open.max(0.0))
}

impl Skin {
    /// The number of the vertex; the same one for the same place.
    pub fn vertex(&mut self, at: Vec3, normal: Vec3, bone: usize) -> usize {
        let same = |v: &Vertex| v.bone == bone && v.at.distance_squared(at) < 1e-4;
        self.vertices.iter().position(same).unwrap_or_else(|| {
            self.vertices.push(Vertex { at, normal, bone });
            self.vertices.len() - 1
        })
    }

    /// Triangles between two rings of vertices, seen from outside.
    pub fn band(&mut self, texture: usize, a: &[Corner], b: &[Corner]) {
        let place = |c: &Corner| self.vertices[c.0].at;
        let mut turn = 0.0;
        for n in 0..a.len() - 1 {
            let (p, q, r) = (place(&a[n]), place(&b[n]), place(&a[n + 1]));
            let s = place(&b[n + 1]);
            let middle = self.vertices[a[n].0].normal + self.vertices[b[n].0].normal;
            turn += (q - p).cross(r - p).dot(middle) + (s - r).cross(r - q).dot(middle);
        }
        // The game shows the triangles whose corners go round clockwise.
        let (first, second) = if turn < 0.0 { (a, b) } else { (b, a) };
        let strip = first
            .iter()
            .zip(second)
            .flat_map(|(x, y)| [*x, *y])
            .collect();
        self.strips.push((texture, strip));
    }

    fn part(&mut self, chart: &Chart) {
        let count = chart.rings.len() - 1;
        let mut before: Option<Vec<Corner>> = None;
        for (n, ring) in chart.rings.iter().enumerate() {
            let v = n as f32 / count as f32;
            let corners = (0..=chart.sides).map(|k| {
                let u = k as f32 / chart.sides as f32;
                let at = ring.meets(chart.part, u, false, chart.mirrored);
                let normal = shape::normal(at, 0.5, shape::whole);
                let bone = skeleton::holds(chart.part, at, chart.first + n);
                (self.vertex(at, normal, bone), chart.place.on(u, v))
            });
            let corners: Vec<Corner> = corners.collect();
            if let Some(before) = before {
                self.band(chart.place.texture, &before, &corners);
            }
            before = Some(corners);
        }
    }

    fn fingers(&mut self, place: &Place, mirrored: bool) {
        let sides = 4;
        let flip = |p: Vec3| if mirrored { vec3(p.x, -p.y, p.z) } else { p };
        for n in 0..5 {
            let joints = finger(n);
            let rows = [
                (0.0_f32, 0.62),
                (1.0, 0.56),
                (2.0, 0.47),
                (2.5, 0.32),
                (3.0, 0.0),
            ];
            let thick = if n == 4 { 1.3 } else { 1.18 };
            let mut before: Option<Vec<Corner>> = None;
            for (x, wide) in rows {
                let i = (x as usize).min(2);
                let along = (joints[i + 1] - joints[i]).normalize();
                let turned = if i > 0 && x.fract() == 0.0 {
                    (along + (joints[i] - joints[i - 1]).normalize()).normalize()
                } else {
                    along
                };
                let middle = joints[i].lerp(joints[i + 1], x - i as f32)
                    // The claw is bent.
                    + if x == 2.5 { (joints[1] - joints[0]).normalize() * 0.35 } else { Vec3::ZERO };
                let front = (Vec3::X - turned * turned.x).normalize();
                let side = turned.cross(front);
                let bone = skeleton::finger(n, x >= 1.0, mirrored);
                let corners = (0..=sides).map(|k| {
                    let u = k as f32 / sides as f32;
                    let turn = (u + 0.125) * TAU;
                    let normal = front * turn.cos() + side * turn.sin();
                    let at = flip(middle + normal * wide * thick);
                    let light = if x > 2.9 { flip(turned) } else { flip(normal) };
                    (self.vertex(at, light, bone), place.on(u, x / 3.0))
                });
                let corners: Vec<Corner> = corners.collect();
                if let Some(before) = before {
                    self.band(place.texture, &before, &corners);
                }
                before = Some(corners);
            }
        }
    }
}

/// The colour of every texel of the part.
fn paint(chart: &Chart, texture: &mut Texture) {
    let count = (chart.rings.len() - 1) as f32;
    let texels: Vec<_> = chart.place.texels().collect();
    let wide = texture.size[0];
    let threads = 8;
    let done: Vec<Vec<(usize, Rgb)>> = std::thread::scope(|s| {
        let work = |part: &[(usize, usize, f32, f32)]| -> Vec<(usize, Rgb)> {
            part.iter()
                .map(|(x, y, u, v)| {
                    let n = (v * count).min(count - 0.001);
                    let ring = n as usize;
                    let ring = Ring::mix(&chart.rings[ring], &chart.rings[ring + 1], n.fract());
                    let p = ring.meets(chart.part, *u, true, chart.mirrored);
                    (y * wide + x, painted(chart.part, p, shape::whole))
                })
                .collect()
        };
        let chunk = texels.len().div_ceil(threads);
        let running: Vec<_> = texels
            .chunks(chunk)
            .map(|part| s.spawn(move || work(part)))
            .collect();
        running.into_iter().map(|t| t.join().unwrap()).collect()
    });
    for (at, colour) in done.into_iter().flatten() {
        texture.pixels[at] = colour;
    }
}

fn paint_finger(place: &Place, texture: &mut Texture) {
    for (x, y, u, v) in place.texels() {
        let turn = u * TAU;
        let along = v * 3.0;
        let mut out = 1.2;
        let at = |out: f32| vec3(along, turn.cos() * out, turn.sin() * out);
        while out > 0.01 && shape::far(Part::Finger, at(out), true) > 0.004 {
            out -= 0.01;
        }
        let p = at(out);
        texture.pixels[y * texture.size[0] + x] = painted(Part::Finger, p, |_| 9.0);
    }
}

pub fn body_skin() -> Skin {
    let mut skin = Skin::default();
    for (name, size) in [("body.bmp", [512, 512]), ("head.bmp", [256, 256])] {
        let pixels = vec![Vec3::ZERO; size[0] * size[1]];
        skin.textures.push(Texture { name, size, pixels });
    }
    for chart in body() {
        skin.part(&chart);
        // Both feet and both hands share one picture.
        if !chart.mirrored || matches!(chart.part, Part::Arm | Part::Leg) {
            paint(&chart, &mut skin.textures[chart.place.texture]);
        }
    }
    let fingers = Place {
        texture: 0,
        corner: [300, 376],
        size: [128, 64],
        lying: true,
    };
    paint_finger(&fingers, &mut skin.textures[0]);
    for mirrored in [false, true] {
        skin.fingers(&fingers, mirrored);
    }
    skin
}
