//! Lights the pictures of the running game by rays (`r_rtx 3`).
//!
//! The game draws its surfaces as always, but without any light. Rays then find the light for one
//! of every four pixels, the pictures before and the pixels around take the grain out of it, and
//! both are put together. Edges and textures stay those of the normal picture, with its samples.

use std::pin::pin;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::task::{Context, Poll, Waker};

use bytemuck::{Pod, Zeroable};
use cs_assets::bsp::{BspMap, RenderMode};
use glam::{Mat4, Vec3};

use super::lamps::{Baked, FEWER_LAMPS, Kept, MAX_LAMPS, MOST_LAMPS, gather, shot};
use super::scene::{Input, Params, Scene, bind, blank, layout};
use super::watch;
use crate::render::lighting::GpuLightsUniform;
use crate::render::scene::{BrushDraw, Glow, GlowShape, GunFlash};
use crate::render::sprite_renderer::Fire;

const MAX_MOVERS: usize = 64;
const MAX_BOXES: usize = 1024;
/// `MOVER_BOXES` of `near.wgsl`.
const FIRST_BOX: usize = 1 + 2 * MAX_MOVERS;
/// Rounds of the light kept on the walls before the first picture.
const FIRST_ROUNDS: u32 = 200;
const COLOR: wgpu::TextureUsages =
    wgpu::TextureUsages::RENDER_ATTACHMENT.union(wgpu::TextureUsages::TEXTURE_BINDING);

/// `Live` of `near.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    view_proj: [[f32; 4]; 4],
    gun_inv_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    ray0: [f32; 4],
    rayx: [f32; 4],
    rayy: [f32; 4],
    forward: [f32; 4],
    size: [u32; 4],
    frame: [u32; 4],
    work: [u32; 4],
    look: [f32; 4],
    more: [u32; 4],
    most: [u32; 4],
    tune: [f32; 4],
    lamp_at: [[f32; 4]; MAX_LAMPS],
    lamp_color: [[f32; 4]; MAX_LAMPS],
    lamp_to: [[f32; 4]; MAX_LAMPS],
    lamp_more: [[f32; 4]; MAX_LAMPS],
    gone: [[u32; 4]; 32],
}

/// Samples of the picture; the shaders know where in a pixel they lie.
pub const SAMPLES: u32 = 4;
/// The number of a triangle, plus one.
const IDS: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// `PROBE_COUNT`, `PROBES` and `PROBE` of `near.wgsl`.
const PROBES: u32 = MAX_MOVERS as u32 + 1;
const STATE: u64 = 1024 + 2 * PROBES as u64 * 14 + 3 * 64;

/// `r_rtx_quality`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Quality {
    lamp_rays: u32,
    reflections: bool,
    /// Pictures the light is remembered for.
    history: u32,
    passes: usize,
    /// The highest level: light for each pixel, in the air and on what shines.
    most: bool,
}

