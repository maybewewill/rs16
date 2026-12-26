//go:build wasm

package cs16mod

// OpenMenu is the menu a player looks at, whoever shows it.
type OpenMenu struct {
	// Plugin is the id of the plugin that shows it, the file name of an AMX Mod X plugin, or "" for
	// a menu of the game.
	Plugin string
	// Title of a menu of the game is team, class, buy, buy_pistol, buy_shotgun, buy_smg, buy_rifle,
	// buy_machinegun, buy_item, buy_window, radio1, radio2 or radio3.
	Title string
	Page  int
}

// OpenMenu is false if the player looks at no menu (permission menus). One that is shown for some
// seconds counts until a key is pressed.
func (p Player) OpenMenu() (OpenMenu, bool, error) {
	all, err := liveAs[[]any]("player_open_menu", p)
	if err != nil || len(all) != 3 {
		return OpenMenu{}, false, err
	}
	var open OpenMenu
	open.Plugin, _ = all[0].(string)
	open.Title, _ = all[1].(string)
	page, _ := all[2].(int64)
	open.Page = int(page)
	return open, true, nil
}

// CloseMenu closes it, and its plugin hears it as if the player had left the menu. It is false if
// none is open, and for the panels of the game: team, class and buy_window.
func (p Player) CloseMenu() (bool, error) { return liveBool("player_close_menu", p) }
