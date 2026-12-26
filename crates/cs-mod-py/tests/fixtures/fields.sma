// The half of `live_fields.rs` that is an AMXX plugin: the same changes as the one in Python.
// Rebuild with: amxxpc fields.sma -ofields.amxx
#include <amxmodx>
#include <fakemeta>

public plugin_init() {
	register_plugin("fields", "1.0", "tests")
	register_forward(FM_AddToFullPack, "pack", 1)
	register_forward(FM_UpdateClientData, "shown", 1)
}

public pack(es, e, ent, viewer, hostflags, player, set) {
	if (player) {
		set_es(es, ES_RenderMode, 4)
		set_es(es, ES_RenderAmt, 77)
	}
}

public shown(id, weapons, cd) {
	set_cd(cd, CD_FOV, 55.0)
}
