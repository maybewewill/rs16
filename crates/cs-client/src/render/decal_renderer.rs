//! GoldSrc decal projection renderer: loads `decals.wad` and custom player sprays
//! (`tempdecal.wad` / `pldecal.wad`), lays decals on BSP faces like retail (see `decal_place`) and
//! keeps them in a ring of `r_decals` places.

use std::collections::{BTreeMap, HashMap};

use bytemuck::{Pod, Zeroable};
use cs_assets::bsp::BspMap;
use cs_assets::gamma::{GammaTables, GoldSrcGammaConfig};
use cs_assets::wad::WadArchive;
use cs_clientcore::hud::CustomDecalInfo;
use cs_vfs::Vfs;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::render::decal_place::{DecalPlacement, decal_reach};
use crate::render::lighting::{
    TextureFilterMode, TextureKind, TextureUploadConfig, create_sampler,
    upload_rgba_texture_mipmapped_with_config,
};
use crate::render::scene::{
    EF_NODRAW, EntRenderMode, ModelKind, ModelRegistry, RenderEntity, brush_matrix,
    world_to_brush_local,
};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct DecalGpuVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// Place in the lightmap atlas; negative for a decal without light.
    pub lm_uv: [f32; 2],
    pub color: [f32; 4],
}

const NO_LIGHT: [f32; 2] = [-1.0, -1.0];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DecalUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color_density: [f32; 4],
    /// `gl_overbright`, unused, unused, 16 bit dither.
    params: [f32; 4],
}

/// First decal of the local `tempdecal.wad` / `pldecal.wad`, but only for the local player.
fn local_spray_fallback(
    player: u8,
    local: Option<u8>,
    tempdecal: Option<&WadArchive>,
    pldecal: Option<&WadArchive>,
) -> Option<cs_assets::wad::DecodedTexture> {
    if local != Some(player) {
        return None;
    }
    [tempdecal, pldecal].into_iter().flatten().find_map(|wad| {
        let first = *wad.entry_names().first()?;
        wad.decode_decal(first).ok().flatten()
    })
}

#[derive(Debug, Clone)]
pub struct DecalSpawn {
    pub origin: Vec3,
    pub decal_name: String,
    pub half_size: f32,
    pub permanent: bool,
    pub player_spray: Option<u8>,
    /// Target entity index (`0` = static world BSP, `> 0` = brush submodel entity).
    pub entity_index: u16,
    /// Optional precache model index (from `TE_BSPDECAL` or predicted brush hit); `0` falls back
    /// to the active entity's `model` in `ModelRegistry`.
    pub model_index: u16,
}

/// Active brush submodel transform & visibility extracted from the current frame's scene entities.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushEntityTransform {
    pub submodel: usize,
    pub origin: Vec3,
    pub angles: Vec3,
    pub matrix: Mat4,
    pub translucent: bool,
    /// What the render mode makes of a decal (`hw.dll` 0x1024c2c0): colour and alpha.
    pub color: [f32; 4],
    /// Only normal and alpha tested brushes light their decals.
    pub lit: bool,
}

impl BrushEntityTransform {
    const WORLD: Self = Self {
        submodel: 0,
        origin: Vec3::ZERO,
        angles: Vec3::ZERO,
        matrix: Mat4::IDENTITY,
        translucent: false,
        color: [1.0; 4],
        lit: true,
    };
}

/// Colour, alpha and whether the lightmap counts. The render effect does not change the alpha here.
fn mode_color(mode: EntRenderMode, renderamt: u8) -> ([f32; 4], bool) {
    let blend = f32::from(renderamt) / 255.0;
    match mode {
        EntRenderMode::Normal | EntRenderMode::TransAlpha => ([1.0; 4], true),
        // A brush of one colour shows no decals.
        EntRenderMode::TransColor => ([0.0; 4], false),
        EntRenderMode::TransAdd => ([blend, blend, blend, 1.0], false),
        EntRenderMode::TransTexture | EntRenderMode::Glow => ([1.0, 1.0, 1.0, blend], false),
    }
}

/// Populate `out` with active, solid, visible `*N` brush entities (`EF_NODRAW` and `SOLID_NOT`
/// entities excluded), reusing its allocation across frames.
fn fill_brush_entity_lookup(
    entities: &[RenderEntity],
    registry: &ModelRegistry,
    out: &mut HashMap<u16, BrushEntityTransform>,
) {
    out.clear();
    for e in entities {
        if (e.effects & EF_NODRAW) != 0 || e.solid == 0 {
            continue;
        }
        let Some(entry) = registry.get(e.model) else {
            continue;
        };
        if let ModelKind::Brush(sub) = entry.kind {
            let (color, lit) = mode_color(e.rendermode, e.renderamt);
            out.insert(
                e.index,
                BrushEntityTransform {
                    submodel: sub as usize,
                    origin: e.origin,
                    angles: e.angles,
                    matrix: brush_matrix(e.origin, e.angles),
                    translucent: !e.rendermode.is_opaque(),
                    color,
                    lit,
                },
            );
        }
    }
}

