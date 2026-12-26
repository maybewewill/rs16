//! The server browser of CS 1.6 (`ServerBrowser.dll`): the lists of its pages with their
//! filters, their files and the queries that fill them. Its windows are in the modules below.

mod add_server;
mod info;
mod window;

use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use cs_assets::scheme::LocalizationTable;
#[cfg(not(target_arch = "wasm32"))]
use cs_proto48::CONNECTIONLESS_HEADER;
#[cfg(not(target_arch = "wasm32"))]
use cs_proto48::bitbuf::MsgReader;
#[cfg(not(target_arch = "wasm32"))]
use cs_proto48::query::{
    S2A_PLAYERS, S2C_CHALLENGE_QUERY, ServerQueryInfo, discover_goldsrc_lan_servers,
    encode_a2s_player_request, query_server_info,
};
use cs_vfs::Vfs;
use egui::{Pos2, Rect, TextureHandle, Vec2};

use add_server::AddServerUi;
use window::OpenMenu;

use crate::ui::screens::server_browser_store::{
    FILTER_KEYS, FILTER_PAGES, Kv, StoredServer, default_server_browser_config, parse_server_lists,
    serialize_server_lists,
};
use crate::ui::vgui_theme::VguiPalette;
use crate::ui::vgui2::{DialogState, PopupMenu, WindowFocus};

/// Render context for [`ServerBrowserUi`].
pub struct ServerBrowserRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub palette: VguiPalette,
    pub steam_icon: Option<&'a TextureHandle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerBrowserTab {
    #[default]
    Internet,
    Favorites,
    History,
    Spectate,
    Lan,
}

impl ServerBrowserTab {
    /// "Friends" of the original is not here: only Steam knows them.
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Internet, "Internet"),
        (Self::Favorites, "Favorites"),
        (Self::History, "History"),
        (Self::Spectate, "Spectate"),
        (Self::Lan, "LAN"),
    ];
}

/// Anti-cheat filter mode matching `ServerBrowser.dll:FUN_10002e70` (`SecureFilter` ComboBox).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecureFilter {
    #[default]
    All,
    SecureOnly,
    InsecureOnly,
}

/// Retail `PingFilter` thresholds (`ServerBrowser.dll` / `serverbrowser_english.txt`).
const PING_FILTER_OPTIONS: &[(&str, &str, u32)] = &[
    ("#ServerBrowser_All", "<All>", 0),
    ("#ServerBrowser_LessThan50", "< 50", 50),
    ("#ServerBrowser_LessThan100", "< 100", 100),
    ("#ServerBrowser_LessThan150", "< 150", 150),
    ("#ServerBrowser_LessThan250", "< 250", 250),
    ("#ServerBrowser_LessThan350", "< 350", 350),
    ("#ServerBrowser_LessThan600", "< 600", 600),
];

#[derive(Debug, Clone, Default)]
pub struct ServerFilter {
    pub game: String,
    pub map: String,
    pub max_ping: u32,
    pub not_full: bool,
    pub has_users: bool,
    pub no_password: bool,
    pub secure_only: bool,
    pub secure_filter: SecureFilter,
}

impl ServerFilter {
    pub fn matches(&self, srv: &ServerBrowserEntry) -> bool {
        self.matches_with(srv, 0)
    }

    /// The anti-cheat filter. The older switch counts while the box has no choice.
    pub fn secure(&self) -> SecureFilter {
        match self.secure_filter {
            SecureFilter::All if self.secure_only => SecureFilter::SecureOnly,
            chosen => chosen,
        }
    }

    /// Whether a server with so many bots is shown (0x10002e70), but without the filter for
    /// servers with an account of Steam.
    pub fn matches_with(&self, srv: &ServerBrowserEntry, bots: u8) -> bool {
        let g = self.game.trim();
        if !g.is_empty() && !g.eq_ignore_ascii_case("<All>") && !srv.game.eq_ignore_ascii_case(g) {
            return false;
        }
        // The beginning of the name (0x10002e38).
        let map = self.map.trim().as_bytes();
        let begins = srv.map.as_bytes().get(..map.len());
        if !begins.is_some_and(|begin| begin.eq_ignore_ascii_case(map)) {
            return false;
        }
        if self.max_ping > 0 && srv.ping_ms > self.max_ping {
            return false;
        }
        if self.not_full && srv.players >= srv.max_players {
            return false;
        }
        if self.has_users && players_of(srv, bots) == 0 {
            return false;
        }
        if self.no_password && srv.password {
            return false;
        }
        match self.secure() {
            SecureFilter::All => true,
            SecureFilter::SecureOnly => srv.vac,
            SecureFilter::InsecureOnly => !srv.vac,
        }
    }
}

/// A column of the lists, in their order (0x10001080).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Password,
    Bots,
    Secure,
    Players,
    Name,
    Game,
    Map,
    Ping,
    Address,
    /// Only the history has it.
    LastPlayed,
}

const COLUMNS: usize = 10;

impl Column {
    fn can_be_hidden(self) -> bool {
        !matches!(self, Self::Password | Self::Secure | Self::Name)
    }
}

/// How many people play on a server with so many bots.
fn players_of(server: &ServerBrowserEntry, bots: u8) -> u8 {
    server.players.saturating_sub(bots)
}

/// Whether a server has not answered yet.
fn is_silent(server: &ServerBrowserEntry) -> bool {
    server.max_players == 0 && server.map.is_empty()
}

/// The texts of a row (0x100069f0); in the columns with pictures the number of the picture.
fn cells(server: &ServerBrowserEntry, bots: u8, last_played: u64) -> Vec<String> {
    let flag = |on: bool| if on { "1".to_string() } else { String::new() };
    let known = |text: String| {
        if is_silent(server) {
            String::new()
        } else {
            text
        }
    };
    let players = format!("{} / {}", players_of(server, bots), server.max_players);
    vec![
        flag(server.password),
        if bots > 0 {
            bots.to_string()
        } else {
            String::new()
        },
        flag(server.vac),
        known(players),
        if server.name.is_empty() {
            server.addr.clone()
        } else {
            server.name.clone()
        },
        server.game.clone(),
        server.map.clone(),
        known(server.ping_ms.to_string()),
        server.addr.clone(),
        played_text(last_played),
    ]
}

/// The day and the time in the history, like `Fri 24 Oct 10:41am` (0x100069f0).
fn played_text(unix_secs: u64) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    if unix_secs > 0
        && let Some(time) = chrono::DateTime::from_timestamp(unix_secs as i64, 0)
    {
        let time = time.with_timezone(&chrono::Local);
        return time.format("%a %d %b %I:%M%P").to_string();
    }
    let _ = unix_secs;
    String::new()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerBrowserEntry {
    pub addr: String,
    pub name: String,
    pub game: String,
    pub map: String,
    pub players: u8,
    pub max_players: u8,
    pub ping_ms: u32,
    pub password: bool,
    pub vac: bool,
    pub spectate_port: bool,
}

impl ServerBrowserEntry {
    /// A server of which only the address is known.
    fn unknown(addr: String) -> Self {
        Self {
            name: addr.clone(),
            addr,
            game: "Counter-Strike".to_string(),
            map: String::new(),
            players: 0,
            max_players: 0,
            ping_ms: 0,
            password: false,
            vac: false,
            spectate_port: false,
        }
    }

