// The named places of the map, which /edit makes and configs/places/<map>.toml keeps.

#pragma once

namespace cs16 {

struct Place {
    int64_t id = 0;
    /// `box`, `point`, `spawn` or `model`. The texts are valid as long as `each` runs.
    StrView kind;
    /// Others may have the same name.
    StrView name;
    /// The lower corner of a box.
    Vec3 at;
    /// The upper corner of a box.
    Vec3 max;
    float yaw = 0.0f;
    /// The team of a spawn, `t`, `ct` or empty for both; the file of a model.
    StrView what;
    /// What it is for, in the words of who made it; may be empty.
    StrView note;
};

namespace live {
/// Reads one place and calls `each`; whether there was one.
template <typename F>
bool one_place(live::Answer &all, F &each) {
    if (all.list() != 8) {
        return false;
    }
    Place p;
    p.id = all.integer();
    p.kind = all.text();
    p.name = all.text();
    p.at = all.vec3();
    p.max = all.vec3();
    p.yaw = all.number();
    p.what = all.text();
    p.note = all.text();
    each(p);
    return true;
}

template <typename F>
void all_places(live::Answer &all, F &each) {
    for (uint32_t n = all.list(); n > 0 && one_place(all, each); --n) {
    }
}
} // namespace live

/// Calls `each(const Place &)` for every place with this name, in the order of the file; an empty
/// name is every place of the map.
template <typename F>
void places(StrView name, F each) {
    live::Args args;
    live::Answer all("place_list", name.empty() ? args.none() : args.text(name));
    live::all_places(all, each);
}

/// The same for at most `count` places, the nearest to a point first. A box that the point is in
/// has the distance 0. No place is further away than `radius`; 0 is no limit.
template <typename F>
void places_near(StrView name, Vec3 point, int64_t count, float radius, F each) {
    live::Args args;
    args.vec3(point).integer(count);
    if (radius > 0.0f) {
        args.number(radius);
    } else {
        args.none();
    }
    live::Answer all("place_near", name.empty() ? args.none() : args.text(name));
    live::all_places(all, each);
}

/// Calls `each` with the place that has this number; whether there is one.
template <typename F>
bool place_by_id(int64_t id, F each) {
    live::Answer row("place_get", live::Args().integer(id));
    return live::one_place(row, each);
}

/// Calls `each` with the place that a player looks at: the closest to the line of sight, one in
/// sight before one behind a wall. Whether there is one. Needs the permission `traces`.
template <typename F>
bool place_in_view(Player player, F each) {
    live::Answer row("place_in_view", live::Args().entity(player.edict_index()));
    return live::one_place(row, each);
}

namespace live {
inline Args &place_row(Args &args, const Place &p) {
    args.text(p.kind).text(p.name).vec3(p.at);
    if (p.kind == "box") {
        args.vec3(p.max);
    } else {
        args.none();
    }
    return args.number(p.yaw).text(p.what);
}
} // namespace live

/// Makes a place and gives its number, 0 if the server refused it; `id` and `note` do not count.
/// This and all below need the permission `files`; other plugins see the change at once, the next
/// map only after `save_places`.
inline int64_t add_place(const Place &p) {
    live::Args args;
    return live::Answer("place_add", live::place_row(args, p)).integer();
}

/// Puts something else under the number `p.id`. The note stays.
inline bool change_place(const Place &p) {
    live::Args args;
    return live::Answer("place_change", live::place_row(args.integer(p.id), p)).ok;
}

/// Writes down what a place is for: at most 96 characters.
inline bool note_place(int64_t id, StrView note) {
    return live::Answer("place_note", live::Args().integer(id).text(note)).ok;
}

/// Whether there was a place with this number.
inline bool remove_place(int64_t id) {
    return live::Answer("place_remove", live::Args().integer(id)).integer() != 0;
}

/// Writes the file of the map. The answer has its name, `text()`, or the reason, `error()`.
inline live::Answer save_places() { return live::Answer("place_save", live::Args()); }

/// Whether there are changes that no file has yet.
inline bool unsaved_places() { return live::Answer("place_unsaved", live::Args()).integer() != 0; }

/// Another number after every change of a place, so that a plugin need not compare them.
inline int64_t places_revision() { return live::Answer("place_revision", live::Args()).integer(); }

} // namespace cs16
