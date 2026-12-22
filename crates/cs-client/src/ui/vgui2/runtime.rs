//! Declarative VGUI2 `.res` runtime: caches VFS `.res` documents (supporting custom server/mod
//! overrides and reload), resolves dual schemes (`TrackerScheme.res` + `ClientScheme.res`),
//! renders crisp GDI-calibrated scheme fonts (`VguiFontAtlas` + `marlett.ttf`), paints
//! `BackgroundPanel.res`, borders, controls, and emits UI hover/click/release sounds.

use std::collections::{HashMap, HashSet};

use cs_assets::scheme::{LocalizationTable, VguiScheme, load_image_rgba};
use cs_assets::vgui_font::{SchemeFontSet, load_marlett_font};
use cs_assets::vgui_res::{
    ControlKind, TextAlignment, VguiControlSpec, VguiCoord, VguiCoordMode, VguiResDocument,
    resolve_control_rect, resolve_control_rect_mode,
};
use cs_vfs::Vfs;
use egui::{
    Color32, CornerRadius, FontFamily, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Vec2,
    epaint::text::{FontInsert, FontPriority, InsertFontFamily},
};

use crate::ui::vgui_theme::{VguiPalette, paint_vgui_bevel};
use crate::ui::vgui2::controls::{
    TrackerCtx, VguiComboState, VguiControlState, VguiListPanelState, VguiPropertySheetState,
    VguiRichTextState, VguiSliderState, draw_tracker_check_button_rect,
    draw_tracker_combo_box_rect, draw_tracker_list_panel_rect, draw_tracker_rich_text_rect,
    draw_tracker_slider_rect, draw_tracker_text_entry_rect, draw_vgui_image_panel, draw_vgui_panel,
    draw_vgui_progress_bar, draw_vgui_property_sheet,
};
use crate::ui::vgui2::font_atlas::{VguiFontAtlas, VguiTextDrawOpts};
use crate::ui::vgui2::html::{paint_html_doc_vgui, parse_html_doc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VguiSchemeKind {
    Tracker,
    Client,
}

impl VguiSchemeKind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Tracker => "tracker",
            Self::Client => "client",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VguiUiSound {
    Rollover,
    Click,
    Release,
}

impl VguiUiSound {
    pub fn vfs_path(self) -> &'static str {
        match self {
            Self::Rollover => "UI/buttonrollover.wav",
            Self::Click => "UI/buttonclick.wav",
            Self::Release => "UI/buttonclickrelease.wav",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum VguiEvent {
    Command { field: String, command: String },
    ListDoubleClicked { field: String, row: usize },
    TabChanged { field: String, tab: usize },
    ValueChanged { field: String },
}

#[derive(Debug, Clone)]
pub struct VguiLayoutNode {
    pub field_name: String,
    pub control_name: String,
    pub kind: ControlKind,
    pub rect: [f32; 4],
    pub visible: bool,
    pub enabled: bool,
    pub label: String,
    pub command: String,
    pub font: String,
    pub align: TextAlignment,
    pub default_button: bool,
    pub tab_position: i32,
    pub cost: Option<u32>,
    /// `as_restrict` (client.dll `0x10026bd0`): button disabled on `as_*` maps.
    pub as_restrict: bool,
    /// `de_useonly` (client.dll `0x10026bd0`): button disabled on every non-`de_*` map.
    pub de_useonly: bool,
}

/// Install Valve's `resource/marlett.ttf` (if available in VFS) into `egui` as `"marlett"` font family.
pub fn install_marlett_into_egui(ctx: &egui::Context, vfs: &Vfs) -> bool {
    let Some(tt) = load_marlett_font(vfs) else {
        return false;
    };
    ctx.add_font(FontInsert::new(
        "marlett",
        egui::FontData::from_owned(tt.raw_bytes().to_vec()),
        vec![InsertFontFamily {
            family: FontFamily::Name("marlett".into()),
            priority: FontPriority::Highest,
        }],
    ));
    true
}

/// Install `marlett.ttf` plus any custom `.ttf` files declared in `TrackerScheme.res` (`CustomFontFiles`).
pub fn install_scheme_fonts_into_egui(
    ctx: &egui::Context,
    vfs: &Vfs,
    scheme_fonts: &SchemeFontSet,
) -> usize {
    let mut installed = usize::from(install_marlett_into_egui(ctx, vfs));
    for raw_path in &scheme_fonts.custom_font_files {
        let norm = raw_path.replace('\\', "/");
        if norm.to_ascii_lowercase().ends_with("marlett.ttf") {
            continue;
        }
        let bytes = vfs
            .read_bytes(&norm)
            .or_else(|_| vfs.read_bytes(&format!("resource/{norm}")));
        let Ok(data) = bytes else {
            continue;
        };
        if ab_glyph::FontArc::try_from_vec(data.clone()).is_err() {
            continue;
        }
        let font_id = format!("vgui_ttf_{installed}");
        ctx.add_font(FontInsert::new(
            &font_id,
            egui::FontData::from_owned(data),
            vec![InsertFontFamily {
                family: FontFamily::Proportional,
                priority: FontPriority::Highest,
            }],
        ));
        installed += 1;
    }
    installed
}

pub fn resolve_vgui_text_color(spec: &VguiControlSpec, palette: VguiPalette) -> Color32 {
    if !spec.enabled {
        palette.dim_text
    } else if spec.bright_text {
        palette.bright_control_text
    } else if spec.dull_text {
        palette.dim_text
    } else {
        palette.base_text
    }
}

pub fn scheme_color_or(scheme: &VguiScheme, key: &str, fallback: Color32) -> Color32 {
    scheme.resolve_color(key).map_or(fallback, |[r, g, b, a]| {
        Color32::from_rgba_unmultiplied(r, g, b, a)
    })
}

pub fn resolve_client_text_color(spec: &VguiControlSpec, scheme: &VguiScheme) -> Color32 {
    if !spec.enabled {
        scheme_color_or(scheme, "DisabledText1", Color32::from_rgb(80, 48, 0))
    } else if spec.bright_text {
        scheme_color_or(scheme, "BrightControlText", Color32::from_rgb(255, 176, 0))
    } else if spec.dull_text {
        scheme_color_or(
            scheme,
            "LabelDimText",
            Color32::from_rgba_unmultiplied(255, 176, 0, 164),
        )
    } else {
        scheme_color_or(scheme, "ControlText", Color32::from_rgb(255, 176, 0))
    }
}

/// Paint a named `Borders` spec (`ButtonBorder`, `InsetBorder`, `RaisedBorder`, etc.) from `VguiScheme`.
pub fn paint_vgui_border(
    painter: &egui::Painter,
    rect: Rect,
    border_name: &str,
    scheme: &VguiScheme,
) {
    let Some(spec) = scheme.resolve_border(border_name) else {
        return;
    };
    let r = rect.shrink2(Vec2::ZERO);
    for (idx, line) in spec.top.iter().enumerate() {
        let Some([cr, cg, cb, ca]) = scheme.resolve_color(&line.color) else {
            continue;
        };
        let col = Color32::from_rgba_unmultiplied(cr, cg, cb, ca);
        let y = r.top() + idx as f32;
        let x0 = r.left() + line.offset[0] as f32;
        let x1 = r.right() - line.offset[1] as f32;
        if x1 > x0 {
            painter.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(1.0, col));
        }
    }
    for (idx, line) in spec.bottom.iter().enumerate() {
        let Some([cr, cg, cb, ca]) = scheme.resolve_color(&line.color) else {
            continue;
        };
        let col = Color32::from_rgba_unmultiplied(cr, cg, cb, ca);
        let y = r.bottom() - idx as f32;
        let x0 = r.left() + line.offset[0] as f32;
        let x1 = r.right() - line.offset[1] as f32;
        if x1 > x0 {
            painter.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(1.0, col));
        }
    }
    for (idx, line) in spec.left.iter().enumerate() {
        let Some([cr, cg, cb, ca]) = scheme.resolve_color(&line.color) else {
            continue;
        };
        let col = Color32::from_rgba_unmultiplied(cr, cg, cb, ca);
        let x = r.left() + idx as f32;
        let y0 = r.top() + line.offset[0] as f32;
        let y1 = r.bottom() - line.offset[1] as f32;
        if y1 > y0 {
            painter.line_segment([Pos2::new(x, y0), Pos2::new(x, y1)], Stroke::new(1.0, col));
        }
    }
    for (idx, line) in spec.right.iter().enumerate() {
        let Some([cr, cg, cb, ca]) = scheme.resolve_color(&line.color) else {
            continue;
        };
        let col = Color32::from_rgba_unmultiplied(cr, cg, cb, ca);
        let x = r.right() - idx as f32;
        let y0 = r.top() + line.offset[0] as f32;
        let y1 = r.bottom() - line.offset[1] as f32;
        if y1 > y0 {
            painter.line_segment([Pos2::new(x, y0), Pos2::new(x, y1)], Stroke::new(1.0, col));
        }
    }
}

/// Block background pointer/scroll interaction behind modal VGUI2 dialogs.
pub fn modal_backdrop(ctx: &egui::Context, id_salt: &str) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique(id_salt))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let _ = ui.allocate_rect(screen, Sense::click_and_drag());
        });
}

