//! Classes of players, zombies for instance: how much they can take, how fast they are, what they
//! look like and carry, and what they can do.

use cs_engine::walk_game::buttons;
use cs_game::weapons::WeaponId;
use cs_mod_api::Permission::Entities;
use cs_mod_api::{AdminFlags, ArmorKind};

use super::classes::{Plugins, lock, player_value};
use super::menus::{self, Kind as Menu, Line, words};
use super::*;
use crate::own_models;

pub(super) const FUNCTIONS: &[Function] = &[
    ("class_open", Entities, Load, |c| c.class_open()),
    ("class_begin", Entities, Load, |c| c.class_func(On::Begin)),
    ("class_end", Entities, Load, |c| c.class_func(On::End)),
    ("class_spawn", Entities, Load, |c| c.class_func(On::Spawn)),
    ("class_ability", Entities, Load, |c| c.class_ability()),
    ("class_set", Entities, Live, |c| c.class_set()),
    ("class_remove", Entities, Live, |c| c.class_remove()),
    ("class_has", Entities, Live, |c| c.class_has()),
    ("class_players", Entities, Live, |c| c.class_players()),
    ("class_show", Entities, Live, |c| c.class_show()),
    ("player_leap", Entities, Live, |c| c.player_leap()),
];

/// `kRenderFxGlowShell`, and how thick it is.
const GLOW: u8 = 19;
const GLOW_AMOUNT: u8 = 16;
const KNIFE: u8 = WeaponId::Knife as u8;

/// The voice of the game: everybody's cries at their own pitch.
const USUAL_VOICE: f32 = 100.0;
/// `CHAN_VOICE` and `ATTN_NORM`. Two sounds on one channel of a player are never heard at once.
const VOICE: u8 = 2;
const FAR: f32 = 0.8;
/// What a player cries when hit or killed.
const CRIES: [&str; 8] = [
    "player/bhit_flesh",
    "player/headshot",
    "player/pl_pain",
    "player/pl_shot",
    "player/pl_fallpain",
    "player/pl_die",
    "player/die",
    "player/death",
];
/// Cries that are a groan and a growl when they are slow. Every player of the game has them.
const GROANS: [&str; 2] = ["player/die2.wav", "player/death6.wav"];
const GROWL: &str = "player/die1.wav";

/// The keys an ability can wait for.
const KEYS: &[(&str, u16)] = &[
    ("use", buttons::IN_USE),
    ("reload", buttons::IN_RELOAD),
    ("attack2", buttons::IN_ATTACK2),
    ("duck", buttons::IN_DUCK),
];

#[derive(Clone, Copy)]
enum On {
    Begin,
    End,
    Spawn,
}

struct Ability {
    name: String,
    func: i32,
    key: u16,
    cooldown: f64,
}

/// What is `None` is as in the game.
struct Class {
    mod_id: String,
    name: String,
    health: Option<f32>,
    armor: Option<i32>,
    speed: Option<f32>,
    gravity: Option<f32>,
    model: String,
    glow: Option<[u8; 3]>,
    knife_damage: Option<f32>,
    /// The model of the knife as the player sees it, claws for instance.
    knife: String,
    /// The pitch of their cries, 100 is usual.
    voice: f32,
    /// The knife is always among them.
    weapons: Option<Vec<u8>>,
    /// They are the zombie of the server, which has claws in the place of the knife.
    zombie: bool,
    /// It is still theirs in the next life.
    keep: bool,
    menu: Option<String>,
    team: Option<Team>,
    access: AdminFlags,
    /// See [`On`].
    funcs: [Vec<i32>; 3],
    abilities: Vec<Ability>,
}

struct Member {
    mod_id: String,
    class: String,
    pressed: u16,
    /// When each ability can be used again.
    ready: BTreeMap<String, f64>,
    /// When they groan the next time.
    groans: Option<f64>,
}

