//! The page "Keyboard" (`COptionsSubKeyboard` of GameUI.dll) with its list (`VControlsListPanel`,
//! a `SectionedListPanel`).

use std::collections::BTreeMap;

use cs_assets::vgui_res::TextAlignment;
use cs_cvar::CVarRegistry;
use egui::{Color32, Key, Pos2, Rect, Sense, Vec2};

use super::pages::notes;
use super::{KbActEntry, OptionsRenderCtx, OptionsUi, STANDARD_BIND_ACTIONS, parse_kb_def_list};
use crate::ui::vgui2::focus::take_key;
use crate::ui::vgui2::{
    ScrollRange, TrackerBorder, TrackerCtx, TrackerForm, VguiRuntime, draw_tracker_scroll_bar_by,
    localized, paint_tracker_border, paint_tracker_label_rect, tracker_border_inside,
    wheel_notches,
};

const LIST: &str = "listpanel_keybindlist";

/// The columns: what a key does, the key, and the other key. The list is wider than that of the
/// original (0x10034460).
const COLUMNS: [f32; 3] = [350.0, 194.0, 194.0];

/// The list stands so many pixels from its border, and so many are between two sections.
const EDGE: f32 = 5.0;
const SECTION_GAP: f32 = 8.0;

/// A notch of the wheel and an arrow of the bar move the list by so many pixels.
const WHEEL_STEP: isize = 60;
const ARROW_STEP: isize = 20;

/// The keys of an action: "Key/Button" and "Alternate". A third one is not shown.
type Shown = [String; 2];

/// What the page keeps from the moment the dialog opens.
#[derive(Default)]
pub(super) struct KeyboardPage {
    /// By the command in small letters. None until the page has looked at the game's keys.
    keys: Option<BTreeMap<String, Shown>>,
    /// The chosen action, counted without the headers.
    chosen: usize,
    /// How many pixels of the list are above its window.
    first: usize,
}

impl KeyboardPage {
    /// `FillInCurrentBindings`: the engine names its keys in the order of their numbers, and each
    /// key found pushes the one before to "Alternate".
    fn shown(&mut self, cvars: &CVarRegistry) -> &mut BTreeMap<String, Shown> {
        self.keys.get_or_insert_with(|| {
            let mut binds: Vec<(&String, &String)> = cvars.binds().iter().collect();
            binds.sort_by_key(|(key, _)| key_number(key));
            let mut keys = BTreeMap::new();
            for (key, command) in binds {
                push(&mut keys, command, key);
            }
            keys
        })
    }

    fn keys_of(&mut self, cvars: &CVarRegistry, command: &str) -> Shown {
        let keys = self.shown(cvars).get(&command.to_ascii_lowercase());
        keys.cloned().unwrap_or_default()
    }

    /// `AddBinding` (0x10032970): the key leaves the action it had, and the key of `command`
    /// becomes the alternate one. What was the alternate stays bound, but is no longer shown.
    pub(super) fn bind(&mut self, cvars: &mut CVarRegistry, command: &str, key: &str) {
        let key = cs_cvar::normalize_key_name(key);
        if self.keys_of(cvars, command)[0] == key {
            return;
        }
        let keys = self.shown(cvars);
        forget(keys, &key);
        push(keys, command, &key);
        cvars.bind(&key, command);
    }

    /// `ClearItem` (0x10034080): takes the shown keys away from an action.
    fn clear(&mut self, cvars: &mut CVarRegistry, command: &str) {
        for key in self.keys_of(cvars, command) {
            if !key.is_empty() {
                forget(self.shown(cvars), &key);
                cvars.unbind(&key);
            }
        }
    }
}

/// Gives an action a key, as its first one.
fn push(keys: &mut BTreeMap<String, Shown>, command: &str, key: &str) {
    let shown = keys.entry(command.to_ascii_lowercase()).or_default();
    shown[1] = std::mem::replace(&mut shown[0], key.to_string());
}

/// Takes a key away from every action (0x100347f0). The other key moves up.
fn forget(keys: &mut BTreeMap<String, Shown>, key: &str) {
    for shown in keys.values_mut() {
        if shown[1] == key {
            shown[1].clear();
        }
        if shown[0] == key {
            shown[0] = std::mem::take(&mut shown[1]);
        }
    }
}