impl Quality {
    fn of(level: i32) -> Self {
        match level {
            ..=1 => Self {
                lamp_rays: 1,
                reflections: false,
                history: 24,
                passes: 4,
                most: false,
            },
            2 => Self {
                lamp_rays: 1,
                reflections: true,
                history: 32,
                passes: 4,
                most: false,
            },
            3 => Self {
                lamp_rays: 3,
                reflections: true,
                history: 32,
                passes: 5,
                most: false,
            },
            _ => Self {
                lamp_rays: 1,
                reflections: true,
                history: 32,
                passes: 4,
                most: true,
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Place {
    Home,
    At(Mat4),
    Gone,
}

/// A brush model of the map: a door, a pane, a crate.
struct Brush {
    /// Where the map file has it.
    home: Vec3,
    solid: bool,
    /// Water or glass.
    pane: bool,
    drawn: bool,
    now: Place,
}

impl Brush {
    fn of(map: &BspMap) -> Vec<Self> {
        let mut all: Vec<Self> = (0..map.models.len())
            .map(|_| Self {
                home: Vec3::ZERO,
                solid: false,
                pane: false,
                drawn: false,
                now: Place::Home,
            })
            .collect();
        for e in &map.entities {
            let number = e.get("model").and_then(|m| m.strip_prefix('*'));
            if let Some(b) = number
                .and_then(|n| n.parse().ok())
                .and_then(|n: usize| all.get_mut(n))
            {
                b.home = e.get_vec3("origin").unwrap_or(Vec3::ZERO);
            }
        }
        for batch in map.batches.iter().filter(|b| b.model_index != 0) {
            let b = &mut all[batch.model_index];
            b.solid = true;
            b.pane |= batch.render_mode == RenderMode::Transparent;
        }
        all
    }
}

/// The things that move: players, doors, a door. Boxes stand for it when light is on its way.
#[derive(Default)]
pub struct Movers {
    entities: Vec<[f32; 8]>,
    boxes: Vec<[f32; 16]>,
}

impl Movers {
    pub fn clear(&mut self) {
        self.entities.clear();
        self.boxes.clear();
    }

    /// `boxes` turn the cube from -1 to 1 into parts of the thing.
    pub fn push(&mut self, boxes: impl Iterator<Item = Mat4>, color: Vec3) {
        let first = self.boxes.len();
        let mut lo = Vec3::MAX;
        let mut hi = Vec3::MIN;
        for m in boxes {
            let half = m.x_axis.abs() + m.y_axis.abs() + m.z_axis.abs();
            if self.boxes.len() == MAX_BOXES || !m.is_finite() || m.determinant().abs() < 1e-6 {
                continue;
            }
            let at = m.w_axis.truncate();
            lo = lo.min(at - half.truncate());
            hi = hi.max(at + half.truncate());
            let r = m.inverse().transpose();
            let rows = [r.x_axis, r.y_axis, r.z_axis, color.extend(0.0)];
            let mut out = [0.0; 16];
            for (o, row) in out.as_chunks_mut::<4>().0.iter_mut().zip(rows) {
                *o = row.to_array();
            }
            self.boxes.push(out);
        }
        let count = self.boxes.len() - first;
        if count == 0 || self.entities.len() == MAX_MOVERS {
            self.boxes.truncate(first);
            return;
        }
        let [x, y, z] = ((lo + hi) * 0.5).to_array();
        let radius = (hi - lo).length() * 0.5;
        self.entities
            .push([x, y, z, radius, first as f32, count as f32, 0.0, 0.0]);
    }

    fn write(&self, queue: &wgpu::Queue, to: &wgpu::Buffer) {
        let mut head = vec![[self.entities.len() as f32, 0.0, 0.0, 0.0]];
        for e in &self.entities {
            head.extend_from_slice(e.as_chunks::<4>().0);
        }
        queue.write_buffer(to, 0, bytemuck::cast_slice(&head));
        if !self.boxes.is_empty() {
            queue.write_buffer(to, FIRST_BOX as u64 * 16, bytemuck::cast_slice(&self.boxes));
        }
    }
}

pub fn pipeline(
    device: &wgpu::Device,
    layouts: &[&wgpu::BindGroupLayout],
    module: &wgpu::ShaderModule,
    entry: &str,
    constants: &[(&str, f64)],
) -> wgpu::ComputePipeline {
    let layouts: Vec<_> = layouts.iter().map(|l| Some(*l)).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("traced light"),
        bind_group_layouts: &layouts,
        ..Default::default()
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(&layout),
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants,
            ..Default::default()
        },
        cache: None,
    })
}

struct Pipes {
    scene_layout: wgpu::BindGroupLayout,
    own_layout: wgpu::BindGroupLayout,
    view_layout: wgpu::BindGroupLayout,
    compose_layout: wgpu::BindGroupLayout,
    keep: wgpu::ComputePipeline,
    probe: wgpu::ComputePipeline,
    light: wgpu::ComputePipeline,
    most: Option<Most>,
    short: Vec<wgpu::ComputePipeline>,
    remember: wgpu::ComputePipeline,
    smooth: Vec<wgpu::ComputePipeline>,
    meter: wgpu::ComputePipeline,
    expose: wgpu::ComputePipeline,
    solid: wgpu::RenderPipeline,
    pane: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
}

/// The steps only the highest level has.
struct Most {
    light: wgpu::ComputePipeline,
    splash: wgpu::ComputePipeline,
    /// The sun for every pixel, and without grain.
    sun: [wgpu::ComputePipeline; 2],
}

/// One uniform buffer, `buffers` with whether they are written, and the first so many pictures.
/// Where `surface.wgsl` has the depth of the picture.
const VIEW_DEPTH: u32 = 6;

fn own_layout(
    device: &wgpu::Device,
    visibility: wgpu::ShaderStages,
    buffers: &[bool],
    pictures: usize,
) -> wgpu::BindGroupLayout {
    let buffer = |ty| wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let picture = |sample_type, multisampled| wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled,
    };
    let mut all = vec![buffer(wgpu::BufferBindingType::Uniform)];
    all.extend(buffers.iter().map(|&written| {
        buffer(wgpu::BufferBindingType::Storage {
            read_only: !written,
        })
    }));
    all.extend(
        [
            picture(wgpu::TextureSampleType::Float { filterable: false }, true),
            picture(wgpu::TextureSampleType::Depth, true),
            picture(wgpu::TextureSampleType::Uint, false),
            picture(wgpu::TextureSampleType::Uint, false),
            picture(wgpu::TextureSampleType::Float { filterable: false }, false),
            picture(wgpu::TextureSampleType::Float { filterable: false }, false),
        ]
        .into_iter()
        .take(pictures),
    );
    let entries: Vec<_> = all
        .into_iter()
        .zip(0..)
        .map(|(ty, binding)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("traced light"),
        entries: &entries,
    })
}