#[derive(Default)]
pub(in crate::server_host) struct PlayerClasses {
    all: Vec<Class>,
    members: BTreeMap<u8, Member>,
    /// What players chose in a menu, for their next life.
    next: BTreeMap<u8, (String, String)>,
    /// Who is to become as in the game again.
    free: BTreeSet<u8>,
    /// Who had a class in this life that does not allow all weapons.
    disarmed: BTreeSet<u8>,
    /// Who had a class on this map.
    had: BTreeSet<u8>,
    /// Who may look as before their class, because the game went back.
    again: BTreeSet<u8>,
    calls: Vec<(String, i32, u8)>,
}

impl Class {
    fn is(&self, (mod_id, name): (&str, &str)) -> bool {
        self.name == name && self.mod_id == mod_id
    }

    fn allows(&self, weapon: u8) -> bool {
        let all = self.weapons.as_ref();
        weapon == KNIFE || all.is_none_or(|all| all.contains(&weapon))
    }

    /// Whether they have claws, so that no knife is to be seen in the hand. Players get the files
    /// when a map starts, so those of a plugin that is loaded later are not there yet.
    fn has_claws(&self, eng: &EngineApi<'_>) -> bool {
        let there = |file: &str| skins::there(eng, file).is_some();
        self.zombie && there(&own_models::player_file(&self.model)) && there(&self.knife)
    }

    /// A zombie that does not look like one glows, so that everybody knows it.
    fn glow(&self, eng: &EngineApi<'_>) -> Option<[u8; 3]> {
        let unknown = self.zombie && !self.has_claws(eng);
        self.glow.or(unknown.then_some(own_models::GLOW))
    }
}

impl PlayerClasses {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.all.retain(|c| c.mod_id != mod_id);
        self.next.retain(|_, (owner, _)| owner != mod_id);
        self.calls.retain(|(owner, ..)| owner != mod_id);
        let gone = self.members.extract_if(.., |_, m| m.mod_id == mod_id);
        self.free.extend(gone.map(|(slot, _)| slot));
    }

    pub fn client_left(&mut self, slot: u8) {
        self.members.remove(&slot);
        self.next.remove(&slot);
        self.free.remove(&slot);
        self.disarmed.remove(&slot);
        self.had.remove(&slot);
        self.again.remove(&slot);
        self.calls.retain(|(_, _, of)| *of != slot);
    }

    /// The players begin anew with the next map.
    pub fn map_end(&mut self) {
        self.members.clear();
        self.next.clear();
        self.free.clear();
        self.disarmed.clear();
        self.had.clear();
        self.again.clear();
        self.calls.clear();
    }

    /// The players go back with the game, their classes do not.
    pub fn went_back(&mut self) {
        self.again.clone_from(&self.had);
    }

    pub fn owner_of(&self, command: &str) -> Option<&str> {
        let class = self.all.iter().find(|c| c.menu.as_deref() == Some(command));
        class.map(|c| c.mod_id.as_str())
    }

    pub fn in_use(&self) -> bool {
        !self.all.is_empty()
    }

    fn class_of(&self, slot: u8) -> Option<&Class> {
        let member = self.members.get(&slot)?;
        let of = (member.mod_id.as_str(), member.class.as_str());
        self.all.iter().find(|c| c.is(of))
    }

    /// Whether the player is of this class of the plugin.
    pub fn is(&self, slot: u8, of: (&str, &str)) -> bool {
        let member = self.members.get(&slot);
        member.is_some_and(|m| (m.mod_id.as_str(), m.class.as_str()) == of)
    }

    pub fn exists(&self, of: (&str, &str)) -> bool {
        self.all.iter().any(|c| c.is(of))
    }

    pub fn model_of(&self, slot: u8) -> Option<String> {
        let model = &self.class_of(slot)?.model;
        (!model.is_empty()).then(|| model.clone())
    }

    pub fn knife_of(&self, slot: u8, eng: &EngineApi<'_>) -> &str {
        let class = self.class_of(slot);
        let class = class.filter(|c| !c.zombie || c.has_claws(eng));
        class.map_or("", |c| &c.knife)
    }

    pub fn has_claws(&self, slot: u8, eng: &EngineApi<'_>) -> bool {
        self.class_of(slot).is_some_and(|c| c.has_claws(eng))
    }

    fn voice_of(&self, slot: u8) -> f32 {
        self.class_of(slot).map_or(USUAL_VOICE, |c| c.voice)
    }

    /// The pitch of a sound that the player makes, when their class gives it another one. The
    /// sounds of the knife go half the way with the voice.
    pub fn pitch_of(&self, slot: u8, sample: &str, pitch: i32, now: f64) -> Option<i32> {
        let voice = self.voice_of(slot);
        if voice == USUAL_VOICE {
            return None;
        }
        let much = if sample.starts_with("weapons/knife_") {
            (voice + USUAL_VOICE) / 2.0
        } else if CRIES.iter().any(|c| sample.starts_with(c)) {
            // No two cries are quite the same.
            voice * (0.94 + 0.12 * chance(slot, now) as f32)
        } else {
            return None;
        };
        Some(((pitch as f32 * much / USUAL_VOICE) as i32).clamp(1, 255))
    }

    pub fn allows(&self, slot: u8, weapon: u8) -> bool {
        self.class_of(slot).is_none_or(|c| c.allows(weapon))
    }

    /// A class with no weapons at all buys nothing, also no armour and no other equipment.
    pub fn buys_nothing(&self, slot: u8) -> bool {
        let weapons = self.class_of(slot).and_then(|c| c.weapons.as_ref());
        weapons.is_some_and(|all| all.iter().all(|w| *w == KNIFE))
    }

    fn tell(&mut self, slot: u8, on: On) {
        let Some(class) = self.class_of(slot) else {
            return;
        };
        let funcs = class.funcs[on as usize].iter();
        let calls: Vec<_> = funcs.map(|cb| (class.mod_id.clone(), *cb, slot)).collect();
        self.calls.extend(calls);
    }

    /// Takes the class away. True when the player had one.
    pub fn leave(&mut self, slot: u8) -> bool {
        self.tell(slot, On::End);
        self.members.remove(&slot).is_some()
    }

    pub fn enter(&mut self, slot: u8, (mod_id, class): (&str, &str)) {
        self.leave(slot);
        self.next.remove(&slot);
        let member = Member {
            mod_id: mod_id.to_string(),
            class: class.to_string(),
            pressed: u16::MAX,
            ready: BTreeMap::new(),
            groans: None,
        };
        self.members.insert(slot, member);
        self.had.insert(slot);
        self.tell(slot, On::Begin);
    }
}

