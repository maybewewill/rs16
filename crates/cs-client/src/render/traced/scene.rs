//! A map on the graphics card, ready to be lit by rays. Made once for each map, on a thread of its
//! own.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use cs_assets::bsp::{BspMap, LIGHTMAP_ATLAS_SIZE};
use cs_assets::gamma::{GammaTables, build_lightmap_pixel, lightstyle_f32_to_scale};
use cs_assets::materials::MaterialTable;
use cs_assets::scheme::SkyboxTextures;
use glam::{IVec3, Vec2, Vec3};
use wgpu::util::DeviceExt;

use super::accel::{Cells, Light, NONE, Probe, fit, luxels, pack};
use super::live::Trouble;
use super::world::{GROUPS, World};

/// `Params` of `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Params {
    pub inv_view_proj: [[f32; 4]; 4],
    pub eye: [f32; 4],
    pub size: [u32; 4],
    pub tile: [u32; 4],
    pub counts: [u32; 4],
    pub sun_dir: [f32; 4],
    pub cell_min: [f32; 4],
    pub cell_dim: [u32; 4],
    pub haze: [f32; 4],
    pub water: [f32; 4],
    pub group: [[f32; 4]; GROUPS],
}

/// Everything needed to make a [`Scene`], owned: it goes to another thread.
pub struct Input {
    pub map: BspMap,
    pub sky: SkyboxTextures,
    pub materials: MaterialTable,
    /// How bright the light styles are now.
    pub styles: [f32; 64],
}

pub struct Scene {
    pub params: Params,
    /// Bindings 1 to 8 of group 0.
    pub fixed: Vec<wgpu::Buffer>,
    /// Places of the light kept on the walls, where each triangle finds its part, and the light.
    pub luxels: wgpu::Buffer,
    pub spots: wgpu::Buffer,
    pub kept: wgpu::Buffer,
    places: Vec<[f32; 12]>,
    pub luxel_count: u32,
    pub triangles: u32,
    pub atlas_width: u32,
    /// The light style of each kind of light.
    pub styles: Vec<usize>,
    /// How bright it is with the style at 1.
    pub strength: Vec<Vec3>,
    /// See [`World::night`].
    pub night: f32,
    /// Places of the map with the light its compiler gave them.
    pub probes: Vec<Probe>,
}

pub fn storage(device: &wgpu::Device, label: &str, data: &[u8]) -> wgpu::Buffer {
    let empty = [0u8; 64];
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: if data.is_empty() { &empty } else { data },
        usage: wgpu::BufferUsages::STORAGE,
    })
}

pub fn blank(device: &wgpu::Device, label: &str, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(64),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// One uniform, then storage buffers; those in `written` can be written.
pub fn layout(device: &wgpu::Device, count: u32, written: &[u32]) -> wgpu::BindGroupLayout {
    let entries: Vec<_> = (0..count)
        .map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: if written.contains(&binding) {
                wgpu::ShaderStages::COMPUTE
            } else {
                wgpu::ShaderStages::all()
            },
            ty: wgpu::BindingType::Buffer {
                ty: if binding == 0 {
                    wgpu::BufferBindingType::Uniform
                } else {
                    wgpu::BufferBindingType::Storage {
                        read_only: !written.contains(&binding),
                    }
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("traced light"),
        entries: &entries,
    })
}

pub fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource<'_>],
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("traced light"),
        layout,
        entries: &entries,
    })
}

