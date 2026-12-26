//! GoldSrc sprite (`.spr`) renderer across all 5 orientation types and all render modes, with
//! `WorldCollision` line-of-sight occlusion for `kRenderGlow`, run-length draw-call batching
//! (45-50 smoke puffs in 1 draw call), `GL_EXP2` fog, `gamma`/`texgamma`/`r_software_mode`,
//! `TextureFilterMode`, and MSAA (`1 | 4`).

use std::collections::HashMap;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use cs_assets::gamma::{GammaTables, GoldSrcGammaConfig};
use cs_assets::spr::{GoldSrcSprite, SpriteTexFormat, SpriteType};
use cs_vfs::Vfs;
use glam::Mat4;
use tracing::warn;
use wgpu::util::DeviceExt;

use crate::render::lighting::{
    TextureFilterMode, TextureKind, TextureUploadConfig, create_sampler, dither_byte,
    fill_transparent_edges, lod_bias, upload_rgba_texture_mipmapped_with_config,
};
#[cfg(feature = "rtx")]
use crate::render::scene::{EF_NODRAW, ModelKind, RenderEntity, SceneFrame, fx_blend_amount};
use crate::render::scene::{
    EntRenderMode, ModelRegistry, SpriteAxes, SpriteDraw, ViewBasis, glow_blend, sprite_axes,
    sprite_quad,
};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SpriteVertex {
    position: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SpriteUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color_density: [f32; 4],
    gamma_params: [f32; 4],
}

/// Shared camera, fog, and gamma parameters for [`SpriteRenderer::prepare`].
#[derive(Debug, Clone, Copy)]
pub struct SpritePassParams {
    pub view_proj: Mat4,
    pub gamma: f32,
    pub texgamma: f32,
    pub brightness: f32,
    pub software_mode: bool,
    pub fog: Option<([f32; 3], f32)>,
    /// Client time in seconds; selects the sub-frame of `SPR_GROUP` frames.
    pub time_sec: f32,
}

/// How a sprite quad is blended (`R_DrawSpriteModel`'s render-mode switch).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteBlend {
    /// Writes depth.
    Alpha,
    AlphaNoDepthWrite,
    Add,
    Glow,
}

pub fn sprite_blend_for(mode: EntRenderMode) -> SpriteBlend {
    match mode {
        // Mode 0 blends too, with `gl_spriteblend 1` (the default).
        EntRenderMode::Normal | EntRenderMode::TransColor | EntRenderMode::TransTexture => {
            SpriteBlend::Alpha
        }
        EntRenderMode::TransAlpha => SpriteBlend::AlphaNoDepthWrite,
        EntRenderMode::TransAdd => SpriteBlend::Add,
        EntRenderMode::Glow => SpriteBlend::Glow,
    }
}

/// What the texture of a sprite is multiplied with (`R_DrawSpriteModel`, `hw.dll` `0x10242cb0`,
/// with the colour from `0x101b3f50`): bytes, as `glColor4ub` takes them.
fn sprite_vertex_color(mode: EntRenderMode, color: [f32; 3], blend: f32) -> [f32; 4] {
    let blend = (blend * 255.0) as i32;
    match mode {
        // The original asks for a texture mode OpenGL does not have, so the one left by the last
        // thing drawn stays: `GL_REPLACE`, the texture as it is.
        EntRenderMode::TransColor => [1.0; 4],
        // Added to the picture whole, wherever the alpha of the texture is not 0.
        EntRenderMode::TransAdd | EntRenderMode::Glow => {
            let [r, g, b] =
                color.map(|c| ((blend * (c * 255.0).round() as i32) >> 8) as f32 / 255.0);
            [r, g, b, 1.0]
        }
        _ => [color[0], color[1], color[2], blend as f32 / 255.0],
    }
}

pub fn clamp_frame(frame: f32, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let f = frame as i64;
    Some(f.clamp(0, count as i64 - 1) as usize)
}

pub fn frame_extents(
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
) -> (f32, f32, f32, f32) {
    let left = origin_x as f32;
    let up = origin_y as f32;
    (left, left + width as f32, up, up - height as f32)
}

/// Texture coordinates for an explicit world-space quad (ground shadows), matching retail
/// `hw.dll:0x101f4087..0x101f4102` (`TRI_QUADS`: `(0,0), (0,1), (1,1), (1,0)`).
pub(crate) fn explicit_quad_vertices(corners: [glam::Vec3; 4]) -> [(glam::Vec3, [f32; 2]); 4] {
    [
        (corners[0], [0.0, 0.0]),
        (corners[1], [0.0, 1.0]),
        (corners[2], [1.0, 1.0]),
        (corners[3], [1.0, 0.0]),
    ]
}

/// The texels retail uploads for a frame (`GL_Upload8`, `hw.dll` `0x1023cfa0`): the palette goes
/// through the texture gamma table, an opaque frame also through the `gl_dither` step, and an
/// additive frame is opaque. The brightness that `cs_assets` keeps in the alpha of additive frames
/// is for the 2D interface; blended here it would dim every texel by itself.
///
/// The transparent texels of the other two formats take the colour of their neighbours
/// (`gl_spriteblend`, on by default), so that filtering does not darken the outline.
pub(crate) fn sprite_texels(
    format: SpriteTexFormat,
    rgba: &[u8],
    width: u32,
    height: u32,
    gamma: &GammaTables,
) -> Vec<u8> {
    let mut out = rgba.to_vec();
    gamma.apply_texgamma_rgba(&mut out);
    if matches!(format, SpriteTexFormat::Normal | SpriteTexFormat::Additive) {
        for px in out.as_chunks_mut::<4>().0 {
            *px = [
                dither_byte(px[0]),
                dither_byte(px[1]),
                dither_byte(px[2]),
                255,
            ];
        }
    } else if out.len() >= width as usize * height as usize * 4 {
        fill_transparent_edges(&mut out, width, height);
    }
    out
}

/// Sprites the original loads when the client starts (`CL_InitTEnts`, `hw.dll` `0x101ada80`), before
/// it reads `config.cfg`. They are never uploaded again, so they keep the default `gamma`.
const STARTUP_SPRITES: [&str; 6] = [
    "sprites/animglow01.spr",
    "sprites/muzzleflash1.spr",
    "sprites/muzzleflash2.spr",
    "sprites/muzzleflash3.spr",
    "sprites/richo1.spr",
    "sprites/shellchrome.spr",
];

/// The tables the texels of the sprite `path` go through, `current` being those of the settings.
pub(crate) fn sprite_gamma<'a>(path: &str, current: &'a GammaTables) -> &'a GammaTables {
    static DEFAULT: std::sync::OnceLock<GammaTables> = std::sync::OnceLock::new();
    if STARTUP_SPRITES.iter().any(|s| s.eq_ignore_ascii_case(path)) {
        DEFAULT.get_or_init(|| GammaTables::build(GoldSrcGammaConfig::default()))
    } else {
        current
    }
}

