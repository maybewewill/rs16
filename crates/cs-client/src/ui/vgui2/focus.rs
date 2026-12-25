//! Which control of a window of the menu has the keyboard.
//!
//! The original keeps a `FocusNavGroup` (GameUI.dll 0x100804b0 and 0x100807b0) for every page and
//! one for the window around it; a `PropertySheet` (0x10086d00 and 0x10086d70) stands between the
//! two with its tabs. TAB walks through the places in the order of the layout file, the arrows do
//! the same, and only a tab turns the page with LEFT and RIGHT. egui's own focus is kept for the
//! text boxes alone.

use egui::{Event, Key, Modifiers};

/// What ENTER does on a control that has the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// It presses the button with the black frame.
    Plain,
    /// It presses the control. A `ToggleButton` never takes the black frame from another button,
    /// even if its file calls it the default (`CanBeDefaultButton`, 0x10048960).
    Toggle,
    /// It presses the control, which has the black frame then (0x1003b1a0).
    Button,
}

impl From<bool> for Control {
    fn from(button: bool) -> Self {
        if button { Self::Button } else { Self::Plain }
    }
}

/// A control that can have the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stop {
    id: String,
    /// `tabPosition` of the layout file; controls without one are passed over.
    tab: i32,
    control: Control,
}

/// The controls of a page, or those of the window around it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Group {
    stops: Vec<Stop>,
    current: Option<String>,
    /// The button ENTER presses while no other button has the focus.
    default: Option<String>,
}

impl Group {
    fn position(&self, id: Option<&str>) -> i32 {
        let at = self.stops.iter().find(|s| Some(s.id.as_str()) == id);
        at.map_or(0, |s| s.tab)
    }

    /// The control after `from` in the order of TAB. Of two with one place only the first is found.
    fn after(&self, from: Option<&str>) -> Option<&Stop> {
        let from = self.position(from);
        let later = self.stops.iter().filter(|s| s.tab > from);
        // `min_by_key` gives the first of equal ones.
        later.min_by_key(|s| s.tab)
    }

    fn before(&self, from: Option<&str>) -> Option<&Stop> {
        let from = match self.position(from) {
            0 => i32::MAX,
            at => at,
        };
        let earlier = self.stops.iter().filter(|s| s.tab > 0 && s.tab < from);
        earlier.rev().max_by_key(|s| s.tab)
    }

    /// The button with the black frame, which ENTER presses.
    fn entered(&self) -> Option<&str> {
        let current = self.current.as_deref();
        let at = self.stops.iter().find(|s| Some(s.id.as_str()) == current);
        at.filter(|s| s.control == Control::Button)
            .map(|s| s.id.as_str())
            .or(self.default.as_deref())
    }
}

/// Where the keyboard is in a window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Page,
    Tab,
    Frame,
}

/// What a key does that no control has taken for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Back,
    Left,
    Right,
    Enter,
}

/// The places of TAB on a page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Places {
    /// One after the other as the controls are drawn.
    #[default]
    Drawn,
    /// As the layout file has them.
    File(Vec<(String, i32)>),
}