impl Pipes {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, most: bool) -> Self {
        use wgpu::ShaderStages as Stages;
        let scene_layout = layout(device, 9, &[]);
        let writes = [false, false, false, true, true, true, true];
        let own = own_layout(device, Stages::COMPUTE, &writes, 6);
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("traced surfaces"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: Stages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: VIEW_DEPTH,
                    visibility: Stages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: true,
                    },
                    count: None,
                },
            ],
        });
        let compose_layout = own_layout(device, Stages::FRAGMENT, &[false; 4], 4);
        let shader = |source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("traced light"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let module = shader(super::LIVE_SHADER);
        let make = |entry: &str, constants: &[(&str, f64)]| {
            pipeline(device, &[&scene_layout, &own], &module, entry, constants)
        };
        let smooth_steps = |entry: &str, count: u32| -> Vec<_> {
            (0..count)
                .map(|i| {
                    make(
                        entry,
                        &[("STRIDE", f64::from(1 << i)), ("FROM", f64::from(i % 2))],
                    )
                })
                .collect()
        };
        let smooth = smooth_steps("smooth_light", 5);
        let most = most.then(|| Most {
            light: make("light_most", &[]),
            splash: make("splash", &[]),
            sun: ["sun_edges", "smooth_sun"].map(|entry| make(entry, &[])),
        });
        let short = smooth_steps("smooth_short", 3);

        let module = shader(super::COMPOSE_SHADER);
        let draw = |own: &wgpu::BindGroupLayout,
                    [vertex, fragment]: [&str; 2],
                    targets: &[Option<wgpu::ColorTargetState>],
                    depth: bool| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(vertex),
                bind_group_layouts: &[Some(&scene_layout), Some(own)],
                ..Default::default()
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: depth.then(|| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: if depth { 1 } else { SAMPLES },
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let ids = |solid: bool| {
            [solid, !solid].map(|on| {
                Some(wgpu::ColorTargetState {
                    format: IDS,
                    blend: None,
                    write_mask: if on {
                        wgpu::ColorWrites::ALL
                    } else {
                        wgpu::ColorWrites::empty()
                    },
                })
            })
        };
        Self {
            keep: make("keep", &[]),
            probe: make("probe", &[]),
            light: make("light", &[]),
            most,
            short,
            remember: make("remember", &[]),
            smooth,
            meter: make("meter", &[]),
            expose: make("expose", &[]),
            solid: draw(&view_layout, ["vs_solid", "fs_surface"], &ids(true), true),
            pane: draw(&view_layout, ["vs_pane", "fs_surface"], &ids(false), true),
            compose: draw(
                &compose_layout,
                ["vs_main", "fs_main"],
                &[Some(format.into())],
                false,
            ),
            scene_layout,
            own_layout: own,
            view_layout,
            compose_layout,
        }
    }
}

/// What a map needs on the graphics card, with its pipelines and the buffers of its own.
struct Ready {
    scene: Scene,
    pipes: Pipes,
    baked: Baked,
    params: wgpu::Buffer,
    uniform: wgpu::Buffer,
    movers: wgpu::Buffer,
    scene_group: wgpu::BindGroup,
}

struct Targets {
    size: (u32, u32),
    /// Pixels between two places of the light.
    step: u32,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    ids: wgpu::TextureView,
    panes: wgpu::TextureView,
    id_depth: wgpu::TextureView,
    /// The picture with its light.
    lit: wgpu::TextureView,
    /// The finished one, for the mirrors of the next.
    before: wgpu::TextureView,
    /// The same without sprites.
    bare: wgpu::TextureView,
    view_group: wgpu::BindGroup,
    own_group: wgpu::BindGroup,
    compose_group: wgpu::BindGroup,
    #[cfg(test)]
    work: wgpu::Buffer,
}

enum State {
    Idle,
    Preparing(Receiver<Result<Box<Ready>, Trouble>>),
    Ready(Box<Ready>),
    Failed,
}

/// Why a map cannot be lit by rays.
pub type Trouble = &'static str;

/// What `make` gives, or that the graphics card could not take it. Without this an error of the
/// graphics card ends the game.
fn carefully<T>(
    device: &wgpu::Device,
    make: impl FnOnce() -> Result<T, Trouble>,
) -> Result<T, Trouble> {
    fn now(error: impl Future<Output = Option<wgpu::Error>>) -> Option<wgpu::Error> {
        let mut wait = Context::from_waker(Waker::noop());
        match pin!(error).poll(&mut wait) {
            Poll::Ready(e) => e,
            Poll::Pending => None,
        }
    }
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let other = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = make();
    let other = now(other.pop());
    if let Some(e) = other.or(now(memory.pop())) {
        tracing::warn!("traced light: {e}");
        return Err("the graphics card cannot take a map of this size");
    }
    made
}

