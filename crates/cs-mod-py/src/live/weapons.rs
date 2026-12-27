//! The weapons of players, and the planted bomb.

use cs_mod_host::live::LiveValue;

use super::{Method, Topic, call, from_live, to_live};
use crate::error::PyError;
use crate::value::{HeapObj, NativeObjKind, PyVal};
use crate::vm::{HostBridge, PyVm};

pub(super) const TOPIC: Topic = Topic {
    module: &[Method("bomb", "bomb", &[], from_live)],
    player: &[
        Method("weapon", "player_weapon", &["id?"], weapon),
        Method("hold_fire", "player_hold_fire", &["seconds"], from_live),
    ],
    entity: &[
        Method("explode_time", "c4_explode_time", &[], from_live),
        Method(
            "set_explode_time",
            "c4_set_explode_time",
            &["time"],
            from_live,
        ),
        Method("defuser", "c4_defuser", &[], player),
        Method("set_defusing", "c4_set_defusing", &["on"], from_live),
    ],
    ..Topic::EMPTY
};

fn weapon(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(all) = value else {
        return Ok(PyVal::None);
    };
    let [LiveValue::Int(slot), LiveValue::Int(id)] = all.as_slice() else {
        return Ok(PyVal::None);
    };
    let weapon = NativeObjKind::Weapon {
        slot: *slot as u8,
        id: *id as u8,
    };
    Ok(PyVal::Handle(vm.alloc(HeapObj::Native(weapon))?))
}

fn player(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::Int(slot) = value else {
        return Ok(PyVal::None);
    };
    let player = NativeObjKind::Player(slot as u8);
    Ok(PyVal::Handle(vm.alloc(HeapObj::Native(player))?))
}

/// The arguments that name a weapon.
fn of(slot: u8, id: u8) -> Vec<LiveValue> {
    vec![
        LiveValue::Entity(i64::from(slot) + 1),
        LiveValue::Int(id.into()),
    ]
}

pub(crate) fn get_attr(
    vm: &mut PyVm,
    slot: u8,
    id: u8,
    attr: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let live = match attr {
        "id" => return Ok(PyVal::Int(id.into())),
        "clip" => "weapon_clip",
        "reserve" => "weapon_reserve",
        "silenced" => "weapon_silenced",
        "burst" => "weapon_burst",
        "entity_number" => "weapon_number",
        "custom" => "weapon_custom",
        _ => {
            let why = format!("'Weapon' has no attribute '{attr}'");
            return Err(vm.runtime_err("AttributeError", why));
        }
    };
    let value = call(vm, host, live, &of(slot, id))?;
    match (attr, value) {
        ("silenced" | "burst", LiveValue::Int(on)) => Ok(PyVal::Bool(on != 0)),
        (_, value) => from_live(vm, value),
    }
}

pub(crate) fn set_attr(
    vm: &mut PyVm,
    slot: u8,
    id: u8,
    attr: &str,
    val: &PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<(), PyError> {
    let live = match attr {
        "clip" => "weapon_set_clip",
        "reserve" => "weapon_set_reserve",
        "silenced" => "weapon_set_silenced",
        "burst" => "weapon_set_burst",
        _ => {
            let why = format!("'Weapon' has no writable attribute '{attr}'");
            return Err(vm.runtime_err("AttributeError", why));
        }
    };
    let mut args = of(slot, id);
    args.push(to_live(vm, val)?);
    call(vm, host, live, &args).map(drop)
}
