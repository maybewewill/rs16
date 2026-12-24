//! The window with a plain text and one button, `CVGUITextWindow` (client.dll `0x100b29a0`,
//! `Resource/UI/TextWindow.res`): the help for spectators and the briefing of the map.

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::{TextAlignment, VguiCoordMode};
use cs_vfs::Vfs;
use egui::{Color32, Key, Pos2, Rect, ScrollArea, Vec2};

use crate::ui::SizedArea;
use crate::ui::vgui2::VguiRuntime;
use crate::ui::vgui2::font_atlas::VguiTextDrawOpts;
use crate::ui::vgui2::runtime::{modal_backdrop, scheme_color_or};

const LAYOUT: &str = "resource/UI/TextWindow.res";

/// Draws the window; true when it was answered. Enter and the space bar press the button.
pub(super) fn show_text_window(
    ctx: &egui::Context,
    runtime: &mut VguiRuntime,
    vfs: Option<&Vfs>,
    loc: Option<&LocalizationTable>,
    text: &str,
    scroll_y: &mut f32,
) -> bool {
    if let Some(v) = vfs {
        runtime.load_res(v, LAYOUT);
        runtime.load_res(v, "resource/UI/BackgroundPanel.res");
    }
    modal_backdrop(ctx, "cs16_text_window_backdrop");
    let screen = ctx.content_rect();
    let screen_h = screen.height().round().max(480.0) as u32;
    let mut okay = ctx.input(|i| i.key_pressed(Key::Enter));
    egui::Area::new(egui::Id::unique("cs16_vgui_text_window"))
        .fade_in(false)
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show_sized(ctx, screen.size(), |ui| {
            ui.set_min_size(screen.size());
            let vp = runtime.paint_background_panel(ctx, ui.painter(), screen, vfs, "");
            let nodes = runtime.compute_layout_mode(
                LAYOUT,
                [vp.left(), vp.top(), vp.width(), vp.height()],
                VguiCoordMode::Proportional640,
                loc,
            );
            let s = (vp.height() / 480.0).max(0.5);
            let place = |field: &str, fallback: [f32; 4]| {
                let node = nodes
                    .iter()
                    .find(|n| n.field_name.eq_ignore_ascii_case(field));
                let [x, y, w, h] = node.map_or_else(
                    || {
                        let [x, y, w, h] = fallback.map(|v| v * s);
                        [vp.left() + x, vp.top() + y, w, h]
                    },
                    |n| n.rect,
                );
                Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
            };
            TextPane {
                vfs,
                rect: place("Message", [170.0, 90.0, 300.0, 300.0]),
                screen_h,
                text,
            }
            .show(ui, runtime, scroll_y);
            let label = loc
                .map(|l| l.resolve("#PropertyDialog_OK"))
                .filter(|l| !l.starts_with('#'))
                .unwrap_or("OK");
            okay |= runtime
                .draw_client_button(
                    ui,
                    ctx,
                    vfs,
                    "cs16_text_window_ok",
                    place("ok", [170.0, 410.0, 70.0, 30.0]),
                    label,
                    true,
                    true,
                    false,
                    "Default",
                    TextAlignment::Center,
                    screen_h,
                )
                .clicked();
        });
    okay
}

/// A framed field with a text that can be scrolled, but not edited.
pub(super) struct TextPane<'a> {
    pub vfs: Option<&'a Vfs>,
    pub rect: Rect,
    pub screen_h: u32,
    pub text: &'a str,
}

impl TextPane<'_> {
    pub(super) fn show(&self, ui: &mut egui::Ui, runtime: &mut VguiRuntime, scroll_y: &mut f32) {
        let ctx = ui.ctx().clone();
        let s = ctx.content_rect().height() / 480.0;
        let field = Rect::from_min_max(
            Pos2::new(self.rect.left().round(), self.rect.top().round()),
            Pos2::new(self.rect.right().round(), self.rect.bottom().round()),
        );
        let scheme = &runtime.client_scheme;
        let border = Color32::from_rgba_unmultiplied(188, 112, 0, 128);
        let border = scheme_color_or(scheme, "BorderBright", border);
        let back = scheme_color_or(scheme, "WindowBG", Color32::from_black_alpha(200));
        let bar_back = scheme_color_or(scheme, "ControlDarkBG", Color32::from_black_alpha(128));
        let amber = Color32::from_rgb(255, 176, 0);
        let color = scheme_color_or(scheme, "MapDescriptionText", amber);
        let fonts = scheme.fonts.clone();
        ui.painter().rect_filled(field, 0.0, back);
        draw_crisp_border(ui.painter(), field, border);

        // The bar lies on the frame at the top and the bottom.
        let bar_w = (21.0 * s).trunc();
        let bar = Rect::from_min_max(
            Pos2::new(field.right() - 2.0 - bar_w, field.top()),
            Pos2::new(field.right() - 2.0, field.bottom()),
        );
        let arrow = Vec2::new(bar_w, bar_w + 1.0);
        let between = bar.shrink2(Vec2::new(0.0, arrow.y));
        ui.painter().rect_filled(between, 0.0, bar_back);
        let up = Rect::from_min_size(bar.min, arrow);
        let down = Rect::from_min_size(bar.max - arrow, arrow);
        draw_scrollbar_arrow(ui, up, border, true, s, scroll_y);
        draw_scrollbar_arrow(ui, down, border, false, s, scroll_y);

        const LINE: f32 = 14.0;
        let inner = Rect::from_min_max(
            Pos2::new(field.left() + 6.0, field.top() + 2.0),
            Pos2::new(bar.left() - 6.0, field.bottom() - 4.0),
        );
        let lines = wrap_preview_lines(
            &mut runtime.font_atlas,
            &ctx,
            self.vfs,
            &fonts,
            "Default",
            self.screen_h,
            self.text,
            inner.width(),
        );
        let tall = lines.len() as f32 * LINE;
        *scroll_y = scroll_y.clamp(0.0, (tall - inner.height()).max(0.0));
        let scrolled = ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ScrollArea::vertical()
                .id_salt("cs16_text_pane")
                .max_height(inner.height())
                .vertical_scroll_offset(*scroll_y)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    let size = Vec2::new(inner.width(), tall.max(1.0));
                    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let clipped = ui.painter().with_clip_rect(inner);
                    for (n, line) in lines.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
                        let top = (area.top() + n as f32 * LINE).round();
                        runtime.font_atlas.paint_text(
                            &clipped,
                            &ctx,
                            self.vfs,
                            &fonts,
                            "client",
                            "Default",
                            self.screen_h,
                            Rect::from_min_size(
                                Pos2::new(area.left(), top),
                                Vec2::new(area.width(), LINE + 4.0),
                            ),
                            line,
                            color,
                            VguiTextDrawOpts {
                                align: TextAlignment::NorthWest,
                                ..VguiTextDrawOpts::default()
                            },
                        );
                    }
                })
        });
        *scroll_y = scrolled.inner.state.clamped_offset().y;
    }
}

