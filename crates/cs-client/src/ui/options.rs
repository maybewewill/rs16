//! The options of the menu (`COptionsDialog` of GameUI.dll) with the windows behind their buttons.
//! The window works and looks like that of the original, but what stands on its pages is what this
//! client can do.
//!
//! The controls of a dialog write into a [`Draft`]; the game gets it with OK and Apply.

mod advanced;
mod content_lock;
mod keyboard;
mod own_pages;
mod pages;

use std::cell::RefCell;

use cs_assets::scheme::LocalizationTable;
use cs_assets::spray::spray_wad;
use cs_assets::vgui_res::TextAlignment;
use cs_assets::vgui_scripts::SettingsScript;
use cs_cvar::CVarRegistry;
use cs_vfs::Vfs;
use egui::{Color32, Pos2, Rect, Sense, TextureHandle, Vec2};

pub(super) use own_pages::Canvas;
pub(super) use pages::canvas;

use crate::ui::SizedArea;
use crate::ui::bot_page::{self, BotPage, COLUMN_WIDTH, Column};
use crate::ui::draft::Draft;
use crate::ui::screens::menu_windows::{MenuWindow, has_keys};
pub use crate::ui::script_list::{render_scr_options, render_scr_options_tracker};
use crate::ui::vgui_theme::VguiPalette;
use crate::ui::vgui2::{
    PROPERTY_BUTTONS, PropertyPlaces, TAB_WIDTH, TrackerCtx, TrackerForm, VguiRuntime, WindowFocus,
    draw_property_sheet, draw_tracker_button_rect, draw_tracker_window, localized, moved_window,
    property_tabs_width,
};

/// Render context for [`OptionsUi`].
pub struct OptionsRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub palette: VguiPalette,
    pub steam_icon: Option<&'a TextureHandle>,
}

/// One row from Valve/CS 1.6 `gfx/shell/kb_act.lst`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbActEntry {
    pub command: String,
    pub label: String,
    pub is_header: bool,
}

const VOLUME_SLIDER_MIN: f32 = 0.0;
const VOLUME_SLIDER_MAX: f32 = 2.0;
const GAMMA_SLIDER_MIN: f32 = 1.0;
const GAMMA_SLIDER_MAX: f32 = 3.0;
const LOW_LATENCY_CVAR: &str = "gl_lowlatency";

/// Video settings emitted on **Apply** / **OK** so the native window shell can resize, toggle
/// borderless fullscreen, and recreate the `wgpu` surface/backend live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoApplyRequest {
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub backend: String,
}

/// The dialogs behind the buttons of the pages write at their own OK (GameUI.dll 0x1002ff50,
/// 0x1001dae0).
const VIOLENCE_CVARS: [&str; 4] = [
    "violence_hblood",
    "violence_ablood",
    "violence_hgibs",
    "violence_agibs",
];

const VIDEO_BACKENDS: &[(&str, &str)] = &[
    ("auto", "Automatic"),
    ("vulkan", "Vulkan"),
    ("dx12", "Direct3D 12"),
    ("metal", "Metal"),
    ("gl", "OpenGL"),
];

/// The two lists of screen sizes of the original's page Video.
const ASPECT_NAMES: [(&str, &str); 2] = [
    ("#GameUI_AspectNormal", "Normal"),
    ("#GameUI_AspectWide", "Widescreen"),
];

const TEXTURE_STYLES: &[(&str, &str, &str)] = &[
    ("GL_LINEAR_MIPMAP_LINEAR", "0", "Trilinear, smooth"),
    ("GL_LINEAR", "0", "Bilinear"),
    ("GL_NEAREST", "1", "None, hard pixels"),
];

const ASPECT_MODES: &[(&str, &str)] = &[
    ("widescreen", "Fills the window"),
    ("4:3_stretch", "4:3, stretched"),
    ("4:3_bars", "4:3 with black bars"),
    ("16:10", "16:10, stretched"),
];

/// `(r_fsr, r_fsr_quality, display_label)` entries for Upscaling.
const FSR_UPSCALING_PRESETS: &[(i32, i32, &str)] = &[
    (0, 0, "Native (1.0x)"),
    (1, 0, "FSR 1.0 - Ultra Quality (0.77x)"),
    (1, 1, "FSR 1.0 - Quality (0.67x)"),
    (1, 2, "FSR 1.0 - Balanced (0.59x)"),
    (1, 3, "FSR 1.0 - Performance (0.50x)"),
];

/// `(r_rtx, r_rtx_quality, r_rtx_shadows, r_rtx_reflections, r_rtx_gi, display_label)` entries for
/// Ray tracing. The quality counts only for `r_rtx 3`, the three after it only for less.
const RTX_PRESETS: &[(i32, i32, i32, i32, i32, &str)] = &[
    (0, 2, 1, 1, 1, "Off (Classic GoldSrc)"),
    (1, 2, 1, 0, 1, "Shadows + Contact AO"),
    (1, 2, 1, 1, 1, "Full (Shadows + Reflections + GI)"),
    (3, 1, 1, 1, 1, "All light traced: fast"),
    (3, 2, 1, 1, 1, "All light traced: good"),
    (3, 3, 1, 1, 1, "All light traced: better"),
    (3, 4, 1, 1, 1, "All light traced: max"),
];

const LOOPBACK_CVAR: &str = "voice_loopback";

const MANAGED_OPTION_CVARS: &[&str] = &[
    "name",
    "cl_logofile",
    "cl_logocolor",
    "cl_crosshair_size",
    "cl_crosshair_color",
    "cl_crosshair_translucent",
    "cl_dynamiccrosshair",
    "cl_righthand",
    "hud_fastswitch",
    "hud_centerid",
    "cl_radartype",
    "volume",
    "mp3volume",
    "suitvolume",
    "hisound",
    "room_off",
    "r_refdll",
    "width",
    "height",
    "fullscreen",
    "vid_aspect_mode",
    "gl_texturemode",
    "r_software_mode",
    "r_prefertexturefiltering",
    "r_fsr",
    "r_fsr_quality",
    "r_fsr_sharpness",
    "r_rtx",
    "r_rtx_quality",
    "r_rtx_shadows",
    "r_rtx_reflections",
    "r_rtx_gi",
    "gl_widescreen_yfov",
    "gl_vsync",
    "gl_msaa",
    "gl_ansio",
    "fps_max",
    "fps_override",
    "cl_cmd_100hz",
    "gl_lowlatency",
    "gl_use_shaders",
    "brightness",
    "gamma",
    "cl_hd_models",
    "m_pitch",
    "m_filter",
    "sv_aim",
    "m_rawinput",
    "sensitivity",
    "zoom_sensitivity_ratio",
    "voice_enable",
    "voice_modenable",
    "voice_forcemicrecord",
    "voice_avggain",
    "voice_scale",
    "voice_loopback",
    "cl_allowdownload",
    "mp_decals",
    "cl_corpsestay",
    "max_shells",
    "cl_observercrosshair",
    "violence_hblood",
    "violence_ablood",
    "violence_hgibs",
    "violence_agibs",
    "r_detailtextures",
    "_cl_addons_folder",
];

fn ensure_cvar(cvars: &mut CVarRegistry, name: &str, default: &str, desc: &str) {
    if cvars.get(name).is_none() {
        cvars.register(name, default, cs_cvar::CVarFlags::ARCHIVE, desc);
    }
}

fn ensure_option_cvars(cvars: &mut CVarRegistry) {
    ensure_cvar(cvars, LOW_LATENCY_CVAR, "0", "Lower input latency (0 or 1)");
    ensure_cvar(
        cvars,
        "r_refdll",
        "auto",
        "Renderer GPU backend (auto/vulkan/dx12/metal/gl)",
    );
    ensure_cvar(cvars, "width", "1280", "Window physical width");
    ensure_cvar(cvars, "height", "720", "Window physical height");
    ensure_cvar(
        cvars,
        "fullscreen",
        "0",
        "Borderless fullscreen mode (0 or 1)",
    );
    ensure_cvar(
        cvars,
        "gl_widescreen_yfov",
        "1",
        "Widescreen Hor+ FOV scaling",
    );
    ensure_cvar(cvars, "gl_use_shaders", "1", "Enable GPU lighting shaders");
    ensure_cvar(cvars, "hisound", "1", "High-quality audio mixing (0 or 1)");
    ensure_cvar(cvars, "room_off", "0", "Disable GoldSrc room DSP reverb");
    ensure_cvar(cvars, "sv_aim", "0", "Classic auto-aim assist");
    ensure_cvar(
        cvars,
        "voice_forcemicrecord",
        "1",
        "Boost / force microphone capture",
    );
    ensure_cvar(
        cvars,
        "cl_logofile",
        "lambda",
        "Spraypaint decal image name",
    );
    ensure_cvar(
        cvars,
        "cl_logocolor",
        "orange",
        "Spraypaint decal color preset",
    );
    ensure_cvar(
        cvars,
        "cl_allowdownload",
        "1",
        "Allow custom addon/server downloads",
    );
    ensure_cvar(
        cvars,
        "mp_decals",
        "300",
        "Maximum multiplayer world decals",
    );
    ensure_cvar(
        cvars,
        "cl_corpsestay",
        "600",
        "Time in seconds player corpses remain before fading",
    );
    ensure_cvar(
        cvars,
        "max_shells",
        "120",
        "Maximum simultaneous ejected brass shells",
    );
    ensure_cvar(
        cvars,
        "cl_observercrosshair",
        "1",
        "Show crosshair while spectating in first-person (0 or 1)",
    );
    ensure_cvar(
        cvars,
        "r_fsr",
        "0",
        "Enable AMD FidelityFX Super Resolution 1.0 spatial upscaling (0=Off, 1=On)",
    );
    ensure_cvar(
        cvars,
        "r_fsr_quality",
        "0",
        "FSR 1.0 quality preset (0=Ultra Quality 0.77x..3=Performance 0.50x)",
    );
    ensure_cvar(
        cvars,
        "r_fsr_sharpness",
        "0.2",
        "FSR 1.0 RCAS sharpening attenuation (0.0..2.0)",
    );
    ensure_cvar(
        cvars,
        "r_rtx",
        "0",
        "Enable real-time GPU BVH ray tracing (0=Off, 1=Enabled, 2=Full, 3=All light traced)",
    );
    ensure_cvar(
        cvars,
        "r_rtx_quality",
        "2",
        "Quality of the traced light when r_rtx is 3 (1=Fast, 2=Good, 3=Better, 4=Max)",
    );
    ensure_cvar(
        cvars,
        "r_rtx_shadows",
        "1",
        "Enable ray-traced sun and dynamic point-light shadows when r_rtx > 0",
    );
    ensure_cvar(
        cvars,
        "r_rtx_reflections",
        "1",
        "Enable ray-traced water and glossy surface reflections when r_rtx > 0",
    );
    ensure_cvar(
        cvars,
        "r_rtx_gi",
        "1",
        "Enable ray-traced 1-bounce indirect radiosity and contact AO when r_rtx > 0",
    );
}

