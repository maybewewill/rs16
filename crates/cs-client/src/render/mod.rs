//! Top-level wgpu renderer coordinating BSP world, Skybox, the entities of the scene API (brush
//! models, studio models, sprites), flat 3D FX (beams, glows), the first-person view model, and
//! the VGUI2/HUD overlay.

pub mod beam_geom;
pub mod beam_shape;
pub mod bsp_renderer;
pub mod decal_place;
pub mod decal_renderer;
pub(crate) mod driver_thread;
pub mod elights;
pub mod fog;
#[cfg(feature = "fsr")]
pub mod fsr;
pub mod fx_renderer;
pub mod gamma;
mod last_picture;
pub mod lighting;
pub mod mdl_renderer;
pub mod particles;
#[cfg(not(target_arch = "wasm32"))]
mod present;
#[cfg(feature = "rtx")]
pub mod rtx;
mod sample_blend;
pub mod scene;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod scene_cvars_tests;
pub mod screen_fade;
mod shapes;
pub mod sky_bounds;
pub mod skybox;
#[cfg(not(target_arch = "wasm32"))]
mod snapshot;
pub mod speeds;
pub mod sprite_renderer;
#[cfg(feature = "rtx")]
pub mod traced;

/// Process-wide serializer for headless wgpu/Vulkan/DX12 device creation and teardown in tests.
/// Windows Vulkan/DX12 ICD drivers can fault (`0xc0000005`) when multiple test threads concurrently
/// create and destroy independent `wgpu::Instance`/`wgpu::Device` handles in the same process.
/// The calling thread keeps the lock until the driver has let go of it, see [`driver_thread`];
/// asking again is fine.
#[doc(hidden)]
pub fn headless_gpu_test_lock() -> GpuTestLock {
    use std::sync::{Mutex, MutexGuard, PoisonError};
    static LOCK: Mutex<()> = Mutex::new(());
    // Windows tells the libraries of the end of a thread first and the program itself last.
    thread_local! {
        static HELD: std::cell::RefCell<Option<MutexGuard<'static, ()>>> =
            const { std::cell::RefCell::new(None) };
    }
    HELD.with_borrow_mut(|held| {
        held.get_or_insert_with(|| LOCK.lock().unwrap_or_else(PoisonError::into_inner));
    });
    GpuTestLock(())
}

/// Shows that the thread holds [`headless_gpu_test_lock`].
#[doc(hidden)]
#[derive(Debug)]
pub struct GpuTestLock(());

use std::collections::HashMap;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use cs_assets::bsp::{BspDlight, BspMap, EntityLight, FaceRects};
use cs_assets::gamma::GoldSrcGammaConfig;
#[cfg(feature = "rtx")]
use cs_assets::materials::MaterialTable;
use cs_assets::scheme::SkyboxTextures;
use cs_clientcore::hud::CustomDecalInfo;
use cs_clientcore::tempents::DynamicLight;
use cs_cvar::CVarRegistry;
use cs_pm::collision::WorldCollision;
use cs_vfs::Vfs;
use egui_wgpu::ScreenDescriptor;
use glam::{Mat4, Vec3};
use tracing::info;
#[cfg(not(target_arch = "wasm32"))]
use winit::window::Window;

use crate::camera::Camera;
use crate::render::bsp_renderer::{
    BspDrawParams, BspRenderStats, BspRenderer, PreparedBrushEntity, WorldPassKind,
};
use crate::render::decal_renderer::{DecalRenderer, DecalSpawn};
#[cfg(feature = "fsr")]
use crate::render::fsr::{FsrConfig, FsrQuality, FsrRenderer};
use crate::render::fx_renderer::{FxBeam, FxDrawParams, FxPoint, FxRenderer};
use crate::render::lighting::{GpuLightsUniform, TextureFilterMode, TextureUploadConfig};
use crate::render::mdl_renderer::{DEFAULT_SKY_VEC, MdlPassParams, MdlRenderer, StudioInstance};
#[cfg(feature = "rtx")]
use crate::render::rtx::{RtxConfig, RtxFrameParams, RtxRenderer};
use crate::render::scene::{
    BrushDraw, DrawLists, EntRenderMode, FramePass, ModelKind, ModelRegistry, SceneFrame,
    StudioDraw, TransDraw, ViewBasis, build_pass_draw_lists,
};
use crate::render::shapes::StudioShapes;
use crate::render::skybox::SkyboxRenderer;
use crate::render::sprite_renderer::{SpritePassParams, SpriteRenderer};

/// Alias for [`Renderer`] matching the `SceneRenderer::prewarm_assets` API surface.
pub type SceneRenderer = Renderer;

/// Summary counts returned by [`Renderer::prewarm_assets`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrewarmReport {
    pub models_loaded: usize,
    pub sprites_loaded: usize,
    pub decals_loaded: usize,
}

/// Standard GoldSrc `decals.wad` impact/blood/scorch decals pre-warmed at map load.
pub const DEFAULT_PREWARM_DECALS: &[&str] = &[
    "{shot1",
    "{shot2",
    "{shot3",
    "{shot4",
    "{shot5",
    "{bigshot1",
    "{bigshot2",
    "{bigshot3",
    "{bigshot4",
    "{bigshot5",
    "{bproof1",
    "{scorch1",
    "{scorch2",
    "{scorch3",
    "{blood1",
    "{blood2",
    "{blood3",
    "{blood4",
    "{blood5",
    "{blood6",
    "{break1",
    "{break2",
    "{break3",
];

/// Standard combat sprites pre-warmed at map load so first-shot flashes/blood/smoke never stall.
pub const DEFAULT_PREWARM_SPRITES: &[&str] = &[
    "sprites/muzzleflash1.spr",
    "sprites/muzzleflash2.spr",
    "sprites/muzzleflash3.spr",
    "sprites/muzzleflash4.spr",
    "sprites/wall_puff1.spr",
    "sprites/wall_puff2.spr",
    "sprites/wall_puff3.spr",
    "sprites/wall_puff4.spr",
    "sprites/black_smoke1.spr",
    "sprites/black_smoke2.spr",
    "sprites/black_smoke3.spr",
    "sprites/black_smoke4.spr",
    "sprites/pistol_smoke1.spr",
    "sprites/pistol_smoke2.spr",
    "sprites/rifle_smoke1.spr",
    "sprites/rifle_smoke2.spr",
    "sprites/rifle_smoke3.spr",
    "sprites/gas_puff_01.spr",
    "sprites/smokepuff.spr",
    "sprites/blood.spr",
    "sprites/bloodspray.spr",
    "sprites/fexplo.spr",
    "sprites/eexplo.spr",
    "sprites/wsplash3.spr",
    "sprites/steam1.spr",
    "sprites/zerogxplode.spr",
    "sprites/effects/rain.spr",
    "sprites/effects/ripple.spr",
    "sprites/effects/snowflake.spr",
];

/// Common player, shell-casing, gib, and grenade models pre-warmed at map load.
pub const DEFAULT_PREWARM_MDLS: &[&str] = &[
    "models/player/urban/urban.mdl",
    "models/player/gsg9/gsg9.mdl",
    "models/player/sas/sas.mdl",
    "models/player/gign/gign.mdl",
    "models/player/terror/terror.mdl",
    "models/player/leet/leet.mdl",
    "models/player/arctic/arctic.mdl",
    "models/player/guerilla/guerilla.mdl",
    "models/pshell.mdl",
    "models/rshell.mdl",
    "models/rshell_big.mdl",
    "models/shotgunshell.mdl",
    "models/hgibs.mdl",
    "models/glassgibs.mdl",
    "models/woodgibs.mdl",
    "models/metalplategibs.mdl",
    "models/w_hegrenade.mdl",
    "models/w_flashbang.mdl",
    "models/w_smokegrenade.mdl",
    "models/w_c4.mdl",
];

fn extract_map_wave_height(map: &BspMap) -> f32 {
    for ent in &map.entities {
        let is_world = ent
            .get("classname")
            .is_some_and(|c| c.eq_ignore_ascii_case("worldspawn"));
        if !is_world {
            continue;
        }
        for (k, v) in &ent.properties {
            if k.eq_ignore_ascii_case("waveheight")
                && let Ok(h) = v.trim().parse::<f32>()
                && h.is_finite()
                && h > 0.0
            {
                // `CWorld::KeyValue` (`mp.dll` `0x100c2150`).
                return h * 0.125;
            }
        }
    }
    0.0
}

/// `sv_skycolor` from the `_light` key (`CEnvLight::KeyValue`, `mp.dll:0x100823f0`): one number is
/// grey, a fourth is the brightness; then the curve of the light compiler.
fn sky_color_from_key(value: &str) -> Option<[f32; 3]> {
    let nums: Vec<i32> = value
        .split_whitespace()
        .map_while(|s| s.parse().ok())
        .take(4)
        .collect();
    let rgb = match nums[..] {
        [grey] => [grey; 3],
        [r, g, b] => [r, g, b],
        [r, g, b, v] => [r, g, b].map(|c| (f64::from(c) * (f64::from(v) / 255.0)) as i32),
        _ => return None,
    };
    Some(rgb.map(|c| ((f64::from(c) / 114.0).powf(0.6) * 264.0).trunc() as f32))
}

fn extract_map_sky_lighting(map: &BspMap) -> (Vec3, Option<[f32; 3]>) {
    for ent in &map.entities {
        let is_sun = ent
            .get("classname")
            .is_some_and(|c| c.eq_ignore_ascii_case("light_environment"));
        if !is_sun {
            continue;
        }
        let mut pitch_deg: f32 = 0.0;
        let mut yaw_deg: f32 = 0.0;
        let mut explicit_pitch: Option<f32> = None;
        let mut color: Option<[f32; 3]> = None;

        for (k, v) in &ent.properties {
            if k.eq_ignore_ascii_case("angles") {
                let mut it = v.split_whitespace().filter_map(|s| s.parse::<f32>().ok());
                if let Some(p) = it.next() {
                    pitch_deg = p;
                }
                if let Some(y) = it.next() {
                    yaw_deg = y;
                }
            } else if k.eq_ignore_ascii_case("angle") {
                if let Ok(y) = v.trim().parse::<f32>() {
                    yaw_deg = y;
                }
            } else if k.eq_ignore_ascii_case("pitch") {
                if let Ok(p) = v.trim().parse::<f32>() {
                    explicit_pitch = Some(p);
                }
            } else if k.eq_ignore_ascii_case("_light") {
                color = sky_color_from_key(v);
            }
        }

        // `CEnvLight::Spawn` (`mp.dll:0x10082930`) negates the pitch of either key.
        let angles = Vec3::new(-explicit_pitch.unwrap_or(pitch_deg), yaw_deg, 0.0);
        let dir = cs_pm::pm::math::angle_vectors(angles).0;
        let dir = dir.normalize_or(DEFAULT_SKY_VEC);
        return (dir, color);
    }
    (DEFAULT_SKY_VEC, None)
}

/// The cvars that leave parts of the scene out or show how it is made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCvars {
    /// The picture stays as it is and only the HUD is drawn over it (hw.dll `0x10244610`).
    pub r_norefresh: bool,
    /// The light of the world follows the dynamic lights and the light styles.
    pub r_dynamic: bool,
    /// The world is drawn whole and not only what the eye may see (hw.dll `0x1024b6c0`).
    pub r_novis: bool,
    /// 0 leaves the world alone, without the gun; 2 shows the bones and 3 the hit boxes in place of
    /// the models, 4 the hit boxes over them.
    pub r_drawentities: f32,
    /// Lines around the faces of the world and of brush entities. With 2 nothing covers them.
    pub gl_wireframe: f32,
    /// Counts what each picture shows, see [`Renderer::take_speeds`].
    pub r_speeds: bool,
}

impl Default for SceneCvars {
    fn default() -> Self {
        Self {
            r_norefresh: false,
            r_dynamic: true,
            r_novis: false,
            r_drawentities: 1.0,
            gl_wireframe: 0.0,
            r_speeds: false,
        }
    }
}

impl SceneCvars {
    pub fn from_cvars(cvars: &CVarRegistry) -> Self {
        let on = |name| cvars.get_f32(name) != 0.0;
        Self {
            r_norefresh: on("r_norefresh"),
            r_dynamic: on("r_dynamic"),
            r_novis: on("r_novis"),
            r_drawentities: cvars.get_f32("r_drawentities"),
            gl_wireframe: cvars.get_f32("gl_wireframe"),
            r_speeds: on("r_speeds"),
        }
    }
}

pub struct RenderSettings<'a> {
    pub gamma: f32,
    pub texgamma: f32,
    pub lightgamma: f32,
    pub brightness: f32,
    pub gl_overbright: bool,
    pub direct: f32,
    /// Without effect, as in retail on every GPU with non-power-of-two textures (see
    /// [`TextureUploadConfig`]).
    pub gl_picmip: i32,
    /// Without effect, see `gl_picmip`.
    pub gl_max_size: u32,
    /// Without effect, see `gl_picmip`.
    pub gl_round_down: i32,
    pub fov_deg: f32,
    pub viewmodel_fov: f32,
    /// `gl_widescreen_yfov`: `true` = Hor+ (`4:3` vertical FOV preserved, Build 10210 default),
    /// `false` = classic Vert- (horizontal FOV fixed).
    pub gl_widescreen_yfov: bool,
    pub aspect_mode: &'a str,
    pub texture_mode: TextureFilterMode,
    pub anisotropy: u16,
    pub msaa_samples: u32,
    /// The original blends the samples of a pixel itself on the full screen and leaves it to the
    /// graphics driver in a window (see [`sample_blend`]).
    pub fullscreen: bool,
    pub software_mode: bool,
    pub r_vis: bool,
    pub scene: SceneCvars,
    /// The projection of `dev_overview` ([`crate::dev_overview`]) in place of the usual one. The
    /// sky and the decals are left out and what nothing covers is green (hw.dll `0x10244130`).
    pub overview: Option<Mat4>,
    pub r_decals: usize,
    pub wave_height: f32,
    pub debug_mode: f32,
    pub time_sec: f32,
    pub fog: fog::PictureFog,
}

impl Default for RenderSettings<'static> {
    fn default() -> Self {
        Self {
            gamma: 2.5,
            texgamma: 2.0,
            lightgamma: 2.5,
            brightness: 0.0,
            gl_overbright: false,
            direct: 0.9,
            gl_picmip: 0,
            gl_max_size: 512,
            gl_round_down: 3,
            fov_deg: 90.0,
            viewmodel_fov: 90.0,
            gl_widescreen_yfov: true,
            aspect_mode: "widescreen",
            texture_mode: TextureFilterMode::LinearMipmapLinear,
            anisotropy: 1,
            msaa_samples: 1,
            fullscreen: false,
            software_mode: false,
            r_vis: true,
            scene: SceneCvars::default(),
            overview: None,
            r_decals: 1024,
            wave_height: 0.0,
            debug_mode: 0.0,
            time_sec: 0.0,
            fog: fog::PictureFog::default(),
        }
    }
}

impl RenderSettings<'_> {
    /// Only the faces are drawn that the eye may see.
    fn culls_world(&self) -> bool {
        self.r_vis && !self.scene.r_novis
    }
}

/// One step of the main 3D scene pass, in the order [`SCENE_PASS_ORDER`] runs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenePass {
    /// World surfaces that are opaque / alpha-tested.
    WorldOpaque,
    /// The visible part of the sky box, tested against the world (`hw.dll` `0x1024ac90`).
    Skybox,
    WorldDecals,
    SolidBrushEntities,
    /// Planar shadows and the opaque studio models.
    OpaqueStudio,
    /// World water / additive / blended surfaces: after the opaque models and the sky so a
    /// wading player is seen through the surface rather than painted over by it (GAP-136).
    WorldTranslucent,
    /// Ground shadows, then the brushes, models and sprites with a render mode in one far-to-near
    /// list, then particles (`DrawLists::trans`, `hw.dll` `0x101fa870`).
    TransEntities,
    /// Beams, tracers and points: after everything else, so also over a glass in front of them.
    Fx,
    XrayStudio,
}

/// Draw order of the main 3D scene pass.
pub const SCENE_PASS_ORDER: [ScenePass; 9] = [
    ScenePass::WorldOpaque,
    ScenePass::Skybox,
    ScenePass::WorldDecals,
    ScenePass::SolidBrushEntities,
    ScenePass::OpaqueStudio,
    ScenePass::WorldTranslucent,
    ScenePass::TransEntities,
    ScenePass::Fx,
    ScenePass::XrayStudio,
];

const MAX_BSP_DLIGHTS: usize = 32;
/// The part of the depth range the first-person gun is drawn in (`glDepthRange` of
/// `R_DrawViewModel`).
const VIEWMODEL_DEPTH: f32 = 0.3;

