//! 1-to-1 Counter-Strike 1.6 `TAB` Scoreboard driven by `Resource/UI/ScoreBoard.res`,
//! `ClientScheme.res`, localization tokens, and `VguiFontAtlas`.

use crate::ui::vgui2::fallback_text::{FontSpec, HintedText};
use crate::ui::vgui2::font_atlas::VguiTextDrawOpts;
use std::collections::BTreeMap;

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::TextAlignment;
use cs_vfs::Vfs;
use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::ui::vgui_assets::ClientPalette;
use crate::ui::vgui2::controls::{ListColumn, VguiListPanelState};
use crate::ui::vgui2::runtime::{VguiRuntime, scheme_color_or};

/// One row of the board, from `ScoreInfo`, `TeamInfo`, `ScoreAttrib` and the userinfo name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreRow {
    pub slot: u8,
    pub name: String,
    pub frags: i16,
    pub deaths: i16,
    pub ping: u16,
    /// `TERRORIST`, `CT`, `SPECTATOR`, `UNASSIGNED` (the `TeamInfo` text).
    pub team: String,
    pub dead: bool,
    pub bomb: bool,
    pub vip: bool,
    /// `ScoreAttrib` bit 3: carries a defuse kit (`#Cstrike_DEFUSE_KIT`).
    pub defuser: bool,
    /// Userinfo `*bot` > 0: the Latency column reads `BOT` while the ping is 0.
    pub bot: bool,
}

/// Which status labels the viewer may see in the Class column (retail
/// `GetPlayerScoreInfo`, client.dll 0x10032070): `(bomb, vip_and_defuse_kit)`.
/// The bomb carrier shows to unassigned/Terrorist viewers (`g_iTeamNumber < 2`), the VIP and kit to
/// unassigned/CT viewers (`0` or `2`); any dead viewer sees all of them.
pub fn score_status_visibility(local_team: Option<&str>, local_dead: bool) -> (bool, bool) {
    // `g_iTeamNumber`: 0 unassigned, 1 Terrorist, 2 CT, 3 spectator.
    let team = match local_team {
        Some("TERRORIST") => 1,
        Some("CT") => 2,
        Some("SPECTATOR") => 3,
        _ => 0,
    };
    (team < 2 || local_dead, team == 2 || team == 0 || local_dead)
}

impl ScoreRow {
    /// The Latency cell of retail `CClientScoreBoardDialog::GetPlayerScoreInfo`
    /// (client.dll 0x10032070): the ping when it is at least 1, `BOT` for a bot, else blank.
    pub fn ping_label(&self) -> String {
        if self.ping >= 1 {
            self.ping.to_string()
        } else if self.bot {
            "BOT".to_string()
        } else {
            String::new()
        }
    }
}

pub struct ScoreboardRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub hostname: &'a str,
    pub map_name: &'a str,
    pub ct_score: i16,
    pub t_score: i16,
    pub players: &'a [ScoreRow],
    pub local_slot: Option<u8>,
    pub short_headers: bool,
    pub show_health: bool,
    pub show_money: bool,
    /// Build 10210 `HealthInfo` map keyed by 1-based `player_id`.
    pub player_health: Option<&'a BTreeMap<u8, i32>>,
    /// Build 10210 `Account` map keyed by 1-based `player_id`.
    pub player_money: Option<&'a BTreeMap<u8, i32>>,
    pub fallback_palette: ClientPalette,
}

fn loc_or(loc: Option<&LocalizationTable>, token: &str, fallback: &str) -> String {
    if let Some(l) = loc {
        let res = l.resolve(token);
        if !res.is_empty() && !res.starts_with('#') {
            return res.to_string();
        }
    }
    fallback.to_string()
}

fn format_team_count(loc: Option<&LocalizationTable>, title: &str, count: usize) -> String {
    let key = if count == 1 {
        "#Cstrike_ScoreBoard_Player"
    } else {
        "#Cstrike_ScoreBoard_Players"
    };
    if let Some(l) = loc {
        let tmpl = l.resolve(key);
        if !tmpl.is_empty() && !tmpl.starts_with('#') {
            return tmpl
                .replace("%s1", title)
                .replace("%s2", &count.to_string());
        }
    }
    let noun = if count == 1 { "player" } else { "players" };
    format!("{title}    -   {count} {noun}")
}

