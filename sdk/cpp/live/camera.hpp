// A player looks from a place that flies along a curve.

#pragma once

namespace cs16 {

/// The view of a player on a way through the map.
///
///     static const Camera intro{"intro"};
///     // While the plugin is loaded:
///     intro.open();
///     // Later: eight seconds along a curve, with the eyes on one place.
///     intro.fly(player, {{0, 0, 500}, {800, 0, 400}}, 8.0f, Vec3{400, 0, 0});
struct Camera {
    StrView name;

    bool open() const { return live::Answer("camera_open", args()).ok; }

    /// The way is over and the player has their own view again.
    bool on_end(void (*func)(Player)) const {
        int32_t id = live::keep(live::for_player(func));
        bool ok = id != 0 && live::Answer("camera_end", args().integer(id)).ok;
        if (!ok) {
            live::drop(id);
        }
        return ok;
    }

    /// Along a curve through these places in this time, looking where it flies.
    template <size_t N>
    bool fly(Player player, const Vec3 (&points)[N], float seconds, bool again = false) const {
        return start(way(player, points, N, seconds).none().integer(again));
    }
    /// The same, looking at one place.
    template <size_t N>
    bool fly(Player player, const Vec3 (&points)[N], float seconds, Vec3 look_at,
             bool again = false) const {
        return start(way(player, points, N, seconds).vec3(look_at).integer(again));
    }

    /// The player has their own view again. False when this camera did not fly.
    bool stop(Player player) const {
        return live::Answer("camera_stop", args().entity(player.edict_index())).integer() != 0;
    }

private:
    live::Args args() const { return live::Args().text(name); }
    live::Args way(Player player, const Vec3 *points, size_t count, float seconds) const {
        live::Args all = args();
        all.entity(player.edict_index()).list(static_cast<uint32_t>(count));
        for (size_t i = 0; i < count; ++i) {
            all.vec3(points[i]);
        }
        all.number(seconds);
        return all;
    }
    static bool start(const live::Args &all) {
        return live::Answer("camera_fly", all).integer() != 0;
    }
};

} // namespace cs16
