//! Stateful VGUI2 control models and Steam 2003 `egui` painters for all 12 core controls:
//! `Panel`, `Label`, `Button`/`MouseOverPanelButton`, `ImagePanel`, `Frame`, `ListPanel`,
//! `RichText`, `ComboBox`, `Slider`, `CheckButton`, `TextEntry`, `PropertySheet` + `ProgressBar`.

use std::cell::RefCell;

use cs_assets::vgui_font::{MarlettGlyph, SchemeFontSet};
use cs_assets::vgui_res::TextAlignment;
use cs_vfs::Vfs;
use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Color32, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2,
};

use super::focus::{WindowFocus, take_key};
use super::font_atlas::VguiTextDrawOpts;
use super::runtime::{VguiRuntime, VguiUiSound};
use super::scroll_bar::{ScrollRange, WHEEL_ROWS, draw_tracker_scroll_bar, wheel_notches};
use crate::ui::vgui_theme::{VguiPalette, paint_vgui_bevel, paint_vgui_small_button_bevel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSortDir {
    Ascending,
    Descending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListColumn {
    pub name: String,
    pub width: u32,
}

/// Sortable multi-column VGUI2 `ListPanel` state (used in ServerBrowser, PlayerList, ScoreBoard).
#[derive(Debug, Clone, Default)]
pub struct VguiListPanelState {
    pub columns: Vec<ListColumn>,
    pub rows: Vec<Vec<String>>,
    pub sort_col: usize,
    pub sort_dir: Option<ListSortDir>,
    pub selected_row: Option<usize>,
}

/// Orders `a` and `b` the way a VGUI2 `ListPanel` column sort does: numerically when both cells
/// parse as numbers, otherwise case-insensitively as text.
fn list_cell_cmp(a: &[String], b: &[String], col: usize) -> std::cmp::Ordering {
    let va = a.get(col).map(String::as_str).unwrap_or("");
    let vb = b.get(col).map(String::as_str).unwrap_or("");
    match (va.parse::<f64>(), vb.parse::<f64>()) {
        (Ok(na), Ok(nb)) => na.partial_cmp(&nb).unwrap_or(std::cmp::Ordering::Equal),
        _ => va.to_ascii_lowercase().cmp(&vb.to_ascii_lowercase()),
    }
}

/// The display order (indices into `rows`) of a `ListPanel` sorted on `col` (`None` keeps the
/// insertion order). The sort is stable, as retail's `qsort`-with-index-tiebreak is.
pub fn list_sort_order(rows: &[Vec<String>], sort: Option<(usize, ListSortDir)>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    if let Some((col, dir)) = sort {
        order.sort_by(|&a, &b| {
            let ord = list_cell_cmp(&rows[a], &rows[b], col);
            match dir {
                ListSortDir::Ascending => ord,
                ListSortDir::Descending => ord.reverse(),
            }
        });
    }
    order
}

/// Header click: a new column sorts ascending, the same column toggles ascending/descending.
pub fn next_list_sort(
    current: Option<(usize, ListSortDir)>,
    clicked_col: usize,
) -> (usize, ListSortDir) {
    match current {
        Some((c, ListSortDir::Ascending)) if c == clicked_col => {
            (clicked_col, ListSortDir::Descending)
        }
        _ => (clicked_col, ListSortDir::Ascending),
    }
}

impl VguiListPanelState {
    pub fn sort_by(&mut self, col: usize) {
        if col >= self.columns.len() {
            return;
        }
        let next_dir = if self.sort_col == col && self.sort_dir == Some(ListSortDir::Ascending) {
            ListSortDir::Descending
        } else {
            ListSortDir::Ascending
        };
        self.sort_col = col;
        self.sort_dir = Some(next_dir);
        self.rows.sort_by(|a, b| {
            let va = a.get(col).map(String::as_str).unwrap_or("");
            let vb = b.get(col).map(String::as_str).unwrap_or("");
            let ord = match (va.parse::<f64>(), vb.parse::<f64>()) {
                (Ok(na), Ok(nb)) => na.partial_cmp(&nb).unwrap_or(std::cmp::Ordering::Equal),
                _ => va.to_ascii_lowercase().cmp(&vb.to_ascii_lowercase()),
            };
            match next_dir {
                ListSortDir::Ascending => ord,
                ListSortDir::Descending => ord.reverse(),
            }
        });
    }
}

#[derive(Debug, Clone, Default)]
pub struct VguiRichTextState {
    pub lines: Vec<(String, [u8; 4])>,
}

impl VguiRichTextState {
    pub fn push(&mut self, text: impl Into<String>, color: [u8; 4]) {
        if self.lines.len() >= 512 {
            self.lines.remove(0);
        }
        self.lines.push((text.into(), color));
    }
}

#[derive(Debug, Clone, Default)]
pub struct VguiComboState {
    pub items: Vec<String>,
    pub selected: usize,
}

impl VguiComboState {
    pub fn selected_text(&self) -> &str {
        self.items
            .get(self.selected)
            .map(String::as_str)
            .unwrap_or("")
    }
}

#[derive(Debug, Clone)]
pub struct VguiSliderState {
    pub value: f32,
    pub min: f32,
    pub max: f32,
}

impl Default for VguiSliderState {
    fn default() -> Self {
        Self {
            value: 0.5,
            min: 0.0,
            max: 1.0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VguiPropertySheetState {
    pub tabs: Vec<String>,
    pub active_tab: usize,
}

#[derive(Debug, Clone)]
pub enum VguiControlState {
    Text(String),
    Check(bool),
    Slider(VguiSliderState),
    Combo(VguiComboState),
    List(VguiListPanelState),
    RichText(VguiRichTextState),
    PropertySheet(VguiPropertySheetState),
    Progress(f32),
}

pub fn align_to_egui(a: TextAlignment) -> egui::Align2 {
    match a {
        TextAlignment::NorthWest => egui::Align2::LEFT_TOP,
        TextAlignment::North => egui::Align2::CENTER_TOP,
        TextAlignment::NorthEast => egui::Align2::RIGHT_TOP,
        TextAlignment::West => egui::Align2::LEFT_CENTER,
        TextAlignment::Center => egui::Align2::CENTER_CENTER,
        TextAlignment::East => egui::Align2::RIGHT_CENTER,
        TextAlignment::SouthWest => egui::Align2::LEFT_BOTTOM,
        TextAlignment::South => egui::Align2::CENTER_BOTTOM,
        TextAlignment::SouthEast => egui::Align2::RIGHT_BOTTOM,
    }
}

pub fn draw_vgui_panel(
    painter: &egui::Painter,
    rect: Rect,
    fill: Color32,
    palette: VguiPalette,
    sunken: bool,
) {
    painter.rect_filled(rect, CornerRadius::ZERO, fill);
    paint_vgui_bevel(painter, rect, !sunken, palette);
}

pub fn draw_vgui_image_panel(
    painter: &egui::Painter,
    rect: Rect,
    tex: Option<&TextureHandle>,
    tint: Color32,
) {
    if let Some(t) = tex {
        painter.image(
            t.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            tint,
        );
    } else {
        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(60));
    }
}

/// `RichText` console/log pane: newest lines stick to the bottom, drawn with the tracker scheme
/// `Default` font from the hinted atlas (no egui galleys).
pub fn draw_tracker_rich_text_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    rect: Rect,
    state: &VguiRichTextState,
) {
    let r = Rect::from_min_max(
        Pos2::new(rect.left().round(), rect.top().round()),
        Pos2::new(rect.right().round(), rect.bottom().round()),
    );
    ui.painter()
        .rect_filled(r, CornerRadius::ZERO, tc.palette.window_bg);
    paint_tracker_bevel_rect(ui.painter(), r, false, tc.palette);
    let inner = r.shrink((4.0 * tc.scale).round().max(2.0));
    let fonts = rt.tracker_scheme.fonts.clone();
    let line_h = rt
        .font_atlas
        .measure_text(
            tc.ctx,
            tc.vfs,
            &fonts,
            "tracker",
            "Default",
            tc.screen_h,
            "Ay",
        )
        .y
        .max(12.0)
        .round();
    let max_lines = ((inner.height() / line_h).floor() as usize).max(1);
    let first = state.lines.len().saturating_sub(max_lines);
    let clipped = ui.painter().with_clip_rect(inner);
    for (i, (line, [cr, cg, cb, ca])) in state.lines[first..].iter().enumerate() {
        let row = Rect::from_min_size(
            Pos2::new(inner.left(), inner.top() + i as f32 * line_h),
            Vec2::new(inner.width(), line_h),
        );
        rt.font_atlas.paint_text(
            &clipped,
            tc.ctx,
            tc.vfs,
            &fonts,
            "tracker",
            "Default",
            tc.screen_h,
            row,
            line,
            Color32::from_rgba_unmultiplied(*cr, *cg, *cb, *ca),
            VguiTextDrawOpts {
                align: TextAlignment::NorthWest,
                process_hotkey: false,
                proportional_scale: false,
            },
        );
    }
}

/// How many blocks of a progress bar are lit.
fn progress_blocks(width: f32, pitch: f32, fraction: f32) -> u32 {
    ((width / pitch).trunc() * fraction.clamp(0.0, 1.0)) as u32
}

/// `vgui2::ProgressBar::Paint` (GameUI.dll 0x10078130): whole blocks, eight wide and four apart.
pub fn draw_vgui_progress_bar(
    painter: &egui::Painter,
    rect: Rect,
    fraction: f32,
    scale: f32,
    palette: VguiPalette,
) {
    let (block, gap) = ((8.0 * scale).trunc(), (4.0 * scale).trunc());
    painter.rect_filled(rect, CornerRadius::ZERO, palette.window_bg);
    let count = progress_blocks(rect.width(), block + gap, fraction);
    for i in 0..count {
        let x = rect.left() + gap + i as f32 * (block + gap);
        let bar = Rect::from_min_max(
            Pos2::new(x, rect.top() + gap),
            Pos2::new(x + block, rect.bottom() - gap),
        );
        painter.rect_filled(bar, CornerRadius::ZERO, palette.bright_control_text);
    }
    paint_tracker_bevel_rect(painter, rect, false, palette);
}

pub fn draw_vgui_property_sheet(
    ui: &mut egui::Ui,
    sheet: &mut VguiPropertySheetState,
    palette: VguiPalette,
    body: impl FnOnce(&mut egui::Ui, usize),
) {
    ui.with_layout(egui::Layout::left_to_right(Align::Min), |ui| {
        for (idx, title) in sheet.tabs.iter().enumerate() {
            if crate::ui::vgui_theme::vgui_tab(ui, title, sheet.active_tab == idx, palette) {
                sheet.active_tab = idx;
            }
        }
    });
    let frame_resp = egui::Frame::NONE
        .fill(palette.control_bg)
        .inner_margin(egui::Margin::same(10))
        .stroke(Stroke::new(1.0, palette.border_dark))
        .show(ui, |ui| {
            body(ui, sheet.active_tab);
        });
    paint_vgui_bevel(ui.painter(), frame_resp.response.rect, false, palette);
}

/// Shared render context for pixel-exact `TrackerScheme.res` `.res`-driven controls.
#[derive(Clone, Copy)]
pub struct TrackerCtx<'a> {
    pub ctx: &'a egui::Context,
    pub vfs: Option<&'a Vfs>,
    pub palette: VguiPalette,
    pub screen_h: u32,
    pub scale: f32,
    /// The keyboard of the window the controls stand in. Without it they know the mouse alone.
    pub focus: Option<&'a RefCell<WindowFocus>>,
}

/// What the keyboard of a window has for a control.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Keyboard {
    pub has: bool,
    /// ENTER presses the button.
    pub default: bool,
    /// ENTER has pressed it.
    pub pressed: bool,
}

/// `rect` with its edges on whole pixels.
pub(super) fn whole(rect: Rect) -> Rect {
    Rect::from_min_max(
        Pos2::new(rect.left().round(), rect.top().round()),
        Pos2::new(rect.right().round(), rect.bottom().round()),
    )
}

impl<'a> TrackerCtx<'a> {
    /// `n` pixels of the layout files on this screen, cut off to whole ones like the original does
    /// it (GameUI.dll 0x100483f0).
    pub fn t(&self, n: f32) -> f32 {
        // The scale is a height through 720, and `f32` has lost the end of it.
        let tall = f64::from(self.scale) * 720.0;
        let tall = if (tall - tall.round()).abs() < 1e-3 {
            tall.round()
        } else {
            tall
        };
        (tall / 720.0 * f64::from(n)).trunc() as f32
    }

    /// Tells the window about a control that is drawn, and gives what its keys do with it.
    pub(super) fn keyboard(&self, id: &str, button: bool, enabled: bool) -> Keyboard {
        let Some(focus) = self.focus else {
            return Keyboard::default();
        };
        let mut focus = focus.borrow_mut();
        focus.stop(id, button, enabled);
        Keyboard {
            has: enabled && focus.has(id),
            default: focus.default_button() == Some(id),
            pressed: enabled && focus.take_press(id),
        }
    }

    pub fn fonts<'r>(&self, rt: &'r VguiRuntime) -> &'r SchemeFontSet {
        &rt.tracker_scheme.fonts
    }
}

