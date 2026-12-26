// What the server says about itself, and its maps.

#pragma once

namespace cs16 {

/// A key of `serverinfo`, which everybody can ask the server for: `text()`.
inline live::Answer server_info(StrView key) { return {"server_info", live::Args().text(key)}; }

/// Changes the cvar of this name, too, if there is one. An empty value takes the key out.
inline live::Answer set_server_info(StrView key, StrView value) {
    return {"server_info_set", live::Args().text(key).text(value)};
}

/// A key of `localinfo`, which only the server and its plugins see: `text()`. It lasts until the
/// server ends.
inline live::Answer local_info(StrView key) { return {"local_info", live::Args().text(key)}; }

/// An empty value takes the key out.
inline live::Answer set_local_info(StrView key, StrView value) {
    return {"local_info_set", live::Args().text(key).text(value)};
}

/// `integer()` is 1 if the server has this map.
inline live::Answer is_map_valid(StrView name) { return {"map_valid", live::Args().text(name)}; }

/// `integer()` is 0 in a game that a player hosts in its own client.
inline live::Answer is_dedicated_server() { return {"server_dedicated", live::Args()}; }

/// What the list of servers shows as the game: `text()`.
inline live::Answer game_name() { return {"game_name", live::Args()}; }

/// At most 63 bytes, until the module is unloaded. An empty name gives the game its own again.
inline live::Answer set_game_name(StrView name) {
    return {"game_name_set", live::Args().text(name)};
}

namespace live {
inline bool hear(StrView call, void (*func)()) {
    Func made = {reinterpret_cast<AnyFunc>(func), [](AnyFunc f, Answer &) {
                     reinterpret_cast<void (*)()>(f)();
                     return Reply();
                 }};
    int32_t id = keep(made);
    if (id == 0 || !Answer(call, Args().integer(id)).ok) {
        drop(id);
        return false;
    }
    return true;
}
} // namespace live

/// `func()` before this module is paused.
inline bool on_pause(void (*func)()) { return live::hear("on_pause", func); }

/// `func()` when this module goes on after a pause.
inline bool on_unpause(void (*func)()) { return live::hear("on_unpause", func); }

} // namespace cs16
