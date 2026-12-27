//! Shared pure-Rust modding platform services used identically by `cs-mod-host` (`.wasm`/`.py`)
//! and `cs-amxx` (`.amxx`) so all plugin runtimes share one `MenuManager`, `LangCatalog`,
//! `AdminRegistry`, `NVaultStore`, $O(\log N)$ `LeaderboardStore`, and polyglot `RpcBus`.
//!
//! Clean-room GPL-3.0-or-later implementation citing AMX Mod X (`newmenus.cpp`, `CLang.cpp`,
//! `admin.sma`, `users.ini`, `nvault`, `csx`, read 2026-11-26). Zero `unsafe`, `wasm32`-clean.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::ops::{AdminFlags, LeaderboardEntry, MenuCreateSpec, MenuItemSpec, RpcValue};

// ===========================================================================
// 1. Host Paginated MenuManager (`newmenus.inc` + authentic CS 1.6 ShowMenu)
// ===========================================================================

/// Classic AMX Mod X `newmenus.inc` property constants (`MPROP_*`).
pub mod mprop {
    pub const PERPAGE: i32 = 1;
    pub const BACKNAME: i32 = 2;
    pub const NEXTNAME: i32 = 3;
    pub const EXITNAME: i32 = 4;
    pub const TITLE: i32 = 5;
    pub const EXIT: i32 = 6;
    pub const NOCOLORS: i32 = 7;
    pub const NUMBER_COLOR: i32 = 8;
    pub const SHOWPAGE: i32 = 9;
    pub const MEXIT_ALL: i32 = 1;
    pub const MEXIT_NEVER: i32 = -1;
}

/// The bytes of a menu that the original client keeps (`MAX_MENU_STRING` with its last 0): the rest
/// of a longer one is not on the screen.
pub const MAX_MENU_BYTES: usize = 511;

/// Which runtime owns a managed menu or RPC callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginRuntimeKind {
    Wasm,
    Python,
    Amxx,
    Host,
}

/// Stored menu definition inside [`MenuManager`].
#[derive(Debug, Clone)]
pub struct ManagedMenu {
    pub id: u32,
    pub owner_id: String,
    pub owner_runtime: PluginRuntimeKind,
    pub owner_index: usize,
    pub title: String,
    pub items: Vec<MenuItemSpec>,
    pub callback_id: i32,
    pub callback_name: String,
    pub per_page: u8,
    pub back_label: String,
    pub next_label: String,
    pub exit_label: String,
    pub allow_exit: bool,
    pub no_colors: bool,
    pub show_page: bool,
    pub number_color: String,
    /// Made to be shown once: gone when nobody looks at it any more.
    pub once: bool,
}

/// The lines of one page of a menu.
struct MenuPage {
    /// Where they are among all lines.
    items: std::ops::Range<usize>,
    /// The number of the first line that can be chosen, among those of the menu.
    first: usize,
}

impl ManagedMenu {
    fn key_line(&self, key: usize, label: &str, on: bool) -> String {
        match (self.no_colors, on) {
            (true, _) => format!("{key}. {label}\n"),
            (false, true) => format!("{}{key}.\\w {label}\n", self.number_color),
            (false, false) => format!("\\d{key}. {label}\\w\n"),
        }
    }

    fn line(&self, key: usize, item: &MenuItemSpec) -> String {
        match item {
            item if item.is_blank => "\n".to_string(),
            item if item.is_text => format!("{}\n", item.label),
            item => self.key_line(key, &item.label, item.enabled),
        }
    }

    /// What stands above the lines without the title, and below them.
    fn frame(&self, page: usize, pages: usize) -> (String, String) {
        let (paged, mut head, mut foot) = (self.per_page > 0, String::new(), String::new());
        if paged && self.show_page && pages > 1 {
            head = match self.no_colors {
                true => format!(" ({}/{pages})", page + 1),
                false => format!(" \\r{}/{pages}", page + 1),
            };
        }
        if !self.no_colors {
            head.push_str("\\w");
        }
        head.push_str("\n\n");
        if paged && pages > 1 {
            foot.push('\n');
            foot.push_str(&self.key_line(8, &self.back_label, page > 0));
            foot.push_str(&self.key_line(9, &self.next_label, page + 1 < pages));
        }
        if self.allow_exit {
            if !(paged && pages > 1) {
                foot.push('\n');
            }
            foot.push_str(&self.key_line(0, &self.exit_label, true));
        }
        (head, foot)
    }

    /// The bytes that the lines of a page may have.
    fn room(&self, pages: usize) -> usize {
        let sizes = [0, 1, pages.saturating_sub(1)].map(|page| {
            let (head, foot) = self.frame(page, pages);
            head.len() + foot.len()
        });
        let color = if self.no_colors { 0 } else { 2 };
        let frame = color + self.title.len() + sizes.into_iter().max().unwrap_or(0);
        MAX_MENU_BYTES.saturating_sub(frame)
    }

    /// The lines in pages of `per_page` lines with a number, and fewer where the texts are so long
    /// that the player would not see the end of the page.
    fn pages(&self) -> Vec<MenuPage> {
        let most = match self.per_page {
            // One page, whatever it has.
            0 => return self.split(usize::MAX, usize::MAX),
            most => usize::from(most),
        };
        let pages = self.split(most, self.room(1));
        if pages.len() <= 1 {
            return pages;
        }
        self.split(most, self.room(self.items.len().max(2)))
    }

    fn split(&self, most: usize, room: usize) -> Vec<MenuPage> {
        let mut pages = vec![MenuPage {
            items: 0..self.items.len(),
            first: 0,
        }];
        let (mut on_page, mut size, mut chosen) = (0, 0, 0);
        for (at, item) in self.items.iter().enumerate() {
            let selectable = !item.is_blank && !item.is_text;
            if selectable {
                // With the texts that belong to it.
                let after = self.items[at + 1..].iter();
                let texts = after.take_while(|i| i.is_blank || i.is_text);
                let block = texts.fold(self.line(1, item).len(), |n, i| n + self.line(0, i).len());
                if on_page > 0 && (on_page == most || size + block > room) {
                    if let Some(page) = pages.last_mut() {
                        page.items.end = at;
                    }
                    pages.push(MenuPage {
                        items: at..self.items.len(),
                        first: chosen,
                    });
                    (on_page, size) = (0, 0);
                }
                on_page += 1;
                chosen += 1;
            }
            size += self.line(1, item).len();
        }
        pages
    }
}

/// The start of `text` with at most `most` bytes, without half a letter or half a colour at its end.
fn cut(text: &str, most: usize) -> &str {
    text[..text.floor_char_boundary(most)].trim_end_matches('\\')
}

/// Rendered classic GoldSrc `ShowMenu` packet payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedMenu {
    pub slot: u8,
    pub menu_id: u32,
    pub page: u16,
    pub keys_bitmask: u16,
    pub time_sec: i8,
    pub text: String,
    /// The texts were too long for one screen: the player does not see all of them.
    pub cut: bool,
}

#[derive(Debug, Clone)]
struct ActiveSlotMenu {
    menu_id: u32,
    page: u16,
    time_sec: i8,
    /// When it goes from the screen, by the clock of [`MenuManager::expire`].
    until: Option<f64>,
    /// Mapping from pressed key `1..=9` (index `key - 1`) to absolute selectable item index.
    slot_item_map: [Option<usize>; 9],
    has_back: bool,
    has_next: bool,
    has_exit: bool,
}

/// Result of routing a client `menuselect <1..=10>` through [`MenuManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuSelectOutcome {
    /// Player has no host-managed plugin menu active; let vanilla `CsGame` handle `menuselect`.
    NotOwned,
    /// Player pressed `8. Back` or `9. More`; send the newly rendered page without firing callback.
    PageTurned(RenderedMenu),
    /// Player chose a selectable item (`item_index` is 0-based index into menu's selectable items).
    Selected {
        owner_id: String,
        owner_runtime: PluginRuntimeKind,
        owner_index: usize,
        menu_id: u32,
        callback_id: i32,
        callback_name: String,
        item_index: usize,
        info: String,
    },
    /// Player pressed `0. Exit` (`MENU_EXIT = -3` in AMXX).
    Exited {
        owner_id: String,
        owner_runtime: PluginRuntimeKind,
        owner_index: usize,
        menu_id: u32,
        callback_id: i32,
        callback_name: String,
    },
    /// Key was disabled or invalid on the current page; ignore without leaking to other menus.
    Ignored,
}

/// Host Paginated Menu Manager (`1..7`, `8. Back`, `9. More`, `0. Exit`, `\y`/`\w`/`\r`/`\d`/`\R`).
///
/// Tracks per-slot active `menu_id` so multiple `.wasm`, `.py`, and `.amxx` plugins never steal
/// each other's `menuselect` presses.
#[derive(Debug)]
pub struct MenuManager {
    next_id: u32,
    menus: BTreeMap<u32, ManagedMenu>,
    active: [Option<ActiveSlotMenu>; 32],
    covered: Vec<CoveredMenu>,
}

/// A menu that something else has taken from the screen of a player, or that was closed. Its
/// plugin does not know it yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoveredMenu {
    pub slot: u8,
    pub menu_id: u32,
    pub owner_id: String,
    pub owner_runtime: PluginRuntimeKind,
    pub callback_id: i32,
    /// A plugin has closed it.
    pub closed: bool,
}

impl Default for MenuManager {
    fn default() -> Self {
        Self::new()
    }
}

