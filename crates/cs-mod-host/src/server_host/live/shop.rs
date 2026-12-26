//! Shops: a menu of things with prices, and the functions of the plugin that hand them out.

use cs_mod_api::AdminFlags;
use cs_mod_api::Permission::Menus as MenuPermission;

use super::classes::{Plugins, player_value};
use super::data::Place;
use super::menus::{self, Event, Kind as Menu, Line, words};
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("shop_open", MenuPermission, Load, |c| c.shop_open()),
    ("shop_item", MenuPermission, Load, |c| c.shop_item()),
    ("shop_show", MenuPermission, Live, |c| c.shop_show()),
    ("shop_buy", MenuPermission, Live, |c| c.shop_buy()),
];

const MAX_ITEMS: usize = 200;
const MAX_PRICE: i64 = 1_000_000_000;

/// What players pay with: a field of PlayerData, the store before the name; `None` is the money of
/// the game.
pub(super) type Currency = Option<(String, String)>;

struct Item {
    name: String,
    price: i64,
    func: i32,
    /// How many of it one player may have in a round and on a map, 0 for any number.
    limits: [u32; 2],
    team: Option<Team>,
    access: AdminFlags,
    /// A class of the plugin that the player must have.
    class: Option<String>,
    /// How many each player has bought in this round and on this map.
    bought: BTreeMap<u8, [u32; 2]>,
}

struct Shop {
    mod_id: String,
    title: String,
    /// What players write in the chat, and the name of the shop.
    command: String,
    currency: Currency,
    /// The dead may buy, too.
    dead: bool,
    items: Vec<Item>,
}

impl Shop {
    fn pays(&self) -> (&str, &Currency) {
        (&self.mod_id, &self.currency)
    }
}

#[derive(Default)]
pub(in crate::server_host) struct Shops(Vec<Shop>);

impl Shops {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.0.retain(|s| s.mod_id != mod_id);
    }

    pub fn owner_of(&self, command: &str) -> Option<&str> {
        let shop = self.0.iter().find(|s| s.command == command);
        shop.map(|s| s.mod_id.as_str())
    }

    fn counts(&mut self) -> impl Iterator<Item = &mut BTreeMap<u8, [u32; 2]>> {
        let items = self.0.iter_mut().flat_map(|s| &mut s.items);
        items.map(|item| &mut item.bought)
    }

    pub fn client_left(&mut self, slot: u8) {
        self.counts().for_each(|bought| {
            bought.remove(&slot);
        });
    }

    pub fn map_end(&mut self) {
        self.counts().for_each(BTreeMap::clear);
    }

    pub fn round_start(&mut self) {
        let counts = self.counts().flat_map(BTreeMap::values_mut);
        counts.for_each(|[round, _]| *round = 0);
    }

    fn find(&mut self, command: &str) -> Option<&mut Shop> {
        self.0.iter_mut().find(|s| s.command == command)
    }

    fn count(&mut self, order: &Order, change: impl Fn(u32) -> u32) {
        let shop = self.find(&order.command);
        let item = shop.and_then(|s| s.items.iter_mut().find(|i| i.name == order.item));
        if let Some(item) = item {
            let bought = item.bought.entry(order.slot).or_default();
            *bought = bought.map(change);
        }
    }
}

/// Somebody wants something.
pub(super) struct Order {
    command: String,
    pub slot: u8,
    item: String,
}

impl Order {
    pub fn from_menu(command: &str, slot: u8, item: &str) -> Self {
        Self {
            command: command.to_string(),
            slot,
            item: item.to_string(),
        }
    }
}

pub(super) fn price_tag(currency: &Currency, price: i64) -> String {
    match currency {
        None => format!("${price}"),
        Some((_, field)) => format!("{price} {field}"),
    }
}

/// What the player has to pay with.
pub(super) fn purse(
    core: &ServerModHostCore,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    (mod_id, currency): (&str, &Currency),
    slot: u8,
) -> i64 {
    match currency {
        None => {
            let player = game.and_then(|g| g.players.get(usize::from(slot))?.as_ref());
            player.map_or(0, |p| p.money.into())
        }
        Some((store, field)) => {
            let place = Place::find(core, eng, mod_id, store, slot, field);
            match place.map(|place| place.read(core)) {
                Ok(LiveValue::Int(x)) => x,
                _ => 0,
            }
        }
    }
}

