//! Menus: `show_menu` with `register_menucmd`, and `newmenus.inc`. Written from the behaviour
//! `amxmodx.inc` and `newmenus.inc` describe and the texts of the original.

use cs_engine::{EngineApi, MsgDest};
use cs_proto48::usermsg::CsUserMsg;

use crate::messages::own_message;
use crate::natives::{
    AmxxHostState, AmxxNativeDispatch, MENU_BACK, MENU_EXIT, MENU_MORE, PLUGIN_HANDLED,
    PLUGIN_HANDLED_MAIN,
};
use crate::players::put;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

const MENU_TIMEOUT: i32 = -4;
const ITEM_ENABLED: i32 = 1;
const ITEM_DISABLED: i32 = 2;
/// Longest part of a menu one `ShowMenu` carries.
const PART: usize = 175;
/// Items of a menu without pages.
const MAX_FLAT: usize = 10;

const MPROP_PERPAGE: i32 = 1;
const MPROP_BACKNAME: i32 = 2;
const MPROP_NEXTNAME: i32 = 3;
const MPROP_EXITNAME: i32 = 4;
const MPROP_TITLE: i32 = 5;
const MPROP_EXIT: i32 = 6;
const MPROP_ORDER: i32 = 7;
const MPROP_NOCOLORS: i32 = 8;
const MPROP_PADMENU: i32 = 9;
const MPROP_NUMBER_COLOR: i32 = 10;
const MPROP_PAGE_CALLBACK: i32 = 11;
const MPROP_SHOWPAGE: i32 = 12;

fn fail<T>(text: impl Into<String>) -> Result<T, AmxError> {
    Err(AmxError::Native(text.into()))
}

/// A name of `register_menuid`; plugins and the game's own menus are matched by it.
#[derive(Debug)]
struct MenuId {
    /// `None`: menus of every plugin and of the game.
    plugin: Option<usize>,
    title: String,
}

#[derive(Debug)]
struct MenuCmd {
    plugin: usize,
    menu: i32,
    keys: i32,
    callback: String,
}

#[derive(Debug, Default)]
struct Item {
    name: String,
    info: String,
    access: i32,
    /// `menu_makecallback`, or -1.
    callback: i32,
    /// Only text (`menu_addblank2`, `menu_addtext2`).
    text_only: bool,
    /// Lines below the item, and whether each takes a number.
    below: Vec<(String, bool)>,
}

#[derive(Debug)]
struct NewMenu {
    plugin: usize,
    handler: String,
    title: String,
    /// Title and items are keys of the dictionaries.
    multilingual: bool,
    items: Vec<Item>,
    per_page: usize,
    back: String,
    more: String,
    exit: String,
    exit_mode: i32,
    colors: bool,
    number_color: String,
    page_callback: Option<String>,
    show_page: bool,
    destroying: bool,
    /// Its number among the names of `register_menuid`.
    menu_id: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Item(usize),
    Back,
    More,
    Exit,
}

impl NewMenu {
    fn pages(&self) -> usize {
        match self.per_page {
            0 => 1,
            n => self.items.len().div_ceil(n),
        }
    }

    fn range(&self, page: usize) -> std::ops::Range<usize> {
        if self.per_page == 0 {
            return 0..self.items.len().min(MAX_FLAT);
        }
        let start = (page * self.per_page).min(self.items.len());
        start..(start + self.per_page).min(self.items.len())
    }

    /// What every number key (from 0) of a page means, whether or not it can be pressed.
    fn choices(&self, page: usize) -> Vec<(usize, Choice)> {
        let mut out = Vec::new();
        let (mut key, mut lines) = (0, 0);
        for i in self.range(page) {
            out.push((key, Choice::Item(i)));
            key += 1;
            lines += 1;
            for (_, number) in &self.items[i].below {
                key += usize::from(*number);
                lines += 1;
            }
        }
        if self.per_page == 0 {
            if self.exit_mode == 2 && self.items.len() < MAX_FLAT {
                out.push((key, Choice::Exit));
            }
            return out;
        }
        key += self.per_page.saturating_sub(lines);
        if self.pages() > 1 {
            out.push((key, Choice::Back));
            out.push((key + 1, Choice::More));
        }
        if self.exit_mode != -1 {
            out.push((key + 2, Choice::Exit));
        }
        out
    }