/// The view of a picture.
pub struct View<'a> {
    pub view_proj: Mat4,
    pub gun_view_proj: Mat4,
    /// The part of the depth range that is the gun's.
    pub gun_depth: f32,
    pub eye: Vec3,
    /// Half the size of the box the sky is painted on.
    pub sky_box: f32,
    pub time: f32,
    pub lights: &'a GpuLightsUniform,
    pub fires: &'a [Fire],
    pub flashes: &'a [GunFlash],
    pub glows: [&'a [Glow]; 2],
    pub styles: &'a [f32; 64],
    /// The hit boxes of the models that are drawn.
    pub boxes: &'a [Vec<Mat4>],
    /// The brush models that are drawn; `None`: no word about them.
    pub brushes: Option<[&'a [BrushDraw]; 2]>,
    pub map: Option<&'a BspMap>,
}

pub struct Live {
    format: wgpu::TextureFormat,
    level: i32,
    state: State,
    trouble: Option<Trouble>,
    /// The graphics card cannot do it at all, and that was told.
    refused: bool,
    targets: Option<Targets>,
    movers: Movers,
    brushes: Vec<Brush>,
    /// Where the lamps of the last picture stood.
    pub lamps: Vec<Vec3>,
    /// Which of them had a place among the lamps.
    kept: Kept,
    frame: u32,
    /// Only the light, without the colours of the textures.
    pub plain: bool,
    /// No relief on the walls.
    pub flat: bool,
    /// Only the paint of the walls, white elsewhere: for tests.
    pub paint: bool,
    /// Every picture has the traced light, however long the first one takes.
    pub wait: bool,
    last: Option<(Mat4, f32)>,
    pub(crate) frames: watch::Frames,
    steps: Option<watch::Steps>,
}

impl Live {
    pub fn new(format: wgpu::TextureFormat) -> Self {
        Self {
            format,
            level: 0,
            state: State::Idle,
            trouble: None,
            refused: false,
            targets: None,
            movers: Movers::default(),
            brushes: Vec::new(),
            lamps: Vec::new(),
            kept: Kept::default(),
            frame: 0,
            plain: false,
            flat: false,
            paint: false,
            wait: false,
            last: None,
            frames: Default::default(),
            steps: None,
        }
    }

    /// 0 = off.
    pub fn set_level(&mut self, level: i32) {
        // The highest level has other lamps.
        let other = (level > 3) != (self.level > 3);
        self.level = level;
        if (level == 0 || other) && !matches!(self.state, State::Idle) {
            self.forget_map();
        }
    }

    /// For a graphics card that cannot do it: stays off and says why once when it is wanted.
    pub fn refuse(&mut self, wanted: bool) {
        if wanted && !self.refused {
            self.trouble = Some("the graphics card has too few inputs for its shaders");
        }
        self.refused = wanted;
    }

    pub fn is_on(&self) -> bool {
        self.level > 0
    }

    pub fn forget_map(&mut self) {
        self.state = State::Idle;
        self.trouble = None;
        self.targets = None;
        self.brushes.clear();
        self.kept = Kept::default();
        self.last = None;
    }

    /// Where a light at `to` stands that belongs to somebody at `from`: a barrel can stick through
    /// a wall or a door.
    fn this_side(&self, map: &BspMap, from: Vec3, to: Vec3) -> Vec3 {
        let mut open = super::sun::free_part(map, 0, from, to);
        for (i, b) in self.brushes.iter().enumerate().skip(1) {
            let at = match b.now {
                Place::Home => Mat4::from_translation(b.home),
                Place::At(at) => at,
                Place::Gone => continue,
            };
            let m = &map.models[i];
            let [a, c] = [from, to].map(|p| at.inverse().transform_point3(p));
            if b.solid && a.min(c).cmple(m.maxs).all() && a.max(c).cmpge(m.mins).all() {
                open = open.min(super::sun::free_part(map, i, a, c));
            }
        }
        if open >= 1.0 {
            return to;
        }
        let way = to - from;
        from + way * (open - 6.0 / way.length().max(6.0)).max(0.0)
    }

    /// Notes what stands in the way of light but is not where the map has it.
    fn place(&mut self, view: &View<'_>) {
        self.movers.clear();
        for boxes in view.boxes {
            self.movers.push(boxes.iter().copied(), Vec3::splat(0.12));
        }
        let (Some(map), Some(draws)) = (view.map, view.brushes) else {
            return;
        };
        if self.brushes.is_empty() {
            self.brushes = Brush::of(map);
        }
        for b in &mut self.brushes {
            b.drawn = false;
        }
        for d in draws.into_iter().flatten() {
            let Some(b) = self.brushes.get_mut(d.submodel as usize) else {
                continue;
            };
            b.drawn = true;
            b.now = if d.matrix.abs_diff_eq(Mat4::from_translation(b.home), 0.05) {
                Place::Home
            } else {
                Place::At(d.matrix)
            };
        }
        let mut seen = None;
        for (b, m) in self.brushes.iter_mut().zip(&map.models) {
            if !b.solid {
                continue;
            }
            if !b.drawn {
                // The server leaves out what the player cannot see: it stays where it was. What
                // is missing from a place in view was broken.
                let leaves =
                    seen.get_or_insert_with(|| map.decompress_pvs(map.find_leaf(view.eye)));
                let at = match b.now {
                    Place::At(m) => m.w_axis.truncate(),
                    _ => b.home,
                };
                if map.box_in_pvs(leaves, m.mins + at, m.maxs + at) {
                    b.now = Place::Gone;
                }
            }
            if let Place::At(matrix) = b.now {
                let cube = Mat4::from_translation((m.mins + m.maxs) * 0.5)
                    * Mat4::from_scale(((m.maxs - m.mins) * 0.5).max(Vec3::splat(0.5)));
                self.movers
                    .push(std::iter::once(matrix * cube), Vec3::splat(0.2));
            }
        }
    }

    /// True for water and glass that the rays draw.
    pub fn draws_pane(&self, d: &BrushDraw) -> bool {
        self.brushes
            .get(d.submodel as usize)
            .is_some_and(|b| b.solid && b.pane && matches!(b.now, Place::Home))
    }

    /// True as soon as the map can be lit. The first call starts the work for it.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: impl FnOnce() -> Option<Input>,
    ) -> bool {
        match &self.state {
            State::Idle => {
                let Some(input) = input() else {
                    return false;
                };
                let (tell, told) = channel();
                let (device, queue, format) = (device.clone(), queue.clone(), self.format);
                let most = Quality::of(self.level).most;
                let work = move || {
                    let made = carefully(&device, || {
                        Ready::new(&device, &queue, &input, format, most)
                    });
                    let _ = tell.send(made.map(Box::new));
                };
                let thread = std::thread::Builder::new().name("traced light".into());
                self.state = match thread.spawn(work) {
                    Ok(_) => State::Preparing(told),
                    Err(e) => {
                        tracing::warn!("traced light: no thread: {e}");
                        self.trouble = Some("no thread for it");
                        State::Failed
                    }
                };
            }
            State::Preparing(told) => match if self.wait {
                told.recv().map_err(|_| TryRecvError::Disconnected)
            } else {
                told.try_recv()
            } {
                Ok(Ok(ready)) => {
                    self.state = State::Ready(ready);
                    self.steps = watch::Steps::new(device, queue);
                }
                Err(TryRecvError::Empty) => {}
                failed => {
                    let why = match failed {
                        Ok(Err(why)) => why,
                        _ => "the map could not be prepared",
                    };
                    tracing::warn!("traced light: {why}");
                    self.trouble = Some(why);
                    self.state = State::Failed;
                }
            },
            State::Ready(_) | State::Failed => {}
        }
        matches!(self.state, State::Ready(_))
    }

    /// Why the map is drawn without rays although they are wanted. Told once.
    pub fn take_trouble(&mut self) -> Option<Trouble> {
        self.trouble.take()
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    /// Waits for the map, for pictures taken without a game.
    pub fn is_preparing(&self) -> bool {
        matches!(self.state, State::Preparing(_))
    }

    /// The lit picture, for what is drawn on top of it.
    pub fn lit(&self) -> Option<wgpu::TextureView> {
        self.targets.as_ref().map(|t| t.lit.clone())
    }

    /// Where the game draws its unlit surfaces.
    pub fn targets(
        &mut self,
        device: &wgpu::Device,
        size: (u32, u32),
    ) -> Option<(wgpu::TextureView, wgpu::TextureView)> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = Some(Targets::new(device, ready, self.format, size));
            self.last = None;
        }
        let t = self.targets.as_ref()?;
        Some((t.color.clone(), t.depth.clone()))
    }

    /// Blends the samples of the finished picture into `to`.
    pub fn finish(&self, encoder: &mut wgpu::CommandEncoder, to: &wgpu::TextureView) {
        let Some(targets) = &self.targets else {
            return;
        };
        let mut resolve = |to, store| {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cs16_traced_picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.lit,
                    depth_slice: None,
                    resolve_target: Some(to),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store,
                    },
                })],
                ..Default::default()
            });
        };
        if Quality::of(self.level).most {
            resolve(&targets.before, wgpu::StoreOp::Store);
        }
        resolve(to, wgpu::StoreOp::Discard);
    }

    /// Lights the picture drawn into the targets; [`Self::lit`] is the result.
    pub fn draw(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &View<'_>,
    ) {
        self.place(view);
        let shots = view.flashes.iter().map(|f| {
            let at = view
                .map
                .map_or(f.at, |map| self.this_side(map, f.from, f.at));
            shot(f, at)
        });
        let shots = shots.collect();
        let State::Ready(ready) = &mut self.state else {
            return;
        };
        let most = if Quality::of(self.level).most {
            MOST_LAMPS
        } else {
            FEWER_LAMPS
        };
        let lamps = gather(view, &mut ready.baked, shots);
        let lamps = self.kept.choose(lamps, view.eye, most, view.time);
        let (State::Ready(ready), Some(targets)) = (&self.state, &self.targets) else {
            return;
        };
        let quality = Quality::of(self.level);
        let (w, h) = targets.size;
        let step = targets.step;
        let (hw, hh) = (w.div_ceil(step), h.div_ceil(step));
        self.frame = self.frame.wrapping_add(1);
        let (prev_view_proj, prev_time) = self.last.unwrap_or((view.view_proj, view.time));
        let passed = (view.time - prev_time).clamp(0.0, 0.25);
        let mut u = ready.uniform_of(self.frame);
        u.view_proj = view.view_proj.to_cols_array_2d();
        u.gun_inv_view_proj = view.gun_view_proj.inverse().to_cols_array_2d();
        u.prev_view_proj = prev_view_proj.to_cols_array_2d();
        // The way through a point of the picture, from the rows of the matrix.
        let m = view.view_proj;
        let forward = m.row(3).truncate().normalize_or(Vec3::X);
        let [right, up] = [0, 1].map(|i| {
            let r = m.row(i).truncate();
            r / r.length_squared().max(1e-12)
        });
        // The depth is `a + b / distance`.
        let a = m.row(2).truncate().dot(forward);
        let b = m.row(2).w + a * forward.dot(view.eye);
        u.ray0 = (forward - right + up).extend(a).to_array();
        u.rayx = (right * 2.0 / w as f32).extend(b).to_array();
        u.rayy = (up * -2.0 / h as f32).extend(0.0).to_array();
        u.forward = forward.extend(view.sky_box).to_array();
        u.size = [w, h, hw, hh];
        u.frame[1] = quality.history;
        let gets_used = |speed: f32| 1.0 - (-passed * speed).exp();
        // About half a second to get used to other light.
        u.look = [
            view.gun_depth,
            gets_used(3.0),
            gets_used(8.0),
            (quality.passes % 2) as f32,
        ];
        u.more[0] = quality.lamp_rays;
        u.more[1] = u32::from(quality.reflections);
        u.more[3] = u32::from(self.last.is_none());
        u.most[0] = step;
        u.most[2] = if self.paint { 2 } else { u32::from(self.plain) };
        u.most[3] = u32::from(self.flat);
        let (lamps, steady) = lamps;
        for (i, lamp) in lamps.iter().enumerate() {
            let g = &lamp.glow;
            u.lamp_at[i] = g.at.extend(g.radius).to_array();
            u.lamp_color[i] = g.power.extend(lamp.flash).to_array();
            u.lamp_to[i] = match g.shape {
                GlowShape::Point => [g.reach, 0.0, 0.0, 0.0],
                GlowShape::Line(end) => end.extend(-1.0).to_array(),
                GlowShape::Ring(radius) => [radius, 0.0, 0.0, -2.0],
                GlowShape::Cone(way, edge) => way.extend(edge.max(0.01)).to_array(),
            };
            let flag = |on| f32::from(u8::from(on));
            u.lamp_more[i] = [g.margin, g.limit, flag(g.own), flag(lamp.burns)];
        }
        u.rayy[3] = steady as f32;
        u.frame[2] = lamps.len() as u32;
        for (i, b) in self.brushes.iter().enumerate().take(4096) {
            if !matches!(b.now, Place::Home) {
                u.gone[i >> 7][(i >> 5) & 3] |= 1 << (i & 31);
            }
        }
        queue.write_buffer(&ready.uniform, 0, bytemuck::bytes_of(&u));
        let mut params = ready.scene.params;
        params.inv_view_proj = view.view_proj.inverse().to_cols_array_2d();
        params.eye = view.eye.extend(view.time).to_array();
        params.size = [w, h, self.frame, 1];
        let kinds = ready.scene.strength.iter().zip(&ready.scene.styles);
        for (slot, (s, &style)) in params.group.iter_mut().zip(kinds) {
            // The rest of the first one says whether there is a sun.
            let [r, g, b] = (*s * view.styles[style]).to_array();
            *slot = [r, g, b, slot[3]];
        }
        queue.write_buffer(&ready.params, 0, bytemuck::bytes_of(&params));
        self.movers.write(queue, &ready.movers);
        self.last = Some((view.view_proj, view.time));
        self.lamps.clear();
        for l in &lamps {
            self.lamps.push(l.glow.at);
            if let GlowShape::Line(end) = l.glow.shape {
                let part = |i: u8| l.glow.at.lerp(end, f32::from(i) / 8.0);
                self.lamps.extend((1..=8).map(part));
            }
        }

        let pipes = &ready.pipes;
        let half = [hw.div_ceil(8), hh.div_ceil(8)];
        let mut names = vec!["surface"];
        {
            let id = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cs16_traced_surfaces"),
                color_attachments: &[id(&targets.ids), id(&targets.panes)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.id_depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.steps.as_ref().and_then(|s| s.of_drawing(0)),
                ..Default::default()
            });
            pass.set_bind_group(0, &ready.scene_group, &[]);
            pass.set_bind_group(1, &targets.view_group, &[]);
            for pipe in [&pipes.solid, &pipes.pane] {
                pass.set_pipeline(pipe);
                pass.draw(0..ready.scene.triangles * 3, 0..1);
            }
        }
        let mut steps = vec![
            ("keep", &pipes.keep, [KEEP / 64, 1]),
            ("probe", &pipes.probe, [PROBES, 1]),
        ];
        if let Some(most) = &pipes.most {
            steps.push(("splash", &most.splash, [1, 1]));
            steps.push(("light", &most.light, half));
            let whole = [w.div_ceil(8), h.div_ceil(8)];
            steps.extend(most.sun.iter().map(|p| ("sun", p, whole)));
        } else {
            steps.push(("light", &pipes.light, half));
        }
        if !lamps.is_empty() {
            steps.extend(pipes.short.iter().map(|p| ("short", p, half)));
        }
        steps.push(("remember", &pipes.remember, half));
        let smooth = &pipes.smooth[..quality.passes];
        steps.extend(smooth.iter().map(|p| ("smooth", p, half)));
        steps.push(("meter", &pipes.meter, [9, 1]));
        steps.push(("expose", &pipes.expose, [1, 1]));
        // One pass for all, or one for each when they are timed.
        let each = if self.steps.is_some() { 1 } else { steps.len() };
        for steps in steps.chunks(each) {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cs16_traced_light"),
                timestamp_writes: self.steps.as_ref().and_then(|s| s.of(names.len())),
            });
            names.push(steps[0].0);
            pass.set_bind_group(0, &ready.scene_group, &[]);
            pass.set_bind_group(1, &targets.own_group, &[]);
            for (_, pipe, [x, y]) in steps {
                pass.set_pipeline(pipe);
                pass.dispatch_workgroups(*x, *y, 1);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cs16_traced_picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.lit,
                    depth_slice: None,
                    resolve_target: quality.most.then_some(&targets.bare),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: self.steps.as_ref().and_then(|s| s.of_drawing(names.len())),
                ..Default::default()
            });
            names.push("compose");
            pass.set_pipeline(&pipes.compose);
            pass.set_bind_group(0, &ready.scene_group, &[]);
            pass.set_bind_group(1, &targets.compose_group, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some(watch) = &mut self.steps {
            watch.end(encoder, &names);
        }
    }
}

