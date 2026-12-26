//! The menu a spectator opens with the duck key: the bottom bar with three drop-down boxes and two
//! arrow buttons (`CBottomBar` of client.dll with vgui2's `ComboBox`, `Menu` and `ScrollBar`).
//! Places are whole pixels, worked out in the order the original does it.

use cs_assets::vgui_font::{MarlettGlyph, SchemeFontSet};
use cs_assets::vgui_res::{TextAlignment, VguiControlSpec, VguiCoord};
use cs_assets::vgui_scripts::{CommandMenuAction, CommandMenuItem};
use cs_vfs::Vfs;
use egui::{Color32, Pos2, Rect, Vec2};

use crate::ui::vgui2::font_atlas::VguiTextDrawOpts;
use crate::ui::vgui2::runtime::{
    VguiRuntime, paint_button_border, paint_focus_dots, scheme_color_or,
};

/// `Menu/TextInset`, and the space before a check mark.
const INSET: f32 = 6.0;
/// The rows of a list before it gets a scroll bar.
const LINES: usize = 10;
/// A held scroll button moves the list again after this time, and then every `REPEAT` seconds.
const FIRST_REPEAT: f64 = 0.4;
const REPEAT: f64 = 0.05;

/// The five controls of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Control {
    #[default]
    Player,
    View,
    Settings,
    Prev,
    Next,
}

impl Control {
    /// The order of the tab key.
    const ALL: [Self; 5] = [
        Self::Player,
        Self::View,
        Self::Settings,
        Self::Prev,
        Self::Next,
    ];
    const BOXES: [Self; 3] = [Self::Player, Self::View, Self::Settings];

    fn beside(self, back: bool) -> Self {
        let step = if back { Self::ALL.len() - 1 } else { 1 };
        Self::ALL[(self as usize + step) % Self::ALL.len()]
    }

    fn is_box(self) -> bool {
        Self::BOXES.contains(&self)
    }

    /// The command of an arrow button.
    fn command(self) -> Option<String> {
        match self {
            Self::Prev => Some("follownext 0".into()),
            Self::Next => Some("follownext 1".into()),
            _ => None,
        }
    }
}

/// A line of a list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub text: String,
    /// The console command it runs.
    pub command: String,
    /// The check mark of a `TOGGLE` line.
    pub mark: Option<bool>,
    /// The lines of its sub menu.
    pub entries: Vec<Entry>,
}

impl Entry {
    /// The lines of `spectatormenu.txt` and `spectcammenu.txt`; `say` translates the labels.
    pub fn from_menu(items: &[CommandMenuItem], say: &dyn Fn(&str) -> String) -> Vec<Self> {
        let entry = |item: &CommandMenuItem| {
            let (command, entries) = match &item.action {
                CommandMenuAction::Command(command) => (command.clone(), Vec::new()),
                CommandMenuAction::Submenu(sub) => (String::new(), Self::from_menu(sub, say)),
            };
            Self {
                text: say(&item.label),
                command,
                mark: item.toggle_default.is_some().then_some(false),
                entries,
            }
        };
        items.iter().map(entry).collect()
    }

    fn starts_with(&self, letter: char) -> bool {
        let first = self.text.chars().next();
        first.is_some_and(|c| c.to_lowercase().eq(letter.to_lowercase()))
    }

    fn update_marks(entries: &mut [Self], marked: &dyn Fn(&str) -> bool) {
        for entry in entries {
            if let Some(mark) = &mut entry.mark {
                *mark = marked(&entry.command);
            }
            Self::update_marks(&mut entry.entries, marked);
        }
    }
}

/// The next line after `start` that begins with `letter`, else `start` itself.
fn find_letter(entries: &[Entry], start: usize, letter: char) -> usize {
    let count = entries.len();
    (1..count)
        .map(|step| (start + step) % count)
        .find(|&i| entries[i].starts_with(letter))
        .unwrap_or(start)
}

#[derive(Debug, Default)]
struct ComboBox {
    text: String,
    /// The colour of the watched player's team; none until the open menu is filled.
    color: Option<Color32>,
    /// The whole text is selected.
    selected: bool,
    entries: Vec<Entry>,
    /// The line picked last. A typed letter searches from there.
    picked: usize,
    /// The first line shown.
    top: usize,
}

impl ComboBox {
    fn scrolls(&self) -> bool {
        self.entries.len() > LINES
    }

    fn scroll_to(&mut self, top: isize) {
        let last = self.entries.len().saturating_sub(LINES);
        self.top = top.clamp(0, last as isize) as usize;
    }

    fn shows(&self, line: isize) -> bool {
        let top = self.top as isize;
        !self.scrolls() || (top..top + LINES as isize).contains(&line)
    }
}

/// The line a list stands at, and whether it is lit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Cursor {
    line: Option<usize>,
    lit: bool,
}

impl Cursor {
    fn at(line: usize) -> Self {
        Self {
            line: Some(line),
            lit: true,
        }
    }

    fn lights(self, line: usize) -> bool {
        self.lit && self.line == Some(line)
    }
}

/// The open list of a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OpenList {
    of: Control,
    cursor: Cursor,
    /// The sub menu of the line the cursor stands at.
    sub: Option<Cursor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Space,
    Tab { back: bool },
}

/// What lies under the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Control(Control),
    Line(usize),
    SubLine(usize),
    ScrollUp,
    ScrollDown,
    /// The slider above its handle, on it and below it.
    PageUp,
    Handle,
    PageDown,
    /// The frame of a list.
    List,
}

impl Spot {
    fn control(self) -> Option<Control> {
        match self {
            Self::Control(control) => Some(control),
            _ => None,
        }
    }
}

/// What the held mouse button does.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grip {
    Button(Control),
    /// A scroll button and the time of its next step.
    Scroll(isize, f64),
    /// The handle: where the mouse took it, and where its top was.
    Handle(f32, f32),
}

/// The open bottom bar.
#[derive(Debug, Default)]
pub struct SpectatorMenu {
    boxes: [ComboBox; 3],
    /// Who has the keys.
    focus: Control,
    /// Where the tab key goes on from: it moves in an open list too, whose box keeps the keys.
    tab: Control,
    /// The box that the mouse opened. The next tab key does not know of it yet and goes on from
    /// where the keys were; the one after that goes on from here.
    clicked: Option<Control>,
    list: Option<OpenList>,
    /// The space bar opened the list: the letter that comes with it still goes to the box.
    space: bool,
    held_key: Option<MenuKey>,
    grip: Option<Grip>,
    /// The control under the mouse. A held button lets no other one feel the mouse.
    over: Option<Control>,
    /// The arrow button that is lit: the mouse came over it, and no key went up since.
    armed: Option<Control>,
    /// The mouse has not moved since the menu opened.
    resting: bool,
    /// It is on a line of a list.
    on_line: bool,
    places: Places,
}

impl SpectatorMenu {
    /// The duck key: the control that had the keys last has them again.
    pub fn open(&mut self) {
        self.list = None;
        self.grip = None;
        self.held_key = None;
        self.over = None;
        self.armed = None;
        self.resting = true;
        self.take_focus(self.focus);
    }

    pub fn list_open(&self) -> bool {
        self.list.is_some()
    }

    /// The list closes, as when something else takes the keys.
    pub fn close_list(&mut self) {
        self.grip = None;
        self.held_key = None;
        if let Some(list) = self.list.take() {
            self.select(list.of, true);
        }
    }

    pub fn set_entries(&mut self, of: Control, entries: Vec<Entry>) {
        let list = &mut self.boxes[of as usize];
        list.entries = entries;
        list.scroll_to(list.top as isize);
        // The lines are made anew: none is lit, but the cursor stays.
        let count = list.entries.len();
        if let Some(open) = self.list.as_mut().filter(|l| l.of == of) {
            open.cursor.lit = false;
            open.cursor.line = open.cursor.line.filter(|&i| i < count);
            open.sub = None;
        }
    }

    /// A new text for a box; it takes the selection away.
    pub fn set_text(&mut self, of: Control, text: &str, color: Option<Color32>) {
        let combo = &mut self.boxes[of as usize];
        combo.text = text.to_string();
        combo.color = color;
        combo.selected = false;
    }

    pub fn set_color(&mut self, of: Control, color: Option<Color32>) {
        self.boxes[of as usize].color = color;
    }

    #[cfg(test)]
    pub fn text(&self, of: Control) -> &str {
        &self.combo(of).text
    }

    fn select(&mut self, of: Control, selected: bool) {
        if of.is_box() {
            self.boxes[of as usize].selected = selected;
        }
    }

    fn take_focus(&mut self, to: Control) {
        self.show_focus(to);
        self.tab = to;
        self.clicked = None;
    }

    fn show_focus(&mut self, to: Control) {
        for of in Control::BOXES {
            self.select(of, of == to);
        }
        self.focus = to;
    }

    /// The next control, or the one before, gets the keys.
    fn step_focus(&mut self, back: bool) {
        let clicked = self.clicked;
        self.take_focus(self.tab.beside(back));
        self.tab = clicked.unwrap_or(self.tab);
    }

    fn combo(&self, of: Control) -> &ComboBox {
        &self.boxes[of as usize]
    }

    /// Opens the list of a box, or closes it.
    fn toggle_list(&mut self, of: Control, marked: &dyn Fn(&str) -> bool) {
        if self.list.is_some_and(|l| l.of == of) {
            self.close_list();
            return;
        }
        self.close_list();
        // One without lines opens, too: its frame is a stroke above the box.
        let combo = &mut self.boxes[of as usize];
        combo.selected = false;
        Entry::update_marks(&mut combo.entries, marked);
        // The line with the text of the box.
        let same = combo.entries.iter().position(|e| e.text == combo.text);
        if let Some(line) = same.filter(|&i| !combo.shows(i as isize)) {
            combo.scroll_to(line as isize);
        }
        self.on_line = false;
        self.list = Some(OpenList {
            of,
            cursor: same.map_or(Cursor::default(), Cursor::at),
            sub: None,
        });
    }

