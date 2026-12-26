// The half of `live_players.rs` that is an AMXX plugin. Rebuild with:
// amxxpc user_flags.sma -ouser_flags.amxx
#include <amxmodx>

new first

public plugin_init() {
	register_plugin("user_flags", "1.0", "tests")
	set_task(1.0, "give")
	set_task(2.6, "look")
}

public give() {
	set_user_flags(1, read_flags("abc"))
	first = get_user_flags(1)
}

public look() {
	new text[32]
	formatex(text, charsmax(text), "%d %d", first, get_user_flags(1))
	register_cvar("amx_seen", text)
}
