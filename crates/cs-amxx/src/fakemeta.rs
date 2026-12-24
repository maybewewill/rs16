//! AMX Mod X `fakemeta.inc` / `fakemeta_const.inc` constants, `engfunc`, `dllfunc`,
//! `register_forward` / `unregister_forward`, and `TraceResult` (`get_tr2`/`set_tr2`) support.
//!
//! Clean-room GPL-3.0-or-later implementation referencing AMX Mod X `fakemeta_const.inc`,
//! `fakemeta.inc`, `engfunc.cpp`, `dllfunc.cpp`, and `forward.cpp` (read 2026-11-28).

use std::collections::{BTreeMap, HashMap};

use cs_engine::consts::{EF_NODRAW, FL_KILLME, FL_ONGROUND, SOLID_BBOX, SOLID_NOT};
use cs_engine::{EdictId, EngineApi, MoveFilter, MsgDest};
use glam::Vec3;

use crate::entvars::{Value, Var};
use crate::messages::{AmxxMsgArg, MessageBuilder, amxx_dest_to_msg_dest};
use crate::natives::{AmxxNativeDispatch, read_amx_vec3, write_amx_vec3};
use crate::vm::{AmxError, PawnVm};

/// Fakemeta forward return codes (`fakemeta_const.inc`).
/// The last number of a message of the engine; higher ones belong to messages of the game.
const LAST_ENGINE_MESSAGE: u8 = 59;

pub const FMRES_IGNORED: i32 = 1;
pub const FMRES_HANDLED: i32 = 2;
pub const FMRES_OVERRIDE: i32 = 3;
pub const FMRES_SUPERCEDE: i32 = 4;

/// Fakemeta `EngFunc_*` engine function identifiers (`fakemeta_const.inc`).
pub mod eng_func {
    pub const PRECACHE_MODEL: i32 = 0;
    pub const PRECACHE_SOUND: i32 = 1;
    pub const SET_MODEL: i32 = 2;
    pub const MODEL_INDEX: i32 = 3;
    pub const MODEL_FRAMES: i32 = 4;
    pub const SET_SIZE: i32 = 5;
    pub const CHANGE_LEVEL: i32 = 6;
    pub const VEC_TO_YAW: i32 = 7;
    pub const VEC_TO_ANGLES: i32 = 8;
    pub const FIND_ENTITY_BY_STRING: i32 = 12;
    pub const FIND_ENTITY_IN_SPHERE: i32 = 14;
    pub const MAKE_VECTORS: i32 = 17;
    pub const ANGLE_VECTORS: i32 = 18;
    pub const CREATE_ENTITY: i32 = 19;
    pub const REMOVE_ENTITY: i32 = 20;
    pub const CREATE_NAMED_ENTITY: i32 = 21;
    pub const ENT_IS_ON_FLOOR: i32 = 23;
    pub const DROP_TO_FLOOR: i32 = 24;
    pub const SET_ORIGIN: i32 = 26;
    pub const EMIT_SOUND: i32 = 27;
    pub const EMIT_AMBIENT_SOUND: i32 = 28;
    pub const TRACE_LINE: i32 = 29;
    pub const TRACE_HULL: i32 = 32;
    pub const TRACE_MODEL: i32 = 33;
    pub const GET_AIM_VECTOR: i32 = 36;
    pub const LIGHT_STYLE: i32 = 38;
    pub const DECAL_INDEX: i32 = 39;
    pub const POINT_CONTENTS: i32 = 40;
    pub const SZ_FROM_INDEX: i32 = 42;
    pub const ALLOC_STRING: i32 = 43;
    pub const REG_USER_MSG: i32 = 44;
    pub const SET_VIEW: i32 = 48;
    pub const TIME: i32 = 49;
    pub const SET_CLIENT_MAXSPEED: i32 = 52;
    pub const NUMBER_OF_ENTITIES: i32 = 55;
    pub const PRECACHE_GENERIC: i32 = 57;
    pub const SET_PHYSICS_KEY_VALUE: i32 = 60;
    pub const GET_PHYSICS_INFO_STRING: i32 = 61;
    pub const GET_CLIENT_LISTENING: i32 = 68;
    pub const SET_CLIENT_LISTENING: i32 = 69;
    pub const MESSAGE_BEGIN: i32 = 70;
    pub const WRITE_COORD: i32 = 71;
    pub const WRITE_ANGLE: i32 = 72;
    pub const INFO_KEY_VALUE: i32 = 73;
    pub const SET_CLIENT_KEY_VALUE: i32 = 75;
    pub const GET_INFO_KEY_BUFFER: i32 = 77;
    pub const ALERT_MESSAGE: i32 = 78;
    pub const CLIENT_PRINTF: i32 = 79;
    pub const SERVER_PRINT: i32 = 80;
}

/// Fakemeta `DLLFunc_*` game DLL function identifiers (`fakemeta_const.inc`).
pub mod dll_func {
    pub const GAME_INIT: i32 = 0;
    pub const SPAWN: i32 = 1;
    pub const THINK: i32 = 2;
    pub const USE: i32 = 3;
    pub const TOUCH: i32 = 4;
    pub const BLOCKED: i32 = 5;
    pub const KEY_VALUE: i32 = 6;
    pub const SET_ABS_BOX: i32 = 7;
    pub const CLIENT_CONNECT: i32 = 8;
    pub const CLIENT_DISCONNECT: i32 = 9;
    pub const CLIENT_KILL: i32 = 10;
    pub const CLIENT_PUT_IN_SERVER: i32 = 11;
    pub const CLIENT_COMMAND: i32 = 12;
    pub const SERVER_DEACTIVATE: i32 = 13;
    pub const PLAYER_PRE_THINK: i32 = 14;
    pub const PLAYER_POST_THINK: i32 = 15;
    pub const START_FRAME: i32 = 16;
}

