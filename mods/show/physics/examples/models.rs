//! Makes the models of the plugins `physics` and `portals`: `cargo run --example models` writes them
//! to their `assets`.
//!
//! Each is one stiff piece with textures that are worked out here. The flag in the header makes
//! players and traces meet the turned box of the model and not the straight one around it.

use glam::{Quat, Vec2, Vec3};

/// `STUDIO_TRACE_HITBOX`
const MEETS_HITBOXES: usize = 0x200;
const SIZE: usize = 128;

type Rgb = [f32; 3];

struct Texture {
    name: &'static str,
    pixels: Vec<Rgb>,
    flags: usize,
}

/// A corner: place, direction of the light, place in the texture from 0 to 1.
type Corner = (Vec3, Vec3, Vec2);

#[derive(Default)]
struct Model {
    /// Flat pieces with four corners, clockwise from outside, and the number of the texture.
    flats: Vec<(usize, [Corner; 4])>,
    textures: Vec<Texture>,
    /// The turn of the bone around z and half the size of the box on it.
    hitboxes: Vec<(usize, Vec3)>,
    half: Vec3,
}

/// `STUDIO_NF_FULLBRIGHT` and `STUDIO_NF_ADDITIVE`
const SHINES: usize = 4;
const ADDS: usize = 32;

/// The same numbers on every machine.
fn noise(x: i32, y: i32, seed: u32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841);
    n = (n ^ seed.wrapping_mul(0xcb1a_b31f)).wrapping_mul(0x9e37_79b1);
    n = (n ^ (n >> 15)).wrapping_mul(0x85eb_ca77);
    (n ^ (n >> 13)) as u16 as f32 / 65535.0
}

/// Noise without corners, which repeats after `every` cells.
fn soft(x: f32, y: f32, every: i32, seed: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(x - i), ease(y - j));
    let at = |di: i32, dj: i32| {
        let wrap = |n: i32| n.rem_euclid(every);
        noise(wrap(i as i32 + di), wrap(j as i32 + dj), seed)
    };
    let low = at(0, 0) * (1.0 - u) + at(1, 0) * u;
    let high = at(0, 1) * (1.0 - u) + at(1, 1) * u;
    low * (1.0 - v) + high * v
}

fn paint(name: &'static str, at: impl Fn(f32, f32) -> Rgb) -> Texture {
    let place = |n: usize| (n as f32 + 0.5) / SIZE as f32;
    let pixels = (0..SIZE * SIZE).map(|n| at(place(n % SIZE), place(n / SIZE)));
    Texture {
        name,
        pixels: pixels.collect(),
        flags: 0,
    }
}

fn scaled(c: Rgb, by: f32) -> Rgb {
    c.map(|x| x * by)
}

/// Wood with its grain along x: `x`, `y` in texture pixels, a number for each board.
fn wood(x: f32, y: f32, board: u32, tone: Rgb) -> Rgb {
    let bend = soft(x / 21.0, y / 9.0, 64, board) * 5.0;
    let ring = ((y + bend) * 0.9 + soft(x / 40.0, y / 3.0, 64, board + 7) * 6.0).sin();
    let fibre = soft(x / 9.0, y * 1.3, 256, board + 3);
    let own = 0.86 + 0.26 * noise(board as i32, 5, 1);
    scaled(tone, own * (0.86 + 0.09 * ring + 0.16 * fibre))
}

/// How a raised board catches the light at its edges: `d` pixels from the edge above or left.
fn edge(d: f32) -> f32 {
    match d {
        d if d < 1.0 => 0.45,
        d if d < 2.5 => 1.22,
        _ => 1.0,
    }
}

fn nail(x: f32, y: f32, at: &[(f32, f32)]) -> Option<f32> {
    let near = at.iter().map(|(u, v)| (x - u).hypot(y - v));
    let d = near.fold(f32::MAX, f32::min);
    (d < 2.6).then(|| if d < 1.7 { 0.62 + (y % 2.0) * 0.1 } else { 0.4 })
}

const PINE: Rgb = [176.0, 132.0, 80.0];
const OAK: Rgb = [142.0, 98.0, 56.0];