/// The number the engine has for a key (`K_*` of keydefs.h).
fn key_number(name: &str) -> u32 {
    const NAMED: &[(&str, u32)] = &[
        ("tab", 9),
        ("enter", 13),
        ("escape", 27),
        ("space", 32),
        ("semicolon", 59),
        ("backspace", 127),
        ("uparrow", 128),
        ("downarrow", 129),
        ("leftarrow", 130),
        ("rightarrow", 131),
        ("alt", 132),
        ("ctrl", 133),
        ("shift", 134),
        ("ins", 147),
        ("del", 148),
        ("pgdn", 149),
        ("pgup", 150),
        ("home", 151),
        ("end", 152),
        ("kp_home", 160),
        ("kp_uparrow", 161),
        ("kp_pgup", 162),
        ("kp_leftarrow", 163),
        ("kp_5", 164),
        ("kp_rightarrow", 165),
        ("kp_end", 166),
        ("kp_downarrow", 167),
        ("kp_pgdn", 168),
        ("kp_enter", 169),
        ("kp_ins", 170),
        ("kp_del", 171),
        ("kp_slash", 172),
        ("kp_minus", 173),
        ("kp_plus", 174),
        ("capslock", 175),
        ("kp_mul", 176),
        ("win", 177),
        ("mwheeldown", 239),
        ("mwheelup", 240),
        ("pause", 255),
    ];
    let numbered = |prefix: &str, first: u32| {
        let number: u32 = name.strip_prefix(prefix)?.parse().ok()?;
        Some(first + number - 1)
    };
    let mut letters = name.chars();
    if let (Some(letter), None) = (letters.next(), letters.next()) {
        return letter as u32;
    }
    let named = NAMED.iter().find(|(known, _)| *known == name);
    named
        .map(|(_, number)| *number)
        .or_else(|| numbered("f", 135))
        .or_else(|| numbered("joy", 203))
        .or_else(|| numbered("aux", 207))
        .or_else(|| numbered("mouse", 241))
        .unwrap_or(u32::MAX)
}

/// What the page writes for a key. The names are those of SDL; the buttons of the mouse keep the
/// engine's.
fn key_label(name: &str) -> String {
    const NAMED: &[(&str, &str)] = &[
        ("tab", "Tab"),
        ("enter", "Return"),
        ("escape", "Escape"),
        ("space", "Space"),
        ("semicolon", ";"),
        ("backspace", "Backspace"),
        ("uparrow", "Up"),
        ("downarrow", "Down"),
        ("leftarrow", "Left"),
        ("rightarrow", "Right"),
        ("alt", "Left Alt"),
        ("ctrl", "Left Ctrl"),
        ("shift", "Left Shift"),
        ("ins", "Insert"),
        ("del", "Delete"),
        ("pgdn", "PageDown"),
        ("pgup", "PageUp"),
        ("home", "Home"),
        ("end", "End"),
        ("kp_home", "Keypad 7"),
        ("kp_uparrow", "Keypad 8"),
        ("kp_pgup", "Keypad 9"),
        ("kp_leftarrow", "Keypad 4"),
        ("kp_5", "Keypad 5"),
        ("kp_rightarrow", "Keypad 6"),
        ("kp_end", "Keypad 1"),
        ("kp_downarrow", "Keypad 2"),
        ("kp_pgdn", "Keypad 3"),
        ("kp_enter", "Keypad Enter"),
        ("kp_ins", "Keypad 0"),
        ("kp_del", "Keypad ."),
        ("kp_slash", "Keypad /"),
        ("kp_minus", "Keypad -"),
        ("kp_plus", "Keypad +"),
        ("kp_mul", "Keypad *"),
        ("capslock", "CapsLock"),
        ("win", "Left GUI"),
        ("mwheeldown", "Mouse Wheel Down"),
        ("mwheelup", "Mouse Wheel Up"),
        ("pause", "Pause"),
    ];
    let named = NAMED.iter().find(|(known, _)| *known == name);
    named.map_or_else(|| name.to_ascii_uppercase(), |(_, label)| (*label).into())
}

/// A line of the list.
enum Line<'a> {
    Header(String),
    /// An action with its number among the actions.
    Action(usize, String, &'a str),
}

