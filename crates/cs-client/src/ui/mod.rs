//! VGUI2 UI orchestrator plus the in-game HUD, the scoreboard, the server menus, the crosshair and `net_graph`.

pub mod chat;
pub mod console;
pub mod custom_crosshair;
pub mod custom_radar;
pub mod cz_hud;
pub mod double_click;
mod draft;
pub mod hud;
pub mod hud_color;
pub mod hud_extras;
pub mod hud_message;
pub mod main_menu;
pub mod mod_hud;
mod net_graph;
mod new_game;
pub mod options;
pub mod overlay;
pub mod say_text;
pub mod scoreboard;
pub mod screen_text;
pub mod screens;
pub mod script_list;
pub mod server_menu;
pub mod vgui2;
pub mod vgui_assets;
pub mod vgui_theme;
pub use cs_clientcore::weapon_menu;

use crate::ui::hud_color::Shades;
use crate::ui::vgui2::fallback_text::{FontSpec, HintedText};
use cs_cvar::CVarRegistry;
use egui::{Color32, Pos2};

/// egui draws an area whose size it does not know invisibly once, to measure it. The original's
/// panels know their size: they are in the picture that opens them.
pub(crate) trait SizedArea {
    /// [`egui::Area::show`] of an area about `size` large.
    fn show_sized<R>(
        self,
        ctx: &egui::Context,
        size: egui::Vec2,
        add_contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R>;
}

impl SizedArea for egui::Area {
    fn show_sized<R>(
        self,
        ctx: &egui::Context,
        size: egui::Vec2,
        add_contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        let layer = self.layer();
        if egui::AreaState::load(ctx, layer.id).is_none() {
            let state = egui::AreaState {
                size: Some(size),
                ..Default::default()
            };
            ctx.memory_mut(|m| m.areas_mut().set_state(layer, state));
        }
        self.show(ctx, add_contents)
    }
}

pub struct FrameTelemetry<'a> {
    pub fps: f32,
    pub frame_ms: f32,
    pub map_name: &'a str,
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub speed: f32,
    pub draw_calls: usize,
    pub triangles: usize,
}

/// Live player/weapon inputs driving the authentic `FUN_10043ff0` (`CHudAmmo::DrawCrosshair`) dynamic crosshair.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrosshairInputs {
    pub weapon_id: u8,
    pub weapon_flags: u32,
    pub on_ground: bool,
    pub ducking: bool,
    /// The whole speed, up and down included.
    pub speed: f32,
    /// Counts up with every shot of the own guns.
    pub shots_fired: u32,
    pub night_vision: bool,
    pub dynamic: bool,
    pub hide_hud: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrosshairGeometry {
    pub gap: i32,
    pub bar_len: i32,
    pub alpha: u8,
}

/// The spread and the fading of the crosshair, which last as long as the program, matching GoldSrc `CHudAmmo::DrawCrosshair` (`FUN_10043ff0`).
#[derive(Debug, Clone, Copy)]
pub struct CrosshairState {
    pub crosshair_dist: f32,
    pub alpha: i32,
    pub last_shots_fired: u32,
}

impl Default for CrosshairState {
    fn default() -> Self {
        Self {
            crosshair_dist: 0.0,
            alpha: 200,
            last_shots_fired: 0,
        }
    }
}

impl CrosshairState {
    /// Per-weapon `(start_distance, delta_distance)` from `client.dll` `FUN_10043ff0` (`param_2` in `1..=30`).
    pub fn weapon_table(weapon_id: u8) -> (i32, i32) {
        if !(1..=30).contains(&weapon_id) {
            return (4, 3);
        }
        match weapon_id - 1 {
            0 | 3 | 8 | 10 | 15 | 16 | 17 | 24 | 25 => (8, 3),
            2 | 12 | 26 => (5, 3),
            4 => (9, 4),
            5 | 11 | 19 => (6, 3),
            6 => (9, 3),
            7 => (3, 3),
            18 => (6, 2),
            20 => (8, 6),
            22 | 28 | 29 => (7, 3),
            23 => (6, 4),
            27 => (4, 4),
            _ => (4, 3),
        }
    }

