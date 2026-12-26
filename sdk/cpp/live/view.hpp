// What a player looks through.

#pragma once

namespace cs16 {

/// The entity the player looks through; its own, if there is no other: `entity()`.
inline live::Answer view_entity(Player player) {
    return {"view_get", live::Args().entity(player.edict_index())};
}

/// The player looks through this entity, which needs a model, until it is gone.
inline live::Answer attach_view(Player player, Entity to) {
    return {"view_set", live::Args().entity(player.edict_index()).entity(to.handle)};
}

/// The player sees itself from outside: "behind", "left" (over the shoulder) or "above".
inline live::Answer set_camera(Player player, StrView where) {
    return {"view_camera", live::Args().entity(player.edict_index()).text(where)};
}

/// Where the player looks: pitch (down is more), yaw and roll: `vec3()`.
inline live::Answer view_angles(Player player) {
    return {"player_view_angles", live::Args().entity(player.edict_index())};
}

/// The way the player looks, of length one: `vec3()`.
inline live::Answer look_dir(Player player) {
    return {"player_look_dir", live::Args().entity(player.edict_index())};
}

/// Through its own eyes again.
inline live::Answer reset_view(Player player) {
    return {"view_set", live::Args().entity(player.edict_index()).none()};
}

} // namespace cs16