/// The lines of `kb_act.lst`, or our own where the game has none.
fn lines<'a>(actions: &'a [KbActEntry], o: &OptionsRenderCtx<'_>) -> Vec<Line<'a>> {
    let mut count = 0;
    let mut number = || {
        count += 1;
        count - 1
    };
    if actions.is_empty() {
        let own = STANDARD_BIND_ACTIONS.iter();
        let own = own.map(|(label, command)| Line::Action(number(), label.to_string(), command));
        let header = Line::Header(localized(o.loc, "#GameUI_Action", "ACTION"));
        return std::iter::once(header).chain(own).collect();
    }
    let line = |entry: &'a KbActEntry| {
        let label = localized(o.loc, &entry.label, &entry.label);
        if entry.is_header {
            Line::Header(label)
        } else {
            Line::Action(number(), label, &entry.command)
        }
    };
    actions.iter().map(line).collect()
}

/// Where the lines stand, in pixels below the upper edge of the list (0x1007cf60).
struct Layout {
    header: f32,
    row: f32,
    tops: Vec<f32>,
    all: f32,
}

impl Layout {
    fn new(lines: &[Line<'_>], header: f32, row: f32) -> Self {
        let mut y = EDGE;
        let mut tops = Vec::with_capacity(lines.len());
        for (i, line) in lines.iter().enumerate() {
            let head = matches!(line, Line::Header(_));
            if head && i > 0 {
                y += SECTION_GAP;
            }
            tops.push(y);
            y += if head { header } else { row };
        }
        Self {
            header,
            row,
            tops,
            all: y + SECTION_GAP,
        }
    }

    /// The first pixel in sight after a move to a row (0x1007f0c0).
    fn scrolled_to(&self, line: usize, first: usize, tall: f32) -> usize {
        let y = self.tops[line];
        let now = first as f32;
        let to = if y < now {
            y
        } else if y > now + tall - self.header {
            y + self.header - tall
        } else {
            now
        };
        to.max(0.0) as usize
    }
}

/// The action that PAGE UP or PAGE DOWN goes to from `chosen` (0x1007d600). A header counts as a
/// row. None goes to the first action and the top of the list.
fn paged(lines: &[Line<'_>], chosen: usize, rows: usize, down: bool) -> Option<usize> {
    let at = |line: &Line<'_>| matches!(line, Line::Action(n, ..) if *n == chosen);
    let from = lines.iter().position(at)?;
    let mut to = chosen;
    let mut passed = 0;
    let way: Box<dyn Iterator<Item = &Line<'_>>> = if down {
        Box::new(lines[from + 1..].iter())
    } else {
        Box::new(lines[..from].iter().rev())
    };
    // A header is counted together with the action behind it.
    for line in way {
        passed += 1;
        if let Line::Action(n, ..) = line {
            to = *n;
            if passed >= rows {
                return Some(to);
            }
        }
    }
    down.then_some(to)
}

impl OptionsUi {
    pub(super) fn show_keyboard(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
        o: &OptionsRenderCtx<'_>,
    ) {
        let actions = std::mem::take(&mut self.kb_actions);
        let lines = lines(&actions, o);
        let command_of = |chosen: usize| {
            lines.iter().find_map(|line| match line {
                Line::Action(n, _, command) if *n == chosen => Some(*command),
                _ => None,
            })
        };
        let mut edit = self.show_keys(ui, rt, form, cvars, &lines, o);
        let command = command_of(self.keyboard.chosen);

        let (token, at) = ("#GameUI_UseDefaults", [12.0, 278.0, 105.0, 24.0]);
        if form.button(ui, rt, "Defaults", token, at, true) {
            self.default_keys(cvars, o);
        }
        let (token, at) = ("#GameUI_SetNewKey", [596.0, 278.0, 84.0, 24.0]);
        edit |= form.button(ui, rt, "ChangeKeyButton", token, at, command.is_some());
        if edit && let Some(command) = command {
            self.rebinding_cmd = Some(command.to_string());
            self.rebind_arm_frame = true;
            // The box that waits for the key stands in the list.
            if let Some(focus) = form.tc.focus {
                focus.borrow_mut().give(LIST);
            }
            form.tc.ctx.request_repaint();
        }
        let bound = command.is_some_and(|c| !self.keyboard.keys_of(cvars, c)[0].is_empty());
        let (token, at) = ("#GameUI_ClearKey", [694.0, 278.0, 84.0, 24.0]);
        if form.button(ui, rt, "ClearKeyButton", token, at, bound)
            && let Some(command) = command
        {
            self.keyboard.clear(cvars, command);
            self.rebinding_cmd = None;
        }
        let text = "ENTER or a double click waits for the new key of an action, ESC leaves it as it \
                    is. DEL takes its keys away. An action can have two keys: a new one moves the \
                    old one to the last column.";
        notes(ui, rt, form, &[([12.0, 312.0, 762.0, 34.0], text)]);
        drop(lines);
        self.kb_actions = actions;
    }

