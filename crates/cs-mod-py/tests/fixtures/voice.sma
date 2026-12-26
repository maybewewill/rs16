// The half of `live_voice.rs` that is an AMXX plugin. Rebuild with:
// amxxpc voice.sma -ovoice.amxx
#include <amxmodx>
#include <engine>
#include <fun>

public plugin_init() {
	register_plugin("voice", "1.0", "tests")
	register_clcmd("shut", "shut")
	register_clcmd("free", "free")
	register_clcmd("who", "who")
}

public shut(id) {
	set_speak(id, SPEAK_MUTED)
	server_print("amxx %d", get_speak(id))
	return PLUGIN_HANDLED
}

public free(id) {
	set_speak(id, SPEAK_NORMAL)
	return PLUGIN_HANDLED
}

// Whether One hears Two, then the other way round.
public who(id) {
	client_print(id, print_console, "%d%d", get_client_listen(1, 2), get_client_listen(2, 1))
	return PLUGIN_HANDLED
}
