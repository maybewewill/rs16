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

struct SurfaceNode {
    normal: Vec3,
    dist: f32,
    children: [i32; 2],
    mins: Vec3,
    maxs: Vec3,
    /// Places in the list given to [`SurfaceTree::new`] of the faces on this node's plane.
    faces: Vec<usize>,
}

/// The four sides of the view (`hw.dll` `0x10dc55c0`); retail has no near and far plane here.
#[derive(Debug, Clone, Copy)]
pub struct Frustum([(Vec3, f32); 4]);

impl Frustum {
    /// `view_proj` maps the world to clip space.
    pub fn new(view_proj: Mat4) -> Self {
        let (x, y, w) = (view_proj.row(0), view_proj.row(1), view_proj.row(3));
        Self([w + x, w - x, w + y, w - y].map(|p| (p.truncate(), p.w)))
    }

    /// `R_CullBox` (`hw.dll` `0x102424d0`): the box lies wholly outside one of the sides.
    pub fn culls_box(&self, mins: Vec3, maxs: Vec3) -> bool {
        self.0.iter().any(|&(n, d)| {
            let far = Vec3::select(n.cmpge(Vec3::ZERO), maxs, mins);
            n.dot(far) + d < 0.0
        })
    }
}

/// `R_RecursiveWorldNode` (`hw.dll` `0x1024b9b0`) for some of the world's faces.
pub(super) struct SurfaceTree {
    pvs: BspPvsData,
    nodes: Vec<SurfaceNode>,
    leaf_faces: Vec<Vec<usize>>,
    /// The face looks against the normal of its plane.
    back: Vec<bool>,
    cached_leaf: Option<usize>,
    /// Leafs the eye may see; empty = all of them.
    visible: Vec<bool>,
    marked: Vec<bool>,
}

