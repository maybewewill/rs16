//! The pages the original has too (`COptionsSub*` of GameUI.dll), but for "Keyboard". They are laid
//! out here, not by its files: they have settings it does not know. A name that the original has
//! too comes from its files in the language of the player; every sentence is our own and says what
//! the setting does in this client.

use cs_cvar::CVarRegistry;
use egui::{Color32, Pos2, Rect, Vec2};

use super::own_pages::{Canvas, Number, number};
use super::{
    ASPECT_MODES, ASPECT_NAMES, CROSSHAIR_COLOR_PRESETS, FSR_UPSCALING_PRESETS, GAMMA_SLIDER_MAX,
    GAMMA_SLIDER_MIN, LOOPBACK_CVAR, LOW_LATENCY_CVAR, OptionsRenderCtx, OptionsUi, RESOLUTIONS,
    RTX_PRESETS, SPRAY_COLOR_PRESETS, TEXTURE_STYLES, VIDEO_BACKENDS, VOLUME_SLIDER_MAX,
    VOLUME_SLIDER_MIN, apply_fsr_preset, apply_rtx_preset, apply_texture_style,
    fsr_preset_idx_from_cvars, is_wide, parse_resolution_label, rtx_preset_idx_from_cvars,
    texture_style_idx_from_cvars, without_bmp,
};
use crate::input::{HostState, effective_fps_limit, even_clock_fps_limit};
use crate::render::lighting::TextureFilterMode;
use crate::ui::parse_rgb;
use crate::ui::vgui2::{
    ComboRows, TrackerBorder, TrackerForm, VguiRuntime, VguiUiSound, localized,
    paint_tracker_border,
};

const WHOLE: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

/// The lists show so many rows at once, those of the video page less.
const ROWS: usize = 6;

/// Where the settings stand that the original does not have on its page Video: names and lists.
const fn right(y: f32) -> [[f32; 4]; 2] {
    [[470.0, y, 118.0, 24.0], [590.0, y, 184.0, 24.0]]
}

pub(super) const PICTURE: [[f32; 4]; 2] = right(12.0);
pub(super) const TEXTURES: [[f32; 4]; 2] = right(38.0);
pub(super) const SLANTED: [[f32; 4]; 2] = right(64.0);
pub(super) const EDGES: [[f32; 4]; 2] = right(90.0);
pub(super) const LIMIT: [[f32; 4]; 2] = right(116.0);
pub(super) const EVEN: [f32; 4] = [470.0, 141.0, 304.0, 24.0];
const LIMIT_NOTE: [f32; 4] = [470.0, 165.0, 304.0, 32.0];
pub(super) const DETAIL: [f32; 4] = [590.0, 197.0, 184.0, 24.0];
pub(super) const UPSCALING: [[f32; 4]; 2] = right(222.0);
pub(super) const RAYS: [[f32; 4]; 2] = right(276.0);

/// `gl_ansio`.
const SLANTED_LEVELS: [i32; 5] = [1, 2, 4, 8, 16];

/// The frames a second to choose from.
pub(super) const LIMITS: [u32; 10] = [60, 72, 100, 120, 144, 165, 240, 360, 500, 1000];

/// Numbers with a slider and a field that the original does not have.
const SOFTNESS: Number = number(
    "r_fsr_sharpness",
    "Softness of FSR",
    [
        [470.0, 250.0, 118.0, 22.0],
        [590.0, 250.0, 138.0, 22.0],
        [734.0, 250.0, 40.0, 20.0],
    ],
    [0.0, 2.0],
    2,
);
const SUIT: Number = number(
    "suitvolume",
    "HEV suit / radio volume",
    [
        [40.0, 140.0, 300.0, 24.0],
        [40.0, 162.0, 372.0, 24.0],
        [418.0, 162.0, 42.0, 20.0],
    ],
    [0.0, 1.0],
    2,
);
const ZOOM: Number = number(
    "zoom_sensitivity_ratio",
    "Sensitivity through a scope",
    [
        [34.0, 276.0, 272.0, 24.0],
        [34.0, 298.0, 272.0, 24.0],
        [320.0, 298.0, 48.0, 22.0],
    ],
    [0.2, 3.0],
    2,
);

/// What this build of the client can do.
#[derive(Debug, Clone, Copy)]
pub(super) struct Features {
    /// It runs in a browser.
    pub(super) browser: bool,
    /// `r_fsr` counts.
    pub(super) upscaling: bool,
    /// `r_rtx` counts.
    pub(super) rays: bool,
}

// Another build has other features, or runs in the browser.
#[allow(clippy::derivable_impls)]
impl Default for Features {
    fn default() -> Self {
        Self {
            browser: cfg!(target_arch = "wasm32"),
            upscaling: cfg!(feature = "fsr"),
            rays: cfg!(feature = "rtx"),
        }
    }
}

/// The text of a label whose star led to a note of the original about the sound library it had.
pub(super) fn without_star(text: &str) -> String {
    text.strip_suffix('*').unwrap_or(text).trim_end().into()
}

