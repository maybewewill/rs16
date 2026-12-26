//! The object `t` that a function `test_*` gets from the test runner. The runner itself answers its
//! calls, see `runtime::testing`; no plugin can make one.

use super::*;
use crate::runtime::testing::{CLASS, look_until};

/// The one method that is no live call: it calls a function of the test.
pub(super) const WAIT_UNTIL: &str = "test_until";

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: CLASS,
        methods: &[
            Method(
                "player",
                "test_player",
                &["name", "team", "admin"],
                from_live,
            ),
            Method("bot", "test_bot", &["team"], from_live),
            Method("wait", "test_wait", &["seconds"], from_live),
            Method("wait_until", WAIT_UNTIL, &["func", "seconds"], from_live),
            Method("say", "test_say", &["player", "text"], from_live),
            Method("command", "test_command", &["player", "line"], from_live),
            Method("choose", "test_choose", &["player", "number"], from_live),
            Method(
                "press",
                "test_press",
                &["player", "keys", "seconds"],
                from_live,
            ),
            Method("look_at", "test_look_at", &["player", "target"], from_live),
            Method(
                "expect",
                "test_expect",
                &["player", "text", "seconds"],
                from_live,
            ),
            Method("saw", "test_saw", &["player", "text"], yes_no),
            Method("texts", "test_texts", &["player"], from_live),
            Method("clear", "test_clear", &["player"], from_live),
            Method("console", "test_console", &["line"], from_live),
            Method("new_round", "test_new_round", &[], from_live),
            Method("change_map", "test_change_map", &["name"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `t.wait_until(func, seconds=5)`
pub(super) fn wait_until(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    mut kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let mut args = args.into_iter();
    let func = args.next().or_else(|| kwargs.remove("func"));
    let seconds = args.next().or_else(|| kwargs.remove("seconds"));
    let seconds = seconds.map_or(Some(5.0), |s| s.as_float());
    match (func, seconds, host) {
        (Some(func), Some(seconds), Some(host)) => look_until(vm, host, &func, seconds),
        _ => Err(vm.runtime_err("TypeError", "wait_until() takes a function and seconds")),
    }
}
