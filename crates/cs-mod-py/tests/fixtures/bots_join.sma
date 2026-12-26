// The half of `bots_join.rs` that is an AMXX plugin. Rebuild with:
// amxxpc bots_join.sma -obots_join.amxx
#include <amxmodx>

public plugin_init() {
	register_plugin("bots join", "1.0", "tests")
}

public client_authorized(id, const authid[]) {
	server_print("amxx auth %d %s", id, authid)
}

public client_putinserver(id) {
	new name[32]
	get_user_name(id, name, charsmax(name))
	server_print("amxx in %d %s %d", id, name, is_user_bot(id))
}

public client_disconnected(id) {
	server_print("amxx out %d", id)
}