#[derive(Debug, Clone, Copy)]
pub struct TrackerButtonCfg<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub min_size: Vec2,
    pub default_btn: bool,
    pub enabled: bool,
}

/// VGUI2 declarative `.res` layout interpreter + dual-scheme font/asset/sound runtime.
pub struct VguiRuntime {
    docs: HashMap<String, VguiResDocument>,
    missing_docs: HashSet<String>,
    pub scheme_fonts: SchemeFontSet,
    pub tracker_scheme: VguiScheme,
    pub client_scheme: VguiScheme,
    pub font_atlas: VguiFontAtlas,
    pub states: HashMap<String, VguiControlState>,
    textures: HashMap<String, TextureHandle>,
    missing_textures: HashSet<String>,
    brand_panel_logo: Option<Option<TextureHandle>>,
    events: Vec<VguiEvent>,
    ui_sounds: Vec<VguiUiSound>,
    hovered_control: Option<String>,
    pressed_control: Option<String>,
    pub focused_control: Option<String>,
}

impl Default for VguiRuntime {
    fn default() -> Self {
        Self::new()
    }
}

/// A length of a viewport menu in pixels (client.dll 0x10024a60). Retail lays the menu out for the
/// screen height, turns the result back into 640x480 units and scales these to the largest 4:3 area,
/// and cuts to whole numbers each time. So equal gaps in the file differ by a few pixels.
pub fn viewport_units(units: f32, screen: Vec2) -> f32 {
    let (width, height) = (f64::from(screen.x), f64::from(screen.y.max(240.0)));
    let laid_out = (f64::from(units) * height / 480.0).trunc();
    let normalized = (laid_out * 480.0 / height).trunc();
    ((width / 640.0).min(height / 480.0).max(0.5) * normalized).trunc() as f32
}

/// The centred 4:3 area of the retail `ClientScheme` menus (`BackgroundPanel.res`, `MOTD.res`,
/// `TeamMenu.res`, `ClassMenu_*.res`, `Buy*.res`); at 1280x800 it is `107,0 1065x800`.
pub fn client_ui_viewport(screen: Rect) -> Rect {
    let w = viewport_units(640.0, screen.size());
    let h = viewport_units(480.0, screen.size());
    let x = screen.left() + ((screen.width() - w) * 0.5).floor();
    let y = screen.top() + ((screen.height() - h) * 0.5).floor();
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
}

/// The screen a [`client_ui_viewport`] belongs to, or `None` for any other rectangle.
fn viewport_screen(viewport: [f32; 4]) -> Option<Vec2> {
    let [x, y, w, h] = viewport;
    let screen = Vec2::new(2.0 * x + w, 2.0 * y + h);
    // The offsets are halves cut to whole pixels, so the screen can be one pixel larger.
    [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
        .map(|(dx, dy)| screen + Vec2::new(dx, dy))
        .into_iter()
        .find(|&s| {
            let r = client_ui_viewport(Rect::from_min_size(Pos2::ZERO, s));
            [r.left(), r.top(), r.width(), r.height()] == viewport
        })
}

/// `ButtonBorder` and `ButtonDepressedBorder` of `ClientScheme.res`. The right and the bottom line
/// meet in the corner, and on a panel one pixel wide (a `Divider`) left and right are the same line;
/// there the half transparent colour is drawn twice.
pub fn paint_button_border(painter: &egui::Painter, r: Rect, colour: Color32) {
    for (x0, y0, x1, y1) in [
        (r.left(), r.top(), r.left() + 1.0, r.bottom() - 1.0),
        (r.left() + 1.0, r.top(), r.right() - 1.0, r.top() + 1.0),
        (r.right() - 1.0, r.top(), r.right(), r.bottom()),
        (r.left(), r.bottom() - 1.0, r.right(), r.bottom()),
    ] {
        if x1 > x0 && y1 > y0 {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)),
                0.0,
                colour,
            );
        }
    }
}

/// Scale RGBA pixels with a bilinear filter, every channel by itself, clamped at the edges.
pub(crate) fn scale_bilinear(src: &[u8], from: [usize; 2], to: [usize; 2]) -> Vec<u8> {
    let axis = |i: usize, axis: usize| {
        let at = (i as f32 + 0.5) * from[axis] as f32 / to[axis] as f32 - 0.5;
        let last = from[axis] - 1;
        let low = at.floor().max(0.0) as usize;
        (
            low.min(last),
            (low + usize::from(at >= 0.0)).min(last),
            at - at.floor(),
        )
    };
    let mut out = Vec::with_capacity(to[0] * to[1] * 4);
    for y in 0..to[1] {
        let (y0, y1, ty) = axis(y, 1);
        for x in 0..to[0] {
            let (x0, x1, tx) = axis(x, 0);
            for c in 0..4 {
                let at = |x: usize, y: usize| f32::from(src[(y * from[0] + x) * 4 + c]);
                let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
                let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
                out.push((top + (bottom - top) * ty).round() as u8);
            }
        }
    }
    out
}

/// The screen rectangle of a control in its parent's rectangle and authored size.
type ResolveRect<'a> = dyn Fn(&VguiControlSpec, [f32; 4], [f32; 2]) -> [f32; 4] + 'a;

/// Put the plain numbers of a control on the pixels of [`viewport_units`], or with `once` on those
/// of the plain VGUI2 scale.
fn snap_viewport_rect(
    c: &VguiControlSpec,
    parent: [f32; 4],
    rect: [f32; 4],
    screen: Vec2,
    once: bool,
) -> [f32; 4] {
    let place = |coord: &VguiCoord, resolved: f32, from: f32| match coord {
        VguiCoord::Abs(v) if once => from + (*v * screen.y / 480.0).trunc(),
        VguiCoord::Abs(v) => from + viewport_units(*v, screen),
        _ => resolved,
    };
    [
        place(&c.xpos, rect[0], parent[0]),
        place(&c.ypos, rect[1], parent[1]),
        if c.wide_specified {
            place(&c.wide, rect[2], 0.0)
        } else {
            rect[2]
        },
        if c.tall_specified {
            place(&c.tall, rect[3], 0.0)
        } else {
            rect[3]
        },
    ]
}

impl VguiRuntime {
    pub fn new() -> Self {
        Self {
            docs: HashMap::new(),
            missing_docs: HashSet::new(),
            scheme_fonts: SchemeFontSet::default(),
            tracker_scheme: VguiScheme::default(),
            client_scheme: VguiScheme::default(),
            font_atlas: VguiFontAtlas::new(),
            states: HashMap::new(),
            textures: HashMap::new(),
            missing_textures: HashSet::new(),
            brand_panel_logo: None,
            events: Vec::new(),
            ui_sounds: Vec::new(),
            hovered_control: None,
            pressed_control: None,
            focused_control: None,
        }
    }

    pub fn load_scheme_fonts(&mut self, vfs: &Vfs) {
        self.tracker_scheme = VguiScheme::load_tracker(vfs);
        self.client_scheme = VguiScheme::load_client(vfs);
        self.scheme_fonts = self.tracker_scheme.fonts.clone();
        self.font_atlas.clear();
        super::fallback_text::configure(Some(vfs), &self.scheme_fonts);
    }

    pub fn scheme(&self, kind: VguiSchemeKind) -> &VguiScheme {
        match kind {
            VguiSchemeKind::Tracker => &self.tracker_scheme,
            VguiSchemeKind::Client => &self.client_scheme,
        }
    }

    pub fn scheme_fonts(&self, kind: VguiSchemeKind) -> &SchemeFontSet {
        &self.scheme(kind).fonts
    }

    pub fn push_ui_sound(&mut self, sound: VguiUiSound) {
        self.ui_sounds.push(sound);
    }

