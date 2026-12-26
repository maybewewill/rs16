//! What the game knows of a weapon or a piece of equipment.

use super::*;

const NAMES: [&str; 15] = [
    "id",
    "name",
    "alias",
    "other_alias",
    "kind",
    "price",
    "clip_price",
    "clip_bought",
    "clip",
    "reserve",
    "ammo",
    "slot",
    "position",
    "weight",
    "flags",
];

pub(super) const TOPIC: Topic = Topic {
    module: &[Method("item", "item_info", &["item"], |vm, item| {
        record(vm, "ItemInfo", &NAMES, item)
    })],
    ..Topic::EMPTY
};
