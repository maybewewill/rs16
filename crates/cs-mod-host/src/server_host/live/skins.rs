//! Skins: models of players and of weapons in their hands. Each player chooses their own in a
//! menu, and the choice is kept as the values of `PlayerData` are.

use cs_game::weapons::{WeaponId, item_info};
use cs_mod_api::AdminFlags;
use cs_mod_api::Permission::Entities;

use crate::own_models;

use super::classes::Classes;
use super::data::{self, Place};
use super::menus::{self, Event, Kind as Menu, Line, words};
use super::shop::{self, Currency};
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("skins_open", Entities, Load, |c| c.skins_open()),
    ("skins_add", Entities, Load, |c| c.skins_add()),
    ("skins_give", Entities, Live, |c| c.skins_give()),
    ("skins_take", Entities, Live, |c| c.skins_take()),
    ("skins_owns", Entities, Live, |c| c.skins_owns()),
    ("skins_show", Entities, Live, |c| c.skins_show()),
    ("skins_choose", Entities, Live, |c| c.skins_choose()),
    ("skins_chosen", Entities, Live, |c| c.skins_chosen()),
];

/// What the skins of a player's own model are kept under; those of weapons by their names.
const PLAYER: &str = "player";
/// From this many models on there is a warning: a map cannot have more than 511.
const MANY_MODELS: usize = 450;

#[derive(Clone)]
struct Skin {
    name: String,
    /// `player`, or the name of the weapon as in `weapon_ak47`.
    kind: String,
    /// The folder in `models/player`.
    model: String,
    /// The model in the hands as the player sees it, and as the others see it; empty for the
    /// usual one.
    view: String,
    hand: String,
    /// The model of the weapon on the ground.
    world: String,
    team: Option<Team>,
    access: AdminFlags,
    sale: Sale,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sale {
    /// Everybody has it.
    Free,
    /// Who has paid this once has it for good.
    Price(i64),
    /// Who gets it from the plugin has it.
    Prize,
}

/// The skins behind one command.
struct Rack {
    mod_id: String,
    title: String,
    command: String,
    currency: Currency,
    skins: Vec<Skin>,
}

/// Somebody has chosen a skin that is not theirs yet.
pub(super) struct Order {
    command: String,
    slot: u8,
    kind: String,
    name: String,
}

#[derive(Default)]
pub(in crate::server_host) struct Skins(Vec<Rack>);

impl Skins {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.0.retain(|r| r.mod_id != mod_id);
    }

    pub fn owner_of(&self, command: &str) -> Option<&str> {
        let rack = self.0.iter().find(|r| r.command == command);
        rack.map(|r| r.mod_id.as_str())
    }

    pub fn in_use(&self) -> bool {
        !self.0.is_empty()
    }
}

fn field(kind: &str) -> String {
    format!("skin_{kind}")
}

/// The places where it is kept that a player has the skin: by its name, and by its files. So it is
/// still theirs when the plugin gives it another name or new files, and a skin that is not in the
/// plugin any more can be asked for by its name.
fn marks(
    core: &ServerModHostCore,
    eng: &EngineApi<'_>,
    (mod_id, slot): (&str, u8),
    (kind, name): (&str, &str),
    skin: Option<&Skin>,
) -> Vec<Place> {
    let mut fields = vec![format!("own_{kind}_{name}")];
    if let Some(s) = skin {
        let files = [&*s.model, &*s.view, &*s.hand, &*s.world].join("|");
        fields.push(format!("files_{kind}_{:08x}", data::hash(&files)));
    }
    let store = data::store(mod_id, &LiveValue::None).unwrap_or_default();
    let place = |field: &String| Place::of(core, eng, &store, slot, field, LiveValue::Int(0));
    fields.iter().map(place).collect()
}

fn marked(core: &ServerModHostCore, marks: &[Place]) -> bool {
    marks.iter().any(|m| m.read(core) != LiveValue::Int(0))
}

