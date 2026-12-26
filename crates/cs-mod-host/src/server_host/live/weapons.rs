//! The weapons of players, and the planted bomb.

use cs_game::weapons::WeaponId;

use super::*;

/// What a plugin only reads: it needs no permission, as the clips a player already tells.
pub(super) fn is_read(name: &str) -> bool {
    READS.iter().any(|f| f.0 == name)
}

macro_rules! weapon_fn {
    ($live:literal, $name:literal, |$c:ident| $body:block) => {
        ($live, Permission::Entities, Live, |call| {
            fn answer($c: &mut Call<'_, '_>) -> Answer {
                $body
            }
            named($name, answer(call))
        })
    };
}

/// A read of one carried weapon.
macro_rules! of_weapon {
    ($live:literal, $name:literal, |$c:ident, $slot:ident, $id:ident| $body:expr) => {
        weapon_fn!($live, $name, |$c| {
            let ($slot, $id) = $c.carried()?;
            $body
        })
    };
}

fn named(name: &str, answer: Answer) -> Answer {
    answer.map_err(|e| match e {
        LiveError::Value(why) => LiveError::value(format!("{name}: {why}")),
        e => e,
    })
}

pub(super) const READS: &[Function] = &[
    weapon_fn!("player_weapon", "player.weapon", |c| { c.player_weapon() }),
    of_weapon!("weapon_clip", "weapon.clip", |c, slot, id| {
        c.with_hooks(|_, h| Ok(LiveValue::Int(h.get_weapon_clip(slot, id).into())))
    }),
    of_weapon!("weapon_reserve", "weapon.reserve", |c, slot, id| {
        c.with_hooks(|_, h| Ok(LiveValue::Int(h.get_user_bpammo(slot, id).into())))
    }),
    of_weapon!("weapon_silenced", "weapon.silenced", |c, slot, id| {
        c.with_hooks(|_, h| Ok(LiveValue::Int(h.get_weapon_silen(slot, id).into())))
    }),
    of_weapon!("weapon_burst", "weapon.burst", |c, slot, id| {
        c.with_hooks(|_, h| Ok(LiveValue::Int(h.get_weapon_burst(slot, id).into())))
    }),
    // The id given to `register_custom_weapon`; nothing for a weapon of the game.
    of_weapon!("weapon_custom", "weapon.custom", |c, slot, id| {
        let id = WeaponId::from_i32(id.into());
        let name = c.game.as_deref().zip(id);
        let name = name.and_then(|(g, id)| g.custom_weapons.active_name_for(slot, id));
        Ok(name.map_or(LiveValue::None, |n| LiveValue::Text(n.to_string())))
    }),
    // A carried weapon is not an entity here; this is the number AMX Mod X plugins get for it.
    of_weapon!("weapon_number", "weapon.entity_number", |c, slot, id| {
        Ok(LiveValue::Int(cs_amxx::encode_weapon_ent(slot, id).into()))
    }),
    weapon_fn!("bomb", "mod.bomb", |c| {
        let bomb = c.eng.entity_ids().into_iter().find(|id| c.is_c4(*id));
        Ok(entity_value(bomb))
    }),
    weapon_fn!("c4_explode_time", "bomb.explode_time", |c| {
        let id = c.c4(0)?;
        let ent = id.index;
        let bits = c.with_hooks(|eng, h| h.ent_data(ent, eng, "m_flC4Blow", 0));
        Ok(LiveValue::Float(f32::from_bits(bits.unwrap_or(0) as u32)))
    }),
    weapon_fn!("c4_defuser", "bomb.defuser", |c| {
        let id = c.c4(0)?;
        let ent = id.index;
        let by = c.with_hooks(|eng, h| h.ent_data(ent, eng, "m_pBombDefuser", 0));
        let slot = by.filter(|ent| *ent > 0).map(|ent| ent - 1);
        Ok(slot.map_or(LiveValue::None, |s| LiveValue::Int(s.into())))
    }),
];

