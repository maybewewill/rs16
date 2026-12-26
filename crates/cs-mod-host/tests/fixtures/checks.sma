// Checks of our AMXX host. Rebuild with: amxxpc checks.sma -ochecks.amxx
#include <amxmodx>
#include <amxmisc>
#include <cstrike>
#include <csx>
#include <engine>
#include <fakemeta>
#include <fakemeta_util>
#include <fun>
#include <hamsandwich>

new g_passed, g_failed
new g_thinks, g_commands, g_data, g_packs, g_kills, g_hurt, g_userinfo, g_answers
new g_models, g_sounds, g_deep, bool:g_after
new g_attempts, g_buys, g_internal

check(bool:ok, const name[]) {
	if (ok) {
		g_passed++
	} else {
		g_failed++
		server_print("CHECK FAILED: %s", name)
	}
}

// Whether the function stops before its last line.
bool:fails(const function[]) {
	g_after = false
	callfunc_begin(function)
	callfunc_end()
	return !g_after
}

public too_deep() {
	g_deep++
	callfunc_begin("too_deep")
	callfunc_end()
	return 0
}

public bad_array() {
	new Array:big = ArrayCreate(1024)
	ArrayResize(big, 16777216)
	g_after = true
}

public bad_engfunc() {
	engfunc(EngFunc_WalkMove, 1, 0.0, 1.0, 0)
	g_after = true
}

public bad_player() {
	cs_get_user_money(33)
	g_after = true
}

public bad_c4() {
	cs_get_c4_explode_time(find_ent_by_class(0, "info_target"))
	g_after = true
}

public bad_weapon() {
	new name[8]
	xmod_get_wpnname(xmod_get_maxweapons(), name, charsmax(name))
	g_after = true
}

// `stats_logging` and `statsx` ask for every number below the highest.
public all_weapons() {
	new stats[STATSX_MAX_STATS], hits[MAX_BODYHITS], name[32]
	for (new i = 1; i < xmod_get_maxweapons(); i++) {
		get_user_wstats(1, i, stats, hits)
		xmod_get_wpnname(i, name, charsmax(name))
		xmod_is_melee_wpn(i)
	}
	g_after = true
}

public bad_view() {
	set_view(33, CAMERA_3RDPERSON)
	g_after = true
}

public plugin_precache() {
	precache_model("models/rpgrocket.mdl")
}

public pfn_keyvalue(ent) {
	new class[32], key[32], value[32]
	copy_keyvalue(class, charsmax(class), key, charsmax(key), value, charsmax(value))
	if (!equal(class, "info_target"))
		return PLUGIN_CONTINUE
	if (equal(key, "target") && equal(value, "old"))
		DispatchKeyValue("target", "new")
	return equal(key, "speed") ? PLUGIN_HANDLED : PLUGIN_CONTINUE
}

public CS_OnBuyAttempt(id, item) {
	g_attempts++
	return item == CSI_SCOUT ? PLUGIN_HANDLED : PLUGIN_CONTINUE
}

public CS_OnBuy(id, item) {
	g_buys++
	return item == CSI_VEST ? PLUGIN_HANDLED : PLUGIN_CONTINUE
}

public CS_InternalCommand(id, const command[]) {
	g_internal++
	return equal(command, "hegren") ? PLUGIN_HANDLED : PLUGIN_CONTINUE
}

public cmd_buying() {
	new id = read_argv_int(1)
	check(g_attempts == 3, "CS_OnBuyAttempt")
	check(g_buys == 2, "CS_OnBuy")
	check(g_internal == 2, "CS_InternalCommand")
	check(!user_has_weapon(id, CSW_SCOUT), "a stopped attempt")
	check(get_user_armor(id) == 0, "a stopped purchase")
	check(!user_has_weapon(id, CSW_HEGRENADE), "a stopped internal command")
	check(user_has_weapon(id, CSW_DEAGLE) && cs_get_user_money(id) == 150, "autobuy")
	report("buying")
}

report(const what[]) {
	server_print("%s: %d passed, %d failed", what, g_passed, g_failed)
	g_passed = g_failed = 0
}