/// The keyboard focus of one window.
#[derive(Debug, Clone, Default)]
pub struct WindowFocus {
    page: Group,
    frame: Group,
    part: Part,
    /// How many tabs the window has, and the open one.
    tabs: (usize, usize),
    /// The page a key has turned to.
    turned: Option<usize>,
    /// The button that ENTER has pressed from afar.
    pressed: Option<String>,
    /// The button that a key holds down.
    held: Option<(String, Key)>,
    /// The combo box whose list is open. It has all the keys.
    list: Option<String>,
    page_places: Places,
    frame_places: Vec<(&'static str, i32)>,
    /// The controls of this picture; they replace those of the last one at its end.
    listed: (Vec<Stop>, Vec<Stop>),
    /// Another window is in front and has the keys.
    asleep: bool,
    /// The page has lost the black frame to the window until the focus moves.
    no_default: bool,
    /// The focus has moved since the window opened.
    walked: bool,
    /// A window of this one has taken the black frame.
    frame_gone: bool,
    /// TAB has gone from the tab to a page without any control. Nothing shows it.
    on_empty_page: bool,
}

impl WindowFocus {
    /// Begins a picture: `active` of `count` tabs is open, and below the pages are the buttons
    /// `frame`. ENTER presses the first of them while nothing on the page takes it.
    pub fn begin(
        &mut self,
        ctx: &egui::Context,
        (count, active): (usize, usize),
        frame: &[(&'static str, i32)],
    ) {
        // egui must not walk through the text boxes by itself.
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        if (count, active) != self.tabs {
            self.page = Group::default();
            self.list = None;
            self.on_empty_page = false;
        }
        self.tabs = (count, active);
        self.page_places = Places::Drawn;
        self.page.default = None;
        self.frame_places = frame.to_vec();
        self.frame.default = frame.first().map(|(id, _)| (*id).to_string());
        self.listed = Default::default();
        // A button sees for itself that its key is up, but not when it is gone.
        self.held.take_if(|(id, _)| {
            let there = |s: &Stop| s.id == *id;
            !self.page.stops.iter().any(there) && !self.frame.stops.iter().any(there)
        });
    }

    /// The places of the controls of the open page, and the button that ENTER presses on it.
    pub fn page_layout(&mut self, places: Vec<(String, i32)>, default: Option<String>) {
        self.page_places = Places::File(places);
        self.page.default = default;
    }

    /// The window opens on this control of the page, even when it is off.
    pub fn open_on(&mut self, id: &str) {
        self.page.current = Some(id.into());
    }

    /// Another window is in front of this one, or no more.
    pub fn sleep(&mut self, asleep: bool) {
        self.asleep = asleep;
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    /// `child` is an open window that belongs to this one. As soon as the focus moves there, one of
    /// its buttons takes the black frame.
    pub fn share_frame(&mut self, child: Option<&WindowFocus>) {
        self.frame_gone = child.is_some_and(|child| child.walked);
    }

    /// A control is drawn. Only those that are on are walked through.
    pub fn stop(&mut self, id: &str, control: impl Into<Control>, enabled: bool) {
        if !enabled {
            return;
        }
        let control = control.into();
        let stop = |tab| Stop {
            id: id.into(),
            tab,
            control,
        };
        if let Some((_, tab)) = self.frame_places.iter().find(|(name, _)| *name == id) {
            self.listed.1.push(stop(*tab));
            return;
        }
        let tab = match &self.page_places {
            Places::Drawn => self.listed.0.len() as i32 + 1,
            Places::File(places) => {
                let place = places.iter().find(|(name, _)| name == id);
                place.map_or(0, |(_, tab)| *tab)
            }
        };
        self.listed.0.push(stop(tab));
    }

    /// Whether the control has the keyboard. An open list has taken it from its combo box.
    pub fn has(&self, id: &str) -> bool {
        !self.asleep && self.list.is_none() && self.at(id)
    }

    /// Whether the keyboard is with this control or with its open list.
    pub fn stands_on(&self, id: &str) -> bool {
        !self.asleep && self.at(id)
    }

    fn at(&self, id: &str) -> bool {
        match self.part {
            Part::Page => self.page.current.as_deref() == Some(id),
            Part::Frame => self.frame.current.as_deref() == Some(id),
            Part::Tab => false,
        }
    }

    /// Whether anything on the page has the keyboard.
    pub fn page_has(&self) -> bool {
        !self.asleep && self.part == Part::Page
    }

    /// Whether the tab of the open page has the keyboard.
    pub fn tab_has(&self) -> bool {
        !self.asleep && self.list.is_none() && self.part == Part::Tab
    }

    /// Gives the keyboard to a control, as a click on it does.
    pub fn give(&mut self, id: &str) {
        self.list = None;
        self.has_moved();
        if self.frame_places.iter().any(|(name, _)| *name == id) {
            self.part = Part::Frame;
            self.frame.current = Some(id.into());
        } else {
            self.part = Part::Page;
            self.page.current = Some(id.into());
        }
    }

    /// A click on a tab gives it the keyboard.
    pub fn give_tab(&mut self) {
        self.list = None;
        self.part = Part::Tab;
    }

    /// Whether the list of this combo box is open.
    pub fn list_open(&self, id: &str) -> bool {
        self.list.as_deref() == Some(id)
    }

    pub fn open_list(&mut self, id: &str) {
        self.list = Some(id.into());
    }

    /// Closes the open list, if there is one.
    pub fn close_list(&mut self) -> bool {
        self.list.take().is_some()
    }

    /// A list that closes as soon as it opens takes the black frame from the button of the page.
    pub fn flash_list(&mut self) {
        self.no_default = true;
    }

    /// A key goes down on the button that has the focus.
    pub fn hold(&mut self, id: &str, key: Key) {
        self.held = Some((id.into(), key));
    }

    /// The key that holds this button down.
    pub fn held(&self, id: &str) -> Option<Key> {
        self.held
            .as_ref()
            .filter(|(held, _)| held == id)
            .map(|(_, key)| *key)
    }

    pub fn let_go(&mut self) {
        self.held = None;
    }

    /// The button with the black frame. A button keeps it only while it has the focus itself; then
    /// it goes back to that of the page or of the window.
    pub fn default_button(&self) -> Option<&str> {
        if self.frame_gone {
            return None;
        }
        // An open list has the focus, and it is no part of the page.
        if self.list.is_some() || self.asleep || self.no_default {
            return self.frame.default.as_deref();
        }
        match self.part {
            Part::Page => self.page.entered().or(self.frame.default.as_deref()),
            Part::Tab => self.frame.default.as_deref(),
            Part::Frame => self.frame.entered(),
        }
    }

    /// Whether ENTER has pressed this button while another control had the keyboard.
    pub fn take_press(&mut self, id: &str) -> bool {
        let hit = self.pressed.as_deref() == Some(id);
        if hit {
            self.pressed = None;
        }
        hit
    }

    /// The page LEFT or RIGHT has turned to on a tab.
    pub fn take_turn(&mut self) -> Option<usize> {
        self.turned.take()
    }

    /// Ends a picture: the keys nobody has taken move the focus. The page opens with its first
    /// control.
    pub fn end(&mut self, ctx: &egui::Context) {
        self.page.stops = std::mem::take(&mut self.listed.0);
        self.frame.stops = std::mem::take(&mut self.listed.1);
        if self.part == Part::Page && self.page.current.is_none() {
            self.page.current = self.page.after(None).map(|s| s.id.clone());
        }
        if self.asleep {
            return;
        }
        let steps = take_steps(ctx);
        if !steps.is_empty() {
            ctx.request_repaint();
        }
        for step in steps {
            if self.list.is_none() {
                self.step(step);
            }
        }
    }

    fn has_moved(&mut self) {
        self.no_default = false;
        self.walked = true;
    }

    fn step(&mut self, step: Step) {
        if step != Step::Enter {
            self.has_moved();
        }
        match (step, self.part) {
            (Step::Enter, _) => {
                // A button that is off has no place in the walk.
                let on = |id: &&str| {
                    let stops = self.page.stops.iter().chain(&self.frame.stops);
                    stops.into_iter().any(|stop| stop.id == **id)
                };
                let mut stops = self.page.stops.iter().chain(&self.frame.stops);
                let toggle = stops.find(|s| s.control == Control::Toggle && self.has(&s.id));
                let button = toggle.map(|s| s.id.as_str()).or(self.default_button());
                self.pressed = button.filter(on).map(str::to_string);
                self.held = (self.pressed.clone())
                    .filter(|id| self.at(id))
                    .map(|id| (id, Key::Enter));
            }
            (Step::Left | Step::Right, Part::Tab) => {
                let (count, active) = self.tabs;
                let to = if step == Step::Left {
                    active.checked_sub(1)
                } else {
                    Some(active + 1).filter(|to| *to < count)
                };
                self.turned = to.or(self.turned);
            }
            (Step::Next | Step::Right, _) => self.next(),
            (Step::Back | Step::Left, _) => self.back(),
        }
    }

    fn next(&mut self) {
        match self.part {
            Part::Tab if self.page.after(None).is_none() && !self.on_empty_page => {
                self.on_empty_page = true;
            }
            Part::Tab => {
                self.on_empty_page = false;
                self.enter_page();
            }
            Part::Page => {
                let current = self.page.current.clone();
                if let Some(to) = self.page.after(current.as_deref()) {
                    self.page.current = Some(to.id.clone());
                } else if let Some(first) = self.frame.after(None) {
                    self.frame.current = Some(first.id.clone());
                    self.part = Part::Frame;
                } else {
                    self.around();
                }
            }
            Part::Frame => {
                let current = self.frame.current.clone();
                if let Some(to) = self.frame.after(current.as_deref()) {
                    self.frame.current = Some(to.id.clone());
                } else {
                    self.around();
                }
            }
        }
    }

    /// From the last place of the window to the first: its tab, or without one the page.
    fn around(&mut self) {
        if self.tabs.0 > 0 {
            self.part = Part::Tab;
        } else {
            self.enter_page();
        }
    }

    /// To the first control of the page, or past a page without any to the buttons.
    fn enter_page(&mut self) {
        if let Some(first) = self.page.after(None) {
            self.page.current = Some(first.id.clone());
            self.part = Part::Page;
        } else if let Some(first) = self.frame.after(None) {
            self.frame.current = Some(first.id.clone());
            self.part = Part::Frame;
        } else {
            // Nothing in the window has a place: the focus goes and does not come back.
            self.page.current = None;
        }
    }

    fn back(&mut self) {
        let last_of = |group: &Group| group.before(None).map(|s| s.id.clone());
        self.on_empty_page = false;
        match self.part {
            Part::Tab => {
                if let Some(last) = last_of(&self.frame) {
                    self.frame.current = Some(last);
                    self.part = Part::Frame;
                }
            }
            Part::Page => {
                let current = self.page.current.clone();
                if let Some(to) = self.page.before(current.as_deref())
                    && self.page.position(current.as_deref()) > 0
                {
                    self.page.current = Some(to.id.clone());
                } else if self.tabs.0 > 0 {
                    self.part = Part::Tab;
                } else if let Some(last) = last_of(&self.frame).or_else(|| last_of(&self.page)) {
                    self.give_kept(&last);
                }
            }
            Part::Frame => {
                let current = self.frame.current.clone();
                if let Some(to) = self.frame.before(current.as_deref()) {
                    self.frame.current = Some(to.id.clone());
                } else if let Some(last) = self.page.before(None) {
                    self.page.current = Some(last.id.clone());
                    self.part = Part::Page;
                } else if self.tabs.0 > 0 {
                    self.part = Part::Tab;
                }
            }
        }
    }

    fn give_kept(&mut self, id: &str) {
        let in_frame = self.frame.stops.iter().any(|s| s.id == id);
        let group = if in_frame {
            self.part = Part::Frame;
            &mut self.frame
        } else {
            self.part = Part::Page;
            &mut self.page
        };
        group.current = Some(id.into());
    }
}

/// Takes the keys that walk through a window out of the picture's events.
fn take_steps(ctx: &egui::Context) -> Vec<Step> {
    let mut steps = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|event| {
            let Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let step = match key {
                Key::Tab if modifiers.shift => Step::Back,
                Key::Tab | Key::ArrowDown => Step::Next,
                Key::ArrowUp => Step::Back,
                Key::ArrowLeft => Step::Left,
                Key::ArrowRight => Step::Right,
                // A key held down does not press again.
                Key::Enter if *repeat => return false,
                Key::Enter => Step::Enter,
                _ => return true,
            };
            steps.push(step);
            false
        });
    });
    steps
}

/// Takes a key press out of the picture's events, for the control that has the keyboard.
pub fn take_key(ctx: &egui::Context, key: Key) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page "Multiplayer" of the options with the buttons below it.
    fn options(focus: &mut WindowFocus, ctx: &egui::Context) {
        focus.begin(ctx, (7, 0), &[("OK", 2), ("Cancel", 3), ("Apply", 4)]);
        let places = [
            ("SprayColor", 3),
            ("Spray", 2),
            ("Name", 1),
            ("Advanced", 9),
        ];
        let places = places.map(|(id, tab)| (id.to_string(), tab));
        focus.page_layout(places.to_vec(), Some("Advanced".into()));
        for id in ["Translucent", "Name", "Spray", "SprayColor"] {
            focus.stop(id, false, true);
        }
        for id in ["Advanced", "Apply", "Cancel", "OK"] {
            focus.stop(id, true, true);
        }
    }

