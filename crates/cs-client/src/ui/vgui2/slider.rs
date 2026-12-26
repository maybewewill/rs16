//! The slider of the menu (`vgui2::Slider` and `CCvarSlider` of GameUI.dll).

use cs_assets::vgui_res::TextAlignment;
use egui::{Color32, Key, Pos2, Rect, Sense, Vec2};

use super::border::{TrackerBorder, paint_tracker_border, tracker_color};
use super::controls::{TrackerCtx, paint_tracker_label_rect, whole};
use super::focus::take_key;
use super::runtime::VguiRuntime;

/// The slider counts in hundredths of the setting.
const STEPS: f64 = 100.0;

/// A slider in pixels: how long it is and how wide its knob.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Track {
    len: f32,
    knob: f32,
    min: i32,
    max: i32,
}

impl Track {
    /// The way the knob can go.
    fn way(self) -> f32 {
        (self.len - self.knob).max(1.0)
    }

    /// From where to where the knob goes at `value` (0x100735b0).
    fn knob_at(self, value: i32) -> (f32, f32) {
        let span = (self.max - self.min).max(1) as f32;
        let part = (value.clamp(self.min, self.max) - self.min) as f32 / span;
        let start = (part * self.way()).trunc();
        (start, start + self.knob)
    }

    /// The value of a knob that was dragged to `start` (0x10073650).
    fn dragged_to(self, start: f32) -> i32 {
        let part = start.clamp(0.0, self.way()) / self.way();
        (part * (self.max - self.min) as f32 + self.min as f32 + 0.5).trunc() as i32
    }

    /// The value of a press beside the knob.
    fn pressed_at(self, x: f32) -> i32 {
        let value = self.min as f32 + (self.max - self.min) as f32 / self.len * x;
        (value as i32).clamp(self.min, self.max)
    }

    /// The value after a key (0x10073010).
    fn after_key(self, value: i32, key: Key) -> i32 {
        let span = self.max - self.min;
        let step = (span as f32 * 0.02) as i32;
        let next = match key {
            Key::ArrowLeft => value - step,
            Key::ArrowRight => value + step,
            Key::PageUp => value + span / 10,
            Key::PageDown => value - span / 10,
            Key::Home => self.min,
            Key::End => self.max,
            _ => value,
        };
        next.clamp(self.min, self.max)
    }
}

/// How the knob is dragged: where it was and where the pointer took it.
#[derive(Clone, Copy)]
struct Drag {
    start: f32,
    from: f32,
}

/// Draws a slider for `value` (0x100733e0, 0x100734b0, 0x10072cc0, 0x10072b40) and gives whether it
/// was moved. The texts stand below its ends.
#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_slider_rect(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    value: &mut f32,
    min: f32,
    max: f32,
    left_text: &str,
    right_text: &str,
) -> bool {
    let texts = [left_text, right_text];
    slider(ui, rt, tc, id_salt, rect, value, [min, max], texts, true)
}

/// A slider without texts that is dark and cannot be moved unless it is `enabled`.
#[allow(clippy::too_many_arguments)]
pub fn draw_tracker_slider_if(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    value: &mut f32,
    min: f32,
    max: f32,
    enabled: bool,
) -> bool {
    let texts = [""; 2];
    slider(ui, rt, tc, id_salt, rect, value, [min, max], texts, enabled)
}

#[allow(clippy::too_many_arguments)]
fn slider(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    rect: Rect,
    value: &mut f32,
    [min, max]: [f32; 2],
    texts: [&str; 2],
    enabled: bool,
) -> bool {
    let r = whole(rect);
    let count = |v: f32| (f64::from(v) * STEPS + 1e-4).trunc() as i32;
    let track = Track {
        len: r.width(),
        knob: tc.t(8.0),
        min: count(min),
        max: count(max),
    };
    let before = count(*value).clamp(track.min, track.max);
    let mut now = before;

    let id = ui.make_persistent_id(id_salt);
    let sense = if enabled {
        Sense::CLICK | Sense::DRAG
    } else {
        Sense::hover()
    };
    let response = ui.interact(r, id, sense);
    let has_focus = tc.keyboard(id_salt, false, enabled).has;
    let (pressed, pointer) = tc.ctx.input(|i| {
        let down = i.pointer.primary_down();
        let at = i.pointer.interact_pos().filter(|_| down);
        (i.pointer.primary_pressed(), at)
    });
    let (start, end) = track.knob_at(now);
    if let Some(pointer) = pointer.filter(|_| enabled)
        && response.is_pointer_button_down_on()
    {
        let x = pointer.x - r.left();
        if pressed {
            if let Some(focus) = tc.focus {
                focus.borrow_mut().give(id_salt);
            }
            if (start..end).contains(&x) {
                tc.ctx
                    .data_mut(|d| d.insert_temp(id, Drag { start, from: x }));
            } else {
                now = track.pressed_at(x);
            }
        } else if let Some(drag) = tc.ctx.data(|d| d.get_temp::<Drag>(id)) {
            now = track.dragged_to(drag.start + x - drag.from);
        }
    } else {
        tc.ctx.data_mut(|d| d.remove::<Drag>(id));
    }
    if has_focus {
        for key in [
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
        ] {
            while take_key(tc.ctx, key) {
                now = track.after_key(now, key);
            }
        }
        // ENTER ends here.
        take_key(tc.ctx, Key::Enter);
    }

    paint_slider(ui, rt, tc, r, &track, now, texts, enabled);
    if now != before {
        *value = (f64::from(now) / STEPS) as f32;
        tc.ctx.request_repaint();
    }
    now != before
}

