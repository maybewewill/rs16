//! The console of the original (`CGameConsoleDialog`, GameUI.dll 0x10027ec0).

mod line;
mod text;

use std::collections::HashMap;

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::TextAlignment;
use cs_cvar::{CVarRegistry, EngineAction};
use cs_vfs::Vfs;
use egui::{Color32, CornerRadius, Event, Key, Pos2, Rect, Sense, TextureHandle, Vec2};

use crate::ui::SizedArea;
use crate::ui::double_click::double_press;
use crate::ui::vgui_theme::{VguiPalette, paint_vgui_bevel};
use crate::ui::vgui2::{
    TrackerCtx, VguiRuntime, WHEEL_ROWS, draw_tracker_button_rect, draw_tracker_close_button,
    draw_tracker_scroll_bar, draw_tracker_text_entry_rect, focus_tracker_text_entry,
    paint_tracker_size_grip, paint_tracker_title, set_tracker_text_cursor,
    tracker_close_button_rect, tracker_text_entry_id, wheel_notches,
};
use line::TypedLine;
use text::ConsoleText;

/// The scroll bar of the text is so wide at every size of the screen.
const BAR: f32 = 18.0;
/// And so is the picture of the corner that resizes the window.
const GRIP: f32 = 14.0;
const ENTRY: &str = "cs16_console_input";

/// Render context for [`ConsoleUi`].
pub struct ConsoleRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub available_maps: &'a [String],
    pub palette: VguiPalette,
    pub steam_icon: Option<&'a TextureHandle>,
}

fn scale_of(screen: Rect) -> f32 {
    (screen.height() / 720.0).max(1.0)
}

/// Where the console stands when it opens for the first time.
pub fn console_default_rect(screen: Rect) -> Rect {
    let s = scale_of(screen);
    let scaled = |v: f32| (v * s).trunc();
    Rect::from_min_size(
        screen.min + Vec2::splat(scaled(40.0)),
        Vec2::new(scaled(560.0), scaled(400.0)),
    )
}

/// The parts of the window (0x10029ee0).
#[derive(Debug, Clone, Copy)]
struct Layout {
    text: Rect,
    entry: Rect,
    submit: Rect,
    /// Where the list of suggestions hangs.
    list: Pos2,
}

impl Layout {
    fn new(window: Rect, s: f32) -> Self {
        let [t4, t8, t24, t28, t32, t64] =
            [4.0, 8.0, 24.0, 28.0, 32.0, 64.0].map(|v: f32| (v * s).trunc());
        let row = window.bottom() - 2.0 * t4 - t24;
        let entry = Rect::from_min_size(
            Pos2::new(window.left() + t8, row),
            Vec2::new(window.width() - 3.0 * t8 - t64, t24),
        );
        Self {
            text: Rect::from_min_size(
                window.min + Vec2::new(t8, t28 + t8),
                Vec2::new(
                    window.width() - 2.0 * t8,
                    window.height() - 2.0 * (t4 + t8) - t28 - t24,
                ),
            ),
            entry,
            submit: Rect::from_min_size(
                Pos2::new(window.right() - t64 - t8, row),
                Vec2::new(t64, t24),
            ),
            list: entry.min + Vec2::new(0.0, t32),
        }
    }
}

/// What the keys of the console do in a picture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineKey {
    Next,
    Before,
    Send,
}

#[derive(Default)]
pub struct ConsoleUi {
    pub open: bool,
    text: ConsoleText,
    line: TypedLine,
    request_focus: bool,
    entry_id: Option<egui::Id>,
    /// The text of the line was not typed: the cursor goes behind it.
    cursor_to_end: bool,
    /// The line was filled in before there was a list for it.
    needs_list: bool,
    drag_offset: Vec2,
    size_delta: Vec2,
    /// Widths of the letters in the font of this height.
    widths: (f32, HashMap<char, f32>),
    /// Where the menu of the text with its one entry "Copy" was opened.
    copy_menu: Option<Pos2>,
    /// It was opened and nothing has hidden it for good since.
    comes_back: bool,
}

impl ConsoleUi {
    pub fn open(&mut self) {
        self.open = true;
        self.comes_back = true;
        self.request_focus = true;
    }

