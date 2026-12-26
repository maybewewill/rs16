// Game modes: sides, a countdown, who wins and what happens to the dead.

#pragma once

namespace cs16 {

/// A side of a mode. What is empty is as in the game.
struct Side {
    StrView name;
    /// The name of a PlayerClass of this plugin.
    StrView player_class = {};
    /// `t` or `ct`.
    StrView team = {};
    /// How many players begin on it: a number, or a part of all below 1. The others begin on the
    /// first side with 0.
    float first = 0.0f;
    /// What everybody reads and hears when it wins.
    StrView text = {};
    StrView sound = {};
};

/// One mode runs at a time; while it does, the ends of rounds are its own.
///
///     static const GameMode mode{.name = "Infection", .time_wins = "humans", .infect = true};
///     // While the plugin is loaded:
///     mode.open();
///     mode.side({.name = "humans", .team = "ct"});
///     mode.side({.name = "zombies", .player_class = "Zombie", .team = "t", .first = 1});
///     // Later:
///     mode.start();
struct GameMode {
    StrView name;
    /// Seconds after the freeze time until the sides are made.
    float countdown = 10.0f;
    /// The side that wins when the time of the round is over; empty for nobody.
    StrView time_wins = {};
    /// Seconds until the dead come back, 0 for never.
    float respawn = 0.0f;
    /// The side they come back on; empty for their own.
    StrView respawn_as = {};
    /// Whom a side with `first` would kill joins it instead.
    bool infect = false;
    /// A side wins when nobody of the others lives.
    bool last_side_wins = true;
    /// It starts with every map.
    bool autostart = false;
    /// The game ends rounds as usual, too.
    bool round_ends = false;

    bool open() const {
        live::Args all = args();
        all.number(countdown).text_or_none(time_wins).number(respawn).text_or_none(respawn_as);
        all.integer(infect).integer(last_side_wins).integer(autostart).integer(round_ends);
        return live::Answer("mode_open", all).ok;
    }

    bool side(const Side &side) const {
        live::Args all = args();
        all.text(side.name).text_or_none(side.player_class).text_or_none(side.team);
        all.number(side.first).text_or_none(side.text).text_or_none(side.sound);
        return live::Answer("mode_side", all).ok;
    }

    /// A round starts.
    bool on_round(void (*func)()) const { return on("mode_on_round", live::plain(func)); }
    /// Each second of the countdown, with what is left. Without it the server shows the number.
    bool on_countdown(void (*func)(int32_t left)) const {
        return on("mode_on_countdown",
                  {reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &args) {
                       reinterpret_cast<void (*)(int32_t)>(f)(int32_t(args.integer()));
                       return Reply();
                   }});
    }
    /// The sides are made.
    bool on_begin(void (*func)()) const { return on("mode_on_begin", live::plain(func)); }
    /// The first player has joined the side of the second one.
    bool on_infect(void (*func)(Player, Player by)) const {
        return on("mode_on_infect",
                  {reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &args) {
                       Player player = live::player(args);
                       reinterpret_cast<void (*)(Player, Player)>(f)(player, live::player(args));
                       return Reply();
                   }});
    }
    /// The round is over; the side that has won, or an empty name.
    bool on_end(void (*func)(StrView side)) const {
        return on("mode_on_end",
                  {reinterpret_cast<live::AnyFunc>(func), [](live::AnyFunc f, live::Answer &args) {
                       reinterpret_cast<void (*)(StrView)>(f)(args.text());
                       return Reply();
                   }});
    }

    /// Starts it with a new round. False when another mode runs.
    bool start() const { return live::Answer("mode_start", args()).ok; }
    /// Gives the rounds back to the game. False when it did not run.
    bool stop() const { return live::Answer("mode_stop", args()).integer() != 0; }
    bool running() const { return live::Answer("mode_running", args()).integer() != 0; }

    /// Ends the round; without a side it is a draw.
    bool win(StrView side = {}, StrView text = {}, StrView sound = {}) const {
        live::Args all = args();
        all.text_or_none(side).text_or_none(text).text_or_none(sound);
        return live::Answer("mode_win", all).integer() != 0;
    }
    /// Changes the side of a player.
    bool put(Player player, StrView side) const {
        live::Args all = args();
        return live::Answer("mode_put", all.entity(player.edict_index()).text(side)).ok;
    }
    /// The answer holds the name: `mode.side_of(player).text()`, empty before the sides are made.
    live::Answer side_of(Player player) const {
        return live::Answer("mode_side_of", args().entity(player.edict_index()));
    }

private:
    live::Args args() const { return live::Args().text(name); }
    bool on(StrView call, live::Func func) const {
        int32_t id = live::keep(func);
        bool ok = id != 0 && live::Answer(call, args().integer(id)).ok;
        if (!ok) {
            live::drop(id);
        }
        return ok;
    }
};

} // namespace cs16
