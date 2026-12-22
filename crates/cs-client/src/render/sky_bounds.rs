//! The part of each sky side that is on screen (`hw.dll` `R_AddSkyBoxSurface`, `0x1024fae0`).
//!
//! Retail draws every side of the sky box as one quad that spans the visible sky surfaces only, and
//! keeps the texture coordinates of its corners half a texel (of a 256 texture) inside the picture
//! (`0x102510f0`). The coordinates in between are interpolated, so where a texel lands depends on
//! how much of the side is visible.

use cs_assets::bsp::BspMap;
use glam::{Mat4, Vec2, Vec3};

use crate::render::bsp_renderer::BspPvsData;

/// `0x102510f0`: the coordinates of a corner stay in `1/512 ..= 511/512`.
const EDGE: f32 = 1.0 / 512.0;

/// Clip planes of the six sides (`0x103230f8`).
const SKY_CLIP: [Vec3; 6] = [
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(1.0, -1.0, 0.0),
    Vec3::new(0.0, -1.0, 1.0),
    Vec3::new(0.0, 1.0, 1.0),
    Vec3::new(1.0, 0.0, 1.0),
    Vec3::new(-1.0, 0.0, 1.0),
];

/// Texture coordinates `0..=1` of the visible part of one side; empty while `min > max`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SideBounds {
    pub min: Vec2,
    pub max: Vec2,
}

impl SideBounds {
    pub const EMPTY: Self = Self {
        min: Vec2::splat(f32::MAX),
        max: Vec2::splat(f32::MIN),
    };
    pub const FULL: Self = Self {
        min: Vec2::ZERO,
        max: Vec2::ONE,
    };

    /// `[offset u, offset v, scale u, scale v]` that maps the plain coordinates of a side to the
    /// ones retail interpolates between the corners.
    pub fn uv_map(&self) -> [f32; 4] {
        let axis = |lo: f32, hi: f32| {
            let (lo, hi) = (lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0));
            if hi <= lo {
                return (0.0, 1.0);
            }
            let (from, to) = (lo.clamp(EDGE, 1.0 - EDGE), hi.clamp(EDGE, 1.0 - EDGE));
            let scale = (to - from) / (hi - lo);
            (from - lo * scale, scale)
        };
        let (ou, su) = axis(self.min.x, self.max.x);
        let (ov, sv) = axis(self.min.y, self.max.y);
        [ou, ov, su, sv]
    }
}

/// Side (in [`cs_assets::scheme::SKYBOX_SUFFIXES`] order) and texture coordinates of a direction,
/// for the side that `toward` points at.
fn side_of(toward: Vec3) -> usize {
    let a = toward.abs();
    if a.x > a.y && a.x > a.z {
        if toward.x < 0.0 { 2 } else { 0 }
    } else if a.y > a.z && a.y > a.x {
        if toward.y < 0.0 { 3 } else { 1 }
    } else if toward.z < 0.0 {
        5
    } else {
        4
    }
}

fn side_uv(side: usize, d: Vec3) -> Vec2 {
    let (s, t) = match side {
        0 => (-d.y / d.x, d.z / d.x),
        1 => (d.x / d.y, d.z / d.y),
        2 => (d.y / -d.x, d.z / -d.x),
        3 => (-d.x / -d.y, d.z / -d.y),
        4 => (-d.y / d.z, -d.x / d.z),
        _ => (-d.y / -d.z, d.x / -d.z),
    };
    Vec2::new((s + 1.0) * 0.5, 1.0 - (t + 1.0) * 0.5)
}

