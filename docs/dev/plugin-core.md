# Plugin core: what AMX Mod X can do, and what our plugins can do

The goal: everything a plugin author does with the core and the modules of AMX Mod X is possible in
Python, Rust, C++ and Go, plus some classes AMX Mod X never had. This page has the comparison, the
design of calls that need an answer, and the order of work.

## 1. The comparison

Compared by meaning with the include files of AMX Mod X, not by name.

| Status | Meaning |
|---|---|
| have | our plugins can do it today; the column on the right names it |
| language | the language of the plugin has it (strings, lists, dictionaries, sorting, JSON, arithmetic) |
| tier 2 | missing: rarely used, or needs a new dependency; the right column says which |
| other way | there on purpose in another form; the right column says which |
| no use | nothing here that it could act on: the Pawn machine, modules, addresses in the original libraries, duties of the engine |
| other game | for Day of Defeat, Natural Selection, Team Fortress and other games |

| Include | Natives, forwards, stocks | Number | Status | With us |
|---|---|---|---|---|
| `core` | tolower, toupper, swapchars, random, min, max, clamp, power, sqroot, abs | 10 | language | arithmetic, `random`, `time` of the language |
|  | numargs, getarg, setarg | 3 | language | function arguments are ordinary values |
|  | tickcount | 1 | have | `mod.time`; wall clock: row `get_time` |
|  | time, date | 2 | have | wall clock and date: `mod.now()` |
|  | heapspace, funcidx | 2 | no use | Pawn machine internals |
| `amxmodx` | plugin_init, plugin_cfg, plugin_end, plugin_precache, register_plugin, OnConfigsExecuted, OnAutoConfigsBuffered | 7 | have | top level code / `cs_mod_init`, `@mod.info`, hooks `server_activate` and `server_deactivate` |
|  | plugin_log | 1 | have | hook `log_event` |
|  | plugin_pause, plugin_unpause | 2 | have | `mod.on_pause`, `mod.on_unpause` |
|  | server_changelevel, engine_changelevel | 2 | have | hook `eng_change_level`, `mod.change_level` |
|  | client_infochanged, client_connect, client_disconnect, client_disconnected, client_remove, client_command, client_putinserver | 7 | have | hooks `client_connect`, `client_put_in_server`, `client_disconnect`, `client_userinfo_changed`, `client_command` |
|  | client_connectex | 1 | have | `e.address` in the connect hook |
|  | client_authorized | 1 | have | hook `client_authorized`, `player.authorized` |
|  | precache_sound | 1 | have | `mod.precache_sound` |
|  | precache_model, precache_generic | 2 | have | `mod.precache_model`, `precache_generic` |
|  | precache_event | 1 | tier 2 | only of use with client events |
|  | set_user_info, get_user_info | 2 | have | `player.info(key)`, `set_info` |
|  | set_localinfo, get_localinfo | 2 | have | `mod.local_info`, `mod.set_local_info`; also `mod.server_info` |
|  | show_motd, client_print, client_print_color, engclient_print, console_print, server_print | 6 | have | `show_motd`, `chat` with colours, `print`, `center_print`, `mod.log` |
|  | set_hudmessage, show_hudmessage, set_dhudmessage, show_dhudmessage, show_menu | 5 | have | `hud`, `dhud`, `Menu`, `show_menu` |
|  | next_hudchannel, CreateHudSyncObj, ShowSyncHudMsg, ClearSyncHud | 4 | have | class `Hud` (channels by itself) |
|  | register_event, register_event_ex, enable_event, disable_event, read_data, read_datanum, read_datatype | 7 | have | `@mod.hook("user_message", only=...)` |
|  | register_logevent, enable_logevent, disable_logevent, read_logdata, read_logargc, read_logargv, parse_loguser | 7 | have | `@mod.hook("log_event", only=...)`, `e.parts`. The game writes all lines of the original |
|  | is_map_valid | 1 | have | `mod.is_map_valid` |
|  | is_user_bot, is_user_hltv, is_user_authorized, is_user_connecting, get_user_attacker, get_user_aiming, get_user_time, get_user_userid | 8 | have | `player.is_bot`, `is_hltv`, `authorized`, `connecting`, `userid`, `time_connected`, `last_attacker`, `aiming_at` |
|  | is_user_connected, is_user_alive, get_user_frags, get_user_armor, get_user_deaths, get_user_health, get_user_ip, user_has_weapon, get_user_weapon, get_user_ammo, get_user_team, get_user_ping, get_user_origin, get_user_weapons, get_user_name, get_user_authid | 16 | have | fields of `Player` |
|  | get_weaponname, get_weaponid | 2 | have | `WeaponId`, `weapon_name` of events |
|  | is_dedicated_server | 1 | have | `mod.is_dedicated_server()` |
|  | is_linux_server, is_jit_enabled, get_amxx_verstring, get_modname, is_amd64_server | 5 | no use | the same plugin runs on every system, and there is one game |
|  | num_to_word, read_flags, get_flags, remove_quotes, random_float, random_num, arrayset | 7 | language | numbers, bits and words |
|  | user_slap, user_kill | 2 | have | `slap`, `slay` |
|  | log_amx, log_error | 2 | have | `mod.log`, printed with the plugin's name |
|  | log_message, elog_message, log_to_file | 3 | have | `mod.log_event`, a line of the game log; `mod.write_file` with `append` for own logs |
|  | get_user_index, get_playersnum, get_players, find_player, find_player_ex, get_maxplayers | 6 | have | `mod.players()` and a condition; `mod.max_clients` |
|  | read_argv, read_argv_int, read_argv_float, read_args, read_argc | 5 | have | arguments of the command function |
|  | client_cmd | 1 | have | `player.client_cmd` (permission `client_cmd`) |
|  | console_cmd, engclient_cmd, amxclient_cmd | 3 | have | `player.run_command`: the game takes it as `engclient_cmd` does; plugins are not told, so `amxclient_cmd` is only half there |
|  | server_cmd, get_mapname, get_gametime, server_exec | 4 | have | `mod.server_exec`, `mod.map_name`, `mod.time` |
|  | get_timeleft | 1 | have | `mod.time_left` |
|  | get_time, format_time, get_systime, parse_time | 4 | have | `mod.now()`, `mod.format_time`, `mod.parse_time` |
|  | set_task, remove_task | 2 | have | `mod.set_timer`, `@mod.timer`, `cancel_timer` |
|  | change_task, task_exists, RequestFrame | 3 | have | class `Scheduler`: `after`, `every`, `next_frame`, change and look up |
|  | get_user_flags, admins_num, admins_lookup | 3 | have | `admins.toml`, `users.ini`, `player.has_flag` |
|  | set_user_flags, remove_user_flags | 2 | have | `player.set_flags`, `add_flags`, `remove_flags` |
|  | admins_push, admins_flush | 2 | have | `mod.add_admin`, `mod.flush_admins` |
|  | register_clcmd, register_concmd, register_srvcmd | 3 | have | `@mod.chat_command`, `@mod.console_command` |
|  | get_clcmd, get_clcmdsnum, get_srvcmd, get_srvcmdsnum, get_concmd, get_concmd_plid, get_concmdsnum | 7 | have | description and admin flag of a command; list of all commands |
|  | register_menuid, register_menucmd | 2 | have | `Menu`, hook `menu_select` |
|  | get_user_menu | 1 | have | `player.open_menu` |
|  | emit_sound | 1 | have | `emit_sound` |
|  | get_user_msgid, get_user_msgname | 2 | language | messages go by their name here, not by a number |
|  | get_xvar_id, xvar_exists, get_xvar_num, get_xvar_float, set_xvar_num, set_xvar_float, callfunc_begin, callfunc_begin_i, get_func_id, callfunc_push_int, callfunc_push_float, callfunc_push_intrf, callfunc_push_floatrf, callfunc_push_str, callfunc_push_array, callfunc_end, register_native, register_library, CreateMultiForward, CreateOneForward, PrepareArray, ExecuteForward, DestroyForward | 23 | have | `mod.call_fn`, `@mod.export_fn`, `emit_event`, `on_event` |
|  | plugin_natives, param_convert, get_string, set_string, get_param, get_param_f, get_param_byref, get_float_byref, set_param_byref, set_float_byref, get_array, get_array_f, set_array, set_array_f | 14 | other way | values go between plugins as they are: `mod.call_fn`, `@mod.export_fn` |
|  | is_plugin_loaded, get_plugin, get_pluginsnum, find_plugin_byfile, LibraryExists | 5 | have | `mod.plugins()`: every plugin of every language |
|  | is_module_loaded, get_module, get_modulesnum, plugin_flags, plugin_modules, require_module, set_native_filter, set_module_filter, module_exists | 9 | no use | there are no modules; what a plugin may do stands in its permissions |
|  | pause, unpause | 2 | have | console commands `mod_pause`, `mod_unpause` through `server_exec` |
|  | force_unmodified | 1 | tier 2 | a check of the files of a client |
|  | inconsistent_file | 1 | tier 2 | hook for a client whose file differs |
|  | md5, md5_file, hash_string, hash_file | 4 | have | `mod.hash`, `mod.hash_file`, `mod.hash_game_file` |
|  | set_error_filter, dbg_trace_begin, dbg_trace_next, dbg_trace_info, dbg_fmt_error, abort, set_fail_state | 7 | language | exceptions; the host logs plugin, line and message |
|  | int3, get_var_addr, get_addr_val, set_addr_val | 4 | no use | raw memory |
|  | has_map_ent_class | 1 | have | `mod.entities(class)` |
|  | AutoExecConfig | 1 | tier 2 | a config file per plugin |
| `amxmisc` | is_user_admin, access, has_flag, has_all_flags | 4 | have | `player.has_flag` |
|  | cmd_access, cmd_target, show_activity, show_activity_id, show_activity_key | 5 | have | admin flag and usage of a command, `mod.find_target`, `mod.show_activity` |
|  | colored_menus, cstrike_running, is_running, constraint_offset | 4 | no use | there is one game, and its menus have colors |
|  | get_basedir, get_configsdir, get_datadir, get_customdir | 4 | have | not needed: the paths of `mod.read_file` are below the plugin's own folder |
|  | register_menu, AddMenuItem, AddClientMenuItem, AddMenuItem_call, reset_menu, set_task_ex, get_players_ex, get_playersnum_ex | 8 | have | `Menu`, timers, `mod.players()` |
| `fun` | get_client_listen, set_client_listen | 2 | have | `player.hears(other)`, `set_hears` |
|  | set_user_godmode, set_user_armor, set_user_health, set_user_origin, set_user_rendering, give_item, set_user_maxspeed, set_user_gravity, spawn, set_user_noclip, set_user_footsteps, strip_user_weapons, set_user_frags | 13 | have | methods of `Player` |
|  | get_user_godmode, get_user_rendering, get_user_maxspeed, get_user_gravity, get_user_noclip, get_user_footsteps | 6 | have | `godmode`, `noclip`, `gravity`, `maxspeed`, `footsteps`, `rendering`, `model` |
|  | set_user_hitzones, get_user_hitzones | 2 | have | `mod.let_hit(parts, attacker, target)`, `player.can_hit(target)` |
| `cstrike` | cs_get_user_deaths, cs_set_user_deaths, cs_get_user_bpammo, cs_set_user_bpammo, cs_get_user_defuse, cs_set_user_defuse, cs_set_user_model, cs_reset_user_model, cs_get_user_money, cs_set_user_money, cs_get_user_nvg, cs_set_user_nvg, cs_set_user_team, cs_get_user_team, cs_get_user_armor, cs_set_user_armor, cs_user_spawn, cs_get_user_weapon | 18 | have | fields and methods of `Player` |
|  | cs_get_user_buyzone, cs_get_user_hasprim, cs_get_user_model, cs_get_user_plant, cs_set_user_plant, cs_get_user_vip, cs_set_user_vip, cs_get_user_tked, cs_set_user_tked, cs_get_user_shield, cs_get_user_mapzones, cs_get_user_zoom, cs_get_user_submodel, cs_set_user_submodel, cs_get_user_lastactivity, cs_set_user_lastactivity, cs_get_user_hostagekills, cs_set_user_hostagekills | 18 | have | `player.in_buyzone`, `zones`, `has_bomb`, `can_plant`, `has_shield`, `zoom`, `vip`, `has_primary`, `model`, `submodel`, `last_activity`, `team_killer`, `hostage_kills` |
|  | cs_set_user_zoom | 1 | have | `player.zoom = n`, `player.set_zoom(n, keep)` |
|  | cs_get_user_driving, cs_get_user_stationary | 2 | tier 2 | rarely used and not kept by the game here |
|  | cs_get_weapon_burst, cs_set_weapon_burst, cs_get_weapon_silen, cs_set_weapon_silen, cs_get_weapon_ammo, cs_set_weapon_ammo, cs_get_weapon_id, cs_get_user_weapon_entity | 8 | have | `player.weapon(id)`: `clip`, `reserve`, `silenced`, `burst`, `id`, `entity_number` |
|  | cs_get_hostage_foll, cs_set_hostage_foll, cs_get_hostage_id, cs_get_hostage_lastuse, cs_set_hostage_lastuse, cs_get_hostage_nextuse, cs_set_hostage_nextuse | 7 | have | `e.hostage()`, `e.set_hostage_leader`, `set_hostage_last_use`, `set_hostage_next_use` |
|  | cs_get_no_knives, cs_set_no_knives, cs_get_armoury_type, cs_set_armoury_type, cs_get_weaponbox_item | 5 | have | `mod.give_knives`, `mod.knives_given`, `e.armoury()`, `e.set_armoury`, `e.box_weapon()` |
|  | cs_get_c4_explode_time, cs_set_c4_explode_time | 2 | have | `mod.bomb()`: `explode_time()`, `set_explode_time(t)` |
|  | cs_get_c4_defusing, cs_set_c4_defusing | 2 | have | `bomb.defuser()`, `bomb.set_defusing(on)` |
|  | cs_create_entity, cs_find_ent_by_class, cs_find_ent_by_owner, cs_set_ent_class | 4 | have | `mod.create_entity`, `mod.entities(class)`, `classname` |
|  | cs_get_item_id, cs_get_item_alias, cs_get_translated_item_alias, cs_get_weapon_info, cs_get_weapon_class, cs_is_valid_itemid | 6 | have | `mod.item(name or number)` |
|  | CS_InternalCommand, CS_OnBuyAttempt, CS_OnBuy | 3 | have | hooks `buy_attempt`, `can_buy_item` and `client_command` |
| `csx` | client_damage, client_death, grenade_throw, bomb_planting, bomb_planted, bomb_explode, bomb_defusing, bomb_defused | 8 | have | hooks `player_take_damage`, `player_killed`, `grenade_throw`, `bomb_*` |
|  | custom_weapon_add, custom_weapon_dmg, custom_weapon_shot | 3 | have | `Weapon.custom` / `CustomWeapon`: own models, sounds, damage, rate, magazine, reload, recoil, spread, speed, price; `on_shot`, `on_hit`, `player.buy_custom_weapon` |
|  | xmod_is_melee_wpn, xmod_get_wpnname, xmod_get_wpnlogname, xmod_get_maxweapons, xmod_get_stats_size | 5 | have | `WeaponId` |
|  | get_map_objectives | 1 | have | `mod.objectives` |
| `csstats` | get_user_stats, get_stats, get_statsnum, get_user_stats2, get_stats2 | 5 | have | plugin `statsx`, `mod.leaderboard` |
|  | get_user_wstats, get_user_wrstats, get_user_rstats, get_user_vstats, get_user_astats, reset_user_wstats | 6 | have | `player.stats`, `stats_against`, `stats_from`, `reset_stats` |
| `engine` | traceresult, trace_line, trace_normal, trace_hull, trace_forward | 5 | have | `mod.trace_line`, `trace_hull` give a `Trace` |
|  | register_touch, register_think, unregister_touch, unregister_think | 4 | have | `@mod.hook("touch", only=classname)`, `think`, `entity_use` |
|  | register_impulse, unregister_impulse, pfn_touch, server_frame, client_PreThink, client_PostThink, client_impulse, client_cmdStart, pfn_think, pfn_spawn | 10 | have | hooks `run_usercmd`, `touch`, `think`, `start_frame`, `player_pre_think`, `player_post_think`, `spawn_entity` |
|  | client_kill | 1 | have | hook `client_command` sees `kill` |
|  | DispatchKeyValue, get_keyvalue, copy_keyvalue, pfn_keyvalue | 4 | have | hook `map_key_values`, `ent.key_value` |
|  | set_speak, get_speak | 2 | have | `player.voice`, `player.let_hear` |
|  | drop_to_floor, force_use, call_think, fake_touch, DispatchSpawn | 5 | have | `ent.drop_to_floor`, `use`, `think`, `touch`, `spawn` |
|  | get_info_keybuffer, get_global_float, get_global_int, get_global_string, get_global_vector, get_global_edict, get_global_edict2, eng_get_string | 8 | other way | globals of the engine library; each has its own function here |
|  | entity_set_size, entity_get_int, entity_set_int, entity_get_float, entity_set_float, entity_get_vector, entity_set_vector, entity_get_edict, entity_get_edict2, entity_set_edict, entity_get_string, entity_set_string, entity_get_byte, entity_set_byte, entity_set_origin, entity_set_model, set_ent_rendering | 17 | have | fields of `Entity` |
|  | entity_range | 1 | language | arithmetic on positions |
|  | entity_intersects | 1 | have | `ent.bounds` |
|  | create_entity, is_valid_ent, find_ent_by_class, find_ent_by_owner, find_ent_by_target, find_ent_by_tname, find_ent_by_model, find_ent_in_sphere, find_sphere_class, get_grenade_id | 10 | have | `mod.create_entity`, `remove`, `valid`; `mod.entities(class)` with a condition on `owner`, `targetname`, `model`; `entities_in_sphere` |
|  | remove_entity, entity_count, halflife_time | 3 | have | `mod.remove_entity`, `mod.entities()`, `mod.time` |
|  | radius_damage | 1 | have | `mod.radius_damage` |
|  | is_in_viewcone, is_visible | 2 | have | `player.in_view_cone`, `can_see` |
|  | point_contents | 1 | have | `mod.contents_at([place, ...])`: water, sky, solid |
|  | set_lights | 1 | have | `mod.set_lights` |
|  | attach_view, set_view | 2 | have | `player.view_entity`, `player.camera` |
|  | playback_event, pfn_playbackevent | 2 | tier 2 | client events (`PLAYBACK_EVENT`) |
|  | get_usercmd, set_usercmd | 2 | have | `e.fields` in `run_usercmd` |
|  | get_decal_index | 1 | have | `vfx.world_decal` by name |
| `engine_stocks` | fakedamage, get_user_button, get_entity_flags, set_entity_flags, set_user_velocity, get_user_velocity | 6 | have | fields of `Player` and `Entity`, `damage` |
|  | get_entity_distance, get_speed, VelocityByAim | 3 | language | arithmetic |
|  | find_ent, get_user_oldbutton, get_grenade, get_brush_entity_origin, remove_entity_name, set_rendering, set_entity_visibility, get_entity_visibility, RadiusDamage, set_size | 10 | have | see `engine` |
|  | ViewContents, PointContents | 2 | have | see `engine` |
|  | IsInWorld | 1 | language | arithmetic on the position |
| `fakemeta` | pev, set_pev, set_pev_string, pev_valid, pev_serial | 5 | have | fields of `Entity`, `valid` |
|  | get_pdata_int, set_pdata_int, get_pdata_float, set_pdata_float, get_pdata_ent, set_pdata_ent, get_pdata_bool, set_pdata_bool, get_pdata_byte, set_pdata_byte, get_pdata_short, set_pdata_short, get_pdata_vector, set_pdata_vector, get_pdata_ehandle, set_pdata_ehandle, get_pdata_string, set_pdata_string, get_ent_data, set_ent_data, get_ent_data_float, set_ent_data_float, get_ent_data_vector, set_ent_data_vector, get_ent_data_entity, set_ent_data_entity, get_ent_data_string, set_ent_data_string, get_ent_data_size, find_ent_data_info, get_gamerules_size, find_gamerules_info, get_field_basetype | 33 | other way | offsets into private memory do not exist here; what they were used for has names in `Player`, `Weapon`, `Entity` |
|  | get_gamerules_int, get_gamerules_float, get_gamerules_vector, get_gamerules_entity, get_gamerules_string | 5 | have | `mod.round`: time, scores, freeze, winner, bomb |
|  | set_gamerules_int, set_gamerules_float, set_gamerules_vector, set_gamerules_entity, set_gamerules_string | 5 | tier 2 | writing them |
|  | register_forward, unregister_forward, forward_return, get_orig_retval | 4 | have | `@mod.hook` with a return value |
|  | engfunc, dllfunc, get_tr, set_tr, get_tr2, set_tr2, create_tr2, free_tr2, get_kvd, set_kvd, create_kvd, free_kvd, copy_infokey_buffer | 13 | language | each function has a name of its own, and results are values: see `engine` and `fakemeta_stocks` |
|  | global_get | 1 | other way | see `engine`: globals |
|  | get_cd, set_cd, get_es, set_es, get_uc, set_uc | 6 | have | `e.fields` in `update_client_data`, `add_to_full_pack`, `run_usercmd` |
|  | lookup_sequence, set_controller, GetModelBoundingBox | 3 | have | `ent.find_sequence`, `ent.play`, `set_controller`, `model_box` |
| `fakemeta_util` | fm_fakedamage, fm_set_entity_flags, fm_set_user_velocity, fm_set_user_godmode, fm_set_user_armor, fm_set_user_health, fm_set_user_origin, fm_set_user_rendering, fm_give_item, fm_set_user_maxspeed, fm_set_user_gravity, fm_set_user_noclip, fm_strip_user_weapons, fm_set_user_frags, fm_cs_user_spawn, fm_get_aim_origin, fm_user_kill | 17 | have | fields and methods of `Player` |
|  | fm_entity_range, fm_get_speed, fm_distance_to_box, fm_boxes_distance, fm_distance_to_boxent, fm_boxents_distance, fm_get_view_angle_diff | 7 | language | arithmetic |
|  | fm_playback_event, fm_get_user_longjump, fm_set_user_longjump, fm_get_user_suit, fm_set_user_suit, fm_cs_remove_decals | 6 | tier 2 | client events, long jump, suit, decals |
|  | fm_find_ent_by_owner, fm_find_ent_by_model, fm_entity_set_origin, fm_trace_line, fm_trace_hull, fm_trace_normal, fm_get_grenade_id, fm_is_in_viewcone, fm_is_visible, fm_get_brush_entity_origin, fm_remove_entity_name, fm_set_rendering, fm_set_entity_visibility, fm_get_user_godmode, fm_get_user_maxspeed, fm_get_user_gravity, fm_spawn, fm_set_kvd, fm_find_ent_by_integer, fm_find_ent_by_flags, fm_distance_to_floor, fm_kill_entity, fm_is_ent_visible, fm_is_ent_classname | 24 | have | see `engine` and `cstrike` |
|  | fm_ViewContents | 1 | have | see `engine` |
|  | fm_get_user_weapon_entity | 1 | have | `player.weapon(id).entity_number` |
|  | fm_strip_user_gun, fm_transfer_user_gun | 2 | tier 2 | one weapon of a player |
|  | fm_get_weaponbox_type | 1 | have | `e.box_weapon().id` |
| `fakemeta_stocks` | EF_PrecacheSound, EF_ChangeLevel, EF_RemoveEntity, EF_EmitSound, EF_DecalIndex, EF_Time, EF_SetClientMaxspeed, EF_NumberOfEntities, EF_StaticDecal, EF_InfoKeyValue, EF_ClientPrintf, EF_ServerPrint, DF_Blocked, DF_ClientConnect, DF_ClientDisconnect, DF_ClientKill, DF_ClientPutInServer, DF_ClientCommand, DF_ServerDeactivate, DF_PlayerPreThink, DF_PlayerPostThink, DF_StartFrame, DF_ClientUserInfoChanged, DF_UpdateClientData, DF_AddToFullPack, DF_CmdStart, DF_CmdEnd | 27 | have | already named above |
|  | EF_VecToYaw, EF_VecToAngles, EF_MakeVectors, EF_AngleVectors | 4 | language | arithmetic |
|  | EF_ChangeYaw, EF_ChangePitch, EF_GetEntityIllum, EF_MakeStatic, EF_TraceSphere, EF_ParticleEffect, EF_AnimationAutomove, EF_GetBonePosition, EF_GetAttachment, EF_CrosshairAngle, EF_FadeClientVolume, EF_CreateFakeClient, EF_RunPlayerMove, EF_GetPhysicsKeyValue, EF_SetPhysicsKeyValue, EF_GetPhysicsInfoString, EF_PlaybackEvent | 17 | tier 2 | fake clients, client events, bones, illumination, physics keys |
|  | EF_TraceTexture | 1 | have | `mod.trace_texture` |
|  | EF_PrecacheModel, EF_SetModel, EF_ModelIndex, EF_SetSize, EF_MoveToOrigin, EF_FindEntityByString, EF_FindEntityInSphere, EF_CreateEntity, EF_CreateNamedEntity, EF_EntIsOnFloor, EF_DropToFloor, EF_WalkMove, EF_SetOrigin, EF_TraceLine, EF_TraceHull, EF_LightStyle, EF_SetView, EF_PrecacheGeneric, EF_GetClientListening, EF_SetClientListening, EF_MessageBegin, EF_WriteCoord, EF_WriteAngle, EF_SetKeyValue, EF_GetInfoKeyBuffer, DF_Spawn, DF_Think, DF_Use, DF_Touch | 29 | have | entities, traces, view, voice, messages, light, info keys |
|  | EF_SetClientKeyValue | 1 | have | `player.set_info` |
|  | EF_RegUserMsg | 1 | language | messages go by their name |
|  | EF_PointContents | 1 | have | see `engine` |
|  | EF_ModelFrames, EF_FindClientInPVS, EF_EntitiesInPVS, EF_EmitAmbientSound, EF_TraceToss, EF_TraceMonsterHull, EF_TraceModel, EF_GetAimVector, EF_BuildSoundMSG, EF_PrecacheEvent, EF_CheckVisibility, DF_SetAbsBox | 12 | tier 2 | who can see a place, rare kinds of traces, ambient sound |
|  | DF_GetGameDescription | 1 | have | `mod.set_game_name`, `mod.game_name` |
|  | EF_FreeEntPrivateData, EF_SzFromIndex, EF_AllocString, EF_GetCurrentPlayer, EF_CanSkipPlayer, EF_SetGroupMask, EF_CreateInstBaseline, DF_GameInit, DF_ParmsNewLevel, DF_ParmsChangeLevel, DF_SpectatorConnect, DF_SpectatorDisconnect, DF_SpectatorThink, DF_Sys_Error, DF_PM_FindTextureType, DF_RegisterEncoders, DF_GetHullBounds, DF_CreateInstBaselines, DF_pfnAllowLagCompensation, DF_MetaFunc_CallGameEntity, DF_CreateBaseline | 21 | no use | duties of the engine itself; no plugin gains by calling them |
| `hamsandwich` | RegisterHam, RegisterHamPlayer, DisableHamForward, EnableHamForward, IsHamValid | 5 | have | `@mod.hook` on spawn, damage, killed, weapon and touch events |
|  | RegisterHamFromEntity | 1 | have | hooks for trace attack, duck, secondary attack, holster, idle, animation, reset max speed, respawn. And `entity_use` |
|  | ExecuteHam, ExecuteHamB | 2 | have | named methods: `ent.use`, `touch`, `think`, `damage`, `spawn` |
|  | GetHamReturnStatus, GetHamReturnInteger, GetHamReturnFloat, GetHamReturnVector, GetHamReturnEntity, GetHamReturnString, GetOrigHamReturnInteger, GetOrigHamReturnFloat, GetOrigHamReturnVector, GetOrigHamReturnEntity, GetOrigHamReturnString, SetHamReturnInteger, SetHamReturnFloat, SetHamReturnVector, SetHamReturnEntity, SetHamReturnString, SetHamParamInteger, SetHamParamFloat, SetHamParamVector, SetHamParamEntity, SetHamParamEntity2, SetHamParamString, SetHamParamTraceResult | 23 | have | fields of the event, `HookAction.OVERRIDE` |
|  | GetHamItemInfo | 1 | have | `mod.item` |
|  | SetHamParamItemInfo, SetHamItemInfo | 2 | other way | a client hears of its weapons in the message `WeaponList`, which a plugin can change |
|  | CreateHamItemInfo, FreeHamItemInfo | 2 | no use | there are no handles to make or free |
|  | get_pdata_cbase, set_pdata_cbase, get_pdata_cbase_safe | 3 | other way | as `get_pdata_int` in `fakemeta` |
| `newmenus` | menu_create, menu_makecallback, menu_additem, menu_display, menu_find_id, menu_destroy, menu_addblank, menu_addtext, menu_addblank2, menu_addtext2, menu_setprop | 11 | have | `Menu`: items, blanks, texts, pages, labels, disabled items |
|  | menu_pages, menu_items, menu_item_getinfo, menu_item_setname, menu_item_setcmd, menu_item_setcall, menu_item_setaccess | 7 | language | the plugin holds its own list of items |
|  | player_menu_info, menu_cancel | 2 | have | `player.open_menu`, `player.close_menu()` |
| `nvault` | nvault_open, nvault_get, nvault_set, nvault_close, nvault_remove | 5 | have | `mod.storage`; `nvault_*` in WASM |
|  | nvault_lookup, nvault_pset, nvault_prune, nvault_touch | 4 | have | class `Vault`: `written`, `set(keep=True)`, `prune`, `touch` |
| `vault` | get_vaultdata, set_vaultdata, remove_vaultdata, vaultdata_exists | 4 | have | `mod.storage` |
| `messages` | message_begin, message_begin_f, message_end, write_byte, write_char, write_short, write_long, write_entity, write_angle, write_angle_f, write_coord, write_coord_f, write_string, emessage_begin, emessage_begin_f, emessage_end, ewrite_byte, ewrite_char, ewrite_short, ewrite_long, ewrite_entity, ewrite_angle, ewrite_angle_f, ewrite_coord, ewrite_coord_f, ewrite_string | 26 | have | `mod.send_message(name, fields, to=)`, temp entities included |
|  | set_msg_block, get_msg_block, register_message, unregister_message, get_msg_args, get_msg_argtype, get_msg_arg_int, get_msg_arg_float, get_msg_arg_string, set_msg_arg_int, set_msg_arg_float, set_msg_arg_string, get_msg_origin | 13 | have | `@mod.hook("user_message", only=name)`: read, change, stop |
| `message_stocks` | user_silentkill, client_printex | 2 | have | `slay`, `chat` |
|  | make_deathmsg | 1 | have | with `send_message` |
|  | dod_make_deathmsg | 1 | other game | another game |
| `cvars` | cvar_exists, get_cvar_pointer, get_cvar_string, set_cvar_string, get_cvar_float, set_cvar_float, get_cvar_num, set_cvar_num, get_pcvar_num, get_pcvar_bool, set_pcvar_num, set_pcvar_bool, get_pcvar_float, set_pcvar_float, get_pcvar_string, set_pcvar_string | 16 | have | `mod.cvar`, `cvar_int`, `cvar_float`, `set_cvar` |
|  | create_cvar, register_cvar, get_cvar_flags, set_cvar_flags, remove_cvar_flags, get_pcvar_flags, set_pcvar_flags, get_pcvar_bounds, set_pcvar_bounds, bind_pcvar_num, bind_pcvar_float, bind_pcvar_string | 12 | have | `mod.register_cvar(name, default, description, min, max, flags)`, `mod.get_cvar`; a `Cvar` reads like a bound variable |
|  | hook_cvar_change, disable_cvar_hook, enable_cvar_hook | 3 | have | `on_change` |
|  | get_plugins_cvarsnum, get_plugins_cvar | 2 | have | `mod.plugins()`, with the cvars of each |
|  | query_client_cvar | 1 | have | `player.query_cvar` |
| `lang` | get_langsnum, get_lang, register_dictionary, lang_exists, CreateLangKey, GetLangTransKey, AddTranslation, LookupLangKey, SetGlobalTransTarget | 9 | have | `load_lang_toml`, `load_lang_amxx`, `tr`, `player.lang` |
| `file` | read_dir, read_file, write_file, delete_file, file_exists, rename_file, dir_exists, file_size, fopen, fclose, feof, fgets, fputs, fprintf, fseek, ftell, fgetc, fputc, fungetc, fflush, filesize, rmdir, mkdir, unlink, open_dir, next_file, close_dir, GetFileTime | 28 | have | text files in the plugin's own folder, permission `files`: `mod.read_file`, `write_file`, `delete_file`, `rename_file`, `list_files`, `file_info` |
|  | fread, fread_blocks, fread_raw, fwrite, fwrite_blocks, fwrite_raw, FileReadInt8, FileReadUint8, FileReadInt16, FileReadUint16, FileReadInt32, FileWriteInt8, FileWriteInt16, FileWriteInt32 | 14 | have | `mod.read_binary`, `mod.write_binary`; the other languages get bytes |
|  | LoadFileForMe | 1 | have | `mod.read_game_file`, `mod.read_game_binary`, permission `game_files` |
|  | SetFilePermissions | 1 | no use | a plugin does not change rights on the disk |
| `sqlx` | all | 30 | tier 2 | needs a new dependency |
| `dbi` | all | 14 | tier 2 | needs a new dependency (older form of `sqlx`) |
| `sockets` | all | 8 | tier 2 | raw sockets: needs its own guard against the server's network; `http_post_json` is there |
| `geoip` | all | 15 | tier 2 | needs a database and a new dependency |
| `regex` | all | 10 | language | Rust, C++ and Go have it; Python here has module `re`, on the engine of the natives |
| `json` | all | 58 | language | `json` of the language; Rust, Go: their libraries |
| `time` | get_time_length | 1 | language | text of a duration |
| `float` | all | 59 | language | numbers of the language |
| `string` | all | 50 | language | strings of the language |
| `string_stocks` | all | 10 | language | strings of the language |
| `sorting` | all | 6 | language | `sort` with a key of the language |
| `cellarray` | all | 29 | language | lists of the language |
| `cellstack` | all | 10 | language | lists of the language |
| `celltrie` | all | 26 | language | dictionaries of the language |
| `datapack` | all | 12 | language | a function keeps its values of the language |
| `textparse_ini` | INI_CreateParser, INI_DestroyParser, INI_ParseFile, INI_SetParseStart, INI_SetParseEnd, INI_SetReaders, INI_SetRawLine | 7 | language | a few lines with `mod.read_file`; or TOML/JSON |
| `textparse_smc` | SMC_CreateParser, SMC_DestroyParser, SMC_ParseFile, SMC_SetParseStart, SMC_SetParseEnd, SMC_SetReaders, SMC_SetRawLine, SMC_GetErrorString | 8 | language | a few lines with `mod.read_file`; or TOML/JSON |
| `gameconfig` | LoadGameConfigFile, GameConfGetOffset, GameConfGetClassOffset, GameConfGetKeyValue, GameConfGetAddress, CloseGameConfigFile | 6 | no use | addresses and offsets of the original libraries |
| `vector` | get_distance, get_distance_f, velocity_by_aim, vector_to_angle, angle_vector, vector_length, vector_distance, IVecFVec, FVecIVec | 9 | language | arithmetic; helpers in the SDK |
| `xs` | all | 83 | language | arithmetic, strings, tasks with values |
| `dodfun + dodstats + dodx + esf + ns + tfcstats + tfcx + tsfun + tsstats + tsx` | all | 323 | other game | other games (Day of Defeat, Natural Selection, Team Fortress, ...) |

