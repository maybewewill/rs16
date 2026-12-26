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
    let made = class(name).and_then(|c| Some((c.name, c.new?)));
    let Some((class, new)) = made else {
        return Err(vm.runtime_err("TypeError", format!("'{name}' cannot be made")));
    };
    let key = new(vm, args, kwargs, host)?;
    object(vm, class, key)
}

pub(super) fn object(vm: &mut PyVm, class: &'static str, key: LiveValue) -> Result<PyVal, PyError> {
    let made = HeapObj::Native(NativeObjKind::Made { class, key });
    Ok(PyVal::Handle(vm.alloc(made)?))
}

/// A class whose objects have nothing of their own.
pub(super) fn plain(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    _: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    match args.is_empty() && kwargs.is_empty() {
        true => Ok(LiveValue::None),
        false => Err(vm.runtime_err("TypeError", "this class takes no arguments")),
    }
}

/// The arguments of `Name(...)` in the order of `params`, which have their defaults with them.
pub(super) fn fields(
    vm: &mut PyVm,
    class: &str,
    params: &[(&str, Option<&str>)],
    args: Vec<PyVal>,
    mut kwargs: BTreeMap<String, PyVal>,
) -> Result<Vec<LiveValue>, PyError> {
    if args.len() > params.len() {
        let why = format!("{class}() takes at most {} arguments", params.len());
        return Err(vm.runtime_err("TypeError", why));
    }
    let mut args = args.into_iter();
    let mut values = Vec::new();
    for (name, default) in params {
        values.push(match args.next().or_else(|| kwargs.remove(*name)) {
            Some(value) => to_live(vm, &value)?,
            None => default.map_or(LiveValue::None, LiveValue::from),
        });
    }
    match kwargs.keys().next() {
        None => Ok(values),
        Some(wrong) => {
            let why = format!("{class}() got an unexpected keyword argument '{wrong}'");
            Err(vm.runtime_err("TypeError", why))
        }
    }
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
    from_live(vm, value)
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
    call(vm, host, set, &args).map(|_| ())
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
        return testing::wait_until(vm, args, kwargs, host);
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
        let decorator = HeapObj::Native(NativeObjKind::Decorator(kind));
        return Ok(PyVal::Handle(vm.alloc(decorator)?));
    }
    let answer = give(vm, method, args, func_at, func.clone(), host)?;
    // `@thing.on_enter` without brackets: the name belongs to the function.
    match method.2 {
        ["func"] => Ok(func),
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
    let object = match &func {
        PyVal::Handle(id) => vm.heap.get(*id),
        _ => None,
    };
    if !matches!(
        object,
        Some(
            HeapObj::Function(_)
                | HeapObj::BoundMethod { .. }
                // `tasks.after(3, player.slay)`
                | HeapObj::BoundNativeMethod { .. }
        )
    ) {
        let why = format!(
            "{}() needs a function, not {}",
            method.0,
            vm.type_name(&func)
        );
        return Err(vm.runtime_err("TypeError", why));
    }
    let id = vm.next_callback_id();
    vm.callbacks.insert(id, func);
    args[func_at] = LiveValue::from(id);
    let value = call(vm, host, method.1, &args).inspect_err(|_| {
        vm.callbacks.remove(&id);
    })?;
    let value = match value {
        LiveValue::None => LiveValue::from(id),
        value => value,
    };
    (method.3)(vm, value)
}
