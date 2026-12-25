//! Windows of the menu without pages (`vgui2::Frame` of GameUI.dll), and its questions
//! (`vgui2::MessageBox` and `QueryBox`).

use std::cell::RefCell;

use cs_assets::vgui_res::TextAlignment;
use egui::{Order, Pos2, Rect, Sense, TextureHandle, Vec2};

use super::button::draw_tracker_button_rect;
use super::controls::{TrackerCtx, paint_tracker_label_rect};
use super::focus::WindowFocus;
use super::property::{WindowParts, draw_tracker_window_with, tracker_client_area};
use super::runtime::VguiRuntime;
use crate::ui::SizedArea;

/// The place of a window that may have been dragged, but not off the screen.
pub fn moved_window(screen: Rect, window: Rect, drag: &mut Vec2) -> Rect {
    let free = (screen.size() - window.size()).max(Vec2::ZERO);
    let min = (window.min + *drag).round();
    let min = min.clamp(screen.min, screen.min + free);
    if min != (window.min + *drag).round() {
        *drag = min - window.min;
    }
    Rect::from_min_size(min, window.size())
}

/// What a window looks like in this picture.
pub struct DialogLook<'a> {
    /// The name of its area in egui.
    pub area: &'a str,
    pub order: Order,
    pub title: &'a str,
    pub icon: Option<&'a TextureHandle>,
    /// In pixels of the screen.
    pub size: Vec2,
    /// The window opens in the middle of this one, or of the screen.
    pub over: Option<Rect>,
    pub parts: WindowParts,
    /// Another window has the keys.
    pub asleep: bool,
}

/// The texts of a question. Without `cancel` it is a message.
pub struct MessageTexts<'a> {
    pub title: &'a str,
    pub text: &'a str,
    pub ok: &'a str,
    pub cancel: Option<&'a str>,
}

/// What a window keeps from picture to picture.
#[derive(Debug, Clone, Default)]
pub struct DialogState {
    focus: WindowFocus,
    drag: Vec2,
    /// The last picture with the window.
    drawn: Option<u64>,
    /// Where a window over another one has opened. It stays there when that one moves.
    opened: Option<Pos2>,
}

impl DialogState {
    /// Whether the window was not in the last picture.
    pub fn is_new(&self, ctx: &egui::Context) -> bool {
        let now = ctx.cumulative_pass_nr();
        self.drawn.is_none_or(|last| last + 1 < now)
    }

