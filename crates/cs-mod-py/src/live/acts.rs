//! What the game does with entities, set off by a plugin, and what an entity sees.

use super::clients::tuple;
use super::*;

const IN_VIEW_CONE: Method = Method("in_view_cone", "ent_in_cone", &["point", "height?"], yes_no);
const CAN_SEE: Method = Method("can_see", "ent_can_see", &["other"], yes_no);

pub(super) const TOPIC: Topic = Topic {
    module: &[Method(
        "radius_damage",
        "radius_damage",
        &[
            "origin",
            "damage",
            "radius",
            "attacker?",
            "inflictor?",
            "bits?",
        ],
        from_live,
    )],
    player: &[IN_VIEW_CONE, CAN_SEE],
    entity: &[
        IN_VIEW_CONE,
        CAN_SEE,
        Method(
            "damage",
            "ent_damage",
            &["amount", "attacker?", "inflictor?", "bits?"],
            yes_no,
        ),
        Method("use", "ent_use", &["by?", "how?", "value?"], from_live),
        Method("touch", "ent_touch", &["other"], from_live),
        Method("think", "ent_think", &[], from_live),
        Method("drop_to_floor", "ent_drop", &[], yes_no),
        Method("walk", "ent_walk", &["yaw", "distance"], yes_no),
        Method("play", "ent_play", &["sequence", "speed?"], from_live),
        Method("find_sequence", "ent_sequence", &["name"], tuple),
        Method(
            "set_controller",
            "ent_controller",
            &["controller", "value"],
            from_live,
        ),
        Method("model_box", "ent_model_box", &["sequence?"], tuple),
    ],
    ..Topic::EMPTY
};