/// The side of a crate: boards, a frame around them and one board across.
fn crate_side() -> Texture {
    const FRAME: f32 = 17.0;
    paint("crate.bmp", |u, v| {
        let (x, y) = (u * SIZE as f32, v * SIZE as f32);
        let far = SIZE as f32;
        let (left, top) = (x.min(far - x), y.min(far - y));
        let nails: Vec<(f32, f32)> = [6.0, 12.0, 116.0, 122.0]
            .iter()
            .flat_map(|a| [(*a, 8.5), (*a, 119.5)])
            .collect();
        if let Some(steel) = nail(x, y, &nails) {
            return scaled([150.0, 146.0, 138.0], steel);
        }
        // The frame: boards above and below go from side to side, the others stand between.
        if top < FRAME {
            let light = edge(top) * edge(FRAME - top).min(1.0);
            return scaled(wood(x, y, 11 + u32::from(v > 0.5), PINE), light);
        }
        if left < FRAME {
            let light = edge(left) * edge(FRAME - left).min(1.0);
            return scaled(wood(y, x, 21 + u32::from(u > 0.5), PINE), light);
        }
        // Across, from the lower left to the upper right.
        let (along, over) = ((x - y) * 0.707, (x + y - far) * 0.707);
        if over.abs() < 9.5 {
            let light = edge(9.5 - over.abs());
            return scaled(wood(along + 200.0, over + 9.0, 31, PINE), light);
        }
        // The boards behind lie deeper and in the shadow of the frame.
        let board = (y / 16.0).floor();
        let gap = edge(y - board * 16.0).min(1.05);
        let shadow = ((left - FRAME).min(top - FRAME) / 7.0).clamp(0.0, 1.0);
        let across = ((over.abs() - 9.5) / 5.0).clamp(0.0, 1.0);
        let dark = 0.55 + 0.3 * shadow.min(across);
        scaled(wood(x, y, 41 + board as u32, OAK), gap * dark)
    })
}

/// Boards beside each other, for planks and dominoes.
fn board_side() -> Texture {
    paint("board.bmp", |u, v| {
        let (x, y) = (u * SIZE as f32, v * SIZE as f32);
        let far = SIZE as f32;
        let rim = x.min(far - x).min(y).min(far - y);
        scaled(wood(x, y * 0.6, 51, PINE), edge(rim))
    })
}

/// A white domino with black points.
fn domino_side() -> Texture {
    paint("domino.bmp", |u, v| {
        let (x, y) = (u * SIZE as f32, v * SIZE as f32);
        let far = SIZE as f32;
        let rim = x.min(far - x).min(y).min(far - y);
        let dirt = 0.93 + 0.1 * soft(x / 11.0, y / 11.0, 64, 3);
        let points = [
            (32.0, 16.0),
            (96.0, 16.0),
            (32.0, 48.0),
            (96.0, 48.0),
            (64.0, 32.0),
            (32.0, 80.0),
            (96.0, 112.0),
            (64.0, 96.0),
        ];
        // The side is twice as high as wide.
        let near = points.iter().map(|(a, b)| (x - a).hypot((y - b) * 2.0));
        let d = near.fold(f32::MAX, f32::min);
        let ink = if d < 9.0 || (y - 64.0).abs() < 1.2 {
            0.12
        } else {
            1.0
        };
        scaled(
            [232.0, 226.0, 208.0],
            dirt * ink * edge(rim).clamp(0.7, 1.05),
        )
    })
}

fn barrel_side() -> Texture {
    paint("barrel.bmp", |u, v| {
        let (x, y) = (u * SIZE as f32, v * SIZE as f32);
        let rust = soft(x / 13.0, y / 17.0, 64, 9) * 0.6 + soft(x / 4.0, y / 6.0, 64, 4) * 0.4;
        let worn = [6.0, 43.0, 85.0, 122.0]
            .iter()
            .any(|r: &f32| (y - r).abs() < 3.0);
        let band = (y - 64.0).abs() < 14.0;
        let paint = if band {
            [205.0, 160.0, 42.0]
        } else {
            [58.0, 92.0, 104.0]
        };
        let bare = rust + if worn { 0.22 } else { 0.0 } > 0.74;
        let streak = 0.9 + 0.12 * soft(x / 2.5, y / 60.0, 64, 5);
        let c = if bare { [112.0, 66.0, 40.0] } else { paint };
        let ridge = [6.0, 43.0, 85.0, 122.0]
            .iter()
            .map(|r: &f32| match y - r {
                d if (-3.5..-1.0).contains(&d) => 1.2,
                d if (1.5..4.5).contains(&d) => 0.72,
                _ => 1.0,
            })
            .product::<f32>();
        scaled(c, streak * ridge)
    })
}

