// The plugins of the server, in every language.

#pragma once

namespace cs16 {

struct PluginInfo {
    /// The id, or the file name of an AMX Mod X plugin.
    StrView id;
    StrView title;
    StrView version;
    /// `python`, `rust`, `c++`, `go` or `amxx`.
    StrView language;
    /// `running`, `paused`, `stopped` or `error`.
    StrView status;
    /// How many cvars it made: so many names follow, each a `text()` of the answer.
    uint32_t cvars = 0;
};

/// The answer to give to `read_plugin`. The first plugin is 0; they come in the order they were
/// loaded, those of AMX Mod X last.
inline live::Answer plugin_at(int32_t number) {
    return {"plugins", live::Args().integer(number)};
}

/// False if there is no plugin of this number. The texts live as long as the answer.
inline bool read_plugin(live::Answer &answer, PluginInfo &plugin) {
    if (!answer.ok || answer.list() != 6) return false;
    plugin.id = answer.text();
    plugin.title = answer.text();
    plugin.version = answer.text();
    plugin.language = answer.text();
    plugin.status = answer.text();
    plugin.cvars = answer.list();
    return true;
}

} // namespace cs16
