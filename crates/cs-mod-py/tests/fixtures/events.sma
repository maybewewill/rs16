// The half of `live_events.rs` that is an AMXX plugin. Rebuild with:
// amxxpc events.sma -oevents.amxx
#include <amxmodx>
#include <fakemeta>

public plugin_init() {
	register_plugin("events", "1.0", "tests")
	register_logevent("score", 7, "2=scored")
	register_forward(FM_SetModel, "model")
}

public score() {
	server_print("amxx hears the score")
}

public model(ent, const name[]) {
	server_print("amxx sees %s", name)
}
