// The map: what its entities are made of, and its light.

#pragma once

namespace cs16 {

/// The keys and values in turn of the entity in the hook HookId::MapKeyValues, before it is made:
/// `list()`, then so many times `text()`. Its class is in cs16_hook_arg_str(0).
inline live::Answer map_keys() { return {"map_keys", live::Args()}; }

/// Changes or adds a key in that hook.
inline live::Answer set_map_key(StrView key, StrView value) {
    return {"map_key_set", live::Args().text(key).text(value)};
}
inline live::Answer remove_map_key(StrView key) {
    return {"map_key_set", live::Args().text(key).none()};
}

/// The light of the map from `a`, dark, to `z`, bright, one letter for a tenth of a second. Lamps
/// of the map can have their own style, 1 to 63.
inline live::Answer set_lights(StrView pattern, int32_t style = 0) {
    return {"light_style", live::Args().text(pattern).integer(style)};
}
/// Gives the map its own light back.
inline live::Answer reset_lights(int32_t style = 0) {
    return {"light_style", live::Args().none().integer(style)};
}

} // namespace cs16