### Counts

| | have | language | tier 2 | other way | no use | other game | sum |
|---|---|---|---|---|---|---|---|
| natives and forwards | 580 | 299 | 74 | 60 | 29 | 306 | 1348 |
| stocks | 149 | 145 | 43 | 1 | 25 | 18 | 381 |
| together | 729 | 444 | 117 | 61 | 54 | 324 | 1729 |

All 1348 lines with `native` or `forward` of the include files are in the table. Of 394 lines with
`stock`, 13 are variables and constants and are not counted.

What of tier 2 is asked for most, and what it needs:

| Missing | Number | It needs |
|---|---|---|
| MySQL and SQLite (`sqlx`, `dbi`) | 44 | a new library; class `Vault`, storage and files are there |
| countries of players (`geoip`) | 15 | a data file and a reader for it |
| raw sockets | 8 | a guard for the network of the server; `http_post_json` is there |

The other rows are rare: client events, long jump, bones, kinds of traces, and writing the rules.

The table counts functions. The names `FM_` and `Ham_` are not in it: each stands for a function of
the original that a plugin can hook. A script has put them beside the hooks here, name by name:

| | names | a hook here | a hook that hears a part | another way | missing | nothing to hook |
|---|---|---|---|---|---|---|
| `FM_` | 131 | 37 | 7 | 8 | 14 | 65 |
| `Ham_`, not for other games | 162 | 31 | 0 | 0 | 14 | 117 |

