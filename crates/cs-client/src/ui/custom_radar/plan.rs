//! The picture of a map that comes without one: its floors from above, as far as they are not over
//! the head of the player, so that a tower shows the storey they are on. It is made beside the
//! game in a thread; the browser has none and gets it in small pieces.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use cs_assets::bsp::{BspMap, RenderMode, SURF_FLAG_NO_LIGHTMAP, SURF_FLAG_WATER_BACK};
use cs_assets::wad::DecodedTexture;
use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use glam::{Vec2, Vec3};

use super::edge::Edges;

/// The least size of a texel in the world, the most texels of a picture and of a side.
const FINEST: f32 = 5.0;
const TEXELS: f32 = 1_000_000.0;
const SIDE: f32 = 2048.0;
/// A map may ask for this much: looks at a texel and floors found, about a second of one core and
/// 60 megabytes.
const MOST_LOOKS: u64 = 120_000_000;
const MOST_FLOORS: usize = 3_000_000;
/// Steeper than this is a wall, not a floor. The ramps of `surf_` maps are floors.
const LEAST_SLOPE: f32 = 0.25;
/// The storeys the picture is made for are this far from each other.
const STOREY: f32 = 32.0;
/// How far the feet go down or up (a jump is 45 high) from the storey of the picture before
/// another one is made.
const SAME_STOREY: std::ops::RangeInclusive<f32> = -24.0..=52.0;
/// What is higher over the feet is over the head.
const HEAD: f32 = 80.0;
/// Pictures of storeys that are kept.
const KEPT: usize = 4;
/// Rows of a picture made at once where there is no thread.
const ROWS_AT_ONCE: usize = 64;
/// The least light on a floor, of 255: one in the dark would look like no floor.
const LEAST_LIGHT: u8 = 40;
/// Texels of a texture that become one.
const BLOCK: usize = 8;

/// Where the picture lies: its corner with the least `x` and the greatest `y`, and its sides.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Frame {
    corner: Vec2,
    sides: Vec2,
}

impl Frame {
    pub fn uv(&self, at: [f32; 2]) -> [f32; 2] {
        let from = Vec2::from_array(at) - self.corner;
        [from.x / self.sides.x, -from.y / self.sides.y]
    }

    pub fn middle(&self) -> Vec2 {
        self.corner + Vec2::new(self.sides.x, -self.sides.y) * 0.5
    }

