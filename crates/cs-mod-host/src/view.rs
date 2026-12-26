//! What a plugin sees of the game while a callback runs: the copy made for the event, with what
//! the plugin itself asked for since, and with what live calls changed.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::Arc;

use cs_engine::consts::{FL_CLIENT, FL_FAKECLIENT};

use crate::natives::{ClientSnap, EngineOp, EngineSnapshot, EntitySnap};
use crate::places::EntBox;

/// The flags of an entity after a plugin set them: who is a player is up to the engine.
pub(crate) fn allowed_flags(old: u32, new: u32) -> u32 {
    let kept = FL_CLIENT | FL_FAKECLIENT;
    new & !kept | old & kept
}

/// The parts of an [`EngineSnapshot`] that are out of date.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Touched {
    /// More than can be named, a death for example.
    pub all: bool,
    pub cvars: bool,
    /// One bit per slot.
    pub clients: u32,
    pub entities: BTreeSet<u16>,
}

impl Touched {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A player: what the game knows about them, and their entity.
    pub fn client(&mut self, slot: u8) {
        self.clients |= 1u32.checked_shl(slot.into()).unwrap_or(0);
        self.entities.insert(u16::from(slot) + 1);
    }

    /// An entity, which may be a player's.
    pub fn entity(&mut self, index: u16) {
        self.entities.insert(index);
        if let Some(slot) = index.checked_sub(1).filter(|slot| *slot < 32) {
            self.clients |= 1 << slot;
        }
    }

    pub fn add(&mut self, other: Self) {
        self.all |= other.all;
        self.cvars |= other.cvars;
        self.clients |= other.clients;
        self.entities.extend(other.entities);
    }

    pub fn op(&mut self, op: &EngineOp) {
        match op {
            EngineOp::PrintClient { .. }
            | EngineOp::PrintAll { .. }
            | EngineOp::CenterPrint { .. }
            | EngineOp::SayText { .. }
            | EngineOp::ShowMenu { .. }
            | EngineOp::SendCustomUserMsg { .. }
            | EngineOp::EmitSound { .. }
            | EngineOp::PrecacheSound { .. }
            | EngineOp::RegisterCommand { .. }
            | EngineOp::RegisterCustomWeapon(_)
            | EngineOp::EmitVfx(_)
            | EngineOp::MenuDisplay(_)
            | EngineOp::HudMessage(_)
            | EngineOp::DhudMessage(_)
            | EngineOp::PlainHud(_)
            | EngineOp::ShowMotd(_)
            | EngineOp::ScreenFade(_)
            | EngineOp::ScreenShake(_)
            | EngineOp::BarTime(_)
            | EngineOp::HttpPostJson(_) => {}
            EngineOp::SetCvar { .. } => self.cvars = true,
            EngineOp::SetHealth { index, .. }
            | EngineOp::SetOrigin { index, .. }
            | EngineOp::SetAngles { index, .. }
            | EngineOp::SetVelocity { index, .. }
            | EngineOp::SetFlags { index, .. } => self.entity(*index),
            // It kills.
            EngineOp::SetPlayerHealth { health, .. } if *health < 1.0 => self.all = true,
            EngineOp::SetPlayerHealth { slot, .. }
            | EngineOp::SetPlayerMaxHealth { slot, .. }
            | EngineOp::SetPlayerArmor { slot, .. }
            | EngineOp::SetPlayerMoney { slot, .. }
            | EngineOp::AddPlayerMoney { slot, .. }
            | EngineOp::SetPlayerScore { slot, .. }
            | EngineOp::SetPlayerGodmode { slot, .. }
            | EngineOp::SetPlayerNoclip { slot, .. }
            | EngineOp::SetPlayerMaxspeed { slot, .. }
            | EngineOp::SetPlayerGravity { slot, .. }
            | EngineOp::SetPlayerFootsteps { slot, .. }
            | EngineOp::SetPlayerRendering { slot, .. }
            | EngineOp::SetPlayerModel { slot, .. }
            | EngineOp::ResetPlayerModel { slot }
            | EngineOp::SetWeaponClip { slot, .. }
            | EngineOp::SetUserBpAmmo { slot, .. }
            | EngineOp::SetUserDefuser { slot, .. }
            | EngineOp::SetUserNvg { slot, .. } => self.client(*slot),
            _ => self.all = true,
        }
    }
}