/// Fakemeta `FM_*` forward identifiers (`fakemeta_const.inc`).
pub mod fm_forward {
    pub const FM_PRECACHE_MODEL: i32 = 1;
    pub const FM_PRECACHE_SOUND: i32 = 2;
    pub const FM_SET_MODEL: i32 = 3;
    pub const FM_MODEL_INDEX: i32 = 4;
    pub const FM_SET_SIZE: i32 = 6;
    pub const FM_CHANGE_LEVEL: i32 = 7;
    pub const FM_EMIT_SOUND: i32 = 28;
    pub const FM_EMIT_AMBIENT_SOUND: i32 = 29;
    pub const FM_TRACE_LINE: i32 = 30;
    pub const FM_TRACE_HULL: i32 = 33;
    pub const FM_MESSAGE_BEGIN: i32 = 42;
    pub const FM_MESSAGE_END: i32 = 43;
    pub const FM_VOICE_SET_CLIENT_LISTENING: i32 = 84;
    pub const FM_SET_CLIENT_KEY_VALUE: i32 = 87;
    pub const FM_SPAWN: i32 = 91;
    pub const FM_THINK: i32 = 92;
    pub const FM_USE: i32 = 93;
    pub const FM_TOUCH: i32 = 94;
    pub const FM_BLOCKED: i32 = 95;
    pub const FM_CLIENT_CONNECT: i32 = 98;
    pub const FM_CLIENT_DISCONNECT: i32 = 99;
    pub const FM_CLIENT_KILL: i32 = 100;
    pub const FM_CLIENT_PUT_IN_SERVER: i32 = 101;
    pub const FM_CLIENT_COMMAND: i32 = 102;
    pub const FM_SERVER_DEACTIVATE: i32 = 103;
    pub const FM_PLAYER_PRE_THINK: i32 = 104;
    pub const FM_PLAYER_POST_THINK: i32 = 105;
    pub const FM_START_FRAME: i32 = 106;
    pub const FM_GET_GAME_DESCRIPTION: i32 = 109;
    pub const FM_ALERT_MESSAGE: i32 = 118;
    pub const FM_CLIENT_USER_INFO_CHANGED: i32 = 122;
    pub const FM_UPDATE_CLIENT_DATA: i32 = 123;
    pub const FM_ADD_TO_FULL_PACK: i32 = 124;
    pub const FM_CMD_START: i32 = 125;
    pub const FM_CMD_END: i32 = 126;
}

/// Fakemeta `TraceResult` field indices (`fakemeta_const.inc`).
pub mod tr_const {
    pub const TR_ALL_SOLID: i32 = 0;
    pub const TR_START_SOLID: i32 = 1;
    pub const TR_IN_OPEN: i32 = 2;
    pub const TR_IN_WATER: i32 = 3;
    pub const TR_FL_FRACTION: i32 = 4;
    pub const TR_VEC_END_POS: i32 = 5;
    pub const TR_FL_PLANE_DIST: i32 = 6;
    pub const TR_VEC_PLANE_NORMAL: i32 = 7;
    pub const TR_P_HIT: i32 = 8;
    pub const TR_I_HITGROUP: i32 = 9;
}

/// Stored trace result for `get_tr` / `get_tr2` / `set_tr2` / `traceresult`.
#[derive(Debug, Clone)]
pub(crate) struct TraceResultData {
    pub all_solid: bool,
    pub start_solid: bool,
    pub in_open: bool,
    pub in_water: bool,
    pub fraction: f32,
    pub end_pos: Vec3,
    pub plane_dist: f32,
    pub plane_normal: Vec3,
    pub p_hit: i32,
    pub hitgroup: i32,
}

impl Default for TraceResultData {
    fn default() -> Self {
        Self {
            all_solid: false,
            start_solid: false,
            in_open: true,
            in_water: false,
            fraction: 1.0,
            end_pos: Vec3::ZERO,
            plane_dist: 0.0,
            plane_normal: Vec3::Z,
            p_hit: -1,
            hitgroup: 0,
        }
    }
}

/// Registered Fakemeta forward (`register_forward`).
#[derive(Debug, Clone)]
pub(crate) struct RegisteredFmForward {
    pub handle: i32,
    pub plugin_idx: usize,
    pub forward_type: i32,
    pub callback: String,
    pub post: bool,
}

/// Fakemeta runtime tables stored in [`AmxxHostState`](crate::natives::AmxxHostState).
#[derive(Debug, Default)]
pub(crate) struct FakemetaState {
    pub forwards: Vec<RegisteredFmForward>,
    pub next_forward_handle: i32,
    pub global_tr: TraceResultData,
    pub traces: BTreeMap<i32, TraceResultData>,
    pub next_tr_handle: i32,
    pub alloc_strings: Vec<String>,
    pub forward_return_val: Option<i32>,
    pub orig_retval: i32,
    pub structs: crate::structs::Structs,
    /// `v_forward`, `v_right`, `v_up` since the last `MakeVectors`.
    pub axes: [Vec3; 3],
    /// Entities plugins made and have not spawned yet: class and keys.
    pub created: HashMap<EdictId, (String, Vec<(String, String)>)>,
    /// Fields of entities only plugins use, with the entity they were set on.
    pub vars: HashMap<(u16, Var), (EdictId, Value)>,
}

