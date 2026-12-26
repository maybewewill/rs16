// The half of `live_server.rs` that is an AMXX plugin. Rebuild with:
// amxxpc server.sma -oserver.amxx
#include <amxmodx>

public plugin_init() {
	register_plugin("server", "1.0", "tests")
	register_clcmd("theirs", "theirs")
}

public theirs(id) {
	new info[32]
	get_localinfo("mode", info, charsmax(info))
	client_print(id, print_console, "%s %d%d", info, is_map_valid("de_own"), is_map_valid("de_none"))
	set_localinfo("mode", "theirs")
	return PLUGIN_HANDLED
}
