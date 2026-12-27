//! Weapons of plugins: `@weapon.on_shot`, `@weapon.on_hit` and `player.buy_custom_weapon`.

use cs_mod_host::live::LiveValue;

use super::{Method, Topic, from_live, made, yes_no};
use crate::error::PyError;
use crate::signature::{Args, Table};
use crate::value::{HeapObj, ObjId, PyVal};
use crate::vm::{HostBridge, PyVm};

pub(super) const TOPIC: Topic = Topic {
    player: &[Method(
        "buy_custom_weapon",
        "custom_weapon_buy",
        &["id"],
        yes_no,
    )],
    ..Topic::EMPTY
};

const ON_SHOT: Method = Method("on_shot", "custom_weapon_on_shot", &["func"], from_live);
const ON_HIT: Method = Method("on_hit", "custom_weapon_on_hit", &["func"], from_live);

/// The methods of a `CustomWeapon`.
pub(crate) const METHODS: Table = &[(ON_SHOT.0, ON_SHOT.2), (ON_HIT.0, ON_HIT.2)];

pub(crate) fn get_attr(vm: &mut PyVm, obj_id: ObjId, attr: &str) -> Result<PyVal, PyError> {
    let method = HeapObj::BoundNativeMethod {
        receiver: PyVal::Handle(obj_id),
        method: format!("custom.{attr}"),
    };
    Ok(PyVal::Handle(vm.alloc(method)?))
}

/// A decorator: it gives the function back.
pub(crate) fn call_method(
    vm: &mut PyVm,
    id: String,
    method: &str,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let found = match method {
        "on_shot" => &ON_SHOT,
        _ => &ON_HIT,
    };
    let [func] = args.list();
    let call_args = vec![LiveValue::Text(id), LiveValue::None];
    made::give(vm, found, call_args, 1, func.clone(), host)?;
    Ok(func)
}
