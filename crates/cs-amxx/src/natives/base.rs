//! Natives of the core, cstrike, fun, engine and ham modules, by name.

use super::*;
use crate::natives_modules::{encode_weapon_ent, weapon_name_to_csw};
use crate::table::NativeFn;

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    // --- Core / Registration ---
    ("register_plugin", |d, vm, params_addr| {
        d.native_register_plugin(vm, params_addr)
    }),
    ("register_message", |d, vm, params_addr| {
        d.native_register_message(vm, params_addr)
    }),
    ("get_user_msgid", |d, vm, params_addr| {
        d.native_get_user_msgid(vm, params_addr)
    }),
    ("precache_model", |d, vm, params_addr| {
        let name = vm.param_string(params_addr, 1)?;
        Ok(d.eng.precache_model(&name).map_or(0, i32::from))
    }),
    ("precache_sound", |d, vm, params_addr| {
        let name = vm.param_string(params_addr, 1)?;
        Ok(d.eng.precache_sound(&name).map_or(0, i32::from))
    }),
    ("precache_generic", |d, vm, params_addr| {
        let name = vm.param_string(params_addr, 1)?;
        Ok(d.eng.precache_generic(&name).map_or(0, i32::from))
    }),
    // --- Tasks ---
    // --- Printing / Server Commands / Logging (`%L` LangCatalog aware!) ---
    // --- Player Info & Queries ---
    ("get_user_name", |d, vm, params_addr| {
        d.native_get_user_name(vm, params_addr)
    }),
    ("get_user_authid", |d, vm, params_addr| {
        d.native_get_user_authid(vm, params_addr)
    }),
    ("get_user_ip", |d, vm, params_addr| {
        d.native_get_user_ip(vm, params_addr)
    }),
    ("get_user_health", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        Ok(d.slot_edict(id)
            .and_then(|e| d.eng.ent(e))
            .map_or(0, |v| v.health as i32))
    }),
    ("get_user_armor", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        Ok(d.connected_slot(id)
            .map_or(0, |slot| d.hooks.get_user_armor(slot, d.eng)))
    }),
    ("get_user_team", |d, vm, params_addr| {
        d.native_get_user_team(vm, params_addr)
    }),
    ("get_user_weapon", |d, vm, params_addr| {
        d.native_get_user_weapon(vm, params_addr)
    }),
    ("is_user_alive", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let alive = d.connected_slot(id).is_some_and(|slot| {
            d.eng
                .ent(d.eng.client_edict(slot))
                .is_some_and(|v| v.deadflag == 0 && v.health > 0.0)
        });
        Ok(i32::from(alive))
    }),
    ("is_user_connected", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        Ok(i32::from(d.connected_slot(id).is_some()))
    }),
    ("is_user_bot", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let is_bot = d.valid_slot(id).is_some_and(|slot| {
            d.eng.is_fake_client(slot)
                || d.eng
                    .ent(d.eng.client_edict(slot))
                    .is_some_and(|v| (v.flags & FL_FAKECLIENT) != 0)
        });
        Ok(i32::from(is_bot))
    }),
    ("is_user_hltv", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let is_hltv = d.valid_slot(id).is_some_and(|slot| {
            d.eng
                .ent(d.eng.client_edict(slot))
                .is_some_and(|v| (v.flags & FL_PROXY) != 0)
        });
        Ok(i32::from(is_hltv))
    }),
    ("get_maxplayers", |d, _, _| {
        Ok(i32::from(d.eng.max_clients()))
    }),
    ("get_gametime", |d, _, _| {
        Ok((d.eng.time() as f32).to_bits() as i32)
    }),
    // --- Command Args ---
    ("read_argc", |d, _, _| Ok(d.state.current_argv.len() as i32)),
    ("read_argv", |d, vm, params_addr| {
        let idx = vm.param(params_addr, 1)?;
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.param(params_addr, 3)?.max(0) as usize;
        let arg = usize::try_from(idx)
            .ok()
            .and_then(|i| d.state.current_argv.get(i))
            .map_or("", String::as_str);
        vm.set_amx_string(out_addr, arg, max_len)?;
        Ok(arg.len().min(max_len) as i32)
    }),
    ("read_args", |d, vm, params_addr| {
        let out_addr = vm.param(params_addr, 1)?;
        let max_len = vm.param(params_addr, 2)?.max(0) as usize;
        let joined = if d.state.current_argv.len() > 1 {
            d.state.current_argv[1..].join(" ")
        } else {
            String::new()
        };
        vm.set_amx_string(out_addr, &joined, max_len)?;
        Ok(joined.len().min(max_len) as i32)
    }),
    // --- String / Conversion (`%L` LangCatalog aware!) ---
    // --- Float Natives ---
    // --- Module: lang.inc (backed by shared LangCatalog) ---
    // --- Module: csx.inc (backed by shared LeaderboardStore) ---
    ("get_stats", |d, vm, params_addr| {
        d.native_get_stats(vm, params_addr)
    }),
    ("get_user_stats", |d, vm, params_addr| {
        d.native_get_user_stats(vm, params_addr)
    }),
    // --- Module: nvault.inc (backed by shared NVaultStore) ---
    // --- Module: cstrike ---
    ("cs_get_user_money", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(d.hooks.get_user_money(slot))
    }),
    ("cs_set_user_money", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let amount = vm.param(params_addr, 2)?;
        let argc = vm.param_count(params_addr)?;
        let flash = if argc >= 3 {
            vm.param(params_addr, 3)? != 0
        } else {
            true
        };
        d.hooks.set_user_money(slot, d.eng, amount, flash);
        Ok(1)
    }),
    ("cs_get_user_team", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let argc = vm.param_count(params_addr)?;
        let team = d.hooks.get_user_team(slot);
        if argc >= 2 {
            let model_addr = vm.param(params_addr, 2)?;
            vm.write_cell(model_addr, d.hooks.get_user_model_id(slot))?;
        }
        Ok(team)
    }),
    ("cs_set_user_team", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let team = vm.param(params_addr, 2)?;
        let model = vm.param_or(params_addr, 3, 0)?;
        let tell = vm.param_or(params_addr, 4, 1)? != 0;
        d.hooks.set_user_team(slot, d.eng, team, model, tell);
        Ok(1)
    }),
    ("cs_get_user_armor", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let argc = vm.param_count(params_addr)?;
        let armor = d.hooks.get_user_armor(slot, d.eng);
        if argc >= 2 {
            let type_addr = vm.param(params_addr, 2)?;
            let armor_type = if armor <= 0 {
                CS_ARMOR_NONE
            } else {
                d.state.armor_types[usize::from(slot)].max(CS_ARMOR_KEVLAR)
            };
            vm.write_cell(type_addr, armor_type)?;
        }
        Ok(armor)
    }),
    ("cs_set_user_armor", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let armor = vm.param(params_addr, 2)?;
        let armor_type = vm.param(params_addr, 3)?;
        d.state.armor_types[usize::from(slot)] = armor_type;
        d.hooks.set_user_armor(slot, d.eng, armor, armor_type);
        Ok(1)
    }),
    ("cs_get_user_deaths", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(d.hooks.get_user_deaths(slot))
    }),
    ("cs_set_user_deaths", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let deaths = vm.param(params_addr, 2)?;
        let argc = vm.param_count(params_addr)?;
        // `cs_set_user_deaths(index, newdeaths, bool:scoreboard = true)`.
        let scoreboard = argc < 3 || vm.param(params_addr, 3)? != 0;
        d.hooks.set_user_deaths(slot, d.eng, deaths, scoreboard);
        Ok(1)
    }),
    // --- Module: fun ---
    ("set_user_health", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let hp = vm.param(params_addr, 2)?;
        if d.hooks.set_user_health(slot, d.eng, hp as f32) {
            return Ok(1);
        }
        if let Some(edict) = d.slot_edict(id)
            && let Some(vars) = d.eng.ent_mut(edict)
        {
            vars.health = hp as f32;
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("set_user_gravity", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let argc = vm.param_count(params_addr)?;
        let grav = if argc >= 2 {
            vm.param_f32(params_addr, 2)?
        } else {
            1.0
        };
        if let Some(edict) = d.slot_edict(id)
            && let Some(vars) = d.eng.ent_mut(edict)
        {
            vars.gravity = grav;
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("set_user_maxspeed", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let argc = vm.param_count(params_addr)?;
        let speed = if argc >= 2 {
            vm.param_f32(params_addr, 2)?
        } else {
            -1.0
        };
        if d.hooks.set_user_maxspeed(slot, d.eng, speed) {
            return Ok(1);
        }
        if let Some(edict) = d.slot_edict(id)
            && let Some(vars) = d.eng.ent_mut(edict)
        {
            vars.max_speed = speed;
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("give_item", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let item = vm.param_string(params_addr, 2)?;
        let kinds = ["weapon_", "ammo_", "item_", "tf_weapon_"];
        if !kinds.iter().any(|kind| item.starts_with(kind)) {
            return Ok(0);
        }
        // Only a weapon stays as an entity, and only when the player took it.
        Ok(
            match (
                d.hooks.give_item(slot, d.eng, &item),
                weapon_name_to_csw(&item),
            ) {
                (true, csw @ 1..) => encode_weapon_ent(slot, csw as u8),
                _ => -1,
            },
        )
    }),
    ("strip_user_weapons", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        d.hooks.strip_user_weapons(slot, d.eng);
        Ok(1)
    }),
    ("set_user_godmode", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let argc = vm.param_count(params_addr)?;
        let god = if argc >= 2 {
            vm.param(params_addr, 2)? != 0
        } else {
            false
        };
        if let Some(edict) = d.slot_edict(id)
            && let Some(vars) = d.eng.ent_mut(edict)
        {
            if god {
                vars.flags |= FL_GODMODE;
            } else {
                vars.flags &= !FL_GODMODE;
            }
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    // --- Module: hamsandwich ---
    ("RegisterHam", |d, vm, params_addr| {
        d.native_register_ham(vm, params_addr)
    }),
    ("SetHamParamFloat", |d, vm, params_addr| {
        let which = vm.param(params_addr, 1)?;
        let val_bits = vm.param(params_addr, 2)?;
        d.state.ham_param_overrides.insert(which, val_bits);
        Ok(1)
    }),
    ("SetHamParamVector", |d, vm, p| {
        let v = read_amx_vec3(vm, vm.param(p, 2)?)?;
        d.state.ham_vector_overrides.insert(vm.param(p, 1)?, v);
        Ok(1)
    }),
    ("SetHamParamInteger", set_ham_param_integer),
    ("SetHamParamEntity", set_ham_param_integer),
    ("ExecuteHam", |d, vm, params_addr| {
        d.native_execute_ham(vm, params_addr, false)
    }),
    ("ExecuteHamB", |d, vm, params_addr| {
        d.native_execute_ham(vm, params_addr, true)
    }),
    // --- Module: reapi subset ---
    ("rg_give_item", |d, vm, params_addr| {
        d.native_rg_give_item(vm, params_addr)
    }),
    ("rg_remove_all_items", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let argc = vm.param_count(params_addr)?;
        let remove_suit = argc >= 2 && vm.param(params_addr, 2)? != 0;
        if let Some(slot) = d.valid_slot(id) {
            d.hooks.remove_all_items(slot, d.eng, remove_suit);
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("rg_set_user_armor", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let armor = vm.param(params_addr, 2)?;
        let armor_type = vm.param(params_addr, 3)?;
        if let Some(slot) = d.valid_slot(id) {
            d.state.armor_types[usize::from(slot)] = armor_type;
            d.hooks.set_user_armor(slot, d.eng, armor, armor_type);
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("rg_add_account", |d, vm, params_addr| {
        d.native_rg_add_account(vm, params_addr)
    }),
    ("rg_round_respawn", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        if let Some(slot) = d.valid_slot(id) {
            Ok(i32::from(d.hooks.round_respawn(slot, d.eng)))
        } else {
            Ok(0)
        }
    }),
    ("get_member", |d, vm, params_addr| {
        let ent_idx = vm.param(params_addr, 1)?;
        let member = vm.param(params_addr, 2)?;
        let Ok(eid) = u16::try_from(ent_idx) else {
            return Ok(0);
        };
        Ok(d.hooks.get_member(eid, d.eng, member))
    }),
    ("set_member", |d, vm, params_addr| {
        let ent_idx = vm.param(params_addr, 1)?;
        let member = vm.param(params_addr, 2)?;
        let val = vm.param(params_addr, 3)?;
        let Ok(eid) = u16::try_from(ent_idx) else {
            return Ok(0);
        };
        Ok(i32::from(d.hooks.set_member(eid, d.eng, member, val)))
    }),
    // --- Dynamic Inter-Plugin Natives & Multi-Forwards (bridged into shared RpcBus!) ---
];

fn set_ham_param_integer(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    params_addr: i32,
) -> Result<i32, AmxError> {
    let which = vm.param(params_addr, 1)?;
    let val = vm.param(params_addr, 2)?;
    d.state.ham_param_overrides.insert(which, val);
    Ok(1)
}