    fn choice(&self, page: usize, key: usize) -> Choice {
        let all = self.choices(page);
        let found = all.iter().find(|(k, _)| *k == key);
        found.map_or(Choice::Exit, |&(_, c)| c)
    }

    /// The text of a page and its keys. `open` says for every item whether it can be chosen, `tr`
    /// looks a text of the plugin up.
    fn render(
        &self,
        page: usize,
        open: &dyn Fn(usize) -> bool,
        tr: &dyn Fn(&str) -> String,
    ) -> (String, i32) {
        let pages = self.pages();
        let mut text = if self.colors { "\\y" } else { "" }.to_string();
        text += &tr(&self.title);
        if self.show_page && self.per_page != 0 && pages != 1 {
            text += &format!(" {}/{pages}", page + 1);
        }
        text += if self.colors { "\n\\w\n" } else { "\n\n" };
        let mut keys = 0;
        let line = |key: usize, name: &str, on: bool, gap: &str| {
            let number = (key + 1) % 10;
            match (self.colors, on) {
                (true, true) => format!("{}{number}.{gap}{name}\n", self.number_color),
                (true, false) => format!("\\d{number}. {name}\n\\w"),
                (false, true) => format!("{number}. {name}\n"),
                (false, false) => format!("#. {name}\n"),
            }
        };
        let choices = self.choices(page);
        let mut lines = 0;
        for &(key, choice) in &choices {
            let Choice::Item(i) = choice else { continue };
            let item = &self.items[i];
            let on = !item.text_only && open(i);
            if item.text_only {
                text += &format!("{}\n", item.name);
            } else {
                text += &line(key, &tr(&item.name), on, "\\w ");
            }
            keys |= i32::from(on && key < 16) << key.min(15);
            for (below, _) in &item.below {
                text += &format!("{below}\n");
            }
            lines += 1 + item.below.len();
        }
        if self.per_page != 0 {
            for _ in lines..self.per_page {
                text.push('\n');
            }
            text.push('\n');
        } else if choices.iter().any(|(_, c)| *c == Choice::Exit) {
            text.push('\n');
        }
        for &(key, choice) in &choices {
            let (name, on) = match choice {
                Choice::Item(_) => continue,
                Choice::Back => (&self.back, page > 0),
                Choice::More => (&self.more, page + 1 < pages),
                Choice::Exit => (&self.exit, true),
            };
            text += &line(key, name, on, " \\w");
            keys |= i32::from(on && key < 16) << key.min(15);
        }
        (text, keys)
    }
}

/// What the client looks at.
#[derive(Debug, Clone, Copy)]
struct Shown {
    keys: i32,
    /// Id of `register_menuid`, 0 for none, below 0 for a panel of the game.
    menu: i32,
    /// `menu_create`, or -1.
    new_menu: i32,
    page: usize,
    expires: f64,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            keys: 0,
            menu: 0,
            new_menu: -1,
            page: 0,
            expires: f64::INFINITY,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Menus {
    ids: Vec<MenuId>,
    cmds: Vec<MenuCmd>,
    menus: Vec<Option<NewMenu>>,
    free: Vec<usize>,
    callbacks: Vec<(usize, String)>,
    shown: [Shown; 32],
}

impl Menus {
    /// The number of the first registered name that is a part of `text`.
    fn find(&self, text: &str, plugin: Option<usize>) -> Option<i32> {
        let fits = |m: &MenuId| {
            (plugin.is_none() || m.plugin.is_none() || m.plugin == plugin)
                && text.contains(&m.title)
        };
        // The newest name wins, as in the original's list.
        let at = self.ids.iter().rposition(fits)?;
        Some(at as i32 + 1)
    }

    fn register(&mut self, title: &str, plugin: Option<usize>) -> i32 {
        if let Some(id) = self.find(title, plugin) {
            return id;
        }
        self.ids.push(MenuId {
            plugin,
            title: title.to_string(),
        });
        self.ids.len() as i32
    }

    fn get(&self, id: i32) -> Option<&NewMenu> {
        self.menus.get(usize::try_from(id).ok()?)?.as_ref()
    }

    pub(crate) fn forget_client(&mut self, slot: u8) {
        self.shown[usize::from(slot)] = Shown::default();
    }

