//! The settings of the bots: who plays, and how well. The window "New game" has them on two pages,
//! the options side by side, where they also change a game that runs.

use std::collections::BTreeMap;

use cs_assets::vgui_res::TextAlignment;
use cs_bot::smart::Skill;
use cs_cvar::{CVarFlags, CVarRegistry};

use super::options::Canvas;
use super::vgui2::{
    draw_tracker_button_rect, draw_tracker_check_button_rect, draw_tracker_slider_if,
    draw_tracker_text_entry_rect,
};

const QUOTA: &str = "bot_quota";
const TEAM: &str = "bot_join_team";
const BRAIN: &str = "bot_brain";
const DIFFICULTY: &str = "bot_difficulty";
const RADIO: &str = "bot_chatter";
const PREFIX: &str = "bot_prefix";
const BACK: &str = "bot_page_back";

const MOST_BOTS: f32 = 31.0;
/// How many play when somebody only says that bots shall play.
const USUAL_BOTS: i32 = 9;

const TEAMS: [(&str, &str); 3] = [
    ("any", "Both"),
    ("ct", "Counter-Terrorists"),
    ("t", "Terrorists"),
];

/// The brains with what to expect of them, by their number.
const BRAINS: [(&str, &str); 2] = [
    ("Classic", "Plays like the bots of Condition Zero."),
    (
        "Smart",
        "Plans rounds, listens, throws grenades for a reason.",
    ),
];
const SMART: i32 = 1;

/// The steps of the difficulty with what to expect.
const STEPS: [(&str, &str); 5] = [
    ("Easy", "Slow to react, careless. For your first rounds."),
    ("Normal", "They miss often and leave you time."),
    ("Hard", "They hit well and punish mistakes."),
    ("Expert", "Fast, exact and seldom careless."),
    ("Elite", "All that the smart brain can do. Expect to lose."),
];
const ELITE: usize = 4;
/// One team can have another difficulty, which counts more than the one for both.
const EACH: [(&str, &str); 2] = [
    ("bot_difficulty_t", "Terrorists"),
    ("bot_difficulty_ct", "CTs"),
];
const AS_ABOVE: &str = "As above";
const ELITE_IS_SMART: &str = "Only the smart brain has it. The classic one plays as Expert.";

const RADIOS: [(&str, &str); 4] = [
    ("normal", "They talk"),
    ("minimal", "They talk when it matters"),
    ("radio", "Radio commands only"),
    ("off", "Silent"),
];

const WEAPONS: [(&str, &str); 8] = [
    ("bot_allow_pistols", "Pistols"),
    ("bot_allow_shotguns", "Shotguns"),
    ("bot_allow_sub_machine_guns", "Submachine guns"),
    ("bot_allow_rifles", "Rifles"),
    ("bot_allow_machine_guns", "Machine guns"),
    ("bot_allow_snipers", "Sniper rifles"),
    ("bot_allow_grenades", "Grenades"),
    ("bot_allow_shield", "Shields"),
];

/// Switches with what they do.
const HABITS: [(&str, &str, &str); 3] = [
    (
        "bot_join_after_player",
        "Wait for a player",
        "They come when somebody plays.",
    ),
    (
        "bot_defer_to_human",
        "Leave goals to people",
        "Bomb and hostages are yours.",
    ),
    (
        "bot_allow_rogues",
        "Allow loners",
        "A few ignore all orders.",
    ),
];

/// The numbers from 0 to 100 that make up a bot, with what they do.
const SKILLS: [(&str, &str, &str); 7] = [
    (
        "bot_skill_aim",
        "Aim",
        "How close the first shots are, and how they hold the recoil.",
    ),
    (
        "bot_skill_reaction",
        "Reaction",
        "How soon they shoot at what they see.",
    ),
    (
        "bot_skill_senses",
        "Senses",
        "What they hear and notice, and how long they remember it.",
    ),
    (
        "bot_skill_teamwork",
        "Teamwork",
        "Whether they go together, cover and avenge each other.",
    ),
    (
        "bot_skill_grenades",
        "Grenades",
        "How often they throw them, and how well.",
    ),
    (
        "bot_skill_tactics",
        "Tactics",
        "How well they choose ways, places and moments.",
    ),
    (
        "bot_aggression",
        "Aggression",
        "Low: they wait and hold. High: they rush.",
    ),
];
const ONLY_SMART: &str = "Only the smart brain knows these.";
const AUTO: &str = "auto";
const AUTO_IS: &str = "\"auto\": as the difficulty says.";

