//! The map, its props and players as one list of triangles with materials and lamps.

use std::collections::{HashMap, HashSet};

use crate::render::lighting::fill_transparent_edges;
use cs_assets::bsp::{
    BspMap, Entity, RenderBatch, RenderMode, SURF_FLAG_NO_LIGHTMAP, SURF_FLAG_WATER_BACK,
};
use cs_assets::gamma::GammaTables;
use cs_assets::materials::{MaterialTable, SurfaceMaterial};
use cs_assets::mdl::{BoneEvalParams, STUDIO_NF_CHROME, STUDIO_NF_MASKED, StudioModel};
use cs_assets::scheme::SkyboxTextures;
use glam::{IVec3, Mat4, Vec3};

pub const F_SKY: u32 = 1;
pub const F_CUT: u32 = 2;
pub const F_GLASS: u32 = 4;
pub const F_WATER: u32 = 8;
pub const F_EMIT: u32 = 16;
pub const F_SMOOTH: u32 = 32;
/// Can be seen through, but is no glass: smoke, a waterfall, a cloth.
pub const F_FILM: u32 = 64;

/// Most kinds of light: sun, sky and every lamp texture.
pub const GROUPS: usize = 64;

/// Lamp textures without the `~` of the naming rule. Those of other maps are found by
/// [`bright_textures`].
const LAMP_NAMES: [&str; 7] = [
    "exit1",
    "skkylite",
    "skkylightdim",
    "emerglight",
    "subway_lights",
    "pi_lantern",
    "tnnl_lgtbrd",
];

#[derive(Clone, Debug)]
pub struct Tri {
    pub p: [Vec3; 3],
    pub uv: [[f32; 2]; 3],
    pub n: Option<[Vec3; 3]>,
    pub mat: u32,
    pub flags: u32,
    /// Corners in the light atlas of the map, in its pixels.
    pub lm: Option<[[f32; 2]; 3]>,
}

#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub first: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub pic: Picture,
    pub rough: f32,
    pub f0: f32,
    pub metal: f32,
    pub bump: f32,
    pub coat: f32,
    pub coat_rough: f32,
    /// Of glass and water; of a lamp how dull its picture is.
    pub through: f32,
    pub group: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Lamp {
    pub at: Vec3,
    pub radius: f32,
    pub dir: Vec3,
    /// Cosines of the inner and outer cone; an outer one below -1 is a lamp without a cone.
    pub cone: [f32; 2],
    pub color: Vec3,
    pub group: usize,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    /// The light style it follows, and the kind of lamp it is apart from that.
    pub style: usize,
    pub like: Option<usize>,
    /// Only its light on the map makes it a lamp.
    pub guess: bool,
}

/// `PATTERN:key=value,...` of `--mat`; the pattern is a part of the texture's name.
pub struct Override {
    pub pattern: String,
    pub values: Vec<(String, f32)>,
}

#[derive(Default)]
pub struct World {
    pub tris: Vec<Tri>,
    pub mats: Vec<Material>,
    pub texels: Vec<u32>,
    pub surf: Vec<u32>,
    pub groups: Vec<Group>,
    pub lamps: Vec<Lamp>,
    pub to_sun: Vec3,
    pub sun_color: Vec3,
    pub sky_mat: u32,
    /// Mean light of the upper half of the sky, weighted by height.
    pub sky_mean: Vec3,
    /// Textures of the map that seem to be lamps.
    pub bright: HashSet<usize>,
    pics: HashMap<String, Picture>,
    decode: Vec<f32>,
}

fn pack(v: [f32; 4]) -> u32 {
    let b = v.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    u32::from_le_bytes(b)
}

pub fn numbers(text: &str) -> Vec<f32> {
    text.split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect()
}

/// `_light`: colour and brightness, 1.0 for a full channel at brightness 255.
fn light_value(e: &Entity) -> Vec3 {
    match numbers(e.get("_light").unwrap_or("255 255 255 200"))[..] {
        [v] => Vec3::splat(v) / 255.0,
        [r, g, b] => Vec3::new(r, g, b) / 255.0,
        [r, g, b, i, ..] => Vec3::new(r, g, b) / 255.0 * i / 255.0,
        _ => Vec3::ZERO,
    }
}