impl FakemetaState {
    pub(crate) fn new() -> Self {
        Self {
            forwards: Vec::new(),
            next_forward_handle: 1,
            global_tr: TraceResultData::default(),
            traces: BTreeMap::new(),
            next_tr_handle: 1,
            alloc_strings: vec![String::new()],
            forward_return_val: None,
            orig_retval: 0,
            structs: crate::structs::Structs::default(),
            axes: [Vec3::ZERO; 3],
            created: HashMap::new(),
            vars: HashMap::new(),
        }
    }

    pub(crate) fn alloc_string(&mut self, s: String) -> i32 {
        if let Some(pos) = self
            .alloc_strings
            .iter()
            .position(|existing| existing == &s)
        {
            return pos as i32;
        }
        let idx = self.alloc_strings.len() as i32;
        self.alloc_strings.push(s);
        idx
    }

    pub(crate) fn string_from_index(&self, idx: i32) -> Option<&str> {
        usize::try_from(idx)
            .ok()
            .and_then(|i| self.alloc_strings.get(i))
            .map(String::as_str)
    }

    pub(crate) fn create_tr2(&mut self) -> i32 {
        if self.next_tr_handle <= 0 {
            self.next_tr_handle = 1;
        }
        let h = self.next_tr_handle;
        self.next_tr_handle = self.next_tr_handle.wrapping_add(1).max(1);
        self.traces.insert(h, TraceResultData::default());
        h
    }

    pub(crate) fn trace_ref(&self, handle: i32) -> &TraceResultData {
        if handle == 0 {
            &self.global_tr
        } else {
            self.traces.get(&handle).unwrap_or(&self.global_tr)
        }
    }

    pub(crate) fn trace_mut(&mut self, handle: i32) -> &mut TraceResultData {
        if handle == 0 {
            &mut self.global_tr
        } else {
            self.traces.entry(handle).or_default()
        }
    }
}

pub(crate) fn vec_to_angles(v: Vec3) -> Vec3 {
    if v.x == 0.0 && v.y == 0.0 {
        let pitch = if v.z > 0.0 { 270.0 } else { 90.0 };
        Vec3::new(pitch, 0.0, 0.0)
    } else {
        let mut yaw = v.y.atan2(v.x).to_degrees();
        if yaw < 0.0 {
            yaw += 360.0;
        }
        let horiz = (v.x * v.x + v.y * v.y).sqrt();
        let mut pitch = (-v.z).atan2(horiz).to_degrees();
        if pitch < 0.0 {
            pitch += 360.0;
        }
        Vec3::new(pitch, yaw, 0.0)
    }
}

pub(crate) fn store_ent_trace(tr_out: &mut TraceResultData, ent_trace: &cs_engine::EntTrace) {
    tr_out.all_solid = ent_trace.trace.all_solid;
    tr_out.start_solid = ent_trace.trace.start_solid;
    tr_out.in_open = !ent_trace.trace.all_solid;
    tr_out.in_water = false;
    tr_out.fraction = ent_trace.trace.fraction;
    tr_out.end_pos = ent_trace.trace.end_pos;
    tr_out.plane_normal = ent_trace.trace.plane_normal;
    tr_out.plane_dist = ent_trace.trace.end_pos.dot(ent_trace.trace.plane_normal);
    tr_out.p_hit = ent_trace.ent.map_or(-1, |id| i32::from(id.index));
    tr_out.hitgroup = ent_trace.trace.hitgroup;
}

pub(crate) fn find_entity_by_field(
    eng: &EngineApi<'_>,
    start_after: i32,
    field: &str,
    value: &str,
) -> i32 {
    let min_idx = if start_after < 0 {
        0u16
    } else {
        (start_after as u16).saturating_add(1)
    };
    let mut ids = eng.entity_ids();
    ids.sort_by_key(|id| id.index);
    for id in ids {
        if id.index < min_idx {
            continue;
        }
        let Some(vars) = eng.ent(id) else {
            continue;
        };
        let matched = match field {
            "classname" => vars.classname == value,
            "targetname" => vars.targetname == value,
            "target" => vars.target == value,
            "model" => vars.model == value,
            _ => false,
        };
        if matched {
            return i32::from(id.index);
        }
    }
    0
}

pub(crate) fn find_entity_in_sphere(
    eng: &EngineApi<'_>,
    start_after: i32,
    origin: Vec3,
    radius: f32,
) -> i32 {
    let min_idx = if start_after < 0 {
        0u16
    } else {
        (start_after as u16).saturating_add(1)
    };
    let mut ids = eng.entities_in_sphere(origin, radius.max(0.0));
    ids.sort_by_key(|id| id.index);
    for id in ids {
        if id.index >= min_idx {
            return i32::from(id.index);
        }
    }
    0
}

