//! The window "Servers" with its six pages (`CServerBrowserDialog` and `CBaseGamesPage` of
//! ServerBrowser.dll, 0x100102d0 and 0x10001080).

use std::cell::RefCell;
use std::cmp::Ordering;

use cs_assets::scheme::LocalizationTable;
use egui::{Key, Order, Rect, Sense, Vec2};

use super::{
    COLUMNS, Column, PING_FILTER_OPTIONS, RefreshTarget, SecureFilter, ServerBrowserEntry,
    ServerBrowserRenderCtx, ServerBrowserTab, ServerBrowserUi, add_server, info, is_silent,
    players_of,
};
use crate::ui::SizedArea;
use crate::ui::screens::menu_windows::{MenuWindow, has_keys};
use crate::ui::vgui2::{
    ComboRows, ListEvents, MenuRow, TrackerColumn, TrackerCtx, TrackerForm, TrackerListView,
    VguiRuntime, WindowParts, draw_property_sheet, draw_tracker_list_view,
    draw_tracker_window_with, localized, moved_window,
};

const WINDOW_RES: &str = "servers/DialogServerBrowser.res";
const PAGE_RES: &str = "servers/InternetGamesPage.res";
const FILTERS_RES: &str = "servers/InternetGamesPage_Filters.res";

/// The name of its area in egui.
pub(super) const AREA: &str = "cs16_vgui_server_browser";

/// The sizes that the layout files are applied to (0x100102d0, 0x10004920). The window is never
/// smaller.
const WINDOW: [f32; 2] = [640.0, 384.0];
const PAGE: [f32; 2] = [624.0, 278.0];
const TAB_WIDTH: f32 = 72.0;

const TABS: [(&str, &str); 6] = [
    ("#ServerBrowser_InternetTab", "Internet"),
    ("#ServerBrowser_FavoritesTab", "Favorites"),
    ("#ServerBrowser_HistoryTab", "History"),
    ("#ServerBrowser_SpectateTab", "Spectate"),
    ("#ServerBrowser_LanTab", "Lan"),
    ("#ServerBrowser_FriendsTab", "Friends"),
];

const PASSWORD: &[&str] = &["servers/icon_password"];
const SECURE: &[&str] = &["servers/icon_robotron"];

/// A column of the lists: its unscaled width, its title and the picture in place of it (0x10001080).
struct Head {
    column: Column,
    width: f32,
    token: &'static str,
    name: &'static str,
    icon: &'static str,
    pictures: &'static [&'static str],
}

const fn head(column: Column, width: f32, token: &'static str, name: &'static str) -> Head {
    Head {
        column,
        width,
        token,
        name,
        icon: "",
        pictures: &[],
    }
}

const HEADS: [Head; COLUMNS] = [
    Head {
        icon: "servers/icon_password_column",
        pictures: PASSWORD,
        ..head(
            Column::Password,
            16.0,
            "#ServerBrowser_Password",
            "Password",
        )
    },
    Head {
        icon: "servers/icon_bots_column",
        ..head(Column::Bots, 20.0, "#ServerBrowser_Bots", "Bots")
    },
    Head {
        icon: "servers/icon_robotron_column",
        pictures: SECURE,
        ..head(Column::Secure, 16.0, "#ServerBrowser_Secure", "Secure")
    },
    head(Column::Players, 55.0, "#ServerBrowser_Players", "Players"),
    head(Column::Name, 50.0, "#ServerBrowser_Servers", "Servers"),
    head(Column::Game, 112.0, "#ServerBrowser_Game", "Game"),
    head(Column::Map, 90.0, "#ServerBrowser_Map", "Map"),
    head(Column::Ping, 55.0, "#ServerBrowser_Latency", "Latency"),
    head(
        Column::Address,
        64.0,
        "#ServerBrowser_IPAddress",
        "IP Address",
    ),
    head(
        Column::LastPlayed,
        100.0,
        "#ServerBrowser_LastPlayed",
        "Last played",
    ),
];

/// How two servers stand in a column that is sorted upwards. The best ones come first.
pub(super) fn compare(
    column: Column,
    [a, b]: [&ServerBrowserEntry; 2],
    [bots_a, bots_b]: [u8; 2],
    [last_a, last_b]: [u64; 2],
) -> Ordering {
    let text = |a: &str, b: &str| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase());
    let name = |e: &ServerBrowserEntry| {
        let own = if e.name.is_empty() { &e.addr } else { &e.name };
        own.to_ascii_lowercase()
    };
    match column {
        Column::Password => b.password.cmp(&a.password),
        Column::Bots => bots_b.cmp(&bots_a),
        Column::Secure => b.vac.cmp(&a.vac),
        Column::Players => {
            let people = players_of(b, bots_b).cmp(&players_of(a, bots_a));
            people.then(b.max_players.cmp(&a.max_players))
        }
        Column::Name => name(a).cmp(&name(b)),
        Column::Game => text(&a.game, &b.game),
        Column::Map => text(&a.map, &b.map),
        Column::Ping => a.ping_ms.cmp(&b.ping_ms),
        Column::Address => {
            let number = |e: &ServerBrowserEntry| e.addr.parse::<std::net::SocketAddr>().ok();
            number(a)
                .cmp(&number(b))
                .then_with(|| text(&a.addr, &b.addr))
        }
        Column::LastPlayed => last_b.cmp(&last_a),
    }
}

