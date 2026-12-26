// The half of `live_map.rs` that is an AMXX plugin. Rebuild with:
// amxxpc map_keys.sma -omap_keys.amxx
#include <amxmodx>
#include <engine>

public plugin_init() {
	register_plugin("map_keys", "1.0", "tests")
}

public pfn_keyvalue(entid) {
	new class[32], key[32], value[64]
	copy_keyvalue(class, charsmax(class), key, charsmax(key), value, charsmax(value))
	if (equal(key, "targetname") || equal(key, "gravity"))
		server_print("amxx sees %s %s", key, value)
}
