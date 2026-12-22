//! 3D FX renderer supporting alpha & additive particles, tracers, textured beams (`.spr`
//! ribbons with scroll), rings, lightning, weather, gamma/software-mode dithering, and MSAA
//! (`1 | 4`). Retail draws these client triangles with fog off (GAP-143).

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use cs_assets::gamma::{GammaTables, GoldSrcGammaConfig};
use cs_assets::spr::GoldSrcSprite;
use cs_vfs::Vfs;
use glam::{Mat4, Vec2, Vec3};
use wgpu::util::DeviceExt;

use crate::render::lighting::{TextureFilterMode, create_sampler, upload_rgba_texture_mipmapped};
use crate::render::scene::ModelRegistry;
use crate::render::sprite_renderer::sprite_texels;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FxVertex {
    position: [f32; 3],
    color: [f32; 4],
    uv: [f32; 2],
}

/// Texture a beam is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FxTex {
    /// Flat colour (1x1 white).
    #[default]
    White,
    /// The sprite of the precache model with this index (`BeamParams::sprite`, `ET_BEAM`
    /// `modelindex`).
    Model(u16),
    /// `sprites/dot.spr`, the retail tracer texture. Such a beam is a streak: it is widened
    /// across its direction on the screen, see [`streak_quad`].
    Dot,
}

/// Path of the retail tracer texture.
pub const TRACER_SPRITE: &str = "sprites/dot.spr";

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FxUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color_density: [f32; 4],
    gamma_params: [f32; 4],
}

/// Parameters for a [`FxRenderer::prepare`] frame.
#[derive(Debug, Clone, Copy)]
pub struct FxDrawParams {
    pub view_proj: Mat4,
    pub cam_pos: Vec3,
    pub cam_right: Vec3,
    pub cam_up: Vec3,
    pub gamma: f32,
    pub texgamma: f32,
    pub brightness: f32,
    pub software_mode: bool,
    pub fog: Option<([f32; 3], f32)>,
}

/// A ribbon between two points, facing the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxBeam {
    pub start: Vec3,
    pub end: Vec3,
    /// Full width in world units.
    pub width: f32,
    /// Straight (not premultiplied) RGBA at `start`.
    pub color: [f32; 4],
    /// The same at `end`.
    pub color_end: [f32; 4],
    pub additive: bool,
    pub tex: FxTex,
    /// Sprite frame (`start_frame + age * frame_rate`), wrapped by the frame count.
    pub frame: f32,
    /// Texture `V` at the start and end of the ribbon.
    pub v0: f32,
    pub v1: f32,
}

impl FxBeam {
    /// A flat-coloured ribbon.
    pub fn flat(start: Vec3, end: Vec3, width: f32, color: [f32; 4], additive: bool) -> Self {
        Self {
            start,
            end,
            width,
            color,
            color_end: color,
            additive,
            tex: FxTex::White,
            frame: 0.0,
            v0: 0.0,
            v1: 1.0,
        }
    }
}

impl Default for FxBeam {
    fn default() -> Self {
        Self::flat(Vec3::ZERO, Vec3::X, 1.0, [1.0; 4], true)
    }
}

/// A camera-facing square, or the triangle of a particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxPoint {
    pub origin: Vec3,
    /// Half the side in world units; of a `dot` the two short sides up close.
    pub size: f32,
    pub color: [f32; 4],
    pub additive: bool,
    /// A particle: see [`dot_triangle`].
    pub dot: bool,
}

impl Default for FxPoint {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            size: 1.0,
            color: [1.0; 4],
            additive: false,
            dot: false,
        }
    }
}

/// One draw call: a vertex range with one blend mode and one texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FxDraw {
    pub additive: bool,
    /// `(texture slot, frame)`.
    pub tex: (usize, usize),
    pub first: u32,
    pub count: u32,
}

/// One quad or triangle: additive, `(slot, frame)`, its corners and how many of them it uses.
type FxPrim = (bool, (usize, usize), [FxVertex; 6], u32);

/// The texture slot of the particle disc.
const DOT_SLOT: usize = 1;