/// The menu that is open over a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum OpenMenu {
    #[default]
    Server,
    Columns,
}

/// What the player wants from the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    Connect,
    ShowInfo,
    /// Asks this server again.
    RefreshOne,
    AddFavorite,
    RemoveFavorite,
    RemoveHistory,
    AddByAddress,
    AddCurrent,
    /// A new list.
    Refresh,
    /// The servers of the list again.
    RefreshListed,
    Stop,
}

impl ServerBrowserUi {
    /// Where the window stands on the screen.
    fn window_place(&mut self, tc: &TrackerCtx<'_>) -> Rect {
        let screen = tc.ctx.content_rect();
        let size = self.resolve_dialog_size(screen.size(), tc.scale);
        let middle = screen.min + ((screen.size() - size) * 0.5).floor();
        moved_window(
            screen,
            Rect::from_min_size(middle, size),
            &mut self.drag_offset,
        )
    }

    /// Which of the windows here is in front and has the keys: the newest one, or the one that was
    /// clicked.
    fn follow_front(&mut self, ctx: &egui::Context) {
        let open = [
            (AREA, true),
            (add_server::AREA, self.add_server.is_some()),
            (info::AREA, self.game_info.is_some()),
        ];
        let open = open.into_iter().filter(|(_, open)| *open);
        let open: Vec<&'static str> = open.map(|(area, _)| area).collect();
        let pressed = ctx.input(|i| {
            let at = i.pointer.interact_pos();
            at.filter(|_| i.pointer.any_pressed())
        });
        let clicked = pressed.and_then(|at| ctx.layer_id_at(at));
        let is = |area: &&&str| clicked.is_some_and(|layer| layer.id == egui::Id::unique(**area));
        if let Some(area) = open.iter().find(is) {
            self.front = area;
        }
        if !open.contains(&self.front) {
            self.front = open[open.len() - 1];
        }
    }

