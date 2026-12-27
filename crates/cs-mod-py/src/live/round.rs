//! The round and the map.

use cs_mod_host::live::LiveValue;

use super::{Method, Topic, call, from_live, yes_no};
use crate::error::PyError;
use crate::value::PyVal;
use crate::vm::{HostBridge, PyVm};

pub(super) const TOPIC: Topic = Topic {
    module: &[Method(
        "end_round",
        "end_round",
        &["winner?", "text?"],
        yes_no,
    )],
    ..Topic::EMPTY
};

/// `mod.time_left` and `mod.objectives`.
pub(crate) fn mod_attr(
    vm: &mut PyVm,
    attr: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let live = match attr {
        "time_left" => "map_time_left",
        _ => "map_objectives",
    };
    let value = call(vm, host, live, &[])?;
    from_live(vm, value)
}

/// An attribute of `mod.round`.
pub(crate) fn get_attr(
    vm: &mut PyVm,
    attr: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let live = match attr {
        "time_left" => "round_time_left",
        "freeze" => "round_freeze",
        "number" => "round_number",
        "ct_score" => "round_ct_score",
        "t_score" => "round_t_score",
        "winner" => "round_winner",
        "bomb" => "round_bomb",
        _ => {
            let why = format!("'Round' has no attribute '{attr}'");
            return Err(vm.runtime_err("AttributeError", why));
        }
    };
    match (attr, call(vm, host, live, &[])?) {
        ("freeze", LiveValue::Int(on)) => Ok(PyVal::Bool(on != 0)),
        (_, value) => from_live(vm, value),
    }
}