/// How much of the sun every pixel sees, for tests.
#[cfg(test)]
pub(in crate::render) struct SunSpot {
    pub frame: u32,
    pub now: Vec<f32>,
    pub before: Vec<f32>,
}

#[cfg(test)]
impl Live {
    pub(in crate::render) fn sun_spots(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<SunSpot> {
        let targets = self.targets.as_ref()?;
        let all = super::scene::read(device, queue, &targets.work)?;
        let (w, h) = targets.size;
        let count = (w * h) as usize;
        let first = 12 * (w.div_ceil(targets.step) * h.div_ceil(targets.step)) as usize;
        let part = |turn: u32| {
            let from = first + (turn & 1) as usize * count;
            all[from..from + count].iter().map(|v| v[0]).collect()
        };
        Some(SunSpot {
            frame: self.frame,
            now: part(self.frame),
            before: part(self.frame + 1),
        })
    }
}

/// Places of the kept light that get new light with every picture.
const KEEP: u32 = 4096;

impl Ready {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &Input,
        format: wgpu::TextureFormat,
        most: bool,
    ) -> Result<Self, Trouble> {
        let mut scene = Scene::new(device, queue, input, most)?;
        let pipes = Pipes::new(device, format, most);
        let uniform = |size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("traced light"),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let params = uniform(size_of::<Params>());
        let all: Vec<_> = std::iter::once(&params)
            .chain(&scene.fixed)
            .map(|b| b.as_entire_binding())
            .collect();
        let scene_group = bind(device, &pipes.scene_layout, &all);
        let own = uniform(size_of::<Uniform>());
        let mut ready = Self {
            uniform: own,
            movers: blank(device, "movers", ((FIRST_BOX + MAX_BOXES * 4) * 16) as u64),
            params,
            scene_group,
            baked: Baked::new(std::mem::take(&mut scene.probes)),
            scene,
            pipes,
        };
        let given_up = "the graphics card gave up";
        ready.first_light(device, queue, format).ok_or(given_up)?;
        let more = ready
            .scene
            .explain(device, queue, &input.map, &input.styles);
        if more.ok_or(given_up)? {
            ready.first_light(device, queue, format).ok_or(given_up)?;
        }
        Ok(ready)
    }

