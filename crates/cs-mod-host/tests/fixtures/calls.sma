// Checks that the game goes on with what hooks change in the functions it calls itself, and that
// hooks after a function see its result. Rebuild with: amxxpc calls.sma -ocalls.amxx
#include <amxmodx>
#include <cstrike>
#include <engine>
#include <fakemeta>
#include <fun>
#include <hamsandwich>

const SHOOTER = 1
const TARGET = 2
const OTHER = 3

enum { NOTHING, WOUND, REFUSE, KILL, TAKE, DRAW, BLOCK, PRESS }

new g_passed, g_failed, g_step
new g_shots, g_wounds, g_refused, g_deaths, g_anims, g_drawn, g_frags, g_blocks, g_presses
new g_told_attacker, g_told_place

check(bool:ok, const name[]) {
	if (ok) {
		g_passed++
	} else {
		g_failed++
		server_print("CHECK FAILED: %s", name)
	}
}

report(const name[]) {
	server_print("%s: %d passed, %d failed", name, g_passed, g_failed)
	g_passed = 0
	g_failed = 0
}

// What the function of the game returned.
result() {
	new value = -1
	GetOrigHamReturnInteger(value)
	return value
}

public plugin_init() {
	register_plugin("Calls", "1", "test")
	RegisterHam(Ham_TraceAttack, "player", "on_shot")
	RegisterHam(Ham_TakeDamage, "player", "on_damage")
	RegisterHam(Ham_TakeDamage, "player", "on_damaged", 1)
	RegisterHam(Ham_Killed, "player", "on_death")
	RegisterHam(Ham_Killed, "player", "on_dead", 1)
	RegisterHam(Ham_CS_Weapon_SendWeaponAnim, "weapon_knife", "on_anim")
	RegisterHam(Ham_Item_Deploy, "weapon_knife", "on_drawn", 1)
	RegisterHam(Ham_Touch, "armoury_entity", "on_touch")
	RegisterHam(Ham_Blocked, "func_door", "on_block")
	RegisterHam(Ham_Blocked, "func_door", "on_blocked", 1)
	RegisterHam(Ham_Use, "func_button", "on_use")
	RegisterHam(Ham_Use, "func_button", "on_used", 1)
	register_srvcmd("check_blocked", "cmd_blocked")
	register_srvcmd("check_pressed", "cmd_pressed")
	register_srvcmd("check_take", "cmd_take")
	register_srvcmd("check_ready", "cmd_ready")
	register_srvcmd("check_step", "cmd_step")
	register_srvcmd("check_wound", "cmd_wound")
	register_srvcmd("check_refuse", "cmd_refuse")
	register_srvcmd("check_kill", "cmd_kill")
	register_srvcmd("check_drawn", "cmd_drawn")
}

public client_damage(attacker, victim, damage, weapon, place, team) {
	g_told_attacker = attacker
	g_told_place = place
}

public on_shot(victim, attacker, Float:damage, Float:direction[3], trace, bits) {
	if (g_step == NOTHING) {
		return HAM_IGNORED
	}
	g_shots++
	check(victim == TARGET && attacker == SHOOTER, "who shoots whom")
	set_tr2(trace, TR_iHitgroup, HIT_LEFTLEG)
	SetHamParamTraceResult(5, trace)
	SetHamParamFloat(3, 20.0)
	return HAM_HANDLED
}

public on_damage(victim, inflictor, attacker, Float:damage, bits) {
	switch (g_step) {
		case WOUND: {
			// Three quarters in a leg.
			check(floatabs(damage - 15.0) < 0.1, "the damage of the changed shot")
			check(get_pdata_int(victim, 75) == HIT_LEFTLEG, "the part of the changed shot")
			SetHamParamEntity(3, OTHER)
			SetHamParamFloat(4, 30.0)
			return HAM_HANDLED
		}
		case REFUSE: {
			set_user_godmode(victim, 1)
		}
		case KILL: {
			SetHamParamFloat(4, 1000.0)
			return HAM_HANDLED
		}
	}
	return HAM_IGNORED
}

