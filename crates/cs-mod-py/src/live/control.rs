//! Buttons that a plugin takes, and what a player does not see.

use super::clients::tuple;
use super::{Method, Topic, from_live, yes_no};

pub(super) const TOPIC: Topic = Topic {
    player: &[
        Method("take_buttons", "take_buttons", &["buttons"], from_live),
        Method("taken_buttons", "taken_buttons", &[], tuple),
        Method("sees", "sees", &["entity"], yes_no),
        Method("set_sees", "set_sees", &["entity", "sees?"], yes_no),
        Method(
            "observe",
            "observe",
            &["origin", "angles?", "keys?"],
            yes_no,
        ),
    ],
    ..Topic::EMPTY
};
