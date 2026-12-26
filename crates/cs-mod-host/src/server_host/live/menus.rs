//! The menus and chat commands of the classes. A menu is made for one player when it opens. What
//! players choose waits for the next frame, when no plugin is in the middle of something.

use super::super::*;
use super::{player_class, shop, skins};
use cs_mod_api::{AdminFlags, MenuCreateSpec, MenuItemSpec};

/// Lines on one page of a menu.
const PER_PAGE: usize = 7;

/// What the menu belongs to, and so who gets the choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Skins,
    Shop,
    Class,
}

/// Something that waits for the next frame.
pub(super) enum Event {
    /// `/skins` in the chat.
    Said { slot: u8, command: String },
    /// A plugin calls `Shop.buy`.
    Buy(shop::Order),
    /// `what` is the `info` of the chosen line; `None` when the menu was closed.
    Chose { slot: u8, what: Option<String> },
}

pub(super) struct Line {
    pub label: String,
    /// What comes back when it is chosen; `None` for a line that cannot be.
    pub what: Option<String>,
}

impl Line {
    pub fn new(label: impl Into<String>, what: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            what: Some(what.into()),
        }
    }

    pub fn grey(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            what: None,
        }
    }
}

struct Open {
    kind: Kind,
    menu: u32,
    page: u16,
    /// Which shop, for instance.
    of: String,
}

#[derive(Default)]
pub(in crate::server_host) struct Menus {
    open: BTreeMap<u8, Open>,
    /// Menus nobody looks at any more.
    gone: Vec<u32>,
    pub(super) waiting: Vec<Event>,
}

impl Menus {
    pub fn client_left(&mut self, slot: u8) {
        self.gone.extend(self.open.remove(&slot).map(|o| o.menu));
        self.waiting.retain(|event| event.slot() != slot);
    }

    pub fn map_end(&mut self) {
        let open = std::mem::take(&mut self.open);
        self.gone.extend(open.into_values().map(|o| o.menu));
        self.waiting.clear();
    }
}

impl Event {
    fn slot(&self) -> u8 {
        match self {
            Self::Said { slot, .. } | Self::Chose { slot, .. } => *slot,
            Self::Buy(order) => order.slot,
        }
    }
}

/// The text `key` in the language of the player, or the English one.
pub(super) fn words(core: &ServerModHostCore, slot: u8, key: &str, english: &str) -> String {
    let svc = core.services.lock();
    let lang = svc.lang.player_lang(Some(slot));
    svc.lang
        .lookup_key(lang, key)
        .unwrap_or(english)
        .to_string()
}

pub(super) fn has_access(core: &ServerModHostCore, slot: u8, flags: AdminFlags) -> bool {
    core.services
        .lock()
        .admins
        .player_flags(slot)
        .contains(flags)
}

/// Shows a menu to `slot`. `owner`: the plugin with which it goes. A menu of the same thing stays
/// at its page.
pub(super) fn show(
    core: &mut ServerModHostCore,
    eng: &mut EngineApi<'_>,
    slot: u8,
    (kind, of, owner): (Kind, &str, &str),
    title: String,
    lines: Vec<Line>,
) {
    let old = core.classes.menus.open.remove(&slot);
    let page = old.as_ref().filter(|o| o.kind == kind && o.of == of);
    let page = page.map_or(0, |o| o.page);
    let spec = MenuCreateSpec {
        title,
        items: lines
            .into_iter()
            .map(|line| {
                let open = line.what.is_some();
                MenuItemSpec::selectable(line.label, line.what.unwrap_or_default(), open)
            })
            .collect(),
        per_page: PER_PAGE as u8,
        ..MenuCreateSpec::default()
    };
    let rendered = {
        let menus = &mut core.services.lock().menus;
        if let Some(old) = old {
            menus.destroy_menu(old.menu);
        }
        let menu = menus.create_menu(owner, PluginRuntimeKind::Host, 0, spec);
        let of = of.to_string();
        let open = Open {
            kind,
            menu,
            page,
            of,
        };
        core.classes.menus.open.insert(slot, open);
        menus.cover_with(slot, menu);
        menus.display(slot, menu, page, -1)
    };
    if let Some(rendered) = rendered {
        send_rendered_menu(eng, &rendered);
    }
}