fn lights_to_bsp_dlights(lights: &GpuLightsUniform) -> ([BspDlight; MAX_BSP_DLIGHTS], usize) {
    let mut buf: [BspDlight; MAX_BSP_DLIGHTS] = std::array::from_fn(|_| BspDlight {
        origin: Vec3::ZERO,
        radius: 0.0,
        minlight: 0.0,
        color: [0, 0, 0],
        lingering: false,
    });
    let alive = lights.counts[0] as usize;
    let nd = (alive + lights.counts[2] as usize)
        .min(lights.dlight_pos_rad.len())
        .min(MAX_BSP_DLIGHTS);
    for (i, slot) in buf.iter_mut().take(nd).enumerate() {
        let pr = lights.dlight_pos_rad[i];
        let c = lights.dlight_col[i];
        *slot = BspDlight {
            origin: Vec3::new(pr[0], pr[1], pr[2]),
            radius: pr[3],
            minlight: 0.0,
            color: [
                (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
            lingering: i >= alive,
        };
    }
    (buf, nd)
}

/// A second world render into a picture-in-picture target (the retail spectator inset,
/// `V_CalcSpectatorRefdef` second pass): the 3D scene seen from `camera` at `width` x `height`.
#[derive(Debug, Clone)]
pub struct InsetRequest {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
}

/// Offscreen colour/depth(/MSAA) targets of the inset pass. The colour texture is registered with
/// egui so the HUD paints the finished inset (frame included) like any other image.
struct InsetTargets {
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,
    size: (u32, u32),
    samples: u32,
    egui_id: egui::TextureId,
}

/// What the shell hands the renderer next to the entity scene.
pub struct SceneDynamicData<'a> {
    pub vfs: Option<&'a Vfs>,
    /// The first-person view model, drawn after the world in the near part of its depth.
    pub viewmodel: Option<StudioInstance<'a>>,
    pub beams: &'a [FxBeam],
    pub points: &'a [FxPoint],
    pub decals: &'a [DecalSpawn],
    /// All but the permanent decals go before `decals` come (`events/decal_reset.sc`).
    pub decals_reset: bool,
    pub custom_decals: Option<&'a HashMap<u8, CustomDecalInfo>>,
    pub lightstyles: &'a [f32; 64],
    pub lights: GpuLightsUniform,
    pub elights: &'a [DynamicLight],
    pub flashes: &'a [scene::GunFlash],
    pub glows: &'a [scene::Glow],
    /// Sprites that glow behind something: they are not drawn, but light what they reach.
    pub hidden_glows: &'a [scene::RenderEntity],
    /// Spectator inset: rendered into the inset target (see [`Renderer::ensure_inset_target`])
    /// before the main frame.
    pub inset: Option<InsetRequest>,
}

const DEFAULT_LIGHTSTYLES_EVAL: [f32; 64] = [1.0; 64];

impl<'a> Default for SceneDynamicData<'a> {
    fn default() -> Self {
        Self {
            vfs: None,
            viewmodel: None,
            beams: &[],
            points: &[],
            decals: &[],
            decals_reset: false,
            custom_decals: None,
            lightstyles: &DEFAULT_LIGHTSTYLES_EVAL,
            lights: GpuLightsUniform::default(),
            elights: &[],
            flashes: &[],
            glows: &[],
            hidden_glows: &[],
            inset: None,
        }
    }
}

/// Lightweight per-frame GPU draw-call and CPU->GPU upload counters captured by
/// [`Renderer::render_frame`] (used by telemetry and `cargo xtask bench --gpu`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderFrameStats {
    pub draw_calls: usize,
    pub triangles: usize,
    pub bytes_uploaded: u64,
    pub bsp_draw_calls: usize,
    pub mdl_draw_calls: usize,
    pub sprite_draw_calls: usize,
    pub decal_draw_calls: usize,
    pub fx_draw_calls: usize,
    pub sky_draw_calls: usize,
}

pub struct Renderer {
    /// Before the surface: dropping it waits until the last frame is shown.
    #[cfg(not(target_arch = "wasm32"))]
    presenter: Option<present::Presenter>,
    pub surface: Option<wgpu::Surface<'static>>,
    offscreen_tex: Option<wgpu::Texture>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Render configuration: `format` is the format every pipeline renders in (never sRGB).
    pub config: wgpu::SurfaceConfiguration,
    /// Format the surface itself is configured with (differs from `config.format` only on
    /// sRGB-only surfaces, see [`choose_surface_formats`]).
    surface_format: wgpu::TextureFormat,
    /// The finished picture of the window: frames are drawn into it and copied (raw bytes) to the
    /// surface, which does not keep its pixels. `None` when the surface cannot be copied into.
    present_tex: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// The picture texture (`present_tex` or `offscreen_tex`) holds a finished frame.
    picture_kept: bool,
    last_picture: last_picture::LastPicture,
    shapes: shapes::ShapeRenderer,
    shape_lists: shapes::ShapeLists,
    /// [`BspMap::face_outlines`] of every brush model, made for the first `gl_wireframe`.
    outlines: Vec<Vec<cs_assets::bsp::FaceOutline>>,
    /// See [`Renderer::set_next_frame_at`].
    #[cfg(not(target_arch = "wasm32"))]
    next_frame_at: Option<std::time::Instant>,
    #[cfg(not(target_arch = "wasm32"))]
    timing: present::Timing,
    /// Blends the samples of a frame; without it the passes do (see [`sample_blend`]).
    sample_blend: Option<sample_blend::SampleBlend>,
    supported_present_modes: Vec<wgpu::PresentMode>,
    depth_view: wgpu::TextureView,
    msaa_samples: u32,
    /// The most samples the adapter can draw with (1 or 4).
    max_samples: u32,
    msaa_color_view: Option<wgpu::TextureView>,
    pub bsp: BspRenderer,
    pub skybox: SkyboxRenderer,
    /// Sky pictures of the map and the [`gamma::display_gamma_key`] they were uploaded with.
    sky_textures: Option<(SkyboxTextures, u64)>,
    sky_bounds: Option<sky_bounds::SkyBounds>,
    /// Made when `r_speeds` first asks for it.
    face_counter: Option<speeds::FaceCounter>,
    /// The pictures since [`take_speeds`](Self::take_speeds), while `r_speeds` is on.
    speeds: Vec<speeds::PictureCounts>,
    pub decals: DecalRenderer,
    pub mdl_view: MdlRenderer,
    /// Studio entities of the scene API.
    mdl_scene: MdlRenderer,
    sprites: SpriteRenderer,
    /// Precache model table of the scene API.
    models: ModelRegistry,
    /// Entities of the scene API for the next frame; `None` draws the world alone.
    entity_scene: Option<SceneFrame>,
    loaded_map: Option<BspMap>,
    face_rects: FaceRects,
    world_collision: Option<WorldCollision>,
    map_wave_height: f32,
    /// World projection far plane (`gl_zmax` / `movevars.zmax`).
    z_far: f32,
    sky_vec: Vec3,
    sky_color: Option<[f32; 3]>,
    /// `r_glowshellfreq`.
    glow_shell_freq: f32,
    right_handed_player: Option<u16>,
    pub fx: FxRenderer,
    /// The engine `ScreenFade` quad (wgpu blend states), drawn before the HUD pass.
    screen_fade: screen_fade::ScreenFadeRenderer,
    pending_fade: Option<screen_fade::ScreenFadeDraw>,
    #[cfg(feature = "fsr")]
    pub fsr: FsrRenderer,
    #[cfg(feature = "rtx")]
    pub rtx: RtxRenderer,
    #[cfg(feature = "fsr")]
    fsr_config: FsrConfig,
    #[cfg(feature = "rtx")]
    rtx_config: RtxConfig,
    #[cfg(feature = "rtx")]
    live: traced::live::Live,
    /// The shots of this picture, at the barrels as they are drawn.
    #[cfg(feature = "rtx")]
    flashes: Vec<scene::GunFlash>,
    /// Beams and sparks of this picture.
    #[cfg(feature = "rtx")]
    beam_glows: Vec<scene::Glow>,
    #[cfg(feature = "rtx")]
    material_table: Option<MaterialTable>,
    last_render_dimensions: (u32, u32),
    pub egui_renderer: egui_wgpu::Renderer,
    /// egui destroys a texture at once, and the GPU refuses a frame that still draws with it: these
    /// go when the frame is out.
    egui_textures_to_free: Vec<egui::TextureId>,
    pub adapter_name: String,
    pub backend_name: String,
    scratch_solid_brushes: Vec<PreparedBrushEntity>,
    scratch_trans_brushes: Vec<PreparedBrushEntity>,
    last_frame_stats: RenderFrameStats,
    inset: Option<InsetTargets>,
    last_frame_stats_inset: RenderFrameStats,
    last_inset_stats: Option<RenderFrameStats>,
    inset_frames: u64,
}

fn wanted_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    #[cfg(feature = "rtx")]
    return traced::features(adapter);
    #[cfg(not(feature = "rtx"))]
    {
        let _ = adapter;
        wgpu::Features::empty()
    }
}

/// Selects WebGL2 downlevel limits on GL backends so browser WebGL2 fallback stays within caps.
pub fn required_limits_for_adapter(adapter: &wgpu::Adapter) -> wgpu::Limits {
    if adapter.get_info().backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits())
    } else {
        #[allow(unused_mut)]
        let mut limits = wgpu::Limits::default().using_resolution(adapter.limits());
        #[cfg(feature = "rtx")]
        {
            let can = adapter.limits();
            limits.max_storage_buffers_per_shader_stage =
                can.max_storage_buffers_per_shader_stage.clamp(8, 16);
            limits.max_storage_buffer_binding_size = can
                .max_storage_buffer_binding_size
                .min(1 << 30)
                .max(limits.max_storage_buffer_binding_size);
            limits.max_buffer_size = can.max_buffer_size.min(1 << 30).max(limits.max_buffer_size);
        }
        limits
    }
}

/// The sample count a frame is drawn with: 4 when `gl_msaa` asks for it and the adapter can draw
/// and resolve four samples in the picture's format (`color`) and in the depth buffer's (`depth`),
/// otherwise 1, as retail does without `GL_EXT_framebuffer_multisample`.
pub fn effective_sample_count(
    wanted: u32,
    color: wgpu::TextureFormatFeatureFlags,
    depth: wgpu::TextureFormatFeatureFlags,
) -> u32 {
    use wgpu::TextureFormatFeatureFlags as F;
    let can = color.contains(F::MULTISAMPLE_X4 | F::MULTISAMPLE_RESOLVE)
        && depth.contains(F::MULTISAMPLE_X4);
    if wanted >= 4 && can { 4 } else { 1 }
}

/// The most samples `adapter` can draw a frame in `format` with.
fn max_sample_count(adapter: &wgpu::Adapter, format: wgpu::TextureFormat) -> u32 {
    let flags = |f| adapter.get_texture_format_features(f).flags;
    let samples = effective_sample_count(4, flags(format), flags(DEPTH_FORMAT));
    if samples == 1 {
        info!("This adapter has no 4x anti-aliasing: gl_msaa is ignored");
    }
    samples
}

/// Selects the swapchain [`wgpu::PresentMode`] for `gl_vsync`:
/// - `gl_vsync 0`: prefers `Immediate` -> `Mailbox` -> `Fifo` (sub-ms classic scanout)
/// - `gl_vsync 1`: `Fifo`
pub fn select_present_mode(supported: &[wgpu::PresentMode], vsync: bool) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::Fifo
    } else if supported.contains(&wgpu::PresentMode::Immediate) {
        wgpu::PresentMode::Immediate
    } else if supported.contains(&wgpu::PresentMode::Mailbox) {
        wgpu::PresentMode::Mailbox
    } else {
        wgpu::PresentMode::Fifo
    }
}

/// `SurfaceConfiguration::desired_maximum_frame_latency`. Always the shortest queue: the retail
/// `gl_lowlatency` is a `glFinish` and a sleep after the swap, not a queue depth.
pub const SWAPCHAIN_FRAME_LATENCY: u32 = 1;

/// Parsed `r_refdll` backend preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendPreference {
    Auto,
    Vulkan,
    Dx12,
    Metal,
    Gl,
}

impl BackendPreference {
    /// Maps `r_refdll` (`auto`, `vulkan`, `dx12`, `metal`, `gl`) into a typed preference.
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "vulkan" | "vk" => Self::Vulkan,
            "dx12" | "d3d12" | "direct3d12" => Self::Dx12,
            "metal" => Self::Metal,
            "gl" | "opengl" | "gles" => Self::Gl,
            _ => Self::Auto,
        }
    }

    /// Ordered backend masks to probe, each in its own isolated `wgpu::Instance`.
    ///
    /// `Auto` always tries `wgpu::Backends::PRIMARY` (Vulkan / DX12 / Metal, **without GL**) first
    /// and only constructs a separate `wgpu::Backends::GL` instance if every primary backend fails.
    pub fn attempt_order(self) -> &'static [wgpu::Backends] {
        match self {
            Self::Auto => {
                #[cfg(target_os = "windows")]
                {
                    &[
                        wgpu::Backends::PRIMARY,
                        wgpu::Backends::DX12,
                        wgpu::Backends::GL,
                    ]
                }
                #[cfg(not(target_os = "windows"))]
                {
                    &[wgpu::Backends::PRIMARY, wgpu::Backends::GL]
                }
            }
            Self::Vulkan => &[wgpu::Backends::VULKAN],
            Self::Dx12 => &[wgpu::Backends::DX12],
            Self::Metal => &[wgpu::Backends::METAL],
            Self::Gl => &[wgpu::Backends::GL],
        }
    }
}

/// A pass over the world's picture and depth, the depth cleared.
/// Has holes but cannot be seen through elsewhere.
fn is_lattice(d: &BrushDraw) -> bool {
    d.mode == EntRenderMode::TransAlpha && d.blend >= 1.0
}

/// `debug_mode` of the world for textures without light.
const UNLIT: f32 = 2.0;

