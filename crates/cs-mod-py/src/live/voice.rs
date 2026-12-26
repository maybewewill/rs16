//! Who hears whose voice.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    player: &[Method(
        "let_hear",
        "voice_let_hear",
        &["other", "yes"],
        from_live,
    )],
    player_attrs: &[Attr {
        name: "voice",
        get: "voice_get",
        set: "voice_set",
        answer: from_live,
    }],
    ..Topic::EMPTY
};