    /// One drawn frame of the crosshair (`client.dll` `0x10043ff0`): the gap, the length of the
    /// bars and their strength. It closes a little with every frame, however long that was.
    pub fn compute_geometry(
        &mut self,
        inputs: &CrosshairInputs,
        size_cvar: &str,
        screen_w: i32,
    ) -> CrosshairGeometry {
        const ACC_CODE: [u8; 30] = [
            0, 8, 8, 1, 1, 1, 2, 3, 8, 8, 0, 2, 1, 3, 4, 5, 6, 8, 2, 3, 1, 7, 2, 8, 1, 0, 3, 3, 1,
            3,
        ];
        const SPD_CODE: [u8; 30] = [
            0, 3, 3, 3, 3, 3, 3, 1, 3, 3, 0, 3, 3, 1, 1, 0, 0, 3, 3, 1, 3, 1, 3, 3, 3, 0, 1, 1, 3,
            2,
        ];
        const SPD_THRESH: [i32; 4] = [0, 140, 170, 0];

        let (mut distance, delta_distance) = Self::weapon_table(inputs.weapon_id);
        let idx = inputs.weapon_id.saturating_sub(1) as usize;

        if inputs.dynamic && (inputs.hide_hud & 1) == 0 && idx < 30 {
            let code = ACC_CODE[idx];
            if code != 1 && code != 8 {
                let wf = inputs.weapon_flags;
                let flags = match code {
                    0 => 0x07,
                    2 => 0x01,
                    3 => 0x03,
                    4 => (wf & 0x10) | 0x03,
                    5 => ((wf & 0x01) << 3) | 0x07,
                    6 => ((wf & 0x02) << 3) | 0x07,
                    7 => ((wf & 0x04) << 1) | 0x03,
                    _ => 0,
                };
                let speed_thresh = SPD_THRESH[SPD_CODE[idx] as usize];
                if !inputs.on_ground && (flags & 0x01) != 0 {
                    distance = (distance as f32 * 2.0) as i32;
                } else if inputs.ducking && (flags & 0x04) != 0 {
                    distance = (distance as f32 * 0.5) as i32;
                } else if (inputs.speed as i32) > speed_thresh && (flags & 0x02) != 0 {
                    distance = (distance as f32 * 1.5) as i32;
                }
                if (flags & 0x08) != 0 {
                    distance = (distance as f32 * 1.4) as i32;
                }
                if (flags & 0x10) != 0 {
                    distance = (distance as f32 * 1.4) as i32;
                }
            }
        }

        if self.last_shots_fired < inputs.shots_fired {
            self.alpha = (self.alpha - 40).max(120);
            self.crosshair_dist = (self.crosshair_dist + delta_distance as f32).min(15.0);
            self.last_shots_fired = inputs.shots_fired;
        } else {
            self.last_shots_fired = inputs.shots_fired;
            self.alpha = (self.alpha + 2).min(255);
            let dist = f64::from(self.crosshair_dist);
            self.crosshair_dist = (dist - (dist * 0.013 + 0.1)) as f32;
        }

        let base_dist = distance as f32;
        if self.crosshair_dist < base_dist {
            self.crosshair_dist = base_dist;
        }

        let mut bar_len = 5 - (((self.crosshair_dist - base_dist) * -0.5) as i32);
        let sw = screen_w.max(320);
        let size_base = match size_cvar.trim().to_ascii_lowercase().as_str() {
            "small" | "1" => 1024,
            "medium" | "2" => 800,
            "large" | "3" => 640,
            _ => {
                if sw <= 640 {
                    1024
                } else if sw < 1024 {
                    800
                } else {
                    640
                }
            }
        };

        let gap_f = if sw != size_base {
            bar_len = (bar_len * sw) / size_base;
            (sw as f32 * self.crosshair_dist) / (size_base as f32)
        } else {
            self.crosshair_dist
        };

        CrosshairGeometry {
            gap: (gap_f as i32).max(1),
            bar_len: bar_len.max(1),
            alpha: self.alpha.clamp(0, 255) as u8,
        }
    }
}