pub fn uniform(device: &wgpu::Device, bytes: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("traced light"),
        contents: bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

fn luminance(v: Vec3) -> f32 {
    v.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// How bright each kind of light is, so that the traced light on the walls comes near to the light
/// the map compiler left there.
struct Fit<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    world: &'a World,
    lights: &'a [Light],
    cells: &'a Cells,
    params: Params,
    fixed: &'a [wgpu::Buffer],
}

impl Fit<'_> {
    const PROBES: usize = 3000;
    const ROUNDS: u32 = 96;
    const SAMPLES: u32 = 4;
    const BOUNCES: u32 = 5;

    fn run(mut self, map: &BspMap) -> Option<Fitted> {
        let (device, n) = (self.device, self.world.groups.len());
        let probes = luxels(map, Self::PROBES, &self.world.bright);
        if probes.len() < 16 {
            return None;
        }
        let list: Vec<f32> = probes
            .iter()
            .flat_map(|p| [p.at.extend(0.0).to_array(), p.normal.extend(0.0).to_array()].concat())
            .collect();
        // Every group is as important as the next, whatever its size.
        let mut sum = vec![0.0f32; n];
        for l in self.lights {
            sum[l.group] += l.power.element_sum();
        }
        let own = |g: usize| sum[g] > 0.0;
        let share = |g: usize| Vec3::splat(if own(g) { 1.0 / sum[g] } else { 0.0 });
        let table = self.cells.table(self.lights, &share);
        let table = storage(device, "lamp chances", bytemuck::cast_slice(&table));
        let sums = blank(device, "lamp fit", (probes.len() * n * 16) as u64);
        let list = storage(device, "lamp fit", bytemuck::cast_slice(&list));
        let own = layout(device, 11, &[9]);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("path tracer"),
            source: wgpu::ShaderSource::Wgsl(super::PATH_SHADER.into()),
        });
        let pipeline = super::live::pipeline(device, &[&own], &module, "calibrate", &[]);
        self.params.group = [[1.0; 4]; GROUPS];
        self.params.tile[3] = Self::BOUNCES;
        self.params.size[3] = Self::SAMPLES;
        for round in 0..Self::ROUNDS {
            self.params.size[2] = round * Self::SAMPLES;
            for first in (0..probes.len() as u32).step_by(1024) {
                self.params.tile[2] = first;
                let params = uniform(device, bytemuck::bytes_of(&self.params));
                let all: Vec<_> = std::iter::once(&params)
                    .chain(self.fixed)
                    .chain([&table, &sums, &list])
                    .map(|b| b.as_entire_binding())
                    .collect();
                let group = bind(device, &own, &all);
                let mut encoder = device.create_command_encoder(&Default::default());
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, &group, &[]);
                    pass.dispatch_workgroups(1024 / 64, 1, 1);
                }
                let at = self.queue.submit([encoder.finish()]);
                // One small piece after the other: the game goes on drawing between them.
                wait(device, at)?;
            }
        }
        let got = read(device, self.queue, &sums)?;
        let part = std::f32::consts::PI / (Self::ROUNDS * Self::SAMPLES) as f32;
        // Each bounce gives a wall no more than the brightness of the painted lamp, and white rooms
        // come near that. A driver that got the shader wrong has counted every lamp many times.
        let most = (1 + Self::BOUNCES) as f32 * 1.2;
        let painted = |g: &usize| *g > 1 && !self.world.groups[*g].name.starts_with('(');
        let too_much = got
            .chunks(n)
            .filter(|of| (0..n).filter(painted).any(|g| of[g][1] * part > most));
        if too_much.count() > 2 {
            return None;
        }
        let mut strength = vec![Vec3::ZERO; n];
        let steady = |i: &usize| probes[*i].style == 0;
        let there: Vec<_> = (0..probes.len()).filter(steady).collect();
        let no_sun = self.world.sun_color == Vec3::ZERO;
        let known = |&g: &usize| self.world.groups[g].style == 0 && !(g == 0 && no_sun);
        let groups: Vec<_> = (0..n).filter(known).collect();
        let clipped: Vec<bool> = there.iter().map(|&i| probes[i].clipped).collect();
        for c in 0..3 {
            let row = |&i: &usize| {
                let known = groups.iter().map(|g| got[i * n + g][c] * part);
                // What no known lamp explains.
                known.chain([1.0]).collect()
            };
            let rows: Vec<Vec<f32>> = there.iter().map(row).collect();
            let want: Vec<f32> = there.iter().map(|&i| probes[i].baked[c]).collect();
            for (&g, x) in groups.iter().zip(fit(&rows, &want, &clipped)) {
                strength[g][c] = x;
            }
        }
        // Places in the sun tell how strong it is. The dark ones may be lit by something unknown,
        // which the fit would take for its bounces.
        let in_sun: Vec<_> = there
            .iter()
            .map(|&i| (luminance(Vec3::from_slice(&got[i * n])) * part, &probes[i]))
            .filter(|(unit, _)| *unit > 0.3)
            .collect();
        let mut sun_seen = None;
        if in_sun.len() >= 16 {
            let seen = middle_ratio(in_sun.iter().map(|(u, p)| (*u, luminance(p.baked))));
            let is = luminance(strength[0]);
            tracing::debug!(
                "sun {is} by the fit, {seen} by {} places in it",
                in_sun.len()
            );
            strength[0] *= (2.0 * seen / is.max(1e-6)).min(1.0);
            sun_seen = Some(seen);
        }
        // Lights that can be switched have a layer of the map for themselves, so each place tells
        // how strong the lamp is that gives most of it.
        let mut told: Vec<Vec<[Vec3; 2]>> = vec![Vec::new(); n];
        for (i, p) in probes.iter().enumerate().filter(|p| p.1.style != 0) {
            let unit = |g: usize| Vec3::from_slice(&got[i * n + g]) * part;
            let same = (0..n).filter(|&g| self.world.groups[g].style == p.style);
            let most = same.max_by(|&a, &b| luminance(unit(a)).total_cmp(&luminance(unit(b))));
            if let Some(g) = most.filter(|_| !p.clipped) {
                told[g].push([unit(g), p.baked]);
            }
        }
        for (s, places) in strength.iter_mut().zip(&told) {
            for c in 0..3 {
                s[c] = s[c].max(middle_ratio(places.iter().map(|v| (v[0][c], v[1][c]))));
            }
        }
        Some(Fitted {
            strength,
            sun_seen,
            probes,
            light: got.iter().map(|v| Vec3::from_slice(v) * part).collect(),
        })
    }
}