/// Paint a crisp 1px pixel-aligned VGUI2 bevel using `rect_filled` (avoids AA blur on edges).
pub fn paint_tracker_bevel_rect(
    painter: &egui::Painter,
    rect: Rect,
    raised: bool,
    palette: VguiPalette,
) {
    paint_vgui_bevel(painter, rect, raised, palette);
}

#[allow(clippy::too_many_arguments)]
pub fn paint_tracker_label_rect(
    painter: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    rect: Rect,
    text: &str,
    font_name: &str,
    align: TextAlignment,
    color: Color32,
    wrap: bool,
    enabled: bool,
) {
    if text.is_empty() {
        return;
    }
    let fonts = rt.tracker_scheme.fonts.clone();
    let fname = if font_name.trim().is_empty() {
        "Default"
    } else {
        font_name
    };
    if !enabled {
        let shadow_col = DISABLED_SHADOW;
        let dis_col = DISABLED_TEXT;
        rt.font_atlas.paint_wrapped_text_with_scale(
            painter,
            tc.ctx,
            tc.vfs,
            &fonts,
            "tracker",
            fname,
            tc.screen_h,
            rect.translate(Vec2::splat(tc.scale.trunc())),
            text,
            shadow_col,
            align,
            wrap,
            tc.scale,
        );
        rt.font_atlas.paint_wrapped_text_with_scale(
            painter,
            tc.ctx,
            tc.vfs,
            &fonts,
            "tracker",
            fname,
            tc.screen_h,
            rect,
            text,
            dis_col,
            align,
            wrap,
            tc.scale,
        );
        return;
    }
    rt.font_atlas.paint_wrapped_text_with_scale(
        painter,
        tc.ctx,
        tc.vfs,
        &fonts,
        "tracker",
        fname,
        tc.screen_h,
        rect,
        text,
        color,
        align,
        wrap,
        tc.scale,
    );
}

/// The two colours of the sunken text of a control that is off.
pub(super) const DISABLED_SHADOW: Color32 = Color32::from_rgb(117, 128, 111);
pub(super) const DISABLED_TEXT: Color32 = Color32::from_rgb(40, 46, 34);

