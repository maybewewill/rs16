//! The date and the time of the server.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method("now", "clock_now", &["at?"], moment),
        Method("format_time", "clock_format", &["format", "at?"], from_live),
        Method("parse_time", "clock_parse", &["text", "format"], from_live),
    ],
    ..Topic::EMPTY
};

fn moment(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let names = [
        "unix", "year", "month", "day", "hour", "minute", "second", "weekday", "yearday",
    ];
    record(vm, "Moment", &names, value)
}
