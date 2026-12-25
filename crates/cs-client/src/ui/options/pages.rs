//! The pages of the original's options (`COptionsSub*` of GameUI.dll) but for "Keyboard". Each
//! shows what its layout file has, and nothing else: our own settings are on the pages of Extras.

use cs_assets::vgui_res::TextAlignment;
use cs_cvar::CVarRegistry;
use egui::{Color32, Pos2, Rect, Vec2};

use super::{
    ASPECT_NAMES, CROSSHAIR_COLOR_PRESETS, GAMMA_SLIDER_MAX, GAMMA_SLIDER_MIN, LOOPBACK_CVAR,
    LOW_LATENCY_CVAR, OptionsRenderCtx, OptionsUi, RESOLUTIONS, SPRAY_COLOR_PRESETS,
    VIDEO_BACKENDS, VOLUME_SLIDER_MAX, VOLUME_SLIDER_MIN, is_wide, parse_resolution_label,
    without_bmp,
};
use crate::ui::parse_rgb;
use crate::ui::vgui2::{
    ComboRows, TrackerBorder, TrackerForm, VguiRuntime, VguiUiSound, localized,
    paint_tracker_border,
};

const WHOLE: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

/// The lists show so many rows at once, those of the video page less.
const ROWS: usize = 6;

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
        }
        let at = [40.0, 187.0, 230.0, 64.0];
        // The original has this one at the top of its place, unlike every other text of two lines.
        let note = form.text("Label3", "#GameUI_SpraypaintServerNote");
        form.label_aligned(ui, rt, "Label3", &note, at, TextAlignment::NorthWest);

        let at = [40.0, 260.0, 120.0, 24.0];
        if form.button(ui, rt, "Advanced", "#GameUI_AdvancedEllipsis", at, true) {
            self.open_advanced(cvars);
            rt.push_ui_sound(VguiUiSound::DialogOpen);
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
        form.label(ui, rt, "mp3 label", "#GameUI_MP3Volume", at);
        let slider = ("MP3 Volume", [40.0, 98.0, 420.0, 36.0], [" ", " "]);
        slide(ui, rt, form, cvars, slider, "mp3volume", [0.0, 1.0]);

        let at = [40.0, 200.0, 179.0, 24.0];
        form.label(ui, rt, "Label1", "#GameUI_SoundQuality", at);
        let names = [("#GameUI_High", "High"), ("#GameUI_Low", "Low")];
        let names = names.map(|(token, name)| localized(o.loc, token, name));
        let mut chosen = usize::from(!cvars.get_bool("hisound"));
        let at = [40.0, 226.0, 180.0, 24.0];
        let names = rows(&names, ROWS);
        if form.combo(ui, rt, "Sound Quality", at, &names, &mut chosen) {
            cvars.set("hisound", if chosen == 0 { "1" } else { "0" });
        }
        let at = [6.0, 270.0, 480.0, 72.0];
        let note = "* MPEG Layer-3 playback supplied with the Miles Sound System.";
        form.label(ui, rt, "MilesAudioLabel", note, at);
    }

    /// `COptionsSubVideo` (0x10037ed0). Its box of the renderer has ours.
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
        let names: Vec<String> = VIDEO_BACKENDS
            .iter()
            .map(|(value, name)| {
                if *value == "auto" && !self.gpu_backend.is_empty() {
                    format!("Auto ({})", self.gpu_backend)
                } else {
                    (*name).to_string()
                }
            })
            .collect();
        let at = [140.0, 16.0, 180.0, 24.0];
        let names = rows(&names, ROWS);
        form.combo(ui, rt, "Renderer", at, &names, &mut self.backend_idx);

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
                "TextureFiltering",
                "#GameUI_TextureFiltering",
                188.0,
                "r_prefertexturefiltering",
            ),
            ("UseShaders", "#GameUI_UseShaders", 212.0, "gl_use_shaders"),
        ];
        for (field, token, y, cvar) in checks {
            let check = (field, token, [140.0, y, 280.0, 24.0]);
            if toggle(ui, rt, form, cvars, check, cvar) && field == "TextureFiltering" {
                // The engine turns the textures itself when this changes (hw.dll 0x10245a20).
                let on = cvars.get_bool(cvar);
                let mode = if on {
                    "GL_LINEAR_MIPMAP_LINEAR"
                } else {
                    "GL_NEAREST"
                };
                cvars.set("gl_texturemode", mode);
                cvars.set("r_software_mode", "0");
            }
        }

        let at = [40.0, 242.0, 80.0, 24.0];
        form.label(ui, rt, "brightness label", "#GameUI_Brightness", at);
        let slider = ("Brightness", [140.0, 242.0, 300.0, 36.0], ["Dark", "Light"]);
        slide(ui, rt, form, cvars, slider, "brightness", [0.0, 2.0]);
        let at = [40.0, 283.0, 80.0, 24.0];
        form.label(ui, rt, "Gamma label", "#GameUI_Gamma", at);
        let slider = ("Gamma", [140.0, 283.0, 300.0, 36.0], ["Low", "High"]);
        let range = [GAMMA_SLIDER_MIN, GAMMA_SLIDER_MAX];
        slide(ui, rt, form, cvars, slider, "gamma", range);
        let at = [40.0, 315.0, 450.0, 48.0];
        form.label(ui, rt, "Label5", "#GameUI_VideoRestart", at);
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
        for (field, token, y) in [
            ("Reverse Mouse label", "#GameUI_ReverseMouseLabel", 32.0),
            ("MouseFilterLabel", "#GameUI_MouseFilterLabel", 56.0),
            ("AutoaimLabel", "#GameUI_AutoaimLabel", 80.0),
            ("RawInputLabel", "#GameUI_RawInputLabel", 104.0),
            ("LowLatencyLabel", "#GameUI_LowLatencyLabel", 128.0),
        ] {
            form.label(ui, rt, field, token, [208.0, y, 300.0, 24.0]);
        }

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
        let check = ("MicBoost", "#GameUI_BoostMicrophone", at);
        toggle(ui, rt, form, cvars, check, "voice_forcemicrecord");

        let at = [42.0, 102.0, 180.0, 24.0];
        form.label(ui, rt, "Microphonelabel", "#GameUI_VoiceTransmitVolume", at);
        let slider = ("VoiceVolume", [40.0, 122.0, 420.0, 42.0], [" ", " "]);
        slide(ui, rt, form, cvars, slider, "voice_avggain", [0.0, 1.0]);
        let at = [40.0, 160.0, 180.0, 24.0];
        form.label(ui, rt, "ReceiveLabel", "#GameUI_VoiceReceiveVolume", at);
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
        let at = [43.0, 296.0, 400.0, 48.0];
        let note = "* Uses Miles Sound System.";
        form.label(ui, rt, "MilesVoiceLabel", note, at);
    }

    /// `COptionsSubAdvanced` (vtable 0x1009ec64). It hides its box for the detail textures.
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
        let at = [172.0, 124.0, 320.0, 80.0];
        form.label(ui, rt, "ContentlockLabel", "#GameUI_ContentLockLabel", at);
        let at = [32.0, 306.0, 450.0, 60.0];
        form.label(ui, rt, "Label5", "#GameUI_ContentRestart", at);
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