/// Goes on in a picture that is there already.
#[cfg(feature = "rtx")]
fn over_world<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    (color, depth): (&wgpu::TextureView, &wgpu::TextureView),
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("cs16_3d_over_pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

fn begin_world<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    (color, depth): (&wgpu::TextureView, &wgpu::TextureView),
    resolve_target: Option<&wgpu::TextureView>,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("cs16_3d_world_pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

impl Renderer {
    /// `gl_dump` for the adapter in use: what it is and which features are on.
    pub fn gl_dump(&self) -> String {
        let info = self.device.adapter_info();
        let version = format!("{:?} {} {}", info.backend, info.driver, info.driver_info);
        let features: Vec<String> = self
            .device
            .features()
            .iter_names()
            .map(|(name, _)| name.to_string())
            .collect();
        cs_clientcore::console_dumps::gl_dump(
            &cs_clientcore::console_dumps::gpu_vendor(info.vendor),
            &info.name,
            version.trim(),
            &features.join(" "),
        )
    }

    /// Initializes a desktop window renderer respecting `r_refdll` (`auto`, `vulkan`, `dx12`,
    /// `metal`, `gl`), passing the window display handle into `wgpu::InstanceDescriptor` and
    /// keeping `Backends::PRIMARY` strictly isolated from `Backends::GL` in `auto` mode.
    #[cfg(not(target_arch = "wasm32"))]
    #[inline(never)]
    pub fn new_for_window(window: Arc<Window>, backend_cvar: &str) -> Result<Box<Self>, String> {
        let pref = BackendPreference::parse(backend_cvar);
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        let mut last_err = String::from("no GPU backend attempted");
        for &backends in pref.attempt_order() {
            let mut desc =
                wgpu::InstanceDescriptor::new_with_display_handle(Box::new(Arc::clone(&window)));
            desc.backends = backends;
            let instance = wgpu::Instance::new(desc);
            let surface = match instance.create_surface(Arc::clone(&window)) {
                Ok(s) => s,
                Err(err) => {
                    last_err = format!("create wgpu surface ({backends:?}): {err}");
                    tracing::debug!(
                        ?backends,
                        %err,
                        "wgpu surface creation failed; trying next backend"
                    );
                    continue;
                }
            };
            match pollster::block_on(Self::new_from_surface_boxed(
                &instance, surface, width, height,
            )) {
                Ok(renderer) => return Ok(renderer),
                Err(err) => {
                    last_err = format!("initialize wgpu renderer ({backends:?}): {err}");
                    tracing::debug!(
                        ?backends,
                        %err,
                        "wgpu renderer initialization failed; trying next backend"
                    );
                }
            }
        }
        Err(last_err)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[inline(never)]
    pub fn new(window: Arc<Window>) -> Self {
        *Self::new_for_window(window, "auto").expect("initialize native wgpu renderer")
    }

    /// Initializes the renderer asynchronously from any pre-created `wgpu::Surface` (desktop or canvas).
    pub async fn new_from_surface(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        Self::new_from_surface_boxed(instance, surface, width, height)
            .await
            .map(|r| *r)
    }

    /// Heap-allocated variant of [`Self::new_from_surface`].
    pub async fn new_from_surface_boxed(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Box<Self>, String> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("find compatible GPU adapter: {e}"))?;

        let adapter_info = adapter.get_info();
        let backend_name = format!("{:?}", adapter_info.backend);
        info!(
            gpu = %adapter_info.name,
            backend = %backend_name,
            "Initialized wgpu adapter"
        );

        let limits = required_limits_for_adapter(&adapter);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("cs16-device"),
                required_features: wanted_features(&adapter),
                required_limits: limits,
                ..Default::default()
            })
            .await
            .map_err(|e| format!("create wgpu device: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let (surface_format, format) = choose_surface_formats(&caps.formats)?;
        if surface_format != format && !caps.usages.contains(wgpu::TextureUsages::COPY_DST) {
            return Err(
                "the surface only offers sRGB formats and cannot be copied into".to_string(),
            );
        }

        let supported_present_modes = caps.present_modes;
        let present_mode = select_present_mode(&supported_present_modes, false);

        let surface_usage = if caps.usages.contains(wgpu::TextureUsages::COPY_DST) {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };

        let mut config = wgpu::SurfaceConfiguration {
            usage: surface_usage,
            format: surface_format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: SWAPCHAIN_FRAME_LATENCY,
        };
        surface.configure(&device, &config);
        // Every pipeline renders in the linear-named format; the surface is fed by a raw
        // copy from `present_tex` so the already gamma-encoded bytes are shown unchanged.
        config.format = format;

        let mut renderer = Self::finish_init(
            Some(surface),
            None,
            device,
            queue,
            config,
            supported_present_modes,
            adapter_info.name,
            backend_name,
            adapter_info.backend,
            max_sample_count(&adapter, format),
        )?;
        renderer.surface_format = surface_format;
        Ok(renderer)
    }

    /// The configuration the surface itself is (re)configured with.
    fn surface_configuration(&self) -> wgpu::SurfaceConfiguration {
        let mut cfg = self.config.clone();
        cfg.format = self.surface_format;
        cfg
    }

    /// Initializes a windowless offscreen wgpu renderer for `--headless` captures and tests.
    #[cfg(not(target_arch = "wasm32"))]
    #[inline(never)]
    pub fn new_headless(width: u32, height: u32) -> Result<Self, String> {
        Self::new_headless_boxed(width, height).map(|r| *r)
    }

    /// Heap-allocated variant of [`Self::new_headless`], probing `Backends::PRIMARY` first and
    /// falling back to a separate `Backends::GL` instance only if every primary backend fails.
    #[cfg(not(target_arch = "wasm32"))]
    #[inline(never)]
    pub fn new_headless_boxed(width: u32, height: u32) -> Result<Box<Self>, String> {
        let mut last_err = String::from("no headless GPU backend attempted");
        for &backends in BackendPreference::Auto.attempt_order() {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backends;
            let instance = wgpu::Instance::new(desc);
            // `WGPU_ADAPTER_NAME` names the card, to try another one than the fastest.
            let named =
                pollster::block_on(wgpu::util::initialize_adapter_from_env(&instance, None));
            let adapter = match named.or_else(|_| {
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                }))
            }) {
                Ok(a) => a,
                Err(err) => {
                    last_err = format!("find headless GPU adapter ({backends:?}): {err}");
                    continue;
                }
            };

            let adapter_info = adapter.get_info();
            let backend_name = format!("{:?}", adapter_info.backend);
            info!(
                gpu = %adapter_info.name,
                backend = %backend_name,
                "Initialized headless wgpu adapter"
            );

            let limits = required_limits_for_adapter(&adapter);
            let (device, queue) =
                match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("cs16-headless-device"),
                    required_features: wanted_features(&adapter),
                    required_limits: limits,
                    ..Default::default()
                })) {
                    Ok(dq) => dq,
                    Err(err) => {
                        last_err = format!("create headless wgpu device ({backends:?}): {err}");
                        continue;
                    }
                };

            let format = wgpu::TextureFormat::Rgba8Unorm;
            let w = width.max(1);
            let h = height.max(1);
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                format,
                color_space: wgpu::SurfaceColorSpace::Auto,
                width: w,
                height: h,
                present_mode: wgpu::PresentMode::Fifo,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: vec![],
                desired_maximum_frame_latency: 1,
            };
            let offscreen = create_offscreen_color(&device, format, w, h);

            return Self::finish_init(
                None,
                Some(offscreen),
                device,
                queue,
                config,
                vec![wgpu::PresentMode::Fifo],
                adapter_info.name,
                backend_name,
                adapter_info.backend,
                max_sample_count(&adapter, format),
            );
        }
        Err(last_err)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn finish_init(
        surface: Option<wgpu::Surface<'static>>,
        offscreen_tex: Option<wgpu::Texture>,
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
        supported_present_modes: Vec<wgpu::PresentMode>,
        adapter_name: String,
        backend_name: String,
        backend: wgpu::Backend,
        max_samples: u32,
    ) -> Result<Box<Self>, String> {
        let format = config.format;
        let config_format = config.format;
        let screen_fade = screen_fade::ScreenFadeRenderer::new(&device, format);
        let last_picture = last_picture::LastPicture::new(&device, format);
        let shapes = shapes::ShapeRenderer::new(format);
        let sample_blend = sample_blend::SampleBlend::new(&device, format);
        let msaa_samples = 1;
        let depth_view = create_depth_view(&device, config.width, config.height, msaa_samples);
        let bsp = BspRenderer::new(&device, format);
        let skybox = SkyboxRenderer::new(&device, format);
        let decals = DecalRenderer::new(&device, format);
        let mdl_view = MdlRenderer::new(&device, format);
        let mdl_scene = MdlRenderer::new(&device, format);
        let sprites = SpriteRenderer::new(&device, format);
        let fx = FxRenderer::new(&device, &queue, format);
        #[cfg(feature = "fsr")]
        let fsr = FsrRenderer::new(&device, format);
        #[cfg(feature = "rtx")]
        let rtx = RtxRenderer::new(&device, &queue, backend, format);
        #[cfg(not(feature = "rtx"))]
        let _ = backend;
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            format,
            egui_wgpu::RendererOptions {
                depth_stencil_format: None,
                msaa_samples: 1,
                ..Default::default()
            },
        );
        let init_dims = (config.width, config.height);

        Ok(Box::new(Self {
            surface,
            offscreen_tex,
            device,
            queue,
            config,
            supported_present_modes,
            depth_view,
            msaa_samples,
            max_samples,
            msaa_color_view: None,
            bsp,
            skybox,
            sky_textures: None,
            sky_bounds: None,
            face_counter: None,
            speeds: Vec::new(),
            decals,
            mdl_view,
            mdl_scene,
            sprites,
            models: ModelRegistry::default(),
            entity_scene: None,
            surface_format: config_format,
            present_tex: None,
            picture_kept: false,
            last_picture,
            #[cfg(not(target_arch = "wasm32"))]
            presenter: None,
            #[cfg(not(target_arch = "wasm32"))]
            next_frame_at: None,
            #[cfg(not(target_arch = "wasm32"))]
            timing: present::Timing::default(),
            sample_blend,
            loaded_map: None,
            shapes,
            shape_lists: Default::default(),
            outlines: Vec::new(),
            face_rects: FaceRects::default(),
            world_collision: None,
            map_wave_height: 0.0,
            z_far: crate::world_range::DEFAULT_Z_FAR,
            sky_vec: DEFAULT_SKY_VEC,
            sky_color: None,
            glow_shell_freq: 2.2,
            right_handed_player: None,
            fx,
            screen_fade,
            pending_fade: None,
            #[cfg(feature = "fsr")]
            fsr,
            #[cfg(feature = "rtx")]
            rtx,
            #[cfg(feature = "fsr")]
            fsr_config: FsrConfig::default(),
            #[cfg(feature = "rtx")]
            rtx_config: RtxConfig::default(),
            #[cfg(feature = "rtx")]
            live: traced::live::Live::new(config_format),
            #[cfg(feature = "rtx")]
            flashes: Vec::new(),
            #[cfg(feature = "rtx")]
            beam_glows: Vec::new(),
            #[cfg(feature = "rtx")]
            material_table: None,
            last_render_dimensions: init_dims,
            egui_renderer,
            egui_textures_to_free: Vec::new(),
            adapter_name,
            backend_name,
            scratch_solid_brushes: Vec::new(),
            scratch_trans_brushes: Vec::new(),
            last_frame_stats: RenderFrameStats::default(),
            inset: None,
            last_frame_stats_inset: RenderFrameStats::default(),
            last_inset_stats: None,
            inset_frames: 0,
        }))
    }

    /// When the frame limiter lets the frame after the next [`Renderer::render_frame`] start. If
    /// that is at once, it may be worked out while this one still goes to the screen.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_next_frame_at(&mut self, at: std::time::Instant) {
        self.next_frame_at = Some(at);
    }

    /// Waits until the last frame is out and the surface is free.
    fn settle(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(presenter) = &mut self.presenter
            && let Some(took) = presenter.settle()
        {
            self.timing.way_out = took;
        }
    }

    /// Waits until the GPU has the last frame. What is written to the queue before that would be
    /// seen by it.
    fn settle_queue(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(presenter) = &mut self.presenter {
            let asked = std::time::Instant::now();
            presenter.settle_queue();
            self.timing.queue_wait = asked.elapsed();
            self.timing.finish = presenter.finish.take().unwrap_or(self.timing.finish);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn may_overlap(&self) -> bool {
        let until_next = self
            .next_frame_at
            .map(|at| at.saturating_duration_since(std::time::Instant::now()));
        present::may_overlap(until_next, self.config.present_mode, &self.timing)
    }

    /// Ends the recording of a frame, beside this thread if it may and the last frame is out.
    /// Whoever takes the result waits for it.
    fn finish(
        &mut self,
        encoder: wgpu::CommandEncoder,
    ) -> std::sync::mpsc::Receiver<wgpu::CommandBuffer> {
        let (tell, finished) = std::sync::mpsc::channel();
        let finish = move || {
            let _ = tell.send(encoder.finish());
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let beside = self.may_overlap() && self.timing.may_finish_beside();
            let left = match &mut self.presenter {
                Some(presenter) if beside => presenter.begin(finish),
                _ => Some(finish),
            };
            let start = std::time::Instant::now();
            self.timing.finish_here = std::time::Duration::ZERO;
            if let Some(finish) = left {
                finish();
                self.timing.finish_here = start.elapsed();
                self.timing.finish = self.timing.finish_here;
            }
        }
        #[cfg(target_arch = "wasm32")]
        finish();
        finished
    }

    /// The next picture of the surface, `None` when it has none to give.
    fn acquire(&mut self) -> Option<wgpu::SurfaceTexture> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.timing.asks_for_picture(std::time::Instant::now());
            if let Some(presenter) = &mut self.presenter
                && let Some(took) = presenter.try_settle().ok()?
            {
                self.timing.way_out = took;
            }
        }
        let surface = self.surface.as_ref()?;
        #[cfg(not(target_arch = "wasm32"))]
        let asked = std::time::Instant::now();
        let picture = surface.get_current_texture();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.timing.surface_wait = asked.elapsed();
        }
        match picture {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => Some(tex),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&self.device, &self.surface_configuration());
                None
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => None,
        }
    }

    /// Counters of the inset pass of the most recent [`Renderer::render_frame`] (`None` when that
    /// frame had no inset).
    pub fn last_inset_stats(&self) -> Option<RenderFrameStats> {
        self.last_inset_stats
    }

    /// Number of inset passes rendered since the renderer was created.
    pub fn inset_frames_rendered(&self) -> u64 {
        self.inset_frames
    }

    /// Makes sure the inset target is `width` x `height` pixels and returns the egui texture the HUD
    /// paints it with. Call before building the UI of a frame whose scene carries an
    /// [`InsetRequest`] of the same size; the id stays valid until the size changes.
    pub fn ensure_inset_target(&mut self, width: u32, height: u32) -> Option<egui::TextureId> {
        let size = (width.max(1), height.max(1));
        let samples = self.msaa_samples;
        if let Some(t) = &mut self.inset
            && t.size == size
        {
            if t.samples != samples {
                t.depth_view = create_depth_view(&self.device, size.0, size.1, samples);
                t.msaa_view = (samples > 1).then(|| {
                    create_msaa_color_view(
                        &self.device,
                        self.config.format,
                        size.0,
                        size.1,
                        samples,
                    )
                });
                t.samples = samples;
            }
            return Some(t.egui_id);
        }
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cs16_spectator_inset_color"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let egui_id = match self.inset.take() {
            Some(old) => {
                self.egui_renderer.update_egui_texture_from_wgpu_texture(
                    &self.device,
                    &color_view,
                    wgpu::FilterMode::Linear,
                    old.egui_id,
                );
                old.egui_id
            }
            None => self.egui_renderer.register_native_texture(
                &self.device,
                &color_view,
                wgpu::FilterMode::Linear,
            ),
        };
        self.inset = Some(InsetTargets {
            color,
            color_view,
            depth_view: create_depth_view(&self.device, size.0, size.1, samples),
            msaa_view: (samples > 1).then(|| {
                create_msaa_color_view(&self.device, self.config.format, size.0, size.1, samples)
            }),
            size,
            samples,
            egui_id,
        });
        Some(egui_id)
    }

    /// Returns the draw-call and CPU->GPU upload counters captured during the most recent
    /// completed [`Renderer::render_frame`] call.
    pub fn last_frame_stats(&self) -> RenderFrameStats {
        self.last_frame_stats
    }

    /// The sample count of the last frame, and the most the adapter can draw with.
    pub fn samples(&self) -> u32 {
        self.msaa_samples
    }

    pub fn max_samples(&self) -> u32 {
        self.max_samples
    }

    /// How a line between two rows of pixels looks in a frame like the last one.
    pub fn line_look(&self, fullscreen: bool) -> crate::ui::screens::LineLook {
        use crate::ui::screens::LineLook;
        if self.msaa_samples == 1 {
            LineLook::Sharp
        } else if self.sample_blend.is_some() && !fullscreen {
            LineLook::Light
        } else {
            LineLook::Average
        }
    }

    fn ensure_msaa_targets(&mut self, samples: u32) {
        let target_samples = samples;
        if self.msaa_samples == target_samples
            && (target_samples == 1 || self.msaa_color_view.is_some())
        {
            return;
        }
        self.msaa_samples = target_samples;
        self.depth_view = create_depth_view(
            &self.device,
            self.config.width,
            self.config.height,
            target_samples,
        );
        self.msaa_color_view = if target_samples > 1 {
            Some(create_msaa_color_view(
                &self.device,
                self.config.format,
                self.config.width,
                self.config.height,
                target_samples,
            ))
        } else {
            None
        };
        self.bsp.rebuild_pipelines(&self.device, target_samples);
        self.skybox.rebuild_pipelines(&self.device, target_samples);
        self.decals.rebuild_pipelines(&self.device, target_samples);
        self.mdl_view
            .rebuild_pipelines(&self.device, target_samples);
        self.mdl_scene
            .rebuild_pipelines(&self.device, target_samples);
        self.sprites.rebuild_pipelines(&self.device, target_samples);
        self.fx.rebuild_pipelines(&self.device, target_samples);
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.settle();
        self.config.width = width;
        self.config.height = height;
        self.picture_kept = false;
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.surface_configuration());
        } else {
            self.offscreen_tex = Some(create_offscreen_color(
                &self.device,
                self.config.format,
                width,
                height,
            ));
        }
        self.depth_view = create_depth_view(&self.device, width, height, self.msaa_samples);
        if self.msaa_samples > 1 {
            self.msaa_color_view = Some(create_msaa_color_view(
                &self.device,
                self.config.format,
                width,
                height,
                self.msaa_samples,
            ));
        }
    }

    /// Reconfigures the swapchain when `gl_vsync` changes its `PresentMode`. Returns `true` when
    /// updated.
    pub fn sync_swapchain_latency(&mut self, vsync: bool) -> bool {
        let target_mode = select_present_mode(&self.supported_present_modes, vsync);
        if self.config.present_mode == target_mode
            && self.config.desired_maximum_frame_latency == SWAPCHAIN_FRAME_LATENCY
        {
            return false;
        }
        self.settle();
        self.config.present_mode = target_mode;
        self.config.desired_maximum_frame_latency = SWAPCHAIN_FRAME_LATENCY;
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.surface_configuration());
            info!(
                present_mode = ?target_mode,
                gl_vsync = u8::from(vsync),
                "Reconfigured swapchain latency controls"
            );
        }
        true
    }

    /// Binds the map's `<map>_detail.txt` detail textures (retail `r_detailtextures`).
    pub fn set_detail_textures(&mut self, details: &[cs_assets::detail::DetailTexture]) {
        self.settle();
        self.bsp
            .set_detail_textures(&self.device, &self.queue, details);
    }

    /// Width over height of the scene in the picture.
    pub fn view_aspect(&self, aspect_mode: &str) -> f32 {
        let (w, h) = (self.config.width.max(1), self.config.height.max(1));
        let (.., w, h) = compute_viewport(w as f32, h as f32, aspect_mode);
        w / h.max(1.0)
    }

    /// The box around all corners of the map.
    pub fn map_bounds(&self) -> Option<(Vec3, Vec3)> {
        let corners = &self.loaded_map.as_ref()?.vertices_raw;
        let start = (Vec3::splat(32_000.0), Vec3::splat(-32_000.0));
        Some(
            corners
                .iter()
                .fold(start, |(min, max), &v| (min.min(v), max.max(v))),
        )
    }

    /// `r_detailtextures` (gated by `r_detailtexturessupported` in the Options menu).
    pub fn set_detail_textures_enabled(&mut self, enabled: bool) {
        self.bsp.set_detail_enabled(enabled);
    }

    pub fn load_map(&mut self, map: &BspMap, sky: &SkyboxTextures) {
        self.settle();
        self.bsp.upload_map(&self.device, &self.queue, map);
        self.sky_textures = Some((sky.clone(), gamma::display_gamma_key()));
        self.upload_sky();
        self.sky_bounds = sky_bounds::SkyBounds::from_map(map);
        self.face_counter = None;
        self.decals.clear();
        let lightmap = self.bsp.lightmap_texture_view();
        self.decals.set_map(&self.device, map, lightmap.as_ref());
        self.map_wave_height = extract_map_wave_height(map);
        let (sky_vec, sky_color) = extract_map_sky_lighting(map);
        self.sky_vec = sky_vec;
        self.sky_color = sky_color;
        self.loaded_map = Some(map.clone());
        self.outlines.clear();
        self.face_rects = map.face_rects();
        self.world_collision = Some(WorldCollision::from_bsp(map));
        #[cfg(feature = "rtx")]
        {
            self.rtx.on_map_loaded(sky);
            self.live.forget_map();
        }
        #[cfg(not(feature = "rtx"))]
        let _ = sky;
    }

    fn upload_sky(&mut self) {
        if let Some((sky, _)) = &self.sky_textures {
            let tables = gamma::display_gamma_tables();
            self.skybox
                .upload_skybox(&self.device, &self.queue, sky, &tables);
        }
    }

    pub fn unload_map(&mut self) {
        self.sky_bounds = None;
        self.face_counter = None;
        self.sky_textures = None;
        self.bsp.clear_map();
        self.decals.clear();
        self.decals.clear_map();
        self.map_wave_height = 0.0;
        self.sky_vec = DEFAULT_SKY_VEC;
        self.sky_color = None;
        self.loaded_map = None;
        self.outlines.clear();
        self.world_collision = None;
        #[cfg(feature = "rtx")]
        {
            self.rtx.on_map_unloaded();
            self.live.forget_map();
        }
    }

    /// Configures AMD FidelityFX Super Resolution 1.0 (`r_fsr`, `r_fsr_quality`, `r_fsr_sharpness`).
    #[cfg(feature = "fsr")]
    pub fn set_fsr_config(&mut self, config: FsrConfig) {
        self.fsr_config = config;
        if !config.enabled {
            self.fsr.release_targets();
        }
    }

    #[cfg(feature = "fsr")]
    pub fn fsr_config(&self) -> FsrConfig {
        self.fsr_config
    }

    /// Configures real-time GPU BVH ray tracing (`r_rtx`, `r_rtx_shadows`, `r_rtx_reflections`, `r_rtx_gi`).
    #[cfg(feature = "rtx")]
    pub fn set_rtx_config(&mut self, config: RtxConfig) {
        self.rtx_config = config;
        if !config.is_enabled() {
            self.rtx.release_screen_targets();
        }
    }

    /// All light of the world by rays (`r_rtx 3`) at a quality of 1 to 4; 0 = off.
    #[cfg(feature = "rtx")]
    pub fn set_traced_light(&mut self, level: i32) {
        match self.no_traced_light() {
            None => self.live.set_level(level),
            Some(why) => self.live.refuse(level > 0, why),
        }
    }

    /// Shows only the light, on grey walls.
    #[cfg(feature = "rtx")]
    pub fn show_only_light(&mut self, on: bool) {
        self.live.plain = on;
    }

    /// Shows only the paint of the walls, without light; white elsewhere.
    #[cfg(feature = "rtx")]
    pub fn show_only_paint(&mut self, on: bool) {
        self.live.paint = on;
    }

    /// Where the lights of shots, fire and the engine stood in the last picture.
    #[cfg(feature = "rtx")]
    pub fn traced_lamps(&self) -> &[Vec3] {
        &self.live.lamps
    }

    /// Leaves the walls as flat as they are.
    #[cfg(feature = "rtx")]
    pub fn show_flat_walls(&mut self, on: bool) {
        self.live.flat = on;
    }

    /// For films: the picture waits for the traced light.
    #[cfg(feature = "rtx")]
    pub fn wait_for_traced_light(&mut self, on: bool) {
        self.live.wait = on;
    }

    /// The light of the map is followed by rays, and what glows is wanted
    /// ([`crate::view::ViewInputs::traced`]).
    pub fn traced_light_is_drawn(&self) -> bool {
        #[cfg(feature = "rtx")]
        return self.live.is_on() && self.live.is_ready();
        #[cfg(not(feature = "rtx"))]
        false
    }

    /// True while the light of the map is made ready; until then it is drawn as always.
    #[cfg(feature = "rtx")]
    pub fn traced_light_is_preparing(&self) -> bool {
        self.live.is_preparing()
    }

    #[cfg(feature = "rtx")]
    fn no_graphics_card(&self) -> Option<&'static str> {
        let kind = self.device.adapter_info().device_type;
        (kind == wgpu::DeviceType::Cpu).then_some("there is no graphics card, the processor draws")
    }

    /// Why this graphics card cannot trace the light of any map, if so. One made of software would
    /// need seconds for every picture.
    #[cfg(feature = "rtx")]
    fn no_traced_light(&self) -> Option<&'static str> {
        let limits = self.device.limits();
        let most = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        if let Some(why) = self.no_graphics_card() {
            Some(why)
        } else if limits.max_storage_buffers_per_shader_stage < 16 {
            Some("the graphics card has too few inputs for its shaders")
        } else if most < traced::scene::LEAST_BUFFER {
            Some("the graphics card cannot hold it")
        } else {
            None
        }
    }

    /// Whether the graphics card can trace light at all.
    #[cfg(feature = "rtx")]
    pub fn can_trace_light(&self) -> bool {
        self.no_traced_light().is_none()
    }

    /// Why `r_rtx 3` draws this map as always, told once for each map.
    pub fn take_traced_light_trouble(&mut self) -> Option<&'static str> {
        #[cfg(feature = "rtx")]
        return self.live.take_trouble();
        #[cfg(not(feature = "rtx"))]
        None
    }

    #[cfg(feature = "rtx")]
    pub fn rtx_config(&self) -> RtxConfig {
        self.rtx_config
    }

    /// Synchronizes both FSR 1.0 and RTX BVH settings directly from `CVarRegistry`.
    pub fn sync_modern_graphics(&mut self, cvars: &CVarRegistry) {
        #[cfg(feature = "fsr")]
        {
            let fsr_sharp = cvars.get_f32("r_fsr_sharpness");
            self.set_fsr_config(FsrConfig {
                enabled: cvars.get_bool("r_fsr"),
                quality: FsrQuality::from_cvar(cvars.get_i32("r_fsr_quality")),
                sharpness: if fsr_sharp.is_finite() {
                    fsr_sharp.clamp(0.0, 2.0)
                } else {
                    0.2
                },
            });
        }
        #[cfg(feature = "rtx")]
        {
            // 3 has nothing in common with the two others.
            let mode = cvars.get_i32("r_rtx");
            self.set_traced_light(if mode >= 3 {
                cvars.get_i32("r_rtx_quality").clamp(1, 4)
            } else {
                0
            });
            self.set_rtx_config(RtxConfig {
                mode: if mode >= 3 { 0 } else { mode.clamp(0, 2) },
                shadows: cvars.get_bool("r_rtx_shadows"),
                reflections: cvars.get_bool("r_rtx_reflections"),
                gi: cvars.get_bool("r_rtx_gi"),
            });
        }
        #[cfg(not(any(feature = "fsr", feature = "rtx")))]
        let _ = cvars;
    }

    /// Returns whether the active GPU adapter supports real-time BVH ray tracing (`r_rtx`).
    pub fn rtx_supported(&self) -> bool {
        #[cfg(feature = "rtx")]
        {
            self.rtx.is_supported()
        }
        #[cfg(not(feature = "rtx"))]
        {
            false
        }
    }

    /// Human-readable reason when [`Self::rtx_supported`] is `false` (for `Options -> Video` tooltip).
    pub fn rtx_unavailable_reason(&self) -> Option<&str> {
        #[cfg(feature = "rtx")]
        {
            self.rtx.unavailable_reason()
        }
        #[cfg(not(feature = "rtx"))]
        {
            Some("Compiled without opt-in `rtx` feature (Tier 2)")
        }
    }

    /// Why the options offer no ray tracing on this computer, if so.
    pub fn no_rays(&self) -> Option<&str> {
        #[cfg(feature = "rtx")]
        if let Some(why) = self.no_graphics_card() {
            return Some(why);
        }
        (!self.rtx_supported()).then(|| self.rtx_unavailable_reason().unwrap_or("not supported"))
    }

    /// Actual internal 3D scene resolution rendered during the most recent frame
    /// (equals scaled FSR resolution when `r_fsr 1`, or native display size when `r_fsr 0`).
    pub fn last_render_dimensions(&self) -> (u32, u32) {
        self.last_render_dimensions
    }

    /// Duration (in milliseconds) of the most recent SAH BVH build.
    #[cfg(feature = "rtx")]
    pub fn last_rtx_bvh_build_ms(&self) -> f32 {
        self.rtx.last_build_ms()
    }

    /// `(node_count, tri_count, max_depth, water_tri_count, glossy_tri_count)` of the uploaded BVH.
    #[cfg(feature = "rtx")]
    pub fn rtx_bvh_stats(&self) -> Option<(u32, u32, usize, usize, usize)> {
        self.rtx.bvh_stats()
    }

    /// Lazily builds and uploads the RTX SAH BVH for the currently loaded map (also runs
    /// automatically on the first rendered frame with `r_rtx > 0`).
    #[cfg(feature = "rtx")]
    pub fn ensure_rtx_bvh_built(&mut self, vfs: Option<&Vfs>) -> bool {
        if !self.rtx.is_supported() {
            return false;
        }
        let Some(ref map) = self.loaded_map else {
            return false;
        };
        if self.material_table.is_none()
            && let Some(v) = vfs
        {
            self.material_table = Some(MaterialTable::load(v));
        }
        let default_mats = MaterialTable::default();
        let mats = self.material_table.as_ref().unwrap_or(&default_mats);
        let lm_view = self.bsp.lightmap_texture_view();
        self.rtx
            .ensure_scene_uploaded(&self.device, &self.queue, map, lm_view.as_ref(), mats)
    }

    #[cfg(feature = "rtx")]
    fn prepare_traced_light(&mut self, vfs: Option<&Vfs>, styles: &[f32; 64]) -> bool {
        let (map, sky, table) = (&self.loaded_map, &self.sky_textures, &self.material_table);
        self.live.prepare(&self.device, &self.queue, || {
            Some(traced::scene::Input {
                map: map.clone()?,
                sky: sky.as_ref()?.0.clone(),
                materials: table
                    .clone()
                    .or_else(|| vfs.map(MaterialTable::load))
                    .unwrap_or_default(),
                styles: *styles,
            })
        })
    }

    /// Reads back the headless offscreen color target as tightly packed RGBA8 pixels
    /// `(width, height, rgba_bytes)` for GPU parity & visual-diff verification tests.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn readback_offscreen_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        let tex = self.offscreen_tex.as_ref()?;
        self.readback_texture_rgba(tex, self.config.width.max(1), self.config.height.max(1))
    }

    /// RGBA readback of the spectator inset target (`None` before the first inset pass).
    pub fn readback_inset_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        let t = self.inset.as_ref()?;
        self.readback_texture_rgba(&t.color, t.size.0, t.size.1)
    }

    fn readback_texture_rgba(
        &self,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cs16_readback_staging"),
            size: (padded_bpr as u64) * (h as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cs16_readback_encoder"),
            });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(enc.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let is_bgra = matches!(
            self.config.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let row_start = (y * padded_bpr) as usize;
            let row = &mapped[row_start..row_start + (w * 4) as usize];
            for px in row.as_chunks::<4>().0 {
                if is_bgra {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                } else {
                    rgba.extend_from_slice(px);
                }
            }
        }
        drop(mapped);
        staging.unmap();
        Some((w, h, rgba))
    }

    /// Override map-level `WaveHeight` (e.g. from `worldspawn` or server `sv_wateramp`).
    pub fn set_wave_height(&mut self, wave_height: f32) {
        self.map_wave_height = if wave_height.is_finite() {
            wave_height.max(0.0)
        } else {
            0.0
        };
    }

    /// Sets the world projection far plane (retail `movevars.zmax`, mirrored in `gl_zmax`).
    pub fn set_z_far(&mut self, z_far: f32) {
        self.z_far = crate::world_range::z_far_from_cvar(z_far);
    }

    /// Current world projection far plane.
    pub fn z_far(&self) -> f32 {
        self.z_far
    }

    /// Map-level `WaveHeight` parsed from `worldspawn` (or overridden via [`Self::set_wave_height`]).
    pub fn map_wave_height(&self) -> f32 {
        self.map_wave_height
    }

    /// Compute a scenic camera overlooking the largest water surface in the currently loaded BSP
    /// (used by `--ui aztec:water` headless visual-parity captures).
    pub fn first_water_camera_view(&self) -> Option<Camera> {
        let map = self.loaded_map.as_ref()?;
        let mut best_center = None;
        let mut best_area = 0.0f32;
        for batch in &map.batches {
            let first = batch.first_index as usize;
            let end = first
                .saturating_add(batch.index_count as usize)
                .min(map.render_indices.len());
            let mut idx = first;
            while idx + 2 < end {
                let v0 = map.render_vertices[map.render_indices[idx] as usize];
                let v1 = map.render_vertices[map.render_indices[idx + 1] as usize];
                let v2 = map.render_vertices[map.render_indices[idx + 2] as usize];
                idx += 3;
                if (v0.flags & cs_assets::bsp::SURF_FLAG_WATER) == 0 {
                    continue;
                }
                let p0 = Vec3::from_array(v0.position);
                let p1 = Vec3::from_array(v1.position);
                let p2 = Vec3::from_array(v2.position);
                let area = (p1 - p0).cross(p2 - p0).length() * 0.5;
                if area > best_area {
                    best_area = area;
                    best_center = Some((p0 + p1 + p2) / 3.0);
                }
            }
        }
        let wc = best_center?;
        let cam_pos = wc + Vec3::new(-140.0, -90.0, 95.0);
        let dir = (wc - cam_pos).normalize();
        Some(Camera {
            position: cam_pos,
            yaw_deg: dir.y.atan2(dir.x).to_degrees(),
            pitch_deg: (-dir.z).asin().to_degrees().clamp(-60.0, 60.0),
            roll_deg: 0.0,
        })
    }

    /// Set sun lighting vector (`sv_skyvec`) and optional sun color (`sv_skycolor_r/g/b`, `0..=255`)
    /// used by [`MdlRenderer`] when shading studio models.
    pub fn set_sky_lighting(&mut self, sky_vec: Vec3, sky_color: Option<[f32; 3]>) {
        self.sky_vec = sky_vec.normalize_or(DEFAULT_SKY_VEC);
        self.sky_color = sky_color;
    }

    /// `gl_alphamin`: alpha-test threshold of `kRenderTransAlpha` brush entities.
    pub fn set_gl_alphamin(&mut self, alpha_min: f32) {
        self.bsp.set_alpha_min(alpha_min);
    }

    /// The own player's entity number while `cl_righthand` is on: the body in third person is then
    /// drawn like the gun (see [`StudioInstance::flip_winding`]).
    pub fn set_right_handed_player(&mut self, entity: Option<u16>) {
        self.right_handed_player = entity;
    }

    /// `r_glowshellfreq`: how fast the glow-shell chrome origin circles the model.
    pub fn set_glow_shell_freq(&mut self, freq: f32) {
        self.glow_shell_freq = if freq.is_finite() { freq } else { 2.2 };
    }

    /// Current `(sky_vec, sky_color)` sun lighting configuration.
    pub fn sky_lighting(&self) -> (Vec3, Option<[f32; 3]>) {
        (self.sky_vec, self.sky_color)
    }

    /// Pre-upload `.mdl`, `.spr`, and `decals.wad` assets into GPU buffers/textures at map load so
    /// first-shot combat never stalls on disk I/O or buffer creation.
    pub fn prewarm_assets(
        &mut self,
        vfs: &Vfs,
        mdl_paths: &[&str],
        spr_paths: &[&str],
        decal_names: &[&str],
    ) -> PrewarmReport {
        self.settle();
        let mut models_loaded = 0usize;
        for &path in mdl_paths {
            let is_vm = path
                .rsplit('/')
                .next()
                .is_some_and(|f| f.to_ascii_lowercase().starts_with("v_"));
            let loaded = if is_vm {
                self.mdl_view
                    .prewarm_models(&self.device, &self.queue, vfs, &[path])
            } else {
                self.mdl_scene
                    .prewarm_models(&self.device, &self.queue, vfs, &[path])
            };
            models_loaded += loaded;
        }
        let sprites_loaded =
            self.sprites
                .prewarm_sprites(&self.device, &self.queue, vfs, spr_paths);
        let decals_loaded = self
            .decals
            .prewarm_decals(&self.device, &self.queue, vfs, decal_names);
        PrewarmReport {
            models_loaded,
            sprites_loaded,
            decals_loaded,
        }
    }

    /// Sync gamma & texture-upload config before pre-warming assets at map load so uploaded
    /// textures match active video settings without re-uploading on the first rendered frame.
    pub fn prewarm_assets_with_config(
        &mut self,
        vfs: &Vfs,
        mdl_paths: &[&str],
        spr_paths: &[&str],
        decal_names: &[&str],
        gamma_cfg: GoldSrcGammaConfig,
        tex_cfg: TextureUploadConfig,
    ) -> PrewarmReport {
        self.settle();
        self.mdl_view
            .sync_gamma_and_tex_cfg(&self.device, &self.queue, gamma_cfg, tex_cfg);
        self.mdl_scene
            .sync_gamma_and_tex_cfg(&self.device, &self.queue, gamma_cfg, tex_cfg);
        self.decals.sync_gamma(gamma_cfg, tex_cfg);
        self.prewarm_assets(vfs, mdl_paths, spr_paths, decal_names)
    }

    /// Convenience helper pre-warming the standard CS 1.6 combat models, sprites, and `decals.wad`
    /// decals (`{shot1..5`, `{bigshot1..5`, `{bproof1`, `{scorch1..3`, `{blood1..6`, `{break1..3`).
    pub fn prewarm_default_combat_assets(&mut self, vfs: &Vfs) -> PrewarmReport {
        self.prewarm_assets(
            vfs,
            DEFAULT_PREWARM_MDLS,
            DEFAULT_PREWARM_SPRITES,
            DEFAULT_PREWARM_DECALS,
        )
    }

    /// Evaluate the 4 world-space attachment points (`mstudioattachment_t`) of a cached viewmodel
    /// instance (e.g. for exact `5001`/`5011`/`5021`/`5031` muzzleflash placement).
    pub fn query_viewmodel_attachments(&self, inst: &StudioInstance<'_>) -> Option<[Vec3; 4]> {
        self.mdl_view.query_instance_attachments(inst)
    }

    /// Evaluate the 4 world-space attachment points (`mstudioattachment_t`) of a cached world/3rd-person
    /// studio model instance.
    pub fn query_scene_attachments(&self, inst: &StudioInstance<'_>) -> Option<[Vec3; 4]> {
        self.mdl_scene.query_instance_attachments(inst)
    }

    /// The models read so far: see [`crate::view::ViewBuilder::share_models`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn studio_models(&self) -> impl Iterator<Item = (&str, &Arc<cs_assets::mdl::StudioModel>)> {
        (self.mdl_view.studio_models()).chain(self.mdl_scene.studio_models())
    }

    pub fn clear_model_caches(&mut self) {
        self.mdl_view.clear_cache();
        self.mdl_scene.clear_cache();
        self.sprites.clear_cache();
    }

    /// Install the precache model table (`modelindex` -> `*N` / `.mdl` / `.spr`) used to resolve
    /// scene entities. Call on every new map / precache list.
    pub fn set_model_registry(&mut self, models: ModelRegistry) {
        self.models = models;
    }

    /// Provide the entities of the next frame through the scene API. While a scene is set the
    /// world pass skips the BSP submodels (they are drawn as entities with their transform).
    /// `None` draws the world alone.
    /// The `ScreenFade` to draw this frame (`None` for none): a full-screen quad with the
    /// retail blend states, drawn after the 3D scene and before the HUD, so `hud_draw 0` cannot
    /// skip it.
    pub fn set_screen_fade(&mut self, fade: Option<screen_fade::ScreenFadeDraw>) {
        self.pending_fade = fade;
    }

    pub fn set_entity_scene(&mut self, scene: Option<SceneFrame>) {
        self.entity_scene = scene;
    }

    /// Reclaims the previously installed [`SceneFrame`] after rendering so callers reusing
    /// [`FrameView`](crate::view::FrameView) buffers preserve its `Vec` capacities across frames.
    pub fn take_entity_scene(&mut self) -> Option<SceneFrame> {
        self.entity_scene.take()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_frame(
        &mut self,
        camera: &Camera,
        settings: &RenderSettings<'_>,
        scene: &SceneDynamicData<'_>,
        egui_textures: egui::TexturesDelta,
        egui_jobs: &[egui::ClippedPrimitive],
        pixels_per_point: f32,
        screenshot_path: Option<&Path>,
    ) -> Option<BspRenderStats> {
        #[cfg(feature = "rtx")]
        {
            let kind = match (self.bsp.has_map(), self.live.is_ready()) {
                (false, _) => "menu",
                (_, false) => "normal",
                _ => "traced",
            };
            self.live.frames.tick(kind);
        }
        if scene.inset.is_some() {
            self.settle();
        } else {
            self.settle_queue();
        }
        for id in self.egui_textures_to_free.drain(..) {
            self.egui_renderer.free_texture(&id);
        }
        self.last_inset_stats = None;
        if let Some(req) = &scene.inset
            && self.ensure_inset_target(req.width, req.height).is_some()
        {
            // The inset is a complete world render of its own (own encoder and submit) so that
            // the per-frame GPU uniforms written for its camera cannot leak into the main view.
            let inset_scene = SceneDynamicData {
                vfs: scene.vfs,
                viewmodel: None,
                beams: scene.beams,
                points: scene.points,
                decals: &[],
                decals_reset: false,
                custom_decals: scene.custom_decals,
                lightstyles: scene.lightstyles,
                lights: scene.lights,
                elights: scene.elights,
                flashes: scene.flashes,
                glows: scene.glows,
                hidden_glows: scene.hidden_glows,
                inset: None,
            };
            if self
                .render_frame_impl(
                    &req.camera,
                    settings,
                    &inset_scene,
                    egui::TexturesDelta::default(),
                    &[],
                    pixels_per_point,
                    None,
                    true,
                )
                .is_some()
            {
                self.inset_frames += 1;
                self.last_inset_stats = Some(self.last_frame_stats_inset);
            }
        }
        gamma::publish_display_gamma(gamma::GoldSrcGammaConfig {
            gamma: settings.gamma,
            brightness: settings.brightness,
            texgamma: settings.texgamma,
            lightgamma: settings.lightgamma,
        });
        let gamma_key = gamma::display_gamma_key();
        if let Some((_, key)) = &mut self.sky_textures
            && *key != gamma_key
        {
            *key = gamma_key;
            self.upload_sky();
        }
        self.render_frame_impl(
            camera,
            settings,
            scene,
            egui_textures,
            egui_jobs,
            pixels_per_point,
            screenshot_path,
            false,
        )
    }

    /// What the pictures showed since the last call, the spectator's small one before the large one.
    /// Empty without `r_speeds`.
    pub fn take_speeds(&mut self) -> Vec<speeds::PictureCounts> {
        std::mem::take(&mut self.speeds)
    }

    fn count_faces(
        &mut self,
        eye: Vec3,
        view_proj: Mat4,
        settings: &RenderSettings<'_>,
        lists: &Option<DrawLists>,
    ) -> usize {
        let Some(map) = &self.loaded_map else {
            return 0;
        };
        let counter = (self.face_counter).get_or_insert_with(|| speeds::FaceCounter::new(map));
        let brushes = lists
            .iter()
            .flat_map(|l| l.solid_brush.iter().chain(&l.trans_brush));
        counter.count(eye, view_proj, settings.scene.r_novis, brushes)
    }

    /// The lines of `gl_wireframe` around the visible faces of the world and the brush entities.
    fn push_wireframe(
        &mut self,
        lines: &mut Vec<shapes::ShapeVertex>,
        eye: Vec3,
        settings: &RenderSettings<'_>,
        lists: &Option<DrawLists>,
    ) {
        if self.outlines.is_empty()
            && let Some(map) = &self.loaded_map
        {
            let models = 0..map.models.len();
            self.outlines = models.map(|m| map.face_outlines(m)).collect();
        }
        let waves = |height| shapes::Waves {
            height,
            time: settings.time_sec,
            eye_z: eye.z,
        };
        if let Some(world) = self.outlines.first() {
            let seen = self.bsp.visible_world_faces(settings.culls_world());
            let faces = world
                .iter()
                .filter(|f| seen.is_none_or(|s| s.get(f.face_index) == Some(&true)));
            let waves = waves(settings.wave_height);
            let color = |f: &_| self.bsp.outline_color(f, settings.time_sec);
            shapes::push_outlines(lines, faces, Mat4::IDENTITY, eye, waves, color);
        }
        for draw in lists
            .iter()
            .flat_map(|l| l.solid_brush.iter().chain(&l.trans_brush))
        {
            if let Some(faces) = self.outlines.get(draw.submodel as usize) {
                let waves = waves(draw.wave);
                // Only faces with a light map keep the texture on while the lines are drawn.
                let lit = matches!(draw.mode, EntRenderMode::Normal | EntRenderMode::TransAlpha);
                let color = |f: &cs_assets::bsp::FaceOutline| {
                    if lit || f.water {
                        self.bsp.outline_color(f, settings.time_sec)
                    } else {
                        [1.0; 3]
                    }
                };
                shapes::push_outlines(lines, faces.iter(), draw.matrix, eye, waves, color);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_frame_impl(
        &mut self,
        camera: &Camera,
        settings: &RenderSettings<'_>,
        scene: &SceneDynamicData<'_>,
        mut egui_textures: egui::TexturesDelta,
        egui_jobs: &[egui::ClippedPrimitive],
        pixels_per_point: f32,
        screenshot_path: Option<&Path>,
        inset_pass: bool,
    ) -> Option<BspRenderStats> {
        if inset_pass && settings.scene.r_norefresh {
            return None;
        }
        if settings.scene.r_drawentities == 0.0
            && let Some(frame) = &mut self.entity_scene
        {
            frame.clear();
        }
        let studio_shapes = StudioShapes::of(settings.scene.r_drawentities);
        let draws_world = self.bsp.has_map() && !settings.scene.r_norefresh;
        for (id, deltas) in egui_textures.set.drain() {
            for delta in &deltas {
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, id, delta);
            }
        }
        self.egui_textures_to_free
            .extend(egui_textures.free.drain());

        let on_screen = !inset_pass && self.surface.is_some();
        // A copied frame asks for the picture of the surface when it is drawn: that waits for the
        // last frame to go out.
        let copied = self.config.usage.contains(wgpu::TextureUsages::COPY_DST);
        let mut output = None;
        if on_screen && !copied {
            output = self.acquire();
            output.as_ref()?;
        }
        let counts = settings.scene.r_speeds && draws_world;
        let begun = (counts && cfg!(not(target_arch = "wasm32"))).then(std::time::Instant::now);
        let capture_tex = if !on_screen {
            None
        } else if copied {
            let (w, h) = (self.config.width.max(1), self.config.height.max(1));
            let stale = self
                .present_tex
                .as_ref()
                .is_none_or(|(t, _)| t.width() != w || t.height() != h);
            if stale {
                let tex = create_offscreen_color(&self.device, self.config.format, w, h);
                let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                self.present_tex = Some((tex, view));
                self.picture_kept = false;
            }
            self.present_tex.as_ref().map(|(tex, _)| tex.clone())
        } else if cfg!(not(target_arch = "wasm32")) {
            screenshot_path.map(|_| {
                create_offscreen_color(
                    &self.device,
                    self.config.format,
                    self.config.width.max(1),
                    self.config.height.max(1),
                )
            })
        } else {
            None
        };
        // The texture that still holds the last frame.
        let picture = if inset_pass {
            None
        } else if on_screen {
            capture_tex.as_ref().filter(|_| copied)
        } else {
            self.offscreen_tex.as_ref()
        }
        .cloned();

        let view = if inset_pass {
            self.inset.as_ref()?.color_view.clone()
        } else if let Some((_, view)) = self.present_tex.as_ref().filter(|_| on_screen && copied) {
            view.clone()
        } else if let Some(ref tex) = capture_tex {
            tex.create_view(&wgpu::TextureViewDescriptor::default())
        } else if let Some(ref out) = output {
            out.texture
                .create_view(&wgpu::TextureViewDescriptor::default())
        } else {
            let offscreen = self.offscreen_tex.as_ref()?;
            offscreen.create_view(&wgpu::TextureViewDescriptor::default())
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cs16_frame_encoder"),
            });

        let screen_desc = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        let mut commands = if inset_pass {
            Vec::new()
        } else {
            self.egui_renderer.update_buffers(
                &self.device,
                &self.queue,
                &mut encoder,
                egui_jobs,
                &screen_desc,
            )
        };

        #[cfg(feature = "fsr")]
        let use_fsr = !inset_pass && self.fsr_config.enabled && !settings.scene.r_norefresh;
        #[cfg(not(feature = "fsr"))]
        let use_fsr = false;
        #[cfg(feature = "rtx")]
        let want_rtx = self.rtx_config.is_enabled() && self.rtx.is_supported() && draws_world;
        #[cfg(not(feature = "rtx"))]
        let want_rtx = false;
        #[cfg(feature = "rtx")]
        let use_rtx = if inset_pass {
            false
        } else if want_rtx {
            self.ensure_rtx_bvh_built(scene.vfs)
        } else {
            self.rtx.release_screen_targets();
            false
        };
        #[cfg(not(feature = "rtx"))]
        let use_rtx = false;
        #[cfg(feature = "rtx")]
        let want_live = self.live.is_on()
            && self.max_samples == traced::live::SAMPLES
            && !use_rtx
            && draws_world
            && settings.overview.is_none();
        #[cfg(feature = "rtx")]
        let use_live =
            want_live && !inset_pass && self.prepare_traced_light(scene.vfs, scene.lightstyles);
        #[cfg(not(feature = "rtx"))]
        let (want_live, use_live) = (false, false);

        // When `r_rtx` is active, resolve 3D world to single-sampled color+depth for BVH depth reads;
        // when `r_rtx == 0`, honor `gl_msaa` identically to vanilla GoldSrc.
        // The inset must not flip the sample count the main pass (maybe `r_rtx`, single sampled) uses.
        // The traced light always works with all samples.
        let effective_msaa = if use_rtx || (inset_pass && want_rtx) {
            1
        } else if settings.msaa_samples >= 4 || want_live {
            self.max_samples
        } else {
            1
        };
        self.ensure_msaa_targets(effective_msaa);
        if inset_pass {
            let (iw, ih) = self.inset.as_ref().map_or((1, 1), |t| t.size);
            self.ensure_inset_target(iw, ih);
        }

        #[cfg(feature = "fsr")]
        let (render_w, render_h) = if inset_pass {
            self.inset.as_ref().map_or((1, 1), |t| t.size)
        } else if use_fsr {
            self.fsr.ensure_targets(
                &self.device,
                self.config.width,
                self.config.height,
                self.fsr_config.quality,
                effective_msaa,
            )
        } else {
            self.fsr.release_targets();
            (self.config.width.max(1), self.config.height.max(1))
        };
        #[cfg(not(feature = "fsr"))]
        let (render_w, render_h) = if inset_pass {
            self.inset.as_ref().map_or((1, 1), |t| t.size)
        } else {
            let _ = use_fsr;
            (self.config.width.max(1), self.config.height.max(1))
        };
        if !inset_pass {
            self.last_render_dimensions = (render_w, render_h);
        }

        #[cfg(feature = "rtx")]
        if use_rtx {
            self.rtx
                .ensure_screen_targets(&self.device, render_w, render_h);
        }

        #[cfg(feature = "rtx")]
        let live_targets = if use_live {
            self.live.targets(&self.device, (render_w, render_h))
        } else {
            None
        };

        let (vx, vy, vw, vh) = if inset_pass || use_live {
            (0.0, 0.0, render_w as f32, render_h as f32)
        } else {
            compute_viewport(render_w as f32, render_h as f32, settings.aspect_mode)
        };

        // The bars beside a picture of another shape, the upscaler and the ray tracer have targets
        // or pixels of their own that nothing fills again.
        let whole = (vx, vy, vw, vh) == (0.0, 0.0, render_w as f32, render_h as f32);
        let nothing_apart =
            whole && !use_fsr && !use_rtx && !use_live || settings.scene.r_norefresh;
        let kept = picture
            .as_ref()
            .filter(|_| self.picture_kept && self.bsp.has_map() && nothing_apart)
            .filter(|_| settings.overview.is_none() || settings.scene.r_norefresh);
        let restore = kept.filter(|_| self.msaa_color_view.is_some());
        if let Some(picture) = restore {
            self.last_picture
                .prepare(&self.device, picture, self.msaa_samples);
        }
        let world_load = if kept.is_some() && restore.is_none() {
            wgpu::LoadOp::Load
        } else {
            wgpu::LoadOp::Clear(if settings.overview.is_some() {
                wgpu::Color::GREEN
            } else {
                wgpu::Color::BLACK
            })
        };

        // Reset per-frame upload counters before preparing this frame.
        let _ = self.bsp.take_upload_bytes();
        let _ = self.decals.take_upload_bytes();
        let _ = self.mdl_view.take_upload_bytes();
        let _ = self.mdl_scene.take_upload_bytes();
        let _ = self.sprites.take_upload_bytes();
        let _ = self.fx.take_upload_bytes();

        let mut prepared_viewmodel = None;
        self.scratch_solid_brushes.clear();
        self.scratch_trans_brushes.clear();
        let mut prepared_scene_studio = None;
        let mut prepared_sprites = None;

        let pass = if inset_pass {
            FramePass::Inset
        } else {
            FramePass::Picture
        };
        // The axes of the picture, turned with a rolled view (`vright` and `vup`).
        let camera_view = ViewBasis::from_angles(
            camera.position,
            Vec3::new(camera.pitch_deg, camera.yaw_deg, camera.roll_deg),
        );
        let (cam_right, cam_up) = (camera_view.right, camera_view.up);
        // The inset is a picture of its own: sprites face its eye and are sorted from there.
        let scene_view = match &self.entity_scene {
            Some(frame) if !inset_pass => frame.view,
            _ => camera_view,
        };
        let mut draw_lists: Option<DrawLists> = self
            .entity_scene
            .as_ref()
            .map(|frame| build_pass_draw_lists(frame, &self.models, &scene_view, pass));
        self.bsp.set_skip_submodels(draw_lists.is_some());

        let filter_mode = settings.texture_mode;
        let aniso = settings.anisotropy.clamp(1, 16);
        let blend_light = self.sample_blend.is_some() && !settings.fullscreen && !use_live;
        self.bsp
            .set_texture_filter(&self.device, filter_mode, aniso);
        self.skybox.set_texture_filter(&self.device, filter_mode);
        self.decals
            .set_texture_filter(&self.device, filter_mode, aniso);
        self.mdl_view
            .set_texture_filter(&self.device, filter_mode, aniso);
        self.mdl_scene
            .set_texture_filter(&self.device, filter_mode, aniso);
        self.sprites
            .set_texture_filter(&self.device, filter_mode, aniso);
        self.fx.set_texture_filter(&self.device, filter_mode, aniso);

        let world_proj = camera.proj_matrix_ex_yfov(
            vw,
            vh,
            settings.fov_deg,
            settings.aspect_mode,
            settings.gl_widescreen_yfov,
            crate::world_range::Z_NEAR,
            self.z_far,
        );
        let world_proj = settings.overview.unwrap_or(world_proj);
        let world_view_proj = world_proj * camera.view_matrix();
        let default_sprays = HashMap::new();
        let custom_sprays = scene.custom_decals.unwrap_or(&default_sprays);

        let gamma_cfg = GoldSrcGammaConfig {
            gamma: settings.gamma,
            brightness: settings.brightness,
            texgamma: settings.texgamma,
            lightgamma: settings.lightgamma,
        }
        .validated();
        let tex_cfg = TextureUploadConfig::default();
        // Every frame, not only when a model is drawn: the models loaded with the map would get their
        // textures again, all in one frame, when the first one comes into the world (a shell).
        for mdl in [&mut self.mdl_view, &mut self.mdl_scene] {
            mdl.sync_gamma_and_tex_cfg(&self.device, &self.queue, gamma_cfg, tex_cfg);
        }
        if let Some(vfs) = scene.vfs {
            self.sprites
                .sync_gamma(&self.device, &self.queue, vfs, gamma_cfg);
        }
        let (bsp_dlight_buf, bsp_dlight_count) = lights_to_bsp_dlights(&scene.lights);
        let bsp_dlights = &bsp_dlight_buf[..bsp_dlight_count];

        // Fog would lie under the light of the rays.
        let fog_of = |fog: fog::HeldFog| {
            (!use_live)
                .then(|| fog.resolve(|| self.bsp.water_fog()))
                .flatten()
        };
        let scene_fog = fog_of(settings.fog.scene);
        let gun_fog = fog_of(settings.fog.gun);
        #[cfg(feature = "rtx")]
        for mdl in [&mut self.mdl_view, &mut self.mdl_scene] {
            mdl.set_traced(use_live);
        }

        let light_at = |pos: Vec3| {
            self.loaded_map.as_ref().map_or(
                EntityLight {
                    color: Vec3::ONE,
                    dir: Vec3::NEG_Z,
                },
                |m| {
                    let (rects, sun) = (&self.face_rects, (self.sky_vec, self.sky_color));
                    m.entity_light(rects, pos, false, sun.0, sun.1, scene.lightstyles)
                },
            )
        };

        let mut shapes = std::mem::take(&mut self.shape_lists);
        shapes.clear();
        self.mdl_view.set_shapes(studio_shapes);
        self.mdl_scene.set_shapes(studio_shapes);
        let mut gun_view_proj = world_view_proj;
        if draws_world {
            if let Some(lists) = &draw_lists {
                self.bsp
                    .place_brush_models(lists.solid_brush.iter().chain(&lists.trans_brush));
            }
            self.bsp.sync_gamma_and_lighting(
                &self.device,
                &self.queue,
                scene.lightstyles,
                gamma_cfg,
                settings.gl_overbright,
                tex_cfg,
                bsp_dlights,
                settings.scene.r_dynamic,
            );
            self.bsp.prepare_world_pvs(
                &self.device,
                &self.queue,
                camera.position,
                settings.culls_world(),
            );
            let view_mat = camera.view_matrix();
            let view_proj = world_view_proj;

            self.decals.sync_gamma(gamma_cfg, tex_cfg);
            if scene.decals_reset {
                self.decals.clear_round();
            }
            let brushes = self
                .entity_scene
                .as_ref()
                .map(|s| (s.entities.as_slice(), &self.models));
            if let (Some(vfs), Some(map)) = (scene.vfs, &self.loaded_map)
                && !scene.decals.is_empty()
            {
                self.decals.spawn_decals(
                    &self.device,
                    &self.queue,
                    vfs,
                    map,
                    scene.decals,
                    settings.r_decals,
                    custom_sprays,
                    brushes,
                );
            }
            let mut vm_muzzle_atts: Option<[Vec3; 4]> = None;
            #[cfg(feature = "rtx")]
            {
                self.flashes.clear();
                self.flashes.extend_from_slice(scene.flashes);
            }
            let gun = (scene.viewmodel.as_ref()).filter(|_| settings.scene.r_drawentities != 0.0);
            if let (Some(vfs), Some(vm)) = (scene.vfs, gun) {
                let vm_proj = camera.viewmodel_proj_matrix_yfov(
                    vw,
                    vh,
                    settings.viewmodel_fov,
                    settings.aspect_mode,
                    settings.gl_widescreen_yfov,
                    self.z_far,
                );
                let vm_vp = settings.overview.unwrap_or(vm_proj) * view_mat;
                gun_view_proj = vm_vp;
                // The gun has no light of its own rule: it is lit where it stands.
                let vm_light = light_at(vm.transform.w_axis.truncate());
                let vm_inst = StudioInstance {
                    model_path: vm.model_path,
                    transform: vm.transform,
                    sequence: vm.sequence,
                    frame: vm.frame,
                    animtime: vm.animtime,
                    framerate: vm.framerate,
                    now: vm.now,
                    body: vm.body,
                    skin: vm.skin,
                    controllers: vm.controllers,
                    mouth: vm.mouth,
                    blending: vm.blending,
                    gait: vm.gait,
                    prev_sequence: vm.prev_sequence,
                    prev_seq_blending: vm.prev_seq_blending,
                    light_rgb: vm_light.color,
                    light_dir: vm_light.dir,
                    rendermode: vm.rendermode,
                    renderfx: vm.renderfx,
                    rendercolor: vm.rendercolor,
                    renderamt: vm.renderamt,
                    blend: vm.blend,
                    flip_winding: vm.flip_winding,
                    attached_model: vm.attached_model,
                    xray_color: None,
                    entity_index: vm.entity_index,
                };
                let vm_params = MdlPassParams {
                    view_proj: vm_vp,
                    camera_pos: camera.position,
                    cam_right,
                    cam_up,
                    gamma: settings.gamma,
                    texgamma: settings.texgamma,
                    lightgamma: settings.lightgamma,
                    brightness: settings.brightness,
                    direct: settings.direct,
                    gl_picmip: settings.gl_picmip,
                    gl_max_size: settings.gl_max_size,
                    gl_round_down: settings.gl_round_down,
                    software_mode: settings.software_mode,
                    fog: gun_fog,
                    lights: scene.lights,
                    glow_shell_freq: self.glow_shell_freq,
                };
                self.mdl_view.set_elights(scene.elights);
                prepared_viewmodel = Some(self.mdl_view.prepare_studio(
                    &self.device,
                    &self.queue,
                    vfs,
                    std::slice::from_ref(&vm_inst),
                    &vm_params,
                ));
                self.mdl_view.take_boxes(&mut shapes.gun_boxes);
                vm_muzzle_atts = self.query_viewmodel_attachments(&vm_inst);
                #[cfg(feature = "rtx")]
                for f in self.flashes.iter_mut().filter(|f| f.gun.0 == 0) {
                    f.at = self.mdl_view.barrel_end(&vm_inst, f.gun.1).unwrap_or(f.at);
                }
            }

            self.bsp.note_world_water(camera.position, world_view_proj);
            if let (Some(lists), Some(_)) = (&draw_lists, &self.entity_scene) {
                self.bsp.prepare_entities_split_into(
                    &self.device,
                    &self.queue,
                    &lists.solid_brush,
                    &lists.trans_brush,
                    settings.time_sec,
                    world_view_proj,
                    &mut self.scratch_solid_brushes,
                    &mut self.scratch_trans_brushes,
                );
            }
            let drawn_brushes = draw_lists.iter().flat_map(|lists| {
                let of_slot = |p: &PreparedBrushEntity| {
                    let at = p.slot as usize - 1;
                    let trans = at.checked_sub(lists.solid_brush.len());
                    trans.map_or_else(|| lists.solid_brush.get(at), |at| lists.trans_brush.get(at))
                };
                self.scratch_solid_brushes
                    .iter()
                    .chain(&self.scratch_trans_brushes)
                    .filter_map(of_slot)
            });
            self.decals.prepare(
                &self.device,
                &self.queue,
                view_proj,
                camera.position,
                settings.gl_overbright,
                settings.software_mode,
                scene_fog,
                self.bsp.visible_world_faces(settings.culls_world()),
                drawn_brushes,
            );

            if let (Some(lists), Some(frame), Some(vfs)) =
                (&mut draw_lists, &self.entity_scene, scene.vfs)
            {
                let to_instance = |d: &StudioDraw| -> Option<(u16, StudioInstance<'_>)> {
                    let entry = self.models.get(d.model)?;
                    (entry.kind == ModelKind::Studio).then(|| {
                        let light = light_at(d.origin);
                        (
                            d.entity_index,
                            StudioInstance {
                                model_path: entry.name.as_str(),
                                transform: d.matrix,
                                sequence: d.sequence,
                                frame: d.frame,
                                animtime: d.animtime,
                                framerate: d.framerate,
                                now: frame.time,
                                body: d.body,
                                skin: d.skin,
                                controllers: d.controllers,
                                mouth: d.mouth,
                                blending: d.blending,
                                gait: d.gait,
                                prev_sequence: d.prev_sequence,
                                prev_seq_blending: d.prev_seq_blending,
                                light_rgb: light.color,
                                light_dir: light.dir,
                                rendermode: d.mode,
                                renderfx: d.renderfx,
                                rendercolor: d.rendercolor,
                                renderamt: d.renderamt,
                                blend: d.blend,
                                flip_winding: self.right_handed_player == Some(d.entity_index),
                                attached_model: d
                                    .attached
                                    .and_then(|h| self.models.get(h))
                                    .map(|e| e.name.as_str()),
                                xray_color: d.xray_color,
                                // Temp entities have index 0 in the original.
                                entity_index: if d.entity_index < crate::view::FIRST_TEMPENT {
                                    d.entity_index
                                } else {
                                    0
                                },
                            },
                        )
                    })
                };
                // `DrawLists::trans` counts on one instance per entry.
                let mut studio_entity_ids: Vec<u16> = Vec::with_capacity(lists.studio.len());
                let mut studio: Vec<StudioInstance<'_>> = Vec::with_capacity(lists.studio.len());
                for d in &lists.studio {
                    if let Some((eid, inst)) = to_instance(d) {
                        studio_entity_ids.push(eid);
                        studio.push(inst);
                    }
                }
                let scene_params = MdlPassParams {
                    view_proj,
                    camera_pos: camera.position,
                    cam_right,
                    cam_up,
                    gamma: settings.gamma,
                    texgamma: settings.texgamma,
                    lightgamma: settings.lightgamma,
                    brightness: settings.brightness,
                    direct: settings.direct,
                    gl_picmip: settings.gl_picmip,
                    gl_max_size: settings.gl_max_size,
                    gl_round_down: settings.gl_round_down,
                    software_mode: settings.software_mode,
                    fog: scene_fog,
                    lights: scene.lights,
                    glow_shell_freq: self.glow_shell_freq,
                };
                if !studio.is_empty() {
                    self.mdl_scene.set_elights(scene.elights);
                    prepared_scene_studio = Some(self.mdl_scene.prepare_studio(
                        &self.device,
                        &self.queue,
                        vfs,
                        &studio,
                        &scene_params,
                    ));
                    self.mdl_scene.take_boxes(&mut shapes.boxes);
                }
                self.mdl_scene.prepare_shadows(
                    &self.device,
                    &self.queue,
                    &frame.shadows,
                    pass,
                    &scene_params,
                );

                #[cfg(feature = "rtx")]
                for f in self.flashes.iter_mut().filter(|f| f.gun.0 != 0) {
                    let drawn = studio_entity_ids.iter().position(|id| *id == f.gun.0);
                    f.at = drawn
                        .and_then(|i| self.mdl_scene.barrel_end(&studio[i], f.gun.1))
                        .unwrap_or(f.at);
                }

                // Snap muzzleflash sprites (`5001..5031` viewmodel & 3P `EF_MUZZLEFLASH`) to
                // exact posed studio attachment barrel tips via `query_*_attachments`.
                for spr in &mut lists.sprites {
                    let Some((src_ent, att_idx)) = spr.attachment_anchor else {
                        continue;
                    };
                    let idx = usize::from(att_idx).min(3);
                    let pos = if src_ent == 0 {
                        vm_muzzle_atts.map(|atts| atts[idx])
                    } else {
                        studio_entity_ids
                            .iter()
                            .position(|&eid| eid == src_ent)
                            .and_then(|pos| studio.get(pos))
                            .and_then(|inst| self.mdl_scene.query_instance_attachments(inst))
                            .map(|atts| atts[idx])
                    };
                    if let Some(p) = pos
                        && p.is_finite()
                    {
                        spr.origin = p;
                    }
                }

                if !lists.sprites.is_empty() {
                    let spr_params = SpritePassParams {
                        view_proj,
                        gamma: settings.gamma,
                        texgamma: settings.texgamma,
                        brightness: settings.brightness,
                        software_mode: settings.software_mode,
                        fog: settings.fog.blended,
                        time_sec: settings.time_sec,
                    };
                    prepared_sprites = Some(self.sprites.prepare_from_registry(
                        &self.device,
                        &self.queue,
                        vfs,
                        &lists.sprites,
                        &self.models,
                        &scene_view,
                        &spr_params,
                    ));
                }
            }

            #[cfg(feature = "rtx")]
            {
                self.sprites.fires.clear();
                self.beam_glows.clear();
                if use_live && let (Some(vfs), Some(frame)) = (scene.vfs, &self.entity_scene) {
                    let all = frame.entities.iter().chain(scene.hidden_glows);
                    let (device, queue, models) = (&self.device, &self.queue, &self.models);
                    self.sprites
                        .find_fires(device, queue, vfs, all, models, frame);
                }
            }
            let fx_params = FxDrawParams {
                view_proj,
                cam_pos: camera.position,
                cam_right,
                cam_up,
                gamma: settings.gamma,
                texgamma: settings.texgamma,
                brightness: settings.brightness,
                software_mode: settings.software_mode,
                fog: settings.fog.blended,
            };
            self.fx.prepare(
                &self.device,
                &self.queue,
                scene.vfs,
                &self.models,
                &fx_params,
                scene.beams,
                scene.points,
                pass,
            );
            #[cfg(feature = "rtx")]
            if use_live && let Some(vfs) = scene.vfs {
                let (device, queue) = (&self.device, &self.queue);
                self.fx.find_glows(
                    (device, queue, vfs, &self.models),
                    &fx_params,
                    scene.beams,
                    &mut self.beam_glows,
                );
            }

            if settings.scene.gl_wireframe != 0.0 {
                self.push_wireframe(&mut shapes.lines, camera.position, settings, &draw_lists);
            }
            shapes.on_top = settings.scene.gl_wireframe == 2.0;
            shapes.added = studio_shapes == StudioShapes::HitBoxesOver;
        }
        self.shapes.prepare(
            &self.device,
            &shapes,
            self.msaa_samples,
            world_view_proj,
            gun_view_proj,
        );
        self.shape_lists = shapes;

        // 2. Main 3D world pass: BSP + Decals + Solid MDLs + Skybox + FX + Translucent Brushes/MDLs/Sprites
        let mut stats = BspRenderStats {
            draw_calls: 0,
            triangles: 0,
        };
        let mut frame_stats = RenderFrameStats::default();
        let mut sky_upload_bytes = 0u64;
        let world_sky_view_proj = world_proj * camera.sky_view_matrix();
        let sky_sides = self
            .sky_bounds
            .as_mut()
            .map_or([sky_bounds::SideBounds::EMPTY; 6], |b| {
                b.visible_sides(camera.position, world_view_proj)
            });

        {
            let (world_color_view, world_resolve, world_depth_view) = {
                #[allow(unused_mut)]
                let mut picked = None;
                if inset_pass && let Some(t) = &self.inset {
                    picked = Some(match &t.msaa_view {
                        Some(msaa) => (msaa, Some(&view), &t.depth_view),
                        None => (&view, None, &t.depth_view),
                    });
                }
                #[cfg(feature = "rtx")]
                if picked.is_none()
                    && use_rtx
                    && let Some((rtx_col, rtx_dep)) = self.rtx.scene_input_views()
                {
                    picked = Some((rtx_col, None, rtx_dep));
                }
                #[cfg(feature = "rtx")]
                if let Some((color, depth)) = &live_targets {
                    picked = Some((color, None, depth));
                }
                #[cfg(feature = "fsr")]
                if picked.is_none()
                    && use_fsr
                    && let Some((fsr_col, fsr_msaa, fsr_dep)) = self.fsr.scene_views()
                {
                    picked = Some(match fsr_msaa {
                        Some(msaa) => (msaa, Some(fsr_col), fsr_dep),
                        None => (fsr_col, None, fsr_dep),
                    });
                }
                picked.unwrap_or(match &self.msaa_color_view {
                    Some(msaa) => (msaa, Some(&view), &self.depth_view),
                    None => (&view, None, &self.depth_view),
                })
            };

            #[cfg(feature = "rtx")]
            let lit = self.live.lit();
            #[cfg(feature = "rtx")]
            let world_lit_view = lit.as_ref().unwrap_or(world_color_view);
            let target = (world_color_view, world_depth_view);
            let resolve = world_resolve.filter(|_| !blend_light);
            // A pass cannot read the picture it resolves into.
            let apart = restore.is_some() && resolve.is_some();
            if apart {
                let mut pass = begin_world(&mut encoder, target, None, world_load);
                self.last_picture.draw(&mut pass);
            }
            let load = if apart {
                wgpu::LoadOp::Load
            } else {
                world_load
            };
            let mut pass = begin_world(&mut encoder, target, resolve, load);
            if restore.is_some() && !apart {
                self.last_picture.draw(&mut pass);
            }
            if draws_world {
                pass.set_viewport(vx, vy, vw, vh, 0.0, 1.0);
                pass.set_scissor_rect(vx as u32, vy as u32, vw as u32, vh as u32);

                #[allow(unused_mut)]
                let mut bsp_params = BspDrawParams {
                    view_proj: world_view_proj,
                    camera_pos: camera.position,
                    gamma: settings.gamma,
                    texgamma: settings.texgamma,
                    lightgamma: settings.lightgamma,
                    brightness: settings.brightness,
                    gl_overbright: settings.gl_overbright,
                    gl_picmip: settings.gl_picmip,
                    gl_max_size: settings.gl_max_size,
                    gl_round_down: settings.gl_round_down,
                    software_mode: settings.software_mode,
                    time_sec: settings.time_sec,
                    debug_mode: settings.debug_mode,
                    // `settings.wave_height` is final: the caller already folded in `gl_wateramp`
                    // (kept in step with `movevars.wateramp`) and, offline, the map's `WaveHeight`.
                    wave_height: settings.wave_height,
                    fog: scene_fog,
                    map_fog: settings.fog.blended,
                    r_vis: settings.culls_world(),
                    lights: scene.lights,
                };
                if use_live {
                    bsp_params.debug_mode = UNLIT;
                }
                for step in SCENE_PASS_ORDER {
                    // The rays light what is solid. The rest comes on top of the finished picture.
                    #[cfg(feature = "rtx")]
                    if use_live && step == ScenePass::WorldTranslucent {
                        drop(pass);
                        if let Some(gun) = &prepared_viewmodel {
                            let target = (world_color_view, world_depth_view);
                            let mut pass = over_world(&mut encoder, target);
                            pass.set_viewport(vx, vy, vw, vh, 0.0, VIEWMODEL_DEPTH);
                            frame_stats.mdl_draw_calls +=
                                self.mdl_view.draw_counted(&mut pass, gun);
                        }
                        // What is written for the solid world must not be overwritten before use.
                        let next = self.device.create_command_encoder(&Default::default());
                        let solid = std::mem::replace(&mut encoder, next);
                        self.queue.submit([solid.finish()]);
                        let light_view = traced::live::View {
                            view_proj: world_view_proj,
                            gun_view_proj,
                            gun_depth: VIEWMODEL_DEPTH,
                            eye: camera.position,
                            sky_box: skybox::box_scale(self.z_far),
                            time: settings.time_sec,
                            lights: &scene.lights,
                            fires: &self.sprites.fires,
                            flashes: &self.flashes,
                            glows: [scene.glows, &self.beam_glows],
                            styles: scene.lightstyles,
                            boxes: self.mdl_scene.traced_boxes(),
                            brushes: draw_lists
                                .as_ref()
                                .map(|l| [&l.solid_brush[..], &l.trans_brush[..]]),
                            map: self.loaded_map.as_ref(),
                        };
                        self.live.draw(&self.queue, &mut encoder, &light_view);
                        bsp_params.debug_mode = settings.debug_mode;
                        pass = over_world(&mut encoder, (world_lit_view, world_depth_view));
                        pass.set_viewport(vx, vy, vw, vh, 0.0, 1.0);
                    }
                    match step {
                        ScenePass::WorldTranslucent if use_live => {}
                        ScenePass::Skybox | ScenePass::WorldDecals
                            if settings.overview.is_some() => {}
                        ScenePass::Skybox => {
                            let (sky_calls, sky_bytes) = self.skybox.draw_counted(
                                &self.queue,
                                &mut pass,
                                &skybox::SkyView {
                                    view_proj: world_sky_view_proj,
                                    forward: camera.forward(),
                                    z_far: self.z_far,
                                    sides: &sky_sides,
                                    software_mode: settings.software_mode,
                                    fog: settings.fog.blended,
                                },
                            );
                            frame_stats.sky_draw_calls += sky_calls;
                            sky_upload_bytes += sky_bytes;
                        }
                        ScenePass::WorldOpaque => {
                            let s = self.bsp.draw_world(
                                &self.queue,
                                &mut pass,
                                &bsp_params,
                                &[],
                                WorldPassKind::Opaque,
                            );
                            stats.draw_calls += s.draw_calls;
                            stats.triangles += s.triangles;
                            frame_stats.bsp_draw_calls += s.draw_calls;
                            frame_stats.triangles += s.triangles;
                        }
                        ScenePass::WorldDecals => {
                            frame_stats.decal_draw_calls +=
                                self.decals.draw_world_counted(&mut pass);
                        }
                        ScenePass::SolidBrushEntities => {
                            frame_stats.bsp_draw_calls += self.bsp.draw_entities_counted(
                                &mut pass,
                                &self.scratch_solid_brushes,
                                settings.time_sec,
                            );
                            if use_live && let Some(lists) = &draw_lists {
                                // Lattices are solid too, though they are sorted with the glass.
                                for p in &self.scratch_trans_brushes {
                                    let at =
                                        (p.slot as usize).checked_sub(lists.solid_brush.len() + 1);
                                    if at.is_some_and(|at| is_lattice(&lists.trans_brush[at])) {
                                        frame_stats.bsp_draw_calls +=
                                            self.bsp.draw_entities_counted(
                                                &mut pass,
                                                std::slice::from_ref(p),
                                                settings.time_sec,
                                            );
                                    }
                                }
                            }
                            if settings.overview.is_none() {
                                frame_stats.decal_draw_calls +=
                                    self.decals.draw_solid_entities_counted(&mut pass);
                            }
                        }
                        ScenePass::OpaqueStudio => {
                            if !use_live {
                                frame_stats.mdl_draw_calls +=
                                    self.mdl_scene.draw_shadows_counted(&mut pass);
                            }
                            self.shapes.draw_boxes(&mut pass);
                            if let (Some(studio), Some(lists), false) = (
                                &prepared_scene_studio,
                                &draw_lists,
                                studio_shapes.replaces_model(),
                            ) {
                                frame_stats.mdl_draw_calls +=
                                    self.mdl_scene.draw_instances_counted(
                                        &mut pass,
                                        studio,
                                        0..lists.solid_studio_count(),
                                    );
                            }
                        }
                        ScenePass::WorldTranslucent => {
                            let s = self.bsp.draw_world(
                                &self.queue,
                                &mut pass,
                                &bsp_params,
                                &[],
                                WorldPassKind::Translucent,
                            );
                            stats.draw_calls += s.draw_calls;
                            stats.triangles += s.triangles;
                            frame_stats.bsp_draw_calls += s.draw_calls;
                            frame_stats.triangles += s.triangles;
                        }
                        ScenePass::Fx => {
                            frame_stats.fx_draw_calls += self.fx.draw_counted(&mut pass);
                            self.shapes.draw_lines(&mut pass);
                        }
                        ScenePass::TransEntities => {
                            let Some(lists) = &draw_lists else {
                                continue;
                            };
                            for run in &lists.trans {
                                match run {
                                    TransDraw::Brush(brushes) => {
                                        for i in brushes.clone() {
                                            #[cfg(feature = "rtx")]
                                            if use_live
                                                && (is_lattice(&lists.trans_brush[i])
                                                    || self.live.draws_pane(&lists.trans_brush[i]))
                                            {
                                                continue;
                                            }
                                            let slot = (lists.solid_brush.len() + i + 1) as u32;
                                            if let Ok(at) = self
                                                .scratch_trans_brushes
                                                .binary_search_by_key(&slot, |p| p.slot)
                                            {
                                                frame_stats.bsp_draw_calls +=
                                                    self.bsp.draw_entities_counted(
                                                        &mut pass,
                                                        &self.scratch_trans_brushes[at..=at],
                                                        settings.time_sec,
                                                    );
                                            }
                                            frame_stats.decal_draw_calls +=
                                                self.decals.draw_trans_entity_counted(
                                                    &mut pass,
                                                    lists.trans_brush[i].entity_index,
                                                );
                                        }
                                    }
                                    TransDraw::Studio(models) => {
                                        if let Some(studio) = &prepared_scene_studio
                                            && !studio_shapes.replaces_model()
                                        {
                                            frame_stats.mdl_draw_calls +=
                                                self.mdl_scene.draw_instances_counted(
                                                    &mut pass,
                                                    studio,
                                                    models.clone(),
                                                );
                                        }
                                    }
                                    TransDraw::Sprite(sprites) => {
                                        if let Some(prepared) = &prepared_sprites {
                                            frame_stats.sprite_draw_calls +=
                                                self.sprites.draw_range_counted(
                                                    &mut pass,
                                                    prepared,
                                                    sprites.clone(),
                                                );
                                        }
                                    }
                                }
                            }
                        }
                        ScenePass::XrayStudio => {
                            if let Some(ref studio) = prepared_scene_studio {
                                frame_stats.mdl_draw_calls +=
                                    self.mdl_scene.draw_xray_counted(&mut pass, studio);
                            }
                        }
                    }
                }
            }
            // The gun (hw.dll `0x10243150`). It keeps the world's depth, so what is less than about
            // five units from the eye covers it.
            if !use_rtx
                && !use_live
                && let Some(gun) = &prepared_viewmodel
            {
                pass.set_viewport(vx, vy, vw, vh, 0.0, VIEWMODEL_DEPTH);
                pass.set_scissor_rect(vx as u32, vy as u32, vw as u32, vh as u32);
                if !studio_shapes.replaces_model() {
                    frame_stats.mdl_draw_calls += self.mdl_view.draw_counted(&mut pass, gun);
                }
                self.shapes.draw_gun_boxes(&mut pass);
            }
        }

        #[cfg(feature = "rtx")]
        if use_live {
            #[cfg(feature = "fsr")]
            let to = match self.fsr.scene_views() {
                Some((color, ..)) if use_fsr => color,
                _ => &view,
            };
            #[cfg(not(feature = "fsr"))]
            let to = &view;
            self.live.finish(&mut encoder, to);
        }

        // 2b. Optional real-time GPU BVH ray-tracing & edge-stopping à-trous denoising pass (`r_rtx > 0`).
        // Runs BEFORE Viewmodel & HUD so world depth is intact and viewmodel/HUD remain 100% crisp.
        #[cfg(feature = "rtx")]
        if use_rtx {
            let mut hidden_models = [0u32; 4];
            if let (Some(lists), Some(map)) = (&draw_lists, &self.loaded_map) {
                let mut visible_mask = [0u32; 4];
                for d in lists.solid_brush.iter().chain(lists.trans_brush.iter()) {
                    let mid = d.submodel as usize;
                    if mid > 0 && mid < 128 {
                        visible_mask[mid >> 5] |= 1u32 << (mid & 31);
                    }
                }
                for batch in &map.batches {
                    let mid = batch.model_index;
                    if mid > 0 && mid < 128 {
                        let word = mid >> 5;
                        let bit = 1u32 << (mid & 31);
                        if (visible_mask[word] & bit) == 0 {
                            hidden_models[word] |= bit;
                        }
                    }
                }
            }
            #[cfg(feature = "fsr")]
            let rtx_dst_view = if use_fsr && let Some((fsr_col, _, _)) = self.fsr.scene_views() {
                fsr_col
            } else {
                &view
            };
            #[cfg(not(feature = "fsr"))]
            let rtx_dst_view = &view;
            let rtx_params = RtxFrameParams {
                inv_view_proj: world_view_proj.inverse(),
                camera_pos: camera.position,
                time_sec: settings.time_sec,
                sky_vec: self.sky_vec,
                sky_color: self.sky_color,
                gl_overbright: settings.gl_overbright,
                viewport: (vx, vy, vw, vh),
                lights: &scene.lights,
                hidden_models,
                config: self.rtx_config,
                z_far: self.z_far,
            };
            self.rtx
                .execute(&self.queue, &mut encoder, rtx_dst_view, &rtx_params);
        }

        // 3. Ray tracing has the world, its depth too, in buffers of its own and wrote the picture
        // after the world's pass: the gun comes on top of it.
        #[cfg(feature = "rtx")]
        if use_rtx && let Some(ref vm_pass_data) = prepared_viewmodel {
            let (vm_color_view, vm_resolve, vm_depth_view) = {
                #[allow(unused_mut)]
                let mut picked = None;
                #[cfg(feature = "fsr")]
                if use_fsr && let Some((fsr_col, fsr_msaa, fsr_dep)) = self.fsr.scene_views() {
                    picked = Some(match fsr_msaa {
                        Some(msaa) => (msaa, Some(fsr_col), fsr_dep),
                        None => (fsr_col, None, fsr_dep),
                    });
                }
                picked.unwrap_or(match &self.msaa_color_view {
                    Some(msaa) => (msaa, Some(&view), &self.depth_view),
                    None => (&view, None, &self.depth_view),
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cs16_viewmodel_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: vm_color_view,
                    depth_slice: None,
                    resolve_target: vm_resolve.filter(|_| !blend_light),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: vm_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_viewport(vx, vy, vw, vh, 0.0, VIEWMODEL_DEPTH);
            pass.set_scissor_rect(vx as u32, vy as u32, vw as u32, vh as u32);
            frame_stats.mdl_draw_calls += self.mdl_view.draw_counted(&mut pass, vm_pass_data);
        }

        // The samples are blended as the first thing of the HUD's pass where that draws into the
        // same picture.
        let mut blend_with_hud = false;
        if blend_light && let Some(blend) = &mut self.sample_blend {
            #[allow(unused_mut)]
            let mut picked = None;
            if inset_pass {
                picked = Some((
                    self.inset.as_ref().and_then(|t| t.msaa_view.as_ref()),
                    &view,
                ));
            }
            #[cfg(feature = "fsr")]
            if picked.is_none()
                && use_fsr
                && let Some((color, msaa, _)) = self.fsr.scene_views()
            {
                picked = Some((msaa, color));
            }
            if let (Some(frame), picture) = picked.unwrap_or((self.msaa_color_view.as_ref(), &view))
            {
                blend.prepare(&self.device, frame);
                blend_with_hud = !inset_pass && *picture == view;
                if !blend_with_hud {
                    blend.draw(&mut encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("cs16_sample_blend_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: picture,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    }));
                }
            }
        }

        // 3b. Optional AMD FidelityFX Super Resolution 1.0 (EASU + RCAS) upscale pass (`r_fsr 1`).
        // Upscales the scaled 3D scene directly onto the native swapchain target BEFORE the 2D HUD/VGUI2 pass
        // so all HUD sprites and hinted `skrifa` fonts remain razor-sharp at native `1.0x`.
        #[cfg(feature = "fsr")]
        if use_fsr {
            self.fsr
                .execute_upscale(&self.queue, &mut encoder, &view, self.fsr_config);
        }

        frame_stats.draw_calls = frame_stats.bsp_draw_calls
            + frame_stats.mdl_draw_calls
            + frame_stats.sprite_draw_calls
            + frame_stats.decal_draw_calls
            + frame_stats.fx_draw_calls
            + frame_stats.sky_draw_calls;
        frame_stats.bytes_uploaded = self.bsp.take_upload_bytes()
            + self.bsp.draw_upload_bytes()
            + self.decals.take_upload_bytes()
            + self.mdl_view.take_upload_bytes()
            + self.mdl_scene.take_upload_bytes()
            + self.sprites.take_upload_bytes()
            + self.fx.take_upload_bytes()
            + sky_upload_bytes;
        if inset_pass {
            self.last_frame_stats_inset = frame_stats;
        } else {
            self.last_frame_stats = frame_stats;
        }

        // 4. What lies flat on the picture: the samples of the world blended, the engine's ScreenFade
        // quad, then VGUI2, HUD and console (egui).
        if !inset_pass {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cs16_egui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if blend_with_hud {
                            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            if blend_with_hud && let Some(blend) = &self.sample_blend {
                blend.draw(&mut pass);
            }
            if let Some(fade) = self.pending_fade.filter(|_| !settings.scene.r_norefresh) {
                self.screen_fade.draw(&self.queue, &mut pass, fade);
            }
            let mut pass_static = pass.forget_lifetime();
            self.egui_renderer
                .render(&mut pass_static, egui_jobs, &screen_desc);
        }

        if !inset_pass {
            self.picture_kept = picture.is_some();
        }
        let mut finished = None;
        if on_screen && copied {
            let next = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cs16_show_encoder"),
                });
            let encoder = std::mem::replace(&mut encoder, next);
            finished = Some(self.finish(encoder));
            output = self.acquire();
            if output.is_none() {
                // Without a submit the memory of what was written to the queue would pile up.
                #[cfg(not(target_arch = "wasm32"))]
                let queue_free = self.presenter.as_mut().is_none_or(|p| p.end_begun());
                #[cfg(target_arch = "wasm32")]
                let queue_free = true;
                if queue_free {
                    commands.extend(finished.into_iter().flatten());
                    self.queue.submit(commands);
                }
                return None;
            }
        }

        // Copy the finished frame's raw bytes into the surface texture.
        if copied && let (Some(tex), Some(out)) = (capture_tex.as_ref(), output.as_ref()) {
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &out.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: self.config.width.max(1),
                    height: self.config.height.max(1),
                    depth_or_array_layers: 1,
                },
            );
        }

        // Optional GPU readback for `screenshot` / `--screenshot` (native only)
        #[cfg(not(target_arch = "wasm32"))]
        let readback_src = capture_tex.as_ref().or(self.offscreen_tex.as_ref());
        #[cfg(not(target_arch = "wasm32"))]
        let staging = if let (Some(tex), Some(_)) = (readback_src, screenshot_path) {
            let w = self.config.width.max(1);
            let h = self.config.height.max(1);
            let unpadded_bpr = w * 4;
            let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let padded_bpr = unpadded_bpr.div_ceil(align) * align;
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cs16_screenshot_staging"),
                size: (padded_bpr as u64) * (h as u64),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_bpr),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            Some((buf, w, h, padded_bpr))
        } else {
            None
        };
        #[cfg(target_arch = "wasm32")]
        let _ = capture_tex;

        let queue = self.queue.clone();
        let submit = move || {
            commands.extend(finished.into_iter().flatten());
            commands.push(encoder.finish());
            queue.submit(commands);
        };
        #[cfg(not(target_arch = "wasm32"))]
        let output = if staging.is_none()
            && let Some(out) = output
        {
            let screen = self.queue.clone();
            let show = move || screen.present(out);
            let overlap = self.may_overlap();
            self.next_frame_at = None;
            if overlap && self.presenter.is_none() {
                self.presenter = present::Presenter::new();
            }
            match &mut self.presenter {
                Some(presenter) if overlap => presenter.run(submit, show),
                _ => {
                    let start = std::time::Instant::now();
                    submit();
                    show();
                    self.timing.way_out = start.elapsed();
                }
            }
            self.timing.given = Some(std::time::Instant::now());
            None
        } else {
            submit();
            output
        };
        #[cfg(target_arch = "wasm32")]
        submit();

        #[cfg(not(target_arch = "wasm32"))]
        if let (Some((buf, w, h, padded_bpr)), Some(out_path)) = (staging, screenshot_path) {
            let slice = buf.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            if let Ok(Ok(())) = rx.recv()
                && let Ok(mapped) = slice.get_mapped_range()
            {
                let is_bgra = matches!(
                    self.config.format,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
                );
                let bmp = snapshot::is_bmp(out_path);
                let pixels = if bmp {
                    snapshot::bmp24(&mapped, padded_bpr as usize, w, h, is_bgra)
                } else {
                    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                    for row in mapped.chunks(padded_bpr as usize).take(h as usize) {
                        for px in row[..(w * 4) as usize].as_chunks::<4>().0 {
                            rgba.extend_from_slice(&if is_bgra {
                                [px[2], px[1], px[0], 255]
                            } else {
                                [px[0], px[1], px[2], 255]
                            });
                        }
                    }
                    rgba
                };
                drop(mapped);
                buf.unmap();
                if let Some(parent) = out_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                let saved = if bmp {
                    std::fs::write(out_path, &pixels).map_err(|e| e.to_string())
                } else {
                    image::save_buffer(out_path, &pixels, w, h, image::ColorType::Rgba8)
                        .map_err(|e| e.to_string())
                };
                if let Err(err) = saved {
                    tracing::error!(path = %out_path.display(), %err, "Failed to save screenshot");
                } else {
                    info!(path = %out_path.display(), width = w, height = h, "Saved GPU screenshot");
                }
            }
        }

        if counts {
            let models = prepared_viewmodel.iter().chain(&prepared_scene_studio);
            let triangles = models.map(mdl_renderer::PreparedMdlPass::triangles).sum();
            let faces = self.count_faces(camera.position, world_view_proj, settings, &draw_lists);
            self.speeds.push(speeds::PictureCounts {
                faces,
                triangles,
                ms: begun.map_or(0, |at| at.elapsed().as_millis()),
            });
        }
        if let Some(out) = output {
            self.queue.present(out);
        }

        Some(stats)
    }
}

/// Picks `(surface_format, render_format)` from what the surface offers.
///
/// Every pipeline applies GoldSrc's own gamma and so renders into a non-sRGB format. A surface
/// that offers one uses it for both. An sRGB-only surface (some WebGL2 / GLES canvases) is
/// configured with its sRGB format while the frame is rendered in the matching linear-named format
/// and copied across byte for byte, so the displayed colours are the ones the shaders wrote.
pub fn choose_surface_formats(
    formats: &[wgpu::TextureFormat],
) -> Result<(wgpu::TextureFormat, wgpu::TextureFormat), String> {
    if let Some(f) = formats.iter().copied().find(|f| !f.is_srgb()) {
        return Ok((f, f));
    }
    formats
        .iter()
        .copied()
        .find_map(|srgb| {
            let linear = srgb.remove_srgb_suffix();
            (linear != srgb).then_some((srgb, linear))
        })
        .ok_or_else(|| "surface reported no supported texture formats".to_string())
}

fn create_offscreen_color(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cs16_offscreen_color"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn compute_viewport(win_w: f32, win_h: f32, aspect_mode: &str) -> (f32, f32, f32, f32) {
    if aspect_mode.eq_ignore_ascii_case("4:3_bars") {
        let target_w = (win_h * (4.0 / 3.0)).min(win_w);
        let target_h = (target_w * (3.0 / 4.0)).min(win_h);
        let x = ((win_w - target_w) * 0.5).floor();
        let y = ((win_h - target_h) * 0.5).floor();
        (x, y, target_w.max(1.0), target_h.max(1.0))
    } else {
        (0.0, 0.0, win_w.max(1.0), win_h.max(1.0))
    }
}

/// The format of every depth buffer a frame is drawn with.
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

fn create_depth_view(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    samples: u32,
) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cs16_depth_buffer"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples.max(1),
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn create_msaa_color_view(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    samples: u32,
) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cs16_msaa_color"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples.max(1),
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: sample_blend::target_usage(device),
        view_formats: &[],
    });
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Offscreen headless render of a [`BspMap`] + optional decals/FX for automated visual tests.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
pub fn render_offscreen_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    map: &BspMap,
    sky: &SkyboxTextures,
    camera: &Camera,
    width: u32,
    height: u32,
    params: &BspDrawParams,
) -> BspRenderStats {
    render_offscreen_pixels(device, queue, map, sky, camera, width, height, params).0
}

