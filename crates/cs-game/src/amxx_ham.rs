//! The functions of entities that plugins call with `ExecuteHam` and that take or give more than
//! plain numbers.

use cs_amxx::ham::{HamItemInfo, HamValue};
use cs_amxx::natives::HamFunction;
use cs_amxx::natives_modules::decode_weapon_ent;
use cs_engine::{EdictId, EngineApi, EntTrace};

use crate::GameState;
use crate::bullets::{MultiDamage, trace_attack, trace_bleed};
use crate::entity::{UseType, body_target_of, use_entity};
use crate::weapons::core::give_ammo;
use crate::weapons::{WeaponId, item_info};

fn edict(eng: &EngineApi<'_>, index: i32) -> Option<EdictId> {
    let index = u16::try_from(index).ok()?;
    eng.entity_ids().into_iter().find(|id| id.index == index)
}

/// `None`: not one of the functions here.
pub(crate) fn run(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    function: HamFunction,
    entity: u16,
    args: &[HamValue],
    trace: Option<&EntTrace>,
) -> Option<HamValue> {
    use HamValue::{Entity, Float, Int, Text, Vector};
    let index = i32::from(entity);
    match (function, args) {
        (HamFunction::BodyTarget, [Vector(from)]) => {
            let id = edict(eng, index)?;
            Some(Vector(body_target_of(g, eng, id, *from)))
        }
        (HamFunction::GiveAmmo, [Int(count), Text(name), Int(max)]) => {
            let slot = entity.checked_sub(1).and_then(|s| u8::try_from(s).ok())?;
            g.players.get(usize::from(slot))?.as_ref()?;
            Some(Int(give_ammo(g, eng, slot, *count, Some(name), *max)))
        }
        (
            HamFunction::Use,
            [
                Entity(activator),
                Entity(caller),
                Int(use_type),
                Float(value),
            ],
        ) => {
            let id = edict(eng, index)?;
            let [activator, caller] =
                [activator, caller].map(|i| edict(eng, *i).filter(|_| *i > 0));
            let use_type = UseType::from_i32(*use_type);
            use_entity(g, eng, id, activator, caller, use_type, *value);
            Some(HamValue::None)
        }
        // The damage is only gathered, as in the original: it is dealt with that of a shot.
        (HamFunction::TraceAttack, [Entity(by), Float(damage), Vector(dir), _, Int(bits)]) => {
            let (id, by) = (edict(eng, index)?, edict(eng, *by).filter(|_| *by > 0));
            let mut gathered = MultiDamage::new(None);
            let bits = *bits as u32;
            trace_attack(g, eng, id, by, &mut gathered, *damage, *dir, trace?, bits);
            Some(HamValue::None)
        }
        (HamFunction::TraceBleed, [Float(damage), Vector(dir), _, Int(bits)]) => {
            let id = edict(eng, index)?;
            let end = trace?.trace.end_pos;
            trace_bleed(g, eng, id, *damage, *dir, end, *bits as u32);
            Some(HamValue::None)
        }
        (HamFunction::CsItemGetMaxSpeed, []) => {
            let (slot, weapon) = decode_weapon_ent(index)?;
            let p = g.players.get(usize::from(slot))?.as_ref()?;
            let (list, at) = p.find_item(WeaponId::from_i32(i32::from(weapon))?)?;
            let item = &p.items[list][at];
            Some(Float(item.behavior.max_speed(&item.weapon)))
        }
        _ => None,
    }
}

/// The six numbers of `cs_get_weapon_info`.
pub fn weapon_info(weapon: u8) -> Option<[i32; 6]> {
    let info = crate::weapons::weapon_info(WeaponId::from_i32(i32::from(weapon))?)?;
    Some([
        info.cost,
        info.clip_cost,
        info.buy_clip_size,
        info.gun_clip_size,
        info.max_rounds,
        info.ammo_type as i32,
    ])
}

pub(crate) fn weapon_item_info(weapon: u8) -> Option<HamItemInfo> {
    let info = item_info(WeaponId::from_i32(i32::from(weapon))?)?;
    Some(HamItemInfo {
        slot: info.slot,
        position: info.position,
        ammo1: info.ammo1.unwrap_or_default().to_string(),
        max_ammo1: info.max_ammo1,
        ammo2: info.ammo2.unwrap_or_default().to_string(),
        max_ammo2: info.max_ammo2,
        name: info.name.to_string(),
        max_clip: info.max_clip,
        id: info.id as i32,
        flags: info.flags,
        weight: info.weight,
    })
}
