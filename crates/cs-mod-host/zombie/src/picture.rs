//! Draws the model into a picture, to look at it without the game.

use crate::skin::{HOLE, Skin, Texture};
use glam::{Mat3, Vec2, Vec3, vec3};

pub struct Picture {
    pub size: [usize; 2],
    pixels: Vec<Vec3>,
    depth: Vec<f32>,
}

/// Each picture dot is the mean of so many squared.
const FINER: usize = 2;

fn texel(t: &Texture, at: Vec2) -> Vec3 {
    let read = |x: i32, y: i32| {
        let x = x.clamp(0, t.size[0] as i32 - 1) as usize;
        t.pixels[y.clamp(0, t.size[1] as i32 - 1) as usize * t.size[0] + x]
    };
    let at = at - 0.5;
    let f = at - at.floor();
    let (x, y) = (at.x.floor() as i32, at.y.floor() as i32);
    let top = read(x, y).lerp(read(x + 1, y), f.x);
    top.lerp(read(x, y + 1).lerp(read(x + 1, y + 1), f.x), f.y)
}

impl Picture {
    pub fn new(size: [usize; 2]) -> Picture {
        let size = size.map(|n| n * FINER);
        let count = size[0] * size[1];
        let pixels = (0..count).map(|n| {
            let y = (n / size[0]) as f32 / size[1] as f32;
            vec3(96.0, 100.0, 106.0).lerp(vec3(60.0, 58.0, 54.0), y)
        });
        Picture {
            size,
            pixels: pixels.collect(),
            depth: vec![f32::MIN; count],
        }
    }

    /// Draws the skin with its vertices at `places`, looking along -X of `view`. `scale` is in
    /// dots per unit, `middle` the point of the picture (0 to 1) where the point 0 0 0 comes.
    pub fn draw(
        &mut self,
        skin: &Skin,
        places: &[(Vec3, Vec3)],
        view: Mat3,
        scale: f32,
        middle: Vec2,
    ) {
        let scale = scale * FINER as f32;
        let centre = vec3(
            middle.x * self.size[0] as f32,
            middle.y * self.size[1] as f32,
            0.0,
        );
        self.each(skin, places, view, |p| {
            let p = view * p;
            centre + vec3(p.y * scale, -p.z * scale, p.x)
        });
    }

    /// Draws what is seen from the point 0 0 0 along X into a part of the picture. As in the game a
    /// wider screen shows more at the sides.
    pub fn look(
        &mut self,
        skin: &Skin,
        places: &[(Vec3, Vec3)],
        corner: [usize; 2],
        size: [usize; 2],
    ) {
        let mut own = Picture::new(size);
        let [w, h] = own.size.map(|n| n as f32 / 2.0);
        let view = Mat3::from_rotation_z(std::f32::consts::PI);
        own.each(skin, places, view, |p| {
            let far = p.x.max(0.5);
            let near = h / 0.75 / far;
            vec3(w - p.y * near, h - p.z * near, near)
        });
        for y in 0..own.size[1] {
            let from = y * own.size[0];
            let to = (corner[1] * FINER + y) * self.size[0] + corner[0] * FINER;
            self.pixels[to..to + own.size[0]]
                .copy_from_slice(&own.pixels[from..from + own.size[0]]);
        }
    }

    /// Draws all triangles; `on` says where on the picture a point is, and how near.
    fn each(
        &mut self,
        skin: &Skin,
        places: &[(Vec3, Vec3)],
        view: Mat3,
        on: impl Fn(Vec3) -> Vec3,
    ) {
        let wide = self.size[0];
        // Light as in the game: from above, one half of it everywhere.
        let lamp = view.transpose() * vec3(0.45, -0.35, 0.82).normalize();
        let shade = |n: Vec3| 0.55 + 0.75 * n.dot(lamp).max(0.0);
        for (texture, strip) in &skin.strips {
            for (n, corners) in strip.windows(3).enumerate() {
                let c = if n % 2 == 0 { [0, 1, 2] } else { [1, 0, 2] }.map(|k| corners[k]);
                let p = c.map(|c| on(places[c.0].0));
                let area = (p[1] - p[0]).cross(p[2] - p[0]).z;
                let near = c.iter().any(|c| places[c.0].0.length() < 1.5);
                if area <= 1e-4 || near {
                    continue;
                }
                let light = c.map(|c| shade(places[c.0].1));
                let low = p[0].min(p[1]).min(p[2]).floor().max(Vec3::ZERO);
                let high = p[0].max(p[1]).max(p[2]).ceil();
                for y in low.y as usize..(high.y.max(0.0) as usize).min(self.size[1]) {
                    for x in low.x as usize..(high.x.max(0.0) as usize).min(wide) {
                        let at = vec3(x as f32 + 0.5, y as f32 + 0.5, 0.0);
                        let part = |a: Vec3, b: Vec3| (b - a).cross(at - a).z / area;
                        let w = [part(p[1], p[2]), part(p[2], p[0]), part(p[0], p[1])];
                        if w.iter().any(|w| *w < 0.0) {
                            continue;
                        }
                        let depth = w[0] * p[0].z + w[1] * p[1].z + w[2] * p[2].z;
                        let dot = y * wide + x;
                        if depth <= self.depth[dot] {
                            continue;
                        }
                        let st = c[0].1 * w[0] + c[1].1 * w[1] + c[2].1 * w[2];
                        let t = &skin.textures[*texture];
                        let on = [0, 1].map(|n| (st[n].max(0.0) as usize).min(t.size[n] - 1));
                        if t.pixels[on[1] * t.size[0] + on[0]] == HOLE {
                            continue;
                        }
                        self.depth[dot] = depth;
                        let light = w[0] * light[0] + w[1] * light[1] + w[2] * light[2];
                        self.pixels[dot] = texel(t, st) * light;
                    }
                }
            }
        }
    }

    pub fn save(&self, path: &str) {
        let [w, h] = self.size.map(|n| n / FINER);
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for y in 0..h {
            for x in 0..w {
                let mut sum = Vec3::ZERO;
                for k in 0..FINER * FINER {
                    sum +=
                        self.pixels[(y * FINER + k / FINER) * self.size[0] + x * FINER + k % FINER];
                }
                let c = sum / (FINER * FINER) as f32;
                out.extend(c.to_array().map(|v| v.clamp(0.0, 255.0) as u8));
            }
        }
        std::fs::write(path, out).unwrap();
    }
}

pub fn save_texture(t: &Texture, path: &str) {
    let mut out = format!("P6 {} {} 255\n", t.size[0], t.size[1]).into_bytes();
    for c in &t.pixels {
        out.extend(c.to_array().map(|v| v.clamp(0.0, 255.0) as u8));
    }
    std::fs::write(path, out).unwrap();
}
