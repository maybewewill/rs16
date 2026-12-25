// The half of `live_order.rs` that is an AMXX plugin. Rebuild with:
// amxxpc shared_state.sma -oshared_state.amxx
#include <amxmodx>
#include <fakemeta>

public plugin_init() {
	register_plugin("shared_state", "1.0", "tests")
	set_task(0.3, "make")
	set_task(1.2, "look")
}

public make() {
	new e = engfunc(EngFunc_CreateNamedEntity, engfunc(EngFunc_AllocString, "info_target"))
	set_pev(e, pev_targetname, "from_amxx")
	set_pev(e, pev_iuser1, 11)
	set_pev(e, pev_vuser1, Float:{1.0, 2.0, 3.0})
	set_pev(e, pev_euser1, e)
}

public look() {
	new e = engfunc(EngFunc_FindEntityByString, -1, "targetname", "from_python")
	set_pev(e, pev_iuser2, pev(e, pev_iuser1) + 1)
}
