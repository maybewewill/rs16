//! "New game" (`CCreateMultiplayerGameDialog` of GameUI.dll, 0x1001e9b0): the page "Server", the
//! page "Game" with `settings.scr`, and our two pages of the bots. The check box "Enable Steam
//! Networking" is left out: our server has nothing to do with Steam.
//!
//! The controls write into a [`CVarRegistry`] of the dialog; the game gets it with "Start"
//! (0x1001f090).

use std::cell::RefCell;
use std::collections::BTreeMap;

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::TextAlignment;
use cs_assets::vgui_scripts::{ScrOption, ScrOptionKind, SettingsScript};
use cs_cvar::{CVarFlags, CVarRegistry, EngineAction};
use cs_vfs::Vfs;
use egui::{Rect, Sense, Vec2};

use super::bot_page::{self, BotPage, Column};
use super::draft::Draft;
use super::main_menu::MainMenuRenderCtx;
use super::options::canvas;
use super::screens::menu_windows::{MenuWindow, has_keys};
use super::script_list::{ScriptList, write_numbers};
use super::vgui2::{
    ComboRows, PROPERTY_BUTTONS, PropertyPlaces, TAB_WIDTH, TrackerCtx, TrackerForm, VguiRuntime,
    WindowFocus, draw_property_sheet, draw_tracker_button_rect, draw_tracker_window, localized,
    moved_window,
};
use crate::ui::SizedArea;

const SERVER_PAGE: &str = "resource/CreateMultiplayerGameServerPage.res";
const GAME_PAGE: &str = "resource/CreateMultiplayerGameGameplayPage.res";
const MAX_PLAYERS: &str = "maxplayers";
/// Where the column of the bots begins on its page.
const BOTS_X: f32 = 28.0;
/// The rows of the list of maps that are seen at once.
const MAP_ROWS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Server,
    Game,
    Bots,
    Skill,
}

const TABS: [(Tab, &str, &str); 4] = [
    (Tab::Server, "#GameUI_Server", "Server"),
    (Tab::Game, "#GameUI_Game", "Game"),
    (Tab::Bots, "Bots", "Bots"),
    (Tab::Skill, "Bot skill", "Bot skill"),
];

/// What "Game" lists in a game folder without `settings.scr`.
const USUAL_SETTINGS: [(&str, &str); 7] = [
    ("hostname", "Server Name"),
    ("mp_startmoney", "Starting Money"),
    ("mp_freezetime", "Freeze Time"),
    ("mp_roundtime", "Time Per Round"),
    ("mp_buytime", "Buy Time"),
    ("mp_timelimit", "Time Per Map"),
    ("mp_friendlyfire", "Friendly fire"),
];

/// Pick a real mounted classic `de_*` / `cs_*` map for `< Random Map >`, falling back to `de_dust2`.
pub fn pick_random_classic_map(available_maps: &[String], seed: u64) -> String {
    let classic = |map: &&String| {
        let map = map.to_ascii_lowercase();
        map.starts_with("de_") || map.starts_with("cs_")
    };
    let classics: Vec<&String> = available_maps.iter().filter(classic).collect();
    if !classics.is_empty() {
        return classics[(seed as usize) % classics.len()].clone();
    }
    if !available_maps.is_empty() {
        return available_maps[(seed as usize) % available_maps.len()].clone();
    }
    "de_dust2".to_string()
}

/// The maps to choose from (0x100210a0): those of the game's own folder and what it has downloaded,
/// without its training map. What lies in `valve` is Half-Life's.
fn maps_of_the_game(vfs: Option<&Vfs>, maps: &[String]) -> Vec<String> {
    let of_half_life = |map: &str| {
        let vfs = vfs.filter(|vfs| vfs.game_dir() != "valve")?;
        let file = vfs.resolve(&format!("maps/{map}.bsp"))?;
        let folder = file.parent()?.parent()?.file_name()?;
        Some(
            folder
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("valve"),
        )
    };
    let own = |map: &&String| !map.contains("tr_1") && of_half_life(map) != Some(true);
    maps.iter().filter(own).cloned().collect()
}

