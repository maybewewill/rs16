//! Classic AMX Mod X module natives (`amxmodx`, `messages`, `cstrike`, `fun`, `engine`,
//! `fakemeta` helpers) extending [`AmxxNativeDispatch`].
//!
//! Clean-room GPL-3.0-or-later implementation referencing AMX Mod X `amxmodx.inc`, `amxmisc.inc`,
//! `messages.inc`, `cstrike.inc`, `fun.inc`, `engine.inc`, and `fakemeta.inc` (read 2026-11-28).

use cs_engine::EdictId;
use cs_engine::consts::{FL_GODMODE, MOVETYPE_NOCLIP, MOVETYPE_WALK};
use glam::Vec3;

use crate::fakemeta::{dll_func, find_entity_by_field, find_entity_in_sphere, store_ent_trace};
use crate::messages::{
    ARG_ANGLE, ARG_BYTE, ARG_CHAR, ARG_COORD, ARG_ENTITY, ARG_LONG, ARG_SHORT, ARG_STRING,
    AmxxMsgArg, BLOCK_NOT, MessageBuilder,
};
use crate::natives::{
    AmxxNativeDispatch, CS_ARMOR_KEVLAR, CS_ARMOR_NONE, EngineThinkHook, EngineTouchHook,
    parse_cvar_f32, read_amx_vec3, write_amx_vec3,
};
use crate::vm::{AmxError, PawnVm};

pub(crate) mod classic;

/// Base entity index used for synthetic player-held weapon entity handles (`cs_get_user_weapon_entity`
/// and `cs_find_ent_by_owner`) since `cs-game` stores held weapons inside `Player::items`.
pub const WEAPON_ENT_BASE: i32 = 10_000;

/// Encodes `(slot, weapon_id)` into a synthetic weapon entity index (`>= WEAPON_ENT_BASE`).
pub fn encode_weapon_ent(slot: u8, weapon_id: u8) -> i32 {
    WEAPON_ENT_BASE + i32::from(slot) * 32 + i32::from(weapon_id & 0x1F)
}

/// Decodes a synthetic weapon entity index into `(slot, weapon_id)`.
pub fn decode_weapon_ent(ent_idx: i32) -> Option<(u8, u8)> {
    if !(WEAPON_ENT_BASE..WEAPON_ENT_BASE + 32 * 32).contains(&ent_idx) {
        return None;
    }
    let rel = ent_idx - WEAPON_ENT_BASE;
    let slot = (rel / 32) as u8;
    let wid = (rel % 32) as u8;
    if wid == 0 { None } else { Some((slot, wid)) }
}

/// The first number of the weapons that lie packed in a weapon box: this and the box's own.
const PACKED_ENT_BASE: i32 = 12_000;

/// The number a plugin knows the first weapon of the weapon box `ent` by.
pub fn encode_packed_weapon(ent: u16) -> i32 {
    PACKED_ENT_BASE + i32::from(ent)
}

/// The weapon box of [`encode_packed_weapon`].
pub fn decode_packed_weapon(ent: i32) -> Option<u16> {
    let boxes = 1..=cs_engine::MAX_EDICTS_WIRE as i32;
    let of = ent.checked_sub(PACKED_ENT_BASE)?;
    boxes.contains(&of).then_some(of as u16)
}

/// Maps a CS 1.6 `CSW_*` weapon ID (`1..=30`) to its `weapon_*` classname.
pub fn csw_to_weapon_name(csw: i32) -> Option<&'static str> {
    match csw {
        1 => Some("weapon_p228"),
        3 => Some("weapon_scout"),
        4 => Some("weapon_hegrenade"),
        5 => Some("weapon_xm1014"),
        6 => Some("weapon_c4"),
        7 => Some("weapon_mac10"),
        8 => Some("weapon_aug"),
        9 => Some("weapon_smokegrenade"),
        10 => Some("weapon_elite"),
        11 => Some("weapon_fiveseven"),
        12 => Some("weapon_ump45"),
        13 => Some("weapon_sg550"),
        14 => Some("weapon_galil"),
        15 => Some("weapon_famas"),
        16 => Some("weapon_usp"),
        17 => Some("weapon_glock18"),
        18 => Some("weapon_awp"),
        19 => Some("weapon_mp5navy"),
        20 => Some("weapon_m249"),
        21 => Some("weapon_m3"),
        22 => Some("weapon_m4a1"),
        23 => Some("weapon_tmp"),
        24 => Some("weapon_g3sg1"),
        25 => Some("weapon_flashbang"),
        26 => Some("weapon_deagle"),
        27 => Some("weapon_sg552"),
        28 => Some("weapon_ak47"),
        29 => Some("weapon_knife"),
        30 => Some("weapon_p90"),
        _ => None,
    }
}