    pub fn take_ui_sounds(&mut self) -> Vec<VguiUiSound> {
        std::mem::take(&mut self.ui_sounds)
    }

    /// Track hover/press/release edges on an interactive control to emit authentic VGUI2 sounds.
    pub fn track_interactive(&mut self, control_id: &str, resp: &egui::Response) {
        if resp.hovered() {
            if self.hovered_control.as_deref() != Some(control_id) {
                self.hovered_control = Some(control_id.to_string());
                self.ui_sounds.push(VguiUiSound::Rollover);
            }
        } else if self.hovered_control.as_deref() == Some(control_id) {
            self.hovered_control = None;
        }
        if resp.is_pointer_button_down_on() {
            if self.pressed_control.as_deref() != Some(control_id) {
                self.pressed_control = Some(control_id.to_string());
                self.ui_sounds.push(VguiUiSound::Click);
            }
        } else if self.pressed_control.as_deref() == Some(control_id) {
            self.pressed_control = None;
            if resp.hovered() || resp.clicked() {
                self.ui_sounds.push(VguiUiSound::Release);
            }
        } else if resp.clicked() {
            self.ui_sounds.push(VguiUiSound::Click);
        }
    }

    /// Clear cached `.res` layouts (e.g. after mounting server/mod resource packs or GPU backend rebuild).
    pub fn invalidate_cache(&mut self) {
        self.docs.clear();
        self.missing_docs.clear();
        self.textures.clear();
        self.missing_textures.clear();
        self.brand_panel_logo = None;
        self.font_atlas.clear();
        super::fallback_text::clear();
    }

    /// Load or fetch cached `.res` document from VFS (automatically picks up custom server `.res` layers).
    pub fn load_res(&mut self, vfs: &Vfs, path: &str) -> Option<&VguiResDocument> {
        let key = path.replace('\\', "/").to_ascii_lowercase();
        if !self.docs.contains_key(&key) {
            if self.missing_docs.contains(&key) {
                return None;
            }
            let Some(doc) = VguiResDocument::load_from_vfs(vfs, &key) else {
                self.missing_docs.insert(key);
                return None;
            };
            self.docs.insert(key.clone(), doc);
        }
        self.docs.get(&key)
    }

    pub fn insert_res(&mut self, path: &str, text: &str) {
        let key = path.replace('\\', "/").to_ascii_lowercase();
        self.missing_docs.remove(&key);
        let doc = VguiResDocument::parse(&key, text);
        self.docs.insert(key, doc);
    }

    pub fn doc(&self, doc_path: &str) -> Option<&VguiResDocument> {
        let key = doc_path.replace('\\', "/").to_ascii_lowercase();
        self.docs.get(&key)
    }

    /// Infer preferred window dimensions `[width, height]` from the root `Frame`/`Panel` or control extents in `.res`.
    pub fn doc_window_size(&self, doc_path: &str, fallback: [f32; 2]) -> [f32; 2] {
        let Some(doc) = self.doc(doc_path) else {
            return fallback;
        };
        if let Some(root) = doc
            .controls
            .iter()
            .find(|c| matches!(c.kind, ControlKind::Frame))
        {
            let w = match root.wide {
                cs_assets::vgui_res::VguiCoord::Abs(v) if v >= 180.0 => v,
                _ => fallback[0],
            };
            let h = match root.tall {
                cs_assets::vgui_res::VguiCoord::Abs(v) if v >= 96.0 => v,
                _ => fallback[1],
            };
            return [w.clamp(220.0, 960.0), h.clamp(96.0, 720.0)];
        }
        let mut max_w = 0.0f32;
        let mut max_h = 0.0f32;
        for c in &doc.controls {
            let r = resolve_control_rect(c, [0.0, 0.0, fallback[0], fallback[1]], 640.0, 480.0);
            max_w = max_w.max(r[0] + r[2]);
            max_h = max_h.max(r[1] + r[3]);
        }
        if max_w >= 180.0 && max_h >= 96.0 {
            [
                max_w.max(fallback[0] * 0.75).clamp(220.0, 960.0),
                max_h.max(fallback[1] * 0.75).clamp(96.0, 720.0),
            ]
        } else {
            fallback
        }
    }

    /// Look up a named control's resolved rectangle inside `viewport` from a loaded `.res` document.
    pub fn doc_control_rect(
        &self,
        doc_path: &str,
        field: &str,
        viewport: [f32; 4],
    ) -> Option<[f32; 4]> {
        let nodes =
            self.compute_layout_mode(doc_path, viewport, VguiCoordMode::Proportional640, None);
        nodes
            .into_iter()
            .find(|n| n.field_name.eq_ignore_ascii_case(field))
            .map(|n| n.rect)
    }

    /// Resolve a named control's localized label from a loaded `.res` document.
    pub fn doc_label(
        &self,
        doc_path: &str,
        field: &str,
        loc: Option<&LocalizationTable>,
    ) -> Option<String> {
        let spec = self.doc(doc_path)?.find(field)?;
        if spec.label_text.is_empty() {
            return None;
        }
        let resolved = loc.map_or(spec.label_text.as_str(), |l| l.resolve(&spec.label_text));
        (!resolved.starts_with('#') && !resolved.is_empty()).then(|| resolved.to_string())
    }

    pub fn set_state(&mut self, field: &str, state: VguiControlState) {
        self.states.insert(field.to_ascii_lowercase(), state);
    }

    pub fn get_state(&self, field: &str) -> Option<&VguiControlState> {
        self.states.get(&field.to_ascii_lowercase())
    }

    pub fn get_state_mut(&mut self, field: &str) -> Option<&mut VguiControlState> {
        self.states.get_mut(&field.to_ascii_lowercase())
    }

    pub fn take_events(&mut self) -> Vec<VguiEvent> {
        std::mem::take(&mut self.events)
    }

    /// Deterministic headless event API for automated tests & keyboard shortcuts.
    pub fn trigger_button(&mut self, doc_path: &str, field: &str) -> Option<String> {
        let key = doc_path.replace('\\', "/").to_ascii_lowercase();
        let doc = self.docs.get(&key)?;
        let spec = doc.find(field)?;
        if !spec.visible || !spec.enabled {
            return None;
        }
        let cmd = spec.command.clone();
        self.ui_sounds.push(VguiUiSound::Click);
        self.events.push(VguiEvent::Command {
            field: spec.field_name.clone(),
            command: cmd.clone(),
        });
        Some(cmd)
    }

    pub fn sort_list(&mut self, field: &str, col: usize) -> bool {
        let Some(VguiControlState::List(list)) = self.get_state_mut(field) else {
            return false;
        };
        list.sort_by(col);
        true
    }

    pub fn select_tab(&mut self, field: &str, tab: usize) -> bool {
        let Some(VguiControlState::PropertySheet(ps)) = self.get_state_mut(field) else {
            return false;
        };
        if tab < ps.tabs.len() {
            ps.active_tab = tab;
            self.events.push(VguiEvent::TabChanged {
                field: field.to_string(),
                tab,
            });
            true
        } else {
            false
        }
    }

    pub fn set_text_entry(&mut self, field: &str, text: String) {
        self.set_state(field, VguiControlState::Text(text));
        self.events.push(VguiEvent::ValueChanged {
            field: field.to_string(),
        });
    }

    pub fn toggle_check(&mut self, field: &str) -> bool {
        let next = match self.get_state(field) {
            Some(VguiControlState::Check(cur)) => !cur,
            _ => true,
        };
        self.set_state(field, VguiControlState::Check(next));
        self.ui_sounds.push(VguiUiSound::Click);
        self.events.push(VguiEvent::ValueChanged {
            field: field.to_string(),
        });
        next
    }

    pub fn set_slider(&mut self, field: &str, value: f32) {
        let key = field.to_ascii_lowercase();
        match self.states.get_mut(&key) {
            Some(VguiControlState::Slider(s)) => {
                s.value = value.clamp(s.min, s.max);
            }
            _ => {
                self.states.insert(
                    key,
                    VguiControlState::Slider(VguiSliderState {
                        value,
                        min: 0.0,
                        max: 1.0,
                    }),
                );
            }
        }
        self.events.push(VguiEvent::ValueChanged {
            field: field.to_string(),
        });
    }

    pub fn select_combo(&mut self, field: &str, idx: usize) -> bool {
        let Some(VguiControlState::Combo(cb)) = self.get_state_mut(field) else {
            return false;
        };
        if idx < cb.items.len() {
            cb.selected = idx;
            self.ui_sounds.push(VguiUiSound::Click);
            self.events.push(VguiEvent::ValueChanged {
                field: field.to_string(),
            });
            true
        } else {
            false
        }
    }