/// `is / unit` for the middle of all light: half of the units belong to places that say more.
fn middle_ratio(places: impl Iterator<Item = (f32, f32)>) -> f32 {
    let mut all: Vec<_> = places.filter(|p| p.0 > 1e-6).collect();
    all.sort_by(|a, b| (a.1 / a.0).total_cmp(&(b.1 / b.0)));
    let half = all.iter().map(|p| p.0).sum::<f32>() * 0.5;
    let mut sum = 0.0;
    for (unit, is) in all {
        sum += unit;
        if sum >= half {
            return is / unit;
        }
    }
    0.0
}

struct Fitted {
    strength: Vec<Vec3>,
    /// How strong the sun is by the places in it alone.
    sun_seen: Option<f32>,
    probes: Vec<Probe>,
    /// For every probe what a unit of each group gives there.
    light: Vec<Vec3>,
}

/// Where the map is bright and the known lights leave it dark.
fn tell_unexplained(world: &World, fitted: &Fitted, strength: &[Vec3]) {
    let probes = &fitted.probes;
    let traced = fitted.light.chunks(world.groups.len()).zip(probes);
    let traced = traced.map(|(light, p)| {
        let lamps = world.groups.iter().zip(light).zip(strength);
        let lit = lamps.filter(|((g, _), _)| g.style == p.style);
        lit.map(|((_, l), s)| *l * *s).sum::<Vec3>()
    });
    let mut places: HashMap<(usize, IVec3), (u32, Vec3, Vec3, Vec3)> = HashMap::new();
    let mut count = 0;
    for (p, t) in probes.iter().zip(traced) {
        let is = luminance(p.baked);
        if is < 0.015 || luminance(t) > is * 0.25 {
            continue;
        }
        count += 1;
        let cell = (p.at / 384.0).floor().as_ivec3();
        let (n, at, baked, got) = places.entry((p.style, cell)).or_default();
        *n += 1;
        *at += p.at;
        *baked += p.baked;
        *got += t;
    }
    tracing::debug!("unexplained light: {count} of {} places", probes.len());
    let mut places: Vec<_> = places.into_iter().collect();
    places.sort_by_key(|p| std::cmp::Reverse(p.1.0));
    for ((style, _), (n, at, baked, got)) in places.into_iter().take(12) {
        let k = n as f32;
        let (at, baked, got) = (at / k, baked / k, got / k);
        tracing::debug!("unexplained: {n} places, style {style}, near {at}, {baked} but {got}");
    }
}

