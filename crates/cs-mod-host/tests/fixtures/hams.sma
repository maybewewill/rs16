// Checks of what hooks of Ham Sandwich get, change and answer. Rebuild with:
// amxxpc hams.sma -ohams.amxx
#include <amxmodx>
#include <fakemeta>
#include <cstrike>
#include <fun>
#include <hamsandwich>

new g_passed, g_failed, bool:g_after
new g_calls, g_mode, g_gun, g_item, g_trace, g_shot

check(bool:ok, const name[]) {
	if (ok) {
		g_passed++
	} else {
		g_failed++
		server_print("CHECK FAILED: %s", name)
	}
}

bool:fails(const function[]) {
	g_after = false
	callfunc_begin(function)
	callfunc_end()
	return !g_after
}

report(const what[]) {
	server_print("%s: %d passed, %d failed", what, g_passed, g_failed)
	g_passed = g_failed = 0
}

public plugin_init() {
	register_plugin("Hams", "1.0", "tests")
	register_srvcmd("check_hams", "cmd_hams")
	RegisterHam(Ham_EyePosition, "player", "on_eyes")
	RegisterHam(Ham_EyePosition, "player", "on_eyes_post", 1)
	RegisterHam(Ham_BodyTarget, "player", "on_target")
	RegisterHam(Ham_TeamId, "player", "on_team")
	RegisterHam(Ham_TeamId, "player", "on_team_post", 1)
	RegisterHam(Ham_GiveAmmo, "player", "on_ammo")
	RegisterHam(Ham_TraceAttack, "player", "on_trace")
	RegisterHam(Ham_TraceAttack, "player", "on_trace_post", 1)
	RegisterHam(Ham_TakeDamage, "player", "on_damage")
	RegisterHam(Ham_TakeDamage, "player", "on_damage_two")
	RegisterHam(Ham_TakeDamage, "player", "on_damage_post", 1)
	RegisterHam(Ham_Item_GetItemInfo, "weapon_ak47", "on_info")
	RegisterHam(Ham_Item_GetItemInfo, "weapon_ak47", "on_info_post", 1)
}

public on_eyes(id) {
	g_calls++
	if (g_mode == 0)
		return HAM_IGNORED
	SetHamReturnVector(Float:{1.0, 2.0, 3.0})
	return g_mode == 1 ? HAM_OVERRIDE : HAM_SUPERCEDE
}

public on_eyes_post(id) {
	new Float:v[3], Float:o[3], Float:own[3]
	GetHamReturnVector(v)
	GetOrigHamReturnVector(o)
	pev(id, pev_origin, own)
	check(g_mode == 0 ? v[0] == 0.0 : v[2] == 3.0, "GetHamReturnVector")
	check(g_mode == 2 ? o[2] == 0.0 : o[0] == own[0] && o[2] > own[2], "GetOrigHamReturnVector")
	check(GetHamReturnStatus() == (g_mode == 0 ? HAM_IGNORED : g_mode == 1 ? HAM_OVERRIDE : HAM_SUPERCEDE), "GetHamReturnStatus")
}

public on_target(id, Float:from[3]) {
	check(from[1] == 5.0, "a vector for a hook")
	SetHamParamVector(2, Float:{7.0, 8.0, 9.0})
	SetHamReturnVector(from)
	return HAM_SUPERCEDE
}

public on_team(id) {
	if (g_mode == 0)
		return HAM_IGNORED
	SetHamReturnString("ZOMBIE")
	return HAM_OVERRIDE
}

public on_team_post(id) {
	new text[16]
	GetOrigHamReturnString(text, charsmax(text))
	check(bool:equal(text, "TERRORIST"), "GetOrigHamReturnString")
	GetHamReturnString(text, charsmax(text))
	check(bool:equal(text, g_mode ? "ZOMBIE" : ""), "GetHamReturnString")
}

public on_ammo(id, amount, const name[], max) {
	if (equal(name, "762Nato")) {
		SetHamParamString(3, "9mm")
		SetHamParamInteger(2, amount + 1)
	}
}