/// The current state of the touched parts.
#[derive(Debug, Default, Clone)]
pub struct Refresh {
    pub(crate) whole: Option<Arc<EngineSnapshot>>,
    pub(crate) cvars: Option<Arc<BTreeMap<String, String>>>,
    /// `None` for a slot nobody has any more.
    pub(crate) clients: Vec<(u8, Option<ClientSnap>)>,
    /// `None` for an entity that is gone.
    pub(crate) entities: Vec<(u16, Option<(EntitySnap, EntBox)>)>,
    /// What the call has done with files, see [`fuel`](Self::fuel).
    pub(crate) work: u64,
}

impl Refresh {
    /// What the plugin pays for the work of the call with files: about 8 for a KB that is read,
    /// written or hashed.
    pub fn fuel(&self) -> u64 {
        self.work * 8
    }

    fn is_empty(&self) -> bool {
        self.whole.is_none()
            && self.cvars.is_none()
            && self.clients.is_empty()
            && self.entities.is_empty()
    }
}

impl EngineSnapshot {
    pub(crate) fn refresh(&mut self, new: Refresh) {
        if let Some(whole) = new.whole {
            *self = EngineSnapshot::clone(&whole);
            return;
        }
        if let Some(cvars) = new.cvars {
            self.cvars = cvars;
        }
        for (slot, client) in new.clients {
            let at = self.clients.iter().position(|c| c.slot == slot);
            match (at, client) {
                (Some(at), Some(client)) => self.clients[at] = client,
                (Some(at), None) => drop(self.clients.remove(at)),
                (None, Some(client)) => {
                    let at = self.clients.partition_point(|c| c.slot < slot);
                    self.clients.insert(at, client);
                }
                (None, None) => {}
            }
        }
        for (index, entity) in new.entities {
            match entity {
                Some((entity, bounds)) => {
                    self.entities.insert(index, entity);
                    self.boxes.insert(index, bounds);
                }
                None => {
                    self.entities.remove(&index);
                    self.boxes.remove(&index);
                }
            }
        }
    }

    /// Shows a plugin its own change before the engine has made it.
    pub fn own_change(&mut self, op: &EngineOp) {
        if let Some(slot) = client_of(op)
            && let Some(client) = self.clients.iter_mut().find(|c| c.slot == slot)
        {
            change_client(client, op);
        }
        if let Some(index) = entity_of(op)
            && let Some(entity) = self.entities.get_mut(&index)
        {
            change_entity(entity, op);
        }
        if let EngineOp::SetCvar { name, value } = op
            && let Some(old) = Arc::make_mut(&mut self.cvars).get_mut(name)
        {
            old.clone_from(value);
        }
    }
}

fn client_of(op: &EngineOp) -> Option<u8> {
    match op {
        EngineOp::SetPlayerHealth { slot, .. }
        | EngineOp::SetPlayerMaxHealth { slot, .. }
        | EngineOp::SetPlayerArmor { slot, .. }
        | EngineOp::SetPlayerMoney { slot, .. }
        | EngineOp::AddPlayerMoney { slot, .. }
        | EngineOp::SetPlayerScore { slot, .. }
        | EngineOp::SetWeaponClip { slot, .. }
        | EngineOp::SetUserBpAmmo { slot, .. }
        | EngineOp::SetUserDefuser { slot, .. }
        | EngineOp::SetUserNvg { slot, .. } => Some(*slot),
        _ => None,
    }
}

fn change_client(c: &mut ClientSnap, op: &EngineOp) {
    match op {
        EngineOp::SetPlayerHealth { health, .. } => c.health = *health,
        EngineOp::SetPlayerMaxHealth { max_health, .. } => c.max_health = *max_health,
        EngineOp::SetPlayerArmor { armor, kind, .. } => {
            c.armor = (*armor).clamp(0, 999);
            c.armor_kind = *kind as u8;
        }
        EngineOp::SetPlayerMoney { amount, .. } => c.money = *amount,
        EngineOp::AddPlayerMoney { delta, .. } => c.money = c.money.saturating_add(*delta).max(0),
        EngineOp::SetPlayerScore { frags, deaths, .. } => {
            c.frags = *frags;
            c.deaths = *deaths;
        }
        EngineOp::SetWeaponClip {
            weapon_id, clip, ..
        } => {
            if *weapon_id == c.active_weapon {
                c.clip = *clip;
            }
            if let Some(old) = c.weapon_clips.get_mut(weapon_id) {
                *old = *clip;
            }
        }
        EngineOp::SetUserBpAmmo {
            weapon_id, amount, ..
        } => {
            if *weapon_id == c.active_weapon {
                c.bpammo = *amount;
            }
            if let Some(old) = c.weapon_bpammo.get_mut(weapon_id) {
                *old = *amount;
            }
        }
        EngineOp::SetUserDefuser { has, .. } => c.has_defuser = *has,
        EngineOp::SetUserNvg { has, .. } => c.has_nvg = *has,
        _ => {}
    }
}