/// What the two pages set.
pub fn cvars<'a>() -> impl Iterator<Item = &'a str> {
    let lists = [QUOTA, TEAM, BRAIN, DIFFICULTY, RADIO, PREFIX];
    (lists.into_iter())
        .chain(EACH.map(|(cvar, _)| cvar))
        .chain(WEAPONS.map(|(cvar, _)| cvar))
        .chain(HABITS.map(|(cvar, ..)| cvar))
        .chain(SKILLS.map(|(cvar, ..)| cvar))
}

/// Lets the settings of the bots go into the player's `config.cfg`. A server of its own has them
/// in its own files, so the cvars themselves do not ask for it.
pub fn remember(cvars: &mut CVarRegistry) {
    for name in self::cvars() {
        if let Some(flags) = cvars.get(name).map(|cvar| cvar.flags) {
            cvars.set_fcvar_flags(name, (flags | CVarFlags::ARCHIVE).fcvar());
        }
    }
}

/// `x y width height` at 720 lines, from the edge of the column.
type Place = [f32; 4];

pub(super) const COLUMN_WIDTH: f32 = 372.0;

const LABEL_WIDTH: f32 = 92.0;
/// Where the controls behind the labels begin, and how wide they are.
const CONTROL: [f32; 2] = [94.0, 216.0];
const FIELD: [f32; 2] = [316.0, 56.0];

const PLAY: [Place; 2] = [[0.0, 8.0, 130.0, 20.0], [134.0, 8.0, 238.0, 20.0]];
const COUNT_Y: f32 = 32.0;
const TEAM_Y: f32 = 57.0;
const BRAIN_Y: f32 = 82.0;
const DIFFICULTY_Y: f32 = 125.0;
const EACH_Y: f32 = 167.0;
const WEAPONS_Y: f32 = 199.0;
const WEAPONS_TITLE: Place = [0.0, WEAPONS_Y, LABEL_WIDTH, 20.0];
const HABITS_Y: f32 = 288.0;
const PLAYERS_LINES: [f32; 2] = [194.0, 283.0];

const BACK_AT: Place = [262.0, 6.0, 110.0, 24.0];
const AUTO_AT: Place = [0.0, 8.0, 250.0, 20.0];
const SKILLS_Y: f32 = 36.0;
const SKILL_ROW: f32 = 36.0;
const SKILLS_LINE: f32 = 291.0;
const RADIO_Y: f32 = 298.0;
const PREFIX_Y: f32 = 324.0;

const fn label(y: f32) -> Place {
    [0.0, y, LABEL_WIDTH, 22.0]
}

const fn control(y: f32) -> Place {
    [CONTROL[0], y, CONTROL[1], 22.0]
}

const fn field(y: f32) -> Place {
    [FIELD[0], y, FIELD[1], 20.0]
}

/// The sentence below a row.
const fn below(y: f32) -> Place {
    [0.0, y + 22.0, COLUMN_WIDTH, 18.0]
}

fn weapon(i: usize) -> Place {
    let (column, row) = ((i % 2) as f32, (i / 2) as f32);
    let x = CONTROL[0] + column * 140.0;
    [x, WEAPONS_Y + row * 20.0, 138.0, 20.0]
}

/// The label and the list of a team's own difficulty.
fn each(i: usize) -> [Place; 2] {
    let list = |x| [x, EACH_Y, 114.0, 22.0];
    match i {
        0 => [label(EACH_Y), list(CONTROL[0])],
        _ => [[222.0, EACH_Y, 34.0, 22.0], list(COLUMN_WIDTH - 114.0)],
    }
}

fn habit(i: usize) -> [Place; 2] {
    let y = HABITS_Y + i as f32 * 20.0;
    [[0.0, y, 160.0, 20.0], [164.0, y, 208.0, 20.0]]
}

fn skill(i: usize) -> f32 {
    SKILLS_Y + i as f32 * SKILL_ROW
}

fn field_of(cvar: &str) -> String {
    format!("{cvar}_field")
}

/// One of the two pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Column {
    Players,
    Skill,
}

