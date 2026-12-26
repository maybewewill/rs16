// The menu a player looks at, whoever shows it (permission `menus`).

#pragma once

namespace cs16 {

/// `list()` is 3 if a menu is open: `text()` the id of the plugin that shows it (empty for the
/// game), `text()` its title, `integer()` its page. A menu of the game has the title `team`,
/// `class`, `buy`, `buy_pistol`, `buy_shotgun`, `buy_smg`, `buy_rifle`, `buy_machinegun`,
/// `buy_item`, `buy_window`, `radio1`, `radio2` or `radio3`. One that is shown for some seconds
/// counts until a key is pressed.
inline live::Answer open_menu(Player player) {
    return {"player_open_menu", live::Args().entity(player.edict_index())};
}

/// Its plugin hears it as if the player had left the menu. `integer()` is 0 if none is open, and
/// for the panels of the game: `team`, `class` and `buy_window`.
inline live::Answer close_menu(Player player) {
    return {"player_close_menu", live::Args().entity(player.edict_index())};
}

} // namespace cs16
