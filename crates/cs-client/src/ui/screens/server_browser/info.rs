//! The window with what is known of a server (`CDialogGameInfo` of ServerBrowser.dll, 0x100096d0,
//! 0x1000ad90).

use egui::{Key, Order, Rect, Vec2};

use super::{
    AutoRetryMode, GameInfoDialogState, GameInfoPlayer, ServerBrowserRenderCtx, ServerBrowserUi,
    players_of,
};
use crate::ui::vgui2::{
    DialogLook, TrackerColumn, TrackerCtx, TrackerForm, TrackerListView, VguiRuntime, VguiUiSound,
    WindowParts, draw_tracker_list_view, localized, take_key,
};

const RES: &str = "servers/DialogGameInfo.res";
const RETRY_RES: &str = "servers/DialogGameInfo_AutoRetry.res";

/// The name of its area in egui.
pub(super) const AREA: &str = "cs16_vgui_game_info";

/// It asks the server again after so many seconds (0x1000b1e0).
const ASK_AGAIN: f64 = 10.0;

/// The time a player has been on the server.
pub(super) fn time_text(seconds: f32) -> String {
    let all = seconds.max(0.0) as u32;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds}s"),
        (0, _) => format!("{minutes}m {seconds}s"),
        _ => format!("{hours}h {minutes}m {seconds}s"),
    }
}

/// What the player does with the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Close,
    Join,
}

impl GameInfoDialogState {
    /// Keeps the server up to date. Gives true when there is room for a player who waits to join.
    fn follow(&mut self, ctx: &egui::Context, rt: &mut VguiRuntime) -> bool {
        let now = ctx.input(|i| i.time);
        let answered = self.poll_fetch();
        if now - self.asked >= ASK_AGAIN {
            self.asked = now;
            self.refresh_now();
        }
        let wait = if self.is_fetching() { 0.05 } else { 1.0 };
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        if !answered || self.silent {
            return false;
        }
        let join = self.evaluate_auto_retry().is_some();
        if std::mem::take(&mut self.slot_alert_ready) || join {
            rt.push_ui_sound(VguiUiSound::ServerReady);
            let layer = egui::LayerId::new(Order::Foreground, egui::Id::unique(AREA));
            ctx.move_to_top(layer);
        }
        join
    }