/// Maps a `weapon_*` classname (or short weapon name like `"ak47"`) to its CS 1.6 `CSW_*` ID.
pub fn weapon_name_to_csw(name: &str) -> i32 {
    let trimmed = name.trim().strip_prefix("weapon_").unwrap_or(name.trim());
    match trimmed.to_ascii_lowercase().as_str() {
        "p228" => 1,
        "scout" => 3,
        "hegrenade" => 4,
        "xm1014" => 5,
        "c4" => 6,
        "mac10" => 7,
        "aug" => 8,
        "smokegrenade" => 9,
        "elite" => 10,
        "fiveseven" => 11,
        "ump45" => 12,
        "sg550" => 13,
        "galil" => 14,
        "famas" => 15,
        "usp" => 16,
        "glock18" => 17,
        "awp" => 18,
        "mp5navy" => 19,
        "m249" => 20,
        "m3" => 21,
        "m4a1" => 22,
        "tmp" => 23,
        "g3sg1" => 24,
        "flashbang" => 25,
        "deagle" => 26,
        "sg552" => 27,
        "ak47" => 28,
        "knife" => 29,
        "p90" => 30,
        _ => 0,
    }
}

/// Parses an AMXX admin flag string (`"abcdefghijklmnopqrstuz"`) into a bitmask.
pub fn parse_amxx_flags(s: &str) -> i32 {
    let mut mask = 0u32;
    for b in s.bytes() {
        let lower = b.to_ascii_lowercase();
        if lower.is_ascii_lowercase() {
            let bit = u32::from(lower - b'a');
            if bit < 32 {
                mask |= 1u32 << bit;
            }
        }
    }
    mask as i32
}

/// Formats an AMXX admin flag bitmask back into flag characters (`"abc..."`).
pub fn format_amxx_flags(flags: i32) -> String {
    let bits = flags as u32;
    let mut out = String::new();
    for i in 0..26u32 {
        if (bits & (1u32 << i)) != 0 {
            out.push((b'a' + i as u8) as char);
        }
    }
    out
}

/// Classic `amxconst.inc` admin flag constants.
pub const ADMIN_ALL: i32 = 0;
pub const ADMIN_USER: i32 = 1 << 25;
pub const ADMIN_ADMIN: i32 = 1 << 24;

impl AmxxNativeDispatch<'_, '_> {
    /// Who holds the weapon with this number, a player or a weapon box, and which it is. Such
    /// weapons have no entity of their own here.
    pub(crate) fn held_weapon(&self, ent: i32) -> Option<(EdictId, u8)> {
        if let Some((slot, weapon)) = decode_weapon_ent(ent) {
            if slot >= self.eng.max_clients() {
                return None;
            }
            return Some((self.eng.client_edict(slot), weapon));
        }
        let holder = self.resolve_edict(decode_packed_weapon(ent)?.into())?;
        let weapon = self
            .hooks
            .ent_data(u16::try_from(ent).ok()?, self.eng, "m_iId", 0)?;
        Some((holder, u8::try_from(weapon).ok()?))
    }

    /// Resolves a weapon entity index (`player 1..=max_clients`, synthetic `WEAPON_ENT_BASE+...`,
    /// or a world `weapon_*` edict with `owner`) into `(player_slot, weapon_id_or_0)`.
    pub(crate) fn resolve_weapon_target(&self, ent_idx: i32) -> Option<(u8, u8)> {
        if let Some((slot, wid)) = decode_weapon_ent(ent_idx) {
            if usize::from(slot) < usize::from(self.eng.max_clients()) {
                return Some((slot, wid));
            }
            return None;
        }
        if let Some(slot) = self.valid_slot(ent_idx) {
            return Some((slot, 0));
        }
        if let Some(eid) = self.resolve_edict(ent_idx)
            && let Some(vars) = self.eng.ent(eid)
        {
            let wid = weapon_name_to_csw(&vars.classname) as u8;
            if let Some(owner) = vars.owner
                && let Some(slot) = self.valid_slot(i32::from(owner.index))
            {
                return Some((slot, wid));
            }
        }
        None
    }

    // --- Helper implementations ---