319 more names of `Ham_` are for other games, 11 are fields of a weapon (`mod.item`).

| Hook | Names of `FM_` |
|---|---|
| `spawn_entity` | Spawn |
| `think` | Think |
| `entity_use` | Use |
| `touch` | Touch |
| `blocked` | Blocked |
| `map_key_values` | KeyValue |
| `set_model` | SetModel |
| `entity_sound` | EmitSound |
| `client_connect` | ClientConnect |
| `client_disconnect` | ClientDisconnect |
| `client_put_in_server` | ClientPutInServer |
| `client_command` | ClientCommand, ClientKill |
| `server_activate` | ServerActivate |
| `server_deactivate` | ServerDeactivate |
| `player_pre_think` | PlayerPreThink |
| `player_post_think` | PlayerPostThink |
| `start_frame` | StartFrame |
| `client_userinfo_changed` | ClientUserInfoChanged |
| `update_client_data` | UpdateClientData |
| `add_to_full_pack` | AddToFullPack |
| `run_usercmd` | CmdStart |
| `post_usercmd` | CmdEnd |
| `user_message` | MessageBegin, MessageEnd, WriteByte, WriteChar, WriteShort, WriteLong, WriteAngle, WriteCoord, WriteString, WriteEntity |
| `cvar_changed` | CVarSetFloat, CVarSetString |
| `log_event` | AlertMessage |
| `players_should_collide` | ShouldCollide |