    /// Line `line` of a box is picked, by the mouse, the enter key or a letter.
    fn pick(&mut self, of: Control, line: usize) -> Option<String> {
        let combo = &mut self.boxes[of as usize];
        let entry = combo.entries.get(line)?;
        combo.picked = line;
        if !entry.entries.is_empty() {
            if let Some(list) = &mut self.list {
                list.cursor = Cursor::at(line);
                list.sub = Some(Cursor::default());
            }
            return None;
        }
        // The players are the lines of a real combo box (`0x1008f2a0`): the box takes the text, and
        // only another text than before does something (`0x100b06d0`). The lines of the two other
        // boxes come from menu files and leave the text alone.
        let same = of == Control::Player && combo.text == entry.text;
        if of == Control::Player {
            combo.text.clone_from(&entry.text);
        }
        let command = entry.command.clone();
        self.finish(of);
        (!same).then_some(command)
    }

    fn pick_sub(&mut self, of: Control, line: usize, sub: usize) -> Option<String> {
        let entry = self.combo(of).entries.get(line)?.entries.get(sub)?;
        let command = entry.command.clone();
        self.finish(of);
        Some(command)
    }

    /// The list closes after a pick and its box has the keys again.
    fn finish(&mut self, of: Control) {
        self.list = None;
        self.grip = None;
        self.show_focus(of);
    }

    /// A key goes down. Returns the command to run. `marked` tells whether the switch behind a
    /// command is on.
    pub fn key(&mut self, key: MenuKey, marked: &dyn Fn(&str) -> bool) -> Option<String> {
        self.space = false;
        if self.list.is_some() {
            return self.list_key(key);
        }
        match key {
            MenuKey::Tab { back } => self.step_focus(back),
            // `Panel::OnKeyCodeTyped` (`0x10075700`), but a box goes on with the up key too, and
            // the other two move the cursor in its text.
            MenuKey::Down => self.step_focus(false),
            MenuKey::Up => self.step_focus(!self.tab.is_box()),
            MenuKey::Left | MenuKey::Right if self.tab.is_box() => {}
            MenuKey::Left | MenuKey::Right => self.step_focus(key == MenuKey::Left),
            MenuKey::Enter | MenuKey::Space if !self.focus.is_box() => self.held_key = Some(key),
            MenuKey::Enter => self.toggle_list(self.focus, marked),
            MenuKey::Space => {
                self.toggle_list(self.focus, marked);
                self.space = true;
            }
        }
        None
    }

    /// A key goes up, `None` for one that does nothing here. The arrow buttons work when it does,
    /// and the one that has the keys is not lit any more, whichever key it was (`0x10085740`).
    pub fn key_up(&mut self, key: Option<MenuKey>) -> Option<String> {
        if self.list.is_none() && self.armed == Some(self.focus) {
            self.armed = None;
        }
        if key.is_none() || self.held_key != key {
            return None;
        }
        self.held_key = None;
        self.focus.command()
    }

    /// The mouse is over `control` now. A button gets lit and dark again only when that changes.
    fn hover(&mut self, control: Option<Control>) {
        let control = match self.grip {
            Some(Grip::Button(held)) => control.filter(|&c| c == held),
            _ => control,
        };
        if self.over != control {
            self.over = control;
            self.armed = control;
        }
    }

    /// Whether an arrow button is painted lit. One that is held down is not (`0x10085a30`).
    fn lit(&self, of: Control) -> bool {
        let held = self.held_key.is_some() && self.focus == of;
        self.armed == Some(of) && !held && self.grip != Some(Grip::Button(of))
    }

    fn list_key(&mut self, key: MenuKey) -> Option<String> {
        let list = self.list.as_mut()?;
        let combo = &mut self.boxes[list.of as usize];
        match key {
            MenuKey::Tab { back } => self.tab = self.tab.beside(back),
            MenuKey::Up | MenuKey::Down => {
                let step = if key == MenuKey::Up { -1 } else { 1 };
                if let (Some(sub), Some(line)) = (&mut list.sub, list.cursor.line) {
                    let last = combo.entries[line].entries.len() as isize - 1;
                    let next = sub.line.map_or(-1, |i| i as isize) + step;
                    let next = if next > last {
                        0
                    } else if next < 0 {
                        last
                    } else {
                        next
                    };
                    *sub = Cursor::at(next as usize);
                } else {
                    let line = Self::step(combo, list.cursor.line, step);
                    list.cursor = Cursor::at(line);
                }
            }
            MenuKey::Left => list.sub = None,
            MenuKey::Right | MenuKey::Enter => {
                let (of, line) = (list.of, list.cursor.line?);
                if let Some(sub) = list.sub {
                    let sub = sub.line.filter(|_| key == MenuKey::Enter)?;
                    return self.pick_sub(of, line, sub);
                }
                if key == MenuKey::Enter || !combo.entries.get(line)?.entries.is_empty() {
                    return self.pick(of, line);
                }
            }
            MenuKey::Space => {}
        }
        None
    }

    /// The line above or below. A list with a scroll bar does not go round (`0x1009ec10`).
    fn step(combo: &mut ComboBox, line: Option<usize>, step: isize) -> usize {
        let last = combo.entries.len() as isize - 1;
        let bar = combo.scrolls();
        let next = line.map_or(-1, |i| i as isize) + step;
        let next = match (next, bar) {
            (n, true) if n > last => last,
            (n, false) if n > last => 0,
            (n, true) if n < 0 => combo.top as isize,
            (n, false) if n < 0 => last,
            (n, _) => n,
        };
        if !combo.shows(next) {
            combo.scroll_to(combo.top as isize + step);
        }
        if !combo.shows(next) {
            combo.scroll_to(next);
        }
        next.max(0) as usize
    }

    /// A letter is typed: in a list it only moves the cursor, in a box it picks the line at once.
    pub fn typed(&mut self, letter: char) -> Option<String> {
        let to_box = std::mem::take(&mut self.space) || self.list.is_none();
        if letter.is_control() {
            return None;
        }
        if to_box {
            let of = self.focus;
            if !of.is_box() || self.combo(of).entries.is_empty() {
                return None;
            }
            let combo = self.combo(of);
            let start = combo.picked.min(combo.entries.len() - 1);
            let line = find_letter(&combo.entries, start, letter);
            self.list = None;
            let command = self.pick(of, line);
            self.select(of, true);
            return command;
        }
        let list = self.list.as_mut()?;
        let combo = &mut self.boxes[list.of as usize];
        if let (Some(sub), Some(line)) = (&mut list.sub, list.cursor.line) {
            let entries = &combo.entries[line].entries;
            *sub = Cursor::at(find_letter(entries, sub.line.unwrap_or(0), letter));
            return None;
        }
        let start = list.cursor.line.unwrap_or(0);
        let line = find_letter(&combo.entries, start, letter);
        if !combo.shows(line as isize) {
            combo.scroll_to(line as isize);
        }
        list.cursor = Cursor::at(line);
        None
    }

    /// The mouse moved to `pos`: it lights the line under it and opens its sub menu.
    fn moved(&mut self, pos: Pos2) {
        let spot = self.spot(pos);
        self.hover(spot.and_then(Spot::control));
        let on_line = matches!(spot, Some(Spot::Line(_) | Spot::SubLine(_)));
        let left_line = std::mem::replace(&mut self.on_line, on_line);
        if let Some(Grip::Handle(from, top)) = self.grip {
            self.drag(top + pos.y - from);
            return;
        }
        let Some(list) = &mut self.list else {
            return;
        };
        let combo = &self.boxes[list.of as usize];
        match spot {
            Some(Spot::Line(line)) => {
                let has_sub = combo
                    .entries
                    .get(line)
                    .is_some_and(|e| !e.entries.is_empty());
                if list.cursor != Cursor::at(line) || list.sub.is_some() != has_sub {
                    list.cursor = Cursor::at(line);
                    list.sub = has_sub.then(Cursor::default);
                } else if let Some(sub) = &mut list.sub {
                    sub.lit = false;
                }
            }
            Some(Spot::SubLine(line)) => list.sub = Some(Cursor::at(line)),
            // The line goes out when the mouse leaves it, not when it was never there.
            _ if !left_line => {}
            _ => match &mut list.sub {
                // The line of an open sub menu stays lit.
                Some(sub) => sub.lit = false,
                None => list.cursor.lit = false,
            },
        }
    }

    /// The left mouse button goes down at `pos`.
    fn mouse_down(&mut self, pos: Pos2, now: f64, marked: &dyn Fn(&str) -> bool) {
        self.space = false;
        match self.spot(pos) {
            Some(Spot::Control(control)) if control.is_box() => {
                let open = self.list.is_some_and(|l| l.of == control);
                if !open {
                    self.close_list();
                    self.show_focus(control);
                    self.clicked = Some(control).filter(|&c| c != self.tab);
                }
                self.toggle_list(control, marked);
            }
            Some(Spot::Control(control)) => {
                self.close_list();
                self.take_focus(control);
                self.grip = Some(Grip::Button(control));
            }
            Some(Spot::ScrollUp) => self.scroll_button(-1, now),
            Some(Spot::ScrollDown) => self.scroll_button(1, now),
            Some(Spot::PageUp) => self.scroll(-(LINES as isize)),
            Some(Spot::PageDown) => self.scroll(LINES as isize),
            Some(Spot::Handle) => {
                let top = self.places.scroll.map_or(0.0, |s| s.handle.top());
                self.grip = Some(Grip::Handle(pos.y, top));
            }
            Some(Spot::Line(_) | Spot::SubLine(_) | Spot::List) => {}
            // Only the bar shuts a list, not the game's picture, and the keys go back.
            None if self.list.is_some() && pos.y >= self.places.bar.top => {
                self.close_list();
                self.take_focus(self.tab);
            }
            None => {}
        }
    }