/// Sprites the retail client loads with `SPR_Load`: those have no mip levels (`hw.dll`
/// `0x1019cf80`, `0x102408f0`), so they are sharp and flicker far away.
fn has_mipmaps(path: &str) -> bool {
    !crate::grass::GRASS_SPRITES.contains(&path)
}

struct GpuFrame {
    left: f32,
    right: f32,
    up: f32,
    down: f32,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    /// The light all its texels give together, for each square unit of the frame.
    #[cfg(feature = "rtx")]
    glow: glam::Vec3,
}

/// A sprite that gives light: fire, a flare, the lamp on a bomb.
#[cfg(feature = "rtx")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fire {
    pub at: glam::Vec3,
    pub radius: f32,
    /// The light in all directions together: what falls on a thing is this by the distance squared.
    pub power: glam::Vec3,
    /// Fire, whose light in a mirror is orange whatever the texture says.
    pub burns: bool,
    /// The server has it as a thing of the map or of a plugin: the map may have its light already.
    pub placed: bool,
}

/// How much brighter a fire is than its picture on a screen can be.
#[cfg(feature = "rtx")]
pub(crate) const FIRE: f32 = 3.5;

/// The flashes of shots, whose light is a `GunFlash`, and after them signs over heads and the dust
/// of walls.
#[cfg(feature = "rtx")]
fn is_no_light(index: u16) -> bool {
    index >= crate::view::FIRST_MUZZLE_FLASH
}

#[cfg(feature = "rtx")]
pub(crate) fn glow_of(rgba: &[u8]) -> glam::Vec3 {
    let light = |c: u8| (f32::from(c) / 255.0).powf(2.2);
    let texels = rgba.as_chunks::<4>().0;
    let sum: glam::Vec3 = texels
        .iter()
        .map(|&[r, g, b, _]| glam::Vec3::new(light(r), light(g), light(b)))
        .sum();
    sum / texels.len().max(1) as f32
}

