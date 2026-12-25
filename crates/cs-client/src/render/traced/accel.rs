//! The map as arrays for the graphics card: a box tree, triangles, and which lamp matters where.

use std::collections::HashSet;

use cs_assets::bsp::BspMap;
use glam::Vec3;

use super::world::{F_EMIT, Tri, World};
use crate::render::rtx::build_sah_tree;

/// No triangle, no lamp.
pub const NONE: u32 = u32::MAX;

pub struct Light {
    /// Triangle number, or `NONE` for a lamp of the entity list.
    pub tri: u32,
    pub lamp: usize,
    pub group: usize,
    pub center: Vec3,
    pub normal: Option<Vec3>,
    /// Brightness of the light it gives with a group strength of 1, times area.
    pub power: Vec3,
}

fn oct(n: Vec3) -> u32 {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-9);
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let (x, y) = if n.z < 0.0 {
        ((1.0 - n.y.abs()) * sign(n.x), (1.0 - n.x.abs()) * sign(n.y))
    } else {
        (n.x, n.y)
    };
    let q = |v: f32| u32::from((v.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16);
    q(x) | (q(y) << 16)
}

/// The arrays of the binding order of `pathtrace.wgsl`.
pub struct Packed {
    pub nodes: Vec<u32>,
    pub geo: Vec<u32>,
    pub attr: Vec<u32>,
    pub mats: Vec<u32>,
    pub records: Vec<u32>,
    pub lights: Vec<Light>,
    pub depth: usize,
}

/// Puts the triangles of the world in the order of the tree and packs them.
pub fn pack(world: &mut World) -> Packed {
    let (nodes, order, depth) = wide_nodes(world);
    let tris: Vec<Tri> = order
        .iter()
        .map(|&i| world.tris[i as usize].clone())
        .collect();
    world.tris = tris;

    let mut lights = Vec::new();
    let mut attr: Vec<u32> = Vec::new();
    let mut geo: Vec<u32> = Vec::new();
    let mut records: Vec<u32> = Vec::new();
    let glow: Vec<Vec3> = (0..world.mats.len() as u32)
        .map(|m| {
            if world.mats[m as usize].group.is_some() {
                mean_glow(world, m)
            } else {
                Vec3::ZERO
            }
        })
        .collect();
    for (i, t) in world.tris.iter().enumerate() {
        let (e1, e2) = (t.p[1] - t.p[0], t.p[2] - t.p[0]);
        let cross = e1.cross(e2);
        let mut light = NONE;
        if t.flags & F_EMIT != 0 {
            light = lights.len() as u32;
            let area = cross.length() * 0.5;
            let group = world.mats[t.mat as usize].group.expect("group");
            records.extend([(i as f32).to_bits(), area.to_bits(), 0, 0]);
            records.extend([0; 8]);
            records.extend([0, group as u32, 0, 0]);
            lights.push(Light {
                tri: i as u32,
                lamp: 0,
                group,
                center: (t.p[0] + t.p[1] + t.p[2]) / 3.0,
                normal: Some(cross.normalize_or(Vec3::Z)),
                power: glow[t.mat as usize] * area,
            });
        }
        let push = |out: &mut Vec<u32>, v: Vec3, w: u32| {
            out.extend(v.to_array().map(f32::to_bits));
            out.push(w);
        };
        push(&mut geo, t.p[0], t.mat);
        push(&mut geo, e1, t.flags);
        push(&mut geo, e2, 0);
        let d = |a: [f32; 2], b: [f32; 2]| [(a[0] - b[0]).to_bits(), (a[1] - b[1]).to_bits()];
        // Whole repeats of the picture are left out: large numbers lose the fine part.
        let base = t.uv[0].map(|v| (v - v.floor()).to_bits());
        attr.extend(base);
        attr.extend(d(t.uv[1], t.uv[0]));
        attr.extend(d(t.uv[2], t.uv[0]));
        attr.extend([light, 0]);
        let n = t.n.unwrap_or([Vec3::Z; 3]).map(oct);
        attr.extend([n[0], n[1], n[2], 0]);
    }
    for (i, l) in world.lamps.iter().enumerate() {
        records.extend([l.at.x, l.at.y, l.at.z, l.radius].map(f32::to_bits));
        records.extend([l.dir.x, l.dir.y, l.dir.z, l.cone[1]].map(f32::to_bits));
        records.extend([l.color.x, l.color.y, l.color.z, l.cone[0]].map(f32::to_bits));
        records.extend([1, l.group as u32, 0, 0]);
        lights.push(Light {
            tri: NONE,
            lamp: i,
            group: l.group,
            center: l.at,
            normal: (l.cone[1] > 0.0).then_some(l.dir),
            power: l.color,
        });
    }
    let mut mats: Vec<u32> = Vec::new();
    for m in &world.mats {
        mats.extend([m.pic.first, m.pic.w, m.pic.h, 0]);
        mats.extend([m.rough, m.f0, m.metal, m.bump].map(f32::to_bits));
        let group = m.group.map_or(0.0, |g| g as f32 + 1.0);
        mats.extend([m.coat, m.coat_rough, m.through, group].map(f32::to_bits));
    }
    Packed {
        nodes,
        geo,
        attr,
        mats,
        records,
        lights,
        depth,
    }
}