    /// `kb_def.lst`, key after key.
    fn default_keys(&mut self, cvars: &mut CVarRegistry, o: &OptionsRenderCtx<'_>) {
        cvars.unbind_all();
        self.keyboard.keys = None;
        self.rebinding_cmd = None;
        let file = |vfs: &cs_vfs::Vfs| vfs.read_string_lossy("gfx/shell/kb_def.lst").ok();
        let pairs = o.vfs.and_then(file).map(|text| parse_kb_def_list(&text));
        match pairs {
            Some(pairs) if !pairs.is_empty() => {
                for (key, command) in pairs {
                    self.keyboard.bind(cvars, &command, &key);
                }
            }
            _ => cs_cvar::defaults::register_default_binds(cvars),
        }
    }

    /// The list. Gives whether a row was clicked twice.
    fn show_keys(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        cvars: &mut CVarRegistry,
        lines: &[Line<'_>],
        o: &OptionsRenderCtx<'_>,
    ) -> bool {
        let tc = &form.tc;
        let list = form.rect(LIST, [12.0, 12.0, 766.0, 258.0]);
        let id = ui.make_persistent_id(LIST);
        let hit = ui.interact(list, id, Sense::CLICK);
        let has_focus = tc.focus.is_some_and(|focus| {
            let mut focus = focus.borrow_mut();
            focus.stop(LIST, false, true);
            focus.has(LIST)
        });

        let header = rt.tracker_font_tall(tc, "DefaultVerySmall") + 7.0;
        let layout = Layout::new(lines, header, tc.t(20.0));
        let border = TrackerBorder::ButtonDepressed;
        let mut range = ScrollRange {
            first: self.keyboard.first,
            page: list.height() as usize,
            all: layout.all as usize,
        };
        let bar_wide = tc.t(17.0);
        let scrolls = range.end() > 0;
        let wide = list.width() - 2.0 * EDGE - if scrolls { bar_wide } else { 0.0 };

        let waits = self.rebinding_cmd.clone();
        if has_focus && waits.is_none() {
            let chosen = self.keyboard.chosen;
            let rows = (list.height() / header) as usize;
            for (key, down) in [(Key::PageDown, true), (Key::PageUp, false)] {
                if !take_key(tc.ctx, key) {
                    continue;
                }
                let to = paged(lines, chosen, rows, down);
                self.keyboard.chosen = to.unwrap_or(0);
                let at = |l: &Line<'_>| matches!(l, Line::Action(n, ..) if Some(*n) == to);
                let line = lines.iter().position(at);
                range.first = line.map_or(0, |line| {
                    layout.scrolled_to(line, range.first, list.height())
                });
            }
            if take_key(tc.ctx, Key::Delete) {
                let command = lines.iter().find_map(|line| match line {
                    Line::Action(n, _, command) if *n == self.keyboard.chosen => Some(*command),
                    _ => None,
                });
                if let Some(command) = command {
                    self.keyboard.clear(cvars, command);
                }
            }
        }
        if hit.contains_pointer() {
            range.first = range.moved(-wheel_notches(tc.ctx) * WHEEL_STEP);
        }

        let p = ui.painter().clone();
        p.rect_filled(list, 0.0, tc.palette.window_bg);
        let inner = tracker_border_inside(rt, border, list);
        if scrolls {
            let bar = Rect::from_min_size(
                Pos2::new(inner.left() + list.width() - bar_wide - 2.0, inner.top()),
                Vec2::new(bar_wide, list.height() - 2.0),
            );
            range.first =
                draw_tracker_scroll_bar_by(ui, rt, tc, "keys_bar", bar, range, ARROW_STEP);
        }
        self.keyboard.first = range.first;

        let pointer = tc.ctx.input(|i| {
            let at = i.pointer.interact_pos();
            at.filter(|_| i.pointer.primary_pressed() && hit.contains_pointer())
        });
        let inside = p.with_clip_rect(inner.intersect(p.clip_rect()));
        let columns = COLUMNS.map(|w| tc.t(w));
        let start = Pos2::new(inner.left() + EDGE, inner.top() - range.first as f32);
        for (line, top) in lines.iter().zip(&layout.tops) {
            let min = Pos2::new(start.x, start.y + top);
            let tall = match line {
                Line::Header(_) => layout.header,
                Line::Action(..) => layout.row,
            };
            let row = Rect::from_min_size(min, Vec2::new(wide, tall));
            if !row.intersects(inner) {
                continue;
            }
            match line {
                Line::Header(name) => paint_header(&inside, rt, tc, row, columns, name, o),
                Line::Action(number, name, command) => {
                    let mut chosen = self.keyboard.chosen == *number;
                    if waits.is_none() && pointer.is_some_and(|at| row.contains(at)) {
                        self.keyboard.chosen = *number;
                        chosen = true;
                        if let Some(focus) = tc.focus {
                            focus.borrow_mut().give(LIST);
                        }
                    }
                    let waiting = waits.as_deref() == Some(*command);
                    if waiting {
                        inside.rect_filled(row, 0.0, tc.palette.control_bg);
                    } else if chosen {
                        let color = if has_focus {
                            tc.palette.selection_bg
                        } else {
                            tc.palette.border_dark
                        };
                        inside.rect_filled(row, 0.0, color);
                    }
                    let keys = self.keyboard.keys_of(cvars, command);
                    let texts = [name.clone(), key_label(&keys[0]), key_label(&keys[1])];
                    let mut x = row.left();
                    for (i, text) in texts.iter().enumerate() {
                        let left = x + if i == 0 { 6.0 } else { 0.0 };
                        let place = Rect::from_min_max(
                            Pos2::new(left, row.top()),
                            Pos2::new(x + columns[i] - 2.0, row.bottom()),
                        );
                        if !(waiting && i == 1) {
                            paint_text(&inside, rt, tc, place, text, "Default", Color32::WHITE);
                        }
                        x += columns[i];
                    }
                    if waiting {
                        // An empty box over the key, as high as a header.
                        let min = Pos2::new(inner.left() + columns[0], row.top());
                        let size = Vec2::new(columns[1], layout.header);
                        let place = Rect::from_min_size(min, size);
                        inside.rect_filled(place, 0.0, tc.palette.selection_bg);
                        paint_tracker_border(&inside, rt, tc, border, place, None);
                    }
                }
            }
        }
        paint_tracker_border(&p, rt, tc, border, list, None);
        waits.is_none() && hit.double_clicked()
    }
}

fn paint_text(
    p: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    place: Rect,
    text: &str,
    font: &str,
    color: Color32,
) {
    let align = TextAlignment::West;
    paint_tracker_label_rect(p, rt, tc, place, text, font, align, color, false, true);
}

/// A header of the list with the names of the columns and its line (0x1007bb50).
fn paint_header(
    p: &egui::Painter,
    rt: &mut VguiRuntime,
    tc: &TrackerCtx<'_>,
    row: Rect,
    columns: [f32; 3],
    name: &str,
    o: &OptionsRenderCtx<'_>,
) {
    let key = localized(o.loc, "#GameUI_KeyButton", "KEY/BUTTON");
    let other = localized(o.loc, "#GameUI_Alternate", "ALTERNATE");
    let color = tc.palette.bright_control_text;
    let mut x = row.left();
    for (text, wide) in [name, &key, &other].into_iter().zip(columns) {
        // The odd pixel is above the text.
        let at = Pos2::new(x, row.top() + 1.0);
        let place = Rect::from_min_size(at, Vec2::new(wide, row.height()));
        paint_text(p, rt, tc, place, text, "DefaultVerySmall", color);
        x += wide;
    }
    let line = Rect::from_min_max(
        Pos2::new(row.left() + 1.0, row.bottom() - 2.0),
        Pos2::new(row.right() - 2.0, row.bottom() - 1.0),
    );
    p.rect_filled(line, 0.0, tc.palette.border_dark);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry(binds: &[(&str, &str)]) -> CVarRegistry {
        let mut cvars = CVarRegistry::new_with_defaults();
        for key in cvars.binds().keys().cloned().collect::<Vec<_>>() {
            cvars.unbind(&key);
        }
        for (key, command) in binds {
            cvars.bind(key, command);
        }
        cvars
    }

    #[test]
    fn a_new_key_pushes_the_old_one_to_alternate_as_in_the_original() {
        // Photographed in the original: "Up | W", ENTER taken: "Return | Up", B: "B | Return".
        let mut cvars = registry(&[("w", "+forward"), ("uparrow", "+forward"), ("b", "buy")]);
        let mut page = KeyboardPage::default();
        let shown = |page: &mut KeyboardPage, cvars: &CVarRegistry, command: &str| {
            page.keys_of(cvars, command).map(|key| key_label(&key))
        };
        assert_eq!(shown(&mut page, &cvars, "+forward"), ["Up", "W"]);
        page.bind(&mut cvars, "+forward", "enter");
        assert_eq!(shown(&mut page, &cvars, "+forward"), ["Return", "Up"]);
        assert_eq!(cvars.bind_for_key("w"), Some("+forward"), "only hidden");
        page.bind(&mut cvars, "+forward", "b");
        assert_eq!(shown(&mut page, &cvars, "+forward"), ["B", "Return"]);
        assert_eq!(shown(&mut page, &cvars, "buy"), ["", ""]);
        // The key it already has changes nothing.
        page.bind(&mut cvars, "+forward", "b");
        assert_eq!(shown(&mut page, &cvars, "+forward"), ["B", "Return"]);
        // DEL takes both away.
        page.clear(&mut cvars, "+forward");
        assert_eq!(shown(&mut page, &cvars, "+forward"), ["", ""]);
        assert_eq!(cvars.bind_for_key("b"), None);
        assert_eq!(cvars.bind_for_key("enter"), None);
    }

    #[test]
    fn the_keys_stand_in_the_order_of_the_engines_numbers() {
        assert_eq!(key_number("w"), 119);
        assert_eq!(key_number("f5"), 139);
        assert_eq!(key_number("mouse2"), 242);
        assert_eq!(key_number("aux32"), 238);
        for name in cs_cvar::KEY_NAMES {
            assert_ne!(key_number(name), u32::MAX, "{name}");
        }
        let cvars = registry(&[("mwheeldown", "invnext"), ("]", "invnext")]);
        let keys = KeyboardPage::default().keys_of(&cvars, "INVNEXT");
        assert_eq!(keys.map(|k| key_label(&k)), ["Mouse Wheel Down", "]"]);
    }

    #[test]
    fn the_lines_stand_as_in_the_original() {
        let entry = |label: &str, is_header| KbActEntry {
            command: label.to_string(),
            label: label.to_string(),
            is_header,
        };
        let mut actions = vec![entry("move", true)];
        actions.extend((0..20).map(|i| entry(&format!("a{i}"), false)));
        actions.push(entry("talk", true));
        actions.extend((0..20).map(|i| entry(&format!("b{i}"), false)));
        let o = OptionsRenderCtx {
            vfs: None,
            loc: None,
            palette: crate::ui::vgui_theme::VguiPalette::from(
                cs_assets::scheme::VguiColors::default(),
            ),
            steam_icon: None,
        };
        let lines = lines(&actions, &o);
        let layout = Layout::new(&lines, 19.0, 22.0);
        assert_eq!(layout.tops[..3], [5.0, 24.0, 46.0]);
        assert_eq!(layout.tops[21], 24.0 + 20.0 * 22.0 + 8.0);
        assert_eq!(layout.all, 5.0 + 2.0 * (19.0 + 8.0) + 40.0 * 22.0);

        assert_eq!(paged(&lines, 0, 15, true), Some(15));
        // The header of the next section counts as a row.
        assert_eq!(paged(&lines, 15, 15, true), Some(29));
        assert_eq!(paged(&lines, 35, 15, true), Some(39));
        assert_eq!(paged(&lines, 39, 15, false), Some(24));
        assert_eq!(paged(&lines, 3, 15, false), None);
        assert_eq!(layout.scrolled_to(1, 100, 286.0), 24);
        assert_eq!(layout.scrolled_to(1, 0, 286.0), 0);
        assert_eq!(layout.scrolled_to(16, 0, 286.0), 354 + 19 - 286);
    }
}