public plugin_init() {
	register_plugin("Checks", "1.0", "ReStrike")
	register_cvar("check_cvar", "1")
	register_srvcmd("check_entities", "cmd_entities")
	register_srvcmd("check_player", "cmd_player")
	register_srvcmd("check_buying", "cmd_buying")
	register_srvcmd("check_forwards", "cmd_forwards")
	register_srvcmd("ask", "cmd_ask")
	register_think("my_thing", "on_think")
	register_forward(FM_CmdStart, "on_command")
	register_forward(FM_UpdateClientData, "on_data", 1)
	register_forward(FM_AddToFullPack, "on_pack", 1)
	register_forward(FM_ClientKill, "on_kill")
	register_forward(FM_ClientUserInfoChanged, "on_userinfo")
	register_forward(FM_SetModel, "on_model")
	register_forward(FM_EmitSound, "on_sound")
	RegisterHam(Ham_TakeDamage, "player", "on_hurt")
}

// A dropped weapon keeps the model of its box.
public on_model(ent, const model[]) {
	new class[32]
	pev(ent, pev_classname, class, charsmax(class))
	if (!equal(class, "weaponbox") || !equal(model, "models/w_ak47.mdl"))
		return FMRES_IGNORED
	g_models++
	return FMRES_SUPERCEDE
}

public on_sound(ent, channel, const sample[], Float:volume, Float:attenuation, flags, pitch) {
	if (sample[0] && volume > 0.0 && volume <= 1.0 && attenuation >= 0.0 && pitch > 0)
		g_sounds++
}

public on_think(ent) g_thinks++

public on_command(id, uc, seed) {
	new Float:angles[3]
	get_uc(uc, UC_ViewAngles, angles)
	if (get_uc(uc, UC_Msec) > 0 && angles[2] == 0.0)
		g_commands++
	set_uc(uc, UC_Buttons, get_uc(uc, UC_Buttons) | IN_DUCK)
	return FMRES_HANDLED
}

public on_data(id, sendweapons, cd) {
	new Float:fov
	get_cd(cd, CD_FOV, fov)
	if (fov == 90.0 && get_cd(cd, CD_DeadFlag) == DEAD_NO)
		g_data++
	set_cd(cd, CD_iUser4, 4321)
}

public on_pack(es, e, ent, host, hostflags, player, set) {
	if (player && get_orig_retval() && get_es(es, ES_Number) == ent) {
		g_packs++
		set_es(es, ES_RenderAmt, 77)
	}
}

public on_kill(id) {
	g_kills++
	return g_kills == 1 ? FMRES_SUPERCEDE : FMRES_IGNORED
}

public on_userinfo(id, buffer) {
	new name[32]
	engfunc(EngFunc_InfoKeyValue, buffer, "name", name, charsmax(name))
	if (equal(name, "Renamed"))
		g_userinfo++
}

public on_hurt(id, inflictor, attacker, Float:damage, bits) {
	if (damage == 30.0) {
		g_hurt++
		SetHamParamFloat(4, 10.0)
	}
	return HAM_HANDLED
}

public cmd_ask() {
	new extra[2] = {7, 8}
	query_client_cvar(read_argv_int(1), "cl_updaterate", "on_answer", sizeof(extra), extra)
}

public on_answer(id, const cvar[], const value[], const extra[]) {
	if (id == 1 && equal(cvar, "cl_updaterate") && str_to_num(value) > 0 && extra[1] == 8)
		g_answers++
}