/// Writes all marks, or none of them when one cannot be written.
fn mark(
    core: &mut ServerModHostCore,
    eng: &EngineApi<'_>,
    marks: &[Place],
    has: bool,
) -> Result<(), String> {
    let before: Vec<LiveValue> = marks.iter().map(|m| m.read(core)).collect();
    let wrote: Result<Vec<()>, String> = marks
        .iter()
        .map(|m| m.write(core, eng, &i64::from(has).into()))
        .collect();
    if wrote.is_err() {
        for (mark, old) in marks.iter().zip(&before) {
            let _ = mark.write(core, eng, old);
        }
    }
    wrote.map(|_| ())
}

fn owns(
    core: &ServerModHostCore,
    eng: &EngineApi<'_>,
    mod_id: &str,
    skin: &Skin,
    slot: u8,
) -> bool {
    let which = (skin.kind.as_str(), skin.name.as_str());
    skin.sale == Sale::Free || marked(core, &marks(core, eng, (mod_id, slot), which, Some(skin)))
}

/// Why the player can neither have the skin nor buy it now.
fn closed(
    core: &ServerModHostCore,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    (rack, skin): (&Rack, &Skin),
    slot: u8,
) -> Option<String> {
    if let Some(why) = why_not(core, team_of(game, slot), skin, slot) {
        return Some(why);
    }
    let purse = || shop::purse(core, game, eng, (&rack.mod_id, &rack.currency), slot);
    let (key, english) = match skin.sale {
        _ if owns(core, eng, &rack.mod_id, skin, slot) => return None,
        Sale::Prize => ("SKINS_PRIZE", "a prize, not for sale"),
        Sale::Price(price) if purse() < price => ("SHOP_TOO_DEAR", "too expensive"),
        _ => return None,
    };
    Some(words(core, slot, key, english))
}

/// The file of a player model.
/// What the player chose, whether they may have it now or not.
fn chosen(
    core: &ServerModHostCore,
    eng: &EngineApi<'_>,
    mod_id: &str,
    kind: &str,
    slot: u8,
) -> Option<String> {
    let store = data::store(mod_id, &LiveValue::None).ok()?;
    let place = Place::find(core, eng, mod_id, &store, slot, &field(kind)).ok()?;
    match place.read(core) {
        LiveValue::Text(name) if !name.is_empty() => Some(name),
        _ => None,
    }
}

/// Why the player cannot have it.
fn why_not(core: &ServerModHostCore, team: Option<Team>, skin: &Skin, slot: u8) -> Option<String> {
    let (key, english) = if skin.team.is_some_and(|t| team != Some(t)) {
        ("OTHER_TEAM", "not for your team")
    } else if !menus::has_access(core, slot, skin.access) {
        ("NO_ACCESS", "you have no access")
    } else {
        return None;
    };
    Some(words(core, slot, key, english))
}

fn team_of(game: Option<&GameState>, slot: u8) -> Option<Team> {
    Some(game?.players.get(usize::from(slot))?.as_ref()?.team)
}

/// The skin of this kind that the player wears now.
fn worn<'a>(
    core: &'a ServerModHostCore,
    game: &GameState,
    eng: &EngineApi<'_>,
    kind: &str,
    slot: u8,
) -> Option<&'a Skin> {
    let team = team_of(Some(game), slot);
    core.classes.skins.0.iter().find_map(|rack| {
        if !rack.skins.iter().any(|s| s.kind == kind) {
            return None;
        }
        let name = chosen(core, eng, &rack.mod_id, kind, slot)?;
        let mut skins = rack.skins.iter();
        let skin = skins.find(|s| s.kind == kind && s.name == name)?;
        let can = why_not(core, team, skin, slot).is_none();
        (can && owns(core, eng, &rack.mod_id, skin, slot)).then_some(skin)
    })
}