impl Column {
    /// Its controls from top to bottom, for TAB.
    fn controls(self) -> Vec<String> {
        let names =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
        match self {
            Self::Players => {
                let mut ids = names(&["bot_page_play", QUOTA]);
                ids.push(field_of(QUOTA));
                ids.extend(names(&[TEAM, BRAIN, DIFFICULTY]));
                ids.extend(names(&EACH.map(|(cvar, _)| cvar)));
                ids.extend(names(&WEAPONS.map(|(cvar, _)| cvar)));
                ids.extend(names(&HABITS.map(|(cvar, ..)| cvar)));
                ids
            }
            Self::Skill => {
                let mut ids = names(&[BACK]);
                for (cvar, ..) in SKILLS {
                    ids.extend([cvar.to_string(), field_of(cvar)]);
                }
                ids.extend(names(&[RADIO, PREFIX]));
                ids
            }
        }
    }
}

/// What the difficulty gives to a skill: there the knob stands until somebody moves it.
fn usual_skill(cvar: &str, difficulty: i32) -> f32 {
    let s = Skill::level(difficulty);
    let part: f32 = match cvar {
        "bot_skill_aim" => s.aim,
        "bot_skill_reaction" => s.reaction,
        "bot_skill_senses" => s.senses,
        "bot_skill_teamwork" => s.teamwork,
        "bot_skill_grenades" => s.grenades,
        "bot_skill_tactics" => s.tactics,
        _ => s.aggression,
    };
    (100.0 * part).round()
}

/// A number with a slider and a field.
struct Number {
    cvar: &'static str,
    y: f32,
    range: [f32; 2],
    /// Where the knob stands at a value below 0, which is called "auto".
    auto: Option<f32>,
    on: bool,
}

impl Number {
    /// What the field says for a value.
    fn text(&self, value: f32) -> String {
        if self.auto.is_some() && value < 0.0 {
            AUTO.to_string()
        } else {
            format!("{value:.0}")
        }
    }

    /// The value of what somebody typed, if it is one.
    fn read(&self, typed: &str) -> Option<f32> {
        let typed = typed.trim();
        if self.auto.is_some() && (typed.is_empty() || typed.eq_ignore_ascii_case(AUTO)) {
            return Some(-1.0);
        }
        let value = typed.parse::<f32>().ok().filter(|v| v.is_finite())?;
        Some(value.clamp(self.range[0], self.range[1]).round())
    }
}

/// What the pages keep between two pictures.
#[derive(Default)]
pub(super) struct BotPage {
    /// The value each field was filled from, and its text.
    fields: BTreeMap<&'static str, [String; 2]>,
    /// How many played before the bots were sent away.
    count: Option<i32>,
}

impl BotPage {
    /// Draws columns at these distances from the left edge of the page. `says` stands beside the
    /// switch of the bots.
    pub(super) fn show(
        &mut self,
        on: &mut Canvas<'_, '_>,
        cvars: &mut CVarRegistry,
        columns: &[(Column, f32)],
        says: &str,
    ) {
        if let Some(focus) = on.tc.focus {
            let ids = columns.iter().flat_map(|(column, _)| column.controls());
            focus.borrow_mut().page_layout(ids.zip(1..).collect(), None);
        }
        let origin = on.origin;
        for (column, x) in columns {
            on.origin.x = origin.x + on.tc.t(*x);
            match column {
                Column::Players => self.players(on, cvars, says),
                Column::Skill => self.skill(on, cvars),
            }
        }
        on.origin = origin;
    }