    /// Number and page of the menu of `menu_create` the client looks at.
    pub fn open_menu(&self, slot: u8) -> Option<(i32, usize)> {
        let s = self.shown.get(usize::from(slot))?;
        (s.new_menu >= 0).then_some((s.new_menu, s.page))
    }
}

/// `UTIL_ShowMenu`.
fn send(eng: &mut EngineApi<'_>, slot: u8, keys: i32, time: i32, text: &str) {
    let mut rest = text;
    loop {
        let mut end = rest.len().min(PART);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (part, after) = rest.split_at(end);
        let msg = CsUserMsg::ShowMenu {
            keys_bitmask: keys as u16,
            display_time: time.clamp(-1, 127) as i8,
            multipart: !after.is_empty(),
            text: part.to_string(),
        };
        own_message(|| eng.send_usermsg(MsgDest::One(slot), &msg));
        if after.is_empty() {
            return;
        }
        rest = after;
    }
}

impl AmxxNativeDispatch<'_, '_> {
    /// A menu of the plugin's argument.
    fn menu(&mut self, vm: &PawnVm, p: i32, index: usize) -> Result<&mut NewMenu, AmxError> {
        let id = vm.param(p, index)?;
        let count = self.state.menus.menus.len();
        let menu = usize::try_from(id)
            .ok()
            .and_then(|i| self.state.menus.menus.get_mut(i));
        match menu.and_then(Option::as_mut).filter(|m| !m.destroying) {
            Some(m) => Ok(m),
            None => fail(format!("Invalid menu id {id}({count})")),
        }
    }

    fn call_handler(&mut self, vm: &mut PawnVm, id: i32, cells: &[i32]) -> i32 {
        let Some(m) = self.state.menus.get(id) else {
            return 0;
        };
        let (plugin, handler) = (m.plugin, m.handler.clone());
        self.call_with_cells(vm, plugin, &handler, cells)
            .unwrap_or(0)
    }

    /// `Menu::Close`: the handler hears why.
    fn close_menu(&mut self, vm: &mut PawnVm, slot: u8) -> bool {
        let shown = self.state.menus.shown[usize::from(slot)];
        if self.state.menus.get(shown.new_menu).is_none() {
            return false;
        }
        let late = self.eng.clock() > shown.expires;
        self.state.menus.forget_client(slot);
        let status = if late { MENU_TIMEOUT } else { MENU_EXIT };
        let id = i32::from(slot) + 1;
        self.call_handler(vm, shown.new_menu, &[id, shown.new_menu, status]);
        true
    }

    fn put_up(&mut self, slot: u8, keys: i32, time: i32, text: &str) {
        self.leave_game_menu(slot);
        send(self.eng, slot, keys, time, text);
        // The host has heard the message and told the plugin whose menu this one covers. Whatever
        // became of that, the keys are for this one.
        self.state.services.lock().menus.clear_slot(slot);
    }

    /// The client no longer looks at a menu of the game, so its keys belong to the plugin.
    fn leave_game_menu(&mut self, slot: u8) {
        let id = u16::from(slot) + 1;
        if self.hooks.ent_data(id, self.eng, "m_iJoiningState", 0) == Some(0) {
            self.hooks.set_ent_data(id, self.eng, "m_iMenu", 0, 0);
        }
    }

    fn display(&mut self, vm: &mut PawnVm, slot: u8, id: i32, page: usize) -> bool {
        let Some(m) = self.state.menus.get(id).filter(|m| page < m.pages()) else {
            return false;
        };
        let player = i32::from(slot) + 1;
        let flags = self.state.effective_user_flags(slot);
        let range = m.range(page);
        let calls: Vec<_> = range
            .clone()
            .map(|i| {
                let item = &m.items[i];
                let call = usize::try_from(item.callback).ok();
                let call = call
                    .and_then(|c| self.state.menus.callbacks.get(c))
                    .cloned();
                (i, item.access == 0 || item.access & flags != 0, call)
            })
            .collect();
        let mut open = vec![false; range.end];
        for (i, allowed, call) in calls {
            let said = call.and_then(|(plugin, func)| {
                self.call_with_cells(vm, plugin, &func, &[player, id, i as i32])
            });
            open[i] = match said {
                Some(ITEM_ENABLED) => true,
                Some(ITEM_DISABLED) => false,
                _ => allowed,
            };
        }
        // A callback may have destroyed the menu.
        let Some(m) = self.state.menus.get(id) else {
            return false;
        };
        let tr = |text: &str| {
            let found = m
                .multilingual
                .then(|| self.state.translation(Some(slot), text));
            found.flatten().unwrap_or_else(|| text.to_string())
        };
        let (text, keys) = m.render(page, &|i| open.get(i) == Some(&true), &tr);
        let menu = m.menu_id;
        let shown = &mut self.state.menus.shown[usize::from(slot)];
        (shown.keys, shown.menu, shown.new_menu, shown.page) = (keys, menu, id, page);
        let time = match shown.expires - self.eng.clock() {
            t if t.is_finite() => t.ceil() as i32,
            _ => -1,
        };
        self.put_up(slot, keys, time, &text);
        true
    }

