//! The Python side of live calls, one file per topic. A method that only passes its arguments on
//! is one line in the [`Topic`] of its file.

use std::collections::BTreeMap;

use cs_mod_host::live::{LiveError, LiveValue, at_load};
use cs_mod_host::natives::EngineOp;

use crate::bindings::py_vec3;
use crate::error::PyError;
use crate::value::{HeapObj, NativeObjKind, PyVal};
use crate::vm::{HostBridge, PyVm};

mod acts;
mod bots;
mod camera;
mod clients;
mod clock;
mod commands;
mod control;
pub(crate) mod custom;
pub(crate) mod cvars;
mod data;
mod entities;
mod fields;
mod files;
mod hits;
mod huds;
mod items;
mod looking;
mod made;
pub(crate) mod map;
mod messages;
mod modes;
mod numbers;
mod open_menu;
mod past;
mod places;
mod player_class;
mod plugins;
mod props;
pub(crate) mod round;
mod server;
mod shop;
mod skins;
mod stats;
mod tasks;
mod testing;
mod things;
mod vaults;
mod view;
mod voice;
pub(crate) mod weapons;
mod zones;

pub(crate) use fields::fields;
pub(crate) use made::{
    classes, decorate, get_attr, get_item, has_method, make, run_made, set_attr,
};
pub(crate) use plugins::call_fn;

const TOPICS: &[&Topic] = &[
    &acts::TOPIC,
    &bots::TOPIC,
    &camera::TOPIC,
    &clients::TOPIC,
    &clock::TOPIC,
    &commands::TOPIC,
    &custom::TOPIC,
    &control::TOPIC,
    &cvars::TOPIC,
    &data::TOPIC,
    &entities::TOPIC,
    &fields::TOPIC,
    &files::TOPIC,
    &map::TOPIC,
    &hits::TOPIC,
    &huds::TOPIC,
    &items::TOPIC,
    &looking::TOPIC,
    &messages::TOPIC,
    &modes::TOPIC,
    &numbers::TOPIC,
    &open_menu::TOPIC,
    &past::TOPIC,
    &player_class::TOPIC,
    &props::TOPIC,
    &places::TOPIC,
    &plugins::TOPIC,
    &round::TOPIC,
    &shop::TOPIC,
    &skins::TOPIC,
    &stats::TOPIC,
    &server::TOPIC,
    &tasks::TOPIC,
    &testing::TOPIC,
    &things::TOPIC,
    &vaults::TOPIC,
    &view::TOPIC,
    &voice::TOPIC,
    &weapons::TOPIC,
    &zones::TOPIC,
];

/// What a topic adds to `mod`, to players and to entities.
pub(crate) struct Topic {
    pub module: &'static [Method],
    /// The player is the first argument of the live call.
    pub player: &'static [Method],
    /// The entity is the first argument of the live call.
    pub entity: &'static [Method],
    pub player_attrs: &'static [Attr],
    /// Methods of `mod` that do more than pass their arguments on.
    pub custom: &'static [(&'static str, Custom)],
    pub classes: &'static [Class],
}

/// A class of objects that keep something together on the server.
pub(crate) struct Class {
    pub name: &'static str,
    /// Makes the key of a new object, with which its live calls start: one value, a list of
    /// them, or nothing if they do not need one. `None` when only other objects give such objects.
    pub new: Option<New>,
    pub methods: &'static [Method],
    /// The live calls that read and write an attribute that is no method.
    pub attrs: Option<(&'static str, &'static str)>,
    /// The class of `object[x]`: its key is that of the object and `x`.
    pub item: Option<&'static str>,
}

impl Class {
    pub const EMPTY: Self = Self {
        name: "",
        new: None,
        methods: &[],
        attrs: None,
        item: None,
    };
}

