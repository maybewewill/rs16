//! Texture filtering modes (`gl_texturemode` + `gl_ansio`), texture preparation and mipmaps, dynamic
//! light pool (`TE_DLIGHT`, `TE_ELIGHT`, muzzleflashes), and the retail flashlight dlights.

use bytemuck::{Pod, Zeroable};
use cs_assets::gamma::GammaTables;
use cs_clientcore::tempents::DynamicLight;
use cs_pm::collision::WorldCollision;
use cs_pm::physent::{PM_STUDIO_BOX, PmPhysEnts, player_trace};
use glam::Vec3;

use crate::render::scene::SOLID_BBOX;

pub const MAX_DLIGHTS: usize = 32;
pub const MAX_ELIGHTS: usize = 64;
pub const MAX_GPU_DLIGHTS: usize = MAX_DLIGHTS;
pub const MAX_GPU_SPOTLIGHTS: usize = 4;

/// All 6 GoldSrc `gl_texturemode` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureFilterMode {
    Nearest,
    Linear,
    NearestMipmapNearest,
    LinearMipmapNearest,
    NearestMipmapLinear,
    #[default]
    LinearMipmapLinear,
}

impl TextureFilterMode {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "GL_NEAREST" => Self::Nearest,
            "GL_LINEAR" => Self::Linear,
            "GL_NEAREST_MIPMAP_NEAREST" => Self::NearestMipmapNearest,
            "GL_LINEAR_MIPMAP_NEAREST" => Self::LinearMipmapNearest,
            "GL_NEAREST_MIPMAP_LINEAR" => Self::NearestMipmapLinear,
            _ => Self::LinearMipmapLinear,
        }
    }

    pub fn filters(self) -> (wgpu::FilterMode, wgpu::FilterMode, wgpu::MipmapFilterMode) {
        use wgpu::FilterMode::{Linear, Nearest};
        use wgpu::MipmapFilterMode as Mip;
        match self {
            Self::Nearest => (Nearest, Nearest, Mip::Nearest),
            Self::Linear => (Linear, Linear, Mip::Nearest),
            Self::NearestMipmapNearest => (Nearest, Nearest, Mip::Nearest),
            Self::LinearMipmapNearest => (Linear, Linear, Mip::Nearest),
            Self::NearestMipmapLinear => (Nearest, Nearest, Mip::Linear),
            Self::LinearMipmapLinear => (Linear, Linear, Mip::Linear),
        }
    }

    /// The `gl_ansio` a sampler may have in this mode: WebGPU allows it only when all three filters
    /// are linear.
    pub fn anisotropy(self, wanted: u16) -> u16 {
        if self == Self::LinearMipmapLinear {
            wanted.clamp(1, 16)
        } else {
            1
        }
    }
}

/// What a shader has to add to the level of a texture (`textureSampleBias`) so that a sampler of
/// [`create_sampler`] reads the level the original reads.
pub fn lod_bias(device: &wgpu::Device, mode: TextureFilterMode, anisotropy: u16) -> f32 {
    let gpu = device.adapter_info();
    lod_bias_of(gpu.backend, gpu.vendor, mode.anisotropy(anisotropy))
}

/// With the angle filter on, NVIDIA's drivers go from one level to the next in a shorter step, the
/// shorter the higher `gl_ansio`. Under OpenGL (the original) and DirectX 12 the step lies in the
/// middle between the two levels, under Vulkan at its start: the picture is up to a quarter of a
/// level too blurred. Measured level by level with a texture of one grey per level.
fn lod_bias_of(backend: wgpu::Backend, vendor: u32, anisotropy: u16) -> f32 {
    const NVIDIA: u32 = 0x10DE;
    if backend != wgpu::Backend::Vulkan || vendor != NVIDIA {
        return 0.0;
    }
    let slope = match anisotropy {
        0..=1 => 1.0,
        2..=3 => 1.5,
        4..=7 => 1.75,
        _ => 2.0,
    };
    0.5 / slope - 0.5
}

/// Creates a WebGPU/WebGL2-valid sampler; forces `anisotropy_clamp = 1` unless all three filters are Linear.
pub fn create_sampler(
    device: &wgpu::Device,
    label: &str,
    mode: TextureFilterMode,
    anisotropy: u16,
    clamp_edge: bool,
) -> wgpu::Sampler {
    let (mag_filter, min_filter, mipmap_filter) = mode.filters();
    let aniso = mode.anisotropy(anisotropy);
    let addr = if clamp_edge {
        wgpu::AddressMode::ClampToEdge
    } else {
        wgpu::AddressMode::Repeat
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: addr,
        address_mode_v: addr,
        address_mode_w: addr,
        mag_filter,
        min_filter,
        mipmap_filter,
        anisotropy_clamp: aniso,
        ..Default::default()
    })
}