/// What a hit with the knife takes when the class of the attacker says it.
pub(in crate::server_host) fn knife_damage(
    core: &Arc<Mutex<ServerModHostCore>>,
    hit: &cs_mod_api::PlayerTakeDamageCtx,
) -> Option<f32> {
    let attacker = hit.attacker.filter(|a| *a != hit.victim)?;
    let by_hand = hit.weapon_id == KNIFE && hit.inflictor == u16::from(attacker) + 1;
    let core = by_hand.then(|| lock(core))?;
    core.classes.player_classes.class_of(attacker)?.knife_damage
}

/// Whether the class of the player lets them have this weapon, or thing to buy.
pub(in crate::server_host) fn may_have(
    core: &Arc<Mutex<ServerModHostCore>>,
    slot: u8,
    item: u8,
) -> bool {
    let classes = &lock(core).classes.player_classes;
    // From 100 on it is armour, night vision and the like.
    if item >= 100 {
        !classes.buys_nothing(slot)
    } else {
        classes.allows(slot, item)
    }
}

/// Makes the player what their class says; without one as in the game.
pub(super) fn apply(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
) {
    let (class, weapons) = {
        let mut core = lock(core_arc);
        core.classes.looks.changed(slot);
        let class = core.classes.player_classes.class_of(slot);
        let values = class.map(|c| (c.health, c.armor, c.speed, c.gravity, c.glow(eng)));
        (values, class.and_then(|c| c.weapons.clone()))
    };
    let was = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    let Some(max_health) = was.map(|p| p.max_health) else {
        return;
    };
    let (health, armor, speed, gravity, glow) = class.unwrap_or_default();
    if let Some(p) = g.players[usize::from(slot)].as_mut() {
        p.maxspeed_override = speed;
    }
    let frozen = g.rules.is_freeze_period();
    if !cs_hooks::is_player_alive(g, eng, slot) {
        cs_hooks::set_player_max_health(g, slot, health.unwrap_or(100.0));
        return;
    }
    cs_hooks::set_player_max_health(g, slot, health.unwrap_or(100.0));
    let has = eng.ent(eng.client_edict(slot)).map_or(0.0, |v| v.health);
    match health {
        Some(health) => cs_hooks::set_player_health(g, eng, slot, health),
        None => max_health > 100.0 && cs_hooks::set_player_health(g, eng, slot, has.min(100.0)),
    };
    match weapons {
        Some(allowed) => {
            keep_weapons(g, eng, slot, &allowed);
            disarmed(core_arc, |all| all.insert(slot));
        }
        None => {
            let took = disarmed(core_arc, |all| all.remove(&slot));
            let all = cs_hooks::snapshot_player_weapons(g, slot);
            if took && all.iter().all(|(id, ..)| *id == KNIFE) {
                cs_hooks::give_spawn_items(g, eng, slot);
            }
        }
    }
    if let Some(armor) = armor {
        let kind = if armor > 0 {
            ArmorKind::VestHelm
        } else {
            ArmorKind::None
        };
        cs_hooks::set_player_armor(g, eng, slot, armor, kind);
    }
    cs_hooks::set_player_gravity(eng, slot, gravity.unwrap_or(1.0));
    let (fx, color, amount) = glow.map_or((0, [0; 3], 0), |c| (GLOW, c, GLOW_AMOUNT));
    cs_hooks::set_player_rendering(eng, slot, fx, color, 0, amount);
    match speed {
        Some(speed) if !frozen => cs_hooks::set_player_maxspeed(g, eng, slot, speed),
        Some(_) => true,
        None => cs_hooks::set_player_maxspeed(g, eng, slot, 0.0),
    };
}