    /// The edges and corners of the window that make it larger (`vgui2::Frame`, its grips).
    fn resize(&mut self, ui: &egui::Ui, tc: &TrackerCtx<'_>, window: Rect) {
        let ways = [
            (-1.0, 0.0),
            (1.0, 0.0),
            (0.0, -1.0),
            (0.0, 1.0),
            (-1.0, -1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
            (1.0, 1.0),
        ];
        let screen = tc.ctx.content_rect();
        for (i, (x, y)) in ways.into_iter().enumerate() {
            let thick = tc.t(match (x, y) {
                (1.0, 1.0) => 18.0,
                (0.0, _) | (_, 0.0) => 5.0,
                _ => 8.0,
            });
            let span = |min: f32, max: f32, way: f32| {
                if way < 0.0 {
                    (min, min + thick)
                } else if way > 0.0 {
                    (max - thick, max)
                } else {
                    (min, max)
                }
            };
            let across = span(window.left(), window.right(), x);
            let down = span(window.top(), window.bottom(), y);
            let place = Rect::from_x_y_ranges(across.0..=across.1, down.0..=down.1);
            let grip = ui.interact(place, ui.scope_id().with(("size", i)), Sense::DRAG);
            if grip.hovered() || grip.dragged() {
                use egui::CursorIcon::{ResizeHorizontal, ResizeNeSw, ResizeNwSe, ResizeVertical};
                tc.ctx.set_cursor_icon(match (x != 0.0, y != 0.0) {
                    (true, false) => ResizeHorizontal,
                    (false, true) => ResizeVertical,
                    _ if x == y => ResizeNwSe,
                    _ => ResizeNeSw,
                });
            }
            let Some(at) = ui.input(|i| i.pointer.interact_pos()) else {
                continue;
            };
            if grip.drag_started() {
                self.size_from = (window, at);
            }
            // The last way of the pointer may come together with the end.
            if !grip.dragged() && !grip.drag_stopped() {
                continue;
            }
            let (from, start) = self.size_from;
            let by = at - start;
            let least = Vec2::new(tc.t(WINDOW[0]), tc.t(WINDOW[1])).min(screen.size());
            let size = from.size() + Vec2::new(by.x * x, by.y * y);
            let size = size.clamp(least, screen.size());
            let more = size - from.size();
            let min = from.min - Vec2::new(more.x * x.min(0.0).abs(), more.y * y.min(0.0).abs());
            let middle = screen.min + ((screen.size() - size) * 0.5).floor();
            self.custom_size = Some(size);
            self.drag_offset = min - middle;
        }
    }

    /// Draws the window and those that belong to it. Gives the address to connect to.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        s: &ServerBrowserRenderCtx<'_>,
    ) -> Option<String> {
        if !self.open {
            self.stop_refresh();
            self.drawn = None;
            return None;
        }
        self.poll_refresh();
        if self.is_refreshing() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if let Some(v) = s.vfs {
            for file in [WINDOW_RES, PAGE_RES, FILTERS_RES] {
                runtime.load_res(v, file);
            }
        }
        let now = ctx.cumulative_pass_nr();
        let fresh = self.drawn.is_none_or(|(last, _)| last + 1 < now);
        if fresh || self.drawn.is_some_and(|(_, tab)| tab != self.tab) {
            self.stop_refresh();
            self.menu.0 = Default::default();
            self.page_shown = true;
        }
        self.drawn = Some((now, self.tab));

        let screen_h = ctx.content_rect().height();
        let focus = RefCell::new(std::mem::take(&mut self.focus));
        let child = TrackerCtx {
            ctx,
            vfs: s.vfs,
            palette: s.palette,
            screen_h: screen_h.round().max(480.0) as u32,
            scale: (screen_h / 720.0).max(1.0),
            focus: None,
        };
        let tc = TrackerCtx {
            focus: Some(&focus),
            ..child
        };
        let active = self.tab as usize;
        self.follow_front(ctx);
        let mine = !self.modal_open && has_keys(ctx, MenuWindow::FindServers);
        let asleep = |area: &str, front: &str| !mine || front != area;
        let sleeps = fresh || asleep(AREA, self.front);
        {
            let mut focus = focus.borrow_mut();
            if fresh {
                *focus = Default::default();
            }
            focus.sleep(sleeps);
            focus.begin(ctx, (TABS.len(), active), &[]);
            if fresh {
                focus.open_on("ConnectButton");
            }
        }

        let window = self.window_place(&tc);
        // Escape closes what is in front: a menu, an open list, the window.
        let mut closed = !sleeps
            && !self.menu.0.is_open()
            && ctx.input(|i| i.key_pressed(Key::Escape))
            && !focus.borrow_mut().close_list();
        let title = localized(s.loc, "#ServerBrowser_Servers", "Servers");
        let tabs = TABS.map(|(token, name)| localized(s.loc, token, name));
        let entries: Vec<ServerBrowserEntry> = self.active_entries().into_iter().cloned().collect();
        let mut wish = None;
        egui::Area::new(egui::Id::unique(AREA))
            .fade_in(false)
            .order(Order::Foreground)
            .fixed_pos(window.min)
            .show_sized(ctx, window.size(), |ui| {
                ui.allocate_exact_size(window.size(), Sense::hover());
                let parts = WindowParts {
                    close: true,
                    grip: true,
                };
                let events =
                    draw_tracker_window_with(ui, runtime, &tc, window, &title, s.steam_icon, parts);
                self.drag_offset += events.dragged;
                closed |= events.closed;
                let form =
                    TrackerForm::new(runtime, &tc, s.loc, WINDOW_RES, window).grown_from(WINDOW);
                let status = self.status(s.loc);
                let at = [11.0, 356.0, 544.0, 24.0];
                form.label_with(ui, runtime, "StatusLabel", &status, at);
                let place = form.rect("GameTabs", [8.0, 44.0, 624.0, 306.0]);
                let sheet =
                    draw_property_sheet(ui, runtime, &tc, place, &tabs, Some(active), TAB_WIDTH);
                wish = ui
                    .push_id(("page", active), |ui| {
                        self.show_page(ui, runtime, &tc, s.loc, sheet.rect, &entries)
                    })
                    .inner;
                sheet.paint_frame(ui, runtime, &tc);
                self.resize(ui, &tc, window);
                if let Some(at) = sheet.turned {
                    self.tab = ServerBrowserTab::ALL[at].0;
                }
            });
        wish = self.show_menu(runtime, &tc, s.loc, &entries).or(wish);
        focus.borrow_mut().end(ctx);
        self.focus = focus.into_inner();
        if let Some(at) = self.focus.take_turn() {
            self.tab = ServerBrowserTab::ALL[at.min(TABS.len() - 1)].0;
        }

        let chosen = self.chosen(&entries).map(|at| entries[at].clone());
        let mut connect_to = wish.and_then(|wish| self.fulfil(wish, chosen));
        let now = asleep(add_server::AREA, self.front);
        self.show_add_server(runtime, &child, s, window, now);
        let now = asleep(info::AREA, self.front);
        connect_to = (self.show_game_info(runtime, &child, s, window, now)).or(connect_to);
        if closed {
            // Its other windows close with it.
            self.open = false;
            self.add_server = None;
            self.game_info = None;
            self.wrong_address = None;
        }
        connect_to
    }

    /// The row of the selected server.
    fn chosen(&self, entries: &[ServerBrowserEntry]) -> Option<usize> {
        let addr = self.selected[self.tab as usize].as_ref()?;
        entries.iter().position(|e| e.addr == *addr)
    }

    /// The line below the pages (0x1000d0f0, 0x10007190).
    fn status(&self, loc: Option<&LocalizationTable>) -> String {
        let from_steam = matches!(
            self.refresh_target(),
            Some(RefreshTarget::Internet | RefreshTarget::Spectate)
        );
        match (from_steam, self.raw_tab_entries().is_empty()) {
            (false, _) => String::new(),
            (true, true) => localized(
                loc,
                "#ServerBrowser_GettingNewServerList",
                "Getting new server list...",
            ),
            (true, false) => localized(
                loc,
                "#ServerBrowser_RefreshingServerList",
                "Refreshing server list...",
            ),
        }
    }