/// Whether a renderer can be there at all on this system.
fn has_backend(name: &str, features: Features) -> bool {
    match name {
        "auto" => true,
        _ if features.browser => false,
        "dx12" => cfg!(windows),
        "metal" => cfg!(target_vendor = "apple"),
        _ => !cfg!(target_vendor = "apple"),
    }
}

pub(in crate::ui) fn canvas<'a, 'b>(
    ui: &'a mut egui::Ui,
    rt: &'a mut VguiRuntime,
    form: &'a TrackerForm<'b>,
) -> Canvas<'a, 'b> {
    Canvas {
        ui,
        rt,
        tc: &form.tc,
        origin: form.min(),
    }
}

/// The frames a second that a game with these settings draws at most, `None` for no limit. Only the
/// movement with a clock of its own (`even`) goes without one.
fn frame_limit(cvars: &CVarRegistry, even: bool) -> Option<u32> {
    let fps = cvars.get_f32("fps_max");
    let fps = if fps.is_finite() { fps } else { 100.0 };
    let [more, vsync] = ["fps_override", "gl_vsync"].map(|cvar| cvars.get_bool(cvar));
    let limit = if even {
        even_clock_fps_limit(fps, more, 32)?
    } else {
        effective_fps_limit(fps, more, vsync, HostState::Active, 32)
    };
    Some(limit.round() as u32)
}

/// Without `fps_override` the original draws 100 at most, and with vertical sync always 100. `even`:
/// that pair, which its own files hold, is no limit.
fn set_frame_limit(cvars: &mut CVarRegistry, limit: Option<u32>, even: bool) {
    let fps = limit.unwrap_or(100);
    let wish = limit.is_some() && (even || fps != 100);
    cvars.set("fps_max", fps.to_string());
    cvars.set("fps_override", if wish { "1" } else { "0" });
}

/// The sentences of a page.
pub(super) fn notes(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    form: &TrackerForm<'_>,
    notes: &[([f32; 4], &str)],
) {
    let mut on = canvas(ui, rt, form);
    for (place, text) in notes {
        on.note(*place, text);
    }
}

/// A check button that stands for a cvar.
fn toggle(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    form: &TrackerForm<'_>,
    cvars: &mut CVarRegistry,
    (field, token, place): (&str, &str, [f32; 4]),
    cvar: &str,
) -> bool {
    let mut on = cvars.get_bool(cvar);
    let changed = form.check(ui, rt, field, token, place, &mut on, true);
    if changed {
        cvars.set(cvar, if on { "1" } else { "0" });
    }
    changed
}

/// A slider that stands for a cvar (`CCvarSlider`, 0x10022690).
fn slide(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    form: &TrackerForm<'_>,
    cvars: &mut CVarRegistry,
    (field, place, texts): (&str, [f32; 4], [&str; 2]),
    cvar: &str,
    range: [f32; 2],
) {
    let mut value = cvars.get_f32(cvar).clamp(range[0], range[1]);
    if form.slider(ui, rt, field, place, &mut value, range, texts) {
        cvars.set(cvar, format!("{value:.2}"));
    }
}

fn rows(items: &[String], page: usize) -> ComboRows<'_> {
    ComboRows::new(items, page)
}