/// Why the player cannot have it now, in their language.
fn why_not(
    core: &ServerModHostCore,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    shop: &Shop,
    item: &Item,
    slot: u8,
) -> Option<String> {
    let player = game.and_then(|g| g.players.get(usize::from(slot))?.as_ref());
    let alive = game.is_some_and(|g| cs_hooks::is_player_alive(g, eng, slot));
    let bought = item.bought.get(&slot).copied().unwrap_or_default();
    if let Some(class) = &item.class
        && !core.classes.player_classes.is(slot, (&shop.mod_id, class))
    {
        let only = words(core, slot, "SHOP_ONLY_FOR", "only for");
        return Some(format!("{only} {class}"));
    }
    let full = |n: usize| item.limits[n] != 0 && bought[n] >= item.limits[n];
    let (key, english) = if item
        .team
        .is_some_and(|t| player.is_none_or(|p| p.team != t))
    {
        ("OTHER_TEAM", "not for your team")
    } else if !menus::has_access(core, slot, item.access) {
        ("NO_ACCESS", "you have no access")
    } else if !alive && !shop.dead {
        ("SHOP_DEAD", "only for the living")
    } else if full(1) {
        ("SHOP_MAP_LIMIT", "no more on this map")
    } else if full(0) {
        ("SHOP_ROUND_LIMIT", "no more in this round")
    } else if purse(core, game, eng, shop.pays(), slot) < item.price {
        ("SHOP_TOO_DEAR", "too expensive")
    } else {
        return None;
    };
    Some(words(core, slot, key, english))
}

/// Shows the shop to a player.
pub(super) fn open(
    core: &mut ServerModHostCore,
    game: Option<&GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
    command: &str,
) {
    let Some(shop) = core.classes.shops.0.iter().find(|s| s.command == command) else {
        return;
    };
    let line = |item: &Item| {
        let price = price_tag(&shop.currency, item.price);
        match why_not(core, game, eng, shop, item, slot) {
            None => Line::new(format!("{} \\y{price}", item.name), item.name.clone()),
            Some(why) => Line::grey(format!("{} {price} ({why})", item.name)),
        }
    };
    let lines: Vec<Line> = shop.items.iter().map(line).collect();
    let have = price_tag(&shop.currency, purse(core, game, eng, shop.pays(), slot));
    let title = format!("{} \\w{have}", shop.title);
    let owner = shop.mod_id.clone();
    menus::show(core, eng, slot, (Menu::Shop, command, &owner), title, lines);
}

/// Takes `amount`, or gives it when it is less than nothing. After an error nothing is paid.
pub(super) fn pay(
    core: &mut ServerModHostCore,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    (mod_id, currency): (&str, &Currency),
    slot: u8,
    amount: i64,
) -> Result<(), String> {
    let Some((store, field)) = currency else {
        if let Some(game) = game
            && amount != 0
        {
            cs_hooks::add_player_money(game, eng, slot, -amount as i32, true);
        }
        return Ok(());
    };
    let place = Place::find(core, eng, mod_id, store, slot, field)?;
    let LiveValue::Int(have) = place.read(core) else {
        return Err(format!("`{field}` is no whole number"));
    };
    place.write(core, eng, &have.saturating_sub(amount).into())
}

/// Sells the item: takes the price, calls the function of the plugin, and gives the price back
/// when that says no.
pub(super) fn buy(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    order: &Order,
) {
    let slot = order.slot;
    let found = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let shops = &core.classes.shops.0;
        let Some(shop) = shops.iter().find(|s| s.command == order.command) else {
            return;
        };
        let Some(item) = shop.items.iter().find(|i| i.name == order.item) else {
            return;
        };
        let found = (
            shop.mod_id.clone(),
            shop.currency.clone(),
            item.func,
            item.price,
        );
        if let Some(why) = why_not(&core, game.as_deref(), eng, shop, item, slot) {
            drop(core);
            menus::tell(eng, slot, &format!("{}: {why}", order.item));
            return;
        }
        let purse = (found.0.as_str(), &found.1);
        if let Err(why) = pay(&mut core, game.as_deref_mut(), eng, purse, slot, found.3) {
            warn!("[{}] a price was not paid: {why}", found.0);
            let why = words(&core, slot, "SHOP_REFUSED", "not now, you keep your money");
            drop(core);
            menus::tell(eng, slot, &format!("{}: {why}", order.item));
            return;
        }
        core.classes.shops.count(order, |n| n + 1);
        found
    };
    let (mod_id, currency, func, price) = found;
    // Nothing: the function has failed, which is a no, too.
    let answer = Plugins::new(core_arc, game.as_deref_mut(), eng).call(
        &mod_id,
        func,
        false,
        &[player_value(slot)],
    );
    let no = matches!(&answer, None | Some(LiveValue::Int(0) | LiveValue::Text(_)));
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    if no && let Err(why) = pay(&mut core, game, eng, (&mod_id, &currency), slot, -price) {
        warn!("[{mod_id}] a price was not given back: {why}");
    }
    let text = match answer {
        Some(LiveValue::Text(why)) => why,
        _ if no => {
            let why = words(&core, slot, "SHOP_REFUSED", "not now, you keep your money");
            format!("{}: {why}", order.item)
        }
        _ => {
            let got = words(&core, slot, "SHOP_BOUGHT", "You bought");
            format!("{got}: {}", order.item)
        }
    };
    if no {
        core.classes.shops.count(order, |n| n.saturating_sub(1));
    }
    drop(core);
    menus::tell(eng, slot, &text);
}