    /// The left mouse button goes up at `pos`: a line works then, wherever the button went down.
    fn mouse_up(&mut self, pos: Pos2) -> Option<String> {
        let grip = self.grip.take();
        let spot = self.spot(pos);
        self.hover(spot.and_then(Spot::control));
        if let Some(Grip::Button(control)) = grip {
            return control
                .command()
                .filter(|_| spot == Some(Spot::Control(control)));
        }
        let list = self.list.filter(|_| grip.is_none())?;
        match (spot, list.cursor.line) {
            // A line with a sub menu has opened it already.
            (Some(Spot::Line(i)), _) if self.combo(list.of).entries[i].entries.is_empty() => {
                self.pick(list.of, i)
            }
            (Some(Spot::SubLine(i)), Some(line)) => self.pick_sub(list.of, line, i),
            _ => None,
        }
    }

    /// The mouse wheel, in notches away from the user.
    fn wheel(&mut self, pos: Option<Pos2>, notches: isize) {
        let over = pos.and_then(|p| self.spot(p));
        if over.is_some_and(|s| !matches!(s, Spot::Control(_) | Spot::SubLine(_))) {
            self.scroll(-notches);
        }
    }

    fn scroll(&mut self, lines: isize) {
        if let Some(list) = self.list {
            let combo = &mut self.boxes[list.of as usize];
            combo.scroll_to(combo.top as isize + lines);
        }
    }

    fn scroll_button(&mut self, step: isize, now: f64) {
        self.scroll(step);
        self.grip = Some(Grip::Scroll(step, now + FIRST_REPEAT));
    }

    /// The handle is pulled so that its top would be at `y` (`0x100a91f0`).
    fn drag(&mut self, y: f32) {
        let (Some(scroll), Some(list)) = (self.places.scroll, self.list) else {
            return;
        };
        let combo = &mut self.boxes[list.of as usize];
        let way = scroll.slider.height() - 1.0 - scroll.handle.height();
        let hidden = combo.entries.len().saturating_sub(LINES) as f32;
        if way > 0.0 {
            let part = ((y - scroll.slider.top()) / way).clamp(0.0, 1.0);
            combo.scroll_to((part * hidden + 0.5) as isize);
        }
    }

    /// A scroll button that is held moves the list on.
    fn tick(&mut self, pos: Option<Pos2>, now: f64) {
        let Some(Grip::Scroll(step, at)) = self.grip else {
            return;
        };
        let button = if step < 0 {
            Spot::ScrollUp
        } else {
            Spot::ScrollDown
        };
        if now >= at && pos.and_then(|p| self.spot(p)) == Some(button) {
            self.scroll(step);
            self.grip = Some(Grip::Scroll(step, now + REPEAT));
        }
    }

    fn spot(&self, pos: Pos2) -> Option<Spot> {
        // egui's rectangles hold their right and bottom edge too.
        let inside = |r: &Rect| {
            pos.x >= r.left() && pos.x < r.right() && pos.y >= r.top() && pos.y < r.bottom()
        };
        let p = &self.places;
        if let Some(list) = self.list {
            if list.sub.is_some()
                && let Some(sub) = p.sub.as_ref().filter(|s| inside(&s.frame))
            {
                return Some(sub.line_at(pos).map_or(Spot::List, Spot::SubLine));
            }
            if let Some(main) = p.list.as_ref().filter(|l| inside(&l.frame)) {
                if let Some(s) = p.scroll.as_ref().filter(|s| pos.x >= s.up.left()) {
                    return Some(if inside(&s.up) {
                        Spot::ScrollUp
                    } else if inside(&s.down) {
                        Spot::ScrollDown
                    } else if !inside(&s.slider) {
                        Spot::List
                    } else if pos.y < s.handle.top() {
                        Spot::PageUp
                    } else if pos.y >= s.handle.bottom() {
                        Spot::PageDown
                    } else {
                        Spot::Handle
                    });
                }
                let top = self.combo(list.of).top;
                return Some(
                    main.line_at(pos)
                        .map_or(Spot::List, |i| Spot::Line(top + i)),
                );
            }
        }
        let control = Control::ALL.into_iter();
        let mut hit = control.filter(|c| inside(&p.bar.of(*c)));
        hit.next().map(Spot::Control)
    }

    /// Works out where everything is for the state of now. `widest` measures the lines of a sub
    /// menu.
    fn place(&mut self, screen: Rect, widest: impl FnOnce(&[Entry]) -> f32) {
        let bar = self.places.bar;
        self.places = Places {
            bar,
            ..Places::default()
        };
        let Some(list) = self.list else {
            return;
        };
        let combo = &self.boxes[list.of as usize];
        let count = combo.entries.len();
        let main = ListPlace::above(bar.of(list.of), count, screen);
        if combo.scrolls() {
            let scroll = ScrollPlace::new(main.frame, count, combo.top, screen);
            self.places.scroll = Some(scroll);
        }
        if let (Some(_), Some(line)) = (list.sub, list.cursor.line)
            && let Some(row) = line.checked_sub(combo.top).filter(|&r| r < main.rows)
        {
            let entries = &combo.entries[line].entries;
            let (row, widest) = (main.row(row), widest(entries));
            self.places.sub = Some(ListPlace::beside(row, widest, entries.len(), screen));
        }
        self.places.list = Some(main);
    }

    /// Takes the keys and the mouse of this frame, if the menu has them, and paints the menu.
    /// `spec` finds a control of `BottomSpectator.res`. Returns the console commands to run.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        vfs: Option<&Vfs>,
        bar_painter: &egui::Painter,
        screen: Rect,
        has_keys: bool,
        marked: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let doc = runtime.doc("resource/UI/BottomSpectator.res");
        self.places.bar = BarPlaces::new(screen, |name| doc.and_then(|d| d.find(name)));
        let mut pen = Pen::new(ctx, runtime, vfs, screen);
        self.place(screen, |e| pen.widest(e));
        let mut commands = Vec::new();
        if has_keys {
            let (events, now) = ctx.input(|i| (i.events.clone(), i.time));
            let last = ctx.input(|i| i.pointer.latest_pos());
            for event in &events {
                self.resting &= !matches!(event, egui::Event::PointerMoved(_));
                let mouse = self.mouse(last, screen);
                let was_open = self.list_open();
                commands.extend(self.event(event, now, mouse, marked));
                self.place(screen, |e| pen.widest(e));
                if !was_open && let Some(pos) = mouse {
                    self.opened_under(pos);
                }
            }
            self.tick(self.mouse(last, screen), now);
            // Alt takes the keys from an open list.
            if ctx.input(|i| i.modifiers.alt) {
                self.close_list();
            }
            if self.grip.is_some() {
                ctx.request_repaint();
            }
        }
        self.place(screen, |e| pen.widest(e));
        self.paint(&mut pen, bar_painter);
        commands
    }

    fn event(
        &mut self,
        event: &egui::Event,
        now: f64,
        mouse: Option<Pos2>,
        marked: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        match event {
            egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } => {
                let key = match key {
                    egui::Key::ArrowUp => MenuKey::Up,
                    egui::Key::ArrowDown => MenuKey::Down,
                    egui::Key::ArrowLeft => MenuKey::Left,
                    egui::Key::ArrowRight => MenuKey::Right,
                    egui::Key::Enter => MenuKey::Enter,
                    egui::Key::Space => MenuKey::Space,
                    egui::Key::Tab => MenuKey::Tab {
                        back: modifiers.shift,
                    },
                    _ if *pressed => {
                        // The arrow button forgets the enter key or the space bar it is held with.
                        self.held_key = None;
                        return None;
                    }
                    _ => return self.key_up(None),
                };
                match (pressed, key) {
                    (false, _) => self.key_up(Some(key)),
                    // A held key opens and picks once.
                    (true, MenuKey::Enter | MenuKey::Space) if *repeat => None,
                    (true, _) => self.key(key, marked),
                }
            }
            egui::Event::Text(text) => {
                let mut run = None;
                for letter in text.chars() {
                    run = self.typed(letter).or(run);
                }
                run
            }
            egui::Event::PointerMoved(pos) => {
                self.moved(*pos);
                None
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                ..
            } => {
                if *pressed {
                    self.mouse_down(*pos, now, marked);
                    None
                } else {
                    self.mouse_up(*pos)
                }
            }
            egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => {
                self.wheel(mouse, delta.y.signum() as isize);
                None
            }
            _ => None,
        }
    }

    /// The game has held the mouse in the middle of the screen, where it stays until it is moved.
    fn mouse(&self, last: Option<Pos2>, screen: Rect) -> Option<Pos2> {
        if self.resting {
            Some(screen.center())
        } else {
            last
        }
    }

    /// A list that opens under the resting mouse lights the line there.
    fn opened_under(&mut self, pos: Pos2) {
        if matches!(self.spot(pos), Some(Spot::Line(_))) {
            self.moved(pos);
        }
    }

    fn paint(&self, pen: &mut Pen<'_>, bar: &egui::Painter) {
        for of in Control::BOXES {
            self.paint_box(pen, bar, of);
        }
        for (of, glyph) in [
            (Control::Prev, MarlettGlyph::ARROW_LEFT),
            (Control::Next, MarlettGlyph::ARROW_RIGHT),
        ] {
            let r = self.places.bar.of(of);
            let fill = if self.lit(of) {
                pen.selection
            } else {
                pen.button
            };
            bar.rect_filled(r, 0.0, fill);
            pen.button_glyph(bar, r, glyph);
            if self.focus == of {
                paint_focus_dots(bar, r);
            }
            paint_button_border(bar, r, pen.border);
        }
        let (Some(list), Some(main)) = (self.list, self.places.list) else {
            return;
        };
        let layer = egui::Id::unique("cs16_spectator_list");
        let front = pen
            .ctx
            .layer_painter(egui::LayerId::new(egui::Order::Foreground, layer));
        let combo = self.combo(list.of);
        let names = list.of == Control::Player;
        pen.list(&front, &main, &combo.entries, combo.top, list.cursor, names);
        if let Some(scroll) = self.places.scroll {
            pen.scroll_bar(&front, &main, &scroll);
        }
        if let (Some(sub), Some(place), Some(line)) = (list.sub, self.places.sub, list.cursor.line)
        {
            pen.list(&front, &place, &combo.entries[line].entries, 0, sub, false);
        }
    }

    fn paint_box(&self, pen: &mut Pen<'_>, painter: &egui::Painter, of: Control) {
        let combo = self.combo(of);
        let r = self.places.bar.of(of);
        painter.rect_filled(r, 0.0, pen.window);
        let line = Rect::from_min_max(Pos2::new(r.left() + 3.0, r.top()), r.max);
        // `0x1008f440`: the button with the arrow ends at the frame of the box.
        let end = r.max - Vec2::splat(1.0);
        let left = end.x - pen.prop(20.0);
        let button = Rect::from_min_max(
            Pos2::new(left, r.top() + pen.prop(2.0)),
            Pos2::new(left + pen.prop(16.0), end.y),
        );
        // `0x1008f3f0`: the text has the room the button leaves.
        let room = r.width() - button.width();
        let (font, text) = pen.fitted(&combo.text, room, of == Control::Player, box_text);
        // Every font starts at the height of the usual one.
        let tall = pen.tall();
        let top = line.top() + ((line.height() - tall) * 0.5).trunc();
        if combo.selected && !combo.text.is_empty() {
            let width = pen.measure(font, &text).x.ceil().min(line.width());
            let back = Rect::from_min_size(
                Pos2::new(line.left(), top),
                Vec2::new(width, (tall + 1.0).min(r.bottom() - top)),
            );
            painter.rect_filled(back, 0.0, pen.selection);
        }
        let color = combo.color.filter(|_| !combo.selected);
        let color = color.unwrap_or(pen.text);
        let line = Rect::from_min_max(Pos2::new(line.left(), top), line.max);
        let align = TextAlignment::NorthWest;
        pen.write(painter, font, line, &text, align, color, false);
        painter.rect_filled(button, 0.0, pen.window);
        // The empty text of the button stands before the picture.
        let x = ((button.width() - pen.prop(9.0)) * 0.5).trunc() + pen.prop(4.0);
        pen.arrow(painter, button, x, false);
        paint_button_border(painter, r, pen.border);
    }
}