    /// What the filters let through in words (0x10005520).
    pub(super) fn filter_text(&self, loc: Option<&LocalizationTable>) -> String {
        let f = &self.filter;
        let part = |token: &str, name: &str| localized(loc, token, name);
        let mut parts = vec!["Counter-Strike".to_string()];
        match f.secure() {
            SecureFilter::All => {}
            SecureFilter::SecureOnly => {
                parts.push(part("#ServerBrowser_FilterDescSecureOnly", "secure"));
            }
            SecureFilter::InsecureOnly => {
                parts.push(part("#ServerBrowser_FilterDescInsecureOnly", "not secure"));
            }
        }
        if f.max_ping > 0 {
            let latency = part("#ServerBrowser_FilterDescLatency", "latency");
            parts.push(format!("{latency} < {}", f.max_ping));
        }
        let flags = [
            (
                f.not_full,
                "#ServerBrowser_FilterDescNotFull",
                "is not full",
            ),
            (
                f.has_users,
                "#ServerBrowser_FilterDescNotEmpty",
                "is not empty",
            ),
            (
                f.no_password,
                "#ServerBrowser_FilterDescNoPassword",
                "has no password",
            ),
            (
                f.valid_steam_account,
                "#ServerBrowser_FilterDescValidSteamAccount",
                "valid Steam account",
            ),
        ];
        for (_, token, name) in flags.into_iter().filter(|(on, ..)| *on) {
            parts.push(part(token, name));
        }
        let mut text: String = parts.iter().map(|part| format!("{part}; ")).collect();
        text.push_str(&f.map);
        text
    }

    /// Whether a page gets its list from Steam and can ask the servers it knows again
    /// (0x1000d4f0).
    fn has_quick_refresh(&self) -> bool {
        matches!(
            self.tab,
            ServerBrowserTab::Internet | ServerBrowserTab::Spectate
        )
    }

    /// `CBaseGamesPage::PerformLayout` (0x100052a0) and what the controls do.
    fn show_page(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        loc: Option<&LocalizationTable>,
        area: Rect,
        entries: &[ServerBrowserEntry],
    ) -> Option<Wish> {
        let mut wish = None;
        let file = if self.show_filters {
            FILTERS_RES
        } else {
            PAGE_RES
        };
        let form = TrackerForm::new(rt, tc, loc, file, area).grown_from(PAGE);
        let awake = tc.focus.is_some_and(|focus| !focus.borrow().is_asleep());
        if awake && !self.menu.0.is_open() && ui.input(|i| i.key_pressed(Key::F5)) {
            wish = Some(Wish::Refresh);
        }

        let tall = if self.show_filters { 134.0 } else { 226.0 };
        let place = form.rect("gamelist", [0.0, 8.0, 624.0, tall]);
        let has_list = tc.focus.is_some_and(|focus| focus.borrow().has("gamelist"));
        let events = self.show_list(ui, rt, tc, loc, place, entries);
        if events.opened.is_some() {
            wish = Some(Wish::Connect);
        }
        for (at, menu) in [
            (events.menu, OpenMenu::Server),
            (events.title_menu, OpenMenu::Columns),
        ] {
            if let Some(at) = at {
                self.menu.0.open(at);
                self.menu.1 = menu;
            }
        }
        let chosen = self.chosen(entries).is_some();
        let removes = self.tab == ServerBrowserTab::Favorites && has_list && chosen;
        if removes && ui.input(|i| i.key_pressed(Key::Delete)) {
            wish = Some(Wish::RemoveFavorite);
        }

        let mut button = |ui: &mut egui::Ui, field, token, at, on, does| {
            if form.button_with(ui, rt, field, &localized(loc, token, token), at, on) {
                wish = Some(does);
            }
        };
        let at = [545.0, 244.0, 75.0, 24.0];
        let connect = "#ServerBrowser_Connect";
        button(ui, "ConnectButton", connect, at, chosen, Wish::Connect);
        let quick = self.has_quick_refresh();
        let (token, does) = if self.is_refreshing() {
            ("#ServerBrowser_StopRefreshingList", Wish::Stop)
        } else if quick {
            ("#ServerBrowser_RefreshAll", Wish::Refresh)
        } else {
            ("#ServerBrowser_Refresh", Wish::Refresh)
        };
        let at = [445.0, 244.0, 95.0, 24.0];
        button(ui, "RefreshButton", token, at, true, does);
        if quick {
            let on = !entries.is_empty() && !self.is_refreshing();
            let (token, does) = ("#ServerBrowser_RefreshQuick", Wish::RefreshListed);
            let at = [334.0, 244.0, 105.0, 24.0];
            button(ui, "RefreshQuickButton", token, at, on, does);
        }
        if self.tab == ServerBrowserTab::Favorites {
            let (token, does) = ("#ServerBrowser_AddServer", Wish::AddByAddress);
            let at = [344.0, 244.0, 98.0, 24.0];
            button(ui, "AddServerButton", token, at, true, does);
            let on = self.current_server.is_some();
            let (token, does) = ("#ServerBrowser_AddCurrentServer", Wish::AddCurrent);
            let at = [196.0, 244.0, 142.0, 24.0];
            button(ui, "AddCurrentServerButton", token, at, on, does);
        }

        let mut filters = self.show_filters;
        let at = [8.0, 244.0, 108.0, 24.0];
        let token = "#ServerBrowser_ChangeFilters";
        form.toggle(ui, rt, "Filter", token, at, &mut filters);
        let text = self.filter_text(loc);
        form.label_with(ui, rt, "FilterString", &text, [119.0, 244.0, 78.0, 24.0]);
        if self.show_filters {
            self.show_filter_controls(ui, rt, &form);
        }
        self.show_filters = filters;
        wish
    }

