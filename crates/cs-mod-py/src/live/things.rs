//! Hostages, the weapons that lie in a map and the boxes that players drop.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method("knives_given", "knives_get", &[], yes_no),
        Method("give_knives", "knives_set", &["yes"], from_live),
    ],
    entity: &[
        Method("hostage", "hostage", &[], |vm, all| {
            let names = ["number", "leader", "last_use", "next_use"];
            record(vm, "HostageInfo", &names, all)
        }),
        Method(
            "set_hostage_leader",
            "hostage_set_leader",
            &["leader"],
            from_live,
        ),
        Method(
            "set_hostage_last_use",
            "hostage_set_last_use",
            &["time"],
            from_live,
        ),
        Method(
            "set_hostage_next_use",
            "hostage_set_next_use",
            &["time"],
            from_live,
        ),
        Method("armoury", "armoury", &[], |vm, all| {
            record(vm, "ArmouryInfo", &["item", "count"], all)
        }),
        Method("set_armoury", "armoury_set", &["item", "count?"], from_live),
        Method("box_weapon", "box_weapon", &[], |vm, all| {
            record(vm, "BoxWeapon", &["id", "clip"], all)
        }),
    ],
    ..Topic::EMPTY
};