/// The colour of the crosshair (`client.dll` `0x10044521`): red with night vision, which
/// `cl_crosshair_translucent` does not make additive, else `cl_crosshair_color`.
pub fn crosshair_color(cvars: &CVarRegistry, night_vision: bool, alpha: u8) -> Color32 {
    if night_vision {
        return Color32::from_rgba_unmultiplied(250, 50, 50, alpha);
    }
    let (r, g, b) = parse_rgb(cvars.get_str("cl_crosshair_color"));
    if cvars.get_bool("cl_crosshair_translucent") {
        crate::ui::hud::fill_additive_color(Color32::from_rgb(r, g, b), alpha)
    } else {
        Color32::from_rgba_unmultiplied(r, g, b, alpha)
    }
}

/// Returns `true` when `CHudAmmo::Draw` (`client.dll` `FUN_10043a60`) enables the dynamic
/// 4-bar crosshair (`m_iFOV > 54` and weapon is not Scout `3`, SG550 `13`, AWP `18`, or G3SG1 `24`).
pub fn should_draw_dynamic_crosshair(hud_fov: i32, weapon_id: u8) -> bool {
    hud_fov > 54 && !matches!(weapon_id, 3 | 13 | 18 | 24)
}

/// Draw the 1-to-1 `FUN_10043ff0` (`CHudAmmo::DrawCrosshair`) 4-bar dynamic crosshair,
/// plus optional Task 9 QoL extensions (`cl_crosshair_dot`, `cl_crosshair_outline`,
/// `cl_crosshair_gap`, all `"0"` by default).
pub fn draw_crosshair_vgui(
    ctx: &egui::Context,
    cvars: &CVarRegistry,
    state: &mut CrosshairState,
    inputs: &CrosshairInputs,
) {
    if !cvars.get_bool("crosshair") {
        return;
    }
    if cvars.get_bool("cl_crosshair_custom") {
        custom_crosshair::draw(ctx, cvars, state, inputs);
        return;
    }
    let screen = ctx.content_rect();
    let sw = screen.width().round() as i32;
    let sh = screen.height().round() as i32;
    let geom = state.compute_geometry(inputs, cvars.get_str("cl_crosshair_size"), sw);
    let color = crosshair_color(cvars, inputs.night_vision, geom.alpha);
    let dot = cvars.get_bool("cl_crosshair_dot");
    let outline = cvars.get_bool("cl_crosshair_outline");
    let extra_gap = {
        let v = cvars.get_f32("cl_crosshair_gap");
        if v.is_finite() { v } else { 0.0 }
    };

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("cs16_crosshair"),
    ));
    let cx = (screen.left() + (sw / 2) as f32).floor();
    let cy = (screen.top() + (sh / 2) as f32).floor();
    let g = ((geom.gap as f32) + extra_gap).max(0.0);
    let l = geom.bar_len as f32;
    let outline_color = Color32::from_rgba_unmultiplied(0, 0, 0, geom.alpha);

    let mut rects = vec![
        egui::Rect::from_min_size(Pos2::new(cx - g - l + 1.0, cy), egui::vec2(l, 1.0)),
        egui::Rect::from_min_size(Pos2::new(cx + g, cy), egui::vec2(l, 1.0)),
        egui::Rect::from_min_size(Pos2::new(cx, cy + g), egui::vec2(1.0, l)),
        egui::Rect::from_min_size(Pos2::new(cx, cy - g - l + 1.0), egui::vec2(1.0, l)),
    ];
    if dot {
        rects.push(egui::Rect::from_min_size(
            Pos2::new(cx, cy),
            egui::vec2(1.0, 1.0),
        ));
    }
    if outline {
        for r in &rects {
            painter.rect_filled(r.expand(1.0), 0.0, outline_color);
        }
    }
    for r in rects {
        painter.rect_filled(r, 0.0, color);
    }
}