pub struct FxRenderer {
    color_format: wgpu::TextureFormat,
    msaa_samples: u32,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    alpha_pipeline: wgpu::RenderPipeline,
    additive_pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Slot 0 is the 1x1 white texture, [`DOT_SLOT`] the particle disc; a `None` slot is a sprite that failed to load.
    textures: Vec<Option<Vec<wgpu::BindGroup>>>,
    path_to_slot: HashMap<String, usize>,
    /// The tables the loaded sprites were uploaded with.
    gamma: GammaTables,
    vertex_buf: wgpu::Buffer,
    vertex_cap: usize,
    draws: Vec<FxDraw>,
    scratch_verts: Vec<FxVertex>,
    frame_upload_bytes: u64,
}

fn create_fx_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let add_blend = Some(wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    });
    let make = |label: &str, blend: Option<wgpu::BlendState>| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<FxVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x4,
                        2 => Float32x2
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count.max(1),
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        })
    };
    (
        make("fx_alpha_pipeline", Some(wgpu::BlendState::ALPHA_BLENDING)),
        make("fx_additive_pipeline", add_blend),
    )
}

/// Beam quad corners `(start - side, start + side, end + side, end - side)` for a camera at
/// `cam_pos`; `side` is half the width, perpendicular to the beam and the view ray.
pub fn beam_quad(b: &FxBeam, cam_pos: Vec3) -> [Vec3; 4] {
    let dir = (b.end - b.start).normalize_or_zero();
    let to_cam = (cam_pos - b.start).normalize_or_zero();
    let side = dir.cross(to_cam).normalize_or_zero() * (b.width * 0.5);
    [b.start - side, b.start + side, b.end + side, b.end - side]
}

/// The triangle of a particle: a corner at the particle, one side up and one to the right, both
/// 0.4 % longer for each unit of distance so that a far one does not vanish (`hw.dll`
/// `0x101ebd80`). The texture is a small disc in that corner.
pub fn dot_triangle(p: &FxPoint, view: &FxDrawParams) -> [Vec3; 3] {
    let forward = view.cam_up.cross(view.cam_right);
    let distance = (p.origin - view.cam_pos).dot(forward);
    let size = if distance < 20.0 {
        p.size
    } else {
        p.size * (1.0 + 0.004 * distance)
    };
    [
        p.origin,
        p.origin + view.cam_up * size,
        p.origin + view.cam_right * size,
    ]
}

/// The corners `(start + side, end + side, end - side, start - side)` of a streak, widened across
/// the way it runs on the screen; `None` when none of it can be seen (`hw.dll` `0x101ef930`).
///
/// The screen here is the square of -1 to 1 on both axes, so on a wide picture a slanted streak
/// is not quite a rectangle, as in the original.
pub fn streak_quad(b: &FxBeam, view: &FxDrawParams) -> Option<[Vec3; 4]> {
    let forward = view.cam_up.cross(view.cam_right);
    let d0 = (b.start - view.cam_pos).dot(forward);
    let d1 = (b.end - view.cam_pos).dot(forward);
    let mut start = b.start;
    if d0 <= 0.0 || d1 <= 0.0 {
        // One end is behind the eye. Only a streak that flies away is still drawn, with its tail
        // moved along its own line.
        if d1 <= 0.0 || d1 - d0 < 0.01 {
            return None;
        }
        start += (b.end - b.start) * (d0 / (d1 - d0));
    }
    let project = |p: Vec3| {
        let c = view.view_proj * p.extend(1.0);
        let k = if c.w != 0.0 { 1.0 / c.w } else { 1.0 };
        Vec2::new(c.x * k, c.y * k)
    };
    let along = (project(b.end) - project(start)).normalize_or_zero();
    let side = (view.cam_up * along.x - view.cam_right * along.y) * (b.width * 0.5);
    Some([start + side, b.end + side, b.end - side, start - side])
}

/// The 8x8 particle texture: white, with a disc of three to four texels in one corner.
fn dot_texels() -> [u8; 256] {
    const ROWS: [u8; 4] = [0b0110, 0b1111, 0b1111, 0b0110];
    let mut out = [255u8; 256];
    for y in 0..8 {
        for x in 0..8 {
            let on = ROWS.get(y).is_some_and(|row| x < 4 && row >> x & 1 == 1);
            out[(y * 8 + x) * 4 + 3] = if on { 255 } else { 0 };
        }
    }
    out
}

