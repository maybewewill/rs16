//! The menu a player looks at, whoever shows it.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    player: &[Method("close_menu", "player_close_menu", &[], yes_no)],
    player_attrs: &[Attr {
        name: "open_menu",
        get: "player_open_menu",
        set: "",
        answer: |vm, value| record(vm, "OpenMenu", &["plugin", "title", "page"], value),
    }],
    ..Topic::EMPTY
};
