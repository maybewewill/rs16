//! GoldSrc StudioModel v10 (`.mdl`) renderer:
//! - GPU skeletal bone skinning (`<= 128` 3x4 affine bone matrices per posed instance, `6,144 B`
//!   uniform buffer strictly within WebGL2's `16,384 B` limit) over static rest-pose per-submodel
//!   vertex buffers, with cached `GammaTables` and GPU `lightgammatable` LUT shading
//! - Bone controllers, 1D/9-way/2D multi-blending, `"Bip01 Spine"` lower/upper gait split,
//!   sequence crossfade interpolation, external `*01.mdl` sequence groups, and attachments
//! - All 6 `EntRenderMode`s, `RenderFx` (`GlowShell`, `Explode`, `LightMultiplier`),
//!   `STUDIO_NF_{FLATSHADE, CHROME, ADDITIVE, MASKED}`, `body` bodygroups, and `skin` families
//! - Floor `R_LightPoint` + `DLightPool`/flashlight spotlights, `GL_EXP2` fog, GoldSrc
//!   `gamma`/`texgamma`/`brightness`/`r_software_mode`, POT mipmaps + `gl_texturemode`/`gl_ansio`,
//!   and configurable MSAA (`1 | 4`).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use cs_assets::gamma::{GammaTables, GoldSrcGammaConfig};
use cs_assets::mdl::{
    BoneEvalParams, MAXSTUDIOBONES, MdlSeqEvent, PoseScratch, STUDIO_NF_ADDITIVE, STUDIO_NF_CHROME,
    STUDIO_NF_FLATSHADE, STUDIO_NF_FULLBRIGHT, STUDIO_NF_MASKED, STUDIO_NF_TWOSIDE, StudioModel,
};
use cs_clientcore::tempents::FxRandom;
use cs_vfs::Vfs;
use glam::{Mat4, Quat, Vec3};
use tracing::warn;
use wgpu::util::DeviceExt;

use crate::render::lighting::{
    GpuLightsUniform, TextureFilterMode, TextureKind, TextureUploadConfig, create_sampler,
    lod_bias, upload_rgba_texture_mipmapped, upload_rgba_texture_mipmapped_with_config,
};
use crate::render::scene::{
    EntRenderMode, FramePass, RENDERFX_DISTORT, RENDERFX_EXPLODE, RENDERFX_GLOW_SHELL,
    RENDERFX_HOLOGRAM, StudioShadow, fx_seed,
};
use crate::render::shapes::{
    BoxLight, PushShapes, ShapeVertex, StudioShapes, push_bones, push_hit_boxes,
};
use crate::render::sprite_renderer::{sprite_gamma, sprite_texels};

/// Maximum posed bones uploaded to the GPU vertex shader per studio instance (`MAXSTUDIOBONES`).
/// `128 * 3 * 16 = 6,144` bytes — strictly inside WebGL2's `16,384`-byte uniform buffer cap.
pub const MAX_GPU_BONES: usize = MAXSTUDIOBONES;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct MdlShadowVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadowUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color_density: [f32; 4],
    gamma_params: [f32; 4],
}

const SHADOW_SHADER_WGSL: &str = r#"
struct ShadowUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color_density: vec4<f32>,
    gamma_params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: ShadowUniforms;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_pos: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = u.view_proj * vec4<f32>(in.position, 1.0);
    out.color = in.color;
    out.world_pos = in.position;
    return out;
}

// How much of the colour is left in the fog: GL_EXP2 with a positive density, linear from 0 to
// -1 / density with a negative one. It counts the depth of the view like the shaders of the
// original (vs_world.vert), not the distance.
fn fog_part(world_pos: vec3<f32>, density: f32) -> f32 {
    let z = abs((u.view_proj * vec4<f32>(world_pos, 1.0)).w) * density;
    return clamp(select(1.0 + z, exp(-z * z), density > 0.0), 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var rgb = in.color.rgb;
    if u.fog_color_density.w != 0.0 {
        let f = fog_part(in.world_pos, u.fog_color_density.w);
        rgb = mix(u.fog_color_density.rgb, rgb, f);
    }
    return vec4<f32>(rgb, in.color.a);
}
"#;

/// Append a feathered octagonal translucent disc (`8` triangles = `24` vertices) on the floor plane
/// orthogonal to `shadow.normal`, centered at `shadow.origin` (`alpha = shadow.alpha` at center
/// fading to `0.0` at `shadow.radius`).
fn push_shadow_disc_vertices(shadow: &StudioShadow, verts: &mut Vec<MdlShadowVertex>) {
    const SIDES: usize = 8;
    let normal = shadow.normal.normalize_or_zero();
    if normal.length_squared() < 1e-4 || shadow.alpha <= 0.0 || shadow.radius <= 0.0 {
        return;
    }
    let ref_up = if normal.z.abs() < 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let u = normal.cross(ref_up).normalize_or_zero();
    let v = normal.cross(u).normalize_or_zero();
    let center = shadow.origin;
    let center_col = [0.0, 0.0, 0.0, shadow.alpha];
    let rim_col = [0.0, 0.0, 0.0, 0.0];

    let mut ring = [Vec3::ZERO; SIDES];
    for (i, slot) in ring.iter_mut().enumerate() {
        let ang = (i as f32) * (std::f32::consts::TAU / SIDES as f32);
        let (s, c) = ang.sin_cos();
        *slot = center + (u * c + v * s) * shadow.radius;
    }

    for i in 0..SIDES {
        let next = (i + 1) % SIDES;
        verts.push(MdlShadowVertex {
            position: center.to_array(),
            color: center_col,
        });
        verts.push(MdlShadowVertex {
            position: ring[i].to_array(),
            color: rim_col,
        });
        verts.push(MdlShadowVertex {
            position: ring[next].to_array(),
            color: rim_col,
        });
    }
}

/// Build a feathered octagonal translucent disc (`8` triangles = `24` vertices) on the floor
/// plane orthogonal to `shadow.normal`, centered at `shadow.origin` (`alpha = shadow.alpha` at
/// center fading to `0.0` at `shadow.radius`).
pub fn build_shadow_disc_vertices(shadow: &StudioShadow) -> Vec<MdlShadowVertex> {
    let mut verts = Vec::with_capacity(24);
    push_shadow_disc_vertices(shadow, &mut verts);
    verts
}

/// Static rest-pose GPU vertex uploaded once per `(bodypart, submodel)` at model load time.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MdlStaticVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    pos_bone: u32,
    norm_bone: u32,
}

/// Per-draw studio uniforms (224 bytes — fits inside one 256-byte uniform alignment slot).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MdlUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    fog_color_density: [f32; 4],
    gamma_params: [f32; 4],
    light_color: [f32; 4],
    render_color: [f32; 4],
    flags_params: [f32; 4],
    studio_light_vec: [f32; 4],
    studio_light_params: [f32; 4],
    /// Up to three entity lights: xyz = world origin, w = radius squared.
    elight_pos: [[f32; 4]; 3],
    /// xyz = linear colour (`0..=1023`), w = 1 when the slot is used.
    elight_col: [[f32; 4]; 3],
    /// See [`one_chrome_normal`].
    chrome_normal: [f32; 4],
}

/// Packed `GammaTables` (`2 x u16` per `u32`, `2,048` bytes each): `lightgammatable` (entries
/// `0..128`), `lineargammatable` (`128..256`) and `screengammatable` (`256..384`); the last two
/// are the elight round trip (`R_StudioElight`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LightGammaUniform {
    entries: [[u32; 4]; 384],
}

fn pack_light_gamma_uniform(tables: &GammaTables) -> LightGammaUniform {
    let mut entries = [[0u32; 4]; 384];
    for (i, vec) in entries.iter_mut().enumerate() {
        let table = match i / 128 {
            0 => &tables.lightgammatable,
            1 => &tables.lineargammatable,
            _ => &tables.screengammatable,
        };
        let row = i % 128;
        for (c, slot) in vec.iter_mut().enumerate() {
            let base = row * 8 + c * 2;
            let lo = u32::from(table[base]);
            let hi = u32::from(table[base + 1]);
            *slot = lo | (hi << 16);
        }
    }
    LightGammaUniform { entries }
}

/// Posed bone palette (`<= 128` 3x4 row-major affine matrices = `384 vec4<f32>` = `6,144` bytes).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MdlBonesUniform {
    rows: [[f32; 4]; MAX_GPU_BONES * 3],
}

const BONE_MATRIX_BYTES: usize = 48; // 3 * vec4<f32>
const BONE_UNIFORM_BINDING_SIZE: u64 = std::mem::size_of::<MdlBonesUniform>() as u64;

#[inline]
fn write_bone_3x4(dst: &mut [u8], m: Mat4) {
    let rows: [[f32; 4]; 3] = [
        [m.x_axis.x, m.y_axis.x, m.z_axis.x, m.w_axis.x],
        [m.x_axis.y, m.y_axis.y, m.z_axis.y, m.w_axis.y],
        [m.x_axis.z, m.y_axis.z, m.z_axis.z, m.w_axis.z],
    ];
    dst[..BONE_MATRIX_BYTES].copy_from_slice(bytemuck::bytes_of(&rows));
}

/// Default directional sun lighting vector (`sv_skyvec`) when a map has no `light_environment`.
pub const DEFAULT_SKY_VEC: Vec3 = Vec3::new(0.0, 0.0, -1.0);

/// Shared camera, lighting, fog, and gamma parameters for a [`MdlRenderer::prepare_studio`] pass.
#[derive(Debug, Clone, Copy)]
pub struct MdlPassParams {
    pub view_proj: Mat4,
    pub camera_pos: Vec3,
    pub cam_right: Vec3,
    pub cam_up: Vec3,
    pub gamma: f32,
    pub texgamma: f32,
    pub lightgamma: f32,
    pub brightness: f32,
    pub direct: f32,
    /// Without effect, as in retail on every GPU with non-power-of-two textures (see
    /// [`TextureUploadConfig`]).
    pub gl_picmip: i32,
    /// Without effect, see `gl_picmip`.
    pub gl_max_size: u32,
    /// Without effect, see `gl_picmip`.
    pub gl_round_down: i32,
    pub software_mode: bool,
    pub fog: Option<([f32; 3], f32)>,
    pub lights: GpuLightsUniform,
    /// `r_glowshellfreq`: angular speed of the glow-shell chrome origin.
    pub glow_shell_freq: f32,
}

impl Default for MdlPassParams {
    fn default() -> Self {
        Self {
            view_proj: Mat4::IDENTITY,
            camera_pos: Vec3::ZERO,
            cam_right: Vec3::Y,
            cam_up: Vec3::Z,
            gamma: 2.5,
            texgamma: 2.0,
            lightgamma: 2.5,
            brightness: 0.0,
            direct: 0.9,
            gl_picmip: 0,
            gl_max_size: 512,
            gl_round_down: 3,
            software_mode: false,
            fog: None,
            lights: GpuLightsUniform::default(),
            glow_shell_freq: 2.2,
        }
    }
}

/// A studio entity of the scene API.
pub struct StudioInstance<'a> {
    pub model_path: &'a str,
    pub transform: Mat4,
    pub sequence: i32,
    /// `entity_state_t::frame`.
    pub frame: f32,
    pub animtime: f32,
    pub framerate: f32,
    /// Client time in seconds.
    pub now: f32,
    pub body: i32,
    pub skin: i32,
    pub controllers: [u8; 4],
    pub mouth: u8,
    pub blending: [u8; 2],
    /// Lower-body gait sequence and current gait frame `(gait_seq, gait_frame)`.
    pub gait: Option<(i32, f32)>,
    /// Previous sequence crossfade `(prev_seq, prev_frame, weight_1_to_0)`.
    pub prev_sequence: Option<(i32, f32, f32)>,
    /// Optional previous-sequence blending bytes (`e.latched.prevseqblending`); when `None`,
    /// falls back to `self.blending`.
    pub prev_seq_blending: Option<[u8; 2]>,
    /// Light at the entity (`BspMap::entity_light`), `0.0..=1.0`.
    pub light_rgb: Vec3,
    /// Where that light goes to.
    pub light_dir: Vec3,
    pub rendermode: EntRenderMode,
    pub renderfx: u8,
    pub rendercolor: [f32; 3],
    pub renderamt: f32,
    pub blend: f32,
    /// The gun or the body of the own player while `cl_righthand` is on. Its back faces are drawn
    /// too, and entity lights see its normals with Y turned round (`hw.dll` `0x101f4b60`).
    pub flip_winding: bool,
    /// A studio model merged onto this one's bones (`EF_BONEMERGE`).
    pub attached_model: Option<&'a str>,
    /// Team-colored X-Ray silhouette (`spec_xray 1`) rendered through walls in a second pass.
    pub xray_color: Option<[f32; 3]>,
    /// The entity number (`elight` keys address entities: `key & 0xFFF`).
    pub entity_index: u16,
}

impl<'a> Default for StudioInstance<'a> {
    fn default() -> Self {
        Self {
            model_path: "",
            transform: Mat4::IDENTITY,
            sequence: 0,
            frame: 0.0,
            animtime: 0.0,
            framerate: 1.0,
            now: 0.0,
            body: 0,
            skin: 0,
            controllers: [127, 127, 127, 127],
            mouth: 0,
            blending: [0, 0],
            gait: None,
            prev_sequence: None,
            prev_seq_blending: None,
            light_rgb: Vec3::splat(0.8),
            light_dir: Vec3::NEG_Z,
            rendermode: EntRenderMode::Normal,
            renderfx: 0,
            rendercolor: [1.0, 1.0, 1.0],
            renderamt: 1.0,
            blend: 1.0,
            flip_winding: false,
            attached_model: None,
            xray_color: None,
            entity_index: 0,
        }
    }
}

/// `STUDIO_LOOPING` sequence flag.
pub const STUDIO_LOOPING: i32 = 1;

/// Animation frame of a studio entity: port of `R_StudioEstimateFrame` (Xash3D FWGS
/// `ref/gl/gl_studio.c:565-590`, read 2026-11-23, interpolation on).
pub fn studio_frame(
    frame: f32,
    animtime: f32,
    framerate: f32,
    now: f32,
    fps: f32,
    numframes: usize,
    looping: bool,
) -> f32 {
    let dfdt = if now < animtime {
        0.0
    } else {
        f64::from(now - animtime) * f64::from(framerate) * f64::from(fps)
    };
    let span = numframes.saturating_sub(1) as f64;
    let mut f = if numframes <= 1 {
        0.0
    } else {
        f64::from(frame * span as f32 / 256.0)
    };
    f += dfdt;
    if looping {
        if numframes > 1 {
            f -= ((f / span) as i64) as f64 * span;
        }
        if f < 0.0 {
            f += span;
        }
    } else {
        let max_f = (span - 0.001).max(0.0);
        if f >= max_f {
            f = max_f;
        }
        if f < 0.0 {
            f = 0.0;
        }
    }
    f as f32
}

/// Submodel index within body part `index` selected by the entity's `body` value.
fn bodypart_submodel_index(
    parts: &[cs_assets::mdl::MdlBodyPart],
    index: usize,
    body: i32,
) -> Option<usize> {
    let part = parts.get(index)?;
    let count = part.submodels.len() as i64;
    if count == 0 {
        return None;
    }
    let base: i64 = parts[..index].iter().try_fold(1i64, |acc, p| {
        acc.checked_mul((p.submodels.len() as i64).max(1))
    })?;
    let pick = (i64::from(body.max(0)) / base) % count;
    let idx = pick as usize;
    (idx < part.submodels.len()).then_some(idx)
}

/// Submodel of body part `index` selected by the entity's `body` value.
pub fn bodypart_submodel(
    parts: &[cs_assets::mdl::MdlBodyPart],
    index: usize,
    body: i32,
) -> Option<&cs_assets::mdl::MdlSubModel> {
    let idx = bodypart_submodel_index(parts, index, body)?;
    parts.get(index)?.submodels.get(idx)
}

struct CachedGpuTexture {
    view: wgpu::TextureView,
    bg: wgpu::BindGroup,
    flags: i32,
}

struct CachedSubModelMesh {
    skinref: usize,
    first_vertex: u32,
    vertex_count: u32,
}

struct CachedSubModelGpu {
    vertex_buf: Option<wgpu::Buffer>,
    /// The vertices with their first normals, made when the model first gets a glow shell.
    shell_buf: Option<wgpu::Buffer>,
    meshes: Vec<CachedSubModelMesh>,
}

struct CachedBodyPartGpu {
    submodels: Vec<CachedSubModelGpu>,
}

struct CachedGpuModel {
    mdl: Arc<StudioModel>,
    textures: Vec<CachedGpuTexture>,
    bodyparts: Vec<CachedBodyPartGpu>,
    model_bone_count: usize,
    gpu_bone_slots: usize,
    fallback_bone_slot: Option<u32>,
}

fn upload_mdl_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mdl: &StudioModel,
    tables: &GammaTables,
    tex_cfg: TextureUploadConfig,
    tex_bgl: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> Vec<CachedGpuTexture> {
    let mut textures = Vec::with_capacity(mdl.textures.len());
    for tex in &mdl.textures {
        let masked = (tex.flags & STUDIO_NF_MASKED) != 0;
        let cfg = TextureUploadConfig {
            kind: if masked {
                TextureKind::Masked
            } else {
                TextureKind::Opaque
            },
            ..tex_cfg
        };
        let view = upload_rgba_texture_mipmapped_with_config(
            device,
            queue,
            &tex.name,
            tex.width.max(1),
            tex.height.max(1),
            &tex.rgba,
            Some(tables),
            cfg,
        );
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&tex.name),
            layout: tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        textures.push(CachedGpuTexture {
            view,
            bg,
            flags: tex.flags,
        });
    }
    textures
}