/// A picture file of the menu's controls in whole pixels, scaled like the original does it.
pub(super) fn paint_tracker_icon(
    painter: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    file: &str,
    min: Pos2,
    size: Vec2,
) -> bool {
    let Some(tex) = rt.ensure_scaled_texture(tc.ctx, tc.vfs, file, size) else {
        return false;
    };
    painter.image(
        tex.id(),
        Rect::from_min_size(min, size),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    true
}

/// The dots in the lower right corner of a window whose size can be changed
/// (`GripPanel`, GameUI.dll 0x100535c0).
pub fn paint_tracker_size_grip(
    painter: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    window: Rect,
    icon: f32,
) {
    let Some(tex) = rt.ensure_texture(tc.ctx, tc.vfs, "resource/icon_resizer.tga") else {
        return;
    };
    let corner = Vec2::splat((18.0 * tc.scale).trunc());
    painter.image(
        tex.id(),
        Rect::from_min_size(window.max - corner, Vec2::splat(icon)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// Paint a crisp 1-bit `Marlett` symbol glyph (`CLOSE`, `CHECK`, arrows) via `font_atlas`,
/// returning `true` when the font glyph was rendered.
#[allow(clippy::too_many_arguments)]
pub fn paint_marlett_symbol_in_rect(
    painter: &egui::Painter,
    ctx: &egui::Context,
    rt: &mut VguiRuntime,
    vfs: Option<&Vfs>,
    screen_h: u32,
    scale: f32,
    rect: Rect,
    ch: char,
    color: Color32,
) -> bool {
    let fonts = rt.tracker_scheme.fonts.clone();
    let has_marlett = fonts.resolve("Marlett", screen_h).is_some()
        && vfs.is_some_and(|v| v.exists("resource/marlett.ttf"));
    if !has_marlett {
        return false;
    }
    let mut buf = [0u8; 4];
    let s = ch.encode_utf8(&mut buf);
    let sz = rt.font_atlas.paint_text_with_scale(
        painter,
        ctx,
        vfs,
        &fonts,
        "tracker",
        "Marlett",
        screen_h,
        rect,
        s,
        color,
        TextAlignment::Center,
        false,
        scale,
    );
    sz.x > 0.0 && sz.y > 0.0
}

/// Paint a crisp 1-bit `Marlett` symbol glyph (`CLOSE`, `CHECK`, arrows) via `font_atlas`,
/// returning `true` when the font glyph was rendered.
pub fn paint_tracker_marlett_glyph(
    painter: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    rect: Rect,
    ch: char,
    color: Color32,
) -> bool {
    paint_marlett_symbol_in_rect(
        painter,
        tc.ctx,
        rt,
        tc.vfs,
        tc.screen_h,
        tc.scale,
        rect,
        ch,
        color,
    )
}

/// Window frame titlebar button kinds backed by retail `Marlett` glyphs (`'0'`, `'1'`, `'2'`, `'r'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameTitleButtonKind {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl FrameTitleButtonKind {
    const fn icon(self) -> &'static str {
        match self {
            Self::Minimize => "resource/icon_minimize.tga",
            Self::Maximize => "resource/icon_maximize.tga",
            Self::Restore => "resource/icon_restore.tga",
            Self::Close => "resource/icon_close.tga",
        }
    }

    pub const fn marlett_glyph(self) -> char {
        match self {
            Self::Minimize => MarlettGlyph::MINIMIZE,
            Self::Maximize => MarlettGlyph::MAXIMIZE,
            Self::Restore => MarlettGlyph::RESTORE,
            Self::Close => MarlettGlyph::CLOSE,
        }
    }
}

/// Scrollbar / directional button arrow backed by retail `Marlett` glyphs (`'3'`, `'4'`, `'5'`, `'6'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollBarArrowDir {
    Left,
    Right,
    Up,
    Down,
}

impl ScrollBarArrowDir {
    /// The picture of the arrow and its size.
    const fn icon(self) -> (&'static str, Vec2) {
        match self {
            Self::Left => ("resource/icon_left.tga", Vec2::new(13.0, 13.0)),
            Self::Right => ("resource/icon_right.tga", Vec2::new(13.0, 13.0)),
            Self::Up => ("resource/icon_up.tga", Vec2::new(9.0, 6.0)),
            Self::Down => ("resource/icon_down.tga", Vec2::new(9.0, 6.0)),
        }
    }

    pub const fn marlett_glyph(self) -> char {
        match self {
            Self::Left => MarlettGlyph::ARROW_LEFT,
            Self::Right => MarlettGlyph::ARROW_RIGHT,
            Self::Up => MarlettGlyph::ARROW_UP,
            Self::Down => MarlettGlyph::ARROW_DOWN,
        }
    }
}

/// Draw a VGUI2 frame titlebar control button (`Minimize` `'0'`, `Maximize` `'1'`, `Restore` `'2'`,
/// `Close` `'r'`) using `Marlett` symbol glyphs, falling back to lines only when `marlett.ttf` is
/// absent from VFS.
pub fn draw_tracker_frame_button(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    kind: FrameTitleButtonKind,
) -> bool {
    let r = Rect::from_min_max(
        Pos2::new(rect.left().round(), rect.top().round()),
        Pos2::new(rect.right().round(), rect.bottom().round()),
    );
    let resp = ui.interact(r, ui.make_persistent_id(id_salt), Sense::click());
    let down = resp.is_pointer_button_down_on();
    let bg = if down {
        tc.palette.window_bg
    } else if resp.hovered() {
        tc.palette.control_dark_bg
    } else {
        tc.palette.control_bg
    };
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::ZERO, bg);
    paint_vgui_small_button_bevel(p, r, !down, tc.palette);
    let fg = if resp.hovered() {
        tc.palette.bright_text
    } else {
        Color32::from_rgb(200, 206, 195)
    };
    // The picture stands two to the right and one down, rounded up (GameUI.dll 0x10054530).
    // Pressed, the border moves it by one more.
    let pressed = if down { tc.scale.ceil() } else { 0.0 };
    let inset = Vec2::new((2.0 * tc.scale).ceil(), tc.scale.ceil()) + Vec2::splat(pressed);
    let size = Vec2::splat((16.0 * tc.scale).trunc());
    if !paint_tracker_icon(p, rt, tc, kind.icon(), r.min + inset, size)
        && !paint_tracker_marlett_glyph(p, rt, tc, r, kind.marlett_glyph(), fg)
    {
        let c = r.center();
        let half = (3.5 * tc.scale).round().max(3.0);
        let s = Stroke::new((1.5 * tc.scale).max(1.2), fg);
        match kind {
            FrameTitleButtonKind::Close => {
                p.line_segment([c + Vec2::new(-half, -half), c + Vec2::new(half, half)], s);
                p.line_segment([c + Vec2::new(half, -half), c + Vec2::new(-half, half)], s);
            }
            FrameTitleButtonKind::Minimize => {
                p.line_segment([c + Vec2::new(-half, half), c + Vec2::new(half, half)], s);
            }
            FrameTitleButtonKind::Maximize | FrameTitleButtonKind::Restore => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::splat(half * 2.0)),
                    0.0,
                    s,
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
    resp.clicked()
}

/// Draw a directional VGUI2 scrollbar arrow button (`'3'`/`'4'`/`'5'`/`'6'`) using `Marlett`,
/// falling back to a geometric triangle only when `marlett.ttf` is absent.
pub fn draw_tracker_scrollbar_arrow(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    dir: ScrollBarArrowDir,
) -> bool {
    let r = Rect::from_min_max(
        Pos2::new(rect.left().round(), rect.top().round()),
        Pos2::new(rect.right().round(), rect.bottom().round()),
    );
    let resp = ui.interact(r, ui.make_persistent_id(id_salt), Sense::click());
    let down = resp.is_pointer_button_down_on();
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::ZERO, tc.palette.control_bg);
    paint_vgui_small_button_bevel(p, r, !down, tc.palette);
    let tri_col = tc.palette.base_text;
    let (file, icon) = dir.icon();
    let size = Vec2::new((icon.x * tc.scale).trunc(), (icon.y * tc.scale).trunc());
    // In the middle, moved by the inset of the border: 1 0 up and 2 2 pressed.
    let border = if down {
        Vec2::splat(2.0)
    } else {
        Vec2::new(1.0, 0.0)
    };
    let place = r.min
        + Vec2::new(
            ((r.width() - (icon.x * tc.scale).ceil()) * 0.5).trunc() + (border.x * tc.scale).ceil(),
            ((r.height() - (icon.y * tc.scale).ceil()) * 0.5).trunc()
                + (border.y * tc.scale).ceil(),
        );
    if !paint_tracker_icon(p, rt, tc, file, place, size)
        && !paint_tracker_marlett_glyph(p, rt, tc, r, dir.marlett_glyph(), tri_col)
    {
        let s = tc.scale;
        let tw = (3.5 * s).round().max(2.5);
        let th = (2.5 * s).round().max(2.0);
        let c = r.center();
        let pts = match dir {
            ScrollBarArrowDir::Up => vec![
                Pos2::new(c.x, c.y - th * 0.6),
                Pos2::new(c.x + tw, c.y + th * 0.6),
                Pos2::new(c.x - tw, c.y + th * 0.6),
            ],
            ScrollBarArrowDir::Down => vec![
                Pos2::new(c.x - tw, c.y - th * 0.6),
                Pos2::new(c.x + tw, c.y - th * 0.6),
                Pos2::new(c.x, c.y + th * 0.6),
            ],
            ScrollBarArrowDir::Left => vec![
                Pos2::new(c.x - th * 0.6, c.y),
                Pos2::new(c.x + th * 0.6, c.y - tw),
                Pos2::new(c.x + th * 0.6, c.y + tw),
            ],
            ScrollBarArrowDir::Right => vec![
                Pos2::new(c.x + th * 0.6, c.y),
                Pos2::new(c.x - th * 0.6, c.y - tw),
                Pos2::new(c.x - th * 0.6, c.y + tw),
            ],
        };
        p.add(egui::Shape::convex_polygon(pts, tri_col, Stroke::NONE));
    }
    resp.clicked()
}