    pub fn ensure_texture(
        &mut self,
        ctx: &egui::Context,
        vfs: Option<&Vfs>,
        rel_path: &str,
    ) -> Option<TextureHandle> {
        let norm = rel_path.replace('\\', "/");
        if norm.is_empty() {
            return None;
        }
        if let Some(tex) = self.textures.get(&norm) {
            return Some(tex.clone());
        }
        let vfs = vfs?;
        if self.missing_textures.contains(&norm) {
            return None;
        }
        let Ok(img) = load_image_rgba(vfs, &norm)
            .or_else(|_| load_image_rgba(vfs, &format!("{norm}.tga")))
            .or_else(|_| load_image_rgba(vfs, &format!("{norm}.bmp")))
            .or_else(|_| load_image_rgba(vfs, &format!("{norm}.png")))
        else {
            self.missing_textures.insert(norm);
            return None;
        };
        let col = egui::ColorImage::from_rgba_unmultiplied(
            [img.width as usize, img.height as usize],
            &img.rgba,
        );
        let filter = ui_texture_options(img.width as usize, img.height as usize);
        let tex = ctx.load_texture(format!("vgui_{norm}"), col, filter);
        self.textures.insert(norm, tex.clone());
        Some(tex)
    }

    /// The picture at `rel_path` scaled to whole pixels, to be drawn 1:1. Retail draws straight
    /// alpha with a bilinear filter, so colour and alpha are filtered apart from each other;
    /// egui's premultiplied textures would make the edges brighter.
    pub fn ensure_scaled_texture(
        &mut self,
        ctx: &egui::Context,
        vfs: Option<&Vfs>,
        rel_path: &str,
        size: Vec2,
    ) -> Option<TextureHandle> {
        let (w, h) = (size.x.round() as usize, size.y.round() as usize);
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        let norm = rel_path.replace('\\', "/");
        let key = format!("{norm}@{w}x{h}");
        if let Some(tex) = self.textures.get(&key) {
            return Some(tex.clone());
        }
        let vfs = vfs?;
        if self.missing_textures.contains(&norm) {
            return None;
        }
        let Some(img) = ["", ".tga", ".bmp", ".png"]
            .iter()
            .find_map(|ext| load_image_rgba(vfs, &format!("{norm}{ext}")).ok())
        else {
            self.missing_textures.insert(norm);
            return None;
        };
        let source = [img.width as usize, img.height as usize];
        let pixels = scale_bilinear(&img.rgba, source, [w, h]);
        let col = egui::ColorImage::from_rgba_unmultiplied([w, h], &pixels);
        let tex = ctx.load_texture(format!("vgui_{key}"), col, egui::TextureOptions::NEAREST);
        self.textures.insert(key, tex.clone());
        Some(tex)
    }

    /// Compute flattened resolved layout nodes for a `.res` file inside `viewport` (`640x480` base).
    pub fn compute_layout(
        &self,
        doc_path: &str,
        viewport: [f32; 4],
        loc: Option<&LocalizationTable>,
    ) -> Vec<VguiLayoutNode> {
        self.compute_layout_mode(doc_path, viewport, VguiCoordMode::Proportional640, loc)
    }

    /// Compute flattened layout nodes using explicit `VguiCoordMode` and `root_frame_index()` nesting.
    pub fn compute_layout_mode(
        &self,
        doc_path: &str,
        viewport: [f32; 4],
        mode: VguiCoordMode,
        loc: Option<&LocalizationTable>,
    ) -> Vec<VguiLayoutNode> {
        let key = doc_path.replace('\\', "/").to_ascii_lowercase();
        let Some(doc) = self.docs.get(&key) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let screen = (mode == VguiCoordMode::Proportional640)
            .then(|| viewport_screen(viewport))
            .flatten();
        // The buy pages are laid out by the viewport; these load their file themselves.
        let once = [
            "teammenu.res",
            "classmenu_ct.res",
            "classmenu_ter.res",
            "motd.res",
        ]
        .iter()
        .any(|name| key.ends_with(name));
        let resolve = |c: &VguiControlSpec, parent: [f32; 4], orig: [f32; 2]| {
            let rect = resolve_control_rect_mode(c, parent, mode, orig);
            screen.map_or(rect, |s| snap_viewport_rect(c, parent, rect, s, once))
        };
        let push_node = |c: &VguiControlSpec, rect: [f32; 4], out: &mut Vec<VguiLayoutNode>| {
            let label = match loc {
                Some(l) if c.label_text.contains('#') => l.resolve_inline(&c.label_text, None),
                _ => c.label_text.clone(),
            };
            out.push(VguiLayoutNode {
                field_name: c.field_name.clone(),
                control_name: c.control_name.clone(),
                kind: c.kind,
                rect,
                visible: c.visible,
                enabled: c.enabled,
                label,
                command: c.command.clone(),
                font: c.font.clone(),
                align: c.text_alignment,
                default_button: c.default_button,
                tab_position: c.tab_position,
                cost: c.cost,
                as_restrict: c.as_restrict,
                de_useonly: c.de_useonly,
            });
        };
        let walk_children = |children: &[VguiControlSpec],
                             parent: [f32; 4],
                             orig_parent: [f32; 2],
                             out: &mut Vec<VguiLayoutNode>| {
            fn walk(
                controls: &[VguiControlSpec],
                parent: [f32; 4],
                resolve: &ResolveRect<'_>,
                orig_parent: [f32; 2],
                loc: Option<&LocalizationTable>,
                out: &mut Vec<VguiLayoutNode>,
            ) {
                for c in controls {
                    let rect = resolve(c, parent, orig_parent);
                    let label = match loc {
                        Some(l) if c.label_text.contains('#') => {
                            l.resolve_inline(&c.label_text, None)
                        }
                        _ => c.label_text.clone(),
                    };
                    out.push(VguiLayoutNode {
                        field_name: c.field_name.clone(),
                        control_name: c.control_name.clone(),
                        kind: c.kind,
                        rect,
                        visible: c.visible,
                        enabled: c.enabled,
                        label,
                        command: c.command.clone(),
                        font: c.font.clone(),
                        align: c.text_alignment,
                        default_button: c.default_button,
                        tab_position: c.tab_position,
                        cost: c.cost,
                        as_restrict: c.as_restrict,
                        de_useonly: c.de_useonly,
                    });
                    walk(
                        &c.children,
                        rect,
                        resolve,
                        [c.wide.raw_or(orig_parent[0]), c.tall.raw_or(orig_parent[1])],
                        loc,
                        out,
                    );
                }
            }
            walk(children, parent, &resolve, orig_parent, loc, out);
        };

        if let Some(root_idx) = doc.root_frame_index() {
            let root = &doc.controls[root_idx];
            let orig = [root.wide.raw_or(640.0), root.tall.raw_or(480.0)];
            let root_rect = resolve(root, viewport, [640.0, 480.0]);
            push_node(root, root_rect, &mut out);
            walk_children(&root.children, root_rect, orig, &mut out);
            for (idx, c) in doc.controls.iter().enumerate() {
                if idx == root_idx {
                    continue;
                }
                let rect = resolve(c, root_rect, orig);
                push_node(c, rect, &mut out);
                walk_children(
                    &c.children,
                    rect,
                    [c.wide.raw_or(orig[0]), c.tall.raw_or(orig[1])],
                    &mut out,
                );
            }
        } else {
            walk_children(&doc.controls, viewport, [640.0, 480.0], &mut out);
        }
        out
    }

