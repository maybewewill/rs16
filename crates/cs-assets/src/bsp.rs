//! GoldSrc BSP v30 parser, WAD texture resolver, PVS decompressor, and lightmap atlas builder.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;

use cs_vfs::Vfs;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{debug, warn};

use crate::gamma::{GammaTables, build_lightmap_pixel, lightstyle_f32_to_scale};
use crate::wad::{DecodedTexture, WadArchive, decode_miptex, fallback_checkerboard, read_cstr};

pub const BSP_VERSION_GOLDSRC: i32 = 30;
pub const LUMP_COUNT: usize = 15;

pub const LUMP_ENTITIES: usize = 0;
pub const LUMP_PLANES: usize = 1;
pub const LUMP_TEXTURES: usize = 2;
pub const LUMP_VERTEXES: usize = 3;
pub const LUMP_VISIBILITY: usize = 4;
pub const LUMP_NODES: usize = 5;
pub const LUMP_TEXINFO: usize = 6;
pub const LUMP_FACES: usize = 7;
pub const LUMP_LIGHTING: usize = 8;
pub const LUMP_CLIPNODES: usize = 9;
pub const LUMP_LEAFS: usize = 10;
pub const LUMP_MARKSURFACES: usize = 11;
pub const LUMP_EDGES: usize = 12;
pub const LUMP_SURFEDGES: usize = 13;
pub const LUMP_MODELS: usize = 14;

/// Width of the texture the light of all faces is put on, and its smallest height. The original
/// has 64 pages of 128 by 128 and stops with an error when they are full; this is four times that.
pub const LIGHTMAP_ATLAS_SIZE: u32 = 2048;
/// A map with more light than that gets a higher and, with a very large light lump, a wider one.
const LIGHTMAP_ATLAS_MAX: u32 = 8192;

/// What the log says for a texture that is neither in the map nor in a wad.
pub const TEXTURE_NOT_FOUND: &str = "texture is neither in the map nor in a wad file";
/// What the log says when faces find no room in the light atlas.
pub const LIGHT_LEFT_OUT: &str = "light of the map does not fit";

#[derive(Debug, Error)]
pub enum BspError {
    #[error("unsupported BSP version {0} (expected GoldSrc version 30)")]
    UnsupportedVersion(i32),
    #[error("truncated BSP data: {0}")]
    Truncated(&'static str),
    #[error("invalid lump {lump} bounds (offset={offset}, len={len}, file_len={file_len})")]
    InvalidLump {
        lump: usize,
        offset: usize,
        len: usize,
        file_len: usize,
    },
    #[error("VFS error: {0}")]
    Vfs(#[from] cs_vfs::VfsError),
}

#[derive(Debug, Clone, Copy)]
pub struct Plane {
    pub normal: Vec3,
    pub dist: f32,
    pub plane_type: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct Node {
    pub plane: u32,
    pub children: [i16; 2],
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_face: u16,
    pub num_faces: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct ClipNode {
    pub plane: i32,
    pub children: [i16; 2],
}

#[derive(Debug, Clone, Copy)]
pub struct Leaf {
    pub contents: i32,
    pub vis_offset: i32,
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_mark_surface: u16,
    pub num_mark_surfaces: u16,
    pub ambient_levels: [u8; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct TexInfo {
    pub s_vec: Vec3,
    pub s_shift: f32,
    pub t_vec: Vec3,
    pub t_shift: f32,
    pub miptex: i32,
    pub flags: i32,
}

impl TexInfo {
    /// Where `p` is on the texture, for the size of a light map: hw.dll `0x1023e2a0` adds this up
    /// in double precision. In single precision a face that ends just beside a step of the light
    /// map, as many of the stock maps do, gets a column or row less, and its light is sheared.
    pub fn size_coords(&self, p: Vec3) -> [f32; 2] {
        [(self.s_vec, self.s_shift), (self.t_vec, self.t_shift)].map(|(axis, shift)| {
            let sum = p.as_dvec3().dot(axis.as_dvec3()) + f64::from(shift);
            sum as f32
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Face {
    pub plane: u16,
    pub plane_side: u16,
    pub first_edge: i32,
    pub num_edges: u16,
    pub texinfo: u16,
    pub styles: [u8; 4],
    pub lightmap_offset: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct BspModel {
    pub mins: Vec3,
    pub maxs: Vec3,
    pub origin: Vec3,
    pub head_nodes: [i32; 4],
    pub vis_leafs: i32,
    pub first_face: i32,
    pub num_faces: i32,
}

/// One entry of the entity lump: its `"key" "value"` pairs in file order, duplicates included
/// (`game_player_equip` repeats `weapon_*` keys; the engine hands every pair to the game, in
/// order, and a later pair for a variable overrides an earlier one).
#[derive(Debug, Clone, Default)]
pub struct Entity {
    pub properties: Vec<(String, String)>,
}

impl Entity {
    /// An entry made of `pairs`, in the order given.
    pub fn from_pairs<K: Into<String>, V: Into<String>>(
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        Self {
            properties: pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        }
    }

    pub fn classname(&self) -> &str {
        self.get("classname").unwrap_or("")
    }

    /// The value of `key`; the last pair wins when it appears more than once.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Every value of `key`, in file order.
    pub fn get_all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.properties
            .iter()
            .filter(move |(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Sets `key` to `value`: the last existing pair is replaced, or a pair is appended.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.properties.iter_mut().rev().find(|(k, _)| k == key) {
            Some(pair) => pair.1 = value,
            None => self.properties.push((key.to_string(), value)),
        }
    }

    pub fn get_vec3(&self, key: &str) -> Option<Vec3> {
        let s = self.get(key)?;
        let mut parts = s.split_whitespace();
        let x: f32 = parts.next()?.parse().ok()?;
        let y: f32 = parts.next()?.parse().ok()?;
        let z: f32 = parts.next()?.parse().ok()?;
        Some(Vec3::new(x, y, z))
    }

    pub fn get_f32(&self, key: &str) -> Option<f32> {
        self.get(key)?.trim().parse().ok()
    }

    pub fn get_i32(&self, key: &str) -> Option<i32> {
        self.get(key)?.trim().parse().ok()
    }
}

#[derive(Debug, Clone)]
pub struct SpawnPoint {
    pub position: Vec3,
    pub yaw_deg: f32,
    pub team: SpawnTeam,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpawnTeam {
    CounterTerrorist,
    Terrorist,
}

/// GoldSrc entity render mode (`rendermode` keyvalue).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    Normal,
    AlphaTest,
    Transparent,
    Additive,
}

/// Surface flags bitmask shared with `bsp.wgsl`.
pub const SURF_FLAG_ALPHATEST: u32 = 1 << 0;
pub const SURF_FLAG_WATER: u32 = 1 << 1;
pub const SURF_FLAG_NO_LIGHTMAP: u32 = 1 << 2;
pub const SURF_FLAG_SCROLL: u32 = 1 << 3;
/// The side of a brush entity's water that is seen from behind its face.
pub const SURF_FLAG_WATER_BACK: u32 = 1 << 4;

#[derive(Debug, Clone, Copy)]
pub struct BspVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub lm_uv: [f32; 2],
    pub alpha: f32,
    pub flags: u32,
}

/// The edges of a face, for `gl_wireframe`.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceOutline {
    /// Index into [`BspMap::faces`].
    pub face_index: usize,
    pub water: bool,
    /// The plane of the face; the normal points out of it.
    pub normal: Vec3,
    pub dist: f32,
    /// One ring of corners, or one for each of the pieces that water is cut into.
    pub loops: Vec<Vec<Vec3>>,
    pub texture: usize,
    /// The texture coordinates of the last corner, in tiles of the texture (64 units of water).
    pub last_uv: [f32; 2],
}

/// Contiguous indexed triangle batch sharing one texture, render mode, and optional dynamic brush model (`0` = static world).
#[derive(Debug, Clone)]
pub struct RenderBatch {
    pub texture_index: usize,
    pub render_mode: RenderMode,
    pub model_index: usize,
    pub first_index: u32,
    pub index_count: u32,
    /// The fog below a water surface: the red, green and blue of colour 3 of the palette, and the
    /// density in the red of colour 4 (hw.dll 0x102505f0).
    pub water_fog: Option<[u8; 4]>,
}

#[derive(Debug, Clone)]
pub struct LightmapAtlas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub packed_faces: usize,
}

/// Packed atlas placement and lightstyle metadata for a single BSP face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceLightmapInfo {
    pub face_index: usize,
    pub atlas_x: u32,
    pub atlas_y: u32,
    pub width: u32,
    pub height: u32,
    pub styles: [u8; 4],
    pub num_styles: u8,
    pub lightmap_offset: usize,
}

/// Dynamic point light passed to CPU `R_AddDynamicLights` (`ref/gl/gl_rsurf.c:569-663`,
/// read 2026-11-24).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BspDlight {
    pub origin: Vec3,
    pub radius: f32,
    pub minlight: f32,
    pub color: [u8; 3],
    /// Its time is over, but the last picture still had it. It lights only the faces that another
    /// light falls on: a face keeps the marks of its lights until it is built without them
    /// (hw.dll 0x10241b10, 0x10247b50).
    pub lingering: bool,
}

/// Face lightmap metadata plus surface plane, 3D AABB, and lightmap-basis projection needed for
/// CPU `R_AddDynamicLights` (`ref/gl/gl_rsurf.c:569-663`, read 2026-11-24).
#[derive(Debug, Clone, Copy)]
pub struct FaceDlightInfo {
    pub rect: FaceLightmapInfo,
    pub model_origin: Vec3,
    pub plane_normal: Vec3,
    pub plane_dist: f32,
    pub s_vec: Vec3,
    pub s_shift: f32,
    pub t_vec: Vec3,
    pub t_shift: f32,
    pub lm_min_s: f32,
    pub lm_min_t: f32,
    /// Box of the face where the map puts its model; [`FaceDlights::place_model`] leaves it.
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

/// One node of the tree that a dynamic light walks (`R_MarkLights`).
#[derive(Debug, Clone, Copy)]
struct DlightNode {
    normal: Vec3,
    dist: f32,
    children: [i16; 2],
    first_face: u32,
    num_faces: u32,
}

/// A drawn brush model for the dynamic lights.
#[derive(Debug, Clone)]
struct DlightModel {
    /// The `N` of `*N`; 0 is the world.
    index: usize,
    root: i32,
    origin: Vec3,
    /// Its entries of `FaceDlights::infos`.
    infos: std::ops::Range<usize>,
}

/// The lightmapped faces and the node tree that decides which of them a light reaches.
#[derive(Debug, Clone, Default)]
pub struct FaceDlights {
    infos: Vec<FaceDlightInfo>,
    nodes: Vec<DlightNode>,
    models: Vec<DlightModel>,
    /// Index into `infos` per face of the map; `u32::MAX` for a face without a lightmap.
    info_of_face: Vec<u32>,
    /// Entries of `infos` that no node holds (maps without nodes): every light tries them.
    outside_nodes: Vec<u32>,
}

impl std::ops::Deref for FaceDlights {
    type Target = [FaceDlightInfo];

    fn deref(&self) -> &[FaceDlightInfo] {
        &self.infos
    }
}

impl FaceDlights {
    /// Puts brush model `*index` where its entity is now. A light falls on a door or lift at its
    /// present origin (hw.dll 0x10249960 and 0x102473a0 subtract it); the angles do not count.
    pub fn place_model(&mut self, index: usize, origin: Vec3) {
        for model in self.models.iter_mut().filter(|m| m.index == index) {
            if model.origin != origin {
                model.origin = origin;
                for info in &mut self.infos[model.infos.clone()] {
                    info.model_origin = origin;
                }
            }
        }
    }

    /// `R_MarkLights` (hw.dll 0x10241b10) for every light: a bit per light and face.
    fn mark_lights(&self, dlights: &[BspDlight]) -> Vec<u32> {
        let mut marks = vec![0u32; self.infos.len()];
        for (bit, dl) in dlights.iter().take(32).enumerate() {
            let mut mark = |info: u32| {
                if let Some(face) = self.infos.get(info as usize)
                    && face.light_reaches(dl)
                {
                    marks[info as usize] |= 1 << bit;
                }
            };
            for &info in &self.outside_nodes {
                mark(info);
            }
            for model in &self.models {
                let light = dl.origin - model.origin;
                let mut open = vec![model.root];
                // A damaged map may hold a loop.
                let mut left = self.nodes.len();
                while let Some(index) = open.pop() {
                    let Some(node) = usize::try_from(index).ok().and_then(|i| self.nodes.get(i))
                    else {
                        continue;
                    };
                    if left == 0 {
                        break;
                    }
                    left -= 1;
                    let dist = light.dot(node.normal) - node.dist;
                    if dist > dl.radius {
                        open.push(i32::from(node.children[0]));
                    } else if dist < -dl.radius {
                        open.push(i32::from(node.children[1]));
                    } else {
                        for face in node.first_face..node.first_face + node.num_faces {
                            if let Some(&info) = self.info_of_face.get(face as usize) {
                                mark(info);
                            }
                        }
                        open.push(i32::from(node.children[0]));
                        open.push(i32::from(node.children[1]));
                    }
                }
            }
        }
        marks
    }
}

/// How a light falls on the plane of a face.
struct LightOnFace {
    /// The radius left at the plane.
    rad: f32,
    /// The same without the light's lowest level: how far it reaches along the face.
    reach: f32,
    /// The light in luxel units of the face, from its first luxel.
    s: f32,
    t: f32,
}

impl FaceDlightInfo {
    /// `R_AddDynamicLights` (hw.dll 0x102473a0): the distance counts on both sides of the plane,
    /// because the plane of about half of all faces points away from the room.
    fn light_on_plane(&self, dl: &BspDlight) -> Option<LightOnFace> {
        let light = dl.origin - self.model_origin;
        let rad = dl.radius - (light.dot(self.plane_normal) - self.plane_dist).abs();
        (dl.minlight <= rad).then(|| LightOnFace {
            rad,
            reach: rad - dl.minlight,
            s: light.dot(self.s_vec) + self.s_shift - self.lm_min_s,
            t: light.dot(self.t_vec) + self.t_shift - self.lm_min_t,
        })
    }

    fn light_reaches(&self, dl: &BspDlight) -> bool {
        self.light_on_plane(dl).is_some_and(|l| {
            let (reach, s, t) = (l.reach as i32, l.s as i32, l.t as i32);
            let extent = |luxels: u32| (luxels.max(1) as i32 - 1) * 16;
            s > -reach
                && t > -reach
                && s <= reach + extent(self.rect.width)
                && t <= reach + extent(self.rect.height)
        })
    }
}

impl LightmapAtlas {
    /// The same picture `by` times smaller, for a graphics card that takes no larger one. The
    /// coordinates stay, as they go from 0 to 1.
    pub fn shrunk(&self, by: u32) -> Self {
        let by = by.max(1);
        let (width, height) = ((self.width / by).max(1), (self.height / by).max(1));
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0u32; 4];
                for at in 0..by * by {
                    let (sx, sy) = (x * by + at % by, y * by + at / by);
                    let from = (sy as usize * self.width as usize + sx as usize) * 4;
                    let texel = self.rgba.get(from..from + 4).unwrap_or(&[255; 4]);
                    for (sum, &part) in sum.iter_mut().zip(texel) {
                        *sum += u32::from(part);
                    }
                }
                rgba.extend(sum.map(|sum| (sum / (by * by)) as u8));
            }
        }
        Self {
            width,
            height,
            rgba,
            packed_faces: self.packed_faces,
        }
    }

    /// Recomputes atlas pixels for every face whose active lightstyle multipliers changed between
    /// `prev_values` and `style_values`, using GoldSrc `R_BuildLightMap` (`ref/gl/gl_rsurf.c:725-822`,
    /// read 2026-11-24). Returns dirty `(x, y, width, height)` rectangles (including the 1-pixel
    /// clamp border) for partial GPU `write_texture` uploads.
    pub fn rebuild_for_styles(
        &mut self,
        lighting: &[u8],
        rects: &[FaceLightmapInfo],
        style_values: &[f32; 64],
        prev_values: &[f32; 64],
    ) -> Vec<(u32, u32, u32, u32)> {
        let tables = GammaTables::default();
        self.rebuild_for_styles_goldsrc(
            lighting,
            rects,
            style_values,
            prev_values,
            &tables,
            false,
            false,
        )
    }

    /// Recomputes dirty lightmap atlas faces using GoldSrc `R_BuildLightMap` and caller-supplied
    /// [`GammaTables`] / `gl_overbright`.
    #[allow(clippy::too_many_arguments)]
    pub fn rebuild_for_styles_goldsrc(
        &mut self,
        lighting: &[u8],
        rects: &[FaceLightmapInfo],
        style_values: &[f32; 64],
        prev_values: &[f32; 64],
        tables: &GammaTables,
        gl_overbright: bool,
        force_all: bool,
    ) -> Vec<(u32, u32, u32, u32)> {
        let lightscale = tables.lightscale(gl_overbright);
        let mut dirty = Vec::new();
        for r in rects {
            let ns = usize::from(r.num_styles.min(4));
            let changed = force_all
                || r.styles[..ns].iter().any(|&s| {
                    let idx = usize::from(s);
                    idx < 64 && (style_values[idx] - prev_values[idx]).abs() > 1e-4
                });
            if !changed || r.width == 0 || r.height == 0 {
                continue;
            }
            let page_bytes = (r.width as usize) * (r.height as usize) * 3;
            let smax = r.width as usize;
            let tmax = r.height as usize;
            let size = smax * tmax;
            let mut blocklights = vec![0u32; size * 3];
            for page in 0..ns {
                let style_id = usize::from(r.styles[page]);
                let scale =
                    lightstyle_f32_to_scale(style_values.get(style_id).copied().unwrap_or(1.0));
                let base = r.lightmap_offset + page * page_bytes;
                for i in 0..size {
                    let src = base + i * 3;
                    if src + 2 >= lighting.len() {
                        break;
                    }
                    blocklights[i * 3] += u32::from(lighting[src]) * scale;
                    blocklights[i * 3 + 1] += u32::from(lighting[src + 1]) * scale;
                    blocklights[i * 3 + 2] += u32::from(lighting[src + 2]) * scale;
                }
            }
            if let Some(rect) = self.write_face_blocklights(r, &blocklights, lightscale, tables) {
                dirty.push(rect);
            }
        }
        dirty
    }

    /// Recomputes lightmap atlas regions affected by style changes, gamma/overbright changes,
    /// or CPU dynamic lights (`R_BuildLightMap`, hw.dll 0x10247b50, and `R_AddDynamicLights`,
    /// 0x102473a0).
    #[allow(clippy::too_many_arguments)]
    pub fn rebuild_with_dlights(
        &mut self,
        lighting: &[u8],
        faces: &FaceDlights,
        style_values: &[f32; 64],
        prev_values: &[f32; 64],
        dlights: &[BspDlight],
        prev_dlight_faces: &mut Vec<bool>,
        tables: &GammaTables,
        gl_overbright: bool,
        force_all: bool,
    ) -> Vec<(u32, u32, u32, u32)> {
        if prev_dlight_faces.len() != faces.len() {
            prev_dlight_faces.resize(faces.len(), false);
        }
        let lightscale = tables.lightscale(gl_overbright);
        let mut dirty = Vec::new();
        let mut blocklights = Vec::new();
        let marks = if dlights.is_empty() {
            Vec::new()
        } else {
            faces.mark_lights(dlights)
        };
        let alive = (dlights.iter().take(32).enumerate())
            .filter(|(_, light)| !light.lingering)
            .fold(0u32, |bits, (bit, _)| bits | 1 << bit);
        let changed_styles: [bool; 64] =
            std::array::from_fn(|s| (style_values[s] - prev_values[s]).abs() > 1e-4);
        let no_style_changed = !force_all && !changed_styles.contains(&true);

        for (i, face) in faces.iter().enumerate() {
            let lights = (marks.get(i).copied())
                .filter(|marks| marks & alive != 0)
                .unwrap_or(0);
            let dlight_hits = lights != 0;
            let was_lit = prev_dlight_faces[i];
            // Before anything of the face is read: in most pictures this is all of them.
            if no_style_changed && !dlight_hits && !was_lit {
                continue;
            }
            let r = &face.rect;
            if r.width == 0 || r.height == 0 {
                continue;
            }
            let ns = usize::from(r.num_styles.min(4));
            let style_changed = force_all
                || r.styles[..ns]
                    .iter()
                    .any(|&s| changed_styles.get(usize::from(s)) == Some(&true));

            let smax = r.width as usize;
            let tmax = r.height as usize;
            if !style_changed && !dlight_hits && !was_lit {
                continue;
            }
            prev_dlight_faces[i] = dlight_hits;

            let size = smax * tmax;
            blocklights.clear();
            blocklights.resize(size * 3, 0);

            let page_bytes = size * 3;
            for page in 0..ns {
                let style_id = usize::from(r.styles[page]);
                let scale =
                    lightstyle_f32_to_scale(style_values.get(style_id).copied().unwrap_or(1.0));
                let base = r.lightmap_offset + page * page_bytes;
                for lx in 0..size {
                    let src = base + lx * 3;
                    if src + 2 >= lighting.len() {
                        break;
                    }
                    blocklights[lx * 3] += u32::from(lighting[src]) * scale;
                    blocklights[lx * 3 + 1] += u32::from(lighting[src + 1]) * scale;
                    blocklights[lx * 3 + 2] += u32::from(lighting[src + 2]) * scale;
                }
            }

            if dlight_hits {
                add_dynamic_lights(face, dlights, lights, smax, &mut blocklights);
            }

            if let Some(rect) = self.write_face_blocklights(r, &blocklights, lightscale, tables) {
                dirty.push(rect);
            }
        }
        dirty
    }

    fn write_face_blocklights(
        &mut self,
        r: &FaceLightmapInfo,
        blocklights: &[u32],
        lightscale: u32,
        tables: &GammaTables,
    ) -> Option<(u32, u32, u32, u32)> {
        if r.width == 0 || r.height == 0 {
            return None;
        }
        let pw = r.width + 2;
        let ph = r.height + 2;
        let ox = r.atlas_x.saturating_sub(1);
        let oy = r.atlas_y.saturating_sub(1);
        for py in 0..ph {
            let sy = py.saturating_sub(1).min(r.height - 1);
            for px in 0..pw {
                let sx = px.saturating_sub(1).min(r.width - 1);
                let li = ((sy * r.width + sx) * 3) as usize;
                let bl = [blocklights[li], blocklights[li + 1], blocklights[li + 2]];
                let rgba = build_lightmap_pixel(bl, lightscale, tables);
                let dst = (((oy + py) * self.width + (ox + px)) * 4) as usize;
                if dst + 3 < self.rgba.len() {
                    self.rgba[dst..dst + 4].copy_from_slice(&rgba);
                }
            }
        }
        Some((ox, oy, pw, ph))
    }
}

/// `R_AddDynamicLights` (hw.dll 0x102473a0) for the lights whose bit is set in `marks`.
fn add_dynamic_lights(
    face: &FaceDlightInfo,
    dlights: &[BspDlight],
    marks: u32,
    smax: usize,
    blocklights: &mut [u32],
) {
    for (bit, dl) in dlights.iter().take(32).enumerate() {
        if marks & (1 << bit) == 0 {
            continue;
        }
        let Some(light) = face.light_on_plane(dl) else {
            continue;
        };
        for (index, luxel) in blocklights.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let sd = ((light.s - ((index % smax) * 16) as f32) as i32).abs();
            let td = ((light.t - ((index / smax) * 16) as f32) as i32).abs();
            let dist = if sd > td {
                sd + (td >> 1)
            } else {
                td + (sd >> 1)
            } as f32;
            if light.reach > dist {
                let add = ((light.rad - dist) * 256.0) as u32;
                for (sum, &color) in luxel.iter_mut().zip(&dl.color) {
                    *sum += (add * u32::from(color)) >> 8;
                }
            }
        }
    }
}

/// Animated textures: `+0..+9` and `+A..+J` of one name are two loops, and an entity that is
/// switched on (`frame` is not 0) shows the other loop than the one its faces name
/// (`Mod_LoadTextures`, hw.dll `0x10240f50`, and `R_TextureAnimation`, `0x1024c470`).
#[derive(Debug, Clone, Default)]
pub struct TextureAnimTable {
    entries: Vec<TextureAnimEntry>,
}

#[derive(Debug, Clone, Default)]
struct TextureAnimEntry {
    /// The loop the texture belongs to.
    own: Vec<usize>,
    /// `alternate_anims`.
    other: Vec<usize>,
}

impl TextureAnimTable {
    pub fn from_textures(textures: &[DecodedTexture]) -> Self {
        type AnimGroup = (Vec<(u8, usize)>, Vec<(u8, usize)>);
        let mut entries = vec![TextureAnimEntry::default(); textures.len()];
        let mut groups: HashMap<String, AnimGroup> = HashMap::new();
        for (idx, tex) in textures.iter().enumerate() {
            let lower = tex.name.to_ascii_lowercase();
            let bytes = lower.as_bytes();
            // BSP-2: guard `bytes[1]` as ASCII before slicing `&lower[2..]` so non-ASCII /
            // U+FFFD bytes in untrusted LUMP_TEXTURES names can never split a UTF-8 codepoint.
            if bytes.len() >= 3 && bytes[0] == b'+' {
                let tag = bytes[1];
                if tag.is_ascii_digit() || (b'a'..=b'j').contains(&tag) {
                    let base = lower[2..].to_string();
                    let g = groups.entry(base).or_default();
                    if tag.is_ascii_digit() {
                        g.0.push((tag, idx));
                    } else {
                        g.1.push((tag, idx));
                    }
                }
            }
        }
        for (_, (mut primary_pairs, mut alt_pairs)) in groups {
            primary_pairs.sort_by_key(|&(tag, _)| tag);
            alt_pairs.sort_by_key(|&(tag, _)| tag);
            let primary: Vec<usize> = primary_pairs.into_iter().map(|(_, i)| i).collect();
            let alt: Vec<usize> = alt_pairs.into_iter().map(|(_, i)| i).collect();
            for (own, other) in [(&primary, &alt), (&alt, &primary)] {
                for &i in own {
                    entries[i] = TextureAnimEntry {
                        own: own.clone(),
                        other: other.clone(),
                    };
                }
            }
        }
        Self { entries }
    }

    /// Resolve active animated/toggleable texture index at `time_sec` (10 Hz) and `entity_frame`.
    pub fn resolve(&self, tex_idx: usize, time_sec: f32, entity_frame: f32) -> usize {
        let Some(entry) = self.entries.get(tex_idx) else {
            return tex_idx;
        };
        let chain = if entity_frame != 0.0 && !entry.other.is_empty() {
            &entry.other
        } else if !entry.own.is_empty() {
            &entry.own
        } else {
            return tex_idx;
        };
        let step = (time_sec.max(0.0) * 10.0).floor() as usize;
        chain[step % chain.len()]
    }
}

const MOD_FRAMES: usize = 20;

/// The numbers that spread the `-0..-9` textures over walls, `0..=0x7fff`. As in the original
/// (hw.dll `0x1024c470`) every start of the program has its own.
fn random_tile_numbers() -> &'static [[u16; MOD_FRAMES]; MOD_FRAMES] {
    static NUMBERS: OnceLock<[[u16; MOD_FRAMES]; MOD_FRAMES]> = OnceLock::new();
    NUMBERS.get_or_init(|| {
        let mut state = RandomState::new().hash_one(MOD_FRAMES) as u32;
        [[0u16; MOD_FRAMES]; MOD_FRAMES].map(|row| {
            row.map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((state >> 16) & 0x7FFF) as u16
            })
        })
    })
}

/// GoldSrc `-0..-9` random tiling: each face takes the texture its place on the wall and
/// [`random_tile_numbers`] give (`R_TextureAnimation`, hw.dll `0x1024c470`).
struct RandomTileTable {
    variants: Vec<Vec<usize>>,
}

impl RandomTileTable {
    fn from_textures(textures: &[DecodedTexture]) -> Self {
        let mut variants = vec![Vec::new(); textures.len()];
        let mut groups: HashMap<String, Vec<(u8, usize)>> = HashMap::new();
        for (idx, tex) in textures.iter().enumerate() {
            let lower = tex.name.to_ascii_lowercase();
            let bytes = lower.as_bytes();
            if bytes.len() >= 3 && bytes[0] == b'-' && bytes[1].is_ascii_digit() {
                groups
                    .entry(lower[2..].to_string())
                    .or_default()
                    .push((bytes[1], idx));
            }
        }
        for (_, mut list) in groups {
            list.sort_by_key(|&(digit, _)| digit);
            let ordered: Vec<usize> = list.into_iter().map(|(_, idx)| idx).collect();
            for &idx in &ordered {
                variants[idx] = ordered.clone();
            }
        }
        Self { variants }
    }

