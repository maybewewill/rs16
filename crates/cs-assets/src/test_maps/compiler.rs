//! A small map compiler: convex blocks in, a map file with all lumps out. It makes what the tests
//! need and no more: exact walls in all four hulls, faces small enough for the original's light
//! maps, one light value per face, every room seen from every other.

use glam::Vec3;

use crate::bsp::{ClipNode, Face, Leaf, Node, TexInfo};
use crate::demo_pack::bsp_builder::{
    BspModelSpec, ConvexCell, HULL_EXTENTS, HalfSpace, PlaneTable, build_textures_lump,
    clamp_i16_vec, serialize_bsp_v30,
};
use crate::demo_pack::textures::encode_miptex;

const EMPTY: i32 = -1;
const SOLID: i32 = -2;
/// Longest side of a face: the original refuses light maps over 256 units.
const TILE: f32 = 224.0;
/// How far a hull reaches beyond a block, at most.
const AROUND: f32 = 64.0;

/// What a block is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    Solid,
    Water,
    Sky,
    /// A volume nobody sees, solid only for its own entity: triggers, zones, ladders.
    Volume,
}

impl Fill {
    fn contents(self) -> i32 {
        match self {
            Self::Solid | Self::Volume => SOLID,
            Self::Water => -3,
            Self::Sky => -6,
        }
    }

    fn texture(self) -> &'static str {
        match self {
            Self::Solid => "wall",
            Self::Water => "!water",
            Self::Sky => "sky",
            Self::Volume => "aaatrigger",
        }
    }
}

/// A convex block.
#[derive(Debug, Clone)]
pub struct Block {
    planes: Vec<HalfSpace>,
    mins: Vec3,
    maxs: Vec3,
    fill: Fill,
    texture: String,
    /// Light styles that light it beside the steady light, three at most.
    styles: Vec<u8>,
}

impl Block {
    pub fn new(mins: impl Into<Vec3>, maxs: impl Into<Vec3>, fill: Fill) -> Self {
        let (mins, maxs) = (mins.into(), maxs.into());
        Self {
            planes: box_planes(mins, maxs),
            mins,
            maxs,
            fill,
            texture: fill.texture().to_string(),
            styles: Vec::new(),
        }
    }

    pub fn solid(mins: impl Into<Vec3>, maxs: impl Into<Vec3>) -> Self {
        Self::new(mins, maxs, Fill::Solid)
    }

    /// Cuts away what lies in front of the plane through `point` with this normal.
    pub fn cut(mut self, normal: impl Into<Vec3>, point: impl Into<Vec3>) -> Self {
        let normal = normal.into().normalize();
        let dist = normal.dot(point.into());
        self.planes.push(HalfSpace { normal, dist });
        (self.mins, self.maxs) = self.cell().bounds();
        self
    }

    pub fn texture(mut self, name: &str) -> Self {
        self.texture = name.to_string();
        self
    }

    pub fn style(mut self, style: u8) -> Self {
        self.styles.push(style);
        self
    }

    fn cell(&self) -> ConvexCell {
        let mut cell = ConvexCell::from_aabb(self.mins, self.maxs);
        for plane in &self.planes {
            if cell.classify_plane(plane.normal, plane.dist) == (true, true) {
                cell = cell.split(plane.normal, plane.dist).1;
            }
        }
        cell
    }

    /// The planes of the block grown by half a player, with the straight planes of its box, so
    /// that slopes do not reach too far at their edges.
    fn grown(&self, by: Vec3) -> Vec<HalfSpace> {
        let mut out: Vec<HalfSpace> = Vec::new();
        for plane in self.planes.iter().chain(&box_planes(self.mins, self.maxs)) {
            let grown = HalfSpace {
                normal: plane.normal,
                dist: plane.dist + plane.normal.abs().dot(by),
            };
            let same = |p: &HalfSpace| {
                p.normal.dot(grown.normal) > 0.9999 && (p.dist - grown.dist).abs() < 1e-3
            };
            if !out.iter().any(same) {
                out.push(grown);
            }
        }
        out
    }

    fn moved(mut self, by: Vec3) -> Self {
        for plane in &mut self.planes {
            plane.dist += plane.normal.dot(by);
        }
        self.mins += by;
        self.maxs += by;
        self
    }
}

