//! `.res`-driven CS 1.6 Spectator letterbox & bottom control bar
//! (`Resource/UI/Spectator.res`, `BottomSpectator.res`, `spectatormenu.txt`, `ClientScheme.res`).

use crate::ui::vgui2::fallback_text::{FontSpec, HintedText};
use std::collections::BTreeMap;

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::TextAlignment;
use cs_assets::vgui_scripts::{CommandMenuTree, TitlesTable};
use cs_clientcore::hud::{HudState, HudTextEntry, HudTextSource};
use cs_cvar::{CVarRegistry, EngineAction};
use cs_vfs::Vfs;
use egui::{Color32, Pos2, Rect, Stroke, Vec2};

use crate::ui::SizedArea;
use crate::ui::hud::HudSprites;
use crate::ui::hud_color::{AMBER, HudColor, Shades};
use crate::ui::vgui2::font_atlas::VguiTextDrawOpts;
use crate::ui::vgui2::runtime::{VguiRuntime, scheme_color_or};

use super::spectator_menu::{Control, Entry, SpectatorMenu};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpectatorMode {
    None = 0,
    ChaseLocked = 1,
    #[default]
    ChaseFree = 2,
    FreeLook = 3,
    FirstPerson = 4,
    MapOverviewFree = 5,
    MapOverviewChase = 6,
}

impl SpectatorMode {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::ChaseLocked, "Locked Chase Cam"),
        (Self::ChaseFree, "Free Chase Cam"),
        (Self::FreeLook, "Free Look"),
        (Self::FirstPerson, "First Person"),
        (Self::MapOverviewFree, "Free Overview Map"),
        (Self::MapOverviewChase, "Chase Overview Map"),
    ];

    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::ChaseLocked,
            2 => Self::ChaseFree,
            3 => Self::FreeLook,
            4 => Self::FirstPerson,
            5 => Self::MapOverviewFree,
            6 => Self::MapOverviewChase,
            _ => Self::ChaseFree,
        }
    }

    pub fn label(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(m, _)| *m == self)
            .map_or("Free Chase Cam", |(_, l)| *l)
    }

    /// `titles.txt` token of the camera mode (`OBS_*`, retail `CHudSpectator` /
    /// `CSpectatorGUI` mode text), localized through `cstrike_english.txt`.
    pub fn obs_token(self) -> &'static str {
        match self {
            Self::None => "#OBS_NONE",
            Self::ChaseLocked => "#OBS_CHASE_LOCKED",
            Self::ChaseFree => "#OBS_CHASE_FREE",
            Self::FreeLook => "#OBS_ROAMING",
            Self::FirstPerson => "#OBS_IN_EYE",
            Self::MapOverviewFree => "#OBS_MAP_FREE",
            Self::MapOverviewChase => "#OBS_MAP_CHASE",
        }
    }
}

/// Resolve a `#Token` through the localization table and `titles.txt`, falling back to `fallback`.
fn spec_loc(
    loc: Option<&LocalizationTable>,
    titles: Option<&TitlesTable>,
    token: &str,
    fallback: &str,
) -> String {
    if let Some(l) = loc {
        let r = l.resolve_with_titles(token, titles);
        if !r.is_empty() && !r.starts_with('#') {
            return r.to_string();
        }
    }
    if let Some(t) = titles
        && let Some(entry) = token.strip_prefix('#').and_then(|k| t.get(k))
        && !entry.text.is_empty()
        && !entry.text.starts_with('#')
    {
        return entry.text.clone();
    }
    fallback.to_string()
}

/// `extrainfo` text of the top bar (client.dll `CSpectatorGUI::Update`, 0x100b0da0): the localized
/// `#Spec_Map` string (`"Map: %s1"` in `valve_english.txt`) constructed with the map name.
pub fn spectator_map_label(
    loc: Option<&LocalizationTable>,
    titles: Option<&TitlesTable>,
    map_name: &str,
) -> String {
    if map_name.is_empty() {
        return String::new();
    }
    let fmt = spec_loc(loc, titles, "#Spec_Map", "");
    let fmt = if fmt.contains("%s1") {
        fmt
    } else {
        "Map: %s1".to_string()
    };
    fmt.replace("%s1", map_name)
}

/// The watched player as the bottom bar shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpectatorTarget {
    pub name: String,
    pub health: i32,
    /// 1 Terrorist, 2 Counter-Terrorist.
    pub team_id: u8,
}

impl SpectatorTarget {
    /// The player in slot `slot` (from 1) with the health of the last `SpecHealth2` about them.
    pub fn from_hud(hud: &HudState, names: &BTreeMap<u8, String>, slot: u8) -> Option<Self> {
        let name = names.get(&slot.checked_sub(1)?).filter(|n| !n.is_empty())?;
        let score = hud.players.get(&slot);
        let team_id = score.map_or(0, |p| p.team_number());
        let health = match hud.spec_health {
            Some((health, target)) if target == 0 || target == slot => i32::from(health),
            _ => {
                let seen = hud.seen_health.get(&slot);
                seen.or(hud.player_health.get(&slot)).copied().unwrap_or(0)
            }
        };
        Some(Self {
            name: name.clone(),
            health,
            team_id,
        })
    }
}

/// Text of the bottom-bar `playerlabel` (client.dll 0x100b01f0): `#Spec_PlayerItem_Team` with
/// the health of a living player, else `#Spec_PlayerItem`.
pub fn spectator_bottom_label(
    loc: Option<&LocalizationTable>,
    target: Option<&SpectatorTarget>,
) -> String {
    let Some(target) = target.filter(|t| !t.name.is_empty()) else {
        return String::new();
    };
    let (token, stock) = if target.health > 0 {
        ("#Spec_PlayerItem_Team", "%s1 (%s2)")
    } else {
        ("#Spec_PlayerItem", "%s1")
    };
    let format = spec_loc(loc, None, token, stock);
    format
        .replace("%s2", &target.health.to_string())
        .replace("%s1", &target.name)
}

/// `GetClientColor`: the colour of a team's names in the bottom bar.
fn team_color(team_id: Option<u8>) -> Color32 {
    match team_id {
        Some(1) => Color32::from_rgb(255, 64, 64),
        Some(2) => Color32::from_rgb(153, 204, 255),
        Some(3) => Color32::from_rgb(255, 178, 0),
        Some(4) => Color32::from_rgb(153, 255, 153),
        _ => Color32::from_rgb(204, 204, 204),
    }
}

/// The players of the menu's list with their teams (client.dll `0x100b0ff0`): everybody alive but
/// the local player. The loop ends before the last slot of the server.
fn roster(
    hud: &HudState,
    names: &BTreeMap<u8, String>,
    local_slot: Option<u8>,
    max_clients: u8,
) -> Vec<(String, String)> {
    let line = |slot: u8| {
        let name = names.get(&(slot - 1)).filter(|n| !n.is_empty())?;
        let score = hud.players.get(&slot);
        let dead = score.is_some_and(|p| p.attrib & 1 != 0);
        let own = local_slot == Some(slot - 1);
        let team = score.map_or(String::new(), |p| p.team.clone());
        (!dead && !own).then(|| (name.clone(), team))
    };
    (1..max_clients).filter_map(line).collect()
}

/// The lines of the player list. The original has room for 127 characters of a command.
fn roster_entries(loc: Option<&LocalizationTable>, players: &[(String, String)]) -> Vec<Entry> {
    let line = |(name, team): &(String, String)| {
        let text = if team.is_empty() {
            spec_loc(loc, None, "#Spec_PlayerItem", "%s1")
        } else {
            let team = spec_loc(loc, None, &format!("#{team}"), team);
            spec_loc(loc, None, "#Spec_PlayerItem_Team", "%s1 (%s2)").replace("%s2", &team)
        };
        // A name must not end the command and begin another one.
        let plain = |c: &char| *c != '"' && !c.is_control();
        let who: String = name.chars().filter(plain).take(118).collect();
        Entry {
            text: text.replace("%s1", name),
            command: format!("follow \"{who}\""),
            ..Entry::default()
        }
    };
    players.iter().map(line).collect()
}