    fn resolve(
        &self,
        tex_idx: usize,
        textures: &[DecodedTexture],
        ext_min_s: f32,
        ext_min_t: f32,
    ) -> usize {
        let Some(chain) = self.variants.get(tex_idx) else {
            return tex_idx;
        };
        if chain.len() <= 1 {
            return tex_idx;
        }
        let tex = &textures[tex_idx];
        let w = i64::from(tex.width.max(1));
        let h = i64::from(tex.height.max(1));
        let mins0 = (ext_min_s * 16.0) as i64;
        let mins1 = (ext_min_t * 16.0) as i64;
        // BSP-5: wrapping arithmetic prevents debug-build overflow when `ext_min_*` saturates i64.
        let tx =
            (mins0.wrapping_add(w.wrapping_shl(16)) / w).rem_euclid(MOD_FRAMES as i64) as usize;
        let ty =
            (mins1.wrapping_add(h.wrapping_shl(16)) / h).rem_euclid(MOD_FRAMES as i64) as usize;
        chain[usize::from(random_tile_numbers()[tx][ty]) % chain.len()]
    }
}

/// Per-face render span in the dedicated PVS-cullable world geometry buffer.
#[derive(Debug, Clone, Copy)]
pub struct WorldFaceSpan {
    pub face_index: usize,
    pub texture_index: usize,
    pub render_mode: RenderMode,
    pub first_index: u32,
    pub index_count: u32,
}

/// The outline of a face with its texture coordinates, in texels.
#[derive(Debug, Clone)]
pub struct FaceShape {
    pub verts: Vec<(Vec3, [f32; 2])>,
    /// Out of the visible side.
    pub normal: Vec3,
    pub texinfo: TexInfo,
    /// The lowest texel, rounded down to a lightmap step, and the size from there.
    pub texture_mins: [f32; 2],
    pub extents: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BrushVolumeKind {
    Solid,
    Ladder,
    BuyZone {
        team: Option<SpawnTeam>,
    },
    BombTarget,
    HostageRescue,
    Breakable {
        health: f32,
        material: i32,
    },
    Door {
        speed: f32,
        lip: f32,
        move_dir: Vec3,
        wait: f32,
        rotating: bool,
    },
}

/// Parsed brush entity (`*1..*N`) spatial metadata used by `cs-sim` for collision & game zones.
#[derive(Debug, Clone)]
pub struct BrushEntity {
    pub classname: String,
    pub model_index: usize,
    pub origin: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub kind: BrushVolumeKind,
}

/// Light that falls on a studio model, see [`BspMap::entity_light`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityLight {
    /// `0.0..=1.0`
    pub color: Vec3,
    /// Where the light goes to.
    pub dir: Vec3,
}

/// Where a face lies in its texture, in texels.
#[derive(Debug, Clone, Copy)]
struct FaceRect {
    corner: [i32; 2],
    size: [i32; 2],
}

/// The rectangles of all faces of a map ([`BspMap::face_rects`]), kept beside it: every lit model
/// and splash asks for some of them in each frame.
#[derive(Debug, Clone, Default)]
pub struct FaceRects(Vec<Option<FaceRect>>);

impl FaceRects {
    fn of(&self, face: usize) -> Option<FaceRect> {
        self.0.get(face).copied().flatten()
    }
}

/// Complete parsed BSP v30 map plus ready-to-upload render geometry, textures, and lightmap atlas.
#[derive(Debug, Clone)]
pub struct BspMap {
    pub name: String,
    pub skyname: String,
    pub entities: Vec<Entity>,
    pub spawns: Vec<SpawnPoint>,
    pub hostage_spawns: Vec<(Vec3, f32)>,
    pub brush_entities: Vec<BrushEntity>,
    pub planes: Vec<Plane>,
    pub vertices_raw: Vec<Vec3>,
    pub visibility: Vec<u8>,
    pub nodes: Vec<Node>,
    pub texinfos: Vec<TexInfo>,
    pub faces: Vec<Face>,
    pub lighting: Vec<u8>,
    pub clipnodes: Vec<ClipNode>,
    pub leafs: Vec<Leaf>,
    pub mark_surfaces: Vec<u16>,
    pub edges: Vec<[u16; 2]>,
    pub surf_edges: Vec<i32>,
    pub models: Vec<BspModel>,
    pub textures: Vec<DecodedTexture>,
    pub lightmap_atlas: LightmapAtlas,
    pub render_vertices: Vec<BspVertex>,
    pub render_indices: Vec<u32>,
    pub batches: Vec<RenderBatch>,
}

impl BspMap {
    /// Load and parse a map by name (e.g. `"de_dust2"`) from the VFS, resolving external WADs.
    pub fn load(vfs: &Vfs, map_name: &str) -> Result<Self, BspError> {
        Self::load_with_textures(vfs, map_name, false)
    }

    /// With `wad_textures` (`r_wadtextures`) the textures inside the map are taken from its wad
    /// files too.
    pub fn load_with_textures(
        vfs: &Vfs,
        map_name: &str,
        wad_textures: bool,
    ) -> Result<Self, BspError> {
        let clean = map_name.strip_suffix(".bsp").unwrap_or(map_name);
        let rel_path = format!("maps/{clean}.bsp");
        let bytes = vfs.read_bytes(&rel_path)?;
        Self::parse_with_textures(clean, &bytes, vfs, wad_textures)
    }

    pub fn parse(name: &str, data: &[u8], vfs: &Vfs) -> Result<Self, BspError> {
        Self::parse_with_textures(name, data, vfs, false)
    }

    fn parse_with_textures(
        name: &str,
        data: &[u8],
        vfs: &Vfs,
        wad_textures: bool,
    ) -> Result<Self, BspError> {
        if data.len() < 4 + LUMP_COUNT * 8 {
            return Err(BspError::Truncated("BSP header"));
        }
        let version = read_i32(data, 0)?;
        if version != BSP_VERSION_GOLDSRC {
            return Err(BspError::UnsupportedVersion(version));
        }

        let mut lumps = [(0usize, 0usize); LUMP_COUNT];
        for (i, slot) in lumps.iter_mut().enumerate() {
            let off = read_i32(data, 4 + i * 8)?;
            let len = read_i32(data, 4 + i * 8 + 4)?;
            if off < 0 || len < 0 || (off as usize).saturating_add(len as usize) > data.len() {
                return Err(BspError::InvalidLump {
                    lump: i,
                    offset: off.max(0) as usize,
                    len: len.max(0) as usize,
                    file_len: data.len(),
                });
            }
            *slot = (off as usize, len as usize);
        }

        let lump_slice = |idx: usize| -> &[u8] {
            let (off, len) = lumps[idx];
            &data[off..off + len]
        };

        let entities_text = String::from_utf8_lossy(lump_slice(LUMP_ENTITIES));
        let entities = parse_entities(&entities_text);

        let worldspawn = entities.iter().find(|e| e.classname() == "worldspawn");
        let skyname = worldspawn
            .and_then(|w| w.get("skyname"))
            .filter(|s| !s.is_empty())
            .unwrap_or("desert")
            .to_string();
        let wad_list = worldspawn
            .and_then(|w| w.get("wad"))
            .map(parse_wad_list)
            .unwrap_or_default();

        let planes = parse_planes(lump_slice(LUMP_PLANES))?;
        let vertices_raw = parse_vertices(lump_slice(LUMP_VERTEXES))?;
        let visibility = lump_slice(LUMP_VISIBILITY).to_vec();
        let nodes = parse_nodes(lump_slice(LUMP_NODES))?;
        let texinfos = parse_texinfos(lump_slice(LUMP_TEXINFO))?;
        let faces = parse_faces(lump_slice(LUMP_FACES))?;
        let lighting = lump_slice(LUMP_LIGHTING).to_vec();
        let clipnodes = parse_clipnodes(lump_slice(LUMP_CLIPNODES))?;
        let leafs = parse_leafs(lump_slice(LUMP_LEAFS))?;
        let mark_surfaces = parse_u16_vec(lump_slice(LUMP_MARKSURFACES))?;
        let edges = parse_edges(lump_slice(LUMP_EDGES))?;
        let surf_edges = parse_i32_vec(lump_slice(LUMP_SURFEDGES))?;
        let models = parse_models(lump_slice(LUMP_MODELS))?;

        let mut water_fogs = HashMap::new();
        let textures = parse_and_resolve_textures(
            lump_slice(LUMP_TEXTURES),
            &wad_list,
            vfs,
            &mut water_fogs,
            wad_textures,
        );
        let spawns = extract_spawns(&entities);
        let hostage_spawns = extract_hostage_spawns(&entities);
        let brush_entities = extract_brush_entities(&entities, &models);

        let (lightmap_atlas, render_vertices, render_indices, mut batches) = build_render_geometry(
            &entities,
            &planes,
            &vertices_raw,
            &texinfos,
            &faces,
            &lighting,
            &edges,
            &surf_edges,
            &models,
            &textures,
        );

        for batch in &mut batches {
            batch.water_fog = water_fogs.get(&batch.texture_index).copied();
        }

        debug!(
            map = name,
            sky = %skyname,
            faces = faces.len(),
            textures = textures.len(),
            batches = batches.len(),
            render_tris = render_indices.len() / 3,
            spawns = spawns.len(),
            lm_faces = lightmap_atlas.packed_faces,
            "Parsed GoldSrc BSP v30"
        );

        let map = Self {
            name: name.to_string(),
            skyname,
            entities,
            spawns,
            hostage_spawns,
            brush_entities,
            planes,
            vertices_raw,
            visibility,
            nodes,
            texinfos,
            faces,
            lighting,
            clipnodes,
            leafs,
            mark_surfaces,
            edges,
            surf_edges,
            models,
            textures,
            lightmap_atlas,
            render_vertices,
            render_indices,
            batches,
        };
        // Precompute the decal spatial hash index once during BSP load/parse so combat bullet
        // decals never parse the entity lump or scan world faces linearly.
        Ok(map)
    }

    /// Find the BSP leaf index containing `point` in world model 0.
    pub fn find_leaf(&self, point: Vec3) -> usize {
        if self.nodes.is_empty() || self.leafs.is_empty() {
            return 0;
        }
        let mut node_idx: i32 = self.models.first().map(|m| m.head_nodes[0]).unwrap_or(0);
        // A valid tree is walked in fewer steps than it has nodes; a hostile map whose nodes
        // lead back to themselves ends in the solid leaf.
        let mut steps_left = self.nodes.len() + self.leafs.len();
        while node_idx >= 0 {
            if steps_left == 0 {
                return 0;
            }
            steps_left -= 1;
            let Some(node) = self.nodes.get(node_idx as usize) else {
                return 0;
            };
            let Some(plane) = self.planes.get(node.plane as usize) else {
                return 0;
            };
            let d = plane.normal.dot(point) - plane.dist;
            // On the plane itself is behind it (`hw.dll` `0x10241660`).
            node_idx = if d > 0.0 {
                node.children[0] as i32
            } else {
                node.children[1] as i32
            };
        }
        // BSP-5: checked negation avoids debug overflow when `head_nodes[0] == i32::MIN`.
        let leaf_idx = node_idx
            .checked_neg()
            .and_then(|v| v.checked_sub(1))
            .map_or(0, |v| v as usize);
        leaf_idx.min(self.leafs.len().saturating_sub(1))
    }

    /// Decompress RLE-encoded Potentially Visible Set (PVS) bitmask for a leaf.
    pub fn decompress_pvs(&self, leaf_idx: usize) -> Vec<bool> {
        // The count comes from the file: it never sizes the row beyond the leaves there are.
        let num_vis_leafs = self
            .models
            .first()
            .map(|m| m.vis_leafs.max(0) as usize)
            .unwrap_or(self.leafs.len().saturating_sub(1))
            .min(self.leafs.len());
        let mut visible = vec![false; num_vis_leafs];
        let Some(leaf) = self.leafs.get(leaf_idx) else {
            visible.fill(true);
            return visible;
        };
        if leaf.vis_offset < 0 || self.visibility.is_empty() {
            visible.fill(true);
            return visible;
        }

        let mut in_idx = leaf.vis_offset as usize;
        let mut out_leaf = 0usize;
        while out_leaf < num_vis_leafs && in_idx < self.visibility.len() {
            let byte = self.visibility[in_idx];
            in_idx += 1;
            if byte == 0 {
                let Some(&run) = self.visibility.get(in_idx) else {
                    break;
                };
                in_idx += 1;
                out_leaf += (run as usize) * 8;
            } else {
                for bit in 0..8 {
                    if out_leaf + bit < num_vis_leafs && (byte & (1 << bit)) != 0 {
                        visible[out_leaf + bit] = true;
                    }
                }
                out_leaf += 8;
            }
        }
        visible
    }

    /// Whether a box touches a leaf that `visible` ([`Self::decompress_pvs`]) shows
    /// (`TriAPI->BoxInPVS`, `hw.dll` `0x101e7470`).
    pub fn box_in_pvs(&self, visible: &[bool], mins: Vec3, maxs: Vec3) -> bool {
        let mut open = vec![self.models.first().map_or(0, |m| m.head_nodes[0])];
        // As in `find_leaf`: a hostile map may lead back to itself.
        let mut steps_left = self.nodes.len() + self.leafs.len();
        while let Some(at) = open.pop() {
            let Ok(node) = usize::try_from(at) else {
                // Child -1 is leaf 0, the solid one; the row starts with leaf 1.
                let row = at.checked_add(2).and_then(i32::checked_neg);
                let row = row.and_then(|row| usize::try_from(row).ok());
                if row.and_then(|row| visible.get(row)) == Some(&true) {
                    return true;
                }
                continue;
            };
            let Some(node) = self.nodes.get(node).filter(|_| steps_left > 0) else {
                return false;
            };
            let Some(plane) = self.planes.get(node.plane as usize) else {
                return false;
            };
            steps_left -= 1;
            let (center, half) = ((mins + maxs) * 0.5, (maxs - mins) * 0.5);
            let middle = plane.normal.dot(center) - plane.dist;
            let reach = plane.normal.abs().dot(half);
            // `BoxOnPlaneSide`: a box that only touches the plane is on one side of it.
            let behind = middle - reach < 0.0;
            if behind {
                open.push(i32::from(node.children[1]));
            }
            if !behind || middle + reach > 0.0 {
                open.push(i32::from(node.children[0]));
            }
        }
        false
    }