    /// Draws the window once with these keys and gives who has the keyboard and what ENTER presses.
    fn press(focus: &mut WindowFocus, keys: &[Key]) -> (String, String) {
        let ctx = egui::Context::default();
        let event = |key: &Key| Event::Key {
            key: *key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        ctx.begin_pass(egui::RawInput {
            events: keys.iter().map(event).collect(),
            ..Default::default()
        });
        options(focus, &ctx);
        focus.end(&ctx);
        ctx.end_pass().drop_without_applying_deltas();
        let ids = [
            "Translucent",
            "Name",
            "Spray",
            "SprayColor",
            "Advanced",
            "OK",
            "Cancel",
            "Apply",
        ];
        let has = ids.iter().find(|id| focus.has(id)).copied();
        let at = has.unwrap_or(if focus.tab_has() { "tab" } else { "" });
        (at.into(), focus.default_button().unwrap_or("").into())
    }

    #[test]
    fn tab_walks_through_the_page_the_buttons_and_the_tab() {
        let mut focus = WindowFocus::default();
        assert_eq!(press(&mut focus, &[]), ("Name".into(), "Advanced".into()));
        // Every picture of the original for one more press of TAB.
        for (at, entered) in [
            ("Spray", "Advanced"),
            ("SprayColor", "Advanced"),
            ("Advanced", "Advanced"),
            ("OK", "OK"),
            ("Cancel", "Cancel"),
            ("Apply", "Apply"),
            ("tab", "OK"),
            ("Name", "Advanced"),
        ] {
            assert_eq!(
                press(&mut focus, &[Key::Tab]),
                (at.into(), entered.into()),
                "TAB to {at}"
            );
        }
        for at in ["tab", "Apply", "Cancel", "OK", "Advanced", "SprayColor"] {
            assert_eq!(press(&mut focus, &[Key::ArrowUp]).0, at);
        }
    }

    /// Photos of New game, page "Game": TAB stays on the tab once before it goes to "Start".
    #[test]
    fn a_page_without_controls_takes_one_tab() {
        let ctx = egui::Context::default();
        let mut focus = WindowFocus::default();
        let mut picture = |keys: &[Key]| {
            let event = |key: &Key| Event::Key {
                key: *key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let raw = egui::RawInput {
                events: keys.iter().map(event).collect(),
                ..Default::default()
            };
            ctx.begin_pass(raw);
            focus.begin(&ctx, (2, 1), &[("OK", 2), ("Cancel", 3)]);
            focus.stop("OK", true, true);
            focus.stop("Cancel", true, true);
            if keys.is_empty() {
                focus.give_tab();
            }
            focus.end(&ctx);
            ctx.end_pass().drop_without_applying_deltas();
            (focus.tab_has(), focus.has("OK"), focus.has("Cancel"))
        };
        let (tab, ok, cancel) = (
            (true, false, false),
            (false, true, false),
            (false, false, true),
        );
        assert_eq!(picture(&[]), tab);
        for at in [tab, ok, cancel, tab, tab, ok] {
            assert_eq!(picture(&[Key::Tab]), at);
        }
    }

    #[test]
    fn left_and_right_turn_the_page_only_on_a_tab() {
        let mut focus = WindowFocus::default();
        press(&mut focus, &[]);
        assert_eq!(press(&mut focus, &[Key::ArrowRight]).0, "Spray");
        assert_eq!(focus.take_turn(), None);
        focus.give_tab();
        assert_eq!(press(&mut focus, &[Key::ArrowLeft]).0, "tab");
        assert_eq!(focus.take_turn(), None, "the first page has none before it");
        assert_eq!(press(&mut focus, &[Key::ArrowRight]).0, "tab");
        assert_eq!(focus.take_turn(), Some(1));
    }

    #[test]
    fn enter_presses_the_button_with_the_black_frame() {
        let mut focus = WindowFocus::default();
        press(&mut focus, &[]);
        press(&mut focus, &[Key::Enter]);
        assert!(!focus.take_press("OK"));
        assert!(focus.take_press("Advanced"));
        assert!(!focus.take_press("Advanced"), "once");
        focus.give("Cancel");
        press(&mut focus, &[Key::Enter]);
        assert!(focus.take_press("Cancel"));
        focus.give_tab();
        press(&mut focus, &[Key::Enter]);
        assert!(focus.take_press("OK"));
    }

    /// Photos of Options: the check boxes of Video, Aim and Voice leave the black frame at "OK".
    #[test]
    fn a_check_box_takes_enter_and_leaves_the_frame() {
        let ctx = egui::Context::default();
        let mut focus = WindowFocus::default();
        let mut picture = |key: Option<Key>| {
            let events = key.into_iter().map(|key| Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            ctx.begin_pass(egui::RawInput {
                events: events.collect(),
                ..Default::default()
            });
            focus.begin(&ctx, (2, 0), &[("OK", 1)]);
            focus.stop("Windowed", Control::Toggle, true);
            focus.stop("Test", true, true);
            focus.stop("OK", true, true);
            focus.end(&ctx);
            ctx.end_pass().drop_without_applying_deltas();
            let frame = focus.default_button().unwrap_or("").to_string();
            (frame, focus.take_press("Windowed"), focus.take_press("OK"))
        };
        assert_eq!(picture(None), ("OK".into(), false, false));
        assert_eq!(picture(Some(Key::Enter)), ("OK".into(), true, false));
        assert_eq!(picture(Some(Key::Tab)).0, "Test");
    }

    #[test]
    fn a_control_without_a_place_is_reached_by_a_click_alone() {
        let mut focus = WindowFocus::default();
        press(&mut focus, &[]);
        focus.give("Translucent");
        assert_eq!(press(&mut focus, &[]).0, "Translucent");
        assert_eq!(press(&mut focus, &[Key::Tab]).0, "Name");
        focus.give("Translucent");
        assert_eq!(press(&mut focus, &[Key::ArrowUp]).0, "tab");
    }

    #[test]
    fn an_open_list_keeps_the_keys_and_the_window_in_front_too() {
        let mut focus = WindowFocus::default();
        press(&mut focus, &[]);
        focus.give("Spray");
        focus.open_list("Spray");
        let (at, entered) = press(&mut focus, &[Key::Tab, Key::Enter]);
        assert_eq!((at.as_str(), entered.as_str()), ("", "OK"));
        assert!(focus.close_list() && !focus.close_list());
        assert_eq!(press(&mut focus, &[Key::Tab]).0, "SprayColor");
        focus.sleep(true);
        let (at, entered) = press(&mut focus, &[Key::Tab]);
        assert_eq!((at.as_str(), entered.as_str()), ("", "OK"));
        focus.sleep(false);
        assert_eq!(press(&mut focus, &[]).0, "SprayColor");
    }
}