impl OptionsUi {
    /// `COptionsSubMultiplayer` (vtable 0x1009fe28).
    pub(super) fn show_multiplayer(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) {
        let tc = &form.tc;
        let at = [40.0, 28.0, 150.0, 24.0];
        form.label(ui, rt, "NameLabel", "#GameUI_PlayerName", at);
        let mut name = cvars.get_str("name").to_string();
        let at = [40.0, 52.0, 196.0, 24.0];
        if form.entry(ui, rt, "NameEntry", at, &mut name, false, false) {
            cvars.set("name", name);
        }

        let at = [40.0, 94.0, 200.0, 24.0];
        form.label(ui, rt, "Label2", "#GameUI_SpraypaintImage", at);
        let logo = form.rect("LogoImage", [40.0, 120.0, 64.0, 64.0]);
        ui.painter().rect_filled(logo, 0.0, Color32::BLACK);
        let tint = SPRAY_COLOR_PRESETS
            .get(self.spray_color_idx)
            .map_or(Color32::WHITE, |(_, color)| *color);
        let picture = format!("logos/{}", self.selected_spray);
        if !self.selected_spray.is_empty()
            && let Some(picture) = rt.ensure_scaled_texture(tc.ctx, o.vfs, &picture, logo.size())
        {
            ui.painter().image(picture.id(), logo, WHOLE, tint);
        }

        let names: Vec<String> = if self.spray_logos.is_empty() {
            vec!["lambda".to_string()]
        } else {
            let names = self.spray_logos.iter();
            names.map(|name| without_bmp(name).to_string()).collect()
        };
        let mut spray = (self.spray_logos.iter())
            .position(|logo| *logo == self.selected_spray)
            .unwrap_or(0);
        let at = [112.0, 120.0, 124.0, 24.0];
        if form.combo(
            ui,
            rt,
            "SpraypaintList",
            at,
            &rows(&names, ROWS),
            &mut spray,
        ) && let Some(chosen) = self.spray_logos.get(spray)
        {
            cvars.set("cl_logofile", without_bmp(chosen));
            self.selected_spray.clone_from(chosen);
            self.spray_chosen = true;
        }
        let color_name = |name: &str| localized(o.loc, &format!("#Valve_{name}"), name);
        let colors: Vec<String> = SPRAY_COLOR_PRESETS
            .iter()
            .map(|(name, _)| color_name(name))
            .collect();
        let (at, colors) = ([112.0, 160.0, 124.0, 24.0], rows(&colors, ROWS));
        if form.combo(
            ui,
            rt,
            "SpraypaintColor",
            at,
            &colors,
            &mut self.spray_color_idx,
        ) && let Some((name, _)) = SPRAY_COLOR_PRESETS.get(self.spray_color_idx)
        {
            cvars.set("cl_logocolor", format!("#Valve_{name}"));
            self.spray_chosen = true;
        }
        let at = [281.0, 94.0, 181.0, 24.0];
        form.label(ui, rt, "CrosshairLabel", "#GameUI_CrosshairDescription", at);
        let preview = form.rect("CrosshairImage", [281.0, 120.0, 64.0, 64.0]);
        if let Some(view) = rt.ensure_texture(tc.ctx, o.vfs, "gfx/vgui/crosshair.tga") {
            let p = ui.painter();
            p.image(view.id(), preview, WHOLE, Color32::WHITE);
        } else {
            let sand = Color32::from_rgb(72, 68, 56);
            ui.painter().rect_filled(preview, 0.0, sand);
        }
        let wide = tc.ctx.content_rect().width() as i32;
        paint_crosshair_preview(ui.painter(), preview, cvars, wide);
        paint_tracker_border(ui.painter(), rt, tc, TrackerBorder::Inset, preview, None);

        const SIZES: [(&str, &str, &str); 4] = [
            ("auto", "#GameUI_Auto", "Auto-size"),
            ("small", "#GameUI_Small", "Small"),
            ("medium", "#GameUI_Medium", "Medium"),
            ("large", "#GameUI_Large", "Large"),
        ];
        let names = SIZES.map(|(_, token, name)| localized(o.loc, token, name));
        let size = cvars.get_str("cl_crosshair_size");
        let mut chosen = (SIZES.iter())
            .position(|(value, ..)| value.eq_ignore_ascii_case(size))
            .unwrap_or(0);
        let at = [354.0, 120.0, 108.0, 24.0];
        let names = rows(&names, ROWS);
        if form.combo(ui, rt, "CrosshairSizeComboBox", at, &names, &mut chosen) {
            cvars.set("cl_crosshair_size", SIZES[chosen].0);
        }
        let colors: Vec<String> = CROSSHAIR_COLOR_PRESETS
            .iter()
            .map(|(name, _)| color_name(name))
            .collect();
        let color = cvars.get_str("cl_crosshair_color");
        let mut chosen = (CROSSHAIR_COLOR_PRESETS.iter())
            .position(|(_, value)| *value == color)
            .unwrap_or(0);
        let at = [354.0, 160.0, 108.0, 24.0];
        let colors = rows(&colors, ROWS);
        if form.combo(ui, rt, "CrosshairColorComboBox", at, &colors, &mut chosen) {
            cvars.set("cl_crosshair_color", CROSSHAIR_COLOR_PRESETS[chosen].1);
        }
        let check = (
            "CrosshairTranslucencyCheckbox",
            "#GameUI_Translucent",
            [281.0, 188.0, 181.0, 24.0],
        );
        toggle(ui, rt, form, cvars, check, "cl_crosshair_translucent");
        let check = ("dynamic", "Dynamic crosshair", [281.0, 212.0, 181.0, 24.0]);
        toggle(ui, rt, form, cvars, check, "cl_dynamiccrosshair");

        let at = [40.0, 260.0, 120.0, 24.0];
        if form.button(ui, rt, "Advanced", "#GameUI_AdvancedEllipsis", at, true) {
            self.open_advanced(cvars);
            rt.push_ui_sound(VguiUiSound::DialogOpen);
        }
        let texts = [
            (
                [40.0, 190.0, 220.0, 64.0],
                "What you spray on walls. A server gets a new picture when its next map starts.",
            ),
            (
                [490.0, 120.0, 284.0, 68.0],
                "This is the crosshair of the original. You can make one of your own on the page \
                 Crosshair; while that one is on, this one is not drawn.",
            ),
            (
                [490.0, 214.0, 284.0, 34.0],
                "Opens while you run, jump and fire.",
            ),
            (
                [172.0, 264.0, 602.0, 20.0],
                "Weapon hand, fast weapon switch, corpses and more.",
            ),
        ];
        notes(ui, rt, form, &texts);
    }

