// Who hears whose voice, past the rules of the game (`sv_alltalk`, teams, the dead). What a player
// muted with its own client stays muted. It counts from the next look of the game on, every 0.3
// seconds.

#pragma once

namespace cs16 {

enum Voice : int32_t {
    kVoiceNormal = 0,
    /// Nobody hears the player.
    kVoiceMuted = 1,
    /// Everybody hears the player.
    kVoiceAll = 2,
    /// The player hears everybody.
    kVoiceListenAll = 4,
};

/// The flags as `integer()`.
inline live::Answer voice(Player player) {
    return {"voice_get", live::Args().entity(player.edict_index())};
}

/// A sum of the flags.
inline live::Answer set_voice(Player player, int32_t flags) {
    return {"voice_set", live::Args().entity(player.edict_index()).integer(flags)};
}

/// For these two, before the flags.
inline live::Answer let_hear(Player listener, Player talker, bool yes) {
    live::Args args;
    args.entity(listener.edict_index()).entity(talker.edict_index());
    return {"voice_let_hear", args.integer(yes)};
}

/// For these two as the rules say.
inline live::Answer hear_by_rules(Player listener, Player talker) {
    live::Args args;
    args.entity(listener.edict_index()).entity(talker.edict_index());
    return {"voice_let_hear", args.none()};
}

} // namespace cs16