    /// Escape or the button in the corner. A line that was not sent stays in the window, its list
    /// of commands does not.
    pub fn close(&mut self) {
        self.open = false;
        self.line.menu = false;
        self.copy_menu = None;
    }

    /// `hideconsole`, or a game that takes the place of the menu.
    pub fn hide(&mut self) {
        self.close();
        self.comes_back = false;
    }

    /// The key of the console, pressed in the console, drops the line, too (GameUI.dll
    /// 0x10029820).
    pub fn close_by_its_key(&mut self) {
        self.line.text.clear();
        self.hide();
    }

    /// Escape in the main menu shows a console again that Escape has closed (hw.dll 0x1022be60).
    pub fn come_back(&mut self) {
        if self.comes_back && !self.open {
            self.open();
        }
    }

    /// Opens the console with `line` in it, as if it was typed (`--ui console:autocomplete`).
    pub fn open_with_line(&mut self, line: &str) {
        self.open();
        self.line.text = line.to_string();
        self.cursor_to_end = true;
        self.needs_list = true;
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        cvars: &mut CVarRegistry,
        c: &ConsoleRenderCtx<'_>,
    ) -> Vec<EngineAction> {
        let mut actions = Vec::new();
        if !self.open {
            return actions;
        }
        let screen = ctx.content_rect();
        let s = scale_of(screen);
        let tc = TrackerCtx {
            ctx,
            vfs: c.vfs,
            palette: c.palette,
            screen_h: screen.height().round().max(480.0) as u32,
            scale: s,
            focus: None,
        };
        let window = self.window(screen);
        let area = egui::Id::unique("cs16_vgui_console");
        let mut close = false;
        egui::Area::new(area)
            .order(egui::Order::Foreground)
            .fixed_pos(window.min)
            .show_sized(ctx, window.size(), |ui| {
                ui.set_min_size(window.size());
                close = self.frame(ui, runtime, &tc, c, window);
                let layout = Layout::new(window, s);
                self.text_panel(ui, runtime, &tc, layout.text, cvars);
                self.typed_line(ui, runtime, &tc, &layout, cvars, c, &mut actions);
                paint_tracker_size_grip(ui.painter(), runtime, &tc, window, GRIP);
            });
        // A click anywhere in the window leaves the cursor in the line.
        let clicked = ctx.input(|i| {
            let clicks = i.pointer.any_pressed() || i.pointer.any_released();
            i.pointer.interact_pos().filter(|_| clicks)
        });
        if let Some(entry) = self.entry_id
            && clicked.is_some_and(|pos| ctx.layer_id_at(pos).is_some_and(|l| l.id == area))
        {
            ctx.memory_mut(|m| m.request_focus(entry));
        }
        self.menus(ctx, runtime, &tc, Layout::new(window, s).list);
        if close {
            self.close();
        }
        actions
    }

    /// Where the window stands after it was moved and resized.
    fn window(&self, screen: Rect) -> Rect {
        let s = scale_of(screen);
        let place = console_default_rect(screen);
        let least = (100.0 * s).trunc();
        let size = (place.size() + self.size_delta)
            .round()
            .clamp(Vec2::splat(least), screen.size().max(Vec2::splat(least)));
        let most = (screen.max - size).max(screen.min);
        let min = (place.min + self.drag_offset)
            .round()
            .clamp(screen.min, most);
        Rect::from_min_size(min, size)
    }

