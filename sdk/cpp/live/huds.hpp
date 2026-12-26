// Texts on the screen that do not overwrite those of other plugins.

#pragma once

namespace cs16 {

/// A text with a name. The original client shows four at once; the server gives out the places.
///
///     static const Hud score{.name = "score", .y = 0.1f, .color = {0, 255, 0}};
///     score.show(player, "3 : 1", 5.0f);
struct Hud {
    StrView name;
    /// From 0 (left, top) to 1; -1 is the middle.
    float x = -1.0f;
    float y = -1.0f;
    Vec3 color = {255, 255, 255};
    /// Who gets a place when all four are taken: the higher one.
    int64_t priority = 0;
    /// "flicker", or "type" for letter by letter with `fade_in` as the time of one letter.
    StrView effect = {};
    float fade_in = 0.0f;
    float fade_out = 0.0f;

    /// It takes the place of the one before with this name. Without a time it stays until `clear`.
    /// False while all four places have texts of higher priority; it comes when there is one.
    bool show(Player player, StrView text, float seconds = 0.0f) const {
        live::Args all = args();
        return send(all.entity(player.edict_index()), text, seconds);
    }
    bool show_all(StrView text, float seconds = 0.0f) const {
        live::Args all = args();
        return send(all.none(), text, seconds);
    }
    bool clear(Player player) const {
        return live::Answer("hud_clear", args().entity(player.edict_index())).ok;
    }
    bool clear_all() const { return live::Answer("hud_clear", args().none()).ok; }

private:
    live::Args args() const {
        live::Args all;
        all.text(name).number(x).number(y).vec3(color).integer(priority);
        all.text_or_none(effect).number(fade_in).number(fade_out);
        return all;
    }
    static bool send(live::Args &all, StrView text, float seconds) {
        all.text(text);
        return live::Answer("hud_show", seconds > 0.0f ? all.number(seconds) : all.none())
                   .integer() != 0;
    }
};

} // namespace cs16