    /// GoldSrc `R_LightPoint(point)` via vertical raycast into BSP faces (`ref/common/ref_light.c:222-440`,
    /// read 2026-11-24). Returns RGB in `[0.0, 1.0]`.
    pub fn sample_light_point(&self, point: Vec3) -> Vec3 {
        let styles = [1.0f32; 64];
        if let Some(world) = self.models.first()
            && let Some(rgb) = self.recursive_light_point(
                None,
                world.head_nodes[0],
                point,
                point - Vec3::new(0.0, 0.0, 2048.0),
                &styles,
                0,
            )
        {
            return rgb;
        }
        let leaf_idx = self.find_leaf(point - Vec3::new(0.0, 0.0, 32.0));
        let Some(leaf) = self.leafs.get(leaf_idx) else {
            return Vec3::ONE;
        };
        // BSP-1: clamp `first` before slicing so `first > len` never panics with start > end.
        let first = (leaf.first_mark_surface as usize).min(self.mark_surfaces.len());
        let count = leaf.num_mark_surfaces as usize;
        let end = first.saturating_add(count).min(self.mark_surfaces.len());

        let mut best_rgb: Option<Vec3> = None;
        let mut best_up = -2.0f32;

        for &surf_idx in &self.mark_surfaces[first..end] {
            let Some(face) = self.faces.get(surf_idx as usize) else {
                continue;
            };
            if face.lightmap_offset < 0 || face.styles[0] == 255 {
                continue;
            }
            let Some(plane) = self.planes.get(face.plane as usize) else {
                continue;
            };
            let normal = if face.plane_side != 0 {
                -plane.normal
            } else {
                plane.normal
            };
            if normal.z <= best_up {
                continue;
            }
            let off = face.lightmap_offset as usize;
            if off + 2 < self.lighting.len() {
                let scale = lightstyle_f32_to_scale(1.0);
                let r = ((u32::from(self.lighting[off]) * scale) >> 8).min(255) as f32 / 255.0;
                let g = ((u32::from(self.lighting[off + 1]) * scale) >> 8).min(255) as f32 / 255.0;
                let b = ((u32::from(self.lighting[off + 2]) * scale) >> 8).min(255) as f32 / 255.0;
                best_rgb = Some(Vec3::new(r, g, b));
                best_up = normal.z;
            }
        }

        best_rgb.unwrap_or(Vec3::ONE)
    }

    /// Return the texture name of the floor surface in the leaf below `point` (for footstep materials).
    pub fn floor_texture_name(&self, point: Vec3) -> Option<&str> {
        let leaf_idx = self.find_leaf(point);
        let leaf = self.leafs.get(leaf_idx)?;
        let first = (leaf.first_mark_surface as usize).min(self.mark_surfaces.len());
        let count = leaf.num_mark_surfaces as usize;
        let end = first.saturating_add(count).min(self.mark_surfaces.len());

        let mut best_tex: Option<&str> = None;
        let mut best_up = 0.5f32;
        for &surf_idx in &self.mark_surfaces[first..end] {
            let Some(face) = self.faces.get(surf_idx as usize) else {
                continue;
            };
            let Some(plane) = self.planes.get(face.plane as usize) else {
                continue;
            };
            let normal = if face.plane_side != 0 {
                -plane.normal
            } else {
                plane.normal
            };
            if normal.z > best_up
                && let Some(ti) = self.texinfos.get(face.texinfo as usize)
                && ti.miptex >= 0
                && let Some(tex) = self.textures.get(ti.miptex as usize)
            {
                best_up = normal.z;
                best_tex = Some(tex.name.as_str());
            }
        }
        best_tex
    }

    /// Reconstruct exact per-face lightmap atlas rectangles matching [`LightmapAtlas`] packing.
    pub fn build_face_lightmap_rects(&self) -> Vec<FaceLightmapInfo> {
        let draw_models = collect_brush_draw_models(&self.entities, &self.models);
        let mut packer = ShelfPacker::for_light(self.lighting.len());
        let _ = packer.alloc_rect(2, 2);
        let mut out = Vec::new();
        for brush in &draw_models {
            let model = &self.models[brush.model_index];
            let first = model.first_face.max(0) as usize;
            let count = model.num_faces.max(0) as usize;
            let end = first.saturating_add(count).min(self.faces.len());
            for face_index in first..end {
                let face = &self.faces[face_index];
                let Some(texinfo) = self.texinfos.get(face.texinfo as usize) else {
                    continue;
                };
                if texinfo.miptex < 0 || (texinfo.miptex as usize) >= self.textures.len() {
                    continue;
                }
                let tex = &self.textures[texinfo.miptex as usize];
                if is_sky_texture(&tex.name) || is_tool_texture(&tex.name) {
                    continue;
                }
                let Some((_poly, _st, _ems, _emt, lm_w, lm_h)) = face_extents_and_st(
                    face,
                    texinfo,
                    &self.vertices_raw,
                    &self.edges,
                    &self.surf_edges,
                ) else {
                    continue;
                };
                if self.planes.get(face.plane as usize).is_none() {
                    continue;
                }
                let is_water = is_water_texture(&tex.name);
                let has_lightmap = !is_water
                    && face.lightmap_offset >= 0
                    && face.styles[0] != 255
                    && (texinfo.flags & 1) == 0;
                if !has_lightmap {
                    continue;
                }
                let lm_off = face.lightmap_offset as usize;
                let page_bytes = (lm_w as usize) * (lm_h as usize) * 3;
                if lm_off.saturating_add(page_bytes) > self.lighting.len() {
                    continue;
                }
                let Some((ox, oy)) = packer.alloc_rect(lm_w, lm_h) else {
                    continue;
                };
                let mut num_styles = 0u8;
                for (page, &s) in face.styles.iter().enumerate() {
                    if s == 255 || lm_off + (page + 1) * page_bytes > self.lighting.len() {
                        break;
                    }
                    num_styles += 1;
                }
                out.push(FaceLightmapInfo {
                    face_index,
                    atlas_x: ox + 1,
                    atlas_y: oy + 1,
                    width: lm_w,
                    height: lm_h,
                    styles: face.styles,
                    num_styles: num_styles.max(1),
                    lightmap_offset: lm_off,
                });
            }
        }
        out
    }

    /// Per-face lightmap rectangles with the plane and the lightmap axes, and the node tree: what
    /// the dynamic lights need.
    pub fn build_face_dlight_infos(&self) -> FaceDlights {
        let draw_models = collect_brush_draw_models(&self.entities, &self.models);
        let mut packer = ShelfPacker::for_light(self.lighting.len());
        let _ = packer.alloc_rect(2, 2);
        let mut out = Vec::new();
        let mut models = Vec::with_capacity(draw_models.len());
        for brush in &draw_models {
            let model = &self.models[brush.model_index];
            let model_origin = brush.origin + model.origin;
            let first_info = out.len();
            let first = model.first_face.max(0) as usize;
            let count = model.num_faces.max(0) as usize;
            let end = first.saturating_add(count).min(self.faces.len());
            for face_index in first..end {
                let face = &self.faces[face_index];
                let Some(texinfo) = self.texinfos.get(face.texinfo as usize) else {
                    continue;
                };
                if texinfo.miptex < 0 || (texinfo.miptex as usize) >= self.textures.len() {
                    continue;
                }
                let tex = &self.textures[texinfo.miptex as usize];
                if is_sky_texture(&tex.name) || is_tool_texture(&tex.name) {
                    continue;
                }
                let Some((poly, _st, ext_min_s, ext_min_t, lm_w, lm_h)) = face_extents_and_st(
                    face,
                    texinfo,
                    &self.vertices_raw,
                    &self.edges,
                    &self.surf_edges,
                ) else {
                    continue;
                };
                let Some(plane) = self.planes.get(face.plane as usize) else {
                    continue;
                };
                let is_water = is_water_texture(&tex.name);
                let has_lightmap = !is_water
                    && face.lightmap_offset >= 0
                    && face.styles[0] != 255
                    && (texinfo.flags & 1) == 0;
                if !has_lightmap {
                    continue;
                }
                let lm_off = face.lightmap_offset as usize;
                let page_bytes = (lm_w as usize) * (lm_h as usize) * 3;
                if lm_off.saturating_add(page_bytes) > self.lighting.len() {
                    continue;
                }
                let Some((ox, oy)) = packer.alloc_rect(lm_w, lm_h) else {
                    continue;
                };
                let mut bounds_min = Vec3::splat(f32::INFINITY);
                let mut bounds_max = Vec3::splat(f32::NEG_INFINITY);
                for &p in &poly {
                    let wp = p + model_origin;
                    bounds_min = bounds_min.min(wp);
                    bounds_max = bounds_max.max(wp);
                }
                let mut num_styles = 0u8;
                for (page, &s) in face.styles.iter().enumerate() {
                    if s == 255 || lm_off + (page + 1) * page_bytes > self.lighting.len() {
                        break;
                    }
                    num_styles += 1;
                }
                out.push(FaceDlightInfo {
                    rect: FaceLightmapInfo {
                        face_index,
                        atlas_x: ox + 1,
                        atlas_y: oy + 1,
                        width: lm_w,
                        height: lm_h,
                        styles: face.styles,
                        num_styles: num_styles.max(1),
                        lightmap_offset: lm_off,
                    },
                    model_origin,
                    plane_normal: plane.normal,
                    plane_dist: plane.dist,
                    s_vec: texinfo.s_vec,
                    s_shift: texinfo.s_shift,
                    t_vec: texinfo.t_vec,
                    t_shift: texinfo.t_shift,
                    lm_min_s: ext_min_s * 16.0,
                    lm_min_t: ext_min_t * 16.0,
                    bounds_min,
                    bounds_max,
                });
            }
            models.push(DlightModel {
                index: brush.model_index,
                root: model.head_nodes[0],
                origin: model_origin,
                infos: first_info..out.len(),
            });
        }
        let nodes: Vec<DlightNode> = self
            .nodes
            .iter()
            .map(|n| {
                let plane = self.planes.get(n.plane as usize);
                DlightNode {
                    normal: plane.map_or(Vec3::ZERO, |p| p.normal),
                    dist: plane.map_or(0.0, |p| p.dist),
                    children: n.children,
                    first_face: u32::from(n.first_face),
                    num_faces: u32::from(n.num_faces),
                }
            })
            .collect();
        let mut info_of_face = vec![u32::MAX; self.faces.len()];
        for (i, info) in out.iter().enumerate() {
            info_of_face[info.rect.face_index] = i as u32;
        }
        let mut in_node = vec![false; self.faces.len()];
        for n in &nodes {
            for face in n.first_face..n.first_face + n.num_faces {
                if let Some(slot) = in_node.get_mut(face as usize) {
                    *slot = true;
                }
            }
        }
        let outside_nodes = (0..out.len() as u32)
            .filter(|&i| !in_node[out[i as usize].rect.face_index])
            .collect();
        FaceDlights {
            infos: out,
            nodes,
            models,
            info_of_face,
            outside_nodes,
        }
    }

    pub fn build_texture_anim_table(&self) -> TextureAnimTable {
        TextureAnimTable::from_textures(&self.textures)
    }

    /// Return a mask indexed by `face_index` (`0..self.faces.len()`) of world faces in any leaf
    /// potentially visible from `camera_pos`. Returns `None` if `visibility` is empty or the
    /// camera is outside valid PVS leafs.
    pub fn visible_world_face_mask(&self, camera_pos: Vec3) -> Option<Vec<bool>> {
        if self.visibility.is_empty() || self.leafs.is_empty() || self.faces.is_empty() {
            return None;
        }
        let cam_leaf = self.find_leaf(camera_pos);
        let pvs = self.decompress_pvs(cam_leaf);
        let world = self.models.first()?;
        let num_vis_leafs = world
            .vis_leafs
            .max(0)
            .min(self.leafs.len().saturating_sub(1) as i32) as usize;
        if cam_leaf == 0 {
            return None;
        }
        let mut mask = vec![false; self.faces.len()];
        // PVS bit `v` corresponds to BSP leaf `v + 1` (leaf 0 is solid).
        for (v, &vis) in pvs.iter().take(num_vis_leafs).enumerate() {
            if !vis {
                continue;
            }
            let Some(leaf) = self.leafs.get(v + 1) else {
                continue;
            };
            let first = (leaf.first_mark_surface as usize).min(self.mark_surfaces.len());
            let count = leaf.num_mark_surfaces as usize;
            let end = first.saturating_add(count).min(self.mark_surfaces.len());
            for &face_idx in &self.mark_surfaces[first..end] {
                if let Some(slot) = mask.get_mut(face_idx as usize) {
                    *slot = true;
                }
            }
        }
        Some(mask)
    }

    /// Build per-face triangulated geometry for world model `0` so the renderer can cull world
    /// faces dynamically against PVS visibility while using the same [`LightmapAtlas`] UVs.
    pub fn build_world_face_meshes(
        &self,
    ) -> (Vec<BspVertex>, Vec<u32>, Vec<Option<WorldFaceSpan>>) {
        let mut spans = vec![None; self.faces.len()];
        let Some(world) = self.models.first() else {
            return (Vec::new(), Vec::new(), spans);
        };
        let rects = self.build_face_lightmap_rects();
        let mut rect_map: HashMap<usize, FaceLightmapInfo> = HashMap::with_capacity(rects.len());
        for r in rects {
            rect_map.insert(r.face_index, r);
        }
        let atlas_w = self.lightmap_atlas.width.max(1) as f32;
        let atlas_h = self.lightmap_atlas.height.max(1) as f32;
        let neutral_uv = [2.0 / atlas_w, 2.0 / atlas_h];
        let random_tiles = RandomTileTable::from_textures(&self.textures);
        let mut verts = Vec::new();
        let mut indices = Vec::new();

        let first = world.first_face.max(0) as usize;
        let count = world.num_faces.max(0) as usize;
        let end = first.saturating_add(count).min(self.faces.len());
        for face_index in first..end {
            let face = &self.faces[face_index];
            let Some(texinfo) = self.texinfos.get(face.texinfo as usize) else {
                continue;
            };
            if texinfo.miptex < 0 || (texinfo.miptex as usize) >= self.textures.len() {
                continue;
            }
            let base_tex_idx = texinfo.miptex as usize;
            if is_sky_texture(&self.textures[base_tex_idx].name)
                || is_tool_texture(&self.textures[base_tex_idx].name)
            {
                continue;
            }
            let Some((poly_verts, st_coords, ext_min_s, ext_min_t, _lm_w, _lm_h)) =
                face_extents_and_st(
                    face,
                    texinfo,
                    &self.vertices_raw,
                    &self.edges,
                    &self.surf_edges,
                )
            else {
                continue;
            };
            let tex_idx = random_tiles.resolve(base_tex_idx, &self.textures, ext_min_s, ext_min_t);
            let tex = &self.textures[tex_idx];
            let Some(plane) = self.planes.get(face.plane as usize) else {
                continue;
            };
            let normal = if face.plane_side != 0 {
                -plane.normal
            } else {
                plane.normal
            };
            let is_water = is_water_texture(&tex.name);
            let is_scroll = tex.name.to_ascii_lowercase().starts_with("scroll");
            let rect = rect_map.get(&face_index).copied();

            let mut surf_flags = 0u32;
            if tex.alpha_test {
                surf_flags |= SURF_FLAG_ALPHATEST;
            }
            if is_water {
                surf_flags |= SURF_FLAG_WATER;
            }
            if is_scroll {
                surf_flags |= SURF_FLAG_SCROLL;
            }
            if rect.is_none() {
                surf_flags |= SURF_FLAG_NO_LIGHTMAP;
            }
            let render_mode = if tex.alpha_test {
                RenderMode::AlphaTest
            } else {
                RenderMode::Normal
            };
            let tex_w = tex.width.max(1) as f32;
            let tex_h = tex.height.max(1) as f32;
            let first_index = indices.len() as u32;
            if is_water {
                let water = WaterFace {
                    texinfo,
                    normal,
                    lm_uv: neutral_uv,
                    alpha: 1.0,
                    flags: surf_flags,
                    both_sides: false,
                };
                water.push(&poly_verts, &mut verts, &mut indices);
                spans[face_index] = Some(WorldFaceSpan {
                    face_index,
                    texture_index: tex_idx,
                    render_mode,
                    first_index,
                    index_count: (indices.len() as u32) - first_index,
                });
                continue;
            }
            let base_v = verts.len() as u32;

            for (&p, &(s, t)) in poly_verts.iter().zip(st_coords.iter()) {
                let world_pos = p + world.origin;
                let lm_uv = if let Some(r) = rect {
                    [
                        (r.atlas_x as f32 + (s / 16.0 - ext_min_s) + 0.5) / atlas_w,
                        (r.atlas_y as f32 + (t / 16.0 - ext_min_t) + 0.5) / atlas_h,
                    ]
                } else {
                    neutral_uv
                };
                verts.push(BspVertex {
                    position: world_pos.to_array(),
                    normal: normal.to_array(),
                    uv: [s / tex_w, t / tex_h],
                    lm_uv,
                    alpha: 1.0,
                    flags: surf_flags,
                });
            }

            let mut area_vec = Vec3::ZERO;
            for i in 1..(poly_verts.len() - 1) {
                area_vec +=
                    (poly_verts[i] - poly_verts[0]).cross(poly_verts[i + 1] - poly_verts[0]);
            }
            let flip = area_vec.dot(normal) < 0.0;
            for i in 1..(poly_verts.len() as u32 - 1) {
                if flip {
                    indices.extend_from_slice(&[base_v, base_v + i + 1, base_v + i]);
                } else {
                    indices.extend_from_slice(&[base_v, base_v + i, base_v + i + 1]);
                }
            }
            spans[face_index] = Some(WorldFaceSpan {
                face_index,
                texture_index: tex_idx,
                render_mode,
                first_index,
                index_count: (indices.len() as u32) - first_index,
            });
        }
        (verts, indices, spans)
    }

    /// The outlines of the drawn faces of brush model `model`; 0 is the world.
    pub fn face_outlines(&self, model: usize) -> Vec<FaceOutline> {
        let Some(m) = self.models.get(model) else {
            return Vec::new();
        };
        let random_tiles = RandomTileTable::from_textures(&self.textures);
        let first = m.first_face.max(0) as usize;
        let count = m.num_faces.max(0) as usize;
        let faces = self.faces.iter().enumerate().skip(first).take(count);
        faces
            .filter_map(|(face_index, face)| {
                let texinfo = self.texinfos.get(face.texinfo as usize)?;
                let base = usize::try_from(texinfo.miptex).ok()?;
                let tex = self.textures.get(base)?;
                if is_sky_texture(&tex.name) || is_tool_texture(&tex.name) {
                    return None;
                }
                let (points, _, min_s, min_t, ..) = face_extents_and_st(
                    face,
                    texinfo,
                    &self.vertices_raw,
                    &self.edges,
                    &self.surf_edges,
                )?;
                let texture = random_tiles.resolve(base, &self.textures, min_s, min_t);
                let plane = self.planes.get(face.plane as usize)?;
                let side = if face.plane_side != 0 { -1.0 } else { 1.0 };
                let water = is_water_texture(&tex.name);
                let mut loops = Vec::new();
                if water {
                    cut_water_polygon(&points, &mut loops);
                } else {
                    loops.push(points);
                }
                let last = *loops.last()?.last()?;
                let tex = &self.textures[texture];
                let tile = if water {
                    [WATER_GRID; 2]
                } else {
                    [tex.width.max(1) as f32, tex.height.max(1) as f32]
                };
                let last_uv = [
                    (last.dot(texinfo.s_vec) + texinfo.s_shift) / tile[0],
                    (last.dot(texinfo.t_vec) + texinfo.t_shift) / tile[1],
                ];
                Some(FaceOutline {
                    texture,
                    last_uv,
                    face_index,
                    water,
                    normal: plane.normal * side,
                    dist: plane.dist * side,
                    loops,
                })
            })
            .collect()
    }

    /// A face that is neither sky nor water.
    pub fn is_plain_face(&self, face: usize) -> bool {
        let texinfo = |f: &Face| self.texinfos.get(usize::from(f.texinfo));
        let texture = self.faces.get(face).and_then(texinfo).and_then(|t| {
            let index = usize::try_from(t.miptex).ok()?;
            self.textures.get(index)
        });
        texture.is_none_or(|t| !is_sky_texture(&t.name) && !is_water_texture(&t.name))
    }

    /// Index into [`Self::faces`] and corners of every `sky` face of the world.
    pub fn sky_face_polygons(&self) -> Vec<(usize, Vec<Vec3>)> {
        let Some(world) = self.models.first() else {
            return Vec::new();
        };
        let first = world.first_face.max(0) as usize;
        let end = first
            .saturating_add(world.num_faces.max(0) as usize)
            .min(self.faces.len());
        (first.min(end)..end)
            .filter_map(|index| {
                let face = &self.faces[index];
                let texinfo = self.texinfos.get(face.texinfo as usize)?;
                let tex = self.textures.get(usize::try_from(texinfo.miptex).ok()?)?;
                if !is_sky_texture(&tex.name) {
                    return None;
                }
                let (points, ..) = face_extents_and_st(
                    face,
                    texinfo,
                    &self.vertices_raw,
                    &self.edges,
                    &self.surf_edges,
                )?;
                Some((index, points.iter().map(|p| *p + world.origin).collect()))
            })
            .collect()
    }

    /// GoldSrc `R_LightPoint(point)` with vertical node raycast and 4-style lightstyle summation.
    pub fn sample_light_point_styled(&self, point: Vec3, style_values: &[f32; 64]) -> Vec3 {
        let Some(world) = self.models.first() else {
            return Vec3::splat(0.85);
        };
        if let Some(rgb) = self.recursive_light_point(
            None,
            world.head_nodes[0],
            point,
            point - Vec3::new(0.0, 0.0, 2048.0),
            style_values,
            0,
        ) {
            return rgb;
        }
        self.sample_light_point(point)
    }

    /// The faces of `node` with their numbers.
    fn node_faces(&self, node: &Node) -> impl Iterator<Item = (usize, &Face)> {
        let first = usize::from(node.first_face);
        let faces = self.faces.iter().enumerate().skip(first);
        faces.take(usize::from(node.num_faces))
    }

    pub fn face_rects(&self) -> FaceRects {
        FaceRects(self.faces.iter().map(|f| self.face_rect(f)).collect())
    }

    fn face_rect(&self, face: &Face) -> Option<FaceRect> {
        let texinfo = self.texinfos.get(face.texinfo as usize)?;
        let first = usize::try_from(face.first_edge).ok()?;
        let edges = self
            .surf_edges
            .get(first..first.checked_add(usize::from(face.num_edges))?)?;
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for &edge in edges {
            let ends = self.edges.get(edge.unsigned_abs() as usize)?;
            let v = *self
                .vertices_raw
                .get(usize::from(ends[usize::from(edge < 0)]))?;
            let st = [
                v.dot(texinfo.s_vec) + texinfo.s_shift,
                v.dot(texinfo.t_vec) + texinfo.t_shift,
            ];
            for i in 0..2 {
                min[i] = min[i].min(st[i]);
                max[i] = max[i].max(st[i]);
            }
        }
        let corner = min.map(|v| (v / 16.0).floor() as i32 * 16);
        let far = max.map(|v| (v / 16.0).ceil() as i32 * 16);
        Some(FaceRect {
            corner,
            size: [
                far[0].checked_sub(corner[0])?,
                far[1].checked_sub(corner[1])?,
            ],
        })
    }