impl Call<'_, '_> {
    /// A number of times, 0 when it is left out.
    fn times(&self, at: usize) -> Result<u32, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(0),
            _ => u32::try_from(self.int(at)?).map_err(|_| self.wrong(at, "0 or more")),
        }
    }

    /// A price, 0 when it is left out.
    pub(super) fn price(&self, at: usize) -> Result<i64, LiveError> {
        let price = match self.arg(at) {
            LiveValue::None => 0,
            _ => self.int(at)?,
        };
        match (0..=MAX_PRICE).contains(&price) {
            true => Ok(price),
            false => Err(self.wrong(at, "a price from 0 to 1000000000")),
        }
    }

    /// A list of the name of the data (or nothing) and the field; nothing is the money of the game.
    pub(super) fn currency(&self, at: usize) -> Result<Currency, LiveError> {
        let currency = match self.arg(at) {
            LiveValue::None => None,
            LiveValue::List(parts) => {
                let (name, field) = match parts.as_slice() {
                    [LiveValue::List(name), field] => (name.first(), field),
                    [name, field] => (Some(name), field),
                    _ => return Err(self.wrong(at, "the data and the name of a field")),
                };
                let store = data::store(self.mod_id, name.unwrap_or(&LiveValue::None));
                let LiveValue::Text(field) = field else {
                    return Err(self.wrong(at, "the data and the name of a field"));
                };
                Some((store.map_err(LiveError::value)?, field.clone()))
            }
            _ => return Err(self.wrong(at, "the data and the name of a field")),
        };
        if let Some((store, field)) = &currency {
            let default = self.classes(|c| c.data.default(self.mod_id, store, field));
            if !matches!(default.map_err(LiveError::value)?, LiveValue::Int(_)) {
                let why = format!("`{field}` must be a whole number to pay with it");
                return Err(LiveError::value(why));
            }
        }
        Ok(currency)
    }

    /// `title, command, currency, dead`
    fn shop_open(&mut self) -> Answer {
        let (title, command) = (self.text(0)?, self.command(1)?);
        let shop = Shop {
            mod_id: self.mod_id.to_string(),
            title,
            command: command.clone(),
            currency: self.currency(2)?,
            dead: self.yes(3)?,
            items: Vec::new(),
        };
        self.classes(|classes| {
            classes.free_command(&command)?;
            classes.shops.0.push(shop);
            Ok(LiveValue::None)
        })
    }

    /// `command, name, price, func, per_round, per_map, team, access, class`
    fn shop_item(&mut self) -> Answer {
        let (command, name) = (self.command(0)?, self.text(1)?);
        if name.is_empty() || name.len() > 48 {
            return Err(self.wrong(1, "a name of 1 to 48 bytes"));
        }
        let class = match self.arg(8) {
            LiveValue::None => None,
            _ => Some(self.text(8)?),
        };
        if let Some(class) = &class
            && !self.classes(|c| c.player_classes.exists((self.mod_id, class)))
        {
            return Err(LiveError::value(format!(
                "this plugin has no class `{class}`"
            )));
        }
        let item = Item {
            name: name.clone(),
            price: self.price(2)?,
            func: self.func(3)?,
            limits: [self.times(4)?, self.times(5)?],
            team: self.team(6)?,
            access: self.access(7)?,
            class,
            bought: BTreeMap::new(),
        };
        let func = item.func;
        self.own_shop(&command, |shop| {
            if shop.items.iter().any(|i| i.name == name) || shop.items.len() >= MAX_ITEMS {
                return Err(LiveError::value(format!(
                    "the shop {command} has an item `{name}` already, or {MAX_ITEMS} others"
                )));
            }
            shop.items.push(item);
            Ok(func.into())
        })
    }

    fn own_shop<R>(
        &self,
        command: &str,
        f: impl FnOnce(&mut Shop) -> Result<R, LiveError>,
    ) -> Result<R, LiveError> {
        self.classes(|classes| {
            let shop = classes.shops.find(command);
            match shop.filter(|s| s.mod_id == self.mod_id) {
                Some(shop) => f(shop),
                None => Err(LiveError::value(format!(
                    "this plugin has no shop with the command {command}"
                ))),
            }
        })
    }

    /// `command, player`: opens the menu, with the next frame.
    fn shop_show(&mut self) -> Answer {
        let (command, slot) = (self.command(0)?, self.player(1)?);
        self.own_shop(&command, |_| Ok(()))?;
        self.classes(|c| c.menus.waiting.push(Event::Said { slot, command }));
        Ok(LiveValue::None)
    }

    /// `command, player, name`: as if the player had chosen it, with the next frame.
    fn shop_buy(&mut self) -> Answer {
        let (command, slot, item) = (self.command(0)?, self.player(1)?, self.text(2)?);
        self.own_shop(&command, |shop| {
            match shop.items.iter().any(|i| i.name == item) {
                true => Ok(()),
                false => Err(LiveError::value(format!("there is no item `{item}`"))),
            }
        })?;
        let order = Order {
            command,
            slot,
            item,
        };
        self.classes(|c| c.menus.waiting.push(Event::Buy(order)));
        Ok(LiveValue::None)
    }
}