/// The box tree with both children's boxes in each node, 16 numbers a node.
fn wide_nodes(world: &World) -> (Vec<u32>, Vec<u32>, usize) {
    let bounds: Vec<_> = world
        .tris
        .iter()
        .map(|t| {
            let grow = Vec3::splat(0.01);
            (
                t.p[0].min(t.p[1]).min(t.p[2]) - grow,
                t.p[0].max(t.p[1]).max(t.p[2]) + grow,
            )
        })
        .collect();
    let (nodes, order, depth) = build_sah_tree(&bounds);
    let mut number = vec![NONE; nodes.len()];
    let mut inner = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.tri_count == 0 {
            number[i] = inner.len() as u32;
            inner.push(i);
        }
    }
    let mut out = Vec::with_capacity(inner.len() * 16);
    let mut side = |n: Option<usize>| match n {
        Some(i) => {
            let c = &nodes[i];
            let first = if c.tri_count > 0 {
                c.left_or_first
            } else {
                number[i]
            };
            out.extend(c.aabb_min.map(f32::to_bits));
            out.push(first);
            out.extend(c.aabb_max.map(f32::to_bits));
            out.push(c.tri_count);
        }
        None => {
            out.extend([1e30f32.to_bits(); 3]);
            out.push(NONE);
            out.extend([1e30f32.to_bits(); 3]);
            out.push(0);
        }
    };
    if inner.is_empty() {
        side(Some(0));
        side(None);
    }
    for &i in &inner {
        let left = nodes[i].left_or_first as usize;
        side(Some(left));
        side(Some(left + 1));
    }
    (out, order, depth)
}

/// A grid over the map with the chance of each lamp to be tried from there.
pub struct Cells {
    pub min: Vec3,
    pub size: f32,
    pub dim: [u32; 3],
}

impl Cells {
    /// At most `most` numbers in the table.
    pub fn new(world: &World, lights: usize, size: f32, most: f32) -> Self {
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for t in &world.tris {
            for p in t.p {
                min = min.min(p);
                max = max.max(p);
            }
        }
        let mut size = size;
        loop {
            let dim = ((max - min) / size).ceil().max(Vec3::ONE);
            if dim.x * dim.y * dim.z * lights.max(1) as f32 <= most {
                return Self {
                    min,
                    size,
                    dim: [dim.x as u32, dim.y as u32, dim.z as u32],
                };
            }
            size *= 1.15;
        }
    }