/// The vertices of a mesh as the shader takes them. A glow shell has one normal per vertex, the
/// first one it is drawn with (`R_StudioDrawPoints`, `hw.dll` `0x101f4b60`).
fn static_vertices(
    vertices: &[cs_assets::mdl::MdlVertexRef],
    model_bone_count: usize,
    fallback_bone_slot: Option<u32>,
    shell: bool,
) -> impl Iterator<Item = MdlStaticVertex> + '_ {
    let slot = move |bone: u8| {
        if usize::from(bone) < model_bone_count {
            u32::from(bone)
        } else {
            fallback_bone_slot.unwrap_or(0)
        }
    };
    vertices.iter().map(move |v| {
        let (normal, norm_bone) = if shell {
            (v.first_normal, v.first_norm_bone)
        } else {
            (v.normal, v.norm_bone)
        };
        MdlStaticVertex {
            position: v.pos.to_array(),
            normal: normal.to_array(),
            uv: v.uv,
            pos_bone: slot(v.bone),
            norm_bone: slot(norm_bone),
        }
    })
}

/// What `R_StudioChrome` (`hw.dll` `0x101f6f40`) multiplies `1 + cos` by along one side of a skin:
/// 32 texels of the mesh's own skin, also when the glow shell puts its sprite there.
fn chrome_scale(skin_size: u32) -> f32 {
    32.0 / skin_size.max(1) as f32
}

fn build_cached_gpu_model(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mdl: StudioModel,
    tables: &GammaTables,
    tex_cfg: TextureUploadConfig,
    tex_bgl: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> CachedGpuModel {
    let textures = upload_mdl_textures(device, queue, &mdl, tables, tex_cfg, tex_bgl, sampler);

    let model_bone_count = mdl.bones.len().min(MAX_GPU_BONES);
    let mut has_oob_bone = false;
    'scan: for bp in &mdl.bodyparts {
        for sub in &bp.submodels {
            for mesh in &sub.meshes {
                for v in &mesh.vertices {
                    if usize::from(v.bone) >= model_bone_count
                        || usize::from(v.norm_bone) >= model_bone_count
                        || usize::from(v.first_norm_bone) >= model_bone_count
                    {
                        has_oob_bone = true;
                        break 'scan;
                    }
                }
            }
        }
    }
    let fallback_bone_slot = if model_bone_count == 0 {
        Some(0u32)
    } else if has_oob_bone {
        Some(model_bone_count.min(MAX_GPU_BONES - 1) as u32)
    } else {
        None
    };
    let gpu_bone_slots = match fallback_bone_slot {
        Some(fb) => (fb as usize + 1).max(model_bone_count).min(MAX_GPU_BONES),
        None => model_bone_count.max(1),
    };

    let mut bodyparts = Vec::with_capacity(mdl.bodyparts.len());
    let mut sub_verts: Vec<MdlStaticVertex> = Vec::new();
    for bp in &mdl.bodyparts {
        let mut submodels = Vec::with_capacity(bp.submodels.len());
        for sub in &bp.submodels {
            sub_verts.clear();
            let mut meshes = Vec::with_capacity(sub.meshes.len());
            for mesh in &sub.meshes {
                if mesh.vertices.is_empty() {
                    continue;
                }
                let first_vertex = sub_verts.len() as u32;
                sub_verts.extend(static_vertices(
                    &mesh.vertices,
                    model_bone_count,
                    fallback_bone_slot,
                    false,
                ));
                meshes.push(CachedSubModelMesh {
                    skinref: mesh.skinref,
                    first_vertex,
                    vertex_count: (sub_verts.len() as u32) - first_vertex,
                });
            }
            let vertex_buf = (!sub_verts.is_empty()).then(|| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mdl_static_submodel_vbuf"),
                    contents: bytemuck::cast_slice(&sub_verts),
                    usage: wgpu::BufferUsages::VERTEX,
                })
            });
            submodels.push(CachedSubModelGpu {
                vertex_buf,
                shell_buf: None,
                meshes,
            });
        }
        bodyparts.push(CachedBodyPartGpu { submodels });
    }

    CachedGpuModel {
        mdl: Arc::new(mdl),
        textures,
        bodyparts,
        model_bone_count,
        gpu_bone_slots,
        fallback_bone_slot,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MdlPipelineKind {
    Opaque,
    /// Alpha blend with depth write: every render mode but 0 and 5 (`hw.dll` `0x101f8e10`).
    Alpha,
    Additive,
    XRay,
}

/// Face-culling & winding mode matching GoldSrc `gl_studio.c`:
/// - `BackCcw`: standard world/player/left-hand viewmodels (`det >= 0`)
/// - `BackCw`: other mirrored models (`det < 0`)
/// - `TwoSided`: meshes explicitly marked `STUDIO_NF_TWOSIDE` and the own player's models with
///   `cl_righthand 1`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MdlCullMode {
    BackCcw = 0,
    BackCw = 1,
    TwoSided = 2,
}

impl MdlCullMode {
    #[inline]
    fn slot(self) -> usize {
        self as usize
    }

    #[inline]
    fn for_draw(right_handed: bool, mirrored: bool, tex_flags: i32) -> Self {
        if right_handed || (tex_flags & STUDIO_NF_TWOSIDE) != 0 {
            Self::TwoSided
        } else if mirrored {
            Self::BackCw
        } else {
            Self::BackCcw
        }
    }
}

struct MdlPipelineSet {
    opaque: wgpu::RenderPipeline,
    alpha: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    xray: wgpu::RenderPipeline,
}

impl MdlPipelineSet {
    #[inline]
    fn get(&self, kind: MdlPipelineKind) -> &wgpu::RenderPipeline {
        match kind {
            MdlPipelineKind::Opaque => &self.opaque,
            MdlPipelineKind::Alpha => &self.alpha,
            MdlPipelineKind::Additive => &self.additive,
            MdlPipelineKind::XRay => &self.xray,
        }
    }
}

#[derive(Clone, Copy)]
struct PreparedDraw {
    /// Place of the model in the instances of the pass.
    instance: usize,
    model_id: u32,
    bodypart_idx: u16,
    submodel_idx: u16,
    tex_idx: u16,
    first_vertex: u32,
    vertex_count: u32,
    uniform_slot: u32,
    bone_byte_offset: u32,
    pipe_kind: MdlPipelineKind,
    cull_mode: MdlCullMode,
    /// Bind the `sprites/shellchrome.spr` texture instead of the mesh skin.
    shell: bool,
}

/// What entity lights multiply Y of a normal with, in the space of its bone. The original turns it
/// round for the own player's models with `cl_righthand 1`, but not on chrome (`hw.dll`
/// `0x101f4b60`).
fn elight_normal_y(right_handed: bool, tex_flags: i32) -> f32 {
    if right_handed && (tex_flags & STUDIO_NF_CHROME) == 0 {
        -1.0
    } else {
        1.0
    }
}

/// Per-draw uniform slots of the selected entity lights.
fn pack_elight_uniforms(
    selected: &[crate::render::elights::StudioElight],
) -> ([[f32; 4]; 3], [[f32; 4]; 3]) {
    let mut pos = [[0.0f32; 4]; 3];
    let mut col = [[0.0f32; 4]; 3];
    for (i, e) in selected.iter().take(3).enumerate() {
        pos[i] = [e.origin.x, e.origin.y, e.origin.z, e.radius2];
        col[i] = [e.color[0], e.color[1], e.color[2], 1.0];
    }
    (pos, col)
}

/// Retail glow-shell texture (`IEngineStudio::GetChromeSprite`).
const SHELL_CHROME_SPRITE: &str = "sprites/shellchrome.spr";

/// How one studio mesh draws for an entity render mode (retail `R_SetRenderMode` for studio
/// models, `0x101f8e10`: modes 1 to 4 alpha-blend with depth writes, mode 5 blends additively
/// without) plus its fog class. Mode 1 asks for a texture mode OpenGL does not have, so the lit
/// texture stays as in mode 2.
#[derive(Debug, Clone, Copy, PartialEq)]
struct StudioDrawState {
    /// `ent_mode` of `mdl.wgsl`.
    shader_mode: f32,
    shell_offset: f32,
    pipe_kind: MdlPipelineKind,
    alpha: f32,
    fog_class: crate::render::fog::FogDrawClass,
}

fn studio_draw_state(
    rendermode: EntRenderMode,
    renderamt: f32,
    blend: f32,
    additive_tex: bool,
    shell: bool,
) -> StudioDrawState {
    use crate::render::fog::FogDrawClass;
    if shell {
        // `R_StudioDrawPoints` pushes every vertex out along its normal by `renderamt * 0.05`
        // (no clamp) and draws the chrome sprite additively at alpha 255. Fog follows the entity's
        // actual `rendermode` (`R_DrawTEntitiesOnList` `hw.dll:0x101fa8b8` disables `GL_FOG` for
        // every translucent studio entity, including its glowshell).
        return StudioDrawState {
            shader_mode: 5.0,
            shell_offset: renderamt * 255.0 * 0.05,
            pipe_kind: MdlPipelineKind::Additive,
            alpha: 1.0,
            fog_class: FogDrawClass::Studio {
                mode: rendermode,
                additive_mesh: true,
            },
        };
    }
    let (shader_mode, pipe_kind, alpha) = match rendermode {
        EntRenderMode::Normal if additive_tex => (0.0, MdlPipelineKind::Additive, 1.0),
        EntRenderMode::Normal => (0.0, MdlPipelineKind::Opaque, 1.0),
        EntRenderMode::TransColor | EntRenderMode::TransTexture | EntRenderMode::Glow => {
            (4.0, MdlPipelineKind::Alpha, blend)
        }
        EntRenderMode::TransAlpha => (3.0, MdlPipelineKind::Alpha, blend),
        EntRenderMode::TransAdd => (2.0, MdlPipelineKind::Additive, blend),
    };
    StudioDrawState {
        shader_mode,
        shell_offset: 0.0,
        pipe_kind,
        alpha,
        fog_class: FogDrawClass::Studio {
            mode: rendermode,
            additive_mesh: additive_tex,
        },
    }
}

/// The normal all vertices of a submodel reflect with, and its bone + 1. The original never goes
/// on to the next normal when it draws an additive entity (`hw.dll` `0x101f4b60`), so chrome and
/// glow shells of those take everything from normal number 0. All 0: each vertex has its own.
fn one_chrome_normal(
    mode: EntRenderMode,
    submodel: &cs_assets::mdl::MdlSubModel,
    model_bone_count: usize,
) -> [f32; 4] {
    if mode != EntRenderMode::TransAdd {
        return [0.0; 4];
    }
    let bone = usize::from(submodel.normal_zero_bone);
    let bone = if bone < model_bone_count { bone } else { 0 };
    submodel.normal_zero.extend(bone as f32 + 1.0).to_array()
}

/// World position of the glow-shell chrome origin (`hw.dll` `R_StudioDrawPoints`
/// `0x101f4f63..0x101f4fea`): `(cos(t) * 4000, sin(t) * 4000, cos(t * 0.33) * 4000)` in world
/// space with `t = cl.time * r_glowshellfreq` (never offset by `entity_origin`).
fn glow_shell_chrome_origin(freq: f32, time: f32) -> Vec3 {
    let t = f64::from(time) * f64::from(freq);
    Vec3::new(
        (t.cos() * 4000.0) as f32,
        (t.sin() * 4000.0) as f32,
        ((t * 0.33).cos() * 4000.0) as f32,
    )
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PreparedMdlPass {
    total_draws: usize,
    xray_draws: usize,
    triangles: usize,
}

impl PreparedMdlPass {
    /// Total prepared draw calls across all studio pipelines.
    pub fn total_draws(&self) -> usize {
        self.total_draws
    }

    /// Triangles of the models, without the X-Ray silhouettes.
    pub fn triangles(&self) -> usize {
        self.triangles
    }

    /// Number of wall-occluded X-Ray silhouette draw calls (`MdlPipelineKind::XRay`).
    pub fn xray_draw_count(&self) -> usize {
        self.xray_draws
    }
}

struct BoneEvalScratch {
    bones: Box<[Mat4; MAX_GPU_BONES]>,
    merged_bones: Box<[Mat4; MAX_GPU_BONES]>,
    pose: PoseScratch,
}

impl BoneEvalScratch {
    fn new() -> Self {
        Self {
            bones: Box::new([Mat4::IDENTITY; MAX_GPU_BONES]),
            merged_bones: Box::new([Mat4::IDENTITY; MAX_GPU_BONES]),
            pose: PoseScratch::default(),
        }
    }

    /// Poses `mdl` into `bones`; returns how many bones it has.
    fn evaluate(
        &mut self,
        mdl: &StudioModel,
        params: &BoneEvalParams,
        prev_seq_blending: Option<[u8; 2]>,
        root_fx: &mut dyn FnMut(Mat4) -> Mat4,
    ) -> usize {
        mdl.evaluate_bones_into(
            params,
            prev_seq_blending,
            root_fx,
            &mut self.pose,
            &mut self.bones[..],
        )
    }
}

/// The size of the root bones of a model with `kRenderFxExplode` (`client.dll` `0x1004bba0`, the
/// same for players and everything else). Retail means to shrink the model for 2 s from the first
/// use, but the flag that would store that time (`0x1011C738`) is never set, so it counts from
/// client time 0: later than 2 s into the map the model is a point.
fn explode_scale(now: f32) -> f32 {
    if now <= 0.0 {
        1.0
    } else if now <= 2.0 {
        1.0 - now * 0.5
    } else {
        0.001
    }
}

/// `StudioFxTransform` (`client.dll` `0x1004bba0`): what the effect of `inst` makes of the matrix
/// of a bone without a parent. In one of 50 calls distort and hologram stretch the model along
/// the X or the Z of the world, in one of the other 50 they move it up to 10 units along an axis.
fn studio_fx_root(inst: &StudioInstance, random: &mut FxRandom, root: Mat4) -> Mat4 {
    match inst.renderfx {
        RENDERFX_EXPLODE => root * Mat4::from_scale(Vec3::splat(explode_scale(inst.now))),
        RENDERFX_DISTORT | RENDERFX_HOLOGRAM => {
            let mut world = inst.transform * root;
            if random.long(0, 49) == 0 {
                let axis = if random.long(0, 1) == 1 { 2 } else { 0 };
                let stretch = random.float(1.0, 1.484);
                for column in [&mut world.x_axis, &mut world.y_axis, &mut world.z_axis] {
                    column[axis] *= stretch;
                }
            } else if random.long(0, 49) == 0 {
                let _ = random.long(0, 1);
                let by = random.float(-10.0, 10.0);
                world.w_axis[random.long(0, 2) as usize] += by;
            } else {
                return root;
            }
            inst.transform.inverse() * world
        }
        _ => root,
    }
}

/// The random numbers [`studio_fx_root`] takes for `inst` in this frame.
fn studio_fx_random(inst: &StudioInstance) -> FxRandom {
    FxRandom::new(fx_seed(inst.entity_index, inst.now))
}

/// How a model that hangs on the bones of `inst` moves: by its own sequence with the number of the
/// entity's, 0 if it has none with it (`client.dll` `0x10067d70`).
fn merged_params(child: &StudioModel, inst: &StudioInstance) -> BoneEvalParams {
    let sequence = usize::try_from(inst.sequence)
        .ok()
        .filter(|&s| s < child.sequences.len())
        .unwrap_or(0);
    let (fps, frames, looping) = child.sequences.get(sequence).map_or((0.0, 1, false), |s| {
        (s.fps, s.num_frames, s.flags & STUDIO_LOOPING != 0)
    });
    BoneEvalParams {
        sequence,
        frame: studio_frame(
            inst.frame,
            inst.animtime,
            inst.framerate,
            inst.now,
            fps,
            frames,
            looping,
        ),
        controller: inst.controllers,
        mouth: inst.mouth,
        ..BoneEvalParams::default()
    }
}

pub struct MdlRenderer {
    color_format: wgpu::TextureFormat,
    msaa_samples: u32,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: [MdlPipelineSet; 3],
    uniform_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,
    bone_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    filter_mode: TextureFilterMode,
    anisotropy: u16,
    /// See [`crate::render::lighting::lod_bias`].
    lod_bias: f32,
    models: Vec<Option<CachedGpuModel>>,
    exact_path_to_id: HashMap<String, u32>,
    lower_path_to_id: HashMap<String, u32>,
    uniform_buf: wgpu::Buffer,
    uniform_cap: usize,
    uniform_stride: u64,
    light_gamma_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    bone_buf: wgpu::Buffer,
    bone_buf_cap: usize,
    bone_align: usize,
    bone_bg: wgpu::BindGroup,
    shadow_shader: wgpu::ShaderModule,
    shadow_pipeline_layout: wgpu::PipelineLayout,
    shadow_pipeline: wgpu::RenderPipeline,
    shadow_uniform_buf: wgpu::Buffer,
    shadow_uniform_bg: wgpu::BindGroup,
    shadow_vbuf: wgpu::Buffer,
    shadow_vbuf_cap: usize,
    shadow_vertex_count: u32,
    cached_gamma: GoldSrcGammaConfig,
    cached_gamma_tables: GammaTables,
    shapes: StudioShapes,
    /// The bones or hit boxes of the prepared models.
    boxes: Vec<ShapeVertex>,
    /// While rays light the picture the models are drawn without light, and their hit boxes are
    /// noted here for the shadows: cubes from -1 to 1, one list a model.
    #[cfg(feature = "rtx")]
    traced: Option<Vec<Vec<Mat4>>>,
    cached_tex_cfg: TextureUploadConfig,
    prepared_draws: Vec<PreparedDraw>,
    scratch_uniform_bytes: Vec<u8>,
    scratch_bone_bytes: Vec<u8>,
    scratch_shadow_verts: Vec<MdlShadowVertex>,
    bone_scratch: BoneEvalScratch,
    frame_upload_bytes: u64,
    /// Active `TE_ELIGHT`s of the frame and the client time (see [`MdlRenderer::set_elights`]).
    elights: Vec<cs_clientcore::tempents::DynamicLight>,
    /// `sprites/shellchrome.spr` frame 0 (glow-shell texture), loaded on first use.
    shell_bg: Option<wgpu::BindGroup>,
    shell_tried: bool,
}

fn create_shadow_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mdl_shadow_pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<MdlShadowVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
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
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count.max(1),
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn create_mdl_pipeline_set(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
    cull: MdlCullMode,
) -> MdlPipelineSet {
    let (front_face, cull_mode, suffix) = match cull {
        MdlCullMode::BackCcw => (wgpu::FrontFace::Ccw, Some(wgpu::Face::Back), "ccw_back"),
        MdlCullMode::BackCw => (wgpu::FrontFace::Cw, Some(wgpu::Face::Back), "cw_back"),
        MdlCullMode::TwoSided => (wgpu::FrontFace::Ccw, None, "twoside"),
    };
    let add_blend = Some(wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    });
    let make_pipe = |label: &str,
                     blend: Option<wgpu::BlendState>,
                     depth_write: bool,
                     depth_compare: wgpu::CompareFunction| {
        let full_label = format!("{label}_{suffix}");
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(&full_label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<MdlStaticVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x3,
                        2 => Float32x2,
                        3 => Uint32,
                        4 => Uint32,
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
                front_face,
                cull_mode,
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

    MdlPipelineSet {
        opaque: make_pipe("mdl_opaque", None, true, wgpu::CompareFunction::LessEqual),
        alpha: make_pipe(
            "mdl_alpha",
            Some(wgpu::BlendState::ALPHA_BLENDING),
            true,
            wgpu::CompareFunction::LessEqual,
        ),
        additive: make_pipe(
            "mdl_additive",
            add_blend,
            false,
            wgpu::CompareFunction::LessEqual,
        ),
        xray: make_pipe(
            "mdl_xray",
            Some(wgpu::BlendState::ALPHA_BLENDING),
            false,
            wgpu::CompareFunction::Greater,
        ),
    }
}

fn create_mdl_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> [MdlPipelineSet; 3] {
    [
        create_mdl_pipeline_set(
            device,
            shader,
            layout,
            color_format,
            sample_count,
            MdlCullMode::BackCcw,
        ),
        create_mdl_pipeline_set(
            device,
            shader,
            layout,
            color_format,
            sample_count,
            MdlCullMode::BackCw,
        ),
        create_mdl_pipeline_set(
            device,
            shader,
            layout,
            color_format,
            sample_count,
            MdlCullMode::TwoSided,
        ),
    ]
}

fn create_mdl_uniform_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    raw_size: u64,
    light_gamma_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mdl_uniform_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniform_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(raw_size),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: light_gamma_buf.as_entire_binding(),
            },
        ],
    })
}