    /// The line above the buttons.
    fn info(&self) -> &'static str {
        let full = self.entry.players >= self.entry.max_players;
        match (self.auto_retry, self.retry_mode) {
            (true, _) if !full => "#ServerBrowser_PressJoinToConnect",
            (true, AutoRetryMode::Join) => "#ServerBrowser_JoinWhenSlotIsFree",
            (true, AutoRetryMode::Alert) => "#ServerBrowser_AlertWhenSlotIsFree",
            (false, _) if self.was_full => "#ServerBrowser_CouldNotConnectServerFull",
            (false, _) if self.silent => "#ServerBrowser_ServerNotResponding",
            (false, _) => "",
        }
    }

    fn show(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        s: &ServerBrowserRenderCtx<'_>,
        (over, asleep): (Rect, bool),
        bots: u8,
    ) -> Option<Answer> {
        let text = |token: &str| localized(s.loc, token, token);
        let title = localized(
            s.loc,
            "#ServerBrowser_GameInfoWithNameTitle",
            "Game Info - %game%",
        );
        let title = title.replace("%game%", &self.entry.name);
        let (file, tall) = if self.auto_retry {
            (RETRY_RES, 500.0)
        } else {
            (RES, 440.0)
        };
        if let Some(vfs) = s.vfs {
            rt.load_res(vfs, RES);
            rt.load_res(vfs, RETRY_RES);
        }
        let look = DialogLook {
            area: AREA,
            order: Order::Foreground,
            title: &title,
            icon: s.steam_icon,
            size: Vec2::new(tc.t(416.0), tc.t(tall)),
            over: Some(over),
            parts: WindowParts {
                close: true,
                grip: true,
            },
            asleep,
        };
        let mut answer = None;
        if !asleep && tc.ctx.input(|i| i.key_pressed(Key::Escape)) {
            answer = Some(Answer::Close);
        }
        let mut window = std::mem::take(&mut self.window);
        let closed = window.show(rt, tc, &look, |ui, rt, tc, area| {
            let form = TrackerForm::new(rt, tc, s.loc, file, area);
            let server = &self.entry;
            let people = players_of(server, bots);
            let players = if server.max_players > 0 {
                format!("{people} / {}", server.max_players)
            } else {
                String::new()
            };
            let secure = match (self.answered, server.vac) {
                (false, _) => String::new(),
                (true, true) => text("#ServerBrowser_Secure"),
                (true, false) => text("#ServerBrowser_NotSecure"),
            };
            let ping = if self.answered {
                server.ping_ms.to_string()
            } else {
                String::new()
            };
            let rows: [(&str, &str, &str, &str, f32); 7] = [
                (
                    "ServerLabel",
                    "ServerName",
                    "ServerText",
                    &server.name,
                    42.0,
                ),
                ("ServerIPLabel", "IPAddressLabel", "", "", 66.0),
                ("GameLabel", "GameLabel", "GameText", &server.game, 90.0),
                ("MapLabel", "MapLabel", "MapText", &server.map, 114.0),
                (
                    "PlayersLabel",
                    "PlayersLabel",
                    "PlayersText",
                    &players,
                    138.0,
                ),
                ("Label1", "ValveAntiCheat", "SecureText", &secure, 162.0),
                ("PingLabel", "LatencyLabel", "PingText", &ping, 186.0),
            ];
            for (label, token, field, value, y) in rows {
                let token = format!("#ServerBrowser_{token}");
                form.label(ui, rt, label, &token, [16.0, y, 108.0, 20.0]);
                if !field.is_empty() {
                    form.label_with(ui, rt, field, value, [128.0, y, 260.0, 20.0]);
                }
            }
            // It can be marked and copied, but not changed.
            let mut addr = server.addr.clone();
            let at = [128.0, 64.0, 260.0, 24.0];
            form.entry(ui, rt, "ServerIPText", at, &mut addr, false, false);

            self.show_players(ui, rt, &form, people);
            let info = self.info();
            let info = if info.is_empty() {
                String::new()
            } else {
                text(info)
            };
            form.label_with(ui, rt, "InfoLabel", &info, [26.0, 371.0, 356.0, 24.0]);

            let at = |x: f32| [x, 400.0, 80.0, 24.0];
            let on = !self.entry.addr.is_empty();
            if form.button(ui, rt, "Connect", "#ServerBrowser_JoinGame", at(122.0), on) {
                answer = Some(Answer::Join);
            }
            if form.button(ui, rt, "Refresh", "#ServerBrowser_Refresh", at(218.0), true) {
                self.refresh_now();
            }
            if form.button(ui, rt, "Close", "#ServerBrowser_Close", at(312.0), true) {
                answer = Some(Answer::Close);
            }
            if self.was_full {
                let (token, at) = ("#ServerBrowser_AutoRetry", at(28.0));
                let on = &mut self.auto_retry;
                form.toggle(ui, rt, "AutoRetry", token, at, on);
            }
            if file == RETRY_RES {
                self.walk_choices(tc);
                for (mode, field, token, y) in [
                    (
                        AutoRetryMode::Alert,
                        "AutoRetryAlert",
                        "#ServerBrowser_AlertMeWhenSlotOpens",
                        435.0,
                    ),
                    (
                        AutoRetryMode::Join,
                        "AutoRetryJoin",
                        "#ServerBrowser_JoinWhenSlotOpens",
                        456.0,
                    ),
                ] {
                    let at = [27.0, y, 356.0, 24.0];
                    if form.radio(ui, rt, field, token, at, self.retry_mode == mode) {
                        self.retry_mode = mode;
                    }
                }
            }
        });
        self.window = window;
        if closed { Some(Answer::Close) } else { answer }
    }

    /// The arrows choose the next or the last button of the two (0x10078940).
    fn walk_choices(&mut self, tc: &TrackerCtx<'_>) {
        let Some(focus) = tc.focus else { return };
        let mut focus = focus.borrow_mut();
        let (alert, join) = ("AutoRetryAlert", "AutoRetryJoin");
        let (keys, mode, to) = if focus.has(alert) {
            let keys = [Key::ArrowDown, Key::ArrowRight];
            (keys, AutoRetryMode::Join, join)
        } else if focus.has(join) {
            let keys = [Key::ArrowUp, Key::ArrowLeft];
            (keys, AutoRetryMode::Alert, alert)
        } else {
            return;
        };
        if keys.into_iter().any(|key| take_key(tc.ctx, key)) {
            focus.give(to);
            self.retry_mode = mode;
        }
    }

    fn show_players(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        people: u8,
    ) {
        let text = |token: &str, name: &str| localized(form.loc, token, name);
        let titles = [
            text("#ServerBrowser_PlayerName", "Player name"),
            text("#ServerBrowser_Score", "Score"),
            text("#ServerBrowser_Time", "Time"),
        ];
        let columns = [
            TrackerColumn::new(&titles[0], 156.0),
            TrackerColumn::new(&titles[1], 64.0),
            TrackerColumn::new(&titles[2], 64.0),
        ];
        let row = |player: &GameInfoPlayer| {
            let time = time_text(player.duration_secs);
            vec![player.name.clone(), player.score.to_string(), time]
        };
        let rows: Vec<Vec<String>> = self.players.iter().map(row).collect();
        let empty = if self.answered && people == 0 {
            text("#ServerBrowser_ServerHasNoPlayers", "")
        } else {
            text("#ServerBrowser_ServerNotResponding", "")
        };
        let players = &self.players;
        let by = |column: usize, a: usize, b: usize| {
            let (a, b) = (&players[a], &players[b]);
            match column {
                0 => (a.name.to_lowercase()).cmp(&b.name.to_lowercase()),
                1 => a.score.cmp(&b.score),
                _ => b.duration_secs.total_cmp(&a.duration_secs),
            }
        };
        let list = TrackerListView {
            empty_text: &empty,
            compare: Some(&by),
            sorted_by: &[2, 1, 1],
            ..TrackerListView::new(&columns, &rows)
        };
        let place = form.rect("PlayerList", [24.0, 228.0, 368.0, 140.0]);
        let selected = &mut self.selected;
        draw_tracker_list_view(ui, rt, &form.tc, "PlayerList", place, &list, selected);
    }
}

impl ServerBrowserUi {
    /// Draws the window if it is open. Gives the address of the server to join.
    pub(super) fn show_game_info(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        s: &ServerBrowserRenderCtx<'_>,
        over: Rect,
        asleep: bool,
    ) -> Option<String> {
        let mut info = self.game_info.take()?;
        let bots = self.server_bots(&info.entry.addr);
        let join = info.follow(tc.ctx, rt);
        let answer = info.show(rt, tc, s, (over, asleep), bots);
        let server = info.entry.clone();
        match answer {
            Some(Answer::Close) => return None,
            _ if join => return self.begin_join(&server),
            Some(Answer::Join) if !server.is_full() => return self.begin_join(&server),
            Some(Answer::Join) => info.was_full = true,
            None => {}
        }
        self.game_info = Some(info);
        None
    }
}