fn box_planes(mins: Vec3, maxs: Vec3) -> Vec<HalfSpace> {
    [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .flat_map(|axis| {
            [
                HalfSpace {
                    normal: axis,
                    dist: axis.dot(maxs),
                },
                HalfSpace {
                    normal: -axis,
                    dist: -axis.dot(mins),
                },
            ]
        })
        .collect()
}

/// A thing of the map; with blocks it is a brush entity.
#[derive(Debug, Clone)]
pub struct Thing {
    keys: Vec<(String, String)>,
    blocks: Vec<Block>,
    /// Where it turns: the blocks are stored around this point.
    origin: Option<Vec3>,
}

impl Thing {
    pub fn new(class: &str) -> Self {
        Self {
            keys: vec![("classname".to_string(), class.to_string())],
            blocks: Vec::new(),
            origin: None,
        }
    }

    pub fn at(class: &str, x: f32, y: f32, z: f32) -> Self {
        Self::new(class).key("origin", format!("{x} {y} {z}"))
    }

    pub fn key(mut self, name: &str, value: impl ToString) -> Self {
        self.keys.push((name.to_string(), value.to_string()));
        self
    }

    pub fn block(mut self, block: Block) -> Self {
        self.blocks.push(block);
        self
    }

    /// A volume as its only block.
    pub fn volume(self, mins: impl Into<Vec3>, maxs: impl Into<Vec3>) -> Self {
        self.block(Block::new(mins, maxs, Fill::Volume))
    }

    pub fn turns_around(mut self, x: f32, y: f32, z: f32) -> Self {
        self.origin = Some(Vec3::new(x, y, z));
        self.key("origin", format!("{x} {y} {z}"))
    }
}

/// A map before it is compiled.
#[derive(Debug, Clone, Default)]
pub struct MapSource {
    /// Keys of the `worldspawn` beside its class.
    pub world_keys: Vec<(String, String)>,
    pub blocks: Vec<Block>,
    pub things: Vec<Thing>,
    /// Without light, as a map built without the light step.
    pub dark: bool,
    /// Textures whose pictures are left to a wad file.
    pub wad_textures: Vec<String>,
}

impl MapSource {
    /// A closed room with walls 32 thick around the space between `mins` and `maxs`; its ceiling
    /// is the sky.
    pub fn room(mins: impl Into<Vec3>, maxs: impl Into<Vec3>) -> Self {
        let (mins, maxs) = (mins.into(), maxs.into());
        let (low, high) = (mins - Vec3::splat(32.0), maxs + Vec3::splat(32.0));
        let mut blocks = Vec::new();
        for axis in 0..3 {
            let mut below = (low, high);
            below.1[axis] = mins[axis];
            let mut above = (low, high);
            above.0[axis] = maxs[axis];
            let fill = if axis == 2 { Fill::Sky } else { Fill::Solid };
            blocks.push(Block::solid(below.0, below.1));
            blocks.push(Block::new(above.0, above.1, fill));
        }
        Self {
            blocks,
            ..Self::default()
        }
    }

    pub fn block(&mut self, block: Block) -> &mut Self {
        self.blocks.push(block);
        self
    }

    pub fn thing(&mut self, thing: Thing) -> &mut Self {
        self.things.push(thing);
        self
    }

    /// The map file.
    pub fn compile(&self) -> Vec<u8> {
        let mut out = Output::new(self);
        let world = out.model(&self.blocks, true);
        let mut models = vec![BspModelSpec {
            vis_leafs: out.leafs.len() as i32 - 1,
            ..world
        }];
        let mut entities = String::new();
        let mut world_keys = vec![("classname".to_string(), "worldspawn".to_string())];
        world_keys.extend(self.world_keys.iter().cloned());
        write_entity(&mut entities, &world_keys);
        for thing in &self.things {
            let mut keys = thing.keys.clone();
            if !thing.blocks.is_empty() {
                keys.push(("model".to_string(), format!("*{}", models.len())));
                let by = -thing.origin.unwrap_or_default();
                let blocks: Vec<Block> = thing.blocks.iter().map(|b| b.clone().moved(by)).collect();
                models.push(out.model(&blocks, false));
            }
            write_entity(&mut entities, &keys);
        }
        entities.push('\0');
        out.write(&entities, &models)
    }
}

fn write_entity(out: &mut String, keys: &[(String, String)]) {
    out.push_str("{\n");
    for (name, value) in keys {
        out.push_str(&format!("\"{name}\" \"{value}\"\n"));
    }
    out.push_str("}\n");
}

/// The lumps while they grow.
struct Output<'a> {
    source: &'a MapSource,
    planes: PlaneTable,
    nodes: Vec<Node>,
    clipnodes: Vec<ClipNode>,
    leafs: Vec<Leaf>,
    vertices: Vec<Vec3>,
    edges: Vec<[u16; 2]>,
    surf_edges: Vec<i32>,
    texinfos: Vec<TexInfo>,
    faces: Vec<Face>,
    lighting: Vec<u8>,
    textures: Vec<String>,
}