public on_damaged(victim, inflictor, attacker, Float:damage, bits) {
	switch (g_step) {
		case WOUND: {
			g_wounds++
			// SetHamParamEntity keeps the change from the hooks after the function.
			check(attacker == SHOOTER, "the first attacker after the damage")
			check(result() == 1, "the result of the damage")
		}
		case REFUSE: {
			g_refused++
			check(result() == 0, "the result of refused damage")
		}
	}
}

public on_death(victim, attacker, gib) {
	if (g_step == KILL) {
		check(attacker == SHOOTER && gib == 0, "the parameters of a death")
		SetHamParamEntity2(2, OTHER)
		SetHamParamInteger(3, 2)
		return HAM_HANDLED
	}
	return HAM_IGNORED
}

public on_dead(victim, attacker, gib) {
	if (g_step == KILL) {
		g_deaths++
		check(attacker == OTHER && gib == 2, "the changed parameters after a death")
	}
}

// The gun on the ground goes to somebody else.
public on_touch(gun, other) {
	if (g_step == TAKE && other == TARGET) {
		SetHamParamEntity(2, OTHER)
		return HAM_HANDLED
	}
	return HAM_IGNORED
}

// A door is stopped by one player and hurts another.
public on_block(door, other) {
	if (g_step != BLOCK) {
		return HAM_IGNORED
	}
	check(other == TARGET, "who stops the door")
	SetHamParamEntity2(2, OTHER)
	return HAM_HANDLED
}

public on_blocked(door, other) {
	if (g_step == BLOCK) {
		g_blocks++
		check(other == OTHER, "the changed player after the door")
		entity_set_vector(door, EV_VEC_velocity, Float:{0.0, 0.0, 0.0})
	}
}

// A button is pressed by one player for another.
public on_use(button, activator, caller, use_type, Float:value) {
	if (g_step != PRESS) {
		return HAM_IGNORED
	}
	check(activator == SHOOTER && caller == SHOOTER, "who presses the button")
	check(use_type == USE_SET && value == 1.0, "how the key uses a button")
	SetHamParamEntity(2, OTHER)
	return HAM_HANDLED
}

public on_used(button, activator, caller, use_type, Float:value) {
	if (g_step == PRESS) {
		g_presses++
	}
}

// A thing of 64 units with its middle at x, beside the players.
thing(const class[], Float:x) {
	new id = create_entity(class)
	DispatchKeyValue(id, "dmg", "10")
	DispatchKeyValue(id, "wait", "-1")
	entity_set_size(id, Float:{-32.0, -32.0, -32.0}, Float:{32.0, 32.0, 32.0})
	new Float:origin[3]
	origin[0] = x
	origin[1] = 0.0
	origin[2] = 64.0
	entity_set_origin(id, origin)
	DispatchSpawn(id)
	return id
}

public on_anim(weapon, anim, skip) {
	if (g_step != DRAW) {
		return HAM_IGNORED
	}
	g_anims++
	SetHamParamInteger(2, 7)
	return HAM_HANDLED
}

public on_drawn(weapon) {
	g_drawn++
	check(result() == 1, "the result of drawing a weapon")
}

// The map of the test has no floor.
place(id, Float:x, Float:y) {
	new Float:origin[3]
	origin[0] = x
	origin[1] = y
	origin[2] = 64.0
	set_user_gravity(id, 0.0001)
	entity_set_vector(id, EV_VEC_velocity, Float:{0.0, 0.0, 0.0})
	entity_set_origin(id, origin)
}

public cmd_ready() {
	for (new id = SHOOTER; id <= OTHER; id++) {
		if (!is_user_alive(id)) {
			ExecuteHamB(Ham_CS_RoundRespawn, id)
		}
		check(is_user_alive(id) != 0, "a living player")
		set_user_health(id, 100)
		set_user_armor(id, 0)
	}
	place(SHOOTER, 0.0, 0.0)
	place(TARGET, 128.0, 0.0)
	place(OTHER, 0.0, 512.0)
	strip_user_weapons(SHOOTER)
	give_item(SHOOTER, "weapon_knife")
	give_item(SHOOTER, "weapon_glock18")
	report("ready")
}