| Hook that hears a part | Names of `FM_` |
|---|---|
| `eng_create_entity` | CreateEntity, CreateNamedEntity |
| `eng_remove_entity` | RemoveEntity, OnFreeEntPrivateData |
| `eng_change_level` | ChangeLevel |
| `eng_client_print` | ClientPrintf |
| `bullet` | TraceLine |

`bullet` hears the traces of bullets, the hooks with `eng_` what plugins do and not what the game does.

| Another way | Names of `FM_` |
|---|---|
| `mod.set_game_name` | GetGameDescription |
| `player.voice`, `player.let_hear` | Voice_GetClientListening, Voice_SetClientListening |
| `mod.set_server_info`, `player.set_info` | SetKeyValue, SetClientKeyValue |
| hook `player_reset_max_speed` | SetClientMaxspeed |
| `add_to_full_pack` and `player.view_entity` | SetView, CheckVisibility |

| Hook | Names of `Ham_` |
|---|---|
| `spawn_entity` | Spawn |
| `entity_take_damage` | TakeDamage |
| `player_trace_attack` | TraceAttack |
| `player_killed` | Killed |
| `think` | Think |
| `touch` | Touch |
| `entity_use` | Use |
| `blocked` | Blocked |
| `map_key_values` | Keyvalue |
| `player_jump` | Player_Jump |
| `player_duck` | Player_Duck |
| `player_pre_think` | Player_PreThink |
| `player_post_think` | Player_PostThink |
| `update_client_data` | Player_UpdateClientData |
| `weapon_deploy` | Item_Deploy |
| `weapon_holster` | Item_Holster |
| `can_have_player_item` | AddPlayerItem, Item_AddToPlayer, Item_AddDuplicate |
| `weapon_primary_attack` | Weapon_PrimaryAttack |
| `weapon_secondary_attack` | Weapon_SecondaryAttack |
| `weapon_reload` | Weapon_Reload |
| `weapon_idle` | Weapon_WeaponIdle |
| `weapon_animation` | Weapon_SendWeaponAnim, CS_Weapon_SendWeaponAnim |
| `player_respawn` | CS_RoundRespawn |
| `player_reset_max_speed` | CS_Player_ResetMaxSpeed, CS_Item_GetMaxSpeed |
| `run_usercmd` | Player_ImpulseCommands |
| `weapon_box_dropped` | Item_Drop |
| `player_blind` | CS_Player_Blind |