fn disarmed<R>(core: &Arc<Mutex<ServerModHostCore>>, f: impl FnOnce(&mut BTreeSet<u8>) -> R) -> R {
    f(&mut lock(core).classes.player_classes.disarmed)
}

/// Takes everything away that is not in `allowed`.
fn keep_weapons(g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8, allowed: &[u8]) {
    let all = cs_hooks::snapshot_player_weapons(g, slot);
    let may = |id: u8| id == KNIFE || allowed.contains(&id);
    if all.iter().all(|(id, ..)| may(*id)) {
        return;
    }
    cs_hooks::strip_user_weapons(g, eng, slot);
    cs_hooks::give_item(g, eng, slot, "weapon_knife");
    for (id, clip, ammo) in all.into_iter().filter(|(id, ..)| *id != KNIFE && may(*id)) {
        cs_hooks::give_item(g, eng, slot, weapon_id_to_classname(id));
        cs_hooks::set_weapon_clip(g, slot, id, clip);
        cs_hooks::set_user_bpammo(g, eng, slot, id, ammo);
    }
}

/// A player begins a new life: with the class they chose, or with the one they keep.
pub(super) fn spawned(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
) {
    {
        let classes = &mut lock(core_arc).classes.player_classes;
        classes.disarmed.remove(&slot);
        let had = classes.members.contains_key(&slot);
        if let Some((mod_id, class)) = classes.next.remove(&slot) {
            classes.enter(slot, (&mod_id, &class));
        } else if classes.class_of(slot).is_some_and(|c| !c.keep) {
            classes.leave(slot);
        }
        if !had && !classes.members.contains_key(&slot) {
            return;
        }
        classes.tell(slot, On::Spawn);
    }
    apply(core_arc, g, eng, slot);
}

/// Whether the player is not what their class says, because the game went back to before it.
fn other_class(core: &Arc<Mutex<ServerModHostCore>>, g: &GameState, slot: u8) -> bool {
    let core = lock(core);
    let class = core.classes.player_classes.class_of(slot);
    let wanted = class.map_or((None, None), |c| (c.health, c.speed));
    let player = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    player.is_some_and(|p| {
        (p.max_health, p.maxspeed_override) != (wanted.0.unwrap_or(100.0), wanted.1)
    })
}