/// Orders the frame's primitives into draw calls: alpha first (submission order), then additive
/// (submission order); consecutive primitives with the same texture share a call.
///
/// `items` is `(additive, texture, vertex_count)` in submission order; the result lists, for each
/// draw, the indices (into `items`) it covers in the order they must be emitted.
pub fn plan_fx_draws(
    items: &[(bool, (usize, usize), u32)],
) -> Vec<(bool, (usize, usize), Vec<usize>)> {
    let mut out: Vec<(bool, (usize, usize), Vec<usize>)> = Vec::new();
    for additive in [false, true] {
        let mut cur: Option<usize> = None;
        for (i, &(add, tex, _)) in items.iter().enumerate() {
            if add != additive {
                continue;
            }
            match cur {
                Some(c) if out[c].1 == tex => out[c].2.push(i),
                _ => {
                    out.push((additive, tex, vec![i]));
                    cur = Some(out.len() - 1);
                }
            }
        }
    }
    out
}

impl FxRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/fx.wgsl").into()),
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx_tex_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = create_sampler(device, "fx_sampler", TextureFilterMode::default(), 1, false);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx_layout"),
            bind_group_layouts: &[Some(&bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });

        let msaa_samples = 1;
        let (alpha_pipeline, additive_pipeline) = create_fx_pipelines(
            device,
            &shader,
            &pipeline_layout,
            color_format,
            msaa_samples,
        );

        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx_uniform_buf"),
            contents: bytemuck::bytes_of(&FxUniforms {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                camera_pos: [0.0, 0.0, 0.0, 1.0],
                fog_color_density: [0.0, 0.0, 0.0, 0.0],
                gamma_params: [2.5, 2.0, 1.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx_uniform_bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let white_view = upload_rgba_texture_mipmapped(device, queue, "fx_white", 1, 1, &[255; 4]);
        let white_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx_white_bg"),
            layout: &tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        // One level only: the original loads it without smaller copies.
        let dot_view = device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("fx_dot"),
                    size: wgpu::Extent3d {
                        width: 8,
                        height: 8,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &dot_texels(),
            )
            .create_view(&wgpu::TextureViewDescriptor::default());
        let dot_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx_dot_bg"),
            layout: &tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&dot_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let vertex_cap = 8192;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx_vbuf"),
            size: (vertex_cap * std::mem::size_of::<FxVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            color_format,
            msaa_samples,
            shader,
            pipeline_layout,
            alpha_pipeline,
            additive_pipeline,
            uniform_buf,
            uniform_bg,
            tex_bgl,
            sampler,
            textures: vec![Some(vec![white_bg]), Some(vec![dot_bg])],
            path_to_slot: HashMap::new(),
            gamma: GammaTables::build(GoldSrcGammaConfig::default()),
            vertex_buf,
            vertex_cap,
            draws: Vec::new(),
            scratch_verts: Vec::new(),
            frame_upload_bytes: 0,
        }
    }

    pub(crate) fn take_upload_bytes(&mut self) -> u64 {
        std::mem::take(&mut self.frame_upload_bytes)
    }

    pub fn rebuild_pipelines(&mut self, device: &wgpu::Device, msaa_samples: u32) {
        let samples = msaa_samples.max(1);
        if self.msaa_samples == samples {
            return;
        }
        self.msaa_samples = samples;
        let (alpha, additive) = create_fx_pipelines(
            device,
            &self.shader,
            &self.pipeline_layout,
            self.color_format,
            samples,
        );
        self.alpha_pipeline = alpha;
        self.additive_pipeline = additive;
    }

    /// Draw calls planned by the last [`prepare`](Self::prepare).
    pub fn planned_draws(&self) -> &[FxDraw] {
        &self.draws
    }

    /// Forgets the loaded sprites when `gamma` or `texgamma` changed: their texels went through
    /// the old tables. The two built-in textures have no gamma.
    fn sync_gamma(&mut self, cfg: GoldSrcGammaConfig) {
        let cfg = cfg.validated();
        let have = self.gamma.config;
        if (have.gamma, have.texgamma) != (cfg.gamma, cfg.texgamma) {
            self.gamma = GammaTables::build(cfg);
            self.path_to_slot.clear();
            self.textures.truncate(DOT_SLOT + 1);
        }
    }

    /// Texture slot for a sprite path, loading it on first use (`None`: it could not be loaded).
    fn sprite_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        path: &str,
    ) -> Option<usize> {
        let lower = path.to_ascii_lowercase();
        if let Some(&slot) = self.path_to_slot.get(&lower) {
            return self.textures[slot].as_ref().map(|_| slot);
        }
        let loaded = match GoldSrcSprite::load(vfs, &lower) {
            // One texture per top-level frame (`ent.frame` indexes entries, not images); a group
            // shows its first image here (beam/tracer sprites are never animated groups).
            Ok(spr) if !spr.entries.is_empty() => Some(
                spr.entries
                    .iter()
                    .filter_map(|e| spr.frames.get(e.first))
                    .map(|f| {
                        let view = upload_rgba_texture_mipmapped(
                            device,
                            queue,
                            &lower,
                            f.width.max(1),
                            f.height.max(1),
                            &sprite_texels(
                                spr.tex_format,
                                &f.rgba,
                                f.width.max(1),
                                f.height.max(1),
                                &self.gamma,
                            ),
                        );
                        device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some(&lower),
                            layout: &self.tex_bgl,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(&view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                                },
                            ],
                        })
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        };
        let slot = self.textures.len();
        let ok = loaded.is_some();
        self.textures.push(loaded);
        self.path_to_slot.insert(lower, slot);
        ok.then_some(slot)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: Option<&Vfs>,
        models: &ModelRegistry,
        params: &FxDrawParams,
        beams: &[FxBeam],
        points: &[FxPoint],
    ) {
        self.sync_gamma(GoldSrcGammaConfig {
            gamma: params.gamma,
            texgamma: params.texgamma,
            ..GoldSrcGammaConfig::default()
        });
        let mut prims: Vec<FxPrim> = Vec::new();

        for b in beams {
            let tex = match (b.tex, vfs) {
                (FxTex::White, _) | (_, None) => (0, 0),
                (FxTex::Dot, Some(vfs)) => self
                    .sprite_slot(device, queue, vfs, TRACER_SPRITE)
                    .map_or((0, 0), |s| (s, 0)),
                (FxTex::Model(idx), Some(vfs)) => models
                    .resolve(i32::from(idx))
                    .and_then(|h| models.get(h))
                    .map(|m| m.name.clone())
                    .and_then(|name| self.sprite_slot(device, queue, vfs, &name))
                    .map_or((0, 0), |s| (s, 0)),
            };
            let tex = if tex.0 == 0 {
                tex
            } else {
                let frames = self.textures[tex.0].as_ref().map_or(1, Vec::len).max(1);
                (tex.0, (b.frame.max(0.0) as usize) % frames)
            };
            // Corner, colour and texture position; the first and the last corner are at `start`.
            let (q, uv, ends) = if b.tex == FxTex::Dot {
                let Some(q) = streak_quad(b, params) else {
                    continue;
                };
                (
                    q,
                    [[0.0, b.v0], [0.0, b.v1], [1.0, b.v1], [1.0, b.v0]],
                    [b.color, b.color_end, b.color_end, b.color],
                )
            } else {
                (
                    beam_quad(b, params.cam_pos),
                    [[0.0, b.v0], [1.0, b.v0], [1.0, b.v1], [0.0, b.v1]],
                    [b.color, b.color, b.color_end, b.color_end],
                )
            };
            let v = |i: usize| FxVertex {
                position: q[i].to_array(),
                color: ends[i],
                uv: uv[i],
            };
            prims.push((b.additive, tex, [v(0), v(1), v(2), v(0), v(2), v(3)], 6));
        }

        for p in points {
            if p.dot {
                let corners = dot_triangle(p, params);
                let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
                let v = |i: usize| FxVertex {
                    position: corners[i].to_array(),
                    color: p.color,
                    uv: uv[i],
                };
                let (a, b, c) = (v(0), v(1), v(2));
                prims.push((p.additive, (DOT_SLOT, 0), [a, b, c, a, b, c], 3));
                continue;
            }
            let right = params.cam_right * p.size;
            let up = params.cam_up * p.size;
            let c = p.origin;
            let corners = [
                c - right - up,
                c + right - up,
                c + right + up,
                c - right + up,
            ];
            let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            let v = |i: usize| FxVertex {
                position: corners[i].to_array(),
                color: p.color,
                uv: uv[i],
            };
            prims.push((p.additive, (0, 0), [v(0), v(1), v(2), v(0), v(2), v(3)], 6));
        }

        let items: Vec<(bool, (usize, usize), u32)> =
            prims.iter().map(|&(a, t, _, n)| (a, t, n)).collect();
        self.scratch_verts.clear();
        self.draws.clear();
        for (additive, tex, idxs) in plan_fx_draws(&items) {
            let first = self.scratch_verts.len() as u32;
            for i in idxs {
                let (_, _, verts, n) = &prims[i];
                self.scratch_verts.extend_from_slice(&verts[..*n as usize]);
            }
            self.draws.push(FxDraw {
                additive,
                tex,
                first,
                count: self.scratch_verts.len() as u32 - first,
            });
        }

        queue.write_buffer(
            &self.uniform_buf,
            0,
            bytemuck::bytes_of(&fx_uniforms(params)),
        );
        self.frame_upload_bytes += std::mem::size_of::<FxUniforms>() as u64;

        if self.scratch_verts.len() > self.vertex_cap {
            self.vertex_cap = self.scratch_verts.len().next_power_of_two();
            self.vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx_vbuf"),
                size: (self.vertex_cap * std::mem::size_of::<FxVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !self.scratch_verts.is_empty() {
            queue.write_buffer(
                &self.vertex_buf,
                0,
                bytemuck::cast_slice(&self.scratch_verts),
            );
            self.frame_upload_bytes +=
                (self.scratch_verts.len() * std::mem::size_of::<FxVertex>()) as u64;
        }
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let _ = self.draw_counted(pass);
    }

    pub(crate) fn draw_counted<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> usize {
        if self.draws.is_empty() {
            return 0;
        }
        let mut draw_calls = 0usize;
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        let mut last_additive: Option<bool> = None;
        for d in &self.draws {
            let Some(Some(frames)) = self.textures.get(d.tex.0) else {
                continue;
            };
            let Some(bg) = frames.get(d.tex.1) else {
                continue;
            };
            if last_additive != Some(d.additive) {
                pass.set_pipeline(if d.additive {
                    &self.additive_pipeline
                } else {
                    &self.alpha_pipeline
                });
                last_additive = Some(d.additive);
            }
            pass.set_bind_group(1, bg, &[]);
            pass.draw(d.first..d.first + d.count, 0..1);
            draw_calls += 1;
        }
        draw_calls
    }
}

/// The frame's FX uniforms. Retail draws beams, tracers and particles with fog off (GAP-143).
fn fx_uniforms(params: &FxDrawParams) -> FxUniforms {
    FxUniforms {
        view_proj: params.view_proj.to_cols_array_2d(),
        camera_pos: [params.cam_pos.x, params.cam_pos.y, params.cam_pos.z, 1.0],
        fog_color_density: crate::render::fog::fog_uniform(
            params.fog,
            crate::render::fog::fog_application(crate::render::fog::FogDrawClass::Fx),
        ),
        gamma_params: [
            params.gamma,
            params.texgamma,
            params.brightness,
            if params.software_mode { 1.0 } else { 0.0 },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(fog: Option<([f32; 3], f32)>) -> FxDrawParams {
        FxDrawParams {
            view_proj: Mat4::IDENTITY,
            cam_pos: Vec3::ZERO,
            cam_right: Vec3::Y,
            cam_up: Vec3::Z,
            gamma: 2.5,
            texgamma: 2.0,
            brightness: 1.0,
            software_mode: false,
            fog,
        }
    }

    #[test]
    fn gap_143_fx_uniforms_never_fog_beams_or_particles() {
        let u = fx_uniforms(&params(Some(([0.5; 3], 0.01))));
        assert_eq!(u.fog_color_density, [0.0; 4]);
    }

    #[test]
    fn gap_152_beam_quad_is_a_ribbon_facing_the_camera() {
        let b = FxBeam::flat(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(100.0, 0.0, 0.0),
            4.0,
            [1.0; 4],
            true,
        );
        let q = beam_quad(&b, Vec3::new(50.0, 0.0, 100.0));
        // The beam runs along X and the camera looks down from +Z, so the ribbon widens in Y.
        assert!((q[0].y.abs() - 2.0).abs() < 1e-5 && (q[1].y.abs() - 2.0).abs() < 1e-5);
        assert!((q[0].y + q[1].y).abs() < 1e-5);
        assert_eq!(q[3].x, 100.0);
    }

    /// An eye at the origin that looks along +X: 90 degrees wide, 4:3.
    fn eye() -> FxDrawParams {
        let mut p = params(None);
        p.cam_right = Vec3::NEG_Y;
        // Clip x is -y, clip y is z / 0.75 and w is x.
        p.view_proj = Mat4::from_cols_array_2d(&[
            [0.0, 0.0, 1.0, 1.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 4.0 / 3.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ]);
        p
    }

    fn streak(start: Vec3, end: Vec3) -> FxBeam {
        FxBeam {
            tex: FxTex::Dot,
            ..FxBeam::flat(start, end, 1.0, [1.0; 4], true)
        }
    }

    fn near(a: Vec3, b: Vec3) {
        assert!((a - b).abs().max_element() < 1e-4, "{a:?} is not {b:?}");
    }

    #[test]
    fn a_streak_widens_across_its_way_on_the_screen() {
        let at = Vec3::new(100.0, 0.0, 0.0);
        // Straight to the right: half a unit up at both ends.
        let q = streak_quad(&streak(at, Vec3::new(100.0, -50.0, 0.0)), &eye()).unwrap();
        near(q[0], Vec3::new(100.0, 0.0, 0.5));
        near(q[1], Vec3::new(100.0, -50.0, 0.5));
        near(q[3], Vec3::new(100.0, 0.0, -0.5));
        // 3 right and 3 up is (0.03, 0.04) on the 4:3 screen, so the sides are 0.6 and 0.8.
        let q = streak_quad(&streak(at, Vec3::new(100.0, -3.0, 3.0)), &eye()).unwrap();
        near(q[0] - at, Vec3::new(0.0, 0.4, 0.3));
        // Straight away from the eye it has no direction and no width.
        let q = streak_quad(&streak(at, Vec3::new(200.0, 0.0, 0.0)), &eye()).unwrap();
        near(q[0], q[3]);
    }

    #[test]
    fn a_streak_from_behind_the_eye_is_drawn_only_when_it_flies_away() {
        let (behind, ahead) = (Vec3::new(-10.0, 5.0, 0.0), Vec3::new(30.0, 5.0, 0.0));
        assert!(streak_quad(&streak(ahead, behind), &eye()).is_none());
        // -10 / 40 of the way further back.
        let q = streak_quad(&streak(behind, ahead), &eye()).unwrap();
        near((q[0] + q[3]) * 0.5, Vec3::new(-20.0, 5.0, 0.0));
        near((q[1] + q[2]) * 0.5, ahead);
    }

    #[test]
    fn a_particle_is_a_corner_triangle_that_grows_with_distance() {
        let tri = |x: f32| {
            dot_triangle(
                &FxPoint {
                    origin: Vec3::new(x, 7.0, 0.0),
                    size: 1.5,
                    dot: true,
                    ..Default::default()
                },
                &eye(),
            )
        };
        for (x, side) in [(19.0, 1.5), (20.0, 1.62), (100.0, 2.1), (1000.0, 7.5)] {
            let t = tri(x);
            near(t[0], Vec3::new(x, 7.0, 0.0));
            near(t[1] - t[0], Vec3::new(0.0, 0.0, side));
            near(t[2] - t[0], Vec3::new(0.0, -side, 0.0));
        }
    }

    #[test]
    fn the_particle_disc_fills_twelve_texels_of_the_corner() {
        let t = dot_texels();
        let on: Vec<(usize, usize)> = (0..64)
            .filter(|i| t[i * 4 + 3] == 255)
            .map(|i| (i % 8, i / 8))
            .collect();
        assert_eq!(on.len(), 12);
        assert!(on.iter().all(|&(x, y)| x < 4 && y < 4));
        assert!(!on.contains(&(0, 0)) && !on.contains(&(3, 3)));
        assert!(t.as_chunks::<4>().0.iter().all(|p| p[..3] == [255; 3]));
    }

    #[test]
    fn gap_152_plan_groups_by_blend_then_texture_preserving_order() {
        let items = [
            (true, (3, 0), 6),
            (false, (0, 0), 6),
            (true, (3, 0), 6),
            (true, (0, 0), 6),
            (false, (0, 0), 6),
            (true, (3, 0), 6),
        ];
        let plan = plan_fx_draws(&items);
        let summary: Vec<(bool, (usize, usize), Vec<usize>)> = plan;
        assert_eq!(
            summary,
            vec![
                (false, (0, 0), vec![1, 4]),
                (true, (3, 0), vec![0, 2]),
                (true, (0, 0), vec![3]),
                (true, (3, 0), vec![5]),
            ]
        );
    }
}
