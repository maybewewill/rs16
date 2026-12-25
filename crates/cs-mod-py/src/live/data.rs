//! The class `PlayerData`: `data[player].points += 10`.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[
        Class {
            name: "PlayerData",
            new: Some(new),
            item: Some("PlayerValues"),
            methods: &[
                Method("saved", "data_saved", &["player"], yes_no),
                Method("get", "data_get", &["player", "field"], from_live),
                Method("set", "data_set", &["player", "field", "value"], from_live),
                Method("add", "data_add", &["player", "field", "amount"], from_live),
            ],
            ..Class::EMPTY
        },
        Class {
            name: "PlayerValues",
            attrs: Some(("data_get", "data_set")),
            ..Class::EMPTY
        },
    ],
    ..Topic::EMPTY
};

/// `PlayerData(points=0, skin="")`, or `PlayerData("bank", points=0)` for all plugins.
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let store = match args.as_slice() {
        [] => LiveValue::None,
        [PyVal::Str(name)] => name.clone().into(),
        _ => {
            let why = "PlayerData() takes a name, and the fields with their defaults: points=0";
            return Err(vm.runtime_err("TypeError", why));
        }
    };
    let mut call_args = vec![store.clone()];
    for (name, default) in kwargs {
        call_args.push(name.into());
        call_args.push(to_live(vm, &default)?);
    }
    call(vm, host, "data_open", &call_args)?;
    Ok(LiveValue::List(vec![store]))
}