/// The colours of a spray (GameUI.dll `0x100b9bd0`).
const SPRAY_COLOR_PRESETS: &[(&str, Color32)] = &[
    ("Orange", Color32::from_rgb(255, 120, 24)),
    ("Yellow", Color32::from_rgb(225, 180, 24)),
    ("Blue", Color32::from_rgb(0, 60, 255)),
    ("Ltblue", Color32::from_rgb(0, 167, 255)),
    ("Green", Color32::from_rgb(0, 167, 0)),
    ("Red", Color32::from_rgb(255, 43, 0)),
    ("Brown", Color32::from_rgb(123, 73, 0)),
    ("Ltgray", Color32::from_rgb(100, 100, 100)),
    ("Dkgray", Color32::from_rgb(36, 36, 36)),
];

/// Retail GameUI stores the spray colour as the localisation token `#Valve_<Name>` (for example
/// `cl_logocolor "#Valve_Orange"` in `cstrike/config.cfg`); older configs wrote the bare name.
fn spray_color_preset_name(cvar: &str) -> &str {
    let v = cvar.trim();
    v.strip_prefix("#Valve_")
        .or_else(|| v.strip_prefix("#valve_"))
        .unwrap_or(v)
}

const CROSSHAIR_COLOR_PRESETS: &[(&str, &str)] = &[
    ("Green", "50 250 50"),
    ("Red", "250 50 50"),
    ("Blue", "50 50 250"),
    ("Yellow", "250 250 50"),
    ("Ltblue", "50 250 250"),
];

const RESOLUTIONS: &[(u32, u32)] = &[
    (640, 480),
    (800, 600),
    (1024, 768),
    (1280, 720),
    (1280, 800),
    (1280, 1024),
    (1600, 900),
    (1920, 1080),
    (2560, 1440),
];

/// Whether a screen size stands in the list "Widescreen": all but those of 4:3 (0x10038bb0).
fn is_wide((wide, tall): (u32, u32)) -> bool {
    3 * wide != 4 * tall
}

fn without_bmp(name: &str) -> &str {
    let end = name.len().saturating_sub(4);
    match name.get(end..) {
        Some(end_of) if end_of.eq_ignore_ascii_case(".bmp") => &name[..end],
        _ => name,
    }
}

fn backend_idx_from_cvar(raw: &str) -> usize {
    let lower = raw.trim().to_ascii_lowercase();
    VIDEO_BACKENDS
        .iter()
        .position(|(k, _)| *k == lower)
        .unwrap_or(0)
}

fn texture_style_idx_from_cvars(cvars: &CVarRegistry) -> usize {
    let mode = cvars.get_str("gl_texturemode").trim().to_ascii_uppercase();
    if cvars.get_bool("r_software_mode")
        || mode == "GL_NEAREST"
        || mode == "GL_NEAREST_MIPMAP_NEAREST"
    {
        2
    } else if mode == "GL_LINEAR" || mode == "GL_LINEAR_MIPMAP_NEAREST" {
        1
    } else {
        0
    }
}

fn apply_texture_style(cvars: &mut CVarRegistry, idx: usize) {
    let (mode, software, _) = TEXTURE_STYLES.get(idx).unwrap_or(&TEXTURE_STYLES[0]);
    cvars.set("gl_texturemode", *mode);
    cvars.set("r_software_mode", *software);
    // As the engine keeps the two together (hw.dll 0x1023aa70).
    let filter = if *mode == "GL_NEAREST" { "0" } else { "1" };
    cvars.set("r_prefertexturefiltering", filter);
}

fn fsr_preset_idx_from_cvars(cvars: &CVarRegistry) -> usize {
    if !cvars.get_bool("r_fsr") {
        return 0;
    }
    match cvars.get_i32("r_fsr_quality") {
        1 => 2,
        2 => 3,
        3 => 4,
        _ => 1,
    }
}

fn apply_fsr_preset(cvars: &mut CVarRegistry, idx: usize) {
    let (enabled, quality, _) = FSR_UPSCALING_PRESETS
        .get(idx)
        .copied()
        .unwrap_or(FSR_UPSCALING_PRESETS[0]);
    cvars.set("r_fsr", enabled.to_string());
    if enabled != 0 {
        cvars.set("r_fsr_quality", quality.to_string());
    }
}

fn rtx_preset_idx_from_cvars(cvars: &CVarRegistry) -> usize {
    let mode = cvars.get_i32("r_rtx");
    if mode <= 0 {
        0
    } else if mode >= 3 {
        2 + cvars.get_i32("r_rtx_quality").clamp(1, 4) as usize
    } else if mode >= 2 || cvars.get_bool("r_rtx_reflections") {
        2
    } else {
        1
    }
}

fn apply_rtx_preset(cvars: &mut CVarRegistry, idx: usize) {
    let preset = RTX_PRESETS.get(idx).copied();
    let (mode, quality, shadows, refl, gi, _) = preset.unwrap_or(RTX_PRESETS[0]);
    cvars.set("r_rtx", mode.to_string());
    if mode >= 3 {
        cvars.set("r_rtx_quality", quality.to_string());
    } else if mode > 0 {
        cvars.set("r_rtx_shadows", shadows.to_string());
        cvars.set("r_rtx_reflections", refl.to_string());
        cvars.set("r_rtx_gi", gi.to_string());
    }
}

fn parse_resolution_label(label: &str) -> Option<(u32, u32)> {
    let mut parts = label.split('x');
    let w = parts.next()?.trim().parse::<u32>().ok()?;
    let h = parts.next()?.trim().parse::<u32>().ok()?;
    (w >= 320 && h >= 240).then_some((w, h))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OptionsTab {
    #[default]
    Multiplayer,
    Keyboard,
    Mouse,
    Audio,
    Video,
    Voice,
    Lock,
    /// These four are not in the original.
    Crosshair,
    Radar,
    Hud,
    Bots,
}

impl OptionsTab {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "multiplayer" => Some(Self::Multiplayer),
            "audio" => Some(Self::Audio),
            "video" => Some(Self::Video),
            "mouse" | "aim" => Some(Self::Mouse),
            "keyboard" => Some(Self::Keyboard),
            "voice" => Some(Self::Voice),
            "content" | "lock" => Some(Self::Lock),
            "crosshair" | "extras" => Some(Self::Crosshair),
            "radar" => Some(Self::Radar),
            "hud" => Some(Self::Hud),
            "bots" => Some(Self::Bots),
            _ => None,
        }
    }
}

/// The pages with the names of their tabs, in this order.
const PAGES: [(OptionsTab, &str, &str); 11] = [
    (
        OptionsTab::Multiplayer,
        "#GameUI_Multiplayer",
        "Multiplayer",
    ),
    (OptionsTab::Audio, "#GameUI_Audio", "Audio"),
    (OptionsTab::Video, "#GameUI_Video", "Video"),
    (OptionsTab::Mouse, "#GameUI_Mouse", "Aim"),
    (OptionsTab::Keyboard, "#GameUI_Keyboard", "Keyboard"),
    (OptionsTab::Voice, "#GameUI_Voice", "Voice"),
    (OptionsTab::Lock, "#GameUI_Content", "Content"),
    (OptionsTab::Crosshair, "Crosshair", "Crosshair"),
    (OptionsTab::Radar, "Radar", "Radar"),
    (OptionsTab::Hud, "HUD", "HUD"),
    (OptionsTab::Bots, "Bots", "Bots"),
];

/// The size of the window at 720 lines. It is wider where the names of the tabs need it.
const WINDOW: [f32; 2] = [800.0, 444.0];

const DIALOG_FILES: [&str; 2] = [
    "resource/ContentControlDialog.res",
    "resource/MultiplayerAdvancedDialog.res",
];

#[derive(Default)]
pub struct OptionsUi {
    pub open: bool,
    pub tab: OptionsTab,
    rebinding_cmd: Option<String>,
    rebind_arm_frame: bool,
    pub advanced_open: bool,
    pub user_script: Option<SettingsScript>,
    pub kb_actions: Vec<KbActEntry>,
    pub spray_logos: Vec<String>,
    /// A picture or colour of the spray was chosen since the dialog opened, and since the last
    /// [`Self::take_spray`] it was applied.
    spray_chosen: bool,
    spray_applied: bool,
    pub selected_spray: String,
    pub spray_color_idx: usize,
    pub lock_password: String,
    pub content_locked: bool,
    pub save_requested: bool,
    pub hd_models_changed: bool,
    pub video_apply_requested: Option<VideoApplyRequest>,
    pub gpu_adapter: String,
    pub gpu_backend: String,
    /// `None` = GPU supports `r_rtx` BVH ray tracing; `Some(reason)` = disabled with tooltip.
    rtx_unavailable_reason: Option<String>,
    /// The screen sizes the monitor has. Without them the page Video lists the usual ones.
    pub video_modes: Vec<(u32, u32)>,
    /// How loud the microphone is, from 0 to 1.
    pub mic_level: f32,
    drag_offset: Vec2,
    focus: WindowFocus,
    advanced: advanced::AdvancedDialog,
    lock: content_lock::LockDialog,
    keyboard: keyboard::KeyboardPage,
    sens_text_buf: String,
    sens_last_val: f32,
    selected_res_w: u32,
    selected_res_h: u32,
    backend_idx: usize,
    /// The page Video lists the wide screen sizes.
    wide_modes: bool,
    windowed: bool,
    initial_video: Option<(u32, u32, bool, usize)>,
    was_open: bool,
    draft: Option<Draft>,
    own: own_pages::OwnPages,
    bots: BotPage,
    /// The page of the last picture.
    shown: Option<OptionsTab>,
    features: pages::Features,
    /// Where the open page stands.
    #[cfg(test)]
    page_min: Pos2,
}