/// The retail texture types (last argument of `hw.dll:0x1023c0d0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureKind {
    /// Type 0, paletted without transparency: `texgammatable`, then the `gl_dither` step.
    #[default]
    Opaque,
    /// Type 1, palette index 255 is transparent (`{` textures, `STUDIO_NF_MASKED`, alpha-test
    /// sprites): `texgammatable`, then the edge fill of [`fill_transparent_edges`].
    Masked,
    /// Type 3, the palette index is the alpha (decals, index-alpha sprites): as [`Self::Masked`].
    IndexAlpha,
    /// True-colour data that is already in display gamma: uploaded unchanged.
    Rgba,
}

/// How a texture is prepared for upload (`hw.dll:0x1023cfa0`, `0x1023d260`).
///
/// Retail uploads every texture at its native size when the driver has
/// `GL_ARB_texture_non_power_of_two` (`0x1024ea64`), and `gl_round_down`, `gl_picmip` and
/// `gl_max_size` then do nothing. Every wgpu backend has that support, so they are not modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureUploadConfig {
    pub kind: TextureKind,
    /// Build the full mip chain; `false` uploads level 0 only.
    pub mipmaps: bool,
}

impl Default for TextureUploadConfig {
    fn default() -> Self {
        Self {
            kind: TextureKind::Opaque,
            mipmaps: true,
        }
    }
}

/// `gl_dither 1` (the retail default): each colour byte of an opaque texture gets its two top bits
/// ORed into the lowest ones, after the gamma table (`hw.dll:0x1023cfa0`).
#[inline]
pub fn dither_byte(b: u8) -> u8 {
    b | (b >> 6)
}

/// `gl_spriteblend` edge fill (`hw.dll:0x1023ac40`): a fully transparent black texel takes the
/// truncated mean colour of its opaque 8-neighbours and keeps alpha 0, so filtering an edge does
/// not darken it.
pub fn fill_transparent_edges(rgba: &mut [u8], width: u32, height: u32) {
    let (w, h) = (width as usize, height as usize);
    for y in 0..h {
        for x in 0..w {
            let at = (y * w + x) * 4;
            if rgba[at..at + 4] != [0; 4] {
                continue;
            }
            let mut sum = [0u32; 3];
            let mut count = 0u32;
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let n = (ny * w + nx) * 4;
                    // Filled texels keep alpha 0, so the scan order does not matter.
                    if rgba[n + 3] != 0 {
                        for c in 0..3 {
                            sum[c] += u32::from(rgba[n + c]);
                        }
                        count += 1;
                    }
                }
            }
            for c in 0..3 {
                rgba[at + c] = (sum[c] / count.max(1)) as u8;
            }
        }
    }
}

/// One in-place step of the retail mip chain (`hw.dll:0x1023d573..0x1023d6f6`): 2x2 sums shifted
/// right by 2 on all four channels.
///
/// The retail loop always writes `ceil(w / 2)` texels per row while the level is uploaded with
/// `floor(w / 2)` columns, and leaves the buffer alone when `h` is 1. So below an odd width each
/// row starts one texel later, and an `n x 1` level keeps the first texels of the level above. That
/// is visible on distant textures whose size is not a power of two, and is reproduced here. `buf`
/// has to be a little larger than the level, because the last row reads past it.
fn halve_mip_in_place(buf: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    let (mut src, mut dst) = (0usize, 0usize);
    for _ in 0..height / 2 {
        for _ in 0..width.div_ceil(2) {
            for c in 0..4 {
                let sum = u32::from(buf[src + c])
                    + u32::from(buf[src + 4 + c])
                    + u32::from(buf[src + stride + c])
                    + u32::from(buf[src + stride + 4 + c]);
                buf[dst + c] = (sum >> 2) as u8;
            }
            src += 8;
            dst += 4;
        }
        src += stride;
    }
}

/// Prepares the levels of a texture as retail does: the colour steps of its [`TextureKind`], then the
/// mip chain at the native size with floor-halved levels.
pub fn prepare_texture_mips(
    width: u32,
    height: u32,
    rgba: &[u8],
    tables: Option<&GammaTables>,
    cfg: TextureUploadConfig,
) -> Vec<(u32, u32, Vec<u8>)> {
    let w = width.max(1);
    let h = height.max(1);
    let expected = (w as usize) * (h as usize) * 4;
    let mut buf = if rgba.len() >= expected {
        rgba[..expected].to_vec()
    } else {
        vec![255u8; expected]
    };
    if cfg.kind != TextureKind::Rgba
        && let Some(t) = tables
    {
        t.apply_texgamma_rgba(&mut buf);
    }
    match cfg.kind {
        TextureKind::Opaque => {
            for px in buf.as_chunks_mut::<4>().0 {
                for b in &mut px[..3] {
                    *b = dither_byte(*b);
                }
            }
        }
        TextureKind::Masked | TextureKind::IndexAlpha => fill_transparent_edges(&mut buf, w, h),
        TextureKind::Rgba => {}
    }

    let mut mips = vec![(w, h, buf.clone())];
    // Room for the reads of the last row past the level (see `halve_mip_in_place`).
    buf.resize(expected + (w as usize + 2) * 16, 0);
    let (mut cur_w, mut cur_h) = (w, h);
    while cfg.mipmaps && (cur_w > 1 || cur_h > 1) {
        halve_mip_in_place(&mut buf, cur_w as usize, cur_h as usize);
        cur_w = (cur_w / 2).max(1);
        cur_h = (cur_h / 2).max(1);
        let len = (cur_w as usize) * (cur_h as usize) * 4;
        mips.push((cur_w, cur_h, buf[..len].to_vec()));
    }
    mips
}