    /// `COptionsSubAudio` (0x10032230).
    pub(super) fn show_audio(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) {
        let at = [42.0, 14.0, 160.0, 24.0];
        form.label(ui, rt, "sfx label", "#GameUI_SoundEffectVolume", at);
        let slider = ("SFX Slider", [40.0, 37.0, 420.0, 36.0], [" ", " "]);
        let range = [VOLUME_SLIDER_MIN, VOLUME_SLIDER_MAX];
        slide(ui, rt, form, cvars, slider, "volume", range);
        let at = [40.0, 76.0, 140.0, 24.0];
        let text = without_star(&localized(o.loc, "#GameUI_MP3Volume", "MP3 volume"));
        form.label_with(ui, rt, "mp3 label", &text, at);
        let slider = ("MP3 Volume", [40.0, 98.0, 420.0, 36.0], [" ", " "]);
        slide(ui, rt, form, cvars, slider, "mp3volume", [0.0, 1.0]);

        // Only the client in the browser has a sound of its own for the suit. Without the slider
        // the rest moves up.
        let browser = self.features.browser;
        if browser {
            self.own.number(&mut canvas(ui, rt, form), cvars, &SUIT);
        }
        let below = if browser { 0.0 } else { 60.0 };

        let at = [40.0, 200.0 - below, 179.0, 24.0];
        form.label(ui, rt, "Label1", "#GameUI_SoundQuality", at);
        let names = [("#GameUI_High", "High"), ("#GameUI_Low", "Low")];
        let names = names.map(|(token, name)| localized(o.loc, token, name));
        let mut chosen = usize::from(!cvars.get_bool("hisound"));
        let at = [40.0, 226.0 - below, 180.0, 24.0];
        let names = rows(&names, ROWS);
        if form.combo(ui, rt, "Sound Quality", at, &names, &mut chosen) {
            cvars.set("hisound", if chosen == 0 { "1" } else { "0" });
        }
        let at = [40.0, 264.0 - below, 300.0, 24.0];
        let check = ("room", "No echo in rooms", at);
        toggle(ui, rt, form, cvars, check, "room_off");

        let texts = [
            (
                [490.0, 40.0, 284.0, 34.0],
                "Shots, steps and all other sounds of the game, but not music and voices.",
            ),
            (
                [490.0, 100.0, 284.0, 34.0],
                if browser {
                    "Music of the menu and of maps. Your browser plays the MP3 files."
                } else {
                    "Music of the menu and of maps, played by the free libraries rodio and \
                     Symphonia."
                },
            ),
            (
                [490.0, 226.0 - below, 284.0, 34.0],
                "High plays the sounds at 22 kHz, Low at 11 kHz and duller.",
            ),
            (
                [490.0, 266.0 - below, 284.0, 34.0],
                "Leaves out the echo that maps give to halls and tunnels.",
            ),
        ];
        notes(ui, rt, form, &texts);
        if browser {
            let text = "The voice of the command \"speak\".";
            notes(ui, rt, form, &[([490.0, 162.0, 284.0, 34.0], text)]);
        }
    }

    /// `COptionsSubVideo` (0x10037ed0). Its box of the renderer has those of this system.
    pub(super) fn show_video(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) {
        let at = [40.0, 16.0, 80.0, 24.0];
        form.label(ui, rt, "Label2", "#GameUI_Renderer", at);
        let there: Vec<usize> = (0..VIDEO_BACKENDS.len())
            .filter(|i| *i == self.backend_idx || has_backend(VIDEO_BACKENDS[*i].0, self.features))
            .collect();
        let name = |i: &usize| match VIDEO_BACKENDS[*i] {
            ("auto", name) if !self.gpu_backend.is_empty() => {
                format!("{name} ({})", self.gpu_backend)
            }
            (_, name) => name.to_string(),
        };
        let names: Vec<String> = there.iter().map(name).collect();
        let mut chosen = there.iter().position(|i| *i == self.backend_idx);
        let chosen = chosen.get_or_insert(0);
        let at = [140.0, 16.0, 180.0, 24.0];
        if form.combo(ui, rt, "Renderer", at, &rows(&names, ROWS), chosen) {
            self.backend_idx = there[*chosen];
        }

        let at = [40.0, 50.0, 80.0, 24.0];
        form.label(ui, rt, "Label1", "#GameUI_Resolution", at);
        let own = (self.selected_res_w, self.selected_res_h);
        let mut sizes: Vec<(u32, u32)> = if self.video_modes.is_empty() {
            RESOLUTIONS.to_vec()
        } else {
            self.video_modes.clone()
        };
        if !sizes.contains(&own) {
            sizes.push(own);
            sizes.sort_unstable();
        }
        sizes.retain(|size| is_wide(*size) == self.wide_modes);
        let names: Vec<String> = sizes.iter().map(|(w, h)| format!("{w} x {h}")).collect();
        let mut chosen = sizes.iter().position(|size| *size == own).unwrap_or(0);
        let at = [140.0, 50.0, 180.0, 24.0];
        if form.combo(ui, rt, "Resolution", at, &rows(&names, ROWS), &mut chosen)
            && let Some((w, h)) = parse_resolution_label(&names[chosen])
        {
            (self.selected_res_w, self.selected_res_h) = (w, h);
        }

        let at = [40.0, 84.0, 80.0, 24.0];
        form.label(ui, rt, "Label4", "#GameUI_DisplayMode", at);
        let names = ASPECT_NAMES.map(|(token, name)| localized(o.loc, token, name));
        let mut wide = usize::from(self.wide_modes);
        let at = [140.0, 84.0, 180.0, 24.0];
        if form.combo(ui, rt, "AspectRatio", at, &rows(&names, 2), &mut wide) {
            self.turn_modes(wide == 1);
        }

        let at = [140.0, 116.0, 200.0, 24.0];
        let token = "#GameUI_Windowed";
        form.check(ui, rt, "Windowed", token, at, &mut self.windowed, true);
        let checks = [
            (
                "WidescreenFOV",
                "#GameUI_WidescreenFOV",
                140.0,
                "gl_widescreen_yfov",
            ),
            ("VSync", "#GameUI_VSync", 164.0, "gl_vsync"),
            (
                "UseShaders",
                "Shaders (always on, this changes nothing)",
                188.0,
                "gl_use_shaders",
            ),
        ];
        for (field, token, y, cvar) in checks {
            let check = (field, token, [140.0, y, 310.0, 24.0]);
            toggle(ui, rt, form, cvars, check, cvar);
        }

        let at = [40.0, 222.0, 80.0, 24.0];
        form.label(ui, rt, "brightness label", "#GameUI_Brightness", at);
        let slider = ("Brightness", [140.0, 222.0, 300.0, 36.0], ["Dark", "Light"]);
        slide(ui, rt, form, cvars, slider, "brightness", [0.0, 2.0]);
        let at = [40.0, 264.0, 80.0, 24.0];
        form.label(ui, rt, "Gamma label", "#GameUI_Gamma", at);
        let slider = ("Gamma", [140.0, 264.0, 300.0, 36.0], ["Low", "High"]);
        let range = [GAMMA_SLIDER_MIN, GAMMA_SLIDER_MAX];
        slide(ui, rt, form, cvars, slider, "gamma", range);

        self.show_picture(ui, rt, form, cvars);

        let card = match (self.gpu_adapter.as_str(), self.gpu_backend.as_str()) {
            ("", _) => String::new(),
            (adapter, "") => format!("Graphics card: {adapter}"),
            (adapter, backend) => format!("Graphics card: {adapter} ({backend})"),
        };
        let at = if self.features.browser {
            "The browser chooses the renderer, the size and the display mode. All else counts \
             after OK or Apply."
        } else {
            "Everything counts after OK or Apply, without a restart. A new renderer loads the \
             map again."
        };
        let texts = [
            ([40.0, 304.0, 734.0, 18.0], card.as_str()),
            ([40.0, 324.0, 734.0, 18.0], at),
        ];
        notes(ui, rt, form, &texts);
    }

