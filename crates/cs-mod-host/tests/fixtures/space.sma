// Checks of traces, voices, hit zones, statistics, data files and late formatting. Rebuild with:
// amxxpc space.sma -ospace.amxx
#include <amxmodx>
#include <engine>
#include <fakemeta>
#include <fun>
#include <csx>
#include <gameconfig>
#include <hamsandwich>

new g_passed, g_failed, bool:g_after
new GameConfig:g_config, g_text[64]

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

public plugin_natives() {
	register_native("space_format", "native_format")
	register_native("space_own_format", "native_own_format")
	register_native("space_bad_format", "native_bad_format")
	register_native("space_direct", "native_direct", 1)
}
native space_format(id, const text[], any:...)
native space_own_format(id, any:...)
native space_bad_format(id)
native space_direct(id)

public native_format() return vdformat(g_text, charsmax(g_text), 2, 3)
public native_own_format() return vdformat(g_text, charsmax(g_text), 0, 2, "<%d-%s>")
public native_bad_format() return vdformat(g_text, charsmax(g_text), 7, 1)
public native_direct(id) return vdformat(g_text, charsmax(g_text), 1, 1)

public plugin_init() {
	register_plugin("Space", "1.0", "tests")
	register_srvcmd("check_space", "cmd_space")
	register_srvcmd("check_config", "cmd_config")
	register_srvcmd("check_arm", "cmd_arm")
	register_srvcmd("check_stats", "cmd_stats")
}

report(const what[]) {
	server_print("%s: %d passed, %d failed", what, g_passed, g_failed)
	g_passed = g_failed = 0
}

public bad_edict() {
	get_global_edict2(GL_mapname)
	g_after = true
}
public bad_speaker() {
	set_speak(2, SPEAK_MUTED)
	g_after = true
}
public bad_zones() {
	get_user_hitzones(1, 2)
	g_after = true
}
public bad_config() {
	LoadGameConfigFile("nothing.games")
	g_after = true
}
public bad_handle() {
	GameConfGetOffset(GameConfig:77, "one")
	g_after = true
}