/// The player model that `slot` chose. A plugin that came in the middle of a map has its files
/// only with the next one.
pub(super) fn model_of(
    core: &ServerModHostCore,
    game: &GameState,
    eng: &EngineApi<'_>,
    slot: u8,
) -> Option<String> {
    let skin = worn(core, game, eng, PLAYER, slot)?;
    eng.model_index(&own_models::player_file(&skin.model))?;
    Some(skin.model.clone())
}

/// The number of a model on this map. The empty name would be number 0.
pub(super) fn there(eng: &EngineApi<'_>, model: &str) -> Option<u16> {
    eng.model_index(model).filter(|i| *i != 0)
}

/// The two models in the hands that `slot` chose for a weapon.
pub(super) fn weapon_of(
    core: &ServerModHostCore,
    game: &GameState,
    eng: &EngineApi<'_>,
    slot: u8,
    weapon: &str,
) -> (Option<u16>, Option<u16>) {
    match worn(core, game, eng, weapon, slot) {
        Some(skin) => (there(eng, &skin.view), there(eng, &skin.hand)),
        None => (None, None),
    }
}

/// The model on the ground that the one who drops the weapon chose.
pub(super) fn dropped_of(
    core: &ServerModHostCore,
    game: &GameState,
    eng: &EngineApi<'_>,
    slot: u8,
    weapon: &str,
) -> Option<String> {
    let skin = worn(core, game, eng, weapon, slot)?;
    there(eng, &skin.world)?;
    Some(skin.world.clone())
}

/// The name of a weapon without `weapon_`.
pub(super) fn weapon_name(id: WeaponId) -> Option<&'static str> {
    item_info(id)?.name.strip_prefix("weapon_")
}

/// The number of the weapon with this name, with or without `weapon_`.
pub(super) fn weapon_id(name: &str) -> Option<u8> {
    let name = name.to_lowercase();
    let name = name.strip_prefix("weapon_").unwrap_or(&name);
    let mut all = (1..=30).filter_map(WeaponId::from_i32);
    let id = all.find(|id| weapon_name(*id) == Some(name))?;
    Some(id as i32 as u8)
}

/// Shows the menu: of one kind, or the list of kinds when there are several.
pub(super) fn open(
    core: &mut ServerModHostCore,
    game: Option<&GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
    command: &str,
    kind: Option<&str>,
) {
    let mut racks = core.classes.skins.0.iter();
    let Some(rack) = racks.find(|r| r.command == command) else {
        return;
    };
    let mut kinds: Vec<&str> = Vec::new();
    for skin in &rack.skins {
        if !kinds.contains(&skin.kind.as_str()) {
            kinds.push(&skin.kind);
        }
    }
    let usual = words(core, slot, "SKINS_USUAL", "Usual");
    let of_kind = |kind: &str| match kind {
        PLAYER => words(core, slot, "SKINS_PLAYER", "Player model"),
        weapon => weapon.to_uppercase(),
    };
    let now = |kind: &str| chosen(core, eng, &rack.mod_id, kind, slot);
    let kind = kind.or(match kinds[..] {
        [only] => Some(only),
        _ => None,
    });
    let owner = rack.mod_id.clone();
    let (title, of, lines) = match kind {
        None => {
            let line = |kind: &&str| {
                let now = now(kind).unwrap_or_else(|| usual.clone());
                let label = format!("{} \\y{now}", of_kind(kind));
                Line::new(label, format!("kind {kind}"))
            };
            let lines: Vec<Line> = kinds.iter().map(line).collect();
            (rack.title.clone(), command.to_string(), lines)
        }
        Some(kind) => {
            let now = now(kind);
            let mark = |is: bool| if is { " \\r*" } else { "" };
            let first = format!("{usual}{}", mark(now.is_none()));
            let mut lines = vec![Line::new(first, "skin ")];
            let mut sells = false;
            for skin in rack.skins.iter().filter(|s| s.kind == kind) {
                let is = now.as_deref() == Some(skin.name.as_str());
                let label = format!("{}{}", skin.name, mark(is));
                let price = match skin.sale {
                    Sale::Price(price) if !owns(core, eng, &rack.mod_id, skin, slot) => {
                        sells = true;
                        Some(shop::price_tag(&rack.currency, price))
                    }
                    _ => None,
                };
                lines.push(match (closed(core, game, eng, (rack, skin), slot), price) {
                    (None, None) => Line::new(label, format!("skin {}", skin.name)),
                    (None, Some(price)) => {
                        Line::new(format!("{label} \\y{price}"), format!("skin {}", skin.name))
                    }
                    (Some(why), None) => Line::grey(format!("{label} ({why})")),
                    (Some(why), Some(price)) => Line::grey(format!("{label} {price} ({why})")),
                });
            }
            if kinds.len() > 1 {
                let back = words(core, slot, "MENU_BACK", "Back to the list");
                lines.push(Line::new(back, "back"));
            }
            let mut title = format!("{}: {}", rack.title, of_kind(kind));
            if sells {
                let purse = shop::purse(core, game, eng, (&rack.mod_id, &rack.currency), slot);
                title += &format!(" \\w{}", shop::price_tag(&rack.currency, purse));
            }
            (title, format!("{command} {kind}"), lines)
        }
    };
    menus::show(core, eng, slot, (Menu::Skins, &of, &owner), title, lines);
}

