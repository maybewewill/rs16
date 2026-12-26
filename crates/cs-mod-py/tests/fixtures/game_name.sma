// The half of `live_server.rs` that names the game. Rebuild with:
// amxxpc game_name.sma -ogame_name.amxx
#include <amxmodx>
#include <fakemeta>

public plugin_init() {
	register_plugin("game_name", "1.0", "tests")
	register_forward(FM_GetGameDescription, "name")
	register_clcmd("kind", "kind")
}

public name() {
	forward_return(FMV_STRING, "Zombies")
	return FMRES_SUPERCEDE
}

public kind(id) {
	new own[32]
	dllfunc(DLLFunc_GetGameDescription, own, charsmax(own))
	client_print(id, print_console, "%s %d", own, is_dedicated_server())
	return PLUGIN_HANDLED
}