/// Retail's proportional scaling (`vgui2` `GetProportionalScaledValue`): 480 units high, cut to
/// whole pixels.
fn prop(units: u32, screen_h: f32) -> f32 {
    (f64::from(units) * f64::from(screen_h.max(240.0)) / 480.0).floor() as f32
}

/// The centred `CClientScoreBoardDialog`, `520 x 340` units (client.dll 0x100aeda0 moves it to the
/// centre each time it opens).
pub fn scoreboard_rect(screen: Rect) -> Rect {
    let w = prop(520, screen.height()).min((screen.width() - 16.0).max(200.0));
    let h = prop(340, screen.height()).min((screen.height() - 16.0).max(160.0));
    centred(screen, w, h)
}

fn centred(screen: Rect, w: f32, h: f32) -> Rect {
    let x = screen.left() + ((screen.width() - w) * 0.5).floor();
    let y = screen.top() + ((screen.height() - h) * 0.5).floor();
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
}

/// Column places inside a section, from its left edge (client.dll 0x10031750 and 0x100319b0).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Columns {
    /// Left edges of the text columns.
    name: f32,
    class: f32,
    /// Right edges of the numbers.
    health: f32,
    money: f32,
    frags: f32,
    deaths: f32,
    ping: f32,
}

impl Columns {
    /// `health` and `money` say whether these columns have a width yet: retail opens them one
    /// refresh after the first value came in, and until then the name column has their space.
    fn new(screen_h: f32, short: bool, health: bool, money: bool) -> Self {
        let avatar = avatar_size(screen_h) * 56.0 / 32.0;
        let (base, health_units) = if short {
            (178 + 58, 38)
        } else {
            (163 + 46, 41)
        };
        // With short headers the name keeps 3 units after the health column opened.
        let health_rest = match (health, short) {
            (false, _) => health_units,
            (true, true) => 3,
            (true, false) => 0,
        };
        let name_width =
            prop(base + if money { 0 } else { 57 } + health_rest, screen_h) - avatar.floor();
        let name = avatar.floor();
        let class = name + name_width + 5.0;
        let mut right = class + prop(56, screen_h);
        let mut column = |units: u32| {
            right += prop(units, screen_h);
            right
        };
        Self {
            name,
            class,
            health: column(if health { health_units } else { 0 }),
            money: column(if money { 57 } else { 0 }),
            frags: column(if short { 38 } else { 45 }),
            deaths: column(if short { 38 } else { 46 }),
            ping: column(if short { 38 } else { 50 }),
        }
    }
}

/// The height of a Steam avatar (client.dll 0x10031f20); its column is 56/32 of it.
fn avatar_size(screen_h: f32) -> f32 {
    if screen_h < 600.0 {
        21.0
    } else if screen_h < 768.0 {
        23.0
    } else {
        32.0
    }
}

/// Height of a player's line in units (client.dll 0x100335b0).
fn line_units(players: usize) -> u32 {
    match players {
        0..=17 => 21,
        18..=23 => 15,
        _ => 11,
    }
}