public on_trace(id, attacker, Float:damage, Float:dir[3], tr, bits) {
	if (g_trace)
		SetHamParamTraceResult(5, g_trace)
	if (g_shot) {
		g_shot = 2
		check(dir[0] != 0.0 || dir[1] != 0.0, "the direction of a shot")
		SetHamParamFloat(3, 1.0)
	}
}

public on_trace_post(id, attacker, Float:damage, Float:dir[3], tr, bits) {
	if (g_trace)
		check(tr == g_trace, "a changed trace")
}

public on_damage(id, inflictor, attacker, Float:damage, bits) {
	if (g_mode == 3) {
		SetHamParamEntity(2, 0)
		SetHamParamEntity2(3, 0)
	}
}

public on_damage_two(id, inflictor, attacker, Float:damage, bits) {
	if (g_mode == 3) {
		check(inflictor == id, "SetHamParamEntity is not shown to hooks")
		check(attacker == 0, "SetHamParamEntity2 is shown to hooks")
	}
}

public on_damage_post(id, inflictor, attacker, Float:damage, bits) {
	if (g_mode == 3)
		check(inflictor == id && attacker == 0, "entities after the function")
}

public on_info(gun, item) {
	if (g_item)
		SetHamParamItemInfo(2, g_item)
}

public on_info_post(gun, item) {
	check(!g_item || item == g_item, "SetHamParamItemInfo")
	SetHamItemInfo(item, Ham_ItemInfo_iMaxClip, 90)
}

public bad_outside() {
	SetHamReturnInteger(1)
	g_after = true
}
public bad_status() {
	GetHamReturnStatus()
	g_after = true
}
public bad_param() {
	SetHamParamInteger(2, 1)
	g_after = true
}
public bad_count() {
	ExecuteHam(Ham_EyePosition, 1)
	g_after = true
}
public bad_item() {
	SetHamItemInfo(0, Ham_ItemInfo_iId, 1)
	g_after = true
}
public bad_freed() {
	GetHamItemInfo(g_item, Ham_ItemInfo_iId)
	g_after = true
}
public bad_member() {
	new item = CreateHamItemInfo()
	GetHamItemInfo(item, HamItemInfo:11)
	g_after = true
}