    /// The frame with its title and its button. Gives whether that was clicked.
    fn frame(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        c: &ConsoleRenderCtx<'_>,
        window: Rect,
    ) -> bool {
        ui.painter()
            .rect_filled(window, CornerRadius::ZERO, tc.palette.control_bg);
        paint_vgui_bevel(ui.painter(), window, true, tc.palette);
        let title = c.loc.map(|l| l.resolve("#GameUI_Console"));
        let title = title.filter(|t| !t.is_empty() && !t.starts_with('#'));
        let title = title.unwrap_or("Console");
        paint_tracker_title(ui.painter(), rt, tc, window, title, c.steam_icon);

        let button = tracker_close_button_rect(window, tc.scale);
        let bar = Rect::from_min_max(
            window.min,
            Pos2::new(window.right(), window.top() + (28.0 * tc.scale).trunc()),
        );
        let drag = ui.interact(bar, ui.make_persistent_id("cs16_con_drag"), Sense::drag());
        if drag.dragged() {
            self.drag_offset += drag.drag_delta();
        }
        let corner = Rect::from_min_max(
            window.max - Vec2::splat((18.0 * tc.scale).trunc()),
            window.max,
        );
        let grip = ui.interact(
            corner,
            ui.make_persistent_id("cs16_con_resize"),
            Sense::drag(),
        );
        if grip.dragged() {
            self.size_delta += grip.drag_delta();
        }
        draw_tracker_close_button(ui, rt, tc, "cs16_con_close", button)
    }

    fn text_panel(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        panel: Rect,
        cvars: &CVarRegistry,
    ) {
        let palette = tc.palette;
        ui.painter()
            .rect_filled(panel, CornerRadius::ZERO, palette.window_bg);
        let fonts = rt.tracker_scheme.fonts.clone();
        let measure = |rt: &mut VguiRuntime, text: &str| {
            rt.font_atlas.measure_text_with_scale(
                tc.ctx,
                tc.vfs,
                &fonts,
                "tracker",
                "Default",
                tc.screen_h,
                text,
                tc.scale,
            )
        };
        let tall = measure(rt, "").y;
        if self.widths.0 != tall {
            self.widths = (tall, HashMap::new());
        }
        let widths = &mut self.widths.1;
        let mut advance = |c: char| {
            *widths
                .entry(c)
                .or_insert_with(|| measure(rt, c.encode_utf8(&mut [0; 4])).x)
        };
        let pitch = tall + 1.0;
        self.text.follow(cvars);
        let page = (panel.height() / pitch).trunc().max(1.0) as usize;
        self.text
            .lay_out(panel.width() - BAR, page, tall, &mut advance);

        let inner = panel.shrink(1.0);
        let body = Rect::from_min_max(inner.min, Pos2::new(panel.right() - BAR, inner.bottom()));
        let hit = ui.interact(
            body,
            ui.make_persistent_id("cs16_con_text"),
            Sense::click_and_drag(),
        );
        let held = hit.is_pointer_button_down_on();
        let (left, right) = tc.ctx.input(|i| {
            let pressed = |button| i.pointer.button_pressed(button);
            (
                (i.pointer.primary_down(), i.pointer.primary_pressed()),
                pressed(egui::PointerButton::Secondary),
            )
        });
        if let Some(pos) = hit.interact_pointer_pos().filter(|_| held) {
            let row = ((pos.y - panel.top() - 1.0) / pitch).floor();
            let (x, row) = if row < 0.0 {
                (0.0, 0.0)
            } else {
                (pos.x - panel.left(), row)
            };
            let row = self.text.first + row as usize;
            if right {
                self.copy_menu = Some(pos);
            } else if double_press(tc.ctx).is_some_and(|pos| body.contains(pos)) {
                self.text.select_word(x, row, &mut advance);
            } else if left.0 {
                self.text.select(x, row, left.1, &mut advance);
            }
        }
        if ui.rect_contains_pointer(panel) {
            let rows = -wheel_notches(tc.ctx) * WHEEL_ROWS;
            self.text.first = self.text.range().moved(rows);
        }
        // Its last column lies under the edge of the panel.
        let bar = Rect::from_min_max(
            Pos2::new(panel.right() - BAR, inner.top()),
            Pos2::new(panel.right(), inner.bottom()),
        );
        self.text.first =
            draw_tracker_scroll_bar(ui, rt, tc, "cs16_con_bar", bar, self.text.range());

        let painter = ui.painter_at(inner.intersect(ui.clip_rect()));
        let rows = (panel.height() / pitch).ceil() as usize;
        for row in 0..rows {
            let line = self.text.first + row;
            if line >= self.text.lines() {
                break;
            }
            let mut at = panel.min + Vec2::new(text::INDENT, 1.0 + row as f32 * pitch);
            for part in self.text.parts(line) {
                if part.text.is_empty() {
                    continue;
                }
                let wide = measure(rt, &part.text).x;
                let mut color = if part.developer {
                    palette.bright_control_text
                } else {
                    palette.base_text
                };
                if part.selected {
                    let place = Rect::from_min_size(at, Vec2::new(wide, tall + 1.0));
                    painter.rect_filled(place, CornerRadius::ZERO, palette.selection_bg);
                    color = palette.bright_text;
                }
                paint(rt, tc, &painter, at, &part.text, color);
                at.x += wide;
            }
        }
        paint_vgui_bevel(ui.painter(), panel, false, palette);
    }