/// The dialog's rounded frame (client.dll 0x10032560): the corners are pictures of 10 pixels at
/// every resolution. The right and the bottom line lie one pixel outside of the filled panel.
fn paint_round_frame(
    ctx: &egui::Context,
    painter: &egui::Painter,
    runtime: &mut VguiRuntime,
    vfs: Option<&Vfs>,
    rect: Rect,
    fill: Color32,
    border: Color32,
) {
    const CORNER: f32 = 10.0;
    let frame = rect;
    let rect = Rect::from_min_max(frame.min, frame.max - Vec2::splat(1.0));
    let at = |x: f32, y: f32| Pos2::new(x, y);
    let mut corners = Vec::with_capacity(8);
    for (small, colour) in [
        ("", Color32::from_white_alpha(fill.a())),
        ("small_", border),
    ] {
        for (side, x, y) in [
            ("nw", rect.left(), rect.top()),
            ("ne", rect.right() - CORNER, rect.top()),
            ("sw", rect.left(), rect.bottom() - CORNER),
            ("se", rect.right() - CORNER, rect.bottom() - CORNER),
        ] {
            let path = format!("gfx/vgui/round_corner_{small}{side}");
            if let Some(tex) = runtime.ensure_scaled_texture(ctx, vfs, &path, Vec2::splat(CORNER)) {
                corners.push((
                    tex,
                    Rect::from_min_size(at(x, y), Vec2::splat(CORNER)),
                    colour,
                ));
            }
        }
    }
    if corners.len() < 8 {
        painter.rect(
            frame,
            CornerRadius::same(CORNER as u8),
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        return;
    }
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32, colour: Color32| {
        painter.rect_filled(Rect::from_min_max(at(x0, y0), at(x1, y1)), 0.0, colour);
    };
    quad(l + CORNER, t, r - CORNER, t + CORNER, fill);
    quad(l, t + CORNER, r, b - CORNER, fill);
    quad(l + CORNER, b - CORNER, r - CORNER, b, fill);
    // Retail makes every line one pixel longer than the gap between the corners.
    quad(l + CORNER, t, r - CORNER + 1.0, t + 1.0, border);
    quad(l + CORNER, b, r - CORNER + 1.0, b + 1.0, border);
    quad(l, t + CORNER, l + 1.0, b - CORNER + 1.0, border);
    quad(r, t + CORNER, r + 1.0, b - CORNER + 1.0, border);
    let uv = Rect::from_min_max(at(0.0, 0.0), at(1.0, 1.0));
    for (tex, place, colour) in corners {
        painter.image(tex.id(), place, uv, colour);
    }
}

/// One section of the list: a heading with a line under it, then the players.
struct Section<'a> {
    heading: String,
    score: String,
    ping: String,
    /// Heading text and line.
    colours: (Color32, Color32),
    rows: Vec<&'a ScoreRow>,
    row_colour: Color32,
    /// The spectators' section only has the name column.
    numbers: bool,
}

/// The player is a Terrorist, a Counter-Terrorist or a spectator.
fn has_team(row: &ScoreRow) -> bool {
    matches!(row.team.as_str(), "TERRORIST" | "CT" | "SPECTATOR")
}

/// How long the health and money values are drawn without columns of their own: the client gives
/// them a width at the first refresh after they came in, and refreshes once a second.
const REFRESH_SECONDS: f64 = 1.0;