/// Parse Valve/CS 1.6 `gfx/shell/kb_def.lst` into default `(key, command)` bind pairs.
pub fn parse_kb_def_list(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        let mut parts = Vec::new();
        let mut chars = trimmed.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
                continue;
            }
            if c == '"' {
                chars.next();
                let mut val = String::new();
                while let Some(ch) = chars.next() {
                    if ch == '\\'
                        && let Some(&next) = chars.peek()
                    {
                        chars.next();
                        val.push(next);
                        continue;
                    }
                    if ch == '"' {
                        break;
                    }
                    val.push(ch);
                }
                parts.push(val);
            } else {
                let mut val = String::new();
                while let Some(&ch) = chars.peek() {
                    if ch.is_whitespace() {
                        break;
                    }
                    val.push(ch);
                    chars.next();
                }
                parts.push(val);
            }
        }
        if parts.len() >= 2 {
            let key = parts[0].trim();
            let mut cmd = parts[1].trim().to_string();
            if cmd.eq_ignore_ascii_case("escape") {
                cmd = "cancelselect".to_string();
            }
            if !key.is_empty() && !cmd.is_empty() {
                out.push((key.to_string(), cmd));
            }
        }
    }
    out
}

/// Parse Valve/CS 1.6 `gfx/shell/kb_act.lst` into section headers and bindable commands.
pub fn parse_kb_act_list(text: &str) -> Vec<KbActEntry> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        let mut parts = Vec::new();
        let mut chars = trimmed.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
                continue;
            }
            if c == '"' {
                chars.next();
                let mut val = String::new();
                for ch in chars.by_ref() {
                    if ch == '"' {
                        break;
                    }
                    val.push(ch);
                }
                parts.push(val);
            } else {
                let mut val = String::new();
                while let Some(&ch) = chars.peek() {
                    if ch.is_whitespace() {
                        break;
                    }
                    val.push(ch);
                    chars.next();
                }
                parts.push(val);
            }
        }
        if parts.len() < 2 {
            continue;
        }
        let cmd = parts[0].trim();
        let label = parts[1].trim();
        if label.chars().all(|c| c == '=') {
            continue;
        }
        let is_header = cmd.eq_ignore_ascii_case("blank");
        out.push(KbActEntry {
            command: if is_header {
                String::new()
            } else {
                cmd.to_string()
            },
            label: label.to_string(),
            is_header,
        });
    }
    out
}

const STANDARD_BIND_ACTIONS: &[(&str, &str)] = &[
    ("Move forward", "+forward"),
    ("Move back", "+back"),
    ("Move left (strafe)", "+moveleft"),
    ("Move right (strafe)", "+moveright"),
    ("Jump / Fly Up", "+jump"),
    ("Duck / Fly Down", "+duck"),
    ("Walk (slow)", "+speed"),
    ("Fire", "+attack"),
    ("Special / Zoom", "+attack2"),
    ("Reload", "+reload"),
    ("Use item", "+use"),
    ("Buy menu", "buy"),
    ("Command menu", "+commandmenu"),
    ("Use voice communication", "+voicerecord"),
    ("Drop weapon", "drop"),
    ("Last weapon used", "lastinv"),
    ("Display scores", "+showscores"),
    ("Toggle Console", "toggleconsole"),
];

impl OptionsUi {
    pub fn load_resources(&mut self, vfs: &Vfs) {
        self.user_script = SettingsScript::load(vfs, "user.scr");
        if let Ok(lst) = vfs.read_string_lossy("gfx/shell/kb_act.lst") {
            let parsed = parse_kb_act_list(&lst);
            if !parsed.is_empty() {
                self.kb_actions = parsed;
            }
        }
        let all_bmps = vfs.list_dir("logos", Some("bmp"));
        let mut logos: Vec<String> = all_bmps
            .iter()
            .filter(|name| !name.eq_ignore_ascii_case("remapped.bmp"))
            .cloned()
            .collect();
        if logos.is_empty() {
            logos = all_bmps;
        }
        self.spray_logos = logos;
        if self.selected_spray.is_empty()
            || !self.spray_logos.iter().any(|l| l == &self.selected_spray)
        {
            self.selected_spray = self
                .spray_logos
                .iter()
                .find(|l| l.eq_ignore_ascii_case("lambda.bmp"))
                .or_else(|| self.spray_logos.first())
                .cloned()
                .unwrap_or_default();
        }
    }

    pub fn load_user_script(&mut self, vfs: &Vfs) {
        self.load_resources(vfs);
    }

    pub fn set_gpu_info(&mut self, adapter: &str, backend: &str) {
        if self.gpu_adapter != adapter {
            self.gpu_adapter = adapter.to_string();
        }
        if self.gpu_backend != backend {
            self.gpu_backend = backend.to_string();
        }
    }

    /// Updates whether the active GPU adapter supports `r_rtx` BVH ray tracing.
    /// When `supported == false`, `Options -> Video -> Ray Tracing (RTX BVH)` is greyed out with a tooltip.
    pub fn set_rtx_capability(&mut self, supported: bool, reason: Option<&str>) {
        if supported {
            self.rtx_unavailable_reason = None;
        } else {
            let msg = reason
                .filter(|s| !s.is_empty())
                .unwrap_or("Ray Tracing (RTX BVH) is not supported on this GPU adapter.");
            if self.rtx_unavailable_reason.as_deref() != Some(msg) {
                self.rtx_unavailable_reason = Some(msg.to_string());
            }
        }
    }

    pub fn rtx_supported(&self) -> bool {
        self.rtx_unavailable_reason.is_none()
    }

    /// The settings as the open dialog shows them.
    pub fn draft_mut(&mut self) -> Option<&mut CVarRegistry> {
        self.draft.as_mut().map(|draft| &mut draft.cvars)
    }

    fn new_draft(&self, cvars: &CVarRegistry) -> Draft {
        let mut names: Vec<&str> = MANAGED_OPTION_CVARS.to_vec();
        names.extend(own_pages::cvars());
        names.extend(bot_page::cvars());
        if let Some(ref scr) = self.user_script {
            for opt in &scr.options {
                names.push(opt.cvar.as_str());
            }
        }
        Draft::new(cvars, names)
    }