pub(crate) type New = fn(
    &mut PyVm,
    Vec<PyVal>,
    BTreeMap<String, PyVal>,
    Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError>;

impl Topic {
    pub const EMPTY: Self = Self {
        module: &[],
        player: &[],
        entity: &[],
        player_attrs: &[],
        custom: &[],
        classes: &[],
    };
}

pub(crate) type Custom = fn(
    &mut PyVm,
    Vec<PyVal>,
    BTreeMap<String, PyVal>,
    Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError>;

pub(crate) fn custom(name: &str) -> Option<Custom> {
    let all = TOPICS.iter().flat_map(|topic| topic.custom);
    all.into_iter().find(|c| c.0 == name).map(|c| c.1)
}

/// The arguments of a method in the order of its parameters, `None` for those not given.
pub(crate) fn take<const N: usize>(
    vm: &PyVm,
    name: &str,
    params: [&str; N],
    args: Vec<PyVal>,
    mut kwargs: BTreeMap<String, PyVal>,
) -> Result<[PyVal; N], PyError> {
    if args.len() > N {
        let why = format!("{name}() takes at most {N} arguments");
        return Err(vm.runtime_err("TypeError", why));
    }
    let mut args = args.into_iter();
    let out = params.map(|param| {
        let value = args.next().or_else(|| kwargs.remove(param));
        value.unwrap_or(PyVal::None)
    });
    match kwargs.keys().next() {
        Some(wrong) => {
            let why = format!("{name}() got an unexpected keyword argument '{wrong}'");
            Err(vm.runtime_err("TypeError", why))
        }
        None => Ok(out),
    }
}

/// A method: its name, the live call behind it, the names of its parameters in the order of the
/// live call, and what becomes of the answer. A parameter `func` takes a function that the server
/// calls back; without it the method is a decorator.
#[derive(Debug)]
pub struct Method(
    pub &'static str,
    pub &'static str,
    pub &'static [&'static str],
    pub Answer,
);

pub type Answer = fn(&mut PyVm, LiveValue) -> Result<PyVal, PyError>;

/// An attribute: the live call that reads it, and the one that writes it or an empty name.
pub(crate) struct Attr {
    pub name: &'static str,
    pub get: &'static str,
    pub set: &'static str,
    /// What becomes of the answer of `get`.
    pub answer: Answer,
}

#[derive(Clone, Copy)]
pub(crate) enum On {
    Mod,
    Player,
    Entity,
}

pub(crate) fn method(on: On, name: &str) -> Option<&'static Method> {
    let of = |topic: &'static Topic| match on {
        On::Mod => topic.module,
        On::Player => topic.player,
        On::Entity => topic.entity,
    };
    TOPICS.iter().copied().flat_map(of).find(|m| m.0 == name)
}

/// Whether objects of `kind` have a method `name` in one of the topics.
pub(crate) fn is_method(kind: &str, name: &str) -> bool {
    let on = match kind {
        "mod" => On::Mod,
        "player" => On::Player,
        "entity" => On::Entity,
        _ => return false,
    };
    method(on, name).is_some() || (kind == "mod" && custom(name).is_some())
}

pub(crate) fn player_attr(name: &str) -> Option<&'static Attr> {
    let mut attrs = TOPICS.iter().flat_map(|topic| topic.player_attrs);
    attrs.find(|a| a.name == name)
}

/// Calls `method` with the arguments of the script, after `first`.
pub(crate) fn run(
    vm: &mut PyVm,
    method: &'static Method,
    first: impl IntoIterator<Item = LiveValue>,
    args: Vec<PyVal>,
    mut kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let Method(name, live, params, answer) = method;
    if args.len() > params.len() {
        let why = format!("{name}() takes at most {} arguments", params.len());
        return Err(vm.runtime_err("TypeError", why));
    }
    let mut call_args: Vec<LiveValue> = first.into_iter().collect();
    let mut args = args.into_iter();
    let mut func = None;
    for param in *params {
        let value = args.next().or_else(|| kwargs.remove(*param));
        let value = value.unwrap_or(PyVal::None);
        if *param == "func" {
            func = Some((call_args.len(), value));
            call_args.push(LiveValue::None);
        } else {
            call_args.push(to_live(vm, &value)?);
        }
    }
    if let Some(wrong) = kwargs.keys().next() {
        let why = format!("{name}() got an unexpected keyword argument '{wrong}'");
        return Err(vm.runtime_err("TypeError", why));
    }
    match func {
        Some((func_at, func)) => made::with_func(vm, method, call_args, func_at, func, host),
        None => {
            let value = call(vm, host, live, &call_args)?;
            answer(vm, value)
        }
    }
}

/// An object with the values of a list under these names, to read only.
pub(crate) fn record(
    vm: &mut PyVm,
    class: &str,
    names: &[&str],
    value: LiveValue,
) -> Result<PyVal, PyError> {
    let LiveValue::List(all) = value else {
        return Ok(PyVal::None);
    };
    let mut attrs = BTreeMap::new();
    for (name, value) in names.iter().zip(all) {
        let value = match value {
            LiveValue::Int(x) if name.ends_with("solid") => PyVal::Bool(x != 0),
            value => from_live(vm, value)?,
        };
        attrs.insert(name.to_string(), value);
    }
    let name = class.to_string();
    let id = vm.alloc(HeapObj::Native(NativeObjKind::Module { name, attrs }))?;
    Ok(PyVal::Handle(id))
}

/// The answer of a call that gives a player or nothing.
pub(crate) fn player_or_none(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::Entity(number @ 1..=32) = value else {
        return Ok(PyVal::None);
    };
    let player = NativeObjKind::Player((number - 1) as u8);
    Ok(PyVal::Handle(vm.alloc(HeapObj::Native(player))?))
}

/// The answer for a method that says whether it did it.
pub(crate) fn yes_no(_: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    Ok(PyVal::Bool(!matches!(
        value,
        LiveValue::Int(0) | LiveValue::None
    )))
}