pub fn wait(device: &wgpu::Device, at: wgpu::SubmissionIndex) -> Option<()> {
    let poll = wgpu::PollType::Wait {
        submission_index: Some(at),
        timeout: None,
    };
    device.poll(poll).ok().map(|_| ())
}

pub(super) fn read(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    from: &wgpu::Buffer,
) -> Option<Vec<[f32; 4]>> {
    read_part(device, queue, from, 0..from.size())
}

fn read_part(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    from: &wgpu::Buffer,
    part: std::ops::Range<u64>,
) -> Option<Vec<[f32; 4]>> {
    let size = part.end - part.start;
    let to = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("traced light"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(from, part.start, &to, 0, size);
    let at = queue.submit([encoder.finish()]);
    let (tell, told) = std::sync::mpsc::channel();
    to.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tell.send(r.is_ok());
    });
    wait(device, at)?;
    if !told.recv().ok()? {
        return None;
    }
    let view = to.slice(..).get_mapped_range().ok()?;
    Some(bytemuck::cast_slice(&view).to_vec())
}

/// Screens and signs are too small to show in the baked light, and old maps were built without
/// light from the sky though outdoors there always is some.
fn correct(world: &World, map: &BspMap, strength: &mut [Vec3], sun_seen: Option<f32>) {
    for (g, s) in world.groups.iter().zip(strength.iter_mut()) {
        if ["crt", "comp", "lock", "elev", "exit"]
            .iter()
            .any(|n| g.name.contains(n))
        {
            *s = Vec3::splat(s.element_sum() / 3.0).clamp(Vec3::splat(1.5), Vec3::splat(4.0));
        }
    }
    // The fit gives a lamp what the walls around it lack or have too much of: a white tube came
    // out blue on yellow walls. How strong it is stays as it was found.
    for (g, s) in world.groups.iter().zip(strength.iter_mut()).skip(2) {
        let color = if g.name.starts_with('(') {
            Vec3::ONE
        } else {
            lamp_color(map, &g.name)
        };
        *s = color * (luminance(*s) / luminance(color).max(1e-3));
    }
    let clear = world.sky_mean * std::f32::consts::PI;
    if world.sun_color == Vec3::ZERO {
        return;
    }
    if luminance(strength[0]) < 0.15 {
        // The fit can take the light of a sun for that of the sky. Some maps do have a faint one.
        let sun = sun_seen.unwrap_or(0.6).clamp(0.15, 0.6);
        strength[0] = world.sun_color / luminance(world.sun_color).max(1e-3) * sun;
    }
    // The fit cannot tell the yellow of a sun from the blue its sky never had: half way back to the
    // colour of a real one.
    let real = Vec3::new(1.0, 0.93, 0.8) * luminance(strength[0]) / 0.94;
    strength[0] = strength[0].lerp(real, 0.4);
    let least = 0.3 * luminance(strength[0]) / luminance(clear).max(1e-6);
    if luminance(strength[1]) < least {
        // The painted skies are more colourful than real ones: half of their colour is enough.
        let grey = Vec3::splat(luminance(clear)) / clear.max(Vec3::splat(1e-6));
        strength[1] = least * grey.powf(0.5);
    }
}

/// The map compiler wrote the light of a lamp on the lamp itself, not brighter than white.
pub fn lamp_color(map: &BspMap, name: &str) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for (i, face) in map.faces.iter().enumerate() {
        let tex = &map.texinfos[usize::from(face.texinfo)];
        let tex = map.textures.get(tex.miptex as usize);
        if !tex.is_some_and(|t| t.name.eq_ignore_ascii_case(name)) || face.styles[0] == 255 {
            continue;
        }
        let Some(shape) = map.face_shape(i) else {
            continue;
        };
        let [w, h] = [0, 1].map(|k| (shape.extents[k] / 16.0) as usize + 1);
        let at = face.lightmap_offset.max(0) as usize;
        let Some(light) = map.lighting.get(at..at + w * h * 3) else {
            continue;
        };
        for p in light.as_chunks::<3>().0 {
            sum += Vec3::from(p.map(|v| (f32::from(v) / 255.0).powf(1.2)));
        }
    }
    let top = sum.max_element();
    if top > 0.0 {
        (sum / top).max(Vec3::splat(0.05))
    } else {
        Vec3::ONE
    }
}