public cmd_entities() {
	new e = engfunc(EngFunc_CreateNamedEntity, engfunc(EngFunc_AllocString, "info_target"))
	check(pev_valid(e) != 0, "CreateNamedEntity")

	new text[32], Float:v[3], Float:f
	set_pev(e, pev_classname, "my_thing")
	pev(e, pev_classname, text, charsmax(text))
	check(bool:equal(text, "my_thing"), "pev_classname")

	new Float:place[3] = {12.0, -34.0, 20.0}
	set_pev(e, pev_origin, place)
	pev(e, pev_origin, v)
	check(v[0] == 12.0 && v[1] == -34.0 && v[2] == 20.0, "pev_origin")
	place[0] = 16.0
	engfunc(EngFunc_SetOrigin, e, place)
	pev(e, pev_origin, v)
	check(v[0] == 16.0, "SetOrigin")

	set_pev(e, pev_health, 55.0)
	pev(e, pev_health, f)
	check(f == 55.0, "pev_health")
	new number = 77
	set_pev(e, pev_iuser1, number)
	check(pev(e, pev_iuser1) == 77, "pev_iuser1")
	set_pev(e, pev_noise1, "doors/doormove1.wav")
	pev(e, pev_noise1, text, charsmax(text))
	check(bool:equal(text, "doors/doormove1.wav"), "pev_noise1")
	set_pev(e, pev_euser1, 1)
	check(pev(e, pev_euser1) == 1, "pev_euser1")
	set_pev(e, pev_controller_1, 200)
	new bytes[4]
	pev(e, pev_controller, bytes)
	check(bytes[1] == 200, "pev_controller")
	set_pev_string(e, pev_netname, engfunc(EngFunc_AllocString, "owner of it"))
	pev(e, pev_netname, text, charsmax(text))
	check(bool:equal(text, "owner of it"), "set_pev_string")
	entity_set_int(e, EV_INT_button, 5)
	check(entity_get_int(e, EV_INT_button) == 5 && pev(e, pev_button) == 5, "EV_INT_button")
	entity_set_float(e, EV_FL_ideal_yaw, 45.0)
	pev(e, pev_ideal_yaw, f)
	check(entity_get_float(e, EV_FL_ideal_yaw) == 45.0 && f == 45.0, "EV_FL_ideal_yaw")
	entity_set_edict(e, EV_ENT_owner, 1)
	check(entity_get_edict(e, EV_ENT_owner) == 1 && pev(e, pev_owner) == 1, "EV_ENT_owner")
	entity_set_edict(e, EV_ENT_owner, 0)
	entity_set_string(e, EV_SZ_message, "words")
	entity_get_string(e, EV_SZ_message, text, charsmax(text))
	check(bool:equal(text, "words"), "EV_SZ_message")
	set_pev(e, pev_solid, SOLID_BBOX)
	check(pev(e, pev_solid) == SOLID_BBOX, "pev_solid")
	engfunc(EngFunc_SetSize, e, Float:{-4.0, -4.0, -4.0}, Float:{4.0, 4.0, 4.0})
	pev(e, pev_size, v)
	check(v[0] == 8.0 && v[2] == 8.0, "SetSize")

	check(engfunc(EngFunc_FindEntityByString, 0, "classname", "my_thing") == e, "FindEntityByString")
	new found = 0
	while ((found = engfunc(EngFunc_FindEntityInSphere, found, place, 10.0)) > 0 && found != e) {}
	check(found == e, "FindEntityInSphere")

	set_kvd(0, KV_ClassName, "my_thing")
	set_kvd(0, KV_KeyName, "target")
	set_kvd(0, KV_Value, "door1")
	set_kvd(0, KV_fHandled, 0)
	dllfunc(DLLFunc_KeyValue, e, 0)
	pev(e, pev_target, text, charsmax(text))
	check(bool:equal(text, "door1"), "DLLFunc_KeyValue")
	DispatchKeyValue(e, "targetname", "thing7")
	pev(e, pev_targetname, text, charsmax(text))
	check(bool:equal(text, "thing7"), "DispatchKeyValue")
	check(find_ent_by_tname(0, "thing7") == e, "find_ent_by_tname")
	check(bool:entity_intersects(e, e), "entity_intersects")

	new Float:above[3]
	above = place
	above[2] += 100.0
	new tr = create_tr2()
	engfunc(EngFunc_TraceLine, above, place, DONT_IGNORE_MONSTERS, 0, tr)
	get_tr2(tr, TR_flFraction, f)
	check(floatabs(f - 0.96) < 0.01, "TraceLine")
	check(get_tr2(tr, TR_pHit) == e, "TR_pHit")
	get_tr2(tr, TR_vecPlaneNormal, v)
	check(v[2] == 1.0, "TR_vecPlaneNormal")
	set_tr2(tr, TR_flFraction, 0.25)
	get_tr2(tr, TR_flFraction, f)
	check(f == 0.25, "set_tr2")
	free_tr2(tr)
	check(trace_hull(place, HULL_HUMAN, e) == 4, "trace_hull")

	angle_vector(Float:{0.0, 90.0, 0.0}, ANGLEVECTOR_FORWARD, v)
	check(floatabs(v[1] - 1.0) < 0.001, "angle_vector")
	vector_to_angle(Float:{0.0, 10.0, 0.0}, v)
	check(v[1] == 90.0, "vector_to_angle")
	check(vector_length(Float:{3.0, 4.0, 0.0}) == 5.0, "vector_length")
	check(vector_distance(Float:{3.0, 4.0, 0.0}, Float:{3.0, 0.0, 0.0}) == 4.0, "vector_distance")

	engfunc(EngFunc_MakeVectors, Float:{0.0, 90.0, 0.0})
	global_get(glb_v_forward, v)
	check(floatabs(v[1] - 1.0) < 0.001, "glb_v_forward")
	global_get(glb_time, f)
	check(floatabs(f - get_gametime()) < 0.01, "glb_time")
	check(global_get(glb_maxClients) == MaxClients, "glb_maxClients")
	global_get(glb_mapname, text, charsmax(text))
	check(bool:equal(text, "de_dust2"), "glb_mapname")
	global_get(glb_pStringBase, engfunc(EngFunc_AllocString, "kept"), text, charsmax(text))
	check(bool:equal(text, "kept"), "glb_pStringBase")

	new kv = create_kvd()
	set_kvd(kv, KV_Value, "abc")
	get_kvd(kv, KV_Value, text, charsmax(text))
	check(bool:equal(text, "abc"), "create_kvd")
	free_kvd(kv)

	new keyed = find_ent_by_tname(0, "keyed")
	pev(keyed, pev_target, text, charsmax(text))
	check(bool:equal(text, "new"), "a value changed in pfn_keyvalue")
	pev(keyed, pev_speed, f)
	check(keyed > 0 && f == 0.0, "a key dropped in pfn_keyvalue")
	check(copy_keyvalue(text, 1, text, 1, text, 1) == 0, "copy_keyvalue outside")

	new gone = create_entity("info_target")
	engfunc(EngFunc_RemoveEntity, gone)
	check(!pev_valid(gone), "RemoveEntity")

	set_pev(e, pev_nextthink, get_gametime() + 0.1)
	new words[16] = "  two words "
	check(trim(words) == 3 && equal(words, "two words"), "trim returns what it removed")
	check(is_module_loaded("Engine") >= 0 && is_module_loaded("Core") == -1, "is_module_loaded")

	server_cmd("check_cvar 5")
	server_exec()
	check(get_cvar_num("check_cvar") == 5, "server_exec sets a cvar at once")

	// Each of these ends with an error, not with the server.
	check(callfunc_begin("too_deep") == 1 && callfunc_end() == 0, "calls without end")
	check(g_deep > 5 && g_deep < 50, "depth of the calls")
	check(fails("bad_array"), "ArrayResize")
	check(fails("bad_engfunc"), "engfunc")
	check(fails("bad_player"), "cs_get_user_money")
	check(fails("bad_c4"), "cs_get_c4_explode_time")
	check(fails("bad_view"), "set_view")

	report("entities")
}