/// The places of the top bar's panels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TopBar {
    ct_label: Rect,
    ct_value: Rect,
    t_label: Rect,
    t_value: Rect,
    divider: Rect,
    timer_image: Rect,
    timer_label: Rect,
    extra: Rect,
}

impl TopBar {
    /// `Spectator.res` in whole pixels. `CCSSpectatorGUI` (client.dll 0x10034ae0) widens the
    /// scores and `extrainfo` to their text and moves everything beside them to the left.
    fn new(screen: Rect, score_width: f32, extra_width: f32) -> Self {
        let prop = |units: f32| (units * screen.height() / 480.0).floor();
        let place = |from_right: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_size(
                Pos2::new(screen.right() - prop(from_right), screen.top() + prop(y)),
                Vec2::new(prop(w), prop(h)),
            )
        };
        let widen = |r: Rect, by: f32| Rect::from_min_max(r.min - Vec2::new(by, 0.0), r.max);
        let left = |r: Rect, by: f32| r.translate(Vec2::new(-by, 0.0));
        let extra = place(56.0, 12.0, 44.0, 15.0);
        let by_extra = (extra_width - extra.width()).max(0.0);
        let value = |y| left(place(80.0, y, 10.0, 15.0), by_extra);
        let by_score = (score_width - value(12.0).width()).max(0.0);
        let label = |y| left(place(233.0, y, 150.0, 15.0), by_extra + by_score);
        let mut divider = left(place(64.0, 12.0, 1.0, 30.0), by_extra);
        divider.max.x = divider.min.x + prop(1.0).max(1.0);
        Self {
            ct_label: label(12.0),
            ct_value: widen(value(12.0), by_score),
            t_label: label(24.0),
            t_value: widen(value(24.0), by_score),
            divider,
            timer_image: left(place(56.0, 26.0, 12.0, 12.0), by_extra),
            timer_label: left(place(42.0, 24.0, 40.0, 15.0), by_extra),
            extra: widen(extra, by_extra),
        }
    }
}

/// `CSpectatorGUI`: both bars are 64 units high, cut to whole pixels.
fn dark_bars(screen: Rect) -> [Rect; 2] {
    let tall = (64.0 * screen.height() / 480.0).floor();
    [screen.top(), screen.bottom() - tall]
        .map(|y| Rect::from_min_size(Pos2::new(screen.left(), y), Vec2::new(screen.width(), tall)))
}

/// Both `dark` bars and the top one's texts: the scores of the two teams, the time and `extrainfo`.
fn paint_bars(
    painter: &egui::Painter,
    ctx: &egui::Context,
    runtime: &mut VguiRuntime,
    s: &SpectatorRenderCtx<'_>,
    dark: [Rect; 2],
    [ct_score, t_score, time, extra]: [&str; 4],
) {
    for bar in dark {
        painter.rect_filled(bar, 0.0, Color32::from_black_alpha(196));
    }
    let border = scheme_color_or(
        &runtime.client_scheme,
        "BorderBright",
        Color32::from_rgba_unmultiplied(188, 112, 0, 160),
    );
    let amber = scheme_color_or(
        &runtime.client_scheme,
        "ControlText",
        Color32::from_rgb(255, 176, 0),
    );
    let screen = ctx.content_rect();
    let screen_h = screen.height().round().max(480.0) as u32;
    let fonts = runtime.client_scheme.fonts.clone();
    let say = |token: &str, stock: &str| spec_loc(s.loc, s.titles, token, stock);
    let ct = say("#Cstrike_Spec_CT_Score", "Counter-Terrorists :");
    let t = say("#Cstrike_Spec_Ter_Score", "Terrorists :");
    let atlas = &mut runtime.font_atlas;
    let mut width = |text: &str| {
        let size = atlas.measure_text(ctx, s.vfs, &fonts, "client", "Default", screen_h, text);
        size.x
    };
    let score_width = width(ct_score).max(width(t_score));
    let bar = TopBar::new(screen, score_width, width(extra));
    for (rect, text, align) in [
        (bar.ct_label, ct.as_str(), TextAlignment::East),
        (bar.t_label, t.as_str(), TextAlignment::East),
        (bar.ct_value, ct_score, TextAlignment::West),
        (bar.t_value, t_score, TextAlignment::West),
        (bar.timer_label, time, TextAlignment::West),
        (bar.extra, extra, TextAlignment::West),
    ] {
        runtime.font_atlas.paint_text(
            painter,
            ctx,
            s.vfs,
            &fonts,
            "client",
            "Default",
            screen_h,
            rect,
            text,
            amber,
            VguiTextDrawOpts {
                align,
                process_hotkey: false,
                proportional_scale: false,
            },
        );
    }
    painter.rect_filled(bar.divider, 0.0, border);
    let image = bar.timer_image;
    if let Some(tex) = runtime.ensure_scaled_texture(ctx, s.vfs, "gfx/vgui/timer", image.size()) {
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(tex.id(), image, whole, Color32::WHITE);
    }
}

/// One player card in the HLTV-style CT/T spectator sidebar (`spec_hud_bars 1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecSidebarPlayer {
    pub player_id: u8,
    pub slot_key: u8,
    pub name: String,
    pub team: String,
    pub alive: bool,
    pub health: i32,
    pub money: Option<i32>,
    pub armor: Option<i16>,
    pub has_helmet: bool,
    pub has_defuser: bool,
    pub has_c4: bool,
    pub is_vip: bool,
    pub weapon: Option<String>,
    pub frags: i16,
    pub deaths: i16,
    pub observed: bool,
}

/// Build CT and Terrorist sidebar player entries from `HudState` and entity weapon models.
pub fn collect_spec_sidebar_players(
    hud: &HudState,
    names: &BTreeMap<u8, String>,
    player_weapons: &BTreeMap<u8, String>,
    observed_target: u8,
) -> Vec<SpecSidebarPlayer> {
    let mut ct = Vec::new();
    let mut t = Vec::new();
    for (&player_id, score) in &hud.players {
        let team = if score.team.eq_ignore_ascii_case("CT") {
            "CT"
        } else if score.team.eq_ignore_ascii_case("TERRORIST") {
            "TERRORIST"
        } else if !score.team.is_empty() {
            continue;
        } else if score.team_id == 2 {
            "CT"
        } else if score.team_id == 1 {
            "TERRORIST"
        } else {
            continue;
        };
        let slot0 = player_id.saturating_sub(1);
        let name = names
            .get(&slot0)
            .cloned()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("Player {player_id}"));
        let alive = (score.attrib & 1) == 0;
        let has_c4 = (score.attrib & 2) != 0;
        let is_vip = (score.attrib & 4) != 0;
        let observed = observed_target != 0 && observed_target == player_id;
        let health = if !alive {
            0
        } else if let Some(&hp) = hud.player_health.get(&player_id) {
            hp.max(0)
        } else if observed && let Some((hp, _)) = hud.spec_health {
            i32::from(hp)
        } else {
            hud.seen_health.get(&player_id).copied().unwrap_or(100)
        };
        let money = hud.player_money.get(&player_id).copied();
        let (armor, has_helmet, has_defuser) = if observed {
            (
                (hud.armor > 0).then_some(hud.armor),
                hud.armor > 0 && hud.armor_type >= 1,
                (hud.item_status & 2) != 0,
            )
        } else {
            (None, false, false)
        };
        let weapon = player_weapons.get(&player_id).cloned();
        let entry = SpecSidebarPlayer {
            player_id,
            slot_key: 0,
            name,
            team: team.to_string(),
            alive,
            health,
            money,
            armor,
            has_helmet,
            has_defuser,
            has_c4,
            is_vip,
            weapon,
            frags: score.frags,
            deaths: score.deaths,
            observed,
        };
        if team == "CT" {
            ct.push(entry);
        } else {
            t.push(entry);
        }
    }
    let assign_keys = |list: &mut [SpecSidebarPlayer], start: usize| {
        for (idx, item) in list.iter_mut().enumerate() {
            let num = start + idx + 1;
            item.slot_key = if num == 10 { 0 } else { (num % 10) as u8 };
        }
    };
    let ct_len = ct.len();
    assign_keys(&mut ct, 0);
    assign_keys(&mut t, ct_len);
    ct.extend(t);
    ct
}