Missing: `FM_` PrecacheModel, PrecacheSound, PrecacheGeneric, PrecacheEvent, PlaybackEvent, TraceHull, TraceToss, TraceMonsterHull, TraceModel, TraceTexture, TraceSphere, EmitAmbientSound, CreateFakeClient, RunPlayerMove; `Ham_` TakeHealth, GiveAmmo, RemovePlayerItem, AddPoints, AddPointsToTeam, Item_PreFrame, Item_PostFrame, Item_Kill, Weapon_AddWeapon, CS_Restart, CS_Item_CanDrop, CS_Player_OnTouchingWeapon, Classify, TraceBleed. A hook on every trace
is left out on purpose: the game traces hundreds of times in a frame. Precaching, client events and
the others need a place in the engine or several in the game.

Nothing to hook: questions that change nothing (`FM_Time`, `Ham_IsPlayer`), small steps of the game
(`FM_SetOrigin`, `FM_DropToFloor`), duties of the engine, and the monsters of Half-Life.

For AMX Mod X plugins there are fewer: of `FM_` the server calls 19, and a plugin that registers another one is told in the log.

## 2. Calls that need an answer

### What a read returned before after a write in the same callback

| Written, then read in the same callback | Python | WASM (Rust, C++, Go) |
|---|---|---|
| field of a player or entity (`health`, `money`, `origin`, `velocity`, ...) | old value | old value |
| cvar | old value | old value |
| `mod.storage` | new value | new value |
| vault, leaderboard, menus, language of a player | new value | new value |
| `create_entity` | returns `None`, the id is never told | returns 0, the same |