    /// The lower part of the page with the filters (0x10005110).
    fn show_filter_controls(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
    ) {
        for (field, token, at) in [
            (
                "GameFilterLabel",
                "#ServerBrowser_Game",
                [12.0, 150.0, 44.0],
            ),
            ("MapFilterLabel", "#ServerBrowser_Map", [12.0, 180.0, 44.0]),
            (
                "PingFilterLabel",
                "#ServerBrowser_Latency",
                [234.0, 150.0, 72.0],
            ),
            (
                "SecureFilterLabel",
                "#ServerBrowser_AntiCheat",
                [236.0, 180.0, 72.0],
            ),
        ] {
            let [x, y, w] = at;
            form.label(ui, rt, field, token, [x, y, w, 24.0]);
        }
        // The game that runs has its own list alone (0x10007dd0).
        let games = ["Counter-Strike".to_string()];
        let rows = ComboRows {
            enabled: false,
            ..ComboRows::new(&games, 6)
        };
        form.combo(
            ui,
            rt,
            "GameFilter",
            [60.0, 150.0, 164.0, 24.0],
            &rows,
            &mut 0,
        );
        let at = [60.0, 180.0, 164.0, 24.0];
        form.entry(ui, rt, "MapFilter", at, &mut self.filter.map, false, false);

        let text = |(token, name): (&str, &str)| localized(form.loc, token, name);
        let pings = PING_FILTER_OPTIONS;
        let items: Vec<String> = pings.iter().map(|p| text((p.0, p.1))).collect();
        let rows = ComboRows {
            first_is_none: true,
            ..ComboRows::new(&items, 6)
        };
        let now = pings.iter().position(|p| p.2 == self.filter.max_ping);
        let mut now = now.unwrap_or(0);
        let at = [311.0, 150.0, 112.0, 24.0];
        if form.combo(ui, rt, "PingFilter", at, &rows, &mut now) {
            self.filter.max_ping = pings[now].2;
        }
        let secure = [
            SecureFilter::All,
            SecureFilter::SecureOnly,
            SecureFilter::InsecureOnly,
        ];
        let items = [
            ("#ServerBrowser_All", "<All>"),
            ("#ServerBrowser_SecureOnly", "Secure"),
            ("#ServerBrowser_InsecureOnly", "Not secure"),
        ]
        .map(text);
        let rows = ComboRows {
            first_is_none: true,
            ..ComboRows::new(&items, 3)
        };
        let now = secure.iter().position(|s| *s == self.filter.secure());
        let mut now = now.unwrap_or(0);
        let at = [311.0, 180.0, 112.0, 24.0];
        if form.combo(ui, rt, "SecureFilter", at, &rows, &mut now) {
            self.filter.secure_filter = secure[now];
            self.filter.secure_only = false;
        }

        let f = &mut self.filter;
        for (field, token, [x, y, w], on) in [
            (
                "ServerFullFilterCheck",
                "#ServerBrowser_ServerNotFull",
                [436.0, 146.0, 184.0],
                &mut f.not_full,
            ),
            (
                "ServerEmptyFilterCheck",
                "#ServerBrowser_HasUsersPlaying",
                [436.0, 170.0, 184.0],
                &mut f.has_users,
            ),
            (
                "NoPasswordFilterCheck",
                "#ServerBrowser_IsNotPasswordProtected",
                [436.0, 194.0, 250.0],
                &mut f.no_password,
            ),
            (
                "ValidSteamAccountFilterCheck",
                "#ServerBrowser_ValidSteamAccount",
                [436.0, 218.0, 285.0],
                &mut f.valid_steam_account,
            ),
        ] {
            form.check(ui, rt, field, token, [x, y, w, 24.0], on, true);
        }
    }