fn create_mdl_bone_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    bone_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mdl_bone_bg"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: bone_buf,
                offset: 0,
                size: wgpu::BufferSize::new(BONE_UNIFORM_BINDING_SIZE),
            }),
        }],
    })
}

impl MdlRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mdl.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/mdl.wgsl").into()),
        });

        let align = device.limits().min_uniform_buffer_offset_alignment.max(1) as u64;
        let raw_size = std::mem::size_of::<MdlUniforms>() as u64;
        let uniform_stride = raw_size.div_ceil(align) * align;

        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mdl_uniform_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(raw_size),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<LightGammaUniform>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mdl_tex_bgl"),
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

        let bone_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mdl_bone_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(BONE_UNIFORM_BINDING_SIZE),
                },
                count: None,
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mdl_pipeline_layout"),
            bind_group_layouts: &[Some(&uniform_bgl), Some(&tex_bgl), Some(&bone_bgl)],
            immediate_size: 0,
        });

        let msaa_samples = 1;
        let pipelines = create_mdl_pipelines(
            device,
            &shader,
            &pipeline_layout,
            color_format,
            msaa_samples,
        );

        let filter_mode = TextureFilterMode::LinearMipmapLinear;
        let anisotropy = 1;
        let sampler = create_sampler(device, "mdl_sampler", filter_mode, anisotropy, false);

        let uniform_cap = 256;
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mdl_dynamic_ubuf"),
            size: (uniform_cap as u64) * uniform_stride,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let cached_gamma = GoldSrcGammaConfig::default().validated();
        let cached_gamma_tables = GammaTables::build(cached_gamma);
        let light_gamma_init = pack_light_gamma_uniform(&cached_gamma_tables);
        let light_gamma_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mdl_light_gamma_lut"),
            contents: bytemuck::bytes_of(&light_gamma_init),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let uniform_bg = create_mdl_uniform_bg(
            device,
            &uniform_bgl,
            &uniform_buf,
            raw_size,
            &light_gamma_buf,
        );

        let bone_buf_cap = 64 * 1024;
        let bone_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mdl_bone_palette_ubuf"),
            size: bone_buf_cap as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bone_bg = create_mdl_bone_bg(device, &bone_bgl, &bone_buf);

        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mdl_shadow.wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_SHADER_WGSL.into()),
        });
        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mdl_shadow_bgl"),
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
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mdl_shadow_pipeline_layout"),
                bind_group_layouts: &[Some(&shadow_bgl)],
                immediate_size: 0,
            });
        let shadow_pipeline = create_shadow_pipeline(
            device,
            &shadow_shader,
            &shadow_pipeline_layout,
            color_format,
            msaa_samples,
        );
        let shadow_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mdl_shadow_ubuf"),
            contents: bytemuck::bytes_of(&ShadowUniforms {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                camera_pos: [0.0, 0.0, 0.0, 1.0],
                fog_color_density: [0.0, 0.0, 0.0, 0.0],
                gamma_params: [2.5, 2.0, 0.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let shadow_uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mdl_shadow_ubg"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_uniform_buf.as_entire_binding(),
            }],
        });
        let shadow_vbuf_cap = 1024;
        let shadow_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mdl_shadow_vbuf"),
            size: (shadow_vbuf_cap * std::mem::size_of::<MdlShadowVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            color_format,
            msaa_samples,
            shader,
            pipeline_layout,
            pipelines,
            uniform_bgl,
            tex_bgl,
            bone_bgl,
            sampler,
            filter_mode,
            anisotropy,
            lod_bias: 0.0,
            models: Vec::new(),
            exact_path_to_id: HashMap::new(),
            lower_path_to_id: HashMap::new(),
            uniform_buf,
            uniform_cap,
            uniform_stride,
            light_gamma_buf,
            uniform_bg,
            bone_buf,
            bone_buf_cap,
            bone_align: align as usize,
            bone_bg,
            shadow_shader,
            shadow_pipeline_layout,
            shadow_pipeline,
            shadow_uniform_buf,
            shadow_uniform_bg,
            shadow_vbuf,
            shadow_vbuf_cap,
            shadow_vertex_count: 0,
            cached_gamma,
            cached_gamma_tables,
            shapes: StudioShapes::None,
            boxes: Vec::new(),
            cached_tex_cfg: TextureUploadConfig::default(),
            prepared_draws: Vec::new(),
            scratch_uniform_bytes: Vec::new(),
            scratch_bone_bytes: Vec::new(),
            scratch_shadow_verts: Vec::new(),
            bone_scratch: BoneEvalScratch::new(),
            frame_upload_bytes: 0,
            shell_bg: None,
            shell_tried: false,
            elights: Vec::new(),
            #[cfg(feature = "rtx")]
            traced: None,
        }
    }

    /// The frame's entity lights; each studio entity lights itself with up to three of them
    /// (`R_StudioEntityLight`).
    #[cfg(feature = "rtx")]
    pub(super) fn set_traced(&mut self, on: bool) {
        self.traced = on.then(Vec::new);
    }

    /// The hit boxes of the prepared models.
    #[cfg(feature = "rtx")]
    pub(super) fn traced_boxes(&self) -> &[Vec<Mat4>] {
        self.traced.as_deref().unwrap_or_default()
    }

    pub fn set_elights(&mut self, elights: &[cs_clientcore::tempents::DynamicLight]) {
        self.elights.clear();
        self.elights.extend_from_slice(elights);
    }

    /// Loads `sprites/shellchrome.spr` (`kRenderFxGlowShell`), again after a change of the
    /// filter.
    fn ensure_shell_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, vfs: &Vfs) {
        if self.shell_tried {
            return;
        }
        self.shell_tried = true;
        let Ok(spr) = cs_assets::spr::GoldSrcSprite::load(vfs, SHELL_CHROME_SPRITE) else {
            warn!(sprite = SHELL_CHROME_SPRITE, "glow shell sprite missing");
            return;
        };
        let Some(f) = spr.frames.first() else {
            return;
        };
        let (width, height) = (f.width.max(1), f.height.max(1));
        let view = upload_rgba_texture_mipmapped(
            device,
            queue,
            SHELL_CHROME_SPRITE,
            width,
            height,
            &sprite_texels(
                spr.tex_format,
                &f.rgba,
                width,
                height,
                sprite_gamma(SHELL_CHROME_SPRITE, &self.cached_gamma_tables),
            ),
        );
        self.shell_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mdl_shell_chrome"),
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
        }));
    }

    /// Makes the vertices of a model's glow shell, in the order of `vertex_buf`.
    fn ensure_shell_vertices(&mut self, device: &wgpu::Device, model_id: u32) {
        let Some(Some(cached)) = self.models.get_mut(model_id as usize) else {
            return;
        };
        for (part, part_gpu) in cached.mdl.bodyparts.iter().zip(&mut cached.bodyparts) {
            for (sub, sub_gpu) in part.submodels.iter().zip(&mut part_gpu.submodels) {
                if sub_gpu.vertex_buf.is_none() || sub_gpu.shell_buf.is_some() {
                    continue;
                }
                let verts: Vec<MdlStaticVertex> = sub
                    .meshes
                    .iter()
                    .flat_map(|mesh| {
                        static_vertices(
                            &mesh.vertices,
                            cached.model_bone_count,
                            cached.fallback_bone_slot,
                            true,
                        )
                    })
                    .collect();
                sub_gpu.shell_buf = Some(device.create_buffer_init(
                    &wgpu::util::BufferInitDescriptor {
                        label: Some("mdl_shell_submodel_vbuf"),
                        contents: bytemuck::cast_slice(&verts),
                        usage: wgpu::BufferUsages::VERTEX,
                    },
                ));
            }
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
        self.pipelines = create_mdl_pipelines(
            device,
            &self.shader,
            &self.pipeline_layout,
            self.color_format,
            samples,
        );
        self.shadow_pipeline = create_shadow_pipeline(
            device,
            &self.shadow_shader,
            &self.shadow_pipeline_layout,
            self.color_format,
            samples,
        );
    }

    pub fn set_texture_filter(
        &mut self,
        device: &wgpu::Device,
        mode: TextureFilterMode,
        anisotropy: u16,
    ) {
        let clamped_aniso = anisotropy.clamp(1, 16);
        if self.filter_mode == mode && self.anisotropy == clamped_aniso {
            return;
        }
        self.filter_mode = mode;
        self.anisotropy = clamped_aniso;
        self.sampler = create_sampler(device, "mdl_sampler", mode, clamped_aniso, false);
        self.lod_bias = lod_bias(device, mode, clamped_aniso);
        self.shell_tried = false;
        for cached in self.models.iter_mut().flatten() {
            for (idx, tex) in cached.textures.iter_mut().enumerate() {
                tex.bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(&format!("mdl_tex_bg_{idx}")),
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
    }

    pub fn clear_cache(&mut self) {
        self.models.clear();
        self.exact_path_to_id.clear();
        self.lower_path_to_id.clear();
        self.prepared_draws.clear();
    }

    fn lookup_model_id(&self, model_path: &str) -> Option<u32> {
        if let Some(&id) = self.exact_path_to_id.get(model_path) {
            return Some(id);
        }
        let lower = model_path.to_ascii_lowercase();
        self.lower_path_to_id.get(&lower).copied()
    }

    fn ensure_loaded(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        rel_path: &str,
        tex_cfg: TextureUploadConfig,
    ) -> Option<u32> {
        if let Some(&id) = self.exact_path_to_id.get(rel_path) {
            return self
                .models
                .get(id as usize)
                .and_then(|o| o.as_ref())
                .map(|_| id);
        }

        let lower = rel_path.to_ascii_lowercase();
        if let Some(&id) = self.lower_path_to_id.get(&lower) {
            self.exact_path_to_id.insert(rel_path.to_string(), id);
            return self
                .models
                .get(id as usize)
                .and_then(|o| o.as_ref())
                .map(|_| id);
        }

        let loaded = match StudioModel::load(vfs, &lower) {
            Ok(mdl) => Some(build_cached_gpu_model(
                device,
                queue,
                mdl,
                &self.cached_gamma_tables,
                tex_cfg,
                &self.tex_bgl,
                &self.sampler,
            )),
            Err(err) => {
                warn!(model = %lower, %err, "Could not load StudioModel");
                None
            }
        };
        let is_some = loaded.is_some();
        let id = self.models.len() as u32;
        self.models.push(loaded);
        self.lower_path_to_id.insert(lower, id);
        self.exact_path_to_id.insert(rel_path.to_string(), id);
        is_some.then_some(id)
    }

    /// The gamma the uploaded textures were made with.
    #[cfg(test)]
    pub(crate) fn texture_gamma(&self) -> GoldSrcGammaConfig {
        self.cached_gamma
    }

    /// The models in the cache by their lower-case path.
    pub fn studio_models(&self) -> impl Iterator<Item = (&str, &Arc<StudioModel>)> {
        self.lower_path_to_id.iter().filter_map(|(path, &id)| {
            let cached = self.models.get(id as usize)?.as_ref()?;
            Some((path.as_str(), &cached.mdl))
        })
    }

    /// Number of studio models currently uploaded in GPU cache.
    pub fn cached_model_count(&self) -> usize {
        self.models.iter().filter(|m| m.is_some()).count()
    }

    /// Update gamma/texture-upload config, re-uploading textures in place for any already-cached
    /// models so prewarmed static vertex buffers are preserved across gamma changes.
    pub fn sync_gamma_and_tex_cfg(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        gamma_cfg: GoldSrcGammaConfig,
        tex_cfg: TextureUploadConfig,
    ) {
        let gamma_cfg = gamma_cfg.validated();
        let gamma_changed = self.cached_gamma != gamma_cfg;
        if gamma_changed {
            self.cached_gamma = gamma_cfg;
            self.cached_gamma_tables = GammaTables::build(gamma_cfg);
            let packed = pack_light_gamma_uniform(&self.cached_gamma_tables);
            queue.write_buffer(&self.light_gamma_buf, 0, bytemuck::bytes_of(&packed));
            self.frame_upload_bytes += std::mem::size_of::<LightGammaUniform>() as u64;
        }
        if gamma_changed || self.cached_tex_cfg != tex_cfg {
            self.cached_tex_cfg = tex_cfg;
            for cached in self.models.iter_mut().flatten() {
                cached.textures = upload_mdl_textures(
                    device,
                    queue,
                    &cached.mdl,
                    &self.cached_gamma_tables,
                    tex_cfg,
                    &self.tex_bgl,
                    &self.sampler,
                );
            }
        }
    }

    /// Pre-upload `.mdl` meshes and textures into GPU caches at map load so first-shot combat
    /// never stalls on disk I/O or buffer creation.
    pub fn prewarm_models(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        mdl_paths: &[&str],
    ) -> usize {
        let tex_cfg = self.cached_tex_cfg;
        let mut loaded = 0usize;
        for &path in mdl_paths {
            if !path.is_empty()
                && self
                    .ensure_loaded(device, queue, vfs, path, tex_cfg)
                    .is_some()
            {
                loaded += 1;
            }
        }
        loaded
    }

    /// Evaluate the 4 world-space attachment points of a studio model from cached GPU data.
    pub fn query_attachments(
        &self,
        model_path: &str,
        params: &BoneEvalParams,
        entity_transform: Mat4,
    ) -> Option<[Vec3; 4]> {
        self.query_attachments_ex(model_path, params, None, entity_transform)
    }

    /// Evaluate the 4 world-space attachment points of a cached studio model with explicit
    /// `prev_seq_blending` support.
    pub fn query_attachments_ex(
        &self,
        model_path: &str,
        params: &BoneEvalParams,
        prev_seq_blending: Option<[u8; 2]>,
        entity_transform: Mat4,
    ) -> Option<[Vec3; 4]> {
        let id = self.lookup_model_id(model_path)?;
        let cached = self.models.get(id as usize)?.as_ref()?;
        let bones = cached.mdl.evaluate_bones_full_ex(params, prev_seq_blending);
        Some(cached.mdl.evaluate_attachments(entity_transform, &bones))
    }

    /// Where the flash of a barrel is, `None` for a model that has no such attachment.
    #[cfg(feature = "rtx")]
    pub fn barrel_end(&self, inst: &StudioInstance<'_>, attachment: u8) -> Option<Vec3> {
        let count = |path: &str| {
            let id = self.lookup_model_id(path)? as usize;
            Some(self.models.get(id)?.as_ref()?.mdl.attachments.len())
        };
        let held = inst.attached_model.and_then(count).filter(|n| *n > 0);
        let count = held.or_else(|| count(inst.model_path))?;
        let ends = self.query_instance_attachments(inst)?;
        ends.get(usize::from(attachment))
            .copied()
            .filter(|p| usize::from(attachment) < count && p.is_finite())
    }

    /// Evaluate the 4 world-space attachment points for a posed [`StudioInstance`] directly
    /// (supporting viewmodel `5001/5011/5021/5031` and 3rd-person `EF_MUZZLEFLASH` queries).
    pub fn query_instance_attachments(&self, inst: &StudioInstance<'_>) -> Option<[Vec3; 4]> {
        let id = self.lookup_model_id(inst.model_path)?;
        let cached = self.models.get(id as usize)?.as_ref()?;
        let seq_idx = if (inst.sequence.max(0) as usize) < cached.mdl.sequences.len() {
            inst.sequence.max(0) as usize
        } else {
            0
        };
        let (fps, numframes, looping) = cached
            .mdl
            .sequences
            .get(seq_idx)
            .map(|s| (s.fps, s.num_frames, s.flags & STUDIO_LOOPING != 0))
            .unwrap_or((30.0, 1, false));
        let frame = studio_frame(
            inst.frame,
            inst.animtime,
            inst.framerate,
            inst.now,
            fps,
            numframes,
            looping,
        );
        let prev_sequence = inst.prev_sequence.map(|(ps, pf, w)| {
            let ps_idx = (ps.max(0) as usize).min(cached.mdl.sequences.len().saturating_sub(1));
            let p_loop = cached
                .mdl
                .sequences
                .get(ps_idx)
                .is_some_and(|s| s.flags & STUDIO_LOOPING != 0);
            (ps_idx, pf, p_loop, w)
        });
        let gait = inst.gait.map(|(gs, gf)| {
            let gs_idx = (gs.max(0) as usize).min(cached.mdl.sequences.len().saturating_sub(1));
            (gs_idx, gf)
        });
        let params = BoneEvalParams {
            sequence: seq_idx,
            frame,
            loop_anim: looping,
            blending: inst.blending,
            controller: inst.controllers,
            mouth: inst.mouth,
            prev_sequence,
            gait,
        };
        let mut random = studio_fx_random(inst);
        let mut root_fx = |root| studio_fx_root(inst, &mut random, root);
        let mut parent_bones = vec![Mat4::IDENTITY; cached.mdl.bones.len()];
        cached.mdl.evaluate_bones_into(
            &params,
            inst.prev_seq_blending,
            &mut root_fx,
            &mut PoseScratch::default(),
            &mut parent_bones,
        );
        if let Some(att_path) = inst.attached_model
            && let Some(att_id) = self.lookup_model_id(att_path)
            && let Some(Some(att_cached)) = self.models.get(att_id as usize)
            && !att_cached.mdl.attachments.is_empty()
        {
            let mut merged = vec![Mat4::IDENTITY; att_cached.mdl.bones.len()];
            att_cached.mdl.merge_bones_into(
                &cached.mdl,
                &parent_bones,
                &merged_params(&att_cached.mdl, inst),
                &mut root_fx,
                &mut PoseScratch::default(),
                &mut merged,
            );
            return Some(att_cached.mdl.evaluate_attachments(inst.transform, &merged));
        }
        Some(
            cached
                .mdl
                .evaluate_attachments(inst.transform, &parent_bones),
        )
    }

    /// Inspect sequence animation events for a cached studio model.
    pub fn sequence_events(&self, model_path: &str, sequence: usize) -> &[MdlSeqEvent] {
        self.lookup_model_id(model_path)
            .and_then(|id| self.models.get(id as usize))
            .and_then(|o| o.as_ref())
            .and_then(|c| c.mdl.sequences.get(sequence))
            .map(|s| s.events.as_slice())
            .unwrap_or(&[])
    }

    /// Pose studio model bone hierarchies on CPU and stage GPU skinning palettes & draw uniforms
    /// with full GoldSrc animation, blending, render modes, lighting, fog, and gamma.
    pub fn prepare_studio(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vfs: &Vfs,
        instances: &[StudioInstance<'_>],
        params: &MdlPassParams,
    ) -> PreparedMdlPass {
        self.prepared_draws.clear();
        self.boxes.clear();
        self.scratch_uniform_bytes.clear();
        self.scratch_bone_bytes.clear();
        let mut uniform_slot: u32 = 0;
        let mut xray_draws: usize = 0;
        if instances.iter().any(|i| i.renderfx == RENDERFX_GLOW_SHELL) {
            self.ensure_shell_texture(device, queue, vfs);
        }

        let gamma_vec = [
            params.gamma,
            params.texgamma,
            params.brightness,
            if params.software_mode { 1.0 } else { 0.0 },
        ];

        let gamma_cfg = GoldSrcGammaConfig {
            gamma: params.gamma,
            brightness: params.brightness,
            texgamma: params.texgamma,
            lightgamma: params.lightgamma,
        }
        .validated();
        let tex_cfg = TextureUploadConfig::default();
        self.sync_gamma_and_tex_cfg(device, queue, gamma_cfg, tex_cfg);

        let uniform_stride = self.uniform_stride as usize;
        let bone_align = self.bone_align;

        for (instance, inst) in instances.iter().enumerate() {
            let Some(model_id) = self.ensure_loaded(device, queue, vfs, inst.model_path, tex_cfg)
            else {
                continue;
            };
            let attached_id = inst
                .attached_model
                .and_then(|p| self.ensure_loaded(device, queue, vfs, p, tex_cfg));
            if inst.renderfx == RENDERFX_GLOW_SHELL {
                self.ensure_shell_vertices(device, model_id);
                if let Some(id) = attached_id {
                    self.ensure_shell_vertices(device, id);
                }
            }

            let Some(Some(cached)) = self.models.get(model_id as usize) else {
                continue;
            };

            let seq_idx = if (inst.sequence.max(0) as usize) < cached.mdl.sequences.len() {
                inst.sequence.max(0) as usize
            } else {
                0
            };
            let (fps, numframes, looping) = cached
                .mdl
                .sequences
                .get(seq_idx)
                .map(|s| (s.fps, s.num_frames, s.flags & STUDIO_LOOPING != 0))
                .unwrap_or((30.0, 1, false));
            let frame = studio_frame(
                inst.frame,
                inst.animtime,
                inst.framerate,
                inst.now,
                fps,
                numframes,
                looping,
            );
            let prev_sequence = inst.prev_sequence.map(|(ps, pf, w)| {
                let ps_idx = (ps.max(0) as usize).min(cached.mdl.sequences.len().saturating_sub(1));
                let p_loop = cached
                    .mdl
                    .sequences
                    .get(ps_idx)
                    .is_some_and(|s| s.flags & STUDIO_LOOPING != 0);
                (ps_idx, pf, p_loop, w)
            });
            let gait = inst.gait.map(|(gs, gf)| {
                let gs_idx = (gs.max(0) as usize).min(cached.mdl.sequences.len().saturating_sub(1));
                (gs_idx, gf)
            });
            let eval_params = BoneEvalParams {
                sequence: seq_idx,
                frame,
                loop_anim: looping,
                blending: inst.blending,
                controller: inst.controllers,
                mouth: inst.mouth,
                prev_sequence,
                gait,
            };
            let mut random = studio_fx_random(inst);
            let mut root_fx = |root| studio_fx_root(inst, &mut random, root);
            let bone_count = self.bone_scratch.evaluate(
                &cached.mdl,
                &eval_params,
                inst.prev_seq_blending,
                &mut root_fx,
            );
            let base_xf = inst.transform;
            let mirrored = base_xf.determinant() < 0.0;
            // `kRenderFxLightMultiplier` multiplies by `iuser4 / 10`, which the scene does not
            // carry; 10 is the neutral value.
            let (ambient_light, shade_light, light_color, plight_vec) = entity_lighting(
                inst.transform.w_axis.truncate(),
                inst.light_rgb,
                inst.light_dir,
                &params.lights,
                params.direct,
            );
            #[cfg(feature = "rtx")]
            let (ambient_light, shade_light, light_color) = if self.traced.is_some() {
                (255.0, 0.0, Vec3::ONE)
            } else {
                (ambient_light, shade_light, light_color)
            };
            #[cfg(feature = "rtx")]
            if let Some(all) = &mut self.traced {
                let bones = &self.bone_scratch.bones[..bone_count];
                let cube = |hit: &cs_assets::mdl::MdlHitbox| {
                    let (lo, hi) = (hit.bbmin, hit.bbmax);
                    Some(
                        base_xf
                            * *bones.get(hit.bone)?
                            * Mat4::from_translation((lo + hi) * 0.5)
                            * Mat4::from_scale((hi - lo) * 0.5),
                    )
                };
                all.push(cached.mdl.hitboxes.iter().filter_map(cube).collect());
            }

            let box_light = BoxLight {
                ambient: ambient_light,
                shade: shade_light,
                dir: plight_vec,
                tables: &self.cached_gamma_tables,
            };
            let push_shapes = match self.shapes {
                StudioShapes::None => None,
                StudioShapes::Bones => Some(push_bones as PushShapes),
                StudioShapes::HitBoxes | StudioShapes::HitBoxesOver => {
                    Some(push_hit_boxes as PushShapes)
                }
            };
            if let Some(push) = push_shapes {
                let bones = &self.bone_scratch.bones[..bone_count];
                push(&mut self.boxes, &cached.mdl, base_xf, bones, &box_light);
            }

            let (elight_pos_u, elight_col_u) = {
                let attachments = if self.elights.is_empty() {
                    [inst.transform.w_axis.truncate(); 4]
                } else {
                    cached.mdl.evaluate_attachments(
                        inst.transform,
                        &self.bone_scratch.bones[..bone_count],
                    )
                };
                let selected = crate::render::elights::select_studio_elights(
                    inst.entity_index,
                    inst.transform.w_axis.truncate(),
                    &attachments,
                    &self.elights,
                    f64::from(inst.now),
                    &self.cached_gamma_tables.lineargammatable,
                );
                pack_elight_uniforms(&selected)
            };

            let mut push_posed_model = |m_id: u32,
                                        cached_m: &CachedGpuModel,
                                        bone_byte_offset: u32,
                                        model_body: i32,
                                        shell_only: bool| {
                for bi in 0..cached_m.mdl.bodyparts.len() {
                    let Some(sub_idx) =
                        bodypart_submodel_index(&cached_m.mdl.bodyparts, bi, model_body)
                    else {
                        continue;
                    };
                    let Some(sub_gpu) = cached_m
                        .bodyparts
                        .get(bi)
                        .and_then(|bp| bp.submodels.get(sub_idx))
                    else {
                        continue;
                    };
                    if sub_gpu.vertex_buf.is_none() || sub_gpu.meshes.is_empty() {
                        continue;
                    }
                    let chrome_normal = one_chrome_normal(
                        inst.rendermode,
                        &cached_m.mdl.bodyparts[bi].submodels[sub_idx],
                        cached_m.model_bone_count,
                    );
                    for mesh in &sub_gpu.meshes {
                        let tex_idx = cached_m
                            .mdl
                            .resolve_skin_texture(inst.skin, mesh.skinref)
                            .min(cached_m.textures.len().saturating_sub(1));
                        let tex_flags =
                            cached_m.textures.get(tex_idx).map(|t| t.flags).unwrap_or(0);
                        let alpha_test = (tex_flags & STUDIO_NF_MASKED) != 0;

                        let draw_state = studio_draw_state(
                            inst.rendermode,
                            inst.renderamt,
                            inst.blend,
                            (tex_flags & STUDIO_NF_ADDITIVE) != 0,
                            shell_only,
                        );
                        let shader_mode = draw_state.shader_mode;
                        let shell_offset = draw_state.shell_offset;
                        let pipe_kind = draw_state.pipe_kind;
                        let alpha_val = draw_state.alpha;
                        let tex_flags = if shell_only {
                            // The shell always maps the chrome sprite (`R_StudioChrome`).
                            tex_flags | STUDIO_NF_CHROME
                        } else {
                            tex_flags
                        };
                        let fog_rgbd = crate::render::fog::fog_uniform(
                            params.fog,
                            crate::render::fog::fog_application(draw_state.fog_class),
                        );
                        let shell_chrome =
                            glow_shell_chrome_origin(params.glow_shell_freq, inst.now);

                        let (skin_w, skin_h) = cached_m
                            .mdl
                            .textures
                            .get(tex_idx)
                            .map_or((64, 64), |t| (t.width, t.height));

                        let u = MdlUniforms {
                            view_proj: params.view_proj.to_cols_array_2d(),
                            camera_pos: [
                                params.camera_pos.x,
                                params.camera_pos.y,
                                params.camera_pos.z,
                                self.lod_bias,
                            ],
                            cam_right: [
                                params.cam_right.x,
                                params.cam_right.y,
                                params.cam_right.z,
                                chrome_scale(skin_w),
                            ],
                            cam_up: [
                                params.cam_up.x,
                                params.cam_up.y,
                                params.cam_up.z,
                                chrome_scale(skin_h),
                            ],
                            fog_color_density: fog_rgbd,
                            gamma_params: gamma_vec,
                            light_color: [
                                light_color.x,
                                light_color.y,
                                light_color.z,
                                if alpha_test { 1.0 } else { 0.0 },
                            ],
                            render_color: [
                                inst.rendercolor[0],
                                inst.rendercolor[1],
                                inst.rendercolor[2],
                                alpha_val,
                            ],
                            flags_params: [
                                shader_mode,
                                (tex_flags
                                    & (STUDIO_NF_FLATSHADE
                                        | STUDIO_NF_CHROME
                                        | STUDIO_NF_FULLBRIGHT
                                        | STUDIO_NF_ADDITIVE
                                        | STUDIO_NF_MASKED)) as f32,
                                shell_offset,
                                elight_normal_y(inst.flip_winding, tex_flags),
                            ],
                            studio_light_vec: [
                                plight_vec.x,
                                plight_vec.y,
                                plight_vec.z,
                                ambient_light,
                            ],
                            studio_light_params: [
                                shade_light,
                                shell_chrome.x,
                                shell_chrome.y,
                                shell_chrome.z,
                            ],
                            elight_pos: elight_pos_u,
                            elight_col: elight_col_u,
                            chrome_normal,
                        };
                        let start = self.scratch_uniform_bytes.len();
                        self.scratch_uniform_bytes.resize(start + uniform_stride, 0);
                        let raw = bytemuck::bytes_of(&u);
                        self.scratch_uniform_bytes[start..start + raw.len()].copy_from_slice(raw);

                        let cull_mode =
                            MdlCullMode::for_draw(inst.flip_winding, mirrored, tex_flags);
                        self.prepared_draws.push(PreparedDraw {
                            instance,
                            model_id: m_id,
                            bodypart_idx: bi as u16,
                            submodel_idx: sub_idx as u16,
                            tex_idx: tex_idx as u16,
                            first_vertex: mesh.first_vertex,
                            vertex_count: mesh.vertex_count,
                            uniform_slot,
                            bone_byte_offset,
                            pipe_kind,
                            cull_mode,
                            shell: shell_only,
                        });
                        uniform_slot += 1;

                        if !shell_only && let Some(xray_rgb) = inst.xray_color {
                            let xray_u = MdlUniforms {
                                render_color: [xray_rgb[0], xray_rgb[1], xray_rgb[2], 0.65],
                                flags_params: [6.0, 0.0, 0.0, 1.0],
                                ..u
                            };
                            let x_start = self.scratch_uniform_bytes.len();
                            self.scratch_uniform_bytes
                                .resize(x_start + uniform_stride, 0);
                            let x_raw = bytemuck::bytes_of(&xray_u);
                            self.scratch_uniform_bytes[x_start..x_start + x_raw.len()]
                                .copy_from_slice(x_raw);

                            self.prepared_draws.push(PreparedDraw {
                                instance,
                                model_id: m_id,
                                bodypart_idx: bi as u16,
                                submodel_idx: sub_idx as u16,
                                tex_idx: tex_idx as u16,
                                first_vertex: mesh.first_vertex,
                                vertex_count: mesh.vertex_count,
                                uniform_slot,
                                bone_byte_offset,
                                pipe_kind: MdlPipelineKind::XRay,
                                cull_mode,
                                shell: false,
                            });
                            uniform_slot += 1;
                            xray_draws += 1;
                        }
                    }
                }
            };

            let main_bone_offset = stage_bone_palette(
                &mut self.scratch_bone_bytes,
                bone_align,
                cached,
                base_xf,
                &self.bone_scratch.bones[..bone_count],
            );
            push_posed_model(model_id, cached, main_bone_offset, inst.body, false);
            if inst.renderfx == RENDERFX_GLOW_SHELL {
                push_posed_model(model_id, cached, main_bone_offset, inst.body, true);
            }

            if let Some(att_id) = attached_id
                && let Some(Some(att_cached)) = self.models.get(att_id as usize)
            {
                let BoneEvalScratch {
                    bones,
                    merged_bones,
                    pose,
                } = &mut self.bone_scratch;
                let merged_count = att_cached.mdl.merge_bones_into(
                    &cached.mdl,
                    &bones[..bone_count],
                    &merged_params(&att_cached.mdl, inst),
                    &mut root_fx,
                    pose,
                    &mut merged_bones[..],
                );
                if let Some(push) = push_shapes {
                    push(
                        &mut self.boxes,
                        &att_cached.mdl,
                        base_xf,
                        &merged_bones[..merged_count],
                        &box_light,
                    );
                }
                let att_bone_offset = stage_bone_palette(
                    &mut self.scratch_bone_bytes,
                    bone_align,
                    att_cached,
                    base_xf,
                    &self.bone_scratch.merged_bones[..merged_count],
                );
                // Retail `client.dll` `StudioDrawPlayer` (`0x1004d13a..0x1004d1e4`) and `hw.dll`
                // `R_StudioDrawPlayer` (`0x101f0a77..0x101f0ad6`) do not zero `curstate.body` for
                // bonemerged `p_*.mdl` weapon models; `R_StudioSetupModel` (`0x101f9e70`) selects
                // `(curstate.body / base) % nummodels` (single-submodel weapons wrap to 0).
                push_posed_model(att_id, att_cached, att_bone_offset, inst.body, false);
                if inst.renderfx == RENDERFX_GLOW_SHELL {
                    push_posed_model(att_id, att_cached, att_bone_offset, inst.body, true);
                }
            }
        }

        if (uniform_slot as usize) > self.uniform_cap {
            self.uniform_cap = (uniform_slot as usize).next_power_of_two();
            self.uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mdl_dynamic_ubuf"),
                size: (self.uniform_cap as u64) * self.uniform_stride,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let raw_size = std::mem::size_of::<MdlUniforms>() as u64;
            self.uniform_bg = create_mdl_uniform_bg(
                device,
                &self.uniform_bgl,
                &self.uniform_buf,
                raw_size,
                &self.light_gamma_buf,
            );
        }
        if !self.scratch_uniform_bytes.is_empty() {
            queue.write_buffer(&self.uniform_buf, 0, &self.scratch_uniform_bytes);
            self.frame_upload_bytes += self.scratch_uniform_bytes.len() as u64;
        }

        // Ensure every dynamic offset + BONE_UNIFORM_BINDING_SIZE (6,144 B) stays strictly in-bounds
        // of `bone_buf` for both WebGPU and WebGL2 validation.
        let required_bone_cap = self
            .scratch_bone_bytes
            .len()
            .saturating_add(BONE_UNIFORM_BINDING_SIZE as usize);
        if required_bone_cap > self.bone_buf_cap {
            self.bone_buf_cap = required_bone_cap.next_power_of_two();
            self.bone_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mdl_bone_palette_ubuf"),
                size: self.bone_buf_cap as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.bone_bg = create_mdl_bone_bg(device, &self.bone_bgl, &self.bone_buf);
        }
        if !self.scratch_bone_bytes.is_empty() {
            queue.write_buffer(&self.bone_buf, 0, &self.scratch_bone_bytes);
            self.frame_upload_bytes += self.scratch_bone_bytes.len() as u64;
        }

        PreparedMdlPass {
            total_draws: self.prepared_draws.len(),
            xray_draws,
            triangles: self
                .prepared_draws
                .iter()
                .filter(|d| d.pipe_kind != MdlPipelineKind::XRay)
                .map(|d| d.vertex_count as usize / 3)
                .sum(),
        }
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, prepared: &PreparedMdlPass) {
        let _ = self.draw_counted(pass, prepared);
    }

    pub(crate) fn draw_counted<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        prepared: &PreparedMdlPass,
    ) -> usize {
        self.draw_filtered(pass, prepared, 0..usize::MAX, |_| true)
    }

    /// Upload feathered octagonal studio blob shadows (`cl_shadows 1`) for the current frame.
    pub fn prepare_shadows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shadows: &[StudioShadow],
        pass: FramePass,
        params: &MdlPassParams,
    ) {
        if shadows.is_empty() {
            self.shadow_vertex_count = 0;
            return;
        }
        let (fog_rgb, fog_density) = params.fog.unwrap_or(([0.0, 0.0, 0.0], 0.0));
        queue.write_buffer(
            &self.shadow_uniform_buf,
            0,
            bytemuck::bytes_of(&ShadowUniforms {
                view_proj: params.view_proj.to_cols_array_2d(),
                camera_pos: [
                    params.camera_pos.x,
                    params.camera_pos.y,
                    params.camera_pos.z,
                    1.0,
                ],
                fog_color_density: [fog_rgb[0], fog_rgb[1], fog_rgb[2], fog_density],
                gamma_params: [
                    params.gamma,
                    params.texgamma,
                    params.brightness,
                    if params.software_mode { 1.0 } else { 0.0 },
                ],
            }),
        );
        self.frame_upload_bytes += std::mem::size_of::<ShadowUniforms>() as u64;
        self.scratch_shadow_verts.clear();
        let discs = shadows.iter().filter(|s| s.sprite.is_none());
        for s in discs.filter(|s| s.seen[pass as usize]) {
            push_shadow_disc_vertices(s, &mut self.scratch_shadow_verts);
        }
        self.shadow_vertex_count = self.scratch_shadow_verts.len() as u32;
        if self.scratch_shadow_verts.len() > self.shadow_vbuf_cap {
            self.shadow_vbuf_cap = self.scratch_shadow_verts.len().next_power_of_two();
            self.shadow_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mdl_shadow_vbuf"),
                size: (self.shadow_vbuf_cap * std::mem::size_of::<MdlShadowVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !self.scratch_shadow_verts.is_empty() {
            queue.write_buffer(
                &self.shadow_vbuf,
                0,
                bytemuck::cast_slice(&self.scratch_shadow_verts),
            );
            self.frame_upload_bytes +=
                (self.scratch_shadow_verts.len() * std::mem::size_of::<MdlShadowVertex>()) as u64;
        }
    }

    /// Draw prepared studio blob shadows (depth-read `LessEqual`, no depth-write, alpha-blended).
    pub fn draw_shadows<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let _ = self.draw_shadows_counted(pass);
    }

    pub(crate) fn draw_shadows_counted<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> usize {
        if self.shadow_vertex_count == 0 {
            return 0;
        }
        pass.set_pipeline(&self.shadow_pipeline);
        pass.set_bind_group(0, &self.shadow_uniform_bg, &[]);
        pass.set_vertex_buffer(0, self.shadow_vbuf.slice(..));
        pass.draw(0..self.shadow_vertex_count, 0..1);
        1
    }

    /// The next models show their bones or hit boxes (`r_drawentities`).
    pub(super) fn set_shapes(&mut self, shapes: StudioShapes) {
        self.shapes = shapes;
    }

    /// Those of the models that were prepared last; they are given away.
    pub(super) fn take_boxes(&mut self, out: &mut Vec<ShapeVertex>) {
        out.append(&mut self.boxes);
    }

    /// The models at these places of the prepared instances, each with its additive meshes and its
    /// glow shell.
    pub(crate) fn draw_instances_counted<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        prepared: &PreparedMdlPass,
        instances: Range<usize>,
    ) -> usize {
        self.draw_filtered(pass, prepared, instances, |k| k != MdlPipelineKind::XRay)
    }

    pub fn draw_xray<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, prepared: &PreparedMdlPass) {
        let _ = self.draw_xray_counted(pass, prepared);
    }

    pub(crate) fn draw_xray_counted<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        prepared: &PreparedMdlPass,
    ) -> usize {
        if prepared.xray_draws == 0 {
            return 0;
        }
        self.draw_filtered(pass, prepared, 0..usize::MAX, |k| {
            k == MdlPipelineKind::XRay
        })
    }

    fn draw_filtered<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        prepared: &PreparedMdlPass,
        instances: Range<usize>,
        pred: fn(MdlPipelineKind) -> bool,
    ) -> usize {
        if prepared.total_draws == 0 || self.prepared_draws.is_empty() {
            return 0;
        }
        let mut draw_calls = 0usize;
        let mut last_pipe: Option<(MdlPipelineKind, MdlCullMode)> = None;
        let mut last_vbuf: Option<(u32, u16, u16, bool)> = None;
        let mut last_bone_offset: Option<u32> = None;
        let mut last_tex: Option<(u32, u16)> = None;

        let first = self
            .prepared_draws
            .partition_point(|d| d.instance < instances.start);
        let draws = self.prepared_draws[first..]
            .iter()
            .take_while(|d| d.instance < instances.end);
        for d in draws {
            if !pred(d.pipe_kind) {
                continue;
            }
            let Some(Some(cached)) = self.models.get(d.model_id as usize) else {
                continue;
            };
            let Some(tex) = cached.textures.get(d.tex_idx as usize) else {
                continue;
            };
            let Some(sub_gpu) = cached
                .bodyparts
                .get(d.bodypart_idx as usize)
                .and_then(|bp| bp.submodels.get(d.submodel_idx as usize))
            else {
                continue;
            };
            let vbuf = if d.shell {
                &sub_gpu.shell_buf
            } else {
                &sub_gpu.vertex_buf
            };
            let Some(vbuf) = vbuf else {
                continue;
            };

            let pipe_key = (d.pipe_kind, d.cull_mode);
            if last_pipe != Some(pipe_key) {
                let pipe = self.pipelines[d.cull_mode.slot()].get(d.pipe_kind);
                pass.set_pipeline(pipe);
                last_pipe = Some(pipe_key);
            }
            let vbuf_key = (d.model_id, d.bodypart_idx, d.submodel_idx, d.shell);
            if last_vbuf != Some(vbuf_key) {
                pass.set_vertex_buffer(0, vbuf.slice(..));
                last_vbuf = Some(vbuf_key);
            }
            let u_offset = d.uniform_slot * (self.uniform_stride as u32);
            pass.set_bind_group(0, &self.uniform_bg, &[u_offset]);
            let tex_key = if d.shell {
                (u32::MAX, 0)
            } else {
                (d.model_id, d.tex_idx)
            };
            if last_tex != Some(tex_key) {
                if d.shell {
                    let Some(ref shell_bg) = self.shell_bg else {
                        continue;
                    };
                    pass.set_bind_group(1, shell_bg, &[]);
                } else {
                    pass.set_bind_group(1, &tex.bg, &[]);
                }
                last_tex = Some(tex_key);
            }
            if last_bone_offset != Some(d.bone_byte_offset) {
                pass.set_bind_group(2, &self.bone_bg, &[d.bone_byte_offset]);
                last_bone_offset = Some(d.bone_byte_offset);
            }
            pass.draw(d.first_vertex..d.first_vertex + d.vertex_count, 0..1);
            draw_calls += 1;
        }
        draw_calls
    }
}

