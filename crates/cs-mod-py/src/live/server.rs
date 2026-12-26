//! What the server says about itself, and its maps.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method("server_info", "server_info", &["key"], from_live),
        Method(
            "set_server_info",
            "server_info_set",
            &["key", "value"],
            from_live,
        ),
        Method("local_info", "local_info", &["key"], from_live),
        Method(
            "set_local_info",
            "local_info_set",
            &["key", "value"],
            from_live,
        ),
        Method("is_map_valid", "map_valid", &["name"], yes_no),
    ],
    ..Topic::EMPTY
};