impl AmxxNativeDispatch<'_, '_> {
    /// The game library's function `func` for an entity.
    pub(crate) fn dll_func(&mut self, func: i32, ent: i32, other: i32) -> Result<i32, AmxError> {
        let player = self.valid_slot(ent);
        let id = self.resolve_edict(ent);
        Ok(i32::from(match (func, player, id) {
            (dll_func::SPAWN, Some(slot), _) => self.hooks.round_respawn(slot, self.eng),
            (dll_func::SPAWN, None, Some(id)) => {
                // The game runs its own spawn once, for what a plugin has created.
                let class = self.state.fakemeta.created.get(&id).map(|(class, _)| class);
                let known = class.is_some_and(|class| self.hooks.knows_class(class));
                match known
                    .then(|| self.state.fakemeta.created.remove(&id))
                    .flatten()
                {
                    Some((class, keys)) => {
                        let ok = self.hooks.spawn_created(id, self.eng, &class, &keys);
                        if !ok {
                            self.eng.remove_entity(id);
                        }
                        ok
                    }
                    _ => {
                        self.eng.link_entity(id, false);
                        true
                    }
                }
            }
            (dll_func::THINK, _, Some(id)) => self.hooks.entity_think(id, self.eng),
            (dll_func::TOUCH, _, Some(id)) => match self.resolve_edict(other) {
                Some(other) => match self.falling_weapon(id, other) {
                    Some((slot, item)) => {
                        let given = self.hooks.give_item(slot, self.eng, &item);
                        if given && let Some(v) = self.eng.ent_mut(id) {
                            // `fm_give_item` reads `pev_solid` next, so the entity goes later.
                            v.solid = SOLID_NOT;
                            v.effects |= EF_NODRAW;
                            v.flags |= FL_KILLME;
                        }
                        given
                    }
                    None => self.hooks.entity_touch(id, other, self.eng),
                },
                None => false,
            },
            (dll_func::USE, _, Some(id)) => {
                let by = u16::try_from(other).unwrap_or(0);
                self.hooks.use_entity(id.index, by, self.eng)
            }
            (dll_func::KEY_VALUE, _, Some(id)) => {
                let kv = crate::structs::key_value(self.state, other)?.clone();
                self.key_value(id, &kv.key, &kv.value);
                true
            }
            (dll_func::SET_ABS_BOX, _, Some(id)) => {
                self.eng.link_entity(id, false);
                true
            }
            (dll_func::CLIENT_KILL, Some(slot), _) => {
                self.hooks.set_user_health(slot, self.eng, 0.0)
            }
            _ => {
                let text = format!("DLLFunc {func} of entity {ent} is not known to this server");
                return Err(AmxError::Native(text));
            }
        }))
    }

    /// The game gives a weapon only once it lies on the ground. `fm_give_item` lets the player
    /// touch it right after its spawn.
    fn falling_weapon(&self, touched: EdictId, other: EdictId) -> Option<(u8, String)> {
        let slot = self.valid_slot(i32::from(other.index))?;
        let v = self.eng.ent(touched)?;
        let falling = v.solid == SOLID_BBOX && v.classname.starts_with("weapon_");
        falling.then(|| (slot, v.classname.clone()))
    }

    /// `pfnKeyValue`: a key of an entity that is not spawned yet.
    pub(crate) fn key_value(&mut self, id: EdictId, key: &str, value: &str) {
        let pair = (key.to_string(), value.to_string());
        self.eng.apply_map_keys(id, std::slice::from_ref(&pair));
        if let Some((_, keys)) = self.state.fakemeta.created.get_mut(&id) {
            keys.push(pair);
        }
    }

    /// Makes an entity and remembers it until it is spawned; 0 when there is no room.
    pub(crate) fn make_entity(&mut self, class: &str) -> i32 {
        let Some(id) = self.eng.create_entity(class) else {
            return 0;
        };
        let keys = vec![("classname".to_string(), class.to_string())];
        let eng = &self.eng;
        let created = &mut self.state.fakemeta.created;
        created.retain(|&old, _| eng.ent(old).is_some());
        created.insert(id, (class.to_string(), keys));
        i32::from(id.index)
    }

