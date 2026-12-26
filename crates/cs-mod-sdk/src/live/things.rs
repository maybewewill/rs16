//! Hostages, the weapons that lie in a map and the boxes that players drop. Reading needs no
//! permission, changing `entities`. Times are server times.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;
use crate::live::Entity;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hostage {
    /// The number in the map, from 1.
    pub number: i32,
    /// Whom it follows.
    pub leader: Option<Entity>,
    pub last_use: f32,
    /// Before this time a player cannot use it.
    pub next_use: f32,
}

impl FromLive for Hostage {
    fn from_live(value: LiveValue) -> Option<Self> {
        let mut all = Vec::<LiveValue>::from_live(value)?.into_iter();
        Some(Self {
            number: i32::from_live(all.next()?)?,
            leader: Option::from_live(all.next()?)?,
            last_use: f32::from_live(all.next()?)?,
            next_use: f32::from_live(all.next()?)?,
        })
    }
}

fn two(all: Vec<i32>) -> Answer<(i32, i32)> {
    match all.as_slice() {
        &[a, b] => Ok((a, b)),
        _ => Err("the server answered with something else".into()),
    }
}

impl Entity {
    /// Of a `hostage_entity`.
    pub fn hostage(self, host: &mut impl HostBridge) -> Answer<Hostage> {
        ask(host, "hostage", &[self.into()])
    }

    /// The hostage follows somebody, or nobody.
    pub fn set_hostage_leader(
        self,
        host: &mut impl HostBridge,
        leader: Option<Entity>,
    ) -> Answer<()> {
        let leader = leader.map_or(LiveValue::None, Into::into);
        ask(host, "hostage_set_leader", &[self.into(), leader])
    }

    pub fn set_hostage_last_use(self, host: &mut impl HostBridge, time: f32) -> Answer<()> {
        ask(host, "hostage_set_last_use", &[self.into(), time.into()])
    }

    pub fn set_hostage_next_use(self, host: &mut impl HostBridge, time: f32) -> Answer<()> {
        ask(host, "hostage_set_next_use", &[self.into(), time.into()])
    }

    /// What an `armoury_entity` gives and how many there are of it.
    pub fn armoury(self, host: &mut impl HostBridge) -> Answer<(i32, i32)> {
        ask(host, "armoury", &[self.into()]).and_then(two)
    }

    /// `count` `None` leaves the number as it is.
    pub fn set_armoury(
        self,
        host: &mut impl HostBridge,
        item: i32,
        count: Option<u32>,
    ) -> Answer<()> {
        let count = count.map_or(LiveValue::None, Into::into);
        ask(host, "armoury_set", &[self.into(), item.into(), count])
    }

    /// The first weapon in a `weaponbox` and the rounds in its clip; `None` when only ammo is in it.
    pub fn box_weapon(self, host: &mut impl HostBridge) -> Answer<Option<(i32, i32)>> {
        let all: Option<Vec<i32>> = ask(host, "box_weapon", &[self.into()])?;
        all.map(two).transpose()
    }
}

/// Whether players get a knife when they spawn.
pub fn knives_given(host: &mut impl HostBridge) -> Answer<bool> {
    ask(host, "knives_get", &[])
}

/// It holds until the map changes.
pub fn give_knives(host: &mut impl HostBridge, yes: bool) -> Answer<()> {
    ask(host, "knives_set", &[yes.into()])
}