struct GpuSprite {
    sprite_type: SpriteType,
    /// Red and yellow, as fire is. Smoke, water and glass are grey.
    #[cfg(feature = "rtx")]
    burns: bool,
    frames: Vec<GpuFrame>,
    /// Top-level frames; `SpriteDraw::frame` indexes these (a group is one entry).
    entries: Vec<cs_assets::spr::SpriteEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PreparedSpriteBatch {
    sprite_idx: u32,
    frame: u32,
    first_vertex: u32,
    vertex_count: u32,
    blend: SpriteBlend,
}

fn push_sprite_batch(
    batches: &mut Vec<PreparedSpriteBatch>,
    sprite_idx: u32,
    frame: u32,
    first_vertex: u32,
    vertex_count: u32,
    blend: SpriteBlend,
) {
    if let Some(last) = batches.last_mut()
        && last.blend == blend
        && last.sprite_idx == sprite_idx
        && last.frame == frame
        && last.first_vertex + last.vertex_count == first_vertex
    {
        last.vertex_count += vertex_count;
    } else {
        batches.push(PreparedSpriteBatch {
            sprite_idx,
            frame,
            first_vertex,
            vertex_count,
            blend,
        });
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PreparedSprites {
    batch_count: usize,
    sprite_count: usize,
}

impl PreparedSprites {
    /// Number of coalesced GPU draw calls in this prepared sprite pass.
    pub fn batch_count(&self) -> usize {
        self.batch_count
    }

    /// Number of sprite quads emitted across all batches in this pass.
    pub fn sprite_count(&self) -> usize {
        self.sprite_count
    }
}

pub struct SpriteRenderer {
    color_format: wgpu::TextureFormat,
    msaa_samples: u32,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: [wgpu::RenderPipeline; 4],
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    filter_mode: TextureFilterMode,
    anisotropy: u16,
    /// See [`crate::render::lighting::lod_bias`].
    lod_bias: f32,
    uniform_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    vertex_buf: wgpu::Buffer,
    vertex_cap: usize,
    sprites: Vec<Option<GpuSprite>>,
    exact_path_to_id: HashMap<String, u32>,
    lower_path_to_id: HashMap<String, u32>,
    /// The tables the loaded sprites were uploaded with.
    gamma: GammaTables,
    scratch_verts: Vec<SpriteVertex>,
    prepared_batches: Vec<PreparedSpriteBatch>,
    /// The fire among the sprites of the frame.
    #[cfg(feature = "rtx")]
    pub(crate) fires: Vec<Fire>,
    /// The first vertex of each draw of the frame, and the end.
    draw_starts: Vec<u32>,
    frame_upload_bytes: u64,
}

fn pipeline_slot(b: SpriteBlend) -> usize {
    match b {
        SpriteBlend::Alpha => 0,
        SpriteBlend::AlphaNoDepthWrite => 1,
        SpriteBlend::Add => 2,
        SpriteBlend::Glow => 3,
    }
}

fn create_sprite_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> [wgpu::RenderPipeline; 4] {
    let alpha_blend = Some(wgpu::BlendState::ALPHA_BLENDING);
    let add_blend = Some(wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    });
    let make = |label: &str,
                blend: Option<wgpu::BlendState>,
                depth_write: bool,
                depth_compare: wgpu::CompareFunction| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<SpriteVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x2,
                        2 => Float32x4,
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
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(depth_compare),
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
    use wgpu::CompareFunction::{Always, LessEqual};
    [
        // `hw.dll` `0x10242cb0`: modes 0, 1 and 2 leave the depth mask on, 3, 4 and 5 clear it. The
        // alpha test keeps the transparent corners of a frame out of the depth buffer.
        make("sprite_alpha", alpha_blend, true, LessEqual),
        make("sprite_alpha_nodepth", alpha_blend, false, LessEqual),
        make("sprite_add", add_blend, false, LessEqual),
        make("sprite_glow", add_blend, false, Always),
    ]
}

impl SpriteRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprite.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sprite.wgsl").into()),
        });
        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite_uniform_bgl"),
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
            label: Some("sprite_tex_bgl"),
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprite_pipeline_layout"),
            bind_group_layouts: &[Some(&uniform_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });

        let msaa_samples = 1;
        let pipelines = create_sprite_pipelines(
            device,
            &shader,
            &pipeline_layout,
            color_format,
            msaa_samples,
        );

        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sprite_uniform_buf"),
            contents: bytemuck::bytes_of(&SpriteUniforms {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                camera_pos: [0.0; 4],
                fog_color_density: [0.0, 0.0, 0.0, 0.0],
                gamma_params: [2.5, 2.0, 1.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite_uniform_bg"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let filter_mode = TextureFilterMode::LinearMipmapLinear;
        let sampler = create_sampler(device, "sprite_sampler", filter_mode, 1, true);
        let vertex_cap = 6 * 256;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprite_dynamic_vbuf"),
            size: (vertex_cap * std::mem::size_of::<SpriteVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            color_format,
            msaa_samples,
            shader,
            pipeline_layout,
            pipelines,
            tex_bgl,
            sampler,
            filter_mode,
            anisotropy: 1,
            lod_bias: 0.0,
            uniform_buf,
            uniform_bg,
            vertex_buf,
            vertex_cap,
            sprites: Vec::new(),
            exact_path_to_id: HashMap::new(),
            lower_path_to_id: HashMap::new(),
            gamma: GammaTables::build(GoldSrcGammaConfig::default()),
            scratch_verts: Vec::new(),
            prepared_batches: Vec::new(),
            #[cfg(feature = "rtx")]
            fires: Vec::new(),
            draw_starts: Vec::new(),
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
        self.pipelines = create_sprite_pipelines(
            device,
            &self.shader,
            &self.pipeline_layout,
            self.color_format,
            samples,
        );
    }

    /// `gl_texturemode` and `gl_ansio`; the original sets both on every texture it loads (`hw.dll`
    /// `0x1023d260`).
    pub fn set_texture_filter(
        &mut self,
        device: &wgpu::Device,
        mode: TextureFilterMode,
        anisotropy: u16,
    ) {
        if (self.filter_mode, self.anisotropy) == (mode, anisotropy) {
            return;
        }
        (self.filter_mode, self.anisotropy) = (mode, anisotropy);
        self.sampler = create_sampler(device, "sprite_sampler", mode, anisotropy, true);
        self.lod_bias = lod_bias(device, mode, anisotropy);
        for (idx, spr) in self.sprites.iter_mut().flatten().enumerate() {
            for (fi, f) in spr.frames.iter_mut().enumerate() {
                f.bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(&format!("sprite_bg_{idx}_{fi}")),
                    layout: &self.tex_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&f.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
            }
        }
    }

    pub fn clear_cache(&mut self) {
        self.sprites.clear();
        self.exact_path_to_id.clear();
        self.lower_path_to_id.clear();
        self.prepared_batches.clear();
    }

    /// Uploads the loaded sprites again when `gamma` or `texgamma` changed, as the studio models
    /// do. (Retail keeps the textures it has until they are loaded again.)
    pub fn sync_gamma(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        cfg: GoldSrcGammaConfig,
    ) {
        let cfg = cfg.validated();
        let have = self.gamma.config;
        if (have.gamma, have.texgamma) == (cfg.gamma, cfg.texgamma) {
            return;
        }
        self.gamma = GammaTables::build(cfg);
        let paths: Vec<String> = self.lower_path_to_id.keys().cloned().collect();
        self.clear_cache();
        for path in &paths {
            self.ensure_loaded(device, queue, vfs, path);
        }
    }

    /// Number of sprites currently uploaded in GPU cache.
    pub fn cached_sprite_count(&self) -> usize {
        self.sprites.iter().filter(|s| s.is_some()).count()
    }

    /// Pre-upload `.spr` sprite textures into GPU caches at map load so combat effects never stall.
    pub fn prewarm_sprites(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        spr_paths: &[&str],
    ) -> usize {
        let mut loaded = 0usize;
        for &path in spr_paths {
            if !path.is_empty() && self.ensure_loaded(device, queue, vfs, path).is_some() {
                loaded += 1;
            }
        }
        loaded
    }

    fn ensure_loaded(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        rel_path: &str,
    ) -> Option<u32> {
        if let Some(&id) = self.exact_path_to_id.get(rel_path) {
            return self
                .sprites
                .get(id as usize)
                .and_then(|o| o.as_ref())
                .map(|_| id);
        }

        let lower = rel_path.to_ascii_lowercase();
        if let Some(&id) = self.lower_path_to_id.get(&lower) {
            self.exact_path_to_id.insert(rel_path.to_string(), id);
            return self
                .sprites
                .get(id as usize)
                .and_then(|o| o.as_ref())
                .map(|_| id);
        }

        let gamma = sprite_gamma(&lower, &self.gamma);
        let loaded = match GoldSrcSprite::load(vfs, &lower) {
            Ok(spr) if !spr.frames.is_empty() => {
                let frames = spr
                    .frames
                    .iter()
                    .map(|f| {
                        let (w, h) = (f.width.max(1), f.height.max(1));
                        let view = upload_rgba_texture_mipmapped_with_config(
                            device,
                            queue,
                            &lower,
                            w,
                            h,
                            &sprite_texels(spr.tex_format, &f.rgba, w, h, gamma),
                            None,
                            TextureUploadConfig {
                                kind: TextureKind::Rgba,
                                mipmaps: has_mipmaps(&lower),
                            },
                        );
                        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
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
                        });
                        let (left, right, up, down) =
                            frame_extents(f.origin_x, f.origin_y, f.width, f.height);
                        GpuFrame {
                            #[cfg(feature = "rtx")]
                            glow: glow_of(&f.rgba),
                            left,
                            right,
                            up,
                            down,
                            view,
                            bind_group,
                        }
                    })
                    .collect::<Vec<GpuFrame>>();
                #[cfg(feature = "rtx")]
                let all: glam::Vec3 = frames.iter().map(|f| f.glow).sum();
                Some(GpuSprite {
                    #[cfg(feature = "rtx")]
                    burns: all.x > all.z * 1.3,
                    sprite_type: spr.sprite_type,
                    frames,
                    entries: spr.entries.clone(),
                })
            }
            Ok(_) => {
                warn!(sprite = %lower, "Sprite has no frames");
                None
            }
            Err(err) => {
                warn!(sprite = %lower, %err, "Could not load sprite");
                None
            }
        };
        let is_some = loaded.is_some();
        let id = self.sprites.len() as u32;
        self.sprites.push(loaded);
        self.lower_path_to_id.insert(lower, id);
        self.exact_path_to_id.insert(rel_path.to_string(), id);
        is_some.then_some(id)
    }

    /// Finds the sprites that give light, also those behind the eye or behind a corner.
    #[cfg(feature = "rtx")]
    pub(crate) fn find_fires<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        all: impl Iterator<Item = &'a RenderEntity>,
        models: &ModelRegistry,
        frame: &SceneFrame,
    ) {
        for e in all {
            let glows = e.rendermode == EntRenderMode::Glow;
            if (!glows && e.rendermode != EntRenderMode::TransAdd)
                || e.particle
                || e.effects & EF_NODRAW != 0
                || is_no_light(e.index)
            {
                continue;
            }
            let Some(entry) = models.get(e.model).filter(|m| m.kind == ModelKind::Sprite) else {
                continue;
            };
            let Some(id) = self.ensure_loaded(device, queue, vfs, &entry.name) else {
                continue;
            };
            let Some(Some(spr)) = self.sprites.get(id as usize) else {
                continue;
            };
            let (at, time) = (clamp_frame(e.frame, spr.entries.len()), frame.time);
            let Some(image) =
                at.and_then(|at| cs_assets::spr::entry_frame_index(&spr.entries, at, time))
            else {
                continue;
            };
            let (image, view) = (&spr.frames[image], &frame.view);
            let Some(axes) = sprite_axes(spr.sprite_type, e.origin, e.angles, view) else {
                continue;
            };
            // How far away the eye is changes the picture of a glow and not its light.
            let alpha = if glows {
                f32::from(e.renderamt) / 255.0
            } else {
                fx_blend_amount(e, time, view).0 as f32 / 255.0
            };
            let paint = |c: [u8; 3]| {
                let c = if c == [0; 3] { [255; 3] } else { c };
                glam::Vec3::from(c.map(|c| f32::from(c) / 255.0))
            };
            let light = image.glow * (paint(e.rendercolor) * alpha).powf(2.2);
            // Smoke, dust and steam add to the picture as light does, but they are grey and move.
            let placed = e.index < crate::view::FIRST_TEMPENT;
            let colored = light.max_element() > light.min_element() * 1.3;
            if !(glows || colored || spr.burns || (placed && spr.entries.len() == 1)) {
                continue;
            }
            let scale = if e.scale > 0.0 { e.scale } else { 1.0 };
            let (w, h) = (image.right - image.left, image.up - image.down);
            let area = w * h * scale * scale;
            let mid = axes.right * (image.left + image.right) + axes.up * (image.up + image.down);
            // A lamp of the map is no larger than this, however wide its halo is, and what is wider
            // still is mist.
            const LAMP: f32 = 64.0;
            let lamp = if placed {
                area.min(LAMP * LAMP) * (4.0 - area.sqrt() / LAMP).clamp(0.0, 1.0)
            } else {
                area
            };
            let power = light * lamp;
            // The picture of a fire is too white to show the colour of its light.
            let deep = (power / power.max_element().max(1e-9)).powf(0.6);
            self.fires.push(Fire {
                at: axes.origin + mid * 0.5 * scale,
                radius: (area / std::f32::consts::PI).sqrt() * 0.5,
                // The little lamp of a bomb is a point of light behind its flare.
                power: power * deep * FIRE * if glows && !placed { 2.5 } else { 1.0 },
                burns: spr.burns && !glows,
                placed,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        draws: &[SpriteDraw],
        paths: &[Option<&str>],
        view: &ViewBasis,
        params: &SpritePassParams,
    ) -> PreparedSprites {
        self.prepare_iter(
            device,
            queue,
            vfs,
            draws.iter().zip(paths.iter().copied()),
            view,
            params,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_from_registry(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        draws: &[SpriteDraw],
        models: &ModelRegistry,
        view: &ViewBasis,
        params: &SpritePassParams,
    ) -> PreparedSprites {
        self.prepare_iter(
            device,
            queue,
            vfs,
            draws
                .iter()
                .map(|d| (d, models.get(d.model).map(|e| e.name.as_str()))),
            view,
            params,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_iter<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        items: impl Iterator<Item = (&'a SpriteDraw, Option<&'a str>)>,
        view: &ViewBasis,
        params: &SpritePassParams,
    ) -> PreparedSprites {
        self.sync_gamma(
            device,
            queue,
            vfs,
            GoldSrcGammaConfig {
                gamma: params.gamma,
                texgamma: params.texgamma,
                ..GoldSrcGammaConfig::default()
            },
        );
        self.scratch_verts.clear();
        self.prepared_batches.clear();
        self.draw_starts.clear();
        let mut sprite_count = 0usize;
        // Rain and smoke are hundreds of the same few sprites in a row.
        let mut last: Option<(&str, Option<u32>)> = None;

        for (d, path) in items {
            self.draw_starts.push(self.scratch_verts.len() as u32);
            let Some(path) = path else { continue };
            let index = match last {
                Some((name, index)) if name == path => index,
                _ => self.ensure_loaded(device, queue, vfs, path),
            };
            last = Some((path, index));
            let Some(sprite_idx) = index else { continue };
            let Some(Some(spr)) = self.sprites.get(sprite_idx as usize) else {
                continue;
            };
            let Some(entry_idx) = clamp_frame(d.frame, spr.entries.len()) else {
                continue;
            };
            let Some(frame_idx) =
                cs_assets::spr::entry_frame_index(&spr.entries, entry_idx, params.time_sec)
            else {
                continue;
            };
            let frame = &spr.frames[frame_idx];
            let axes = if d.quad.is_some() {
                SpriteAxes {
                    origin: d.origin,
                    right: glam::Vec3::X,
                    up: glam::Vec3::Z,
                }
            } else {
                let Some(axes) = sprite_axes(spr.sprite_type, d.origin, d.angles, view) else {
                    continue;
                };
                axes
            };
            let mut scale = d.scale;
            let mut alpha = d.blend;
            if d.mode == EntRenderMode::Glow {
                // The line-of-sight trace ran once already, when the scene was built
                // (`ViewBuilder::apply_glow_occlusion`): occluded glows never get here.
                let glow = glow_blend((d.origin - view.origin).length(), d.renderfx, d.blend);
                alpha *= glow.brightness;
                if let Some(glow_scale) = glow.scale {
                    // `R_DrawSpriteModel` (hw.dll `0x10242cb0`) takes `scale <= 0` as 1.
                    scale = if glow_scale > 0.0 { glow_scale } else { 1.0 };
                }
                if alpha <= 0.01 {
                    continue;
                }
            }
            let color = sprite_vertex_color(d.mode, d.color, alpha);
            let quad = match d.quad {
                // Explicit ground shadow quad (`hw.dll:0x101f4087..0x101f4102`).
                Some(c) => explicit_quad_vertices(c),
                None => sprite_quad(&axes, frame.left, frame.right, frame.up, frame.down, scale),
            };
            let first_vertex = self.scratch_verts.len() as u32;
            for i in [0usize, 1, 2, 0, 2, 3] {
                self.scratch_verts.push(SpriteVertex {
                    position: quad[i].0.to_array(),
                    uv: quad[i].1,
                    color,
                });
            }
            push_sprite_batch(
                &mut self.prepared_batches,
                sprite_idx,
                frame_idx as u32,
                first_vertex,
                6,
                sprite_blend_for(d.mode),
            );
            sprite_count += 1;
        }
        self.draw_starts.push(self.scratch_verts.len() as u32);

        if self.scratch_verts.len() > self.vertex_cap {
            self.vertex_cap = self.scratch_verts.len().next_power_of_two();
            self.vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprite_dynamic_vbuf"),
                size: (self.vertex_cap * std::mem::size_of::<SpriteVertex>()) as u64,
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
                (self.scratch_verts.len() * std::mem::size_of::<SpriteVertex>()) as u64;
        }
        queue.write_buffer(
            &self.uniform_buf,
            0,
            bytemuck::bytes_of(&SpriteUniforms {
                view_proj: params.view_proj.to_cols_array_2d(),
                camera_pos: [view.origin.x, view.origin.y, view.origin.z, self.lod_bias],
                fog_color_density: sprite_fog_uniform(params.fog),
                gamma_params: [
                    params.gamma,
                    params.texgamma,
                    params.brightness,
                    if params.software_mode { 1.0 } else { 0.0 },
                ],
            }),
        );
        self.frame_upload_bytes += std::mem::size_of::<SpriteUniforms>() as u64;
        PreparedSprites {
            batch_count: self.prepared_batches.len(),
            sprite_count,
        }
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, prepared: &PreparedSprites) {
        let _ = self.draw_range_counted(pass, prepared, 0..self.draw_starts.len());
    }

    /// The sprites at these places of the prepared draws.
    pub(crate) fn draw_range_counted<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        prepared: &PreparedSprites,
        draws: Range<usize>,
    ) -> usize {
        let end = self.scratch_verts.len() as u32;
        let vertex = |draw: usize| self.draw_starts.get(draw).copied().unwrap_or(end);
        let vertices = vertex(draws.start)..vertex(draws.end);
        if prepared.batch_count == 0 || vertices.is_empty() {
            return 0;
        }
        let first = self
            .prepared_batches
            .partition_point(|b| b.first_vertex + b.vertex_count <= vertices.start);
        let mut draw_calls = 0usize;
        let mut last_blend: Option<SpriteBlend> = None;
        let mut last_tex: Option<(u32, u32)> = None;
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        for b in &self.prepared_batches[first..] {
            if b.first_vertex >= vertices.end {
                break;
            }
            let Some(Some(spr)) = self.sprites.get(b.sprite_idx as usize) else {
                continue;
            };
            let Some(frame) = spr.frames.get(b.frame as usize) else {
                continue;
            };
            if last_blend != Some(b.blend) {
                pass.set_pipeline(&self.pipelines[pipeline_slot(b.blend)]);
                last_blend = Some(b.blend);
            }
            let tex_key = (b.sprite_idx, b.frame);
            if last_tex != Some(tex_key) {
                pass.set_bind_group(1, &frame.bind_group, &[]);
                last_tex = Some(tex_key);
            }
            let from = b.first_vertex.max(vertices.start);
            let to = (b.first_vertex + b.vertex_count).min(vertices.end);
            pass.draw(from..to, 0..1);
            draw_calls += 1;
        }
        draw_calls
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::scene::ModelHandle;
    use glam::Vec3;

    #[test]
    fn blend_per_render_mode() {
        assert_eq!(sprite_blend_for(EntRenderMode::Normal), SpriteBlend::Alpha);
        assert_eq!(
            sprite_blend_for(EntRenderMode::TransAlpha),
            SpriteBlend::AlphaNoDepthWrite
        );
        assert_eq!(
            sprite_blend_for(EntRenderMode::TransColor),
            SpriteBlend::Alpha
        );
        assert_eq!(
            sprite_blend_for(EntRenderMode::TransTexture),
            SpriteBlend::Alpha
        );
        assert_eq!(sprite_blend_for(EntRenderMode::TransAdd), SpriteBlend::Add);
        assert_eq!(sprite_blend_for(EntRenderMode::Glow), SpriteBlend::Glow);
    }

    #[test]
    fn frame_index_clamps() {
        assert_eq!(clamp_frame(0.0, 0), None);
        assert_eq!(clamp_frame(2.9, 5), Some(2));
        assert_eq!(clamp_frame(-3.0, 5), Some(0));
        assert_eq!(clamp_frame(99.0, 5), Some(4));
        assert_eq!(clamp_frame(f32::NAN, 5), Some(0));
    }

    #[test]
    fn frame_extents_from_disk_origin() {
        assert_eq!(frame_extents(-8, 4, 16, 8), (-8.0, 8.0, 4.0, -4.0));
    }

    #[test]
    fn coalesces_consecutive_smoke_puffs_into_one_batch_and_preserves_order() {
        let mut batches = Vec::new();
        for i in 0..50u32 {
            push_sprite_batch(&mut batches, 0, 0, i * 6, 6, SpriteBlend::AlphaNoDepthWrite);
        }
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].first_vertex, 0);
        assert_eq!(batches[0].vertex_count, 300);

        // Interleaving a different blend/sprite splits cleanly without reordering.
        batches.clear();
        push_sprite_batch(&mut batches, 0, 0, 0, 6, SpriteBlend::AlphaNoDepthWrite);
        push_sprite_batch(&mut batches, 0, 0, 6, 6, SpriteBlend::AlphaNoDepthWrite);
        push_sprite_batch(&mut batches, 1, 0, 12, 6, SpriteBlend::Add);
        push_sprite_batch(&mut batches, 0, 0, 18, 6, SpriteBlend::AlphaNoDepthWrite);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].vertex_count, 12);
        assert_eq!(batches[1].vertex_count, 6);
        assert_eq!(batches[2].vertex_count, 6);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn smoke_cloud_45_puffs_draws_in_one_draw_call_if_installed() {
        let Ok(gamedir) = std::env::var("CS16_GAMEDIR") else {
            return;
        };
        let Ok(vfs) = Vfs::open(std::path::Path::new(&gamedir), cs_vfs::VfsConfig::default())
        else {
            return;
        };
        if !vfs.exists("sprites/gas_puff_01.spr") {
            return;
        }
        let _gpu = crate::render::headless_gpu_test_lock();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }))
        else {
            return;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("sprite-batch-test"),
                required_features: wgpu::Features::empty(),
                required_limits:
                    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            }))
        else {
            return;
        };

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = SpriteRenderer::new(&device, format);
        let draws: Vec<SpriteDraw> = (0..45)
            .map(|i| SpriteDraw {
                index: 0,
                model: ModelHandle(1),
                origin: Vec3::new(150.0 + (i as f32) * 2.0, ((i % 7) as f32 - 3.0) * 12.0, 0.0),
                angles: Vec3::ZERO,
                frame: 0.0,
                scale: 2.9,
                mode: EntRenderMode::TransAlpha,
                blend: 1.0,
                renderfx: 0,
                color: [0.5, 0.5, 0.5],
                distance_sq: 10_000.0 - (i as f32),
                order: 0,
                attachment_anchor: None,
                quad: None,
            })
            .collect();
        let paths: Vec<Option<&str>> = vec![Some("sprites/gas_puff_01.spr"); 45];
        let view = ViewBasis::from_angles(Vec3::ZERO, Vec3::ZERO);
        let params = SpritePassParams {
            view_proj: Mat4::IDENTITY,
            gamma: 2.5,
            texgamma: 2.0,
            brightness: 0.0,
            software_mode: false,
            fog: None,
            time_sec: 0.0,
        };
        let prep = renderer.prepare(&device, &queue, &vfs, &draws, &paths, &view, &params);
        assert_eq!(prep.sprite_count(), 45);
        assert_eq!(
            prep.batch_count(),
            1,
            "45 gas_puff_01.spr puffs must coalesce into 1 batch"
        );

        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("spr_test_color"),
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("spr_test_depth"),
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let calls = {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("spr_test_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            renderer.draw_range_counted(&mut pass, &prep, 0..draws.len())
        };
        assert_eq!(calls, 1, "45 smoke puffs must render in 1 GPU draw call");
        queue.submit(Some(enc.finish()));
    }
}