    fn native_cmd_access(&mut self, vm: &PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let id = vm.param(params_addr, 1)?;
        let level = vm.param(params_addr, 2)?;
        let cid = vm.param(params_addr, 3)?;
        let min_args = vm.param(params_addr, 4)?;
        let silent = argc >= 5 && vm.param(params_addr, 5)? != 0;

        let has_access = if id == 0 {
            true
        } else if let Some(slot) = self.valid_slot(id) {
            let user_flags = self.state.effective_user_flags(slot);
            if level == ADMIN_ALL {
                true
            } else if level == ADMIN_ADMIN {
                user_flags > 0 && (user_flags & ADMIN_USER) == 0
            } else {
                (user_flags & level) != 0
            }
        } else {
            false
        };

        if !has_access {
            if !silent && let Some(slot) = self.connected_slot(id) {
                self.eng
                    .client_print(slot, "You have no access to that command\n");
            }
            return Ok(0);
        }

        if (self.state.current_argv.len() as i32) < min_args {
            let usage = self
                .state
                .all_commands()
                .find(|c| c.cid == cid)
                .map(|entry| format!("Usage:  {} {}\n", entry.command, entry.info));
            if let Some(usage) = usage {
                if id == 0 {
                    self.state.server_prints.push(usage.trim_end().to_string());
                } else if let Some(slot) = self.connected_slot(id) {
                    self.eng.client_print(slot, &usage);
                }
            }
            return Ok(0);
        }

        Ok(1)
    }

    fn native_read_data(&self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let value_idx = vm.param(params_addr, 1)?;
        let Some(ev) = &self.state.active_event else {
            return Ok(0);
        };
        if value_idx == 0 {
            return Ok(ev.msg_id);
        }
        let Ok(idx) = usize::try_from(value_idx - 1) else {
            return Ok(0);
        };
        let Some(arg) = ev.args.get(idx) else {
            return Ok(0);
        };
        if argc == 1 {
            return Ok(arg.as_int());
        }
        if argc == 2 {
            let out_addr = vm.param(params_addr, 2)?;
            let val = match arg {
                AmxxMsgArg::Angle(f) | AmxxMsgArg::Coord(f) => f.to_bits() as i32,
                _ => arg.as_float().to_bits() as i32,
            };
            vm.write_cell(out_addr, val)?;
            return Ok(arg.as_int());
        }
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.arg(params_addr, 3)?.max(0) as usize;
        let s = arg.as_str();
        let written = vm.set_amx_string(out_addr, &s, max_len)?;
        Ok(written as i32)
    }

    fn native_message_begin(
        &mut self,
        vm: &PawnVm,
        params_addr: i32,
        float_origin: bool,
        hooked: bool,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let dest = vm.param(params_addr, 1)?;
        let msg_id = vm.param(params_addr, 2)?;
        let origin = if argc >= 3 {
            let addr = vm.param(params_addr, 3)?;
            if addr > 0 {
                if float_origin {
                    read_amx_vec3(vm, addr).unwrap_or(Vec3::ZERO)
                } else {
                    let x = vm.read_cell(addr).unwrap_or(0) as f32;
                    let y = vm.read_cell(addr + 4).unwrap_or(0) as f32;
                    let z = vm.read_cell(addr + 8).unwrap_or(0) as f32;
                    Vec3::new(x, y, z)
                }
            } else {
                Vec3::ZERO
            }
        } else {
            Vec3::ZERO
        };
        let player_id = if argc >= 4 {
            vm.param(params_addr, 4)?
        } else {
            0
        };
        self.state.msg_builder = Some(MessageBuilder {
            dest,
            msg_id,
            origin,
            player_id,
            hooked,
            args: Vec::new(),
        });
        Ok(1)
    }

    fn native_write_msg_arg(
        &mut self,
        vm: &PawnVm,
        params_addr: i32,
        arg_type: i32,
    ) -> Result<i32, AmxError> {
        let arg = if arg_type == ARG_STRING {
            AmxxMsgArg::Str(vm.param_string(params_addr, 1)?)
        } else {
            AmxxMsgArg::from_int(arg_type, vm.param(params_addr, 1)?)
        };
        if let Some(b) = &mut self.state.msg_builder {
            b.args.push(arg);
        }
        Ok(1)
    }

    fn native_set_rendering(&mut self, vm: &PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let ent = vm.param(params_addr, 1)?;
        let fx = if argc >= 2 {
            vm.param(params_addr, 2)?
        } else {
            0
        }
        .clamp(0, 255) as u8;
        let r = if argc >= 3 {
            vm.param(params_addr, 3)?
        } else {
            0
        }
        .clamp(0, 255) as u8;
        let g = if argc >= 4 {
            vm.param(params_addr, 4)?
        } else {
            0
        }
        .clamp(0, 255) as u8;
        let b = if argc >= 5 {
            vm.param(params_addr, 5)?
        } else {
            0
        }
        .clamp(0, 255) as u8;
        let mode = if argc >= 6 {
            vm.param(params_addr, 6)?
        } else {
            0
        }
        .clamp(0, 255) as u8;
        let amount = if argc >= 7 {
            vm.param(params_addr, 7)?
        } else {
            0
        }
        .clamp(0, 255) as u8;
        let Some(eid) = self.resolve_edict(ent) else {
            return Ok(0);
        };
        let Some(vars) = self.eng.ent_mut(eid) else {
            return Ok(0);
        };
        vars.renderfx = fx;
        vars.rendercolor = [r, g, b];
        vars.rendermode = mode;
        vars.renderamt = amount;
        Ok(1)
    }