public cmd_space() {
	new const id = 1
	new Float:start[3], Float:angles[3], Float:hit[2], Float:near, Float:low, Float:high
	// The player is a box 32 wide and 72 high; the lines go along +X at it.
	new Float:origin[3]
	pev(id, pev_origin, origin)
	start = origin
	start[0] -= 200.0
	check(trace_forward(start, angles, 20.0, -1, hit[0], hit[1], near, low, high) == 1, "trace_forward")
	check(floatabs(near - 184.0) < 1.0, "the nearest thing")
	check(floatabs(hit[0] - (origin[0] - 16.0)) < 1.0, "where it is")
	if (low > 1.0 || high < 71.0) {
		server_print("from %f to %f", low, high)
	}
	check(low <= 1.0 && high >= 71.0, "how high it goes")
	trace_forward(start, angles, 20.0, id, hit[0], hit[1], near, low, high)
	check(near > 200.0, "an entity to ignore")

	new Float:end[3], Float:at[3]
	end = origin
	end[0] += 10.0
	check(trace_line(0, start, end, at) == id && get_global_edict2(GL_trace_ent) == id, "GL_trace_ent")
	check(get_global_edict(GL_trace_ent) == id, "get_global_edict")
	check(fails("bad_edict"), "get_global_edict2 of a name")

	new info[256], name[32], other[32]
	check(get_info_keybuffer(id, info, charsmax(info)) > 0, "get_info_keybuffer")
	get_user_info(id, "name", name, charsmax(name))
	formatex(other, charsmax(other), "\name\%s", name)
	check(contain(info, other) != -1, "the name in the info of a client")
	get_info_keybuffer(0, info, charsmax(info))
	check(contain(info, "\") == 0, "the info of the server")

	check(get_speak(id) == SPEAK_NORMAL, "get_speak")
	set_speak(id, SPEAK_ALL | SPEAK_LISTENALL)
	check(get_speak(id) == SPEAK_ALL | SPEAK_LISTENALL, "set_speak")
	set_speak(id, SPEAK_NORMAL)
	check(fails("bad_speaker"), "set_speak of nobody")

	check(get_user_hitzones(id, id) == HITZONES_DEFAULT, "all parts at first")
	set_user_hitzones(id, id, HITZONE_HEAD)
	check(get_user_hitzones(id, id) == HITZONE_HEAD, "set_user_hitzones")
	set_user_hitzones(0, id, HITZONE_CHEST)
	check(get_user_hitzones(id, id) == HITZONE_CHEST, "one target for all")
	set_user_hitzones(id, 0, HITZONE_STOMACH)
	check(get_user_hitzones(id, id) == HITZONE_STOMACH, "one attacker at all")
	set_user_hitzones()
	check(get_user_hitzones(id, id) == HITZONES_DEFAULT, "all parts again")
	check(fails("bad_zones"), "get_user_hitzones of nobody")

	check(space_format(id, "%d %s!", 5, "rounds") == 9, "vdformat")
	check(bool:equal(g_text, "5 rounds!"), "the text of the caller")
	space_own_format(id, 7, "seven")
	check(bool:equal(g_text, "<7-seven>"), "the text of the native")
	// The error ends the native, not its caller.
	check(space_bad_format(id) == 0, "vdformat without a text")
	check(space_direct(id) == 0, "vdformat in a native of style 1")
	check(bool:equal(g_text, "<7-seven>"), "no text from a wrong vdformat")

	set_user_health(id, 1000)
	origin[2] += 0.0
	radius_damage(origin, 0, 0)
	check(get_user_health(id) == 1000 - 85 || !is_user_alive(id), "the middle of radius_damage")
	report("space")
}

// The map of the test has no floor.
public on_post_think(id) {
	set_pev(id, pev_flags, pev(id, pev_flags) | FL_ONGROUND)
}

// A living player with the bomb at a bomb site, for check_stats.
public cmd_arm() {
	const id = 1
	if (!is_user_alive(id)) {
		ExecuteHamB(Ham_CS_RoundRespawn, id)
	}
	give_item(id, "weapon_c4")
	register_forward(FM_PlayerPostThink, "on_post_think")
	set_user_gravity(id, 0.0001)
	set_pev(id, pev_velocity, Float:{0.0, 0.0, 0.0})
	set_pev(id, pev_origin, Float:{0.0, 0.0, 64.0})
	check(user_has_weapon(id, CSW_C4) != 0, "the bomb")
	report("arm")
}

// Spheres of 5, 4, 3 and 2 times 100 around a place 350 away: the two outer ones reach.
public cmd_stats() {
	new const id = 1
	new Float:origin[3]
	pev(id, pev_origin, origin)
	origin[0] += 366.0
	set_user_health(id, 500)
	set_user_armor(id, 100)
	radius_damage(origin, 0, 100)
	check(get_user_health(id) == 500 - 35, "two spheres of radius_damage")
	check(get_user_armor(id) == 100, "radius_damage leaves the armour")
	set_user_godmode(id, 1)
	radius_damage(origin, 0, 1000)
	check(get_user_health(id) == 500 - 35, "radius_damage and a player without damage")
	set_user_godmode(id, 0)

	new stats[4], authid[64], own[64]
	check(get_user_stats2(id, stats) == 1, "the rank of get_user_stats2")
	check(stats[STATSX_TOTAL_DEFUSIONS] == 0 && stats[STATSX_BOMBS_PLANTED] == 1, "a planted bomb")
	get_user_authid(id, own, charsmax(own))
	check(get_stats2(0, stats, authid, charsmax(authid)) == 0, "the last of get_stats2")
	check(stats[STATSX_BOMBS_PLANTED] == 1 && equal(authid, own), "get_stats2")
	check(get_stats2(1, stats) == 0, "get_stats2 past the end")

	radius_damage(origin, 0, 1000)
	check(!is_user_alive(id), "the inner sphere kills")
	report("stats")
}

public cmd_config() {
	g_config = LoadGameConfigFile("test.games")
	new value[16]
	check(GameConfGetOffset(g_config, "one") == 4, "GameConfGetOffset")
	check(GameConfGetOffset(g_config, "two") == -1, "an offset that is not there")
	check(GameConfGetClassOffset(g_config, "CThing", "m_iOne") == 16, "GameConfGetClassOffset")
	check(GameConfGetClassOffset(g_config, "COther", "m_iOne") == -1, "another class")
	check(GameConfGetKeyValue(g_config, "Word", value, charsmax(value)) && equal(value, "changed"), "a custom file goes last")
	check(!GameConfGetKeyValue(g_config, "None", value, charsmax(value)), "a key that is not there")
	check(GameConfGetAddress(g_config, "one") == 0, "no address is found")
	check(CloseGameConfigFile(g_config) && !g_config, "CloseGameConfigFile")
	check(!CloseGameConfigFile(g_config), "a closed file")
	check(fails("bad_config"), "a file that is not there")
	check(fails("bad_handle"), "a handle that is not there")
	report("config")
}