    fn show_list(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        loc: Option<&LocalizationTable>,
        place: Rect,
        entries: &[ServerBrowserEntry],
    ) -> ListEvents {
        let page = self.tab as usize;
        let history = self.tab == ServerBrowserTab::History;
        let count = if history { COLUMNS } else { COLUMNS - 1 };
        let titles: Vec<String> = HEADS[..count]
            .iter()
            .map(|head| self.title(head, loc, entries.len()))
            .collect();
        let columns: Vec<TrackerColumn<'_>> = HEADS[..count]
            .iter()
            .zip(&titles)
            .map(|(head, title)| TrackerColumn {
                grows: head.column == Column::Name,
                hidden: self.hidden_columns[page][head.column as usize],
                icon: head.icon,
                pictures: head.pictures,
                ..TrackerColumn::new(title, head.width)
            })
            .collect();
        let silent = localized(loc, "#ServerBrowser_NotResponding", "< not responding >");
        let rows: Vec<Vec<String>> = entries
            .iter()
            .map(|e| {
                let mut row = self.cells(e);
                if is_silent(e) {
                    row[Column::Game as usize].clone_from(&silent);
                }
                row
            })
            .collect();
        let hidden = self.has_quick_refresh() && !self.raw_tab_entries().is_empty();
        let empty = match self.empty_text[page] {
            _ if self.is_refreshing() => String::new(),
            _ if hidden => localized(loc, "#ServerBrowser_NoInternetGames", ""),
            "" => String::new(),
            token => localized(loc, token, ""),
        };
        let side = |e: &ServerBrowserEntry| {
            let last = self.last_played.get(&e.addr).copied();
            (self.server_bots(&e.addr), last.unwrap_or(0))
        };
        let by = |column: usize, a: usize, b: usize| {
            let (a, b) = (&entries[a], &entries[b]);
            let ((bots_a, last_a), (bots_b, last_b)) = (side(a), side(b));
            compare(
                HEADS[column].column,
                [a, b],
                [bots_a, bots_b],
                [last_a, last_b],
            )
        };
        let address = Column::Address as usize;
        let last_played = Column::LastPlayed as usize;
        let list = TrackerListView {
            empty_text: &empty,
            font: "DefaultSmall",
            compare: Some(&by),
            sorted_by: if history {
                &[address, last_played]
            } else {
                &[address]
            },
            ..TrackerListView::new(&columns, &rows)
        };
        let mut row = self.chosen(entries);
        let events = draw_tracker_list_view(ui, rt, tc, "gamelist", place, &list, &mut row);
        self.selected[page] = row.map(|at| entries[at].addr.clone());
        events
    }

    /// The title of a column. That of the servers has their number (0x10007f40).
    fn title(&self, head: &Head, loc: Option<&LocalizationTable>, servers: usize) -> String {
        if head.column == Column::Name && servers > 1 {
            let text = localized(loc, "#ServerBrowser_ServersCount", "Servers (%s1)");
            return text.replace("%s1", &servers.to_string());
        }
        localized(loc, head.token, head.name)
    }

    /// The menus of the rows (0x10011eb0) and of the titles (0x1002cc90).
    fn show_menu(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        loc: Option<&LocalizationTable>,
        entries: &[ServerBrowserEntry],
    ) -> Option<Wish> {
        if !self.menu.0.is_open() {
            return None;
        }
        let area = "cs16_vgui_servers_menu";
        if self.menu.1 == OpenMenu::Columns {
            let page = self.tab as usize;
            let history = self.tab == ServerBrowserTab::History;
            let count = if history { COLUMNS } else { COLUMNS - 1 };
            let titles = HEADS[..count]
                .iter()
                .map(|head| self.title(head, loc, entries.len()));
            let titles: Vec<String> = titles.collect();
            let hidden = self.hidden_columns[page];
            let rows: Vec<MenuRow<'_>> = (titles.iter().zip(&HEADS))
                .map(|(title, head)| MenuRow {
                    text: title,
                    enabled: head.column.can_be_hidden(),
                    checked: Some(!hidden[head.column as usize]),
                })
                .collect();
            let row = self.menu.0.show(rt, tc, area, &rows)?;
            let column = HEADS[row].column as usize;
            self.hidden_columns[page][column] ^= true;
            return None;
        }

        let favorites = self.tab == ServerBrowserTab::Favorites;
        let mut wishes = Vec::new();
        if self.chosen(entries).is_some() {
            wishes.extend([
                (Wish::Connect, "#ServerBrowser_ConnectToServer"),
                (Wish::ShowInfo, "#ServerBrowser_ViewServerInfo"),
                (Wish::RefreshOne, "#ServerBrowser_RefreshServer"),
                if favorites {
                    let token = "#ServerBrowser_RemoveServerFromFavorites";
                    (Wish::RemoveFavorite, token)
                } else {
                    (Wish::AddFavorite, "#ServerBrowser_AddServerToFavorites")
                },
            ]);
            if self.tab == ServerBrowserTab::History {
                let token = "#ServerBrowser_RemoveServerFromHistory";
                wishes.push((Wish::RemoveHistory, token));
            }
        }
        if favorites {
            wishes.push((Wish::AddByAddress, "#ServerBrowser_AddServerByIP"));
        }
        let texts: Vec<String> = wishes
            .iter()
            .map(|(_, token)| localized(loc, token, token))
            .collect();
        let rows: Vec<MenuRow<'_>> = texts.iter().map(|text| MenuRow::new(text)).collect();
        let row = self.menu.0.show(rt, tc, area, &rows)?;
        Some(wishes[row].0)
    }