/// A line of the menu. `of`: the command, and the kind when one is open. What the player has to
/// pay for comes back.
pub(super) fn chose(
    core: &mut ServerModHostCore,
    game: Option<&GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
    of: &str,
    what: &str,
) -> Option<Order> {
    let (command, kind) = match of.split_once(' ') {
        Some((command, kind)) => (command, Some(kind)),
        None => (of, None),
    };
    let kind = match (what.strip_prefix("kind "), what.strip_prefix("skin "), kind) {
        (Some(kind), ..) => Some(kind),
        (_, Some(name), Some(kind)) => {
            let rack = core.classes.skins.0.iter().find(|r| r.command == command)?;
            let skin = rack.find(kind, name);
            if skin.is_some_and(|skin| !owns(core, eng, &rack.mod_id, skin, slot)) {
                return Some(Order {
                    command: command.to_string(),
                    slot,
                    kind: kind.to_string(),
                    name: name.to_string(),
                });
            }
            let mod_id = rack.mod_id.clone();
            if let Err(why) = put_on(core, eng, &mod_id, slot, kind, name) {
                warn!("[{mod_id}] a skin was not chosen: {why}");
            }
            // The menu stays open to look at the others.
            Some(kind)
        }
        _ => None,
    };
    open(core, game, eng, slot, command, kind);
    None
}

/// Sells a skin and puts it on. The money goes and the skin comes in one step, or neither does.
pub(super) fn buy(
    core: &mut ServerModHostCore,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    order: &Order,
) {
    let (slot, kind, name) = (order.slot, order.kind.as_str(), order.name.as_str());
    let mut racks = core.classes.skins.0.iter();
    let Some(rack) = racks.find(|r| r.command == order.command) else {
        return;
    };
    let Some(skin) = rack.find(kind, name) else {
        return;
    };
    let mod_id = rack.mod_id.clone();
    let mut said = closed(core, game.as_deref(), eng, (rack, skin), slot);
    if said.is_none()
        && let Sale::Price(price) = skin.sale
        && !owns(core, eng, &mod_id, skin, slot)
    {
        let currency = rack.currency.clone();
        let marks = marks(core, eng, (&mod_id, slot), (kind, name), Some(skin));
        let sold = mark(core, eng, &marks, true).and_then(|()| {
            let purse = (mod_id.as_str(), &currency);
            shop::pay(core, game.as_deref_mut(), eng, purse, slot, price)
                .inspect_err(|_| drop(mark(core, eng, &marks, false)))
        });
        if let Err(why) = sold {
            warn!("[{mod_id}] a skin was not sold: {why}");
            let english = "not now, you keep your money";
            said = Some(words(core, slot, "SHOP_REFUSED", english));
        }
    }
    let text = match said {
        Some(why) => format!("{name}: {why}"),
        None => {
            if let Err(why) = put_on(core, eng, &mod_id, slot, kind, name) {
                warn!("[{mod_id}] a skin was not chosen: {why}");
            }
            let got = words(core, slot, "SHOP_BOUGHT", "You bought");
            format!("{got}: {name}")
        }
    };
    menus::tell(eng, slot, &text);
    open(core, game.as_deref(), eng, slot, &order.command, Some(kind));
}

