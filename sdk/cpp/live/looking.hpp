// What tools for plugin authors look up: textures, who made an entity, how long plugins take.

#pragma once

namespace cs16 {

/// Calls `then(StrView)` with the texture that the line from `start` to `end` meets, as the map
/// calls it: of the world, or of `entity` if that has a brush model. The text is empty if there is
/// none.
template <typename F>
void trace_texture(Vec3 start, Vec3 end, Entity entity, F then) {
    live::Args args;
    args.vec3(start).vec3(end).entity(entity.handle);
    live::Answer answer("trace_texture", args);
    then(answer.text());
}

/// Calls `then(StrView)` with the plugin that made the entity; empty for what is of the map or of
/// the game.
template <typename F>
void maker(Entity entity, F then) {
    live::Answer answer("ent_maker", live::Args().entity(entity.handle));
    then(answer.text());
}

/// The calls of one plugin for one reason in the last whole second.
struct CallTime {
    /// The texts are valid as long as `each` runs.
    StrView plugin;
    /// The name of the hook, `timer`, `command`, `menu`; of an AMXX plugin the public function.
    StrView what;
    int64_t calls = 0;
    /// Milliseconds for each frame, without what other plugins did meanwhile.
    float ms = 0.0f;
    /// Milliseconds of the longest call.
    float worst = 0.0f;
};

/// Calls `each(const CallTime &)` for how long the plugins take, the most expensive call first. The
/// server measures from the first question on, so there is nothing for a second, and stops 5 seconds
/// after the last one.
template <typename F>
void call_times(F each) {
    live::Answer all("call_times", live::Args());
    for (uint32_t n = all.list(); n > 0; --n) {
        if (all.list() != 5) {
            return;
        }
        CallTime t;
        t.plugin = all.text();
        t.what = all.text();
        t.calls = all.integer();
        t.ms = all.number();
        t.worst = all.number();
        each(t);
    }
}

} // namespace cs16