    /// The right half of the page Video.
    fn show_picture(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
    ) {
        let names =
            |names: Vec<&str>| -> Vec<String> { names.into_iter().map(String::from).collect() };
        let mode = cvars.get_str("vid_aspect_mode");
        let mode = ASPECT_MODES.iter().position(|(value, _)| *value == mode);
        let (mut at, shapes) = (
            mode.unwrap_or(0),
            ASPECT_MODES.iter().map(|(_, name)| *name),
        );
        let shapes = names(shapes.collect());
        let mut on = canvas(ui, rt, form);
        if on.list("picture", PICTURE, "Picture", &shapes, &mut at, true) {
            cvars.set("vid_aspect_mode", ASPECT_MODES[at].0);
        }
        let mut at = texture_style_idx_from_cvars(cvars);
        let styles = names(TEXTURE_STYLES.iter().map(|(.., name)| *name).collect());
        if on.list(
            "textures",
            TEXTURES,
            "Texture filter",
            &styles,
            &mut at,
            true,
        ) {
            apply_texture_style(cvars, at);
        }
        let level = cvars.get_i32("gl_ansio").clamp(1, 16);
        let at = SLANTED_LEVELS.iter().rposition(|known| *known <= level);
        let mode = TextureFilterMode::parse(cvars.get_str("gl_texturemode"));
        // The other texture filters have none.
        let there = mode.anisotropy(16) > 1;
        let mut at = if there { at.unwrap_or(0) } else { 0 };
        let levels = names(vec!["Off", "2x", "4x", "8x", "16x"]);
        let text = "Anisotropic filter";
        if on.list("slanted", SLANTED, text, &levels, &mut at, there) {
            cvars.set("gl_ansio", SLANTED_LEVELS[at].to_string());
        }

        // The rays are drawn without it, or always with it when all light is traced.
        let rays = if self.features.rays {
            cvars.get_i32("r_rtx")
        } else {
            0
        };
        let there = rays <= 0;
        let mut at = usize::from(rays >= 3 || there && cvars.get_i32("gl_msaa") >= 4);
        let samples = names(vec!["Off", "4x MSAA"]);
        if on.list("edges", EDGES, "Smooth edges", &samples, &mut at, there) {
            cvars.set("gl_msaa", if at == 1 { "4" } else { "1" });
        }

        on.label(LIMIT[0], "Frames a second");
        // In a browser every frame is a command.
        let browser = self.features.browser;
        let even = !browser && cvars.get_bool("cl_cmd_100hz");
        let limit = frame_limit(cvars, even);
        let mut known: Vec<Option<u32>> = LIMITS.map(Some).to_vec();
        if even {
            known.insert(0, None);
        }
        // A number from the console.
        if let Err(at) = known.binary_search(&limit) {
            known.insert(at, limit);
        }
        let mut at = known.iter().position(|known| *known == limit).unwrap_or(0);
        let name = |limit: &Option<u32>| limit.map_or("No limit".into(), |fps| fps.to_string());
        let limits: Vec<String> = known.iter().map(name).collect();
        if form.combo(ui, rt, "limit", LIMIT[1], &rows(&limits, ROWS), &mut at) {
            set_frame_limit(cvars, known[at], even);
        }
        let text = if browser {
            "At most; the original draws 100. Vertical sync holds it to what your screen shows."
        } else {
            let check = ("even", "Same movement at any frame rate", EVEN);
            toggle(ui, rt, form, cvars, check, "cl_cmd_100hz");
            "You run and jump as in the original at 100 frames a second, however many are drawn."
        };
        notes(ui, rt, form, &[(LIMIT_NOTE, text)]);

        let mut detail = cvars.get_bool("r_detailtextures");
        let there = cvars.get_bool("r_detailtexturessupported");
        let token = "#GameUI_DetailTextures";
        if form.check(ui, rt, "detail", token, DETAIL, &mut detail, there) {
            cvars.set("r_detailtextures", if detail { "1" } else { "0" });
        }

        let mut on = canvas(ui, rt, form);
        if self.features.upscaling {
            let mut at = fsr_preset_idx_from_cvars(cvars);
            let presets = FSR_UPSCALING_PRESETS.iter().map(|(.., name)| *name);
            let presets = names(presets.collect());
            if on.list("upscaling", UPSCALING, "Upscaling", &presets, &mut at, true) {
                apply_fsr_preset(cvars, at);
            }
            self.own.number(&mut on, cvars, &SOFTNESS);
        }
        if self.features.rays {
            let mut at = rtx_preset_idx_from_cvars(cvars);
            let presets = names(RTX_PRESETS.iter().map(|(.., name)| *name).collect());
            let there = self.rtx_supported();
            if on.list("rays", RAYS, "Ray tracing", &presets, &mut at, there) {
                apply_rtx_preset(cvars, at);
            }
            if let Some(reason) = &self.rtx_unavailable_reason {
                let id = ui.make_persistent_id("rays_reason");
                let over = ui.interact(form.at(RAYS[1]), id, egui::Sense::hover());
                over.on_hover_text(reason);
            }
        }
    }