/// The mip chain of true-colour data that is already in display gamma.
pub fn generate_mipmaps_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<(u32, u32, Vec<u8>)> {
    let cfg = TextureUploadConfig {
        kind: TextureKind::Rgba,
        mipmaps: true,
    };
    prepare_texture_mips(width, height, rgba, None, cfg)
}

/// Texels of the textures uploaded, for `gl_texels` (the first level of each).
static UPLOADED_TEXELS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn count_texels(width: u32, height: u32) {
    let texels = u64::from(width) * u64::from(height);
    UPLOADED_TEXELS.fetch_add(texels, std::sync::atomic::Ordering::Relaxed);
}

pub fn uploaded_texels() -> u64 {
    UPLOADED_TEXELS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Uploads an RGBA8 texture prepared by [`prepare_texture_mips`].
#[allow(clippy::too_many_arguments)]
pub fn upload_rgba_texture_mipmapped_with_config(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    tables: Option<&GammaTables>,
    cfg: TextureUploadConfig,
) -> wgpu::TextureView {
    let mut mips = prepare_texture_mips(width, height, rgba, tables, cfg);
    // A WebGL2 device may only take 2048 texels: start the chain at the first level that fits.
    let limit = device.limits().max_texture_dimension_2d;
    let fits = mips
        .iter()
        .position(|&(w, h, _)| w <= limit && h <= limit)
        .unwrap_or(mips.len() - 1);
    mips.drain(..fits);
    let w = mips[0].0;
    let h = mips[0].1;
    count_texels(w, h);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, (mw, mh, data)) in mips.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * mw),
                rows_per_image: Some(*mh),
            },
            wgpu::Extent3d {
                width: *mw,
                height: *mh,
                depth_or_array_layers: 1,
            },
        );
    }
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

/// [`upload_rgba_texture_mipmapped_with_config`] for data already in display gamma.
pub fn upload_rgba_texture_mipmapped(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> wgpu::TextureView {
    upload_rgba_texture_mipmapped_with_config(
        device,
        queue,
        label,
        width,
        height,
        rgba,
        None,
        TextureUploadConfig {
            kind: TextureKind::Rgba,
            mipmaps: true,
        },
    )
}

/// Compact uniform buffer holding active world dynamic lights and spotlights.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GpuLightsUniform {
    pub dlight_pos_rad: [[f32; 4]; MAX_GPU_DLIGHTS],
    pub dlight_col: [[f32; 4]; MAX_GPU_DLIGHTS],
    pub spot_pos_rad: [[f32; 4]; MAX_GPU_SPOTLIGHTS],
    pub spot_dir_cos: [[f32; 4]; MAX_GPU_SPOTLIGHTS],
    pub spot_col: [[f32; 4]; MAX_GPU_SPOTLIGHTS],
    pub counts: [u32; 4],
}

impl Default for GpuLightsUniform {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// Client dynamic point-light & entity-light manager (`R_AddDynamicLights`).
#[derive(Debug, Clone, Default)]
pub struct DLightPool {
    /// By slot; a slot without a light has the radius 0.
    pub dlights: Vec<DynamicLight>,
    pub elights: Vec<DynamicLight>,
    /// The time of the picture being made.
    now: f64,
}

impl DLightPool {
    pub fn clear(&mut self) {
        self.dlights.clear();
        self.elights.clear();
    }

    pub fn add_light(&mut self, mut light: DynamicLight) {
        // `dlight_t::die` is a float while the clock is a double, which decides whether a light
        // that ends with a picture is still in it.
        light.die = f64::from(light.die as f32);
        if light.entity_light {
            if light.key != 0
                && let Some(slot) = self.elights.iter_mut().find(|l| l.key == light.key)
            {
                *slot = light;
                return;
            }
            if self.elights.len() >= MAX_ELIGHTS {
                self.elights.remove(0);
            }
            self.elights.push(light);
        } else {
            if light.key != 0
                && let Some(slot) = self.dlights.iter_mut().find(|l| l.key == light.key)
            {
                *slot = light;
                return;
            }
            // `hw.dll` `0x101a0fc0`: the first slot whose light is over, else the first of all.
            let now = self.now;
            let over = |l: &DynamicLight| l.radius <= 0.0 || l.die < now;
            if let Some(slot) = self.dlights.iter_mut().find(|l| over(l)) {
                *slot = light;
            } else if self.dlights.len() < MAX_DLIGHTS {
                self.dlights.push(light);
            } else {
                self.dlights[0] = light;
            }
        }
    }

