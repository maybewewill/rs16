//! VGUI2 modal dialogs:
//! - `LoadingDialog` (`Resource/LoadingDialog.res` + `VACBannedConnRefusedDialog.res`)
//! - `PlayerListDialog` (`Resource/PlayerListDialog.res`, Mute Voice -> `vban <mask>`)
//! - `DemoPlayerDialog` (`Resource/DemoPlayerDialog.res` / `DemoPlayerFileDialog.res`)
//! - `ServerPasswordUi` (`Servers/DialogServerPassword.res`)
//! - `DisconnectErrorDialog`

use std::collections::{BTreeMap, BTreeSet};

use cs_assets::scheme::LocalizationTable;
use cs_clientcore::connection::{ConnState, NO_ANSWER_REASON, SERVER_TIMEOUT_REASON};
use cs_vfs::Vfs;
use egui::{Key, TextureHandle, Vec2};

use super::menu_windows::{MenuWindow, has_keys};
use crate::ui::vgui_theme::VguiPalette;
use crate::ui::vgui2::controls::draw_vgui_progress_bar;
use crate::ui::vgui2::{
    DialogLook, DialogState, MessageTexts, TrackerColumn, TrackerCtx, TrackerForm, TrackerListView,
    VguiRuntime, WindowParts, draw_tracker_list_view, draw_tracker_slider_rect, localized,
};

fn dialog_tracker_ctx<'a>(ctx: &'a egui::Context, d: &'a DialogRenderCtx<'a>) -> TrackerCtx<'a> {
    let screen = ctx.content_rect();
    TrackerCtx {
        ctx,
        vfs: d.vfs,
        palette: d.palette,
        screen_h: screen.height().round().max(480.0) as u32,
        scale: (screen.height() / 720.0).max(1.0),
        focus: None,
    }
}

/// The size of a window as its layout file has it, in pixels of the screen.
fn window_size(rt: &VguiRuntime, tc: &TrackerCtx<'_>, file: &str, or: [f32; 2]) -> Vec2 {
    let [wide, tall] = rt.doc_window_size(file, or);
    Vec2::new(tc.t(wide), tc.t(tall))
}

/// Render context for modal `TrackerScheme.res` GameUI dialogs.
pub struct DialogRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub palette: VguiPalette,
    pub steam_icon: Option<&'a TextureHandle>,
}

/// Connecting/map-loading progress bar + secondary download bar + Cancel button.
#[derive(Debug, Clone, Default)]
pub struct LoadingDialogUi {
    pub visible: bool,
    pub status_text: String,
    pub progress: f32,
    pub secondary_progress: Option<(String, f32)>,
    pub vac_secure: bool,
    pub window: DialogState,
}

impl LoadingDialogUi {
    /// Says what a connection in this state waits for. The steps are those of twelve the engine
    /// counts (hw.dll 0x101a1c40, 0x101a51c0, 0x101a44c0); `loads` are the files still to come
    /// and the name of the one on its way, `tries` how often the server was asked.
    pub fn follow(&mut self, state: &ConnState, tries: u8, loads: Option<(usize, Option<String>)>) {
        let asks = match tries {
            0 | 1 => "#GameUI_EstablishingConnection",
            2 => "#GameUI_RetryingConnectionToServer",
            3 => "#GameUI_RetryingConnectionToServer2",
            _ => "#GameUI_RetryingConnectionToServer3",
        };
        let (text, step) = match (state, loads) {
            (ConnState::Signon, Some((left, file))) if left > 0 => {
                let file = file.unwrap_or_else(|| "resources".to_string());
                (format!("Downloading {file} ({left} left)..."), 6.0)
            }
            (ConnState::Signon, _) => ("#GameUI_PrecachingResources".to_string(), 7.0),
            (ConnState::AwaitConnection, _) => (asks.to_string(), 1.0),
            _ => (asks.to_string(), 0.0),
        };
        self.status_text = text;
        self.progress = step / 12.0;
    }

    /// Gives true when the player stops it.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        d: &DialogRenderCtx<'_>,
    ) -> bool {
        if !self.visible {
            return false;
        }
        let dual = self.secondary_progress.is_some();
        let (file, plain, size) = match (dual, self.vac_secure) {
            (true, true) => (LOADING_DUAL_VAC_RES, LOADING_DUAL_RES, [380.0, 256.0]),
            (true, false) => (LOADING_DUAL_RES, LOADING_DUAL_RES, [380.0, 176.0]),
            (false, true) => (LOADING_VAC_RES, LOADING_RES, [380.0, 215.0]),
            (false, false) => (LOADING_RES, LOADING_RES, [380.0, 112.0]),
        };
        if let Some(v) = d.vfs {
            runtime.load_res(v, file);
            runtime.load_res(v, plain);
        }
        let file = if runtime.doc(file).is_some() {
            file
        } else {
            plain
        };
        let tc = dialog_tracker_ctx(ctx, d);
        let title = localized(d.loc, "#GameUI_Loading", "Loading...");
        let look = DialogLook {
            area: "cs16_vgui_loading",
            order: egui::Order::Foreground,
            title: &title,
            icon: d.steam_icon,
            size: window_size(runtime, &tc, file, size),
            over: None,
            parts: WindowParts {
                close: false,
                grip: false,
            },
            asleep: false,
        };
        // `CLoadingDialog::OnKeyCodeTyped` (`GameUI.dll` `0x1002da90`): `KEY_ESCAPE` (70) runs
        // `OnCommand("Cancel")`, i.e. exactly what the Cancel button does.
        let mut cancelled = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut state = std::mem::take(&mut self.window);
        state.show(runtime, &tc, &look, |ui, rt, tc, window| {
            let form = TrackerForm::new(rt, tc, d.loc, file, window);
            let or = match self.status_text.as_str() {
                "#GameUI_EstablishingConnection" => "Establishing network connection to server...",
                "#GameUI_RetryingConnectionToServer" => "Retrying connection to server...",
                "#GameUI_RetryingConnectionToServer2" => "Retrying connection to server (2)...",
                "#GameUI_RetryingConnectionToServer3" => "Retrying connection to server (3)...",
                "#GameUI_PrecachingResources" => "Precaching resources...",
                text => text,
            };
            let status = localized(d.loc, &self.status_text, or);
            form.label_with(ui, rt, "InfoLabel", &status, [20.0, 34.0, 340.0, 24.0]);
            let bar = |ui: &egui::Ui, field: &str, or: [f32; 4], done: f32| {
                let place = form.rect(field, or);
                draw_vgui_progress_bar(ui.painter(), place, done, tc.scale, d.palette);
            };
            let top = if dual { 58.0 } else { 64.0 };
            bar(ui, "Progress", [20.0, top, 260.0, 24.0], self.progress);
            if let Some((label, done)) = &self.secondary_progress {
                let at = [20.0, 90.0, 340.0, 24.0];
                form.label_with(ui, rt, "SecondaryProgressLabel", label, at);
                bar(ui, "Progress2", [20.0, 132.0, 260.0, 24.0], *done);
            }
            let top = if dual { 132.0 } else { 64.0 };
            let at = [288.0, top, 72.0, 24.0];
            cancelled |= form.button(ui, rt, "CancelButton", "#GameUI_Cancel", at, true);
            // The files for a secured server have a shield and a note (`GameUI.dll` `0x1002de06`,
            // `0x1002ded8`).
            if self.vac_secure {
                let down = if dual { 64.0 } else { 0.0 };
                form.divider(ui, rt, "Divider1", [20.0, 104.0 + down, 340.0, 2.0]);
                form.picture(ui, rt, "VACImage", [30.0, 130.0 + down, 64.0, 64.0]);
                let (token, at) = (
                    "#VAC_ConnectingToSecureServer",
                    [90.0, 120.0 + down, 260.0, 74.0],
                );
                form.label(ui, rt, "VACInfoLabel", token, at);
            }
        });
        self.window = state;
        self.visible &= !cancelled;
        cancelled
    }
}

/// Player list mute dialog (`PlayerListDialog.res` / `CPlayerListDialog`, `FUN_1003a8d0`).
/// `voice_ban.dt` file version (`CVoiceBanMgr`, `BANMGR_FILEVERSION`).
const VOICE_BAN_FILE_VERSION: u32 = 1;

/// Stable 16-byte identity of a player for the voice ban list (`CVoiceBanMgr` keys bans by the
/// 16-byte player id, not by slot). 128 bits of two seeded FNV-1a passes over the identity
/// string (`*sid` userinfo, else the player name).
pub fn player_voice_id(identity: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (half, seed) in [0xcbf2_9ce4_8422_2325u64, 0x9e37_79b9_7f4a_7c15]
        .into_iter()
        .enumerate()
    {
        let mut h = seed;
        for b in identity.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        out[half * 8..half * 8 + 8].copy_from_slice(&h.to_le_bytes());
    }
    out
}

/// Serialize a ban list in the retail `voice_ban.dt` layout: `u32` version then 16-byte ids.
pub fn encode_voice_ban_file(ids: &std::collections::BTreeSet<[u8; 16]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + ids.len() * 16);
    out.extend_from_slice(&VOICE_BAN_FILE_VERSION.to_le_bytes());
    for id in ids {
        out.extend_from_slice(id);
    }
    out
}

