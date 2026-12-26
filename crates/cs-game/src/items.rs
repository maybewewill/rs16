//! Map ammo boxes (`ammo_*`) and world equipment items (`item_kevlar`,
//! `item_assaultsuit`) ported from ReGameDLL_CS (`weapons.cpp`, `items.cpp`).

use cs_engine::consts::{MOVETYPE_TOSS, SOLID_NOT, SOLID_TRIGGER};
use cs_engine::{EdictId, EngineApi};
use glam::Vec3;

use crate::GameState;
use crate::buy::{ArmorItem, give_armor_item};
use crate::entity::{GameEntity, util_remove};
use crate::inventory::SF_NORESPAWN;
use crate::player::{ATTN_NORM, ArmorType, CHAN_ITEM, EF_NODRAW, PITCH_NORM, player_slot};
use crate::weapons::core::give_ammo;
use crate::weapons::max_ammo_carry;

/// Seconds a box of ammo exists: `CBasePlayerAmmo::Spawn` (`mp.dll 0x100c1140`) lets every one
/// remove itself after 2 s in multiplayer, so the ones of a map are gone when the players join.
const AMMO_LIFE: f64 = 2.0;

/// Ground ammo pickup (`ammo_9mm`, `ammo_556nato`, etc.).
#[derive(Clone)]
pub(crate) struct AmmoPickupEntity {
    class: &'static str,
    ammo_name: &'static str,
    model: &'static str,
    amount: i32,
    picked_up: bool,
}

/// Plays a sound that retail emits on a weapon the player carries (`EMIT_SOUND(ENT(pev), ...)`).
/// A carried weapon is an entity that follows its owner there; ours is not, so one without a
/// model stands in for it for 0.1 s. That keeps the sound off the player's own channels.
pub(crate) fn carried_item_sound(eng: &mut EngineApi<'_>, slot: u8, channel: u8, sample: &str) {
    let player = eng.client_edict(slot);
    let origin = eng.ent(player).map_or(Vec3::ZERO, |v| v.origin);
    let Some(id) = eng.create_entity(CarriedSound.classname()) else {
        return;
    };
    let now = eng.time();
    if let Some(v) = eng.ent_mut(id) {
        v.origin = origin;
        v.nextthink = now + 0.1;
    }
    eng.emit_sound(id, channel, sample, 1.0, ATTN_NORM, PITCH_NORM);
    crate::entity::attach(eng, id, Box::new(CarriedSound));
}

#[derive(Clone)]
struct CarriedSound;

impl GameEntity for CarriedSound {
    fn classname(&self) -> &'static str {
        "info_target"
    }

    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        util_remove(eng, id);
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        util_remove(eng, id);
    }
}

/// `GiveNamedItem("ammo_...")` as `BuyGunAmmo` uses it: the ammo is an entity at the player's
/// feet that the player touches at once, so the pickup sound comes from that entity
/// (`AddAmmo`, mp.dll `0x10055d90`..: `EMIT_SOUND(ENT(pev), ...)`) and two clips bought in a row
/// do not cut each other's sound off. `CBasePlayerAmmo::DefaultTouch` (`0x100beac0`) then
/// removes it 0.1 s later. Nobody sees it: `GiveNamedItem` sets `EF_NODRAW` (`0x10097496`).
pub(crate) fn bought_ammo_sound(eng: &mut EngineApi<'_>, slot: u8, classname: &str) {
    let player = eng.client_edict(slot);
    let origin = eng.ent(player).map_or(Vec3::ZERO, |v| v.origin);
    let Some(mut item) = AmmoPickupEntity::for_class(classname) else {
        return;
    };
    let Some(id) = eng.create_entity(item.class) else {
        return;
    };
    if let Some(v) = eng.ent_mut(id) {
        v.origin = origin;
        v.spawnflags |= SF_NORESPAWN;
    }
    item.spawn(eng, id, &[]);
    item.picked_up = true;
    eng.emit_sound(
        id,
        CHAN_ITEM,
        "items/9mmclip1.wav",
        1.0,
        ATTN_NORM,
        PITCH_NORM,
    );
    let now = eng.time();
    if let Some(v) = eng.ent_mut(id) {
        v.effects |= EF_NODRAW;
        v.nextthink = now + 0.1;
    }
    crate::entity::attach(eng, id, Box::new(item));
}

/// `GiveNamedItem` of an `ammo_*` class; false when the player has no room for it.
pub(crate) fn give_ammo_item(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
    classname: &str,
) -> bool {
    let Some(item) = AmmoPickupEntity::for_class(classname) else {
        return false;
    };
    let max = max_ammo_carry(item.ammo_name);
    let given = give_ammo(g, eng, slot, item.amount, Some(item.ammo_name), max) != -1;
    if given {
        bought_ammo_sound(eng, slot, classname);
    }
    given
}