    /// Texture offset of `p` from the corner of `face` and the size of the face, in texels;
    /// `None` outside of it. Like the engine this tests the texture rectangle, not the polygon.
    fn offset_in_face(
        rect: Option<FaceRect>,
        texinfo: &TexInfo,
        p: Vec3,
    ) -> Option<(i32, i32, i32, i32)> {
        let FaceRect { corner, size } = rect?;
        let ds = ((p.dot(texinfo.s_vec) + texinfo.s_shift) as i32).checked_sub(corner[0])?;
        let dt = ((p.dot(texinfo.t_vec) + texinfo.t_shift) as i32).checked_sub(corner[1])?;
        let [ext_s, ext_t] = size;
        ((0..=ext_s).contains(&ds) && (0..=ext_t).contains(&dt)).then_some((ds, dt, ext_s, ext_t))
    }

    /// The first world face on the way from `start` to `end` (`hw.dll:0x101e79b0`).
    fn face_on_line(
        &self,
        rects: &FaceRects,
        node_idx: i32,
        start: Vec3,
        end: Vec3,
        depth: usize,
    ) -> Option<&Face> {
        if node_idx < 0 || depth > 256 {
            return None;
        }
        let node = self.nodes.get(node_idx as usize)?;
        let plane = self.planes.get(node.plane as usize)?;
        let front = plane.normal.dot(start) - plane.dist;
        let back = plane.normal.dot(end) - plane.dist;
        let side = usize::from(front < 0.0);
        let near = i32::from(node.children[side]);
        if (back < 0.0) == (front < 0.0) {
            return self.face_on_line(rects, near, start, end, depth + 1);
        }
        let mid = start + (end - start) * (front / (front - back));
        self.face_on_line(rects, near, start, mid, depth + 1)
            .or_else(|| {
                let hit = |&(i, face): &(usize, &Face)| {
                    self.texinfos
                        .get(face.texinfo as usize)
                        .is_some_and(|t| Self::offset_in_face(rects.of(i), t, mid).is_some())
                };
                self.node_faces(node).find(hit).map(|(_, face)| face)
            })
            .or_else(|| {
                self.face_on_line(
                    rects,
                    i32::from(node.children[side ^ 1]),
                    mid,
                    end,
                    depth + 1,
                )
            })
    }

    /// Light of a studio model at `origin` (`hw.dll:0x101f1ef0`): the sun (`sv_skyvec`,
    /// `sv_skycolor`) when it reaches the model, else the light of the floor below with a
    /// direction from four samples around it. `inverted` is `EF_INVLIGHT`.
    #[allow(clippy::too_many_arguments)]
    pub fn entity_light(
        &self,
        rects: &FaceRects,
        origin: Vec3,
        inverted: bool,
        sky_vec: Vec3,
        sky_color: Option<[f32; 3]>,
        style_values: &[f32; 64],
    ) -> EntityLight {
        let head = self.models.first().map_or(-1, |world| world.head_nodes[0]);
        let down = if inverted { 1.0 } else { -1.0 };
        let start = origin - Vec3::new(0.0, 0.0, down * 8.0);
        if let Some(sky) = sky_color {
            let color = Vec3::from_array(sky).trunc();
            let hit = self.face_on_line(rects, head, start, origin - sky_vec * 8192.0, 0);
            let is_sky = hit
                .and_then(|face| self.texinfos.get(face.texinfo as usize))
                .and_then(|t| self.textures.get(t.miptex as usize))
                .is_some_and(|t| is_sky_texture(&t.name));
            if is_sky && color.element_sum() != 0.0 {
                return EntityLight {
                    color: color / 255.0,
                    dir: sky_vec,
                };
            }
        }
        let end = start + Vec3::new(0.0, 0.0, down * 2048.0);
        let at = |x: f32, y: f32| {
            if self.lighting.is_empty() {
                return Vec3::ONE;
            }
            let by = Vec3::new(x, y, 0.0);
            self.recursive_light_point(Some(rects), head, start + by, end + by, style_values, 0)
                .unwrap_or(Vec3::ZERO)
        };
        let level = |x, y| (at(x, y) * 255.0).round().element_sum() / 768.0;
        let [a, b, c, d] = [
            level(-16.0, -16.0),
            level(16.0, -16.0),
            level(16.0, 16.0),
            level(-16.0, 16.0),
        ];
        EntityLight {
            color: at(0.0, 0.0),
            dir: Vec3::new(a - b - c + d, b + a - c - d, down).normalize(),
        }
    }

    /// The light under `origin` as a movement command carries it (`cl.light_level`, set while the
    /// gun is drawn, `hw.dll:0x10243150`): the mean of the three colours.
    pub fn light_level(&self, rects: &FaceRects, origin: Vec3, style_values: &[f32; 64]) -> u8 {
        let head = self.models.first().map_or(-1, |world| world.head_nodes[0]);
        let end = origin - Vec3::Z * 2048.0;
        let light = if self.lighting.is_empty() {
            Vec3::ONE
        } else {
            self.recursive_light_point(Some(rects), head, origin, end, style_values, 0)
                .unwrap_or(Vec3::ZERO)
        };
        ((light * 255.0).round().element_sum() as u32 / 3) as u8
    }

    /// `RecursiveLightPoint` (`hw.dll:0x10242100`), in `0.0..=1.0`. `None` when no lit face is
    /// hit, which is black in the engine.
    #[allow(clippy::too_many_arguments)]
    fn recursive_light_point(
        &self,
        rects: Option<&FaceRects>,
        node_idx: i32,
        start: Vec3,
        end: Vec3,
        style_values: &[f32; 64],
        depth: usize,
    ) -> Option<Vec3> {
        if node_idx < 0 || depth > 256 {
            return None;
        }
        let node = self.nodes.get(node_idx as usize)?;
        let plane = self.planes.get(node.plane as usize)?;
        let front = plane.normal.dot(start) - plane.dist;
        let back = plane.normal.dot(end) - plane.dist;
        let side = usize::from(front < 0.0);
        if (back < 0.0) == (front < 0.0) {
            return self.recursive_light_point(
                rects,
                i32::from(node.children[side]),
                start,
                end,
                style_values,
                depth + 1,
            );
        }
        let frac = (front / (front - back)).clamp(0.0, 1.0);
        let mid = start + (end - start) * frac;
        if let Some(hit) = self.recursive_light_point(
            rects,
            i32::from(node.children[side]),
            start,
            mid,
            style_values,
            depth + 1,
        ) {
            return Some(hit);
        }

        for (i, face) in self.node_faces(node) {
            let Some(texinfo) = self.texinfos.get(face.texinfo as usize) else {
                continue;
            };
            // `SURF_DRAWTILED`
            if texinfo.flags & 1 != 0 {
                continue;
            }
            let rect = rects.map_or_else(|| self.face_rect(face), |r| r.of(i));
            let Some((ds, dt, ext_s, ext_t)) = Self::offset_in_face(rect, texinfo, mid) else {
                continue;
            };
            let lm_off = usize::try_from(face.lightmap_offset).ok()?;
            let width = (ext_s >> 4) as usize + 1;
            let page_bytes = width * ((ext_t >> 4) as usize + 1) * 3;
            let texel = ((ds >> 4) as usize + (dt >> 4) as usize * width) * 3;
            let mut accum = [0u32; 3];
            for (page, &style) in face.styles.iter().enumerate() {
                if style == 255 {
                    break;
                }
                let src = lm_off + page * page_bytes + texel;
                let Some(sample) = self.lighting.get(src..src + 3) else {
                    break;
                };
                let mul = style_values.get(usize::from(style)).copied().unwrap_or(1.0);
                let scale = lightstyle_f32_to_scale(mul);
                for (sum, c) in accum.iter_mut().zip(sample) {
                    *sum += u32::from(*c) * scale;
                }
            }
            // Never black: that would mean that nothing was hit.
            let [r, g, b] = accum.map(|c| (c >> 8).min(255));
            return Some(Vec3::new(r.max(1) as f32, g as f32, b as f32) / 255.0);
        }

        self.recursive_light_point(
            rects,
            i32::from(node.children[side ^ 1]),
            mid,
            end,
            style_values,
            depth + 1,
        )
    }

    /// The faces a decal of half size `reach` at `center` can lie on, by walking the tree under
    /// `head_node` (`R_DecalNode`, hw.dll 0x10248520): the faces of every plane that passes within
    /// 4 units. Sky, water and scrolling faces take no decals.
    pub fn decal_faces(&self, head_node: i32, center: Vec3, reach: f32) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![head_node];
        // A broken tree may loop.
        let mut left = self.nodes.len();
        while let Some(index) = stack.pop() {
            let Some(node) = usize::try_from(index).ok().and_then(|i| self.nodes.get(i)) else {
                continue;
            };
            if left == 0 {
                break;
            }
            left -= 1;
            let Some(plane) = self.planes.get(node.plane as usize) else {
                continue;
            };
            let dist = center.dot(plane.normal) - plane.dist;
            let [front, back] = node.children.map(i32::from);
            if dist > reach {
                stack.push(front);
                continue;
            }
            if dist < -reach {
                stack.push(back);
                continue;
            }
            if dist.abs() < 4.0 {
                let first = usize::from(node.first_face);
                let end = (first + usize::from(node.num_faces)).min(self.faces.len());
                out.extend((first..end).filter(|&face| self.face_takes_decals(face)));
            }
            stack.extend([back, front]);
        }
        out
    }

    fn face_takes_decals(&self, face_index: usize) -> bool {
        let texinfo = self
            .texinfos
            .get(usize::from(self.faces[face_index].texinfo));
        let Some(texinfo) = texinfo.filter(|t| t.flags & 1 == 0) else {
            return false;
        };
        usize::try_from(texinfo.miptex)
            .ok()
            .and_then(|i| self.textures.get(i))
            .is_none_or(|tex| {
                !is_sky_texture(&tex.name)
                    && !is_tool_texture(&tex.name)
                    && !is_water_texture(&tex.name)
                    && !tex.name.to_ascii_lowercase().starts_with("scroll")
            })
    }

    pub fn face_shape(&self, face_index: usize) -> Option<FaceShape> {
        let face = self.faces.get(face_index)?;
        let texinfo = self.texinfos.get(usize::from(face.texinfo))?;
        let plane = self.planes.get(usize::from(face.plane))?;
        let (verts, st, min_s, min_t, width, height) = face_extents_and_st(
            face,
            texinfo,
            &self.vertices_raw,
            &self.edges,
            &self.surf_edges,
        )?;
        Some(FaceShape {
            verts: verts
                .into_iter()
                .zip(st.into_iter().map(|(s, t)| [s, t]))
                .collect(),
            normal: if face.plane_side == 0 {
                plane.normal
            } else {
                -plane.normal
            },
            texinfo: *texinfo,
            texture_mins: [min_s * 16.0, min_t * 16.0],
            extents: [(width - 1) as f32 * 16.0, (height - 1) as f32 * 16.0],
        })
    }
}

fn parse_wad_list(raw: &str) -> Vec<String> {
    raw.split(';')
        .filter_map(|entry| {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                return None;
            }
            let file = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
            if file.is_empty() {
                None
            } else {
                Some(file.to_ascii_lowercase())
            }
        })
        .collect()
}

/// Compact 2x2 checkerboard stub (`16` bytes vs `16 KiB` for `64x64`) used for invalid/missing
/// `LUMP_TEXTURES` entries so untrusted BSP lumps cannot amplify small inputs into gigabytes of
/// fallback allocations.
fn compact_fallback_checkerboard(name: &str) -> DecodedTexture {
    const DARK: [u8; 4] = [32, 32, 36, 255];
    const LIGHT: [u8; 4] = [196, 181, 80, 255];
    let mut rgba = Vec::with_capacity(16);
    rgba.extend_from_slice(&DARK);
    rgba.extend_from_slice(&LIGHT);
    rgba.extend_from_slice(&LIGHT);
    rgba.extend_from_slice(&DARK);
    DecodedTexture {
        name: name.to_string(),
        width: 2,
        height: 2,
        rgba,
        alpha_test: false,
    }
}

/// `wad_textures`: also a texture that is in the map comes from the wads the map names, and from
/// nowhere else (hw.dll `0x10240f50`, `r_wadtextures`).
fn parse_and_resolve_textures(
    tex_lump: &[u8],
    wad_names: &[String],
    vfs: &Vfs,
    water_fogs: &mut HashMap<usize, [u8; 4]>,
    wad_textures: bool,
) -> Vec<DecodedTexture> {
    if tex_lump.len() < 4 {
        return Vec::new();
    }
    let Ok(raw_count) = read_i32(tex_lump, 0) else {
        return Vec::new();
    };
    if raw_count <= 0 {
        return Vec::new();
    }
    // Bound `nummiptex` by the actual offset table size (`(len - 4) / 4`) and a hard cap so
    // untrusted BSP lumps cannot trigger `Vec::with_capacity` OOM or multi-GiB aliased decode
    // bombs (`BSP-4`).
    const MAX_BSP_TEXTURES: usize = 4096;
    const MAX_BSP_DECODED_PIXELS: usize = 32 * 1024 * 1024;
    let max_entries = (tex_lump.len() - 4) / 4;
    let count = (raw_count as usize).min(max_entries).min(MAX_BSP_TEXTURES);

    // Load referenced WADs first, plus common CS/HL fallback WADs.
    let mut loaded_wads: Vec<WadArchive> = Vec::new();
    let mut seen_wads: HashMap<String, ()> = HashMap::new();
    let mut load_wad = |loaded_wads: &mut Vec<WadArchive>, wad_name: &str| {
        let lower = wad_name.to_ascii_lowercase();
        if seen_wads.contains_key(&lower) {
            return;
        }
        seen_wads.insert(lower.clone(), ());
        if let Ok(bytes) = vfs.read_bytes(&lower) {
            match WadArchive::parse(bytes) {
                Ok(archive) => loaded_wads.push(archive),
                Err(err) => warn!(wad = %lower, %err, "Failed to parse WAD3 archive"),
            }
        }
    };

    for w in wad_names {
        load_wad(&mut loaded_wads, w);
    }
    let map_wads = loaded_wads.len();
    for fallback in ["cstrike.wad", "halflife.wad", "liquids.wad", "cs_dust.wad"] {
        load_wad(&mut loaded_wads, fallback);
    }

    const MAX_FULL_FALLBACKS: usize = 64;
    let mut full_fallbacks = 0usize;
    let mut decoded_pixels = 0usize;
    let mut textures = Vec::with_capacity(count);
    for i in 0..count {
        let off_pos = 4 + i * 4;
        let Ok(offset) = read_i32(tex_lump, off_pos) else {
            textures.push(compact_fallback_checkerboard("missing"));
            continue;
        };
        let Some(start) = usize::try_from(offset).ok() else {
            textures.push(compact_fallback_checkerboard("missing"));
            continue;
        };
        if start.checked_add(40).is_none_or(|end| end > tex_lump.len()) {
            textures.push(compact_fallback_checkerboard("missing"));
            continue;
        }
        let slice = &tex_lump[start..];
        let name = read_cstr(&slice[0..16]);
        let mip0_off = read_u32(slice, 24).unwrap_or(0);

        if decoded_pixels >= MAX_BSP_DECODED_PIXELS {
            textures.push(compact_fallback_checkerboard(&name));
            continue;
        }

        let replaced = wad_textures && mip0_off != 0;
        if mip0_off != 0 && !replaced {
            // Check declared miptex dimensions against the cumulative pixel budget BEFORE
            // allocating RGBA output (`BSP-4`).
            let w = read_u32(slice, 16).unwrap_or(0) as usize;
            let h = read_u32(slice, 20).unwrap_or(0) as usize;
            let needed = w.saturating_mul(h);
            if needed > 0 && decoded_pixels.saturating_add(needed) > MAX_BSP_DECODED_PIXELS {
                warn!(texture = %name, w, h, "BSP decoded texture pixel budget exceeded");
                textures.push(compact_fallback_checkerboard(&name));
                continue;
            }
            // Embedded texture inside BSP
            match decode_miptex(slice) {
                Ok(tex) => {
                    if let Some(fog) = water_fog(&name, slice) {
                        water_fogs.insert(i, fog);
                    }
                    decoded_pixels = decoded_pixels
                        .saturating_add((tex.width as usize).saturating_mul(tex.height as usize));
                    textures.push(tex);
                    continue;
                }
                Err(err) => {
                    warn!(texture = %name, %err, "Failed to decode embedded BSP texture");
                }
            }
        }

        // External texture: look up in loaded WAD archives
        let mut resolved = None;
        let wads = if replaced {
            &loaded_wads[..map_wads]
        } else {
            &loaded_wads[..]
        };
        for wad in wads {
            if let Ok(Some(tex)) = wad.decode_texture(&name) {
                if let Some(fog) = wad.miptex(&name).and_then(|m| water_fog(&name, m)) {
                    water_fogs.insert(i, fog);
                }
                resolved = Some(tex);
                break;
            }
        }

        // Last resort: scan any other WADs in VFS root if not found yet
        if resolved.is_none() && !replaced && !is_tool_texture(&name) {
            for wad_file in vfs.list_dir("", Some("wad")) {
                if seen_wads.contains_key(&wad_file) {
                    continue;
                }
                seen_wads.insert(wad_file.clone(), ());
                if let Ok(bytes) = vfs.read_bytes(&wad_file)
                    && let Ok(archive) = WadArchive::parse(bytes)
                {
                    if let Ok(Some(tex)) = archive.decode_texture(&name) {
                        if let Some(fog) = archive.miptex(&name).and_then(|m| water_fog(&name, m)) {
                            water_fogs.insert(i, fog);
                        }
                        resolved = Some(tex);
                    }
                    loaded_wads.push(archive);
                    if resolved.is_some() {
                        break;
                    }
                }
            }
        }

        if let Some(tex) = resolved {
            let px = (tex.width as usize).saturating_mul(tex.height as usize);
            if decoded_pixels.saturating_add(px) <= MAX_BSP_DECODED_PIXELS {
                decoded_pixels = decoded_pixels.saturating_add(px);
                textures.push(tex);
            } else {
                textures.push(compact_fallback_checkerboard(&name));
            }
        } else {
            if !is_tool_texture(&name) {
                warn!(texture = %name, "{TEXTURE_NOT_FOUND}");
            }
            textures.push(if full_fallbacks < MAX_FULL_FALLBACKS {
                full_fallbacks += 1;
                fallback_checkerboard(&name)
            } else {
                compact_fallback_checkerboard(&name)
            });
        }
    }

    textures
}

fn is_tool_texture(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "sky" | "aaatrigger" | "clip" | "origin" | "hint" | "skip" | "null" | "bevel"
    )
}

fn is_sky_texture(name: &str) -> bool {
    name.eq_ignore_ascii_case("sky")
}

/// The textures whose faces move like water (hw.dll 0x10240070).
fn is_water_texture(name: &str) -> bool {
    let starts = |with: &str| {
        name.get(..with.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(with))
    };
    starts("!") || starts("laser") || starts("water")
}

/// [`RenderBatch::water_fog`] of the texture `name`.
fn water_fog(name: &str, miptex: &[u8]) -> Option<[u8; 4]> {
    if !is_water_texture(name) {
        return None;
    }
    crate::wad::miptex_palette(miptex)?
        .get(9..13)?
        .try_into()
        .ok()
}

/// Water is cut along this grid, because it only moves at its corners.
const WATER_GRID: f32 = 64.0;
/// Twice as wide as a map can be. Water that is wider is damage, and has no end of pieces.
const WATER_WIDEST: f32 = 16384.0;

/// Cut a water polygon into pieces like retail (hw.dll 0x10251b20): at the grid line next to the
/// middle, unless one side would be narrower than eight units.
fn cut_water_polygon(poly: &[Vec3], out: &mut Vec<Vec<Vec3>>) {
    let far = |v: &Vec3| (*v - poly[0]).abs().max_element() > WATER_WIDEST;
    if poly.iter().any(far) {
        out.push(poly.to_vec());
        return;
    }
    for axis in 0..3 {
        let along = |v: &Vec3| v[axis];
        let min = poly.iter().map(along).fold(f32::INFINITY, f32::min);
        let max = poly.iter().map(along).fold(f32::NEG_INFINITY, f32::max);
        let line = ((min + max) * 0.5 / WATER_GRID + 0.5).floor() * WATER_GRID;
        if max - line < 8.0 || line - min < 8.0 {
            continue;
        }
        let (mut front, mut back) = (Vec::new(), Vec::new());
        for (i, &v) in poly.iter().enumerate() {
            let next = poly[(i + 1) % poly.len()];
            let (d, dn) = (v[axis] - line, next[axis] - line);
            if d >= 0.0 {
                front.push(v);
            }
            if d <= 0.0 {
                back.push(v);
            }
            if d != 0.0 && dn != 0.0 && (d > 0.0) != (dn > 0.0) {
                let cut = v + (next - v) * (d / (d - dn));
                front.push(cut);
                back.push(cut);
            }
        }
        cut_water_polygon(&front, out);
        cut_water_polygon(&back, out);
        return;
    }
    out.push(poly.to_vec());
}

/// A water face on its way into the vertex buffer.
struct WaterFace<'a> {
    texinfo: &'a TexInfo,
    normal: Vec3,
    lm_uv: [f32; 2],
    alpha: f32,
    flags: u32,
    /// Brush entities show their water from behind too.
    both_sides: bool,
}