/// Live movement/jump/duck key states for `cl_showkeys 1`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyDisplayState {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub duck: bool,
}

/// Draw `cl_showspeed 1` horizontal XY speed (`u/s`) centered above the bottom HUD bar
/// in the colour of the HUD (`hud_color`, `None` = its amber) with crisp 0px styling.
pub fn draw_showspeed(
    ctx: &egui::Context,
    cvars: &CVarRegistry,
    hud_color: Option<Color32>,
    speed_xy: f32,
) {
    if cvars.get_f32("cl_showspeed") == 0.0 {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_cl_showspeed"),
    ));
    let font = FontSpec::monospace(14.0);
    let label = format!("{:.0} u/s", speed_xy.max(0.0));
    let pos = Pos2::new(screen.center().x.floor(), (screen.bottom() - 82.0).floor());
    painter.hinted_text(
        pos + egui::vec2(1.0, 1.0),
        egui::Align2::CENTER_BOTTOM,
        &label,
        font,
        Color32::from_black_alpha(230),
    );
    painter.hinted_text(
        pos,
        egui::Align2::CENTER_BOTTOM,
        &label,
        font,
        hud_color.map_or(hud_color::AMBER, |color| Shades::of(color).text),
    );
}

/// Draw `cl_showkeys 1` live `W A S D  JUMP  DUCK` indicator above the bottom HUD bar
/// using authentic `ClientScheme.res` sharp 0px dark boxes and `1px` borders in the colour of the
/// HUD (`hud_color`, `None` = its amber).
pub fn draw_showkeys(
    ctx: &egui::Context,
    cvars: &CVarRegistry,
    hud_color: Option<Color32>,
    keys: &KeyDisplayState,
) {
    if cvars.get_f32("cl_showkeys") == 0.0 {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_cl_showkeys"),
    ));
    let font = FontSpec::monospace(11.5);
    let items: [(&str, bool, f32); 6] = [
        ("W", keys.forward, 22.0),
        ("A", keys.left, 22.0),
        ("S", keys.back, 22.0),
        ("D", keys.right, 22.0),
        ("JUMP", keys.jump, 42.0),
        ("DUCK", keys.duck, 42.0),
    ];
    let gap = 3.0;
    let total_w: f32 =
        items.iter().map(|(_, _, w)| *w).sum::<f32>() + gap * (items.len() as f32 - 1.0);
    let box_h = 18.0;
    let mut x = (screen.center().x - total_w * 0.5).floor();
    let top_y = (screen.bottom() - 102.0 - box_h).floor();
    let bg_idle = Color32::from_rgba_unmultiplied(0, 0, 0, 153);
    let bg_active = Color32::from_rgba_unmultiplied(0, 0, 0, 195);
    let mut border_idle = Color32::from_rgba_unmultiplied(188, 112, 0, 128);
    let mut border_active = hud_color::AMBER;
    let text_idle = Color32::from_rgb(176, 176, 176);
    let mut text_active = Color32::from_rgb(255, 180, 30);
    if let Some(color) = hud_color {
        let shades = Shades::of(color);
        border_idle = hud_color::as_opaque_as(border_idle, shades.dim);
        (border_active, text_active) = (shades.text, shades.text);
    }

    for (lbl, on, w) in items {
        let r = egui::Rect::from_min_size(Pos2::new(x, top_y), egui::vec2(w, box_h));
        painter.rect(
            r,
            egui::CornerRadius::ZERO,
            if on { bg_active } else { bg_idle },
            egui::Stroke::new(1.0, if on { border_active } else { border_idle }),
            egui::StrokeKind::Inside,
        );
        let center = Pos2::new(r.center().x.floor(), r.center().y.floor());
        painter.hinted_text(
            center + egui::vec2(1.0, 1.0),
            egui::Align2::CENTER_CENTER,
            lbl,
            font,
            Color32::from_black_alpha(220),
        );
        painter.hinted_text(
            center,
            egui::Align2::CENTER_CENTER,
            lbl,
            font,
            if on { text_active } else { text_idle },
        );
        x += w + gap;
    }
}