/// Draw the `TAB` scoreboard like `CCSClientScoreBoardDialog` with its `SectionedListPanel`.
pub fn show_scoreboard_vgui(
    ctx: &egui::Context,
    runtime: &mut VguiRuntime,
    s: &ScoreboardRenderCtx<'_>,
) {
    let screen = ctx.content_rect();
    let screen_h = screen.height().round().max(480.0) as u32;
    let height = screen.height();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_vgui_scoreboard"),
    ));

    let scheme = &runtime.client_scheme;
    let border_col = scheme_color_or(
        scheme,
        "BorderBright",
        Color32::from_rgba_unmultiplied(188, 112, 0, 128),
    );
    let bg_col = scheme_color_or(
        scheme,
        "ListBG",
        Color32::from_rgba_unmultiplied(0, 0, 0, 128),
    );
    let bright_col = scheme_color_or(scheme, "BrightControlText", s.fallback_palette.base_text);
    let divider_col = scheme_color_or(scheme, "BorderDark", border_col);
    let fonts = scheme.fonts.clone();

    // Values the server sent; the client keeps -1 for the players it knows nothing about.
    let value = |map: Option<&BTreeMap<u8, i32>>, row: &ScoreRow| {
        map.and_then(|m| m.get(&row.slot.saturating_add(1)))
            .copied()
            .filter(|&v| v >= 0)
    };
    let health_of =
        |row: &ScoreRow| value(s.player_health, row).filter(|_| s.show_health && !row.dead);
    let money_of = |row: &ScoreRow| value(s.player_money, row).filter(|_| s.show_money);
    // A player who has not picked a team opens no column (client.dll 0x10032070).
    let mut on_a_team = s.players.iter().filter(|p| has_team(p));
    let has_health = on_a_team.clone().any(|p| health_of(p).is_some());
    let has_money = on_a_team.any(|p| money_of(p).is_some());
    let now = ctx.input(|i| i.time);
    let (health_open, money_open) = ctx.data_mut(|d| {
        // Map and the times the first health and money value were shown.
        type Seen = (String, Option<f64>, Option<f64>);
        let seen: &mut Seen = d.get_temp_mut_or_default(egui::Id::unique("cs16_scoreboard_seen"));
        if seen.0 != s.map_name {
            *seen = (s.map_name.to_string(), None, None);
        }
        let open = |first: &mut Option<f64>, has: bool| {
            if has {
                first.get_or_insert(now);
            }
            first.is_some_and(|t| now - t >= REFRESH_SECONDS)
        };
        (
            open(&mut seen.1, has_health) && s.show_health,
            open(&mut seen.2, has_money) && s.show_money,
        )
    });
    // The own line gets its light band with the first refresh after the board was opened.
    let own_marked = ctx.data_mut(|d| {
        // The time the board was opened and the time of the last frame with it.
        let shown: &mut (f64, f64) =
            d.get_temp_mut_or_insert_with(egui::Id::unique("cs16_scoreboard_open"), || (now, now));
        if now - shown.1 > 0.25 {
            shown.0 = now;
        }
        shown.1 = now;
        now - shown.0 >= REFRESH_SECONDS
    });
    if (has_health && !health_open) || (has_money && !money_open) || !own_marked {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    let columns = Columns::new(height, s.short_headers, health_open, money_open);

    let mut sections = Vec::with_capacity(3);
    for (token, fallback, team, rounds, colour) in [
        (
            "#Cstrike_ScoreBoard_Ter",
            "Terrorists",
            "TERRORIST",
            s.t_score,
            Color32::from_rgb(255, 64, 64),
        ),
        (
            "#Cstrike_ScoreBoard_CT",
            "Counter-Terrorists",
            "CT",
            s.ct_score,
            Color32::from_rgb(153, 204, 255),
        ),
    ] {
        let mut rows: Vec<&ScoreRow> = s.players.iter().filter(|p| p.team == team).collect();
        rows.sort_by_key(|p| (std::cmp::Reverse(p.frags), p.deaths));
        let pings: u32 = rows.iter().map(|p| u32::from(p.ping)).sum();
        let ping = pings / rows.len().max(1) as u32;
        sections.push(Section {
            heading: format_team_count(s.loc, &loc_or(s.loc, token, fallback), rows.len()),
            score: rounds.to_string(),
            ping: if ping >= 1 {
                ping.to_string()
            } else {
                String::new()
            },
            colours: (colour, colour),
            rows,
            row_colour: colour,
            numbers: true,
        });
    }
    sections.push(Section {
        heading: loc_or(s.loc, "#Spectators", "Spectators"),
        score: String::new(),
        ping: String::new(),
        colours: (bright_col, divider_col),
        rows: s
            .players
            .iter()
            .filter(|p| p.team != "CT" && p.team != "TERRORIST")
            .collect(),
        row_colour: Color32::from_rgb(255, 178, 0),
        numbers: false,
    });
    sections.retain(|section| !section.rows.is_empty());

    let size_of = |runtime: &mut VguiRuntime, text: &str| {
        runtime.font_atlas.measure_text(
            ctx,
            s.vfs,
            &fonts,
            "client",
            "DefaultVerySmall",
            screen_h,
            text,
        )
    };
    let font_h = size_of(runtime, "0").y;
    let heading_h = font_h + 7.0;
    let line_h = prop(line_units(s.players.len()), height);
    let content: f32 = sections
        .iter()
        .map(|section| heading_h + line_h * section.rows.len() as f32 + 8.0)
        .sum::<f32>()
        + 5.0
        + heading_h
        + 8.0;
    // The dialog grows with its list.
    let base = scoreboard_rect(screen);
    let rect = if content > base.height() {
        centred(screen, base.width(), content)
    } else {
        base
    };
    paint_round_frame(ctx, &painter, runtime, s.vfs, rect, bg_col, border_col);

    let left = rect.left() + 5.0;
    let width = rect.width() - 10.0;
    let text = |runtime: &mut VguiRuntime, font: &str, x: f32, y: f32, t: &str, colour| {
        runtime.font_atlas.paint_text(
            &painter,
            ctx,
            s.vfs,
            &fonts,
            "client",
            font,
            screen_h,
            Rect::from_min_size(Pos2::new(x, y), Vec2::new(4096.0, 256.0)),
            t,
            colour,
            VguiTextDrawOpts {
                align: TextAlignment::NorthWest,
                process_hotkey: false,
                proportional_scale: true,
            },
        );
    };
    let cell = |runtime: &mut VguiRuntime, right: f32, y: f32, t: &str, colour| {
        if !t.is_empty() {
            let w = size_of(runtime, t).x;
            text(runtime, "DefaultVerySmall", left + right - w, y, t, colour);
        }
    };
    let line = |y: f32, colour| {
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(left + 1.0, y + heading_h - 2.0),
                Vec2::new(width - 3.0, 1.0),
            ),
            0.0,
            colour,
        );
    };

    let heading_text = ((heading_h - font_h) * 0.5).floor();
    let mut y = rect.top() + 5.0;
    let header = |token: &str, long: &str, short: &str| {
        if s.short_headers {
            short.to_string()
        } else {
            loc_or(s.loc, token, long)
        }
    };
    let mut titles = vec![
        (columns.frags, header("#PlayerScore", "Score", "S")),
        (columns.deaths, header("#PlayerDeath", "Deaths", "D")),
        (columns.ping, header("#PlayerPing", "Latency", "Ping")),
    ];
    if health_open {
        titles.push((columns.health, header("#Cstrike_HEALTH", "HP", "HP")));
    }
    if money_open {
        titles.push((columns.money, header("#Cstrike_ACCOUNT", "Money", "$")));
    }
    for (right, title) in &titles {
        cell(runtime, *right, y + heading_text, title, bright_col);
    }
    line(y, divider_col);
    y += heading_h + 8.0;

    let status = [
        loc_or(s.loc, "#Cstrike_DEAD", "Dead"),
        loc_or(s.loc, "#Cstrike_BOMB", "Bomb"),
        loc_or(s.loc, "#Cstrike_VIP", "VIP"),
        loc_or(s.loc, "#Cstrike_DEFUSE_KIT", "D. Kit"),
    ];
    let row_text = ((line_h - font_h) * 0.5).floor();
    let mut names = Vec::new();
    for section in &sections {
        let (text_col, line_col) = section.colours;
        names.push((
            columns.name,
            y + heading_text,
            section.heading.clone(),
            text_col,
        ));
        cell(
            runtime,
            columns.frags,
            y + heading_text,
            &section.score,
            text_col,
        );
        cell(
            runtime,
            columns.ping,
            y + heading_text,
            &section.ping,
            text_col,
        );
        line(y, line_col);
        y += heading_h;
        for p in &section.rows {
            // Who has not picked a team stands grey among the spectators (0x100aeb60).
            let colour = if section.numbers || has_team(p) {
                section.row_colour
            } else {
                Color32::from_rgb(204, 204, 204)
            };
            let ty = y + row_text;
            if own_marked && s.local_slot == Some(p.slot) {
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, line_h)),
                    0.0,
                    Color32::from_white_alpha(25),
                );
            }
            y += line_h;
            let room = columns.class - 5.0 - columns.name - 2.0;
            let mut name = p.name.clone();
            if size_of(runtime, &name).x > room {
                while !name.is_empty() && size_of(runtime, &format!("{name}...")).x > room {
                    name.pop();
                }
                name.push_str("...");
            }
            names.push((columns.name, ty, name, colour));
            if !section.numbers {
                continue;
            }
            let mark = [p.dead, p.bomb, p.vip, p.defuser];
            if let Some(i) = mark.iter().position(|&set| set) {
                names.push((columns.class, ty, status[i].clone(), colour));
            }
            if let Some(hp) = health_of(p) {
                cell(runtime, columns.health, ty, &hp.to_string(), colour);
            }
            if let Some(money) = money_of(p) {
                cell(runtime, columns.money, ty, &format!("${money}"), colour);
            }
            cell(runtime, columns.frags, ty, &p.frags.to_string(), colour);
            cell(runtime, columns.deaths, ty, &p.deaths.to_string(), colour);
            cell(runtime, columns.ping, ty, &p.ping_label(), colour);
        }
        y += 8.0;
    }
    for (x, ty, t, colour) in &names {
        text(runtime, "DefaultVerySmall", left + x, *ty, t, *colour);
    }

    // The label starts with a blank in the hardware renderers (client.dll 0x10032a10).
    text(
        runtime,
        "Default",
        rect.left() + prop(3, height),
        rect.top() + prop(2, height),
        &format!(" {}", s.hostname),
        bright_col,
    );
}

