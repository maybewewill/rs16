// Which of the many events a hook is for, and the log of the server.

#pragma once

namespace cs16 {

/// The hook of this plugin is only for entities of this class, and of others named the same way:
/// "think", "touch" (either of the two), "entity_use", "entity_sound", "set_model",
/// "spawn_entity" and "map_key_values", while the plugin is loaded. Without it the server calls the
/// plugin for each entity.
inline live::Answer class_only(StrView hook, StrView classname) {
    return {"class_only", live::Args().text(hook).text(classname)};
}

/// The parts of the line in the hook HookId::LogEvent, which is whole in cs16_hook_arg_str(0):
/// `list()`, then so many times `text()`. `Team "CT" scored "3" with "5" players` has seven.
inline live::Answer log_parts() { return live::Answer::event(); }

} // namespace cs16
