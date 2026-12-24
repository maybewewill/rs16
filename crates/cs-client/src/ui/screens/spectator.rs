//! `.res`-driven CS 1.6 Spectator letterbox & bottom control bar
//! (`Resource/UI/Spectator.res`, `BottomSpectator.res`, `spectatormenu.txt`, `ClientScheme.res`).

use crate::ui::vgui2::fallback_text::{FontSpec, HintedText};
use std::collections::BTreeMap;

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::TextAlignment;
use cs_assets::vgui_scripts::{CommandMenuAction, CommandMenuItem, CommandMenuTree, TitlesTable};
use cs_clientcore::hud::{HudState, HudTextEntry, HudTextSource};
use cs_cvar::{CVarRegistry, EngineAction};
use cs_vfs::Vfs;
use egui::{Color32, Pos2, Rect, Stroke, Vec2};

use crate::ui::SizedArea;
use crate::ui::hud::HudSprites;
use crate::ui::hud_color::{AMBER, HudColor, Shades};
use crate::ui::vgui2::font_atlas::VguiTextDrawOpts;
use crate::ui::vgui2::runtime::{VguiRuntime, scheme_color_or};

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

/// Camera-mode entries of retail `spectcammenu.txt`, in file order: `(label token, mode)` for
/// every `spec_mode N` command (the view combo of the bottom bar).
pub fn cam_menu_modes(tree: &CommandMenuTree) -> Vec<(String, SpectatorMode)> {
    flatten_spec_items(&tree.items)
        .into_iter()
        .filter_map(|it| {
            let mut parts = it.command.split_whitespace();
            if !parts.next()?.eq_ignore_ascii_case("spec_mode") {
                return None;
            }
            let n: i32 = parts.next()?.parse().ok()?;
            (1..=6)
                .contains(&n)
                .then(|| (it.label, SpectatorMode::from_i32(n)))
        })
        .collect()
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
            _ => hud.player_health.get(&slot).copied().unwrap_or(0),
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
            100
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
    pub players: &'a [(u8, String)],
    pub spec_health: Option<(u8, u8)>,
    /// The watched player (bottom bar).
    pub target: Option<SpectatorTarget>,
    /// Somebody is watched, also a player whose name has not come yet.
    pub watched: bool,
    /// The local player's money when they play for a team; shown instead of the map name.
    pub money: Option<i32>,
    pub sidebar_players: &'a [SpecSidebarPlayer],
    /// The team of the local player, for the colour of the HUD.
    pub local_team: Option<&'a str>,
    pub hud_sprites: Option<&'a HudSprites>,
    /// Skip the top/bottom letterbox bars (e.g. POV `.dem` playback with `spec_hud_bars 1`).
    pub suppress_letterbox: bool,
    /// The little picture, while it is shown.
    pub inset: Option<InsetBox>,
}

pub struct SpectatorVguiUi {
    pub menu_visible: bool,
    pub mode: SpectatorMode,
    pub target_index: usize,
    pub settings_popup: bool,
    pub player_popup: bool,
    pub view_popup: bool,
    spec_menu_tree: Option<CommandMenuTree>,
    /// Retail `spectcammenu.txt` (view combo entries).
    cam_menu_tree: Option<CommandMenuTree>,
    /// `#Spec_Duck` was queued since the bars opened (client.dll `this + 320` of 0x100afc30).
    hinted: bool,
    /// The text of `extrainfo` in the top bar.
    extra_info: String,
    /// The bars are shown.
    open: bool,
    /// Mode and player of the last picture.
    watched: Option<(SpectatorMode, u8)>,
    /// `HudState::spectator_updates` and `HudState::hud_resets` at the last picture.
    messages: Option<(u32, u32)>,
    /// What the bars were filled with last.
    target: Option<SpectatorTarget>,
}