/// Without regard for how the map was compiled: the sun far above the sky, and lamps that light
/// what is around them.
fn as_real(world: &World, map: &BspMap, strength: &mut [Vec3]) {
    let clear = world.sky_mean * std::f32::consts::PI;
    if world.sun_color != Vec3::ZERO {
        let sun = luminance(strength[0]).max(0.4) * 2.4;
        let own = world.sun_color / luminance(world.sun_color).max(1e-3);
        let real = Vec3::new(1.0, 0.95, 0.76) / 0.95;
        strength[0] = own.lerp(real, 0.4) * sun;
        // A clear sky gives about a ninth of what the sun does.
        let light = clear / luminance(clear).max(1e-6) * sun / 9.0;
        let light = light.lerp(Vec3::splat(luminance(light)), 0.35);
        strength[1] = light / clear.max(Vec3::splat(1e-6));
    }
    for (g, s) in world.groups.iter().zip(strength.iter_mut()).skip(2) {
        if s.max_element() <= 0.0 && (g.guess || g.like.is_some()) {
            continue;
        }
        *s = if g.name.starts_with('(') {
            // The lamp has its colour already.
            Vec3::splat((luminance(*s) * 1.5).max(0.3))
        } else {
            let color = lamp_color(map, &g.name);
            // Little of a coloured lamp is left on a coloured wall.
            let least = 5.0 / luminance(color).max(0.2);
            color * (s.max_element() * 3.0).clamp(least, 60.0)
        };
    }
}

/// The original light on each place of the atlas, without that of lamps that are off now.
fn light_now(map: &BspMap, styles: &[f32; 64]) -> Vec<[u8; 3]> {
    let (width, height) = (map.lightmap_atlas.width, map.lightmap_atlas.height);
    let mut out = vec![[0; 3]; (width * height) as usize];
    let tables = GammaTables::default();
    let scale = tables.lightscale(false);
    for r in map.build_face_lightmap_rects() {
        let size = (r.width * r.height) as usize;
        for (i, at) in (0..size).zip(0u32..) {
            let mut sum = [0u32; 3];
            let layers = r.styles.iter().take_while(|s| **s != 255).enumerate();
            for (layer, &style) in layers {
                let from = r.lightmap_offset + (layer * size + i) * 3;
                let bright = styles.get(usize::from(style)).copied().unwrap_or(1.0);
                let bright = lightstyle_f32_to_scale(bright);
                for (s, v) in sum.iter_mut().zip(map.lighting.iter().skip(from)) {
                    *s += u32::from(*v) * bright;
                }
            }
            let place = (r.atlas_y + at / r.width) * width + r.atlas_x + at % r.width;
            if let Some(o) = out.get_mut(place as usize) {
                let [red, green, blue, _] = build_lightmap_pixel(sum, scale, &tables);
                *o = [red, green, blue];
            }
        }
    }
    out
}