/// The entity a light is aimed at.
fn aim_of(map: &BspMap, e: &Entity) -> Option<Vec3> {
    let name = e.get("target").filter(|n| !n.is_empty())?;
    let aim = map
        .entities
        .iter()
        .find(|t| t.get("targetname") == Some(name))?;
    aim.get_vec3("origin")
}

/// Where a light entity shines to, by the rules of the map compiler.
fn light_direction(map: &BspMap, e: &Entity) -> Vec3 {
    if let Some((from, to)) = e.get_vec3("origin").zip(aim_of(map, e)) {
        return (to - from).normalize_or(Vec3::NEG_Z);
    }
    let angles = numbers(e.get("angles").unwrap_or("0 0 0"));
    let angle = e.get_f32("angle").unwrap_or(0.0);
    let yaw = if angle != 0.0 {
        angle
    } else {
        angles.get(1).copied().unwrap_or(0.0)
    };
    let pitch = e.get_f32("pitch").unwrap_or(0.0);
    let pitch = if pitch != 0.0 {
        pitch
    } else {
        // `angles` counts down as positive.
        -angles.first().copied().unwrap_or(0.0)
    };
    if angle == -2.0 {
        return Vec3::NEG_Z;
    }
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    Vec3::new(
        yaw.cos() * pitch.cos(),
        yaw.sin() * pitch.cos(),
        pitch.sin(),
    )
}

/// Textures that look like lamps in the light of the map: the compiler writes the light of a lamp on
/// the lamp itself too, so it is white there and much darker on what is around it. The sun can do
/// the same to a roof, so this is a guess that the fit of the strengths confirms or not.
fn bright_textures(map: &BspMap) -> HashSet<usize> {
    const CELL: f32 = 24.0;
    let cell = |p: Vec3| (p / CELL).floor().as_ivec3();
    let mut faces = Vec::new();
    let mut near: HashMap<IVec3, Vec<usize>> = HashMap::new();
    for (i, face) in map.faces.iter().enumerate() {
        let Some(texinfo) = map.texinfos.get(usize::from(face.texinfo)) else {
            continue;
        };
        if face.styles[0] != 0 || face.lightmap_offset < 0 || texinfo.flags & 1 != 0 {
            continue;
        }
        let Some(shape) = map.face_shape(i) else {
            continue;
        };
        let count = shape.extents.iter().map(|e| (e / 16.0) as usize + 1);
        let count: usize = count.product();
        let at = face.lightmap_offset as usize;
        let Some(light) = map.lighting.get(at..at + count * 3) else {
            continue;
        };
        let mut sum = [0u32; 3];
        for p in light.as_chunks::<3>().0 {
            for (s, v) in sum.iter_mut().zip(p) {
                *s += u32::from(*v);
            }
        }
        let mean = sum.into_iter().max().unwrap_or(0) as f32 / count as f32;
        for (p, _) in &shape.verts {
            let list = near.entry(cell(*p)).or_default();
            if list.last() != Some(&faces.len()) {
                list.push(faces.len());
            }
        }
        faces.push((texinfo.miptex as usize, mean, shape));
    }
    // For each texture its faces with something else around them, and those far brighter than that.
    let mut found: HashMap<usize, (usize, usize)> = HashMap::new();
    for (tex, mean, shape) in &faces {
        let mut around: Vec<f32> = Vec::new();
        for (p, _) in &shape.verts {
            let c = cell(*p);
            for k in 0..27 {
                let at = c + IVec3::new(k % 3, k / 3 % 3, k / 9) - 1;
                let others = near.get(&at).into_iter().flatten().map(|&j| &faces[j]);
                around.extend(others.filter(|o| o.0 != *tex).map(|o| o.1));
            }
        }
        if around.is_empty() {
            continue;
        }
        let mid = around.len() / 2;
        let (_, middle, _) = around.select_nth_unstable_by(mid, f32::total_cmp);
        let count = found.entry(*tex).or_default();
        count.0 += 1;
        count.1 += usize::from(*mean >= 235.0 && *mean >= *middle * 2.0);
    }
    let most = |(all, bright): (usize, usize)| bright * 10 >= all * 8;
    found.retain(|_, count| most(*count));
    found.into_keys().collect()
}