    fn players(&mut self, on: &mut Canvas<'_, '_>, cvars: &mut CVarRegistry, says: &str) {
        let count = cvars.get_i32(QUOTA);
        let mut play = count > 0;
        if play {
            self.count = Some(count);
        }
        if switch(
            on,
            "bot_page_play",
            PLAY[0],
            "Play with bots",
            &mut play,
            true,
        ) {
            let count = if play {
                self.count.unwrap_or(USUAL_BOTS)
            } else {
                0
            };
            cvars.set(QUOTA, count.to_string());
        }
        on.say(PLAY[1], says, false);

        on.say(label(COUNT_Y), "How many", play);
        let count = Number {
            cvar: QUOTA,
            y: COUNT_Y,
            range: [1.0, MOST_BOTS],
            auto: None,
            on: play,
        };
        self.number(on, cvars, &count);
        choice(on, cvars, (TEAM, "Their team", TEAM_Y), &TEAMS, play);

        let brain = cvars.get_i32(BRAIN).clamp(0, SMART);
        let known = cvars.get(BRAIN).is_some();
        let numbered = |rows: &[(&'static str, &str)]| -> Vec<String> {
            rows.iter().map(|(name, _)| name.to_string()).collect()
        };
        let mut at = brain as usize;
        let places = [label(BRAIN_Y), control(BRAIN_Y)];
        let lit = play && known;
        if on.list(BRAIN, places, "Brain", &numbered(&BRAINS), &mut at, lit) {
            cvars.set(BRAIN, at.to_string());
        }
        on.say(below(BRAIN_Y), BRAINS[at].1, false);

        let mut step = cvars.get_i32(DIFFICULTY).clamp(0, ELITE as i32) as usize;
        let places = [label(DIFFICULTY_Y), control(DIFFICULTY_Y)];
        let names = numbered(&STEPS);
        if on.list(DIFFICULTY, places, "Difficulty", &names, &mut step, play) {
            cvars.set(DIFFICULTY, step.to_string());
        }
        let expect = if step == ELITE && at as i32 != SMART {
            ELITE_IS_SMART
        } else {
            STEPS[step].1
        };
        on.say(below(DIFFICULTY_Y), expect, false);
        for (i, (cvar, team)) in EACH.into_iter().enumerate() {
            // The first row is -1.
            let names: Vec<String> = [AS_ABOVE.to_string()]
                .into_iter()
                .chain(names.clone())
                .collect();
            let known = cvars.get(cvar).map(|cvar| cvar.as_f32());
            let own = known.unwrap_or(-1.0).clamp(-1.0, ELITE as f32);
            let mut row = (own + 1.0) as usize;
            if on.list(
                cvar,
                each(i),
                team,
                &names,
                &mut row,
                play && known.is_some(),
            ) {
                cvars.set(cvar, (row as i32 - 1).to_string());
            }
        }

        for y in PLAYERS_LINES {
            on.line([0.0, y, COLUMN_WIDTH]);
        }
        on.say(WEAPONS_TITLE, "They may use", play);
        for (i, (cvar, name)) in WEAPONS.into_iter().enumerate() {
            cvar_switch(on, cvars, (cvar, name), weapon(i), play);
        }
        for (i, (cvar, name, what)) in HABITS.into_iter().enumerate() {
            let [place, beside] = habit(i);
            cvar_switch(on, cvars, (cvar, name), place, play);
            on.say(beside, what, false);
        }
    }

    fn skill(&mut self, on: &mut Canvas<'_, '_>, cvars: &mut CVarRegistry) {
        let play = cvars.get_i32(QUOTA) > 0;
        let smart = cvars.get_i32(BRAIN) >= SMART;
        on.say(AUTO_AT, if smart { AUTO_IS } else { ONLY_SMART }, false);

        let own = |cvars: &CVarRegistry, name: &str| {
            cvars
                .get(name)
                .is_some_and(|cvar| cvar.value != cvar.default_value)
        };
        let any = SKILLS.iter().any(|(cvar, ..)| own(cvars, cvar));
        let (at, text) = (on.at(BACK_AT), "Set all back");
        let (ui, rt, west) = (&mut *on.ui, &mut *on.rt, TextAlignment::West);
        let lit = play && smart && any;
        if draw_tracker_button_rect(ui, rt, on.tc, BACK, at, text, west, false, lit).clicked() {
            for (name, ..) in SKILLS {
                if let Some(usual) = cvars.get(name).map(|cvar| cvar.default_value.clone()) {
                    cvars.set(name, usual);
                }
            }
        }

        let difficulty = cvars.get_i32(DIFFICULTY);
        for (i, (cvar, name, what)) in SKILLS.into_iter().enumerate() {
            let y = skill(i);
            let lit = play && smart && cvars.get(cvar).is_some();
            on.say(label(y), name, lit);
            // How forward they are is a matter of taste: no difficulty sets it.
            let has_auto = cvars
                .get(cvar)
                .is_none_or(|cvar| cvar.default_value.starts_with('-'));
            let number = Number {
                cvar,
                y,
                range: [0.0, 100.0],
                auto: has_auto.then(|| usual_skill(cvar, difficulty)),
                on: lit,
            };
            self.number(on, cvars, &number);
            let [x, y, w, _] = below(y);
            on.say([x, y - 3.0, w, 16.0], what, false);
        }

        on.line([0.0, SKILLS_LINE, COLUMN_WIDTH]);
        choice(on, cvars, (RADIO, "Radio", RADIO_Y), &RADIOS, play);
        on.say(label(PREFIX_Y), "Name prefix", play);
        let mut prefix = cvars.get_str(PREFIX).to_string();
        let at = on.at(control(PREFIX_Y));
        let (ui, rt, tc) = (&mut *on.ui, &mut *on.rt, on.tc);
        if draw_tracker_text_entry_rect(ui, rt, tc, PREFIX, at, &mut prefix, false, false, play) {
            cvars.set(PREFIX, prefix.trim_start());
        }
    }

    fn number(&mut self, on: &mut Canvas<'_, '_>, cvars: &mut CVarRegistry, n: &Number) {
        // Off, the number of bots is the one that comes back.
        let set = match (n.cvar, self.count) {
            (QUOTA, count) if !n.on => count.unwrap_or(USUAL_BOTS) as f32,
            _ => cvars.get(n.cvar).map_or(-1.0, |cvar| cvar.as_f32()),
        };
        let mut value = match n.auto {
            Some(auto) if set < 0.0 => auto,
            _ => set,
        };
        let id = field_of(n.cvar);
        let typing = (on.tc.focus).is_some_and(|focus| focus.borrow().has(&id));
        let [slider, entry] = [control(n.y), field(n.y)].map(|place| on.at(place));
        let (ui, rt, tc) = (&mut *on.ui, &mut *on.rt, on.tc);
        let [min, max] = n.range;
        let mut new =
            draw_tracker_slider_if(ui, rt, tc, n.cvar, slider, &mut value, min, max, n.on)
                .then(|| value.round());

        let [filled_from, typed] = self.fields.entry(n.cvar).or_default();
        let shown = n.text(new.unwrap_or(set));
        // What is typed stays as it is until the field is left.
        if *filled_from != shown || !typing {
            typed.clone_from(&shown);
            *filled_from = shown;
        }
        if draw_tracker_text_entry_rect(ui, rt, tc, &id, entry, typed, false, false, n.on)
            && let Some(value) = n.read(typed)
        {
            *filled_from = n.text(value);
            if typed.trim().parse::<f32>().is_ok_and(|typed| typed > max) {
                typed.clone_from(filled_from);
            }
            new = Some(value);
        }
        if let Some(value) = new {
            cvars.set(n.cvar, format!("{value:.0}"));
        }
    }
}

fn switch(
    on: &mut Canvas<'_, '_>,
    id: &str,
    place: Place,
    label: &str,
    set: &mut bool,
    lit: bool,
) -> bool {
    let at = on.at(place);
    let (ui, rt) = (&mut *on.ui, &mut *on.rt);
    draw_tracker_check_button_rect(ui, rt, on.tc, id, at, set, label, lit)
}

fn cvar_switch(
    on: &mut Canvas<'_, '_>,
    cvars: &mut CVarRegistry,
    (cvar, label): (&str, &str),
    place: Place,
    lit: bool,
) {
    let mut set = cvars.get_bool(cvar);
    if switch(on, cvar, place, label, &mut set, lit) {
        cvars.set(cvar, if set { "1" } else { "0" });
    }
}

/// A list of values with their names.
fn choice(
    on: &mut Canvas<'_, '_>,
    cvars: &mut CVarRegistry,
    (cvar, name, y): (&str, &str, f32),
    rows: &[(&str, &str)],
    lit: bool,
) {
    let names: Vec<String> = rows.iter().map(|(_, name)| name.to_string()).collect();
    let value = cvars.get_str(cvar);
    let is = |(own, _): &(&str, &str)| own.eq_ignore_ascii_case(value);
    let mut at = rows.iter().position(is).unwrap_or(0);
    if on.list(cvar, [label(y), control(y)], name, &names, &mut at, lit) {
        cvars.set(cvar, rows[at].0);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2};

    use super::*;
    use crate::ui::options::canvas;
    use crate::ui::vgui2::{PROPERTY_BUTTONS, TrackerCtx, TrackerForm, VguiRuntime, WindowFocus};

    /// The settings of a game with bots that have the smart brain.
    fn game() -> CVarRegistry {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set(QUOTA, "9");
        cvars.set(BRAIN, "1");
        cvars
    }

    /// One column on a screen of 1280x720, where a length of the layout is a pixel.
    struct Page {
        ctx: egui::Context,
        rt: VguiRuntime,
        page: BotPage,
        focus: WindowFocus,
        column: Column,
        cvars: CVarRegistry,
    }

    impl Page {
        fn new(column: Column) -> Self {
            let mut page = Self {
                ctx: egui::Context::default(),
                rt: VguiRuntime::new(),
                page: BotPage::default(),
                focus: WindowFocus::default(),
                column,
                cvars: game(),
            };
            page.frame(Vec::new());
            page.frame(Vec::new());
            page
        }

        fn frame(&mut self, events: Vec<Event>) {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let focus = RefCell::new(std::mem::take(&mut self.focus));
            let mut out = self.ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                let tc = TrackerCtx {
                    ctx: &ctx,
                    vfs: None,
                    palette: cs_assets::scheme::VguiColors::default().into(),
                    screen_h: 720,
                    scale: 1.0,
                    focus: Some(&focus),
                };
                focus.borrow_mut().begin(&ctx, (1, 0), &PROPERTY_BUTTONS);
                let form = &TrackerForm::new(&self.rt, &tc, None, "", screen);
                let on = &mut canvas(ui, &mut self.rt, form);
                self.page
                    .show(on, &mut self.cvars, &[(self.column, 0.0)], "");
                focus.borrow_mut().end(&ctx);
            });
            out.textures_delta.clear();
            self.focus = focus.into_inner();
        }

