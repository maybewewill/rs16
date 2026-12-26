//! Weapons of plugins: making one, the functions called for its shots and hits, and buying it.

use cs_game::mod_hooks::{CustomWeaponEvent, register_custom_weapon};
use cs_mod_api::CustomWeaponSpec;
use cs_mod_api::Permission::Entities;

use super::classes::{Plugins, player_value};
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("custom_weapon_add", Entities, Load, |c| {
        c.custom_weapon_add()
    }),
    ("custom_weapon_on_shot", Entities, Load, |c| {
        c.custom_weapon_on(false)
    }),
    ("custom_weapon_on_hit", Entities, Load, |c| {
        c.custom_weapon_on(true)
    }),
    ("custom_weapon_buy", Entities, Live, |c| {
        c.custom_weapon_buy()
    }),
];

struct Listener {
    mod_id: String,
    cb: i32,
    weapon: String,
    hit: bool,
}

#[derive(Default)]
pub(in crate::server_host) struct Listeners(Vec<Listener>);

impl Listeners {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.0.retain(|l| l.mod_id != mod_id);
    }
}

/// Tells the plugins what their weapons did.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let Some(g) = game.as_deref_mut() else {
        return;
    };
    let events = g.custom_weapons.take_events();
    if events.is_empty() {
        return;
    }
    let calls: Vec<(String, i32, bool, Vec<LiveValue>)> = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let mut calls = Vec::new();
        for event in events {
            let (id, hit, slot, args) = match event {
                CustomWeaponEvent::Shot { id, slot } => (id, false, slot, Vec::new()),
                CustomWeaponEvent::Hit {
                    id,
                    attacker,
                    victim,
                    damage,
                    hit_group,
                } => {
                    let args = vec![
                        player_value(victim),
                        LiveValue::Float(damage),
                        LiveValue::Int(hit_group.into()),
                    ];
                    (id, true, attacker, args)
                }
            };
            // Who has left meanwhile is nobody to call about.
            if !eng.is_client_active(slot) {
                continue;
            }
            let args: Vec<LiveValue> = [player_value(slot)].into_iter().chain(args).collect();
            let listeners = core.classes.weapons.0.iter();
            for l in listeners.filter(|l| l.hit == hit && l.weapon == id) {
                calls.push((l.mod_id.clone(), l.cb, hit, args.clone()));
            }
        }
        calls
    };
    if calls.is_empty() {
        return;
    }
    let mut plugins = Plugins::new(core_arc, game, eng);
    for (mod_id, cb, hit, args) in calls {
        plugins.telling_hit(hit);
        plugins.call(&mod_id, cb, false, &args);
        plugins.telling_hit(false);
    }
}

impl Call<'_, '_> {
    /// `id, base, name, value, ...`: the values by the names of `CustomWeaponSpec`.
    fn custom_weapon_add(&mut self) -> Answer {
        const OF: &str = "register_custom_weapon";
        let mut spec = CustomWeaponSpec {
            id_name: self.text(0)?,
            ..CustomWeaponSpec::default()
        };
        let base = self.int(1)?;
        spec.base_weapon = u8::try_from(base).map_err(|_| self.wrong(1, "a weapon"))?;
        for at in (2..self.args.len()).step_by(2) {
            if matches!(self.arg(at), LiveValue::None) {
                break;
            }
            let key = self.text(at)?;
            let value = match self.arg(at + 1) {
                LiveValue::Text(text) => text.clone(),
                LiveValue::Int(x) => x.to_string(),
                LiveValue::Float(x) => x.to_string(),
                _ => return Err(self.wrong(at + 1, "a text or a number")),
            };
            if !spec.set(&key, &value) {
                return Err(LiveError::value(format!(
                    "{OF}: `{key}` cannot be `{value}`"
                )));
            }
        }
        if spec.display_name.is_empty() {
            spec.display_name = spec.id_name.clone();
        }
        if let Some(why) = spec.wrong() {
            return Err(LiveError::value(format!("{OF}: {why}")));
        }
        let Some((g, eng)) = self.the_game_mut() else {
            return Err(LiveError::value(format!("{OF}: there is no game")));
        };
        register_custom_weapon(g, Some(eng), spec);
        Ok(LiveValue::None)
    }

    /// `id, func`: `func(player)` for a shot; `func(player, victim, damage, hit_group)` for a hit.
    fn custom_weapon_on(&mut self, hit: bool) -> Answer {
        let weapon = self.text(0)?.trim().to_ascii_lowercase();
        let cb = self.func(1)?;
        let mod_id = self.mod_id.to_string();
        self.classes(|classes| {
            // A new function for the same takes the place of the old one.
            let all = &mut classes.weapons.0;
            all.retain(|l| l.mod_id != mod_id || l.hit != hit || l.weapon != weapon);
            all.push(Listener {
                mod_id,
                cb,
                weapon,
                hit,
            });
        });
        Ok(LiveValue::None)
    }

    /// `player, id`: the player pays the price and gets the weapon.
    fn custom_weapon_buy(&mut self) -> Answer {
        const OF: &str = "player.buy_custom_weapon";
        let slot = self.player(0)?;
        let id = self.text(1)?;
        let nothing = self.classes(|c| c.player_classes.buys_nothing(slot));
        let Some((g, eng)) = self.the_game_mut() else {
            return Err(LiveError::value(format!("{OF}: there is no game")));
        };
        if g.custom_weapons.get(&id).is_none() {
            return Err(LiveError::value(format!("{OF}: there is no weapon `{id}`")));
        }
        let sold = !nothing && cs_game::buy::buy_custom_weapon(g, eng, slot, &id);
        self.touched.client(slot);
        Ok(LiveValue::Int(sold.into()))
    }
}