impl WaterFace<'_> {
    /// Texture coordinates of water ignore the offset and the size of the texture: 64 units are
    /// always one tile.
    fn push(&self, poly: &[Vec3], verts: &mut Vec<BspVertex>, indices: &mut Vec<u32>) {
        let mut pieces = Vec::new();
        cut_water_polygon(poly, &mut pieces);
        for piece in &pieces {
            let base = verts.len() as u32;
            let len = piece.len() as u32;
            let mut corners_of = |flags| {
                verts.extend(piece.iter().map(|&p| BspVertex {
                    position: p.to_array(),
                    normal: self.normal.to_array(),
                    uv: [
                        p.dot(self.texinfo.s_vec) / WATER_GRID,
                        p.dot(self.texinfo.t_vec) / WATER_GRID,
                    ],
                    lm_uv: self.lm_uv,
                    alpha: self.alpha,
                    flags,
                }));
            };
            corners_of(self.flags);
            if self.both_sides {
                corners_of(self.flags | SURF_FLAG_WATER_BACK);
            }
            let turn = (1..piece.len().saturating_sub(1))
                .map(|i| (piece[i] - piece[0]).cross(piece[i + 1] - piece[0]))
                .sum::<Vec3>();
            let flip = turn.dot(self.normal) < 0.0;
            let last = len - 1;
            for i in 1..last {
                let corners = if flip { [0, i + 1, i] } else { [0, i, i + 1] };
                indices.extend(corners.map(|k| base + k));
                // From behind retail walks the corners backwards, so the triangles lie differently.
                if self.both_sides {
                    indices.extend(corners.map(|k| base + len + last - k));
                }
            }
        }
    }
}

struct ShelfPacker {
    width: u32,
    height: u32,
    /// How high it may grow.
    max_height: u32,
    cursor_x: u32,
    cursor_y: u32,
    shelf_h: u32,
    /// Empty when only the places are asked for.
    rgba: Vec<u8>,
}

impl ShelfPacker {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            max_height: height,
            cursor_x: 0,
            cursor_y: 0,
            shelf_h: 0,
            rgba: Vec::new(),
        }
    }

    /// For the light of a map with `lump` bytes of it. The same for the same map, as the places
    /// are worked out more than once.
    fn for_light(lump: usize) -> Self {
        let page = (LIGHTMAP_ATLAS_SIZE * LIGHTMAP_ATLAS_SIZE) as usize;
        let width = match lump / 3 {
            luxels if luxels <= page => LIGHTMAP_ATLAS_SIZE,
            luxels if luxels <= page * 4 => LIGHTMAP_ATLAS_SIZE * 2,
            _ => LIGHTMAP_ATLAS_MAX,
        };
        Self {
            max_height: LIGHTMAP_ATLAS_MAX,
            ..Self::new(width, LIGHTMAP_ATLAS_SIZE)
        }
    }

    /// With the picture itself, white where nothing is.
    fn with_pixels(mut self) -> Self {
        self.rgba = vec![255; self.pixel_bytes()];
        self
    }

    fn pixel_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    fn alloc_rect(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let pw = w + 2;
        let ph = h + 2;
        if pw > self.width || ph > self.height {
            return None;
        }
        if self.cursor_x + pw > self.width {
            self.cursor_x = 0;
            self.cursor_y += self.shelf_h;
            self.shelf_h = 0;
        }
        while self.cursor_y + ph > self.height {
            if self.height >= self.max_height {
                return None;
            }
            self.height *= 2;
            if !self.rgba.is_empty() {
                self.rgba.resize(self.pixel_bytes(), 255);
            }
        }
        let ox = self.cursor_x;
        let oy = self.cursor_y;
        self.cursor_x += pw;
        self.shelf_h = self.shelf_h.max(ph);
        Some((ox, oy))
    }

    /// Allocate a `(w + 2) x (h + 2)` padded slot and copy RGB luxels with 1px clamped border.
    /// Returns top-left `(inner_x, inner_y)` of the `w x h` content inside the atlas.
    fn pack_rgb(&mut self, w: u32, h: u32, rgb: &[u8]) -> Option<(u32, u32)> {
        let (ox, oy) = self.alloc_rect(w, h)?;
        let pw = w + 2;
        let ph = h + 2;

        // Fill padded rectangle by clamping coordinates into [0..w-1, 0..h-1]
        for py in 0..ph {
            let sy = py.saturating_sub(1).min(h - 1);
            for px in 0..pw {
                let sx = px.saturating_sub(1).min(w - 1);
                let src = ((sy * w + sx) * 3) as usize;
                let dst = (((oy + py) * self.width + (ox + px)) * 4) as usize;
                if src + 2 < rgb.len() && dst + 3 < self.rgba.len() {
                    self.rgba[dst] = rgb[src];
                    self.rgba[dst + 1] = rgb[src + 1];
                    self.rgba[dst + 2] = rgb[src + 2];
                    self.rgba[dst + 3] = 255;
                }
            }
        }

        Some((ox + 1, oy + 1))
    }
}

struct BrushDrawInfo {
    model_index: usize,
    dynamic_tag: usize,
    origin: Vec3,
    render_mode: RenderMode,
    alpha: f32,
}

fn collect_brush_draw_models(entities: &[Entity], models: &[BspModel]) -> Vec<BrushDrawInfo> {
    let mut draw_models = Vec::new();
    if !models.is_empty() {
        draw_models.push(BrushDrawInfo {
            model_index: 0,
            dynamic_tag: 0,
            origin: Vec3::ZERO,
            render_mode: RenderMode::Normal,
            alpha: 1.0,
        });
    }

    // BSP-4: deduplicate `*N` submodels and bound draw_models so malicious LUMP_ENTITIES
    // aliasing one large submodel thousands of times cannot OOM geometry/decal builders.
    const MAX_BRUSH_DRAW_MODELS: usize = 2048;
    let mut seen_submodels = std::collections::HashSet::new();
    for ent in entities {
        if draw_models.len() >= MAX_BRUSH_DRAW_MODELS {
            break;
        }
        let Some(model_str) = ent.get("model") else {
            continue;
        };
        let Some(idx_str) = model_str.strip_prefix('*') else {
            continue;
        };
        let Ok(model_index) = idx_str.parse::<usize>() else {
            continue;
        };
        if model_index == 0 || model_index >= models.len() {
            continue;
        }

        // Skip invisible trigger/zone/clip brush entities
        let cls = ent.classname();
        if cls.starts_with("trigger_")
            || cls == "func_buyzone"
            || cls == "func_bomb_target"
            || cls == "func_hostage_rescue"
            || cls == "func_escapezone"
            || cls == "func_vip_safetyzone"
            || cls == "func_ladder"
            || cls == "func_friction"
            || cls == "env_sound"
        {
            continue;
        }
        if !seen_submodels.insert(model_index) {
            continue;
        }

        let raw_mode = ent.get_i32("rendermode").unwrap_or(0);
        let raw_amt = ent.get_f32("renderamt").unwrap_or(255.0).clamp(0.0, 255.0);
        // GAP-135: `renderamt == 0` submodels are kept. The networked renderamt (env_render,
        // fades) decides per frame whether they are visible; the geometry must exist to reveal.
        let (render_mode, alpha) = match raw_mode {
            2 | 1 => (RenderMode::Transparent, raw_amt / 255.0),
            4 => (RenderMode::AlphaTest, 1.0),
            5 => (RenderMode::Additive, raw_amt / 255.0),
            _ => (RenderMode::Normal, 1.0),
        };

        // GAP-135: every `*N` brush entity owns its submodel batches (`dynamic_tag = N`) and is
        // drawn through the networked entity transform; none is merged into model 0, whose
        // mesh `r_vis` replaces with the PVS-culled world faces.
        let origin = ent.get_vec3("origin").unwrap_or(Vec3::ZERO);
        draw_models.push(BrushDrawInfo {
            model_index,
            dynamic_tag: model_index,
            origin,
            render_mode,
            alpha,
        });
    }
    draw_models
}

type FaceExtents = (Vec<Vec3>, Vec<(f32, f32)>, f32, f32, u32, u32);

fn face_extents_and_st(
    face: &Face,
    texinfo: &TexInfo,
    vertices_raw: &[Vec3],
    edges: &[[u16; 2]],
    surf_edges: &[i32],
) -> Option<FaceExtents> {
    let num_edges = face.num_edges as usize;
    if num_edges < 3 || face.first_edge < 0 {
        return None;
    }
    let fe = face.first_edge as usize;
    if fe.saturating_add(num_edges) > surf_edges.len() {
        return None;
    }

    let mut poly_verts = Vec::with_capacity(num_edges);
    for &se in &surf_edges[fe..fe + num_edges] {
        let v_idx = if se >= 0 {
            edges.get(se as usize).map(|e| e[0] as usize)
        } else {
            // BSP-5: `unsigned_abs` avoids debug overflow on `i32::MIN`.
            edges.get(se.unsigned_abs() as usize).map(|e| e[1] as usize)
        };
        let pos = v_idx.and_then(|idx| vertices_raw.get(idx).copied())?;
        if !pos.is_finite() {
            return None;
        }
        poly_verts.push(pos);
    }
    if poly_verts.len() < 3 {
        return None;
    }

    let mut st_coords = Vec::with_capacity(poly_verts.len());
    let mut min_s = f32::INFINITY;
    let mut max_s = f32::NEG_INFINITY;
    let mut min_t = f32::INFINITY;
    let mut max_t = f32::NEG_INFINITY;
    for &p in &poly_verts {
        let s = p.dot(texinfo.s_vec) + texinfo.s_shift;
        let t = p.dot(texinfo.t_vec) + texinfo.t_shift;
        if !s.is_finite() || !t.is_finite() {
            return None;
        }
        let size = texinfo.size_coords(p);
        min_s = min_s.min(size[0]);
        max_s = max_s.max(size[0]);
        min_t = min_t.min(size[1]);
        max_t = max_t.max(size[1]);
        st_coords.push((s, t));
    }

    let ext_min_s = (min_s / 16.0).floor();
    let ext_max_s = (max_s / 16.0).ceil();
    let ext_min_t = (min_t / 16.0).floor();
    let ext_max_t = (max_t / 16.0).ceil();
    // BSP-5: `saturating_add` avoids debug overflow when `ext_max - ext_min >= i32::MAX as f32`.
    let lm_w = ((ext_max_s - ext_min_s) as i32)
        .saturating_add(1)
        .clamp(1, 256) as u32;
    let lm_h = ((ext_max_t - ext_min_t) as i32)
        .saturating_add(1)
        .clamp(1, 256) as u32;
    Some((poly_verts, st_coords, ext_min_s, ext_min_t, lm_w, lm_h))
}

#[allow(clippy::too_many_arguments)]
fn build_render_geometry(
    entities: &[Entity],
    planes: &[Plane],
    vertices_raw: &[Vec3],
    texinfos: &[TexInfo],
    faces: &[Face],
    lighting: &[u8],
    edges: &[[u16; 2]],
    surf_edges: &[i32],
    models: &[BspModel],
    textures: &[DecodedTexture],
) -> (LightmapAtlas, Vec<BspVertex>, Vec<u32>, Vec<RenderBatch>) {
    let draw_models = collect_brush_draw_models(entities, models);
    let random_tiles = RandomTileTable::from_textures(textures);
    let default_tables = GammaTables::default();
    let default_lightscale = default_tables.lightscale(false);
    let default_style_scale = lightstyle_f32_to_scale(1.0);

    let mut packer = ShelfPacker::for_light(lighting.len()).with_pixels();
    let mut packed_faces = 0usize;
    let mut left_out = 0usize;

    let neutral_rgb = [255u8; 2 * 2 * 3];
    let neutral_slot = packer.pack_rgb(2, 2, &neutral_rgb).unwrap_or((1, 1));
    // In luxels until the size of the atlas is known.
    let neutral_uv = [neutral_slot.0 as f32 + 1.0, neutral_slot.1 as f32 + 1.0];

    // Group triangles by (render_mode_rank, dynamic_tag, texture_index) for minimal draw calls
    // while keeping breakables & doors independently togglable/movable!
    type BucketKey = (u8, usize, usize);
    let mut buckets: HashMap<BucketKey, (RenderMode, Vec<BspVertex>, Vec<u32>)> = HashMap::new();

    for brush in &draw_models {
        let model = &models[brush.model_index];
        // BSP-1: clamp `first` so `first > faces.len()` never panics with start > end.
        let first = (model.first_face.max(0) as usize).min(faces.len());
        let count = model.num_faces.max(0) as usize;
        let end = first.saturating_add(count).min(faces.len());

        for face in &faces[first..end] {
            let Some(texinfo) = texinfos.get(face.texinfo as usize) else {
                continue;
            };
            if texinfo.miptex < 0 || (texinfo.miptex as usize) >= textures.len() {
                continue;
            }
            let base_tex_idx = texinfo.miptex as usize;
            if is_sky_texture(&textures[base_tex_idx].name)
                || is_tool_texture(&textures[base_tex_idx].name)
            {
                continue;
            }

            let Some((poly_verts, st_coords, ext_min_s, ext_min_t, lm_w, lm_h)) =
                face_extents_and_st(face, texinfo, vertices_raw, edges, surf_edges)
            else {
                continue;
            };
            let tex_idx = random_tiles.resolve(base_tex_idx, textures, ext_min_s, ext_min_t);
            let tex = &textures[tex_idx];

            let Some(plane) = planes.get(face.plane as usize) else {
                continue;
            };
            let normal = if face.plane_side != 0 {
                -plane.normal
            } else {
                plane.normal
            };

            let is_water = is_water_texture(&tex.name);
            // Water of a brush entity shows only its level faces, without the bottom
            // (hw.dll 0x10249960 with `gl_watersides` 0).
            let entity_water = is_water && brush.model_index != 0;
            if entity_water && (plane.plane_type != 2 || plane.dist <= model.mins.z) {
                continue;
            }
            let is_scroll = tex.name.to_ascii_lowercase().starts_with("scroll");
            let alpha_test = tex.alpha_test || brush.render_mode == RenderMode::AlphaTest;

            let has_lightmap = !is_water
                && face.lightmap_offset >= 0
                && face.styles[0] != 255
                && (texinfo.flags & 1) == 0;

            let packed_slot = if has_lightmap {
                let lm_off = face.lightmap_offset as usize;
                let luxel_count = (lm_w as usize) * (lm_h as usize);
                let byte_len = luxel_count * 3;
                if lm_off.saturating_add(byte_len) <= lighting.len() {
                    let mut blocklights = vec![0u32; luxel_count * 3];
                    for (page, &style) in face.styles.iter().enumerate() {
                        if style == 255 {
                            break;
                        }
                        let page_off = lm_off + page * byte_len;
                        if page_off + byte_len > lighting.len() {
                            break;
                        }
                        for i in 0..luxel_count {
                            let src = page_off + i * 3;
                            blocklights[i * 3] += u32::from(lighting[src]) * default_style_scale;
                            blocklights[i * 3 + 1] +=
                                u32::from(lighting[src + 1]) * default_style_scale;
                            blocklights[i * 3 + 2] +=
                                u32::from(lighting[src + 2]) * default_style_scale;
                        }
                    }
                    let mut lm_rgb = Vec::with_capacity(byte_len);
                    for i in 0..luxel_count {
                        let px = build_lightmap_pixel(
                            [
                                blocklights[i * 3],
                                blocklights[i * 3 + 1],
                                blocklights[i * 3 + 2],
                            ],
                            default_lightscale,
                            &default_tables,
                        );
                        lm_rgb.extend_from_slice(&px[..3]);
                    }
                    let slot = packer.pack_rgb(lm_w, lm_h, &lm_rgb);
                    if slot.is_some() {
                        packed_faces += 1;
                    } else {
                        left_out += 1;
                    }
                    slot
                } else {
                    None
                }
            } else {
                None
            };

            let mut surf_flags = 0u32;
            if alpha_test {
                surf_flags |= SURF_FLAG_ALPHATEST;
            }
            if is_water {
                surf_flags |= SURF_FLAG_WATER;
            }
            if packed_slot.is_none() {
                surf_flags |= SURF_FLAG_NO_LIGHTMAP;
            }
            if is_scroll {
                surf_flags |= SURF_FLAG_SCROLL;
            }

            let effective_mode = match brush.render_mode {
                RenderMode::Additive => RenderMode::Additive,
                RenderMode::Transparent => RenderMode::Transparent,
                RenderMode::AlphaTest => RenderMode::AlphaTest,
                RenderMode::Normal => {
                    if alpha_test {
                        RenderMode::AlphaTest
                    } else {
                        RenderMode::Normal
                    }
                }
            };
            let mode_rank = match effective_mode {
                RenderMode::Normal => 0,
                RenderMode::AlphaTest => 1,
                RenderMode::Transparent => 2,
                RenderMode::Additive => 3,
            };

            let alpha = brush.alpha;

            let entry = buckets
                .entry((mode_rank, brush.dynamic_tag, tex_idx))
                .or_insert_with(|| (effective_mode, Vec::new(), Vec::new()));

            if is_water {
                let water = WaterFace {
                    texinfo,
                    normal,
                    lm_uv: neutral_uv,
                    alpha,
                    flags: surf_flags,
                    both_sides: entity_water,
                };
                water.push(&poly_verts, &mut entry.1, &mut entry.2);
                continue;
            }

            let base_v = entry.1.len() as u32;
            let tex_w = tex.width.max(1) as f32;
            let tex_h = tex.height.max(1) as f32;

            for (&p, &(s, t)) in poly_verts.iter().zip(st_coords.iter()) {
                // Brush submodels are drawn through the entity transform, which already carries
                // the networked `origin`; adding the `origin` key here as well would apply it
                // twice. (`dmodel_t.origin` is zero in compiled GoldSrc maps and origin-brush
                // geometry is pre-centered.)
                let world_pos = p + model.origin;
                let lm_uv = if let Some((ax, ay)) = packed_slot {
                    let lu = ax as f32 + (s / 16.0 - ext_min_s) + 0.5;
                    let lv = ay as f32 + (t / 16.0 - ext_min_t) + 0.5;
                    [lu, lv]
                } else {
                    neutral_uv
                };
                entry.1.push(BspVertex {
                    position: world_pos.to_array(),
                    normal: normal.to_array(),
                    uv: [s / tex_w, t / tex_h],
                    lm_uv,
                    alpha,
                    flags: surf_flags,
                });
            }

            // Ensure CCW winding relative to the BSP face normal!
            // Sum cross products across the entire fan so collinear T-junction vertices
            // inserted by hlbsp/zhlt along an edge never produce a zero cross product.
            let mut area_vec = Vec3::ZERO;
            for i in 1..(poly_verts.len() - 1) {
                let e1 = poly_verts[i] - poly_verts[0];
                let e2 = poly_verts[i + 1] - poly_verts[0];
                area_vec += e1.cross(e2);
            }
            let flip = area_vec.dot(normal) < 0.0;

            for i in 1..(poly_verts.len() as u32 - 1) {
                if flip {
                    entry.2.push(base_v);
                    entry.2.push(base_v + i + 1);
                    entry.2.push(base_v + i);
                } else {
                    entry.2.push(base_v);
                    entry.2.push(base_v + i);
                    entry.2.push(base_v + i + 1);
                }
            }
        }
    }

    // Flatten buckets sorted by (render_mode_rank, texture_index) so opaque draws before transparent
    let mut keys: Vec<BucketKey> = buckets.keys().copied().collect();
    keys.sort_unstable();

    let mut all_vertices = Vec::new();
    let mut all_indices = Vec::new();
    let mut batches = Vec::with_capacity(keys.len());

    for key in keys {
        let Some((render_mode, verts, inds)) = buckets.remove(&key) else {
            continue;
        };
        if inds.is_empty() {
            continue;
        }
        let vertex_offset = all_vertices.len() as u32;
        let first_index = all_indices.len() as u32;
        all_vertices.extend(verts);
        all_indices.extend(inds.into_iter().map(|idx| idx + vertex_offset));
        batches.push(RenderBatch {
            texture_index: key.2,
            render_mode,
            model_index: key.1,
            first_index,
            index_count: (all_indices.len() as u32) - first_index,
            water_fog: None,
        });
    }

    if left_out > 0 {
        warn!(faces = left_out, "{LIGHT_LEFT_OUT}");
    }
    for vertex in &mut all_vertices {
        vertex.lm_uv[0] /= packer.width as f32;
        vertex.lm_uv[1] /= packer.height as f32;
    }
    let atlas = LightmapAtlas {
        width: packer.width,
        height: packer.height,
        rgba: packer.rgba,
        packed_faces,
    };

    (atlas, all_vertices, all_indices, batches)
}

fn extract_spawns(entities: &[Entity]) -> Vec<SpawnPoint> {
    let mut spawns = Vec::new();
    for ent in entities {
        let team = match ent.classname() {
            "info_player_start" => SpawnTeam::CounterTerrorist,
            "info_player_deathmatch" => SpawnTeam::Terrorist,
            _ => continue,
        };
        let Some(position) = ent.get_vec3("origin") else {
            continue;
        };
        let yaw_deg = ent
            .get_vec3("angles")
            .map(|a| a.y)
            .or_else(|| ent.get_f32("angle"))
            .unwrap_or(0.0);
        spawns.push(SpawnPoint {
            position,
            yaw_deg,
            team,
        });
    }
    spawns
}

fn extract_hostage_spawns(entities: &[Entity]) -> Vec<(Vec3, f32)> {
    let mut out = Vec::new();
    for ent in entities {
        if ent.classname() != "hostage_entity" {
            continue;
        }
        let Some(pos) = ent.get_vec3("origin") else {
            continue;
        };
        let yaw = ent
            .get_vec3("angles")
            .map(|a| a.y)
            .or_else(|| ent.get_f32("angle"))
            .unwrap_or(0.0);
        out.push((pos, yaw));
    }
    out
}