/// A block of one hull: its planes and what is inside.
type Grown = (Vec<HalfSpace>, i32);

/// One side of a cut: the space and the blocks that reach into it.
type Side = (ConvexCell, Vec<Grown>);

impl<'a> Output<'a> {
    fn new(source: &'a MapSource) -> Self {
        Self {
            source,
            planes: PlaneTable::default(),
            nodes: Vec::new(),
            clipnodes: Vec::new(),
            leafs: vec![leaf(SOLID, -1, (Vec3::ZERO, Vec3::ZERO))],
            vertices: Vec::new(),
            // Edge 0 cannot be walked backwards, so nobody uses it.
            edges: vec![[0, 0]],
            surf_edges: Vec::new(),
            texinfos: Vec::new(),
            faces: Vec::new(),
            lighting: Vec::new(),
            textures: Vec::new(),
        }
    }

    fn model(&mut self, blocks: &[Block], world: bool) -> BspModelSpec {
        let bounds = |(low, high): (Vec3, Vec3), b: &Block| (low.min(b.mins), high.max(b.maxs));
        let none = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        let (mins, maxs) = blocks.iter().fold(none, bounds);
        // A world ends in its walls, a thing in the open.
        let around = Vec3::splat(if world { 0.0 } else { AROUND });
        let cell = ConvexCell::from_aabb(mins - around, maxs + around);
        let first_node = self.nodes.len();
        let grown: Vec<Grown> = blocks
            .iter()
            .map(|b| (b.grown(Vec3::ZERO), b.fill.contents()))
            .collect();
        let mut head_nodes = [self.node(&cell, &grown), EMPTY, EMPTY, EMPTY];
        for (hull, head) in head_nodes.iter_mut().enumerate().skip(1) {
            let grown: Vec<Grown> = blocks
                .iter()
                .filter(|b| b.fill != Fill::Water)
                .map(|b| (b.grown(HULL_EXTENTS[hull]), SOLID))
                .collect();
            *head = self.clipnode(&cell, &grown);
        }
        let first_face = self.faces.len();
        // Nobody sees a world from outside.
        let seen_from = if world {
            box_planes(mins, maxs)
        } else {
            Vec::new()
        };
        self.model_faces(blocks, first_node, &seen_from);
        BspModelSpec {
            mins,
            maxs,
            origin: Vec3::ZERO,
            head_nodes,
            vis_leafs: 0,
            first_face: first_face as i32,
            num_faces: (self.faces.len() - first_face) as i32,
        }
    }

    /// The tree of what is drawn and shot at; a leaf is -1 minus its number.
    fn node(&mut self, cell: &ConvexCell, blocks: &[Grown]) -> i32 {
        let Some(split) = choose_split(cell, blocks) else {
            let contents = contents_of(cell, blocks);
            if contents == SOLID {
                return -1;
            }
            self.leafs.push(leaf(contents, 0, cell.bounds()));
            return -(self.leafs.len() as i32);
        };
        let (plane, front, back) = self.split(cell, blocks, split);
        let (mins, maxs) = cell.bounds();
        // The first node of the world has to be its root: the original client starts there.
        let at = self.nodes.len();
        self.nodes.push(Node {
            plane: plane as u32,
            children: [-1; 2],
            mins: clamp_i16_vec(mins),
            maxs: clamp_i16_vec(maxs),
            first_face: 0,
            num_faces: 0,
        });
        let children = [self.node(&front.0, &front.1), self.node(&back.0, &back.1)];
        if children == [-1, -1] {
            self.nodes.truncate(at);
            return -1;
        }
        self.nodes[at].children = children.map(|c| c as i16);
        at as i32
    }

