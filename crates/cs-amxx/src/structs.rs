//! The structures fakemeta forwards hand to plugins: `usercmd_t` (`FM_CmdStart`), `clientdata_t`
//! (`FM_UpdateClientData`), `entity_state_t` (`FM_AddToFullPack`) and `KeyValueData`.

use std::collections::BTreeMap;

use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState, GoldSrcUserCmd};
use glam::Vec3;

use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// The handle a forward gives its structure. It is of use only until the forward returns.
pub(crate) const CURRENT: i32 = 1;

#[derive(Debug, Clone, Default)]
pub(crate) struct KeyValue {
    pub class: String,
    pub key: String,
    pub value: String,
    pub handled: i32,
}

/// The structures of the forwards that run now, and the key values plugins keep.
#[derive(Debug, Default)]
pub(crate) struct Structs {
    pub command: Option<GoldSrcUserCmd>,
    pub client: Option<GoldSrcClientData>,
    pub entity: Option<GoldSrcEntityState>,
    /// By handle; 0 always exists.
    pub key_values: BTreeMap<i32, KeyValue>,
}

/// A member of a structure, to read or to write.
pub enum Member<'a> {
    U8(&'a mut u8),
    U16(&'a mut u16),
    I16(&'a mut i16),
    I32(&'a mut i32),
    U32(&'a mut u32),
    Bool(&'a mut bool),
    Float(&'a mut f32),
    Vector(&'a mut Vec3),
    Bytes(&'a mut [u8]),
    Text(&'a mut String),
}

fn fail<T>(text: impl Into<String>) -> Result<T, AmxError> {
    Err(AmxError::Native(text.into()))
}

/// Whole numbers are returned, the rest goes to parameter `at`.
pub(crate) fn read(vm: &mut PawnVm, p: i32, at: usize, member: Member<'_>) -> Res {
    let whole = match &member {
        Member::U8(v) => Some(i32::from(**v)),
        Member::U16(v) => Some(i32::from(**v)),
        Member::I16(v) => Some(i32::from(**v)),
        Member::I32(v) => Some(**v),
        Member::U32(v) => Some(**v as i32),
        Member::Bool(v) => Some(i32::from(**v)),
        _ => None,
    };
    let params = vm.param_count(p)?;
    if let Some(v) = whole {
        if params >= at {
            vm.write_cell(vm.param(p, at)?, v)?;
        }
        return Ok(v);
    }
    if params < at {
        return fail("No data passed");
    }
    let out = vm.param(p, at)?;
    match member {
        Member::Float(v) => vm.write_cell(out, v.to_bits() as i32)?,
        Member::Vector(v) => {
            for (i, x) in v.to_array().into_iter().enumerate() {
                vm.write_cell(out + 4 * i as i32, x.to_bits() as i32)?;
            }
        }
        Member::Bytes(v) => {
            for (i, x) in v.iter().enumerate() {
                vm.write_cell(out + 4 * i as i32, i32::from(*x))?;
            }
        }
        Member::Text(v) => {
            let max = vm.arg(p, at + 1)?.max(0) as usize;
            return Ok(vm.set_bytes(out, v.as_bytes(), max)? as i32);
        }
        _ => {}
    }
    Ok(1)
}

/// Changes a member to what parameter `at` holds.
pub(crate) fn write(vm: &PawnVm, p: i32, at: usize, member: Member<'_>) -> Res {
    if vm.param_count(p)? < at {
        return fail("No data passed");
    }
    let from = vm.param(p, at)?;
    let cell = |i: usize| vm.read_cell(from + 4 * i as i32);
    match member {
        Member::U8(v) => *v = cell(0)? as u8,
        Member::U16(v) => *v = cell(0)? as u16,
        Member::I16(v) => *v = cell(0)? as i16,
        Member::I32(v) => *v = cell(0)?,
        Member::U32(v) => *v = cell(0)? as u32,
        Member::Bool(v) => *v = cell(0)? != 0,
        Member::Float(v) => *v = f32::from_bits(cell(0)? as u32),
        Member::Vector(v) => {
            for i in 0..3 {
                v[i] = f32::from_bits(cell(i)? as u32);
            }
        }
        Member::Bytes(v) => {
            for (i, x) in v.iter_mut().enumerate() {
                *x = cell(i)? as u8;
            }
        }
        Member::Text(v) => *v = vm.get_amx_string(from)?,
    }
    Ok(1)
}

/// `usercmd_*` of the engine module and the member of `UserCmd` it is.
pub(crate) const COMMAND_BY_ENGINE_NUMBER: &[(i32, i32)] = &[
    (1, 3),
    (2, 4),
    (3, 5),
    (6, 0),
    (7, 1),
    (8, 6),
    (9, 7),
    (10, 8),
    (11, 9),
    (12, 10),
    (15, 2),
    (16, 11),
];

pub(crate) fn command_member(c: &mut GoldSrcUserCmd, member: i32) -> Option<Member<'_>> {
    use Member::*;
    Some(match member {
        0 => I16(&mut c.lerp_msec),
        1 => U8(&mut c.msec),
        2 => Vector(&mut c.viewangles),
        3 => Float(&mut c.forwardmove),
        4 => Float(&mut c.sidemove),
        5 => Float(&mut c.upmove),
        6 => U8(&mut c.lightlevel),
        7 => U16(&mut c.buttons),
        8 => U8(&mut c.impulse),
        9 => U8(&mut c.weaponselect),
        10 => I32(&mut c.impact_index),
        11 => Vector(&mut c.impact_position),
        _ => return None,
    })
}

pub(crate) fn client_member(c: &mut GoldSrcClientData, member: i32) -> Option<Member<'_>> {
    use Member::*;
    Some(match member {
        0 => Vector(&mut c.origin),
        1 => Vector(&mut c.velocity),
        2 => I32(&mut c.viewmodel),
        3 => Vector(&mut c.punchangle),
        4 => U32(&mut c.flags),
        5 => I32(&mut c.waterlevel),
        7 => Vector(&mut c.view_ofs),
        8 => Float(&mut c.health),
        9 => I32(&mut c.b_in_duck),
        10 => U32(&mut c.weapons),
        11 => I32(&mut c.fl_time_step_sound),
        12 => I32(&mut c.fl_duck_time),
        13 => I32(&mut c.fl_swim_time),
        14 => I32(&mut c.waterjumptime),
        15 => Float(&mut c.maxspeed),
        16 => Float(&mut c.fov),
        17 => I32(&mut c.weaponanim),
        18 => I32(&mut c.m_i_id),
        19 => I32(&mut c.ammo_shells),
        20 => I32(&mut c.ammo_nails),
        21 => I32(&mut c.ammo_cells),
        22 => I32(&mut c.ammo_rockets),
        23 => Float(&mut c.m_fl_next_attack),
        25 => I32(&mut c.pushmsec),
        26 => I32(&mut c.deadflag),
        27 => Text(&mut c.physinfo),
        28 => I32(&mut c.iuser1),
        29 => I32(&mut c.iuser2),
        30 => I32(&mut c.iuser3),
        31 => I32(&mut c.iuser4),
        32 => Float(&mut c.fuser1),
        33 => Float(&mut c.fuser2),
        34 => Float(&mut c.fuser3),
        37 => Vector(&mut c.vuser2),
        38 => Vector(&mut c.vuser3),
        39 => Vector(&mut c.vuser4),
        _ => return None,
    })
}

pub(crate) fn entity_member(e: &mut GoldSrcEntityState, member: i32) -> Option<Member<'_>> {
    use Member::*;
    Some(match member {
        0 => U8(&mut e.entity_type),
        1 => U16(&mut e.number),
        4 => Vector(&mut e.origin),
        5 => Vector(&mut e.angles),
        6 => U16(&mut e.modelindex),
        7 => U16(&mut e.sequence),
        8 => Float(&mut e.frame),
        9 => U16(&mut e.colormap),
        10 => I16(&mut e.skin),
        11 => U8(&mut e.solid),
        12 => U32(&mut e.effects),
        13 => Float(&mut e.scale),
        14 => U8(&mut e.eflags),
        15 => U8(&mut e.rendermode),
        16 => U8(&mut e.renderamt),
        17 => Bytes(&mut e.rendercolor),
        18 => U8(&mut e.renderfx),
        19 => U8(&mut e.movetype),
        20 => Float(&mut e.animtime),
        21 => Float(&mut e.framerate),
        22 => U8(&mut e.body),
        23 => Bytes(&mut e.controller),
        24 => Bytes(&mut e.blending),
        26 => Vector(&mut e.mins),
        27 => Vector(&mut e.maxs),
        28 => U16(&mut e.aiment),
        29 => U16(&mut e.owner),
        30 => Float(&mut e.friction),
        31 => Float(&mut e.gravity),
        35 => Bool(&mut e.spectator),
        36 => U16(&mut e.weaponmodel),
        37 => U16(&mut e.gaitsequence),
        38 => Vector(&mut e.basevelocity),
        39 => U8(&mut e.usehull),
        46 => Vector(&mut e.startpos),
        47 => Vector(&mut e.endpos),
        48 => Float(&mut e.impacttime),
        49 => Float(&mut e.starttime),
        53 => I32(&mut e.iuser4),
        _ => return None,
    })
}

/// Finds the structure and the member a native was called for and runs `$go` on it.
macro_rules! on_member {
    ($s:ident, $vm:ident, $p:ident, $field:ident, $member:ident, $what:literal, $go:ident) => {{
        let (handle, member) = ($vm.param($p, 1)?, $vm.param($p, 2)?);
        let Some(of) = $s
            .fakemeta
            .structs
            .$field
            .as_mut()
            .filter(|_| handle == CURRENT)
        else {
            return fail(concat!("Invalid ", $what, " handle"));
        };
        match $member(of, member) {
            Some(m) => $go($vm, $p, 3, m),
            None => fail(format!(
                "Member {member} of {} is not known to this server",
                $what
            )),
        }
    }};
}

pub(crate) const STATE_NATIVES: &[(&str, StateFn)] = &[
    ("get_uc", |s, vm, p| {
        on_member!(s, vm, p, command, command_member, "UserCmd", read)
    }),
    ("set_uc", |s, vm, p| {
        on_member!(s, vm, p, command, command_member, "UserCmd", write)
    }),
    ("get_cd", |s, vm, p| {
        on_member!(s, vm, p, client, client_member, "ClientData", read)
    }),
    ("set_cd", |s, vm, p| {
        on_member!(s, vm, p, client, client_member, "ClientData", write)
    }),
    ("get_es", |s, vm, p| {
        on_member!(s, vm, p, entity, entity_member, "EntityState", read)
    }),
    ("set_es", |s, vm, p| {
        on_member!(s, vm, p, entity, entity_member, "EntityState", write)
    }),
    ("create_kvd", |s, _, _| {
        let list = &mut s.fakemeta.structs.key_values;
        let handle = list
            .keys()
            .next_back()
            .map_or(CURRENT, |&last| last.max(0) + 1);
        list.insert(handle, KeyValue::default());
        Ok(handle)
    }),
    ("free_kvd", |s, vm, p| {
        let handle = vm.param(p, 1)?;
        if handle == 0 || s.fakemeta.structs.key_values.remove(&handle).is_none() {
            return fail(format!("Invalid KeyValueData handle ({handle})"));
        }
        Ok(1)
    }),
    ("get_kvd", |s, vm, p| {
        let kv = key_value(s, vm.param(p, 1)?)?;
        let member = vm.param(p, 2)?;
        let member = match member {
            0 => Member::Text(&mut kv.class),
            1 => Member::Text(&mut kv.key),
            2 => Member::Text(&mut kv.value),
            3 => Member::I32(&mut kv.handled),
            _ => return fail(format!("Invalid KeyValueData member: {member}")),
        };
        read(vm, p, 3, member)
    }),
    ("set_kvd", |s, vm, p| {
        let kv = key_value(s, vm.param(p, 1)?)?;
        let member = vm.param(p, 2)?;
        let member = match member {
            0 => Member::Text(&mut kv.class),
            1 => Member::Text(&mut kv.key),
            2 => Member::Text(&mut kv.value),
            3 => Member::I32(&mut kv.handled),
            _ => return fail(format!("Invalid KeyValueData member: {member}")),
        };
        write(vm, p, 3, member)
    }),
];

pub(crate) fn key_value(
    s: &mut crate::natives::AmxxHostState,
    handle: i32,
) -> Result<&mut KeyValue, AmxError> {
    let list = &mut s.fakemeta.structs.key_values;
    if handle == 0 {
        return Ok(list.entry(0).or_default());
    }
    match list.get_mut(&handle) {
        Some(kv) => Ok(kv),
        None => fail(format!("Invalid KeyValueData handle ({handle})")),
    }
}
