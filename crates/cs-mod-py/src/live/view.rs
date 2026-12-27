//! What a player looks through.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    player: &[Method("camera", "view_camera", &["where"], yes_no)],
    player_attrs: &[Attr {
        name: "view_entity",
        get: "view_other",
        set: "view_set",
        answer: from_live,
    }],
    ..Topic::EMPTY
};
