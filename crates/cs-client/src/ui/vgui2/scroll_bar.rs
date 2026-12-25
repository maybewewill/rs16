//! The upright scroll bar of the original (`vgui2::ScrollBar`, GameUI.dll 0x10060110, and its
//! `ScrollBarSlider`, 0x10084d70).

use egui::{CornerRadius, Pos2, Rect, Sense, Vec2};

use super::controls::{
    ScrollBarArrowDir, TrackerCtx, draw_tracker_scrollbar_arrow, paint_tracker_bevel_rect,
};
use super::runtime::VguiRuntime;

/// The wheel moves by three rows a notch.
pub const WHEEL_ROWS: isize = 3;

/// What a bar stands for: `page` of `all` rows are in sight, from the row `first` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrollRange {
    pub first: usize,
    pub page: usize,
    pub all: usize,
}

impl ScrollRange {
    /// The first row while the last one is in sight.
    pub fn end(self) -> usize {
        self.all.saturating_sub(self.page)
    }

    /// The first row after a move by `rows`.
    pub fn moved(self, rows: isize) -> usize {
        self.first.saturating_add_signed(rows).min(self.end())
    }

    /// The knob: from which to which row of pixels of a track `len` high in a bar `wide` wide. None
    /// while everything is in sight.
    fn knob(self, wide: f32, len: f32) -> Option<(f32, f32)> {
        if self.end() == 0 {
            return None;
        }
        let tall = (self.page as f32 / self.all as f32 * len).max(wide);
        let top = (len - tall) * self.first.min(self.end()) as f32 / self.end() as f32;
        Some((top.trunc(), (top + tall).trunc().min(len)))
    }

    /// The first row when the knob was dragged to `top`: near the end it snaps to it.
    fn dragged_to(self, top: f32, wide: f32, len: f32) -> usize {
        let slider = len + 1.0;
        let (page, all) = (self.page as f32, self.all as f32);
        let way = slider - (page / all * slider).max(wide);
        let rows = top / way * (all - page);
        if (page + rows - all).abs() < all * 0.01 {
            return self.end();
        }
        ((rows + 0.5).max(0.0) as usize).min(self.end())
    }
}

/// How the knob is being dragged: where it was and where the pointer took it.
#[derive(Clone, Copy)]
struct Drag {
    top: f32,
    from: f32,
}

/// Draws the bar into `bar`, whose last column stays free, and gives the first row to show.
/// Arrows, knob and track work as in the original: a press beside the knob turns a page.
pub fn draw_tracker_scroll_bar(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    bar: Rect,
    range: ScrollRange,
) -> usize {
    draw_tracker_scroll_bar_by(ui, rt, tc, id_salt, bar, range, 1)
}