impl Default for SpectatorVguiUi {
    fn default() -> Self {
        Self {
            menu_visible: false,
            mode: SpectatorMode::ChaseFree,
            target_index: 0,
            settings_popup: false,
            player_popup: false,
            view_popup: false,
            spec_menu_tree: None,
            cam_menu_tree: None,
            hinted: false,
            extra_info: String::new(),
            open: false,
            watched: None,
            messages: None,
            target: None,
        }
    }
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
    /// open the menu comes too, known name or not (client.dll 0x100abae0 and 0x100b0da0).
    fn fill(
        &mut self,
        hud: &mut HudState,
        names: &BTreeMap<u8, String>,
        observed: u8,
        local_slot: Option<u8>,
        reset: bool,
    ) {
        self.target = SpectatorTarget::from_hud(hud, names, observed);
        let watching = observed != 0 && self.mode != SpectatorMode::FreeLook;
        if watching && !self.menu_visible && !self.hinted {
            self.hinted = true;
            // `ResetHUD` fills the bars before it takes the texts away (0x10053770).
            if !reset {
                queue_menu_hint(hud, local_slot, hud.message_time);
            }
        }
    }

    /// The watched player and the local player's money (only a player of a team has it) for the
    /// bars. They are filled by the messages counted in `spectator_updates` and when another
    /// player or mode comes (client.dll 0x100ab0a0); opening them afterwards empties the name and
    /// lets the hint come once more (0x100afc30).
    pub fn observe(
        &mut self,
        hud: &mut HudState,
        names: &BTreeMap<u8, String>,
        observed: u8,
        local_slot: Option<u8>,
    ) -> (Option<SpectatorTarget>, Option<i32>) {
        let messages = (hud.spectator_updates, hud.hud_resets);
        let before = self.messages.replace(messages).unwrap_or(messages);
        if before.0 != messages.0 {
            let reset = before.1 != messages.1;
            self.fill(hud, names, observed, local_slot, reset);
        }
        if self.watched.replace((self.mode, observed)) != Some((self.mode, observed)) {
            self.fill(hud, names, observed, local_slot, false);
        }
        if !self.open {
            self.open = true;
            self.hinted = false;
            if let Some(target) = &mut self.target {
                target.name.clear();
            }
        }
        let money = in_a_team(hud, local_slot).then_some(hud.money);
        (self.target.clone(), money)
    }

    /// `spec_menu`: closing the menu shows the hint again, open or not (client.dll 0x100aa5f0).
    pub fn show_menu(&mut self, visible: bool, hud: &mut HudState, local_slot: Option<u8>) {
        self.menu_visible = visible;
        if !visible {
            queue_menu_hint(hud, local_slot, hud.clock.unwrap_or(0.0));
        }
    }

    /// The bars are not shown.
    pub fn closed(&mut self) {
        self.open = false;
        self.watched = None;
        self.messages = None;
        self.target = None;
    }