/// Where the light kept on the walls lies: the places of the light atlas in the world, and for
/// every triangle its corners in the atlas.
fn places(world: &World, map: &BspMap) -> (Vec<[f32; 12]>, Vec<[u32; 8]>) {
    let (w, h) = (map.lightmap_atlas.width, map.lightmap_atlas.height);
    // For each place of the atlas the nearest triangle: how far outside, where, which way, and
    // the corners of its face.
    let none = (f32::MAX, Vec3::ZERO, Vec3::Z, [0.0; 4]);
    let mut best: Vec<(f32, Vec3, Vec3, [f32; 4])> = vec![none; (w * h) as usize];
    let mut spots = Vec::with_capacity(world.tris.len());
    // Which face each place belongs to: all triangles of a face share its places.
    let rects = map.build_face_lightmap_rects();
    let mut faces = vec![u32::MAX; (w * h) as usize];
    for (r, i) in rects.iter().zip(0..) {
        for y in r.atlas_y..(r.atlas_y + r.height).min(h) {
            for x in r.atlas_x..(r.atlas_x + r.width).min(w) {
                faces[(y * w + x) as usize] = i;
            }
        }
    }
    for t in &world.tris {
        let Some(lm) = t.lm else {
            spots.push([0; 8]);
            continue;
        };
        let c = lm.map(Vec2::from);
        let mid = ((c[0] + c[1] + c[2]) / 3.0).max(Vec2::ZERO);
        let face = faces
            .get((mid.y as u32 * w + mid.x as u32) as usize)
            .and_then(|&i| rects.get(i as usize));
        let (lo, hi) = if let Some(r) = face {
            let lo = Vec2::new(r.atlas_x as f32, r.atlas_y as f32);
            (lo, lo + Vec2::new(r.width as f32, r.height as f32) - 1.0)
        } else {
            let lo = c[0].min(c[1]).min(c[2]).floor().max(Vec2::ZERO);
            let hi = c[0].max(c[1]).max(c[2]).ceil() - 1.0;
            (lo, hi.min(Vec2::new(w as f32, h as f32) - 1.0).max(lo))
        };
        let (d1, d2) = (c[1] - c[0], c[2] - c[0]);
        let both = |v: Vec2| v.x as u32 | ((v.y as u32) << 16);
        let bits = |v: Vec2| [v.x.to_bits(), v.y.to_bits()];
        // An empty range means no light: a triangle of one place at the corner of the atlas.
        let [a, b, d] = [bits(c[0]), bits(d1), bits(d2)];
        spots.push([
            a[0],
            a[1],
            b[0],
            b[1],
            d[0],
            d[1],
            both(lo),
            both(hi).max(1),
        ]);
        let det = d1.perp_dot(d2);
        let normal = (t.p[1] - t.p[0])
            .cross(t.p[2] - t.p[0])
            .normalize_or(Vec3::Z);
        let middle = (t.p[0] + t.p[1] + t.p[2]) / 3.0;
        for y in lo.y as u32..=hi.y as u32 {
            for x in lo.x as u32..=hi.x as u32 {
                let at = Vec2::new(x as f32, y as f32) + 0.5 - c[0];
                let (u, v) = if det.abs() > 1e-9 {
                    (at.perp_dot(d2) / det, d1.perp_dot(at) / det)
                } else {
                    (1.0 / 3.0, 1.0 / 3.0)
                };
                // The nearest point of the triangle, roughly.
                let (mut a, mut b) = (u.max(0.0), v.max(0.0));
                if a + b > 1.0 {
                    (a, b) = (a / (a + b), b / (a + b));
                }
                let off = (d1 * (a - u) + d2 * (b - v)).length();
                let slot = &mut best[(y * w + x) as usize];
                if off < slot.0 {
                    let p = t.p[0] + (t.p[1] - t.p[0]) * a + (t.p[2] - t.p[0]) * b;
                    // Off the edge, where walls meet.
                    *slot = (
                        off,
                        p + (middle - p).clamp_length_max(1.0) + normal * 0.5,
                        normal,
                        [lo.x, lo.y, hi.x, hi.y],
                    );
                }
            }
        }
    }
    let luxels = best
        .iter()
        .enumerate()
        .filter(|(_, b)| b.0 < f32::MAX)
        .map(|(i, (_, p, n, face))| {
            let [a, b, c, d] = *face;
            [
                p.x,
                p.y,
                p.z,
                f32::from_bits(i as u32),
                n.x,
                n.y,
                n.z,
                0.0,
                a,
                b,
                c,
                d,
            ]
        })
        .collect();
    (luxels, spots)
}

/// Side of the boxes in which light is looked for that nobody explains.
const ROOM: f32 = 128.0;

/// What is kept for each place of the light map.
const PLACE_BYTES: u64 = 96;

/// The largest piece of memory that every map needs.
pub const LEAST_BUFFER: u64 = (LIGHTMAP_ATLAS_SIZE as u64).pow(2) * PLACE_BYTES;

