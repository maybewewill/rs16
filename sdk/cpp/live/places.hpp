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

/// Calls `each(const Place &)` for every place with this name, in the order of the file; an empty
/// name is every place of the map.
template <typename F>
void places(StrView name, F each) {
    live::Args args;
    live::Answer all("place_list", name.empty() ? args.none() : args.text(name));
    for (uint32_t n = all.list(); n > 0; --n) {
        if (all.list() != 8) {
            return;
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
    }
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

} // namespace cs16