/// How a line between two rows of pixels looks: both rows are half covered by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineLook {
    /// Without anti-aliasing it fills one of the rows.
    #[default]
    Sharp,
    /// The full screen: the plain average.
    Average,
    /// A window: the driver averages the light, half of white is 188.
    Light,
}

/// The little picture (`spec_pip`): `InsetBox` (`0x100b0840`) draws the frame and toggles the
/// picture with a click.
#[derive(Debug, Clone, Copy)]
pub struct InsetBox {
    pub rect: Rect,
    pub line: LineLook,
}

impl InsetBox {
    fn paint(self, painter: &egui::Painter) {
        let Rect { min, max } = self.rect;
        // Behind the frame it is dark as a rule; there this is the average of the light within 4
        // levels.
        let (before, color) = match self.line {
            LineLook::Sharp => (0.0, Color32::WHITE),
            LineLook::Average => (1.0, Color32::from_rgba_premultiplied(128, 128, 128, 128)),
            LineLook::Light => (1.0, Color32::from_rgba_premultiplied(188, 188, 188, 230)),
        };
        for y in [min.y, max.y] {
            let line = Rect::from_min_max(Pos2::new(min.x, y - before), Pos2::new(max.x, y + 1.0));
            painter.rect_filled(line, 0.0, color);
        }
        for x in [min.x, max.x] {
            let line = Rect::from_min_max(Pos2::new(x - before, min.y), Pos2::new(x + 1.0, max.y));
            painter.rect_filled(line, 0.0, color);
        }
    }
}

#[derive(Default)]
pub struct SpectatorRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub titles: Option<&'a TitlesTable>,
    /// Current map (`Map: <name>` extra-info label at the top right).
    pub map_name: &'a str,
    pub ct_score: i16,
    pub t_score: i16,
    /// `None` while the bomb is planted: the clock beside the names stays, its text is empty.
    pub round_timer_secs: Option<u32>,
    /// The watched player (bottom bar).
    pub target: Option<SpectatorTarget>,
    /// Somebody is watched, also a player whose name has not come yet.
    pub watched: bool,
    /// The local player's money when they play for a team; shown instead of the map name.
    pub money: Option<i32>,
    /// How many people watch over HLTV; who only watches sees that instead of both.
    pub hltv_spectators: Option<i32>,
    pub sidebar_players: &'a [SpecSidebarPlayer],
    /// The team of the local player, for the colour of the HUD.
    pub local_team: Option<&'a str>,
    pub hud_sprites: Option<&'a HudSprites>,
    /// Skip the top/bottom letterbox bars (e.g. POV `.dem` playback with `spec_hud_bars 1`).
    pub suppress_letterbox: bool,
    /// The little picture, while it is shown.
    pub inset: Option<InsetBox>,
    /// Nothing lies over the open menu, so it has the keys and the mouse.
    pub menu_has_keys: bool,
    /// The scoreboard stays open (`togglescores`).
    pub scores_open: bool,
}

#[derive(Default)]
pub struct SpectatorVguiUi {
    /// The bottom bar is a menu.
    pub menu_visible: bool,
    pub mode: SpectatorMode,
    spec_menu_tree: Option<CommandMenuTree>,
    /// Retail `spectcammenu.txt` (view combo entries).
    cam_menu_tree: Option<CommandMenuTree>,
    /// `#Spec_Duck` was queued since the bars opened (client.dll `this + 320` of 0x100afc30).
    hinted: bool,
    /// The text of `extrainfo` in the top bar.
    extra_info: String,
    /// The bars are shown.
    open: bool,
    /// The bars were shown since the program started.
    shown: bool,
    /// The empty bars of `help_closed` are shown.
    left_over: bool,
    /// Mode and player of the last picture.
    watched: Option<(SpectatorMode, u8)>,
    /// `HudState::spectator_updates` and `HudState::hud_resets` at the last picture.
    messages: Option<(u32, u32)>,
    /// The bars are to be filled with the next picture.
    refill: bool,
    /// What the bars were filled with last.
    target: Option<SpectatorTarget>,
    menu: SpectatorMenu,
    /// `show` has painted the menu since it opened, and it did so in an earlier opening.
    menu_shown: bool,
    menu_known: bool,
    /// The boxes of the menu have the texts they are made with.
    menu_titled: bool,
    /// Name and team of the players in the list, until `show` has made its lines.
    players: Option<Vec<(String, String)>>,
    /// The bars were filled: the boxes of the menu get their texts.
    filled: bool,
}

fn in_a_team(hud: &HudState, local_slot: Option<u8>) -> bool {
    local_slot
        .and_then(|slot| hud.players.get(&(slot + 1)))
        .is_some_and(|p| matches!(p.team.as_str(), "CT" | "TERRORIST"))
}

/// Queues `#Spec_Duck`, which a player of a team never sees (client.dll 0x10036fd0). It starts at
/// the time of the last picture: in a demo that begins with a watched player it is over at once.
fn queue_menu_hint(hud: &mut HudState, local_slot: Option<u8>, last_picture: f64) {
    if !in_a_team(hud, local_slot) {
        hud.hud_texts.push_back(HudTextEntry {
            text: "#Spec_Duck".into(),
            args: Vec::new(),
            style: 1,
            source: HudTextSource::ClientHint,
            received_at: last_picture,
        });
    }
}

impl SpectatorVguiUi {
    /// Writes the watched player into the bars; the first time somebody is watched the hint how to
    /// open the menu comes too, known name or not (client.dll 0x100abae0 and 0x100b0da0). The free
    /// look watches nobody and writes nothing: the player before stays in the bar.
    fn fill(
        &mut self,
        hud: &mut HudState,
        names: &BTreeMap<u8, String>,
        observed: u8,
        local_slot: Option<u8>,
        reset: bool,
    ) {
        if observed == 0 || self.mode == SpectatorMode::FreeLook {
            return;
        }
        self.target = SpectatorTarget::from_hud(hud, names, observed);
        self.filled = true;
        if !self.menu_visible && !self.hinted {
            self.hinted = true;
            // `ResetHUD` fills the bars before it takes the texts away (0x10053770).
            if !reset {
                queue_menu_hint(hud, local_slot, hud.message_time);
            }
        }
    }

    /// `SetModes` with the mode there is (client.dll 0x10057ef0), as every movement key does it.
    pub fn fill_again(&mut self) {
        self.refill = true;
    }

    /// The watched player and the local player's money (only a player of a team has it) for the
    /// bars. They are filled by the messages counted in `spectator_updates`, by `fill_again` and when
    /// another player or mode comes (client.dll 0x100ab0a0); opening them afterwards empties the name and
    /// lets the hint come once more (0x100afc30).
    pub fn observe(
        &mut self,
        hud: &mut HudState,
        names: &BTreeMap<u8, String>,
        observed: u8,
        local_slot: Option<u8>,
        max_clients: u8,
    ) -> (Option<SpectatorTarget>, Option<i32>) {
        let messages = (hud.spectator_updates, hud.hud_resets);
        let before = self.messages.replace(messages).unwrap_or(messages);
        if std::mem::take(&mut self.refill) || before.0 != messages.0 {
            let reset = before.1 != messages.1;
            self.fill(hud, names, observed, local_slot, reset);
        }
        if self.watched.replace((self.mode, observed)) != Some((self.mode, observed)) {
            self.fill(hud, names, observed, local_slot, false);
        }
        if !self.open {
            self.open = true;
            self.shown = true;
            self.hinted = false;
            if let Some(target) = &mut self.target {
                target.name.clear();
            }
        }
        if self.menu_visible && (self.filled || !self.menu_shown) {
            self.players = Some(roster(hud, names, local_slot, max_clients));
        }
        let money = in_a_team(hud, local_slot).then_some(hud.money);
        (self.target.clone(), money)
    }

    /// `spec_menu`: 0 closes the menu and shows the hint, open or not (client.dll 0x100aa5f0).
    /// Anything else opens the bars again, without the menu (0x10058340).
    pub fn spec_menu(&mut self, value: i32, hud: &mut HudState, local_slot: Option<u8>) {
        self.close_menu();
        if value == 0 {
            queue_menu_hint(hud, local_slot, hud.clock.unwrap_or(0.0));
        } else {
            self.open = false;
        }
    }