The reason: a callback gets a copy of the server's state (`EngineSnapshot`), and what it changes is
a list of `EngineOp` that `apply_ops_core` applies after it has returned. Two more things follow
from it:

- One copy serves all plugins of one event and all timers of one frame. The second plugin does not
  see what the first one changed, although it is already applied.
- While a plugin loads there is no engine. Only `RegisterCommand`, `RegisterCustomWeapon` and
  `PrecacheSound` were kept from that time, everything else (`set_cvar`, `create_entity`, ...) was
  dropped without a word. (Done: it is kept until the map starts.)

AMX Mod X plugins do not have the problem: `cs-amxx` hands the engine itself into the Pawn machine.
Its natives act and answer at once; only when the game is not at hand (`DeferredAmxxCsHooks`) do
changes of players wait in a list.

### The model: ask, get the answer, go on

One rule for all languages: **a function that needs an answer runs at once on the live engine; what
the callback changed before is applied first.**

```
callback:  p.health = 50        queued, as today
           e = Entity.create()  1. the queue is applied  2. the function runs  3. the answer comes back
           e.origin = pos       runs at once, as everything on Entity
           t = mod.trace_line() sees e where it stands now
```

**One table.** `cs-mod-host/src/live.rs` has a table: name, permission, function on
`(EngineApi, AmxxCsHooks, GameState)`, arguments and result as values (none, bool, int, float, text,
vector, bytes, list). Python and WASM use the same table, so a function is written once. The part
that `cs-amxx` has already (`find_entity_by_field`, `dll_func`, `key_value`, `make_entity`, the entity
fields of `entvars.rs`, `trace_hull`, view cone) moves out of the natives into public functions of
that crate, which both call.

**Python.** `ModExecContext` gets a borrowed `live` object, `HostBridge` passes it on, the call is an
ordinary Rust call.

**WASM.** A `wasmi::Store` cannot hold a borrowed engine without `unsafe`, which is forbidden here.
So the import stores its request and stops the module with a host error; `TypedFunc::call_resumable`
gives control back to `call_hook`, which has the engine, runs the function and resumes the module at
the same place with the answer. wasmi 2.0.2 has this; a module notices nothing and needs no change.

Compiled modules are kept by the SHA-256 of their file (`compiled.rs`) until no plugin has it any
more. Each has a `wasmi::Engine` of its own, because an engine frees code only when it goes away.
Two new imports are enough for all functions: `live_call(name, args) -> length or -1` and
`live_result(ptr, cap) -> length`. After -1 `live_result` gives the text of the error. The SDKs wrap
them into typed functions.

**Reads after own writes.** *After `p.set_health(50)` a read of `p.health` gives 50, in every
language.* Two parts:

- Fields that are in the copy: the write also changes the plugin's own copy (one function for both
  languages, with the limits the game applies). That covers the old getters without a new call.
- What the game works out itself (`respawn`, `give_item`, `damage`, `slay`) shows after the next live
  call, for example `player.entity.valid`.

After a live call only the entries of the copy that it touched are read again, not the whole copy.
The next plugin of the same event gets a new copy when the one before it changed something.

**Handles.** An entity handle is index and serial number, as `EdictId`. When the entity is gone and
its place is taken by another one, `e.valid` is false and a write is an error, not a change of a
stranger. The old functions with a bare index stay.

### Rules

| Case | What happens |
|---|---|
| Order | queued changes first, in their order, then the live function |
| Hooks | see "Hooks a plugin causes" |
| A fault later in the callback | what a live call has applied stays. Today a fault throws all changes of the callback away; that still holds for what is queued |
| Cost | every live call takes fuel by the work it does (a basic price, more per entity looked at or returned), so that a loop of traces ends like any other loop. Running out of it inside a resumable call is the same fault as today, with the same text |
| While a plugin loads | no engine: a live call is an error that says to use `server_activate`. Queued changes are done when the map starts, or with the next frame when one runs; precache calls are kept for every map, as `precache_sound` is |
| A function called by another plugin (`call_fn`) | the same error; later the caller's engine is passed on, so that it works as in the caller |
| Client modules (`client.wasm`) | no live calls |
| Replay of a fault | (not built yet: the replay refuses live calls) the answers go into the dump (at most 256 and 64 KB); the replay hands them out in the same order. Without an answer left the call is refused and the report says so |
| ABI | only new imports. `ent_create` keeps returning 0; the call with a handle has a new name |