impl World {
    pub fn new() -> Self {
        let table = GammaTables::default();
        Self {
            // The light a texture value stands for on the screen of the game.
            decode: (0..=255u8)
                .map(|v| (f32::from(table.texture_to_gamma(v)) / 255.0).powf(2.2))
                .collect(),
            ..Self::default()
        }
    }

    pub fn group(&mut self, name: &str) -> usize {
        if let Some(i) = self.groups.iter().position(|g| g.name == name) {
            return i;
        }
        // The shaders know this many; the rest shines like the last one.
        if self.groups.len() == GROUPS {
            return GROUPS - 1;
        }
        self.groups.push(Group {
            name: name.into(),
            style: 0,
            like: None,
            guess: false,
        });
        self.groups.len() - 1
    }

    fn picture(&mut self, key: &str, w: u32, h: u32, rgba: &[u8], wrap: bool) -> Picture {
        if let Some(&pic) = self.pics.get(key) {
            return pic;
        }
        let pic = Picture {
            first: self.texels.len() as u32,
            w,
            h,
        };
        let mut rgba = rgba.to_vec();
        fill_transparent_edges(&mut rgba, w, h);
        let (iw, ih) = (w as i32, h as i32);
        let value: Vec<[f32; 3]> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [0, 1, 2].map(|c| self.decode[usize::from(p[c])].sqrt()))
            .collect();
        let at = |x: i32, y: i32| -> usize {
            let (x, y) = if wrap {
                (x.rem_euclid(iw), y.rem_euclid(ih))
            } else {
                (x.clamp(0, iw - 1), y.clamp(0, ih - 1))
            };
            (y * iw + x) as usize
        };
        let grey: Vec<f32> = value
            .iter()
            .map(|v| v[0] * 0.3 + v[1] * 0.59 + v[2] * 0.11)
            .collect();
        // A little blur: single texels are colour noise, not relief.
        let soft: Vec<f32> = (0..ih)
            .flat_map(|y| (0..iw).map(move |x| (x, y)))
            .map(|(x, y)| {
                let mut sum = 0.0;
                for (dx, dy, k) in [
                    (0, 0, 4.0),
                    (1, 0, 2.0),
                    (-1, 0, 2.0),
                    (0, 1, 2.0),
                    (0, -1, 2.0),
                    (1, 1, 1.0),
                    (-1, 1, 1.0),
                    (1, -1, 1.0),
                    (-1, -1, 1.0),
                ] {
                    sum += k * grey[at(x + dx, y + dy)];
                }
                sum / 16.0
            })
            .collect();
        let mean = grey.iter().sum::<f32>() / grey.len().max(1) as f32;
        let top = value
            .iter()
            .map(|v| v[0].max(v[1]).max(v[2]))
            .fold(0.0, f32::max);
        for y in 0..ih {
            for x in 0..iw {
                let i = at(x, y);
                let [r, g, b] = value[i];
                let a = f32::from(rgba[i * 4 + 3]) / 255.0;
                self.texels.push(pack([r, g, b, a]));
                let dx = (soft[at(x + 1, y)] - soft[at(x - 1, y)]) * 0.5;
                let dy = (soft[at(x, y + 1)] - soft[at(x, y - 1)]) * 0.5;
                let slope = |d: f32| (d * 64.0 + 128.0).clamp(0.0, 255.0) / 255.0;
                let v = r.max(g).max(b) / top.max(1e-3);
                let t = ((v - 0.6) / 0.3).clamp(0.0, 1.0);
                let glow = t * t * (3.0 - 2.0 * t);
                let wear = 0.5 + (mean - soft[i]) * 1.5;
                self.surf.push(pack([slope(dx), slope(dy), wear, glow]));
            }
        }
        self.pics.insert(key.into(), pic);
        pic
    }

    fn material(&mut self, m: Material, overrides: &[Override]) -> u32 {
        let mut m = m;
        for o in overrides {
            if !m.name.to_ascii_lowercase().contains(&o.pattern) {
                continue;
            }
            for (key, v) in &o.values {
                match key.as_str() {
                    "rough" => m.rough = *v,
                    "f0" => m.f0 = *v,
                    "metal" => m.metal = *v,
                    "bump" => m.bump = *v,
                    "coat" => m.coat = *v,
                    "crough" => m.coat_rough = *v,
                    "through" => m.through = *v,
                    _ => panic!("unknown material value {key}"),
                }
            }
        }
        self.mats.push(m);
        self.mats.len() as u32 - 1
    }

    pub fn add_sky(&mut self, sky: &SkyboxTextures, map: &BspMap) {
        self.sky_mat = self.mats.len() as u32;
        for (i, face) in sky.faces.iter().enumerate() {
            let pic = self.picture(
                &format!("sky/{i}"),
                face.width,
                face.height,
                &face.rgba,
                false,
            );
            self.mats.push(Material {
                name: format!("sky{i}"),
                pic,
                rough: 1.0,
                f0: 0.0,
                metal: 0.0,
                bump: 0.0,
                coat: 0.0,
                coat_rough: 1.0,
                through: 0.0,
                group: None,
            });
        }
        let up = &sky.faces[4];
        let mut sum = Vec3::ZERO;
        for p in up.rgba.as_chunks::<4>().0 {
            sum += Vec3::from([0, 1, 2].map(|c| self.decode[usize::from(p[c])]));
        }
        self.sky_mean = sum / (up.rgba.len() / 4).max(1) as f32;
        for (_, points) in map.sky_face_polygons() {
            for i in 1..points.len().saturating_sub(1) {
                self.tris.push(Tri {
                    p: [points[0], points[i], points[i + 1]],
                    uv: [[0.0; 2]; 3],
                    n: None,
                    mat: self.sky_mat,
                    flags: F_SKY,
                    lm: None,
                });
            }
        }
    }

    pub fn add_map(&mut self, map: &BspMap, table: &MaterialTable, overrides: &[Override]) {
        // Entity of each brush model, for its place and how it is drawn.
        let mut owner: HashMap<usize, &Entity> = HashMap::new();
        for e in &map.entities {
            if let Some(n) = e
                .get("model")
                .and_then(|m| m.strip_prefix('*'))
                .and_then(|n| n.parse().ok())
            {
                owner.entry(n).or_insert(e);
            }
        }
        self.bright = bright_textures(map);
        for batch in &map.batches {
            let tex = &map.textures[batch.texture_index];
            let name = tex.name.to_ascii_lowercase();
            let entity = owner.get(&batch.model_index).copied();
            let amount = entity.and_then(|e| e.get_f32("renderamt")).unwrap_or(0.0);
            let see_through = batch.render_mode == RenderMode::Transparent;
            // Nothing of it is drawn, and it may lie in the plane of a wall that is.
            let nothing = batch.render_mode == RenderMode::AlphaTest
                && tex.rgba.as_chunks::<4>().0.iter().all(|p| p[3] < 128);
            let named = name.contains('~') || LAMP_NAMES.iter().any(|n| name.contains(n));
            let lamp = named || self.bright.contains(&batch.texture_index);
            let clear = see_through && !name.starts_with('!');
            if lamp && (batch.render_mode == RenderMode::Additive || clear) {
                self.add_glow(map, batch, &name);
            }
            if nothing
                || batch.render_mode == RenderMode::Additive
                || (see_through && amount <= 0.0 && !name.starts_with('!'))
            {
                continue;
            }
            let water = name.starts_with('!') || name.starts_with("water");
            let place = entity
                .filter(|_| batch.model_index != 0)
                .and_then(|e| e.get_vec3("origin"))
                .unwrap_or(Vec3::ZERO);
            let pic = self.picture(
                &format!("map/{name}"),
                tex.width,
                tex.height,
                &tex.rgba,
                true,
            );
            let lamp = lamp && !water && !see_through;
            let group = lamp.then(|| self.group(&name));
            if let Some(g) = group.filter(|_| !named)
                && self.groups[g].name == name
            {
                self.groups[g].guess = true;
            }
            let kind = table.lookup(&tex.name);
            // Roughness, reflectance, metalness, relief, coat and its roughness.
            let [rough, f0, metal, bump, coat, coat_rough] = match kind {
                // Painted steel.
                _ if name.contains("container") || name.contains("trainside") => {
                    [0.55, 0.04, 0.0, 0.8, 0.8, 0.2]
                }
                SurfaceMaterial::Metal => [0.45, 0.05, 0.45, 0.8, 0.3, 0.3],
                SurfaceMaterial::Vent => [0.38, 0.05, 0.75, 0.6, 0.0, 0.3],
                SurfaceMaterial::Grate => [0.5, 0.05, 0.6, 0.5, 0.0, 0.3],
                SurfaceMaterial::Tile => [0.6, 0.04, 0.0, 0.5, 0.9, 0.12],
                SurfaceMaterial::Wood => [0.7, 0.04, 0.0, 0.9, 0.35, 0.4],
                SurfaceMaterial::Computer => [0.45, 0.04, 0.1, 0.5, 0.4, 0.25],
                SurfaceMaterial::Glass => [0.4, 0.04, 0.0, 0.0, 1.0, 0.04],
                SurfaceMaterial::Dirt
                | SurfaceMaterial::Grass
                | SurfaceMaterial::Snow
                | SurfaceMaterial::Slosh => [0.97, 0.02, 0.0, 1.2, 0.0, 0.5],
                SurfaceMaterial::Flesh => [0.6, 0.04, 0.0, 0.5, 0.0, 0.5],
                // Worn by feet: the light of lamps shows in it.
                SurfaceMaterial::Concrete if name.contains("flr") || name.contains("floor") => {
                    [0.8, 0.04, 0.0, 0.6, 0.9, 0.16]
                }
                SurfaceMaterial::Concrete => [0.9, 0.03, 0.0, 1.0, 0.0, 0.5],
            };
            let mat = self.material(
                Material {
                    name: name.clone(),
                    pic,
                    rough,
                    f0,
                    metal,
                    bump: if lamp { 0.0 } else { bump },
                    coat,
                    coat_rough,
                    through: if see_through {
                        1.0 - amount / 255.0 * 0.5
                    } else if lamp {
                        // How dull its picture is: grey metal that the map lets shine stays grey.
                        let top = tex.rgba.as_chunks::<4>().0.iter();
                        let top = top.map(|p| p[0].max(p[1]).max(p[2])).max().unwrap_or(0);
                        (3.0 - f32::from(top) / 255.0 * 4.0).clamp(0.0, 1.0)
                    } else {
                        0.0
                    },
                    group,
                },
                overrides,
            );
            // The brush model, so that one that moves can be left out.
            let mut flags = (batch.model_index as u32) << 16;
            if water {
                flags |= F_WATER;
            } else if see_through {
                flags |= F_GLASS;
                // Something that breaks is made of glass unless the map says otherwise.
                let pane = kind == SurfaceMaterial::Glass
                    || ["glass", "window"].iter().any(|n| name.contains(n))
                    || entity.is_some_and(|e| {
                        e.classname() == "func_breakable" && e.get_i32("material").unwrap_or(0) == 0
                    });
                if !pane {
                    flags |= F_FILM;
                }
            } else if batch.render_mode == RenderMode::AlphaTest {
                flags |= F_CUT;
            }
            if lamp {
                flags |= F_EMIT;
            }
            let first = batch.first_index as usize;
            let end = first + batch.index_count as usize;
            for t in map.render_indices[first..end].as_chunks::<3>().0 {
                let v = t.map(|i| &map.render_vertices[i as usize]);
                if v[0].flags & SURF_FLAG_WATER_BACK != 0 {
                    continue;
                }
                let mut p = v.map(|v| Vec3::from(v.position) + place);
                let mut uv = v.map(|v| v.uv);
                let size = [
                    map.lightmap_atlas.width as f32,
                    map.lightmap_atlas.height as f32,
                ];
                let mut lm = v.map(|v| [v.lm_uv[0] * size[0], v.lm_uv[1] * size[1]]);
                let n = (p[1] - p[0]).cross(p[2] - p[0]);
                // Corners on one line show nothing, but rays that start near would hit them.
                let longest = (0..3)
                    .map(|i| p[i].distance(p[(i + 1) % 3]))
                    .fold(0.0, f32::max);
                if n.length() <= longest * 0.02 {
                    continue;
                }
                if n.dot(Vec3::from(v[0].normal)) < 0.0 {
                    p.swap(1, 2);
                    uv.swap(1, 2);
                    lm.swap(1, 2);
                }
                self.tris.push(Tri {
                    p,
                    uv,
                    n: None,
                    mat,
                    flags,
                    lm: (v[0].flags & SURF_FLAG_NO_LIGHTMAP == 0).then_some(lm),
                });
            }
        }
    }

    /// A lamp that one can look through is no wall for the rays, but its light is on the map: a
    /// lamp without size for each of its bulbs.
    fn add_glow(&mut self, map: &BspMap, batch: &RenderBatch, name: &str) {
        const BULB: f32 = 48.0;
        let mut bulbs: Vec<(Vec3, f32)> = Vec::new();
        let first = batch.first_index as usize;
        let end = first + batch.index_count as usize;
        for t in map.render_indices[first..end].as_chunks::<3>().0 {
            let p = t.map(|i| Vec3::from(map.render_vertices[i as usize].position));
            let at = (p[0] + p[1] + p[2]) / 3.0;
            if let Some(b) = bulbs.iter_mut().find(|b| (b.0 / b.1).distance(at) < BULB) {
                b.0 += at;
                b.1 += 1.0;
            } else {
                bulbs.push((at, 1.0));
            }
        }
        let color = super::scene::lamp_color(map, name) * 1e4;
        let group = self.group(&format!("(glow) {name}"));
        if group + 1 < GROUPS {
            self.groups[group].guess = true;
        }
        self.lamps
            .extend(bulbs.into_iter().map(|(sum, count)| Lamp {
                at: sum / count,
                radius: 3.0,
                dir: Vec3::NEG_Z,
                cone: [1.0, -2.0],
                color,
                group,
            }));
    }

    /// The sun, the sky and the lamps of the entity list. Groups 0 and 1 are the sun and the sky.
    pub fn add_lights(&mut self, map: &BspMap) {
        for e in &map.entities {
            let class = e.classname();
            // The map compiler takes a spot with `_sky` for the sun, and a light with an aim for a
            // spot.
            let spot = class == "light_spot" || (class == "light" && aim_of(map, e).is_some());
            if class == "light_environment" || (spot && e.get_i32("_sky").unwrap_or(0) != 0) {
                self.to_sun = -light_direction(map, e);
                self.sun_color = light_value(e);
                continue;
            }
            if class != "light" && !spot {
                continue;
            }
            let Some(at) = e.get_vec3("origin") else {
                continue;
            };
            let name = if spot { "(light_spot)" } else { "(light)" };
            let mut group = self.group(name);
            // Lamps that flicker or have a switch.
            let style = e.get_i32("style").unwrap_or(0).clamp(0, 63) as usize;
            if style != 0 {
                let base = group;
                group = self.group(&format!("{name} {style}"));
                if group != base && self.groups[group].name != name {
                    self.groups[group].style = style;
                    self.groups[group].like = Some(base);
                }
            }
            let inner = e.get_f32("_cone").filter(|v| *v > 0.0).unwrap_or(10.0);
            let outer = e.get_f32("_cone2").filter(|v| *v > 0.0).unwrap_or(inner);
            self.lamps.push(Lamp {
                at,
                radius: 3.0,
                dir: light_direction(map, e),
                cone: if spot {
                    [
                        inner.min(outer).to_radians().cos(),
                        (outer.max(inner) + 4.0).to_radians().cos(),
                    ]
                } else {
                    [1.0, -2.0]
                },
                color: light_value(e) * 1e4,
                group,
            });
        }
        if self.to_sun.z <= 0.0 {
            // From the horizon or below it reaches nothing: the map was made without a sun.
            self.to_sun = Vec3::Z;
            self.sun_color = Vec3::ZERO;
        }
    }

    /// A studio model in a pose; `body` picks the parts.
    pub fn add_studio(
        &mut self,
        path: &str,
        model: &StudioModel,
        bones: &[Mat4],
        place: Mat4,
        body: i32,
        overrides: &[Override],
    ) {
        let mut mats = HashMap::new();
        for part in 0..model.bodyparts.len() {
            let Some(sub) =
                crate::render::mdl_renderer::bodypart_submodel(&model.bodyparts, part, body)
            else {
                continue;
            };
            for mesh in &sub.meshes {
                let Some(tex) = model.textures.get(mesh.texture_index) else {
                    continue;
                };
                let name = format!("{path}/{}", tex.name.to_ascii_lowercase());
                let mat = if let Some(&m) = mats.get(&mesh.texture_index) {
                    m
                } else {
                    let pic = self.picture(&name, tex.width, tex.height, &tex.rgba, true);
                    let chrome = tex.flags & STUDIO_NF_CHROME != 0;
                    let gun = path.contains("/v_") || path.contains("/p_");
                    let m = self.material(
                        Material {
                            name: name.clone(),
                            pic,
                            rough: if chrome {
                                0.15
                            } else if gun {
                                0.4
                            } else {
                                0.75
                            },
                            f0: 0.04,
                            metal: if chrome { 0.9 } else { 0.0 },
                            bump: 0.0,
                            coat: if gun { 0.6 } else { 0.0 },
                            coat_rough: 0.3,
                            through: 0.0,
                            group: None,
                        },
                        overrides,
                    );
                    mats.insert(mesh.texture_index, m);
                    m
                };
                let mut flags = F_SMOOTH;
                if tex.flags & STUDIO_NF_MASKED != 0 {
                    flags |= F_CUT;
                }
                for t in mesh.vertices.as_chunks::<3>().0 {
                    let bone =
                        |i: u8| place * bones.get(usize::from(i)).copied().unwrap_or_default();
                    let mut p = t.map(|v| bone(v.bone).transform_point3(v.pos));
                    let mut n = t.map(|v| {
                        bone(v.norm_bone)
                            .transform_vector3(v.normal)
                            .normalize_or(Vec3::Z)
                    });
                    let mut uv = t.map(|v| v.uv);
                    let g = (p[1] - p[0]).cross(p[2] - p[0]);
                    if g.length_squared() < 1e-10 {
                        continue;
                    }
                    if g.dot(n[0] + n[1] + n[2]) < 0.0 {
                        p.swap(1, 2);
                        n.swap(1, 2);
                        uv.swap(1, 2);
                    }
                    self.tris.push(Tri {
                        p,
                        uv,
                        n: Some(n),
                        mat,
                        flags,
                        lm: None,
                    });
                }
            }
        }
    }

    /// A flat picture: grass, or with `glow` the fire of a shot.
    pub fn add_quad(
        &mut self,
        name: &str,
        (w, h, rgba): (u32, u32, &[u8]),
        corners: [(Vec3, [f32; 2]); 4],
        overrides: &[Override],
    ) {
        let pic = self.picture(name, w, h, rgba, false);
        let mat = self.material(
            Material {
                name: name.into(),
                pic,
                rough: 0.9,
                f0: 0.02,
                metal: 0.0,
                bump: 0.0,
                coat: 0.0,
                coat_rough: 0.5,
                through: 0.0,
                group: None,
            },
            overrides,
        );
        for k in [[0, 1, 2], [0, 2, 3]] {
            self.tris.push(Tri {
                p: k.map(|i| corners[i].0),
                uv: k.map(|i| corners[i].1),
                n: None,
                mat,
                flags: F_CUT,
                lm: None,
            });
        }
    }
}

pub fn pose(model: &StudioModel, params: &BoneEvalParams) -> Vec<Mat4> {
    model.evaluate_bones_full(params)
}
