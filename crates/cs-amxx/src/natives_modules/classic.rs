//! Natives of the amxmodx, messages, menus, string, cstrike, fun, engine and fakemeta modules, by name.

use super::*;
use crate::table::NativeFn;

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    // --- Admin flags & command access (`amxmodx.inc` / `amxmisc.inc`) ---
    ("cmd_access", |d, vm, params_addr| {
        d.native_cmd_access(vm, params_addr)
    }),
    ("read_argv_int", |d, vm, params_addr| {
        let idx = vm.param(params_addr, 1)?;
        let arg = usize::try_from(idx)
            .ok()
            .and_then(|i| d.state.current_argv.get(i))
            .map_or("", String::as_str);
        Ok(crate::natives::parse_cvar_i32(arg))
    }),
    ("read_argv_float", |d, vm, params_addr| {
        let idx = vm.param(params_addr, 1)?;
        let arg = usize::try_from(idx)
            .ok()
            .and_then(|i| d.state.current_argv.get(i))
            .map_or("", String::as_str);
        Ok(parse_cvar_f32(arg).to_bits() as i32)
    }),
    // --- Event & Message inspection / mutation / sending (`amxmodx.inc` / `messages.inc`) ---
    ("read_data", |d, vm, params_addr| {
        d.native_read_data(vm, params_addr)
    }),
    ("read_datanum", |d, _, _| {
        Ok(d.state
            .active_event
            .as_ref()
            .map_or(0, |e| e.args.len() as i32))
    }),
    ("read_datatype", |d, _, _| {
        Ok(d.state.active_event.as_ref().map_or(0, |e| e.msg_id))
    }),
    ("get_msg_args", |d, _, _| {
        Ok(d.state
            .active_message
            .as_ref()
            .map_or(0, |m| m.args.len() as i32))
    }),
    ("get_msg_argtype", |d, vm, params_addr| {
        let argn = vm.param(params_addr, 1)?;
        let Ok(idx) = usize::try_from(argn - 1) else {
            return Ok(0);
        };
        Ok(d.state
            .active_message
            .as_ref()
            .and_then(|m| m.args.get(idx))
            .map_or(0, AmxxMsgArg::arg_type))
    }),
    ("get_msg_arg_int", |d, vm, params_addr| {
        let argn = vm.param(params_addr, 1)?;
        let Ok(idx) = usize::try_from(argn - 1) else {
            return Ok(0);
        };
        Ok(d.state
            .active_message
            .as_ref()
            .and_then(|m| m.args.get(idx))
            .map_or(0, AmxxMsgArg::as_int))
    }),
    ("get_msg_arg_float", |d, vm, params_addr| {
        let argn = vm.param(params_addr, 1)?;
        let Ok(idx) = usize::try_from(argn - 1) else {
            return Ok(0);
        };
        let f = d
            .state
            .active_message
            .as_ref()
            .and_then(|m| m.args.get(idx))
            .map_or(0.0, AmxxMsgArg::as_float);
        Ok(f.to_bits() as i32)
    }),
    ("get_msg_arg_string", |d, vm, params_addr| {
        let argn = vm.param(params_addr, 1)?;
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.param(params_addr, 3)?.max(0) as usize;
        let Ok(idx) = usize::try_from(argn - 1) else {
            return Ok(0);
        };
        let s = d
            .state
            .active_message
            .as_ref()
            .and_then(|m| m.args.get(idx))
            .map_or_else(String::new, AmxxMsgArg::as_str);
        let written = vm.set_amx_string(out_addr, &s, max_len)?;
        Ok(written as i32)
    }),
    ("set_msg_arg_int", |d, vm, params_addr| {
        let argn = vm.param(params_addr, 1)?;
        let argtype = vm.param(params_addr, 2)?;
        let val = vm.param(params_addr, 3)?;
        let Ok(idx) = usize::try_from(argn - 1) else {
            return Ok(0);
        };
        if let Some(msg) = &mut d.state.active_message
            && idx < msg.args.len()
        {
            msg.args[idx] = AmxxMsgArg::from_int(argtype, val);
            msg.modified = true;
            return Ok(1);
        }
        Ok(0)
    }),
    ("set_msg_arg_float", |d, vm, params_addr| {
        let argn = vm.param(params_addr, 1)?;
        let argtype = vm.param(params_addr, 2)?;
        let val = vm.param_f32(params_addr, 3)?;
        let Ok(idx) = usize::try_from(argn - 1) else {
            return Ok(0);
        };
        if let Some(msg) = &mut d.state.active_message
            && idx < msg.args.len()
        {
            msg.args[idx] = AmxxMsgArg::from_float(argtype, val);
            msg.modified = true;
            return Ok(1);
        }
        Ok(0)
    }),
    ("set_msg_arg_string", |d, vm, params_addr| {
        let argn = vm.param(params_addr, 1)?;
        let text = vm.param_string(params_addr, 2)?;
        let Ok(idx) = usize::try_from(argn - 1) else {
            return Ok(0);
        };
        if let Some(msg) = &mut d.state.active_message
            && idx < msg.args.len()
        {
            msg.args[idx] = AmxxMsgArg::Str(text);
            msg.modified = true;
            return Ok(1);
        }
        Ok(0)
    }),
    ("get_msg_block", |d, vm, params_addr| {
        let msgid = vm.param(params_addr, 1)?;
        Ok(d.state.msg_blocks.get(&msgid).copied().unwrap_or(BLOCK_NOT))
    }),
    ("set_msg_block", |d, vm, params_addr| {
        let msgid = vm.param(params_addr, 1)?;
        let flag = vm.param(params_addr, 2)?;
        if flag == BLOCK_NOT {
            d.state.msg_blocks.remove(&msgid);
        } else {
            d.state.msg_blocks.insert(msgid, flag);
        }
        Ok(1)
    }),
    ("get_msg_origin", |d, vm, params_addr| {
        let out_addr = vm.param(params_addr, 1)?;
        let origin = d
            .state
            .active_message
            .as_ref()
            .map_or(Vec3::ZERO, |m| m.origin);
        write_amx_vec3(vm, out_addr, origin)?;
        Ok(1)
    }),
    ("unregister_message", |d, vm, params_addr| {
        let msgid = vm.param(params_addr, 1)?;
        let handle = vm.param(params_addr, 2)?;
        let before = d.state.messages.len();
        d.state
            .messages
            .retain(|m| !(m.msg_id == msgid && m.handle == handle));
        Ok(i32::from(d.state.messages.len() < before))
    }),
    ("message_begin", |d, vm, p| message_begin(d, vm, p, false)),
    ("emessage_begin", |d, vm, p| message_begin(d, vm, p, true)),
    ("message_begin_f", |d, vm, p| {
        message_begin_f(d, vm, p, false)
    }),
    ("emessage_begin_f", |d, vm, p| {
        message_begin_f(d, vm, p, true)
    }),
    ("message_end", |d, _, _| Ok(d.flush_message_builder())),
    ("emessage_end", |d, _, _| Ok(d.flush_message_builder())),
    ("write_byte", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_BYTE)
    }),
    ("ewrite_byte", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_BYTE)
    }),
    ("write_char", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_CHAR)
    }),
    ("ewrite_char", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_CHAR)
    }),
    ("write_short", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_SHORT)
    }),
    ("ewrite_short", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_SHORT)
    }),
    ("write_long", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_LONG)
    }),
    ("ewrite_long", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_LONG)
    }),
    ("write_entity", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_ENTITY)
    }),
    ("ewrite_entity", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_ENTITY)
    }),
    ("write_angle", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_ANGLE)
    }),
    ("ewrite_angle", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_ANGLE)
    }),
    ("write_angle_f", write_angle_f),
    ("ewrite_angle_f", write_angle_f),
    ("write_coord", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_COORD)
    }),
    ("ewrite_coord", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_COORD)
    }),
    ("write_coord_f", write_coord_f),
    ("ewrite_coord_f", write_coord_f),
    ("write_string", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_STRING)
    }),
    ("ewrite_string", |d, vm, params_addr| {
        d.native_write_msg_arg(vm, params_addr, ARG_STRING)
    }),
    // --- Core player / server / misc `amxmodx.inc` natives ---
    ("get_user_userid", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        Ok(d.valid_slot(id).map_or(0, |s| d.eng.client_userid(s)))
    }),
    ("get_user_frags", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        Ok(d.valid_slot(id)
            .map_or(0, |s| d.hooks.get_user_frags(s, d.eng)))
    }),
    ("get_user_deaths", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        Ok(d.valid_slot(id).map_or(0, |s| d.hooks.get_user_deaths(s)))
    }),
    ("get_user_ping", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let ping_addr = vm.param(params_addr, 2)?;
        let loss_addr = vm.param(params_addr, 3)?;
        let (ping, loss) = d.valid_slot(id).map_or((0, 0), |s| {
            (
                i32::from(d.eng.client_ping(s)),
                i32::from(d.eng.client_loss(s)),
            )
        });
        vm.write_cell(ping_addr, ping)?;
        vm.write_cell(loss_addr, loss)?;
        Ok(1)
    }),
    ("get_playersnum", |d, _, _| {
        let mut count = 0i32;
        for slot in 0..d.eng.max_clients() {
            if d.eng.is_client_active(slot) || d.state.connected_slots[usize::from(slot)] {
                count += 1;
            }
        }
        Ok(count)
    }),
    ("get_mapname", |d, vm, params_addr| {
        let out_addr = vm.param(params_addr, 1)?;
        let max_len = vm.param(params_addr, 2)?.max(0) as usize;
        let map = d.eng.map_name().to_string();
        let written = vm.set_amx_string(out_addr, &map, max_len)?;
        Ok(written as i32)
    }),
    ("get_weaponname", |_, vm, params_addr| {
        let wid = vm.param(params_addr, 1)?;
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.param(params_addr, 3)?.max(0) as usize;
        let name = csw_to_weapon_name(wid).unwrap_or("");
        let written = vm.set_amx_string(out_addr, name, max_len)?;
        Ok(written as i32)
    }),
    ("get_weaponid", |_, vm, params_addr| {
        let name = vm.param_string(params_addr, 1)?;
        Ok(weapon_name_to_csw(&name))
    }),
    ("client_cmd", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let cmd = {
            d.state
                .format_str(vm, params_addr, 2, 3, d.valid_slot(id))?
        };
        let with_nl = if cmd.ends_with('\n') {
            cmd
        } else {
            format!("{cmd}\n")
        };
        if id == 0 {
            for slot in 0..d.eng.max_clients() {
                if d.eng.is_client_active(slot) || d.state.connected_slots[usize::from(slot)] {
                    d.eng.stufftext(slot, &with_nl);
                }
            }
            Ok(1)
        } else if let Some(slot) = d.connected_slot(id) {
            d.eng.stufftext(slot, &with_nl);
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("user_kill", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let id = vm.param(params_addr, 1)?;
        let preserve_frags = argc >= 2 && vm.param(params_addr, 2)? != 0;
        if let Some(slot) = d.valid_slot(id) {
            let prev_frags = d.hooks.get_user_frags(slot, d.eng);
            let ok = d.hooks.set_user_health(slot, d.eng, 0.0);
            if preserve_frags {
                d.hooks.set_user_frags(slot, d.eng, prev_frags);
            }
            Ok(i32::from(ok))
        } else {
            Ok(0)
        }
    }),
    ("user_slap", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let id = vm.param(params_addr, 1)?;
        let power = vm.param(params_addr, 2)?;
        let rnd = argc < 3 || vm.param(params_addr, 3)? != 0;
        if let Some(slot) = d.valid_slot(id) {
            Ok(i32::from(d.hooks.slap_user(slot, d.eng, power, rnd)))
        } else {
            Ok(0)
        }
    }),
    ("random_num", |d, vm, params_addr| {
        let a = vm.param(params_addr, 1)?;
        let b = vm.param(params_addr, 2)?;
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let span = (i64::from(hi) - i64::from(lo) + 1).max(1) as u64;
        let r = d.state.next_rng_u64() % span;
        Ok((i64::from(lo) + r as i64) as i32)
    }),
    ("random_float", |d, vm, params_addr| {
        let a = vm.param_f32(params_addr, 1)?;
        let b = vm.param_f32(params_addr, 2)?;
        let unit = (d.state.next_rng_u64() as f64) / (u64::MAX as f64);
        let val = (f64::from(a) + (f64::from(b) - f64::from(a)) * unit) as f32;
        Ok(val.to_bits() as i32)
    }),
    ("get_user_index", |d, vm, params_addr| {
        let name = vm.param_string(params_addr, 1)?;
        for slot in 0..d.eng.max_clients() {
            if let Some(n) = d.eng.client_key(slot, "name")
                && n == name
            {
                return Ok(i32::from(slot) + 1);
            }
        }
        Ok(0)
    }),
    ("get_timeleft", |d, _, _| Ok(d.hooks.get_timeleft(d.eng))),
    ("server_exec", |d, vm, _| {
        d.exec_cvars(vm);
        Ok(1)
    }),
    ("get_user_attacker", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        let argc = vm.param_count(params_addr)?;
        if let Some(slot) = d.valid_slot(id) {
            let (att, wpn, hit) = d.state.last_attackers[usize::from(slot)];
            if argc >= 2 {
                let _ = vm.write_cell(vm.param(params_addr, 2)?, wpn);
            }
            if argc >= 3 {
                let _ = vm.write_cell(vm.param(params_addr, 3)?, hit);
            }
            Ok(att)
        } else {
            Ok(0)
        }
    }),
    // --- String & Math helpers (`string.inc` / `float.inc` / `core.inc`) ---
    ("is_str_num", |_, vm, params_addr| {
        let s = vm.param_string(params_addr, 1)?;
        let ok = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        Ok(i32::from(ok))
    }),
    ("abs", |_, vm, params_addr| {
        Ok(vm.param(params_addr, 1)?.saturating_abs())
    }),
    ("floatmin", |_, vm, params_addr| {
        Ok(vm
            .param_f32(params_addr, 1)?
            .min(vm.param_f32(params_addr, 2)?)
            .to_bits() as i32)
    }),
    ("floatmax", |_, vm, params_addr| {
        Ok(vm
            .param_f32(params_addr, 1)?
            .max(vm.param_f32(params_addr, 2)?)
            .to_bits() as i32)
    }),
    ("floatclamp", |_, vm, params_addr| {
        Ok(vm
            .param_f32(params_addr, 1)?
            .max(vm.param_f32(params_addr, 2)?)
            .min(vm.param_f32(params_addr, 3)?)
            .to_bits() as i32)
    }),
    // --- Module: cstrike (expanded) ---
    ("cs_get_user_bpammo", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let wid = vm.param(params_addr, 2)?;
        Ok(d.hooks.get_user_bpammo(slot, wid.clamp(0, 255) as u8))
    }),
    ("cs_set_user_bpammo", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let wid = vm.param(params_addr, 2)?;
        let amount = vm.param(params_addr, 3)?;
        d.hooks
            .set_user_bpammo(slot, d.eng, wid.clamp(0, 255) as u8, amount);
        Ok(1)
    }),
    ("cs_get_weapon_ammo", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let Some((slot, wid)) = d.resolve_weapon_target(ent) else {
            return Ok(0);
        };
        Ok(d.hooks.get_weapon_clip(slot, wid))
    }),
    ("cs_set_weapon_ammo", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let new_ammo = vm.param(params_addr, 2)?;
        let Some((slot, wid)) = d.resolve_weapon_target(ent) else {
            return Ok(0);
        };
        d.hooks.set_weapon_clip(slot, wid, new_ammo);
        Ok(1)
    }),
    ("cs_get_weapon_id", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        if let Some((slot, wid)) = d.resolve_weapon_target(ent) {
            if wid != 0 {
                return Ok(i32::from(wid));
            }
            return Ok(d.hooks.get_active_weapon(slot).0);
        }
        if let Some(eid) = d.resolve_edict(ent)
            && let Some(vars) = d.eng.ent(eid)
        {
            return Ok(weapon_name_to_csw(&vars.classname));
        }
        Ok(0)
    }),
    ("cs_get_user_weapon_entity", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let (wid, _, _) = d.hooks.get_active_weapon(slot);
        if wid > 0 {
            Ok(encode_weapon_ent(slot, wid as u8))
        } else {
            Ok(0)
        }
    }),
    ("cs_get_user_weapon", |d, vm, params_addr| {
        d.native_get_user_weapon(vm, params_addr)
    }),
    ("cs_get_user_defuse", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.get_user_defuse(slot)))
    }),
    ("cs_set_user_defuse", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let slot = d.player(vm, params_addr, 1)?;
        let has = argc < 2 || vm.param(params_addr, 2)? != 0;
        d.hooks.set_user_defuse(slot, d.eng, has);
        Ok(1)
    }),
    ("cs_get_user_nvg", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.get_user_nvg(slot)))
    }),
    ("cs_set_user_nvg", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let slot = d.player(vm, params_addr, 1)?;
        let has = argc < 2 || vm.param(params_addr, 2)? != 0;
        d.hooks.set_user_nvg(slot, d.eng, has);
        Ok(1)
    }),
    ("cs_get_user_model", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.param(params_addr, 3)?.max(0) as usize;
        let model = d.hooks.get_user_model(slot, d.eng);
        let written = vm.set_amx_string(out_addr, &model, max_len)?;
        Ok(written as i32)
    }),
    ("cs_set_user_model", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let model = vm.param_string(params_addr, 2)?;
        d.hooks.set_user_model(slot, d.eng, &model);
        Ok(1)
    }),
    ("cs_reset_user_model", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        d.hooks.reset_user_model(slot, d.eng);
        Ok(1)
    }),
    ("cs_user_spawn", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.round_respawn(slot, d.eng)))
    }),
    ("cs_get_user_buyzone", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.get_user_buyzone(slot)))
    }),
    ("cs_get_user_hasprim", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.get_user_hasprim(slot)))
    }),
    ("cs_get_user_vip", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.get_user_vip(slot)))
    }),
    ("cs_get_user_shield", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.get_user_shield(slot)))
    }),
    ("cs_get_user_plant", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.hooks.get_user_plant(slot)))
    }),
    ("cs_get_weapon_silen", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let Some((slot, wid)) = d.resolve_weapon_target(ent) else {
            return Ok(0);
        };
        Ok(i32::from(d.hooks.get_weapon_silen(slot, wid)))
    }),
    ("cs_set_weapon_silen", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let ent = vm.param(params_addr, 1)?;
        let sil = argc < 2 || vm.param(params_addr, 2)? != 0;
        let Some((slot, wid)) = d.resolve_weapon_target(ent) else {
            return Ok(0);
        };
        d.hooks.set_weapon_silen(slot, wid, sil);
        Ok(1)
    }),
    ("cs_get_weapon_burst", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let Some((slot, wid)) = d.resolve_weapon_target(ent) else {
            return Ok(0);
        };
        Ok(i32::from(d.hooks.get_weapon_burst(slot, wid)))
    }),
    ("cs_set_weapon_burst", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let ent = vm.param(params_addr, 1)?;
        let burst = argc < 2 || vm.param(params_addr, 2)? != 0;
        let Some((slot, wid)) = d.resolve_weapon_target(ent) else {
            return Ok(0);
        };
        d.hooks.set_weapon_burst(slot, wid, burst);
        Ok(1)
    }),
    ("cs_create_entity", cs_create_entity),
    ("create_entity", cs_create_entity),
    ("cs_set_ent_class", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let cls = vm.param_string(params_addr, 2)?;
        if let Some(eid) = d.resolve_edict(ent)
            && let Some(vars) = d.eng.ent_mut(eid)
        {
            vars.classname = cls;
            return Ok(1);
        }
        Ok(0)
    }),
    ("cs_find_ent_by_class", |d, vm, params_addr| {
        let start = vm.param(params_addr, 1)?;
        let cls = vm.param_string(params_addr, 2)?;
        Ok(find_entity_by_field(d.eng, start, "classname", &cls))
    }),
    ("find_ent_by_class", |d, vm, params_addr| {
        let start = vm.param(params_addr, 1)?;
        let cls = vm.param_string(params_addr, 2)?;
        Ok(find_entity_by_field(d.eng, start, "classname", &cls))
    }),
    ("cs_find_ent_by_owner", |d, vm, params_addr| {
        d.native_find_ent_by_owner(vm, params_addr)
    }),
    ("find_ent_by_owner", |d, vm, params_addr| {
        d.native_find_ent_by_owner(vm, params_addr)
    }),
    // --- Module: fun (expanded) ---
    ("set_user_armor", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let armor = vm.param(params_addr, 2)?;
        let armor_type = if armor <= 0 {
            CS_ARMOR_NONE
        } else {
            d.state.armor_types[usize::from(slot)].max(CS_ARMOR_KEVLAR)
        };
        d.state.armor_types[usize::from(slot)] = armor_type;
        d.hooks.set_user_armor(slot, d.eng, armor, armor_type);
        Ok(1)
    }),
    ("get_user_godmode", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let god = d
            .slot_edict(id)
            .and_then(|e| d.eng.ent(e))
            .is_some_and(|v| (v.flags & FL_GODMODE) != 0);
        Ok(i32::from(god))
    }),
    ("set_user_rendering", |d, vm, params_addr| {
        d.native_set_rendering(vm, params_addr)
    }),
    ("set_ent_rendering", |d, vm, params_addr| {
        d.native_set_rendering(vm, params_addr)
    }),
    ("get_user_rendering", |d, vm, params_addr| {
        d.native_get_rendering(vm, params_addr)
    }),
    ("set_user_origin", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let vec_addr = vm.param(params_addr, 2)?;
        let x = vm.read_cell(vec_addr)? as f32;
        let y = vm.read_cell(vec_addr + 4)? as f32;
        let z = vm.read_cell(vec_addr + 8)? as f32;
        let Some(eid) = d.slot_edict(id) else {
            return Ok(0);
        };
        d.eng.set_origin(eid, Vec3::new(x, y, z));
        Ok(1)
    }),
    ("get_user_gravity", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let g = d
            .slot_edict(id)
            .and_then(|e| d.eng.ent(e))
            .map_or(1.0, |v| if v.gravity == 0.0 { 1.0 } else { v.gravity });
        Ok(g.to_bits() as i32)
    }),
    ("get_user_maxspeed", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let s = d
            .slot_edict(id)
            .and_then(|e| d.eng.ent(e))
            .map_or(250.0, |v| v.max_speed);
        Ok(s.to_bits() as i32)
    }),
    ("set_user_noclip", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let noclip = argc >= 2 && vm.param(params_addr, 2)? != 0;
        if let Some(eid) = d.slot_edict(id)
            && let Some(vars) = d.eng.ent_mut(eid)
        {
            vars.movetype = if noclip {
                MOVETYPE_NOCLIP
            } else {
                MOVETYPE_WALK
            };
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("get_user_noclip", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let id = i32::from(slot) + 1;
        let nc = d
            .slot_edict(id)
            .and_then(|e| d.eng.ent(e))
            .is_some_and(|v| v.movetype == MOVETYPE_NOCLIP);
        Ok(i32::from(nc))
    }),
    ("set_user_footsteps", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        let slot = d.player(vm, params_addr, 1)?;
        let silent = argc < 2 || vm.param(params_addr, 2)? != 0;
        d.state.silent_footsteps[usize::from(slot)] = silent;
        d.hooks.set_user_footsteps(slot, d.eng, silent);
        Ok(1)
    }),
    ("get_user_footsteps", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        Ok(i32::from(d.state.silent_footsteps[usize::from(slot)]))
    }),
    ("set_user_frags", |d, vm, params_addr| {
        let slot = d.player(vm, params_addr, 1)?;
        let frags = vm.param(params_addr, 2)?;
        d.hooks.set_user_frags(slot, d.eng, frags);
        Ok(1)
    }),
    ("spawn", |d, vm, params_addr| {
        let id = vm.param(params_addr, 1)?;
        d.dll_func(dll_func::SPAWN, id, 0)
    }),
    // --- Module: engine (expanded) ---
    ("remove_entity", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        if let Some(eid) = d.resolve_edict(ent)
            && eid.index > u16::from(d.eng.max_clients())
        {
            d.eng.remove_entity(eid);
            return Ok(1);
        }
        Ok(0)
    }),
    (
        "entity_count",
        |d, _, _| Ok(d.eng.entity_ids().len() as i32),
    ),
    ("is_valid_ent", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        if decode_weapon_ent(ent).is_some() {
            return Ok(1);
        }
        let valid = ent > 0 && d.resolve_edict(ent).and_then(|e| d.eng.ent(e)).is_some();
        Ok(i32::from(valid))
    }),
    ("find_ent_by_target", |d, vm, params_addr| {
        let start = vm.param(params_addr, 1)?;
        let target = vm.param_string(params_addr, 2)?;
        Ok(find_entity_by_field(d.eng, start, "target", &target))
    }),
    ("find_ent_by_tname", |d, vm, params_addr| {
        let start = vm.param(params_addr, 1)?;
        let tname = vm.param_string(params_addr, 2)?;
        Ok(find_entity_by_field(d.eng, start, "targetname", &tname))
    }),
    ("find_ent_by_model", |d, vm, params_addr| {
        let start = vm.param(params_addr, 1)?;
        let cls = vm.param_string(params_addr, 2)?;
        let model = vm.param_string(params_addr, 3)?;
        let min_idx = if start < 0 {
            0u16
        } else {
            (start as u16).saturating_add(1)
        };
        let mut ids = d.eng.entity_ids();
        ids.sort_by_key(|id| id.index);
        for id in ids {
            if id.index < min_idx {
                continue;
            }
            if let Some(v) = d.eng.ent(id)
                && (cls.is_empty() || v.classname == cls)
                && v.model == model
            {
                return Ok(i32::from(id.index));
            }
        }
        Ok(0)
    }),
    ("find_ent_in_sphere", |d, vm, params_addr| {
        let start = vm.param(params_addr, 1)?;
        let origin = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
        let radius = vm.param_f32(params_addr, 3)?;
        Ok(find_entity_in_sphere(d.eng, start, origin, radius))
    }),
    ("find_sphere_class", |d, vm, params_addr| {
        d.native_find_sphere_class(vm, params_addr)
    }),
    ("entity_set_origin", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let origin = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
        let Some(eid) = d.resolve_edict(ent) else {
            return Ok(0);
        };
        d.eng.set_origin(eid, origin);
        Ok(1)
    }),
    ("entity_set_model", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let model = vm.param_string(params_addr, 2)?;
        let Some(eid) = d.resolve_edict(ent) else {
            return Ok(0);
        };
        if !d.eng.set_model(eid, &model)
            && let Some(v) = d.eng.ent_mut(eid)
        {
            v.model = model;
        }
        Ok(1)
    }),
    ("entity_set_size", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        let mins = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
        let maxs = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
        let Some(eid) = d.resolve_edict(ent) else {
            return Ok(0);
        };
        d.eng.set_size(eid, mins, maxs);
        Ok(1)
    }),
    ("entity_range", |d, vm, params_addr| {
        let a = vm.param(params_addr, 1)?;
        let b = vm.param(params_addr, 2)?;
        let (Some(ea), Some(eb)) = (d.resolve_edict(a), d.resolve_edict(b)) else {
            return Ok(0);
        };
        let (Some(va), Some(vb)) = (d.eng.ent(ea), d.eng.ent(eb)) else {
            return Ok(0);
        };
        Ok(va.origin.distance(vb.origin).to_bits() as i32)
    }),
    ("is_visible", |d, vm, params_addr| {
        let a = vm.param(params_addr, 1)?;
        let b = vm.param(params_addr, 2)?;
        let (Some(ea), Some(eb)) = (d.resolve_edict(a), d.resolve_edict(b)) else {
            return Ok(0);
        };
        let (Some(va), Some(vb)) = (d.eng.ent(ea), d.eng.ent(eb)) else {
            return Ok(0);
        };
        Ok(i32::from(d.eng.can_see(
            va.origin + va.view_ofs,
            vb.absmin,
            vb.absmax,
        )))
    }),
    ("trace_line", |d, vm, params_addr| {
        let ignore = vm.param(params_addr, 1)?;
        let start = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
        let end = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
        let out_addr = vm.param(params_addr, 4)?;
        let pass = if ignore > 0 {
            d.resolve_edict(ignore)
        } else {
            None
        };
        let res = d.eng.trace_line(start, end, MoveFilter::Normal, pass);
        store_ent_trace(&mut d.state.fakemeta.global_tr, &res);
        write_amx_vec3(vm, out_addr, res.trace.end_pos)?;
        Ok(res.ent.map_or(0, |e| i32::from(e.index)))
    }),
    ("trace_normal", |d, vm, params_addr| {
        let ignore = vm.param(params_addr, 1)?;
        let start = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
        let end = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
        let out_addr = vm.param(params_addr, 4)?;
        let pass = if ignore > 0 {
            d.resolve_edict(ignore)
        } else {
            None
        };
        let res = d.eng.trace_line(start, end, MoveFilter::Normal, pass);
        store_ent_trace(&mut d.state.fakemeta.global_tr, &res);
        write_amx_vec3(vm, out_addr, res.trace.plane_normal)?;
        Ok(i32::from(res.trace.fraction < 1.0))
    }),
    ("traceresult", |d, vm, params_addr| {
        d.native_get_tr(vm, params_addr, false)
    }),
    ("point_contents", |d, vm, params_addr| {
        let p = read_amx_vec3(vm, vm.param(params_addr, 1)?)?;
        Ok(d.eng.point_contents(p, cs_engine::collision::Hull::Point))
    }),
    ("drop_to_floor", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        if let Some(eid) = d.resolve_edict(ent) {
            Ok(d.eng.drop_to_floor(eid))
        } else {
            Ok(0)
        }
    }),
    ("halflife_time", |d, _, _| {
        Ok((d.eng.time() as f32).to_bits() as i32)
    }),
    ("get_decal_index", |d, vm, params_addr| {
        let name = vm.param_string(params_addr, 1)?;
        Ok(d.eng.decal_index(&name))
    }),
    ("set_lights", |d, vm, params_addr| {
        let pattern = vm.param_string(params_addr, 1)?;
        // `#OFF` gives the map its own light back, which every world sets to `m`.
        let off = pattern == "#OFF";
        d.eng.light_style(0, if off { "m" } else { &pattern });
        Ok(1)
    }),
    ("attach_view", |d, vm, params_addr| {
        let client = vm.param(params_addr, 1)?;
        let target = vm.param(params_addr, 2)?;
        if let (Some(ce), Some(te)) = (d.resolve_edict(client), d.resolve_edict(target)) {
            d.eng.set_view(ce, te);
            return Ok(1);
        }
        Ok(0)
    }),
    ("DispatchSpawn", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        d.dll_func(dll_func::SPAWN, ent, 0)
    }),
    ("call_think", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        d.dll_func(dll_func::THINK, ent, 0)
    }),
    ("fake_touch", |d, vm, params_addr| {
        let touched = vm.param(params_addr, 1)?;
        let toucher = vm.param(params_addr, 2)?;
        d.dll_func(dll_func::TOUCH, touched, toucher)
    }),
    ("force_use", |d, vm, params_addr| {
        let used = vm.param(params_addr, 1)?;
        let user = vm.param(params_addr, 2)?;
        d.dll_func(dll_func::USE, used, user)
    }),
    ("register_think", |d, vm, params_addr| {
        let classname = vm.param_string(params_addr, 1)?;
        let callback = vm.param_string(params_addr, 2)?;
        if d.state.next_think_hook_id <= 0 {
            d.state.next_think_hook_id = 1;
        }
        let handle = d.state.next_think_hook_id;
        d.state.next_think_hook_id = d.state.next_think_hook_id.wrapping_add(1).max(1);
        d.state.engine_thinks.push(EngineThinkHook {
            handle,
            plugin_idx: d.plugin_idx,
            classname,
            callback,
        });
        Ok(handle)
    }),
    ("unregister_think", |d, vm, params_addr| {
        let handle = vm.param(params_addr, 1)?;
        let before = d.state.engine_thinks.len();
        d.state.engine_thinks.retain(|h| h.handle != handle);
        Ok(i32::from(d.state.engine_thinks.len() < before))
    }),
    ("register_touch", |d, vm, params_addr| {
        let touched = vm.param_string(params_addr, 1)?;
        let toucher = vm.param_string(params_addr, 2)?;
        let callback = vm.param_string(params_addr, 3)?;
        if d.state.next_touch_hook_id <= 0 {
            d.state.next_touch_hook_id = 1;
        }
        let handle = d.state.next_touch_hook_id;
        d.state.next_touch_hook_id = d.state.next_touch_hook_id.wrapping_add(1).max(1);
        d.state.engine_touches.push(EngineTouchHook {
            handle,
            plugin_idx: d.plugin_idx,
            touched,
            toucher,
            callback,
        });
        Ok(handle)
    }),
    ("unregister_touch", |d, vm, params_addr| {
        let handle = vm.param(params_addr, 1)?;
        let before = d.state.engine_touches.len();
        d.state.engine_touches.retain(|h| h.handle != handle);
        Ok(i32::from(d.state.engine_touches.len() < before))
    }),
    // --- Module: fakemeta (expanded) ---
    ("engfunc", |d, vm, params_addr| {
        d.native_engfunc(vm, params_addr)
    }),
    ("dllfunc", |d, vm, params_addr| {
        d.native_dllfunc(vm, params_addr)
    }),
    ("register_forward", |d, vm, params_addr| {
        d.native_register_forward(vm, params_addr)
    }),
    ("unregister_forward", |d, vm, params_addr| {
        d.native_unregister_forward(vm, params_addr)
    }),
    ("forward_return", |d, vm, params_addr| {
        let argc = vm.param_count(params_addr)?;
        if argc >= 2 {
            d.state.fakemeta.forward_return_val = Some(vm.arg(params_addr, 2)?);
        }
        Ok(1)
    }),
    ("get_orig_retval", |d, _, _| {
        Ok(d.state.fakemeta.orig_retval)
    }),
    ("create_tr2", |d, _, _| Ok(d.state.fakemeta.create_tr2())),
    ("free_tr2", |d, vm, params_addr| {
        let h = vm.param(params_addr, 1)?;
        d.state.fakemeta.traces.remove(&h);
        Ok(1)
    }),
    ("get_tr", |d, vm, params_addr| {
        d.native_get_tr(vm, params_addr, false)
    }),
    ("set_tr", |d, vm, params_addr| {
        d.native_set_tr(vm, params_addr, false)
    }),
    ("get_tr2", |d, vm, params_addr| {
        d.native_get_tr(vm, params_addr, true)
    }),
    ("set_tr2", |d, vm, params_addr| {
        d.native_set_tr(vm, params_addr, true)
    }),
    ("pev_valid", |d, vm, params_addr| {
        let ent = vm.param(params_addr, 1)?;
        if decode_weapon_ent(ent).is_some() {
            return Ok(2);
        }
        if ent <= 0 {
            return Ok(0);
        }
        Ok(
            if d.resolve_edict(ent).and_then(|e| d.eng.ent(e)).is_some() {
                2
            } else {
                0
            },
        )
    }),
    // --- Module: hamsandwich (expanded) ---
    ("RegisterHamFromEntity", |d, vm, params_addr| {
        d.native_register_ham_from_entity(vm, params_addr)
    }),
    ("DisableHamForward", |d, vm, params_addr| {
        let handle = vm.param(params_addr, 1)?;
        if let Some(h) = d.state.ham_hooks.iter_mut().find(|h| h.handle == handle) {
            h.enabled = false;
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("EnableHamForward", |d, vm, params_addr| {
        let handle = vm.param(params_addr, 1)?;
        if let Some(h) = d.state.ham_hooks.iter_mut().find(|h| h.handle == handle) {
            h.enabled = true;
            Ok(1)
        } else {
            Ok(0)
        }
    }),
    ("IsHamValid", |_, vm, params_addr| {
        let func_id = vm.param(params_addr, 1)?;
        Ok(i32::from(
            (0..crate::natives::HAM_LAST_ENTRY).contains(&func_id),
        ))
    }),
    ("SetHamReturnInteger", set_ham_return),
    ("SetHamReturnEntity", set_ham_return),
    ("SetHamReturnFloat", set_ham_return),
    ("GetHamReturnInteger", get_ham_return),
    ("GetHamReturnEntity", get_ham_return),
    ("GetHamReturnFloat", get_ham_return),
    ("GetOrigHamReturnInteger", get_original_ham_return),
    ("GetOrigHamReturnEntity", get_original_ham_return),
    ("GetOrigHamReturnFloat", get_original_ham_return),
    ("GetHamReturnStatus", |d, _, _| {
        Ok(d.state.ham_return.status)
    }),
];

fn message_begin(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    params_addr: i32,
    engine: bool,
) -> Result<i32, AmxError> {
    d.native_message_begin(vm, params_addr, false, engine)
}

fn message_begin_f(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    params_addr: i32,
    engine: bool,
) -> Result<i32, AmxError> {
    d.native_message_begin(vm, params_addr, true, engine)
}

fn write_angle_f(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    params_addr: i32,
) -> Result<i32, AmxError> {
    let v = vm.param_f32(params_addr, 1)?;
    if let Some(b) = &mut d.state.msg_builder {
        b.args.push(AmxxMsgArg::Angle(v));
    }
    Ok(1)
}

fn write_coord_f(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    params_addr: i32,
) -> Result<i32, AmxError> {
    let v = vm.param_f32(params_addr, 1)?;
    if let Some(b) = &mut d.state.msg_builder {
        b.args.push(AmxxMsgArg::Coord(v));
    }
    Ok(1)
}

fn cs_create_entity(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    params_addr: i32,
) -> Result<i32, AmxError> {
    let cls = vm.param_string(params_addr, 1)?;
    Ok(d.make_entity(&cls))
}

fn set_ham_return(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    p: i32,
) -> Result<i32, AmxError> {
    d.state.ham_return.set = Some(vm.param(p, 1)?);
    Ok(1)
}

fn get_ham_return(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    p: i32,
) -> Result<i32, AmxError> {
    vm.write_cell(vm.param(p, 1)?, d.state.ham_return.value())?;
    Ok(1)
}

fn get_original_ham_return(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    p: i32,
) -> Result<i32, AmxError> {
    vm.write_cell(vm.param(p, 1)?, d.state.ham_return.original)?;
    Ok(1)
}
