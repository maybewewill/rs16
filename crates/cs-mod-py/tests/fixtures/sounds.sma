// The half of `live_sounds.rs` that is an AMXX plugin. Rebuild with:
// amxxpc sounds.sma -osounds.amxx
#include <amxmodx>
#include <fakemeta>

public plugin_init() {
	register_plugin("sounds", "1.0", "tests")
	register_forward(FM_EmitSound, "sound")
}

public sound(ent, channel, const sample[], Float:volume, Float:attenuation, flags, pitch) {
	if (equal(sample, "own/", 4))
		server_print("amxx %d %d %s %.2f %.2f %d", ent, channel, sample, volume, attenuation, pitch)
}
