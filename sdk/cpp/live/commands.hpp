// Commands: of a player's client, in a player's name, the plugins' own and whom an admin means.

#pragma once

namespace cs16 {

/// The one argument that names a player, or nobody for the server's console.
inline live::Args command_player(const Player *player) {
    live::Args args;
    if (player == nullptr) {
        args.none();
    } else {
        args.entity(player->slot + 1);
    }
    return args;
}

/// The client runs `text` as typed into its console; nobody is everybody.
inline bool client_cmd(const Player *player, StrView text) {
    return live::Answer("player_client_cmd", command_player(player).text(text)).ok;
}

/// The server takes `name` and its words as a command the player has sent.
inline bool run_command(const Player &player, StrView name, StrView arg1 = {}, StrView arg2 = {}) {
    live::Args args = command_player(&player).text(name);
    if (!arg1.empty()) {
        args.text(arg1);
    }
    if (!arg2.empty()) {
        args.text(arg2);
    }
    return live::Answer("player_run_command", args).ok;
}

/// Whether the player may use a command that needs `flags`; who may not is told so.
inline bool has_access(const Player &player, uint32_t flags) {
    live::Args args = command_player(&player).integer(flags);
    return live::Answer("command_access", args).integer() != 0;
}

/// Lists a command of this plugin. It works while the module is loaded.
inline bool add_command(StrView name, bool console, StrView description, uint32_t flags) {
    live::Args args;
    args.text(name).integer(console).text(description).integer(flags);
    return live::Answer("command_add", args).ok;
}

/// `list()` of every command: name, description, flags, console, plugin.
inline live::Answer commands() { return {"commands", live::Args()}; }

/// `entity()` of the one player `word` names, or nothing and the admin reads why, as AMX Mod X's
/// `cmd_target`. `flags`: 1 obey immunity, 2 allow self, 4 only alive, 8 no bots.
inline live::Answer find_target(const Player *admin, StrView word, uint32_t flags = 1) {
    return {"find_target", command_player(admin).text(word).integer(flags)};
}

/// Tells the players what an admin has done, as `amx_show_activity` says.
inline bool show_activity(const Player *admin, StrView text) {
    return live::Answer("show_activity", command_player(admin).text(text)).ok;
}

} // namespace cs16
