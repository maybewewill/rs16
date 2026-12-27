//! The class `PlayerData`: `data[player].points += 10`.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[
        Class {
            name: "PlayerData",
            params: &["name?", "/", "**fields"],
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

fn store_name(store: &LiveValue) -> String {
    match store {
        LiveValue::Text(name) => name.clone(),
        _ => String::new(),
    }
}

/// A field that was declared with True or False is stored as 1 or 0, and is True or False again for
/// the plugin. `args` are those of the call: store, player, field.
pub(super) fn value(vm: &mut PyVm, args: &[LiveValue], value: LiveValue) -> Result<PyVal, PyError> {
    if let ([store, _, LiveValue::Text(field), ..], LiveValue::Int(x @ (0 | 1))) = (args, &value) {
        let field = (store_name(store), field.clone());
        if vm.yes_no_fields.contains(&field) {
            return Ok(PyVal::Bool(*x == 1));
        }
    }
    from_live(vm, value)
}

/// `PlayerData(points=0, skin="")`, or `PlayerData("bank", points=0)` for all plugins.
fn new(
    vm: &mut PyVm,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let store = match args.given("name") {
        None => LiveValue::None,
        Some(PyVal::Str(name)) => name.clone().into(),
        Some(_) => {
            let why = "PlayerData() takes a name, and the fields with their defaults: points=0";
            return Err(vm.runtime_err("TypeError", why));
        }
    };
    let mut call_args = vec![store.clone()];
    let mut yes_no = Vec::new();
    for (name, default) in args.named {
        if matches!(default, PyVal::Bool(_)) {
            yes_no.push((store_name(&store), name.clone()));
        }
        call_args.push(name.into());
        call_args.push(to_live(vm, &default)?);
    }
    call(vm, host, "data_open", &call_args).map_err(|e| {
        let names = call_args.iter().map(|arg| match arg {
            LiveValue::Text(name) => name.as_str(),
            _ => "name",
        });
        // The default of a field has the name before it.
        let mut names: Vec<&str> = names.collect();
        for at in (2..names.len()).step_by(2) {
            names[at] = names[at - 1];
        }
        by_name(e, "PlayerData(): ", 0, &names)
    })?;
    vm.yes_no_fields.extend(yes_no);
    Ok(LiveValue::List(vec![store]))
}
