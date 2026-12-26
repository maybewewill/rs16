// Checks of private data, the rules, models and info strings. Rebuild with:
// amxxpc members.sma -omembers.amxx
#include <amxmodx>
#include <fakemeta>
#include <cstrike>
#include <fun>
#include <hamsandwich>

new g_passed, g_failed, bool:g_after
new g_inside, g_thing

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

public plugin_precache() precache_model("models/check.mdl")

public plugin_init() {
	register_plugin("Members", "1.0", "tests")
	register_srvcmd("check_members", "cmd_members")
	register_srvcmd("check_rules", "cmd_rules")
	register_srvcmd("check_models", "cmd_models")
	RegisterHam(Ham_Player_PreThink, "player", "on_think")
}

report(const what[]) {
	server_print("%s: %d passed, %d failed", what, g_passed, g_failed)
	g_passed = g_failed = 0
}

// The members can be read and changed while the game itself is at work.
public on_think(id) {
	if (g_inside || !is_user_alive(id))
		return
	set_pdata_int(id, 193, 1 << 16)
	set_ent_data(id, "CBasePlayer", "m_iTeamKills", 9)
	set_gamerules_int("CHalfLifeMultiplay", "m_iHostagesTouched", 3)
	if (get_ent_data(id, "CBasePlayer", "m_iTeamKills") == 9
		&& get_gamerules_int("CHalfLifeMultiplay", "m_iHostagesTouched") == 3
		&& get_pdata_int(id, 193) == (1 << 16))
		g_inside++
}

public bad_class() {
	get_ent_data(1, "CBaseEntity", "m_iTeam")
	g_after = true
}
public bad_kind() {
	get_ent_data(1, "CBaseMonster", "m_flNextAttack")
	g_after = true
}
public bad_element() {
	get_ent_data(1, "CBasePlayer", "m_rgAmmo", 32)
	g_after = true
}
public bad_single() {
	get_ent_data(1, "CBasePlayer", "m_iTeam", 1)
	g_after = true
}
public bad_offset() {
	get_pdata_int(1, 90000)
	g_after = true
}
public bad_holder() {
	get_pdata_ehandle(1, 114 * 4)
	g_after = true
}
public bad_team_name() {
	set_ent_data_string(1, "CBasePlayer", "m_szTeamName", "X")
	g_after = true
}
public bad_rules_text() {
	new text[8]
	get_gamerules_string("CHalfLifeMultiplay", "m_iNumCT", text, charsmax(text))
	g_after = true
}
public bad_controller() {
	set_controller(g_thing, 4, 0.0)
	g_after = true
}
public bad_model() {
	lookup_sequence(1, "idle")
	g_after = true
}

