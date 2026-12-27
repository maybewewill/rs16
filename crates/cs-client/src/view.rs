//! The frame the shell draws, built from a [`Connection`] without a window or a GPU: the entity
//! scene (every entity by `modelindex`, then the temp entities), the camera, the view model and
//! the flat effects. The renderer and the HUD take the result; the headless tests read it.
//!
//! One code for every world: nothing here knows whether the server is on this machine.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use cs_assets::bsp::{BspMap, FaceRects};
use cs_assets::mdl::{MdlSeqEvent, StudioModel, studio_sequence_linear_movements};
use cs_assets::spr::GoldSrcSprite;
use cs_clientcore::cvars::ClientCvars;
use cs_clientcore::entities::{AnimState, LastMove, ef, movetype};
use cs_clientcore::events::{BulletType, EventFx, FiredEvent, ViewAnim};
use cs_clientcore::hud::{CustomDecalInfo, evaluate_lightstyles};
use cs_clientcore::predict::{Predictor, solid_entities, solid_player};
use cs_clientcore::tempents::{
    DynamicLight, FxRandom, FxTrace, FxWorld, ModelRef, ROCKET_FLARE_SPRITE, RenderEffect,
    RenderMode, SmokeList, TempEnt, ftent, goldsrc_palette_rgb, renderfx,
};
use cs_clientcore::{
    ClientEffects, Connection, DemoPlayer, EmitInputs, EntityKind, HudState,
    ModelKind as CoreModelKind, PrecacheTables, Prediction, RecordedCamera, SoundStart,
    VisibleEntity,
};
use cs_pm::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, Hull, WorldCollision};
use cs_pm::physent::{PM_NORMAL, PhysEnt, PhysModel, PmPhysEnts, player_trace, world_physent};
use cs_pm::pm::TextureTable;
use cs_proto48::demo::DemoRefParams;
use cs_proto48::info::InfoString;
use cs_proto48::tempent::TempEffect;
use cs_transport::PacketTransport;
use cs_vfs::Vfs;
use glam::Vec3;

use crate::camera::{SidePlanes, calc_vertical_fov_rad};
use crate::chase_camera::{ChaseCamera, ChaseTarget, ChaseTrace};
use crate::grass::{GRASS_SPRITES, GrassField, tuft_color};
use crate::overview::{
    DEAD_ICON_SECONDS, MapCamera, MapFrame, MapIcon, MapList, MapSprite, MapView,
};
use crate::player_sight::{Body, Cloud, Sight};
use crate::render::beam_geom::{BeamClock, entity_beam};
use crate::render::beam_shape::{cull_box, line_box};
use crate::render::decal_renderer::DecalSpawn;
use crate::render::fx_renderer::{FxBeam, FxPoint};
use crate::render::lighting::{
    DLightPool, GpuLightsUniform, entity_brightlight_dlight, entity_dimlight_dlight,
    local_brightlight_dlight, local_flashlight_dlight, night_vision_dlight,
};
use crate::render::mdl_renderer::{STUDIO_LOOPING, studio_frame, viewmodel_transform_with_angles};
use crate::render::particles::{BeamSystem, ParticleSystem};
use crate::render::scene::{
    EF_NODRAW, EntRenderMode, Glow, GlowShape, GunFlash, ModelHandle, ModelKind, ModelRegistry,
    POINT_HULL, RENDERFX_DEAD_PLAYER, RENDERFX_GLOW_SHELL, RENDERFX_NO_DISSIPATION, RenderEntity,
    SOLID_BSP, SOLID_TRIGGER, SceneFrame, SpriteQuad, ViewBasis, glow_blockers, glow_is_hidden,
    trace_retail_shadow,
};
use crate::view_effects::{
    BobParams, RefdefCvars, RefdefInput, RefdefState, RefdefView, ViewModelLagState,
    calc_screen_shake,
};
use crate::weather::{MapWeather, SPLASH_SPRITE, WEATHER_SPRITES, Weather, WeatherFrame};

/// The first model index the shell hands to models the client loads by itself (shells, the
/// effect sprites); the server's table ends well below (`MAX_MODELS` is 512).
pub const CLIENT_MODEL_BASE: u16 = 1024;

/// Default flat `entity_positions` capacity matching GoldSrc's edict table ceiling.
pub const DEFAULT_MAX_EDICTS: usize = 1024;

/// ReHLDS / GoldSrc edict table formula (`900 + 15 * (max_clients - 1)`), floored at
/// [`DEFAULT_MAX_EDICTS`] and capped at `2048`.
#[inline]
fn goldsrc_max_edicts(max_clients: u8) -> usize {
    let clients = usize::from(max_clients.max(1));
    (900 + 15 * (clients - 1)).clamp(DEFAULT_MAX_EDICTS, 2048)
}

/// The scene numbers temp entities from here on, above every entity of the server.
pub const FIRST_TEMPENT: u16 = 4096;

/// Retail CS 1.6 additive muzzleflash sprites (`R_MuzzleFlash` knows three).
const MUZZLEFLASH_SPRITES: [&str; 3] = [
    "sprites/muzzleflash1.spr",
    "sprites/muzzleflash2.spr",
    "sprites/muzzleflash3.spr",
];
/// Retail CS 1.6 smoke-grenade sprites pre-registered so the first smoke cloud has zero 1-frame delay.
const SMOKE_CLOUD_SPRITES: [&str; 6] = [
    "sprites/gas_puff_01.spr",
    "sprites/black_smoke1.spr",
    "sprites/black_smoke2.spr",
    "sprites/black_smoke3.spr",
    "sprites/black_smoke4.spr",
    "sprites/fast_wallpuff1.spr",
];
/// The sprites only `gunsmoke` shows (client.dll `0x100017D0`, kinds 3 and 4).
const GUN_SMOKE_SPRITES: [&str; 5] = [
    "sprites/pistol_smoke1.spr",
    "sprites/pistol_smoke2.spr",
    "sprites/rifle_smoke1.spr",
    "sprites/rifle_smoke2.spr",
    "sprites/rifle_smoke3.spr",
];
/// Life of a muzzle flash sprite in seconds (`hw.dll` `0x101b3150`): one drawn frame at 100 fps
/// and below.
const MUZZLEFLASH_LIFE_SECS: f64 = 0.01;
/// Flash sprites kept at once.
pub(crate) const MAX_MUZZLE_FLASHES: usize = 64;
/// The numbers of their sprites.
pub(crate) const FIRST_MUZZLE_FLASH: u16 = 6000;
/// How long the light of a shot takes to go out (`r_rtx 3`). With the life of the sprite it would
/// be in every second picture or none.
const FLASH_LIGHT_SECS: f64 = 0.045;
/// A flashbang burns longer than a shot.
const BURST_LIGHT_SECS: f64 = 0.15;
const BURST_LIGHT: f32 = 4e5;
/// A wall in the middle of the beam is as bright as in the original about 300 units away.
const FLASHLIGHT: f32 = 280_000.0;
/// The cosine at the edge of the beam.
const FLASHLIGHT_EDGE: f32 = 0.93;
/// The light of a model with a shell of light, if that is as bright as can be.
const SHELL_LIGHT: f32 = 1500.0;
const WALL_PUFF_SPRITES: [&str; 4] = [
    "sprites/wall_puff1.spr",
    "sprites/wall_puff2.spr",
    "sprites/wall_puff3.spr",
    "sprites/wall_puff4.spr",
];
/// Frames in each `wall_puff*.spr`, and the rate the smoke plays them at.
const WALL_PUFF_FRAMES: f32 = 30.0;
const WALL_PUFF_FPS: f32 = 35.0;
const WALL_PUFF_AMT: u8 = 150;

/// What the effects of a connection share with the view that draws them.
#[derive(Default)]
pub struct FxLink {
    /// The model names of the precache table.
    names: BTreeMap<u16, String>,
    /// The leaves the last picture could see.
    seen: Option<(Arc<BspMap>, Rc<Vec<bool>>)>,
    models: HashMap<String, FxModel>,
}

/// What the pool asks about a model.
#[derive(Debug, Clone, Copy)]
struct FxModel {
    sprite: bool,
    /// The images of a sprite, the pieces of a studio model to choose from (`hw.dll`
    /// `0x101f4580`).
    frames: u32,
    /// Half of the size the engine gives the model: a studio model has none.
    half: Vec3,
}

impl FxModel {
    fn load(vfs: Option<&Vfs>, path: &str) -> Self {
        let lower = path.to_ascii_lowercase();
        let sprite = lower.ends_with(".spr");
        let file = vfs.filter(|_| sprite);
        let file = file.and_then(|vfs| GoldSrcSprite::load(vfs, path).ok());
        let studio = vfs.filter(|_| lower.ends_with(".mdl"));
        let pieces = studio
            .and_then(|vfs| vfs.read_bytes(path).ok())
            .map_or(1, |mdl| cs_assets::mdl::studio_body_variations(&mdl));
        Self {
            sprite,
            frames: file
                .as_ref()
                .map_or(pieces, |s| s.entries.len() as u32)
                .max(1),
            half: file.map_or(Vec3::ZERO, |s| {
                let (w, h) = ((s.max_width / 2) as f32, (s.max_height / 2) as f32);
                Vec3::new(w, w, h)
            }),
        }
    }
}

/// The world the temp entities collide with and the models they animate: the map's hull
/// collision, and the names and visible leaves the shell keeps current.
pub struct MapFxWorld {
    collision: Option<Arc<WorldCollision>>,
    vfs: Option<Vfs>,
    link: Rc<RefCell<FxLink>>,
}

impl MapFxWorld {
    pub fn new(
        collision: Option<Arc<WorldCollision>>,
        vfs: Option<Vfs>,
        link: Rc<RefCell<FxLink>>,
    ) -> Self {
        link.borrow_mut().models.clear();
        Self {
            collision,
            vfs,
            link,
        }
    }

    fn model(&self, model: &ModelRef) -> Option<FxModel> {
        let link = self.link.borrow();
        let path = match model {
            ModelRef::None => return None,
            ModelRef::Precached(i) => link.names.get(i)?.as_str(),
            ModelRef::Client(path) => path,
        };
        if let Some(known) = link.models.get(path) {
            return Some(*known);
        }
        let path = path.to_string();
        drop(link);
        let model = FxModel::load(self.vfs.as_ref(), &path);
        self.link.borrow_mut().models.insert(path, model);
        Some(model)
    }
}

impl FxWorld for MapFxWorld {
    fn frame_count(&self, model: &ModelRef) -> u32 {
        self.model(model).map_or(1, |m| m.frames)
    }

    fn is_sprite(&self, model: &ModelRef) -> bool {
        self.model(model).is_some_and(|m| m.sprite)
    }

    fn in_view(&self, model: &ModelRef, origin: Vec3) -> bool {
        let half = self.model(model).map_or(Vec3::ZERO, |m| m.half);
        match &self.link.borrow().seen {
            Some((bsp, leaves)) => bsp.box_in_pvs(leaves, origin - half, origin + half),
            None => true,
        }
    }

    fn trace_line(&self, from: Vec3, to: Vec3) -> Option<FxTrace> {
        let tr = self.collision.as_ref()?.trace_world(from, to, Hull::Point);
        (tr.fraction < 1.0).then_some(FxTrace {
            fraction: tr.fraction,
            end: tr.end_pos,
            normal: tr.plane_normal,
        })
    }

    fn brush_bounds(&self, model: &ModelRef) -> Option<(Vec3, Vec3)> {
        let ModelRef::Precached(index) = model else {
            return None;
        };
        let link = self.link.borrow();
        let submodel = link.names.get(index)?.strip_prefix('*')?.parse().ok()?;
        self.collision.as_ref()?.model_bounds(submodel)
    }

    fn point_solid(&self, point: Vec3) -> bool {
        self.collision
            .as_ref()
            .is_some_and(|c| c.point_contents(point, Hull::Point) == CONTENTS_SOLID)
    }
}

/// Whether the first-person weapon model is drawn mirrored (retail client.dll
/// `StudioDrawModel` + `StudioSetupBones` for the viewmodel, `cstrike`): the knife inverts the
/// `cl_righthand` setting for the draw (its `v_knife.mdl` is authored the other way round), and
/// a model drawn while holding a shield is never mirrored. Only the model is mirrored (a Y flip of
/// the bone matrices); the idle/bob/view angles are the same for both hands (`V_CalcGunAngle` and
/// `V_AddIdle` never read `cl_righthand`).
pub fn viewmodel_is_mirrored(
    cl_righthand: bool,
    holding_knife: bool,
    holding_shield: bool,
) -> bool {
    let effective = if holding_knife {
        !cl_righthand
    } else {
        cl_righthand
    };
    effective && !holding_shield
}

/// What the shell knows that the connection does not.
#[derive(Debug, Clone)]
pub struct ViewInputs {
    /// The session clock, the one the connection was pumped with.
    pub now: f64,
    /// Real seconds since the last frame.
    pub frametime: f64,
    /// `cl_righthand`.
    pub right_hand: bool,
    /// `r_drawviewmodel`.
    pub draw_viewmodel: bool,
    /// The renderer follows the light of `r_rtx 3`: gather what glows. Nothing is done for it
    /// otherwise.
    pub traced: bool,
    /// Width over height of the picture, and `gl_widescreen_yfov`.
    pub aspect: f32,
    pub widescreen_yfov: bool,
    /// The size of the picture. Nothing is drawn from it, a demo keeps it.
    pub picture_size: [i32; 2],
    /// `r_traceglow`: glow sprites are occluded by studio models as well.
    pub trace_glow: bool,
    /// `CL_IsThirdPerson`: the camera is behind the player, who is drawn (with the `p_` weapon).
    pub third_person: bool,
    /// `chase_active`; `third_person` is set with it.
    pub engine_chase: Option<crate::chase_camera::EngineChase>,
    /// The fov when the server does not send one.
    pub default_fov: f32,
    pub viewmodel_fov: f32,
    pub cl_bob: f32,
    pub cl_bobcycle: f32,
    pub cl_bobup: f32,
    pub cl_rollangle: f32,
    pub cl_rollspeed: f32,
    pub cl_viewmodel_lag: f32,
    pub cl_weather: bool,
    /// `cl_weather` density tier (`1..=3`, default `1`). Ignored when `cl_weather == false`.
    pub cl_weather_density: u8,
    pub sv_cheats: bool,
    pub sv_showimpacts: i32,
    pub sv_showhitboxes: bool,
    /// Spectator / demo X-Ray (`spec_xray`), strictly gated in `ViewBuilder`.
    pub spec_xray: bool,
    /// `spec_pip`: spectator picture-in-picture inset mode (0 off .. 4 map chase).
    pub spec_pip: i32,
    /// Server `cl.time` (`conn.frames().clock.time as f32`) for remote entity `studio_frame`
    /// and sequence crossfade timing (`None` falls back to `conn.frames().clock.time` or `now as f32`).
    pub cl_time: Option<f32>,
    /// Active `svc_setview` camera entity (`None` or local player entity uses 1st-person eye).
    pub view_entity: Option<u16>,
    /// Locally predicted `EV_WeaponAnimation(seq, body)` events emitted on first-time client
    /// weapon prediction (`cl_lw 1`), restarting even consecutive identical sequences.
    pub predicted_view_anims: Vec<(i32, i32)>,
    /// Client-side weapon prediction (`cl_lw`, default `true`).
    pub cl_lw: bool,
    /// The retail `tracer*` cvars (`TE_TRACER`).
    pub tracer: crate::render::particles::TracerParams,
    /// Whether [`PlayerPose::seen`] is wanted (the custom radar).
    pub player_sight: bool,
}

impl Default for ViewInputs {
    fn default() -> Self {
        Self {
            now: 0.0,
            frametime: 0.016,
            right_hand: true,
            draw_viewmodel: true,
            traced: false,
            aspect: 4.0 / 3.0,
            widescreen_yfov: true,
            picture_size: [640, 480],
            trace_glow: false,
            third_person: false,
            engine_chase: None,
            default_fov: 90.0,
            viewmodel_fov: 90.0,
            cl_bob: 0.01,
            cl_bobcycle: 0.8,
            cl_bobup: 0.5,
            cl_rollangle: 2.0,
            cl_rollspeed: 200.0,
            cl_viewmodel_lag: 1.0,
            cl_weather: true,
            cl_weather_density: 1,
            sv_cheats: false,
            sv_showimpacts: 0,
            sv_showhitboxes: false,
            spec_xray: false,
            spec_pip: 0,
            cl_time: None,
            view_entity: None,
            predicted_view_anims: Vec::new(),
            cl_lw: true,
            tracer: crate::render::particles::TracerParams::default(),
            player_sight: false,
        }
    }
}

/// The first-person weapon.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewmodelView {
    pub path: String,
    pub sequence: i32,
    pub body: i32,
    /// Client time the sequence started.
    pub animtime: f32,
    /// Mirrors the viewmodel for right-handed display (`cl_righthand`); CS 1.6 `v_*.mdl`
    /// models are authored left-handed.
    pub right_hand: bool,
}

/// Retail conveyor encoding (`CFuncConveyor::UpdateSpeed`, read by the engine's `SURF_CONVEYOR`
/// path): `rendercolor` = (negate flag, speed*16 high byte, speed*16 low byte). Returns the signed
/// belt speed in texels per second (positive scrolls the texture toward -S).
pub(crate) fn conveyor_scroll_speed(rendercolor: [u8; 3]) -> f32 {
    let code = (u32::from(rendercolor[1]) << 8) | u32::from(rendercolor[2]);
    let speed = code as f32 / 16.0;
    if rendercolor[0] != 0 { -speed } else { speed }
}

/// Counts of what a frame holds, for the net graph and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewStats {
    pub entities: usize,
    pub brush: usize,
    pub studio: usize,
    pub sprites: usize,
    pub tempents: usize,
    pub beams: usize,
}

/// Where a player of the frame stands and looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerPose {
    pub number: u8,
    pub origin: Vec3,
    pub yaw: f32,
    /// Really to be seen in the picture; only asked for with [`ViewInputs::player_sight`].
    pub seen: bool,
}

/// Everything a frame draws, apart from the HUD.
#[derive(Debug, Clone)]
pub struct FrameView {
    pub scene: SceneFrame,
    /// The view position without the walk bob and the screen shake. The camera belongs at
    /// [`RefdefView::eye`] of `refdef`, which has both.
    pub eye: Vec3,
    /// Where the player stands (`cl.simorg`, what `HUD_UpdateClientData` hands the HUD).
    pub player_origin: Vec3,
    /// The finished camera and gun placement (`V_CalcRefdef`).
    pub refdef: RefdefView,
    pub punch: Vec3,
    pub fov: f32,
    /// `gHUD.m_iFOV`, what the scope, the crosshair and the mouse go by. At a zoom it is a picture
    /// ahead of `fov`.
    pub hud_fov: i32,
    pub bob: f32,
    pub roll_deg: f32,
    /// `pfnApplyShake`: added to the view origin.
    pub shake_origin: Vec3,
    /// `pfnApplyShake`: added to the view roll (degrees).
    pub shake_roll: f32,
    pub viewmodel_lag: Vec3,
    pub viewmodel: Option<ViewmodelView>,
    pub beams: Vec<FxBeam>,
    pub points: Vec<FxPoint>,
    pub lights: GpuLightsUniform,
    pub elights: Vec<DynamicLight>,
    /// The light of the last shots.
    pub flashes: Vec<GunFlash>,
    /// What else gives light and is no sprite or beam.
    pub glows: Vec<Glow>,
    /// Glowing sprites the eye does not see. Their light can still fall on what it does.
    pub hidden_glows: Vec<RenderEntity>,
    pub decals: Vec<DecalSpawn>,
    /// A new round began: the marks of the last one go before `decals` come.
    pub decals_reset: bool,
    pub lightstyles: [f32; 64],
    /// The light at the gun, for the next movement commands.
    pub light_level: u8,
    pub fog: Option<([f32; 3], f32)>,
    pub anim_sounds: Vec<String>,
    pub listener_right: Vec3,
    pub waterlevel: u8,
    /// Flat `entity_index -> Option<Vec3>` position table sized to `max_edicts` (`O(1)` lookup, zero hashing).
    pub entity_positions: Vec<Option<Vec3>>,
    /// The players among the entities of this frame.
    pub player_poses: Vec<PlayerPose>,
    /// The player through whose eyes a spectator looks.
    pub watched: Option<PlayerPose>,
    pub impact_sounds: Vec<SoundStart>,
    pub radio_audio: Vec<(u8, String, u8)>,
    pub reload_sounds: Vec<(u8, u8)>,
    pub custom_decals: HashMap<u8, CustomDecalInfo>,
    pub alive: bool,
    pub observer_mode: i32,
    /// Observed target entity index (`cd.iuser2`), 0 when roaming or alive.
    pub observed_target: u8,
    /// The player this one looked at last, for `trackplayer`.
    pub last_player: u8,
    /// Camera of the spectator picture-in-picture 3D inset (main overview modes 5/6 with
    /// `spec_pip` 1 or 2 and a remote observed target), `None` otherwise.
    pub inset_pose: Option<crate::spectator_inset::InsetPose>,
    /// Eye and angles of the picture under `chase_active`, as in [`Self::refdef`].
    pub engine_chase: Option<(Vec3, Vec3)>,
    /// The overview map: in the picture itself (modes 5 and 6) or in the inset.
    pub map: MapFrame,
    /// Whether this frame was built from `DemoPlayer` (`.dem` playback).
    pub is_demo: bool,
    /// Active weapon short names per 1-based player entity index (`p_*.mdl` -> e.g. `"ak47"`).
    pub player_weapons: BTreeMap<u8, String>,
    /// Override camera angles `(pitch, yaw, roll)` when `svc_setview` points to a non-local
    /// camera entity (`trigger_camera` on `cs_assault` / `cs_militia`).
    pub view_angles_override: Option<Vec3>,
    /// Latched `prevseqblending` pairs `(entity_index, prevseqblending)` for entities currently
    /// crossfading from `latched.prevsequence`.
    pub prev_seq_blendings: Vec<(u16, [u8; 2])>,
    pub stats: ViewStats,
}

fn empty_scene_frame() -> SceneFrame {
    SceneFrame {
        quads: Vec::new(),
        time: 0.0,
        view: ViewBasis::from_angles(Vec3::ZERO, Vec3::ZERO),
        entities: Vec::new(),
        shadows: Vec::new(),
    }
}

impl Default for FrameView {
    fn default() -> Self {
        Self {
            scene: empty_scene_frame(),
            eye: Vec3::ZERO,
            player_origin: Vec3::ZERO,
            refdef: RefdefView::default(),
            punch: Vec3::ZERO,
            fov: 90.0,
            hud_fov: 90,
            bob: 0.0,
            roll_deg: 0.0,
            shake_origin: Vec3::ZERO,
            shake_roll: 0.0,
            viewmodel_lag: Vec3::ZERO,
            viewmodel: None,
            beams: Vec::new(),
            points: Vec::new(),
            lights: GpuLightsUniform::default(),
            elights: Vec::new(),
            flashes: Vec::new(),
            glows: Vec::new(),
            hidden_glows: Vec::new(),
            decals: Vec::new(),
            decals_reset: false,
            lightstyles: [1.0; 64],
            light_level: 0,
            fog: None,
            anim_sounds: Vec::new(),
            listener_right: Vec3::Y,
            waterlevel: 0,
            entity_positions: Vec::new(),
            player_poses: Vec::new(),
            watched: None,
            impact_sounds: Vec::new(),
            radio_audio: Vec::new(),
            reload_sounds: Vec::new(),
            custom_decals: HashMap::new(),
            alive: false,
            observer_mode: 0,
            observed_target: 0,
            last_player: 0,
            inset_pose: None,
            engine_chase: None,
            map: MapFrame::default(),
            is_demo: false,
            player_weapons: BTreeMap::new(),
            view_angles_override: None,
            prev_seq_blendings: Vec::new(),
            stats: ViewStats::default(),
        }
    }
}

impl FrameView {
    /// `O(1)` lookup of an entity's world position for this frame (zero hashing).
    #[inline]
    pub fn entity_position(&self, entity: u16) -> Option<Vec3> {
        self.entity_positions
            .get(usize::from(entity))
            .copied()
            .flatten()
    }

    /// Moves `self.scene` out for submission to [`Renderer::set_entity_scene`](crate::render::Renderer::set_entity_scene)
    /// without allocating a replacement buffer. Pair with [`Self::restore_scene`] after rendering
    /// so `entities` / `shadows` `Vec` capacities persist across frames.
    pub fn take_scene(&mut self) -> SceneFrame {
        std::mem::replace(&mut self.scene, empty_scene_frame())
    }

    /// Reinstalls a previously taken [`SceneFrame`] so its `Vec` capacities are reused next frame.
    pub fn restore_scene(&mut self, scene: SceneFrame) {
        self.scene = scene;
    }

    /// Clears per-frame vectors while preserving heap allocations for zero-alloc reuse.
    fn clear_for_reuse(&mut self) {
        self.scene.entities.clear();
        self.scene.shadows.clear();
        self.scene.quads.clear();
        self.beams.clear();
        self.points.clear();
        self.elights.clear();
        self.flashes.clear();
        self.glows.clear();
        self.hidden_glows.clear();
        self.decals.clear();
        self.decals_reset = false;
        self.anim_sounds.clear();
        self.entity_positions.fill(None);
        self.player_poses.clear();
        self.impact_sounds.clear();
        self.radio_audio.clear();
        self.reload_sounds.clear();
        self.view_angles_override = None;
        self.inset_pose = None;
        self.map.main = None;
        self.map.no_world = false;
        self.map.inset = None;
        self.map.icons.clear();
        self.map.cone = None;
        self.prev_seq_blendings.clear();
        self.stats = ViewStats::default();
    }
}

/// What a beam endpoint lookup needs of the frame.
struct BeamPointCtx<'a> {
    positions: &'a [Option<Vec3>],
    scene_entities: &'a [RenderEntity],
    local: Option<u16>,
    /// `cl.simorg`.
    own: Vec3,
    entity_time: f32,
}

#[derive(Debug, Clone, Copy)]
struct ViewAnimState {
    sequence: i32,
    body: i32,
    /// When the gun was first drawn with it; 0 before.
    started: f32,
    generation: u64,
}

/// What a bullet can meet: the solid things of the frame and the players where they are drawn, the
/// shooter left out (`EV_SetSolidPlayers`, `hw.dll` `0x101a0450`).
struct BulletWorld<'a> {
    coll: &'a WorldCollision,
    ents: Vec<PhysEnt>,
    visible: &'a [VisibleEntity],
}

/// What a bullet trace hit.
#[derive(Debug, Clone, Copy)]
struct BulletTrace {
    fraction: f32,
    pos: Vec3,
    normal: Vec3,
    start_solid: bool,
    all_solid: bool,
    /// The entity's number; 0 for the world.
    entity: u16,
    /// Its model in the precache list; 0 for the world.
    modelindex: u16,
    /// `rendermode == kRenderNormal`: an opaque brush takes `{shot1..5`, any other `{bproof1`.
    plain: bool,
    /// `physent_t::classnumber` (`entity_state_t::playerclass`, 1 marks a decalable breakable).
    /// The retail `cstrike/delta.lst` does not put `playerclass` on the wire, so the client
    /// always sees 0 and the `{break%i` decal is unreachable with real servers.
    classnumber: u8,
    /// `Some(flesh)` (`eflags & EFLAG_FLESH_SOUND`) for a player, a hostage or another thing that
    /// is not `SOLID_BSP`.
    body: Option<bool>,
}

impl BulletWorld<'_> {
    /// `EV_PlayerTrace` with the point hull. Retail tests the hitboxes of a hostage; the box
    /// stands in.
    fn trace(&self, start: Vec3, end: Vec3) -> BulletTrace {
        let hit = player_trace(self.coll, &self.ents, start, end, POINT_HULL, PM_NORMAL, -1);
        let pe = usize::try_from(hit.ent)
            .ok()
            .filter(|&i| i > 0)
            .and_then(|i| self.ents.get(i))
            .map(|pe| pe.view);
        let drawn = pe.and_then(|pe| self.visible.iter().find(|e| i32::from(e.number) == pe.info));
        BulletTrace {
            fraction: hit.fraction,
            pos: hit.endpos,
            normal: hit.plane_normal,
            start_solid: hit.startsolid,
            all_solid: hit.allsolid,
            entity: pe.map_or(0, |pe| pe.info as u16),
            modelindex: drawn.map_or(0, |e| e.modelindex),
            plain: pe.is_none_or(|pe| pe.rendermode == 0),
            classnumber: 0,
            body: pe
                .filter(|pe| pe.solid != SOLID_BSP)
                .map(|_| drawn.is_some_and(|e| e.state.eflags & 2 != 0)),
        }
    }
}

/// The smoke colour and size `EV_HLDM_FireBullets` keeps between the pellets of one call.
#[derive(Debug, Clone, Copy)]
struct ImpactStyle {
    rgb: [u8; 3],
    scale: f32,
}

/// A `wall_puff` smoke sprite (`EV_HLDM_CreateSmoke` type 2).
#[derive(Debug, Clone, Copy)]
struct ActiveWallPuff {
    sprite: &'static str,
    origin: Vec3,
    vel: Vec3,
    frame: f32,
    /// `renderamt`; the render effect (`kRenderFxFadeSlow`) takes one off in every drawn frame.
    amt: u8,
    scale: f32,
    rgb: [u8; 3],
}

/// The wind the wall puffs share (`client.dll` statics): the build-up of each axis and its sign.
#[derive(Debug, Clone, Copy)]
struct WallPuffWind {
    acc: [f32; 2],
    dir: [u8; 2],
}

impl Default for WallPuffWind {
    fn default() -> Self {
        Self {
            acc: [0.0; 2],
            dir: [1; 2],
        }
    }
}

/// What the grass and the weather need to know of a frame.
struct LibraryFrame<'a> {
    now: f64,
    /// The own player's origin.
    own: Vec3,
    /// The origin of the player a spectator watches.
    watched: Option<Vec3>,
    /// `cl_weather`.
    strength: f32,
    eye: Vec3,
    lightstyles: &'a [f32; 64],
    views: StudioViews,
}

#[derive(Debug, Clone, Copy)]
struct ActiveMuzzleFlash {
    sprite_path: &'static str,
    origin: Vec3,
    roll_deg: f32,
    scale: f32,
    frame: f32,
    /// Client time, single precision like the original's `die`.
    die: f32,
}

/// The burst of a flashbang for `r_rtx 3`; `left` goes from 1 to 0.
pub fn burst_light(at: Vec3, left: f32) -> Glow {
    let power = Vec3::splat(BURST_LIGHT * left * left);
    Glow {
        limit: 3.0,
        ..Glow::point(at + Vec3::Z * 2.0, 3.0, power)
    }
}

/// A `TE_ELIGHT` for `r_rtx 3`: as bright half way to its end as the original makes a model there.
pub fn told_light(l: &DynamicLight) -> Glow {
    let color = Vec3::from(l.color.map(|c| f32::from(c) / 255.0));
    let power = (l.radius / 512.0).powi(2) * (l.radius * 0.5).powi(2) * 2.0;
    Glow::point(l.origin, 3.0, color * power)
}

/// The night vision for `r_rtx 3`. The original adds up the lights of the last tenth of a second,
/// one for every picture; this is always as bright as at 100 pictures a second.
fn night_vision_glow(at: Vec3) -> Glow {
    let one = told_light(&night_vision_dlight(at, 25, 0.0));
    Glow {
        power: one.power * 10.0,
        ..one
    }
}

/// The flashlight of whom the eye looks out of: beside the gun, as the picture shows it.
fn torch_at_eye(view: &RefdefView, instead: Vec3) -> Glow {
    let (way, right, up) = crate::render::scene::angle_vectors(view.angles);
    flashlight(view.eye + right * 5.0 - up * 5.0, way, instead, true)
}

/// Where a player looks from; anything else has no eye.
fn eye_of(r: &RenderEntity) -> Vec3 {
    let height = match r.usehull {
        _ if !r.player => 0.0,
        1 => 12.0,
        _ => 17.0,
    };
    r.origin + Vec3::Z * height
}

/// What a model with a shell of light gives for `r_rtx 3`: a line as high as it is.
pub fn shell_light(e: &RenderEntity) -> Glow {
    let color = Vec3::from(e.rendercolor.map(|c| f32::from(c) / 255.0)).powf(2.2);
    // The shell is this thick.
    let much = SHELL_LIGHT * (0.3 + f32::from(e.renderamt) / 255.0);
    let (low, high) = if e.player {
        (-24.0, 24.0)
    } else {
        (e.mins.z, e.maxs.z)
    };
    Glow {
        shape: GlowShape::Line(e.origin + Vec3::Z * high.max(low + 1.0)),
        margin: 40.0,
        ..Glow::point(e.origin + Vec3::Z * low, 8.0, color * much)
    }
}

/// The beam of a flashlight for `r_rtx 3`; `instead` is where the original has a light for it.
pub fn flashlight(at: Vec3, way: Vec3, instead: Vec3, own: bool) -> Glow {
    Glow {
        shape: GlowShape::Cone(way, FLASHLIGHT_EDGE),
        margin: 20.0,
        limit: 1.5,
        own,
        instead: Some(instead),
        ..Glow::point(at, 1.5, Vec3::splat(FLASHLIGHT))
    }
}

/// A shot whose light is not gone yet.
#[derive(Debug, Clone, Copy)]
struct ShotLight {
    /// The number of who fired, 0 for the view model, and the attachment of the gun.
    gun: (u16, u8),
    at: Vec3,
    from: Vec3,
    scale: f32,
    fired: f64,
}

struct CachedSeqMeta {
    fps: f32,
    num_frames: usize,
    num_blends: usize,
    looping: bool,
    linearmovement: Vec3,
    events: Vec<MdlSeqEvent>,
}

fn sequence_metas(model: &StudioModel, bytes: &[u8]) -> Vec<CachedSeqMeta> {
    let linear = studio_sequence_linear_movements(bytes);
    let sequences = model.sequences.iter().enumerate();
    let metas = sequences.map(|(i, s)| CachedSeqMeta {
        fps: s.fps,
        num_frames: s.num_frames,
        num_blends: s.num_blends.max(1),
        looping: (s.flags & STUDIO_LOOPING) != 0,
        linearmovement: linear.get(i).copied().unwrap_or(Vec3::ZERO),
        events: s.events.clone(),
    });
    metas.collect()
}

/// The boxes of a studio model that `R_StudioCheckBBox` (`hw.dll` `0x101f1ab0`) puts together.
#[derive(Debug, Clone, Default)]
struct ModelBoxes {
    /// `bbmin`/`bbmax` of the header, else `min`/`max`, else 16 units to every side. It is not
    /// turned with the model.
    hull: (Vec3, Vec3),
    /// The box of each sequence, which is.
    sequences: Vec<(Vec3, Vec3)>,
}

impl ModelBoxes {
    fn parse(mdl: &[u8]) -> Option<Self> {
        let vec = |at: usize| -> Option<Vec3> {
            let f = |i: usize| {
                let bytes = mdl.get(at + 4 * i..at + 4 * i + 4)?.try_into().ok()?;
                Some(f32::from_le_bytes(bytes))
            };
            Some(Vec3::new(f(0)?, f(1)?, f(2)?))
        };
        let hull = if vec(112)? != Vec3::ZERO {
            (vec(112)?, vec(124)?)
        } else if vec(88)? != Vec3::ZERO {
            (vec(88)?, vec(100)?)
        } else {
            (Vec3::splat(-16.0), Vec3::splat(16.0))
        };
        let sequences = cs_assets::mdl::studio_sequence_motion_metas(mdl);
        Some(Self {
            hull,
            sequences: sequences.iter().map(|s| (s.bbmin, s.bbmax)).collect(),
        })
    }

    /// The box around the model in the world.
    fn placed(&self, r: &RenderEntity) -> (Vec3, Vec3) {
        let (mut mins, mut maxs) = (r.origin + self.hull.0, r.origin + self.hull.1);
        let sequence = usize::try_from(r.sequence)
            .ok()
            .and_then(|s| self.sequences.get(s))
            .or(self.sequences.first());
        if let Some(&(low, high)) = sequence {
            let turn = crate::render::scene::studio_matrix(r.origin, r.angles, 1.0);
            for corner in 0..8 {
                let pick = |axis: usize| {
                    if corner & (1 << axis) == 0 {
                        high[axis]
                    } else {
                        low[axis]
                    }
                };
                let at = turn.transform_point3(Vec3::new(pick(0), pick(1), pick(2)));
                mins = mins.min(at);
                maxs = maxs.max(at);
            }
        }
        (mins, maxs)
    }
}

/// The cameras of a frame, for the models that are not in the picture.
#[derive(Debug, Clone, Copy)]
struct StudioViews {
    /// The picture and the inset; `None` without the world.
    cameras: [Option<SidePlanes>; 2],
    /// The server is for one player.
    alone: bool,
}

impl StudioViews {
    /// The pictures the ball is in.
    fn see_ball(&self, center: Vec3, radius: f32) -> [bool; 2] {
        self.cameras
            .map(|camera| camera.is_some_and(|planes| planes.show_ball(center, radius)))
    }

    /// The pictures the box is in.
    fn see(&self, (mins, maxs): (Vec3, Vec3)) -> [bool; 2] {
        self.cameras.map(|camera| {
            camera.is_some_and(|planes| {
                if self.alone {
                    planes.box_ahead(mins, maxs)
                } else {
                    planes.show_box(mins, maxs)
                }
            })
        })
    }
}

/// `latched.prevframe`: the frame of the picture an entity was last drawn in.
#[derive(Debug, Clone, Copy, Default)]
struct DrawnFrame {
    /// [`cs_clientcore::entities::Latched::resets`] at that time.
    resets: u32,
    frame: f32,
}

/// The studio events that show a muzzle flash, with the attachment each uses.
fn muzzle_event_attachment(event: i32) -> Option<usize> {
    match event {
        5001 => Some(0),
        5011 => Some(1),
        5021 => Some(2),
        5031 => Some(3),
        _ => None,
    }
}

/// `R_MuzzleFlash` (`hw.dll` `0x101b3150`): the options number of a muzzle flash event as
/// `(sprite_path, scale)`. The units digit modulo 3 picks `muzzleflash1..3.spr`, the tens are the
/// scale in tenths, 0.5 when there are none.
pub fn parse_muzzleflash_options(options: &str) -> (&'static str, f32) {
    let raw = cs_clientcore::cvars::parse_float(options).clamp(0.0, 100_000.0) as i32;
    let scale = match raw / 10 {
        0 => 0.5,
        tens => (f64::from(tens) * 0.1) as f32,
    };
    (MUZZLEFLASH_SPRITES[(raw % 10 % 3) as usize], scale)
}

/// The clocks the events of the gun's animation run on.
#[derive(Debug, Clone, Copy)]
struct GunClock {
    /// The clock [`ViewmodelView::animtime`] is in.
    local: f32,
    /// The client time (`cl.time`), which follows the server's.
    client: f64,
    /// How long this frame lasted (`host_frametime`).
    frametime: f64,
    /// The client time moved since the last frame; without that no event plays.
    moved: bool,
    /// The clock the lights run on.
    now: f64,
}

/// `StudioEstimateFrame` (`hw.dll` `0x101f4190`) of the gun: the time in double precision, the
/// start of the animation in single.
fn gun_frame(client: f64, started: f32, fps: f32, num_frames: usize, looping: bool) -> f32 {
    let frame = (client - f64::from(started)).max(0.0) * f64::from(fps);
    let span = num_frames as f64 - 1.0;
    if !looping {
        frame.min(span - 0.001).max(0.0) as f32
    } else if num_frames > 1 {
        (frame - (frame / span).trunc() * span) as f32
    } else {
        frame as f32
    }
}

/// Whether the studio event at `event_frame` is due (`StudioClientEvents`, `hw.dll`
/// `0x101f1120`): it lies in the part of the sequence this frame's time step covered. While the
/// newest update is the one that started a non-looping sequence, everything up to `frame` counts.
fn studio_event_due(event_frame: i32, frame: f32, step: f64, sequence_just_started: bool) -> bool {
    let start = if sequence_just_started {
        -0.01
    } else {
        (f64::from(frame) - step) as f32
    };
    let at = event_frame as f32;
    at > start && at <= frame
}

/// Resolves a `ClCorpse` player model name (`"urban"`, `"leet"`, or full `"models/...mdl"`)
/// into a normalized VFS studio model path.
pub fn resolve_corpse_model_path(model: &str) -> Option<String> {
    let trimmed = model.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".mdl") {
        if lower.starts_with("models/") {
            Some(lower)
        } else {
            Some(format!("models/{lower}"))
        }
    } else if lower
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Some(format!("models/player/{lower}/{lower}.mdl"))
    } else {
        None
    }
}

/// Client-side 3rd-person player gait state matching `CGameStudioModelRenderer`
/// (`StudioEstimateGait` / `StudioProcessGait` / `StudioPlayerBlend`).
///
/// The default is a player that was never drawn. The game keeps this per player number and sets
/// it to zero only together with the whole client state (`hw.dll` `0x101a1ae0`, `0x101a2a50`): on
/// a map change, a connection and a disconnect. A new player in the slot, a respawn and a time
/// out of sight leave it as it is.
#[derive(Debug, Clone, Copy)]
pub struct PlayerGaitState {
    pub gait_frame: f32,
    pub gait_yaw: f32,
    pub gait_movement: f32,
    pub prev_gait_origin: Vec3,
    pub yaw_modifier: f32,
    pub last_gait_seq: i32,
    /// `cl_gaitestimation`: estimate movement from origin deltas (`true`) or take it from the
    /// entity velocity (`false`).
    pub estimate_from_origin: bool,
    /// `curstate.velocity` for the `cl_gaitestimation 0` path.
    pub entity_velocity: Vec3,
    /// `curstate.sequence`: from 101 on (the deaths) the legs follow the body at once.
    pub sequence: i32,
}

impl Default for PlayerGaitState {
    /// All zero: the first movement is the whole origin, and the legs of a player who stands
    /// still keep that direction, because their turning rate is 0 as well.
    fn default() -> Self {
        Self {
            yaw_modifier: 0.0,
            ..Self::new(Vec3::ZERO, 0.0, 0.0, 0)
        }
    }
}

impl PlayerGaitState {
    pub fn new(origin: Vec3, yaw: f32, gait_frame: f32, gait_seq: i32) -> Self {
        Self {
            gait_frame,
            gait_yaw: yaw,
            gait_movement: 0.0,
            prev_gait_origin: origin,
            yaw_modifier: 0.05,
            last_gait_seq: gait_seq,
            estimate_from_origin: true,
            entity_velocity: Vec3::ZERO,
            sequence: 0,
        }
    }

    /// The bone set-up (`client.dll` `0x1004bf00`), which comes after the step of the legs
    /// (`0x1004cc00`): a jump starts with its first frame. No other sequence starts anew.
    fn enter_gait(&mut self, gait_seq: i32) {
        if gait_seq == GAIT_JUMP && self.last_gait_seq != GAIT_JUMP {
            self.gait_frame = 0.0;
        }
        self.last_gait_seq = gait_seq;
    }
}

/// The leg sequence of a jump.
const GAIT_JUMP: i32 = 6;

/// Seconds in which a model's old sequence fades out (`client.dll` `0x1004bf00`, `0x10068ab0`).
const SEQUENCE_FADE: f32 = 0.2;

/// A number that changes from frame to frame, for the radius of a light (`RandomFloat` and
/// `RandomLong` in the retail game; any even spread will do).
fn frame_jitter(now: f64, salt: u16) -> u64 {
    ((now * 1000.0) as u64)
        .wrapping_mul(2_654_435_761)
        .wrapping_add(u64::from(salt))
        .wrapping_mul(40_503)
        >> 7
}

#[inline]
fn wrap_angle_180(mut a: f32) -> f32 {
    a %= 360.0;
    if a > 180.0 {
        a -= 360.0;
    } else if a < -180.0 {
        a += 360.0;
    }
    a
}

/// Port of `CGameStudioModelRenderer::StudioPlayerBlend` (`GameStudioModelRenderer.cpp`):
/// maps packed player pitch (`angles.x = -v_angle.x / 3`, range `±15°`) into `[0..=255]`
/// (`0` = looking up, `127` = level, `255` = looking down for CS 1.6 3x3 aim rows).
pub fn studio_player_blend(pitch_packed: f32) -> u8 {
    let range = (pitch_packed * 3.0).trunc();
    if range <= -45.0 {
        255
    } else if range >= 45.0 {
        0
    } else {
        ((45.0 - range) * 255.0 / 90.0) as u8
    }
}

/// Port of `CGameStudioModelRenderer::StudioEstimateGait` (`client.dll` `0x1004b7c0`): estimates
/// the movement, height included, and the leg heading `gait_yaw` from frame-to-frame origin deltas.
pub fn studio_estimate_gait(st: &mut PlayerGaitState, origin: Vec3, angles_y: f32, dt: f32) {
    let dt = dt.clamp(0.0, 1.0);
    if dt <= 0.0 {
        st.gait_movement = 0.0;
        return;
    }
    let mut est_vel;
    if st.estimate_from_origin {
        est_vel = origin - st.prev_gait_origin;
        st.prev_gait_origin = origin;
        st.gait_movement = est_vel.length();
        if st.gait_movement / dt < 5.0 {
            st.gait_movement = 0.0;
            est_vel.x = 0.0;
            est_vel.y = 0.0;
        }
    } else {
        // HLSDK `StudioEstimateGait`, `cl_gaitestimation 0`: `curstate.velocity * dt`.
        est_vel = st.entity_velocity;
        st.gait_movement = est_vel.length() * dt;
    }
    if st.sequence >= 101 {
        st.gait_yaw = angles_y;
    } else if est_vel.x == 0.0 && est_vel.y == 0.0 {
        let mut yaw_diff = wrap_angle_180(angles_y - st.gait_yaw);
        let yaw = yaw_diff;
        if yaw > -5.0 && yaw < 5.0 {
            st.yaw_modifier = 0.05;
        } else if !(-90.0..=90.0).contains(&yaw) {
            st.yaw_modifier = 3.5;
        }
        if dt < 0.25 {
            yaw_diff *= dt * st.yaw_modifier;
        } else {
            yaw_diff *= dt;
        }
        if yaw_diff.abs() < 0.1 {
            yaw_diff = 0.0;
        }
        st.gait_yaw = wrap_angle_180(st.gait_yaw + yaw_diff);
        st.gait_movement = 0.0;
    } else {
        st.gait_yaw = est_vel.y.atan2(est_vel.x).to_degrees().clamp(-180.0, 180.0);
    }
}

/// Default `urban.mdl` / CS 1.6 gait sequence metadata `(fps, num_frames, looping, linearmovement.x)`
/// used when VFS is absent in synthetic tests.
fn default_player_gait_seq(gait_seq: i32) -> (f32, usize, bool, f32) {
    match gait_seq {
        1 => (15.0, 61, true, 0.0),      // idle1
        2 => (10.0, 31, true, 0.0),      // crouch_idle
        3 => (30.0, 33, true, 64.0),     // walk
        4 => (60.0, 37, true, 150.0),    // run
        5 => (30.0, 31, true, 75.0),     // crouchrun
        6 | 7 => (30.0, 61, false, 0.0), // jump / longjump
        8 => (30.0, 51, true, 0.0),      // swim
        9 => (24.0, 61, true, 0.0),      // treadwater
        _ => (30.0, 32, true, 0.0),
    }
}

/// `client.dll` `0x1004aed0` and `0x1004ae50`: the leg heading, and how far the upper body is
/// turned and bent against it: the two blends `[yaw, pitch]`, and the yaw before it is turned
/// round. They run for every player, a dead one too.
fn studio_turn_body(
    st: &mut PlayerGaitState,
    origin: Vec3,
    angles: Vec3,
    dt: f32,
) -> ([u8; 2], f32) {
    studio_estimate_gait(st, origin, angles.y, dt);
    let mut yaw = wrap_angle_180(angles.y - st.gait_yaw);
    if st.gait_movement != 0.0 {
        if yaw > 120.0 {
            st.gait_yaw = wrap_angle_180(st.gait_yaw - 180.0);
            st.gait_movement = -st.gait_movement;
            yaw -= 180.0;
        } else if yaw < -120.0 {
            st.gait_yaw = wrap_angle_180(st.gait_yaw + 180.0);
            st.gait_movement = -st.gait_movement;
            yaw += 180.0;
        }
    }
    let turn = ((f64::from(yaw) / 90.0 * 128.0 + 127.0) as f32).clamp(0.0, 255.0);
    ([(255.0 - turn) as u8, studio_player_blend(angles.x)], turn)
}

/// Port of `CGameStudioModelRenderer::StudioProcessGait`: computes leg heading `gait_yaw`,
/// 9-way `[yaw_blend, pitch_blend]`, spine yaw controllers, and velocity-locked `gait_frame`.
/// It runs for every player; [`PlayerGaitState::enter_gait`] follows for those in the picture.
///
/// When `upper_num_blends == 9` (all retail CS 1.6 3x3 aim-grid player models), torso yaw+pitch
/// is driven via `blending[0..1]` and `controllers` stays neutral `[127; 4]` to prevent 2x torso
/// over-rotation; 1/2-blend HL1 `player.mdl` uses `controllers` spine twist.
#[allow(clippy::too_many_arguments)]
pub fn studio_process_gait_for_blends(
    st: &mut PlayerGaitState,
    origin: Vec3,
    angles: Vec3,
    gait_seq: i32,
    framerate: f32,
    dt: f32,
    seq_meta: Option<(f32, usize, bool, f32)>,
    upper_num_blends: usize,
) -> (f32, [u8; 2], [u8; 4], f32) {
    let dt = dt.clamp(0.0, 1.0);
    let (blending, turn) = studio_turn_body(st, origin, angles, dt);
    let (fps, num_frames, _, linear_x) =
        seq_meta.unwrap_or_else(|| default_player_gait_seq(gait_seq));

    let controllers = if upper_num_blends == 9 {
        [127, 127, 127, 127]
    } else {
        let spine_ctrl = turn as u8;
        [spine_ctrl, spine_ctrl, spine_ctrl, spine_ctrl]
    };

    let nf = num_frames.max(1);
    if linear_x > 0.0 {
        st.gait_frame += (st.gait_movement / linear_x) * (nf as f32);
    } else {
        st.gait_frame += framerate.max(0.0) * fps * dt;
    }

    // Every sequence starts again after its last frame, also one that does not loop.
    let span = nf as f32;
    st.gait_frame -= span * (st.gait_frame / span).trunc();
    if st.gait_frame < 0.0 {
        st.gait_frame += span;
    }

    (st.gait_yaw, blending, controllers, st.gait_frame)
}

/// Port of `CGameStudioModelRenderer::StudioProcessGait` (1/2-blend HL1 default controller mode).
pub fn studio_process_gait(
    st: &mut PlayerGaitState,
    origin: Vec3,
    angles: Vec3,
    gait_seq: i32,
    framerate: f32,
    dt: f32,
    seq_meta: Option<(f32, usize, bool, f32)>,
) -> (f32, [u8; 2], [u8; 4], f32) {
    let (yaw, blending, controllers, _) =
        studio_process_gait_for_blends(st, origin, angles, gait_seq, framerate, dt, seq_meta, 1);
    st.enter_gait(gait_seq);
    (yaw, blending, controllers, st.gait_frame)
}

/// Normalizes `.mdl` `5004` sound event paths (`\weapons\ak47_clipout.wav` or
/// `sound/weapons/ak47_clipout.wav` -> `weapons/ak47_clipout.wav`).
pub fn normalize_mdl_event_sound(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let stripped = replaced.trim_start_matches('/');
    let in_sound = stripped
        .get(..6)
        .is_some_and(|dir| dir.eq_ignore_ascii_case("sound/"));
    stripped[if in_sound { 6 } else { 0 }..].to_string()
}

/// Builds frames. Keeps what outlives one: the model registry, running beams, particles, dlights,
/// decals, player gait animation state, and the viewmodel animation + lag state.
pub struct ViewBuilder {
    models: ModelRegistry,
    /// The tables `models` was made of.
    models_of: Option<(
        BTreeMap<u16, cs_clientcore::PrecacheEntry>,
        Vec<String>,
        usize,
    )>,
    client_models: Vec<String>,
    brush_bounds: Vec<(Vec3, Vec3)>,
    fx_link: Rc<RefCell<FxLink>>,
    dlights: DLightPool,
    particles: ParticleSystem,
    beam_sys: BeamSystem,
    pending_decals: Vec<DecalSpawn>,
    lag_state: ViewModelLagState,
    refdef_state: RefdefState,
    /// The view a demo recorded for this frame: it is drawn instead of the one worked out here.
    recorded_camera: Option<RecordedCamera>,
    /// What a demo keeps of the last picture, and where its gun was.
    demo_picture: DemoRefParams,
    demo_gun: Vec3,
    chase_camera: ChaseCamera,
    /// The free overview map. The shell starts it from the overview file and moves it.
    pub map_camera: MapCamera,
    /// What lies on the overview map, and what of the HUD it has taken in: the deaths and the
    /// number of resets.
    map_list: MapList,
    map_deaths: BTreeMap<u8, f64>,
    map_resets: u32,
    /// Where each player was last in the picture.
    player_places: BTreeMap<u16, (Vec3, Vec3)>,
    /// Smoothed velocity of the player watched in-eye.
    watched_velocity: Vec3,
    /// The last move of that player.
    watched_move: Option<LastMove>,
    /// The client time of the previous frame (studio events cover the time in between).
    last_entity_time: Option<f64>,
    flash_rng: FxRandom,
    /// The number of frames of the rocket flare's sprite, once an entity had one.
    flare_frames: Option<u32>,
    flash_frames: [Option<i32>; MUZZLEFLASH_SPRITES.len()],
    player_gaits: HashMap<u16, PlayerGaitState>,
    /// Emptied together with `player_gaits`.
    drawn_frames: HashMap<u16, DrawnFrame>,
    /// The boxes of the models of `vm_seq_cache` that are in the game files.
    model_boxes: HashMap<String, ModelBoxes>,
    /// [`ClientEffects::cleared`] when `player_gaits` was last emptied.
    gaits_cleared: u32,
    vm_seq_cache: HashMap<String, Vec<CachedSeqMeta>>,
    hitbox_models: HashMap<String, Option<Arc<StudioModel>>>,
    /// This client draws the hitboxes itself, as they are turned: the server's upright boxes
    /// for clients that cannot are left out.
    draws_hitboxes: bool,
    palette: Option<[u8; 768]>,
    /// The client time the gun's animation started at.
    vm_started: f32,
    last_vm_seq: i32,
    last_vm_path: String,
    last_vm_animtime: f32,
    last_vm_gen: u64,
    vm_anim_gen: u64,
    last_vm_anim_path: String,
    vfs: Option<Vfs>,
    collision: Option<Arc<WorldCollision>>,
    bsp: Option<Arc<BspMap>>,
    face_rects: FaceRects,
    /// `sound/materials.txt`, for the texture type of bullet hits.
    materials: TextureTable,
    anim: Option<ViewAnimState>,
    last_viewmodel: i32,
    muzzle_flashes: Vec<ActiveMuzzleFlash>,
    shot_lights: Vec<ShotLight>,
    /// Flashbangs that burst a moment ago.
    bursts: Vec<(Vec3, f64)>,
    /// `TE_ELIGHT` and when it came: the original lights only models with them.
    told_elights: Vec<(DynamicLight, f64)>,
    /// `ViewInputs::traced` of this picture.
    traced: bool,
    /// How many players were posed for their attachments.
    #[cfg(test)]
    poses: usize,
    /// The beams of this picture.
    flashlights: Vec<Glow>,
    /// One bit for every player whose last shot was silenced.
    silenced: u32,
    /// The ends of the barrels of the view model in this picture, and the eye.
    gun_ends: Option<([Vec3; 4], Vec3)>,
    /// `EF_MUZZLEFLASH` on the gun: the next frame that runs its events lights it and clears this.
    gun_flash: bool,
    /// The own player had its flashlight on in the last picture.
    own_light: bool,
    /// The world and what is solid in it, no players, where the newest update has it. That is a
    /// little ahead of where it is drawn. The engine fills this list when the packets are read
    /// (`hw.dll` `0x101a4d50`), and the beam of the own flashlight, the lines of sight to glows,
    /// the shots and the chase cameras all meet these.
    solids: PmPhysEnts,
    /// The view angles the world was last drawn with, punch and roll included (`hw.dll`
    /// `0x1063eb94`).
    drawn_angles: Vec3,
    weather: Weather,
    /// Frames of the splash sprite, once it was read.
    splash_frames: Option<i32>,
    /// The leaves seen from the leaf the eye was in.
    pvs: Option<(usize, Rc<Vec<bool>>)>,
    grass: GrassField,
    grass_rng: FxRandom,
    wall_puffs: Vec<ActiveWallPuff>,
    puff_wind: WallPuffWind,
    puff_rng: FxRandom,
    puff_clock: f64,
    /// [`cs_clientcore::tempents::TempEnts::steps`] of the next picture.
    pub effect_steps: u32,
    /// The list of the connection's effects while the walls are hit; its own only in tests.
    smoke_list: SmokeList,
    /// The view model's attachments when it was last drawn (`ClientEffects::gun_attachments`).
    gun_attachments: Option<[Vec3; 4]>,
    /// Every player as it was last drawn, and the clock of its animation then.
    last_drawn_players: HashMap<u16, (RenderEntity, f32)>,
    /// `max_smokepuffs`: no more puffs than this in a second.
    max_smokepuffs: usize,
    // Persistent scratch buffers reused across frames (zero steady-state heap allocations).
    /// `(origin, quad scale)`: 20 for a player, 12 for a hostage.
    shadow_origins_scratch: Vec<(Vec3, f32, [bool; 2])>,
    player_model_handles: [Option<ModelHandle>; 32],
    player_model_extra: Vec<(u8, ModelHandle)>,
    player_model_path_buf: String,
    vm_path_scratch: String,
    vm_key_scratch: String,
    pmodel_short_cache: HashMap<ModelHandle, Option<String>>,
    /// `cl_gaitestimation`, refreshed each frame from the console variables.
    gait_estimation: bool,
    /// `cl_entity_t.mouth.mouthopen` per entity number (audio-thread lip sync), see
    /// [`ViewBuilder::set_entity_mouths`].
    entity_mouths: Vec<u8>,
    /// Players (0-based) whose voice sounds; [`ViewBuilder::set_talking_players`].
    talking_players: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
struct ViewCvarSnapshot {
    cl_minmodels: bool,
    cl_min_ct: i32,
    cl_min_t: i32,
    cl_shadows: bool,
    spec_xray: bool,
    cl_waterdist: f32,
    cl_vsmoothing: f32,
    /// `scr_ofsx`, `scr_ofsy`, `scr_ofsz`.
    scr_ofs: Vec3,
    cl_chasedist: f32,
    /// `spec_autodirector_internal`: the auto director places the chase camera.
    director: bool,
}

impl Default for ViewCvarSnapshot {
    fn default() -> Self {
        Self {
            cl_minmodels: false,
            cl_min_ct: 2,
            cl_min_t: 1,
            cl_shadows: true,
            spec_xray: false,
            cl_waterdist: 4.0,
            cl_vsmoothing: 0.05,
            scr_ofs: Vec3::ZERO,
            cl_chasedist: crate::chase_camera::DEFAULT_CHASE_DISTANCE,
            director: true,
        }
    }
}

impl ViewCvarSnapshot {
    fn from_cvars(cvars: Option<&ClientCvars>) -> Self {
        match cvars {
            Some(c) => Self {
                cl_minmodels: c.float("cl_minmodels") != 0.0,
                cl_min_ct: c.float("cl_min_ct") as i32,
                cl_min_t: c.float("cl_min_t") as i32,
                cl_shadows: c.float("cl_shadows") != 0.0,
                spec_xray: c.float("spec_xray") != 0.0,
                cl_waterdist: c.float("cl_waterdist"),
                cl_vsmoothing: c.float("cl_vsmoothing"),
                scr_ofs: Vec3::new(
                    c.float("scr_ofsx"),
                    c.float("scr_ofsy"),
                    c.float("scr_ofsz"),
                ),
                cl_chasedist: c.float("cl_chasedist"),
                director: c.float("spec_autodirector_internal") != 0.0,
            },
            None => Self::default(),
        }
    }
}

/// How many puffs and shells the viewer's settings allow.
#[derive(Debug, Clone, Copy)]
struct EffectLimits {
    max_smokepuffs: usize,
    max_shells: usize,
    fastsprites: u8,
}

impl EffectLimits {
    fn from_cvars(cvars: &ClientCvars) -> Self {
        Self {
            max_smokepuffs: cvars.float("max_smokepuffs").max(0.0) as usize,
            max_shells: cvars.float("max_shells").max(0.0) as usize,
            fastsprites: cvars.float("fastsprites").clamp(0.0, 2.0) as u8,
        }
    }

    fn apply(self, fx: &mut cs_clientcore::ClientEffects) {
        fx.set_smoke_cvars(self.max_smokepuffs, self.fastsprites);
        fx.max_shells = self.max_shells;
    }
}

#[derive(Debug, Clone, Copy)]
struct ClientDataSnapshot {
    origin: Vec3,
    view_ofs: Vec3,
    velocity: Vec3,
    punchangle: Vec3,
    /// The field of view of the world and of the HUD.
    fov: f32,
    hud_fov: i32,
    weaponanim: i32,
    viewmodel: i32,
    alive: bool,
    dead: bool,
    has_health: bool,
    observer_mode: i32,
    observed_target: u8,
    /// `iuser3` of an observer: after its death the entity that killed it.
    second_target: i32,
    /// `PLAYER_HOLDING_SHIELD` in `iuser3`.
    holding_shield: bool,
    onground: bool,
    waterlevel: i32,
    /// `pushmsec`: a mover carries the player.
    pushmsec: i32,
}

/// A colour of the game's palette, or of the built-in one without game files.
fn palette_color(palette: Option<&[u8; 768]>, index: u8) -> [u8; 3] {
    match palette {
        Some(pal) => {
            let base = usize::from(index) * 3;
            [pal[base], pal[base + 1], pal[base + 2]]
        }
        None => goldsrc_palette_rgb(index),
    }
}

/// What the view set-up takes from the server's `svc_newmovevars`, and the game's size.
#[derive(Debug, Clone, Copy)]
struct ServerView {
    rollangle: f32,
    rollspeed: f32,
    wave_height: f32,
    gravity: f32,
    multiplayer: bool,
    max_clients: u8,
}

impl ServerView {
    fn new(
        movevars: Option<&cs_proto48::messages::MoveVarsMsg>,
        inputs: &ViewInputs,
        max_clients: u8,
    ) -> Self {
        let multiplayer = max_clients > 1;
        movevars.map_or(
            Self {
                rollangle: inputs.cl_rollangle,
                rollspeed: inputs.cl_rollspeed,
                wave_height: 0.0,
                gravity: 800.0,
                multiplayer,
                max_clients,
            },
            |m| Self {
                rollangle: m.rollangle,
                rollspeed: m.rollspeed,
                wave_height: m.wave_height,
                gravity: m.gravity,
                multiplayer,
                max_clients,
            },
        )
    }
}

/// A non-solid brush entity that fills its volume with a content type (`func_water`, ...).
struct LiquidBrush {
    submodel: usize,
    origin: Vec3,
    contents: i32,
    /// `scale`: the wave height.
    wave: f32,
}

/// `PM_PointContents` over the world and the liquid brush entities.
fn view_point_contents(world: &WorldCollision, liquids: &[LiquidBrush], p: Vec3) -> i32 {
    let contents = world.point_contents(p, Hull::Point);
    if contents == CONTENTS_SOLID {
        return contents;
    }
    liquid_at(world, liquids, p).map_or(contents, |l| l.contents)
}

fn liquid_at<'a>(
    world: &WorldCollision,
    liquids: &'a [LiquidBrush],
    p: Vec3,
) -> Option<&'a LiquidBrush> {
    liquids.iter().find(|l| {
        world.model_point_contents(l.submodel, l.origin, p, Hull::Point) != CONTENTS_EMPTY
    })
}

impl ClientDataSnapshot {
    fn from_cd(cd: &cs_proto48::delta::GoldSrcClientData) -> Self {
        Self {
            origin: cd.origin,
            view_ofs: cd.view_ofs,
            velocity: cd.velocity,
            punchangle: cd.punchangle,
            fov: cd.fov,
            hud_fov: cd.fov as i32,
            weaponanim: cd.weaponanim,
            viewmodel: cd.viewmodel,
            alive: is_client_alive(cd),
            dead: cd.deadflag != 0 || cd.health <= 0.0,
            has_health: cd.health > 0.0,
            observer_mode: cd.iuser1,
            observed_target: u8::try_from(cd.iuser2.max(0)).unwrap_or(0),
            second_target: cd.iuser3,
            holding_shield: (cd.iuser3 & cs_clientcore::weapons_predict::PLAYER_HOLDING_SHIELD)
                != 0,
            onground: cd.flags & FL_ONGROUND != 0,
            waterlevel: cd.waterlevel,
            pushmsec: cd.pushmsec,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PredictionSnapshot {
    predicted: bool,
    simorg: Vec3,
    viewheight: Vec3,
    simvel: Vec3,
    punchangle: Vec3,
    onground: i32,
    waterlevel: i32,
    weapon_anim: i32,
    weapon_viewmodel: i32,
    weapon_id: i32,
    holding_shield: bool,
    standing_on: Option<u16>,
    carried: Vec3,
    idealpitch: f32,
}

impl PredictionSnapshot {
    /// The player where this picture draws him, and the rest after his last command.
    fn of(predictor: &Predictor) -> Self {
        let drawn = predictor.drawn();
        Self {
            simorg: drawn.simorg,
            viewheight: drawn.viewheight,
            simvel: drawn.simvel,
            punchangle: drawn.punchangle,
            carried: drawn.carried,
            ..Self::from_prediction(predictor.prediction())
        }
    }

    fn from_prediction(p: &Prediction) -> Self {
        Self {
            predicted: p.predicted,
            simorg: p.simorg,
            viewheight: p.viewheight,
            simvel: p.simvel,
            punchangle: p.punchangle,
            onground: p.onground,
            waterlevel: p.waterlevel,
            weapon_anim: p.weapon.weaponanim,
            weapon_viewmodel: p.weapon.viewmodel,
            weapon_id: p.weapon.weapon_id,
            holding_shield: p.holding_shield,
            standing_on: p.standing_on(),
            carried: Vec3::ZERO,
            idealpitch: p.idealpitch,
        }
    }
}

const VOICE_ICON_SPRITE: &str = "sprites/voiceicon.spr";

fn register_client_model_slot(client_models: &mut Vec<String>, path: &str) -> Option<usize> {
    if let Some(slot) = client_models.iter().position(|p| p == path) {
        return Some(slot);
    }
    if client_models.len() >= 256 {
        return None;
    }
    client_models.push(path.to_string());
    Some(client_models.len() - 1)
}

fn resolve_eye_and_vm(
    cd: Option<ClientDataSnapshot>,
    prediction: Option<PredictionSnapshot>,
) -> (Vec3, Vec3, f32, bool, i32, i32, i32) {
    match cd {
        Some(cd) => {
            let alive = cd.alive;
            let observer_mode = cd.observer_mode;
            let (pred_eye, pred_punch, pred_anim, pred_vm) = match prediction {
                Some(p) if p.predicted && alive && observer_mode == 0 => (
                    p.simorg + p.viewheight,
                    p.punchangle,
                    p.weapon_anim,
                    if p.weapon_viewmodel > 0 {
                        p.weapon_viewmodel
                    } else {
                        cd.viewmodel
                    },
                ),
                Some(p) if p.predicted => (
                    p.simorg + p.viewheight,
                    p.punchangle,
                    cd.weaponanim,
                    cd.viewmodel,
                ),
                _ => (
                    cd.origin + cd.view_ofs,
                    cd.punchangle,
                    cd.weaponanim,
                    cd.viewmodel,
                ),
            };
            (
                pred_eye,
                pred_punch,
                cd.fov,
                alive,
                observer_mode,
                pred_anim,
                pred_vm,
            )
        }
        None => (Vec3::ZERO, Vec3::ZERO, 0.0, false, 0, 0, 0),
    }
}

impl Default for ViewBuilder {
    fn default() -> Self {
        Self::new()
    }
}

const FL_ONGROUND: u32 = 1 << 9;
const FL_SPECTATOR: u32 = 1 << 12;
const WEAPON_SUIT_BIT: u32 = 1 << 31;

#[derive(Debug, Clone, PartialEq, Eq)]
enum SpecXrayPolicy {
    Disabled,
    AllTeams,
    TeamOnly(String),
}

impl SpecXrayPolicy {
    fn allows(&self, team: &str, team_id: i16) -> bool {
        let norm = normalize_player_team(team, team_id);
        match self {
            Self::Disabled => false,
            Self::AllTeams => matches!(norm, Some("CT" | "TERRORIST")),
            Self::TeamOnly(own) => norm.is_some_and(|t| t == own),
        }
    }
}

/// The hit callback of the wall-puff smoke (`client.dll` `sub_10002DC0`): with `d` the unit
/// velocity and `n` the plane normal, the new velocity is `(d x n) x n` times
/// `min(speed, 2000) * 1.5`, the surface-tangent part of the old direction reversed.
fn wall_puff_hit_velocity(vel: Vec3, normal: Vec3) -> Vec3 {
    let speed = vel.length();
    let dir = if speed == 0.0 {
        Vec3::ZERO
    } else {
        vel / speed
    };
    dir.cross(normal).cross(normal) * (speed.min(2000.0) * 1.5)
}

fn normalize_player_team(team: &str, team_id: i16) -> Option<&'static str> {
    if team.eq_ignore_ascii_case("CT") {
        Some("CT")
    } else if team.eq_ignore_ascii_case("TERRORIST") {
        Some("TERRORIST")
    } else if team.eq_ignore_ascii_case("SPECTATOR") {
        Some("SPECTATOR")
    } else if !team.is_empty() {
        None
    } else {
        match team_id {
            1 => Some("TERRORIST"),
            2 => Some("CT"),
            3 => Some("SPECTATOR"),
            _ => None,
        }
    }
}

fn evaluate_spec_xray_policy(
    enabled: bool,
    is_demo: bool,
    alive: bool,
    observer_mode: i32,
    local_number: Option<u16>,
    fx: &ClientEffects,
) -> SpecXrayPolicy {
    if !enabled {
        return SpecXrayPolicy::Disabled;
    }
    if is_demo {
        return SpecXrayPolicy::AllTeams;
    }
    // Strict anti-cheat gate: NEVER render X-Ray while local player is alive or not observing.
    if alive || observer_mode == 0 {
        return SpecXrayPolicy::Disabled;
    }
    let Some(local_id) = local_number.and_then(|n| u8::try_from(n).ok()) else {
        return SpecXrayPolicy::Disabled;
    };
    let local_team = fx
        .hud
        .players
        .get(&local_id)
        .and_then(|s| normalize_player_team(&s.team, s.team_id));
    match local_team {
        Some("SPECTATOR") => SpecXrayPolicy::AllTeams,
        Some(team @ ("CT" | "TERRORIST")) => {
            let (forcecam, forcechasecam, fadetoblack) = fx.hud.force_cam.unwrap_or((0, 0, 0));
            if fadetoblack != 0 {
                SpecXrayPolicy::Disabled
            } else if forcecam != 0 || forcechasecam != 0 {
                SpecXrayPolicy::TeamOnly(team.to_string())
            } else {
                SpecXrayPolicy::AllTeams
            }
        }
        _ => SpecXrayPolicy::Disabled,
    }
}

fn weapon_short_from_pmodel(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next()?;
    let stem = file.strip_prefix("p_")?.strip_suffix(".mdl")?;
    let mapped = match stem {
        "mp5" => "mp5navy",
        other => other,
    };
    Some(mapped.to_string())
}

/// Resolve the forced player studio model path when `cl_minmodels != 0` from `TeamInfo` /
/// `ScoreAttrib` VIP bit and `cl_min_ct` / `cl_min_t` indices (`client.dll` `0x10105f08` table).
pub fn resolve_minmodel_path(
    team: &str,
    team_id: i16,
    attrib: u8,
    cl_min_ct: i32,
    cl_min_t: i32,
) -> Option<&'static str> {
    const SCORE_STATUS_VIP: u8 = 4;
    let is_t = team.eq_ignore_ascii_case("TERRORIST") || (team.is_empty() && team_id == 1);
    let is_ct = team.eq_ignore_ascii_case("CT") || (team.is_empty() && team_id == 2);
    if is_t {
        Some(match cl_min_t {
            5 => "models/player/guerilla/guerilla.mdl",
            6 => "models/player/arctic/arctic.mdl",
            8 => "models/player/terror/terror.mdl",
            11 => "models/player/militia/militia.mdl",
            _ => "models/player/leet/leet.mdl",
        })
    } else if is_ct {
        if (attrib & SCORE_STATUS_VIP) != 0 {
            return Some("models/player/vip/vip.mdl");
        }
        Some(match cl_min_ct {
            3 => "models/player/vip/vip.mdl",
            4 => "models/player/gsg9/gsg9.mdl",
            7 => "models/player/sas/sas.mdl",
            9 => "models/player/urban/urban.mdl",
            10 => "models/player/spetsnaz/spetsnaz.mdl",
            _ => "models/player/gign/gign.mdl",
        })
    } else {
        None
    }
}

/// GoldSrc `UpdateClientData` leaves `cd.deadflag == 0` and `cd.health == 100.0` while a
/// joining player sits on the intro camera, marking them with `FL_SPECTATOR` (`1 << 12`)
/// and omitting the HEV suit bit (`1 << WEAPON_SUIT`, bit 31). Observers set `cd.iuser1 != 0`.
pub(crate) fn is_client_alive(cd: &cs_proto48::delta::GoldSrcClientData) -> bool {
    cd.deadflag == 0
        && cd.health > 0.0
        && (cd.flags & FL_SPECTATOR) == 0
        && cd.iuser1 == 0
        && (cd.weapons & WEAPON_SUIT_BIT) != 0
}

impl ViewBuilder {
    /// Takes over the solid things of the newest update.
    fn take_solids(&mut self, frames: &cs_clientcore::ClientFrames, precache: &PrecacheTables) {
        if let Some(frame) = frames.current_frame() {
            let world = self.collision.as_deref();
            self.solids = solid_entities(&frames.entities, precache, frame, world);
        }
    }

    /// The trace that keeps a chase camera in front of walls (`client.dll` `0x1006c510`): what is
    /// not a `SOLID_BSP` is passed, unless the camera would be less than a unit behind it.
    fn chase_trace(&self, from: Vec3, to: Vec3) -> ChaseTrace {
        let Some(world) = self.collision.as_deref() else {
            return ChaseTrace {
                end: to,
                normal: Vec3::ZERO,
            };
        };
        let ents = self.solids.physents_slice();
        let trace =
            |from, passed| player_trace(world, ents, from, to, POINT_HULL, PM_NORMAL, passed);
        let mut hit = trace(from, -1);
        for _ in 1..8 {
            let wall = |pe: cs_pm::physent::PhysEntView| pe.solid == SOLID_BSP;
            if hit.ent <= 0
                || self.solids.physent(hit.ent).is_none_or(wall)
                || hit.endpos.distance(to) < 1.0
            {
                break;
            }
            hit = trace(hit.endpos, hit.ent);
        }
        ChaseTrace {
            end: hit.endpos,
            normal: hit.plane_normal,
        }
    }

    /// The chase camera on another player: the auto director's, or the plain one, which looks
    /// along `steer` or, without it, where the player looks.
    fn chase_view(
        &mut self,
        target: &VisibleEntity,
        steer: Option<Vec3>,
        director: bool,
        distance: f32,
        frametime: f32,
    ) -> (Vec3, Vec3) {
        let finite = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
        let target = ChaseTarget {
            origin: finite(target.origin),
            angles: finite(target.angles),
            player: target.kind == EntityKind::Player,
            solid: target.state.solid != 0,
        };
        let mut camera = std::mem::take(&mut self.chase_camera);
        let trace = |from, to| self.chase_trace(from, to);
        let view = if director {
            camera.directed(&target, frametime, trace)
        } else {
            camera.plain(&target, steer, distance, trace)
        };
        self.chase_camera = camera;
        view
    }

    /// Fills the list of the overview map: the dead when their message comes (`client.dll`
    /// `0x10054b00`), and for a spectator with every picture the solid players, bombs and hostages
    /// in it (`HUD_AddEntity` `0x100488d0`, `0x10054770`). A reset of the HUD empties it
    /// (`0x10057ca0`).
    fn map_list_frame(
        &mut self,
        entities: &[VisibleEntity],
        hud: &HudState,
        spectating: bool,
        now: f64,
    ) {
        if self.map_resets != hud.hud_resets {
            self.map_resets = hud.hud_resets;
            self.map_list.clear();
        }
        let placed = || entities.iter().filter(|e| e.origin.is_finite());
        for e in placed() {
            if e.kind == EntityKind::Player {
                self.player_places.insert(e.number, (e.origin, e.angles));
            }
            self.map_list.follow(e.number, e.origin, e.angles);
        }
        let mut deaths: Vec<_> = hud
            .died
            .iter()
            .filter(|&(number, at)| self.map_deaths.get(number) != Some(at))
            .collect();
        deaths.sort_by(|a, b| a.1.total_cmp(b.1));
        for (&number, &at) in deaths {
            let number = u16::from(number);
            if let Some(&(origin, angles)) = self.player_places.get(&number) {
                let icon = MapIcon {
                    sprite: MapSprite::Dead,
                    origin,
                    angles,
                    player: Some(number),
                };
                self.map_list.add(number, icon, at + DEAD_ICON_SECONDS);
            }
        }
        if self.map_deaths != hud.died {
            self.map_deaths.clone_from(&hud.died);
        }
        if !spectating {
            return;
        }
        let names = &self.fx_link.borrow().names;
        for e in placed() {
            let (sprite, player) = match e.kind {
                EntityKind::Player if e.state.solid != 0 => {
                    let info = u8::try_from(e.number)
                        .ok()
                        .and_then(|n| hud.players.get(&n));
                    let sprite = info.map_or(MapSprite::Player, |p| {
                        MapSprite::of_player(&p.team, p.attrib)
                    });
                    (sprite, Some(e.number))
                }
                EntityKind::Normal => {
                    let model = names.get(&e.modelindex).map(String::as_str);
                    let Some(sprite) = model.and_then(MapSprite::of_model) else {
                        continue;
                    };
                    (sprite, None)
                }
                _ => continue,
            };
            let icon = MapIcon {
                sprite,
                origin: e.origin,
                angles: e.angles,
                player,
            };
            self.map_list.add(e.number, icon, now - 1.0);
        }
    }

    pub fn new() -> Self {
        Self {
            models: ModelRegistry::default(),
            models_of: None,
            client_models: Vec::new(),
            brush_bounds: Vec::new(),
            fx_link: Rc::default(),
            dlights: DLightPool::default(),
            particles: ParticleSystem::new(),
            beam_sys: BeamSystem::new(),
            pending_decals: Vec::new(),
            lag_state: ViewModelLagState::default(),
            refdef_state: RefdefState::default(),
            recorded_camera: None,
            demo_picture: DemoRefParams::default(),
            demo_gun: Vec3::ZERO,
            chase_camera: ChaseCamera::default(),
            map_camera: MapCamera::default(),
            map_list: MapList::default(),
            map_deaths: BTreeMap::new(),
            map_resets: 0,
            player_places: BTreeMap::new(),
            watched_velocity: Vec3::ZERO,
            watched_move: None,
            last_entity_time: None,
            flash_rng: FxRandom::default(),
            flare_frames: None,
            flash_frames: [None; MUZZLEFLASH_SPRITES.len()],
            player_gaits: HashMap::new(),
            drawn_frames: HashMap::new(),
            model_boxes: HashMap::new(),
            gaits_cleared: 0,
            vm_seq_cache: HashMap::new(),
            hitbox_models: HashMap::new(),
            draws_hitboxes: false,
            palette: None,
            vm_started: 0.0,
            last_vm_seq: -1,
            last_vm_path: String::new(),
            last_vm_animtime: -1.0,
            last_vm_gen: 0,
            vm_anim_gen: 0,
            last_vm_anim_path: String::new(),
            vfs: None,
            collision: None,
            bsp: None,
            face_rects: FaceRects::default(),
            materials: TextureTable::default(),
            anim: None,
            last_viewmodel: -1,
            muzzle_flashes: Vec::new(),
            shot_lights: Vec::new(),
            bursts: Vec::new(),
            told_elights: Vec::new(),
            traced: false,
            #[cfg(test)]
            poses: 0,
            flashlights: Vec::new(),
            silenced: 0,
            gun_ends: None,
            gun_flash: false,
            own_light: false,
            solids: PmPhysEnts::default(),
            drawn_angles: Vec3::ZERO,
            weather: Weather::default(),
            splash_frames: None,
            pvs: None,
            grass: GrassField::default(),
            grass_rng: FxRandom::new(0x6A55_0F1E),
            wall_puffs: Vec::new(),
            puff_wind: WallPuffWind::default(),
            puff_rng: FxRandom::new(0x57A1_1B0F),
            puff_clock: 0.0,
            effect_steps: 1,
            smoke_list: SmokeList::default(),
            gun_attachments: None,
            last_drawn_players: HashMap::new(),
            max_smokepuffs: 120,
            shadow_origins_scratch: Vec::new(),
            player_model_handles: [None; 32],
            player_model_extra: Vec::new(),
            player_model_path_buf: String::new(),
            vm_path_scratch: String::new(),
            vm_key_scratch: String::new(),
            pmodel_short_cache: HashMap::new(),
            gait_estimation: true,
            entity_mouths: Vec::new(),
            talking_players: Vec::new(),
        }
    }

    /// Provide world collision and VFS so client view building can trace flashlights, load
    /// `gfx/palette.lmp`, and read studio animation events.
    pub fn set_world_context(&mut self, collision: Option<Arc<WorldCollision>>, vfs: Option<Vfs>) {
        self.collision = collision;
        self.solids = PmPhysEnts::default();
        self.solids
            .push_physent(world_physent(self.collision.as_deref()));
        self.materials = vfs
            .as_ref()
            .and_then(|v| v.read_bytes("sound/materials.txt").ok())
            .map(|txt| TextureTable::parse(&txt))
            .unwrap_or_default();
        self.palette = vfs
            .as_ref()
            .and_then(|v| v.read_bytes("gfx/palette.lmp").ok())
            .and_then(|bytes| bytes.get(..768).and_then(|s| <[u8; 768]>::try_from(s).ok()));
        let colors = self.palette.iter().flat_map(|p| p.as_chunks().0);
        self.particles.set_palette(colors.copied().collect());
        self.vfs = vfs;
        self.last_drawn_players.clear();
        self.flare_frames = None;
        self.vm_seq_cache.clear();
        self.model_boxes.clear();
        self.hitbox_models.clear();
    }

    fn resolve_palette_color(&self, index: u8) -> [u8; 3] {
        palette_color(self.palette.as_ref(), index)
    }

    pub fn set_map_bsp(&mut self, bsp: Option<Arc<BspMap>>) {
        self.face_rects = bsp.as_ref().map(|b| b.face_rects()).unwrap_or_default();
        self.bsp = bsp;
    }

    pub fn map_bsp(&self) -> Option<&Arc<BspMap>> {
        self.bsp.as_ref()
    }

    /// What a [`MapFxWorld`] reads of this view.
    pub fn fx_link(&self) -> Rc<RefCell<FxLink>> {
        Rc::clone(&self.fx_link)
    }

    /// Reads the sprites of the effects while the map loads: the first explosion of a round
    /// would read its own in the middle of a picture.
    pub fn warm_effect_sprites(&self, vfs: &Vfs, sprites: &[&str]) {
        let models = &mut self.fx_link.borrow_mut().models;
        for path in sprites {
            let model = || FxModel::load(Some(vfs), path);
            models.entry(path.to_string()).or_insert_with(model);
        }
    }

    /// Current resolved model registry.
    pub fn models(&self) -> &ModelRegistry {
        &self.models
    }

    /// Starts the random numbers of the grass, the puffs, the flashes and the particles from
    /// `seed` ([`cs_clientcore::tempents::fresh_seed`]). Without it every start of the program
    /// grows the same tufts on the same way through a map, which the original never does.
    pub fn seed_effects(&mut self, seed: u64) {
        let mut state = FxRandom::new(seed);
        let mut next = || (u64::from(state.next_u32()) << 32) | u64::from(state.next_u32());
        self.flash_rng = FxRandom::new(next());
        self.grass_rng = FxRandom::new(next());
        self.puff_rng = FxRandom::new(next());
        self.particles.seed(next());
    }

    /// Drops per-map scene state on map change (`changelevel`).
    pub fn reset_map(&mut self) {
        self.dlights.clear();
        self.particles.clear();
        self.beam_sys.clear();
        self.pending_decals.clear();
        self.bsp = None;
        self.lag_state.reset();
        self.refdef_state.reset();
        self.watched_velocity = Vec3::ZERO;
        self.last_entity_time = None;
        self.player_gaits.clear();
        self.drawn_frames.clear();
        self.hitbox_models.clear();
        self.client_models.clear();
        self.anim = None;
        self.last_viewmodel = -1;
        self.vm_started = 0.0;
        self.last_vm_seq = -1;
        self.last_vm_path.clear();
        self.last_vm_animtime = -1.0;
        self.last_vm_gen = 0;
        self.vm_anim_gen = 0;
        self.last_vm_anim_path.clear();
        self.muzzle_flashes.clear();
        self.shot_lights.clear();
        self.bursts.clear();
        self.told_elights.clear();
        self.flashlights.clear();
        self.gun_flash = false;
        self.own_light = false;
        self.drawn_angles = Vec3::ZERO;
        self.weather.clear();
        self.pvs = None;
        self.fx_link.borrow_mut().seen = None;
        self.grass.clear();
        self.wall_puffs.clear();
        self.smoke_list = SmokeList::default();
        self.models_of = None;
        self.pmodel_short_cache.clear();
    }

    /// The submodel bounds of the loaded map, for the translucent sort centres.
    pub fn set_map_bounds(&mut self, collision: Option<&WorldCollision>) {
        self.brush_bounds = collision.map_or_else(Vec::new, |c| {
            (0..c.model_count())
                .filter_map(|m| c.model_bounds(m))
                .collect()
        });
        self.models_of = None;
    }

    fn ensure_registry(&mut self, precache: &cs_clientcore::PrecacheTables) -> bool {
        if let Some((models, client_models, brushes)) = &self.models_of
            && *models == precache.models
            && *client_models == self.client_models
            && *brushes == self.brush_bounds.len()
            && !self.models.is_empty()
        {
            return false;
        }
        self.models_of = Some((
            precache.models.clone(),
            self.client_models.clone(),
            self.brush_bounds.len(),
        ));
        let mut names: Vec<String> = vec![String::new(); usize::from(CLIENT_MODEL_BASE)];
        for (&i, e) in &precache.models {
            if usize::from(i) < names.len() {
                names[usize::from(i)] = e.name.clone();
            }
        }
        names.extend(self.client_models.iter().cloned());
        let mut registry = ModelRegistry::from_precache(&names);
        registry.set_brush_bounds(&self.brush_bounds);
        self.models = registry;
        self.pmodel_short_cache.clear();
        self.fx_link.borrow_mut().names = precache
            .models
            .iter()
            .map(|(i, e)| (*i, e.name.clone()))
            .collect();
        true
    }

    /// The handle of a model a temp entity names; models the client loads itself get a slot
    /// past the server's table (the registry is rebuilt on the next frame).
    fn handle_of(&mut self, model: &ModelRef) -> Option<ModelHandle> {
        match model {
            ModelRef::None => None,
            ModelRef::Precached(i) => self.models.resolve(i32::from(*i)),
            ModelRef::Client(path) => self.client_handle(path),
        }
    }

    /// The handle of a model file the client loads by itself (a player's model by the userinfo
    /// `model`, the shells): a slot past the server's table. `None` the first time; the
    /// registry is rebuilt at the start of the next frame.
    fn client_handle(&mut self, path: &str) -> Option<ModelHandle> {
        let slot = register_client_model_slot(&mut self.client_models, path)?;
        self.models
            .resolve(i32::from(CLIENT_MODEL_BASE) + slot as i32)
    }

    fn player_model_handle(&self, slot: u8) -> Option<ModelHandle> {
        let idx = usize::from(slot);
        if idx < self.player_model_handles.len() {
            self.player_model_handles[idx]
        } else {
            self.player_model_extra
                .iter()
                .find(|&&(s, _)| s == slot)
                .map(|&(_, h)| h)
        }
    }

    /// Chooses the models of the dead bodies that came since the last frame (client.dll
    /// `0x1004f420`): with `cl_minmodels` that of the team.
    fn choose_corpse_models(&mut self, fx: &mut ClientEffects, cvars: ViewCvarSnapshot) {
        let players = &fx.hud.players;
        for corpse in fx.tempents.corpses_mut().filter(|c| c.path.is_none()) {
            let path = if cvars.cl_minmodels {
                let attrib = players.get(&corpse.player_id).map_or(0, |p| p.attrib);
                let (ct, t) = (cvars.cl_min_ct, cvars.cl_min_t);
                let of_team = resolve_minmodel_path("", i16::from(corpse.team), attrib, ct, t);
                Some(of_team.unwrap_or("models/player.mdl").to_string())
            } else {
                resolve_corpse_model_path(&corpse.model)
            };
            let path = path.unwrap_or_default();
            if !path.is_empty() {
                let _ = register_client_model_slot(&mut self.client_models, &path);
            }
            corpse.path = Some(path);
        }
    }

    /// Resolves per-player studio models from userinfo `model`, `cl_minmodels`,
    /// and client muzzleflash sprites into the model registry with zero steady-state allocs.
    fn resolve_player_model_handles(
        &mut self,
        userinfos: &BTreeMap<u8, String>,
        players: &BTreeMap<u8, cs_clientcore::hud::PlayerScore>,
        cvars: ViewCvarSnapshot,
        precache: &PrecacheTables,
    ) -> bool {
        let mut registry_changed = self.ensure_registry(precache);
        let prev_client_models = self.client_models.len();

        // Pass 1: register client muzzleflash/splash sprites, and userinfo/minmodel players.
        for sprite in MUZZLEFLASH_SPRITES {
            let _ = register_client_model_slot(&mut self.client_models, sprite);
        }
        for path in WEATHER_SPRITES {
            let _ = register_client_model_slot(&mut self.client_models, path);
        }
        let _ = register_client_model_slot(&mut self.client_models, VOICE_ICON_SPRITE);
        for sprite in GRASS_SPRITES {
            let _ = register_client_model_slot(&mut self.client_models, sprite);
        }
        for sprite in WALL_PUFF_SPRITES {
            let _ = register_client_model_slot(&mut self.client_models, sprite);
        }
        for sprite in SMOKE_CLOUD_SPRITES.into_iter().chain(GUN_SMOKE_SPRITES) {
            let _ = register_client_model_slot(&mut self.client_models, sprite);
        }
        for raw in userinfos.values() {
            if let Some(m) = InfoString::value_in(raw, "model")
                && !m.is_empty()
                && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                self.player_model_path_buf.clear();
                self.player_model_path_buf.push_str("models/player/");
                self.player_model_path_buf.push_str(m);
                self.player_model_path_buf.push('/');
                self.player_model_path_buf.push_str(m);
                self.player_model_path_buf.push_str(".mdl");
                let _ = register_client_model_slot(
                    &mut self.client_models,
                    &self.player_model_path_buf,
                );
            }
        }
        if cvars.cl_minmodels {
            for score in players.values() {
                if let Some(path) = resolve_minmodel_path(
                    &score.team,
                    score.team_id,
                    score.attrib,
                    cvars.cl_min_ct,
                    cvars.cl_min_t,
                ) {
                    let _ = register_client_model_slot(&mut self.client_models, path);
                }
            }
        }
        if self.client_models.len() != prev_client_models && self.ensure_registry(precache) {
            registry_changed = true;
        }

        // Pass 2: resolve slot -> ModelHandle into fixed inline array (0 allocs).
        self.player_model_handles = [None; 32];
        self.player_model_extra.clear();
        for (&slot, raw) in userinfos {
            if let Some(m) = InfoString::value_in(raw, "model")
                && !m.is_empty()
                && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                self.player_model_path_buf.clear();
                self.player_model_path_buf.push_str("models/player/");
                self.player_model_path_buf.push_str(m);
                self.player_model_path_buf.push('/');
                self.player_model_path_buf.push_str(m);
                self.player_model_path_buf.push_str(".mdl");
                if let Some(cm_slot) = self
                    .client_models
                    .iter()
                    .position(|p| p == &self.player_model_path_buf)
                    && let Some(h) = self
                        .models
                        .resolve(i32::from(CLIENT_MODEL_BASE) + cm_slot as i32)
                {
                    let idx = usize::from(slot);
                    if idx < self.player_model_handles.len() {
                        self.player_model_handles[idx] = Some(h);
                    } else {
                        self.player_model_extra.push((slot, h));
                    }
                }
            }
        }
        if cvars.cl_minmodels {
            for (&player_id, score) in players {
                if let Some(slot0) = player_id.checked_sub(1)
                    && let Some(path) = resolve_minmodel_path(
                        &score.team,
                        score.team_id,
                        score.attrib,
                        cvars.cl_min_ct,
                        cvars.cl_min_t,
                    )
                    && let Some(cm_slot) = self.client_models.iter().position(|p| p == path)
                    && let Some(h) = self
                        .models
                        .resolve(i32::from(CLIENT_MODEL_BASE) + cm_slot as i32)
                {
                    let idx = usize::from(slot0);
                    if idx < self.player_model_handles.len() {
                        self.player_model_handles[idx] = Some(h);
                    } else if let Some(entry) = self
                        .player_model_extra
                        .iter_mut()
                        .find(|(s, _)| *s == slot0)
                    {
                        entry.1 = h;
                    } else {
                        self.player_model_extra.push((slot0, h));
                    }
                }
            }
        }
        registry_changed
    }

    fn capture_vm_path(&mut self, precache: &PrecacheTables, viewmodel_index: i32) {
        self.vm_path_scratch.clear();
        if let Ok(idx) = u16::try_from(viewmodel_index)
            && let Some(path) = precache.model(idx)
        {
            self.vm_path_scratch.push_str(path);
        }
    }

    /// Takes the frame of connection `conn` at session time `inputs.now`, reusing `out`'s
    /// internal `Vec` buffers across frames (`0` steady-state heap allocations per frame).
    ///
    /// Returns the registry too when it changed, so the renderer can install it.
    pub fn build_into<T: PacketTransport>(
        &mut self,
        out: &mut FrameView,
        conn: &mut Connection<T>,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> Option<ModelRegistry> {
        let now = inputs.now;
        let (weapon_state, holding_shield) = {
            let p = conn.predictor().prediction();
            let ws = p
                .weapon
                .weapons
                .get(&(p.weapon.weapon_id.clamp(0, 255) as u8))
                .map_or(0, |w| w.m_i_weapon_state);
            // A spectator's `iuser3` is an entity.
            let shield = p.holding_shield
                || conn.client_data().is_some_and(|cd| {
                    cd.iuser1 == 0
                        && (cd.iuser3 & cs_clientcore::weapons_predict::PLAYER_HOLDING_SHIELD) != 0
                });
            (ws, shield)
        };
        let cvar_snap = ViewCvarSnapshot::from_cvars(Some(conn.cvars()));
        let limits = EffectLimits::from_cvars(conn.cvars());
        let fx = conn.fx_mut();
        limits.apply(fx);
        fx.tempents.steps = self.effect_steps;
        fx.gun_attachments = self.gun_attachments;
        conn.set_fx_local(weapon_state, holding_shield, inputs.right_hand);
        let fired = conn.update_effects(now);
        let cd_snap = conn.client_data().map(|cd| ClientDataSnapshot {
            fov: conn.view_fov(),
            hud_fov: conn.fx().hud.field_of_view(inputs.default_fov),
            ..ClientDataSnapshot::from_cd(cd)
        });
        let slot = conn.player_slot();
        let pred_snap = PredictionSnapshot::of(conn.predictor());
        let max_clients = conn.server_info().map_or(32, |info| info.max_clients);
        let max_edicts = goldsrc_max_edicts(max_clients);
        let server_view = ServerView::new(conn.movevars(), inputs, max_clients);
        let (_, _, _, _, _, _, viewmodel_index) = resolve_eye_and_vm(cd_snap, Some(pred_snap));

        self.choose_corpse_models(conn.fx_mut(), cvar_snap);
        let mut registry_changed = self.resolve_player_model_handles(
            conn.userinfos(),
            &conn.fx().hud.players,
            cvar_snap,
            conn.precache(),
        );
        self.capture_vm_path(conn.precache(), viewmodel_index);

        let emitted = conn.frames_mut().emit(&EmitInputs {
            simorg: pred_snap
                .predicted
                .then_some(pred_snap.simorg)
                .or_else(|| cd_snap.map(|c| c.origin)),
            standing_on: pred_snap.standing_on,
            carried: pred_snap.carried,
        });
        self.take_solids(conn.frames(), conn.precache());
        let entities = &conn.frames().entities;
        self.watched_move = cd_snap
            .and_then(|cd| entities.get(u16::from(cd.observed_target)))
            .map(LastMove::of);
        // The entities may have set the clock back.
        let clock = &conn.frames().clock;
        let game_clock = (clock.time > 0.0).then_some((clock.time, clock.oldtime));
        let added_tempent_model = self.build_parts_into_inner(
            out,
            conn.fx_mut(),
            cd_snap,
            slot,
            Some(pred_snap),
            &emitted,
            &fired,
            view_angles,
            inputs,
            cvar_snap,
            false,
            max_edicts,
            game_clock,
            server_view,
        );
        conn.predictor_mut().set_view_angles(out.refdef.angles);
        conn.picture_drawn(
            self.demo_picture.clone(),
            self.demo_gun,
            viewmodel_index.max(0),
        );
        if added_tempent_model && self.ensure_registry(conn.precache()) {
            registry_changed = true;
        }
        registry_changed.then(|| self.models.clone())
    }

    /// Takes the frame of connection `conn` at session time `inputs.now`: fires the due events,
    /// steps the temp entities, interpolates the entities at the clock of the last pump.
    ///
    /// Returns the registry too when it changed, so the renderer can install it.
    pub fn build<T: PacketTransport>(
        &mut self,
        conn: &mut Connection<T>,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> (FrameView, Option<ModelRegistry>) {
        let mut out = FrameView::default();
        let reg = self.build_into(&mut out, conn, view_angles, inputs);
        (out, reg)
    }

    /// Builds a [`FrameView`] from a [`DemoPlayer`] session frame into `out` for buffer reuse.
    pub fn build_demo_into(
        &mut self,
        out: &mut FrameView,
        player: &mut DemoPlayer,
        fired: Vec<FiredEvent>,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> Option<ModelRegistry> {
        // `dem_forcehltv`: the demo plays as an HLTV demo, so the view is a spectator camera
        // over the recorded entities and there is no local player.
        let hltv_cd = player.hltv_client_data();
        let mut cd_snap = hltv_cd
            .as_ref()
            .or_else(|| player.client_data())
            .map(ClientDataSnapshot::from_cd);
        let simorg = player.simorg();
        self.recorded_camera = player.camera();
        if let (Some(cd), Some(camera)) = (&mut cd_snap, self.recorded_camera) {
            cd.viewmodel = camera.gun_model;
            cd.fov = player.view_fov();
            cd.hud_fov = player.fx().hud.field_of_view(inputs.default_fov);
        }
        let slot = if hltv_cd.is_some() {
            None
        } else {
            player.server_info().map(|i| i.player_slot)
        };
        let max_clients = player.server_info().map_or(32, |info| info.max_clients);
        let max_edicts = goldsrc_max_edicts(max_clients);
        let server_view = ServerView::new(player.movevars(), inputs, max_clients);
        let (_, _, _, _, _, _, viewmodel_index) = resolve_eye_and_vm(cd_snap, None);
        let cvar_snap = ViewCvarSnapshot::from_cvars(Some(player.cvars()));
        EffectLimits::from_cvars(player.cvars()).apply(player.fx_mut());
        player.fx_mut().gun_attachments = self.gun_attachments;
        player.fx_mut().tempents.steps = self.effect_steps;
        player.set_right_hand(inputs.right_hand);
        self.choose_corpse_models(player.fx_mut(), cvar_snap);
        let mut registry_changed = self.resolve_player_model_handles(
            player.userinfos(),
            &player.hud().players,
            cvar_snap,
            player.precache(),
        );
        self.capture_vm_path(player.precache(), viewmodel_index);
        let emitted = player.frames_mut().emit(&EmitInputs {
            simorg: simorg.or(cd_snap.map(|c| c.origin)),
            standing_on: None,
            carried: Vec3::ZERO,
        });
        self.take_solids(player.frames(), player.precache());
        let entities = &player.frames_mut().entities;
        self.watched_move = cd_snap
            .and_then(|cd| entities.get(u16::from(cd.observed_target)))
            .map(LastMove::of);
        // The entities may have set the clock back.
        let clock = &player.frames_mut().clock;
        let game_clock = (clock.time > 0.0).then_some((clock.time, clock.oldtime));
        let added_tempent_model = self.build_parts_into_inner(
            out,
            player.fx_mut(),
            cd_snap,
            slot,
            None,
            &emitted,
            &fired,
            view_angles,
            inputs,
            cvar_snap,
            true,
            max_edicts,
            game_clock,
            server_view,
        );
        if added_tempent_model && self.ensure_registry(player.precache()) {
            registry_changed = true;
        }
        registry_changed.then(|| self.models.clone())
    }

    /// Builds a [`FrameView`] from a [`DemoPlayer`] session frame.
    pub fn build_demo(
        &mut self,
        player: &mut DemoPlayer,
        fired: Vec<FiredEvent>,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> (FrameView, Option<ModelRegistry>) {
        let mut out = FrameView::default();
        let reg = self.build_demo_into(&mut out, player, fired, view_angles, inputs);
        (out, reg)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_parts(
        &mut self,
        precache: &PrecacheTables,
        fx: &mut ClientEffects,
        userinfos: &BTreeMap<u8, String>,
        cd: Option<cs_proto48::delta::GoldSrcClientData>,
        slot: Option<u8>,
        prediction: Option<&Prediction>,
        emitted: cs_clientcore::interp::EmitResult,
        fired: Vec<FiredEvent>,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> (FrameView, Option<ModelRegistry>) {
        let mut out = FrameView::default();
        let reg = self.build_parts_with_is_demo_into(
            &mut out,
            precache,
            fx,
            userinfos,
            cd,
            slot,
            prediction,
            emitted,
            fired,
            view_angles,
            inputs,
            None,
            false,
        );
        (out, reg)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_parts_into(
        &mut self,
        out: &mut FrameView,
        precache: &PrecacheTables,
        fx: &mut ClientEffects,
        userinfos: &BTreeMap<u8, String>,
        cd: Option<cs_proto48::delta::GoldSrcClientData>,
        slot: Option<u8>,
        prediction: Option<&Prediction>,
        emitted: cs_clientcore::interp::EmitResult,
        fired: Vec<FiredEvent>,
        view_angles: Vec3,
        inputs: &ViewInputs,
    ) -> Option<ModelRegistry> {
        self.build_parts_with_is_demo_into(
            out,
            precache,
            fx,
            userinfos,
            cd,
            slot,
            prediction,
            emitted,
            fired,
            view_angles,
            inputs,
            None,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_parts_with_cvars(
        &mut self,
        precache: &PrecacheTables,
        fx: &mut ClientEffects,
        userinfos: &BTreeMap<u8, String>,
        cd: Option<cs_proto48::delta::GoldSrcClientData>,
        slot: Option<u8>,
        prediction: Option<&Prediction>,
        emitted: cs_clientcore::interp::EmitResult,
        fired: Vec<FiredEvent>,
        view_angles: Vec3,
        inputs: &ViewInputs,
        cvars: Option<&ClientCvars>,
    ) -> (FrameView, Option<ModelRegistry>) {
        let mut out = FrameView::default();
        let reg = self.build_parts_with_is_demo_into(
            &mut out,
            precache,
            fx,
            userinfos,
            cd,
            slot,
            prediction,
            emitted,
            fired,
            view_angles,
            inputs,
            cvars,
            false,
        );
        (out, reg)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_parts_with_is_demo(
        &mut self,
        precache: &PrecacheTables,
        fx: &mut ClientEffects,
        userinfos: &BTreeMap<u8, String>,
        cd: Option<cs_proto48::delta::GoldSrcClientData>,
        slot: Option<u8>,
        prediction: Option<&Prediction>,
        emitted: cs_clientcore::interp::EmitResult,
        fired: Vec<FiredEvent>,
        view_angles: Vec3,
        inputs: &ViewInputs,
        cvars: Option<&ClientCvars>,
        is_demo: bool,
    ) -> (FrameView, Option<ModelRegistry>) {
        let mut out = FrameView::default();
        let reg = self.build_parts_with_is_demo_into(
            &mut out,
            precache,
            fx,
            userinfos,
            cd,
            slot,
            prediction,
            emitted,
            fired,
            view_angles,
            inputs,
            cvars,
            is_demo,
        );
        (out, reg)
    }

    /// Stores the audio thread's per-entity `mouthopen` (`CHAN_VOICE` sounds and network voice),
    /// indexed by entity number, for the studio mouth bone controller.
    pub fn set_entity_mouths(&mut self, mouths: Vec<u8>) {
        self.entity_mouths = mouths;
    }

    pub fn set_talking_players(&mut self, slots: Vec<u8>) {
        self.talking_players = slots;
    }

    /// `mouthopen` of entity `number`, `0` (closed) when nothing is speaking through it.
    fn entity_mouth(&self, number: u16) -> u8 {
        self.entity_mouths
            .get(usize::from(number))
            .copied()
            .unwrap_or(0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_parts_with_is_demo_into(
        &mut self,
        out: &mut FrameView,
        precache: &PrecacheTables,
        fx: &mut ClientEffects,
        userinfos: &BTreeMap<u8, String>,
        cd: Option<cs_proto48::delta::GoldSrcClientData>,
        slot: Option<u8>,
        prediction: Option<&Prediction>,
        emitted: cs_clientcore::interp::EmitResult,
        fired: Vec<FiredEvent>,
        view_angles: Vec3,
        inputs: &ViewInputs,
        cvars: Option<&ClientCvars>,
        is_demo: bool,
    ) -> Option<ModelRegistry> {
        let cd_snap = cd.as_ref().map(ClientDataSnapshot::from_cd);
        let pred_snap = prediction.map(PredictionSnapshot::from_prediction);
        let cvar_snap = ViewCvarSnapshot::from_cvars(cvars);
        self.gait_estimation = cvars.is_none_or(|c| c.float("cl_gaitestimation") != 0.0);
        let (_, _, _, _, _, _, viewmodel_index) = resolve_eye_and_vm(cd_snap, pred_snap);
        self.choose_corpse_models(fx, cvar_snap);
        let mut registry_changed =
            self.resolve_player_model_handles(userinfos, &fx.hud.players, cvar_snap, precache);
        self.capture_vm_path(precache, viewmodel_index);
        let added_tempent_model = self.build_parts_into_inner(
            out,
            fx,
            cd_snap,
            slot,
            pred_snap,
            &emitted,
            &fired,
            view_angles,
            inputs,
            cvar_snap,
            is_demo,
            DEFAULT_MAX_EDICTS,
            None,
            ServerView::new(None, inputs, 32),
        );
        if added_tempent_model && self.ensure_registry(precache) {
            registry_changed = true;
        }
        registry_changed.then(|| self.models.clone())
    }

    #[allow(clippy::too_many_arguments)]
    fn build_parts_into_inner(
        &mut self,
        out: &mut FrameView,
        fx: &mut ClientEffects,
        cd: Option<ClientDataSnapshot>,
        slot: Option<u8>,
        prediction: Option<PredictionSnapshot>,
        emitted: &cs_clientcore::interp::EmitResult,
        fired: &[FiredEvent],
        view_angles: Vec3,
        inputs: &ViewInputs,
        cvars: ViewCvarSnapshot,
        is_demo: bool,
        max_edicts: usize,
        game_clock: Option<(f64, f64)>,
        server_view: ServerView,
    ) -> bool {
        out.clear_for_reuse();
        if self.gaits_cleared != fx.cleared {
            self.gaits_cleared = fx.cleared;
            self.player_gaits.clear();
            self.drawn_frames.clear();
        }
        let now = inputs.now;
        let local_number = slot.map(|s| u16::from(s) + 1);
        let (mut eye, mut punch, mut fov, alive, observer_mode, weaponanim, viewmodel_index) =
            resolve_eye_and_vm(cd, prediction);
        if !eye.is_finite() {
            eye = Vec3::ZERO;
        }
        let dt_view = inputs.frametime.clamp(0.0, 0.25) as f32;
        let local_time = now as f32;
        let client_time = inputs
            .cl_time
            .map(f64::from)
            .filter(|t| t.is_finite())
            .or_else(|| {
                game_clock
                    .map(|c| c.0)
                    .filter(|t| t.is_finite() && *t > 0.0)
            })
            .unwrap_or(now);
        let entity_time = client_time as f32;
        // `cl.time - cl.oldtime`: the frame time less what the clock was set back, and the whole time
        // of the server in the first picture of a map, which turns every player's legs at once.
        let game_step = match game_clock {
            Some((time, old)) if (time - old).is_finite() => (time - old).max(0.0) as f32,
            _ => inputs.frametime.clamp(0.0, 0.25) as f32,
        };
        if game_clock.is_some() {
            fx.hud.draw_at(entity_time);
        }
        // Studio events only play in a frame in which the client time moved on.
        let client_time_moved = self
            .last_entity_time
            .replace(client_time)
            .is_none_or(|last| client_time > last);

        // `svc_setview` with another player (`attach_view`): the eyes stay the own ones, only the body
        // that is left out changes. A higher number is a camera (client.dll `0x1006ab20`).
        let (watched_number, non_local_view_ent) = match inputs.view_entity {
            Some(id) if id == 0 || Some(id) == local_number => (None, None),
            Some(id) if id <= u16::from(server_view.max_clients) => (Some(id), None),
            other => (None, other),
        };
        let view_camera_ent = non_local_view_ent
            .and_then(|cam_id| emitted.entities.iter().find(|e| e.number == cam_id));
        let using_view_entity = non_local_view_ent.is_some();

        let observed_target = cd.map_or(0, |c| c.observed_target);
        let obs_target_ent = (observed_target > 0)
            .then(|| {
                let target_id = u16::from(observed_target);
                emitted.entities.iter().find(|e| e.number == target_id)
            })
            .flatten();
        let has_health = cd.is_some_and(|c| c.has_health);
        let obs_in_eye = !alive && observer_mode == 4 && observed_target > 0 && !using_view_entity;
        let obs_chase = !alive
            && matches!(observer_mode, 1 | 2)
            && observed_target > 0
            && Some(u16::from(observed_target)) != local_number
            && !using_view_entity;
        // `V_GetChasePos` on the own body: `observer::killed` sets `iuser1` to the free chase
        // camera, `iuser2` to the player itself and `iuser3` to the killer.
        let own_death = !alive
            && matches!(observer_mode, 1 | 2)
            && local_number.is_some_and(|me| me == u16::from(observed_target))
            && !using_view_entity;

        if !punch.is_finite() {
            punch = Vec3::ZERO;
        }
        // With `mp_fadetoblack` the dead player stays out of the observer modes: the normal view
        // with the death tilt.
        let in_death_cam = !alive
            && cd.is_some_and(|d| {
                d.dead
                    && (d.observer_mode == 0
                        || d.view_ofs.z < 0.0
                        || local_number.is_some_and(|me| u16::from(d.observed_target) == me))
            });
        let own_punch = punch;
        let (shake_origin, shake_roll) = calc_screen_shake(&fx.hud.screen_shake);
        let refdef_cvars = RefdefCvars {
            bob: BobParams {
                cl_bob: inputs.cl_bob,
                cl_bobcycle: inputs.cl_bobcycle,
                cl_bobup: inputs.cl_bobup,
            },
            cl_waterdist: cvars.cl_waterdist,
            cl_vsmoothing: cvars.cl_vsmoothing,
            idle_scale: 0.0,
            view_ofs: cvars.scr_ofs,
        };
        let no_contents = |_: Vec3| CONTENTS_EMPTY;
        let mut refdef_input = RefdefInput {
            frametime: dt_view,
            time: entity_time,
            simorg: Vec3::ZERO,
            viewheight: Vec3::ZERO,
            simvel: Vec3::ZERO,
            cl_viewangles: view_angles,
            crosshairangle: Vec3::ZERO,
            punchangle: punch,
            onground: false,
            waterlevel: 0,
            water_wave: 0.0,
            dead: false,
            smoothing: false,
            multiplayer: server_view.multiplayer,
            rollangle: server_view.rollangle,
            rollspeed: server_view.rollspeed,
            shake_origin,
            shake_roll,
            contents: &no_contents,
        };
        let (simorg, viewheight, simvel, onground, waterlevel) = match (prediction, cd) {
            (Some(p), _) if p.predicted => (
                p.simorg,
                p.viewheight,
                p.simvel,
                p.onground >= 0,
                p.waterlevel,
            ),
            (_, Some(c)) => (c.origin, c.view_ofs, c.velocity, c.onground, c.waterlevel),
            _ => (eye, Vec3::ZERO, Vec3::ZERO, false, 0),
        };
        // Set when the camera is placed directly instead of by the first-person view set-up.
        let mut placed: Option<Vec3> = None;
        if let Some(cam_e) = view_camera_ent {
            if cam_e.origin.is_finite() {
                eye = cam_e.origin;
            }
            punch = Vec3::ZERO;
            let cam_angles = if cam_e.angles.is_finite() {
                cam_e.angles
            } else {
                view_angles
            };
            out.view_angles_override = Some(cam_angles);
            placed = Some(cam_angles);
        } else if obs_chase && let Some(target_e) = obs_target_ent {
            // The director does not steer the free camera: with it on, the shell asks the server
            // for the locked one ([`crate::chase_camera::DirectorSwitch`]).
            let locked = observer_mode == 1;
            let director = locked && cvars.director && !fx.hud.director_stopped;
            let (chase_eye, chase_ang) = self.chase_view(
                target_e,
                (!locked).then_some(view_angles),
                director,
                cvars.cl_chasedist,
                dt_view,
            );
            if locked {
                out.view_angles_override = Some(chase_ang);
            }
            eye = chase_eye;
            placed = Some(chase_ang);
        } else if own_death {
            let find = |number: i32| {
                emitted
                    .entities
                    .iter()
                    .find(|e| i32::from(e.number) == number && e.origin.is_finite())
            };
            let me = i32::from(observed_target);
            let body = ChaseTarget {
                origin: find(me).map_or_else(
                    || {
                        let at = prediction
                            .filter(|p| p.predicted)
                            .map(|p| p.simorg)
                            .or_else(|| cd.map(|c| c.origin));
                        at.filter(|v| v.is_finite()).unwrap_or(Vec3::ZERO)
                    },
                    |e| e.origin,
                ),
                angles: Vec3::ZERO,
                player: true,
                solid: false,
            };
            let killer = cd.map_or(0, |c| c.second_target);
            let killer_at = if killer == me {
                Some(body.origin)
            } else {
                find(killer).filter(|_| killer != 0).map(|e| e.origin)
            };
            let mut camera = std::mem::take(&mut self.chase_camera);
            let (death_eye, death_ang) = camera.death(&body, killer_at, dt_view, |from, to| {
                self.chase_trace(from, to)
            });
            self.chase_camera = camera;
            out.view_angles_override = Some(death_ang);
            eye = death_eye;
            placed = Some(death_ang);
        } else if using_view_entity || (!matches!(observer_mode, 0 | 4) && !in_death_cam) {
            // Free look and the overview, or a camera entity that is not in the frame: exactly the
            // origin (`client.dll` `0x1006bdb0`). Only the normal view (`0x1006ab20`) adds a view
            // height and a 1/32 unit.
            if !using_view_entity {
                let at = match (prediction, cd) {
                    (Some(p), _) if p.predicted => p.simorg,
                    (_, Some(c)) => c.origin,
                    _ => eye,
                };
                if at.is_finite() {
                    eye = at;
                }
            }
            placed = Some(view_angles);
        } else {
            let finite = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
            refdef_input.simorg = finite(simorg);
            refdef_input.viewheight = finite(viewheight);
            refdef_input.simvel = finite(simvel);
            refdef_input.onground = onground;
            refdef_input.waterlevel = waterlevel;
            refdef_input.smoothing = cd.is_some_and(|c| c.pushmsec != 0);
            refdef_input.dead = in_death_cam;
            // `V_CalcSpectatorRefdef` in-eye: the normal view from the own origin, which the server
            // and the prediction keep on the watched player, with that player's angles and speed.
            if obs_in_eye && let Some(target_e) = obs_target_ent {
                if target_e.angles.is_finite() {
                    let a = target_e.angles;
                    refdef_input.cl_viewangles = Vec3::new(a.x * -3.0, a.y, a.z);
                }
                if let Some(v) = self
                    .watched_move
                    .and_then(|m| m.watched_velocity(&mut self.watched_velocity))
                {
                    refdef_input.simvel = v;
                }
            }
        }

        out.player_origin = refdef_input.simorg;
        // The overview modes look at the map from a camera of their own (`0x1006d270`,
        // `0x1006d120`); `eye` stays the place of the spectator.
        let director = cvars.director && !fx.hud.director_stopped;
        let on_map = !alive && !using_view_entity && !in_death_cam;
        let pip = crate::spectator_inset::check_settings(crate::spectator_inset::CheckInput {
            main_mode: observer_mode,
            pip: inputs.spec_pip,
            intermission: false,
            team: 0,
        })
        .pip;
        let inset_plan = (on_map && observer_mode != 0)
            .then(|| {
                crate::spectator_inset::plan_inset(
                    observer_mode,
                    pip,
                    u16::from(observed_target),
                    local_number.unwrap_or(0),
                )
            })
            .flatten();
        // The free chase camera of the inset or, with the director, of the chase map.
        let inset_chase = inset_plan
            .is_some_and(|p| p.camera == crate::spectator_inset::InsetCamera::Chase)
            || (observer_mode == 6 && director);
        let chase_pose = match (placed, obs_target_ent) {
            (Some(angles), _) if obs_chase => Some((eye, angles)),
            (_, Some(target_e)) if on_map && matches!(observer_mode, 5 | 6) && inset_chase => {
                Some(self.chase_view(
                    target_e,
                    Some(view_angles),
                    director,
                    cvars.cl_chasedist,
                    dt_view,
                ))
            }
            _ => None,
        };
        let map_chase = |follow: bool, at: Vec3| {
            let target = obs_target_ent.filter(|t| follow && t.origin.is_finite());
            match (target, chase_pose) {
                (Some(t), Some((_, angles))) if director => MapView::chase(t.origin, angles, true),
                (Some(t), _) => MapView::chase(t.origin, view_angles, false),
                (None, _) => MapView::chase(at, view_angles, false),
            }
        };
        if on_map {
            out.map.main = match observer_mode {
                5 => Some(self.map_camera.view(view_angles)),
                6 => Some(map_chase(true, eye)),
                _ => None,
            };
        }

        let refdef = if let Some(map) = out.map.main {
            RefdefView {
                eye: map.eye,
                angles: map.angles,
                gun_origin: map.eye,
                gun_angles: map.angles,
                bob: 0.0,
            }
        } else if let Some(angles) = placed {
            RefdefView {
                eye,
                angles,
                gun_origin: eye,
                gun_angles: angles,
                bob: 0.0,
            }
        } else if fx.hud.intermission {
            // `V_CalcIntermissionRefdef`: the plain origin with the idle sway forced on, no gun.
            let idle = crate::view_effects::calc_view_idle(entity_time, 1.0);
            let angles = refdef_input.cl_viewangles + Vec3::new(idle.pitch, idle.yaw, idle.roll);
            RefdefView {
                eye: refdef_input.simorg,
                angles,
                gun_origin: refdef_input.simorg,
                gun_angles: angles,
                bob: 0.0,
            }
        } else {
            let liquids = if refdef_input.waterlevel >= 2 {
                self.liquid_brushes(&emitted.entities)
            } else {
                Vec::new()
            };
            let collision = self.collision.clone();
            let contents = |p: Vec3| {
                collision
                    .as_deref()
                    .map_or(CONTENTS_EMPTY, |w| view_point_contents(w, &liquids, p))
            };
            if refdef_input.waterlevel >= 2
                && let Some(world) = collision.as_deref()
            {
                let at = refdef_input.simorg;
                refdef_input.water_wave = match liquid_at(world, &liquids, at) {
                    Some(l) => l.wave,
                    None if world.point_contents(at, Hull::Point) < CONTENTS_SOLID => {
                        server_view.wave_height
                    }
                    None => 0.0,
                };
            }
            self.refdef_state.calc(
                &RefdefInput {
                    contents: &contents,
                    ..refdef_input
                },
                &refdef_cvars,
            )
        };
        if placed.is_none() {
            let shake = if fx.hud.intermission {
                Vec3::ZERO
            } else {
                shake_origin
            };
            eye = refdef.eye - shake - Vec3::new(0.0, 0.0, refdef.bob);
            if !fx.hud.intermission {
                self.chase_camera.first_person(refdef.angles);
            }
            if obs_in_eye {
                out.view_angles_override = Some(refdef.angles);
            }
        }
        // In playback the camera and the gun are the recorded ones, the gun with the angles of
        // the camera (hw.dll `0x102318a0`).
        let recorded = self.recorded_camera.take();
        let refdef = match recorded {
            Some(camera) => {
                eye = camera.eye;
                if let Some(map) = &mut out.map.main {
                    map.eye = camera.eye;
                    map.angles = camera.angles;
                }
                out.map.no_world = camera.map_only;
                RefdefView {
                    eye: camera.eye,
                    angles: camera.angles,
                    gun_origin: camera.gun_origin,
                    gun_angles: camera.angles,
                    bob: 0.0,
                }
            }
            None => {
                out.map.no_world = out.map.main.is_some();
                refdef
            }
        };

        // What a demo keeps of the picture (hw.dll `0x1019b9e0`). Only the normal view (`client.dll`
        // `0x1006ab20`) moves the gun and makes the three axes; every other camera leaves those of
        // the last one.
        if placed.is_none() && out.map.main.is_none() && !fx.hud.intermission {
            self.demo_gun = refdef.gun_origin;
            let p = &mut self.demo_picture;
            (p.forward, p.right, p.up) = cs_pm::pm::math::angle_vectors(refdef_input.cl_viewangles);
        }
        self.demo_picture = DemoRefParams {
            vieworg: refdef.eye,
            viewangles: refdef.angles,
            forward: self.demo_picture.forward,
            right: self.demo_picture.right,
            up: self.demo_picture.up,
            frametime: dt_view,
            time: entity_time,
            intermission: i32::from(fx.hud.intermission),
            onground: i32::from(onground),
            waterlevel,
            simvel: if placed.is_none() {
                refdef_input.simvel
            } else {
                simvel
            },
            simorg,
            viewheight,
            idealpitch: prediction.as_ref().map_or(0.0, |p| p.idealpitch),
            cl_viewangles: view_angles,
            punchangle: own_punch,
            smoothing: cd.map_or(0, |c| c.pushmsec),
            viewport: [0, 0, inputs.picture_size[0], inputs.picture_size[1]],
            // client.dll `0x1006bdb0`: the inset asks for a second pass, the overview for no world.
            next_view: i32::from(inset_plan.is_some()),
            only_client_draw: i32::from(out.map.no_world),
            ..Default::default()
        };

        // The engine moves the camera of a single player after the client dll and after the demo.
        out.engine_chase = inputs
            .engine_chase
            .filter(|_| !fx.hud.intermission)
            .map(|chase| {
                let trace = |from, to| self.chase_trace(from, to).end;
                chase.place(refdef.eye, refdef.angles, view_angles, trace)
            });
        let refdef = match out.engine_chase {
            Some((eye, angles)) => RefdefView {
                eye,
                angles,
                ..refdef
            },
            None => refdef,
        };

        // Spectator inset (`V_CalcSpectatorRefdef` second pass): over the overview main modes a
        // scene from the watched player, over the 3D modes the map.
        let target_pose = obs_target_ent.map(|t| crate::spectator_inset::TargetPose {
            origin: t.origin,
            angles: t.angles,
            ducked: t.state.usehull == 1,
            dead: t.state.solid == 0,
        });
        out.inset_pose = None;
        // A demo has one view only: the second pass is not made.
        if let Some(plan) = inset_plan.filter(|_| recorded.is_none()) {
            use crate::spectator_inset::InsetCamera;
            match plan.camera {
                InsetCamera::MapFree => out.map.inset = Some(self.map_camera.view(view_angles)),
                InsetCamera::MapChase { follow } => {
                    out.map.inset = Some(map_chase(follow, refdef.eye));
                }
                InsetCamera::Chase | InsetCamera::InEye => {
                    if let Some(target) = target_pose {
                        let view_ofs = cd.map_or(Vec3::ZERO, |c| c.view_ofs);
                        out.inset_pose = crate::spectator_inset::inset_pose(
                            plan,
                            target,
                            view_ofs,
                            punch,
                            || chase_pose.unwrap_or((eye, view_angles)),
                        );
                    }
                }
            }
        }
        self.map_list_frame(&emitted.entities, &fx.hud, observer_mode != 0, now);
        if out.map.main.is_some() || out.map.inset.is_some() {
            out.map.icons.extend(self.map_list.icons().cloned());
            self.map_list.drawn(now);
            // The cone (`0x10055750`) stands at the camera that the map does not show.
            if pip != 0 {
                out.map.cone = match (observer_mode, target_pose) {
                    (4, Some(t)) => Some(crate::spectator_inset::in_eye_pose(
                        t,
                        Vec3::ZERO,
                        Vec3::ZERO,
                    )),
                    (_, Some(t)) if pip == 2 => Some(crate::spectator_inset::in_eye_pose(
                        t,
                        Vec3::ZERO,
                        Vec3::ZERO,
                    )),
                    (3, _) => Some((refdef.eye, view_angles)),
                    _ => chase_pose,
                }
                .map(|(at, angles)| (at, angles.y));
            }
        }

        let fallback_fov = if inputs.default_fov.is_finite() {
            inputs.default_fov.clamp(10.0, 150.0)
        } else {
            90.0
        };
        if !fov.is_finite() || !(10.0..=150.0).contains(&fov) {
            fov = fallback_fov;
        }
        let hud_fov = cd.map_or(fov as i32, |cd| cd.hud_fov);

        // Under the map nothing of the world is drawn: no legs, animations or particles move on.
        let scene_drawn = !out.map.no_world || out.inset_pose.is_some();
        let planes =
            |eye, angles| SidePlanes::new(eye, angles, fov, inputs.aspect, inputs.widescreen_yfov);
        let studio_views = StudioViews {
            cameras: [
                (!out.map.no_world).then(|| planes(refdef.eye, refdef.angles)),
                out.inset_pose.map(|p| planes(p.eye, p.angles)),
            ],
            alone: !server_view.multiplayer,
        };
        out.scene.time = entity_time;
        out.scene.view = ViewBasis::from_angles(refdef.eye, refdef.angles);

        let dt = inputs.frametime.clamp(0.0, 0.25) as f32;
        self.traced = inputs.traced;
        self.dlights.begin(now);
        self.particles.step(now);

        // `hw.dll` `0x1019fa40`: the light of the own player follows the bits the server sent for
        // it, not the icon of the HUD. It goes out with them: this is its last picture then. The
        // beam is aimed before the camera is set up, along the view of the last picture.
        if emitted.own_effects & ef::BRIGHTLIGHT != 0 {
            self.dlights
                .add_light(local_brightlight_dlight(refdef_input.simorg, now));
        } else if emitted.own_effects & ef::DIMLIGHT != 0 {
            let (fwd, _, _) = crate::render::scene::angle_vectors(self.drawn_angles);
            let spot = local_flashlight_dlight(
                refdef_input.simorg + refdef_input.viewheight,
                fwd,
                self.collision.as_deref().map(|world| (world, &self.solids)),
                now,
            );
            if self.traced {
                let mut torch = torch_at_eye(&refdef, spot.origin);
                if inputs.third_person || own_death || using_view_entity || watched_number.is_some()
                {
                    // The player that is drawn holds it.
                    torch.power = Vec3::ZERO;
                }
                self.flashlights.push(torch);
            }
            self.dlights.add_light(spot);
        } else if self.own_light
            && let Some(l) = self.dlights.dlights.iter_mut().find(|l| l.key == 1)
        {
            l.die = now;
        }
        self.own_light = emitted.own_effects & (ef::BRIGHTLIGHT | ef::DIMLIGHT) != 0;

        self.shadow_origins_scratch.clear();
        let xray_enabled = inputs.spec_xray || cvars.spec_xray;
        let xray_policy = evaluate_spec_xray_policy(
            xray_enabled,
            is_demo,
            alive,
            observer_mode,
            local_number,
            fx,
        );

        // Ensure flat entity position table covers `max_edicts` and every active entity index (`O(1)`).
        let max_ent = emitted
            .entities
            .iter()
            .map(|e| usize::from(e.number) + 1)
            .max()
            .unwrap_or(0);
        let target_edicts = max_ent.max(max_edicts);
        if out.entity_positions.len() < target_edicts {
            out.entity_positions.resize(target_edicts, None);
        }

        self.note_silencers(fired);

        // Entity loop: build RenderEntities + collect entity EF_* lights & flat world positions.
        let mut seen_weapon_players: u32 = 0;
        for e in &emitted.entities {
            out.entity_positions[usize::from(e.number)] = Some(e.origin);
            if e.kind == EntityKind::Player
                && let Ok(number) = u8::try_from(e.number)
            {
                out.player_poses.push(PlayerPose {
                    number,
                    origin: e.origin,
                    yaw: e.angles.y,
                    seen: false,
                });
            }
            if e.kind == EntityKind::Player
                && let Some(pid) = u8::try_from(e.number)
                    .ok()
                    .filter(|&n| (1..=32).contains(&n))
                && e.state.weaponmodel != 0
                && let Some(h) = self.models.resolve(i32::from(e.state.weaponmodel))
            {
                let models = &self.models;
                let short = self.pmodel_short_cache.entry(h).or_insert_with(|| {
                    models
                        .get(h)
                        .and_then(|m| weapon_short_from_pmodel(&m.name))
                });
                if let Some(wname) = short.as_deref() {
                    seen_weapon_players |= 1u32 << (pid - 1);
                    if let Some(existing) = out.player_weapons.get_mut(&pid) {
                        if existing != wname {
                            existing.clear();
                            existing.push_str(wname);
                        }
                    } else {
                        out.player_weapons.insert(pid, wname.to_string());
                    }
                }
            }
            if e.kind == EntityKind::Beam {
                // Drawn after the loop, once every entity position is known (`ET_BEAM` endpoints).
                continue;
            }
            if (e.local_player || Some(e.number) == local_number)
                && (e.state.effects & ef::MUZZLEFLASH) != 0
            {
                // `hw.dll` `0x1019fa40`: the flash bit of the own player marks the gun, in every
                // frame until the next update clears it.
                self.gun_flash = true;
            }
            if using_view_entity {
                if Some(e.number) == non_local_view_ent {
                    continue;
                }
            } else if own_entity_hidden(
                inputs.third_person || own_death,
                watched_number.map_or(e.local_player || Some(e.number) == local_number, |id| {
                    id == e.number
                }),
                obs_in_eye && e.number == u16::from(observed_target),
            ) {
                // The own one is lit above.
                let watched =
                    watched_number.is_some() || !(e.local_player || Some(e.number) == local_number);
                if self.traced
                    && watched
                    && e.kind == EntityKind::Player
                    && e.state.effects & ef::DIMLIGHT != 0
                {
                    self.flashlights.push(torch_at_eye(&refdef, e.origin));
                }
                continue;
            }
            let eff = e.state.effects;
            let jitter = (frame_jitter(now, e.number) & 31) as u8;
            if (eff & ef::BRIGHTLIGHT) != 0 {
                self.dlights
                    .add_light(entity_brightlight_dlight(e.number, e.origin, jitter, now));
            }
            if (eff & ef::DIMLIGHT) != 0 {
                if self.traced && e.kind == EntityKind::Player {
                    let height = if e.state.usehull == 1 { 12.0 } else { 17.0 };
                    let look = Vec3::new(e.angles.x * -3.0, e.angles.y, 0.0);
                    let (way, ..) = crate::render::scene::angle_vectors(look);
                    let at = e.origin + Vec3::Z * height + way * 14.0;
                    self.flashlights.push(flashlight(at, way, e.origin, false));
                }
                self.dlights
                    .add_light(entity_dimlight_dlight(e.number, e.origin, jitter, now));
            }
            // Players have no such light (`0x1019e5e0`).
            if (eff & ef::LIGHT) != 0 && e.kind != EntityKind::Player {
                self.dlights
                    .add_light(entity_dimlight_dlight(e.number, e.origin, 0, now));
                if client_time_moved {
                    let vfs = self.vfs.as_ref();
                    let frames = *self.flare_frames.get_or_insert_with(|| {
                        vfs.and_then(|vfs| GoldSrcSprite::load(vfs, ROCKET_FLARE_SPRITE).ok())
                            .map_or(1, |s| s.entries.len() as u32)
                    });
                    fx.tempents
                        .rocket_flare(e.origin, frames, &mut self.flash_rng, now);
                }
            }
            // Players have no such cloud either.
            if (eff & ef::BRIGHTFIELD) != 0 && e.kind != EntityKind::Player && client_time_moved {
                self.particles.spawn_effect(
                    now,
                    &cs_clientcore::tempents::ParticleEffect::BrightField { position: e.origin },
                );
            }
            if !scene_drawn {
                continue;
            }
            if let Some(mut r) = self.render_entity(
                e,
                game_step,
                entity_time,
                server_view.max_clients,
                &studio_views,
                &mut out.prev_seq_blendings,
            ) {
                let seen = r.seen.contains(&true);
                if e.model == CoreModelKind::Studio && client_time_moved {
                    let frametime = inputs.frametime.clamp(0.0, 0.25);
                    self.play_entity_muzzle_events(&r, e, client_time, frametime, now);
                }
                match e.model {
                    CoreModelKind::Brush => out.stats.brush += 1,
                    CoreModelKind::Studio => {
                        out.stats.studio += 1;
                        if cvars.cl_shadows && seen && fx.hud.shadow_index > 0 {
                            self.add_shadow(&r, entity_time);
                        }
                        if r.player
                            && r.renderfx != RENDERFX_DEAD_PLAYER
                            && (r.effects & EF_NODRAW) == 0
                            && let Some(pid) = u8::try_from(e.number).ok()
                            && let Some(score) = fx.hud.players.get(&pid)
                            && (score.attrib & 1) == 0
                            && xray_policy.allows(&score.team, score.team_id)
                        {
                            r.xray_color = match normalize_player_team(&score.team, score.team_id) {
                                Some("CT") => Some([0.25, 0.55, 1.0]),
                                Some("TERRORIST") => Some([1.0, 0.35, 0.20]),
                                _ => None,
                            };
                        }
                    }
                    CoreModelKind::Sprite => out.stats.sprites += 1,
                }
                out.scene.entities.push(r);
            }
        }
        if seen_weapon_players == 0 {
            out.player_weapons.clear();
        } else {
            out.player_weapons.retain(|&pid, _| {
                (1..=32).contains(&pid) && (seen_weapon_players & (1u32 << (pid - 1))) != 0
            });
        }
        out.stats.entities = out.scene.entities.len();

        let prev_client_models = self.client_models.len();

        // Temp entities: shells, sprites, gibs (zero TempEnt cloning!).
        let anim_clock_offset = entity_time - local_time;
        let first_tempent = out.scene.entities.len();
        for t in fx.tempents.render_list() {
            if emitted.no_frame {
                break;
            }
            if let Some(r) =
                self.render_tempent(t, out.scene.entities.len() as u16, anim_clock_offset)
            {
                out.stats.tempents += 1;
                if t.corpse.is_some() && cvars.cl_shadows && fx.hud.shadow_index > 0 {
                    let mut body = r.clone();
                    body.player = true;
                    if let Some(boxes) = self
                        .models
                        .get(r.model)
                        .and_then(|m| self.model_boxes.get(&m.name.to_ascii_lowercase()))
                    {
                        body.seen = studio_views.see(boxes.placed(&body));
                    }
                    if body.seen.contains(&true) {
                        self.add_shadow(&body, entity_time);
                    }
                }
                out.scene.entities.push(r);
            }
        }
        let tempents = first_tempent..out.scene.entities.len();
        let mut added_tempent_client_model = self.client_models.len() != prev_client_models;
        // client.dll `0x10067440`: the ground shadow is the `ShadowIdx` sprite on a quad; with
        // no `ShadowIdx` yet (or `cl_shadows 0`) nothing is drawn.
        if cvars.cl_shadows
            && !self.shadow_origins_scratch.is_empty()
            && let Some(world) = self.collision.as_deref()
            && let Some(sprite) = self.models.resolve(fx.hud.shadow_index)
        {
            for &(origin, scale, seen) in &self.shadow_origins_scratch {
                if let Some(mut sh) = trace_retail_shadow(world, origin, scale, sprite) {
                    sh.seen = seen;
                    out.scene.shadows.push(sh);
                }
            }
        }
        self.apply_glow_occlusion(&mut out.scene, inputs.trace_glow, &mut out.hidden_glows);

        let own = match (prediction, cd) {
            (Some(p), _) if p.predicted => p.simorg,
            (_, Some(c)) => c.origin,
            _ => eye,
        };
        // Effects that are not entries of the pool (O(1) flat position lookup).
        let positions = &out.entity_positions;
        self.beam_sys.set_tracer_params(inputs.tracer);
        self.particles.set_tracer_params(inputs.tracer);
        for effect in fx.tempents.take_effects() {
            match effect {
                RenderEffect::Beam { time, effect } => {
                    let ctx = BeamPointCtx {
                        positions,
                        scene_entities: &out.scene.entities,
                        local: local_number,
                        own,
                        entity_time,
                    };
                    self.spawn_beam_effect(&ctx, time.max(now - 0.1), &effect);
                }
                other => self.take_effect(other, now),
            }
        }
        {
            let ctx = BeamPointCtx {
                positions: &out.entity_positions,
                scene_entities: &out.scene.entities,
                local: local_number,
                own,
                entity_time,
            };
            let mut sys = std::mem::take(&mut self.beam_sys);
            sys.step(now, game_step, &mut |e, a| self.beam_point(&ctx, e, a));
            self.beam_sys = sys;
        }
        for r in &out.scene.entities {
            if r.player && r.seen.contains(&true) {
                self.last_drawn_players
                    .insert(r.index, (r.clone(), entity_time));
            }
        }
        if scene_drawn {
            let velocity = match (prediction, cd) {
                (Some(p), _) if p.predicted => p.simvel,
                (_, Some(c)) => c.velocity,
                _ => Vec3::ZERO,
            };
            let frame = LibraryFrame {
                now,
                own,
                watched: obs_target_ent
                    .filter(|_| !matches!(observer_mode, 0 | 3))
                    .map(|e| e.origin),
                strength: if inputs.cl_weather {
                    f32::from(inputs.cl_weather_density.clamp(1, 3))
                } else {
                    0.0
                },
                eye: refdef.eye,
                lightstyles: &evaluate_lightstyles(&fx.hud.lightstyles, local_time),
                // The library culls with the picture itself, also without other players.
                views: StudioViews {
                    alone: false,
                    ..studio_views
                },
            };
            if frame.own.is_finite() && frame.watched.is_none_or(Vec3::is_finite) {
                self.find_pvs(frame.eye);
                self.emit_grass(out, &frame);
                let liquids = self.liquid_brushes(&emitted.entities);
                self.emit_weather(
                    out,
                    &frame,
                    fx.hud.weather,
                    velocity,
                    view_angles,
                    server_view.gravity,
                    &liquids,
                );
            }
        }
        self.emit_wall_puffs(out, now, entity_time);

        let prev_vm_anim = self.anim;
        let show_client_impacts = inputs.sv_cheats && matches!(inputs.sv_showimpacts, 1 | 2);
        self.max_smokepuffs = fx.max_smokepuffs;
        // The puffs of the walls count with the smoke of the guns and grenades.
        std::mem::swap(&mut self.smoke_list, &mut fx.tempents.smoke_list);
        out.decals_reset = self.forget_marks_of_last_round(fired);
        self.collect_bullet_impacts_into(
            fired,
            &emitted.entities,
            now,
            show_client_impacts,
            &mut out.impact_sounds,
        );
        std::mem::swap(&mut self.smoke_list, &mut fx.tempents.smoke_list);
        self.update_view_anim(fx, fired, weaponanim, viewmodel_index, inputs, is_demo);
        let unseen = self.populate_viewmodel_into(
            &mut out.viewmodel,
            local_time,
            !using_view_entity
                && match recorded {
                    Some(camera) => !camera.intermission && has_health,
                    None => alive || obs_in_eye,
                },
            hud_fov,
            viewmodel_index,
            inputs,
            viewmodel_is_mirrored(
                inputs.right_hand,
                prediction.is_some_and(|p| {
                    p.weapon_id == cs_clientcore::weapons_predict::weapon_id::KNIFE
                }),
                prediction.is_some_and(|p| p.holding_shield)
                    || cd.is_some_and(|c| c.holding_shield),
            ),
        );
        let clock = GunClock {
            local: local_time,
            client: client_time,
            frametime: inputs.frametime.clamp(0.0, 0.25),
            moved: client_time_moved,
            now,
        };
        self.gun_ends = None;
        if let Some(ref vm) = out.viewmodel {
            self.sample_viewmodel_events_into(
                vm,
                prev_vm_anim,
                clock,
                &refdef,
                &mut out.anim_sounds,
            );
        } else if let Some(vm) = unseen {
            self.light_of_unseen_gun(&vm, clock, &refdef);
        }
        // The gun runs its events before anything is drawn (`hw.dll` `0x10244610`), so the shells
        // take the light of this very shot along.
        self.move_lights_to_tempents(
            &out.scene.entities[tempents],
            &refdef,
            fov,
            inputs,
            !server_view.multiplayer,
            now,
        );
        let prev_mf_models = self.client_models.len();
        self.emit_muzzle_flashes(out, client_time);
        self.emit_shot_lights(out, client_time);
        self.emit_glows(out, now, dt);
        let own_number = local_number.filter(|_| !inputs.third_person);
        self.emit_voice_icons(out, own_number);
        if self.client_models.len() != prev_mf_models {
            added_tempent_client_model = true;
        }

        let mut entity_beams = Vec::new();
        let beam_clock = BeamClock {
            time: client_time,
            frame_time: f64::from(game_step),
            view: out.scene.view,
        };
        for e in emitted
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Beam)
        {
            let ctx = BeamPointCtx {
                positions: &out.entity_positions,
                scene_entities: &out.scene.entities,
                local: local_number,
                own,
                entity_time,
            };
            entity_beam(
                e,
                &mut |ent, att| self.beam_point(&ctx, ent, att),
                &beam_clock,
                &mut entity_beams,
            );
        }
        out.beams.append(&mut entity_beams);
        self.beam_sys.emit_fx(now, &mut out.beams);
        self.cull_beams(&mut out.beams, &studio_views);
        self.remember_seen(out.inset_pose.map_or(refdef.eye, |inset| inset.eye));
        self.particles.emit_fx(now, &mut out.beams);
        let palette = self.palette;
        self.particles.draw_retail(
            now,
            server_view.gravity,
            &|index| palette_color(palette.as_ref(), index),
            &mut out.beams,
            &mut out.points,
        );
        self.particles.set_eye(refdef.eye);
        self.draws_hitboxes = inputs.sv_cheats && inputs.sv_showhitboxes;
        if self.draws_hitboxes {
            self.emit_client_hitboxes(&out.scene.entities, &mut out.beams, entity_time);
        }
        out.stats.beams = out.beams.len();

        let waterlevel = prediction.map_or(0, |p| p.waterlevel.max(0) as u8);

        let viewmodel_lag = if using_view_entity {
            Vec3::ZERO
        } else {
            self.lag_state
                .update(out.scene.view.forward, dt, inputs.cl_viewmodel_lag)
        };

        out.eye = eye;
        out.refdef = refdef;
        if !out.map.no_world {
            self.drawn_angles = refdef.angles;
        }
        out.punch = punch;
        out.fov = fov;
        out.hud_fov = hud_fov;
        out.bob = refdef.bob;
        out.roll_deg = if placed.is_some() || fx.hud.intermission {
            0.0
        } else if refdef_input.dead && refdef_input.viewheight.z != 0.0 {
            80.0
        } else {
            refdef.angles.z - punch.z - shake_roll
        };
        out.shake_origin = shake_origin;
        out.shake_roll = shake_roll;
        out.viewmodel_lag = viewmodel_lag;
        out.lights = self.dlights.pack_uniform(eye);
        // Retail makes the night vision light while it draws the HUD, after the world: it counts
        // from the next frame on.
        if fx.hud.night_vision && self.traced {
            out.glows.push(night_vision_glow(refdef_input.simorg));
        } else if fx.hud.night_vision {
            self.dlights.add_light(night_vision_dlight(
                refdef_input.simorg,
                (frame_jitter(now, 0) % 51) as u8,
                now,
            ));
        }
        // Every light of the pool is alive in this frame. The end is taken out because the world
        // pass runs on the server's clock and the gun on ours, and the renderer compares the two.
        out.elights
            .extend(self.dlights.elights.iter().map(|l| DynamicLight {
                die: f64::INFINITY,
                ..*l
            }));
        self.dlights.fade(game_step);
        out.decals.append(&mut self.pending_decals);
        out.lightstyles = evaluate_lightstyles(&fx.hud.lightstyles, local_time);
        if let Some(bsp) = self.bsp.as_deref() {
            out.light_level =
                bsp.light_level(&self.face_rects, refdef.gun_origin, &out.lightstyles);
        }
        out.fog = fx.hud.fog.map(|f| {
            (
                [
                    f32::from(f.color[0]) / 255.0,
                    f32::from(f.color[1]) / 255.0,
                    f32::from(f.color[2]) / 255.0,
                ],
                f.density,
            )
        });
        // From the eyes of the player or of the one watched, and not over the map.
        if inputs.player_sight
            && (alive && observer_mode == 0 || obs_in_eye)
            && !inputs.third_person
            && out.engine_chase.is_none()
            && !using_view_entity
            && !out.map.no_world
            && !fx.hud.intermission
        {
            let eye = planes(refdef.eye, refdef.angles);
            let half = calc_vertical_fov_rad(fov, inputs.aspect, inputs.widescreen_yfov) * 0.5;
            // The black around the round picture of a sniper scope.
            let scope = (hud_fov < 45).then(|| half.tan());
            self.mark_players_seen(out, eye, scope);
        }
        let eyes = |p: &&PlayerPose| obs_in_eye && p.number == observed_target;
        out.watched = out.player_poses.iter().find(eyes).copied();
        out.listener_right = out.scene.view.right;
        out.waterlevel = waterlevel;
        out.radio_audio.extend(
            fx.hud
                .audio
                .drain(..)
                .map(|(sender, code, pitch)| (sender, code, pitch.clamp(0, 255) as u8)),
        );
        out.reload_sounds.extend(fx.hud.reload_sounds.drain(..));
        out.custom_decals.clear();
        if !fx.hud.custom_decals.is_empty() {
            out.custom_decals
                .extend(fx.hud.custom_decals.iter().map(|(&k, v)| (k, v.clone())));
        }
        out.alive = alive;
        out.observer_mode = observer_mode;
        out.observed_target = observed_target;
        if observed_target != 0 {
            fx.hud.last_player = observed_target;
        }
        out.last_player = fx.hud.last_player;
        out.is_demo = is_demo;

        added_tempent_client_model
    }

    #[cfg(test)]
    fn collect_bullet_impacts(
        &mut self,
        fired: &[FiredEvent],
        now: f64,
        show_client_impacts: bool,
    ) -> Vec<SoundStart> {
        let mut out = Vec::new();
        self.collect_bullet_impacts_into(fired, &[], now, show_client_impacts, &mut out);
        out
    }

    /// Whether a new round began (`events/decal_reset.sc`): the marks that are not drawn yet go,
    /// but not the sprays and those of the map.
    fn forget_marks_of_last_round(&mut self, fired: &[FiredEvent]) -> bool {
        let reset = fired.iter().any(|ev| matches!(ev.fx, EventFx::DecalReset));
        if reset {
            self.pending_decals.retain(|decal| decal.permanent);
        }
        reset
    }

    fn collect_bullet_impacts_into(
        &mut self,
        fired: &[FiredEvent],
        visible: &[VisibleEntity],
        now: f64,
        show_client_impacts: bool,
        sounds: &mut Vec<SoundStart>,
    ) {
        let Some(coll) = self.collision.clone() else {
            return;
        };
        if !fired
            .iter()
            .any(|ev| matches!(&ev.fx, EventFx::Weapon(w) if w.bullets.is_some()))
        {
            return;
        }
        for ev in fired {
            let EventFx::Weapon(w) = &ev.fx else {
                continue;
            };
            let Some(ref fire) = w.bullets else {
                continue;
            };
            // `EV_SetSolidPlayers(idx - 1)`: everyone but the shooter, the local player included.
            let players = visible
                .iter()
                .filter(|e| e.kind == EntityKind::Player && i32::from(e.number) != fire.entity);
            let players = players.filter_map(|e| {
                let mut state = e.state.clone();
                state.modelindex = e.modelindex;
                solid_player(e.number, &state, e.origin, e.angles)
            });
            let world = BulletWorld {
                coll: &coll,
                ents: self
                    .solids
                    .physents_slice()
                    .iter()
                    .cloned()
                    .chain(players)
                    .collect(),
                visible,
            };
            self.fire_bullets_retail(&world, fire, now, show_client_impacts, sounds);
        }
    }

    /// `EV_HLDM_FireBullets` of `client.dll` (`0x10001f60`): every pellet is traced; each hit plays the texture sound and the
    /// `EV_HLDM_DecalGunshot` effects, then the bullet is carried `power` units into the wall
    /// (the power falls with the material) and, when the wall is thin enough to leave it, the
    /// exit surface gets its decal, sparks and smoke too. `penetration` counts the surfaces the
    /// bullet may still go through; a shot further than the ammunition's distance stops at the
    /// first one.
    #[allow(clippy::too_many_arguments)]
    fn fire_bullets_retail(
        &mut self,
        world: &BulletWorld<'_>,
        fire: &cs_clientcore::events::BulletFire,
        now: f64,
        show_client_impacts: bool,
        sounds: &mut Vec<SoundStart>,
    ) {
        if fire.penetration == 0 || !fire.origin.is_finite() || !fire.distance.is_finite() {
            return;
        }
        let mut rng = FxRandom::new(u64::from(fire.random_seed) ^ 0x5DEE_CE66_D000_0000);
        let (table_power, pen_distance) = fire.bullet.client_penetration();
        // These live across the pellets of one call, as the locals of the original do.
        let mut power = table_power;
        let mut style = ImpactStyle {
            rgb: [40, 40, 40],
            scale: 0.4,
        };
        for _ in 0..fire.shots.min(32) {
            let dir = if matches!(fire.bullet, BulletType::Buckshot) {
                // A circular gaussian: the sum of two draws per axis, rejected outside the unit disc.
                let (x, y) = loop {
                    let x = rng.float(-0.5, 0.5) + rng.float(-0.5, 0.5);
                    let y = rng.float(-0.5, 0.5) + rng.float(-0.5, 0.5);
                    if x * x + y * y <= 1.0 {
                        break (x, y);
                    }
                };
                fire.forward + fire.right * (x * fire.spread[0]) + fire.up * (y * fire.spread[1])
            } else {
                fire.forward + fire.right * fire.spread[0] + fire.up * fire.spread[1]
            };
            let mut distance = fire.distance;
            let mut src = fire.origin;
            let mut end = src + dir * distance;
            let mut penetration = fire.penetration;
            let mut sparks = false;
            for _pass in 0..16 {
                let tr = world.trace(src, end);
                let travelled = tr.fraction * distance;
                if travelled <= 0.0 || tr.fraction >= 1.0 {
                    break;
                }
                penetration = if travelled <= pen_distance {
                    penetration - 1
                } else {
                    0
                };
                // `sub_100029F0` (`EV_HLDM_CheckTexture`): a hit on an entity has texture type 0
                // (flesh for a player), only the world is looked up. Buckshot (type 4) never
                // calls it at all: no texture sound, and the previous (initially zero) type.
                let buckshot = matches!(fire.bullet, BulletType::Buckshot);
                let tex = if !buckshot && tr.body == Some(true) {
                    b'F'
                } else if buckshot || tr.entity != 0 {
                    0
                } else {
                    world
                        .coll
                        .trace_texture(0, src, end)
                        .map_or(0, |name| bullet_texture_type(&self.materials, name))
                };
                if !buckshot {
                    sounds.push(crate::audio::retail_texture_sound(tex, tr.pos, &mut rng));
                }
                let factor = match tex {
                    b'C' => {
                        style.rgb = [65, 65, 65];
                        sparks = true;
                        0.25
                    }
                    b'G' | b'V' => {
                        sparks = true;
                        0.5
                    }
                    b'M' => {
                        sparks = true;
                        0.15
                    }
                    b'P' => {
                        sparks = true;
                        0.4
                    }
                    b'T' => {
                        sparks = true;
                        0.65
                    }
                    b'W' => {
                        style.rgb = [75, 42, 15];
                        style.scale = 0.5;
                        sparks = false;
                        1.0
                    }
                    _ => 1.0,
                };
                power = (f64::from(power) * factor) as i32;
                self.decal_gunshot(
                    &tr,
                    tex,
                    style,
                    sparks,
                    now,
                    show_client_impacts,
                    &mut rng,
                    sounds,
                );
                if penetration <= 0 {
                    break;
                }
                distance = (distance - travelled) * 0.5;
                src = tr.pos + dir * power as f32;
                end = src + dir * distance;
                // Walk the wall one unit at a time for the point where it ends: a unit that
                // starts inside it and finishes in the open is the exit surface.
                for i in 1..power.max(1) {
                    let probe_start = tr.pos + dir * i as f32;
                    let probe_end = probe_start + dir;
                    let probe = world.trace(probe_start, probe_end);
                    if probe.start_solid
                        && !probe.all_solid
                        && world.coll.point_contents(probe_end, Hull::Point) == CONTENTS_EMPTY
                    {
                        let exit = world.trace(probe_end, probe_start);
                        self.decal_gunshot(
                            &exit,
                            tex,
                            style,
                            sparks,
                            now,
                            show_client_impacts,
                            &mut rng,
                            sounds,
                        );
                        break;
                    }
                }
            }
        }
    }

    /// `EV_HLDM_DecalGunshot` (`client.dll`) on a brush surface: bullet-impact particles, the
    /// ricochet whine, the decal (`{bproof1` on a translucent brush, else `{shot1..5`), the
    /// metal-spark streak splash and the wall-puff smoke.
    #[allow(clippy::too_many_arguments)]
    fn decal_gunshot(
        &mut self,
        hit: &BulletTrace,
        tex: u8,
        style: ImpactStyle,
        sparks: bool,
        now: f64,
        show_client_impacts: bool,
        rng: &mut FxRandom,
        sounds: &mut Vec<SoundStart>,
    ) {
        // Only `SOLID_BSP` gets anything: no decal, whine, sparks or smoke on a player.
        if hit.body.is_some() {
            return;
        }
        // `sub_10001DA0`: a breakable (`classnumber == 1`) takes `{break1..3`, a translucent
        // brush `{bproof1`, anything else `{shot1..5`.
        let decal_name = if hit.classnumber == 1 {
            format!("{{break{}", rng.long(0, 2) + 1)
        } else if hit.plain {
            format!("{{shot{}", rng.long(0, 4) + 1)
        } else {
            "{bproof1".to_string()
        };
        self.particles.spawn_effect(
            now,
            &cs_clientcore::tempents::ParticleEffect::BulletImpact { position: hit.pos },
        );
        if let Some(s) = crate::audio::retail_ricochet_sound(tex, hit.pos, rng) {
            sounds.push(s);
        }
        if show_client_impacts {
            let half = Vec3::splat(2.0);
            let blue = [60, 140, 255];
            self.particles
                .debug_box(now, hit.pos - half, hit.pos + half, 4.0, blue);
        }
        if self.pending_decals.len() < 128 {
            self.pending_decals.push(DecalSpawn {
                origin: hit.pos,
                decal_name,
                half_size: 4.0,
                permanent: false,
                player_spray: None,
                entity_index: hit.entity,
                model_index: self
                    .models
                    .resolve(i32::from(hit.modelindex))
                    .map_or(0, |handle| handle.0),
            });
        }
        if sparks {
            let direction = Vec3::new(
                rng.float(4.0, 10.0) * hit.normal.x,
                rng.float(4.0, 10.0) * hit.normal.y,
                rng.float(4.0, 10.0) * hit.normal.z,
            );
            let speed = rng.float(4.0, 10.0);
            let count = rng.long(15, 30);
            self.particles.spawn_effect(
                now,
                &cs_clientcore::tempents::ParticleEffect::StreakSplash {
                    start: hit.pos,
                    direction,
                    color: 4,
                    count: count as u16,
                    speed,
                    random_velocity: 75,
                },
            );
        }
        self.spawn_wall_puff(hit.pos + hit.normal * 5.0, hit.normal, 25, style, now, rng);
    }

    /// `EV_HLDM_CreateSmoke` with smoke type 2: one of `wall_puff1..4.spr` drifting off the
    /// surface, additive at render amount 150, played at 35 fps.
    fn spawn_wall_puff(
        &mut self,
        origin: Vec3,
        dir: Vec3,
        speed: i32,
        style: ImpactStyle,
        now: f64,
        rng: &mut FxRandom,
    ) {
        if !self.smoke_list.admit(now, self.max_smokepuffs) {
            return;
        }
        let sprite = WALL_PUFF_SPRITES[rng.long(0, 3) as usize];
        let scale = rng.float(0.0, style.scale * 0.5) + style.scale;
        let speed = speed + rng.long(0, 5);
        self.wall_puffs.push(ActiveWallPuff {
            sprite,
            origin,
            vel: dir * speed as f32,
            frame: 0.0,
            amt: WALL_PUFF_AMT,
            scale,
            rgb: style.rgb,
        });
    }

    /// Moves the wall puffs by one frame. The smoke's update callback (`wind` variant,
    /// `client.dll` `0x10003030`) runs once per drawn frame whatever the frame rate, and here
    /// [`Self::effect_steps`] times: after
    /// frame 7 of the sprite the drift slows (`0.97`) and rises, after frame 6 the shared wind (a
    /// build-up per axis whose direction flips on a `1/11` draw once it is past 3) pushes the
    /// puff sideways.
    fn step_wall_puffs(&mut self, now: f64) {
        let dt = (now - self.puff_clock).clamp(0.0, 0.25) as f32;
        self.puff_clock = now;
        if dt <= 0.0 {
            return;
        }
        let Self {
            wall_puffs,
            puff_wind: wind,
            puff_rng: rng,
            collision,
            effect_steps,
            ..
        } = self;
        wall_puffs.retain_mut(|p| {
            let from = p.origin;
            p.origin += p.vel * dt;
            p.frame += dt * WALL_PUFF_FPS;
            if p.frame >= WALL_PUFF_FRAMES {
                return false;
            }
            // `FTENT_COLLIDEWORLD`: a puff that runs into the world is thrown back along the
            // surface by its hit callback (`0x10002dc0`) and covers the way to the wall at the
            // new speed.
            if let Some(tr) = collision
                .as_ref()
                .map(|c| c.trace_world(from, p.origin, Hull::Point))
                && tr.fraction < 1.0
                && !tr.start_solid
            {
                p.vel = wall_puff_hit_velocity(p.vel, tr.plane_normal);
                p.origin = from + p.vel * (tr.fraction * dt);
            }
            for _ in 0..*effect_steps {
                if p.frame > 7.0 {
                    p.vel.x *= 0.97;
                    p.vel.y *= 0.97;
                    p.vel.z = (p.vel.z * 0.97 + 0.7).min(70.0);
                }
                if p.frame > 6.0 {
                    for axis in 0..2 {
                        wind.acc[axis] = (wind.acc[axis] + 0.075).min(5.0);
                        let push = wind.acc[axis];
                        p.vel[axis] += if wind.dir[axis] == 1 { push } else { -push };
                    }
                    // The y axis flips first, then x (the order of the original).
                    for axis in [1usize, 0] {
                        if rng.long(0, 10) == 0 && wind.acc[axis] > 3.0 {
                            wind.acc[axis] = 0.0;
                            wind.dir[axis] = 1 - wind.dir[axis];
                        }
                    }
                }
            }
            true
        });
    }

    fn emit_wall_puffs(&mut self, out: &mut FrameView, now: f64, entity_time: f32) {
        self.step_wall_puffs(now);
        let faded = u8::try_from(self.effect_steps).unwrap_or(u8::MAX);
        for i in 0..self.wall_puffs.len() {
            let p = &mut self.wall_puffs[i];
            p.amt = p.amt.saturating_sub(faded);
            let p = *p;
            let Some(handle) = self.client_handle(p.sprite) else {
                continue;
            };
            let mut r = RenderEntity::new(6300u16.wrapping_add(i as u16), handle, p.origin);
            r.frame = p.frame;
            r.animtime = entity_time;
            r.framerate = WALL_PUFF_FPS;
            r.scale = p.scale;
            r.rendermode = EntRenderMode::TransAdd;
            r.renderamt = p.amt;
            r.rendercolor = p.rgb;
            out.scene.entities.push(r);
            out.stats.sprites += 1;
        }
    }

    fn emit_client_hitboxes(
        &mut self,
        entities: &[RenderEntity],
        beams: &mut Vec<FxBeam>,
        now_sec: f32,
    ) {
        let Some(ref vfs) = self.vfs else {
            return;
        };
        for ent in entities {
            if (ent.effects & EF_NODRAW) != 0 || !ent.player {
                continue;
            }
            let Some(entry) = self.models.get(ent.model) else {
                continue;
            };
            if entry.kind != ModelKind::Studio {
                continue;
            }
            let key = entry.name.to_ascii_lowercase();
            let mdl = self
                .hitbox_models
                .entry(key)
                .or_insert_with(|| StudioModel::load(vfs, &entry.name).ok().map(Arc::new))
                .clone();
            let Some(mdl) = mdl else {
                continue;
            };
            if mdl.hitboxes.is_empty() || mdl.sequences.is_empty() {
                continue;
            }
            let seq_idx = (ent.sequence.max(0) as usize).min(mdl.sequences.len() - 1);
            let seq = &mdl.sequences[seq_idx];
            let frame = studio_frame(
                ent.frame,
                ent.animtime,
                ent.framerate,
                now_sec,
                seq.fps,
                seq.num_frames,
                seq.flags & STUDIO_LOOPING != 0,
            );
            let bones = mdl.evaluate_bones_full(&cs_assets::mdl::BoneEvalParams {
                sequence: seq_idx,
                frame,
                loop_anim: seq.flags & STUDIO_LOOPING != 0,
                blending: ent.blending,
                controller: ent.controllers,
                mouth: ent.mouth,
                prev_sequence: None,
                gait: ent
                    .gait
                    .map(|(gs, gf)| ((gs.max(0) as usize).min(mdl.sequences.len() - 1), gf)),
            });
            let ent_mat = crate::render::scene::studio_matrix(ent.origin, ent.angles, ent.scale);
            const EDGES: [(usize, usize); 12] = [
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 0),
                (4, 5),
                (5, 6),
                (6, 7),
                (7, 4),
                (0, 4),
                (1, 5),
                (2, 6),
                (3, 7),
            ];
            // The server traces the box of the shield only for a player who has one.
            let shield = (ent.attached.and_then(|held| self.models.get(held)))
                .is_some_and(|held| held.name.to_ascii_lowercase().contains("shield"));
            for (i, hb) in mdl.hitboxes.iter().enumerate() {
                if i == SHIELD_HITBOX && !shield {
                    continue;
                }
                let Some(bm) = bones.get(hb.bone) else {
                    continue;
                };
                let m = ent_mat * *bm;
                let lo = hb.bbmin;
                let hi = hb.bbmax;
                let corners = [
                    m.transform_point3(Vec3::new(lo[0], lo[1], lo[2])),
                    m.transform_point3(Vec3::new(hi[0], lo[1], lo[2])),
                    m.transform_point3(Vec3::new(hi[0], hi[1], lo[2])),
                    m.transform_point3(Vec3::new(lo[0], hi[1], lo[2])),
                    m.transform_point3(Vec3::new(lo[0], lo[1], hi[2])),
                    m.transform_point3(Vec3::new(hi[0], lo[1], hi[2])),
                    m.transform_point3(Vec3::new(hi[0], hi[1], hi[2])),
                    m.transform_point3(Vec3::new(lo[0], hi[1], hi[2])),
                ];
                let color = match hb.group {
                    1 => [1.0, 0.2, 0.2, 0.95],
                    2 | 3 => [1.0, 0.55, 0.15, 0.95],
                    4 | 5 => [1.0, 0.95, 0.2, 0.95],
                    6 | 7 => [0.25, 0.9, 0.35, 0.95],
                    _ => [0.85, 0.85, 0.85, 0.9],
                };
                for (a, b) in EDGES {
                    beams.push(FxBeam::flat(corners[a], corners[b], 0.9, color, true));
                }
            }
        }
    }

    fn ensure_seq_cache_entry(&mut self, lower_path: &str) {
        if self.vm_seq_cache.contains_key(lower_path) {
            return;
        }
        self.read_sequences(lower_path, None);
    }

    /// Reads the boxes and the sequences of a model file. `known`: the model of that file.
    fn read_sequences(&mut self, lower_path: &str, known: Option<&StudioModel>) {
        let bytes = (self.vfs.as_ref()).and_then(|vfs| vfs.read_bytes(lower_path).ok());
        let metas = bytes.and_then(|bytes| {
            if let Some(boxes) = ModelBoxes::parse(&bytes) {
                self.model_boxes.insert(lower_path.to_string(), boxes);
            }
            match known {
                Some(model) => Some(sequence_metas(model, &bytes)),
                None => {
                    let model = StudioModel::parse(&bytes).ok()?;
                    Some(sequence_metas(&model, &bytes))
                }
            }
        });
        self.vm_seq_cache
            .insert(lower_path.to_string(), metas.unwrap_or_default());
    }

    /// Takes over the models the renderer read for a new map. A gun or a body that the view reads
    /// itself when it is first needed, in the middle of a fight, costs up to 30 ms.
    pub fn share_models<'a>(
        &mut self,
        models: impl Iterator<Item = (&'a str, &'a Arc<StudioModel>)>,
    ) {
        for (path, model) in models {
            let path = path.to_ascii_lowercase();
            if !self.vm_seq_cache.contains_key(&path) {
                self.read_sequences(&path, Some(model));
            }
            self.hitbox_models
                .entry(path)
                .or_insert_with(|| Some(Arc::clone(model)));
        }
    }

    fn load_studio_model_cached(&mut self, model_path: &str) -> Option<Arc<StudioModel>> {
        let vfs = self.vfs.as_ref()?;
        let key = model_path.to_ascii_lowercase();
        self.hitbox_models
            .entry(key)
            .or_insert_with(|| StudioModel::load(vfs, model_path).ok().map(Arc::new))
            .clone()
    }

    /// The attachments of the view model as it is drawn, and how many of them its model has.
    fn viewmodel_attachments(
        &mut self,
        vm: &ViewmodelView,
        cur_frame: f32,
        looping: bool,
        view: &RefdefView,
    ) -> Option<([Vec3; 4], usize)> {
        let gun = view.gun_angles;
        let mdl = self.load_studio_model_cached(&vm.path)?;
        if mdl.sequences.is_empty() || mdl.attachments.is_empty() {
            return None;
        }
        let seq_idx = (vm.sequence.max(0) as usize).min(mdl.sequences.len() - 1);
        let bones = mdl.evaluate_bones_full(&cs_assets::mdl::BoneEvalParams {
            sequence: seq_idx,
            frame: cur_frame,
            loop_anim: looping,
            ..Default::default()
        });
        let vm_xf = viewmodel_transform_with_angles(
            view.gun_origin,
            gun.y,
            gun.x,
            gun.z,
            Vec3::ZERO,
            vm.right_hand,
        );
        let at = mdl.evaluate_attachments(vm_xf, &bones);
        at.iter()
            .all(|p| p.is_finite())
            .then_some((at, mdl.attachments.len().min(4)))
    }

    fn resolve_viewmodel_muzzle_pos(
        vm: &ViewmodelView,
        at: Option<([Vec3; 4], usize)>,
        view: &RefdefView,
        attachment: usize,
    ) -> Vec3 {
        if let Some((at, _)) = at {
            return at[attachment.min(3)];
        }
        let gun = view.gun_angles;
        let (fwd, right, up) = crate::render::scene::angle_vectors(gun);
        let side = if vm.right_hand { 1.0 } else { -1.0 };
        let att_side = if attachment == 1 { -side } else { side };
        view.gun_origin + fwd * 24.0 + right * (6.0 * att_side) - up * 4.0
    }

    /// Notes the ground shadow of a drawn model. The game's own player renderer (`client.dll`
    /// `0x1004cc00`) draws one below the pelvis of every player, bodies on the ground included;
    /// its other one (`0x10066b50`) below the origin of every model with `hostage` in its name,
    /// dead or alive.
    fn add_shadow(&mut self, r: &RenderEntity, entity_time: f32) {
        let Some(scale) = shadow_scale(r, &self.models) else {
            return;
        };
        let origin = if scale == PLAYER_SHADOW {
            self.player_pelvis_world_origin(r, entity_time)
                .unwrap_or(r.origin)
        } else {
            r.origin
        };
        self.shadow_origins_scratch.push((origin, scale, r.seen));
    }

    /// World-space origin of `"Bip01 Pelvis"` for a posed player model, matching retail
    /// `client.dll:0x1004d2e3..0x1004d348` (`bonetransform[pelvis][0..2][3]`).
    /// Returns `None` when no VFS/MDL is available or the model has no `"Bip01 Pelvis"` bone.
    fn player_pelvis_world_origin(&mut self, r: &RenderEntity, entity_time: f32) -> Option<Vec3> {
        self.vfs.as_ref()?;
        let path = self.models.get(r.model).map(|e| e.name.clone())?;
        let mdl = self.load_studio_model_cached(&path)?;
        let pelvis = mdl.pelvis_bone_index()?;
        if mdl.sequences.is_empty() {
            return None;
        }
        let seq_idx = (r.sequence.max(0) as usize).min(mdl.sequences.len() - 1);
        let seq = &mdl.sequences[seq_idx];
        let frame = studio_frame(
            r.frame,
            r.animtime,
            r.framerate,
            entity_time,
            seq.fps,
            seq.num_frames,
            (seq.flags & STUDIO_LOOPING) != 0,
        );
        let prev_sequence = r.prev_sequence.map(|(ps, pf, w)| {
            let pi = (ps.max(0) as usize).min(mdl.sequences.len() - 1);
            let p_loop = (mdl.sequences[pi].flags & STUDIO_LOOPING) != 0;
            (pi, pf, p_loop, w)
        });
        let gait = r
            .gait
            .map(|(gs, gf)| ((gs.max(0) as usize).min(mdl.sequences.len() - 1), gf));
        let bones = mdl.evaluate_bones_full_ex(
            &cs_assets::mdl::BoneEvalParams {
                sequence: seq_idx,
                frame,
                loop_anim: (seq.flags & STUDIO_LOOPING) != 0,
                blending: r.blending,
                controller: r.controllers,
                mouth: r.mouth,
                prev_sequence,
                gait,
            },
            r.prev_seq_blending,
        );
        let bm = *bones.get(pelvis)?;
        let ent_mat = crate::render::scene::studio_matrix(r.origin, r.angles, r.scale);
        let pos = (ent_mat * bm).w_axis.truncate();
        pos.is_finite().then_some(pos)
    }

    /// The four attachments of a drawn entity (`ent->attachment`), where flashes, lights and beams
    /// start. The game's own player renderer (`client.dll` `0x1004cc00`) takes those of the weapon
    /// in the hands when it has any, and does not look at the player's then. What the model has no
    /// attachment for is the origin of the entity, where every frame puts all four
    /// (`hw.dll` `0x1019e5e0`), and so are they all when the entity is in none of the pictures.
    /// Those of a player stay where they were when it was last drawn (`0x1019fa40` leaves them).
    fn entity_attachments(&mut self, r: &RenderEntity, entity_time: f32) -> [Vec3; 4] {
        let last = if r.player && !r.seen.contains(&true) {
            self.last_drawn_players.remove(&r.index)
        } else {
            None
        };
        let (r, entity_time) = match &last {
            Some((last, time)) => (last, *time),
            None => (r, entity_time),
        };
        let at = self
            .posed_attachments(r, entity_time)
            .filter(|at| at.iter().all(|p| p.is_finite()))
            .unwrap_or([r.origin; 4]);
        if let Some(last) = last {
            self.last_drawn_players.insert(last.0.index, last);
        }
        at
    }

    /// The attachments of an entity as it stands now, drawn or not: light comes round corners.
    fn ends_of(&mut self, r: &RenderEntity, entity_time: f32) -> Option<[Vec3; 4]> {
        let mut r = r.clone();
        r.seen = [true; 2];
        self.posed_attachments(&r, entity_time)
            .filter(|at| at.iter().all(|p| p.is_finite()))
    }

    fn posed_attachments(&mut self, r: &RenderEntity, entity_time: f32) -> Option<[Vec3; 4]> {
        #[cfg(test)]
        {
            self.poses += 1;
        }
        if self.vfs.is_none() || !r.seen.contains(&true) {
            return None;
        }
        let path = self.models.get(r.model)?.name.clone();
        let mdl = self.load_studio_model_cached(&path)?;
        if mdl.sequences.is_empty() {
            return None;
        }
        let seq_idx = (r.sequence.max(0) as usize).min(mdl.sequences.len() - 1);
        let seq = &mdl.sequences[seq_idx];
        let frame = studio_frame(
            r.frame,
            r.animtime,
            r.framerate,
            entity_time,
            seq.fps,
            seq.num_frames,
            (seq.flags & STUDIO_LOOPING) != 0,
        );
        let prev_sequence = r.prev_sequence.map(|(ps, pf, w)| {
            let ps = (ps.max(0) as usize).min(mdl.sequences.len() - 1);
            let looping = (mdl.sequences[ps].flags & STUDIO_LOOPING) != 0;
            (ps, pf, looping, w)
        });
        let params = cs_assets::mdl::BoneEvalParams {
            sequence: seq_idx,
            frame,
            loop_anim: (seq.flags & STUDIO_LOOPING) != 0,
            blending: r.blending,
            controller: r.controllers,
            mouth: r.mouth,
            prev_sequence,
            gait: r
                .gait
                .map(|(gs, gf)| ((gs.max(0) as usize).min(mdl.sequences.len() - 1), gf)),
        };
        let bones = mdl.evaluate_bones_full_ex(&params, r.prev_seq_blending);
        let ent_mat = crate::render::scene::studio_matrix(r.origin, r.angles, r.scale);
        let weapon = r
            .attached
            .and_then(|h| self.models.get(h))
            .map(|e| e.name.clone());
        if let Some(weapon) = weapon.and_then(|path| self.load_studio_model_cached(&path))
            && !weapon.attachments.is_empty()
        {
            let bones = weapon.evaluate_bones_merged(&mdl, &bones);
            return Some(weapon.evaluate_attachments(ent_mat, &bones));
        }
        Some(mdl.evaluate_attachments(ent_mat, &bones))
    }

    /// The muzzle flash events of a drawn entity's own sequence (for players the `ref_shoot_*`
    /// kind of the player model, not the weapon model), and the light of `EF_MUZZLEFLASH`.
    fn play_entity_muzzle_events(
        &mut self,
        r: &RenderEntity,
        e: &VisibleEntity,
        client_time: f64,
        frametime: f64,
        now: f64,
    ) {
        let entity_time = client_time as f32;
        if (r.effects & EF_NODRAW) != 0 {
            return;
        }
        // The original shows no flash of a gun that is out of sight, but its light is seen.
        let seen = r.seen.contains(&true);
        if !seen && !self.traced {
            return;
        }
        if seen && e.state.effects & ef::MUZZLEFLASH != 0 {
            let at = self.entity_attachments(r, entity_time)[0];
            self.add_muzzle_elight(at, now);
        }
        let Some(name) = self
            .models
            .get(r.model)
            .map(|m| m.name.to_ascii_lowercase())
        else {
            return;
        };
        let Some(meta) = self
            .vm_seq_cache
            .get(&name)
            .and_then(|v| v.get(r.sequence.max(0) as usize))
        else {
            return;
        };
        let frame = studio_frame(
            r.frame,
            r.animtime,
            r.framerate,
            entity_time,
            meta.fps,
            meta.num_frames,
            meta.looping,
        );
        let step = f64::from(r.framerate) * frametime * f64::from(meta.fps);
        let just_started = !meta.looping && e.latched.sequencetime == r.animtime;
        let due: Vec<(usize, &'static str, f32)> = meta
            .events
            .iter()
            .filter(|ev| studio_event_due(ev.frame, frame, step, just_started))
            .filter_map(|ev| {
                let attachment = muzzle_event_attachment(ev.event)?;
                let (sprite, scale) = parse_muzzleflash_options(&ev.options);
                Some((attachment, sprite, scale))
            })
            .collect();
        if due.is_empty() {
            return;
        }
        let quiet = (1..=32).contains(&r.index) && self.silenced & (1 << (r.index - 1)) != 0;
        if self.traced
            && !quiet
            && let Some(ends) = self.ends_of(r, entity_time)
        {
            for &(attachment, _, scale) in &due {
                let gun = (r.index, attachment as u8);
                self.add_shot_light(gun, ends[attachment], eye_of(r), scale, client_time);
            }
        }
        if !seen {
            return;
        }
        let attachments = self.entity_attachments(r, entity_time);
        for (attachment, sprite, scale) in due {
            self.add_muzzle_flash(sprite, scale, attachments[attachment], client_time);
        }
    }

    /// `EF_MUZZLEFLASH` (`hw.dll` `0x101f1120`): a small light that reaches models only.
    fn add_muzzle_elight(&mut self, origin: Vec3, now: f64) {
        self.dlights.add_light(DynamicLight {
            key: 0,
            entity_light: true,
            origin,
            radius: 16.0,
            color: [255, 192, 64],
            die: now + 0.05,
            decay: 320.0,
        });
    }

    /// A quirk of `R_StudioEntityLight` (`hw.dll` `0x101f1860`): it moves every light with the
    /// key of the drawn model to that model, for good. Muzzle lights have key 0, and so have the
    /// temp entities. Each shell that is drawn takes the light along, and the gun, drawn last, is
    /// lit from the last of them: from the new shell, or hardly at all from an older one that is
    /// still on the screen.
    fn move_lights_to_tempents(
        &mut self,
        tempents: &[RenderEntity],
        view: &RefdefView,
        fov: f32,
        inputs: &ViewInputs,
        alone: bool,
        now: f64,
    ) {
        let muzzle = |l: &DynamicLight| l.key & 0x0FFF == 0 && l.radius > 0.0 && l.die > now;
        if !self.dlights.elights.iter().any(muzzle) {
            return;
        }
        // The box of a model without one of its own, which is every shell and gib.
        let half = Vec3::splat(16.0);
        let yfov = inputs.widescreen_yfov;
        let planes = SidePlanes::new(view.eye, view.angles, fov, inputs.aspect, yfov);
        let seen = |mins: Vec3, maxs: Vec3| {
            if alone {
                planes.box_ahead(mins, maxs)
            } else {
                planes.show_box(mins, maxs)
            }
        };
        let drawn = |e: &&RenderEntity| {
            self.models
                .get(e.model)
                .is_some_and(|m| m.kind == ModelKind::Studio)
                && seen(e.origin - half, e.origin + half)
        };
        // Drawn last: the nearest see-through model, else the oldest one (retail's list starts
        // with the newest entry, ours with the oldest).
        let far = |e: &RenderEntity| (e.origin - view.eye).length_squared();
        let last = tempents
            .iter()
            .filter(drawn)
            .filter(|e| e.rendermode != EntRenderMode::Normal)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .or_else(|| tempents.iter().find(drawn))
            .map(|e| e.origin);
        if let Some(origin) = last {
            for l in self.dlights.elights.iter_mut().filter(|l| muzzle(l)) {
                l.origin = origin;
            }
        }
    }

    /// `R_MuzzleFlash` (`hw.dll` `0x101b3150`): a sprite at a fixed place with a random frame and
    /// a random roll, up to 20 degrees for the first sprite and any angle for the others.
    fn add_muzzle_flash(&mut self, sprite_path: &'static str, scale: f32, origin: Vec3, now: f64) {
        let index = MUZZLEFLASH_SPRITES
            .iter()
            .position(|s| *s == sprite_path)
            .unwrap_or(0);
        let frames = match self.flash_frames[index] {
            Some(n) => n,
            None => {
                let n = self
                    .vfs
                    .as_ref()
                    .and_then(|vfs| GoldSrcSprite::load(vfs, sprite_path).ok())
                    .map_or(1, |s| s.entries.len().max(1) as i32);
                self.flash_frames[index] = Some(n);
                n
            }
        };
        if self.muzzle_flashes.len() >= MAX_MUZZLE_FLASHES {
            return;
        }
        let frame = self.flash_rng.long(0, frames - 1) as f32;
        let roll_deg = self.flash_rng.long(0, if index == 0 { 20 } else { 359 }) as f32;
        self.muzzle_flashes.push(ActiveMuzzleFlash {
            sprite_path,
            origin,
            roll_deg,
            scale,
            frame,
            die: (now + MUZZLEFLASH_LIFE_SECS) as f32,
        });
    }

    /// The original shows a small flash at a silencer too, but there is none to give light.
    fn note_silencers(&mut self, fired: &[FiredEvent]) {
        for ev in fired {
            let EventFx::Weapon(w) = &ev.fx else {
                continue;
            };
            let Some(bit) = u32::try_from(w.entity - 1).ok().filter(|b| *b < 32) else {
                continue;
            };
            let quiet = match w.weapon {
                "m4a1" => ev.args.bparam1 != 0,
                "usp" => ev.args.bparam2 != 0,
                "tmp" => true,
                _ => false,
            };
            self.silenced = self.silenced & !(1 << bit) | u32::from(quiet) << bit;
        }
    }

    fn add_shot_light(&mut self, gun: (u16, u8), at: Vec3, from: Vec3, scale: f32, fired: f64) {
        // One for each barrel: an event of frame 0 can play twice for one shot.
        self.shot_lights.retain(|s| s.gun != gun);
        if self.shot_lights.len() < MAX_MUZZLE_FLASHES {
            self.shot_lights.push(ShotLight {
                gun,
                at,
                from,
                scale,
                fired,
            });
        }
    }

    /// A sound the game starts. That of a flashbang is all that tells of its burst.
    pub fn hear(&mut self, sound: &SoundStart, now: f64) {
        const NAME: &str = "weapons/flashbang-";
        if self.traced
            && sound.name.as_ref().is_some_and(|n| n.starts_with(NAME))
            && self.bursts.len() < 32
        {
            self.bursts.push((sound.origin, now));
        }
    }

    /// The light of `r_rtx 3` for what glows and is no sprite, beam or shot.
    fn emit_glows(&mut self, out: &mut FrameView, now: f64, dt: f32) {
        if !self.traced {
            self.bursts.clear();
            self.told_elights.clear();
            return;
        }
        out.glows.append(&mut self.flashlights);
        let age = |from: f64| (now - from) / BURST_LIGHT_SECS;
        self.bursts.retain(|b| (-1.0..1.0).contains(&age(b.1)));
        let left = |from| (1.0 - age(from).max(0.0)) as f32;
        out.glows
            .extend(self.bursts.iter().map(|b| burst_light(b.0, left(b.1))));
        self.told_elights.retain(|(l, from)| {
            let age = (now - from) / (l.die - from).max(1e-3);
            l.die > now && age > -1.0 && l.radius > 0.0
        });
        for (l, _) in &mut self.told_elights {
            out.glows.push(told_light(l));
            l.radius -= l.decay * dt;
        }
        let shells = out.scene.entities.iter().filter(|e| {
            e.renderfx == RENDERFX_GLOW_SHELL
                && e.effects & EF_NODRAW == 0
                && self
                    .models
                    .get(e.model)
                    .is_some_and(|m| m.kind == ModelKind::Studio)
        });
        out.glows.extend(shells.map(shell_light));
    }

    fn emit_shot_lights(&mut self, out: &mut FrameView, now: f64) {
        if !self.traced {
            self.shot_lights.clear();
            return;
        }
        // The clock can be set back.
        let age = |s: &ShotLight| ((now - s.fired) / FLASH_LIGHT_SECS) as f32;
        self.shot_lights.retain(|s| (-1.0..1.0).contains(&age(s)));
        // The light stays at the end of the barrel while the gun moves on.
        let mut lights = std::mem::take(&mut self.shot_lights);
        for s in &mut lights {
            let end = usize::from(s.gun.1).min(3);
            if s.gun.0 == 0 {
                if let Some((ends, eye)) = self.gun_ends {
                    (s.at, s.from) = (ends[end], eye);
                }
            } else if let Some(r) = out.scene.entities.iter().find(|r| r.index == s.gun.0)
                && let Some(ends) = self.ends_of(r, out.scene.time)
            {
                (s.at, s.from) = (ends[end], eye_of(r));
            }
        }
        self.shot_lights = lights;
        out.flashes
            .extend(self.shot_lights.iter().map(|s| GunFlash {
                at: s.at,
                gun: s.gun,
                from: s.from,
                scale: s.scale,
                strength: (1.0 - age(s).max(0.0)).powi(2),
            }));
    }

    fn liquid_brushes(&self, entities: &[VisibleEntity]) -> Vec<LiquidBrush> {
        const CONTENTS_LADDER: i32 = -16;
        entities
            .iter()
            .filter(|e| {
                e.model == CoreModelKind::Brush
                    && e.state.solid == 0
                    && e.state.skin != 0
                    && i32::from(e.state.skin) != CONTENTS_LADDER
            })
            .filter_map(|e| {
                let handle = self.models.resolve(i32::from(e.modelindex))?;
                let ModelKind::Brush(n) = self.models.get(handle)?.kind else {
                    return None;
                };
                Some(LiquidBrush {
                    submodel: n as usize,
                    origin: e.origin,
                    contents: i32::from(e.state.skin),
                    wave: e.state.scale,
                })
            })
            .collect()
    }

    fn emit_muzzle_flashes(&mut self, out: &mut FrameView, now: f64) {
        self.muzzle_flashes.retain(|m| f64::from(m.die) >= now);
        for i in 0..self.muzzle_flashes.len() {
            let mf = self.muzzle_flashes[i];
            let Some(handle) = self.client_handle(mf.sprite_path) else {
                continue;
            };
            let mut r = RenderEntity::new(FIRST_MUZZLE_FLASH + i as u16, handle, mf.origin);
            r.angles = Vec3::new(0.0, 0.0, mf.roll_deg);
            r.frame = mf.frame;
            r.scale = mf.scale;
            r.rendermode = EntRenderMode::TransAdd;
            r.renderamt = 255;
            r.rendercolor = [255, 255, 255];
            out.scene.entities.push(r);
            out.stats.sprites += 1;
        }
    }

    /// `CVoiceStatus::CreateEntities` (client.dll `0x10037de0`): a sign over every player that
    /// talks, not over `own`.
    fn emit_voice_icons(&mut self, out: &mut FrameView, own: Option<u16>) {
        for i in 0..self.talking_players.len() {
            let number = u16::from(self.talking_players[i]) + 1;
            if Some(number) == own {
                continue;
            }
            let Some(origin) = out
                .scene
                .entities
                .iter()
                .find(|r| r.player && r.index == number && (r.effects & EF_NODRAW) == 0)
                .map(|r| r.origin)
            else {
                continue;
            };
            let Some(handle) = self.client_handle(VOICE_ICON_SPRITE) else {
                return;
            };
            let mut r = RenderEntity::new(6200 + number, handle, origin + Vec3::Z * 45.0);
            r.scale = 0.5;
            r.framerate = 1.0;
            r.rendermode = EntRenderMode::TransAdd;
            r.renderamt = 255;
            r.renderfx = RENDERFX_NO_DISSIPATION;
            out.scene.entities.push(r);
            out.stats.sprites += 1;
        }
    }

    /// Keeps the leaves that can be seen from `eye`.
    fn find_pvs(&mut self, eye: Vec3) {
        let Some(bsp) = self.bsp.as_deref() else {
            return;
        };
        let leaf = bsp.find_leaf(eye);
        if self.pvs.as_ref().is_none_or(|(at, _)| *at != leaf) {
            self.pvs = Some((leaf, Rc::new(bsp.decompress_pvs(leaf))));
        }
    }

    /// The temp entities of the next picture are looked for in what this one sees from `eye`
    /// (`R_MarkLeaves`, `hw.dll` `0x1024b6c0`).
    fn remember_seen(&mut self, eye: Vec3) {
        self.find_pvs(eye);
        let seen = self.bsp.as_ref().zip(self.pvs.as_ref());
        self.fx_link.borrow_mut().seen =
            seen.map(|(bsp, (_, leaves))| (Arc::clone(bsp), Rc::clone(leaves)));
    }

    fn box_in_pvs(&self, mins: Vec3, maxs: Vec3) -> bool {
        match (&self.bsp, &self.pvs) {
            (Some(bsp), Some((_, leaves))) => bsp.box_in_pvs(leaves, mins, maxs),
            _ => true,
        }
    }

    /// Finds the pictures each beam is in ([`cull_box`]).
    fn cull_beams(&mut self, beams: &mut [FxBeam], views: &StudioViews) {
        if !beams.iter().any(|b| cull_box(b).is_some()) {
            return;
        }
        let views = StudioViews {
            alone: false,
            ..*views
        };
        let [picture, inset] = views.cameras.map(|c| c.map(|planes| planes.eye));
        if let Some(eye) = picture {
            self.find_pvs(eye);
        }
        let inset_leaves = inset.zip(self.bsp.as_deref()).map(|(eye, bsp)| {
            let leaves = bsp.decompress_pvs(bsp.find_leaf(eye));
            (bsp, leaves)
        });
        for beam in beams {
            let Some((mins, maxs)) = cull_box(beam) else {
                continue;
            };
            beam.seen = views.see((mins, maxs));
            beam.seen[0] &= self.box_in_pvs(mins, maxs);
            if let Some((bsp, leaves)) = &inset_leaves {
                beam.seen[1] &= bsp.box_in_pvs(leaves, mins, maxs);
            }
        }
    }

    /// `R_LightPoint` from `at`; `entity_light` starts 8 units higher.
    fn light_point(&self, at: Vec3, lightstyles: &[f32; 64]) -> Vec3 {
        self.bsp.as_deref().map_or(Vec3::ONE, |bsp| {
            let from = at - Vec3::Z * 8.0;
            bsp.entity_light(&self.face_rects, from, false, Vec3::ZERO, None, lightstyles)
                .color
        })
    }

    /// The client's own grass.
    fn emit_grass(&mut self, out: &mut FrameView, frame: &LibraryFrame) {
        let Some(world) = self.collision.clone() else {
            return;
        };
        let materials = &self.materials;
        self.grass.step(
            frame.now,
            frame.own,
            frame.watched.unwrap_or(frame.own),
            frame.strength,
            &mut self.grass_rng,
            |from, to| {
                let tr = world.trace_world(from, to, Hull::Point);
                // `EV_PlayerTrace`: a line that starts in a wall ends there.
                let at = if tr.start_solid { from } else { tr.end_pos };
                let name = world.trace_texture(0, at, to)?;
                (bullet_texture_type(materials, name) == b'X').then_some(at)
            },
        );
        if self.grass.tufts().is_empty() {
            return;
        }
        let sprites = GRASS_SPRITES.map(|path| self.client_handle(path));
        for tuft in self.grass.tufts() {
            let Some(sprite) = sprites[tuft.sprite] else {
                continue;
            };
            let half = Vec3::splat(tuft.size / 5.0);
            let (mins, maxs) = (tuft.origin - half, tuft.origin + half);
            let seen = frame.views.see((mins, maxs));
            if !seen.contains(&true) || !self.box_in_pvs(mins, maxs) {
                continue;
            }
            out.scene.quads.push(SpriteQuad {
                sprite,
                frame: 0.0,
                origin: tuft.origin,
                corners: tuft.corners(),
                color: tuft_color(self.light_point(tuft.origin, frame.lightstyles)),
                alpha: tuft.alpha(),
                additive: false,
                distance_sq: (tuft.origin - frame.own).length_squared(),
                seen,
            });
        }
    }

    /// Rain, snow and what they leave behind.
    #[allow(clippy::too_many_arguments)]
    fn emit_weather(
        &mut self,
        out: &mut FrameView,
        frame: &LibraryFrame,
        kind: u8,
        velocity: Vec3,
        view_angles: Vec3,
        gravity: f32,
        liquids: &[LiquidBrush],
    ) {
        let Some(world) = self.collision.clone() else {
            return;
        };
        let splash_frames = *self.splash_frames.get_or_insert_with(|| {
            self.vfs
                .as_ref()
                .and_then(|vfs| GoldSrcSprite::load(vfs, WEATHER_SPRITES[SPLASH_SPRITE]).ok())
                .map_or(14, |s| s.entries.len() as i32)
        });
        let mut rng = std::mem::take(&mut self.grass_rng);
        let mut weather = std::mem::take(&mut self.weather);
        weather.step(
            &WeatherFrame {
                now: frame.now,
                weather: kind,
                strength: frame.strength,
                player: frame.own,
                velocity,
                watched: frame.watched,
                view_angles,
                gravity,
                splash_frames,
            },
            &mut rng,
            &MapWeather {
                world: &world,
                contents: &|at| view_point_contents(&world, liquids, at),
                box_in_pvs: &|mins, maxs| self.box_in_pvs(mins, maxs),
                seen: &|at, reach, ball| {
                    if ball {
                        frame.views.see_ball(at, reach)
                    } else {
                        let half = Vec3::splat(reach);
                        frame.views.see((at - half, at + half))
                    }
                },
            },
        );
        if !weather.quads().is_empty() {
            let sprites = WEATHER_SPRITES.map(|path| self.client_handle(path));
            for q in weather.quads() {
                let Some(sprite) = sprites[q.sprite] else {
                    continue;
                };
                let shade = q.shade.unwrap_or_else(|| {
                    let light = self.light_point(q.origin, frame.lightstyles);
                    (light.element_sum() / 3.0).min(1.0)
                });
                out.scene.quads.push(SpriteQuad {
                    sprite,
                    frame: q.frame as f32,
                    origin: q.origin,
                    corners: q.corners,
                    color: [shade; 3],
                    alpha: q.alpha(),
                    additive: q.additive,
                    distance_sq: q.distance_sq,
                    seen: q.seen,
                });
            }
        }
        self.weather = weather;
        self.grass_rng = rng;
    }

    /// Plays the events of the gun's animation. True when an unsilenced shot started, which lights
    /// the gun.
    fn sample_viewmodel_events_into(
        &mut self,
        vm: &ViewmodelView,
        prev_anim: Option<ViewAnimState>,
        clock: GunClock,
        view: &RefdefView,
        out_anim_sounds: &mut Vec<String>,
    ) {
        self.vm_key_scratch.clear();
        self.vm_key_scratch
            .extend(vm.path.chars().map(|c| c.to_ascii_lowercase()));
        if !self.vm_seq_cache.contains_key(&self.vm_key_scratch) {
            let key = self.vm_key_scratch.clone();
            self.ensure_seq_cache_entry(&key);
        }
        let seq_idx = vm.sequence.max(0) as usize;
        let Some((fps, num_frames, looping)) = self
            .vm_seq_cache
            .get(&self.vm_key_scratch)
            .and_then(|v| v.get(seq_idx))
            .map(|m| (m.fps, m.num_frames, m.looping))
        else {
            return;
        };
        let cur_gen = self.anim.map_or(0, |a| a.generation);
        let switched_anim = self.last_vm_path != self.vm_key_scratch
            || self.last_vm_seq != vm.sequence
            || (self.last_vm_animtime - vm.animtime).abs() > 1e-4
            || self.last_vm_gen != cur_gen
            || prev_anim.is_none_or(|a| {
                a.sequence != vm.sequence
                    || (a.started - vm.animtime).abs() > 1e-4
                    || a.generation != cur_gen
            });
        if switched_anim {
            let age = f64::from((clock.local - vm.animtime).max(0.0));
            // Rounded like `weaponstarttime`: half the time to just after the client time, which
            // makes the events of frame 0 play in the next frame again.
            self.vm_started = (clock.client - age) as f32;
        }
        let cur_frame = gun_frame(clock.client, self.vm_started, fps, num_frames, looping);
        let step = clock.frametime * f64::from(fps);
        if self.last_vm_path != self.vm_key_scratch {
            self.last_vm_path.clear();
            self.last_vm_path.push_str(&self.vm_key_scratch);
            self.shot_lights.retain(|s| s.gun.0 != 0);
        }
        self.last_vm_seq = vm.sequence;
        self.last_vm_animtime = vm.animtime;
        self.last_vm_gen = cur_gen;

        // Every fire event of `client.dll` lights the gun, the silenced M4A1's (`0x1000adb0`)
        // too. Only the USP's (`0x100112b0`) leaves it dark, with the silencer or the shield.
        let unlit = (self.vm_key_scratch.ends_with("v_usp.mdl") && (1..=4).contains(&vm.sequence))
            || self.vm_key_scratch.ends_with("v_shield_usp.mdl");

        let mut muzzle_events: Vec<(usize, &'static str, f32)> = Vec::new();
        if let Some(seq_meta) = self
            .vm_seq_cache
            .get(&self.vm_key_scratch)
            .and_then(|v| v.get(seq_idx))
        {
            for ev in &seq_meta.events {
                // The span is the frame time, not what the client clock moved: a clock that was
                // set back (or rounded) plays an event of the last frame once more.
                if clock.moved && studio_event_due(ev.frame, cur_frame, step, false) {
                    match ev.event {
                        5001 | 5011 | 5021 | 5031 => {
                            let attachment = muzzle_event_attachment(ev.event).unwrap_or(0);
                            let (sprite_path, scale) = parse_muzzleflash_options(&ev.options);
                            muzzle_events.push((attachment, sprite_path, scale));
                        }
                        5004 if !ev.options.is_empty() => {
                            let normalized = normalize_mdl_event_sound(&ev.options);
                            if !normalized.is_empty() {
                                out_anim_sounds.push(normalized);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if switched_anim && !unlit && !muzzle_events.is_empty() {
            // `EV_MuzzleFlash` marks the gun itself with `EF_MUZZLEFLASH`.
            self.gun_flash = true;
        }
        let attachments = self.viewmodel_attachments(vm, cur_frame, looping, view);
        self.gun_ends = self.traced.then(|| {
            let end = |i| Self::resolve_viewmodel_muzzle_pos(vm, attachments, view, i);
            (std::array::from_fn(end), view.eye)
        });
        if let Some((at, count)) = attachments {
            // Those the model does not have keep what the last model left there.
            let kept = self.gun_attachments.get_or_insert(at);
            kept[..count].copy_from_slice(&at[..count]);
        }
        if clock.moved && std::mem::take(&mut self.gun_flash) {
            let at = Self::resolve_viewmodel_muzzle_pos(vm, attachments, view, 0);
            self.add_muzzle_elight(at, clock.now);
        }
        for (attachment, sprite_path, scale) in muzzle_events {
            let muzzle_pos = Self::resolve_viewmodel_muzzle_pos(vm, attachments, view, attachment);
            self.add_muzzle_flash(sprite_path, scale, muzzle_pos, clock.client);
            if self.traced && !self.quiet_barrel(attachment) {
                let gun = (0, attachment as u8);
                self.add_shot_light(gun, muzzle_pos, view.eye, scale, clock.client);
            }
        }
    }

    /// The gun of `vm_key_scratch` has a silencer on this barrel.
    fn quiet_barrel(&self, attachment: usize) -> bool {
        // A model with a barrel for shots without the silencer has it on in the others.
        let without = |m: &CachedSeqMeta| m.events.iter().any(|e| e.event == 5021);
        self.vm_key_scratch.ends_with("v_tmp.mdl")
            || attachment == 0
                && self
                    .vm_seq_cache
                    .get(&self.vm_key_scratch)
                    .is_some_and(|all| all.iter().any(without))
    }

    /// The light of the shots of a gun in the hands that is not drawn (`r_drawviewmodel 0`, a
    /// zoomed rifle), from where its barrel would be. Nothing else of the gun moves on.
    fn light_of_unseen_gun(&mut self, vm: &ViewmodelView, clock: GunClock, view: &RefdefView) {
        self.vm_key_scratch.clear();
        self.vm_key_scratch
            .extend(vm.path.chars().map(|c| c.to_ascii_lowercase()));
        if !self.vm_seq_cache.contains_key(&self.vm_key_scratch) {
            let key = self.vm_key_scratch.clone();
            self.ensure_seq_cache_entry(&key);
        }
        let Some(meta) = self
            .vm_seq_cache
            .get(&self.vm_key_scratch)
            .and_then(|all| all.get(vm.sequence.max(0) as usize))
        else {
            return;
        };
        let started = (clock.client - f64::from((clock.local - vm.animtime).max(0.0))) as f32;
        let looping = meta.looping;
        let frame = gun_frame(clock.client, started, meta.fps, meta.num_frames, looping);
        let step = clock.frametime * f64::from(meta.fps);
        let due: Vec<(usize, f32)> = meta
            .events
            .iter()
            .filter(|ev| clock.moved && studio_event_due(ev.frame, frame, step, false))
            .filter_map(|ev| {
                let scale = parse_muzzleflash_options(&ev.options).1;
                Some((muzzle_event_attachment(ev.event)?, scale))
            })
            .collect();
        if due.is_empty() && self.shot_lights.iter().all(|s| s.gun.0 != 0) {
            return;
        }
        let ends = self.viewmodel_attachments(vm, frame, looping, view);
        let ends = std::array::from_fn(|i| Self::resolve_viewmodel_muzzle_pos(vm, ends, view, i));
        self.gun_ends = Some((ends, view.eye));
        for (attachment, scale) in due {
            if !self.quiet_barrel(attachment) {
                let gun = (0, attachment as u8);
                self.add_shot_light(gun, ends[attachment], view.eye, scale, clock.client);
            }
        }
    }

    /// `R_AddEntity`'s input for one entity of the frame.
    fn render_entity(
        &mut self,
        e: &VisibleEntity,
        dt: f32,
        entity_time: f32,
        max_clients: u8,
        views: &StudioViews,
        out_prev_seq_blendings: &mut Vec<(u16, [u8; 2])>,
    ) -> Option<RenderEntity> {
        // `StudioDrawModel` (`client.dll` `0x10066b50`): a thing marked as a dead player looks
        // like the player number `renderamt`, and is not drawn when there is no such number.
        let stands_for = (e.kind != EntityKind::Player
            && e.model == CoreModelKind::Studio
            && e.renderfx == RENDERFX_DEAD_PLAYER)
            .then_some(e.renderamt);
        if stands_for.is_some_and(|number| !(1..=max_clients).contains(&number)) {
            return None;
        }
        let player_model = stands_for
            .or_else(|| {
                (e.kind == EntityKind::Player)
                    .then(|| u8::try_from(e.number).ok())
                    .flatten()
            })
            .and_then(|number| number.checked_sub(1))
            .and_then(|slot| self.player_model_handle(slot));
        let model = match player_model {
            Some(h) => h,
            None => self.models.resolve(i32::from(e.modelindex))?,
        };
        let s = &e.state;
        let mut r = RenderEntity::new(e.number, model, e.origin);
        r.angles = e.angles;
        r.frame = e.frame;
        r.sequence = i32::from(e.sequence);
        r.animtime = s.animtime;
        r.framerate = s.framerate;
        r.skin = i32::from(s.skin);
        r.body = i32::from(s.body);
        r.effects = s.effects;
        r.player = e.kind == EntityKind::Player;
        r.rendermode = EntRenderMode::from_raw(e.rendermode);
        r.renderamt = e.renderamt;
        r.rendercolor = e.rendercolor;
        r.renderfx = e.renderfx;
        r.scale = s.scale;
        r.solid = i32::from(s.solid);
        r.mins = s.mins;
        r.maxs = s.maxs;
        r.usehull = s.usehull;
        r.controllers = s.controller;
        r.mouth = self.entity_mouth(e.number);
        r.blending = s.blending;
        r.scroll_speed = conveyor_scroll_speed(e.rendercolor);
        if stands_for.is_some() {
            // It has no legs of its own, like every dead player.
            r.controllers = [127; 4];
            r.blending = [127, studio_player_blend(e.angles.x)];
            r.angles.x = 0.0;
        }

        let lower_model = self
            .models
            .get(model)
            .map(|entry| entry.name.to_ascii_lowercase());
        if let Some(ref lower) = lower_model
            && !self.vm_seq_cache.contains_key(lower)
            && self.vfs.is_some()
        {
            self.ensure_seq_cache_entry(lower);
        }

        // Player lower-body gait, leg heading, 9-blend neutral controllers, and aim pitch blending
        // (`GameStudioModelRenderer.cpp` `StudioEstimateGait` / `StudioProcessGait` / `StudioPlayerBlend`).
        if r.player && r.renderfx != RENDERFX_DEAD_PLAYER {
            let upper_num_blends = lower_model
                .as_deref()
                .and_then(|lower| self.vm_seq_cache.get(lower))
                .and_then(|v| v.get(r.sequence.max(0) as usize))
                .map(|m| m.num_blends)
                .unwrap_or_else(|| {
                    if lower_model
                        .as_deref()
                        .is_some_and(|m| m.contains("models/player/"))
                    {
                        9
                    } else {
                        1
                    }
                });
            let gait_state = self.player_gaits.entry(e.number).or_default();
            gait_state.estimate_from_origin = self.gait_estimation;
            // `entity_state_t` carries no velocity on the wire: `curstate.velocity` is zero.
            gait_state.entity_velocity = Vec3::ZERO;
            gait_state.sequence = r.sequence;
            if s.gaitsequence > 0 {
                let gait_seq = i32::from(s.gaitsequence);
                let seq_meta = lower_model
                    .as_deref()
                    .and_then(|lower| self.vm_seq_cache.get(lower))
                    .and_then(|v| v.get(gait_seq as usize))
                    .map(|m| (m.fps, m.num_frames, m.looping, m.linearmovement.x));
                let (gait_yaw, blending, controllers, _) = studio_process_gait_for_blends(
                    gait_state,
                    e.origin,
                    e.angles,
                    gait_seq,
                    s.framerate,
                    dt,
                    seq_meta,
                    upper_num_blends,
                );
                r.angles.y = gait_yaw;
                r.blending = blending;
                r.controllers = controllers;
            } else {
                // No legs of their own: dead, or not there yet.
                (r.blending, _) =
                    studio_turn_body(gait_state, e.origin, e.angles, dt.clamp(0.0, 1.0));
                r.angles.y = gait_state.gait_yaw;
                r.controllers = [127; 4];
            }
        }
        if r.player {
            // `client.dll` `0x100686f0`: the pitch only bends the body. But what the server froze,
            // such as a body on the ground, stands at the angles of its state, pitch and all.
            if s.movetype == movetype::NONE {
                r.angles = s.angles;
            } else {
                r.angles.x = 0.0;
            }
        }

        if e.model == CoreModelKind::Studio {
            if let Some(boxes) = lower_model.as_deref().and_then(|m| self.model_boxes.get(m)) {
                r.seen = views.see(boxes.placed(&r));
            }
            if r.player
                && r.renderfx != RENDERFX_DEAD_PLAYER
                && let Some(gait) = self.player_gaits.get_mut(&e.number)
            {
                let gait_seq = i32::from(s.gaitsequence).max(0);
                if r.seen.contains(&true) {
                    gait.enter_gait(gait_seq);
                }
                r.gait = (gait_seq > 0).then_some((gait_seq, gait.gait_frame));
            }
            self.fade_sequence(e, &mut r, lower_model.as_deref(), entity_time);
            if let Some(blending) = r.prev_seq_blending {
                out_prev_seq_blendings.push((e.number, blending));
            }
        }

        if r.player && s.weaponmodel != 0 {
            r.attached = self.models.resolve(i32::from(s.weaponmodel));
        }
        Some(r)
    }

    /// The old sequence of the bone set-up (`client.dll` `0x1004bf00`, `0x10068ab0`). For 0.2 s
    /// after a change, and after the entity was started anew, the frame it was last drawn with
    /// fades out, also when that belongs to the same sequence.
    fn fade_sequence(
        &mut self,
        e: &VisibleEntity,
        r: &mut RenderEntity,
        model: Option<&str>,
        entity_time: f32,
    ) {
        let sequences = model.and_then(|m| self.vm_seq_cache.get(m));
        let meta = |sequence: i32| {
            sequences
                .and_then(|v| v.get(usize::try_from(sequence).unwrap_or(0)))
                .map_or((30.0, 1, false), |m| (m.fps, m.num_frames, m.looping))
        };
        let frame_of = |a: AnimState| {
            let (fps, frames, looping) = meta(i32::from(a.sequence));
            studio_frame(
                a.frame,
                a.animtime,
                a.framerate,
                a.time,
                fps,
                frames,
                looping,
            )
        };
        let drawn = self.drawn_frames.entry(e.number).or_default();
        if drawn.resets != e.latched.resets {
            *drawn = DrawnFrame {
                resets: e.latched.resets,
                frame: frame_of(e.latched.reset_anim),
            };
        }
        let old = i32::from(e.latched.prevsequence);
        let since = entity_time - e.latched.sequencetime;
        let known = sequences.is_none_or(|v| v.is_empty() || (old as usize) < v.len());
        if e.latched.sequencetime != 0.0 && since < SEQUENCE_FADE && known {
            let weight = (1.0 - since / SEQUENCE_FADE).clamp(0.0, 1.0);
            r.prev_sequence = Some((old, drawn.frame, weight));
            // The turn of a player is worked out anew each time and counts for the old sequence
            // too (`0x1004aed0`, `0x1004ae50`).
            r.prev_seq_blending = Some(if r.player && r.renderfx != RENDERFX_DEAD_PLAYER {
                r.blending
            } else {
                e.latched.prevseqblending
            });
        } else if r.seen.contains(&true) {
            drawn.frame = frame_of(AnimState {
                sequence: r.sequence as u16,
                frame: r.frame,
                animtime: r.animtime,
                framerate: r.framerate,
                time: entity_time,
            });
        }
    }

    fn render_tempent(
        &mut self,
        t: &TempEnt,
        index: u16,
        anim_clock_offset: f32,
    ) -> Option<RenderEntity> {
        if t.has(ftent::NOMODEL) {
            return None;
        }
        let model = match t.corpse.as_deref() {
            Some(corpse) => self.client_handle(corpse.path.as_deref()?)?,
            None => self.handle_of(&t.model)?,
        };
        let mut r = RenderEntity::new(index.wrapping_add(FIRST_TEMPENT), model, t.origin);
        r.angles = t.angles;
        r.frame = t.frame;
        r.animtime = t.born as f32 + anim_clock_offset;
        if let Some(corpse) = t.corpse.as_deref() {
            r.sequence = corpse.sequence;
            r.animtime = corpse.animtime as f32 + anim_clock_offset;
            r.controllers = [0; 4];
        }
        r.framerate = t.framerate;
        r.body = t.body as i32;
        r.rendermode = EntRenderMode::from_raw(match t.render_mode {
            RenderMode::Normal => 0,
            RenderMode::TransColor => 1,
            RenderMode::TransTexture => 2,
            RenderMode::Glow => 3,
            RenderMode::TransAlpha => 4,
            RenderMode::TransAdd => 5,
        });
        r.renderamt = t.render_amt.clamp(0.0, 255.0) as u8;
        r.rendercolor = match t.palette_color {
            Some(idx) => self.resolve_palette_color(idx),
            None => t.render_color,
        };
        // The pool already takes the slow fade's step of opacity per frame.
        r.renderfx = if t.render_fx == renderfx::FADE_SLOW {
            renderfx::NONE
        } else {
            t.render_fx
        };
        r.scale = t.scale;
        r.particle = t.smoke.is_some();
        Some(r)
    }

    /// Hides the glows (`EntRenderMode::Glow`, `TE_GLOWSPRITE` too) that something is in front of
    /// (`hw.dll` `0x101fa870`). Only sprites glow: anything else in that mode is drawn like
    /// `kRenderTransTexture`.
    fn apply_glow_occlusion(
        &self,
        scene: &mut SceneFrame,
        trace_glow: bool,
        hidden: &mut Vec<RenderEntity>,
    ) {
        let Some(world) = self.collision.as_deref() else {
            return;
        };
        let eye = scene.view.origin;
        let is_sprite = |e: &RenderEntity| {
            let model = self.models.get(e.model);
            model.is_some_and(|model| model.kind == ModelKind::Sprite)
        };
        let mut glows = scene
            .entities
            .iter_mut()
            .filter(|e| e.rendermode == EntRenderMode::Glow && (e.effects & EF_NODRAW) == 0)
            .filter(|e| is_sprite(e))
            .peekable();
        if glows.peek().is_none() {
            return;
        }
        let blockers = glow_blockers(&self.solids, trace_glow);
        for e in glows {
            if glow_is_hidden(world, &blockers, eye, e.origin) {
                hidden.push(e.clone());
                e.renderamt = 0;
                e.effects |= EF_NODRAW;
            }
        }
    }

    /// Tells of every player whether they are really to be seen.
    fn mark_players_seen(&self, out: &mut FrameView, planes: SidePlanes, scope: Option<f32>) {
        let Some(world) = self.collision.as_deref() else {
            return;
        };
        // What is drawn, not what is solid: an illusion hides as well as a wall.
        let mut blockers = vec![world_physent(Some(world))];
        let (mut clouds, mut bodies, mut things) = (Vec::new(), Vec::new(), Vec::new());
        for e in &out.scene.entities {
            if e.effects & EF_NODRAW != 0 {
                continue;
            }
            // Glass counts as clear up to half its opacity.
            let opaque = match e.rendermode {
                EntRenderMode::Normal | EntRenderMode::TransAlpha => true,
                EntRenderMode::Glow | EntRenderMode::TransAdd => false,
                _ => e.renderamt >= 128,
            };
            if e.player {
                if opaque && e.solid != 0 {
                    bodies.push((
                        e.seen[0],
                        Body {
                            number: e.index,
                            origin: e.origin,
                            ducking: e.usehull == 1,
                        },
                    ));
                }
                continue;
            }
            match self.models.get(e.model).map(|m| m.kind) {
                Some(ModelKind::Brush(model)) => {
                    let model = model as usize;
                    let Some((mins, maxs)) = world.model_bounds(model) else {
                        continue;
                    };
                    let mut blocker = world_physent(Some(world));
                    let view = &mut blocker.view;
                    view.info = i32::from(e.index);
                    (view.origin, view.angles) = (e.origin, e.angles);
                    (view.model_mins, view.model_maxs) = (mins, maxs);
                    // Only water is asked for by its contents, and it hides nothing itself.
                    let fluid = (-5..=-3).contains(&e.skin);
                    if fluid {
                        (view.solid, view.skin) = (0, e.skin);
                    }
                    blocker.model = PhysModel::Brush(model);
                    if opaque || fluid {
                        blockers.push(blocker);
                    }
                }
                Some(ModelKind::Sprite)
                    if !matches!(e.rendermode, EntRenderMode::Glow | EntRenderMode::TransAdd) =>
                {
                    let scale = if e.scale > 0.0 { e.scale } else { 1.0 };
                    clouds.push(Cloud {
                        at: e.origin,
                        // Half the side of the pictures of smoke.
                        radius: scale * if e.particle { 32.0 } else { 64.0 },
                        cover: if e.rendermode == EntRenderMode::Normal {
                            1.0
                        } else {
                            f32::from(e.renderamt) / 255.0
                        },
                    });
                }
                // Not what lies on the ground to be taken: that is a trigger.
                Some(ModelKind::Studio) if opaque && e.solid > SOLID_TRIGGER => {
                    things.push([e.origin + e.mins, e.origin + e.maxs]);
                }
                _ => {}
            }
        }
        let all: Vec<Body> = bodies.iter().map(|(_, body)| *body).collect();
        let sight = Sight {
            forward: out.scene.view.forward,
            scope,
            planes,
            world,
            blockers: &blockers,
            clouds: &clouds,
            bodies: &all,
            things: &things,
            fog_density: out.fog.map_or(0.0, |(_, density)| density),
        };
        for (_, body) in bodies.iter().filter(|(in_view, _)| *in_view) {
            if sight.shows(body)
                && let Some(pose) = out
                    .player_poses
                    .iter_mut()
                    .find(|p| u16::from(p.number) == body.number)
            {
                pose.seen = true;
            }
        }
    }

    /// Where a beam endpoint `(entity, attachment)` is (`sub_101EA7B0`): attachment `1..=4` of the
    /// entity's posed model, attachment `0` its origin. While the player's own body is not drawn
    /// its attachments are those of the gun as it was last drawn: `StudioDrawModel` copies them.
    fn beam_point(&mut self, ctx: &BeamPointCtx<'_>, entity: u16, attachment: u8) -> Option<Vec3> {
        let entity_time = ctx.entity_time;
        let scene_entities = ctx.scene_entities;
        crate::render::beam_geom::beam_endpoint(
            ctx.positions,
            ctx.local,
            ctx.own,
            entity,
            attachment,
            &mut |ent, att| {
                let r = scene_entities.iter().find(|r| r.index == ent);
                if ctx.local == Some(ent) && r.is_none_or(|r| !r.seen.contains(&true)) {
                    return Some(self.gun_attachments?[usize::from(att) - 1]);
                }
                let r = r?;
                let attachments = self.entity_attachments(r, entity_time);
                attachments.get(usize::from(att) - 1).copied()
            },
        )
    }

    /// Hands a `TE_BEAM*` / `TE_TRACER` to `BeamSystem`, the single owner of beams and tracers
    /// (GAP-152 removed the second, untextured copy that drew every `TE_BEAMPOINTS` /
    /// `TE_TRACER` twice).
    ///
    /// The original makes no beam between two points when none of its box could be seen from the
    /// last picture (`hw.dll` `0x101ea900`), unless the beam stays for good.
    fn spawn_beam_effect(&mut self, ctx: &BeamPointCtx<'_>, time: f64, effect: &TempEffect) {
        let points = match effect {
            TempEffect::BeamPoints { start, end, beam } if beam.life != 0 => Some((start, end)),
            TempEffect::BeamSprite { start, end, .. } => Some((start, end)),
            _ => None,
        };
        if let Some((start, end)) = points {
            let (mins, maxs) = line_box(*start, *end);
            if !self.box_in_pvs(mins, maxs) {
                return;
            }
        }
        let mut sys = std::mem::take(&mut self.beam_sys);
        sys.spawn_from_temp_effect(time, effect, &mut |e, a| self.beam_point(ctx, e, a));
        self.beam_sys = sys;
    }

    fn take_effect(&mut self, effect: RenderEffect, now: f64) {
        match effect {
            // Handled by `spawn_beam_effect` (it needs the entity table).
            RenderEffect::Beam { .. } => {}
            RenderEffect::Light(l) => {
                if l.entity_light && self.traced {
                    self.told_elights
                        .retain(|(o, _)| l.key == 0 || o.key != l.key);
                    self.told_elights.push((l.clone(), now));
                }
                self.dlights.add_light(l);
            }
            RenderEffect::Decal {
                position,
                decal,
                decal_name,
                entity,
                model,
                permanent,
            } => {
                if self.pending_decals.len() < 128 {
                    self.pending_decals.push(DecalSpawn {
                        origin: position,
                        decal_name: decal_name
                            .unwrap_or_else(|| format!("{{shot{}", (decal % 5) + 1)),
                        half_size: 16.0,
                        permanent,
                        player_spray: None,
                        entity_index: entity,
                        model_index: model,
                    });
                }
            }
            RenderEffect::PlayerDecal {
                player,
                position,
                entity,
                ..
            } => {
                if self.pending_decals.len() < 128 {
                    self.pending_decals.push(DecalSpawn {
                        origin: position,
                        decal_name: "spray".to_string(),
                        half_size: 24.0,
                        permanent: true,
                        player_spray: Some(player),
                        entity_index: entity,
                        model_index: 0,
                    });
                }
            }
            RenderEffect::Particles(pe) => {
                if !(self.draws_hitboxes && is_hitbox_of_the_server(&pe)) {
                    self.particles.spawn_effect(now, &pe);
                }
            }
        }
    }

    /// The animation asked for last (`hw.dll` `0x101963e0`): its clock starts when the gun is drawn.
    fn start_view_anim(&mut self, sequence: i32, body: i32) {
        self.vm_anim_gen = self.vm_anim_gen.wrapping_add(1);
        self.anim = Some(ViewAnimState {
            sequence,
            body,
            started: 0.0,
            generation: self.vm_anim_gen,
        });
    }

    /// The view model's animation state machine (`cl_lw 1` predicted events vs `cl_lw 0` / demo
    /// server `svc_weaponanim` + `cd.weaponanim`).
    ///
    /// When `cl_lw` is active (non-demo), animations are driven strictly by weapon `viewmodel`
    /// path/index swaps, `inputs.predicted_view_anims` (`EV_WeaponAnimation`), and local
    /// `FiredEvent`s so consecutive identical sequences (`M3`/`XM1014` shell insert `3 -> 3 -> 3`,
    /// consecutive knife `slash` `6 -> 6`, rapid fire `shoot -> shoot`, one-shot `idle` `0 -> 0`)
    /// always restart cleanly from frame `0` without delayed server echo stutter.
    #[allow(clippy::too_many_arguments)]
    fn update_view_anim(
        &mut self,
        fx: &mut ClientEffects,
        fired: &[FiredEvent],
        weaponanim: i32,
        viewmodel: i32,
        inputs: &ViewInputs,
        is_demo: bool,
    ) {
        // Without prediction the gun shows the last animation that was asked for, by a message, an
        // event or the demo (hw.dll `0x101963e0`): neither another gun nor the `weaponanim` of the
        // client data starts one.
        let predicted = inputs.cl_lw && !is_demo;
        let vm_path_changed =
            !self.vm_path_scratch.is_empty() && self.vm_path_scratch != self.last_vm_anim_path;
        if viewmodel != self.last_viewmodel || vm_path_changed {
            self.last_viewmodel = viewmodel;
            self.last_vm_anim_path.clear();
            self.last_vm_anim_path.push_str(&self.vm_path_scratch);
            if predicted {
                self.start_view_anim(weaponanim, 0);
            }
        }
        if !predicted && self.anim.is_none() {
            // `R_DrawViewModel` starts the clock of sequence 0 when nothing asked for another.
            self.start_view_anim(0, 0);
        }

        let server_anim = fx.hud.server_weapon_anim.take();
        if !predicted && let Some(ViewAnim { sequence, body }) = server_anim {
            self.start_view_anim(sequence, body);
        }

        if predicted {
            for &(sequence, body) in &inputs.predicted_view_anims {
                self.start_view_anim(sequence, body);
            }
        }

        for ev in fired {
            let anim = match &ev.fx {
                EventFx::Weapon(w) if w.local => w.view_anim,
                EventFx::Knife {
                    local: true,
                    view_anim,
                    ..
                } => *view_anim,
                _ => None,
            };
            if let Some(ViewAnim { sequence, body }) = anim {
                self.start_view_anim(sequence, body);
            }
        }
    }

    /// The gun of this picture. Returned is one that is not drawn but whose shots give light.
    #[allow(clippy::too_many_arguments)]
    fn populate_viewmodel_into(
        &mut self,
        out: &mut Option<ViewmodelView>,
        time: f32,
        alive: bool,
        hud_fov: i32,
        viewmodel_index: i32,
        inputs: &ViewInputs,
        mirrored: bool,
    ) -> Option<ViewmodelView> {
        if !alive
            || !(inputs.draw_viewmodel || inputs.traced)
            || inputs.third_person
            || viewmodel_index <= 0
            || self.vm_path_scratch.is_empty()
        {
            *out = None;
            return None;
        }
        let anim = self.anim.get_or_insert(ViewAnimState {
            sequence: 0,
            body: 0,
            started: 0.0,
            generation: 0,
        });
        if anim.started == 0.0 {
            anim.started = time;
        }
        let anim = *anim;
        // client.dll `0x10066b50`: the sniper rifles are not drawn while the view is zoomed.
        let sniper = ["v_awp", "v_scout", "v_g3sg1", "v_sg550"];
        let zoomed = hud_fov < 90 && sniper.iter().any(|s| self.vm_path_scratch.contains(s));
        if zoomed || !inputs.draw_viewmodel {
            *out = None;
            return inputs.traced.then(|| ViewmodelView {
                path: self.vm_path_scratch.clone(),
                sequence: anim.sequence,
                body: anim.body,
                animtime: anim.started,
                right_hand: mirrored,
            });
        }
        if let Some(existing) = out.as_mut() {
            if existing.path != self.vm_path_scratch {
                existing.path.clear();
                existing.path.push_str(&self.vm_path_scratch);
            }
            existing.sequence = anim.sequence;
            existing.body = anim.body;
            existing.animtime = anim.started;
            existing.right_hand = mirrored;
        } else {
            *out = Some(ViewmodelView {
                path: self.vm_path_scratch.clone(),
                sequence: anim.sequence,
                body: anim.body,
                animtime: anim.started,
                right_hand: mirrored,
            });
        }
        None
    }
}

/// Half the size of the ground shadow of a player on the ground, and of a hostage.
const PLAYER_SHADOW: f32 = 20.0;
const HOSTAGE_SHADOW: f32 = 12.0;

/// How large the ground shadow of a model is; `None` when it has none.
fn shadow_scale(r: &RenderEntity, models: &ModelRegistry) -> Option<f32> {
    if (r.effects & EF_NODRAW) != 0 {
        return None;
    }
    if r.player || r.renderfx == RENDERFX_DEAD_PLAYER {
        return Some(PLAYER_SHADOW);
    }
    let entry = models.get(r.model)?;
    (entry.kind == ModelKind::Studio && entry.name.contains("hostage")).then_some(HOSTAGE_SHADOW)
}

/// The engine draws the player whose number is the view entity's, usually the local one, only while
/// `CL_IsThirdPerson` (client.dll `0x1005a390`) is true (hw.dll `0x1019e5e0`); the observed player of `OBS_IN_EYE` is never drawn.
fn own_entity_hidden(third_person: bool, is_local: bool, observed_in_eye: bool) -> bool {
    (!third_person && is_local) || observed_in_eye
}

/// The texture type of a bullet hit on the world (`client.dll` `0x100029f0`): the engine's name of
/// the face on the line, without the animation prefix and one leading `{`, `!`, `~` or space, cut
/// to twelve characters, looked up in `sound/materials.txt`. A name that is not listed is
/// concrete, whatever it sounds like: most walls of `de_dust2` are.
fn bullet_texture_type(table: &TextureTable, name: &str) -> u8 {
    let mut name = name.as_bytes();
    if matches!(name.first(), Some(b'-' | b'+')) {
        name = name.get(2..).unwrap_or_default();
    }
    if matches!(name.first(), Some(b'{' | b'!' | b'~' | b' ')) {
        name = &name[1..];
    }
    let name = &name[..name.len().min(12)];
    table.find(&String::from_utf8_lossy(name))
}

/// The last box of the player models, which is the shield.
const SHIELD_HITBOX: usize = 20;

/// A box that lasts a tenth of a second, which the server sends ten times a second for each
/// hitbox with `sv_showhitboxes 1`.
fn is_hitbox_of_the_server(effect: &cs_clientcore::tempents::ParticleEffect) -> bool {
    use cs_clientcore::tempents::ParticleEffect;
    matches!(effect, ParticleEffect::Box { life, .. } if *life <= 0.1)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cs_proto48::tempent::TempEffect;

    use std::cell::Cell;
    use std::collections::VecDeque;

    use cs_clientcore::{ConnState, ConnectionConfig};
    use cs_proto48::crypto::md5_hex;
    use cs_transport::{PeerAddr, TransportError};

    fn gap121_demo_bytes() -> Vec<u8> {
        use cs_proto48::bitbuf::MsgWriter;
        use cs_proto48::demo::DemoNetMsgInfo;
        use cs_proto48::messages::{ServerInfoMsg, write_svc_print, write_svc_serverinfo};
        let mut rec = cs_clientcore::DemoRecorder::new("de_dust2", "cstrike", 1, 48);
        let mut sw = MsgWriter::new();
        write_svc_serverinfo(
            &mut sw,
            &ServerInfoMsg {
                protocol: 48,
                spawn_count: 1,
                map_crc: 1,
                client_dll_md5: [0; 16],
                max_clients: 16,
                player_slot: 0,
                is_deathmatch: true,
                game_dir: "cstrike".into(),
                hostname: "t".into(),
                map_path: "maps/de_dust2.bsp".into(),
                map_cycle: String::new(),
                vac_secure: false,
            },
        );
        rec.record_svc_packet(1.0, true, sw.as_slice(), DemoNetMsgInfo::default(), [1; 7]);
        rec.mark_signon_complete(1.05);
        let mut pw = MsgWriter::new();
        write_svc_print(
            &mut pw, "x
",
        );
        rec.record_svc_packet(2.0, false, pw.as_slice(), DemoNetMsgInfo::default(), [2; 7]);
        rec.finish().unwrap()
    }

    #[test]
    fn the_models_of_the_renderer_are_the_ones_the_view_reads_itself() {
        const GUN: &str = "models/v_ak47.mdl";
        let style = cs_assets::demo_pack::mdl_builder::WeaponStyle::Ak47;
        let gun = cs_assets::demo_pack::mdl_builder::build_viewmodel_mdl(GUN, style);
        let vfs = Vfs::from_memory([(GUN.to_string(), gun)]);
        let builder = || {
            let mut view = ViewBuilder::new();
            view.set_world_context(None, Some(vfs.clone()));
            view
        };
        let mut own = builder();
        own.ensure_seq_cache_entry(GUN);
        let gun = own.load_studio_model_cached(GUN).expect("a gun");

        let mut shared = builder();
        shared.share_models([("models/V_AK47.mdl", &gun)].into_iter());
        let metas = |v: &ViewBuilder| -> Vec<(usize, f32, usize, bool, usize)> {
            let sequences = v.vm_seq_cache[GUN].iter();
            let meta = |s: &CachedSeqMeta| {
                let events = s.events.len();
                (s.num_frames, s.fps, s.num_blends, s.looping, events)
            };
            sequences.map(meta).collect()
        };
        assert!(!metas(&own).is_empty());
        assert_eq!(metas(&shared), metas(&own));
        assert_eq!(shared.model_boxes[GUN].hull, own.model_boxes[GUN].hull);
        let known = shared.load_studio_model_cached(GUN).expect("a gun");
        assert!(Arc::ptr_eq(&known, &gun), "read once");

        shared.set_world_context(None, None);
        assert!(shared.vm_seq_cache.is_empty() && shared.hitbox_models.is_empty());
    }

    #[test]
    fn gap_156_third_person_draws_the_local_player_model() {
        assert!(own_entity_hidden(false, true, false));
        assert!(!own_entity_hidden(true, true, false));
        assert!(!own_entity_hidden(false, false, false));
        assert!(own_entity_hidden(true, false, true));
    }

    #[test]
    fn the_engines_chase_camera_moves_the_picture_and_not_the_gun_of_the_demo() {
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        assert!(crate::chase_camera::EngineChase::from_cvars(&cvars).is_none());
        cvars.set("chase_active", "1");
        let shoot = |engine_chase| {
            let inputs = ViewInputs {
                now: 1.0,
                frametime: 0.01,
                default_fov: 90.0,
                engine_chase,
                ..ViewInputs::default()
            };
            let mut player = cs_clientcore::DemoPlayer::from_bytes(&gap121_demo_bytes()).unwrap();
            let mut vb = ViewBuilder::new();
            vb.build_demo(&mut player, Vec::new(), Vec3::ZERO, &inputs)
                .0
        };
        let plain = shoot(None);
        assert_eq!(plain.engine_chase, None);
        let chase = shoot(crate::chase_camera::EngineChase::from_cvars(&cvars));
        let moved = chase.refdef.eye - plain.refdef.eye;
        assert!((moved.truncate().length() - 100.0).abs() < 0.01, "{moved}");
        assert!((moved.z - 16.0).abs() < 0.01, "{moved}");
        assert_eq!(
            chase.engine_chase,
            Some((chase.refdef.eye, chase.refdef.angles))
        );
        assert_eq!(chase.scene.view.origin, chase.refdef.eye);
        assert_eq!(chase.refdef.gun_origin, plain.refdef.gun_origin);
    }

    #[test]
    fn gap_121_forcehltv_view_is_a_spectator_with_no_local_player() {
        let inputs = ViewInputs {
            now: 1.0,
            frametime: 0.01,
            default_fov: 90.0,
            ..ViewInputs::default()
        };
        let bytes = gap121_demo_bytes();
        // Without forcehltv the recorded player's own view is built (not a spectator).
        let mut player = cs_clientcore::DemoPlayer::from_bytes(&bytes).unwrap();
        let mut vb = ViewBuilder::new();
        let (plain, _) = vb.build_demo(&mut player, Vec::new(), Vec3::ZERO, &inputs);
        assert_eq!(plain.observer_mode, 0);
        // With it the view is a spectator camera: chase free, not alive, no viewmodel.
        let mut player = cs_clientcore::DemoPlayer::from_bytes(&bytes).unwrap();
        player.set_force_hltv(true);
        let mut vb = ViewBuilder::new();
        let (hltv, _) = vb.build_demo(&mut player, Vec::new(), Vec3::ZERO, &inputs);
        assert_eq!(hltv.observer_mode, 2);
        assert!(hltv.viewmodel.is_none(), "a spectator has no viewmodel");
        // `specmode 4` switches to in-eye through the demo's own command handler.
        assert!(player.hltv_command("specmode 4"));
        let (eye, _) = vb.build_demo(&mut player, Vec::new(), Vec3::ZERO, &inputs);
        assert_eq!(eye.observer_mode, 4);
    }

    #[test]
    fn a_demo_is_shown_with_the_settings_of_the_viewer() {
        let mut player = cs_clientcore::DemoPlayer::from_bytes(&gap121_demo_bytes()).unwrap();
        for (name, value) in [
            ("cl_shadows", "0"),
            ("cl_minmodels", "1"),
            ("cl_chasedist", "50"),
            ("max_shells", "7"),
            ("spec_autodirector_internal", "0"),
            ("no_such_setting", "1"),
        ] {
            player.set_cvar(name, value);
        }
        // Going back in the demo keeps them.
        player.seek(0.0);
        let shown = ViewCvarSnapshot::from_cvars(Some(player.cvars()));
        assert!(shown.cl_minmodels && !shown.cl_shadows && !shown.director);
        assert_eq!(shown.cl_chasedist, 50.0);
        assert!(player.cvars().find("no_such_setting").is_none());
        let mut vb = ViewBuilder::new();
        let _ = vb.build_demo(&mut player, Vec::new(), Vec3::ZERO, &ViewInputs::default());
        assert_eq!(player.fx_mut().max_shells, 7);
    }

    /// A server that is a capture: each datagram arrives when the clock reaches its time.
    struct Replay {
        records: VecDeque<(f64, Vec<u8>)>,
        clock: Rc<Cell<f64>>,
    }

    impl PacketTransport for Replay {
        fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
            let due = self
                .records
                .front()
                .is_some_and(|(t, _)| *t <= self.clock.get());
            due.then(|| self.records.pop_front())
                .flatten()
                .map(|(_, data)| (PeerAddr::Loopback(0), data))
        }

        fn send(&mut self, _: PeerAddr, _: &[u8]) -> Result<(), TransportError> {
            Ok(())
        }
    }

    fn inputs(now: f64) -> ViewInputs {
        ViewInputs {
            now,
            frametime: 0.01,
            right_hand: true,
            draw_viewmodel: true,
            default_fov: 90.0,
            ..ViewInputs::default()
        }
    }

    /// The scene of a golden capture of the stock server builds without a window or a GPU: the
    /// players and props resolve by `modelindex`, the frames are finite, and the camera is
    /// where the server put the player.
    #[test]
    fn a_golden_replay_builds_scenes_without_a_gpu() {
        let Some(dir) = std::env::var_os("CS16_GOLDEN_DIR") else {
            return;
        };
        let mut replayed = 0;
        for file in ["hlds_join.cs48cap", "hlds_office_join.cs48cap"] {
            let Ok(bytes) = std::fs::read(std::path::Path::new(&dir).join(file)) else {
                continue;
            };
            replayed += 1;
            let records: VecDeque<(f64, Vec<u8>)> = cs_probe::read_capture(&bytes)
                .expect("capture")
                .into_iter()
                .filter(|r| r.dir == cs_probe::Direction::Received)
                .map(|r| (r.time, r.data))
                .collect();
            let last = records.back().map_or(0.0, |r| r.0);
            let clock = Rc::new(Cell::new(0.0));
            let transport = Replay {
                records,
                clock: Rc::clone(&clock),
            };
            let cfg = ConnectionConfig::new("replay", 76_561_197_960_265_730, &md5_hex(b"replay"));
            let mut conn = Connection::new(transport, PeerAddr::Loopback(0), cfg);
            conn.connect();

            let mut builder = ViewBuilder::new();
            let mut best = ViewStats::default();
            let mut frames = 0usize;
            let mut now = 0.0;
            while now < last + 0.5 {
                now += 0.01;
                clock.set(now);
                conn.pump(now);
                if conn.state() != &ConnState::InGame {
                    continue;
                }
                let (view, _) = builder.build(&mut conn, Vec3::ZERO, &inputs(now));
                frames += 1;
                assert!(view.eye.is_finite(), "{file}: eye {:?}", view.eye);
                for e in &view.scene.entities {
                    assert!(
                        e.origin.is_finite() && e.angles.is_finite(),
                        "{file}: {e:?}"
                    );
                    assert!(builder.models.get(e.model).is_some(), "{file}: {e:?}");
                }
                if view.stats.entities > best.entities {
                    best = view.stats;
                }
            }
            eprintln!(
                "{file}: {frames} frames, busiest {best:?}, state {:?}",
                conn.state()
            );
            assert!(
                frames > 0,
                "{file}: never got in the game: {:?}",
                conn.state()
            );
            assert!(best.entities > 0, "{file}: nothing was ever in the scene");
            // The local player is not drawn in first person, so a capture of one player has no
            // studio entity; its brush models (doors, plats) resolve by `modelindex`.
            assert!(
                best.brush > 0,
                "{file}: no brush model resolved by modelindex"
            );
            assert!(!builder.models.is_empty());
        }
        assert!(replayed > 0 || std::env::var_os("CS16_GOLDEN_DIR").is_none());
    }

    #[test]
    fn client_models_get_slots_past_the_server_table() {
        let mut b = ViewBuilder::new();
        let mut precache = cs_clientcore::PrecacheTables::default();
        precache.add(&[cs_proto48::messages::ResourceEntry {
            res_type: cs_clientcore::res_type::MODEL,
            filename: "sprites/smokepuff.spr".to_string(),
            index: 5,
            download_size: 0,
            flags: 0,
            md5: None,
            reserved: None,
        }]);
        assert!(b.ensure_registry(&precache));
        let h = b
            .handle_of(&ModelRef::Precached(5))
            .expect("a precached model");
        assert_eq!(h, ModelHandle(5));
        assert_eq!(b.handle_of(&ModelRef::None), None);
        // A client model needs the registry rebuilt once, then resolves.
        assert_eq!(b.handle_of(&ModelRef::Client("models/shell.mdl")), None);
        assert!(b.ensure_registry(&precache));
        let h = b
            .handle_of(&ModelRef::Client("models/shell.mdl"))
            .expect("a client model");
        assert_eq!(h, ModelHandle(CLIENT_MODEL_BASE));
        assert_eq!(
            b.models.get(h).map(|e| e.name.as_str()),
            Some("models/shell.mdl")
        );
        // Unchanged: no rebuild.
        assert!(!b.ensure_registry(&precache));
    }

    #[test]
    fn intro_camera_client_data_is_not_alive() {
        let cd = cs_proto48::delta::GoldSrcClientData {
            deadflag: 0,
            health: 100.0,
            flags: (1 << 3) | FL_SPECTATOR,
            weapons: 0,
            iuser1: 0,
            ..Default::default()
        };
        assert!(!is_client_alive(&cd));
    }

    #[test]
    fn spawned_player_client_data_is_alive() {
        let cd = cs_proto48::delta::GoldSrcClientData {
            deadflag: 0,
            health: 100.0,
            flags: 1 << 3,
            weapons: WEAPON_SUIT_BIT,
            iuser1: 0,
            ..Default::default()
        };
        assert!(is_client_alive(&cd));
    }

    #[test]
    fn observer_client_data_is_not_alive() {
        let cd = cs_proto48::delta::GoldSrcClientData {
            deadflag: 0,
            health: 100.0,
            flags: 1 << 3,
            weapons: WEAPON_SUIT_BIT,
            iuser1: 4,
            ..Default::default()
        };
        assert!(!is_client_alive(&cd));
    }

    #[test]
    fn single_bullet_impact_uses_exact_spread_without_timestamp_jitter() {
        use cs_assets::bsp::{BspMap, BspModel, Leaf, LightmapAtlas, Node, Plane};
        use cs_clientcore::events::{BulletFire, BulletType, WeaponFireFx};
        use cs_clientcore::{EventFx, FiredEvent};
        use cs_pm::collision::{CONTENTS_EMPTY, CONTENTS_SOLID};

        let mut bsp = BspMap {
            name: "wall".into(),
            skyname: String::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: vec![Plane {
                normal: Vec3::X,
                dist: 128.0,
                plane_type: 0,
            }],
            vertices_raw: Vec::new(),
            visibility: Vec::new(),
            nodes: vec![Node {
                plane: 0,
                children: [-1, -2],
                mins: [-512, -512, -512],
                maxs: [512, 512, 512],
                first_face: 0,
                num_faces: 0,
            }],
            texinfos: Vec::new(),
            faces: Vec::new(),
            lighting: Vec::new(),
            clipnodes: Vec::new(),
            leafs: vec![
                Leaf {
                    contents: CONTENTS_SOLID,
                    vis_offset: -1,
                    mins: [-512, -512, -512],
                    maxs: [512, 512, 512],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
                Leaf {
                    contents: CONTENTS_EMPTY,
                    vis_offset: -1,
                    mins: [-512, -512, -512],
                    maxs: [512, 512, 512],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
            ],
            mark_surfaces: Vec::new(),
            edges: Vec::new(),
            surf_edges: Vec::new(),
            models: vec![BspModel {
                mins: Vec3::splat(-512.0),
                maxs: Vec3::splat(512.0),
                origin: Vec3::ZERO,
                head_nodes: [0, -1, -1, -1],
                vis_leafs: 2,
                first_face: 0,
                num_faces: 0,
            }],
            textures: Vec::new(),
            lightmap_atlas: LightmapAtlas {
                width: 0,
                height: 0,
                rgba: Vec::new(),
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        };
        // The trace of the engine takes a model whose first node is the last one for empty.
        bsp.nodes.push(bsp.nodes[0]);

        let mut builder = ViewBuilder::new();
        builder.set_world_context(Some(Arc::new(WorldCollision::from_bsp(&bsp))), None);
        let fired = [FiredEvent {
            index: 1,
            name: Some("events/ak47.sc".into()),
            flags: 0,
            args: cs_proto48::event::EventArgs::default(),
            velocity: Vec3::ZERO,
            fx: EventFx::Weapon(WeaponFireFx {
                weapon: "ak47",
                entity: 1,
                local: true,
                view_anim: None,
                muzzle_flash: false,
                shell: None,
                sound: None,
                bullets: Some(BulletFire {
                    entity: 1,
                    origin: Vec3::ZERO,
                    forward: Vec3::X,
                    right: Vec3::Y,
                    up: Vec3::Z,
                    shots: 1,
                    spread: [0.05, -0.025],
                    distance: 512.0,
                    bullet: BulletType::Mm762,
                    penetration: 2,
                    random_seed: 1,
                }),
            }),
        }];

        let _ = builder.collect_bullet_impacts(&fired, 1.234, false);
        assert_eq!(builder.pending_decals.len(), 1);
        let p1 = builder.pending_decals[0].origin;
        // A new round takes the hole away and leaves the spray.
        let spray = DecalSpawn {
            permanent: true,
            ..builder.pending_decals[0].clone()
        };
        builder.pending_decals.push(spray);
        assert!(!builder.forget_marks_of_last_round(&fired));
        assert_eq!(builder.pending_decals.len(), 2);
        let round = [FiredEvent {
            fx: EventFx::DecalReset,
            ..fired[0].clone()
        }];
        assert!(builder.forget_marks_of_last_round(&round));
        assert_eq!(builder.pending_decals.len(), 1);
        assert!(builder.pending_decals[0].permanent);
        assert!((p1.x - 128.0).abs() < 0.1, "x={}", p1.x);
        assert!((p1.y - 6.4).abs() < 0.2, "y={}", p1.y);
        assert!((p1.z + 3.2).abs() < 0.2, "z={}", p1.z);

        builder.pending_decals.clear();
        let _ = builder.collect_bullet_impacts(&fired, 99.876, false);
        let p2 = builder.pending_decals[0].origin;
        assert!(
            (p1 - p2).length() < 1e-5,
            "single shot impact must be deterministic"
        );
    }

    /// A BSP with one wall slab spanning `x in [near, far]` (solid) in an otherwise empty world.
    pub(crate) fn slab_bsp(near: f32, far: f32) -> cs_assets::bsp::BspMap {
        slabs_bsp(&[(near, far)])
    }

    /// Like [`slab_bsp`] with several slabs, `[(near, far)]` in increasing `x`.
    fn slabs_bsp(slabs: &[(f32, f32)]) -> cs_assets::bsp::BspMap {
        use cs_assets::bsp::{BspMap, BspModel, Face, Leaf, LightmapAtlas, Node, Plane, TexInfo};
        use cs_pm::collision::{CONTENTS_EMPTY, CONTENTS_SOLID};
        let big = 16384i16;
        let side = f32::from(big);
        let planes = slabs.len() * 2;
        let leaf = |contents| Leaf {
            contents,
            vis_offset: -1,
            mins: [-big; 3],
            maxs: [big; 3],
            first_mark_surface: 0,
            num_mark_surfaces: 0,
            ambient_levels: [0; 4],
        };
        BspMap {
            name: "slab".into(),
            skyname: String::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: slabs
                .iter()
                .flat_map(|&(near, far)| [near, far])
                .map(|dist| Plane {
                    normal: Vec3::X,
                    dist,
                    plane_type: 0,
                })
                .collect(),
            // Every plane carries one square face with the texture `wall`.
            vertices_raw: slabs
                .iter()
                .flat_map(|&(near, far)| [near, far])
                .flat_map(|x| {
                    [(-side, -side), (side, -side), (side, side), (-side, side)]
                        .map(|(y, z)| Vec3::new(x, y, z))
                })
                .collect(),
            visibility: Vec::new(),
            // Node `2k` is the near face of slab `k` (behind it: empty), node `2k + 1` its far
            // face (behind it: solid, in front: the next slab or empty).
            nodes: (0..slabs.len() * 2)
                .map(|i| {
                    let children = if i % 2 == 0 {
                        [i as i16 + 1, -2]
                    } else if i + 1 < slabs.len() * 2 {
                        [i as i16 + 1, -1]
                    } else {
                        [-2, -1]
                    };
                    Node {
                        plane: i as u32,
                        children,
                        mins: [-big; 3],
                        maxs: [big; 3],
                        first_face: i as u16,
                        num_faces: 1,
                    }
                })
                .collect(),
            texinfos: vec![TexInfo {
                s_vec: Vec3::Y / 128.0,
                s_shift: 0.0,
                t_vec: Vec3::Z / 128.0,
                t_shift: 0.0,
                miptex: 0,
                flags: 0,
            }],
            faces: (0..planes)
                .map(|i| Face {
                    plane: i as u16,
                    plane_side: 0,
                    first_edge: i as i32 * 4,
                    num_edges: 4,
                    texinfo: 0,
                    styles: [0; 4],
                    lightmap_offset: -1,
                })
                .collect(),
            lighting: Vec::new(),
            clipnodes: Vec::new(),
            leafs: vec![leaf(CONTENTS_SOLID), leaf(CONTENTS_EMPTY)],
            mark_surfaces: Vec::new(),
            edges: (0..planes as u16 * 4).map(|v| [v, v]).collect(),
            surf_edges: (0..planes as i32 * 4).collect(),
            models: vec![BspModel {
                mins: Vec3::splat(-16384.0),
                maxs: Vec3::splat(16384.0),
                origin: Vec3::ZERO,
                head_nodes: [0, -1, -1, -1],
                vis_leafs: 2,
                first_face: 0,
                num_faces: 0,
            }],
            textures: vec![cs_assets::wad::DecodedTexture {
                name: "wall".into(),
                width: 16,
                height: 16,
                rgba: Vec::new(),
                alpha_test: false,
            }],
            lightmap_atlas: LightmapAtlas {
                width: 0,
                height: 0,
                rgba: Vec::new(),
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        }
    }

    fn bullet_event(
        bullet: BulletType,
        shots: u32,
        spread: [f32; 2],
        distance: f32,
        penetration: i32,
        random_seed: u32,
    ) -> cs_clientcore::FiredEvent {
        use cs_clientcore::events::{BulletFire, WeaponFireFx};
        use cs_clientcore::{EventFx, FiredEvent};
        FiredEvent {
            index: 1,
            name: Some("events/ak47.sc".into()),
            flags: 0,
            args: cs_proto48::event::EventArgs::default(),
            velocity: Vec3::ZERO,
            fx: EventFx::Weapon(WeaponFireFx {
                weapon: "ak47",
                entity: 1,
                local: true,
                view_anim: None,
                muzzle_flash: false,
                shell: None,
                sound: None,
                bullets: Some(BulletFire {
                    entity: 1,
                    origin: Vec3::ZERO,
                    forward: Vec3::X,
                    right: Vec3::Y,
                    up: Vec3::Z,
                    shots,
                    spread,
                    distance,
                    bullet,
                    penetration,
                    random_seed,
                }),
            }),
        }
    }

    #[test]
    fn gap_139_flashlight_is_a_point_dlight_at_the_trace_end_like_retail() {
        use crate::render::lighting::{
            DLightPool, entity_brightlight_dlight, entity_dimlight_dlight,
            local_brightlight_dlight, local_flashlight_dlight,
        };
        // Wall 300 units ahead: dlight at the wall, key 1, radius 80, grey (500/300 -> 1)^2 = 255.
        let coll = WorldCollision::from_bsp(&slab_bsp(300.0, 400.0));
        let eye = Vec3::new(0.0, 0.0, 64.0);
        let mut solids = PmPhysEnts::default();
        solids.push_physent(cs_pm::physent::world_physent(Some(&coll)));
        let near = local_flashlight_dlight(eye, Vec3::X, Some((&coll, &solids)), 10.0);
        assert_eq!((near.key, near.radius), (1, 80.0));
        assert!((near.origin.x - 300.0).abs() < 2.0, "{:?}", near.origin);
        assert_eq!(near.color, [255; 3]);
        assert!((near.die - 10.2).abs() < 1e-9);
        // Open air: end of the 2000-unit trace, grey = (500/2000)^2 * 255 = 15.
        let far = local_flashlight_dlight(eye, Vec3::X, None, 10.0);
        assert!((far.origin.x - 2000.0).abs() < 1e-3);
        assert_eq!(far.color, [15; 3]);
        // Brightlight and other entities' dimlight.
        let b = local_brightlight_dlight(Vec3::new(1.0, 2.0, 3.0), 1.0);
        assert_eq!((b.key, b.radius, b.color), (1, 400.0, [250; 3]));
        assert_eq!((b.origin.z, b.die), (19.0, 1.2));
        let b = entity_brightlight_dlight(7, Vec3::ZERO, 31, 1.0);
        assert_eq!((b.key, b.radius, b.die), (7, 431.0, 1.001));
        let d = entity_dimlight_dlight(9, Vec3::ZERO, 31, 1.0);
        assert_eq!((d.key, d.radius, d.color), (9, 231.0, [100; 3]));
        assert!((d.die - 1.001).abs() < 1e-9);
        // The same key updates in place; the uniform carries them as point lights only.
        let mut pool = DLightPool::default();
        pool.add_light(near);
        let again = local_flashlight_dlight(eye, Vec3::X, Some((&coll, &solids)), 10.1);
        pool.add_light(again);
        pool.add_light(d);
        assert_eq!(pool.dlights.len(), 2);
        let u = pool.pack_uniform(Vec3::ZERO);
        assert_eq!((u.counts[0], u.counts[1]), (2, 0));

        // A box in the way has the light on its side, a hostage at its origin.
        let mut thing = cs_pm::physent::world_physent(None);
        thing.model = cs_pm::physent::PhysModel::None;
        thing.view.is_brush_model = false;
        thing.view.origin = Vec3::new(200.0, 0.0, 28.0);
        (thing.view.mins, thing.view.maxs) =
            (Vec3::new(-16.0, -16.0, 0.0), Vec3::new(16.0, 16.0, 72.0));
        for (solid, at) in [
            (2, Vec3::new(184.0, 0.0, 64.0)),
            (3, Vec3::new(200.0, 0.0, 28.0)),
        ] {
            thing.view.solid = solid;
            let mut solids = solids.clone();
            solids.push_physent(thing.clone());
            let l = local_flashlight_dlight(eye, Vec3::X, Some((&coll, &solids)), 10.0);
            assert!(l.origin.abs_diff_eq(at, 0.1), "{solid}: {:?}", l.origin);
        }
    }

    fn slab_builder(near: f32, far: f32) -> ViewBuilder {
        let mut builder = ViewBuilder::new();
        builder.set_world_context(
            Some(Arc::new(WorldCollision::from_bsp(&slab_bsp(near, far)))),
            None,
        );
        builder
    }

    #[test]
    fn a_texture_that_is_not_listed_is_concrete_whatever_its_name_says() {
        let table = TextureTable::parse(
            b"D mydirt\nM METALPLATE12\nT METALPLATE123\nG grid1\nW OUT_WOOD\n",
        );
        for (name, want) in [
            // Listed, in any case, behind an animation prefix and one mark.
            ("MyDirt", b'D'),
            ("-0mydirt", b'D'),
            ("+a~mydirt", b'D'),
            ("{grid1", b'G'),
            ("out_wood", b'W'),
            // Not listed: no word in the name helps.
            ("SandWallBig", b'C'),
            ("-1SandRock", b'C'),
            ("old_wood_crate", b'C'),
            ("{fence", b'C'),
            ("!water", b'C'),
            // The mark is taken off after the animation prefix, never before it.
            ("{+0mydirt", b'C'),
            // Twelve characters are compared: the name with thirteen is never found.
            ("METALPLATE12", b'M'),
            ("METALPLATE123", b'M'),
            ("METALPLATE12xyz", b'M'),
            ("", b'C'),
            ("+", b'C'),
        ] {
            assert_eq!(bullet_texture_type(&table, name), want, "{name}");
        }
        let long = TextureTable::parse(b"M METALPLATE123\n");
        assert_eq!(bullet_texture_type(&long, "METALPLATE123"), b'C');
    }

    /// `client.dll` `0x10001f60` / `0x10001da0`: concrete throws 15 to 30 yellow streaks and a
    /// smoke of 65; a listed dirt wall throws none and its smoke is 40. The two orange streaks of
    /// the hit itself come with both. Neither the distance nor the weapon changes the number.
    #[test]
    fn a_hit_on_an_unlisted_wall_throws_yellow_streaks_at_any_distance() {
        let shoot = |materials: &[u8], x: f32, bullet, seed| {
            let mut b = slab_builder(x, x + 500.0);
            b.materials = TextureTable::parse(materials);
            let fired = [bullet_event(bullet, 1, [0.0, 0.0], 8192.0, 1, seed)];
            let _ = b.collect_bullet_impacts(&fired, 1.0, false);
            let count = |color| {
                let streaks = &b.particles.retail().streaks;
                streaks.iter().filter(|s| s.color == color).count()
            };
            assert_eq!(b.wall_puffs.len(), 1);
            (count(4), count(5), b.wall_puffs[0].rgb)
        };
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..100 {
            for (x, bullet) in [
                (40.0, BulletType::Mm762),
                (3000.0, BulletType::Mm762),
                (3000.0, BulletType::Mag338),
            ] {
                let (yellow, orange, rgb) = shoot(b"D mydirt\n", x, bullet, seed);
                assert!((15..=30).contains(&yellow), "{yellow} at {x}");
                assert_eq!((orange, rgb), (2, [65; 3]));
                seen.insert(yellow);
            }
            let dirt = shoot(b"D wall\n", 40.0, BulletType::Mm762, seed);
            assert_eq!(dirt, (0, 2, [40; 3]));
        }
        assert_eq!((seen.first(), seen.last()), (Some(&15), Some(&30)));
    }

    #[test]
    fn gap_117_wallbang_through_a_thin_wall_marks_the_exit_surface_too() {
        // 8 units of concrete: the AK-47's 78 power * 0.25 carries the bullet 19 units, so it
        // leaves the wall and the exit face gets its own decal, sparks and smoke.
        let mut builder = slab_builder(128.0, 136.0);
        let fired = [bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 2, 7)];
        let sounds = builder.collect_bullet_impacts(&fired, 1.0, false);
        let xs: Vec<f32> = builder.pending_decals.iter().map(|d| d.origin.x).collect();
        assert_eq!(xs.len(), 2, "entry and exit decals: {xs:?}");
        // Traces stop 1/32 unit short of the surface.
        assert!((xs[0] - 128.0).abs() < 0.1, "entry {xs:?}");
        assert!((xs[1] - 136.0).abs() <= 1.1, "exit {xs:?}");
        for d in &builder.pending_decals {
            assert!(d.decal_name.starts_with("{shot"), "{}", d.decal_name);
            assert!(!d.permanent);
        }
        assert_eq!(builder.wall_puffs.len(), 2, "one smoke puff per impact");
        let entry_puff = builder.wall_puffs[0];
        assert!(WALL_PUFF_SPRITES.contains(&entry_puff.sprite));
        assert!(
            (entry_puff.origin.x - 123.0).abs() < 0.1,
            "puff starts 5 units off the surface: {}",
            entry_puff.origin.x
        );
        assert!(
            entry_puff.vel.x < -24.0 && entry_puff.vel.x > -31.0,
            "{:?}",
            entry_puff.vel
        );
        assert_eq!(entry_puff.rgb, [65, 65, 65], "concrete smoke colour");
        // One texture sound at the entry (`EV_HLDM_CheckTexture`); the exit has none.
        let tex = sounds
            .iter()
            .filter(|s| format!("{s:?}").contains("player/pl_step"))
            .count();
        assert_eq!(tex, 1, "{sounds:?}");
    }

    /// The solid things of an update that has `visible` where they are drawn.
    fn solids_of(
        builder: &ViewBuilder,
        precache: &PrecacheTables,
        visible: &[VisibleEntity],
    ) -> PmPhysEnts {
        let entities = visible.iter().map(|e| cs_clientcore::frames::FrameEntity {
            state: cs_proto48::delta::GoldSrcEntityState {
                number: e.number,
                modelindex: e.modelindex,
                origin: e.origin,
                angles: e.angles,
                rendermode: e.rendermode,
                ..e.state.clone()
            },
            is_new: false,
        });
        let frame = cs_clientcore::frames::Frame {
            entities: entities.collect(),
            ..Default::default()
        };
        let mut store = cs_clientcore::entities::EntityStore::default();
        store.max_clients = 4;
        solid_entities(&store, precache, &frame, builder.collision.as_deref())
    }

    #[test]
    fn a_bullet_marks_a_moving_part_of_the_map_with_its_number_and_model() {
        use cs_assets::bsp::{BspModel, Plane};

        let mut bsp = slab_bsp(400.0, 500.0);
        // `*1` is a slab from x = -16 to 16.
        let (plane, node) = (bsp.planes.len(), bsp.nodes.len());
        bsp.planes.extend([-16.0, 16.0].map(|dist| Plane {
            normal: Vec3::X,
            dist,
            plane_type: 0,
        }));
        for (i, children) in [[node as i16 + 1, -2], [-2, -1]].into_iter().enumerate() {
            let mut n = bsp.nodes[0];
            (n.plane, n.children, n.num_faces) = ((plane + i) as u32, children, 0);
            bsp.nodes.push(n);
        }
        bsp.models.push(BspModel {
            head_nodes: [node as i32, -1, -1, -1],
            mins: Vec3::splat(-16.0),
            maxs: Vec3::splat(16.0),
            ..bsp.models[0]
        });
        let mut builder = ViewBuilder::new();
        builder.set_world_context(Some(Arc::new(WorldCollision::from_bsp(&bsp))), None);
        let mut precache = PrecacheTables::default();
        for (index, name) in [(1u16, "maps/slab.bsp"), (2, "*1")] {
            let entry = cs_clientcore::PrecacheEntry {
                name: name.into(),
                download_size: 0,
                flags: 0,
            };
            precache.models.insert(index, entry);
        }
        let lift = VisibleEntity {
            number: 10,
            kind: EntityKind::Normal,
            model: cs_clientcore::ModelKind::Brush,
            modelindex: 2,
            origin: Vec3::X * 100.0,
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255; 3],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: cs_proto48::delta::GoldSrcEntityState {
                solid: SOLID_BSP as u8,
                mins: Vec3::splat(-16.0),
                maxs: Vec3::splat(16.0),
                ..Default::default()
            },
        };
        builder.solids = solids_of(&builder, &precache, std::slice::from_ref(&lift));
        let (view, _) = builder.build_parts(
            &precache,
            &mut ClientEffects::default(),
            &BTreeMap::new(),
            None,
            Some(0),
            None,
            cs_clientcore::interp::EmitResult {
                entities: vec![lift],
                ..Default::default()
            },
            vec![bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 1, 7)],
            Vec3::ZERO,
            &ViewInputs::default(),
        );
        let mark = &view.decals[0];
        assert!((mark.origin.x - 84.0).abs() < 0.1, "{mark:?}");
        assert_eq!((mark.entity_index, mark.model_index), (10, 2));
    }

    /// `hw.dll` `0x101a4d50`: the solid list is of the newest update, whatever is drawn.
    #[test]
    fn shots_and_cameras_meet_things_where_the_newest_update_has_them() {
        let mut b = slab_builder(400.0, 500.0);
        let mut thing = world_physent(None);
        thing.model = cs_pm::physent::PhysModel::None;
        thing.view.is_brush_model = false;
        thing.view.info = 10;
        thing.view.origin = Vec3::new(100.0, 0.0, 0.0);
        (thing.view.mins, thing.view.maxs) = (Vec3::splat(-16.0), Vec3::splat(16.0));
        thing.view.rendermode = 2;
        let fired = [bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 1, 7)];
        for (solid, decal, camera) in [(SOLID_BSP, 84.0, 84.0), (3, 400.0, 400.0)] {
            thing.view.solid = solid;
            b.solids = PmPhysEnts::default();
            b.solids.push_physent(world_physent(b.collision.as_deref()));
            b.solids.push_physent(thing.clone());
            b.pending_decals.clear();
            let _ = b.collect_bullet_impacts(&fired, 1.0, false);
            let marks: Vec<_> = b.pending_decals.iter().collect();
            // A lift takes the mark; a hostage takes the bullet, but no mark.
            if solid == SOLID_BSP {
                assert_eq!(marks.len(), 1);
                assert!((marks[0].origin.x - decal).abs() < 0.1, "{marks:?}");
                assert_eq!(marks[0].entity_index, 10);
                assert_eq!(marks[0].decal_name, "{bproof1");
            } else {
                assert!(marks.is_empty(), "{marks:?}");
            }
            // The camera stops at the lift and looks past the hostage.
            let hit = b.chase_trace(Vec3::ZERO, Vec3::X * 450.0);
            assert!((hit.end.x - camera).abs() < 0.1, "{hit:?}");
            assert_eq!(hit.normal, Vec3::NEG_X);
        }
    }

    #[test]
    fn bullet_on_player_plays_bullet_hit() {
        let player = |number: u16, x: f32, eflags: u8, usehull: u8| VisibleEntity {
            number,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 5,
            origin: Vec3::new(x, 0.0, 0.0),
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 0,
            renderfx: 0,
            rendercolor: [0; 3],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: cs_proto48::delta::GoldSrcEntityState {
                solid: 3,
                eflags,
                usehull,
                ..Default::default()
            },
        };
        let shoot = |visible: &[VisibleEntity], bullet| {
            let mut b = slab_builder(400.0, 500.0);
            let fired = [bullet_event(bullet, 1, [0.0, 0.0], 4096.0, 2, 7)];
            let mut out = Vec::new();
            b.collect_bullet_impacts_into(&fired, visible, 1.0, false, &mut out);
            (out, b.pending_decals.len(), b.wall_puffs.len())
        };
        // The shooter (entity 1) stands around the muzzle and is not hit.
        let (sounds, decals, puffs) = shoot(
            &[player(1, 0.0, 2, 0), player(4, 200.0, 2, 0)],
            BulletType::Mm762,
        );
        let hit = sounds[0].name.as_deref().unwrap();
        assert!(hit.starts_with("weapons/bullet_hit"), "{hit}");
        assert_eq!((sounds[0].volume, sounds[0].attenuation), (1.0, 1.0));
        assert!((sounds[0].origin.x - (184.0 - 0.031_25)).abs() < 1e-3);
        // The bullet goes on to the wall: one texture sound, one decal, one puff from there.
        assert_eq!((decals, puffs), (1, 1));
        let steps = sounds
            .iter()
            .filter(|s| s.name.as_deref().unwrap().starts_with("player/pl_step"))
            .count();
        assert_eq!(steps, 1, "{sounds:?}");
        // Without the flesh bit the default step sound plays; buckshot plays nothing.
        let (sounds, ..) = shoot(&[player(4, 200.0, 0, 0)], BulletType::Mm762);
        assert!(
            sounds[0]
                .name
                .as_deref()
                .unwrap()
                .starts_with("player/pl_step")
        );
        assert!((sounds[0].origin.x - 184.0).abs() < 0.1);
        let (sounds, ..) = shoot(&[player(4, 200.0, 2, 0)], BulletType::Buckshot);
        assert!(!format!("{sounds:?}").contains("bullet_hit"));
        // A ducked player is 36 units tall: a shot 20 units above the centre misses.
        let mut high = player(4, 200.0, 2, 1);
        high.origin.z = -20.0;
        let (sounds, ..) = shoot(&[high.clone()], BulletType::Mm762);
        assert!(!format!("{sounds:?}").contains("bullet_hit"));
        high.state.usehull = 0;
        let (sounds, ..) = shoot(&[high], BulletType::Mm762);
        assert!(format!("{sounds:?}").contains("bullet_hit"));
    }

    #[test]
    fn gap_117_thick_wall_and_zero_penetration_stop_at_the_first_surface() {
        let mut builder = slab_builder(128.0, 228.0);
        let fired = [bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 2, 7)];
        let _ = builder.collect_bullet_impacts(&fired, 1.0, false);
        assert_eq!(builder.pending_decals.len(), 1, "19 units cannot cross 100");
        assert_eq!(builder.wall_puffs.len(), 1);

        let mut builder = slab_builder(128.0, 136.0);
        let fired = [bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 0, 7)];
        let sounds = builder.collect_bullet_impacts(&fired, 1.0, false);
        assert!(builder.pending_decals.is_empty() && sounds.is_empty());
    }

    #[test]
    fn gap_117_bullet_stuck_in_a_thick_wall_stops_there() {
        // After 19 units the bullet sits inside the 100-unit slab. A trace that starts in a solid
        // has fraction 0 in the engine (`hw.dll` `0x101e2dc0`), and `client.dll` `0x10001f60`
        // ends a bullet that got nowhere: the second wall is never reached.
        let decals = |slabs: &[(f32, f32)]| {
            let mut builder = ViewBuilder::new();
            let bsp = slabs_bsp(slabs);
            builder.set_world_context(Some(Arc::new(WorldCollision::from_bsp(&bsp))), None);
            let fired = [bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 2, 7)];
            let _ = builder.collect_bullet_impacts(&fired, 1.0, false);
            let at = builder.pending_decals.iter().map(|d| d.origin.x.round());
            at.collect::<Vec<_>>()
        };
        assert_eq!(decals(&[(128.0, 228.0), (600.0, 608.0)]), [128.0]);
        // Through a thin one it goes on: in, out and the next wall.
        let thin = decals(&[(128.0, 136.0), (600.0, 608.0)]);
        assert_eq!(thin[..3], [128.0, 136.0, 600.0]);
    }

    #[test]
    fn gap_117_shot_beyond_the_ammunition_distance_does_not_penetrate() {
        // 9mm goes through walls only within 800 units of the gun.
        let mut near = slab_builder(500.0, 508.0);
        let fired = [bullet_event(BulletType::Nine, 1, [0.0, 0.0], 4096.0, 2, 3)];
        let _ = near.collect_bullet_impacts(&fired, 1.0, false);
        assert_eq!(near.pending_decals.len(), 2, "wall at 500: entry + exit");
        let mut far = slab_builder(1200.0, 1208.0);
        let _ = far.collect_bullet_impacts(&fired, 1.0, false);
        assert_eq!(
            far.pending_decals.len(),
            1,
            "wall at 1200 is past 800: entry only"
        );
    }

    #[test]
    fn gap_117_shotgun_pellets_follow_the_event_seed_and_not_the_clock() {
        let hits = |seed: u32, now: f64| {
            let mut b = slab_builder(256.0, 4096.0);
            let fired = [bullet_event(
                BulletType::Buckshot,
                8,
                [0.2, 0.2],
                2048.0,
                1,
                seed,
            )];
            let _ = b.collect_bullet_impacts(&fired, now, false);
            b.pending_decals
                .iter()
                .map(|d| (d.origin.y, d.origin.z))
                .collect::<Vec<_>>()
        };
        let a = hits(42, 1.0);
        assert_eq!(a.len(), 8);
        // `EV_HLDM_FireBullets` never looks up a texture for buckshot: no texture sound.
        let mut b = slab_builder(256.0, 4096.0);
        let fired = [bullet_event(
            BulletType::Buckshot,
            8,
            [0.2, 0.2],
            2048.0,
            1,
            42,
        )];
        let sounds = b.collect_bullet_impacts(&fired, 1.0, false);
        assert!(
            !sounds
                .iter()
                .any(|s| format!("{s:?}").contains("player/pl_step")),
            "{sounds:?}"
        );
        assert_eq!(
            a,
            hits(42, 123.456),
            "the wall clock must not move the pellets"
        );
        assert_ne!(a, hits(43, 1.0), "another event seed gives another pattern");
        // The sum of two draws per axis is within +-1 and the pair inside the unit disc.
        let bound = 256.0 * 0.2 * 1.0001;
        assert!(a.iter().all(|&(y, z)| y.abs() <= bound && z.abs() <= bound));
        assert!(a.iter().any(|&(y, z)| y != 0.0 || z != 0.0));
    }

    #[test]
    fn a_sign_stands_over_every_player_that_talks_but_the_own_one() {
        let mut builder = ViewBuilder::default();
        let _ = register_client_model_slot(&mut builder.client_models, VOICE_ICON_SPRITE);
        builder.ensure_registry(&PrecacheTables::default());
        let icon = builder.client_handle(VOICE_ICON_SPRITE).unwrap();
        let mut out = FrameView::default();
        for number in 1..=5u16 {
            let at = Vec3::new(f32::from(number) * 100.0, 8.0, 36.0);
            let mut r = RenderEntity::new(number, icon, at);
            r.player = number != 4;
            r.effects = if number == 3 { EF_NODRAW } else { 0 };
            out.scene.entities.push(r);
        }
        // Player 1 is the own one, 3 is not drawn, 4 no player, 5 silent, 9 not in sight.
        builder.set_talking_players(vec![0, 1, 2, 3, 8]);
        builder.emit_voice_icons(&mut out, Some(1));
        let signs = &out.scene.entities[5..];
        assert_eq!(signs.len(), 1);
        assert_eq!(signs[0].origin, Vec3::new(200.0, 8.0, 81.0));
        assert_eq!((signs[0].scale, signs[0].renderamt), (0.5, 255));
        assert_eq!(signs[0].rendermode, EntRenderMode::TransAdd);
        assert_eq!(signs[0].renderfx, RENDERFX_NO_DISSIPATION);
        // In third person the own player has one too.
        out.scene.entities.truncate(5);
        builder.emit_voice_icons(&mut out, None);
        assert_eq!(out.scene.entities.len(), 7);
    }

    #[test]
    fn gap_117_wall_puffs_reach_the_scene_as_additive_sprites() {
        let mut builder = slab_builder(128.0, 228.0);
        for sprite in WALL_PUFF_SPRITES {
            let _ = register_client_model_slot(&mut builder.client_models, sprite);
        }
        builder.ensure_registry(&PrecacheTables::default());
        let fired = [bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 1, 5)];
        let _ = builder.collect_bullet_impacts(&fired, 10.0, false);
        let mut out = FrameView::default();
        builder.puff_clock = 10.0;
        builder.emit_wall_puffs(&mut out, 10.01, 10.01);
        let first = &out.scene.entities[0];
        assert!((first.frame - 0.35).abs() < 1e-4, "{}", first.frame);
        assert_eq!(first.renderamt, 149);
        let mut out = FrameView::default();
        builder.emit_wall_puffs(&mut out, 10.1, 10.1);
        assert_eq!(out.scene.entities.len(), 1);
        let r = &out.scene.entities[0];
        assert_eq!(r.rendermode, EntRenderMode::TransAdd);
        assert_eq!(r.renderamt, 148, "one step darker per drawn frame");
        assert_eq!(r.rendercolor, [65, 65, 65]);
        assert!((r.frame - 3.5).abs() < 1e-3, "0.1 s at 35 fps: {}", r.frame);
        assert!(r.scale >= 0.4 && r.scale <= 0.6, "{}", r.scale);
        assert_eq!(out.stats.sprites, 1);
        // Gone once the 30 frames have played.
        let mut out = FrameView::default();
        for i in 2..=9 {
            out = FrameView::default();
            let t = 10.0 + f64::from(i) * 0.1;
            builder.emit_wall_puffs(&mut out, t, t as f32);
        }
        assert!(out.scene.entities.is_empty());
    }

    #[test]
    fn gap_117_wall_puff_hit_callback_reverses_the_tangent_and_scales_by_one_and_a_half() {
        // Sliding along +x+z into a floor (n = +z): the tangent (+x, 30 of speed 50) comes back as -x at 1.5x.
        let v = wall_puff_hit_velocity(Vec3::new(30.0, 0.0, -40.0), Vec3::Z);
        assert!((v - Vec3::new(-45.0, 0.0, 0.0)).length() < 1e-3, "{v:?}");
        // Straight into the wall: no tangent, no motion left.
        let v = wall_puff_hit_velocity(Vec3::new(0.0, 0.0, -40.0), Vec3::Z);
        assert!(v.length() < 1e-3, "{v:?}");
        // Speed is capped at 2000 before the 1.5.
        let v = wall_puff_hit_velocity(Vec3::new(9000.0, 0.0, -1.0), Vec3::Z);
        assert!((v.length() - 3000.0).abs() < 1.0, "{v:?}");
        assert_eq!(wall_puff_hit_velocity(Vec3::ZERO, Vec3::Z), Vec3::ZERO);
    }

    #[test]
    fn gap_117_puff_running_into_the_world_is_thrown_back_by_the_callback() {
        let mut builder = slab_builder(100.0, 4096.0);
        builder.wall_puffs.push(ActiveWallPuff {
            sprite: WALL_PUFF_SPRITES[0],
            origin: Vec3::new(99.0, 0.0, 0.0),
            vel: Vec3::new(120.0, 60.0, 0.0),
            frame: 0.0,
            amt: WALL_PUFF_AMT,
            scale: 0.4,
            rgb: [40; 3],
        });
        builder.puff_clock = 5.0;
        builder.step_wall_puffs(5.0 + 1.0 / 60.0);
        let p = builder.wall_puffs[0];
        assert!(
            p.origin.x < 100.0 + 1e-3,
            "stopped at the wall: {:?}",
            p.origin
        );
        // Tangent (+y) reversed and scaled: (d x n) x n with n = -x.
        assert!(p.vel.y < -80.0 && p.vel.x.abs() < 1e-2, "{:?}", p.vel);
    }

    #[test]
    fn gap_117_breakable_brush_takes_a_break_decal_before_bproof() {
        let mut builder = slab_builder(128.0, 4096.0);
        let mut rng = FxRandom::new(3);
        let mut sounds = Vec::new();
        let hit = |plain, classnumber| BulletTrace {
            fraction: 0.5,
            pos: Vec3::new(128.0, 0.0, 0.0),
            normal: Vec3::NEG_X,
            start_solid: false,
            all_solid: false,
            entity: 4,
            modelindex: 1,
            plain,
            classnumber,
            body: None,
        };
        let style = ImpactStyle {
            rgb: [40; 3],
            scale: 0.4,
        };
        for h in [hit(false, 1), hit(true, 0), hit(false, 0)] {
            builder.decal_gunshot(&h, 0, style, false, 1.0, false, &mut rng, &mut sounds);
        }
        let names: Vec<_> = builder
            .pending_decals
            .iter()
            .map(|d| d.decal_name.clone())
            .collect();
        assert!(
            ["{break1", "{break2", "{break3"].contains(&names[0].as_str()),
            "{names:?}"
        );
        assert!(names[1].starts_with("{shot"), "{names:?}");
        assert_eq!(names[2], "{bproof1");
    }

    #[test]
    fn gap_117_wall_puffs_drift_play_35fps_and_die_after_thirty_frames() {
        let mut builder = slab_builder(128.0, 228.0);
        let fired = [bullet_event(BulletType::Mm762, 1, [0.0, 0.0], 4096.0, 1, 5)];
        let _ = builder.collect_bullet_impacts(&fired, 10.0, false);
        let p0 = builder.wall_puffs[0];
        assert_eq!(p0.frame, 0.0);
        builder.puff_clock = 10.0;
        // 10 ms frames; the sprite's 30 frames last 85.7 of them.
        for i in 1..=85 {
            builder.step_wall_puffs(10.0 + f64::from(i) * 0.01);
            if i == 17 {
                // Frame 5.95: nothing but its own speed has moved it.
                let at = builder.wall_puffs[0].origin;
                let want = p0.origin + p0.vel * 0.17;
                assert!((at - want).length() < 1e-3, "{at:?} {want:?}");
            }
        }
        let p1 = builder.wall_puffs[0];
        assert!((p1.frame - 29.75).abs() < 1e-3, "{}", p1.frame);
        builder.step_wall_puffs(10.86);
        assert!(builder.wall_puffs.is_empty(), "30 frames at 35 fps is over");
    }

    /// The callback's numbers, evaluated by hand: one step per frame at any frame rate, the wind
    /// starting towards +x and +y.
    #[test]
    fn wall_puffs_take_one_callback_step_per_frame() {
        let puff = |frame| ActiveWallPuff {
            sprite: WALL_PUFF_SPRITES[0],
            origin: Vec3::ZERO,
            vel: Vec3::new(-28.0, 0.0, 0.0),
            frame,
            amt: WALL_PUFF_AMT,
            scale: 0.4,
            rgb: [40; 3],
        };
        for dt in [0.01, 0.004] {
            let mut builder = ViewBuilder::new();
            builder.wall_puffs.push(puff(8.0));
            for i in 1..=2 {
                builder.step_wall_puffs(f64::from(i) * dt);
            }
            // x: -28·0.97 + 0.075 = -27.085, then ·0.97 + 0.15; z: 0.7, then 0.7·0.97 + 0.7.
            let v = builder.wall_puffs[0].vel;
            assert!(
                (v - Vec3::new(-26.12245, 0.22275, 1.379)).length() < 1e-4,
                "{v:?}"
            );
        }
        // Between frame 6 and 7 only the wind works.
        let mut builder = ViewBuilder::new();
        builder.wall_puffs.push(puff(6.1));
        builder.step_wall_puffs(0.01);
        let v = builder.wall_puffs[0].vel;
        assert!(
            (v - Vec3::new(-27.925, 0.075, 0.0)).length() < 1e-4,
            "{v:?}"
        );
    }

    #[test]
    fn puffs_past_max_smokepuffs_in_a_second_are_dropped() {
        let mut builder = ViewBuilder::new();
        builder.max_smokepuffs = 3;
        let mut rng = FxRandom::new(1);
        let style = ImpactStyle {
            rgb: [40; 3],
            scale: 0.4,
        };
        for i in 0..5 {
            let at = Vec3::new(i as f32, 0.0, 0.0);
            builder.spawn_wall_puff(at, Vec3::Z, 25, style, 1.0, &mut rng);
        }
        let xs: Vec<f32> = builder.wall_puffs.iter().map(|p| p.origin.x).collect();
        assert_eq!(xs, [0.0, 1.0, 2.0], "the first ones stay");
        builder.spawn_wall_puff(Vec3::ZERO, Vec3::Z, 25, style, 2.1, &mut rng);
        assert_eq!(builder.wall_puffs.len(), 4);
    }

    #[test]
    fn build_parts_nudges_vieworg_by_one_32nd_and_keeps_bobbing_in_the_air() {
        let mut builder = ViewBuilder::new();
        let precache = cs_clientcore::PrecacheTables::default();
        let mut fx = ClientEffects::default();
        let userinfos = BTreeMap::new();
        let mut pred = Prediction {
            predicted: true,
            simorg: Vec3::new(10.0, 20.0, 30.0),
            viewheight: Vec3::new(0.0, 0.0, 17.0),
            simvel: Vec3::new(250.0, 0.0, 0.0),
            onground: 0,
            ..Default::default()
        };

        let cd = cs_proto48::delta::GoldSrcClientData {
            origin: Vec3::new(10.0, 20.0, 30.0),
            view_ofs: Vec3::new(0.0, 0.0, 17.0),
            ..Default::default()
        };
        let emitted = cs_clientcore::interp::EmitResult::default();
        let (v_ground, _) = builder.build_parts(
            &precache,
            &mut fx,
            &userinfos,
            Some(cd.clone()),
            Some(0),
            Some(&pred),
            emitted,
            Vec::new(),
            Vec3::ZERO,
            &inputs(0.2),
        );
        let steady = Vec3::new(10.03125, 20.03125, 47.03125);
        assert!((v_ground.eye - steady).length() < 1e-4);
        assert!((v_ground.refdef.eye - steady - Vec3::Z * v_ground.bob).length() < 1e-4);
        assert!(v_ground.bob > 0.0);

        pred.onground = -1;
        let emitted_air = cs_clientcore::interp::EmitResult::default();
        let (v_air, _) = builder.build_parts(
            &precache,
            &mut fx,
            &userinfos,
            Some(cd),
            Some(0),
            Some(&pred),
            emitted_air,
            Vec::new(),
            Vec3::ZERO,
            &inputs(0.4),
        );
        // The original's own values for frames of `inputs().frametime` at 250 units/s.
        let mut clock = 0.0;
        for bob in [v_ground.bob, v_air.bob] {
            clock += f64::from(inputs(0.0).frametime as f32);
            let want = crate::view_effects::calc_bob(clock, pred.simvel, &BobParams::default());
            assert!((bob - want).abs() < 1e-5, "{bob} vs {want}");
        }
        assert_ne!(v_air.bob, v_ground.bob);
    }

    /// The pool's step of a frame, which shows the entries: none of them moves in no time.
    fn step_tempents(fx: &mut ClientEffects, world: &MapFxWorld, time: f64) {
        let clock = cs_clientcore::tempents::TempEntClock {
            time,
            frametime: 0.0,
            gravity: 800.0,
        };
        let sounds = &mut cs_clientcore::sound::SoundQueue::default();
        fx.tempents
            .update(clock, world, &mut FxRandom::new(1), sounds);
    }

    /// The smoke of `gunsmoke` with the files of the game: it lives as long as its frames take at
    /// 35 a second, and the first picture that can show it does.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn installed_gun_smoke_sprites_are_drawn_from_the_first_picture() {
        use cs_clientcore::tempents::{RetailSmoke, SmokeCloudConfig, puff_kind};

        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            eprintln!("SKIPPED: no game directory (set CS16_GAMEDIR)");
            return;
        };
        let frames = |path| GoldSrcSprite::load(&vfs, path).unwrap().entries.len();
        let frames = GUN_SMOKE_SPRITES.map(frames);
        assert!(frames.iter().all(|n| *n > 1), "{frames:?}");
        let world = MapFxWorld::new(None, Some(vfs.clone()), Rc::default());
        let mut fx = ClientEffects::with_seed(1);
        for i in 0..40 {
            let puff = RetailSmoke {
                origin: Vec3::new(50.0, 1.0, 2.0),
                direction: Vec3::X,
                speed: 0,
                scale: 0.3,
                grey: 20,
                kind: [puff_kind::PISTOL_SMOKE, puff_kind::RIFLE_SMOKE][i % 2],
                base_velocity: None,
                wobble: false,
                framerate: 35.0,
            };
            let (cfg, rng) = (SmokeCloudConfig::default(), &mut FxRandom::new(i as u64));
            assert!(fx.tempents.spawn_retail_smoke(puff, cfg, &world, rng, 1.0));
        }
        let mut want = BTreeMap::new();
        for smoke in fx.tempents.active() {
            let ModelRef::Client(name) = smoke.model else {
                panic!("{:?}", smoke.model);
            };
            let n = GUN_SMOKE_SPRITES.iter().position(|s| *s == name).unwrap();
            let life = (smoke.die - 1.0) * 35.0;
            assert!(
                life > 1.0 && life <= frames[n] as f64 + 0.01,
                "{name} {life}"
            );
            *want.entry(name.to_string()).or_insert(0) += 1;
        }
        assert_eq!(want.len(), GUN_SMOKE_SPRITES.len());

        step_tempents(&mut fx, &world, 1.01);
        let mut builder = ViewBuilder::new();
        let (picture, _) = builder.build_parts(
            &PrecacheTables::default(),
            &mut fx,
            &BTreeMap::new(),
            None,
            None,
            None,
            Default::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.01),
        );
        let lists = crate::render::scene::build_draw_lists(&picture.scene, &builder.models);
        let mut drawn = BTreeMap::new();
        for sprite in &lists.sprites {
            let name = builder.models.get(sprite.model).unwrap().name.clone();
            *drawn.entry(name).or_insert(0) += 1;
        }
        assert_eq!(drawn, want);
    }

    #[test]
    fn occluded_glow_entity_and_te_glowsprite_are_suppressed_while_unoccluded_remains() {
        use cs_assets::bsp::{BspMap, BspModel, Leaf, LightmapAtlas, Node, Plane};
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_clientcore::sound::SoundQueue;
        use cs_clientcore::tempents::FxRandom;
        use cs_pm::collision::{CONTENTS_EMPTY, CONTENTS_SOLID};
        use cs_proto48::delta::GoldSrcEntityState;

        let mut bsp = BspMap {
            name: "glow_view".into(),
            skyname: String::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            hostage_spawns: Vec::new(),
            brush_entities: Vec::new(),
            planes: vec![
                Plane {
                    normal: Vec3::X,
                    dist: 128.0,
                    plane_type: 0,
                },
                Plane {
                    normal: Vec3::X,
                    dist: 0.0,
                    plane_type: 0,
                },
            ],
            vertices_raw: Vec::new(),
            visibility: Vec::new(),
            nodes: vec![
                Node {
                    plane: 0,
                    children: [-1, -2],
                    mins: [-512; 3],
                    maxs: [512; 3],
                    first_face: 0,
                    num_faces: 0,
                },
                Node {
                    plane: 1,
                    children: [-1, -2],
                    mins: [-64; 3],
                    maxs: [64; 3],
                    first_face: 0,
                    num_faces: 0,
                },
            ],
            texinfos: Vec::new(),
            faces: Vec::new(),
            lighting: Vec::new(),
            clipnodes: Vec::new(),
            leafs: vec![
                Leaf {
                    contents: CONTENTS_SOLID,
                    vis_offset: -1,
                    mins: [-512; 3],
                    maxs: [512; 3],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
                Leaf {
                    contents: CONTENTS_EMPTY,
                    vis_offset: -1,
                    mins: [-512; 3],
                    maxs: [512; 3],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
            ],
            mark_surfaces: Vec::new(),
            edges: Vec::new(),
            surf_edges: Vec::new(),
            models: vec![
                BspModel {
                    mins: Vec3::splat(-512.0),
                    maxs: Vec3::splat(512.0),
                    origin: Vec3::ZERO,
                    head_nodes: [0, -1, -1, -1],
                    vis_leafs: 2,
                    first_face: 0,
                    num_faces: 0,
                },
                BspModel {
                    mins: Vec3::splat(-64.0),
                    maxs: Vec3::splat(64.0),
                    origin: Vec3::ZERO,
                    head_nodes: [1, -1, -1, -1],
                    vis_leafs: 2,
                    first_face: 0,
                    num_faces: 0,
                },
            ],
            textures: Vec::new(),
            lightmap_atlas: LightmapAtlas {
                width: 0,
                height: 0,
                rgba: Vec::new(),
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        };
        // The trace of the engine takes a model whose first node is the last one for empty.
        bsp.nodes.push(bsp.nodes[0]);

        let mut builder = ViewBuilder::new();
        let coll = Arc::new(WorldCollision::from_bsp(&bsp));
        builder.set_world_context(Some(coll.clone()), None);
        let mut precache = PrecacheTables::default();
        for (idx, name) in [
            (1u16, "maps/glow_view.bsp"),
            (2, "*1"),
            (3, "sprites/glow01.spr"),
            (4, "sprites/ledglow.spr"),
        ] {
            precache.models.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }
        let fx_world = MapFxWorld::new(Some(coll), None, Rc::default());
        let mut rng = FxRandom::new(1);
        let mut sounds = SoundQueue::default();
        let mut fx = ClientEffects::default();
        // TE_GLOWSPRITE #1 unoccluded in open air (x=50), #2 occluded behind world wall (x=200),
        // #3 occluded behind SOLID_BSP func_wall at y=60 (x=80 is in front of world wall x=128).
        for pos in [
            Vec3::new(50.0, 0.0, 0.0),
            Vec3::new(200.0, 0.0, 0.0),
            Vec3::new(80.0, 60.0, 0.0),
        ] {
            fx.tempents.spawn_effect(
                &TempEffect::GlowSprite {
                    position: pos,
                    model: 4,
                    life: 10,
                    scale: 10,
                    brightness: 255,
                },
                1.0,
                &precache,
                &fx_world,
                &mut rng,
                &mut sounds,
            );
        }

        let make_vis = |number, model, modelindex, origin, rendermode, solid| VisibleEntity {
            number,
            kind: EntityKind::Normal,
            model,
            modelindex,
            origin,
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState {
                solid,
                mins: Vec3::splat(-8.0),
                maxs: Vec3::splat(8.0),
                ..Default::default()
            },
        };
        let emitted = EmitResult {
            entities: vec![
                // Opaque SOLID_BSP crate (*1) placed at (60, 60, 0) blocking (80, 60, 0) from (0, 0, 0).
                make_vis(
                    10,
                    CoreModelKind::Brush,
                    2,
                    Vec3::new(60.0, 60.0, 0.0),
                    0,
                    4,
                ),
                // Unoccluded env_glow at (40, -40, 0).
                make_vis(
                    11,
                    CoreModelKind::Sprite,
                    3,
                    Vec3::new(40.0, -40.0, 0.0),
                    3,
                    0,
                ),
                // A brush in the same mode behind the wall: only sprites glow.
                make_vis(
                    13,
                    CoreModelKind::Brush,
                    2,
                    Vec3::new(180.0, -40.0, 0.0),
                    3,
                    0,
                ),
                // Occluded env_glow behind world BSP at (180, -40, 0).
                make_vis(
                    12,
                    CoreModelKind::Sprite,
                    3,
                    Vec3::new(180.0, -40.0, 0.0),
                    3,
                    0,
                ),
            ],
            ..Default::default()
        };

        step_tempents(&mut fx, &fx_world, 1.05);
        builder.solids = solids_of(&builder, &precache, &emitted.entities);
        // The crate is drawn elsewhere: only where the newest update has it counts.
        let mut emitted = emitted;
        emitted.entities[0].origin = Vec3::new(20.0, -20.0, 0.0);
        let (frame_view, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            None,
            None,
            None,
            emitted,
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.05),
        );
        let draw_lists = crate::render::scene::build_draw_lists(&frame_view.scene, &builder.models);
        assert_eq!(
            draw_lists.sprites.len(),
            2,
            "expected only the unoccluded env_glow and unoccluded TE_GLOWSPRITE, got {:?}",
            draw_lists
                .sprites
                .iter()
                .map(|s| s.origin)
                .collect::<Vec<_>>()
        );
        let origins: Vec<Vec3> = draw_lists.sprites.iter().map(|s| s.origin).collect();
        assert!(origins.contains(&Vec3::new(40.0, -40.0, 0.0)));
        assert!(origins.contains(&Vec3::new(50.0, 0.0, 0.0)));
        let brushes = &draw_lists.trans_brush;
        assert_eq!(brushes.len(), 1);
        assert_eq!(brushes[0].mode, EntRenderMode::Glow);
    }

    /// GAP-145 (retail client.dll `StudioDrawModel`/`StudioSetupBones`): the viewmodel mirror is
    /// `cl_righthand`, inverted for the knife, and absent while holding a shield; the idle/bob
    /// angles do not depend on the hand (`calc_viewmodel_angles` takes no handedness).
    #[test]
    fn gap_145_viewmodel_mirror_follows_righthand_knife_inversion_and_shield() {
        use cs_clientcore::interp::EmitResult;
        use cs_clientcore::weapons_predict::weapon_id;
        use cs_clientcore::{PrecacheEntry, Prediction, WeaponState};
        use cs_proto48::delta::GoldSrcClientData;

        let truth = [
            // (righthand, knife, shield) -> mirrored
            ((true, false, false), true),
            ((false, false, false), false),
            ((true, true, false), false),
            ((false, true, false), true),
            ((true, false, true), false),
            ((true, true, true), false),
        ];
        for ((rh, knife, shield), want) in truth {
            assert_eq!(
                viewmodel_is_mirrored(rh, knife, shield),
                want,
                "{rh} {knife} {shield}"
            );
        }

        let mut precache = PrecacheTables::default();
        for (idx, name) in [(10u16, "models/v_ak47.mdl"), (11u16, "models/v_knife.mdl")] {
            precache.models.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }
        let frame = |right_hand: bool, vm: i32, id: i32, shield: bool| {
            let mut builder = ViewBuilder::new();
            let mut fx = ClientEffects::default();
            let cd = GoldSrcClientData {
                health: 100.0,
                weapons: 1 << 31,
                fov: 90.0,
                viewmodel: vm,
                ..Default::default()
            };
            let pred = Prediction {
                predicted: true,
                viewmodel: vm,
                holding_shield: shield,
                weapon: WeaponState {
                    fov: 90.0,
                    viewmodel: vm,
                    weapon_id: id,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut ins = inputs(1.0);
            ins.right_hand = right_hand;
            let (fv, _) = builder.build_parts(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                Some(cd),
                Some(0),
                Some(&pred),
                EmitResult::default(),
                Vec::new(),
                Vec3::ZERO,
                &ins,
            );
            fv.viewmodel.expect("viewmodel visible").right_hand
        };
        let ak = weapon_id::AK47;
        assert!(
            frame(true, 10, ak, false),
            "ak47 + cl_righthand 1 is mirrored"
        );
        assert!(
            !frame(false, 10, ak, false),
            "cl_righthand 0 leaves the model as authored"
        );
        assert!(
            !frame(true, 11, weapon_id::KNIFE, false),
            "knife inverts cl_righthand"
        );
        assert!(frame(false, 11, weapon_id::KNIFE, false));
        assert!(
            !frame(true, 10, ak, true),
            "a held shield is never mirrored"
        );
    }

    #[test]
    fn quick_switch_resets_view_anim_and_plays_5004_once_without_ack_double_play() {
        use cs_clientcore::events::ViewAnim;
        use cs_clientcore::interp::EmitResult;
        use cs_clientcore::{PrecacheEntry, Prediction, WeaponState};
        use cs_proto48::delta::GoldSrcClientData;

        let mut builder = ViewBuilder::new();
        if let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) {
            builder.set_world_context(None, Some(vfs));
        }
        let mut precache = PrecacheTables::default();
        for (idx, name) in [
            (10u16, "models/v_awp.mdl"),
            (11u16, "models/v_knife.mdl"),
            (12u16, "models/v_deagle.mdl"),
        ] {
            precache.models.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }

        let mut fx = ClientEffects::default();
        let make_cd = |fov: f32, vm: i32, anim: i32| GoldSrcClientData {
            health: 100.0,
            weapons: 1 << 31,
            fov,
            viewmodel: vm,
            weaponanim: anim,
            ..Default::default()
        };
        let make_pred = |fov: f32, vm: i32, anim: i32| Prediction {
            predicted: true,
            viewmodel: vm,
            weapon: WeaponState {
                fov,
                viewmodel: vm,
                weaponanim: anim,
                ..Default::default()
            },
            ..Default::default()
        };

        // Frame 1: AWP zoomed (fov = 40) -> viewmodel is hidden while scoped, server cd still stale at 40.
        let cd_zoomed = make_cd(40.0, 10, 0);
        let pred_zoomed = make_pred(40.0, 10, 0);
        let (fv1, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd_zoomed.clone()),
            Some(0),
            Some(&pred_zoomed),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.0),
        );
        assert!(fv1.viewmodel.is_none());

        // Frame 2: Predicted quick-switch AWP -> Knife while cd is still stale (fov=40, vm=10):
        // the knife comes up at once, the view stays zoomed until the server's word.
        let pred_knife = make_pred(90.0, 11, 3);
        let (fv2, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd_zoomed),
            Some(0),
            Some(&pred_knife),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.02),
        );
        assert_eq!((fv2.fov, fv2.hud_fov), (40.0, 40));
        let vm2 = fv2.viewmodel.expect("the knife shows in the zoomed view");
        assert_eq!(vm2.path, "models/v_knife.mdl");
        assert_eq!(vm2.sequence, 3);
        assert!((vm2.animtime - 1.02).abs() < 1e-4);

        // Frame 3: Server ack arrives 30ms later with svc_weaponanim(3, 0) & updated cd:
        // Must NOT restart animtime!
        fx.hud.server_weapon_anim = Some(ViewAnim {
            sequence: 3,
            body: 0,
        });
        let cd_knife = make_cd(90.0, 11, 3);
        let (fv3, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd_knife),
            Some(0),
            Some(&pred_knife),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.05),
        );
        let vm3 = fv3.viewmodel.expect("knife viewmodel");
        assert!(
            (vm3.animtime - 1.02).abs() < 1e-4,
            "server ack must not reset deploy animtime: {}",
            vm3.animtime
        );

        // Frame 4: Quick-switch Knife -> AWP: resets ViewAnim to AWP deploy (seq=5, animtime=1.10).
        let pred_awp = make_pred(90.0, 10, 5);
        let (fv4, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(make_cd(90.0, 10, 5)),
            Some(0),
            Some(&pred_awp),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.10),
        );
        let vm4 = fv4.viewmodel.expect("awp viewmodel");
        assert_eq!(vm4.path, "models/v_awp.mdl");
        assert_eq!(vm4.sequence, 5);
        assert!((vm4.animtime - 1.10).abs() < 1e-4);

        // Frame 5-7: Switch to Deagle (seq 5 draw has MDL 5004 event "weapons/de_deploy.wav" at frame 1):
        // plays 5004 once as the deploy sequence passes frame 1, and server svc_weaponanim ack must NOT replay it.
        let pred_deagle = make_pred(90.0, 12, 5);
        let cd_deagle = make_cd(90.0, 12, 5);
        let _ = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd_deagle.clone()),
            Some(0),
            Some(&pred_deagle),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.20),
        );
        let (fv6, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd_deagle.clone()),
            Some(0),
            Some(&pred_deagle),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &ViewInputs {
                frametime: 0.05,
                ..inputs(1.25)
            },
        );
        if builder.vfs.is_some() {
            assert_eq!(fv6.anim_sounds, vec!["weapons/de_deploy.wav".to_string()]);
        }
        fx.hud.server_weapon_anim = Some(ViewAnim {
            sequence: 5,
            body: 0,
        });
        let (fv7, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd_deagle),
            Some(0),
            Some(&pred_deagle),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &ViewInputs {
                frametime: 0.03,
                ..inputs(1.28)
            },
        );
        let vm7 = fv7.viewmodel.expect("deagle viewmodel");
        assert!(
            (vm7.animtime - 1.20).abs() < 1e-4,
            "server ack must not reset deagle deploy animtime: {}",
            vm7.animtime
        );
        if builder.vfs.is_some() {
            assert!(
                fv7.anim_sounds.is_empty(),
                "5004 must not double-play on server ack"
            );
        }
    }

    #[test]
    fn build_into_reuses_frame_view_buffers_and_flat_entity_positions() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};

        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        precache.models.insert(
            1,
            PrecacheEntry {
                name: "maps/de_dust2.bsp".into(),
                download_size: 0,
                flags: 0,
            },
        );
        precache.models.insert(
            2,
            PrecacheEntry {
                name: "models/player.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        precache.models.insert(
            3,
            PrecacheEntry {
                name: "models/v_ak47.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        precache.models.insert(
            4,
            PrecacheEntry {
                name: "models/p_ak47.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );

        let mut userinfos = BTreeMap::new();
        userinfos.insert(1, r"\name\Bot1\model\urban\".to_string());
        userinfos.insert(2, r"\name\Bot2\model\leet\".to_string());

        let cd = GoldSrcClientData {
            health: 100.0,
            weapons: WEAPON_SUIT_BIT,
            fov: 90.0,
            viewmodel: 3,
            weaponanim: 0,
            ..Default::default()
        };
        let make_emitted = |t: f32| EmitResult {
            entities: (2u16..=17)
                .map(|num| VisibleEntity {
                    number: num,
                    kind: EntityKind::Player,
                    model: CoreModelKind::Studio,
                    modelindex: 2,
                    origin: Vec3::new(num as f32 * 10.0 + t, 20.0, 0.0),
                    angles: Vec3::ZERO,
                    frame: t,
                    sequence: 4,
                    rendermode: 0,
                    renderamt: 255,
                    renderfx: 0,
                    rendercolor: [255, 255, 255],
                    local_player: false,
                    studio_lerp: true,
                    latched: Default::default(),
                    state: GoldSrcEntityState {
                        weaponmodel: 4,
                        ..Default::default()
                    },
                })
                .collect(),
            ..Default::default()
        };

        let mut fx = ClientEffects::default();
        let mut frame_view = FrameView::default();

        // Warm-up frame allocates initial capacities.
        let _ = builder.build_parts_into(
            &mut frame_view,
            &precache,
            &mut fx,
            &userinfos,
            Some(cd.clone()),
            Some(0),
            None,
            make_emitted(0.0),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.0),
        );
        assert!(frame_view.entity_positions.len() >= DEFAULT_MAX_EDICTS);
        assert_eq!(
            frame_view.entity_position(2),
            Some(Vec3::new(20.0, 20.0, 0.0))
        );
        assert_eq!(
            frame_view.entity_position(17),
            Some(Vec3::new(170.0, 20.0, 0.0))
        );
        assert_eq!(frame_view.entity_position(999), None);
        assert_eq!(
            frame_view.player_weapons.get(&2).map(String::as_str),
            Some("ak47")
        );

        let ent_ptr = frame_view.scene.entities.as_ptr();
        let ent_cap = frame_view.scene.entities.capacity();
        let pos_ptr = frame_view.entity_positions.as_ptr();
        let vm_path_ptr = frame_view
            .viewmodel
            .as_ref()
            .expect("viewmodel present")
            .path
            .as_ptr();

        // Steady-state frames reuse exact heap buffers (zero reallocations).
        for step in 1..=10 {
            let t = step as f32;
            // Simulate app.rs take_scene / restore_scene round-trip across render_frame.
            let taken = frame_view.take_scene();
            frame_view.restore_scene(taken);
            let _ = builder.build_parts_into(
                &mut frame_view,
                &precache,
                &mut fx,
                &userinfos,
                Some(cd.clone()),
                Some(0),
                None,
                make_emitted(t),
                Vec::new(),
                Vec3::ZERO,
                &inputs(1.0 + f64::from(step) * 0.01),
            );
            assert_eq!(frame_view.scene.entities.as_ptr(), ent_ptr);
            assert_eq!(frame_view.scene.entities.capacity(), ent_cap);
            assert_eq!(frame_view.entity_positions.as_ptr(), pos_ptr);
            assert_eq!(
                frame_view.viewmodel.as_ref().unwrap().path.as_ptr(),
                vm_path_ptr
            );
            assert_eq!(
                frame_view.entity_position(2),
                Some(Vec3::new(20.0 + t, 20.0, 0.0))
            );
        }

        // Entity #17 removed on next frame: flat table clears stale slot to None.
        let _ = builder.build_parts_into(
            &mut frame_view,
            &precache,
            &mut fx,
            &userinfos,
            Some(cd),
            Some(0),
            None,
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(2.0),
        );
        assert_eq!(frame_view.entity_position(2), None);
        assert_eq!(frame_view.entity_position(17), None);
        assert!(frame_view.player_weapons.is_empty());
    }

    #[test]
    fn blood_sprite_resolves_crimson_rendercolor_with_fallback_and_steam_palette() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::EmitResult;
        use cs_clientcore::sound::SoundQueue;
        use cs_clientcore::tempents::FxRandom;
        use cs_proto48::tempent::TempEffect;

        let mut precache = PrecacheTables::default();
        for (idx, name) in [
            (10u16, "sprites/bloodspray.spr"),
            (11u16, "sprites/blood.spr"),
        ] {
            precache.models.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }

        let run_case = |vfs: Option<Vfs>| {
            let mut builder = ViewBuilder::new();
            builder.set_world_context(None, vfs);
            let mut fx = ClientEffects::default();
            let fx_world = MapFxWorld::new(None, None, Rc::default());
            let mut rng = FxRandom::new(7);
            let mut sounds = SoundQueue::default();
            fx.tempents.spawn_effect(
                &TempEffect::BloodSprite {
                    position: Vec3::new(16.0, 0.0, 32.0),
                    spray: 10,
                    drop: 11,
                    color: 247,
                    scale: 10,
                },
                1.0,
                &precache,
                &fx_world,
                &mut rng,
                &mut sounds,
            );
            step_tempents(&mut fx, &fx_world, 1.01);
            let (fv, _) = builder.build_parts(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                None,
                None,
                None,
                EmitResult::default(),
                Vec::new(),
                Vec3::ZERO,
                &inputs(1.01),
            );
            assert!(fv.stats.tempents > 0, "expected blood tempents in scene");
            for ent in &fv.scene.entities {
                assert!(
                    ent.rendercolor[0] > 100 && ent.rendercolor[1] < 30 && ent.rendercolor[2] < 30,
                    "blood sprite rendercolor must be crimson, got {:?}",
                    ent.rendercolor
                );
            }
        };

        // 1. Without VFS (uses clean-room GoldSrc fallback palette table).
        run_case(None);

        // 2. With real Steam `valve/gfx/palette.lmp` when installed.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let steam = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
            if steam.join("valve/gfx/palette.lmp").is_file()
                && let Ok(vfs) = Vfs::discover(Some(steam), cs_vfs::VfsConfig::default())
            {
                run_case(Some(vfs));
            }
        }
    }

    #[test]
    fn looping_5004_event_fires_once_per_cycle_on_wraparound() {
        use cs_assets::mdl::MdlSeqEvent;

        let mut builder = ViewBuilder::new();
        builder.vm_seq_cache.insert(
            "models/v_loop_test.mdl".to_string(),
            vec![CachedSeqMeta {
                fps: 15.0,
                num_frames: 16, // span = 15 frames = 1.0s per loop
                num_blends: 1,
                looping: true,
                linearmovement: Vec3::ZERO,
                events: vec![
                    MdlSeqEvent {
                        frame: 0,
                        event: 5004,
                        ev_type: 0,
                        options: r"sound\weapons\loop_start.wav".to_string(),
                    },
                    MdlSeqEvent {
                        frame: 14,
                        event: 5004,
                        ev_type: 0,
                        options: "weapons/loop_end.wav".to_string(),
                    },
                ],
            }],
        );
        let vm = ViewmodelView {
            path: "models/v_loop_test.mdl".to_string(),
            sequence: 0,
            body: 0,
            animtime: 1.0,
            right_hand: true,
        };
        let prev = Some(ViewAnimState {
            sequence: 0,
            body: 0,
            started: 1.0,
            generation: 0,
        });
        let mut fired = Vec::new();
        // Step through 2.2 seconds, 13 ms a frame (two wraparounds after t=2.0 and t=3.0).
        for step in 0..=169 {
            let t = 1.0 + step as f32 * 0.013;
            let mut sounds = Vec::new();
            builder.sample_viewmodel_events_into(
                &vm,
                prev,
                GunClock {
                    local: t,
                    client: f64::from(t),
                    frametime: 0.0129,
                    moved: true,
                    now: f64::from(t),
                },
                &RefdefView::default(),
                &mut sounds,
            );
            fired.extend(sounds);
        }
        let starts = fired
            .iter()
            .filter(|s| s.as_str() == "weapons/loop_start.wav")
            .count();
        let ends = fired
            .iter()
            .filter(|s| s.as_str() == "weapons/loop_end.wav")
            .count();
        assert_eq!(
            starts, 3,
            "expected start event after t=1.0, 2.0, 3.0; got {fired:?}"
        );
        assert_eq!(
            ends, 2,
            "expected end event once per completed cycle; got {fired:?}"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_viewmodel_5004_events_cover_reload_silencer_frame0_and_terminal_frame() {
        let steam = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if !steam.join("cstrike").is_dir() {
            return;
        }
        let Ok(vfs) = Vfs::discover(Some(steam), cs_vfs::VfsConfig::default()) else {
            return;
        };
        let mut builder = ViewBuilder::new();
        builder.set_world_context(None, Some(vfs));

        let collect_seq = |builder: &mut ViewBuilder, path: &str, seq: i32, duration: f32| {
            let vm = ViewmodelView {
                path: path.to_string(),
                sequence: seq,
                body: 0,
                animtime: 10.0,
                right_hand: true,
            };
            let prev = Some(ViewAnimState {
                sequence: seq,
                body: 0,
                started: 10.0,
                generation: 0,
            });
            let mut all = Vec::new();
            let steps = (duration / 0.05).ceil() as i32;
            for i in 0..=steps {
                let t = 10.0 + (i as f32 * 0.05 - 0.003).max(0.0);
                let mut frame_sounds = Vec::new();
                builder.sample_viewmodel_events_into(
                    &vm,
                    prev,
                    GunClock {
                        local: t,
                        client: f64::from(t),
                        frametime: 0.05,
                        moved: true,
                        now: f64::from(t),
                    },
                    &RefdefView::default(),
                    &mut frame_sounds,
                );
                all.extend(frame_sounds);
            }
            all
        };

        let ak_reload = collect_seq(&mut builder, "models/v_ak47.mdl", 1, 2.6);
        assert!(
            ak_reload.iter().any(|s| s == "weapons/ak47_clipout.wav"),
            "{ak_reload:?}"
        );
        assert!(
            ak_reload.iter().any(|s| s == "weapons/ak47_clipin.wav"),
            "{ak_reload:?}"
        );

        let ak_draw = collect_seq(&mut builder, "models/v_ak47.mdl", 2, 1.2);
        assert!(
            ak_draw.iter().any(|s| s == "weapons/ak47_boltpull.wav"),
            "{ak_draw:?}"
        );

        let m4_attach = collect_seq(&mut builder, "models/v_m4a1.mdl", 6, 2.1);
        assert!(
            m4_attach
                .iter()
                .any(|s| s == "weapons/m4a1_silencer_on.wav"),
            "{m4_attach:?}"
        );

        let m4_detach = collect_seq(&mut builder, "models/v_m4a1.mdl", 13, 2.1);
        assert!(
            m4_detach
                .iter()
                .any(|s| s == "weapons/m4a1_silencer_off.wav"),
            "{m4_detach:?}"
        );

        // Frame-0 event on `v_m3.mdl` insert (seq 3).
        let m3_insert = collect_seq(&mut builder, "models/v_m3.mdl", 3, 0.6);
        assert!(
            m3_insert.iter().any(|s| s == "weapons/m3_insertshell.wav"),
            "{m3_insert:?}"
        );

        // The event of the last frame (16 of 17) of the `v_tmp.mdl` draw never plays: the
        // original stops the animation a thousandth before it (`hw.dll` `0x101f4190`).
        let tmp_draw = collect_seq(&mut builder, "models/v_tmp.mdl", 2, 1.0);
        assert!(tmp_draw.is_empty(), "{tmp_draw:?}");
    }

    /// `client.dll` `0x1004bdf0`: the leg frame wraps at the number of frames of the sequence, for
    /// one that does not loop as well.
    #[test]
    fn the_leg_frame_wraps_at_the_number_of_frames() {
        let run = Some((60.0, 37, true, 150.0));
        let step = |st: &mut PlayerGaitState, x: f32| {
            studio_process_gait(st, Vec3::X * x, Vec3::ZERO, 4, 1.0, 0.1, run).3
        };
        // 25 units of 150 are 6.1667 of 37 frames. 36.2 is a frame of its own, not 0.2.
        let mut st = PlayerGaitState::new(Vec3::ZERO, 0.0, 36.2, 4);
        assert!((step(&mut st, 0.0) - 36.2).abs() < 1e-4);
        assert!((step(&mut st, 25.0) - 5.366_667).abs() < 1e-3);
        // Backwards through the first frame: 0.5 - 3.7 + 37.
        let mut st = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.5, 4);
        assert!((step(&mut st, -15.0) - 33.8).abs() < 1e-3);
        // A jump of 61 frames at 30 a second, half a second a step.
        let jump = Some((30.0, 61, false, 0.0));
        let mut st = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.0, 6);
        for want in [15.0, 30.0, 45.0, 60.0, 14.0] {
            let got = studio_process_gait(&mut st, Vec3::ZERO, Vec3::ZERO, 6, 1.0, 0.5, jump).3;
            assert!((got - want).abs() < 1e-3, "{got} is not {want}");
        }
    }

    /// `client.dll` `0x1004bf00`: only the start of a jump sets the legs back, after their step.
    #[test]
    fn only_a_jump_starts_the_legs_anew() {
        let mut st = PlayerGaitState::new(Vec3::ZERO, 0.0, 10.0, 1);
        let mut step = |gait: i32| {
            let meta = Some((30.0, 61, false, 0.0));
            studio_process_gait(&mut st, Vec3::ZERO, Vec3::ZERO, gait, 1.0, 0.1, meta).3
        };
        // Each step is 3 frames; the first frame of a jump is 0.
        for (gait, want) in [
            (1, 13.0),
            (7, 16.0),
            (6, 0.0),
            (6, 3.0),
            (7, 6.0),
            (2, 9.0),
            (6, 0.0),
        ] {
            let got = step(gait);
            assert!(
                (got - want).abs() < 1e-4,
                "gait {gait}: {got} is not {want}"
            );
        }
        // Without a leg sequence in between, the next jump starts anew as well.
        st.gait_frame = 20.0;
        st.enter_gait(0);
        assert_eq!(st.gait_frame, 20.0);
        st.enter_gait(6);
        assert_eq!(st.gait_frame, 0.0);
    }

    #[test]
    fn studio_process_gait_drives_velocity_locked_legs_aim_pitch_and_skips_dead_players() {
        use cs_clientcore::interp::VisibleEntity;
        use cs_proto48::delta::GoldSrcEntityState;

        assert_eq!(studio_player_blend(15.0), 0);
        assert_eq!(studio_player_blend(0.0), 127);
        assert_eq!(studio_player_blend(-15.0), 255);

        let mut gait = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.0, 4);
        // Run forward along +X at 250 u/s for 0.1s -> 25 units -> advances gait_frame by (25/150)*37.
        let (yaw_fwd, blend_fwd, ctrl_fwd, f_fwd) = studio_process_gait(
            &mut gait,
            Vec3::new(25.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            4,
            1.0,
            0.1,
            Some((60.0, 37, true, 150.0)),
        );
        assert!(yaw_fwd.abs() < 1e-2);
        assert_eq!(blend_fwd[1], 127);
        assert!((f_fwd - (25.0 / 150.0) * 37.0).abs() < 0.05);
        assert!((i16::from(ctrl_fwd[0]) - 127).abs() <= 1);

        // Run backward along -X while still looking +X -> legs flip 180 deg and gait_frame backs up.
        let (yaw_back, _, _, f_back) = studio_process_gait(
            &mut gait,
            Vec3::new(15.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            4,
            1.0,
            0.1,
            Some((60.0, 37, true, 150.0)),
        );
        assert!(
            yaw_back.abs() < 1e-2,
            "backward run flips leg heading back to forward yaw: {yaw_back}"
        );
        assert!(
            f_back < f_fwd,
            "backward run reverses gait_frame ({f_back} < {f_fwd})"
        );

        // Dead player (`RENDERFX_DEAD_PLAYER`) must NOT run gait (preserves death pose).
        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        precache.models.insert(
            2,
            cs_clientcore::PrecacheEntry {
                name: "models/player.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        builder.ensure_registry(&precache);
        let dead = VisibleEntity {
            number: 3,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::new(50.0, 0.0, 0.0),
            angles: Vec3::new(0.0, 45.0, 0.0),
            frame: 0.0,
            sequence: 101,
            rendermode: 0,
            renderamt: 255,
            renderfx: RENDERFX_DEAD_PLAYER,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: true,
            latched: Default::default(),
            state: GoldSrcEntityState {
                gaitsequence: 4,
                framerate: 1.0,
                ..Default::default()
            },
        };
        let mut prev_blends = Vec::new();
        let rendered = builder
            .render_entity(&dead, 0.016, 1.0, 32, &NO_VIEWS, &mut prev_blends)
            .expect("dead render entity");
        assert!(
            rendered.gait.is_none(),
            "dead player must not receive gait blending"
        );
    }

    #[test]
    fn stair_smooth_tracks_simorg_not_eye_so_flat_unduck_never_smooths() {
        use cs_clientcore::interp::EmitResult;
        use cs_proto48::delta::GoldSrcClientData;

        let mut builder = ViewBuilder::new();
        let precache = PrecacheTables::default();
        let mut fx = ClientEffects::default();
        let userinfos = BTreeMap::new();
        let cd = GoldSrcClientData {
            health: 100.0,
            weapons: WEAPON_SUIT_BIT,
            origin: Vec3::new(0.0, 0.0, 36.0),
            view_ofs: Vec3::new(0.0, 0.0, 12.0),
            ..Default::default()
        };
        let pred_duck = Prediction {
            predicted: true,
            simorg: Vec3::new(0.0, 0.0, 36.0),
            viewheight: Vec3::new(0.0, 0.0, 12.0),
            onground: 0,
            ..Default::default()
        };
        let (v1, _) = builder.build_parts(
            &precache,
            &mut fx,
            &userinfos,
            Some(cd.clone()),
            Some(0),
            Some(&pred_duck),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.0),
        );
        assert!(
            (v1.eye.z - (48.0 + 0.03125)).abs() < 1e-4,
            "duck eye={}",
            v1.eye.z
        );

        // Unduck on flat ground: view_ofs jumps 12 -> 28 while simorg.z stays at 36.0.
        // Eye MUST jump straight to 64.03125 with zero stair smoothing lag!
        let pred_stand = Prediction {
            predicted: true,
            simorg: Vec3::new(0.0, 0.0, 36.0),
            viewheight: Vec3::new(0.0, 0.0, 28.0),
            onground: 0,
            ..Default::default()
        };
        let (v2, _) = builder.build_parts(
            &precache,
            &mut fx,
            &userinfos,
            Some(cd),
            Some(0),
            Some(&pred_stand),
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.01),
        );
        assert!(
            (v2.eye.z - (64.0 + 0.03125)).abs() < 1e-4,
            "flat unduck must NOT stair-smooth: got eye.z={}",
            v2.eye.z
        );
    }

    #[test]
    fn remote_cl_time_drives_entity_anim_clock_prevframe_and_prevseqblending() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::entities::Latched;
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_proto48::delta::GoldSrcEntityState;

        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        precache.models.insert(
            2,
            PrecacheEntry {
                name: "models/player/urban/urban.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        // Populate sequence metadata: seq 0 has 41 frames (span 40), seq 5 has 9 blends.
        builder.vm_seq_cache.insert(
            "models/player/urban/urban.mdl".to_string(),
            (0..=10)
                .map(|i| CachedSeqMeta {
                    fps: 30.0,
                    num_frames: if i == 2 { 41 } else { 31 },
                    num_blends: if i == 5 { 9 } else { 1 },
                    looping: i == 4,
                    linearmovement: Vec3::new(if i == 4 { 150.0 } else { 0.0 }, 0.0, 0.0),
                    events: Vec::new(),
                })
                .collect(),
        );

        let remote = VisibleEntity {
            number: 4,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::new(120.0, 0.0, 0.0),
            angles: Vec3::new(0.0, 45.0, 0.0),
            frame: 0.0,
            sequence: 5,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: true,
            latched: Latched {
                prevsequence: 2,
                sequencetime: 500.0,
                prevseqblending: [42, 180],
                ..Default::default()
            },
            state: GoldSrcEntityState {
                animtime: 500.0,
                framerate: 1.0,
                gaitsequence: 4,
                ..Default::default()
            },
        };

        let drawn = DrawnFrame {
            resets: 0,
            frame: 20.0,
        };
        builder.drawn_frames.insert(4, drawn);

        // Local inputs.now is 2.0s while server cl_time is 500.04s (0.04s into the 0.2s crossfade).
        let mut inp = inputs(2.0);
        inp.cl_time = Some(500.04);
        let mut fx = ClientEffects::default();
        let (fv, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            None,
            Some(0),
            None,
            EmitResult {
                entities: vec![remote.clone()],
                ..Default::default()
            },
            Vec::new(),
            Vec3::ZERO,
            &inp,
        );

        // Scene clock uses server cl_time (500.04), NOT local inputs.now (2.0)!
        assert!((fv.scene.time - 500.04).abs() < 1e-4);
        let ent = fv
            .scene
            .entities
            .iter()
            .find(|e| e.index == 4)
            .expect("remote player");
        let (prev_seq, prev_frame, weight) = ent.prev_sequence.expect("active crossfade");
        assert_eq!(prev_seq, 2);
        assert!(
            (prev_frame - 20.0).abs() < 1e-4,
            "the old sequence fades from the frame it was drawn with, got {prev_frame}"
        );
        assert!(
            (weight - 0.8).abs() < 1e-3,
            "seq_elapsed=0.04 must give crossfade weight 0.8, got {weight}"
        );
        // Not the turn at the change, 42 and 180, but that of the picture.
        assert_eq!(fv.prev_seq_blendings, vec![(4, ent.blending)]);
        assert_ne!(ent.blending, [42, 180]);

        // The old sequence is in the picture until 0.2 s after the change.
        let mut weight_at = |cl_time: f32| {
            inp.cl_time = Some(cl_time);
            let emitted = EmitResult {
                entities: vec![remote.clone()],
                ..Default::default()
            };
            let (fv, _) = builder.build_parts(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                None,
                Some(0),
                None,
                emitted,
                Vec::new(),
                Vec3::ZERO,
                &inp,
            );
            let mut entities = fv.scene.entities.iter();
            let player = entities.find(|e| e.index == 4).expect("remote player");
            player.prev_sequence.map(|p| p.2)
        };
        let late = weight_at(500.15).expect("still fading");
        assert!((late - 0.25).abs() < 1e-3, "{late}");
        assert_eq!(weight_at(500.21), None);

        // Studio frame advances accurately against cl_time (not frozen by inputs.now < animtime).
        let f = studio_frame(
            ent.frame,
            ent.animtime,
            ent.framerate,
            fv.scene.time,
            30.0,
            31,
            false,
        );
        assert!(
            (f - 1.2).abs() < 1e-3,
            "expected 0.04s * 30fps = 1.2 frame, got {f}"
        );

        // 9-blend player model keeps bone controllers neutral [127; 4] even with torso yaw twist!
        assert_eq!(ent.controllers, [127, 127, 127, 127]);
    }

    #[test]
    fn gap_149_entity_animation_follows_cl_time_when_paused_or_scaled_not_the_wall_clock() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::entities::Latched;
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_proto48::delta::GoldSrcEntityState;

        // (scene clock, crossfade weight, studio frame) for a remote player built with the given
        // local wall clock (`inputs.now`) and server `cl_time`.
        let sample = |wall_now: f64, cl_time: f32| -> (f32, f32, f32) {
            let mut builder = ViewBuilder::new();
            let mut precache = PrecacheTables::default();
            precache.models.insert(
                2,
                PrecacheEntry {
                    name: "models/player/urban/urban.mdl".into(),
                    download_size: 0,
                    flags: 0,
                },
            );
            builder.vm_seq_cache.insert(
                "models/player/urban/urban.mdl".to_string(),
                (0..=10)
                    .map(|i| CachedSeqMeta {
                        fps: 30.0,
                        num_frames: if i == 2 { 41 } else { 31 },
                        num_blends: 1,
                        looping: false,
                        linearmovement: Vec3::ZERO,
                        events: Vec::new(),
                    })
                    .collect(),
            );
            let remote = VisibleEntity {
                number: 4,
                kind: EntityKind::Player,
                model: CoreModelKind::Studio,
                modelindex: 2,
                origin: Vec3::new(120.0, 0.0, 0.0),
                angles: Vec3::ZERO,
                frame: 0.0,
                sequence: 5,
                rendermode: 0,
                renderamt: 255,
                renderfx: 0,
                rendercolor: [255, 255, 255],
                local_player: false,
                studio_lerp: true,
                latched: Latched {
                    prevsequence: 2,
                    sequencetime: 500.0,
                    ..Default::default()
                },
                state: GoldSrcEntityState {
                    animtime: 500.0,
                    framerate: 1.0,
                    gaitsequence: 0,
                    ..Default::default()
                },
            };
            let mut inp = inputs(wall_now);
            inp.cl_time = Some(cl_time);
            let mut fx = ClientEffects::default();
            let (fv, _) = builder.build_parts(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                None,
                Some(0),
                None,
                EmitResult {
                    entities: vec![remote],
                    ..Default::default()
                },
                Vec::new(),
                Vec3::ZERO,
                &inp,
            );
            let ent = fv
                .scene
                .entities
                .iter()
                .find(|e| e.index == 4)
                .expect("remote player");
            let weight = ent.prev_sequence.map_or(0.0, |(_, _, w)| w);
            let frame = studio_frame(
                ent.frame,
                ent.animtime,
                ent.framerate,
                fv.scene.time,
                30.0,
                31,
                false,
            );
            (fv.scene.time, weight, frame)
        };

        // Paused game: cl_time frozen while the wall clock runs on -> nothing moves.
        let a = sample(2.0, 500.04);
        let b = sample(40_000.0, 500.04);
        assert!(
            (a.0 - 500.04).abs() < 1e-4 && a.0 == b.0,
            "scene clock is cl_time: {a:?} {b:?}"
        );
        assert_eq!(
            (a.1, a.2),
            (b.1, b.2),
            "wall clock must not move the animation"
        );

        // Half-speed game: 0.04 s of cl_time passes while 0.08 s of wall time does.
        let t0 = sample(2.0, 500.0);
        let slow = sample(2.08, 500.04);
        let fast = sample(2.08, 500.08);
        assert!(
            (slow.2 - t0.2 - 1.2).abs() < 1e-3,
            "0.04 s cl_time = 1.2 frames: {t0:?} {slow:?}"
        );
        assert!(
            (fast.2 - slow.2 - 1.2).abs() < 1e-3,
            "frames follow cl_time deltas: {slow:?} {fast:?}"
        );
        assert!(
            slow.1 < t0.1 && fast.1 < slow.1,
            "crossfade weight falls with cl_time: {t0:?} {slow:?} {fast:?}"
        );
    }

    #[test]
    fn nine_blend_keeps_neutral_controllers_and_zero_gait_centers_yaw_blend() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::VisibleEntity;
        use cs_proto48::delta::GoldSrcEntityState;

        // Directly compare 9-blend vs 1-blend under 45 deg yaw divergence between move and aim.
        let mut st_9 = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.0, 4);
        let (_, blend_9, ctrl_9, _) = studio_process_gait_for_blends(
            &mut st_9,
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(0.0, 45.0, 0.0),
            4,
            1.0,
            0.1,
            Some((60.0, 37, true, 150.0)),
            9,
        );
        assert_eq!(
            ctrl_9,
            [127, 127, 127, 127],
            "9-blend must keep controllers neutral"
        );
        assert!(
            blend_9[0] < 100,
            "9-blend yaw must drive blending[0]: {blend_9:?}"
        );

        let mut st_1 = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.0, 4);
        let (_, _, ctrl_1, _) = studio_process_gait_for_blends(
            &mut st_1,
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(0.0, 45.0, 0.0),
            4,
            1.0,
            0.1,
            Some((60.0, 37, true, 150.0)),
            1,
        );
        assert!(
            ctrl_1[0] > 160,
            "1-blend HL1 model should twist spine controllers: {ctrl_1:?}"
        );

        // Without a leg sequence (a dead player) the turn is worked out all the same
        // (`client.dll` `0x1004aed0`): straight ahead is 255 - 127.
        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        precache.models.insert(
            2,
            PrecacheEntry {
                name: "models/player/leet/leet.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        builder.ensure_registry(&precache);
        let mut ent = VisibleEntity {
            number: 5,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::ZERO,
            angles: Vec3::new(-15.0, 90.0, 0.0),
            frame: 0.0,
            sequence: 105,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: true,
            latched: Default::default(),
            state: GoldSrcEntityState {
                gaitsequence: 0,
                blending: [0, 0],
                controller: [200, 200, 200, 200],
                angles: Vec3::new(5.0, 91.0, 0.0),
                movetype: movetype::TOSS,
                ..Default::default()
            },
        };
        let mut prev_blends = Vec::new();
        let r = builder
            .render_entity(&ent, 0.016, 1.0, 32, &NO_VIEWS, &mut prev_blends)
            .expect("player");
        assert_eq!(r.blending[0], 128, "straight ahead");
        assert_eq!(
            r.blending[1], 255,
            "pitch -15 packed maps to blend_pitch 255"
        );
        assert_eq!(r.controllers, [127, 127, 127, 127]);
        assert_eq!(r.angles, Vec3::new(0.0, 90.0, 0.0), "falling: upright");

        // The server freezes the body on the ground: it lies at the angles of its state, with the
        // pitch, which only bent the upper body until then (`0x100686f0`).
        ent.state.movetype = movetype::NONE;
        let r = builder
            .render_entity(&ent, 0.016, 1.0, 32, &NO_VIEWS, &mut prev_blends)
            .expect("body");
        assert_eq!(r.angles, Vec3::new(5.0, 91.0, 0.0));
        assert_eq!(r.blending, [128, 255]);
    }

    #[test]
    fn gap_148_render_entity_carries_the_audio_driven_mouth_of_its_entity() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::VisibleEntity;
        use cs_proto48::delta::GoldSrcEntityState;

        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        precache.models.insert(
            2,
            PrecacheEntry {
                name: "models/player/leet/leet.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        builder.ensure_registry(&precache);
        let mk = |number: u16| VisibleEntity {
            number,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::ZERO,
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: true,
            latched: Default::default(),
            state: GoldSrcEntityState::default(),
        };
        let mut mouths = vec![0u8; 64];
        mouths[5] = 77;
        builder.set_entity_mouths(mouths);
        let mut prev = Vec::new();
        let speaking = builder
            .render_entity(&mk(5), 0.016, 1.0, 32, &NO_VIEWS, &mut prev)
            .expect("p5");
        let silent = builder
            .render_entity(&mk(6), 0.016, 1.0, 32, &NO_VIEWS, &mut prev)
            .expect("p6");
        let beyond = builder
            .render_entity(&mk(500), 0.016, 1.0, 32, &NO_VIEWS, &mut prev)
            .expect("p500");
        assert_eq!(speaking.mouth, 77);
        assert_eq!(silent.mouth, 0);
        assert_eq!(
            beyond.mouth, 0,
            "entities past the table are closed, not a panic"
        );
    }

    #[test]
    fn a_thing_marked_as_a_dead_player_looks_like_the_player_of_its_amount_or_is_not_there() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::VisibleEntity;
        use cs_proto48::delta::GoldSrcEntityState;

        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        for (index, name) in [(2, "models/w_c4.mdl"), (3, "models/player/leet/leet.mdl")] {
            let name = name.into();
            let entry = PrecacheEntry {
                name,
                download_size: 0,
                flags: 0,
            };
            precache.models.insert(index, entry);
        }
        builder.ensure_registry(&precache);
        let leet = builder.models.resolve(3).expect("in the list");
        builder.player_model_handles[1] = Some(leet);
        let marked = |amount: u8, model| VisibleEntity {
            number: 90,
            kind: EntityKind::Normal,
            model,
            modelindex: 2,
            origin: Vec3::ZERO,
            angles: Vec3::new(0.0, 30.0, 0.0),
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: amount,
            renderfx: RENDERFX_DEAD_PLAYER,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: true,
            latched: Default::default(),
            state: GoldSrcEntityState::default(),
        };
        let mut drawn_as = |amount, model| {
            builder
                .render_entity(
                    &marked(amount, model),
                    0.016,
                    1.0,
                    16,
                    &NO_VIEWS,
                    &mut Vec::new(),
                )
                .map(|r| (r.model, r.controllers, r.angles.y))
        };
        assert_eq!(drawn_as(0, CoreModelKind::Studio), None);
        assert_eq!(drawn_as(17, CoreModelKind::Studio), None);
        assert_eq!(
            drawn_as(2, CoreModelKind::Studio),
            Some((leet, [127; 4], 30.0))
        );
        assert!(drawn_as(0, CoreModelKind::Sprite).is_some(), "a sprite");
    }

    /// GAP-154 (`INVALID`): retail has no client `V_CalcDamage`. `v_dmg_pitch/roll/time` and
    /// `v_kick*` do not exist in `hw.dll` / `client.dll`; the damage kick is the server's
    /// `punchangle`, which reaches the camera verbatim through client data. Taking damage (lower
    /// health) must therefore change nothing on the client by itself.
    #[test]
    fn gap_154_damage_view_kick_is_only_the_server_punchangle() {
        use cs_clientcore::interp::EmitResult;
        use cs_proto48::delta::GoldSrcClientData;

        let cvars = ClientCvars::new();
        for name in [
            "v_dmg_pitch",
            "v_dmg_roll",
            "v_dmg_time",
            "v_kickpitch",
            "v_kickroll",
            "v_kicktime",
        ] {
            assert!(cvars.find(name).is_none(), "retail has no `{name}` cvar");
        }

        let frame_with = |health: f32, punch: Vec3| {
            let mut builder = ViewBuilder::new();
            let precache = PrecacheTables::default();
            let mut fx = ClientEffects::default();
            let cd = GoldSrcClientData {
                health,
                fov: 90.0,
                view_ofs: Vec3::new(0.0, 0.0, 17.0),
                punchangle: punch,
                ..Default::default()
            };
            builder
                .build_parts(
                    &precache,
                    &mut fx,
                    &BTreeMap::new(),
                    Some(cd),
                    Some(0),
                    None,
                    EmitResult::default(),
                    Vec::new(),
                    Vec3::new(10.0, 20.0, 0.0),
                    &inputs(1.0),
                )
                .0
        };
        let kick = Vec3::new(-4.0, 0.0, 3.5);
        let healthy = frame_with(100.0, Vec3::ZERO);
        let hurt_no_punch = frame_with(20.0, Vec3::ZERO);
        let hurt_punched = frame_with(20.0, kick);
        // Health alone adds no client-side kick (no `V_CalcDamage`)...
        assert_eq!(healthy.punch, hurt_no_punch.punch);
        assert_eq!(healthy.roll_deg, hurt_no_punch.roll_deg);
        assert_eq!(healthy.scene.view.forward, hurt_no_punch.scene.view.forward);
        // ...while the server `punchangle` is applied as sent.
        assert_eq!(hurt_punched.punch, kick);
        assert_ne!(
            hurt_punched.scene.view.forward,
            hurt_no_punch.scene.view.forward
        );
    }

    /// Retail ground truth for GAP-154: the strings are absent from the retail binaries (with a
    /// positive control that does exist in each). Found through the crate's Steam discovery
    /// (`Vfs::discover`: `CS16_GAMEDIR`, then Steam libraries); the DLLs are only read. Skips
    /// without a retail install; `CS16_REQUIRE_RETAIL=1` makes that a failure.
    #[test]
    fn gap_154_retail_binaries_have_no_v_dmg_or_v_kick_strings() {
        let require = std::env::var_os("CS16_REQUIRE_RETAIL").is_some_and(|v| v == "1");
        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert!(
                !require,
                "CS16_REQUIRE_RETAIL=1 but no retail install was found"
            );
            eprintln!("SKIPPED gap_154 retail binary check: no Half-Life install found");
            return;
        };
        let hl = vfs.root().to_path_buf();
        let mut checked = 0;
        for (rel, control) in [
            ("hw.dll", &b"cl_updaterate"[..]),
            ("swds.dll", &b"sv_maxspeed"[..]),
            ("cstrike/cl_dlls/client.dll", &b"v_ipitch_level"[..]),
            ("cstrike/dlls/mp.dll", &b"mp_freezetime"[..]),
        ] {
            let path = hl.join(rel);
            let Ok(bytes) = std::fs::read(&path) else {
                assert!(!require, "CS16_REQUIRE_RETAIL=1 but {path:?} is missing");
                continue;
            };
            checked += 1;
            let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
            assert!(
                has(control),
                "positive control {control:?} missing in {path:?}"
            );
            for needle in [&b"v_dmg_pitch"[..], b"v_dmg_roll", b"v_dmg_time", b"v_kick"] {
                assert!(!has(needle), "{path:?} unexpectedly contains {needle:?}");
            }
        }
        if checked == 0 {
            eprintln!("SKIPPED gap_154 retail binary check: no DLLs under {hl:?}");
        }
    }

    #[test]
    fn cl_lw_retriggers_consecutive_identical_sequences_and_ignores_server_echo() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::events::{ViewAnim, WeaponFireFx};
        use cs_clientcore::interp::EmitResult;
        use cs_proto48::delta::GoldSrcClientData;

        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        precache.models.insert(
            10,
            PrecacheEntry {
                name: "models/v_m3.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        // Non-looping idle (seq 0) + shell insert (seq 3) with frame-0 5004 sound + shoot1 (seq 1).
        builder.vm_seq_cache.insert(
            "models/v_m3.mdl".to_string(),
            vec![
                CachedSeqMeta {
                    fps: 15.0,
                    num_frames: 11, // non-looping idle (flags == 0x0)
                    num_blends: 1,
                    looping: false,
                    linearmovement: Vec3::ZERO,
                    events: Vec::new(),
                },
                CachedSeqMeta {
                    fps: 30.0,
                    num_frames: 20,
                    num_blends: 1,
                    looping: false,
                    linearmovement: Vec3::ZERO,
                    events: vec![MdlSeqEvent {
                        frame: 0,
                        event: 5001,
                        ev_type: 0,
                        options: "21".to_string(),
                    }],
                },
                CachedSeqMeta {
                    fps: 30.0,
                    num_frames: 15,
                    num_blends: 1,
                    looping: false,
                    linearmovement: Vec3::ZERO,
                    events: Vec::new(),
                },
                CachedSeqMeta {
                    fps: 30.0,
                    num_frames: 15,
                    num_blends: 1,
                    looping: false,
                    linearmovement: Vec3::ZERO,
                    events: vec![MdlSeqEvent {
                        frame: 0,
                        event: 5004,
                        ev_type: 0,
                        options: "weapons/m3_insertshell.wav".to_string(),
                    }],
                },
            ],
        );

        let mut fx = ClientEffects::default();
        let cd = GoldSrcClientData {
            health: 100.0,
            weapons: WEAPON_SUIT_BIT,
            fov: 90.0,
            viewmodel: 10,
            weaponanim: 0,
            ..Default::default()
        };

        // Initial frame initializes weapon viewmodel.
        let _ = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd.clone()),
            Some(0),
            None,
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.0),
        );

        // Consecutive M3 shell inserts 3 -> 3 -> 3 under cl_lw: each restarts animtime & fires frame-0 5004!
        for (idx, t) in [1.50, 1.95, 2.40].into_iter().enumerate() {
            let mut inp = inputs(t);
            inp.cl_lw = true;
            inp.predicted_view_anims = vec![(3, 0)];
            let (fv, _) = builder.build_parts(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                Some(cd.clone()),
                Some(0),
                None,
                EmitResult::default(),
                Vec::new(),
                Vec3::ZERO,
                &inp,
            );
            let vm = fv.viewmodel.expect("m3 vm");
            assert_eq!(vm.sequence, 3);
            assert!(
                (vm.animtime - t as f32).abs() < 1e-4,
                "insert #{idx} must restart from frame 0 at {t}, got {}",
                vm.animtime
            );
            assert_eq!(
                fv.anim_sounds,
                vec!["weapons/m3_insertshell.wav".to_string()],
                "insert #{idx} must fire frame-0 5004 sound"
            );
        }

        // Delayed server cd.weaponanim & svc_weaponanim echo under cl_lw must be ignored (no stutter!).
        let mut cd_echo = cd.clone();
        cd_echo.weaponanim = 2;
        fx.hud.server_weapon_anim = Some(ViewAnim {
            sequence: 2,
            body: 0,
        });
        let (fv_echo, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd_echo),
            Some(0),
            None,
            EmitResult::default(),
            Vec::new(),
            Vec3::ZERO,
            &inputs(2.50),
        );
        let vm_echo = fv_echo.viewmodel.expect("vm");
        assert_eq!(
            vm_echo.sequence, 3,
            "delayed server echo must not override cl_lw anim"
        );
        assert!((vm_echo.animtime - 2.40).abs() < 1e-4);

        // Rapid fire shoot1 -> shoot1 via local FiredEvent restarts cleanly.
        let make_shot = || {
            vec![FiredEvent {
                index: 1,
                name: Some("events/m3.sc".into()),
                flags: 0,
                args: cs_proto48::event::EventArgs::default(),
                velocity: Vec3::ZERO,
                fx: EventFx::Weapon(WeaponFireFx {
                    weapon: "m3",
                    entity: 1,
                    local: true,
                    view_anim: Some(ViewAnim {
                        sequence: 1,
                        body: 0,
                    }),
                    muzzle_flash: true,
                    shell: None,
                    sound: None,
                    bullets: None,
                }),
            }]
        };
        let (fv_s1, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd.clone()),
            Some(0),
            None,
            EmitResult::default(),
            make_shot(),
            Vec3::ZERO,
            &inputs(3.0),
        );
        assert_eq!(fv_s1.viewmodel.as_ref().unwrap().sequence, 1);
        assert!((fv_s1.viewmodel.as_ref().unwrap().animtime - 3.0).abs() < 1e-4);
        assert_eq!(
            builder.anim.map(|a| a.sequence),
            Some(1),
            "FiredEvent must start its own animation"
        );

        let (fv_s2, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd),
            Some(0),
            None,
            EmitResult::default(),
            make_shot(),
            Vec3::ZERO,
            &inputs(3.8),
        );
        assert_eq!(fv_s2.viewmodel.as_ref().unwrap().sequence, 1);
        assert!((fv_s2.viewmodel.as_ref().unwrap().animtime - 3.8).abs() < 1e-4);
    }

    /// client.dll `0x1004f420`: a dead body is an ordinary model that is turned as a whole, with
    /// the joints at zero. `cl_minmodels` chooses its model when it comes.
    #[test]
    fn a_dead_body_is_drawn_as_a_temporary_model() {
        use cs_clientcore::interp::EmitResult;

        let precache = PrecacheTables::default();
        let entities = BTreeMap::new();
        for (minmodels, vip, model) in [
            ("0", false, "models/player/urban/urban.mdl"),
            ("1", false, "models/player/gign/gign.mdl"),
            ("1", true, "models/player/vip/vip.mdl"),
        ] {
            let mut cvars = ClientCvars::default();
            cvars.set("cl_minmodels", minmodels);
            let mut builder = ViewBuilder::new();
            let mut fx = ClientEffects::default();
            let score = fx.hud.players.entry(3).or_default();
            score.attrib = if vip { 4 } else { 0 };
            let msg = cs_proto48::messages::SvcMessage::UserMsg {
                id: 122,
                name: "ClCorpse".into(),
                decoded: cs_proto48::usermsg::CsUserMsg::ClCorpse {
                    model: "urban".into(),
                    origin: [100 * 128, -50 * 128, 24 * 128],
                    angles: Vec3::new(-24.0, 90.0, 0.0),
                    time_diff: -200,
                    sequence: 101,
                    body: 2,
                    team: 2,
                    player_id: 3,
                },
            };
            let env = cs_clientcore::events::FxEnv::new(
                10.0,
                &precache,
                &entities,
                &cs_clientcore::tempents::NoWorld,
            );
            fx.handle(&msg, &env);
            fx.update(&env, 800.0);
            let (view, _) = builder.build_parts_with_is_demo(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                None,
                Some(0),
                None,
                EmitResult::default(),
                Vec::new(),
                Vec3::ZERO,
                &inputs(10.0),
                Some(&cvars),
                false,
            );
            let [body] = &view.scene.entities[..] else {
                panic!("one body")
            };
            assert_eq!(builder.models.get(body.model).unwrap().name, model);
            assert_eq!(body.origin, Vec3::new(100.0, -50.0, 24.0));
            assert_eq!(body.angles, Vec3::new(-24.0, 90.0, 0.0));
            assert_eq!((body.sequence, body.body, body.player), (101, 2, false));
            assert_eq!((body.controllers, body.blending), ([0; 4], [0; 2]));
            assert_eq!((body.rendermode, body.renderfx), (EntRenderMode::Normal, 0));
            assert!((view.scene.time - body.animtime - 2.0).abs() < 1e-3);
        }
    }

    /// `hw.dll` `0x101ad3a0`: the next picture's temp entities are looked for in what this one saw.
    #[test]
    fn the_view_tells_the_effects_what_it_saw() {
        let mut vb = ViewBuilder::new();
        let world = MapFxWorld::new(None, None, vb.fx_link());
        let model = ModelRef::Client("models/x.mdl");
        assert!(world.in_view(&model, Vec3::ZERO), "no picture yet");
        let bsp = slab_bsp(5000.0, 5100.0);
        let leaf = bsp.find_leaf(Vec3::ZERO);
        for seen in [true, false] {
            vb.set_map_bsp(Some(Arc::new(bsp.clone())));
            vb.pvs = Some((leaf, Rc::new(vec![seen; bsp.leafs.len()])));
            vb.remember_seen(Vec3::ZERO);
            assert_eq!(world.in_view(&model, Vec3::ZERO), seen);
        }
        vb.reset_map();
        assert!(world.in_view(&model, Vec3::ZERO), "a new map");
    }

    /// The warmed entry is the one the effects ask for, and it does not outlive its map.
    #[test]
    fn the_effects_do_not_read_a_sprite_that_was_warmed() {
        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert_ne!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref(),
                Ok("1"),
                "no game files"
            );
            return;
        };
        let vb = ViewBuilder::new();
        let path = "sprites/fexplo.spr";
        vb.fx_link.borrow_mut().names = BTreeMap::from([(3, path.to_string())]);
        let read = MapFxWorld::new(None, Some(vfs.clone()), Rc::default());
        let frames = read.frame_count(&ModelRef::Client(path));
        assert!(frames > 1);
        // Without files only a warmed entry can know them.
        let world = MapFxWorld::new(None, None, vb.fx_link());
        vb.warm_effect_sprites(&vfs, &[path]);
        assert_eq!(world.frame_count(&ModelRef::Precached(3)), frames);
        let world = MapFxWorld::new(None, None, vb.fx_link());
        assert_eq!(world.frame_count(&ModelRef::Precached(3)), 1);
    }

    #[test]
    fn the_effects_know_the_size_of_a_brush_model() {
        let mut bsp = slab_bsp(5000.0, 5100.0);
        let mut pool = bsp.models[0];
        (pool.mins, pool.maxs) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(65.0, 34.0, 103.0));
        bsp.models.push(pool);
        let link = Rc::<RefCell<FxLink>>::default();
        link.borrow_mut().names = [(1, "maps/x.bsp"), (2, "*1"), (3, "*9"), (4, "a.mdl")]
            .map(|(i, name)| (i, name.to_string()))
            .into();
        let map = Some(Arc::new(WorldCollision::from_bsp(&bsp)));
        let world = MapFxWorld::new(map, None, link);
        // The engine makes every brush model a unit larger to each side.
        let known = (Vec3::new(0.0, 1.0, 2.0), Vec3::new(66.0, 35.0, 104.0));
        assert_eq!(world.brush_bounds(&ModelRef::Precached(2)), Some(known));
        for other in [0, 1, 3, 4] {
            assert_eq!(world.brush_bounds(&ModelRef::Precached(other)), None);
        }
    }

    #[test]
    fn muzzle_flash_options_follow_the_engine_table() {
        for (options, sprite, scale) in [
            ("10", 1, 0.1),
            ("11", 2, 0.1),
            ("12", 3, 0.1),
            ("21", 2, 0.2),
            ("22", 3, 0.2),
            ("30", 1, 0.3),
            ("31", 2, 0.3),
            ("40", 1, 0.4),
            ("50", 1, 0.5),
            ("13", 1, 0.1),
            ("14", 2, 0.1),
            ("2", 3, 0.5),
            ("", 1, 0.5),
        ] {
            let (path, got) = parse_muzzleflash_options(options);
            assert_eq!(
                path,
                format!("sprites/muzzleflash{sprite}.spr"),
                "{options}"
            );
            assert!((got - scale).abs() < 1e-6, "{options}: {got}");
        }
    }

    /// Frames in which `hw.dll` `0x101f1120`, run in an emulator, played an event of frame 0 and
    /// one of frame 1 of a 20 frame, 30 fps sequence that started in the first frame:
    /// (client time, frame time, how far the clock was set back before the second frame).
    #[test]
    fn gun_events_play_in_the_frames_the_original_plays_them_in() {
        type Case = ((f64, f64, f64), &'static [usize], &'static [usize]);
        let cases: [Case; 11] = [
            ((100.0, 0.01, 0.0), &[0], &[4]),
            ((100.003, 0.01, 0.0), &[0], &[4]),
            ((100.004, 0.01, 0.0), &[0], &[4]),
            ((100.013, 0.01, 0.0), &[0, 1], &[4]),
            ((512.7, 0.005, 0.0), &[0, 1], &[7]),
            ((512.707, 0.005, 0.0), &[0], &[7]),
            ((33.35, 0.0166, 0.0), &[0], &[3]),
            ((33.35, 0.0166, 0.0075), &[0, 1], &[3]),
            ((100.003, 0.01, 0.0075), &[0, 1], &[5]),
            ((100.003, 0.004, 0.0039), &[0, 1], &[]),
            ((100.003, 0.004, 0.0045), &[0, 1, 2], &[]),
        ];
        for ((start, frametime, back), first, second) in cases {
            let mut builder = ViewBuilder::new();
            let event = |frame: i32| MdlSeqEvent {
                frame,
                event: 5004,
                ev_type: 0,
                options: format!("weapons/{frame}.wav"),
            };
            builder.vm_seq_cache.insert(
                "models/v_flash_test.mdl".to_string(),
                vec![CachedSeqMeta {
                    fps: 30.0,
                    num_frames: 20,
                    num_blends: 1,
                    looping: false,
                    linearmovement: Vec3::ZERO,
                    events: vec![event(0), event(1)],
                }],
            );
            let vm = ViewmodelView {
                path: "models/v_flash_test.mdl".to_string(),
                sequence: 0,
                body: 0,
                animtime: 7.0,
                right_hand: true,
            };
            let prev = Some(ViewAnimState {
                sequence: 0,
                body: 0,
                started: 7.0,
                generation: 0,
            });
            let mut client = start;
            let mut played = [Vec::new(), Vec::new()];
            for frame in 0..8usize {
                if frame > 0 {
                    client += frametime - if frame == 1 { back } else { 0.0 };
                }
                let mut sounds = Vec::new();
                builder.sample_viewmodel_events_into(
                    &vm,
                    prev,
                    GunClock {
                        local: 7.0 + (frame as f64 * frametime) as f32,
                        client,
                        frametime,
                        moved: true,
                        now: client,
                    },
                    &RefdefView::default(),
                    &mut sounds,
                );
                for (n, list) in played.iter_mut().enumerate() {
                    if sounds.contains(&format!("weapons/{n}.wav")) {
                        list.push(frame);
                    }
                }
            }
            assert_eq!(played[0], first, "{start} {frametime} {back}");
            assert_eq!(played[1], second, "{start} {frametime} {back}");
        }
    }

    #[test]
    fn a_muzzle_light_follows_the_last_shell_that_is_drawn() {
        let mut vb = ViewBuilder::new();
        vb.models = ModelRegistry::from_precache(&["maps/a.bsp", "models/pshell.mdl"]);
        let model = vb.models.resolve(1).unwrap();
        let view = RefdefView::default();
        let inputs = ViewInputs::default();
        let muzzle = Vec3::new(30.0, -6.0, -5.0);
        let shell =
            |x: f32, y: f32, z: f32| RenderEntity::new(FIRST_TEMPENT, model, Vec3::new(x, y, z));
        let (fresh, flying) = (shell(13.0, -4.7, -3.8), shell(30.0, 40.0, -14.0));
        // On the floor just in front of the player, below the picture.
        let floor = shell(30.0, 20.0, -53.0);
        // Oldest first, like the pool. Expected: where the light is afterwards.
        for (shells, at) in [
            (vec![], muzzle),
            (vec![floor.clone()], muzzle),
            (vec![fresh.clone()], fresh.origin),
            (vec![floor, fresh.clone()], fresh.origin),
            (vec![flying.clone(), fresh.clone()], flying.origin),
        ] {
            vb.dlights.clear();
            let light = |key: u16| DynamicLight {
                key,
                entity_light: true,
                origin: muzzle,
                radius: 16.0,
                color: [255, 192, 64],
                die: 1.05,
                decay: 320.0,
            };
            vb.dlights.add_light(light(0));
            vb.dlights.add_light(light(7));
            vb.move_lights_to_tempents(&shells, &view, 90.0, &inputs, false, 1.0);
            let of = |key: u16| vb.dlights.elights.iter().find(|l| l.key == key).unwrap();
            assert_eq!(of(0).origin, at);
            assert_eq!(of(7).origin, muzzle, "a light of another entity stays");
            // The move is for good: the light stays there when the shells are gone.
            vb.move_lights_to_tempents(&[], &view, 90.0, &inputs, false, 1.01);
            let still = vb.dlights.elights.iter().find(|l| l.key == 0).unwrap();
            assert_eq!(still.origin, at);
        }
        // See-through shells are drawn after the solid ones, the nearest last.
        let mut fading = flying;
        fading.rendermode = EntRenderMode::TransTexture;
        vb.move_lights_to_tempents(&[fresh, fading.clone()], &view, 90.0, &inputs, false, 1.0);
        let moved = vb.dlights.elights.iter().find(|l| l.key == 0).unwrap();
        assert_eq!(moved.origin, fading.origin);
        // Alone on the server a shell below the picture is drawn as well, one behind the eye not.
        vb.move_lights_to_tempents(&[shell(-17.0, 0.0, 0.0)], &view, 90.0, &inputs, true, 1.0);
        let still = vb.dlights.elights.iter().find(|l| l.key == 0).unwrap();
        assert_eq!(still.origin, fading.origin);
        let floor = shell(30.0, 20.0, -53.0);
        vb.move_lights_to_tempents(
            std::slice::from_ref(&floor),
            &view,
            90.0,
            &inputs,
            true,
            1.0,
        );
        let moved = vb.dlights.elights.iter().find(|l| l.key == 0).unwrap();
        assert_eq!(moved.origin, floor.origin);
    }

    /// Ten USP shots of a standing player at 100 frames a second, with the shells of the pool.
    /// The recordings of the original show the gun lit by every shot when they come 2.5 s apart,
    /// which is longer than a shell lives, and by the first one only when they come 0.7 s apart.
    #[test]
    fn an_older_shell_in_the_picture_keeps_the_gun_dark() {
        use cs_clientcore::events::ShellEject;
        use cs_clientcore::sound::SoundQueue;
        use cs_clientcore::tempents::{
            FxRandom, FxTrace, FxWorld, TempEntClock, TempEnts, te_bounce,
        };
        // The eye of a standing player is 53 units over the floor.
        struct Floor;
        impl FxWorld for Floor {
            fn trace_line(&self, from: Vec3, to: Vec3) -> Option<FxTrace> {
                (from.z > -53.0 && to.z <= -53.0).then(|| {
                    let fraction = (from.z + 53.0) / (from.z - to.z);
                    FxTrace {
                        fraction,
                        end: from.lerp(to, fraction),
                        normal: Vec3::Z,
                    }
                })
            }
        }
        // How strongly the light falls on the gun one frame after each shot.
        let shots = |seed: u64, gap: u64| -> Vec<f32> {
            let mut vb = ViewBuilder::new();
            vb.models = ModelRegistry::from_precache(&["maps/a.bsp", "models/pshell.mdl"]);
            let model = vb.models.resolve(1).unwrap();
            let (mut rng, mut sounds) = (FxRandom::new(seed), SoundQueue::default());
            let (view, mut pool) = (RefdefView::default(), TempEnts::default());
            let inputs = ViewInputs {
                aspect: 1.6,
                ..ViewInputs::default()
            };
            let mut lit = Vec::new();
            for frame in 0..gap * 9 + 2 {
                let now = 1.0 + frame as f64 * 0.01;
                pool.update(
                    TempEntClock {
                        time: now,
                        frametime: 0.01,
                        gravity: 800.0,
                    },
                    &Floor,
                    &mut rng,
                    &mut sounds,
                );
                vb.dlights.fade(0.01);
                vb.dlights.begin(now);
                if frame % gap == 0 {
                    let shell = ShellEject {
                        origin: Vec3::ZERO,
                        velocity: Vec3::new(
                            rng.float(25.0, 150.0) * 0.5,
                            rng.float(50.0, 90.0) * 0.5,
                            rng.float(75.0, 175.0) * 0.5 + 45.0,
                        ),
                        yaw: 0.0,
                        spin: 1.0,
                        attachment: Some(1),
                        model: "models/pshell.mdl",
                        kind: te_bounce::SHELL,
                    };
                    let port = Vec3::new(12.9, -4.7, -3.8);
                    pool.spawn_shell(&shell, port, &Floor, &mut rng, now);
                    vb.add_muzzle_elight(Vec3::new(30.0, -6.0, -5.0), now);
                    continue;
                }
                let drawn: Vec<RenderEntity> = pool
                    .active()
                    .iter()
                    .map(|t| RenderEntity::new(FIRST_TEMPENT, model, t.origin))
                    .collect();
                vb.move_lights_to_tempents(&drawn, &view, 90.0, &inputs, false, now);
                if frame % gap == 1 {
                    let l = vb.dlights.elights.last().unwrap();
                    lit.push((l.radius * l.radius / l.origin.length_squared()).min(1.0));
                }
            }
            lit
        };
        let (mut dark, mut all) = (0, 0);
        for seed in 1..=50 {
            let slow = shots(seed, 250);
            assert_eq!(slow.len(), 10);
            assert!(slow.iter().all(|&s| s > 0.5), "{slow:?}");
            let fast = shots(seed, 70);
            assert!(fast[0] > 0.5, "{fast:?}");
            dark += fast[1..].iter().filter(|&&s| s < 0.1).count();
            all += fast.len() - 1;
        }
        println!("{dark} of {all} later shots leave the gun dark");
        assert!(dark * 10 >= all * 9, "{dark} of {all}");
    }

    #[test]
    fn studio_events_fire_once_per_time_step_and_through_the_first_update() {
        // 40 fps sequence, 10 ms frames: the event at frame 2 is due in exactly one of them.
        let step = 0.4f64;
        let hits = (0..40)
            .filter(|i| studio_event_due(2, (f64::from(*i) * step) as f32, step, false))
            .count();
        assert_eq!(hits, 1);
        // An event at frame 0 is due while the frame has not moved, and once more after that.
        assert!(studio_event_due(0, 0.0, step, false));
        assert!(studio_event_due(0, 0.3, step, false));
        assert!(!studio_event_due(0, 0.5, step, false));
        // The update that started the sequence keeps it due.
        assert!(studio_event_due(0, 5.0, step, true));
        assert!(!studio_event_due(6, 5.0, step, true));
    }

    #[test]
    fn muzzle_flashes_spawn_from_the_gun_and_the_player_sequence_for_one_hundredth_second() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};

        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        for (idx, name) in [
            (2u16, "models/player/urban/urban.mdl"),
            (3, "models/p_ak47.mdl"),
            (10, "models/v_m4a1.mdl"),
        ] {
            precache.models.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }
        let sequences = |with: &[(usize, i32, &str)]| -> Vec<CachedSeqMeta> {
            (0..=10)
                .map(|s| CachedSeqMeta {
                    fps: 30.0,
                    num_frames: 20,
                    num_blends: 1,
                    looping: false,
                    linearmovement: Vec3::ZERO,
                    events: with
                        .iter()
                        .filter(|w| w.0 == s)
                        .map(|w| MdlSeqEvent {
                            frame: 0,
                            event: w.1,
                            ev_type: 0,
                            options: w.2.to_string(),
                        })
                        .collect(),
                })
                .collect()
        };
        builder.vm_seq_cache.insert(
            "models/v_m4a1.mdl".to_string(),
            sequences(&[(1, 5001, "11"), (8, 5021, "22")]),
        );
        builder.vm_seq_cache.insert(
            "models/player/urban/urban.mdl".to_string(),
            sequences(&[(10, 5001, "40")]),
        );

        let mut fx = ClientEffects::default();
        let cd = GoldSrcClientData {
            health: 100.0,
            weapons: WEAPON_SUIT_BIT,
            fov: 90.0,
            viewmodel: 10,
            weaponanim: 1, // silenced shoot1
            ..Default::default()
        };
        // (sprite path, scale) of every flash of a frame.
        let flashes = |builder: &ViewBuilder, view: &FrameView| -> Vec<(String, f32)> {
            view.scene
                .entities
                .iter()
                .filter(|e| e.rendermode == EntRenderMode::TransAdd)
                .filter_map(|e| Some((builder.models.get(e.model)?.name.clone(), e.scale)))
                .filter(|f| f.0.contains("muzzleflash"))
                .collect()
        };
        let mut build =
            |builder: &mut ViewBuilder, inp: &ViewInputs, entities: Vec<VisibleEntity>| {
                builder
                    .build_parts(
                        &precache,
                        &mut fx,
                        &BTreeMap::new(),
                        Some(cd.clone()),
                        Some(0),
                        None,
                        EmitResult {
                            entities,
                            ..Default::default()
                        },
                        Vec::new(),
                        Vec3::ZERO,
                        inp,
                    )
                    .0
            };

        // 1. Silenced M4A1 (sequence 1): the small flash shows, and the gun is lit all the same.
        let view = build(&mut builder, &inputs(1.0), Vec::new());
        assert_eq!(
            flashes(&builder, &view),
            [("sprites/muzzleflash2.spr".to_string(), 0.1)]
        );
        assert_eq!(view.elights.len(), 1);
        // The world pass, which runs on the server's clock (hours, on an old server), keeps it.
        assert!(view.elights[0].die > 1e6);

        // 2. Unsilenced M4A1 (sequence 8) and another player whose `ref_shoot_ak47` just began.
        let shooter = VisibleEntity {
            number: 2,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::new(200.0, 0.0, 0.0),
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 10,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: true,
            latched: Default::default(),
            state: GoldSrcEntityState {
                effects: ef::MUZZLEFLASH,
                weaponmodel: 3,
                animtime: 2.0,
                framerate: 1.0,
                ..Default::default()
            },
        };
        let mut inp = inputs(2.0);
        inp.predicted_view_anims = vec![(8, 0)];
        let view = build(&mut builder, &inp, vec![shooter.clone()]);
        let mut got = flashes(&builder, &view);
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            got,
            [
                ("sprites/muzzleflash1.spr".to_string(), 0.4),
                ("sprites/muzzleflash3.spr".to_string(), 0.2),
            ]
        );
        // One model light each, none on the world.
        assert_eq!(view.elights.len(), 2);
        assert!(view.elights.iter().all(|l| l.radius == 16.0));

        // 3. 8 ms later the sprites still stand, 16 ms later they are gone.
        let mut still = shooter;
        still.state.effects = 0;
        still.state.animtime = 1.0;
        for (time, count) in [(2.008, 2), (2.016, 0)] {
            let mut inp = inputs(time);
            inp.frametime = 0.0079;
            let view = build(&mut builder, &inp, vec![still.clone()]);
            assert_eq!(flashes(&builder, &view).len(), count, "at {time}");
        }

        // 4. The server's flash bit on the own player lights the gun once more in every frame it
        // is there; each light shrinks by 320 units a second.
        let mut own = still;
        own.number = 1;
        own.local_player = true;
        for (time, bit, radii) in [
            (2.10, true, &[16.0][..]),
            (2.11, true, &[12.8, 16.0]),
            (2.12, false, &[9.6, 12.8]),
            (2.13, false, &[6.4, 9.6]),
            (2.17, false, &[]),
        ] {
            own.state.effects = if bit { ef::MUZZLEFLASH } else { 0 };
            let mut inp = inputs(time);
            inp.frametime = 0.01;
            let view = build(&mut builder, &inp, vec![own.clone()]);
            let got: Vec<f32> = view.elights.iter().map(|l| l.radius).collect();
            assert_eq!(got.len(), radii.len(), "at {time}: {got:?}");
            for (g, r) in got.iter().zip(radii) {
                assert!((g - r).abs() < 1e-4, "at {time}: {got:?}");
            }
        }

        // 5. The gun makes its light before the picture is drawn: a shell that is already there
        // takes it along in the picture of the shot itself.
        let shell = cs_clientcore::events::ShellEject {
            origin: Vec3::ZERO,
            velocity: Vec3::ZERO,
            yaw: 0.0,
            spin: 0.0,
            attachment: Some(1),
            model: "models/pshell.mdl",
            kind: cs_clientcore::tempents::te_bounce::SHELL,
        };
        let mut rng = cs_clientcore::tempents::FxRandom::new(1);
        let place = Vec3::new(60.0, 5.0, 0.0);
        let world = cs_clientcore::tempents::NoWorld;
        fx.tempents
            .spawn_shell(&shell, place, &world, &mut rng, 2.99);
        // Its model is there from the second picture on.
        let mut view = FrameView::default();
        for (time, shot) in [(3.0, false), (3.01, true)] {
            let clock = cs_clientcore::tempents::TempEntClock {
                time,
                frametime: 0.0,
                gravity: 800.0,
            };
            let mut sounds = cs_clientcore::sound::SoundQueue::default();
            fx.tempents.update(clock, &world, &mut rng, &mut sounds);
            let mut inp = inputs(time);
            inp.frametime = 0.01;
            if shot {
                inp.predicted_view_anims = vec![(8, 0)];
            }
            let none = (EmitResult::default(), Vec::new());
            view = builder
                .build_parts(
                    &precache,
                    &mut fx,
                    &BTreeMap::new(),
                    Some(cd.clone()),
                    Some(0),
                    None,
                    none.0,
                    none.1,
                    Vec3::ZERO,
                    &inp,
                )
                .0;
        }
        assert_eq!(view.elights.len(), 1);
        assert!(
            view.elights[0].origin.distance(place) < 1.0,
            "{:?}",
            view.elights[0].origin
        );
    }

    /// With the installed models: a player firing an AK-47 shows `muzzleflash1.spr` at 0.4 (the
    /// `"40"` event of the player's shooting sequence) at the weapon model's muzzle, and a pistol
    /// shot is the small one.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn installed_player_models_flash_from_their_shooting_sequences() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_proto48::delta::GoldSrcEntityState;

        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            eprintln!("SKIPPED: no game directory (set CS16_GAMEDIR)");
            return;
        };
        let player = "models/player/leet/leet.mdl";
        let Ok(model) = StudioModel::load(&vfs, player) else {
            eprintln!("SKIPPED: no {player}");
            return;
        };
        for (label, weapon, scale) in [
            ("ref_shoot_ak47", "models/p_ak47.mdl", 0.4),
            ("ref_shoot_onehanded", "models/p_usp.mdl", 0.1),
        ] {
            let sequence = model
                .sequences
                .iter()
                .position(|s| s.label == label)
                .unwrap_or_else(|| panic!("no {label}")) as u16;
            let mut builder = ViewBuilder::new();
            builder.set_world_context(None, Vfs::discover(None, Default::default()).ok());
            let mut precache = PrecacheTables::default();
            for (idx, name) in [(2u16, player), (3, weapon)] {
                precache.models.insert(
                    idx,
                    PrecacheEntry {
                        name: name.to_string(),
                        download_size: 0,
                        flags: 0,
                    },
                );
            }
            let origin = Vec3::new(500.0, -300.0, 100.0);
            let shooter = VisibleEntity {
                number: 2,
                kind: EntityKind::Player,
                model: CoreModelKind::Studio,
                modelindex: 2,
                origin,
                angles: Vec3::ZERO,
                frame: 0.0,
                sequence,
                rendermode: 0,
                renderamt: 255,
                renderfx: 0,
                rendercolor: [255, 255, 255],
                local_player: false,
                studio_lerp: true,
                latched: Default::default(),
                state: GoldSrcEntityState {
                    weaponmodel: 3,
                    animtime: 2.0,
                    framerate: 1.0,
                    ..Default::default()
                },
            };
            let (view, _) = builder.build_parts(
                &precache,
                &mut ClientEffects::default(),
                &BTreeMap::new(),
                None,
                Some(0),
                None,
                EmitResult {
                    entities: vec![shooter],
                    ..Default::default()
                },
                Vec::new(),
                Vec3::ZERO,
                &inputs(2.004),
            );
            let flashes: Vec<_> = view
                .scene
                .entities
                .iter()
                .filter(|e| e.rendermode == EntRenderMode::TransAdd)
                .collect();
            assert_eq!(flashes.len(), 1, "{label}");
            let flash = flashes[0];
            assert_eq!(
                builder.models.get(flash.model).map(|m| m.name.as_str()),
                Some("sprites/muzzleflash1.spr")
            );
            assert!((flash.scale - scale).abs() < 1e-6, "{label}");
            let from_player = flash.origin - origin;
            assert!(
                from_player.x > 15.0 && from_player.length() < 80.0,
                "{label}: the flash belongs at the muzzle, got {from_player:?}"
            );
        }
    }

    #[test]
    fn setview_switches_camera_to_trigger_camera_and_hides_viewmodel() {
        use cs_clientcore::PrecacheEntry;
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};

        let mut builder = ViewBuilder::new();
        let mut precache = PrecacheTables::default();
        precache.models.insert(
            2,
            PrecacheEntry {
                name: "models/player.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        precache.models.insert(
            10,
            PrecacheEntry {
                name: "models/v_ak47.mdl".into(),
                download_size: 0,
                flags: 0,
            },
        );
        let mut fx = ClientEffects::default();
        let cd = GoldSrcClientData {
            health: 100.0,
            weapons: WEAPON_SUIT_BIT,
            origin: Vec3::new(0.0, 0.0, 0.0),
            view_ofs: Vec3::new(0.0, 0.0, 17.0),
            fov: 90.0,
            viewmodel: 10,
            weaponanim: 0,
            ..Default::default()
        };
        let camera_ent = VisibleEntity {
            number: 42,
            kind: EntityKind::Normal,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::new(500.0, -300.0, 180.0),
            angles: Vec3::new(25.0, 135.0, 0.0),
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState::default(),
        };

        // Normal 1st-person view: viewmodel visible, eye at player origin + view_ofs.
        let (fv_normal, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd.clone()),
            Some(0),
            None,
            EmitResult {
                entities: vec![camera_ent.clone()],
                ..Default::default()
            },
            Vec::new(),
            Vec3::new(0.0, 10.0, 0.0),
            &inputs(1.0),
        );
        assert!(fv_normal.viewmodel.is_some());
        assert!(fv_normal.view_angles_override.is_none());

        // SetView(42) -> switches eye & angles to trigger_camera entity and hides viewmodel!
        let mut inp_cam = inputs(1.05);
        inp_cam.view_entity = Some(42);
        let (fv_cam, _) = builder.build_parts(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            Some(cd),
            Some(0),
            None,
            EmitResult {
                entities: vec![camera_ent],
                ..Default::default()
            },
            Vec::new(),
            Vec3::new(0.0, 10.0, 0.0),
            &inp_cam,
        );
        assert_eq!(fv_cam.eye, Vec3::new(500.0, -300.0, 180.0));
        assert_eq!(
            fv_cam.view_angles_override,
            Some(Vec3::new(25.0, 135.0, 0.0))
        );
        assert!(
            fv_cam.viewmodel.is_none(),
            "first-person viewmodel must be hidden during SetView camera"
        );
        assert!(
            fv_cam.scene.entities.iter().all(|e| e.index != 42),
            "camera entity itself must not render inside the lens"
        );
    }

    /// A view entity above the highest player number is a camera and hides the gun, in a recording
    /// too; with another player's number (`attach_view`) the picture stays the own one, the own
    /// body is drawn and that player is not.
    #[test]
    fn only_a_view_entity_above_the_players_is_a_camera() {
        let own = Vec3::new(0.0, 10.0, 0.0);
        let at = Vec3::new(500.0, -300.0, 180.0);
        let picture = |view_entity: Option<u16>, demo: bool| {
            let mut precache = PrecacheTables::default();
            for (index, name) in [(1, "models/v_ak47.mdl"), (2, "models/player.mdl")] {
                let entry = cs_clientcore::PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                };
                precache.models.insert(index, entry);
            }
            let mut builder = ViewBuilder::new();
            builder.ensure_registry(&precache);
            if demo {
                builder.recorded_camera = Some(RecordedCamera::default());
            }
            let cd = cs_proto48::delta::GoldSrcClientData {
                health: 100.0,
                weapons: WEAPON_SUIT_BIT,
                viewmodel: 1,
                view_ofs: [0.0, 0.0, 17.0].into(),
                ..Default::default()
            };
            let mut view = inputs(1.0);
            view.view_entity = view_entity;
            let entities = vec![
                standing_player(1, Vec3::ZERO, own),
                standing_player(3, at, own),
                standing_player(42, at, own),
            ];
            let (fv, _) = builder.build_parts(
                &precache,
                &mut ClientEffects::default(),
                &BTreeMap::new(),
                Some(cd),
                Some(0),
                None,
                cs_clientcore::interp::EmitResult {
                    entities,
                    ..Default::default()
                },
                Vec::new(),
                own,
                &view,
            );
            let drawn: Vec<_> = fv.scene.entities.iter().map(|e| e.index).collect();
            (fv.viewmodel.is_some(), fv.eye == at, drawn)
        };
        assert_eq!(picture(None, false), (true, false, vec![3, 42]));
        assert_eq!(picture(Some(3), false), (true, false, vec![1, 42]));
        assert_eq!(picture(Some(42), false), (false, true, vec![1, 3]));
        assert!(picture(None, true).0 && picture(Some(3), true).0);
        assert!(!picture(Some(42), true).0);
    }

    #[test]
    fn gap_177_scene_inset_pose_exists_only_over_overview_main_modes_with_a_remote_target() {
        use cs_clientcore::interp::{EmitResult, VisibleEntity};
        use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};

        let target = VisibleEntity {
            number: 3,
            kind: EntityKind::Normal,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::new(500.0, 100.0, 0.0),
            angles: Vec3::new(10.0, 90.0, 0.0),
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState {
                solid: 3,
                ..GoldSrcEntityState::default()
            },
        };
        let frame = |main_mode: i32, observed: i32, pip: i32| {
            let cd = GoldSrcClientData {
                health: 100.0,
                weapons: WEAPON_SUIT_BIT,
                fov: 90.0,
                iuser1: main_mode,
                iuser2: observed,
                ..Default::default()
            };
            let mut inp = inputs(1.0);
            inp.spec_pip = pip;
            let mut cvars = ClientCvars::new();
            cvars.set("spec_autodirector_internal", "0");
            let mut builder = ViewBuilder::new();
            let (fv, _) = builder.build_parts_with_cvars(
                &PrecacheTables::default(),
                &mut ClientEffects::default(),
                &BTreeMap::new(),
                Some(cd),
                Some(0),
                None,
                EmitResult {
                    entities: vec![target.clone()],
                    ..Default::default()
                },
                Vec::new(),
                Vec3::ZERO,
                &inp,
                Some(&cvars),
            );
            fv.inset_pose
        };
        // Overview main + in-eye inset: the camera sits at the observed player's eye.
        let eye = frame(5, 3, 2).expect("in-eye inset camera");
        let nudge = Vec3::splat(1.0 / 32.0);
        assert_eq!(eye.eye, Vec3::new(500.0, 100.0, 17.0) + nudge);
        assert_eq!(eye.angles.y, 90.0);
        // Overview main + chase inset: 112 units behind the player's eye along the spectator view.
        let chase = frame(6, 3, 1).expect("chase inset camera");
        assert!(
            (chase.eye - Vec3::new(388.0, 100.0, 17.0)).length() < 1e-3,
            "{:?}",
            chase.eye
        );
        // No inset requested, the local player as target, a 3D main view or roaming: no scene.
        assert!(frame(5, 3, 0).is_none());
        // A map inset value over an overview main view is clamped to the chase inset (CheckSettings).
        assert_eq!(frame(5, 3, 3), Some(chase));
        assert_eq!(frame(5, 3, 4), Some(chase));
        assert!(frame(5, 1, 2).is_none(), "observing yourself has no inset");
        assert!(
            frame(2, 3, 2).is_none(),
            "a 3D main view only carries a map inset"
        );
        assert!(frame(5, 0, 2).is_none(), "roaming has no target");
    }

    /// No camera: only a model without boxes counts as in the picture.
    const NO_VIEWS: StudioViews = StudioViews {
        cameras: [None; 2],
        alone: false,
    };

    /// One frame of a dead player or spectator with `iuser1..3`, watching the entities given.
    fn observer_frame(
        builder: &mut ViewBuilder,
        entities: &[VisibleEntity],
        iuser: [i32; 3],
        director: bool,
        view_angles: Vec3,
    ) -> FrameView {
        let mut fx = ClientEffects::default();
        observer_frame_at(
            builder,
            &mut fx,
            1.0,
            entities,
            iuser,
            director,
            view_angles,
        )
    }

    fn observer_frame_at(
        builder: &mut ViewBuilder,
        fx: &mut ClientEffects,
        now: f64,
        entities: &[VisibleEntity],
        iuser: [i32; 3],
        director: bool,
        view_angles: Vec3,
    ) -> FrameView {
        observer_frame_pip(builder, fx, now, entities, iuser, director, view_angles, 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn observer_frame_pip(
        builder: &mut ViewBuilder,
        fx: &mut ClientEffects,
        now: f64,
        entities: &[VisibleEntity],
        iuser: [i32; 3],
        director: bool,
        view_angles: Vec3,
        pip: i32,
    ) -> FrameView {
        let cd = cs_proto48::delta::GoldSrcClientData {
            health: 100.0,
            weapons: WEAPON_SUIT_BIT,
            origin: Vec3::new(10.0, 20.0, 30.0),
            fov: 90.0,
            iuser1: iuser[0],
            iuser2: iuser[1],
            iuser3: iuser[2],
            ..Default::default()
        };
        let mut cvars = ClientCvars::new();
        cvars.set(
            "spec_autodirector_internal",
            if director { "1" } else { "0" },
        );
        let mut inp = inputs(now);
        inp.frametime = 0.01;
        inp.spec_pip = pip;
        let emitted = cs_clientcore::interp::EmitResult {
            entities: entities.to_vec(),
            ..Default::default()
        };
        builder
            .build_parts_with_cvars(
                &PrecacheTables::default(),
                fx,
                &BTreeMap::new(),
                Some(cd),
                Some(0),
                None,
                emitted,
                Vec::new(),
                view_angles,
                &inp,
                Some(&cvars),
            )
            .0
    }

    fn standing_player(number: u16, origin: Vec3, angles: Vec3) -> VisibleEntity {
        VisibleEntity {
            number,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin,
            angles,
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: number == 1,
            studio_lerp: false,
            latched: Default::default(),
            state: cs_proto48::delta::GoldSrcEntityState {
                solid: 3,
                angles,
                movetype: movetype::WALK,
                ..Default::default()
            },
        }
    }

    /// A player at the origin of the map who looks along +X, and player 2 in front of them.
    struct Lookout {
        builder: ViewBuilder,
        precache: PrecacheTables,
        fx: ClientEffects,
        now: f64,
        inputs: ViewInputs,
        cd: cs_proto48::delta::GoldSrcClientData,
        yaw: f32,
        entities: Vec<VisibleEntity>,
        own_effects: u32,
        step: f64,
    }

    impl Lookout {
        /// The world is a wall 5000 units away. Its brush model `*1` is one 300 to 400 away.
        fn new() -> Self {
            Self::before(5000.0)
        }

        /// The world is a wall `near` away.
        fn before(near: f32) -> Self {
            let mut bsp = slabs_bsp(&[(300.0, 400.0), (near.max(500.0), 5100.0)]);
            let mut wall = bsp.models[0];
            (wall.mins, wall.maxs) = (
                Vec3::new(300.0, -500.0, -500.0),
                Vec3::new(400.0, 500.0, 500.0),
            );
            if near > 400.0 {
                bsp.models[0].head_nodes[0] = 2;
            }
            bsp.models.push(wall);
            let mut precache = PrecacheTables::default();
            for (index, name) in [
                (1, "maps/slab.bsp"),
                (2, "models/player/urban/urban.mdl"),
                (3, "*1"),
            ] {
                let entry = cs_clientcore::PrecacheEntry {
                    name: name.into(),
                    download_size: 0,
                    flags: 0,
                };
                precache.models.insert(index, entry);
            }
            precache.add(&[cs_proto48::messages::ResourceEntry {
                res_type: cs_clientcore::res_type::EVENTSCRIPT,
                filename: "events/createsmoke.sc".into(),
                index: 1,
                download_size: 0,
                flags: 0,
                md5: None,
                reserved: None,
            }]);
            let mut builder = ViewBuilder::new();
            builder.set_world_context(Some(Arc::new(WorldCollision::from_bsp(&bsp))), None);
            let mut out = Self {
                builder,
                precache,
                fx: ClientEffects::default(),
                now: 1.0,
                inputs: ViewInputs {
                    player_sight: true,
                    aspect: 16.0 / 9.0,
                    ..inputs(1.0)
                },
                cd: cs_proto48::delta::GoldSrcClientData {
                    health: 100.0,
                    weapons: WEAPON_SUIT_BIT,
                    fov: 90.0,
                    ..Default::default()
                },
                yaw: 0.0,
                entities: vec![standing_player(2, Vec3::new(800.0, 0.0, 0.0), Vec3::ZERO)],
                own_effects: 0,
                step: 0.02,
            };
            // The first frame loads.
            out.sees();
            out
        }

        fn wall(rendermode: u8, renderamt: u8) -> VisibleEntity {
            let mut wall = standing_player(60, Vec3::ZERO, Vec3::ZERO);
            wall.kind = EntityKind::Normal;
            wall.model = CoreModelKind::Brush;
            wall.modelindex = 3;
            wall.rendermode = rendermode;
            wall.renderamt = renderamt;
            wall.state.solid = 4;
            wall.state.rendermode = rendermode;
            wall.state.renderamt = renderamt;
            wall
        }

        fn frame(&mut self) -> FrameView {
            self.now += self.step;
            self.inputs.now = self.now;
            self.inputs.frametime = self.step;
            let emitted = cs_clientcore::interp::EmitResult {
                entities: self.entities.clone(),
                own_effects: self.own_effects,
                ..Default::default()
            };
            let (view, _) = self.builder.build_parts_with_cvars(
                &self.precache,
                &mut self.fx,
                &BTreeMap::new(),
                Some(self.cd.clone()),
                Some(0),
                None,
                emitted,
                Vec::new(),
                Vec3::new(0.0, self.yaw, 0.0),
                &self.inputs,
                Some(&ClientCvars::new()),
            );
            view
        }

        /// Whether player 2 is to be seen. The client has their entity in any case.
        fn sees(&mut self) -> bool {
            let view = self.frame();
            let pose = view.player_poses.iter().find(|p| p.number == 2);
            pose.expect("the client knows where they are").seen
        }
    }

    /// Sequence 1 of a model fires in its first frame.
    fn one_that_fires() -> Vec<CachedSeqMeta> {
        let shot = MdlSeqEvent {
            frame: 0,
            event: 5001,
            ev_type: 0,
            options: "11".into(),
        };
        [vec![], vec![shot]]
            .map(|events| CachedSeqMeta {
                fps: 30.0,
                num_frames: 20,
                num_blends: 1,
                looping: false,
                linearmovement: Vec3::ZERO,
                events,
            })
            .into()
    }

    /// Flashlights that are lit.
    fn beams(view: &FrameView) -> Vec<Glow> {
        let lit = |g: &&Glow| matches!(g.shape, GlowShape::Cone(..)) && g.power != Vec3::ZERO;
        view.glows.iter().filter(lit).copied().collect()
    }

    #[test]
    fn a_shot_gives_light_when_its_gun_is_not_drawn() {
        let shot = |gun: &str, fov: f32, drawn: bool, traced: bool| {
            let mut lookout = Lookout::new();
            let entry = cs_clientcore::PrecacheEntry {
                name: format!("models/v_{gun}.mdl"),
                download_size: 0,
                flags: 0,
            };
            let key = entry.name.clone();
            lookout.precache.models.insert(10, entry);
            lookout.builder.vm_seq_cache.insert(key, one_that_fires());
            lookout.inputs.draw_viewmodel = drawn;
            lookout.inputs.traced = traced;
            lookout.cd.viewmodel = 10;
            lookout.cd.fov = fov;
            assert!(lookout.frame().flashes.is_empty(), "{gun}: no shot yet");
            lookout.inputs.cl_lw = true;
            lookout.inputs.predicted_view_anims = vec![(1, 0)];
            let first = lookout.frame();
            lookout.inputs.predicted_view_anims.clear();
            let shown = first.viewmodel.is_some();
            let next = lookout.frame();
            let lights = [&first, &next].map(|v| v.flashes.first().map(|f| (f.at, f.strength)));
            for _ in 0..4 {
                assert!(lookout.frame().flashes.len() < 2);
            }
            assert!(lookout.frame().flashes.is_empty(), "{gun}: it stays");
            (shown, lights)
        };
        for gun in ["awp", "scout", "g3sg1", "sg550", "ak47"] {
            let (shown, lights) = shot(gun, 90.0, true, true);
            assert!(
                shown && lights.iter().all(Option::is_some),
                "{gun}: {lights:?}"
            );
            // Half a step before the eye and to the right.
            let (at, _) = lights[1].unwrap();
            assert!(at.x > 15.0 && at.y < -3.0, "{gun}: {at}");
            for (fov, drawn) in [(40.0, true), (10.0, true), (90.0, false), (40.0, false)] {
                if drawn && gun == "ak47" {
                    continue;
                }
                let got = shot(gun, fov, drawn, true);
                assert_eq!(got, (false, lights), "{gun}, fov {fov}, drawn {drawn}");
                assert_eq!(shot(gun, fov, drawn, false), (false, [None; 2]), "{gun}");
            }
        }
    }

    #[test]
    fn the_flashlight_of_the_watched_player_shines_from_the_eye() {
        for demo in [false, true] {
            let mut lookout = Lookout::new();
            lookout.entities[0].state.effects = ef::DIMLIGHT as _;
            lookout.entities[0].angles = Vec3::new(0.0, 90.0, 0.0);
            if demo {
                lookout.inputs.view_entity = Some(2);
            } else {
                (lookout.cd.iuser1, lookout.cd.iuser2) = (4, 2);
            }
            assert!(lookout.frame().glows.is_empty());
            lookout.inputs.traced = true;
            let view = lookout.frame();
            let beams = beams(&view);
            assert_eq!(beams.len(), 1, "demo {demo}");
            let GlowShape::Cone(way, _) = beams[0].shape else {
                unreachable!()
            };
            let (look, ..) = crate::render::scene::angle_vectors(view.refdef.angles);
            assert!(way.distance(look) < 1e-3, "{way} and {look}");
            assert!(beams[0].at.distance(view.refdef.eye) < 8.0);
            lookout.entities[0].state.effects = 0;
            assert!(lookout.frame().glows.is_empty());
        }
    }

    #[test]
    fn with_a_camera_only_the_player_holds_the_flashlight() {
        let mut lookout = Lookout::new();
        lookout.inputs.traced = true;
        lookout.own_effects = ef::DIMLIGHT as _;
        let mut own = standing_player(1, Vec3::ZERO, Vec3::ZERO);
        own.state.effects = ef::DIMLIGHT as _;
        let mut camera = standing_player(70, Vec3::new(100.0, 0.0, 400.0), Vec3::ZERO);
        camera.kind = EntityKind::Normal;
        lookout.entities = vec![own, camera];
        let beam = beams(&lookout.frame());
        assert_eq!(beam.len(), 1, "the own eye");
        lookout.inputs.view_entity = Some(70);
        let view = lookout.frame();
        assert!(view.refdef.eye.z > 300.0, "the eye is the camera");
        let beam = beams(&view);
        assert_eq!(beam.len(), 1, "{beam:?}");
        assert!(beam[0].at.length() < 40.0, "{}", beam[0].at);
    }

    #[test]
    fn a_light_of_the_server_is_over_when_the_clock_goes_back() {
        let mut lookout = Lookout::new();
        lookout.now = 50.0;
        lookout.inputs.traced = true;
        lookout.frame();
        let light = RenderEffect::Light(DynamicLight {
            key: 5,
            entity_light: true,
            origin: Vec3::X * 100.0,
            radius: 100.0,
            color: [255, 0, 0],
            die: 50.5,
            decay: 0.0,
        });
        lookout.builder.take_effect(light, 50.02);
        assert_eq!(lookout.frame().glows.len(), 1);
        // The clock is set back a little all the time.
        lookout.now -= 0.1;
        assert_eq!(lookout.frame().glows.len(), 1);
        lookout.now = 3.0;
        assert!(lookout.frame().glows.is_empty());
    }

    #[test]
    fn night_vision_is_as_bright_at_every_frame_rate() {
        let light = |fps: f64| {
            let mut lookout = Lookout::new();
            lookout.inputs.traced = true;
            lookout.fx.hud.night_vision = true;
            lookout.step = 1.0 / fps;
            let view = (0..80).map(|_| lookout.frame()).last().unwrap();
            assert_eq!(view.lights.counts[0], 0);
            assert_eq!(view.glows.len(), 1);
            view.glows[0].power
        };
        let (_, all) = {
            // What the original has at 100 pictures a second.
            let mut lookout = Lookout::new();
            lookout.fx.hud.night_vision = true;
            lookout.step = 0.01;
            let view = (0..80).map(|_| lookout.frame()).last().unwrap();
            let count = view.lights.counts[0] as usize;
            let of = |[.., r]: &[f32; 4]| (r / 512.0).powi(2) * (r * 0.5).powi(2) * 2.0;
            let sum: f32 = view.lights.dlight_pos_rad[..count].iter().map(of).sum();
            (count, sum * 20.0 / 255.0)
        };
        for fps in [30.0, 100.0, 144.0, 300.0] {
            let more = light(fps).y / all;
            assert!((0.85..1.18).contains(&more), "{fps}: {more}");
            assert_eq!(light(fps), light(100.0));
        }
    }

    #[test]
    fn nothing_is_gathered_for_traced_light_that_is_off() {
        let mut lookout = Lookout::new();
        let name = "models/player/urban/urban.mdl".to_string();
        let boxes = ModelBoxes {
            hull: (Vec3::splat(-16.0), Vec3::splat(16.0)),
            sequences: Vec::new(),
        };
        lookout.builder.model_boxes.insert(name.clone(), boxes);
        lookout.builder.vm_seq_cache.insert(name, one_that_fires());
        lookout.entities = (2..18)
            .map(|n| {
                let at = Vec3::new(-200.0, 40.0 * f32::from(n) - 400.0, 0.0);
                let mut shooter = standing_player(n, at, Vec3::ZERO);
                shooter.sequence = 1;
                shooter.state.effects = ef::DIMLIGHT as _;
                shooter.state.framerate = 1.0;
                shooter
            })
            .collect();
        lookout.own_effects = ef::DIMLIGHT as _;
        let bang = |lookout: &mut Lookout| {
            for e in &mut lookout.entities {
                e.state.animtime = lookout.now as f32 + 0.02;
            }
            let at = Vec3::X * 90.0;
            let sound = SoundStart::by_name("weapons/flashbang-1.wav", 0, 1, at, 1.0, 1.0, 100);
            lookout.builder.hear(&sound, lookout.now);
            let light = DynamicLight {
                key: 5,
                entity_light: true,
                origin: at,
                radius: 100.0,
                color: [255; 3],
                die: lookout.now + 0.2,
                decay: 0.0,
            };
            let effect = RenderEffect::Light(light);
            lookout.builder.take_effect(effect, lookout.now);
            lookout.builder.poses = 0;
        };
        for _ in 0..5 {
            bang(&mut lookout);
            let view = lookout.frame();
            let b = &lookout.builder;
            assert_eq!(b.poses, 0);
            // Not even memory was asked for.
            assert_eq!((view.glows.capacity(), view.flashes.capacity()), (0, 0));
            assert_eq!((b.flashlights.capacity(), b.bursts.capacity()), (0, 0));
            assert_eq!(
                (b.told_elights.capacity(), b.shot_lights.capacity()),
                (0, 0)
            );
        }
        lookout.inputs.traced = true;
        lookout.frame();
        bang(&mut lookout);
        let view = lookout.frame();
        assert!(lookout.builder.poses >= 16, "{}", lookout.builder.poses);
        assert!(view.glows.len() >= 18, "{}", view.glows.len());
        // And it is over with the picture in which it is turned off.
        lookout.inputs.traced = false;
        let view = lookout.frame();
        assert!(view.glows.is_empty() && view.flashes.is_empty());
    }

    #[test]
    fn who_is_behind_something_is_not_seen() {
        assert!(Lookout::new().sees(), "in the open");
        assert!(!Lookout::before(300.0).sees(), "behind a wall");

        // A wall of the map that is an entity, and glass.
        let mut lookout = Lookout::new();
        for (mode, amount, seen) in [
            (0, 0, false),
            (4, 255, false),
            (2, 60, true),
            (2, 200, false),
        ] {
            lookout.entities.truncate(1);
            lookout.entities.push(Lookout::wall(mode, amount));
            assert_eq!(lookout.sees(), seen, "mode {mode}, amount {amount}");
        }
        // It moves away, to where it is behind them.
        lookout.entities[1] = Lookout::wall(0, 0);
        lookout.entities[1].origin.x = 900.0;
        assert!(lookout.sees());

        // Another player before them, and one beside.
        let mut lookout = Lookout::new();
        let other = |y| standing_player(3, Vec3::new(400.0, y, 0.0), Vec3::ZERO);
        lookout.entities.push(other(0.0));
        assert!(!lookout.sees());
        lookout.entities[1] = other(80.0);
        assert!(lookout.sees());

        // A hostage or a truck, and a gun on the ground.
        let mut lookout = Lookout::new();
        for (solid, y, seen) in [
            (3, 0.0, false),
            (2, 0.0, false),
            (1, 0.0, true),
            (2, 80.0, true),
        ] {
            let mut thing = standing_player(70, Vec3::new(400.0, y, -36.0), Vec3::ZERO);
            thing.kind = EntityKind::Normal;
            thing.state.solid = solid;
            thing.state.mins = Vec3::new(-10.0, -10.0, 0.0);
            thing.state.maxs = Vec3::new(10.0, 10.0, 62.0);
            lookout.entities.truncate(1);
            lookout.entities.push(thing);
            assert_eq!(lookout.sees(), seen, "solid {solid} at {y}");
        }
    }

    #[test]
    fn who_is_not_in_the_picture_is_not_seen() {
        let mut lookout = Lookout::new();
        // Half the picture is 45 degrees wide, or 53 with the wide view.
        for (yaw, seen) in [
            (0.0, true),
            (180.0, false),
            (90.0, false),
            (57.0, false),
            (-57.0, false),
            (40.0, true),
        ] {
            lookout.yaw = yaw;
            assert_eq!(lookout.sees(), seen, "turned by {yaw}");
        }
        // Outside of the round picture of a scope.
        for (fov, yaw, seen) in [(40.0, 0.0, true), (40.0, 14.0, true), (40.0, 19.0, false)] {
            lookout.cd.fov = fov;
            lookout.yaw = yaw;
            assert_eq!(lookout.sees(), seen, "scoped, turned by {yaw}");
        }
    }

    #[test]
    fn who_is_not_drawn_is_not_seen() {
        let mut lookout = Lookout::new();
        lookout.entities[0].state.effects = EF_NODRAW;
        assert!(!lookout.sees());
        let mut lookout = Lookout::new();
        lookout.entities[0].rendermode = 2;
        lookout.entities[0].renderamt = 20;
        assert!(!lookout.sees(), "nearly invisible");
    }

    #[test]
    fn nobody_is_looked_for_from_a_place_that_is_not_the_players() {
        let look = |change: fn(&mut Lookout)| {
            let mut lookout = Lookout::new();
            change(&mut lookout);
            lookout.sees()
        };
        assert!(look(|_| {}));
        assert!(!look(|l| l.inputs.player_sight = false));
        assert!(!look(|l| l.inputs.third_person = true));
        assert!(!look(|l| l.fx.hud.intermission = true));
        // Dead, or a free camera.
        assert!(!look(|l| l.cd.health = 0.0));
        assert!(!look(|l| l.cd.iuser1 = 3));
        // Through the eyes of player 3, and over the shoulder.
        let watching = |l: &mut Lookout, mode| {
            let watched = standing_player(3, Vec3::new(100.0, 0.0, 0.0), Vec3::ZERO);
            l.entities.push(watched);
            (l.cd.iuser1, l.cd.iuser2) = (mode, 3);
        };
        let watched = |l: &mut Lookout| l.frame().watched.map(|w| (w.number, w.origin.x));
        let mut lookout = Lookout::new();
        assert_eq!(watched(&mut lookout), None);
        watching(&mut lookout, 4);
        assert!(lookout.sees());
        assert_eq!(watched(&mut lookout), Some((3, 100.0)));
        let mut lookout = Lookout::new();
        watching(&mut lookout, 1);
        assert!(!lookout.sees());
        assert_eq!(watched(&mut lookout), None);
    }

    #[test]
    fn who_is_behind_smoke_or_in_fog_is_not_seen() {
        let mut lookout = Lookout::new();
        let fog = |density| {
            Some(cs_clientcore::hud::FogState {
                color: [128; 3],
                density,
            })
        };
        lookout.fx.hud.fog = fog(0.0003);
        assert!(lookout.sees(), "a little fog");
        lookout.fx.hud.fog = fog(0.002);
        assert!(!lookout.sees(), "thick fog");

        // The sprites of the smoke are files of the game.
        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            eprintln!("SKIPPED: no game directory (set CS16_GAMEDIR)");
            return;
        };
        let mut lookout = Lookout::new();
        lookout.fx.set_smoke_cvars(120, 0);
        let link = lookout.builder.fx_link();
        let world = MapFxWorld::new(lookout.builder.collision.clone(), Some(vfs), link);
        let sees = |lookout: &mut Lookout| {
            let none = BTreeMap::new();
            let env =
                cs_clientcore::events::FxEnv::new(lookout.now, &lookout.precache, &none, &world);
            lookout.fx.update(&env, 800.0);
            lookout.sees()
        };
        for _ in 0..50 {
            assert!(sees(&mut lookout), "without smoke, at {}", lookout.now);
        }
        // The event of the server that makes the cloud on the screen.
        let args = cs_proto48::event::EventArgs {
            origin: Vec3::new(400.0, 0.0, 0.0),
            iparam2: 1,
            ..Default::default()
        };
        let flags = cs_clientcore::events::fev::SERVER;
        let events = &mut lookout.fx.events;
        events.queue(flags, 1, 0.0, lookout.now, args, Vec3::ZERO);
        let start = lookout.now;
        let mut hidden = Vec::new();
        while lookout.now < start + 40.0 {
            let seen = sees(&mut lookout);
            hidden.push((lookout.now - start, !seen));
        }
        let at = |from: f64, to: f64| {
            let part = hidden.iter().filter(move |(t, _)| (from..to).contains(t));
            part.map(|(_, hidden)| *hidden).collect::<Vec<_>>()
        };
        // The seconds of the smoke in which they are hidden the whole time.
        let whole = |second: u8| {
            let from = f64::from(second);
            at(from, from + 1.0).iter().all(|hidden| *hidden)
        };
        let whole: Vec<u8> = (0..40).filter(|s| whole(*s)).collect();
        assert!((2..15).all(|s| whole.contains(&s)), "{whole:?}");
        assert!(at(35.0, 40.0).iter().all(|hidden| !*hidden), "it is gone");
    }

    /// `client.dll` `0x1006c660`; the numbers come from its formulas, evaluated separately.
    #[test]
    fn chase_cameras_stand_where_retail_puts_them() {
        let origin = Vec3::new(256.0, 2180.0, 0.0);
        let watched = [standing_player(3, origin, Vec3::new(10.0, 30.0, 0.0))];
        let near = |a: Vec3, b: [f32; 3]| (a - Vec3::from(b)).length() < 2e-3;

        // Locked, without the director: along the player's yaw at once.
        let mut builder = ViewBuilder::new();
        let fv = observer_frame(&mut builder, &watched, [1, 3, 0], false, Vec3::ZERO);
        assert!(
            near(fv.refdef.eye, [160.478_72, 2_124.850_8, -2.448_596]),
            "{:?}",
            fv.refdef
        );
        assert_eq!(fv.refdef.angles, Vec3::new(-10.0, 30.0, 0.0));

        // Free: the spectator steers, with or without the director.
        for director in [false, true] {
            let steer = Vec3::new(0.0, 90.0, 0.0);
            let fv = observer_frame(&mut builder, &watched, [2, 3, 0], director, steer);
            assert!(
                near(fv.refdef.eye, [256.0, 2068.0, 17.0]),
                "{:?}",
                fv.refdef
            );
            assert_eq!(fv.refdef.angles, steer);
        }

        // Locked, with the director: it turns to 22.5 degrees beside the player.
        let watched = [standing_player(3, origin, Vec3::new(-5.0, 0.0, 0.0))];
        let mut builder = ViewBuilder::new();
        let mut fv = FrameView::default();
        for _ in 0..100 {
            fv = observer_frame(&mut builder, &watched, [1, 3, 0], true, Vec3::ZERO);
        }
        assert!(
            near(fv.refdef.angles, [3.763_063, -16.933_796, 0.0]),
            "{:?}",
            fv.refdef
        );
        assert!(
            near(fv.refdef.eye, [133.813_84, 2_217.201_7, 25.400_722]),
            "{:?}",
            fv.refdef
        );
    }

    /// `client.dll` `0x1006c510`: the camera stands 4 units off the surface that stopped its
    /// trace. Without one it stands at the end of the trace, 17 units over the player's origin.
    #[test]
    fn only_a_wall_pushes_the_chase_camera_off() {
        let mut builder = slab_builder(300.0, 400.0);
        let mut eye = |x: f32, yaw: f32, mode: i32| {
            let at = Vec3::new(x, 50.0, -91.97);
            let watched = [standing_player(3, at, Vec3::new(0.0, yaw, 0.0))];
            let steer = Vec3::new(0.0, yaw, 0.0);
            let fv = observer_frame(&mut builder, &watched, [mode, 3, 0], false, steer);
            fv.refdef.eye
        };
        // Locked and free.
        for mode in [1, 2] {
            close(eye(100.0, 0.0, mode), [-12.0, 50.0, -74.97]);
            // The wall behind the player at x = 300: the trace ends 1/32 of a unit before it.
            close(eye(250.0, 180.0, mode), [295.968_75, 50.0, -74.97]);
            // Inside the wall the trace ends where it starts and has no surface.
            close(eye(350.0, 0.0, mode), [350.0, 50.0, -74.97]);
        }
        // The auto director's camera is on the line through that point as well.
        let at = Vec3::new(100.0, 50.0, -91.97);
        let watched = [standing_player(3, at, Vec3::ZERO)];
        let mut builder = slab_builder(300.0, 400.0);
        let fv = observer_frame(&mut builder, &watched, [1, 3, 0], true, Vec3::ZERO);
        let (forward, _, _) = crate::render::scene::angle_vectors(fv.refdef.angles);
        let from = at + Vec3::Z * 17.0;
        let away = (from - fv.refdef.eye).dot(forward);
        close(from - forward * away, fv.refdef.eye.to_array());
    }

    /// The first step of a player's legs is the whole way from the map's origin (`client.dll`
    /// `0x1004b7c0`), and they stay so while the player stands: the turning rate is still 0.
    #[test]
    fn a_standing_player_keeps_the_legs_of_the_first_frame() {
        for (at, view, legs) in [
            ((252.0, 2169.0), 0.0, 83.372_94),
            ((829.0, 2198.0), 45.0, 69.335_48),
            // atan2 gives 66.63495; more than 120 degrees from the view the legs are turned round.
            ((950.0, 2199.0), 270.0, 246.634_95),
        ] {
            let mut gait = PlayerGaitState::default();
            for _ in 0..200 {
                let at = Vec3::new(at.0, at.1, 36.0);
                let body = Vec3::new(0.0, view, 0.0);
                let yaw = studio_process_gait(&mut gait, at, body, 1, 1.0, 0.01, None).0;
                let off = (yaw - legs).rem_euclid(360.0);
                assert!(off.min(360.0 - off) < 1e-3, "{yaw} is not {legs}");
            }
        }
    }

    /// The legs of a player number are forgotten with the map only (`hw.dll` `0x101a1ae0`).
    #[test]
    fn the_legs_are_forgotten_with_the_map_only() {
        let names = vec![
            String::new(),
            "maps/x.bsp".into(),
            "models/player.mdl".into(),
        ];
        let mut builder = ViewBuilder::new();
        builder.models = ModelRegistry::from_precache(&names);
        let legs = |builder: &mut ViewBuilder, y: f32| {
            let mut p = standing_player(3, Vec3::new(252.0, y, 0.0), Vec3::ZERO);
            p.modelindex = 2;
            p.state.gaitsequence = 1;
            let drawn = builder.render_entity(&p, 0.01, 1.0, 32, &NO_VIEWS, &mut Vec::new());
            drawn.expect("a player").angles.y
        };
        assert!((legs(&mut builder, 2169.0) - 83.372_94).abs() < 1e-3);
        // Frames without the player, a new player in the slot and a respawn leave it: the next
        // step is the way from the last place, 100 units along -y.
        let mut fx = ClientEffects::default();
        let empty_frame = |builder: &mut ViewBuilder, fx: &mut ClientEffects| {
            observer_frame_at(builder, fx, 1.0, &[], [3, 0, 0], false, Vec3::ZERO);
            builder.models = ModelRegistry::from_precache(&names);
        };
        empty_frame(&mut builder, &mut fx);
        assert!((legs(&mut builder, 2069.0) + 90.0).abs() < 1e-3);
        builder.reset_map();
        builder.models = ModelRegistry::from_precache(&names);
        assert!((legs(&mut builder, 2169.0) - 83.372_94).abs() < 1e-3);
        // A server that starts the same map again: no other map is loaded.
        fx.clear_effects();
        empty_frame(&mut builder, &mut fx);
        assert!((legs(&mut builder, 2198.0) - 83.459_6).abs() < 1e-3);
        empty_frame(&mut builder, &mut fx);
        assert!((legs(&mut builder, 2098.0) + 90.0).abs() < 1e-3);
    }

    /// `client.dll` `0x1006bdb0`: the roaming camera and the map views stand on the origin, without
    /// the view height and the 1/32 unit of the normal view.
    #[test]
    fn free_look_stands_exactly_on_the_origin() {
        let angles = Vec3::new(12.0, 34.0, 0.0);
        let mut builder = ViewBuilder::new();
        let fv = observer_frame(&mut builder, &[], [3, 0, 0], false, angles);
        assert_eq!(fv.refdef.eye, Vec3::new(10.0, 20.0, 30.0));
        assert_eq!(fv.refdef.angles, angles);
        assert_eq!(fv.map, MapFrame::default());
    }

    fn close(a: Vec3, b: [f32; 3]) {
        assert!((a - Vec3::from(b)).length() < 2e-3, "{a} is not {b:?}");
    }

    /// `client.dll` `0x1006d270` and `0x1006d120`, evaluated for the overview file of de_dust2.
    #[test]
    fn the_overview_modes_look_from_the_map_cameras() {
        let spec = cs_assets::vgui_scripts::OverviewSpec::parse(
            "global { ZOOM 1.50 ORIGIN -223 1097 -192 ROTATED 0 } layer { HEIGHT -192 }",
        );
        let mut builder = ViewBuilder::new();
        builder.map_camera = MapCamera::new(&spec);
        let own = Vec3::new(30.0, 90.0, 0.0);
        let watched = [standing_player(
            3,
            Vec3::new(100.0, 200.0, 90.0),
            Vec3::ZERO,
        )];
        let fv = observer_frame(&mut builder, &watched, [5, 3, 0], false, own);
        close(fv.refdef.eye, [-223.0, -92.901_13, 2_402.667_5]);
        close(fv.refdef.angles, [64.166_67, 90.0, 0.0]);
        // The spectator itself stays where the server has it.
        assert_eq!(fv.eye, Vec3::new(10.0, 20.0, 30.0));

        let fv = observer_frame(&mut builder, &watched, [6, 3, 0], false, Vec3::ZERO);
        close(fv.refdef.eye, [-861.418_45, 200.0, 1_236.652_6]);
        close(fv.refdef.angles, [51.25, 0.0, 0.0]);
        // The director looks down at 45 degrees along its own chase camera.
        let fv = observer_frame(&mut builder, &watched, [6, 3, 0], true, Vec3::ZERO);
        assert_eq!((fv.refdef.angles.x, fv.refdef.angles.z), (45.0, 0.0));
        let focus = Vec3::new(100.0, 200.0, 45.0);
        assert!(((fv.refdef.eye - focus).length() - 1536.0).abs() < 2e-3);
        // Nobody watched, or alive: no map.
        let fv = observer_frame(&mut builder, &watched, [0, 0, 0], false, own);
        assert_eq!(fv.map, MapFrame::default());
    }

    /// `V_RenderView` (`hw.dll` `0x102318a0`) in a demo: every picture is seen from the recorded
    /// camera, which also tells if the world is in it, and there is no second pass.
    #[test]
    fn a_demo_shows_the_map_from_the_recorded_camera() {
        let own = Vec3::new(0.0, 30.0, 0.0);
        let watched = [standing_player(3, Vec3::new(100.0, 200.0, 90.0), own)];
        let mut camera = RecordedCamera::default();
        camera.eye = Vec3::new(1.0, 2.0, 3.0);
        camera.angles = Vec3::new(20.0, 40.0, 0.0);
        let frame = |mode: i32, map_only: bool| {
            let mut builder = ViewBuilder::new();
            let mut recorded = camera;
            recorded.map_only = map_only;
            builder.recorded_camera = Some(recorded);
            let mut fx = ClientEffects::default();
            let iuser = [mode, 3, 0];
            observer_frame_pip(&mut builder, &mut fx, 1.0, &watched, iuser, false, own, 2)
        };
        let fv = frame(5, true);
        let map = fv.map.main.unwrap();
        assert_eq!((map.eye, map.angles), (camera.eye, camera.angles));
        assert_eq!(map.scale, crate::overview::height_scale(51.25));
        assert!(fv.map.no_world && fv.inset_pose.is_none());
        // The recorded camera switches one picture later than the client's own mode, both ways.
        let fv = frame(5, false);
        assert!(fv.map.main.is_some() && !fv.map.no_world);
        let fv = frame(4, true);
        assert!(fv.map.main.is_none() && fv.map.no_world);
        assert_eq!(
            (fv.refdef.eye, fv.refdef.angles),
            (camera.eye, camera.angles)
        );
    }

    /// `R_StudioCheckBBox` (`hw.dll` `0x101f1ab0`): the box of the header stays as it is, the box of
    /// the sequence turns with the model.
    #[test]
    fn the_box_of_a_model_holds_its_hull_and_its_turned_sequence() {
        let boxes = ModelBoxes {
            hull: (Vec3::splat(-16.0), Vec3::splat(16.0)),
            sequences: vec![(Vec3::new(-1.0, -2.0, -3.0), Vec3::new(50.0, 2.0, 40.0))],
        };
        let mut r = RenderEntity::new(1, ModelHandle(1), Vec3::new(100.0, 0.0, 0.0));
        let near = |a: (Vec3, Vec3), b: [[f32; 3]; 2]| {
            let off = (a.0 - Vec3::from(b[0])).abs() + (a.1 - Vec3::from(b[1])).abs();
            assert!(off.max_element() < 1e-3, "{a:?} {b:?}");
        };
        near(
            boxes.placed(&r),
            [[84.0, -16.0, -16.0], [150.0, 16.0, 40.0]],
        );
        r.angles.y = 90.0;
        near(
            boxes.placed(&r),
            [[84.0, -16.0, -16.0], [116.0, 50.0, 40.0]],
        );
        // A sequence the model does not have counts as the first.
        r.sequence = 9;
        near(
            boxes.placed(&r),
            [[84.0, -16.0, -16.0], [116.0, 50.0, 40.0]],
        );
    }

    #[test]
    fn a_model_is_judged_for_the_picture_and_for_the_inset() {
        let ahead = (Vec3::new(90.0, -10.0, -10.0), Vec3::new(110.0, 10.0, 10.0));
        let aside = (Vec3::new(10.0, 290.0, -10.0), Vec3::new(30.0, 310.0, 10.0));
        let behind = (Vec3::new(-50.0, -9.0, -9.0), Vec3::new(-30.0, 9.0, 9.0));
        let camera = |yaw| {
            let angles = Vec3::new(0.0, yaw, 0.0);
            Some(SidePlanes::new(Vec3::ZERO, angles, 90.0, 1.6, true))
        };
        let mut views = StudioViews {
            cameras: [camera(0.0), camera(180.0)],
            alone: false,
        };
        assert_eq!(views.see(ahead), [true, false]);
        assert_eq!(views.see(aside), [false, false]);
        assert_eq!(views.see(behind), [false, true]);
        // On a server for one player only what is behind the eye is left out.
        views.alone = true;
        assert_eq!(views.see(aside), [true, false]);
        // Without the world in it, nothing is.
        views.cameras = [None; 2];
        assert_eq!(views.see(ahead), [false, false]);
    }

    /// `latched.prevframe`: written by the bone set-up (`client.dll` `0x1004bf00`) of a drawn model
    /// that is not fading, and by `CL_ResetLatchedVars` (`hw.dll` `0x101f6100`).
    #[test]
    fn an_old_sequence_fades_from_the_last_drawn_frame() {
        let mut builder = ViewBuilder::new();
        let sequences = (0..8).map(|_| CachedSeqMeta {
            fps: 30.0,
            num_frames: 61,
            num_blends: 1,
            looping: false,
            linearmovement: Vec3::ZERO,
            events: Vec::new(),
        });
        let sequences: Vec<_> = sequences.collect();
        builder.vm_seq_cache.insert("m".into(), sequences);
        let mut e = standing_player(3, Vec3::ZERO, Vec3::ZERO);
        e.latched.prevsequence = 7;
        e.latched.sequencetime = 10.0;
        let mut draw = |e: &VisibleEntity, seen: bool, time: f32| {
            let mut r = RenderEntity::new(3, ModelHandle(1), Vec3::ZERO);
            r.animtime = 10.0;
            r.framerate = 1.0;
            r.seen = [seen, false];
            builder.fade_sequence(e, &mut r, Some("m"), time);
            (
                r.prev_sequence.map(|p| (p.0, p.1)),
                builder.drawn_frames[&3].frame,
            )
        };
        // Not fading: every drawn picture keeps its frame, one out of view does not.
        let kept = 15.0;
        assert_eq!(draw(&e, true, 10.5), (None, kept));
        assert_eq!(draw(&e, false, 11.0), (None, kept));
        // A new sequence: the old one stays at the kept frame.
        e.latched.sequencetime = 11.0;
        assert_eq!(draw(&e, true, 11.1), (Some((7, kept)), kept));
        // A full reset keeps the frame of that moment, however late the entity is drawn, and
        // fades too.
        e.latched.resets += 1;
        e.latched.reset_anim = AnimState {
            sequence: 7,
            frame: 0.0,
            animtime: 10.9,
            framerate: 1.0,
            time: 11.0,
        };
        e.latched.sequencetime = 11.0;
        let (fade, frame) = draw(&e, true, 11.1);
        assert!((frame - 3.0).abs() < 1e-3, "{frame}");
        assert_eq!(fade, Some((7, frame)));
    }

    /// `client.dll` `0x1006bdb0` second pass and `0x10055750`: the map in the inset of the 3D
    /// modes, and the cone of the camera that the map does not show.
    #[test]
    fn the_inset_map_and_the_camera_cone_follow_the_mode() {
        let own = Vec3::new(0.0, 30.0, 0.0);
        let at = Vec3::new(100.0, 200.0, 90.0);
        let watched = [standing_player(3, at, Vec3::new(0.0, 70.0, 0.0))];
        let frame = |mode: i32, pip: i32| {
            let mut builder = ViewBuilder::new();
            let mut fx = ClientEffects::default();
            observer_frame_pip(
                &mut builder,
                &mut fx,
                1.0,
                &watched,
                [mode, 3, 0],
                false,
                own,
                pip,
            )
        };
        // Roaming: the chase map stands around the spectator, the cone is the own view.
        let fv = frame(3, 4);
        assert_eq!(fv.map.main, None);
        let inset = fv.map.inset.unwrap();
        close(
            inset.eye,
            MapView::chase(Vec3::new(10.0, 20.0, 30.0), own, false)
                .eye
                .into(),
        );
        assert_eq!(fv.map.cone, Some((Vec3::new(10.0, 20.0, 30.0), 30.0)));
        // Behind a player: the map stands around that player, the cone at the chase camera.
        let fv = frame(2, 4);
        assert_eq!(fv.map.inset, Some(MapView::chase(at, own, false)));
        assert_eq!(fv.map.cone, Some((fv.refdef.eye, fv.refdef.angles.y)));
        // In its eyes, with the free map.
        let fv = frame(4, 3);
        assert_eq!(fv.map.inset, Some(MapCamera::default().view(own)));
        let (cone, yaw) = fv.map.cone.unwrap();
        close(cone, [100.031_25, 200.031_25, 107.031_25]);
        assert_eq!(yaw, 70.0);
        // The map is the picture and the scene is in the inset.
        let fv = frame(5, 2);
        assert!(fv.map.main.is_some() && fv.map.inset.is_none());
        assert!(fv.inset_pose.is_some());
        assert_eq!(fv.map.cone.map(|c| c.1), Some(70.0));
        // Without the inset there is no cone.
        let fv = frame(5, 0);
        assert!(fv.map.main.is_some() && fv.map.cone.is_none());
        assert_eq!(fv.map.icons.len(), 1);
    }

    /// `client.dll` `0x10054770`, `0x10054b00`.
    #[test]
    fn the_dead_stay_on_the_map_for_four_seconds() {
        let own = Vec3::ZERO;
        let place = Vec3::new(100.0, 200.0, 90.0);
        let mut body = standing_player(3, place, Vec3::ZERO);
        let mut builder = ViewBuilder::new();
        let mut fx = ClientEffects::default();
        let mut icons = |fx: &mut ClientEffects, now: f64, entities: &[VisibleEntity]| {
            let fv = observer_frame_at(&mut builder, fx, now, entities, [5, 0, 0], false, own);
            fv.map
                .icons
                .iter()
                .map(|i| (i.sprite, i.origin, i.player))
                .collect::<Vec<_>>()
        };
        let alive = (MapSprite::Player, place, Some(3));
        assert_eq!(icons(&mut fx, 1.0, &[body.clone()]), [alive]);
        fx.hud.died.insert(3, 2.0);
        body.state.solid = 0;
        let dead = (MapSprite::Dead, place, Some(3));
        assert_eq!(icons(&mut fx, 2.0, &[body.clone()]), [dead]);
        // Not in the picture any more, but still where it was seen.
        assert_eq!(icons(&mut fx, 5.9, &[]), [dead]);
        // The places are cleared after the map was drawn, so its last picture is a late one.
        assert_eq!(icons(&mut fx, 6.1, &[body.clone()]), [dead]);
        assert_eq!(icons(&mut fx, 6.2, &[body.clone()]), []);
        // While the spectator looks at the world the list runs full with the living, and the next
        // picture of the map shows them all.
        body.state.solid = 2;
        let mut world = |now: f64, mode: i32| {
            let at = [mode, 3, 0];
            let fv = observer_frame_at(&mut builder, &mut fx, now, &[body.clone()], at, false, own);
            fv.map.icons.len()
        };
        for i in 0..200 {
            assert_eq!(world(7.0 + f64::from(i) * 0.01, 2), 0);
        }
        assert_eq!([world(9.5, 6), world(9.6, 6)], [128, 1]);
    }

    /// `client.dll` `0x1006bdb0` puts the client's own view angles back after every picture: when
    /// the server lets a dead player roam, the view is the own one, with nothing of the turned
    /// death or chase camera left in it.
    #[test]
    fn roaming_after_death_looks_along_the_own_angles() {
        let own = Vec3::new(3.0, 190.0, 0.0);
        let body = [standing_player(1, Vec3::new(10.0, 20.0, 30.0), Vec3::ZERO)];
        let mut builder = ViewBuilder::new();
        // Alive, then killed.
        observer_frame(&mut builder, &body, [0, 0, 0], false, own);
        // Two seconds of `0x1006d460` from 3 towards 90 degrees.
        for frame in 0..200 {
            let fv = observer_frame(&mut builder, &body, [1, 1, 0], false, own);
            if frame == 199 {
                assert!(
                    (fv.refdef.angles.x - 85.8212).abs() < 2e-3,
                    "{:?}",
                    fv.refdef
                );
            }
        }
        let fv = observer_frame(&mut builder, &body, [3, 0, 0], false, own);
        assert_eq!(fv.refdef.angles, own);
        assert_eq!(fv.refdef.eye, Vec3::new(10.0, 20.0, 30.0));
    }

    /// `client.dll` `0x1006bdb0`, `0x1006ab20`: the eye of the watched player is the own origin and
    /// view height as the server sends them, not the place where the player's model is drawn.
    #[test]
    fn in_eye_stands_on_the_own_origin_with_the_watched_angles() {
        let watched = [standing_player(
            3,
            Vec3::new(500.0, 0.0, 40.0),
            Vec3::new(-10.0, 90.0, 0.0),
        )];
        for entities in [&watched[..], &[]] {
            let mut builder = ViewBuilder::new();
            let own = Vec3::new(5.0, 45.0, 0.0);
            let fv = observer_frame(&mut builder, entities, [4, 3, 0], false, own);
            let eye = fv.refdef.eye - Vec3::splat(1.0 / 32.0);
            assert!((eye - Vec3::new(10.0, 20.0, 30.0)).length() < 1e-4, "{eye}");
            let want = if entities.is_empty() {
                own
            } else {
                Vec3::new(30.0, 90.0, 0.0)
            };
            let got = fv.refdef.angles;
            assert!((got - want).length() < 1e-3, "{got}");
        }
    }

    /// `hw.dll` `0x1019dec0`: the light of each effect bit on an entity that is no player.
    #[test]
    fn effect_bits_light_an_entity_like_retail() {
        let at = Vec3::new(100.0, 0.0, 40.0);
        let light = |bits: u32| {
            let mut e = standing_player(60, at, Vec3::ZERO);
            e.kind = EntityKind::Normal;
            e.state.effects = bits;
            let mut builder = ViewBuilder::new();
            observer_frame(&mut builder, &[e], [3, 0, 0], false, Vec3::ZERO);
            let l = &builder.dlights.dlights[0];
            (l.key, l.origin - at, l.radius, l.color, l.die)
        };
        let (key, up, radius, color, die) = light(ef::BRIGHTLIGHT);
        assert_eq!((key, up, color), (60, Vec3::Z * 16.0, [250; 3]));
        assert!((400.0..=431.0).contains(&radius), "{radius}");
        assert!((die - 1.001).abs() < 1e-6);
        let (key, up, radius, color, die) = light(ef::DIMLIGHT);
        assert_eq!((key, up, color), (60, Vec3::ZERO, [100; 3]));
        assert!((200.0..=231.0).contains(&radius), "{radius}");
        assert!((die - 1.001).abs() < 1e-6);
        let (key, up, radius, color, die) = light(ef::LIGHT);
        assert_eq!((key, up, color), (60, Vec3::ZERO, [100; 3]));
        assert_eq!(radius, 200.0);
        assert!((die - 1.001).abs() < 1e-6);
    }

    /// `hw.dll` `0x1019fa40`: the own flashlight follows the bit in the state of the own player.
    #[test]
    fn the_own_flashlight_follows_the_entity_and_goes_out_with_it() {
        use cs_clientcore::interp::EmitResult;
        let mut builder = ViewBuilder::new();
        let mut fx = ClientEffects::default();
        // The icon says on all the time.
        fx.hud.flashlight_on = true;
        let mut lights = |now: f64, own_effects: u32| {
            let emitted = EmitResult {
                own_effects,
                ..EmitResult::default()
            };
            let inputs = ViewInputs {
                now,
                frametime: 0.01,
                ..ViewInputs::default()
            };
            builder.build_parts(
                &PrecacheTables::default(),
                &mut fx,
                &BTreeMap::new(),
                Some(cs_proto48::delta::GoldSrcClientData {
                    health: 100.0,
                    ..Default::default()
                }),
                Some(0),
                None,
                emitted,
                Vec::new(),
                Vec3::ZERO,
                &inputs,
            );
            let of = |l: &DynamicLight| (l.key, l.radius);
            builder.dlights.dlights.iter().map(of).collect::<Vec<_>>()
        };
        assert_eq!(lights(1.00, 0), []);
        assert_eq!(lights(1.01, ef::DIMLIGHT), [(1, 80.0)]);
        assert_eq!(lights(1.02, ef::DIMLIGHT), [(1, 80.0)]);
        assert_eq!(lights(1.03, 0), [(1, 80.0)], "its last picture");
        assert_eq!(lights(1.04, 0), []);
        assert_eq!(lights(1.05, ef::DIMLIGHT | ef::BRIGHTLIGHT), [(1, 400.0)]);
    }

    /// `hw.dll` `0x1019dec0`, `0x101b3ae0`: an entity with `EF_LIGHT` glows for one picture, a
    /// player or a paused client has no glow.
    #[test]
    fn a_rocket_light_carries_its_flare() {
        let at = Vec3::new(100.0, 0.0, 40.0);
        let mut e = standing_player(60, at, Vec3::ZERO);
        e.kind = EntityKind::Normal;
        e.state.effects = ef::LIGHT;
        let mut builder = ViewBuilder::new();
        let mut fx = ClientEffects::default();
        let mut flares = |now: f64, e: &VisibleEntity| {
            let before = fx.tempents.render_list().count();
            let e = std::slice::from_ref(e);
            observer_frame_at(&mut builder, &mut fx, now, e, [3, 0, 0], false, Vec3::ZERO);
            fx.tempents
                .render_list()
                .skip(before)
                .map(|t| (t.model, t.origin, t.die - now))
                .collect::<Vec<_>>()
        };
        for now in [1.0, 1.02] {
            let got = flares(now, &e);
            assert_eq!(got.len(), 1, "{now}");
            assert_eq!(got[0].0, ModelRef::Client(ROCKET_FLARE_SPRITE));
            assert_eq!(got[0].1, at);
            assert!((got[0].2 - 0.01).abs() < 1e-9);
        }
        assert_eq!(flares(1.02, &e), [], "the clock stands still");
        e.kind = EntityKind::Player;
        assert_eq!(flares(1.04, &e), [], "a player");
        assert!(builder.dlights.dlights.iter().all(|l| l.die < 1.04));
    }

    /// `hw.dll` `0x1019dec0`, `0x101ed720`: `EF_BRIGHTFIELD` puts a ball of dots around an entity
    /// that is no player.
    #[test]
    fn a_bright_field_surrounds_an_entity_but_no_player() {
        for (kind, dots) in [(EntityKind::Normal, 162), (EntityKind::Player, 0)] {
            let mut e = standing_player(60, Vec3::new(100.0, 0.0, 40.0), Vec3::ZERO);
            e.kind = kind;
            e.state.effects = ef::BRIGHTFIELD;
            let mut builder = ViewBuilder::new();
            observer_frame(&mut builder, &[e], [3, 0, 0], false, Vec3::ZERO);
            assert_eq!(builder.particles.len(), dots, "{kind:?}");
        }
    }

    /// `client.dll` `0x1006fd20`: ground whose texture is listed as grass grows tufts around the
    /// watched player, lit and placed by the client alone.
    #[test]
    fn grass_grows_on_ground_that_is_listed_as_grass() {
        // The slab lying down: solid from z -500 to 0.
        let mut bsp = slab_bsp(-500.0, 0.0);
        for plane in &mut bsp.planes {
            plane.normal = Vec3::Z;
            plane.plane_type = 2;
        }
        for v in &mut bsp.vertices_raw {
            *v = Vec3::new(v.y, v.z, v.x);
        }
        bsp.texinfos[0].s_vec = Vec3::X / 128.0;
        bsp.texinfos[0].t_vec = Vec3::Y / 128.0;
        let world = Arc::new(WorldCollision::from_bsp(&bsp));
        let watched = [standing_player(3, Vec3::new(500.0, 0.0, 40.0), Vec3::ZERO)];
        let quads = |materials: &[u8], yaw: f32, seed: Option<u64>| {
            let angles = Vec3::new(0.0, yaw, 0.0);
            let mut builder = ViewBuilder::new();
            if let Some(seed) = seed {
                builder.seed_effects(seed);
            }
            builder.set_world_context(Some(world.clone()), None);
            builder.materials = TextureTable::parse(materials);
            // The first frame loads the sprites and looks for places.
            let _ = observer_frame(&mut builder, &watched, [2, 3, 0], false, angles);
            let fv = observer_frame(&mut builder, &watched, [2, 3, 0], false, angles);
            fv.scene.quads
        };
        assert!(quads(b"D wall\n", 180.0, None).is_empty());
        assert!(
            quads(b"X wall\n", 0.0, None).is_empty(),
            "behind the camera"
        );
        // Every start of the program has other places.
        let places = |seed| {
            let mut places: Vec<_> = quads(b"X wall\n", 180.0, Some(seed))
                .iter()
                .map(|q| q.origin.to_array().map(f32::to_bits))
                .collect();
            places.sort_unstable();
            places
        };
        assert_eq!(places(1), places(1));
        assert_ne!(places(1), places(2));
        let grass = quads(b"X wall\n", 180.0, None);
        assert!((1..35).contains(&grass.len()), "{}", grass.len());
        for q in &grass {
            // Only those behind the watched player are near enough to the own one at x 10.
            assert!((-350.01..=-299.99).contains(&q.origin.x), "{}", q.origin);
            assert!((q.origin.z - 10.0).abs() < 0.05, "{}", q.origin);
            assert_eq!(q.color, [1.0; 3]);
            // The own player stands at 10 20 30; a tuft that never was 500 units away stays dim.
            let distance = (q.origin - Vec3::new(10.0, 20.0, 30.0)).length();
            let level = if distance > 500.0 {
                (755.0 - distance).max(1.0).trunc()
            } else {
                1.0
            };
            assert_eq!(q.alpha, level / 255.0, "{distance}");
        }
    }

    /// `client.dll` `0x1006c840`: the own death is watched from behind the own body.
    #[test]
    fn the_death_camera_leaves_the_body_and_turns_to_the_killer() {
        let entities = [
            standing_player(1, Vec3::ZERO, Vec3::ZERO),
            standing_player(3, Vec3::new(300.0, 400.0, 50.0), Vec3::ZERO),
        ];
        let near = |a: Vec3, b: [f32; 3]| (a - Vec3::from(b)).length() < 2e-3;
        let mut builder = ViewBuilder::new();
        let mut fv = observer_frame(&mut builder, &entities, [2, 1, 3], false, Vec3::ZERO);
        assert!(
            near(fv.refdef.eye, [-63.985_947, -1.340_314_5, 16.951_431]),
            "{:?}",
            fv.refdef
        );
        assert_eq!(fv.view_angles_override, Some(fv.refdef.angles));
        assert!(fv.viewmodel.is_none());
        for _ in 1..50 {
            fv = observer_frame(&mut builder, &entities, [2, 1, 3], false, Vec3::ZERO);
        }
        assert!(
            near(fv.refdef.angles, [-1.582_008_5, 39.866_165, 0.0]),
            "{:?}",
            fv.refdef
        );
        assert!(
            near(fv.refdef.eye, [-85.195_58, -71.149_12, 13.934_435]),
            "{:?}",
            fv.refdef
        );

        // The body is out of the frame and nobody killed the player: straight down from above it.
        let mut builder = ViewBuilder::new();
        for _ in 0..1000 {
            fv = observer_frame(&mut builder, &[], [2, 1, 0], false, Vec3::ZERO);
        }
        assert!(fv.refdef.angles.x > 89.0, "{:?}", fv.refdef);
        assert!(
            (fv.refdef.eye.z - (30.0 + 17.0 + 168.0)).abs() < 0.05,
            "{:?}",
            fv.refdef
        );
    }

    fn gap150_151_flat_floor_collision() -> Arc<WorldCollision> {
        use cs_assets::bsp::{BspMap, BspModel, Leaf, LightmapAtlas, Node, Plane};
        use cs_pm::collision::{CONTENTS_EMPTY, CONTENTS_SOLID};
        let bsp = BspMap {
            name: "gap150_151_floor".into(),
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
            vertices_raw: Vec::new(),
            visibility: Vec::new(),
            nodes: vec![Node {
                plane: 0,
                children: [-2, -1],
                mins: [-2048; 3],
                maxs: [2048; 3],
                first_face: 0,
                num_faces: 0,
            }],
            texinfos: Vec::new(),
            faces: Vec::new(),
            lighting: Vec::new(),
            clipnodes: Vec::new(),
            leafs: vec![
                Leaf {
                    contents: CONTENTS_SOLID,
                    vis_offset: -1,
                    mins: [-2048; 3],
                    maxs: [2048; 3],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
                Leaf {
                    contents: CONTENTS_EMPTY,
                    vis_offset: -1,
                    mins: [-2048; 3],
                    maxs: [2048; 3],
                    first_mark_surface: 0,
                    num_mark_surfaces: 0,
                    ambient_levels: [0; 4],
                },
            ],
            mark_surfaces: Vec::new(),
            edges: Vec::new(),
            surf_edges: Vec::new(),
            models: vec![BspModel {
                mins: Vec3::splat(-2048.0),
                maxs: Vec3::splat(2048.0),
                origin: Vec3::ZERO,
                head_nodes: [0, -1, -1, -1],
                vis_leafs: 2,
                first_face: 0,
                num_faces: 0,
            }],
            textures: Vec::new(),
            lightmap_atlas: LightmapAtlas {
                width: 0,
                height: 0,
                rgba: Vec::new(),
                packed_faces: 0,
            },
            render_vertices: Vec::new(),
            render_indices: Vec::new(),
            batches: Vec::new(),
        };
        Arc::new(WorldCollision::from_bsp(&bsp))
    }

    #[test]
    fn gap_151_r_traceglow_hides_glows_behind_hostages_but_not_behind_players() {
        use cs_clientcore::interp::EmitResult;
        use cs_clientcore::{ModelKind as CoreModelKind, PrecacheEntry};
        use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};

        let mut precache = PrecacheTables::default();
        for (idx, name) in [
            (1u16, "maps/gap151_test.bsp"),
            (2, "models/player.mdl"),
            (3, "models/scientist.mdl"),
            (4, "models/prop_crate.mdl"),
            (5, "sprites/glow01.spr"),
        ] {
            precache.models.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }

        let cd = GoldSrcClientData {
            origin: Vec3::new(0.0, 0.0, 83.0),
            view_ofs: Vec3::new(0.0, 0.0, 17.0), // eye = (0, 0, 100)
            health: 100.0,
            fov: 90.0,
            ..Default::default()
        };

        let glow_ent = |number: u16, origin: Vec3| VisibleEntity {
            number,
            kind: EntityKind::Normal,
            model: CoreModelKind::Sprite,
            modelindex: 5,
            origin,
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode: 3, // kRenderGlow
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState {
                rendermode: 3,
                renderamt: 255,
                ..Default::default()
            },
        };

        let run_case = |occluder: VisibleEntity, glow_pos: Vec3, trace_glow: bool| -> bool {
            let mut builder = ViewBuilder::new();
            builder.set_world_context(Some(gap150_151_flat_floor_collision()), None);
            let mut fx = ClientEffects::default();
            let mut inp = inputs(1.0);
            inp.trace_glow = trace_glow;
            let entities = vec![occluder, glow_ent(50, glow_pos)];
            builder.solids = solids_of(&builder, &precache, &entities);
            let (frame, _) = builder.build_parts(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                Some(cd.clone()),
                Some(0),
                None,
                EmitResult {
                    entities,
                    ..Default::default()
                },
                Vec::new(),
                Vec3::ZERO,
                &inp,
            );
            let g = frame
                .scene
                .entities
                .iter()
                .find(|e| e.index == 50)
                .expect("glow entity present in scene");
            g.renderamt == 0 && (g.effects & EF_NODRAW) != 0
        };

        // 1. Non-player solid studio entity (hostage: SOLID_SLIDEBOX, z in [0, 72]) at (100,0,64)
        //    blocks glow at (200,0,100) when trace_glow=true, and NOT when trace_glow=false.
        let hostage = VisibleEntity {
            number: 20,
            kind: EntityKind::Normal,
            model: CoreModelKind::Studio,
            modelindex: 3,
            origin: Vec3::new(100.0, 0.0, 64.0),
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState {
                solid: 3,
                mins: Vec3::new(-16.0, -16.0, 0.0),
                maxs: Vec3::new(16.0, 16.0, 72.0),
                ..Default::default()
            },
        };
        assert!(
            !run_case(hostage.clone(), Vec3::new(200.0, 0.0, 100.0), false),
            "r_traceglow 0 must not occlude on studio hostage"
        );
        assert!(
            run_case(hostage.clone(), Vec3::new(200.0, 0.0, 100.0), true),
            "r_traceglow 1 must occlude on solid studio hostage"
        );
        // Non-solid hostage (dead: solid = 0) never occludes.
        let mut dead_hostage = hostage.clone();
        dead_hostage.state.solid = 0;
        assert!(
            !run_case(dead_hostage, Vec3::new(200.0, 0.0, 100.0), true),
            "non-solid studio entity must not occlude"
        );

        // Solid studio prop (SOLID_BBOX = 2) occludes; trigger (SOLID_TRIGGER = 1) does not.
        let mut prop = hostage.clone();
        prop.modelindex = 4;
        prop.origin = Vec3::new(100.0, 0.0, 100.0);
        prop.state.solid = 2;
        prop.state.mins = Vec3::new(-10.0, -10.0, -10.0);
        prop.state.maxs = Vec3::new(10.0, 10.0, 10.0);
        assert!(
            run_case(prop.clone(), Vec3::new(200.0, 0.0, 100.0), true),
            "SOLID_BBOX studio prop must occlude"
        );
        prop.state.solid = 1;
        assert!(
            !run_case(prop, Vec3::new(200.0, 0.0, 100.0), true),
            "SOLID_TRIGGER studio prop must not occlude"
        );

        // 2. A player never does: the engine has none in its list when it draws.
        let player = VisibleEntity {
            number: 2,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: Vec3::new(100.0, 0.0, 100.0),
            angles: Vec3::ZERO,
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState {
                solid: 3,
                usehull: 0,
                mins: Vec3::new(-16.0, -16.0, -36.0),
                maxs: Vec3::new(16.0, 16.0, 36.0),
                ..Default::default()
            },
        };
        assert!(!run_case(player, Vec3::new(200.0, 0.0, 100.0), true));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gap_150_view_builder_player_shadow_uses_pelvis_bone_origin_and_tints_black() {
        use crate::render::scene::{ModelHandle, build_draw_lists};
        use cs_clientcore::hud::PlayerScore;
        use cs_clientcore::interp::EmitResult;
        use cs_clientcore::{ModelKind as CoreModelKind, PrecacheEntry};
        use cs_proto48::delta::GoldSrcEntityState;

        let vfs = match Vfs::discover(None, cs_vfs::VfsConfig::default()) {
            Ok(v) => v,
            Err(err) => {
                if std::env::var("CS16_REQUIRE_RETAIL").as_deref() == Ok("1") {
                    panic!("CS16_REQUIRE_RETAIL=1 set but retail assets missing: {err}");
                }
                eprintln!("skipping retail pelvis shadow check (assets absent: {err})");
                return;
            }
        };
        let urban = cs_assets::mdl::StudioModel::load(&vfs, "models/player/urban/urban.mdl")
            .expect("retail models/player/urban/urban.mdl must load");
        let pelvis_idx = urban
            .pelvis_bone_index()
            .expect("urban.mdl must have Bip01 Pelvis bone");

        let mut precache = PrecacheTables::default();
        for (idx, name) in [
            (1u16, "maps/gap150_pelvis.bsp"),
            (2, "models/player/urban/urban.mdl"),
            (3, "sprites/shadow_circle.spr"),
        ] {
            precache.models.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }

        let coll = gap150_151_flat_floor_collision();
        let mut builder = ViewBuilder::new();
        builder.set_world_context(Some(Arc::clone(&coll)), Some(vfs));

        let mut fx = ClientEffects::default();
        fx.hud.shadow_index = 3;
        fx.hud.players.insert(
            2,
            PlayerScore {
                team: "CT".into(),
                attrib: 0,
                ..Default::default()
            },
        );
        let player_origin = Vec3::new(100.0, 50.0, 36.0);
        let player = VisibleEntity {
            number: 2,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin: player_origin,
            angles: Vec3::new(0.0, 45.0, 0.0),
            frame: 0.0,
            sequence: 1, // idle1
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255, 255, 255],
            local_player: false,
            studio_lerp: false,
            latched: Default::default(),
            state: GoldSrcEntityState {
                solid: 3,
                movetype: 3,
                framerate: 1.0,
                blending: [127, 127],
                controller: [127; 4],
                ..Default::default()
            },
        };
        let cvars = cs_clientcore::cvars::ClientCvars::new();
        let (frame, _) = builder.build_parts_with_cvars(
            &precache,
            &mut fx,
            &BTreeMap::new(),
            None,
            Some(0),
            None,
            EmitResult {
                entities: vec![player],
                ..Default::default()
            },
            Vec::new(),
            Vec3::ZERO,
            &inputs(1.0),
            Some(&cvars),
        );
        assert_eq!(frame.scene.shadows.len(), 1);
        let sh = frame.scene.shadows[0];
        assert_eq!(sh.sprite, Some(ModelHandle(3)));
        assert_eq!(sh.seen, [true, false], "there is no inset to draw it in");

        // Compute the expected world-space Bip01 Pelvis origin for the same rendered entity.
        let r = &frame.scene.entities[0];
        let seq = &urban.sequences[r.sequence as usize];
        let f = studio_frame(
            r.frame,
            r.animtime,
            r.framerate,
            frame.scene.time,
            seq.fps,
            seq.num_frames,
            (seq.flags & STUDIO_LOOPING) != 0,
        );
        let bones = urban.evaluate_bones_full(&cs_assets::mdl::BoneEvalParams {
            sequence: r.sequence as usize,
            frame: f,
            loop_anim: (seq.flags & STUDIO_LOOPING) != 0,
            blending: r.blending,
            controller: r.controllers,
            mouth: r.mouth,
            prev_sequence: None,
            gait: None,
        });
        let ent_mat = crate::render::scene::studio_matrix(r.origin, r.angles, r.scale);
        let pelvis_world = (ent_mat * bones[pelvis_idx]).w_axis.truncate();
        let expected = trace_retail_shadow(&coll, pelvis_world, 20.0, ModelHandle(3))
            .expect("pelvis shadow trace");
        let from_ent_origin = trace_retail_shadow(&coll, player_origin, 20.0, ModelHandle(3))
            .expect("entity origin shadow trace");
        assert!(
            (sh.origin - from_ent_origin.origin).length() > 0.5
                || (sh.radius - from_ent_origin.radius).abs() > 0.1,
            "pelvis trace ({:?}, r={}) must differ from raw entity origin ({:?}, r={}); pelvis_world={pelvis_world:?}",
            sh.origin,
            sh.radius,
            from_ent_origin.origin,
            from_ent_origin.radius,
        );
        assert!(
            (sh.origin - expected.origin).length() < 1e-3,
            "shadow origin {:?} must match Bip01 Pelvis trace {:?}",
            sh.origin,
            expected.origin
        );
        assert!(
            (sh.radius - expected.radius).abs() < 1e-3,
            "shadow radius {} must match Bip01 Pelvis trace {}",
            sh.radius,
            expected.radius
        );

        let lists = build_draw_lists(&frame.scene, builder.models());
        assert_eq!(lists.sprites.len(), 1);
        assert_eq!(lists.sprites[0].color, [0.0; 3]);
        assert_eq!(lists.sprites[0].blend, 1.0);
        assert_eq!(lists.sprites[0].mode, EntRenderMode::TransAlpha);

        // The body of a dead player has the same shadow, below its own pelvis.
        fx.tempents.spawn_corpse(
            cs_clientcore::tempents::Corpse {
                model: "urban".into(),
                path: Some("models/player/urban/urban.mdl".into()),
                team: 2,
                player_id: 2,
                sequence: 1,
                animtime: 1.0,
                stay_until: 600.0,
            },
            player_origin,
            Vec3::new(0.0, 45.0, 0.0),
            0,
            600.0,
            &cs_clientcore::tempents::NoWorld,
            1.0,
        );
        // The first picture only asks for the model.
        let mut shadows = Vec::new();
        for now in [1.01, 1.02] {
            let nobody = BTreeMap::new();
            let env = cs_clientcore::events::FxEnv::new(
                now,
                &precache,
                &nobody,
                &cs_clientcore::tempents::NoWorld,
            );
            fx.update(&env, 0.0);
            let (frame, _) = builder.build_parts_with_cvars(
                &precache,
                &mut fx,
                &BTreeMap::new(),
                None,
                Some(0),
                None,
                EmitResult::default(),
                Vec::new(),
                Vec3::ZERO,
                &inputs(now),
                Some(&cvars),
            );
            shadows = frame.scene.shadows.iter().map(|s| s.radius).collect();
        }
        assert_eq!(shadows.len(), 1, "one body, one shadow");
        assert!(shadows[0] > 10.0, "{shadows:?}");
    }

    /// `R_BreakModel` (`hw.dll` `0x101b1740`) throws any of the pieces of the model.
    #[test]
    fn debris_is_thrown_in_all_the_pieces_of_its_model() {
        use cs_clientcore::tempents::{FxWorld, ModelRef};
        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert_ne!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref(),
                Ok("1"),
                "no game files"
            );
            return;
        };
        let world = MapFxWorld::new(None, Some(vfs), Rc::default());
        for (model, pieces) in [
            ("models/metalplategibs.mdl", 13),
            ("models/woodgibs.mdl", 3),
            ("models/shell.mdl", 1),
        ] {
            assert_eq!(
                world.frame_count(&ModelRef::Client(model)),
                pieces,
                "{model}"
            );
        }
    }

    #[test]
    fn players_and_whatever_is_called_hostage_have_a_ground_shadow_dead_or_alive() {
        use super::{HOSTAGE_SHADOW, PLAYER_SHADOW, shadow_scale};
        use crate::render::scene::{ModelRegistry, RenderEntity};
        let models = ModelRegistry::from_precache(&[
            "",
            "maps/a.bsp",
            "models/player/gign/gign.mdl",
            "models/hostage.mdl",
            "models/scientist.mdl",
            "sprites/hostage.spr",
        ]);
        let entity =
            |index| RenderEntity::new(3, models.resolve(index).expect("in the list"), Vec3::ZERO);
        let mut player = entity(2);
        assert_eq!(shadow_scale(&player, &models), None, "a prop");
        player.player = true;
        assert_eq!(shadow_scale(&player, &models), Some(PLAYER_SHADOW));
        let mut body = entity(2);
        body.renderfx = RENDERFX_DEAD_PLAYER;
        assert_eq!(shadow_scale(&body, &models), Some(PLAYER_SHADOW));
        let mut hostage = entity(3);
        assert_eq!(shadow_scale(&hostage, &models), Some(HOSTAGE_SHADOW));
        hostage.solid = 0;
        hostage.rendermode = EntRenderMode::TransAdd;
        assert_eq!(shadow_scale(&hostage, &models), Some(HOSTAGE_SHADOW));
        assert_eq!(shadow_scale(&entity(4), &models), None);
        assert_eq!(shadow_scale(&entity(5), &models), None, "no model");
    }
}

#[cfg(test)]
mod gap_141_conveyor_tests {
    use super::{PlayerGaitState, conveyor_scroll_speed, studio_estimate_gait};
    use glam::Vec3;

    #[test]
    fn gap_109_gait_estimation_cvar_switches_between_origin_delta_and_velocity() {
        let mut on = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.0, 1);
        studio_estimate_gait(&mut on, Vec3::new(10.0, 0.0, 0.0), 0.0, 0.05);
        assert!(on.gait_movement > 9.0, "origin delta drives movement");

        let mut off = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.0, 1);
        off.estimate_from_origin = false;
        studio_estimate_gait(&mut off, Vec3::new(10.0, 0.0, 0.0), 0.0, 0.05);
        assert_eq!(
            off.gait_movement, 0.0,
            "cl_gaitestimation 0 ignores origin deltas"
        );
        off.entity_velocity = Vec3::new(200.0, 0.0, 50.0);
        studio_estimate_gait(&mut off, Vec3::new(20.0, 0.0, 0.0), 0.0, 0.05);
        // |(200, 0, 50)| * 0.05: the height counts.
        assert!((off.gait_movement - 10.307_764).abs() < 1e-4);
    }

    /// `client.dll` `0x1004b7c0`: the length of the movement has the height in it, for the speed
    /// limit of 5 units a second too. The heading has not.
    #[test]
    fn the_leg_movement_has_the_height_in_it() {
        let step = |sequence: i32, by: Vec3| {
            let mut gait = PlayerGaitState::new(Vec3::ZERO, 30.0, 0.0, 1);
            gait.sequence = sequence;
            studio_estimate_gait(&mut gait, by, 30.0, 0.01);
            (gait.gait_movement, gait.gait_yaw)
        };
        // Up a stair: |(3, 4, 12)| = 13, atan2(4, 3) = 53.1301.
        let (movement, yaw) = step(4, Vec3::new(3.0, 4.0, 12.0));
        assert!((movement - 13.0).abs() < 1e-5 && (yaw - 53.130_1).abs() < 1e-4);
        // 1 unit a second forward is a stop, but not with 6 upward.
        assert_eq!(step(4, Vec3::new(0.01, 0.0, 0.0)), (0.0, 30.0));
        let (movement, yaw) = step(4, Vec3::new(0.01, 0.0, 0.06));
        assert!((movement - 0.060_828).abs() < 1e-5 && yaw == 0.0);
        // Straight up is no step, except for a dying player.
        assert_eq!(step(4, Vec3::new(0.0, 0.0, 2.0)), (0.0, 30.0));
        assert_eq!(step(101, Vec3::new(0.0, 0.0, 2.0)), (2.0, 30.0));
    }

    /// A standing player turns the legs after the body. The numbers are those of the formula of
    /// `client.dll` `0x1004b7c0`; a turn of less than 0.1 degrees in a frame is not made.
    #[test]
    fn standing_legs_follow_the_body_like_the_original() {
        let turn = |sequence: i32, modifier: f32, from: f32, body: f32, dt: f32| {
            let mut gait = PlayerGaitState::new(Vec3::ZERO, from, 0.0, 1);
            gait.yaw_modifier = modifier;
            gait.sequence = sequence;
            studio_estimate_gait(&mut gait, Vec3::ZERO, body, dt);
            (gait.gait_yaw, gait.yaw_modifier)
        };
        // Over 90 degrees: 100 * 0.01 * 3.5.
        assert_eq!(turn(4, 0.05, 0.0, 100.0, 0.01), (3.5, 3.5));
        // Under that the last speed stays: 40 * 0.01 * 3.5, and 40 * 0.04 * 0.05 = 0.08.
        assert!((turn(4, 3.5, 0.0, 40.0, 0.01).0 - 1.4).abs() < 1e-5);
        assert_eq!(turn(4, 0.05, 0.0, 40.0, 0.04).0, 0.0);
        assert!((turn(4, 0.05, 0.0, 60.0, 0.04).0 - 0.12).abs() < 1e-5);
        // Exactly 5 degrees does not slow the legs down.
        assert_eq!(turn(4, 3.5, 0.0, 5.0, 0.01).1, 3.5);
        assert_eq!(turn(4, 3.5, 0.0, 4.9, 0.01).1, 0.05);
        // From sequence 101 on the legs are where the body is.
        assert_eq!(turn(100, 3.5, 0.0, 40.0, 0.01).0, 1.4);
        assert_eq!(turn(101, 3.5, 0.0, 40.0, 0.01).0, 40.0);
    }

    #[test]
    fn gap_149_cl_gaitestimation_defaults_on_and_switches_the_gait_source() {
        // Retail `hw.dll` registers `cl_gaitestimation` "1" (no flags).
        assert_eq!(
            cs_cvar::CVarRegistry::new_with_defaults().get_f32("cl_gaitestimation"),
            1.0
        );
        let mut client = cs_clientcore::ClientCvars::new();
        assert_eq!(client.float("cl_gaitestimation"), 1.0);
        client.set("cl_gaitestimation", "0");
        assert_eq!(client.float("cl_gaitestimation"), 0.0);

        // The flag the view builder derives from it picks origin deltas or server velocity.
        let step = |estimate: bool| {
            let mut gait = PlayerGaitState::new(Vec3::ZERO, 0.0, 0.0, 1);
            gait.estimate_from_origin = estimate;
            gait.entity_velocity = Vec3::new(0.0, 100.0, 0.0);
            studio_estimate_gait(&mut gait, Vec3::new(8.0, 0.0, 0.0), 0.0, 0.05);
            gait.gait_movement
        };
        assert!(step(true) > 7.0, "origin delta: {}", step(true));
        assert!(
            (step(false) - 5.0).abs() < 1e-3,
            "velocity * dt: {}",
            step(false)
        );
    }

    #[test]
    fn gap_141_conveyor_rendercolor_decodes_signed_speed() {
        assert_eq!(conveyor_scroll_speed([0, 0x07, 0x80]), 120.0);
        assert_eq!(conveyor_scroll_speed([1, 0x07, 0x80]), -120.0);
        assert_eq!(conveyor_scroll_speed([0, 0, 0]), 0.0);
        assert_eq!(conveyor_scroll_speed([0, 0, 8]), 0.5);
    }
}

#[cfg(test)]
mod gap_152_view_tests {
    use super::*;
    use crate::render::fx_renderer::FxTex;
    use cs_proto48::tempent::{BeamParams, TempEffect};

    fn beam_params() -> BeamParams {
        BeamParams {
            sprite: 7,
            start_frame: 0,
            frame_rate: 0,
            life: 10,
            width: 20,
            noise: 0,
            color: [255, 128, 0],
            brightness: 200,
            speed: 10,
        }
    }

    #[test]
    fn gap_152_te_beampoints_and_te_tracer_are_emitted_once_and_textured() {
        let mut vb = ViewBuilder::new();
        let ctx = BeamPointCtx {
            positions: &[],
            scene_entities: &[],
            local: None,
            own: Vec3::ZERO,
            entity_time: 1.0,
        };
        vb.spawn_beam_effect(
            &ctx,
            1.0,
            &TempEffect::BeamPoints {
                start: Vec3::ZERO,
                end: Vec3::new(200.0, 0.0, 0.0),
                beam: beam_params(),
            },
        );
        let mut out = Vec::new();
        vb.beam_sys.emit_fx(1.0, &mut out);
        // One straight beam: one ribbon, textured with the message's sprite, additive, 2 units
        // wide (`width 20` tenths), no second untextured copy.
        assert_eq!(out.len(), 1, "TE_BEAMPOINTS must be drawn exactly once");
        assert_eq!(out[0].tex, FxTex::Model(7));
        assert!(out[0].additive);
        assert!((out[0].width - 2.0).abs() < 1e-6);
        assert!((out[0].color[3] - 200.0 / 255.0).abs() < 1e-6);

        vb.beam_sys.clear();
        vb.spawn_beam_effect(
            &ctx,
            1.0,
            &TempEffect::Tracer {
                start: Vec3::ZERO,
                end: Vec3::new(1000.0, 0.0, 0.0),
            },
        );
        out.clear();
        vb.beam_sys.emit_fx(1.0, &mut out);
        assert_eq!(out.len(), 1, "TE_TRACER must be drawn exactly once");
        assert_eq!(out[0].tex, FxTex::Dot);
    }

    /// A builder on a map of one leaf, which can be seen from inside it or not.
    fn builder_that_sees(leaf_seen: bool) -> ViewBuilder {
        let bsp = super::tests::slab_bsp(5000.0, 5100.0);
        let leaf = bsp.find_leaf(Vec3::ZERO);
        let mut vb = ViewBuilder::new();
        vb.pvs = Some((leaf, Rc::new(vec![leaf_seen; bsp.leafs.len()])));
        vb.set_map_bsp(Some(Arc::new(bsp)));
        vb
    }

    #[test]
    fn the_attachments_of_a_player_are_those_of_the_weapon_if_it_has_any() {
        use cs_assets::mdl::MdlAttachment;
        const PLAYER: &str = "models/player/urban/urban.mdl";
        const RIFLE: &str = "models/p_ak47.mdl";
        let mut vb = ViewBuilder::new();
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        vb.set_world_context(None, Some(vfs));
        vb.models = ModelRegistry::from_precache(&["maps/a.bsp", PLAYER, RIFLE]);
        let handle = |vb: &ViewBuilder, i| vb.models.resolve(i).unwrap();
        let mut r = RenderEntity::new(3, handle(&vb, 1), Vec3::new(100.0, 200.0, 300.0));
        r.player = true;
        r.angles.y = 40.0;

        let player = vb.load_studio_model_cached(PLAYER).expect("player");
        assert_eq!(player.attachments.len(), 1);
        let alone = vb.entity_attachments(&r, 0.0);
        assert!((alone[0] - r.origin).length() > 5.0, "{alone:?}");
        assert_eq!(alone[1..], [r.origin; 3]);

        // This one has none of its own.
        r.attached = Some(handle(&vb, 2));
        let mut rifle = (*vb.load_studio_model_cached(RIFLE).expect("rifle")).clone();
        assert!(rifle.attachments.is_empty());
        assert_eq!(vb.entity_attachments(&r, 0.0), alone);

        let hand = rifle
            .bones
            .iter()
            .position(|b| player.bones.iter().any(|p| p.name == b.name))
            .expect("a bone of both");
        rifle.attachments.push(MdlAttachment {
            name: String::new(),
            att_type: 0,
            bone: hand,
            org: Vec3::new(30.0, 0.0, 0.0),
        });
        vb.hitbox_models.insert(RIFLE.into(), Some(Arc::new(rifle)));
        let armed = vb.entity_attachments(&r, 0.0);
        assert!((armed[0] - alone[0]).length() > 1.0, "{armed:?}");
        assert_eq!(armed[1..], [r.origin; 3]);

        // Not drawn any more: where they were when it was, or at its feet if it never was.
        let drawn = r.clone();
        r.seen = [false; 2];
        r.origin.x += 50.0;
        assert_eq!(vb.entity_attachments(&r, 0.0), [r.origin; 4]);
        vb.last_drawn_players.insert(r.index, (drawn, 0.0));
        assert_eq!(vb.entity_attachments(&r, 0.0), armed);
        assert_eq!(vb.entity_attachments(&r, 0.0), armed);
    }

    #[test]
    fn the_box_of_the_shield_is_drawn_for_players_with_a_shield() {
        const PLAYER: &str = "models/player/urban/urban.mdl";
        const RIFLE: &str = "models/p_ak47.mdl";
        const SHIELD: &str = "models/shield/p_shield_knife.mdl";
        let mut vb = ViewBuilder::new();
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        vb.set_world_context(None, Some(vfs));
        vb.models = ModelRegistry::from_precache(&["maps/a.bsp", PLAYER, RIFLE, SHIELD]);
        let mut model = (*vb.load_studio_model_cached(PLAYER).expect("player")).clone();
        let some_box = model.hitboxes[0];
        model.hitboxes.resize(SHIELD_HITBOX + 1, some_box);
        vb.hitbox_models
            .insert(PLAYER.into(), Some(Arc::new(model)));

        let mut r = RenderEntity::new(3, vb.models.resolve(1).unwrap(), Vec3::ZERO);
        r.player = true;
        let mut lines = |held: Option<i32>| {
            r.attached = held.map(|i| vb.models.resolve(i).unwrap());
            let mut beams = Vec::new();
            vb.emit_client_hitboxes(std::slice::from_ref(&r), &mut beams, 0.0);
            beams.len()
        };
        assert_eq!(lines(None), SHIELD_HITBOX * 12);
        assert_eq!(lines(Some(2)), SHIELD_HITBOX * 12);
        assert_eq!(lines(Some(3)), (SHIELD_HITBOX + 1) * 12);
    }

    #[test]
    fn only_the_short_boxes_of_the_server_are_hitboxes() {
        use cs_clientcore::tempents::ParticleEffect;
        let box_for = |tenths: u16| ParticleEffect::Box {
            min: Vec3::ZERO,
            max: Vec3::ONE,
            life: f32::from(tenths) * 0.1,
            color: [255, 40, 40],
        };
        assert!(is_hitbox_of_the_server(&box_for(1)));
        // Where a bullet went in or a grenade touched the ground.
        assert!(!is_hitbox_of_the_server(&box_for(80)));
        assert!(!is_hitbox_of_the_server(&ParticleEffect::Line {
            start: Vec3::ZERO,
            end: Vec3::ONE,
            life: 0.1,
            color: [255, 40, 40],
        }));
    }

    #[test]
    fn a_beam_between_two_points_out_of_view_is_never_made() {
        let ctx = BeamPointCtx {
            positions: &[],
            scene_entities: &[],
            local: None,
            own: Vec3::ZERO,
            entity_time: 1.0,
        };
        let (start, end) = (Vec3::ZERO, Vec3::new(200.0, 0.0, 0.0));
        let points = |life| TempEffect::BeamPoints {
            start,
            end,
            beam: BeamParams {
                life,
                ..beam_params()
            },
        };
        let sprite = TempEffect::BeamSprite {
            start,
            end,
            beam_sprite: 7,
            end_sprite: 8,
        };
        for (effect, seen, beams) in [
            (points(10), true, 1),
            (points(10), false, 0),
            // One that stays for good may come into view.
            (points(0), false, 1),
            (sprite.clone(), true, 1),
            (sprite, false, 0),
        ] {
            let mut vb = builder_that_sees(seen);
            vb.spawn_beam_effect(&ctx, 1.0, &effect);
            let mut out = Vec::new();
            vb.beam_sys.emit_fx(1.0, &mut out);
            assert_eq!(out.len(), beams, "{effect:?}, seen: {seen}");
        }
    }

    #[test]
    fn the_sound_of_a_model_may_have_any_name() {
        for (raw, name) in [
            ("\\weapons\\ak47_clipout.wav", "weapons/ak47_clipout.wav"),
            ("Sound/weapons/x.wav", "weapons/x.wav"),
            ("aaaaa\u{e9}.wav", "aaaaa\u{e9}.wav"),
            ("soun\u{20ac}", "soun\u{20ac}"),
            ("", ""),
        ] {
            assert_eq!(normalize_mdl_event_sound(raw), name);
        }
    }

    #[test]
    fn a_line_is_drawn_in_the_pictures_it_is_in() {
        use crate::render::beam_shape::{BeamKind, BeamShape};
        let beam = |kind, x: f32| FxBeam {
            shape: Some(BeamShape {
                kind,
                flags: 0,
                amplitude: 0.0,
                speed: 0.0,
                freq: 0.0,
            }),
            ..FxBeam::flat(
                Vec3::new(x, -50.0, 0.0),
                Vec3::new(x, 50.0, 0.0),
                1.0,
                [1.0; 4],
                true,
            )
        };
        // The picture looks along +X, the inset back.
        let camera = |yaw| {
            let angles = Vec3::new(0.0, yaw, 0.0);
            Some(SidePlanes::new(Vec3::ZERO, angles, 90.0, 4.0 / 3.0, false))
        };
        let views = StudioViews {
            cameras: [camera(0.0), camera(180.0)],
            // Beams are cut at the sides also on a server for one player.
            alone: true,
        };
        let drawn = |leaf_seen, views: &StudioViews| {
            let mut beams = vec![
                beam(BeamKind::Line, 500.0),
                beam(BeamKind::Ring, -500.0),
                beam(BeamKind::Torus, -500.0),
                FxBeam::default(),
            ];
            builder_that_sees(leaf_seen).cull_beams(&mut beams, views);
            beams.iter().map(|b| b.seen).collect::<Vec<_>>()
        };
        let both = [true; 2];
        assert_eq!(
            drawn(true, &views),
            [[true, false], [false, true], both, both]
        );
        // The inset has its own leaves; here the map has no table, so it sees all of them.
        assert_eq!(
            drawn(false, &views),
            [[false; 2], [false, true], both, both]
        );
        let beside = StudioViews {
            cameras: [camera(90.0), None],
            ..views
        };
        assert_eq!(drawn(true, &beside), [[false; 2], [false; 2], both, both]);
    }
}