/// What the page "Game" shows first (0x1001f910). The original keeps the last choices in
/// `settings.scr` and never asks the game; here `last` has those since the program began.
fn first_value(option: &ScrOption, last: &Values, player: &str) -> String {
    if option.cvar == "hostname" {
        let name: String = player.chars().filter(char::is_ascii).collect();
        let name = Some(name.trim_end_matches(' ')).filter(|name| !name.is_empty());
        return format!("{}'s Server", name.unwrap_or("Someone"));
    }
    if let Some(value) = last.get(&option.cvar) {
        return match &option.kind {
            ScrOptionKind::Number { .. } => without_zeros(value),
            _ => value.clone(),
        };
    }
    match &option.kind {
        ScrOptionKind::Number { .. } => without_zeros(&option.default),
        // The number of the row.
        ScrOptionKind::List(rows) => {
            let at = option.default.trim().parse::<f32>().unwrap_or(0.0) as usize;
            rows.get(at)
                .map_or(String::new(), |(_, value)| value.clone())
        }
        ScrOptionKind::Bool | ScrOptionKind::String => option.default.clone(),
    }
}

fn without_zeros(number: &str) -> String {
    (number.trim().parse::<f32>()).map_or_else(|_| number.to_string(), |n| n.to_string())
}

type Values = BTreeMap<String, String>;

/// The dialog while it is open.
struct Open {
    draft: Draft,
    options: Vec<ScrOption>,
    focus: WindowFocus,
    list: ScriptList,
    maps: Vec<String>,
    /// The number of the chosen map; the first is "< Random Map >".
    map: usize,
    bots: BotPage,
}

impl Open {
    fn new(
        game: &CVarRegistry,
        script: Option<&SettingsScript>,
        maps: Vec<String>,
        last: &Values,
    ) -> Self {
        let options: Vec<ScrOption> = script.map_or_else(
            || {
                let option = |(cvar, prompt): (&str, &str)| ScrOption {
                    cvar: cvar.to_string(),
                    prompt: prompt.to_string(),
                    kind: ScrOptionKind::String,
                    default: String::new(),
                };
                USUAL_SETTINGS.map(option).into()
            },
            |script| script.options.clone(),
        );
        let names = options.iter().map(|option| option.cvar.as_str());
        let names = names.chain(bot_page::cvars());
        let mut draft = Draft::new(game, names);
        for option in script.map_or(&[][..], |script| &script.options) {
            let value = first_value(option, last, game.get_str("name"));
            let (cvars, name) = (&mut draft.cvars, option.cvar.as_str());
            if cvars.get(name).is_none() {
                cvars.register(name, &value, CVarFlags::NONE, "");
            }
            cvars.set(name, value);
        }
        Self {
            draft,
            options,
            focus: WindowFocus::default(),
            list: ScriptList::default(),
            maps,
            map: 0,
            bots: BotPage::default(),
        }
    }

    /// The game gets what has changed.
    fn give(&mut self, game: &mut CVarRegistry) {
        write_numbers(&self.options, &mut self.draft.cvars);
        self.draft.give(game, |_| true);
        // This one is a command of the game.
        if self.options.iter().any(|option| option.cvar == MAX_PLAYERS) {
            let count = self.draft.cvars.get_f32(MAX_PLAYERS);
            game.set_max_players(count.clamp(1.0, 32.0) as u8);
        }
    }

    fn values(&self) -> Values {
        let value = |name: &String| self.draft.cvars.get_str(name).to_string();
        let names = self.options.iter().map(|option| option.cvar.clone());
        names.map(|name| (name.clone(), value(&name))).collect()
    }

    /// `CCreateMultiplayerGameServerPage` (0x100201a0). Its file hides the controls of the bots.
    fn show_server(&mut self, ui: &mut egui::Ui, rt: &mut VguiRuntime, form: &TrackerForm<'_>) {
        let at = [28.0, 28.0, 38.0, 24.0];
        form.label(ui, rt, "Label1", "#Cstrike_Listen_MapName", at);
        let random = localized(form.loc, "#GameUI_RandomMap", "< Random Map >");
        let items: Vec<String> = [random]
            .into_iter()
            .chain(self.maps.iter().cloned())
            .collect();
        self.map = self.map.min(items.len() - 1);
        let rows = ComboRows::new(&items, MAP_ROWS);
        let at = [66.0, 28.0, 174.0, 24.0];
        form.combo(ui, rt, "MapList", at, &rows, &mut self.map);
    }