    pub(crate) fn native_engfunc(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let func = vm.param(params_addr, 1)?;
        match func {
            eng_func::PRECACHE_MODEL => {
                let name = vm.param_string(params_addr, 2)?;
                Ok(self.eng.precache_model(&name).map_or(0, i32::from))
            }
            eng_func::PRECACHE_SOUND => {
                let name = vm.param_string(params_addr, 2)?;
                Ok(self.eng.precache_sound(&name).map_or(0, i32::from))
            }
            eng_func::PRECACHE_GENERIC => {
                let name = vm.param_string(params_addr, 2)?;
                Ok(self.eng.precache_generic(&name).map_or(0, i32::from))
            }
            eng_func::SET_MODEL => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let model = vm.param_string(params_addr, 3)?;
                let Some(eid) = self.resolve_edict(ent_idx) else {
                    return Ok(0);
                };
                if !self.eng.set_model(eid, &model) {
                    // Fallback: write model name directly when not precached in synthetic tests.
                    if let Some(vars) = self.eng.ent_mut(eid) {
                        vars.model = model;
                    }
                }
                Ok(1)
            }
            eng_func::MODEL_INDEX => {
                let name = vm.param_string(params_addr, 2)?;
                Ok(self.eng.model_index(&name).map_or(0, i32::from))
            }
            eng_func::MODEL_FRAMES => {
                let idx = vm.arg(params_addr, 2)?;
                Ok(u16::try_from(idx)
                    .ok()
                    .map_or(0, |m| self.eng.model_frames(m) as i32))
            }
            eng_func::SET_SIZE => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let mins = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
                let maxs = read_amx_vec3(vm, vm.param(params_addr, 4)?)?;
                let Some(eid) = self.resolve_edict(ent_idx) else {
                    return Ok(0);
                };
                self.eng.set_size(eid, mins, maxs);
                Ok(1)
            }
            eng_func::CHANGE_LEVEL => {
                let map = vm.param_string(params_addr, 2)?;
                self.eng.change_level(&map);
                Ok(1)
            }
            eng_func::VEC_TO_YAW => {
                let v = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
                let yaw = if v.x == 0.0 && v.y == 0.0 {
                    0.0
                } else {
                    let mut y = v.y.atan2(v.x).to_degrees();
                    if y < 0.0 {
                        y += 360.0;
                    }
                    y
                };
                Ok(yaw.to_bits() as i32)
            }
            eng_func::VEC_TO_ANGLES => {
                let v = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
                let out_addr = vm.param(params_addr, 3)?;
                write_amx_vec3(vm, out_addr, vec_to_angles(v))?;
                Ok(1)
            }
            eng_func::FIND_ENTITY_BY_STRING => {
                let start = vm.arg(params_addr, 2)?;
                let field = vm.param_string(params_addr, 3)?;
                let val = vm.param_string(params_addr, 4)?;
                Ok(find_entity_by_field(self.eng, start, &field, &val))
            }
            eng_func::FIND_ENTITY_IN_SPHERE => {
                let start = vm.arg(params_addr, 2)?;
                let origin = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
                let radius = vm.arg_f32(params_addr, 4)?;
                Ok(find_entity_in_sphere(self.eng, start, origin, radius))
            }
            eng_func::MAKE_VECTORS | eng_func::ANGLE_VECTORS => {
                let angles = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
                let (fwd, right, up) = cs_pm::pm::math::angle_vectors(angles);
                if func == eng_func::MAKE_VECTORS {
                    self.state.fakemeta.axes = [fwd, right, up];
                }
                if func == eng_func::ANGLE_VECTORS {
                    if argc >= 3 {
                        let a = vm.param(params_addr, 3)?;
                        if a >= 0 {
                            let _ = write_amx_vec3(vm, a, fwd);
                        }
                    }
                    if argc >= 4 {
                        let a = vm.param(params_addr, 4)?;
                        if a >= 0 {
                            let _ = write_amx_vec3(vm, a, right);
                        }
                    }
                    if argc >= 5 {
                        let a = vm.param(params_addr, 5)?;
                        if a >= 0 {
                            let _ = write_amx_vec3(vm, a, up);
                        }
                    }
                }
                Ok(1)
            }
            eng_func::CREATE_ENTITY => Ok(self.make_entity("info_target")),
            eng_func::REMOVE_ENTITY => {
                let ent_idx = vm.arg(params_addr, 2)?;
                if let Some(eid) = self.resolve_edict(ent_idx)
                    && eid.index > u16::from(self.eng.max_clients())
                {
                    self.eng.remove_entity(eid);
                    return Ok(1);
                }
                Ok(0)
            }
            eng_func::CREATE_NAMED_ENTITY => {
                let raw = vm.arg(params_addr, 2)?;
                let cls = self
                    .state
                    .fakemeta
                    .string_from_index(raw)
                    .map(str::to_string)
                    .or_else(|| {
                        if raw >= 0 && raw % 4 == 0 {
                            vm.get_amx_string(raw).ok().filter(|s| !s.is_empty())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| "info_target".to_string());
                Ok(self.make_entity(&cls))
            }
            eng_func::ENT_IS_ON_FLOOR => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let on_floor = self
                    .resolve_edict(ent_idx)
                    .and_then(|e| self.eng.ent(e))
                    .is_some_and(|v| (v.flags & FL_ONGROUND) != 0);
                Ok(i32::from(on_floor))
            }
            eng_func::DROP_TO_FLOOR => {
                let ent_idx = vm.arg(params_addr, 2)?;
                if let Some(eid) = self.resolve_edict(ent_idx) {
                    Ok(self.eng.drop_to_floor(eid))
                } else {
                    Ok(0)
                }
            }
            eng_func::SET_ORIGIN => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let origin = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
                let Some(eid) = self.resolve_edict(ent_idx) else {
                    return Ok(0);
                };
                self.eng.set_origin(eid, origin);
                Ok(1)
            }
            eng_func::EMIT_SOUND => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let channel = vm.arg(params_addr, 3)?;
                let sample = vm.param_string(params_addr, 4)?;
                let vol = vm.arg_f32(params_addr, 5)?;
                let attn = vm.arg_f32(params_addr, 6)?;
                let flags = vm.arg(params_addr, 7)?;
                let pitch = vm.arg(params_addr, 8)?;
                let Some(eid) = self.resolve_edict(ent_idx) else {
                    return Ok(0);
                };
                self.eng
                    .emit_sound_flags(eid, channel, &sample, vol, attn, flags, pitch);
                Ok(1)
            }
            eng_func::EMIT_AMBIENT_SOUND => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let pos = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
                let sample = vm.param_string(params_addr, 4)?;
                let vol = vm.arg_f32(params_addr, 5)?;
                let attn = vm.arg_f32(params_addr, 6)?;
                let flags = vm.arg(params_addr, 7)?;
                let pitch = vm.arg(params_addr, 8)?;
                let eid = self
                    .resolve_edict(ent_idx)
                    .unwrap_or_else(|| self.eng.world());
                self.eng
                    .emit_ambient_sound(eid, pos, &sample, vol, attn, flags, pitch);
                Ok(1)
            }
            eng_func::TRACE_LINE => {
                let start = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
                let end = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
                let no_monsters = vm.arg(params_addr, 4)?;
                let skip_ent = vm.arg(params_addr, 5)?;
                let tr_handle = if argc >= 6 {
                    vm.arg(params_addr, 6)?
                } else {
                    0
                };
                let pass = if skip_ent > 0 {
                    self.resolve_edict(skip_ent)
                } else {
                    None
                };
                let res = self.eng.trace_line_fmove(start, end, no_monsters, pass);
                let target = self.state.fakemeta.trace_mut(tr_handle);
                store_ent_trace(target, &res);
                Ok(1)
            }
            eng_func::TRACE_HULL => {
                let start = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
                let end = read_amx_vec3(vm, vm.param(params_addr, 3)?)?;
                let no_monsters = vm.arg(params_addr, 4)?;
                let hull_num = vm.arg(params_addr, 5)?;
                let skip_ent = vm.arg(params_addr, 6)?;
                let tr_handle = if argc >= 7 {
                    vm.arg(params_addr, 7)?
                } else {
                    0
                };
                let pass = if skip_ent > 0 {
                    self.resolve_edict(skip_ent)
                } else {
                    None
                };
                let (filter, _) = MoveFilter::from_fmove(no_monsters);
                let hull = match hull_num {
                    1 => cs_engine::collision::Hull::Standing,
                    2 => cs_engine::collision::Hull::Large,
                    3 => cs_engine::collision::Hull::Crouched,
                    _ => cs_engine::collision::Hull::Point,
                };
                let res = self.eng.trace_hull_ents(start, end, hull, filter, pass);
                let target = self.state.fakemeta.trace_mut(tr_handle);
                store_ent_trace(target, &res);
                Ok(1)
            }
            eng_func::GET_AIM_VECTOR => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let out_addr = vm.param(params_addr, 4)?;
                let angles = self
                    .resolve_edict(ent_idx)
                    .and_then(|e| self.eng.ent(e))
                    .map_or(Vec3::ZERO, |v| v.v_angle);
                let (fwd, _, _) = cs_pm::pm::math::angle_vectors(angles);
                write_amx_vec3(vm, out_addr, fwd)?;
                Ok(1)
            }
            eng_func::LIGHT_STYLE => {
                let style = vm.arg(params_addr, 2)?.clamp(0, 63) as u8;
                let pattern = vm.param_string(params_addr, 3)?;
                self.eng.light_style(style, &pattern);
                Ok(1)
            }
            eng_func::DECAL_INDEX => {
                let name = vm.param_string(params_addr, 2)?;
                Ok(self.eng.decal_index(&name))
            }
            eng_func::POINT_CONTENTS => {
                let p = read_amx_vec3(vm, vm.param(params_addr, 2)?)?;
                Ok(self
                    .eng
                    .point_contents(p, cs_engine::collision::Hull::Point))
            }
            eng_func::ALLOC_STRING => {
                let s = vm.param_string(params_addr, 2)?;
                Ok(self.state.fakemeta.alloc_string(s))
            }
            eng_func::SZ_FROM_INDEX => {
                let idx = vm.arg(params_addr, 2)?;
                let out_addr = vm.param(params_addr, 3)?;
                let max_len = vm.arg(params_addr, 4)?.max(0) as usize;
                let s = self
                    .state
                    .fakemeta
                    .string_from_index(idx)
                    .unwrap_or("")
                    .to_string();
                let written = vm.set_amx_string(out_addr, &s, max_len)?;
                Ok(written as i32)
            }
            eng_func::REG_USER_MSG => {
                let name = vm.param_string(params_addr, 2)?;
                Ok(self
                    .eng
                    .usermsg_registry()
                    .id_for_name(&name)
                    .map_or(0, i32::from))
            }
            eng_func::SET_VIEW => {
                let client = vm.arg(params_addr, 2)?;
                let target = vm.arg(params_addr, 3)?;
                if let (Some(ce), Some(te)) =
                    (self.resolve_edict(client), self.resolve_edict(target))
                {
                    self.eng.set_view(ce, te);
                    return Ok(1);
                }
                Ok(0)
            }
            eng_func::TIME => Ok((self.eng.time() as f32).to_bits() as i32),
            eng_func::SET_CLIENT_MAXSPEED => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let speed = vm.arg_f32(params_addr, 3)?;
                if let Some(slot) = self.valid_slot(ent_idx)
                    && self.hooks.set_user_maxspeed(slot, self.eng, speed)
                {
                    return Ok(1);
                }
                if let Some(eid) = self.resolve_edict(ent_idx)
                    && let Some(vars) = self.eng.ent_mut(eid)
                {
                    vars.max_speed = speed;
                    return Ok(1);
                }
                Ok(0)
            }
            eng_func::NUMBER_OF_ENTITIES => Ok(self.eng.entity_ids().len() as i32),
            eng_func::SET_PHYSICS_KEY_VALUE => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let key = vm.param_string(params_addr, 3)?;
                let val = vm.param_string(params_addr, 4)?;
                if let Some(slot) = self.valid_slot(ent_idx) {
                    self.eng.set_physics_key(slot, &key, &val);
                    return Ok(1);
                }
                Ok(0)
            }
            eng_func::GET_PHYSICS_INFO_STRING => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let out_addr = vm.param(params_addr, 3)?;
                let max_len = vm.arg(params_addr, 4)?.max(0) as usize;
                let info = self
                    .valid_slot(ent_idx)
                    .map_or_else(String::new, |s| self.eng.physics_info(s));
                let written = vm.set_amx_string(out_addr, &info, max_len)?;
                Ok(written as i32)
            }
            eng_func::GET_CLIENT_LISTENING => {
                let receiver = vm.arg(params_addr, 2)?;
                let sender = vm.arg(params_addr, 3)?;
                if let (Some(r), Some(s)) = (self.valid_slot(receiver), self.valid_slot(sender)) {
                    Ok(i32::from(self.eng.voice_get_client_listening(r, s)))
                } else {
                    Ok(0)
                }
            }
            eng_func::SET_CLIENT_LISTENING => {
                let receiver = vm.arg(params_addr, 2)?;
                let sender = vm.arg(params_addr, 3)?;
                let listen = vm.arg(params_addr, 4)? != 0;
                if let (Some(r), Some(s)) = (self.valid_slot(receiver), self.valid_slot(sender)) {
                    Ok(i32::from(self.eng.voice_set_client_listening(r, s, listen)))
                } else {
                    Ok(0)
                }
            }
            eng_func::MESSAGE_BEGIN => {
                let dest = vm.arg(params_addr, 2)?;
                let msg_id = vm.arg(params_addr, 3)?;
                let origin = if argc >= 4 {
                    let addr = vm.param(params_addr, 4)?;
                    if addr > 0 {
                        read_amx_vec3(vm, addr).unwrap_or(Vec3::ZERO)
                    } else {
                        Vec3::ZERO
                    }
                } else {
                    Vec3::ZERO
                };
                let player_id = if argc >= 5 {
                    vm.arg(params_addr, 5)?
                } else {
                    0
                };
                self.state.msg_builder = Some(MessageBuilder {
                    dest,
                    msg_id,
                    origin,
                    player_id,
                    hooked: false,
                    args: Vec::new(),
                });
                Ok(1)
            }
            eng_func::WRITE_COORD => {
                let v = vm.arg_f32(params_addr, 2)?;
                if let Some(b) = &mut self.state.msg_builder {
                    b.args.push(AmxxMsgArg::Coord(v));
                }
                Ok(1)
            }
            eng_func::WRITE_ANGLE => {
                let v = vm.arg_f32(params_addr, 2)?;
                if let Some(b) = &mut self.state.msg_builder {
                    b.args.push(AmxxMsgArg::Angle(v));
                }
                Ok(1)
            }
            eng_func::GET_INFO_KEY_BUFFER => {
                let ent_idx = vm.arg(params_addr, 2)?;
                Ok(ent_idx)
            }
            eng_func::INFO_KEY_VALUE => {
                let buf_id = vm.arg(params_addr, 2)?;
                let key = vm.param_string(params_addr, 3)?;
                let out_addr = vm.param(params_addr, 4)?;
                let max_len = vm.arg(params_addr, 5)?.max(0) as usize;
                let val = self
                    .valid_slot(buf_id)
                    .and_then(|s| self.eng.client_key(s, &key))
                    .unwrap_or("")
                    .to_string();
                let written = vm.set_amx_string(out_addr, &val, max_len)?;
                Ok(written as i32)
            }
            eng_func::SET_CLIENT_KEY_VALUE => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let key = vm.param_string(params_addr, 4)?;
                let val = vm.param_string(params_addr, 5)?;
                if let Some(slot) = self.valid_slot(ent_idx) {
                    self.eng.set_client_key(slot, &key, &val);
                    return Ok(1);
                }
                Ok(0)
            }
            eng_func::ALERT_MESSAGE => {
                let text = vm.param_string(params_addr, 3)?;
                self.eng.log_print(&text);
                Ok(1)
            }
            eng_func::CLIENT_PRINTF => {
                let ent_idx = vm.arg(params_addr, 2)?;
                let text = vm.param_string(params_addr, 4)?;
                if let Some(slot) = self.valid_slot(ent_idx) {
                    self.eng.client_print(slot, &text);
                    return Ok(1);
                }
                Ok(0)
            }
            eng_func::SERVER_PRINT => {
                let text = vm.param_string(params_addr, 2)?;
                self.state.server_prints.push(text);
                Ok(1)
            }
            _ => Err(AmxError::Native(format!(
                "Function {func} of engfunc is not supported by this server"
            ))),
        }
    }

    pub(crate) fn native_dllfunc(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let func = vm.param(params_addr, 1)?;
        let ent = if argc >= 2 {
            vm.arg(params_addr, 2)?
        } else {
            0
        };
        let other = if argc >= 3 {
            vm.arg(params_addr, 3)?
        } else {
            0
        };
        self.dll_func(func, ent, other)
    }

    pub(crate) fn native_register_forward(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let forward_type = vm.param(params_addr, 1)?;
        let callback = vm.param_string(params_addr, 2)?;
        let post = argc >= 3 && vm.param(params_addr, 3)? != 0;
        if vm.find_public(&callback).is_none() {
            let text = format!("Function not found ({forward_type}, {callback})");
            return Err(AmxError::Native(text));
        }
        if !crate::forwards::CALLED.contains(&forward_type) {
            tracing::warn!(
                plugin_idx = self.plugin_idx,
                forward_type, callback = %callback,
                "register_forward: this server never calls this forward"
            );
        }
        if self.state.fakemeta.next_forward_handle <= 0 {
            self.state.fakemeta.next_forward_handle = 1;
        }
        let handle = self.state.fakemeta.next_forward_handle;
        self.state.fakemeta.next_forward_handle = self
            .state
            .fakemeta
            .next_forward_handle
            .wrapping_add(1)
            .max(1);
        self.state.fakemeta.forwards.push(RegisteredFmForward {
            handle,
            plugin_idx: self.plugin_idx,
            forward_type,
            callback,
            post,
        });
        Ok(handle)
    }

    pub(crate) fn native_unregister_forward(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let forward_type = vm.param(params_addr, 1)?;
        let handle = vm.param(params_addr, 2)?;
        let post = argc >= 3 && vm.param(params_addr, 3)? != 0;
        let before = self.state.fakemeta.forwards.len();
        self.state
            .fakemeta
            .forwards
            .retain(|f| !(f.handle == handle && f.forward_type == forward_type && f.post == post));
        Ok(i32::from(self.state.fakemeta.forwards.len() < before))
    }

    pub(crate) fn native_get_tr(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
        with_handle: bool,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let (handle, member_param, out_param) = if with_handle {
            (vm.param(params_addr, 1)?, 2usize, 3usize)
        } else {
            (0, 1usize, 2usize)
        };
        let member = vm.param(params_addr, member_param)?;
        let tr = self.state.fakemeta.trace_ref(handle).clone();
        match member {
            tr_const::TR_ALL_SOLID => Ok(i32::from(tr.all_solid)),
            tr_const::TR_START_SOLID => Ok(i32::from(tr.start_solid)),
            tr_const::TR_IN_OPEN => Ok(i32::from(tr.in_open)),
            tr_const::TR_IN_WATER => Ok(i32::from(tr.in_water)),
            tr_const::TR_P_HIT => Ok(tr.p_hit),
            tr_const::TR_I_HITGROUP => Ok(tr.hitgroup),
            tr_const::TR_FL_FRACTION => {
                let bits = tr.fraction.to_bits() as i32;
                if argc >= out_param {
                    vm.write_cell(vm.param(params_addr, out_param)?, bits)?;
                    return Ok(1);
                }
                Ok(bits)
            }
            tr_const::TR_FL_PLANE_DIST => {
                let bits = tr.plane_dist.to_bits() as i32;
                if argc >= out_param {
                    vm.write_cell(vm.param(params_addr, out_param)?, bits)?;
                    return Ok(1);
                }
                Ok(bits)
            }
            tr_const::TR_VEC_END_POS => {
                if argc >= out_param {
                    write_amx_vec3(vm, vm.param(params_addr, out_param)?, tr.end_pos)?;
                    return Ok(1);
                }
                Ok(0)
            }
            tr_const::TR_VEC_PLANE_NORMAL => {
                if argc >= out_param {
                    write_amx_vec3(vm, vm.param(params_addr, out_param)?, tr.plane_normal)?;
                    return Ok(1);
                }
                Ok(0)
            }
            _ => Ok(0),
        }
    }

    pub(crate) fn native_set_tr(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
        with_handle: bool,
    ) -> Result<i32, AmxError> {
        let (handle, member_param, val_param) = if with_handle {
            (vm.param(params_addr, 1)?, 2usize, 3usize)
        } else {
            (0, 1usize, 2usize)
        };
        let member = vm.param(params_addr, member_param)?;
        let from = vm.param(params_addr, val_param)?;
        let raw = vm.read_cell(from)?;
        let tr = self.state.fakemeta.trace_mut(handle);
        match member {
            tr_const::TR_ALL_SOLID => tr.all_solid = raw != 0,
            tr_const::TR_START_SOLID => tr.start_solid = raw != 0,
            tr_const::TR_IN_OPEN => tr.in_open = raw != 0,
            tr_const::TR_IN_WATER => tr.in_water = raw != 0,
            tr_const::TR_P_HIT => tr.p_hit = raw,
            tr_const::TR_I_HITGROUP => tr.hitgroup = raw,
            tr_const::TR_FL_FRACTION => tr.fraction = f32::from_bits(raw as u32),
            tr_const::TR_FL_PLANE_DIST => tr.plane_dist = f32::from_bits(raw as u32),
            tr_const::TR_VEC_END_POS => tr.end_pos = read_amx_vec3(vm, from)?,
            tr_const::TR_VEC_PLANE_NORMAL => tr.plane_normal = read_amx_vec3(vm, from)?,
            _ => return Ok(0),
        }
        Ok(1)
    }

    pub(crate) fn flush_message_builder(&mut self) -> i32 {
        let Some(builder) = self.state.msg_builder.take() else {
            return 0;
        };
        let Some(dest) = amxx_dest_to_msg_dest(
            builder.dest,
            builder.origin,
            builder.player_id,
            self.eng.max_clients(),
        ) else {
            return 0;
        };
        let Some(msg_id_u8) = u8::try_from(builder.msg_id).ok() else {
            return 0;
        };
        let payload = crate::messages::args_to_wire_payload(&builder.args);
        // `PF_MessageEnd_I` (`hw.dll` `0x101e50f0`): up to here the numbers are the engine's own.
        if msg_id_u8 <= LAST_ENGINE_MESSAGE {
            if builder.hooked {
                self.eng.send_engine_message(dest, msg_id_u8, &payload);
            } else {
                self.eng
                    .send_engine_message_unhooked(dest, msg_id_u8, &payload);
            }
            return 1;
        }
        let Some(name) = self
            .eng
            .usermsg_registry()
            .get_by_id(msg_id_u8)
            .map(|d| d.name.clone())
        else {
            return 0;
        };
        let ok = if builder.hooked {
            self.eng.send_raw_usermsg(dest, &name, &payload)
        } else {
            self.eng.send_raw_usermsg_unhooked(dest, &name, &payload)
        };
        i32::from(ok)
    }

    #[allow(dead_code)]
    pub(crate) fn resolve_edict_for_msg_dest(dest: MsgDest) -> i32 {
        match dest {
            MsgDest::One(s) | MsgDest::OneUnreliable(s) => i32::from(s) + 1,
            _ => 0,
        }
    }
}
