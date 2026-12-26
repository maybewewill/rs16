// The half of `live_echo.rs` that is an AMXX plugin. Rebuild with:
// amxxpc echo.sma -oecho.amxx
#include <amxmodx>
#include <fakemeta>

native lib_play()
native lib_pay()

new sounds, sums

public plugin_init() {
	register_plugin("echo", "1.0", "tests")
	register_forward(FM_EmitSound, "sound")
	register_event("Money", "money", "b")
	set_task(3.0, "end")
}

public sound(ent, channel, const sample[]) {
	if (equal(sample, "own/", 4) && ++sounds < 20000)
		lib_play()
}

public money(id) {
	if (++sums < 20000) {
		lib_pay()
		lib_pay()
	}
}

public end() {
	server_print("amxx %d %d", sounds, sums)
}