/// The lines of `voice_showbanned` (client.dll `0x1006e530`, `0x1006e020`). The original keeps the
/// ids in 256 lists by the sum of their bytes; each byte is printed as a signed `char` with `%2x`.
pub fn voice_ban_lines(ids: &std::collections::BTreeSet<[u8; 16]>) -> Vec<String> {
    let mut ordered: Vec<&[u8; 16]> = ids.iter().collect();
    ordered.sort_by_key(|id| id.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
    let mut out = vec!["------- BANNED PLAYERS -------".to_string()];
    for (n, id) in ordered.into_iter().enumerate() {
        let bytes: String = id
            .iter()
            .map(|b| format!("{:2x}", i32::from(b.cast_signed())))
            .collect();
        out.push(format!("Ban {n}: {bytes}").to_ascii_uppercase());
    }
    out.push("------------------------------".to_string());
    out
}

/// Parse a retail `voice_ban.dt`; a wrong version or a short file yields an empty list.
pub fn decode_voice_ban_file(bytes: &[u8]) -> std::collections::BTreeSet<[u8; 16]> {
    let mut ids = std::collections::BTreeSet::new();
    let Some((ver, rest)) = bytes.split_first_chunk::<4>() else {
        return ids;
    };
    if u32::from_le_bytes(*ver) != VOICE_BAN_FILE_VERSION {
        return ids;
    }
    for chunk in rest.as_chunks::<16>().0 {
        ids.insert(*chunk);
    }
    ids
}

/// Who is on the server now, for the "Current players" window.
pub struct PlayerListSource<'a> {
    pub names: &'a BTreeMap<u8, String>,
    pub bots: &'a BTreeSet<u8>,
    /// The name of the server while in a game.
    pub server: Option<&'a str>,
}

/// The "Current players" window (GameUI.dll 0x1003a8d0). It lists the players of the moment it is
/// opened, the own one too, and only their properties change while it is open.
#[derive(Debug, Clone, Default)]
pub struct PlayerListDialogUi {
    pub open: bool,
    /// Slot bitmask (bit = 0-based slot) of the players muted right now, derived from
    /// [`Self::muted_ids`] and the current slot -> identity mapping.
    pub muted_mask: u32,
    /// Muted players by identity (survives disconnects, reconnects with another slot and map
    /// changes; persisted as `voice_ban.dt`).
    pub muted_ids: BTreeSet<[u8; 16]>,
    /// `*sid` userinfo per slot (identity source; the player name is the fallback).
    pub identities: BTreeMap<u8, String>,
    pub selected_row: Option<usize>,
    rows: Vec<Vec<String>>,
    slot_order: Vec<u8>,
    /// The rows belong to this opening of the window.
    listed: bool,
    pub window: DialogState,
}

impl PlayerListDialogUi {
    /// Opens the window with the players of now.
    pub fn activate(&mut self) {
        self.open = true;
        self.listed = false;
    }

    /// Names and properties as the window shows them.
    pub fn rows(&self) -> &[Vec<String>] {
        &self.rows
    }

    fn id_for_slot(&self, slot: u8, names: &BTreeMap<u8, String>) -> Option<[u8; 16]> {
        let ident = self
            .identities
            .get(&slot)
            .filter(|s| !s.is_empty())
            .or_else(|| names.get(&slot))?;
        Some(player_voice_id(ident))
    }

    /// Recompute [`Self::muted_mask`] from the identity ban list for the players now in the game.
    /// Returns `true` when the mask changed (the server `vban` must be re-sent).
    pub fn refresh_mask(&mut self, names: &BTreeMap<u8, String>) -> bool {
        let mut mask = 0u32;
        for &slot in names.keys() {
            if slot < 32
                && self
                    .id_for_slot(slot, names)
                    .is_some_and(|id| self.muted_ids.contains(&id))
            {
                mask |= 1u32 << slot;
            }
        }
        let changed = mask != self.muted_mask;
        self.muted_mask = mask;
        changed
    }

    /// Lists the players of now and picks the first (GameUI.dll 0x1003ac20).
    pub fn list_players(&mut self, players: &PlayerListSource<'_>) {
        self.listed = true;
        self.slot_order = players
            .names
            .iter()
            .filter(|(_, name)| !name.is_empty())
            .map(|(&slot, _)| slot)
            .collect();
        self.rows = self
            .slot_order
            .iter()
            .map(|slot| vec![players.names[slot].clone(), String::new()])
            .collect();
        self.selected_row = (!self.rows.is_empty()).then_some(0);
        self.refresh_properties(players);
    }

    /// The second column (GameUI.dll 0x1003b050); its words are not translated.
    fn refresh_properties(&mut self, players: &PlayerListSource<'_>) {
        self.refresh_mask(players.names);
        for (row, &slot) in self.rows.iter_mut().zip(&self.slot_order) {
            let muted = slot < 32 && self.muted_mask & (1u32 << slot) != 0;
            row[1] = if !Self::present(players, slot) {
                "Disconnected"
            } else if players.bots.contains(&slot) {
                "CPU Player"
            } else if muted {
                "Muted"
            } else {
                ""
            }
            .to_string();
        }
    }

    fn present(players: &PlayerListSource<'_>, slot: u8) -> bool {
        players
            .names
            .get(&slot)
            .is_some_and(|name| !name.is_empty())
    }

    /// The slot the mute button works on: a player who is still here and no bot.
    fn mutable_slot(&self, players: &PlayerListSource<'_>) -> Option<u8> {
        let slot = *self.slot_order.get(self.selected_row?)?;
        (slot < 32 && !players.bots.contains(&slot) && Self::present(players, slot)).then_some(slot)
    }

    pub fn toggle_mute_selected(&mut self, players: &PlayerListSource<'_>) -> Option<String> {
        let slot = self.mutable_slot(players)?;
        let id = self.id_for_slot(slot, players.names)?;
        if !self.muted_ids.remove(&id) {
            self.muted_ids.insert(id);
        }
        self.refresh_properties(players);
        Some(self.vban_command())
    }

    pub fn vban_command(&self) -> String {
        format!("vban {:x}", self.muted_mask)
    }