    fn set_expiry(&mut self, slot: u8, time: i32) {
        self.state.menus.shown[usize::from(slot)].expires = if time < 0 {
            f64::INFINITY
        } else {
            self.eng.clock() + f64::from(time)
        };
    }

    /// `menuselect`: true when a plugin keeps the key from the game.
    pub(crate) fn menu_select(&mut self, vm: &mut PawnVm, slot: u8, key: i32) -> bool {
        let shown = self.state.menus.shown[usize::from(slot)];
        // `menuselect 0` is the tenth key.
        let key = (key - 1).rem_euclid(10);
        let bit = 1 << key;
        if shown.keys & bit == 0 {
            return false;
        }
        if self.eng.clock() > shown.expires {
            if !self.close_menu(vm, slot) {
                self.state.menus.forget_client(slot);
            }
            return false;
        }
        let player = i32::from(slot) + 1;
        self.state.menus.shown[usize::from(slot)].menu = 0;
        let (mut done, mut keep) = (None, false);
        if let Some(m) = self.state.menus.get(shown.new_menu) {
            let id = shown.new_menu;
            let choice = m.choice(shown.page, key as usize);
            let handler = (m.plugin, m.handler.clone());
            let turned = m.page_callback.clone().map(|f| (m.plugin, f));
            self.state.menus.shown[usize::from(slot)].new_menu = -1;
            let (status, page) = match choice {
                Choice::Back => (MENU_BACK, shown.page.wrapping_sub(1)),
                Choice::More => (MENU_MORE, shown.page + 1),
                Choice::Exit | Choice::Item(_) => {
                    let item = match choice {
                        Choice::Item(i) => i as i32,
                        _ => MENU_EXIT,
                    };
                    let ret = self.call_handler(vm, id, &[player, id, item]);
                    if ret & PLUGIN_HANDLED != 0 {
                        return true;
                    }
                    keep = ret & PLUGIN_HANDLED_MAIN != 0;
                    done = Some(handler);
                    (0, 0)
                }
            };
            if done.is_none() {
                if let Some((plugin, func)) = turned {
                    self.call_with_cells(vm, plugin, &func, &[player, status, id]);
                }
                self.display(vm, slot, id, page);
                return true;
            }
        }
        let fits: Vec<(usize, String)> = self
            .state
            .menus
            .cmds
            .iter()
            .filter(|c| c.menu == shown.menu && c.keys & bit != 0)
            .map(|c| (c.plugin, c.callback.clone()))
            .filter(|c| done.as_ref() != Some(c))
            .collect();
        keep |= fits.into_iter().any(|(plugin, func)| {
            let ret = self.call_with_cells(vm, plugin, &func, &[player, key]);
            ret.unwrap_or(0) >= PLUGIN_HANDLED
        });
        keep
    }

    /// The client leaves with a menu open.
    pub(crate) fn drop_menu(&mut self, vm: &mut PawnVm, slot: u8) {
        self.close_menu(vm, slot);
        self.state.menus.forget_client(slot);
    }

    /// The game or another plugin host showed a menu: `id` below 0 is a panel.
    pub(crate) fn foreign_menu(
        &mut self,
        vm: &mut PawnVm,
        slot: u8,
        id: i32,
        keys: i32,
        text: &str,
    ) {
        self.close_menu(vm, slot);
        let menu = if id < 0 {
            id
        } else {
            self.state.menus.find(text, None).unwrap_or(0)
        };
        self.state.menus.shown[usize::from(slot)] = Shown {
            keys,
            menu,
            ..Shown::default()
        };
    }

