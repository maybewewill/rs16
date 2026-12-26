// Checks of cstrike.inc: bombs, hostages, armouries, weapon boxes, zoom and names. Rebuild with:
// amxxpc strike.sma -ostrike.amxx
#include <amxmodx>
#include <engine>
#include <fakemeta>
#include <cstrike>
#include <fun>
#include <hamsandwich>

new g_passed, g_failed, bool:g_after
new g_bad, g_fov, g_fovs, g_cost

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

public plugin_init() {
	register_plugin("Strike", "1.0", "tests")
	register_srvcmd("check_strike", "cmd_strike")
	register_srvcmd("check_names", "cmd_names")
	register_srvcmd("check_zoom", "cmd_zoom")
	register_srvcmd("check_switched", "cmd_switched")
	register_srvcmd("check_free", "cmd_free")
	register_srvcmd("check_spawned", "cmd_spawned")
	register_message(get_user_msgid("SetFOV"), "on_fov")
}

report(const what[]) {
	server_print("%s: %d passed, %d failed", what, g_passed, g_failed)
	g_passed = g_failed = 0
}

public on_fov() {
	g_fov = get_msg_arg_int(1)
	g_cost = cs_get_weapon_info(CSW_AWP, CS_WEAPONINFO_COST)
	g_fovs++
}

public bad_c4() {
	cs_get_c4_defusing(g_bad)
	g_after = true
}
public bad_hostage() {
	cs_get_hostage_id(g_bad)
	g_after = true
}
public bad_armoury() {
	cs_get_armoury_type(g_bad)
	g_after = true
}
public bad_armoury_item() {
	cs_set_armoury_type(find_ent_by_class(-1, "armoury_entity"), CSW_KNIFE)
	g_after = true
}
public bad_box() {
	cs_get_weaponbox_item(g_bad)
	g_after = true
}
public bad_player() {
	cs_get_hostage_id(1)
	g_after = true
}
public bad_weapon() {
	cs_get_weapon_info(31, CS_WEAPONINFO_COST)
	g_after = true
}
public bad_info() {
	cs_get_weapon_info(CSW_AK47, CsWeaponInfo:6)
	g_after = true
}
public bad_zoom() {
	cs_set_user_zoom(1, 5, 0)
	g_after = true
}
public bad_item() {
	new name[8]
	cs_get_item_alias(38, name, charsmax(name))
	g_after = true
}