    /// Gives the new `vban` command when the button was pressed.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        players: &PlayerListSource<'_>,
        d: &DialogRenderCtx<'_>,
    ) -> Option<String> {
        if !self.open {
            self.listed = false;
            return None;
        }
        if let Some(v) = d.vfs {
            runtime.load_res(v, PLAYER_LIST_RES);
        }
        if !self.listed {
            self.list_players(players);
        }
        let text = |token: &str, or: &str| localized(d.loc, token, or);
        let tc = dialog_tracker_ctx(ctx, d);
        let title = match players.server {
            Some(server) => text("#GameUI_PlayerListDialogTitle", "Current players - %s1")
                .replace("%s1", server),
            None => text("#GameUI_CurrentPlayers", "Current players"),
        };
        let has_keys = has_keys(ctx, MenuWindow::PlayerList);
        let look = DialogLook {
            area: "cs16_vgui_playerlist",
            order: egui::Order::Foreground,
            title: &title,
            icon: d.steam_icon,
            size: window_size(runtime, &tc, PLAYER_LIST_RES, [467.0, 388.0]),
            over: None,
            parts: WindowParts {
                close: true,
                grip: true,
            },
            asleep: !has_keys,
        };
        let mut close = has_keys && ctx.input(|i| i.key_pressed(Key::Escape));
        let mut vban = None;
        let mut state = std::mem::take(&mut self.window);
        close |= state.show(runtime, &tc, &look, |ui, rt, tc, window| {
            let form = TrackerForm::new(rt, tc, d.loc, PLAYER_LIST_RES, window);
            let name = text("#GameUI_PlayerName", "Player name");
            let props = text("#GameUI_Properties", "Properties");
            let empty = text(
                "#GameUI_NoOtherPlayersInGame",
                "There are no other players in the game.",
            );
            let columns = [
                TrackerColumn::new(&name, 128.0),
                TrackerColumn::new(&props, 80.0),
            ];
            let mut list = TrackerListView::new(&columns, &self.rows);
            list.empty_text = &empty;
            let place = form.rect("PlayerList", [28.0, 38.0, 410.0, 279.0]);
            let before = self.selected_row;
            let row = &mut self.selected_row;
            draw_tracker_list_view(ui, rt, tc, "PlayerList", place, &list, row);
            if self.selected_row != before {
                self.refresh_properties(players);
            }

            let target = self.mutable_slot(players);
            let muted = target.is_some_and(|slot| self.muted_mask & (1u32 << slot) != 0);
            let mute = if muted {
                text("#GameUI_UnmuteIngameVoice", "Unmute in-game voice")
            } else {
                text("#GameUI_MuteIngameVoice", "Mute in-game voice")
            };
            let at = [173.0, 326.0, 144.0, 24.0];
            if form.button_with(ui, rt, "MuteButton", &mute, at, target.is_some()) {
                vban = self.toggle_mute_selected(players);
            }
            let at = [352.0, 352.0, 86.0, 24.0];
            close |= form.button(ui, rt, "Button1", "#GameUI_Close", at, true);
        });
        self.window = state;
        self.open &= !close;
        vban
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DemoTransportState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// Actions emitted by [`DemoPlayerUi`] when the user operates the demo transport panel.
#[derive(Debug, Clone, PartialEq)]
pub enum DemoUiAction {
    Load(String),
    TogglePause,
    Stop,
    StepBack,
    StepForward,
    SetSpeed(f32),
    Seek(f64),
    JumpStart,
    JumpEnd,
}

/// The buttons of the demo player: name, place and command, which names its picture, too.
const DEMO_BUTTONS: [(&str, f32, &str); 10] = [
    ("LoadButton", 12.0, "load"),
    ("StartButton", 56.0, "start"),
    ("SlowerButton", 84.0, "slower"),
    ("StepBButton", 112.0, "stepb"),
    ("PauseButton", 140.0, "pause"),
    ("PlayButton", 168.0, "play"),
    ("StepFButton", 196.0, "stepf"),
    ("FasterButton", 224.0, "faster"),
    ("EndButton", 252.0, "end"),
    ("StopButton", 426.0, "stop"),
];

/// VGUI2 Demo Player dialog (`DemoPlayerDialog.res` / `DemoPlayerFileDialog.res`).
#[derive(Debug, Clone)]
pub struct DemoPlayerUi {
    pub open: bool,
    pub selected_demo: String,
    pub state: DemoTransportState,
    pub speed: f32,
    pub tick: u32,
    pub total_ticks: u32,
    pub available_demos: Vec<String>,
    pub current_secs: f64,
    pub duration_secs: f64,
    /// Modal `DemoPlayerFileDialog.res` child window (`GameUI.dll` `0x100270da`).
    pub file_dialog_open: bool,
    pub file_dialog_selected: Option<usize>,
    pub window: DialogState,
    pub file_window: DialogState,
}

impl Default for DemoPlayerUi {
    fn default() -> Self {
        Self {
            open: false,
            selected_demo: String::new(),
            state: DemoTransportState::Stopped,
            speed: 1.0,
            tick: 0,
            total_ticks: 1000,
            available_demos: Vec::new(),
            current_secs: 0.0,
            duration_secs: 0.0,
            file_dialog_open: false,
            file_dialog_selected: None,
            window: DialogState::default(),
            file_window: DialogState::default(),
        }
    }
}

impl DemoPlayerUi {
    pub fn load_demo(&mut self, path: &str) {
        self.selected_demo = path.to_string();
        self.tick = 0;
        self.state = DemoTransportState::Playing;
    }

    pub fn step_command(&mut self, action: &str) {
        match action {
            "start" => self.tick = 0,
            "slower" => self.speed = (self.speed * 0.5).max(0.25),
            "faster" => self.speed = (self.speed * 2.0).min(4.0),
            "stepb" => self.tick = self.tick.saturating_sub(50),
            "stepf" => self.tick = (self.tick + 50).min(self.total_ticks),
            "pause" => self.state = DemoTransportState::Paused,
            "play" => self.state = DemoTransportState::Playing,
            "end" => {
                self.tick = self.total_ticks;
                self.state = DemoTransportState::Paused;
            }
            "stop" => {
                self.tick = 0;
                self.state = DemoTransportState::Stopped;
            }
            _ => {}
        }
    }

    /// Current demo time in seconds (`CDemoPlayerDialog` reads the module clock; before the
    /// duration is known the 100 Hz tick counter stands in).
    fn current_time_secs(&self) -> f64 {
        if self.duration_secs > 0.0 {
            self.current_secs.max(0.0)
        } else {
            f64::from(self.tick) / 100.0
        }
    }

    /// Retail `TimeLabel` text: `#Valve_ViewDemoStatus` (`"%s1  %s2  %s3"`) filled with the
    /// `MM:SS:CC` clock, the speed (`#Valve_x_*`) and the transport state (`#Valve_Playing`,
    /// `#Valve_Paused`, `#Valve_Stopped`); see `GameUI.dll` `0x10026b50`.
    pub fn formatted_time_label(&self, loc: Option<&LocalizationTable>) -> String {
        let tr = |token: &str, fallback: &str| -> String {
            loc.map(|l| l.resolve(token))
                .filter(|t| !t.is_empty() && !t.starts_with('#'))
                .map_or_else(|| fallback.to_string(), str::to_string)
        };
        let state = match self.state {
            DemoTransportState::Playing => tr("#Valve_Playing", "Playing"),
            DemoTransportState::Paused => tr("#Valve_Paused", "Paused"),
            DemoTransportState::Stopped => tr("#Valve_Stopped", "Stopped"),
        };
        // `speed` is compared exactly against 0.25 / 0.5 / 2.0 / 4.0; anything else is `x1`.
        let speed = if self.speed == 0.25 {
            tr("#Valve_x_1_4", "x1/4")
        } else if self.speed == 0.5 {
            tr("#Valve_x_1_2", "x1/2")
        } else if self.speed == 2.0 {
            tr("#Valve_x_2", "x2")
        } else if self.speed == 4.0 {
            tr("#Valve_x_4", "x4")
        } else {
            tr("#Valve_x_1", "x1")
        };
        tr("#Valve_ViewDemoStatus", "%s1  %s2  %s3")
            .replace("%s1", &demo_clock_string(self.current_time_secs()))
            .replace("%s2", &speed)
            .replace("%s3", &state)
    }

    /// `CDemoPlayerDialog` (`GameUI.dll` `0x10025720`).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        d: &DialogRenderCtx<'_>,
    ) -> Vec<DemoUiAction> {
        let mut actions = Vec::new();
        if !self.open {
            return actions;
        }
        if let Some(v) = d.vfs {
            runtime.load_res(v, DEMO_PLAYER_RES);
            runtime.load_res(v, DEMO_PLAYER_FILE_RES);
        }
        let tc = dialog_tracker_ctx(ctx, d);
        let title = localized(d.loc, "#GameUI_DemoPlayer", "Demo Player");
        let look = DialogLook {
            area: "cs16_vgui_demoplayer",
            order: egui::Order::Foreground,
            title: &title,
            icon: d.steam_icon,
            size: Vec2::new(tc.t(464.0), tc.t(96.0)),
            over: None,
            parts: WindowParts {
                close: true,
                grip: false,
            },
            asleep: self.file_dialog_open || !has_keys(ctx, MenuWindow::DemoPlayer),
        };
        let mut state = std::mem::take(&mut self.window);
        let mut pressed = None;
        let closed = state.show(runtime, &tc, &look, |ui, rt, tc, window| {
            let form = TrackerForm::new(rt, tc, d.loc, DEMO_PLAYER_RES, window);
            let place = form.rect("TimeSlider", [4.0, 32.0, 456.0, 32.0]);
            // The slider counts in hundredths.
            let end = self.total_ticks.max(1) as f32 / 100.0;
            let mut at = self.tick as f32 / 100.0;
            if draw_tracker_slider_rect(ui, rt, tc, "TimeSlider", place, &mut at, 0.0, end, "", "")
            {
                self.tick = (at * 100.0).round() as u32;
                if self.duration_secs > 0.0 {
                    let part = f64::from(at / end);
                    actions.push(DemoUiAction::Seek(part * self.duration_secs));
                }
            }
            for (field, x, command) in DEMO_BUTTONS {
                let icon = format!("resource/icon_{command}.tga");
                if form.icon_button(ui, rt, field, &icon, [x, 64.0, 24.0, 24.0]) {
                    pressed = Some(command);
                }
            }
            let at = [284.0, 64.0, 142.0, 24.0];
            let time = self.formatted_time_label(d.loc);
            form.label_with(ui, rt, "TimeLabel", &time, at);
        });
        self.window = state;
        if let Some(command) = pressed {
            self.step_command(command);
            actions.extend(match command {
                "load" => {
                    self.file_dialog_open = true;
                    None
                }
                "start" => Some(DemoUiAction::JumpStart),
                "end" => Some(DemoUiAction::JumpEnd),
                "slower" | "faster" => Some(DemoUiAction::SetSpeed(self.speed)),
                "stepb" => Some(DemoUiAction::StepBack),
                "stepf" => Some(DemoUiAction::StepForward),
                "pause" | "play" => Some(DemoUiAction::TogglePause),
                _ => Some(DemoUiAction::Stop),
            });
        }
        if self.file_dialog_open {
            self.show_file_dialog(ctx, runtime, d, &mut actions);
        }
        if closed {
            self.open = false;
            self.file_dialog_open = false;
        }
        actions
    }

    /// `CDemoPlayerFileDialog` (`GameUI.dll` `0x10027001`).
    fn show_file_dialog(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        d: &DialogRenderCtx<'_>,
        actions: &mut Vec<DemoUiAction>,
    ) {
        if self.available_demos.is_empty()
            && let Some(v) = d.vfs
        {
            self.available_demos = v.list_dir("", Some("dem"));
        }
        let tc = dialog_tracker_ctx(ctx, d);
        let title = localized(d.loc, "#GameUI_LoadDemo", "Choose Demo File");
        let column = localized(d.loc, "#GameUI_DemoFile", "Demo File");
        let names = self.available_demos.iter();
        let rows: Vec<Vec<String>> = names.map(|name| vec![name.clone()]).collect();
        let look = DialogLook {
            area: "cs16_vgui_demo_file_dialog",
            order: egui::Order::Foreground,
            title: &title,
            icon: d.steam_icon,
            size: Vec2::new(tc.t(278.0), tc.t(380.0)),
            over: None,
            parts: WindowParts {
                close: true,
                grip: false,
            },
            asleep: !has_keys(ctx, MenuWindow::DemoPlayer),
        };
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut load = false;
        let row = &mut self.file_dialog_selected;
        close |= self
            .file_window
            .show(runtime, &tc, &look, |ui, rt, tc, window| {
                let form = TrackerForm::new(rt, tc, d.loc, DEMO_PLAYER_FILE_RES, window);
                let columns = [TrackerColumn::new(&column, 80.0)];
                let list = TrackerListView::new(&columns, &rows);
                let place = form.rect("DemoList", [10.0, 32.0, 258.0, 306.0]);
                let list = draw_tracker_list_view(ui, rt, tc, "DemoList", place, &list, row);
                load = list.opened.is_some();
                let at = [136.0, 346.0, 64.0, 24.0];
                load |= form.button(ui, rt, "LoadButton", "#GameUI_Load", at, true);
                let at = [204.0, 346.0, 64.0, 24.0];
                close |= form.button(ui, rt, "CancelButton", "#GameUI_Cancel", at, true);
            });
        let picked = self.file_dialog_selected.filter(|_| load);
        if let Some(name) = picked.and_then(|row| self.available_demos.get(row).cloned()) {
            self.load_demo(&name);
            actions.push(DemoUiAction::Load(name));
            close = true;
        }
        self.file_dialog_open &= !close;
    }
}

const PLAYER_LIST_RES: &str = "resource/PlayerListDialog.res";
const DEMO_PLAYER_RES: &str = "resource/DemoPlayerDialog.res";
const DEMO_PLAYER_FILE_RES: &str = "resource/DemoPlayerFileDialog.res";
const LOADING_RES: &str = "resource/LoadingDialog.res";
const LOADING_VAC_RES: &str = "resource/LoadingDialogVAC.res";
const LOADING_DUAL_RES: &str = "resource/LoadingDialogDualProgress.res";
const LOADING_DUAL_VAC_RES: &str = "resource/LoadingDialogDualProgressVAC.res";
const LOADING_ERROR_RES: &str = "resource/LoadingDialogError.res";

