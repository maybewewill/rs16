// The half of `live_open_menu.rs` and `live_plugins.rs` that is an AMXX plugin. Rebuild with:
// amxxpc open_menu.sma -oopen_menu.amxx
#include <amxmodx>

new last

public plugin_init() {
	register_plugin("open_menu", "1.0", "tests")
	register_cvar("menu_cvar", "1")
	register_clcmd("theirs", "theirs")
	register_clcmd("heard", "heard")
	register_message(get_user_msgid("Health"), "health")
}

public theirs(id) {
	new menu = menu_create("Theirs", "chosen")
	menu_additem(menu, "One")
	menu_display(id, menu)
	return PLUGIN_HANDLED
}

public health(msg, dest, id) {
	if (get_msg_arg_int(1) == 7)
		theirs(id)
}

public chosen(id, menu, item) {
	last = item
	menu_destroy(menu)
	return PLUGIN_HANDLED
}

public heard(id) {
	client_print(id, print_console, "heard %d", last)
	return PLUGIN_HANDLED
}