    /// Paint the shared black-and-amber CS 1.6 `Resource/UI/BackgroundPanel.res` backdrop inside
    /// the centered 4:3 [`client_ui_viewport`], returning that viewport rect so `MOTD.res`,
    /// `Teammenu.res`, `Classmenu_*.res`, and `Buy*.res` resolve against it identically to retail.
    pub fn paint_background_panel(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        screen: Rect,
        vfs: Option<&Vfs>,
        caption: &str,
    ) -> Rect {
        if let Some(v) = vfs {
            self.load_res(v, "resource/UI/BackgroundPanel.res");
        }
        let client_vp = client_ui_viewport(screen);
        let vp = [
            client_vp.left(),
            client_vp.top(),
            client_vp.width(),
            client_vp.height(),
        ];
        let s = (client_vp.height() / 480.0).max(0.5);
        let fallback_panel = Rect::from_min_max(
            Pos2::new(client_vp.left() + 20.0 * s, client_vp.top() + 20.0 * s),
            Pos2::new(client_vp.left() + 620.0 * s, client_vp.top() + 460.0 * s),
        );
        let panel_rect = if self.doc("resource/UI/BackgroundPanel.res").is_some() {
            let tl = self
                .doc_control_rect("resource/UI/BackgroundPanel.res", "TopLeftPanel", vp)
                .map_or(fallback_panel.min, |r| Pos2::new(r[0], r[1]));
            let br = self
                .doc_control_rect("resource/UI/BackgroundPanel.res", "BottomRightPanel", vp)
                .map_or(fallback_panel.max, |r| Pos2::new(r[0] + r[2], r[1] + r[3]));
            Rect::from_min_max(tl, br)
        } else {
            fallback_panel
        };

        let bg_fill = scheme_color_or(
            &self.client_scheme,
            "ViewportBG",
            Color32::from_rgba_unmultiplied(0, 0, 0, 200),
        );
        let title_col = scheme_color_or(
            &self.client_scheme,
            "TitleText",
            Color32::from_rgb(255, 174, 0),
        );
        let icon_col = scheme_color_or(
            &self.client_scheme,
            "TitleIcon",
            Color32::from_rgb(255, 174, 0),
        );

        // The line under the title is a gap in the fill (client.dll 0x10024ba0).
        let gap = self
            .doc_control_rect("resource/UI/BackgroundPanel.res", "GapPanel", vp)
            .unwrap_or([0.0, client_vp.top() + 72.0 * s, 0.0, 1.0]);
        let corner = self
            .doc_control_rect("resource/UI/BackgroundPanel.res", "TopLeftPanel", vp)
            .map_or((10.0 * s).round(), |r| r[2]);
        self.paint_round_fill(
            ctx,
            painter,
            vfs,
            panel_rect,
            corner,
            bg_fill,
            (gap[1], gap[3]),
        );

        let icon_rect = self
            .doc_control_rect("resource/UI/BackgroundPanel.res", "ExclamationPanel", vp)
            .map_or_else(
                || {
                    Rect::from_min_size(
                        Pos2::new(panel_rect.left() + 6.0 * s, panel_rect.top() + 6.0 * s),
                        Vec2::splat(40.0 * s),
                    )
                },
                |r| {
                    let sz = r[3].max(20.0);
                    Rect::from_min_size(Pos2::new(r[0], r[1]), Vec2::splat(sz))
                },
            );
        let img_path = self
            .doc("resource/UI/BackgroundPanel.res")
            .and_then(|d| d.find("ExclamationPanel"))
            .map(|c| c.image.clone())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "gfx/vgui/CS_logo".to_string());
        let is_cs_brand_logo = matches!(
            img_path.to_ascii_lowercase().as_str(),
            "gfx/vgui/cs_logo" | "gfx/vgui/cs_logo.tga"
        );
        // Load retail `gfx/vgui/CS_logo.tga` from VFS first; only fall back to the clean-room
        // brand emblem when VFS lacks Steam assets (e.g. `--demo` mode).
        let logo = self.ensure_scaled_texture(ctx, vfs, &img_path, icon_rect.size());
        let panel_logo = logo.or_else(|| {
            if is_cs_brand_logo {
                self.brand_panel_logo
                    .get_or_insert_with(|| {
                        crate::ui::vgui_assets::load_brand_logo_texture(
                            ctx,
                            "vgui_cs16rs_panel_logo",
                        )
                    })
                    .clone()
            } else {
                None
            }
        });
        if let Some(tex) = panel_logo {
            draw_vgui_image_panel(painter, icon_rect, Some(&tex), icon_col);
        }

        if !caption.is_empty() {
            let cap_rect = self
                .doc_control_rect("resource/UI/BackgroundPanel.res", "CaptionLabel", vp)
                .map_or_else(
                    || {
                        Rect::from_min_size(
                            Pos2::new(client_vp.left() + 70.0 * s, client_vp.top() + 22.0 * s),
                            Vec2::new(450.0 * s, 48.0 * s),
                        )
                    },
                    |r| Rect::from_min_size(Pos2::new(r[0], r[1]), Vec2::new(r[2], r[3])),
                );
            let screen_h = screen.height().round().max(480.0) as u32;
            self.font_atlas.paint_text(
                painter,
                ctx,
                vfs,
                &self.client_scheme.fonts,
                "client",
                "Title",
                screen_h,
                cap_rect,
                caption,
                title_col,
                VguiTextDrawOpts::default(),
            );
        }