/// `DefaultVerySmallFallBack`; the names in `SchemeFontSet` are in small letters.
const SMALL_FONT: &str = "defaultverysmallfallback";
const FONTS: [&str; 2] = ["Default", SMALL_FONT];

/// Shortens a text to so many pixels; the function gives the width of a letter.
type Cut = fn(&str, f32, &mut dyn FnMut(char) -> f32) -> String;

/// The text in the first font that has room for all of it, or shortened in the last one.
fn fit(
    fonts: &[&'static str],
    text: &str,
    room: f32,
    cut: Cut,
    mut width: impl FnMut(&str, &str) -> f32,
) -> (&'static str, String) {
    let mut fitted = (FONTS[0], text.to_string());
    for &font in fonts {
        let mut letter = |letter: char| width(font, letter.encode_utf8(&mut [0; 4]));
        fitted = (font, cut(text, room, &mut letter));
        if fitted.1 == text {
            break;
        }
    }
    fitted
}

/// The text of a box (`TextEntry::Paint`, `0x1008c5c0`): one that is longer than `room` ends with
/// dots, for which at least three letters go. The dots may run under the arrow.
fn box_text(text: &str, room: f32, wide: &mut dyn FnMut(char) -> f32) -> String {
    let letters: Vec<char> = text.chars().collect();
    let mut end = 3.0;
    let Some(over) = letters.iter().position(|&letter| {
        end += wide(letter);
        end > room
    }) else {
        return text.to_string();
    };
    let mut dots = 3.0 * wide('.');
    let mut kept = over + 1;
    while dots > 0.0 && kept > 0 {
        kept -= 1;
        dots -= wide(letters[kept]);
    }
    let kept = kept.min(letters.len().saturating_sub(3));
    letters[..kept].iter().chain(&['.'; 3]).collect()
}

/// The text of a line in a list (`TextImage`, `0x10090090`), which forgets to count the first
/// letter.
fn line_text(text: &str, room: f32, wide: &mut dyn FnMut(char) -> f32) -> String {
    if text.chars().skip(1).map(&mut *wide).sum::<f32>() <= room {
        return text.to_string();
    }
    let mut end = 3.0 * wide('.');
    let kept = text.chars().skip(1).take_while(|&letter| {
        end += wide(letter);
        end <= room
    });
    let kept = 1 + kept.count();
    text.chars().take(kept).chain(['.'; 3]).collect()
}

/// Where the five controls are.
#[derive(Debug, Clone, Copy, PartialEq)]
struct BarPlaces {
    top: f32,
    controls: [Rect; 5],
}

impl Default for BarPlaces {
    fn default() -> Self {
        Self {
            top: f32::INFINITY,
            controls: [Rect::NOTHING; 5],
        }
    }
}

impl BarPlaces {
    /// The panels of `BottomSpectator.res` in whole pixels.
    fn new<'a>(screen: Rect, spec: impl Fn(&str) -> Option<&'a VguiControlSpec>) -> Self {
        // Each number of the file is cut to whole pixels before it is used.
        let prop = |units: f32| (units * screen.height() / 480.0).trunc();
        let bar_top = screen.bottom() - prop(64.0);
        let place = |name: &str, x: VguiCoord, w: f32| {
            let stock = (x, 30.0, w, 22.0);
            let (x, y, w, h) = spec(name).map_or(stock, |s| {
                let plain = |c: VguiCoord, stock: f32| match c {
                    VguiCoord::Abs(v) => v,
                    _ => stock,
                };
                (
                    s.xpos,
                    plain(s.ypos, 30.0),
                    plain(s.wide, w),
                    plain(s.tall, 22.0),
                )
            });
            let left = match x {
                VguiCoord::Abs(v) | VguiCoord::FillOffset(v) => prop(v),
                VguiCoord::CenterOffset(v) => (screen.width() * 0.5).trunc() + prop(v),
                VguiCoord::RightOffset(v) => screen.width() - prop(v),
            };
            Rect::from_min_size(
                Pos2::new(screen.left() + left, bar_top + prop(y)),
                Vec2::new(prop(w), prop(h)),
            )
        };
        let controls = [
            place("playercombo", VguiCoord::CenterOffset(-150.0), 300.0),
            place("viewcombo", VguiCoord::RightOffset(140.0), 135.0),
            place("settingscombo", VguiCoord::Abs(5.0), 135.0),
            place("playerprev", VguiCoord::CenterOffset(-175.0), 20.0),
            place("playernext", VguiCoord::CenterOffset(155.0), 20.0),
        ];
        Self {
            top: bar_top,
            controls,
        }
    }

    fn of(&self, control: Control) -> Rect {
        self.controls[control as usize]
    }
}

/// A list on the screen (`Menu::PerformLayout`, `0x1009fb80`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ListPlace {
    frame: Rect,
    first: Rect,
    rows: usize,
}

impl ListPlace {
    fn new(min: Pos2, row_width: f32, rows: usize, right: f32, screen: Rect) -> Self {
        let prop = |units: f32| (units * screen.height() / 480.0).floor();
        let tall = prop(22.0);
        Self {
            frame: Rect::from_min_size(
                min,
                // Beside the lines a strip of 5 units is left free.
                Vec2::new(
                    row_width + 2.0 + right + prop(5.0),
                    rows as f32 * tall + 2.0,
                ),
            ),
            first: Rect::from_min_size(min + Vec2::splat(1.0), Vec2::new(row_width, tall)),
            rows,
        }
    }

    /// The list of a box opens upwards, one unit above it (`0x1008ea10`).
    fn above(combo: Rect, entries: usize, screen: Rect) -> Self {
        let prop = |units: f32| (units * screen.height() / 480.0).floor();
        let bar = if entries > LINES {
            ScrollPlace::width(screen)
        } else {
            0.0
        };
        let rows = entries.min(LINES);
        let tall = rows as f32 * prop(22.0) + 2.0;
        let min = Pos2::new(combo.left(), combo.top() - prop(1.0) - tall);
        Self::new(min, combo.width() - bar - 2.0, rows, bar, screen)
    }

    /// The sub menu of `row`: on its right side, or on the left one if there is no room.
    fn beside(row: Rect, widest: f32, rows: usize, screen: Rect) -> Self {
        let mut place = Self::new(
            Pos2::new(row.right() + 1.0, row.top() - 1.0),
            widest + 6.0,
            rows,
            0.0,
            screen,
        );
        if row.right() + place.frame.width() > screen.right() {
            let by = row.width() + place.frame.width() + 3.0;
            place.frame = place.frame.translate(Vec2::new(-by, 0.0));
            place.first = place.first.translate(Vec2::new(-by, 0.0));
        }
        place
    }

    fn row(&self, row: usize) -> Rect {
        let down = row as f32 * self.first.height();
        self.first.translate(Vec2::new(0.0, down))
    }

    fn line_at(&self, pos: Pos2) -> Option<usize> {
        let first = self.first;
        if pos.x < first.left() || pos.x >= first.right() || pos.y < first.top() {
            return None;
        }
        let row = ((pos.y - first.top()) / first.height()) as usize;
        (row < self.rows).then_some(row)
    }
}

/// The scroll bar of a long list (`0x100968a0`, `0x100a9100`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ScrollPlace {
    up: Rect,
    down: Rect,
    slider: Rect,
    handle: Rect,
}

impl ScrollPlace {
    /// 18 units, but of the width of the screen.
    fn width(screen: Rect) -> f32 {
        (screen.width() / 640.0 * 18.0).floor()
    }