/// `"%02u:%02u:%02u"` clock of `GameUI.dll` `0x10026e75`: `(int)t / 60`, `(int)t % 60`, and
/// `(int)(t * 100) % 100` (hundredths), i.e. `MM:SS:CC`.
pub fn demo_clock_string(secs: f64) -> String {
    let whole = secs.max(0.0) as i64;
    let hundredths = (secs.max(0.0) * 100.0) as i64 % 100;
    format!("{:02}:{:02}:{:02}", whole / 60, whole % 60, hundredths)
}

/// `DialogServerPassword.res` prompt.
#[derive(Debug, Clone, Default)]
pub struct ServerPasswordUi {
    pub open: bool,
    pub target_addr: String,
    pub password: String,
    pub window: DialogState,
}

const SERVER_PASSWORD_RES: &str = "servers/DialogServerPassword.res";

impl ServerPasswordUi {
    /// Gives the address and the password when the player connects.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        d: &DialogRenderCtx<'_>,
    ) -> Option<(String, String)> {
        if !self.open {
            return None;
        }
        if let Some(v) = d.vfs {
            runtime.load_res(v, SERVER_PASSWORD_RES);
        }
        let tc = dialog_tracker_ctx(ctx, d);
        let token = "#ServerBrowser_ServerRequiresPasswordTitle";
        let title = localized(d.loc, token, "Server Requires Password");
        let has_keys = has_keys(ctx, MenuWindow::Password);
        let look = DialogLook {
            area: "cs16_vgui_server_password",
            // Above the `Foreground` Server Browser it was opened from.
            order: egui::Order::Tooltip,
            title: &title,
            icon: d.steam_icon,
            size: window_size(runtime, &tc, SERVER_PASSWORD_RES, [290.0, 176.0]),
            over: None,
            parts: WindowParts {
                close: true,
                grip: false,
            },
            asleep: !has_keys,
        };
        let (mut connect, mut cancel) = (false, false);
        let mut state = std::mem::take(&mut self.window);
        cancel |= state.show(runtime, &tc, &look, |ui, rt, tc, window| {
            let form = TrackerForm::new(rt, tc, d.loc, SERVER_PASSWORD_RES, window);
            let at = [20.0, 42.0, 252.0, 24.0];
            form.label_with(ui, rt, "GameLabel", &self.target_addr, at);
            let at = [20.0, 68.0, 252.0, 24.0];
            form.label(ui, rt, "InfoLabel", "#ServerBrowser_PasswordRequired", at);
            let at = [20.0, 95.0, 66.0, 24.0];
            form.label(ui, rt, "PasswordLabel", "#ServerBrowser_PasswordLabel", at);
            let at = [86.0, 96.0, 186.0, 24.0];
            form.entry(ui, rt, "PasswordEntry", at, &mut self.password, true, false);
            let at = [116.0, 136.0, 74.0, 24.0];
            connect = form.button(ui, rt, "ConnectButton", "#ServerBrowser_Connect", at, true);
            let at = [198.0, 136.0, 74.0, 24.0];
            cancel |= form.button(ui, rt, "CancelButton", "#ServerBrowser_Cancel", at, true);
        });
        self.window = state;
        cancel |= has_keys && ctx.input(|i| i.key_pressed(Key::Escape));
        self.open = !connect && !cancel;
        connect.then(|| (self.target_addr.clone(), self.password.clone()))
    }
}

/// Why a connection has ended, as the window about it tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorText {
    /// These words alone.
    Plain(String),
    /// The server has ended it, for this reason.
    Left(String),
}

impl Default for ErrorText {
    fn default() -> Self {
        Self::Plain(String::new())
    }
}

impl From<&str> for ErrorText {
    fn from(text: &str) -> Self {
        Self::Plain(text.to_string())
    }
}

impl ErrorText {
    fn shown(&self, loc: Option<&LocalizationTable>) -> String {
        match self {
            Self::Plain(text) => match text.as_str() {
                NO_ANSWER_REASON => localized(loc, "#GameUI_CouldNotContactGameServer", text),
                SERVER_TIMEOUT_REASON => localized(loc, "#GameUI_ServerConnectionTimeout", text),
                _ => text.clone(),
            },
            Self::Left(why) if why.is_empty() => {
                let or = "You have been disconnected from the server.";
                localized(loc, "#GameUI_DisconnectedFrom", or)
            }
            Self::Left(why) => {
                let token = "#GameUI_DisconnectedFromServerExtended";
                let or = "You have been disconnected from the server.\nReason: %s1";
                localized(loc, token, or).replace("%s1", why)
            }
        }
    }
}

/// The text of a connection in the state `state`, which has ended because of `why`.
pub fn end_of_connection(state: &ConnState, why: String) -> ErrorText {
    let by_server = matches!(state, ConnState::Disconnected(_));
    if by_server && why != SERVER_TIMEOUT_REASON {
        ErrorText::Left(why)
    } else {
        ErrorText::Plain(why)
    }
}

/// The text when `map` could not be loaded: the original's words (`CL_PrecacheResources`, hw.dll
/// `0x101a44c0`), and what is wrong with the file.
pub fn map_not_loaded(map: &str, error: &str) -> ErrorText {
    ErrorText::Left(format!(
        "Cannot continue without model maps/{map}.bsp, disconnecting.\n{error}"
    ))
}

/// Modal disconnect / VAC / connection error box.
#[derive(Debug, Clone, Default)]
pub struct DisconnectErrorDialog {
    pub open: bool,
    pub message: ErrorText,
    pub window: DialogState,
}

impl DisconnectErrorDialog {
    pub fn trigger(&mut self, message: impl Into<ErrorText>) {
        self.message = message.into();
        self.open = true;
    }

    /// `CLoadingDialog::SetupControlSettingsForErrorDisplay` (`GameUI.dll` `0x1002e085`):
    /// overrides `LoadingDialogError.res`'s `CancelButton` `"#GameUI_Cancel"` to `"#GameUI_Close"`.
    pub fn close_button_label(loc: Option<&LocalizationTable>) -> String {
        loc.map(|l| l.resolve("#GameUI_Close"))
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
            .map_or_else(|| "Close".to_string(), str::to_string)
    }

    /// The window of the loading with the layout for an error (`GameUI.dll` `0x1002d6b0`).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        d: &DialogRenderCtx<'_>,
    ) {
        if !self.open {
            return;
        }
        if let Some(v) = d.vfs {
            runtime.load_res(v, LOADING_ERROR_RES);
        }
        let tc = dialog_tracker_ctx(ctx, d);
        let has_keys = has_keys(ctx, MenuWindow::DisconnectError);
        // Every error has this title (0x1002e020).
        let title = localized(d.loc, "#GameUI_Disconnected", "Disconnected");
        let look = DialogLook {
            area: "cs16_vgui_disconnect_err",
            order: egui::Order::Foreground,
            title: &title,
            icon: d.steam_icon,
            size: window_size(runtime, &tc, LOADING_ERROR_RES, [380.0, 136.0]),
            over: None,
            parts: WindowParts {
                close: false,
                grip: false,
            },
            asleep: !has_keys,
        };
        let mut close = has_keys && ctx.input(|i| i.key_pressed(Key::Escape));
        let new = self.window.is_new(ctx);
        self.window.show(runtime, &tc, &look, |ui, rt, tc, window| {
            let form = TrackerForm::new(rt, tc, d.loc, LOADING_ERROR_RES, window);
            if let Some(focus) = tc.focus {
                // The button has the place 0: TAB leaves it and does not come back.
                let mut focus = focus.borrow_mut();
                focus.page_layout(
                    vec![("CancelButton".into(), 0)],
                    Some("CancelButton".into()),
                );
                if new {
                    focus.open_on("CancelButton");
                }
            }
            let at = [20.0, 32.0, 340.0, 62.0];
            let text = self.message.shown(d.loc);
            form.label_with(ui, rt, "InfoLabel", &text, at);
            let at = [288.0, 98.0, 72.0, 24.0];
            let label = Self::close_button_label(d.loc);
            close |= form.button_with(ui, rt, "CancelButton", &label, at, true);
        });
        self.open &= !close;
    }
}

/// What "Quit" in the menu asks (`GameUI.dll` `0x1003f7c0`).
#[derive(Debug, Clone, Default)]
pub struct QuitQuestion {
    pub open: bool,
    pub window: DialogState,
}

impl QuitQuestion {
    /// Title, text and the two buttons.
    pub fn texts(loc: Option<&LocalizationTable>) -> [String; 4] {
        [
            ("#GameUI_QuitConfirmationTitle", "Quit game"),
            (
                "#GameUI_QuitConfirmationText",
                "Do you wish to stop playing now?",
            ),
            ("#GameUI_Quit", "Quit game"),
            ("#QueryBox_Cancel", "Cancel"),
        ]
        .map(|(token, or)| localized(loc, token, or))
    }