impl MenuManager {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            menus: BTreeMap::new(),
            active: std::array::from_fn(|_| None),
            covered: Vec::new(),
        }
    }

    pub fn create_menu(
        &mut self,
        owner_id: impl Into<String>,
        owner_runtime: PluginRuntimeKind,
        owner_index: usize,
        spec: MenuCreateSpec,
    ) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let per_page = if spec.per_page == 0 {
            0
        } else {
            spec.per_page.clamp(1, 7)
        };
        let menu = ManagedMenu {
            id,
            owner_id: owner_id.into(),
            owner_runtime,
            owner_index,
            title: spec.title,
            items: spec.items,
            callback_id: spec.callback_id,
            callback_name: spec.callback_name,
            per_page,
            back_label: spec.back_label.unwrap_or_else(|| "Back".to_string()),
            next_label: spec.next_label.unwrap_or_else(|| "More".to_string()),
            exit_label: spec.exit_label.unwrap_or_else(|| "Exit".to_string()),
            allow_exit: spec.allow_exit,
            no_colors: false,
            show_page: true,
            number_color: if spec.number_color.is_empty() {
                "\\r".to_string()
            } else {
                spec.number_color
            },
            once: false,
        };
        self.menus.insert(id, menu);
        id
    }

    /// The menu is made for one showing: [`Self::sweep`] takes it away after it.
    pub fn show_once(&mut self, menu_id: u32) {
        if let Some(menu) = self.menus.get_mut(&menu_id) {
            menu.once = true;
        }
    }

    /// Takes away the menus that were made for one showing, once that is over. `waits` tells which
    /// ones are still to be shown. Not to be called while a plugin is asked what was chosen.
    pub fn sweep(&mut self, waits: impl Fn(u32) -> bool) {
        let (active, covered) = (&self.active, &self.covered);
        self.menus.retain(|id, menu| {
            !menu.once
                || active.iter().flatten().any(|a| a.menu_id == *id)
                || covered.iter().any(|c| c.menu_id == *id)
                || waits(*id)
        });
    }

    /// Whether a menu of this plugin still has this callback.
    pub fn has_callback(&self, owner_id: &str, callback_id: i32) -> bool {
        let mut all = self.menus.values();
        all.any(|m| m.callback_id == callback_id && m.owner_id == owner_id)
    }

    /// The open menu of `slot` goes from the screen of the player at `until`.
    pub fn set_end(&mut self, slot: u8, until: Option<f64>) {
        if let Some(Some(active)) = self.active.get_mut(usize::from(slot)) {
            active.until = until;
        }
    }

    /// Leaves the menus whose time is over at `now`. Those of AMX Mod X plugins stay: they have
    /// their own way to tell it.
    pub fn expire(&mut self, now: f64) {
        for slot in 0..self.active.len() {
            let Some(active) = &self.active[slot] else {
                continue;
            };
            let menu = self.menus.get(&active.menu_id);
            if active.until.is_some_and(|until| now >= until)
                && menu.is_some_and(|m| m.owner_runtime != PluginRuntimeKind::Amxx)
            {
                self.leave(slot as u8, true);
            }
        }
    }

    pub fn menu(&self, menu_id: u32) -> Option<&ManagedMenu> {
        self.menus.get(&menu_id)
    }

    pub fn menu_mut(&mut self, menu_id: u32) -> Option<&mut ManagedMenu> {
        self.menus.get_mut(&menu_id)
    }

    pub fn add_item(&mut self, menu_id: u32, item: MenuItemSpec) -> bool {
        let Some(m) = self.menus.get_mut(&menu_id) else {
            return false;
        };
        m.items.push(item);
        true
    }

    pub fn set_prop_int(&mut self, menu_id: u32, prop: i32, val: i32) -> bool {
        let Some(m) = self.menus.get_mut(&menu_id) else {
            return false;
        };
        match prop {
            mprop::PERPAGE => m.per_page = if val <= 0 { 0 } else { val.clamp(1, 7) as u8 },
            mprop::EXIT => m.allow_exit = val != mprop::MEXIT_NEVER,
            mprop::NOCOLORS => m.no_colors = val != 0,
            mprop::SHOWPAGE => m.show_page = val != 0,
            _ => return false,
        }
        true
    }

    pub fn set_prop_str(&mut self, menu_id: u32, prop: i32, val: impl Into<String>) -> bool {
        let Some(m) = self.menus.get_mut(&menu_id) else {
            return false;
        };
        let val = val.into();
        match prop {
            mprop::BACKNAME => m.back_label = val,
            mprop::NEXTNAME => m.next_label = val,
            mprop::EXITNAME => m.exit_label = val,
            mprop::TITLE => m.title = val,
            mprop::NUMBER_COLOR => m.number_color = val,
            _ => return false,
        }
        true
    }

    /// Returns `(selectable_item_ref)` for 0-based `item_index` (`menu_item_getinfo`).
    pub fn selectable_item(&self, menu_id: u32, item_index: usize) -> Option<&MenuItemSpec> {
        let m = self.menus.get(&menu_id)?;
        m.items
            .iter()
            .filter(|i| !i.is_blank && !i.is_text)
            .nth(item_index)
    }

    pub fn selectable_count(&self, menu_id: u32) -> usize {
        self.menus.get(&menu_id).map_or(0, |m| {
            m.items.iter().filter(|i| !i.is_blank && !i.is_text).count()
        })
    }

    pub fn destroy_menu(&mut self, menu_id: u32) -> bool {
        for slot in &mut self.active {
            if slot.as_ref().is_some_and(|a| a.menu_id == menu_id) {
                *slot = None;
            }
        }
        self.menus.remove(&menu_id).is_some()
    }

    pub fn clear_slot(&mut self, slot: u8) {
        if let Some(entry) = self.active.get_mut(usize::from(slot)) {
            *entry = None;
        }
    }

    /// Something else is on the screen instead of the menu; its plugin is told
    /// ([`Self::take_covered`]).
    pub fn cover(&mut self, slot: u8) {
        self.leave(slot, false);
    }

    /// The same for a menu that a plugin closes.
    pub fn close(&mut self, slot: u8) {
        self.leave(slot, true);
    }

    fn leave(&mut self, slot: u8, closed: bool) {
        let Some((menu_id, _)) = self.player_menu_info(slot) else {
            return;
        };
        self.clear_slot(slot);
        if let Some(menu) = self.menus.get(&menu_id) {
            self.covered.push(CoveredMenu {
                slot,
                menu_id,
                owner_id: menu.owner_id.clone(),
                owner_runtime: menu.owner_runtime,
                callback_id: menu.callback_id,
                closed,
            });
        }
    }

    /// [`cover`](Self::cover) before `menu_id` is shown, unless both menus are of one plugin.
    pub fn cover_with(&mut self, slot: u8, menu_id: u32) {
        let owner = |id: u32| self.menus.get(&id).map(|menu| &menu.owner_id);
        let old = self.player_menu_info(slot).and_then(|(id, _)| owner(id));
        if old.is_some() && owner(menu_id).is_some() && old != owner(menu_id) {
            self.cover(slot);
        }
    }

    pub fn take_covered(&mut self) -> Vec<CoveredMenu> {
        std::mem::take(&mut self.covered)
    }

    /// Closes the open menu of every player; the menus themselves stay.
    pub fn close_all(&mut self) {
        self.active.fill(None);
    }

    pub fn clear_owner(&mut self, owner_id: &str) {
        let owned: Vec<u32> = self
            .menus
            .values()
            .filter(|m| m.owner_id == owner_id)
            .map(|m| m.id)
            .collect();
        for id in owned {
            self.destroy_menu(id);
        }
    }

    /// Returns `(active_menu_id, current_page)` if `slot` currently has a host menu open.
    pub fn player_menu_info(&self, slot: u8) -> Option<(u32, u16)> {
        self.active
            .get(usize::from(slot))
            .and_then(Option::as_ref)
            .map(|a| (a.menu_id, a.page))
    }

    /// Renders `menu_id` at `page` for `slot`, recording ownership so `menuselect` routes safely.
    pub fn display(
        &mut self,
        slot: u8,
        menu_id: u32,
        page: u16,
        time_sec: i8,
    ) -> Option<RenderedMenu> {
        if usize::from(slot) >= self.active.len() {
            return None;
        }
        let menu = self.menus.get(&menu_id)?;
        let pages = menu.pages();
        let total_pages = pages.len();
        let page_idx = usize::from(page).min(total_pages - 1);
        let shown = &pages[page_idx];
        let per_page = match menu.per_page {
            0 => 9,
            most => usize::from(most),
        };
        let (head, foot) = menu.frame(page_idx, total_pages);

        let mut text = String::new();
        if !menu.no_colors {
            text.push_str("\\y");
        }
        // A title that fills the screen leaves room for a line.
        const ONE_LINE: usize = 40;
        let room = MAX_MENU_BYTES.saturating_sub(text.len() + head.len() + foot.len());
        let title = match menu.title.len() + ONE_LINE > room {
            true => cut(&menu.title, room.saturating_sub(ONE_LINE)),
            false => &menu.title,
        };
        let mut is_cut = title.len() < menu.title.len();
        text.push_str(title);
        text.push_str(&head);

        let mut keys_bitmask = 0u16;
        let mut slot_item_map = [None; 9];
        let mut local_key = 0usize; // 0-based (key 1 = 0)
        let most = MAX_MENU_BYTES.saturating_sub(foot.len());
        for item in &menu.items[shown.items.clone()] {
            let selectable = !item.is_blank && !item.is_text;
            if selectable && (local_key >= per_page || local_key >= 9) {
                break;
            }
            let line = menu.line(local_key + 1, item);
            let left = most.saturating_sub(text.len());
            is_cut |= line.len() > left;
            // The number and a bit of its text, or nothing.
            if line.len() > left && (left < 16 || !selectable) {
                break;
            }
            if line.len() > left {
                text.push_str(cut(&line, left - 1));
                text.push('\n');
            } else {
                text.push_str(&line);
            }
            if selectable {
                if item.enabled {
                    keys_bitmask |= 1u16 << local_key;
                    slot_item_map[local_key] = Some(shown.first + local_key);
                }
                local_key += 1;
            }
        }

        let paginated = menu.per_page > 0;
        let has_back = paginated && page_idx > 0;
        let has_next = paginated && (page_idx + 1) < total_pages;
        let has_exit = menu.allow_exit;
        keys_bitmask |= u16::from(has_back) << 7; // key 8
        keys_bitmask |= u16::from(has_next) << 8; // key 9
        keys_bitmask |= u16::from(has_exit) << 9; // key 0 (menuselect 10)
        text.push_str(&foot);

        self.active[usize::from(slot)] = Some(ActiveSlotMenu {
            menu_id,
            page: page_idx as u16,
            time_sec,
            until: None,
            slot_item_map,
            has_back,
            has_next,
            has_exit,
        });

        Some(RenderedMenu {
            slot,
            menu_id,
            page: page_idx as u16,
            keys_bitmask,
            time_sec,
            text,
            cut: is_cut,
        })
    }

    /// Processes `menuselect <choice>` (`1..=10`, where `10` is key `0`).
    pub fn handle_menuselect(&mut self, slot: u8, choice: i32) -> MenuSelectOutcome {
        let Some(active) = self
            .active
            .get(usize::from(slot))
            .and_then(Option::as_ref)
            .cloned()
        else {
            return MenuSelectOutcome::NotOwned;
        };
        let Some(menu) = self.menus.get(&active.menu_id).cloned() else {
            self.clear_slot(slot);
            return MenuSelectOutcome::NotOwned;
        };

        // Key 0 -> menuselect 10 (or 0 in some clients)
        if choice == 10 || choice == 0 {
            if !active.has_exit {
                return MenuSelectOutcome::Ignored;
            }
            self.clear_slot(slot);
            return MenuSelectOutcome::Exited {
                owner_id: menu.owner_id,
                owner_runtime: menu.owner_runtime,
                owner_index: menu.owner_index,
                menu_id: menu.id,
                callback_id: menu.callback_id,
                callback_name: menu.callback_name,
            };
        }

        // Key 8 = Back, Key 9 = More (when paginated)
        if choice == 8 && active.has_back {
            if let Some(rendered) = self.display(
                slot,
                active.menu_id,
                active.page.saturating_sub(1),
                active.time_sec,
            ) {
                return MenuSelectOutcome::PageTurned(rendered);
            }
            return MenuSelectOutcome::Ignored;
        }
        if choice == 9 && active.has_next {
            if let Some(rendered) = self.display(
                slot,
                active.menu_id,
                active.page.saturating_add(1),
                active.time_sec,
            ) {
                return MenuSelectOutcome::PageTurned(rendered);
            }
            return MenuSelectOutcome::Ignored;
        }

        if (1..=9).contains(&choice) {
            let key_idx = (choice - 1) as usize;
            if let Some(item_index) = active.slot_item_map[key_idx] {
                let info = self
                    .selectable_item(menu.id, item_index)
                    .map(|it| it.info.clone())
                    .unwrap_or_default();
                self.clear_slot(slot);
                return MenuSelectOutcome::Selected {
                    owner_id: menu.owner_id,
                    owner_runtime: menu.owner_runtime,
                    owner_index: menu.owner_index,
                    menu_id: menu.id,
                    callback_id: menu.callback_id,
                    callback_name: menu.callback_name,
                    item_index,
                    info,
                };
            }
        }
        MenuSelectOutcome::Ignored
    }
}

// ===========================================================================
// 2. Unified Multilingual LangCatalog (`configs/lang/*.toml` + AMXX `data/lang/*.txt`)
// ===========================================================================

/// Classic AMX Mod X language target constants (`lang.inc`).
pub const LANG_SERVER: i32 = 0;
pub const LANG_PLAYER: i32 = -1;

/// Unified per-player localization catalog shared across Rust/C++/Go/Python/`.amxx` plugins.
///
/// Loads both modern `configs/lang/*.toml` (`[en]`, `[ru]`, ...) and classic AMX Mod X
/// `data/lang/*.txt` (UTF-8 / UTF-8-BOM), resolves each player's language from `userinfo`
/// (`lang` / `cl_language`) or live `/lang <code>` persisted by SteamID/IP, and falls back to
/// `amx_language` (default `"en"`).
#[derive(Debug, Clone)]
pub struct LangCatalog {
    /// `lang_code` (lowercase ISO2, e.g. `"en"`, `"ru"`) -> (`KEY` -> template).
    tables: BTreeMap<String, BTreeMap<String, String>>,
    /// Server default language (`amx_language`, default `"en"`).
    server_lang: String,
    /// Active resolved language per player slot `0..32`.
    slot_langs: [Option<String>; 32],
    /// Stable player identity key per slot (SteamID or IP without port) for `/lang` persistence.
    slot_identities: [Option<String>; 32],
    /// Persisted `/lang` user overrides keyed by SteamID or IP.
    persisted_overrides: BTreeMap<String, String>,
    /// Loaded dictionary filenames (for AMXX `register_dictionary` idempotency).
    loaded_dictionaries: Vec<String>,
}

impl Default for LangCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl LangCatalog {
    pub fn new() -> Self {
        Self {
            tables: BTreeMap::new(),
            server_lang: "en".to_string(),
            slot_langs: std::array::from_fn(|_| None),
            slot_identities: std::array::from_fn(|_| None),
            persisted_overrides: BTreeMap::new(),
            loaded_dictionaries: Vec::new(),
        }
    }

    pub fn server_lang(&self) -> &str {
        &self.server_lang
    }

    pub fn available_languages(&self) -> Vec<&str> {
        self.tables.keys().map(String::as_str).collect()
    }

    pub fn set_server_lang(&mut self, code: &str) {
        if let Some(norm) = normalize_lang_code(code) {
            self.server_lang = norm;
        }
    }

    pub fn loaded_dictionaries(&self) -> &[String] {
        &self.loaded_dictionaries
    }

    pub fn mark_dictionary_loaded(&mut self, name: &str) {
        let lower = name.to_ascii_lowercase();
        if !self.loaded_dictionaries.iter().any(|d| d == &lower) {
            self.loaded_dictionaries.push(lower);
        }
    }

    pub fn insert(&mut self, lang: &str, key: impl Into<String>, value: impl Into<String>) {
        let code = normalize_lang_code(lang).unwrap_or_else(|| lang.trim().to_ascii_lowercase());
        if code.is_empty() {
            return;
        }
        self.tables
            .entry(code)
            .or_default()
            .insert(key.into(), value.into());
    }

