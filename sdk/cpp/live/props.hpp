// Things in the world that tell who touches and who uses them, and that move.

#pragma once

namespace cs16 {

/// A kind of thing with a model, of which there may be many. They go when a round starts, with the
/// map and with the plugin.
///
///     static const Prop loot{.model = "models/w_ak47.mdl"};
///     // While the plugin is loaded:
///     loot.open();
///     loot.on_touch([](Player player, Entity entity) { /* give it and entity.remove() */ });
///     // Later:
///     loot.add({0, 0, 64}, 90.0f);
struct Prop {
    StrView model;
    /// Two kinds with the same model need different names; without one it is the model.
    StrView name = {};
    /// Players cannot walk through it.
    bool solid = false;
    /// It falls to the ground.
    bool falls = false;
    /// Width, depth and height; the middle of its bottom is where it is.
    Vec3 size = {32, 32, 32};
    /// The name of a sequence of the model.
    StrView animation = {};
    /// It stays when a round starts.
    bool keep = false;

    bool open() const {
        live::Args all = args();
        all.text(model).integer(solid).integer(falls).vec3(size);
        return live::Answer("prop_open", all.text_or_none(animation).integer(keep)).ok;
    }

    /// Once for each time a player comes to it.
    bool on_touch(void (*func)(Player, Entity)) const {
        return give("prop_touch", with_player(func));
    }
    /// A player looks at it from near and presses the key to use things.
    bool on_use(void (*func)(Player, Entity)) const { return give("prop_use", with_player(func)); }
    /// It is at the end of its way.
    bool on_arrive(void (*func)(Entity)) const {
        return give("prop_arrive",
                    {reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &a) {
                         reinterpret_cast<void (*)(Entity)>(f)(Entity{a.entity()});
                         return Reply();
                     }});
    }

    /// No entity when another plugin was against it.
    Entity add(Vec3 at, float yaw = 0.0f) const {
        return {live::Answer("prop_add", args().vec3(at).number(yaw)).entity()};
    }
    /// Calls `each(Entity)` for all of them.
    template <typename F>
    void all(F each) const {
        live::Answer found("prop_all", args());
        for (uint32_t n = found.list(); n > 0; --n) {
            each(Entity{found.entity()});
        }
    }
    /// Removes all of them.
    bool clear() const { return live::Answer("prop_clear", args()).ok; }

    /// Plays a sequence of the model by its name. `speed` 1 is as it was made.
    bool animate(Entity entity, StrView which, float speed = 1.0f) const {
        live::Args all = args();
        return live::Answer("prop_animate", all.entity(entity.handle).text(which).number(speed)).ok;
    }
    /// Moves it along a curve through these places in this time, and turns it that way. `again`:
    /// from the last back to the first, without an end.
    template <size_t N>
    bool move(Entity entity, const Vec3 (&points)[N], float seconds, bool again = false) const {
        live::Args all = args();
        all.entity(entity.handle).list(static_cast<uint32_t>(N));
        for (const Vec3 &point : points) {
            all.vec3(point);
        }
        return live::Answer("prop_move", all.number(seconds).integer(again)).ok;
    }
    /// It stays where it is. False when it did not move.
    bool stop(Entity entity) const {
        return live::Answer("prop_stop", args().entity(entity.handle)).integer() != 0;
    }

private:
    live::Args args() const { return live::Args().text(name.empty() ? model : name); }
    static live::Func with_player(void (*func)(Player, Entity)) {
        return {reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &a) {
                    Player player = live::player(a);
                    reinterpret_cast<void (*)(Player, Entity)>(f)(player, Entity{a.entity()});
                    return Reply();
                }};
    }
    bool give(StrView call, live::Func func) const {
        int32_t id = live::keep(func);
        bool ok = id != 0 && live::Answer(call, args().integer(id)).ok;
        if (!ok) {
            live::drop(id);
        }
        return ok;
    }
};

} // namespace cs16