fn stage_bone_palette(
    dst: &mut Vec<u8>,
    bone_align: usize,
    cached_m: &CachedGpuModel,
    base_xf: Mat4,
    bones: &[Mat4],
) -> u32 {
    let raw_bytes = cached_m.gpu_bone_slots * BONE_MATRIX_BYTES;
    let aligned_bytes = raw_bytes.div_ceil(bone_align) * bone_align;
    let offset = dst.len();
    dst.resize(offset + aligned_bytes, 0);
    for b in 0..cached_m.model_bone_count {
        let bm = bones.get(b).copied().unwrap_or(Mat4::IDENTITY);
        write_bone_3x4(&mut dst[offset + b * BONE_MATRIX_BYTES..], base_xf * bm);
    }
    if let Some(fb) = cached_m.fallback_bone_slot {
        write_bone_3x4(
            &mut dst[offset + (fb as usize) * BONE_MATRIX_BYTES..],
            base_xf,
        );
    }
    offset as u32
}

/// `(ambient, shade, colour, direction)` of a studio model (`hw.dll:0x101f1ef0`): the light at
/// the entity plus the dynamic lights. There is no minimum, not even for the view model. The
/// model flags 0x100 and 0x400 change this in the engine; no Counter-Strike model has them.
fn entity_lighting(
    origin: Vec3,
    light: Vec3,
    light_dir: Vec3,
    lights: &GpuLightsUniform,
    direct: f32,
) -> (f32, f32, Vec3, Vec3) {
    let mut color = (light * 255.0).round();
    let mut total = color.max_element();
    if total == 0.0 {
        total = 1.0;
    }
    let mut dir = light_dir * total;
    let count = (lights.counts[0] as usize).min(lights.dlight_pos_rad.len());
    for (pos, col) in lights
        .dlight_pos_rad
        .iter()
        .zip(&lights.dlight_col)
        .take(count)
    {
        let delta = origin - Vec3::new(pos[0], pos[1], pos[2]);
        let distance = delta.length();
        let add = pos[3] - distance;
        if add > 0.0 {
            total += add;
            dir += delta * if distance > 1.0 { add / distance } else { add };
            color += Vec3::new(col[0], col[1], col[2]) * (255.0 * add / 256.0);
        }
    }
    dir *= direct.clamp(0.75, 1.0);
    let shade = dir.length().trunc();
    let ambient = (total - shade).trunc().min(128.0);
    let brightest = color.max_element();
    let color = if brightest == 0.0 {
        Vec3::ONE
    } else {
        color / brightest
    };
    (
        ambient,
        shade.min(255.0 - ambient),
        color,
        dir.normalize_or_zero(),
    )
}