pub fn draw_tracker_close_button(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
) -> bool {
    draw_tracker_frame_button(ui, rt, tc, id_salt, rect, FrameTitleButtonKind::Close)
}

/// The place of the close button of a `vgui2::Frame` (GameUI.dll 0x10055380).
pub fn tracker_close_button_rect(window: Rect, scale: f32) -> Rect {
    let scaled = |v: f32| (v * scale).trunc();
    Rect::from_min_size(
        Pos2::new(
            window.right() - scaled(5.0) - scaled(20.0),
            window.top() + scaled(8.0),
        ),
        Vec2::splat(scaled(18.0)),
    )
}

/// The Steam icon and the caption of a `vgui2::Frame` (GameUI.dll 0x10055090 and 0x10055380).
pub fn paint_tracker_title(
    painter: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    window: Rect,
    title: &str,
    icon: Option<&TextureHandle>,
) {
    let scaled = |v: f32| (v * tc.scale).trunc();
    if let Some(icon) = icon {
        // The icon stands in the middle of its button, which is 18 high.
        let top = scaled(8.0) + ((scaled(18.0) - scaled(16.0)) * 0.5).trunc();
        painter.image(
            icon.id(),
            Rect::from_min_size(
                window.min + Vec2::new(scaled(7.0), top),
                Vec2::splat(scaled(16.0)),
            ),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let place = Rect::from_min_size(
        window.min + Vec2::new(scaled(28.0), scaled(9.0)),
        Vec2::new((window.width() - 72.0 * tc.scale).trunc(), scaled(22.0)),
    );
    paint_tracker_label_rect(
        painter,
        rt,
        tc,
        place,
        title,
        "DefaultBold",
        TextAlignment::NorthWest,
        tc.palette.bright_text,
        false,
        true,
    );
}

/// The [`egui::TextEdit`] inside a [`draw_tracker_text_entry_rect`] of this `ui`.
pub fn tracker_text_entry_id(ui: &egui::Ui, id_salt: &str) -> egui::Id {
    ui.make_persistent_id(id_salt).with("te")
}

/// Gives a [`draw_tracker_text_entry_rect`] of this `ui` the cursor.
pub fn focus_tracker_text_entry(ui: &egui::Ui, id_salt: &str) {
    let id = tracker_text_entry_id(ui, id_salt);
    ui.memory_mut(|m| m.request_focus(id));
}

/// Puts the cursor of a text entry behind the letter `to`; the letters from `from` on are selected.
pub fn set_tracker_text_cursor(ctx: &egui::Context, id: egui::Id, from: usize, to: usize) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let range = CCursorRange::two(CCursor::new(from), CCursor::new(to));
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
}

/// How far the text stands from the left edge of a text entry, at every size of the screen.
const ENTRY_INDENT: f32 = 3.0;

/// What a text entry keeps from picture to picture.
#[derive(Clone, Copy, Default)]
struct EntryState {
    /// The first letter in sight.
    first: usize,
    /// When something was last typed: the cursor blinks from then on.
    typed_at: f64,
    /// Where the pointer began to select.
    anchor: Option<usize>,
}

/// The font of a text entry, for text of which only parts are measured and painted.
struct EntryFont<'a> {
    tc: &'a TrackerCtx<'a>,
    fonts: SchemeFontSet,
    tall: f32,
}

impl<'a> EntryFont<'a> {
    fn new(rt: &mut VguiRuntime, tc: &'a TrackerCtx<'a>) -> Self {
        let mut font = Self {
            tc,
            fonts: rt.tracker_scheme.fonts.clone(),
            tall: 0.0,
        };
        font.tall = font.size(rt, "").y;
        font
    }

    fn size(&self, rt: &mut VguiRuntime, text: &str) -> Vec2 {
        rt.font_atlas.measure_text_with_scale(
            self.tc.ctx,
            self.tc.vfs,
            &self.fonts,
            "tracker",
            "Default",
            self.tc.screen_h,
            text,
            self.tc.scale,
        )
    }

    /// The width of the letters `from..to` of `text`.
    fn width(&self, rt: &mut VguiRuntime, text: &str, from: usize, to: usize) -> f32 {
        self.size(rt, &letters(text, from, to)).x
    }

    fn paint(&self, rt: &mut VguiRuntime, p: &egui::Painter, at: Pos2, text: &str, color: Color32) {
        rt.font_atlas.paint_text_with_scale(
            p,
            self.tc.ctx,
            self.tc.vfs,
            &self.fonts,
            "tracker",
            "Default",
            self.tc.screen_h,
            Rect::from_min_max(at, p.clip_rect().max.max(at)),
            text,
            color,
            TextAlignment::NorthWest,
            false,
            self.tc.scale,
        );
    }
}

fn letters(text: &str, from: usize, to: usize) -> String {
    text.chars()
        .skip(from)
        .take(to.saturating_sub(from))
        .collect()
}

fn is_press(event: &egui::Event, wanted: Key) -> bool {
    matches!(event, egui::Event::Key { key, pressed: true, .. } if *key == wanted)
}

/// The word at the letter `at`: from the last blank before it to the next one.
fn word_around(text: &str, at: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let at = at.min(chars.len());
    let blank = |c: &char| c.is_whitespace();
    let start = chars[..at].iter().rposition(blank).map_or(0, |i| i + 1);
    let len = chars[at..].iter().position(blank);
    (start, len.map_or(chars.len(), |len| at + len))
}

/// The text of a text entry without the cursor, or of a combo box.
pub(super) struct EntryLine<'a> {
    pub text: &'a str,
    /// The text of a combo box with the keyboard is selected.
    pub selected: bool,
    pub enabled: bool,
}

/// Paints the line of the box `r` up to `right`. One that is too long ends in dots.
pub(super) fn paint_entry_line(
    ui: &egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    r: Rect,
    right: f32,
    line: &EntryLine<'_>,
) {
    let font = EntryFont::new(rt, tc);
    let start = Pos2::new(
        r.left() + ENTRY_INDENT,
        r.top() + (r.height() * 0.5).trunc() - (font.tall * 0.5).trunc(),
    );
    let room = right - r.left() - 2.0 * ENTRY_INDENT;
    let inside = ui.painter_at(r.shrink(1.0).intersect(ui.clip_rect()));
    let mut text = line.text.to_string();
    if font.size(rt, &text).x > room {
        while !text.is_empty() && font.size(rt, &text).x + font.size(rt, "...").x > room {
            text.pop();
        }
        text.push_str("...");
    }
    let color = if !line.enabled {
        DISABLED_SHADOW
    } else if line.selected {
        let size = Vec2::new(font.size(rt, &text).x, font.tall + 1.0);
        let place = Rect::from_min_size(start, size);
        inside.rect_filled(place, CornerRadius::ZERO, tc.palette.selection_bg);
        tc.palette.bright_text
    } else {
        tc.palette.base_text
    };
    font.paint(rt, &inside, start, &text, color);
}