public cmd_members() {
	new id = read_argv_int(1)
	new FieldType:type, size, bool:unsigned
	check(find_ent_data_info("CBasePlayer", "m_iTeam", type, size, unsigned) == 114 * 4
		&& type == FIELD_INTEGER && size == 0 && !unsigned, "find_ent_data_info")
	check(find_ent_data_info("CBasePlayerWeapon", "m_usFireFamas", type, size, unsigned) == 310
		&& type == FIELD_SHORT && unsigned, "find_ent_data_info unsigned")
	check(get_ent_data_size("CBasePlayer", "m_rgAmmo") == 32, "get_ent_data_size")

	// Four bools in one number, as many plugins read and write them.
	cs_set_user_nvg(id, 1)
	check(get_pdata_int(id, 129) == 1, "m_bHasNightVision in a number")
	set_pdata_int(id, 129, 1 | (1 << 8))
	check(get_ent_data(id, "CBasePlayer", "m_bNightVisionOn") == 1, "m_bNightVisionOn in a number")
	check(bool:get_pdata_bool(id, 517) && get_pdata_byte(id, 517) == 1, "get_pdata_byte")
	set_pdata_int(id, 129, 0)
	check(!cs_get_user_nvg(id), "set_pdata_int of two bools")
	set_ent_data(id, "CBasePlayer", "m_bHasDefuser", 77)
	check(get_pdata_int(id, 193) == (1 << 16), "m_bHasDefuser in a number")
	check(get_pdata_int(id, 235) == get_ent_data(id, "CBasePlayer", "m_signals"), "m_signals")

	set_pdata_int(id, 365, 0x12345)
	check(get_pdata_short(id, 365 * 4) == 0x2345, "get_pdata_short")
	set_pdata_short(id, 365 * 4, -2)
	check(get_ent_data(id, "CBasePlayer", "m_iNumSpawns") == 0x1FFFE
		&& get_pdata_short(id, 365 * 4) == -2, "set_pdata_short")
	set_pdata_byte(id, 365 * 4 + 2, 0)
	check(get_pdata_int(id, 365) == 0xFFFE, "set_pdata_byte")
	set_pdata_int(id, 365, 1)

	new Float:v[3]
	set_ent_data_vector(id, "CBasePlayer", "m_vBlastVector", Float:{1.0, -2.5, 3.0})
	get_pdata_vector(id, 776, v)
	check(v[0] == 1.0 && v[1] == -2.5 && v[2] == 3.0, "get_pdata_vector")
	set_pdata_vector(id, 776, Float:{4.0, 5.0, 6.0})
	get_ent_data_vector(id, "CBasePlayer", "m_vBlastVector", v)
	check(v[0] == 4.0 && v[1] == 5.0 && v[2] == 6.0, "get_ent_data_vector")
	check(get_pdata_float(id, 195) == 5.0, "one number of a vector")

	check(get_pdata_ehandle(id, 392) == -1, "get_pdata_ehandle of nobody")
	set_pdata_ehandle(id, 392, id)
	check(get_pdata_ehandle(id, 392) == id, "set_pdata_ehandle")
	set_ent_data_entity(id, "CBasePlayer", "m_hObserverTarget", -1)
	check(get_ent_data_entity(id, "CBasePlayer", "m_hObserverTarget") == -1, "an entity member emptied")

	new text[40]
	engclient_cmd(id, "weapon_knife")
	set_pdata_string(id, 492 * 4, "grenade", -1, 5 * 4)
	get_ent_data_string(id, "CBasePlayer", "m_szAnimExtention", text, charsmax(text))
	check(bool:equal(text, "grenade"), "set_pdata_string")
	check(set_ent_data_string(id, "CBasePlayer", "m_szAnimExtention", "knife") == 5, "set_ent_data_string")
	get_pdata_string(id, 492 * 4, text, charsmax(text), 0, 5 * 4)
	check(bool:equal(text, "knife"), "get_pdata_string")
	get_ent_data_string(id, "CBasePlayer", "m_szTeamName", text, charsmax(text))
	check(bool:equal(text, "TERRORIST"), "m_szTeamName")

	new serial = pev_serial(id)
	check(serial == pev_serial(id), "pev_serial")
	new e = engfunc(EngFunc_CreateNamedEntity, engfunc(EngFunc_AllocString, "info_target"))
	new first = pev_serial(e)
	engfunc(EngFunc_RemoveEntity, e)
	new other = engfunc(EngFunc_CreateNamedEntity, engfunc(EngFunc_AllocString, "info_target"))
	check(other != e || pev_serial(other) != first, "a serial number of a new entity")

	copy_infokey_buffer(engfunc(EngFunc_GetInfoKeyBuffer, id), text, charsmax(text))
	new all[256]
	copy_infokey_buffer(engfunc(EngFunc_GetInfoKeyBuffer, id), all, charsmax(all))
	check(text[0] == '\' && contain(all, "\name\Checker") >= 0, "copy_infokey_buffer")
	copy_infokey_buffer(engfunc(EngFunc_GetInfoKeyBuffer, 0), all, charsmax(all))
	check(contain(all, "\*gamedir\") == 0 && contain(all, "\colour\red") > 0, "the server's info")
	engfunc(EngFunc_InfoKeyValue, engfunc(EngFunc_GetInfoKeyBuffer, 0), "colour", text, charsmax(text))
	check(bool:equal(text, "red"), "a key of the server's info")

	check(fails("bad_class"), "a member of another class")
	check(fails("bad_kind"), "a float read as a number")
	check(fails("bad_element"), "an element outside")
	check(fails("bad_single"), "an element of a single member")
	check(fails("bad_offset"), "an unknown offset")
	check(fails("bad_holder"), "a number read as an entity")
	check(fails("bad_team_name"), "a member that cannot be written")
	report("members")
}

public cmd_rules() {
	new rules[] = "CHalfLifeMultiplay"
	new FieldType:type, size, bool:unsigned
	check(find_gamerules_info(rules, "m_iMapVotes", type, size, unsigned) == 216
		&& type == FIELD_INTEGER && size == 100, "find_gamerules_info")
	check(get_gamerules_size(rules, "VIPQueue") == 5, "get_gamerules_size")
	check(get_gamerules_int(rules, "m_iNumTerrorist") == 1, "m_iNumTerrorist")
	set_gamerules_int(rules, "m_iNumCTWins", 7)
	check(get_gamerules_int(rules, "m_iNumCTWins") == 7, "m_iNumCTWins")
	set_gamerules_int(rules, "m_iNumCTWins", 0x18000)
	check(get_gamerules_int(rules, "m_iNumCTWins") == -32768, "a short keeps 16 bits")
	set_gamerules_int(rules, "m_iNumCTWins", 0)
	set_gamerules_int(rules, "m_iLoserBonus", 2900)
	check(get_gamerules_int(rules, "m_iLoserBonus") == 2900, "m_iLoserBonus")
	set_gamerules_float(rules, "m_flBombRadius", 750.0)
	check(get_gamerules_float(rules, "m_flBombRadius") == 750.0, "m_flBombRadius")
	check(get_gamerules_entity(rules, "m_pVIP") == -1, "no VIP")
	set_gamerules_entity(rules, "VIPQueue", 1, 2)
	check(get_gamerules_entity(rules, "VIPQueue", 2) == 1, "VIPQueue")
	set_gamerules_entity(rules, "VIPQueue", -1, 2)
	check(get_gamerules_entity(rules, "VIPQueue", 2) == -1, "VIPQueue emptied")
	new frozen = get_gamerules_int("CGameRules", "m_bFreezePeriod")
	set_gamerules_int("CGameRules", "m_bFreezePeriod", !frozen)
	check(get_gamerules_int("CGameRules", "m_bFreezePeriod") == (frozen ? 0 : 1), "m_bFreezePeriod")
	check(g_inside == 1, "members inside a hook of the game")
	check(fails("bad_rules_text"), "a number read as text")
	report("rules")
}

public cmd_models() {
	g_thing = engfunc(EngFunc_CreateNamedEntity, engfunc(EngFunc_AllocString, "info_target"))
	engfunc(EngFunc_SetModel, g_thing, "models/check.mdl")
	new Float:rate, bool:loops, Float:speed
	check(lookup_sequence(g_thing, "WALK", rate, loops, speed) == 1, "lookup_sequence")
	check(rate == 256.0 * 30.0 / 10.0 && loops && speed == 5.0 * 30.0 / 10.0, "the walk")
	check(lookup_sequence(g_thing, "idle", rate, loops, speed) == 0 && !loops && speed == 0.0, "idle")
	check(lookup_sequence(g_thing, "fly") == -1, "no such sequence")

	new Float:now = set_controller(g_thing, 0, 10.0)
	check(floatabs(now - 10.0) < 0.5, "set_controller")
	check(pev(g_thing, pev_controller_0) == 155, "pev_controller_0")
	check(set_controller(g_thing, 1, 3.0) == 3.0, "a controller the model does not have")

	new Float:mins[3], Float:maxs[3]
	check(GetModelBoundingBox(g_thing, mins, maxs) == 1 && mins[0] == -16.0 && maxs[2] == 72.0, "the model's box")
	GetModelBoundingBox(g_thing, mins, maxs, 1)
	check(mins[0] == -21.0 && maxs[2] == 26.0, "the box of a sequence")
	GetModelBoundingBox(g_thing, mins, maxs, Model_CurrentSequence)
	check(mins[0] == -11.0 && maxs[2] == 16.0, "the box of the current sequence")
	check(fails("bad_controller"), "controller 4")
	check(fails("bad_model"), "an entity without a studio model")
	report("models")
}