/// Retail draws sprites with `GL_FOG` off (GAP-143), so the fog density is always zero.
fn sprite_fog_uniform(fog: Option<([f32; 3], f32)>) -> [f32; 4] {
    crate::render::fog::fog_uniform(
        fog,
        crate::render::fog::fog_application(crate::render::fog::FogDrawClass::Sprite),
    )
}

#[cfg(test)]
mod gap_143_tests {
    use super::*;

    #[test]
    fn gap_143_sprite_uniform_has_no_fog_so_additive_sprites_cannot_grey_box() {
        assert_eq!(sprite_fog_uniform(Some(([0.6, 0.6, 0.6], 0.004))), [0.0; 4]);
    }

    /// `trunc(pow(i / 255, texgamma / gamma) * 255)`, then for the opaque kinds `b | b >> 6`,
    /// evaluated outside this code base.
    #[test]
    fn sprite_texels_go_through_the_texture_gamma_table_and_additive_ones_are_opaque() {
        let rgba = [0, 16, 40, 40, 64, 128, 200, 200, 255, 0, 0, 255];
        let at = |gamma: f32| {
            GammaTables::build(GoldSrcGammaConfig {
                gamma,
                ..GoldSrcGammaConfig::default()
            })
        };
        assert_eq!(
            sprite_texels(SpriteTexFormat::Additive, &rgba, 3, 1, &at(2.5)),
            [0, 27, 57, 255, 85, 146, 211, 255, 255, 0, 0, 255]
        );
        assert_eq!(
            sprite_texels(SpriteTexFormat::Additive, &rgba, 3, 1, &at(2.2)),
            [0, 20, 47, 255, 73, 138, 207, 255, 255, 0, 0, 255]
        );
        // The palette index stays the alpha of an index-alpha frame.
        assert_eq!(
            sprite_texels(SpriteTexFormat::IndexAlpha, &rgba, 3, 1, &at(2.5)),
            [0, 27, 57, 40, 84, 146, 209, 200, 255, 0, 0, 255]
        );
        // The clear texel between two opaque ones takes their mean colour and stays clear.
        let rgba = [255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 255, 255];
        assert_eq!(
            sprite_texels(SpriteTexFormat::AlphaTest, &rgba, 3, 1, &at(2.5)),
            [255, 0, 0, 255, 127, 0, 127, 0, 0, 0, 255, 255]
        );
    }