impl AmmoPickupEntity {
    pub(crate) fn for_class(classname: &str) -> Option<Self> {
        // Retail `mp.dll` (`0x10055e50..0x10055eef`): `ammo_buckshot` uses `models/w_shotbox.mdl`
        // (`0x10055e70`/`0x10055ec0`); the other nine `ammo_*` classes share `0x10055e50`/`0x10055e90`
        // and use `models/w_9mmclip.mdl`.
        let (class, ammo_name, model, amount) = match classname {
            "ammo_338magnum" => ("ammo_338magnum", "338Magnum", "models/w_9mmclip.mdl", 10),
            "ammo_357sig" => ("ammo_357sig", "357SIG", "models/w_9mmclip.mdl", 13),
            "ammo_45acp" => ("ammo_45acp", "45acp", "models/w_9mmclip.mdl", 12),
            "ammo_50ae" => ("ammo_50ae", "50AE", "models/w_9mmclip.mdl", 7),
            "ammo_556nato" => ("ammo_556nato", "556Nato", "models/w_9mmclip.mdl", 30),
            "ammo_556natobox" => ("ammo_556natobox", "556NatoBox", "models/w_9mmclip.mdl", 30),
            "ammo_57mm" => ("ammo_57mm", "57mm", "models/w_9mmclip.mdl", 50),
            "ammo_762nato" => ("ammo_762nato", "762Nato", "models/w_9mmclip.mdl", 30),
            "ammo_9mm" => ("ammo_9mm", "9mm", "models/w_9mmclip.mdl", 30),
            "ammo_buckshot" => ("ammo_buckshot", "buckshot", "models/w_shotbox.mdl", 8),
            _ => return None,
        };
        Some(Self {
            class,
            ammo_name,
            model,
            amount,
            picked_up: false,
        })
    }
}

impl GameEntity for AmmoPickupEntity {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        let _ = eng.precache_model(self.model);
        let _ = eng.precache_sound("items/9mmclip1.wav");
        eng.set_model(id, self.model);
        eng.set_size(
            id,
            Vec3::new(-16.0, -16.0, 0.0),
            Vec3::new(16.0, 16.0, 16.0),
        );
        let now = eng.time();
        self.picked_up = false;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_TRIGGER;
            v.movetype = MOVETYPE_TOSS;
            v.effects &= !EF_NODRAW;
            v.nextthink = now + AMMO_LIFE;
        }
        eng.link_entity(id, false);
        true
    }

    /// `CBasePlayerAmmo::DefaultTouch` (`0x100beac0`): who can take the ammo does, and the box is
    /// removed 0.1 s later.
    fn touch(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        if self.picked_up {
            return;
        }
        let Some(slot) = player_slot(g, eng, other) else {
            return;
        };
        if !g.players[slot].as_ref().is_some_and(|p| p.alive) {
            return;
        }
        let max_carry = max_ammo_carry(self.ammo_name);
        if give_ammo(
            g,
            eng,
            slot as u8,
            self.amount,
            Some(self.ammo_name),
            max_carry,
        ) == -1
        {
            return;
        }
        self.picked_up = true;
        eng.emit_sound(
            id,
            CHAN_ITEM,
            "items/9mmclip1.wav",
            1.0,
            ATTN_NORM,
            PITCH_NORM,
        );
        let now = eng.time();
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = now + 0.1;
        }
    }

    /// `SUB_Remove`.
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        util_remove(eng, id);
    }
}

/// Armor vest (`item_kevlar`, `CItemKevlar`) or vest+helmet (`item_assaultsuit`, `CItemAssaultSuit`).
#[derive(Clone)]
pub(crate) struct ItemArmor {
    assault: bool,
    picked_up: bool,
}

impl ItemArmor {
    pub(crate) fn new(assault: bool) -> Self {
        Self {
            assault,
            picked_up: false,
        }
    }
}

impl GameEntity for ItemArmor {
    fn classname(&self) -> &'static str {
        if self.assault {
            "item_assaultsuit"
        } else {
            "item_kevlar"
        }
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        let model = if self.assault {
            "models/w_assault.mdl"
        } else {
            "models/w_kevlar.mdl"
        };
        let _ = eng.precache_model(model);
        let _ = eng.precache_sound("items/ammopickup2.wav");
        eng.set_model(id, model);
        eng.set_size(
            id,
            Vec3::new(-16.0, -16.0, 0.0),
            Vec3::new(16.0, 16.0, 16.0),
        );
        self.picked_up = false;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_TRIGGER;
            v.movetype = MOVETYPE_TOSS;
            v.effects &= !EF_NODRAW;
        }
        eng.link_entity(id, false);
        true
    }

    fn touch(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        if self.picked_up {
            return;
        }
        let Some(slot) = player_slot(g, eng, other) else {
            return;
        };
        let Some(p) = g.players[slot].as_ref() else {
            return;
        };
        if !p.alive {
            return;
        }
        if self.assault {
            if p.kevlar == ArmorType::VestHelm && p.armor >= 100.0 {
                return;
            }
            give_armor_item(g, eng, slot as u8, ArmorItem::AssaultSuit);
        } else {
            if p.armor >= 100.0 {
                return;
            }
            give_armor_item(g, eng, slot as u8, ArmorItem::Kevlar);
        }
        self.picked_up = true;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.effects |= EF_NODRAW;
        }
        eng.link_entity(id, false);
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.picked_up = false;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_TRIGGER;
            v.effects &= !EF_NODRAW;
        }
        eng.link_entity(id, false);
    }
}
