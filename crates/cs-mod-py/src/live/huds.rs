//! The class `Hud`: texts on the screen that do not overwrite those of other plugins.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Hud",
        params: &[
            "name",
            "x?",
            "y?",
            "color?",
            "priority?",
            "effect?",
            "fade_in?",
            "fade_out?",
        ],
        new: Some(new),
        methods: &[
            Method("show", "hud_show", &["player", "text", "seconds?"], yes_no),
            Method("clear", "hud_clear", &["player?"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Hud("name", x=, y=, ...)`: all of it goes with each call.
fn new(
    vm: &mut PyVm,
    args: Args<'_>,
    _: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    fields(vm, args, &[]).map(LiveValue::List)
}
