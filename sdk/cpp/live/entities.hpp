// Entities and traces.

#pragma once

namespace cs16 {

/// One entity. The handle is its index in the low 16 bits and a number that no other entity had in
/// this place; 0 is no entity.
struct Entity {
    int64_t handle = 0;

    /// A new entity of a class; no entity if another plugin forbids it, and while the module is
    /// loaded.
    static Entity create(StrView classname) {
        return {live::Answer("ent_create", live::Args().text(classname)).entity()};
    }
    /// The entity that is at `index` now.
    static Entity at(int32_t index) {
        return {live::Answer("ent_handle", live::Args().integer(index)).entity()};
    }
    static Entity of(Player player) { return at(player.edict_index()); }

    explicit operator bool() const { return handle != 0; }
    bool operator==(const Entity &) const = default;
    int32_t index() const { return static_cast<int32_t>(handle & 0xffff); }
    live::Args args() const { return live::Args().entity(handle); }

    /// Whether it is still there.
    bool valid() const { return live::Answer("ent_valid", args()).integer() != 0; }

    /// A field by its name in the original's `entvars_t`, for example `get("health").number()`.
    live::Answer get(StrView field) const { return {"ent_get", args().text(field)}; }
    /// `model`, `viewmodel` and `weaponmodel` need a file that was precached.
    live::Answer set(StrView field, StrView x) const { return {"ent_set", args().text(field).text(x)}; }
    live::Answer set(StrView field, Vec3 x) const { return {"ent_set", args().text(field).vec3(x)}; }
    live::Answer set(StrView field, float x) const { return {"ent_set", args().text(field).number(x)}; }
    live::Answer set(StrView field, int32_t x) const { return {"ent_set", args().text(field).integer(x)}; }
    live::Answer set(StrView field, Entity x) const { return {"ent_set", args().text(field).entity(x.handle)}; }

    live::Answer set_size(Vec3 mins, Vec3 maxs) const {
        return {"ent_set_size", args().vec3(mins).vec3(maxs)};
    }
    /// A key and value as in a map, before `spawn`.
    live::Answer key_value(StrView key, StrView value) const {
        return {"ent_key_value", args().text(key).text(value)};
    }
    /// Lets the game start the entity; false if it did not want to live.
    bool spawn() const { return live::Answer("ent_spawn", args()).integer() != 0; }
    bool remove() const { return live::Answer("ent_remove", args()).ok; }
    /// It goes when the plugin goes: when that is unloaded, loaded anew or stopped by an error.
    bool tie() const { return live::Answer("ent_tie", args()).ok; }
    /// It goes back in time with the game (`Rewind`). What a plugin made stays as it is without this.
    bool goes_back() const { return live::Answer("ent_goes_back", args()).ok; }
};

/// Calls `each(Entity)` for every entity of a class.
template <typename F>
void entities_by_class(StrView classname, F each) {
    live::Answer all("ents_by_class", live::Args().text(classname));
    for (uint32_t n = all.list(); n > 0; --n) {
        each(Entity{all.entity()});
    }
}

/// Calls `each(Entity)` for every entity within `radius` units; an empty class is every class.
template <typename F>
void entities_in_sphere(Vec3 origin, float radius, StrView classname, F each) {
    live::Args args;
    args.vec3(origin).number(radius);
    live::Answer all("ents_in_sphere", classname.empty() ? args.none() : args.text(classname));
    for (uint32_t n = all.list(); n > 0; --n) {
        each(Entity{all.entity()});
    }
}

/// Sets the same fields of many entities, 8 with each call, which is much cheaper than one call for
/// each value. `row(i, args)` appends the entity `i` and its value for each field:
/// `args.entity(e.handle).vec3(origin)`. False if a value was wrong; what is gone is left out.
template <size_t N, typename F>
bool set_entities(const StrView (&fields)[N], uint32_t rows, F row) {
    for (uint32_t from = 0; from < rows; from += 8) {
        uint32_t n = rows - from < 8 ? rows - from : 8;
        live::Args args;
        args.list(N);
        for (const StrView &field : fields) {
            args.text(field);
        }
        args.list(n);
        for (uint32_t i = 0; i < n; ++i) {
            row(from + i, args.list(N + 1));
        }
        if (!live::Answer("ents_set", args).ok) {
            return false;
        }
    }
    return true;
}

/// What a trace goes through.
enum class Ignore : int32_t {
    Nothing = 0,
    /// Players and everything else that is no brush.
    Monsters = 1,
    /// Like the flight of a missile.
    Missile = 2
};

struct Trace {
    /// How far it came: 1 is the whole way.
    float fraction = 1.0f;
    Vec3 end;
    Vec3 normal;
    Entity entity;
    int32_t hitgroup = 0;
    bool all_solid = false;
    bool start_solid = false;