    /// Starts the picture of `now`. A light of the world whose time ended since the last picture
    /// lingers in it, see [`BspDlight::lingering`](cs_assets::bsp::BspDlight::lingering).
    pub fn begin(&mut self, now: f64) {
        self.now = now;
        self.elights.retain(|l| l.die >= now);
    }

    /// `hw.dll` `0x101a2940`: after the picture every light shrinks by the time of this frame, and
    /// goes out when nothing is left of it or its time was over in this picture.
    pub fn fade(&mut self, dt: f32) {
        let (now, dt) = (self.now, dt.max(0.0));
        for l in self.dlights.iter_mut().chain(&mut self.elights) {
            l.radius -= l.decay * dt;
            if l.die < now {
                l.radius = 0.0;
            }
        }
        self.elights.retain(|l| l.radius > 0.0);
        while self.dlights.last().is_some_and(|l| l.radius <= 0.0) {
            self.dlights.pop();
        }
    }

    /// Additional entity lighting at `origin` contributed by nearby active `elights` & `dlights`.
    pub fn sample_elights_at(&self, origin: Vec3) -> Vec3 {
        let mut add = Vec3::ZERO;
        let dlights = self.dlights.iter().filter(|l| l.radius > 0.0);
        for l in self.elights.iter().chain(dlights) {
            let r = l.radius.max(1.0);
            let dist = (l.origin - origin).length();
            if dist < r {
                let atten = 1.0 - (dist / r);
                add += Vec3::new(
                    f32::from(l.color[0]) / 255.0,
                    f32::from(l.color[1]) / 255.0,
                    f32::from(l.color[2]) / 255.0,
                ) * atten;
            }
        }
        add
    }