public cmd_strike() {
	new const id = 1
	g_bad = find_ent_by_class(-1, "info_target")

	// It has members from the start, and keeps them when it is spawned.
	new grenade = create_entity("grenade")
	check(!cs_get_c4_defusing(grenade), "a new bomb is not being defused")
	cs_set_c4_defusing(grenade, true)
	check(cs_get_c4_defusing(grenade), "cs_set_c4_defusing")
	check(get_ent_data(grenade, "CGrenade", "m_bStartDefuse") == 1, "the bomb of the game")
	DispatchSpawn(grenade)
	check(cs_get_c4_defusing(grenade), "a member set before the spawn")
	cs_set_c4_defusing(grenade, false)
	check(!cs_get_c4_defusing(grenade), "cs_set_c4_defusing of a spawned bomb")
	remove_entity(grenade)
	check(fails("bad_c4"), "cs_get_c4_defusing of another entity")

	new hostage = find_ent_by_class(-1, "hostage_entity")
	check(hostage > 0, "a hostage")
	check(cs_get_hostage_id(hostage) == get_ent_data(hostage, "CHostage", "m_iHostageIndex"), "cs_get_hostage_id")
	check(cs_get_hostage_foll(hostage) == 0, "a hostage alone")
	cs_set_hostage_foll(hostage, id)
	check(cs_get_hostage_foll(hostage) == id, "cs_set_hostage_foll")
	check(get_ent_data_entity(hostage, "CBaseMonster", "m_hTargetEnt") == id, "the leader of the game")
	cs_set_hostage_foll(hostage)
	check(cs_get_hostage_foll(hostage) == 0, "cs_set_hostage_foll 0")
	cs_set_hostage_lastuse(hostage, 12.5)
	cs_set_hostage_nextuse(hostage, 14.5)
	check(cs_get_hostage_lastuse(hostage) == 12.5, "cs_get_hostage_lastuse")
	check(cs_get_hostage_nextuse(hostage) == 14.5, "cs_get_hostage_nextuse")
	check(fails("bad_hostage"), "cs_get_hostage_id of another entity")
	check(fails("bad_player"), "cs_get_hostage_id of a player")

	new armoury = find_ent_by_class(-1, "armoury_entity"), count
	check(cs_get_armoury_type(armoury, count) == CSW_AK47 && count == 2, "cs_get_armoury_type")
	cs_set_armoury_type(armoury, CSW_AWP)
	check(cs_get_armoury_type(armoury, count) == CSW_AWP && count == 2, "cs_set_armoury_type")
	cs_set_armoury_type(armoury, CSW_FLASHBANG, 0)
	check(cs_get_armoury_type(armoury, count) == CSW_FLASHBANG && count == 0, "an empty armoury")
	check(pev(armoury, pev_effects) & EF_NODRAW != 0, "an empty armoury is hidden")
	cs_set_armoury_type(armoury, CSW_M4A1, 3)
	check(get_ent_data(armoury, "CArmoury", "m_iInitialCount") == 3, "the count of a new round")
	check(pev(armoury, pev_effects) & EF_NODRAW == 0, "a full armoury is seen")
	check(fails("bad_armoury"), "cs_get_armoury_type of another entity")
	check(fails("bad_armoury_item"), "a knife in an armoury")
	strip_user_weapons(id)
	set_pev(id, pev_flags, pev(id, pev_flags) | FL_ONGROUND)
	dllfunc(DLLFunc_Touch, armoury, id)
	check(bool:user_has_weapon(id, CSW_M4A1), "the armoury gives its new type")

	engclient_cmd(id, "drop", "weapon_m4a1")
	new box = find_ent_by_class(-1, "weaponbox")
	check(box > 0, "a weapon box")
	new item = cs_get_weaponbox_item(box)
	new name[32]
	check(item > 0 && pev_valid(item) == 2 && is_valid_ent(item), "cs_get_weaponbox_item")
	check(cs_get_weapon_id(item) == CSW_M4A1, "the id of a packed weapon")
	pev(item, pev_classname, name, charsmax(name))
	check(bool:equal(name, "weapon_m4a1"), "the class of a packed weapon")
	check(pev(item, pev_owner) == box, "the owner of a packed weapon")
	check(get_ent_data(item, "CBasePlayerItem", "m_iId") == CSW_M4A1, "m_iId of a packed weapon")
	check(get_ent_data_entity(item, "CBasePlayerItem", "m_pPlayer") == -1, "nobody carries it")
	cs_set_weapon_ammo(item, 7)
	check(cs_get_weapon_ammo(item) == 7, "cs_set_weapon_ammo of a packed weapon")
	check(get_pdata_int(item, 51, 4) == 7, "m_iClip of a packed weapon")
	check(fails("bad_box"), "cs_get_weaponbox_item of another entity")
	set_pev(box, pev_flags, pev(box, pev_flags) | FL_ONGROUND)
	dllfunc(DLLFunc_Touch, box, id)
	new clip, ammo
	get_user_ammo(id, CSW_M4A1, clip, ammo)
	check(clip == 7, "the weapon is taken with its clip")
	check(!pev_valid(item), "a taken weapon has another number")

	check(cs_get_user_driving(id) == 0, "nobody drives")
	new car = create_entity("func_vehicle")
	DispatchSpawn(car)
	dllfunc(DLLFunc_Use, car, id)
	check(cs_get_user_driving(id) == 2, "cs_get_user_driving")
	remove_entity(car)
	set_ent_data(id, "CBasePlayer", "m_iTrain", 0)
	set_ent_data(id, "CBasePlayer", "m_iClientHideHUD", 0)
	check(cs_get_user_stationary(id) == 0, "no gun is used")
	set_ent_data(id, "CBasePlayer", "m_iClientHideHUD", 1)
	check(cs_get_user_stationary(id) == 1, "cs_get_user_stationary")
	report("strike")
}