    /// Retail fills the bars only while it watches a player (client.dll 0x100ABAE0, never in free
    /// look); the money or the map name then stays until the next player is watched.
    fn update_extra_info(&mut self, s: &SpectatorRenderCtx<'_>) {
        if (s.watched || s.target.is_some()) && self.mode != SpectatorMode::FreeLook {
            self.extra_info = s.money.map_or_else(
                || spectator_map_label(s.loc, s.titles, s.map_name),
                |money| format!("${money}"),
            );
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

        // `CSpectatorGUI`: both bars are 64 units high, cut to whole pixels.
        let bar_h = (64.0 * screen.height() / 480.0).floor();
        let top_rect = Rect::from_min_size(screen.min, Vec2::new(screen.width(), bar_h));
        let bot_rect = Rect::from_min_size(
            Pos2::new(screen.left(), screen.bottom() - bar_h),
            Vec2::new(screen.width(), bar_h),
        );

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
        let border_col = scheme_color_or(
            &runtime.client_scheme,
            "BorderBright",
            Color32::from_rgba_unmultiplied(188, 112, 0, 160),
        );
        let amber = scheme_color_or(
            &runtime.client_scheme,
            "ControlText",
            Color32::from_rgb(255, 176, 0),
        );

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
        painter.rect_filled(dark_top, 0.0, Color32::from_black_alpha(196));
        painter.rect_filled(bot_rect, 0.0, Color32::from_black_alpha(196));

        let client_fonts = runtime.client_scheme.fonts.clone();
        let loc_lbl = |token: &str, fb: &str| -> String { spec_loc(s.loc, s.titles, token, fb) };

        let ct_text = loc_lbl("#Cstrike_Spec_CT_Score", "Counter-Terrorists :");
        let t_text = loc_lbl("#Cstrike_Spec_Ter_Score", "Terrorists :");
        let (ct_score, t_score) = (s.ct_score.to_string(), s.t_score.to_string());
        // `client.dll` `0x10035090`: no time while the round timer is hidden.
        let timer_text = s.round_timer_secs.map_or(String::new(), |left| {
            format!("{}:{:02}", left / 60, left % 60)
        });
        self.update_extra_info(s);
        let extra_text = self.extra_info.clone();
        let mut width = |text: &str| {
            runtime
                .font_atlas
                .measure_text(
                    ctx,
                    s.vfs,
                    &client_fonts,
                    "client",
                    "Default",
                    screen_h,
                    text,
                )
                .x
        };
        let score_width = width(&ct_score).max(width(&t_score));
        let bar = TopBar::new(screen, score_width, width(&extra_text));
        for (rect, text, align) in [
            (bar.ct_label, &ct_text, TextAlignment::East),
            (bar.t_label, &t_text, TextAlignment::East),
            (bar.ct_value, &ct_score, TextAlignment::West),
            (bar.t_value, &t_score, TextAlignment::West),
            (bar.timer_label, &timer_text, TextAlignment::West),
            (bar.extra, &extra_text, TextAlignment::West),
        ] {
            runtime.font_atlas.paint_text(
                &painter,
                ctx,
                s.vfs,
                &client_fonts,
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
        painter.rect_filled(bar.divider, 0.0, border_col);
        let image = bar.timer_image;
        if let Some(tex) = runtime.ensure_scaled_texture(ctx, s.vfs, "gfx/vgui/timer", image.size())
        {
            painter.image(
                tex.id(),
                image,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        if !self.menu_visible {
            // `bottombarblank`: the bar stays empty except for the `playerlabel` (`c-175`, 350 x 26)
            // in the team colour. The free camera watches nobody.
            let target = (self.mode != SpectatorMode::FreeLook)
                .then_some(s.target.as_ref())
                .flatten();
            let label = spectator_bottom_label(s.loc, target);
            if !label.is_empty() {
                let prop = |units: f32| (units * screen.height() / 480.0).floor();
                let lbl_rect = Rect::from_min_size(
                    Pos2::new(
                        (screen.center().x).floor() - prop(175.0),
                        screen.top() + prop(441.0),
                    ),
                    Vec2::new(prop(350.0), prop(26.0)),
                );
                let color = match target.map(|t| t.team_id) {
                    Some(1) => Color32::from_rgb(255, 64, 64),
                    Some(2) => Color32::from_rgb(153, 204, 255),
                    Some(3) => Color32::from_rgb(255, 178, 0),
                    Some(4) => Color32::from_rgb(153, 255, 153),
                    _ => Color32::from_rgb(204, 204, 204),
                };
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
                    color,
                    VguiTextDrawOpts {
                        align: TextAlignment::Center,
                        process_hotkey: false,
                        proportional_scale: false,
                    },
                );
            }
            let toggle_hit = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::unique("cs16_spec_bot_hit"),
            ));
            let _ = toggle_hit;
            egui::Area::new(egui::Id::unique("cs16_spectator_bottom_toggle"))
                .order(egui::Order::Middle)
                .fixed_pos(bot_rect.min)
                .show_sized(ctx, bot_rect.size(), |ui| {
                    let (_, resp) = ui.allocate_exact_size(bot_rect.size(), egui::Sense::click());
                    if resp.clicked() {
                        self.menu_visible = true;
                    }
                });
            return actions;
        }

        let sx = (screen.width() / 640.0).max(0.5);
        let bottom_doc = runtime.doc("resource/UI/BottomSpectator.res").cloned();
        let bot_rect_of = |field: &str, fb: Rect| -> Rect {
            if let Some(ref doc) = bottom_doc
                && let Some(spec) = doc.find(field)
            {
                let x = spec
                    .xpos
                    .resolve_pos(bot_rect.left(), bot_rect.width(), sx.min(sy));
                let y = bot_rect.top()
                    + match spec.ypos {
                        cs_assets::vgui_res::VguiCoord::Abs(v) => v * sy,
                        other => other.resolve_pos(0.0, bot_rect.height(), sy),
                    };
                let w = spec
                    .wide
                    .resolve_size(x - bot_rect.left(), bot_rect.width(), sx);
                let h = spec.tall.resolve_size(0.0, bot_rect.height(), sy);
                return Rect::from_min_size(Pos2::new(x, y), Vec2::new(w.max(18.0), h.max(18.0)));
            }
            fb
        };

        let r_settings = bot_rect_of(
            "settingscombo",
            Rect::from_min_size(
                Pos2::new(bot_rect.left() + 8.0, bot_rect.top() + 20.0),
                Vec2::new(135.0, 22.0),
            ),
        );
        let r_prev = bot_rect_of(
            "playerprev",
            Rect::from_min_size(
                Pos2::new(bot_rect.center().x - 175.0, bot_rect.top() + 20.0),
                Vec2::new(22.0, 22.0),
            ),
        );
        let r_player = bot_rect_of(
            "playercombo",
            Rect::from_min_size(
                Pos2::new(bot_rect.center().x - 150.0, bot_rect.top() + 20.0),
                Vec2::new(300.0, 22.0),
            ),
        );
        let r_next = bot_rect_of(
            "playernext",
            Rect::from_min_size(
                Pos2::new(bot_rect.center().x + 155.0, bot_rect.top() + 20.0),
                Vec2::new(22.0, 22.0),
            ),
        );
        let r_view = bot_rect_of(
            "viewcombo",
            Rect::from_min_size(
                Pos2::new(bot_rect.right() - 144.0, bot_rect.top() + 20.0),
                Vec2::new(135.0, 22.0),
            ),
        );

        let view_label = loc_lbl(self.mode.obs_token(), self.mode.label());
        let target_label = if s.players.is_empty() {
            "Spectating".to_string()
        } else {
            let idx = self.target_index.min(s.players.len() - 1);
            let (slot, name) = &s.players[idx];
            if let Some((hp, tgt)) = s.spec_health
                && (tgt == 0 || tgt == *slot)
            {
                format!("{name} ({hp})")
            } else {
                name.clone()
            }
        };

        egui::Area::new(egui::Id::unique("cs16_spectator_bottom_controls"))
            .order(egui::Order::Foreground)
            .fixed_pos(bot_rect.min)
            .show_sized(ctx, bot_rect.size(), |ui| {
                ui.set_min_size(bot_rect.size());
                let opt_label = loc_lbl("#Valve_Settings", "Options");
                if runtime
                    .draw_client_button(
                        ui,
                        ctx,
                        s.vfs,
                        "spec_settings_btn",
                        r_settings,
                        &opt_label,
                        false,
                        true,
                        self.settings_popup,
                        "DefaultSmall",
                        TextAlignment::Center,
                        screen_h,
                    )
                    .clicked()
                {
                    self.settings_popup = !self.settings_popup;
                    self.player_popup = false;
                    self.view_popup = false;
                }
                if runtime
                    .draw_client_button(
                        ui,
                        ctx,
                        s.vfs,
                        "spec_prev_btn",
                        r_prev,
                        "<",
                        false,
                        !s.players.is_empty(),
                        false,
                        "DefaultSmall",
                        TextAlignment::Center,
                        screen_h,
                    )
                    .clicked()
                    && !s.players.is_empty()
                {
                    self.target_index = (self.target_index + s.players.len() - 1) % s.players.len();
                    actions.push(EngineAction::Forward(vec!["spec_prev".into()]));
                }
                if runtime
                    .draw_client_button(
                        ui,
                        ctx,
                        s.vfs,
                        "spec_player_btn",
                        r_player,
                        &target_label,
                        false,
                        !s.players.is_empty(),
                        self.player_popup,
                        "DefaultSmall",
                        TextAlignment::Center,
                        screen_h,
                    )
                    .clicked()
                    && !s.players.is_empty()
                {
                    self.player_popup = !self.player_popup;
                    self.settings_popup = false;
                    self.view_popup = false;
                }
                if runtime
                    .draw_client_button(
                        ui,
                        ctx,
                        s.vfs,
                        "spec_next_btn",
                        r_next,
                        ">",
                        false,
                        !s.players.is_empty(),
                        false,
                        "DefaultSmall",
                        TextAlignment::Center,
                        screen_h,
                    )
                    .clicked()
                    && !s.players.is_empty()
                {
                    self.target_index = (self.target_index + 1) % s.players.len();
                    actions.push(EngineAction::Forward(vec!["spec_next".into()]));
                }
                if runtime
                    .draw_client_button(
                        ui,
                        ctx,
                        s.vfs,
                        "spec_view_btn",
                        r_view,
                        &view_label,
                        false,
                        true,
                        self.view_popup,
                        "DefaultSmall",
                        TextAlignment::Center,
                        screen_h,
                    )
                    .clicked()
                {
                    self.view_popup = !self.view_popup;
                    self.settings_popup = false;
                    self.player_popup = false;
                }
            });

        if self.settings_popup {
            let popup_pos = Pos2::new(r_settings.left(), bot_rect.top() - 180.0);
            egui::Area::new(egui::Id::unique("cs16_spec_settings_popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(popup_pos)
                .show_sized(ctx, Vec2::splat(180.0), |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 227))
                        .stroke(Stroke::new(1.0, border_col))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            if let Some(ref tree) = self.spec_menu_tree {
                                let entries = flatten_spec_items(&tree.items);
                                for (idx, item) in entries.iter().enumerate() {
                                    let lbl = loc_lbl(&item.label, &item.label);
                                    let checked = item.is_toggle
                                        && cvars.get_bool(toggled_cvar(&item.command));
                                    let show_lbl = if checked { format!("[x] {lbl}") } else { lbl };
                                    let (rr, _) = ui.allocate_exact_size(
                                        Vec2::new(190.0, 20.0),
                                        egui::Sense::hover(),
                                    );
                                    if runtime
                                        .draw_client_button(
                                            ui,
                                            ctx,
                                            s.vfs,
                                            &format!("spec_opt_{idx}"),
                                            rr,
                                            &show_lbl,
                                            false,
                                            true,
                                            checked,
                                            "DefaultSmall",
                                            TextAlignment::West,
                                            screen_h,
                                        )
                                        .clicked()
                                    {
                                        if item.command == "spec_menu 0" {
                                            self.settings_popup = false;
                                        } else if item.is_toggle
                                            && !item.command.starts_with("spec_draw")
                                        {
                                            let cvar = toggled_cvar(&item.command);
                                            let next = !cvars.get_bool(cvar);
                                            cvars.set(cvar, if next { "1" } else { "0" });
                                        } else {
                                            actions.extend(cvars.execute_script(&item.command));
                                        }
                                    }
                                }
                            } else {
                                for (idx, (name, lbl)) in [
                                    ("spec_autodirector_internal", "Auto Director"),
                                    ("spec_drawnames", "Player Names"),
                                    ("spec_drawcone", "Overview View Cones"),
                                    ("spec_drawstatus", "Status Bar"),
                                    ("cl_observercrosshair", "Observer Crosshair"),
                                ]
                                .iter()
                                .enumerate()
                                {
                                    let cvar = toggled_cvar(name);
                                    let on = cvars.get_bool(cvar);
                                    let (rr, _) = ui.allocate_exact_size(
                                        Vec2::new(190.0, 20.0),
                                        egui::Sense::hover(),
                                    );
                                    if runtime
                                        .draw_client_button(
                                            ui,
                                            ctx,
                                            s.vfs,
                                            &format!("spec_fb_{idx}"),
                                            rr,
                                            &format!("{} {lbl}", if on { "[x]" } else { "[ ]" }),
                                            false,
                                            true,
                                            on,
                                            "DefaultSmall",
                                            TextAlignment::West,
                                            screen_h,
                                        )
                                        .clicked()
                                    {
                                        if name.starts_with("spec_draw") {
                                            actions.extend(cvars.execute_script(name));
                                        } else {
                                            cvars.set(cvar, if on { "0" } else { "1" });
                                        }
                                    }
                                }
                            }
                        });
                });
        }

