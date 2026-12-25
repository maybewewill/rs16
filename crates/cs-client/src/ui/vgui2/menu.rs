//! The menu that opens at the pointer (`vgui2::Menu` of GameUI.dll and ServerBrowser.dll).

use cs_assets::vgui_res::TextAlignment;
use egui::{Key, Pos2, Rect, Sense, Vec2};

use super::border::{TrackerBorder, paint_tracker_border, tracker_color};
use super::controls::{TrackerCtx, paint_tracker_icon, paint_tracker_label_rect};
use super::runtime::VguiRuntime;
use crate::ui::SizedArea;

/// The name it has for the keyboard of its window.
const NAME: &str = "PopupMenu";

/// A row of a menu.
#[derive(Debug, Clone, Copy)]
pub struct MenuRow<'a> {
    pub text: &'a str,
    pub enabled: bool,
    /// Whether it has a mark, for a row that can have one.
    pub checked: Option<bool>,
}

impl<'a> MenuRow<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            enabled: true,
            checked: None,
        }
    }
}

/// What a menu keeps from picture to picture.
#[derive(Debug, Clone, Copy, Default)]
pub struct PopupMenu {
    at: Option<Pos2>,
    armed: Option<usize>,
    pointer: Option<Pos2>,
    /// It has been drawn, so a press beside it closes it.
    drawn: bool,
}

/// How far the mark of a row stands from its left edge.
const MARK_INSET: f32 = 6.0;

impl PopupMenu {
    pub fn open(&mut self, at: Pos2) {
        *self = Self {
            at: Some(at),
            ..Self::default()
        };
    }

    pub fn is_open(&self) -> bool {
        self.at.is_some()
    }

    fn close(&mut self, tc: &TrackerCtx<'_>) {
        self.at = None;
        if let Some(focus) = tc.focus {
            let mut focus = focus.borrow_mut();
            if focus.list_open(NAME) {
                focus.close_list();
            }
        }
        tc.ctx.request_repaint();
    }