#[allow(clippy::too_many_arguments)]
fn paint_slider(
    ui: &egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    r: Rect,
    track: &Track,
    value: i32,
    texts: [&str; 2],
    enabled: bool,
) {
    let p = ui.painter();
    let top = r.top() + tc.t(8.0);
    let groove = Rect::from_min_size(
        Pos2::new(r.left(), top),
        Vec2::new(track.way().trunc(), tc.t(4.0)),
    );
    let ground = tracker_color(rt, "SliderTrackColor", Color32::from_rgb(31, 31, 31));
    p.rect_filled(groove, 0.0, ground);
    paint_tracker_border(p, rt, tc, TrackerBorder::ButtonDepressed, groove, None);

    let tick_color = tracker_color(rt, "SliderTickColor", Color32::from_rgb(127, 140, 127));
    for i in 0..=10 {
        let x = (i as f32 * (track.way() / 10.0) + track.knob * 0.5).trunc();
        let tick = Rect::from_min_size(
            Pos2::new(r.left() + x, top + track.knob.trunc()),
            Vec2::new(tc.t(1.0), tc.t(5.0)),
        );
        p.rect_filled(tick, 0.0, tick_color);
    }

    let mut below = r;
    below.min.y = top + tc.t(12.0);
    for (text, align) in texts
        .into_iter()
        .zip([TextAlignment::NorthWest, TextAlignment::NorthEast])
    {
        paint_tracker_label_rect(
            p,
            rt,
            tc,
            below,
            text,
            "DefaultVerySmall",
            align,
            tick_color,
            false,
            true,
        );
    }

    let (x0, x1) = track.knob_at(value);
    let half = (tc.t(16.0) * 0.5).trunc();
    let middle = top + (tc.t(4.0) * 0.5).trunc();
    let knob = Rect::from_min_max(
        Pos2::new(r.left() + x0, middle - half),
        Pos2::new(r.left() + x1, middle + half),
    );
    let color = if enabled {
        tracker_color(rt, "Slider/SliderFgColor", tc.palette.control_bg)
    } else {
        ground
    };
    p.rect_filled(knob, 0.0, color);
    paint_tracker_border(p, rt, tc, TrackerBorder::Button, knob, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOLUME: Track = Track {
        len: 466.0,
        knob: 8.0,
        min: 0,
        max: 100,
    };

    #[test]
    fn the_knob_reaches_both_ends_and_comes_back_to_its_value() {
        assert_eq!(VOLUME.knob_at(0), (0.0, 8.0));
        assert_eq!(VOLUME.knob_at(100), (458.0, 466.0));
        for value in 0..=100 {
            assert_eq!(VOLUME.dragged_to(VOLUME.knob_at(value).0), value);
        }
        assert_eq!(VOLUME.dragged_to(-20.0), 0);
        assert_eq!(VOLUME.dragged_to(900.0), 100);
    }

    #[test]
    fn the_keys_move_it_by_a_fiftieth_and_a_tenth() {
        assert_eq!(VOLUME.after_key(50, Key::ArrowRight), 52);
        assert_eq!(VOLUME.after_key(1, Key::ArrowLeft), 0);
        assert_eq!(VOLUME.after_key(50, Key::PageUp), 60);
        assert_eq!(VOLUME.after_key(50, Key::Home), 0);
        assert_eq!(VOLUME.after_key(50, Key::End), 100);
        assert_eq!(VOLUME.pressed_at(233.0), 50);
    }
}