        if self.view_popup {
            let popup_pos = Pos2::new(r_view.left(), bot_rect.top() - 148.0);
            egui::Area::new(egui::Id::unique("cs16_spec_view_popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(popup_pos)
                .show_sized(ctx, Vec2::new(180.0, 148.0), |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 227))
                        .stroke(Stroke::new(1.0, border_col))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            let entries: Vec<(String, SpectatorMode)> = match &self.cam_menu_tree {
                                Some(tree) if !cam_menu_modes(tree).is_empty() => {
                                    cam_menu_modes(tree)
                                        .into_iter()
                                        .map(|(tok, m)| (loc_lbl(&tok, m.label()), m))
                                        .collect()
                                }
                                _ => SpectatorMode::ALL
                                    .iter()
                                    .map(|(m, l)| (loc_lbl(m.obs_token(), l), *m))
                                    .collect(),
                            };
                            for (label, m) in entries.iter().map(|(l, m)| (l.as_str(), *m)) {
                                let (rr, _) = ui.allocate_exact_size(
                                    Vec2::new(r_view.width().max(145.0), 20.0),
                                    egui::Sense::hover(),
                                );
                                if runtime
                                    .draw_client_button(
                                        ui,
                                        ctx,
                                        s.vfs,
                                        &format!("spec_mode_{}", m as i32),
                                        rr,
                                        label,
                                        false,
                                        true,
                                        self.mode == m,
                                        "DefaultSmall",
                                        TextAlignment::West,
                                        screen_h,
                                    )
                                    .clicked()
                                {
                                    self.mode = m;
                                    self.view_popup = false;
                                    actions
                                        .push(EngineAction::SpecMode(vec![(m as i32).to_string()]));
                                }
                            }
                        });
                });
        }

        if self.player_popup && !s.players.is_empty() {
            let h_pop = (s.players.len().min(12) as f32 * 22.0 + 10.0).max(32.0);
            egui::Area::new(egui::Id::unique("cs16_spec_player_popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(Pos2::new(r_player.left(), bot_rect.top() - h_pop))
                .show_sized(
                    ctx,
                    Vec2::new(r_player.width().max(200.0) + 10.0, h_pop),
                    |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 227))
                            .stroke(Stroke::new(1.0, border_col))
                            .inner_margin(egui::Margin::same(4))
                            .show(ui, |ui| {
                                for (i, (_, name)) in s.players.iter().enumerate() {
                                    let (rr, _) = ui.allocate_exact_size(
                                        Vec2::new(r_player.width().max(200.0), 20.0),
                                        egui::Sense::hover(),
                                    );
                                    if runtime
                                        .draw_client_button(
                                            ui,
                                            ctx,
                                            s.vfs,
                                            &format!("spec_pl_{i}"),
                                            rr,
                                            name,
                                            false,
                                            true,
                                            self.target_index == i,
                                            "DefaultSmall",
                                            TextAlignment::West,
                                            screen_h,
                                        )
                                        .clicked()
                                    {
                                        self.target_index = i;
                                        self.player_popup = false;
                                    }
                                }
                            });
                    },
                );
        }

        actions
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