/// Standalone scoreboard entry point (used by `cs-web` and headless tests without `VguiRuntime`).
#[allow(clippy::too_many_arguments)]
pub fn show_scoreboard(
    ctx: &egui::Context,
    hostname: &str,
    _map_name: &str,
    ct_score: i16,
    t_score: i16,
    players: &[ScoreRow],
    local_slot: Option<u8>,
    cp: ClientPalette,
) {
    let screen = ctx.content_rect();
    let s_h = (screen.height() / 480.0).max(0.5);
    let rect = scoreboard_rect(screen);

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_vgui_scoreboard"),
    ));

    let border_col = Color32::from_rgba_unmultiplied(
        cp.border_bright.r(),
        cp.border_bright.g(),
        cp.border_bright.b(),
        128,
    );
    let bg_col = Color32::from_rgba_unmultiplied(0, 0, 0, 128);
    let r = (8.0 * s_h).round().clamp(4.0, 16.0) as u8;

    painter.rect(
        rect,
        CornerRadius::same(r),
        bg_col,
        Stroke::new(1.0, border_col),
        StrokeKind::Inside,
    );

    let font_row = FontSpec::proportional((9.5 * s_h).clamp(11.0, 16.0));
    let line_x0 = rect.left() + 6.0;
    let line_x1 = rect.right() - 6.0;
    let x_name = rect.left() + (38.0 * s_h).round();
    let x_score = rect.right() - (107.0 * s_h).round();
    let x_deaths = rect.right() - (61.0 * s_h).round();
    let x_ping = rect.right() - (11.5 * s_h).round();
    let x_status = x_score - (76.0 * s_h).round();

    let top_y = rect.top() + (3.5 * s_h).round();
    painter.hinted_text(
        Pos2::new(rect.left() + (6.5 * s_h).round(), top_y),
        egui::Align2::LEFT_TOP,
        hostname,
        font_row,
        cp.title_text,
    );
    painter.hinted_text(
        Pos2::new(x_score, top_y),
        egui::Align2::RIGHT_TOP,
        "Score",
        font_row,
        cp.base_text,
    );
    painter.hinted_text(
        Pos2::new(x_deaths, top_y),
        egui::Align2::RIGHT_TOP,
        "Deaths",
        font_row,
        cp.base_text,
    );
    painter.hinted_text(
        Pos2::new(x_ping, top_y),
        egui::Align2::RIGHT_TOP,
        "Latency",
        font_row,
        cp.base_text,
    );

    let hdr_line_y = rect.top() + (13.2 * s_h).round();
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(line_x0, hdr_line_y),
            Vec2::new(line_x1 - line_x0, 1.0),
        ),
        0.0,
        border_col,
    );
    let mut y = hdr_line_y + (6.5 * s_h).round();
    let local_row_bg = Color32::from_rgba_unmultiplied(255, 255, 255, 18);

    let row_h = (13.5 * s_h).round().max(14.0);
    let teams = [
        ("Counter-Terrorists", "CT", ct_score, cp.team_ct),
        ("Terrorists", "TERRORIST", t_score, cp.team_t),
    ];

    for (title, team, team_rounds, col) in teams {
        let mut team_players: Vec<&ScoreRow> = players.iter().filter(|p| p.team == team).collect();
        if team_players.is_empty() {
            continue;
        }
        team_players.sort_by(|a, b| b.frags.cmp(&a.frags).then(a.deaths.cmp(&b.deaths)));

        let noun = if team_players.len() == 1 {
            "player"
        } else {
            "players"
        };
        painter.hinted_text(
            Pos2::new(x_name, y),
            egui::Align2::LEFT_TOP,
            format!("{title}    -   {} {noun}", team_players.len()),
            font_row,
            col,
        );
        painter.hinted_text(
            Pos2::new(x_score, y),
            egui::Align2::RIGHT_TOP,
            team_rounds.to_string(),
            font_row,
            cp.base_text,
        );
        let team_line_y = y + (9.7 * s_h).round();
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(line_x0, team_line_y),
                Vec2::new(line_x1 - line_x0, 1.0),
            ),
            0.0,
            col,
        );
        y = team_line_y + (7.5 * s_h).round();

        for p in team_players {
            if y + row_h > rect.bottom() - 8.0 * s_h {
                break;
            }
            if local_slot == Some(p.slot) {
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(line_x0, y), Vec2::new(line_x1 - line_x0, row_h)),
                    0.0,
                    local_row_bg,
                );
            }
            let row_col = if !p.dead {
                col
            } else {
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 155)
            };
            painter.hinted_text(
                Pos2::new(x_name, y),
                egui::Align2::LEFT_TOP,
                &p.name,
                font_row,
                row_col,
            );
            let status = if p.dead {
                "Dead"
            } else if p.bomb {
                "Bomb"
            } else if p.vip {
                "VIP"
            } else if p.defuser {
                "Defuse Kit"
            } else {
                ""
            };
            if !status.is_empty() {
                painter.hinted_text(
                    Pos2::new(x_status, y),
                    egui::Align2::LEFT_TOP,
                    status,
                    font_row,
                    row_col,
                );
            }
            painter.hinted_text(
                Pos2::new(x_score, y),
                egui::Align2::RIGHT_TOP,
                p.frags.to_string(),
                font_row,
                row_col,
            );
            painter.hinted_text(
                Pos2::new(x_deaths, y),
                egui::Align2::RIGHT_TOP,
                p.deaths.to_string(),
                font_row,
                row_col,
            );
            painter.hinted_text(
                Pos2::new(x_ping, y),
                egui::Align2::RIGHT_TOP,
                p.ping_label(),
                font_row,
                row_col,
            );
            y += row_h;
        }
        y += (10.0 * s_h).round();
    }

    let specs: Vec<&ScoreRow> = players
        .iter()
        .filter(|p| p.team != "CT" && p.team != "TERRORIST")
        .collect();
    if !specs.is_empty() && y + row_h * 2.0 <= rect.bottom() {
        let spec_col = Color32::from_rgb(204, 204, 204);
        let noun = if specs.len() == 1 {
            "player"
        } else {
            "players"
        };
        painter.hinted_text(
            Pos2::new(x_name, y),
            egui::Align2::LEFT_TOP,
            format!("Spectators    -   {} {noun}", specs.len()),
            font_row,
            cp.base_text,
        );
        let spec_line_y = y + (9.7 * s_h).round();
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(line_x0, spec_line_y),
                Vec2::new(line_x1 - line_x0, 1.0),
            ),
            0.0,
            border_col,
        );
        y = spec_line_y + (7.5 * s_h).round();
        for p in specs {
            if y + row_h > rect.bottom() - 4.0 {
                break;
            }
            if local_slot == Some(p.slot) {
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(line_x0, y), Vec2::new(line_x1 - line_x0, row_h)),
                    0.0,
                    local_row_bg,
                );
            }
            painter.hinted_text(
                Pos2::new(x_name, y),
                egui::Align2::LEFT_TOP,
                &p.name,
                font_row,
                spec_col,
            );
            painter.hinted_text(
                Pos2::new(x_ping, y),
                egui::Align2::RIGHT_TOP,
                p.ping_label(),
                font_row,
                spec_col,
            );
            y += row_h;
        }
    }
}

