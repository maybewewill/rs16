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

} // namespace cs16