    #[test]
    fn additive_sprites_add_their_whole_colour_and_transcolor_shows_the_texture() {
        let color = [1.0, 120.0 / 255.0, 0.0];
        let of = |mode, blend| sprite_vertex_color(mode, color, blend).map(|c| c * 255.0);
        assert_eq!(of(EntRenderMode::TransAdd, 1.0), [254.0, 119.0, 0.0, 255.0]);
        assert_eq!(
            of(EntRenderMode::Glow, 100.0 / 255.0),
            [99.0, 46.0, 0.0, 255.0]
        );
        assert_eq!(
            of(EntRenderMode::TransTexture, 0.5),
            [255.0, 120.0, 0.0, 127.0]
        );
        assert_eq!(of(EntRenderMode::TransColor, 0.1), [255.0; 4]);
    }

    #[test]
    fn sprites_loaded_at_the_start_keep_the_default_gamma() {
        let current = GammaTables::build(GoldSrcGammaConfig {
            gamma: 2.5,
            ..GoldSrcGammaConfig::default()
        });
        let gamma = |path| sprite_gamma(path, &current).config.gamma;
        assert_eq!(gamma("sprites/muzzleflash2.spr"), 2.2);
        assert_eq!(gamma("sprites/ShellChrome.spr"), 2.2);
        assert_eq!(gamma("sprites/muzzleflash4.spr"), 2.5);
        assert_eq!(gamma("sprites/zerogxplode.spr"), 2.5);
    }