    #[allow(clippy::too_many_arguments)]
    fn typed_line(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        layout: &Layout,
        cvars: &mut CVarRegistry,
        c: &ConsoleRenderCtx<'_>,
        actions: &mut Vec<EngineAction>,
    ) {
        let id = tracker_text_entry_id(ui, ENTRY);
        self.entry_id = Some(id);
        if std::mem::take(&mut self.request_focus) {
            focus_tracker_text_entry(ui, ENTRY);
        }
        let mut keys = Vec::new();
        if ui.memory(|m| m.has_focus(id)) {
            keys = self.take_keys(ui.ctx());
        }
        let typed = draw_tracker_text_entry_rect(
            ui,
            rt,
            tc,
            ENTRY,
            layout.entry,
            &mut self.line.text,
            false,
            false,
            true,
        );
        // Tab and the arrows belong to the list, not to the next control.
        let filter = egui::EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: false,
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        if typed || std::mem::take(&mut self.needs_list) {
            let before = self.line.text.len();
            self.line
                .typed(|text| cvars.completion_entries(text, c.available_maps));
            self.cursor_to_end |= self.line.text.len() != before;
        }

        let submit = draw_tracker_button_rect(
            ui,
            rt,
            tc,
            "console_submit_btn",
            layout.submit,
            "Submit",
            TextAlignment::West,
            true,
            true,
        );
        if submit.clicked() {
            keys.push(LineKey::Send);
            self.request_focus = true;
        }
        for key in keys {
            self.cursor_to_end = true;
            match key {
                LineKey::Next => self.line.complete(false),
                LineKey::Before => self.line.complete(true),
                LineKey::Send => {
                    actions.extend(cvars.execute_console_line(&self.line.text));
                    self.line.sent(cvars.completion_entries("", &[]));
                    self.text.show_end();
                }
            }
        }
        if std::mem::take(&mut self.cursor_to_end) {
            let end = self.line.text.chars().count();
            set_tracker_text_cursor(ui.ctx(), id, end, end);
        }
    }

    /// Takes the keys of the console out of the events before the line sees them.
    fn take_keys(&mut self, ctx: &egui::Context) -> Vec<LineKey> {
        let mut keys = Vec::new();
        let mut copy = false;
        let mut all = false;
        let empty = self.line.text.is_empty();
        ctx.input_mut(|i| {
            i.events.retain(|event| match event {
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    let taken = match key {
                        Key::Tab if modifiers.shift => LineKey::Before,
                        Key::Tab | Key::ArrowDown => LineKey::Next,
                        Key::ArrowUp => LineKey::Before,
                        Key::Enter => LineKey::Send,
                        // With nothing typed these keys are for the text above.
                        Key::A if empty && modifiers.command => {
                            all |= *pressed;
                            return false;
                        }
                        _ => return true,
                    };
                    if *pressed {
                        keys.push(taken);
                    }
                    false
                }
                Event::Copy | Event::Cut if empty => {
                    copy = true;
                    false
                }
                // The key that opens the console is never typed.
                Event::Text(text) => !matches!(text.as_str(), "`" | "~" | "ё" | "Ё"),
                _ => true,
            });
        });
        if copy && let Some(text) = self.text.copied() {
            ctx.copy_text(text);
        }
        if all {
            self.text.select_all();
        }
        keys
    }

    /// The list of suggestions and the menu of the text.
    fn menus(
        &mut self,
        ctx: &egui::Context,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        list: Pos2,
    ) {
        if self.line.menu {
            let rows: Vec<String> = self.line.rows().map(String::from).collect();
            if let Some(row) = draw_menu(ctx, rt, tc, "cs16_vgui_console_completion", list, &rows)
                && self.line.click(row)
            {
                self.cursor_to_end = true;
                self.request_focus = true;
            }
        }
        if let Some(pos) = self.copy_menu {
            let rows = ["Copy".to_string()];
            let clicked = draw_menu(ctx, rt, tc, "cs16_vgui_console_copy", pos, &rows).is_some();
            if clicked && let Some(text) = self.text.copied() {
                ctx.copy_text(text);
            }
            let menu = ctx.memory(|m| m.area_rect(egui::Id::unique("cs16_vgui_console_copy")));
            let elsewhere = ctx.input(|i| {
                let at = i.pointer.interact_pos();
                i.pointer.primary_pressed()
                    && !menu.zip(at).is_some_and(|(menu, at)| menu.contains(at))
            });
            if clicked || elsewhere {
                self.copy_menu = None;
            }
        }
    }
}