    /// Parses modern `configs/lang/<bundle>.toml` (`[en]`, `[ru]`, ...).
    pub fn load_toml_str(&mut self, src: &str) -> usize {
        let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
        let mut current_lang = "en".to_string();
        let mut count = 0usize;
        for raw_line in src.lines() {
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let sec = line[1..line.len() - 1].trim().trim_matches('"');
                if let Some(norm) = normalize_lang_code(sec) {
                    current_lang = norm;
                }
                continue;
            }
            let Some((k_raw, v_raw)) = line.split_once('=') else {
                continue;
            };
            let key = k_raw.trim().trim_matches('"');
            if key.is_empty() {
                continue;
            }
            let val = parse_toml_string_val(v_raw.trim());
            self.insert(&current_lang, key, val);
            count += 1;
        }
        count
    }

    /// Parses classic AMX Mod X `data/lang/*.txt` (UTF-8 or UTF-8-BOM, `[en]` / `[ru]`, `KEY = value`).
    ///
    /// References AMX Mod X `CLangMngr::MergeDefinitionFile` (`amxmodx/CLang.cpp`, read 2026-11-26).
    pub fn load_amxx_txt_str(&mut self, src: &str) -> usize {
        let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
        let mut current_lang = "en".to_string();
        let mut count = 0usize;
        for raw_line in src.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with("//") {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let sec = line[1..line.len() - 1].trim();
                if let Some(norm) = normalize_lang_code(sec) {
                    current_lang = norm;
                }
                continue;
            }
            let Some((k_raw, v_raw)) = line.split_once('=') else {
                continue;
            };
            let key = k_raw.trim();
            if key.is_empty() {
                continue;
            }
            let val = unescape_amxx_lang_value(v_raw.trim());
            self.insert(&current_lang, key, val);
            count += 1;
        }
        count
    }

    /// Updates a player's language from `userinfo` (`lang` / `cl_language`), preserving any
    /// explicit `/lang` override saved for `identity` (SteamID or IP).
    pub fn update_player_from_userinfo(
        &mut self,
        slot: u8,
        identity: Option<&str>,
        userinfo_lang: Option<&str>,
        cl_language: Option<&str>,
    ) -> String {
        let idx = usize::from(slot);
        if idx >= self.slot_langs.len() {
            return self.server_lang.clone();
        }
        if let Some(id) = identity.filter(|s| !s.is_empty()) {
            self.slot_identities[idx] = Some(id.to_string());
            if let Some(saved) = self.persisted_overrides.get(id).cloned() {
                self.slot_langs[idx] = Some(saved.clone());
                return saved;
            }
        }
        let resolved = userinfo_lang
            .and_then(normalize_lang_code)
            .or_else(|| cl_language.and_then(normalize_lang_code));
        if let Some(code) = resolved {
            self.slot_langs[idx] = Some(code.clone());
            code
        } else {
            self.slot_langs[idx]
                .clone()
                .unwrap_or_else(|| self.server_lang.clone())
        }
    }

    /// Handles live `/lang <code|name>`, persisting the preference by SteamID/IP when known.
    pub fn set_player_lang(
        &mut self,
        slot: u8,
        identity: Option<&str>,
        raw_code: &str,
    ) -> Option<String> {
        let code = normalize_lang_code(raw_code)?;
        let idx = usize::from(slot);
        if idx < self.slot_langs.len() {
            self.slot_langs[idx] = Some(code.clone());
            let id_owned = identity
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| self.slot_identities[idx].clone());
            if let Some(id) = id_owned {
                self.slot_identities[idx] = Some(id.clone());
                self.persisted_overrides.insert(id, code.clone());
            }
        }
        Some(code)
    }

    pub fn clear_slot(&mut self, slot: u8) {
        let idx = usize::from(slot);
        if idx < self.slot_langs.len() {
            self.slot_langs[idx] = None;
            self.slot_identities[idx] = None;
        }
    }

    pub fn player_lang(&self, slot: Option<u8>) -> &str {
        slot.and_then(|s| self.slot_langs.get(usize::from(s)))
            .and_then(Option::as_deref)
            .unwrap_or(&self.server_lang)
    }

    pub fn persisted_overrides(&self) -> &BTreeMap<String, String> {
        &self.persisted_overrides
    }

    pub fn load_persisted_overrides(
        &mut self,
        entries: impl IntoIterator<Item = (String, String)>,
    ) {
        for (id, lang) in entries {
            if let Some(code) = normalize_lang_code(&lang) {
                self.persisted_overrides.insert(id, code);
            }
        }
    }

    /// Raw template lookup for `lang` with fallback to `server_lang` -> `"en"`.
    pub fn lookup_key(&self, lang: &str, key: &str) -> Option<&str> {
        let norm = normalize_lang_code(lang);
        if let Some(ref code) = norm
            && let Some(val) = self.tables.get(code).and_then(|m| m.get(key))
        {
            return Some(val.as_str());
        }
        if let Some(val) = self.tables.get(&self.server_lang).and_then(|m| m.get(key)) {
            return Some(val.as_str());
        }
        self.tables
            .get("en")
            .and_then(|m| m.get(key))
            .map(String::as_str)
    }

    /// Translates `key` for `slot` (`None` = server default `amx_language`) with named and/or
    /// positional arguments (`{name}`, `{0}`, `%s`, `%d`, `%i`, `%f`).
    pub fn tr(&self, slot: Option<u8>, key: &str, args: &[(&str, &str)]) -> String {
        let lang = self.player_lang(slot);
        let template = self.lookup_key(lang, key).unwrap_or(key);
        format_lang_template(template, args)
    }

    /// Resolves an AMX Mod X `%L` placeholder (`target_id`: `LANG_SERVER = 0`, `LANG_PLAYER = -1`,
    /// or 1-based player index `1..=32`) using `fallback_slot` when `target_id == LANG_PLAYER`.
    pub fn format_amxx_lang_key(
        &self,
        target_id: i32,
        fallback_slot: Option<u8>,
        key: &str,
        positional_args: &[String],
    ) -> String {
        let slot = if target_id == LANG_SERVER {
            None
        } else if target_id == LANG_PLAYER {
            fallback_slot
        } else if (1..=32).contains(&target_id) {
            Some((target_id - 1) as u8)
        } else {
            None
        };
        let pairs: Vec<(String, &str)> = positional_args
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.as_str()))
            .collect();
        let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        self.tr(slot, key, &borrowed)
    }
}

/// Normalizes a language name or ISO-639 code (e.g. `"russian"` -> `"ru"`, `"english"` -> `"en"`).
pub fn normalize_lang_code(raw: &str) -> Option<String> {
    let clean = raw.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return None;
    }
    let mapped = match clean.as_str() {
        "en" | "eng" | "english" | "en_us" | "en-us" | "en_gb" | "en-gb" => "en",
        "ru" | "rus" | "russian" | "ru_ru" | "ru-ru" => "ru",
        "de" | "deu" | "ger" | "german" | "de_de" => "de",
        "es" | "spa" | "spanish" | "es_es" => "es",
        "fr" | "fra" | "fre" | "french" | "fr_fr" => "fr",
        "pl" | "pol" | "polish" | "pl_pl" => "pl",
        "uk" | "ukr" | "ukrainian" | "uk_ua" => "uk",
        "pt" | "por" | "portuguese" | "pt_br" | "brazilian" => "pt",
        "tr" | "tur" | "turkish" | "tr_tr" => "tr",
        "it" | "ita" | "italian" => "it",
        "nl" | "nld" | "dut" | "dutch" => "nl",
        "sv" | "swe" | "swedish" => "sv",
        "ro" | "ron" | "rum" | "romanian" => "ro",
        "bg" | "bul" | "bulgarian" => "bg",
        "cs" | "ces" | "cze" | "czech" => "cs",
        "zh" | "zho" | "chi" | "chinese" | "schinese" | "tchinese" => "zh",
        "ko" | "kor" | "korean" => "ko",
        "ja" | "jpn" | "japanese" => "ja",
        other if other.len() == 2 && other.bytes().all(|b| b.is_ascii_alphabetic()) => {
            return Some(other.to_string());
        }
        _ => return None,
    };
    Some(mapped.to_string())
}

fn format_lang_template(template: &str, args: &[(&str, &str)]) -> String {
    if args.is_empty() {
        return template.to_string();
    }
    let mut out = template.to_string();
    // 1. Named `{name}` and positional `{0}` placeholders
    for (idx, &(k, v)) in args.iter().enumerate() {
        if !k.is_empty() {
            let needle = format!("{{{k}}}");
            if out.contains(&needle) {
                out = out.replace(&needle, v);
            }
        }
        let pos_needle = format!("{{{idx}}}");
        if out.contains(&pos_needle) {
            out = out.replace(&pos_needle, v);
        }
    }
    // 2. Classic printf `%s` / `%d` / `%i` / `%u` / `%f` / `%.Nf` placeholders in order
    if out.contains('%') {
        let mut rendered = String::with_capacity(out.len());
        let bytes = out.as_bytes();
        let mut i = 0usize;
        let mut arg_idx = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 1 < bytes.len() {
                if bytes[i + 1] == b'%' {
                    rendered.push('%');
                    i += 2;
                    continue;
                }
                let mut j = i + 1;
                while j < bytes.len()
                    && (bytes[j].is_ascii_digit() || matches!(bytes[j], b'.' | b'-' | b'+'))
                {
                    j += 1;
                }
                if j < bytes.len()
                    && matches!(bytes[j], b's' | b'd' | b'i' | b'u' | b'f' | b'c')
                    && let Some(&(_, val)) = args.get(arg_idx)
                {
                    rendered.push_str(val);
                    arg_idx += 1;
                    i = j + 1;
                    continue;
                }
            }
            let ch = out[i..].chars().next().unwrap_or('\0');
            rendered.push(ch);
            i += ch.len_utf8();
        }
        out = rendered;
    }
    out
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_toml_string_val(raw: &str) -> String {
    let trimmed = raw.trim();
    let inner = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        &trimmed[1..trimmed.len() - 1]
    } else if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].to_string();
    } else {
        trimmed
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('x') => {
                    let h1 = chars.next();
                    let h2 = chars.next();
                    if let (Some(a), Some(b)) = (h1, h2) {
                        let hex = format!("{a}{b}");
                        if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                            out.push(byte as char);
                        }
                    }
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn unescape_amxx_lang_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '^' {
            match chars.peek().copied() {
                Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('t') => {
                    chars.next();
                    out.push('\t');
                }
                Some('1') => {
                    chars.next();
                    out.push('\x01');
                }
                Some('3') => {
                    chars.next();
                    out.push('\x03');
                }
                Some('4') => {
                    chars.next();
                    out.push('\x04');
                }
                _ => out.push(ch),
            }
        } else if ch == '\\' && chars.peek() == Some(&'n') {
            chars.next();
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

// ===========================================================================
// 3. Shared Admin RBAC (`configs/admins.toml` + AMXX `users.ini`)
// ===========================================================================

/// How an [`AdminEntry`] matches a connecting player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminAuthKind {
    SteamId,
    IpOrCidr,
    Name,
    ClanTag,
}

/// One parsed admin account entry from `configs/admins.toml` or `users.ini`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminEntry {
    pub auth: String,
    pub password: String,
    pub access_flags: AdminFlags,
    pub auth_kind: AdminAuthKind,
    /// `e` flag in `users.ini`: do not check password.
    pub skip_password: bool,
    /// `k` flag in `users.ini`: case-sensitive name/tag match.
    pub case_sensitive: bool,
    /// `a` flag in `users.ini`: disconnect player on invalid password.
    pub kick_on_bad_password: bool,
}

impl AdminEntry {
    /// A line of `users.ini`: who, the password, the access letters and the account letters.
    pub fn of(auth: &str, password: &str, access: &str, account: &str) -> Self {
        let has = |letter| account.contains(letter);
        let auth_kind = if has('c') || auth.starts_with("STEAM_") || auth.starts_with("VALVE_") {
            AdminAuthKind::SteamId
        } else if has('d') || is_ip_or_cidr(auth) {
            AdminAuthKind::IpOrCidr
        } else if has('b') {
            AdminAuthKind::ClanTag
        } else {
            AdminAuthKind::Name
        };
        Self {
            auth: auth.to_string(),
            password: password.to_string(),
            access_flags: AdminFlags::parse_str(access),
            auth_kind,
            skip_password: has('e') || password.is_empty(),
            case_sensitive: has('k'),
            kick_on_bad_password: has('a'),
        }
    }
}

/// Shared Admin RBAC registry matching AMX Mod X `users.ini` + `configs/admins.toml`.
#[derive(Debug, Clone)]
pub struct AdminRegistry {
    entries: Vec<AdminEntry>,
    /// Those of `entries` that came from the files.
    from_files: Vec<AdminEntry>,
    default_flags: AdminFlags,
    slot_flags: [AdminFlags; 32],
}