    fn new(frame: Rect, count: usize, top: usize, screen: Rect) -> Self {
        let wide = Self::width(screen);
        let (x, y) = (frame.right() - wide, frame.top() + 2.0);
        let tall = frame.height() - 2.0;
        let button = |y: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(wide - 1.0, wide));
        let slider = Rect::from_min_size(
            Pos2::new(x, y + wide),
            Vec2::new(wide, tall - 2.0 * wide + 1.0),
        );
        let way = slider.height() - 1.0;
        let count = count as f32;
        let lines = LINES as f32;
        let size = (lines / count.max(1.0) * way).max(wide).min(way);
        let part = top as f32 / (count - lines).max(1.0);
        let from = (way - size) * part;
        let handle = Rect::from_min_max(
            Pos2::new(x, slider.top() + from.trunc()),
            Pos2::new(
                x + wide - 1.0,
                slider.top() + (from + size).trunc().min(way),
            ),
        );
        Self {
            up: button(y),
            down: button(y + tall - wide),
            slider,
            handle,
        }
    }
}

/// Everything on the screen, for the mouse and the painter.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Places {
    bar: BarPlaces,
    list: Option<ListPlace>,
    scroll: Option<ScrollPlace>,
    sub: Option<ListPlace>,
}

/// How far from the left edge of a line its text begins; in a list with check marks there is room
/// for one before each text. `Label::Paint` (`0x1007f4f0`) stretches the place of a mark with the
/// screen, although its glyph has the right size already, so the texts beside marks stand further
/// to the right than the others.
fn text_x(mark: f32, stretched: f32, entry: &Entry, list: &[Entry]) -> f32 {
    let marks = list.iter().any(|e| e.mark.is_some());
    match (marks, entry.mark.is_some()) {
        (false, _) => INSET,
        (true, false) => INSET + mark,
        (true, true) => INSET + stretched,
    }
}

/// Paints with the fonts and the colours of the client's scheme.
struct Pen<'a> {
    ctx: &'a egui::Context,
    runtime: &'a mut VguiRuntime,
    fonts: SchemeFontSet,
    vfs: Option<&'a Vfs>,
    screen: Rect,
    screen_h: u32,
    text: Color32,
    border: Color32,
    /// Behind the text of a box and its arrow.
    window: Color32,
    button: Color32,
    menu: Color32,
    selection: Color32,
    slider: Color32,
}

impl<'a> Pen<'a> {
    fn new(
        ctx: &'a egui::Context,
        runtime: &'a mut VguiRuntime,
        vfs: Option<&'a Vfs>,
        screen: Rect,
    ) -> Self {
        let color = |key: &str, stock: [u8; 4]| {
            let [r, g, b, a] = stock;
            let stock = Color32::from_rgba_unmultiplied(r, g, b, a);
            scheme_color_or(&runtime.client_scheme, key, stock)
        };
        Self {
            text: color("BaseText", [255, 176, 0, 255]),
            border: color("BorderDark", [188, 112, 0, 128]),
            window: color("WindowBG", [0, 0, 0, 200]),
            button: color("ButtonBG", [0, 0, 0, 64]),
            menu: color("Menu/BgColor", [0, 0, 0, 227]),
            selection: color("SelectionBG", [255, 176, 0, 100]),
            slider: color("ControlDarkBG", [0, 0, 0, 128]),
            screen_h: screen.height().round().max(480.0) as u32,
            fonts: runtime.client_scheme.fonts.clone(),
            ctx,
            runtime,
            vfs,
            screen,
        }
    }

    fn prop(&self, units: f32) -> f32 {
        (units * self.screen.height() / 480.0).floor()
    }

    fn measure(&mut self, font: &str, text: &str) -> Vec2 {
        self.runtime.font_atlas.measure_text(
            self.ctx,
            self.vfs,
            &self.fonts,
            "client",
            font,
            self.screen_h,
            text,
        )
    }

    fn width(&mut self, text: &str) -> f32 {
        self.measure("Default", text).x.ceil()
    }

    fn tall(&mut self) -> f32 {
        let (atlas, fonts) = (&mut self.runtime.font_atlas, &self.fonts);
        let tall = atlas.font_tall(self.vfs, fonts, "client", "Default", self.screen_h);
        tall.unwrap_or_default()
    }

    /// The width of the widest line of a sub menu.
    fn widest(&mut self, entries: &[Entry]) -> f32 {
        let mark = self.mark_width();
        let stretched = self.prop(mark);
        let width = |e: &Entry| {
            // `GetContentSize` (`0x1007ed30`) counts the space before a mark twice.
            let twice = if e.mark.is_some() { INSET } else { 0.0 };
            text_x(mark, stretched, e, entries) + twice + self.width(&e.text)
        };
        entries.iter().map(width).fold(0.0, f32::max)
    }

    fn mark_width(&mut self) -> f32 {
        self.measure("Marlett", "g").x.ceil()
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        painter: &egui::Painter,
        font: &str,
        rect: Rect,
        text: &str,
        align: TextAlignment,
        color: Color32,
        proportional_scale: bool,
    ) {
        self.runtime.font_atlas.paint_text(
            painter,
            self.ctx,
            self.vfs,
            &self.fonts,
            "client",
            font,
            self.screen_h,
            rect,
            text,
            color,
            VguiTextDrawOpts {
                align,
                process_hotkey: false,
                proportional_scale,
            },
        );
    }

    fn text(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        text: &str,
        align: TextAlignment,
        color: Color32,
    ) {
        self.write(painter, "Default", rect, text, align, color, false);
    }

    fn glyph(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        glyph: char,
        align: TextAlignment,
        color: Color32,
    ) {
        let mut buf = [0; 4];
        let text = glyph.encode_utf8(&mut buf);
        self.write(painter, "Marlett", rect, text, align, color, true);
    }

    /// The text as `cut` shortens it for `room` pixels, and its font. A player's name that is too
    /// long is tried in a smaller font first (`0x100af2e0`).
    fn fitted(&mut self, text: &str, room: f32, name: bool, cut: Cut) -> (&'static str, String) {
        let small = name && self.fonts.fonts.contains_key(SMALL_FONT);
        let fonts = if small { &FONTS[..] } else { &FONTS[..1] };
        fit(fonts, text, room, cut, |font, letter| {
            self.measure(font, letter).x.ceil()
        })
    }

    fn list(
        &mut self,
        painter: &egui::Painter,
        place: &ListPlace,
        entries: &[Entry],
        top: usize,
        cursor: Cursor,
        names: bool,
    ) {
        painter.rect_filled(place.frame, 0.0, self.menu);
        let mark = self.mark_width();
        let stretched = self.prop(mark);
        for (row, entry) in entries.iter().skip(top).take(place.rows).enumerate() {
            let r = place.row(row);
            let fill = if cursor.lights(top + row) {
                self.selection
            } else {
                self.menu
            };
            painter.rect_filled(r, 0.0, fill);
            let x = r.left() + text_x(mark, stretched, entry, entries);
            let line = Rect::from_min_max(Pos2::new(x.min(r.right()), r.top()), r.max);
            if let Some(on) = entry.mark {
                self.mark(painter, r, fill, on);
                self.text(painter, line, &entry.text, TextAlignment::West, self.text);
            } else {
                // `0x1007f820`: the space before the text is not room for it.
                let (font, text) = self.fitted(&entry.text, line.width(), names, line_text);
                let align = TextAlignment::West;
                self.write(painter, font, line, &text, align, self.text, false);
            }
            if !entry.entries.is_empty() {
                self.sub_arrow(painter, r);
            }
        }
        paint_button_border(painter, place.frame, self.border);
    }

    /// The arrow on a button stands a little to the right of the middle.
    fn button_glyph(&mut self, painter: &egui::Painter, button: Rect, glyph: char) {
        let size = self.measure("Marlett", "g");
        let middle = ((button.size() - size) * 0.5).floor();
        let min = button.min + middle + Vec2::new(self.prop(2.0), 0.0);
        let place = Rect::from_min_max(min, button.max);
        self.glyph(painter, place, glyph, TextAlignment::NorthWest, self.text);
    }

    /// Where a glyph of `size` in a line is painted, `x` pixels from the left edge of the line.
    fn glyph_place(&self, row: Rect, x: f32, size: Vec2) -> Rect {
        let down = ((row.height() - self.prop(size.y)) * 0.5).trunc();
        Rect::from_min_max(row.min + Vec2::new(x, down), row.max)
    }

    /// `MenuItemCheckImage` (`0x100a1b30`): a box in the colour of the line and the mark on it.
    fn mark(&mut self, painter: &egui::Painter, row: Rect, fill: Color32, on: bool) {
        let size = self.measure("Marlett", "g");
        let mut place = self.glyph_place(row, INSET, size);
        let align = TextAlignment::NorthWest;
        self.glyph(painter, place, 'g', align, fill);
        if on {
            place.min.y += 2.0;
            self.glyph(painter, place, MarlettGlyph::CHECK, align, self.text);
        }
    }

    /// The arrow of a line with a sub menu ends at the right edge, with its stretched width.
    fn sub_arrow(&mut self, painter: &egui::Painter, row: Rect) {
        let size = self.measure("Marlett", "4");
        let x = row.width() - self.prop(size.x.ceil());
        let place = self.glyph_place(row, x, size);
        let align = TextAlignment::NorthWest;
        self.glyph(painter, place, MarlettGlyph::ARROW_RIGHT, align, self.text);
    }

    fn scroll_bar(&mut self, painter: &egui::Painter, list: &ListPlace, scroll: &ScrollPlace) {
        // `Menu::Paint` draws the line between the lines and the bar.
        let line = Rect::from_min_max(
            Pos2::new(scroll.up.left() + 1.0, list.frame.top() + 1.0),
            Pos2::new(scroll.up.left() + 2.0, list.frame.bottom() - 1.0),
        );
        painter.rect_filled(line, 0.0, self.border);
        let slider = Rect::from_min_max(scroll.slider.min, scroll.slider.max - Vec2::splat(1.0));
        painter.rect_filled(slider, 0.0, self.slider);
        paint_button_border(painter, scroll.handle, self.border);
        for (button, up) in [(scroll.up, true), (scroll.down, false)] {
            let x = ((button.width() - 9.0) * 0.5).trunc() + 1.0;
            self.arrow(painter, button, x, up);
            paint_button_border(painter, button, self.border);
        }
    }