/// `0x1024fae0`: cuts a polygon (relative to the eye) along the edges of the box and adds each piece
/// to its side.
fn add_polygon(poly: &[Vec3], stage: usize, bounds: &mut [SideBounds; 6]) {
    if poly.is_empty() {
        return;
    }
    let Some(plane) = SKY_CLIP.get(stage) else {
        let side = side_of(poly.iter().sum());
        for &p in poly {
            let uv = side_uv(side, p);
            bounds[side].min = bounds[side].min.min(uv);
            bounds[side].max = bounds[side].max.max(uv);
        }
        return;
    };
    // Retail compares both sides with +0.1.
    let dist: Vec<f32> = poly.iter().map(|p| p.dot(*plane)).collect();
    let front = |d: f32| d > 0.1;
    if dist.iter().all(|&d| front(d)) || !dist.iter().any(|&d| front(d)) {
        return add_polygon(poly, stage + 1, bounds);
    }
    let (mut near, mut far) = (Vec::new(), Vec::new());
    for i in 0..poly.len() {
        let j = (i + 1) % poly.len();
        if front(dist[i]) {
            near.push(poly[i]);
        } else {
            far.push(poly[i]);
        }
        if front(dist[i]) != front(dist[j]) {
            let mid = poly[i] + (poly[j] - poly[i]) * (dist[i] / (dist[i] - dist[j]));
            near.push(mid);
            far.push(mid);
        }
    }
    add_polygon(&near, stage + 1, bounds);
    add_polygon(&far, stage + 1, bounds);
}

struct SkyNode {
    normal: Vec3,
    dist: f32,
    children: [i32; 2],
    mins: Vec3,
    maxs: Vec3,
    /// Indices into [`SkyBounds::faces`] of the sky faces on this node's plane.
    faces: Vec<usize>,
}

struct SkyFace {
    back: bool,
    points: Vec<Vec3>,
}

/// The sky surfaces of a map with the tree that decides which ones are drawn.
pub struct SkyBounds {
    pvs: BspPvsData,
    nodes: Vec<SkyNode>,
    leaf_faces: Vec<Vec<usize>>,
    faces: Vec<SkyFace>,
    cached_leaf: Option<usize>,
    /// Leafs the eye may see; empty = all of them.
    visible: Vec<bool>,
    marked: Vec<bool>,
}

struct Walk<'a> {
    eye: Vec3,
    frustum: [(Vec3, f32); 4],
    bounds: &'a mut [SideBounds; 6],
}