impl SurfaceTree {
    /// `faces` are indices into [`BspMap::faces`].
    pub(super) fn new(map: &BspMap, faces: &[usize]) -> Self {
        let by_map_face: std::collections::HashMap<usize, usize> =
            faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
        let v = |a: [i16; 3]| Vec3::from(a.map(f32::from));
        let nodes = map
            .nodes
            .iter()
            .map(|n| {
                let plane = map.planes.get(n.plane as usize);
                let first = usize::from(n.first_face);
                SurfaceNode {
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
        Self {
            pvs: BspPvsData::from_map(map),
            nodes,
            leaf_faces,
            back: faces
                .iter()
                .map(|&f| map.faces[f].plane_side != 0)
                .collect(),
            cached_leaf: None,
            visible: Vec::new(),
            marked: vec![false; faces.len()],
        }
    }

    /// Calls `draw` with the place in the list of every face that is drawn, near to far.
    pub(super) fn visit(&mut self, eye: Vec3, view_proj: Mat4, draw: &mut dyn FnMut(usize)) {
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
        self.walk(self.pvs.head_node, 0, eye, &Frustum::new(view_proj), draw);
    }

    /// The near side marks its surfaces first, then the node adds the ones that face the eye, then
    /// the far side follows.
    fn walk(
        &mut self,
        index: i32,
        depth: usize,
        eye: Vec3,
        frustum: &Frustum,
        draw: &mut dyn FnMut(usize),
    ) {
        if index < 0 {
            let leaf = (-index - 1) as usize;
            let seen = leaf > 0
                && (self.visible.is_empty()
                    || self.visible.get(leaf - 1).copied().unwrap_or(false))
                && self
                    .pvs
                    .leaf_box(leaf)
                    .is_some_and(|(mins, maxs)| !frustum.culls_box(mins, maxs));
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
        // A broken map may loop; no real tree is as deep as it has nodes.
        if depth > self.nodes.len() || frustum.culls_box(node.mins, node.maxs) {
            return;
        }
        let back = node.normal.dot(eye) - node.dist < 0.0;
        let children = node.children;
        self.walk(children[usize::from(back)], depth + 1, eye, frustum, draw);
        for &f in &self.nodes[index as usize].faces {
            if self.marked[f] && self.back[f] == back {
                draw(f);
            }
        }
        self.walk(children[usize::from(!back)], depth + 1, eye, frustum, draw);
    }
}

/// The sky surfaces of a map with the tree that decides which ones are drawn.
pub struct SkyBounds {
    tree: SurfaceTree,
    polygons: Vec<Vec<Vec3>>,
}

impl SkyBounds {
    /// `None` when the map has no sky.
    pub fn from_map(map: &BspMap) -> Option<Self> {
        let (faces, polygons): (Vec<_>, Vec<_>) = map.sky_face_polygons().into_iter().unzip();
        (!faces.is_empty()).then(|| Self {
            tree: SurfaceTree::new(map, &faces),
            polygons,
        })
    }

    /// The visible part of every side for an eye and its `clip = view_proj * world` matrix.
    pub fn visible_sides(&mut self, eye: Vec3, view_proj: Mat4) -> [SideBounds; 6] {
        let mut bounds = [SideBounds::EMPTY; 6];
        let polygons = &self.polygons;
        self.tree.visit(eye, view_proj, &mut |f| {
            let poly: Vec<Vec3> = polygons[f].iter().map(|p| *p - eye).collect();
            add_polygon(&poly, 0, &mut bounds);
        });
        bounds
    }
}

/// The water of the world, to know which of it a picture draws last.
pub(super) struct WorldWater {
    tree: SurfaceTree,
    /// Texture index and [`cs_assets::bsp::RenderBatch::water_fog`] of each face.
    faces: Vec<(usize, [u8; 4])>,
}

impl WorldWater {
    /// `None` when the world has no water; `fogs` holds the fog of each water texture.
    pub(super) fn from_map(
        map: &BspMap,
        fogs: &std::collections::HashMap<usize, [u8; 4]>,
    ) -> Option<Self> {
        let world = map.models.first()?;
        let first = world.first_face.max(0) as usize;
        let end = first
            .saturating_add(world.num_faces.max(0) as usize)
            .min(map.faces.len());
        let (indices, faces): (Vec<_>, Vec<_>) = (first.min(end)..end)
            .filter_map(|index| {
                let texinfo = map.texinfos.get(map.faces[index].texinfo as usize)?;
                let texture = usize::try_from(texinfo.miptex).ok()?;
                Some((index, (texture, *fogs.get(&texture)?)))
            })
            .unzip();
        (!indices.is_empty()).then(|| Self {
            tree: SurfaceTree::new(map, &indices),
            faces,
        })
    }

    /// The fog of the water that is drawn last: retail goes through the textures of the map in
    /// order (`hw.dll` `0x1024ac90`). `None` when no water is in view.
    pub(super) fn last_drawn(&mut self, eye: Vec3, view_proj: Mat4) -> Option<[u8; 4]> {
        let mut last: Option<(usize, [u8; 4])> = None;
        let faces = &self.faces;
        self.tree.visit(eye, view_proj, &mut |f| {
            if last.is_none_or(|l| l.0 < faces[f].0) {
                last = Some(faces[f]);
            }
        });
        last.map(|l| l.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks level from `eye` to `to`, 90 degrees wide and high.
    fn view(eye: Vec3, to: Vec3) -> Mat4 {
        let dir = to - eye;
        let camera = crate::camera::Camera {
            position: eye,
            yaw_deg: dir.y.atan2(dir.x).to_degrees(),
            pitch_deg: 0.0,
            roll_deg: 0.0,
        };
        camera.proj_matrix(512.0, 512.0, 90.0, "widescreen") * camera.view_matrix()
    }

    #[test]
    fn a_box_is_culled_only_when_one_side_has_all_of_it() {
        let f = Frustum::new(view(Vec3::ZERO, Vec3::X));
        let culls = |x: f32, y: f32| {
            let c = Vec3::new(x, y, 0.0);
            f.culls_box(c - 10.0, c + 10.0)
        };
        assert!(!culls(100.0, 0.0));
        assert!(!culls(100.0, 115.0), "touches the side of the view");
        assert!(culls(100.0, 125.0));
        assert!(culls(-100.0, 0.0), "behind the eye");
    }

    /// Water with texture 1 at x > 0 and with texture 5 at x < 0, both at z = 0.
    fn two_waters() -> BspMap {
        use cs_assets::bsp::{BspModel, Face, Leaf, LightmapAtlas, Node, Plane, TexInfo};
        let node = |plane, children, mins, maxs, first_face, num_faces| Node {
            plane,
            children,
            mins,
            maxs,
            first_face,
            num_faces,
        };
        let leaf = |mins, maxs, first_mark_surface, num_mark_surfaces| Leaf {
            contents: -1,
            vis_offset: -1,
            mins,
            maxs,
            first_mark_surface,
            num_mark_surfaces,
            ambient_levels: [0; 4],
        };
        let face = |texinfo| Face {
            plane: 1,
            plane_side: 0,
            first_edge: 0,
            num_edges: 4,
            texinfo,
            styles: [255; 4],
            lightmap_offset: -1,
        };
        let texinfo = |miptex| TexInfo {
            s_vec: Vec3::X,
            s_shift: 0.0,
            t_vec: Vec3::Y,
            t_shift: 0.0,
            miptex,
            flags: 1,
        };
        let plane = |normal, plane_type| Plane {
            normal,
            dist: 0.0,
            plane_type,
        };
        BspMap {
            name: "waters".into(),
            skyname: String::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: vec![plane(Vec3::X, 0), plane(Vec3::Z, 2)],
            vertices_raw: Vec::new(),
            visibility: Vec::new(),
            nodes: vec![
                node(0, [1, 2], [-500; 3], [500; 3], 0, 0),
                node(1, [-2, -3], [0, -500, -500], [500; 3], 0, 1),
                node(1, [-4, -5], [-500; 3], [0, 500, 500], 1, 1),
            ],
            texinfos: vec![texinfo(1), texinfo(5)],
            faces: vec![face(0), face(1)],
            lighting: Vec::new(),
            clipnodes: Vec::new(),
            leafs: vec![
                leaf([0; 3], [0; 3], 0, 0),
                leaf([0, -500, 0], [500; 3], 0, 1),
                leaf([0, -500, -500], [500, 500, 0], 0, 1),
                leaf([-500, -500, 0], [0, 500, 500], 1, 1),
                leaf([-500; 3], [0, 500, 0], 1, 1),
            ],
            mark_surfaces: vec![0, 1],
            edges: Vec::new(),
            surf_edges: Vec::new(),
            models: vec![BspModel {
                mins: Vec3::splat(-500.0),
                maxs: Vec3::splat(500.0),
                origin: Vec3::ZERO,
                head_nodes: [0; 4],
                vis_leafs: 4,
                first_face: 0,
                num_faces: 2,
            }],
            textures: Vec::new(),
            lightmap_atlas: LightmapAtlas {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        }
    }

    #[test]
    fn the_fog_comes_from_the_last_water_in_view() {
        let (one, five) = ([1; 4], [5; 4]);
        let map = two_waters();
        let mut water =
            WorldWater::from_map(&map, &[(1, one), (5, five)].into()).expect("the map has water");
        let mut last = |eye: [f32; 3], dir: Vec3| {
            let eye = Vec3::from(eye);
            water.last_drawn(eye, view(eye, eye + dir))
        };
        // One side of these views is the plane between the two.
        let (right, left) = (Vec3::new(1.0, 1.0, 0.0), Vec3::new(-1.0, 1.0, 0.0));
        assert_eq!(last([50.0, 0.0, 100.0], right), Some(one));
        assert_eq!(last([-50.0, 0.0, 100.0], left), Some(five));
        // Both in view: the later texture of the map wins, from either side.
        assert_eq!(last([50.0, -400.0, 100.0], Vec3::Y), Some(five));
        assert_eq!(last([-50.0, -400.0, 100.0], Vec3::Y), Some(five));
        assert_eq!(last([50.0, 0.0, 100.0], Vec3::NEG_X), Some(five));
        assert_eq!(last([600.0, 0.0, 100.0], right), None, "looks away");
        assert_eq!(last([50.0, 0.0, -100.0], Vec3::X), None, "from the back");
        assert!(WorldWater::from_map(&map, &[(2, one)].into()).is_none());
    }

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