    fn sync_from_cvars(&mut self, cvars: &mut CVarRegistry, screen: Rect) {
        ensure_option_cvars(cvars);
        self.windowed = !cvars.get_bool("fullscreen");
        self.backend_idx = backend_idx_from_cvar(cvars.get_str("r_refdll"));
        // The size the picture has now; the one that was saved may be another.
        self.selected_res_w = screen.width().round().max(640.0) as u32;
        self.selected_res_h = screen.height().round().max(480.0) as u32;
        self.wide_modes = is_wide((self.selected_res_w, self.selected_res_h));
        let logo_cvar = cvars.get_str("cl_logofile").trim().to_ascii_lowercase();
        if !logo_cvar.is_empty()
            && let Some(found) = self.spray_logos.iter().find(|l| {
                without_bmp(l).eq_ignore_ascii_case(&logo_cvar)
                    || l.eq_ignore_ascii_case(&logo_cvar)
            })
        {
            self.selected_spray = found.clone();
        }
        let logo_col = spray_color_preset_name(cvars.get_str("cl_logocolor"));
        if let Some(idx) = SPRAY_COLOR_PRESETS
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case(logo_col))
        {
            self.spray_color_idx = idx;
        }
        self.initial_video = Some((
            self.selected_res_w.max(640),
            self.selected_res_h.max(480),
            !self.windowed,
            self.backend_idx,
        ));
    }

    /// Stages a Video tab display mode change (resolution, fullscreen/windowed, GPU backend)
    /// so [`Self::apply_changes`] emits a [`VideoApplyRequest`] when the mode differs from the
    /// snapshot captured when Options opened.
    pub fn select_video_mode(&mut self, width: u32, height: u32, fullscreen: bool, backend: &str) {
        self.selected_res_w = width.max(640);
        self.selected_res_h = height.max(480);
        self.windowed = !fullscreen;
        self.backend_idx = VIDEO_BACKENDS
            .iter()
            .position(|(k, _)| k.eq_ignore_ascii_case(backend))
            .unwrap_or(0);
    }

    /// Hands the changed options to the game, asks for a new window only when its size or renderer
    /// changed, and has `config.cfg` written.
    pub fn apply_changes(&mut self, cvars: &mut CVarRegistry) {
        ensure_option_cvars(cvars);
        let w = self.selected_res_w.max(640);
        let h = self.selected_res_h.max(480);
        let fullscreen = !self.windowed;
        let backend = VIDEO_BACKENDS
            .get(self.backend_idx)
            .map_or("auto", |(k, _)| *k)
            .to_string();
        let cur_video = (w, h, fullscreen, self.backend_idx);
        let video_changed = self.initial_video.is_some_and(|prev| prev != cur_video);
        if video_changed {
            cvars.set("width", w.to_string());
            cvars.set("height", h.to_string());
            cvars.set("fullscreen", if fullscreen { "1" } else { "0" });
            cvars.set("r_refdll", &backend);
            self.video_apply_requested = Some(VideoApplyRequest {
                width: w,
                height: h,
                fullscreen,
                backend,
            });
            self.initial_video = Some(cur_video);
        }
        if let Some(draft) = &mut self.draft {
            let hd_models = cvars.get_bool("cl_hd_models");
            draft.give(cvars, |_| true);
            draft.give_binds(cvars);
            self.hd_models_changed |= hd_models != cvars.get_bool("cl_hd_models");
        }
        // Sync `mp_decals` into `r_decals` so Multiplayer Advanced decal limit takes effect immediately.
        let mp_decals = cvars.get_str("mp_decals").to_string();
        if !mp_decals.is_empty() {
            cvars.set("r_decals", mp_decals);
        }
        self.spray_applied |= std::mem::take(&mut self.spray_chosen);
        self.save_requested = true;
    }

    /// The file of the spray chosen last, once after OK or Apply. The original writes it at each
    /// of them (GameUI.dll `0x10036f00`), here one that the player made with another program stays
    /// until they choose another.
    pub fn take_spray(&mut self, vfs: &Vfs) -> Option<Result<Vec<u8>, String>> {
        if !std::mem::take(&mut self.spray_applied) {
            return None;
        }
        let path = format!("logos/{}", self.selected_spray);
        let (_, color) = SPRAY_COLOR_PRESETS.get(self.spray_color_idx)?;
        let color = [color.r(), color.g(), color.b()];
        let logo = vfs.read_bytes(&path).ok();
        let wad = logo.and_then(|logo| spray_wad(&logo, color));
        Some(wad.ok_or_else(|| {
            format!("{path} cannot be sprayed: it has to be a bitmap of 256 colors, 16, 32 or 64 pixels wide and high")
        }))
    }

    /// Escape closes what is in front: an open list, the window of a button, the options.
    pub fn close_front(&mut self, cvars: &mut CVarRegistry) {
        let front = if self.lock.open {
            self.lock.focus()
        } else if self.advanced_open {
            &mut self.advanced.focus
        } else {
            &mut self.focus
        };
        if front.close_list() {
            return;
        }
        if self.lock.open {
            self.lock.open = false;
        } else if self.advanced_open {
            if let Some(mut draft) = self.draft.take() {
                self.take_back_advanced(&mut draft.cvars);
                self.draft = Some(draft);
            }
            self.advanced_open = false;
        } else {
            self.cancel_and_close(cvars);
        }
    }

    /// Closes the dialog and ends its microphone test. What was not applied is lost.
    pub fn cancel_and_close(&mut self, cvars: &mut CVarRegistry) {
        cvars.set("voice_loopback", "0");
        self.open = false;
        self.forget();
    }

    fn turn_to(&mut self, tab: OptionsTab, cvars: &mut CVarRegistry) {
        if self.tab == OptionsTab::Voice && tab != OptionsTab::Voice {
            cvars.set("voice_loopback", "0");
        }
        self.tab = tab;
        self.rebinding_cmd = None;
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        game: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) {
        let shown = self.open.then_some(self.tab);
        if self.shown != shown {
            self.shown = shown;
            self.own.close();
        }
        if !self.open {
            self.forget();
            return;
        }
        let screen = ctx.content_rect();
        let fresh = !self.was_open;
        if fresh {
            self.forget();
            self.was_open = true;
            self.sync_from_cvars(game, screen);
        }
        let mut draft = match self.draft.take() {
            Some(draft) => draft,
            None => self.new_draft(game),
        };
        // The microphone test goes on in the game.
        if draft.cvars.get_str(LOOPBACK_CVAR) != game.get_str(LOOPBACK_CVAR) {
            draft
                .cvars
                .set(LOOPBACK_CVAR, game.get_str(LOOPBACK_CVAR).to_string());
        }
        let cvars = &mut draft.cvars;
        if let Some(vfs) = o.vfs {
            for file in DIALOG_FILES {
                runtime.load_res(vfs, file);
            }
        }
        self.handle_rebind_input(ctx, cvars);

        let focus = RefCell::new(std::mem::take(&mut self.focus));
        let tc = TrackerCtx {
            ctx,
            vfs: o.vfs,
            palette: o.palette,
            screen_h: screen.height().round().max(480.0) as u32,
            scale: (screen.height() / 720.0).max(1.0),
            focus: Some(&focus),
        };
        let active = PAGES.iter().position(|(tab, ..)| *tab == self.tab);
        let active = active.unwrap_or(0);
        {
            let mut focus = focus.borrow_mut();
            // The key that opened the dialog is not one for it.
            focus.sleep(
                fresh
                    || self.advanced_open
                    || self.lock.open
                    || !has_keys(ctx, MenuWindow::Options),
            );
            focus.share_frame(if self.advanced_open {
                Some(&self.advanced.focus)
            } else {
                self.lock.open.then(|| &*self.lock.focus())
            });
            focus.begin(ctx, (PAGES.len(), active), &PROPERTY_BUTTONS);
        }
        let tabs = PAGES.map(|(_, token, name)| localized(o.loc, token, name));
        let frame = 2.0 * tc.t(5.0);
        let row = property_tabs_width(runtime, &tc, &tabs, TAB_WIDTH) + frame;
        let wide = tc.t(WINDOW[0]).max(row).min(screen.width());
        let size = Vec2::new(wide, tc.t(WINDOW[1]));
        let middle = screen.min + ((screen.size() - size) * 0.5).floor();
        let window = Rect::from_min_size(middle, size);
        let window = moved_window(screen, window, &mut self.drag_offset);

        let mut closed = false;
        let mut pressed = [false; 3];
        let title = localized(o.loc, "#GameUI_Options", "Options");
        egui::Area::new(egui::Id::unique("cs16_vgui_options"))
            .order(egui::Order::Foreground)
            .fixed_pos(window.min)
            .show_sized(ctx, window.size(), |ui| {
                ui.allocate_exact_size(window.size(), Sense::hover());
                let events = draw_tracker_window(ui, runtime, &tc, window, &title, o.steam_icon);
                self.drag_offset += events.dragged;
                closed = events.closed;
                let places = PropertyPlaces::new(runtime, &tc, window);
                let (sheet, active) = (places.sheet, Some(active));
                let sheet = draw_property_sheet(ui, runtime, &tc, sheet, &tabs, active, TAB_WIDTH);
                let page = sheet.rect;
                #[cfg(test)]
                {
                    self.page_min = page.min;
                }
                let form = &TrackerForm::new(runtime, &tc, o.loc, "", page);
                let rt = &mut *runtime;
                match self.tab {
                    OptionsTab::Multiplayer => self.show_multiplayer(ui, rt, form, cvars, o),
                    OptionsTab::Audio => self.show_audio(ui, rt, form, cvars, o),
                    OptionsTab::Video => self.show_video(ui, rt, form, cvars, o),
                    OptionsTab::Mouse => self.show_mouse(ui, rt, form, cvars),
                    OptionsTab::Keyboard => self.show_keyboard(ui, rt, form, cvars, o),
                    OptionsTab::Voice => self.show_voice(ui, rt, form, cvars, o),
                    OptionsTab::Lock => self.show_content(ui, rt, form, cvars),
                    OptionsTab::Crosshair => {
                        self.own.show_crosshair(&mut canvas(ui, rt, form), cvars);
                    }
                    OptionsTab::Radar => self.own.show_radar(&mut canvas(ui, rt, form), cvars),
                    OptionsTab::Hud => {
                        let touch = self.features.browser;
                        self.own.show_hud(&mut canvas(ui, rt, form), cvars, touch);
                    }
                    OptionsTab::Bots => {
                        let right = 790.0 - 16.0 - COLUMN_WIDTH;
                        let columns = [(Column::Players, 16.0), (Column::Skill, right)];
                        let says = "Your own games, now and later.";
                        let on = &mut canvas(ui, rt, form);
                        self.bots.show(on, cvars, &columns, says);
                    }
                }
                if let Some(at) = sheet.turned {
                    self.turn_to(PAGES[at].0, cvars);
                }

                for (i, (name, token)) in [
                    ("OK", "#PropertyDialog_OK"),
                    ("Cancel", "#PropertyDialog_Cancel"),
                    ("Apply", "#PropertyDialog_Apply"),
                ]
                .into_iter()
                .enumerate()
                {
                    let (rect, text) = (places.button(2 - i), localized(o.loc, token, name));
                    let align = TextAlignment::West;
                    pressed[i] = draw_tracker_button_rect(
                        ui, runtime, &tc, name, rect, &text, align, false, true,
                    )
                    .clicked();
                }
            });
        focus.borrow_mut().end(ctx);
        let mut focus = focus.into_inner();
        if let Some(at) = focus.take_turn() {
            self.turn_to(PAGES[at.min(PAGES.len() - 1)].0, cvars);
        }
        self.focus = focus;

        let tc = TrackerCtx {
            ctx,
            vfs: o.vfs,
            palette: o.palette,
            screen_h: screen.height().round().max(480.0) as u32,
            scale: (screen.height() / 720.0).max(1.0),
            focus: None,
        };
        if self.advanced_open && self.show_advanced(runtime, &tc, &mut draft.cvars, o) {
            let names = self.advanced_cvars();
            draft.give(game, |name| names.contains(&name));
            self.save_requested = true;
        }
        if self.lock.open && self.show_content_lock(runtime, &tc, &mut draft.cvars, o) {
            draft.give(game, |name| VIOLENCE_CVARS.contains(&name));
            self.save_requested = true;
        }
        let loopback = draft.cvars.get_str(LOOPBACK_CVAR);
        if loopback != game.get_str(LOOPBACK_CVAR) {
            game.set(LOOPBACK_CVAR, loopback);
        }
        self.draft = Some(draft);
        let [ok, cancel, apply] = pressed;
        if ok || apply {
            self.apply_changes(game);
        }
        if ok || cancel || closed {
            self.cancel_and_close(game);
        }
    }

    /// What the dialog knows only while it is open.
    fn forget(&mut self) {
        self.was_open = false;
        self.spray_chosen = false;
        self.draft = None;
        self.focus = WindowFocus::default();
        self.keyboard = keyboard::KeyboardPage::default();
        self.rebinding_cmd = None;
        self.rebind_arm_frame = false;
        self.advanced_open = false;
        self.lock.open = false;
    }

    /// The Keyboard page waits for the key of an action.
    pub fn waits_for_key(&self) -> bool {
        self.open && self.rebinding_cmd.is_some()
    }

    /// The awaited key by the name the game has for it. egui calls the keys of the number pad by
    /// their digits, so the window hands them in itself. Escape leaves everything as it was.
    pub fn take_key(&mut self, key: &str) {
        self.rebind_arm_frame = false;
        if let Some(command) = self.rebinding_cmd.take()
            && key != "escape"
            && let Some(draft) = &mut self.draft
        {
            self.keyboard.bind(&mut draft.cvars, &command, key);
        }
    }

    fn handle_rebind_input(&mut self, ctx: &egui::Context, cvars: &mut CVarRegistry) {
        let Some(target_cmd) = self.rebinding_cmd.clone() else {
            return;
        };
        if self.rebind_arm_frame {
            self.rebind_arm_frame = false;
            return;
        }
        let captured = ctx.input_mut(|i| {
            // The box that waits has all the keys.
            let is_key = |event: &egui::Event| {
                matches!(event, egui::Event::Key { .. } | egui::Event::Text(_))
            };
            let (keys, others) = std::mem::take(&mut i.events).into_iter().partition(is_key);
            i.events = others;
            let keys: Vec<egui::Event> = keys;
            for ev in keys.iter().chain(&i.events) {
                match ev {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        ..
                    } => {
                        if *key == egui::Key::Escape {
                            return Some(None);
                        }
                        return Some(Some(egui_key_to_goldsrc(*key)));
                    }
                    egui::Event::PointerButton {
                        button,
                        pressed: true,
                        ..
                    } => {
                        return Some(Some(egui_mouse_button_to_goldsrc(*button).to_string()));
                    }
                    egui::Event::MouseWheel { delta, .. } if delta.y.abs() > 0.0 => {
                        let key = if delta.y > 0.0 {
                            "mwheelup"
                        } else {
                            "mwheeldown"
                        };
                        return Some(Some(key.to_string()));
                    }
                    _ => {}
                }
            }
            if i.modifiers.ctrl {
                return Some(Some("ctrl".to_string()));
            }
            if i.modifiers.shift {
                return Some(Some("shift".to_string()));
            }
            if i.modifiers.alt {
                return Some(Some("alt".to_string()));
            }
            None
        });
        if let Some(maybe_key) = captured {
            if let Some(new_key) = maybe_key {
                self.keyboard.bind(cvars, &target_cmd, &new_key);
            }
            self.rebinding_cmd = None;
        }
    }
}