        client_vp
    }

    /// The dark area behind the viewport menus: three strips and four corner pictures, open between
    /// `gap.0` and `gap.0 + gap.1`.
    #[allow(clippy::too_many_arguments)]
    fn paint_round_fill(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        vfs: Option<&Vfs>,
        r: Rect,
        corner: f32,
        fill: Color32,
        gap: (f32, f32),
    ) {
        let sides = [
            ("nw", r.left(), r.top()),
            ("ne", r.right() - corner, r.top()),
            ("sw", r.left(), r.bottom() - corner),
            ("se", r.right() - corner, r.bottom() - corner),
        ];
        let corners: Vec<_> = sides
            .into_iter()
            .filter_map(|(side, x, y)| {
                let path = format!("gfx/vgui/round_corner_{side}");
                let tex = self.ensure_scaled_texture(ctx, vfs, &path, Vec2::splat(corner))?;
                Some((
                    tex,
                    Rect::from_min_size(Pos2::new(x, y), Vec2::splat(corner)),
                ))
            })
            .collect();
        let quad = |x0: f32, y0: f32, x1: f32, y1: f32| {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)),
                0.0,
                fill,
            );
        };
        let inner = if corners.len() == 4 { corner } else { 0.0 };
        quad(
            r.left() + inner,
            r.top(),
            r.right() - inner,
            r.top() + corner,
        );
        quad(r.left(), r.top() + corner, r.right(), gap.0);
        quad(r.left(), gap.0 + gap.1, r.right(), r.bottom() - corner);
        quad(
            r.left() + inner,
            r.bottom() - corner,
            r.right() - inner,
            r.bottom(),
        );
        if corners.len() == 4 {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            for (tex, place) in corners {
                painter.image(tex.id(), place, uv, Color32::from_white_alpha(fill.a()));
            }
        }
    }

    /// Render a `ClientScheme.res` translucent dark & amber button matching original Steam CS 1.6.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_client_button(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        vfs: Option<&Vfs>,
        id_salt: &str,
        rect: Rect,
        label: &str,
        default_button: bool,
        enabled: bool,
        selected: bool,
        font_name: &str,
        align: TextAlignment,
        screen_h: u32,
    ) -> egui::Response {
        self.draw_client_button_styled(
            ui,
            ctx,
            vfs,
            id_salt,
            rect,
            label,
            default_button,
            enabled,
            selected,
            false,
            font_name,
            align,
            screen_h,
            BUTTON_TEXT_INSET,
        )
    }

    /// Render a `ClientScheme.res` translucent dark & amber button. A buy button the player cannot
    /// pay for is a disabled one (client.dll 0x100277a0). `inset` is the space before the text.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_client_button_styled(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        vfs: Option<&Vfs>,
        id_salt: &str,
        rect: Rect,
        label: &str,
        _default_button: bool,
        enabled: bool,
        selected: bool,
        unaffordable: bool,
        font_name: &str,
        align: TextAlignment,
        screen_h: u32,
        inset: f32,
    ) -> egui::Response {
        let id = ui.make_persistent_id(id_salt);
        let interactive = enabled && !unaffordable;
        let sense = if interactive {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(rect, id, sense);
        if interactive {
            self.track_interactive(id_salt, &resp);
        }

        let scheme = &self.client_scheme;
        let armed = interactive && (resp.is_pointer_button_down_on() || resp.hovered() || selected);
        let bg = if armed {
            scheme_color_or(
                scheme,
                "SelectionBG",
                Color32::from_rgba_unmultiplied(255, 176, 0, 100),
            )
        } else {
            scheme_color_or(
                scheme,
                "ButtonBG",
                Color32::from_rgba_unmultiplied(0, 0, 0, 64),
            )
        };
        let border_col = scheme_color_or(
            scheme,
            "BorderBright",
            Color32::from_rgba_unmultiplied(188, 112, 0, 128),
        );
        let fg = if interactive {
            scheme_color_or(scheme, "ControlText", Color32::from_rgb(255, 176, 0))
        } else {
            scheme_color_or(scheme, "DisabledText1", Color32::from_rgb(80, 48, 0))
        };

        let r = Rect::from_min_max(
            Pos2::new(rect.left().round(), rect.top().round()),
            Pos2::new(rect.right().round(), rect.bottom().round()),
        );
        let painter = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        painter.rect_filled(r, 0.0, bg);
        paint_button_border(&painter, r, border_col);

        let mut text_rect = client_button_text_rect(r, align, inset);
        if !interactive {
            // Disabled text is the lower layer of an engraved look; the upper one is transparent.
            text_rect = text_rect.translate(Vec2::splat((screen_h / 480) as f32));
        }
        let (clean_label, _) = crate::ui::vgui2::font_atlas::strip_vgui_hotkey(label);
        let client_fonts = self.client_scheme.fonts.clone();
        self.font_atlas.paint_text(
            &painter,
            ctx,
            vfs,
            &client_fonts,
            "client",
            font_name,
            screen_h,
            text_rect,
            &clean_label,
            fg,
            VguiTextDrawOpts {
                align,
                ..VguiTextDrawOpts::default()
            },
        );
        resp
    }

    /// Render a `TrackerScheme.res` Steam 2003 beveled button with `Default` scheme font and UI sounds.
    pub fn draw_tracker_button(
        &mut self,
        ui: &mut egui::Ui,
        vfs: Option<&Vfs>,
        palette: VguiPalette,
        cfg: &TrackerButtonCfg<'_>,
    ) -> egui::Response {
        let ctx = ui.ctx().clone();
        let screen_h = ctx.content_rect().height().round().max(480.0) as u32;
        let tracker_fonts = self.tracker_scheme.fonts.clone();
        let (clean, _) = crate::ui::vgui2::font_atlas::strip_vgui_hotkey(cfg.label);
        let text_w = self
            .font_atlas
            .measure_text(
                &ctx,
                vfs,
                &tracker_fonts,
                "tracker",
                "Default",
                screen_h,
                &clean,
            )
            .x;
        let desired = Vec2::new(cfg.min_size.x.max(text_w + 18.0), cfg.min_size.y.max(22.0));
        let (rect, resp) = ui.allocate_exact_size(
            desired,
            if cfg.enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if cfg.enabled {
            self.track_interactive(cfg.id, &resp);
        }
        let down = cfg.enabled && resp.is_pointer_button_down_on();
        let bg = if !cfg.enabled {
            palette.control_bg
        } else if down {
            palette.window_bg
        } else if resp.hovered() {
            palette.control_dark_bg
        } else {
            palette.control_bg
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, bg);
        paint_vgui_bevel(p, rect, !down, palette);
        if cfg.default_btn {
            p.rect_stroke(
                rect.shrink(2.0),
                CornerRadius::ZERO,
                Stroke::new(1.0, Color32::BLACK),
                StrokeKind::Inside,
            );
        }
        let fg = if !cfg.enabled {
            palette.dim_text
        } else if resp.hovered() || down {
            palette.bright_control_text
        } else {
            palette.base_text
        };
        self.font_atlas.paint_text(
            p,
            &ctx,
            vfs,
            &tracker_fonts,
            "tracker",
            "Default",
            screen_h,
            rect.shrink2(Vec2::new(6.0, 0.0)),
            cfg.label,
            fg,
            VguiTextDrawOpts {
                align: TextAlignment::Center,
                process_hotkey: true,
                proportional_scale: false,
            },
        );
        resp
    }

    /// Render a `TrackerScheme.res` tab strip button with golden active text and rollover/click sounds.
    pub fn draw_tracker_tab(
        &mut self,
        ui: &mut egui::Ui,
        vfs: Option<&Vfs>,
        palette: VguiPalette,
        id: &str,
        label: &str,
        selected: bool,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let screen_h = ctx.content_rect().height().round().max(480.0) as u32;
        let tracker_fonts = self.tracker_scheme.fonts.clone();
        let text_w = self
            .font_atlas
            .measure_text(
                &ctx,
                vfs,
                &tracker_fonts,
                "tracker",
                "Default",
                screen_h,
                label,
            )
            .x;
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new((text_w + 18.0).max(58.0), 22.0), Sense::click());
        self.track_interactive(id, &resp);
        let fill = if selected {
            palette.control_bg
        } else if resp.hovered() {
            palette.control_dark_bg
        } else {
            palette.window_bg
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        let top_col = if selected {
            palette.border_bright
        } else {
            palette.border_dark
        };
        let side_col = if selected {
            palette.border_dark
        } else {
            palette.border_bright
        };
        p.line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1.0, top_col),
        );
        p.line_segment(
            [rect.left_top(), rect.left_bottom()],
            Stroke::new(1.0, top_col),
        );
        p.line_segment(
            [rect.right_top(), rect.right_bottom()],
            Stroke::new(1.0, side_col),
        );
        if !selected {
            p.line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(1.0, palette.border_bright),
            );
        }
        let fg = if selected || resp.hovered() {
            palette.bright_control_text
        } else {
            palette.base_text
        };
        self.font_atlas.paint_text(
            p,
            &ctx,
            vfs,
            &tracker_fonts,
            "tracker",
            "Default",
            screen_h,
            rect.shrink2(Vec2::new(6.0, 0.0)),
            label,
            fg,
            VguiTextDrawOpts {
                align: TextAlignment::Center,
                process_hotkey: true,
                proportional_scale: false,
            },
        );
        resp.clicked()
    }

    /// Paint a `.res` document's visible controls directly into `ui` and return emitted commands.
    pub fn paint_res_controls(
        &mut self,
        ui: &mut egui::Ui,
        doc_path: &str,
        origin_rect: Rect,
        loc: Option<&LocalizationTable>,
        vfs: Option<&Vfs>,
        palette: VguiPalette,
    ) -> Vec<VguiEvent> {
        let viewport = [
            origin_rect.left(),
            origin_rect.top(),
            origin_rect.width(),
            origin_rect.height(),
        ];
        let nodes =
            self.compute_layout_mode(doc_path, viewport, VguiCoordMode::Proportional640, loc);
        let key = doc_path.replace('\\', "/").to_ascii_lowercase();
        let specs = self.docs.get(&key).cloned();
        let screen_h = ui.ctx().content_rect().height().round().max(480.0) as u32;
        let ctx = ui.ctx().clone();
        let tc = TrackerCtx {
            ctx: &ctx,
            vfs,
            palette,
            screen_h,
            scale: 1.0,
        };
        let mut out = Vec::new();
        for n in &nodes {
            if !n.visible {
                continue;
            }
            let rect = Rect::from_min_size(
                Pos2::new(n.rect[0], n.rect[1]),
                Vec2::new(n.rect[2], n.rect[3]),
            );
            let spec = specs.as_ref().and_then(|d| d.find(&n.field_name));
            match n.kind {
                ControlKind::Panel => {
                    draw_vgui_panel(ui.painter(), rect, palette.control_bg, palette, false);
                }
                ControlKind::Frame => {
                    draw_vgui_panel(ui.painter(), rect, palette.window_bg, palette, true);
                }
                ControlKind::Divider => {
                    ui.painter().rect_filled(rect, 0.0, palette.border_dark);
                }
                ControlKind::Label => {
                    let fg =
                        spec.map_or(palette.base_text, |s| resolve_vgui_text_color(s, palette));
                    let font_name = if n.font.is_empty() {
                        "Default"
                    } else {
                        n.font.as_str()
                    };
                    self.font_atlas.paint_text(
                        ui.painter(),
                        &ctx,
                        vfs,
                        &self.tracker_scheme.fonts,
                        "tracker",
                        font_name,
                        screen_h,
                        rect,
                        &n.label,
                        fg,
                        VguiTextDrawOpts {
                            align: n.align,
                            process_hotkey: false,
                            proportional_scale: true,
                        },
                    );
                }
                ControlKind::Button | ControlKind::MouseOverPanelButton => {
                    let def = n.default_button;
                    let font_name = if n.font.is_empty() {
                        "Default"
                    } else {
                        n.font.as_str()
                    };
                    let id =
                        ui.make_persistent_id(("vgui_res_btn", &n.field_name, rect.left() as i32));
                    let resp = ui.interact(
                        rect,
                        id,
                        if n.enabled {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    if n.enabled {
                        self.track_interactive(&n.field_name, &resp);
                    }
                    let bg = if !n.enabled {
                        palette.control_bg
                    } else if resp.is_pointer_button_down_on() {
                        palette.control_dark_bg
                    } else if resp.hovered() {
                        palette.selection_bg
                    } else {
                        palette.control_bg
                    };
                    draw_vgui_panel(
                        ui.painter(),
                        rect,
                        bg,
                        palette,
                        resp.is_pointer_button_down_on(),
                    );
                    if def {
                        ui.painter().rect_stroke(
                            rect.shrink(1.0),
                            0.0,
                            Stroke::new(1.0, Color32::BLACK),
                            StrokeKind::Inside,
                        );
                    }
                    let fg = if n.enabled {
                        palette.bright_control_text
                    } else {
                        palette.dim_text
                    };
                    self.font_atlas.paint_text(
                        ui.painter(),
                        &ctx,
                        vfs,
                        &self.tracker_scheme.fonts,
                        "tracker",
                        font_name,
                        screen_h,
                        rect.shrink2(Vec2::new(6.0, 2.0)),
                        &n.label,
                        fg,
                        VguiTextDrawOpts {
                            align: TextAlignment::Center,
                            process_hotkey: true,
                            proportional_scale: true,
                        },
                    );
                    if resp.clicked() {
                        out.push(VguiEvent::Command {
                            field: n.field_name.clone(),
                            command: n.command.clone(),
                        });
                    }
                }
                ControlKind::ImagePanel => {
                    let tex = spec
                        .filter(|s| !s.image.is_empty())
                        .and_then(|s| self.ensure_texture(&ctx, vfs, &s.image));
                    draw_vgui_image_panel(ui.painter(), rect, tex.as_ref(), Color32::WHITE);
                }
                ControlKind::ProgressBar => {
                    let frac = match self.get_state(&n.field_name) {
                        Some(VguiControlState::Progress(f)) => *f,
                        _ => 0.0,
                    };
                    draw_vgui_progress_bar(ui.painter(), rect, frac, 1.0, palette);
                }
                ControlKind::CheckButton => {
                    let key = n.field_name.to_ascii_lowercase();
                    let mut checked = match self.states.get(&key) {
                        Some(VguiControlState::Check(b)) => *b,
                        _ => false,
                    };
                    let toggled = draw_tracker_check_button_rect(
                        ui,
                        self,
                        &tc,
                        &format!("vgui_chk_{key}"),
                        rect,
                        &mut checked,
                        &n.label,
                        n.enabled,
                    );
                    if toggled {
                        self.states.insert(key, VguiControlState::Check(checked));
                        self.ui_sounds.push(VguiUiSound::Click);
                        out.push(VguiEvent::ValueChanged {
                            field: n.field_name.clone(),
                        });
                    }
                }
                ControlKind::Slider => {
                    let key = n.field_name.to_ascii_lowercase();
                    let mut st = match self.states.get(&key) {
                        Some(VguiControlState::Slider(s)) => s.clone(),
                        _ => VguiSliderState {
                            value: 0.5,
                            min: 0.0,
                            max: 1.0,
                        },
                    };
                    let (smin, smax) = (st.min, st.max);
                    let changed = draw_tracker_slider_rect(
                        ui,
                        self,
                        &tc,
                        &format!("vgui_sld_{key}"),
                        rect,
                        &mut st.value,
                        smin,
                        smax,
                        &n.label,
                        "",
                    );
                    if changed {
                        self.states.insert(key, VguiControlState::Slider(st));
                        out.push(VguiEvent::ValueChanged {
                            field: n.field_name.clone(),
                        });
                    }
                }
                ControlKind::ComboBox => {
                    let key = n.field_name.to_ascii_lowercase();
                    let mut st = match self.states.get(&key) {
                        Some(VguiControlState::Combo(c)) => c.clone(),
                        _ => VguiComboState::default(),
                    };
                    let items = st.items.clone();
                    let changed = draw_tracker_combo_box_rect(
                        ui,
                        self,
                        &tc,
                        &format!("vgui_cmb_{key}"),
                        rect,
                        &items,
                        &mut st.selected,
                        n.enabled,
                    );
                    if changed {
                        self.states.insert(key, VguiControlState::Combo(st));
                        self.ui_sounds.push(VguiUiSound::Click);
                        out.push(VguiEvent::ValueChanged {
                            field: n.field_name.clone(),
                        });
                    }
                }
                ControlKind::TextEntry => {
                    let key = n.field_name.to_ascii_lowercase();
                    let mut txt = match self.states.get(&key) {
                        Some(VguiControlState::Text(s)) => s.clone(),
                        _ => String::new(),
                    };
                    let changed = draw_tracker_text_entry_rect(
                        ui,
                        self,
                        &tc,
                        &format!("vgui_txt_{key}"),
                        rect,
                        &mut txt,
                        false,
                        false,
                        n.enabled,
                    );
                    if changed {
                        self.states.insert(key, VguiControlState::Text(txt));
                        out.push(VguiEvent::ValueChanged {
                            field: n.field_name.clone(),
                        });
                    }
                }
                ControlKind::ListPanel => {
                    let key = n.field_name.to_ascii_lowercase();
                    let mut list = match self.states.get(&key) {
                        Some(VguiControlState::List(l)) => l.clone(),
                        _ => default_list_state(&[("Item", 120)]),
                    };
                    let cols: Vec<(String, f32)> = list
                        .columns
                        .iter()
                        .map(|c| (c.name.clone(), c.width as f32))
                        .collect();
                    let col_refs: Vec<(&str, f32)> =
                        cols.iter().map(|(n, w)| (n.as_str(), *w)).collect();
                    let dbl = draw_tracker_list_panel_rect(
                        ui,
                        self,
                        &tc,
                        &format!("vgui_lst_{key}"),
                        rect,
                        &col_refs,
                        &list.rows,
                        &mut list.selected_row,
                    );
                    self.states.insert(key, VguiControlState::List(list));
                    if let Some(row) = dbl {
                        self.ui_sounds.push(VguiUiSound::Click);
                        out.push(VguiEvent::ListDoubleClicked {
                            field: n.field_name.clone(),
                            row,
                        });
                    }
                }
                ControlKind::RichText => {
                    let key = n.field_name.to_ascii_lowercase();
                    let rt = match self.states.get(&key) {
                        Some(VguiControlState::RichText(r)) => r.clone(),
                        _ => VguiRichTextState::default(),
                    };
                    draw_tracker_rich_text_rect(ui, self, &tc, rect, &rt);
                }
                ControlKind::PropertySheet => {
                    let key = n.field_name.to_ascii_lowercase();
                    let mut sheet = match self.states.get(&key) {
                        Some(VguiControlState::PropertySheet(s)) => s.clone(),
                        _ => default_sheet_state(&["Page 1"]),
                    };
                    let prev_tab = sheet.active_tab;
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                        draw_vgui_property_sheet(ui, &mut sheet, palette, |_, _| {});
                    });
                    let tab_changed = sheet.active_tab != prev_tab;
                    let new_tab = sheet.active_tab;
                    self.states
                        .insert(key, VguiControlState::PropertySheet(sheet));
                    if tab_changed {
                        self.ui_sounds.push(VguiUiSound::Click);
                        out.push(VguiEvent::TabChanged {
                            field: n.field_name.clone(),
                            tab: new_tab,
                        });
                    }
                }
                ControlKind::Html => {
                    let key = n.field_name.to_ascii_lowercase();
                    let raw = match self.states.get(&key) {
                        Some(VguiControlState::Text(s)) => s.clone(),
                        _ => n.label.clone(),
                    };
                    let doc = parse_html_doc(&raw);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                        paint_html_doc_vgui(ui, &doc, self, vfs);
                    });
                }
                ControlKind::Menu | ControlKind::Unknown => {}
            }
        }
        out
    }
}