impl Default for AdminRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AdminRegistry {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            from_files: Vec::new(),
            default_flags: AdminFlags::USER,
            slot_flags: [AdminFlags::USER; 32],
        }
    }

    pub fn entries(&self) -> &[AdminEntry] {
        &self.entries
    }

    pub fn add_entry(&mut self, entry: AdminEntry) {
        self.entries.push(entry);
    }

    /// Adds `entry`; whoever is listed with the same name, id or address gets this one instead.
    pub fn set_entry(&mut self, entry: AdminEntry) {
        let other = |e: &AdminEntry| e.auth_kind != entry.auth_kind || e.auth != entry.auth;
        self.entries.retain(other);
        self.from_files.retain(other);
        self.entries.push(entry);
    }

    pub fn clear_entries(&mut self) {
        self.entries.clear();
        self.from_files.clear();
    }

    /// Reads the files again with `load`: who is not in them any more goes, and those whom plugins
    /// have added stay, in the place of an entry of the files for the same player. Gives what
    /// `load` gives.
    pub fn reload_files(&mut self, load: impl FnOnce(&mut Self) -> usize) -> usize {
        let mut added = std::mem::take(&mut self.entries);
        for old in std::mem::take(&mut self.from_files) {
            if let Some(at) = added.iter().position(|e| *e == old) {
                added.remove(at);
            }
        }
        let loaded = load(self);
        self.from_files = self.entries.clone();
        for entry in added {
            self.set_entry(entry);
        }
        loaded
    }

    pub fn set_default_flags(&mut self, flags: AdminFlags) {
        self.default_flags = flags;
    }

    /// Parses classic AMX Mod X `users.ini` (`"<auth>" "<password>" "<access>" "<account>"`).
    ///
    /// References AMX Mod X `plugins/admin.sma` (`loadSettings`, read 2026-11-26).
    pub fn load_users_ini_str(&mut self, src: &str) -> usize {
        let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
        let mut loaded = 0usize;
        for raw_line in src.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with("//") {
                continue;
            }
            let tokens = split_quoted_tokens(line);
            if tokens.len() < 3 {
                continue;
            }
            let account = tokens.get(3).map(String::as_str).unwrap_or("");
            let entry = AdminEntry::of(&tokens[0], &tokens[1], &tokens[2], account);
            self.entries.push(entry);
            loaded += 1;
        }
        loaded
    }

    /// Parses modern `configs/admins.toml` (`[[admin]]` sections with `auth`, `flags`, `password`, `type`).
    pub fn load_admins_toml_str(&mut self, src: &str) -> usize {
        let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
        let mut loaded = 0usize;
        let mut cur_auth: Option<String> = None;
        let mut cur_pw = String::new();
        let mut cur_flags = String::new();
        let mut cur_type = String::new();
        let mut cur_case_sensitive = false;
        let mut cur_kick_bad_pw = false;

        let flush = |entries: &mut Vec<AdminEntry>,
                     loaded: &mut usize,
                     auth: &mut Option<String>,
                     pw: &mut String,
                     flags: &mut String,
                     ty: &mut String,
                     cs: &mut bool,
                     kick: &mut bool| {
            if let Some(a) = auth.take()
                && !a.is_empty()
            {
                let kind = match ty.trim().to_ascii_lowercase().as_str() {
                    "steamid" | "steam" | "authid" => AdminAuthKind::SteamId,
                    "ip" | "cidr" => AdminAuthKind::IpOrCidr,
                    "clantag" | "tag" => AdminAuthKind::ClanTag,
                    "name" => AdminAuthKind::Name,
                    _ => {
                        if a.starts_with("STEAM_") || a.starts_with("VALVE_") {
                            AdminAuthKind::SteamId
                        } else if is_ip_or_cidr(&a) {
                            AdminAuthKind::IpOrCidr
                        } else {
                            AdminAuthKind::Name
                        }
                    }
                };
                let password = std::mem::take(pw);
                let skip_password = password.is_empty();
                entries.push(AdminEntry {
                    auth: a,
                    password,
                    access_flags: AdminFlags::parse_str(flags),
                    auth_kind: kind,
                    skip_password,
                    case_sensitive: *cs,
                    kick_on_bad_password: *kick,
                });
                *loaded += 1;
            }
            pw.clear();
            flags.clear();
            ty.clear();
            *cs = false;
            *kick = false;
        };

        for raw_line in src.lines() {
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[admin]]" || line == "[[admins]]" {
                flush(
                    &mut self.entries,
                    &mut loaded,
                    &mut cur_auth,
                    &mut cur_pw,
                    &mut cur_flags,
                    &mut cur_type,
                    &mut cur_case_sensitive,
                    &mut cur_kick_bad_pw,
                );
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                continue;
            }
            let Some((k_raw, v_raw)) = line.split_once('=') else {
                continue;
            };
            let k = k_raw.trim();
            let v = v_raw.trim();
            match k {
                "auth" | "steamid" | "ip" | "name" => {
                    if k != "auth" && cur_type.is_empty() {
                        cur_type = k.to_string();
                    }
                    cur_auth = Some(parse_toml_string_val(v));
                }
                "password" | "pw" => cur_pw = parse_toml_string_val(v),
                "flags" | "access" => cur_flags = parse_toml_string_val(v),
                "type" | "auth_type" => cur_type = parse_toml_string_val(v),
                "case_sensitive" => cur_case_sensitive = v.eq_ignore_ascii_case("true"),
                "kick_on_bad_password" => cur_kick_bad_pw = v.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        flush(
            &mut self.entries,
            &mut loaded,
            &mut cur_auth,
            &mut cur_pw,
            &mut cur_flags,
            &mut cur_type,
            &mut cur_case_sensitive,
            &mut cur_kick_bad_pw,
        );
        loaded
    }

    /// Evaluates matching entries for `(steamid, ip, name, _pw)` and returns the resolved flags
    /// (`Ok(flags)` or `Err(reason)` if a matching entry requires kicking on bad `_pw`).
    pub fn authenticate(
        &self,
        steamid: &str,
        ip: &str,
        name: &str,
        pw: &str,
    ) -> Result<AdminFlags, String> {
        let ip_no_port = ip.split(':').next().unwrap_or(ip);
        let mut combined = 0u32;
        let mut matched_any = false;
        for entry in &self.entries {
            let id_match = match entry.auth_kind {
                AdminAuthKind::SteamId => {
                    !steamid.is_empty() && entry.auth.eq_ignore_ascii_case(steamid)
                }
                AdminAuthKind::IpOrCidr => ip_matches_pattern(ip_no_port, &entry.auth),
                AdminAuthKind::Name => {
                    if entry.case_sensitive {
                        name == entry.auth
                    } else {
                        name.eq_ignore_ascii_case(&entry.auth)
                    }
                }
                AdminAuthKind::ClanTag => {
                    if entry.case_sensitive {
                        name.contains(&entry.auth)
                    } else {
                        name.to_ascii_lowercase()
                            .contains(&entry.auth.to_ascii_lowercase())
                    }
                }
            };
            if !id_match {
                continue;
            }
            if !entry.skip_password && pw != entry.password {
                if entry.kick_on_bad_password {
                    return Err("Invalid admin password (_pw)".to_string());
                }
                continue;
            }
            matched_any = true;
            combined |= entry.access_flags.bits();
        }
        if matched_any {
            Ok(AdminFlags::from_bits(combined))
        } else {
            Ok(self.default_flags)
        }
    }

    pub fn resolve_flags(&self, steamid: &str, ip: &str, name: &str, pw: &str) -> AdminFlags {
        self.authenticate(steamid, ip, name, pw)
            .unwrap_or(self.default_flags)
    }

    pub fn update_slot(
        &mut self,
        slot: u8,
        steamid: &str,
        ip: &str,
        name: &str,
        pw: &str,
    ) -> Result<AdminFlags, String> {
        let flags = self.authenticate(steamid, ip, name, pw)?;
        if let Some(cell) = self.slot_flags.get_mut(usize::from(slot)) {
            *cell = flags;
        }
        Ok(flags)
    }

    pub fn set_slot_flags(&mut self, slot: u8, flags: AdminFlags) {
        if let Some(cell) = self.slot_flags.get_mut(usize::from(slot)) {
            *cell = flags;
        }
    }

    pub fn clear_slot(&mut self, slot: u8) {
        if let Some(cell) = self.slot_flags.get_mut(usize::from(slot)) {
            *cell = self.default_flags;
        }
    }

    pub fn player_flags(&self, slot: u8) -> AdminFlags {
        self.slot_flags
            .get(usize::from(slot))
            .copied()
            .unwrap_or(self.default_flags)
    }

    pub fn player_has_flag(&self, slot: u8, flag: char) -> bool {
        self.player_flags(slot).has_char(flag)
    }
}

pub fn split_quoted_tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut tok = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                tok.push(c);
            }
            out.push(tok);
        } else {
            let mut tok = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                tok.push(c);
                chars.next();
            }
            out.push(tok);
        }
    }
    out
}

fn is_ip_or_cidr(s: &str) -> bool {
    if let Some((ip_part, prefix_part)) = s.split_once('/') {
        ip_part.parse::<Ipv4Addr>().is_ok() && prefix_part.parse::<u8>().is_ok_and(|p| p <= 32)
    } else {
        s.parse::<Ipv4Addr>().is_ok()
    }
}

fn ip_matches_pattern(ip_str: &str, pattern: &str) -> bool {
    let Ok(ip) = ip_str.parse::<Ipv4Addr>() else {
        return false;
    };
    if let Some((net_str, prefix_str)) = pattern.split_once('/') {
        let (Ok(net), Ok(prefix)) = (net_str.parse::<Ipv4Addr>(), prefix_str.parse::<u8>()) else {
            return false;
        };
        if prefix > 32 {
            return false;
        }
        let mask = if prefix == 0 {
            0u32
        } else {
            !0u32 << (32 - prefix)
        };
        (u32::from(ip) & mask) == (u32::from(net) & mask)
    } else if let Ok(exact) = pattern.parse::<Ipv4Addr>() {
        ip == exact
    } else {
        false
    }
}

// ===========================================================================
// 4. NVaultStore (`nvault.inc`) + O(log N) Order-Statistic AVL LeaderboardStore
// ===========================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NVaultEntry {
    pub value: String,
    /// The plugin that wrote the value, empty for those that have no share of their own.
    pub owner: String,
    /// Unix-like epoch seconds (`0` = permanent via `nvault_pset`, never pruned).
    pub timestamp: i64,
}

/// Most that the vaults take as they are saved. It stays below what the loader reads, else the
/// next start would find no vaults at all.
pub const MAX_VAULTS_BYTES: usize = 15 * 1024 * 1024;
/// Most of it that the values of one plugin take.
pub const MAX_PLUGIN_VAULT_BYTES: usize = 4 * 1024 * 1024;
/// Most that the leaderboards take as they are saved, for the same reason.
pub const MAX_LEADERBOARD_BYTES: usize = 15 * 1024 * 1024;

/// What an entry takes as it is saved, or a little more.
fn entry_bytes(key: &str, entry: &NVaultEntry) -> usize {
    let owner = if entry.owner.is_empty() {
        0
    } else {
        svc_json::quoted_len(&entry.owner)
    };
    svc_json::quoted_len(key) + svc_json::quoted_len(&entry.value) + owner + 40
}

/// What the name of a vault with entries takes.
fn vault_bytes(name: &str) -> usize {
    svc_json::quoted_len(name) + 4
}

/// Pure-Rust AMX Mod X `nvault` key-value vault store.
///
/// References AMX Mod X `modules/nvault/amxxapi.cpp` (read 2026-11-26).
#[derive(Debug, Default)]
pub struct NVaultStore {
    next_handle: i32,
    by_name: BTreeMap<String, i32>,
    vaults: BTreeMap<i32, (String, BTreeMap<String, NVaultEntry>)>,
    /// Persisted/closed vaults retained by canonical lowercase name so `nvault_close` +
    /// subsequent `nvault_open` (or server restart hydration via [`load_json`](Self::load_json))
    /// never discards stored entries.
    closed_vaults: BTreeMap<String, BTreeMap<String, NVaultEntry>>,
    revision: u64,
    /// What [`to_json`](Self::to_json) would take, or a little more.
    bytes: usize,
    /// The part of it that each plugin wrote.
    owners: BTreeMap<String, usize>,
    /// A write was refused since the host last asked.
    refused: bool,
}

impl NVaultStore {
    pub fn new() -> Self {
        Self {
            next_handle: 1,
            by_name: BTreeMap::new(),
            vaults: BTreeMap::new(),
            closed_vaults: BTreeMap::new(),
            revision: 0,
            bytes: 0,
            owners: BTreeMap::new(),
            refused: false,
        }
    }