/// Draw `cl_ljstats 1` latest completed Kreedz jump summary above the speed/keys HUD
/// in an authentic `ClientScheme.res` translucent dark box with a `1px` border in the colour of the
/// HUD (`hud_color`, `None` = its amber) and `con_color` text.
pub fn draw_ljstats(
    ctx: &egui::Context,
    cvars: &CVarRegistry,
    hud_color: Option<Color32>,
    stats: Option<&cs_pm::ljstats::JumpStats>,
) {
    if cvars.get_f32("cl_ljstats") == 0.0 {
        return;
    }
    let Some(stats) = stats else {
        return;
    };
    let min_dist = cvars.get_f32("cl_ljstats_min");
    let min_threshold = if min_dist > 0.0 { min_dist } else { 215.0 };
    if stats.distance < min_threshold {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_cl_ljstats"),
    ));
    let font = FontSpec::monospace(12.5);
    let label = stats.format_summary();
    let galley_size = crate::ui::vgui2::fallback_text::measure_spec(ctx, &label, font);
    let pad_x = 8.0;
    let pad_y = 3.0;
    let box_w = (galley_size.x + pad_x * 2.0).ceil();
    let box_h = (galley_size.y + pad_y * 2.0).ceil();
    let rect = egui::Rect::from_min_size(
        Pos2::new(
            (screen.center().x - box_w * 0.5).floor(),
            (screen.bottom() - 126.0 - box_h).floor(),
        ),
        egui::vec2(box_w, box_h),
    );
    let border = Color32::from_rgba_unmultiplied(188, 112, 0, 145);
    let border = hud_color.map_or(border, |color| {
        hud_color::as_opaque_as(border, Shades::of(color).dim)
    });
    painter.rect(
        rect,
        egui::CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(0, 0, 0, 165),
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let pos = Pos2::new(rect.center().x.floor(), rect.center().y.floor());
    painter.hinted_text(
        pos + egui::vec2(1.0, 1.0),
        egui::Align2::CENTER_CENTER,
        &label,
        font,
        Color32::from_black_alpha(230),
    );
    painter.hinted_text(
        pos,
        egui::Align2::CENTER_CENTER,
        &label,
        font,
        Color32::from_rgb(255, 180, 30),
    );
}

/// Draw the classic 4-bar Counter-Strike 1.6 crosshair in the center of the screen.
pub fn draw_crosshair(ctx: &egui::Context, cvars: &CVarRegistry, dynamic_extra_gap: f32) {
    let mut state = CrosshairState {
        crosshair_dist: 4.0 + dynamic_extra_gap.clamp(0.0, 22.0),
        alpha: 255,
        last_shots_fired: 0,
    };
    let inputs = CrosshairInputs {
        weapon_id: 16,
        dynamic: dynamic_extra_gap > 0.0,
        speed: dynamic_extra_gap * 45.0,
        on_ground: true,
        ..CrosshairInputs::default()
    };
    draw_crosshair_vgui(ctx, cvars, &mut state, &inputs);
}