fn live_error(vm: &PyVm, error: LiveError) -> PyError {
    let kind = match error {
        LiveError::Permission(_) => "PermissionError",
        LiveError::Value(_) => "ValueError",
        LiveError::Now(_) => "RuntimeError",
    };
    vm.runtime_err(kind, error.to_string())
}

/// What a live call costs beside the work of the script, so that a loop of them ends as any other.
const LIVE_CALL_FUEL: u64 = 200;

pub(crate) fn call(
    vm: &mut PyVm,
    host: Option<&mut HostBridge<'_>>,
    name: &str,
    args: &[LiveValue],
) -> Result<LiveValue, PyError> {
    vm.consume_fuel(LIVE_CALL_FUEL)?;
    let result = match host {
        Some(h) if h.lent.is_some() && name.starts_with("test_") => {
            return crate::runtime::testing::act(vm, h, name, args);
        }
        Some(h) => {
            let (result, fuel) = h.live_at_a_price(name, args);
            vm.consume_fuel(fuel)?;
            result
        }
        None if at_load(name).is_some() => {
            let (name, args) = (name.to_string(), args.to_vec());
            vm.init_ops.push(EngineOp::Live { name, args });
            Ok(LiveValue::None)
        }
        None => Err(LiveError::nowhere(name)),
    };
    result.map_err(|e| live_error(vm, e))
}

/// The most lists in lists and values that one argument has.
const DEEPEST: usize = 16;
const MOST_VALUES: usize = 65_536;

/// Three numbers are a vector, everything else in a row is a list.
pub(crate) fn to_live(vm: &PyVm, val: &PyVal) -> Result<LiveValue, PyError> {
    let mut left = MOST_VALUES;
    value_to_live(vm, val, 0, &mut left)
}

/// `deep` and `left` stop a list that contains itself, once or many times.
fn value_to_live(
    vm: &PyVm,
    val: &PyVal,
    deep: usize,
    left: &mut usize,
) -> Result<LiveValue, PyError> {
    if deep > DEEPEST || *left == 0 {
        let why = "a list given to the server is nested too deeply or has too many values";
        return Err(vm.runtime_err("ValueError", why));
    }
    *left -= 1;
    Ok(match val {
        PyVal::None => LiveValue::None,
        PyVal::Bool(x) => LiveValue::Int((*x).into()),
        PyVal::Int(x) => LiveValue::Int(*x),
        PyVal::Float(x) => LiveValue::Float(*x as f32),
        PyVal::Str(text) => LiveValue::Text(text.clone()),
        PyVal::Handle(id) => match vm.heap.get(*id) {
            Some(HeapObj::Native(NativeObjKind::Entity(e))) => LiveValue::Entity(*e),
            Some(HeapObj::Native(NativeObjKind::Player(s))) => LiveValue::Entity(i64::from(*s) + 1),
            Some(HeapObj::Native(NativeObjKind::Made { key, .. })) => key.clone(),
            _ => row_to_live(vm, &vm.to_vec(val)?, deep, left)?,
        },
        PyVal::Tuple(items) => row_to_live(vm, items, deep, left)?,
    })
}

fn row_to_live(
    vm: &PyVm,
    items: &[PyVal],
    deep: usize,
    left: &mut usize,
) -> Result<LiveValue, PyError> {
    if let [x, y, z] = items
        && let (Some(x), Some(y), Some(z)) = (x.as_float(), y.as_float(), z.as_float())
    {
        return Ok(LiveValue::Vec3([x as f32, y as f32, z as f32]));
    }
    let values = items.iter().map(|x| value_to_live(vm, x, deep + 1, left));
    Ok(LiveValue::List(values.collect::<Result<_, _>>()?))
}

pub(crate) fn from_live(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    Ok(match value {
        LiveValue::None => PyVal::None,
        LiveValue::Int(x) => PyVal::Int(x),
        LiveValue::Float(x) => PyVal::Float(x.into()),
        LiveValue::Text(text) => PyVal::Str(text),
        LiveValue::Bytes(bytes) => {
            let numbers = bytes.into_iter().map(|b| PyVal::Int(b.into())).collect();
            PyVal::Handle(vm.alloc(HeapObj::List(numbers))?)
        }
        LiveValue::Vec3(v) => py_vec3(v),
        // An index alone is a player: what the server names as an entity has its number with it.
        LiveValue::Entity(e @ 1..=32) => {
            PyVal::Handle(vm.alloc(HeapObj::Native(NativeObjKind::Player((e - 1) as u8)))?)
        }
        LiveValue::Entity(e) => PyVal::Handle(vm.alloc(HeapObj::Native(NativeObjKind::Entity(e)))?),
        LiveValue::List(all) => {
            let mut items = Vec::with_capacity(all.len());
            for value in all {
                items.push(from_live(vm, value)?);
            }
            PyVal::Handle(vm.alloc(HeapObj::List(items))?)
        }
    })
}