    /// The tree of where a player can be; a leaf is its contents.
    fn clipnode(&mut self, cell: &ConvexCell, blocks: &[Grown]) -> i32 {
        let Some(split) = choose_split(cell, blocks) else {
            return contents_of(cell, blocks);
        };
        let (plane, front, back) = self.split(cell, blocks, split);
        let at = self.clipnodes.len();
        self.clipnodes.push(ClipNode {
            plane: plane as i32,
            children: [EMPTY as i16; 2],
        });
        let children = [
            self.clipnode(&front.0, &front.1),
            self.clipnode(&back.0, &back.1),
        ];
        if children[0] == children[1] && children[0] < 0 {
            self.clipnodes.truncate(at);
            return children[0];
        }
        self.clipnodes[at].children = children.map(|c| c as i16);
        at as i32
    }

    fn split(&mut self, cell: &ConvexCell, blocks: &[Grown], by: HalfSpace) -> (usize, Side, Side) {
        let (index, _) = self.planes.intern(by.normal, by.dist);
        let plane = self.planes.planes[index];
        let (front, back) = cell.split(plane.normal, plane.dist);
        let touching = |cell: &ConvexCell| -> Vec<Grown> {
            let near = blocks.iter().filter(|b| !cell.disjoint_from(&b.0));
            near.cloned().collect()
        };
        let (in_front, behind) = (touching(&front), touching(&back));
        (index, (front, in_front), (back, behind))
    }

    /// The faces of a model, those on the plane of a node in one row and named by it.
    fn model_faces(&mut self, blocks: &[Block], first_node: usize, seen_from: &[HalfSpace]) {
        let mut by_node: Vec<Vec<RawFace>> = vec![Vec::new(); self.nodes.len() - first_node];
        let mut rest = Vec::new();
        for (at, block) in blocks.iter().enumerate() {
            if block.fill == Fill::Volume {
                continue;
            }
            for polygon in block.cell().faces {
                let normal = newell(&polygon);
                if block.fill == Fill::Water && normal.z < 0.9 {
                    continue;
                }
                for tile in tiles(polygon, normal) {
                    let middle = tile.iter().sum::<Vec3>() / tile.len() as f32;
                    let outside = middle + normal * 0.5;
                    let hidden = blocks.iter().enumerate().any(|(other, b)| {
                        other != at && b.fill != Fill::Water && holds(&b.planes, outside)
                    });
                    if hidden || !holds(seen_from, outside) {
                        continue;
                    }
                    let (plane, flipped) = self.planes.intern(normal, normal.dot(tile[0]));
                    let face = RawFace {
                        polygon: tile,
                        normal,
                        plane,
                        flipped,
                        block: at,
                    };
                    let node = self.nodes[first_node..]
                        .iter()
                        .position(|n| n.plane as usize == plane);
                    match node {
                        Some(node) => by_node[node].push(face),
                        None => rest.push(face),
                    }
                }
            }
        }
        for (node, faces) in by_node.into_iter().enumerate() {
            let node = first_node + node;
            self.nodes[node].first_face = self.faces.len() as u16;
            self.nodes[node].num_faces = faces.len() as u16;
            for face in faces {
                self.face(face, blocks);
            }
        }
        for face in rest {
            self.face(face, blocks);
        }
    }

    fn face(&mut self, face: RawFace, blocks: &[Block]) {
        let block = &blocks[face.block];
        let texinfo = self.texinfo(block, face.normal);
        let first_edge = self.surf_edges.len() as i32;
        let corners: Vec<u16> = face.polygon.iter().map(|&p| self.vertex(p)).collect();
        for (at, &from) in corners.iter().enumerate() {
            self.surf_edges.push(self.edges.len() as i32);
            self.edges.push([from, corners[(at + 1) % corners.len()]]);
        }
        let mut styles = [255; 4];
        let mut lightmap_offset = -1;
        if block.fill == Fill::Solid && !self.source.dark {
            lightmap_offset = self.lighting.len() as i32;
            let samples = light_samples(&face.polygon, &self.texinfos[texinfo]);
            let steady = (120.0 + 60.0 * face.normal.z + 20.0 * face.normal.x) as u8;
            let switched = block.styles.iter().map(|&style| (style, 90));
            for (place, (style, value)) in std::iter::once((0, steady))
                .chain(switched)
                .take(4)
                .enumerate()
            {
                styles[place] = style;
                self.lighting
                    .extend(std::iter::repeat_n(value, samples * 3));
            }
        }
        self.faces.push(Face {
            plane: face.plane as u16,
            plane_side: u16::from(face.flipped),
            first_edge,
            num_edges: corners.len() as u16,
            texinfo: texinfo as u16,
            styles,
            lightmap_offset,
        });
    }