    /// For each cell the running sum of how much each light can matter there.
    pub fn table(&self, lights: &[Light], strength: &dyn Fn(usize) -> Vec3) -> Vec<f32> {
        let mut out = Vec::new();
        let half = self.size * 0.5;
        for z in 0..self.dim[2] {
            for y in 0..self.dim[1] {
                for x in 0..self.dim[0] {
                    let c = self.min + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * self.size;
                    let mut sum = 0.0;
                    let first = out.len();
                    for l in lights {
                        let d = c - l.center;
                        let gap = (d.abs() - half).max(Vec3::ZERO).length_squared();
                        let mut w =
                            (l.power * strength(l.group)).element_sum() / (gap + half * half * 0.5);
                        if let Some(n) = l.normal {
                            // The most any corner of the cell is in front of the lamp.
                            let front = d.dot(n) + half * n.abs().element_sum();
                            if front <= 0.0 {
                                w = 0.0;
                            } else {
                                w *= (front / (gap.sqrt() + half)).clamp(0.05, 1.0);
                            }
                        }
                        sum += w;
                        out.push(sum);
                    }
                    if sum > 0.0 {
                        for v in &mut out[first..] {
                            *v /= sum;
                        }
                        // The last useful entry must catch every random number.
                        let last = out.len() - 1;
                        out[last] = out[last].max(1.0);
                    }
                }
            }
        }
        out
    }
}

/// Mean light a square unit of the lamp's surface gives with a strength of 1.
fn mean_glow(world: &World, mat: u32) -> Vec3 {
    let pic = world.mats[mat as usize].pic;
    let (first, count) = (pic.first as usize, (pic.w * pic.h) as usize);
    let mut sum = Vec3::ZERO;
    for i in first..first + count {
        let c = world.texels[i].to_le_bytes();
        let glow = f32::from(world.surf[i].to_le_bytes()[3]) / 255.0;
        sum += Vec3::from([0, 1, 2].map(|k| (f32::from(c[k]) / 255.0).powi(2))) * glow;
    }
    sum / count.max(1) as f32
}

pub struct Probe {
    pub at: Vec3,
    pub normal: Vec3,
    pub baked: Vec3,
    /// The compiler cut it off: the light was at least this strong.
    pub clipped: bool,
    /// The light style this is the light of.
    pub style: usize,
}