/// What happened to the classes since the last frame, and who uses an ability.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let Some(g) = game else {
        return;
    };
    if eng.going_back().is_some() {
        return;
    }
    let now = eng.clock();
    let (changed, again) = {
        let classes = &mut lock(core_arc).classes.player_classes;
        if classes.all.is_empty() && classes.free.is_empty() {
            return;
        }
        let again = std::mem::take(&mut classes.again);
        (std::mem::take(&mut classes.free), again)
    };
    let again = again
        .into_iter()
        .filter(|slot| other_class(core_arc, g, *slot));
    let changed: BTreeSet<u8> = changed.into_iter().chain(again).collect();
    for slot in changed {
        if eng.is_client_active(slot) {
            with_hooks(core_arc, Some(&mut *g), eng, |g, eng| {
                if let Some(g) = g {
                    apply(core_arc, g, eng, slot);
                }
            });
        }
    }
    let (calls, used, groaning) = {
        let mut core = lock(core_arc);
        let classes = &mut core.classes.player_classes;
        let calls = std::mem::take(&mut classes.calls);
        (calls, used(classes, g, eng), groaning(classes, g, eng))
    };
    for slot in groaning {
        let groan = GROANS[(chance(slot, now) * 1.99) as usize];
        eng.emit_sound(eng.client_edict(slot), VOICE, groan, 0.5, FAR, 100);
    }
    if !calls.is_empty() {
        let mut plugins = Plugins::new(core_arc, Some(&mut *g), eng);
        for (mod_id, cb, slot) in calls {
            plugins.call(&mod_id, cb, false, &[player_value(slot)]);
        }
    }
    for (slot, mod_id, name, func, cooldown) in used {
        let left = {
            let core = lock(core_arc);
            let member = core.classes.player_classes.members.get(&slot);
            let ready = member.and_then(|m| m.ready.get(&name)).copied();
            ready.unwrap_or(0.0) - now
        };
        if left > 0.0 {
            let text = {
                let core = lock(core_arc);
                let ready = words(&core, slot, "ABILITY_WAIT", "ready in");
                format!("{name}: {ready} {left:.0}")
            };
            eng.center_print(slot, &text);
            continue;
        }
        let args = [player_value(slot)];
        let answer = Plugins::new(core_arc, Some(&mut *g), eng).call(&mod_id, func, false, &args);
        if !matches!(answer, None | Some(LiveValue::Int(0))) {
            let mut core = lock(core_arc);
            let member = core.classes.player_classes.members.get_mut(&slot);
            if let Some(member) = member.filter(|m| m.mod_id == mod_id) {
                member.ready.insert(name, now + cooldown);
            }
        }
    }
}

/// A number from 0 to 1 that is another one for each player and moment.
fn chance(slot: u8, now: f64) -> f64 {
    let seed = now.to_bits() ^ u64::from(slot);
    let mixed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let mixed = (mixed ^ seed).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (mixed >> 32) as f64 / f64::from(u32::MAX)
}

/// The players with a low voice who groan now: each after 5 to 11 seconds.
fn groaning(classes: &mut PlayerClasses, g: &GameState, eng: &EngineApi<'_>) -> Vec<u8> {
    let now = eng.clock();
    let low = |slot: &u8| classes.voice_of(*slot) < USUAL_VOICE;
    let slots: Vec<u8> = classes.members.keys().copied().filter(low).collect();
    let mut groaning = Vec::new();
    for slot in slots {
        let Some(member) = classes.members.get_mut(&slot) else {
            continue;
        };
        if member.groans.is_none_or(|at| at <= now) {
            let next = now + 5.0 + 6.0 * chance(slot, now);
            let first = member.groans.replace(next).is_none();
            if !first && cs_hooks::is_player_alive(g, eng, slot) {
                groaning.push(slot);
            }
        }
    }
    groaning
}

/// The abilities whose keys went down since the last frame.
fn used(
    classes: &mut PlayerClasses,
    g: &GameState,
    eng: &EngineApi<'_>,
) -> Vec<(u8, String, String, i32, f64)> {
    let mut used = Vec::new();
    for (slot, member) in &mut classes.members {
        let of = (member.mod_id.as_str(), member.class.as_str());
        let Some(class) = classes.all.iter().find(|c| c.is(of)) else {
            continue;
        };
        let alive = cs_hooks::is_player_alive(g, eng, *slot);
        let v = eng.ent(eng.client_edict(*slot)).filter(|_| alive);
        let down = v.map_or(u16::MAX, |v| v.button as u16);
        let new = down & !std::mem::replace(&mut member.pressed, down);
        let now = class.abilities.iter().filter(|a| alive && new & a.key != 0);
        used.extend(now.map(|a| {
            let (mod_id, name) = (class.mod_id.clone(), a.name.clone());
            (*slot, mod_id, name, a.func, a.cooldown)
        }));
    }
    used
}