    explicit Trace(live::Answer &answer) {
        if (answer.list() != 7) {
            return;
        }
        fraction = answer.number();
        end = answer.vec3();
        normal = answer.vec3();
        entity = Entity{answer.entity()};
        hitgroup = static_cast<int32_t>(answer.integer());
        all_solid = answer.integer() != 0;
        start_solid = answer.integer() != 0;
    }
};

/// A line from `start` to `end`, past the entity `skip`.
inline Trace trace_line(Vec3 start, Vec3 end, Ignore ignore = Ignore::Nothing, Entity skip = {}) {
    live::Args args;
    args.vec3(start).vec3(end).integer(static_cast<int64_t>(ignore)).entity(skip.handle);
    live::Answer answer("trace_line", args);
    return Trace(answer);
}

/// In the hook `Bullet`: the bullet does not hit, it goes on from another place in this direction with
/// the distance it has left. The hook comes again for what it hits there, 8 times at most.
inline bool redirect_bullet(Vec3 start, Vec3 direction) {
    live::Args args;
    args.vec3(start).vec3(direction);
    return live::Answer("redirect_bullet", args).ok;
}

struct Line {
    Vec3 start;
    Vec3 end;
};

/// Many lines, 16 with each call, which is much cheaper than one call for each. Calls
/// `each(i, Trace)`; false if a line was wrong.
template <typename F>
bool trace_lines(const Line *lines, uint32_t count, Ignore ignore, Entity skip, F each) {
    for (uint32_t from = 0; from < count; from += 16) {
        uint32_t n = count - from < 16 ? count - from : 16;
        live::Args args;
        args.list(n);
        for (uint32_t i = from; i < from + n; ++i) {
            args.list(2).vec3(lines[i].start).vec3(lines[i].end);
        }
        args.integer(static_cast<int64_t>(ignore)).entity(skip.handle);
        live::Answer all("trace_lines", args);
        if (all.list() != n) {
            return false;
        }
        for (uint32_t i = from; i < from + n; ++i) {
            each(i, Trace(all));
        }
    }
    return true;
}

/// What is at a place, as a number `CONTENTS_*`: -1 is air, -2 solid, -3 water; 0 for a wrong place.
inline int32_t contents_at(Vec3 place) {
    live::Args args;
    args.list(1).vec3(place);
    live::Answer all("contents_at", args);
    return all.list() == 1 ? static_cast<int32_t>(all.integer()) : 0;
}

/// The same with a box: hull 0 is a point, 1 a standing player, 2 a large monster, 3 a crouched
/// player.
inline Trace trace_hull(Vec3 start, Vec3 end, int32_t hull, Ignore ignore = Ignore::Nothing,
                        Entity skip = {}) {
    live::Args args;
    args.vec3(start).vec3(end).integer(hull).integer(static_cast<int64_t>(ignore)).entity(skip.handle);
    live::Answer answer("trace_hull", args);
    return Trace(answer);
}

} // namespace cs16