/// `vgui2::TextEntry` (GameUI.dll 0x100650e0). Gives whether something was typed.
#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_text_entry_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    text: &mut String,
    password: bool,
    numeric_only: bool,
    enabled: bool,
) -> bool {
    /// The cursor is there for so long, then away for as long.
    const BLINK: f64 = 0.4;
    let r = Rect::from_min_max(
        Pos2::new(rect.left().round(), rect.top().round()),
        Pos2::new(rect.right().round(), rect.bottom().round()),
    );
    ui.painter()
        .rect_filled(r, CornerRadius::ZERO, tc.palette.window_bg);
    paint_tracker_bevel_rect(ui.painter(), r, false, tc.palette);

    let edit_id = tracker_text_entry_id(ui, id_salt);
    if tc.focus.is_some() {
        // The window says who has the keyboard, and egui follows.
        let has = tc.keyboard(id_salt, false, enabled).has;
        ui.memory_mut(|m| {
            if has {
                m.request_focus(edit_id);
            } else {
                m.surrender_focus(edit_id);
            }
        });
    }
    let font = EntryFont::new(rt, tc);
    let start = Pos2::new(
        r.left() + ENTRY_INDENT,
        r.top() + (r.height() * 0.5).trunc() - (font.tall * 0.5).trunc(),
    );
    let room = r.width() - 2.0 * ENTRY_INDENT;
    let inside = ui.painter_at(r.shrink(1.0).intersect(ui.clip_rect()));
    let as_shown = |text: &str| {
        if password {
            "*".repeat(text.chars().count())
        } else {
            text.to_string()
        }
    };
    let state_id = edit_id.with("state");
    let mut state: EntryState = tc.ctx.data(|d| d.get_temp(state_id)).unwrap_or_default();
    let has_focus = enabled && ui.memory(|m| m.has_focus(edit_id));
    let mut changed = false;
    let mut cursor = None;
    if has_focus {
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            // It takes the keys; what is seen is painted below, letter by letter as in the game.
            ui.visuals_mut().text_cursor.stroke.width = 0.0;
            ui.visuals_mut().selection.bg_fill = Color32::TRANSPARENT;
            let out = egui::TextEdit::singleline(text)
                .id(edit_id)
                .frame(egui::Frame::NONE)
                .password(password)
                .text_color(Color32::TRANSPARENT)
                .font(FontId::proportional((13.0 * tc.scale).round()))
                .desired_width(room)
                .show(ui);
            if out.response.changed() {
                if numeric_only {
                    let before = text.len();
                    text.retain(|c| c.is_ascii_digit() || c == '.');
                    if text.len() != before {
                        rt.push_ui_sound(VguiUiSound::Rejected);
                    }
                }
                changed = true;
            }
            if tc.focus.is_some() {
                // These have moved the cursor, so they do not move the focus as well.
                for key in [Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End] {
                    ui.input_mut(|i| i.events.retain(|e| !is_press(e, key)));
                }
            }
            let count = text.chars().count();
            cursor = out.cursor_range.map(|range| {
                let at = |c: CCursor| usize::from(c.index).min(count);
                (at(range.secondary), at(range.primary))
            });
        });
    } else {
        state.first = 0;
    }

    let shown = as_shown(text);
    let count = shown.chars().count();
    if enabled {
        let hit = ui.interact(r, edit_id.with("hit"), Sense::click_and_drag());
        let pressed = tc.ctx.input(|i| i.pointer.primary_pressed());
        if hit.is_pointer_button_down_on()
            && let Some(pos) = hit.interact_pointer_pos()
        {
            // The right half of a letter belongs to the next one.
            let mut at = state.first;
            let mut x = start.x;
            while at < count {
                let wide = font.width(rt, &shown, at, at + 1);
                if pos.x < x + wide * 0.5 {
                    break;
                }
                x += wide;
                at += 1;
            }
            let twice = crate::ui::double_click::double_press(tc.ctx);
            if twice.is_some_and(|pos| r.contains(pos)) {
                state.anchor = None;
                cursor = Some(word_around(&shown, at));
            } else if pressed {
                state.anchor = Some(at);
                cursor = Some((at, at));
            } else if let Some(anchor) = state.anchor {
                cursor = Some((anchor, at));
            }
            if let Some((from, to)) = cursor {
                set_tracker_text_cursor(tc.ctx, edit_id, from, to);
            }
        }
        if let Some(focus) = tc.focus.filter(|_| pressed && hit.contains_pointer()) {
            focus.borrow_mut().give(id_salt);
        }
        // egui takes the focus away when a click ends.
        if hit.is_pointer_button_down_on() || hit.clicked() || hit.drag_stopped() {
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
    }

    let Some((from, to)) = cursor else {
        let line = EntryLine {
            text: &shown,
            selected: false,
            enabled,
        };
        paint_entry_line(ui, rt, tc, r, r.right(), &line);
        tc.ctx.data_mut(|d| d.insert_temp(state_id, state));
        return false;
    };

    // A text that is too long moves until the cursor is in sight.
    state.first = state.first.min(to);
    while state.first < to && font.width(rt, &shown, state.first, to) > room {
        state.first += 1;
    }
    let first = state.first;
    let (low, high) = (from.min(to).max(first), from.max(to).max(first));
    let mut x = start.x;
    let parts = [
        (first, low, tc.palette.base_text),
        (low, high, tc.palette.bright_text),
        (high, count, tc.palette.base_text),
    ];
    for (i, (from, to, color)) in parts.into_iter().enumerate() {
        let part = letters(&shown, from, to);
        let wide = font.size(rt, &part).x;
        if i == 1 && wide > 0.0 {
            let place =
                Rect::from_min_size(Pos2::new(x, start.y), Vec2::new(wide, font.tall + 1.0));
            inside.rect_filled(place, CornerRadius::ZERO, tc.palette.selection_bg);
        }
        font.paint(rt, &inside, Pos2::new(x, start.y), &part, color);
        x += wide;
    }

    let (now, acted) = tc.ctx.input(|i| {
        let acts = |e: &egui::Event| {
            matches!(
                e,
                egui::Event::Text(_)
                    | egui::Event::Key { pressed: true, .. }
                    | egui::Event::PointerButton { pressed: true, .. }
            )
        };
        (i.time, i.events.iter().any(acts))
    });
    if acted || !has_focus {
        state.typed_at = now;
    }
    if ((now - state.typed_at) / BLINK) as i64 % 2 == 0 {
        let place = Rect::from_min_size(
            start + Vec2::new(font.width(rt, &shown, first, to), 0.0),
            Vec2::new(1.0, font.tall),
        );
        inside.rect_filled(place, CornerRadius::ZERO, tc.palette.base_text);
    }
    tc.ctx
        .request_repaint_after(std::time::Duration::from_secs_f64(BLINK / 4.0));
    tc.ctx.data_mut(|d| d.insert_temp(state_id, state));
    changed
}

/// The columns, rows and look of a [`draw_tracker_list_view`].
pub struct TrackerListView<'a> {
    /// Titles and unscaled widths; the last column takes the rest of the list.
    pub columns: &'a [(&'a str, f32)],
    pub rows: &'a [Vec<String>],
    /// Shown while there are no rows.
    pub empty_text: &'a str,
}

/// Where the keys of a list go from the row `at` (0x1006c890). `top` is the first row on a page of
/// `page` rows.
fn list_key_target(key: egui::Key, at: Option<usize>, top: usize, page: usize) -> Option<usize> {
    let at = at.unwrap_or(0);
    let bottom = (top + page).saturating_sub(1);
    Some(match key {
        egui::Key::Home => 0,
        egui::Key::End => usize::MAX,
        egui::Key::PageUp if at > top => top,
        egui::Key::PageUp => (at + 1).saturating_sub(page),
        egui::Key::PageDown if at < bottom => bottom,
        egui::Key::PageDown => (at + page).saturating_sub(1),
        egui::Key::ArrowUp => at.saturating_sub(1),
        egui::Key::ArrowDown => at + 1,
        _ => return None,
    })
}

