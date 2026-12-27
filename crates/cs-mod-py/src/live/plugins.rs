//! The other plugins, in any language: which there are, and their functions:
//! `Plugin("physics").box((0, 0, 100), 32)`.

use cs_mod_api::{Permission, RpcValue};

use super::*;
use crate::bindings::{py_of_rpc, require_perm};

const PLUGIN: &str = "Plugin";

pub(super) const TOPIC: Topic = Topic {
    module: &[Method("plugins", "plugins", &[], infos)],
    classes: &[Class {
        name: PLUGIN,
        params: &["name"],
        new: Some(named),
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

fn infos(vm: &mut PyVm, all: LiveValue) -> Result<PyVal, PyError> {
    const NAMES: [&str; 6] = ["id", "title", "version", "language", "status", "cvars"];
    let LiveValue::List(all) = all else {
        return Ok(PyVal::None);
    };
    let all = all.into_iter();
    let all = all.map(|one| record(vm, "PluginInfo", &NAMES, one));
    let all = all.collect::<Result<Vec<_>, _>>()?;
    Ok(PyVal::Handle(vm.alloc(HeapObj::List(all))?))
}

/// `Plugin("physics")`: what the names of its functions start with.
fn named(
    vm: &mut PyVm,
    args: Args<'_>,
    _: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    match args.given("name") {
        Some(PyVal::Str(name)) if !name.is_empty() => Ok(name.as_str().into()),
        _ => Err(vm.runtime_err("TypeError", "Plugin(name) takes the name of a plugin")),
    }
}

/// Every name is a function of the plugin until it is called.
pub(super) fn is_function(class_name: &str, name: &str) -> bool {
    class_name == PLUGIN && !name.starts_with('_')
}

pub(super) fn call_function(
    vm: &mut PyVm,
    name: &str,
    args: &[PyVal],
    kwargs: &BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    if !kwargs.is_empty() {
        let why = format!("{name}() takes its arguments in their order, without names");
        return Err(vm.runtime_err("TypeError", why));
    }
    let Some(h) = host else {
        let why = "functions of other plugins cannot be called while the plugin is loaded";
        return Err(vm.runtime_err("RuntimeError", why));
    };
    if h.services.lock().rpc.resolve_fn(name).is_none() {
        let why = format!("no plugin has the function {name}()");
        return Err(vm.runtime_err("AttributeError", why));
    }
    call_fn(vm, name, args, h)
}

/// Calls a function that some plugin has; `None` when there is none.
pub(crate) fn call_fn(
    vm: &mut PyVm,
    name: &str,
    args: &[PyVal],
    h: &mut HostBridge<'_>,
) -> Result<PyVal, PyError> {
    require_perm(vm, h, Permission::Rpc)?;
    let mut given = Vec::with_capacity(args.len());
    for arg in args {
        add_arg(vm, arg, &mut given);
    }
    let own = {
        let services = h.services.lock();
        let entry = services.rpc.resolve_fn(name);
        entry
            .filter(|e| e.owner_id == h.mod_id && e.runtime == h.runtime_kind)
            .map(|e| e.callback_id)
    };
    // The server cannot call a plugin that is at work.
    if let Some((_, func)) = own.and_then(|id| vm.rpc_exports.get(&id)).cloned() {
        let given = given.iter().filter_map(RpcValue::to_live).collect();
        return crate::runtime::call_export(vm, func, given, h).map(py_of_rpc);
    }
    let host_direct = h.services.lock().rpc.call_host_fn(name, &given);
    let answer = host_direct.or_else(|| h.rpc_dispatcher?.call_rpc(name, &given));
    Ok(answer.map_or(PyVal::None, py_of_rpc))
}

/// A place is three numbers, a player or entity the number of the entity, `None` is 0.
fn add_arg(vm: &PyVm, arg: &PyVal, given: &mut Vec<RpcValue>) {
    let value = match arg {
        PyVal::Int(x) => RpcValue::Int(*x as i32),
        PyVal::Float(x) => RpcValue::Float(*x as f32),
        PyVal::Str(text) => RpcValue::Str(text.clone()),
        other => match to_live(vm, other) {
            Ok(LiveValue::None) => RpcValue::Int(0),
            Ok(LiveValue::Int(x)) => RpcValue::Int(x as i32),
            Ok(LiveValue::Entity(x)) => RpcValue::Int((x & 0xffff) as i32),
            Ok(LiveValue::Vec3(v)) => return given.extend(v.map(RpcValue::Float)),
            _ => RpcValue::Str(vm.val_to_str(other)),
        },
    };
    given.push(value);
}
