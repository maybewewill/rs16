//! The class `Hud`: texts on the screen that do not overwrite those of other plugins.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Hud",
        new: Some(new),
        methods: &[
            Method("show", "hud_show", &["player", "text", "seconds"], yes_no),
            Method("clear", "hud_clear", &["player"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

const PARAMS: &[(&str, Option<&str>)] = &[
    ("name", None),
    ("x", None),
    ("y", None),
    ("color", None),
    ("priority", None),
    ("effect", None),
    ("fade_in", None),
    ("fade_out", None),
];

/// `Hud("name", x=, y=, ...)`: all of it goes with each call.
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    _: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    fields(vm, "Hud", PARAMS, args, kwargs).map(LiveValue::List)
}