    /// Draws the open menu above everything (`Menu::PerformLayout`, 0x10076a40; its keys are in
    /// 0x10076080). Gives the row that was chosen.
    pub fn show(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        area: &str,
        rows: &[MenuRow<'_>],
    ) -> Option<usize> {
        let at = self.at?;
        if rows.is_empty() {
            self.close(tc);
            return None;
        }
        if let Some(focus) = tc.focus {
            focus.borrow_mut().open_list(NAME);
        }
        let mark = tc.t(21.0);
        let marks = rows.iter().any(|row| row.checked.is_some());
        let before = if marks { tc.t(MARK_INSET) + mark } else { 0.0 };
        let texts = rows
            .iter()
            .map(|row| rt.tracker_text_width(tc, "Default", row.text));
        let wide = before + tc.t(6.0) + texts.fold(0.0, f32::max) + 8.0;
        let row_h = tc.t(22.0);
        let size = Vec2::new(wide + tc.t(5.0), row_h * rows.len() as f32 + 2.0);
        // It opens to the left and upwards where there is no room for it.
        let screen = tc.ctx.content_rect();
        let place = |at: f32, size: f32, min: f32, max: f32| {
            if at + size <= max { at } else { at - size }.max(min)
        };
        let menu = Rect::from_min_size(
            Pos2::new(
                place(at.x, size.x, screen.left(), screen.right()),
                place(at.y, size.y, screen.top(), screen.bottom()),
            ),
            size,
        );
        let row_at = |i: usize| {
            let top = menu.top() + 1.0 + i as f32 * row_h;
            Rect::from_min_size(Pos2::new(menu.left() + 1.0, top), Vec2::new(wide, row_h))
        };

        let mut chosen = None;
        let mut closed = false;
        let next = |armed: Option<usize>, back: bool| {
            let count = rows.len();
            let from = armed.unwrap_or(if back { 0 } else { count - 1 });
            let by = if back { count - 1 } else { 1 };
            (1..=count)
                .map(|step| (from + by * step) % count)
                .find(|&at| rows[at].enabled)
        };
        tc.ctx.input_mut(|i| {
            i.events.retain(|event| {
                let egui::Event::Key { key, pressed, .. } = event else {
                    return true;
                };
                match key {
                    _ if !pressed => {}
                    Key::ArrowUp => self.armed = next(self.armed, true),
                    Key::ArrowDown => self.armed = next(self.armed, false),
                    Key::Enter => {
                        chosen = self.armed;
                        closed = chosen.is_some();
                    }
                    Key::Escape => closed = true,
                    _ => {}
                }
                !pressed
            });
        });

        let colors = |rt: &VguiRuntime, bg, fg| {
            (
                tracker_color(rt, bg, tc.palette.window_bg),
                tracker_color(rt, fg, tc.palette.dim_text),
            )
        };
        let plain = colors(rt, "Menu/BgColor", "Menu/FgColor");
        let armed = colors(rt, "Menu/ArmedBgColor", "Menu/ArmedFgColor");
        egui::Area::new(egui::Id::unique(area))
            .fade_in(false)
            .order(egui::Order::Tooltip)
            .fixed_pos(menu.min)
            .show_sized(tc.ctx, menu.size(), |ui| {
                ui.allocate_rect(menu, Sense::CLICK);
                let (pointer, pressed, released) = tc.ctx.input(|i| {
                    let at = i.pointer.hover_pos();
                    (at, i.pointer.any_pressed(), i.pointer.primary_released())
                });
                let p = ui.painter().clone();
                p.rect_filled(menu, 0.0, plain.0);
                for (i, row) in rows.iter().enumerate() {
                    let place = row_at(i);
                    if row.enabled && pointer.is_some_and(|at| place.contains(at)) {
                        if pointer != self.pointer {
                            self.armed = Some(i);
                        }
                        if released && self.drawn {
                            chosen = Some(i);
                            closed = true;
                        }
                    }
                    let (bg, fg) = if self.armed == Some(i) { armed } else { plain };
                    p.rect_filled(place, 0.0, bg);
                    if row.checked == Some(true) {
                        let top = place.top() + ((row_h - mark) * 0.5).trunc();
                        let min = Pos2::new(place.left() + tc.t(MARK_INSET), top);
                        let size = Vec2::splat(mark);
                        paint_tracker_icon(&p, rt, tc, "resource/icon_checked", min, size);
                    }
                    let mut text = place;
                    text.min.x += before + tc.t(6.0);
                    let west = TextAlignment::West;
                    paint_tracker_label_rect(
                        &p,
                        rt,
                        tc,
                        text,
                        row.text,
                        "Default",
                        west,
                        fg,
                        false,
                        row.enabled,
                    );
                }
                paint_tracker_border(&p, rt, tc, TrackerBorder::Raised, menu, None);
                closed |= self.drawn && pressed && pointer.is_none_or(|at| !menu.contains(at));
                self.pointer = pointer;
            });
        self.drawn = true;
        if closed {
            self.close(tc);
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::vgui_theme::VguiPalette;
    use egui::{Event, Modifiers, PointerButton};

    fn picture(
        ctx: &egui::Context,
        rt: &mut VguiRuntime,
        menu: &mut PopupMenu,
        events: Vec<Event>,
    ) -> Option<usize> {
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events,
            ..Default::default()
        });
        let tc = TrackerCtx {
            ctx,
            vfs: None,
            palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
            screen_h: 720,
            scale: 1.0,
            focus: None,
        };
        let mut rows = ["one", "two", "three"].map(MenuRow::new);
        rows[1].enabled = false;
        let chosen = menu.show(rt, &tc, "a_menu", &rows);
        ctx.end_pass().drop_without_applying_deltas();
        chosen
    }

    #[test]
    fn keys_and_mouse_choose_a_row_that_is_on() {
        let (ctx, mut rt) = (egui::Context::default(), VguiRuntime::new());
        let mut menu = PopupMenu::default();
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        menu.open(Pos2::new(100.0, 100.0));
        assert_eq!(picture(&ctx, &mut rt, &mut menu, vec![]), None);
        // ENTER does nothing before a row is armed.
        picture(&ctx, &mut rt, &mut menu, vec![key(Key::Enter)]);
        assert!(menu.is_open());
        let events = vec![key(Key::ArrowDown), key(Key::ArrowDown), key(Key::Enter)];
        assert_eq!(picture(&ctx, &mut rt, &mut menu, events), Some(2));
        assert!(!menu.is_open());

        let button = |x, y, pressed| Event::PointerButton {
            pos: Pos2::new(x, y),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        // The second row is off, the first one is not.
        for (y, wanted) in [(133.0, None), (110.0, Some(0))] {
            menu.open(Pos2::new(100.0, 100.0));
            picture(&ctx, &mut rt, &mut menu, vec![]);
            let at = Pos2::new(110.0, y);
            let events = vec![Event::PointerMoved(at), button(at.x, y, true)];
            assert_eq!(picture(&ctx, &mut rt, &mut menu, events), None);
            let events = vec![button(at.x, y, false)];
            assert_eq!(picture(&ctx, &mut rt, &mut menu, events), wanted);
            assert_eq!(menu.is_open(), wanted.is_none());
        }
        // A press beside it closes it.
        let events = vec![
            Event::PointerMoved(Pos2::new(500.0, 500.0)),
            button(500.0, 500.0, true),
        ];
        assert_eq!(picture(&ctx, &mut rt, &mut menu, events), None);
        assert!(!menu.is_open());
    }
}