fn barrel_end() -> Texture {
    paint("barrelend.bmp", |u, v| {
        let (x, y) = ((u - 0.5) * 2.0, (v - 0.5) * 2.0);
        let r = x.hypot(y);
        let rust = soft(u * 9.0, v * 9.0, 64, 19) * 0.6 + soft(u * 30.0, v * 30.0, 64, 14) * 0.4;
        let plug = (x - 0.55).hypot(y);
        let light = match r {
            r if r > 0.95 => 1.25,
            r if r > 0.86 => 0.6,
            _ if plug < 0.12 => 1.35,
            _ if plug < 0.16 => 0.5,
            _ => 1.0,
        };
        let c = if rust > 0.62 {
            [112.0, 66.0, 40.0]
        } else {
            [52.0, 82.0, 94.0]
        };
        scaled(c, light)
    })
}

const CORNERS: [Vec2; 4] = [
    Vec2::new(0.0, 0.0),
    Vec2::new(1.0, 0.0),
    Vec2::new(1.0, 1.0),
    Vec2::new(0.0, 1.0),
];

/// A box with the textures of its sides along x, y and z.
fn block(half: Vec3, sides: [usize; 3], textures: Vec<Texture>) -> Model {
    let mut m = Model {
        textures,
        half,
        hitboxes: vec![(0, half)],
        ..Default::default()
    };
    for (axis, side) in sides.into_iter().enumerate() {
        for sign in [1.0, -1.0] {
            let out = Vec3::AXES[axis] * sign;
            // Which way is up on the side: z, and x for the two that lie flat.
            let up = if axis == 2 { Vec3::X } else { Vec3::Z };
            let right = up.cross(out);
            let corner = |c: Vec2| {
                let at = out + right * (c.x * 2.0 - 1.0) + up * (1.0 - c.y * 2.0);
                (at * half, out, c)
            };
            m.flats.push((side, CORNERS.map(corner)));
        }
    }
    m
}

fn barrel(half: Vec3) -> Model {
    const SIDES: usize = 16;
    let (r, h) = (half.x, half.z);
    let mut m = Model {
        textures: vec![barrel_side(), barrel_end()],
        half,
        ..Default::default()
    };
    // Four boxes make eight sides, so that a player meets nearly a round barrel.
    let narrow = r * (std::f32::consts::PI / 8.0).tan();
    for bone in [0, 1] {
        m.hitboxes.push((bone, Vec3::new(r, narrow, h)));
        m.hitboxes.push((bone, Vec3::new(narrow, r, h)));
    }
    // Two rings stand out a little.
    let rings = [
        (1.0, 0.95),
        (0.9, 1.0),
        (0.36, 0.95),
        (0.3, 1.0),
        (-0.3, 1.0),
        (-0.36, 0.95),
    ];
    let mut rings: Vec<(f32, f32)> = rings.to_vec();
    rings.extend([(-0.9, 1.0), (-1.0, 0.95)]);
    let around = |n: usize| {
        let turn = Quat::from_rotation_z(std::f32::consts::TAU * n as f32 / SIDES as f32);
        turn * Vec3::X
    };
    for n in 0..SIDES {
        let (from, to) = (around(n + 1), around(n));
        for ring in rings.windows(2) {
            let corner = |out: Vec3, (z, wide): (f32, f32), u: usize| {
                let place = Vec2::new(1.0 - u as f32 / SIDES as f32, 0.5 - z * 0.5);
                (out * (r * wide) + Vec3::Z * (z * h), out, place)
            };
            m.flats.push((
                0,
                [
                    corner(to, ring[0], n),
                    corner(from, ring[0], n + 1),
                    corner(from, ring[1], n + 1),
                    corner(to, ring[1], n),
                ],
            ));
        }
        if n % 2 == 1 {
            continue;
        }
        for sign in [1.0, -1.0] {
            let corner = |out: Vec3| {
                let place = Vec2::new(out.x, out.y * sign) * 0.475 + 0.5;
                (out * r * 0.95 + Vec3::Z * (sign * h), Vec3::Z * sign, place)
            };
            let middle = (Vec3::Z * (sign * h), Vec3::Z * sign, Vec2::splat(0.5));
            let (a, b, c) = (
                corner(around(n)),
                corner(around(n + 1)),
                corner(around(n + 2)),
            );
            let flat = if sign > 0.0 {
                [middle, c, b, a]
            } else {
                [middle, a, b, c]
            };
            m.flats.push((1, flat));
        }
    }
    m
}

