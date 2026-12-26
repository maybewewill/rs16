//! Weapons of plugins: `CustomWeapon`, what happens with them, and buying one.

use cs_mod_api::LiveValue;

use super::call::with_func;
use super::{Answer, Reply, ask};
use crate::{CustomWeaponBuilder, HostBridge, Player};

/// One hit of a weapon of a plugin.
#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub attacker: Player,
    pub victim: Player,
    /// Health it took, after armor.
    pub damage: f32,
    /// `HIT_*` of the body, 1 for the head.
    pub hit_group: i64,
}

/// `CustomWeapon::new(id, base)...register(host)`: a weapon of the plugin's own.
pub type CustomWeapon = CustomWeaponBuilder;

impl CustomWeaponBuilder {
    /// `func(host, player)` after every shot of the plugin's weapon `id`.
    pub fn on_shot<H: HostBridge>(
        host: &mut H,
        id: &str,
        mut func: impl FnMut(&mut H, Player) + 'static,
    ) -> Answer<()> {
        let args = vec![LiveValue::Text(id.to_string())];
        with_func(host, "custom_weapon_on_shot", args, 1, move |host, args| {
            func(host, args.player());
            Reply::Nothing
        })?;
        Ok(())
    }

    /// `func(host, hit)` for every player the weapon `id` hurts.
    pub fn on_hit<H: HostBridge>(
        host: &mut H,
        id: &str,
        mut func: impl FnMut(&mut H, Hit) + 'static,
    ) -> Answer<()> {
        let args = vec![LiveValue::Text(id.to_string())];
        with_func(host, "custom_weapon_on_hit", args, 1, move |host, args| {
            let hit = Hit {
                attacker: args.player(),
                victim: args.player(),
                damage: args.take().unwrap_or_default(),
                hit_group: args.take().unwrap_or_default(),
            };
            func(host, hit);
            Reply::Nothing
        })?;
        Ok(())
    }
}

impl Player {
    /// The player pays the price and gets the weapon; `false` without the money.
    pub fn buy_custom_weapon(self, host: &mut impl HostBridge, id: &str) -> Answer<bool> {
        let args = [self.into(), LiveValue::Text(id.to_string())];
        ask::<i64>(host, "custom_weapon_buy", &args).map(|sold| sold != 0)
    }
}
