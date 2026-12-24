//! `global_get` and `get_global_*`: the engine's `globalvars_t`.

use glam::Vec3;

use crate::natives::{AmxxNativeDispatch, write_amx_vec3};
use crate::players::put;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

enum Value {
    Int(i32),
    Float(f32),
    Vector(Vec3),
    Text(String),
}

/// Each member with its number in `fakemeta_const.inc` and in `engine_const.inc`.
const MEMBERS: &[(&str, i32, i32)] = &[
    ("maxClients", 5, 16),
    ("maxEntities", 6, 17),
    ("time", 9, 8),
    ("frametime", 10, 5),
    ("deathmatch", 12, 2),
    ("coop", 13, 1),
    ("teamplay", 14, 7),
    ("v_forward", 28, 26),
    ("v_up", 29, 28),
    ("v_right", 30, 27),
    ("mapname", 36, 22),
    ("pStringBase", 40, 21),
];

impl AmxxNativeDispatch<'_, '_> {
    fn global(&self, member: &str) -> Option<Value> {
        let [forward, right, up] = self.state.fakemeta.axes;
        Some(match member {
            "maxClients" => Value::Int(i32::from(self.eng.max_clients())),
            "maxEntities" => Value::Int(self.eng.max_entities() as i32),
            "time" => Value::Float(self.eng.time() as f32),
            "frametime" => Value::Float(self.eng.frametime()),
            // `CHalfLifeMultiplay` runs with these two.
            "deathmatch" => Value::Float(1.0),
            "coop" | "teamplay" => Value::Float(0.0),
            "v_forward" => Value::Vector(forward),
            "v_right" => Value::Vector(right),
            "v_up" => Value::Vector(up),
            "mapname" => Value::Text(self.eng.map_name().to_string()),
            _ => return None,
        })
    }

    fn string_at(&self, index: i32) -> String {
        let text = self.state.fakemeta.string_from_index(index);
        text.unwrap_or("").to_string()
    }
}

fn unknown<T>(number: i32) -> Result<T, AmxError> {
    Err(AmxError::Native(format!(
        "Undefined global index: {number}"
    )))
}

fn global_get(d: &mut AmxxNativeDispatch<'_, '_>, vm: &mut PawnVm, p: i32) -> Res {
    let number = vm.param(p, 1)?;
    let Some(&(member, ..)) = MEMBERS.iter().find(|m| m.1 == number) else {
        return unknown(number);
    };
    if member == "pStringBase" {
        let text = d.string_at(vm.arg(p, 2)?);
        let max = vm.arg(p, 4)?.max(0) as usize;
        return Ok(vm.set_bytes(vm.param(p, 3)?, text.as_bytes(), max)? as i32);
    }
    let args = vm.param_count(p)?;
    match d.global(member) {
        Some(Value::Int(n)) if args == 1 => Ok(n),
        Some(Value::Float(f)) if args == 2 => {
            vm.write_cell(vm.param(p, 2)?, f.to_bits() as i32)?;
            Ok(1)
        }
        Some(Value::Vector(v)) if args == 2 => {
            write_amx_vec3(vm, vm.param(p, 2)?, v)?;
            Ok(1)
        }
        Some(Value::Text(text)) if args == 3 => {
            let max = vm.arg(p, 3)?.max(0) as usize;
            Ok(vm.set_bytes(vm.param(p, 2)?, text.as_bytes(), max)? as i32)
        }
        Some(_) => Err(AmxError::Native("Invalid return type".to_string())),
        None => unknown(number),
    }
}

fn by_engine_number(d: &AmxxNativeDispatch<'_, '_>, number: i32) -> Result<Value, AmxError> {
    let member = MEMBERS.iter().find(|m| m.2 == number);
    match member.and_then(|m| d.global(m.0)) {
        Some(value) => Ok(value),
        None => unknown(number),
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("global_get", global_get),
    ("get_global_int", |d, vm, p| {
        let number = vm.param(p, 1)?;
        match by_engine_number(d, number)? {
            Value::Int(n) => Ok(n),
            _ => unknown(number),
        }
    }),
    ("get_global_float", |d, vm, p| {
        let number = vm.param(p, 1)?;
        match by_engine_number(d, number)? {
            Value::Float(f) => Ok(f.to_bits() as i32),
            _ => unknown(number),
        }
    }),
    ("get_global_vector", |d, vm, p| {
        let number = vm.param(p, 1)?;
        match by_engine_number(d, number)? {
            Value::Vector(v) => {
                write_amx_vec3(vm, vm.param(p, 2)?, v)?;
                Ok(1)
            }
            _ => unknown(number),
        }
    }),
    ("get_global_string", |d, vm, p| {
        let number = vm.param(p, 1)?;
        match by_engine_number(d, number)? {
            Value::Text(text) => put(vm, p, 2, text.as_bytes()),
            _ => unknown(number),
        }
    }),
];