    fn is_full(&self) -> bool {
        self.max_players > 0 && self.players >= self.max_players
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoRetryMode {
    #[default]
    Alert,
    Join,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameInfoPlayer {
    pub name: String,
    pub score: i32,
    pub duration_secs: f32,
}

/// Modal state for `Servers/DialogGameInfo.res` / `DialogGameInfo_AutoRetry.res`.
#[derive(Debug, Clone)]
pub struct GameInfoDialogState {
    pub entry: ServerBrowserEntry,
    pub players: Vec<GameInfoPlayer>,
    pub auto_retry: bool,
    pub retry_mode: AutoRetryMode,
    pub slot_alert_ready: bool,
    /// The server did not answer the last time.
    pub silent: bool,
    /// The server has answered since the window opened.
    answered: bool,
    /// The player could not join because the server was full.
    was_full: bool,
    /// When it was asked for the last time.
    asked: f64,
    /// The marked row of the players.
    selected: Option<usize>,
    window: DialogState,
    /// Result slot of the in-flight background `A2S_INFO`/`A2S_PLAYER` fetch (never blocks the
    /// UI thread; see [`GameInfoDialogState::refresh_now`]).
    pending: Option<Arc<Mutex<Option<GameInfoFetch>>>>,
}

/// What a background `CDialogGameInfo` refresh learned about the server.
#[derive(Debug, Clone, Default)]
pub struct GameInfoFetch {
    /// `None` when the server did not answer `A2S_INFO`.
    pub info: Option<ServerBrowserEntry>,
    pub players: Option<Vec<GameInfoPlayer>>,
}

impl GameInfoDialogState {
    pub fn new(entry: ServerBrowserEntry) -> Self {
        Self {
            answered: !is_silent(&entry),
            entry,
            players: Vec::new(),
            auto_retry: false,
            retry_mode: AutoRetryMode::Alert,
            slot_alert_ready: false,
            silent: false,
            was_full: false,
            asked: f64::NEG_INFINITY,
            selected: None,
            window: DialogState::default(),
            pending: None,
        }
    }

    /// Starts a server query on a worker thread; the UI thread never waits on UDP. The answer is
    /// applied by [`poll_fetch`](Self::poll_fetch). A refresh already in flight is not doubled.
    pub fn refresh_now(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let base = self.entry.clone();
            self.refresh_with(move || {
                // It may be a name.
                let addr = base.addr.to_socket_addrs().ok();
                let Some(addr) = addr.and_then(|mut all| all.next()) else {
                    return GameInfoFetch {
                        info: None,
                        players: None,
                    };
                };
                let wait = Duration::from_millis(250);
                let info = query_server_info(addr, wait).ok();
                GameInfoFetch {
                    info: info.map(|q| entry_from_query(q, base.spectate_port).0),
                    players: query_server_players(addr, wait).ok(),
                }
            });
        }
    }

    /// Runs `work` on a background thread and parks its result for [`poll_fetch`](Self::poll_fetch).
    pub fn refresh_with(&mut self, work: impl FnOnce() -> GameInfoFetch + Send + 'static) {
        if self.pending.is_some() {
            return;
        }
        let slot: Arc<Mutex<Option<GameInfoFetch>>> = Arc::new(Mutex::new(None));
        let worker_slot = Arc::clone(&slot);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let spawned = std::thread::Builder::new()
                .name("sb-gameinfo".into())
                .spawn(move || {
                    let fetched = work();
                    if let Ok(mut g) = worker_slot.lock() {
                        *g = Some(fetched);
                    }
                });
            if spawned.is_ok() {
                self.pending = Some(slot);
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (work, worker_slot, slot);
    }

    /// True while a background fetch is in flight.
    pub fn is_fetching(&self) -> bool {
        self.pending.is_some()
    }

    /// Applies a finished background fetch (if any). Returns whether state changed.
    pub fn poll_fetch(&mut self) -> bool {
        let Some(slot) = &self.pending else {
            return false;
        };
        let Some(fetched) = slot.lock().ok().and_then(|mut g| g.take()) else {
            return false;
        };
        self.pending = None;
        match fetched.info {
            Some(info) => {
                self.entry.name = info.name;
                self.entry.game = info.game;
                self.entry.map = info.map;
                self.entry.players = info.players;
                self.entry.max_players = info.max_players;
                self.entry.ping_ms = info.ping_ms;
                self.entry.password = info.password;
                self.entry.vac = info.vac;
                self.answered = true;
                self.silent = false;
            }
            None => self.silent = true,
        }
        if let Some(players) = fetched.players {
            self.players = players;
            self.selected = None;
        }
        true
    }

    /// After every answer: whether a player who waits for a free place is told now
    /// (`slot_alert_ready`), or joins (0x1000b340). Gives the address to connect to.
    pub fn evaluate_auto_retry(&mut self) -> Option<String> {
        if !self.auto_retry || self.entry.max_players == 0 {
            return None;
        }
        if self.entry.players < self.entry.max_players {
            match self.retry_mode {
                AutoRetryMode::Join => return Some(self.entry.addr.clone()),
                AutoRetryMode::Alert => self.slot_alert_ready = true,
            }
        }
        None
    }
}

/// Which list a background refresh fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshTarget {
    Lan,
    Internet,
    Spectate,
    Favorites,
    History,
}

/// A row (or the end of the run) a background refresh worker reports.
#[derive(Debug, Clone)]
pub enum RefreshMsg {
    Server {
        entry: ServerBrowserEntry,
        bots: u8,
    },
    /// The server at this address does not answer.
    Silent(String),
    /// Why there are no servers: the text of the empty list.
    Empty(&'static str),
    Done,
}

struct RefreshJob {
    target: RefreshTarget,
    rx: mpsc::Receiver<RefreshMsg>,
    stop: Arc<AtomicBool>,
}

pub struct ServerBrowserUi {
    pub open: bool,
    pub tab: ServerBrowserTab,
    pub filter: ServerFilter,
    pub show_filters: bool,
    /// The columns the player has taken away on each page. The addresses are not shown at first.
    pub hidden_columns: [[bool; COLUMNS]; 5],
    pub add_server: Option<AddServerUi>,
    pub current_server: Option<ServerBrowserEntry>,
    pub game_info: Option<GameInfoDialogState>,
    pub internet: Vec<ServerBrowserEntry>,
    pub favorites: Vec<ServerBrowserEntry>,
    pub history: Vec<ServerBrowserEntry>,
    pub spectate: Vec<ServerBrowserEntry>,
    pub lan: Vec<ServerBrowserEntry>,
    /// The server that is asked for the internet servers (`cl_masterserver`): a name or an
    /// address, 27010 is the port of one without.
    master: String,
    /// The rows of the open page.
    pub rows: Vec<Vec<String>>,
    /// The address of the selected server on each page.
    selected: [Option<String>; 5],
    /// The text of each page without servers.
    empty_text: [&'static str; 5],
    bots_by_addr: HashMap<String, u8>,
    drag_offset: Vec2,
    custom_size: Option<Vec2>,
    /// The window and the pointer when it has taken one of the edges.
    size_from: (Rect, Pos2),
    focus: WindowFocus,
    /// The last picture with the window, and its page.
    drawn: Option<(u64, ServerBrowserTab)>,
    /// A page has come up; the program fills it then.
    page_shown: bool,
    menu: (PopupMenu, OpenMenu),
    /// The area of the window in front.
    front: &'static str,
    /// The message after a wrong address.
    wrong_address: Option<DialogState>,
    refresh: Option<RefreshJob>,
    /// Address of a password-protected server the user asked to join: the host opens
    /// `DialogServerPassword` for it before connecting (`take_password_request`).
    password_request: Option<String>,
    /// Set when the favourites list changed so the host persists it.
    favorites_dirty: bool,
    /// A modal (the password dialog) is open above the browser: Escape belongs to it.
    pub modal_open: bool,
    /// Unix seconds each address was last joined (`LastPlayed` of `serverbrowser_hist.vdf`).
    last_played: HashMap<String, u64>,
    /// The retail `ServerBrowser.vdf` tree (`gamelist` + per-page `Filters`).
    config: Kv,
    config_tab: ServerBrowserTab,
    config_snapshot: (u32, bool, bool, bool, SecureFilter, bool),
    config_dirty: bool,
}

impl Default for ServerBrowserUi {
    fn default() -> Self {
        let mut hidden = [false; COLUMNS];
        hidden[Column::Address as usize] = true;
        Self {
            open: false,
            tab: ServerBrowserTab::Internet,
            filter: ServerFilter::default(),
            show_filters: false,
            hidden_columns: [hidden; 5],
            add_server: None,
            current_server: None,
            game_info: None,
            internet: Vec::new(),
            favorites: Vec::new(),
            history: Vec::new(),
            spectate: Vec::new(),
            lan: Vec::new(),
            master: String::new(),
            rows: Vec::new(),
            selected: Default::default(),
            empty_text: [
                "",
                "#ServerBrowser_NoFavoriteServers",
                "#ServerBrowser_NoServersPlayed",
                "",
                "#ServerBrowser_NoLanServers",
            ],
            bots_by_addr: HashMap::new(),
            drag_offset: Vec2::ZERO,
            custom_size: None,
            size_from: (Rect::ZERO, Pos2::ZERO),
            focus: WindowFocus::default(),
            drawn: None,
            page_shown: false,
            menu: Default::default(),
            front: window::AREA,
            wrong_address: None,
            refresh: None,
            password_request: None,
            favorites_dirty: false,
            modal_open: false,
            last_played: HashMap::new(),
            config: default_server_browser_config(),
            config_tab: ServerBrowserTab::Internet,
            config_snapshot: (0, false, false, false, SecureFilter::All, false),
            config_dirty: false,
        }
    }
}

/// Seconds since the Unix epoch (0 where the platform has no clock, i.e. wasm).
fn unix_now() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}

/// A `ServerQueryInfo` as a list row and how many of its players are bots.
#[cfg(not(target_arch = "wasm32"))]
fn entry_from_query(q: ServerQueryInfo, spectate: bool) -> (ServerBrowserEntry, u8) {
    let bots = q.bots;
    let entry = ServerBrowserEntry {
        addr: q.addr,
        name: q.name,
        game: if q.game.is_empty() {
            "Counter-Strike".to_string()
        } else {
            q.game
        },
        map: q.map,
        players: q.players,
        max_players: q.max_players,
        ping_ms: q.ping_ms,
        password: q.password_protected,
        vac: q.vac_secure,
        spectate_port: spectate || q.server_type == b'p',
    };
    (entry, bots)
}

impl ServerBrowserUi {
    pub fn set_server_bots(&mut self, addr: impl Into<String>, bots: u8) {
        self.bots_by_addr.insert(addr.into(), bots);
    }

    pub fn server_bots(&self, addr: &str) -> u8 {
        self.bots_by_addr.get(addr).copied().unwrap_or(0)
    }

    /// The server the player is on, for "Add current server".
    pub fn set_connected(&mut self, addr: Option<std::net::SocketAddr>) {
        let addr = addr.map(|addr| addr.to_string());
        if self.current_server.as_ref().map(|now| &now.addr) != addr.as_ref() {
            self.current_server = addr.map(ServerBrowserEntry::unknown);
        }
    }

    pub fn open_game_info(&mut self, entry: ServerBrowserEntry) {
        let mut state = GameInfoDialogState::new(entry);
        state.refresh_now();
        self.game_info = Some(state);
        self.front = info::AREA;
    }

    /// Joins a server. When it is full, the window that tells so can wait for a free place.
    fn join(&mut self, server: ServerBrowserEntry) -> Option<String> {
        if server.is_full() {
            self.open_game_info(server);
            if let Some(info) = &mut self.game_info {
                info.was_full = true;
            }
            return None;
        }
        self.begin_join(&server)
    }

    /// The size of the window (0x100102d0): the one the player gave it, but at least that of its
    /// layout file, and not more than the screen has.
    pub fn resolve_dialog_size(&self, screen_size: Vec2, s_chrome: f32) -> Vec2 {
        let least = (Vec2::new(640.0, 384.0) * s_chrome)
            .floor()
            .min(screen_size);
        let size = self.custom_size.unwrap_or(least);
        size.clamp(least, screen_size).round()
    }

    pub fn add_favorite(&mut self, entry: ServerBrowserEntry) {
        if !self.favorites.iter().any(|s| s.addr == entry.addr) {
            self.favorites.push(entry);
            self.favorites_dirty = true;
            self.sync_rows();
        }
    }

    /// `RemoveFromFavorites` (`#ServerBrowser_RemoveServerFromFavorites`): drops the server from
    /// the Favorites list. Returns whether it was there.
    pub fn remove_favorite(&mut self, addr: &str) -> bool {
        let before = self.favorites.len();
        self.favorites.retain(|s| s.addr != addr);
        let removed = self.favorites.len() != before;
        if removed {
            self.favorites_dirty = true;
            self.sync_rows();
        }
        removed
    }

    fn remove_history(&mut self, addr: &str) {
        self.history.retain(|s| s.addr != addr);
        self.favorites_dirty = true;
        self.sync_rows();
    }

    /// True once after the favourites or history changed; the host then persists
    /// [`server_lists_vdf`](Self::server_lists_vdf).
    pub fn take_favorites_dirty(&mut self) -> bool {
        std::mem::take(&mut self.favorites_dirty)
    }

    fn stored(&self, e: &ServerBrowserEntry) -> StoredServer {
        StoredServer {
            name: if e.name.is_empty() {
                e.addr.clone()
            } else {
                e.name.clone()
            },
            address: e.addr.clone(),
            last_played: self.last_played.get(&e.addr).copied().unwrap_or(0),
        }
    }

    /// Favourites + history as the Steam client writes them (`serverbrowser_hist.vdf`).
    pub fn server_lists_vdf(&self) -> String {
        let fav: Vec<StoredServer> = self.favorites.iter().map(|e| self.stored(e)).collect();
        let hist: Vec<StoredServer> = self.history.iter().map(|e| self.stored(e)).collect();
        serialize_server_lists(&fav, &hist)
    }

    /// Replaces favourites and history with those of a `serverbrowser_hist.vdf` text.
    pub fn load_server_lists_vdf(&mut self, text: &str) {
        let (fav, hist) = parse_server_lists(text);
        let to_entry = |s: &StoredServer| ServerBrowserEntry {
            name: s.name.clone(),
            ..ServerBrowserEntry::unknown(s.address.clone())
        };
        for s in fav.iter().chain(hist.iter()) {
            self.last_played.insert(s.address.clone(), s.last_played);
        }
        self.favorites = fav.iter().map(to_entry).collect();
        self.history = hist.iter().map(to_entry).collect();
        self.favorites_dirty = false;
        self.sync_rows();
    }

    fn tab_key(tab: ServerBrowserTab) -> (&'static str, &'static str) {
        let idx = match tab {
            ServerBrowserTab::Internet => 0,
            ServerBrowserTab::Favorites => 1,
            ServerBrowserTab::History => 2,
            ServerBrowserTab::Spectate => 3,
            ServerBrowserTab::Lan => 4,
        };
        FILTER_PAGES[idx]
    }

    fn write_filter_block(&mut self, tab: ServerBrowserTab) {
        let (_, block_name) = Self::tab_key(tab);
        let f = self.filter.clone();
        let secure = match (f.secure_filter, f.secure_only) {
            (SecureFilter::SecureOnly, _) | (SecureFilter::All, true) => 1,
            (SecureFilter::InsecureOnly, _) => 2,
            _ => 0,
        };
        // "ValidSteamAccount" stays as the file has it: we have no such filter.
        let vals = [
            ("ping", f.max_ping.to_string()),
            ("NoFull", u8::from(f.not_full).to_string()),
            ("NoEmpty", u8::from(f.has_users).to_string()),
            ("NoPassword", u8::from(f.no_password).to_string()),
            ("secure", secure.to_string()),
        ];
        let Some(filters) = self
            .config
            .children_mut()
            .and_then(|c| c.iter_mut().find(|k| k.key == "Filters"))
        else {
            return;
        };
        let Some(blocks) = filters.children_mut() else {
            return;
        };
        if !blocks.iter().any(|b| b.key == block_name) {
            let keys = FILTER_KEYS.iter().map(|k| Kv::string(k, "0"));
            blocks.push(Kv::block(block_name, keys.collect()));
        }
        if let Some(page) = blocks.iter_mut().find(|b| b.key == block_name) {
            for (k, v) in &vals {
                page.set_str(k, v);
            }
        }
    }

    fn read_filter_block(&mut self, tab: ServerBrowserTab) {
        let (_, block_name) = Self::tab_key(tab);
        let Some(page) = self
            .config
            .get_block("Filters")
            .and_then(|f| f.get_block(block_name))
        else {
            return;
        };
        let num = |k: &str| {
            page.get_str(k)
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(0)
        };
        let (ping, nofull, noempty, nopw, secure) = (
            num("ping"),
            num("NoFull") != 0,
            num("NoEmpty") != 0,
            num("NoPassword") != 0,
            num("secure"),
        );
        self.filter.max_ping = ping;
        self.filter.not_full = nofull;
        self.filter.has_users = noempty;
        self.filter.no_password = nopw;
        self.filter.secure_only = false;
        self.filter.secure_filter = match secure {
            1 => SecureFilter::SecureOnly,
            2 => SecureFilter::InsecureOnly,
            _ => SecureFilter::All,
        };
    }

    /// `ServerBrowser.vdf` exactly as retail writes it: `gamelist` (active tab) + per-page
    /// `Filters` only. Never holds server lists.
    pub fn config_vdf(&mut self) -> String {
        let tab = self.tab;
        self.write_filter_block(tab);
        self.config.set_str("gamelist", Self::tab_key(tab).0);
        self.config.to_text()
    }

    /// Restores the active tab and its filters from a `ServerBrowser.vdf` text; malformed text
    /// keeps the retail defaults.
    pub fn load_config_vdf(&mut self, text: &str) {
        let Some(tree) = Kv::parse(text) else {
            return;
        };
        self.config = tree;
        let key = self
            .config
            .get_str("gamelist")
            .unwrap_or("internet")
            .to_ascii_lowercase();
        // The file of the original may name "friends".
        let page = FILTER_PAGES.iter().position(|(k, _)| *k == key);
        let tab = page.and_then(|i| ServerBrowserTab::ALL.get(i));
        self.tab = tab.map_or(ServerBrowserTab::Internet, |(tab, _)| *tab);
        self.config_tab = self.tab;
        let tab = self.tab;
        self.read_filter_block(tab);
        self.config_snapshot = self.filter_snapshot();
        self.config_dirty = false;
        self.sync_rows();
    }

    fn filter_snapshot(&self) -> (u32, bool, bool, bool, SecureFilter, bool) {
        let f = &self.filter;
        (
            f.max_ping,
            f.not_full,
            f.has_users,
            f.no_password,
            f.secure_filter,
            f.secure_only,
        )
    }

    /// Per-frame bookkeeping: switching tabs swaps in that page's filter block (retail keeps one
    /// per page) and any change marks `ServerBrowser.vdf` dirty.
    fn sync_config(&mut self) {
        if self.tab != self.config_tab {
            let old = self.config_tab;
            self.write_filter_block(old);
            self.config_tab = self.tab;
            let tab = self.tab;
            self.read_filter_block(tab);
            self.config_snapshot = self.filter_snapshot();
            self.config_dirty = true;
        } else if self.filter_snapshot() != self.config_snapshot {
            self.config_snapshot = self.filter_snapshot();
            self.config_dirty = true;
        }
    }

    /// True once after the tab/filters changed; the host then writes [`config_vdf`](Self::config_vdf).
    pub fn take_config_dirty(&mut self) -> bool {
        self.sync_config();
        std::mem::take(&mut self.config_dirty)
    }

    /// The address the host should join for `srv`, or `None` when the server needs a password:
    /// then `DialogServerPassword` is requested instead (`JoinServerWithPassword`), and the host
    /// connects with the typed password via [`take_password_request`](Self::take_password_request).
    pub fn begin_join(&mut self, srv: &ServerBrowserEntry) -> Option<String> {
        self.record_history(srv.clone());
        if srv.password {
            self.password_request = Some(srv.addr.clone());
            None
        } else {
            Some(srv.addr.clone())
        }
    }

    /// Takes the pending password-dialog request raised by [`begin_join`](Self::begin_join).
    pub fn take_password_request(&mut self) -> Option<String> {
        self.password_request.take()
    }

    pub fn record_history(&mut self, entry: ServerBrowserEntry) {
        self.record_history_at(entry, unix_now());
    }

    /// [`record_history`](Self::record_history) with an explicit `LastPlayed` timestamp.
    pub fn record_history_at(&mut self, entry: ServerBrowserEntry, unix_secs: u64) {
        self.last_played.insert(entry.addr.clone(), unix_secs);
        self.history.retain(|s| s.addr != entry.addr);
        self.history.insert(0, entry);
        self.history.truncate(32);
        self.favorites_dirty = true;
    }

    fn raw_tab_entries(&self) -> &[ServerBrowserEntry] {
        match self.tab {
            ServerBrowserTab::Internet => &self.internet,
            ServerBrowserTab::Favorites => &self.favorites,
            ServerBrowserTab::History => &self.history,
            ServerBrowserTab::Spectate => &self.spectate,
            ServerBrowserTab::Lan => &self.lan,
        }
    }

    pub fn active_entries(&self) -> Vec<&ServerBrowserEntry> {
        self.raw_tab_entries()
            .iter()
            .filter(|s| self.filter.matches_with(s, self.server_bots(&s.addr)))
            .collect()
    }

    /// The texts of a server in the columns.
    fn cells(&self, server: &ServerBrowserEntry) -> Vec<String> {
        let last_played = self.last_played.get(&server.addr).copied();
        let bots = self.server_bots(&server.addr);
        cells(server, bots, last_played.unwrap_or(0))
    }

    pub fn sync_rows(&mut self) {
        let rows = self.active_entries().into_iter().map(|s| self.cells(s));
        self.rows = rows.collect();
    }

    /// True while a background refresh is running (`StopRefresh` is then offered).
    pub fn is_refreshing(&self) -> bool {
        self.refresh.is_some()
    }

    /// `StopRefresh`: tells the worker to stop; servers found so far stay listed.
    pub fn stop_refresh(&mut self) {
        if let Some(job) = self.refresh.take() {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    fn list_mut(&mut self, target: RefreshTarget) -> &mut Vec<ServerBrowserEntry> {
        match target {
            RefreshTarget::Lan => &mut self.lan,
            RefreshTarget::Internet => &mut self.internet,
            RefreshTarget::Spectate => &mut self.spectate,
            RefreshTarget::Favorites => &mut self.favorites,
            RefreshTarget::History => &mut self.history,
        }
    }

    /// The list that is being filled.
    fn refresh_target(&self) -> Option<RefreshTarget> {
        self.refresh.as_ref().map(|job| job.target)
    }

    /// Starts a refresh of `target` on a worker thread. `work` reports each server through the
    /// sender as it answers and should return soon after `stop` becomes true. The target list is
    /// cleared first (retail clears on refresh); rows then appear incrementally via
    /// [`poll_refresh`](Self::poll_refresh). The UI thread never waits on the network.
    pub fn start_refresh_job(
        &mut self,
        target: RefreshTarget,
        work: impl FnOnce(&mpsc::Sender<RefreshMsg>, &AtomicBool) + Send + 'static,
    ) {
        self.list_mut(target).clear();
        self.sync_rows();
        self.run_job(target, work);
    }

    /// The same without clearing the list.
    fn run_job(
        &mut self,
        target: RefreshTarget,
        work: impl FnOnce(&mpsc::Sender<RefreshMsg>, &AtomicBool) + Send + 'static,
    ) {
        self.stop_refresh();
        let (tx, rx) = mpsc::channel::<RefreshMsg>();
        let stop = Arc::new(AtomicBool::new(false));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let worker_stop = Arc::clone(&stop);
            let spawned = std::thread::Builder::new()
                .name("sb-refresh".into())
                .spawn(move || {
                    work(&tx, &worker_stop);
                    let _ = tx.send(RefreshMsg::Done);
                });
            if spawned.is_err() {
                return;
            }
            self.refresh = Some(RefreshJob { target, rx, stop });
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (target, work, tx, rx, stop);
    }

    /// Drains the rows the refresh worker has found so far into the list. Returns whether the
    /// list changed. Call once per frame.
    pub fn poll_refresh(&mut self) -> bool {
        let Some(job) = &self.refresh else {
            return false;
        };
        let target = job.target;
        let mut found = Vec::new();
        let finished = loop {
            match job.rx.try_recv() {
                Ok(RefreshMsg::Done) | Err(TryRecvError::Disconnected) => break true,
                Ok(msg) => found.push(msg),
                Err(TryRecvError::Empty) => break false,
            }
        };
        let changed = !found.is_empty();
        // These keep the servers that the player has chosen.
        let kept = matches!(target, RefreshTarget::Favorites | RefreshTarget::History);
        for msg in found {
            match msg {
                RefreshMsg::Server { entry, bots } => {
                    self.bots_by_addr.insert(entry.addr.clone(), bots);
                    let list = self.list_mut(target);
                    if let Some(slot) = list.iter_mut().find(|e| e.addr == entry.addr) {
                        *slot = entry;
                    } else if !kept {
                        list.push(entry);
                    }
                }
                RefreshMsg::Silent(addr) => {
                    let list = self.list_mut(target);
                    if let Some(server) = list.iter_mut().find(|e| e.addr == addr) {
                        let name = std::mem::take(&mut server.name);
                        *server = ServerBrowserEntry {
                            name,
                            ..ServerBrowserEntry::unknown(addr)
                        };
                    }
                }
                RefreshMsg::Empty(why) => {
                    let page = match target {
                        RefreshTarget::Internet => ServerBrowserTab::Internet,
                        RefreshTarget::Spectate => ServerBrowserTab::Spectate,
                        _ => continue,
                    };
                    self.empty_text[page as usize] = why;
                }
                RefreshMsg::Done => {}
            }
        }
        if finished {
            self.refresh = None;
        }
        if changed {
            self.sync_rows();
        }
        changed
    }

    pub fn refresh_lan(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.start_refresh_job(RefreshTarget::Lan, |tx, stop| {
            for q in discover_goldsrc_lan_servers(Duration::from_millis(300)) {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let (entry, bots) = entry_from_query(q, false);
                let _ = tx.send(RefreshMsg::Server { entry, bots });
            }
        });
        #[cfg(target_arch = "wasm32")]
        self.sync_rows();
    }

    pub fn set_master(&mut self, master: &str) {
        if self.master != master {
            self.master = master.to_string();
        }
    }

    pub fn refresh_from_master(&mut self, spectate_only: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (target, filter) = if spectate_only {
                let filter = "\\gamedir\\cstrike\\proxy\\1";
                (RefreshTarget::Spectate, filter)
            } else {
                (RefreshTarget::Internet, "\\gamedir\\cstrike")
            };
            let master = self.master.trim().to_string();
            self.start_refresh_job(target, move |tx, _| {
                let wait = Duration::from_millis(500);
                let ask = |master| {
                    cs_master::client::query_master_servers(master, 0xFF, filter, wait).ok()
                };
                let why = match find_master(&master).and_then(ask) {
                    None => "#ServerBrowser_MasterServerNotResponsive",
                    Some(list) if list.is_empty() => {
                        "#ServerBrowser_MasterServerHasNoServersListed"
                    }
                    Some(list) => {
                        let list: Vec<String> =
                            list.into_iter().take(64).map(|a| a.to_string()).collect();
                        ask_servers(&list, spectate_only, tx);
                        "#ServerBrowser_NoInternetGamesResponded"
                    }
                };
                let _ = tx.send(RefreshMsg::Empty(why));
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = spectate_only;
            self.sync_rows();
        }
    }

    /// Fills the open page anew.
    pub fn refresh_active_tab(&mut self) {
        match self.tab {
            ServerBrowserTab::Lan => self.refresh_lan(),
            ServerBrowserTab::Internet => self.refresh_from_master(false),
            ServerBrowserTab::Spectate => self.refresh_from_master(true),
            _ => self.refresh_listed(),
        }
    }

    /// Asks the servers of the open page again.
    fn refresh_listed(&mut self) {
        self.refresh_servers(self.raw_tab_entries().to_vec());
    }

    /// Asks some servers of the open page again.
    fn refresh_servers(&mut self, servers: Vec<ServerBrowserEntry>) {
        self.sync_rows();
        #[cfg(not(target_arch = "wasm32"))]
        if !servers.is_empty() {
            let target = match self.tab {
                ServerBrowserTab::Internet => RefreshTarget::Internet,
                ServerBrowserTab::Favorites => RefreshTarget::Favorites,
                ServerBrowserTab::History => RefreshTarget::History,
                ServerBrowserTab::Spectate => RefreshTarget::Spectate,
                ServerBrowserTab::Lan => RefreshTarget::Lan,
            };
            let places: Vec<String> = servers.into_iter().map(|s| s.addr).collect();
            let spectate = target == RefreshTarget::Spectate;
            self.run_job(target, move |tx, _| ask_servers(&places, spectate, tx));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = servers;
    }

    /// True once after a page has come up; the program then calls
    /// [`refresh_shown_page`](Self::refresh_shown_page).
    pub fn take_page_shown(&mut self) -> bool {
        std::mem::take(&mut self.page_shown)
    }

    /// A page with servers of its own asks them again whenever it comes up, the others are filled
    /// once (0x10005050, 0x1000d0b0).
    pub fn refresh_shown_page(&mut self) {
        let filled_once = matches!(
            self.tab,
            ServerBrowserTab::Internet | ServerBrowserTab::Spectate | ServerBrowserTab::Lan
        );
        if !filled_once || self.raw_tab_entries().is_empty() {
            self.refresh_active_tab();
        }
    }
}

/// So many servers are asked at once.
#[cfg(not(target_arch = "wasm32"))]
const ASKED_AT_ONCE: usize = 16;

/// Asks servers for what the lists show, until nobody waits for the answers any more.
#[cfg(not(target_arch = "wasm32"))]
fn find_master(name: &str) -> Option<SocketAddr> {
    const PORT: u16 = 27010;
    // Windows takes a name without letters for this computer.
    if name.is_empty() || name.starts_with(':') {
        return None;
    }
    let mut found = if name.contains(':') {
        name.to_socket_addrs().ok()?
    } else {
        (name, PORT).to_socket_addrs().ok()?
    };
    found.find(SocketAddr::is_ipv4)
}

#[cfg(not(target_arch = "wasm32"))]
fn ask_servers(places: &[String], spectate: bool, tx: &mpsc::Sender<RefreshMsg>) {
    let ask = |place: &String| {
        let addr = place.to_socket_addrs().ok().and_then(|mut all| all.next());
        let wait = Duration::from_millis(250);
        let answer = addr.and_then(|addr| query_server_info(addr, wait).ok());
        let message = match answer {
            Some(answer) => {
                let (entry, bots) = entry_from_query(answer, spectate);
                RefreshMsg::Server {
                    entry: ServerBrowserEntry {
                        addr: place.clone(),
                        ..entry
                    },
                    bots,
                }
            }
            None => RefreshMsg::Silent(place.clone()),
        };
        tx.send(message).is_ok()
    };
    for some in places.chunks(ASKED_AT_ONCE) {
        let wanted = std::thread::scope(|scope| {
            let asked: Vec<_> = some.iter().map(|p| scope.spawn(|| ask(p))).collect();
            asked.into_iter().all(|one| one.join().unwrap_or(false))
        });
        if !wanted {
            return;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn query_server_players(
    addr: SocketAddr,
    timeout: Duration,
) -> Result<Vec<GameInfoPlayer>, String> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let mut challenge = -1i32;
    let mut buf = [0u8; 4096];
    for _ in 0..2 {
        let req = encode_a2s_player_request(challenge);
        sock.send_to(&req, addr).map_err(|e| e.to_string())?;
        let (len, _) = sock.recv_from(&mut buf).map_err(|e| e.to_string())?;
        let mut r = MsgReader::new(&buf[..len]);
        let hdr = r.read_i32().map_err(|e| e.to_string())?;
        if hdr != CONNECTIONLESS_HEADER {
            return Err("bad connectionless header".into());
        }
        let kind = r.read_u8().map_err(|e| e.to_string())?;
        if kind == S2C_CHALLENGE_QUERY {
            challenge = r.read_i32().map_err(|e| e.to_string())?;
            continue;
        }
        if kind == S2A_PLAYERS {
            let count = r.read_u8().map_err(|e| e.to_string())?;
            let mut players = Vec::with_capacity(usize::from(count));
            for _ in 0..count {
                let _idx = r.read_u8().map_err(|e| e.to_string())?;
                let name = r.read_str().map_err(|e| e.to_string())?;
                let score = r.read_i32().map_err(|e| e.to_string())?;
                let duration_secs = r.read_f32().map_err(|e| e.to_string())?;
                players.push(GameInfoPlayer {
                    name,
                    score,
                    duration_secs,
                });
            }
            return Ok(players);
        }
        return Err(format!("unexpected opcode {kind}"));
    }
    Err("player query challenge failed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::vgui2::VguiRuntime;
    use egui::{Key, Pos2, Rect};

    fn sample_entry(
        addr: &str,
        game: &str,
        map: &str,
        ping_ms: u32,
        vac: bool,
    ) -> ServerBrowserEntry {
        ServerBrowserEntry {
            addr: addr.to_string(),
            name: format!("Server {addr}"),
            game: game.to_string(),
            map: map.to_string(),
            players: 10,
            max_players: 16,
            ping_ms,
            password: false,
            vac,
            spectate_port: false,
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn the_master_server_has_a_name_or_an_address() {
        let found = |name| find_master(name).map(|a| a.to_string());
        assert_eq!(found("127.0.0.1").as_deref(), Some("127.0.0.1:27010"));
        assert_eq!(found("127.0.0.1:27011").as_deref(), Some("127.0.0.1:27011"));
        assert_eq!(found("localhost").as_deref(), Some("127.0.0.1:27010"));
        for nobody in ["", ":", ":27010", "127.0.0.1:port"] {
            assert_eq!(found(nobody), None, "{nobody}");
        }
    }

    #[test]
    fn default_size_is_640x384_scaled_and_clamped_and_persists_custom() {
        let mut sb = ServerBrowserUi::default();
        assert_eq!(
            sb.resolve_dialog_size(Vec2::new(1280.0, 720.0), 1.0),
            Vec2::new(640.0, 384.0)
        );
        assert_eq!(
            sb.resolve_dialog_size(Vec2::new(1920.0, 1080.0), 1.5),
            Vec2::new(960.0, 576.0)
        );
        assert_eq!(
            sb.resolve_dialog_size(Vec2::new(500.0, 300.0), 1.0),
            Vec2::new(500.0, 300.0)
        );

        sb.custom_size = Some(Vec2::new(820.0, 500.0));
        assert_eq!(
            sb.resolve_dialog_size(Vec2::new(1280.0, 720.0), 1.0),
            Vec2::new(820.0, 500.0)
        );
        assert!(
            sb.hidden_columns[0][Column::Address as usize],
            "col 8 IPAddr must be hidden by default"
        );
    }

    #[test]
    fn filters_handle_game_ping_and_3_state_secure() {
        let mut sb = ServerBrowserUi::default();
        let s_cs_vac_low = sample_entry("10.0.0.1:27015", "Counter-Strike", "de_dust2", 42, true);
        let s_cs_insec_mid =
            sample_entry("10.0.0.2:27015", "Counter-Strike", "de_inferno", 95, false);
        let s_hl_vac_hi = sample_entry("10.0.0.3:27015", "Half-Life", "crossfire", 180, true);
        sb.internet = vec![
            s_cs_vac_low.clone(),
            s_cs_insec_mid.clone(),
            s_hl_vac_hi.clone(),
        ];

        sb.filter.game = "Counter-Strike".into();
        assert_eq!(sb.active_entries().len(), 2);

        sb.filter.max_ping = 50;
        assert_eq!(sb.active_entries().len(), 1);
        assert_eq!(sb.active_entries()[0].addr, "10.0.0.1:27015");

        sb.filter.max_ping = 0;
        sb.filter.secure_filter = SecureFilter::InsecureOnly;
        assert_eq!(sb.active_entries().len(), 1);
        assert_eq!(sb.active_entries()[0].addr, "10.0.0.2:27015");

        sb.filter.secure_filter = SecureFilter::SecureOnly;
        assert_eq!(sb.active_entries().len(), 1);
        assert_eq!(sb.active_entries()[0].addr, "10.0.0.1:27015");

        sb.filter.secure_filter = SecureFilter::All;
        assert_eq!(sb.active_entries().len(), 2);
    }

    #[test]
    fn the_filters_follow_the_rules_of_the_original() {
        let server = sample_entry("10.0.0.1:27015", "Counter-Strike", "de_dust2", 50, true);
        let passes = |filter: ServerFilter, bots| filter.matches_with(&server, bots);
        let map = |map: &str| ServerFilter {
            map: map.into(),
            ..Default::default()
        };
        assert!(passes(map("DE_du"), 0), "the beginning, whatever the case");
        assert!(!passes(map("dust2"), 0));
        assert!(!passes(map("de_dust2_long"), 0));
        let ping = |max_ping| ServerFilter {
            max_ping,
            ..Default::default()
        };
        assert!(passes(ping(50), 0));
        assert!(!passes(ping(49), 0));
        let has_users = ServerFilter {
            has_users: true,
            ..Default::default()
        };
        assert!(passes(has_users.clone(), 9));
        assert!(!passes(has_users, 10), "bots are no users");
    }

    #[test]
    fn bots_column_toggleable_ip_col_favorites_and_game_info_auto_retry_render() {
        let mut sb = ServerBrowserUi {
            open: true,
            tab: ServerBrowserTab::Favorites,
            ..Default::default()
        };
        let mut full_srv =
            sample_entry("192.168.1.50:27015", "Counter-Strike", "de_nuke", 18, true);
        full_srv.players = 16;
        full_srv.max_players = 16;
        sb.set_server_bots(&full_srv.addr, 4);
        assert_eq!(sb.server_bots(&full_srv.addr), 4);

        sb.set_connected(full_srv.addr.parse().ok());
        sb.add_favorite(full_srv.clone());
        sb.show_filters = true;
        sb.hidden_columns[1][Column::Address as usize] = false;
        sb.open_game_info(full_srv);
        // Auto-retry transitions cleanly when a slot opens.
        if let Some(ref mut gi) = sb.game_info {
            gi.auto_retry = true;
            gi.retry_mode = AutoRetryMode::Join;
            gi.entry.players = 15;
            assert_eq!(
                gi.evaluate_auto_retry().as_deref(),
                Some("192.168.1.50:27015")
            );
        }

        let mut rt = VguiRuntime::new();
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            sb.show(
                ui.ctx(),
                &mut rt,
                &ServerBrowserRenderCtx {
                    vfs: None,
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                },
            );
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }

    fn wait_until(mut cond: impl FnMut() -> bool) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(5) {
            if cond() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn gap_170_refresh_never_blocks_the_ui_thread_and_streams_rows() {
        let mut sb = ServerBrowserUi::default();
        let started = std::time::Instant::now();
        sb.start_refresh_job(RefreshTarget::Internet, |tx, _stop| {
            for i in 0..3u8 {
                // A slow A2S round trip per server.
                std::thread::sleep(std::time::Duration::from_millis(250));
                let _ = tx.send(RefreshMsg::Server {
                    entry: sample_entry(
                        &format!("10.0.0.{i}:27015"),
                        "Counter-Strike",
                        "de_dust2",
                        10,
                        false,
                    ),
                    bots: i,
                });
            }
        });
        // Returned long before the first server could answer (250ms) -- no main-thread freeze.
        assert!(started.elapsed() < std::time::Duration::from_millis(150));
        assert!(sb.is_refreshing());
        assert!(sb.internet.is_empty());

        // The first row shows up while the refresh is still running (incremental rows).
        assert!(wait_until(|| {
            sb.poll_refresh();
            !sb.internet.is_empty()
        }));
        assert!(
            sb.is_refreshing(),
            "refresh still in progress after first row"
        );
        assert_eq!(sb.rows.len(), sb.internet.len());
        // ... and finishes with all rows and the side data.
        assert!(wait_until(|| {
            sb.poll_refresh();
            !sb.is_refreshing()
        }));
        assert_eq!(sb.internet.len(), 3);
        assert_eq!(sb.server_bots("10.0.0.2:27015"), 2);
    }

    #[test]
    fn gap_170_stop_refresh_halts_the_worker_and_keeps_found_servers() {
        let exited = Arc::new(AtomicBool::new(false));
        let worker_exited = Arc::clone(&exited);
        let mut sb = ServerBrowserUi::default();
        sb.start_refresh_job(RefreshTarget::Lan, move |tx, stop| {
            let mut i = 0u8;
            while !stop.load(Ordering::Relaxed) {
                let _ = tx.send(RefreshMsg::Server {
                    entry: sample_entry(
                        &format!("192.168.0.{i}:27015"),
                        "Counter-Strike",
                        "de_dust2",
                        5,
                        false,
                    ),
                    bots: 0,
                });
                i = i.wrapping_add(1);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            worker_exited.store(true, Ordering::Relaxed);
        });
        assert!(wait_until(|| {
            sb.poll_refresh();
            !sb.lan.is_empty()
        }));
        sb.stop_refresh();
        assert!(!sb.is_refreshing());
        assert!(
            wait_until(|| exited.load(Ordering::Relaxed)),
            "worker honours StopRefresh"
        );
        let kept = sb.lan.len();
        assert!(kept >= 1, "servers found before the stop stay listed");
        sb.poll_refresh();
        assert_eq!(sb.lan.len(), kept, "nothing is added after the stop");
    }

    #[test]
    fn gap_170_password_server_asks_for_password_before_connecting() {
        let mut sb = ServerBrowserUi::default();
        let mut locked = sample_entry("10.1.1.1:27015", "Counter-Strike", "de_dust2", 3, false);
        locked.password = true;
        assert_eq!(
            sb.begin_join(&locked),
            None,
            "no connect before the password"
        );
        assert_eq!(
            sb.take_password_request().as_deref(),
            Some("10.1.1.1:27015")
        );
        assert!(sb.take_password_request().is_none());
        assert_eq!(
            sb.history[0].addr, "10.1.1.1:27015",
            "History records the join attempt"
        );

        let open = sample_entry("10.1.1.2:27015", "Counter-Strike", "de_dust2", 3, false);
        assert_eq!(sb.begin_join(&open).as_deref(), Some("10.1.1.2:27015"));
        assert!(sb.take_password_request().is_none());
        assert_eq!(sb.history[0].addr, "10.1.1.2:27015");
    }

    #[test]
    fn gap_170_escape_belongs_to_the_password_modal_not_the_browser() {
        let mut sb = ServerBrowserUi {
            open: true,
            modal_open: true,
            ..Default::default()
        };
        let mut rt = VguiRuntime::new();
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: Some(Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            sb.show(
                ui.ctx(),
                &mut rt,
                &ServerBrowserRenderCtx {
                    vfs: None,
                    loc: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    steam_icon: None,
                },
            );
        });
        out.textures_delta.clear();
        assert!(
            sb.open,
            "Escape with the password modal open must not close the browser"
        );
    }

    #[test]
    fn gap_170_favorites_and_history_roundtrip_through_the_steam_hist_vdf() {
        let mut sb = ServerBrowserUi {
            tab: ServerBrowserTab::Favorites,
            ..Default::default()
        };
        sb.add_favorite(sample_entry(
            "1.1.1.1:27015",
            "Counter-Strike",
            "de_dust2",
            3,
            false,
        ));
        sb.add_favorite(sample_entry(
            "2.2.2.2:27016",
            "Counter-Strike",
            "cs_italy",
            3,
            false,
        ));
        sb.record_history_at(
            sample_entry("3.3.3.3:27015", "Counter-Strike", "de_nuke", 3, false),
            1_760_801_483,
        );
        assert!(sb.take_favorites_dirty());
        assert_eq!(sb.rows.len(), 2);

        let vdf = sb.server_lists_vdf();
        assert!(vdf.starts_with("\"Filters\"\n{\n\t\"favorites\"\n\t{\n\t\t\"1\"\n"));
        assert!(vdf.contains("\t\"history\"\n"));
        assert!(vdf.contains("\t\t\t\"address\"\t\t\"3.3.3.3:27015\"\n"));
        assert!(vdf.contains("\t\t\t\"LastPlayed\"\t\t\"1760801483\"\n"));
        let mut loaded = ServerBrowserUi::default();
        loaded.load_server_lists_vdf(&vdf);
        assert_eq!(loaded.favorites.len(), 2);
        assert_eq!(loaded.favorites[1].addr, "2.2.2.2:27016");
        assert_eq!(loaded.history[0].addr, "3.3.3.3:27015");
        assert_eq!(
            loaded.server_lists_vdf(),
            vdf,
            "load -> save is byte-stable"
        );

        assert!(sb.remove_favorite("1.1.1.1:27015"));
        assert!(!sb.remove_favorite("1.1.1.1:27015"));
        assert!(sb.take_favorites_dirty());
        assert_eq!(sb.rows.len(), 1, "the list drops the row immediately");
        let mut reloaded = ServerBrowserUi::default();
        reloaded.load_server_lists_vdf(&sb.server_lists_vdf());
        assert_eq!(reloaded.favorites.len(), 1);
        assert_eq!(reloaded.favorites[0].addr, "2.2.2.2:27016");
    }

    #[test]
    fn gap_170_server_browser_vdf_stays_retail_gamelist_plus_filters_only() {
        let mut sb = ServerBrowserUi::default();
        sb.add_favorite(sample_entry(
            "1.1.1.1:27015",
            "Counter-Strike",
            "de_dust2",
            3,
            false,
        ));
        // Fresh file == the retail first-run file.
        assert_eq!(
            sb.config_vdf(),
            crate::ui::screens::server_browser_store::default_server_browser_config().to_text()
        );
        assert!(
            !sb.config_vdf().contains("1.1.1.1"),
            "no server lists in ServerBrowser.vdf"
        );

        // Changing the tab + filters is reflected under the right page and survives a reload.
        sb.tab = ServerBrowserTab::Lan;
        assert!(sb.take_config_dirty());
        sb.filter.max_ping = 100;
        sb.filter.no_password = true;
        sb.filter.secure_filter = SecureFilter::InsecureOnly;
        assert!(sb.take_config_dirty());
        let text = sb.config_vdf();
        let tree = Kv::parse(&text).unwrap();
        assert_eq!(tree.children().len(), 2, "only gamelist + Filters");
        assert_eq!(tree.get_str("gamelist"), Some("lan"));
        let lan = tree
            .get_block("Filters")
            .unwrap()
            .get_block("LanGames")
            .unwrap();
        assert_eq!(lan.get_str("ping"), Some("100"));
        assert_eq!(lan.get_str("NoPassword"), Some("1"));
        assert_eq!(lan.get_str("secure"), Some("2"));
        let net = tree
            .get_block("Filters")
            .unwrap()
            .get_block("InternetGames")
            .unwrap();
        assert_eq!(net.get_str("ping"), Some("0"));

        let mut loaded = ServerBrowserUi::default();
        loaded.load_config_vdf(&text);
        assert_eq!(loaded.tab, ServerBrowserTab::Lan);
        assert_eq!(loaded.filter.max_ping, 100);
        assert!(loaded.filter.no_password);
        assert_eq!(loaded.filter.secure_filter, SecureFilter::InsecureOnly);
        assert_eq!(loaded.config_vdf(), text, "round-trip is exact");

        // Switching to another page swaps that page's own filter block in.
        loaded.tab = ServerBrowserTab::Internet;
        assert!(loaded.take_config_dirty());
        assert_eq!(loaded.filter.max_ping, 0);
        loaded.tab = ServerBrowserTab::Lan;
        loaded.take_config_dirty();
        assert_eq!(loaded.filter.max_ping, 100);
    }

    /// Only Steam knows friends and accounts, so the page and the filter are not here.
    #[test]
    fn a_file_of_the_original_with_things_of_steam_shows_all_servers() {
        let mut file = ServerBrowserUi::default()
            .config_vdf()
            .replace("internet", "friends");
        file = file.replace(
            "\"ValidSteamAccount\"\t\t\"0\"",
            "\"ValidSteamAccount\"\t\t\"1\"",
        );
        assert_eq!(file.matches("\"ValidSteamAccount\"\t\t\"1\"").count(), 6);
        let mut sb = ServerBrowserUi::default();
        sb.load_config_vdf(&file);
        assert_eq!(sb.tab, ServerBrowserTab::Internet);
        sb.internet = vec![sample_entry("10.0.0.1:27015", "cs", "de_nuke", 9, false)];
        assert_eq!(sb.active_entries().len(), 1);
        // The original finds its own settings again.
        assert_eq!(sb.config_vdf(), file.replace("friends", "internet"));
    }

    #[test]
    fn gap_170_game_info_query_runs_off_thread_and_feeds_auto_retry() {
        let mut full = sample_entry("3.3.3.3:27015", "Counter-Strike", "de_nuke", 18, false);
        full.players = 16;
        full.max_players = 16;
        let mut gi = GameInfoDialogState::new(full.clone());
        assert!(!gi.auto_retry, "the player turns it on");
        gi.auto_retry = true;
        gi.retry_mode = AutoRetryMode::Join;

        let started = std::time::Instant::now();
        let mut now_open = full.clone();
        now_open.players = 12;
        gi.refresh_with(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            GameInfoFetch {
                info: Some(now_open),
                players: Some(vec![GameInfoPlayer {
                    name: "p".into(),
                    score: 3,
                    duration_secs: 1.0,
                }]),
            }
        });
        assert!(started.elapsed() < std::time::Duration::from_millis(150));
        assert!(gi.is_fetching());
        assert_eq!(
            gi.entry.players, 16,
            "nothing applied before the answer arrives"
        );
        assert!(wait_until(|| gi.poll_fetch()));
        assert_eq!(gi.entry.players, 12);
        assert_eq!(gi.players.len(), 1);
        assert_eq!(gi.evaluate_auto_retry().as_deref(), Some("3.3.3.3:27015"));

        let mut dead = GameInfoDialogState::new(full);
        dead.refresh_with(GameInfoFetch::default);
        assert!(wait_until(|| dead.poll_fetch()));
        assert!(dead.silent);
    }
}