    fn show_menu(&mut self, vm: &mut PawnVm, p: i32) -> Res {
        let id = vm.param(p, 1)?;
        let keys = vm.param(p, 2)?;
        let text = vm.param_string(p, 3)?;
        let time = vm.param_or(p, 4, -1)?;
        let count = vm.param_count(p)?;
        let title = if count >= 5 {
            vm.param_string(p, 5)?
        } else {
            String::new()
        };
        let slots: Vec<u8> = if id == 0 {
            let all = 0..self.eng.max_clients();
            all.filter(|&s| self.connected_slot(i32::from(s) + 1).is_some())
                .collect()
        } else {
            match self.valid_slot(id) {
                None => return fail(format!("Invalid player id {id}")),
                Some(_) => match self.connected_slot(id) {
                    Some(slot) => vec![slot],
                    None => return Ok(0),
                },
            }
        };
        let name = if title.is_empty() { &text } else { &title };
        let menu = self
            .state
            .menus
            .find(name, Some(self.plugin_idx))
            .unwrap_or(0);
        for slot in slots {
            self.close_menu(vm, slot);
            let shown = &mut self.state.menus.shown[usize::from(slot)];
            (shown.keys, shown.menu, shown.new_menu) = (keys, menu, -1);
            self.set_expiry(slot, time);
            self.put_up(slot, keys, time, &text);
        }
        Ok(1)
    }
}

fn add_item(d: &mut AmxxNativeDispatch<'_, '_>, vm: &PawnVm, p: i32, item: Item) -> Res {
    let m = d.menu(vm, p, 1)?;
    if m.per_page == 0 && m.items.len() >= MAX_FLAT {
        return fail("Non-paginated menus are limited to 10 items.");
    }
    m.items.push(item);
    Ok(1)
}

/// `menu_addblank`, `menu_addtext`: a line below the last item.
fn add_below(m: &mut NewMenu, text: String, number: bool) -> Res {
    if number && m.per_page == 0 && m.items.len() >= MAX_FLAT {
        return fail("Non-paginated menus are limited to 10 items.");
    }
    let Some(item) = m.items.last_mut() else {
        return fail("Blanks can only be added after items.");
    };
    item.below.push((text, number));
    Ok(1)
}

/// Changes one item; 0 when the menu has no such item.
fn change(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &PawnVm,
    p: i32,
    f: impl FnOnce(&mut Item),
) -> Res {
    let item = usize::try_from(vm.param(p, 2)?);
    let m = d.menu(vm, p, 1)?;
    let Some(item) = item.ok().and_then(|i| m.items.get_mut(i)) else {
        return Ok(0);
    };
    f(item);
    Ok(1)
}

fn set_property(d: &mut AmxxNativeDispatch<'_, '_>, vm: &PawnVm, p: i32) -> Res {
    d.menu(vm, p, 1)?;
    let prop = vm.param(p, 2)?;
    if matches!(prop, MPROP_ORDER | MPROP_PADMENU) {
        return Ok(1);
    }
    if !(MPROP_PERPAGE..=MPROP_SHOWPAGE).contains(&prop) {
        return fail(format!("Invalid menu setting: {prop}"));
    }
    if vm.param_count(p)? < 3 {
        return fail("Expected 3 parameters");
    }
    let addr = vm.param(p, 3)?;
    let number = vm.read_cell(addr)?;
    let text = vm.param_string(p, 3)?;
    if prop == MPROP_PERPAGE && !(0..=7).contains(&number) {
        return fail(format!("Cannot set {number} items per page"));
    }
    if prop == MPROP_PAGE_CALLBACK && !text.is_empty() && vm.find_public(&text).is_none() {
        return fail(format!("Function {text} not present"));
    }
    let m = d.menu(vm, p, 1)?;
    match prop {
        MPROP_PERPAGE => m.per_page = number as usize,
        MPROP_BACKNAME => m.back = text,
        MPROP_NEXTNAME => m.more = text,
        MPROP_EXITNAME => m.exit = text,
        MPROP_TITLE => m.title = text,
        MPROP_EXIT => m.exit_mode = number,
        MPROP_NOCOLORS => m.colors = number == 0,
        MPROP_NUMBER_COLOR => m.number_color = text,
        MPROP_PAGE_CALLBACK => m.page_callback = Some(text).filter(|t| !t.is_empty()),
        _ => m.show_page = number != 0,
    }
    Ok(1)
}

fn in_game(d: &AmxxNativeDispatch<'_, '_>, id: i32) -> Result<u8, AmxError> {
    if d.valid_slot(id).is_none() {
        return fail(format!("Invalid player id {id}."));
    }
    match d.connected_slot(id) {
        Some(slot) => Ok(slot),
        None => fail(format!("Player {id} is not in game.")),
    }
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("register_menucmd", |d, vm, p| {
        let callback = vm.param_string(p, 3)?;
        if vm.find_public(&callback).is_none() {
            return fail(format!("Function \"{callback}\" was not found"));
        }
        let cmd = MenuCmd {
            plugin: d.plugin_idx,
            menu: vm.param(p, 1)?,
            keys: vm.param(p, 2)?,
            callback,
        };
        d.state.menus.cmds.push(cmd);
        Ok(1)
    }),
    ("register_menuid", |d, vm, p| {
        let title = vm.param_string(p, 1)?;
        let plugin = (vm.param_or(p, 2, 0)? == 0).then_some(d.plugin_idx);
        Ok(d.state.menus.register(&title, plugin))
    }),
    ("show_menu", |d, vm, p| d.show_menu(vm, p)),
    ("menu_create", |d, vm, p| {
        let (title, handler) = (vm.param_string(p, 1)?, vm.param_string(p, 2)?);
        if vm.find_public(&handler).is_none() {
            return fail(format!("Invalid function \"{handler}\""));
        }
        let menu = NewMenu {
            plugin: d.plugin_idx,
            handler,
            multilingual: vm.param_or(p, 3, 0)? != 0,
            items: Vec::new(),
            per_page: 7,
            back: "Back".to_string(),
            more: "More".to_string(),
            exit: "Exit".to_string(),
            exit_mode: 1,
            colors: true,
            number_color: "\\r".to_string(),
            page_callback: None,
            show_page: true,
            destroying: false,
            menu_id: d.state.menus.register(&title, Some(d.plugin_idx)),
            title,
        };
        let all = &mut d.state.menus;
        let at = all.free.pop().unwrap_or(all.menus.len());
        if at == all.menus.len() {
            all.menus.push(None);
        }
        all.menus[at] = Some(menu);
        Ok(at as i32)
    }),
    ("menu_additem", |d, vm, p| {
        let item = Item {
            name: vm.param_string(p, 2)?,
            info: vm.param_string(p, 3)?,
            access: vm.param(p, 4)?,
            callback: vm.param_or(p, 5, -1)?,
            ..Item::default()
        };
        add_item(d, vm, p, item)
    }),
    ("menu_addblank", |d, vm, p| {
        let number = vm.param_or(p, 2, 1)? != 0;
        add_below(d.menu(vm, p, 1)?, String::new(), number)
    }),
    ("menu_addtext", |d, vm, p| {
        let (text, number) = (vm.param_string(p, 2)?, vm.param_or(p, 3, 1)? != 0);
        add_below(d.menu(vm, p, 1)?, text, number)
    }),
    ("menu_addblank2", |d, vm, p| {
        let item = Item {
            callback: -1,
            text_only: true,
            ..Item::default()
        };
        add_item(d, vm, p, item)
    }),
    ("menu_addtext2", |d, vm, p| {
        let item = Item {
            name: vm.param_string(p, 2)?,
            callback: -1,
            text_only: true,
            ..Item::default()
        };
        add_item(d, vm, p, item)
    }),
    (
        "menu_pages",
        |d, vm, p| Ok(d.menu(vm, p, 1)?.pages() as i32),
    ),
    ("menu_items", |d, vm, p| {
        Ok(d.menu(vm, p, 1)?.items.len() as i32)
    }),
    ("menu_display", |d, vm, p| {
        let id = vm.param(p, 2)?;
        d.menu(vm, p, 2)?;
        let slot = in_game(d, vm.param(p, 1)?)?;
        let page = usize::try_from(vm.param_or(p, 3, 0)?).unwrap_or(usize::MAX);
        // A handler that shows a menu when it hears of the end of another would go on for ever.
        let mut left = 10;
        while d.close_menu(vm, slot) {
            left -= 1;
            if left == 0 {
                return fail("Plugin called menu_display when item=MENU_EXIT");
            }
        }
        if d.menu(vm, p, 2).is_err() {
            return fail(format!("Invalid menu id {id} (was previously destroyed)."));
        }
        d.set_expiry(slot, vm.param_or(p, 4, -1)?);
        Ok(i32::from(d.display(vm, slot, id, page)))
    }),
    ("menu_find_id", |d, vm, p| {
        let page = usize::try_from(vm.param(p, 2)?).unwrap_or(usize::MAX);
        let key = usize::try_from(vm.param(p, 3)? - 1).unwrap_or(usize::MAX);
        let m = d.menu(vm, p, 1)?;
        if page >= m.pages() {
            return Ok(MENU_EXIT);
        }
        Ok(match m.choice(page, key) {
            Choice::Item(i) => i as i32,
            Choice::Back => MENU_BACK,
            Choice::More => MENU_MORE,
            Choice::Exit => MENU_EXIT,
        })
    }),
    ("menu_item_getinfo", |d, vm, p| {
        let item = usize::try_from(vm.param(p, 2)?);
        let m = d.menu(vm, p, 1)?;
        let Some(item) = item.ok().and_then(|i| m.items.get(i)) else {
            return Ok(0);
        };
        vm.write_cell(vm.param(p, 3)?, item.access)?;
        put(vm, p, 4, item.info.as_bytes())?;
        put(vm, p, 6, item.name.as_bytes())?;
        vm.write_cell(vm.param(p, 8)?, item.callback)?;
        Ok(1)
    }),
    ("menu_makecallback", |d, vm, p| {
        let func = vm.param_string(p, 1)?;
        if vm.find_public(&func).is_none() {
            return fail(format!("Invalid function {func}"));
        }
        let all = &mut d.state.menus.callbacks;
        all.push((d.plugin_idx, func));
        Ok(all.len() as i32 - 1)
    }),
    ("menu_item_setname", |d, vm, p| {
        let name = vm.param_string(p, 3)?;
        change(d, vm, p, |i| i.name = name)
    }),
    ("menu_item_setcmd", |d, vm, p| {
        let info = vm.param_string(p, 3)?;
        change(d, vm, p, |i| i.info = info)
    }),
    ("menu_item_setcall", |d, vm, p| {
        let callback = vm.param_or(p, 3, -1)?;
        change(d, vm, p, |i| i.callback = callback)
    }),
    ("menu_item_setaccess", |d, vm, p| {
        let access = vm.param_or(p, 3, 0)?;
        change(d, vm, p, |i| i.access = access)
    }),
    ("menu_destroy", |d, vm, p| {
        d.menu(vm, p, 1)?.destroying = true;
        let id = vm.param(p, 1)?;
        for slot in 0..32 {
            if d.state.menus.shown[usize::from(slot)].new_menu == id {
                d.close_menu(vm, slot);
            }
        }
        d.state.menus.menus[id as usize] = None;
        d.state.menus.free.push(id as usize);
        Ok(1)
    }),
    ("menu_setprop", |d, vm, p| set_property(d, vm, p)),
    ("menu_cancel", |d, vm, p| {
        let id = vm.param(p, 1)?;
        if d.valid_slot(id).is_none() {
            return fail(format!("Player {id} is not valid"));
        }
        let Some(slot) = d.connected_slot(id) else {
            return fail(format!("Player {id} is not in game"));
        };
        Ok(i32::from(d.close_menu(vm, slot)))
    }),
    ("player_menu_info", |d, vm, p| {
        let slot = in_game(d, vm.param(p, 1)?)?;
        let mut shown = d.state.menus.shown[usize::from(slot)];
        if d.eng.clock() > shown.expires {
            shown = Shown::default();
        }
        vm.write_cell(vm.param(p, 2)?, shown.menu)?;
        vm.write_cell(vm.param(p, 3)?, shown.new_menu)?;
        if vm.param_count(p)? >= 4 {
            vm.write_cell(vm.param(p, 4)?, shown.page as i32)?;
        }
        Ok(i32::from(shown.menu != 0 || shown.new_menu != -1))
    }),
    ("get_user_menu", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        let mut shown = d.state.menus.shown[usize::from(slot)];
        if d.eng.clock() > shown.expires {
            shown = Shown::default();
        }
        vm.write_cell(vm.param(p, 2)?, shown.menu)?;
        vm.write_cell(vm.param(p, 3)?, shown.keys)?;
        Ok(i32::from(shown.menu != 0))
    }),
];