    /// Does what the player wants with the selected server. Gives the address to connect to.
    fn fulfil(&mut self, wish: Wish, chosen: Option<ServerBrowserEntry>) -> Option<String> {
        match (wish, chosen) {
            (Wish::Refresh, _) => self.refresh_active_tab(),
            (Wish::RefreshListed, _) => self.refresh_listed(),
            (Wish::Stop, _) => self.stop_refresh(),
            (Wish::AddByAddress, _) => {
                self.add_server = Some(Default::default());
                self.front = add_server::AREA;
            }
            (Wish::AddCurrent, _) => {
                if let Some(server) = self.current_server.clone() {
                    self.add_favorite(server.clone());
                    self.refresh_servers(vec![server]);
                }
            }
            (Wish::Connect, Some(server)) => return self.join(server),
            (Wish::ShowInfo, Some(server)) => self.open_game_info(server),
            (Wish::RefreshOne, Some(server)) => self.refresh_servers(vec![server]),
            (Wish::AddFavorite, Some(server)) => self.add_favorite(server),
            (Wish::RemoveFavorite, Some(server)) => {
                self.remove_favorite(&server.addr);
            }
            (Wish::RemoveHistory, Some(server)) => self.remove_history(&server.addr),
            (_, None) => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::vgui_theme::VguiPalette;
    use egui::{Event, Modifiers, PointerButton, Pos2};

    fn server(addr: &str, name: &str, players: u8) -> ServerBrowserEntry {
        ServerBrowserEntry {
            name: name.into(),
            map: "de_dust2".into(),
            players,
            max_players: 16,
            ping_ms: 30,
            ..ServerBrowserEntry::unknown(addr.into())
        }
    }

    /// The window on a screen of 1280x720, where a length of the layout is a pixel.
    struct Screen {
        ctx: egui::Context,
        rt: VguiRuntime,
        ui: ServerBrowserUi,
        connected: Option<String>,
    }

    impl Screen {
        fn open(tab: ServerBrowserTab) -> Self {
            let mut rt = VguiRuntime::new();
            let connect = r#""page.res"
{
    "ConnectButton" { "ControlName" "Button" "fieldName" "ConnectButton" "xpos" "545" "ypos" "244" "wide" "75" "tall" "24" "PinCorner" "3" "visible" "1" "enabled" "0" "tabPosition" "1" "Default" "1" }
}"#;
            rt.insert_res(PAGE_RES, connect);
            let mut screen = Self {
                ctx: egui::Context::default(),
                rt,
                ui: ServerBrowserUi {
                    open: true,
                    tab,
                    ..Default::default()
                },
                connected: None,
            };
            let servers = vec![
                server("127.0.0.1:1", "Alpha", 16),
                server("127.0.0.1:2", "Bravo", 3),
                server("127.0.0.1:3", "Charlie", 9),
            ];
            screen.ui.internet.clone_from(&servers);
            screen.ui.favorites = servers;
            screen.frame(Vec::new());
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                events,
                ..Default::default()
            };
            let mut out = self.ctx.run_ui(raw, |ui| {
                let s = ServerBrowserRenderCtx {
                    vfs: None,
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                };
                let to = self.ui.show(ui.ctx(), &mut self.rt, &s);
                self.connected = self.connected.take().or(to);
            });
            out.textures_delta.clear();
        }

        /// Where the browser stands.
        fn window(&mut self) -> Rect {
            let tc = TrackerCtx {
                ctx: &self.ctx,
                vfs: None,
                palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                screen_h: 720,
                scale: 1.0,
                focus: None,
            };
            self.ui.window_place(&tc)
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
            self.frame(Vec::new());
        }

        /// A click at a place of the page, whose upper left corner stands at (8, 71) in the
        /// window of 640x384.
        fn click(&mut self, button: PointerButton, x: f32, y: f32) {
            let pos = Pos2::new(320.0 + 8.0 + x, 168.0 + 71.0 + y);
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            self.frame(Vec::new());
        }

        fn selected(&self) -> Option<&str> {
            self.ui.selected[self.ui.tab as usize].as_deref()
        }
    }

    #[test]
    fn the_best_servers_come_first_in_every_column() {
        let mut busy = server("10.0.0.10:27015", "bravo", 12);
        busy.password = true;
        let mut quiet = server("10.0.0.9:27015", "Alpha", 12);
        quiet.vac = true;
        quiet.ping_ms = 5;
        let by = |column| compare(column, [&busy, &quiet], [0, 4], [100, 200]);
        assert_eq!(by(Column::Password), Ordering::Less);
        assert_eq!(by(Column::Bots), Ordering::Greater);
        assert_eq!(by(Column::Secure), Ordering::Greater);
        assert_eq!(by(Column::Players), Ordering::Less, "bots do not count");
        assert_eq!(by(Column::Name), Ordering::Greater, "whatever the case");
        assert_eq!(by(Column::Map), Ordering::Equal);
        assert_eq!(by(Column::Ping), Ordering::Greater);
        assert_eq!(by(Column::Address), Ordering::Greater, "a number, no text");
        assert_eq!(by(Column::LastPlayed), Ordering::Greater);
    }

    #[test]
    fn a_page_is_filled_when_it_comes_up() {
        let mut screen = Screen::open(ServerBrowserTab::Internet);
        assert!(screen.ui.take_page_shown());
        assert!(!screen.ui.take_page_shown());
        screen.frame(Vec::new());
        assert!(!screen.ui.take_page_shown());
        screen.ui.tab = ServerBrowserTab::History;
        screen.frame(Vec::new());
        assert!(screen.ui.take_page_shown());
    }

    #[test]
    fn a_marked_server_is_joined_by_enter_and_a_full_one_waits() {
        let mut screen = Screen::open(ServerBrowserTab::Internet);
        // The second row.
        screen.click(PointerButton::Primary, 200.0, 53.0);
        let second = screen.selected().map(str::to_string);
        assert!(second.is_some());
        screen.key(Key::ArrowUp);
        assert!(screen.selected().is_some());
        assert_ne!(screen.selected(), second.as_deref());

        screen.ui.selected[0] = Some("127.0.0.1:2".into());
        screen.key(Key::Enter);
        assert_eq!(screen.connected.take().as_deref(), Some("127.0.0.1:2"));
        assert!(screen.ui.game_info.is_none());

        screen.ui.open = true;
        screen.ui.selected[0] = Some("127.0.0.1:1".into());
        screen.key(Key::Enter);
        assert_eq!(screen.connected, None);
        let info = screen.ui.game_info.as_ref().expect("the window tells it");
        assert!(info.was_full && !info.auto_retry);
        // The window in front takes the key, the browser stays.
        screen.key(Key::Escape);
        assert!(screen.ui.game_info.is_none() && screen.ui.open);
        screen.key(Key::Escape);
        assert!(!screen.ui.open);
    }

    #[test]
    fn the_menus_change_the_columns_and_the_favorites() {
        let mut screen = Screen::open(ServerBrowserTab::Favorites);
        // The titles: the second row of the menu is that of the bots.
        screen.click(PointerButton::Secondary, 200.0, 16.0);
        assert!(screen.ui.menu.0.is_open());
        screen.key(Key::ArrowDown);
        screen.key(Key::Enter);
        assert!(screen.ui.hidden_columns[1][Column::Bots as usize]);
        assert!(!screen.ui.hidden_columns[0][Column::Bots as usize]);
        assert!(!screen.ui.menu.0.is_open());

        screen.click(PointerButton::Secondary, 200.0, 8.0 + 24.0);
        let marked = screen.selected().map(str::to_string);
        assert!(screen.ui.menu.0.is_open() && marked.is_some());
        for _ in 0..4 {
            screen.key(Key::ArrowDown);
        }
        screen.key(Key::Enter);
        assert_eq!(screen.ui.favorites.len(), 2);
        assert!(
            screen
                .ui
                .favorites
                .iter()
                .all(|s| Some(&s.addr) != marked.as_ref())
        );
    }

    /// The window follows the place of the pointer and not its way: another place in between, and a
    /// pointer that has left the window of the game, change nothing.
    #[test]
    fn the_corners_make_the_window_larger() {
        let mut screen = Screen::open(ServerBrowserTab::Lan);
        let size = Vec2::new(640.0, 384.0);
        assert_eq!(
            screen.window(),
            Rect::from_min_size(Pos2::new(320.0, 168.0), size)
        );
        for (from, by, window) in [
            ((955.0, 547.0), (100.0, 60.0), [320.0, 168.0, 1060.0, 612.0]),
            (
                (322.0, 170.0),
                (-50.0, -40.0),
                [270.0, 128.0, 1060.0, 612.0],
            ),
            // Never smaller than its file.
            (
                (1055.0, 607.0),
                (-500.0, -500.0),
                [270.0, 128.0, 910.0, 512.0],
            ),
        ] {
            let from = Pos2::from(from);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            screen.frame(vec![Event::PointerMoved(from)]);
            screen.frame(vec![Event::PointerGone]);
            screen.frame(vec![button(from, true)]);
            screen.frame(vec![
                Event::PointerMoved(Pos2::new(3.0, 700.0)),
                Event::PointerGone,
            ]);
            let to = from + Vec2::from(by);
            screen.frame(vec![Event::PointerMoved(to), button(to, false)]);
            screen.frame(Vec::new());
            let [x0, y0, x1, y1] = window;
            let window = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
            assert_eq!(screen.window(), window, "from {from}");
        }
    }

    #[test]
    fn the_filters_are_told_in_words() {
        let mut ui = ServerBrowserUi::default();
        assert_eq!(ui.filter_text(None), "Counter-Strike; ");
        ui.filter.secure_filter = SecureFilter::SecureOnly;
        ui.filter.max_ping = 150;
        ui.filter.not_full = true;
        ui.filter.map = "de_".into();
        let text = "Counter-Strike; secure; latency < 150; is not full; de_";
        assert_eq!(ui.filter_text(None), text);
    }
}