        /// Clicks into a place, `part` of its width from the left.
        fn click(&mut self, [x, y, w, h]: Place, part: f32) {
            let pos = Pos2::new(x + w * part, y + h * 0.4);
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            self.frame(Vec::new());
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }]);
            }
            self.frame(Vec::new());
        }

        /// Types a text in the place of what a field has.
        fn write(&mut self, y: f32, text: &str) {
            self.click(field(y), 0.5);
            self.key(Key::A, Modifiers::COMMAND);
            if text.is_empty() {
                self.key(Key::Backspace, Modifiers::NONE);
            } else {
                self.frame(vec![Event::Text(text.into())]);
            }
            self.frame(Vec::new());
        }

        /// Chooses a row of a list.
        fn choose(&mut self, y: f32, row: usize) {
            self.choose_at(control(y), row);
        }

        fn choose_at(&mut self, [x, y, w, h]: Place, row: usize) {
            self.click([x, y, w, h], 0.5);
            self.click([x, y + h + 1.0 + 22.0 * row as f32, w - 20.0, 22.0], 0.3);
        }

        fn shows(&self, cvar: &str) -> &str {
            &self.page.fields[cvar][1]
        }
    }

    fn places(column: Column) -> Vec<Place> {
        match column {
            Column::Players => (PLAY.into_iter())
                .chain([label(COUNT_Y), control(COUNT_Y), field(COUNT_Y)])
                .chain(
                    [TEAM_Y, BRAIN_Y, DIFFICULTY_Y]
                        .into_iter()
                        .flat_map(|y| [label(y), control(y)]),
                )
                .chain([below(BRAIN_Y), below(DIFFICULTY_Y), WEAPONS_TITLE])
                .chain((0..EACH.len()).flat_map(each))
                .chain(PLAYERS_LINES.map(|y| [0.0, y, COLUMN_WIDTH, 2.0]))
                .chain((0..WEAPONS.len()).map(weapon))
                .chain((0..HABITS.len()).flat_map(habit))
                .collect(),
            Column::Skill => [BACK_AT, AUTO_AT, [0.0, SKILLS_LINE, COLUMN_WIDTH, 2.0]]
                .into_iter()
                .chain(
                    [RADIO_Y, PREFIX_Y]
                        .into_iter()
                        .flat_map(|y| [label(y), control(y)]),
                )
                .chain((0..SKILLS.len()).map(skill).flat_map(|y| {
                    // The sentence stands a little below the slider, whose lower end is empty.
                    [label(y), control(y), field(y)].map(|[x, y, w, _]| [x, y, w, 19.0])
                }))
                .chain((0..SKILLS.len()).map(|i| [0.0, skill(i) + 19.0, COLUMN_WIDTH, 16.0]))
                .collect(),
        }
    }

    #[test]
    fn everything_has_its_own_place_in_the_column() {
        let rect = |[x, y, w, h]: Place| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        // The page of the options is the lower one of the two windows.
        let page = Rect::from_min_size(Pos2::ZERO, Vec2::new(COLUMN_WIDTH, 352.0));
        for column in [Column::Players, Column::Skill] {
            let places = places(column);
            for (i, place) in places.iter().enumerate() {
                assert!(page.contains_rect(rect(*place)), "{column:?} {place:?}");
                for other in &places[i + 1..] {
                    let both = rect(*place).intersect(rect(*other));
                    assert!(!both.is_positive(), "{column:?} {place:?} {other:?}");
                }
            }
        }
    }

    #[test]
    fn every_switch_turns_its_setting() {
        let mut page = Page::new(Column::Players);
        let weapons = WEAPONS.iter().enumerate();
        let weapons = weapons.map(|(i, (cvar, _))| (*cvar, weapon(i)));
        let habits = HABITS.iter().enumerate();
        let habits = habits.map(|(i, (cvar, ..))| (*cvar, habit(i)[0]));
        for (cvar, place) in weapons.chain(habits).collect::<Vec<_>>() {
            let before = page.cvars.get_bool(cvar);
            page.click(place, 0.1);
            assert_eq!(page.cvars.get_bool(cvar), !before, "{cvar}");
            page.click(place, 0.1);
            assert_eq!(page.cvars.get_bool(cvar), before, "{cvar}");
        }
    }

    #[test]
    fn the_bots_go_and_the_same_number_comes_back() {
        let mut page = Page::new(Column::Players);
        page.write(COUNT_Y, "13");
        assert_eq!(page.cvars.get_str(QUOTA), "13");
        page.click(PLAY[0], 0.1);
        assert_eq!(page.cvars.get_str(QUOTA), "0");
        assert_eq!(page.shows(QUOTA), "13");
        // Without bots there is nothing to set.
        let before = page.cvars.get_str(WEAPONS[0].0).to_string();
        page.click(weapon(0), 0.1);
        page.click(control(COUNT_Y), 0.9);
        assert_eq!(page.cvars.get_str(WEAPONS[0].0), before);
        assert_eq!(page.cvars.get_str(QUOTA), "0");
        page.click(PLAY[0], 0.1);
        assert_eq!(page.cvars.get_str(QUOTA), "13");
    }

    #[test]
    fn the_number_of_bots_stays_within_its_limits() {
        let mut page = Page::new(Column::Players);
        page.click(control(COUNT_Y), 0.999);
        assert_eq!(page.cvars.get_i32(QUOTA), 31);
        page.click(control(COUNT_Y), 0.0);
        assert_eq!(page.cvars.get_i32(QUOTA), 1);
        for (typed, value) in [("99", 31), ("7", 7), ("0", 1)] {
            page.write(COUNT_Y, typed);
            assert_eq!(page.cvars.get_i32(QUOTA), value, "{typed}");
        }
    }

    #[test]
    fn the_lists_choose_team_brain_difficulty_and_radio() {
        let mut page = Page::new(Column::Players);
        page.choose(TEAM_Y, 2);
        assert_eq!(page.cvars.get_str(TEAM), "t");
        page.choose(BRAIN_Y, 0);
        assert_eq!(page.cvars.get_str(BRAIN), "0");
        for step in [4, 0, 2] {
            page.choose(DIFFICULTY_Y, step);
            assert_eq!(page.cvars.get_i32(DIFFICULTY), step as i32);
        }
        let mut page = Page::new(Column::Skill);
        page.choose(RADIO_Y, 1);
        assert_eq!(page.cvars.get_str(RADIO), "minimal");
        page.click(control(PREFIX_Y), 0.5);
        page.frame(vec![Event::Text("[BOT] ".into())]);
        assert_eq!(page.cvars.get_str(PREFIX), "[BOT] ");
    }

    #[test]
    fn one_team_can_have_another_difficulty() {
        let mut page = Page::new(Column::Players);
        for (i, (cvar, _)) in EACH.into_iter().enumerate() {
            assert_eq!(page.cvars.get_i32(cvar), -1);
            for step in [4, 0] {
                page.choose_at(each(i)[1], step + 1);
                assert_eq!(page.cvars.get_i32(cvar), step as i32, "{cvar}");
            }
            page.choose_at(each(i)[1], 0);
            assert_eq!(page.cvars.get_i32(cvar), -1, "{cvar}");
        }
        assert_eq!(page.cvars.get_i32(DIFFICULTY), 0);
    }

    /// The page shows what the brain does, not numbers of its own.
    #[test]
    fn the_knob_of_auto_stands_where_the_brain_takes_it_from() {
        for level in 0..=ELITE as i32 {
            let s = Skill::level(level);
            assert_eq!(usual_skill("bot_skill_aim", level), (s.aim * 100.0).round());
            assert_eq!(
                usual_skill("bot_skill_tactics", level),
                (s.tactics * 100.0).round()
            );
        }
        let cvars = CVarRegistry::new_with_defaults();
        for (cvar, ..) in SKILLS {
            let up = (1..=ELITE as i32).all(|l| usual_skill(cvar, l) >= usual_skill(cvar, l - 1));
            assert!(up, "{cvar}");
        }
        let forward = SKILLS[6].0;
        assert_eq!(usual_skill(forward, 1), cvars.get_f32(forward));
    }

    #[test]
    fn a_skill_is_as_the_difficulty_says_until_somebody_sets_it() {
        let mut page = Page::new(Column::Skill);
        for (i, (cvar, ..)) in SKILLS.into_iter().enumerate().take(6) {
            let y = skill(i);
            assert_eq!(page.shows(cvar), AUTO);
            page.click(control(y), 0.999);
            assert_eq!(page.cvars.get_str(cvar), "100", "{cvar}");
            page.click(control(y), 0.0);
            assert_eq!(page.cvars.get_str(cvar), "0", "{cvar}");
            for (typed, value) in [
                ("62", "62"),
                ("250", "100"),
                ("auto", "-1"),
                ("5", "5"),
                ("", "-1"),
            ] {
                page.write(y, typed);
                assert_eq!(page.cvars.get_str(cvar), value, "{cvar} {typed}");
            }
            // The empty field says what counts once it is left.
            page.click(AUTO_AT, 0.5);
            page.key(Key::Tab, Modifiers::NONE);
            assert_eq!(page.shows(cvar), AUTO);
        }
    }

    #[test]
    fn how_forward_they_are_does_not_hang_on_the_difficulty() {
        let mut page = Page::new(Column::Skill);
        let (cvar, y) = (SKILLS[6].0, skill(6));
        assert_eq!(page.shows(cvar), "50");
        for (typed, value) in [("62", "62"), ("auto", "62"), ("", "62"), ("250", "100")] {
            page.write(y, typed);
            assert_eq!(page.cvars.get_str(cvar), value, "{typed}");
        }
    }

    #[test]
    fn one_button_sets_all_skills_back() {
        let mut page = Page::new(Column::Skill);
        for i in [0, 3, 6] {
            page.click(control(skill(i)), 0.5);
        }
        page.cvars.set(DIFFICULTY, "3");
        page.click(BACK_AT, 0.5);
        for (cvar, ..) in SKILLS {
            let cvar = page.cvars.get(cvar).unwrap();
            assert_eq!(cvar.value, cvar.default_value);
        }
        assert_eq!(page.cvars.get_i32(DIFFICULTY), 3);
    }

    #[test]
    fn the_classic_brain_has_no_skills() {
        let mut page = Page::new(Column::Skill);
        page.cvars.set(BRAIN, "0");
        page.frame(Vec::new());
        for (i, (cvar, ..)) in SKILLS.into_iter().enumerate() {
            let before = page.cvars.get_str(cvar).to_string();
            page.click(control(skill(i)), 0.9);
            page.write(skill(i), "50");
            assert_eq!(page.cvars.get_str(cvar), before);
        }
    }

    /// Every control is reached with TAB and moved with the keys.
    #[test]
    fn the_keyboard_reaches_everything() {
        for column in [Column::Players, Column::Skill] {
            let mut page = Page::new(column);
            // The button is off while there is nothing to set back.
            page.cvars.set(SKILLS[0].0, "10");
            page.frame(Vec::new());
            let ids = column.controls();
            let first = ids.iter().position(|id| page.focus.has(id)).unwrap();
            for id in &ids[first + 1..] {
                page.key(Key::Tab, Modifiers::NONE);
                assert!(page.focus.has(id), "{id}");
            }
            // And all the way back.
            for id in ids.iter().rev().skip(1) {
                page.key(Key::Tab, Modifiers::SHIFT);
                assert!(page.focus.has(id), "{id}");
            }
        }
        let mut page = Page::new(Column::Players);
        page.key(Key::Space, Modifiers::NONE);
        assert_eq!(page.cvars.get_i32(QUOTA), 0);
        page.key(Key::Space, Modifiers::NONE);
        page.key(Key::Tab, Modifiers::NONE);
        page.key(Key::End, Modifiers::NONE);
        assert_eq!(page.cvars.get_i32(QUOTA), 31);
    }

    #[test]
    fn the_settings_are_in_the_file_of_the_next_start() {
        let fresh = || {
            let mut cvars = game();
            remember(&mut cvars);
            cvars
        };
        let mut cvars = fresh();
        for (i, name) in self::cvars().enumerate() {
            let value = match name {
                TEAM => "ct".to_string(),
                RADIO => "off".to_string(),
                PREFIX => "My bot".to_string(),
                _ => (i % 2).to_string(),
            };
            cvars.set(name, value);
        }
        let file = cvars.serialize_config();
        let mut next = fresh();
        let _ = next.execute_file("config.cfg", &file);
        for name in self::cvars() {
            assert_eq!(next.get_str(name), cvars.get_str(name), "{name}");
        }
    }
}