/// Keeps the choice; the look changes with this frame.
fn put_on(
    core: &mut ServerModHostCore,
    eng: &EngineApi<'_>,
    mod_id: &str,
    slot: u8,
    kind: &str,
    name: &str,
) -> Result<(), String> {
    let store = data::store(mod_id, &LiveValue::None)?;
    let place = Place::find(core, eng, mod_id, &store, slot, &field(kind))?;
    place.write(core, eng, &name.into())?;
    core.classes.looks.changed(slot);
    Ok(())
}

impl Rack {
    fn find(&self, kind: &str, name: &str) -> Option<&Skin> {
        self.skins.iter().find(|s| s.kind == kind && s.name == name)
    }
}

impl Call<'_, '_> {
    /// `command, title, currency`
    fn skins_open(&mut self) -> Answer {
        let (command, title) = (self.command(0)?, self.text(1)?);
        let currency = self.currency(2)?;
        self.classes(|classes| {
            classes.free_command(&command)?;
            classes.skins.0.push(Rack {
                mod_id: self.mod_id.to_string(),
                title,
                command,
                currency,
                skins: Vec::new(),
            });
            Ok(LiveValue::None)
        })
    }

    fn rack<R>(&self, f: impl FnOnce(&mut Classes, usize) -> R) -> Result<R, LiveError> {
        let command = self.command(0)?;
        self.classes(|classes| {
            let own = |r: &Rack| r.command == command && r.mod_id == self.mod_id;
            match classes.skins.0.iter().position(own) {
                Some(at) => Ok(f(classes, at)),
                None => Err(LiveError::value(format!(
                    "this plugin has no skins with the command {command}"
                ))),
            }
        })
    }

    /// `player`, or a weapon with or without `weapon_`; the player when it is left out.
    fn skin_kind(&self, at: usize) -> Result<String, LiveError> {
        if *self.arg(at) == LiveValue::None {
            return Ok(PLAYER.to_string());
        }
        let name = self.text(at)?.to_lowercase();
        let name = name.strip_prefix("weapon_").unwrap_or(&name);
        match name == PLAYER || weapon_id(name).is_some() {
            true => Ok(name.to_string()),
            false => Err(self.wrong(at, &format!("a weapon, like \"ak47\", not `{name}`"))),
        }
    }

    /// A model of the server, or an empty text when it is left out.
    pub(super) fn model_file(&self, at: usize) -> Result<String, LiveError> {
        if *self.arg(at) == LiveValue::None {
            return Ok(String::new());
        }
        let file = self.text(at)?;
        match file.starts_with("models/") && file.ends_with(".mdl") {
            true => Ok(file),
            false => Err(self.wrong(at, "a file like models/v_gold_ak47.mdl")),
        }
    }

    /// The folder of a model in `models/player`, or an empty text when it is left out.
    pub(super) fn player_model(&self, at: usize) -> Result<String, LiveError> {
        if *self.arg(at) == LiveValue::None {
            return Ok(String::new());
        }
        let name = self.text(at)?;
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"_-".contains(&b);
        // `models/player/NAME/NAME.mdl` has at most 63 bytes.
        match (1..=22).contains(&name.len()) && name.bytes().all(plain) {
            true => Ok(own_models::folder(self.eng, &name).to_string()),
            false => Err(self.wrong(at, "the name of a folder in models/player, like \"arctic\"")),
        }
    }