    /// The lights of the picture: `counts[0]` living ones, then `counts[2]` lingering ones that
    /// only the light maps know.
    pub fn pack_uniform(&self, cam_pos: Vec3) -> GpuLightsUniform {
        let mut out = GpuLightsUniform::default();
        let mut sorted: Vec<&DynamicLight> =
            self.dlights.iter().filter(|l| l.radius > 0.0).collect();
        let lingers = |l: &DynamicLight| l.die < self.now;
        sorted.sort_by(|a, b| {
            lingers(a).cmp(&lingers(b)).then_with(|| {
                (a.origin - cam_pos)
                    .length_squared()
                    .total_cmp(&(b.origin - cam_pos).length_squared())
            })
        });
        let nd = sorted.len().min(MAX_GPU_DLIGHTS);
        let alive = sorted.iter().take(nd).filter(|l| !lingers(l)).count();
        for (i, l) in sorted.into_iter().take(nd).enumerate() {
            out.dlight_pos_rad[i] = [l.origin.x, l.origin.y, l.origin.z, l.radius];
            out.dlight_col[i] = [
                f32::from(l.color[0]) / 255.0,
                f32::from(l.color[1]) / 255.0,
                f32::from(l.color[2]) / 255.0,
                1.0,
            ];
        }
        out.counts = [alive as u32, 0, (nd - alive) as u32, 0];
        out
    }
}

/// Retail `EF_DIMLIGHT` on the local player (hw.dll `0x1019fa40`): a point dlight at the end of a
/// 2000-unit trace from the eye along the view angles, key 1, radius 80, grey
/// `(min(1, 500 / dist))^2 * 255`, dying 0.2 s after `now`.
///
/// `solids` are the world and what is solid in it, doors and hostages but no players
/// ([`cs_clientcore::predict::solid_entities`]). A model that is hit has the light at its origin.
pub fn local_flashlight_dlight(
    eye: Vec3,
    forward: Vec3,
    solids: Option<(&WorldCollision, &PmPhysEnts)>,
    now: f64,
) -> DynamicLight {
    const REACH: f32 = 2000.0;
    const POINT_HULL: i32 = 2;
    let end = eye + forward.normalize_or_zero() * REACH;
    let (fraction, origin) = solids.map_or((1.0, end), |(world, solids)| {
        let ents = solids.physents_slice();
        let hit = player_trace(world, ents, eye, end, POINT_HULL, PM_STUDIO_BOX, -1);
        let studio = solids
            .physent(hit.ent)
            .filter(|pe| hit.ent > 0 && !pe.is_brush_model && pe.solid != SOLID_BBOX);
        (hit.fraction, studio.map_or(hit.endpos, |pe| pe.origin))
    });
    let dist = fraction * REACH;
    let k = if dist > 0.0 {
        (500.0 / dist).min(1.0)
    } else {
        1.0
    };
    let grey = (k * k * 255.0).clamp(0.0, 255.0) as u8;
    DynamicLight {
        key: 1,
        entity_light: false,
        origin,
        radius: 80.0,
        color: [grey; 3],
        die: now + 0.2,
        decay: 0.0,
    }
}

/// `EF_BRIGHTLIGHT` on the local player (hw.dll 0x1019fa40): a point dlight 16 units above the
/// origin, key 1, radius 400, colour 250, dying 0.2 s after `now`.
pub fn local_brightlight_dlight(origin: Vec3, now: f64) -> DynamicLight {
    DynamicLight {
        die: now + 0.2,
        ..entity_brightlight_dlight(1, origin, 0, now)
    }
}

/// `EF_BRIGHTLIGHT` on any other entity (hw.dll 0x1019dec0): radius `400 + jitter`, dying 0.001 s
/// after `now`, keyed by the entity index.
pub fn entity_brightlight_dlight(
    entity_key: u16,
    origin: Vec3,
    jitter: u8,
    now: f64,
) -> DynamicLight {
    DynamicLight {
        key: entity_key,
        entity_light: false,
        origin: origin + Vec3::new(0.0, 0.0, 16.0),
        radius: 400.0 + f32::from(jitter & 31),
        color: [250, 250, 250],
        die: now + 0.001,
        decay: 0.0,
    }
}

/// Retail `EF_DIMLIGHT` on any other entity: a point dlight at the entity origin, radius
/// `200 + jitter` (`jitter` in `0..32`, retail `rand() & 31`), colour 100, dying 0.001 s after
/// `now`, keyed by the entity index.
pub fn entity_dimlight_dlight(entity_key: u16, origin: Vec3, jitter: u8, now: f64) -> DynamicLight {
    DynamicLight {
        key: entity_key,
        entity_light: false,
        origin,
        radius: 200.0 + f32::from(jitter & 31),
        color: [100, 100, 100],
        die: now + 0.001,
        decay: 0.0,
    }
}

/// One frame of `CHudNightVision::Draw` (client.dll 0x1005ce50): a weak light at the player's
/// origin that lives 0.1 s. It is made without a key every frame, so the lights of the last
/// 0.1 s add up and the picture depends on the frame rate, as in the retail game.
pub fn night_vision_dlight(origin: Vec3, jitter: u8, now: f64) -> DynamicLight {
    DynamicLight {
        key: 0,
        entity_light: false,
        origin,
        radius: 750.0 + f32::from(jitter.min(50)),
        color: [1, 20, 1],
        die: f64::from(now as f32 + 0.1),
        decay: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_filter_modes_and_native_size_mipmaps() {
        assert_eq!(
            TextureFilterMode::parse("GL_NEAREST"),
            TextureFilterMode::Nearest
        );
        assert_eq!(
            TextureFilterMode::parse("gl_linear_mipmap_nearest"),
            TextureFilterMode::LinearMipmapNearest
        );
        let pot = generate_mipmaps_rgba(8, 8, &[255; 8 * 8 * 4]);
        assert_eq!(pot.len(), 4); // 8, 4, 2, 1
        assert_eq!((pot[3].0, pot[3].1), (1, 1));
        // `hw.dll:0x1023d260` with `GL_ARB_texture_non_power_of_two`: native size, floor-halved.
        let dust_npot = generate_mipmaps_rgba(128, 240, &vec![180u8; 128 * 240 * 4]);
        let sizes: Vec<_> = dust_npot.iter().map(|m| (m.0, m.1)).collect();
        assert_eq!(
            sizes,
            [
                (128, 240),
                (64, 120),
                (32, 60),
                (16, 30),
                (8, 15),
                (4, 7),
                (2, 3),
                (1, 1)
            ]
        );

        // Verify texgammatable is applied BEFORE box-filter mipmap averaging.
        let tables = GammaTables::default();
        let src = [
            100u8, 100, 100, 255, 200, 200, 200, 255, //
            100, 100, 100, 255, 200, 200, 200, 255,
        ];
        let mips = prepare_texture_mips(2, 2, &src, Some(&tables), TextureUploadConfig::default());
        let g100 = u32::from(dither_byte(tables.texture_to_gamma(100)));
        let g200 = u32::from(dither_byte(tables.texture_to_gamma(200)));
        let expected_mip1 = ((g100 * 2 + g200 * 2) >> 2) as u8;
        assert_eq!(mips[1].2[0], expected_mip1);
    }

    #[test]
    fn dlight_pool_replaces_keyed_lights_decays_and_packs() {
        let mut pool = DLightPool::default();
        pool.add_light(DynamicLight {
            key: 7,
            entity_light: false,
            origin: Vec3::new(100.0, 0.0, 0.0),
            radius: 200.0,
            color: [255, 128, 0],
            die: 10.0,
            decay: 50.0,
        });
        pool.add_light(DynamicLight {
            key: 7,
            entity_light: false,
            origin: Vec3::new(50.0, 0.0, 0.0),
            radius: 180.0,
            color: [255, 200, 100],
            die: 10.0,
            decay: 50.0,
        });
        assert_eq!(pool.dlights.len(), 1);
        pool.fade(1.0);
        pool.begin(2.0);
        assert!((pool.dlights[0].radius - 130.0).abs() < 1e-4);

        let u = pool.pack_uniform(Vec3::ZERO);
        assert_eq!(u.counts[0], 1);
        assert_eq!(
            u.counts[1], 0,
            "no spotlights: retail has only point dlights"
        );
        assert!(u.dlight_col[0][0] > 0.9);
    }

    #[test]
    fn night_vision_adds_up_the_lights_of_a_tenth_of_a_second() {
        let mut pool = DLightPool::default();
        let shown = |pool: &mut DLightPool, fps: u32| {
            pool.clear();
            let mut count = 0;
            for frame in 0..fps {
                let now = f64::from(frame) / f64::from(fps) + 0.0001 * f64::from(frame % 2);
                pool.begin(now);
                count = pool.pack_uniform(Vec3::ZERO).counts[0];
                pool.add_light(night_vision_dlight(Vec3::ZERO, 25, now));
                pool.fade(1.0 / fps as f32);
            }
            count
        };
        // 0.1 s of frames, up to the 32 lights that exist.
        assert!((3..=4).contains(&shown(&mut pool, 32)));
        assert!((9..=10).contains(&shown(&mut pool, 100)));
        assert_eq!(shown(&mut pool, 1000), 32);
        // Seen in the original at 20 pictures a second: most lights end just after the third
        // picture, but the end of the second one here is rounded down.
        let step = f64::from(0.05f32);
        for (made, over) in [
            (13.853_931_048_005_828, false),
            (13.903_931_048_750_886, true),
        ] {
            let light = night_vision_dlight(Vec3::ZERO, 0, made);
            assert_eq!(light.die < made + step + step, over, "{made}");
        }
        let light = night_vision_dlight(Vec3::X, 200, 1.0);
        assert_eq!(
            (light.radius, light.color, light.die),
            (800.0, [1, 20, 1], f64::from(1.1f32))
        );
    }

    #[test]
    fn a_light_goes_out_at_radius_zero_and_after_its_time() {
        let light = |radius, die, decay| DynamicLight {
            key: 0,
            entity_light: false,
            origin: Vec3::ZERO,
            radius,
            color: [255; 3],
            die,
            decay,
        };
        let left = |l: DynamicLight| {
            let mut pool = DLightPool::default();
            pool.add_light(l);
            pool.fade(0.5);
            pool.begin(2.0);
            let u = pool.pack_uniform(Vec3::ZERO);
            assert_eq!(u.counts[0] + u.counts[2], pool.dlights.len() as u32);
            (u.counts[0] == 1).then_some(u.dlight_pos_rad[0][3])
        };
        assert_eq!(left(light(10.25, 9.0, 20.0)), Some(0.25));
        assert_eq!(left(light(10.0, 9.0, 20.0)), None);
        assert_eq!(left(light(9.75, 9.0, 20.0)), None);
        // The last moment still counts.
        assert_eq!(left(light(10.0, 2.0, 0.0)), Some(10.0));
        assert_eq!(left(light(10.0, 1.99, 0.0)), None);
    }

    /// The flash of an explosion lives for 0.01 s; it is drawn in full in its first picture and
    /// lingers, smaller, in the next one, unless a new light takes its slot.
    #[test]
    fn a_light_lingers_for_one_picture_after_its_time() {
        let light = |radius, die, decay| DynamicLight {
            key: 0,
            entity_light: false,
            origin: Vec3::ZERO,
            radius,
            color: [255; 3],
            die,
            decay,
        };
        let mut pool = DLightPool::default();
        let mut picture = |now: f64, new: &[DynamicLight]| {
            pool.begin(now);
            for l in new {
                pool.add_light(l.clone());
            }
            let u = pool.pack_uniform(Vec3::ZERO);
            pool.fade(0.05);
            let all = (u.counts[0] + u.counts[2]) as usize;
            let radii: Vec<f32> = u.dlight_pos_rad[..all].iter().map(|l| l[3]).collect();
            (u.counts[0], radii)
        };
        let (flash, glow) = (light(200.0, 1.01, 800.0), light(150.0, 2.0, 200.0));
        assert_eq!(
            picture(1.00, &[flash.clone(), glow]),
            (2, vec![200.0, 150.0])
        );
        assert_eq!(picture(1.05, &[]), (1, vec![140.0, 160.0]));
        assert_eq!(picture(1.10, &[]), (1, vec![130.0]));
        // The free slot is taken first, then the one of the light that lingers.
        let short = light(90.0, 1.16, 0.0);
        assert_eq!(picture(1.15, &[short]), (2, vec![90.0, 120.0]));
        assert_eq!(picture(1.20, &[flash]).0, 1);
        assert_eq!(pool.dlights.len(), 2);
    }

    /// `hw.dll:0x1023cfa0`: with `gl_dither 1` the two top bits of each palette byte are ORed into
    /// the lowest ones, for opaque textures only.
    #[test]
    fn dither_step_is_for_opaque_textures_only() {
        let src = [63u8, 64, 128, 255, 192, 254, 0, 255];
        let prepare = |kind| {
            let cfg = TextureUploadConfig {
                kind,
                mipmaps: false,
            };
            prepare_texture_mips(2, 1, &src, None, cfg)[0].2.clone()
        };
        assert_eq!(
            prepare(TextureKind::Opaque),
            [63, 65, 130, 255, 195, 255, 0, 255]
        );
        for kind in [
            TextureKind::Masked,
            TextureKind::IndexAlpha,
            TextureKind::Rgba,
        ] {
            assert_eq!(prepare(kind), src, "{kind:?}");
        }
    }

    /// `hw.dll:0x1023ac40` and the plain averages of `0x1023d573`: the transparent neighbours of an
    /// opaque texel take its colour, so its colour survives in the mips and only alpha drops.
    #[test]
    fn masked_edges_take_the_mean_of_their_opaque_neighbours() {
        let mut src = vec![0u8; 4 * 4 * 4];
        src[..4].copy_from_slice(&[240, 220, 40, 255]);
        let cfg = TextureUploadConfig {
            kind: TextureKind::Masked,
            mipmaps: true,
        };
        let mips = prepare_texture_mips(4, 4, &src, None, cfg);
        let at = |x: usize, y: usize| mips[0].2[(y * 4 + x) * 4..][..4].to_vec();
        assert_eq!(at(0, 0), [240, 220, 40, 255]);
        assert_eq!(at(1, 1), [240, 220, 40, 0]);
        assert_eq!(at(2, 0), [0, 0, 0, 0], "no opaque neighbour");
        assert_eq!(&mips[1].2[..4], &[240, 220, 40, 63]);

        src[8..12].copy_from_slice(&[101, 0, 41, 255]);
        let mips = prepare_texture_mips(4, 4, &src, None, cfg);
        assert_eq!(&mips[0].2[4..8], &[170, 110, 40, 0], "truncated mean");
    }

    /// The 2x2 average, and the skewed level retail makes below an odd width
    /// (`hw.dll:0x1023d5b0`: `ceil(w / 2)` texels written per row, `floor(w / 2)` uploaded).
    #[test]
    fn only_vulkan_on_nvidia_needs_another_texture_level() {
        use wgpu::Backend::{Dx12, Gl, Vulkan};
        for (ansio, bias) in [
            (1, 0.0),
            (2, -1.0 / 6.0),
            (4, -3.0 / 14.0),
            (8, -0.25),
            (16, -0.25),
        ] {
            assert!(
                (lod_bias_of(Vulkan, 0x10DE, ansio) - bias).abs() < 1e-6,
                "{ansio}"
            );
            for (backend, vendor) in [
                (Gl, 0x10DE),
                (Dx12, 0x10DE),
                (Vulkan, 0x1002),
                (Vulkan, 0x8086),
            ] {
                assert_eq!(
                    lod_bias_of(backend, vendor, ansio),
                    0.0,
                    "{backend:?} {vendor:#x}"
                );
            }
        }
        // The angle filter is off in every other mode.
        assert_eq!(TextureFilterMode::LinearMipmapNearest.anisotropy(16), 1);
        assert_eq!(TextureFilterMode::LinearMipmapLinear.anisotropy(16), 16);
        // Only light maps, which have no smaller copies, are read without the offset.
        for shader in [
            include_str!("shaders/bsp.wgsl"),
            include_str!("shaders/decal.wgsl"),
            include_str!("shaders/fx.wgsl"),
            include_str!("shaders/mdl.wgsl"),
            include_str!("shaders/sprite.wgsl"),
        ] {
            assert!(shader.contains(", u.camera_pos.w)"));
            for read in shader.split("textureSample(").skip(1) {
                assert!(
                    read.starts_with("t_lightmap"),
                    "{}",
                    read.lines().next().unwrap()
                );
            }
        }
    }

    /// The level read for a level asked, on the graphics card of the test: a texture whose level 1
    /// is black and whose other levels are white.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn textures_are_read_at_the_level_the_original_reads() {
        let _gpu = crate::render::headless_gpu_test_lock();
        for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12] {
            check_texture_levels(backend);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn check_texture_levels(backends: wgpu::Backends) {
        const ASKED: [f32; 8] = [1.0625, 1.125, 1.25, 1.375, 1.5, 1.625, 1.75, 1.875];
        // NVIDIA 617.42 under OpenGL, `gl_ansio` 1, 2, 4 and 16.
        const ORIGINAL: [(u16, [f32; 8]); 4] = [
            (1, [1.063, 1.125, 1.251, 1.373, 1.498, 1.624, 1.749, 1.875]),
            (2, [1.0, 1.0, 1.122, 1.310, 1.502, 1.690, 1.878, 2.0]),
            (4, [1.0, 1.0, 1.059, 1.278, 1.502, 1.722, 1.941, 2.0]),
            (16, [1.0, 1.0, 1.0, 1.243, 1.498, 1.749, 2.0, 2.0]),
        ];
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            }))
        else {
            return;
        };
        if adapter.get_info().vendor != 0x10DE {
            return;
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        let texture = |width, height, levels, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage,
                view_formats: &[],
            })
        };
        let levels = texture(
            256,
            256,
            9,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        for level in 0..9u32 {
            let side = 256 >> level;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level: level,
                    ..levels.as_image_copy()
                },
                &vec![if level == 1 { 0 } else { 255 }; (side * side * 4) as usize],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side * 4),
                    rows_per_image: Some(side),
                },
                wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
            );
        }
        let asked = ASKED.map(|a| format!("{a:?}")).join(", ");
        for (ansio, original) in ORIGINAL {
            let mode = TextureFilterMode::LinearMipmapLinear;
            let bias = lod_bias(&device, mode, ansio);
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        "@group(0) @binding(0) var t: texture_2d<f32>;
                        @group(0) @binding(1) var s: sampler;
                        @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
                            return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
                        }}
                        @fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {{
                            var asked = array<f32, 8>({asked});
                            return textureSampleBias(t, s, p.xy * exp2(asked[u32(p.x) / 32u]) / 256.0, {bias:?});
                        }}"
                    )
                    .into(),
                ),
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            let sampler = create_sampler(&device, "level_test", mode, ansio, false);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(
                            &levels.create_view(&wgpu::TextureViewDescriptor::default()),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            });
            let picture = texture(
                256,
                32,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            );
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 1024 * 32,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &picture.create_view(&wgpu::TextureViewDescriptor::default()),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations::default(),
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.draw(0..3, 0..1);
            }
            encoder.copy_texture_to_buffer(
                picture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(1024),
                        rows_per_image: Some(32),
                    },
                },
                picture.size(),
            );
            queue.submit([encoder.finish()]);
            staging
                .slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let bytes = staging.slice(..).get_mapped_range().unwrap().to_vec();
            for (i, want) in original.into_iter().enumerate() {
                let read = 1.0 + f32::from(bytes[1024 * 16 + (i * 32 + 16) * 4]) / 255.0;
                assert!(
                    (read - want).abs() < 0.02,
                    "{backends:?}, gl_ansio {ansio}, level {}: {read} instead of {want}",
                    ASKED[i]
                );
            }
        }
    }

    #[test]
    fn mip_chain_matches_the_retail_loop_for_odd_sizes() {
        let grey = |v: &[u8]| -> Vec<u8> { v.iter().flat_map(|&g| [g, g, g, 255]).collect() };
        let red = |m: &(u32, u32, Vec<u8>)| -> Vec<u8> {
            m.2.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
        };
        let checker: Vec<u8> = (0..96u32 * 80)
            .map(|i| if (i % 96 + i / 96) % 2 == 0 { 201 } else { 100 })
            .collect();
        let mips = generate_mipmaps_rgba(96, 80, &grey(&checker));
        assert_eq!((mips[0].0, mips[0].1), (96, 80));
        assert_eq!(mips[0].2, grey(&checker), "level 0 is unchanged");
        assert_eq!((mips[1].0, mips[1].1), (48, 40));
        assert!(
            red(&mips[1]).iter().all(|&v| v == 150),
            "(201+201+100+100) >> 2"
        );

        // 5x4: rows of 3 texels are written, 2 are uploaded, and the source also slips one texel.
        let src: Vec<u8> = (0..20).map(|i| i * 4).collect();
        let mips = generate_mipmaps_rgba(5, 4, &grey(&src));
        assert_eq!((mips[1].0, mips[1].1), (2, 2));
        // Written in order: mean of 0,1,5,6 = 3; 2,3,7,8 = 5; 4,5,9,10 = 7; then from texel 11.
        assert_eq!(red(&mips[1]), [12, 20, 28, 56]);
        // 2x1 below 4x3 keeps the first texel of the level above.
        let mips = generate_mipmaps_rgba(2, 1, &grey(&[10, 90]));
        assert_eq!(red(&mips[1]), [10]);
    }
}