fn entity_of(op: &EngineOp) -> Option<u16> {
    match op {
        EngineOp::SetHealth { index, .. }
        | EngineOp::SetOrigin { index, .. }
        | EngineOp::SetVelocity { index, .. }
        | EngineOp::SetFlags { index, .. } => Some(*index),
        EngineOp::SetPlayerHealth { slot, .. } => Some(u16::from(*slot) + 1),
        _ => None,
    }
}

fn change_entity(e: &mut EntitySnap, op: &EngineOp) {
    match op {
        EngineOp::SetHealth { health, .. } | EngineOp::SetPlayerHealth { health, .. } => {
            e.health = *health;
        }
        EngineOp::SetOrigin { origin, .. } => e.origin = *origin,
        EngineOp::SetVelocity { velocity, .. } => e.velocity = *velocity,
        EngineOp::SetFlags { flags, .. } => e.flags = allowed_flags(e.flags, *flags),
        _ => {}
    }
}

/// The copy of the event, shared by all plugins, and beside it what differs for this one. It costs
/// a plugin that changes nothing nothing.
#[derive(Debug)]
pub struct View<'a> {
    event: &'a EngineSnapshot,
    /// The plugin's own copy, once a live call changed something.
    own: Option<Arc<EngineSnapshot>>,
    clients: Vec<ClientSnap>,
    entities: BTreeMap<u16, EntitySnap>,
    cvars: BTreeMap<String, String>,
}

impl<'a> View<'a> {
    pub fn new(event: &'a EngineSnapshot) -> Self {
        Self {
            event,
            own: None,
            clients: Vec::new(),
            entities: BTreeMap::new(),
            cvars: BTreeMap::new(),
        }
    }

    pub fn client(&self, slot: u8) -> Option<&ClientSnap> {
        let changed = self.clients.iter().find(|c| c.slot == slot);
        changed.or_else(|| (**self).client(slot))
    }

    pub fn entity(&self, index: u16) -> Option<&EntitySnap> {
        let changed = self.entities.get(&index);
        changed.or_else(|| self.entities_now().get(&index))
    }

    fn entities_now(&self) -> &BTreeMap<u16, EntitySnap> {
        &(**self).entities
    }

    pub fn cvar(&self, name: &str) -> Option<&String> {
        self.cvars.get(name).or_else(|| (**self).cvars.get(name))
    }

    /// Shows the plugin its own change before the engine has made it.
    pub fn own_change(&mut self, op: &EngineOp) {
        if let Some(slot) = client_of(op)
            && let Some(mut client) = self.client(slot).cloned()
        {
            change_client(&mut client, op);
            self.clients.retain(|c| c.slot != slot);
            self.clients.push(client);
        }
        if let Some(index) = entity_of(op)
            && let Some(mut entity) = self.entity(index).cloned()
        {
            change_entity(&mut entity, op);
            self.entities.insert(index, entity);
        }
        if let EngineOp::SetCvar { name, value } = op
            && (**self).cvars.contains_key(name)
        {
            self.cvars.insert(name.clone(), value.clone());
        }
    }

    /// After a live call: everything the plugin asked for before is done.
    pub fn refresh(&mut self, new: Refresh) {
        if new.is_empty() {
            return;
        }
        self.clients.clear();
        self.entities.clear();
        self.cvars.clear();
        if let Some(whole) = new.whole {
            self.own = Some(whole);
            return;
        }
        let event = self.event;
        let own = self.own.get_or_insert_with(|| Arc::new(event.clone()));
        Arc::make_mut(own).refresh(new);
    }
}

impl Deref for View<'_> {
    type Target = EngineSnapshot;

    fn deref(&self) -> &EngineSnapshot {
        self.own.as_deref().unwrap_or(self.event)
    }
}
