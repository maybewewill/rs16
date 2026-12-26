// Hostages, the weapons that lie in a map and the boxes that players drop. Reading needs no
// permission, changing `entities`. Times are server times.

#pragma once

namespace cs16 {

struct HostageInfo {
    /// The number in the map, from 1.
    int32_t number = 0;
    /// Whom it follows, no entity for nobody.
    Entity leader;
    float last_use = 0;
    /// Before this time a player cannot use it.
    float next_use = 0;
};

/// False if `entity` is no hostage.
inline bool hostage(Entity entity, HostageInfo &info) {
    live::Answer answer("hostage", live::Args().entity(entity.handle));
    if (!answer.ok || answer.list() != 4) return false;
    info.number = static_cast<int32_t>(answer.integer());
    info.leader = {answer.entity()};
    info.last_use = answer.number();
    info.next_use = answer.number();
    return true;
}

/// The hostage follows somebody, or nobody with an empty `Entity`.
inline live::Answer set_hostage_leader(Entity entity, Entity leader) {
    live::Args args;
    args.entity(entity.handle);
    if (leader)
        args.entity(leader.handle);
    else
        args.none();
    return {"hostage_set_leader", args};
}
inline live::Answer set_hostage_last_use(Entity entity, float time) {
    return {"hostage_set_last_use", live::Args().entity(entity.handle).number(time)};
}
inline live::Answer set_hostage_next_use(Entity entity, float time) {
    return {"hostage_set_next_use", live::Args().entity(entity.handle).number(time)};
}

/// What an `armoury_entity` gives: `list()` is 2, the number of the item and how many there are.
inline live::Answer armoury(Entity entity) {
    return {"armoury", live::Args().entity(entity.handle)};
}
/// A `count` below 0 leaves the number as it is.
inline live::Answer set_armoury(Entity entity, int32_t item, int32_t count = -1) {
    live::Args args;
    args.entity(entity.handle).integer(item);
    if (count < 0)
        args.none();
    else
        args.integer(count);
    return {"armoury_set", args};
}

/// The first weapon in a `weaponbox`: `list()` is 2, its number and the rounds in its clip, or 0
/// when only ammo is in the box.
inline live::Answer box_weapon(Entity entity) {
    return {"box_weapon", live::Args().entity(entity.handle)};
}

/// Whether players get a knife when they spawn, as `integer()`.
inline live::Answer knives_given() { return {"knives_get", live::Args()}; }
/// It holds until the map changes.
inline live::Answer give_knives(bool yes) {
    return {"knives_set", live::Args().integer(yes)};
}

} // namespace cs16