/// A place of a page on the screen.
fn dlg_subrect(origin: Pos2, tc: &TrackerCtx<'_>, [x, y, w, h]: [f32; 4]) -> Rect {
    let size = Vec2::new(tc.t(w), tc.t(h));
    Rect::from_min_size(origin + Vec2::new(tc.t(x), tc.t(y)), size)
}

fn egui_mouse_button_to_goldsrc(button: egui::PointerButton) -> &'static str {
    match button {
        egui::PointerButton::Primary => "mouse1",
        egui::PointerButton::Secondary => "mouse2",
        egui::PointerButton::Middle => "mouse3",
        egui::PointerButton::Extra1 => "mouse4",
        egui::PointerButton::Extra2 => "mouse5",
    }
}

fn egui_key_to_goldsrc(key: egui::Key) -> String {
    match key {
        egui::Key::Space => "space".into(),
        egui::Key::Tab => "tab".into(),
        egui::Key::Enter => "enter".into(),
        egui::Key::Backspace => "backspace".into(),
        egui::Key::Backtick => "`".into(),
        egui::Key::ArrowUp => "uparrow".into(),
        egui::Key::ArrowDown => "downarrow".into(),
        egui::Key::ArrowLeft => "leftarrow".into(),
        egui::Key::ArrowRight => "rightarrow".into(),
        egui::Key::Insert => "ins".into(),
        egui::Key::Delete => "del".into(),
        egui::Key::Home => "home".into(),
        egui::Key::End => "end".into(),
        egui::Key::PageUp => "pgup".into(),
        egui::Key::PageDown => "pgdn".into(),
        egui::Key::Comma => ",".into(),
        egui::Key::Period => ".".into(),
        egui::Key::Minus => "-".into(),
        egui::Key::Equals => "=".into(),
        egui::Key::OpenBracket => "[".into(),
        egui::Key::CloseBracket => "]".into(),
        egui::Key::Semicolon => ";".into(),
        egui::Key::Quote => "'".into(),
        egui::Key::Slash => "/".into(),
        egui::Key::Backslash => "\\".into(),
        egui::Key::Num0 => "0".into(),
        egui::Key::Num1 => "1".into(),
        egui::Key::Num2 => "2".into(),
        egui::Key::Num3 => "3".into(),
        egui::Key::Num4 => "4".into(),
        egui::Key::Num5 => "5".into(),
        egui::Key::Num6 => "6".into(),
        egui::Key::Num7 => "7".into(),
        egui::Key::Num8 => "8".into(),
        egui::Key::Num9 => "9".into(),
        other => format!("{other:?}").to_ascii_lowercase(),
    }
}