/// Build an entity-index lookup of active, solid, visible `*N` brush entities (`EF_NODRAW` and
/// `SOLID_NOT` entities are excluded so decals on broken `func_breakable`s or hidden brushes are
/// skipped/evicted).
pub fn build_brush_entity_lookup(
    entities: &[RenderEntity],
    registry: &ModelRegistry,
) -> HashMap<u16, BrushEntityTransform> {
    let mut out = HashMap::new();
    fill_brush_entity_lookup(entities, registry, &mut out);
    out
}

/// Puts the decal's corners, which stand in the space of its brush, into the world.
pub fn transform_decal_vertices(
    local: &[DecalGpuVertex],
    brush: &BrushEntityTransform,
    out: &mut Vec<DecalGpuVertex>,
) {
    out.extend(local.iter().map(|v| {
        let position = Vec3::from_array(v.position);
        DecalGpuVertex {
            position: brush.matrix.transform_point3(position).to_array(),
            uv: v.uv,
            lm_uv: if brush.lit { v.lm_uv } else { NO_LIGHT },
            color: brush.color,
        }
    }));
}

/// Preallocated GPU vertex budget (`4096` decals x `16` verts = `65,536` vertices) so
/// `device.create_buffer` never triggers mid-combat.
pub const MAX_PREALLOC_DECALS: usize = 4096;
pub const PREALLOC_DECAL_VERTICES: usize = MAX_PREALLOC_DECALS * 16;

struct CachedDecalTex {
    view: wgpu::TextureView,
    bg: wgpu::BindGroup,
    width: u32,
    height: u32,
    from_wad: bool,
}

/// A decal on one face. One shot can place several.
struct PlacedDecal {
    tex_id: u32,
    permanent: bool,
    entity_index: u16,
    face_index: usize,
    placement: DecalPlacement,
    /// Triangles in the space of the brush.
    local_verts: Vec<DecalGpuVertex>,
    brush: BrushEntityTransform,
    /// Decals are drawn in the order they came.
    order: u64,
}

pub struct DecalRenderer {
    color_format: wgpu::TextureFormat,
    msaa_samples: u32,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipeline: wgpu::RenderPipeline,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    filter_mode: TextureFilterMode,
    uniform_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    vertex_buf: wgpu::Buffer,
    vertex_cap: usize,
    vbuf_realloc_count: usize,
    decals_wad: Option<Option<WadArchive>>,
    tempdecal_wad: Option<Option<WadArchive>>,
    pldecal_wad: Option<Option<WadArchive>>,
    player_spray_wads: HashMap<u8, WadArchive>,
    /// Client index (`1..=32`) of the local player, whose sprays may come from the local WADs.
    local_spray_player: Option<u8>,
    md5_spray_wads: HashMap<[u8; 16], WadArchive>,
    light_bgl: wgpu::BindGroupLayout,
    light_sampler: wgpu::Sampler,
    /// The lightmap atlas of the map.
    light_bg: Option<wgpu::BindGroup>,
    light_atlas_size: [f32; 2],
    /// Per face: what to add to its texels / 16 to get the place in the atlas.
    face_light: Vec<Option<[f32; 2]>>,
    textures: Vec<CachedDecalTex>,
    tex_name_to_id: HashMap<String, u32>,
    /// The ring; a place stays empty until its first decal.
    placed: Vec<Option<PlacedDecal>>,
    last_slot: usize,
    next_order: u64,
    world_batches: Vec<(u32, u32, u32)>,
    solid_entity_batches: Vec<(u32, u32, u32)>,
    /// With the number of the brush entity the decals lie on.
    trans_entity_batches: Vec<(u16, (u32, u32, u32))>,
    scratch_verts: Vec<DecalGpuVertex>,
    scratch_brush_lookup: HashMap<u16, BrushEntityTransform>,
    dirty_vbuf: bool,
    cached_gamma: GoldSrcGammaConfig,
    cached_gamma_tables: GammaTables,
    cached_tex_cfg: TextureUploadConfig,
    frame_upload_bytes: u64,
}

fn create_decal_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("decal_pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<DecalGpuVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x2,
                    2 => Float32x2,
                    3 => Float32x4,
                ],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                // `glPolygonOffset(-1, -gl_polyoffset)`.
                constant: -4,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count.max(1),
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn procedural_decal_rgba(name: &str) -> (u32, u32, Vec<u8>) {
    let lower = name.to_ascii_lowercase();
    let size = 32u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let is_blood = lower.contains("blood");
    let is_scorch = lower.contains("scorch") || lower.contains("smscorch");
    let is_spray = lower.contains("spray") || lower.contains("lambda");
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let ny = (y as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let r = (nx * nx + ny * ny).sqrt();
            let falloff = (1.0 - r).clamp(0.0, 1.0);
            let a = (falloff * falloff * 235.0) as u8;
            if is_blood {
                rgba.extend_from_slice(&[125, 14, 14, a]);
            } else if is_scorch {
                rgba.extend_from_slice(&[24, 22, 20, a]);
            } else if is_spray {
                rgba.extend_from_slice(&[230, 140, 24, a]);
            } else {
                rgba.extend_from_slice(&[22, 22, 24, a]);
            }
        }
    }
    (size, size, rgba)
}