    /// Gives true when the player wants to quit.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        d: &DialogRenderCtx<'_>,
    ) -> bool {
        if !self.open {
            return false;
        }
        let tc = dialog_tracker_ctx(ctx, d);
        let [title, text, ok, cancel] = Self::texts(d.loc);
        let texts = MessageTexts {
            title: &title,
            text: &text,
            ok: &ok,
            cancel: Some(&cancel),
        };
        let area = "cs16_vgui_quit";
        let answer = self.window.ask(runtime, &tc, area, d.steam_icon, &texts);
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        self.open = answer.is_none() && !escape;
        answer == Some(true)
    }
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect};

    #[test]
    fn voice_showbanned_prints_the_ids_as_the_original_does() {
        let mut low_sum = [0u8; 16];
        low_sum[0] = 0x0a;
        let mut high = [0u8; 16];
        high[1] = 0x80;
        let ids = std::collections::BTreeSet::from([high, low_sum]);
        let lines = super::voice_ban_lines(&ids);
        assert_eq!(lines[0], "------- BANNED PLAYERS -------");
        // By the sum of the bytes: 0x0a before 0x80, which sign-extends.
        assert_eq!(lines[1], format!("BAN 0:  A{}", " 0".repeat(15)));
        assert_eq!(lines[2], format!("BAN 1:  0FFFFFF80{}", " 0".repeat(14)));
        assert_eq!(lines[3], "------------------------------");
    }

    use super::*;

    fn names(pairs: &[(u8, &str)]) -> BTreeMap<u8, String> {
        pairs.iter().map(|(s, n)| (*s, n.to_string())).collect()
    }

    #[test]
    fn gap_281_mute_follows_the_player_identity_across_slot_changes() {
        let mut dlg = PlayerListDialogUi::default();
        let mut ids = BTreeMap::new();
        ids.insert(3u8, "STEAM_0:1:777".to_string());
        ids.insert(5u8, "STEAM_0:0:42".to_string());
        dlg.identities = ids;
        let n = names(&[(0, "Me"), (3, "Loud"), (5, "Quiet")]);
        dlg.list_players(&source(&n, &[]));
        dlg.selected_row = Some(1); // slot 3
        assert_eq!(
            dlg.toggle_mute_selected(&source(&n, &[])).as_deref(),
            Some("vban 8")
        );
        assert_eq!(dlg.muted_mask, 1 << 3);

        // Loud disconnects, then rejoins on slot 7 after a map change: still muted.
        let n2 = names(&[(0, "Me"), (5, "Quiet")]);
        dlg.identities.remove(&3);
        assert!(dlg.refresh_mask(&n2));
        assert_eq!(dlg.muted_mask, 0, "nobody muted while the player is gone");
        dlg.identities.insert(7, "STEAM_0:1:777".to_string());
        let n3 = names(&[(0, "Me"), (5, "Quiet"), (7, "loud-renamed")]);
        assert!(dlg.refresh_mask(&n3));
        assert_eq!(dlg.muted_mask, 1 << 7);
        // Another player taking the old slot 3 is NOT muted.
        dlg.identities.insert(3, "STEAM_0:1:9999".to_string());
        let n4 = names(&[(0, "Me"), (3, "Stranger"), (7, "x")]);
        dlg.refresh_mask(&n4);
        assert_eq!(dlg.muted_mask, 1 << 7);
        // Unmuting by identity.
        dlg.list_players(&source(&n4, &[]));
        dlg.selected_row = dlg.slot_order.iter().position(|&s| s == 7);
        assert_eq!(
            dlg.toggle_mute_selected(&source(&n4, &[])).as_deref(),
            Some("vban 0")
        );
        assert!(dlg.muted_ids.is_empty());
    }

    fn source<'a>(names: &'a BTreeMap<u8, String>, bots: &[u8]) -> PlayerListSource<'a> {
        PlayerListSource {
            names,
            bots: Box::leak(Box::new(bots.iter().copied().collect())),
            server: Some("My server"),
        }
    }

    /// The rules of GameUI.dll 0x1003ac20, 0x1003b050 and 0x1003aee0, seen in the original too.
    #[test]
    fn the_player_list_shows_everyone_of_the_moment_it_was_opened() {
        let mut dlg = PlayerListDialogUi::default();
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::default();
        rt.insert_res(
            PLAYER_LIST_RES,
            r#""Resource/PlayerListDialog.res"
{
    "MuteButton" { "ControlName" "Button" "fieldName" "MuteButton" "xpos" "173" "ypos" "326" "wide" "144" "tall" "24" "visible" "1" "enabled" "1" "tabPosition" "3" "Default" "1" }
    "PlayerList" { "ControlName" "ListPanel" "fieldName" "PlayerList" "xpos" "28" "ypos" "38" "wide" "410" "tall" "279" "visible" "1" "enabled" "1" "tabPosition" "1" }
}"#,
        );
        let d = DialogRenderCtx {
            vfs: None,
            loc: None,
            palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
            steam_icon: None,
        };
        let mut press = |dlg: &mut PlayerListDialogUi, players: &PlayerListSource<'_>, key| {
            let mut sent = None;
            // A button hears of a key that was pressed elsewhere in the picture after it.
            for pressed in [true, false] {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    events: Option::into_iter(key)
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: Some(key),
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .collect(),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    sent = sent.take().or(dlg.show(ui.ctx(), &mut rt, players, &d));
                });
                out.textures_delta.clear();
            }
            sent
        };
        let properties =
            |dlg: &PlayerListDialogUi| dlg.rows().iter().map(|r| r[1].clone()).collect::<Vec<_>>();

        let n = names(&[(0, "Me"), (1, "Bot"), (4, "Other"), (6, "")]);
        let players = source(&n, &[1]);
        dlg.activate();
        // The Enter that chose the menu entry does not press the button of the new window.
        assert_eq!(press(&mut dlg, &players, Some(Key::Enter)), None);
        assert_eq!(dlg.selected_row, Some(0));
        assert_eq!(
            dlg.rows().len(),
            3,
            "the own player is in it, an empty slot is not"
        );
        assert_eq!(properties(&dlg), ["", "CPU Player", ""]);

        // Enter mutes, the own player too, and once more takes it back.
        let sent = press(&mut dlg, &players, Some(Key::Enter));
        assert_eq!(sent.as_deref(), Some("vban 1"));
        assert_eq!(properties(&dlg), ["Muted", "CPU Player", ""]);
        let sent = press(&mut dlg, &players, Some(Key::Enter));
        assert_eq!(sent.as_deref(), Some("vban 0"));

        // A bot cannot be muted.
        press(&mut dlg, &players, Some(Key::ArrowDown));
        assert_eq!(dlg.selected_row, Some(1));
        assert_eq!(press(&mut dlg, &players, Some(Key::Enter)), None);

        // Who comes later is not in it; who left is named so when another row is picked.
        let later = names(&[(0, "Me"), (1, "Bot"), (8, "New")]);
        let players = source(&later, &[1]);
        press(&mut dlg, &players, None);
        assert_eq!(properties(&dlg), ["", "CPU Player", ""]);
        press(&mut dlg, &players, Some(Key::End));
        assert_eq!(dlg.selected_row, Some(2));
        assert_eq!(properties(&dlg), ["", "CPU Player", "Disconnected"]);
        assert_eq!(press(&mut dlg, &players, Some(Key::Enter)), None);
        press(&mut dlg, &players, Some(Key::ArrowDown));
        assert_eq!(dlg.selected_row, Some(2), "the last row is the end");
        press(&mut dlg, &players, Some(Key::Home));
        assert_eq!(dlg.selected_row, Some(0));

        press(&mut dlg, &players, Some(Key::Escape));
        assert!(!dlg.open);
        dlg.activate();
        press(&mut dlg, &players, None);
        assert_eq!(dlg.rows().last().unwrap()[0], "New");
    }

    #[test]
    fn gap_281_voice_ban_file_round_trips_in_the_retail_layout() {
        let mut ids = std::collections::BTreeSet::new();
        ids.insert(player_voice_id("STEAM_0:1:777"));
        ids.insert(player_voice_id("Loud"));
        let bytes = encode_voice_ban_file(&ids);
        assert_eq!(&bytes[..4], &1u32.to_le_bytes());
        assert_eq!(bytes.len(), 4 + 2 * 16);
        assert_eq!(decode_voice_ban_file(&bytes), ids);
        // Wrong version / truncated trailing id / empty input never panic and never half-load.
        let mut bad = bytes.clone();
        bad[0] = 9;
        assert!(decode_voice_ban_file(&bad).is_empty());
        assert_eq!(decode_voice_ban_file(&bytes[..bytes.len() - 3]).len(), 1);
        assert!(decode_voice_ban_file(&[]).is_empty());
        assert_ne!(player_voice_id("a"), player_voice_id("b"));
    }

    fn collect_rects(shape: &egui::Shape, out: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Rect(r) => out.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect_rects(s, out)),
            _ => {}
        }
    }

    fn run_loading(
        loading: &mut LoadingDialogUi,
        rt: &mut VguiRuntime,
        escape: bool,
        size: Vec2,
    ) -> (bool, Vec<Rect>) {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let d = DialogRenderCtx {
            vfs: None,
            loc: None,
            palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
            steam_icon: None,
        };
        let events = if escape {
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        } else {
            Vec::new()
        };
        // A new egui Window only sizes itself on its first pass; paint on the second.
        let mut cancelled = false;
        let mut out = egui::FullOutput::default();
        for pass in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(screen),
                events: if pass == 1 {
                    events.clone()
                } else {
                    Vec::new()
                },
                ..Default::default()
            });
            cancelled = loading.show(&ctx, rt, &d);
            out = ctx.end_pass();
            out.textures_delta.clear();
            if cancelled {
                break;
            }
        }
        let mut rects = Vec::new();
        for cs in &out.shapes {
            collect_rects(&cs.shape, &mut rects);
        }
        (cancelled, rects)
    }

    /// Up to 720 lines the interface has its authored size.
    const UNSCALED: Vec2 = Vec2::new(960.0, 720.0);

    const DUAL_RES: &str = r#""Resource/LoadingDialogDualProgress.res"
{
    "LoadingDialog" { "ControlName" "Frame" "xpos" "0" "ypos" "0" "wide" "400" "tall" "200" }
    "progress" { "ControlName" "ProgressBar" "fieldName" "Progress" "xpos" "20" "ypos" "58" "wide" "260" "tall" "24" }
    "Progress2" { "ControlName" "ProgressBar" "fieldName" "Progress2" "xpos" "50" "ypos" "110" "wide" "200" "tall" "30" }
    "CancelButton" { "ControlName" "Button" "fieldName" "CancelButton" "xpos" "288" "ypos" "132" "wide" "72" "tall" "24" "labelText" "Abort" }
}"#;

    /// `CLoadingDialog::OnKeyCodeTyped` (`GameUI.dll` `0x1002da90`): `KEY_ESCAPE` runs
    /// `OnCommand("Cancel")` -- the same path as the Cancel button.
    #[test]
    fn gap_171_escape_cancels_the_loading_dialog() {
        let mut rt = VguiRuntime::default();
        let mut loading = LoadingDialogUi {
            visible: true,
            status_text: "Downloading...".into(),
            progress: 0.5,
            ..Default::default()
        };
        let (cancelled, _) = run_loading(&mut loading, &mut rt, false, UNSCALED);
        assert!(!cancelled);
        assert!(loading.visible);
        let (cancelled, _) = run_loading(&mut loading, &mut rt, true, UNSCALED);
        assert!(cancelled, "Escape must cancel LoadingDialogUi");
        assert!(!loading.visible);
    }

    /// The dual-progress layout comes from `LoadingDialogDualProgress.res`: moving a control in
    /// the `.res` moves the painted bar by exactly that delta.
    #[test]
    fn gap_171_dual_progress_res_drives_bar_geometry() {
        let mut rt = VguiRuntime::default();
        rt.insert_res("resource/LoadingDialogDualProgress.res", DUAL_RES);
        let mut loading = LoadingDialogUi {
            visible: true,
            status_text: "Downloading...".into(),
            progress: 0.5,
            secondary_progress: Some(("maps/de_dust2.bsp".into(), 0.25)),
            ..Default::default()
        };
        let (_, rects) = run_loading(&mut loading, &mut rt, false, UNSCALED);
        let bar1 = rects
            .iter()
            .find(|r| (r.width(), r.height()) == (260.0, 24.0))
            .expect("Progress bar painted at the .res size");
        let bar2 = rects
            .iter()
            .find(|r| (r.width(), r.height()) == (200.0, 30.0))
            .expect("Progress2 bar painted at the .res size");
        assert_eq!(bar2.min.x - bar1.min.x, 50.0 - 20.0);
        assert_eq!(bar2.min.y - bar1.min.y, 110.0 - 58.0);
        let cancel = rects
            .iter()
            .find(|r| (r.width(), r.height()) == (72.0, 24.0))
            .expect("Cancel button painted at the .res size");
        assert_eq!(cancel.min.x - bar1.min.x, 288.0 - 20.0);
        assert_eq!(cancel.min.y - bar1.min.y, 132.0 - 58.0);

        // Same dialog, different .res coordinates -> different geometry.
        let moved = DUAL_RES.replace("\"ypos\" \"110\"", "\"ypos\" \"150\"");
        rt.insert_res("resource/LoadingDialogDualProgress.res", &moved);
        let (_, rects) = run_loading(&mut loading, &mut rt, false, UNSCALED);
        let bar1 = rects
            .iter()
            .find(|r| (r.width(), r.height()) == (260.0, 24.0))
            .unwrap();
        let bar2 = rects
            .iter()
            .find(|r| (r.width(), r.height()) == (200.0, 30.0))
            .unwrap();
        assert_eq!(bar2.min.y - bar1.min.y, 150.0 - 58.0);
    }

    /// Measured in retail build 10210 at 1280x800.
    #[test]
    fn loading_window_stands_where_retail_puts_it() {
        let mut loading = LoadingDialogUi {
            visible: true,
            progress: 0.34,
            ..Default::default()
        };
        let mut rt = VguiRuntime::default();
        let size = Vec2::new(1280.0, 800.0);
        let (_, rects) = run_loading(&mut loading, &mut rt, false, size);
        let has = |x: f32, y: f32, w: f32, h: f32| {
            let want = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
            assert!(rects.contains(&want), "{want:?} in {rects:?}");
        };
        has(429.0, 338.0, 422.0, 124.0);
        has(451.0, 409.0, 288.0, 26.0);
        has(455.0, 413.0, 8.0, 18.0);
        has(749.0, 409.0, 80.0, 26.0);
    }

    /// `GameUI.dll` `0x10026e75`: `sprintf("%02u:%02u:%02u", t/60, t%60, (t*100)%100)`,
    /// placed in `#Valve_ViewDemoStatus` with the speed and state strings.
    #[test]
    fn gap_171_demo_time_label_is_mm_ss_cc_status_line() {
        assert_eq!(demo_clock_string(0.0), "00:00:00");
        assert_eq!(demo_clock_string(75.4), "01:15:40");
        assert_eq!(demo_clock_string(3725.25), "62:05:25");
        assert_eq!(demo_clock_string(-3.0), "00:00:00");

        let mut demo = DemoPlayerUi {
            open: true,
            current_secs: 75.4,
            duration_secs: 185.0,
            state: DemoTransportState::Playing,
            ..Default::default()
        };
        assert_eq!(demo.formatted_time_label(None), "01:15:40  x1  Playing");
        demo.speed = 0.25;
        demo.state = DemoTransportState::Paused;
        assert_eq!(demo.formatted_time_label(None), "01:15:40  x1/4  Paused");
        demo.speed = 4.0;
        demo.state = DemoTransportState::Stopped;
        assert_eq!(demo.formatted_time_label(None), "01:15:40  x4  Stopped");
        // Retail only knows x1/4, x1/2, x1, x2, x4: "faster" tops out at x4.
        demo.speed = 2.0;
        demo.step_command("faster");
        demo.step_command("faster");
        assert_eq!(demo.speed, 4.0);

        // Duration unknown: the 100 Hz tick counter stands in for the clock.
        let ticks = DemoPlayerUi {
            tick: 6500,
            ..Default::default()
        };
        assert_eq!(ticks.formatted_time_label(None), "01:05:00  x1  Stopped");

        // Localization table drives #Valve_ViewDemoStatus / speed / state tokens.
        let mut loc = LocalizationTable::default();
        loc.insert_text(
            "\"lang\"\n{\n\"Tokens\"\n{\n\"Valve_ViewDemoStatus\" \"%s1 | %s2 | %s3\"\n\"Valve_Playing\" \"RUN\"\n\"Valve_x_2\" \"2X\"\n}\n}\n",
        );
        demo.speed = 2.0;
        demo.state = DemoTransportState::Playing;
        assert_eq!(demo.formatted_time_label(Some(&loc)), "01:15:40 | 2X | RUN");
    }

    /// "Close" of the error window has the place 0 in its file: it has the keyboard when the window
    /// opens, and after TAB nothing has it. ENTER belongs to the button with the black frame.
    #[test]
    fn the_close_button_of_an_error_has_the_keys_until_tab() {
        let open_after = |keys: &[Key]| {
            let ctx = egui::Context::default();
            let mut rt = VguiRuntime::default();
            let mut dlg = DisconnectErrorDialog::default();
            dlg.trigger("Kicked");
            let mut frame = |events: Vec<egui::Event>| {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                    events,
                    ..Default::default()
                });
                let d = DialogRenderCtx {
                    vfs: None,
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                };
                dlg.show(&ctx, &mut rt, &d);
                ctx.end_pass().drop_without_applying_deltas();
            };
            frame(Vec::new());
            frame(Vec::new());
            for &key in keys {
                for pressed in [true, false] {
                    frame(vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
                frame(Vec::new());
            }
            dlg.open
        };
        assert!(open_after(&[]));
        assert!(!open_after(&[Key::Space]));
        assert!(!open_after(&[Key::Enter]));
        assert!(open_after(&[Key::Tab]));
        assert!(open_after(&[Key::Tab, Key::Space]));
        assert!(!open_after(&[Key::Tab, Key::Enter]));
    }

    #[test]
    fn gap_171_player_list_error_and_demo_file_dialogs_follow_res_geometry() {
        let d = DialogRenderCtx {
            vfs: None,
            loc: None,
            palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
            steam_icon: None,
        };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 720.0));

        // 1. PlayerListDialog.res moves MuteButton and Button1 by exact .res deltas.
        let plist_res = r#""Resource/PlayerListDialog.res"
{
    "PlayerListDialog" { "ControlName" "CPlayerListDialog" "wide" "480" "tall" "400" }
    "PlayerList" { "ControlName" "ListPanel" "fieldName" "PlayerList" "xpos" "28" "ypos" "38" "wide" "410" "tall" "279" }
    "MuteButton" { "ControlName" "Button" "fieldName" "MuteButton" "xpos" "160" "ypos" "330" "wide" "150" "tall" "24" "labelText" "Mute" }
    "Button1" { "ControlName" "Button" "fieldName" "Button1" "xpos" "350" "ypos" "360" "wide" "90" "tall" "24" "labelText" "Close" }
}"#;
        let run_plist = |res: &str| -> Vec<Rect> {
            let ctx = egui::Context::default();
            let mut rt = VguiRuntime::default();
            rt.insert_res(PLAYER_LIST_RES, res);
            let mut dlg = PlayerListDialogUi {
                open: true,
                ..Default::default()
            };
            let n = names(&[(0, "Me"), (1, "Alice")]);
            let mut out = egui::FullOutput::default();
            for _pass in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                });
                let _ = dlg.show(&ctx, &mut rt, &source(&n, &[]), &d);
                out = ctx.end_pass();
                out.textures_delta.clear();
            }
            let mut rects = Vec::new();
            for cs in &out.shapes {
                collect_rects(&cs.shape, &mut rects);
            }
            rects
        };
        let r1 = run_plist(plist_res);
        let mute1 = r1
            .iter()
            .find(|r| (r.width(), r.height()) == (150.0, 24.0))
            .expect("PlayerList MuteButton painted at .res size");
        let close1 = r1
            .iter()
            .find(|r| (r.width(), r.height()) == (90.0, 24.0))
            .expect("PlayerList Button1 painted at .res size");
        assert_eq!(close1.min.x - mute1.min.x, 350.0 - 160.0);
        assert_eq!(close1.min.y - mute1.min.y, 360.0 - 330.0);

        let moved_plist = plist_res.replace("\"ypos\" \"360\"", "\"ypos\" \"372\"");
        let r2 = run_plist(&moved_plist);
        let mute2 = r2
            .iter()
            .find(|r| (r.width(), r.height()) == (150.0, 24.0))
            .unwrap();
        let close2 = r2
            .iter()
            .find(|r| (r.width(), r.height()) == (90.0, 24.0))
            .unwrap();
        assert_eq!(close2.min.y - mute2.min.y, 372.0 - 330.0);

        // 2. LoadingDialogError.res drives DisconnectErrorDialog CancelButton size and position,
        //    and `SetupControlSettingsForErrorDisplay` (`GameUI.dll 0x1002e085`) overrides retail
        //    `"#GameUI_Cancel"` to `"#GameUI_Close"` ("Close").
        let err_res = r##""Resource/LoadingDialogError.res"
{
    "LoadingDialog" { "ControlName" "Frame" "wide" "380" "tall" "136" }
    "InfoLabel" { "ControlName" "Label" "fieldName" "InfoLabel" "xpos" "20" "ypos" "32" "wide" "340" "tall" "62" }
    "CancelButton" { "ControlName" "Button" "fieldName" "CancelButton" "xpos" "280" "ypos" "96" "wide" "76" "tall" "26" "labelText" "#GameUI_Cancel" }
}"##;
        let mut err_loc = LocalizationTable::default();
        err_loc.insert_text(
            "\"lang\"\n{\n\"Tokens\"\n{\n\"GameUI_Cancel\" \"Cancel\"\n\"GameUI_Close\" \"Close\"\n}\n}\n",
        );
        let d_err = DialogRenderCtx {
            vfs: None,
            loc: Some(&err_loc),
            palette: d.palette,
            steam_icon: None,
        };
        let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
            fn walk(s: &egui::Shape, out: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, out)),
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, &mut out);
            }
            out
        };
        let run_err = |res: &str, escape: bool| -> (bool, Vec<Rect>, Vec<String>) {
            let ctx = egui::Context::default();
            let mut rt = VguiRuntime::default();
            // Force missing font so `VguiFontAtlas` emits inspectable `Shape::Text` with exact strings.
            rt.tracker_scheme.fonts.fonts_mut().insert(
                "default".into(),
                vec![cs_assets::vgui_font::SchemeFontVariant {
                    name: "NonExistentTestFont".into(),
                    tall: 14.0,
                    ..Default::default()
                }],
            );
            rt.insert_res(LOADING_ERROR_RES, res);
            let mut dlg = DisconnectErrorDialog::default();
            dlg.trigger("Server disconnected");
            let ev = if escape {
                vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]
            } else {
                Vec::new()
            };
            let mut out = egui::FullOutput::default();
            for pass in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(screen),
                    events: if pass == 1 { ev.clone() } else { Vec::new() },
                    ..Default::default()
                });
                dlg.show(&ctx, &mut rt, &d_err);
                out = ctx.end_pass();
                out.textures_delta.clear();
            }
            let mut rects = Vec::new();
            for cs in &out.shapes {
                collect_rects(&cs.shape, &mut rects);
            }
            let texts = collect_texts(&out.shapes);
            (dlg.open, rects, texts)
        };
        let (still_open, er, err_texts) = run_err(err_res, false);
        assert!(still_open);
        assert!(
            er.iter().any(|r| (r.width(), r.height()) == (76.0, 26.0)),
            "DisconnectErrorDialog CancelButton must follow LoadingDialogError.res dimensions"
        );
        assert!(
            err_texts.iter().any(|t| t == "Close"),
            "DisconnectErrorDialog must override retail #GameUI_Cancel to #GameUI_Close ('Close'); got {err_texts:?}"
        );
        assert!(
            !err_texts.iter().any(|t| t == "Cancel"),
            "DisconnectErrorDialog must not display raw 'Cancel'; got {err_texts:?}"
        );
        let (after_esc, _, _) = run_err(err_res, true);
        assert!(!after_esc, "Escape must dismiss DisconnectErrorDialog");

        let why = || "Kicked".to_string();
        let left = end_of_connection(&ConnState::Disconnected(why()), why());
        let told = "You have been disconnected from the server.\nReason: Kicked";
        assert_eq!(left.shown(None), told);
        let silent = end_of_connection(&ConnState::Disconnected(String::new()), String::new());
        assert_eq!(silent.shown(None), told.split('\n').next().unwrap());
        let refused = end_of_connection(&ConnState::Rejected(why()), why());
        assert_eq!(refused.shown(None), "Kicked");
        let silent = SERVER_TIMEOUT_REASON.to_string();
        let left = end_of_connection(&ConnState::Disconnected(silent.clone()), silent.clone());
        assert_eq!(left.shown(None), silent);
        let map = map_not_loaded("kz_tower", "file ends early").shown(None);
        let reason = "Cannot continue without model maps/kz_tower.bsp, disconnecting.";
        assert_eq!(map, told.replace("Kicked", reason) + "\nfile ends early");

        // 3. DemoPlayerFileDialog.res drives DemoList/LoadButton/CancelButton geometry + Escape closes.
        let file_res = r#""Resource/DemoPlayerFileDialog"
{
    "DemoList" { "ControlName" "ListPanel" "fieldName" "DemoList" "xpos" "10" "ypos" "32" "wide" "258" "tall" "306" }
    "LoadButton" { "ControlName" "Button" "fieldName" "LoadButton" "xpos" "130" "ypos" "344" "wide" "66" "tall" "24" "labelText" "Load" }
    "CancelButton" { "ControlName" "Button" "fieldName" "CancelButton" "xpos" "204" "ypos" "344" "wide" "62" "tall" "24" "labelText" "Cancel" }
}"#;
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::default();
        rt.insert_res(DEMO_PLAYER_FILE_RES, file_res);
        let mut demo = DemoPlayerUi {
            open: true,
            file_dialog_open: true,
            available_demos: vec!["match.dem".into()],
            ..Default::default()
        };
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            });
            let _ = demo.show(&ctx, &mut rt, &d);
            out = ctx.end_pass();
            out.textures_delta.clear();
        }
        let mut frects = Vec::new();
        for cs in &out.shapes {
            collect_rects(&cs.shape, &mut frects);
        }
        let load_b = frects
            .iter()
            .find(|r| (r.width(), r.height()) == (66.0, 24.0))
            .expect("DemoPlayerFileDialog LoadButton painted at .res size");
        let cancel_b = frects
            .iter()
            .find(|r| (r.width(), r.height()) == (62.0, 24.0))
            .expect("DemoPlayerFileDialog CancelButton painted at .res size");
        assert_eq!(cancel_b.min.x - load_b.min.x, 204.0 - 130.0);

        // Escape closes DemoPlayerFileDialog without closing the main DemoPlayer window.
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        });
        let _ = demo.show(&ctx, &mut rt, &d);
        let mut out2 = ctx.end_pass();
        out2.textures_delta.clear();
        assert!(
            !demo.file_dialog_open,
            "Escape must close DemoPlayerFileDialog"
        );
        assert!(demo.open);
    }

    /// Minimal uncompressed 4x4 32bpp TGA for headless `.res` `ImagePanel` tests.
    fn tiny_tga_4x4() -> Vec<u8> {
        let mut tga = vec![0u8; 18 + 4 * 4 * 4];
        tga[2] = 2; // uncompressed true-color
        tga[12] = 4; // width = 4
        tga[14] = 4; // height = 4
        tga[16] = 32; // bpp = 32
        tga[17] = 0x28; // top-left origin + 8 alpha bits
        for px in tga[18..].as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
        }
        tga
    }

    #[test]
    fn gap_171_vac_loading_dialog_renders_divider_vac_image_and_info_label() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 720.0));
        let vac_res = r##""Resource/LoadingDialog.res"
{
    "LoadingDialog" { "ControlName" "Frame" "wide" "380" "tall" "215" }
    "InfoLabel" { "ControlName" "Label" "fieldName" "InfoLabel" "xpos" "20" "ypos" "34" "wide" "340" "tall" "24" }
    "progress" { "ControlName" "ProgressBar" "fieldName" "Progress" "xpos" "20" "ypos" "64" "wide" "260" "tall" "24" }
    "CancelButton" { "ControlName" "Button" "fieldName" "CancelButton" "xpos" "288" "ypos" "64" "wide" "72" "tall" "24" "labelText" "Cancel" }
    "Divider1" { "ControlName" "Divider" "fieldName" "Divider1" "xpos" "20" "ypos" "104" "wide" "340" "tall" "2" "visible" "1" }
    "VACInfoLabel" { "ControlName" "Label" "fieldName" "VACInfoLabel" "xpos" "90" "ypos" "120" "wide" "260" "tall" "74" "visible" "1" "labelText" "#VAC_ConnectingToSecureServer" }
    "VACImage" { "ControlName" "ImagePanel" "fieldName" "VACImage" "xpos" "30" "ypos" "130" "wide" "64" "tall" "64" "visible" "1" "image" "resource/icon_vac" }
}"##;
        let vfs_mem = Vfs::from_memory([("resource/icon_vac.tga".to_string(), tiny_tga_4x4())]);
        let mut loc = LocalizationTable::default();
        loc.insert_text(
            "\"lang\"\n{\n\"Tokens\"\n{\n\"VAC_ConnectingToSecureServer\" \"VAC-secured server.\"\n}\n}\n",
        );

        let run_vac = |res_src: &str, vfs: &Vfs, dual: bool, missing_font: bool| {
            let ctx = egui::Context::default();
            let mut rt = VguiRuntime::default();
            if missing_font {
                rt.tracker_scheme.fonts.fonts_mut().insert(
                    "default".into(),
                    vec![cs_assets::vgui_font::SchemeFontVariant {
                        name: "NonExistentTestFont".into(),
                        tall: 14.0,
                        ..Default::default()
                    }],
                );
            }
            if !res_src.is_empty() {
                let key = if dual {
                    "resource/LoadingDialogDualProgressVAC.res"
                } else {
                    "resource/LoadingDialogVAC.res"
                };
                rt.insert_res(key, res_src);
            }
            let d = DialogRenderCtx {
                vfs: Some(vfs),
                loc: Some(&loc),
                palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                steam_icon: None,
            };
            let mut loading = LoadingDialogUi {
                visible: true,
                status_text: "Connecting...".into(),
                progress: 0.4,
                secondary_progress: dual.then(|| ("maps/de_dust2.bsp".into(), 0.25)),
                vac_secure: true,
                ..Default::default()
            };
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                });
                let _ = loading.show(&ctx, &mut rt, &d);
                out = ctx.end_pass();
                out.textures_delta.clear();
            }
            let mut rects = Vec::new();
            let mut meshes = Vec::new();
            let mut texts = Vec::new();
            fn walk(
                s: &egui::Shape,
                rects: &mut Vec<Rect>,
                meshes: &mut Vec<Rect>,
                texts: &mut Vec<String>,
            ) {
                match s {
                    egui::Shape::Rect(r) => rects.push(r.rect),
                    egui::Shape::Mesh(m) => meshes.push(m.calc_bounds()),
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, rects, meshes, texts)),
                    _ => {}
                }
            }
            for cs in &out.shapes {
                walk(&cs.shape, &mut rects, &mut meshes, &mut texts);
            }
            (rects, meshes, texts)
        };

        let (rects1, meshes1, texts1) = run_vac(vac_res, &vfs_mem, false, true);
        // The line is a border: a dark row above a bright one.
        let is_line = |r: &&Rect| r.height() == 1.0 && (339.0..=340.0).contains(&r.width());
        let div1 = rects1
            .iter()
            .find(is_line)
            .expect("LoadingDialogVAC must paint Divider1 (340x2)");
        let img1 = meshes1
            .iter()
            .find(|r| (r.width(), r.height()) == (64.0, 64.0))
            .expect("LoadingDialogVAC must paint VACImage (64x64)");
        assert_eq!(img1.min.x - div1.min.x, 30.0 - 20.0);
        assert_eq!(img1.min.y - div1.min.y, 130.0 - 104.0);
        assert!(
            texts1.iter().any(|t| t.contains("VAC-secured")),
            "LoadingDialogVAC must paint VACInfoLabel; got {texts1:?}"
        );

        // Moving VACImage in the .res moves the painted texture quad by the exact delta.
        let moved_vac = vac_res.replace("\"ypos\" \"130\"", "\"ypos\" \"142\"");
        let (rects2, meshes2, _) = run_vac(&moved_vac, &vfs_mem, false, true);
        let div2 = rects2.iter().find(is_line).unwrap();
        let img2 = meshes2
            .iter()
            .find(|r| (r.width(), r.height()) == (64.0, 64.0))
            .unwrap();
        assert_eq!(img2.min.y - div2.min.y, 142.0 - 104.0);

        // Retail VFS verification: both LoadingDialogVAC.res and LoadingDialogDualProgressVAC.res
        // load real valve/resource/icon_vac.tga and paint Divider1 + VACImage.
        let Ok(retail_vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref() != Ok("1"),
                "CS16_REQUIRE_RETAIL=1 but retail game assets were not found"
            );
            eprintln!("SKIPPED: retail game assets not found (set CS16_GAMEDIR)");
            return;
        };
        for dual in [false, true] {
            let (r_rects, r_meshes, _) = run_vac("", &retail_vfs, dual, false);
            assert!(
                r_rects.iter().any(|r| is_line(&r)),
                "retail VAC loading dialog (dual={dual}) must paint Divider1"
            );
            assert!(
                r_meshes
                    .iter()
                    .any(|r| (r.width(), r.height()) == (64.0, 64.0)),
                "retail VAC loading dialog (dual={dual}) must paint valve/resource/icon_vac.tga"
            );
        }
    }

    #[test]
    fn gap_171_demo_player_dialog_uses_464x96_res_geometry_and_load_button_always_opens_file_dialog()
     {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 720.0));
        let demo_res = r#""DemoPlayer/DemoMainPanel.res"
{
    "TimeSlider" { "ControlName" "Slider" "fieldName" "TimeSlider" "xpos" "4" "ypos" "32" "wide" "456" "tall" "32" }
    "LoadButton" { "ControlName" "Button" "fieldName" "LoadButton" "xpos" "12" "ypos" "64" "wide" "26" "tall" "24" }
    "PlayButton" { "ControlName" "Button" "fieldName" "PlayButton" "xpos" "168" "ypos" "64" "wide" "28" "tall" "24" }
    "TimeLabel" { "ControlName" "Label" "fieldName" "TimeLabel" "xpos" "284" "ypos" "64" "wide" "142" "tall" "24" }
    "StopButton" { "ControlName" "Button" "fieldName" "StopButton" "xpos" "426" "ypos" "64" "wide" "24" "tall" "24" }
}"#;
        let d = DialogRenderCtx {
            vfs: None,
            loc: None,
            palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
            steam_icon: None,
        };
        let run_demo = |res: &str| -> (Vec<Rect>, Vec<(String, Pos2)>) {
            let ctx = egui::Context::default();
            let mut rt = VguiRuntime::default();
            rt.tracker_scheme.fonts.fonts_mut().insert(
                "default".into(),
                vec![cs_assets::vgui_font::SchemeFontVariant {
                    name: "NonExistentTestFont".into(),
                    tall: 14.0,
                    ..Default::default()
                }],
            );
            rt.insert_res(DEMO_PLAYER_RES, res);
            let mut demo = DemoPlayerUi {
                open: true,
                state: DemoTransportState::Playing,
                speed: 1.0,
                current_secs: 75.4,
                duration_secs: 120.0,
                ..Default::default()
            };
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                });
                let _ = demo.show(&ctx, &mut rt, &d);
                out = ctx.end_pass();
                out.textures_delta.clear();
            }
            let mut rects = Vec::new();
            let mut texts = Vec::new();
            fn walk(s: &egui::Shape, rects: &mut Vec<Rect>, texts: &mut Vec<(String, Pos2)>) {
                match s {
                    egui::Shape::Rect(r) => rects.push(r.rect),
                    egui::Shape::Text(t) => texts.push((t.galley.text().to_string(), t.pos)),
                    egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, rects, texts)),
                    _ => {}
                }
            }
            for cs in &out.shapes {
                walk(&cs.shape, &mut rects, &mut texts);
            }
            (rects, texts)
        };

        let (rects1, texts1) = run_demo(demo_res);
        // Retail normal-mode DemoPlayerDialog is 464x96 with NO non-retail 440x24 text entry.
        assert!(
            !rects1
                .iter()
                .any(|r| (r.width(), r.height()) == (440.0, 24.0)),
            "DemoPlayerDialog must not render a non-retail 440x24 path text entry"
        );
        let load1 = rects1
            .iter()
            .find(|r| (r.width(), r.height()) == (26.0, 24.0))
            .expect("LoadButton painted at .res size (26x24)");
        let play1 = rects1
            .iter()
            .find(|r| (r.width(), r.height()) == (28.0, 24.0))
            .expect("PlayButton painted at .res size (28x24)");
        assert_eq!(play1.min.x - load1.min.x, 168.0 - 12.0);
        let time1 = texts1
            .iter()
            .find(|(t, _)| t == "01:15:40  x1  Playing")
            .expect("DemoPlayerDialog TimeLabel must paint MM:SS:CC status line");

        // Moving PlayButton and TimeLabel in DemoPlayerDialog.res shifts them by exact delta.
        let moved_res = demo_res
            .replace("\"xpos\" \"168\"", "\"xpos\" \"180\"")
            .replace("\"xpos\" \"284\"", "\"xpos\" \"296\"");
        let (rects2, texts2) = run_demo(&moved_res);
        let load2 = rects2
            .iter()
            .find(|r| (r.width(), r.height()) == (26.0, 24.0))
            .unwrap();
        let play2 = rects2
            .iter()
            .find(|r| (r.width(), r.height()) == (28.0, 24.0))
            .unwrap();
        let time2 = texts2
            .iter()
            .find(|(t, _)| t == "01:15:40  x1  Playing")
            .unwrap();
        assert_eq!(play2.min.x - load2.min.x, 180.0 - 12.0);
        assert_eq!(time2.1.x - load2.min.x - (time1.1.x - load1.min.x), 12.0);

        // Clicking LoadButton MUST open DemoPlayerFileDialog even when a demo is already loaded.
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::default();
        rt.insert_res(DEMO_PLAYER_RES, demo_res);
        let mut demo = DemoPlayerUi {
            open: true,
            available_demos: vec!["match.dem".into(), "other.dem".into()],
            ..Default::default()
        };
        demo.load_demo("match.dem");
        assert!(!demo.selected_demo.is_empty());
        assert!(!demo.file_dialog_open);

        let mut load_center = Pos2::ZERO;
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            });
            let _ = demo.show(&ctx, &mut rt, &d);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            let mut rects = Vec::new();
            for cs in &out.shapes {
                collect_rects(&cs.shape, &mut rects);
            }
            if let Some(r) = rects
                .iter()
                .find(|r| (r.width(), r.height()) == (26.0, 24.0))
            {
                load_center = r.center();
            }
        }
        assert_ne!(load_center, Pos2::ZERO);

        // Press and release primary mouse button over LoadButton.
        for pressed in [true, false] {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(load_center),
                    egui::Event::PointerButton {
                        pos: load_center,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            });
            let _ = demo.show(&ctx, &mut rt, &d);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
        }
        assert!(
            demo.file_dialog_open,
            "clicking LoadButton must open DemoPlayerFileDialog even when selected_demo is non-empty"
        );
    }
}