/// Build a sortable VGUI2 `ListPanel` model matching `ScoreBoard.res` columns.
pub fn scoreboard_to_list_panel(players: &[ScoreRow], muted_mask: u32) -> VguiListPanelState {
    let mut state = VguiListPanelState {
        columns: vec![
            ListColumn {
                name: "Player".into(),
                width: 180,
            },
            ListColumn {
                name: "Team".into(),
                width: 90,
            },
            ListColumn {
                name: "Score".into(),
                width: 56,
            },
            ListColumn {
                name: "Deaths".into(),
                width: 56,
            },
            ListColumn {
                name: "Voice".into(),
                width: 64,
            },
        ],
        ..Default::default()
    };
    state.rows = players
        .iter()
        .map(|p| {
            let muted = p.slot < 32 && (muted_mask & (1u32 << p.slot)) != 0;
            vec![
                p.name.clone(),
                p.team.clone(),
                p.frags.to_string(),
                p.deaths.to_string(),
                if muted { "Muted".into() } else { "OK".into() },
            ]
        })
        .collect();
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places measured in a 1280x800 capture of the retail scoreboard; its section starts at 212.
    #[test]
    fn columns_match_the_retail_scoreboard() {
        let closed = Columns::new(800.0, false, false, false);
        let at = [
            closed.name,
            closed.class,
            closed.health,
            closed.money,
            closed.frags,
            closed.deaths,
            closed.ping,
        ]
        .map(|x| x + 212.0);
        assert_eq!(at, [268.0, 728.0, 821.0, 821.0, 896.0, 972.0, 1055.0]);
        let open = Columns::new(800.0, false, true, true);
        assert!(open.class < closed.class && open.health < open.money);
        assert!((open.ping - closed.ping).abs() <= 2.0);
    }

    /// client.dll 0x10032070: a player without a team opens no column, whatever it has.
    #[test]
    fn a_player_without_a_team_opens_no_money_column() {
        let money_shown = |team: &str| {
            let row = ScoreRow {
                slot: 0,
                name: "Someone".into(),
                frags: 0,
                deaths: 0,
                ping: 20,
                team: team.into(),
                dead: true,
                bomb: false,
                vip: false,
                defuser: false,
                bot: false,
            };
            let ctx = egui::Context::default();
            let mut runtime = VguiRuntime::new();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                show_scoreboard_vgui(
                    ui.ctx(),
                    &mut runtime,
                    &ScoreboardRenderCtx {
                        vfs: None,
                        loc: None,
                        hostname: "",
                        map_name: "de_dust2",
                        ct_score: 0,
                        t_score: 0,
                        players: std::slice::from_ref(&row),
                        local_slot: Some(0),
                        short_headers: false,
                        show_health: true,
                        show_money: true,
                        player_health: None,
                        player_money: Some(&BTreeMap::from([(1, 800)])),
                        fallback_palette: ClientPalette::from(
                            cs_assets::scheme::ClientVguiColors::default(),
                        ),
                    },
                );
            });
            out.textures_delta.clear();
            ctx.data(|d| {
                d.get_temp::<(String, Option<f64>, Option<f64>)>(egui::Id::unique(
                    "cs16_scoreboard_seen",
                ))
            })
            .unwrap()
            .2
            .is_some()
        };
        assert!(money_shown("TERRORIST") && money_shown("CT") && money_shown("SPECTATOR"));
        assert!(!money_shown("UNASSIGNED") && !money_shown(""));
    }

    #[test]
    fn lines_get_lower_with_more_players() {
        assert_eq!(
            [1, 17, 18, 23, 24, 32].map(line_units),
            [21, 21, 15, 15, 11, 11]
        );
    }
}