/// Draw `cl_showpos 1` local player position, view angles, and velocity (`SCR_DrawPos`,
/// Xash3D FWGS `engine/client/cl_scrn.c`, read 2026-11-25).
pub fn draw_showpos(ctx: &egui::Context, cvars: &CVarRegistry, t: &FrameTelemetry<'_>) {
    if cvars.get_f32("cl_showpos") == 0.0 {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_cl_showpos"),
    ));
    let font = FontSpec::monospace(12.0);
    let white = Color32::WHITE;
    let shadow = Color32::from_black_alpha(220);
    let lines = [
        format!("pos: {:.2} {:.2} {:.2}", t.pos[0], t.pos[1], t.pos[2]),
        format!("ang: {:.2} {:.2} 0.00", t.pitch_deg, t.yaw_deg),
        format!("vel: {:.2}", t.speed),
    ];
    let x = screen.right() - 12.0;
    for (idx, line) in lines.iter().enumerate() {
        let pos = Pos2::new(x, screen.top() + 8.0 + (idx as f32) * 15.0);
        painter.hinted_text(
            pos + egui::vec2(1.0, 1.0),
            egui::Align2::RIGHT_TOP,
            line,
            font,
            shadow,
        );
        painter.hinted_text(pos, egui::Align2::RIGHT_TOP, line, font, white);
    }
}

/// Draw `r_speeds 1` renderer batch/triangle statistics (`SCR_RSpeeds`,
/// Xash3D FWGS `engine/client/cl_scrn.c`, read 2026-11-25).
pub fn draw_r_speeds(ctx: &egui::Context, cvars: &CVarRegistry, t: &FrameTelemetry<'_>) {
    if cvars.get_f32("r_speeds") == 0.0 {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_r_speeds"),
    ));
    let font = FontSpec::monospace(12.0);
    let white = Color32::WHITE;
    let shadow = Color32::from_black_alpha(220);
    let line = format!(
        "map: {}  batches: {}  tris: {}  ({:.2} ms)",
        t.map_name, t.draw_calls, t.triangles, t.frame_ms
    );
    let pos = Pos2::new(screen.right() - 12.0, screen.top() + 64.0);
    painter.hinted_text(
        pos + egui::vec2(1.0, 1.0),
        egui::Align2::RIGHT_TOP,
        &line,
        font,
        shadow,
    );
    painter.hinted_text(pos, egui::Align2::RIGHT_TOP, &line, font, white);
}