    #[test]
    fn only_sprites_loaded_as_hud_sprites_have_no_mip_levels() {
        assert!(!has_mipmaps("sprites/grass_01.spr"));
        assert!(!has_mipmaps("sprites/grass_03.spr"));
        assert!(has_mipmaps("sprites/ikgrass1.spr"));
    }

    /// A synthetic `.spr`: single frame (index 0), a 3-image group with intervals 0.1 / 0.3 / 0.6
    /// (indices 1..=3), then a single frame (index 4). Three top-level frames in total.
    #[cfg(not(target_arch = "wasm32"))]
    fn grouped_spr_bytes() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(b"IDSP");
        for v in [2i32, 2, 0, 0, 1, 1, 3, 0, 0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&5u16.to_le_bytes());
        for c in 0..5u8 {
            d.extend_from_slice(&[c * 40, c * 40, c * 40]);
        }
        let frame = |d: &mut Vec<u8>, color: u8| {
            for v in [0i32, 0, 1, 1] {
                d.extend_from_slice(&v.to_le_bytes());
            }
            d.push(color);
        };
        d.extend_from_slice(&0i32.to_le_bytes());
        frame(&mut d, 0);
        d.extend_from_slice(&1i32.to_le_bytes());
        d.extend_from_slice(&3i32.to_le_bytes());
        for t in [0.1f32, 0.3, 0.6] {
            d.extend_from_slice(&t.to_le_bytes());
        }
        frame(&mut d, 1);
        frame(&mut d, 2);
        frame(&mut d, 3);
        d.extend_from_slice(&0i32.to_le_bytes());
        frame(&mut d, 4);
        d
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gap_251_spr_group_frames_are_selected_by_time_and_entry_index() {
        use crate::render::scene::ModelHandle;
        use glam::Vec3;
        let _gpu = crate::render::headless_gpu_test_lock();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }))
        else {
            eprintln!("no wgpu adapter: skipping the renderer half of gap_251");
            return;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("gap251"),
                required_features: wgpu::Features::empty(),
                required_limits:
                    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            }))
        else {
            return;
        };
        let vfs = Vfs::from_memory([("sprites/grp.spr".to_string(), grouped_spr_bytes())]);
        let mut renderer = SpriteRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
        let view = ViewBasis::from_angles(Vec3::ZERO, Vec3::ZERO);
        let draw = |frame: f32| SpriteDraw {
            index: 0,
            model: ModelHandle(1),
            origin: Vec3::new(100.0, 0.0, 0.0),
            angles: Vec3::ZERO,
            frame,
            scale: 1.0,
            mode: EntRenderMode::Normal,
            blend: 1.0,
            renderfx: 0,
            color: [1.0, 1.0, 1.0],
            distance_sq: 1.0,
            order: 0,
            attachment_anchor: None,
            quad: None,
        };
        let mut shown = |frame: f32, time: f32| {
            let params = SpritePassParams {
                view_proj: Mat4::IDENTITY,
                gamma: 2.5,
                texgamma: 2.0,
                brightness: 0.0,
                software_mode: false,
                fog: None,
                time_sec: time,
            };
            let paths = [Some("sprites/grp.spr")];
            let prep = renderer.prepare(
                &device,
                &queue,
                &vfs,
                &[draw(frame)],
                &paths,
                &view,
                &params,
            );
            assert_eq!(prep.sprite_count(), 1);
            renderer.prepared_batches[0].frame
        };
        assert_eq!(shown(0.0, 3.0), 0, "plain first frame");
        assert_eq!(
            shown(2.0, 0.0),
            4,
            "ent.frame 2 is the frame after the group"
        );
        assert_eq!(shown(1.0, 0.05), 1);
        assert_eq!(shown(1.0, 0.2), 2);
        assert_eq!(shown(1.0, 0.45), 3);
        assert_eq!(shown(1.0, 0.65), 1, "the group wraps at its full interval");
        // `prepare` took over the pass's gamma; another one uploads the loaded sprites again.
        assert_eq!(renderer.gamma.config.gamma, 2.5);
        let cfg = GoldSrcGammaConfig {
            gamma: 1.9,
            ..GoldSrcGammaConfig::default()
        };
        renderer.sync_gamma(&device, &queue, &vfs, cfg);
        assert_eq!(renderer.gamma.config.gamma, 1.9);
        assert_eq!(renderer.cached_sprite_count(), 1);
    }

    /// A sprite of one texel with this palette index; entry 4 is a light grey.
    #[cfg(not(target_arch = "wasm32"))]
    fn one_texel_spr(tex_format: i32, index: u8) -> Vec<u8> {
        let mut d = b"IDSP".to_vec();
        for v in [2i32, 2, tex_format, 0, 1, 1, 1, 0, 0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&5u16.to_le_bytes());
        for c in 0..5u8 {
            d.extend_from_slice(&[c * 50; 3]);
        }
        for v in [0i32, 0, 0, 1, 1] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.push(index);
        d
    }

    /// `hw.dll` `0x10242cb0`: a sprite of mode 0, 1 or 2 hides what is drawn behind it later, but
    /// not where its alpha is 0; the other modes hide nothing. A range draws only its sprites.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn sprites_of_the_first_three_modes_write_depth() {
        use crate::render::scene::ModelHandle;
        use glam::Vec3;
        let _gpu = crate::render::headless_gpu_test_lock();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }));
        let Ok(adapter) = adapter else {
            eprintln!("no wgpu adapter: the depth of the sprites is not checked");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("sprite_depth"),
            required_features: wgpu::Features::empty(),
            required_limits:
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .expect("device");
        let vfs = Vfs::from_memory([
            ("sprites/full.spr".to_string(), one_texel_spr(0, 4)),
            ("sprites/clear.spr".to_string(), one_texel_spr(2, 0)),
        ]);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = SpriteRenderer::new(&device, format);
        let view = ViewBasis::from_angles(Vec3::ZERO, Vec3::ZERO);
        let params = SpritePassParams {
            view_proj: Mat4::IDENTITY,
            gamma: 2.5,
            texgamma: 2.0,
            brightness: 0.0,
            software_mode: false,
            fog: None,
            time_sec: 0.0,
        };
        let size = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let target = |format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("sprite_depth"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let color_tex = target(format, wgpu::TextureUsages::COPY_SRC);
        let depth_tex = target(
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        // A red sprite before a green one, the red one drawn first: which colours are seen?
        let mut seen = |near: &str, mode: EntRenderMode, range: Range<usize>| -> (bool, bool) {
            let draw = |z: f32, mode, color| SpriteDraw {
                index: 0,
                model: ModelHandle(1),
                origin: Vec3::new(0.0, 0.0, z),
                angles: Vec3::ZERO,
                frame: 0.0,
                scale: 1.0,
                mode,
                blend: 1.0,
                renderfx: 0,
                color,
                distance_sq: 1.0,
                order: 0,
                attachment_anchor: None,
                quad: Some([
                    Vec3::new(-1.0, 1.0, z),
                    Vec3::new(-1.0, -1.0, z),
                    Vec3::new(1.0, -1.0, z),
                    Vec3::new(1.0, 1.0, z),
                ]),
            };
            let draws = [
                draw(0.3, mode, [1.0, 0.0, 0.0]),
                draw(0.6, EntRenderMode::TransAdd, [0.0, 1.0, 0.0]),
            ];
            let paths = [Some(near), Some("sprites/full.spr")];
            let prep = renderer.prepare(&device, &queue, &vfs, &draws, &paths, &view, &params);
            assert_eq!(prep.sprite_count(), 2);
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprite_depth"),
                size: 256,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sprite_depth"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                let calls = renderer.draw_range_counted(&mut pass, &prep, range.clone());
                assert_eq!(calls == 0, range.is_empty());
            }
            enc.copy_texture_to_buffer(
                color_tex.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(1),
                    },
                },
                size,
            );
            queue.submit(Some(enc.finish()));
            readback
                .slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            let mapped = readback.slice(..).get_mapped_range().expect("readback");
            (mapped[0] > 0, mapped[1] > 0)
        };
        for mode in [EntRenderMode::Normal, EntRenderMode::TransTexture] {
            assert_eq!(
                seen("sprites/full.spr", mode, 0..2),
                (true, false),
                "{mode:?}"
            );
            assert_eq!(
                seen("sprites/clear.spr", mode, 0..2),
                (false, true),
                "{mode:?}"
            );
        }
        for mode in [
            EntRenderMode::Glow,
            EntRenderMode::TransAlpha,
            EntRenderMode::TransAdd,
        ] {
            assert_eq!(
                seen("sprites/full.spr", mode, 0..2),
                (true, true),
                "{mode:?}"
            );
        }
        let mode = EntRenderMode::TransTexture;
        assert_eq!(seen("sprites/full.spr", mode, 0..1), (true, false));
        assert_eq!(seen("sprites/full.spr", mode, 1..2), (false, true));
        assert_eq!(seen("sprites/full.spr", mode, 1..1), (false, false));
    }

    #[test]
    fn gap_150_shadow_quad_uvs_match_retail_triapi_and_tint_black() {
        use crate::render::scene::{
            ModelHandle, ModelRegistry, SceneFrame, StudioShadow, build_draw_lists,
        };
        use glam::Vec3;

        let corners = [
            Vec3::new(-10.0, 10.0, 1.0),
            Vec3::new(10.0, 10.0, 1.0),
            Vec3::new(10.0, -10.0, 1.0),
            Vec3::new(-10.0, -10.0, 1.0),
        ];
        // Retail `hw.dll:0x101f4087..0x101f4102` emits UVs (0,0), (0,1), (1,1), (1,0).
        let q = explicit_quad_vertices(corners);
        assert_eq!(
            [q[0].1, q[1].1, q[2].1, q[3].1],
            [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]
        );

        #[cfg(not(target_arch = "wasm32"))]
        {
            let vfs = match Vfs::discover(None, cs_vfs::VfsConfig::default()) {
                Ok(v) => v,
                Err(err) => {
                    if std::env::var("CS16_REQUIRE_RETAIL").as_deref() == Ok("1") {
                        panic!("CS16_REQUIRE_RETAIL=1 set but retail assets missing: {err}");
                    }
                    eprintln!("skipping retail shadow_circle.spr prepare check: {err}");
                    return;
                }
            };
            let _gpu = crate::render::headless_gpu_test_lock();
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let Ok(adapter) =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                }))
            else {
                eprintln!("no wgpu adapter: skipping GPU vertex check in gap_150");
                return;
            };
            let Ok((device, queue)) = pollster::block_on(
                adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("gap150"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                }),
            ) else {
                return;
            };

            let reg =
                ModelRegistry::from_precache(&["", "maps/test.bsp", "sprites/shadow_circle.spr"]);
            let sprite_h = reg.resolve(2).unwrap_or(ModelHandle(2));
            let view = ViewBasis::from_angles(Vec3::new(0.0, 0.0, 64.0), Vec3::ZERO);
            let lists = build_draw_lists(
                &SceneFrame {
                    quads: Vec::new(),
                    time: 0.0,
                    view,
                    entities: Vec::new(),
                    shadows: vec![StudioShadow {
                        origin: Vec3::new(0.0, 0.0, 1.0),
                        normal: Vec3::Z,
                        radius: 10.0,
                        alpha: 1.0,
                        sprite: Some(sprite_h),
                        quad: corners,
                        seen: [true; 2],
                    }],
                },
                &reg,
            );
            assert_eq!(lists.sprites.len(), 1);
            assert_eq!(lists.sprites[0].color, [0.0; 3]);

            let mut renderer = SpriteRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
            let params = SpritePassParams {
                view_proj: Mat4::IDENTITY,
                gamma: 2.5,
                texgamma: 2.0,
                brightness: 0.0,
                software_mode: false,
                fog: None,
                time_sec: 0.0,
            };
            let prep = renderer.prepare_from_registry(
                &device,
                &queue,
                &vfs,
                &lists.sprites,
                &reg,
                &view,
                &params,
            );
            assert_eq!(prep.sprite_count(), 1);
            assert_eq!(renderer.prepared_batches.len(), 1);
            assert_eq!(
                renderer.prepared_batches[0].blend,
                SpriteBlend::AlphaNoDepthWrite
            );
            assert_eq!(renderer.scratch_verts.len(), 6);
            let expected_uvs = [
                [0.0, 0.0],
                [0.0, 1.0],
                [1.0, 1.0],
                [0.0, 0.0],
                [1.0, 1.0],
                [1.0, 0.0],
            ];
            for (v, want_uv) in renderer.scratch_verts.iter().zip(expected_uvs) {
                assert_eq!(v.color, [0.0, 0.0, 0.0, 1.0], "shadow vertex must be black");
                assert_eq!(v.uv, want_uv, "shadow quad UV must match hw.dll:0x101f4087");
            }

            // Render the shadow quad over a white-cleared 16x16 surface through `sprite.wgsl`
            // and verify the center pixel darkens (black shadow) rather than staying white.
            let ndc_quad = [
                Vec3::new(-1.0, 1.0, 0.5),
                Vec3::new(-1.0, -1.0, 0.5),
                Vec3::new(1.0, -1.0, 0.5),
                Vec3::new(1.0, 1.0, 0.5),
            ];
            let ndc_lists = build_draw_lists(
                &SceneFrame {
                    quads: Vec::new(),
                    time: 0.0,
                    view,
                    entities: Vec::new(),
                    shadows: vec![StudioShadow {
                        origin: Vec3::new(0.0, 0.0, 0.5),
                        normal: Vec3::Z,
                        radius: 1.0,
                        alpha: 1.0,
                        sprite: Some(sprite_h),
                        quad: ndc_quad,
                        seen: [true; 2],
                    }],
                },
                &reg,
            );
            let ndc_prep = renderer.prepare_from_registry(
                &device,
                &queue,
                &vfs,
                &ndc_lists.sprites,
                &reg,
                &view,
                &params,
            );
            let size = wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            };
            let color_tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("gap150_color"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("gap150_depth"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("gap150_readback"),
                size: 256 * 16,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let cview = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let dview = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("gap150_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &cview,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &dview,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                renderer.draw(&mut pass, &ndc_prep);
            }
            enc.copy_texture_to_buffer(
                color_tex.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(16),
                    },
                },
                size,
            );
            queue.submit(Some(enc.finish()));
            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            rx.recv().unwrap().unwrap();
            let mapped = slice.get_mapped_range().expect("map shadow readback");
            let corner = &mapped[0..4];
            let center_off = 8 * 256 + 8 * 4;
            let center = &mapped[center_off..center_off + 4];
            assert_eq!(
                &corner[..3],
                &[255, 255, 255],
                "corner stays white (transparent)"
            );
            assert!(
                center[0] < 180 && center[1] < 180 && center[2] < 180,
                "retail shadow_circle.spr must darken white floor, got center RGB={:?}",
                &center[..3]
            );
            drop(mapped);
            readback.unmap();
        }
    }
}
