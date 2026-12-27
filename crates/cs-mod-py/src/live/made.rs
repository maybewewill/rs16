//! Objects of the classes in the topics, and functions that go into live calls.

use super::*;
use crate::value::PyDecoratorKind;

/// The names of the classes a plugin can make objects of.
pub(crate) fn classes() -> impl Iterator<Item = &'static str> {
    let all = TOPICS.iter().flat_map(|topic| topic.classes);
    all.filter(|c| c.new.is_some()).map(|c| c.name)
}

fn class(name: &str) -> Option<&'static Class> {
    let mut all = TOPICS.iter().flat_map(|topic| topic.classes);
    all.find(|c| c.name == name)
}

fn method_of(class_name: &str, name: &str) -> Option<&'static Method> {
    class(class_name)?.methods.iter().find(|m| m.0 == name)
}

pub(crate) fn has_method(class_name: &str, name: &str) -> bool {
    method_of(class_name, name).is_some() || plugins::is_function(class_name, name)
}

/// `Name(...)` in a script.
pub(crate) fn make(
    vm: &mut PyVm,
    name: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let made = class(name).and_then(|c| Some((c, c.new?)));
    let Some((class, new)) = made else {
        return Err(vm.runtime_err("TypeError", format!("'{name}' cannot be made")));
    };
    let args = signature::bind(vm, class.name, class.params, args, kwargs)?;
    let key = new(vm, args, host).map_err(|e| {
        let names: Vec<&str> = class.params.iter().map(|p| signature::plain(p)).collect();
        by_name(e, &format!("{}(): ", class.name), 0, &names)
    })?;
    object(vm, class.name, key)
}

pub(super) fn object(vm: &mut PyVm, class: &'static str, key: LiveValue) -> Result<PyVal, PyError> {
    let made = HeapObj::Native(NativeObjKind::Made { class, key });
    Ok(PyVal::Handle(vm.alloc(made)?))
}

/// The arguments of `Name(...)` in the order of its parameters; `usual` has the values of those
/// that were left out.
pub(super) fn fields(
    vm: &PyVm,
    args: Args<'_>,
    usual: &[(&str, &str)],
) -> Result<Vec<LiveValue>, PyError> {
    let values = args.into_values().map(|(name, value)| {
        let usual = usual.iter().find(|(n, _)| *n == name);
        match value.filter(|v| !matches!(v, PyVal::None)) {
            Some(value) => to_live(vm, &value),
            None => Ok(usual.map_or(LiveValue::None, |(_, usual)| (*usual).into())),
        }
    });
    values.collect()
}

/// What the live calls of an object start with.
fn key_values(key: LiveValue) -> Vec<LiveValue> {
    match key {
        LiveValue::None => Vec::new(),
        LiveValue::List(values) => values,
        value => vec![value],
    }
}

/// `object.name`, which is no method.
pub(crate) fn get_attr(
    vm: &mut PyVm,
    (class_name, key): (&str, LiveValue),
    name: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let Some((get, _)) = class(class_name).and_then(|c| c.attrs) else {
        let why = format!("'{class_name}' has no attribute '{name}'");
        return Err(vm.runtime_err("AttributeError", why));
    };
    let mut args = key_values(key);
    args.push(name.into());
    let value = call(vm, host, get, &args)?;
    data::value(vm, &args, value)
}

/// `object.name = value`
pub(crate) fn set_attr(
    vm: &mut PyVm,
    (class_name, key): (&str, LiveValue),
    name: &str,
    value: &PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<(), PyError> {
    let Some((_, set)) = class(class_name).and_then(|c| c.attrs) else {
        let why = format!("'{class_name}' has no attribute '{name}' to write");
        return Err(vm.runtime_err("AttributeError", why));
    };
    let mut args = key_values(key);
    args.extend([name.into(), to_live(vm, value)?]);
    let at = args.len() - 1;
    match call(vm, host, set, &args) {
        Ok(_) => Ok(()),
        Err(e) => Err(by_name(e, "", at, &[name])),
    }
}

/// `object[at]`
pub(crate) fn get_item(
    vm: &mut PyVm,
    (class_name, key): (&str, LiveValue),
    at: &PyVal,
) -> Result<PyVal, PyError> {
    let Some(item) = class(class_name).and_then(|c| c.item) else {
        let why = format!("'{class_name}' object is not subscriptable");
        return Err(vm.runtime_err("TypeError", why));
    };
    let mut key = key_values(key);
    key.push(to_live(vm, at)?);
    object(vm, item, LiveValue::List(key))
}

/// A method of such an object.
pub(crate) fn run_made(
    vm: &mut PyVm,
    receiver: &PyVal,
    name: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let of = match receiver {
        PyVal::Handle(id) => match vm.heap.get(*id) {
            Some(HeapObj::Native(NativeObjKind::Made { class, key })) => Some((*class, key)),
            _ => None,
        },
        _ => None,
    };
    if let Some((class, LiveValue::Text(plugin))) = of
        && plugins::is_function(class, name)
    {
        let name = format!("{plugin}.{name}");
        return plugins::call_function(vm, &name, &args, &kwargs, host);
    }
    let found = of.and_then(|(class, key)| Some((method_of(class, name)?, key.clone())));
    let Some((method, key)) = found else {
        return Err(vm.runtime_err("AttributeError", format!("no method '{name}'")));
    };
    if method.1 == testing::WAIT_UNTIL {
        let args = signature::bind(vm, name, method.2, args, kwargs)?;
        return testing::wait_until(vm, args, host);
    }
    run(vm, method, key_values(key), args, kwargs, host)
}

/// A live call with a function among its arguments, or the decorator that waits for it.
pub(super) fn with_func(
    vm: &mut PyVm,
    method: &'static Method,
    args: Vec<LiveValue>,
    func_at: usize,
    func: PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    if matches!(func, PyVal::None) {
        let kind = PyDecoratorKind::Live {
            method,
            args,
            func_at,
        };
        let decorator = HeapObj::Native(NativeObjKind::Decorator(Box::new(kind)));
        return Ok(PyVal::Handle(vm.alloc(decorator)?));
    }
    let answer = give(vm, method, args, func_at, func.clone(), host)?;
    // `@thing.on_enter` without brackets: the name belongs to the function.
    match method.2 {
        ["func"] | ["func@", ..] => Ok(func),
        _ => Ok(answer),
    }
}

pub(crate) fn decorate(
    vm: &mut PyVm,
    method: &'static Method,
    args: Vec<LiveValue>,
    func_at: usize,
    func: PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    give(vm, method, args, func_at, func.clone(), host)?;
    Ok(func)
}

/// Keeps `func` under a new number and makes the live call with it. The answer of a call that is
/// done later is the number.
pub(super) fn give(
    vm: &mut PyVm,
    method: &'static Method,
    mut args: Vec<LiveValue>,
    func_at: usize,
    func: PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    if !signature::is_function(vm, &func) {
        let what = format!("{}(): func", method.0);
        return Err(signature::not(vm, &what, "a function", &func));
    }
    let id = vm.next_callback_id();
    vm.callbacks.insert(id, func);
    args[func_at] = LiveValue::from(id);
    let value = call_method(vm, host, method, &args).inspect_err(|_| {
        vm.callbacks.remove(&id);
    })?;
    let value = match value {
        LiveValue::None => LiveValue::from(id),
        value => value,
    };
    (method.3)(vm, value)
}