    /// The duck key closes the open menu (client.dll 0x100b05d0). An open list has the keys to
    /// itself: there it is a key like any other.
    pub fn duck_closes(&self) -> bool {
        self.menu_visible && !self.menu.list_open()
    }

    /// Another window has the keys: an open list closes, the menu stays.
    pub fn lost_keys(&mut self) {
        self.menu.close_list();
    }

    /// Closes the menu without a hint.
    pub fn close_menu(&mut self) {
        self.menu_visible = false;
        self.menu_shown = false;
    }

    /// The window of `spec_help` closed: it shows the spectator panel it knows (client.dll
    /// 0x100ab030). Until the bars were shown for the first time (0x100ab520) that is one nobody
    /// else uses, so nothing fills it and nothing hides it again, not even `disconnect`.
    pub fn help_closed(&mut self) {
        self.left_over |= !self.shown;
    }

    /// The empty bars that `help_closed` left, over the game and the main menu.
    pub fn show_left_over(
        &self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        s: &SpectatorRenderCtx<'_>,
    ) {
        if self.left_over {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::unique("cs16_spectator_left_over"),
            ));
            // The texts of `Spectator.res`.
            let dark = dark_bars(ctx.content_rect());
            paint_bars(&painter, ctx, runtime, s, dark, ["", "", "00:00", ""]);
        }
    }

    /// The bars are not shown.
    pub fn closed(&mut self) {
        self.close_menu();
        self.open = false;
        self.watched = None;
        self.messages = None;
        self.refill = false;
        self.target = None;
    }

    /// Retail fills the bars only while it watches a player (client.dll 0x100ABAE0, never in free
    /// look); the money or the map name then stays until the next player is watched.
    fn update_extra_info(&mut self, s: &SpectatorRenderCtx<'_>) {
        if s.watched && self.mode != SpectatorMode::FreeLook {
            self.extra_info = match (s.hltv_spectators, s.money) {
                (Some(watching), _) => {
                    let word = spec_loc(s.loc, s.titles, "#Spectators", "Spectators");
                    format!("{word} {watching}")
                }
                (None, Some(money)) => format!("${money}"),
                (None, None) => spectator_map_label(s.loc, s.titles, s.map_name),
            };
        }
    }

    pub fn load_assets(&mut self, vfs: &Vfs) {
        self.spec_menu_tree = CommandMenuTree::load(vfs, "spectatormenu.txt");
        self.cam_menu_tree = CommandMenuTree::load(vfs, "spectcammenu.txt");
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        cvars: &mut CVarRegistry,
        s: &SpectatorRenderCtx<'_>,
    ) -> Vec<EngineAction> {
        let mut actions = Vec::new();
        if let Some(v) = s.vfs {
            runtime.load_res(v, "resource/UI/Spectator.res");
            runtime.load_res(v, "resource/UI/BottomSpectator.res");
        }

        let screen = ctx.content_rect();
        let screen_h = screen.height().round().max(480.0) as u32;
        let sy = (screen.height() / 480.0).max(0.5);

        let [top_rect, bot_rect] = dark_bars(screen);

        if cvars.get_bool("spec_hud_bars") && !s.sidebar_players.is_empty() {
            let side_top = if s.suppress_letterbox {
                screen.top() + (72.0 * sy).round()
            } else {
                top_rect.bottom() + (10.0 * sy).round()
            };
            let side_bottom = if s.suppress_letterbox {
                screen.bottom() - (72.0 * sy).round()
            } else {
                bot_rect.top() - (10.0 * sy).round()
            };
            draw_spec_hud_bars(
                ctx,
                screen,
                side_top,
                side_bottom,
                sy,
                s.sidebar_players,
                s.hud_sprites,
                HudColor::from_cvars(cvars).chosen(s.local_team),
                &mut actions,
            );
        }

        if s.suppress_letterbox {
            return actions;
        }

        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::unique("cs16_spectator_letterbox"),
        ));

        // The top bar moves aside for the little picture (`0x100affa0`), its texts stay.
        let mut dark_top = top_rect;
        if let Some(inset) = s.inset {
            inset.paint(&painter);
            dark_top.min.x = inset.rect.right() + 2.0;
            if self.menu_visible {
                egui::Area::new(egui::Id::unique("cs16_spectator_inset"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(inset.rect.min)
                    .show_sized(ctx, inset.rect.size(), |ui| {
                        let size = inset.rect.size();
                        let (_, box_) = ui.allocate_exact_size(size, egui::Sense::click());
                        if box_.clicked() {
                            actions.push(EngineAction::SpecToggleInset);
                        }
                    });
            }
        }
        let (ct_score, t_score) = (s.ct_score.to_string(), s.t_score.to_string());
        // `client.dll` `0x10035090`: no time while the round timer is hidden.
        let time = s.round_timer_secs.map_or(String::new(), |left| {
            format!("{}:{:02}", left / 60, left % 60)
        });
        self.update_extra_info(s);
        let values = [&ct_score, &t_score, &time, &self.extra_info].map(String::as_str);
        paint_bars(&painter, ctx, runtime, s, [dark_top, bot_rect], values);

        self.fill_menu(s);
        if self.menu_visible {
            let marked = |command: &str| match command.split_whitespace().next() {
                Some("spec_mode") => cvars.get_i32("spec_pip") > 0,
                Some("togglescores") => s.scores_open,
                Some(name) => cvars.get_f32(&format!("{name}_internal")) > 0.0,
                None => false,
            };
            let keys = s.menu_has_keys;
            let menu = &mut self.menu;
            let commands = menu.show(ctx, runtime, s.vfs, &painter, screen, keys, &marked);
            for command in commands {
                actions.extend(cvars.execute_script(&command));
            }
            return actions;
        }

        // `bottombarblank`: the bar stays empty except for the `playerlabel` (`c-175`, 350 x 26) in
        // the team colour.
        let target = s.target.as_ref();
        let label = spectator_bottom_label(s.loc, target);
        if !label.is_empty() {
            let client_fonts = runtime.client_scheme.fonts.clone();
            let prop = |units: f32| (units * screen.height() / 480.0).floor();
            let lbl_rect = Rect::from_min_size(
                Pos2::new(
                    (screen.center().x).floor() - prop(175.0),
                    screen.top() + prop(441.0),
                ),
                Vec2::new(prop(350.0), prop(26.0)),
            );
            runtime.font_atlas.paint_text(
                &painter,
                ctx,
                s.vfs,
                &client_fonts,
                "client",
                "Default",
                screen_h,
                lbl_rect,
                &label,
                team_color(target.map(|t| t.team_id)),
                VguiTextDrawOpts {
                    align: TextAlignment::Center,
                    process_hotkey: false,
                    proportional_scale: false,
                },
            );
        }
        actions
    }

    /// Gives the menu what `observe` found and opens it.
    fn fill_menu(&mut self, s: &SpectatorRenderCtx<'_>) {
        let say = |token: &str| spec_loc(s.loc, s.titles, token, token);
        // The bar is made with this title (`0x100af639`); the first watched player replaces it.
        if !std::mem::replace(&mut self.menu_titled, true) {
            let title = spec_loc(s.loc, s.titles, "#CAM_OPTIONS", "Camera Options");
            self.menu.set_text(Control::View, &title, None);
        }
        if std::mem::take(&mut self.filled) {
            let label = spectator_bottom_label(s.loc, self.target.as_ref());
            let color = team_color(self.target.as_ref().map(|t| t.team_id));
            self.menu.set_text(Control::Player, &label, Some(color));
            let mode = spec_loc(s.loc, s.titles, self.mode.obs_token(), self.mode.label());
            self.menu.set_text(Control::View, &mode, None);
        }
        if let Some(players) = self.players.take() {
            let entries = roster_entries(s.loc, &players);
            self.menu.set_entries(Control::Player, entries);
        }
        if !self.menu_visible || std::mem::replace(&mut self.menu_shown, true) {
            return;
        }
        for (of, tree) in [
            (Control::View, &self.cam_menu_tree),
            (Control::Settings, &self.spec_menu_tree),
        ] {
            let items = tree.as_ref().map_or(&[][..], |t| &t.items);
            self.menu.set_entries(of, Entry::from_menu(items, &say));
        }
        let title = spec_loc(s.loc, s.titles, "#SPECT_OPTIONS", "Options");
        self.menu.set_text(Control::Settings, &title, None);
        // The first opening gives the controls the colours of the scheme.
        if !std::mem::replace(&mut self.menu_known, true) {
            self.menu.set_color(Control::Player, None);
        }
        self.menu.open();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_spec_hud_bars(
    ctx: &egui::Context,
    screen: Rect,
    top_y: f32,
    bottom_y: f32,
    sy: f32,
    players: &[SpecSidebarPlayer],
    sprites: Option<&HudSprites>,
    hud_color: Option<Color32>,
    actions: &mut Vec<EngineAction>,
) {
    let ct: Vec<&SpecSidebarPlayer> = players.iter().filter(|p| p.team == "CT").collect();
    let t: Vec<&SpecSidebarPlayer> = players.iter().filter(|p| p.team == "TERRORIST").collect();
    let max_cards = ((bottom_y - top_y) / (38.0 * sy)).floor().max(1.0) as usize;
    let card_w = (192.0 * sy).round().clamp(150.0, 260.0);
    let card_h = (34.0 * sy).round().clamp(28.0, 46.0);
    let gap = (4.0 * sy).round().max(2.0);
    let margin_x = (8.0 * sy).round().max(4.0);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::unique("cs16_spec_hud_bars"),
    ));
    let font_sm = FontSpec::proportional((11.0 * sy).clamp(10.0, 15.0));
    let font_xs = FontSpec::monospace((10.0 * sy).clamp(9.0, 13.0));

    let mut draw_team_column = |list: &[&SpecSidebarPlayer], left_x: f32, is_ct: bool| {
        // Authentic CS 1.6 `ClientScheme.res` team colors (`team2` CT, `team1` T) and translucent dark HUD panels.
        let accent = if is_ct {
            Color32::from_rgb(153, 204, 255)
        } else {
            Color32::from_rgb(255, 64, 64)
        };
        let fill_alive = Color32::from_rgba_unmultiplied(0, 0, 0, 168);
        let fill_dead = Color32::from_rgba_unmultiplied(0, 0, 0, 118);
        let hud_amber = AMBER;
        let con_amber = Color32::from_rgb(255, 180, 30);
        // The bar of a player with half the health stays amber: there the colour is the sign.
        let hud_text = hud_color.map(|color| Shades::of(color).text);

        for (i, p) in list.iter().take(max_cards).enumerate() {
            let y = (top_y + (i as f32) * (card_h + gap)).floor();
            let rect = Rect::from_min_size(Pos2::new(left_x.floor(), y), Vec2::new(card_w, card_h));
            let bg = if p.alive { fill_alive } else { fill_dead };
            painter.rect_filled(rect, 0.0, bg);

            // Crisp 2px team accent strip along the outer screen edge (`0px` corners).
            let strip_x = if is_ct {
                rect.left()
            } else {
                rect.right() - 2.0
            };
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(strip_x, rect.top()),
                    Vec2::new(2.0, rect.height()),
                ),
                0.0,
                if p.alive {
                    accent
                } else {
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 80)
                },
            );

            // Proportional HP fill bar across bottom of alive card (`0px` sharp GoldSrc bar).
            if p.alive {
                let hp_frac = (p.health as f32 / 100.0).clamp(0.0, 1.0);
                let hp_h = (3.0 * sy).round().max(2.0);
                let hp_w = (rect.width() - 2.0).max(0.0) * hp_frac;
                let hp_x = if is_ct {
                    rect.left() + 2.0
                } else {
                    rect.left()
                };
                let hp_rect = Rect::from_min_size(
                    Pos2::new(hp_x, rect.bottom() - hp_h),
                    Vec2::new(hp_w, hp_h),
                );
                let hp_col = if p.health > 50 {
                    accent
                } else if p.health > 20 {
                    hud_amber
                } else {
                    Color32::from_rgb(255, 64, 64)
                };
                painter.rect_filled(hp_rect, 0.0, hp_col);
            }

            let border = if p.observed {
                Stroke::new(1.0, hud_text.unwrap_or(hud_amber))
            } else if p.alive {
                Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 145),
                )
            } else {
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 110, 110, 95))
            };
            painter.rect_stroke(rect, 0.0, border, egui::StrokeKind::Inside);

            let text_col = if p.alive {
                Color32::from_rgb(240, 240, 240)
            } else {
                Color32::from_rgb(138, 138, 138)
            };
            let hdr_name: String = p.name.chars().take(15).collect();
            let top_txt = format!("[{}] {}", p.slot_key, hdr_name);
            let name_x = rect.left() + if is_ct { 6.0 } else { 5.0 };
            painter.hinted_text(
                Pos2::new(name_x, rect.top() + 3.0),
                egui::Align2::LEFT_TOP,
                top_txt,
                font_sm,
                text_col,
            );
            let kd_txt = format!("{} / {}", p.frags, p.deaths);
            painter.hinted_text(
                Pos2::new(
                    rect.right() - if is_ct { 5.0 } else { 6.0 },
                    rect.top() + 3.0,
                ),
                egui::Align2::RIGHT_TOP,
                kd_txt,
                font_xs,
                Color32::from_rgb(204, 204, 204),
            );

            // Row 2: HP, $money, armor/helmet/defuser/C4 badges, primary weapon silhouette.
            let row2_y = rect.top() + (16.0 * sy).round();
            let hp_txt = if p.alive {
                format!("{} HP", p.health)
            } else {
                "DEAD".to_string()
            };
            painter.hinted_text(
                Pos2::new(name_x, row2_y),
                egui::Align2::LEFT_TOP,
                hp_txt,
                font_xs,
                if p.alive {
                    accent
                } else {
                    Color32::from_rgb(128, 128, 128)
                },
            );

            let mut badge_x = rect.left() + (52.0 * sy).round();
            if let Some(money) = p.money {
                painter.hinted_text(
                    Pos2::new(badge_x, row2_y),
                    egui::Align2::LEFT_TOP,
                    format!("${money}"),
                    font_xs,
                    hud_text.unwrap_or(hud_amber),
                );
                badge_x += (44.0 * sy).round();
            }

            let mut badges = Vec::new();
            if p.armor.is_some_and(|a| a > 0) {
                badges.push(if p.has_helmet { "A+H" } else { "A" });
            }
            if p.has_defuser {
                badges.push("DEF");
            }
            if p.has_c4 {
                badges.push("C4");
            }
            if p.is_vip {
                badges.push("VIP");
            }
            if !badges.is_empty() {
                let bstr = badges.join(" ");
                painter.hinted_text(
                    Pos2::new(badge_x, row2_y),
                    egui::Align2::LEFT_TOP,
                    bstr,
                    font_xs,
                    hud_text.unwrap_or(con_amber),
                );
            }

            if let Some(wpn) = &p.weapon {
                let mut drew_spr = false;
                if let Some(sp) = sprites {
                    let icon_scale = (0.28 * sy).clamp(0.22, 0.42);
                    let pos = Pos2::new(rect.right() - (46.0 * sy).round(), row2_y - 2.0);
                    if sp
                        .draw_weapon_card(&painter, wpn, pos, icon_scale, text_col)
                        .is_some()
                    {
                        drew_spr = true;
                    }
                }
                if !drew_spr {
                    painter.hinted_text(
                        Pos2::new(rect.right() - 5.0, row2_y),
                        egui::Align2::RIGHT_TOP,
                        wpn.to_ascii_uppercase(),
                        font_xs,
                        text_col,
                    );
                }
            }

            egui::Area::new(egui::Id::unique(("cs16_spec_card", p.player_id)))
                .order(egui::Order::Middle)
                .fixed_pos(rect.min)
                .show_sized(ctx, rect.size(), |ui| {
                    let (_, resp) = ui.allocate_exact_size(rect.size(), egui::Sense::click());
                    if resp.clicked() {
                        actions.push(EngineAction::Forward(vec!["follow".into(), p.name.clone()]));
                    }
                });
        }
    };

    draw_team_column(&ct, screen.left() + margin_x, true);
    draw_team_column(&t, screen.right() - card_w - margin_x, false);
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const SPECTCAMMENU: &str = r##"
"6" "#Spec_Mode6"	"spec_mode 6"
"5" "#Spec_Mode5"	"spec_mode 5"
"4" "#Spec_Mode4"	"spec_mode 4"
"3" "#Spec_Mode3"	"spec_mode 3"
"2" "#Spec_Mode2"	"spec_mode 2"
"1" "#Spec_Mode1"	"spec_mode 1"
"##;

    fn loc_from(text: &str) -> LocalizationTable {
        let mut l = LocalizationTable::default();
        l.insert_text(text);
        l
    }

    #[test]
    fn extra_info_needs_a_watched_player_and_then_stays() {
        let mut ui = SpectatorVguiUi::default();
        let mut s = SpectatorRenderCtx {
            map_name: "de_dust2",
            ..Default::default()
        };
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "");
        s.target = Some(SpectatorTarget {
            name: "Ann".into(),
            health: 100,
            team_id: 2,
        });
        // A name left over from the player before is not a watched player.
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "");
        s.watched = true;
        ui.mode = SpectatorMode::FreeLook;
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "");
        ui.mode = SpectatorMode::ChaseFree;
        ui.update_extra_info(&s);
        assert!(ui.extra_info.contains("de_dust2"), "{}", ui.extra_info);
        s.money = Some(800);
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "$800");
        s.watched = false;
        s.money = None;
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "$800");
        (s.watched, s.hltv_spectators) = (true, Some(12));
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "Spectators 12");
    }

    #[test]
    fn gap_177_view_combo_entries_come_from_spectcammenu_in_file_order() {
        let tree = CommandMenuTree::parse(SPECTCAMMENU);
        let entries = Entry::from_menu(&tree.items, &str::to_string);
        let lines: Vec<_> = entries
            .iter()
            .map(|e| (e.text.as_str(), e.command.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("#Spec_Mode6", "spec_mode 6"),
                ("#Spec_Mode5", "spec_mode 5"),
                ("#Spec_Mode4", "spec_mode 4"),
                ("#Spec_Mode3", "spec_mode 3"),
                ("#Spec_Mode2", "spec_mode 2"),
                ("#Spec_Mode1", "spec_mode 1"),
            ]
        );
    }

    fn score(team: &str, attrib: u8) -> cs_clientcore::hud::PlayerScore {
        cs_clientcore::hud::PlayerScore {
            team: team.into(),
            attrib,
            ..Default::default()
        }
    }

    #[test]
    fn the_player_list_has_the_living_but_not_oneself_nor_the_last_slot() {
        let mut hud = HudState::default();
        for (slot, team, attrib) in [
            (1, "SPECTATOR", 0),
            (2, "CT", 0),
            (3, "TERRORIST", 1),
            (4, "TERRORIST", 0),
            (6, "CT", 0),
        ] {
            hud.players.insert(slot, score(team, attrib));
        }
        let names = ["me", "Ann", "Dead", "Bob; \"quit\"", "", "Last"];
        let names = (0..).zip(names.map(String::from)).collect();
        let list = roster(&hud, &names, Some(0), 6);
        let entries = roster_entries(None, &list);
        let lines: Vec<_> = entries
            .iter()
            .map(|e| (e.text.as_str(), e.command.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("Ann (CT)", "follow \"Ann\""),
                ("Bob; \"quit\" (TERRORIST)", "follow \"Bob; quit\""),
            ]
        );
        assert_eq!(roster(&hud, &names, Some(0), 7).len(), 3);
        // The words of the game's language.
        let loc = loc_from(
            "\"lang\"
{
\"Tokens\"
{
\"Spec_PlayerItem_Team\"	\"%s1 [%s2]\"
\"CT\"	\"Counter\"
}
}
",
        );
        assert_eq!(roster_entries(Some(&loc), &list)[0].text, "Ann [Counter]");
    }

    /// Frames of the bars with keys and letters, on a screen of 1280x800.
    fn frame(
        ui: &mut SpectatorVguiUi,
        ctx: &egui::Context,
        s: &SpectatorRenderCtx<'_>,
        events: Vec<egui::Event>,
    ) -> Vec<EngineAction> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set_forward_unknown(true);
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(input, |egui| {
            let mut runtime = VguiRuntime::default();
            actions.extend(ui.show(egui.ctx(), &mut runtime, &mut cvars, s));
        });
        out.textures_delta.clear();
        actions
    }

    fn tap(key: egui::Key) -> Vec<egui::Event> {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    }

    #[test]
    fn the_open_menu_follows_the_watched_player_and_sends_the_picked_one() {
        let mut ui = SpectatorVguiUi {
            mode: SpectatorMode::ChaseFree,
            ..Default::default()
        };
        let mut hud = HudState::default();
        hud.players.insert(2, score("CT", 0));
        hud.players.insert(3, score("TERRORIST", 0));
        hud.spec_health = Some((100, 2));
        let names = ["me", "Ann", "Bob"].map(String::from);
        let names = (0..).zip(names).collect();
        let ctx = egui::Context::default();
        // Nobody is watched yet.
        frame(&mut ui, &ctx, &SpectatorRenderCtx::default(), vec![]);
        assert_eq!(ui.menu.text(Control::View), "Camera Options");
        let step = |ui: &mut SpectatorVguiUi, hud: &mut HudState, watched, keys, events| {
            hud.spectator_updates += 1;
            let (target, money) = ui.observe(hud, &names, watched, Some(0), 32);
            let s = SpectatorRenderCtx {
                target,
                money,
                watched: true,
                menu_has_keys: keys,
                ..Default::default()
            };
            frame(ui, &ctx, &s, events)
        };
        step(&mut ui, &mut hud, 2, true, vec![]);
        step(&mut ui, &mut hud, 2, true, vec![]);
        assert_eq!(ui.menu.text(Control::Player), "Ann (100)");
        assert_eq!(ui.menu.text(Control::View), "Free Chase Cam");
        assert!(!ui.duck_closes());

        // Without the menu, or below another window, the keys do nothing.
        assert!(step(&mut ui, &mut hud, 2, true, tap(egui::Key::Enter)).is_empty());
        ui.menu_visible = true;
        step(&mut ui, &mut hud, 2, false, tap(egui::Key::Enter));
        assert!(ui.duck_closes());

        // An open list keeps the duck key to itself.
        step(&mut ui, &mut hud, 2, true, tap(egui::Key::Enter));
        assert!(ui.menu_visible && !ui.duck_closes());
        step(&mut ui, &mut hud, 2, true, tap(egui::Key::ArrowDown));
        step(&mut ui, &mut hud, 2, true, tap(egui::Key::ArrowDown));
        let sent = step(&mut ui, &mut hud, 2, true, tap(egui::Key::Enter));
        assert_eq!(
            sent,
            [EngineAction::Forward(vec!["follow".into(), "Bob".into()])]
        );

        // Another player and another health arrive while it is open.
        hud.spec_health = Some((37, 3));
        step(&mut ui, &mut hud, 3, true, vec![]);
        step(&mut ui, &mut hud, 3, true, vec![]);
        assert_eq!(ui.menu.text(Control::Player), "Bob (37)");
        // A key asks for the same without a message.
        for (asks, label) in [(false, "Bob (37)"), (true, "Bob (36)")] {
            hud.spec_health = Some((36, 3));
            hud.spectator_updates -= 1;
            if asks {
                ui.fill_again();
            }
            step(&mut ui, &mut hud, 3, true, vec![]);
            assert_eq!(ui.menu.text(Control::Player), label);
        }
        // The free camera fills nothing.
        ui.mode = SpectatorMode::FreeLook;
        hud.spec_health = Some((5, 3));
        step(&mut ui, &mut hud, 3, true, vec![]);
        assert_eq!(ui.menu.text(Control::Player), "Bob (36)");
        assert!(ui.menu_visible);
    }

    #[test]
    fn gap_177_labels_are_localized_not_hardcoded_english() {
        let loc = loc_from(
            "\"lang\"
{
\"Tokens\"
{
\"Cstrike_TitlesTXT_OBS_MAP_CHASE\"	\"Chase Overview\"
 \"Cstrike_TitlesTXT_Spec_Map\"	\"Map\"
 \"Cstrike_TitlesTXT_Spec_Duck\"	\"Press DUCK for Spectator Menu\"
 \"Cstrike_TitlesTXT_Spec_Mode2\"	\"Free Chase Cam\"
}
}
",
        );
        assert_eq!(
            spec_loc(
                Some(&loc),
                None,
                SpectatorMode::MapOverviewChase.obs_token(),
                "x"
            ),
            "Chase Overview"
        );
        // Unknown token falls back to the English label.
        assert_eq!(
            spec_loc(Some(&loc), None, "#OBS_ROAMING", "Free Look"),
            "Free Look"
        );
        assert_eq!(
            spec_loc(Some(&loc), None, "#Spec_Mode2", "?"),
            "Free Chase Cam"
        );
        assert_eq!(SpectatorMode::FirstPerson.obs_token(), "#OBS_IN_EYE");
        assert_eq!(SpectatorMode::FreeLook.obs_token(), "#OBS_ROAMING");
    }

    #[test]
    fn gap_177_extrainfo_constructs_spec_map_with_the_map_name_and_bar_shows_the_player_name() {
        let valve = loc_from(
            "\"lang\"
{
\"Tokens\"
{
\"Spec_Map\"	\"Map: %s1\"
}
}
",
        );
        assert_eq!(
            spectator_map_label(Some(&valve), None, "de_dust2"),
            "Map: de_dust2"
        );
        assert_eq!(spectator_map_label(Some(&valve), None, ""), "");
        // Only the cstrike titles variant ("Map", no %s1) loaded: use the stock format.
        let titles_only = loc_from(
            "\"lang\"
{
\"Tokens\"
{
\"Cstrike_TitlesTXT_Spec_Map\"	\"Map\"
}
}
",
        );
        assert_eq!(
            spectator_map_label(Some(&titles_only), None, "cs_italy"),
            "Map: cs_italy"
        );
        assert_eq!(spectator_map_label(None, None, "de_aztec"), "Map: de_aztec");
        let mut target = SpectatorTarget {
            name: "feel".into(),
            health: 100,
            team_id: 2,
        };
        assert_eq!(spectator_bottom_label(None, Some(&target)), "feel (100)");
        target.health = 0;
        assert_eq!(spectator_bottom_label(None, Some(&target)), "feel");
        assert_eq!(spectator_bottom_label(None, None), "");
    }

    #[test]
    fn opening_the_bars_empties_the_name_until_they_are_filled_again() {
        let mut ui = SpectatorVguiUi::default();
        let mut hud = HudState::default();
        let mut names = BTreeMap::from([(0, "me".to_string())]);
        let label = |ui: &mut SpectatorVguiUi, hud: &mut HudState, names: &_, observed| {
            let (target, _) = ui.observe(hud, names, observed, Some(0), 32);
            spectator_bottom_label(None, target.as_ref())
        };
        hud.spectator_updates = 3;
        // The own body after death.
        assert_eq!(label(&mut ui, &mut hud, &names, 1), "");
        assert_eq!(label(&mut ui, &mut hud, &names, 1), "");
        hud.spectator_updates += 1;
        assert_eq!(label(&mut ui, &mut hud, &names, 1), "me");
        // Another mode fills the bars too.
        ui.closed();
        assert_eq!(label(&mut ui, &mut hud, &names, 1), "");
        ui.mode = SpectatorMode::FirstPerson;
        assert_eq!(label(&mut ui, &mut hud, &names, 1), "me");
        // A name that comes late waits for the next message; the map stands in the bar at once.
        assert_eq!(label(&mut ui, &mut hud, &names, 2), "");
        ui.update_extra_info(&SpectatorRenderCtx {
            map_name: "de_dust2",
            watched: true,
            ..Default::default()
        });
        assert!(ui.extra_info.contains("de_dust2"), "{}", ui.extra_info);
        names.insert(1, "feel".to_string());
        assert_eq!(label(&mut ui, &mut hud, &names, 2), "");
        hud.spectator_updates += 1;
        assert_eq!(label(&mut ui, &mut hud, &names, 2), "feel");
    }

    /// Measured next to hl.exe on one server: chase, free look, first person, free look.
    #[test]
    fn the_free_look_keeps_the_name_of_the_player_before() {
        let mut ui = SpectatorVguiUi::default();
        let mut hud = HudState::default();
        let names = BTreeMap::from([(1, "feel".to_string()), (2, "other".to_string())]);
        let mut label = |mode, observed| {
            ui.mode = mode;
            hud.spectator_updates += 1;
            ui.observe(&mut hud, &names, observed, Some(0), 32);
            let (target, _) = ui.observe(&mut hud, &names, observed, Some(0), 32);
            spectator_bottom_label(None, target.as_ref())
        };
        assert_eq!(label(SpectatorMode::FreeLook, 0), "");
        assert_eq!(label(SpectatorMode::ChaseLocked, 2), "feel");
        assert_eq!(label(SpectatorMode::FreeLook, 0), "feel");
        assert_eq!(label(SpectatorMode::FirstPerson, 3), "other");
        assert_eq!(label(SpectatorMode::FreeLook, 0), "other");
    }

    #[test]
    fn the_help_window_leaves_empty_bars_until_the_own_ones_were_shown_once() {
        let ctx = egui::Context::default();
        let mut runtime = VguiRuntime::default();
        let mut painted = |ui: &SpectatorVguiUi| {
            ctx.begin_pass(egui::RawInput::default());
            ui.show_left_over(&ctx, &mut runtime, &SpectatorRenderCtx::default());
            let mut picture = ctx.end_pass();
            picture.textures_delta.clear();
            !picture.shapes.is_empty()
        };
        let (mut hud, names) = (HudState::default(), BTreeMap::new());

        let mut player = SpectatorVguiUi::default();
        assert!(!painted(&player));
        player.help_closed();
        assert!(painted(&player));
        // Nothing takes them away: not `spec_menu 0`, not death, not a new life.
        player.spec_menu(0, &mut hud, Some(0));
        player.observe(&mut hud, &names, 1, Some(0), 32);
        player.closed();
        assert!(painted(&player));

        let mut spectator = SpectatorVguiUi::default();
        spectator.observe(&mut hud, &names, 1, Some(0), 32);
        spectator.closed();
        spectator.help_closed();
        assert!(!painted(&spectator));
    }

    #[test]
    fn the_menu_hint_comes_when_the_bars_are_filled_and_not_for_players_of_a_team() {
        let mut ui = SpectatorVguiUi::default();
        let mut hud = HudState {
            money: 800,
            message_time: 7.0,
            ..HudState::default()
        };
        let team = |name: &str| score(name, 0);
        hud.players.insert(1, team("CT"));
        hud.players.insert(2, team("TERRORIST"));
        hud.spec_health = Some((55, 2));
        let names = BTreeMap::from([(0, "me".to_string()), (1, "feel".to_string())]);
        let observe = |ui: &mut SpectatorVguiUi, hud: &mut HudState, slot| {
            hud.spectator_updates += 1;
            let out = ui.observe(hud, &names, slot, Some(0), 32);
            (out, hud.hud_texts.len())
        };
        let feel = SpectatorTarget {
            name: "feel".into(),
            health: 55,
            team_id: 1,
        };
        // A dead player of a team sees their money and no hint.
        observe(&mut ui, &mut hud, 2);
        let seen = observe(&mut ui, &mut hud, 2);
        assert_eq!(seen, ((Some(feel.clone()), Some(800)), 0));
        ui.spec_menu(0, &mut hud, Some(0));
        assert!(hud.hud_texts.is_empty());
        ui.closed();
        hud.players.insert(1, team("SPECTATOR"));
        assert_eq!(observe(&mut ui, &mut hud, 0), ((None, None), 0));
        ui.mode = SpectatorMode::FreeLook;
        assert_eq!(observe(&mut ui, &mut hud, 2).1, 0);
        ui.mode = SpectatorMode::ChaseFree;
        assert_eq!(observe(&mut ui, &mut hud, 2), ((Some(feel), None), 1));
        assert_eq!(hud.hud_texts[0].received_at, 7.0);
        assert_eq!(observe(&mut ui, &mut hud, 2).1, 1);
        // Opened again, somebody without a known name: the hint waits for the next message.
        ui.closed();
        assert_eq!(observe(&mut ui, &mut hud, 3), ((None, None), 1));
        assert_eq!(observe(&mut ui, &mut hud, 3).1, 2);
        assert_eq!(observe(&mut ui, &mut hud, 3).1, 2);
        // `ResetHUD` fills the bars and takes the texts away afterwards.
        ui.closed();
        observe(&mut ui, &mut hud, 3);
        hud.hud_texts.clear();
        hud.hud_resets += 1;
        assert_eq!(observe(&mut ui, &mut hud, 3).1, 0);
        assert_eq!(observe(&mut ui, &mut hud, 3).1, 0);
        // `spec_menu 1` opens the bars again and not the menu: the name goes and the hint comes
        // with the next message.
        ui.menu_visible = true;
        ui.spec_menu(1, &mut hud, Some(0));
        assert!(!ui.menu_visible);
        let ((target, _), hints) = observe(&mut ui, &mut hud, 2);
        assert_eq!(
            (spectator_bottom_label(None, target.as_ref()), hints),
            (String::new(), 0)
        );
        assert_eq!(observe(&mut ui, &mut hud, 2).1, 1);
        // `spec_menu 0` closes the menu and shows the hint, also when it was closed.
        for open in [true, false] {
            hud.hud_texts.clear();
            ui.menu_visible = open;
            ui.spec_menu(0, &mut hud, Some(0));
            assert!(!ui.menu_visible);
            assert_eq!(hud.hud_texts.len(), 1);
        }
        // The duck key closes it without one, and so does another window.
        for close in [SpectatorVguiUi::close_menu, SpectatorVguiUi::closed] {
            hud.hud_texts.clear();
            ui.menu_visible = true;
            close(&mut ui);
            assert!(!ui.menu_visible && hud.hud_texts.is_empty());
        }
    }

    /// The filled rectangles of a frame, in points.
    fn filled(out: &egui::FullOutput) -> Vec<(Rect, Color32)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(Rect, Color32)>) {
            match shape {
                egui::Shape::Vec(all) => all.iter().for_each(|s| walk(s, out)),
                egui::Shape::Rect(r) => out.push((r.rect, r.fill)),
                _ => {}
            }
        }
        let mut all = Vec::new();
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut all));
        all
    }

    /// Measured in a 1280x800 capture of retail: the frame covers x 3, 4, 603, 604 and y 3, 4, 453,
    /// 454, and the dark top bar begins beside it.
    #[test]
    fn the_little_picture_has_a_frame_and_the_top_bar_moves_aside() {
        let size = Vec2::new(1280.0, 800.0);
        let inset = Rect::from_min_size(Pos2::new(4.0, 4.0), Vec2::new(600.0, 450.0));
        let dark = Color32::from_black_alpha(196);
        let frame = |ui: &mut SpectatorVguiUi, line: Option<LineLook>, click: bool| {
            let ctx = egui::Context::default();
            let mut actions = Vec::new();
            let mut shapes = Vec::new();
            for step in 0..4 {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                };
                let at = Pos2::new(300.0, 200.0);
                if click && step > 0 {
                    input.events.push(egui::Event::PointerMoved(at));
                }
                if click && step > 1 {
                    input.events.push(egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: step == 2,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                ctx.begin_pass(input);
                actions.extend(ui.show(
                    &ctx,
                    &mut VguiRuntime::default(),
                    &mut CVarRegistry::default(),
                    &SpectatorRenderCtx {
                        inset: line.map(|line| InsetBox { rect: inset, line }),
                        ..Default::default()
                    },
                ));
                let mut out = ctx.end_pass();
                out.textures_delta.clear();
                shapes = filled(&out);
            }
            (shapes, actions)
        };
        let mut ui = SpectatorVguiUi::default();
        let (shapes, _) = frame(&mut ui, None, false);
        let bars: Vec<Rect> = shapes.iter().filter(|s| s.1 == dark).map(|s| s.0).collect();
        assert_eq!(
            bars[0],
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 106.0))
        );

        let (shapes, _) = frame(&mut ui, Some(LineLook::Light), false);
        let bars: Vec<Rect> = shapes.iter().filter(|s| s.1 == dark).map(|s| s.0).collect();
        assert_eq!(bars[0].left(), 606.0);
        assert_eq!(bars[1].left(), 0.0, "the bottom bar stays");
        let lines: Vec<Rect> = shapes
            .iter()
            .filter(|s| s.1.r() == 188 && s.1.a() == 230)
            .map(|s| s.0)
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!((lines[0].top(), lines[0].bottom()), (3.0, 5.0));
        assert_eq!((lines[1].top(), lines[1].bottom()), (453.0, 455.0));
        assert_eq!((lines[2].left(), lines[2].right()), (3.0, 5.0));
        assert_eq!((lines[3].left(), lines[3].right()), (603.0, 605.0));

        // Only the open menu has a mouse to click with.
        let toggles = |a: &[EngineAction]| {
            let hit = |a: &&EngineAction| matches!(a, EngineAction::SpecToggleInset);
            a.iter().filter(hit).count()
        };
        let (_, actions) = frame(&mut ui, Some(LineLook::Sharp), true);
        assert_eq!(toggles(&actions), 0);
        ui.menu_visible = true;
        let (_, actions) = frame(&mut ui, Some(LineLook::Sharp), true);
        assert_eq!(toggles(&actions), 1);
    }

    #[test]
    fn the_cards_follow_the_colour_of_the_hud() {
        let player = SpecSidebarPlayer {
            player_id: 2,
            slot_key: 1,
            name: "feel".into(),
            team: "CT".into(),
            alive: true,
            health: 50,
            money: Some(800),
            armor: None,
            has_helmet: false,
            has_defuser: true,
            has_c4: false,
            is_vip: false,
            weapon: None,
            frags: 0,
            deaths: 0,
            observed: true,
        };
        let colors = |value: &str, team: &str| {
            let ctx = egui::Context::default();
            let mut cvars = CVarRegistry::new_with_defaults();
            cvars.set("spec_hud_bars", "1");
            cvars.set("cl_hud_color", value);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut ui = SpectatorVguiUi::default();
            let mut out = ctx.run_ui(input, |egui| {
                let s = SpectatorRenderCtx {
                    sidebar_players: std::slice::from_ref(&player),
                    local_team: Some(team),
                    ..Default::default()
                };
                ui.show(egui.ctx(), &mut VguiRuntime::default(), &mut cvars, &s);
            });
            out.textures_delta.clear();
            let half = filled(&out).into_iter().filter(|(_, fill)| *fill == AMBER);
            let borders = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.stroke.width > 0.0 => Some(r.stroke.color),
                _ => None,
            });
            (half.count(), borders.collect::<HashSet<_>>())
        };
        let (half, original) = colors("0", "CT");
        assert!(half > 0 && original.contains(&AMBER));
        let (still, blue) = colors("3", "CT");
        assert_eq!(still, half, "half the health stays amber");
        assert!(!blue.contains(&AMBER));
        assert_ne!(colors("11", "CT").1, colors("11", "TERRORIST").1);
    }

    /// Places measured in a 1280x800 capture of retail with `de_dust2` (97 px) in `extrainfo`.
    #[test]
    fn top_bar_grows_with_its_texts_like_retail() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let bar = TopBar::new(screen, 9.0, 97.0);
        assert_eq!(bar.divider.left(), 1150.0);
        assert_eq!((bar.divider.top(), bar.divider.bottom()), (20.0, 70.0));
        assert_eq!(bar.divider.width(), 1.0);
        assert_eq!(bar.timer_image.min, Pos2::new(1163.0, 43.0));
        assert_eq!(bar.timer_label.left(), 1186.0);
        assert_eq!(bar.ct_value.left(), 1123.0);
        assert_eq!(bar.ct_label.right(), 1118.0);
        // A two digit score pushes only the labels.
        let wide = TopBar::new(screen, 20.0, 97.0);
        assert_eq!(wide.ct_value.left(), 1119.0);
        assert_eq!(wide.ct_value.right(), bar.ct_value.right());
        assert_eq!(wide.t_label.right(), 1114.0);
        assert_eq!(wide.divider, bar.divider);
    }
}
