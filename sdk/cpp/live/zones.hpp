// Places on a map that know who is in them.

#pragma once

namespace cs16 {

/// The places of the plugin with one name: boxes and round ones.
///
///     static const Zone heal{"heal"};
///     // While the plugin is loaded:
///     heal.on_inside(1.0f, [](Player player) { /* once a second */ });
///     // Later:
///     heal.add({0, 0, 0}, {128, 128, 96});
struct Zone {
    StrView name;

    bool on_enter(void (*func)(Player)) const { return keep("zone_enter", func, 0.0f); }
    /// Also when the player dies or leaves the server.
    bool on_leave(void (*func)(Player)) const { return keep("zone_leave", func, 0.0f); }
    /// Again and again for each player inside, the first time when they come.
    bool on_inside(float every, void (*func)(Player)) const {
        return keep("zone_inside", func, every);
    }

    /// A box between two corners until the map ends; gives its number, or 0.
    int64_t add(Vec3 a, Vec3 b) const {
        return live::Answer("zone_add", args().vec3(a).vec3(b)).integer();
    }
    /// A round place. Up and down it has no end when `height` is 0.
    int64_t add_round(Vec3 center, float radius, float height = 0.0f) const {
        live::Args all = args();
        all.vec3(center).number(radius);
        return live::Answer("zone_add_round", height > 0.0f ? all.number(height) : all.none())
            .integer();
    }
    /// A round place grows or shrinks to this radius in this time. False when it is gone.
    bool resize(int64_t place, float radius, float seconds) const {
        live::Args all = args();
        all.integer(place).number(radius).number(seconds);
        return live::Answer("zone_resize", all).integer() != 0;
    }
    /// The same, and it moves to `center`.
    bool resize(int64_t place, float radius, float seconds, Vec3 center) const {
        live::Args all = args();
        all.integer(place).number(radius).number(seconds).vec3(center);
        return live::Answer("zone_resize", all).integer() != 0;
    }
    bool remove(int64_t place) const {
        return live::Answer("zone_remove", args().integer(place)).integer() != 0;
    }
    bool has(Player player) const {
        return live::Answer("zone_has", args().entity(player.edict_index())).integer() != 0;
    }
    /// In `on_enter` and `on_leave`: when the player crossed the edge, in seconds of the server's
    /// time and exact to a thousandth, however fast they are. Elsewhere the time now.
    double time() const {
        return static_cast<double>(live::Answer("zone_time", args()).integer()) / 1e6;
    }
    /// Draws the edges that are near the player, for nobody else.
    bool show(Player player, float seconds = 1.0f, Vec3 color = {0, 255, 0}) const {
        live::Args all = args();
        all.entity(player.edict_index()).number(seconds).vec3(color);
        return live::Answer("zone_show", all).ok;
    }

private:
    live::Args args() const { return live::Args().text(name); }
    bool keep(StrView call, void (*func)(Player), float every) const {
        int32_t id = live::keep(live::for_player(func));
        live::Args all = args();
        all.integer(id);
        if (every > 0.0f) {
            all.number(every);
        }
        bool ok = id != 0 && live::Answer(call, all).ok;
        if (!ok) {
            live::drop(id);
        }
        return ok;
    }
};

} // namespace cs16