    fn uniform_of(&self, frame: u32) -> Uniform {
        let mut u = Uniform::zeroed();
        let n = self.scene.luxel_count.max(1);
        u.frame = [frame, 1, 0, n];
        u.work = [
            frame.wrapping_mul(KEEP) % n,
            KEEP.min(n),
            FIRST_ROUNDS + (u64::from(frame) * u64::from(KEEP) / u64::from(n)) as u32,
            self.scene.atlas_width,
        ];
        u.more = [1, 0, 512, 0];
        let most = self.pipes.most.is_some();
        u.most = [2, u32::from(most), 0, 0];
        u.tune = if most {
            [0.6, 1.4, self.scene.night, 0.002]
        } else {
            [0.55, 1.0, self.scene.night, 0.1]
        };
        u
    }

    /// Light goes from wall to wall until it is everywhere.
    fn first_light(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Option<()> {
        let small = Targets::new(device, self, format, (16, 16));
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&self.scene.params));
        let n = self.scene.luxel_count;
        for round in 0..FIRST_ROUNDS {
            for first in (0..n).step_by(1 << 16) {
                let mut u = self.uniform_of(round);
                u.work[0] = first;
                u.work[1] = (n - first).min(1 << 16);
                u.work[2] = round;
                // The grain is taken out at the end.
                u.more[3] = u32::from(round + 2 < FIRST_ROUNDS);
                // What was found while other walls were dark still counts less.
                u.more[2] = (round / 2).max(2);
                queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
                let mut encoder = device.create_command_encoder(&Default::default());
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&self.pipes.keep);
                    pass.set_bind_group(0, &self.scene_group, &[]);
                    pass.set_bind_group(1, &small.own_group, &[]);
                    pass.dispatch_workgroups(u.work[1].div_ceil(64), 1, 1);
                }
                let at = queue.submit([encoder.finish()]);
                super::scene::wait(device, at)?;
            }
        }
        Some(())
    }
}