    /// Draws the window and with `add` what stands in it. Gives whether its close button was
    /// pressed.
    pub fn show(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        look: &DialogLook<'_>,
        add: impl FnOnce(&mut egui::Ui, &mut VguiRuntime, &TrackerCtx<'_>, Rect),
    ) -> bool {
        // The key that has opened the window does nothing in it.
        let fresh = self.is_new(tc.ctx);
        self.drawn = Some(tc.ctx.cumulative_pass_nr());
        if fresh {
            self.focus = WindowFocus::default();
            let middle = |over: Rect| over.min + ((over.size() - look.size) * 0.5).floor();
            self.opened = look.over.map(middle);
        }
        let focus = RefCell::new(std::mem::take(&mut self.focus));
        let mut tc = *tc;
        tc.focus = Some(&focus);
        focus.borrow_mut().begin(tc.ctx, (0, 0), &[]);
        focus.borrow_mut().sleep(fresh || look.asleep);

        let screen = tc.ctx.content_rect();
        let middle = screen.min + ((screen.size() - look.size) * 0.5).floor();
        let window = Rect::from_min_size(self.opened.unwrap_or(middle), look.size);
        let window = moved_window(screen, window, &mut self.drag);
        let mut closed = false;
        egui::Area::new(egui::Id::unique(look.area))
            .fade_in(false)
            .order(look.order)
            .fixed_pos(window.min)
            .show_sized(tc.ctx, window.size(), |ui| {
                ui.allocate_exact_size(window.size(), Sense::hover());
                let events = draw_tracker_window_with(
                    ui, rt, &tc, window, look.title, look.icon, look.parts,
                );
                self.drag += events.dragged;
                closed = events.closed;
                add(ui, rt, &tc, window);
            });
        focus.borrow_mut().end(tc.ctx);
        self.focus = focus.into_inner();
        closed
    }

    /// `vgui2::MessageBox` (0x1005b2b0, 0x1005b640) or `QueryBox` (0x10079000). Gives true for the
    /// first button and false for the other one.
    pub fn ask(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        area: &str,
        icon: Option<&TextureHandle>,
        texts: &MessageTexts<'_>,
    ) -> Option<bool> {
        let line = rt.tracker_font_tall(tc, "Default");
        let lines: Vec<&str> = texts.text.split('\n').collect();
        let widths = lines
            .iter()
            .map(|l| rt.tracker_text_width(tc, "Default", l));
        let text = Vec2::new(widths.fold(0.0, f32::max), line * lines.len() as f32);
        // A button is at least as large as every control is when it is made.
        let mut button = |label: &str| {
            let wide = rt.tracker_text_width(tc, "Default", label) + tc.t(6.0) + tc.t(10.0);
            Vec2::new(wide, line + tc.t(10.0)).max(Vec2::new(64.0, 24.0))
        };
        let ok = button(texts.ok);
        let cancel = texts.cancel.map(&mut button);
        let size = text + Vec2::splat(tc.t(100.0));
        let size = Vec2::new(size.x.max(2.0 * ok.x + 100.0), size.y);
        let look = DialogLook {
            area,
            order: Order::Tooltip,
            title: texts.title,
            icon,
            size,
            over: None,
            parts: WindowParts {
                close: false,
                grip: false,
            },
            asleep: false,
        };
        // Nothing else takes a click.
        let screen = tc.ctx.content_rect();
        egui::Area::new(egui::Id::unique((area, "around")))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show_sized(tc.ctx, screen.size(), |ui| {
                ui.allocate_rect(screen, Sense::CLICK | Sense::DRAG);
            });
        let mut answer = None;
        self.show(rt, tc, &look, |ui, rt, tc, window| {
            let places = [("OKButton", 1), ("CancelButton", 2)];
            if let Some(focus) = tc.focus {
                let places = places.map(|(name, at)| (name.to_string(), at));
                focus.borrow_mut().page_layout(places.into(), None);
            }
            let client = tracker_client_area(rt, tc, window);
            let edge = client.left() - window.left();
            let middle = client.left() + ((client.width() + edge) / 2.0).trunc();
            let at = egui::pos2(middle - (text.x / 2.0).trunc(), client.top() + tc.t(15.0));
            paint_tracker_label_rect(
                ui.painter(),
                rt,
                tc,
                Rect::from_min_size(at, text),
                texts.text,
                "Default",
                TextAlignment::West,
                tc.palette.base_text,
                false,
                true,
            );
            let bottom = client.bottom() - tc.t(15.0);
            let left = if cancel.is_some() {
                middle - ok.x - tc.t(1.0)
            } else {
                middle - (ok.x / 2.0).trunc()
            };
            let mut button = |name: &str, label: &str, left: f32, size: Vec2| {
                let place = Rect::from_min_size(egui::pos2(left, bottom - size.y), size);
                let west = TextAlignment::West;
                draw_tracker_button_rect(ui, rt, tc, name, place, label, west, false, true)
                    .clicked()
            };
            if button("OKButton", texts.ok, left, ok) {
                answer = Some(true);
            }
            if let (Some(label), Some(size)) = (texts.cancel, cancel)
                && button("CancelButton", label, middle + tc.t(16.0), size)
            {
                answer = Some(false);
            }
        });
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::vgui_theme::VguiPalette;
    use egui::{Event, Key, Modifiers};

    /// Asks a question and presses these keys one after the other.
    fn answer(keys: &[Key]) -> Option<bool> {
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::new();
        let mut question = DialogState::default();
        let mut frame = |events: Vec<Event>| {
            let mut answer = None;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let tc = TrackerCtx {
                    ctx: ui.ctx(),
                    vfs: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    screen_h: 720,
                    scale: 1.0,
                    focus: None,
                };
                let texts = MessageTexts {
                    title: "Quit game",
                    text: "Do you wish to stop playing now?",
                    ok: "Quit game",
                    cancel: Some("Cancel"),
                };
                let given = question.ask(&mut rt, &tc, "question", None, &texts);
                answer = answer.or(given);
            });
            out.textures_delta.clear();
            answer
        };
        let mut given = frame(Vec::new()).or(frame(Vec::new()));
        for &key in keys {
            for pressed in [true, false] {
                let event = Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                };
                given = given.or(frame(vec![event]));
            }
        }
        given.or(frame(Vec::new()))
    }

    /// Photographed in the original: TAB and every arrow go to the other button.
    #[test]
    fn the_keys_walk_between_the_two_answers() {
        assert_eq!(answer(&[]), None);
        assert_eq!(answer(&[Key::Enter]), Some(true));
        assert_eq!(answer(&[Key::Space]), Some(true));
        for key in [Key::Tab, Key::ArrowRight, Key::ArrowLeft] {
            assert_eq!(answer(&[key, Key::Enter]), Some(false), "{key:?}");
            assert_eq!(answer(&[key, key, Key::Enter]), Some(true), "{key:?} twice");
        }
    }
}