public cmd_player() {
	new id = read_argv_int(1)
	check(bool:is_user_alive(id), "is_user_alive")

	new item = engfunc(EngFunc_CreateNamedEntity, engfunc(EngFunc_AllocString, "weapon_ak47"))
	set_pev(item, pev_spawnflags, pev(item, pev_spawnflags) | SF_NORESPAWN)
	dllfunc(DLLFunc_Spawn, item)
	dllfunc(DLLFunc_Touch, item, id)
	check(bool:user_has_weapon(id, CSW_AK47), "weapon by DLLFunc_Touch")

	new given = fm_give_item(id, "weapon_p228")
	check(given > 0 && bool:user_has_weapon(id, CSW_P228), "fm_give_item")
	given = give_item(id, "weapon_hegrenade")
	check(given > 0 && cs_get_weapon_id(given) == CSW_HEGRENADE, "give_item returns the weapon")
	new before = cs_get_user_bpammo(id, CSW_AK47)
	check(give_item(id, "ammo_762nato") == -1, "give_item of ammo")
	check(cs_get_user_bpammo(id, CSW_AK47) == before + 30, "ammo of give_item")
	check(give_item(id, "nonsense") == 0, "give_item of nonsense")

	cs_set_user_money(id, 5000)
	check(get_pdata_int(id, 115) == 5000, "get_pdata_int money")
	set_pdata_int(id, 115, 1234)
	check(cs_get_user_money(id) == 1234, "set_pdata_int money")
	check(get_pdata_int(id, 114) == _:cs_get_user_team(id), "get_pdata_int team")
	check(get_ent_data(id, "CBasePlayer", "m_iAccount") == 1234, "get_ent_data")

	engclient_cmd(id, "weapon_ak47")
	new weapon = get_pdata_cbase(id, 373)
	check(pev_valid(weapon) == 2, "get_pdata_cbase")
	check(get_pdata_int(weapon, 43, 4) == CSW_AK47, "m_iId")
	check(get_pdata_cbase(weapon, 41, 4) == id, "m_pPlayer")
	check(get_pdata_int(weapon, 51, 4) == 30, "m_iClip")
	set_pdata_int(weapon, 51, 7, 4)
	new clip, ammo
	get_user_ammo(id, CSW_AK47, clip, ammo)
	check(clip == 7, "set m_iClip")
	set_pdata_float(weapon, 46, 2.5, 4)
	check(get_pdata_float(weapon, 46, 4) == 2.5, "m_flNextPrimaryAttack")

	check(get_pdata_ent(id, 98 * 4) == -1, "get_pdata_ent of nobody")
	set_pdata_ent(id, 98 * 4, id)
	check(get_pdata_ent(id, 98 * 4) == id, "set_pdata_ent")

	new name[32]
	cs_set_user_vip(id)
	cs_get_user_model(id, name, charsmax(name))
	check(cs_get_user_vip(id) && equal(name, "vip"), "cs_set_user_vip")
	cs_set_user_vip(id, 0, 0, 0)
	cs_get_user_model(id, name, charsmax(name))
	check(!cs_get_user_vip(id) && equal(name, "vip"), "cs_set_user_vip without the model")
	cs_set_user_vip(id, 0)
	cs_get_user_model(id, name, charsmax(name))
	check(!equal(name, "vip"), "cs_set_user_vip back")

	set_view(id, CAMERA_3RDPERSON)
	new camera = find_ent_by_class(0, "VexdCam")
	check(camera > 0 && entity_get_edict(camera, EV_ENT_owner) == id, "set_view")
	set_view(id, CAMERA_NONE)
	check(find_ent_by_class(0, "VexdCam") == 0, "set_view back")
	set_view(id, CAMERA_3RDPERSON)
	set_view(id, CAMERA_TOPDOWN)

	new Float:v[3], Float:f
	velocity_by_aim(id, 100, v)
	check(floatabs(vector_length(v) - 100.0) < 0.01, "velocity_by_aim")

	set_user_health(id, 100)
	set_pdata_int(id, 112, 0)
	ExecuteHamB(Ham_TakeDamage, id, 0, 0, 30.0, DMG_GENERIC)
	check(g_hurt == 1, "Ham_TakeDamage hook")
	check(get_user_health(id) == 90, "SetHamParamFloat")
	ExecuteHam(Ham_TakeDamage, id, 0, 0, 30.0, DMG_GENERIC)
	check(g_hurt == 1 && get_user_health(id) == 60, "ExecuteHam runs no hooks")

	cs_set_user_submodel(id, 1)
	check(pev(id, pev_body) == 1, "cs_set_user_submodel")
	cs_set_user_plant(id)
	check(get_ent_data(id, "CBasePlayer", "m_bHasC4") == 1, "cs_set_user_plant")
	cs_set_user_plant(id, 0)
	set_user_frags(id, 5)
	cs_set_user_tked(id, 1, 2)
	check(cs_get_user_tked(id) && get_user_frags(id) == 3, "cs_set_user_tked")
	cs_set_user_tked(id, 0, 0)

	set_pev(id, pev_armorvalue, 50.0)
	check(get_user_armor(id) == 50, "pev_armorvalue")
	check(pev(id, pev_health) == get_user_health(id), "pev_health of a player")
	new text[32]
	set_pev(id, pev_viewmodel2, "models/v_awp.mdl")
	pev(id, pev_viewmodel2, text, charsmax(text))
	check(bool:equal(text, "models/v_awp.mdl"), "pev_viewmodel2")
	set_pev(id, pev_takedamage, DAMAGE_NO)
	check(bool:get_user_godmode(id), "pev_takedamage")
	set_pev(id, pev_takedamage, DAMAGE_AIM)
	check(!get_user_godmode(id), "pev_takedamage back")

	set_user_maxspeed(id, 300.0)
	pev(id, pev_maxspeed, f)
	check(f == 300.0, "set_user_maxspeed")
	set_client_listen(id, id, 1)
	check(get_client_listen(id, id) == 1, "set_client_listen")
	new CsInternalModel:model
	cs_set_user_team(1, CS_TEAM_CT, CS_CT_SAS)
	check(cs_get_user_team(1, model) == CS_TEAM_CT && model == CS_CT_SAS, "cs_set_user_team with a model")

	check(!fails("all_weapons"), "every weapon number")
	check(fails("bad_weapon"), "a weapon number too high")
	report("player")
}