    /// Whether a write was refused for want of room since the last call.
    pub fn take_refused(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    /// Monotonic mutation counter incremented on every write/remove/prune so hosts can flush
    /// only when dirty.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn open(&mut self, name: &str) -> i32 {
        let key = name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return -1;
        }
        if let Some(&handle) = self.by_name.get(&key) {
            return handle;
        }
        let handle = self.next_handle.max(1);
        self.next_handle = handle.wrapping_add(1).max(1);
        let existing = self.closed_vaults.remove(&key).unwrap_or_default();
        self.by_name.insert(key.clone(), handle);
        self.vaults.insert(handle, (key, existing));
        handle
    }

    pub fn get(&self, handle: i32, key: &str) -> Option<&str> {
        self.vaults
            .get(&handle)
            .and_then(|(_, map)| map.get(key))
            .map(|e| e.value.as_str())
    }

    pub fn lookup(&self, handle: i32, key: &str) -> Option<(&str, i64)> {
        self.vaults
            .get(&handle)
            .and_then(|(_, map)| map.get(key))
            .map(|e| (e.value.as_str(), e.timestamp))
    }

    pub fn set(
        &mut self,
        handle: i32,
        key: impl Into<String>,
        value: impl Into<String>,
        now_ts: i64,
    ) -> bool {
        self.put("", handle, key.into(), value.into(), now_ts.max(1))
    }

    pub fn pset(&mut self, handle: i32, key: impl Into<String>, value: impl Into<String>) -> bool {
        self.put("", handle, key.into(), value.into(), 0)
    }

    /// Writes for the plugin `owner`. False when there is no such vault or no room: what is not
    /// larger than what it replaces is always taken.
    pub fn put(
        &mut self,
        owner: &str,
        handle: i32,
        key: String,
        value: String,
        timestamp: i64,
    ) -> bool {
        let Some((name, map)) = self.vaults.get_mut(&handle) else {
            return false;
        };
        let old = map.get(&key);
        let old_bytes = old.map_or(0, |e| entry_bytes(&key, e));
        // The same value with a new time stays with who wrote it.
        let owner = old
            .filter(|e| e.value == value)
            .map_or(owner, |e| e.owner.as_str())
            .to_string();
        let entry = NVaultEntry {
            value,
            owner,
            timestamp,
        };
        let new_bytes = entry_bytes(&key, &entry);
        let name_bytes = if map.is_empty() { vault_bytes(name) } else { 0 };
        let total = self.bytes - old_bytes + new_bytes + name_bytes;
        // Who has no share of its own has nothing counted, so nothing is taken off.
        let mine = self.owners.get(&entry.owner).copied().unwrap_or(0);
        let replaced = old
            .filter(|e| !e.owner.is_empty() && e.owner == entry.owner)
            .map_or(0, |_| old_bytes);
        let after = mine - replaced + new_bytes;
        let full = total > self.bytes && total > MAX_VAULTS_BYTES;
        let share = !entry.owner.is_empty() && after > mine && after > MAX_PLUGIN_VAULT_BYTES;
        if full || share {
            self.refused = true;
            return false;
        }
        if let Some(old) = old
            && let Some(used) = self.owners.get_mut(&old.owner)
        {
            *used -= old_bytes;
        }
        if !entry.owner.is_empty() {
            *self.owners.entry(entry.owner.clone()).or_default() += new_bytes;
        }
        self.bytes = total;
        map.insert(key, entry);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Counts again what all entries take, after many of them have come or gone.
    fn recount(&mut self) {
        self.bytes = 0;
        self.owners.clear();
        let open = self.vaults.values().map(|(name, map)| (name, map));
        for (name, map) in open.chain(&self.closed_vaults) {
            if !map.is_empty() {
                self.bytes += vault_bytes(name);
            }
            for (key, entry) in map {
                let bytes = entry_bytes(key, entry);
                self.bytes += bytes;
                if !entry.owner.is_empty() {
                    *self.owners.entry(entry.owner.clone()).or_default() += bytes;
                }
            }
        }
    }

    pub fn remove(&mut self, handle: i32, key: &str) -> bool {
        let Some((name, map)) = self.vaults.get_mut(&handle) else {
            return false;
        };
        let Some(old) = map.remove(key) else {
            return false;
        };
        let bytes = entry_bytes(key, &old);
        self.bytes -= bytes;
        if map.is_empty() {
            self.bytes -= vault_bytes(name);
        }
        if let Some(used) = self.owners.get_mut(&old.owner) {
            *used -= bytes;
        }
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Removes non-permanent entries (`timestamp > 0`) with `start <= timestamp <= end` (if `end == 0`,
    /// removes entries with `timestamp >= start`; if `start == 0`, removes entries with `timestamp <= end`).
    pub fn prune(&mut self, handle: i32, start: i64, end: i64) -> usize {
        let Some((_, map)) = self.vaults.get_mut(&handle) else {
            return 0;
        };
        let before = map.len();
        map.retain(|_, e| {
            if e.timestamp == 0 {
                return true; // Permanent entry
            }
            let after_start = start <= 0 || e.timestamp >= start;
            let before_end = end <= 0 || e.timestamp <= end;
            !(after_start && before_end)
        });
        let removed = before - map.len();
        if removed > 0 {
            self.revision = self.revision.wrapping_add(1);
            self.recount();
        }
        removed
    }

    pub fn close(&mut self, handle: i32) -> bool {
        if let Some((name, map)) = self.vaults.remove(&handle) {
            self.by_name.remove(&name);
            if !map.is_empty() {
                self.closed_vaults.insert(name, map);
            }
            true
        } else {
            false
        }
    }

    pub fn vault_entries(&self, handle: i32) -> Option<&BTreeMap<String, NVaultEntry>> {
        self.vaults.get(&handle).map(|(_, map)| map)
    }

    /// Serializes all open and closed vaults deterministically as UTF-8 JSON for host storage.
    pub fn to_json(&self) -> String {
        let mut all: BTreeMap<&str, &BTreeMap<String, NVaultEntry>> = BTreeMap::new();
        for (name, map) in &self.closed_vaults {
            if !map.is_empty() {
                all.insert(name.as_str(), map);
            }
        }
        for (name, map) in self.vaults.values() {
            if !map.is_empty() {
                all.insert(name.as_str(), map);
            }
        }
        let mut out = String::from("{\"version\":1,\"vaults\":{");
        for (vi, (vname, entries)) in all.iter().enumerate() {
            if vi > 0 {
                out.push(',');
            }
            svc_json::push_quoted(&mut out, vname);
            out.push_str(":{");
            for (ei, (k, entry)) in entries.iter().enumerate() {
                if ei > 0 {
                    out.push(',');
                }
                svc_json::push_quoted(&mut out, k);
                out.push_str(":{\"v\":");
                svc_json::push_quoted(&mut out, &entry.value);
                out.push_str(",\"t\":");
                out.push_str(&entry.timestamp.to_string());
                if !entry.owner.is_empty() {
                    out.push_str(",\"o\":");
                    svc_json::push_quoted(&mut out, &entry.owner);
                }
                out.push('}');
            }
            out.push('}');
        }
        out.push_str("}}");
        out
    }

    /// Hydrates vaults from JSON emitted by [`to_json`](Self::to_json) without disturbing
    /// revision tracking (returns number of entries loaded).
    pub fn load_json(&mut self, raw: &str) -> Result<usize, String> {
        let root = svc_json::parse(raw)?;
        let obj = root
            .as_object()
            .ok_or_else(|| "nvault JSON root must be an object".to_string())?;
        let Some(vaults_val) = obj.get("vaults") else {
            return Ok(0);
        };
        let vaults_obj = vaults_val
            .as_object()
            .ok_or_else(|| "nvault JSON `vaults` must be an object".to_string())?;
        let mut loaded = 0usize;
        for (vault_name, entries_val) in vaults_obj {
            let key_name = vault_name.trim().to_ascii_lowercase();
            if key_name.is_empty() {
                continue;
            }
            let entries_obj = entries_val
                .as_object()
                .ok_or_else(|| format!("nvault `{vault_name}` entries must be an object"))?;
            let mut parsed_entries = BTreeMap::new();
            for (entry_key, entry_val) in entries_obj {
                let eobj = entry_val.as_object().ok_or_else(|| {
                    format!("nvault `{vault_name}`.`{entry_key}` must be an object")
                })?;
                let value = eobj
                    .get("v")
                    .or_else(|| eobj.get("value"))
                    .and_then(svc_json::JVal::as_str)
                    .ok_or_else(|| {
                        format!("nvault `{vault_name}`.`{entry_key}` missing string value")
                    })?
                    .to_string();
                let timestamp = eobj
                    .get("t")
                    .or_else(|| eobj.get("timestamp"))
                    .and_then(svc_json::JVal::as_i64)
                    .unwrap_or(0);
                let owner = eobj.get("o").and_then(svc_json::JVal::as_str);
                let entry = NVaultEntry {
                    value,
                    owner: owner.unwrap_or("").to_string(),
                    timestamp,
                };
                parsed_entries.insert(entry_key.clone(), entry);
                loaded += 1;
            }
            if let Some(&handle) = self.by_name.get(&key_name) {
                if let Some((_, map)) = self.vaults.get_mut(&handle) {
                    map.extend(parsed_entries);
                }
            } else {
                self.closed_vaults
                    .entry(key_name)
                    .or_default()
                    .extend(parsed_entries);
            }
        }
        self.recount();
        Ok(loaded)
    }

    /// Parses a fresh [`NVaultStore`] from JSON emitted by [`to_json`](Self::to_json).
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let mut store = Self::new();
        store.load_json(raw)?;
        Ok(store)
    }
}

/// Ordered leaderboard key: highest `score` first, then lexicographical `key` ascending.
#[derive(Debug, Clone)]
struct RankKey {
    score: f64,
    key: String,
}

impl PartialEq for RankKey {
    fn eq(&self, other: &Self) -> bool {
        self.score.to_bits() == other.score.to_bits() && self.key == other.key
    }
}
impl Eq for RankKey {}

impl Ord for RankKey {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.key.cmp(&other.key))
    }
}

impl PartialOrd for RankKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Pure-Rust size-augmented AVL order-statistic tree guaranteeing $O(\log N)$ insert, remove,
/// `order_of_key` (`/rank`), and `select_kth` (`/top15`) across 50,000+ players.
#[derive(Debug, Clone)]
struct AvlNode {
    key: RankKey,
    payload: String,
    height: u32,
    size: usize,
    left: Option<Box<AvlNode>>,
    right: Option<Box<AvlNode>>,
}

impl AvlNode {
    fn new(key: RankKey, payload: String) -> Box<Self> {
        Box::new(Self {
            key,
            payload,
            height: 1,
            size: 1,
            left: None,
            right: None,
        })
    }

    fn h(n: &Option<Box<Self>>) -> u32 {
        n.as_ref().map_or(0, |x| x.height)
    }

    fn sz(n: &Option<Box<Self>>) -> usize {
        n.as_ref().map_or(0, |x| x.size)
    }

    fn update(&mut self) {
        self.height = 1 + Self::h(&self.left).max(Self::h(&self.right));
        self.size = 1 + Self::sz(&self.left) + Self::sz(&self.right);
    }

    fn balance_factor(&self) -> i32 {
        Self::h(&self.left) as i32 - Self::h(&self.right) as i32
    }

    fn rotate_right(mut y: Box<Self>) -> Box<Self> {
        let mut x = y.left.take().expect("left child exists");
        y.left = x.right.take();
        y.update();
        x.right = Some(y);
        x.update();
        x
    }

    fn rotate_left(mut x: Box<Self>) -> Box<Self> {
        let mut y = x.right.take().expect("right child exists");
        x.right = y.left.take();
        x.update();
        y.left = Some(x);
        y.update();
        y
    }

    fn rebalance(mut node: Box<Self>) -> Box<Self> {
        node.update();
        let bf = node.balance_factor();
        if bf > 1 {
            if node.left.as_ref().is_some_and(|l| l.balance_factor() < 0) {
                let left = node.left.take().unwrap();
                node.left = Some(Self::rotate_left(left));
            }
            return Self::rotate_right(node);
        }
        if bf < -1 {
            if node.right.as_ref().is_some_and(|r| r.balance_factor() > 0) {
                let right = node.right.take().unwrap();
                node.right = Some(Self::rotate_right(right));
            }
            return Self::rotate_left(node);
        }
        node
    }

    fn insert(root: Option<Box<Self>>, key: RankKey, payload: String) -> Box<Self> {
        let Some(mut node) = root else {
            return Self::new(key, payload);
        };
        match key.cmp(&node.key) {
            Ordering::Less => node.left = Some(Self::insert(node.left.take(), key, payload)),
            Ordering::Greater => node.right = Some(Self::insert(node.right.take(), key, payload)),
            Ordering::Equal => {
                node.payload = payload;
                return node;
            }
        }
        Self::rebalance(node)
    }

    fn take_min(mut node: Box<Self>) -> (Option<Box<Self>>, RankKey, String) {
        if let Some(left) = node.left.take() {
            let (new_left, min_k, min_p) = Self::take_min(left);
            node.left = new_left;
            (Some(Self::rebalance(node)), min_k, min_p)
        } else {
            (node.right.take(), node.key, node.payload)
        }
    }

    fn remove(root: Option<Box<Self>>, key: &RankKey) -> Option<Box<Self>> {
        let mut node = root?;
        match key.cmp(&node.key) {
            Ordering::Less => node.left = Self::remove(node.left.take(), key),
            Ordering::Greater => node.right = Self::remove(node.right.take(), key),
            Ordering::Equal => {
                return match (node.left.take(), node.right.take()) {
                    (None, right) => right,
                    (left, None) => left,
                    (Some(left), Some(right)) => {
                        let (new_right, min_k, min_p) = Self::take_min(right);
                        node.key = min_k;
                        node.payload = min_p;
                        node.left = Some(left);
                        node.right = new_right;
                        Some(Self::rebalance(node))
                    }
                };
            }
        }
        Some(Self::rebalance(node))
    }

    /// Returns 0-based rank (number of strictly smaller `RankKey`s, i.e. higher scores) in $O(\log N)$.
    fn order_of_key(mut cur: Option<&Self>, key: &RankKey) -> Option<usize> {
        let mut rank = 0usize;
        while let Some(node) = cur {
            match key.cmp(&node.key) {
                Ordering::Less => cur = node.left.as_deref(),
                Ordering::Greater => {
                    rank += Self::sz(&node.left) + 1;
                    cur = node.right.as_deref();
                }
                Ordering::Equal => return Some(rank + Self::sz(&node.left)),
            }
        }
        None
    }

    /// Selects the 0-based `k`-th ranked element in $O(\log N)$.
    fn select_kth(mut cur: Option<&Self>, mut k: usize) -> Option<(&RankKey, &str)> {
        while let Some(node) = cur {
            let left_sz = Self::sz(&node.left);
            if k < left_sz {
                cur = node.left.as_deref();
            } else if k == left_sz {
                return Some((&node.key, node.payload.as_str()));
            } else {
                k -= left_sz + 1;
                cur = node.right.as_deref();
            }
        }
        None
    }

    /// Collects `[start..end)` 0-based ranks in-order in $O(\log N + (\text{end}-\text{start}))$.
    fn collect_range(
        node: Option<&Self>,
        base_rank: usize,
        start: usize,
        end: usize,
        out: &mut Vec<LeaderboardEntry>,
    ) {
        let Some(n) = node else {
            return;
        };
        if start >= end || base_rank >= end || base_rank + n.size <= start {
            return;
        }
        let left_sz = Self::sz(&n.left);
        let my_rank = base_rank + left_sz;
        if start < my_rank {
            Self::collect_range(n.left.as_deref(), base_rank, start, end, out);
        }
        if my_rank >= start && my_rank < end {
            out.push(LeaderboardEntry {
                rank: my_rank + 1,
                key: n.key.key.clone(),
                score: n.key.score,
                payload_json: n.payload.clone(),
            });
        }
        if my_rank + 1 < end {
            Self::collect_range(n.right.as_deref(), my_rank + 1, start, end, out);
        }
    }
}