    fn vertex(&mut self, p: Vec3) -> u16 {
        let near = |q: &Vec3| q.distance_squared(p) < 1e-4;
        let at = self.vertices.iter().position(near).unwrap_or_else(|| {
            self.vertices.push(p);
            self.vertices.len() - 1
        });
        u16::try_from(at).expect("a test map with few corners")
    }

    fn texinfo(&mut self, block: &Block, normal: Vec3) -> usize {
        let known = self.textures.iter().position(|n| *n == block.texture);
        let miptex = known.unwrap_or_else(|| {
            self.textures.push(block.texture.clone());
            self.textures.len() - 1
        }) as i32;
        let (s_vec, t_vec) = texture_axes(normal);
        let flags = i32::from(block.fill != Fill::Solid);
        let same = |t: &TexInfo| t.miptex == miptex && t.s_vec == s_vec && t.t_vec == t_vec;
        self.texinfos.iter().position(same).unwrap_or_else(|| {
            self.texinfos.push(TexInfo {
                s_vec,
                s_shift: 0.0,
                t_vec,
                t_shift: 0.0,
                miptex,
                flags,
            });
            self.texinfos.len() - 1
        })
    }

    fn write(mut self, entities: &str, models: &[BspModelSpec]) -> Vec<u8> {
        // Every room sees every other and everything in them.
        let world_faces = models[0].num_faces as u16;
        let marks: Vec<u16> = (0..world_faces).collect();
        for leaf in self.leafs.iter_mut().skip(1) {
            leaf.num_mark_surfaces = world_faces;
        }
        let visibility = vec![0xFF; self.leafs.len().div_ceil(8).max(1)];
        let pictures: Vec<(&str, Vec<u8>)> = self
            .textures
            .iter()
            .map(|name| (name.as_str(), picture(name, &self.source.wad_textures)))
            .collect();
        serialize_bsp_v30(
            entities.as_bytes(),
            &self.planes.planes,
            &build_textures_lump(&pictures),
            &self.vertices,
            &visibility,
            &self.nodes,
            &self.texinfos,
            &self.faces,
            &self.lighting,
            &self.clipnodes,
            &self.leafs,
            &marks,
            &self.edges,
            &self.surf_edges,
            models,
        )
    }
}

#[derive(Clone)]
struct RawFace {
    polygon: Vec<Vec3>,
    normal: Vec3,
    plane: usize,
    flipped: bool,
    block: usize,
}

fn leaf(contents: i32, vis_offset: i32, (mins, maxs): (Vec3, Vec3)) -> Leaf {
    Leaf {
        contents,
        vis_offset,
        mins: clamp_i16_vec(mins),
        maxs: clamp_i16_vec(maxs),
        first_mark_surface: 0,
        num_mark_surfaces: 0,
        ambient_levels: [0; 4],
    }
}

/// What fills a cell no block cuts any more. Walls win over water.
fn contents_of(cell: &ConvexCell, blocks: &[Grown]) -> i32 {
    blocks
        .iter()
        .filter(|(planes, _)| cell.contained_in(planes))
        .map(|&(_, contents)| contents)
        .min_by_key(|&contents| (contents != SOLID, contents))
        .unwrap_or(EMPTY)
}

/// The plane that cuts the cell and the fewest blocks, or `None` when nothing is left to cut.
fn choose_split(cell: &ConvexCell, blocks: &[Grown]) -> Option<HalfSpace> {
    /// Planes that are tried; more make a better tree and a slower test.
    const TRIED: usize = 24;
    if contents_of(cell, blocks) == SOLID {
        return None;
    }
    let cuts: Vec<&HalfSpace> = blocks
        .iter()
        .flat_map(|b| &b.0)
        .filter(|p| cell.classify_plane(p.normal, p.dist) == (true, true))
        .collect();
    let cost = |plane: &HalfSpace| {
        let cut = blocks.iter().filter(|b| crosses(&b.0, plane)).count();
        let slope = plane.normal.abs().max_element() < 0.999;
        cut * 2 + usize::from(slope)
    };
    let step = (cuts.len() / TRIED).max(1);
    let tried = cuts.into_iter().step_by(step);
    tried.min_by_key(|p| cost(p)).copied()
}

