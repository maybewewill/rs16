// The half of `live_acts.rs` that is an AMXX plugin. Rebuild with:
// amxxpc acts.sma -oacts.amxx
#include <amxmodx>
#include <engine>
#include <fakemeta>

public plugin_init() {
	register_plugin("acts", "1.0", "tests")
	set_task(2.0, "look")
}

public look() {
	new Float:pool[3] = {0.0, 910.0, 32.0}, Float:wall[3] = {510.0, 0.0, 100.0}, Float:air[3] = {0.0, 0.0, 50.0}
	log_amx("contents %d %d %d %d", point_contents(pool), point_contents(wall), point_contents(air),
		engfunc(EngFunc_PointContents, pool))
	new Float:front[3] = {100.0, 0.0, 117.0}, Float:back[3] = {-100.0, 0.0, 117.0}
	entity_set_origin(1, Float:{0.0, 0.0, 100.0})
	entity_set_vector(1, EV_VEC_v_angle, Float:{0.0, 0.0, 0.0})
	entity_set_vector(1, EV_VEC_angles, Float:{0.0, 0.0, 0.0})
	log_amx("cone %d %d", is_in_viewcone(1, front), is_in_viewcone(1, back))
	new crate = create_entity("info_target")
	entity_set_origin(crate, front)
	new near = is_visible(1, crate)
	front[0] = 900.0
	entity_set_origin(crate, front)
	log_amx("visible %d %d", near, is_visible(1, crate))
}
