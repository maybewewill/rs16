//! The class `Scheduler` and its tasks.

use cs_mod_api::Permission;

use super::made::object;
use super::*;
use crate::bindings::may;

pub(super) const TOPIC: Topic = Topic {
    classes: &[
        Class {
            name: "Scheduler",
            new: Some(new),
            methods: &[
                Method(
                    "after",
                    "task_after",
                    &["seconds", "func?", "player?", "name?", "keep?"],
                    task,
                ),
                Method(
                    "every",
                    "task_every",
                    &["seconds", "func?", "times?", "player?", "name?", "keep?"],
                    task,
                ),
                Method("next_frame", "task_soon", &["func?", "player?"], task),
                Method("cancel", "task_cancel", &["task"], yes_no),
                Method("change", "task_change", &["task", "seconds"], yes_no),
                Method("exists", "task_exists", &["task"], yes_no),
                Method("left", "task_left", &["task"], from_live),
            ],
            ..Class::EMPTY
        },
        Class {
            name: "Task",
            methods: &[
                Method("cancel", "task_cancel", &[], yes_no),
                Method("change", "task_change", &["seconds"], yes_no),
                Method("exists", "task_exists", &[], yes_no),
                Method("left", "task_left", &[], from_live),
            ],
            ..Class::EMPTY
        },
    ],
    ..Topic::EMPTY
};

/// `Scheduler()`; without the permission for timers it would be of no use.
fn new(
    vm: &mut PyVm,
    _: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    may(vm, host.as_deref(), Permission::Timers)?;
    Ok(LiveValue::None)
}

fn task(vm: &mut PyVm, id: LiveValue) -> Result<PyVal, PyError> {
    object(vm, "Task", id)
}
