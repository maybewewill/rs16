//! Commands: of a player's client, in a player's name, the plugins' own and whom an admin means.

use super::{Method, Topic, from_live, player_or_none, yes_no};

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method(
            "client_cmd",
            "player_client_cmd",
            &["player", "text"],
            from_live,
        ),
        Method("commands", "commands", &[], from_live),
        Method(
            "find_target",
            "find_target",
            &["admin", "word", "flags?"],
            player_or_none,
        ),
        Method(
            "show_activity",
            "show_activity",
            &["admin", "text"],
            from_live,
        ),
    ],
    player: &[
        Method("client_cmd", "player_client_cmd", &["text"], from_live),
        Method(
            "run_command",
            "player_run_command",
            &["name", "arg1?", "arg2?"],
            from_live,
        ),
        Method("has_access", "command_access", &["flags"], yes_no),
    ],
    ..Topic::EMPTY
};