fn extract_brush_entities(entities: &[Entity], models: &[BspModel]) -> Vec<BrushEntity> {
    let mut out = Vec::new();
    const MAX_BRUSH_ENTITIES: usize = 2048;
    let mut seen_submodels = std::collections::HashSet::new();
    for ent in entities {
        if out.len() >= MAX_BRUSH_ENTITIES {
            break;
        }
        let Some(model_str) = ent.get("model") else {
            continue;
        };
        let Some(idx_str) = model_str.strip_prefix('*') else {
            continue;
        };
        let Ok(model_index) = idx_str.parse::<usize>() else {
            continue;
        };
        if model_index == 0 || model_index >= models.len() || !seen_submodels.insert(model_index) {
            continue;
        }
        let m = &models[model_index];
        let origin = ent.get_vec3("origin").unwrap_or(Vec3::ZERO) + m.origin;
        let mins = m.mins + origin;
        let maxs = m.maxs + origin;
        let cls = ent.classname();

        let kind = match cls {
            "func_ladder" => BrushVolumeKind::Ladder,
            "func_buyzone" => {
                let team = match ent.get_i32("team") {
                    Some(1) => Some(SpawnTeam::Terrorist),
                    Some(2) => Some(SpawnTeam::CounterTerrorist),
                    _ => None,
                };
                BrushVolumeKind::BuyZone { team }
            }
            "func_bomb_target" => BrushVolumeKind::BombTarget,
            "func_hostage_rescue" => BrushVolumeKind::HostageRescue,
            "func_breakable" => {
                let health = ent.get_f32("health").unwrap_or(50.0).max(1.0);
                let material = ent.get_i32("material").unwrap_or(0);
                BrushVolumeKind::Breakable { health, material }
            }
            "func_door" | "func_door_rotating" => {
                let speed = ent.get_f32("speed").unwrap_or(100.0).max(20.0);
                let lip = ent.get_f32("lip").unwrap_or(8.0);
                let wait = ent.get_f32("wait").unwrap_or(4.0);
                let yaw = ent
                    .get_vec3("angles")
                    .map(|a| a.y)
                    .or_else(|| ent.get_f32("angle"))
                    .unwrap_or(0.0);
                let move_dir = if (yaw - (-1.0)).abs() < 0.1 {
                    Vec3::Z
                } else if (yaw - (-2.0)).abs() < 0.1 {
                    -Vec3::Z
                } else {
                    let r = yaw.to_radians();
                    Vec3::new(r.cos(), r.sin(), 0.0)
                };
                BrushVolumeKind::Door {
                    speed,
                    lip,
                    move_dir,
                    wait,
                    rotating: cls == "func_door_rotating",
                }
            }
            "func_wall" | "func_pushable" | "func_button" | "func_plat" | "func_train" => {
                BrushVolumeKind::Solid
            }
            _ => continue,
        };

        out.push(BrushEntity {
            classname: cls.to_string(),
            model_index,
            origin,
            mins,
            maxs,
            kind,
        });
    }
    out
}

/// Parse BSP `LUMP_ENTITIES` blocks (`{ "key" "value" ... }`).
pub fn parse_entities(input: &str) -> Vec<Entity> {
    let mut entities = Vec::new();
    let mut current: Option<Vec<(String, String)>> = None;
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        match ch {
            '{' => {
                chars.next();
                current = Some(Vec::new());
            }
            '}' => {
                chars.next();
                if let Some(pairs) = current.take() {
                    entities.push(Entity { properties: pairs });
                }
            }
            '"' => {
                let key = read_quoted(&mut chars);
                skip_ws(&mut chars);
                if chars.peek() == Some(&'"') {
                    let val = read_quoted(&mut chars);
                    if let Some(ref mut pairs) = current {
                        pairs.push((key.to_ascii_lowercase(), val));
                    }
                }
            }
            _ => {
                chars.next();
            }
        }
    }

    entities
}

fn skip_ws(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else {
            break;
        }
    }
}

fn read_quoted(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut out = String::new();
    if chars.peek() == Some(&'"') {
        chars.next();
    }
    for ch in chars.by_ref() {
        if ch == '"' {
            break;
        }
        out.push(ch);
    }
    out
}

fn parse_planes(data: &[u8]) -> Result<Vec<Plane>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 20);
    for chunk in data.as_chunks::<20>().0 {
        out.push(Plane {
            normal: Vec3::new(
                read_f32(chunk, 0)?,
                read_f32(chunk, 4)?,
                read_f32(chunk, 8)?,
            ),
            dist: read_f32(chunk, 12)?,
            plane_type: read_i32(chunk, 16)?,
        });
    }
    Ok(out)
}

fn parse_vertices(data: &[u8]) -> Result<Vec<Vec3>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 12);
    for chunk in data.as_chunks::<12>().0 {
        out.push(Vec3::new(
            read_f32(chunk, 0)?,
            read_f32(chunk, 4)?,
            read_f32(chunk, 8)?,
        ));
    }
    Ok(out)
}

fn parse_nodes(data: &[u8]) -> Result<Vec<Node>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 24);
    for chunk in data.as_chunks::<24>().0 {
        out.push(Node {
            plane: read_u32(chunk, 0)?,
            children: [read_i16(chunk, 4)?, read_i16(chunk, 6)?],
            mins: [
                read_i16(chunk, 8)?,
                read_i16(chunk, 10)?,
                read_i16(chunk, 12)?,
            ],
            maxs: [
                read_i16(chunk, 14)?,
                read_i16(chunk, 16)?,
                read_i16(chunk, 18)?,
            ],
            first_face: read_u16(chunk, 20)?,
            num_faces: read_u16(chunk, 22)?,
        });
    }
    Ok(out)
}

fn parse_texinfos(data: &[u8]) -> Result<Vec<TexInfo>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 40);
    for chunk in data.as_chunks::<40>().0 {
        out.push(TexInfo {
            s_vec: Vec3::new(
                read_f32(chunk, 0)?,
                read_f32(chunk, 4)?,
                read_f32(chunk, 8)?,
            ),
            s_shift: read_f32(chunk, 12)?,
            t_vec: Vec3::new(
                read_f32(chunk, 16)?,
                read_f32(chunk, 20)?,
                read_f32(chunk, 24)?,
            ),
            t_shift: read_f32(chunk, 28)?,
            miptex: read_i32(chunk, 32)?,
            flags: read_i32(chunk, 36)?,
        });
    }
    Ok(out)
}

fn parse_faces(data: &[u8]) -> Result<Vec<Face>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 20);
    for chunk in data.as_chunks::<20>().0 {
        out.push(Face {
            plane: read_u16(chunk, 0)?,
            plane_side: read_u16(chunk, 2)?,
            first_edge: read_i32(chunk, 4)?,
            num_edges: read_u16(chunk, 8)?,
            texinfo: read_u16(chunk, 10)?,
            styles: [chunk[12], chunk[13], chunk[14], chunk[15]],
            lightmap_offset: read_i32(chunk, 16)?,
        });
    }
    Ok(out)
}

fn parse_clipnodes(data: &[u8]) -> Result<Vec<ClipNode>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 8);
    for chunk in data.as_chunks::<8>().0 {
        out.push(ClipNode {
            plane: read_i32(chunk, 0)?,
            children: [read_i16(chunk, 4)?, read_i16(chunk, 6)?],
        });
    }
    Ok(out)
}

fn parse_leafs(data: &[u8]) -> Result<Vec<Leaf>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 28);
    for chunk in data.as_chunks::<28>().0 {
        out.push(Leaf {
            contents: read_i32(chunk, 0)?,
            vis_offset: read_i32(chunk, 4)?,
            mins: [
                read_i16(chunk, 8)?,
                read_i16(chunk, 10)?,
                read_i16(chunk, 12)?,
            ],
            maxs: [
                read_i16(chunk, 14)?,
                read_i16(chunk, 16)?,
                read_i16(chunk, 18)?,
            ],
            first_mark_surface: read_u16(chunk, 20)?,
            num_mark_surfaces: read_u16(chunk, 22)?,
            ambient_levels: [chunk[24], chunk[25], chunk[26], chunk[27]],
        });
    }
    Ok(out)
}

fn parse_u16_vec(data: &[u8]) -> Result<Vec<u16>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 2);
    for chunk in data.as_chunks::<2>().0 {
        out.push(read_u16(chunk, 0)?);
    }
    Ok(out)
}

fn parse_edges(data: &[u8]) -> Result<Vec<[u16; 2]>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 4);
    for chunk in data.as_chunks::<4>().0 {
        out.push([read_u16(chunk, 0)?, read_u16(chunk, 2)?]);
    }
    Ok(out)
}

fn parse_i32_vec(data: &[u8]) -> Result<Vec<i32>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 4);
    for chunk in data.as_chunks::<4>().0 {
        out.push(read_i32(chunk, 0)?);
    }
    Ok(out)
}