impl SkyBounds {
    /// `None` when the map has no sky.
    pub fn from_map(map: &BspMap) -> Option<Self> {
        let mut by_map_face = std::collections::HashMap::new();
        let mut faces = Vec::new();
        for (index, points) in map.sky_face_polygons() {
            by_map_face.insert(index, faces.len());
            faces.push(SkyFace {
                back: map.faces[index].plane_side != 0,
                points,
            });
        }
        if faces.is_empty() {
            return None;
        }
        let v = |a: [i16; 3]| Vec3::from(a.map(f32::from));
        let nodes = map
            .nodes
            .iter()
            .map(|n| {
                let plane = map.planes.get(n.plane as usize);
                let first = usize::from(n.first_face);
                SkyNode {
                    normal: plane.map_or(Vec3::Z, |p| p.normal),
                    dist: plane.map_or(0.0, |p| p.dist),
                    children: n.children.map(i32::from),
                    mins: v(n.mins),
                    maxs: v(n.maxs),
                    faces: (first..first + usize::from(n.num_faces))
                        .filter_map(|f| by_map_face.get(&f).copied())
                        .collect(),
                }
            })
            .collect();
        let leaf_faces = map
            .leafs
            .iter()
            .map(|l| {
                let first = usize::from(l.first_mark_surface);
                let end = first + usize::from(l.num_mark_surfaces);
                map.mark_surfaces
                    .get(first..end)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|&f| by_map_face.get(&usize::from(f)).copied())
                    .collect()
            })
            .collect();
        Some(Self {
            pvs: BspPvsData::from_map(map),
            nodes,
            leaf_faces,
            marked: vec![false; faces.len()],
            faces,
            cached_leaf: None,
            visible: Vec::new(),
        })
    }

    /// The visible part of every side for an eye and its `clip = view_proj * world` matrix.
    pub fn visible_sides(&mut self, eye: Vec3, view_proj: Mat4) -> [SideBounds; 6] {
        let leaf = self.pvs.find_leaf(eye);
        if self.cached_leaf != Some(leaf) {
            self.cached_leaf = Some(leaf);
            if !self
                .pvs
                .visible_faces_into(leaf, 0, &mut self.visible, &mut Vec::new())
            {
                self.visible.clear();
            }
        }
        self.marked.fill(false);
        let (x, y, w) = (view_proj.row(0), view_proj.row(1), view_proj.row(3));
        let mut bounds = [SideBounds::EMPTY; 6];
        let mut walk = Walk {
            eye,
            frustum: [w + x, w - x, w + y, w - y].map(|p| (p.truncate(), p.w)),
            bounds: &mut bounds,
        };
        self.walk(self.pvs.head_node, 0, &mut walk);
        bounds
    }

    /// `R_RecursiveWorldNode`: the near side marks its surfaces first, then the node adds the ones
    /// that face the eye, then the far side follows.
    fn walk(&mut self, index: i32, depth: usize, w: &mut Walk) {
        if index < 0 {
            let leaf = (-index - 1) as usize;
            let seen = leaf > 0
                && (self.visible.is_empty()
                    || self.visible.get(leaf - 1).copied().unwrap_or(false));
            if seen && let Some(faces) = self.leaf_faces.get(leaf) {
                for &f in faces {
                    self.marked[f] = true;
                }
            }
            return;
        }
        let Some(node) = self.nodes.get(index as usize) else {
            return;
        };
        let outside = |&(n, d): &(Vec3, f32)| {
            let far = Vec3::select(n.cmpge(Vec3::ZERO), node.maxs, node.mins);
            n.dot(far) + d < 0.0
        };
        // A broken map may loop; no real tree is as deep as it has nodes.
        if depth > self.nodes.len() || w.frustum.iter().any(outside) {
            return;
        }
        let back = node.normal.dot(w.eye) - node.dist < 0.0;
        let children = node.children;
        self.walk(children[usize::from(back)], depth + 1, w);
        for &f in &self.nodes[index as usize].faces {
            if self.marked[f] && self.faces[f].back == back {
                let poly: Vec<Vec3> = self.faces[f].points.iter().map(|p| *p - w.eye).collect();
                add_polygon(&poly, 0, w.bounds);
            }
        }
        self.walk(children[usize::from(!back)], depth + 1, w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_side_keeps_half_a_texel_from_the_edge_and_a_part_only_at_the_edge() {
        let [ou, ov, su, sv] = SideBounds::FULL.uv_map();
        assert_eq!([ou, ov], [EDGE; 2]);
        assert!((ou + su - (1.0 - EDGE)).abs() < 1e-6 && (ov + sv - (1.0 - EDGE)).abs() < 1e-6);

        let part = SideBounds {
            min: Vec2::new(0.0, 0.25),
            max: Vec2::new(0.5, 0.75),
        };
        let [ou, ov, su, sv] = part.uv_map();
        assert!((ou - EDGE).abs() < 1e-6 && (ou + 0.5 * su - 0.5).abs() < 1e-6);
        assert!(ov.abs() < 1e-6 && (sv - 1.0).abs() < 1e-6);
        assert_eq!(SideBounds::EMPTY.uv_map(), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_polygon_over_an_edge_of_the_box_counts_for_both_sides() {
        let mut b = [SideBounds::EMPTY; 6];
        // A wall at x = 100 from y = -50 to y = 200: side `rt` up to its edge, then `bk`.
        let wall = [
            Vec3::new(100.0, -50.0, -20.0),
            Vec3::new(100.0, 200.0, -20.0),
            Vec3::new(100.0, 200.0, 30.0),
            Vec3::new(100.0, -50.0, 30.0),
        ];
        add_polygon(&wall, 0, &mut b);
        let near = |a: Vec2, x: f32, y: f32| (a - Vec2::new(x, y)).abs().max_element() < 2e-3;
        assert!(
            near(b[0].min, 0.0, 0.35) && near(b[0].max, 0.75, 0.6),
            "{:?}",
            b[0]
        );
        assert!(
            near(b[1].min, 0.75, 0.35) && near(b[1].max, 1.0, 0.6),
            "{:?}",
            b[1]
        );
        assert!(b[2..].iter().all(|s| *s == SideBounds::EMPTY));
    }

    #[test]
    fn side_coordinates_agree_with_the_drawn_quads() {
        for (side, quad) in crate::render::skybox::goldsrc_sky_face_quads()
            .into_iter()
            .enumerate()
        {
            let q = quad.map(Vec3::from);
            assert_eq!(side_of(q.iter().sum()), side);
            for (p, uv) in q
                .into_iter()
                .zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
            {
                assert_eq!(side_uv(side, p).to_array(), uv, "side {side} corner {p}");
            }
        }
    }
}
