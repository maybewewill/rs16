//! The names of weapons and equipment (`cs_get_item_id` and its kin), by the list of buy aliases
//! that comes with AMX Mod X (`BuyAliases` in `game.cstrike.txt`).

use crate::natives::AmxxHostState;
use crate::natives_modules::csw_to_weapon_name;
use crate::players;
use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm};

struct Item {
    alias: &'static str,
    /// The second name of the alias; empty for none.
    other: &'static str,
    id: i32,
    /// `CS_WEAPONCLASS_*`.
    class: i32,
    /// The class of what is not a weapon to the list of weapons.
    classname: &'static str,
}

macro_rules! items {
    ($(($alias:literal, $other:literal, $id:literal, $class:literal, $classname:literal),)*) => {
        &[$(Item {
            alias: $alias,
            other: $other,
            id: $id,
            class: $class,
            classname: $classname,
        },)*]
    };
}

const ITEMS: &[Item] = items! {
    ("p228", "228compact", 1, 2, ""),
    ("scout", "", 3, 8, ""),
    ("xm1014", "autoshotgun", 5, 5, ""),
    ("mac10", "", 7, 4, ""),
    ("aug", "bullpup", 8, 7, ""),
    ("elites", "", 10, 2, ""),
    ("fn57", "fiveseven", 11, 2, ""),
    ("ump45", "", 12, 4, ""),
    ("sg550", "krieg550", 13, 8, ""),
    ("galil", "defender", 14, 7, ""),
    ("famas", "clarion", 15, 7, ""),
    ("usp", "km45", 16, 2, ""),
    ("glock", "9x19mm", 17, 2, ""),
    ("awp", "magnum", 18, 8, ""),
    ("mp5", "smg", 19, 4, ""),
    ("m249", "", 20, 6, ""),
    ("m3", "12gauge", 21, 5, ""),
    ("m4a1", "", 22, 7, ""),
    ("tmp", "mp", 23, 4, ""),
    ("g3sg1", "d3au1", 24, 8, ""),
    ("deagle", "nighthawk", 26, 2, ""),
    ("sg552", "krieg552", 27, 7, ""),
    ("ak47", "cv47", 28, 7, ""),
    ("p90", "c90", 30, 4, ""),
    ("hegren", "", 4, 3, ""),
    ("sgren", "", 9, 3, ""),
    ("flash", "", 25, 3, ""),
    ("vest", "", 31, 0, "item_kevlar"),
    ("vesthelm", "", 32, 0, "item_assaultsuit"),
    ("defuser", "", 33, 0, "item_thighpack"),
    ("nvgs", "", 34, 0, ""),
    ("shield", "", 35, 2, "weapon_shield"),
    ("primammo", "buyammo1", 36, 0, ""),
    ("secammo", "buyammo2", 37, 0, ""),
};

/// `CSI_GLOCK`, `CSI_GLOCK18`, `CSI_SHIELD`, `CSI_MAX_COUNT` and `CSI_SHIELDGUN`.
const GLOCK: i32 = 2;
const GLOCK18: i32 = 17;
const SHIELD: i32 = 35;
const ITEM_COUNT: i32 = 38;
const SHIELDGUN: i32 = 99;

fn by_alias(name: &str) -> Option<&'static Item> {
    let named = |i: &&Item| i.alias == name;
    let other = |i: &&Item| !i.other.is_empty() && i.other == name;
    let mut items = ITEMS.iter();
    items
        .find(named)
        .or_else(|| ITEMS.iter().find(other))
        .filter(|_| !name.is_empty())
}

fn class_of(id: i32) -> i32 {
    ITEMS.iter().find(|i| i.id == id).map_or(0, |i| i.class)
}

/// The number and the class of an item by its alias or its entity class, with or without what
/// stands before it.
fn by_name(name: &str) -> Option<(i32, i32)> {
    let short = name
        .strip_prefix("weapon_")
        .or_else(|| name.strip_prefix("item_"))
        .unwrap_or(name);
    let is_weapon =
        |id: &i32| csw_to_weapon_name(*id).and_then(|n| n.strip_prefix("weapon_")) == Some(short);
    if let Some(id) = (1..=30).find(is_weapon) {
        return Some((id, class_of(id)));
    }
    let carried = |i: &&Item| i.classname.strip_prefix("item_") == Some(short);
    let item = ITEMS.iter().find(carried).or_else(|| by_alias(short))?;
    Some((item.id, item.class))
}