    /// "Normal" lists the sizes of 4:3 and "Widescreen" the others (0x10038bb0). The size stays
    /// if it is among them; else it is the first of them.
    pub(super) fn turn_modes(&mut self, wide: bool) {
        self.wide_modes = wide;
        if is_wide((self.selected_res_w, self.selected_res_h)) == wide {
            return;
        }
        let known = if self.video_modes.is_empty() {
            RESOLUTIONS
        } else {
            &self.video_modes
        };
        if let Some((w, h)) = known.iter().find(|size| is_wide(**size) == wide) {
            (self.selected_res_w, self.selected_res_h) = (*w, *h);
        } else {
            self.wide_modes = !wide;
        }
    }

    /// `COptionsSubMouse` (0x10034f90).
    pub(super) fn show_mouse(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
    ) {
        let mut reversed = cvars.get_f32("m_pitch") < 0.0;
        let (token, at) = ("#GameUI_ReverseMouse", [30.0, 32.0, 160.0, 28.0]);
        if form.check(ui, rt, "ReverseMouse", token, at, &mut reversed, true) {
            let step = cvars.get_f32("m_pitch").abs().max(0.001);
            cvars.set("m_pitch", if reversed { -step } else { step }.to_string());
        }
        let checks = [
            (
                "MouseFilter",
                "#GameUI_MouseFilter",
                [56.0, 28.0],
                "m_filter",
            ),
            ("Auto-Aim", "#GameUI_AutoAim", [80.0, 24.0], "sv_aim"),
            ("RawInput", "#GameUI_RawInput", [104.0, 24.0], "m_rawinput"),
            (
                "LowLatency",
                "#GameUI_LowLatency",
                [128.0, 24.0],
                LOW_LATENCY_CVAR,
            ),
        ];
        for (field, token, [y, h], cvar) in checks {
            let check = (field, token, [30.0, y, 160.0, h]);
            toggle(ui, rt, form, cvars, check, cvar);
        }
        let texts = [
            (
                [208.0, 32.0, 566.0, 24.0],
                "Moving the mouse forward looks down.",
            ),
            (
                [208.0, 56.0, 566.0, 24.0],
                "Takes the middle of the last two movements: smoother, but the view follows later.",
            ),
            (
                [208.0, 80.0, 566.0, 24.0],
                "Changes nothing: no weapon of Counter-Strike aims by itself.",
            ),
            (
                [208.0, 104.0, 566.0, 24.0],
                "Reads the mouse itself, without the pointer speed of the system.",
            ),
            (
                [208.0, 128.0, 566.0, 24.0],
                "Changes nothing: this client never lets more than one picture wait.",
            ),
            (
                [390.0, 222.0, 384.0, 24.0],
                "How far the view turns for a movement of the mouse.",
            ),
            (
                [390.0, 298.0, 384.0, 24.0],
                "The same for zoomed weapons. The original has 1.2.",
            ),
        ];
        notes(ui, rt, form, &texts);

        let at = [34.0, 200.0, 164.0, 24.0];
        form.label(ui, rt, "Label3", "#GameUI_MouseSensitivity", at);
        // The number has a blank before it (0x100354d0).
        let mut value = cvars.get_f32("sensitivity");
        if (value - self.sens_last_val).abs() > 1e-4 || self.sens_text_buf.is_empty() {
            self.sens_last_val = value;
            self.sens_text_buf = format!(" {value:.1}");
        }
        let at = [34.0, 222.0, 272.0, 40.0];
        let texts = ["0.20", "20.00"];
        if form.slider(ui, rt, "Slider", at, &mut value, [0.2, 20.0], texts) {
            cvars.set("sensitivity", format!("{value:.2}"));
            self.sens_last_val = value;
            self.sens_text_buf = format!(" {value:.1}");
        }
        let at = [320.0, 222.0, 48.0, 24.0];
        let typed = &mut self.sens_text_buf;
        if form.entry(ui, rt, "SensitivityLabel", at, typed, false, true)
            && let Ok(value) = typed.trim().parse::<f32>()
        {
            let value = value.clamp(0.1, 20.0);
            cvars.set("sensitivity", format!("{value:.2}"));
            self.sens_last_val = value;
        }
        self.own.number(&mut canvas(ui, rt, form), cvars, &ZOOM);
    }