impl Targets {
    fn new(
        device: &wgpu::Device,
        ready: &Ready,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Self {
        let texture = |format, sample_count| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("traced light"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: COLOR,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let (color, depth) = (texture(format, SAMPLES), texture(DEPTH, SAMPLES));
        let (ids, panes) = (texture(IDS, 1), texture(IDS, 1));
        let (before, bare) = (texture(format, 1), texture(format, 1));
        let most = ready.pipes.most.is_some();
        // The sun of the highest level has places for every pixel.
        let slices = if most { 24 } else { 12 };
        let step = 2;
        let half = u64::from(size.0.div_ceil(step) * size.1.div_ceil(step));
        let work = blank(device, "light", half * slices * 16);
        let past = blank(device, "light before", half * 6 * 16);
        let state = blank(device, "eye", STATE * 16);
        let scene = &ready.scene;
        let pictures =
            [&color, &depth, &ids, &panes, &before, &bare].map(wgpu::BindingResource::TextureView);
        let group = |layout, buffers: &[&wgpu::Buffer], count| {
            let mut all: Vec<_> = buffers.iter().map(|b| b.as_entire_binding()).collect();
            all.extend(pictures.iter().take(count).cloned());
            bind(device, layout, &all)
        };
        let view_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("traced surfaces"),
            layout: &ready.pipes.view_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ready.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: VIEW_DEPTH,
                    resource: wgpu::BindingResource::TextureView(&depth),
                },
            ],
        });
        let own_group = group(
            &ready.pipes.own_layout,
            &[
                &ready.uniform,
                &ready.movers,
                &scene.luxels,
                &scene.spots,
                &scene.kept,
                &work,
                &past,
                &state,
            ],
            6,
        );
        let compose_group = group(
            &ready.pipes.compose_layout,
            &[&ready.uniform, &scene.spots, &scene.kept, &work, &state],
            4,
        );
        Self {
            size,
            step,
            id_depth: texture(DEPTH, 1),
            lit: texture(format, SAMPLES),
            view_group,
            own_group,
            compose_group,
            #[cfg(test)]
            work,
            before,
            bare,
            color,
            depth,
            ids,
            panes,
        }
    }
}