/// A `vgui2::ListPanel` as GameUI.dll draws it (0x1006da10, 0x1006d670). Gives the row that was
/// clicked twice.
pub fn draw_tracker_list_view(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    list: &TrackerListView<'_>,
    selected_row: &mut Option<usize>,
) -> Option<usize> {
    let scaled = |v: f32| (v * tc.scale).trunc();
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::ZERO, tc.palette.window_bg);
    let list_id = ui.make_persistent_id(id_salt);

    // The rows and the last title end two pixels before the scroll bar's column would.
    let right = rect.left() + 2.0 + rect.width() - scaled(20.0);
    let sort_id = list_id.with("sort");
    let mut sort: Option<(usize, ListSortDir)> = tc.ctx.data(|d| d.get_temp(sort_id));
    let mut lefts = Vec::with_capacity(list.columns.len());
    let mut x = rect.left() + 1.0;
    for (i, (title, width)) in list.columns.iter().enumerate() {
        lefts.push(x);
        let end = if i + 1 == list.columns.len() {
            right
        } else {
            x + scaled(*width).max(scaled(20.0))
        };
        let head = Rect::from_min_max(
            Pos2::new(x, rect.top() + 1.0),
            Pos2::new(end, rect.top() + 1.0 + scaled(18.0)),
        );
        let hit = ui.interact(head, list_id.with(("title", i)), Sense::click());
        if hit.clicked() {
            let next = next_list_sort(sort, i);
            tc.ctx.data_mut(|d| d.insert_temp(sort_id, next));
            sort = Some(next);
        }
        p.rect_filled(head, CornerRadius::ZERO, tc.palette.control_bg);
        paint_tracker_bevel_rect(&p, head, !hit.is_pointer_button_down_on(), tc.palette);
        paint_tracker_label_rect(
            &p,
            rt,
            tc,
            Rect::from_min_max(head.min + Vec2::new(scaled(5.0), 0.0), head.max),
            title,
            "DefaultSmall",
            TextAlignment::West,
            tc.palette.bright_text,
            false,
            true,
        );
        x = end;
    }

    let fonts = rt.tracker_scheme.fonts.clone();
    let row_h = rt
        .font_atlas
        .measure_text_with_scale(
            tc.ctx,
            tc.vfs,
            &fonts,
            "tracker",
            "Default",
            tc.screen_h,
            "",
            tc.scale,
        )
        .y
        + 2.0;
    let first = rect.top() + 1.0 + scaled(20.0) + scaled(1.0);
    let on_page = (((rect.height() - scaled(20.0)) / row_h).floor() as usize).max(1);
    let off_id = list_id.with("offset");
    let mut offset: usize = tc.ctx.data(|d| d.get_temp(off_id)).unwrap_or(0);

    let body = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, first),
        Pos2::new(right, rect.bottom() - 1.0),
    );
    let hit = ui.interact(body, list_id.with("body"), Sense::click());
    if ui.rect_contains_pointer(rect) {
        offset = offset.saturating_add_signed(-wheel_notches(tc.ctx) * WHEEL_ROWS);
    }

    let order = list_sort_order(list.rows, sort);
    let at = |selected: Option<usize>| order.iter().position(|&row| Some(row) == selected);
    let has_keys = tc.focus.is_some_and(|focus| {
        let mut focus = focus.borrow_mut();
        focus.stop(id_salt, false, true);
        if hit.is_pointer_button_down_on() {
            focus.give(id_salt);
        }
        focus.has(id_salt)
    });
    if has_keys && !order.is_empty() {
        for key in [
            egui::Key::Home,
            egui::Key::End,
            egui::Key::PageUp,
            egui::Key::PageDown,
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
        ] {
            while take_key(tc.ctx, key) {
                if let Some(row) = list_key_target(key, at(*selected_row), offset, on_page) {
                    let row = row.min(order.len() - 1);
                    *selected_row = Some(order[row]);
                    offset = offset.clamp((row + 1).saturating_sub(on_page), row);
                }
            }
        }
    }

    let bar = Rect::from_min_max(
        Pos2::new(right, rect.top() + 1.0),
        Pos2::new(right + scaled(18.0), rect.bottom() - 1.0),
    );
    let range = ScrollRange {
        first: offset,
        page: on_page,
        all: list.rows.len(),
    };
    offset = draw_tracker_scroll_bar(ui, rt, tc, id_salt, bar, range);
    tc.ctx.data_mut(|d| d.insert_temp(off_id, offset));

    let rows = p.with_clip_rect(body.intersect(p.clip_rect()));
    let mut twice = None;
    for (line, &row) in order.iter().skip(offset).take(on_page + 1).enumerate() {
        let top = first + line as f32 * row_h;
        let cell = Rect::from_min_max(
            Pos2::new(rect.left() + 2.0 + scaled(2.0), top),
            Pos2::new(right, top + row_h - 1.0),
        );
        let whole = Rect::from_min_max(
            Pos2::new(body.left(), top),
            Pos2::new(body.right(), top + row_h),
        );
        let pressed = hit.is_pointer_button_down_on()
            && hit
                .interact_pointer_pos()
                .is_some_and(|pos| whole.contains(pos));
        if pressed {
            *selected_row = Some(row);
        }
        if hit.is_pointer_button_down_on()
            && crate::ui::double_click::double_press(tc.ctx).is_some_and(|pos| whole.contains(pos))
        {
            twice = Some(row);
        }
        let selected = *selected_row == Some(row);
        if selected {
            let color = if has_keys {
                tc.palette.selection_bg
            } else {
                Color32::from_rgb(40, 46, 34)
            };
            rows.rect_filled(cell, CornerRadius::ZERO, color);
        }
        for (i, text) in list.rows[row].iter().enumerate().take(lefts.len()) {
            let left = lefts[i] + 1.0 + scaled(2.0);
            let end = lefts.get(i + 1).copied().unwrap_or(right);
            let place = Rect::from_min_max(
                Pos2::new(left + 3.0, top),
                Pos2::new((end - scaled(5.0)).max(left), top + row_h - 1.0),
            );
            paint_tracker_label_rect(
                &rows.with_clip_rect(place.intersect(rows.clip_rect())),
                rt,
                tc,
                place,
                text,
                "Default",
                TextAlignment::West,
                if selected {
                    tc.palette.bright_text
                } else {
                    tc.palette.base_text
                },
                false,
                true,
            );
        }
    }
    if list.rows.is_empty() {
        let place = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0 + scaled(8.0), first + scaled(4.0)),
            body.max,
        );
        paint_tracker_label_rect(
            &p,
            rt,
            tc,
            place,
            list.empty_text,
            "Default",
            TextAlignment::NorthWest,
            tc.palette.dim_text,
            false,
            true,
        );
    }
    paint_tracker_bevel_rect(&p, rect, false, tc.palette);
    twice
}