    /// `COptionsSubVoice` (0x10038e80).
    pub(super) fn show_voice(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) {
        let at = [33.0, 32.0, 300.0, 28.0];
        let check = ("voice_modenable", "#GameUI_EnableVoice", at);
        if toggle(ui, rt, form, cvars, check, "voice_modenable") {
            let on = cvars.get_str("voice_modenable").to_string();
            cvars.set("voice_enable", on);
        }
        let at = [33.0, 66.0, 250.0, 28.0];
        let check = ("MicBoost", "Look for a microphone every time", at);
        toggle(ui, rt, form, cvars, check, "voice_forcemicrecord");

        let at = [42.0, 102.0, 180.0, 24.0];
        form.label(ui, rt, "Microphonelabel", "Boost of quiet voices", at);
        let slider = ("VoiceVolume", [40.0, 122.0, 420.0, 42.0], ["More", "Less"]);
        slide(ui, rt, form, cvars, slider, "voice_avggain", [0.0, 1.0]);
        let at = [40.0, 160.0, 180.0, 24.0];
        let token = "#GameUI_VoiceReceiveVolume";
        let text = without_star(&localized(o.loc, token, "Voice receive volume"));
        form.label_with(ui, rt, "ReceiveLabel", &text, at);
        let slider = ("VoiceReceive", [40.0, 180.0, 420.0, 42.0], [" ", " "]);
        slide(ui, rt, form, cvars, slider, "voice_scale", [0.0, 1.0]);

        let tc = &form.tc;
        let meter = form.rect("MicMeter", [40.0, 226.0, 158.0, 32.0]);
        let testing = cvars.get_bool(LOOPBACK_CVAR);
        if let Some(dead) = rt.ensure_texture(tc.ctx, o.vfs, "resource/mic_meter_dead.tga") {
            ui.painter().image(dead.id(), meter, WHOLE, Color32::WHITE);
        } else {
            ui.painter().rect_filled(meter, 0.0, tc.palette.window_bg);
            paint_tracker_border(ui.painter(), rt, tc, TrackerBorder::Inset, meter, None);
        }
        // Over it the lit bars up to the level of the microphone (0x10039b60).
        if testing
            && let Some(live) = rt.ensure_texture(tc.ctx, o.vfs, "resource/mic_meter_live.tga")
        {
            let bar = tc.t(8.0);
            let level = tc.t(160.0) * self.mic_level.clamp(0.0, 1.0);
            let lit = level.trunc() + bar - tc.t(1.0);
            let mut part = meter;
            part.set_width((lit - lit % bar).min(meter.width()));
            let mut uv = WHOLE;
            uv.max.x = part.width() / meter.width();
            ui.painter().image(live.id(), part, uv, Color32::WHITE);
            tc.ctx.request_repaint();
        }
        let at = [40.0, 258.0, 160.0, 24.0];
        let token = "#GameUI_TestMicrophone";
        if form.button(ui, rt, "TestMicrophone", token, at, true) {
            cvars.set(LOOPBACK_CVAR, if testing { "0" } else { "1" });
        }
        let texts = [
            (
                [300.0, 68.0, 474.0, 24.0],
                "Tries again with every press of the talk key if none was found before.",
            ),
            (
                [490.0, 122.0, 284.0, 34.0],
                "How much louder the quiet parts of what other players say become.",
            ),
            (
                [490.0, 182.0, 284.0, 34.0],
                "How loud you hear other players.",
            ),
            (
                [212.0, 260.0, 562.0, 20.0],
                "Plays your own voice back to you, outside of a game.",
            ),
            (
                [40.0, 306.0, 734.0, 34.0],
                "Your voice goes out as Opus, or as Speex or ADPCM where the server asks for \
                 one of them.",
            ),
        ];
        notes(ui, rt, form, &texts);
    }