struct FlatSpecItem {
    label: String,
    command: String,
    is_toggle: bool,
}

/// The cvar behind a check item: `spec_autodirector` and the `spec_draw` items are commands that
/// toggle another one.
fn toggled_cvar(command: &str) -> &str {
    match command {
        "spec_autodirector" => "spec_autodirector_internal",
        "spec_drawnames" => "spec_drawnames_internal",
        "spec_drawcone" => "spec_drawcone_internal",
        "spec_drawstatus" => "spec_drawstatus_internal",
        other => other,
    }
}

fn flatten_spec_items(items: &[CommandMenuItem]) -> Vec<FlatSpecItem> {
    let mut out = Vec::new();
    for it in items {
        match &it.action {
            CommandMenuAction::Command(cmd) => {
                out.push(FlatSpecItem {
                    label: it.label.clone(),
                    command: cmd.clone(),
                    is_toggle: it.toggle_default.is_some(),
                });
            }
            CommandMenuAction::Submenu(sub) => {
                out.extend(flatten_spec_items(sub));
            }
        }
    }
    out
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
        ui.mode = SpectatorMode::FreeLook;
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "");
        ui.mode = SpectatorMode::ChaseFree;
        ui.update_extra_info(&s);
        assert!(ui.extra_info.contains("de_dust2"), "{}", ui.extra_info);
        s.money = Some(800);
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "$800");
        s.target = None;
        s.money = None;
        ui.update_extra_info(&s);
        assert_eq!(ui.extra_info, "$800");
    }

    #[test]
    fn gap_177_view_combo_entries_come_from_spectcammenu_in_file_order() {
        let tree = CommandMenuTree::parse(SPECTCAMMENU);
        let modes = cam_menu_modes(&tree);
        assert_eq!(
            modes,
            vec![
                ("#Spec_Mode6".to_string(), SpectatorMode::MapOverviewChase),
                ("#Spec_Mode5".to_string(), SpectatorMode::MapOverviewFree),
                ("#Spec_Mode4".to_string(), SpectatorMode::FirstPerson),
                ("#Spec_Mode3".to_string(), SpectatorMode::FreeLook),
                ("#Spec_Mode2".to_string(), SpectatorMode::ChaseFree),
                ("#Spec_Mode1".to_string(), SpectatorMode::ChaseLocked),
            ]
        );
        // The settings menu (`spectatormenu.txt`) has no `spec_mode N` entry that is a camera mode.
        let settings = CommandMenuTree::parse(
            r##""6" "#Valve_Close" "spec_menu 0"
"3" "#Valve_PIP" "spec_mode -1 -1""##,
        );
        assert!(cam_menu_modes(&settings).is_empty());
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
            let (target, _) = ui.observe(hud, names, observed, Some(0));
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

    #[test]
    fn the_menu_hint_comes_when_the_bars_are_filled_and_not_for_players_of_a_team() {
        use cs_clientcore::hud::PlayerScore;
        let mut ui = SpectatorVguiUi::default();
        let mut hud = HudState {
            money: 800,
            message_time: 7.0,
            ..HudState::default()
        };
        let team = |name: &str| PlayerScore {
            team: name.into(),
            ..PlayerScore::default()
        };
        hud.players.insert(1, team("CT"));
        hud.players.insert(2, team("TERRORIST"));
        hud.spec_health = Some((55, 2));
        let names = BTreeMap::from([(0, "me".to_string()), (1, "feel".to_string())]);
        let observe = |ui: &mut SpectatorVguiUi, hud: &mut HudState, slot| {
            hud.spectator_updates += 1;
            let out = ui.observe(hud, &names, slot, Some(0));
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
        ui.show_menu(false, &mut hud, Some(0));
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
        // The open menu needs no hint.
        ui.closed();
        ui.show_menu(true, &mut hud, Some(0));
        assert_eq!(observe(&mut ui, &mut hud, 2).1, 0);
        ui.show_menu(false, &mut hud, Some(0));
        assert_eq!(hud.hud_texts.len(), 1);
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