pub fn default_list_state(cols: &[(&str, u32)]) -> VguiListPanelState {
    VguiListPanelState {
        columns: cols
            .iter()
            .map(|(n, w)| super::controls::ListColumn {
                name: (*n).to_string(),
                width: *w,
            })
            .collect(),
        rows: Vec::new(),
        sort_col: 0,
        sort_dir: None,
        selected_row: None,
    }
}

pub fn default_combo_state(items: &[&str], selected: usize) -> VguiComboState {
    VguiComboState {
        items: items.iter().map(|s| (*s).to_string()).collect(),
        selected,
    }
}

pub fn default_sheet_state(tabs: &[&str]) -> VguiPropertySheetState {
    VguiPropertySheetState {
        tabs: tabs.iter().map(|s| (*s).to_string()).collect(),
        active_tab: 0,
    }
}

pub fn default_rich_text() -> VguiRichTextState {
    VguiRichTextState::default()
}

/// `Button::Init` (client.dll 0x10085570) insets the text by 6 units. A button the dialog's own
/// factory made without a parent is not proportional yet at that time and gets 6 pixels.
pub const BUTTON_TEXT_INSET: f32 = 6.0;

/// The inset of a `MouseOverPanelButton`, made with its proportional parent.
pub fn panel_button_text_inset(screen_h: u32) -> f32 {
    (screen_h * 6 / 480) as f32
}

