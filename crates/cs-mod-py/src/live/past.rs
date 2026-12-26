//! The class `Rewind`: the last seconds of the game.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Rewind",
        new: Some(new),
        methods: &[
            Method("back", "past_back", &["seconds", "speed"], from_live),
            Method("left", "past_left", &[], from_live),
            Method("kept", "past_kept", &[], from_live),
            Method("stop", "past_stop", &[], yes_no),
            Method(
                "watch",
                "past_watch",
                &["player", "through", "seconds", "ago", "speed"],
                yes_no,
            ),
            Method("watching", "past_watching", &["player"], from_live),
            Method("unwatch", "past_unwatch", &["player"], yes_no),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Rewind(seconds=30)`: so much of the past is kept from now on.
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    mut kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let mut args = args.into_iter();
    let seconds = args.next().or_else(|| kwargs.remove("seconds"));
    if args.next().is_some() || !kwargs.is_empty() {
        let why = "Rewind() takes only the seconds to keep: Rewind(seconds=30)";
        return Err(vm.runtime_err("TypeError", why));
    }
    let seconds = to_live(vm, &seconds.unwrap_or(PyVal::Int(30)))?;
    call(vm, host, "past_keep", &[seconds])?;
    Ok(LiveValue::None)
}
