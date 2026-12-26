// What the game does with entities, set off by a plugin: hurt, use, touch, think, walk, play a
// sequence. And what an entity sees. `Entity::of(player)` does for players.

#pragma once

namespace cs16 {

/// The kind of damage of a grenade.
constexpr int32_t kDmgBlast = 1 << 6;

/// Hurts a hostage, a breakable, a player: `integer()` is 1 if it was hurt. `inflictor` is the thing
/// that hits; without it the attacker.
inline live::Answer damage(Entity who, float amount, Entity attacker = {}, Entity inflictor = {},
                           int32_t bits = 0) {
    live::Args args = who.args();
    args.number(amount);
    attacker ? args.entity(attacker.handle) : args.none();
    inflictor ? args.entity(inflictor.handle) : args.none();
    return {"ent_damage", args.integer(bits)};
}

/// Hurts all within `radius` as a grenade does: less far away, through walls, not in or out of
/// water.
inline live::Answer radius_damage(Vec3 origin, float amount, float radius, Entity attacker = {},
                                  Entity inflictor = {}, int32_t bits = kDmgBlast) {
    live::Args args;
    args.vec3(origin).number(amount).number(radius);
    attacker ? args.entity(attacker.handle) : args.none();
    inflictor ? args.entity(inflictor.handle) : args.none();
    return {"radius_damage", args.integer(bits)};
}

/// How an entity is used.
enum class UseType : int32_t { Off = 0, On = 1, Set = 2, Toggle = 3 };

/// As a player at a button does it; `by` is that player.
inline live::Answer use(Entity what, Entity by = {}, UseType how = UseType::Toggle,
                        float value = 0.0f) {
    live::Args args = what.args();
    by ? args.entity(by.handle) : args.none();
    return {"ent_use", args.integer(static_cast<int64_t>(how)).number(value)};
}

/// The game does what it does when `other` runs into the entity.
inline live::Answer touch(Entity what, Entity other) {
    return {"ent_touch", what.args().entity(other.handle)};
}

/// The game does what the entity does at its `nextthink`.
inline live::Answer think(Entity what) { return {"ent_think", what.args()}; }

/// `integer()` is 1 if there was a floor within 256 units below.
inline live::Answer drop_to_floor(Entity what) { return {"ent_drop", what.args()}; }

/// A step on the ground in the direction `yaw`, stairs too: `integer()` is 1 if there was room.
inline live::Answer walk(Entity what, float yaw, float distance) {
    return {"ent_walk", what.args().number(yaw).number(distance)};
}

/// Plays a sequence of the model from its first frame. `speed` 1 is as it was made.
inline live::Answer play(Entity what, StrView sequence, float speed = 1.0f) {
    return {"ent_play", what.args().text(sequence).number(speed)};
}
inline live::Answer play(Entity what, int32_t sequence, float speed = 1.0f) {
    return {"ent_play", what.args().integer(sequence).number(speed)};
}

/// A list of four: the number (`integer()`), how much of the 256 steps of `frame` pass in a second
/// (`number()`), whether it loops (`integer()`), and how fast it is made to walk (`number()`). No
/// list if the model has no such sequence.
inline live::Answer find_sequence(Entity what, StrView name) {
    return {"ent_sequence", what.args().text(name)};
}

/// Turns a part of the model, controller 0 to 3; `number()` is where it is now.
inline live::Answer set_controller(Entity what, int32_t controller, float value) {
    return {"ent_controller", what.args().integer(controller).number(value)};
}

/// A list of two `vec3()`: the box around one sequence, or with -1 the one of the whole model.
inline live::Answer model_box(Entity what, int32_t sequence = -1) {
    live::Args args = what.args();
    return {"ent_model_box", sequence < 0 ? args.none() : args.integer(sequence)};
}

/// `integer()` is 1 if no wall is between the eyes of the first and the eyes or the middle of the
/// other. Where it looks does not matter.
inline live::Answer can_see(Entity from, Entity other) {
    return {"ent_can_see", from.args().entity(other.handle)};
}

/// `integer()` is 1 if the point is within what it sees at once, walls or not. Without `height` the
/// point may be far above or below.
inline live::Answer in_view_cone(Entity from, Vec3 point, bool height = false) {
    return {"ent_in_cone", from.args().vec3(point).integer(height)};
}

} // namespace cs16