    fn native_get_rendering(&self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let ent = vm.param(params_addr, 1)?;
        let Some(eid) = self.resolve_edict(ent) else {
            return Ok(0);
        };
        let Some(v) = self.eng.ent(eid) else {
            return Ok(0);
        };
        if argc >= 2 {
            vm.write_cell(vm.param(params_addr, 2)?, i32::from(v.renderfx))?;
        }
        if argc >= 3 {
            vm.write_cell(vm.param(params_addr, 3)?, i32::from(v.rendercolor[0]))?;
        }
        if argc >= 4 {
            vm.write_cell(vm.param(params_addr, 4)?, i32::from(v.rendercolor[1]))?;
        }
        if argc >= 5 {
            vm.write_cell(vm.param(params_addr, 5)?, i32::from(v.rendercolor[2]))?;
        }
        if argc >= 6 {
            vm.write_cell(vm.param(params_addr, 6)?, i32::from(v.rendermode))?;
        }
        if argc >= 7 {
            vm.write_cell(vm.param(params_addr, 7)?, i32::from(v.renderamt))?;
        }
        Ok(1)
    }

    fn native_find_ent_by_owner(&self, vm: &PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let start = vm.param(params_addr, 1)?;
        let cls = vm.param_string(params_addr, 2)?;
        let owner = vm.param(params_addr, 3)?;

        // Check player-held weapon inventory first when searching for `weapon_*` owned by a player.
        if let Some(slot) = self.valid_slot(owner) {
            let wid = weapon_name_to_csw(&cls);
            if wid > 0 {
                let synth = encode_weapon_ent(slot, wid as u8);
                if synth > start && self.hooks.get_weapon_clip(slot, wid as u8) >= 0 {
                    return Ok(synth);
                }
            }
        }

        let min_idx = if start < 0 {
            0u16
        } else {
            (start as u16).saturating_add(1)
        };
        let mut ids = self.eng.entity_ids();
        ids.sort_by_key(|id| id.index);
        for id in ids {
            if id.index < min_idx {
                continue;
            }
            if let Some(v) = self.eng.ent(id)
                && (cls.is_empty() || v.classname == cls)
                && v.owner.is_some_and(|o| i32::from(o.index) == owner)
            {
                return Ok(i32::from(id.index));
            }
        }
        Ok(0)
    }

    fn native_find_sphere_class(&self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let around = vm.param(params_addr, 1)?;
        let cls = vm.param_string(params_addr, 2)?;
        let radius = vm.param_f32(params_addr, 3)?.max(0.0);
        let list_addr = vm.param(params_addr, 4)?;
        let max_ents = vm.param(params_addr, 5)?.max(0) as usize;
        let origin = if around > 0 {
            self.resolve_edict(around)
                .and_then(|e| self.eng.ent(e))
                .map_or(Vec3::ZERO, |v| v.origin)
        } else if argc >= 6 {
            read_amx_vec3(vm, vm.param(params_addr, 6)?)?
        } else {
            Vec3::ZERO
        };

        let mut ids = self.eng.entities_in_sphere(origin, radius);
        ids.sort_by_key(|id| id.index);
        let mut written = 0usize;
        for id in ids {
            if written >= max_ents {
                break;
            }
            if let Some(v) = self.eng.ent(id)
                && (cls.is_empty() || v.classname == cls)
            {
                vm.write_cell(list_addr + (written as i32) * 4, i32::from(id.index))?;
                written += 1;
            }
        }
        Ok(written as i32)
    }

    fn native_register_ham_from_entity(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let func_id = vm.param(params_addr, 1)?;
        let ent_idx = vm.param(params_addr, 2)?;
        let callback = vm.param_string(params_addr, 3)?;
        let post = argc >= 4 && vm.param(params_addr, 4)? != 0;
        let classname = self
            .resolve_edict(ent_idx)
            .and_then(|e| self.eng.ent(e))
            .map(|v| v.classname.clone())
            .unwrap_or_else(|| "player".to_string());
        self.register_ham_hook_inner(vm, func_id, classname, callback, post)
    }
}