    pub fn half(&self) -> Vec2 {
        self.sides * 0.5
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Floor {
    z: i16,
    color: [u8; 3],
}

/// All floors of a map over each other, texel by texel.
#[derive(Debug, Default)]
struct Floors {
    frame: Frame,
    size: [usize; 2],
    /// Where the floors of each texel begin in `all`, and the end.
    starts: Vec<u32>,
    all: Vec<Floor>,
}

/// A texture in blocks: the colour of each, `None` for a hole.
struct Small {
    size: [usize; 2],
    blocks: Vec<Option<[u8; 3]>>,
}

impl Small {
    fn of(texture: &DecodedTexture) -> Self {
        let (w, h) = (texture.width as usize, texture.height as usize);
        let size = [w.div_ceil(BLOCK).max(1), h.div_ceil(BLOCK).max(1)];
        let texels = texture.rgba.as_chunks::<4>().0;
        let block = |bx: usize, by: usize| {
            let (mut sum, mut full, mut count) = ([0u32; 3], 0, 0);
            for y in by * BLOCK..((by + 1) * BLOCK).min(h) {
                for x in bx * BLOCK..((bx + 1) * BLOCK).min(w) {
                    let Some(&[r, g, b, a]) = texels.get(y * w + x) else {
                        continue;
                    };
                    count += 1;
                    if a >= 128 {
                        full += 1;
                        for (s, c) in sum.iter_mut().zip([r, g, b]) {
                            *s += u32::from(c);
                        }
                    }
                }
            }
            (full * 3 > count).then(|| sum.map(|s| (s / full) as u8))
        };
        let blocks = (0..size[1])
            .flat_map(|y| (0..size[0]).map(move |x| (x, y)))
            .map(|(x, y)| block(x, y))
            .collect();
        Self { size, blocks }
    }

    fn at(&self, uv: Vec2) -> Option<[u8; 3]> {
        let index = |v: f32, n: usize| (((v - v.floor()) * n as f32) as usize).min(n - 1);
        let (x, y) = (index(uv.x, self.size[0]), index(uv.y, self.size[1]));
        self.blocks.get(y * self.size[0] + x).copied().flatten()
    }
}

/// Where brush entities stand, by their models, and `None` for those that go about.
fn stands(map: &BspMap) -> HashMap<usize, Option<Vec3>> {
    let mut out = HashMap::new();
    for entity in &map.entities {
        let model = entity.get("model").and_then(|m| m.strip_prefix('*'));
        let Some(model) = model.and_then(|m| m.parse().ok()) else {
            continue;
        };
        let class = entity.classname();
        let moves = ["func_door", "func_train", "func_tracktrain", "func_vehicle"]
            .iter()
            .any(|c| class.starts_with(c));
        let origin = entity.get_vec3("origin").unwrap_or(Vec3::ZERO);
        let origin = Some(origin).filter(|o| !moves && o.is_finite());
        out.entry(model).or_insert(origin);
    }
    out
}

struct Corner {
    at: Vec3,
    uv: Vec2,
    light: Vec2,
}

impl Floors {
    /// `None` for a map without floors, or one that would cost too much.
    fn of(map: &BspMap) -> Option<Self> {
        let stands = stands(map);
        let mut pieces = Vec::new();
        for batch in &map.batches {
            if batch.render_mode == RenderMode::Additive {
                continue;
            }
            let shift = match batch.model_index {
                0 => Vec3::ZERO,
                model => match stands.get(&model) {
                    Some(Some(origin)) => *origin,
                    Some(None) => continue,
                    None => Vec3::ZERO,
                },
            };
            let first = batch.first_index as usize;
            let indices = map
                .render_indices
                .get(first..first + batch.index_count as usize)
                .unwrap_or_default();
            for corners in indices.as_chunks::<3>().0 {
                let Some(corners) = corners
                    .iter()
                    .map(|i| map.render_vertices.get(*i as usize))
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                let vertex = corners[0];
                let hidden = vertex.alpha < 0.3
                    || vertex.flags & SURF_FLAG_WATER_BACK != 0
                    || vertex.normal[2] < LEAST_SLOPE;
                let finite = |v: &&&_| {
                    let v: &cs_assets::bsp::BspVertex = v;
                    v.position.iter().all(|c| c.is_finite())
                };
                if hidden || corners.iter().filter(finite).count() < 3 {
                    continue;
                }
                let lit = vertex.flags & SURF_FLAG_NO_LIGHTMAP == 0;
                let corner = |i: usize| Corner {
                    at: Vec3::from_array(corners[i].position) + shift,
                    uv: Vec2::from_array(corners[i].uv),
                    light: Vec2::from_array(corners[i].lm_uv),
                };
                let corners = [corner(0), corner(1), corner(2)];
                pieces.push((batch.texture_index, lit, corners));
            }
        }
        let points = || pieces.iter().flat_map(|(.., c)| c).map(|c| c.at.truncate());
        let min = points().reduce(Vec2::min)?;
        let max = points().reduce(Vec2::max)?;
        let sides = (max - min).max(Vec2::splat(FINEST * 4.0));
        let texel = (sides.x * sides.y / TEXELS)
            .sqrt()
            .max(FINEST)
            .max(sides.max_element() / SIDE);
        let size = [sides.x, sides.y].map(|s| (s / texel).ceil().max(1.0) as usize);
        let mut out = Self {
            frame: Frame {
                corner: Vec2::new(min.x, max.y),
                sides: Vec2::new(size[0] as f32, size[1] as f32) * texel,
            },
            size,
            ..Self::default()
        };
        let mut textures: HashMap<usize, Option<Small>> = HashMap::new();
        let mut looks = 0;
        let mut found: Vec<(u32, Floor)> = Vec::new();
        for (texture, lit, corners) in &pieces {
            let small = textures
                .entry(*texture)
                .or_insert_with(|| map.textures.get(*texture).map(Small::of));
            let Some(small) = small else {
                continue;
            };
            // A map made without light is bright everywhere.
            let light = Some(&map.lightmap_atlas).filter(|a| *lit && !a.rgba.is_empty());
            let color = |uv: Vec2, lm: Vec2| {
                let color = small.at(uv)?;
                let Some(atlas) = light else {
                    return Some(color);
                };
                let texel = |v: f32, n: u32| ((v * n as f32) as usize).min(n as usize - 1);
                let (x, y) = (texel(lm.x, atlas.width), texel(lm.y, atlas.height));
                let at = (y * atlas.width as usize + x) * 4;
                let light = atlas.rgba.get(at..at + 3)?;
                let light = |i: usize| u16::from(light[i].max(LEAST_LIGHT));
                let lit = |i: usize| (u16::from(color[i]) * light(i) / 255) as u8;
                Some([lit(0), lit(1), lit(2)])
            };
            out.lay(corners, texel, &mut looks, |cell, z, uv, lm| {
                if let Some(color) = color(uv, lm) {
                    let z = z.clamp(-32_000.0, 32_000.0) as i16;
                    found.push((cell as u32, Floor { z, color }));
                }
            });
            if looks > MOST_LOOKS || found.len() > MOST_FLOORS {
                return None;
            }
        }
        out.sort(found);
        Some(out)
    }

    /// Tells the texels whose middle is in a triangle.
    fn lay(
        &self,
        corners: &[Corner; 3],
        texel: f32,
        looks: &mut u64,
        mut put: impl FnMut(usize, f32, Vec2, Vec2),
    ) {
        let [a, b, c] = corners.each_ref().map(|c| {
            let from = c.at.truncate() - self.frame.corner;
            Vec2::new(from.x, -from.y) / texel - 0.5
        });
        let (ab, ac) = (b - a, c - a);
        let area = ab.perp_dot(ac);
        if area.abs() < 1e-4 {
            return;
        }
        let range = |axis: usize| {
            let least = a[axis].min(b[axis]).min(c[axis]).ceil().max(0.0) as usize;
            let most = a[axis].max(b[axis]).max(c[axis]).floor();
            least..(most + 1.0).max(0.0) as usize
        };
        let columns = range(0).start..range(0).end.min(self.size[0]);
        for y in range(1).start..range(1).end.min(self.size[1]) {
            *looks += columns.len() as u64;
            for x in columns.clone() {
                let from = Vec2::new(x as f32, y as f32) - a;
                // The parts of `b` and `c`, with a little over the edge against gaps.
                let (s, t) = (from.perp_dot(ac) / area, ab.perp_dot(from) / area);
                if s < -1e-4 || t < -1e-4 || s + t > 1.0002 {
                    continue;
                }
                let mix = |v: [Vec2; 3]| v[0] + (v[1] - v[0]) * s + (v[2] - v[0]) * t;
                let z = corners.each_ref().map(|c| c.at.z);
                put(
                    y * self.size[0] + x,
                    z[0] + (z[1] - z[0]) * s + (z[2] - z[0]) * t,
                    mix(corners.each_ref().map(|c| c.uv)),
                    mix(corners.each_ref().map(|c| c.light)),
                );
            }
        }
    }

    fn sort(&mut self, found: Vec<(u32, Floor)>) {
        let cells = self.size[0] * self.size[1];
        let mut starts = vec![0u32; cells + 1];
        for (cell, _) in &found {
            starts[*cell as usize + 1] += 1;
        }
        for i in 0..cells {
            starts[i + 1] += starts[i];
        }
        let empty = Floor {
            z: 0,
            color: [0; 3],
        };
        self.all = vec![empty; found.len()];
        let mut next = starts.clone();
        for (cell, floor) in found {
            let at = &mut next[cell as usize];
            self.all[*at as usize] = floor;
            *at += 1;
        }
        self.starts = starts;
    }

    /// The floor a player with their feet at `feet` has on their map: the highest that is not over
    /// their head, else the lowest there is.
    fn seen(&self, cell: usize, feet: f32) -> Option<Floor> {
        let (from, to) = (self.starts[cell] as usize, self.starts[cell + 1] as usize);
        let floors = &self.all[from..to];
        let head = (feet + HEAD).clamp(-32_768.0, 32_767.0) as i16;
        let under = floors.iter().filter(|f| f.z <= head).max_by_key(|f| f.z);
        under.or_else(|| floors.iter().min_by_key(|f| f.z)).copied()
    }

    /// A row of the picture for a storey.
    fn row(&self, y: usize, storey: i32, out: &mut Vec<Color32>) {
        let feet = storey as f32 * STOREY;
        for x in 0..self.size[0] {
            let floor = self.seen(y * self.size[0] + x, feet);
            out.push(floor.map_or(Color32::TRANSPARENT, |floor| {
                let below = feet - f32::from(floor.z);
                // The deeper the darker, and what is over the head too.
                let light = if below < -HEAD {
                    0.6
                } else {
                    1.0 - ((below - 64.0) / 1200.0).clamp(0.0, 0.62)
                };
                let [r, g, b] = floor.color.map(|c| {
                    // The light of the game is dark for a picture this small.
                    let c = (f32::from(c) / 255.0).powf(0.72);
                    (c * light * 255.0) as u8
                });
                Color32::from_rgb(r, g, b)
            }));
        }
    }
}

/// A picture on its way.
struct Sheet {
    storey: i32,
    texels: Vec<Color32>,
}

impl Sheet {
    /// The next rows; tells whether it is ready.
    fn go_on(&mut self, floors: &Floors, rows: usize) -> bool {
        let [width, height] = floors.size;
        let done = self.texels.len() / width;
        for y in done..(done + rows).min(height) {
            floors.row(y, self.storey, &mut self.texels);
        }
        self.texels.len() == width * height
    }
}

struct Ready {
    storey: i32,
    frame: Frame,
    image: ColorImage,
    edges: Edges,
}

enum Worker {
    Thread {
        ask: Sender<i32>,
        /// Ends without an answer when the map has no picture.
        ready: Receiver<Ready>,
    },
    Here {
        floors: Floors,
        sheet: Option<Sheet>,
    },
    /// The map gets no picture.
    None,
}

impl Worker {
    fn beside(map: Arc<BspMap>) -> Self {
        let (ask, asked) = channel::<i32>();
        let (tell, ready) = channel();
        let work = move || {
            let floors = Floors::of(&map);
            drop(map);
            let Some(floors) = floors else {
                return;
            };
            while let Ok(storey) = asked.recv() {
                let mut sheet = Sheet {
                    storey,
                    texels: Vec::with_capacity(floors.size[0] * floors.size[1]),
                };
                while !sheet.go_on(&floors, ROWS_AT_ONCE) {}
                if tell.send(ready_sheet(&floors, sheet)).is_err() {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("map picture".into());
        match thread.spawn(work) {
            Ok(_) => Self::Thread { ask, ready },
            Err(_) => Self::None,
        }
    }

    fn here(map: &BspMap) -> Self {
        Floors::of(map).map_or(Self::None, |floors| Self::Here {
            floors,
            sheet: None,
        })
    }

    fn ask(&mut self, storey: i32) {
        match self {
            Self::Thread { ask, .. } => _ = ask.send(storey),
            Self::Here { sheet, .. } => {
                *sheet = Some(Sheet {
                    storey,
                    texels: Vec::new(),
                });
            }
            Self::None => {}
        }
    }

    fn take(&mut self) -> Option<Ready> {
        match self {
            Self::Thread { ready, .. } => match ready.try_recv() {
                Ok(ready) => Some(ready),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    *self = Self::None;
                    None
                }
            },
            Self::Here { floors, sheet } => {
                let done = sheet.as_mut()?.go_on(floors, ROWS_AT_ONCE);
                let sheet = sheet.take_if(|_| done)?;
                Some(ready_sheet(floors, sheet))
            }
            Self::None => None,
        }
    }
}

fn ready_sheet(floors: &Floors, sheet: Sheet) -> Ready {
    let full = sheet.texels.iter().map(|t| t.a() > 0).collect();
    Ready {
        storey: sheet.storey,
        frame: floors.frame,
        edges: Edges::of(floors.size, full, |at| floors.frame.uv(at)),
        image: ColorImage::new(floors.size, sheet.texels),
    }
}

/// The picture of a map for the storey of the player, a moment late.
pub(super) struct Plan {
    worker: Worker,
    /// The storey the worker is at.
    asked: Option<i32>,
    /// The last ones, the newest at the end.
    kept: Vec<(i32, TextureHandle, Edges)>,
    frame: Frame,
}

impl Plan {
    pub fn of(map: &Arc<BspMap>) -> Self {
        Self::new(if cfg!(target_arch = "wasm32") {
            Worker::here(map)
        } else {
            Worker::beside(map.clone())
        })
    }

    fn new(worker: Worker) -> Self {
        Self {
            worker,
            asked: None,
            kept: Vec::new(),
            frame: Frame::default(),
        }
    }

    /// The map is too large or has nothing to stand on.
    pub fn is_none(&self) -> bool {
        matches!(self.worker, Worker::None)
    }

    /// Asks for the storey of the player, whose feet are at `feet`.
    pub fn step(&mut self, ctx: &egui::Context, feet: f32) {
        if let Some(ready) = self.worker.take() {
            self.asked = None;
            self.frame = ready.frame;
            if self.kept.len() >= KEPT {
                drop(self.kept.remove(0));
            }
            let texture = ctx.load_texture("cs16_radar_plan", ready.image, TextureOptions::LINEAR);
            self.kept.push((ready.storey, texture, ready.edges));
        }
        if self.asked.is_some() || !feet.is_finite() {
            return;
        }
        let is_on = |storey: i32| SAME_STOREY.contains(&(feet - storey as f32 * STOREY));
        if self.kept.last().is_some_and(|(storey, ..)| is_on(*storey)) {
            return;
        }
        let storey = (feet / STOREY).round() as i32;
        if let Some(at) = self.kept.iter().position(|(s, ..)| *s == storey) {
            let kept = self.kept.remove(at);
            self.kept.push(kept);
        } else {
            self.asked = Some(storey);
            self.worker.ask(storey);
        }
    }

    pub fn picture(&self) -> Option<(&TextureHandle, Frame, &Edges)> {
        let kept = self.kept.last();
        kept.map(|(_, texture, edges)| (texture, self.frame, edges))
    }
}

#[cfg(test)]
mod tests {
    use cs_assets::bsp::{BspVertex, RenderBatch};

    use super::*;

    const RED: [u8; 3] = [200, 0, 0];
    const GREEN: [u8; 3] = [0, 200, 0];

    /// The least and greatest corner, the height and the colour of a level floor.
    type LevelFloor = ([f32; 2], [f32; 2], f32, [u8; 3]);

    fn floors_map(floors: &[LevelFloor]) -> BspMap {
        let mut map = crate::view::tests::slab_bsp(5000.0, 5100.0);
        map.textures.clear();
        for (i, (min, max, z, [r, g, b])) in floors.iter().enumerate() {
            map.textures.push(DecodedTexture {
                name: "floor".into(),
                width: 16,
                height: 16,
                rgba: [*r, *g, *b, 255].repeat(256),
                alpha_test: false,
            });
            let first = map.render_vertices.len() as u32;
            let corners = [[0, 0], [1, 0], [1, 1], [0, 1]];
            map.render_vertices.extend(corners.map(|[x, y]| BspVertex {
                position: [[min[0], max[0]][x], [min[1], max[1]][y], *z],
                normal: [0.0, 0.0, 1.0],
                uv: [0.0; 2],
                lm_uv: [0.0; 2],
                alpha: 1.0,
                flags: SURF_FLAG_NO_LIGHTMAP,
            }));
            map.batches.push(RenderBatch {
                texture_index: i,
                render_mode: RenderMode::Normal,
                model_index: 0,
                first_index: map.render_indices.len() as u32,
                index_count: 6,
                water_fog: None,
            });
            let quad = [0, 1, 2, 0, 2, 3].map(|i| first + i);
            map.render_indices.extend(quad);
        }
        map
    }

    /// The colour of the picture at a place for a player whose feet are at `feet`.
    fn color_at(floors: &Floors, at: [f32; 2], feet: f32) -> [u8; 4] {
        let [u, v] = floors.frame.uv(at);
        let [w, h] = floors.size;
        let storey = (feet / STOREY).round() as i32;
        let mut row = Vec::new();
        floors.row((v * h as f32) as usize, storey, &mut row);
        row[(u * w as f32) as usize].to_array()
    }

    fn is_like(color: [u8; 4], wanted: [u8; 3]) -> bool {
        let strongest = |c: &[u8]| (0..3).max_by_key(|i| c[*i]);
        color[3] == 255 && strongest(&color[..3]) == strongest(&wanted)
    }

    #[test]
    fn a_tower_shows_the_storey_the_player_is_on() {
        let map = floors_map(&[
            ([-500.0, -500.0], [500.0, 500.0], 0.0, RED),
            ([0.0, -500.0], [500.0, 500.0], 600.0, GREEN),
        ]);
        let floors = Floors::of(&map).expect("a picture");
        let (left, right) = ([-250.0, 100.0], [250.0, 100.0]);
        assert!(
            is_like(color_at(&floors, right, 0.0), RED),
            "below the roof"
        );
        assert!(is_like(color_at(&floors, left, 0.0), RED));
        assert!(is_like(color_at(&floors, right, 600.0), GREEN), "on top");
        let deep = color_at(&floors, left, 600.0);
        assert!(is_like(deep, RED));
        assert!(
            deep[0] < color_at(&floors, left, 0.0)[0],
            "darker far below"
        );
        // A step over the head is not the floor yet.
        assert!(is_like(color_at(&floors, right, 480.0), RED));
    }

    #[test]
    fn a_floor_in_the_dark_is_still_a_floor() {
        let mut map = floors_map(&[([-500.0, -500.0], [500.0, 500.0], 0.0, [200; 3])]);
        for vertex in &mut map.render_vertices {
            vertex.flags = 0;
        }
        let mut seen = |light: &[u8]| {
            let side = u32::from(!light.is_empty());
            let atlas = &mut map.lightmap_atlas;
            (atlas.width, atlas.height, atlas.rgba) = (side, side, light.to_vec());
            let floors = Floors::of(&map).expect("a picture");
            let [r, .., a] = color_at(&floors, [0.0, 0.0], 0.0);
            assert_eq!(a, 255);
            r
        };
        let (dark, lit, no_light) = (seen(&[0; 4]), seen(&[255; 4]), seen(&[]));
        assert!((40..90).contains(&dark), "{dark}");
        assert!(lit > 180 && no_light == lit, "{lit} {no_light}");
    }

    #[test]
    fn the_picture_lies_where_the_floors_are() {
        let map = floors_map(&[([-3000.0, 1000.0], [5000.0, 2000.0], 0.0, RED)]);
        let floors = Floors::of(&map).expect("a picture");
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 0.03;
        assert!(near(floors.frame.uv([-3000.0, 2000.0]), [0.0, 0.0]));
        assert!(near(floors.frame.uv([5000.0, 1000.0]), [1.0, 1.0]));
        assert!(floors.size[0] <= SIDE as usize && floors.size[0] > floors.size[1]);
        let whole = floors.all.len() as f32 / (floors.size[0] * floors.size[1]) as f32;
        assert!(whole > 0.97, "no gaps: {whole}");
    }

    #[test]
    fn strange_maps_do_not_harm() {
        assert!(Floors::of(&floors_map(&[])).is_none(), "no floor at all");
        let tiny = floors_map(&[([0.0, 0.0], [8.0, 8.0], 0.0, RED)]);
        assert!(Floors::of(&tiny).is_some());
        let mut broken = floors_map(&[([0.0, 0.0], [64.0, 64.0], 0.0, RED); 3]);
        broken.render_vertices[0].position[0] = f32::NAN;
        broken.render_vertices[4].uv = [f32::INFINITY, f32::NAN];
        broken.batches[1].texture_index = 77;
        broken.batches[2].index_count = 9000;
        _ = Floors::of(&broken);
        // As large as the numbers go, floor over floor.
        let floor = ([-32_000.0, -32_000.0], [32_000.0, 32_000.0], 0.0, RED);
        let huge = floors_map(&[floor; 40]);
        assert!(Floors::of(&huge).is_none(), "too much work");
        let large = Floors::of(&floors_map(&[floor])).expect("one is not");
        assert!(large.size[0] * large.size[1] <= 1_100_000);
    }

    #[test]
    fn a_new_picture_is_made_only_on_another_storey() {
        let map = Arc::new(floors_map(&[
            ([-500.0, -500.0], [500.0, 500.0], 0.0, RED),
            ([0.0, -500.0], [500.0, 500.0], 600.0, GREEN),
        ]));
        let ctx = egui::Context::default();
        for worker in [Worker::here(&map), Worker::beside(map.clone())] {
            let mut plan = Plan::new(worker);
            let mut walk = |feet: f32| {
                for _ in 0..2000 {
                    plan.step(&ctx, feet);
                    if plan.asked.is_none() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                let (texture, ..) = plan.picture().expect("a picture");
                (texture.id(), plan.kept.len())
            };
            let (ground, _) = walk(0.0);
            assert_eq!(walk(45.0), (ground, 1), "a jump");
            assert_eq!(walk(-20.0), (ground, 1));
            let (top, count) = walk(600.0);
            assert!(top != ground && count == 2);
            assert_eq!(walk(0.0), (ground, 2), "it is still there");
            for storey in 0u8..12 {
                walk(f32::from(storey) * 100.0);
            }
            assert_eq!(walk(0.0).1, KEPT);
        }
    }

    #[test]
    fn a_map_without_a_picture_says_so() {
        let ctx = egui::Context::default();
        let mut plan = Plan::of(&Arc::new(floors_map(&[])));
        for _ in 0..2000 {
            plan.step(&ctx, 0.0);
            if plan.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(plan.is_none() && plan.picture().is_none());
    }
}