public own_forward(number, Float:number_f, const text[], array[3], &by_ref) {
	check(number == 7 && number_f == 1.5, "number parameters of a forward")
	check(bool:equal(text, "words"), "text parameter of a forward")
	check(array[0] == 1 && array[1] == 2 && array[2] == 3, "array parameter of a forward")
	array[1] = 20
	by_ref += 1
	return 5
}

check_own_forward() {
	new handle = CreateMultiForward("own_forward", ET_STOP, FP_CELL, FP_FLOAT, FP_STRING, FP_ARRAY, FP_VAL_BYREF)
	new array[3] = {1, 2, 3}, by_ref = 10, result
	check(handle > 0, "CreateMultiForward")
	check(bool:ExecuteForward(handle, result, 7, 1.5, "words", PrepareArray(array, 3, 1), by_ref), "ExecuteForward")
	check(result == 5, "result of a forward")
	check(array[0] == 1 && array[1] == 20 && array[2] == 3, "array copied back from a forward")
	check(by_ref == 11, "FP_VAL_BYREF")
	DestroyForward(handle)
}

public cmd_forwards() {
	check_own_forward()
	new Float:angles[3], Float:place[3], Float:eyes[3], camera = find_ent_by_class(0, "VexdCam")
	pev(camera, pev_angles, angles)
	pev(camera, pev_origin, place)
	pev(1, pev_origin, eyes)
	check(angles[0] == 90.0 && place[2] > eyes[2] + 500.0, "the camera follows")
	check(g_thinks == 1, "register_think")
	check(g_commands > 5, "FM_CmdStart")
	check(g_data > 5, "FM_UpdateClientData")
	check(g_packs > 5, "FM_AddToFullPack")
	check(g_kills == 2, "FM_ClientKill")
	check(g_userinfo == 1, "FM_ClientUserInfoChanged")
	check(g_models == 1, "FM_SetModel")
	// The box of the AK-47; the one of the pistol that the deagle replaced has its own model.
	new model[32], box, plain
	while ((box = find_ent_by_class(box, "weaponbox"))) {
		pev(box, pev_model, model, charsmax(model))
		plain += equal(model, "models/w_weaponbox.mdl") ? 1 : 0
	}
	check(plain == 1, "FM_SetModel superceded")
	check(g_sounds > 0, "FM_EmitSound")
	check(g_answers == 1, "query_client_cvar")
	report("forwards")
}