/// A line of a player's chat. True when it is a command of a class.
pub(in crate::server_host) fn said(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    slot: u8,
    text: &str,
) -> bool {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let command = text.trim().to_ascii_lowercase();
    let known = core.classes.command_owner(&command).is_some();
    if known {
        let said = Event::Said { slot, command };
        core.classes.menus.waiting.push(said);
    }
    known
}

/// A key in the menu `menu`, which belongs to a class.
pub(in crate::server_host) fn chose(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    slot: u8,
    menu: u32,
    what: Option<(usize, &str)>,
) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let open = core.classes.menus.open.get_mut(&slot);
    if let Some(open) = open.filter(|open| open.menu == menu) {
        if let Some((line, _)) = what {
            open.page = (line / PER_PAGE) as u16;
        }
        let what = what.map(|(_, what)| what.to_string());
        let chose = Event::Chose { slot, what };
        core.classes.menus.waiting.push(chose);
    }
}

/// A line in the chat of `slot`.
pub(super) fn tell(eng: &mut EngineApi<'_>, slot: u8, text: &str) {
    let mut text = format!("\x01{text}");
    text.truncate(text.floor_char_boundary(MAX_SAY_BYTES));
    let msg = CsUserMsg::SayText {
        sender_id: slot + 1,
        text,
        params: Vec::new(),
    };
    if !eng.is_fake_client(slot) {
        let _ = eng.send_usermsg(MsgDest::One(slot), &msg);
    }
}

/// Does what was said and chosen since the last frame.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let waiting = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let menus = &mut core.classes.menus;
        let (gone, waiting) = (
            std::mem::take(&mut menus.gone),
            std::mem::take(&mut menus.waiting),
        );
        for menu in gone {
            core.services.lock().menus.destroy_menu(menu);
        }
        waiting
    };
    for event in waiting {
        let slot = event.slot();
        if !eng.is_client_active(slot) {
            continue;
        }
        let order = {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            answer(&mut core, game.as_deref(), eng, event)
        };
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let shown = core.services.lock().menus.player_menu_info(slot).is_some();
        drop(core);
        if shown {
            super::leave_menu_of_game(game.as_deref_mut(), eng, slot);
        }
        match order {
            // It calls the plugin, so nothing may be locked.
            Some(Deal::Item(order)) => shop::buy(core_arc, game.as_deref_mut(), eng, &order),
            Some(Deal::Skin(order)) => {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                skins::buy(&mut core, game.as_deref_mut(), eng, &order);
            }
            None => {}
        }
    }
}

/// What somebody wants to buy.
enum Deal {
    Item(shop::Order),
    Skin(skins::Order),
}

/// Opens menus and does what was chosen in them. What somebody wants to buy comes back.
fn answer(
    core: &mut ServerModHostCore,
    game: Option<&GameState>,
    eng: &mut EngineApi<'_>,
    event: Event,
) -> Option<Deal> {
    let (slot, what) = match event {
        Event::Buy(order) => return Some(Deal::Item(order)),
        Event::Said { slot, command } => {
            let classes = &core.classes;
            if classes.skins.owner_of(&command).is_some() {
                skins::open(core, game, eng, slot, &command, None);
            } else if classes.shops.owner_of(&command).is_some() {
                shop::open(core, game, eng, slot, &command);
            } else {
                player_class::open(core, game, eng, slot, &command);
            }
            return None;
        }
        Event::Chose { slot, what } => (slot, what),
    };
    let menus = &mut core.classes.menus;
    let open = menus.open.get(&slot)?;
    let (kind, of, menu) = (open.kind, open.of.clone(), open.menu);
    if what.is_none() || kind == Kind::Shop {
        menus.open.remove(&slot);
        core.services.lock().menus.destroy_menu(menu);
    }
    let what = what?;
    match kind {
        Kind::Skins => return skins::chose(core, game, eng, slot, &of, &what).map(Deal::Skin),
        Kind::Class => player_class::chose(core, game, eng, slot, &of, &what),
        Kind::Shop => return Some(Deal::Item(shop::Order::from_menu(&of, slot, &what))),
    }
    None
}