    /// `resource/icon_up` or `resource/icon_down` on a button, stretched with the screen.
    fn arrow(&mut self, painter: &egui::Painter, button: Rect, x: f32, up: bool) {
        let size = Vec2::new(self.prop(9.0), self.prop(6.0));
        let path = if up {
            "resource/icon_up"
        } else {
            "resource/icon_down"
        };
        let picture = self
            .runtime
            .ensure_scaled_texture(self.ctx, self.vfs, path, size);
        let Some(picture) = picture else {
            return;
        };
        // `Label::Paint` centres the picture in the line of the button's text.
        let line = self.tall();
        let half = |room: f32| (room * 0.5).trunc();
        let y = half(button.height() - line) + half(line - size.y);
        let min = button.min + Vec2::new(x, y);
        painter.image(
            picture.id(),
            Rect::from_min_size(min, size),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use cs_assets::vgui_res::VguiResDocument;
    use cs_assets::vgui_scripts::CommandMenuTree;

    use super::*;

    const HIGH: Vec2 = Vec2::new(1280.0, 800.0);
    const LOW: Vec2 = Vec2::new(640.0, 480.0);
    const OFF: &dyn Fn(&str) -> bool = &|_| false;

    /// First and last pixel: left, right, top, bottom.
    fn pixels(r: Rect) -> [i32; 4] {
        [r.left(), r.right() - 1.0, r.top(), r.bottom() - 1.0].map(|v| v as i32)
    }

    fn screen(size: Vec2) -> Rect {
        Rect::from_min_size(Pos2::ZERO, size)
    }

    fn entry(text: &str, command: &str) -> Entry {
        Entry {
            text: text.into(),
            command: command.into(),
            ..Entry::default()
        }
    }

    /// The Options list in the way of `spectatormenu.txt`.
    fn options() -> Vec<Entry> {
        let tree = CommandMenuTree::parse(
            r##"
"6" "#Close" "spec_menu 0"
"4" "#Settings"
{
	TOGGLE "true" "6" "#Chat" "hud_saytext"
	TOGGLE "true" "5" "#Status" "spec_drawstatus"
}
TOGGLE "false" "3" "#Picture" "spec_mode -1 -1"
"##,
        );
        Entry::from_menu(&tree.items, &|token| token.trim_start_matches('#').into())
    }

    fn player(i: usize) -> Entry {
        entry(&format!("P{i} (CT)"), &format!("follow \"P{i}\""))
    }

    /// The open menu with `players` lines in the first list.
    fn menu(players: usize, size: Vec2) -> SpectatorMenu {
        let mut m = SpectatorMenu::default();
        m.places.bar = BarPlaces::new(screen(size), |_| None);
        m.set_entries(Control::Player, (0..players).map(player).collect());
        m.set_entries(
            Control::View,
            vec![entry("Map", "spec_mode 5"), entry("Free", "spec_mode 3")],
        );
        m.set_entries(Control::Settings, options());
        m.set_text(Control::Player, "P1 (100)", Some(Color32::RED));
        m.set_text(Control::View, "Free", None);
        m.set_text(Control::Settings, "Options", None);
        m.open();
        m
    }

    fn press(m: &mut SpectatorMenu, keys: &[MenuKey]) -> Vec<String> {
        let mut commands = Vec::new();
        for key in keys {
            commands.extend(m.key(*key, OFF));
            commands.extend(m.key_up(Some(*key)));
        }
        commands
    }

    fn line(m: &SpectatorMenu) -> Option<usize> {
        m.list.and_then(|l| l.cursor.line)
    }

    fn lay(m: &mut SpectatorMenu, size: Vec2) {
        m.place(screen(size), |_| 80.0);
    }

    fn click(m: &mut SpectatorMenu, size: Vec2, pos: Pos2) -> Option<String> {
        m.moved(pos);
        lay(m, size);
        m.mouse_down(pos, 0.0, OFF);
        lay(m, size);
        let command = m.mouse_up(pos);
        lay(m, size);
        command
    }

    const DOWN: MenuKey = MenuKey::Down;
    const UP: MenuKey = MenuKey::Up;
    const ENTER: MenuKey = MenuKey::Enter;
    const TAB: MenuKey = MenuKey::Tab { back: false };

    /// Measured in captures of retail at both sizes.
    #[test]
    fn the_boxes_stand_where_the_original_has_them() {
        let at = |size, of| pixels(BarPlaces::new(screen(size), |_| None).of(of));
        assert_eq!(at(HIGH, Control::Settings), [8, 232, 744, 779]);
        assert_eq!(at(HIGH, Control::Player), [390, 889, 744, 779]);
        assert_eq!(at(HIGH, Control::View), [1047, 1271, 744, 779]);
        assert_eq!(at(HIGH, Control::Prev), [349, 381, 744, 779]);
        assert_eq!(at(HIGH, Control::Next), [898, 930, 744, 779]);
        assert_eq!(at(LOW, Control::Settings), [5, 139, 446, 467]);
        assert_eq!(at(LOW, Control::Player), [170, 469, 446, 467]);
        assert_eq!(at(LOW, Control::Next), [475, 494, 446, 467]);
    }

    /// The file moves the controls, not the program.
    #[test]
    fn the_boxes_follow_the_res_file() {
        let doc = VguiResDocument::parse(
            "resource/UI/BottomSpectator.res",
            r#""Resource/UI/BottomSpectator.res"
{
	"viewcombo"
	{
		"ControlName" "ComboBox"
		"fieldName" "viewcombo"
		"xpos" "r100"
		"ypos" "10"
		"wide" "50"
		"tall" "20"
	}
}"#,
        );
        let bar = BarPlaces::new(screen(LOW), |name| doc.find(name));
        assert_eq!(pixels(bar.of(Control::View)), [540, 589, 426, 445]);
        assert_eq!(pixels(bar.of(Control::Settings)), [5, 139, 446, 467]);
    }

    /// Measured in captures of retail with 15 players, at both sizes.
    #[test]
    fn a_long_list_has_ten_lines_and_a_scroll_bar() {
        for (size, frame, up, handle, down) in [
            (
                HIGH,
                [390, 897, 381, 742],
                [862, 896, 383, 418],
                [862, 896, 419, 610],
                [862, 896, 707, 742],
            ),
            (
                LOW,
                [170, 474, 223, 444],
                [457, 473, 225, 242],
                [457, 473, 243, 364],
                [457, 473, 427, 444],
            ),
        ] {
            let mut m = menu(15, size);
            press(&mut m, &[ENTER]);
            lay(&mut m, size);
            let (list, bar) = (m.places.list.unwrap(), m.places.scroll.unwrap());
            assert_eq!(list.rows, 10);
            assert_eq!(pixels(list.frame), frame);
            assert_eq!(pixels(bar.up), up);
            assert_eq!(pixels(bar.handle), handle);
            assert_eq!(pixels(bar.down), down);
        }
        let mut m = menu(10, HIGH);
        press(&mut m, &[ENTER]);
        lay(&mut m, HIGH);
        assert_eq!(m.places.scroll, None);
    }

    #[test]
    fn a_sub_menu_opens_beside_its_line_or_on_the_left_without_room() {
        let mut m = menu(4, HIGH);
        press(&mut m, &[TAB, TAB, ENTER, DOWN, DOWN, MenuKey::Right]);
        lay(&mut m, HIGH);
        let main = m.places.list.unwrap();
        let sub = m.places.sub.unwrap();
        let row = main.row(1);
        assert_eq!(sub.frame.min, Pos2::new(row.right() + 1.0, row.top() - 1.0));
        assert_eq!(sub.rows, 2);
        let row = Rect::from_min_size(Pos2::new(1048.0, 600.0), Vec2::new(223.0, 36.0));
        let left = ListPlace::beside(row, 80.0, 2, screen(HIGH));
        assert!(left.frame.right() <= row.left());
    }

    #[test]
    fn texts_leave_room_for_check_marks() {
        let list = options();
        let x = |i: usize, list: &[Entry]| text_x(18.0, 30.0, &list[i], list);
        assert_eq!((x(0, &list), x(2, &list)), (24.0, 36.0));
        assert_eq!(x(0, &[entry("Map", "")]), 6.0);
    }

    #[test]
    fn enter_opens_a_list_and_picks_a_player() {
        let mut m = menu(4, HIGH);
        assert_eq!(press(&mut m, &[ENTER]), [""; 0]);
        assert_eq!((m.list_open(), line(&m)), (true, None));
        assert_eq!(press(&mut m, &[DOWN, DOWN]), [""; 0]);
        assert_eq!(line(&m), Some(1));
        assert_eq!(press(&mut m, &[ENTER]), ["follow \"P1\""]);
        assert!(!m.list_open());
        assert_eq!(m.combo(Control::Player).text, "P1 (CT)");
        assert!(m.combo(Control::Player).selected);
    }

    #[test]
    fn a_list_opens_at_the_text_of_its_box() {
        let mut m = menu(4, HIGH);
        press(&mut m, &[TAB, ENTER]);
        assert_eq!(m.list.unwrap().cursor, Cursor::at(1));
        assert_eq!(press(&mut m, &[UP, ENTER]), ["spec_mode 5"]);
        // Its text only changes with the mode itself.
        assert_eq!(m.combo(Control::View).text, "Free");
        assert!(m.combo(Control::View).selected);
    }

    #[test]
    fn only_a_short_list_goes_round() {
        let mut m = menu(4, HIGH);
        press(&mut m, &[ENTER, UP]);
        assert_eq!(line(&m), Some(3));
        press(&mut m, &[DOWN]);
        assert_eq!(line(&m), Some(0));

        let mut m = menu(15, HIGH);
        press(&mut m, &[ENTER, UP]);
        assert_eq!(line(&m), Some(0));
        press(&mut m, &[DOWN; 9]);
        assert_eq!((line(&m), m.boxes[0].top), (Some(9), 0));
        press(&mut m, &[DOWN]);
        assert_eq!((line(&m), m.boxes[0].top), (Some(10), 1));
        press(&mut m, &[DOWN; 9]);
        assert_eq!((line(&m), m.boxes[0].top), (Some(14), 5));
    }

    #[test]
    fn tab_goes_round_the_controls_and_the_focus_stays_for_the_next_opening() {
        let mut m = menu(4, HIGH);
        let mut seen = Vec::new();
        for _ in 0..5 {
            seen.push(m.focus);
            press(&mut m, &[TAB]);
        }
        assert_eq!(seen, Control::ALL);
        assert_eq!(m.focus, Control::Player);
        press(&mut m, &[MenuKey::Tab { back: true }]);
        assert_eq!(m.focus, Control::Next);
        assert!(!m.combo(Control::Player).selected);
        m.open();
        assert_eq!(m.focus, Control::Next);
    }

    #[test]
    fn the_arrow_buttons_work_when_the_key_goes_up() {
        let mut m = menu(4, HIGH);
        press(&mut m, &[TAB, TAB, TAB]);
        assert_eq!(m.key(ENTER, OFF), None);
        assert_eq!(m.key_up(Some(MenuKey::Space)), None);
        assert_eq!(m.key_up(Some(ENTER)).as_deref(), Some("follownext 0"));
        assert_eq!(m.key_up(Some(ENTER)), None);
        assert_eq!(press(&mut m, &[TAB, MenuKey::Space]), ["follownext 1"]);
    }

    #[test]
    fn check_marks_are_read_when_a_list_opens() {
        let mut m = menu(4, HIGH);
        press(&mut m, &[TAB, TAB]);
        m.key(ENTER, &|command| command == "spec_drawstatus");
        let list = &m.combo(Control::Settings).entries;
        let marks = |list: &[Entry]| list.iter().map(|e| e.mark).collect::<Vec<_>>();
        assert_eq!(marks(list), [None, None, Some(false)]);
        assert_eq!(marks(&list[1].entries), [Some(false), Some(true)]);
        press(&mut m, &[ENTER]);
        m.close_list();
        m.key(ENTER, &|command| command.starts_with("spec_mode"));
        assert_eq!(m.combo(Control::Settings).entries[2].mark, Some(true));
    }

    #[test]
    fn a_sub_menu_opens_with_right_or_enter_and_runs_its_line() {
        let mut m = menu(4, HIGH);
        press(&mut m, &[TAB, TAB, ENTER, DOWN]);
        // The first line has none.
        press(&mut m, &[MenuKey::Right]);
        assert_eq!(m.list.unwrap().sub, None);
        for open in [MenuKey::Right, ENTER] {
            press(&mut m, &[DOWN, open]);
            assert_eq!(m.list.unwrap().sub, Some(Cursor::default()));
            press(&mut m, &[MenuKey::Left, UP]);
            assert_eq!(m.list.unwrap().sub, None);
        }
        press(&mut m, &[DOWN, MenuKey::Right, UP]);
        assert_eq!(m.list.unwrap().sub, Some(Cursor::at(1)));
        assert_eq!(press(&mut m, &[ENTER]), ["spec_drawstatus"]);
        assert!(!m.list_open());
        assert_eq!(m.combo(Control::Settings).text, "Options");
    }

    #[test]
    fn a_letter_picks_in_a_box_and_only_moves_in_a_list() {
        let names = ["Ann", "Bob", "Ben"];
        let mut m = menu(0, HIGH);
        let lines = names.map(|n| entry(n, &format!("follow \"{n}\"")));
        m.set_entries(Control::Player, lines.to_vec());
        assert_eq!(m.typed('b').as_deref(), Some("follow \"Bob\""));
        assert_eq!(m.typed('B').as_deref(), Some("follow \"Ben\""));
        // No other line begins with it: the same one again, which sends nothing.
        assert_eq!(m.typed('x'), None);
        assert!(m.combo(Control::Player).selected);
        press(&mut m, &[ENTER, DOWN]);
        assert_eq!(m.typed('b'), None);
        assert!(m.list_open());
        // The space bar opens the list, but its letter goes to the box and shuts it again.
        m.close_list();
        m.key(MenuKey::Space, OFF);
        assert!(m.list_open());
        m.set_text(Control::Player, "Ben (100)", None);
        assert_eq!(m.typed(' ').as_deref(), Some("follow \"Ben\""));
        assert!(!m.list_open());
        // Cyrillic letters too, in either case.
        m.set_entries(
            Control::Player,
            vec![entry("Анна", "a"), entry("Борис", "b")],
        );
        assert_eq!(m.typed('б').as_deref(), Some("b"));
        // An arrow button takes no letters.
        press(&mut m, &[TAB, TAB, TAB]);
        assert_eq!(m.typed('b'), None);
    }

    #[test]
    fn the_mouse_opens_lights_and_picks() {
        let mut m = menu(4, HIGH);
        let of_box = m.places.bar.of(Control::Player).center();
        assert_eq!(click(&mut m, HIGH, of_box), None);
        assert!(m.list_open());
        let row = m.places.list.unwrap().row(2).center();
        m.moved(row);
        assert_eq!(m.list.unwrap().cursor, Cursor::at(2));
        m.moved(Pos2::new(600.0, 100.0));
        assert_eq!(line(&m), Some(2));
        assert!(!m.list.unwrap().cursor.lit);
        assert_eq!(click(&mut m, HIGH, row).as_deref(), Some("follow \"P2\""));
        assert!(!m.list_open());
        // The box again shuts its list, and so does a click on the bar beside it, but none into the
        // picture of the game.
        let bar = m.places.bar.top + 5.0;
        for (y, shuts) in [(of_box.y, true), (bar, true), (bar - 10.0, false)] {
            click(&mut m, HIGH, of_box);
            assert!(m.list_open());
            let beside = Pos2::new(if y == of_box.y { of_box.x } else { 180.0 }, y);
            assert_eq!(click(&mut m, HIGH, beside), None);
            assert_eq!(m.list_open(), !shuts, "{beside}");
        }
        m.close_list();
        // Another box takes over.
        click(&mut m, HIGH, of_box);
        let view = m.places.bar.of(Control::View).center();
        click(&mut m, HIGH, view);
        assert_eq!(m.list.unwrap().of, Control::View);
    }

    /// Measured in retail, control by control.
    #[test]
    fn the_arrow_keys_go_round_like_tab_but_a_box_has_no_way_back() {
        use Control::*;
        let mut m = menu(4, HIGH);
        let (left, right) = (MenuKey::Left, MenuKey::Right);
        for (key, to) in [
            (DOWN, View),
            (DOWN, Settings),
            (DOWN, Prev),
            (DOWN, Next),
            (DOWN, Player),
            (UP, View),
            (UP, Settings),
            (UP, Prev),
            (right, Next),
            (right, Player),
            (right, Player),
            (left, Player),
            (UP, View),
            (UP, Settings),
            (UP, Prev),
            (UP, Settings),
            (UP, Prev),
            (right, Next),
            (left, Prev),
        ] {
            press(&mut m, &[key]);
            assert_eq!(m.focus, to, "{key:?}");
        }
    }

    /// Measured in retail: after a click on a box the first tab goes on from the old place, and
    /// the second from the box.
    #[test]
    fn a_clicked_box_has_the_keys_one_tab_later() {
        use Control::*;
        let mut m = menu(4, HIGH);
        let bar = Pos2::new(300.0, m.places.bar.top + 5.0);
        let twice = |m: &mut SpectatorMenu, of: Control| {
            let at = m.places.bar.of(of).center();
            click(m, HIGH, at);
            click(m, HIGH, at);
            assert_eq!((m.focus, m.list_open()), (of, false));
        };
        let tabs = |m: &mut SpectatorMenu, want: &[Control]| {
            for &to in want {
                press(m, &[TAB]);
                assert_eq!(m.focus, to);
                assert!(!to.is_box() || m.combo(to).selected);
            }
        };
        twice(&mut m, Settings);
        tabs(&mut m, &[View, Prev, Next]);
        twice(&mut m, View);
        tabs(&mut m, &[Player, Settings, Prev]);
        // An arrow button has them at once.
        let next = m.places.bar.of(Next).center();
        click(&mut m, HIGH, next);
        tabs(&mut m, &[Player]);
        // The bar changes nothing without an open list, and gives the keys back with one.
        twice(&mut m, Settings);
        click(&mut m, HIGH, bar);
        assert_eq!(m.focus, Settings);
        tabs(&mut m, &[View, Prev]);
        let settings = m.places.bar.of(Settings).center();
        click(&mut m, HIGH, settings);
        click(&mut m, HIGH, bar);
        assert_eq!((m.focus, m.list_open()), (Prev, false));
        assert!(!m.combo(Settings).selected);
        tabs(&mut m, &[Next]);
    }

    /// Measured in captures of retail.
    #[test]
    fn a_line_stays_lit_until_the_mouse_leaves_it() {
        let mut m = menu(4, HIGH);
        m.set_text(Control::Settings, "Settings", None);
        let at = m.places.bar.of(Control::Settings).center();
        click(&mut m, HIGH, at);
        let lit = |m: &SpectatorMenu| m.list.unwrap().cursor;
        assert_eq!(lit(&m), Cursor::at(1));
        // Past the list, from the box to the bar at the top.
        click(&mut m, HIGH, Pos2::new(640.0, 33.0));
        assert_eq!(lit(&m), Cursor::at(1));
        let line = m.places.list.unwrap().row(0).center();
        m.moved(line);
        assert_eq!(lit(&m), Cursor::at(0));
        m.moved(Pos2::new(640.0, 33.0));
        assert!(m.list_open() && !lit(&m).lit);
    }

    /// Nobody plays yet. Measured in a capture of retail; `0x1008e880` opens it without a look at
    /// the number of lines.
    #[test]
    fn a_list_without_lines_is_a_stroke_above_the_box() {
        let mut m = menu(0, HIGH);
        let of = m.places.bar.of(Control::Player).center();
        click(&mut m, HIGH, of);
        assert!(m.list_open());
        assert_eq!(pixels(m.places.list.unwrap().frame), [390, 897, 741, 742]);
        // Nothing to light, to pick or to find.
        assert!(press(&mut m, &[DOWN, UP, MenuKey::Right]).is_empty());
        assert_eq!(m.typed('p'), None);
        assert_eq!(click(&mut m, HIGH, Pos2::new(500.0, 741.5)), None);
        assert!(press(&mut m, &[ENTER]).is_empty());
        m.set_entries(Control::Player, vec![player(0)]);
        lay(&mut m, HIGH);
        assert_eq!(m.places.list.unwrap().rows, 1);
        press(&mut m, &[DOWN]);
        assert_eq!(line(&m), Some(0));
        click(&mut m, HIGH, of);
        assert!(!m.list_open());
    }

    #[test]
    fn an_arrow_button_needs_the_mouse_on_it_until_the_end() {
        let mut m = menu(4, HIGH);
        let next = m.places.bar.of(Control::Next).center();
        assert_eq!(click(&mut m, HIGH, next).as_deref(), Some("follownext 1"));
        m.mouse_down(next, 0.0, OFF);
        assert_eq!(m.mouse_up(Pos2::new(600.0, 100.0)), None);
        assert_eq!(m.focus, Control::Next);
    }

    /// Seen in retail with a real mouse: held, let go, a key, a small move, away and back.
    #[test]
    fn an_arrow_button_is_lit_until_it_is_held_or_a_key_goes_up() {
        let mut m = menu(4, HIGH);
        let prev = m.places.bar.of(Control::Prev).center();
        let next = m.places.bar.of(Control::Next).center();
        let away = Pos2::new(600.0, 100.0);
        m.moved(prev);
        assert!(m.lit(Control::Prev));
        m.mouse_down(prev, 0.0, OFF);
        assert!(!m.lit(Control::Prev));
        // While it is held no other button feels the mouse.
        m.moved(next);
        assert!(!m.lit(Control::Next));
        m.moved(prev);
        m.mouse_up(prev);
        assert!(m.lit(Control::Prev));
        m.key_up(None);
        assert!(!m.lit(Control::Prev));
        m.moved(prev + Vec2::splat(1.0));
        assert!(!m.lit(Control::Prev));
        m.moved(away);
        m.moved(prev);
        assert!(m.lit(Control::Prev));
        // The keys go to the button that was clicked last, not to the one under the mouse.
        m.moved(next);
        m.key_up(None);
        assert!(m.lit(Control::Next));
        // Let go over another button: that one is lit then.
        m.moved(prev);
        m.mouse_down(prev, 0.0, OFF);
        assert_eq!(m.mouse_up(next), None);
        assert!(m.lit(Control::Next) && !m.lit(Control::Prev));
    }

    #[test]
    fn another_key_ends_what_the_space_bar_began() {
        let mut m = menu(4, HIGH);
        press(&mut m, &[TAB]);
        m.focus = Control::Next;
        m.key(MenuKey::Space, OFF);
        assert!(!m.lit(Control::Next));
        let other = egui::Event::Key {
            key: egui::Key::W,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        m.event(&other, 0.0, None, OFF);
        assert_eq!(m.key_up(Some(MenuKey::Space)), None);
    }

    #[test]
    fn the_mouse_opens_a_sub_menu_by_standing_on_its_line() {
        let mut m = menu(4, HIGH);
        let settings = m.places.bar.of(Control::Settings).center();
        click(&mut m, HIGH, settings);
        let row = m.places.list.unwrap().row(1).center();
        m.moved(row);
        lay(&mut m, HIGH);
        let sub = m.places.sub.unwrap().row(0).center();
        m.moved(sub);
        assert_eq!(m.list.unwrap().sub, Some(Cursor::at(0)));
        assert_eq!(m.list.unwrap().cursor, Cursor::at(1));
        assert_eq!(click(&mut m, HIGH, sub).as_deref(), Some("hud_saytext"));
        // A line without one shuts it.
        click(&mut m, HIGH, settings);
        m.moved(row);
        lay(&mut m, HIGH);
        m.moved(m.places.list.unwrap().row(0).center());
        assert_eq!(m.list.unwrap().sub, None);
    }

    #[test]
    fn the_scroll_bar_wheel_and_buttons_move_a_long_list() {
        let mut m = menu(25, HIGH);
        press(&mut m, &[ENTER]);
        lay(&mut m, HIGH);
        let (list, bar) = (m.places.list.unwrap(), m.places.scroll.unwrap());
        m.wheel(Some(list.row(3).center()), -1);
        assert_eq!(m.boxes[0].top, 1);
        m.wheel(Some(list.row(3).center()), 3);
        assert_eq!(m.boxes[0].top, 0);
        m.wheel(Some(Pos2::new(600.0, 100.0)), -1);
        assert_eq!(m.boxes[0].top, 0);

        // Held: again after 0.4 s, then every 0.05 s.
        let down = bar.down.center();
        m.mouse_down(down, 10.0, OFF);
        let mut tops = Vec::new();
        for now in [10.3, 10.41, 10.43, 10.47] {
            m.tick(Some(down), now);
            tops.push(m.boxes[0].top);
        }
        assert_eq!(tops, [1, 2, 2, 3]);
        m.mouse_up(down);
        m.tick(Some(down), 20.0);
        assert_eq!(m.boxes[0].top, 3);
        assert!(m.list_open());

        // The slider beside its handle: a page.
        lay(&mut m, HIGH);
        let below = Pos2::new(down.x, bar.slider.bottom() - 3.0);
        m.mouse_down(below, 0.0, OFF);
        m.mouse_up(below);
        assert_eq!(m.boxes[0].top, 13);

        // The handle, pulled to the top and past the end.
        lay(&mut m, HIGH);
        let handle = m.places.scroll.unwrap().handle.center();
        m.mouse_down(handle, 0.0, OFF);
        for (y, top) in [(0.0, 0), (2000.0, 15)] {
            m.moved(Pos2::new(handle.x, y));
            assert_eq!(m.boxes[0].top, top);
        }
        m.mouse_up(handle);
        assert_eq!(m.grip, None);
    }

    #[test]
    fn a_list_that_opens_under_the_mouse_lights_that_line() {
        let mut m = menu(15, HIGH);
        let screen = screen(HIGH);
        let elsewhere = Some(Pos2::new(3.0, 3.0));
        assert_eq!(m.mouse(elsewhere, screen), Some(Pos2::new(640.0, 400.0)));
        press(&mut m, &[ENTER]);
        lay(&mut m, HIGH);
        m.opened_under(Pos2::new(640.0, 400.0));
        assert_eq!(m.list.unwrap().cursor, Cursor::at(0));
        m.resting = false;
        assert_eq!(m.mouse(elsewhere, screen), elsewhere);
        let mut m = menu(4, HIGH);
        press(&mut m, &[ENTER]);
        lay(&mut m, HIGH);
        m.opened_under(Pos2::new(640.0, 400.0));
        assert_eq!(line(&m), None);
    }

    #[test]
    fn a_text_that_is_too_long_for_its_box_ends_with_dots() {
        let wide = &mut |letter| if letter == '.' { 5.0 } else { 10.0 };
        // Three pixels stand before the text.
        assert_eq!(box_text("abcdefgh", 83.0, wide), "abcdefgh");
        assert_eq!(box_text("abcdefgh", 82.0, wide), "abcde...");
        assert_eq!(box_text("abcdefgh", 60.0, wide), "abcd...");
        assert_eq!(box_text("ab", 12.0, wide), "...");
        assert_eq!(box_text("", 0.0, wide), "");
        // A list does not count the first letter.
        assert_eq!(line_text("abcdefgh", 70.0, wide), "abcdefgh");
        assert_eq!(line_text("abcdefgh", 69.0, wide), "abcdef...");
        assert_eq!(line_text("abcdefgh", 0.0, wide), "a...");
        assert_eq!(line_text("", 0.0, wide), "");
    }

    #[test]
    fn a_long_name_gets_the_small_font_before_it_is_cut() {
        let fitted = |fonts: &[&'static str], room| {
            fit(fonts, "abcdefgh", room, box_text, |font, _| {
                if font == SMALL_FONT { 5.0 } else { 10.0 }
            })
        };
        let whole = "abcdefgh".to_string();
        assert_eq!(fitted(&FONTS, 83.0), ("Default", whole.clone()));
        assert_eq!(fitted(&FONTS, 82.0), (SMALL_FONT, whole));
        assert_eq!(fitted(&FONTS, 42.0), (SMALL_FONT, "abcde...".into()));
        assert_eq!(fitted(&FONTS[..1], 82.0), ("Default", "abcde...".into()));
    }

    #[test]
    fn a_new_player_list_keeps_the_open_one_and_its_place() {
        let mut m = menu(15, HIGH);
        press(&mut m, &[ENTER]);
        press(&mut m, &[DOWN; 12]);
        assert_eq!((line(&m), m.boxes[0].top), (Some(11), 2));
        m.set_entries(Control::Player, (0..15).map(player).collect());
        assert_eq!((line(&m), m.list.unwrap().cursor.lit), (Some(11), false));
        press(&mut m, &[DOWN]);
        assert_eq!(m.list.unwrap().cursor, Cursor::at(12));
        // Shorter than the place of the cursor.
        m.set_entries(Control::Player, (0..3).map(player).collect());
        assert_eq!((line(&m), m.boxes[0].top), (None, 0));
        assert_eq!(press(&mut m, &[ENTER]), [""; 0]);
        assert!(m.list_open());
    }

    #[test]
    fn a_new_text_ends_the_selection_of_a_box() {
        let mut m = menu(4, HIGH);
        assert!(m.combo(Control::Player).selected);
        m.set_text(Control::Player, "P3 (55)", Some(Color32::BLUE));
        let combo = m.combo(Control::Player);
        assert_eq!((combo.text.as_str(), combo.selected), ("P3 (55)", false));
        assert_eq!(combo.color, Some(Color32::BLUE));
    }
}
