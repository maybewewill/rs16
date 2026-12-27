//! Messages to the clients.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method(
            "send_message",
            "message_send",
            &["name", "values?", "to?", "reliable?", "heard?", "hooks?"],
            from_live,
        ),
        Method(
            "set_message_value",
            "message_set",
            &["index", "value"],
            from_live,
        ),
    ],
    ..Topic::EMPTY
};
