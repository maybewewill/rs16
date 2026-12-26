//! The class `Prop`: things in the world that tell who touches and who uses them, and that move.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Prop",
        new: Some(new),
        methods: &[
            Method("on_touch", "prop_touch", &["func"], from_live),
            Method("on_use", "prop_use", &["func"], from_live),
            Method("on_arrive", "prop_arrive", &["func"], from_live),
            Method("add", "prop_add", &["at", "yaw"], from_live),
            Method("all", "prop_all", &[], from_live),
            Method("clear", "prop_clear", &[], from_live),
            Method(
                "animate",
                "prop_animate",
                &["entity", "animation", "speed"],
                from_live,
            ),
            Method(
                "move",
                "prop_move",
                &["entity", "points", "seconds", "loop", "turn"],
                from_live,
            ),
            Method("stop", "prop_stop", &["entity"], yes_no),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

const PARAMS: &[(&str, Option<&str>)] = &[
    ("model", None),
    ("solid", None),
    ("falls", None),
    ("size", None),
    ("animation", None),
    ("keep", None),
    ("name", None),
];

/// `Prop("models/w_c4.mdl", ...)`: without a name it is called as its model.
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let mut args = fields(vm, "Prop", PARAMS, args, kwargs)?;
    let name = match args.pop() {
        Some(LiveValue::None) | None => args[0].clone(),
        Some(name) => name,
    };
    args.insert(0, name.clone());
    call(vm, host, "prop_open", &args)?;
    Ok(name)
}