pub(super) const FUNCTIONS: &[Function] = &[
    of_weapon!("weapon_set_clip", "weapon.clip", |c, slot, id| {
        let clip = c.amount(2)?;
        c.with_hooks(|_, h| h.set_weapon_clip(slot, id, clip));
        c.changed_weapon(slot)
    }),
    of_weapon!("weapon_set_reserve", "weapon.reserve", |c, slot, id| {
        let amount = c.amount(2)?;
        c.with_hooks(|eng, h| h.set_user_bpammo(slot, eng, id, amount));
        c.changed_weapon(slot)
    }),
    of_weapon!("weapon_set_silenced", "weapon.silenced", |c, slot, id| {
        let on = c.int(2)? != 0;
        if ![CSW_USP, CSW_M4A1].contains(&id) {
            return Err(LiveError::value(
                "only the USP and the M4A1 have a silencer".to_string(),
            ));
        }
        c.with_hooks(|_, h| h.set_weapon_silen(slot, id, on));
        c.changed_weapon(slot)
    }),
    of_weapon!("weapon_set_burst", "weapon.burst", |c, slot, id| {
        let on = c.int(2)? != 0;
        if ![CSW_GLOCK18, CSW_FAMAS].contains(&id) {
            return Err(LiveError::value(
                "only the Glock and the FAMAS fire in bursts".to_string(),
            ));
        }
        c.with_hooks(|_, h| h.set_weapon_burst(slot, id, on));
        c.changed_weapon(slot)
    }),
    weapon_fn!("player_hold_fire", "player.hold_fire", |c| {
        let slot = c.known_player(0)?;
        // The client gets this time, too, and does not foresee a shot in it.
        let time = c.float(1)?.clamp(0.0, 60.0).to_bits() as i32;
        let ent = u16::from(slot) + 1;
        c.with_hooks(|eng, h| h.set_ent_data(ent, eng, "m_flNextAttack", 0, time));
        c.changed_weapon(slot)
    }),
    // `cs_set_c4_defusing`: the game's own `m_bStartDefuse`.
    weapon_fn!("c4_set_defusing", "bomb.set_defusing", |c| {
        let id = c.c4(0)?;
        let on = c.int(1)? != 0;
        let ent = id.index;
        c.with_hooks(|eng, h| h.set_ent_data(ent, eng, "m_bStartDefuse", 0, i32::from(on)));
        c.touched.entity(ent);
        Ok(LiveValue::None)
    }),
    weapon_fn!("c4_set_explode_time", "bomb.explode_time", |c| {
        let id = c.c4(0)?;
        let time = c.float(1)?;
        let ent = id.index;
        c.with_hooks(|eng, h| h.set_ent_data(ent, eng, "m_flC4Blow", 0, time.to_bits() as i32));
        c.touched.entity(ent);
        Ok(LiveValue::None)
    }),
];

const CSW_FAMAS: u8 = 15;
const CSW_USP: u8 = 16;
const CSW_GLOCK18: u8 = 17;
const CSW_M4A1: u8 = 22;

impl Call<'_, '_> {
    /// The weapons a player carries, one bit for each id.
    pub(super) fn carries(&mut self, slot: u8) -> u32 {
        self.with_hooks(|_, h| h.user_weapons(slot))
    }

    /// The player and the weapon of the arguments, who must carry it.
    fn carried(&mut self) -> Result<(u8, u8), LiveError> {
        let slot = self.known_player(0)?;
        let id = self.weapon_id(1)?;
        if self.carries(slot) & (1 << id) == 0 {
            return Err(LiveError::value(format!(
                "Player {} does not carry weapon {id}",
                slot + 1
            )));
        }
        Ok((slot, id))
    }

    pub(super) fn weapon_id(&self, at: usize) -> Result<u8, LiveError> {
        let id = self.int(at)?;
        u8::try_from(id)
            .ok()
            .filter(|id| (1..=30).contains(id))
            .ok_or_else(|| LiveError::value(format!("Invalid weapon id {id}")))
    }

    /// The weapon asked for, or the one in the hands: `[slot, id]`, nothing when not carried.
    fn player_weapon(&mut self) -> Answer {
        let slot = self.known_player(0)?;
        let id = match self.arg(1) {
            LiveValue::None => {
                let (held, _, _) = self.with_hooks(|_, h| h.get_active_weapon(slot));
                u8::try_from(held).ok().filter(|id| *id != 0)
            }
            _ => Some(self.weapon_id(1)?),
        };
        let carried = id.filter(|id| self.carries(slot) & (1 << id) != 0);
        Ok(carried.map_or(LiveValue::None, |id| {
            LiveValue::List(vec![LiveValue::Int(slot.into()), LiveValue::Int(id.into())])
        }))
    }

    fn amount(&self, at: usize) -> Result<i32, LiveError> {
        let n = self.int(at)?;
        i32::try_from(n)
            .ok()
            .filter(|n| *n >= 0)
            .ok_or_else(|| self.wrong(at, "a number from 0 up"))
    }

    fn changed_weapon(&mut self, slot: u8) -> Answer {
        self.touched.client(slot);
        Ok(LiveValue::None)
    }

    pub(super) fn is_c4(&mut self, id: EdictId) -> bool {
        let ent = id.index;
        self.is_class(id, "grenade")
            && self.with_hooks(|eng, h| h.ent_data(ent, eng, "m_bIsC4", 0)) == Some(1)
    }

    /// The planted bomb of an entity argument.
    fn c4(&mut self, at: usize) -> Result<EdictId, LiveError> {
        let id = self.entity(at)?;
        match self.is_c4(id) {
            true => Ok(id),
            false => Err(LiveError::value(format!("Entity {} is not C4!", id.index))),
        }
    }
}