    fn show_bots(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        column: Column,
    ) {
        let (on, cvars) = (&mut canvas(ui, rt, form), &mut self.draft.cvars);
        let says = "Computer players join your game.";
        self.bots.show(on, cvars, &[(column, BOTS_X)], says);
    }
}

/// The window and what it keeps while it is closed.
#[derive(Default)]
pub struct NewGameUi {
    tab: Tab,
    drag: Vec2,
    now: Option<Open>,
    /// What the page "Game" had when a game was started last.
    last: Values,
    #[cfg(test)]
    places: Vec<Rect>,
    /// How many random maps have been drawn.
    draws: u64,
}

impl NewGameUi {
    pub fn show_bots_tab(&mut self) {
        self.tab = Tab::Bots;
    }

    pub fn show_bot_skill_tab(&mut self) {
        self.tab = Tab::Skill;
    }

    /// Gives the map to begin with once "Start" was pressed.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        rt: &mut VguiRuntime,
        open: &mut bool,
        game: &mut CVarRegistry,
        m: &MainMenuRenderCtx<'_>,
        loc: Option<&LocalizationTable>,
        script: Option<&SettingsScript>,
    ) -> Option<EngineAction> {
        if !*open {
            self.now = None;
            return None;
        }
        let fresh = self.now.is_none();
        let mut now = (self.now.take()).unwrap_or_else(|| {
            Open::new(
                game,
                script,
                maps_of_the_game(m.vfs, m.available_maps),
                &self.last,
            )
        });
        if let Some(vfs) = m.vfs {
            rt.load_res(vfs, SERVER_PAGE);
            rt.load_res(vfs, GAME_PAGE);
        }

        let screen = ctx.content_rect();
        let focus = RefCell::new(std::mem::take(&mut now.focus));
        let tc = TrackerCtx {
            ctx,
            vfs: m.vfs,
            palette: m.palette,
            screen_h: screen.height().round().max(480.0) as u32,
            scale: (screen.height() / 720.0).max(1.0),
            focus: Some(&focus),
        };
        let active = TABS.iter().position(|(tab, ..)| *tab == self.tab);
        let active = active.unwrap_or(0);
        {
            let mut focus = focus.borrow_mut();
            // The key that opened the dialog is not one for it.
            focus.sleep(fresh || !has_keys(ctx, MenuWindow::NewGame));
            focus.begin(ctx, (TABS.len(), active), &PROPERTY_BUTTONS[..2]);
        }
        let size = Vec2::new(tc.t(448.0), tc.t(460.0));
        let middle = screen.min + ((screen.size() - size) * 0.5).floor();
        let window = moved_window(screen, Rect::from_min_size(middle, size), &mut self.drag);

        let (mut closed, mut started) = (false, false);
        let title = localized(loc, "#GameUI_CreateServer", "Create Server");
        egui::Area::new(egui::Id::unique("cs16_vgui_new_game"))
            .order(egui::Order::Foreground)
            .fixed_pos(window.min)
            .show_sized(ctx, window.size(), |ui| {
                ui.allocate_exact_size(window.size(), Sense::hover());
                let events = draw_tracker_window(ui, rt, &tc, window, &title, m.steam_icon);
                self.drag += events.dragged;
                closed = events.closed;
                let places = PropertyPlaces::new(rt, &tc, window);
                let tabs = TABS.map(|(_, token, name)| localized(loc, token, name));
                let sheet = places.sheet;
                let sheet = draw_property_sheet(ui, rt, &tc, sheet, &tabs, Some(active), TAB_WIDTH);
                let page = sheet.rect;
                #[cfg(test)]
                {
                    self.places = vec![page, places.button(1), places.button(0)];
                }
                match self.tab {
                    Tab::Server => {
                        let form = TrackerForm::new(rt, &tc, loc, SERVER_PAGE, page);
                        now.show_server(ui, rt, &form);
                    }
                    Tab::Game => {
                        let form = TrackerForm::new(rt, &tc, loc, GAME_PAGE, page);
                        let place = form.rect("GameOptions", [10.0, 10.0, 420.0, 325.0]);
                        let (cvars, options) = (&mut now.draft.cvars, &now.options);
                        now.list.show(ui, rt, &tc, cvars, options, place, loc);
                    }
                    Tab::Bots | Tab::Skill => {
                        let form = TrackerForm::new(rt, &tc, loc, "", page);
                        let skill = self.tab == Tab::Skill;
                        let column = if skill {
                            Column::Skill
                        } else {
                            Column::Players
                        };
                        now.show_bots(ui, rt, &form, column);
                    }
                }
                if let Some(at) = sheet.turned {
                    self.tab = TABS[at].0;
                }

                let west = TextAlignment::West;
                let text = localized(loc, "#GameUI_Start", "Start");
                let place = places.button(1);
                started =
                    draw_tracker_button_rect(ui, rt, &tc, "OK", place, &text, west, false, true)
                        .clicked();
                let text = localized(loc, "#PropertyDialog_Cancel", "Cancel");
                let place = places.button(0);
                closed |= draw_tracker_button_rect(
                    ui, rt, &tc, "Cancel", place, &text, west, false, true,
                )
                .clicked();
            });
        focus.borrow_mut().end(ctx);
        let mut focus = focus.into_inner();
        if let Some(at) = focus.take_turn() {
            self.tab = TABS[at.min(TABS.len() - 1)].0;
        }
        now.focus = focus;

        let action = started.then(|| {
            now.give(game);
            self.last = now.values();
            let chosen = now.map.checked_sub(1);
            EngineAction::LoadMap(match chosen.and_then(|at| now.maps.get(at)) {
                Some(map) => map.clone(),
                None => {
                    self.draws = self.draws.wrapping_add(1);
                    let time = ctx.input(|i| (i.time * 1000.0) as u64);
                    pick_random_classic_map(&now.maps, time.wrapping_add(self.draws))
                }
            })
        });
        *open = !closed && !started;
        self.now = open.then_some(now);
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, Pos2};

    /// The dialog on a screen of 1280x720, where a length of the layout is a pixel.
    struct Dialog {
        ctx: egui::Context,
        rt: VguiRuntime,
        ui: NewGameUi,
        open: bool,
        game: CVarRegistry,
        started: Option<EngineAction>,
    }

    impl Dialog {
        fn open(tab: Tab, game: CVarRegistry) -> Self {
            let ui = NewGameUi {
                tab,
                ..Default::default()
            };
            let mut dialog = Self {
                ctx: egui::Context::default(),
                rt: VguiRuntime::new(),
                ui,
                open: true,
                game,
                started: None,
            };
            dialog.frame(Vec::new());
            dialog.frame(Vec::new());
            dialog
        }

        fn frame(&mut self, events: Vec<Event>) {
            let maps = ["cs_office", "de_dust2"].map(String::from);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = self.ctx.run_ui(raw, |ui| {
                let m = MainMenuRenderCtx {
                    loading: false,
                    vfs: None,
                    loc: None,
                    available_maps: &maps,
                    in_game: false,
                    background: None,
                    steam_icon: None,
                    palette: cs_assets::scheme::VguiColors::default().into(),
                    has_keys: false,
                };
                let (rt, open, game) = (&mut self.rt, &mut self.open, &mut self.game);
                let started = (self.ui).show(ui.ctx(), rt, open, game, &m, None, None);
                self.started = self.started.take().or(started);
            });
            out.textures_delta.clear();
        }

        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }

        fn click_at(&mut self, pos: Pos2) {
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }

        /// A click at a place of the page.
        fn click(&mut self, x: f32, y: f32) {
            self.click_at(self.ui.places[0].min + Vec2::new(x, y));
        }

        fn start(&mut self) {
            self.click_at(self.ui.places[1].center());
        }

        fn has(&self, id: &str) -> bool {
            self.ui.now.as_ref().is_some_and(|now| now.focus.has(id))
        }
    }

    /// A game with bots; there are none by default.
    fn with_bots() -> CVarRegistry {
        let mut game = CVarRegistry::new_with_defaults();
        game.set("bot_quota", "9");
        game
    }

    #[test]
    fn the_maps_of_half_life_are_not_offered() {
        let root = std::env::temp_dir().join(format!("cs16-new-game-{}", std::process::id()));
        for map in [
            "valve/maps/crossfire",
            "cstrike/maps/de_aztec",
            "cstrike/maps/tr_1",
        ] {
            let file = root.join(format!("{map}.bsp"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"map").unwrap();
        }
        let vfs = Vfs::open(&root, cs_vfs::VfsConfig::default());
        let maps = vfs.as_ref().map(Vfs::list_maps).unwrap_or_default();
        let own = maps_of_the_game(vfs.as_ref().ok(), &maps);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(maps, ["crossfire", "de_aztec", "tr_1"]);
        assert_eq!(own, ["de_aztec"]);
        assert_eq!(maps_of_the_game(None, &maps), ["crossfire", "de_aztec"]);
    }

    /// The page "Game" starts from the file and not from the game, and then from the last choice.
    #[test]
    fn the_settings_of_a_server_come_from_the_file() {
        let option = |cvar: &str, default: &str, kind| ScrOption {
            cvar: cvar.into(),
            prompt: String::new(),
            default: default.into(),
            kind,
        };
        let number = ScrOptionKind::Number {
            min: 0.0,
            max: -1.0,
        };
        let cameras = ["Anyone", "Team", "Me"].iter().zip(["0", "1", "2"]);
        let cameras = cameras.map(|(name, value)| (name.to_string(), value.to_string()));
        let cameras = ScrOptionKind::List(cameras.collect());
        let script = SettingsScript {
            options: vec![
                option("hostname", "Old", ScrOptionKind::String),
                option("maxplayers", "12.000000", number.clone()),
                option("mp_timelimit", "20.500000", number),
                option("mp_forcecamera", "2", cameras),
            ],
            ..Default::default()
        };
        let mut game = CVarRegistry::new_with_defaults();
        game.set("name", "Zo\u{eb}  ");
        game.set("mp_timelimit", "45");
        let mut open = Open::new(&game, Some(&script), Vec::new(), &Values::new());
        let shown = |open: &Open| {
            let cvars = ["hostname", "maxplayers", "mp_timelimit", "mp_forcecamera"];
            cvars.map(|cvar| open.draft.cvars.get_str(cvar).to_string())
        };
        assert_eq!(shown(&open), ["Zo's Server", "12", "20.5", "2"]);

        open.draft.cvars.set("maxplayers", "7");
        open.give(&mut game);
        assert_eq!(game.get_str("mp_timelimit"), "20.500000");
        assert_eq!(game.get_str("hostname"), "Zo's Server");
        assert_eq!(game.max_players(), Some(7));
        let again = Open::new(&game, Some(&script), Vec::new(), &open.values());
        assert_eq!(shown(&again), ["Zo's Server", "7", "20.5", "2"]);
    }

    #[test]
    fn a_random_map_is_a_classic_one_of_the_folder() {
        let maps = ["fy_pool_day", "de_inferno", "cs_office", "de_dust2"].map(String::from);
        assert_eq!(pick_random_classic_map(&maps, 0), "de_inferno");
        assert_eq!(pick_random_classic_map(&maps, 1), "cs_office");
        assert_eq!(pick_random_classic_map(&maps, 2), "de_dust2");
        assert_eq!(pick_random_classic_map(&maps[..1], 5), "fy_pool_day");
        assert_eq!(pick_random_classic_map(&[], 0), "de_dust2");
    }

    /// The list of maps has the keyboard when the dialog opens, and DOWN chooses the next map in it.
    #[test]
    fn the_keys_choose_a_map_and_start_the_game() {
        let mut dialog = Dialog::open(Tab::Server, CVarRegistry::new_with_defaults());
        assert!(dialog.has("MapList"));
        for id in ["OK", "Cancel"] {
            dialog.key(Key::Tab);
            assert!(dialog.has(id), "{id}");
        }
        dialog.key(Key::Tab);
        assert!(dialog.ui.now.as_ref().unwrap().focus.tab_has());
        dialog.key(Key::ArrowRight);
        dialog.frame(Vec::new());
        assert_eq!(dialog.ui.tab, Tab::Game);
        dialog.key(Key::ArrowLeft);
        dialog.frame(Vec::new());
        assert_eq!(dialog.ui.tab, Tab::Server);

        // The second of the two maps.
        dialog.ui.now.as_mut().unwrap().map = 2;
        dialog.key(Key::Enter);
        dialog.frame(Vec::new());
        assert!(!dialog.open, "ENTER presses Start from everywhere");
        let map = Some(EngineAction::LoadMap("de_dust2".into()));
        assert_eq!(dialog.started, map);
    }

    #[test]
    fn the_first_row_of_the_maps_draws_one() {
        let mut dialog = Dialog::open(Tab::Server, CVarRegistry::new_with_defaults());
        dialog.start();
        let Some(EngineAction::LoadMap(map)) = &dialog.started else {
            panic!("no game was started");
        };
        assert!(["cs_office", "de_dust2"].contains(&map.as_str()));
    }

    /// The page has the list of the maps and nothing else: no bots, which its file hides
    /// (`visible 0`), and no "Enable Steam Networking".
    #[test]
    fn the_server_page_has_only_the_maps() {
        const STEAM: &str = "sv_use_steam_networking";
        let mut dialog = Dialog::open(Tab::Server, with_bots());
        for y in (72..240).step_by(8) {
            for x in [30.0, 130.0, 230.0, 330.0] {
                dialog.click(x, y as f32);
            }
        }
        let now = dialog.ui.now.as_ref().unwrap();
        for name in bot_page::cvars().chain([STEAM]) {
            assert_eq!(now.draft.cvars.get_str(name), dialog.game.get_str(name));
        }
        assert_eq!(dialog.ui.tab, Tab::Server);
        // Files of older versions still have the setting, and nobody complains.
        let lines = dialog.game.log_lines().len();
        let _ = dialog
            .game
            .execute_file("config.cfg", "sv_use_steam_networking \"0\"\n");
        assert_eq!(dialog.game.get_str(STEAM), "0");
        assert_eq!(dialog.game.log_lines().len(), lines);
    }

    /// The bots of the dialog are those of the game after "Start", and not before.
    #[test]
    fn the_bots_go_into_the_game_at_start() {
        let mut dialog = Dialog::open(Tab::Bots, with_bots());
        // "Shotguns", and "Allow loners".
        dialog.click(BOTS_X + 240.0, 209.0);
        dialog.click(BOTS_X + 10.0, 338.0);
        for name in ["bot_allow_shotguns", "bot_allow_rogues"] {
            assert_eq!(dialog.game.get_str(name), "1", "{name}");
        }
        dialog.start();
        for name in ["bot_allow_shotguns", "bot_allow_rogues"] {
            assert_eq!(dialog.game.get_str(name), "0", "{name}");
        }
        assert_eq!(dialog.game.get_str("bot_allow_pistols"), "1");
        assert_eq!(dialog.game.get_i32("bot_quota"), 9);
    }

    #[test]
    fn a_game_without_bots_keeps_their_settings() {
        let mut game = with_bots();
        let kept = [
            ("bot_quota", "11"),
            ("bot_difficulty", "4"),
            ("bot_prefix", "[BOT]"),
            ("bot_join_team", "ct"),
            ("bot_chatter", "radio"),
            ("bot_allow_shotguns", "0"),
            ("bot_allow_shield", "0"),
        ];
        for (name, value) in kept {
            game.set(name, value);
        }
        let mut dialog = Dialog::open(Tab::Skill, game);
        dialog.start();
        for (name, value) in kept {
            assert_eq!(dialog.game.get_str(name), value, "{name}");
        }

        let mut dialog = Dialog::open(Tab::Bots, dialog.game);
        dialog.click(BOTS_X + 10.0, 18.0);
        dialog.start();
        assert_eq!(dialog.game.get_i32("bot_quota"), 0);
        for (name, value) in &kept[1..] {
            assert_eq!(dialog.game.get_str(name), *value, "{name}");
        }
    }

    #[test]
    fn cancel_leaves_the_settings_of_the_game() {
        let mut dialog = Dialog::open(Tab::Bots, with_bots());
        dialog.click(BOTS_X + 10.0, 338.0);
        dialog.click(BOTS_X + 10.0, 18.0);
        dialog.click_at(dialog.ui.places[2].center());
        assert!(!dialog.open && dialog.started.is_none());
        assert_eq!(dialog.game.get_str("bot_allow_rogues"), "1");
        assert_eq!(dialog.game.get_i32("bot_quota"), 9);
        // The next one begins with what the game has.
        dialog.open = true;
        dialog.frame(Vec::new());
        let now = dialog.ui.now.as_ref().unwrap();
        for (name, value) in [("bot_allow_rogues", "1"), ("bot_quota", "9")] {
            assert_eq!(now.draft.cvars.get_str(name), value, "{name}");
        }
    }
}
