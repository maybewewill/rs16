//! What the game knows of a weapon or a piece of equipment.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemInfo {
    /// The number, `CSW_*` for a weapon.
    pub id: i32,
    /// The class of its entity; empty for night vision and ammo.
    pub name: String,
    /// The names of the buy command; empty for what is not sold.
    pub alias: String,
    pub other_alias: String,
    /// `pistol`, `grenade`, `smg`, `shotgun`, `machinegun`, `rifle`, `sniper`, `knife`, `c4`,
    /// `shield` or `equipment`.
    pub kind: String,
    /// What follows is 0 for what is no gun.
    pub price: i32,
    pub clip_price: i32,
    /// Rounds that come with one bought clip.
    pub clip_bought: i32,
    pub clip: i32,
    /// The most rounds a player carries for it.
    pub reserve: i32,
    /// The name of its ammo, `762Nato`.
    pub ammo: String,
    /// Where it stands in the list of the HUD.
    pub slot: i32,
    pub position: i32,
    pub weight: i32,
    pub flags: i32,
}

impl FromLive for ItemInfo {
    fn from_live(value: LiveValue) -> Option<Self> {
        let mut all = Vec::<LiveValue>::from_live(value)?.into_iter();
        Some(Self {
            id: i32::from_live(all.next()?)?,
            name: String::from_live(all.next()?)?,
            alias: String::from_live(all.next()?)?,
            other_alias: String::from_live(all.next()?)?,
            kind: String::from_live(all.next()?)?,
            price: i32::from_live(all.next()?)?,
            clip_price: i32::from_live(all.next()?)?,
            clip_bought: i32::from_live(all.next()?)?,
            clip: i32::from_live(all.next()?)?,
            reserve: i32::from_live(all.next()?)?,
            ammo: String::from_live(all.next()?)?,
            slot: i32::from_live(all.next()?)?,
            position: i32::from_live(all.next()?)?,
            weight: i32::from_live(all.next()?)?,
            flags: i32::from_live(all.next()?)?,
        })
    }
}

/// By its number or its name: `ak47`, `weapon_ak47`, `cv47`, `item_kevlar`, `vest`. `None` if the
/// game has no such item. The prices are those of the game; a plugin that changes them tells it
/// itself.
pub fn item(host: &mut impl HostBridge, item: impl Into<LiveValue>) -> Answer<Option<ItemInfo>> {
    ask(host, "item_info", &[item.into()])
}