impl crate::AmxxRuntime {
    /// Plugin, title and page of the menu of a plugin that a client looks at.
    pub fn shown_menu(&self, slot: u8, now: f64) -> Option<(String, String, usize)> {
        let menus = &self.state.menus;
        let shown = menus.shown.get(usize::from(slot))?;
        if now > shown.expires {
            return None;
        }
        let (plugin, title, page) = match menus.get(shown.new_menu) {
            Some(menu) => (menu.plugin, &menu.title, shown.page),
            None => {
                let id = menus
                    .ids
                    .get(usize::try_from(shown.menu).ok()?.checked_sub(1)?)?;
                (id.plugin?, &id.title, 0)
            }
        };
        let file = &self.state.plugin_metas.get(plugin)?.file_name;
        Some((file.clone(), title.clone(), page))
    }
}

impl AmxxHostState {
    /// Number and page of the menu of `menu_create` a client looks at.
    pub fn open_menu(&self, slot: u8) -> Option<(i32, usize)> {
        self.menus.open_menu(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(items: usize) -> NewMenu {
        NewMenu {
            plugin: 0,
            handler: String::new(),
            title: "Title".to_string(),
            multilingual: false,
            items: (1..=items)
                .map(|i| Item {
                    name: format!("Item {i}"),
                    callback: -1,
                    ..Item::default()
                })
                .collect(),
            per_page: 7,
            back: "Back".to_string(),
            more: "More".to_string(),
            exit: "Exit".to_string(),
            exit_mode: 1,
            colors: true,
            number_color: "\\r".to_string(),
            page_callback: None,
            show_page: true,
            destroying: false,
            menu_id: 1,
        }
    }

    fn render(m: &NewMenu, page: usize) -> (String, i32) {
        m.render(page, &|_| true, &str::to_string)
    }

    #[test]
    fn pages_have_their_numbers_and_the_last_keys() {
        let m = menu(8);
        assert_eq!(m.pages(), 2);
        let (text, keys) = render(&m, 0);
        let items: String = (1..=7).map(|i| format!("\\r{i}.\\w Item {i}\n")).collect();
        assert_eq!(
            text,
            format!("\\yTitle 1/2\n\\w\n{items}\n\\d8. Back\n\\w\\r9. \\wMore\n\\r0. \\wExit\n")
        );
        assert_eq!(keys, 0b11_0111_1111);
        let (text, keys) = render(&m, 1);
        assert!(text.ends_with(
            "\\r1.\\w Item 8\n\n\n\n\n\n\n\n\\r8. \\wBack\n\\d9. More\n\\w\\r0. \\wExit\n"
        ));
        assert_eq!(keys, 0b10_1000_0001);
        assert_eq!(m.choice(1, 0), Choice::Item(7));
        assert_eq!(m.choice(1, 7), Choice::Back);
        assert_eq!(m.choice(0, 8), Choice::More);
        assert_eq!(m.choice(0, 9), Choice::Exit);
    }

    #[test]
    fn one_page_only_has_an_exit() {
        let mut m = menu(2);
        m.items[0].below.push(("line".to_string(), true));
        let (text, keys) = render(&m, 0);
        assert_eq!(
            text,
            "\\yTitle\n\\w\n\\r1.\\w Item 1\nline\n\\r3.\\w Item 2\n\n\n\n\n\n\\r0. \\wExit\n"
        );
        assert_eq!(keys, 0b10_0000_0101);
        assert_eq!(m.choice(0, 2), Choice::Item(1));
        m.exit_mode = -1;
        assert_eq!(render(&m, 0).1, 0b101);
    }

    #[test]
    fn without_pages_an_exit_must_be_asked_for() {
        let mut m = menu(3);
        (m.per_page, m.colors) = (0, false);
        assert_eq!(
            render(&m, 0).0,
            "Title\n\n1. Item 1\n2. Item 2\n3. Item 3\n"
        );
        m.exit_mode = 2;
        let (text, keys) = render(&m, 0);
        assert!(text.ends_with("3. Item 3\n\n4. Exit\n"));
        assert_eq!(keys, 0b1111);
    }

    #[test]
    fn a_name_that_is_part_of_the_text_finds_the_menu() {
        let mut all = Menus::default();
        let own = all.register("My Menu", Some(0));
        let game = all.register("#Team_Select", None);
        assert_eq!(all.register("My Menu", Some(0)), own);
        assert_ne!(all.register("My Menu", Some(1)), own);
        assert_eq!(all.find("\\yMy Menu\n1. a", Some(0)), Some(own));
        assert_eq!(all.find("#Team_Select_Spect", None), Some(game));
        assert_eq!(all.find("Other", None), None);
    }
}