/// Shows the classes that share this command.
pub(super) fn open(
    core: &mut ServerModHostCore,
    game: Option<&GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
    command: &str,
) {
    let player = game.and_then(|g| g.players.get(usize::from(slot))?.as_ref());
    let classes = &core.classes.player_classes;
    let of_menu = classes
        .all
        .iter()
        .filter(|c| c.menu.as_deref() == Some(command));
    let mut owner = String::new();
    let mut lines = Vec::new();
    for class in of_menu {
        owner.clone_from(&class.mod_id);
        let of = (class.mod_id.as_str(), class.name.as_str());
        let chosen = match classes.next.get(&slot) {
            Some((mod_id, name)) => (mod_id.as_str(), name.as_str()) == of,
            None => classes.is(slot, of),
        };
        let why = if class
            .team
            .is_some_and(|t| player.is_none_or(|p| p.team != t))
        {
            words(core, slot, "OTHER_TEAM", "not for your team")
        } else if !menus::has_access(core, slot, class.access) {
            words(core, slot, "NO_ACCESS", "you have no access")
        } else {
            let mark = if chosen { " \\r*" } else { "" };
            lines.push(Line::new(
                format!("{}{mark}", class.name),
                class.name.clone(),
            ));
            continue;
        };
        lines.push(Line::grey(format!("{} ({why})", class.name)));
    }
    let title = words(core, slot, "CLASS_TITLE", "Class for your next life");
    menus::show(
        core,
        eng,
        slot,
        (Menu::Class, command, &owner),
        title,
        lines,
    );
}

/// A line of the menu.
pub(super) fn chose(
    core: &mut ServerModHostCore,
    game: Option<&GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
    command: &str,
    name: &str,
) {
    let player = game.and_then(|g| g.players.get(usize::from(slot))?.as_ref());
    let mut all = core.classes.player_classes.all.iter();
    let class = all.find(|c| c.name == name && c.menu.as_deref() == Some(command));
    let may = |c: &&Class| {
        c.team.is_none_or(|t| player.is_some_and(|p| p.team == t))
            && menus::has_access(core, slot, c.access)
    };
    let Some(class) = class.filter(may) else {
        return;
    };
    let of = (class.mod_id.clone(), class.name.clone());
    let classes = &mut core.classes.player_classes;
    if classes.is(slot, (&of.0, &of.1)) {
        classes.next.remove(&slot);
    } else {
        classes.next.insert(slot, of);
    }
    let text = words(core, slot, "CLASS_CHOSEN", "Your class in the next life");
    menus::tell(eng, slot, &format!("{text}: {name}"));
}

impl Call<'_, '_> {
    /// A number in these bounds, or nothing.
    fn in_bounds(&self, at: usize, low: f32, high: f32) -> Result<Option<f32>, LiveError> {
        if *self.arg(at) == LiveValue::None {
            return Ok(None);
        }
        match self.float(at)? {
            x if (low..=high).contains(&x) => Ok(Some(x)),
            _ => Err(self.wrong(at, &format!("a number from {low} to {high}"))),
        }
    }

    /// Weapons in a list, or in a text with spaces between them.
    fn weapons(&self, at: usize) -> Result<Vec<u8>, LiveError> {
        let wrong = || self.wrong(at, "a list of weapons, like [\"ak47\", \"deagle\"]");
        let names: Vec<&str> = match self.arg(at) {
            LiveValue::Text(names) => names.split_whitespace().collect(),
            LiveValue::List(names) => {
                let names = names.iter().map(|name| match name {
                    LiveValue::Text(name) => Some(name.as_str()),
                    _ => None,
                });
                names.collect::<Option<_>>().ok_or_else(wrong)?
            }
            _ => return Err(wrong()),
        };
        let id = |name: &str| {
            skins::weapon_id(name).ok_or_else(|| {
                let wanted =
                    format!("a list of weapons, like [\"ak47\", \"deagle\"], not `{name}`");
                self.wrong(at, &wanted)
            })
        };
        names.into_iter().map(id).collect()
    }