pub fn parse_rgb(s: &str) -> (u8, u8, u8) {
    let mut parts = s.split_whitespace().filter_map(|p| p.parse::<u8>().ok());
    let r = parts.next().unwrap_or(50);
    let g = parts.next().unwrap_or(250);
    let b = parts.next().unwrap_or(50);
    (r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_is_in_the_picture_that_opens_it() {
        let shapes = |sized: bool| {
            let ctx = egui::Context::default();
            ctx.begin_pass(egui::RawInput::default());
            let area = egui::Area::new(egui::Id::unique("menu"))
                .fade_in(false)
                .fixed_pos(Pos2::new(5.0, 6.0));
            let size = egui::vec2(30.0, 20.0);
            let draw = |ui: &mut egui::Ui| {
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, Color32::RED);
                rect
            };
            let rect = if sized {
                area.show_sized(&ctx, size, draw).inner
            } else {
                area.show(&ctx, draw).inner
            };
            assert_eq!(rect, egui::Rect::from_min_size(Pos2::new(5.0, 6.0), size));
            let output = ctx.end_pass();
            // What egui hides stays in the list as `Noop`.
            let shown = |s: &&egui::epaint::ClippedShape| !matches!(s.shape, egui::Shape::Noop);
            let count = output.shapes.iter().filter(shown).count();
            output.drop_without_applying_deltas();
            count
        };
        assert_eq!((shapes(true), shapes(false)), (1, 0));
    }

    #[test]
    fn gap_190_crosshair_draw_path_never_draws_autoaim_sprites_for_any_curweapon_state() {
        // Retail picks `autoaim` / `zoom_autoaim` weapon sprites only for `CurWeapon` state > 1
        // (never sent by the CS server) and has no `autoaim_c` lookup. Drive the real wire decode
        // -> HudState -> crosshair draw path for states 0, 1 and 2: the stock crosshair is the same
        // four procedural bars every time and no textured (sprite) shape is ever emitted.
        use cs_clientcore::hud::HudState;
        use cs_proto48::messages::SvcMessage;
        use cs_proto48::usermsg::decode_cs_usermsg;
        let cvars = CVarRegistry::new_with_defaults();
        let mut shape_sets = Vec::new();
        for state in [0u8, 1, 2] {
            let mut hud = HudState::default();
            let msg = decode_cs_usermsg("CurWeapon", &[state, 28, 30]).unwrap();
            hud.handle(
                &SvcMessage::UserMsg {
                    id: 71,
                    name: "CurWeapon".into(),
                    decoded: msg,
                },
                1.0,
            );
            let weapon_id = hud.current_weapon.map_or(28, |w| w.weapon_id);
            let inputs = CrosshairInputs {
                weapon_id,
                on_ground: true,
                dynamic: true,
                ..CrosshairInputs::default()
            };
            let ctx = egui::Context::default();
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(1024.0, 768.0),
                )),
                ..Default::default()
            });
            let mut st = CrosshairState::default();
            draw_crosshair_vgui(&ctx, &cvars, &mut st, &inputs);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            let rects: Vec<_> = out
                .shapes
                .iter()
                .map(|s| match &s.shape {
                    egui::Shape::Rect(r) => (r.rect, r.fill),
                    other => panic!("state {state}: non-rect crosshair shape {other:?}"),
                })
                .collect();
            assert_eq!(rects.len(), 4, "state {state}: four bars, no sprite");
            shape_sets.push(rects);
        }
        assert_eq!(shape_sets[0], shape_sets[1]);
        assert_eq!(shape_sets[1], shape_sets[2]);
    }

    #[test]
    fn nvg_crosshair_is_red_and_never_additive() {
        let mut cvars = CVarRegistry::new_with_defaults();
        for translucent in ["0", "1"] {
            cvars.set("cl_crosshair_translucent", translucent);
            assert_eq!(
                crosshair_color(&cvars, true, 160),
                Color32::from_rgba_unmultiplied(250, 50, 50, 160)
            );
        }
    }

    #[test]
    fn sniper_weapons_and_zoomed_fov_suppress_dynamic_crosshair() {
        assert!(!should_draw_dynamic_crosshair(90, 3)); // Scout
        assert!(!should_draw_dynamic_crosshair(90, 13)); // SG550
        assert!(!should_draw_dynamic_crosshair(90, 18)); // AWP
        assert!(!should_draw_dynamic_crosshair(90, 24)); // G3SG1
        assert!(!should_draw_dynamic_crosshair(54, 28)); // FOV <= 54
        assert!(should_draw_dynamic_crosshair(55, 8)); // AUG zoomed (55 deg)
        assert!(should_draw_dynamic_crosshair(90, 28)); // AK47 unzoomed
    }

    #[test]
    fn cl_showpos_and_r_speeds_gate_on_cvars() {
        let mut cvars = CVarRegistry::new_with_defaults();
        let t = FrameTelemetry {
            fps: 100.0,
            frame_ms: 10.0,
            map_name: "de_dust2",
            pos: [10.0, 20.0, 30.0],
            yaw_deg: 90.0,
            pitch_deg: -5.0,
            speed: 250.0,
            draw_calls: 12,
            triangles: 3456,
        };
        let ctx = egui::Context::default();
        let run = |cv: &CVarRegistry| -> usize {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(1024.0, 768.0),
                )),
                ..Default::default()
            };
            ctx.begin_pass(input);
            draw_showpos(&ctx, cv, &t);
            draw_r_speeds(&ctx, cv, &t);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            out.shapes.len()
        };
        assert_eq!(run(&cvars), 0);
        cvars.set("cl_showpos", "1");
        assert!(run(&cvars) > 0);
        cvars.set("cl_showpos", "0");
        cvars.set("r_speeds", "1");
        assert!(run(&cvars) > 0);
    }
}