pub(super) fn draw_crisp_border(painter: &egui::Painter, rect: Rect, color: Color32) {
    let r = Rect::from_min_max(
        Pos2::new(rect.left().round(), rect.top().round()),
        Pos2::new(rect.right().round(), rect.bottom().round()),
    );
    painter.rect_filled(
        Rect::from_min_max(r.min, Pos2::new(r.right(), r.top() + 1.0)),
        0.0,
        color,
    );
    painter.rect_filled(
        Rect::from_min_max(r.min, Pos2::new(r.left() + 1.0, r.bottom())),
        0.0,
        color,
    );
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 1.0), r.max),
        0.0,
        color,
    );
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(r.right() - 1.0, r.top()), r.max),
        0.0,
        color,
    );
}

/// One end button of the scroll bar. `scale` is the screen height in 480 units.
fn draw_scrollbar_arrow(
    ui: &mut egui::Ui,
    rect: Rect,
    border_col: Color32,
    up: bool,
    scale: f32,
    scroll_y: &mut f32,
) {
    /// The arrow of Marlett at 14 pixels with an empty edge. Retail stretches these pixels to the
    /// screen, so the edges are soft.
    const ROWS: [usize; 4] = [1, 3, 5, 7];
    const SIZE: [usize; 2] = [9, 6];
    let resp = ui.interact(
        rect,
        ui.make_persistent_id(if up { "cs16_sb_up" } else { "cs16_sb_dn" }),
        egui::Sense::click(),
    );
    if resp.clicked() {
        *scroll_y = (*scroll_y + if up { -28.0 } else { 28.0 }).max(0.0);
    }
    draw_crisp_border(ui.painter(), rect, border_col);
    let id = egui::Id::unique(("cs16_sb_arrow", up));
    let tex = ui.data(|d| d.get_temp::<egui::TextureHandle>(id));
    let tex = tex.unwrap_or_else(|| {
        let mut pixels = vec![Color32::TRANSPARENT; SIZE[0] * SIZE[1]];
        for (i, width) in ROWS.into_iter().enumerate() {
            let y = if up { 1 + i } else { SIZE[1] - 2 - i };
            let x = (SIZE[0] - width) / 2;
            pixels[y * SIZE[0] + x..][..width].fill(Color32::WHITE);
        }
        let image = egui::ColorImage::new(SIZE, pixels);
        let tex = ui
            .ctx()
            .load_texture("cs16_sb_arrow", image, egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, tex.clone()));
        tex
    });
    let size = Vec2::new(SIZE[0] as f32, SIZE[1] as f32) * scale;
    ui.painter().image(
        tex.id(),
        Rect::from_center_size(rect.center() + Vec2::new(4.0, 0.0), size),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::from_rgb(176, 174, 174),
    );
}

/// Split `text` on newlines and word-wrap each paragraph to fit within `max_width`.
#[allow(clippy::too_many_arguments)]
pub(super) fn wrap_preview_lines(
    font_atlas: &mut crate::ui::vgui2::font_atlas::VguiFontAtlas,
    ctx: &egui::Context,
    vfs: Option<&Vfs>,
    scheme_fonts: &cs_assets::vgui_font::SchemeFontSet,
    font_name: &str,
    screen_h: u32,
    text: &str,
    max_width: f32,
) -> Vec<String> {
    let mut out = Vec::new();
    for raw_para in text.split('\n') {
        let para = raw_para.trim_end_matches('\r');
        if para.trim().is_empty() {
            out.push(String::new());
            continue;
        }
        // Blanks at the start of a line stay.
        let body = para.trim_start();
        let mut current = para[..para.len() - body.len()].to_string();
        for word in body.split_whitespace() {
            if current.trim().is_empty() {
                current.push_str(word);
                continue;
            }
            let candidate = format!("{current} {word}");
            let w = font_atlas
                .measure_text(
                    ctx,
                    vfs,
                    scheme_fonts,
                    "client",
                    font_name,
                    screen_h,
                    &candidate,
                )
                .x;
            if w <= max_width {
                current = candidate;
            } else {
                out.push(current);
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    out
}
