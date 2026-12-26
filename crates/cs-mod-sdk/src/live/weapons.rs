//! The weapons of players, and the planted bomb.

use cs_mod_api::LiveValue;

use super::{Answer, Entity, ask};
use crate::{HostBridge, Player};

/// One weapon a player carries, by its `CSW_*` id.
#[derive(Debug, Clone, Copy)]
pub struct Weapon {
    pub player: Player,
    pub id: u8,
}

impl Player {
    /// The carried weapon with this id, or the one in the hands for `None`.
    pub fn weapon(self, host: &mut impl HostBridge, id: Option<u8>) -> Answer<Option<Weapon>> {
        let slot = LiveValue::Entity(i64::from(self.0) + 1);
        let id = id.map_or(LiveValue::None, |id| LiveValue::Int(id.into()));
        let all: Option<Vec<i32>> = ask(host, "player_weapon", &[slot, id])?;
        Ok(all.and_then(|all| match all.as_slice() {
            [slot, id] => Some(Weapon {
                player: Player(*slot as u8),
                id: *id as u8,
            }),
            _ => None,
        }))
    }

    /// The weapon in the hands does nothing for so long.
    pub fn hold_fire(self, host: &mut impl HostBridge, seconds: f32) -> Answer<()> {
        let player = LiveValue::Entity(i64::from(self.0) + 1);
        ask(host, "player_hold_fire", &[player, seconds.into()])
    }
}

impl Weapon {
    fn args(self) -> [LiveValue; 2] {
        [
            LiveValue::Entity(i64::from(self.player.0) + 1),
            LiveValue::Int(self.id.into()),
        ]
    }

    fn set(self, host: &mut impl HostBridge, name: &str, value: i64) -> Answer<()> {
        let [player, id] = self.args();
        ask(host, name, &[player, id, LiveValue::Int(value)])
    }

    pub fn clip(self, host: &mut impl HostBridge) -> Answer<i32> {
        ask(host, "weapon_clip", &self.args())
    }

    /// The id given to `register_custom_weapon`; `None` for a weapon of the game.
    pub fn custom(self, host: &mut impl HostBridge) -> Answer<Option<String>> {
        ask(host, "weapon_custom", &self.args())
    }

    /// The ammunition beside the clip.
    pub fn reserve(self, host: &mut impl HostBridge) -> Answer<i32> {
        ask(host, "weapon_reserve", &self.args())
    }

    pub fn silenced(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "weapon_silenced", &self.args())
    }

    pub fn burst(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "weapon_burst", &self.args())
    }

    /// The number AMX Mod X plugins know it by.
    pub fn entity_number(self, host: &mut impl HostBridge) -> Answer<i32> {
        ask(host, "weapon_number", &self.args())
    }

    pub fn set_clip(self, host: &mut impl HostBridge, clip: i32) -> Answer<()> {
        self.set(host, "weapon_set_clip", clip.into())
    }

    pub fn set_reserve(self, host: &mut impl HostBridge, amount: i32) -> Answer<()> {
        self.set(host, "weapon_set_reserve", amount.into())
    }

    pub fn set_silenced(self, host: &mut impl HostBridge, on: bool) -> Answer<()> {
        self.set(host, "weapon_set_silenced", on.into())
    }

    pub fn set_burst(self, host: &mut impl HostBridge, on: bool) -> Answer<()> {
        self.set(host, "weapon_set_burst", on.into())
    }
}

/// The planted bomb, if there is one.
pub fn bomb(host: &mut impl HostBridge) -> Answer<Option<Entity>> {
    ask(host, "bomb", &[])
}

impl Entity {
    /// When the planted bomb goes off, in server time.
    pub fn explode_time(self, host: &mut impl HostBridge) -> Answer<f32> {
        ask(host, "c4_explode_time", &[LiveValue::Entity(self.0)])
    }

    pub fn set_explode_time(self, host: &mut impl HostBridge, time: f32) -> Answer<()> {
        let args = [LiveValue::Entity(self.0), LiveValue::Float(time)];
        ask(host, "c4_set_explode_time", &args)
    }

    /// `false` throws away the time the defuser has spent.
    pub fn set_defusing(self, host: &mut impl HostBridge, on: bool) -> Answer<()> {
        let args = [LiveValue::Entity(self.0), LiveValue::Int(on.into())];
        ask(host, "c4_set_defusing", &args)
    }

    /// Who defuses the planted bomb now.
    pub fn defuser(self, host: &mut impl HostBridge) -> Answer<Option<Player>> {
        let slot: Option<i32> = ask(host, "c4_defuser", &[LiveValue::Entity(self.0)])?;
        Ok(slot.map(|s| Player(s as u8)))
    }
}
