// The half of `live_hits.rs` that is an AMXX plugin. Rebuild with:
// amxxpc hitzones.sma -ohitzones.amxx
#include <amxmodx>
#include <fun>

public plugin_init() {
	register_plugin("hitzones", "1.0", "tests")
	register_clcmd("rows", "rows")
}

public client_putinserver(id) {
	set_user_hitzones(id, 0, 2)
}

public plugin_end() {
	set_user_hitzones(0, 0, 4)
}

public rows(id) {
	client_print(id, print_console, "rows %d %d", get_user_hitzones(1, 2), get_user_hitzones(2, 1))
	return PLUGIN_HANDLED
}