#[derive(Debug, Default)]
struct LeaderboardTable {
    root: Option<Box<AvlNode>>,
    by_key: HashMap<String, (f64, String)>,
}

impl LeaderboardTable {
    fn upsert(&mut self, key: String, score: f64, payload_json: String) {
        let score = if score.is_finite() { score } else { 0.0 };
        if let Some((old_score, _)) = self.by_key.get(&key) {
            let old_rk = RankKey {
                score: *old_score,
                key: key.clone(),
            };
            self.root = AvlNode::remove(self.root.take(), &old_rk);
        }
        self.by_key
            .insert(key.clone(), (score, payload_json.clone()));
        self.root = Some(AvlNode::insert(
            self.root.take(),
            RankKey { score, key },
            payload_json,
        ));
    }

    fn remove(&mut self, key: &str) -> bool {
        let Some((old_score, _)) = self.by_key.remove(key) else {
            return false;
        };
        let rk = RankKey {
            score: old_score,
            key: key.to_string(),
        };
        self.root = AvlNode::remove(self.root.take(), &rk);
        true
    }

    fn len(&self) -> usize {
        self.by_key.len()
    }

    fn rank(&self, key: &str) -> Option<LeaderboardEntry> {
        let (score, payload) = self.by_key.get(key)?;
        let rk = RankKey {
            score: *score,
            key: key.to_string(),
        };
        let zero_based = AvlNode::order_of_key(self.root.as_deref(), &rk)?;
        Some(LeaderboardEntry {
            rank: zero_based + 1,
            key: key.to_string(),
            score: *score,
            payload_json: payload.clone(),
        })
    }

    fn get_by_rank(&self, rank_1based: usize) -> Option<LeaderboardEntry> {
        let idx = rank_1based.checked_sub(1)?;
        let (rk, payload) = AvlNode::select_kth(self.root.as_deref(), idx)?;
        Some(LeaderboardEntry {
            rank: rank_1based,
            key: rk.key.clone(),
            score: rk.score,
            payload_json: payload.to_string(),
        })
    }

    fn top(&self, offset: usize, limit: usize) -> Vec<LeaderboardEntry> {
        let mut out = Vec::with_capacity(limit.min(self.len()));
        let end = offset.saturating_add(limit).min(self.len());
        AvlNode::collect_range(self.root.as_deref(), 0, offset, end, &mut out);
        out
    }
}

/// Multi-table $O(\log N)$ sorted leaderboard store supporting `/rank`, `/top15`, and `csx.inc`.
#[derive(Debug, Default)]
pub struct LeaderboardStore {
    tables: BTreeMap<String, LeaderboardTable>,
    revision: u64,
    /// What [`to_json`](Self::to_json) would take, or a little more.
    bytes: usize,
    /// A write was refused since the host last asked.
    refused: bool,
}

/// What a row takes as it is saved, or a little more.
fn row_bytes(key: &str, score: f64, payload: &str) -> usize {
    let score = if score.is_finite() { score } else { 0.0 };
    svc_json::quoted_len(key) + score.to_string().len() + svc_json::quoted_len(payload) + 20
}

impl LeaderboardStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic mutation counter incremented on every upsert/remove so hosts can flush only
    /// when dirty.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn upsert(
        &mut self,
        table: &str,
        key: impl Into<String>,
        score: f64,
        payload_json: impl Into<String>,
    ) -> bool {
        let (key, payload) = (key.into(), payload_json.into());
        let rows = self.tables.get(table).filter(|t| t.len() > 0);
        let old = rows.and_then(|t| t.by_key.get(&key));
        let old_bytes = old.map_or(0, |(score, payload)| row_bytes(&key, *score, payload));
        let name_bytes = if rows.is_none() {
            svc_json::quoted_len(table) + 4
        } else {
            0
        };
        let total = self.bytes - old_bytes + row_bytes(&key, score, &payload) + name_bytes;
        if total > self.bytes && total > MAX_LEADERBOARD_BYTES {
            self.refused = true;
            return false;
        }
        self.bytes = total;
        let rows = self.tables.entry(table.to_string()).or_default();
        rows.upsert(key, score, payload);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Whether a write was refused for want of room since the last call.
    pub fn take_refused(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    pub fn remove(&mut self, table: &str, key: &str) -> bool {
        let Some(rows) = self.tables.get_mut(table) else {
            return false;
        };
        let Some((score, payload)) = rows.by_key.get(key) else {
            return false;
        };
        let mut bytes = row_bytes(key, *score, payload);
        if rows.len() == 1 {
            bytes += svc_json::quoted_len(table) + 4;
        }
        rows.remove(key);
        self.bytes -= bytes;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn count(&self, table: &str) -> usize {
        self.tables.get(table).map_or(0, LeaderboardTable::len)
    }

    /// Returns `(LeaderboardEntry, total_in_table)` in $O(\log N)$.
    pub fn rank(&self, table: &str, key: &str) -> Option<(LeaderboardEntry, usize)> {
        let t = self.tables.get(table)?;
        let entry = t.rank(key)?;
        Some((entry, t.len()))
    }

    /// Returns `limit` entries starting at 0-based `offset` in $O(\log N + \text{limit})$.
    pub fn top(&self, table: &str, offset: usize, limit: usize) -> Vec<LeaderboardEntry> {
        self.tables
            .get(table)
            .map_or_else(Vec::new, |t| t.top(offset, limit))
    }

    /// Selects one entry by 1-based rank in $O(\log N)$.
    pub fn get_by_rank(&self, table: &str, rank_1based: usize) -> Option<LeaderboardEntry> {
        self.tables.get(table)?.get_by_rank(rank_1based)
    }

    /// Serializes all leaderboard tables deterministically as UTF-8 JSON for host storage.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"version\":1,\"tables\":{");
        let mut first_table = true;
        for (table_name, table) in &self.tables {
            if table.len() == 0 {
                continue;
            }
            if !first_table {
                out.push(',');
            }
            first_table = false;
            svc_json::push_quoted(&mut out, table_name);
            out.push_str(":[");
            let entries = table.top(0, table.len());
            for (i, entry) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str("{\"k\":");
                svc_json::push_quoted(&mut out, &entry.key);
                out.push_str(",\"s\":");
                let score = if entry.score.is_finite() {
                    entry.score
                } else {
                    0.0
                };
                out.push_str(&score.to_string());
                out.push_str(",\"p\":");
                svc_json::push_quoted(&mut out, &entry.payload_json);
                out.push('}');
            }
            out.push(']');
        }
        out.push_str("}}");
        out
    }

    /// Hydrates leaderboard tables from JSON emitted by [`to_json`](Self::to_json) without
    /// bumping [`revision`](Self::revision) (returns total entries loaded).
    pub fn load_json(&mut self, raw: &str) -> Result<usize, String> {
        let root = svc_json::parse(raw)?;
        let obj = root
            .as_object()
            .ok_or_else(|| "leaderboard JSON root must be an object".to_string())?;
        let Some(tables_val) = obj.get("tables") else {
            return Ok(0);
        };
        let tables_obj = tables_val
            .as_object()
            .ok_or_else(|| "leaderboard JSON `tables` must be an object".to_string())?;
        let mut loaded = 0usize;
        for (table_name, rows_val) in tables_obj {
            let rows = rows_val
                .as_array()
                .ok_or_else(|| format!("leaderboard table `{table_name}` must be an array"))?;
            let tbl = self.tables.entry(table_name.clone()).or_default();
            for row_val in rows {
                let robj = row_val.as_object().ok_or_else(|| {
                    format!("leaderboard row in `{table_name}` must be an object")
                })?;
                let key = robj
                    .get("k")
                    .or_else(|| robj.get("key"))
                    .and_then(svc_json::JVal::as_str)
                    .ok_or_else(|| format!("leaderboard row in `{table_name}` missing key"))?
                    .to_string();
                let score = robj
                    .get("s")
                    .or_else(|| robj.get("score"))
                    .and_then(svc_json::JVal::as_f64)
                    .unwrap_or(0.0);
                let payload = robj
                    .get("p")
                    .or_else(|| robj.get("payload"))
                    .and_then(svc_json::JVal::as_str)
                    .unwrap_or("")
                    .to_string();
                tbl.upsert(key, score, payload);
                loaded += 1;
            }
        }
        self.bytes = self
            .tables
            .iter()
            .filter(|(_, t)| t.len() > 0)
            .map(|(name, t)| {
                let rows = t.by_key.iter();
                let rows = rows.map(|(key, (score, payload))| row_bytes(key, *score, payload));
                svc_json::quoted_len(name) + 4 + rows.sum::<usize>()
            })
            .sum();
        Ok(loaded)
    }

    /// Parses a fresh [`LeaderboardStore`] from JSON emitted by [`to_json`](Self::to_json).
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let mut store = Self::new();
        store.load_json(raw)?;
        Ok(store)
    }
}

/// Minimal zero-dependency RFC 8259 JSON encoder/decoder for `NVaultStore` and `LeaderboardStore`
/// persistence (`#![forbid(unsafe_code)]`, `wasm32`-clean).
mod svc_json {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;

    const MAX_DEPTH: usize = 16;
    const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;

    pub(super) enum JVal {
        Null,
        Bool,
        Num(String),
        Str(String),
        Arr(Vec<JVal>),
        Obj(BTreeMap<String, JVal>),
    }

    impl JVal {
        pub(super) fn as_str(&self) -> Option<&str> {
            match self {
                Self::Str(s) => Some(s.as_str()),
                _ => None,
            }
        }

        pub(super) fn as_i64(&self) -> Option<i64> {
            match self {
                Self::Num(n) => n.parse::<i64>().ok().or_else(|| {
                    n.parse::<f64>()
                        .ok()
                        .filter(|f| f.is_finite())
                        .map(|f| f as i64)
                }),
                _ => None,
            }
        }

        pub(super) fn as_f64(&self) -> Option<f64> {
            match self {
                Self::Num(n) => n.parse::<f64>().ok().filter(|f| f.is_finite()),
                _ => None,
            }
        }

        pub(super) fn as_array(&self) -> Option<&[JVal]> {
            match self {
                Self::Arr(a) => Some(a.as_slice()),
                _ => None,
            }
        }

        pub(super) fn as_object(&self) -> Option<&BTreeMap<String, JVal>> {
            match self {
                Self::Obj(o) => Some(o),
                _ => None,
            }
        }
    }

    /// How long [`push_quoted`] makes a text.
    pub(super) fn quoted_len(s: &str) -> usize {
        let len = |c| match c {
            '"' | '\\' | '\x08' | '\x0c' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf8(),
        };
        2 + s.chars().map(len).sum::<usize>()
    }

    pub(super) fn push_quoted(out: &mut String, s: &str) {
        out.push('"');
        for ch in s.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\x08' => out.push_str("\\b"),
                '\x0c' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }

    struct Parser<'a> {
        src: &'a [u8],
        pos: usize,
        depth: usize,
    }

    pub(super) fn parse(raw: &str) -> Result<JVal, String> {
        if raw.len() > MAX_JSON_BYTES {
            return Err(format!("JSON exceeds {MAX_JSON_BYTES} bytes"));
        }
        let mut p = Parser {
            src: raw.as_bytes(),
            pos: 0,
            depth: 0,
        };
        let val = p.parse_val()?;
        p.skip_ws();
        if p.pos != p.src.len() {
            return Err(format!("trailing JSON bytes at offset {}", p.pos));
        }
        Ok(val)
    }

    impl<'a> Parser<'a> {
        fn skip_ws(&mut self) {
            while let Some(&b) = self.src.get(self.pos) {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        fn parse_val(&mut self) -> Result<JVal, String> {
            self.skip_ws();
            let Some(&b) = self.src.get(self.pos) else {
                return Err("unexpected end of JSON".to_string());
            };
            match b {
                b'"' => self.parse_str().map(JVal::Str),
                b'{' => self.parse_obj(),
                b'[' => self.parse_arr(),
                b't' => self.expect_lit(b"true", JVal::Bool),
                b'f' => self.expect_lit(b"false", JVal::Bool),
                b'n' => self.expect_lit(b"null", JVal::Null),
                b'-' | b'0'..=b'9' => self.parse_num(),
                _ => Err(format!("unexpected JSON byte 0x{b:02x} at {}", self.pos)),
            }
        }

        fn expect_lit(&mut self, lit: &[u8], val: JVal) -> Result<JVal, String> {
            if self.src.get(self.pos..self.pos + lit.len()) == Some(lit) {
                self.pos += lit.len();
                Ok(val)
            } else {
                Err(format!("invalid JSON literal at {}", self.pos))
            }
        }

        fn parse_num(&mut self) -> Result<JVal, String> {
            let start = self.pos;
            if self.src.get(self.pos) == Some(&b'-') {
                self.pos += 1;
            }
            let mut has_digit = false;
            while let Some(&b) = self.src.get(self.pos) {
                if b.is_ascii_digit() {
                    has_digit = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if !has_digit {
                return Err(format!("invalid JSON number at {start}"));
            }
            if self.src.get(self.pos) == Some(&b'.') {
                self.pos += 1;
                let mut frac_digit = false;
                while let Some(&b) = self.src.get(self.pos) {
                    if b.is_ascii_digit() {
                        frac_digit = true;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if !frac_digit {
                    return Err(format!("invalid JSON fractional number at {start}"));
                }
            }
            if matches!(self.src.get(self.pos), Some(b'e' | b'E')) {
                self.pos += 1;
                if matches!(self.src.get(self.pos), Some(b'+' | b'-')) {
                    self.pos += 1;
                }
                let mut exp_digit = false;
                while let Some(&b) = self.src.get(self.pos) {
                    if b.is_ascii_digit() {
                        exp_digit = true;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if !exp_digit {
                    return Err(format!("invalid JSON exponent at {start}"));
                }
            }
            let text = std::str::from_utf8(&self.src[start..self.pos])
                .map_err(|_| "non-UTF8 JSON number".to_string())?;
            Ok(JVal::Num(text.to_string()))
        }

        fn parse_hex4(&mut self) -> Result<u16, String> {
            let slice = self
                .src
                .get(self.pos..self.pos + 4)
                .ok_or_else(|| "truncated \\uXXXX escape".to_string())?;
            let s = std::str::from_utf8(slice).map_err(|_| "invalid \\uXXXX escape".to_string())?;
            let v = u16::from_str_radix(s, 16).map_err(|_| format!("invalid hex escape \\u{s}"))?;
            self.pos += 4;
            Ok(v)
        }

        fn parse_str(&mut self) -> Result<String, String> {
            if self.src.get(self.pos) != Some(&b'"') {
                return Err(format!("expected '\"' at {}", self.pos));
            }
            self.pos += 1;
            let mut out = String::new();
            let mut chunk_start = self.pos;
            while let Some(&b) = self.src.get(self.pos) {
                match b {
                    b'"' => {
                        let tail = std::str::from_utf8(&self.src[chunk_start..self.pos])
                            .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                        out.push_str(tail);
                        self.pos += 1;
                        return Ok(out);
                    }
                    b'\\' => {
                        let chunk = std::str::from_utf8(&self.src[chunk_start..self.pos])
                            .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                        out.push_str(chunk);
                        self.pos += 1;
                        let Some(&esc) = self.src.get(self.pos) else {
                            return Err("unterminated escape sequence".to_string());
                        };
                        self.pos += 1;
                        match esc {
                            b'"' => out.push('"'),
                            b'\\' => out.push('\\'),
                            b'/' => out.push('/'),
                            b'b' => out.push('\x08'),
                            b'f' => out.push('\x0c'),
                            b'n' => out.push('\n'),
                            b'r' => out.push('\r'),
                            b't' => out.push('\t'),
                            b'u' => {
                                let code = self.parse_hex4()?;
                                if (0xD800..=0xDBFF).contains(&code) {
                                    if self.src.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                        return Err("unpaired high surrogate in JSON".to_string());
                                    }
                                    self.pos += 2;
                                    let low = self.parse_hex4()?;
                                    if !(0xDC00..=0xDFFF).contains(&low) {
                                        return Err("invalid low surrogate in JSON".to_string());
                                    }
                                    let combined = 0x10000
                                        + (((u32::from(code) - 0xD800) << 10)
                                            | (u32::from(low) - 0xDC00));
                                    let ch = char::from_u32(combined)
                                        .ok_or_else(|| "invalid Unicode scalar".to_string())?;
                                    out.push(ch);
                                } else if (0xDC00..=0xDFFF).contains(&code) {
                                    return Err("unpaired low surrogate in JSON".to_string());
                                } else {
                                    let ch = char::from_u32(u32::from(code))
                                        .ok_or_else(|| "invalid Unicode escape".to_string())?;
                                    out.push(ch);
                                }
                            }
                            _ => return Err(format!("invalid escape \\{}", esc as char)),
                        }
                        chunk_start = self.pos;
                    }
                    0x00..=0x1F => {
                        return Err(format!("unescaped control byte 0x{b:02x} in JSON string"));
                    }
                    _ => {
                        self.pos += 1;
                    }
                }
            }
            Err("unterminated JSON string".to_string())
        }

        fn parse_arr(&mut self) -> Result<JVal, String> {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err("JSON nesting depth exceeded".to_string());
            }
            self.pos += 1; // '['
            let mut items = Vec::new();
            self.skip_ws();
            if self.src.get(self.pos) == Some(&b']') {
                self.pos += 1;
                self.depth -= 1;
                return Ok(JVal::Arr(items));
            }
            loop {
                items.push(self.parse_val()?);
                self.skip_ws();
                match self.src.get(self.pos) {
                    Some(b',') => {
                        self.pos += 1;
                    }
                    Some(b']') => {
                        self.pos += 1;
                        self.depth -= 1;
                        return Ok(JVal::Arr(items));
                    }
                    _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
                }
            }
        }

        fn parse_obj(&mut self) -> Result<JVal, String> {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err("JSON nesting depth exceeded".to_string());
            }
            self.pos += 1; // '{'
            let mut map = BTreeMap::new();
            self.skip_ws();
            if self.src.get(self.pos) == Some(&b'}') {
                self.pos += 1;
                self.depth -= 1;
                return Ok(JVal::Obj(map));
            }
            loop {
                self.skip_ws();
                let key = self.parse_str()?;
                self.skip_ws();
                if self.src.get(self.pos) != Some(&b':') {
                    return Err(format!("expected ':' at {}", self.pos));
                }
                self.pos += 1;
                let val = self.parse_val()?;
                map.insert(key, val);
                self.skip_ws();
                match self.src.get(self.pos) {
                    Some(b',') => {
                        self.pos += 1;
                    }
                    Some(b'}') => {
                        self.pos += 1;
                        self.depth -= 1;
                        return Ok(JVal::Obj(map));
                    }
                    _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
                }
            }
        }
    }
}

// ===========================================================================
// 5. Polyglot Inter-Plugin RPC & Event / MultiForward Bus
// ===========================================================================

/// Registered cross-plugin callable function (`export_fn` / AMXX `register_native`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcExportEntry {
    pub fn_name: String,
    pub owner_id: String,
    pub runtime: PluginRuntimeKind,
    pub owner_index: usize,
    pub callback_id: i32,
    pub callback_name: String,
}

/// Subscribed listener for a named event or `CreateMultiForward`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcEventSubscriber {
    pub owner_id: String,
    pub runtime: PluginRuntimeKind,
    pub owner_index: usize,
    pub callback_id: i32,
    pub callback_name: String,
}

/// Handle returned by `CreateMultiForward` (`amxmodx.inc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiForwardDesc {
    pub handle: i32,
    pub name: String,
    pub exec_type: i32,
    pub param_types: Vec<i32>,
}

/// Host-side Rust RPC callback type for in-process plugins/tests.
pub type HostRpcCallback = Arc<dyn Fn(&[RpcValue]) -> RpcValue + Send + Sync>;

/// Polyglot Inter-Plugin Bus bridging `.wasm`, `.py`, `.amxx`, and host callbacks.
#[derive(Default)]
pub struct RpcBus {
    exports: BTreeMap<String, RpcExportEntry>,
    host_fns: BTreeMap<String, HostRpcCallback>,
    event_subs: BTreeMap<String, Vec<RpcEventSubscriber>>,
    forwards: BTreeMap<i32, MultiForwardDesc>,
    next_forward_handle: i32,
    /// Active synchronous native call argument frame (for AMXX `get_param` / `get_string` / `set_string`).
    call_frames: Vec<Vec<RpcValue>>,
    /// Recorded emitted events log (useful for diagnostics & tests).
    emitted_events: Vec<(String, String, Vec<RpcValue>)>,
}

impl std::fmt::Debug for RpcBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcBus")
            .field("exports", &self.exports)
            .field("host_fns_count", &self.host_fns.len())
            .field("event_subs", &self.event_subs)
            .field("forwards", &self.forwards)
            .finish()
    }
}

impl RpcBus {
    pub fn new() -> Self {
        Self {
            next_forward_handle: 1,
            ..Self::default()
        }
    }

    pub fn export_fn(&mut self, entry: RpcExportEntry) {
        self.exports.insert(entry.fn_name.clone(), entry);
    }

    pub fn register_host_fn(
        &mut self,
        fn_name: impl Into<String>,
        cb: impl Fn(&[RpcValue]) -> RpcValue + Send + Sync + 'static,
    ) {
        let name = fn_name.into();
        self.exports.insert(
            name.clone(),
            RpcExportEntry {
                fn_name: name.clone(),
                owner_id: "host".to_string(),
                runtime: PluginRuntimeKind::Host,
                owner_index: 0,
                callback_id: 0,
                callback_name: name.clone(),
            },
        );
        self.host_fns.insert(name, Arc::new(cb));
    }

    pub fn resolve_fn(&self, fn_name: &str) -> Option<&RpcExportEntry> {
        self.exports.get(fn_name)
    }

    pub fn call_host_fn(&self, fn_name: &str, args: &[RpcValue]) -> Option<RpcValue> {
        self.host_fns.get(fn_name).map(|cb| cb(args))
    }

    pub fn subscribe_event(&mut self, event_name: impl Into<String>, sub: RpcEventSubscriber) {
        let list = self.event_subs.entry(event_name.into()).or_default();
        if !list.iter().any(|s| {
            s.owner_id == sub.owner_id
                && s.callback_id == sub.callback_id
                && s.callback_name == sub.callback_name
        }) {
            list.push(sub);
        }
    }

    pub fn subscribers(&self, event_name: &str) -> Vec<RpcEventSubscriber> {
        self.event_subs.get(event_name).cloned().unwrap_or_default()
    }

    pub fn record_event(&mut self, event_name: String, payload_json: String, args: Vec<RpcValue>) {
        if self.emitted_events.len() >= 256 {
            self.emitted_events.remove(0);
        }
        self.emitted_events.push((event_name, payload_json, args));
    }

    pub fn emitted_events(&self) -> &[(String, String, Vec<RpcValue>)] {
        &self.emitted_events
    }

    pub fn create_multi_forward(
        &mut self,
        name: impl Into<String>,
        exec_type: i32,
        param_types: Vec<i32>,
    ) -> i32 {
        let handle = self.next_forward_handle.max(1);
        self.next_forward_handle = handle.wrapping_add(1).max(1);
        self.forwards.insert(
            handle,
            MultiForwardDesc {
                handle,
                name: name.into(),
                exec_type,
                param_types,
            },
        );
        handle
    }

    pub fn multi_forward(&self, handle: i32) -> Option<&MultiForwardDesc> {
        self.forwards.get(&handle)
    }

    pub fn destroy_forward(&mut self, handle: i32) -> bool {
        self.forwards.remove(&handle).is_some()
    }

    pub fn push_call_frame(&mut self, args: Vec<RpcValue>) {
        self.call_frames.push(args);
    }

    pub fn pop_call_frame(&mut self) -> Option<Vec<RpcValue>> {
        self.call_frames.pop()
    }

    pub fn current_call_frame(&self) -> Option<&[RpcValue]> {
        self.call_frames.last().map(Vec::as_slice)
    }

    pub fn current_call_frame_mut(&mut self) -> Option<&mut Vec<RpcValue>> {
        self.call_frames.last_mut()
    }

    pub fn unregister_owner(&mut self, owner_id: &str) {
        self.exports.retain(|_, e| e.owner_id != owner_id);
        for subs in self.event_subs.values_mut() {
            subs.retain(|s| s.owner_id != owner_id);
        }
    }
}

// ===========================================================================
// 6. SharedPlatformServices Handle (shared between ServerModHost & AmxxRuntime)
// ===========================================================================

/// Unified interior state shared across all loaded plugin runtimes (`.wasm`, `.py`, `.amxx`).
#[derive(Debug, Default)]
pub struct PlatformServicesInner {
    pub menus: MenuManager,
    pub lang: LangCatalog,
    pub admins: AdminRegistry,
    pub nvault: NVaultStore,
    pub leaderboards: LeaderboardStore,
    pub rpc: RpcBus,
}

/// Thread-safe cloneable handle to shared modding platform services.
#[derive(Debug, Clone, Default)]
pub struct SharedPlatformServices {
    inner: Arc<Mutex<PlatformServicesInner>>,
}

impl SharedPlatformServices {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(PlatformServicesInner::default())),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, PlatformServicesInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_manager_paginates_and_isolates_per_slot_ownership() {
        let mut mgr = MenuManager::new();
        let items: Vec<MenuItemSpec> = (1..=10)
            .map(|i| MenuItemSpec::selectable(format!("Weapon {i}"), format!("wpn_{i}"), i != 2))
            .collect();
        let menu_a = mgr.create_menu(
            "vip_mod",
            PluginRuntimeKind::Wasm,
            0,
            MenuCreateSpec {
                title: "VIP Arsenal".to_string(),
                items,
                callback_id: 77,
                ..Default::default()
            },
        );
        let menu_b = mgr.create_menu(
            "admin.amxx",
            PluginRuntimeKind::Amxx,
            1,
            MenuCreateSpec {
                title: "Admin Menu".to_string(),
                items: vec![MenuItemSpec::selectable("Kick Player", "kick", true)],
                callback_id: 0,
                callback_name: "admin_cb".to_string(),
                ..Default::default()
            },
        );

        let p0 = mgr.display(0, menu_a, 0, -1).unwrap();
        let p1 = mgr.display(1, menu_b, 0, -1).unwrap();
        assert!(p0.text.contains("\\yVIP Arsenal \\r1/2\\w"));
        assert!(p0.text.contains("\\d2. Weapon 2\\w"));
        assert_eq!(
            p0.keys_bitmask & (1 << 1),
            0,
            "disabled item 2 must not accept key 2"
        );
        assert_ne!(
            p0.keys_bitmask & (1 << 8),
            0,
            "key 9 More enabled on page 1"
        );
        assert_eq!(
            p0.keys_bitmask & (1 << 7),
            0,
            "key 8 Back disabled on page 1"
        );
        assert!(p1.text.contains("\\yAdmin Menu\\w"));