impl Scene {
    /// Rooms that are lit in the map and stay dark with rays: the compiler of the map let light
    /// through a door or knew a lamp that the map does not tell of. Their walls give off a little
    /// light of their own, as much as the map says. False when there are none.
    pub fn explain(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        map: &BspMap,
        styles: &[f32; 64],
    ) -> Option<bool> {
        let atlas = &map.lightmap_atlas;
        let original = light_now(map, styles);
        // Of the bytes of a place the first 12 are its light.
        let mut light = Vec::with_capacity((atlas.width * atlas.height) as usize);
        let step = PLACE_BYTES << 18;
        for first in (0..self.kept.size()).step_by(step as usize) {
            let end = (first + step).min(self.kept.size());
            let got = read_part(device, queue, &self.kept, first..end)?;
            light.extend(
                got.iter()
                    .step_by(6)
                    .map(|v| luminance(Vec3::from_slice(v))),
            );
        }
        let texel = |p: &[f32; 12]| p[3].to_bits() as usize;
        let baked = |p: &[f32; 12]| {
            let px = original.get(texel(p))?;
            let c = Vec3::from([0, 1, 2].map(|c| f32::from(px[c]) / 255.0));
            // White places are lamps, or as good as.
            (px.iter().all(|v| *v < 250) && luminance(c * c) > 0.006).then_some(c)
        };
        let mut rooms: HashMap<IVec3, [u32; 2]> = HashMap::new();
        for p in &self.places {
            let Some(c) = baked(p) else { continue };
            let at = (Vec3::from_slice(p) / ROOM).floor().as_ivec3();
            let is = light.get(texel(p)).copied().unwrap_or(0.0) * std::f32::consts::PI;
            let room = rooms.entry(at).or_default();
            room[0] += 1;
            room[1] += u32::from(is < luminance(c * c) * 0.2);
        }
        let share = |at: IVec3| {
            let [all, dark] = rooms.get(&at).copied().filter(|r| r[0] >= 8)?;
            Some(((dark as f32 / all as f32 - 0.6) / 0.3).clamp(0.0, 1.0))
        };
        let mut lit = 0;
        for p in &mut self.places {
            let Some(c) = baked(p) else { continue };
            // Between the middles of the eight boxes around.
            let at = Vec3::from_slice(p) / ROOM - 0.5;
            let (base, part) = (at.floor(), at - at.floor());
            let (mut sum, mut all) = (0.0, 0.0);
            for k in 0..8 {
                let e = IVec3::new(k & 1, (k >> 1) & 1, k >> 2);
                let w = Vec3::select(e.cmpeq(IVec3::ONE), part, 1.0 - part);
                let w = w.x * w.y * w.z;
                if let Some(s) = share(base.as_ivec3() + e) {
                    sum += s * w;
                    all += w;
                }
            }
            // The highest byte stays below 127, so this is always a number.
            let much = (sum / f32::max(all, 1e-6) * 126.0) as u8;
            if much > 0 {
                lit += 1;
                let [r, g, b] = c.to_array().map(|v| (v * 255.0) as u8);
                p[7] = f32::from_bits(u32::from_le_bytes([r, g, b, much]));
            }
        }
        tracing::debug!(
            lit,
            of = self.places.len(),
            "places with light of their own"
        );
        if lit > 0 {
            queue.write_buffer(&self.luxels, 0, bytemuck::cast_slice(&self.places));
        }
        self.places = Vec::new();
        Some(lit > 0)
    }