### Hooks a plugin causes

A plugin kills a player, removes the entity whose `think` is running, spawns something, changes the
map. One rule, the same in every language:

1. **What is queued runs right after the callback has returned**, and so do the hooks it causes: in
   full, `pre` may stop the action, for every plugin and for the one that caused it. A plugin that
   slays somebody gets its own `player_killed`.
2. **What a live call causes, while the callback still runs**, reaches the other plugins at once and
   in full. The plugin that is waiting for the answer is never entered a second time. It gets the
   `post` phase right after its callback has returned, in the order things happened, with the values
   they had then. Its `pre` phase is left out: there is nothing left to stop.
3. **Depth.** At most 4 levels of hooks inside each other, and at most 256 hook calls that follow
   from one event. What comes after that still happens, but no hook is called for it, and the log
   names the plugin once. So two plugins that answer each other's action come to an end.
4. The entity or player may be gone when a late hook arrives: `valid` is false, reads give the empty
   value, writes are errors.

Changing the map is not an action inside a callback: the engine does it after the frame.

AMX Mod X plugins follow the same rule: while one of their natives runs, hooks for them wait and come
as `post` afterwards.

### Order between plugins

Plugins get an event in the order of their priority, then as loaded; the native ones first, then the
AMX Mod X ones. **Plugin B sees what plugin A changed in the same event**, whatever language both are
written in: A's changes are applied before B is called, and B's copy is read again where A changed
something. The same holds for the timers of one frame.

### Speed

A hook that no plugin asks for costs one test of a bit. A plugin that uses no live call makes the same
steps as before; the copy is read again only for the players and entities that the plugin before
changed, and not at all after chat, HUD, menus or sounds.

### Permissions

New ones beside `entities`, `traces`, `messages`, `cvars` and so on:

| Permission | For |
|---|---|
| `client_cmd` | commands on a player's client, and in the name of a player on the server |
| `files` | the folder `data/plugins/<id>/` of the plugin, and changing the named places of the map (`configs/places/<map>.toml`), nothing else |
| `raw_messages` | sending, changing and blocking messages by name, temp entities field by field |

Messages are checked before they go out: name known to the client, fields as that message has them,
at most 192 bytes; models and sprites only if they are precached. Anything else is refused
with the reason.

### How to add a function

Everything new is a live function: one implementation, one line per language. The files are split by
topic (`entities`, `messages`, `cvars`, `clients`, `weapons`, `files`, `round`) in the same way
everywhere, so that work on two topics does not meet.

1. **Server**, `crates/cs-mod-host/src/server_host/live/<topic>.rs`: a line in `FUNCTIONS`, name,
   permission, `Live` or `Load`, and a method of `Call` that reads its arguments (`self.int(0)?`,
   `self.text(1)?`, `self.entity(0)?`), acts on `self.eng` and `self.game`, and gives a `LiveValue`.
   What `cs-amxx` has too belongs into a public function there that both call. Mark what changed:
   `self.touched.entity(index)`, `.client(slot)`, `.cvars = true`, `.all = true`.
2. `Load` is for functions that make sense while the plugin is loaded: they run when the map starts
   and give no answer. All others are an error then.
   What plugins do for many things in one frame gets a function that takes a list (`trace_lines`,
   `ents_set`): most of the time of a live call goes into the call itself. Each byte of the arguments
   costs fuel, and in Rust `live_bytes` reads a long answer without a value for each item.
3. **Python**, `crates/cs-mod-py/src/live/<topic>.rs`: `Method("name", "live_name", &["param"],
   from_live)` under `module`, `player` or `entity`, or an `Attr` of the player; the types into the
   class of the topic in `sdk/python/cs16.pyi`.
4. **Rust**, `crates/cs-mod-sdk/src/live/<topic>.rs`: a function with `ask(host, "live_name", &[..])`.
   Bridge, WASM imports and mock need nothing. **Go**: `sdk/go/cs16mod/live_<topic>.go`. **C++**:
   `sdk/cpp/live/<topic>.hpp`.
5. **Tests**, `crates/cs-mod-py/tests/live_<topic>.rs` with `bench`: `said(&[("id", BODY)], bots,
   seconds)` runs plugins and gives what they noted; `live_order.rs` has an AMXX plugin beside.
6. `docs/MODDING.md`, `CHANGELOG.md`, and the status in the table above.

A new hook is a line in the list of `cs-mod-api/src/abi.rs` with the next free number, only in one
branch at a time, and the same line in `cs16_mod.h`, `cs16_mod.hpp`, `hooks.go` and `cs16.pyi`. The
game calls a method of `CsHookSink`, where `tell` or `tell_stops` gives it to the plugins and costs
one test of a bit when none listens; the fields for Python are in `build_hook_event` of `bindings.rs`.
`HookId::is_called` says in which phase it comes; a number that is only taken is `false` there, and a
plugin that asks for it is told in the log.

`cargo test -p cs-mod-sdk --test cpp_headers` lets the C++ compiler of the machine read the headers
and every plugin in C++, and compares the numbers of the hooks in all languages. Without a compiler
the first part is skipped.

The names of the permissions `client_cmd`, `files` and `raw_messages` are there already.

## 3. Order of work

1. Two bugs: storage only in memory; errors of plugins not in the server's log. `player.is_bot`.
2. The live call through all languages with entities (fields, create, find) and traces.
3. Tier 1 in this order: entities, precache, messages, cvars, client commands, events and player
   fields, weapon entities, files.
4. New classes: Skins, PlayerClass, GameMode, Hud channels, Zone, Shop, Scheduler, PlayerData.

Tier 2 is a list only: SQL, sockets and geoip need new dependencies; hostages, armoury, hit zones,
client events and fake clients are rarely used.

## Functions for tools

`mod.trace_texture`, `entity.maker()` and `mod.call_times()` (topic `looking`), the named places of
a map (topic `places`) and typed Python lines (`-pyconsole`) are described in
[MODDING-TOOLS.md](../MODDING-TOOLS.md). Of each call only its length is taken, for the line in the
log about calls above 100 ms (`server_host/slow.rs`); a table of them is kept only while somebody
asks for it. Only typed Python lines have a limit of time (50 ms). Other calls have none: on a slow
or busy computer it would cut good plugins.

The runner of plugin tests (`crates/cs-server/src/test_plugin`) uses three functions that nothing on
a running server calls: `Server::outside_frame` gives the game and the engine between two frames,
`ModdedGame::call_for` does a live call as a plugin, and `ModdedGame::settle` does what a callback
leaves behind. A test in Python stands still in the middle of a function while the server goes on:
`cs_mod_py::runtime::testing` takes the interpreter out of the plugin for the test and puts it back
for as long as the server runs, so timers and hooks of the same plugin work meanwhile.

## New classes

Things AMX Mod X never had. The rules are the same for all of them:

- The logic is on the server, once. Each language has only thin wrappers over live calls, with the
  same names. State belongs to a plugin and ends with it: unload, reload and a fault all give back
  what the class had changed.
- A class is declared while the plugin is loaded (`When::Load` calls, done at map start) and used
  in callbacks.
- The server calls the plugin back through one entry for all classes, `call_back(id, flags)`, with
  the arguments as `LiveValue`s. The language gives the id when a function goes into a live call,
  and the server says when it will not use it again, so nothing is left over.
- Everything is shown with what the original client has: `ShowMenu`, `TE_BEAMPOINTS`, game texts,
  `models/player/<name>/<name>.mdl`.

### Orders for bots (permission `entities`): have

