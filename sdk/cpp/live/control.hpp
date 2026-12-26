// Buttons that a module takes from a player and gets itself, and what a player does not see.

#pragma once

namespace cs16 {

/// Takes these buttons (bits as in IN_ATTACK) from the player before the game sees them; 0 gives them
/// back. The player's own client does not know, so take attack, use and reload; one whose jump, duck or
/// walking keys are taken is pulled back all the time.
inline bool take_buttons(Player player, uint16_t buttons) {
    return live::Answer("take_buttons", live::about(player).integer(buttons)).ok;
}

struct TakenButtons {
    uint16_t held;
    /// Since the last question.
    uint16_t pressed;
};

inline TakenButtons taken_buttons(Player player) {
    live::Answer both("taken_buttons", live::about(player));
    both.list();
    TakenButtons taken;
    taken.held = static_cast<uint16_t>(both.integer());
    taken.pressed = static_cast<uint16_t>(both.integer());
    return taken;
}

/// Whether the player is told of the entity, which is given by its handle.
inline bool sees(Player player, int64_t entity) {
    return live::Answer("sees", live::about(player).entity(entity)).integer() != 0;
}

/// Hides an entity from this player alone, with its sounds and shots, or shows it again.
inline bool set_sees(Player player, int64_t entity, bool sees) {
    return live::Answer("set_sees", live::about(player).entity(entity).integer(sees)).integer() != 0;
}

/// The player, alive or dead, leaves the body and flies about freely from there until the next spawn.
/// With `keys` jump and attack change the view as they do for the dead.
inline bool observe(Player player, Vec3 origin, Vec3 angles, bool keys = false) {
    live::Args args = live::about(player).vec3(origin).vec3(angles).integer(keys);
    return live::Answer("observe", args).integer() != 0;
}

} // namespace cs16
