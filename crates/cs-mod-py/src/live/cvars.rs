//! Cvars of the server: `mod.register_cvar` and `mod.get_cvar` give an object that reads the value
//! from the copy of the server the callback has, so that reading it costs no call.

use super::*;
use crate::value::ObjId;

pub(super) const TOPIC: Topic = Topic {
    player: &[Method(
        "query_cvar",
        "player_query_cvar",
        &["name", "func"],
        from_live,
    )],
    custom: &[("register_cvar", register_cvar), ("get_cvar", get_cvar)],
    ..Topic::EMPTY
};

const ON_CHANGE: Method = Method("on_change", "cvar_on_change", &["func"], from_live);
/// The name of the cvar is not asked for: the watch is enough.
const OFF_CHANGE: Method = Method("off_change", "cvar_off_change", &["watch"], yes_no);

/// The methods of a `Cvar`.
pub(crate) const METHODS: &[&str] = &[
    "set",
    "set_bounds",
    "set_flags",
    "add_flags",
    "remove_flags",
    "on_change",
    "off_change",
];

fn text_of(vm: &PyVm, value: &PyVal) -> String {
    match value {
        PyVal::None => String::new(),
        PyVal::Bool(x) => i32::from(*x).to_string(),
        other => vm.val_to_str(other),
    }
}

fn make(vm: &mut PyVm, name: String, fallback: String) -> Result<PyVal, PyError> {
    let cvar = NativeObjKind::Cvar { name, fallback };
    Ok(PyVal::Handle(vm.alloc(HeapObj::Native(cvar))?))
}

fn register_cvar(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    const PARAMS: [&str; 6] = ["name", "default", "description", "min", "max", "flags"];
    let [name, default, help, low, high, flags] = take(vm, "register_cvar", PARAMS, args, kwargs)?;
    if matches!(name, PyVal::None) {
        return Err(vm.runtime_err("TypeError", "register_cvar() requires a name"));
    }
    let name = vm.val_to_str(&name).to_ascii_lowercase();
    let default = text_of(vm, &default);
    let flags = match flags {
        PyVal::None => 0,
        other => other.as_int().ok_or_else(|| {
            vm.runtime_err("TypeError", "register_cvar: the flags are FCVAR_* numbers")
        })?,
    };
    // Said here and not only by the server, which answers nothing while the plugin is loaded.
    if let (Some(low), Some(high)) = (low.as_float(), high.as_float())
        && low > high
    {
        let why = format!("register_cvar: {}", cs_mod_host::live::TOO_LOW);
        return Err(vm.runtime_err("ValueError", why));
    }
    let call_args = [
        LiveValue::Text(name.clone()),
        LiveValue::Text(default.clone()),
        LiveValue::Text(text_of(vm, &help)),
        LiveValue::Int(flags),
        to_live(vm, &low)?,
        to_live(vm, &high)?,
    ];
    call(vm, host, "cvar_create", &call_args)?;
    make(vm, name, default)
}

fn get_cvar(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let [name] = take(vm, "get_cvar", ["name"], args, kwargs)?;
    let name = vm.val_to_str(&name).to_ascii_lowercase();
    let seen = host
        .as_deref()
        .is_some_and(|h| h.snapshot.cvar(&name).is_some());
    // A protected one is not in the copy: the server says whether this plugin may see it.
    if !seen && call(vm, host, "cvar_value", &[LiveValue::Text(name.clone())])? == LiveValue::None {
        return Ok(PyVal::None);
    }
    make(vm, name, String::new())
}

/// The value now; `fallback` while the plugin is loaded, when there is no server yet.
fn value(
    vm: &mut PyVm,
    host: Option<&mut HostBridge<'_>>,
    name: &str,
    fallback: &str,
) -> Result<String, PyError> {
    let Some(host) = host else {
        return Ok(fallback.to_string());
    };
    if let Some(value) = host.snapshot.cvar(name) {
        return Ok(value.clone());
    }
    match call(
        vm,
        Some(host),
        "cvar_value",
        &[LiveValue::Text(name.into())],
    )? {
        LiveValue::Text(value) => Ok(value),
        _ => Ok(fallback.to_string()),
    }
}

/// What `cvar_info` answers, at place `at`.
fn info(
    vm: &mut PyVm,
    host: Option<&mut HostBridge<'_>>,
    name: &str,
    at: usize,
) -> Result<PyVal, PyError> {
    match call(vm, host, "cvar_info", &[LiveValue::Text(name.into())])? {
        LiveValue::List(mut all) if at < all.len() => from_live(vm, all.swap_remove(at)),
        _ => Ok(PyVal::None),
    }
}

pub(crate) fn get_attr(
    vm: &mut PyVm,
    obj_id: ObjId,
    name: &str,
    fallback: &str,
    attr: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let at = ["default", "description", "flags", "min", "max"];
    if let Some(at) = at.iter().position(|a| *a == attr) {
        return info(vm, host, name, at);
    }
    Ok(match attr {
        "name" => PyVal::Str(name.to_string()),
        "value" => PyVal::Str(value(vm, host, name, fallback)?),
        "float" => PyVal::Float(cs_cvar::q_atof(&value(vm, host, name, fallback)?).into()),
        "int" => PyVal::Int(cs_cvar::q_atof(&value(vm, host, name, fallback)?) as i64),
        "bool" => PyVal::Bool(cs_cvar::q_atof(&value(vm, host, name, fallback)?) as i64 != 0),
        _ if METHODS.contains(&attr) => {
            let method = HeapObj::BoundNativeMethod {
                receiver: PyVal::Handle(obj_id),
                method: format!("cvar.{attr}"),
            };
            PyVal::Handle(vm.alloc(method)?)
        }
        _ => {
            let why = format!("'Cvar' has no attribute '{attr}'");
            return Err(vm.runtime_err("AttributeError", why));
        }
    })
}

pub(crate) fn call_method(
    vm: &mut PyVm,
    name: String,
    method: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let cvar = LiveValue::Text(name);
    match method {
        // Not a decorator: the answer is the number that ends the watch.
        "on_change" => {
            let [func] = take(vm, "on_change", ["func"], args, kwargs)?;
            let call_args = vec![cvar, LiveValue::None];
            return made::give(vm, &ON_CHANGE, call_args, 1, func, host);
        }
        "off_change" => return run(vm, &OFF_CHANGE, [], args, kwargs, host),
        "set" => {
            let [new] = take(vm, "set", ["value"], args, kwargs)?;
            let call_args = [cvar, LiveValue::Text(text_of(vm, &new))];
            call(vm, host, "cvar_set", &call_args)?;
        }
        "set_bounds" => {
            let [low, high] = take(vm, "set_bounds", ["min", "max"], args, kwargs)?;
            let call_args = [cvar, to_live(vm, &low)?, to_live(vm, &high)?];
            call(vm, host, "cvar_set_bounds", &call_args)?;
        }
        _ => {
            let [flags] = take(vm, method, ["flags"], args, kwargs)?;
            let flags = flags.as_int().ok_or_else(|| {
                vm.runtime_err("TypeError", format!("{method}() takes FCVAR_* numbers"))
            })?;
            let (remove, add) = match method {
                "add_flags" => (0, flags),
                "remove_flags" => (flags, 0),
                _ => (-1, flags),
            };
            let call_args = [cvar, LiveValue::Int(remove), LiveValue::Int(add)];
            let done = call(vm, host, "cvar_set_flags", &call_args)?;
            return yes_no(vm, done);
        }
    }
    Ok(PyVal::None)
}