/// A line across a page (`vgui2::Divider`, 0x10083e10).
fn paint_etched_divider(
    painter: &egui::Painter,
    origin: Pos2,
    tc: &TrackerCtx<'_>,
    [x, y, w]: [f32; 3],
) {
    let min = origin + Vec2::new(tc.t(x), tc.t(y));
    let line = Rect::from_min_size(min, Vec2::new(tc.t(w), 1.0));
    painter.rect_filled(line, 0.0, tc.palette.border_dark);
    let below = line.translate(Vec2::new(0.0, 1.0));
    painter.rect_filled(below, 0.0, tc.palette.border_bright);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the original the cursor stands behind the name as soon as the dialog is open; what is
    /// typed counts only after OK or Apply.
    #[test]
    fn the_name_box_has_the_cursor_when_the_dialog_opens() {
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::default();
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("name", "retail");
        let mut opts = OptionsUi {
            open: true,
            ..Default::default()
        };
        let mut frame = |opts: &mut OptionsUi, cvars: &mut CVarRegistry, typed: &str| {
            let mut events = Vec::new();
            if typed == "enter" {
                events.push(egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            } else if !typed.is_empty() {
                events.push(egui::Event::Text(typed.to_string()));
            }
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                opts.show(
                    ui.ctx(),
                    &mut rt,
                    cvars,
                    &OptionsRenderCtx {
                        vfs: None,
                        loc: None,
                        palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                        steam_icon: None,
                    },
                );
            });
            out.textures_delta.clear();
        };
        frame(&mut opts, &mut cvars, "enter");
        frame(&mut opts, &mut cvars, "");
        frame(&mut opts, &mut cvars, "bb");
        assert_eq!(opts.draft_mut().unwrap().get_str("name"), "retailbb");
        assert_eq!(cvars.get_str("name"), "retail");
        opts.apply_changes(&mut cvars);
        assert_eq!(cvars.get_str("name"), "retailbb");
        // Only what the dialog changed is handed over.
        cvars.set("volume", "0.3");
        frame(&mut opts, &mut cvars, "c");
        opts.apply_changes(&mut cvars);
        assert_eq!(cvars.get_str("name"), "retailbbc");
        assert_eq!(cvars.get_str("volume"), "0.3");
        frame(&mut opts, &mut cvars, "d");
        opts.cancel_and_close(&mut cvars);
        assert_eq!(cvars.get_str("name"), "retailbbc");
    }

    fn run_options_frame(
        opts: &mut OptionsUi,
        cvars: &mut CVarRegistry,
        rt: &mut VguiRuntime,
    ) -> usize {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            opts.show(
                ui.ctx(),
                rt,
                cvars,
                &OptionsRenderCtx {
                    vfs: None,
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                },
            );
        });
        out.textures_delta.clear();
        out.shapes.len()
    }

    #[test]
    fn gap_033_spray_color_accepts_retail_valve_token() {
        let cvars = CVarRegistry::new_with_defaults();
        let idx = SPRAY_COLOR_PRESETS.iter().position(|(n, _)| {
            n.eq_ignore_ascii_case(spray_color_preset_name(cvars.get_str("cl_logocolor")))
        });
        assert_eq!(
            idx,
            Some(0),
            "retail hw.dll default `orange` selects Orange"
        );
        assert_eq!(spray_color_preset_name("#Valve_Orange"), "Orange");
        assert_eq!(spray_color_preset_name("#Valve_Ltblue"), "Ltblue");
        assert_eq!(spray_color_preset_name(" green "), "green");
        // Every preset is a retail GameUI `#Valve_<Name>` token (GameUI.dll strings).
        let names: Vec<&str> = SPRAY_COLOR_PRESETS.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            [
                "Orange", "Yellow", "Blue", "Ltblue", "Green", "Red", "Brown", "Ltgray", "Dkgray"
            ]
        );
    }

    #[test]
    fn audio_volume_slider_allows_up_to_2_0_and_video_gamma_down_to_1_0() {
        let mut opts = OptionsUi {
            open: true,
            ..Default::default()
        };
        let mut rt = VguiRuntime::new();
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("volume", "1.75");
        cvars.set("gamma", "1.25");

        opts.tab = OptionsTab::Audio;
        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);
        assert!(
            (cvars.get_f32("volume") - 1.75).abs() < 1e-4,
            "volume slider range 0.0..=2.0 must not clamp 1.75"
        );
        assert!((VOLUME_SLIDER_MIN - 0.0).abs() < 1e-6);
        assert!((VOLUME_SLIDER_MAX - 2.0).abs() < 1e-6);

        opts.tab = OptionsTab::Video;
        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);
        assert!(
            (cvars.get_f32("gamma") - 1.25).abs() < 1e-4,
            "gamma slider range 1.0..=3.0 must not clamp 1.25"
        );
        assert!((GAMMA_SLIDER_MIN - 1.0).abs() < 1e-6);
        assert!((GAMMA_SLIDER_MAX - 3.0).abs() < 1e-6);
    }

    #[test]
    fn mouse_tab_low_latency_binds_to_gl_lowlatency_not_m_customaccel() {
        let mut opts = OptionsUi {
            open: true,
            tab: OptionsTab::Mouse,
            ..Default::default()
        };
        let mut rt = VguiRuntime::new();
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("m_customaccel", "1");

        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);
        assert!(cvars.get("gl_lowlatency").is_some());
        assert!(!cvars.get_bool("gl_lowlatency"), "retail default is 0");
        assert!(cvars.get_bool("m_customaccel"));

        assert!(cvars.set("gl_lowlatency", "1"));
        assert!(cvars.get_bool("gl_lowlatency"));
        assert!(cvars.get_bool("m_customaccel"));
    }

    #[test]
    fn options_cancel_reverts_cvars_and_binds_while_apply_emits_video_request() {
        let mut opts = OptionsUi {
            open: true,
            ..Default::default()
        };
        let mut rt = VguiRuntime::new();
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("volume", "0.80");
        cvars.set("sensitivity", "3.00");
        cvars.unbind("k");
        cvars.bind("v", "+voicerecord");

        // Opening Options captures snapshot.
        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);
        let change = |draft: &mut CVarRegistry| {
            draft.set("volume", "0.20");
            draft.set("hisound", "0");
            draft.set("room_off", "1");
            draft.set("sv_aim", "1");
            draft.set("zoom_sensitivity_ratio", "0.85");
            draft.set("voice_forcemicrecord", "0");
            draft.set("cl_allowdownload", "0");
            draft.set("gl_texturemode", "GL_NEAREST");
            draft.set("r_software_mode", "1");
            draft.unbind("v");
            draft.bind("mouse4", "+voicerecord");
        };
        change(opts.draft_mut().unwrap());

        // Cancel reverts EVERY CVar & bind cleanly.
        opts.cancel_and_close(&mut cvars);
        assert!(!opts.open);
        assert!((cvars.get_f32("volume") - 0.80).abs() < 1e-3);
        assert!(cvars.get_bool("hisound"));
        assert!(!cvars.get_bool("room_off"));
        assert!(!cvars.get_bool("sv_aim"));
        assert!(cvars.get_bool("cl_allowdownload"));
        assert_eq!(cvars.bind_for_key("v"), Some("+voicerecord"));
        assert_eq!(cvars.bind_for_key("mouse4"), None);

        // Re-open on Audio tab and Apply without changing Video -> MUST NOT emit VideoApplyRequest.
        opts.open = true;
        opts.tab = OptionsTab::Audio;
        opts.video_apply_requested = None;
        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);
        change(opts.draft_mut().unwrap());
        opts.apply_changes(&mut cvars);
        assert!((cvars.get_f32("volume") - 0.20).abs() < 1e-3);
        assert!(!cvars.get_bool("hisound") && cvars.get_bool("sv_aim"));
        assert_eq!(cvars.bind_for_key("v"), None);
        assert_eq!(cvars.bind_for_key("mouse4"), Some("+voicerecord"));
        assert_eq!(
            opts.video_apply_requested, None,
            "clicking OK/Apply without changing Video settings must not resize window"
        );

        // Now change Video resolution/fullscreen/backend and Apply -> emits VideoApplyRequest.
        opts.tab = OptionsTab::Video;
        opts.set_gpu_info("TestGPU", "Vulkan");
        opts.selected_res_w = 1920;
        opts.selected_res_h = 1080;
        opts.windowed = false;
        opts.backend_idx = 1; // Vulkan
        opts.apply_changes(&mut cvars);

        assert!(opts.save_requested);
        assert_eq!(
            opts.video_apply_requested,
            Some(VideoApplyRequest {
                width: 1920,
                height: 1080,
                fullscreen: true,
                backend: "vulkan".into(),
            })
        );
        assert_eq!(cvars.get_i32("width"), 1920);
        assert_eq!(cvars.get_i32("height"), 1080);
        assert!(cvars.get_bool("fullscreen"));
        assert_eq!(cvars.get_str("r_refdll"), "vulkan");
    }

    #[test]
    fn keyboard_rebind_captures_mouse_buttons_and_wheel_after_arm_frame() {
        let mut opts = OptionsUi {
            open: true,
            tab: OptionsTab::Keyboard,
            rebinding_cmd: Some("+jump".into()),
            rebind_arm_frame: true,
            ..Default::default()
        };
        let mut cvars = CVarRegistry::new_with_defaults();
        let ctx = egui::Context::default();

        // Arm frame ignores the originating mouse1 click.
        let mut raw_arm = egui::RawInput::default();
        raw_arm.events.push(egui::Event::PointerButton {
            pos: Pos2::ZERO,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(raw_arm, |ui| opts.handle_rebind_input(ui.ctx(), &mut cvars));
        out.textures_delta.clear();
        assert_eq!(opts.rebinding_cmd.as_deref(), Some("+jump"));

        // Next frame captures mouse wheel down -> `mwheeldown`.
        let mut raw_wheel = egui::RawInput::default();
        raw_wheel.events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, -1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(raw_wheel, |ui| {
            opts.handle_rebind_input(ui.ctx(), &mut cvars)
        });
        out.textures_delta.clear();
        assert_eq!(opts.rebinding_cmd, None);
        assert_eq!(cvars.key_for_command("+jump"), Some("mwheeldown"));

        // Capture mouse side button `mouse4`.
        opts.rebinding_cmd = Some("+voicerecord".into());
        let mut raw_btn = egui::RawInput::default();
        raw_btn.events.push(egui::Event::PointerButton {
            pos: Pos2::ZERO,
            button: egui::PointerButton::Extra1,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(raw_btn, |ui| opts.handle_rebind_input(ui.ctx(), &mut cvars));
        out.textures_delta.clear();
        assert_eq!(cvars.bind_for_key("mouse4"), Some("+voicerecord"));
        // The key from before is the alternate one now.
        assert_eq!(cvars.bind_for_key("k"), Some("+voicerecord"));
    }

    #[test]
    fn the_keyboard_page_takes_number_pad_keys_by_their_own_names() {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.bind("space", "+jump");
        let mut opts = OptionsUi {
            open: true,
            tab: OptionsTab::Keyboard,
            rebinding_cmd: Some("+jump".into()),
            rebind_arm_frame: true,
            ..Default::default()
        };
        opts.draft = Some(opts.new_draft(&cvars));
        assert!(opts.waits_for_key());
        opts.take_key("escape");
        assert!(!opts.waits_for_key());
        assert_eq!(cvars.key_for_command("+jump"), Some("space"));

        opts.rebinding_cmd = Some("+jump".into());
        opts.take_key("kp_enter");
        assert!(!opts.waits_for_key());
        opts.apply_changes(&mut cvars);
        assert_eq!(cvars.bind_for_key("kp_enter"), Some("+jump"));
        // It has become the alternate key, as in the original.
        assert_eq!(cvars.bind_for_key("space"), Some("+jump"));
        assert_ne!(cvars.bind_for_key("enter"), Some("+jump"));
    }

    #[test]
    fn kb_def_lst_parser_restores_primary_and_alternate_binds() {
        let parsed = parse_kb_def_list(
            "\"w\"\t\"+forward\"\n\"UPARROW\"\t\"+forward\"\n\"F1\"\t\"autobuy\"\n\"ESCAPE\"\t\"escape\"\n",
        );
        assert_eq!(
            parsed,
            vec![
                ("w".into(), "+forward".into()),
                ("UPARROW".into(), "+forward".into()),
                ("F1".into(), "autobuy".into()),
                ("ESCAPE".into(), "cancelselect".into()),
            ]
        );
    }

    #[test]
    fn video_tab_fsr_and_rtx_snapshot_apply_live_and_cancel_reverts_cleanly() {
        let mut opts = OptionsUi {
            open: true,
            tab: OptionsTab::Video,
            ..Default::default()
        };
        let mut rt = VguiRuntime::new();
        let mut cvars = CVarRegistry::new_with_defaults();
        // Default vanilla state: FSR off, RTX off.
        assert!(!cvars.get_bool("r_fsr"));
        assert_eq!(cvars.get_i32("r_rtx"), 0);
        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);

        // Select FSR Quality + RTX Shadows+AO + sharpness 0.55.
        let draft = opts.draft_mut().unwrap();
        apply_fsr_preset(draft, 2); // FSR Quality (0.67x)
        draft.set("r_fsr_sharpness", "0.55");
        apply_rtx_preset(draft, 1); // Shadows + Contact AO
        assert!(draft.get_bool("r_fsr"));
        assert_eq!(draft.get_i32("r_fsr_quality"), 1);
        assert_eq!(draft.get_i32("r_rtx"), 1);
        assert!(!draft.get_bool("r_rtx_reflections"));
        assert!(draft.get_bool("r_rtx_gi"));
        assert_eq!(fsr_preset_idx_from_cvars(draft), 2);
        assert_eq!(rtx_preset_idx_from_cvars(draft), 1);

        // Cancel reverts all FSR & RTX cvars cleanly back to vanilla!
        opts.cancel_and_close(&mut cvars);
        assert!(!cvars.get_bool("r_fsr"));
        assert_eq!(cvars.get_i32("r_fsr_quality"), 0);
        assert!((cvars.get_f32("r_fsr_sharpness") - 0.2).abs() < 1e-4);
        assert_eq!(cvars.get_i32("r_rtx"), 0);
        assert!(cvars.get_bool("r_rtx_reflections"));

        // Re-open, enable FSR + Full RTX, Apply -> activates live WITHOUT emitting VideoApplyRequest!
        opts.open = true;
        opts.tab = OptionsTab::Video;
        opts.video_apply_requested = None;
        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);
        apply_fsr_preset(opts.draft_mut().unwrap(), 1);
        apply_rtx_preset(opts.draft_mut().unwrap(), 2);
        opts.apply_changes(&mut cvars);
        assert_eq!(
            opts.video_apply_requested, None,
            "FSR/RTX Apply must activate live without recreating the window or restarting the map"
        );
        assert!(cvars.get_bool("r_fsr"));
        assert_eq!(cvars.get_i32("r_rtx"), 1);
        assert!(cvars.get_bool("r_rtx_reflections"));

        // All light traced: the four qualities, and back.
        let draft = opts.draft_mut().unwrap();
        for quality in 1..=4 {
            let at = 2 + quality as usize;
            apply_rtx_preset(draft, at);
            assert_eq!(draft.get_i32("r_rtx"), 3);
            assert_eq!(draft.get_i32("r_rtx_quality"), quality);
            assert_eq!(rtx_preset_idx_from_cvars(draft), at);
        }
        opts.apply_changes(&mut cvars);
        assert_eq!(opts.video_apply_requested, None);
        assert_eq!(cvars.get_i32("r_rtx"), 3);
        assert_eq!(cvars.get_i32("r_rtx_quality"), 4);
        apply_rtx_preset(opts.draft_mut().unwrap(), 0);
        opts.apply_changes(&mut cvars);
        assert_eq!(cvars.get_i32("r_rtx"), 0);

        // Unsupported GPU capability gracefully disables RTX dropdown without panicking.
        opts.set_rtx_capability(false, Some("WebGL2 storage buffers unavailable"));
        assert!(!opts.rtx_supported());
        assert!(run_options_frame(&mut opts, &mut cvars, &mut rt) > 0);
    }

    /// The dialog on a screen of 1280x720.
    struct Dialog {
        ctx: egui::Context,
        opts: OptionsUi,
        rt: VguiRuntime,
        cvars: CVarRegistry,
    }

    impl Dialog {
        fn new(tab: OptionsTab) -> Self {
            let mut dialog = Self {
                ctx: egui::Context::default(),
                opts: OptionsUi {
                    open: true,
                    tab,
                    ..OptionsUi::default()
                },
                rt: VguiRuntime::new(),
                cvars: CVarRegistry::new_with_defaults(),
            };
            dialog.frame(Vec::new());
            dialog
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                events,
                ..Default::default()
            };
            let mut out = self.ctx.run_ui(raw, |ui| {
                let o = OptionsRenderCtx {
                    vfs: None,
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                };
                self.opts.show(ui.ctx(), &mut self.rt, &mut self.cvars, &o);
            });
            out.textures_delta.clear();
        }

        /// Clicks on a place of the window.
        fn click(&mut self, at: Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.frame(Vec::new());
        }

        fn click_page(&mut self, x: f32, y: f32) {
            self.click(self.opts.page_min + Vec2::new(x, y));
        }

        fn press(&mut self, key: egui::Key) {
            for pressed in [true, false] {
                self.frame(vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            self.frame(Vec::new());
        }
    }

    #[test]
    fn gap_169_addons_folder_check_drives_its_cvar_and_cancel_reverts() {
        let mut dialog = Dialog::new(OptionsTab::Lock);
        assert!(!dialog.cvars.get_bool("_cl_addons_folder"));
        dialog.click_page(50.0, 76.0);
        let draft = dialog.opts.draft_mut().unwrap();
        assert!(draft.get_bool("_cl_addons_folder"));
        assert!(
            draft.get_bool("cl_allowdownload"),
            "addons check must not touch cl_allowdownload"
        );
        dialog.opts.cancel_and_close(&mut dialog.cvars);
        assert!(!dialog.cvars.get_bool("_cl_addons_folder"));
    }

    #[test]
    fn gap_169_advanced_cancel_reverts_user_scr_cvars_and_loopback_resets() {
        let mut dialog = Dialog::new(OptionsTab::Multiplayer);
        dialog.cvars.set("cl_righthand", "1");
        dialog.cvars.set("voice_loopback", "1");
        dialog.opts.draft_mut().unwrap().set("cl_righthand", "1");
        dialog.click_page(50.0, 270.0);
        assert!(dialog.opts.advanced_open);
        dialog.opts.draft_mut().unwrap().set("cl_righthand", "0");
        // Escape takes back what the window in front has changed, and leaves the dialog open.
        dialog.opts.close_front(&mut dialog.cvars);
        assert!(!dialog.opts.advanced_open && dialog.opts.open);
        let draft = dialog.opts.draft_mut().unwrap();
        assert_eq!(draft.get_str("cl_righthand"), "1");
        dialog.opts.close_front(&mut dialog.cvars);
        assert!(!dialog.opts.open);
        assert!(!dialog.cvars.get_bool("voice_loopback"));
    }

    /// The server of a running game gets what is dirty, so the bots change with Apply.
    #[test]
    fn a_running_game_hears_of_the_bots_with_apply() {
        let mut dialog = Dialog::new(OptionsTab::Bots);
        assert_eq!(dialog.cvars.get_i32("bot_quota"), 0);
        dialog.cvars.take_dirty_server();
        dialog.click_page(30.0, 18.0);
        let wanted = dialog.opts.draft_mut().unwrap().get_i32("bot_quota");
        assert!(wanted > 0);
        assert_eq!(dialog.cvars.take_dirty_server(), []);
        dialog.opts.apply_changes(&mut dialog.cvars);
        let sent = dialog.cvars.take_dirty_server();
        assert!(
            sent.contains(&("bot_quota".into(), wanted.to_string())),
            "{sent:?}"
        );
    }

    #[test]
    fn the_keys_turn_the_pages_and_press_the_buttons() {
        let mut dialog = Dialog::new(OptionsTab::Audio);
        // Past the four controls of the page and the three buttons to the tab.
        for _ in 0..7 {
            dialog.press(egui::Key::Tab);
        }
        dialog.press(egui::Key::ArrowRight);
        assert_eq!(dialog.opts.tab, OptionsTab::Video);
        dialog.press(egui::Key::ArrowRight);
        dialog.press(egui::Key::ArrowRight);
        assert_eq!(dialog.opts.tab, OptionsTab::Keyboard);
        // The tab is before the first button when it goes backwards.
        dialog.press(egui::Key::ArrowUp);
        dialog.press(egui::Key::ArrowUp);
        dialog.press(egui::Key::Enter);
        assert!(!dialog.opts.open, "Cancel");
    }

    #[test]
    fn eight_keys_lead_to_the_crosshair() {
        let mut dialog = Dialog::new(OptionsTab::Multiplayer);
        dialog.press(egui::Key::ArrowUp);
        for _ in 0..7 {
            dialog.press(egui::Key::ArrowRight);
        }
        assert_eq!(dialog.opts.tab, OptionsTab::Crosshair);
    }

    /// What the original says about Miles, restarts and switches is not true here.
    #[test]
    fn no_sentence_comes_from_the_files_of_the_original() {
        let pages = include_str!("options/pages.rs");
        for token in [
            "Miles",
            "VideoRestart",
            "ContentRestart",
            "SpraypaintServerNote",
            "ContentLockLabel",
            "ReverseMouseLabel",
            "MouseFilterLabel",
            "AutoaimLabel",
            "RawInputLabel",
            "LowLatencyLabel",
            "UseShaders\"",
            "BoostMicrophone",
            "VoiceTransmitVolume",
        ] {
            assert!(!pages.contains(&format!("#GameUI_{token}")), "{token}");
        }
        assert!(!pages.contains("Miles Sound System"));
    }

    #[test]
    fn the_tabs_of_all_pages_fit_into_the_window() {
        let mut dialog = Dialog::new(OptionsTab::Multiplayer);
        let mut turned = vec![OptionsTab::Multiplayer];
        // A click beside the window does nothing.
        for x in (10..1280).step_by(20) {
            dialog.click_page(x as f32, -10.0);
            if turned.last() != Some(&dialog.opts.tab) {
                turned.push(dialog.opts.tab);
            }
        }
        assert_eq!(turned, PAGES.map(|(tab, ..)| tab));
    }

    /// In the font of the English menu, which is larger than that of the Russian one.
    #[test]
    fn every_text_fits_into_its_place() {
        use crate::ui::vgui2::font_atlas::LAID;
        use cs_assets::vgui_font::{SchemeFontVariant, is_exact_font_source, resolve_font_bytes};
        use pages::Features;

        let tahoma = resolve_font_bytes(None, &SchemeFontVariant::default(), &[]);
        if !tahoma.is_ok_and(|(_, file)| is_exact_font_source("tahoma", false, false, &file)) {
            eprintln!("SKIPPED: only Windows has the font of the menu");
            return;
        }
        // With the files of the game the texts that come from them are measured too.
        let game = std::env::var_os("CS16_GAMEDIR").map(|root| {
            let config = cs_vfs::VfsConfig::default();
            Vfs::discover(Some(std::path::Path::new(&root)), config).expect("the game")
        });
        let scheme = br#"Scheme { Fonts { "Default" { "1" { "name" "Tahoma" "tall" "16" } } } }"#;
        let own = || {
            Vfs::from_memory([(
                "resource/TrackerScheme.res".to_string(),
                scheme.as_slice().into(),
            )])
        };
        let with_words = game.is_some();
        let vfs = game.unwrap_or_else(own);
        let loc = with_words.then(|| LocalizationTable::load_language(&vfs, "english"));
        let mut rt = VguiRuntime::new();
        rt.load_scheme_fonts(&vfs);

        let mut wrong = std::collections::BTreeSet::new();
        let mut measured = 0;
        for (wide, tall) in [(1280.0, 720.0), (1280.0, 800.0), (1808.0, 1130.0)] {
            for (browser, more) in [(false, false), (false, true), (true, false)] {
                for (tab, ..) in PAGES {
                    let ctx = egui::Context::default();
                    let mut opts = OptionsUi {
                        open: true,
                        tab,
                        features: Features {
                            browser,
                            upscaling: more,
                            rays: more,
                        },
                        ..OptionsUi::default()
                    };
                    opts.set_gpu_info("NVIDIA GeForce RTX 5070 Laptop GPU", "Vulkan");
                    let mut cvars = CVarRegistry::new_with_defaults();
                    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(wide, tall));
                    for _ in 0..2 {
                        LAID.set(Some(Vec::new()));
                        let raw = egui::RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        };
                        let mut out =
                            ctx.run_ui(raw, |ui| {
                                let look = OptionsRenderCtx {
                                    vfs: Some(&vfs),
                                    loc: loc.as_ref(),
                                    palette: VguiPalette::from(
                                        cs_assets::scheme::VguiColors::default(),
                                    ),
                                    steam_icon: None,
                                };
                                opts.show(ui.ctx(), &mut rt, &mut cvars, &look);
                            });
                        out.textures_delta.clear();
                    }
                    for laid in LAID.take().unwrap() {
                        if laid.text.starts_with('#') {
                            continue;
                        }
                        measured += 1;
                        let (place, size) = (laid.place.size(), laid.size);
                        if size.x > place.x || size.y > place.y {
                            let text = laid.text;
                            wrong.insert(format!("{tall} {tab:?} {size} in {place}: {text}"));
                        }
                    }
                }
            }
        }
        assert!(measured > 900, "{measured}");
        let wrong: Vec<String> = wrong.into_iter().collect();
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn the_page_video_has_the_settings_of_the_picture() {
        let mut dialog = Dialog::new(OptionsTab::Video);
        let choose = |dialog: &mut Dialog, [_, [x, y, w, h]]: [[f32; 4]; 2], row: usize| {
            dialog.click_page(x + w * 0.5, y + h * 0.4);
            dialog.click_page(x + w * 0.3, y + h + 1.0 + 22.0 * row as f32 + 9.0);
        };
        let shown = |dialog: &mut Dialog, cvar: &str| {
            let draft = dialog.opts.draft_mut().unwrap();
            draft.get_str(cvar).to_string()
        };
        // A build without them does not show the lists.
        dialog.opts.features.upscaling = false;
        dialog.opts.features.rays = false;
        choose(&mut dialog, pages::UPSCALING, 2);
        choose(&mut dialog, pages::RAYS, 1);
        assert_eq!(shown(&mut dialog, "r_fsr"), "0");
        assert_eq!(shown(&mut dialog, "r_rtx"), "0");

        dialog.opts.features.upscaling = true;
        dialog.opts.features.rays = true;
        choose(&mut dialog, pages::PICTURE, 2);
        choose(&mut dialog, pages::TEXTURES, 2);
        choose(&mut dialog, pages::UPSCALING, 2);
        choose(&mut dialog, pages::RAYS, 1);
        for (cvar, value) in [
            ("vid_aspect_mode", "4:3_bars"),
            ("gl_texturemode", "GL_NEAREST"),
            ("r_prefertexturefiltering", "0"),
            ("r_fsr", "1"),
            ("r_fsr_quality", "1"),
            ("r_rtx", "1"),
            ("r_rtx_reflections", "0"),
        ] {
            assert_eq!(shown(&mut dialog, cvar), value, "{cvar}");
        }

        // Detail textures and the rays are off where the machine has none.
        let [x, y, ..] = pages::DETAIL;
        for on in ["0", "1"] {
            let draft = dialog.opts.draft_mut().unwrap();
            draft.set("r_detailtexturessupported", on);
            dialog.click_page(x + 8.0, y + 12.0);
            assert_eq!(shown(&mut dialog, "r_detailtextures"), on);
        }
        dialog.opts.set_rtx_capability(false, None);
        choose(&mut dialog, pages::RAYS, 0);
        assert_eq!(shown(&mut dialog, "r_rtx"), "1");
    }

    #[test]
    fn the_picture_is_smoothed_and_limited_by_the_page_video() {
        let mut dialog = Dialog::new(OptionsTab::Video);
        let choose = |dialog: &mut Dialog, [_, [x, y, w, h]]: [[f32; 4]; 2], row: usize| {
            dialog.click_page(x + w * 0.5, y + h * 0.4);
            dialog.click_page(x + w * 0.3, y + h + 1.0 + 22.0 * row as f32 + 9.0);
        };
        let shown = |dialog: &mut Dialog| {
            let draft = dialog.opts.draft_mut().unwrap();
            ["gl_ansio", "gl_msaa", "fps_max", "fps_override"]
                .map(|cvar| draft.get_str(cvar).to_string())
        };
        assert_eq!(shown(&mut dialog), ["16", "4", "100", "0"]);
        choose(&mut dialog, pages::SLANTED, 2);
        // The second line of this list lies over the check box of the clock, which gets no click.
        choose(&mut dialog, pages::EDGES, 0);
        assert_eq!(shown(&mut dialog), ["4", "1", "100", "0"]);
        choose(&mut dialog, pages::EDGES, 1);
        assert_eq!(shown(&mut dialog), ["4", "4", "100", "0"]);
        let draft = dialog.opts.draft_mut().unwrap();
        assert_eq!(draft.get_str("cl_cmd_100hz"), "1");
        choose(&mut dialog, pages::EDGES, 0);
        // The first line is "No limit". A wish has `fps_override` too, 100 not to be the pair in
        // the files of the original.
        choose(&mut dialog, pages::LIMIT, 1);
        assert_eq!(shown(&mut dialog), ["4", "1", "60", "1"]);
        choose(&mut dialog, pages::LIMIT, 3);
        assert_eq!(shown(&mut dialog), ["4", "1", "100", "1"]);
        choose(&mut dialog, pages::LIMIT, 0);
        assert_eq!(shown(&mut dialog), ["4", "1", "100", "0"]);

        // With the movement of the original its limits hold: there is always one.
        let [x, y, ..] = pages::EVEN;
        dialog.click_page(x + 8.0, y + 12.0);
        let draft = dialog.opts.draft_mut().unwrap();
        assert_eq!(draft.get_str("cl_cmd_100hz"), "0");
        choose(&mut dialog, pages::LIMIT, 0);
        assert_eq!(shown(&mut dialog), ["4", "1", "60", "1"]);
        choose(&mut dialog, pages::LIMIT, 2);
        assert_eq!(shown(&mut dialog), ["4", "1", "100", "0"]);

        // Without the trilinear filter there is no anisotropic one, and rays have no samples.
        let draft = dialog.opts.draft_mut().unwrap();
        draft.set("gl_texturemode", "GL_LINEAR");
        draft.set("r_rtx", "1");
        dialog.opts.features.rays = true;
        choose(&mut dialog, pages::SLANTED, 4);
        // The list stays closed: the click on its second line reaches the check box below it.
        choose(&mut dialog, pages::EDGES, 1);
        assert_eq!(shown(&mut dialog), ["4", "1", "100", "0"]);
        let draft = dialog.opts.draft_mut().unwrap();
        assert_eq!(draft.get_str("cl_cmd_100hz"), "1");
        dialog.click_page(x + 8.0, y + 12.0);

        // The game has them only after Apply.
        assert_eq!(dialog.cvars.get_str("gl_msaa"), "4");
        dialog.opts.apply_changes(&mut dialog.cvars);
        assert_eq!(dialog.cvars.get_str("gl_msaa"), "1");
        assert_eq!(dialog.cvars.get_str("gl_ansio"), "4");
        assert_eq!(dialog.cvars.get_str("cl_cmd_100hz"), "0");
    }

    /// Volume of the suit, echo, zoom: the original has no control for them.
    #[test]
    fn the_settings_of_sound_and_aim_are_on_their_pages() {
        let moving = "cl_dynamiccrosshair";
        for (tab, browser, [x, y], cvar) in [
            (OptionsTab::Audio, true, [400.0, 172.0], "suitvolume"),
            (OptionsTab::Audio, true, [50.0, 276.0], "room_off"),
            (OptionsTab::Audio, false, [50.0, 216.0], "room_off"),
            (
                OptionsTab::Mouse,
                false,
                [290.0, 308.0],
                "zoom_sensitivity_ratio",
            ),
            (OptionsTab::Multiplayer, false, [290.0, 224.0], moving),
        ] {
            let mut dialog = Dialog::new(tab);
            dialog.opts.features.browser = browser;
            let before = dialog.cvars.get_f32(cvar);
            dialog.click_page(x, y);
            let after = dialog.opts.draft_mut().unwrap().get_f32(cvar);
            assert!(after != before, "{cvar} {before} {after}");
        }
    }

    /// Only the client in the browser has a sound that `suitvolume` counts for.
    #[test]
    fn the_volume_of_the_suit_is_only_in_the_browser() {
        let mut dialog = Dialog::new(OptionsTab::Audio);
        for x in [60.0, 200.0, 400.0] {
            dialog.click_page(x, 172.0);
        }
        let draft = dialog.opts.draft_mut().unwrap();
        let fresh = CVarRegistry::new_with_defaults();
        assert_eq!(draft.get_str("suitvolume"), fresh.get_str("suitvolume"));
    }

    #[test]
    fn the_star_of_the_original_leads_nowhere_here() {
        for (text, shown) in [
            ("MP3 volume *", "MP3 volume"),
            ("Lautstärke*", "Lautstärke"),
            ("2 * 3", "2 * 3"),
        ] {
            assert_eq!(pages::without_star(text), shown);
        }
    }

    #[test]
    fn every_option_has_a_control() {
        // What a page or a window sets by another control than one with its own name.
        let pages = include_str!("options/pages.rs");
        let own: Vec<&str> = own_pages::cvars().collect();
        let opts = OptionsUi::default();
        let advanced = opts.advanced_cvars();
        let video = ["r_refdll", "width", "height", "fullscreen"];
        // The list "Texture filter" and those of FSR and ray tracing set more than one.
        let lists = [
            "gl_texturemode",
            "r_software_mode",
            "r_prefertexturefiltering",
            "r_fsr",
            "r_fsr_quality",
            "r_rtx",
            "r_rtx_quality",
            "r_rtx_shadows",
            "r_rtx_reflections",
            "r_rtx_gi",
        ];
        // Without a control since the original has none for them.
        let none = ["cl_allowdownload"];
        for cvar in MANAGED_OPTION_CVARS {
            let there = pages.contains(&format!("\"{cvar}\""))
                || own.contains(cvar)
                || advanced.contains(cvar)
                || video.contains(cvar)
                || VIOLENCE_CVARS.contains(cvar)
                || lists.contains(cvar)
                || none.contains(cvar)
                || [LOOPBACK_CVAR, LOW_LATENCY_CVAR].contains(cvar);
            assert!(there, "{cvar}");
        }
    }
}
