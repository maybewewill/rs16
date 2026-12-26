//! The class `Camera`: a player looks from a place that flies along a curve.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Camera",
        new: Some(new),
        methods: &[
            Method("on_end", "camera_end", &["func"], from_live),
            Method(
                "fly",
                "camera_fly",
                &["player", "points", "seconds", "look_at", "loop"],
                yes_no,
            ),
            Method("stop", "camera_stop", &["player"], yes_no),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Camera()`, or with a name when a plugin has more than one.
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    let params = &[("name", Some("camera"))];
    let args = fields(vm, "Camera", params, args, kwargs)?;
    call(vm, host, "camera_open", &args)?;
    Ok(args[0].clone())
}
