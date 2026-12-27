//! What the game knows of a weapon or a piece of equipment.

use super::*;

pub(super) const FUNCTIONS: &[Function] =
    &[("item_info", Permission::Entities, Live, |c| c.item_info())];

/// `WeaponId::ShieldGun`.
const SHIELD: i64 = 99;

/// What anybody may ask.
pub(super) fn is_read(name: &str) -> bool {
    name == "item_info"
}

impl Call<'_, '_> {
    /// `item_info(number or name)`: `[id, name, alias, other alias, kind, price, price of a clip,
    /// rounds in a bought clip, clip, reserve, ammo, slot, position, weight, flags]`.
    fn item_info(&mut self) -> Answer {
        // The shield is number 99 to the game, as in `Player.weapons`, and 35 to AMX Mod X.
        let item = match self.arg(0) {
            LiveValue::Int(SHIELD) => cs_amxx::item_named("shield"),
            LiveValue::Int(id) => i32::try_from(*id).ok().and_then(cs_amxx::item),
            LiveValue::Text(name) => cs_amxx::item_named(name),
            _ => return Err(self.wrong(0, "the number or the name of an item")),
        };
        let Some(item) = item else {
            return Ok(LiveValue::None);
        };
        let id = match item.name {
            "weapon_shield" => SHIELD,
            _ => item.id.into(),
        };
        let weapon = u8::try_from(id).unwrap_or_default();
        // The game has these in tables that do not change.
        let shop = cs_game::amxx_hooks::weapon_info(weapon);
        let held = cs_game::amxx_hooks::weapon_item_info(weapon);
        let [price, clip_price, bought, clip, reserve, _] = shop.unwrap_or_default();
        let held = held.unwrap_or_default();
        Ok(LiveValue::List(vec![
            id.into(),
            item.name.into(),
            item.alias.into(),
            item.other_alias.into(),
            item.kind.into(),
            price.into(),
            clip_price.into(),
            bought.into(),
            clip.into(),
            reserve.into(),
            held.ammo1.into(),
            held.slot.into(),
            held.position.into(),
            held.weight.into(),
            held.flags.into(),
        ]))
    }
}
