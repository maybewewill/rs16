//! The class `Rewind`: the last seconds of the game.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Rewind",
        params: &["seconds?"],
        new: Some(new),
        methods: &[
            Method("back", "past_back", &["seconds", "speed?"], from_live),
            Method("left", "past_left", &[], from_live),
            Method("kept", "past_kept", &[], from_live),
            Method("stop", "past_stop", &[], yes_no),
            Method(
                "watch",
                "past_watch",
                &["player", "through", "seconds", "ago?", "speed?"],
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
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let seconds = LiveValue::Float(args.float_or(vm, "seconds", 30.0)? as f32);
    call(vm, host, "past_keep", &[seconds])?;
    Ok(LiveValue::None)
}