    /// Lets the clients have these models, on every map from now on. An error when the server
    /// does not have one of them.
    pub(super) fn want_models(&mut self, files: &[String]) -> Result<(), LiveError> {
        let files: Vec<&String> = files.iter().filter(|f| !f.is_empty()).collect();
        if let Some(missing) = files.iter().find(|f| self.eng.file_missing(f)) {
            return Err(LiveError::value(format!(
                "the server has no file {missing}: put it there, or take it out of the plugin"
            )));
        }
        let trial = self.classes(|c| c.trial);
        for name in files {
            if name.len() > 63 {
                return Err(LiveError::value(format!(
                    "the players do not take a file with so long a name: {name}"
                )));
            }
            let file = PluginFile::Model(name.clone());
            if trial {
                continue;
            }
            if self.eng.model_index(name).is_none() {
                cs_hooks::precache_plugin_file(self.eng, self.mod_id, &file);
            }
            let wanted = (self.mod_id.to_string(), file);
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if !core.init_files.contains(&wanted) {
                core.init_files.push(wanted);
            }
        }
        let all = 1..cs_engine::MAX_MODELS as u16;
        let count = all
            .take_while(|i| self.eng.model_name(*i).is_some())
            .count();
        if count >= MANY_MODELS {
            warn!(
                "[{}] this map has {count} models now; more than {} are not possible",
                self.mod_id,
                cs_engine::MAX_MODELS - 1
            );
        }
        Ok(())
    }

    /// `command, name, model, weapon, view, hand, world, team, access`
    fn skins_add(&mut self) -> Answer {
        let name = self.text(1)?;
        if name.is_empty() || name.len() > 48 {
            return Err(self.wrong(1, "a name of 1 to 48 bytes"));
        }
        let sale = match (self.price(9)?, self.yes(10)?) {
            (0, false) => Sale::Free,
            (0, true) => Sale::Prize,
            (price, false) => Sale::Price(price),
            _ => return Err(self.wrong(10, "a skin with a price or a prize, not both")),
        };
        let skin = Skin {
            name: name.clone(),
            kind: self.skin_kind(3)?,
            model: self.player_model(2)?,
            view: self.model_file(4)?,
            hand: self.model_file(5)?,
            world: self.model_file(6)?,
            team: self.team(7)?,
            access: self.access(8)?,
            sale,
        };
        let of_player = skin.kind == PLAYER;
        let of_weapon = [&skin.view, &skin.hand, &skin.world]
            .iter()
            .any(|m| !m.is_empty());
        if of_player == skin.model.is_empty() || of_player == of_weapon {
            return Err(LiveError::value(format!(
                "the skin `{name}` needs a player model, or a weapon with a `view`, `hand` or \
                 `world` model"
            )));
        }
        let kind = skin.kind.clone();
        let twice = self.rack(|classes, at| {
            let skins = &classes.skins.0[at].skins;
            skins.iter().any(|s| s.name == name && s.kind == kind)
        })?;
        if twice {
            let why = format!("there is a skin `{name}` already");
            return Err(LiveError::value(why));
        }
        let files = match of_player {
            true => vec![own_models::player_file(&skin.model)],
            false => vec![skin.view.clone(), skin.hand.clone(), skin.world.clone()],
        };
        self.want_models(&files)?;
        let store = data::store(self.mod_id, &LiveValue::None).map_err(LiveError::value)?;
        self.rack(|classes, at| {
            let fields = [(field(&kind), LiveValue::from(""))].into();
            classes.data.open(self.mod_id, &store, fields)?;
            classes.skins.0[at].skins.push(skin);
            classes.looks.all_changed();
            Ok(LiveValue::None)
        })?
        .map_err(|why: String| LiveError::value(why))
    }