    /// `COptionsSubAdvanced` (vtable 0x1009ec64).
    pub(super) fn show_content(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
    ) {
        let mut original = !cvars.get_bool("cl_hd_models");
        let (token, at) = ("#GameUI_OriginalModels", [40.0, 40.0, 280.0, 24.0]);
        if form.check(ui, rt, "OriginalModels", token, at, &mut original, true) {
            cvars.set("cl_hd_models", if original { "0" } else { "1" });
        }
        let mut addons = cvars.get_bool("_cl_addons_folder");
        let (token, at) = ("#GameUI_AddonsFolder", [40.0, 64.0, 280.0, 24.0]);
        if form.check(ui, rt, "AddonsFolder", token, at, &mut addons, true) {
            // Retail GameUI issues `_setaddons_folder %d`.
            cvars.execute_script(&format!("_setaddons_folder {}", i32::from(addons)));
        }
        // A press on it opens the dialog, and only that sets it.
        let mut locked = self.content_locked || self.lock.open;
        let (token, at) = ("#GameUI_ContentLock", [40.0, 152.0, 120.0, 24.0]);
        if form.check(ui, rt, "ContentLockButton", token, at, &mut locked, true) {
            self.open_content_lock();
            rt.push_ui_sound(VguiUiSound::DialogOpen);
        }
        let texts = [
            (
                [340.0, 40.0, 434.0, 24.0],
                "Off takes the models of the folder cstrike_hd, if you have it.",
            ),
            (
                [340.0, 68.0, 434.0, 64.0],
                if self.features.browser {
                    "Changes nothing in the browser."
                } else {
                    "Takes files from the folder cstrike_addon first. Models and textures change \
                     with the next map; sounds and pictures of the HUD that were loaded before \
                     change when you start the game again."
                },
            ),
            (
                [340.0, 152.0, 434.0, 34.0],
                "Hides blood and gibs. It asks for a password, and for the same one to show them \
                 again.",
            ),
        ];
        notes(ui, rt, form, &texts);
    }
}

/// The lines of the preview (0x10037400 and 0x10037e40), as [x, y, w, h] from its middle: they
/// have the length the crosshair has on a screen `wide` pixels wide.
fn crosshair_lines(size: &str, wide: i32) -> [[i32; 4]; 4] {
    let div = match size.to_ascii_lowercase().as_str() {
        "small" => 1024,
        "medium" => 800,
        "large" => 640,
        _ if wide <= 640 => 1024,
        _ if wide >= 1024 => 640,
        _ => 800,
    };
    let (len, gap) = (wide * 9 / div, wide * 5 / div);
    [
        [1 - len - gap, 0, len, 1],
        [gap, 0, len, 1],
        [0, 1 - len - gap, 1, len],
        [0, gap, 1, len],
    ]
}

fn paint_crosshair_preview(p: &egui::Painter, at: Rect, cvars: &CVarRegistry, wide: i32) {
    let (r, g, b) = parse_rgb(cvars.get_str("cl_crosshair_color"));
    let color = if cvars.get_bool("cl_crosshair_translucent") {
        // Added to the picture.
        Color32::from_rgba_premultiplied(r, g, b, 0)
    } else {
        Color32::from_rgb(r, g, b)
    };
    let middle = at.min + (at.size() * 0.5).floor();
    let p = p.with_clip_rect(at.intersect(p.clip_rect()));
    for line in crosshair_lines(cvars.get_str("cl_crosshair_size"), wide) {
        let [x, y, w, h] = line.map(|n| n as f32);
        let line = Rect::from_min_size(middle + Vec2::new(x, y), Vec2::new(w, h));
        p.rect_filled(line, 0.0, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_has_the_lines_of_the_original() {
        // Measured in the original at 1280 pixels: 18 long, 10 from the middle.
        assert_eq!(crosshair_lines("auto", 1280)[1], [10, 0, 18, 1]);
        assert_eq!(crosshair_lines("auto", 1280)[0], [-27, 0, 18, 1]);
        assert_eq!(crosshair_lines("auto", 640)[3], [0, 3, 1, 5]);
        assert_eq!(crosshair_lines("auto", 800)[3], [0, 5, 1, 9]);
        assert_eq!(crosshair_lines("small", 1280)[1], [6, 0, 11, 1]);
        assert_eq!(crosshair_lines("large", 1280)[1], [10, 0, 18, 1]);
    }

    #[test]
    fn the_display_mode_lists_the_sizes_of_its_shape() {
        let mut opts = OptionsUi {
            selected_res_w: 1280,
            selected_res_h: 800,
            wide_modes: true,
            ..OptionsUi::default()
        };
        opts.turn_modes(false);
        assert!(!opts.wide_modes);
        assert_eq!((opts.selected_res_w, opts.selected_res_h), (640, 480));
        // A screen without a size of that shape does not turn.
        opts.video_modes = vec![(640, 480), (800, 600)];
        opts.turn_modes(true);
        assert!(!opts.wide_modes);
    }
}