/// Whether a block may lie on both sides of `plane`, told from its straight planes only.
fn crosses(planes: &[HalfSpace], plane: &HalfSpace) -> bool {
    let mut reach = [f32::NEG_INFINITY, f32::INFINITY];
    for p in planes {
        let along = p.normal.dot(plane.normal);
        if along > 0.999 {
            reach[1] = p.dist;
        } else if along < -0.999 {
            reach[0] = -p.dist;
        }
    }
    reach[0] < plane.dist - 0.01 && reach[1] > plane.dist + 0.01
}

fn holds(planes: &[HalfSpace], point: Vec3) -> bool {
    planes.iter().all(|p| p.normal.dot(point) <= p.dist)
}

/// The direction a polygon looks to.
fn newell(polygon: &[Vec3]) -> Vec3 {
    let mut normal = Vec3::ZERO;
    for (at, &p) in polygon.iter().enumerate() {
        normal += p.cross(polygon[(at + 1) % polygon.len()]);
    }
    normal.normalize()
}

fn texture_axes(normal: Vec3) -> (Vec3, Vec3) {
    if normal.z.abs() > 0.7 {
        (Vec3::X, Vec3::NEG_Y)
    } else if normal.x.abs() > normal.y.abs() {
        (Vec3::Y, Vec3::NEG_Z)
    } else {
        (Vec3::X, Vec3::NEG_Z)
    }
}

/// Cuts a polygon along the texture's axes into pieces of at most [`TILE`].
fn tiles(polygon: Vec<Vec3>, normal: Vec3) -> Vec<Vec<Vec3>> {
    let (s, t) = texture_axes(normal);
    let mut done = vec![polygon];
    for axis in [s, t] {
        let mut next = Vec::new();
        for mut piece in done {
            loop {
                let along = piece.iter().map(|p| p.dot(axis));
                let cut = along.fold(f32::INFINITY, f32::min) + TILE;
                if piece.iter().all(|p| p.dot(axis) <= cut + 0.1) {
                    break;
                }
                next.push(clip(&piece, axis, cut));
                piece = clip(&piece, -axis, -cut);
            }
            next.push(piece);
        }
        done = next;
    }
    done.retain(|piece| piece.len() >= 3);
    done
}

/// The part of a polygon behind the plane.
fn clip(polygon: &[Vec3], normal: Vec3, dist: f32) -> Vec<Vec3> {
    let mut out = Vec::new();
    for (at, &a) in polygon.iter().enumerate() {
        let b = polygon[(at + 1) % polygon.len()];
        let (da, db) = (normal.dot(a) - dist, normal.dot(b) - dist);
        if da <= 0.0 {
            out.push(a);
        }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            out.push(a + (b - a) * (da / (da - db)));
        }
    }
    out
}

/// How many light values the face has (`CalcSurfaceExtents`).
fn light_samples(polygon: &[Vec3], tex: &TexInfo) -> usize {
    [tex.s_vec, tex.t_vec]
        .into_iter()
        .map(|axis| {
            let along = polygon.iter().map(|p| p.dot(axis));
            let low = along.clone().fold(f32::INFINITY, f32::min);
            let high = along.fold(f32::NEG_INFINITY, f32::max);
            ((high / 16.0).ceil() - (low / 16.0).floor()) as usize + 1
        })
        .product()
}

/// A plain picture of 64 by 64 whose colour comes from its name, or only its name and size when
/// the picture is in a wad.
fn picture(name: &str, in_wad: &[String]) -> Vec<u8> {
    let seed = name
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b.into()));
    let mut palette = [[0u8; 3]; 256];
    for (at, colour) in palette.iter_mut().enumerate() {
        *colour = [seed, seed >> 8, seed >> 16].map(|c| ((c as u8) / 2).saturating_add(at as u8));
    }
    let pixels: Vec<u8> = (0..64 * 64)
        .map(|at| {
            if (at / 64 / 32 + at % 64 / 32) % 2 == 0 {
                30
            } else {
                60
            }
        })
        .collect();
    let mut data = encode_miptex(name, 64, 64, &pixels, &palette);
    if in_wad.iter().any(|n| n == name) {
        data[24..40].fill(0);
        data.truncate(40);
    }
    data
}