impl DecalRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("decal.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/decal.wgsl").into()),
        });
        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("decal_uniform_bgl"),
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
            label: Some("decal_tex_bgl"),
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
        let light_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("decal_light_bgl"),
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
            label: Some("decal_pipeline_layout"),
            bind_group_layouts: &[Some(&uniform_bgl), Some(&tex_bgl), Some(&light_bgl)],
            immediate_size: 0,
        });
        let msaa_samples = 1;
        let pipeline = create_decal_pipeline(
            device,
            &shader,
            &pipeline_layout,
            color_format,
            msaa_samples,
        );

        let filter_mode = TextureFilterMode::LinearMipmapLinear;
        let sampler = create_sampler(device, "decal_sampler", filter_mode, 1, true);
        let light_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("decal_light_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("decal_uniform_buf"),
            contents: bytemuck::bytes_of(&DecalUniforms {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                camera_pos: [0.0, 0.0, 0.0, 1.0],
                fog_color_density: [0.0, 0.0, 0.0, 0.0],
                params: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("decal_uniform_bg"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let vertex_cap = PREALLOC_DECAL_VERTICES;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("decal_vbuf"),
            size: (vertex_cap * std::mem::size_of::<DecalGpuVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let cached_gamma = GoldSrcGammaConfig::default().validated();
        let cached_gamma_tables = GammaTables::build(cached_gamma);

        Self {
            color_format,
            msaa_samples,
            shader,
            pipeline_layout,
            pipeline,
            tex_bgl,
            sampler,
            filter_mode,
            uniform_buf,
            uniform_bg,
            vertex_buf,
            vertex_cap,
            vbuf_realloc_count: 0,
            decals_wad: None,
            tempdecal_wad: None,
            pldecal_wad: None,
            player_spray_wads: HashMap::new(),
            local_spray_player: None,
            md5_spray_wads: HashMap::new(),
            light_bgl,
            light_sampler,
            light_bg: None,
            light_atlas_size: [1.0; 2],
            face_light: Vec::new(),
            textures: Vec::new(),
            tex_name_to_id: HashMap::new(),
            placed: Vec::new(),
            last_slot: 0,
            next_order: 0,
            world_batches: Vec::new(),
            solid_entity_batches: Vec::new(),
            trans_entity_batches: Vec::new(),
            scratch_verts: Vec::with_capacity(PREALLOC_DECAL_VERTICES),
            scratch_brush_lookup: HashMap::new(),
            dirty_vbuf: false,
            cached_gamma,
            cached_gamma_tables,
            cached_tex_cfg: TextureUploadConfig::default(),
            frame_upload_bytes: 0,
        }
    }

    /// `lightmap` is the live lightmap atlas of the world, so decals follow its light. Without it
    /// nothing is drawn.
    pub fn set_map(
        &mut self,
        device: &wgpu::Device,
        map: &BspMap,
        lightmap: Option<&wgpu::TextureView>,
    ) {
        self.light_bg = lightmap.map(|view| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("decal_light_bg"),
                layout: &self.light_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.light_sampler),
                    },
                ],
            })
        });
        let atlas = &map.lightmap_atlas;
        self.light_atlas_size = [atlas.width.max(1) as f32, atlas.height.max(1) as f32];
        self.face_light = vec![None; map.faces.len()];
        for rect in map.build_face_lightmap_rects() {
            self.face_light[rect.face_index] = map.face_shape(rect.face_index).map(|face| {
                [
                    rect.atlas_x as f32 - face.texture_mins[0] / 16.0 + 0.5,
                    rect.atlas_y as f32 - face.texture_mins[1] / 16.0 + 0.5,
                ]
            });
        }
    }

    pub fn clear_map(&mut self) {
        self.light_bg = None;
        self.face_light.clear();
    }

    /// Number of times the decal GPU vertex buffer had to grow after initial preallocation.
    pub fn vertex_buffer_realloc_count(&self) -> usize {
        self.vbuf_realloc_count
    }

    /// Current preallocated GPU vertex capacity of `vertex_buf` (`65,536` by default = `4096` decals).
    pub fn vertex_buffer_capacity(&self) -> usize {
        self.vertex_cap
    }

    /// Number of decal textures currently cached on the GPU.
    pub fn cached_texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Sets the local player's client index (`1..=32`) for `TE_PLAYERDECAL` sprays.
    pub fn set_local_spray_player(&mut self, player: Option<u8>) {
        if self.local_spray_player != player {
            self.local_spray_player = player;
            self.tex_name_to_id.retain(|k, _| !k.starts_with("spray:"));
        }
    }

    /// Register or replace a per-player custom `tempdecal.wad` spray archive (`TE_PLAYERDECAL`).
    pub fn register_player_spray_wad(&mut self, player: u8, wad_bytes: &[u8]) -> bool {
        let Ok(wad) = WadArchive::parse(wad_bytes.to_vec()) else {
            return false;
        };
        self.player_spray_wads.insert(player, wad);
        let prefix = format!("spray:{player}:");
        self.tex_name_to_id.retain(|k, _| !k.starts_with(&prefix));
        true
    }

    /// Sync in-memory `!MD5` custom spray WADs received from `svc_customization` / `cs-clientcore`.
    pub fn sync_custom_spray_wads(&mut self, sprays: &BTreeMap<[u8; 16], Vec<u8>>) {
        for (md5, bytes) in sprays {
            if !self.md5_spray_wads.contains_key(md5)
                && let Ok(wad) = WadArchive::parse(bytes.clone())
            {
                self.md5_spray_wads.insert(*md5, wad);
            }
        }
    }

    /// Pre-upload named decals from `decals.wad` at map load so first-shot bullet holes, scorches,
    /// and blood splatters never stall on WAD parsing or GPU texture creation.
    pub fn prewarm_decals(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        decal_names: &[&str],
    ) -> usize {
        let empty = HashMap::new();
        let mut loaded = 0usize;
        for &name in decal_names {
            if !name.is_empty() {
                let _ = self.ensure_decal_texture(device, queue, vfs, name, None, &empty);
                loaded += 1;
            }
        }
        loaded
    }

    pub(crate) fn take_upload_bytes(&mut self) -> u64 {
        std::mem::take(&mut self.frame_upload_bytes)
    }

    pub fn sync_gamma(&mut self, gamma_cfg: GoldSrcGammaConfig, tex_cfg: TextureUploadConfig) {
        let gamma_cfg = gamma_cfg.validated();
        let gamma_changed = self.cached_gamma != gamma_cfg;
        if gamma_changed {
            self.cached_gamma = gamma_cfg;
            self.cached_gamma_tables = GammaTables::build(gamma_cfg);
        }
        if gamma_changed || self.cached_tex_cfg != tex_cfg {
            self.textures.clear();
            self.tex_name_to_id.clear();
            self.placed.clear();
            self.world_batches.clear();
            self.solid_entity_batches.clear();
            self.trans_entity_batches.clear();
            self.dirty_vbuf = true;
            self.cached_tex_cfg = tex_cfg;
        }
    }

    pub fn clear(&mut self) {
        self.placed.clear();
        self.world_batches.clear();
        self.solid_entity_batches.clear();
        self.trans_entity_batches.clear();
        self.dirty_vbuf = true;
    }

    pub fn rebuild_pipelines(&mut self, device: &wgpu::Device, msaa_samples: u32) {
        let samples = msaa_samples.max(1);
        if self.msaa_samples == samples {
            return;
        }
        self.msaa_samples = samples;
        self.pipeline = create_decal_pipeline(
            device,
            &self.shader,
            &self.pipeline_layout,
            self.color_format,
            samples,
        );
    }

    pub fn set_texture_filter(&mut self, device: &wgpu::Device, mode: TextureFilterMode) {
        if self.filter_mode == mode {
            return;
        }
        self.filter_mode = mode;
        self.sampler = create_sampler(device, "decal_sampler", mode, 1, true);
        for (idx, tex) in self.textures.iter_mut().enumerate() {
            tex.bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&format!("decal_tex_bg_{idx}")),
                layout: &self.tex_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&tex.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
        }
    }

    fn load_wad(slot: &mut Option<Option<WadArchive>>, vfs: &Vfs, name: &str) {
        if slot.is_none() {
            let parsed = vfs
                .read_bytes(name)
                .ok()
                .and_then(|bytes| WadArchive::parse(bytes).ok());
            *slot = Some(parsed);
        }
    }

    fn ensure_decal_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        name: &str,
        spray_player: Option<u8>,
        custom_sprays: &HashMap<u8, CustomDecalInfo>,
    ) -> (u32, u32, u32, bool) {
        if spray_player.is_none()
            && let Some(&id) = self.tex_name_to_id.get(name)
        {
            let t = &self.textures[id as usize];
            return (id, t.width, t.height, t.from_wad);
        }
        let key = if let Some(p) = spray_player {
            format!("spray:{p}:{}", name.to_ascii_lowercase())
        } else {
            name.to_ascii_lowercase()
        };
        if let Some(&id) = self.tex_name_to_id.get(&key) {
            if spray_player.is_none() && name != key {
                self.tex_name_to_id.insert(name.to_string(), id);
            }
            let t = &self.textures[id as usize];
            return (id, t.width, t.height, t.from_wad);
        }

        Self::load_wad(&mut self.decals_wad, vfs, "decals.wad");
        Self::load_wad(&mut self.tempdecal_wad, vfs, "tempdecal.wad");
        Self::load_wad(&mut self.pldecal_wad, vfs, "pldecal.wad");

        let mut decoded = None;
        if let Some(p) = spray_player {
            // 1. Per-player registered `tempdecal.wad` spray (`TE_PLAYERDECAL`).
            if let Some(wad) = self.player_spray_wads.get(&p)
                && let Some(&first) = wad.entry_names().first()
                && let Ok(Some(d)) = wad.decode_decal(first)
            {
                decoded = Some(d);
            }
            // 2. Per-player `svc_customization` MD5 spray WAD (in-memory or VFS filename).
            if decoded.is_none()
                && let Some(info) = custom_sprays.get(&p)
            {
                if let Some(md5) = info.md5
                    && let Some(wad) = self.md5_spray_wads.get(&md5)
                    && let Some(&first) = wad.entry_names().first()
                    && let Ok(Some(d)) = wad.decode_decal(first)
                {
                    decoded = Some(d);
                }
                if decoded.is_none()
                    && !info.filename.is_empty()
                    && let Ok(bytes) = vfs.read_bytes(&info.filename)
                    && let Ok(wad) = WadArchive::parse(bytes)
                    && let Some(&first) = wad.entry_names().first()
                    && let Ok(Some(d)) = wad.decode_decal(first)
                {
                    decoded = Some(d);
                }
            }
            // 3. The local player's own `tempdecal.wad` / `pldecal.wad`, only for the local
            //    player: a remote player's spray waits for its `svc_customization`.
            if decoded.is_none() {
                decoded = local_spray_fallback(
                    p,
                    self.local_spray_player,
                    self.tempdecal_wad.as_ref().and_then(Option::as_ref),
                    self.pldecal_wad.as_ref().and_then(Option::as_ref),
                );
            }
        }
        if decoded.is_none()
            && let Some(Some(wad)) = &self.decals_wad
        {
            if let Ok(Some(d)) = wad.decode_decal(name) {
                decoded = Some(d);
            } else {
                let candidate = format!("{{{name}");
                if let Ok(Some(d)) = wad.decode_decal(&candidate) {
                    decoded = Some(d);
                }
            }
        }

        let from_wad = decoded.is_some();
        let (w, h, rgba) = match decoded {
            Some(d) => (d.width.max(1), d.height.max(1), d.rgba),
            None => procedural_decal_rgba(name),
        };
        let view = upload_rgba_texture_mipmapped_with_config(
            device,
            queue,
            &key,
            w,
            h,
            &rgba,
            Some(&self.cached_gamma_tables),
            TextureUploadConfig {
                kind: TextureKind::IndexAlpha,
                ..self.cached_tex_cfg
            },
        );
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&key),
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
        let id = self.textures.len() as u32;
        self.textures.push(CachedDecalTex {
            view,
            bg,
            width: w,
            height: h,
            from_wad,
        });
        if spray_player.is_none() && name != key {
            self.tex_name_to_id.insert(name.to_string(), id);
        }
        self.tex_name_to_id.insert(key, id);
        (id, w, h, from_wad)
    }

    /// The place for a new decal: among four or more that lie close to it on the same face the
    /// nearest one, else the next of the ring (hw.dll 0x10248170).
    fn slot_for(&mut self, new: &PlacedDecal, r_decals: usize) -> Option<usize> {
        let limit = r_decals.min(MAX_PREALLOC_DECALS);
        if limit == 0 {
            return None;
        }
        let close: Vec<(f32, u64, usize)> = self
            .placed
            .iter()
            .enumerate()
            .filter_map(|(slot, old)| {
                let old = old.as_ref()?;
                let same_face =
                    (old.entity_index, old.face_index) == (new.entity_index, new.face_index);
                if !same_face || old.permanent {
                    return None;
                }
                let distance = new.placement.distance(&old.placement)?;
                (distance < 8.0).then_some((distance, u64::MAX - old.order, slot))
            })
            .collect();
        if close.len() >= 4 {
            return close
                .into_iter()
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|(_, _, slot)| slot);
        }
        for _ in 0..limit {
            self.last_slot += 1;
            if self.last_slot >= limit {
                self.last_slot = 0;
            }
            let taken = self.placed.get(self.last_slot).and_then(Option::as_ref);
            if !taken.is_some_and(|d| d.permanent) {
                break;
            }
        }
        Some(self.last_slot)
    }

    /// `scene` holds the brush entities that a decal can be on.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_decals(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        map: &BspMap,
        spawns: &[DecalSpawn],
        r_decals: usize,
        custom_sprays: &HashMap<u8, CustomDecalInfo>,
        scene: Option<(&[RenderEntity], &ModelRegistry)>,
    ) {
        self.scratch_brush_lookup.clear();
        if spawns.iter().any(|s| s.entity_index > 0)
            && let Some((entities, registry)) = scene
        {
            fill_brush_entity_lookup(entities, registry, &mut self.scratch_brush_lookup);
        }
        for s in spawns {
            let (tex_id, width, height, from_wad) = self.ensure_decal_texture(
                device,
                queue,
                vfs,
                &s.decal_name,
                s.player_spray,
                custom_sprays,
            );
            let size = if from_wad {
                [width, height]
            } else {
                [(s.half_size * 2.0).max(4.0) as u32; 2]
            };
            let mut brush = BrushEntityTransform::WORLD;
            if s.entity_index > 0 {
                let Some(found) = self.scratch_brush_lookup.get(&s.entity_index) else {
                    continue;
                };
                brush = *found;
                if s.model_index > 0
                    && let Some((_, registry)) = scene
                    && let Some(ModelKind::Brush(sub)) = registry
                        .resolve(i32::from(s.model_index))
                        .and_then(|model| registry.get(model))
                        .map(|entry| entry.kind)
                {
                    brush.submodel = sub as usize;
                }
            }
            let Some(model) = map.models.get(brush.submodel) else {
                continue;
            };
            let center = if s.entity_index > 0 {
                world_to_brush_local(s.origin, brush.origin, brush.angles)
            } else {
                s.origin
            };
            for face_index in map.decal_faces(model.head_nodes[0], center, decal_reach(size)) {
                let Some(face) = map.face_shape(face_index) else {
                    continue;
                };
                let spray = s.player_spray.is_some();
                let Some(placement) = DecalPlacement::on_face(&face, center, size, spray) else {
                    continue;
                };
                let light = self.face_light.get(face_index).copied().flatten();
                let corners: Vec<DecalGpuVertex> = placement
                    .clip(&face)
                    .into_iter()
                    .map(|(position, uv, texel)| DecalGpuVertex {
                        position: position.to_array(),
                        uv,
                        lm_uv: light.map_or(NO_LIGHT, |add| {
                            [0, 1].map(|i| (texel[i] / 16.0 + add[i]) / self.light_atlas_size[i])
                        }),
                        color: [1.0; 4],
                    })
                    .collect();
                let local_verts = (2..corners.len())
                    .flat_map(|i| [corners[0], corners[i - 1], corners[i]])
                    .collect();
                let decal = PlacedDecal {
                    tex_id,
                    permanent: s.permanent && !spray,
                    entity_index: s.entity_index,
                    face_index,
                    placement,
                    local_verts,
                    brush,
                    order: self.next_order,
                };
                let Some(slot) = self.slot_for(&decal, r_decals) else {
                    continue;
                };
                self.next_order += 1;
                if slot >= self.placed.len() {
                    self.placed.resize_with(slot + 1, || None);
                }
                self.placed[slot] = Some(decal);
                self.dirty_vbuf = true;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view_proj: Mat4,
        camera_pos: Vec3,
        gl_overbright: bool,
        software_mode: bool,
        fog: Option<([f32; 3], f32)>,
        scene: Option<(&[RenderEntity], &ModelRegistry)>,
    ) {
        let (fog_rgb, fog_density) = fog.unwrap_or(([0.0, 0.0, 0.0], 0.0));
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        queue.write_buffer(
            &self.uniform_buf,
            0,
            bytemuck::bytes_of(&DecalUniforms {
                view_proj: view_proj.to_cols_array_2d(),
                camera_pos: [camera_pos.x, camera_pos.y, camera_pos.z, 1.0],
                fog_color_density: [fog_rgb[0], fog_rgb[1], fog_rgb[2], fog_density],
                params: [flag(gl_overbright), 0.0, 0.0, flag(software_mode)],
            }),
        );
        self.frame_upload_bytes += std::mem::size_of::<DecalUniforms>() as u64;

        if self.placed.iter().flatten().any(|d| d.entity_index > 0)
            && let Some((entities, registry)) = scene
        {
            fill_brush_entity_lookup(entities, registry, &mut self.scratch_brush_lookup);
            for place in &mut self.placed {
                let Some(decal) = place.as_mut().filter(|d| d.entity_index > 0) else {
                    continue;
                };
                match self.scratch_brush_lookup.get(&decal.entity_index) {
                    Some(brush) if *brush == decal.brush => {}
                    Some(brush) => {
                        decal.brush = *brush;
                        self.dirty_vbuf = true;
                    }
                    None => {
                        *place = None;
                        self.dirty_vbuf = true;
                    }
                }
            }
        }

        if !self.dirty_vbuf {
            return;
        }
        self.dirty_vbuf = false;
        self.world_batches.clear();
        self.solid_entity_batches.clear();
        self.trans_entity_batches.clear();
        self.scratch_verts.clear();
        let mut decals: Vec<&PlacedDecal> = self.placed.iter().flatten().collect();
        decals.sort_unstable_by_key(|d| d.order);
        for d in decals {
            let first = self.scratch_verts.len() as u32;
            transform_decal_vertices(&d.local_verts, &d.brush, &mut self.scratch_verts);
            let count = self.scratch_verts.len() as u32 - first;
            let next = (d.tex_id, first, count);
            let last = if d.entity_index == 0 {
                self.world_batches.last_mut()
            } else if d.brush.translucent {
                self.trans_entity_batches
                    .last_mut()
                    .filter(|(entity, _)| *entity == d.entity_index)
                    .map(|(_, batch)| batch)
            } else {
                self.solid_entity_batches.last_mut()
            };
            match last {
                Some(last) if last.0 == d.tex_id && last.1 + last.2 == first => last.2 += count,
                _ if d.entity_index == 0 => self.world_batches.push(next),
                _ if d.brush.translucent => self.trans_entity_batches.push((d.entity_index, next)),
                _ => self.solid_entity_batches.push(next),
            }
        }
        if self.scratch_verts.len() > self.vertex_cap {
            self.vertex_cap = self.scratch_verts.len().next_power_of_two();
            self.vbuf_realloc_count += 1;
            self.vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("decal_vbuf"),
                size: (self.vertex_cap * std::mem::size_of::<DecalGpuVertex>()) as u64,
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
                (self.scratch_verts.len() * std::mem::size_of::<DecalGpuVertex>()) as u64;
        }
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let _ = self.draw_batch_list(pass, self.world_batches.iter());
        let _ = self.draw_batch_list(pass, self.solid_entity_batches.iter());
        let _ = self.draw_batch_list(pass, self.trans_entity_batches.iter().map(|(_, b)| b));
    }

    pub fn draw_world<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let _ = self.draw_world_counted(pass);
    }

    pub fn draw_solid_entities<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let _ = self.draw_solid_entities_counted(pass);
    }

    pub(crate) fn draw_world_counted<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> usize {
        self.draw_batch_list(pass, self.world_batches.iter())
    }

    pub(crate) fn draw_solid_entities_counted<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
    ) -> usize {
        self.draw_batch_list(pass, self.solid_entity_batches.iter())
    }

    /// The decals of one translucent brush, drawn right after it.
    pub(crate) fn draw_trans_entity_counted<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        entity_index: u16,
    ) -> usize {
        let own = |(entity, batch): &'a (u16, _)| (*entity == entity_index).then_some(batch);
        self.draw_batch_list(pass, self.trans_entity_batches.iter().filter_map(own))
    }

    fn draw_batch_list<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        batches: impl Iterator<Item = &'a (u32, u32, u32)>,
    ) -> usize {
        let mut batches = batches.peekable();
        let Some(light) = self.light_bg.as_ref().filter(|_| batches.peek().is_some()) else {
            return 0;
        };
        let mut draw_calls = 0usize;
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_bind_group(2, light, &[]);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        for &(tex_id, first, count) in batches {
            if let Some(tex) = self.textures.get(tex_id as usize) {
                pass.set_bind_group(1, &tex.bg, &[]);
                pass.draw(first..(first + count), 0..1);
                draw_calls += 1;
            }
        }
        draw_calls
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gap_153_spray_wad(name: &[u8; 6]) -> cs_assets::wad::WadArchive {
        let (width, height) = (16u32, 16u32);
        let mip0 = (width * height) as usize;
        let mip1 = ((width / 2) * (height / 2)) as usize;
        let mip2 = ((width / 4) * (height / 4)) as usize;
        let mip3 = ((width / 8) * (height / 8)) as usize;
        let mut miptex = vec![0u8; 40 + mip0 + mip1 + mip2 + mip3 + 2 + 256 * 3];
        miptex[0..6].copy_from_slice(name);
        miptex[16..20].copy_from_slice(&width.to_le_bytes());
        miptex[20..24].copy_from_slice(&height.to_le_bytes());
        let off0 = 40u32;
        let off3 = off0 + (mip0 + mip1 + mip2) as u32;
        miptex[24..28].copy_from_slice(&off0.to_le_bytes());
        miptex[36..40].copy_from_slice(&off3.to_le_bytes());
        let pal_hdr = off3 as usize + mip3;
        miptex[pal_hdr..pal_hdr + 2].copy_from_slice(&256u16.to_le_bytes());
        let last = pal_hdr + 2 + 255 * 3;
        miptex[last..last + 3].copy_from_slice(&[0, 0, 255]);
        let dir_off = 12 + miptex.len();
        let mut wad = Vec::new();
        wad.extend_from_slice(b"WAD3");
        wad.extend_from_slice(&1u32.to_le_bytes());
        wad.extend_from_slice(&(dir_off as u32).to_le_bytes());
        wad.extend_from_slice(&miptex);
        let mut dir = [0u8; 32];
        dir[0..4].copy_from_slice(&12u32.to_le_bytes());
        dir[4..8].copy_from_slice(&(miptex.len() as u32).to_le_bytes());
        dir[8..12].copy_from_slice(&(miptex.len() as u32).to_le_bytes());
        dir[12] = cs_assets::wad::DECAL_MIPTEX_TYPE;
        dir[16..22].copy_from_slice(name);
        wad.extend_from_slice(&dir);
        WadArchive::parse(wad).expect("synthetic spray wad")
    }

    #[test]
    fn gap_153_local_wad_spray_never_clobbers_remote_players() {
        let temp = gap_153_spray_wad(b"{mine ");
        let pl = gap_153_spray_wad(b"{pl00 ");
        // The local player (client 3) uses its own WAD, tempdecal first then pldecal.
        let mine = local_spray_fallback(3, Some(3), Some(&temp), Some(&pl)).expect("local spray");
        assert_eq!((mine.width, mine.height), (16, 16));
        assert!(local_spray_fallback(3, Some(3), None, Some(&pl)).is_some());
        // A remote player with no customization yet gets nothing from the local files.
        assert!(local_spray_fallback(5, Some(3), Some(&temp), Some(&pl)).is_none());
        assert!(local_spray_fallback(5, None, Some(&temp), Some(&pl)).is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_de_dust2_prealloc_4096_decals_zero_reallocs_and_player_sprays() {
        let root = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if !root.join("cstrike").is_dir() {
            return;
        }
        let Ok(vfs) = Vfs::discover(Some(root), cs_vfs::VfsConfig::default()) else {
            return;
        };
        let Ok(map) = BspMap::load(&vfs, "de_dust2") else {
            return;
        };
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
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        else {
            return;
        };

        let mut dr = DecalRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
        assert_eq!(dr.vertex_buffer_capacity(), PREALLOC_DECAL_VERTICES);
        assert_eq!(dr.vertex_buffer_realloc_count(), 0);

        dr.set_map(&device, &map, None);
        let prewarmed = dr.prewarm_decals(
            &device,
            &queue,
            &vfs,
            &[
                "{shot1", "{shot2", "{shot3", "{shot4", "{shot5", "{scorch1", "{blood1",
            ],
        );
        assert_eq!(prewarmed, 7);
        assert!(dr.cached_texture_count() >= 7);

        let spawn = map
            .entities
            .iter()
            .find(|e| e.get("classname") == Some("info_player_start"))
            .and_then(|e| e.get_vec3("origin"))
            .unwrap_or(Vec3::ZERO);
        let floor_pt = (0..100)
            .map(|down| spawn - Vec3::new(0.0, 0.0, down as f32))
            .find(|&p| {
                !map.decal_faces(map.models[0].head_nodes[0], p, 1.0)
                    .is_empty()
            })
            .expect("a floor under the spawn");
        let decals: Vec<DecalSpawn> = (0..120)
            .map(|i| DecalSpawn {
                origin: floor_pt + Vec3::new((i % 10 - 5) as f32, (i / 10 - 6) as f32, 0.0) * 9.0,
                decal_name: format!("{{shot{}", (i % 5) + 1),
                half_size: 8.0,
                permanent: false,
                player_spray: None,
                entity_index: 0,
                model_index: 0,
            })
            .collect();
        let empty = HashMap::new();
        dr.spawn_decals(&device, &queue, &vfs, &map, &decals, 4096, &empty, None);
        let count = |dr: &DecalRenderer| dr.placed.iter().flatten().count();
        assert!(count(&dr) >= 100, "{}", count(&dr));

        // A spray stays when the same player sprays again.
        let sprays = [
            DecalSpawn {
                origin: floor_pt,
                decal_name: "{lambda06".into(),
                half_size: 24.0,
                permanent: false,
                player_spray: Some(1),
                entity_index: 0,
                model_index: 0,
            },
            DecalSpawn {
                origin: floor_pt + Vec3::new(16.0, 0.0, 0.0),
                decal_name: "{lambda06".into(),
                half_size: 24.0,
                permanent: false,
                player_spray: Some(2),
                entity_index: 0,
                model_index: 0,
            },
            DecalSpawn {
                origin: floor_pt + Vec3::new(32.0, 0.0, 0.0),
                decal_name: "{lambda06".into(),
                half_size: 24.0,
                permanent: false,
                player_spray: Some(1),
                entity_index: 0,
                model_index: 0,
            },
        ];
        for spray in sprays.chunks(1) {
            let before = count(&dr);
            dr.spawn_decals(&device, &queue, &vfs, &map, spray, 4096, &empty, None);
            assert!(count(&dr) > before);
        }

        // Five holes in one place: from the fifth on the nearest is replaced.
        dr.clear();
        let same = vec![decals[0].clone(); 9];
        dr.spawn_decals(&device, &queue, &vfs, &map, &same[..1], 4096, &empty, None);
        let faces = count(&dr);
        dr.spawn_decals(&device, &queue, &vfs, &map, &same[1..], 4096, &empty, None);
        assert_eq!(count(&dr), 4 * faces);
        // The ring has `r_decals` places.
        dr.clear();
        dr.spawn_decals(&device, &queue, &vfs, &map, &decals, 20, &empty, None);
        assert_eq!(count(&dr), 20);
        dr.spawn_decals(&device, &queue, &vfs, &map, &decals, 0, &empty, None);
        assert_eq!(count(&dr), 20);

        dr.prepare(
            &device,
            &queue,
            Mat4::IDENTITY,
            spawn,
            false,
            false,
            None,
            None,
        );
        assert_eq!(
            dr.vertex_buffer_realloc_count(),
            0,
            "combat decals must never trigger GPU vertex buffer reallocation"
        );
    }
}