/// A disc that looks along x: a whirl that is dark in the middle, and light around its edge.
fn portal(tone: Rgb) -> Model {
    const SIDES: usize = 32;
    const R: f32 = 40.0;
    let mut whirl = paint("whirl.bmp", |u, v| {
        let (x, y) = ((u - 0.5) * 2.0, (v - 0.5) * 2.0);
        let (r, turn) = (x.hypot(y), y.atan2(x));
        let wave = |arms: f32, twist: f32| (arms * turn + twist * r).sin() * 0.5 + 0.5;
        let cloud = soft(u * 11.0, v * 11.0, 64, 2) * 0.5 + soft(u * 27.0, v * 27.0, 64, 3) * 0.5;
        let arms = wave(4.0, 9.0).powi(3) + wave(7.0, 14.0).powi(6) * 0.7;
        let rim = ((r - 0.78) / 0.22).clamp(0.0, 1.0).powi(2);
        let light = 0.06 + arms * (0.35 + cloud) * (0.25 + r) + rim;
        tone.map(|c| c * light + 255.0 * (rim - 0.55).max(0.0) * 1.6)
    });
    whirl.flags = SHINES;
    let mut glow = paint("glow.bmp", |_, v| {
        // Up to the middle quickly, then slowly down to nothing.
        let light = if v < 0.35 { v / 0.35 } else { (1.0 - v) / 0.65 };
        scaled(tone, light * light)
    });
    glow.flags = SHINES | ADDS;
    let mut m = Model {
        textures: vec![whirl, glow],
        half: Vec3::new(2.0, 54.0, 54.0),
        ..Default::default()
    };
    let around = |n: usize| {
        let turn = Quat::from_rotation_x(std::f32::consts::TAU * n as f32 / SIDES as f32);
        turn * Vec3::Y
    };
    let middle = (Vec3::ZERO, Vec3::X, Vec2::splat(0.5));
    for n in (0..SIDES).step_by(2) {
        let corner = |n: usize| {
            let out = around(n);
            (out * R, Vec3::X, Vec2::new(out.y, out.z) * 0.49 + 0.5)
        };
        m.flats
            .push((0, [middle, corner(n + 2), corner(n + 1), corner(n)]));
    }
    for n in 0..SIDES {
        let corner = |n: usize, far: f32, v: f32| {
            let place = Vec2::new((n % 2) as f32, v);
            (around(n) * far + Vec3::X * 0.5, Vec3::X, place)
        };
        let (inner, outer) = (R - 7.0, R + 13.0);
        let flat = [
            corner(n, inner, 0.0),
            corner(n + 1, inner, 0.0),
            corner(n + 1, outer, 1.0),
            corner(n, outer, 1.0),
        ];
        m.flats.push((1, flat));
    }
    m
}

/// The 255 colours a texture needs most: cuts the box of all its colours in halves again and again.
fn palette(pixels: &[Rgb]) -> (Vec<u8>, Vec<[u8; 3]>) {
    let mut parts: Vec<Vec<usize>> = vec![(0..pixels.len()).collect()];
    let spread = |part: &Vec<usize>, c: usize| {
        let all = part.iter().map(|i| pixels[*i][c]);
        all.clone().fold(f32::MIN, f32::max) - all.fold(f32::MAX, f32::min)
    };
    while parts.len() < 255 {
        let widest = |part: &Vec<usize>| {
            let all = [0, 1, 2].map(|c| (spread(part, c), c));
            all.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
        };
        let sizes = parts.iter().map(widest).enumerate();
        let (n, (size, c)) = sizes.max_by(|a, b| a.1.0.total_cmp(&b.1.0)).unwrap();
        if size < 1.0 {
            break;
        }
        let mut part = parts.swap_remove(n);
        part.sort_by(|a, b| pixels[*a][c].total_cmp(&pixels[*b][c]));
        let high = part.split_off(part.len() / 2);
        parts.extend([part, high]);
    }
    let mut out = vec![0; pixels.len()];
    let mut colours = vec![[0; 3]; 256];
    for (n, part) in parts.iter().enumerate() {
        for i in part {
            out[*i] = n as u8;
        }
        let mean = |c: usize| part.iter().map(|i| pixels[*i][c]).sum::<f32>() / part.len() as f32;
        colours[n] = [0, 1, 2].map(|c| mean(c).clamp(0.0, 255.0) as u8);
    }
    (out, colours)
}