public cmd_step() {
	new arg[4]
	read_argv(1, arg, charsmax(arg))
	g_step = str_to_num(arg)
	g_shots = 0
	set_user_health(TARGET, 100)
	set_user_godmode(TARGET, 0)
	g_frags = get_user_frags(OTHER)
	place(SHOOTER, 0.0, 0.0)
	place(TARGET, 128.0, 0.0)
	if (g_step == TAKE) {
		// It has fallen since the start of the round.
		new gun = find_ent_by_class(-1, "armoury_entity"), Float:origin[3]
		entity_get_vector(TARGET, EV_VEC_origin, origin)
		entity_set_int(gun, EV_INT_movetype, MOVETYPE_NONE)
		entity_set_origin(gun, origin)
	}
	if (g_step == BLOCK) {
		// The player stands between a wall and a door that comes nearer.
		place(SHOOTER, -512.0, 0.0)
		set_user_health(OTHER, 100)
		thing("func_breakable", 128.0 + 16.0 + 32.5)
		new door = thing("func_door", 128.0 - 16.0 - 33.0)
		entity_set_vector(door, EV_VEC_velocity, Float:{200.0, 0.0, 0.0})
		entity_set_float(door, EV_FL_nextthink, entity_get_float(door, EV_FL_ltime) + 1.0)
	}
	if (g_step == PRESS) {
		// What the button sets off takes the weapons of whoever it is told.
		new strip = create_entity("player_weaponstrip")
		DispatchKeyValue(strip, "targetname", "strip")
		DispatchSpawn(strip)
		new button = create_entity("func_button")
		DispatchKeyValue(button, "target", "strip")
		DispatchKeyValue(button, "wait", "-1")
		entity_set_int(button, EV_INT_spawnflags, 1)
		entity_set_size(button, Float:{-8.0, -8.0, -8.0}, Float:{8.0, 8.0, 8.0})
		entity_set_origin(button, Float:{40.0, 0.0, 80.0})
		DispatchSpawn(button)
		entity_set_vector(SHOOTER, EV_VEC_v_angle, Float:{0.0, 0.0, 0.0})
		place(TARGET, -512.0, 0.0)
		give_item(OTHER, "weapon_knife")
	}
	report("step")
}

public cmd_pressed() {
	check(g_presses == 1, "one press of the button")
	check(!user_has_weapon(OTHER, CSW_KNIFE), "the changed player has lost the weapons")
	check(user_has_weapon(SHOOTER, CSW_KNIFE) != 0, "and not the one at the button")
	// A plugin says for whom, too.
	ExecuteHam(Ham_Use, find_ent_by_class(-1, "player_weaponstrip"), SHOOTER, SHOOTER, USE_ON, 0.0)
	check(!user_has_weapon(SHOOTER, CSW_KNIFE), "ExecuteHam of Ham_Use")
	report("pressed")
}

public cmd_blocked() {
	check(g_blocks == 1, "the door is stopped once")
	check(get_user_health(OTHER) == 90, "the door hurts the changed player")
	check(get_user_health(TARGET) == 100, "and not the one who stops it")
	report("blocked")
}

public cmd_wound() {
	check(g_shots == 1 && g_wounds == 1, "one shot hits")
	check(get_user_health(TARGET) == 70, "the changed damage")
	check(g_told_attacker == OTHER && g_told_place == HIT_LEFTLEG, "the changed attacker and part")
	report("wound")
}

public cmd_refuse() {
	check(g_shots == 1 && g_refused == 1, "one shot is refused")
	check(get_user_health(TARGET) == 100, "no damage")
	report("refuse")
}

public cmd_kill() {
	check(g_deaths == 1 && !is_user_alive(TARGET), "one death")
	check(get_user_frags(OTHER) == g_frags + 1, "the changed killer gets the point")
	check((entity_get_int(TARGET, EV_INT_effects) & EF_NODRAW) != 0, "a body in pieces")
	check(find_ent_by_model(-1, "gib", "models/hgibs.mdl") != 0, "the pieces")
	report("kill")
}

public cmd_take() {
	check(user_has_weapon(OTHER, CSW_AK47) != 0, "the gun of the changed player")
	check(!user_has_weapon(TARGET, CSW_AK47), "nothing for the first player")
	report("take")
}

public cmd_drawn() {
	check(g_drawn > 0 && get_user_weapon(SHOOTER) == CSW_KNIFE, "the knife is drawn")
	check(g_anims > 0 && entity_get_int(SHOOTER, EV_INT_weaponanim) == 7, "the changed animation")
	report("drawn")
}
