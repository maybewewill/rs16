// What a plugin keeps about players.

#pragma once

namespace cs16 {

/// Values with names for each player. They are saved under the id of the player; who has none (a
/// bot, everybody on a LAN server) keeps them until they leave. With a name every plugin can open
/// them, without one they belong to this plugin.
///
///     static const PlayerData data;
///     // While the plugin is loaded: the fields with their defaults, which also give the types.
///     data.open(live::Args().text("points").integer(0).text("skin").text(""));
///     // Later:
///     data.add(player, "points", 10);
struct PlayerData {
    StrView name = {};

    bool open(const live::Args &fields) const {
        live::Args args = store();
        return live::Answer("data_open", args.append(fields)).ok;
    }

    int64_t integer(Player player, StrView field) const { return get(player, field).integer(); }
    float number(Player player, StrView field) const { return get(player, field).number(); }
    /// The answer holds the text: `data.get(player, "skin").text()`.
    live::Answer get(Player player, StrView field) const {
        return live::Answer("data_get", place(player, field));
    }

    bool set(Player player, StrView field, int64_t value) const {
        return live::Answer("data_set", place(player, field).integer(value)).ok;
    }
    bool set(Player player, StrView field, int32_t value) const {
        return set(player, field, static_cast<int64_t>(value));
    }
    bool set(Player player, StrView field, float value) const {
        return live::Answer("data_set", place(player, field).number(value)).ok;
    }
    bool set(Player player, StrView field, StrView value) const {
        return live::Answer("data_set", place(player, field).text(value)).ok;
    }

    /// Adds to a whole number and gives the new one.
    int64_t add(Player player, StrView field, int64_t amount) const {
        return live::Answer("data_add", place(player, field).integer(amount)).integer();
    }
    /// Whether the values are there when the player comes again.
    bool saved(Player player) const {
        live::Args args = store();
        return live::Answer("data_saved", args.entity(player.edict_index())).integer() != 0;
    }

private:
    live::Args store() const {
        live::Args args;
        return name.empty() ? args.none() : args.text(name);
    }
    live::Args place(Player player, StrView field) const {
        live::Args args = store();
        return args.entity(player.edict_index()).text(field);
    }
};

} // namespace cs16