/// Random luxels of the world with the light the map compiler stored there. The compiler wrote the
/// square root of the light.
pub fn luxels(map: &BspMap, count: usize, lamps: &HashSet<usize>) -> Vec<Probe> {
    let world = &map.models[0];
    let faces: Vec<_> = (world.first_face as usize..(world.first_face + world.num_faces) as usize)
        .filter(|&f| {
            let face = &map.faces[f];
            let tex = &map.texinfos[usize::from(face.texinfo)];
            let name = map.textures.get(tex.miptex as usize).map(|t| &t.name);
            face.lightmap_offset >= 0
                && face.styles[0] < 64
                && tex.flags & 1 == 0
                && !lamps.contains(&(tex.miptex as usize))
                && name.is_some_and(|n| {
                    !n.contains('~') && !n.starts_with('!') && !n.eq_ignore_ascii_case("sky")
                })
        })
        .filter_map(|f| Some((f, map.face_shape(f)?)))
        .filter(|(_, s)| s.verts.len() > 2)
        .collect();
    if faces.is_empty() {
        return Vec::new();
    }
    let area = |s: &cs_assets::bsp::FaceShape| {
        (1..s.verts.len() - 1)
            .map(|i| {
                (s.verts[i].0 - s.verts[0].0)
                    .cross(s.verts[i + 1].0 - s.verts[0].0)
                    .length()
            })
            .sum::<f32>()
    };
    // Between area and number of faces: small faces are where the detail is.
    let mut sums = Vec::new();
    let mut sum = 0.0;
    for (_, s) in &faces {
        sum += area(s).sqrt();
        sums.push(sum);
    }
    let mut state = 0x1234_5678u32;
    let mut rnd = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as f32 / u32::MAX as f32
    };
    let mut out = Vec::new();
    let mut tries = 0;
    while out.len() < count && tries < count * 20 {
        tries += 1;
        let r = rnd() * sum;
        let (f, s) = &faces[sums.partition_point(|&v| v < r).min(faces.len() - 1)];
        let k = 1 + ((rnd() * (s.verts.len() - 2) as f32) as usize).min(s.verts.len() - 3);
        let (a, b) = (rnd().sqrt(), rnd());
        let p =
            s.verts[0].0 * (1.0 - a) + s.verts[k].0 * (a * (1.0 - b)) + s.verts[k + 1].0 * (a * b);
        let st = [
            p.dot(s.texinfo.s_vec) + s.texinfo.s_shift,
            p.dot(s.texinfo.t_vec) + s.texinfo.t_shift,
        ];
        let w = (s.extents[0] / 16.0) as usize + 1;
        let h = (s.extents[1] / 16.0) as usize + 1;
        let x = (((st[0] - s.texture_mins[0]) / 16.0).round().max(0.0) as usize).min(w - 1);
        let y = (((st[1] - s.texture_mins[1]) / 16.0).round().max(0.0) as usize).min(h - 1);
        // The light of each style lies behind that of the one before.
        let face = &map.faces[*f];
        let layers = face.styles.iter().take_while(|s| **s < 64).count();
        let layer = if layers > 1 {
            ((rnd() * layers as f32) as usize).min(layers - 1)
        } else {
            0
        };
        let at = face.lightmap_offset as usize + (layer * w * h + y * w + x) * 3;
        let Some(px) = map.lighting.get(at..at + 3) else {
            continue;
        };
        out.push(Probe {
            at: p + s.normal * 0.5,
            normal: s.normal,
            baked: Vec3::from([0, 1, 2].map(|c| (f32::from(px[c]) / 255.0).powi(2))),
            clipped: px.iter().any(|&v| v >= 250),
            style: usize::from(face.styles[layer]),
        });
    }
    out
}

/// Strengths >= 0 whose sum comes nearest to the baked light. Dark places count as much as bright
/// ones, and places that fit badly (a lamp we do not know) count less.
pub fn fit(rows: &[Vec<f32>], want: &[f32], clipped: &[bool]) -> Vec<f32> {
    let n = rows[0].len();
    let mut x = vec![0.0f32; n];
    let mut weight = vec![1.0f32; rows.len()];
    for round in 0..12 {
        let mut ata = vec![vec![0.0f64; n]; n];
        let mut atb = vec![0.0f64; n];
        for ((row, &b), &w) in rows.iter().zip(want).zip(&weight) {
            let k = f64::from(w / (b + 0.004).powi(2));
            for i in 0..n {
                atb[i] += k * f64::from(row[i] * b);
                for j in 0..n {
                    ata[i][j] += k * f64::from(row[i] * row[j]);
                }
            }
        }
        for _ in 0..400 {
            for i in 0..n {
                if ata[i][i] <= 1e-12 {
                    continue;
                }
                let r: f64 = (0..n)
                    .filter(|&j| j != i)
                    .map(|j| ata[i][j] * f64::from(x[j]))
                    .sum();
                x[i] = ((atb[i] - r) / ata[i][i]).max(0.0) as f32;
            }
        }
        if round < 11 {
            for (((row, &b), w), &cut) in rows.iter().zip(want).zip(&mut weight).zip(clipped) {
                let is: f32 = row.iter().zip(&x).map(|(a, x)| a * x).sum();
                let off = (is - b).abs() / (b + 0.004);
                *w = if cut && is >= b {
                    0.0
                } else {
                    1.0 / (1.0 + (off / 0.5).powi(2))
                };
            }
        }
    }
    x
}