/// A bar that counts pixels: its arrows move by `step` of them.
pub fn draw_tracker_scroll_bar_by(
    ui: &mut egui::Ui,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id_salt: &str,
    bar: Rect,
    mut range: ScrollRange,
    step: isize,
) -> usize {
    /// An arrow held down moves on after 0.4 s, then every 0.05 s (0x100608d0).
    const HELD: (f64, f64) = (0.4, 0.05);
    range.first = range.first.min(range.end());
    let wide = bar.width();
    let track = Rect::from_min_max(
        bar.min + Vec2::new(0.0, wide),
        bar.max - Vec2::new(1.0, wide),
    );
    ui.painter()
        .rect_filled(track, CornerRadius::ZERO, tc.palette.control_dark_bg);

    let (now, pressed, down, pointer) = tc.ctx.input(|i| {
        let origin = i.pointer.press_origin();
        let down = i.pointer.primary_down().then_some(origin).flatten();
        let at = i.pointer.interact_pos();
        (i.time, i.pointer.primary_pressed(), down, at)
    });
    let size = Vec2::new(track.width(), wide);
    let arrows = [
        ("up", ScrollBarArrowDir::Up, bar.top(), -step),
        ("down", ScrollBarArrowDir::Down, track.bottom(), step),
    ];
    for (name, dir, top, by) in arrows {
        let salt = format!("{id_salt}_{name}");
        let place = Rect::from_min_size(Pos2::new(bar.left(), top), size);
        draw_tracker_scrollbar_arrow(ui, rt, tc, &salt, place, dir);
        let next_id = ui.make_persistent_id(&salt).with("next");
        if !down.is_some_and(|origin| place.contains(origin)) {
            tc.ctx.data_mut(|d| d.remove::<f64>(next_id));
            continue;
        }
        let next: Option<f64> = tc.ctx.data(|d| d.get_temp(next_id));
        if next.is_none_or(|next| now >= next) {
            range.first = range.moved(by);
            let wait = if next.is_none() { HELD.0 } else { HELD.1 };
            tc.ctx.data_mut(|d| d.insert_temp(next_id, now + wait));
        }
        tc.ctx.request_repaint();
    }

    let id = ui.make_persistent_id(id_salt).with("track");
    let hit = ui.interact(track, id, Sense::click_and_drag());
    let Some((mut top, mut bottom)) = range.knob(wide, track.height()) else {
        tc.ctx.data_mut(|d| d.remove::<Drag>(id));
        return range.first;
    };
    let held = hit.is_pointer_button_down_on();
    if !held {
        tc.ctx.data_mut(|d| d.remove::<Drag>(id));
    }
    if let Some(pointer) = pointer.filter(|_| held) {
        let y = pointer.y - track.top();
        if pressed {
            if y < top {
                range.first = range.moved(-(range.page as isize));
            } else if y >= bottom {
                range.first = range.moved(range.page as isize);
            } else {
                let drag = Drag { top, from: y };
                tc.ctx.data_mut(|d| d.insert_temp(id, drag));
            }
            (top, bottom) = range.knob(wide, track.height()).unwrap_or((top, bottom));
        } else if let Some(drag) = tc.ctx.data(|d| d.get_temp::<Drag>(id)) {
            let tall = bottom - top;
            top = (drag.top + (y - drag.from).trunc()).clamp(0.0, track.height() - tall);
            bottom = top + tall;
            range.first = range.dragged_to(top, wide, track.height());
        }
    }
    let knob = Rect::from_min_max(
        Pos2::new(track.left(), track.top() + top),
        Pos2::new(track.right(), track.top() + bottom),
    );
    ui.painter()
        .rect_filled(knob, CornerRadius::ZERO, tc.palette.control_bg);
    paint_tracker_bevel_rect(ui.painter(), knob, true, tc.palette);
    range.first
}

/// The notches the wheel was turned by in this frame, upwards positive.
pub fn wheel_notches(ctx: &egui::Context) -> isize {
    ctx.input(|i| {
        let turned = i.events.iter().map(|event| match event {
            egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => delta.y.signum() as isize,
            _ => 0,
        });
        turned.sum()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn range(first: usize, page: usize, all: usize) -> ScrollRange {
        ScrollRange { first, page, all }
    }

    #[test]
    fn the_knob_stands_where_the_original_has_it() {
        // Measured behind `cmdlist` at 1280x800: rows 301 to 324 of a track of 325.
        assert_eq!(range(281, 22, 303).knob(18.0, 325.0), Some((301.0, 325.0)));
        assert_eq!(range(0, 22, 303).knob(18.0, 325.0), Some((0.0, 23.0)));
        assert_eq!(range(0, 22, 22).knob(18.0, 325.0), None);
        // Never shorter than the bar is wide.
        assert_eq!(range(0, 22, 9000).knob(18.0, 325.0), Some((0.0, 18.0)));
        assert_eq!(
            range(8978, 22, 9000).knob(18.0, 325.0),
            Some((307.0, 325.0))
        );
    }

    #[test]
    fn dragging_reaches_both_ends_and_the_rows_between() {
        let r = range(0, 20, 60);
        assert_eq!(r.dragged_to(0.0, 18.0, 299.0), 0);
        assert_eq!(r.dragged_to(100.0, 18.0, 299.0), 20);
        assert_eq!(r.dragged_to(199.0, 18.0, 299.0), 40);
        assert_eq!(r.dragged_to(500.0, 18.0, 299.0), 40);
    }

    #[test]
    fn a_move_stays_in_the_range() {
        assert_eq!(range(5, 10, 30).moved(-9), 0);
        assert_eq!(range(5, 10, 30).moved(99), 20);
        assert_eq!(range(0, 10, 4).moved(3), 0);
    }
}