        // Slot 0 turns to page 2 via key 9
        let turn = mgr.handle_menuselect(0, 9);
        let MenuSelectOutcome::PageTurned(page2) = turn else {
            panic!("expected PageTurned, got {turn:?}");
        };
        assert_eq!(page2.page, 1);
        assert!(page2.text.contains("1.\\w Weapon 8"));
        assert_ne!(
            page2.keys_bitmask & (1 << 7),
            0,
            "key 8 Back enabled on page 2"
        );

        // Slot 1 selects item 1 on its OWN menu_b — never collides with slot 0's menu_a
        let sel_b = mgr.handle_menuselect(1, 1);
        assert!(matches!(
            sel_b,
            MenuSelectOutcome::Selected { ref owner_id, menu_id, item_index: 0, ref info, .. }
            if owner_id == "admin.amxx" && menu_id == menu_b && info == "kick"
        ));

        // Slot 0 selects key 2 on page 2 -> Weapon 9 (index 8)
        let sel_a = mgr.handle_menuselect(0, 2);
        assert!(matches!(
            sel_a,
            MenuSelectOutcome::Selected { ref owner_id, menu_id, item_index: 8, ref info, .. }
            if owner_id == "vip_mod" && menu_id == menu_a && info == "wpn_9"
        ));
    }

    fn menu_of(title: &str, items: Vec<MenuItemSpec>, per_page: u8) -> (MenuManager, u32) {
        let mut mgr = MenuManager::new();
        let spec = MenuCreateSpec {
            title: title.to_string(),
            items,
            per_page,
            ..Default::default()
        };
        let menu = mgr.create_menu("m", PluginRuntimeKind::Python, 0, spec);
        (mgr, menu)
    }

    #[test]
    fn long_lines_break_the_page_earlier_and_nothing_is_lost() {
        let line = |i: usize| MenuItemSpec::selectable(format!("{i} {}", "ä".repeat(60)), "", true);
        let (mut mgr, menu) = menu_of("Long", (0..12).map(line).collect(), 7);
        let mut seen = Vec::new();
        let mut page = mgr.display(0, menu, 0, -1).unwrap();
        loop {
            assert!(page.text.len() <= MAX_MENU_BYTES, "{}", page.text.len());
            assert!(!page.cut);
            assert!(page.text.contains("0.\\w Exit"));
            let on_page = (page.keys_bitmask & 0x7f).count_ones() as usize;
            for key in 1..=on_page {
                let mut copy = MenuManager {
                    next_id: 0,
                    menus: mgr.menus.clone(),
                    active: mgr.active.clone(),
                    covered: Vec::new(),
                };
                match copy.handle_menuselect(0, key as i32) {
                    MenuSelectOutcome::Selected { item_index, .. } => {
                        assert!(page.text.contains(&format!("{key}.\\w {item_index} ä")));
                        seen.push(item_index);
                    }
                    other => panic!("{other:?}"),
                }
            }
            match mgr.handle_menuselect(0, 9) {
                MenuSelectOutcome::PageTurned(next) => page = next,
                _ => break,
            }
        }
        assert_eq!(seen, (0..12).collect::<Vec<_>>());
    }

    #[test]
    fn a_menu_that_cannot_be_broken_is_cut_after_a_whole_letter() {
        let line = |_| MenuItemSpec::selectable("ß".repeat(50), "", true);
        let (mut mgr, menu) = menu_of("One page", (0..9).map(line).collect(), 0);
        let page = mgr.display(0, menu, 0, -1).unwrap();
        assert!(page.cut && page.text.len() <= MAX_MENU_BYTES);
        assert!(page.text.ends_with("0.\\w Exit\n"), "{}", page.text);
        assert!(page.keys_bitmask & 0x1ff < 0x1ff, "a line that is not seen");

        let (mut mgr, menu) = menu_of(&"ю".repeat(600), vec![line(0)], 7);
        let page = mgr.display(0, menu, 0, -1).unwrap();
        assert!(page.cut && page.text.len() <= MAX_MENU_BYTES);
        assert!(page.text.contains("1.\\w ß") && page.text.ends_with("Exit\n"));
    }

    #[test]
    fn a_menu_for_one_showing_goes_with_it_and_its_time_ends() {
        let (mut mgr, menu) = menu_of("Once", vec![MenuItemSpec::selectable("a", "a", true)], 7);
        mgr.show_once(menu);
        mgr.sweep(|id| id == menu);
        assert!(mgr.display(3, menu, 0, 5).is_some(), "it was waiting");
        mgr.set_end(3, Some(15.0));
        mgr.expire(14.9);
        mgr.sweep(|_| false);
        assert!(mgr.player_menu_info(3).is_some());
        mgr.expire(15.0);
        assert!(mgr.player_menu_info(3).is_none());
        mgr.sweep(|_| false);
        assert!(mgr.menu(menu).is_some(), "its plugin is not told yet");
        assert_eq!(mgr.take_covered().len(), 1);
        mgr.sweep(|_| false);
        assert!(mgr.menu(menu).is_none());
    }

    #[test]
    fn lang_catalog_simultaneous_ru_and_en_and_amxx_txt() {
        let mut lang = LangCatalog::new();
        lang.load_toml_str(
            r#"
            [en]
            VIP_BOUGHT = "You received {weapon}!"
            [ru]
            VIP_BOUGHT = "Вы получили {weapon}!"
            "#,
        );
        // AMXX UTF-8-BOM data/lang/*.txt
        lang.load_amxx_txt_str(
            "\u{FEFF}[en]\nWELCOME = ^4Welcome ^1%s to CS 1.6!\n[ru]\nWELCOME = ^4Добро пожаловать, ^1%s!\n",
        );

        lang.update_player_from_userinfo(0, Some("STEAM_0:0:1"), None, Some("russian"));
        lang.update_player_from_userinfo(1, Some("STEAM_0:0:2"), Some("en"), None);

        assert_eq!(
            lang.tr(Some(0), "VIP_BOUGHT", &[("weapon", "AK-47")]),
            "Вы получили AK-47!"
        );
        assert_eq!(
            lang.tr(Some(1), "VIP_BOUGHT", &[("weapon", "AK-47")]),
            "You received AK-47!"
        );
        assert_eq!(
            lang.format_amxx_lang_key(LANG_PLAYER, Some(0), "WELCOME", &["Ivan".to_string()]),
            "\x04Добро пожаловать, \x01Ivan!"
        );
        assert_eq!(
            lang.format_amxx_lang_key(LANG_SERVER, Some(0), "WELCOME", &["Server".to_string()]),
            "\x04Welcome \x01Server to CS 1.6!"
        );

        // Live `/lang ru` persists by SteamID across reconnect
        assert_eq!(
            lang.set_player_lang(1, Some("STEAM_0:0:2"), "russian")
                .as_deref(),
            Some("ru")
        );
        lang.clear_slot(1);
        lang.update_player_from_userinfo(1, Some("STEAM_0:0:2"), Some("english"), None);
        assert_eq!(lang.player_lang(Some(1)), "ru");
    }

    #[test]
    fn admin_registry_loads_toml_and_users_ini_with_cidr_and_pw() {
        let mut reg = AdminRegistry::new();
        reg.load_users_ini_str(
            r#"
            ; SteamID admin
            "STEAM_0:1:42" "" "abcdefu" "ce"
            // CIDR subnet VIP
            "192.168.10.0/24" "" "bt" "de"
            "Boss" "secret123" "abcdefghijklmnopqrstu" "a"
            "#,
        );
        reg.load_admins_toml_str(
            r#"
            [[admin]]
            auth = "STEAM_0:0:99"
            flags = "t"
            type = "steamid"
            "#,
        );

        let f_steam = reg.resolve_flags("STEAM_0:1:42", "1.2.3.4:27005", "Player", "");
        assert!(f_steam.has_char('a') && f_steam.has_char('c') && f_steam.has_char('u'));

        let f_cidr = reg.resolve_flags("STEAM_ID_LAN", "192.168.10.55:27005", "LanVip", "");
        assert!(f_cidr.has_char('t') && f_cidr.has_char('b'));

        assert!(
            reg.authenticate("STEAM_ID_LAN", "8.8.8.8", "Boss", "wrong")
                .is_err()
        );
        let f_boss = reg
            .authenticate("STEAM_ID_LAN", "8.8.8.8", "Boss", "secret123")
            .unwrap();
        assert!(f_boss.has_char('l') && f_boss.has_char('t'));

        let f_vip = reg.resolve_flags("STEAM_0:0:99", "8.8.8.8", "VipGuy", "");
        assert!(f_vip.has_char('t') && !f_vip.has_char('d'));

        let f_default = reg.resolve_flags("STEAM_0:0:12345", "8.8.8.8", "Nobody", "");
        assert_eq!(f_default, AdminFlags::USER);
    }

    #[test]
    fn leaderboard_store_handles_large_dataset_in_log_n_and_nvault_prunes() {
        let mut lb = LeaderboardStore::new();
        for i in 0..5_000usize {
            lb.upsert(
                "statsx",
                format!("STEAM_0:0:{i}"),
                (i * 10) as f64,
                format!("{{\"k\":{i}}}"),
            );
        }
        // Update an existing entry to #1
        lb.upsert("statsx", "STEAM_0:0:42", 999_999.0, "{\"k\":999}");
        assert_eq!(lb.count("statsx"), 5_000);
        let top3 = lb.top("statsx", 0, 3);
        assert_eq!(top3.len(), 3);
        assert_eq!(top3[0].key, "STEAM_0:0:42");
        assert_eq!(top3[0].rank, 1);
        assert_eq!(top3[1].key, "STEAM_0:0:4999");
        assert_eq!(top3[1].rank, 2);

        let (entry, total) = lb.rank("statsx", "STEAM_0:0:42").unwrap();
        assert_eq!(entry.rank, 1);
        assert_eq!(total, 5_000);
        assert_eq!(lb.get_by_rank("statsx", 2).unwrap().key, "STEAM_0:0:4999");

        let mut nv = NVaultStore::new();
        let h = nv.open("vip_vault");
        assert!(nv.set(h, "temp", "10", 100));
        assert!(nv.pset(h, "perm", "99"));
        assert_eq!(nv.lookup(h, "temp"), Some(("10", 100)));
        assert_eq!(nv.prune(h, 0, 150), 1);
        assert_eq!(nv.get(h, "temp"), None);
        assert_eq!(nv.get(h, "perm"), Some("99"));
    }

    #[test]
    fn gap_209_nvault_and_leaderboard_json_roundtrip() {
        let mut nv = NVaultStore::new();
        let rev0 = nv.revision();
        let h1 = nv.open("vip_vault");
        assert!(nv.set(h1, "STEAM_0:1:42", "tier=\"gold\"\npts=500", 1_700_000_000));
        assert!(nv.pset(h1, "perm_key", "emoji:\u{1F3C6}\\slash"));
        let h2 = nv.open("closed_vault");
        assert!(nv.set(h2, "k1", "v1", 999));
        assert!(nv.close(h2));
        assert_eq!(nv.get(h2, "k1"), None, "closed handle must be invalid");
        assert!(nv.revision() > rev0);

        let nv_json = nv.to_json();
        let mut nv2 = NVaultStore::from_json(&nv_json).expect("nvault json parse");
        assert_eq!(nv2.revision(), 0, "hydration must not mark dirty");
        let nh1 = nv2.open("vip_vault");
        assert_eq!(
            nv2.lookup(nh1, "STEAM_0:1:42"),
            Some(("tier=\"gold\"\npts=500", 1_700_000_000))
        );
        assert_eq!(
            nv2.lookup(nh1, "perm_key"),
            Some(("emoji:\u{1F3C6}\\slash", 0))
        );
        let nh2 = nv2.open("closed_vault");
        assert_eq!(nv2.lookup(nh2, "k1"), Some(("v1", 999)));

        let mut lb = LeaderboardStore::new();
        let lrev0 = lb.revision();
        lb.upsert(
            "statsx",
            "STEAM_0:1:1",
            1425.5,
            "{\"name\":\"Alice\",\"k\":12}",
        );
        lb.upsert(
            "statsx",
            "STEAM_0:1:2",
            980.25,
            "{\"name\":\"Bob\",\"k\":4}",
        );
        lb.upsert("elo", "STEAM_0:1:1", 1600.0, "{\"rank\":\"Global\"}");
        assert!(lb.revision() > lrev0);

        let lb_json = lb.to_json();
        let lb2 = LeaderboardStore::from_json(&lb_json).expect("leaderboard json parse");
        assert_eq!(lb2.revision(), 0, "hydration must not mark dirty");
        assert_eq!(lb2.count("statsx"), 2);
        assert_eq!(lb2.count("elo"), 1);
        let top = lb2.top("statsx", 0, 5);
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].key, "STEAM_0:1:1");
        assert_eq!(top[0].rank, 1);
        assert!((top[0].score - 1425.5).abs() < 1e-6);
        assert_eq!(top[0].payload_json, "{\"name\":\"Alice\",\"k\":12}");
        let (elo_entry, total) = lb2.rank("elo", "STEAM_0:1:1").unwrap();
        assert_eq!(total, 1);
        assert_eq!(elo_entry.rank, 1);
        assert!((elo_entry.score - 1600.0).abs() < 1e-6);
    }
}
