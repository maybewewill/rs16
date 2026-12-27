//! The class `Prop`: things in the world that tell who touches and who uses them, and that move.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Prop",
        params: &[
            "model",
            "solid?",
            "falls?",
            "size?",
            "animation?",
            "keep?",
            "name?",
        ],
        new: Some(new),
        methods: &[
            Method("on_touch", "prop_touch", &["func"], from_live),
            Method("on_use", "prop_use", &["func"], from_live),
            Method("on_arrive", "prop_arrive", &["func"], from_live),
            Method("add", "prop_add", &["at", "yaw?"], from_live),
            Method("all", "prop_all", &[], from_live),
            Method("clear", "prop_clear", &[], from_live),
            Method(
                "animate",
                "prop_animate",
                &["entity", "animation", "speed?"],
                from_live,
            ),
            Method(
                "move",
                "prop_move",
                &["entity", "points", "seconds", "loop?", "turn?"],
                from_live,
            ),
            Method("stop", "prop_stop", &["entity"], yes_no),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Prop("models/w_c4.mdl", ...)`: without a name it is called as its model.
fn new(
    vm: &mut PyVm,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let mut args = fields(vm, args, &[])?;
    let name = match args.pop() {
        Some(LiveValue::None) | None => args[0].clone(),
        Some(name) => name,
    };
    args.insert(0, name.clone());
    let names = [
        "name",
        "model",
        "solid",
        "falls",
        "size",
        "animation",
        "keep",
    ];
    call(vm, host, "prop_open", &args).map_err(|e| by_name(e, "Prop(): ", 0, &names))?;
    Ok(name)
}