    /// `most`: the lamps for the highest level, as strong as they would really be.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &Input,
        most: bool,
    ) -> Result<Self, Trouble> {
        let begin = std::time::Instant::now();
        let map = &input.map;
        let mut world = World::new();
        world.group("(sun)");
        world.group("(sky)");
        world.add_sky(&input.sky, map);
        world.add_map(map, &input.materials);
        world.add_lights(map);
        let named: Vec<Vec3> = world.suns.iter().map(|s| s.0).collect();
        if let Some(to_sun) = super::sun::find(map, &named, &world.bright) {
            world.to_sun = to_sun;
            if let Some(sun) = world.suns.iter().rev().find(|s| s.0 == to_sun) {
                world.sun_color = sun.1;
            }
        }
        let packed = pack(&mut world);
        let lights = &packed.lights;
        let cells = Cells::new(&world, lights.len(), 80.0, 6e6);
        if map.lighting.is_empty() {
            return Err("the map was made without light");
        }
        let atlas = &map.lightmap_atlas;
        let kept = u64::from(atlas.width) * u64::from(atlas.height) * PLACE_BYTES;
        let largest = [&packed.nodes, &packed.geo, &packed.attr, &world.texels]
            .map(|v| v.len() as u64 * 4)
            .into_iter()
            .fold(kept, u64::max);
        let limits = device.limits();
        if largest
            > limits
                .max_buffer_size
                .min(limits.max_storage_buffer_binding_size)
        {
            return Err("the graphics card cannot take a map of this size");
        }
        let mut fixed: Vec<wgpu::Buffer> = [
            &packed.nodes,
            &packed.geo,
            &packed.attr,
            &packed.mats,
            &world.texels,
            &world.surf,
            &packed.records,
        ]
        .map(|v| storage(device, "traced scene", bytemuck::cast_slice(v)))
        .into();
        let mut params = Params {
            inv_view_proj: Default::default(),
            eye: [0.0; 4],
            size: [0; 4],
            tile: [0; 4],
            counts: [
                lights.len() as u32,
                world.groups.len() as u32,
                world.sky_mat,
                0,
            ],
            sun_dir: world.to_sun.extend(0.6f32.to_radians().cos()).to_array(),
            cell_min: cells.min.extend(cells.size).to_array(),
            cell_dim: [cells.dim[0], cells.dim[1], cells.dim[2], 0],
            haze: [0.0, 0.55, 0.0, 1.0],
            water: [0.012, 0.0045, 0.006, 0.035],
            group: [[0.0; 4]; GROUPS],
        };
        let built = begin.elapsed();
        let fitted = Fit {
            device,
            queue,
            world: &world,
            lights,
            cells: &cells,
            params,
            fixed: &fixed,
        }
        .run(map)
        .ok_or("the light of the map could not be measured")?;
        let mut strength = fitted.strength.clone();
        if most {
            as_real(&world, map, &mut strength);
        } else {
            correct(&world, map, &mut strength, fitted.sun_seen);
        }
        for g in 0..strength.len() {
            let unknown = strength[g].max_element() <= 0.0;
            if let Some(like) = world.groups[g].like.filter(|_| unknown) {
                // Without a lamp of the kind to compare with: what most maps have.
                strength[g] = strength[like];
                if strength[g].max_element() <= 0.0 {
                    strength[g] = Vec3::splat(0.3);
                }
            }
        }
        if tracing::enabled!(tracing::Level::DEBUG) {
            tell_unexplained(&world, &fitted, &strength);
        }
        for ((slot, s), g) in params.group.iter_mut().zip(&strength).zip(&world.groups) {
            *slot = (*s * input.styles[g.style]).extend(0.0).to_array();
        }
        params.group[0][3] = strength[0].max_element();
        let table = cells.table(lights, &|g| strength[g]);
        fixed.push(storage(
            device,
            "lamp chances",
            bytemuck::cast_slice(&table),
        ));
        let (places, spots) = places(&world, map);
        tracing::info!(
            triangles = world.tris.len(),
            depth = packed.depth,
            lamps = lights.iter().filter(|l| l.tri != NONE).count(),
            luxels = places.len(),
            build_ms = built.as_millis() as u64,
            all_ms = begin.elapsed().as_millis() as u64,
            "traced light: map ready"
        );
        for (g, s) in world.groups.iter().zip(&strength) {
            tracing::debug!(lamp = %g.name, r = s.x, g = s.y, b = s.z, "traced light");
        }
        Ok(Self {
            params,
            fixed,
            luxel_count: places.len() as u32,
            triangles: world.tris.len() as u32,
            luxels: {
                let to = blank(device, "kept light", size_of_val(&places[..]) as u64);
                queue.write_buffer(&to, 0, bytemuck::cast_slice(&places));
                to
            },
            places,
            spots: storage(device, "kept light", bytemuck::cast_slice(&spots)),
            kept: blank(device, "kept light", kept),
            atlas_width: atlas.width,
            styles: world.groups.iter().map(|g| g.style).collect(),
            strength,
            night: world.night,
            probes: luxels(map, 12_000, &world.bright),
        })
    }
}