fn paint(
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    painter: &egui::Painter,
    at: Pos2,
    text: &str,
    color: Color32,
) {
    let fonts = rt.tracker_scheme.fonts.clone();
    rt.font_atlas.paint_text_with_scale(
        painter,
        tc.ctx,
        tc.vfs,
        &fonts,
        "tracker",
        "Default",
        tc.screen_h,
        Rect::from_min_max(at, painter.clip_rect().max.max(at)),
        text,
        color,
        TextAlignment::NorthWest,
        false,
        tc.scale,
    );
}

/// A `vgui2::Menu` (GameUI.dll 0x10076a40). Gives the row that was clicked.
fn draw_menu(
    ctx: &egui::Context,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    id: &str,
    at: Pos2,
    rows: &[String],
) -> Option<usize> {
    let fonts = rt.tracker_scheme.fonts.clone();
    let mut measure = |text: &str| {
        rt.font_atlas.measure_text_with_scale(
            ctx,
            tc.vfs,
            &fonts,
            "tracker",
            "Default",
            tc.screen_h,
            text,
            tc.scale,
        )
    };
    let widest = rows.iter().map(|r| measure(r).x).fold(0.0, f32::max);
    let tall = measure("").y;
    let row_h = (22.0 * tc.scale).trunc();
    let size = Vec2::new(
        6.0 + widest + 8.0 + (5.0 * tc.scale).trunc(),
        rows.len() as f32 * row_h + 2.0,
    );
    let mut clicked = None;
    egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Tooltip)
        .fixed_pos(at)
        .constrain(false)
        .show_sized(ctx, size, |ui| {
            let (menu, _) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter()
                .rect_filled(menu, CornerRadius::ZERO, tc.palette.control_bg);
            paint_vgui_bevel(ui.painter(), menu, true, tc.palette);
            for (i, text) in rows.iter().enumerate() {
                let row = Rect::from_min_size(
                    menu.min + Vec2::new(0.0, i as f32 * row_h),
                    Vec2::new(size.x - 1.0, row_h),
                );
                let hit = ui.interact(row, ui.make_persistent_id((id, i)), Sense::click());
                let mut color = tc.palette.dim_text;
                if hit.hovered() {
                    ui.painter()
                        .rect_filled(row, CornerRadius::ZERO, tc.palette.selection_bg);
                    color = tc.palette.bright_text;
                }
                let place = row.min + Vec2::new(6.0, ((row_h - tall) * 0.5).trunc());
                paint(rt, tc, ui.painter(), place, text, color);
                if hit.clicked() {
                    clicked = Some(i);
                }
            }
        });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The console on a screen of 1280x720 without files of the game.
    #[derive(Default)]
    struct Screen {
        ctx: egui::Context,
        rt: VguiRuntime,
        console: ConsoleUi,
        time: f64,
    }

    impl Screen {
        fn step(&mut self, cvars: &mut CVarRegistry, events: Vec<Event>) -> Vec<EngineAction> {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let render = ConsoleRenderCtx {
                vfs: None,
                loc: None,
                available_maps: &[],
                palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                steam_icon: None,
            };
            let mut actions = Vec::new();
            let mut out = self.ctx.clone().run_ui(input, |ui| {
                actions.extend(self.console.show(ui.ctx(), &mut self.rt, cvars, &render));
            });
            out.textures_delta.clear();
            actions
        }

        fn write(&mut self, cvars: &mut CVarRegistry, text: &str) {
            for c in text.chars() {
                self.step(cvars, vec![Event::Text(c.to_string())]);
            }
        }

        fn press(&mut self, cvars: &mut CVarRegistry, key: Key) {
            for pressed in [true, false] {
                let event = Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                self.step(cvars, vec![event]);
            }
        }

        fn click(&mut self, cvars: &mut CVarRegistry, pos: Pos2) {
            self.step(cvars, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let event = Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                self.step(cvars, vec![event]);
            }
        }
    }

    fn opened() -> (Screen, CVarRegistry) {
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut screen = Screen::default();
        screen.console.open();
        screen.step(&mut cvars, Vec::new());
        screen.step(&mut cvars, Vec::new());
        (screen, cvars)
    }

    /// The scene `con5` of the original.
    #[test]
    fn keys_complete_the_line_and_go_on_behind_it() {
        let (mut screen, mut cvars) = opened();
        screen.write(&mut cvars, "`bin");
        assert_eq!(screen.console.line.text, "bin");
        assert!(screen.console.line.menu);
        screen.press(&mut cvars, Key::Tab);
        assert_eq!(screen.console.line.text, "bind ");
        // The cursor stands behind the new text.
        screen.write(&mut cvars, "p");
        assert_eq!(screen.console.line.text, "bind p");
        screen.press(&mut cvars, Key::Enter);
        assert_eq!(screen.console.line.text, "");
        assert!(!screen.console.line.menu);
        assert!(cvars.log_lines().iter().any(|l| l.text == "] bind p"));
        screen.write(&mut cvars, "x");
        screen.press(&mut cvars, Key::Backspace);
        screen.press(&mut cvars, Key::ArrowUp);
        assert_eq!(screen.console.line.text, "bind p");
        screen.write(&mut cvars, "2");
        assert_eq!(screen.console.line.text, "bind p2");
    }

    #[test]
    fn a_click_on_a_suggestion_takes_it_and_typing_goes_on() {
        let (mut screen, mut cvars) = opened();
        screen.write(&mut cvars, "toggleco");
        assert!(screen.console.line.menu);
        let window =
            console_default_rect(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)));
        let list = Layout::new(window, 1.0).list;
        screen.click(&mut cvars, list + Vec2::new(12.0, 11.0));
        assert_eq!(screen.console.line.text, "toggleconsole ");
        assert!(!screen.console.line.menu);
        screen.step(&mut cvars, Vec::new());
        screen.write(&mut cvars, "z");
        assert_eq!(screen.console.line.text, "toggleconsole z");
    }

    #[test]
    fn a_press_on_the_text_leaves_the_cursor_in_the_line() {
        let (mut screen, mut cvars) = opened();
        cvars.info("some words");
        screen.write(&mut cvars, "ab");
        screen.click(&mut cvars, Pos2::new(200.0, 200.0));
        screen.step(&mut cvars, Vec::new());
        screen.write(&mut cvars, "c");
        assert_eq!(screen.console.line.text, "abc");
        // A click into the line puts the cursor there: before the first letter.
        screen.click(&mut cvars, Pos2::new(51.0, 420.0));
        screen.write(&mut cvars, "z");
        assert_eq!(screen.console.line.text, "zabc");
    }

    /// Measured in the original at 1280x800.
    #[test]
    fn the_parts_stand_where_the_original_has_them() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let window = console_default_rect(screen);
        let rect = |x0, y0, x1, y1| Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
        assert_eq!(window, rect(44.0, 44.0, 666.0, 488.0));
        let parts = Layout::new(window, 800.0 / 720.0);
        assert_eq!(parts.text, rect(52.0, 83.0, 658.0, 446.0));
        assert_eq!(parts.entry, rect(52.0, 454.0, 579.0, 480.0));
        assert_eq!(parts.submit, rect(587.0, 454.0, 658.0, 480.0));
        assert_eq!(parts.list, Pos2::new(52.0, 489.0));
    }
}