public cmd_hams() {
	new id = read_argv_int(1)
	new Float:own[3], Float:ofs[3], Float:v[3], text[32]
	pev(id, pev_origin, own)
	pev(id, pev_view_ofs, ofs)

	ExecuteHam(Ham_EyePosition, id, v)
	check(v[0] == own[0] && v[2] == own[2] + ofs[2] && g_calls == 0, "Ham_EyePosition")
	ExecuteHamB(Ham_EyePosition, id, v)
	check(v[2] == own[2] + ofs[2] && g_calls == 1, "an ignored vector")
	g_mode = 1
	ExecuteHamB(Ham_EyePosition, id, v)
	check(v[0] == 1.0 && v[1] == 2.0 && v[2] == 3.0, "SetHamReturnVector")
	g_mode = 2
	ExecuteHamB(Ham_EyePosition, id, v)
	check(v[2] == 3.0, "SetHamReturnVector without the function")
	g_mode = 0
	ExecuteHamB(Ham_BodyTarget, id, Float:{4.0, 5.0, 6.0}, v)
	check(v[1] == 5.0, "Ham_BodyTarget")
	ExecuteHam(Ham_Center, id, v)
	check(floatabs(v[2] - own[2]) < 2.0, "Ham_Center")

	check(ExecuteHamB(Ham_TeamId, id, text, charsmax(text)) == 9 && equal(text, "TERRORIST"), "Ham_TeamId")
	g_mode = 1
	check(ExecuteHamB(Ham_TeamId, id, text, charsmax(text)) == 6 && equal(text, "ZOMBIE"), "SetHamReturnString")
	g_mode = 0

	cs_set_user_bpammo(id, CSW_AK47, 0)
	cs_set_user_bpammo(id, CSW_GLOCK18, 0)
	ExecuteHam(Ham_GiveAmmo, id, 20, "762Nato", 90)
	check(cs_get_user_bpammo(id, CSW_AK47) == 20, "Ham_GiveAmmo")
	ExecuteHamB(Ham_GiveAmmo, id, 20, "762Nato", 90)
	check(cs_get_user_bpammo(id, CSW_AK47) == 20 && cs_get_user_bpammo(id, CSW_GLOCK18) == 21, "SetHamParamString")

	// The head by the trace that a hook puts in the place of the one that was given.
	new given = create_tr2()
	g_trace = create_tr2()
	set_tr2(given, TR_iHitgroup, HIT_LEFTLEG)
	set_tr2(g_trace, TR_iHitgroup, HIT_HEAD)
	ExecuteHamB(Ham_TraceAttack, id, 0, 5.0, Float:{1.0, 0.0, 0.0}, given, DMG_BULLET)
	check(get_ent_data(id, "CBaseMonster", "m_LastHitGroup") == HIT_HEAD, "SetHamParamTraceResult")
	free_tr2(given)
	free_tr2(g_trace)
	g_trace = 0

	g_mode = 3
	set_user_health(id, 100)
	ExecuteHamB(Ham_TakeDamage, id, id, id, 10.0, DMG_GENERIC)
	check(get_user_health(id) == 90, "damage with other entities")
	g_mode = 0

	give_item(id, "weapon_ak47")
	g_gun = get_ent_data_entity(id, "CBasePlayer", "m_pActiveItem")
	g_gun = cs_find_ent_by_owner(-1, "weapon_ak47", id)
	new item = CreateHamItemInfo()
	check(item != 0 && GetHamItemInfo(item, Ham_ItemInfo_iId) == 0, "CreateHamItemInfo")
	ExecuteHam(Ham_Item_GetItemInfo, g_gun, item)
	GetHamItemInfo(item, Ham_ItemInfo_pszName, text, charsmax(text))
	check(GetHamItemInfo(item, Ham_ItemInfo_iId) == CSW_AK47
		&& GetHamItemInfo(item, Ham_ItemInfo_iMaxClip) == 30
		&& GetHamItemInfo(item, Ham_ItemInfo_iMaxAmmo1) == 90
		&& equal(text, "weapon_ak47"), "GetHamItemInfo")
	check(SetHamItemInfo(item, Ham_ItemInfo_pszAmmo1, "Nails") == 5, "SetHamItemInfo of a text")
	check(GetHamItemInfo(item, Ham_ItemInfo_pszAmmo1, text, charsmax(text)) == 5 && equal(text, "Nails"), "a changed text")
	ExecuteHamB(Ham_Item_GetItemInfo, g_gun, item)
	check(GetHamItemInfo(item, Ham_ItemInfo_iMaxClip) == 90, "SetHamItemInfo in a hook")
	g_item = CreateHamItemInfo()
	SetHamItemInfo(item, Ham_ItemInfo_iMaxClip, 1)
	ExecuteHamB(Ham_Item_GetItemInfo, g_gun, item)
	check(GetHamItemInfo(item, Ham_ItemInfo_iMaxClip) == 1
		&& GetHamItemInfo(g_item, Ham_ItemInfo_iMaxClip) == 90
		&& GetHamItemInfo(g_item, Ham_ItemInfo_iId) == CSW_AK47, "another item info")
	FreeHamItemInfo(item)
	FreeHamItemInfo(g_item)
	new Float:speed
	ExecuteHam(Ham_CS_Item_GetMaxSpeed, g_gun, speed)
	check(speed == 221.0, "Ham_CS_Item_GetMaxSpeed")

	check(fails("bad_outside"), "an answer outside of a hook")
	check(fails("bad_status"), "the status outside of a hook")
	check(fails("bad_param"), "a parameter outside of a hook")
	check(fails("bad_count"), "a missing parameter")
	check(fails("bad_item"), "item info 0")
	check(fails("bad_freed"), "a freed item info")
	check(fails("bad_member"), "an unknown member")
	report("hams")
}