/// A weapon or a piece of equipment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamedItem {
    pub id: i32,
    /// The class of its entity; empty for night vision and ammo.
    pub name: &'static str,
    /// The names of the buy command; empty for what is not sold.
    pub alias: &'static str,
    pub other_alias: &'static str,
    /// `pistol`, `rifle`...; `equipment` for what is no weapon.
    pub kind: &'static str,
}

pub fn item(id: i32) -> Option<NamedItem> {
    const KINDS: [&str; 9] = [
        "equipment",
        "knife",
        "pistol",
        "grenade",
        "smg",
        "shotgun",
        "machinegun",
        "rifle",
        "sniper",
    ];
    let listed = ITEMS.iter().find(|i| i.id == id);
    let weapon = csw_to_weapon_name(id);
    if listed.is_none() && weapon.is_none() {
        return None;
    }
    let carried = listed.map_or("", |i| i.classname);
    Some(NamedItem {
        id,
        name: weapon.unwrap_or(carried),
        alias: listed.map_or("", |i| i.alias),
        other_alias: listed.map_or("", |i| i.other),
        kind: match id {
            6 => "c4",
            29 => "knife",
            35 => "shield",
            _ => KINDS[class_of(id) as usize],
        },
    })
}

/// The item of an alias or an entity class, with or without what stands before it.
pub fn item_named(name: &str) -> Option<NamedItem> {
    item(by_name(name)?.0)
}

/// Writes text into a buffer whose size is the parameter after it.
fn put(vm: &mut PawnVm, p: i32, index: usize, text: &str) -> Result<(), AmxError> {
    if vm.param_or(p, index + 1, 0)? > 0 {
        players::put(vm, p, index, text.as_bytes())?;
    }
    Ok(())
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("cs_get_item_id", |_: &mut AmxxHostState, vm, p| {
        let Some((id, class)) = by_name(&vm.param_string(p, 1)?) else {
            return Ok(0);
        };
        if vm.param_count(p)? >= 2 {
            vm.write_cell(vm.param(p, 2)?, class)?;
        }
        Ok(id)
    }),
    ("cs_get_item_alias", |_, vm, p| {
        let id = match vm.param(p, 1)? {
            SHIELDGUN => SHIELD,
            GLOCK => GLOCK18,
            id if (1..ITEM_COUNT).contains(&id) => id,
            id => return Err(AmxError::Native(format!("Invalid item id: {id}"))),
        };
        let item = ITEMS.iter().find(|i| i.id == id);
        put(vm, p, 2, item.map_or("", |i| i.alias))?;
        put(vm, p, 4, item.map_or("", |i| i.other))?;
        Ok(i32::from(item.is_some()))
    }),
    ("cs_get_translated_item_alias", |_, vm, p| {
        let alias = vm.param_string(p, 1)?;
        let item = by_alias(&alias);
        // Goggles and ammo have no entity class; the original reads past its list of weapons.
        let name = match item {
            Some(i) if !i.classname.is_empty() => i.classname,
            Some(i) => csw_to_weapon_name(i.id).unwrap_or(&alias),
            None => &alias,
        };
        put(vm, p, 2, name)?;
        Ok(i32::from(item.is_some()))
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lead_to_the_item_of_the_list() {
        assert_eq!(by_name("weapon_ak47"), Some((28, 7)));
        assert_eq!(by_name("elites"), Some((10, 2)));
        assert_eq!(by_name("elite"), Some((10, 2)));
        assert_eq!(by_name("smg"), Some((19, 4)));
        assert_eq!(by_name("item_kevlar"), Some((31, 0)));
        assert_eq!(by_name("weapon_shield"), Some((35, 2)));
        assert_eq!(by_name("knife"), Some((29, 0)));
        assert_eq!(by_name("AK47"), None);
        assert_eq!(by_name(""), None);
        assert_eq!(by_alias("9x19mm").map(|i| i.id), Some(17));
        assert_eq!(by_alias("glock18").map(|i| i.id), None);
    }

    #[test]
    fn an_item_says_what_it_is() {
        let of = |id| item(id).map(|i| (i.name, i.alias, i.kind));
        assert_eq!(of(28), Some(("weapon_ak47", "ak47", "rifle")));
        assert_eq!(of(29), Some(("weapon_knife", "", "knife")));
        assert_eq!(of(6), Some(("weapon_c4", "", "c4")));
        assert_eq!(of(31), Some(("item_kevlar", "vest", "equipment")));
        assert_eq!(of(35), Some(("weapon_shield", "shield", "shield")));
        assert_eq!(of(36), Some(("", "primammo", "equipment")));
        assert_eq!((of(0), of(2), of(38)), (None, None, None));
        assert_eq!(item_named("clarion").map(|i| i.id), Some(15));
    }
}