/// The box a button's text is aligned in. The inset moves text on the west side and in the middle.
pub fn client_button_text_rect(rect: Rect, align: TextAlignment, inset: f32) -> Rect {
    match align {
        TextAlignment::West | TextAlignment::NorthWest | TextAlignment::SouthWest => {
            Rect::from_min_max(
                Pos2::new((rect.left() + inset).min(rect.right()), rect.top()),
                rect.max,
            )
        }
        TextAlignment::Center => rect.translate(Vec2::new(inset, 0.0)),
        _ => rect,
    }
}

/// The dotted frame of the button with the keyboard focus.
pub fn paint_focus_dots(painter: &egui::Painter, rect: Rect) {
    let dots = Rect::from_min_max(rect.min + Vec2::splat(3.0), rect.max - Vec2::new(4.0, 2.0));
    // A mesh, because egui softens such small shapes away.
    let mut mesh = egui::Mesh::default();
    let mut dot = |x: f32, y: f32| {
        mesh.add_colored_rect(
            Rect::from_min_size(Pos2::new(x, y), Vec2::splat(1.0)),
            Color32::from_rgb(64, 48, 0),
        );
    };
    for i in 0..(dots.width() * 0.5).ceil() as u32 {
        let x = dots.left() + 2.0 * i as f32;
        dot(x, dots.top());
        dot(x, dots.bottom() - 1.0);
    }
    for i in 0..(dots.height() * 0.5).ceil() as u32 {
        let y = dots.top() + 2.0 * i as f32;
        dot(dots.left(), y);
        dot(dots.right() - 1.0, y);
    }
    painter.add(mesh);
}

/// Retail VGUI draws `<=64px` UI art (icons, check boxes, arrows) texel-exact; larger artwork
/// (backgrounds, logos) is bilinear filtered.
fn ui_texture_options(width: usize, height: usize) -> egui::TextureOptions {
    if width <= 64 && height <= 64 {
        egui::TextureOptions::NEAREST
    } else {
        egui::TextureOptions::LINEAR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places measured in a 1280x800 capture of the retail buy menu.
    #[test]
    fn viewport_units_match_the_retail_buy_menu() {
        let screen = Vec2::new(1280.0, 800.0);
        for (units, pixels) in [
            (640.0, 1065.0),
            (76.0, 125.0),
            (148.0, 245.0),
            (20.0, 31.0),
            (180.0, 300.0),
            (212.0, 351.0),
            (40.0, 65.0),
            (2.0, 1.0),
        ] {
            assert_eq!(viewport_units(units, screen), pixels, "{units}");
        }
        for size in [
            (640.0, 480.0),
            (1280.0, 720.0),
            (1280.0, 800.0),
            (1366.0, 768.0),
        ] {
            let r = client_ui_viewport(Rect::from_min_size(Pos2::ZERO, size.into()));
            let vp = [r.left(), r.top(), r.width(), r.height()];
            let found = viewport_screen(vp).expect("screen");
            assert_eq!(
                client_ui_viewport(Rect::from_min_size(Pos2::ZERO, found)),
                r
            );
        }
        assert_eq!(viewport_screen([5.0, 5.0, 300.0, 300.0]), None);
    }

    #[test]
    fn scaled_pictures_filter_colour_and_alpha_apart() {
        // A white solid pixel beside a black transparent one.
        let src = [255, 255, 255, 255, 0, 0, 0, 0];
        assert_eq!(scale_bilinear(&src, [2, 1], [2, 1]), src);
        let wide = scale_bilinear(&src, [2, 1], [4, 1]);
        let column: Vec<_> = wide.chunks(4).map(|p| (p[0], p[3])).collect();
        assert_eq!(column, [(255, 255), (191, 191), (64, 64), (0, 0)]);
    }

    #[test]
    fn button_text_inset_moves_west_and_centred_text() {
        let r = Rect::from_min_size(Pos2::new(10.0, 5.0), Vec2::new(100.0, 20.0));
        let left = |align| client_button_text_rect(r, align, 6.0).left();
        assert_eq!(left(TextAlignment::West), 16.0);
        // Measured on the OK button of the message of the day in retail build 10210.
        assert_eq!(left(TextAlignment::Center), 16.0);
        assert_eq!(left(TextAlignment::East), 10.0);
        assert_eq!(panel_button_text_inset(800), 10.0);
    }

    #[test]
    fn gap_165_small_ui_icons_use_nearest_and_large_art_linear() {
        assert_eq!(ui_texture_options(16, 16), egui::TextureOptions::NEAREST);
        assert_eq!(ui_texture_options(64, 64), egui::TextureOptions::NEAREST);
        assert_eq!(ui_texture_options(65, 32), egui::TextureOptions::LINEAR);
        assert_eq!(ui_texture_options(32, 128), egui::TextureOptions::LINEAR);
    }

    #[test]
    fn gap_162_res_runtime_controls_paint_without_egui_text() {
        fn ctl(kind: &str, name: &str, y: i32, extra: &str) -> String {
            format!(
                "\"{name}\"\n{{\n\"ControlName\" \"{kind}\"\n\"fieldName\" \"{name}\"\n\"xpos\" \"10\"\n\"ypos\" \"{y}\"\n\"wide\" \"240\"\n\"tall\" \"22\"\n\"visible\" \"1\"\n\"enabled\" \"1\"\n{extra}}}\n"
            )
        }
        let mut res = String::from("\"t.res\"\n{\n");
        res.push_str(&ctl(
            "CheckButton",
            "Chk",
            10,
            "\"labelText\" \"Checked\"\n",
        ));
        res.push_str(&ctl("Slider", "Sld", 40, "\"labelText\" \"Volume\"\n"));
        res.push_str(&ctl("ComboBox", "Cmb", 70, ""));
        res.push_str(&ctl("TextEntry", "Txt", 100, ""));
        res.push_str(&ctl("ListPanel", "Lst", 130, ""));
        res.push_str(&ctl("RichText", "Rch", 160, ""));
        res.push_str(&ctl(
            "HTML",
            "Htm",
            190,
            "\"labelText\" \"<ul><li>one</li></ul>\"\n",
        ));
        res.push_str("}\n");

        let mut rt = VguiRuntime::new();
        rt.insert_res("t.res", &res);
        rt.set_state(
            "Cmb",
            VguiControlState::Combo(default_combo_state(&["Alpha", "Beta"], 1)),
        );
        let mut rich = default_rich_text();
        rich.lines
            .push(("console line".to_string(), [255, 255, 255, 255]));
        rt.set_state("Rch", VguiControlState::RichText(rich));
        let mut list = default_list_state(&[("Name", 120)]);
        list.rows.push(vec!["row one".to_string()]);
        rt.set_state("Lst", VguiControlState::List(list));

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))),
            ..Default::default()
        };
        let mut drawn = 0usize;
        let mut out = ctx.run_ui(raw, |ui| {
            let origin = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0));
            let palette = VguiPalette::from(cs_assets::scheme::VguiColors::default());
            rt.paint_res_controls(ui, "t.res", origin, None, None, palette);
            drawn = ui.ctx().input(|_| 1);
        });
        out.textures_delta.clear();
        assert_eq!(drawn, 1);
        assert!(!out.shapes.is_empty());
        // egui `TextEdit` keeps an invisible (transparent) galley for caret/hit testing; any
        // *visible* egui text is the smooth-font leak.
        let galleys = out
            .shapes
            .iter()
            .filter(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => {
                    t.override_text_color != Some(Color32::TRANSPARENT)
                        && t.galley
                            .job
                            .sections
                            .iter()
                            .any(|sec| sec.format.color.a() > 0)
                }
                _ => false,
            })
            .count();
        assert_eq!(
            galleys, 0,
            "CheckButton/Slider/ComboBox/TextEntry/ListPanel/RichText/HTML must not use egui text"
        );
    }
}
