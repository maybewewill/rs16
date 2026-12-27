//! The window shell: `winit` events, the console and menus, and one [`Session`] (a local game or
//! a connection) that does the rest through `cs-clientcore`. Each frame the shell sends the
//! input as a usercmd, steps the session, draws the scene and the HUD the session built, and
//! plays the sounds it queued.

mod even_clock;
mod original;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cs_assets::bsp::BspMap;
#[cfg(test)]
use cs_assets::demo_pack::{DEMO_MAP_NAME, build_instant_demo_pack};
use cs_assets::scheme::{LocalizationTable, SkyboxTextures, VguiColors};
use cs_assets::vgui_scripts::TitlesTable;
use cs_clientcore::commands::{engine_forward, goes_to_server, join_command};
use cs_clientcore::hud::{DeathNotice, HudState, VguiMenuState};
use cs_clientcore::pause::PauseNotices;
use cs_clientcore::{
    ConnState, ConsoleCommand, CrosshairBody, SoundCommand, ViewAngleUpdate, tokenize,
};
use cs_cvar::{CVarRegistry, EngineAction};
use cs_local::LocalOptions;
use cs_mod_api::{ModManifestPacket, USERMSG_MOD_MANIFEST};
use cs_mod_host::{ClientModHost, ClientModTransfer};
use cs_pm::collision::WorldCollision;
use cs_proto48::delta::GoldSrcUserCmd;
use cs_vfs::{Vfs, VfsConfig};
use glam::Vec3;
use tracing::{error, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::audio::{AudioEngine, ListenerState, VoiceGain};
use crate::session::{LocalAddress, Session, cvar_line};
use crate::win_mouse::{self, ClientArea, CursorLook};
use cs_client::camera::Camera;
use cs_client::cvar_watch::CvarWatch;
use cs_client::demo_files;
use cs_client::dev_overview::{self, OverviewInput};
use cs_client::hudtext::{
    console_message, format_message_with_titles, format_say_line, format_saytext_with_titles,
    format_screen_text,
};
use cs_client::input::{
    CmdClock, CmdParams, ConsoleRoute, FramePacer, HostState, InputActionState, KeyboardLookParams,
    MoveSpeeds, Pace, build_usercmd, effective_fps_limit, even_clock_fps_limit, frame_seconds,
    route_unknown,
};
use cs_client::local_servers::LocalServers;
use cs_client::movie::{Movie, fixed_frame_seconds};
use cs_client::own_spray;
use cs_client::pitch_drift::{DriftFrame, PitchDrift};
use cs_client::render::fog::PictureFog;
use cs_client::render::lighting::{GpuLightsUniform, TextureFilterMode};
use cs_client::render::mdl_renderer::{StudioInstance, viewmodel_transform_with_angles};
use cs_client::render::scene::ModelRegistry;
use cs_client::render::{RenderSettings, Renderer, SceneCvars, SceneDynamicData};
use cs_client::spectator_keys::{SpecKey, SpecKeys, is_duck_key};
use cs_client::ui::chat::ChatInputUi;
use cs_client::ui::console::{ConsoleRenderCtx, ConsoleUi};
use cs_client::ui::custom_radar::{Eyes, RadarMap, RadarSettings};
use cs_client::ui::double_click::set_limits;
use cs_client::ui::hud::{
    HudAnimState, HudExtrasContext, HudSprites, HudView, PickupHistory, compute_hud_visibility,
    draw_connect_message, draw_cs16_hud_with_runtime, draw_voice_speakers_retail,
};
use cs_client::ui::hud_color::{AMBER, HudColor};
use cs_client::ui::hud_extras::{
    MapScreen, MapSprites, OverviewMapTex, PausedPlaque, draw_map, draw_map_names,
};
use cs_client::ui::main_menu::{MainMenuRenderCtx, MainMenuUi, MenuBackgroundTextures};
use cs_client::ui::mod_hud::{draw_mod_approval_prompt, draw_mod_hud};
use cs_client::ui::options::{OptionsRenderCtx, OptionsUi, VideoApplyRequest};
use cs_client::ui::overlay::EngineOverlay;
use cs_client::ui::say_text::{ChatLines, HudChatEntry};
use cs_client::ui::scoreboard::{ScoreRow, ScoreboardRenderCtx, show_scoreboard_vgui};
use cs_client::ui::screen_text::center_text;
use cs_client::ui::screens::{
    Belongings, BuyClassTeamMenuUi, BuyGridCtx, BuyGridLook, BuyMenuRenderCtx, CommandMenuUi,
    DemoPlayerUi, DemoUiAction, DialogRenderCtx, DisconnectErrorDialog, GridBind, LoadingDialogUi,
    MenuWindow, MenuWindows, MotdRenderCtx, MotdVguiUi, PlayerListDialogUi, PlayerListSource,
    QuitQuestion, ServerPasswordUi, ServerWindowCtx, SpecSidebarPlayer, SpectatorMode,
    SpectatorRenderCtx, SpectatorVguiUi, VguiMenuKind, WindowKey, collect_spec_sidebar_players,
    decode_voice_ban_file, encode_voice_ban_file, end_of_connection, follow_server_windows,
    grid_bind, map_not_loaded, motd::WINDOW_BRIEFING, voice_ban_lines, window_key,
};
use cs_client::ui::server_menu::{
    draw_styled_text_menu_vgui, draw_text_menu_vgui, menu_key_enabled,
    menu_styled_lines_with_titles,
};
use cs_client::ui::vgui_assets::VguiAssetBank;
use cs_client::ui::vgui_theme::{VguiPalette, apply_vgui2_theme, paint_vgui_bevel};
use cs_client::ui::vgui2::{
    VguiRuntime, draw_tracker_text_entry_rect, fallback_text, install_scheme_fonts_into_egui,
};
use cs_client::ui::weapon_menu::{WeaponMenu, WeaponMenuStep};
use cs_client::ui::{
    CrosshairInputs, CrosshairState, FrameTelemetry, KeyDisplayState, draw_crosshair_vgui,
    draw_ljstats, draw_showkeys, draw_showpos, draw_showspeed, should_draw_dynamic_crosshair,
};
use cs_client::view::{FrameView, PlayerPose, ViewInputs, ViewStats};
use cs_client::window_events::{HeardKeys, LastCursor, always_for_egui};
use cs_clientcore::message_load::message_load_lines;
use cs_pm::collision::Hull;

const MAX_FEED: usize = 5;
/// `MOVETYPE_NOCLIP` (`const.h`).
const MOVETYPE_NOCLIP: u8 = 8;
/// Without focus retail waits up to this long for an event before it looks at the clock again.
const UNFOCUSED_WAIT: Duration = Duration::from_millis(20);
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon-64.png");

fn decode_app_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory_with_format(APP_ICON_PNG, image::ImageFormat::Png).ok()?;
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w, h, rgba.into_raw()))
}

fn load_window_icon(vfs: Option<&Vfs>) -> Option<winit::window::Icon> {
    if let Some(v) = vfs
        && let Ok(img) = cs_assets::scheme::load_image_rgba(v, "resource/game.tga")
            .or_else(|_| cs_assets::scheme::load_image_rgba(v, "game.tga"))
        && let Ok(icon) = winit::window::Icon::from_rgba(img.rgba, img.width, img.height)
    {
        return Some(icon);
    }
    let (w, h, rgba) = decode_app_icon_rgba()?;
    winit::window::Icon::from_rgba(rgba, w, h).ok()
}

pub struct LaunchConfig {
    pub gamedir: Option<PathBuf>,
    pub startup_map: Option<String>,
    pub open_console: bool,
    pub startup_exec: Vec<String>,
    pub auto_screenshot: Option<PathBuf>,
    pub startup_ui: Option<String>,
    pub headless: bool,
    pub width: u32,
    pub height: u32,
    pub wait_camera: u32,
    pub wait_seconds: Option<f32>,
    pub record_dir: Option<PathBuf>,
    pub record_frames: u32,
    pub record_fps: f32,
    /// `-fullscreen` / `-windowed`: overrides the saved `fullscreen` cvar.
    pub fullscreen: Option<bool>,
    /// `-game <name|dir>`.
    pub game: Option<String>,
    /// `-nosound`: no audio device is opened.
    pub no_sound: bool,
    /// `-freq <hz>`: fullscreen refresh rate request.
    pub freq: Option<u32>,
    /// `-dev`: `developer 1`.
    pub developer: bool,
    /// `-nomousegrab`: never confine the OS cursor to the window. Raw mouse look also leaves it
    /// visible; `m_rawinput 0` still hides it and puts it back to the centre.
    pub no_mouse_grab: bool,
    /// `-noforcemaccel` / `-noforcemspd` / `-noforcemparms`: retail flags that stop the engine
    /// from rewriting the OS pointer acceleration/speed/parameters. This client never changes
    /// the OS pointer settings, so they are accepted and recorded only.
    pub no_force_maccel: bool,
    pub no_force_mspd: bool,
    pub no_force_mparms: bool,
    /// `-nomsaa`: no anti-aliasing on the full screen, whatever `gl_msaa` says (it keeps its
    /// value). In a window the original takes four samples all the same (`hw.dll` `0x10223ff0`).
    pub no_msaa: bool,
    /// `-condebug`: everything the console says also goes to `qconsole.log`.
    pub console_file: bool,
}

impl Default for LaunchConfig {
    fn default() -> Self {
        Self {
            gamedir: None,
            startup_map: None,
            open_console: false,
            startup_exec: Vec::new(),
            auto_screenshot: None,
            startup_ui: None,
            headless: false,
            width: 1280,
            height: 720,
            wait_camera: 1,
            wait_seconds: None,
            record_dir: None,
            record_frames: 0,
            record_fps: 24.0,
            fullscreen: None,
            game: None,
            no_sound: false,
            freq: None,
            developer: false,
            no_mouse_grab: false,
            no_force_maccel: false,
            no_force_mspd: false,
            no_force_mparms: false,
            no_msaa: false,
            console_file: false,
        }
    }
}

struct WindowRuntime {
    window: Option<Arc<Window>>,
    renderer: Renderer,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    menu_background: Option<MenuBackgroundTextures>,
    brand_logo: Option<egui::TextureHandle>,
    hud_sprites: Option<HudSprites>,
    vgui_bank: VguiAssetBank,
    cursor_captured: bool,
}

/// The HUD logs the shell times itself (the state keeps no clock for them).
#[derive(Default)]
struct HudFeeds {
    deaths: Vec<(DeathNotice, f64)>,
    chat: ChatLines,
    pickups: PickupHistory,
    last_hud_resets: u32,
    center: Option<(String, f64)>,
    menu_since: Option<(f64, String)>,
    /// `CHud::m_flShotTime`: when the end-of-map `hud_takesshots` snapshot is due.
    shot_time: Option<f64>,
    shot_taken: bool,
}

impl HudFeeds {
    /// `hud_takesshots`: once the map's intermission starts, wait one second and take exactly one
    /// `snapshot` (`CHud::Think`: `m_flShotTime = time + 1.0`). Returns `true` when it is due.
    fn intermission_shot_due(&mut self, intermission: bool, enabled: bool, now: f64) -> bool {
        if !intermission {
            self.shot_time = None;
            self.shot_taken = false;
            return false;
        }
        if !enabled || self.shot_taken {
            return false;
        }
        match self.shot_time {
            None => {
                self.shot_time = Some(now + 1.0);
                false
            }
            Some(t) if now >= t => {
                self.shot_time = None;
                self.shot_taken = true;
                true
            }
            Some(_) => false,
        }
    }

    fn expire(&mut self, now: f64, feed_life: f64) {
        if feed_life <= 0.0 {
            self.deaths.clear();
        } else {
            self.deaths.retain(|(_, t)| now - t <= feed_life);
        }
    }
}

/// `qconsole.log` of `-condebug`, new at every start (`hw.dll` `0x101bbcf0`, `0x101bb9a0`).
struct ConsoleFile {
    file: std::fs::File,
    /// Lines of the console that are written.
    written: u64,
}

impl ConsoleFile {
    fn create(path: &Path) -> Option<Self> {
        let file = std::fs::File::create(path);
        let file = file
            .map_err(|e| warn!(path = %path.display(), "{e}"))
            .ok()?;
        Some(Self { file, written: 0 })
    }

    /// The file as it is, to be added to from the console's line `written` on.
    fn append(path: &Path, written: u64) -> Option<Self> {
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path);
        let file = file
            .map_err(|e| warn!(path = %path.display(), "{e}"))
            .ok()?;
        Some(Self { file, written })
    }

    fn write(&mut self, cvars: &CVarRegistry) {
        use std::io::Write;
        if self.written == cvars.log_count() {
            return;
        }
        let mut text = String::new();
        for line in cvars.log_since(self.written) {
            text += line.text.trim_end_matches('\n');
            if !line.open {
                text.push('\n');
            }
        }
        if cfg!(windows) {
            text = text.replace('\n', "\r\n");
        }
        // The game goes on without it.
        let _ = self.file.write_all(text.as_bytes());
        self.written = cvars.log_count();
    }
}

/// What `timedemo` counts: the frames after the first one and the real time they took
/// (`cls.td_startframe` and `cls.td_starttime`).
#[derive(Debug, Default, Clone, Copy)]
struct TimeDemo {
    /// The start of the first and of the newest frame.
    span: Option<(Instant, Instant)>,
    frames: u32,
}

impl TimeDemo {
    fn frame(&mut self, now: Instant) {
        match &mut self.span {
            None => self.span = Some((now, now)),
            Some((_, newest)) => {
                *newest = now;
                self.frames += 1;
            }
        }
    }

    /// The line of `CL_FinishTimeDemo` (hw.dll `0x1019ba80`).
    fn result(&self) -> String {
        let seconds = self
            .span
            .map_or(0.0, |(first, newest)| (newest - first).as_secs_f64());
        let seconds = if seconds == 0.0 { 1.0 } else { seconds };
        let fps = f64::from(self.frames) / seconds;
        format!("{} frames {seconds:5.3} seconds {fps:5.3} fps", self.frames)
    }
}

pub struct Cs16App {
    launch: LaunchConfig,
    vfs: Option<Vfs>,
    available_maps: Vec<String>,
    cvars: CVarRegistry,
    movevars_cvar_sync: cs_client::world_range::MovevarsCvarSync,
    fog_sync: cs_client::render::fog::FogSync,
    palette: VguiPalette,
    loc: Option<LocalizationTable>,
    audio: AudioEngine,
    audio_precache_warmed: bool,
    render_precache_warmed: bool,
    runtime: Option<WindowRuntime>,

    session: Session,
    camera: Camera,
    input_state: InputActionState,
    pending_impulse: u8,
    /// `g_weaponselect`: `weaponselect` of the next user command.
    pending_weaponselect: u8,
    cmd_clock: CmdClock,
    even: even_clock::EvenClock,
    mouse_sens_scale: f32,
    view_stats: ViewStats,
    /// The clock of the game at the last picture.
    drawn_at: f64,
    feeds: HudFeeds,
    cvar_watch: CvarWatch,
    /// Console lines of `cvar_watch` for the next frame.
    put_back: Vec<String>,
    hud_anim: HudAnimState,
    crosshair_state: CrosshairState,
    /// What the crosshair knows of the own player. It stays when nothing is predicted, as in a
    /// demo, and from one game to the next.
    crosshair_body: CrosshairBody,
    prev_mouse_delta: (f32, f32),
    pending_mouse_delta: (f64, f64),
    last_cursor: LastCursor,
    heard_keys: HeardKeys,
    frame_view: FrameView,
    active_backend_cvar: String,
    mod_transfer: ClientModTransfer,
    mod_host: ClientModHost,
    mounted_mod_ids: Vec<String>,

    menu_ui: MainMenuUi,
    console_ui: ConsoleUi,
    options_ui: OptionsUi,
    chat_ui: ChatInputUi,
    vgui_rt: VguiRuntime,
    buy_team_class_ui: BuyClassTeamMenuUi,
    motd_ui: MotdVguiUi,
    /// `timerefresh` while it turns the view, and when it last did.
    time_refresh: Option<(cs_clientcore::console_dumps::TimeRefresh, Instant)>,
    spectator_ui: SpectatorVguiUi,
    director_switch: cs_client::chase_camera::DirectorSwitch,
    command_menu_ui: CommandMenuUi,
    loading_ui: LoadingDialogUi,
    player_list_ui: PlayerListDialogUi,
    demo_player_ui: DemoPlayerUi,
    password_ui: ServerPasswordUi,
    disconnect_err_ui: DisconnectErrorDialog,
    /// `quit prompt` confirmation (GameUI `QuitConfirmation`).
    quit_ui: QuitQuestion,
    menu_windows: MenuWindows,
    /// `voice_ban.dt` was read into [`PlayerListDialogUi::muted_ids`].
    voice_ban_loaded: bool,
    pause_notices: PauseNotices,
    /// The demo `appenddemo` adds what is recorded to, as it was.
    append_to: Option<(PathBuf, Vec<u8>)>,
    /// The servers `slist` found.
    local_servers: LocalServers,
    /// What `commentator` set `*hltv` to.
    hltv: Option<&'static str>,
    /// `spec_scoreboard`, whole, as it was last acted on.
    spec_scoreboard_seen: i32,
    spec_keys: SpecKeys,
    /// `ServerBrowser.vdf` favourites were read into the Server Browser.
    favorites_loaded: bool,
    /// `HudState::hud_resets` already applied to the night-vision alpha (`CHudNightVision::Reset`).
    nvg_resets_seen: u32,
    weapon_menu: WeaponMenu,
    titles: TitlesTable,
    overview_tex: Option<OverviewMapTex>,
    radar_map: RadarMap,
    /// The map whose overview file `map_spec` holds; the map camera started from it.
    map_spec_name: String,
    map_spec: cs_assets::vgui_scripts::OverviewSpec,
    map_sprites: Option<MapSprites>,
    /// `gfx.wad`'s `PAUSED` picture: not tried yet / tried and absent / loaded.
    paused_plaque: Option<Option<PausedPlaque>>,
    room_cvars: crate::audio::room_fx::RoomCvars,
    was_in_game: bool,
    /// The map of the player's own server and its number, as in the last frame.
    own_server_map: Option<u32>,
    /// The server's word on `sv_cheats` as it was in the last frame.
    server_cheats: Option<bool>,
    overview_map_name: String,
    scoreboard_toggled: bool,
    /// The held key of the scoreboard hides the server's window.
    scores_over_window: bool,
    /// `CAM_Think` state (`thirdperson` / `firstperson`).
    third_cam: cs_clientcore::camera::CameraState,
    startup_ui_applied: bool,
    in_game_frames: u64,

    start_time: Instant,
    last_frame: Instant,
    pacer: FramePacer,
    /// Mouse look from the OS cursor (`m_rawinput 0`), where the platform has it.
    cursor_look: Option<CursorLook>,
    /// Focus and place of a window the test only pretends to have.
    #[cfg(test)]
    fake_window: Option<(bool, ClientArea)>,
    /// Set when the pacer let a frame start; the redraw that follows renders it.
    frame_due: Option<Instant>,
    frame_count: u64,
    pending_screenshot: Option<PathBuf>,
    /// `startmovie` is running: every frame goes to a picture.
    movie: Option<Movie>,
    /// How far `host_framerate` has moved the game's clock away from the real one.
    clock_shift: f64,
    /// The size of the window outside of fullscreen, and the scale of the screen it had it on.
    window_px: PhysicalSize<u32>,
    window_scale: f64,
    exit_after_screenshot: bool,
    recorded_frames: u32,
    headless_fixed_dt: Option<f32>,
    headless_time_sec: f32,
    headless_camera_override: Option<Camera>,
    config_path: PathBuf,
    recording_demo: Option<String>,
    /// `dem_forcehltv`: the next demo loads in HLTV (spectator) mode.
    demo_force_hltv: bool,
    pending_rcon: Option<PendingRcon>,
    last_connect_addr: Option<String>,
    demo_playlist: Vec<String>,
    demo_playlist_idx: usize,
    last_demo: Option<String>,
    timedemo: Option<TimeDemo>,
    overlay: EngineOverlay,
    console_file: Option<ConsoleFile>,
    /// Forward, side and up move the mouse adds to the next usercmd (`+strafe`, `-mlook`).
    mouse_move: Vec3,
    /// The view's way back to level without mouse look.
    pitch_drift: PitchDrift,
    /// The moves of the last command (forward, side, up).
    last_move: Vec3,
    last_buttons: u16,
    dev_overview: Option<cs_client::dev_overview::DevOverview>,
    /// The view angles of the last command sent alive.
    alive_angles: Option<Vec3>,
    voice_player_scales: [f32; 32],
    lj_tracker: cs_pm::ljstats::JumpTracker,
    last_ljstats: Option<(f64, cs_pm::ljstats::JumpStats)>,
    setup_gamedir_input: String,
    setup_error: Option<String>,
}

struct PendingRcon {
    socket: std::net::UdpSocket,
    target: std::net::SocketAddr,
    client: cs_clientcore::RconClient,
    deadline: std::time::Instant,
}

impl Cs16App {
    pub fn new(launch: LaunchConfig) -> Self {
        let mut cvars = CVarRegistry::new_with_defaults();
        cs_client::ui::bot_page::remember(&mut cvars);
        crate::steam_language::use_as_default(&mut cvars);
        let config_path = PathBuf::from("config.cfg");
        // `+cl_language NAME` has to be known before the files of the language are mounted.
        let launch_language = launch.startup_exec.iter().rev().find_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            name.eq_ignore_ascii_case("cl_language")
                .then(|| words.next())?
                .map(|value| value.trim_matches('"').to_ascii_lowercase())
        });

        let mut local_config_is_v1_modern = false;
        if let Ok(cfg_text) = std::fs::read_to_string(&config_path) {
            local_config_is_v1_modern = cfg_text.contains("r_fsr");
            let _ = cvars.execute_script(&cfg_text);
            cvars.clear_dirty();
        }
        if let Some(language) = &launch_language {
            cvars.set("cl_language", language);
        }

        let vfs_cfg = VfsConfig {
            enable_hd_models: cvars.get_bool("cl_hd_models"),
            enable_downloads: true,
            language: Some(cvars.get_str("cl_language").to_string()),
            ..VfsConfig::default()
        };

        let initial_setup_dir = launch
            .gamedir
            .as_ref()
            .map(|p| p.display().to_string())
            .or_else(|| std::env::var("CS16_GAMEDIR").ok())
            .unwrap_or_default();
        let (mut vfs, mut available_maps, mut palette, mut loc, setup_error) =
            match Vfs::discover(launch.gamedir.as_deref(), vfs_cfg) {
                Ok(vfs) => {
                    let maps = vfs.list_maps();
                    let colors = VguiColors::load(&vfs);
                    cvars.info(format!(
                        "Mounted GoldSrc assets from: {}",
                        vfs.root().display()
                    ));
                    cvars.info(format!(
                        "Indexed {} files ({} maps). Click New Game or type `map de_dust2`.",
                        vfs.file_count(),
                        maps.len()
                    ));
                    let lang = cvars.get_str("cl_language").to_string();
                    let loc = LocalizationTable::load_language(&vfs, &lang);
                    (Some(vfs), maps, VguiPalette::from(colors), Some(loc), None)
                }
                Err(err) => {
                    let msg = format!("{err}");
                    cvars.error(&msg);
                    warn!("{msg}");
                    (
                        None,
                        Vec::new(),
                        VguiPalette::from(VguiColors::default()),
                        None,
                        Some(msg),
                    )
                }
            };

        // `-game <mod>`: switch the mounted game directory (`<root>/<mod>`), then re-read what
        // depends on it. A path given to `-game` was already taken as the root directory.
        if let (Some(v), Some(game)) = (vfs.as_mut(), launch.game.as_deref())
            && !Path::new(game).is_dir()
        {
            match v.set_game_dir(game) {
                Ok(()) => {
                    available_maps = v.list_maps();
                    palette = VguiPalette::from(VguiColors::load(v));
                    loc = Some(LocalizationTable::load_language(
                        v,
                        cvars.get_str("cl_language"),
                    ));
                    cvars.info(format!("Game directory: {game}"));
                }
                Err(e) => cvars.warn(format!("-game {game}: {e}; staying in {}", v.game_dir())),
            }
        }

        if let Some(vfs) = &mut vfs
            && let Ok(wad) = std::fs::read(config_path.with_file_name(own_spray::FILE))
        {
            own_spray::mount(vfs, wad);
        }

        let mut console_ui = ConsoleUi::default();
        if launch.open_console {
            console_ui.open();
        }

        // Execute authentic GoldSrc startup config chain (`valve.rc` -> `config.cfg` ->
        // `autoexec.cfg` -> `userconfig.cfg`) from VFS + user config path, recursively
        // processing `EngineAction::ExecFile`.
        exec_startup_config_chain(&mut cvars, vfs.as_ref(), &config_path);
        migrate_legacy_r_refdll(&mut cvars, local_config_is_v1_modern);
        // Retail command-line flags override what `config.cfg` restored.
        if let Some(language) = &launch_language {
            cvars.set("cl_language", language);
        }
        if let Some(fullscreen) = launch.fullscreen {
            cvars.set("fullscreen", if fullscreen { "1" } else { "0" });
        }
        if launch.developer {
            cvars.set("developer", "1");
        }

        cvars.clear_dirty();

        let mut menu_ui = MainMenuUi::default();
        let mut options_ui = OptionsUi::default();
        let mut vgui_rt = VguiRuntime::new();
        let mut spectator_ui = SpectatorVguiUi::default();
        let mut command_menu_ui = CommandMenuUi::default();
        let mut titles = TitlesTable::default();
        if let Some(v) = &vfs {
            let lang = cvars.get_str("cl_language").to_string();
            menu_ui.load_resources(v, &lang);
            options_ui.load_resources(v);
            vgui_rt.load_scheme_fonts(v);
            spectator_ui.load_assets(v);
            command_menu_ui.load_from_vfs(v);
            titles = TitlesTable::load(v);
        }

        let mut audio = if launch.no_sound {
            AudioEngine::new_muted()
        } else {
            AudioEngine::new()
        };
        if let Some(v) = &vfs {
            audio.load_sentences(v);
        }

        let now = Instant::now();
        let console_file = (launch.console_file)
            .then(|| ConsoleFile::create(Path::new("qconsole.log")))
            .flatten();
        let exit_after_screenshot = launch.auto_screenshot.is_some();
        let active_backend_cvar = cvars.get_str("r_refdll").to_ascii_lowercase();
        let window_px = PhysicalSize::new(launch.width, launch.height);
        Self {
            launch,
            vfs,
            available_maps,
            cvars,
            movevars_cvar_sync: Default::default(),
            fog_sync: cs_client::render::fog::FogSync::default(),
            palette,
            loc,
            audio,
            audio_precache_warmed: false,
            render_precache_warmed: false,
            runtime: None,
            session: Session::none(),
            camera: Camera::default(),
            input_state: InputActionState::default(),
            pending_impulse: 0,
            pending_weaponselect: 0,
            cmd_clock: CmdClock::default(),
            even: even_clock::EvenClock::default(),
            mouse_sens_scale: 1.0,
            view_stats: ViewStats::default(),
            drawn_at: 0.0,
            feeds: HudFeeds::default(),
            cvar_watch: CvarWatch::default(),
            put_back: Vec::new(),
            hud_anim: HudAnimState::default(),
            crosshair_state: CrosshairState::default(),
            crosshair_body: CrosshairBody::default(),
            prev_mouse_delta: (0.0, 0.0),
            pending_mouse_delta: (0.0, 0.0),
            last_cursor: LastCursor::default(),
            heard_keys: HeardKeys::default(),
            frame_view: FrameView::default(),
            active_backend_cvar,
            mod_transfer: ClientModTransfer::default(),
            mod_host: ClientModHost::new(),
            mounted_mod_ids: Vec::new(),
            menu_ui,
            console_ui,
            options_ui,
            chat_ui: ChatInputUi::default(),
            vgui_rt,
            buy_team_class_ui: BuyClassTeamMenuUi::default(),
            motd_ui: MotdVguiUi::default(),
            time_refresh: None,
            spectator_ui,
            director_switch: Default::default(),
            command_menu_ui,
            loading_ui: LoadingDialogUi::default(),
            player_list_ui: PlayerListDialogUi::default(),
            demo_player_ui: DemoPlayerUi::default(),
            password_ui: ServerPasswordUi::default(),
            disconnect_err_ui: DisconnectErrorDialog::default(),
            quit_ui: QuitQuestion::default(),
            menu_windows: MenuWindows::default(),
            voice_ban_loaded: false,
            pause_notices: PauseNotices::default(),
            append_to: None,
            local_servers: LocalServers::default(),
            hltv: None,
            spec_scoreboard_seen: 0,
            spec_keys: SpecKeys::default(),
            favorites_loaded: false,
            nvg_resets_seen: 0,
            weapon_menu: WeaponMenu::default(),
            titles,
            overview_tex: None,
            radar_map: RadarMap::default(),
            map_spec_name: String::new(),
            map_spec: cs_assets::vgui_scripts::OverviewSpec::parse(""),
            map_sprites: None,
            paused_plaque: None,
            room_cvars: Default::default(),
            was_in_game: false,
            own_server_map: None,
            server_cheats: None,
            overview_map_name: String::new(),
            scoreboard_toggled: false,
            scores_over_window: false,
            third_cam: cs_clientcore::camera::CameraState::default(),
            startup_ui_applied: false,
            in_game_frames: 0,
            start_time: now,
            last_frame: now,
            pacer: FramePacer::new(now),
            cursor_look: win_mouse::system_cursor(),
            #[cfg(test)]
            fake_window: None,
            frame_due: None,
            frame_count: 0,
            pending_screenshot: None,
            movie: None,
            clock_shift: 0.0,
            window_px,
            window_scale: 0.0,
            exit_after_screenshot,
            recorded_frames: 0,
            headless_fixed_dt: None,
            headless_time_sec: 0.0,
            headless_camera_override: None,
            config_path,
            recording_demo: None,
            demo_force_hltv: false,
            pending_rcon: None,
            last_connect_addr: None,
            demo_playlist: Vec::new(),
            demo_playlist_idx: 0,
            last_demo: None,
            timedemo: None,
            overlay: EngineOverlay::default(),
            console_file,
            mouse_move: Vec3::ZERO,
            pitch_drift: PitchDrift::default(),
            last_move: Vec3::ZERO,
            last_buttons: 0,
            dev_overview: None,
            alive_angles: None,
            voice_player_scales: [1.0; 32],
            lj_tracker: cs_pm::ljstats::JumpTracker::default(),
            last_ljstats: None,
            setup_gamedir_input: initial_setup_dir,
            setup_error,
        }
    }

    fn mount_gamedir(&mut self, dir: &Path) -> Result<(), String> {
        let vfs_cfg = VfsConfig {
            enable_hd_models: self.cvars.get_bool("cl_hd_models"),
            enable_downloads: true,
            language: Some(self.cvars.get_str("cl_language").to_string()),
            ..VfsConfig::default()
        };
        let mut vfs = Vfs::discover(Some(dir), vfs_cfg).map_err(|e| format!("{e}"))?;
        if let Ok(wad) = std::fs::read(self.own_spray_path()) {
            own_spray::mount(&mut vfs, wad);
        }
        let maps = vfs.list_maps();
        let colors = VguiColors::load(&vfs);
        let palette = VguiPalette::from(colors);
        let lang = self.cvars.get_str("cl_language").to_string();
        let loc = LocalizationTable::load_language(&vfs, &lang);

        self.menu_ui.load_resources(&vfs, &lang);
        self.options_ui.load_resources(&vfs);
        self.vgui_rt.invalidate_cache();
        self.vgui_rt.load_scheme_fonts(&vfs);
        self.spectator_ui.load_assets(&vfs);
        self.command_menu_ui.load_from_vfs(&vfs);
        self.titles = TitlesTable::load(&vfs);
        self.audio.load_sentences(&vfs);

        if let Some(rt) = &mut self.runtime {
            apply_vgui2_theme(&rt.egui_ctx, palette);
            install_scheme_fonts_into_egui(&rt.egui_ctx, &vfs, &self.vgui_rt.scheme_fonts);
            let hd_bg = self.cvars.get_str("hd_background").trim() == "1";
            rt.menu_background = MenuBackgroundTextures::load(&rt.egui_ctx, &vfs, hd_bg);
            rt.hud_sprites = Some(HudSprites::load(&rt.egui_ctx, &vfs));
            rt.vgui_bank = VguiAssetBank::load(&rt.egui_ctx, Some(&vfs));
        }

        self.cvars.info(format!(
            "Mounted GoldSrc assets from: {} ({} files, {} maps)",
            vfs.root().display(),
            vfs.file_count(),
            maps.len()
        ));
        self.vfs = Some(vfs);
        self.available_maps = maps;
        self.palette = palette;
        self.loc = Some(loc);
        self.setup_error = None;
        Ok(())
    }

    /// `g_iTeamNumber`: 1 = T, 2 = CT, 0 otherwise.
    fn local_team_number(&self) -> i32 {
        let Some(slot1) = self.session.local_slot().map(|s| s.saturating_add(1)) else {
            return 0;
        };
        self.session
            .with_hud(|h| {
                h.players.get(&slot1).map_or(0, |p| match p.team.as_str() {
                    "TERRORIST" => 1,
                    "CT" => 2,
                    _ => 0,
                })
            })
            .unwrap_or(0)
    }

    /// Whose radar a spectator gets. None with the little picture, which is a map itself.
    fn radar_watches(&self, view: &FrameView) -> Option<PlayerPose> {
        view.watched.filter(|_| self.cvars.get_i32("spec_pip") == 0)
    }

    fn spec_state(&self) -> cs_client::spectator_inset::SpecState {
        cs_client::spectator_inset::SpecState {
            // `g_iUser1`: 0 while playing.
            main_mode: self.frame_view.observer_mode,
            pip: self.cvars.get_i32("spec_pip"),
            intermission: self.session.with_hud(|h| h.intermission) == Some(true),
        }
    }

    /// A movement key of a spectator goes down (`HandleButtonsDown`).
    fn spectator_key(&mut self, name: &str) {
        let watching = self.session.watches_hltv();
        let usable = watching || !self.session.is_demo();
        let Some(key) = SpecKey::from_action(name).filter(|_| usable) else {
            return;
        };
        let (state, now) = (self.spec_state(), self.host_seconds());
        let Some(press) = self.spec_keys.press(key, state, now) else {
            return;
        };
        if press.opens_menu && !self.spectator_ui.menu_visible {
            self.spectator_ui.menu_visible = true;
            self.sync_cursor_capture();
        }
        match cs_client::spectator_keys::watcher_key(key, state.main_mode) {
            Some(("specmode", main)) if watching => self.spec_set_modes(main, press.pip),
            Some((follow, back)) if watching => {
                self.session.send_stringcmd(&format!("{follow} {back}"));
                self.cvars.set("spec_autodirector_internal", "0");
            }
            _ => self.spec_set_modes(-1, press.pip),
        }
        if press.moves_map {
            self.session.view.map_camera.press(key);
        }
    }

    /// The open menu of a spectator has the keys.
    fn spectator_menu_on_top(&self) -> bool {
        self.spectator_ui.menu_visible && self.is_in_game() && !self.any_modal_open()
    }

    /// `spec_mode <Main Mode> [<Inset Mode>]` (`client.dll` `0x10058380` -> `SetModes`).
    fn spec_mode_command(&mut self, args: &[String]) {
        use cs_client::spectator_inset::{SPEC_MODE_USAGE, SpecModeRequest, parse_spec_mode};
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        match parse_spec_mode(&refs, self.cvars.get_i32("spec_pip")) {
            SpecModeRequest::Usage => self.cvars.info(SPEC_MODE_USAGE),
            SpecModeRequest::Ignored => {}
            SpecModeRequest::Set { main, inset } => self.spec_set_modes(main, inset),
        }
    }

    /// `spec_toggleinset` (`0x100586c0`).
    fn spec_toggle_inset(&mut self) {
        let st = self.spec_state();
        let next = cs_client::spectator_inset::toggle_inset(st.main_mode, st.pip);
        self.spec_set_modes(-1, next);
    }

    /// `CHudSpectator::SetModes` (`0x10057ef0`): stores `spec_pip`, validates the main mode and asks
    /// the server for it with `specmode N` when it changes.
    fn spec_set_modes(&mut self, main: i32, inset: i32) {
        let out = cs_client::spectator_inset::set_modes(self.spec_state(), main, inset);
        self.spec_apply_modes(out);
    }

    /// `CHudSpectator::Reset`, once for every one the server caused.
    fn spec_run_resets(&mut self) {
        for main_mode in self.session.take_spectator_resets() {
            let state = cs_client::spectator_inset::SpecState {
                main_mode,
                ..self.spec_state()
            };
            let saved = self.cvars.get_f32("spec_mode_internal");
            self.spec_apply_modes(cs_client::spectator_inset::reset_modes(state, saved));
        }
    }

    fn spec_apply_modes(&mut self, out: cs_client::spectator_inset::SetModesOutcome) {
        self.cvars.set("spec_pip", out.pip.to_string());
        if out.invalid {
            self.cvars
                .info(cs_client::spectator_inset::INVALID_MODE_MSG);
        } else if let Some(mode) = out.new_main {
            self.spectator_ui.mode = SpectatorMode::from_i32(mode);
            if out.stop_director {
                self.cvars.set("spec_autodirector_internal", "0");
            }
            self.session.send_stringcmd(&format!("specmode {mode}"));
        } else {
            self.spectator_ui.fill_again();
        }
    }

    /// `CHud::Redraw` (client.dll `0x10053e80`): a changed `spec_scoreboard` runs `togglescores`.
    fn check_spec_scoreboard(&mut self) {
        let value = self.cvars.get_f32("spec_scoreboard");
        if self.is_in_game() && value != self.spec_scoreboard_seen as f32 {
            let _ = self.process_actions(vec![EngineAction::ToggleScores], None);
            self.spec_scoreboard_seen = value as i32;
        }
    }

    /// The auto director part of `CHudSpectator::Draw` (`0x100552d0`), and `ADStop` (`0x10052f50`).
    fn spec_check_director(&mut self) {
        let stopped = self
            .session
            .with_hud_mut(|h| std::mem::take(&mut h.director_stopped));
        if stopped == Some(true) {
            self.cvars.set("spec_autodirector_internal", "0");
        }
        let mode = self.frame_view.observer_mode;
        let saved = self.cvars.get_f32("spec_mode_internal");
        if let Some(mode) = cs_client::spectator_inset::mode_to_save(mode, saved) {
            self.cvars.set("spec_mode_internal", mode.to_string());
        }
        let on = self.cvars.get_f32("spec_autodirector_internal");
        let Some(change) = self.director_switch.check(mode, on) else {
            return;
        };
        if self.is_in_game() {
            self.session.send_stringcmd(&change.command);
        }
        if let Some(mode) = change.mode {
            self.spec_set_modes(mode, -1);
        }
    }

    /// Per-frame `CHudSpectator::CheckSettings`: keeps `spec_pip` legal for the main view and shows
    /// `#Spec_No_PIP` when a team player in in-eye mode asks for the inset.
    fn spec_check_inset(&mut self, now: f64) {
        let main_mode = self.frame_view.observer_mode;
        self.cvars.set_watched_player(self.frame_view.last_player);
        if self.frame_view.alive || main_mode == 0 {
            return;
        }
        let pip = self.cvars.get_i32("spec_pip");
        let out =
            cs_client::spectator_inset::check_settings(cs_client::spectator_inset::CheckInput {
                main_mode,
                pip,
                intermission: false,
                team: self.local_team_number(),
            });
        if out.pip != pip {
            self.cvars.set("spec_pip", out.pip.to_string());
        }
        if out.no_pip_message {
            let text =
                format_screen_text("#Spec_No_PIP", &[], self.loc.as_ref(), Some(&self.titles));
            self.feeds.center = Some((text, now));
        }
    }

    fn is_in_game(&self) -> bool {
        self.session.in_game()
    }

    /// Prints a multi-line engine message as one console warning per line.
    fn warn_lines(&mut self, text: &str) {
        for line in text.lines() {
            self.cvars.warn(line);
        }
    }

    fn issue_rcon_command(&mut self, args: &[String]) {
        use std::net::ToSocketAddrs;
        // hw.dll `CL_Rcon_f` order and texts: password first, then an empty `Cmd_Args`.
        let password = self.cvars.get_str("rcon_password").to_string();
        if password.is_empty() {
            self.warn_lines("You must set 'rcon_password' before\nissuing an rcon command.\n");
            return;
        }
        if args.iter().all(|a| a.trim().is_empty()) {
            self.warn_lines("Rcon:  Empty rcon string\n");
            return;
        }
        let raw_addr = self.cvars.get_str("rcon_address").trim().to_string();
        let target = if !raw_addr.is_empty() {
            let with_port = if raw_addr.contains(':') {
                raw_addr
            } else {
                let port = self.cvars.get_str("rcon_port").trim();
                let port = if port.is_empty() { "27015" } else { port };
                format!("{raw_addr}:{port}")
            };
            match with_port
                .to_socket_addrs()
                .ok()
                .and_then(|mut it| it.find(std::net::SocketAddr::is_ipv4))
            {
                Some(sa) => sa,
                None => {
                    self.warn_lines(&format!("Unable to resolve rcon address {with_port}\n"));
                    return;
                }
            }
        } else if let Some(sa) = self.session.remote_udp_addr() {
            sa
        } else {
            self.warn_lines(
                "You must either be connected,\nor set the 'rcon_address' cvar\nto issue rcon commands\n",
            );
            return;
        };
        let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") else {
            self.cvars.warn("rcon: failed to bind UDP socket");
            return;
        };
        let _ = socket.set_nonblocking(true);
        let mut client = cs_clientcore::RconClient::new();
        let pkt = client.start_command(&password, &args.join(" "));
        let _ = socket.send_to(&pkt, target);
        self.pending_rcon = Some(PendingRcon {
            socket,
            target,
            client,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(3),
        });
    }

    fn poll_rcon(&mut self) {
        let Some(mut pending) = self.pending_rcon.take() else {
            return;
        };
        let mut buf = [0u8; 4096];
        while let Ok((len, from)) = pending.socket.recv_from(&mut buf) {
            if from != pending.target {
                continue;
            }
            if let Some(reply_pkt) = pending.client.on_datagram(&buf[..len]) {
                let _ = pending.socket.send_to(&reply_pkt, pending.target);
            }
        }
        for line in pending.client.take_lines() {
            self.cvars.info(line);
        }
        if std::time::Instant::now() < pending.deadline {
            self.pending_rcon = Some(pending);
        } else if let Some(tail) = pending.client.flush_partial_line() {
            self.cvars.info(tail);
        }
    }

    fn any_modal_open(&self) -> bool {
        self.menu_ui.visible
            || self.console_ui.open
            || self.chat_ui.open
            || self.server_window_open()
            || self.command_menu_ui.open
            || !self.mod_transfer.pending_approvals().is_empty()
    }

    /// The scoreboard takes the place of the server's window while its key is held.
    fn server_window_hidden(&self) -> bool {
        self.scores_over_window && self.input_state.active_actions.contains("showscores")
    }

    /// A window of the server is in the picture: a menu, the message of the day or a text.
    fn server_window_open(&self) -> bool {
        (self.motd_ui.open || self.buy_team_class_ui.is_open())
            && !self.menu_ui.visible
            && !self.server_window_hidden()
    }

    /// The buy menu of `cl_buymenu_style 1` is open and has the keys.
    fn buy_grid_on_top(&self) -> bool {
        self.cvars.get_i32("cl_buymenu_style") == 1
            && self.buy_team_class_ui.is_buy_menu()
            && !self.motd_ui.open
            && self.server_window_has_keys()
    }

    /// Nothing covers the window of the server, so it has the keys.
    fn server_window_has_keys(&self) -> bool {
        self.server_window_open() && !self.dialog_has_keys()
    }

    /// A window of the game menu is in the picture. An open one is hidden while the menu is.
    fn menu_window_shown(&self, window: MenuWindow) -> bool {
        let open = match window {
            MenuWindow::Console => return self.console_ui.open,
            MenuWindow::Options => self.options_ui.open,
            MenuWindow::PlayerList => self.player_list_ui.open,
            MenuWindow::DemoPlayer => self.demo_player_ui.open,
            MenuWindow::Password => self.password_ui.open,
            MenuWindow::DisconnectError => self.disconnect_err_ui.open,
            MenuWindow::QuitPrompt => self.quit_ui.open,
            MenuWindow::NewGame => self.menu_ui.new_game_open,
            MenuWindow::FindServers => self.menu_ui.find_servers_open,
        };
        open && self.menu_ui.visible
    }

    fn close_menu_window(&mut self, window: MenuWindow) {
        match window {
            MenuWindow::Console => self.console_ui.close(),
            MenuWindow::Options => self.options_ui.close_front(&mut self.cvars),
            MenuWindow::PlayerList => self.player_list_ui.open = false,
            MenuWindow::DemoPlayer => self.demo_player_ui.open = false,
            MenuWindow::Password => self.password_ui.open = false,
            MenuWindow::DisconnectError => self.disconnect_err_ui.open = false,
            MenuWindow::QuitPrompt => self.quit_ui.open = false,
            MenuWindow::NewGame => self.menu_ui.new_game_open = false,
            MenuWindow::FindServers => self.menu_ui.find_servers_open = false,
        }
    }

    /// The menu goes with the console and takes its windows along (hw.dll 0x1022c0a0), but only
    /// over a game. What is open is there again with the next menu.
    fn hide_game_ui(&mut self) {
        if self.session.is_active() {
            self.console_ui.hide();
            self.menu_ui.visible = false;
        }
    }

    /// `toggleconsole`: the console comes with the game menu and goes alone (hw.dll 0x101bc360).
    fn toggle_console(&mut self) {
        if self.console_ui.open {
            self.console_ui.hide();
        } else {
            self.menu_ui.visible |= self.session.is_active();
            self.console_ui.open();
        }
    }

    /// The console's key: inside the console it closes the menu, too.
    fn console_key(&mut self) {
        if self.console_ui.open {
            self.console_ui.close_by_its_key();
            self.hide_game_ui();
        } else {
            self.toggle_console();
        }
    }

    /// A window in front of the game and its menu has the keys.
    fn dialog_has_keys(&self) -> bool {
        // The menu itself knows of its other two.
        let windows = [
            MenuWindow::Console,
            MenuWindow::Options,
            MenuWindow::PlayerList,
            MenuWindow::DemoPlayer,
            MenuWindow::Password,
            MenuWindow::DisconnectError,
            MenuWindow::QuitPrompt,
        ];
        self.chat_ui.open
            || self.loading_ui.visible
            || windows
                .into_iter()
                .any(|window| self.menu_window_shown(window))
    }

    fn server_window_takes_key(
        &mut self,
        key_name: &str,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        let bind = self.cvars.bind_for_key(key_name);
        match window_key(&self.motd_ui, &self.buy_team_class_ui, key_name, bind) {
            None => return false,
            Some(WindowKey::Nothing) => {}
            Some(WindowKey::Scores) => {
                if !self.scoreboard_toggled && !self.hud_intermission() {
                    self.scores_over_window = true;
                    self.input_state.flow.key(key_name, true, false);
                    self.handle_bound_key(key_name, true, event_loop);
                    self.sync_cursor_capture();
                }
            }
            Some(WindowKey::Command(command)) => {
                self.session.send_stringcmd(&engine_forward(command));
                self.close_open_window();
            }
        }
        true
    }

    /// The window that is open closes, and the next one opens.
    fn close_open_window(&mut self) {
        self.motd_ui.close(None);
        self.buy_team_class_ui.close();
        self.session.with_hud_mut(|h| h.close_vgui_menu());
    }

    /// Every window of the server closes, and its text menu.
    fn close_server_windows(&mut self) {
        self.motd_ui.close(None);
        self.buy_team_class_ui.close();
        self.session.with_hud_mut(|h| {
            h.close_vgui_menus();
            h.menu = None;
        });
    }

    /// The keys bound to buying work while the grid is open, and the one of `buy` closes it.
    fn buy_grid_takes_key(
        &mut self,
        key_name: &str,
        repeat: bool,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        match self.cvars.bind_for_key(key_name).and_then(grid_bind) {
            Some(_) if repeat => true,
            Some(GridBind::Close) => {
                self.buy_team_class_ui.close();
                self.session.with_hud_mut(|h| h.close_vgui_menu());
                self.sync_cursor_capture();
                true
            }
            Some(GridBind::Equipment) => {
                let is_ct = self.local_is_ct();
                self.buy_team_class_ui
                    .open_kind(VguiMenuKind::BuyEquipment, is_ct);
                true
            }
            Some(GridBind::Run) => self.handle_bound_key(key_name, true, event_loop),
            None => false,
        }
    }

    fn tell_egui(&mut self, event: &WindowEvent) {
        if let Some(rt) = &mut self.runtime
            && let (Some(state), Some(win)) = (&mut rt.egui_state, &rt.window)
        {
            let heard = self.heard_keys.hear(event);
            // The original reacts to the keyboard's repeats, but the numbers of this menu buy.
            let own_menu = self.cvars.get_i32("cl_buymenu_style") == 1;
            if heard || !own_menu || !self.buy_team_class_ui.is_open() {
                let _ = self.last_cursor.feed(state, win, event);
            }
        }
    }

    fn local_is_ct(&self) -> bool {
        self.session.local_slot().is_some_and(|slot| {
            let ct = |h: &HudState| h.players.get(&(slot + 1)).is_some_and(|p| p.team == "CT");
            self.session.with_hud(ct).unwrap_or(false)
        })
    }

    fn wants_mouse_capture(&self) -> bool {
        self.is_in_game() && !self.any_modal_open() && !self.spectator_ui.menu_visible
    }

    /// `snapshot` / `screenshot` (F5): the next free `<map>NNNN.bmp` in the game directory
    /// (retail `hw.dll` `"%s%04d.bmp"`), or the explicit path the command was given.
    fn queue_snapshot(&mut self, custom_path: Option<String>) {
        if let Some(path) = custom_path {
            self.cvars.info(format!("Wrote {path}"));
            self.pending_screenshot = Some(PathBuf::from(path));
            return;
        }
        let map = self.session.loaded_map().unwrap_or("Snapshot");
        self.pending_screenshot = next_snapshot_path(&self.picture_dir(), map);
        if self.pending_screenshot.is_none() {
            self.cvars.info("Unable to take a screenshot.");
        }
    }

    /// Where `snapshot` and `startmovie` write: the game directory.
    fn picture_dir(&self) -> PathBuf {
        self.vfs
            .as_ref()
            .map(|v| v.root().join("cstrike"))
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// `startmovie <filename> <fps>`. The original also saves the frame already on screen as
    /// number 1; here number 1 is the frame about to be drawn.
    fn start_movie(&mut self, name: &str, fps: f32) {
        if !self.session.is_demo() {
            self.cvars
                .info("startmovie only allowed during demo playback.");
            return;
        }
        let Some(movie) = Movie::start(name) else {
            self.cvars.info(format!(
                "Couldn't open {name} (contains illegal characters)."
            ));
            return;
        };
        self.movie = Some(movie);
        self.cvars.set("host_framerate", (1.0 / fps).to_string());
        self.cvars.info("Started recording movie...");
    }

    /// `endmovie`.
    fn end_movie(&mut self) {
        if self.movie.take().is_none() {
            self.cvars.info("No movie started.");
            return;
        }
        self.cvars.set("host_framerate", "0");
        self.cvars.info("Stopped recording movie...");
    }

    /// The frame time `host_framerate` asks for, if it applies now.
    fn fixed_frame_seconds(&self) -> Option<f64> {
        fixed_frame_seconds(
            self.cvars.get_f32("host_framerate"),
            self.timescale(),
            self.session.max_clients(),
            self.session.is_demo(),
        )
    }

    /// The game's clock at the current frame, in seconds since the start.
    fn host_seconds(&self) -> f64 {
        let real = self.last_frame.saturating_duration_since(self.start_time);
        real.as_secs_f64() + self.clock_shift
    }

    /// Lets go of the mouse as soon as a menu, another program or `m_rawinput` asks for it.
    /// Taking it is left to [`Self::take_cursor`].
    fn sync_cursor_capture(&mut self) {
        let mut want = self.wants_mouse_capture();
        let window = self.mouse_window();
        let use_cursor = self.cursor_look_selected();
        let Some(rt) = &mut self.runtime else {
            return;
        };
        let Some((focused, _)) = window else {
            rt.cursor_captured = want;
            return;
        };
        // Never hold the cursor while another program has the focus.
        if self.cursor_look.is_some() && !focused {
            want = false;
        }
        let by_cursor = self
            .cursor_look
            .as_ref()
            .is_some_and(CursorLook::is_captured);
        if rt.cursor_captured && (!want || by_cursor != use_cursor) {
            self.release_cursor();
            self.pending_mouse_delta = (0.0, 0.0);
        }
    }

    /// Takes the mouse for the game, or keeps hold of it. Only [`Self::after_events`] may call
    /// this: while the title bar or a border is dragged, frames still run inside the loop of
    /// Windows, and moving the cursor there would drag the window along.
    fn take_cursor(&mut self) {
        self.sync_cursor_capture();
        let Some((focused, area)) = self.mouse_window() else {
            return;
        };
        if !self.wants_mouse_capture() || (self.cursor_look.is_some() && !focused) {
            return;
        }
        let Some(rt) = &mut self.runtime else {
            return;
        };
        let first = !rt.cursor_captured;
        let win = rt.window.as_deref();
        let no_grab = self.launch.no_mouse_grab;
        if self.cursor_look.is_some() && !self.cvars.get_bool("m_rawinput") {
            let (Some(look), Some(area)) = (&mut self.cursor_look, area) else {
                return;
            };
            if first && let Some(win) = win {
                // winit's own grab would clip the hidden cursor to one pixel.
                let _ = win.set_cursor_grab(CursorGrabMode::None);
                win.set_cursor_visible(false);
            }
            look.hold(area, !no_grab && self.cvars.get_bool("cl_mousegrab"));
            rt.cursor_captured = true;
        } else if first {
            // `-nomousegrab`: raw mouse look keeps working but the OS cursor is neither
            // locked nor hidden.
            let grabbed = no_grab
                || win.is_none_or(|win| {
                    win.set_cursor_grab(CursorGrabMode::Locked)
                        .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined))
                        .is_ok()
                });
            if grabbed {
                if !no_grab && let Some(win) = win {
                    win.set_cursor_visible(false);
                }
                rt.cursor_captured = true;
            }
        }
    }

    /// Whether the window has the focus, and its client area on the screen unless it is empty.
    fn mouse_window(&self) -> Option<(bool, Option<ClientArea>)> {
        #[cfg(test)]
        if let Some((focused, area)) = self.fake_window {
            return Some((focused, Some(area)));
        }
        let win = self.runtime.as_ref()?.window.as_ref()?;
        let size = win.inner_size();
        let area = win
            .inner_position()
            .ok()
            .filter(|_| size.width > 0 && size.height > 0)
            .map(|origin| ClientArea {
                left: origin.x,
                top: origin.y,
                width: size.width as i32,
                height: size.height as i32,
            });
        Some((win.has_focus(), area))
    }

    fn release_cursor(&mut self) {
        if let Some(look) = &mut self.cursor_look {
            look.release();
        }
        if let Some(rt) = &mut self.runtime
            && std::mem::take(&mut rt.cursor_captured)
            && let Some(win) = &rt.window
        {
            let _ = win.set_cursor_grab(CursorGrabMode::None);
            win.set_cursor_visible(true);
        }
    }

    /// The frame limiter, after each batch of events: lets a frame start when it is due. The
    /// cursor is put back only here, and read here and in `events_handled`. Windows' own move and size loop never gets here, so
    /// the frames it forces leave the cursor alone (retail runs none in it).
    fn after_events(&mut self, now: Instant) -> Pace {
        if let Some(look) = &mut self.cursor_look {
            look.recentre_when_far();
        }
        if self.frame_due.is_some() {
            return Pace::Run;
        }
        let pace = self.pacer.poll(now, self.frame_target());
        if pace == Pace::Run {
            self.frame_due = Some(now);
            self.take_cursor();
            self.read_cursor(self.cursor_reading());
        }
        pace
    }

    /// The original puts the cursor back in every frame, and each time Windows forgets the part of
    /// a pixel it had on the way. With the even clock that happens no more often than at 100 frames
    /// a second.
    fn cursor_reading(&self) -> fn(&mut CursorLook) -> (i32, i32) {
        if self.has_even_clock() && self.even.no_command_in_last_picture() {
            CursorLook::take_motion
        } else {
            CursorLook::sample
        }
    }

    /// The way of the cursor since it was last read, with `m_rawinput 0`.
    fn read_cursor(&mut self, how: fn(&mut CursorLook) -> (i32, i32)) {
        // Switched to raw motion a moment ago: the events of the mouse count already.
        if !self.cursor_look_selected() {
            return;
        }
        if let Some(look) = &mut self.cursor_look {
            let (dx, dy) = how(look);
            self.accumulate_raw_mouse_delta(f64::from(dx), f64::from(dy));
        }
    }

    /// Loads `map_name` into the renderer and gives the session its collision.
    fn load_map(&mut self, map_name: &str) -> Result<(), String> {
        let Some(vfs) = &self.vfs else {
            return Err("Half-Life / CS 1.6 directory not mounted.".into());
        };
        // No frame ends while the map loads: the device would go round what it last held.
        self.audio.stop_all();
        let t0 = Instant::now();
        let wad_textures = self.cvars.get_bool("r_wadtextures");
        let map =
            BspMap::load_with_textures(vfs, map_name, wad_textures).map_err(|e| e.to_string())?;
        let sky = SkyboxTextures::load(vfs, &map.skyname);
        let collision = Arc::new(WorldCollision::from_bsp(&map));
        if let Some(rt) = &mut self.runtime {
            rt.renderer.load_map(&map, &sky);
            rt.renderer
                .set_detail_textures(&cs_assets::detail::load_detail_textures(vfs, map_name));
            if let Some(win) = &rt.window {
                win.set_title("Counter-Strike");
            }
        }
        // The prediction walks the map's hulls and the effects trace against it; the sound
        // surfaces come with the materials file.
        if let Ok(txt) = vfs.read_bytes("sound/materials.txt") {
            self.session.connection_predictor_materials(&txt);
        }
        self.session.set_map(&map.name, Some(collision));
        self.session.set_map_bsp(Some(Arc::new(map.clone())));
        self.feeds = HudFeeds::default();
        self.cvar_watch.new_map();
        self.cvars.start_decal_limit(self.session.max_clients() > 1);
        self.audio.stop_all();
        // Pre-warm common weapon/ricochet/impact/shell WAVs immediately on map load so the very
        // first shot has zero synchronous VFS/WAV decode stall.
        let _ = self
            .audio
            .warmup_precache(vfs, &cs_clientcore::PrecacheTables::default());
        self.audio_precache_warmed = false;
        self.render_precache_warmed = false;
        if let Some(rt) = &mut self.runtime {
            rt.renderer.set_model_registry(ModelRegistry::default());
            rt.renderer.clear_model_caches();
            let _ = rt.renderer.prewarm_default_combat_assets(vfs);
        }
        info!(
            "Loaded {} in {:.0} ms ({} faces, {} batches, sky: {})",
            map.name,
            t0.elapsed().as_secs_f32() * 1000.0,
            map.faces.len(),
            map.batches.len(),
            sky.skyname
        );
        Ok(())
    }

    #[inline(never)]
    fn start_local_map(&mut self, map_name: &str) {
        info!(map = map_name, "Starting a local game");
        self.end_session();
        let Some(vfs) = self.vfs.clone() else {
            self.cvars
                .error("Half-Life / CS 1.6 directory not mounted.");
            return;
        };
        const LOCAL_SERVER_CVARS: &[&str] = &[
            "bot_stop",
            "mp_roundtime",
            "mp_freezetime",
            "mp_startmoney",
            "mp_buytime",
            "mp_timelimit",
            "mp_friendlyfire",
            "mp_c4timer",
            "mp_forcecamera",
            "mp_forcechasecam",
            "sv_gravity",
            "sv_airaccelerate",
            "sv_cheats",
            "mp_infinite_ammo",
            "mp_infinite_grenades",
            "mp_mirrordamage",
            "violence_hblood",
            "violence_ablood",
            "violence_hgibs",
            "violence_agibs",
            "sv_showimpacts",
            "sv_grenade_trajectory",
            "sv_grenade_trajectory_time",
            "sv_showhitboxes",
            "mp_buy_anywhere",
            "mp_warmup_mode",
            "sv_damage_print",
            "mp_knife_round",
        ];
        let given = || cs_client::ui::bot_page::cvars().chain(LOCAL_SERVER_CVARS.iter().copied());
        let initial_cvars: Vec<(String, String)> = given()
            .filter_map(|name| {
                let val = self.cvars.get_str(name);
                (!val.is_empty()).then(|| (name.to_string(), val.to_string()))
            })
            .collect();
        let opts = LocalOptions {
            bots: self.cvars.get_i32("bot_quota").clamp(0, 31) as u32,
            player_name: self.cvars.get_str("name").to_string(),
            hostname: self.cvars.get_str("hostname").to_string(),
            // `_vgui_menus 1` asks server for VGUIMenu dialogs; `_vgui_menus 0` uses ShowMenu.
            text_menus: !self.cvars.get_bool("_vgui_menus"),
            initial_cvars,
            max_clients: self
                .cvars
                .max_players()
                .unwrap_or(LocalOptions::default().max_clients),
            ..LocalOptions::default()
        };
        match Session::start_local(&vfs, map_name, &opts) {
            Ok(session) => {
                self.session = session;
                for name in given() {
                    let val = self.cvars.get_str(name);
                    if !val.is_empty() {
                        let _ = self.session.server_console(&cvar_line(name, val));
                    }
                }
                let lserver_cfg = self.cvars.get_str("lservercfgfile").trim().to_string();
                if !lserver_cfg.is_empty()
                    && let Ok(cfg_text) = vfs.read_string_lossy(&lserver_cfg)
                {
                    for line in cfg_text.lines() {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() && !trimmed.starts_with("//") {
                            let _ = self.session.server_console(trimmed);
                        }
                    }
                }
                if let Err(err) = self.load_map(map_name) {
                    error!(map = map_name, %err, "Failed to load BSP map");
                    self.end_without_map(map_name, &err);
                    return;
                }
                self.after_session_start();
            }
            Err(err) => {
                error!(map = map_name, %err, "Failed to start the local game");
                self.cvars
                    .error(format!("Failed to start \"{map_name}\": {err}"));
                // A map that is not there at all is a mistyped name: the console's line will do.
                if vfs.exists(&format!("maps/{map_name}.bsp")) {
                    self.disconnect_err_ui
                        .trigger(map_not_loaded(map_name, &err.to_string()));
                }
            }
        }
    }

    fn connect_remote(&mut self, addr: &str) {
        self.end_session();
        let name = self.cvars.get_str("name").to_string();
        let vgui_menus = self.cvars.get_bool("_vgui_menus");
        self.last_connect_addr = Some(addr.to_string());
        let local = LocalAddress::from_cvars(&self.cvars);
        match Session::connect_remote(self.vfs.as_ref(), addr, &name, vgui_menus, &local) {
            Ok(session) => {
                self.cvars.info(format!("Connecting to {addr}..."));
                self.session = session;
                if let Some(mode) = self.hltv {
                    self.session.set_userinfo("*hltv", mode);
                }
                self.menu_ui.find_servers_open = false;
                self.after_session_start();
            }
            Err(err) => self
                .cvars
                .error(format!("Failed to connect to {addr}: {err}")),
        }
    }

    /// Back to the menu because `map_name` could not be loaded, with a window that says so.
    fn end_without_map(&mut self, map_name: &str, err: &str) {
        self.cvars
            .error(format!("Failed to load map \"{map_name}\": {err}"));
        self.end_session();
        self.disconnect_err_ui
            .trigger(map_not_loaded(map_name, err));
    }

    fn after_session_start(&mut self) {
        self.feeds = HudFeeds::default();
        self.view_stats = ViewStats::default();
        self.weapon_menu = WeaponMenu::default();
        self.buy_team_class_ui.close();
        self.motd_ui.close(None);
        self.command_menu_ui.set_open(false);
        self.disconnect_err_ui.open = false;
        self.overview_tex = None;
        self.radar_map = RadarMap::default();
        self.overview_map_name.clear();
        self.map_spec_name.clear();
        self.scoreboard_toggled = false;
        self.unmount_session_mod_assets();
        self.mod_transfer = ClientModTransfer::default();
        self.mod_host = ClientModHost::new();
        self.vgui_rt.invalidate_cache();
        if let Some(v) = &self.vfs {
            self.vgui_rt.load_scheme_fonts(v);
        }
        self.mouse_move = Vec3::ZERO;
        self.alive_angles = None;
        self.audio.stop_music_immediate();
        self.audio_precache_warmed = false;
        self.sync_client_cvars_to_session(true);
        self.menu_ui.visible = false;
        self.console_ui.hide();
        self.chat_ui.open = false;
        self.sync_cursor_capture();
    }

    /// Syncs `FCVAR_USERINFO` and mirrored client prediction/network CVars to `Session`.
    fn sync_client_cvars_to_session(&mut self, full: bool) {
        self.session.sync_cvars(&mut self.cvars, full);
    }

    fn ingest_mod_usermsg(&mut self, name: &str, payload: &[u8]) {
        if name == USERMSG_MOD_MANIFEST
            && let Some(pkt) = ModManifestPacket::decode(payload)
            && !self.mounted_mod_ids.iter().any(|id| id == &pkt.entry.id)
        {
            self.mounted_mod_ids.push(pkt.entry.id);
        }
        if !self
            .mod_transfer
            .ingest_usermsg(name, payload, &mut self.mod_host, self.vfs.as_mut())
        {
            self.mod_host.on_usermsg(name, payload);
        }
    }

    /// Unmounts all `.csmod` asset overlays mounted during the active session so Server A's
    /// custom files never leak into Server B or offline `New Game` sessions.
    fn unmount_session_mod_assets(&mut self) -> bool {
        let mut ids = std::mem::take(&mut self.mounted_mod_ids);
        for pending in self.mod_transfer.pending_approvals() {
            if !ids.iter().any(|id| id == &pending.entry.id) {
                ids.push(pending.entry.id);
            }
        }
        let mut any_unmounted = false;
        if let Some(vfs) = &mut self.vfs {
            for id in &ids {
                if vfs.unmount_mod_assets(id) {
                    any_unmounted = true;
                }
            }
            if any_unmounted {
                self.titles = TitlesTable::load(vfs);
                self.available_maps = vfs.list_maps();
                self.vgui_rt.invalidate_cache();
                self.vgui_rt.load_scheme_fonts(vfs);
            }
        }
        any_unmounted
    }

    /// The engine's commands the client runs itself.
    fn engine_command(&mut self, command: &str, args: &[String]) {
        let out = match command {
            "appenddemo" => self.append_demo(args),
            "listdemo" | "swapdemo" | "setdemoinfo" | "removedemo" => {
                let busy = self.recording_demo.is_some() || self.session.is_demo();
                demo_files::run(&self.demo_dir(), command, args, busy)
            }
            "cl_messages" => message_load_lines(&self.session.message_load()),
            "condebug" => {
                self.toggle_console_file(Path::new("qconsole.log"));
                Vec::new()
            }
            "spec_pos" => vec![self.spec_pos(args)],
            "commentator" => self.commentator(args).into_iter().collect(),
            "list" => self.local_servers.lines(),
            "slist" | "pingservers" => {
                if command == "slist" {
                    self.local_servers.clear();
                }
                let mut out = vec!["Searching for local servers...".to_string()];
                if let Err(e) = self.local_servers.ping(Instant::now()) {
                    out.push(e.to_string());
                }
                out
            }
            _ => self.original_command(command, args),
        };
        for line in out {
            self.cvars.info(line);
        }
    }

    /// `cvarlist log` counts its files, `cmdlist log` has one (hw.dll `0x101bd940`, `0x101b5620`).
    fn write_list(&mut self, name: &str, lines: &str) {
        let dir = self.demo_dir();
        let file = if name == "cvarlist" {
            let free = (0..100)
                .map(|i| format!("cvarlist{i:02}.txt"))
                .find(|f| !dir.join(f).exists());
            let Some(file) = free else {
                self.cvars.info(
                    "Can't cvarlist! Too many existing cvarlist output files in the gamedir!",
                );
                return;
            };
            file
        } else {
            format!("{name}.txt")
        };
        if std::fs::write(dir.join(&file), lines).is_err() {
            self.cvars
                .info(format!("Couldn't open [{file}] for writing!"));
        } else if name == "cvarlist" {
            self.cvars.info(format!("cvarlist logged to {file}"));
        }
    }

    /// Says the servers that answered the last `slist` as they come in.
    fn poll_local_servers(&mut self, now: Instant) {
        let window = self.cvars.get_f32("cl_slist");
        for line in self.local_servers.poll(now, window) {
            self.cvars.info(line);
        }
    }

    /// `spec_pos` (hw.dll `0x101a59e0`): the view's position, pitch and yaw; `spec_pos 2` says
    /// the player's own entity's.
    fn spec_pos(&self, args: &[String]) -> String {
        let own = matches!(args, [a] if cs_cvar::parser::atoi(a) == 2);
        let (at, pitch, yaw) = match self.session.own_entity().filter(|_| own) {
            Some((origin, angles)) => (origin, angles.x, angles.y),
            None => (
                self.camera.position,
                self.camera.pitch_deg,
                self.camera.yaw_deg,
            ),
        };
        format!(
            "spec_pos {:.1} {:.1} {:.1} {pitch:.1} {yaw:.1}",
            at.x, at.y, at.z
        )
    }

    /// `commentator` (hw.dll `0x101a1b90`): `*hltv` of the userinfo; 1 asks for the mode, 0
    /// ends it, alone it says which it is.
    fn commentator(&mut self, args: &[String]) -> Option<String> {
        let Some(first) = args.first() else {
            let state = if self.hltv == Some("3") {
                "enabled"
            } else {
                "disabled"
            };
            return Some(format!("HLTV commentator mode {state}."));
        };
        let value = match cs_cvar::parser::atoi(first) {
            0 => "0",
            1 => "3",
            _ => return None,
        };
        self.hltv = Some(value);
        self.session.set_userinfo("*hltv", value);
        None
    }

    /// `condebug` (hw.dll `0x101bba10`): from here on the console also goes to the file, or no
    /// longer.
    fn toggle_console_file(&mut self, path: &Path) {
        if let Some(mut file) = self.console_file.take() {
            self.cvars.info("condebug disabled");
            file.write(&self.cvars);
            return;
        }
        self.console_file = ConsoleFile::append(path, self.cvars.log_count());
        self.cvars.info("condebug enabled");
    }

    /// Where `record` writes its demos.
    fn demo_dir(&self) -> PathBuf {
        self.config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    }

    /// `condump` (GameUI.dll `0x10028c40`): the first free number, so no older file is written over.
    fn dump_console(&mut self) {
        let dir = self.demo_dir();
        let names = (0..1000).map(|n| format!("condump{n:03}.txt"));
        let Some(name) = names.into_iter().find(|n| !dir.join(n).exists()) else {
            self.cvars
                .info("Can't condump! Too many existing condump output files in the gamedir!");
            return;
        };
        let said = match std::fs::write(dir.join(&name), self.cvars.format_console_dump()) {
            Ok(()) => "console dumped to",
            Err(_) => "Unable to condump to",
        };
        self.cvars.info(format!("{said} {name}"));
    }

    /// `appenddemo <demoname> <cd track>` (hw.dll `0x10198080`): records, and `stop` adds what was
    /// recorded to the demo as one segment more.
    fn append_demo(&mut self, args: &[String]) -> Vec<String> {
        let say = |text: &str| vec![text.to_string()];
        if self.recording_demo.is_some() || self.session.is_demo() {
            return say("Appenddemo only available when not running or recording a demo.");
        }
        if !self.session.in_game() {
            return say(
                "You must be in an active map spawned on a machine that allows creation \
                        of files in cstrike",
            );
        }
        let ([name] | [name, _]) = args else {
            return say("appenddemo <demoname> <cd track>");
        };
        if !demo_files::is_local_name(name) {
            return say("Relative pathnames are not allowed.");
        }
        let mut out = Vec::new();
        let cd_track = args.get(1).map(|a| cs_cvar::parser::atoi(a));
        if let Some(track) = cd_track {
            out.push(format!("Forcing CD track to {track}"));
        }
        // The header names the map without its folder and ending.
        let map = self.session.loaded_map().unwrap_or_default();
        let map = map.rsplit('/').next().unwrap_or_default();
        let map = map.strip_suffix(".bsp").unwrap_or(map);
        let (said, open) = demo_files::open_to_append(&self.demo_dir(), name, map);
        out.extend(said);
        if let Some(append) = open {
            self.cvars.take_client_commands();
            self.session
                .start_recording("cstrike", cd_track.unwrap_or(-1));
            self.recording_demo = Some(name.clone());
            self.append_to = Some(append);
        }
        out
    }

    /// Writes the demo that is recorded, if there is one (hw.dll `0x1019bd30`).
    fn finish_demo(&mut self) {
        let Some(name) = self.recording_demo.take() else {
            return;
        };
        let ran = self.cvars.take_client_commands();
        self.session.note_client_commands(ran);
        let append_to = self.append_to.take();
        match self.session.stop_recording() {
            Ok(Some(bytes)) => {
                let written = match append_to {
                    Some((path, old)) => match demo_files::append(&old, &bytes) {
                        Some(all) => {
                            self.cvars.info("Replacing old demo with appended version.");
                            demo_files::replace(&path, &all).map_err(|e| (path, e))
                        }
                        None => Err((path, std::io::ErrorKind::InvalidData.into())),
                    },
                    None => {
                        let path = self.demo_dir().join(format!("{name}.dem"));
                        std::fs::write(&path, &bytes).map_err(|e| (path, e))
                    }
                };
                match written {
                    Ok(()) => {
                        self.cvars.info("Completed demo");
                        if let Some((time, frames)) = demo_files::recorded(&bytes) {
                            self.cvars.developer(format!("Recording time {time:.2}"));
                            self.cvars.developer(format!("Host frames {frames}"));
                        }
                    }
                    Err((path, e)) => self
                        .cvars
                        .warn(format!("failed to write {}: {e}", path.display())),
                }
            }
            Ok(None) => self.cvars.info("Not recording a demo."),
            Err(e) => self.cvars.warn(format!("demo stop error: {e}")),
        }
    }

    /// Drops the session and the map; the menu comes back.
    fn end_session(&mut self) {
        // `CL_Disconnect` (hw.dll `0x101a2a50`) stops the recording first.
        self.finish_demo();
        if let Some(run) = self.timedemo.take() {
            self.cvars.info(run.result());
        }
        // The program may end before the next frame.
        if let Some(file) = &mut self.console_file {
            file.write(&self.cvars);
        }
        self.pending_rcon = None;
        self.unmount_session_mod_assets();
        if !self.session.is_active() {
            self.mod_transfer = ClientModTransfer::default();
            self.mod_host = ClientModHost::new();
            return;
        }
        self.session.close();
        if let Some(rt) = &mut self.runtime {
            rt.renderer.unload_map();
            rt.renderer.set_entity_scene(None);
            rt.renderer.set_model_registry(ModelRegistry::default());
            rt.renderer.clear_model_caches();
            if let Some(win) = &rt.window {
                win.set_title("Counter-Strike");
            }
        }
        self.audio.stop_all();
        self.audio_precache_warmed = false;
        self.render_precache_warmed = false;
        self.feeds = HudFeeds::default();
        self.hud_anim.restart();
        self.view_stats = ViewStats::default();
        self.menu_ui.visible = true;
        self.chat_ui.open = false;
        self.buy_team_class_ui.close();
        self.motd_ui.close(None);
        self.command_menu_ui.set_open(false);
        self.loading_ui.visible = false;
        self.overview_tex = None;
        self.radar_map = RadarMap::default();
        self.overview_map_name.clear();
        self.map_spec_name.clear();
        self.scoreboard_toggled = false;
        self.input_state.clear();
        self.pending_mouse_delta = (0.0, 0.0);
        self.pending_impulse = 0;
        self.pending_weaponselect = 0;
        self.cmd_clock.restart();
        self.even = even_clock::EvenClock::default();
        self.weapon_menu = WeaponMenu::default();
        self.mod_transfer = ClientModTransfer::default();
        self.mod_host = ClientModHost::new();
        self.cvars.set_forward_unknown(false);
        self.sync_cursor_capture();
    }

    /// `voice_ban.dt` lives next to the config file (retail: in the game directory).
    fn voice_ban_path(&self) -> PathBuf {
        self.config_path.with_file_name("voice_ban.dt")
    }

    /// The spray chosen in the options lies next to the config file too.
    fn own_spray_path(&self) -> PathBuf {
        self.config_path.with_file_name(own_spray::FILE)
    }

    /// Keeps the spray chosen in the options and shows it to the game.
    fn store_own_spray(&mut self) {
        let path = self.own_spray_path();
        let Some(vfs) = &mut self.vfs else { return };
        let wad = match self.options_ui.take_spray(vfs) {
            None => return,
            Some(Ok(wad)) => wad,
            Some(Err(err)) => return self.cvars.error(err),
        };
        if let Err(err) = std::fs::write(&path, &wad) {
            let path = path.display();
            self.cvars.error(format!("Failed to write {path}: {err}"));
        }
        self.session.set_own_spray(&wad);
        own_spray::mount(vfs, wad);
        if let Some(rt) = &mut self.runtime {
            rt.renderer.decals.forget_own_spray();
        }
    }

    /// Reads `voice_ban.dt` once.
    fn load_voice_bans(&mut self) {
        if !std::mem::replace(&mut self.voice_ban_loaded, true)
            && let Ok(bytes) = std::fs::read(self.voice_ban_path())
        {
            self.player_list_ui.muted_ids = decode_voice_ban_file(&bytes);
        }
    }

    /// Retail `platform/config/ServerBrowser.vdf` (active tab + filters only), emulated next to
    /// the config file.
    fn server_browser_config_path(&self) -> PathBuf {
        self.config_path
            .with_file_name("platform")
            .join("config")
            .join("ServerBrowser.vdf")
    }

    /// Steam's `userdata/<accountid>/7/remote/serverbrowser_hist.vdf` (favourites + history),
    /// emulated for account 0 next to the config file.
    fn server_lists_path(&self) -> PathBuf {
        self.config_path
            .with_file_name("userdata")
            .join("0")
            .join("7")
            .join("remote")
            .join("serverbrowser_hist.vdf")
    }

    /// Loads the favourites once, persists them after every change, and opens
    /// `DialogServerPassword` for a password-protected server picked in the Server Browser.
    fn service_server_browser(&mut self) {
        if !self.favorites_loaded {
            self.favorites_loaded = true;
            if let Ok(text) = std::fs::read_to_string(self.server_browser_config_path()) {
                self.menu_ui.server_browser.load_config_vdf(&text);
            }
            if let Ok(text) = std::fs::read_to_string(self.server_lists_path()) {
                self.menu_ui.server_browser.load_server_lists_vdf(&text);
            }
        }
        if self.menu_ui.server_browser.take_config_dirty() {
            let text = self.menu_ui.server_browser.config_vdf();
            self.write_browser_file(self.server_browser_config_path(), &text);
        }
        if self.menu_ui.server_browser.take_favorites_dirty() {
            let text = self.menu_ui.server_browser.server_lists_vdf();
            self.write_browser_file(self.server_lists_path(), &text);
        }
        if let Some(addr) = self.menu_ui.server_browser.take_password_request() {
            self.password_ui.target_addr = addr;
            self.password_ui.password.clear();
            self.password_ui.open = true;
        }
        self.menu_ui.server_browser.modal_open = self.password_ui.open;
        let in_game = self.session.in_game();
        let connected = self.session.remote_udp_addr().filter(|_| in_game);
        self.menu_ui.server_browser.set_connected(connected);
        let master = self.cvars.get_str("cl_masterserver");
        self.menu_ui.server_browser.set_master(master);
        if self.menu_ui.server_browser.take_page_shown() {
            self.menu_ui.server_browser.refresh_shown_page();
        }
    }

    fn write_browser_file(&mut self, path: PathBuf, text: &str) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(err) = std::fs::write(&path, text) {
            self.cvars
                .error(format!("Failed to write {}: {err}", path.display()));
        }
    }

    fn save_config(&mut self) {
        let data = self.cvars.serialize_config();
        match std::fs::write(&self.config_path, data) {
            Ok(()) => {
                self.cvars.clear_dirty();
                self.cvars
                    .info(format!("Saved settings to {}", self.config_path.display()));
            }
            Err(err) => {
                self.cvars.error(format!(
                    "Failed to write {}: {err}",
                    self.config_path.display()
                ));
            }
        }
    }

    fn exec_cfg_file(&mut self, filename: &str) -> Vec<EngineAction> {
        let local_path = Path::new(filename);
        if let Ok(content) = std::fs::read_to_string(local_path) {
            self.say_execing(filename);
            return self.cvars.execute_file(filename, &content);
        }
        if let Some(vfs) = &self.vfs
            && let Ok(content) = vfs.read_string_lossy(filename)
        {
            self.say_execing(filename);
            return self.cvars.execute_file(filename, &content);
        }
        if !cs_cvar::engine_texts::exec_may_be_missing(filename) {
            self.cvars.info(format!("couldn't exec {filename}"));
        }
        Vec::new()
    }

    /// Only developers are told (hw.dll `Con_DPrintf`, 0x101bb8c0).
    fn say_execing(&mut self, filename: &str) {
        self.cvars.developer(format!("execing {filename}"));
    }

    /// Plays what the client core queued: server/event sounds, ambient DSP, material bullet
    /// impacts, radio/VOX sentences, reloads, and predicted footsteps using the reused
    /// `self.frame_view` (flat indexed `entity_positions`, zero `HashMap` hashing).
    fn play_sounds_from_frame_view(&mut self, local_entity: Option<u16>) {
        // `S_Update` gets the view: over the overview map that is the map camera.
        let map_view = self.frame_view.map.main;
        let listener_eye = map_view.map_or(self.frame_view.eye, |m| m.eye);
        let use_occlusion = self.cvars.get_bool("snd_occlusion");
        let coll = use_occlusion
            .then(|| self.session.collision().cloned())
            .flatten();
        let occ = |pos: Vec3| {
            coll.as_ref()
                .is_some_and(|c| c.trace_world(listener_eye, pos, Hull::Point).fraction < 0.99)
        };
        self.audio.update_listener_indexed(
            ListenerState {
                origin: listener_eye,
                right: self.frame_view.listener_right,
                local_entity: self.session.view_entity().or(local_entity),
                waterlevel: self.frame_view.waterlevel,
            },
            &self.frame_view.entity_positions,
        );

        let occ_ref = if use_occlusion {
            coll.as_ref().map(|_| &occ as &dyn Fn(Vec3) -> bool)
        } else {
            None
        };
        // The custom radar shows how far the own noise goes, also without a sound device.
        let rings = self.cvars.get_bool("cl_radar_custom");
        let now = self.session.now();
        for cmd in self.session.take_sounds() {
            if let SoundCommand::RoomType(rt) = &cmd {
                self.cvars.set("room_type", rt.to_string());
            }
            if let SoundCommand::Start(start) = &cmd {
                self.session.view.hear(start, now);
                if rings {
                    self.hud_anim.radar.hear(start, local_entity, now);
                }
            }
            self.audio
                .handle_sound_command(self.vfs.as_ref(), &cmd, occ_ref);
        }
        for impact in &self.frame_view.impact_sounds {
            self.audio.handle_sound_command(
                self.vfs.as_ref(),
                &SoundCommand::Start(impact.clone()),
                occ_ref,
            );
        }
        for (_, code, pitch) in &self.frame_view.radio_audio {
            self.audio
                .play_send_audio(self.vfs.as_ref(), code, 1.0, *pitch);
        }
        for (vol, kind) in &self.frame_view.reload_sounds {
            self.audio.play_reload_sound(self.vfs.as_ref(), *vol, *kind);
        }
        for s in self.session.take_predicted_sounds() {
            if s.volume.is_finite() {
                let start = cs_clientcore::SoundStart::by_name(
                    &s.sample,
                    local_entity.unwrap_or(1),
                    s.channel.clamp(0, 7) as u8,
                    self.frame_view.eye,
                    s.volume,
                    s.attenuation,
                    s.pitch.clamp(2, 255) as u8,
                );
                if rings {
                    self.hud_anim.radar.hear(&start, local_entity, now);
                }
                self.audio.handle_sound_command(
                    self.vfs.as_ref(),
                    &SoundCommand::Start(start),
                    None,
                );
            }
        }
    }

    /// Moves what the HUD state collects into the timed logs the HUD draws.
    /// `CAM_Think` (client.dll `0x10059cd0`): runs the `thirdperson` / `firstperson` commands,
    /// the `+cam*` keys and writes the camera cvars back. The cursor is captured while playing,
    /// so `+cammousemove` / `+camdistance` see no mouse offset.
    fn think_third_person_camera(&mut self) {
        let view = [self.camera.pitch_deg, self.camera.yaw_deg, 0.0];
        let max_clients = u32::from(self.session.max_clients());
        let actions = &self.input_state.active_actions;
        self.third_cam.think_with_registry(
            &mut self.cvars,
            |n| actions.contains(n),
            max_clients,
            view,
        );
    }

    /// `gHUD.m_iIntermission`: `svc_intermission` / `svc_finale` / `svc_cutscene` arrived.
    fn hud_intermission(&mut self) -> bool {
        self.session
            .with_hud_mut(|hud| hud.intermission)
            .unwrap_or(false)
    }

    fn collect_hud_feeds(&mut self, now: f64) {
        let loc = self.loc.as_ref();
        let titles = Some(&self.titles);
        let names = self.session.player_names();
        let mute_enemy = self.cvars.get_bool("cl_mute_enemy_team");
        let local_slot1 = self.session.local_slot().map(|s| s + 1);
        let pickup_life =
            f64::from(finite_or(self.cvars.get_f32("hud_drawhistory_time"), 5.0).clamp(0.0, 600.0));
        let (hud_sprites, screen_height) = self.runtime.as_ref().map_or((None, 0.0), |rt| {
            (rt.hud_sprites.as_ref(), rt.egui_ctx.content_rect().height())
        });
        let feeds = &mut self.feeds;
        let mut printed = Vec::new();
        let mut intermission = false;
        let watching = self.frame_view.observer_mode != 0;
        let chat_life = f64::from(finite_or(self.cvars.get_f32("hud_saytext_time"), 5.0));
        if self.cvars.get_bool("hud_saytext_internal") {
            printed.extend(feeds.chat.step(now, chat_life));
        }
        let _ = self.session.with_hud_mut(|hud| {
            intermission = hud.intermission;
            let stamp = hud.message_time;
            let local_team = local_slot1
                .and_then(|s| hud.players.get(&s))
                .map(|p| p.team.as_str())
                .filter(|t| *t == "CT" || *t == "TERRORIST")
                .map(str::to_string);
            for d in hud.deaths.drain(..) {
                let kill = d.named(&names);
                printed.extend(kill.console_prints());
                feeds.deaths.push((kill, stamp));
            }
            let mut say = |players: &BTreeMap<u8, cs_clientcore::hud::PlayerScore>,
                           slot: u8,
                           text: String| {
                let entry = HudChatEntry {
                    text,
                    team: players.get(&slot).map(|p| p.team.clone()),
                    sender: slot
                        .checked_sub(1)
                        .and_then(|slot| names.get(&slot).cloned()),
                };
                feeds.chat.push(entry, stamp, chat_life, watching)
            };
            for line in hud.chat.drain(..) {
                let team = hud.players.get(&line.sender).map(|p| p.team.clone());
                if mute_enemy
                    && let (Some(lt), Some(st)) = (&local_team, &team)
                    && (st == "CT" || st == "TERRORIST")
                    && st != lt
                {
                    continue;
                }
                let name = line.sender.checked_sub(1).and_then(|slot| names.get(&slot));
                let name = name.map(String::as_str);
                let text = format_say_line(&line.text, &line.params, name, loc, titles);
                if !text.is_empty() {
                    printed.extend(say(&hud.players, line.sender, text));
                }
            }
            if hud.hud_resets != feeds.last_hud_resets {
                feeds.last_hud_resets = hud.hud_resets;
                feeds.pickups.clear();
            }
            feeds
                .pickups
                .update(hud, hud_sprites, screen_height, stamp, now, pickup_life);
            let mut got_dest4 = false;
            for line in hud.text.drain(..) {
                let is_chat = line.dest == 3 || line.dest == 5;
                let text = if is_chat {
                    format_saytext_with_titles(&line.message, &line.params, loc, titles)
                } else if line.dest == 4 {
                    format_screen_text(&line.message, &line.params, loc, titles)
                } else {
                    format_message_with_titles(&line.message, &line.params, loc, titles)
                };
                // An empty centre print takes the last one away (client.dll 0x10059330).
                if text.is_empty() && line.dest != 4 {
                    continue;
                }
                match line.dest {
                    4 => {
                        feeds.center = Some((text, now));
                        got_dest4 = true;
                    }
                    // Only a radio message names a sender, by slot (client.dll 0x10069560).
                    3 | 5 => {
                        let slot = (line.dest == 5)
                            .then(|| line.message.trim().parse::<u8>().ok())
                            .flatten()
                            .unwrap_or(0);
                        printed.extend(say(&hud.players, slot, text));
                    }
                    // `HUD_PRINTNOTIFY` and `HUD_PRINTCONSOLE` (client.dll 0x10069560).
                    1 | 2 => printed.push(console_message(&text, line.dest == 1)),
                    _ => {}
                }
            }
            if let Some(text) = hud.center_print.take()
                && !got_dest4
            {
                let text = format_screen_text(&text, &[], loc, titles);
                feeds.center = Some((text, now));
            }
            if hud
                .menu
                .as_ref()
                .is_some_and(|m| !m.multipart && (m.keys == 0 || m.text.is_empty()))
            {
                hud.menu = None;
            }
            // A menu that came: remember when (once complete), so it expires by its display time.
            match (&hud.menu, &feeds.menu_since) {
                (Some(m), _) if m.multipart => feeds.menu_since = None,
                (Some(m), Some((_, t))) if *t == m.text => {}
                (Some(m), _) => feeds.menu_since = Some((stamp, m.text.clone())),
                (None, _) => feeds.menu_since = None,
            }
            if let Some(m) = &hud.menu
                && !m.multipart
                && m.display_time > 0
                && let Some((since, _)) = &feeds.menu_since
                && now - since > f64::from(m.display_time)
            {
                hud.menu = None;
            }
        });
        for text in printed {
            self.cvars.print(&text);
        }
        let takes_shots = self.cvars.get_bool("hud_takesshots");
        if self
            .feeds
            .intermission_shot_due(intermission, takes_shots, now)
        {
            self.queue_snapshot(None);
        }
        trim_feed(&mut self.feeds.deaths);
        let feed_life = f64::from(finite_or(self.cvars.get_f32("hud_deathnotice_time"), 6.0));
        self.feeds.expire(now, feed_life);
    }

    fn forward_to_server(&mut self, line: &str) {
        if self.session.in_game() {
            self.session.send_stringcmd(&engine_forward(line));
        } else {
            self.cvars.warn(format!("Not connected: \"{line}\""));
        }
    }

    fn process_actions(
        &mut self,
        actions: Vec<EngineAction>,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        let mut queue = actions;
        let mut guard = 0usize;
        while !queue.is_empty() && guard < 32 {
            guard += 1;
            let batch = std::mem::take(&mut queue);
            for action in batch {
                match action {
                    EngineAction::LoadMap(name) => self.start_local_map(&name),
                    EngineAction::Disconnect => {
                        self.end_session();
                    }
                    EngineAction::QuitPrompt => {
                        self.quit_ui.open = true;
                        self.menu_ui.visible = true;
                    }
                    EngineAction::Quit => {
                        if self.cvars.is_dirty() {
                            self.save_config();
                        }
                        self.end_session();
                        if let Some(el) = event_loop {
                            el.exit();
                        }
                        return true;
                    }
                    EngineAction::ExecFile(file) => queue.extend(self.exec_cfg_file(&file)),
                    EngineAction::WriteConfig => self.save_config(),
                    EngineAction::ToggleConsole => {
                        self.toggle_console();
                        self.sync_cursor_capture();
                    }
                    EngineAction::ToggleMenu => {
                        let shown = |window| self.menu_window_shown(window);
                        if let Some(window) = self.menu_windows.front(shown) {
                            self.close_menu_window(window);
                            self.hide_game_ui();
                            self.sync_cursor_capture();
                            continue;
                        }
                        // These pages close, and the same key press opens the game menu.
                        let had_page = self.motd_ui.open || self.buy_team_class_ui.is_open();
                        if self.buy_grid_on_top() {
                            self.buy_team_class_ui.grid_step_back();
                            if !self.buy_team_class_ui.is_open() {
                                self.session.with_hud_mut(|h| h.close_vgui_menu());
                            }
                        } else if had_page && !self.menu_ui.visible {
                            self.close_open_window();
                            self.menu_ui.visible = self.session.is_active();
                        } else if self.command_menu_ui.open {
                            self.command_menu_ui.set_open(false);
                        } else if self.chat_ui.open {
                            self.chat_ui.open = false;
                        } else if !self.menu_ui.visible
                            && let Some(snd) = self.weapon_menu.cancel()
                        {
                            // `cancelselect` (client.dll 0x10045de0) knows only the weapon bar;
                            // a text menu stays open under the game menu.
                            self.audio
                                .play_by_name(self.vfs.as_ref(), snd.vfs_path(), 1.0);
                        } else if self.menu_ui.visible {
                            self.menu_ui.visible = !self.session.is_active();
                        } else {
                            queue.extend(self.cvars.execute_script("escape"));
                        }
                        self.sync_cursor_capture();
                    }
                    EngineAction::OpenMenu => {
                        self.menu_ui.visible |= self.session.is_active();
                        self.sync_cursor_capture();
                    }
                    EngineAction::Connect(addr) => {
                        // `connect <n>` takes the n-th of the `slist`.
                        let listed = self.local_servers.address(&addr).map(str::to_string);
                        self.connect_remote(listed.as_deref().unwrap_or(&addr));
                    }
                    EngineAction::Screenshot(custom_path) => self.queue_snapshot(custom_path),
                    EngineAction::ActionInput { name, pressed, key } => {
                        if name == "commandmenu" {
                            self.command_menu_ui.set_open(pressed);
                            self.sync_cursor_capture();
                        }
                        // `lookspring`: letting go of mouse look centres the view.
                        let centre =
                            name == "mlook" && !pressed && self.cvars.get_bool("lookspring");
                        if pressed {
                            self.spectator_key(&name);
                        }
                        self.input_state.apply_key_input(name, pressed, key);
                        if centre {
                            self.pitch_drift.start(self.cvars.get_f32("v_centerspeed"));
                        }
                    }
                    EngineAction::GetPos => {
                        let p = self.camera.position;
                        self.cvars.info(format!(
                            "setpos {:.2} {:.2} {:.2}; // yaw {:.1} pitch {:.1}",
                            p.x, p.y, p.z, self.camera.yaw_deg, self.camera.pitch_deg
                        ));
                    }
                    EngineAction::Status(args) => self.status(&args),
                    // Commands the server runs: the client sends them as `clc_stringcmd`.
                    // `buy` is the client's own (client.dll `0x100514d0`), sent as written.
                    EngineAction::OpenBuyMenu => self.forward_to_server("buy\n"),
                    EngineAction::OpenBuyEquipMenu => self.forward_to_server("buyequip"),
                    EngineAction::BuyItem(item) => self.forward_to_server(&item),
                    EngineAction::ChooseTeam => self.forward_to_server("chooseteam"),
                    EngineAction::GiveWeapon(w) => self.forward_to_server(&format!("give {w}")),
                    EngineAction::ToggleGod => self.forward_to_server("god"),
                    EngineAction::ToggleNoclip => self.forward_to_server("noclip"),
                    EngineAction::Suicide => self.forward_to_server("kill"),
                    EngineAction::DropWeapon => self.forward_to_server("drop"),
                    EngineAction::LastInv => self.forward_to_server("lastinv"),
                    EngineAction::InvNext => self.cycle_inventory(true),
                    EngineAction::InvPrev => self.cycle_inventory(false),
                    EngineAction::ToggleNightVision => self.forward_to_server("nightvision"),
                    EngineAction::OpenRadio(group) => {
                        self.forward_to_server(&format!("radio{group}"));
                    }
                    EngineAction::Say { team_only, text } => {
                        let cmd = if team_only { "say_team" } else { "say" };
                        self.forward_to_server(&format!("{cmd} \"{}\"", quote_chat(&text)));
                    }
                    EngineAction::OpenChat { team_only } => {
                        if self.is_in_game() {
                            self.chat_ui.open_chat(team_only);
                            self.sync_cursor_capture();
                        }
                    }
                    EngineAction::SelectSlot(slot) => self.select_slot(slot),
                    EngineAction::Impulse(n) => self.pending_impulse = n,
                    EngineAction::RconCommand(cmd) => {
                        // Sent as an out-of-band rcon packet with `rcon_password`; the password
                        // is never echoed to the console nor sent as a stringcmd.
                        self.issue_rcon_command(&[cmd]);
                    }
                    EngineAction::Forward(tokens) => {
                        if let Some(cmd) = tokens.first().map(String::as_str)
                            && (cmd == "mod_approve" || cmd == "mod_deny")
                        {
                            if let Some(id) = tokens.get(1) {
                                let ok = if cmd == "mod_approve" {
                                    self.mod_transfer.approve(id)
                                } else {
                                    self.mod_transfer.deny(id)
                                };
                                if ok {
                                    self.sync_cursor_capture();
                                } else {
                                    self.cvars.warn(format!("unknown pending mod `{id}`"));
                                }
                            } else {
                                self.cvars.warn(format!("usage: {cmd} <mod_id>"));
                            }
                            continue;
                        }
                        if let Some(name) = tokens.first()
                            && self.session.has_client_cvar(name)
                        {
                            if let Some(val) = tokens.get(1) {
                                self.session.set_client_cvar(name, val);
                            } else if let Some(cur) = self.session.client_cvar(name) {
                                self.cvars.info(format!("\"{name}\" is \"{cur}\""));
                            }
                            continue;
                        }
                        match route_unknown(&tokens) {
                            ConsoleRoute::Server(line) => self.forward_to_server(&line),
                            ConsoleRoute::Local(line) => self.session.execute_local(&line),
                            ConsoleRoute::Denied => {
                                self.cvars.warn("that command stays on this machine");
                            }
                        }
                    }
                    EngineAction::SetPos(_) => {
                        self.cvars
                            .warn("setpos needs the server's cheats; use noclip");
                    }
                    // The server console of a local game.
                    EngineAction::RestartRound => self.server_console("sv_restart 1"),
                    EngineAction::BotAdd(team) => {
                        let line = team.map_or("bot_add".to_string(), |t| format!("bot_add_{t}"));
                        self.server_console(&line);
                    }
                    EngineAction::BotKick => self.server_console("bot_kick"),
                    EngineAction::Mp3Command(args) => self.audio.handle_mp3_command(&args),
                    EngineAction::CdCommand(args) => {
                        if args.first().is_some_and(|a| a.eq_ignore_ascii_case("info")) {
                            self.cvars.info("29 tracks");
                            self.cvars.info("Volume is 1.000000");
                        }
                        self.audio.handle_cd_command(&args);
                    }
                    EngineAction::HttpStop => self.session.http_stop(),
                    EngineAction::PlaySound { sample, volume } => {
                        self.audio.play_console(self.vfs.as_ref(), &sample, volume);
                    }
                    EngineAction::SpeakSentence { spec, reliable } => self.speak(&spec, reliable),
                    EngineAction::StopSound => self.audio.stop_all(),
                    EngineAction::AdjustCrosshair(color_idx) => {
                        const PRESETS: [&str; 5] = [
                            "50 250 50",
                            "250 50 50",
                            "50 50 250",
                            "250 250 50",
                            "50 250 250",
                        ];
                        let cur = self.cvars.get_str("cl_crosshair_color").to_string();
                        let next = match color_idx {
                            Some(i) => PRESETS[usize::from(i) % PRESETS.len()],
                            None => {
                                let idx = PRESETS
                                    .iter()
                                    .position(|p| *p == cur)
                                    .map_or(0, |i| (i + 1) % PRESETS.len());
                                PRESETS[idx]
                            }
                        };
                        self.cvars.set("cl_crosshair_color", next);
                    }
                    EngineAction::Engine(command, args) => self.engine_command(&command, &args),
                    EngineAction::WriteList(name, lines) => self.write_list(name, &lines),
                    EngineAction::ShowVoiceBans => {
                        self.load_voice_bans();
                        for line in voice_ban_lines(&self.player_list_ui.muted_ids) {
                            self.cvars.info(line);
                        }
                    }
                    EngineAction::ToggleScores => {
                        self.scoreboard_toggled = !self.scoreboard_toggled;
                    }
                    EngineAction::OpenPlayerList => {
                        self.player_list_ui.activate();
                        self.menu_ui.visible = true;
                        self.sync_cursor_capture();
                    }
                    EngineAction::OpenDemoPlayer(path) => {
                        if let Some(p) = path {
                            let (file, bytes) = self.read_demo(p.trim());
                            self.cvars.info(format!("Playing demo from {file}."));
                            if bytes.is_err() {
                                self.cvars.info(format!("Coudn't open demo file {file}."));
                                self.cvars
                                    .info(format!("Viewdemo: couldn't load demo {file}."));
                                continue;
                            }
                            self.demo_player_ui.load_demo(&p);
                        }
                        self.demo_player_ui.open = true;
                        self.menu_ui.visible = true;
                        self.sync_cursor_capture();
                    }
                    EngineAction::SpecMode(args) => self.spec_mode_command(&args),
                    EngineAction::SpecToggleInset => self.spec_toggle_inset(),
                    EngineAction::SpecMenu(value) => {
                        let slot = self.session.local_slot();
                        let ui = &mut self.spectator_ui;
                        self.session.with_hud_mut(|h| ui.spec_menu(value, h, slot));
                        self.sync_cursor_capture();
                    }
                    // The checks and their order: hw.dll `0x1019a740`.
                    EngineAction::RecordDemo(name, cd_track) => {
                        if name.trim().is_empty() {
                            self.cvars.info("record <demoname> <cd>");
                        } else if self.recording_demo.is_some() {
                            self.cvars.info("Already recording.");
                        } else if self.session.is_demo() {
                            self.cvars.info("Can't record during demo playback.");
                        } else if !self.session.in_game() {
                            self.cvars.info(
                                "You must be in an active map spawned on a machine that allows \
                                 creation of files in cstrike",
                            );
                        } else if !demo_files::is_local_name(&name) {
                            self.cvars.info("Relative pathnames are not allowed.");
                        } else {
                            if let Some(track) = cd_track {
                                self.cvars.info(format!("Forcing CD track to {track}"));
                            }
                            let clean = name.trim().trim_end_matches(".dem").to_string();
                            // What ran earlier in this frame is not part of it.
                            self.cvars.take_client_commands();
                            self.session
                                .start_recording("cstrike", cd_track.unwrap_or(-1));
                            self.recording_demo = Some(clean.clone());
                            self.cvars.info(format!("recording to {clean}.dem."));
                        }
                    }
                    EngineAction::StopRecording => {
                        if self.recording_demo.is_some() {
                            self.finish_demo();
                        } else {
                            self.cvars.info("Not recording a demo.");
                        }
                    }
                    EngineAction::StopDemo => {
                        if self.session.is_demo() {
                            self.end_session();
                            self.demo_player_ui.state =
                                cs_client::ui::screens::DemoTransportState::Stopped;
                        }
                    }
                    EngineAction::PlayDemo(name) => {
                        self.start_demo_file(&name, false);
                    }
                    EngineAction::TimeDemo(name) => {
                        self.start_demo_file(&name, true);
                    }
                    EngineAction::DemoJump(secs) => {
                        if let Some(d) = self.session.demo_player_mut() {
                            // `dem_jump`: seek, then pause (the module's `SetPaused(true)`).
                            let target = secs.clamp(0.0, d.total_duration());
                            d.seek(target);
                            d.set_paused(true);
                            self.demo_player_ui.current_secs = d.current_time();
                            self.demo_player_ui.state =
                                cs_client::ui::screens::DemoTransportState::Paused;
                        } else {
                            self.cvars.info("Not viewing a demo.");
                        }
                    }
                    EngineAction::DemoStart => {
                        if let Some(d) = self.session.demo_player_mut() {
                            d.seek(0.0);
                        } else {
                            self.cvars.info("Not viewing a demo.");
                        }
                    }
                    // Like the module, the flag is read when a demo loads (`playdemo`).
                    EngineAction::DemoForceHltv(force) => {
                        self.demo_force_hltv = force;
                    }
                    EngineAction::DemoSave(name) => {
                        let saved = self
                            .session
                            .demo_player_mut()
                            .and_then(|d| d.to_bytes().ok());
                        let file = format!("{}.dem", name.trim().trim_end_matches(".dem"));
                        let out_path = self
                            .config_path
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .unwrap_or_else(|| std::path::Path::new("."))
                            .join(&file);
                        match saved {
                            Some(bytes) if std::fs::write(&out_path, &bytes).is_ok() => {
                                self.cvars.info(format!("Saved demo {file}"));
                            }
                            _ => self
                                .cvars
                                .warn("Warning! Could not save game as demo file."),
                        }
                    }
                    EngineAction::SetMaster(_) => {
                        let line = ["setmaster".to_string()];
                        let running = self.session.is_local();
                        if let Some(text) = cs_cvar::engine_texts::without_server(&line, running) {
                            self.cvars.info(text);
                        }
                    }
                    EngineAction::ForceCenterView => {
                        self.camera.pitch_deg = 0.0;
                    }
                    EngineAction::ConDump => self.dump_console(),
                    EngineAction::Retry => {
                        if let Some(addr) = self.last_connect_addr.clone() {
                            self.connect_remote(&addr);
                        } else if self.session.is_local()
                            && let Some(m) = self.session.loaded_map().map(str::to_string)
                        {
                            self.start_local_map(&m);
                        } else {
                            self.cvars.warn("retry: no previous server address");
                        }
                    }
                    EngineAction::Reconnect => {
                        if self.session.is_local()
                            && let Some(m) = self.session.loaded_map().map(str::to_string)
                        {
                            self.start_local_map(&m);
                        } else if matches!(
                            self.session.state(),
                            Some(ConnState::Signon | ConnState::InGame)
                        ) {
                            // hw.dll `Host_Reconnect_f` (`0x101cec00`): a connected client
                            // keeps its channel and sends `new` again.
                            self.session.execute_local("reconnect");
                        } else if let Some(addr) = self.last_connect_addr.clone() {
                            self.connect_remote(&addr);
                        } else {
                            self.session.execute_local("reconnect");
                        }
                    }
                    // Without a server of its own the client has nothing to start again.
                    EngineAction::RestartMap if !self.session.is_local() => {}
                    EngineAction::RestartMap => {
                        if let Some(m) = self.session.loaded_map().map(str::to_string) {
                            self.start_local_map(&m);
                        }
                    }
                    EngineAction::ShutdownServer => {
                        self.end_session();
                        self.cvars.info("Server shut down.");
                    }
                    EngineAction::FullUpdate => {
                        self.session.request_full_update();
                    }
                    EngineAction::DlFile(res) => {
                        self.forward_to_server(&format!("dlfile {res}"));
                    }
                    EngineAction::Demos { kind, args } => match kind.as_str() {
                        "lastdemo" => {
                            if let Some(name) = self.last_demo.clone() {
                                self.start_demo_file(&name, false);
                            } else {
                                self.cvars.info("No previous demo played.");
                            }
                        }
                        _ => {
                            if !args.is_empty() {
                                self.demo_playlist = args;
                                self.demo_playlist_idx = 0;
                            }
                            // `demos` leaves the server before it looks at its list (hw.dll
                            // `0x101cceb0`).
                            if kind == "demos" {
                                self.end_session();
                            }
                            if self.demo_playlist.is_empty() {
                                self.cvars.info("No demos listed with startdemos");
                            } else {
                                let idx = self.demo_playlist_idx % self.demo_playlist.len();
                                let next = self.demo_playlist[idx].clone();
                                self.demo_playlist_idx = (idx + 1) % self.demo_playlist.len();
                                self.start_demo_file(&next, false);
                            }
                        }
                    },
                    EngineAction::MCache => {
                        let summary = self.session.model_list();
                        for line in summary.lines() {
                            self.cvars.info(line);
                        }
                    }
                    EngineAction::DeltaStats => {
                        let summary = self.session.delta_stats_summary();
                        for line in summary.lines() {
                            self.cvars.info(line);
                        }
                    }
                    EngineAction::DeltaClear => {
                        self.session.delta_clear();
                    }
                    EngineAction::StartMovie(name, fps) => self.start_movie(&name, fps),
                    EngineAction::EndMovie => self.end_movie(),
                    EngineAction::DemoTimescale(scale) => {
                        if let Some(p) = self.session.demo_player_mut() {
                            let s = scale.clamp(0.1, 4.0);
                            p.set_speed(s);
                            self.demo_player_ui.speed = s;
                            self.cvars.info(format!("demo_timescale: {s:.2}x"));
                        } else {
                            self.cvars.warn("demo_timescale: no demo playing");
                        }
                    }
                    EngineAction::DemoPause => {
                        if let Some(p) = self.session.demo_player_mut() {
                            p.set_paused(true);
                            self.demo_player_ui.state =
                                cs_client::ui::screens::DemoTransportState::Paused;
                        } else {
                            self.cvars.warn("demo_pause: no demo playing");
                        }
                    }
                    EngineAction::DemoResume => {
                        if let Some(p) = self.session.demo_player_mut() {
                            p.set_paused(false);
                            self.demo_player_ui.state =
                                cs_client::ui::screens::DemoTransportState::Playing;
                        } else {
                            self.cvars.warn("demo_resume: no demo playing");
                        }
                    }
                    EngineAction::DemoTogglePause => {
                        if let Some(p) = self.session.demo_player_mut() {
                            let next = !p.is_paused();
                            p.set_paused(next);
                            self.demo_player_ui.state = if next {
                                cs_client::ui::screens::DemoTransportState::Paused
                            } else {
                                cs_client::ui::screens::DemoTransportState::Playing
                            };
                        } else {
                            self.cvars.warn("demo_togglepause: no demo playing");
                        }
                    }
                    EngineAction::DemoGoto(secs) => {
                        if let Some(p) = self.session.demo_player_mut() {
                            let target = secs.clamp(0.0, p.total_duration());
                            p.seek(target);
                            self.demo_player_ui.current_secs = p.current_time();
                        } else {
                            self.cvars.warn("demo_goto: no demo playing");
                        }
                    }
                    EngineAction::VoiceScalePlayer { slot, scale } => {
                        if usize::from(slot) < self.voice_player_scales.len() {
                            let s = scale.clamp(0.0, 2.0);
                            self.voice_player_scales[usize::from(slot)] = s;
                            self.cvars
                                .info(format!("voice_scale_player[{slot}] = {s:.2}"));
                        }
                    }
                    EngineAction::ServerCmd(tokens) => {
                        let line = join_command(&tokens);
                        let running = self.session.is_local();
                        if let Some(text) = cs_cvar::engine_texts::without_server(&tokens, running)
                        {
                            self.cvars.info(text.trim_end().to_string());
                        } else if goes_to_server(&tokens, running) {
                            if self.session.in_game() {
                                self.forward_to_server(&line);
                            } else {
                                let name = &tokens[0];
                                self.cvars.info(format!("Can't \"{name}\", not connected"));
                            }
                        } else if self.session.is_local() {
                            self.server_console(&line);
                        } else {
                            match tokens.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                                // The client's own `maps` and `version`.
                                Some("maps") => {
                                    let text = cs_cvar::engine_texts::maps(
                                        &tokens[1..],
                                        &self.available_maps,
                                    );
                                    self.cvars.info(text.trim_end().to_string());
                                }
                                Some("version") => {
                                    let text = cs_cvar::engine_texts::version(10210, false);
                                    self.cvars.info(text.trim_end().to_string());
                                }
                                _ => self.server_console(&line),
                            }
                        }
                    }
                }
            }
        }
        false
    }

    /// The name with its ending, and the file in the working folder or among the game's.
    fn read_demo(&self, name: &str) -> (String, std::io::Result<Vec<u8>>) {
        let fname = if name.to_ascii_lowercase().ends_with(".dem") {
            name.to_string()
        } else {
            format!("{name}.dem")
        };
        let bytes = std::fs::read(&fname).or_else(|_| {
            self.vfs
                .as_ref()
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no vfs"))
                .and_then(|v| {
                    v.read_bytes(&fname).map_err(|e| {
                        std::io::Error::new(std::io::ErrorKind::NotFound, e.to_string())
                    })
                })
        });
        (fname, bytes)
    }

    fn start_demo_file(&mut self, raw_name: &str, timedemo: bool) {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() {
            self.cvars.warn("usage: playdemo <filename>");
            return;
        }
        let (fname, bytes) = self.read_demo(trimmed);
        match bytes {
            Ok(data) => match Session::start_demo(self.vfs.as_ref(), &data) {
                Ok(mut sess) => {
                    if let Some(p) = sess.demo_player_mut() {
                        p.set_force_hltv(self.demo_force_hltv);
                        // `CHudSpectator::Reset`: a watcher starts in the mode of the last time.
                        p.hltv_set_mode(self.cvars.get_i32("spec_mode_internal"));
                        if timedemo {
                            p.start_timedemo();
                        }
                    }
                    if let Some(p) = sess.demo_player() {
                        self.last_demo = Some(fname.clone());
                        self.demo_player_ui.load_demo(&fname);
                        self.demo_player_ui.duration_secs = p.total_duration();
                        self.demo_player_ui.total_ticks =
                            (p.total_duration() * 100.0).ceil().max(1.0) as u32;
                    }
                    self.end_session();
                    self.session = sess;
                    self.timedemo = timedemo.then(TimeDemo::default);
                    self.audio_precache_warmed = false;
                    self.menu_ui.visible = false;
                    self.sync_cursor_capture();
                }
                Err(e) => self
                    .cvars
                    .warn(format!("Failed to start demo {fname}: {e}")),
            },
            Err(e) => self.cvars.warn(format!("Couldn't open {fname}: {e}")),
        }
    }

    fn apply_demo_ui_actions(&mut self, actions: Vec<DemoUiAction>) {
        if let Some(player) = self.session.demo_player() {
            self.demo_player_ui.current_secs = player.current_time();
            self.demo_player_ui.duration_secs = player.total_duration();
            self.demo_player_ui.tick = (player.current_time() * 100.0).round().max(0.0) as u32;
        }
        for act in actions {
            match act {
                DemoUiAction::Load(name) => self.start_demo_file(&name, false),
                DemoUiAction::Stop => {
                    if self.session.is_demo() {
                        self.end_session();
                    }
                }
                DemoUiAction::TogglePause => {
                    if let Some(p) = self.session.demo_player_mut() {
                        let next = !p.is_paused();
                        p.set_paused(next);
                    }
                }
                DemoUiAction::StepBack => {
                    if let Some(p) = self.session.demo_player_mut() {
                        let target = (p.current_time() - 0.5).max(0.0);
                        p.seek(target);
                    }
                }
                DemoUiAction::StepForward => {
                    if let Some(p) = self.session.demo_player_mut() {
                        let _ = p.step_frame();
                    }
                }
                DemoUiAction::SetSpeed(spd) => {
                    if let Some(p) = self.session.demo_player_mut() {
                        p.set_speed(spd);
                    }
                }
                DemoUiAction::Seek(secs) => {
                    if let Some(p) = self.session.demo_player_mut() {
                        p.seek(secs);
                    }
                }
                DemoUiAction::JumpStart => {
                    if let Some(p) = self.session.demo_player_mut() {
                        p.seek(0.0);
                    }
                }
                DemoUiAction::JumpEnd => {
                    if let Some(p) = self.session.demo_player_mut() {
                        let end = p.total_duration();
                        p.seek(end);
                    }
                }
            }
        }
    }

    /// `status` is the server's (hw.dll `0x101cff00`): a local game prints its table with the
    /// addresses, a connected client asks its server.
    fn status(&mut self, args: &str) {
        let line = if args.is_empty() {
            "status".to_string()
        } else {
            format!("status {args}")
        };
        if let Some(out) = self.session.server_console(&line) {
            for line in out.lines() {
                self.cvars.info(line.to_string());
            }
        } else if self.session.in_game() {
            self.forward_to_server(&line);
        } else {
            self.cvars.info("Can't \"status\", not connected");
        }
    }

    fn server_console(&mut self, line: &str) {
        if line.trim().eq_ignore_ascii_case("motd") && !self.session.is_local() {
            let file = self.cvars.get_str("motdfile");
            let vfs = self.vfs.as_ref();
            let text = cs_cvar::engine_texts::motd(file, |f| vfs?.read_bytes(f).ok());
            self.cvars.info(text.trim_end().to_string());
            return;
        }
        match self.session.server_console(line) {
            Some(out) if !out.is_empty() => self.cvars.info(out.trim_end().to_string()),
            Some(_) => {}
            None => self.cvars.warn(format!(
                "\"{line}\" needs a local game (the server is elsewhere)"
            )),
        }
    }

    /// `slot1`..`slot10`: answers an open server text/VGUI menu first, then selects weapon buckets.
    /// The windows of the server never see these commands (client.dll 0x1002d900): they take the
    /// number keys themselves.
    fn select_slot(&mut self, slot: u8) {
        let digit = if slot == 10 { 0 } else { slot };
        let text_keys = self
            .session
            .with_hud(|h| {
                h.menu
                    .as_ref()
                    .filter(|m| !m.multipart && m.keys != 0 && !m.text.is_empty())
                    .map(|m| m.keys)
            })
            .flatten();
        // An open text menu takes every digit (client.dll 0x10045764) and ignores those it does
        // not offer (0x1005cc80).
        if let Some(keys) = text_keys {
            if menu_key_enabled(keys, digit) {
                self.session.send_stringcmd(&format!("menuselect {slot}"));
                self.session.with_hud_mut(|h| h.menu = None);
            }
            return;
        }
        // Never touch `h.vgui_menu` when `_vgui_menus 1` is active: the VGUI2 Buy/Team/Class
        // screen owns digit hotkeys (`B-4-2`) exclusively. Only use the text fallback when
        // `_vgui_menus 0`.
        if !self.cvars.get_bool("_vgui_menus") {
            let vgui_target = self
                .session
                .with_hud(|h| {
                    h.vgui_menu
                        .as_ref()
                        .filter(|v| !v.multipart && v.keys != 0 && menu_key_enabled(v.keys, digit))
                        .map(|v| v.menu_id)
                })
                .flatten();
            if let Some(menu_id) = vgui_target {
                let cmd = vgui_menu_select_command(menu_id, slot);
                self.session.send_stringcmd(&engine_forward(&cmd));
                self.session.with_hud_mut(|h| h.close_vgui_menu());
                return;
            }
        }
        if slot == 10 {
            return;
        }
        let bits = self.session.owned_weapons();
        let fastswitch = self.cvars.get_f32("hud_fastswitch");
        let menu = &mut self.weapon_menu;
        let step = self
            .session
            .with_hud(|hud| menu.on_slot(hud, bits, slot, fastswitch));
        self.apply_weapon_menu_step(step);
    }

    /// `invnext` / `invprev`.
    fn cycle_inventory(&mut self, forward: bool) {
        let bits = self.session.owned_weapons();
        let fastswitch = self.cvars.get_f32("hud_fastswitch");
        let menu = &mut self.weapon_menu;
        let step = self
            .session
            .with_hud(|hud| menu.cycle(hud, bits, forward, fastswitch));
        self.apply_weapon_menu_step(step);
    }

    fn apply_weapon_menu_step(&mut self, step: Option<WeaponMenuStep>) {
        let Some(step) = step else {
            return;
        };
        if let Some(sound) = step.sound {
            self.audio
                .play_by_name(self.vfs.as_ref(), sound.vfs_path(), 1.0);
        }
        if let Some(command) = step.command {
            self.session.send_stringcmd(&command);
        }
        if step.weaponselect != 0 {
            self.pending_weaponselect = step.weaponselect;
        }
    }

    /// Console `speak` and `spk`; `speak_enabled 0` keeps both silent.
    fn speak(&mut self, spec: &str, reliable: bool) {
        if self.cvars.get_bool("speak_enabled") {
            self.audio.play_sentence(self.vfs.as_ref(), spec, reliable);
        }
    }

    /// What the connection leaves to the shell of the commands and cvars a server sent.
    fn run_shell_commands(&mut self, event_loop: Option<&ActiveEventLoop>) -> bool {
        self.spec_run_resets();
        for cmd in self.session.take_shell_commands() {
            if let Some(action) = classify_shell_command(&cmd)
                && self.run_sent_action(action, event_loop)
            {
                return true;
            }
        }
        for (name, value) in self.session.take_stuffed_cvars() {
            if let Err(msg) = self.cvars.set_from_stufftext(&name, &value) {
                self.cvars.warn(msg);
            }
        }
        false
    }

    /// A command out of a recording: one of the recording client, or text its server sent.
    fn run_demo_command(
        &mut self,
        cmd: &ConsoleCommand,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        let of_client = client_command_line(cmd).map(ShellStuffAction::Client);
        if let Some(action) = of_client.or_else(|| classify_shell_command(cmd)) {
            return self.run_sent_action(action, event_loop);
        }
        if let Some(value) = cmd.args.first()
            && let Err(msg) = self.cvars.set_from_stufftext(&cmd.name, value)
        {
            self.cvars.warn(msg);
        }
        false
    }

    fn run_sent_action(
        &mut self,
        action: ShellStuffAction,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        match action {
            ShellStuffAction::PlaySound(sample) => {
                self.audio.play_console(self.vfs.as_ref(), &sample, 1.0);
            }
            ShellStuffAction::SpeakSentence { spec, reliable } => self.speak(&spec, reliable),
            ShellStuffAction::Mp3(args) => self.audio.handle_mp3_command(&args),
            ShellStuffAction::Cd(args) => self.audio.handle_cd_command(&args),
            ShellStuffAction::StopSound => self.audio.stop_all(),
            ShellStuffAction::Echo(text) => self.cvars.info(text),
            ShellStuffAction::Client(line) => {
                // The connection has noted this one for a recording.
                let typed = self.cvars.take_client_commands();
                let actions = self.cvars.execute_script(&line);
                self.cvars.take_client_commands();
                self.session.note_client_commands(typed);
                return self.process_actions(actions, event_loop);
            }
        }
        false
    }

    /// `CHudAmmo::Think`: in a game once a frame before the command, in a demo with the client data
    /// of every recorded frame (`hw.dll` `0x10197400`, `0x10199cc0`).
    fn think_weapon_menu(&mut self) {
        let attack = self.input_state.attack_down();
        let bits = self.session.owned_weapons();
        let menu = &mut self.weapon_menu;
        let step = self.session.with_hud(|hud| menu.think(hud, bits, attack));
        if let Some(step) = step.flatten() {
            self.input_state.release_attack();
            self.apply_weapon_menu_step(Some(step));
        }
    }

    /// Queues this frame's usercmd, as the original does without `cl_cmd_100hz`: one for every
    /// frame, as long as the frame.
    fn queue_usercmd(&mut self, dt: f64) {
        self.stop_even_clock();
        if !self.session.in_game() {
            self.input_state.consume_impulses();
            return;
        }
        if !self.session.is_demo() {
            self.think_weapon_menu();
        }
        let msec = self.cmd_clock.msec(dt);
        self.queue_command(msec, dt as f32);
    }

    /// Queues the command that takes everything pressed since the last one.
    fn queue_command(&mut self, msec: u8, frametime: f32) {
        let interp = self.session.interp();
        let params = CmdParams {
            msec,
            lerp_msec: self.cmd_clock.lerp_msec(interp, frametime),
            impulse: std::mem::take(&mut self.pending_impulse),
            ..CmdParams::default()
        };
        let mut cmd = self.present_command(params);
        cmd.weaponselect = std::mem::take(&mut self.pending_weaponselect);
        self.last_move = Vec3::new(cmd.forwardmove, cmd.sidemove, cmd.upmove);
        self.last_buttons = cmd.buttons;
        self.session.queue_cmd(cmd);
        self.session.set_look_yaw(self.camera.yaw_deg);
        self.input_state.consume_impulses();
    }

    /// The command of what is held and where the view looks now.
    fn present_command(&mut self, params: CmdParams) -> GoldSrcUserCmd {
        let view = Vec3::new(self.camera.pitch_deg, self.camera.yaw_deg, 0.0);
        let health = self.session.with_hud(|h| h.health).unwrap_or(0);
        let angles = command_angles(&mut self.alive_angles, health, view);
        let speeds = MoveSpeeds {
            forward: self.cvars.get_f32("cl_forwardspeed"),
            back: self.cvars.get_f32("cl_backspeed"),
            side: self.cvars.get_f32("cl_sidespeed"),
            up: self.cvars.get_f32("cl_upspeed"),
            walk_key: self.cvars.get_f32("cl_movespeedkey"),
            max: self.session.client_maxspeed(),
        };
        let params = CmdParams {
            score: health == 0 || self.hud_intermission(),
            joystick: self.cvars.get_f32("joystick") != 0.0,
            ..params
        };
        let mut held = self.input_state.held(true);
        held.mouse_move = std::mem::take(&mut self.mouse_move);
        let mut cmd = build_usercmd(&held, angles, params, &speeds);
        cmd.lightlevel = self.frame_view.light_level;
        cmd
    }

    fn handle_bound_key(
        &mut self,
        key_name: &str,
        pressed: bool,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        if pressed && self.shift_stops(key_name) {
            return true;
        }
        let mut actions = self.cvars.handle_key_bind(key_name, pressed);
        if !pressed {
            // The engine holds `+mlook` itself, so letting go of a key bound to it changes
            // nothing. Only a typed `-mlook` ends mouse look.
            actions.retain(
                |a| !matches!(a, EngineAction::ActionInput { name, .. } if name == "mlook"),
            );
        }
        if actions.is_empty() {
            return false;
        }
        let _ = self.process_actions(actions, event_loop);
        true
    }

    fn shift_stops(&self, key_name: &str) -> bool {
        self.input_state.flow.is_down("shift") && self.cvars.shift_stops_key(key_name)
    }

    /// A key goes down or up. Returns whether the menus do not get it.
    fn handle_key(
        &mut self,
        code: KeyCode,
        pressed: bool,
        repeat: bool,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        // The Keyboard page gets the next key whatever it does otherwise, as the engine's key
        // trap does for the original.
        if pressed
            && !repeat
            && self.menu_window_shown(MenuWindow::Options)
            && self.options_ui.waits_for_key()
            && let Some(name) = physical_key_to_goldsrc(code)
        {
            self.options_ui.take_key(name);
            return true;
        }

        if code == KeyCode::Backquote && pressed && !repeat {
            if self.wants_mouse_capture() && self.shift_stops("`") {
                return true;
            }
            self.console_key();
            self.sync_cursor_capture();
            return true;
        }

        if code == KeyCode::Escape && pressed && !repeat {
            let comes_back = !self.session.is_active() && !self.console_ui.open;
            let _ = self.process_actions(vec![EngineAction::ToggleMenu], event_loop);
            if comes_back {
                self.console_ui.come_back();
            }
            return true;
        }

        let Some(key_name) = physical_key_to_goldsrc(code) else {
            return false;
        };
        // The numbers belong to the menu, whatever they are bound to.
        if pressed
            && digit_of(code).is_none()
            && self.buy_grid_on_top()
            && self.buy_grid_takes_key(key_name, repeat, event_loop)
        {
            // The key that closed the menu must not open it again when it repeats.
            self.input_state.flow.key(key_name, true, false);
            return true;
        }

        if pressed
            && !repeat
            && self.server_window_has_keys()
            && !self.buy_grid_on_top()
            && self.server_window_takes_key(key_name, event_loop)
        {
            return true;
        }

        // The duck key closes the menu of a spectator, but not while one of its lists is open.
        if pressed
            && self.spectator_menu_on_top()
            && self.spectator_ui.duck_closes()
            && is_duck_key(&self.cvars, key_name)
        {
            self.input_state.flow.key(key_name, true, true);
            if !repeat {
                self.spectator_ui.close_menu();
                self.sync_cursor_capture();
            }
            return true;
        }

        let menu = !self.wants_mouse_capture();
        let Some(pressed) = self.input_state.flow.key(key_name, pressed, menu) else {
            return !menu;
        };
        if menu {
            self.handle_bound_key(key_name, pressed, event_loop);
            return false;
        }

        // Classic text `ShowMenu` (radio `Z`/`X`/`C`, `_vgui_menus 0` buy/team, AMXX/Python mods)
        // takes the digit keys its mask enables without switching weapons.
        // VGUI2 Buy/Team/Class (`_vgui_menus 1`) is NEVER intercepted here — `BuyClassTeamMenuUi`
        // handles `1..9`, `0`, `A`, `R`, `Tab`, `Up`, `Down`, `Enter`, `Escape` exclusively.
        if pressed && let Some(digit) = digit_of(code) {
            let text_keys = self
                .session
                .with_hud(|h| {
                    h.menu
                        .as_ref()
                        .filter(|m| !m.multipart && m.keys != 0 && !m.text.is_empty())
                        .map(|m| m.keys)
                })
                .flatten();
            if let Some(keys) = text_keys
                && menu_key_enabled(keys, digit)
            {
                let n = if digit == 0 { 10 } else { digit };
                self.session.send_stringcmd(&format!("menuselect {n}"));
                self.session.with_hud_mut(|h| h.menu = None);
                return true;
            }
            if !self.cvars.get_bool("_vgui_menus") {
                let vgui_target = self
                    .session
                    .with_hud(|h| {
                        h.vgui_menu
                            .as_ref()
                            .filter(|v| {
                                !v.multipart && v.keys != 0 && menu_key_enabled(v.keys, digit)
                            })
                            .map(|v| v.menu_id)
                    })
                    .flatten();
                if let Some(menu_id) = vgui_target {
                    let n = if digit == 0 { 10 } else { digit };
                    let cmd = vgui_menu_select_command(menu_id, n);
                    self.session.send_stringcmd(&engine_forward(&cmd));
                    self.session.with_hud_mut(|h| h.close_vgui_menu());
                    return true;
                }
            }
        }

        self.handle_bound_key(key_name, pressed, event_loop)
    }

    /// A mouse button goes down or up. Returns whether the menus do not get it.
    fn handle_mouse_button(
        &mut self,
        button: MouseButton,
        pressed: bool,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        let menu = !self.wants_mouse_capture();
        if let Some(name) = mouse_button_to_goldsrc(button) {
            let heard = self.input_state.flow.button(name, pressed, menu);
            self.run_buttons(heard, event_loop);
        }
        !menu
    }

    fn run_buttons(&mut self, heard: Vec<(String, bool)>, event_loop: Option<&ActiveEventLoop>) {
        for (name, pressed) in heard {
            let _ = self.handle_bound_key(&name, pressed, event_loop);
        }
    }

    /// The window gets or loses the focus.
    fn focus_changed(&mut self, focused: bool, event_loop: Option<&ActiveEventLoop>) {
        self.audio.set_focus(focused);
        if focused {
            let menu = !self.wants_mouse_capture();
            let heard = self.input_state.flow.focus_gained(menu);
            self.run_buttons(heard, event_loop);
            return;
        }
        self.release_cursor();
        self.pending_mouse_delta = (0.0, 0.0);
        for key in self.input_state.flow.focus_lost() {
            let _ = self.handle_bound_key(&key, false, event_loop);
        }
    }

    /// The scoreboard rows from the HUD state.
    fn score_rows(&self, names: &BTreeMap<u8, String>) -> (Vec<ScoreRow>, i16, i16) {
        let bots = self.session.bot_slots();
        let local_slot = self.session.local_slot();
        self.session
            .with_hud(|hud| build_score_rows(hud, names, &bots, local_slot))
            .unwrap_or_default()
    }

    fn apply_view_angle_updates(&mut self) {
        for upd in self.session.take_view_angle_updates() {
            match upd {
                ViewAngleUpdate::Set(angles) => {
                    if angles.x.is_finite() {
                        self.camera.pitch_deg = angles.x.clamp(-89.0, 89.0);
                    }
                    if angles.y.is_finite() {
                        self.camera.yaw_deg = angles.y.rem_euclid(360.0);
                    }
                }
                ViewAngleUpdate::AddYaw(yaw) => {
                    if yaw.is_finite() {
                        self.camera.yaw_deg = (self.camera.yaw_deg + yaw).rem_euclid(360.0);
                    }
                }
            }
        }
        // A demo sets the view angles of the client in every frame.
        if let Some(angles) = self.session.demo_view_angles().filter(|a| a.is_finite()) {
            self.camera.pitch_deg = angles.x;
            self.camera.yaw_deg = angles.y.rem_euclid(360.0);
        }
    }

    /// `m_rawinput 0` on a platform that can read the cursor.
    fn cursor_look_selected(&self) -> bool {
        self.cursor_look.is_some() && !self.cvars.get_bool("m_rawinput")
    }

    /// A raw motion event of the mouse. With `m_rawinput 0` the cursor is read instead.
    fn raw_mouse_motion(&mut self, dx: f64, dy: f64) {
        if !self.cursor_look_selected() {
            self.accumulate_raw_mouse_delta(dx, dy);
        }
    }

    /// Accumulates raw OS mouse counts for low-latency same-frame sampling before
    /// `queue_usercmd` and camera matrix construction (matching GoldSrc `IN_MouseMove`).
    fn accumulate_raw_mouse_delta(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() {
            self.pending_mouse_delta.0 += dx;
        }
        if dy.is_finite() {
            self.pending_mouse_delta.1 += dy;
        }
    }

    /// Applies the frame's accumulated raw mouse delta to `self.camera` (and `+strafe`),
    /// honoring `m_filter`, `m_customaccel*`, `zoom_sensitivity_ratio`, `m_yaw`/`m_pitch`,
    /// and `cl_pitchup`/`cl_pitchdown`.
    fn sample_accumulated_mouse_delta(&mut self) {
        let (raw_x64, raw_y64) = std::mem::take(&mut self.pending_mouse_delta);
        let raw = (raw_x64 as f32, raw_y64 as f32);
        self.turn_by_mouse(raw, 1.0);
        self.prev_mouse_delta = raw;
    }

    /// Turns the view by the way of the mouse in a frame. `m_filter` mixes it with that of the frame
    /// before, of which `before` counts.
    fn turn_by_mouse(&mut self, (raw_dx, raw_dy): (f32, f32), before: f32) {
        let (fx, fy) = if self.cvars.get_bool("m_filter") {
            let (px, py) = self.prev_mouse_delta;
            ((raw_dx + px * before) * 0.5, (raw_dy + py * before) * 0.5)
        } else {
            (raw_dx, raw_dy)
        };
        if fx == 0.0 && fy == 0.0 {
            return;
        }
        self.apply_processed_mouse_delta(fx, fy);
    }

    /// Turns the view by `dt` seconds of the turn keys and puts the yaw on the grid of the angles,
    /// as every frame does before it takes the mouse.
    fn turn_by_keys(&mut self, dt: f32) {
        if !self.is_in_game() {
            return;
        }
        let params = KeyboardLookParams {
            dt,
            yawspeed: finite_or(self.cvars.get_f32("cl_yawspeed"), 210.0),
            pitchspeed: finite_or(self.cvars.get_f32("cl_pitchspeed"), 225.0),
            anglespeedkey: finite_or(self.cvars.get_f32("cl_anglespeedkey"), 0.67),
            pitch_up: finite_or(self.cvars.get_f32("cl_pitchup"), 89.0),
            pitch_down: finite_or(self.cvars.get_f32("cl_pitchdown"), 89.0),
        };
        self.input_state.turn_by_keyboard(&mut self.camera, &params);
        if !self.input_state.active_actions.contains("strafe") {
            self.camera.snap_yaw_to_grid();
        }
    }

    /// The move of the frame, `client.dll` `0x10035f30`: with `+strafe` (or `lookstrafe` during
    /// mouse look) sideways motion moves instead of turning; vertical motion pitches during mouse
    /// look without `+strafe`, and moves otherwise.
    fn apply_processed_mouse_delta(&mut self, fx: f32, fy: f32) {
        let m_yaw = self.cvars.get_f32("m_yaw");
        let m_pitch = self.cvars.get_f32("m_pitch");
        let (x, y) = scale_mouse_move(
            fx,
            fy,
            finite_or(self.cvars.get_f32("sensitivity"), 3.0).max(0.0),
            self.mouse_sens_scale,
            &MouseAccel {
                mode: self.cvars.get_f32("m_customaccel"),
                scale: finite_or(self.cvars.get_f32("m_customaccel_scale"), 0.04),
                max: finite_or(self.cvars.get_f32("m_customaccel_max"), 0.0),
                exponent: finite_or(self.cvars.get_f32("m_customaccel_exponent"), 1.0),
            },
            m_yaw,
            m_pitch,
        );
        let strafe = self.input_state.active_actions.contains("strafe");
        let mlook = !self.input_state.mlook_off;
        let mut right = 0.0;
        let mut down = 0.0;
        if strafe || (mlook && self.cvars.get_bool("lookstrafe")) {
            self.mouse_move.y += finite_or(self.cvars.get_f32("m_side"), 0.8) * x;
        } else {
            right = m_yaw * x;
        }
        if mlook && !strafe {
            down = m_pitch * y;
        } else {
            let amount = finite_or(self.cvars.get_f32("m_forward"), 1.0) * y;
            if strafe && self.is_noclipping() {
                self.mouse_move.z -= amount;
            } else {
                self.mouse_move.x -= amount;
            }
        }
        self.camera.turn(
            right,
            down,
            self.cvars.get_f32("cl_pitchup"),
            self.cvars.get_f32("cl_pitchdown"),
        );
    }

    /// `V_DriftPitch`: without mouse look the view returns to the ideal pitch.
    fn drift_pitch(&mut self, dt: f32) {
        if self.input_state.looks_up_or_down() {
            self.pitch_drift.stop();
        }
        if !self.input_state.mlook_off || self.hud_intermission() {
            return;
        }
        let Some(body) = self.session.pitch_drift_body() else {
            return;
        };
        let frame = DriftFrame {
            frametime: dt,
            grounded: body.onground && !self.is_noclipping(),
            forwardmove: self.last_move.x,
            forwardspeed: self.cvars.get_f32("cl_forwardspeed"),
            centermove: self.cvars.get_f32("v_centermove"),
            centerspeed: self.cvars.get_f32("v_centerspeed"),
            idealpitch: body.idealpitch,
        };
        self.camera.pitch_deg = self.pitch_drift.step(self.camera.pitch_deg, &frame);
    }

    /// Only a server in this process tells; a remote `noclip` counts as walking.
    fn is_noclipping(&mut self) -> bool {
        let Some(slot) = self.session.local_slot() else {
            return false;
        };
        self.session
            .with_local_game_mut(|game| {
                game.edicts()
                    .by_index(u16::from(slot) + 1)
                    .is_some_and(|(_, e)| e.vars.movetype == MOVETYPE_NOCLIP)
            })
            .unwrap_or(false)
    }

    /// What the frame rate rules need to know about the session. A local game never counts as
    /// connecting.
    fn host_state(&self) -> HostState {
        match self.session.state() {
            None => HostState::Disconnected,
            Some(state) if state.is_terminal() => HostState::Disconnected,
            Some(ConnState::InGame) => HostState::Active,
            Some(_) if self.session.is_local() => HostState::Active,
            Some(_) => HostState::Connecting,
        }
    }

    /// The shortest frame the current cvars allow.
    fn frame_target(&self) -> Duration {
        if self.fixed_frame_seconds().is_some() || self.timedemo.is_some() {
            return Duration::ZERO;
        }
        let fps_max = finite_or(self.cvars.get_f32("fps_max"), 100.0);
        let fps_override = self.cvars.get_bool("fps_override");
        let max_clients = self.session.max_clients();
        if self.cvars.get_bool("cl_cmd_100hz") && self.plays_in_front() {
            return even_clock_fps_limit(fps_max, fps_override, max_clients).map_or_else(
                || FramePacer::no_limit(self.timescale()),
                |fps| FramePacer::target(fps, self.timescale()),
            );
        }
        let fps = effective_fps_limit(
            fps_max,
            fps_override,
            self.cvars.get_bool("gl_vsync"),
            self.host_state(),
            max_clients,
        );
        FramePacer::target(fps, self.timescale())
    }

    /// The game is on the screen and has the focus: no main menu, no console, nothing loading.
    fn plays_in_front(&self) -> bool {
        self.is_in_game()
            && !(self.menu_ui.visible || self.console_ui.open || self.loading_ui.visible)
            && self.mouse_window().is_none_or(|(focused, _)| focused)
    }

    /// Scales the time of a frame. A server elsewhere keeps its own time, so it is 1 there.
    fn timescale(&self) -> f32 {
        if self.session.remote_udp_addr().is_some() {
            return 1.0;
        }
        finite_or(self.cvars.get_f32("host_timescale"), 1.0).clamp(0.05, 10.0)
    }

    fn render_and_step(&mut self, event_loop: Option<&ActiveEventLoop>) -> bool {
        let now = self.frame_due.take().unwrap_or_else(Instant::now);
        let elapsed = now.saturating_duration_since(self.last_frame);
        // `f64` up to the usercmd: `msec` carries its remainder.
        let fixed = self.fixed_frame_seconds();
        let real_dt = fixed.unwrap_or_else(|| frame_seconds(elapsed, self.timescale()));
        if fixed.is_some() {
            self.clock_shift += real_dt - elapsed.as_secs_f64();
        }
        let frame_dt = if self.last_connect_addr.is_none() {
            self.headless_fixed_dt.map_or(real_dt, f64::from)
        } else {
            real_dt
        };
        let dt = frame_dt as f32;
        self.last_frame = now;
        self.even.waited |= std::mem::take(&mut self.even.live);

        if self.headless_fixed_dt.is_some() {
            self.headless_time_sec += dt;
        }
        self.poll_rcon();
        // `FCVAR_SPONLY` locks apply while the running game has more than one client slot.
        // Cheats are on for a server this process hosts when its own `sv_cheats` is set; a
        // remote server says it itself, whatever the player types.
        let multiplayer = self.session.max_clients() > 1;
        let server_cheats = self.session.server_cheats();
        if server_cheats != self.server_cheats {
            self.server_cheats = server_cheats;
            if let Some(on) = server_cheats {
                self.cvars.set("sv_cheats", if on { "1" } else { "0" });
            }
        }
        let cheats = if self.session.remote_udp_addr().is_some() {
            server_cheats == Some(true)
        } else {
            self.cvars.get_bool("sv_cheats")
        };
        self.cvars.set_exec_context(cs_cvar::CvarSetContext {
            multiplayer,
            cheats_enabled: cheats,
            trusted: false,
            own_server: self.session.is_local(),
        });
        if multiplayer {
            cs_cvar::original::lock_for_multiplayer(&mut self.cvars, cheats);
        }

        for line in std::mem::take(&mut self.put_back) {
            let actions = self.cvars.execute_script(&line);
            if self.process_actions(actions, event_loop) {
                return true;
            }
        }
        // The even clock counts a `wait` by its commands.
        let wait_actions = if self.has_even_clock() {
            Vec::new()
        } else {
            self.cvars.tick_wait_queue()
        };
        if !wait_actions.is_empty() && self.process_actions(wait_actions, event_loop) {
            return true;
        }
        self.sync_client_cvars_to_session(false);
        // The stufftext command buffer resolves the user's aliases (`alias` / `+alias`).
        self.session.set_aliases(self.cvars.alias_pairs());
        // `Cbuf_Execute` (hw.dll `0x101b4cf0`): one command of what the server sent, before the
        // user command is made.
        self.session.run_server_command();
        if self.run_shell_commands(event_loop) {
            return true;
        }

        // 1. Apply pending server-forced view angles, keyboard turn/look, and latest raw mouse
        //    `dx/dy` immediately before `queue_usercmd` so this frame's motion hits same-frame!
        self.cvars.set_forward_unknown(self.session.is_active());
        self.apply_view_angle_updates();
        let even = self.has_even_clock();
        if even {
            // Every command takes its own part of the motion, and the picture the rest.
        } else if self.hud_intermission() {
            // The map is over: the view is the intermission camera, mouse and keyboard look
            // are frozen (the motion is dropped, not queued for after the intermission).
            self.pending_mouse_delta = (0.0, 0.0);
            self.prev_mouse_delta = (0.0, 0.0);
        } else {
            self.turn_by_keys(dt);
            if self.wants_mouse_capture() {
                self.sample_accumulated_mouse_delta();
            }
        }
        self.think_third_person_camera();
        if !even {
            self.queue_usercmd(frame_dt);
        }
        // What the demo recorded as typed or pressed goes through the console a frame later, like
        // the text a server sends (`CL_ReadDemoMessage`): one command in each.
        if let Some(cmd) = self.session.next_demo_command().and_then(|c| tokenize(&c))
            && self.run_demo_command(&cmd, event_loop)
        {
            return true;
        }
        let ran = self.cvars.take_client_commands();
        self.session.note_client_commands(ran);
        if !even {
            self.session.advance(frame_dt);
        } else if self.advance_evenly(frame_dt, event_loop) {
            return true;
        }
        if self.is_in_game() {
            self.cvars.apply_joysupported();
        }
        self.poll_local_servers(now);
        let game_ui = self.menu_ui.visible || self.console_ui.open;
        let buy_menu = self.buy_team_class_ui.is_buy_menu();
        for cmd in self
            .pause_notices
            .update(self.is_in_game(), game_ui, buy_menu)
        {
            self.session.send_stringcmd(cmd);
        }
        if let Some(run) = &mut self.timedemo {
            run.frame(now);
        }
        if self.session.take_demo_client_data_read() {
            self.think_weapon_menu();
        }
        if !self.session.is_recording() {
            // The connection ended, and the recording with it.
            self.finish_demo();
        }
        self.apply_view_angle_updates();
        if self.session.demo_finished() {
            // `Host_EndGame`: back to the main menu.
            if self.cvars.get_f32("developer") > 0.0 {
                self.cvars.info("Host_EndGame: End of demo.");
            }
            self.end_session();
            self.audio.handle_cd_command(&["stop".to_string()]);
            self.demo_player_ui.state = cs_client::ui::screens::DemoTransportState::Stopped;
        }
        self.drift_pitch(dt);
        self.look_ahead();
        self.count_effect_steps(frame_dt);

        for um in self.session.drain_unknown_usermsgs() {
            self.ingest_mod_usermsg(&um.name, &um.payload);
        }
        for err in self.mod_transfer.take_errors() {
            self.cvars.warn(format!("Mod download error: {err}"));
        }
        for cmd in self.mod_transfer.take_outgoing_commands() {
            self.session.send_stringcmd(&cmd);
        }
        for cmd in self.mod_host.take_execs() {
            self.session.send_stringcmd(&cmd);
        }

        // The connection ended (kicked, timed out, rejected, the server shut down).
        if let Some(state) = self.session.state() {
            if state.is_terminal() {
                let reason = match &state {
                    ConnState::Rejected(why) | ConnState::Disconnected(why) => Some(why.clone()),
                    _ => None,
                };
                let redirect = match &state {
                    ConnState::Redirect(addr) => Some(addr.clone()),
                    _ => None,
                };
                // What the server said in the same packet still belongs to the game that ends.
                for line in self.session.take_console_lines() {
                    self.cvars.info(line);
                }
                self.end_session();
                if let Some(addr) = redirect {
                    // Retail `S2C_REDIRECT`: "Redirecting connection to %s." then `connect`.
                    self.cvars
                        .info(format!("Redirecting connection to {addr}."));
                    self.connect_remote(&addr);
                } else if let Some(why) = reason {
                    // `COM_ExplainDisconnection` (hw.dll `0x101b77b0`): the reason alone, and
                    // only when it is not one of the menu's own texts.
                    if why != cs_clientcore::connection::SERVER_TIMEOUT_REASON {
                        self.cvars.info(why.clone());
                    }
                    if why == cs_clientcore::connection::BAD_PASSWORD_REJECT_REASON
                        || why.to_ascii_lowercase().contains("bad password")
                        || why.to_ascii_lowercase().contains("invalid password")
                    {
                        self.password_ui.open = true;
                    } else {
                        self.disconnect_err_ui
                            .trigger(end_of_connection(&state, why));
                    }
                }
            } else if !matches!(state, ConnState::InGame) {
                self.loading_ui.visible = true;
                let loads = self.session.download_progress();
                let tries = self.session.connect_tries();
                self.loading_ui.follow(&state, tries, loads);
            } else {
                self.loading_ui.visible = false;
            }
        } else {
            self.loading_ui.visible = false;
        }

        // The server named its map: load it before the first frame is predicted.
        if let Some(map) = self.session.server_map()
            && self.session.loaded_map() != Some(map.as_str())
            && let Err(err) = self.load_map(&map)
        {
            self.end_without_map(&map, &err);
        }

        if self.run_shell_commands(event_loop) {
            return true;
        }
        self.cvars.set_forward_unknown(self.session.is_active());
        for line in self.session.take_console_lines() {
            self.cvars.info(line);
        }

        let time_sec = if self.headless_fixed_dt.is_some() {
            self.headless_time_sec
        } else {
            self.host_seconds() as f32
        };
        if let Some(file) = &mut self.console_file {
            file.write(&self.cvars);
        }
        let in_game = self.is_in_game();
        let mut actions = Vec::new();
        if in_game && !self.was_in_game {
            actions = cs_cvar::original::run_connect_command(&mut self.cvars);
        }
        self.was_in_game = in_game;
        let own_map = self.session.own_server_map();
        if own_map != self.own_server_map {
            if self.own_server_map.is_some() {
                actions.extend(cs_cvar::original::run_disconnect_config(&mut self.cvars));
            }
            self.own_server_map = own_map;
        }
        if !actions.is_empty() && self.process_actions(actions, event_loop) {
            return true;
        }
        self.scores_over_window = self.server_window_hidden();
        // `CHudScoreboard`: the scoreboard is shown for the whole intermission.
        let show_scores = (self.input_state.active_actions.contains("showscores")
            || self.scoreboard_toggled
            || self.hud_intermission())
            && in_game
            && !self.menu_ui.visible;
        let master = finite_or(self.cvars.get_f32("volume"), 1.0).clamp(0.0, 1.0);
        let suit_vol = finite_or(self.cvars.get_f32("suitvolume"), 0.25).clamp(0.0, 1.0);
        let room_off = self.cvars.get_bool("room_off");
        let occ_factor = finite_or(self.cvars.get_f32("s_occfactor"), 0.0).clamp(0.0, 0.9);
        let lerping = self.cvars.get_bool("s_lerping");
        let hisound = self.cvars.get_bool("hisound");
        let mp3_vol = finite_or(self.cvars.get_f32("mp3volume"), 0.8).clamp(0.0, 1.0);
        let bgm_enabled = self.cvars.get_bool("bgmvolume");
        let mp3_fade = finite_or(self.cvars.get_f32("mp3fadetime"), 2.0).clamp(0.0, 30.0);
        self.audio.set_params(
            master,
            suit_vol,
            room_off,
            occ_factor,
            lerping,
            hisound,
            mp3_vol,
            bgm_enabled,
            mp3_fade,
        );
        self.audio
            .set_snd_occlusion(self.cvars.get_bool("snd_occlusion"));
        self.audio
            .set_room_type(finite_or(self.cvars.get_f32("room_type"), 0.0));
        self.audio
            .set_water_room_type(finite_or(self.cvars.get_f32("waterroom_type"), 14.0));
        if let Some((room_type, values)) = self
            .room_cvars
            .update(&mut self.cvars, self.frame_view.waterlevel > 2)
        {
            self.audio.set_room_values(room_type, values);
        }
        self.audio
            .set_load_as_8bit(self.cvars.get_bool("loadas8bit"));
        self.audio.set_voice_params(
            finite_or(self.cvars.get_f32("voice_overdrive"), 2.0),
            finite_or(self.cvars.get_f32("voice_overdrivefadetime"), 0.4),
            finite_or(self.cvars.get_f32("voice_fadeouttime"), 0.1),
        );
        self.audio.set_nosound(self.cvars.get_bool("nosound"));
        if self.cvars.get_bool("snd_show") {
            for line in self.audio.format_sound_list().lines() {
                self.cvars.info(line);
            }
        }
        let want_menu_music = !self.session.is_active()
            && self.launch.auto_screenshot.is_none()
            && self.launch.record_dir.is_none();
        self.audio.sync_menu_music(
            self.vfs.as_ref(),
            want_menu_music,
            mp3_vol,
            bgm_enabled,
            mp3_fade,
            dt,
        );

        let default_fov = finite_or(self.cvars.get_f32("default_fov"), 90.0);

        // 2. The frame of the session (reusing `self.frame_view` via `build_view_into`).
        let mut has_view = false;
        if in_game {
            if !self.audio_precache_warmed {
                self.audio_precache_warmed = true;
                if let Some(vfs) = self.vfs.as_ref() {
                    let audio = &mut self.audio;
                    let warmed = self
                        .session
                        .with_precache(|precache| audio.warmup_precache(vfs, precache))
                        .unwrap_or(0);
                    if warmed > 0 {
                        info!(warmed, "Pre-decoded signon precache WAVs into audio cache");
                    }
                }
            }
            if !self.render_precache_warmed {
                self.render_precache_warmed = true;
                if let (Some(vfs), Some(rt)) = (self.vfs.as_ref(), self.runtime.as_mut()) {
                    let (mdl_owned, spr_owned): (Vec<String>, Vec<String>) = self
                        .session
                        .with_precache(|precache| {
                            let mut mdls = Vec::new();
                            let mut sprs = Vec::new();
                            for entry in precache.models.values() {
                                let lower = entry.name.to_ascii_lowercase();
                                if lower.ends_with(".mdl") {
                                    mdls.push(entry.name.clone());
                                } else if lower.ends_with(".spr") {
                                    sprs.push(entry.name.clone());
                                }
                            }
                            (mdls, sprs)
                        })
                        .unwrap_or_default();
                    let mdl_refs: Vec<&str> = mdl_owned.iter().map(String::as_str).collect();
                    let spr_refs: Vec<&str> = spr_owned.iter().map(String::as_str).collect();
                    let _ = rt.renderer.prewarm_assets(vfs, &mdl_refs, &spr_refs, &[]);
                    self.session.view.share_models(rt.renderer.studio_models());
                    self.session.view.warm_effect_sprites(vfs, &spr_refs);
                    let height =
                        (rt.window.as_ref()).map_or(self.launch.height, |w| w.inner_size().height);
                    self.vgui_rt.warm_game_panels(&rt.egui_ctx, vfs, height);
                }
            }
            self.in_game_frames += 1;
            if let Some(ui_mode) = self.launch.startup_ui.clone() {
                let m = ui_mode.to_ascii_lowercase();
                if matches!(
                    m.as_str(),
                    "hud" | "buy" | "buy:rifles" | "scoreboard" | "commandmenu" | "chat"
                ) {
                    if self.in_game_frames == 1 {
                        self.cvars.set("hud_saytext_time", "0");
                        self.session.send_stringcmd("setinfo _ah 0");
                        if m == "buy:rifles" {
                            let _ = self.session.server_console("mp_startmoney 16000");
                        }
                    } else if self.in_game_frames == 2 {
                        self.session.send_stringcmd("jointeam 2");
                    } else if self.in_game_frames == 6 {
                        self.session.send_stringcmd("joinclass 1");
                    } else if self.in_game_frames == 14 {
                        self.close_server_windows();
                        match m.as_str() {
                            "buy" => {
                                self.cvars.set("_vgui_menus", "1");
                                self.feeds.center = None;
                                self.buy_team_class_ui.open_kind(VguiMenuKind::Buy, true);
                            }
                            "buy:rifles" => {
                                self.cvars.set("_vgui_menus", "1");
                                self.cvars.set("hud_saytext_time", "0");
                                self.feeds.center = None;
                                self.session.with_hud_mut(|h| h.hud_texts.clear());
                                self.buy_team_class_ui
                                    .open_kind_fresh(VguiMenuKind::BuyRifles, true);
                                self.buy_team_class_ui.hovered_class = Some("m4a1".to_string());
                            }
                            "scoreboard" => {
                                self.cvars.set("hud_saytext_time", "0");
                                self.feeds.center = None;
                                self.session.with_hud_mut(|h| h.hud_texts.clear());
                                self.scoreboard_toggled = true;
                            }
                            "commandmenu" => self.command_menu_ui.set_open(true),
                            "chat" => self.chat_ui.open_chat(false),
                            _ => {}
                        }
                        if m != "hud" {
                            self.startup_ui_applied = true;
                        }
                        self.sync_cursor_capture();
                    } else if m == "hud" && self.in_game_frames == 90 {
                        self.startup_ui_applied = true;
                    }
                } else if matches!(
                    m.as_str(),
                    "ak47"
                        | "drop:ak47"
                        | "m4a1:silenced"
                        | "awp:scope"
                        | "aug:zoom"
                        | "blood:bot"
                        | "preview"
                ) {
                    let is_t = matches!(m.as_str(), "ak47" | "drop:ak47" | "preview");
                    if self.in_game_frames == 1 {
                        let _ = self.session.server_console("mp_startmoney 16000");
                        let _ = self.session.server_console("mp_freezetime 0");
                        if m == "blood:bot" {
                            let _ = self.session.server_console("bot_stop 1");
                            let _ = self.session.server_console("bot_add_t");
                        } else if m == "preview" {
                            let _ = self.session.server_console("bot_quota 9");
                        }
                    } else if self.in_game_frames == 2 {
                        self.session
                            .send_stringcmd(if is_t { "jointeam 1" } else { "jointeam 2" });
                    } else if self.in_game_frames == 6 {
                        self.session.send_stringcmd("joinclass 1");
                    } else if self.in_game_frames == 12 && m != "preview" {
                        self.close_server_windows();
                        match m.as_str() {
                            "ak47" | "drop:ak47" => self.session.send_stringcmd("ak47"),
                            "m4a1:silenced" | "blood:bot" => self.session.send_stringcmd("m4a1"),
                            "awp:scope" => self.session.send_stringcmd("awp"),
                            "aug:zoom" => self.session.send_stringcmd("aug"),
                            _ => {}
                        }
                        self.sync_cursor_capture();
                    } else if m == "preview" {
                        if self.in_game_frames == 220 {
                            self.cvars.set("hud_saytext_time", "0");
                            self.session.send_stringcmd("setinfo _ah 0");
                            self.close_server_windows();
                            self.feeds.center = None;
                            self.session.with_hud_mut(|h| h.hud_texts.clear());
                            self.session.send_stringcmd("ak47");
                            self.session.send_stringcmd("primammo");
                            self.session.send_stringcmd("vesthelm");
                            self.sync_cursor_capture();
                        } else if self.in_game_frames == 246 {
                            let mut chosen_yaw = self.camera.yaw_deg;
                            let mut best_dist = 0.0f32;
                            let mut dir = Vec3::X;
                            let coll_opt = self.session.collision().cloned();
                            let _ = self.session.with_local_game_mut(|local| {
                                let local_pos = {
                                    let srv = local.server();
                                    let local_id = srv.edicts().client(0);
                                    srv.edicts()
                                        .get(local_id)
                                        .map(|e| e.vars.origin)
                                        .unwrap_or(Vec3::ZERO)
                                };
                                if let Some(coll) = coll_opt.as_deref() {
                                    for deg in (0..360).step_by(10) {
                                        let r = (deg as f32).to_radians();
                                        let d = Vec3::new(r.cos(), r.sin(), 0.0);
                                        let tr = coll.trace_world(
                                            local_pos + Vec3::new(0.0, 0.0, 22.0),
                                            local_pos + d * 420.0 + Vec3::new(0.0, 0.0, 22.0),
                                            cs_pm::collision::Hull::Standing,
                                        );
                                        let dist = tr.fraction * 420.0;
                                        if dist > best_dist {
                                            best_dist = dist;
                                            dir = d;
                                            chosen_yaw = deg as f32;
                                        }
                                    }
                                }
                                let place_dist = (best_dist * 0.55).clamp(110.0, 220.0);
                                let target_pos = local_pos + dir * place_dist;
                                let local_team = local
                                    .cs_game()
                                    .state()
                                    .players
                                    .first()
                                    .and_then(|o| o.as_ref())
                                    .map(|p| p.team);
                                let max_c = local.server().config().max_clients;
                                let mut enemy_slot = None;
                                for slot in 1..max_c {
                                    let is_enemy = local
                                        .cs_game()
                                        .state()
                                        .players
                                        .get(usize::from(slot))
                                        .and_then(|o| o.as_ref())
                                        .is_some_and(|p| Some(p.team) != local_team);
                                    let id = local.server().edicts().client(slot);
                                    if is_enemy
                                        && local
                                            .server()
                                            .edicts()
                                            .get(id)
                                            .is_some_and(|e| e.vars.health > 0.0)
                                    {
                                        enemy_slot = Some(slot);
                                        break;
                                    }
                                }
                                if let Some(slot) = enemy_slot {
                                    if let Some(p) = local
                                        .cs_game_mut()
                                        .state_mut()
                                        .players
                                        .get_mut(usize::from(slot))
                                        .and_then(|o| o.as_mut())
                                    {
                                        p.kevlar = Default::default();
                                        p.armor = 0.0;
                                    }
                                    local.server_mut().set_client_origin(slot, target_pos);
                                }
                            });
                            self.camera.yaw_deg = chosen_yaw;
                            self.camera.pitch_deg = 1.5;
                        } else if self.in_game_frames == 248 {
                            self.feeds.center = None;
                            self.session.with_hud_mut(|h| h.hud_texts.clear());
                            self.startup_ui_applied = true;
                        } else if (249..=288).contains(&self.in_game_frames) {
                            self.session.with_hud_mut(|h| h.hud_texts.clear());
                            // Track the nearest alive enemy bot within sightline so bursts land cleanly.
                            let mut aim: Option<(f32, f32)> = None;
                            let _ = self.session.with_local_game_mut(|local| {
                                let local_id = local.server().edicts().client(0);
                                let local_eye = local
                                    .server()
                                    .edicts()
                                    .get(local_id)
                                    .map(|e| e.vars.origin + Vec3::new(0.0, 0.0, 17.0))
                                    .unwrap_or(Vec3::ZERO);
                                let local_team = local
                                    .cs_game()
                                    .state()
                                    .players
                                    .first()
                                    .and_then(|o| o.as_ref())
                                    .map(|p| p.team);
                                let max_c = local.server().config().max_clients;
                                let mut best_d2 = 380.0f32 * 380.0;
                                for slot in 1..max_c {
                                    let is_enemy = local
                                        .cs_game()
                                        .state()
                                        .players
                                        .get(usize::from(slot))
                                        .and_then(|o| o.as_ref())
                                        .is_some_and(|p| Some(p.team) != local_team);
                                    if !is_enemy {
                                        continue;
                                    }
                                    let id = local.server().edicts().client(slot);
                                    if let Some(ent) = local.server().edicts().get(id)
                                        && ent.vars.health > 0.0
                                    {
                                        let target = ent.vars.origin + Vec3::new(0.0, 0.0, 12.0);
                                        let delta = target - local_eye;
                                        let d2 = delta.length_squared();
                                        if d2 > 16.0 && d2 < best_d2 {
                                            best_d2 = d2;
                                            let horiz = (delta.x * delta.x + delta.y * delta.y)
                                                .sqrt()
                                                .max(1.0);
                                            let yaw = delta.y.atan2(delta.x).to_degrees();
                                            let pitch = (-delta.z).atan2(horiz).to_degrees();
                                            aim = Some((yaw, pitch.clamp(-25.0, 25.0)));
                                        }
                                    }
                                }
                            });
                            if let Some((yaw, pitch)) = aim {
                                self.camera.yaw_deg = yaw;
                                self.camera.pitch_deg = pitch;
                            }
                            if self.in_game_frames == 256 || self.in_game_frames == 272 {
                                self.input_state.apply_action_input("attack", aim.is_some());
                            } else if self.in_game_frames == 263
                                || self.in_game_frames == 279
                                || aim.is_none()
                            {
                                self.input_state.apply_action_input("attack", false);
                            }
                        } else if (289..=325).contains(&self.in_game_frames) {
                            self.session.with_hud_mut(|h| h.hud_texts.clear());
                            self.input_state.apply_action_input("attack", false);
                            self.camera.yaw_deg += 0.35;
                        }
                    } else if m == "ak47" && self.in_game_frames == 65 {
                        self.startup_ui_applied = true;
                    } else if m == "drop:ak47" {
                        if self.in_game_frames == 24 {
                            let mut chosen_yaw = self.camera.yaw_deg;
                            let mut best_dist = 0.0f32;
                            let coll_opt = self.session.collision().cloned();
                            let _ = self.session.with_local_game_mut(|local| {
                                let local_pos = {
                                    let srv = local.server();
                                    let local_id = srv.edicts().client(0);
                                    srv.edicts()
                                        .get(local_id)
                                        .map(|e| e.vars.origin)
                                        .unwrap_or(Vec3::ZERO)
                                };
                                if let Some(coll) = coll_opt.as_deref() {
                                    for deg in (0..360).step_by(15) {
                                        let r = (deg as f32).to_radians();
                                        let d = Vec3::new(r.cos(), r.sin(), 0.0);
                                        let tr = coll.trace_world(
                                            local_pos + Vec3::new(0.0, 0.0, 18.0),
                                            local_pos + d * 220.0 + Vec3::new(0.0, 0.0, 18.0),
                                            cs_pm::collision::Hull::Standing,
                                        );
                                        let dist = tr.fraction * 220.0;
                                        if dist > best_dist {
                                            best_dist = dist;
                                            chosen_yaw = deg as f32;
                                        }
                                    }
                                }
                            });
                            self.camera.yaw_deg = chosen_yaw;
                            self.camera.pitch_deg = 22.0;
                        } else if self.in_game_frames == 28 {
                            self.session.send_stringcmd("drop");
                        } else if (55..=90).contains(&self.in_game_frames) {
                            let mut aim_wb: Option<(f32, f32)> = None;
                            let _ = self.session.with_local_game_mut(|local| {
                                let srv = local.server();
                                let local_id = srv.edicts().client(0);
                                let eye = srv
                                    .edicts()
                                    .get(local_id)
                                    .map(|e| e.vars.origin + Vec3::new(0.0, 0.0, 17.0))
                                    .unwrap_or(Vec3::ZERO);
                                for (_, ent) in srv.edicts().iter_live() {
                                    if ent.vars.classname == "weaponbox" {
                                        let delta =
                                            (ent.vars.origin + Vec3::new(0.0, 0.0, 4.0)) - eye;
                                        let horiz =
                                            (delta.x * delta.x + delta.y * delta.y).sqrt().max(1.0);
                                        let yaw = delta.y.atan2(delta.x).to_degrees();
                                        let pitch =
                                            (-delta.z).atan2(horiz).to_degrees().clamp(-60.0, 75.0);
                                        aim_wb = Some((yaw, pitch));
                                        break;
                                    }
                                }
                            });
                            if let Some((yaw, pitch)) = aim_wb {
                                self.camera.yaw_deg = yaw;
                                self.camera.pitch_deg = pitch;
                            }
                            if self.in_game_frames == 90 {
                                self.startup_ui_applied = true;
                            }
                        }
                    } else if m == "m4a1:silenced" {
                        if self.in_game_frames == 75 {
                            self.input_state.apply_action_input("attack2", true);
                        } else if self.in_game_frames == 80 {
                            self.input_state.apply_action_input("attack2", false);
                        } else if self.in_game_frames == 250 {
                            self.startup_ui_applied = true;
                        }
                    } else if m == "awp:scope" {
                        if self.in_game_frames == 125 {
                            self.input_state.apply_action_input("attack2", true);
                        } else if self.in_game_frames == 130 {
                            self.input_state.apply_action_input("attack2", false);
                        } else if self.in_game_frames == 145 {
                            self.startup_ui_applied = true;
                        }
                    } else if m == "aug:zoom" {
                        if self.in_game_frames == 75 {
                            self.input_state.apply_action_input("attack2", true);
                        } else if self.in_game_frames == 80 {
                            self.input_state.apply_action_input("attack2", false);
                        } else if self.in_game_frames == 96 {
                            self.startup_ui_applied = true;
                        }
                    } else if m == "blood:bot" {
                        if self.in_game_frames == 68 {
                            let mut chosen_yaw = self.camera.yaw_deg;
                            let mut dir = {
                                let fwd = self.camera.forward();
                                let flat = Vec3::new(fwd.x, fwd.y, 0.0).normalize_or_zero();
                                if flat.length_squared() > 0.01 {
                                    flat
                                } else {
                                    Vec3::X
                                }
                            };
                            let coll_opt = self.session.collision().cloned();
                            let _ = self.session.with_local_game_mut(|local| {
                                let local_pos = {
                                    let srv = local.server();
                                    let local_id = srv.edicts().client(0);
                                    srv.edicts()
                                        .get(local_id)
                                        .map(|e| e.vars.origin)
                                        .unwrap_or(Vec3::ZERO)
                                };
                                if let Some(coll) = coll_opt.as_deref() {
                                    for deg in (0..360).step_by(15) {
                                        let r = (deg as f32).to_radians();
                                        let d = Vec3::new(r.cos(), r.sin(), 0.0);
                                        let tr = coll.trace_world(
                                            local_pos + Vec3::new(0.0, 0.0, 18.0),
                                            local_pos + d * 140.0 + Vec3::new(0.0, 0.0, 18.0),
                                            cs_pm::collision::Hull::Standing,
                                        );
                                        if tr.fraction >= 0.99 {
                                            dir = d;
                                            chosen_yaw = deg as f32;
                                            break;
                                        }
                                    }
                                }
                                let target_pos = local_pos + dir * 92.0;
                                let max_c = local.server().config().max_clients;
                                let mut bot_slot = None;
                                for slot in 1..max_c {
                                    let id = local.server().edicts().client(slot);
                                    if local
                                        .server()
                                        .edicts()
                                        .get(id)
                                        .is_some_and(|e| e.vars.health > 0.0)
                                    {
                                        bot_slot = Some(slot);
                                        break;
                                    }
                                }
                                if let Some(slot) = bot_slot {
                                    if let Some(p) = local
                                        .cs_game_mut()
                                        .state_mut()
                                        .players
                                        .get_mut(usize::from(slot))
                                        .and_then(|o| o.as_mut())
                                    {
                                        p.kevlar = Default::default();
                                        p.armor = 0.0;
                                    }
                                    local.server_mut().set_client_origin(slot, target_pos);
                                }
                            });
                            self.camera.yaw_deg = chosen_yaw;
                            self.camera.pitch_deg = 6.0;
                        } else if self.in_game_frames == 76 {
                            self.input_state.apply_action_input("attack", true);
                        } else if self.in_game_frames == 81 {
                            self.input_state.apply_action_input("attack", false);
                            self.startup_ui_applied = true;
                        }
                    }
                } else if m == "class" {
                    if self.in_game_frames == 2 {
                        self.session.send_stringcmd("jointeam 2");
                    } else if self.in_game_frames == 10 {
                        self.close_server_windows();
                        self.cvars.set("_vgui_menus", "1");
                        self.buy_team_class_ui
                            .open_kind(VguiMenuKind::ClassCt, true);
                        self.startup_ui_applied = true;
                        self.sync_cursor_capture();
                    }
                } else if m == "team" && self.in_game_frames == 10 {
                    self.close_server_windows();
                    self.cvars.set("_vgui_menus", "1");
                    self.buy_team_class_ui.open_kind(VguiMenuKind::Team, true);
                    self.startup_ui_applied = true;
                    self.sync_cursor_capture();
                } else if m == "motd" && self.in_game_frames == 10 {
                    self.close_server_windows();
                    let motd = self.session.with_hud(|h| h.motd.clone());
                    self.motd_ui.open_motd(&motd.unwrap_or_default());
                    self.startup_ui_applied = true;
                    self.sync_cursor_capture();
                } else if matches!(m.as_str(), "spectator" | "spectator:menu") {
                    if self.in_game_frames == 2 {
                        self.session.send_stringcmd("jointeam 6");
                    } else if self.in_game_frames == 14 {
                        self.close_server_windows();
                        self.spectator_ui.menu_visible = m == "spectator:menu";
                        self.startup_ui_applied = true;
                        self.sync_cursor_capture();
                    }
                } else if m == "aztec:water" {
                    if self.in_game_frames == 2 {
                        self.session.send_stringcmd("jointeam 2");
                    } else if self.in_game_frames == 6 {
                        self.session.send_stringcmd("joinclass 1");
                    } else if self.in_game_frames >= 12 {
                        self.close_server_windows();
                        if self.headless_camera_override.is_none()
                            && let Some(wcam) = self
                                .runtime
                                .as_ref()
                                .and_then(|rt| rt.renderer.first_water_camera_view())
                        {
                            self.headless_camera_override = Some(wcam);
                        }
                        if let Some(wcam) = self.headless_camera_override.clone() {
                            self.camera = wcam.clone();
                            let _ = self.session.with_local_game_mut(|local| {
                                local.server_mut().set_client_origin(0, wcam.position);
                            });
                        }
                        if self.in_game_frames >= 28 {
                            self.startup_ui_applied = true;
                        }
                        self.sync_cursor_capture();
                    }
                } else if m == "none" && self.in_game_frames == 8 {
                    self.close_server_windows();
                    self.startup_ui_applied = true;
                    self.sync_cursor_capture();
                }
            }
            let corpsestay = finite_or(self.cvars.get_f32("cl_corpsestay"), 600.0).max(0.0);
            let sess_now_pre = self.session.now();
            self.session.set_corpse_stay(f64::from(corpsestay));
            self.session.set_gun_smoke(self.cvars.gun_smoke());
            let cl_weather_i = self.cvars.get_i32("cl_weather").clamp(0, 3);
            let engine_chase = cs_client::chase_camera::EngineChase::from_cvars(&self.cvars);
            let inputs = ViewInputs {
                now: sess_now_pre,
                frametime: f64::from(dt),
                right_hand: self.cvars.get_bool("cl_righthand"),
                // `V_CalcIntermissionRefdef` clears the view model during the intermission.
                draw_viewmodel: self.cvars.get_bool("r_drawviewmodel") && !self.hud_intermission(),
                traced: self
                    .runtime
                    .as_ref()
                    .is_some_and(|rt| rt.renderer.traced_light_is_drawn()),
                aspect: self
                    .runtime
                    .as_ref()
                    .and_then(|rt| rt.window.as_ref())
                    .map_or(4.0 / 3.0, |win| {
                        let size = win.inner_size();
                        cs_client::camera::view_aspect(
                            size.width as f32,
                            size.height as f32,
                            self.cvars.get_str("vid_aspect_mode"),
                        )
                    }),
                widescreen_yfov: self.cvars.get_bool("gl_widescreen_yfov"),
                picture_size: self
                    .runtime
                    .as_ref()
                    .and_then(|rt| rt.window.as_ref())
                    .map_or([640, 480], |win| {
                        let size = win.inner_size();
                        [size.width as i32, size.height as i32]
                    }),
                trace_glow: self.cvars.get_bool("r_traceglow"),
                third_person: self.third_cam.third_person || engine_chase.is_some(),
                engine_chase: engine_chase.filter(|_| !self.session.server_paused()),
                default_fov,
                viewmodel_fov: finite_or(self.cvars.get_f32("viewmodel_fov"), 90.0)
                    .clamp(50.0, 120.0),
                cl_bob: finite_or(self.cvars.get_f32("cl_bob"), 0.01),
                cl_bobcycle: finite_or(self.cvars.get_f32("cl_bobcycle"), 0.8),
                cl_bobup: finite_or(self.cvars.get_f32("cl_bobup"), 0.5),
                cl_rollangle: finite_or(self.cvars.get_f32("cl_rollangle"), 2.0),
                cl_rollspeed: finite_or(self.cvars.get_f32("cl_rollspeed"), 200.0),
                cl_viewmodel_lag: finite_or(self.cvars.get_f32("cl_viewmodel_lag"), 0.0),
                cl_weather: cl_weather_i > 0,
                cl_weather_density: cl_weather_i.max(1) as u8,
                sv_cheats: self.cvars.exec_context().cheats_enabled,
                sv_showimpacts: self.cvars.get_i32("sv_showimpacts"),
                sv_showhitboxes: self.cvars.get_bool("sv_showhitboxes"),
                spec_xray: self.cvars.get_bool("spec_xray"),
                spec_pip: self.cvars.get_i32("spec_pip"),
                cl_time: None,
                view_entity: self.session.view_entity(),
                predicted_view_anims: self.session.drain_view_anims(),
                cl_lw: self.cvars.get_bool("cl_lw"),
                tracer: cs_client::render::particles::TracerParams::from_cvars(&self.cvars),
                player_sight: self.cvars.get_bool("cl_radar_custom")
                    && self.cvars.get_bool("cl_radar_enemies"),
            };
            let angles = Vec3::new(
                finite_or(self.camera.pitch_deg, 0.0),
                finite_or(self.camera.yaw_deg, 0.0),
                0.0,
            );
            let held = |action: &str| self.input_state.active_actions.contains(action);
            let map_keys = cs_client::overview::MapKeys {
                forward: held("forward"),
                back: held("back"),
                left: held("moveleft"),
                right: held("moveright"),
            };
            self.session.view.map_camera.frame(
                map_keys,
                self.frame_view.observer_mode,
                self.frame_view.refdef.angles.y,
                dt,
            );
            if let Some(registry) =
                self.session
                    .build_view_into(&mut self.frame_view, angles, &inputs)
            {
                if let (Some(reg), Some(rt)) = (registry, &mut self.runtime) {
                    rt.renderer.set_model_registry(reg);
                }
                has_view = true;
            }
            if !self.cvars.get_bool("spec_drawcone_internal") {
                self.frame_view.map.cone = None;
            }
            self.collect_hud_feeds(inputs.now);
            let night_vision = self
                .session
                .with_hud(|h| h.night_vision)
                .unwrap_or_default();
            let put_back = self.cvar_watch.check(inputs.now, night_vision, &self.cvars);
            self.put_back.extend(put_back);
            self.spec_check_inset(inputs.now);
            self.spec_check_director();
            self.check_spec_scoreboard();
            let hud_now = self.session.now();
            let origin = if has_view {
                self.frame_view.player_origin
            } else {
                self.camera.position
            };
            self.session
                .with_hud(|h| self.hud_anim.step_with_pose(h, hud_now, origin, angles));
            if let Some(settings) = RadarSettings::from_cvars(&self.cvars).filter(|_| has_view) {
                let watched = self.radar_watches(&self.frame_view);
                let eyes = Eyes {
                    number: watched.map_or_else(
                        || self.session.local_slot().map_or(0, |s| s.saturating_add(1)),
                        |w| w.number,
                    ),
                    origin: watched.map_or(origin, |w| w.origin),
                    watched: watched.is_some(),
                };
                let (radar, poses) = (&mut self.hud_anim.radar, &self.frame_view.player_poses);
                self.session
                    .with_hud(|h| radar.step(&settings, h, eyes, poses, hud_now));
            }
        }

        if has_view {
            self.view_stats = self.frame_view.stats;
            if self.frame_view.eye.is_finite() {
                self.camera.position = self.frame_view.eye;
            }
            let local_entity = self.session.local_slot().map(|s| u16::from(s) + 1);
            self.play_sounds_from_frame_view(local_entity);
            for path in &self.frame_view.anim_sounds {
                self.audio.play_model_event(self.vfs.as_ref(), path);
            }
        }
        let voice_enable = self.cvars.get_bool("voice_enable");
        let voice_scale = finite_or(self.cvars.get_f32("voice_scale"), 1.0);
        // In a game the server sends the own voice back.
        let voice_loopback = self.cvars.get_bool("voice_loopback") && !self.session.is_active();
        let voice_avg = finite_or(self.cvars.get_f32("voice_avggain"), 0.5);
        let voice_max = finite_or(self.cvars.get_f32("voice_maxgain"), 5.0);
        // Like every held key it goes on while a menu is open.
        let recording =
            in_game && voice_enable && self.input_state.active_actions.contains("voicerecord");
        if recording && !self.audio.is_local_transmitting() {
            // `CVoiceStatus::UpdateSpeakerStatus` (client.dll `0x1006e890`).
            self.cvars.set("voice_modenable", "1");
        }
        self.audio
            .set_voice_steam_compat(self.cvars.get_bool("voice_steam_compat"));
        if let Some(slot) = self.session.local_slot() {
            self.audio.set_voice_speaker(slot);
        }
        let sess_now_voice = self.session.now();
        let from_file = self.cvars.get_f32("voice_inputfromfile") as i32 != 0;
        self.audio.set_voice_recording(
            recording,
            self.cvars.get_bool("voice_forcemicrecord"),
            sess_now_voice,
            || {
                let vfs = self.vfs.as_ref().filter(|_| from_file)?;
                vfs.read_bytes("voice_input.wav").ok()
            },
        );
        for ve in self.session.take_voice_events() {
            self.audio.push_voice_event(ve, sess_now_voice);
        }
        // Players muted in the Current Players dialog (`vban`) are tracked by identity and also
        // silenced locally (P2P / listen-server voice never passes the server mask).
        let hud_resets = self.session.with_hud(|h| h.hud_resets).unwrap_or(0);
        if hud_resets != self.nvg_resets_seen {
            self.nvg_resets_seen = hud_resets;
            self.cvars.reset_nvg_adjust();
        }
        self.load_voice_bans();
        let voice_names = self.session.player_names();
        self.player_list_ui.identities = self.session.player_identities();
        self.player_list_ui.refresh_mask(&voice_names);
        self.session
            .set_voice_bans(self.player_list_ui.muted_mask, false);
        let mut muted_mask = self.player_list_ui.muted_mask;
        if self.cvars.get_bool("cl_mute_enemy_team")
            && let Some(local_slot1) = self.session.local_slot().map(|s| s + 1)
        {
            self.session.with_hud(|h| {
                let local_team = h
                    .players
                    .get(&local_slot1)
                    .map(|p| p.team.as_str())
                    .filter(|t| *t == "CT" || *t == "TERRORIST");
                if let Some(lt) = local_team {
                    for (&slot1, pinfo) in &h.players {
                        if (1..=32).contains(&slot1)
                            && (pinfo.team == "CT" || pinfo.team == "TERRORIST")
                            && pinfo.team != lt
                        {
                            muted_mask |= 1u32 << (slot1 - 1);
                        }
                    }
                }
            });
        }
        let player_scales = &self.voice_player_scales;
        self.audio
            .step_voice(sess_now_voice, voice_enable, voice_loopback, |slot| {
                if slot < 32 && muted_mask & (1u32 << slot) != 0 {
                    return None;
                }
                let own = player_scales.get(usize::from(slot)).copied().unwrap_or(1.0);
                Some(VoiceGain {
                    avg: voice_avg,
                    max: voice_max,
                    scale: voice_scale * own.clamp(0.0, 2.0),
                })
            });
        if !self.session.voice_queued() {
            for outgoing_voice in self.audio.take_outgoing_voice() {
                self.session.send_voice_data(&outgoing_voice);
            }
        }
        let voice_speakers = self.audio.active_speakers(sess_now_voice);
        self.session
            .view
            .set_entity_mouths(self.audio.entity_mouths());
        self.session
            .view
            .set_talking_players(voice_speakers.clone());
        let max_clients = self.session.max_clients();
        self.session
            .with_hud_mut(|h| h.set_talking_players(&voice_speakers, max_clients));
        let voice_local_talking = self.audio.is_local_transmitting();
        let paused = self.any_modal_open();
        let names = self.session.player_names();
        let (score_rows, ct_score, t_score) = self.score_rows(&names);
        let owned: HashSet<u8> = {
            let bits = self.session.owned_weapons();
            (0u8..32).filter(|id| bits & (1 << id) != 0).collect()
        };

        let sess_now = self.session.now();
        let deaths: Vec<DeathNotice> = self.feeds.deaths.iter().map(|(d, _)| d.clone()).collect();
        let death_times: Vec<f64> = self.feeds.deaths.iter().map(|(_, t)| *t).collect();
        let chat_entries = self.feeds.chat.entries().to_vec();
        let chat_over_bar = self.feeds.chat.over_bar();
        let chat: Vec<String> = chat_entries.iter().map(|c| c.text.clone()).collect();
        let pickups = self.feeds.pickups.clone();
        let intermission = self.hud_intermission();
        let center = self.feeds.center.as_ref().and_then(|(text, at)| {
            center_text(
                text,
                sess_now - at,
                f64::from(finite_or(self.cvars.get_f32("scr_centertime"), 2.0).max(0.5)),
                self.cvars.get_f32("scr_printspeed"),
                intermission,
            )
            .map(|text| text.into_owned())
        });
        let styled_menu_now = self
            .session
            .with_hud(|h| {
                h.menu
                    .as_ref()
                    .filter(|m| !m.multipart && m.keys != 0 && !m.text.is_empty())
                    .map(|m| {
                        menu_styled_lines_with_titles(
                            &m.text,
                            self.loc.as_ref(),
                            Some(&self.titles),
                        )
                    })
            })
            .flatten();
        // Retail `BuyClose` usermsg -> HideVGUIMenu(MENU_BUY): close the buy menu this frame.
        {
            let ui = &mut self.buy_team_class_ui;
            self.session.with_hud_mut(|h| ui.apply_buy_close(h));
        }
        let use_vgui_menus = self.cvars.get_bool("_vgui_menus");
        if self.session.is_demo() {
            // A demo opens no windows.
            self.session.with_hud_mut(|h| h.close_vgui_menus());
            self.buy_team_class_ui.close();
        } else if self.is_in_game() {
            let map = self.session.loaded_map().unwrap_or("").to_string();
            let is_ct = self.local_is_ct();
            let ctx = ServerWindowCtx {
                vfs: self.vfs.as_ref(),
                loc: self.loc.as_ref(),
                map: &map,
                is_ct,
                vgui_menus: use_vgui_menus,
            };
            let (motd, menus) = (&mut self.motd_ui, &mut self.buy_team_class_ui);
            let buy_opened = self
                .session
                .with_hud_mut(|h| follow_server_windows(h, motd, menus, &ctx));
            if buy_opened == Some(true) {
                self.feeds.center = None;
            }
        }
        let help_closed = |h: &mut HudState| std::mem::take(&mut h.spec_help_closed);
        if self.session.with_hud_mut(help_closed) == Some(true) {
            self.spectator_ui.help_closed();
        }
        let active_vgui_menu = self
            .session
            .with_hud(|h| {
                let menu = h.vgui_menu.as_ref();
                menu.filter(|m| !MotdVguiUi::shows(m.menu_id)).cloned()
            })
            .flatten();
        let server_window_open = self.server_window_open();
        let menu_has_keys = !self.dialog_has_keys();
        let fallback_vgui_lines = if !use_vgui_menus && styled_menu_now.is_none() {
            active_vgui_menu.as_ref().map(vgui_menu_fallback_lines)
        } else {
            None
        };

        let local_speed = self.session.local_speed();
        let lj_dt = self.ljstats_seconds(dt);
        let map_name = self.session.loaded_map().unwrap_or("").to_string();
        if !map_name.is_empty() && self.overview_map_name != map_name {
            self.overview_map_name = map_name.clone();
            if let (Some(rt), Some(vfs)) = (&self.runtime, &self.vfs) {
                self.overview_tex = OverviewMapTex::load(&rt.egui_ctx, vfs, &map_name);
                self.map_sprites = Some(MapSprites::load(&rt.egui_ctx, vfs));
            }
        }
        if self.cvars.get_bool("cl_radar_custom")
            && !map_name.is_empty()
            && let Some(rt) = &self.runtime
        {
            let line = self.radar_map.step(
                &rt.egui_ctx,
                self.session.map_bsp(),
                self.vfs.as_ref(),
                self.overview_tex.is_some(),
                self.hud_anim.radar.me(),
            );
            if let Some(line) = line {
                self.cvars.info(line);
            }
        }
        if !map_name.is_empty() && self.map_spec_name != map_name {
            self.map_spec_name = map_name.clone();
            self.map_spec = self
                .vfs
                .as_ref()
                .and_then(|vfs| cs_assets::vgui_scripts::OverviewSpec::load(vfs, &map_name))
                .unwrap_or_else(|| cs_assets::vgui_scripts::OverviewSpec::parse(""));
            self.session.view.map_camera = cs_client::overview::MapCamera::new(&self.map_spec);
        }
        let (local_is_ct, local_has_team) = self
            .session
            .local_slot()
            .and_then(|s| {
                self.session
                    .with_hud(|h| {
                        h.players.get(&(s + 1)).map(|p| {
                            (
                                p.team == "CT",
                                !p.team.is_empty() && !p.team.eq_ignore_ascii_case("UNASSIGNED"),
                            )
                        })
                    })
                    .flatten()
            })
            .unwrap_or((true, false));
        let spectator_has_keys = self.spectator_menu_on_top();
        if !spectator_has_keys {
            self.spectator_ui.lost_keys();
        }
        let round_secs_left = self
            .session
            .with_hud(|h| h.round_seconds_label(sess_now))
            .unwrap_or(Some(0));
        let hostname = self
            .session
            .with_hud(|h| h.server_name.clone())
            .unwrap_or_default();
        // client.dll `0x10064f90`: the scope; an AUG or SG552 (55 degrees) has none.
        let scoped = has_view && self.frame_view.hud_fov < 45;
        let alive = has_view && self.frame_view.alive;
        let observer_mode = if has_view {
            self.frame_view.observer_mode
        } else {
            0
        };

        let mod_hud_cmds = if in_game {
            let (hp, ap, money) = self
                .session
                .with_hud(|h| (i32::from(h.health), i32::from(h.armor), h.money))
                .unwrap_or((100, 0, 0));
            let dt_ms = (dt * 1000.0).round() as i32;
            self.mod_host.render_hud(dt_ms, hp, ap, money)
        } else {
            Vec::new()
        };
        let pending_mod_approvals = self.mod_transfer.pending_approvals();

        // 3. egui: HUD, menus, console.
        let mut pending_actions = Vec::new();
        let mut should_resume = false;
        let mut sent_chat: Option<(bool, String)> = None;
        let mut motd_close = false;
        let mut vgui_cmd_out: Option<String> = None;
        let mut vgui_closed = false;
        let mut cmdmenu_exec: Option<String> = None;
        let mut cancel_loading = false;

        let host_seconds = self.host_seconds();
        let grid_has_keys = self.buy_grid_on_top();
        let radar_watched = self.radar_watches(&self.frame_view);
        let Some(rt) = &mut self.runtime else {
            return false;
        };
        rt.egui_ctx.set_zoom_factor(1.0);
        let raw_input = if let (Some(state), Some(win)) = (&mut rt.egui_state, &rt.window) {
            let mut input = state.take_egui_input(win);
            let phys = win.inner_size();
            let event_scale = (win.scale_factor() as f32).max(1e-3);
            normalize_raw_input_physical_pixels(
                &mut input,
                phys.width.max(1),
                phys.height.max(1),
                event_scale,
            );
            input
        } else {
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(self.launch.width as f32, self.launch.height as f32),
                )),
                time: Some(if self.headless_fixed_dt.is_some() {
                    f64::from(self.headless_time_sec)
                } else {
                    host_seconds
                }),
                predicted_dt: dt,
                viewports: std::iter::once((
                    egui::ViewportId::ROOT,
                    egui::ViewportInfo {
                        native_pixels_per_point: Some(1.0),
                        ..Default::default()
                    },
                ))
                .collect(),
                ..Default::default()
            }
        };
        rt.egui_ctx.begin_pass(raw_input);
        set_limits(&rt.egui_ctx, &self.cvars);

        let (hud_hidden, hud_timer_vis, hud_nvg, hud_money) = self
            .session
            .with_hud(|h| (h.hidden, h.timer_visible, h.night_vision, h.money))
            .unwrap_or((0, false, false, 0));
        let hud_client_data = self.session.hud_client_data();
        // The bars go at once with the observer mode (client.dll 0x100552d0).
        let watching = hud_client_data.observer_mode != 0 && observer_mode != 0;
        let hud_vis = compute_hud_visibility(
            hud_client_data.suit,
            observer_mode,
            hud_hidden,
            hud_timer_vis,
        );
        let mut inset_request: Option<cs_client::render::InsetRequest> = None;
        let mut inset_box = None;
        let full = rt.window.as_ref().is_some_and(|w| w.fullscreen().is_some());
        let line_look = rt.renderer.line_look(full);
        // Retail draws no part of the HUD while the game menu is open.
        if has_view && !self.menu_ui.visible {
            let v = &self.frame_view;
            let (wid, shots_fired, body) = self.session.local_crosshair_state();
            self.crosshair_body = body.unwrap_or(self.crosshair_body);
            // The menu's own windows take the HUD away; the ones of the game do not.
            let game_ui = self.console_ui.open;
            // Who only watches sees the one of no weapon, and only through the eyes of a player.
            let watcher = self.session.watches_hltv();
            let shown = if watcher {
                observer_mode == 4
            } else {
                wid != 0 && hud_vis.crosshair && should_draw_dynamic_crosshair(v.hud_fov, wid)
            };
            if !game_ui && !scoped && shown {
                let ch_inputs = if watcher {
                    CrosshairInputs::default()
                } else {
                    CrosshairInputs {
                        weapon_id: wid,
                        weapon_flags: self.crosshair_body.weapon_state as u32,
                        on_ground: self.crosshair_body.on_ground(),
                        ducking: self.crosshair_body.ducking(),
                        speed: self.crosshair_body.speed,
                        shots_fired,
                        night_vision: hud_nvg,
                        dynamic: self.cvars.get_bool("cl_dynamiccrosshair"),
                        hide_hud: hud_hidden,
                    }
                };
                draw_crosshair_vgui(
                    &rt.egui_ctx,
                    &self.cvars,
                    &mut self.crosshair_state,
                    &ch_inputs,
                );
            }
            // The bars are filled before the HUD is drawn: their hint is in the same picture.
            // Only a window takes them away (`0x100ab5b0`), a text menu lies over them.
            let modal_menu_open = server_window_open || fallback_vgui_lines.is_some();
            if observer_mode != 0 {
                self.spectator_ui.mode = SpectatorMode::from_i32(observer_mode);
            }
            let forced_spectator = self.launch.startup_ui.as_deref().is_some_and(|s| {
                s.eq_ignore_ascii_case("spectator") || s.eq_ignore_ascii_case("spectator:menu")
            }) && self.startup_ui_applied;
            let show_spec_gui = watching || forced_spectator;
            if !show_spec_gui || modal_menu_open {
                self.spectator_ui.closed();
            }
            let spec_watched = if in_game && !modal_menu_open && show_spec_gui {
                let local_slot = self.session.local_slot();
                let (ui, observed) = (&mut self.spectator_ui, v.observed_target);
                let slots = self.session.max_clients();
                self.session
                    .with_hud_mut(|h| ui.observe(h, &names, observed, local_slot, slots))
                    .unwrap_or_default()
            } else {
                Default::default()
            };
            let local_team_owned = self.session.local_slot().and_then(|slot0| {
                let slot1 = slot0.saturating_add(1);
                self.session
                    .with_hud(|h| h.players.get(&slot1).map(|p| p.team.clone()))
                    .flatten()
            });
            let mut extras = HudExtrasContext {
                titles: Some(&self.titles),
                loc: self.loc.as_ref(),
                overview: self.overview_tex.as_ref(),
                radar_map: Some(&self.radar_map),
                watched: radar_watched,
                buckets: Some(&self.weapon_menu),
                anim: Some(&self.hud_anim),
                chat_entries: Some(&chat_entries),
                death_times: Some(&death_times),
                chat_over_bar,
                chat_input_open: self.chat_ui.open,
                pickup_history: pickups.slots(),
                observer_mode,
                spectator_bars: watching,
                scoreboard_open: show_scores,
                window_open: server_window_open,
                local_team: local_team_owned.as_deref(),
                local_number: self.session.local_slot().map_or(0, |s| s.saturating_add(1)),
                ..Default::default()
            };
            extras.apply_cvars(&self.cvars);
            let hud_state = self.session.with_hud(|h| {
                let view = HudView {
                    hud: h,
                    now: sess_now,
                    time_sec,
                    names: &names,
                    owned: &owned,
                    feed: &deaths,
                    chat: &chat,
                    center: center.as_deref(),
                    weapon_switch_timer: 0.0,
                    alive,
                    suit: hud_client_data.suit,
                    scoped,
                    origin: v.player_origin,
                    yaw_deg: self.camera.yaw_deg,
                };
                draw_cs16_hud_with_runtime(
                    &rt.egui_ctx,
                    rt.hud_sprites.as_ref(),
                    &view,
                    &extras,
                    &mut self.vgui_rt,
                    self.vfs.as_ref(),
                );
                // `SCR_DrawPause`: the plaque of a paused server (`cl.paused`).
                if self.session.server_paused() && self.cvars.get_bool("showpause") {
                    let plaque = self.paused_plaque.get_or_insert_with(|| {
                        self.vfs
                            .as_ref()
                            .and_then(|vfs| PausedPlaque::load(&rt.egui_ctx, vfs))
                    });
                    if let Some(plaque) = plaque {
                        let painter = rt.egui_ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::unique("cs16_paused_plaque"),
                        ));
                        plaque.paint(&painter, rt.egui_ctx.content_rect());
                    }
                }
                // The overview map (`HUD_DrawTransparentTriangles`): below the menus and the HUD, in
                // the picture of its own that the modes 5 and 6 have, or in the inset.
                let map_painter = rt.egui_ctx.layer_painter(egui::LayerId::background());
                let map_picture = self.overview_tex.as_ref().map(|ov| &ov.texture);
                let map_screen = {
                    let screen = rt.egui_ctx.content_rect();
                    MapScreen {
                        rect: screen,
                        screen_aspect: screen.width() / screen.height().max(1.0),
                        fov: v.fov,
                        aspect_mode: self.cvars.get_str("vid_aspect_mode"),
                        widescreen_yfov: self.cvars.get_bool("gl_widescreen_yfov"),
                        hud_color: HudColor::from_cvars(&self.cvars)
                            .chosen(local_team_owned.as_deref())
                            .unwrap_or(AMBER),
                    }
                };
                if v.map.no_world {
                    map_painter.rect_filled(map_screen.rect, 0.0, egui::Color32::BLACK);
                }
                // Where the world is drawn too (one picture of a demo), it covers the map.
                let main_map = v.map.main.filter(|_| v.map.no_world);
                if let (Some(view), Some(sprites)) = (main_map, &self.map_sprites) {
                    draw_map(
                        &map_painter,
                        view,
                        &v.map,
                        &self.map_spec,
                        map_picture,
                        sprites,
                        &map_screen,
                    );
                }
                // Spectator inset (`spec_pip`), retail `V_CalcSpectatorRefdef` second pass: over a 3D
                // main view the inset is the overview map (drawn by the HUD), over the overview main
                // modes it is a real 3D scene from the inset camera, rendered into the inset target.
                let local_ent = self.session.local_slot().map_or(0, |s| u16::from(s) + 1);
                let watches = self.session.watches_hltv() || !self.session.is_demo();
                let inset_plan = if !alive && observer_mode != 0 && watches {
                    cs_client::spectator_inset::plan_inset(
                        observer_mode,
                        self.cvars.get_i32("spec_pip"),
                        u16::from(v.observed_target),
                        local_ent,
                    )
                } else {
                    None
                };
                let mut map_inset_rect = None;
                if let Some(plan) = inset_plan {
                    let screen = rt.egui_ctx.content_rect();
                    let [l, t, w, hgt] = cs_client::spectator_inset::inset_pixel_rect(
                        &self.map_spec,
                        screen.width(),
                        screen.height(),
                    );
                    let pip_rect = egui::Rect::from_min_size(
                        screen.min + egui::vec2(l as f32, t as f32),
                        egui::vec2(w as f32, hgt as f32),
                    );
                    let pip_painter = rt.egui_ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Middle,
                        egui::Id::unique("cs16_spectator_pip"),
                    ));
                    if plan.renders_scene {
                        if let Some(pose) = v.inset_pose {
                            let ppp = rt.egui_ctx.pixels_per_point();
                            let pw = ((w as f32 * ppp).round() as u32).max(1);
                            let ph = ((hgt as f32 * ppp).round() as u32).max(1);
                            if let Some(tex) = rt.renderer.ensure_inset_target(pw, ph) {
                                pip_painter.image(
                                    tex,
                                    pip_rect,
                                    egui::Rect::from_min_max(
                                        egui::Pos2::ZERO,
                                        egui::Pos2::new(1.0, 1.0),
                                    ),
                                    egui::Color32::WHITE,
                                );
                                inset_request = Some(cs_client::render::InsetRequest {
                                    camera: Camera {
                                        position: pose.eye,
                                        pitch_deg: finite_or(pose.angles.x, 0.0).clamp(-89.0, 89.0),
                                        yaw_deg: finite_or(pose.angles.y, 0.0).rem_euclid(360.0),
                                        roll_deg: finite_or(pose.angles.z, 0.0),
                                    },
                                    width: pw,
                                    height: ph,
                                });
                            }
                        }
                    } else if let (Some(view), Some(sprites)) = (v.map.inset, &self.map_sprites) {
                        // Retail clears only the depth here: the main view stays behind the map.
                        draw_map(
                            &map_painter,
                            view,
                            &v.map,
                            &self.map_spec,
                            map_picture,
                            sprites,
                            &MapScreen {
                                rect: pip_rect,
                                ..map_screen
                            },
                        );
                    }
                    map_inset_rect = Some(pip_rect);
                    inset_box = Some(cs_client::ui::screens::InsetBox {
                        rect: pip_rect,
                        line: line_look,
                    });
                }
                if let Some(view) = main_map
                    && self.cvars.get_bool("spec_drawnames_internal")
                {
                    draw_map_names(
                        &map_painter,
                        view,
                        &v.map,
                        &map_screen,
                        map_inset_rect,
                        &names,
                        h,
                        &mut self.vgui_rt,
                        self.vfs.as_ref(),
                    );
                }
            });
            let voice_teams: BTreeMap<u8, String> = self
                .session
                .with_hud(|h| {
                    h.players
                        .iter()
                        .map(|(&slot, p)| (slot, p.team.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let voice_hud_font_h = rt
                .hud_sprites
                .as_ref()
                .and_then(|sp| sp.font_height_for_width(rt.egui_ctx.content_rect().width()));
            let _ = hud_state;
            draw_voice_speakers_retail(
                &rt.egui_ctx,
                &names,
                &voice_teams,
                &voice_speakers,
                voice_local_talking,
                rt.vgui_bank.voice_local_icon.as_ref(),
                rt.vgui_bank.voice_speaker_icon.as_ref(),
                voice_hud_font_h,
                Some(&mut self.vgui_rt),
                self.vfs.as_ref(),
            );
            if self.cvars.get_bool("cl_mod_hud") {
                draw_mod_hud(&rt.egui_ctx, &mod_hud_cmds);
            }
            if let Some(styled) = &styled_menu_now {
                let scale = (rt.egui_ctx.content_rect().height() / 768.0).clamp(0.85, 1.45);
                draw_styled_text_menu_vgui(
                    &rt.egui_ctx,
                    &mut self.vgui_rt,
                    self.vfs.as_ref(),
                    styled,
                    scale,
                );
            } else if let Some(lines) = &fallback_vgui_lines {
                let scale = (rt.egui_ctx.content_rect().height() / 768.0).clamp(0.85, 1.45);
                draw_text_menu_vgui(
                    &rt.egui_ctx,
                    &mut self.vgui_rt,
                    self.vfs.as_ref(),
                    lines,
                    scale,
                );
            }
            let show_spec_bars =
                self.cvars.get_bool("spec_hud_bars") && (self.session.is_demo() || show_spec_gui);
            if in_game && !modal_menu_open && (show_spec_gui || show_spec_bars) {
                let player_weapons = &v.player_weapons;
                let observed_target = v.observed_target;
                let sidebar_players: Vec<SpecSidebarPlayer> = if show_spec_bars {
                    self.session
                        .with_hud(|h| {
                            collect_spec_sidebar_players(h, &names, player_weapons, observed_target)
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let (target, money) = spec_watched;
                let spec_ctx = SpectatorRenderCtx {
                    vfs: self.vfs.as_ref(),
                    loc: self.loc.as_ref(),
                    titles: Some(&self.titles),
                    map_name: &map_name,
                    ct_score,
                    t_score,
                    round_timer_secs: round_secs_left,
                    target,
                    watched: show_spec_gui && observed_target != 0,
                    money,
                    hltv_spectators: self.session.demo_player().and_then(|p| p.hltv_spectators()),
                    sidebar_players: &sidebar_players,
                    local_team: local_team_owned.as_deref(),
                    hud_sprites: rt.hud_sprites.as_ref(),
                    suppress_letterbox: !show_spec_gui,
                    inset: inset_box,
                    menu_has_keys: spectator_has_keys,
                    scores_open: self.scoreboard_toggled,
                };
                let spec_actions = self.spectator_ui.show(
                    &rt.egui_ctx,
                    &mut self.vgui_rt,
                    &mut self.cvars,
                    &spec_ctx,
                );
                pending_actions.extend(spec_actions);
            }
            let telemetry = FrameTelemetry {
                pos: self.camera.position.to_array(),
                yaw_deg: self.camera.yaw_deg,
                pitch_deg: self.camera.pitch_deg,
                speed: local_speed,
            };
            draw_showpos(&rt.egui_ctx, &self.cvars, &telemetry);
            if in_game {
                let hud_color =
                    HudColor::from_cvars(&self.cvars).chosen(local_team_owned.as_deref());
                draw_showspeed(&rt.egui_ctx, &self.cvars, hud_color, local_speed);
                let held = self.input_state.held(!paused);
                let keys_disp = KeyDisplayState {
                    forward: held.actions.is_some_and(|a| a.contains("forward")),
                    back: held.actions.is_some_and(|a| a.contains("back")),
                    left: held.actions.is_some_and(|a| a.contains("moveleft")),
                    right: held.actions.is_some_and(|a| a.contains("moveright")),
                    jump: held.actions.is_some_and(|a| a.contains("jump"))
                        || held.impulse_actions.is_some_and(|a| a.contains("jump")),
                    duck: held.actions.is_some_and(|a| a.contains("duck"))
                        || held.impulse_actions.is_some_and(|a| a.contains("duck")),
                };
                draw_showkeys(&rt.egui_ctx, &self.cvars, hud_color, &keys_disp);
                if self.cvars.get_bool("cl_ljstats") {
                    if let Some((dt, s)) = lj_dt.zip(self.session.local_lj_sample()) {
                        if s.teleported {
                            self.lj_tracker.invalidate();
                        } else {
                            let min_cvar = self.cvars.get_f32("cl_ljstats_min");
                            let min_distance = if min_cvar > 0.0 { min_cvar } else { 215.0 };
                            let sidemove = match (keys_disp.left, keys_disp.right) {
                                (true, false) => -400.0,
                                (false, true) => 400.0,
                                _ => 0.0,
                            };
                            let forwardmove = match (keys_disp.forward, keys_disp.back) {
                                (true, false) => 400.0,
                                (false, true) => -400.0,
                                _ => 0.0,
                            };
                            if let Some(stats) =
                                self.lj_tracker.observe(cs_pm::ljstats::JumpFrameInput {
                                    dt,
                                    origin: s.origin,
                                    velocity: s.velocity,
                                    on_ground: s.on_ground,
                                    ducking: s.ducking,
                                    waterlevel: s.waterlevel,
                                    on_ladder: false,
                                    noclip: false,
                                    jump_pressed: keys_disp.jump,
                                    sidemove,
                                    forwardmove,
                                    gravity: s.gravity,
                                    airaccelerate: s.airaccelerate,
                                    maxspeed: s.maxspeed,
                                    is_highjump_edge: false,
                                    min_distance,
                                })
                            {
                                self.cvars.info(stats.format_summary());
                                self.last_ljstats = Some((f64::from(time_sec), stats));
                            }
                        }
                    }
                    let active_stats = self
                        .last_ljstats
                        .as_ref()
                        .filter(|(t, _)| f64::from(time_sec) - *t <= 5.0)
                        .map(|(_, s)| s);
                    draw_ljstats(&rt.egui_ctx, &self.cvars, hud_color, active_stats);
                } else {
                    self.lj_tracker.invalidate();
                }
            }
            if show_scores {
                let (sb_health, sb_money) = self
                    .session
                    .with_hud(|h| {
                        let mut hp = h.player_health.clone();
                        let mut acct = h.player_money.clone();
                        if let Some(local_slot0) = self.session.local_slot() {
                            let pid1 = local_slot0.saturating_add(1);
                            hp.entry(pid1).or_insert_with(|| i32::from(h.health));
                            acct.entry(pid1).or_insert(h.money);
                        }
                        (hp, acct)
                    })
                    .unwrap_or_default();
                let sb_ctx = ScoreboardRenderCtx {
                    vfs: self.vfs.as_ref(),
                    loc: self.loc.as_ref(),
                    hostname: &hostname,
                    map_name: &map_name,
                    ct_score,
                    t_score,
                    players: &score_rows,
                    local_slot: self.session.local_slot(),
                    short_headers: self.cvars.get_bool("scoreboard_shortheaders"),
                    show_health: self.cvars.get_bool("scoreboard_showhealth"),
                    show_money: self.cvars.get_bool("scoreboard_showmoney"),
                    player_health: Some(&sb_health),
                    player_money: Some(&sb_money),
                    fallback_palette: rt.vgui_bank.client_palette,
                };
                show_scoreboard_vgui(&rt.egui_ctx, &mut self.vgui_rt, &sb_ctx);
            }
            if self.chat_ui.open {
                let mut con_ext = HudExtrasContext::default();
                con_ext.apply_cvars(&self.cvars);
                sent_chat = self.chat_ui.show(
                    &rt.egui_ctx,
                    &mut self.vgui_rt,
                    self.vfs.as_ref(),
                    con_ext.con_color,
                );
            }
            if self.motd_ui.open && server_window_open {
                let motd_ctx = MotdRenderCtx {
                    vfs: self.vfs.as_ref(),
                    loc: self.loc.as_ref(),
                    hostname: &hostname,
                };
                if self
                    .motd_ui
                    .show(&rt.egui_ctx, &mut self.vgui_rt, &motd_ctx)
                {
                    motd_close = true;
                }
                // GAP-282: a clicked `<a href>` opens in the system browser.
                if let Some(url) = self.motd_ui.last_clicked_url.take() {
                    match cs_client::ui::screens::motd::external_http_url(&url) {
                        Some(safe) => match open_external_url(&safe) {
                            Ok(()) => self.cvars.info(format!("Opening {safe}")),
                            Err(e) => self.cvars.warn(format!("Could not open {safe}: {e}")),
                        },
                        None => self
                            .cvars
                            .warn(format!("Refusing to open non-http MOTD link: {url}")),
                    }
                }
            }
            if !self.motd_ui.open && !motd_close && server_window_open {
                let keys = active_vgui_menu.as_ref().filter(|menu| menu.keys != 0);
                let can_cancel = if let Some(vm) = keys {
                    (vm.keys & (1u16 << 9)) != 0
                } else {
                    let res = self
                        .buy_team_class_ui
                        .active_res
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if res.contains("teammenu") {
                        local_has_team
                    } else if res.contains("classmenu") {
                        alive
                    } else {
                        true
                    }
                };
                let buy_ctx = BuyMenuRenderCtx {
                    vfs: self.vfs.as_ref(),
                    loc: self.loc.as_ref(),
                    map_name: &map_name,
                    is_ct: local_is_ct,
                    allowed_keys: active_vgui_menu.as_ref().map_or(0, |v| v.keys),
                    can_cancel,
                    money: hud_money,
                };
                let grid = (self.cvars.get_i32("cl_buymenu_style") == 1).then(|| BuyGridCtx {
                    have: self
                        .session
                        .with_hud(|h| {
                            let weapons = self.session.owned_weapons();
                            Belongings::new(h, weapons, self.session.holds_shield())
                        })
                        .unwrap_or_default(),
                    time_left: self.session.buy_time_left(),
                    sprites: rt.hud_sprites.as_ref(),
                    text_menu: self
                        .session
                        .with_hud(|h| cs_client::ui::screens::text_menu_number(h.menu.as_ref()))
                        .flatten()
                        .filter(|_| styled_menu_now.is_some()),
                    has_keys: grid_has_keys,
                    look: BuyGridLook::from_cvars(&self.cvars),
                });
                let was_open = self.buy_team_class_ui.is_open();
                vgui_cmd_out = self.buy_team_class_ui.show_styled(
                    &rt.egui_ctx,
                    &mut self.vgui_rt,
                    &buy_ctx,
                    grid.as_ref(),
                );
                if was_open && !self.buy_team_class_ui.is_open() {
                    vgui_closed = true;
                }
            }
            cmdmenu_exec = self.command_menu_ui.show_with_cvars(
                &rt.egui_ctx,
                &mut self.vgui_rt,
                self.vfs.as_ref(),
                self.loc.as_ref(),
                &map_name,
                Some(&self.cvars),
            );
            if self.command_menu_ui.take_pending_briefing() {
                let briefing = VguiMenuState::window(WINDOW_BRIEFING);
                self.session.with_hud_mut(|h| h.show_vgui_menu(briefing));
            }
        }

        // The engine's own texts: the last print lies under the windows, the graph over them.
        if self.session.in_game() {
            draw_connect_message(
                &rt.egui_ctx,
                &self.cvars,
                &mut self.vgui_rt,
                self.vfs.as_ref(),
            );
            self.session.with_notify_lines(|lines| {
                self.overlay.draw_notify(
                    &rt.egui_ctx,
                    &self.cvars,
                    f64::from(time_sec),
                    lines,
                    self.menu_ui.visible,
                    &mut self.vgui_rt,
                    self.vfs.as_ref(),
                );
            });
        } else {
            self.overlay.forget_print(&self.cvars);
        }
        if !self.loading_ui.visible {
            let graph_held = self.input_state.active_actions.contains("graph");
            let mut draw_top = |net: Option<&cs_clientcore::NetGraphTelemetry>| {
                self.overlay.draw_top(
                    &rt.egui_ctx,
                    &self.cvars,
                    frame_dt,
                    net,
                    graph_held,
                    &mut self.vgui_rt,
                    self.vfs.as_ref(),
                );
            };
            let drawn = self.session.with_net_graph(|net| draw_top(Some(net)));
            if drawn.is_none() {
                draw_top(None);
            }
        }

        self.spectator_ui.show_left_over(
            &rt.egui_ctx,
            &mut self.vgui_rt,
            &SpectatorRenderCtx {
                vfs: self.vfs.as_ref(),
                loc: self.loc.as_ref(),
                titles: Some(&self.titles),
                ..Default::default()
            },
        );
        let steam_icon = rt.vgui_bank.steam_icon.as_ref();
        let menu_cmds = self.menu_ui.show(
            &rt.egui_ctx,
            &mut self.vgui_rt,
            &mut self.cvars,
            &MainMenuRenderCtx {
                vfs: self.vfs.as_ref(),
                loc: self.loc.as_ref(),
                available_maps: &self.available_maps,
                in_game: self.session.is_active(),
                background: rt.menu_background.as_ref(),
                steam_icon,
                palette: self.palette,
                has_keys: menu_has_keys,
                loading: self.loading_ui.visible || self.disconnect_err_ui.open,
            },
        );
        pending_actions.extend(menu_cmds.actions);
        if menu_cmds.open_options {
            self.options_ui.open = true;
        }
        if menu_cmds.open_player_list {
            self.player_list_ui.activate();
        }
        if menu_cmds.open_demo_player {
            self.demo_player_ui.open = true;
        }
        if menu_cmds.resume_game {
            should_resume = true;
        }
        self.options_ui
            .set_gpu_info(&rt.renderer.adapter_name, &rt.renderer.backend_name);
        let no_rays = rt.renderer.no_rays();
        self.options_ui
            .set_rtx_capability(no_rays.is_none(), no_rays);
        if self.options_ui.open
            && self.options_ui.video_modes.is_empty()
            && let Some(monitor) = rt.window.as_ref().and_then(|win| win.current_monitor())
        {
            self.options_ui.video_modes = screen_sizes(&monitor);
        }
        // They wait for the next menu while this one is hidden.
        let menu_shown = self.menu_ui.visible;
        if menu_shown {
            self.options_ui.show(
                &rt.egui_ctx,
                &mut self.vgui_rt,
                &mut self.cvars,
                &OptionsRenderCtx {
                    vfs: self.vfs.as_ref(),
                    loc: self.loc.as_ref(),
                    palette: self.palette,
                    steam_icon,
                },
            );
        }
        let dlg_ctx = DialogRenderCtx {
            vfs: self.vfs.as_ref(),
            loc: self.loc.as_ref(),
            palette: self.palette,
            steam_icon,
        };
        if self
            .loading_ui
            .show(&rt.egui_ctx, &mut self.vgui_rt, &dlg_ctx)
        {
            cancel_loading = true;
        }
        let players = PlayerListSource {
            names: &names,
            bots: &self.session.bot_slots(),
            server: self.session.is_active().then_some(hostname.as_str()),
        };
        let mut vban_cmd = None;
        let mut demo_actions = Vec::new();
        let mut pw_submit = None;
        let mut quit_from_prompt = false;
        if menu_shown {
            let (ctx, vgui) = (&rt.egui_ctx, &mut self.vgui_rt);
            vban_cmd = self.player_list_ui.show(ctx, vgui, &players, &dlg_ctx);
            demo_actions = self.demo_player_ui.show(ctx, vgui, &dlg_ctx);
            pw_submit = self.password_ui.show(ctx, vgui, &dlg_ctx);
            self.disconnect_err_ui.show(ctx, vgui, &dlg_ctx);
            quit_from_prompt = self.quit_ui.show(ctx, vgui, &dlg_ctx);
        }
        let mod_decisions = draw_mod_approval_prompt(&rt.egui_ctx, &pending_mod_approvals);
        let mut mount_path_requested: Option<PathBuf> = None;
        let mut open_console_from_setup = false;
        let mut quit_from_setup = false;
        if self.vfs.is_none() && !self.session.is_active() {
            let pal = self.palette;
            let logo_tex = rt.brand_logo.as_ref();
            let resp = egui::Window::new("ReStrike — Mount Half-Life Assets")
                .id(egui::Id::unique("cs16_pre_vfs_setup"))
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(
                    egui::Frame::NONE
                        .fill(pal.control_bg)
                        .corner_radius(egui::CornerRadius::ZERO)
                        .inner_margin(egui::Margin::same(12))
                        .stroke(egui::Stroke::new(1.0, pal.border_bright)),
                )
                .show(&rt.egui_ctx, |ui| {
                    ui.set_min_width(440.0);
                    ui.horizontal(|ui| {
                        if let Some(tex) = logo_tex {
                            ui.image(egui::load::SizedTexture::new(
                                tex.id(),
                                egui::vec2(48.0, 48.0),
                            ));
                        }
                        ui.vertical(|ui| {
                            fallback_text::label(
                                ui,
                                "ReStrike — Half-Life / CS 1.6 Asset Setup",
                                15.0,
                                pal.bright_control_text,
                            );
                            fallback_text::label(
                                ui,
                                "Assets are mounted read-only from your local Steam Half-Life install.",
                                12.0,
                                pal.base_text,
                            );
                        });
                    });
                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(pal.window_bg)
                        .corner_radius(egui::CornerRadius::ZERO)
                        .inner_margin(egui::Margin::same(8))
                        .stroke(egui::Stroke::new(1.0, pal.border_dark))
                        .show(ui, |ui| {
                            fallback_text::label(
                                ui,
                                "Enter path to your Half-Life folder (containing cstrike/ and valve/):",
                                12.0,
                                pal.bright_text,
                            );
                            ui.add_space(4.0);
                            let (edit_rect, _) = ui
                                .allocate_exact_size(egui::vec2(410.0, 22.0), egui::Sense::hover());
                            let setup_tc = cs_client::ui::vgui2::TrackerCtx {
                                ctx: &rt.egui_ctx,
                                vfs: None,
                                palette: pal,
                                screen_h: rt.egui_ctx.content_rect().height().round().max(480.0)
                                    as u32,
                                scale: 1.0,
                                focus: None,
                            };
                            draw_tracker_text_entry_rect(
                                ui,
                                &mut self.vgui_rt,
                                &setup_tc,
                                "setup_gamedir",
                                edit_rect,
                                &mut self.setup_gamedir_input,
                                false,
                                false,
                                true,
                            );
                            if self.setup_gamedir_input.is_empty() {
                                fallback_text::paint(
                                    ui.painter(),
                                    &rt.egui_ctx,
                                    egui::Align2::LEFT_CENTER,
                                    edit_rect.left_center() + egui::vec2(6.0, 0.0),
                                    r"C:\Program Files (x86)\Steam\steamapps\common\Half-Life",
                                    12.0,
                                    pal.dim_text,
                                );
                            }
                            if ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && !self.setup_gamedir_input.trim().is_empty()
                            {
                                mount_path_requested =
                                    Some(PathBuf::from(self.setup_gamedir_input.trim()));
                            }
                            if let Some(ref err) = self.setup_error {
                                ui.add_space(4.0);
                                fallback_text::label(
                                    ui,
                                    err,
                                    11.5,
                                    egui::Color32::from_rgb(255, 160, 0),
                                );
                            }
                        });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let style = |text: egui::Color32, border: egui::Color32| {
                            fallback_text::ButtonStyle {
                                text,
                                fill: pal.control_bg,
                                fill_hover: pal.control_dark_bg,
                                border,
                            }
                        };
                        let min = egui::vec2(0.0, 22.0);
                        if fallback_text::button(
                            ui,
                            "Mount Folder",
                            13.0,
                            style(pal.bright_control_text, pal.border_bright),
                            min,
                        )
                        .clicked()
                            && !self.setup_gamedir_input.trim().is_empty()
                        {
                            mount_path_requested =
                                Some(PathBuf::from(self.setup_gamedir_input.trim()));
                        }
                        if fallback_text::button(
                            ui,
                            "Console",
                            13.0,
                            style(pal.base_text, pal.border_bright),
                            min,
                        )
                        .clicked()
                        {
                            open_console_from_setup = true;
                        }
                        if fallback_text::button(
                            ui,
                            "Quit",
                            13.0,
                            style(pal.base_text, pal.border_bright),
                            min,
                        )
                        .clicked()
                        {
                            quit_from_setup = true;
                        }
                    });
                });
            if let Some(inner) = resp {
                paint_vgui_bevel(
                    &rt.egui_ctx.layer_painter(inner.response.layer_id),
                    inner.response.rect,
                    true,
                    pal,
                );
            }
        }
        pending_actions.extend(self.console_ui.show(
            &rt.egui_ctx,
            &mut self.vgui_rt,
            &mut self.cvars,
            &ConsoleRenderCtx {
                vfs: self.vfs.as_ref(),
                loc: self.loc.as_ref(),
                available_maps: &self.available_maps,
                palette: self.palette,
                steam_icon,
            },
        ));

        let full_output = rt.egui_ctx.end_pass();
        if let (Some(state), Some(win)) = (&mut rt.egui_state, &rt.window) {
            state.handle_platform_output(win, full_output.platform_output);
        }
        let paint_jobs = rt
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        for ui_snd in self.vgui_rt.take_ui_sounds() {
            self.audio
                .play_ui_sound(self.vfs.as_ref(), ui_snd.vfs_path());
        }
        // All sounds of this frame have been queued.
        self.audio
            .end_frame(dt, finite_or(self.cvars.get_f32("_snd_mixahead"), 0.1));

        // 4. The 3D frame: sync the swapchain with `gl_vsync`.
        let gl_vsync = self.cvars.get_bool("gl_vsync");
        let movevars_world = self.session.movevars_world_range();
        self.movevars_cvar_sync
            .apply(&mut self.cvars, movevars_world);
        let movevars_sky = self.session.movevars_sky_lighting();
        let scene_for_frame = has_view.then(|| self.frame_view.take_scene());
        let movie_dir = self.movie.is_some().then(|| self.picture_dir());
        let Some(rt) = &mut self.runtime else {
            if let Some(prev_scene) = scene_for_frame {
                self.frame_view.restore_scene(prev_scene);
            }
            return false;
        };
        if let Some((sky_vec, sky_color)) = movevars_sky {
            rt.renderer.set_sky_lighting(sky_vec, sky_color);
        }
        rt.renderer
            .set_glow_shell_freq(self.cvars.get_f32("r_glowshellfreq"));
        let own = self.session.local_slot().map(|s| u16::from(s) + 1);
        rt.renderer
            .set_right_handed_player(own.filter(|_| self.cvars.get_f32("cl_righthand") > 0.0));
        rt.renderer
            .set_gl_alphamin(self.cvars.get_f32("gl_alphamin"));
        let _ = self.session.with_custom_sprays(|sprays| {
            if !sprays.is_empty() {
                rt.renderer.decals.sync_custom_spray_wads(sprays);
            }
        });
        rt.renderer.sync_swapchain_latency(gl_vsync);
        rt.renderer.sync_modern_graphics(&self.cvars);
        if let Some(why) = rt.renderer.take_traced_light_trouble() {
            self.cvars
                .error(format!("r_rtx 3: {why}, drawn without ray tracing"));
        }
        let scene_time = scene_for_frame.as_ref().map(|s| s.time);
        rt.renderer.set_entity_scene(scene_for_frame);
        let screen_fade_draw = self
            .session
            .with_hud(|h| {
                cs_client::view_effects::evaluate_screen_fade(h.screen_fade.as_ref(), sess_now)
            })
            .flatten()
            .map(|e| cs_client::render::screen_fade::ScreenFadeDraw {
                rgba: e.rgba,
                modulate: e.modulate,
            });
        rt.renderer.set_screen_fade(screen_fade_draw);

        let mut render_cam = self.camera.clone();
        original::step_time_refresh(&mut self.time_refresh, &mut self.cvars, &mut render_cam);
        let mut fov = default_fov;
        let mut viewmodel_inst: Option<(&str, glam::Mat4, i32, i32, f32, bool)> = None;
        let default_lightstyles = [1.0f32; 64];
        let mut fog = PictureFog::default();
        let mut sensitivity_scale = 1.0;
        let (
            beams_slice,
            points_slice,
            decals_slice,
            custom_decals_opt,
            lightstyles_ref,
            lights,
            elights_slice,
            (flashes, glows, hidden_glows),
        ) = if has_view {
            let v = &self.frame_view;
            // The first-person view set-up is finished in the view builder: the eye with bob, water,
            // stairs, movers and shake, the angles with punch, roll and idle. Retail does not limit
            // the angles after the punch.
            let place = v.refdef;
            if place.eye.is_finite() {
                render_cam.position = place.eye;
            }
            render_cam.pitch_deg = finite_or(place.angles.x, render_cam.pitch_deg);
            render_cam.yaw_deg = finite_or(place.angles.y, render_cam.yaw_deg).rem_euclid(360.0);
            render_cam.roll_deg = finite_or(place.angles.z, 0.0);
            if self.third_cam.third_person && v.view_angles_override.is_none() {
                // `CL_CameraOffset`: the view sits `cam_ofs[2]` behind the eye along the camera
                // angles and looks along them (no world trace: the camera can clip walls).
                let eye = render_cam.position;
                let (origin, angles) = self.third_cam.view_from_eye([eye.x, eye.y, eye.z]);
                render_cam.position = Vec3::new(origin[0], origin[1], origin[2]);
                render_cam.pitch_deg = angles[0].clamp(-89.0, 89.0);
                render_cam.yaw_deg = angles[1].rem_euclid(360.0);
                render_cam.roll_deg = 0.0;
                self.session.picture_from_behind(
                    render_cam.position,
                    Vec3::new(render_cam.pitch_deg, render_cam.yaw_deg, 0.0),
                );
            }
            let base_fov = finite_or(v.fov, default_fov).clamp(10.0, 150.0);
            fov = base_fov.clamp(10.0, 150.0);
            let zoom_ratio = finite_or(self.cvars.get_f32("zoom_sensitivity_ratio"), 1.2).max(0.0);
            sensitivity_scale = compute_zoom_sens_scale(v.hud_fov as f32, default_fov, zoom_ratio);
            if let Some(vm) = &v.viewmodel {
                let gun = place.gun_angles;
                let xf = viewmodel_transform_with_angles(
                    place.gun_origin + v.viewmodel_lag,
                    gun.y,
                    gun.x,
                    gun.z,
                    Vec3::ZERO,
                    vm.right_hand,
                );
                viewmodel_inst = Some((
                    vm.path.as_str(),
                    xf,
                    vm.sequence,
                    vm.body,
                    vm.animtime,
                    vm.right_hand,
                ));
            }
            fog = self.fog_sync.picture(&mut self.cvars, v.fog, v.waterlevel);
            (
                v.beams.as_slice(),
                v.points.as_slice(),
                v.decals.as_slice(),
                Some(&v.custom_decals),
                &v.lightstyles,
                v.lights,
                v.elights.as_slice(),
                (&v.flashes[..], &v.glows[..], &v.hidden_glows[..]),
            )
        } else {
            (
                &[][..],
                &[][..],
                &[][..],
                None,
                &default_lightstyles,
                GpuLightsUniform::default(),
                &[][..],
                (&[][..], &[][..], &[][..]),
            )
        };
        self.mouse_sens_scale = sensitivity_scale;

        let debug_mode =
            if self.cvars.get_bool("r_lightmap") || self.cvars.get_bool("r_lightmap_only") {
                1.0
            } else if self.cvars.get_bool("r_fullbright") {
                2.0
            } else {
                0.0
            };
        let texture_mode = TextureFilterMode::parse(self.cvars.get_str("gl_texturemode"));
        let anisotropy = self.cvars.get_i32("gl_ansio").clamp(1, 16) as u16;
        let fullscreen = rt.window.as_ref().map_or_else(
            || self.cvars.get_bool("fullscreen"),
            |w| w.fullscreen().is_some(),
        );
        let no_msaa = self.launch.no_msaa && fullscreen;
        let msaa_samples = if self.cvars.get_i32("gl_msaa") >= 4 && !no_msaa {
            4
        } else {
            1
        };
        let base_vm_fov = finite_or(self.cvars.get_f32("viewmodel_fov"), 90.0).clamp(50.0, 120.0);
        // Retail draws the gun with the world's projection; `viewmodel_fov` is ours, and its
        // default 90 means exactly that.
        let viewmodel_fov = if base_vm_fov == 90.0 {
            fov
        } else {
            (base_vm_fov * (fov / default_fov.max(1.0))).clamp(10.0, 150.0)
        };
        let decal_limit = self
            .cvars
            .get_i32("mp_decals")
            .min(self.cvars.get_i32("r_decals"))
            .max(0) as usize;
        let wave_height = cs_client::world_range::effective_wave_height(
            self.cvars.get_f32("gl_wateramp"),
            rt.renderer.map_wave_height(),
            movevars_world.is_some(),
        );
        rt.renderer
            .set_z_far(cs_client::world_range::effective_z_far(
                movevars_world,
                self.cvars.get_f32("gl_zmax"),
            ));
        rt.renderer.set_detail_textures_enabled(
            self.cvars.get_bool("r_detailtextures")
                && self.cvars.get_bool("r_detailtexturessupported"),
        );
        let mut overview = None;
        if let (Some(bounds), Some(map)) = (rt.renderer.map_bounds(), self.session.loaded_map()) {
            let input = OverviewInput {
                map,
                bounds,
                walk: self.last_move,
                buttons: self.last_buttons,
                aspect: rt
                    .renderer
                    .view_aspect(self.cvars.get_str("vid_aspect_mode")),
            };
            let hltv = self.hltv.is_some();
            if let Some((camera, projection)) =
                dev_overview::frame(&mut self.dev_overview, &mut self.cvars, hltv, &input)
            {
                render_cam = camera;
                overview = Some(projection);
            }
        }
        let settings = RenderSettings {
            gamma: finite_or(self.cvars.get_f32("gamma"), 2.5).clamp(1.8, 3.0),
            texgamma: finite_or(self.cvars.get_f32("texgamma"), 2.0).clamp(1.8, 3.0),
            lightgamma: finite_or(self.cvars.get_f32("lightgamma"), 2.5).clamp(1.8, 3.0),
            brightness: cs_client::world_range::effective_brightness(
                self.cvars.get_f32("brightness"),
                self.session.max_clients(),
            ),
            gl_overbright: self.cvars.get_bool("gl_overbright"),
            direct: finite_or(self.cvars.get_f32("direct"), 0.9).clamp(0.75, 1.0),
            gl_picmip: self.cvars.get_i32("gl_picmip").clamp(0, 4),
            gl_max_size: self.cvars.get_i32("gl_max_size").clamp(64, 4096) as u32,
            gl_round_down: self.cvars.get_i32("gl_round_down").clamp(0, 3),
            fov_deg: fov,
            viewmodel_fov,
            gl_widescreen_yfov: self.cvars.get_bool("gl_widescreen_yfov"),
            aspect_mode: self.cvars.get_str("vid_aspect_mode"),
            texture_mode,
            anisotropy,
            msaa_samples,
            fullscreen,
            software_mode: self.cvars.get_bool("r_software_mode"),
            r_vis: self.cvars.get_bool("r_vis"),
            scene: SceneCvars::from_cvars(&self.cvars),
            overview,
            r_decals: decal_limit,
            wave_height,
            debug_mode,
            time_sec: cs_client::render::scene::effective_render_time(scene_time, time_sec),
            fog,
        };
        if let Some(ov) = &self.headless_camera_override {
            render_cam = ov.clone();
            viewmodel_inst = None;
        }
        let local_entity_number = self.session.local_slot().map_or(1, |s| u16::from(s) + 1);
        let vm_ref =
            viewmodel_inst.map(
                |(path, xf, seq, body, started, right_hand)| StudioInstance {
                    model_path: path,
                    transform: xf,
                    sequence: seq,
                    frame: 0.0,
                    animtime: started,
                    framerate: 1.0,
                    now: sess_now as f32,
                    body,
                    light_rgb: Vec3::splat(0.95),
                    flip_winding: right_hand,
                    attached_model: None,
                    // The gun carries the number of its player (`hw.dll` `0x1023192b`).
                    entity_index: local_entity_number,
                    ..StudioInstance::default()
                },
            );
        let scene_data = SceneDynamicData {
            vfs: self.vfs.as_ref(),
            viewmodel: vm_ref,
            beams: beams_slice,
            points: points_slice,
            decals: decals_slice,
            decals_reset: has_view && self.frame_view.decals_reset,
            custom_decals: custom_decals_opt,
            lightstyles: lightstyles_ref,
            lights,
            elights: elights_slice,
            flashes,
            glows,
            hidden_glows,
            inset: inset_request,
        };

        self.frame_count += 1;
        let min_in_game_frames = self
            .launch
            .wait_seconds
            .map(|s| ((s * 60.0).ceil() as u64).max(24))
            .unwrap_or(24);
        let waiting_for_game = self.launch.startup_map.is_some()
            || !self.launch.startup_exec.is_empty()
            || self.session.is_active();
        let ready_for_capture = if waiting_for_game {
            (self.in_game_frames >= min_in_game_frames
                && (self.startup_ui_applied || self.launch.startup_ui.is_none()))
                || self.frame_count >= 600
        } else {
            self.frame_count >= 6
        };
        let auto_capture_now = self.launch.auto_screenshot.is_some()
            && if waiting_for_game {
                ready_for_capture
            } else {
                self.frame_count == 6
            };
        let record_target = if self.launch.record_frames == 0 {
            72
        } else {
            self.launch.record_frames
        };
        let record_this_frame = self.launch.record_dir.is_some()
            && ready_for_capture
            && self.recorded_frames < record_target;
        let capture_path = if auto_capture_now {
            self.launch.auto_screenshot.take()
        } else if record_this_frame {
            self.launch
                .record_dir
                .as_ref()
                .map(|dir| dir.join(format!("frame_{:04}.png", self.recorded_frames)))
        } else if let (Some(movie), Some(dir)) = (&mut self.movie, &movie_dir) {
            Some(movie.next_path(dir))
        } else {
            self.pending_screenshot.take()
        };

        rt.renderer
            .decals
            .set_local_spray_player(self.session.local_slot().map(|s| s.saturating_add(1)));
        rt.renderer.set_next_frame_at(self.pacer.next_start());
        #[cfg(feature = "rtx")]
        rt.renderer.wait_for_traced_light(self.movie.is_some());
        let render_result = rt.renderer.render_frame(
            &render_cam,
            &settings,
            &scene_data,
            full_output.textures_delta,
            &paint_jobs,
            full_output.pixels_per_point,
            capture_path.as_deref(),
        );
        if let Some(prev_scene) = rt.renderer.take_entity_scene() {
            self.frame_view.restore_scene(prev_scene);
        }
        let clock = self.session.now();
        for picture in rt.renderer.take_speeds() {
            self.cvars.print(&picture.line(clock - self.drawn_at));
        }
        self.drawn_at = clock;
        if render_result.is_some() {
            if record_this_frame {
                self.recorded_frames += 1;
                if self.recorded_frames >= record_target {
                    if let Some(el) = event_loop {
                        el.exit();
                    }
                    return true;
                }
            }
            if auto_capture_now && self.exit_after_screenshot {
                if let Some(el) = event_loop {
                    el.exit();
                }
                return true;
            }
        }

        // 5. Post-frame actions.
        if let Some(dir) = mount_path_requested
            && let Err(err) = self.mount_gamedir(&dir)
        {
            self.setup_error = Some(err.clone());
            self.cvars.error(err);
        }
        if open_console_from_setup {
            self.console_ui.open();
        }
        if quit_from_setup || quit_from_prompt {
            pending_actions.push(EngineAction::Quit);
        }
        self.apply_demo_ui_actions(demo_actions);
        for (mod_id, allow) in mod_decisions {
            if allow {
                self.mod_transfer.approve(&mod_id);
            } else {
                self.mod_transfer.deny(&mod_id);
            }
        }
        for cmd in self.mod_transfer.take_outgoing_commands() {
            self.session.send_stringcmd(&cmd);
        }
        if let Some((team_only, text)) = sent_chat {
            let cmd = if team_only { "say_team" } else { "say" };
            self.forward_to_server(&format!("{cmd} \"{}\"", quote_chat(&text)));
        }
        if motd_close {
            let motd = &mut self.motd_ui;
            self.session.with_hud_mut(|h| motd.close(Some(h)));
        }
        if let Some(cmd) = vgui_cmd_out {
            self.session.send_stringcmd(&engine_forward(&cmd));
            self.session.with_hud_mut(|h| h.close_vgui_menu());
        } else if vgui_closed {
            self.session.with_hud_mut(|h| h.close_vgui_menu());
        }
        if let Some(cmd) = cmdmenu_exec {
            pending_actions.extend(self.cvars.execute_script(&cmd));
        }
        if vban_cmd.is_some() {
            let bytes = encode_voice_ban_file(&self.player_list_ui.muted_ids);
            if let Err(err) = std::fs::write(self.voice_ban_path(), bytes) {
                self.cvars
                    .error(format!("Failed to write voice_ban.dt: {err}"));
            }
            self.session
                .set_voice_bans(self.player_list_ui.muted_mask, true);
        }
        self.service_server_browser();
        if let Some(rt) = &self.runtime {
            let mut windows = std::mem::take(&mut self.menu_windows);
            windows.follow(&rt.egui_ctx, |window| self.menu_window_shown(window));
            self.menu_windows = windows;
        }
        if let Some((addr, pw)) = pw_submit {
            self.cvars.set("password", &pw);
            self.connect_remote(&addr);
        }
        if cancel_loading {
            self.end_session();
        }
        if should_resume {
            self.hide_game_ui();
            self.chat_ui.open = false;
        }
        let want_addons = self.cvars.get_bool("_cl_addons_folder");
        if let Some(vfs) = &mut self.vfs
            && vfs.addons_folder() != want_addons
        {
            vfs.set_addons_folder(want_addons);
            self.available_maps = vfs.list_maps();
            self.cvars.info(format!(
                "_cl_addons_folder = {} (addons folders re-indexed)",
                i32::from(want_addons)
            ));
        }
        if self.options_ui.hd_models_changed {
            self.options_ui.hd_models_changed = false;
            let enabled = self.cvars.get_bool("cl_hd_models");
            if let Some(vfs) = &mut self.vfs {
                vfs.set_hd_models(enabled);
                self.available_maps = vfs.list_maps();
                if let Some(rt) = &mut self.runtime {
                    rt.renderer.clear_model_caches();
                }
                self.cvars.info(format!(
                    "cl_hd_models = {} (VFS & model cache refreshed)",
                    i32::from(enabled)
                ));
            }
        }
        if let Some(req) = self.options_ui.video_apply_requested.take() {
            self.apply_video_request(req);
        }
        self.store_own_spray();
        if self.options_ui.save_requested {
            self.options_ui.save_requested = false;
            self.save_config();
        }
        if !pending_actions.is_empty() && self.process_actions(pending_actions, event_loop) {
            return true;
        }
        self.sync_cursor_capture();
        // `about_to_wait` asks for the next frame once the pacer allows it.
        false
    }

    fn apply_video_request(&mut self, req: VideoApplyRequest) {
        let mut rebuild_backend = false;
        let desired_backend = req.backend.trim().to_ascii_lowercase();
        if desired_backend != self.active_backend_cvar {
            rebuild_backend = true;
        }
        if let Some(rt) = &mut self.runtime
            && let Some(win) = &rt.window
        {
            if req.fullscreen {
                let exclusive = self.launch.freq.and_then(|hz| {
                    let monitor = win.current_monitor().or_else(|| win.primary_monitor())?;
                    exclusive_video_mode(&monitor, req.width, req.height, hz)
                });
                win.set_fullscreen(Some(match exclusive {
                    Some(mode) => Fullscreen::Exclusive(mode),
                    None => Fullscreen::Borderless(None),
                }));
            } else {
                win.set_fullscreen(None);
                let _ = win.request_inner_size(PhysicalSize::new(req.width, req.height));
            }
            let sz = win.inner_size();
            let rw = if req.fullscreen {
                sz.width.max(1)
            } else {
                req.width.max(1)
            };
            let rh = if req.fullscreen {
                sz.height.max(1)
            } else {
                req.height.max(1)
            };
            rt.renderer.resize(rw, rh);
            rt.renderer
                .sync_swapchain_latency(self.cvars.get_bool("gl_vsync"));
        }
        if rebuild_backend {
            self.rebuild_renderer_backend(&desired_backend);
        }
    }

    /// Live `Options -> Video` backend switch (GAP-222).
    ///
    /// The old [`WindowRuntime`] (its `Renderer`, wgpu `Surface`, and every `egui::TextureId`
    /// bound to the old device) is dropped BEFORE the new instance creates its surface on the same
    /// window: two live swapchains on one HWND make `Surface::configure` fail with "Invalid
    /// surface". When the requested backend is unavailable the previous backend is rebuilt so the
    /// window never ends up without a renderer.
    fn rebuild_renderer_backend(&mut self, desired_backend: &str) {
        let previous_backend = self.active_backend_cvar.clone();
        let Some(old) = self.runtime.take() else {
            return;
        };
        let captured = old.cursor_captured;
        let Some(win) = old.window.clone() else {
            self.runtime = Some(old);
            return;
        };
        // Release the old device, surface and egui textures first.
        drop(old);
        // Every cache that holds `egui::TextureId`s / handles of the destroyed context.
        self.vgui_rt.invalidate_cache();
        self.map_sprites = None;
        self.overview_tex = None;
        self.radar_map = RadarMap::default();
        self.overview_map_name.clear();
        self.menu_ui.clear_texture_caches();

        let (new_renderer, backend) =
            match create_window_renderer(Arc::clone(&win), desired_backend) {
                Ok(r) => (r, desired_backend.to_string()),
                Err(err) => {
                    self.cvars.warn(format!(
                    "GPU backend `{desired_backend}` unavailable ({err}); keeping current backend."
                ));
                    match create_window_renderer(Arc::clone(&win), &previous_backend) {
                        Ok(r) => (r, previous_backend),
                        Err(err) => {
                            self.cvars.error(format!(
                                "GPU backend `{previous_backend}` could not be restored ({err})."
                            ));
                            return;
                        }
                    }
                }
            };
        let mut new_renderer = new_renderer;
        new_renderer.sync_swapchain_latency(self.cvars.get_bool("gl_vsync"));
        let active_map = self.session.loaded_map().map(str::to_string);
        let (egui_ctx, menu_background, brand_logo, hud_sprites, vgui_bank) =
            self.init_egui_context();
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &win,
            Some(1.0),
            None,
            None,
        );
        if let Some(ref map_name) = active_map
            && let Some(vfs) = &self.vfs
            && let Ok(bsp) =
                BspMap::load_with_textures(vfs, map_name, self.cvars.get_bool("r_wadtextures"))
        {
            let sky = SkyboxTextures::load(vfs, &bsp.skyname);
            new_renderer.load_map(&bsp, &sky);
            let _ = new_renderer.prewarm_default_combat_assets(vfs);
            self.render_precache_warmed = false;
        }
        self.cvars.info(format!(
            "Switched GPU renderer backend to {} ({})",
            new_renderer.backend_name, new_renderer.adapter_name
        ));
        self.active_backend_cvar = backend;
        if let Some(vfs) = &self.vfs {
            self.vgui_rt.load_scheme_fonts(vfs);
        }
        self.runtime = Some(WindowRuntime {
            window: Some(win),
            renderer: new_renderer,
            egui_ctx,
            egui_state: Some(egui_state),
            menu_background,
            brand_logo,
            hud_sprites,
            vgui_bank,
            cursor_captured: captured,
        });
    }

    fn init_egui_context(
        &self,
    ) -> (
        egui::Context,
        Option<MenuBackgroundTextures>,
        Option<egui::TextureHandle>,
        Option<HudSprites>,
        VguiAssetBank,
    ) {
        let egui_ctx = egui::Context::default();
        egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        egui_ctx.set_zoom_factor(1.0);
        egui_ctx.set_pixels_per_point(1.0);
        apply_vgui2_theme(&egui_ctx, self.palette);
        if let Some(vfs) = &self.vfs {
            install_scheme_fonts_into_egui(&egui_ctx, vfs, &self.vgui_rt.scheme_fonts);
        }
        let hd_bg = self.cvars.get_str("hd_background").trim() == "1";
        let menu_background = self
            .vfs
            .as_ref()
            .and_then(|vfs| MenuBackgroundTextures::load(&egui_ctx, vfs, hd_bg));
        let brand_logo =
            cs_client::ui::vgui_assets::load_brand_logo_texture(&egui_ctx, "cs16_brand_logo");
        let hud_sprites = self
            .vfs
            .as_ref()
            .map(|vfs| HudSprites::load(&egui_ctx, vfs));
        let vgui_bank = VguiAssetBank::load(&egui_ctx, self.vfs.as_ref());
        (
            egui_ctx,
            menu_background,
            brand_logo,
            hud_sprites,
            vgui_bank,
        )
    }

    fn apply_startup_commands(&mut self, event_loop: Option<&ActiveEventLoop>) -> bool {
        if let Some(ui_mode) = self.launch.startup_ui.as_deref() {
            match ui_mode.to_ascii_lowercase().as_str() {
                "buy:rifles" => {
                    self.cvars.set("bot_quota", "0");
                    self.cvars.set("mp_startmoney", "16000");
                }
                "ak47" | "drop:ak47" | "aztec:water" | "m4a1:silenced" | "awp:scope"
                | "aug:zoom" => {
                    self.cvars.set("bot_quota", "0");
                    self.cvars.set("mp_startmoney", "16000");
                    self.cvars.set("mp_freezetime", "0");
                }
                "blood:bot" => {
                    self.cvars.set("bot_quota", "0");
                    self.cvars.set("mp_startmoney", "16000");
                    self.cvars.set("mp_freezetime", "0");
                    self.cvars.set("bot_stop", "1");
                }
                "preview" => {
                    self.cvars.set("bot_quota", "9");
                    self.cvars.set("mp_startmoney", "16000");
                    self.cvars.set("mp_freezetime", "0");
                    self.cvars.set("net_graph", "1");
                    self.cvars.set("net_graphpos", "2");
                }
                _ => {}
            }
        }
        let startup_cmds = std::mem::take(&mut self.launch.startup_exec);
        for cmd in startup_cmds {
            let actions = self.cvars.execute_script(&cmd);
            if self.process_actions(actions, event_loop) {
                return true;
            }
        }
        if let Some(map) = self.launch.startup_map.clone() {
            self.start_local_map(&map);
        }
        if let Some(ui_mode) = self.launch.startup_ui.take() {
            let lower = ui_mode.to_ascii_lowercase();
            if lower == "options" {
                self.options_ui.open = true;
            } else if let Some(tab_name) = lower.strip_prefix("options:") {
                if let Some(tab) = cs_client::ui::options::OptionsTab::from_name(tab_name) {
                    self.options_ui.tab = tab;
                }
                self.options_ui.open = true;
            } else {
                match lower.as_str() {
                    "newgame" => self.menu_ui.new_game_open = true,
                    "newgame:bots" => self.menu_ui.open_new_game_bots_tab(),
                    "servers" => {
                        self.menu_ui.find_servers_open = true;
                        self.menu_ui.server_browser.open = true;
                    }
                    "console" => self.console_ui.open(),
                    "console:autocomplete" => {
                        self.console_ui.open_with_line("cl_b");
                    }
                    "playerlist" => self.player_list_ui.open = true,
                    "demo" => self.demo_player_ui.open = true,
                    _ => {
                        self.launch.startup_ui = Some(ui_mode);
                    }
                }
            }
            self.menu_ui.visible |= self.launch.startup_ui.is_none();
            self.sync_cursor_capture();
        }
        false
    }

    /// Run headless offscreen without creating any visible OS window (for `cargo xtask visual-diff`
    /// and headless frame-sequence recording).
    pub fn run_headless(mut self) -> Result<(), String> {
        if let Some(dir) = &self.launch.record_dir {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("create record dir {}: {e}", dir.display()))?;
            let fps = self.launch.record_fps.clamp(1.0, 120.0);
            self.headless_fixed_dt = Some(1.0 / fps);
        }
        let renderer = Renderer::new_headless(self.launch.width, self.launch.height)?;
        if !self
            .cvars
            .get_str("r_refdll")
            .eq_ignore_ascii_case(&renderer.backend_name)
        {
            self.cvars.set("r_refdll", "auto");
        }
        self.active_backend_cvar = self.cvars.get_str("r_refdll").to_ascii_lowercase();
        let (egui_ctx, menu_background, brand_logo, hud_sprites, vgui_bank) =
            self.init_egui_context();
        info!(gpu = %renderer.adapter_name, "ReStrike is ready without a window");
        self.runtime = Some(WindowRuntime {
            window: None,
            renderer,
            egui_ctx,
            egui_state: None,
            menu_background,
            brand_logo,
            hud_sprites,
            vgui_bank,
            cursor_captured: false,
        });
        if self.apply_startup_commands(None) {
            self.end_session();
            return Ok(());
        }
        let timeout_secs = if self.launch.record_dir.is_some() {
            90
        } else {
            30
        };
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        while Instant::now() < deadline {
            if self.render_and_step(None) {
                self.end_session();
                return Ok(());
            }
            if self.launch.record_dir.is_some() && self.is_in_game() {
                if self.last_connect_addr.is_some() {
                    let fps = self.launch.record_fps.clamp(1.0, 120.0);
                    std::thread::sleep(Duration::from_secs_f32(1.0 / fps));
                }
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        let pending = self.launch.auto_screenshot.take();
        let rec_dir = self.launch.record_dir.take();
        let rec_done = self.recorded_frames;
        let rec_target = if self.launch.record_frames == 0 {
            72
        } else {
            self.launch.record_frames
        };
        self.end_session();
        if let Some(path) = pending {
            return Err(format!(
                "headless run timed out after {timeout_secs}s before saving {} (in_game_frames={}, frames={})",
                path.display(),
                self.in_game_frames,
                self.frame_count
            ));
        }
        if let Some(dir) = rec_dir
            && rec_done < rec_target
        {
            return Err(format!(
                "headless recording timed out after {timeout_secs}s in {} ({rec_done}/{rec_target} frames)",
                dir.display()
            ));
        }
        Ok(())
    }
}

impl ApplicationHandler for Cs16App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.runtime.is_some() {
            return;
        }

        let mut attrs = Window::default_attributes()
            .with_title("Counter-Strike")
            .with_inner_size(PhysicalSize::new(self.launch.width, self.launch.height));
        if self.cvars.get_bool("fullscreen") {
            // `-freq <hz>`: exclusive fullscreen at the requested refresh rate when the monitor
            // offers that mode at the window size; otherwise borderless.
            let exclusive = self.launch.freq.and_then(|hz| {
                let monitor = event_loop
                    .primary_monitor()
                    .or_else(|| event_loop.available_monitors().next())?;
                exclusive_video_mode(&monitor, self.launch.width, self.launch.height, hz)
            });
            attrs = attrs.with_fullscreen(Some(match exclusive {
                Some(mode) => Fullscreen::Exclusive(mode),
                None => Fullscreen::Borderless(None),
            }));
        }
        if let Some(icon) = load_window_icon(self.vfs.as_ref()) {
            attrs = attrs.with_window_icon(Some(icon));
        }
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        self.window_scale = window.scale_factor();
        if window.fullscreen().is_none() && window.inner_size() != self.window_px {
            let _ = window.request_inner_size(self.window_px);
        }

        let desired_backend = self.cvars.get_str("r_refdll").to_ascii_lowercase();
        let mut renderer = match create_window_renderer(Arc::clone(&window), &desired_backend) {
            Ok(r) => {
                self.active_backend_cvar = desired_backend;
                r
            }
            Err(err) => {
                warn!(backend = %desired_backend, %err, "Requested GPU backend unavailable; falling back to default");
                self.cvars.set("r_refdll", "auto");
                self.active_backend_cvar = "auto".to_string();
                Renderer::new(Arc::clone(&window))
            }
        };
        renderer.sync_swapchain_latency(self.cvars.get_bool("gl_vsync"));
        let (egui_ctx, menu_background, brand_logo, hud_sprites, vgui_bank) =
            self.init_egui_context();
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(1.0),
            None,
            None,
        );

        info!(gpu = %renderer.adapter_name, "ReStrike is ready");

        self.runtime = Some(WindowRuntime {
            window: Some(window),
            renderer,
            egui_ctx,
            egui_state: Some(egui_state),
            menu_background,
            brand_logo,
            hud_sprites,
            vgui_bank,
            cursor_captured: false,
        });

        let _ = self.apply_startup_commands(Some(event_loop));
        if let Some(rt) = &self.runtime
            && let Some(win) = &rt.window
        {
            win.request_redraw();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        self.last_cursor.watch(&event);
        let input = matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::Focused(_)
        );
        if input && self.input_comes(Some(event_loop)) {
            return;
        }
        let for_egui = always_for_egui(&event);
        if for_egui {
            self.tell_egui(&event);
        }
        match &event {
            WindowEvent::CloseRequested => {
                if self.cvars.is_dirty() {
                    self.save_config();
                }
                self.end_session();
                event_loop.exit();
                return;
            }
            WindowEvent::Focused(focused) => self.focus_changed(*focused, Some(event_loop)),
            WindowEvent::Resized(new_size) => {
                if let Some(rt) = &mut self.runtime {
                    // The event can be older than a change of the scale that came after it.
                    let size = rt.window.as_ref().map_or(*new_size, |win| win.inner_size());
                    if size.width > 0
                        && let Some(win) = &rt.window
                        && win.fullscreen().is_none()
                        && win.scale_factor() == self.window_scale
                    {
                        self.window_px = size;
                    }
                    rt.renderer.resize(size.width, size.height);
                    // Windows runs its own loop while a border or the title bar is dragged:
                    // `about_to_wait` is silent there, so these events keep the frames coming.
                    if let Some(win) = &rt.window {
                        win.request_redraw();
                    }
                }
            }
            WindowEvent::ScaleFactorChanged {
                inner_size_writer,
                scale_factor,
            } => {
                self.window_scale = *scale_factor;
                // The original counts in real pixels: a window that moves to a screen with another
                // scale keeps its size.
                if let Some(win) = self.runtime.as_ref().and_then(|rt| rt.window.as_ref())
                    && win.fullscreen().is_none()
                {
                    let _ = inner_size_writer.clone().request_inner_size(self.window_px);
                }
            }
            WindowEvent::Moved(_) => {
                if let Some(win) = self.runtime.as_ref().and_then(|rt| rt.window.as_ref()) {
                    win.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                if self.handle_mouse_button(*button, pressed, Some(event_loop)) {
                    return;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.wants_mouse_capture() {
                    let notches = match delta {
                        MouseScrollDelta::LineDelta(_, y) => {
                            self.input_state.accumulate_wheel(*y, true)
                        }
                        MouseScrollDelta::PixelDelta(pos) => {
                            self.input_state.accumulate_wheel(pos.y as f32, false)
                        }
                    };
                    let count = notches.unsigned_abs().min(16);
                    let key_name = if notches >= 0 {
                        "mwheelup"
                    } else {
                        "mwheeldown"
                    };
                    for _ in 0..count {
                        let _ = self.handle_bound_key(key_name, true, Some(event_loop));
                        let _ = self.handle_bound_key(key_name, false, Some(event_loop));
                    }
                    return;
                }
            }
            WindowEvent::KeyboardInput {
                event: key,
                is_synthetic,
                ..
            } => {
                let pressed = key.state == ElementState::Pressed;
                // winit makes up presses and releases for the keys that are down when the focus
                // comes and goes. The original only hears the keyboard's own repeats, and the
                // releases come from `focus_changed`.
                if *is_synthetic {
                    return;
                }
                if let PhysicalKey::Code(code) = key.physical_key
                    && self.handle_key(code, pressed, key.repeat, Some(event_loop))
                {
                    return;
                }
            }
            WindowEvent::RedrawRequested => {
                // The OS can ask for a repaint at any time; that must not start a frame early.
                if self.frame_due.is_none() {
                    let now = Instant::now();
                    if self.pacer.poll(now, self.frame_target()) != Pace::Run {
                        return;
                    }
                    self.frame_due = Some(now);
                }
                let _ = self.render_and_step(Some(event_loop));
                return;
            }
            _ => {}
        }

        if !for_egui && !self.wants_mouse_capture() {
            self.tell_egui(&event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.input_state.flow.focus_settled();
        let Some(win) = self.runtime.as_ref().and_then(|rt| rt.window.clone()) else {
            return;
        };
        let now = Instant::now();
        let pace = self.after_events(now);
        if self.events_handled(pace, Some(event_loop)) {
            return;
        }
        // On Windows a redraw request is a message of its own, sent through the window procedure for
        // every frame; a minimized window gets none and so draws nothing until it is back.
        let drawn = cfg!(windows) && pace == Pace::Run && win.is_minimized() != Some(true);
        if drawn {
            let _ = self.render_and_step(Some(event_loop));
        } else if pace == Pace::Run {
            win.request_redraw();
        }
        event_loop.set_control_flow(match pace {
            Pace::Run if drawn => ControlFlow::Poll,
            // Also keeps a minimized window from spinning.
            _ if !win.has_focus() => ControlFlow::WaitUntil(now + UNFOCUSED_WAIT),
            Pace::SleepUntil(t) => ControlFlow::WaitUntil(t),
            Pace::Run | Pace::Poll => ControlFlow::Poll,
        });
    }

    fn device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.wants_mouse_capture()
            && !self.input_comes(Some(event_loop))
        {
            self.raw_mouse_motion(dx, dy);
        }
    }
}

/// A chat line inside quotes: a `"` would end the quoted argument, so it becomes `'`.
fn quote_chat(text: &str) -> String {
    text.replace('"', "'")
}

/// Keeps the newest [`MAX_FEED`] entries.
fn trim_feed<T>(v: &mut Vec<T>) {
    let extra = v.len().saturating_sub(MAX_FEED);
    v.drain(..extra);
}

fn digit_of(code: KeyCode) -> Option<u8> {
    Some(match code {
        KeyCode::Digit0 => 0,
        KeyCode::Digit1 => 1,
        KeyCode::Digit2 => 2,
        KeyCode::Digit3 => 3,
        KeyCode::Digit4 => 4,
        KeyCode::Digit5 => 5,
        KeyCode::Digit6 => 6,
        KeyCode::Digit7 => 7,
        KeyCode::Digit8 => 8,
        KeyCode::Digit9 => 9,
        _ => return None,
    })
}

fn mouse_button_to_goldsrc(button: MouseButton) -> Option<&'static str> {
    match button {
        MouseButton::Left => Some("mouse1"),
        MouseButton::Right => Some("mouse2"),
        MouseButton::Middle => Some("mouse3"),
        MouseButton::Back => Some("mouse4"),
        MouseButton::Forward => Some("mouse5"),
        MouseButton::Other(_) => None,
    }
}

/// First `<dir>/<prefix>NNNN.bmp` that does not exist yet. hw.dll `0x101a5be0` tries the
/// numbers 0 to 999 and then takes no picture.
fn next_snapshot_path(dir: &Path, prefix: &str) -> Option<PathBuf> {
    (0..1000u32)
        .map(|n| dir.join(format!("{prefix}{n:04}.bmp")))
        .find(|p| !p.exists())
}

/// The screen sizes the options list: those of the monitor from 640x480 on.
fn screen_sizes(monitor: &winit::monitor::MonitorHandle) -> Vec<(u32, u32)> {
    let sizes = monitor.video_modes().map(|mode| mode.size());
    let sizes = sizes.map(|size| (size.width, size.height));
    let mut sizes: Vec<_> = sizes.filter(|(w, h)| *w >= 640 && *h >= 480).collect();
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

/// `-freq <hz>`: the exclusive video mode of `monitor` at `w x h` closest to `hz`.
fn exclusive_video_mode(
    monitor: &winit::monitor::MonitorHandle,
    w: u32,
    h: u32,
    hz: u32,
) -> Option<winit::monitor::VideoModeHandle> {
    let handles: Vec<_> = monitor.video_modes().collect();
    let modes: Vec<(u32, u32, u32)> = handles
        .iter()
        .map(|m| {
            let s = m.size();
            (s.width, s.height, m.refresh_rate_millihertz())
        })
        .collect();
    let idx = pick_video_mode_index(&modes, w, h, hz)?;
    handles.into_iter().nth(idx)
}

/// `-freq <hz>`: index of the video mode `(width, height, millihertz)` that matches the window
/// size and is closest to `hz` (within 1.5 Hz), if any.
fn pick_video_mode_index(modes: &[(u32, u32, u32)], w: u32, h: u32, hz: u32) -> Option<usize> {
    let want = u64::from(hz) * 1000;
    modes
        .iter()
        .enumerate()
        .filter(|(_, (mw, mh, _))| *mw == w && *mh == h)
        .map(|(i, (_, _, mhz))| (i, u64::from(*mhz).abs_diff(want)))
        .filter(|(_, d)| *d <= 1500)
        .min_by_key(|(_, d)| *d)
        .map(|(i, _)| i)
}

/// Open an already validated `http(s)` URL in the system browser (no shell involved).
fn open_external_url(url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Legacy pre-v1.0 `rs16` and Xash3D/GoldSrc configs archived `r_refdll "gl"` as the default
/// hardware renderer (before `r_refdll` became the wgpu backend selector with default `"auto"`).
/// Migrate those legacy configs to `"auto"` so desktop GPUs prefer Vulkan/DX12/Metal, while
/// preserving an explicit `r_refdll "gl"` saved by v1.0+ Video Options.
fn migrate_legacy_r_refdll(cvars: &mut CVarRegistry, local_config_is_v1_modern: bool) {
    if cvars.get_str("r_refdll").eq_ignore_ascii_case("gl") && !local_config_is_v1_modern {
        info!(
            "Migrating legacy r_refdll \"gl\" from pre-v1.0/GoldSrc config to \"auto\" (Vulkan/DX12 preferred)"
        );
        cvars.set("r_refdll", "auto");
    }
}

/// Map `r_refdll` (`auto`, `vulkan`, `dx12`, `metal`, `gl`) to a primary-first
/// surface-backed [`Renderer`].
#[inline(never)]
fn create_window_renderer(window: Arc<Window>, backend_cvar: &str) -> Result<Renderer, String> {
    Renderer::new_for_window(window, backend_cvar).map(|r| *r)
}

/// Lock `egui::RawInput` to an exact `1.0` `pixels_per_point` physical pixel grid (`phys_w x phys_h`)
/// regardless of Windows/macOS DPI scaling (`100%`, `125%`, `150%`, `200%`).
///
/// `egui_winit::State::on_window_event` divides `PhysicalPosition` cursor/touch/scroll deltas by
/// `window.scale_factor()`; multiplying those events back by `event_scale` restores 1:1 physical
/// coordinates so `ctx.content_rect()` at `1280x720` is always exactly `1280x720` and clicks hit
/// exact pixel positions.
fn normalize_raw_input_physical_pixels(
    raw_input: &mut egui::RawInput,
    phys_w: u32,
    phys_h: u32,
    event_scale: f32,
) {
    let scale = if event_scale.is_finite() && event_scale > 1e-3 {
        event_scale
    } else {
        1.0
    };
    raw_input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(phys_w.max(1) as f32, phys_h.max(1) as f32),
    ));
    let vp = raw_input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default();
    vp.native_pixels_per_point = Some(1.0);
    if let Some(ref mut r) = vp.inner_rect {
        *r = egui::Rect::from_min_max(
            egui::Pos2::new(r.min.x * scale, r.min.y * scale),
            egui::Pos2::new(r.max.x * scale, r.max.y * scale),
        );
    }
    if let Some(ref mut r) = vp.outer_rect {
        *r = egui::Rect::from_min_max(
            egui::Pos2::new(r.min.x * scale, r.min.y * scale),
            egui::Pos2::new(r.max.x * scale, r.max.y * scale),
        );
    }
    if (scale - 1.0).abs() > 1e-4 {
        for ev in &mut raw_input.events {
            match ev {
                egui::Event::PointerMoved(pos) => {
                    pos.x *= scale;
                    pos.y *= scale;
                }
                egui::Event::PointerButton { pos, .. } => {
                    pos.x *= scale;
                    pos.y *= scale;
                }
                egui::Event::Touch { pos, .. } => {
                    pos.x *= scale;
                    pos.y *= scale;
                }
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta,
                    ..
                } => {
                    delta.x *= scale;
                    delta.y *= scale;
                }
                _ => {}
            }
        }
    }
}

fn physical_key_to_goldsrc(code: KeyCode) -> Option<&'static str> {
    Some(match code {
        KeyCode::KeyA => "a",
        KeyCode::KeyB => "b",
        KeyCode::KeyC => "c",
        KeyCode::KeyD => "d",
        KeyCode::KeyE => "e",
        KeyCode::KeyF => "f",
        KeyCode::KeyG => "g",
        KeyCode::KeyH => "h",
        KeyCode::KeyI => "i",
        KeyCode::KeyJ => "j",
        KeyCode::KeyK => "k",
        KeyCode::KeyL => "l",
        KeyCode::KeyM => "m",
        KeyCode::KeyN => "n",
        KeyCode::KeyO => "o",
        KeyCode::KeyP => "p",
        KeyCode::KeyQ => "q",
        KeyCode::KeyR => "r",
        KeyCode::KeyS => "s",
        KeyCode::KeyT => "t",
        KeyCode::KeyU => "u",
        KeyCode::KeyV => "v",
        KeyCode::KeyW => "w",
        KeyCode::KeyX => "x",
        KeyCode::KeyY => "y",
        KeyCode::KeyZ => "z",
        KeyCode::Comma => ",",
        KeyCode::Period => ".",
        KeyCode::Minus => "-",
        KeyCode::Equal => "=",
        KeyCode::BracketLeft => "[",
        KeyCode::BracketRight => "]",
        KeyCode::Semicolon => ";",
        KeyCode::Quote => "'",
        KeyCode::Slash => "/",
        KeyCode::Backslash => "\\",
        KeyCode::Space => "space",
        KeyCode::Enter => "enter",
        KeyCode::NumpadEnter => "kp_enter",
        KeyCode::NumpadMultiply => "kp_mul",
        KeyCode::NumpadDivide => "kp_slash",
        KeyCode::NumpadAdd => "kp_plus",
        KeyCode::NumpadSubtract => "kp_minus",
        KeyCode::NumpadDecimal => "kp_del",
        KeyCode::Numpad0 => "kp_ins",
        KeyCode::Numpad1 => "kp_end",
        KeyCode::Numpad2 => "kp_downarrow",
        KeyCode::Numpad3 => "kp_pgdn",
        KeyCode::Numpad4 => "kp_leftarrow",
        KeyCode::Numpad5 => "kp_5",
        KeyCode::Numpad6 => "kp_rightarrow",
        KeyCode::Numpad7 => "kp_home",
        KeyCode::Numpad8 => "kp_uparrow",
        KeyCode::Numpad9 => "kp_pgup",
        KeyCode::CapsLock => "capslock",
        KeyCode::SuperLeft | KeyCode::SuperRight => "win",
        KeyCode::Backspace => "backspace",
        KeyCode::ControlLeft | KeyCode::ControlRight => "ctrl",
        KeyCode::ShiftLeft | KeyCode::ShiftRight => "shift",
        KeyCode::AltLeft | KeyCode::AltRight => "alt",
        KeyCode::Tab => "tab",
        KeyCode::ArrowUp => "uparrow",
        KeyCode::ArrowDown => "downarrow",
        KeyCode::ArrowLeft => "leftarrow",
        KeyCode::ArrowRight => "rightarrow",
        KeyCode::Insert => "ins",
        KeyCode::Delete => "del",
        KeyCode::Home => "home",
        KeyCode::End => "end",
        KeyCode::PageUp => "pgup",
        KeyCode::PageDown => "pgdn",
        KeyCode::Digit0 => "0",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        KeyCode::Digit5 => "5",
        KeyCode::Digit6 => "6",
        KeyCode::Digit7 => "7",
        KeyCode::Digit8 => "8",
        KeyCode::Digit9 => "9",
        KeyCode::F1 => "f1",
        KeyCode::F2 => "f2",
        KeyCode::F3 => "f3",
        KeyCode::F4 => "f4",
        KeyCode::F5 => "f5",
        KeyCode::F6 => "f6",
        KeyCode::F7 => "f7",
        KeyCode::F8 => "f8",
        KeyCode::F9 => "f9",
        KeyCode::F10 => "f10",
        KeyCode::F11 => "f11",
        KeyCode::F12 => "f12",
        KeyCode::Pause => "pause",
        KeyCode::Backquote => "`",
        KeyCode::Escape => "escape",
        _ => return None,
    })
}

/// Execute the GoldSrc startup config chain (`valve.rc` -> `config.cfg` -> `autoexec.cfg` ->
/// `userconfig.cfg`) from VFS and user config directory, processing `EngineAction::ExecFile`
/// recursively with depth & cycle protection.
fn exec_startup_config_chain(cvars: &mut CVarRegistry, vfs: Option<&Vfs>, config_path: &Path) {
    let user_dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut visited: HashSet<String> = HashSet::new();
    let mut stack: Vec<(String, usize)> = Vec::new();
    // Push in reverse so `valve.rc` runs first, then `config.cfg`, `autoexec.cfg`, `userconfig.cfg`.
    for name in ["userconfig.cfg", "autoexec.cfg", "config.cfg", "valve.rc"] {
        stack.push((name.to_string(), 0));
    }

    while let Some((file, depth)) = stack.pop() {
        if depth > 16 {
            continue;
        }
        let norm = file.trim().replace('\\', "/").to_ascii_lowercase();
        if norm.is_empty() || !visited.insert(norm.clone()) {
            continue;
        }

        let mut sources: Vec<String> = Vec::new();
        if let Some(v) = vfs
            && let Ok(content) = v.read_string_lossy(&file)
        {
            sources.push(content);
        }
        let local_candidate = if norm == "config.cfg" {
            config_path.to_path_buf()
        } else {
            user_dir.join(&file)
        };
        if let Ok(content) = std::fs::read_to_string(&local_candidate) {
            sources.push(content);
        }

        for content in sources {
            let actions = cvars.execute_file(&norm, &content);
            let mut nested: Vec<String> = actions
                .into_iter()
                .filter_map(|a| match a {
                    EngineAction::ExecFile(next) => Some(next),
                    _ => None,
                })
                .collect();
            nested.reverse();
            for next in nested {
                stack.push((next, depth + 1));
            }
        }
    }
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// GoldSrc `IN_MouseMove` zoom sensitivity multiplier (`client.dll` `0x10036130..10036270`):
/// returns `(fov / default_fov) * zoom_ratio` whenever zoomed (`fov != default_fov`), unclamped.
fn compute_zoom_sens_scale(fov: f32, default_fov: f32, zoom_ratio: f32) -> f32 {
    if default_fov > 1.0 && (fov - default_fov).abs() > 1e-4 {
        (fov / default_fov) * zoom_ratio.max(0.0)
    } else {
        1.0
    }
}

/// `m_customaccel` and its parameters.
struct MouseAccel {
    mode: f32,
    scale: f32,
    max: f32,
    exponent: f32,
}

/// Sensitivity, zoom and acceleration of one mouse sample (`client.dll` `0x10036130..10036270`),
/// before `m_yaw` and `m_pitch`. `zoom` is 1 without zoom. With acceleration the zoom counts
/// twice: in the base sensitivity and again after the cap. Any non-zero mode accelerates; mode 2
/// also multiplies by `m_yaw` and `m_pitch` here.
fn scale_mouse_move(
    fx: f32,
    fy: f32,
    sensitivity: f32,
    zoom: f32,
    accel: &MouseAccel,
    m_yaw: f32,
    m_pitch: f32,
) -> (f32, f32) {
    // The HUD reports 0 for "no zoom sensitivity", which means the plain one.
    let zoomed = sensitivity * zoom;
    let base = if zoomed == 0.0 { sensitivity } else { zoomed };
    if accel.mode == 0.0 {
        return (fx * base, fy * base);
    }
    let speed = (fx * fx + fy * fy).sqrt();
    let mut gain = finite_or(speed.powf(accel.exponent) * accel.scale, 0.0) + base;
    if accel.max > 1e-4 {
        gain = gain.min(accel.max);
    }
    gain *= zoom;
    if accel.mode == 2.0 {
        (fx * gain * m_yaw, fy * gain * m_pitch)
    } else {
        (fx * gain, fy * gain)
    }
}

/// The view angles of a command: a dead player keeps sending the last ones from when it was alive
/// (`client.dll` `0x101277d4`) while the view stays free. Observers have health 1. Before the
/// player was ever alive the view is sent.
fn command_angles(last_alive: &mut Option<Vec3>, health: u8, view: Vec3) -> Vec3 {
    if health > 0 {
        *last_alive = Some(view);
        view
    } else {
        last_alive.unwrap_or(view)
    }
}

/// Converts 1-based `HudState.players` entity keys to 0-based `ScoreRow.slot` and `names` keys.
///
/// `bots` are the 0-based slots whose userinfo has `*bot > 0`; `local_slot` is the viewer's
/// 0-based slot. The status flags follow retail `GetPlayerScoreInfo` (client.dll 0x10032070):
/// the bomb carrier is shown to unassigned/Terrorist viewers (team number < 2) or any dead viewer,
/// the VIP and defuse kit to unassigned/CT viewers (team number 0 or 2) or any dead viewer.
fn build_score_rows(
    hud: &HudState,
    names: &BTreeMap<u8, String>,
    bots: &BTreeSet<u8>,
    local_slot: Option<u8>,
) -> (Vec<ScoreRow>, i16, i16) {
    let local = local_slot.and_then(|s| hud.players.get(&(s.saturating_add(1))));
    let (see_bomb, see_vip_kit) = cs_client::ui::scoreboard::score_status_visibility(
        local.map(|p| p.team.as_str()),
        local.is_some_and(|p| p.attrib & 1 != 0),
    );
    let rows = hud
        .players
        .iter()
        .filter(|(_, p)| {
            matches!(
                p.team.as_str(),
                "CT" | "TERRORIST" | "SPECTATOR" | "UNASSIGNED"
            )
        })
        .filter_map(|(slot, p)| {
            let slot0 = slot.checked_sub(1)?;
            Some(ScoreRow {
                slot: slot0,
                name: names
                    .get(&slot0)
                    .cloned()
                    .unwrap_or_else(|| format!("player {slot}")),
                frags: p.frags,
                deaths: p.deaths,
                ping: p.ping,
                team: p.team.clone(),
                dead: p.attrib & 1 != 0,
                bomb: p.attrib & 2 != 0 && see_bomb,
                vip: p.attrib & 4 != 0 && see_vip_kit,
                defuser: p.attrib & 8 != 0 && see_vip_kit,
                bot: bots.contains(&slot0),
            })
        })
        .collect();
    (
        rows,
        hud.team_scores.get("CT").copied().unwrap_or(0),
        hud.team_scores.get("TERRORIST").copied().unwrap_or(0),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ShellStuffAction {
    PlaySound(String),
    SpeakSentence {
        spec: String,
        reliable: bool,
    },
    Mp3(Vec<String>),
    Cd(Vec<String>),
    StopSound,
    Echo(String),
    /// A command of the client DLL, fit for `execute_script`.
    Client(String),
}

/// The line of a command of the client DLL: its registered name and at most a number.
fn client_command_line(cmd: &ConsoleCommand) -> Option<String> {
    let name = cs_cvar::client_dll_command(&cmd.name)?;
    let number = cmd.args.first().and_then(|arg| arg.parse::<i32>().ok());
    Some(number.map_or_else(|| name.clone(), |n| format!("{name} {n}")))
}

/// Allowlisted `svc_stufftext` commands handled by the shell without re-parsing through `execute_script`.
fn classify_shell_command(cmd: &ConsoleCommand) -> Option<ShellStuffAction> {
    match cmd.name.to_ascii_lowercase().as_str() {
        "stopsound" => Some(ShellStuffAction::StopSound),
        "echo" => Some(ShellStuffAction::Echo(cmd.args.join(" "))),
        "mp3"
            if matches!(
                cmd.args.first().map(String::as_str),
                Some("play" | "loop" | "stop")
            ) =>
        {
            Some(ShellStuffAction::Mp3(cmd.args.clone()))
        }
        "cd" if matches!(
            cmd.args.first().map(String::as_str),
            Some("play" | "loop" | "stop" | "off")
        ) =>
        {
            Some(ShellStuffAction::Cd(cmd.args.clone()))
        }
        "spk" | "speak" | "play" => {
            if cmd.args.len() != 1 {
                return None;
            }
            let sample = cmd.args[0].trim();
            if sample.is_empty()
                || sample.starts_with(['/', '\\'])
                || sample.contains("..")
                || sample.contains([';', '\n', '\r', '\0'])
            {
                return None;
            }
            if (cmd.name.eq_ignore_ascii_case("spk") || cmd.name.eq_ignore_ascii_case("speak"))
                && !sample.to_ascii_lowercase().ends_with(".wav")
            {
                Some(ShellStuffAction::SpeakSentence {
                    spec: sample.to_string(),
                    reliable: cmd.name.eq_ignore_ascii_case("spk"),
                })
            } else {
                Some(ShellStuffAction::PlaySound(sample.to_string()))
            }
        }
        _ => client_command_line(cmd).map(ShellStuffAction::Client),
    }
}

fn vgui_menu_fallback_lines(menu: &VguiMenuState) -> Vec<String> {
    match menu.menu_id {
        2 => vec![
            "Select Team".into(),
            String::new(),
            "1. Terrorist Force".into(),
            "2. Counter-Terrorist Force".into(),
            String::new(),
            "5. Auto-Assign".into(),
            "6. Spectator".into(),
        ],
        3 | 26 => vec![
            "Select Class".into(),
            String::new(),
            "1 - 4. Choose Appearance".into(),
            "5. Auto-Select".into(),
        ],
        28 => vec![
            "Buy Menu".into(),
            String::new(),
            "Press 1-8 to select, 0 to exit".into(),
        ],
        id => vec![
            format!("Server Menu #{id}"),
            String::new(),
            "Press number key to select, 0 to exit".into(),
        ],
    }
}

fn vgui_menu_select_command(menu_id: u8, n: u8) -> String {
    match menu_id {
        2 => format!("jointeam {n}"),
        3 | 26 => format!("joinclass {n}"),
        _ => format!("menuselect {n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_clientcore::hud::PlayerScore;

    #[test]
    fn the_console_file_has_every_line_once_also_when_the_console_forgets_them() {
        let path = std::env::temp_dir().join(format!("cs16-console-{}.log", std::process::id()));
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut file = ConsoleFile::create(&path).expect("a file");
        let mut expected = String::new();
        for n in 0..5_000 {
            cvars.info(format!("line {n}\n"));
            expected += &format!("line {n}\n");
            if n % 700 == 0 {
                file.write(&cvars);
            }
        }
        file.write(&cvars);
        file.write(&cvars);
        let text = std::fs::read_to_string(&path).expect("text");
        let _ = std::fs::remove_file(&path);
        assert!(text.replace("\r\n", "\n").ends_with(&expected));
        assert_eq!(text.matches("line 4999").count(), 1);
    }

    #[test]
    fn a_timedemo_counts_the_frames_after_the_first_in_real_time() {
        let mut run = TimeDemo::default();
        assert_eq!(run.result(), "0 frames 1.000 seconds 0.000 fps");
        let start = Instant::now();
        for frame in 0..=2000u32 {
            run.frame(start + Duration::from_micros(625) * frame);
        }
        assert_eq!(run.result(), "2000 frames 1.250 seconds 1600.000 fps");
    }

    #[test]
    fn score_rows_align_one_based_players_with_zero_based_slots_and_names() {
        let mut hud = HudState::default();
        hud.players.insert(
            1,
            PlayerScore {
                team: "CT".to_string(),
                frags: 5,
                deaths: 1,
                attrib: 0,
                ..Default::default()
            },
        );
        let mut names = BTreeMap::new();
        names.insert(0, "Alpha".to_string());
        let (rows, _, _) = build_score_rows(&hud, &names, &BTreeSet::new(), None);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].slot, 0);
        assert_eq!(rows[0].name, "Alpha");
    }

    #[test]
    fn gap_032_quit_prompt_uses_gameui_quit_confirmation_strings_with_ok_cancel() {
        let none = QuitQuestion::texts(None);
        assert_eq!(none[0], "Quit game");
        assert_eq!(none[1], "Do you wish to stop playing now?");
        assert_eq!(
            (none[2].as_str(), none[3].as_str()),
            ("Quit game", "Cancel")
        );
        let mut loc = LocalizationTable::default();
        loc.insert_text(
            "\"lang\"
{
\"Tokens\"
{
\"GameUI_QuitConfirmationTitle\"	\"Spiel beenden\"
\"GameUI_Quit\"	\"Beenden\"
}
}
",
        );
        let some = QuitQuestion::texts(Some(&loc));
        assert_eq!(some[0], "Spiel beenden");
        assert_eq!(some[2], "Beenden");
        assert_eq!(some[3], "Cancel", "missing tokens fall back to English");
    }

    fn hud_with_players(rows: &[(u8, &str, u8, u16)]) -> HudState {
        let mut hud = HudState::default();
        for &(slot1, team, attrib, ping) in rows {
            hud.players.insert(
                slot1,
                PlayerScore {
                    team: team.to_string(),
                    attrib,
                    ping,
                    ..Default::default()
                },
            );
        }
        hud
    }

    #[test]
    fn gap_176_scoreboard_latency_comes_from_svc_pings_and_bots_read_bot() {
        use cs_proto48::messages::SvcMessage;
        let mut hud = HudState::default();
        for (slot1, team) in [(1u8, "CT"), (2, "TERRORIST"), (3, "TERRORIST")] {
            hud.players.insert(
                slot1,
                PlayerScore {
                    team: team.to_string(),
                    ..Default::default()
                },
            );
        }
        // Engine slots are 0-based: slot 0 is HUD player 1.
        hud.handle(&SvcMessage::Pings(vec![(0, 47, 0), (1, 130, 4)]), 1.0);
        let bots: BTreeSet<u8> = [2u8].into_iter().collect();
        let (rows, _, _) = build_score_rows(&hud, &BTreeMap::new(), &bots, Some(0));
        let by_slot = |s: u8| rows.iter().find(|r| r.slot == s).unwrap();
        assert_eq!(by_slot(0).ping, 47);
        assert_eq!(by_slot(0).ping_label(), "47");
        assert_eq!(by_slot(1).ping_label(), "130");
        assert_eq!(by_slot(2).ping, 0);
        assert_eq!(by_slot(2).ping_label(), "BOT");
        // A non-bot without a measured ping shows nothing, like retail.
        let (rows2, _, _) = build_score_rows(&hud, &BTreeMap::new(), &BTreeSet::new(), Some(0));
        assert_eq!(rows2.iter().find(|r| r.slot == 2).unwrap().ping_label(), "");
        assert_eq!(hud.players[&2].loss, 4);
    }

    #[test]
    fn gap_176_bomb_vip_and_kit_labels_follow_the_viewers_team_and_death() {
        // attribs: 2 bomb, 4 vip, 8 defuse kit, 1 dead.
        let flags = |viewer_team: &str, viewer_attrib: u8| {
            let hud = hud_with_players(&[
                (1, viewer_team, viewer_attrib, 0),
                (2, "TERRORIST", 2, 0),
                (3, "CT", 4, 0),
                (4, "CT", 8, 0),
            ]);
            let (rows, _, _) = build_score_rows(&hud, &BTreeMap::new(), &BTreeSet::new(), Some(0));
            let r = |s: u8| rows.iter().find(|r| r.slot == s).unwrap().clone();
            (r(1).bomb, r(2).vip, r(3).defuser)
        };
        // Terrorist viewer sees the bomb but neither VIP nor kits (retail hides CT intel).
        assert_eq!(flags("TERRORIST", 0), (true, false, false));
        // CT viewer: no bomb, sees VIP + kit.
        assert_eq!(flags("CT", 0), (false, true, true));
        // Unassigned viewer sees everything.
        assert_eq!(flags("UNASSIGNED", 0), (true, true, true));
        // A live spectator (team number 3) sees none of it ...
        assert_eq!(flags("SPECTATOR", 0), (false, false, false));
        // ... but a dead viewer sees all, whatever the team.
        assert_eq!(flags("CT", 1), (true, true, true));
        assert_eq!(flags("SPECTATOR", 1), (true, true, true));
        // No local slot (demo/unknown): behaves as unassigned.
        let hud = hud_with_players(&[(2, "TERRORIST", 2, 0)]);
        let (rows, _, _) = build_score_rows(&hud, &BTreeMap::new(), &BTreeSet::new(), None);
        assert!(rows[0].bomb);
    }

    #[test]
    fn score_rows_include_spectators_and_unassigned() {
        let mut hud = HudState::default();
        for (slot1, team) in [
            (1u8, "CT"),
            (2, "TERRORIST"),
            (3, "SPECTATOR"),
            (4, "UNASSIGNED"),
        ] {
            hud.players.insert(
                slot1,
                PlayerScore {
                    team: team.to_string(),
                    frags: i16::from(slot1),
                    deaths: 0,
                    attrib: 0,
                    ..Default::default()
                },
            );
        }
        let names = BTreeMap::new();
        let (rows, _, _) = build_score_rows(&hud, &names, &BTreeSet::new(), None);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().any(|r| r.slot == 2 && r.team == "SPECTATOR"));
        assert!(rows.iter().any(|r| r.slot == 3 && r.team == "UNASSIGNED"));
    }

    #[test]
    fn shell_stufftext_allowlist_blocks_command_injection() {
        let injected = ConsoleCommand {
            name: "spk".into(),
            args: vec!["x; bind w quit; kill".into()],
        };
        assert_eq!(classify_shell_command(&injected), None);

        let evil_path = ConsoleCommand {
            name: "spk".into(),
            args: vec!["../secret".into()],
        };
        assert_eq!(classify_shell_command(&evil_path), None);

        let good_spk = ConsoleCommand {
            name: "spk".into(),
            args: vec!["radio/ctwin.wav".into()],
        };
        assert_eq!(
            classify_shell_command(&good_spk),
            Some(ShellStuffAction::PlaySound("radio/ctwin.wav".into()))
        );

        let client = |name: &str, args: &[&str]| {
            classify_shell_command(&ConsoleCommand {
                name: name.into(),
                args: args.iter().map(|a| (*a).to_owned()).collect(),
            })
        };
        let line = |line: &str| Some(ShellStuffAction::Client(line.to_owned()));
        assert_eq!(client("SLOT3", &[]), line("slot3"));
        assert_eq!(client("slot10", &[]), line("slot10"));
        assert_eq!(client("+attack", &["241; quit"]), line("+attack"));
        assert_eq!(client("impulse", &["100"]), line("impulse 100"));
        assert_eq!(client("+voicerecord", &[]), None);
        assert_eq!(client("quit", &[]), None);
    }

    #[test]
    fn vgui_menu_fallback_renders_and_maps_selection_commands() {
        let m = VguiMenuState {
            menu_id: 2,
            keys: 0b110011,
            time: 0,
            multipart: false,
            name: String::new(),
        };
        let lines = vgui_menu_fallback_lines(&m);
        assert!(lines[0].contains("Team"));
        assert_eq!(vgui_menu_select_command(2, 2), "jointeam 2");
        assert_eq!(vgui_menu_select_command(26, 1), "joinclass 1");
        assert_eq!(vgui_menu_select_command(4, 3), "menuselect 3");
    }

    #[test]
    fn mouse_accel_zoom_sens_and_multiplayer_fps_floor_match_build_10210() {
        // Zoom scale has no 0.5 deadzone and no [0.05, 2.0] clamp.
        let low_zoom = compute_zoom_sens_scale(10.0, 90.0, 0.1);
        assert!((low_zoom - (10.0 / 90.0) * 0.1).abs() < 1e-5);
        let high_zoom = compute_zoom_sens_scale(45.0, 90.0, 5.0);
        assert!((high_zoom - 2.5).abs() < 1e-5);

        // (dx, dy, sensitivity, zoom, mode, scale, max, exponent) -> gain, from the binary.
        let gain = |dx: f32, dy, sens, zoom, mode, scale, max, exponent| {
            let accel = MouseAccel {
                mode,
                scale,
                max,
                exponent,
            };
            scale_mouse_move(dx, dy, sens, zoom, &accel, 0.022, 0.03).0 / dx
        };
        let near = |got: f32, want: f32| assert!((got / want - 1.0).abs() < 1e-5, "{got} {want}");
        near(gain(3.0, 4.0, 3.0, 1.0, 0.0, 0.04, 0.0, 1.0), 3.0);
        near(gain(3.0, 4.0, 3.0, 1.0, 1.0, 0.04, 0.0, 1.0), 3.2);
        near(gain(3.0, 4.0, 3.0, 1.0, 1.0, 0.04, 0.0, 2.0), 4.0);
        near(gain(3.0, 4.0, 3.0, 1.0, 1.0, 0.04, 3.1, 1.0), 3.1);
        // Zoomed (40 of 90, ratio 1.2): once in the base, once more after the cap.
        let zoom = compute_zoom_sens_scale(40.0, 90.0, 1.2);
        near(gain(3.0, 4.0, 3.0, zoom, 0.0, 0.04, 0.0, 1.0), 1.6);
        near(gain(3.0, 4.0, 3.0, zoom, 1.0, 0.04, 0.0, 1.0), 0.96);
        // The cap comes before the second zoom.
        near(gain(10.0, 0.0, 2.0, 0.5, 1.0, 1.0, 5.0, 5.0), 2.5);
        // Every mode but 0 accelerates; only 2 also applies `m_yaw` and `m_pitch`.
        for mode in [-1.0, 3.0, 4.0] {
            near(gain(3.0, 4.0, 3.0, 1.0, mode, 0.04, 0.0, 1.0), 3.2);
        }
        let accel = MouseAccel {
            mode: 2.0,
            scale: 0.5,
            max: 0.0,
            exponent: 2.0,
        };
        let (x, y) = scale_mouse_move(100.0, -50.0, 2.0, 1.0, &accel, 0.022, 0.03);
        near(x, 100.0 * 6252.0 * 0.022);
        near(y, -50.0 * 6252.0 * 0.03);

        // Multiplayer enforces fps_max >= 20.0.
        let active = |fps_max, fps_override, slots| {
            effective_fps_limit(fps_max, fps_override, false, HostState::Active, slots)
        };
        assert_eq!(active(10.0, false, 16), 20.0);
        assert_eq!(active(10.0, false, 1), 10.0);
        assert_eq!(active(150.0, false, 16), 100.0);
        assert_eq!(active(150.0, true, 16), 150.0);
    }

    #[test]
    fn frame_rate_rules_follow_the_retail_order() {
        use HostState::{Active, Connecting, Disconnected};
        // (fps_max, fps_override, gl_vsync, state, slots) -> fps
        for (fps_max, over, vsync, state, slots, want) in [
            (100.0, false, false, Disconnected, 0, 100.0), // the menu uses `fps_max`
            (60.0, false, false, Disconnected, 0, 60.0),
            (100.0, false, false, Connecting, 0, 31.0),
            (100.0, false, true, Connecting, 0, 100.0), // vsync also replaces the 31
            (0.0, false, false, Active, 16, 20.0),
            (0.0, false, false, Active, 1, 0.5),
            (60.0, false, true, Active, 16, 100.0),
            (300.0, true, true, Active, 16, 300.0),
        ] {
            assert_eq!(
                effective_fps_limit(fps_max, over, vsync, state, slots),
                want,
                "fps_max {fps_max} override {over} vsync {vsync} {state:?} slots {slots}"
            );
        }
    }

    #[test]
    fn a_hitch_is_capped_at_a_quarter_second_and_the_menu_is_not_connecting() {
        let mut app = Cs16App::new(LaunchConfig::default());
        assert_eq!(app.host_state(), HostState::Disconnected);
        app.cvars.set("fps_max", "100");
        app.cvars.set("gl_vsync", "0");
        assert_eq!(app.frame_target(), Duration::from_nanos(9_950_249));
        app.cvars.set("host_timescale", "2");
        assert_eq!(app.frame_target(), Duration::from_nanos(19_900_498));
        assert_eq!(frame_seconds(Duration::from_millis(200), 1.0), 0.2);
        // `host_frametime`: scaled first, then capped, and it is what a command's `msec` counts.
        assert_eq!(frame_seconds(Duration::from_millis(20), 2.0), 0.04);
        assert_eq!(frame_seconds(Duration::from_millis(200), 2.0), 0.25);
        assert_eq!(frame_seconds(Duration::from_secs(1), 1.0), 0.25);
    }

    #[test]
    fn hud_feeds_expire_respects_zero_deathnotice() {
        let mut feeds = HudFeeds::default();
        feeds.deaths.push((
            DeathNotice {
                killer: 1,
                victim: 2,
                headshot: false,
                weapon: "ak47".into(),
                ..Default::default()
            },
            1.0,
        ));
        feeds.expire(1.1, 0.0);
        assert!(feeds.deaths.is_empty());
    }

    #[test]
    fn mouse_buttons_map_to_goldsrc_mouse1_through_mouse5() {
        assert_eq!(mouse_button_to_goldsrc(MouseButton::Left), Some("mouse1"));
        assert_eq!(mouse_button_to_goldsrc(MouseButton::Right), Some("mouse2"));
        assert_eq!(mouse_button_to_goldsrc(MouseButton::Middle), Some("mouse3"));
        assert_eq!(mouse_button_to_goldsrc(MouseButton::Back), Some("mouse4"));
        assert_eq!(
            mouse_button_to_goldsrc(MouseButton::Forward),
            Some("mouse5")
        );
        assert_eq!(mouse_button_to_goldsrc(MouseButton::Other(9)), None);
    }

    #[test]
    fn startup_config_chain_execs_recursively_and_parses_buy_scripts() {
        let mut files = std::collections::HashMap::new();
        files.insert("valve.rc".to_string(), b"exec nested.cfg\n".to_vec());
        files.insert(
            "nested.cfg".to_string(),
            b"sensitivity \"4.5\"\nexec userconfig.cfg\n".to_vec(),
        );
        files.insert(
            "userconfig.cfg".to_string(),
            b"cl_crosshair_size \"small\"\n".to_vec(),
        );
        let vfs = Vfs::from_memory(files);
        let mut cvars = CVarRegistry::new_with_defaults();
        exec_startup_config_chain(
            &mut cvars,
            Some(&vfs),
            Path::new("nonexistent_test_cfg.cfg"),
        );
        assert_eq!(cvars.get_str("sensitivity"), "4.5");
        assert_eq!(cvars.get_str("cl_crosshair_size"), "small");

        // Layout-independent physical key mapping covers every retail gameplay bind (QWERTY & ЙЦУКЕН).
        for (code, expected) in [
            (KeyCode::KeyG, "g"),
            (KeyCode::KeyB, "b"),
            (KeyCode::KeyO, "o"),
            (KeyCode::F1, "f1"),
            (KeyCode::F2, "f2"),
            (KeyCode::KeyQ, "q"),
            (KeyCode::KeyE, "e"),
            (KeyCode::KeyR, "r"),
            (KeyCode::KeyT, "t"),
            (KeyCode::KeyF, "f"),
            (KeyCode::KeyN, "n"),
            (KeyCode::KeyM, "m"),
            (KeyCode::KeyH, "h"),
            (KeyCode::KeyZ, "z"),
            (KeyCode::KeyX, "x"),
            (KeyCode::KeyC, "c"),
            (KeyCode::KeyY, "y"),
            (KeyCode::KeyU, "u"),
            (KeyCode::Backquote, "`"),
            (KeyCode::Tab, "tab"),
            (KeyCode::Digit0, "0"),
            (KeyCode::Digit9, "9"),
            (KeyCode::Pause, "pause"),
            (KeyCode::Enter, "enter"),
            (KeyCode::NumpadEnter, "kp_enter"),
            (KeyCode::NumpadMultiply, "kp_mul"),
            (KeyCode::Numpad5, "kp_5"),
            (KeyCode::SuperRight, "win"),
        ] {
            assert_eq!(physical_key_to_goldsrc(code), Some(expected));
        }
    }

    #[test]
    fn raw_mouse_accumulation_samples_same_frame_and_supports_m_filter() {
        let mut app = Cs16App::new(LaunchConfig::default());
        app.cvars.set("sensitivity", "2.0");
        app.cvars.set("m_yaw", "0.022");
        app.cvars.set("m_pitch", "0.022");
        app.cvars.set("m_filter", "0");
        app.camera.yaw_deg = 100.0;
        app.camera.pitch_deg = 0.0;

        // Multiple high-polling-rate USB packets accumulate cleanly into one frame sample.
        app.accumulate_raw_mouse_delta(3.0, -1.0);
        app.accumulate_raw_mouse_delta(7.0, 5.0);
        app.sample_accumulated_mouse_delta();
        let expected_yaw = 100.0 - 10.0 * 2.0 * 0.022;
        let expected_pitch = 4.0 * 2.0 * 0.022;
        assert!((app.camera.yaw_deg - expected_yaw).abs() < 1e-4);
        assert!((app.camera.pitch_deg - expected_pitch).abs() < 1e-4);
        assert_eq!(app.pending_mouse_delta, (0.0, 0.0));

        // `m_filter 1` averages current frame delta with previous frame delta.
        app.cvars.set("m_filter", "1");
        app.prev_mouse_delta = (0.0, 0.0);
        app.camera.yaw_deg = 100.0;
        app.accumulate_raw_mouse_delta(10.0, 0.0);
        app.sample_accumulated_mouse_delta();
        assert!((app.camera.yaw_deg - (100.0 - 5.0 * 2.0 * 0.022)).abs() < 1e-4);
        // Idle frame decays the second half of `m_filter`.
        app.sample_accumulated_mouse_delta();
        assert!((app.camera.yaw_deg - (100.0 - 10.0 * 2.0 * 0.022)).abs() < 1e-4);
    }

    #[test]
    fn m_rawinput_selects_the_cursor_or_the_raw_counts() {
        use crate::win_mouse::tests::{AREA, FakeCursor};

        let mut app = Cs16App::new(LaunchConfig::default());
        assert!(app.cursor_look.is_none(), "tests never touch the real one");
        let os = FakeCursor::default();
        let mut look = CursorLook::new(Box::new(os.clone()));
        look.hold(AREA, true);
        app.cursor_look = Some(look);
        let read_cursor = |app: &mut Cs16App| {
            let (dx, dy) = app.cursor_look.as_mut().unwrap().sample();
            app.accumulate_raw_mouse_delta(f64::from(dx), f64::from(dy));
        };
        app.cvars.set("sensitivity", "2");
        app.cvars.set("m_yaw", "0.022");

        // `m_rawinput 0`: the cursor turns the view, a raw event does not.
        app.cvars.set("m_rawinput", "0");
        app.camera.yaw_deg = 100.0;
        os.push(10, 0);
        app.raw_mouse_motion(500.0, 0.0);
        read_cursor(&mut app);
        app.sample_accumulated_mouse_delta();
        assert!((app.camera.yaw_deg - (100.0 - 10.0 * 2.0 * 0.022)).abs() < 1e-4);

        // `m_rawinput 1`: the raw event does.
        app.cursor_look.as_mut().unwrap().release();
        app.cvars.set("m_rawinput", "1");
        app.camera.yaw_deg = 100.0;
        os.push(500, 0);
        app.raw_mouse_motion(10.0, 0.0);
        read_cursor(&mut app);
        app.sample_accumulated_mouse_delta();
        assert!((app.camera.yaw_deg - (100.0 - 10.0 * 2.0 * 0.022)).abs() < 1e-4);
    }

    /// Click the title bar of the unfocused window and drag it: Windows moves the window with the
    /// cursor and frames run, but `after_events` does not.
    #[test]
    fn dragging_the_window_never_moves_the_cursor() {
        use crate::win_mouse::tests::{AREA, FakeCursor};

        let Some(mut app) = gap_regress_d4_app::try_new_headless_demo_app(320, 240) else {
            return;
        };
        gap_regress_d4_app::spawn_on_team(&mut app, "jointeam 2");
        app.release_cursor();
        app.cvars.set("m_rawinput", "0");
        let os = FakeCursor::default();
        app.cursor_look = Some(CursorLook::new(Box::new(os.clone())));
        let mut area = AREA;
        app.fake_window = Some((false, area));
        let mut now = Instant::now();
        let mut tick = || {
            now += Duration::from_millis(20);
            now
        };
        app.after_events(tick());
        app.render_and_step(None);
        assert!(!app.cursor_look.as_ref().unwrap().is_captured());

        // The click gives the focus; a frame was already due when Windows entered its loop.
        os.0.borrow_mut().pos = (area.left + 300, area.top - 10);
        app.after_events(tick());
        app.fake_window = Some((true, area));
        let yaw = app.camera.yaw_deg;
        for _ in 0..30 {
            let grip = (
                os.0.borrow().pos.0 - area.left,
                os.0.borrow().pos.1 - area.top,
            );
            os.push(1, 0);
            let pos = os.0.borrow().pos;
            (area.left, area.top) = (pos.0 - grip.0, pos.1 - grip.1);
            app.fake_window = Some((true, area));
            app.render_and_step(None);
            assert_eq!(os.0.borrow().pos, pos, "the cursor stays on the title bar");
            assert_eq!(os.0.borrow().clip, None);
        }
        assert_eq!((area.left, area.top), (AREA.left + 30, AREA.top));

        // The button is up: the first normal frame takes the mouse without turning the view.
        app.after_events(tick());
        app.render_and_step(None);
        assert!(app.cursor_look.as_ref().unwrap().is_captured());
        assert_eq!(os.0.borrow().clip, Some(area));
        app.camera.snap_yaw_to_grid();
        assert!((app.camera.yaw_deg - yaw).abs() < 0.006);

        // Moving it again while the mouse is held (Alt+Space, Move) leaves the cursor alone too.
        os.push(400, 0);
        let pos = os.0.borrow().pos;
        app.render_and_step(None);
        assert_eq!(os.0.borrow().pos, pos);
        app.after_events(tick());
        assert_ne!(os.0.borrow().pos, pos);
    }

    /// The title bar held still for five seconds: nothing runs, and afterwards the game and the
    /// connection clock see one frame of at most 0.25 s, so neither a huge command nor an early
    /// timeout follows.
    #[test]
    fn a_long_hold_is_one_capped_frame_afterwards() {
        let held = frame_seconds(Duration::from_secs(5), 1.0);
        assert_eq!(held, 0.25);
        assert_eq!(CmdClock::default().msec(held), 250);
        let Some(mut app) = gap_regress_d4_app::try_new_headless_demo_app(320, 240) else {
            return;
        };
        gap_regress_d4_app::spawn_on_team(&mut app, "jointeam 2");
        app.headless_fixed_dt = None;
        let before = app.session.now();
        app.last_frame = Instant::now();
        app.frame_due = Some(app.last_frame + Duration::from_secs(5));
        app.render_and_step(None);
        let passed = app.session.now() - before;
        assert!(passed > 0.0 && passed <= 0.25 + 1e-9, "{passed}");
    }

    #[test]
    fn strafe_lookstrafe_and_mlook_route_the_mouse_like_retail() {
        // (+strafe, mouse look, lookstrafe) -> (turned, pitched, forward, side) for 10 right and
        // 5 down with sensitivity 1, m_side 0.8, m_forward 1.
        for (strafe, mlook, lookstrafe, turned, pitched, forward, side) in [
            (false, true, "0", true, true, 0.0, 0.0),
            (false, true, "1", false, true, 0.0, 8.0),
            (false, false, "0", true, false, -5.0, 0.0),
            (false, false, "1", true, false, -5.0, 0.0),
            (true, true, "0", false, false, -5.0, 8.0),
            (true, false, "0", false, false, -5.0, 8.0),
        ] {
            let case = format!("strafe {strafe} mlook {mlook} lookstrafe {lookstrafe}");
            let mut app = Cs16App::new(LaunchConfig::default());
            for (name, value) in [
                ("sensitivity", "1"),
                ("m_side", "0.8"),
                ("m_forward", "1"),
                ("m_customaccel", "0"),
                ("lookstrafe", lookstrafe),
            ] {
                app.cvars.set(name, value);
            }
            if strafe {
                app.input_state.apply_action_input("strafe", true);
            }
            if !mlook {
                app.input_state.apply_action_input("mlook", false);
            }
            app.camera.yaw_deg = 90.0;
            app.camera.pitch_deg = 0.0;
            app.apply_processed_mouse_delta(10.0, 5.0);
            assert_eq!(app.camera.yaw_deg != 90.0, turned, "{case}");
            assert_eq!(app.camera.pitch_deg != 0.0, pitched, "{case}");
            assert_eq!(app.mouse_move, Vec3::new(forward, side, 0.0), "{case}");
        }
    }

    #[test]
    fn releasing_a_key_bound_to_mlook_keeps_mouse_look() {
        let mut app = Cs16App::new(LaunchConfig::default());
        app.cvars.bind(";", "+mlook");
        app.handle_bound_key(";", true, None);
        app.handle_bound_key(";", false, None);
        assert!(!app.input_state.mlook_off);
        let typed = app.cvars.execute_script("-mlook");
        app.process_actions(typed, None);
        app.input_state.clear();
        assert!(app.input_state.mlook_off, "survives a menu");
        app.handle_bound_key(";", true, None);
        assert!(!app.input_state.mlook_off);
    }

    #[test]
    fn lookspring_centres_the_view_only_when_mouse_look_ends() {
        let mut app = Cs16App::new(LaunchConfig::default());
        let still = |app: &Cs16App| app.pitch_drift == PitchDrift::default();
        let run = |app: &mut Cs16App, line: &str| {
            let typed = app.cvars.execute_script(line);
            app.process_actions(typed, None);
        };
        run(&mut app, "-mlook");
        assert!(still(&app), "lookspring is off by default");
        run(&mut app, "+mlook; lookspring 1");
        assert!(still(&app));
        run(&mut app, "-mlook");
        let mut started = PitchDrift::default();
        started.start(500.0);
        assert_eq!(app.pitch_drift, started);
        // With mouse look on it is stopped again in the next frame.
        run(&mut app, "+mlook");
        app.drift_pitch(0.01);
        let mut stopped = started;
        stopped.stop();
        assert_eq!(app.pitch_drift, stopped);
    }

    #[test]
    fn a_dead_player_sends_its_last_alive_angles() {
        let mut last = None;
        let (a, b, c) = (Vec3::X, Vec3::Y, Vec3::Z);
        assert_eq!(command_angles(&mut last, 0, a), a, "never alive yet");
        assert_eq!(command_angles(&mut last, 100, a), a);
        assert_eq!(command_angles(&mut last, 0, b), a);
        assert_eq!(command_angles(&mut last, 0, c), a);
        assert_eq!(command_angles(&mut last, 1, c), c, "observers look around");
    }

    #[test]
    fn a_killed_player_cannot_turn_its_body_but_can_look() {
        let Some(mut app) = gap_regress_d4_app::try_new_headless_demo_app(320, 240) else {
            return;
        };
        gap_regress_d4_app::spawn_on_team(&mut app, "jointeam 2");
        app.render_and_step(None);
        app.session.send_stringcmd("kill");
        for _ in 0..20 {
            app.render_and_step(None);
            if app.session.with_hud(|h| h.health) == Some(0) {
                break;
            }
        }
        assert_eq!(app.session.with_hud(|h| h.health), Some(0), "must be dead");
        let alive = app.alive_angles.expect("commands were sent alive");
        let yaw = app.camera.yaw_deg;
        app.accumulate_raw_mouse_delta(300.0, 0.0);
        app.sample_accumulated_mouse_delta();
        app.queue_usercmd(0.01);
        assert_ne!(app.camera.yaw_deg, yaw);
        assert_eq!(app.alive_angles, Some(alive));
    }

    #[test]
    fn embedded_window_icon_decodes_to_64x64_rgba() {
        let (w, h, rgba) = decode_app_icon_rgba().expect("decode icon-64.png");
        assert_eq!((w, h), (64, 64));
        assert_eq!(rgba.len(), 64 * 64 * 4);
        assert_eq!(rgba[3], 0, "top-left corner must be transparent");
        assert!(
            rgba.as_chunks::<4>().0.iter().any(|px| px[3] == 255),
            "window icon must contain opaque foreground pixels"
        );
    }

    #[test]
    fn hidpi_physical_pixel_normalization_locks_1_to_1_across_all_scales() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let mut raw = egui::RawInput::default();
            // Simulate egui_winit dividing PhysicalPosition(640, 360) by OS scale_factor.
            raw.events.push(egui::Event::PointerMoved(egui::Pos2::new(
                640.0 / scale,
                360.0 / scale,
            )));
            raw.events.push(egui::Event::PointerButton {
                pos: egui::Pos2::new(300.0 / scale, 200.0 / scale),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            normalize_raw_input_physical_pixels(&mut raw, 1280, 720, scale);
            assert_eq!(
                raw.screen_rect,
                Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0)
                ))
            );
            assert_eq!(
                raw.viewports[&egui::ViewportId::ROOT].native_pixels_per_point,
                Some(1.0)
            );
            match raw.events[0] {
                egui::Event::PointerMoved(p) => {
                    assert!((p.x - 640.0).abs() < 1e-2 && (p.y - 360.0).abs() < 1e-2);
                }
                _ => panic!("expected PointerMoved"),
            }
            match raw.events[1] {
                egui::Event::PointerButton { pos, .. } => {
                    assert!((pos.x - 300.0).abs() < 1e-2 && (pos.y - 200.0).abs() < 1e-2);
                }
                _ => panic!("expected PointerButton"),
            }
        }
    }

    #[test]
    fn aug_keeps_the_crosshair_zoomed_in_and_sniper_rifles_have_none() {
        // AUG (8) and SG552 (27) zoomed to fov=55 keep normal crosshair & no black sniper scope;
        // AWP (18), Scout (3), SG550 (13), G3SG1 (24) hide regular crosshair.
        assert!(should_draw_dynamic_crosshair(55, 8));
        assert!(should_draw_dynamic_crosshair(55, 27));
        assert!(!should_draw_dynamic_crosshair(40, 18));
        assert!(!should_draw_dynamic_crosshair(90, 18));
        assert!(!should_draw_dynamic_crosshair(40, 3));
    }

    #[test]
    fn vgui_buy_menu_blocks_select_slot_and_maps_all_goldsrc_keys() {
        let mut app = Cs16App::new(LaunchConfig::default());
        app.buy_team_class_ui.open_kind(VguiMenuKind::Buy, true);
        assert!(app.buy_team_class_ui.is_open());
        assert!(app.any_modal_open());
        // Calling select_slot while VGUI Buy menu is open MUST NOT close or clobber it.
        app.select_slot(4);
        assert!(app.buy_team_class_ui.is_open());

        assert_eq!(physical_key_to_goldsrc(KeyCode::KeyO), Some("o"));
        assert_eq!(physical_key_to_goldsrc(KeyCode::KeyF), Some("f"));
        assert_eq!(physical_key_to_goldsrc(KeyCode::KeyK), Some("k"));
        assert_eq!(physical_key_to_goldsrc(KeyCode::KeyH), Some("h"));
        assert_eq!(physical_key_to_goldsrc(KeyCode::F1), Some("f1"));
        assert_eq!(physical_key_to_goldsrc(KeyCode::F2), Some("f2"));
        assert_eq!(physical_key_to_goldsrc(KeyCode::ArrowUp), Some("uparrow"));
    }

    #[test]
    fn the_player_runs_and_shoots_on_while_a_menu_opens() {
        let _gpu = cs_client::render::headless_gpu_test_lock();
        let Some(mut app) = gap_regress_d4_app::try_new_headless_demo_app(1280, 800) else {
            return;
        };
        gap_regress_d4_app::spawn_on_team(&mut app, "jointeam 2");
        let speed = |app: &mut Cs16App| {
            app.render_and_step(None);
            app.render_and_step(None);
            app.last_move.x
        };
        let key = |app: &mut Cs16App, code, pressed| {
            app.handle_key(code, pressed, false, None);
        };
        assert_eq!(speed(&mut app), 0.0);
        type Toggle = fn(&mut Cs16App, bool);
        let menus: [Toggle; 4] = [
            |app, open| app.menu_ui.visible = open,
            |app, open| app.console_ui.open = open,
            |app, open| app.chat_ui.open = open,
            |app, open| match open {
                true => app.buy_team_class_ui.open_kind(VguiMenuKind::Buy, true),
                false => app.buy_team_class_ui.close(),
            },
        ];
        for (i, menu) in menus.into_iter().enumerate() {
            key(&mut app, KeyCode::KeyW, true);
            let run = speed(&mut app);
            assert!(run > 0.0, "{i}");
            menu(&mut app, true);
            app.sync_cursor_capture();
            assert!(!app.wants_mouse_capture());
            assert_eq!(speed(&mut app), run, "{i}");
            key(&mut app, KeyCode::KeyW, false);
            assert_eq!(speed(&mut app), 0.0, "{i}");
            // A press in the menu is not for the game. The keyboard repeats it after the menu.
            key(&mut app, KeyCode::KeyW, true);
            assert_eq!(speed(&mut app), 0.0, "{i}");
            menu(&mut app, false);
            app.sync_cursor_capture();
            assert_eq!(speed(&mut app), 0.0, "{i}");
            app.handle_key(KeyCode::KeyW, true, true, None);
            assert_eq!(speed(&mut app), run, "{i}");
            key(&mut app, KeyCode::KeyW, false);
            assert_eq!(speed(&mut app), 0.0, "{i}");
        }
        let fires = |app: &Cs16App| app.input_state.active_actions.contains("attack");
        assert!(app.handle_mouse_button(MouseButton::Left, true, None));
        assert!(fires(&app));
        app.console_ui.open = true;
        assert!(!app.handle_mouse_button(MouseButton::Left, false, None));
        app.console_ui.open = false;
        assert!(fires(&app));
        app.handle_mouse_button(MouseButton::Left, true, None);
        app.handle_mouse_button(MouseButton::Left, false, None);
        assert!(!fires(&app));
        // Another window comes to the front: the keys go up, the gun fires on until the return.
        key(&mut app, KeyCode::KeyW, true);
        app.handle_mouse_button(MouseButton::Left, true, None);
        app.focus_changed(false, None);
        assert_eq!(speed(&mut app), 0.0);
        assert!(fires(&app));
        app.focus_changed(true, None);
        assert!(!fires(&app));
        // The scoreboard goes with its key, too.
        let scores = |app: &Cs16App| app.input_state.active_actions.contains("showscores");
        key(&mut app, KeyCode::Tab, true);
        assert!(scores(&app));
        app.chat_ui.open = true;
        key(&mut app, KeyCode::Tab, false);
        assert!(!scores(&app));
    }

    /// Seen in the original (hw.dll 0x1022b7a0, 0x101bc360, GameUI.dll 0x10029820).
    #[test]
    fn escape_closes_the_menu_with_its_windows_only_over_a_game() {
        let press = |app: &mut Cs16App, code| {
            assert!(app.handle_key(code, true, false, None));
            app.handle_key(code, false, false, None);
        };
        let mut idle = Cs16App::new(LaunchConfig::default());
        idle.menu_ui.visible = true;
        idle.player_list_ui.open = true;
        press(&mut idle, KeyCode::Backquote);
        assert!(idle.console_ui.open);
        press(&mut idle, KeyCode::Escape);
        assert!(!idle.console_ui.open && idle.player_list_ui.open);
        // The console comes back with the same key press, until its own key has closed it.
        press(&mut idle, KeyCode::Escape);
        assert!(!idle.player_list_ui.open && idle.menu_ui.visible);
        assert!(idle.console_ui.open);
        press(&mut idle, KeyCode::Backquote);
        press(&mut idle, KeyCode::Escape);
        assert!(!idle.console_ui.open);

        let _gpu = cs_client::render::headless_gpu_test_lock();
        let Some(mut app) = gap_regress_d4_app::try_new_headless_demo_app(1280, 800) else {
            return;
        };
        gap_regress_d4_app::spawn_on_team(&mut app, "jointeam 2");
        assert!(!app.any_modal_open());
        let windows: [fn(&mut Cs16App); 5] = [
            |app| app.options_ui.open = true,
            |app| app.player_list_ui.open = true,
            |app| app.quit_ui.open = true,
            |app| app.menu_ui.new_game_open = true,
            |app| app.menu_ui.find_servers_open = true,
        ];
        let open_windows = |app: &Cs16App| {
            let shown = |window: &MenuWindow| app.menu_window_shown(*window);
            MenuWindow::ALL.into_iter().filter(shown).count()
        };
        for open in windows {
            press(&mut app, KeyCode::Escape);
            assert!(app.menu_ui.visible);
            open(&mut app);
            press(&mut app, KeyCode::Escape);
            assert!(!app.any_modal_open(), "back in the game");
            press(&mut app, KeyCode::Escape);
            assert_eq!(open_windows(&app), 0);
            press(&mut app, KeyCode::Escape);
        }

        // Behind the console the options are only hidden. The game does not get what is not applied.
        let name = app.cvars.get_str("name").to_string();
        press(&mut app, KeyCode::Escape);
        app.options_ui.open = true;
        app.render_and_step(None);
        app.options_ui.draft_mut().unwrap().set("name", "other");
        press(&mut app, KeyCode::Backquote);
        app.render_and_step(None);
        press(&mut app, KeyCode::Escape);
        assert!(!app.any_modal_open());
        app.render_and_step(None);
        press(&mut app, KeyCode::Escape);
        assert_eq!(open_windows(&app), 1);
        app.render_and_step(None);
        let shown = app.options_ui.draft_mut().unwrap().get_str("name");
        assert_eq!((shown, app.cvars.get_str("name")), ("other", name.as_str()));
        press(&mut app, KeyCode::Escape);
        assert!(!app.options_ui.open && !app.any_modal_open());
        assert_eq!(app.cvars.get_str("name"), name);

        for close in [KeyCode::Escape, KeyCode::Backquote] {
            press(&mut app, KeyCode::Backquote);
            assert!(app.console_ui.open && app.menu_ui.visible);
            press(&mut app, close);
            assert!(!app.any_modal_open());
        }
        // The command closes the console alone.
        let _ = app.process_actions(vec![EngineAction::ToggleConsole], None);
        assert!(app.console_ui.open && app.menu_ui.visible);
        let _ = app.process_actions(vec![EngineAction::ToggleConsole], None);
        assert!(!app.console_ui.open && app.menu_ui.visible);
    }

    #[test]
    fn the_buy_grid_opens_from_the_server_and_escape_does_not_open_the_game_menu() {
        let _gpu = cs_client::render::headless_gpu_test_lock();
        let Some(mut app) = gap_regress_d4_app::try_new_headless_demo_app(1280, 800) else {
            return;
        };
        gap_regress_d4_app::spawn_on_team(&mut app, "jointeam 2");
        let open = |app: &mut Cs16App, key: &str| {
            assert!(app.handle_bound_key(key, true, None));
            for _ in 0..20 {
                app.render_and_step(None);
                if app.buy_team_class_ui.is_open() {
                    break;
                }
            }
            assert!(app.buy_team_class_ui.is_buy_menu());
        };
        let toggle = |app: &mut Cs16App| {
            let _ = app.process_actions(vec![EngineAction::ToggleMenu], None);
            assert!(!app.buy_team_class_ui.is_open());
            app.render_and_step(None);
            assert!(!app.buy_team_class_ui.is_open());
            std::mem::take(&mut app.menu_ui.visible)
        };
        // The original: the key press goes on to the game menu, and no buying key works.
        open(&mut app, "b");
        assert!(!app.buy_grid_on_top());
        assert!(toggle(&mut app));

        app.cvars.set("cl_buymenu_style", "1");
        open(&mut app, "b");
        assert!(app.buy_grid_on_top());
        assert!(!toggle(&mut app));

        open(&mut app, "b");
        // The server sells and the menu stays.
        let money = |app: &Cs16App| app.session.with_hud(|h| h.money).unwrap();
        let before = money(&app);
        app.session.send_stringcmd("flash");
        for _ in 0..20 {
            app.render_and_step(None);
        }
        assert_eq!(before - money(&app), 200);
        assert!(app.buy_grid_on_top());
        app.console_ui.open = true;
        assert!(!app.buy_grid_on_top());
        app.console_ui.open = false;
        assert!(app.buy_grid_takes_key("b", true, None), "a held key");
        assert!(!app.buy_grid_takes_key("w", false, None));
        assert!(app.buy_team_class_ui.is_open());
        app.cvars.execute_script("bind F3 buyequip");
        assert!(app.buy_grid_takes_key("f3", false, None));
        for _ in 0..20 {
            app.render_and_step(None);
        }
        let page = app.buy_team_class_ui.active_res.clone().unwrap_or_default();
        assert!(page.contains("BuyEquipment"), "{page}");
        assert!(app.buy_grid_takes_key("b", false, None));
        app.render_and_step(None);
        assert!(!app.buy_team_class_ui.is_open());
        assert!(app.wants_mouse_capture());
    }

    #[test]
    fn gap_029_console_rcon_sends_the_command_with_the_password_to_the_server() {
        use std::net::UdpSocket;
        use std::time::{Duration, Instant};

        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let server_addr = server.local_addr().unwrap();

        let mut app = Cs16App::new(LaunchConfig::default());
        app.cvars.set("rcon_password", "hunter2");
        app.cvars.set("rcon_address", server_addr.to_string());

        // The console turns `rcon status` into RconCommand, which the shell dispatches.
        let actions = app.cvars.execute_script("rcon hostname \"My Server\"");
        let [cs_cvar::EngineAction::RconCommand(cmd)] = actions.as_slice() else {
            panic!("expected one RconCommand, got {actions:?}");
        };
        app.issue_rcon_command(std::slice::from_ref(cmd));

        // 1) `challenge rcon` goes out; answer it like a server.
        let mut buf = [0u8; 2048];
        let (n, from) = server.recv_from(&mut buf).expect("challenge request");
        assert!(
            buf[..n].ends_with(
                b"challenge rcon
 "
            ) || buf[..n].windows(14).any(|w| w == b"challenge rcon")
        );
        server
            .send_to(&cs_proto48::handshake::encode_s2c_challenge_rcon(777), from)
            .unwrap();
        // 2) the client answers with `rcon <challenge> "<password>" <command>`.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut got = None;
        while Instant::now() < deadline {
            app.poll_rcon();
            if let Ok((n, _)) = server.recv_from(&mut buf) {
                got = Some(String::from_utf8_lossy(&buf[..n]).to_string());
                break;
            }
        }
        let got = got.expect("authenticated rcon packet");
        // `Cmd_Args` verbatim: the quotes around "My Server" are still there.
        assert!(
            got.contains("rcon 777 \"hunter2\" hostname \"My Server\""),
            "{got:?}"
        );
        // The password never reaches the console log.
        assert!(
            !app.cvars
                .log_lines()
                .iter()
                .any(|l| l.text.contains("hunter2")),
            "password echoed locally"
        );
    }

    #[test]
    fn gap_029_rcon_without_password_or_target_prints_the_retail_messages() {
        let mut app = Cs16App::new(LaunchConfig::default());
        app.issue_rcon_command(&["status".to_string()]);
        let lines: Vec<String> = app
            .cvars
            .log_lines()
            .iter()
            .map(|l| l.text.clone())
            .collect();
        assert!(
            lines.iter().any(|l| l == "issuing an rcon command."),
            "{lines:?}"
        );
        app.cvars.set("rcon_password", "pw");
        app.issue_rcon_command(&["status".to_string()]);
        let lines: Vec<String> = app
            .cvars
            .log_lines()
            .iter()
            .map(|l| l.text.clone())
            .collect();
        assert!(
            lines.iter().any(|l| l == "to issue rcon commands"),
            "{lines:?}"
        );
        app.issue_rcon_command(&[]);
        assert!(
            app.cvars
                .log_lines()
                .iter()
                .any(|l| l.text == "Rcon:  Empty rcon string")
        );
    }

    #[test]
    fn gap_302_end_session_unmounts_mod_assets_before_next_session() {
        use cs_mod_api::{
            ClientModEntry, CsModArchive, MOD_CHUNK_MAX_DATA, ModChunkPacket, USERMSG_MOD_CHUNK,
            sha256_hex,
        };

        fn build_csmod_archive(mod_id: &str, hud_bytes: &[u8], extra_path: &str) -> Vec<u8> {
            let manifest = format!(
                "id = \"{mod_id}\"\nname = \"{mod_id}\"\nversion = \"1.0.0\"\napi_version = {}\nside = \"client\"\npermissions = []\nassets = [\"sprites/hud.txt\", \"{extra_path}\"]\n",
                cs_mod_api::ABI_VERSION
            );
            let mut files = BTreeMap::new();
            files.insert("mod.toml".to_string(), manifest.into_bytes());
            files.insert("assets/sprites/hud.txt".to_string(), hud_bytes.to_vec());
            files.insert(format!("assets/{extra_path}"), b"mod-only-overlay".to_vec());
            CsModArchive::write_zip(files.iter().map(|(k, v)| (k.as_str(), v.as_slice())))
                .expect("build test .csmod archive")
        }

        fn install_csmod(app: &mut Cs16App, mod_index: u8, mod_id: &str, archive: &[u8]) {
            let manifest_pkt = ModManifestPacket {
                mod_index,
                total_mods: 1,
                entry: ClientModEntry {
                    id: mod_id.to_string(),
                    version: "1.0.0".to_string(),
                    sha256_hex: sha256_hex(archive),
                    byte_len: archive.len() as u32,
                    permissions_mask: 0,
                },
            };
            let manifest_bytes = manifest_pkt.encode().expect("encode ModManifestPacket");
            app.ingest_mod_usermsg(USERMSG_MOD_MANIFEST, &manifest_bytes);
            assert!(app.mod_transfer.approve(mod_id), "approve {mod_id}");
            for (chunk_idx, chunk) in archive.chunks(MOD_CHUNK_MAX_DATA).enumerate() {
                let pkt = ModChunkPacket {
                    mod_index,
                    offset: (chunk_idx * MOD_CHUNK_MAX_DATA) as u32,
                    data: chunk.to_vec(),
                };
                let chunk_bytes = pkt.encode().expect("encode ModChunkPacket");
                app.ingest_mod_usermsg(USERMSG_MOD_CHUNK, &chunk_bytes);
            }
            let errs = app.mod_transfer.take_errors();
            assert!(errs.is_empty(), "unexpected transfer errors: {errs:?}");
        }

        let mut app = Cs16App::new(LaunchConfig::default());
        let base_vfs = build_instant_demo_pack().to_vfs();
        let retail_hud = base_vfs
            .read_bytes("sprites/hud.txt")
            .expect("demo pack must contain base sprites/hud.txt");
        app.vfs = Some(base_vfs);
        app.cvars.set("bot_quota", "0");

        // Session A mounts a downloaded `.csmod` overriding `sprites/hud.txt`.
        app.start_local_map(DEMO_MAP_NAME);
        assert!(app.session.is_active(), "session A must be active");
        let archive_a = build_csmod_archive("server_a_hud", b"SERVER_A_HUD", "sprites/srv_a.txt");
        install_csmod(&mut app, 0, "server_a_hud", &archive_a);
        assert_eq!(
            app.vfs
                .as_ref()
                .unwrap()
                .read_bytes("sprites/hud.txt")
                .unwrap(),
            b"SERVER_A_HUD"
        );
        assert!(app.vfs.as_ref().unwrap().exists("sprites/srv_a.txt"));

        // Explicit `end_session()` must unmount Server A's overlay and restore retail files.
        app.end_session();
        assert!(!app.session.is_active());
        assert_eq!(
            app.vfs
                .as_ref()
                .unwrap()
                .read_bytes("sprites/hud.txt")
                .unwrap(),
            retail_hud,
            "end_session must restore retail sprites/hud.txt"
        );
        assert!(
            !app.vfs.as_ref().unwrap().exists("sprites/srv_a.txt"),
            "end_session must remove Server A mod-only assets"
        );

        // Direct transition from a modded session into offline New Game (`start_local_map`) must
        // also unmount previous session overlays before cloning VFS into the new LocalGame.
        app.start_local_map(DEMO_MAP_NAME);
        let archive_b = build_csmod_archive("server_b_hud", b"SERVER_B_HUD", "sprites/srv_b.txt");
        install_csmod(&mut app, 0, "server_b_hud", &archive_b);
        assert_eq!(
            app.vfs
                .as_ref()
                .unwrap()
                .read_bytes("sprites/hud.txt")
                .unwrap(),
            b"SERVER_B_HUD"
        );
        app.start_local_map(DEMO_MAP_NAME);
        assert_eq!(
            app.vfs
                .as_ref()
                .unwrap()
                .read_bytes("sprites/hud.txt")
                .unwrap(),
            retail_hud,
            "starting next local game must unmount prior session mod overlays"
        );
        assert!(!app.vfs.as_ref().unwrap().exists("sprites/srv_b.txt"));
        app.end_session();
    }

    #[test]
    fn a_changed_spec_scoreboard_toggles_the_scoreboard() {
        let mut app = Cs16App::new(LaunchConfig::default());
        app.vfs = Some(build_instant_demo_pack().to_vfs());
        app.cvars.set("bot_quota", "0");
        app.start_local_map(DEMO_MAP_NAME);
        for _ in 0..200 {
            if app.is_in_game() {
                break;
            }
            app.session.advance(0.05);
        }
        assert!(app.is_in_game());
        app.check_spec_scoreboard();
        assert!(
            !app.scoreboard_toggled,
            "`spec_scoreboard 0` changes nothing"
        );
        for (value, shown) in [("1", true), ("1", true), ("0", false), ("2", true)] {
            app.cvars.set("spec_scoreboard", value);
            app.check_spec_scoreboard();
            assert_eq!(app.scoreboard_toggled, shown, "{value}");
        }
        app.end_session();
    }

    /// What a typed line makes the console say.
    fn typed(app: &mut Cs16App, line: &str) -> Vec<String> {
        let from = app.cvars.log_count();
        let actions = app.cvars.execute_script(line);
        app.process_actions(actions, None);
        app.cvars
            .log_since(from)
            .map(|l| l.text.trim_end().to_string())
            .filter(|l| !l.starts_with(']'))
            .collect()
    }

    #[test]
    fn a_cvar_the_original_puts_back_is_put_back_on_the_next_frame() {
        let mut app = Cs16App::new(LaunchConfig::default());
        app.cvars.set("r_drawviewmodel", "0");
        let lines = app.cvar_watch.check(1.0, false, &app.cvars);
        app.put_back.extend(lines);
        app.render_and_step(None);
        assert_eq!(app.cvars.get_str("r_drawviewmodel"), "1");
        assert!(app.put_back.is_empty());
    }

    #[test]
    fn a_server_command_without_a_server_is_answered_by_the_client() {
        let mut app = Cs16App::new(LaunchConfig::default());
        for (line, answer) in [
            ("users", "Can't 'users', not running a server"),
            ("changelevel de_dust", "Only the server may changelevel"),
            (
                "setmaster",
                "Usage:\nSetmaster unavailable, start a server first.",
            ),
            ("removeid 1", "removeid: couldn't find 1"),
            (
                "viewdemo nothere",
                "Playing demo from nothere.dem.\nCoudn't open demo file nothere.dem.\n\
                 Viewdemo: couldn't load demo nothere.dem.",
            ),
            ("demos", "No demos listed with startdemos"),
            ("connect", "usage: connect <server>"),
            ("stopdemo", ""),
            ("stop", "Not recording a demo."),
            ("dlfile", ""),
            ("restart", ""),
            ("disconnect", ""),
        ] {
            assert_eq!(typed(&mut app, line).join("\n"), answer, "{line}");
        }
    }

    #[test]
    fn the_spray_of_the_options_is_kept_next_to_the_config_and_goes_to_servers() {
        use cs_assets::spray::{spray_wad, test_logo};
        use egui::Key::{ArrowDown, Enter, Tab};

        let dir = std::env::temp_dir().join(format!("cs16-spray-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = Cs16App::new(LaunchConfig::default());
        app.config_path = dir.join("config.cfg");
        app.cvars = CVarRegistry::new_with_defaults();
        let files = || {
            [("lambda", 64), ("splatt", 32)]
                .map(|(name, side)| (format!("logos/{name}.bmp"), test_logo(side)))
                .into_iter()
                .chain([("tempdecal.wad".to_string(), b"of the game".to_vec())])
        };
        let vfs = Vfs::from_memory(files());
        app.options_ui.load_resources(&vfs);
        app.vfs = Some(vfs);
        let ctx = egui::Context::default();
        let choose = |app: &mut Cs16App| {
            app.options_ui.open = true;
            // The second picture and, one box further, the second colour.
            let keys = [Tab, Enter, ArrowDown, Enter, Tab, Enter, ArrowDown, Enter];
            for key in [None].into_iter().chain(keys.map(Some)).chain([None]) {
                let event = |key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                let input = egui::RawInput {
                    events: key.into_iter().map(event).collect(),
                    ..egui::RawInput::default()
                };
                let look = OptionsRenderCtx {
                    vfs: app.vfs.as_ref(),
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let (rt, cvars) = (&mut app.vgui_rt, &mut app.cvars);
                    app.options_ui.show(ui.ctx(), rt, cvars, &look);
                });
                out.textures_delta.clear();
            }
            app.store_own_spray();
        };
        let path = dir.join("tempdecal.wad");

        choose(&mut app);
        assert!(!path.exists(), "nothing counts before OK or Apply");
        app.options_ui.cancel_and_close(&mut app.cvars);
        app.store_own_spray();
        assert!(!path.exists(), "Cancel");
        assert_eq!(app.cvars.get_str("cl_logofile"), "lambda");

        choose(&mut app);
        app.options_ui.apply_changes(&mut app.cvars);
        app.store_own_spray();
        assert_eq!(app.cvars.get_str("cl_logofile"), "splatt");
        assert_eq!(app.cvars.get_str("cl_logocolor"), "#Valve_Yellow");
        let wad = std::fs::read(&path).unwrap();
        assert_eq!(wad, spray_wad(&test_logo(32), [225, 180, 24]).unwrap());

        // The next start reads it before the file of the game, and a server gets it.
        let mut vfs = Vfs::from_memory(files());
        own_spray::mount(&mut vfs, std::fs::read(app.own_spray_path()).unwrap());
        for vfs in [app.vfs.take().unwrap(), vfs] {
            assert_eq!(vfs.read_bytes("tempdecal.wad").unwrap(), wad);
            let mut game = cs_local::LocalGame::start_with_map(
                cs_engine::ServerMap::stub("spray"),
                Some(vfs),
                &cs_local::LocalOptions::repeatable(),
            )
            .expect("start");
            game.run_frames(200);
            let sprays = game.server().customization_store();
            let sent: Vec<_> = sprays.active_customizations().map(|c| c.md5).collect();
            let md5 = cs_proto48::crypto::md5_digest(&wad);
            assert_eq!(sent, [Some(md5)]);
            assert_eq!(sprays.get_spray(&md5), Some(&wad[..]));
        }

        // Another OK leaves the file alone.
        std::fs::remove_file(&path).unwrap();
        app.options_ui.apply_changes(&mut app.cvars);
        app.store_own_spray();
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn condump_takes_the_first_free_number() {
        let dir = std::env::temp_dir().join(format!("cs16-condump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("condump000.txt"), "old").unwrap();
        let mut app = Cs16App::new(LaunchConfig::default());
        app.config_path = dir.join("config.cfg");
        typed(&mut app, "echo first");
        assert_eq!(
            typed(&mut app, "condump ../elsewhere.txt"),
            ["console dumped to condump001.txt"]
        );
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(read("condump000.txt"), "old");
        assert!(read("condump001.txt").contains("first\r\n"));
        assert!(!dir.join("../elsewhere.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_engine_commands_print_what_the_original_prints() {
        let mut app = Cs16App::new(LaunchConfig::default());
        assert_eq!(
            typed(&mut app, "commentator"),
            ["HLTV commentator mode disabled."]
        );
        assert!(typed(&mut app, "commentator 1").is_empty());
        assert_eq!(
            typed(&mut app, "commentator"),
            ["HLTV commentator mode enabled."]
        );
        app.camera.position = Vec3::new(1.0, -2.25, 64.0);
        app.camera.pitch_deg = 5.0;
        app.camera.yaw_deg = 90.0;
        assert_eq!(
            typed(&mut app, "spec_pos"),
            ["spec_pos 1.0 -2.2 64.0 5.0 90.0"]
        );
        assert_eq!(
            typed(&mut app, "list"),
            ["No local servers in list.", "Try 'slist' to search again."]
        );
        assert_eq!(
            typed(&mut app, "cl_messages"),
            [
                "-------- Message Load ---------",
                "User messages:  0:0.00K",
                "------ End:  0 Total----",
            ]
        );
        assert_eq!(
            typed(&mut app, "appenddemo a"),
            [
                "You must be in an active map spawned on a machine that allows creation of files \
              in cstrike"
            ]
        );
        assert_eq!(
            typed(&mut app, "listdemo ../a"),
            ["Demo contents for ../a.dem.", "ERROR: couldn't open."]
        );
    }

    #[test]
    fn a_server_that_answers_slist_is_listed_and_connect_takes_its_number() {
        let mut app = Cs16App::new(LaunchConfig::default());
        let ours = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        ours.set_nonblocking(true).unwrap();
        let theirs = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let answer = cs_proto48::query::encode_s2a_info_src(
            &cs_proto48::query::cs16_server_query_info("home", "de_dust2", 3, 16, 1),
        );
        theirs.send_to(&answer, ours.local_addr().unwrap()).unwrap();
        let now = Instant::now();
        app.local_servers.search_on(ours, now);
        // Loopback delivery takes a moment.
        std::thread::sleep(std::time::Duration::from_millis(50));
        app.poll_local_servers(now);
        let listed = typed(&mut app, "list");
        assert_eq!(listed[1], "1 Name: home");
        assert_eq!(
            app.local_servers.address("1"),
            Some(theirs.local_addr().unwrap().to_string().as_str())
        );
    }

    #[test]
    fn status_without_a_server_says_it_is_not_connected() {
        let mut app = Cs16App::new(LaunchConfig::default());
        assert_eq!(
            typed(&mut app, "status"),
            ["Can't \"status\", not connected"]
        );
        assert_eq!(typed(&mut app, "ping"), ["Can't \"ping\", not connected"]);
    }

    #[test]
    fn condebug_adds_to_the_console_file_until_it_is_typed_again() {
        let path = std::env::temp_dir().join(format!("cs16-condebug-{}.log", std::process::id()));
        std::fs::write(&path, "before\n").unwrap();
        let mut app = Cs16App::new(LaunchConfig::default());
        app.cvars.info("not in the file");
        app.toggle_console_file(&path);
        app.cvars.info("in the file");
        app.toggle_console_file(&path);
        app.cvars.info("after it");
        let text = std::fs::read_to_string(&path).unwrap().replace('\r', "");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            text,
            "before\ncondebug enabled\nin the file\ncondebug disabled\n"
        );
    }

    #[test]
    fn without_a_game_folder_the_setup_screen_asks_for_it() {
        let empty = std::env::temp_dir().join(format!("cs-client-no-game-{}", std::process::id()));
        std::fs::create_dir_all(&empty).expect("create empty game dir");
        let app = Cs16App::new(LaunchConfig {
            gamedir: Some(empty.clone()),
            ..LaunchConfig::default()
        });
        let _ = std::fs::remove_dir_all(&empty);
        assert!(
            app.vfs.is_none(),
            "nothing may be mounted in place of the game"
        );
        assert!(app.available_maps.is_empty());
        assert!(!app.session.is_active());
        assert!(app.launch.startup_map.is_none());
        assert_eq!(app.setup_gamedir_input, empty.display().to_string());
        let err = app.setup_error.as_deref().expect("setup screen error");
        assert!(err.contains("lacks cstrike/valve folders"), "{err}");
    }

    #[test]
    fn legacy_r_refdll_gl_migrates_to_auto_unless_v1_config() {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("r_refdll", "gl");
        migrate_legacy_r_refdll(&mut cvars, false);
        assert_eq!(
            cvars.get_str("r_refdll"),
            "auto",
            "legacy pre-v1.0/GoldSrc r_refdll \"gl\" must migrate to \"auto\""
        );

        cvars.set("r_refdll", "gl");
        migrate_legacy_r_refdll(&mut cvars, true);
        assert_eq!(
            cvars.get_str("r_refdll"),
            "gl",
            "explicit v1.0+ r_refdll \"gl\" saved alongside r_fsr must be preserved"
        );

        cvars.set("r_refdll", "vulkan");
        migrate_legacy_r_refdll(&mut cvars, false);
        assert_eq!(cvars.get_str("r_refdll"), "vulkan");
    }
}

#[cfg(test)]
#[path = "gap_regress_c6_app.rs"]
mod gap_regress_c6_app;

#[cfg(test)]
#[path = "gap_regress_d4_app.rs"]
mod gap_regress_d4_app;

#[cfg(test)]
#[path = "gap_regress_d6_app.rs"]
mod gap_regress_d6_app;

#[cfg(test)]
#[path = "noise_rings_app.rs"]
mod noise_rings_app;