    /// `command, player`: opens the menu, with the next frame.
    fn skins_show(&mut self) -> Answer {
        let slot = self.player(1)?;
        self.rack(|classes, at| {
            let command = classes.skins.0[at].command.clone();
            let said = Event::Said { slot, command };
            classes.menus.waiting.push(said);
        })?;
        Ok(LiveValue::None)
    }

    /// `command, player, name, weapon`: without a name the usual one. Team and access are asked
    /// for when the skin is shown, not here.
    fn skins_choose(&mut self) -> Answer {
        let (slot, kind) = (self.player(1)?, self.skin_kind(3)?);
        let name = match self.arg(2) {
            LiveValue::None => String::new(),
            _ => self.text(2)?,
        };
        let skin = self.skin(&kind, &name)?;
        if skin.is_none() && !name.is_empty() {
            return Err(LiveError::value(format!("there is no skin `{name}`")));
        }
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        if skin.is_some_and(|skin| !owns(&core, self.eng, self.mod_id, &skin, slot)) {
            let why = format!("the player does not have the skin `{name}`: give it to them first");
            return Err(LiveError::value(why));
        }
        put_on(&mut core, self.eng, self.mod_id, slot, &kind, &name).map_err(LiveError::value)?;
        Ok(LiveValue::None)
    }

    /// The skin with this name in the rack of the call.
    fn skin(&self, kind: &str, name: &str) -> Result<Option<Skin>, LiveError> {
        self.rack(|classes, at| classes.skins.0[at].find(kind, name).cloned())
    }

    /// `command, player, name, weapon`: whether they did not have it before.
    fn skins_give(&mut self) -> Answer {
        let (slot, name, kind) = (self.player(1)?, self.text(2)?, self.skin_kind(3)?);
        let Some(skin) = self.skin(&kind, &name)? else {
            return Err(LiveError::value(format!("there is no skin `{name}`")));
        };
        self.mark_skin(slot, (&kind, &name), Some(&skin), true)
    }

    /// `command, player, name, weapon`: whether they had it. Also for a skin that the plugin had
    /// once.
    fn skins_take(&mut self) -> Answer {
        let (slot, name, kind) = (self.player(1)?, self.text(2)?, self.skin_kind(3)?);
        let skin = self.skin(&kind, &name)?;
        let had = self.mark_skin(slot, (&kind, &name), skin.as_ref(), false)?;
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let lost = skin.is_some_and(|skin| skin.sale != Sale::Free);
        if lost && chosen(&core, self.eng, self.mod_id, &kind, slot) == Some(name) {
            put_on(&mut core, self.eng, self.mod_id, slot, &kind, "").map_err(LiveError::value)?;
        }
        Ok(had)
    }

    fn mark_skin(
        &mut self,
        slot: u8,
        which: (&str, &str),
        skin: Option<&Skin>,
        has: bool,
    ) -> Answer {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let marks = marks(&core, self.eng, (self.mod_id, slot), which, skin);
        let changes = marked(&core, &marks) != has;
        if changes {
            mark(&mut core, self.eng, &marks, has).map_err(LiveError::value)?;
        }
        Ok(changes.into())
    }

    /// `command, player, name, weapon`
    fn skins_owns(&mut self) -> Answer {
        let (slot, name, kind) = (self.player(1)?, self.text(2)?, self.skin_kind(3)?);
        let skin = self.skin(&kind, &name)?;
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let marks = marks(
            &core,
            self.eng,
            (self.mod_id, slot),
            (&kind, &name),
            skin.as_ref(),
        );
        let free = skin.is_some_and(|skin| skin.sale == Sale::Free);
        Ok((free || marked(&core, &marks)).into())
    }

    /// `command, player, weapon`: the name, or nothing for the usual one.
    fn skins_chosen(&mut self) -> Answer {
        let (slot, kind) = (self.player(1)?, self.skin_kind(2)?);
        self.rack(|_, _| ())?;
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let name = chosen(&core, self.eng, self.mod_id, &kind, slot);
        Ok(name.map_or(LiveValue::None, LiveValue::Text))
    }
}
