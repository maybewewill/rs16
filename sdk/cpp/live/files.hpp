// Files of a plugin and what the clients download.

#pragma once

namespace cs16 {

/// A model (`models/x.mdl`) or sprite for the clients to download, while the module is loaded
/// (permission `entities`).
inline bool precache_model(StrView file) {
    return cs16_precache_model(file.data(), file.i32_len()) == 0;
}

/// Any other file for the clients to download.
inline bool precache_generic(StrView file) {
    return cs16_precache_generic(file.data(), file.i32_len()) == 0;
}

} // namespace cs16