`player.bot_go(pos)`, `bot_hold(pos)`, `bot_attack(target)`, `bot_follow(leader)`, `bot_free()`,
`bot_buy(item)` and `player.bot_task`. The order is kept in `crates/cs-game/src/bot_orders.rs`, above
what the bot thinks itself, and reaches its legs and where it looks, not its aim.

### Scheduler (permission `timers`)

1. `after(seconds, func)`, `every(seconds, func, times=0)`, `next_frame(func)`; `times=0` is without end.
2. The answer is a task: `cancel(task)`, `change(task, seconds)`, `exists(task)`, `left(task)`.
3. `name="x"` names it: a new task takes the place of the old one with this name, and the name works where a task does.
4. `player=p` binds it: the function gets the player, and the task ends when they leave.
5. Tasks end with the map. `keep=True` goes on with the time that was left.
6. 512 tasks per plugin, then an error and not silence. The 256 timers of all plugins stay as they are.
7. The shortest time is one frame; a task that is late runs once, it does not catch up.
8. In Python `@tasks.every(30)` is a decorator, too.

### PlayerData (permission `storage`)

1. `PlayerData(points=0, skin="")` declares fields with defaults; the default gives the type.
2. `data[player].points += 10` reads and writes; other languages have `get`, `set`, `add`.
3. The key is the id the server gives (`player.steamid`). Bots, LAN players and the player at the machine have none: values until they leave; `data.saved(player)` is false and the log says it once.
4. Each plugin has its own; `PlayerData("bank", points=0)` is shared by all plugins that use the name.
5. Everything is read when the plugin starts, so values are there before a player spawns.
6. A change is written by the thread of the storage, at most every 2 s, never in the frame.
7. A file `players-<plugin>.json` or `shared-<name>.json` beside `plugin-<id>.json`, with its limit of 16 MB.
8. A field whose type has changed starts with its default; a field that is gone stays in the file.
9. Text up to 255 bytes, whole numbers, numbers, yes or no. A wrong type or field name is an error.

### Zone (permission `entities`)

1. `Zone("shop")` is a name; a map has any number of places with it.
2. `on_enter(player)`, `on_leave(player)`, `on_inside(player)` once per second (`every=`).
3. `zone.add(corner, corner)` makes a box, `zone.add_round(center, radius, height)` a round place, both until the map ends.
4. `zone.resize(place, radius, seconds, center)`: a round place shrinks, grows and wanders.
5. The boxes with this name in the places file of the map belong to it, too. The editor in the game writes that file.
6. A player is inside when their box touches the box, or their middle is in the round place. Their way in each command counts, with the exact time (`zone.time()`); a teleport is no way.
7. Death and disconnect count as leaving.
8. `zone.has(player)`, `zone.players()`, `zone.places()`, `zone.remove(place)`.
9. `zone.show(player, seconds, color)` draws the nearest edges with beams for one player.
10. A server without a zone does nothing for this.

### Prop (permission `entities`)

1. `Prop("models/w_c4.mdl", solid=True)` is a kind, made while the plugin is loaded: models must be precached before the map starts.
2. `prop.add(place, yaw)` puts one into the world and gives the entity; 512 for each plugin.
3. `on_touch(player, entity)` once for each visit, `on_use(player, entity)` with the key E, `on_arrive(entity)`.
4. `prop.move(entity, points, seconds, loop, turn)`: a curve through all points at the same speed. Players go through a solid thing while it moves and as long as they are in it: it is solid again when nobody is inside.
5. `prop.animate(entity, name, speed)`, `prop.stop(entity)`, `prop.all()`, `prop.clear()`.
6. They go when a round starts (`keep=True` stays), with the map and with the plugin.

### Camera (permission `entities`)

1. `camera.fly(player, points, seconds, look_at, loop)`: the curve of `Prop.move`; `look_at` is a place, an entity or nothing (ahead).
2. `camera.stop(player)`, `on_end(player)` when the way is over.
3. The view goes back to the player at the end, at `stop` and with the plugin, and is set again after a new life.

### Shop (permission `menus`)

1. `Shop("Shop", command="/shop")`, then `@shop.item("100 HP", 1000)` over a function that gets the buyer.
2. The money is taken first; a function that returns `False` or a text gives it back, and the text is shown.
3. `per_round=1`, `per_map=3` limit a player; `team="ct"`, `player_class="Zombie"` say who sees the item as open.
4. `currency=(data, "points")` takes the money from a field of PlayerData; without it from the game.
5. The menu shows prices and why an item is closed (too expensive, limit, team).
6. Only living players buy, unless `dead=True`.
7. `shop.show(player)`, `shop.buy(player, "100 HP")`.
8. Several plugins may have shops with their own commands; a command that is taken is an error.

### Skins (permission `entities`)

1. `Skins()`, `skins.add("Pirate", "pirate", team="t")`: a player model by its folder name.
2. `skins.weapon("Gold", "ak47", view="models/v_gold.mdl", held="models/p_gold.mdl")`.
3. `access="t"` needs an admin flag; `player_class="Zombie"` belongs to a class.
4. One menu `/skins` for all plugins: teams see what they may use, "default" is always there.
5. The choice is remembered with PlayerData and comes back at the next spawn.
6. Models are precached at map start. A file that is missing is named in the log and the skin is not in the menu.
7. The count against the 512 models of the engine is known; from 90 % on the log warns.
8. `skins.set(player, name)`, `skins.get(player)`.
9. A class with its own model goes before the skin.

### PlayerClass (permission `entities`)

1. `PlayerClass("Zombie", health=1500, speed=280, gravity=0.7, model="arctic", glow=(0, 200, 0), knife_damage=60, weapons=[])`; the knife is always allowed.
2. `zombie.give(player)`, `zombie.take(player)`, `zombie.has(player)`, `zombie.players()`.
3. Everything comes back at every spawn; `keep=False` ends the class with the life.
4. Weapons that are not allowed cannot be picked up or bought, and are taken away when the class begins.
5. `@zombie.on_begin`, `@zombie.on_end`, `@zombie.on_spawn`.
6. `@zombie.ability("Leap", key="use", cooldown=5)`: the function gets the player; `False` does not start the cooldown.
7. `menu="/class"` puts it into a menu of all classes with this command; the choice counts from the next spawn.
8. Speed is held against the game's own changes at weapon switches.
9. A plugin that ends gives its players back to the game.

### GameMode (permission `entities`)

1. `GameMode("Infection", countdown=10)`, `mode.start()`, `mode.stop()`, `auto=True` starts with the map.
2. `mode.side("zombies", zombie, team="t", first=1, text=, sound=)`: a side is a class and a team; `first` players begin on it, chosen by the server after the countdown.
3. While it runs the game's own round ends are off (`round_ends=True` leaves them on); they come back at its end, whatever ended it. It does this with the hooks 65 and `round_end`, not with a flag in the rules.
4. The time of the round is the mode's, too: it ends the round a quarter of a second before the game would.
5. `on_round`, `on_countdown(left)`, `on_begin`, `on_infect(player, by)`, `on_end(winner)`.
6. `mode.win("zombies", text, sound)` ends the round; `mode.put(player, "zombies")` converts.
7. `last_side_wins`, `time_wins="humans"`, `respawn=3`, `respawn_as="zombies"`, `infect=True`.
8. Before each round both teams get as many players, because one team alone has too few places to start from.
9. One mode runs at a time; a second `start` is an error that names the first.

### Hud (permission `messages`)

1. `Hud("score", x=0.02, y=0.2, color=(0, 255, 0), priority=5)` is a named text; `show(player, text, seconds=5)`, `player=None` is everybody.
2. The client has four channels. The server gives them out per player, so two texts never take each other's place.
3. A text that is shown again keeps its channel, so it does not blink.
4. When all four are taken, a text with a higher priority takes the one with the lowest; the other gets `False` and waits for a place.
5. `clear(player)` frees the channel; so does the end of the time.
6. `fade_in`, `fade_out`, `effect`.
7. Plugins that name a channel themselves with the old functions keep it; the server gives out what they do not use.
