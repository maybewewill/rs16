// The last seconds of the game.

#pragma once

namespace cs16 {

/// Sends the whole server back in time, or shows one player the last seconds through other eyes.
/// The server keeps the past from `keep` on.
///
///     Rewind::keep(30.0f);       // in cs_mod_init
///     Rewind::back(6.0f, 2.0f);  // six seconds, twice as fast
struct Rewind {
    /// How many seconds the server keeps for this plugin, at most 60; 0 for none any more.
    static bool keep(float seconds) {
        return live::Answer("past_keep", live::Args().number(seconds)).ok;
    }
    /// How many seconds the game could go back now.
    static float kept() { return live::Answer("past_kept", live::Args()).number(); }
    /// Everybody sees the game run backwards, `speed` seconds in each, then it goes on from
    /// there. The answer is how far it goes back, which may be half a second more, or 0 when it
    /// cannot.
    static float back(float seconds, float speed = 1.0f) {
        return live::Answer("past_back", live::Args().number(seconds).number(speed)).number();
    }
    /// The seconds that are left on the way back; 0 when the game runs forwards.
    static float left() { return live::Answer("past_left", live::Args()).number(); }
    /// The way back ends here, and the game goes on.
    static bool stop() { return live::Answer("past_stop", live::Args()).integer() != 0; }

    /// Shows `player`, who should be dead or a spectator, `seconds` of the past that began `ago`
    /// seconds before now through the eyes of `through`. Attack and jump end it.
    static bool watch(Player player, Player through, float seconds, float ago, float speed = 1.0f) {
        live::Args args;
        args.entity(player.edict_index()).entity(through.edict_index());
        args.number(seconds).number(ago).number(speed);
        return live::Answer("past_watch", args).integer() != 0;
    }
    /// The seconds that `player` will still see of the past; 0 for one who sees the present.
    static float watching(Player player) {
        return live::Answer("past_watching", live::Args().entity(player.edict_index())).number();
    }
    /// `player` sees the present again.
    static bool unwatch(Player player) {
        live::Args args;
        return live::Answer("past_unwatch", args.entity(player.edict_index())).integer() != 0;
    }
};

} // namespace cs16