    /// `name, health, armor, speed, gravity, model, glow, knife_damage, weapons, keep, menu, team,
    /// access, knife, voice`
    fn class_open(&mut self) -> Answer {
        let name = self.text(0)?;
        if name.is_empty() || name.len() > 48 {
            return Err(self.wrong(0, "a name of 1 to 48 bytes"));
        }
        let weapons = match self.arg(8) {
            LiveValue::None => None,
            _ => Some(self.weapons(8)?),
        };
        let menu = match self.arg(10) {
            LiveValue::None => None,
            _ => Some(self.command(10)?),
        };
        let model = self.player_model(5)?;
        let mut knife = self.model_file(13)?;
        let mut voice = self.in_bounds(14, 1.0, 255.0)?;
        let claws = own_models::claws(&model);
        if let Some(claws) = claws {
            if knife.is_empty() {
                knife = claws.to_string();
            }
            voice = voice.or(Some(own_models::VOICE));
        }
        let class = Class {
            mod_id: self.mod_id.to_string(),
            name: name.clone(),
            health: self.in_bounds(1, 1.0, 1_000_000.0)?,
            armor: self.in_bounds(2, 0.0, 999.0)?.map(|x| x as i32),
            speed: self.in_bounds(3, 1.0, 2000.0)?,
            gravity: self.in_bounds(4, 0.01, 10.0)?,
            model,
            glow: match self.arg(6) {
                LiveValue::None => None,
                _ => Some(self.color(6, [0; 3])?),
            },
            knife_damage: self.in_bounds(7, 0.0, 1_000_000.0)?,
            knife,
            voice: voice.unwrap_or(USUAL_VOICE),
            weapons,
            zombie: claws.is_some(),
            keep: *self.arg(9) == LiveValue::None || self.yes(9)?,
            menu: menu.clone(),
            team: self.team(11)?,
            access: self.access(12)?,
            funcs: Default::default(),
            abilities: Vec::new(),
        };
        self.classes(|c| {
            if c.player_classes.exists((self.mod_id, &name)) {
                return Err(LiveError::value(format!(
                    "this plugin has a class `{name}` already"
                )));
            }
            match menu {
                // Classes of one plugin share their menu.
                Some(menu) if c.player_classes.owner_of(&menu) != Some(self.mod_id) => {
                    c.free_command(&menu)
                }
                _ => Ok(()),
            }
        })?;
        let model = match class.model.as_str() {
            "" => String::new(),
            model => own_models::player_file(model),
        };
        // The class is there without its model, too: the usual one is better than none of it.
        let models = [
            self.want_models(&[model]),
            self.want_models(std::slice::from_ref(&class.knife)),
        ];
        self.classes(|c| {
            let mut class = class;
            if models[0].is_err() {
                class.model.clear();
            }
            if models[1].is_err() {
                class.knife.clear();
            }
            c.player_classes.all.push(class);
        });
        models.into_iter().collect::<Result<(), _>>()?;
        Ok(LiveValue::None)
    }

    /// The class of this plugin that the call names.
    fn class<R>(&self, f: impl FnOnce(&mut Class) -> R) -> Result<R, LiveError> {
        let name = self.text(0)?;
        self.classes(|c| {
            let mut all = c.player_classes.all.iter_mut();
            let class = all.find(|c| c.is((self.mod_id, &name)));
            let none = || LiveError::value(format!("this plugin has no class `{name}`"));
            class.map(f).ok_or_else(none)
        })
    }

    /// `name, func`
    fn class_func(&mut self, on: On) -> Answer {
        let cb = self.func(1)?;
        self.class(|c| c.funcs[on as usize].push(cb))
            .map(|()| cb.into())
    }