/// The file in the making.
struct File(Vec<u8>);

impl File {
    fn int(&mut self, at: usize, value: usize) {
        self.0[at..at + 4].copy_from_slice(&(value as i32).to_le_bytes());
    }

    fn vec(&mut self, at: usize, v: Vec3) {
        for (n, x) in v.to_array().into_iter().enumerate() {
            self.0[at + n * 4..at + n * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
    }

    fn text(&mut self, at: usize, text: &str) {
        self.0[at..at + text.len()].copy_from_slice(text.as_bytes());
    }

    /// Room for something at a whole number of words; where it begins.
    fn room(&mut self, size: usize) -> usize {
        let at = self.0.len().next_multiple_of(4);
        self.0.resize(at + size, 0);
        at
    }
}

/// `mstudio*_t` of version 10, in the order of the file.
fn file(name: &str, m: &Model) -> Vec<u8> {
    let mut f = File(vec![0; 244]);
    f.text(0, "IDST");
    f.int(4, 10);
    f.text(8, name);
    for (at, v) in [(88, -m.half), (100, m.half), (112, -m.half), (124, m.half)] {
        f.vec(at, v);
    }
    let meets = !m.hitboxes.is_empty();
    f.int(136, if meets { MEETS_HITBOXES } else { 0 });

    let bones = 1 + m.hitboxes.iter().map(|h| h.0).max().unwrap_or(0);
    let at = f.room(bones * 112);
    f.int(140, bones);
    f.int(144, at);
    for n in 0..bones {
        let bone = at + n * 112;
        f.text(bone, ["root", "turned"][n]);
        f.0[bone + 32..bone + 36].copy_from_slice(&(n as i32 - 1).to_le_bytes());
        for control in 0..6 {
            f.0[bone + 40 + control * 4..][..4].copy_from_slice(&(-1_i32).to_le_bytes());
        }
        let turn = std::f32::consts::FRAC_PI_4 * n as f32;
        f.vec(bone + 76, Vec3::new(0.0, 0.0, turn));
        f.vec(bone + 88, Vec3::ONE);
        f.vec(bone + 100, Vec3::ONE);
    }
    let at = f.room(m.hitboxes.len() * 32);
    f.int(156, m.hitboxes.len());
    f.int(160, at);
    for (n, (bone, half)) in m.hitboxes.iter().enumerate() {
        f.int(at + n * 32, *bone);
        f.vec(at + n * 32 + 8, -*half);
        f.vec(at + n * 32 + 20, *half);
    }
    let at = f.room(104);
    f.text(at, "default");
    f.int(172, 1);
    f.int(176, at);
    let still = f.room(bones * 12);
    let at = f.room(176);
    f.text(at, "idle");
    f.0[at + 32..at + 36].copy_from_slice(&1.0_f32.to_le_bytes());
    f.int(at + 44, 1);
    f.int(at + 56, 1);
    f.vec(at + 96, -m.half);
    f.vec(at + 108, m.half);
    f.int(at + 120, 1);
    f.int(at + 124, still);
    f.int(164, 1);
    f.int(168, at);

    // Each mesh has its own lights: first all of the first one, then those of the second.
    let mut places: Vec<Vec3> = Vec::new();
    let mut lights: Vec<Vec3> = Vec::new();
    let mut own_lights = Vec::new();
    let number = |list: &mut Vec<Vec3>, first: usize, v: Vec3| {
        let known = (first..list.len()).find(|n| list[*n].distance_squared(v) < 1e-8);
        known.unwrap_or_else(|| {
            list.push(v);
            list.len() - 1
        })
    };
    let mut numbers = vec![[[0; 2]; 4]; m.flats.len()];
    for skin in 0..m.textures.len() {
        let first = lights.len();
        for ((own, flat), numbers) in m.flats.iter().zip(&mut numbers) {
            if *own == skin {
                *numbers = flat.map(|(place, light, _)| {
                    [
                        number(&mut places, 0, place),
                        number(&mut lights, first, light),
                    ]
                });
            }
        }
        own_lights.push(lights.len() - first);
    }
    let place_bones = f.room(places.len());
    let place_at = f.room(places.len() * 12);
    let light_bones = f.room(lights.len());
    let light_at = f.room(lights.len() * 12);
    for (n, v) in places.iter().enumerate() {
        f.vec(place_at + n * 12, *v);
    }
    for (n, v) in lights.iter().enumerate() {
        f.vec(light_at + n * 12, *v);
    }
    let mut meshes = Vec::new();
    for skin in 0..m.textures.len() {
        let start = f.room(0);
        let mut count = 0;
        for (n, (own, flat)) in m.flats.iter().enumerate() {
            if *own != skin {
                continue;
            }
            f.0.extend(4_i16.to_le_bytes());
            // A strip goes from side to side.
            for corner in [0, 1, 3, 2] {
                let [place, light] = numbers[n][corner];
                let on = flat[corner].2 * SIZE as f32;
                for x in [place, light, on.x as usize, on.y as usize] {
                    f.0.extend((x as i16).to_le_bytes());
                }
            }
            count += 2;
        }
        f.0.extend(0_i16.to_le_bytes());
        meshes.push([count, start, skin, own_lights[skin], 0]);
    }
    let mesh_at = f.room(meshes.len() * 20);
    for (n, value) in meshes.iter().flatten().enumerate() {
        f.int(mesh_at + n * 4, *value);
    }
    let model = f.room(112);
    f.text(model, name.trim_end_matches(".mdl"));
    let of_model = [
        meshes.len(),
        mesh_at,
        places.len(),
        place_bones,
        place_at,
        lights.len(),
        light_bones,
        light_at,
    ];
    for (n, value) in of_model.into_iter().enumerate() {
        f.int(model + 72 + n * 4, value);
    }
    let part = f.room(76);
    f.text(part, "body");
    f.int(part + 64, 1);
    f.int(part + 68, 1);
    f.int(part + 72, model);
    f.int(204, 1);
    f.int(208, part);

    let head = f.room(m.textures.len() * 80);
    let skins = f.room(m.textures.len() * 2);
    for n in 0..m.textures.len() {
        f.0[skins + n * 2] = n as u8;
    }
    let data = f.room(0);
    for (n, t) in m.textures.iter().enumerate() {
        let (pixels, colours) = palette(&t.pixels);
        let at = f.room(0);
        f.0.extend(pixels);
        f.0.extend(colours.iter().flatten());
        let own = head + n * 80;
        f.text(own, t.name);
        f.int(own + 64, t.flags);
        f.int(own + 68, SIZE);
        f.int(own + 72, SIZE);
        f.int(own + 76, at);
    }
    let count = m.textures.len();
    for (at, value) in [
        (180, count),
        (184, head),
        (188, data),
        (192, count),
        (196, 1),
        (200, skins),
    ] {
        f.int(at, value);
    }
    let length = f.0.len();
    f.int(72, length);
    f.0
}

fn models() -> Vec<(&'static str, Model)> {
    let boxes = |half: f32| block(Vec3::splat(half), [0, 0, 0], vec![crate_side()]);
    vec![
        ("crate.mdl", boxes(16.0)),
        ("crate_small.mdl", boxes(10.0)),
        ("crate_big.mdl", boxes(26.0)),
        (
            "plank.mdl",
            block(Vec3::new(64.0, 12.0, 3.0), [0; 3], vec![board_side()]),
        ),
        (
            "domino.mdl",
            block(
                Vec3::new(4.0, 16.0, 32.0),
                [0, 1, 1],
                vec![domino_side(), board_side()],
            ),
        ),
        ("barrel.mdl", barrel(Vec3::new(14.0, 14.0, 20.0))),
    ]
}

/// Each file with its place under `mods/show`.
pub fn files() -> Vec<(String, Vec<u8>)> {
    let portals = [
        ("portal_blue.mdl", portal([30.0, 130.0, 255.0])),
        ("portal_orange.mdl", portal([255.0, 130.0, 20.0])),
    ];
    let mut files = Vec::new();
    for (plugin, models) in [("physics", models()), ("portals", portals.into())] {
        for (name, model) in models {
            let path = format!("{plugin}/assets/models/{plugin}/{name}");
            files.push((path, file(name, &model)));
        }
    }
    files
}

fn main() {
    let show = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for (path, bytes) in files() {
        let path = show.parent().unwrap().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        println!("{}: {} bytes", path.display(), bytes.len());
        std::fs::write(path, bytes).unwrap();
    }
}