/// CPU reference port of `R_StudioLighting` (`ref/gl/gl_studio.c:1324-1370`,
/// `SHADE_LAMBERT = 1.4953241`, read 2026-11-24). The boxes of `r_drawentities` take
/// it, and the tests compare the shader with it.
pub(super) fn r_studio_lighting(
    tables: &GammaTables,
    tex_flags: i32,
    normal: Vec3,
    ambientlight: f32,
    shadelight: f32,
    plightvec: Vec3,
) -> f32 {
    const SHADE_LAMBERT: f32 = 1.4953241;
    if (tex_flags & STUDIO_NF_FULLBRIGHT) != 0 {
        return 1.0;
    }
    let illum = if (tex_flags & STUDIO_NF_FLATSHADE) != 0 {
        ambientlight + shadelight * 0.8
    } else {
        let mut lum = ambientlight + shadelight;
        let lightcos = normal.dot(plightvec).min(1.0);
        let adj = (lightcos + (SHADE_LAMBERT - 1.0)) / SHADE_LAMBERT;
        if adj > 0.0 {
            lum -= shadelight * adj;
        }
        lum.max(0.0)
    };
    let clamped = illum.clamp(0.0, 255.0);
    tables.light_to_tex_gamma_unit((clamped * 4.0) as u32)
}

/// Build the authentic GoldSrc first-person viewmodel matrix anchored to the camera eye
/// with yaw, pitch, and roll (`client.dll` `0x1006b52f..1006b7a0`).
pub fn viewmodel_transform_with_angles(
    eye: Vec3,
    yaw_deg: f32,
    pitch_deg: f32,
    roll_deg: f32,
    bob_offset: Vec3,
    right_handed: bool,
) -> Mat4 {
    let rot = Quat::from_rotation_z(yaw_deg.to_radians())
        * Quat::from_rotation_y(pitch_deg.to_radians())
        * Quat::from_rotation_x(roll_deg.to_radians());
    let scale = if right_handed {
        Vec3::new(1.0, -1.0, 1.0)
    } else {
        Vec3::ONE
    };
    let pos = eye + rot * bob_offset;
    Mat4::from_scale_rotation_translation(scale, rot, pos)
}