    /// `class, name, func, key, cooldown`
    fn class_ability(&mut self) -> Answer {
        let (name, func) = (self.text(1)?, self.func(2)?);
        let key = match self.arg(3) {
            LiveValue::None => Some("use".to_string()),
            _ => self.text(3).ok(),
        };
        let key = key.and_then(|key| KEYS.iter().find(|(name, _)| *name == key));
        let Some((_, key)) = key else {
            let names: Vec<&str> = KEYS.iter().map(|(name, _)| *name).collect();
            return Err(self.wrong(3, &format!("a key: {}", names.join(", "))));
        };
        let cooldown = self.number_or(4, 0.0)?;
        if !(0.0..=3600.0).contains(&cooldown) {
            return Err(self.wrong(4, "a time from 0 to 3600 seconds"));
        }
        let ability = Ability {
            name,
            func,
            key: *key,
            cooldown: cooldown.into(),
        };
        self.class(|c| c.abilities.push(ability))
            .map(|()| func.into())
    }

    /// Puts the class of the player on at once.
    pub(super) fn class_apply(&mut self, slot: u8) {
        self.touched.all = true;
        self.the_game();
        with_hooks(self.core, self.game.as_deref_mut(), self.eng, |g, eng| {
            if let Some(g) = g {
                apply(self.core, g, eng, slot);
            }
        });
    }

    /// `name, player`
    fn class_set(&mut self) -> Answer {
        let (name, slot) = (self.text(0)?, self.player(1)?);
        self.in_reach()?;
        self.class(|_| ())?;
        self.classes(|c| c.player_classes.enter(slot, (self.mod_id, &name)));
        self.class_apply(slot);
        Ok(LiveValue::None)
    }

    /// `name, player`: false when the player was not of this class.
    fn class_remove(&mut self) -> Answer {
        let (name, slot) = (self.text(0)?, self.player(1)?);
        self.in_reach()?;
        let was = self.classes(|c| {
            let classes = &mut c.player_classes;
            classes.is(slot, (self.mod_id, &name)) && classes.leave(slot)
        });
        if was {
            self.class_apply(slot);
        }
        Ok(was.into())
    }

    /// `name, player`
    fn class_has(&mut self) -> Answer {
        let (name, slot) = (self.text(0)?, self.player(1)?);
        Ok(self.classes(|c| c.player_classes.is(slot, (self.mod_id, &name)).into()))
    }

    /// `name`: the players of this class, the dead ones, too.
    fn class_players(&mut self) -> Answer {
        let name = self.text(0)?;
        self.class(|_| ())?;
        let slots = 0..self.eng.max_clients();
        Ok(LiveValue::List(self.classes(|c| {
            let of = |slot: &u8| c.player_classes.is(*slot, (self.mod_id, &name));
            slots.filter(of).map(player_value).collect()
        })))
    }

    /// `name, player`: opens the menu that the class is in.
    fn class_show(&mut self) -> Answer {
        let slot = self.player(1)?;
        let Some(command) = self.class(|c| c.menu.clone())? else {
            return Err(LiveError::value("this class has no `menu`"));
        };
        self.classes(|c| c.menus.waiting.push(menus::Event::Said { slot, command }));
        Ok(LiveValue::None)
    }

    /// `player, speed, up`: jumps where they look; false in the air.
    fn player_leap(&mut self) -> Answer {
        let slot = self.player(0)?;
        let (speed, up) = (self.number_or(1, 600.0)?, self.number_or(2, 300.0)?);
        if !(-2000.0..=2000.0).contains(&speed) || !(0.0..=2000.0).contains(&up) {
            return Err(self.wrong(1, "a speed up to 2000"));
        }
        let Some(v) = self.eng.ent_mut(self.eng.client_edict(slot)) else {
            return Ok(false.into());
        };
        if v.flags & cs_engine::consts::FL_ONGROUND == 0 {
            return Ok(false.into());
        }
        let yaw = v.v_angle.y.to_radians();
        v.velocity = Vec3::new(yaw.cos() * speed, yaw.sin() * speed, up);
        if self.classes(|c| c.player_classes.voice_of(slot)) < USUAL_VOICE {
            let id = self.eng.client_edict(slot);
            self.eng.emit_sound(id, VOICE, GROWL, 0.8, FAR, 80);
        }
        Ok(true.into())
    }
}