/// [`render_offscreen_rgba`] that also reads the finished frame back: tightly packed RGBA8,
/// `width * height * 4` bytes, top row first.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
pub fn render_offscreen_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    map: &BspMap,
    sky: &SkyboxTextures,
    camera: &Camera,
    width: u32,
    height: u32,
    params: &BspDrawParams,
) -> (BspRenderStats, Vec<u8>) {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let w = width.max(1);
    let h = height.max(1);
    let color_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen_color"),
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
    let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let depth_view = create_depth_view(device, w, h, 1);

    let mut bsp = BspRenderer::new(device, format);
    bsp.upload_map(device, queue, map);
    let (bsp_dlight_buf, bsp_dlight_count) = lights_to_bsp_dlights(&params.lights);
    bsp.sync_gamma_and_lighting(
        device,
        queue,
        &[1.0; 64],
        GoldSrcGammaConfig {
            gamma: params.gamma,
            brightness: params.brightness,
            texgamma: params.texgamma,
            lightgamma: params.lightgamma,
        },
        params.gl_overbright,
        TextureUploadConfig::default(),
        &bsp_dlight_buf[..bsp_dlight_count],
        true,
    );
    bsp.prepare_world_pvs(device, queue, camera.position, params.r_vis);
    // Only a map with brush models needs the batches they are baked into.
    bsp.set_skip_submodels(map.models.len() <= 1);
    let mut skybox = SkyboxRenderer::new(device, format);
    let gamma_tables = gamma::GammaTables::build(gamma::GoldSrcGammaConfig {
        gamma: params.gamma,
        brightness: params.brightness,
        texgamma: params.texgamma,
        lightgamma: params.lightgamma,
    });
    skybox.upload_skybox(device, queue, sky, &gamma_tables);

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("offscreen_encoder"),
    });
    let stats = {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("offscreen_pass"),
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
        // Same order as the main scene pass: opaque world, sky, translucent world.
        let mut stats = bsp.draw_world(queue, &mut pass, params, &[], WorldPassKind::Opaque);
        let sides = sky_bounds::SkyBounds::from_map(map)
            .map_or([sky_bounds::SideBounds::EMPTY; 6], |mut b| {
                b.visible_sides(camera.position, params.view_proj)
            });
        skybox.draw(
            queue,
            &mut pass,
            &skybox::SkyView {
                view_proj: params.view_proj * glam::Mat4::from_translation(camera.position),
                forward: camera.forward(),
                z_far: crate::world_range::DEFAULT_Z_FAR,
                sides: &sides,
                software_mode: params.software_mode,
                fog: params.fog,
            },
        );
        let water = bsp.draw_world(queue, &mut pass, params, &[], WorldPassKind::Translucent);
        stats.draw_calls += water.draw_calls;
        stats.triangles += water.triangles;
        stats
    };
    let unpadded_bpr = w * 4;
    let padded_bpr = unpadded_bpr.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("offscreen_readback"),
        size: u64::from(padded_bpr) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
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
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    if let Ok(Ok(())) = rx.recv()
        && let Ok(mapped) = slice.get_mapped_range()
    {
        for y in 0..h {
            let start = (y * padded_bpr) as usize;
            rgba.extend_from_slice(&mapped[start..start + unpadded_bpr as usize]);
        }
    }
    (stats, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wall_right_at_the_eye_covers_the_gun() {
        let camera = Camera::default();
        let depth = |far: f32, distance: f32| {
            let proj = camera.viewmodel_proj_matrix_yfov(800.0, 600.0, 90.0, "native", true, far);
            let p = proj * glam::Vec4::new(0.0, 0.0, -distance, 1.0);
            p.z / p.w
        };
        for far in [4096.0, 16000.0] {
            let gun = depth(far, 20.0) * VIEWMODEL_DEPTH;
            assert!(depth(far, 5.0) < gun, "the wall is in front");
            assert!(depth(far, 5.5) > gun, "the gun is in front");
        }
    }

    /// GAP-136: the scene pass runs [`SCENE_PASS_ORDER`] verbatim, so these are the real
    /// draw-order guarantees.
    #[test]
    fn gap_136_scene_pass_order_sky_after_the_world_and_before_what_blends() {
        let at = |p: ScenePass| {
            SCENE_PASS_ORDER
                .iter()
                .position(|&x| x == p)
                .unwrap_or_else(|| panic!("{p:?} missing from the scene pass order"))
        };
        // Every pass runs exactly once.
        for p in SCENE_PASS_ORDER {
            assert_eq!(SCENE_PASS_ORDER.iter().filter(|&&x| x == p).count(), 1);
        }
        // The sky fills what the opaque world leaves and is there for everything that blends.
        assert!(at(ScenePass::WorldOpaque) < at(ScenePass::Skybox));
        assert!(at(ScenePass::Skybox) < at(ScenePass::WorldDecals));
        assert!(at(ScenePass::Skybox) < at(ScenePass::WorldTranslucent));
        // Translucent world surfaces (water/additive) come after the opaque studio models,
        // the opaque brush entities and the sky, and before translucent entities/sprites.
        assert!(at(ScenePass::OpaqueStudio) < at(ScenePass::WorldTranslucent));
        assert!(at(ScenePass::SolidBrushEntities) < at(ScenePass::WorldTranslucent));
        assert!(at(ScenePass::WorldOpaque) < at(ScenePass::WorldTranslucent));
        assert!(at(ScenePass::WorldTranslucent) < at(ScenePass::TransEntities));
        // A beam behind a glass is drawn after the glass, and so over it.
        assert!(at(ScenePass::TransEntities) < at(ScenePass::Fx));
    }

    /// GAP-139: point dlights (gunshots, the flashlight's trace-end light keyed 1) reach
    /// the world through the CPU lightmap path (`R_AddDynamicLights`); `bsp.wgsl` adds only the
    /// flashlight cone on top, so a dlight is never applied twice. This drives the real chain:
    /// `DLightPool` -> `pack_uniform` -> `lights_to_bsp_dlights` -> `rebuild_with_dlights`.
    #[test]
    fn gap_139_pool_dlights_brighten_lightmap_texels_through_the_uniform() {
        use crate::render::lighting::DLightPool;
        use cs_assets::bsp::{BspModel, Face, LIGHTMAP_ATLAS_SIZE, LightmapAtlas, Plane, TexInfo};
        use cs_assets::gamma::GammaTables;
        use cs_clientcore::tempents::DynamicLight;

        let quad = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(64.0, 0.0, 0.0),
            Vec3::new(64.0, 64.0, 0.0),
            Vec3::new(0.0, 64.0, 0.0),
        ];
        let map = BspMap {
            name: "dlight".into(),
            skyname: String::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: vec![Plane {
                normal: Vec3::Z,
                dist: 0.0,
                plane_type: 2,
            }],
            vertices_raw: quad.to_vec(),
            visibility: Vec::new(),
            nodes: Vec::new(),
            texinfos: vec![TexInfo {
                s_vec: Vec3::X,
                s_shift: 0.0,
                t_vec: Vec3::Y,
                t_shift: 0.0,
                miptex: 0,
                flags: 0,
            }],
            faces: vec![Face {
                plane: 0,
                plane_side: 0,
                first_edge: 0,
                num_edges: 4,
                texinfo: 0,
                styles: [0, 255, 255, 255],
                lightmap_offset: 0,
            }],
            // 5x5 luxels of dim light, one style page.
            lighting: vec![30; 5 * 5 * 3],
            clipnodes: Vec::new(),
            leafs: Vec::new(),
            mark_surfaces: Vec::new(),
            edges: vec![[0, 1], [1, 2], [2, 3], [3, 0]],
            surf_edges: vec![0, 1, 2, 3],
            models: vec![BspModel {
                mins: Vec3::ZERO,
                maxs: Vec3::new(64.0, 64.0, 1.0),
                origin: Vec3::ZERO,
                head_nodes: [0; 4],
                vis_leafs: 0,
                first_face: 0,
                num_faces: 1,
            }],
            textures: vec![cs_assets::wad::DecodedTexture {
                name: "wall".into(),
                width: 16,
                height: 16,
                rgba: vec![255; 16 * 16 * 4],
                alpha_test: false,
            }],
            lightmap_atlas: LightmapAtlas {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        };
        let infos = map.build_face_dlight_infos();
        assert_eq!(infos.len(), 1, "the wall face has a lightmap rect");
        let rect = infos[0].rect;
        let mut atlas = LightmapAtlas {
            width: LIGHTMAP_ATLAS_SIZE,
            height: LIGHTMAP_ATLAS_SIZE,
            rgba: vec![0; (LIGHTMAP_ATLAS_SIZE * LIGHTMAP_ATLAS_SIZE * 4) as usize],
            packed_faces: 0,
        };
        let tables = GammaTables::default();
        let styles = [1.0f32; 64];
        let texel = |a: &LightmapAtlas| {
            let (x, y) = (
                rect.atlas_x + rect.width / 2,
                rect.atlas_y + rect.height / 2,
            );
            let i = ((y * a.width + x) * 4) as usize;
            u32::from(a.rgba[i]) + u32::from(a.rgba[i + 1]) + u32::from(a.rgba[i + 2])
        };
        let mut prev = Vec::new();
        atlas.rebuild_with_dlights(
            &map.lighting,
            &infos,
            &styles,
            &styles,
            &[],
            &mut prev,
            &tables,
            false,
            true,
        );
        let base = texel(&atlas);
        assert!(base > 0, "baseline lightmap was written");

        // A bounce light keyed 3000 + entity 5, 40 units above the wall centre, through the
        // exact uniform the renderer receives.
        let mut pool = DLightPool::default();
        pool.add_light(DynamicLight {
            key: 1,
            entity_light: false,
            origin: Vec3::new(32.0, 32.0, 40.0),
            radius: 128.0,
            color: [255, 255, 255],
            die: 10.0,
            decay: 0.0,
        });
        let uniform = pool.pack_uniform(Vec3::new(0.0, 0.0, 100.0));
        let (dl_buf, dl_count) = lights_to_bsp_dlights(&uniform);
        assert_eq!(dl_count, 1);
        assert_eq!(dl_buf[0].origin, Vec3::new(32.0, 32.0, 40.0));
        let dirty = atlas.rebuild_with_dlights(
            &map.lighting,
            &infos,
            &styles,
            &styles,
            &dl_buf[..dl_count],
            &mut prev,
            &tables,
            false,
            false,
        );
        assert!(
            !dirty.is_empty(),
            "the dlight dirties the face's lightmap rect"
        );
        assert!(
            texel(&atlas) > base,
            "dlight must brighten the lit texel: {base} -> {}",
            texel(&atlas)
        );
        // Out of range: the same wall stays at its baseline once the light is gone.
        atlas.rebuild_with_dlights(
            &map.lighting,
            &infos,
            &styles,
            &styles,
            &[],
            &mut prev,
            &tables,
            false,
            false,
        );
        assert_eq!(texel(&atlas), base, "light removal restores the lightmap");
    }

    #[test]
    fn the_shader_holds_as_many_lights_as_the_pool() {
        let shader = include_str!("shaders/bsp.wgsl");
        let n = crate::render::lighting::MAX_DLIGHTS;
        assert_eq!(MAX_BSP_DLIGHTS, n);
        for field in ["dlight_pos_rad", "dlight_col"] {
            assert!(shader.contains(&format!("{field}: array<vec4<f32>, {n}>")));
        }
    }

    #[test]
    fn webgl2_limits_fit_lightmap_atlas() {
        let gl_limits = wgpu::Limits::downlevel_webgl2_defaults();
        assert!(
            gl_limits.max_texture_dimension_2d >= cs_assets::bsp::LIGHTMAP_ATLAS_SIZE,
            "WebGL2 texture dimension {} smaller than lightmap atlas {}",
            gl_limits.max_texture_dimension_2d,
            cs_assets::bsp::LIGHTMAP_ATLAS_SIZE
        );
    }

    #[test]
    fn swapchain_latency_selects_present_mode_and_frame_latency() {
        use wgpu::PresentMode;

        // `gl_vsync 0` prefers Immediate -> Mailbox -> Fifo.
        assert_eq!(
            select_present_mode(
                &[
                    PresentMode::Fifo,
                    PresentMode::Mailbox,
                    PresentMode::Immediate
                ],
                false
            ),
            PresentMode::Immediate
        );
        assert_eq!(
            select_present_mode(&[PresentMode::Fifo, PresentMode::Mailbox], false),
            PresentMode::Mailbox
        );
        assert_eq!(
            select_present_mode(&[PresentMode::Fifo], false),
            PresentMode::Fifo
        );
        assert_eq!(select_present_mode(&[], false), PresentMode::Fifo);

        // `gl_vsync 1` always selects Fifo.
        assert_eq!(
            select_present_mode(
                &[
                    PresentMode::Immediate,
                    PresentMode::Mailbox,
                    PresentMode::Fifo
                ],
                true
            ),
            PresentMode::Fifo
        );

        // One queued frame whatever `gl_lowlatency` says.
        assert_eq!(SWAPCHAIN_FRAME_LATENCY, 1);
    }

    #[test]
    fn an_adapter_without_four_samples_draws_with_one() {
        use wgpu::TextureFormatFeatureFlags as F;
        let x4 = F::MULTISAMPLE_X4;
        let color = x4 | F::MULTISAMPLE_RESOLVE;
        assert_eq!(effective_sample_count(4, color, x4), 4);
        assert_eq!(effective_sample_count(1, color, x4), 1);
        for (color, depth) in [
            (x4, x4),
            (F::MULTISAMPLE_RESOLVE, x4),
            (color, F::empty()),
            (F::empty(), F::empty()),
        ] {
            assert_eq!(effective_sample_count(4, color, depth), 1);
        }
    }

    /// Headless device for pipeline/shader validation; `None` when the machine has no adapter.
    /// The GPU test below is a no-op in that case (it returns without assertions, like the other
    /// environment-dependent tests), so a green run does not prove the WGSL compiles.
    #[cfg(not(target_arch = "wasm32"))]
    fn headless_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let _gpu = headless_gpu_test_lock();
        for &backends in BackendPreference::Auto.attempt_order() {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backends;
            let instance = wgpu::Instance::new(desc);
            let Ok(adapter) =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                }))
            else {
                continue;
            };
            let limits = required_limits_for_adapter(&adapter);
            if let Ok(dq) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("cs16-test-device"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                ..Default::default()
            })) {
                return Some(dq);
            }
        }
        None
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn scene_renderers_build_on_a_headless_device() {
        let _gpu = headless_gpu_test_lock();
        let Some((device, queue)) = headless_device() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut bsp = BspRenderer::new(&device, format);
        let _sprites = SpriteRenderer::new(&device, format);
        let _mdl = MdlRenderer::new(&device, format);
        // No map uploaded: entity preparation is a no-op, not a panic.
        let draws: Vec<&crate::render::scene::BrushDraw> = Vec::new();
        assert!(
            bsp.prepare_entities(&device, &queue, &draws, 0.0)
                .is_empty()
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    /// The first shot froze the game for 50 ms: the shell was the first model drawn in the world,
    /// and only then did the models loaded with the map get their textures in the player's gamma.
    #[test]
    fn models_follow_the_gamma_before_the_first_one_is_drawn() {
        let _gpu = headless_gpu_test_lock();
        let Ok(mut renderer) = SceneRenderer::new_headless(64, 64) else {
            return;
        };
        let settings = RenderSettings {
            gamma: 2.9,
            brightness: 2.0,
            ..RenderSettings::default()
        };
        let camera = Camera {
            position: Vec3::ZERO,
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        };
        let _ = renderer.render_frame(
            &camera,
            &settings,
            &SceneDynamicData::default(),
            egui::TexturesDelta::default(),
            &[],
            1.0,
            None,
        );
        for gamma in [
            renderer.mdl_view.texture_gamma(),
            renderer.mdl_scene.texture_gamma(),
        ] {
            assert_eq!((gamma.gamma, gamma.brightness), (2.9, 2.0));
        }
    }

    #[test]
    fn steam_map_sky_lighting_wave_height_and_scene_prewarm() {
        let root = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if !root.join("cstrike").is_dir() {
            return;
        }
        let Ok(vfs) = Vfs::discover(Some(root), cs_vfs::VfsConfig::default()) else {
            return;
        };
        if let Ok(dust2) = BspMap::load(&vfs, "de_dust2") {
            let (sky_vec, sky_col) = extract_map_sky_lighting(&dust2);
            assert!(
                sky_vec.z < -0.5,
                "de_dust2 light_environment sun ray must point downward: {sky_vec:?}"
            );
            assert!(sky_col.is_some(), "de_dust2 should extract _light color");
        }
        let _gpu = headless_gpu_test_lock();
        if let Ok(mut renderer) = SceneRenderer::new_headless(128, 128) {
            let report = renderer.prewarm_assets(
                &vfs,
                &["models/player/urban/urban.mdl", "models/v_ak47.mdl"],
                &["sprites/muzzleflash1.spr", "sprites/wsplash3.spr"],
                DEFAULT_PREWARM_DECALS,
            );
            assert_eq!(report.models_loaded, 2);
            assert_eq!(report.sprites_loaded, 2);
            assert_eq!(report.decals_loaded, DEFAULT_PREWARM_DECALS.len());
            assert_eq!(renderer.mdl_view.cached_model_count(), 1);
            assert_eq!(renderer.mdl_scene.cached_model_count(), 1);
            assert_eq!(renderer.sprites.cached_sprite_count(), 2);
            assert!(renderer.decals.cached_texture_count() >= DEFAULT_PREWARM_DECALS.len());
        }
    }

    #[test]
    fn gap_251_srgb_only_surface_renders_linear_and_presents_by_copy() {
        use wgpu::TextureFormat as F;
        // A normal surface keeps working exactly as before (first non-sRGB format wins).
        assert_eq!(
            choose_surface_formats(&[F::Bgra8UnormSrgb, F::Bgra8Unorm]),
            Ok((F::Bgra8Unorm, F::Bgra8Unorm))
        );
        // An sRGB-only canvas no longer fails: configured sRGB, rendered in the linear twin.
        assert_eq!(
            choose_surface_formats(&[F::Rgba8UnormSrgb]),
            Ok((F::Rgba8UnormSrgb, F::Rgba8Unorm))
        );
        assert_eq!(
            choose_surface_formats(&[F::Bgra8UnormSrgb, F::Rgba8UnormSrgb]),
            Ok((F::Bgra8UnormSrgb, F::Bgra8Unorm))
        );
        // Nothing to choose from is an error.
        assert!(choose_surface_formats(&[]).is_err());
    }
}