#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_list_panel_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    columns: &[(&str, f32)],
    rows: &[Vec<String>],
    selected_row: &mut Option<usize>,
) -> Option<usize> {
    let r = Rect::from_min_max(
        Pos2::new(rect.left().round(), rect.top().round()),
        Pos2::new(rect.right().round(), rect.bottom().round()),
    );
    let s = tc.scale;
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::ZERO, tc.palette.window_bg);
    paint_tracker_bevel_rect(p, r, false, tc.palette);

    let inner = r.shrink(1.0);
    let hdr_h = (22.0 * s).round();
    let row_h = (18.0 * s).round();
    let sb_w = (16.0 * s).round();

    let hdr_rect = Rect::from_min_size(
        inner.min,
        Vec2::new((inner.width() - sb_w).max(20.0), hdr_h),
    );
    let fonts = rt.tracker_scheme.fonts.clone();
    let list_id = ui.make_persistent_id(id_salt);
    let sort_id = list_id.with("sort");
    let mut sort: Option<(usize, ListSortDir)> = tc
        .ctx
        .data(|d| d.get_temp::<(usize, bool)>(sort_id))
        .map(|(c, asc)| {
            (
                c,
                if asc {
                    ListSortDir::Ascending
                } else {
                    ListSortDir::Descending
                },
            )
        });
    let mut col_x = hdr_rect.left() + (6.0 * s).round();
    for (col_idx, (title, w_unscaled)) in columns.iter().enumerate() {
        let cw = (*w_unscaled * s).round();
        let crect = Rect::from_min_size(
            Pos2::new(col_x, hdr_rect.top() - 1.0),
            Vec2::new(cw, hdr_h + 2.0),
        );
        // Retail `ListPanel` sorts on header click (ascending, then descending on a repeat).
        let hdr_hit = ui.interact(crect, list_id.with(("hdr", col_idx)), Sense::click());
        if hdr_hit.clicked() {
            sort = Some(next_list_sort(sort, col_idx));
            tc.ctx.data_mut(|d| {
                d.insert_temp(
                    sort_id,
                    (
                        sort.map_or(0, |(c, _)| c),
                        sort.is_none_or(|(_, dir)| dir == ListSortDir::Ascending),
                    ),
                )
            });
        }
        if let Some((sc, dir)) = sort
            && sc == col_idx
        {
            let ac = Pos2::new(crect.right() - (8.0 * s).round(), crect.center().y);
            let arrow_glyph = if dir == ListSortDir::Ascending {
                MarlettGlyph::SMALL_ARROW_UP
            } else {
                MarlettGlyph::SMALL_ARROW_DOWN
            };
            let arrow_r = Rect::from_center_size(ac, Vec2::splat((12.0 * s).round().max(10.0)));
            if !paint_tracker_marlett_glyph(
                p,
                rt,
                tc,
                arrow_r,
                arrow_glyph,
                tc.palette.bright_control_text,
            ) {
                let h = (2.5 * s).round().max(2.0);
                let w = (3.5 * s).round().max(2.5);
                let pts = if dir == ListSortDir::Ascending {
                    vec![
                        Pos2::new(ac.x, ac.y - h),
                        Pos2::new(ac.x + w, ac.y + h),
                        Pos2::new(ac.x - w, ac.y + h),
                    ]
                } else {
                    vec![
                        Pos2::new(ac.x - w, ac.y - h),
                        Pos2::new(ac.x + w, ac.y - h),
                        Pos2::new(ac.x, ac.y + h),
                    ]
                };
                p.add(egui::Shape::convex_polygon(
                    pts,
                    tc.palette.bright_control_text,
                    Stroke::NONE,
                ));
            }
        }
        rt.font_atlas.paint_text_with_scale(
            p,
            tc.ctx,
            tc.vfs,
            &fonts,
            "tracker",
            "DefaultSmall",
            tc.screen_h,
            crect,
            title,
            tc.palette.bright_control_text,
            TextAlignment::West,
            false,
            s,
        );
        col_x += cw;
    }

    let body_rect = Rect::from_min_max(Pos2::new(inner.left(), inner.top() + hdr_h), inner.max);
    let mut double_clicked = None;
    let order = list_sort_order(rows, sort);
    let scroll_id = list_id.with("scroll_off");
    let visible_rows = ((body_rect.height() / row_h).floor() as usize).max(1);
    let max_off = rows.len().saturating_sub(visible_rows);
    let mut scroll_off = tc
        .ctx
        .data(|d| d.get_temp::<usize>(scroll_id))
        .unwrap_or(0)
        .min(max_off);

    let list_hit = ui.interact(
        Rect::from_min_max(
            body_rect.min,
            Pos2::new(body_rect.right() - sb_w, body_rect.bottom()),
        ),
        list_id.with("body"),
        Sense::click(),
    );
    if list_hit.hovered() {
        let wheel = tc.ctx.input(|i| i.smooth_scroll_delta.y);
        if wheel.abs() > 2.0 {
            if wheel < 0.0 {
                scroll_off = (scroll_off + 2).min(max_off);
            } else {
                scroll_off = scroll_off.saturating_sub(2);
            }
        }
    }

    let clipped = p.with_clip_rect(Rect::from_min_max(
        body_rect.min,
        Pos2::new(body_rect.right() - sb_w, body_rect.bottom()),
    ));
    for vis_idx in 0..=visible_rows {
        let disp_idx = scroll_off + vis_idx;
        if disp_idx >= rows.len() {
            break;
        }
        // `selected_row` and the returned double-click are indices into `rows`, not display rows.
        let r_idx = order[disp_idx];
        let ry = body_rect.top() + vis_idx as f32 * row_h;
        let row_r = Rect::from_min_size(
            Pos2::new(body_rect.left(), ry),
            Vec2::new((body_rect.width() - sb_w).max(10.0), row_h),
        );
        if list_hit.clicked()
            && let Some(pos) = list_hit.interact_pointer_pos()
            && row_r.contains(pos)
        {
            *selected_row = Some(r_idx);
        }
        if list_hit.is_pointer_button_down_on()
            && let Some(pos) = crate::ui::double_click::double_press(tc.ctx)
            && row_r.contains(pos)
        {
            *selected_row = Some(r_idx);
            double_clicked = Some(r_idx);
        }
        let is_sel = *selected_row == Some(r_idx);
        if is_sel {
            clipped.rect_filled(row_r, 0.0, tc.palette.selection_bg);
        }
        let mut x = row_r.left() + (6.0 * s).round();
        let fg = if is_sel {
            tc.palette.bright_text
        } else {
            tc.palette.base_text
        };
        for (c_idx, (_, w_unscaled)) in columns.iter().enumerate() {
            let cw = (*w_unscaled * s).round();
            let val = rows[r_idx].get(c_idx).map(String::as_str).unwrap_or("");
            if !val.is_empty() {
                let crect = Rect::from_min_size(Pos2::new(x, ry), Vec2::new(cw, row_h));
                rt.font_atlas.paint_text_with_scale(
                    &clipped,
                    tc.ctx,
                    tc.vfs,
                    &fonts,
                    "tracker",
                    "Default",
                    tc.screen_h,
                    crect,
                    val,
                    fg,
                    TextAlignment::West,
                    false,
                    s,
                );
            }
            x += cw;
        }
    }

    // Scrollbar on right (`ControlDarkBG` track + beveled `ControlBG` buttons/thumb).
    let sb_rect = Rect::from_min_max(Pos2::new(inner.right() - sb_w, inner.top()), inner.max);
    p.rect_filled(sb_rect, 0.0, tc.palette.control_dark_bg);
    let btn_h = sb_w;
    let up_r = Rect::from_min_size(sb_rect.min, Vec2::new(sb_w, btn_h));
    let dn_r = Rect::from_min_size(
        Pos2::new(sb_rect.left(), sb_rect.bottom() - btn_h),
        Vec2::new(sb_w, btn_h),
    );
    let up_clicked = draw_tracker_scrollbar_arrow(
        ui,
        rt,
        tc,
        &format!("{id_salt}_sb_up"),
        up_r,
        ScrollBarArrowDir::Up,
    );
    let dn_clicked = draw_tracker_scrollbar_arrow(
        ui,
        rt,
        tc,
        &format!("{id_salt}_sb_dn"),
        dn_r,
        ScrollBarArrowDir::Down,
    );
    if up_clicked {
        scroll_off = scroll_off.saturating_sub(2);
    }
    if dn_clicked {
        scroll_off = (scroll_off + 2).min(max_off);
    }
    let track_h = (dn_r.top() - up_r.bottom()).max(8.0);
    if rows.len() > visible_rows {
        let thumb_h = (track_h * (visible_rows as f32 / rows.len() as f32))
            .clamp((16.0 * s).round(), track_h);
        let frac = if max_off > 0 {
            scroll_off as f32 / max_off as f32
        } else {
            0.0
        };
        let ty = up_r.bottom() + frac * (track_h - thumb_h);
        let thumb_r = Rect::from_min_size(
            Pos2::new(sb_rect.left(), ty.round()),
            Vec2::new(sb_w, thumb_h.round()),
        );
        let thumb_p = ui.painter();
        thumb_p.rect_filled(thumb_r, 0.0, tc.palette.control_bg);
        paint_tracker_bevel_rect(thumb_p, thumb_r, true, tc.palette);
    }
    tc.ctx.data_mut(|d| d.insert_temp(scroll_id, scroll_off));
    double_clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::vgui2::{draw_tracker_check_button_rect, draw_tracker_combo_box_rect};

    fn rows() -> Vec<Vec<String>> {
        [("b", "10"), ("a", "9"), ("c", "100")]
            .iter()
            .map(|(n, v)| vec![(*n).to_string(), (*v).to_string()])
            .collect()
    }

    #[test]
    fn progress_bar_lights_whole_blocks() {
        // The loading window of retail build 10210 at 1280x800: 288 wide, 8 of 24 blocks.
        assert_eq!(progress_blocks(288.0, 12.0, 0.34), 8);
        assert_eq!(progress_blocks(288.0, 12.0, 0.33), 7);
        assert_eq!(progress_blocks(295.0, 12.0, 1.0), 24);
        assert_eq!(progress_blocks(288.0, 12.0, 0.0), 0);
    }

    #[test]
    fn gap_162_list_header_click_sorts_ascending_then_toggles_descending() {
        let r = rows();
        assert_eq!(list_sort_order(&r, None), [0, 1, 2]);
        let first = next_list_sort(None, 0);
        assert_eq!(first, (0, ListSortDir::Ascending));
        assert_eq!(list_sort_order(&r, Some(first)), [1, 0, 2]); // a b c
        let second = next_list_sort(Some(first), 0);
        assert_eq!(second, (0, ListSortDir::Descending));
        assert_eq!(list_sort_order(&r, Some(second)), [2, 0, 1]); // c b a
        // Another column starts ascending again, numerically (9 < 10 < 100).
        let other = next_list_sort(Some(second), 1);
        assert_eq!(other, (1, ListSortDir::Ascending));
        assert_eq!(list_sort_order(&r, Some(other)), [1, 0, 2]);
    }

    #[test]
    fn gap_162_list_panel_header_click_reorders_rows_and_keeps_original_indices() {
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::new();
        let palette = VguiPalette::from(cs_assets::scheme::VguiColors::default());
        let data = rows();
        let list = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(300.0, 200.0));
        let mut selected: Option<usize> = None;
        let mut frame = |events: Vec<egui::Event>, selected: &mut Option<usize>| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let c = ui.ctx().clone();
                let tc = TrackerCtx {
                    ctx: &c,
                    vfs: None,
                    palette,
                    screen_h: 480,
                    scale: 1.0,
                    focus: None,
                };
                draw_tracker_list_panel_rect(
                    ui,
                    &mut rt,
                    &tc,
                    "t_list",
                    list,
                    &[("Name", 120.0), ("Value", 60.0)],
                    &data,
                    selected,
                );
            });
            out.textures_delta.clear();
        };
        let click = |pos: Pos2| {
            [
                vec![egui::Event::PointerMoved(pos)],
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ]
        };
        frame(vec![], &mut selected);
        // Click the "Name" header, then the first body row: it must be row "a" (index 1).
        for ev in click(Pos2::new(40.0, 20.0)) {
            frame(ev, &mut selected);
        }
        frame(vec![], &mut selected);
        for ev in click(Pos2::new(40.0, 10.0 + 1.0 + 22.0 + 9.0)) {
            frame(ev, &mut selected);
        }
        assert_eq!(
            selected,
            Some(1),
            "first sorted row is 'a' = original index 1"
        );
        // Second header click -> descending: the first row is now "c" (index 2).
        for ev in click(Pos2::new(40.0, 20.0)) {
            frame(ev, &mut selected);
        }
        frame(vec![], &mut selected);
        for ev in click(Pos2::new(40.0, 10.0 + 1.0 + 22.0 + 9.0)) {
            frame(ev, &mut selected);
        }
        assert_eq!(selected, Some(2));
    }

    #[test]
    fn gap_163_marlett_symbol_glyphs_render_from_retail_marlett_ttf() {
        let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref() != Ok("1"),
                "CS16_REQUIRE_RETAIL=1 but retail game assets were not found"
            );
            eprintln!("SKIPPED: retail game assets not found (set CS16_GAMEDIR)");
            return;
        };
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::new();
        rt.tracker_scheme = cs_assets::scheme::VguiScheme::load(&vfs, "resource/TrackerScheme.res")
            .expect("retail TrackerScheme.res");
        let palette = VguiPalette::from(cs_assets::scheme::VguiColors::load(&vfs));
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0));

        // 1. Every retail Marlett glyph renders as a textured quad (`Shape::Mesh`).
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("gap_163_marlett"),
        ));
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(18.0));
        let all_glyphs = [
            MarlettGlyph::MINIMIZE,
            MarlettGlyph::MAXIMIZE,
            MarlettGlyph::RESTORE,
            MarlettGlyph::ARROW_LEFT,
            MarlettGlyph::ARROW_RIGHT,
            MarlettGlyph::ARROW_UP,
            MarlettGlyph::ARROW_DOWN,
            MarlettGlyph::CHECK,
            MarlettGlyph::CHECK_ALT,
            MarlettGlyph::BULLET,
            MarlettGlyph::CLOSE,
            MarlettGlyph::SMALL_ARROW_UP,
            MarlettGlyph::SMALL_ARROW_DOWN,
        ];
        for ch in all_glyphs {
            assert!(
                paint_marlett_symbol_in_rect(
                    &p,
                    &ctx,
                    &mut rt,
                    Some(&vfs),
                    768,
                    1.0,
                    rect,
                    ch,
                    Color32::WHITE,
                ),
                "Marlett glyph {ch:?} must render from retail resource/marlett.ttf"
            );
        }
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        let mesh_count = out
            .shapes
            .iter()
            .filter(|s| matches!(s.shape, egui::epaint::Shape::Mesh(_)))
            .count();
        assert!(
            mesh_count >= all_glyphs.len(),
            "expected >= {} textured Marlett glyph meshes, got {mesh_count}",
            all_glyphs.len()
        );
        assert!(
            out.shapes
                .iter()
                .all(|s| !matches!(s.shape, egui::epaint::Shape::Path(_))),
            "Marlett glyphs must render as textured font quads, not geometric polygons"
        );

        // 2. Real production VGUI2 controls (frame buttons, scrollbar arrows, check, combo, list)
        //    emit textured Marlett quads and ZERO geometric polygon fallbacks with retail VFS.
        let tc = TrackerCtx {
            ctx: &ctx,
            vfs: Some(&vfs),
            palette,
            screen_h: 768,
            scale: 1.0,
            focus: None,
        };
        let mut checked = true;
        let mut combo_sel = 0usize;
        let mut list_sel = Some(0usize);
        let list_rows = rows();
        let combo_items = vec!["Option A".to_string(), "Option B".to_string()];
        let mut out2 = egui::FullOutput::default();
        for _pass in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            });
            egui::Area::new(egui::Id::unique("gap_163_controls"))
                .fixed_pos(Pos2::ZERO)
                .show(&ctx, |ui| {
                    ui.allocate_exact_size(screen.size(), Sense::hover());
                    for (i, kind) in [
                        FrameTitleButtonKind::Minimize,
                        FrameTitleButtonKind::Maximize,
                        FrameTitleButtonKind::Restore,
                        FrameTitleButtonKind::Close,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let _ = draw_tracker_frame_button(
                            ui,
                            &mut rt,
                            &tc,
                            &format!("t_fb_{i}"),
                            Rect::from_min_size(Pos2::new(i as f32 * 22.0, 0.0), Vec2::splat(18.0)),
                            kind,
                        );
                    }
                    for (i, dir) in [
                        ScrollBarArrowDir::Left,
                        ScrollBarArrowDir::Right,
                        ScrollBarArrowDir::Up,
                        ScrollBarArrowDir::Down,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let _ = draw_tracker_scrollbar_arrow(
                            ui,
                            &mut rt,
                            &tc,
                            &format!("t_sb_{i}"),
                            Rect::from_min_size(
                                Pos2::new(i as f32 * 22.0, 24.0),
                                Vec2::splat(18.0),
                            ),
                            dir,
                        );
                    }
                    let _ = draw_tracker_check_button_rect(
                        ui,
                        &mut rt,
                        &tc,
                        "t_chk",
                        Rect::from_min_size(Pos2::new(0.0, 50.0), Vec2::new(140.0, 22.0)),
                        &mut checked,
                        "Enabled",
                        true,
                    );
                    let _ = draw_tracker_combo_box_rect(
                        ui,
                        &mut rt,
                        &tc,
                        "t_cmb",
                        Rect::from_min_size(Pos2::new(0.0, 80.0), Vec2::new(140.0, 22.0)),
                        &combo_items,
                        &mut combo_sel,
                        true,
                    );
                    let _ = draw_tracker_list_panel_rect(
                        ui,
                        &mut rt,
                        &tc,
                        "t_lst",
                        Rect::from_min_size(Pos2::new(0.0, 110.0), Vec2::new(220.0, 100.0)),
                        &[("Name", 110.0), ("Val", 80.0)],
                        &list_rows,
                        &mut list_sel,
                    );
                });
            out2 = ctx.end_pass();
            out2.textures_delta.clear();
        }
        fn count_shapes(shape: &egui::Shape, meshes: &mut usize, polys: &mut usize) {
            match shape {
                egui::Shape::Mesh(_) => *meshes += 1,
                egui::Shape::Path(_) => *polys += 1,
                egui::Shape::Vec(v) => v.iter().for_each(|s| count_shapes(s, meshes, polys)),
                _ => {}
            }
        }
        let (mut ctrl_meshes, mut ctrl_polys) = (0usize, 0usize);
        for cs in &out2.shapes {
            count_shapes(&cs.shape, &mut ctrl_meshes, &mut ctrl_polys);
        }
        assert!(
            ctrl_meshes > 0,
            "production VGUI2 controls must emit textured Marlett glyph quads"
        );
        assert_eq!(
            ctrl_polys, 0,
            "production VGUI2 controls must not fall back to geometric polygons when retail marlett.ttf is present"
        );
    }
}
