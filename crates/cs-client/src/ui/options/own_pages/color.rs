//! The picker of the player's own HUD colour, and a strip of the HUD in the chosen one.

use cs_vfs::Vfs;
use egui::epaint::{Mesh, Shape};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

use super::super::{CVarRegistry, TrackerCtx};
use crate::ui::hud::{HudSprites, paint_sample, team_color};
use crate::ui::hud_color::{AMBER, HudColor, OWN, OWN_CVARS, from_hsv, hsv_of, own};
use crate::ui::vgui2::paint_tracker_bevel_rect;

/// The colour that is picked, as hue, saturation and brightness: grey and black alone would forget
/// the others.
#[derive(Default)]
pub(super) struct Picker {
    hsv: [f32; 3],
}

impl Picker {
    fn follow(&mut self, color: Color32) {
        if from_hsv(self.hsv) == color {
            return;
        }
        let [hue, saturation, brightness] = hsv_of(color);
        if brightness > 0.0 {
            self.hsv[1] = saturation;
            if saturation > 0.0 {
                self.hsv[0] = hue;
            }
        }
        self.hsv[2] = brightness;
    }

    /// A field with the hues from left to right, paler to the bottom, and a bar from bright to
    /// black.
    pub(super) fn show(
        &mut self,
        ui: &egui::Ui,
        tc: &TrackerCtx<'_>,
        cvars: &mut CVarRegistry,
        field: Rect,
        bar: Rect,
    ) {
        self.follow(own(cvars));
        let before = self.hsv;
        if let Some(at) = held(ui, "opt_x_hue", field) {
            // The hue at the right edge is that of the left one.
            (self.hsv[0], self.hsv[1]) = (at.x.min(0.999), 1.0 - at.y);
            if self.hsv[2] == 0.0 {
                self.hsv[2] = 1.0;
            }
        }
        if let Some(at) = held(ui, "opt_x_brightness", bar) {
            self.hsv[2] = 1.0 - at.y;
        }
        if self.hsv != before {
            let [r, g, b, _] = from_hsv(self.hsv).to_array();
            for (cvar, value) in OWN_CVARS.into_iter().zip([r, g, b]) {
                cvars.set(cvar, value.to_string());
            }
            cvars.set("cl_hud_color", OWN.to_string());
        }

        let [hue, saturation, brightness] = self.hsv;
        let painter = ui.painter();
        let shown = brightness.max(0.35);
        paint_colors(painter, field, [24, 6], |x, y| {
            from_hsv([x, 1.0 - y, shown])
        });
        paint_colors(painter, bar, [1, 1], |_, y| {
            from_hsv([hue, saturation, 1.0 - y])
        });
        let at = field.min + field.size() * Vec2::new(hue, 1.0 - saturation);
        let clipped = painter.with_clip_rect(field.intersect(ui.clip_rect()));
        for (radius, color) in [(4.0, Color32::BLACK), (3.0, Color32::WHITE)] {
            clipped.circle_stroke(at, radius * tc.scale, Stroke::new(tc.scale, color));
        }
        let y = bar.top() + bar.height() * (1.0 - brightness);
        let clipped = painter.with_clip_rect(bar.intersect(ui.clip_rect()));
        for (tall, color) in [(4.0, Color32::BLACK), (2.0, Color32::WHITE)] {
            let line = Vec2::new(bar.width(), tall * tc.scale);
            let line = Rect::from_center_size(Pos2::new(bar.center().x, y), line);
            clipped.rect_filled(line, 0.0, color);
        }
        for at in [field, bar] {
            paint_tracker_bevel_rect(painter, at, false, tc.palette);
        }
    }
}

/// Where in `at` the mouse is held down, 0 to 1.
fn held(ui: &egui::Ui, id: &str, at: Rect) -> Option<Vec2> {
    let resp = ui.interact(at, ui.scope_id().with(id), Sense::click_and_drag());
    let mouse = resp
        .is_pointer_button_down_on()
        .then(|| resp.interact_pointer_pos())??;
    let part = (mouse - at.min) / at.size();
    Some(part.clamp(Vec2::ZERO, Vec2::splat(1.0)))
}

/// Fills `at` with the colours at a grid of points.
fn paint_colors(
    painter: &egui::Painter,
    at: Rect,
    [columns, rows]: [u32; 2],
    color: impl Fn(f32, f32) -> Color32,
) {
    let mut mesh = Mesh::default();
    for row in 0..=rows {
        for column in 0..=columns {
            let part = Vec2::new(column as f32 / columns as f32, row as f32 / rows as f32);
            mesh.colored_vertex(at.min + at.size() * part, color(part.x, part.y));
        }
    }
    let wide = columns + 1;
    for row in 0..rows {
        for column in 0..columns {
            let i = row * wide + column;
            mesh.add_triangle(i, i + 1, i + wide);
            mesh.add_triangle(i + 1, i + wide, i + wide + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// The numbers of the HUD, from the files of the game while the page is open.
#[derive(Default)]
pub(super) struct Strip {
    sprites: Option<HudSprites>,
}

impl Strip {
    pub(super) fn close(&mut self) {
        self.sprites = None;
    }

    pub(super) fn show(
        &mut self,
        ui: &egui::Ui,
        tc: &TrackerCtx<'_>,
        cvars: &CVarRegistry,
        at: Rect,
    ) {
        if self.sprites.is_none() {
            let load = |vfs: &Vfs| HudSprites::load(tc.ctx, vfs);
            self.sprites = tc.vfs.map(load);
        }
        // The colour of the team is not known here: one half shows each.
        let colors = match HudColor::from_cvars(cvars) {
            HudColor::Team => ["CT", "TERRORIST"].map(team_color),
            color => [color.chosen(None).unwrap_or(AMBER); 2],
        };
        let painter = ui.painter().with_clip_rect(at.intersect(ui.clip_rect()));
        super::paint_sky_and_wall(&painter, at);
        paint_sample(&painter, self.sprites.as_ref(), at, tc.scale, colors);
        paint_tracker_bevel_rect(&painter, at, false, tc.palette);
    }
}
