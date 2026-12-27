//! Which parts of whom the shots of a player may hit.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[Method(
        "let_hit",
        "hits_let",
        &["parts?", "attacker?", "target?"],
        from_live,
    )],
    player: &[Method("can_hit", "hits_allowed", &["target"], from_live)],
    ..Topic::EMPTY
};