/// Build the authentic GoldSrc first-person viewmodel matrix anchored to the camera eye.
pub fn viewmodel_transform(
    eye: Vec3,
    yaw_deg: f32,
    pitch_deg: f32,
    bob_offset: Vec3,
    right_handed: bool,
) -> Mat4 {
    viewmodel_transform_with_angles(eye, yaw_deg, pitch_deg, 0.0, bob_offset, right_handed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_assets::mdl::{MdlBodyPart, MdlBone, MdlMesh, MdlSubModel, MdlTexture, MdlVertexRef};

    fn part(n: usize) -> MdlBodyPart {
        MdlBodyPart {
            name: String::new(),
            submodels: (0..n)
                .map(|i| MdlSubModel {
                    name: format!("s{i}"),
                    meshes: Vec::new(),
                    normal_zero: Vec3::Z,
                    normal_zero_bone: 0,
                })
                .collect(),
        }
    }

    #[test]
    fn an_additive_entity_reflects_with_normal_number_0_everywhere() {
        let mut submodel = part(1).submodels.remove(0);
        submodel.normal_zero = Vec3::Y;
        submodel.normal_zero_bone = 7;
        let of = |mode, bones| one_chrome_normal(mode, &submodel, bones);
        assert_eq!(of(EntRenderMode::TransAdd, 8), [0.0, 1.0, 0.0, 8.0]);
        assert_eq!(of(EntRenderMode::TransAdd, 7), [0.0, 1.0, 0.0, 1.0]);
        for mode in [
            EntRenderMode::Normal,
            EntRenderMode::TransColor,
            EntRenderMode::TransTexture,
            EntRenderMode::Glow,
            EntRenderMode::TransAlpha,
        ] {
            assert_eq!(of(mode, 8), [0.0; 4]);
        }
        let src = include_str!("shaders/mdl.wgsl");
        assert!(src.contains("dot(chrome_n, chrome_right)"));
        assert!(src.contains("dot(chrome_n, chrome_up)"));
    }

    fn wgsl_lookup_light_gamma(lut: &LightGammaUniform, b_10bit: u32) -> f32 {
        let idx = b_10bit.min(1023);
        let v = lut.entries[(idx >> 3) as usize];
        let packed = v[((idx >> 1) & 3) as usize];
        let val = if (idx & 1) != 0 {
            packed >> 16
        } else {
            packed & 0xFFFF
        };
        (val as f32) / 1023.0
    }

    fn r_studio_chrome_cpu_ref(
        bone_origin: Vec3,
        camera_pos: Vec3,
        cam_right: Vec3,
        cam_up: Vec3,
        n: Vec3,
    ) -> [f32; 2] {
        let to_cam = (camera_pos - bone_origin).normalize_or_zero();
        let mut chrome_up = to_cam.cross(cam_right).normalize_or_zero();
        if chrome_up.length_squared() < 1e-6 {
            chrome_up = cam_up;
        }
        let mut chrome_right = chrome_up.cross(to_cam).normalize_or_zero();
        if chrome_right.length_squared() < 1e-6 {
            chrome_right = cam_right;
        }
        [
            n.dot(chrome_right) * 0.5 + 0.5,
            -n.dot(chrome_up) * 0.5 + 0.5,
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn wgsl_skin_and_shade(
        bones_buf: &[u8],
        lut: &LightGammaUniform,
        pos: Vec3,
        normal: Vec3,
        uv: [f32; 2],
        bone_idx: u32,
        tex_flags: u32,
        ambientlight: f32,
        shadelight: f32,
        plightvec: Vec3,
        light_color: Vec3,
        camera_pos: Vec3,
        cam_right: Vec3,
        cam_up: Vec3,
    ) -> (Vec3, Vec3, [f32; 2], Vec3) {
        let base = (bone_idx.min(127) as usize) * BONE_MATRIX_BYTES;
        let rows: [[f32; 4]; 3] = *bytemuck::from_bytes(&bones_buf[base..base + BONE_MATRIX_BYTES]);
        let r0 = glam::Vec4::from_array(rows[0]);
        let r1 = glam::Vec4::from_array(rows[1]);
        let r2 = glam::Vec4::from_array(rows[2]);
        let p4 = pos.extend(1.0);
        let wp = Vec3::new(r0.dot(p4), r1.dot(p4), r2.dot(p4));
        let n_raw = Vec3::new(
            r0.truncate().dot(normal),
            r1.truncate().dot(normal),
            r2.truncate().dot(normal),
        );
        let n = if n_raw.length_squared() > 1e-12 {
            n_raw / n_raw.length()
        } else {
            Vec3::ZERO
        };

        const TEX_FLAG_FLATSHADE: u32 = 1;
        const TEX_FLAG_CHROME: u32 = 2;
        const TEX_FLAG_FULLBRIGHT: u32 = 4;
        const SHADE_LAMBERT: f32 = 1.4953241;

        let lv = if (tex_flags & TEX_FLAG_FULLBRIGHT) != 0 {
            1.0
        } else {
            let illum = if (tex_flags & TEX_FLAG_FLATSHADE) != 0 {
                ambientlight + shadelight * 0.8
            } else {
                let mut lum = ambientlight + shadelight;
                let lightcos = n.dot(plightvec).min(1.0);
                let adj = (lightcos + (SHADE_LAMBERT - 1.0)) / SHADE_LAMBERT;
                if adj > 0.0 {
                    lum -= shadelight * adj;
                }
                lum.max(0.0)
            };
            let clamped = illum.clamp(0.0, 255.0);
            wgsl_lookup_light_gamma(lut, (clamped * 4.0) as u32)
        };
        let out_uv = if (tex_flags & TEX_FLAG_CHROME) != 0 {
            let b_org = Vec3::new(r0.w, r1.w, r2.w);
            r_studio_chrome_cpu_ref(b_org, camera_pos, cam_right, cam_up, n)
        } else {
            uv
        };
        (wp, n, out_uv, light_color * lv)
    }

    #[test]
    fn body_selects_submodels_per_part() {
        let parts = [part(3), part(2)];
        let name = |i, body| bodypart_submodel(&parts, i, body).map(|s| s.name.clone());
        assert_eq!(name(0, 0).as_deref(), Some("s0"));
        assert_eq!(name(0, 4).as_deref(), Some("s1"));
        assert_eq!(name(1, 0).as_deref(), Some("s0"));
        assert_eq!(name(1, 3).as_deref(), Some("s1"));
        assert_eq!(name(1, 5).as_deref(), Some("s1"));
        assert_eq!(name(0, -7).as_deref(), Some("s0"));
        assert!(bodypart_submodel(&parts, 2, 0).is_none());
        assert!(bodypart_submodel(&[part(0)], 0, 0).is_none());
    }

    #[test]
    fn studio_frame_follows_estimate_frame() {
        assert_eq!(studio_frame(128.0, 10.0, 1.0, 10.0, 30.0, 41, false), 20.0);
        assert_eq!(studio_frame(128.0, 10.0, 1.0, 11.0, 30.0, 41, true), 10.0);
        assert_eq!(
            studio_frame(128.0, 10.0, 1.0, 11.0, 30.0, 41, false),
            (40.0f64 - 0.001) as f32
        );
        assert_eq!(
            studio_frame(0.0, 10.0, 1.0, 11.0, 30.0, 2, false),
            (1.0f64 - 0.001) as f32
        );
        assert_eq!(studio_frame(64.0, 10.0, 0.0, 15.0, 30.0, 41, true), 10.0);
        assert_eq!(studio_frame(0.0, 12.0, 1.0, 11.0, 30.0, 41, true), 0.0);
        assert_eq!(studio_frame(200.0, 0.0, 1.0, 5.0, 30.0, 1, true), 150.0);
        assert_eq!(studio_frame(200.0, 0.0, 1.0, 5.0, 30.0, 1, false), 0.0);
    }

    #[test]
    fn viewmodel_transform_with_angles_applies_roll_and_righthand_mirror() {
        let xf_r = viewmodel_transform_with_angles(
            Vec3::new(1.0, 2.0, 3.0),
            0.0,
            0.0,
            90.0,
            Vec3::ZERO,
            true,
        );
        let up_col = xf_r.z_axis.truncate();
        assert!(
            (up_col - Vec3::new(0.0, -1.0, 0.0)).length() < 1e-4,
            "got {up_col:?}"
        );
        assert!((xf_r.y_axis.truncate().length() - 1.0).abs() < 1e-4);
        assert!(xf_r.determinant() < 0.0);

        let xf_l = viewmodel_transform_with_angles(
            Vec3::new(1.0, 2.0, 3.0),
            0.0,
            0.0,
            90.0,
            Vec3::ZERO,
            false,
        );
        assert!(xf_l.determinant() > 0.0);
    }

    #[test]
    fn build_shadow_disc_emits_feathered_octagon() {
        let shadow = StudioShadow {
            origin: Vec3::new(10.0, 20.0, 0.15),
            normal: Vec3::Z,
            radius: 18.0,
            alpha: 0.45,
            sprite: None,
            seen: [true; 2],
            quad: [Vec3::ZERO; 4],
        };
        let verts = build_shadow_disc_vertices(&shadow);
        assert_eq!(verts.len(), 24);
        for tri in verts.as_chunks::<3>().0 {
            assert_eq!(tri[0].position, shadow.origin.to_array());
            assert!((tri[0].color[3] - 0.45).abs() < 1e-6);
            assert_eq!(tri[1].color[3], 0.0);
            assert_eq!(tri[2].color[3], 0.0);
            let d1 = (Vec3::from_array(tri[1].position) - shadow.origin).length();
            assert!((d1 - 18.0).abs() < 1e-4);
        }
    }

    #[test]
    fn uniform_buffers_fit_webgl2_limit_and_light_gamma_lut_is_bit_exact() {
        let webgl2_limit =
            wgpu::Limits::downlevel_webgl2_defaults().max_uniform_buffer_binding_size as usize;
        assert_eq!(std::mem::size_of::<MdlBonesUniform>(), 6144);
        assert_eq!(std::mem::size_of::<LightGammaUniform>(), 6144);
        assert!(std::mem::size_of::<MdlUniforms>() <= webgl2_limit);
        assert!(std::mem::size_of::<MdlBonesUniform>() <= webgl2_limit);
        assert!(std::mem::size_of::<LightGammaUniform>() <= webgl2_limit);

        for cfg in [
            GoldSrcGammaConfig::default(),
            GoldSrcGammaConfig {
                gamma: 2.5,
                brightness: 1.5,
                texgamma: 2.0,
                lightgamma: 2.2,
            },
            GoldSrcGammaConfig {
                gamma: 1.8,
                brightness: 0.0,
                texgamma: 2.8,
                lightgamma: 3.0,
            },
        ] {
            let tables = GammaTables::build(cfg);
            let lut = pack_light_gamma_uniform(&tables);
            for i in 0..1024u32 {
                assert_eq!(
                    wgsl_lookup_light_gamma(&lut, i),
                    tables.light_to_tex_gamma_unit(i),
                    "mismatch at entry {i} for {cfg:?}"
                );
            }
        }
    }

    #[test]
    fn gpu_skinning_matches_cpu_reference_on_synthetic_chrome_and_righthand() {
        let mdl = StudioModel {
            name: "synth.mdl".into(),
            bones: vec![
                MdlBone {
                    name: "root".into(),
                    parent: -1,
                    bonecontroller: [-1; 6],
                    default_pos: Vec3::new(1.0, -2.0, 3.0),
                    default_rot: Vec3::new(0.2, -0.3, 0.5),
                    pos_scale: Vec3::ONE,
                    rot_scale: Vec3::ONE,
                },
                MdlBone {
                    name: "Bip01 Spine".into(),
                    parent: 0,
                    bonecontroller: [-1; 6],
                    default_pos: Vec3::new(0.0, 4.0, 8.0),
                    default_rot: Vec3::new(-0.15, 0.45, -0.25),
                    pos_scale: Vec3::ONE,
                    rot_scale: Vec3::ONE,
                },
            ],
            controllers: Vec::new(),
            attachments: Vec::new(),
            hitboxes: Vec::new(),
            sequences: Vec::new(),
            seq_groups: Vec::new(),
            textures: vec![
                MdlTexture {
                    name: "chrome".into(),
                    width: 4,
                    height: 4,
                    flags: STUDIO_NF_CHROME,
                    rgba: vec![200; 64],
                },
                MdlTexture {
                    name: "flat".into(),
                    width: 4,
                    height: 4,
                    flags: STUDIO_NF_FLATSHADE,
                    rgba: vec![180; 64],
                },
                MdlTexture {
                    name: "masked".into(),
                    width: 4,
                    height: 4,
                    flags: STUDIO_NF_MASKED,
                    rgba: vec![255; 64],
                },
            ],
            skin_families: vec![vec![0, 1, 2]],
            bodyparts: vec![MdlBodyPart {
                name: "body".into(),
                submodels: vec![MdlSubModel {
                    name: "s0".into(),
                    normal_zero: Vec3::Z,
                    normal_zero_bone: 0,
                    meshes: vec![
                        MdlMesh {
                            texture_index: 0,
                            skinref: 0,
                            vertices: vec![MdlVertexRef {
                                pos: Vec3::new(3.5, -1.25, 7.0),
                                normal: Vec3::new(0.4, -0.5, 0.7681146).normalize(),
                                bone: 1,
                                norm_bone: 1,
                                uv: [0.25, 0.75],
                                first_normal: Vec3::X,
                                first_norm_bone: 0,
                            }],
                        },
                        MdlMesh {
                            texture_index: 1,
                            skinref: 1,
                            vertices: vec![MdlVertexRef {
                                pos: Vec3::new(-2.0, 5.0, 1.0),
                                normal: Vec3::new(-0.6, 0.2, 0.7745967).normalize(),
                                bone: 0,
                                norm_bone: 0,
                                uv: [0.5, 0.5],
                                first_normal: Vec3::X,
                                first_norm_bone: 0,
                            }],
                        },
                        MdlMesh {
                            texture_index: 2,
                            skinref: 2,
                            vertices: vec![MdlVertexRef {
                                pos: Vec3::new(0.5, 0.5, -2.0),
                                normal: Vec3::Y,
                                bone: 1,
                                norm_bone: 1,
                                uv: [0.1, 0.9],
                                first_normal: Vec3::X,
                                first_norm_bone: 0,
                            }],
                        },
                    ],
                }],
            }],
        };

        let tables = GammaTables::build(GoldSrcGammaConfig {
            gamma: 2.5,
            brightness: 0.75,
            texgamma: 2.0,
            lightgamma: 2.5,
        });
        let lut = pack_light_gamma_uniform(&tables);
        let mut lights = GpuLightsUniform::default();
        lights.counts[0] = 1;
        lights.dlight_pos_rad[0] = [40.0, -15.0, 25.0, 200.0];
        lights.dlight_col[0] = [1.0, 0.7, 0.3, 1.0];

        let cam_pos = Vec3::new(-40.0, 15.0, 28.0);
        let cam_right = Vec3::new(0.0, -1.0, 0.0);
        let cam_up = Vec3::Z;
        let eval_params = BoneEvalParams::default();
        let ref_bones = mdl.evaluate_bones_full(&eval_params);
        let mut scratch = BoneEvalScratch::new();
        let n = scratch.evaluate(&mdl, &eval_params, None, &mut |root| root);
        assert_eq!(n, ref_bones.len());
        for i in 0..n {
            assert!((scratch.bones[i] - ref_bones[i]).abs_diff_eq(Mat4::ZERO, 1e-6));
        }

        for right_handed in [false, true] {
            let xf = viewmodel_transform_with_angles(
                Vec3::new(10.0, 20.0, 30.0),
                35.0,
                -12.0,
                4.0,
                Vec3::new(1.0, 0.0, -0.5),
                right_handed,
            );
            let (amb, shade, lcol, pvec) = entity_lighting(
                xf.w_axis.truncate(),
                Vec3::new(0.6, 0.7, 0.8),
                Vec3::NEG_Z,
                &lights,
                0.9,
            );
            let mut bone_bytes = vec![0u8; mdl.bones.len() * BONE_MATRIX_BYTES];
            for (b, &bm) in ref_bones.iter().enumerate() {
                write_bone_3x4(&mut bone_bytes[b * BONE_MATRIX_BYTES..], xf * bm);
            }
            for mesh in &mdl.bodyparts[0].submodels[0].meshes {
                let flags = mdl.textures[mesh.skinref].flags;
                for v in &mesh.vertices {
                    let m = xf * ref_bones[usize::from(v.bone)];
                    let cpu_pos = m.transform_point3(v.pos);
                    let cpu_norm = m.transform_vector3(v.normal).normalize_or_zero();
                    let cpu_lv = r_studio_lighting(&tables, flags, cpu_norm, amb, shade, pvec);
                    let cpu_col = lcol * cpu_lv;
                    let cpu_uv = if (flags & STUDIO_NF_CHROME) != 0 {
                        r_studio_chrome_cpu_ref(
                            m.w_axis.truncate(),
                            cam_pos,
                            cam_right,
                            cam_up,
                            cpu_norm,
                        )
                    } else {
                        v.uv
                    };
                    let masked_flags = (flags
                        & (STUDIO_NF_FLATSHADE
                            | STUDIO_NF_CHROME
                            | STUDIO_NF_FULLBRIGHT
                            | STUDIO_NF_ADDITIVE
                            | STUDIO_NF_MASKED)) as u32;
                    let (gpu_pos, gpu_norm, gpu_uv, gpu_col) = wgsl_skin_and_shade(
                        &bone_bytes,
                        &lut,
                        v.pos,
                        v.normal,
                        v.uv,
                        u32::from(v.bone),
                        masked_flags,
                        amb,
                        shade,
                        pvec,
                        lcol,
                        cam_pos,
                        cam_right,
                        cam_up,
                    );
                    assert!((gpu_pos - cpu_pos).length() < 1e-4, "pos mismatch");
                    assert!((gpu_norm - cpu_norm).length() < 1e-4, "norm mismatch");
                    assert!(
                        (gpu_uv[0] - cpu_uv[0]).abs() < 1e-5
                            && (gpu_uv[1] - cpu_uv[1]).abs() < 1e-5
                    );
                    assert!(
                        (gpu_col - cpu_col).abs().max_element() < (1.0 / 255.0),
                        "color diff {:?} vs {:?}",
                        gpu_col,
                        cpu_col
                    );
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gpu_skinning_parity_urban_and_v_ak47_with_chrome_and_righthand_if_installed() {
        let Ok(gamedir) = std::env::var("CS16_GAMEDIR") else {
            return;
        };
        let Ok(vfs) = Vfs::open(std::path::Path::new(&gamedir), cs_vfs::VfsConfig::default())
        else {
            return;
        };
        let Ok(urban) = StudioModel::load(&vfs, "models/player/urban/urban.mdl") else {
            return;
        };
        let Ok(ak47) = StudioModel::load(&vfs, "models/v_ak47.mdl") else {
            return;
        };

        let tables = GammaTables::build(GoldSrcGammaConfig {
            gamma: 2.5,
            brightness: 0.0,
            texgamma: 2.0,
            lightgamma: 2.5,
        });
        let lut = pack_light_gamma_uniform(&tables);
        let mut lights = GpuLightsUniform::default();
        lights.counts[0] = 1;
        lights.dlight_pos_rad[0] = [64.0, 32.0, 48.0, 220.0];
        lights.dlight_col[0] = [1.0, 0.85, 0.6, 1.0];
        let cam_pos = Vec3::new(-32.0, 12.0, 24.0);
        let cam_right = Vec3::new(0.0, -1.0, 0.0);
        let cam_up = Vec3::Z;

        // 1. Verify every vertex of urban.mdl (with gait + blending) and v_ak47.mdl (cl_righthand 0 & 1 + chrome!).
        let urban_params = BoneEvalParams {
            sequence: 4.min(urban.sequences.len().saturating_sub(1)),
            frame: 5.5,
            loop_anim: false,
            blending: [160, 0],
            controller: [127, 127, 127, 127],
            mouth: 0,
            prev_sequence: Some((0, 1.0, true, 0.35)),
            gait: Some((1.min(urban.sequences.len().saturating_sub(1)), 3.25)),
        };
        let ak_params = BoneEvalParams {
            sequence: 0,
            frame: 2.5,
            loop_anim: false,
            ..BoneEvalParams::default()
        };

        let verify_model = |label: &str,
                            mdl: &StudioModel,
                            eval_params: &BoneEvalParams,
                            xf: Mat4|
         -> (usize, usize) {
            let ref_bones = mdl.evaluate_bones_full(eval_params);
            let mut scratch = BoneEvalScratch::new();
            let n = scratch.evaluate(mdl, eval_params, None, &mut |root| root);
            assert_eq!(n, ref_bones.len(), "{label}: bone count");
            for i in 0..n {
                assert!(
                    (scratch.bones[i] - ref_bones[i]).abs_diff_eq(Mat4::ZERO, 1e-5),
                    "{label}: zero-alloc bone {i} drifted"
                );
            }

            let mut bone_bytes = vec![0u8; ref_bones.len().max(1) * BONE_MATRIX_BYTES];
            for (b, &bm) in ref_bones.iter().enumerate() {
                write_bone_3x4(&mut bone_bytes[b * BONE_MATRIX_BYTES..], xf * bm);
            }
            let (amb, shade, lcol, pvec) = entity_lighting(
                xf.w_axis.truncate(),
                Vec3::splat(0.75),
                Vec3::NEG_Z,
                &lights,
                0.9,
            );

            let mut verts_checked = 0usize;
            let mut chrome_verts = 0usize;
            for bp in &mdl.bodyparts {
                let Some(sub) = bp.submodels.first() else {
                    continue;
                };
                for mesh in &sub.meshes {
                    let tex_idx = mdl
                        .resolve_skin_texture(0, mesh.skinref)
                        .min(mdl.textures.len().saturating_sub(1));
                    let flags = mdl.textures.get(tex_idx).map(|t| t.flags).unwrap_or(0);
                    let masked_flags = (flags
                        & (STUDIO_NF_FLATSHADE
                            | STUDIO_NF_CHROME
                            | STUDIO_NF_FULLBRIGHT
                            | STUDIO_NF_ADDITIVE
                            | STUDIO_NF_MASKED)) as u32;
                    for v in &mesh.vertices {
                        let bm = ref_bones
                            .get(usize::from(v.bone))
                            .copied()
                            .unwrap_or(Mat4::IDENTITY);
                        let m = xf * bm;
                        let cpu_pos = m.transform_point3(v.pos);
                        let cpu_norm = m.transform_vector3(v.normal).normalize_or_zero();
                        let cpu_lv = r_studio_lighting(&tables, flags, cpu_norm, amb, shade, pvec);
                        let cpu_col = lcol * cpu_lv;
                        let cpu_uv = if (flags & STUDIO_NF_CHROME) != 0 {
                            chrome_verts += 1;
                            r_studio_chrome_cpu_ref(
                                m.w_axis.truncate(),
                                cam_pos,
                                cam_right,
                                cam_up,
                                cpu_norm,
                            )
                        } else {
                            v.uv
                        };
                        let (gpu_pos, gpu_norm, gpu_uv, gpu_col) = wgsl_skin_and_shade(
                            &bone_bytes,
                            &lut,
                            v.pos,
                            v.normal,
                            v.uv,
                            u32::from(v.bone),
                            masked_flags,
                            amb,
                            shade,
                            pvec,
                            lcol,
                            cam_pos,
                            cam_right,
                            cam_up,
                        );
                        assert!(
                            (gpu_pos - cpu_pos).length() < 1e-3,
                            "{label}: pos diff {:?}",
                            (gpu_pos - cpu_pos).length()
                        );
                        assert!(
                            (gpu_norm - cpu_norm).length() < 1e-4,
                            "{label}: norm diff {:?}",
                            (gpu_norm - cpu_norm).length()
                        );
                        assert!(
                            (gpu_uv[0] - cpu_uv[0]).abs() < 1e-4
                                && (gpu_uv[1] - cpu_uv[1]).abs() < 1e-4,
                            "{label}: uv diff {:?} vs {:?}",
                            gpu_uv,
                            cpu_uv
                        );
                        assert!(
                            (gpu_col - cpu_col).abs().max_element() < (1.0 / 255.0),
                            "{label}: color diff {:?} vs {:?}",
                            gpu_col,
                            cpu_col
                        );
                        verts_checked += 1;
                    }
                }
            }
            (verts_checked, chrome_verts)
        };

        let (urban_verts, _) = verify_model(
            "urban.mdl",
            &urban,
            &urban_params,
            Mat4::from_rotation_translation(
                Quat::from_rotation_z(0.6),
                Vec3::new(90.0, 0.0, -32.0),
            ),
        );
        assert!(
            urban_verts > 500,
            "urban.mdl should have >500 verts, got {urban_verts}"
        );

        for right_handed in [false, true] {
            let vm_xf = viewmodel_transform_with_angles(
                Vec3::ZERO,
                0.0,
                0.0,
                0.0,
                Vec3::ZERO,
                right_handed,
            );
            let (ak_verts, ak_chrome) = verify_model(
                if right_handed {
                    "v_ak47.mdl (righthand 1)"
                } else {
                    "v_ak47.mdl (righthand 0)"
                },
                &ak47,
                &ak_params,
                vm_xf,
            );
            assert!(
                ak_verts > 500,
                "v_ak47.mdl should have >500 verts, got {ak_verts}"
            );
            // v_ak47.mdl has chrome metallic parts if textures carry STUDIO_NF_CHROME; check non-negative.
            let has_chrome_tex = ak47
                .textures
                .iter()
                .any(|t| (t.flags & STUDIO_NF_CHROME) != 0);
            if has_chrome_tex {
                assert!(
                    ak_chrome > 0,
                    "v_ak47.mdl chrome vertices must be exercised"
                );
            }
        }

        // 2. End-to-end headless GPU render check for urban.mdl (normal + X-Ray) and v_ak47.mdl (righthand 1)
        // under WebGL2 downlevel uniform limits!
        let _gpu = crate::render::headless_gpu_test_lock();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }))
            .ok()
        else {
            return;
        };
        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("mdl-parity-webgl2-device"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                ..Default::default()
            }))
        else {
            return;
        };

        let w = 128u32;
        let h = 128u32;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mdl_parity_color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mdl_parity_depth"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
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

        let mut mdl_r = MdlRenderer::new(&device, format);
        let cam = crate::camera::Camera {
            position: Vec3::ZERO,
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        };
        let vp = cam.proj_matrix(w as f32, h as f32, 90.0, "widescreen") * cam.view_matrix();
        let pass_params = MdlPassParams {
            view_proj: vp,
            camera_pos: cam.position,
            cam_right: cam.right(),
            cam_up: Vec3::Z,
            lights,
            ..MdlPassParams::default()
        };
        let urban_inst = StudioInstance {
            model_path: "models/player/urban/urban.mdl",
            transform: Mat4::from_rotation_translation(
                Quat::from_rotation_z(std::f32::consts::PI),
                Vec3::new(96.0, 0.0, -32.0),
            ),
            sequence: 4,
            gait: Some((1, 2.0)),
            attached_model: vfs
                .exists("models/p_ak47.mdl")
                .then_some("models/p_ak47.mdl"),
            xray_color: Some([0.25, 0.55, 1.0]),
            ..StudioInstance::default()
        };
        let ak_inst = StudioInstance {
            model_path: "models/v_ak47.mdl",
            transform: viewmodel_transform_with_angles(Vec3::ZERO, 0.0, 0.0, 0.0, Vec3::ZERO, true),
            sequence: 0,
            flip_winding: false,
            ..StudioInstance::default()
        };
        let prep =
            mdl_r.prepare_studio(&device, &queue, &vfs, &[urban_inst, ak_inst], &pass_params);
        assert!(
            prep.total_draws() >= 2,
            "expected studio draws, got {}",
            prep.total_draws()
        );
        assert!(
            prep.xray_draw_count() > 0,
            "expected spec_xray draws for urban.mdl"
        );

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("mdl_parity_enc"),
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mdl_parity_pass"),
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
            let opaque_calls = mdl_r.draw_instances_counted(&mut pass, &prep, 0..usize::MAX);
            let xray_calls = mdl_r.draw_xray_counted(&mut pass, &prep);
            assert!(opaque_calls >= 2);
            assert_eq!(xray_calls, prep.xray_draw_count());
        }

        let bpr = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mdl_parity_readback"),
            size: u64::from(bpr) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let mut lit_pixels = 0usize;
        for y in 0..h {
            let row = &mapped[(y * bpr) as usize..(y * bpr + w * 4) as usize];
            for px in row.as_chunks::<4>().0 {
                if px[0] > 5 || px[1] > 5 || px[2] > 5 {
                    lit_pixels += 1;
                }
            }
        }
        drop(mapped);
        staging.unmap();
        assert!(
            lit_pixels > 200,
            "GPU-skinned urban.mdl + v_ak47.mdl rendered too few pixels: {lit_pixels}"
        );
    }

    #[test]
    fn cull_mode_mirror_winding_and_normal_lighting_parity() {
        let for_draw = MdlCullMode::for_draw;
        assert_eq!(for_draw(false, false, 0), MdlCullMode::BackCcw);
        assert_eq!(for_draw(false, true, 0), MdlCullMode::BackCw);
        for mirrored in [false, true] {
            assert_eq!(for_draw(true, mirrored, 0), MdlCullMode::TwoSided);
            assert_eq!(
                for_draw(false, mirrored, STUDIO_NF_TWOSIDE),
                MdlCullMode::TwoSided
            );
        }

        let xf_left = viewmodel_transform_with_angles(Vec3::ZERO, 0.0, 0.0, 0.0, Vec3::ZERO, false);
        let xf_right = viewmodel_transform_with_angles(Vec3::ZERO, 0.0, 0.0, 0.0, Vec3::ZERO, true);
        assert!(
            xf_left.determinant() > 0.5,
            "cl_righthand 0 must have positive det"
        );
        assert!(
            xf_right.determinant() < -0.5,
            "cl_righthand 1 must have negative det (mirror)"
        );

        // CCW front-facing triangle with outward normal +Z in model space.
        let (v0, v1, v2) = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let n_model = (v1 - v0).cross(v2 - v0).normalize();
        for (xf, expect_cw) in [(xf_left, false), (xf_right, true)] {
            let p0 = xf.transform_point3(v0);
            let p1 = xf.transform_point3(v1);
            let p2 = xf.transform_point3(v2);
            let geo_ccw_normal = (p1 - p0).cross(p2 - p0).normalize();
            let skinned_normal = xf.transform_vector3(n_model).normalize();
            let dot = geo_ccw_normal.dot(skinned_normal);
            if expect_cw {
                assert!(
                    dot < -0.999,
                    "mirrored viewmodel flips triangle winding to CW while keeping outward normal: dot={dot}"
                );
            } else {
                assert!(
                    dot > 0.999,
                    "non-mirrored viewmodel preserves CCW winding aligned with outward normal: dot={dot}"
                );
            }
        }

        // Diffuse lighting parity for symmetric vertical light vector under cl_righthand 0 vs 1.
        let tables = GammaTables::build(GoldSrcGammaConfig::default());
        let lights = GpuLightsUniform::default();
        let (amb, shade, _, pvec) =
            entity_lighting(Vec3::ZERO, Vec3::splat(0.5), Vec3::NEG_Z, &lights, 0.9);
        let n_sample = Vec3::new(0.3, 0.4, 0.8660254).normalize();
        let n_left = xf_left.transform_vector3(n_sample).normalize();
        let n_right = xf_right.transform_vector3(n_sample).normalize();
        let lv_left = r_studio_lighting(&tables, 0, n_left, amb, shade, pvec);
        let lv_right = r_studio_lighting(&tables, 0, n_right, amb, shade, pvec);
        assert!(
            (lv_left - lv_right).abs() < 1e-4,
            "mirror lighting mismatch: left={lv_left} right={lv_right}"
        );
    }

    #[test]
    fn entity_lighting_splits_like_retail_and_has_no_minimum() {
        let lights = GpuLightsUniform::default();
        // 100 of 255 at `direct 0.9`.
        let (ambient, shade, color, dir) = entity_lighting(
            Vec3::ZERO,
            Vec3::new(100.0, 50.0, 25.0) / 255.0,
            Vec3::NEG_Z,
            &lights,
            0.9,
        );
        assert_eq!((ambient, shade), (10.0, 90.0));
        assert_eq!(color, Vec3::new(1.0, 0.5, 0.25));
        assert_eq!(dir, Vec3::NEG_Z);
        // The view model over a black floor: no floor of 24.
        let (ambient, shade, ..) =
            entity_lighting(Vec3::ZERO, Vec3::ZERO, Vec3::NEG_Z, &lights, 0.9);
        assert_eq!((ambient, shade), (1.0, 0.0));
        // The sum stays within a byte.
        let (ambient, shade, ..) =
            entity_lighting(Vec3::ZERO, Vec3::ONE, Vec3::NEG_Z, &lights, 0.75);
        assert_eq!((ambient, shade), (64.0, 191.0));

        let mut flash = GpuLightsUniform::default();
        flash.counts[0] = 1;
        flash.dlight_pos_rad[0] = [26.0, 0.0, 0.0, 180.0];
        flash.dlight_col[0] = [1.0, 0.76, 0.37, 1.0];
        let (ambient, shade, color, dir) =
            entity_lighting(Vec3::ZERO, Vec3::ZERO, Vec3::NEG_Z, &flash, 0.9);
        assert_eq!((ambient, shade), (17.0, 138.0));
        assert!(color.x == 1.0 && color.z < 0.4);
        assert!(dir.x < -0.99, "away from the light: {dir:?}");
    }

    #[test]
    fn studio_frame_respects_looping_vs_non_looping_clamp() {
        let loop_f = studio_frame(0.0, 0.0, 1.0, 60.0, 10.25, 37, true);
        assert!(
            (0.0..36.0).contains(&loop_f),
            "looping sequence must wrap cleanly inside [0, span): {loop_f}"
        );
        let death_f = studio_frame(0.0, 0.0, 1.0, 30.0, 10.0, 25, false);
        assert!(
            (death_f - 23.999).abs() < 0.01,
            "non-looping death sequence must clamp at final frame: {death_f}"
        );
    }

    #[test]
    fn per_bone_chrome_and_sky_sun_lighting() {
        let cam_pos = Vec3::new(0.0, 0.0, 64.0);
        let cam_right = Vec3::new(0.0, -1.0, 0.0);
        let cam_up = Vec3::Z;
        let normal = Vec3::new(0.4, 0.5, 0.7681146).normalize();
        let uv_bone_a = r_studio_chrome_cpu_ref(
            Vec3::new(60.0, -25.0, 20.0),
            cam_pos,
            cam_right,
            cam_up,
            normal,
        );
        let uv_bone_b = r_studio_chrome_cpu_ref(
            Vec3::new(60.0, 35.0, 80.0),
            cam_pos,
            cam_right,
            cam_up,
            normal,
        );
        assert!(
            (uv_bone_a[0] - uv_bone_b[0]).abs() + (uv_bone_a[1] - uv_bone_b[1]).abs() > 0.05,
            "per-bone R_StudioChrome must vary across distinct bone origins: {uv_bone_a:?} vs {uv_bone_b:?}"
        );

        let lights = GpuLightsUniform::default();
        let sun_dir = Vec3::new(0.6, 0.4, -0.7).normalize();
        let sun = Vec3::new(255.0, 180.0, 80.0) / 255.0;
        let (_, _, color, dir) = entity_lighting(Vec3::ZERO, sun, sun_dir, &lights, 0.9);
        assert!((dir - sun_dir).length() < 1e-5);
        assert!((color - sun).length() < 1e-5);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_prewarm_and_query_attachments_on_v_ak47_and_urban() {
        let root = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if !root.join("cstrike").is_dir() {
            return;
        }
        let Ok(vfs) = Vfs::discover(Some(root), cs_vfs::VfsConfig::default()) else {
            return;
        };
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
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        else {
            return;
        };

        let mut mdl_r = MdlRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
        let loaded = mdl_r.prewarm_models(
            &device,
            &queue,
            &vfs,
            &["models/v_ak47.mdl", "models/player/urban/urban.mdl"],
        );
        assert_eq!(loaded, 2);
        assert_eq!(mdl_r.cached_model_count(), 2);

        let origin = Vec3::new(100.0, 200.0, 50.0);
        let vm_inst = StudioInstance {
            model_path: "models/v_ak47.mdl",
            transform: viewmodel_transform_with_angles(origin, 0.0, 0.0, 0.0, Vec3::ZERO, true),
            sequence: 0,
            ..StudioInstance::default()
        };
        let atts = mdl_r
            .query_instance_attachments(&vm_inst)
            .expect("v_ak47 attachments");
        assert!(atts[0].is_finite());
        assert!(
            (atts[0] - origin).length() > 5.0,
            "v_ak47 muzzle attachment must be transformed forward from eye origin: {:?}",
            atts[0]
        );
    }
}

#[cfg(test)]
mod gap_regress_c6_mdl;

#[cfg(test)]
mod gap_146_147_tests {
    use super::*;
    use crate::render::fog::{FogApplication, fog_application};

    #[test]
    fn gap_146_hw_dll_lambert_constant_is_the_one_the_shader_uses() {
        // hw.dll 0x1031e1b0 holds the float `c8 66 bf 3f`; the `lambert` cvar (default 1.5) is
        // only read by the software renderer's clamp, so the hardware path is fixed.
        let retail = f32::from_le_bytes([0xc8, 0x66, 0xbf, 0x3f]);
        assert_eq!(retail, 1.4953241);
        let src = include_str!("shaders/mdl.wgsl");
        assert!(src.contains("SHADE_LAMBERT: f32 = 1.4953241"));
    }

    #[test]
    fn gap_146_sun_vector_and_dlight_direct_the_studio_light() {
        let lights = GpuLightsUniform::default();
        for dir in [Vec3::NEG_Z, Vec3::X] {
            let (_, shade, _, got) =
                entity_lighting(Vec3::ZERO, Vec3::splat(0.5), dir, &lights, 1.0);
            assert!(shade > 0.0);
            assert!((got - dir).length() < 1e-5, "{got:?}");
        }
        // A dlight to the +Y side of the model pulls the vector towards it.
        let mut lit = GpuLightsUniform::default();
        lit.counts[0] = 1;
        lit.dlight_pos_rad[0] = [0.0, 100.0, 0.0, 300.0];
        lit.dlight_col[0] = [1.0, 1.0, 1.0, 0.0];
        let (_, _, _, dir_dl) =
            entity_lighting(Vec3::ZERO, Vec3::splat(0.05), Vec3::NEG_Z, &lit, 1.0);
        assert!(dir_dl.y < -0.3, "{dir_dl:?}");
    }

    #[test]
    fn gap_146_render_modes_blend_and_depth_like_retail_studio_modes() {
        // Retail `R_SetRenderMode`: TransTexture, Glow and TransAlpha alpha-blend with depth
        // writes; only TransAdd is additive.
        for mode in [
            EntRenderMode::TransColor,
            EntRenderMode::TransTexture,
            EntRenderMode::Glow,
            EntRenderMode::TransAlpha,
        ] {
            let s = studio_draw_state(mode, 0.5, 0.4, false, false);
            assert_eq!(s.pipe_kind, MdlPipelineKind::Alpha, "{mode:?}");
            assert_eq!(s.alpha, 0.4);
        }
        let shader = |mode| studio_draw_state(mode, 0.5, 0.4, false, false).shader_mode;
        assert_eq!(
            shader(EntRenderMode::TransColor),
            shader(EntRenderMode::TransTexture)
        );
        let add = studio_draw_state(EntRenderMode::TransAdd, 0.5, 0.4, false, false);
        assert_eq!(add.pipe_kind, MdlPipelineKind::Additive);
        let opaque = studio_draw_state(EntRenderMode::Normal, 1.0, 1.0, false, false);
        assert_eq!(opaque.pipe_kind, MdlPipelineKind::Opaque);
        let add_mesh = studio_draw_state(EntRenderMode::Normal, 1.0, 1.0, true, false);
        assert_eq!(add_mesh.pipe_kind, MdlPipelineKind::Additive);
        assert_eq!(
            fog_application(add_mesh.fog_class),
            FogApplication::Mix,
            "retail R_StudioDrawPoints (0x101f567f) leaves map GL_FOG untouched on STUDIO_NF_ADDITIVE"
        );
        assert_eq!(fog_application(add.fog_class), FogApplication::None);
        assert_eq!(fog_application(opaque.fog_class), FogApplication::Mix);
    }

    #[test]
    fn gap_146_transcolor_has_no_look_of_its_own_and_transalpha_no_extra_cutout() {
        let src = include_str!("shaders/mdl.wgsl");
        assert!(!src.contains("ent_mode == 1"), "no flat colour in mode 1");
        assert!(
            !src.contains("ent_mode == 3"),
            "no render-mode cut-out on studio models"
        );
    }

    #[test]
    fn gap_147_glow_shell_is_an_additive_chrome_shell_pushed_renderamt_005_out() {
        // renderamt 200/255: offset = 200 * 0.05 = 10 units, no clamp.
        let s = studio_draw_state(EntRenderMode::Normal, 200.0 / 255.0, 1.0, false, true);
        assert_eq!(s.shader_mode, 5.0);
        assert_eq!(s.pipe_kind, MdlPipelineKind::Additive);
        assert!((s.shell_offset - 10.0).abs() < 1e-3, "{}", s.shell_offset);
        assert_eq!(s.alpha, 1.0);
        assert_eq!(fog_application(s.fog_class), FogApplication::Mix);
        // Glowshells on translucent studio entities disable fog per `hw.dll:0x101fa8b8`.
        for mode in [
            EntRenderMode::TransColor,
            EntRenderMode::TransTexture,
            EntRenderMode::Glow,
            EntRenderMode::TransAlpha,
            EntRenderMode::TransAdd,
        ] {
            let trans_shell = studio_draw_state(mode, 200.0 / 255.0, 0.5, false, true);
            assert_eq!(
                fog_application(trans_shell.fog_class),
                FogApplication::None,
                "translucent studio glowshell ({mode:?}) must skip fog"
            );
        }
        let thin = studio_draw_state(EntRenderMode::Normal, 4.0 / 255.0, 1.0, false, true);
        assert!((thin.shell_offset - 0.2).abs() < 1e-3);
        assert_eq!(SHELL_CHROME_SPRITE, "sprites/shellchrome.spr");
        let src = include_str!("shaders/mdl.wgsl");
        assert!(
            !src.contains("0.35 + 0.65 * rim"),
            "no procedural Fresnel shell"
        );
    }

    #[test]
    fn a_glow_shell_takes_the_first_normal_and_the_size_of_the_skin() {
        let corner = cs_assets::mdl::MdlVertexRef {
            pos: Vec3::new(1.0, 2.0, 3.0),
            normal: Vec3::Z,
            bone: 1,
            norm_bone: 2,
            uv: [0.5, 0.25],
            first_normal: Vec3::Y,
            first_norm_bone: 9,
        };
        let plain = static_vertices(&[corner], 3, Some(0), false)
            .next()
            .unwrap();
        assert_eq!((plain.normal, plain.norm_bone), ([0.0, 0.0, 1.0], 2));
        let shell = static_vertices(&[corner], 3, Some(0), true).next().unwrap();
        assert_eq!((shell.normal, shell.norm_bone), ([0.0, 1.0, 0.0], 0));
        assert_eq!((shell.position, shell.pos_bone), ([1.0, 2.0, 3.0], 1));
        // A 64-texel skin shows the whole picture, a player's 512-texel skin an eighth of it.
        assert_eq!(chrome_scale(64) * 2.0, 1.0);
        assert_eq!(chrome_scale(512) * 2.0, 0.125);
        let src = include_str!("shaders/mdl.wgsl");
        assert!(src.contains("(1.0 + dot(chrome_n, chrome_right)) * u.cam_right.w"));
        assert!(src.contains("in.position + in.normal * u.flags_params.z"));
    }

    #[test]
    fn gap_147_chrome_origin_circles_the_model_at_r_glowshellfreq() {
        // Retail `hw.dll:0x101f4f63..0x101f4fea`: world-space
        // `(cos(t) * 4000, sin(t) * 4000, cos(t * 0.33) * 4000)`, never offset by `entity_origin`.
        let p0 = glow_shell_chrome_origin(2.2, 0.0);
        assert!(
            (p0 - Vec3::new(4000.0, 0.0, 4000.0)).length() < 1e-2,
            "{p0:?}"
        );
        let t = std::f32::consts::FRAC_PI_2 / 2.2;
        let p1 = glow_shell_chrome_origin(2.2, t);
        let expected_z = ((std::f64::consts::FRAC_PI_2 * 0.33).cos() * 4000.0) as f32;
        assert!(
            (p1 - Vec3::new(0.0, 4000.0, expected_z)).length() < 0.5,
            "expected (0, 4000, {expected_z}), got {p1:?}"
        );
        let p2 = glow_shell_chrome_origin(4.4, t / 2.0);
        assert!((p1 - p2).length() < 0.5);
    }
}

#[cfg(test)]
mod gap_146_elight_tests {
    use super::*;
    use crate::render::elights::StudioElight;

    /// `hw.dll` `0x101f4b60`: `(x, -y, z)` in the plain branch only.
    #[test]
    fn entity_lights_turn_y_of_the_normals_of_a_right_handed_gun() {
        assert_eq!(elight_normal_y(true, 0), -1.0);
        assert_eq!(elight_normal_y(true, STUDIO_NF_FLATSHADE), -1.0);
        assert_eq!(elight_normal_y(true, STUDIO_NF_CHROME), 1.0);
        assert_eq!(elight_normal_y(false, 0), 1.0);
    }

    #[test]
    fn gap_146_packed_gamma_rows_carry_light_linear_and_screen_tables() {
        let t = GammaTables::build(GoldSrcGammaConfig::default().validated());
        let u = pack_light_gamma_uniform(&t);
        let at = |row: usize, i: usize| {
            let v = u.entries[row + (i >> 3)];
            let packed = v[(i >> 1) & 3];
            if i & 1 == 1 {
                packed >> 16
            } else {
                packed & 0xFFFF
            }
        };
        for i in [0usize, 1, 100, 512, 1023] {
            assert_eq!(at(0, i), u32::from(t.lightgammatable[i]));
            assert_eq!(at(128, i), u32::from(t.lineargammatable[i]));
            assert_eq!(at(256, i), u32::from(t.screengammatable[i]));
        }
    }

    #[test]
    fn gap_146_selected_elights_reach_the_draw_uniform_slots() {
        let sel = [
            StudioElight {
                origin: Vec3::new(1.0, 2.0, 3.0),
                radius2: 400.0,
                color: [10.0, 20.0, 30.0],
            },
            StudioElight {
                origin: Vec3::new(4.0, 5.0, 6.0),
                radius2: 900.0,
                color: [1.0, 2.0, 3.0],
            },
        ];
        let (pos, col) = pack_elight_uniforms(&sel);
        assert_eq!(pos[0], [1.0, 2.0, 3.0, 400.0]);
        assert_eq!(col[1], [1.0, 2.0, 3.0, 1.0]);
        assert_eq!(col[2], [0.0; 4], "unused slot stays off");
        let (_, none) = pack_elight_uniforms(&[]);
        assert!(none.iter().all(|c| c[3] == 0.0));
        // The shader applies them to every non-chrome vertex.
        let src = include_str!("shaders/mdl.wgsl");
        assert!(src.contains("apply_elights(out.color, wp, elight_n)"));
        assert!(
            !src.contains(
                "(tex_flags & TEX_FLAG_CHROME) == 0u {
        out.color"
            ),
            "chrome meshes are lit by elights like plain ones"
        );
    }
}

#[cfg(test)]
mod explode_tests {
    use super::*;

    #[test]
    fn a_hologram_jumps_along_the_axes_of_the_world() {
        // Turned by 90 degrees: its X is the Y of the world.
        let turn = Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let mut inst = StudioInstance {
            transform: Mat4::from_translation(Vec3::new(100.0, 200.0, 300.0)) * turn,
            renderfx: RENDERFX_HOLOGRAM,
            ..StudioInstance::default()
        };
        let root = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
        let still = inst.transform * root;
        let mut random = FxRandom::default();
        let (mut stretched, mut moved) = ([0; 3], [0; 3]);
        let calls = 100_000;
        for _ in 0..calls {
            let fx = inst.transform * studio_fx_root(&inst, &mut random, root);
            let by = (fx.w_axis - still.w_axis).truncate();
            let size = |axis: usize| fx.row(axis).truncate().length();
            for axis in 0..3 {
                if (size(axis) - 1.0).abs() > 1e-3 {
                    assert!((1.0..1.485).contains(&size(axis)), "{fx}");
                    assert!(by.length() < 1e-3, "a stretch moves nothing: {by}");
                    stretched[axis] += 1;
                }
                if by[axis].abs() > 1e-3 {
                    assert!(by[axis].abs() < 10.001);
                    moved[axis] += 1;
                }
            }
        }
        let near = |n: i32, share: f64| (f64::from(n) / f64::from(calls) - share).abs() < 0.0015;
        assert!(near(stretched[0], 0.01) && near(stretched[2], 0.01));
        assert_eq!(stretched[1], 0);
        let share = 0.98 * 0.02 / 3.0;
        assert!(moved.iter().all(|&n| near(n, share)), "{moved:?}");

        inst.renderfx = 0;
        for _ in 0..1000 {
            assert_eq!(studio_fx_root(&inst, &mut random, root), root);
        }
    }

    #[test]
    fn an_exploding_model_is_a_point_after_two_seconds_of_client_time() {
        assert_eq!(explode_scale(0.0), 1.0);
        assert_eq!(explode_scale(1.0), 0.5);
        assert_eq!(explode_scale(2.0), 0.0);
        assert_eq!(explode_scale(2.5), 0.001);
        assert_eq!(explode_scale(500.0), 0.001);
    }
}

#[cfg(test)]
mod gap_149_bonemerge_tests {
    use super::*;
    use cs_assets::demo_pack::mdl_builder::{
        CT_PALETTE, WeaponStyle, build_player_mdl, build_world_or_player_weapon_mdl,
    };

    /// Turns a one-submodel weapon MDL into a two-submodel one whose second submodel is empty
    /// (selecting it draws nothing), by appending a fresh model array and re-pointing the body part.
    fn with_empty_second_submodel(mut mdl: Vec<u8>) -> Vec<u8> {
        let rd = |b: &[u8], o: usize| i32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let bodypart = rd(&mdl, 208) as usize;
        let model_index = rd(&mdl, bodypart + 72) as usize;
        let rec: Vec<u8> = mdl[model_index..model_index + 112].to_vec();
        while !mdl.len().is_multiple_of(4) {
            mdl.push(0);
        }
        let new_index = mdl.len() as i32;
        mdl.extend_from_slice(&rec);
        let mut empty = rec;
        empty[72..80].fill(0); // nummeshes, meshindex
        mdl.extend_from_slice(&empty);
        mdl[bodypart + 64..bodypart + 68].copy_from_slice(&2i32.to_le_bytes());
        mdl[bodypart + 72..bodypart + 76].copy_from_slice(&new_index.to_le_bytes());
        let len = mdl.len() as i32;
        mdl[72..76].copy_from_slice(&len.to_le_bytes());
        mdl
    }

    #[test]
    fn gap_149_bonemerge_attachment_inherits_parent_body_modulo_nummodels() {
        let player = build_player_mdl("models/player/urban/urban.mdl", CT_PALETTE);
        let weapon_single =
            build_world_or_player_weapon_mdl("models/p_single.mdl", WeaponStyle::Ak47, true);
        let weapon_multi = with_empty_second_submodel(build_world_or_player_weapon_mdl(
            "models/p_test.mdl",
            WeaponStyle::Ak47,
            true,
        ));
        let vfs = Vfs::from_memory([
            ("models/player/urban/urban.mdl".to_string(), player),
            ("models/p_single.mdl".to_string(), weapon_single),
            ("models/p_test.mdl".to_string(), weapon_multi),
        ]);
        let parsed = StudioModel::load(&vfs, "models/p_test.mdl").expect("patched weapon parses");
        assert_eq!(parsed.bodyparts[0].submodels.len(), 2);
        assert!(!parsed.bodyparts[0].submodels[0].meshes.is_empty());
        assert!(parsed.bodyparts[0].submodels[1].meshes.is_empty());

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
            eprintln!("no wgpu adapter: skipping gap_149 bonemerge draw test");
            return;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("gap149"),
                required_features: wgpu::Features::empty(),
                required_limits:
                    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            }))
        else {
            return;
        };
        let mut renderer = MdlRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
        let params = MdlPassParams::default();
        let draws =
            |renderer: &mut MdlRenderer, parent_body: i32, attached: Option<&'static str>| {
                let inst = StudioInstance {
                    model_path: "models/player/urban/urban.mdl",
                    body: parent_body,
                    attached_model: attached,
                    ..StudioInstance::default()
                };
                renderer
                    .prepare_studio(&device, &queue, &vfs, &[inst], &params)
                    .total_draws()
            };
        let alone = draws(&mut renderer, 1, None);
        let merged_body0 = draws(&mut renderer, 0, Some("models/p_test.mdl"));
        let merged_body1 = draws(&mut renderer, 1, Some("models/p_test.mdl"));
        let merged_body2 = draws(&mut renderer, 2, Some("models/p_test.mdl"));
        let single_body1 = draws(&mut renderer, 1, Some("models/p_single.mdl"));
        // Retail `R_StudioSetupModel` (`hw.dll:0x101f9e70`): `(curstate.body / base) % nummodels`.
        assert!(
            merged_body0 > alone,
            "body 0 -> (0/1)%2 = 0 draws submodel 0: {merged_body0} vs {alone}"
        );
        assert_eq!(
            merged_body1, alone,
            "body 1 -> (1/1)%2 = 1 selects empty submodel 1 (curstate.body is NOT zeroed)"
        );
        assert_eq!(
            merged_body2, merged_body0,
            "body 2 -> (2/1)%2 = 0 wraps modulo nummodels back to submodel 0"
        );
        assert!(
            single_body1 > alone,
            "single-submodel p_*.mdl wraps any body via % 1 to submodel 0: {single_body1} vs {alone}"
        );
    }
}
