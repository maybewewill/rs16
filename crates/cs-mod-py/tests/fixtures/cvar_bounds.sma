// The half of `live_cvars.rs` that is an AMXX plugin. Rebuild with:
// amxxpc cvar_bounds.sma -ocvar_bounds.amxx
#include <amxmodx>

public plugin_init() {
	register_plugin("cvar_bounds", "1.0", "tests")
	new p = create_cvar("amx_limited", "50", FCVAR_NONE, "from pawn", true, 1.0, true, 100.0)
	set_pcvar_num(p, 500)
	new high = get_pcvar_num(p)
	new Float:low, Float:up
	get_pcvar_bounds(p, CvarBound_Lower, low)
	set_pcvar_bounds(p, CvarBound_Upper, true, 10.0)
	new held = get_pcvar_num(p)
	set_pcvar_bounds(p, CvarBound_Upper, false)
	set_pcvar_num(p, 500)
	new text[64]
	formatex(text, charsmax(text), "%d %d %d %d %d", high, floatround(low), held,
		get_pcvar_num(p), get_pcvar_bounds(p, CvarBound_Upper, up))
	register_cvar("amx_result", text)
}