fn parse_models(data: &[u8]) -> Result<Vec<BspModel>, BspError> {
    let mut out = Vec::with_capacity(data.len() / 64);
    for chunk in data.as_chunks::<64>().0 {
        out.push(BspModel {
            mins: Vec3::new(
                read_f32(chunk, 0)?,
                read_f32(chunk, 4)?,
                read_f32(chunk, 8)?,
            ),
            maxs: Vec3::new(
                read_f32(chunk, 12)?,
                read_f32(chunk, 16)?,
                read_f32(chunk, 20)?,
            ),
            origin: Vec3::new(
                read_f32(chunk, 24)?,
                read_f32(chunk, 28)?,
                read_f32(chunk, 32)?,
            ),
            head_nodes: [
                read_i32(chunk, 36)?,
                read_i32(chunk, 40)?,
                read_i32(chunk, 44)?,
                read_i32(chunk, 48)?,
            ],
            vis_leafs: read_i32(chunk, 52)?,
            first_face: read_i32(chunk, 56)?,
            num_faces: read_i32(chunk, 60)?,
        });
    }
    Ok(out)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, BspError> {
    let arr: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or(BspError::Truncated("u16"))?
        .try_into()
        .map_err(|_| BspError::Truncated("u16"))?;
    Ok(u16::from_le_bytes(arr))
}

fn read_i16(bytes: &[u8], offset: usize) -> Result<i16, BspError> {
    let arr: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or(BspError::Truncated("i16"))?
        .try_into()
        .map_err(|_| BspError::Truncated("i16"))?;
    Ok(i16::from_le_bytes(arr))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, BspError> {
    let arr: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(BspError::Truncated("u32"))?
        .try_into()
        .map_err(|_| BspError::Truncated("u32"))?;
    Ok(u32::from_le_bytes(arr))
}

fn read_i32(bytes: &[u8], offset: usize) -> Result<i32, BspError> {
    let arr: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(BspError::Truncated("i32"))?
        .try_into()
        .map_err(|_| BspError::Truncated("i32"))?;
    Ok(i32::from_le_bytes(arr))
}

fn read_f32(bytes: &[u8], offset: usize) -> Result<f32, BspError> {
    let arr: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(BspError::Truncated("f32"))?
        .try_into()
        .map_err(|_| BspError::Truncated("f32"))?;
    Ok(f32::from_le_bytes(arr))
}

#[cfg(test)]
mod tests {
    #[test]
    fn gap_087_entity_lump_keeps_repeated_keys_in_file_order() {
        let ents = super::parse_entities(
            "{ \"classname\" \"game_player_equip\" \"weapon_ak47\" \"1\" \"Weapon_AK47\" \"2\" \"origin\" \"1 2 3\" }
{ \"classname\" \"worldspawn\" }",
        );
        assert_eq!(ents.len(), 2);
        let keys: Vec<&str> = ents[0].properties.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["classname", "weapon_ak47", "weapon_ak47", "origin"]);
        assert_eq!(
            ents[0].get_all("weapon_ak47").collect::<Vec<_>>(),
            ["1", "2"]
        );
        assert_eq!(
            ents[0].get("weapon_ak47"),
            Some("2"),
            "the last pair wins for `get`"
        );
        assert_eq!(ents[0].classname(), "game_player_equip");
        let mut e = ents[0].clone();
        e.set("weapon_ak47", "9");
        assert_eq!(e.get_all("weapon_ak47").collect::<Vec<_>>(), ["1", "9"]);
        e.set("new_key", "x");
        assert_eq!(e.get("new_key"), Some("x"));
    }

    use super::*;

    #[test]
    fn gap_141_texture_anim_steps_at_10hz() {
        let tex = |name: &str| DecodedTexture {
            name: name.to_string(),
            width: 16,
            height: 16,
            rgba: vec![0; 16 * 16 * 4],
            alpha_test: false,
        };
        let table = TextureAnimTable::from_textures(&[
            tex("+0button"),
            tex("+1button"),
            tex("+abutton"),
            tex("+bbutton"),
            tex("wall"),
        ]);
        // GoldSrc steps `(int)(time * 10)`: 0.0s -> +0button, 0.15s -> +1button
        assert_eq!(table.resolve(0, 0.0, 0.0), 0);
        assert_eq!(table.resolve(0, 0.15, 0.0), 1);
        assert_eq!(table.resolve(0, 0.25, 0.0), 0);
        // Non-zero entity frame switches to +A/+B chain
        assert_eq!(table.resolve(0, 0.0, 1.0), 2);
        assert_eq!(table.resolve(0, 0.15, 1.0), 3);
        // A face that names the +A loop shows it while the entity is off, and +0 when it is on.
        assert_eq!(table.resolve(2, 0.0, 0.0), 2);
        assert_eq!(table.resolve(2, 0.15, 0.0), 3);
        assert_eq!(table.resolve(2, 0.0, 1.0), 0);
        // Plain texture unchanged
        assert_eq!(table.resolve(4, 0.5, 1.0), 4);
    }

    fn gap_127_fixture(classes: &[(&str, &str)]) -> (Vec<BspVertex>, Vec<RenderBatch>, usize) {
        let mut entities = vec![Entity {
            properties: vec![("classname".to_string(), "worldspawn".to_string())],
        }];
        let mut models = Vec::new();
        let mut faces = Vec::new();
        // Model 0 (world) plus one single-face submodel per entity.
        for i in 0..=classes.len() {
            models.push(BspModel {
                mins: Vec3::ZERO,
                maxs: Vec3::ZERO,
                origin: Vec3::ZERO,
                head_nodes: [0; 4],
                vis_leafs: 0,
                first_face: i as i32,
                num_faces: 1,
            });
            faces.push(Face {
                plane: 0,
                plane_side: 0,
                first_edge: 0,
                num_edges: 3,
                texinfo: 0,
                styles: [255; 4],
                lightmap_offset: -1,
            });
        }
        for (i, (cls, origin)) in classes.iter().enumerate() {
            entities.push(Entity {
                properties: vec![
                    ("classname".to_string(), cls.to_string()),
                    ("model".to_string(), format!("*{}", i + 1)),
                    ("origin".to_string(), origin.to_string()),
                ],
            });
        }
        let planes = vec![Plane {
            normal: Vec3::Z,
            dist: 0.0,
            plane_type: 2,
        }];
        let verts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 16.0, 0.0),
            Vec3::new(16.0, 0.0, 0.0),
        ];
        let texinfos = vec![TexInfo {
            s_vec: Vec3::X,
            s_shift: 0.0,
            t_vec: Vec3::Y,
            t_shift: 0.0,
            miptex: 0,
            flags: 0,
        }];
        let edges = vec![[0u16, 0], [0, 1], [1, 2], [2, 0]];
        let surf_edges = vec![1, 2, 3];
        let textures = vec![DecodedTexture {
            name: "wall".to_string(),
            width: 16,
            height: 16,
            rgba: vec![255; 16 * 16 * 4],
            alpha_test: false,
        }];
        let n_models = models.len();
        let (_, v, _, b) = build_render_geometry(
            &entities,
            &planes,
            &verts,
            &texinfos,
            &faces,
            &[],
            &edges,
            &surf_edges,
            &models,
            &textures,
        );
        (v, b, n_models)
    }

    #[test]
    fn water_is_cut_at_the_grid_and_never_into_slivers() {
        let square = |size: f32| {
            [(0.0, 0.0), (0.0, size), (size, size), (size, 0.0)]
                .map(|(x, y)| Vec3::new(x, y, 5.0))
                .to_vec()
        };
        let mut pieces = Vec::new();
        cut_water_polygon(&square(128.0), &mut pieces);
        assert_eq!(pieces.len(), 4);
        for piece in &pieces {
            let max = piece.iter().fold(Vec3::MIN, |m, v| m.max(*v));
            let min = piece.iter().fold(Vec3::MAX, |m, v| m.min(*v));
            assert_eq!(max - min, Vec3::new(64.0, 64.0, 0.0));
        }
        pieces.clear();
        cut_water_polygon(&square(70.0), &mut pieces);
        assert_eq!(pieces, [square(70.0)], "six units are too few for a piece");
        pieces.clear();
        cut_water_polygon(&square(1e30), &mut pieces);
        assert_eq!(pieces.len(), 1, "damage is not cut");
    }

    #[test]
    fn water_textures_are_named_like_in_retail() {
        for name in ["!waterblue", "water", "WATERfall", "laser1"] {
            assert!(is_water_texture(name), "{name}");
        }
        for name in ["*lava", "wall", "", "wat", "{water"] {
            assert!(!is_water_texture(name), "{name}");
        }
    }

    #[test]
    fn water_is_opaque_and_brush_water_shows_its_top_twice() {
        // Model 0 has a level face at 0. Model 1 has its bottom at 0, a side and its top at 8.
        let model = |first_face, num_faces| BspModel {
            mins: Vec3::ZERO,
            maxs: Vec3::new(16.0, 16.0, 8.0),
            origin: Vec3::ZERO,
            head_nodes: [0; 4],
            vis_leafs: 0,
            first_face,
            num_faces,
        };
        let face = |plane, first_edge| Face {
            plane,
            plane_side: 0,
            first_edge,
            num_edges: 3,
            texinfo: 0,
            styles: [255; 4],
            lightmap_offset: -1,
        };
        let plane = |normal, dist, plane_type| Plane {
            normal,
            dist,
            plane_type,
        };
        let build = |mode: &str| {
            let entities = vec![
                Entity {
                    properties: vec![("classname".to_string(), "worldspawn".to_string())],
                },
                Entity {
                    properties: vec![
                        ("classname".to_string(), "func_water".to_string()),
                        ("model".to_string(), "*1".to_string()),
                        ("rendermode".to_string(), mode.to_string()),
                        ("renderamt".to_string(), "120".to_string()),
                    ],
                },
            ];
            let (_, v, i, b) = build_render_geometry(
                &entities,
                &[
                    plane(Vec3::Z, 0.0, 2),
                    plane(Vec3::X, 0.0, 0),
                    plane(Vec3::Z, 8.0, 2),
                ],
                &[
                    Vec3::ZERO,
                    Vec3::new(0.0, 16.0, 0.0),
                    Vec3::new(16.0, 0.0, 0.0),
                    Vec3::new(0.0, 0.0, 8.0),
                    Vec3::new(0.0, 16.0, 8.0),
                    Vec3::new(16.0, 0.0, 8.0),
                ],
                &[TexInfo {
                    s_vec: Vec3::X,
                    s_shift: 7.0,
                    t_vec: Vec3::Y,
                    t_shift: 0.0,
                    miptex: 0,
                    flags: 0,
                }],
                &[face(0, 0), face(0, 0), face(1, 0), face(2, 3)],
                &[],
                &[[0u16, 0], [0, 1], [1, 2], [2, 0], [3, 4], [4, 5], [5, 3]],
                &[1, 2, 3, 4, 5, 6],
                &[model(0, 1), model(1, 3)],
                &[DecodedTexture {
                    name: "!blue".to_string(),
                    width: 128,
                    height: 128,
                    rgba: vec![255; 128 * 128 * 4],
                    alpha_test: false,
                }],
            );
            (v, i, b)
        };
        let (v, i, b) = build("0");
        assert!(b.iter().all(|b| b.render_mode == RenderMode::Normal));
        assert!(v.iter().all(|v| v.alpha == 1.0));
        let world: Vec<_> = b.iter().filter(|b| b.model_index == 0).collect();
        assert_eq!(world.iter().map(|b| b.index_count).sum::<u32>(), 3);
        let water: Vec<_> = b.iter().filter(|b| b.model_index == 1).collect();
        assert_eq!(water.iter().map(|b| b.index_count).sum::<u32>(), 6);
        for b in &water {
            let first = b.first_index as usize;
            let corners = &i[first..first + b.index_count as usize];
            for &k in corners {
                let v = &v[k as usize];
                assert_eq!(v.position[2], 8.0);
                assert_eq!(v.uv, [v.position[0] / 64.0, v.position[1] / 64.0]);
            }
            // The triangles of the two sides turn the other way round and are marked.
            let sides = corners.as_chunks::<3>().0.iter().map(|t| {
                let [a, b, c] = t.map(|k| &v[k as usize]);
                let at = |v: &BspVertex| Vec3::from(v.position);
                let up = (at(b) - at(a)).cross(at(c) - at(a)).z > 0.0;
                (up, a.flags & SURF_FLAG_WATER_BACK != 0)
            });
            let sides: Vec<_> = sides.collect();
            assert!(sides.contains(&(true, false)) && sides.contains(&(false, true)));
            assert_eq!(sides.len(), 2);
        }
        let (v, _, b) = build("2");
        let water = b.iter().find(|b| b.model_index == 1).unwrap();
        assert_eq!(water.render_mode, RenderMode::Transparent);
        assert!(v.iter().any(|v| (v.alpha - 120.0 / 255.0).abs() < 1e-6));
    }

    #[test]
    fn gap_127_dynamic_brush_classes_are_not_baked_at_spawn_origin() {
        let (verts, batches, _) = gap_127_fixture(&[
            ("func_door_rotating", "700 0 0"),
            ("func_pushable", "900 0 0"),
            ("func_train", "1100 0 0"),
            ("func_wall", "500 0 0"),
            ("func_friction", "300 0 0"),
        ]);
        // GAP-135: every brush entity (func_wall included) gets its own batches, un-offset (the
        // entity transform adds the origin); func_friction is a volume and is never drawn.
        for model in 1..=4usize {
            assert!(
                batches.iter().any(|b| b.model_index == model),
                "model {model} must be a separate dynamic batch"
            );
        }
        assert!(
            !batches.iter().any(|b| b.model_index == 5),
            "func_friction is never drawn"
        );
        let xs: Vec<f32> = verts.iter().map(|v| v.position[0]).collect();
        // World face + four brush entity faces, all at raw coordinates (max x 16).
        assert!(xs.iter().all(|x| *x <= 16.0), "origin key baked in: {xs:?}");
        assert_eq!(
            xs.len(),
            3 * 5,
            "world + 4 brush entities, no func_friction"
        );
    }

    #[test]
    fn places_for_light_stay_when_the_page_grows() {
        let mut small = ShelfPacker::for_light(3).with_pixels();
        let mut places = std::collections::HashSet::new();
        // Twice as many as one page takes.
        for _ in 0..2 * (LIGHTMAP_ATLAS_SIZE / 19).pow(2) {
            assert!(places.insert(small.pack_rgb(17, 17, &[7; 17 * 17 * 3]).expect("room")));
        }
        assert_eq!((small.width, small.height), (2048, 4096));
        assert_eq!(small.rgba.len(), small.pixel_bytes());
        let lit = small.rgba.as_chunks::<4>().0.iter().filter(|px| px[0] == 7);
        assert_eq!(lit.count(), places.len() * 19 * 19);

        let mut most = ShelfPacker::for_light(usize::MAX);
        let count = std::iter::from_fn(|| most.alloc_rect(254, 254)).count();
        assert_eq!((count, most.width, most.height), (1024, 8192, 8192));
    }

    #[test]
    fn a_smaller_picture_is_the_mean_of_the_larger_one() {
        let mut atlas = LightmapAtlas {
            width: 4,
            height: 2,
            rgba: vec![100; 4 * 2 * 4],
            packed_faces: 3,
        };
        atlas.rgba[0] = 140;
        let small = atlas.shrunk(2);
        assert_eq!((small.width, small.height, small.packed_faces), (2, 1, 3));
        assert_eq!(small.rgba, [110, 100, 100, 100, 100, 100, 100, 100]);
    }

    #[test]
    fn rebuild_for_styles_updates_only_dirty_rects_and_weights_pages() {
        let mut packer = ShelfPacker::new(64, 64).with_pixels();
        let (ox, oy) = packer.alloc_rect(2, 2).unwrap();
        let mut atlas = LightmapAtlas {
            width: 64,
            height: 64,
            rgba: packer.rgba,
            packed_faces: 1,
        };
        let lighting = vec![
            100, 50, 25, 100, 50, 25, 100, 50, 25, 100, 50, 25, // style 0
            20, 40, 60, 20, 40, 60, 20, 40, 60, 20, 40, 60, // style 1
        ];
        let rects = vec![FaceLightmapInfo {
            face_index: 0,
            atlas_x: ox + 1,
            atlas_y: oy + 1,
            width: 2,
            height: 2,
            styles: [0, 1, 255, 255],
            num_styles: 2,
            lightmap_offset: 0,
        }];
        let mut prev = [1.0f32; 64];
        let curr_same = [1.0f32; 64];
        assert!(
            atlas
                .rebuild_for_styles(&lighting, &rects, &curr_same, &prev)
                .is_empty()
        );

        let mut curr = [1.0f32; 64];
        curr[1] = 2.0;
        let dirty = atlas.rebuild_for_styles(&lighting, &rects, &curr, &prev);
        assert_eq!(dirty, vec![(ox, oy, 4, 4)]);
        let tables = GammaTables::default();
        let expected = build_lightmap_pixel(
            [
                100 * lightstyle_f32_to_scale(1.0) + 20 * lightstyle_f32_to_scale(2.0),
                50 * lightstyle_f32_to_scale(1.0) + 40 * lightstyle_f32_to_scale(2.0),
                25 * lightstyle_f32_to_scale(1.0) + 60 * lightstyle_f32_to_scale(2.0),
            ],
            tables.lightscale(false),
            &tables,
        );
        let px = (((oy + 1) * 64 + (ox + 1)) * 4) as usize;
        assert_eq!(&atlas.rgba[px..px + 4], &expected);
        prev[1] = 2.0;
        assert!(
            atlas
                .rebuild_for_styles(&lighting, &rects, &curr, &prev)
                .is_empty()
        );
    }

    #[test]
    fn de_dust2_rock_faces_and_no_checkerboard() {
        let Some(gamedir) = std::env::var_os("CS16_GAMEDIR") else {
            return;
        };
        let Ok(vfs) = cs_vfs::Vfs::open(&gamedir, cs_vfs::VfsConfig::default()) else {
            return;
        };
        let Ok(map) = BspMap::load(&vfs, "de_dust2") else {
            return;
        };
        for tex in &map.textures {
            assert!(
                !(tex.width == 16 && tex.height == 16 && tex.rgba.starts_with(&[255, 0, 255, 255])),
                "fallback checkerboard detected on texture {}",
                tex.name
            );
        }
        let rects = map.build_face_lightmap_rects();
        for fidx in [1314usize, 1315usize] {
            assert!(
                rects.iter().any(|r| r.face_index == fidx),
                "expected valid lightmap rect for de_dust2 face {fidx}"
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn steam_bsp_vfs() -> Option<cs_vfs::Vfs> {
        if let Some(gamedir) = std::env::var_os("CS16_GAMEDIR")
            && let Ok(vfs) = cs_vfs::Vfs::open(&gamedir, cs_vfs::VfsConfig::default())
        {
            return Some(vfs);
        }
        let root = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if root.join("cstrike").is_dir() {
            cs_vfs::Vfs::discover(Some(root), cs_vfs::VfsConfig::default()).ok()
        } else {
            None
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_de_dust2_dlight_dirty_faces_under_40_and_decal_bvh_under_50us() {
        let Some(vfs) = steam_bsp_vfs() else {
            return;
        };
        let Ok(mut map) = BspMap::load(&vfs, "de_dust2") else {
            return;
        };
        let dlight_infos = map.build_face_dlight_infos();
        assert!(
            dlight_infos.len() > 1000,
            "expected >1000 lightmapped faces on de_dust2, got {}",
            dlight_infos.len()
        );
        for info in dlight_infos.iter() {
            assert!(info.bounds_min.is_finite() && info.bounds_max.is_finite());
            assert!(
                info.bounds_min.x <= info.bounds_max.x + 1e-3
                    && info.bounds_min.y <= info.bounds_max.y + 1e-3
                    && info.bounds_min.z <= info.bounds_max.z + 1e-3
            );
        }

        // Pick a real spawn point on de_dust2 and fire a 180u gunshot muzzleflash dlight.
        let spawn = map
            .entities
            .iter()
            .find(|e| {
                e.get("classname")
                    .is_some_and(|c| c == "info_player_start" || c == "info_player_deathmatch")
            })
            .and_then(|e| e.get_vec3("origin"))
            .unwrap_or(Vec3::new(0.0, 0.0, 32.0));
        let dlight = BspDlight {
            origin: spawn + Vec3::new(0.0, 0.0, 32.0),
            radius: 180.0,
            minlight: 0.0,
            color: [255, 200, 110],
            lingering: false,
        };
        let styles = [1.0f32; 64];
        let mut prev_faces = Vec::new();
        let tables = GammaTables::default();
        let dirty = map.lightmap_atlas.rebuild_with_dlights(
            &map.lighting,
            &dlight_infos,
            &styles,
            &styles,
            std::slice::from_ref(&dlight),
            &mut prev_faces,
            &tables,
            false,
            false,
        );
        let packed_bytes: usize = dirty.iter().map(|&(_, _, w, h)| (w * h * 4) as usize).sum();
        // A light also reaches the faces that look away from it, as in the retail game.
        assert!(
            !dirty.is_empty() && dirty.len() < 40,
            "180u gunshot dlight on de_dust2 should mark 1..39 local faces dirty, got {}",
            dirty.len()
        );
        assert!(
            packed_bytes < 16384,
            "180u gunshot dlight tight upload must be < 16 KiB, got {packed_bytes} bytes ({} faces)",
            dirty.len()
        );

        // The walk for a decal must take < 0.05 ms.
        let hull = map.models[0].head_nodes[0];
        let floor = (0..100)
            .map(|down| spawn - Vec3::new(0.0, 0.0, down as f32))
            .find(|&p| !map.decal_faces(hull, p, 1.0).is_empty())
            .expect("a floor under the spawn");
        let warm = map.decal_faces(hull, floor, 32.0);
        assert!(
            !warm.is_empty(),
            "expected floor/wall decal faces near spawn"
        );

        let iters = 200u32;
        let t0 = std::time::Instant::now();
        let mut total_hits = 0usize;
        for i in 0..iters {
            let offset = Vec3::new(((i % 7) as f32 - 3.0) * 8.0, 0.0, 0.0);
            total_hits += map.decal_faces(hull, floor + offset, 24.0).len();
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let avg_ms = elapsed_ms / f64::from(iters);
        assert!(total_hits > 0);
        assert!(
            avg_ms < 0.05,
            "de_dust2 decal_faces average {avg_ms:.4} ms exceeded 0.05 ms budget"
        );
    }

    // ---- GAP-135 / GAP-136 synthetic fixture -------------------------------------------------

    fn flat_texture(name: &str) -> DecodedTexture {
        DecodedTexture {
            name: name.to_string(),
            width: 16,
            height: 16,
            rgba: vec![255; 16 * 16 * 4],
            alpha_test: false,
        }
    }

    /// World model 0 = a wall quad and a `sky` roof quad; models 1..3 are one quad each. Quad `k`
    /// is the 64-unit square at x in `[k*200, k*200+64]` so every quad is identifiable by x.
    fn brush_fixture(entities: &str) -> BspMap {
        let mut vertices_raw = Vec::new();
        let mut edges = Vec::new();
        let mut surf_edges = Vec::new();
        let mut faces = Vec::new();
        for k in 0..5u16 {
            let x = f32::from(k) * 200.0;
            let base = vertices_raw.len();
            vertices_raw.extend([
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x + 64.0, 0.0, 0.0),
                Vec3::new(x + 64.0, 64.0, 0.0),
                Vec3::new(x, 64.0, 0.0),
            ]);
            let first_edge = surf_edges.len() as i32;
            for i in 0..4usize {
                surf_edges.push(edges.len() as i32);
                edges.push([(base + i) as u16, (base + (i + 1) % 4) as u16]);
            }
            faces.push(Face {
                plane: 0,
                plane_side: 0,
                first_edge,
                num_edges: 4,
                // quad 1 is the sky roof, every other quad is a plain wall
                texinfo: u16::from(k == 1),
                styles: [255; 4],
                lightmap_offset: -1,
            });
        }
        let model = |first_face: i32, num_faces: i32| BspModel {
            mins: Vec3::ZERO,
            maxs: Vec3::splat(64.0),
            origin: Vec3::ZERO,
            head_nodes: [0; 4],
            vis_leafs: 0,
            first_face,
            num_faces,
        };
        let texinfo = |miptex| TexInfo {
            s_vec: Vec3::X,
            s_shift: 0.0,
            t_vec: Vec3::Y,
            t_shift: 0.0,
            miptex,
            flags: 0,
        };
        BspMap {
            name: "fixture".into(),
            skyname: "desert".into(),
            entities: parse_entities(entities),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: vec![Plane {
                normal: Vec3::Z,
                dist: 0.0,
                plane_type: 2,
            }],
            vertices_raw,
            visibility: Vec::new(),
            nodes: Vec::new(),
            texinfos: vec![texinfo(0), texinfo(1)],
            faces,
            lighting: Vec::new(),
            clipnodes: Vec::new(),
            leafs: Vec::new(),
            mark_surfaces: Vec::new(),
            edges,
            surf_edges,
            models: vec![model(0, 2), model(2, 1), model(3, 1), model(4, 1)],
            textures: vec![flat_texture("wall"), flat_texture("sky")],
            lightmap_atlas: LightmapAtlas {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        }
    }

    /// The floor of a room at z 0 with a solid leaf below, and a wall at x 100 between leaf 1
    /// (in front) and leaf 2.
    #[test]
    fn a_box_is_in_the_pvs_when_it_reaches_a_leaf_that_shows() {
        let mut map = brush_fixture("");
        map.planes.push(Plane {
            normal: Vec3::X,
            dist: 100.0,
            plane_type: 0,
        });
        let node = |plane, children| Node {
            plane,
            children,
            mins: [0; 3],
            maxs: [0; 3],
            first_face: 0,
            num_faces: 0,
        };
        map.nodes = vec![node(0, [1, -1]), node(1, [-2, -3])];
        let seen = |visible: [bool; 2], at: Vec3, half: f32| {
            map.box_in_pvs(&visible, at - Vec3::splat(half), at + Vec3::splat(half))
        };
        let (front, back) = (Vec3::new(110.0, 0.0, 50.0), Vec3::new(90.0, 0.0, 50.0));
        assert!(seen([true, false], front, 5.0) && !seen([false, true], front, 5.0));
        assert!(seen([false, true], back, 5.0) && !seen([true, false], back, 5.0));
        assert!(
            seen([true, false], back, 11.0),
            "it reaches through the wall"
        );
        assert!(!seen([true, false], back, 10.0), "it only touches the wall");
        assert!(
            !seen([true, true], Vec3::new(0.0, 0.0, -50.0), 5.0),
            "solid"
        );
        assert!(!seen([false, false], front, 500.0));

        // A map that leads back to itself comes to an end.
        map.nodes = vec![node(0, [0, 0])];
        assert!(!map.box_in_pvs(&[true, true], Vec3::splat(-1.0), Vec3::splat(1.0)));
    }

    /// Quad 0 of the fixture with a 5x5 lightmap, below a node tree of two planes.
    fn lit_quad() -> BspMap {
        let mut map = brush_fixture("");
        map.lighting = vec![10; 5 * 5 * 3];
        map.faces[0].styles = [0, 255, 255, 255];
        map.faces[0].lightmap_offset = 0;
        map.planes.push(Plane {
            normal: Vec3::X,
            dist: 100.0,
            plane_type: 0,
        });
        let node = |plane, children, first_face, num_faces| Node {
            plane,
            children,
            mins: [0; 3],
            maxs: [0; 3],
            first_face,
            num_faces,
        };
        // The wall lies behind x = 100.
        map.nodes = vec![node(1, [-1, 1], 0, 0), node(0, [-1, -1], 0, 2)];
        map
    }

    fn light_quad(map: &mut BspMap, light: &BspDlight) -> usize {
        light_quad_at(map, light, Vec3::ZERO)
    }

    fn light_quad_at(map: &mut BspMap, light: &BspDlight, origin: Vec3) -> usize {
        light_quad_by(map, std::slice::from_ref(light), origin)
    }

    fn light_quad_by(map: &mut BspMap, lights: &[BspDlight], origin: Vec3) -> usize {
        let mut faces = map.build_face_dlight_infos();
        assert_eq!(faces.len(), 1);
        faces.place_model(0, origin);
        let styles = [1.0; 64];
        map.lightmap_atlas = LightmapAtlas {
            width: LIGHTMAP_ATLAS_SIZE,
            height: LIGHTMAP_ATLAS_SIZE,
            rgba: vec![0; (LIGHTMAP_ATLAS_SIZE * LIGHTMAP_ATLAS_SIZE * 4) as usize],
            packed_faces: 1,
        };
        map.lightmap_atlas
            .rebuild_with_dlights(
                &map.lighting,
                &faces,
                &styles,
                &styles,
                lights,
                &mut Vec::new(),
                &GammaTables::default(),
                false,
                false,
            )
            .len()
    }

    #[test]
    fn a_face_outline_has_the_ring_the_side_and_the_place_on_the_texture() {
        let mut map = lit_quad();
        let faces = map.face_outlines(0);
        let face = &faces[0];
        assert_eq!(face.face_index, 0);
        assert!(!face.water);
        assert_eq!(face.loops.len(), 1);
        assert_eq!(face.loops[0].len(), map.faces[0].num_edges as usize);
        for p in &face.loops[0] {
            assert!((p.dot(face.normal) - face.dist).abs() < 1e-3);
        }
        let last = *face.loops[0].last().expect("corner");
        let info = &map.texinfos[map.faces[0].texinfo as usize];
        let wide = map.textures[face.texture].width as f32;
        let s = (last.dot(info.s_vec) + info.s_shift) / wide;
        assert_eq!(face.last_uv[0], s);
        assert!(map.face_outlines(99).is_empty());
        // The original cuts water into pieces of 64 units.
        let texture = face.texture;
        map.textures[texture].name = "!water".into();
        let water = map.face_outlines(0);
        assert!(water[0].water);
        assert_eq!(water[0].last_uv[0], {
            let last = *water[0]
                .loops
                .last()
                .expect("piece")
                .last()
                .expect("corner");
            let info = &map.texinfos[map.faces[0].texinfo as usize];
            (last.dot(info.s_vec) + info.s_shift) / 64.0
        });
    }

    /// hw.dll 0x10241b10 and 0x102473a0 take the distance to the plane without its sign.
    #[test]
    fn a_light_reaches_a_face_from_both_sides_of_its_plane() {
        let light = |z: f32| BspDlight {
            origin: Vec3::new(32.0, 32.0, z),
            radius: 100.0,
            minlight: 0.0,
            color: [255; 3],
            lingering: false,
        };
        let mut map = lit_quad();
        assert_eq!(light_quad(&mut map, &light(40.0)), 1);
        let front = map.lightmap_atlas.rgba.clone();
        assert_eq!(light_quad(&mut map, &light(-40.0)), 1);
        assert!(front == map.lightmap_atlas.rgba, "same light on both sides");
        assert_eq!(light_quad(&mut map, &light(100.5)), 0);
        assert_eq!(light_quad(&mut map, &light(-100.5)), 0);
    }

    #[test]
    fn a_face_is_built_again_only_when_its_light_changes() {
        let mut map = lit_quad();
        let faces = map.build_face_dlight_infos();
        map.lightmap_atlas = LightmapAtlas {
            width: LIGHTMAP_ATLAS_SIZE,
            height: LIGHTMAP_ATLAS_SIZE,
            rgba: vec![0; (LIGHTMAP_ATLAS_SIZE * LIGHTMAP_ATLAS_SIZE * 4) as usize],
            packed_faces: 1,
        };
        let light = BspDlight {
            origin: Vec3::new(32.0, 32.0, 40.0),
            radius: 100.0,
            minlight: 0.0,
            color: [255; 3],
            lingering: false,
        };
        let steady = [1.0f32; 64];
        let mut dimmed = steady;
        dimmed[0] = 0.5;
        let (mut lit, tables) = (Vec::new(), GammaTables::default());
        let (atlas, lighting) = (&mut map.lightmap_atlas, &map.lighting);
        let mut built = |styles: &[f32; 64], before: &[f32; 64], lights: &[BspDlight], all| {
            let dirty = atlas.rebuild_with_dlights(
                lighting, &faces, styles, before, lights, &mut lit, &tables, false, all,
            );
            (dirty.len(), atlas.rgba.clone())
        };
        let (n, plain) = built(&steady, &steady, &[], true);
        assert_eq!(n, 1, "everything was asked for");
        assert_eq!(built(&steady, &steady, &[], false).0, 0, "nothing changed");
        let (n, bright) = built(&steady, &steady, &[light], false);
        assert!(n == 1 && bright != plain, "a light came");
        let (n, after) = built(&steady, &steady, &[], false);
        assert!(n == 1 && after == plain, "it went out");
        assert_eq!(built(&steady, &steady, &[], false).0, 0);
        let (n, dark) = built(&dimmed, &steady, &[], false);
        assert!(n == 1 && dark != plain, "the style of the face changed");
    }

    /// hw.dll 0x10247b50: a light whose time is over counts once more, but only where another
    /// light falls.
    #[test]
    fn a_lingering_light_needs_another_one_on_the_face() {
        let light = |z: f32, lingering: bool| BspDlight {
            origin: Vec3::new(32.0, 32.0, z),
            radius: 100.0,
            minlight: 0.0,
            color: [100; 3],
            lingering,
        };
        let mut map = lit_quad();
        let mut lit = |lights: &[BspDlight]| {
            let faces = light_quad_by(&mut map, lights, Vec3::ZERO);
            (faces, map.lightmap_atlas.rgba.clone())
        };
        let (both, one) = (lit(&[light(40.0, false); 2]), lit(&[light(40.0, false)]));
        assert!(both.1 != one.1);
        assert!(lit(&[light(40.0, false), light(40.0, true)]) == both);
        assert_eq!(lit(&[light(40.0, true)]).0, 0);
        assert_eq!(lit(&[light(500.0, false), light(40.0, true)]).0, 0);
    }

    /// hw.dll 0x10249960 and 0x102473a0 subtract the origin the entity has in this frame.
    #[test]
    fn a_light_falls_on_a_moved_brush_model_where_it_is_now() {
        let light = |z: f32| BspDlight {
            origin: Vec3::new(32.0, 32.0, z),
            radius: 100.0,
            minlight: 0.0,
            color: [255; 3],
            lingering: false,
        };
        let mut map = lit_quad();
        assert_eq!(light_quad(&mut map, &light(40.0)), 1);
        let at_rest = map.lightmap_atlas.rgba.clone();
        let down = Vec3::new(0.0, 0.0, -160.0);
        assert_eq!(light_quad_at(&mut map, &light(40.0), down), 0);
        assert_eq!(light_quad_at(&mut map, &light(-120.0), down), 1);
        assert!(at_rest == map.lightmap_atlas.rgba, "same light on it there");
    }

    #[test]
    fn a_light_stops_at_the_node_planes() {
        // A texture stretched to 1/4: along the face the light counts 4 times nearer.
        let mut map = lit_quad();
        map.texinfos[0].s_vec = Vec3::X * 0.25;
        map.lighting = vec![10; 5 * 5 * 3];
        let light = |x: f32| BspDlight {
            origin: Vec3::new(x, 32.0, 1.0),
            radius: 50.0,
            minlight: 0.0,
            color: [255; 3],
            lingering: false,
        };
        // 86 units from the edge of the face, but only 21 luxel units, and 50 behind x = 100.
        assert_eq!(light_quad(&mut map, &light(150.0)), 1);
        // One unit further the node plane keeps it on the other side.
        assert_eq!(light_quad(&mut map, &light(151.0)), 0);
    }

    #[test]
    fn a_light_adds_the_retail_amount_to_a_luxel() {
        let mut face = lit_quad().build_face_dlight_infos()[0];
        face.model_origin = Vec3::new(0.0, 0.0, 5.0);
        let light = BspDlight {
            origin: Vec3::new(40.0, 10.0, -25.0),
            radius: 100.0,
            minlight: 0.0,
            color: [255, 20, 1],
            lingering: false,
        };
        let mut sums = vec![0; 5 * 5 * 3];
        add_dynamic_lights(&face, &[light], 1, 5, &mut sums);
        // Luxel (1, 2): 30 from the plane, |40 - 16| = 24 and |10 - 32| = 22 give 24 + 11 = 35.
        let add = (100 - 30 - 35) * 256;
        assert_eq!(
            sums[(2 * 5 + 1) * 3..][..3],
            [add * 255 / 256, add * 20 / 256, add / 256]
        );
        let mut dark = vec![0; 5 * 5 * 3];
        add_dynamic_lights(&face, &[light], 0, 5, &mut dark);
        assert!(
            dark.iter().all(|&v| v == 0),
            "the light did not mark the face"
        );
    }

    const BRUSH_ENTS: &str = r#"
{ "classname" "worldspawn" }
{ "classname" "func_wall" "model" "*1" "origin" "100 0 0" }
{ "classname" "func_wall" "model" "*2" "rendermode" "2" "renderamt" "0" }
{ "classname" "func_illusionary" "model" "*3" "rendermode" "5" "renderamt" "128" }
"#;

    fn batch_x_range(batch: &RenderBatch, verts: &[BspVertex], indices: &[u32]) -> (f32, f32) {
        let ix =
            &indices[batch.first_index as usize..(batch.first_index + batch.index_count) as usize];
        let xs: Vec<f32> = ix.iter().map(|&i| verts[i as usize].position[0]).collect();
        (
            xs.iter().copied().fold(f32::INFINITY, f32::min),
            xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        )
    }

    /// A lit floor quad (z = 0, x and y in 0..64) under a sky quad at z = 256.
    fn lit_floor_under_sky(luxel: impl Fn(usize, usize) -> [u8; 3]) -> BspMap {
        let mut map = brush_fixture(BRUSH_ENTS);
        // The sky quad of the fixture spans x 200..264.
        map.texinfos[1].flags = 1;
        map.planes.push(Plane {
            normal: Vec3::Z,
            dist: 256.0,
            plane_type: 2,
        });
        for v in &mut map.vertices_raw[4..8] {
            *v += Vec3::new(-200.0, 0.0, 256.0);
        }
        map.faces[1].plane = 1;
        map.faces[0].lightmap_offset = 0;
        map.faces[0].styles = [0, 255, 255, 255];
        map.lighting = (0..25).flat_map(|i| luxel(i % 5, i / 5)).collect();
        let node = |plane, children, first_face| Node {
            plane,
            children,
            mins: [0; 3],
            maxs: [0; 3],
            first_face,
            num_faces: 1,
        };
        map.nodes = vec![node(1, [-1, 1], 1), node(0, [-1, -1], 0)];
        map.models[0].head_nodes[0] = 0;
        map
    }

    #[test]
    fn entity_light_is_the_sun_or_the_floor() {
        let map = lit_floor_under_sky(|_, _| [100, 50, 25]);
        let styles = [1.0f32; 64];
        let (sun, down) = (Vec3::new(0.6, 0.0, -0.8), Vec3::NEG_Z);
        let origin = Vec3::new(32.0, 32.0, 36.0);
        let at = |map: &BspMap, sky_vec, color| {
            map.entity_light(&map.face_rects(), origin, false, sky_vec, color, &styles)
        };
        let lit = at(&map, down, Some([200.7, 180.0, 90.0]));
        assert_eq!(lit.color * 255.0, Vec3::new(200.0, 180.0, 90.0));
        assert_eq!(lit.dir, down);
        // Against this sun the line leaves the sky quad: the floor lights the model.
        // Style 0 is 264 / 256.
        let floor = Vec3::new(103.0, 51.0, 25.0) / 255.0;
        assert_eq!(
            at(&map, sun, Some([200.0; 3])),
            EntityLight {
                color: floor,
                dir: down
            }
        );
        // Without a sun colour, and with a roof instead of the sky.
        assert_eq!(at(&map, down, None).color, floor);
        let mut roof = map.clone();
        roof.faces[1].texinfo = 0;
        assert_eq!(at(&roof, down, Some([200.0; 3])).color, floor);
    }

    #[test]
    fn the_light_level_is_the_mean_of_the_floors_colours() {
        let map = lit_floor_under_sky(|_, _| [100, 50, 25]);
        let styles = [1.0f32; 64];
        // Style 0 is 264 / 256: 103, 51 and 25.
        let level = |z| map.light_level(&map.face_rects(), Vec3::new(32.0, 32.0, z), &styles);
        assert_eq!(level(36.0), (103 + 51 + 25) / 3);
        // Nothing below, and a map without light.
        assert_eq!(level(-36.0), 0);
        let mut unlit = map.clone();
        unlit.lighting.clear();
        assert_eq!(
            unlit.light_level(&unlit.face_rects(), Vec3::new(32.0, 32.0, 36.0), &styles),
            255
        );
    }

    #[test]
    fn entity_light_leans_away_from_the_brighter_side() {
        // Brighter towards +x: 0, 40, 80, 120, 160.
        let map = lit_floor_under_sky(|x, _| [x as u8 * 40; 3]);
        let light = map.entity_light(
            &map.face_rects(),
            Vec3::new(40.0, 32.0, 36.0),
            false,
            Vec3::NEG_Z,
            None,
            &[1.0f32; 64],
        );
        // The luxel is cut off, not rounded: 40 / 16 = 2.
        assert_eq!((light.color * 255.0).round(), Vec3::splat(82.0));
        // Samples at x = 24 (luxel 1) and x = 56 (luxel 3), times 264 / 256.
        let side = 2.0 * 3.0 * (41.0 - 123.0) / 768.0;
        let want = Vec3::new(side, 0.0, -1.0).normalize();
        assert!((light.dir - want).length() < 1e-5, "{:?}", light.dir);
    }

    #[test]
    fn gap_135_every_brush_entity_owns_its_batches_and_origin_is_not_baked() {
        let map = brush_fixture(BRUSH_ENTS);
        let (_, verts, indices, batches) = build_render_geometry(
            &map.entities,
            &map.planes,
            &map.vertices_raw,
            &map.texinfos,
            &map.faces,
            &map.lighting,
            &map.edges,
            &map.surf_edges,
            &map.models,
            &map.textures,
        );
        let mut by_model: std::collections::BTreeMap<usize, Vec<&RenderBatch>> = Default::default();
        for b in &batches {
            by_model.entry(b.model_index).or_default().push(b);
        }
        assert_eq!(
            by_model.keys().copied().collect::<Vec<_>>(),
            vec![0, 1, 2, 3],
            "func_wall, the renderamt-0 func_wall and func_illusionary each need their own \
             model batches (model 0 must stay world only)"
        );
        // Model 0 holds only the wall quad at x in [0, 64]: nothing of the brush entities was
        // baked into it (the sky face is not a world batch either).
        for b in &by_model[&0] {
            let (lo, hi) = batch_x_range(b, &verts, &indices);
            assert!(
                lo >= 0.0 && hi <= 64.0,
                "world batch leaked brush geometry: {lo}..{hi}"
            );
        }
        // Model 1's key `origin 100 0 0` is applied by the entity matrix only: the vertices stay
        // at the compiled position (quad 2 spans x 400..464) instead of being shifted by 100.
        let (lo, hi) = batch_x_range(by_model[&1][0], &verts, &indices);
        assert_eq!((lo, hi), (400.0, 464.0), "origin key must not be baked in");
        // renderamt 0 submodels stay so env_render can reveal them later (quad 3 at x 600).
        let (lo, _) = batch_x_range(by_model[&2][0], &verts, &indices);
        assert_eq!(lo, 600.0);
        assert_eq!(by_model[&2][0].render_mode, RenderMode::Transparent);
        // Additive func_illusionary keeps its mode.
        assert_eq!(by_model[&3][0].render_mode, RenderMode::Additive);
    }

    #[test]
    fn decals_take_the_faces_of_the_model_that_was_hit() {
        let mut map = brush_fixture(BRUSH_ENTS);
        // One node per model; quad k spans x in [k*200, k*200+64] at z = 0.
        for (k, model) in map.models.iter_mut().enumerate() {
            model.head_nodes[0] = k as i32;
            map.nodes.push(Node {
                plane: 0,
                children: [-1, -1],
                mins: [0; 3],
                maxs: [0; 3],
                first_face: model.first_face as u16,
                num_faces: model.num_faces as u16,
            });
        }
        let faces = |model: i32, height: f32, reach: f32| {
            map.decal_faces(model, Vec3::new(32.0, 32.0, height), reach)
        };
        assert_eq!(faces(0, 2.0, 8.0), [0], "quad 1 is sky");
        assert_eq!(faces(1, 2.0, 8.0), [2]);
        assert_eq!(faces(1, -3.9, 8.0), [2]);
        // Not from 4 units on, however large the decal is.
        assert!(faces(1, 4.0, 48.0).is_empty());
        assert!(faces(1, 9.0, 8.0).is_empty());

        let shape = map.face_shape(2).expect("quad 2");
        assert_eq!(shape.normal, Vec3::Z);
        assert_eq!(shape.texture_mins, [400.0, 0.0]);
        assert_eq!(shape.extents, [64.0, 64.0]);
        assert_eq!(shape.verts[1], (Vec3::new(464.0, 0.0, 0.0), [464.0, 0.0]));
    }

    #[test]
    fn gap_135_world_face_meshes_cover_model_zero_only() {
        let map = brush_fixture(BRUSH_ENTS);
        let (verts, _idx, spans) = map.build_world_face_meshes();
        assert!(spans[0].is_some(), "world wall face is in the PVS mesh");
        assert!(
            spans[2..].iter().all(Option::is_none),
            "brush entity faces must never be part of the PVS world mesh"
        );
        assert!(verts.iter().all(|v| v.position[0] <= 64.0));
    }

    #[test]
    fn sky_faces_are_listed_on_their_own_and_leave_the_world_mesh() {
        let map = brush_fixture(BRUSH_ENTS);
        let sky = map.sky_face_polygons();
        let [(1, corners)] = sky.as_slice() else {
            panic!("one quad of sky, face 1: {sky:?}");
        };
        assert_eq!(corners.len(), 4);
        assert!(corners.iter().all(|p| (200.0..=264.0).contains(&p.x)));
        let (_, _, spans) = map.build_world_face_meshes();
        assert!(spans[1].is_none());
        let mut no_sky = brush_fixture(BRUSH_ENTS);
        no_sky.faces[1].texinfo = 0;
        assert!(no_sky.sky_face_polygons().is_empty());
    }

    #[test]
    fn gap_300_untrusted_lump_textures_caps_nummiptex_and_avoids_oom_amplification() {
        let vfs = Vfs::from_memory([]);

        // 1. Truncated offset table claiming 1,000,000 textures in only 8 bytes (would allocate
        //    ~16 GiB of 64x64 checkerboards without bounding count to `(len - 4) / 4`).
        let mut truncated = Vec::new();
        truncated.extend_from_slice(&1_000_000u32.to_le_bytes());
        truncated.extend_from_slice(&(-1i32).to_le_bytes());
        let textures =
            parse_and_resolve_textures(&truncated, &[], &vfs, &mut HashMap::new(), false);
        assert_eq!(textures.len(), 1);
        assert_eq!((textures[0].width, textures[0].height), (2, 2));
        assert_eq!(textures[0].rgba.len(), 16);

        // 2. Negative `nummiptex` (e.g. `0xFFFF_FFFF` as `i32::MIN` / `-1`) returns empty.
        let neg = (-5i32).to_le_bytes();
        assert!(parse_and_resolve_textures(&neg, &[], &vfs, &mut HashMap::new(), false).is_empty());

        // 3. Large lump with 1,024 out-of-bounds / `i32::MAX` offsets stays bounded in memory
        //    and does not overflow 32-bit `offset + 40`.
        let mut bad_offsets = Vec::with_capacity(4 + 1024 * 4);
        bad_offsets.extend_from_slice(&1024i32.to_le_bytes());
        for i in 0..1024 {
            let off: i32 = if i % 2 == 0 { i32::MAX } else { -1 };
            bad_offsets.extend_from_slice(&off.to_le_bytes());
        }
        let res = parse_and_resolve_textures(&bad_offsets, &[], &vfs, &mut HashMap::new(), false);
        assert_eq!(res.len(), 1024);
        let total_rgba_bytes: usize = res.iter().map(|t| t.rgba.len()).sum();
        assert_eq!(
            total_rgba_bytes,
            1024 * 16,
            "invalid offset entries must use compact 2x2 stubs, not 16 KiB checkerboards"
        );
    }

    #[test]
    fn sec_bsp_1_to_5_malformed_slices_utf8_decal_grid_oom_and_signed_overflows() {
        // BSP-2: non-ASCII / U+FFFD at byte 1 after '+' must not panic on UTF-8 slicing.
        let bad_tex = vec![
            DecodedTexture {
                name: "+\u{FFFD}wall".to_string(),
                width: 2,
                height: 2,
                rgba: vec![0; 16],
                alpha_test: false,
            },
            DecodedTexture {
                name: "+éwall".to_string(),
                width: 2,
                height: 2,
                rgba: vec![0; 16],
                alpha_test: false,
            },
            DecodedTexture {
                name: "-0tile".to_string(),
                width: 16,
                height: 16,
                rgba: vec![0; 16 * 16 * 4],
                alpha_test: false,
            },
            DecodedTexture {
                name: "-1tile".to_string(),
                width: 16,
                height: 16,
                rgba: vec![0; 16 * 16 * 4],
                alpha_test: false,
            },
        ];
        let anim = TextureAnimTable::from_textures(&bad_tex);
        assert_eq!(anim.resolve(0, 1.0, 0.0), 0);

        // BSP-5: RandomTileTable::resolve must not overflow in debug builds on saturated ext_min.
        let rtiles = RandomTileTable::from_textures(&bad_tex);
        let _ = rtiles.resolve(2, &bad_tex, f32::MAX, f32::MIN);

        // BSP-1 & BSP-5: out-of-range first_face / first_mark_surface / head_nodes = i32::MIN /
        // surf_edge = i32::MIN / gigantic vertex coordinates (BSP-3) must never panic or hang.
        let mut map = brush_fixture(BRUSH_ENTS);
        map.models[0].first_face = 9999;
        map.models[0].num_faces = 10;
        let _ = build_render_geometry(
            &map.entities,
            &map.planes,
            &map.vertices_raw,
            &map.texinfos,
            &map.faces,
            &map.lighting,
            &map.edges,
            &map.surf_edges,
            &map.models,
            &map.textures,
        );
        map.leafs.push(Leaf {
            contents: -1,
            vis_offset: 0,
            mins: [0; 3],
            maxs: [0; 3],
            first_mark_surface: 60_000,
            num_mark_surfaces: 10,
            ambient_levels: [0; 4],
        });
        map.nodes.push(Node {
            plane: 0,
            children: [-1, -2],
            mins: [0; 3],
            maxs: [0; 3],
            first_face: 60_000,
            num_faces: 10,
        });
        let _ = map.sample_light_point(Vec3::ZERO);
        let _ = map.floor_texture_name(Vec3::ZERO);
        let _ = map.visible_world_face_mask(Vec3::ZERO);
        map.models[0].head_nodes[0] = i32::MIN;
        let _ = map.find_leaf(Vec3::ZERO);

        // A face as in the stock maps: 48 units at 4/3 texels, a hair past a step of the light map.
        let mut beside = brush_fixture(BRUSH_ENTS);
        let corners = [
            (1728.0, 128.0),
            (1728.0, 80.0),
            (1776.0, 80.0),
            (1776.0, 128.0),
        ];
        for (vertex, (y, z)) in beside.vertices_raw.iter_mut().zip(corners) {
            *vertex = Vec3::new(2416.0, y, z);
        }
        beside.texinfos[0].s_vec = Vec3::new(0.0, -1.333_333_4, 0.0);
        beside.texinfos[0].s_shift = -0.000_122_07;
        beside.texinfos[0].t_vec = Vec3::new(0.0, 0.0, -1.333_333_4);
        beside.texinfos[0].t_shift = -21.333_3;
        let (.., width, height) = face_extents_and_st(
            &beside.faces[0],
            &beside.texinfos[0],
            &beside.vertices_raw,
            &beside.edges,
            &beside.surf_edges,
        )
        .unwrap();
        assert_eq!((width, height), (6, 6), "5 wide in single precision");

        // BSP-3 & BSP-5: extreme finite coordinates (+/-1e20) & i32::MIN surf_edge in
        // face_shape and face_extents_and_st must neither panic nor hang.
        let mut big = brush_fixture(BRUSH_ENTS);
        big.vertices_raw[0] = Vec3::new(-1e20, -1e20, -1e20);
        big.vertices_raw[2] = Vec3::new(1e20, 1e20, 1e20);
        let _ = face_extents_and_st(
            &big.faces[0],
            &big.texinfos[0],
            &big.vertices_raw,
            &big.edges,
            &big.surf_edges,
        );
        let _ = big.face_shape(0);
        // A tree that loops must not hang the decal walk.
        big.nodes.push(Node {
            plane: 0,
            children: [0, 0],
            mins: [0; 3],
            maxs: [0; 3],
            first_face: 60_000,
            num_faces: 10,
        });
        assert!(big.decal_faces(0, Vec3::ZERO, 8.0).is_empty());
        big.surf_edges[0] = i32::MIN;
        assert!(
            face_extents_and_st(
                &big.faces[0],
                &big.texinfos[0],
                &big.vertices_raw,
                &big.edges,
                &big.surf_edges,
            )
            .is_none()
        );
        let _ = big.face_shape(0);

        // BSP-4: aliased brush entities referencing `*1` are deduplicated, and aliased embedded
        // 512x512 miptex entries stay within the cumulative decoded pixel budget.
        let mut dup_ents = Vec::new();
        for _ in 0..500 {
            dup_ents.push(Entity {
                properties: vec![
                    ("classname".into(), "func_wall".into()),
                    ("model".into(), "*1".into()),
                ],
            });
        }
        let draw_models = collect_brush_draw_models(&dup_ents, &map.models);
        assert_eq!(
            draw_models.iter().filter(|d| d.model_index == 1).count(),
            1,
            "aliased *1 submodel must be deduplicated"
        );

        let vfs = Vfs::from_memory([]);
        let n_alias = 400usize;
        let miptex_off = 4 + n_alias * 4;
        let w = 512u32;
        let h = 512u32;
        let mip0_len = (w * h) as usize;
        let mip1_len = ((w / 2) * (h / 2)) as usize;
        let mip2_len = ((w / 4) * (h / 4)) as usize;
        let mip3_len = ((w / 8) * (h / 8)) as usize;
        let mut lump =
            vec![0u8; miptex_off + 40 + mip0_len + mip1_len + mip2_len + mip3_len + 2 + 768];
        lump[0..4].copy_from_slice(&(n_alias as i32).to_le_bytes());
        for i in 0..n_alias {
            lump[4 + i * 4..8 + i * 4].copy_from_slice(&(miptex_off as i32).to_le_bytes());
        }
        lump[miptex_off..miptex_off + 5].copy_from_slice(b"alias");
        lump[miptex_off + 16..miptex_off + 20].copy_from_slice(&w.to_le_bytes());
        lump[miptex_off + 20..miptex_off + 24].copy_from_slice(&h.to_le_bytes());
        let o0 = 40u32;
        let o1 = o0 + mip0_len as u32;
        let o2 = o1 + mip1_len as u32;
        let o3 = o2 + mip2_len as u32;
        lump[miptex_off + 24..miptex_off + 28].copy_from_slice(&o0.to_le_bytes());
        lump[miptex_off + 28..miptex_off + 32].copy_from_slice(&o1.to_le_bytes());
        lump[miptex_off + 32..miptex_off + 36].copy_from_slice(&o2.to_le_bytes());
        lump[miptex_off + 36..miptex_off + 40].copy_from_slice(&o3.to_le_bytes());
        let pal_off = miptex_off + o3 as usize + mip3_len;
        lump[pal_off..pal_off + 2].copy_from_slice(&256u16.to_le_bytes());
        let decoded = parse_and_resolve_textures(&lump, &[], &vfs, &mut HashMap::new(), false);
        assert_eq!(decoded.len(), n_alias);
        let total_pixels: usize = decoded
            .iter()
            .map(|t| (t.width as usize) * (t.height as usize))
            .sum();
        assert!(
            total_pixels <= 33 * 1024 * 1024,
            "aliased 512x512 miptex bomb must stay within pixel budget, got {total_pixels}"
        );
    }

    /// hw.dll `0x10240f50`: a texture inside the map counts unless `r_wadtextures` is set; then
    /// the wads the map names have to have it.
    #[test]
    fn r_wadtextures_takes_the_maps_own_textures_from_its_wads() {
        use crate::demo_pack::textures::{build_demo_wad, encode_miptex};
        let plain =
            |name: &str, color: [u8; 3]| encode_miptex(name, 16, 16, &[0; 256], &[color; 256]);
        let mut lump = vec![0u8; 12];
        lump[0..4].copy_from_slice(&2i32.to_le_bytes());
        for (i, name) in ["wall", "only_here"].into_iter().enumerate() {
            let at = lump.len() as i32;
            lump[4 + 4 * i..8 + 4 * i].copy_from_slice(&at.to_le_bytes());
            lump.extend(plain(name, [200, 0, 0]));
        }
        let vfs = Vfs::from_memory([
            (
                "own.wad".to_owned(),
                build_demo_wad(&[("wall", plain("wall", [0, 200, 0]))]),
            ),
            (
                "halflife.wad".to_owned(),
                build_demo_wad(&[("only_here", plain("only_here", [0, 0, 200]))]),
            ),
        ]);
        let colors = |wad_textures| -> Vec<[u8; 3]> {
            let wads = ["own.wad".to_owned()];
            parse_and_resolve_textures(&lump, &wads, &vfs, &mut HashMap::new(), wad_textures)
                .iter()
                .map(|t| [t.rgba[0], t.rgba[1], t.rgba[2]])
                .collect()
        };
        assert_eq!(colors(false), [[200, 0, 0], [200, 0, 0]]);
        let missing = fallback_checkerboard("only_here");
        let missing = [missing.rgba[0], missing.rgba[1], missing.rgba[2]];
        assert_eq!(colors(true), [[0, 200, 0], missing]);
    }
}
