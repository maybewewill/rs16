//! Orders for bots.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    player: &[
        Method("bot_go", "bot_go", &["pos"], yes_no),
        Method("bot_hold", "bot_hold", &["pos?"], yes_no),
        Method("bot_attack", "bot_attack", &["target"], yes_no),
        Method("bot_follow", "bot_follow", &["leader"], yes_no),
        Method("bot_free", "bot_free", &[], yes_no),
        Method("bot_buy", "bot_buy", &["item"], yes_no),
    ],
    player_attrs: &[Attr {
        name: "bot_task",
        get: "bot_task",
        set: "",
        answer: from_live,
    }],
    ..Topic::EMPTY
};