public cmd_names() {
	new name[32], other[32], CsWeaponClassType:class
	check(cs_get_item_id("weapon_ak47", class) == CSI_AK47 && class == CS_WEAPONCLASS_RIFLE, "cs_get_item_id")
	check(cs_get_item_id("smg") == CSI_MP5NAVY, "the other alias")
	check(cs_get_item_id("item_thighpack") == CSI_DEFUSER, "an item class")
	check(cs_get_item_id("Ak47") == CSI_NONE, "names are case sensitive")
	check(cs_get_item_alias(CSI_FIVESEVEN, name, charsmax(name), other, charsmax(other)), "cs_get_item_alias")
	check(bool:equal(name, "fn57") && bool:equal(other, "fiveseven"), "both aliases")
	check(!cs_get_item_alias(CSI_KNIFE, name, charsmax(name)) && !name[0], "the knife has no alias")
	check(fails("bad_item"), "cs_get_item_alias of no item")
	check(cs_get_translated_item_alias("mp5", name, charsmax(name)) && equal(name, "weapon_mp5navy"), "mp5")
	check(cs_get_translated_item_alias("magnum", name, charsmax(name)) && equal(name, "weapon_awp"), "magnum")
	check(cs_get_translated_item_alias("sgren", name, charsmax(name)) && equal(name, "weapon_smokegrenade"), "sgren")
	check(cs_get_translated_item_alias("vest", name, charsmax(name)) && equal(name, "item_kevlar"), "vest")
	check(!cs_get_translated_item_alias("nothing", name, charsmax(name)) && equal(name, "nothing"), "no alias")

	check(cs_get_weapon_info(CSW_AK47, CS_WEAPONINFO_COST) == 2500, "the cost")
	check(cs_get_weapon_info(CSW_AK47, CS_WEAPONINFO_CLIP_COST) == 80, "the cost of a clip")
	check(cs_get_weapon_info(CSW_AWP, CS_WEAPONINFO_BUY_CLIP_SIZE) == 10, "a bought clip")
	check(cs_get_weapon_info(CSW_P90, CS_WEAPONINFO_GUN_CLIP_SIZE) == 50, "the clip")
	check(cs_get_weapon_info(CSW_M249, CS_WEAPONINFO_MAX_ROUNDS) == 200, "the most rounds")
	check(cs_get_weapon_info(CSW_AK47, CS_WEAPONINFO_AMMO_TYPE) == 2, "the ammo type")
	check(fails("bad_weapon"), "cs_get_weapon_info of no weapon")
	check(fails("bad_info"), "cs_get_weapon_info of nothing")
	report("names")
}

// The zoom is held; the commands after this one look at what the game and the client got.
public cmd_zoom() {
	new const id = 1
	strip_user_weapons(id)
	give_item(id, "weapon_knife")
	give_item(id, "weapon_scout")
	engclient_cmd(id, "weapon_scout")
	cs_set_user_zoom(id, CS_SET_SECOND_ZOOM, 1)
	check(get_ent_data(id, "CBasePlayer", "m_iFOV") == 15, "the second zoom of the scout")
	cs_set_user_zoom(id, CS_SET_AUGSG552_ZOOM, 1)
	check(get_ent_data(id, "CBasePlayer", "m_iFOV") == 55, "the zoom of the AUG")
	cs_set_user_zoom(id, CS_SET_FIRST_ZOOM, 0)
	check(cs_get_user_zoom(id) == CS_SET_FIRST_ZOOM, "cs_set_user_zoom")
	check(fails("bad_zoom"), "cs_set_user_zoom of no type")
	cs_set_user_zoom(id, CS_SET_FIRST_ZOOM, 0)
	g_fov = g_fovs = 0
	report("zoom")
}

public cmd_switched() {
	new const id = 1
	check(g_fovs == 1 && g_fov == 40, "the client is told the zoom")
	check(g_cost == 4750, "cs_get_weapon_info in a message hook")
	engclient_cmd(id, "weapon_knife")
	check(get_user_weapon(id) == CSW_KNIFE, "another weapon")
	set_ent_data(id, "CBasePlayer", "m_iFOV", 90)
	g_fov = g_fovs = 0
	report("switched")
}

public cmd_free() {
	new const id = 1
	check(g_fovs == 0, "the client keeps the zoom")
	check(get_ent_data(id, "CBasePlayer", "m_iFOV") == 40, "the game keeps the zoom")
	cs_set_user_zoom(id, CS_RESET_ZOOM, 0)
	check(get_ent_data(id, "CBasePlayer", "m_iFOV") == 90, "CS_RESET_ZOOM")
	cs_set_user_zoom(id, CS_SET_FIRST_ZOOM, 0)

	check(cs_get_no_knives() == 0, "knives at first")
	cs_set_no_knives(1)
	check(cs_get_no_knives() == 1, "cs_set_no_knives")
	user_silentkill(id)
	cs_user_spawn(id)
	check(!user_has_weapon(id, CSW_KNIFE), "no knife after a spawn")
	check(bool:user_has_weapon(id, CSW_GLOCK18), "a pistol after a spawn")
	give_item(id, "weapon_knife")
	check(bool:user_has_weapon(id, CSW_KNIFE), "a knife can still be given")
	cs_set_no_knives()
	user_silentkill(id)
	cs_user_spawn(id)
	check(bool:user_has_weapon(id, CSW_KNIFE), "knives again")
	report("free")
}

public cmd_spawned() {
	new const id = 1
	set_ent_data(id, "CBasePlayer", "m_iFOV", 90)
	check(get_ent_data(id, "CBasePlayer", "m_iFOV") == 90, "a new life has its own zoom")
	g_fovs = 0
	report("spawned")
}
