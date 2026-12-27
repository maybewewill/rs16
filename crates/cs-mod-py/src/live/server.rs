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
        Method("is_dedicated_server", "server_dedicated", &[], yes_no),
        Method("game_name", "game_name", &[], from_live),
        Method("set_game_name", "game_name_set", &["name?"], from_live),
        Method("on_pause", "on_pause", &["func"], from_live),
        Method("on_unpause", "on_unpause", &["func"], from_live),
    ],
    ..Topic::EMPTY
};
