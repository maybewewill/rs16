# Modding guide

Online portals: [Docs & API (`/docs/`)](https://maybewewill.github.io/rs16/docs/) · [Python Playground (`/playground/`)](https://maybewewill.github.io/rs16/playground/) · [Plugin Hub (`/mods/`)](https://maybewewill.github.io/rs16/mods/)

`rs16` runs **Python 3**, **Rust**, **C++20**, **Go/WASI**, and legacy **AMX Mod X (`.amxx`)** plugins side-by-side on `cs-server`, `cs-local`, and `cs-web`. Each plugin is sandboxed with fuel and memory caps (`.amxx`: fuel, and the limits of section 6); a fault isolates only that plugin and writes a replayable dump to `logs/mod_faults/`.

Do you come from AMX Mod X? Leaving out other games, its include files offer 1405 functions, events and helpers. 1173 of them are here for Python, Rust, C++ and Go, under other names or as part of the language, 115 are done in another way or have no use here, and 117 are missing, 67 of those for databases, sockets and countries. [The comparison](dev/plugin-core.md) names what to use instead of each.

Tools for writing plugins, such as Python on the server console: [MODDING-TOOLS.md](MODDING-TOOLS.md).

---

## Built-In Plugins (`configs/plugins.toml`)

Build and validate all 16 plugins with `cargo xtask mod build`. It also replaces the `.wasm` files beside the sources; with `--as-is` it packs those that are there.

| Category | Plugin | Language | Summary |
|---|---|---|---|
| Standard | `mods/std/admin` | Rust WASM | RBAC admin commands (`amx_kick`, `amx_ban`, `amx_slay`, `amx_slap`, `amx_map`, `amx_csay`) |
| Standard | `mods/std/mapmanager` | Go / WASI | `rtv`, `nominate`, `timeleft`, `nextmap`, end-of-map vote |
| Standard | `mods/std/statsx` | Rust WASM | Persistent `/rank`, `/top15`, `/me`, `/hp` leaderboard |
| Standard | `mods/std/restmenu` | C++20 WASM | Weapon restriction menu (`CanBuyItem`) |
| Community | `mods/community/resetscore.py` | Python 3 | `/rs`, `/resetscore` with VFX aura and EN/RU i18n |
| Community | `mods/community/vip_system.py` | Python 3 | VIP flags, bonus armor/money, round menus, custom weapons |
| Community | `mods/community/afk_control.py` | Python 3 | Idle detection, bomb transfer, spec/kick |
| Community | `mods/community/damager_and_parachute.py` | Python 3 | HUD hit-damage indicator and `+use` parachute |
| Community | `mods/community/antiflood_admanager.py` | Python 3 | Chat flood protection and timed announcements |
| Gamemode | `mods/gamemodes/semiclip` | C++20 WASM | Teammate pass-through + fade |
| Gamemode | `mods/gamemodes/csdm` | Rust WASM | Deathmatch instant respawn, weapon menu, spawn protection |
| Gamemode | `mods/gamemodes/gungame` | Rust WASM | 26-level weapon ladder, knife steal, turbo |
| Gamemode | `mods/gamemodes/zombie_plague` | Rust WASM | Infection rounds, three classes of zombies, frost grenades, laser mines, shop |
| Gamemode | `mods/gamemodes/retakes` | Rust WASM | 3T vs 4CT A/B post-plant scenarios, `/guns`, AWP cap, scramble |
| Gamemode | `mods/gamemodes/multi_1v1.py` | Python 3 | Multi-arena 1v1 ladder, `/guns`, Elo `/top1v1` & `!rank` |
| Gamemode | `mods/gamemodes/timer.py` | Python 3 | Clock for `kz_`, `bhop_`, `surf_`, `deathrun_`: buttons or `/edit` boxes, `/cp` `/tp`, `/top` for each map |

`maps = ["kz", "bhop"]` in an entry loads the plugin only on maps whose name begins with `kz_` or `bhop_`.

---

## 1. Python 3 (`mods/*.py`)

The server has its own Python (`cs-mod-py`): nothing to install, nothing to compile. Put `.py` files into a folder and start the server with `--mods-dir <folder>`, or name them in `configs/plugins.toml`. A server you build yourself needs `--features mod-py`. Edits hot-reload in `< 5 ms` with `sv_mod_autoreload 1` while keeping `mod.storage`. Type stubs: [`sdk/python/cs16.pyi`](../sdk/python/cs16.pyi).

```python
from cs16 import mod, vfx, Color, HookAction

@mod.info(id="hello_vip", version="1.0.0", permissions=["entities", "messages", "vfx", "admins", "commands"])
def _meta(): pass

@mod.chat_command("/rs", "/resetscore")
def cmd_rs(player, args):
    player.reset_score()
    player.chat(f"{Color.GREEN}[RS]{Color.DEFAULT} {player.tr('RS_DONE', name=player.name)}")
    return HookAction.SUPERCEDE

@mod.hook("player_take_damage", phase="pre")
def on_damage(ev):
    if ev.attacker and ev.attacker.has_flag("t"):
        ev.damage = ev.damage * 1.15
        return HookAction.OVERRIDE
    return HookAction.CONTINUE
```

An error ends the callback it is in, and what the callback did before it stays done. The plugin goes on, with its other callbacks and its timers. The server's console shows the file, the line and the message; the same place once in five seconds, with the number of errors left out. A call without the permission it needs is an error too, and so is a name that does not exist (`player.is_bto`). 100 errors within ten seconds pause the plugin (a call that used up its fuel counts as ten); `mod_reload <id>` starts it again. A call also ends when it takes longer than 2.5 seconds with the usual fuel, a second more for each million; what the game itself needs in it does not count. An error in `on_init`, or outside of all functions, means that the plugin does not start. `player.is_bot` tells bots from people.

The language is Python 3.12, with classes, `match`, generators, closures, decorators and type hints, and these modules: `abc`, `bisect`, `collections`, `contextlib`, `copy`, `dataclasses`, `datetime`, `enum`, `functools`, `heapq`, `itertools`, `json`, `math`, `operator`, `random`, `re`, `statistics`, `string`, `textwrap`, `time`, `types` and `typing`. It is our own, written in Rust, because a plugin must not reach the files or the network of your computer, nor stop the server. So `open`, `eval`, `time.sleep`, `async` and modules such as `os`, `socket` or `threading` are not there, and the error says what to use instead. What else differs from the Python of python.org is in [differences.txt](../crates/cs-mod-py/tests/python/differences.txt).

---

## 2. Rust WASM (`cs-mod-sdk`)

```bash
cargo xtask mod new my_gamemode --lang rust
cargo xtask mod build
```

```rust
use cs_mod_sdk::{
    CustomWeaponBuilder, HookAction, HookId, HookPhase, HostBridge, Player, cs_mod_hook,
    cs_mod_init, vfx, weapon_id,
};

cs_mod_sdk::cs16_wasm_host_bridge!();

#[cs_mod_init]
pub fn init_mod(host: &mut impl HostBridge) -> i32 {
    CustomWeaponBuilder::new("golden_ak47", weapon_id::AK47)
        .display_name("Golden AK-47")
        .damage_mult(1.5)
        .clip_size(35)
        .register(host);
    host.hook_register(HookId::PlayerSpawn, HookPhase::Post, 0);
    0
}

#[cs_mod_hook(PlayerSpawn, post)]
pub fn on_player_spawn(host: &mut impl HostBridge) -> HookAction {
    let p = Player::new(host.hook_arg_i32(0).clamp(0, 31) as u8);
    p.give_custom_weapon(host, "golden_ak47");
    if let Some(pos) = p.origin(host) {
        vfx::shockwave_ring(host, pos, 180.0, [255, 200, 0, 220], 8, 12, None);
    }
    HookAction::Continue
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init_mod,
    hooks: [(HookId::PlayerSpawn, HookPhase::Post) => on_player_spawn],
}
```

Unit-test natively without running the server via `cs_mod_sdk::MockHostBridge`.

---

## 3. C++20 (`sdk/cpp/cs16_mod.hpp`) & Go/WASI (`sdk/go/cs16mod`)

The headers for C++ are checked by a compiler in our tests, but far fewer plugins have run in C++ than in the other languages. The `server.wasm` files of `semiclip` and `restmenu` in this repository were not made from the C++ source beside them: they are an earlier version of the same plugins in Rust. `cargo xtask mod build` makes them from the source when `clang++` for WASM is installed.

```bash
# C++20 (header-only, no stdlib/RTTI/exceptions)
cargo xtask mod new my_cpp_mod --lang cpp
clang++ --target=wasm32-unknown-unknown -O2 -std=c++20 -nostdlib \
  -Wl,--no-entry -Wl,--allow-undefined -Wl,--export-dynamic \
  -I sdk/cpp mods/my_cpp_mod/main.cpp -o mods/my_cpp_mod/server.wasm

# Go >= 1.24 (wasip1)
cargo xtask mod new my_go_mod --lang go
(cd mods/my_go_mod && GOOS=wasip1 GOARCH=wasm go build -buildmode=c-shared -o server.wasm .)
```

`fuel_per_frame` in `mod.toml` (500000 unless set, 10000000 at most) is what one call of a hook, timer or command may use. A call that needs more ends there with an error; while it loads, a WASM module always has the most. Test with a full server: what loops over players or entities needs more there. A Go module may do four times as much for the same number, because its code is longer; give it the most all the same, because its garbage collector can run inside any call.

Fuel counts steps, not time. A few functions take much longer than they cost: `json.dumps` of a very long list, `mod.save_places()`, `in` on a long text. The server stands still while a call runs. When one takes more than 100 milliseconds, the log says so, once a minute for each plugin: `[shop] timer pay took 312 ms; the server stands still for so long`. Do such work seldom and in parts, a part in each frame.

---

## 4. Shared Platform APIs

| Primitive | Summary |
|---|---|
| `vfx_*` | Protocol 48 `SVC_TEMPENTITY` helpers (`laser_beam`, `shockwave_ring`, `explosion`, `aura_light`, `screen_fade`, etc.) |
| Places (`traces`) | `stand_spot` (where a standing player dropped from a point fits, on a floor, out of walls, water, sky and `trigger_hurt`) and `walk_area` (the spots that can be walked to from a box, with walking distance; in Python `spacing=160` gives fewer, over the whole map); `ent_get_bounds` and `ent_set_angles` under `entities` |
| `CustomWeaponSpec` | Declarative custom `v_`/`p_`/`w_` models, sound, damage, clip, recoil, knockback, and cost |
| `i18n` | `configs/lang/*.toml`, `lang.toml` beside the `mod.toml` of a plugin, AMXX `data/lang/*.txt`; players switch via `/lang en` or `/lang ru` |
| RBAC Admins | `configs/admins.toml` + `users.ini` (`a..z` flags by SteamID, IP, or Name + `_pw`) |
| Paginated Menus | `MenuManager` (`1..7`, `8. Back`, `9. More`, `0. Exit`, `\y`/`\w`/`\r`/`\d`/`\R` styling) |
| Cross-Lang RPC | Synchronous `rpc_export`/`rpc_call` and events across Python, Rust, C++, Go, and AMXX |
| Webhooks | Non-blocking HTTP POST gated by `permissions = ["http:<host>"]` |

### Hooks

All hooks are listed in the generated documentation and in `cs16.pyi`. The newer ones, in Python with the fields of the event and in the other languages with the arguments in this order (`hook_arg_i32`, `hook_arg_f32`, `hook_arg_str`; in Go `HookInt`, `HookFloat`, `HookText`):

| Hook | Phase | Event | Can be |
|---|---|---|---|
| `player_trace_attack` | both | `victim_slot`, `attacker_slot` (-1 none), `hitgroup`, unused, `damage_bits`; `damage`, `direction` | stopped, `damage` and `hitgroup` changed |
| `player_duck`, `player_reset_max_speed`, `player_respawn` (for a new round) | both | `slot` | stopped |
| `weapon_secondary_attack`, `weapon_idle`, `weapon_holster` | both | `slot`, `weapon_id` | stopped |
| `weapon_animation` | both | `slot`, `weapon_id`, `anim`, `predicted` | stopped |
| `buy_attempt` | pre | `slot`, `item_id` | stopped |
| `round_start` | both | `round_num`: the round that starts, 1 for the first of a match, the same before and after the restart; 1 again after `sv_restartround`, on a new map and when the match begins | stopped |
| `round_end_check` | pre | nothing; the game looks whether a dead team has lost. The bomb, hostages, the VIP, who escapes and the end of the time end the round all the same | stopped: the round goes on. Who joins late gets into no other round then, so look every second or two who is dead, and `player.respawn()`. It does nothing for spectators and for who still chooses a team or a look |
| `spawn_point` | pre | `slot`, `team`; set `ev.spot` to an entity, or `Override` with its index | chosen |
| `team_change` | post | `slot`, `old_team`, `team` | |
| `entity_sound` | both | `entity`, `channel`, `pitch`, `flags`; `volume`, `attenuation`; `classname`, `sample`. Every sound that the server makes an entity give, for the game (pain, doors, pickups) or for a plugin. Steps and shots are not among them, as in `FM_EmitSound` of AMX Mod X: the movement and the clients make them | stopped: nobody hears it. For another sound in its place stop it and call `emit_sound`: it goes out when the game is back. The hook of the same plugin does not hear that one, other plugins do |
| `player_blind` | pre | `slot`, `attacker_slot` (-1 unknown), `alpha` (up to 255); `seconds`, `hold`: a flash grenade is about to blind the player | stopped: it keeps its sight |
| `weapon_box_dropped` | post | `entity`, `slot` of the owner (-1 none), `weapon_id`; the box has its model and may get another | |
| `entity_take_damage` | both | `entity`, `inflictor`, `attacker` (none if there is none), `damage_bits`, `takes_damage`; `damage`. For everything that is not a player, by bullets, knives, blasts and the game itself. With `takes_damage` false the game does not hurt the entity (your own `info_target`, a dropped weapon): then only the pre phase comes, and it is for you to do something | stopped, `damage` changed |
| `bullet` | pre | `shooter`, `entity` that is hit (none for the world), `weapon_id`, `hitgroup`; `damage`, `start`, `end`, `normal`. Once for each thing a bullet or pellet hits | stopped: the bullet is gone; or sent on with `mod.redirect_bullet` |
| `client_authorized` | post | `slot`; `authid`, `BOT` for a bot; once for every player and map | |
| `client_cvar_value` | post | `slot`, `request`; `cvar`, `value` | |
| `entity_use` | both | `entity`, `activator` (-1 / `None` unknown), `caller`, `use_type` (0 off, 1 on, 2 set, 3 toggle); `value`; `classname` | stopped |
| `set_model` | both | `entity`; `classname`, `model` | stopped |
| `log_event` | post | `line`, `parts` (`log_parts`: split at quotes and brackets); with the next frame. The game writes the lines of the original: `World triggered "Round_Start"`, `"Ann<3><id><CT>" killed "Bob<4><id><TERRORIST>" with "ak47"`, `Team "CT" triggered "CTs_Win" (CT "1") (T "0")`, the bomb, hostages, chat and more, also with `log off` | |
| `map_key_values` | pre | `ent_index`; `classname`; `keys` (`map_keys`) | keys changed |
| `user_message` | both | `player` (the slot, or -1 / `None` for several), `name`, `values` (`message_args`), `place` | stopped, `values` changed |
| `cvar_changed` | post | `cvar`, `old`, `new`; once a frame, without passwords | |
| `rewound` | post | `seconds`; the game went back in time by so many and goes on from there | |

A plugin that asks for a hook or a phase that never comes is named in the log. When one thing sets off another, the `post` phase of the inner one comes first: a button that switches a camera is told after the camera.

The function of a command in the chat gets `(player, args)` with `args` as **one string** (`"/light az"`: `"az"`; take `args.split()` for the words), the function of a console command gets a **list** of the words.

### Sounds

`player.emit_sound(sample, channel=0, volume=1.0, attenuation=0.8, pitch=100)` and `mod.emit_sound(entity, sample, ...)` (permission `sound`; `precache_sound` it while the plugin is loaded). `attenuation` 0 is heard everywhere, 4 only close by. `pitch` is 1 to 255: below 100 lower and slower, above it higher and faster. A new sound ends the one before on the same channel of the entity (0 to 7), except on 0. Rust: `Sound::new("own/a.wav").pitch(140).emit(host, player)`, C++: `cs16::Sound("own/a.wav").pitch(140).emit(player)`, Go: `Sound{Sample: "own/a.wav", Pitch: 140}.Emit(player)`; they also say whether the sound went out (in the hooks in the middle of the game: whether it will). Other plugins hear of it in `eng_emit_sound` and can stop it; `entity_sound` hears the sounds of the game, too.

`think`, `touch`, `entity_use`, `entity_sound`, `set_model`, `spawn_entity` and `map_key_values` come for every entity. Name the classes you want, then the server does not call the plugin for the others: `@mod.hook("touch", only="my_field")`, in Rust `only_class(host, HookId::Touch, "my_field")`, in Go `ClassOnly`, in C++ `class_only`, while the module is loaded; the permission is `entities`. For `log_event` the name is a part of the line: `@mod.hook("log_event", only="Round_Start")`.

### Every field of a command and of what a client sees

Three hooks give the whole structure they are about: `e.fields.name` in Python to read and write, `fields::get(host, "name")` and `fields::set` in Rust, `Field` and `SetField` in Go, `field` and `set_field` in C++. The permission is `entities`.

```python
@mod.hook("add_to_full_pack", 1, only="player")
def pack(e):
    e.fields.renderamt = 80        # only this viewer sees it
    e.fields.rendermode = 5
```

- `run_usercmd`, to change before (phase 0): `lerp_msec`, `msec`, `viewangles`, `forwardmove`, `sidemove`, `upmove`, `lightlevel`, `buttons`, `impulse`, `weaponselect`, `impact_index`, `impact_position`.
- `update_client_data`, what a client is told of its own player, to change after (phase 1): `origin`, `velocity`, `viewmodel`, `punchangle`, `flags`, `waterlevel`, `view_ofs`, `health`, `in_duck`, `weapons`, `time_step_sound`, `duck_time`, `swim_time`, `waterjumptime`, `maxspeed`, `fov`, `weaponanim`, `weapon_id`, `ammo_shells`, `ammo_nails`, `ammo_cells`, `ammo_rockets`, `next_attack`, `pushmsec`, `deadflag`, `physinfo`, `iuser1`, `iuser2`, `iuser3`, `iuser4`, `fuser1`, `fuser2`, `fuser3`, `vuser2`, `vuser3`, `vuser4`.
- `add_to_full_pack`, what `viewer` is told of an entity, to change after (phase 1): `entity_type`, `number`, `origin`, `angles`, `modelindex`, `sequence`, `frame`, `colormap`, `skin`, `solid`, `effects`, `scale`, `eflags`, `rendermode`, `renderamt`, `rendercolor`, `renderfx`, `movetype`, `animtime`, `framerate`, `body`, `controller`, `blending`, `mins`, `maxs`, `aiment`, `owner`, `friction`, `gravity`, `spectator`, `weaponmodel`, `gaitsequence`, `basevelocity`, `usehull`, `startpos`, `endpos`, `impacttime`, `starttime`, `iuser4`. `entity_type` and `number` are only to read. Name the classes you need with `only`: the hook comes for every entity, viewer and frame.

A model (`modelindex`, `weaponmodel`, `viewmodel`) can be given by its name. What the original client could not draw is refused. On the server nothing changes.

### Where a player looks

`player.view_angles` is where the player looks (pitch, with down as more; yaw; roll), `player.look_dir` the way there as a vector of length one, for a jump forward or something thrown; `player.aim_origin` is the point it aims at, and `player.set_angles(...)` turns it. In Rust `view::angles` and `view::look_dir`, in Go `player.ViewAngles` and `LookDir`, in C++ `view_angles` and `look_dir`.

### What a player looks through

`player.camera("behind")` shows the player itself from outside, `"left"` over its shoulder, `"above"` from above; `player.camera(None)` ends it. `player.view_entity = entity` lets it look through any entity that has a model, until the entity is gone; `None` gives its own eyes back. Both last over a spawn. In Rust `view::camera`, `view::attach` and `view::reset`, in Go `player.SetCamera`, `AttachView`, `ResetView`, in C++ `set_camera`, `attach_view`, `reset_view`. The permission is `entities`.

### Who hears whom

`player.voice` changes the rules of the game (`sv_alltalk`, teams, the dead) for one player: 0 by the rules, or a sum of 1 (nobody hears it), 2 (everybody hears it) and 4 (it hears everybody). `player.let_hear(other, True)` or `False` decides for these two first, `None` leaves it to the rest. It counts within 0.3 seconds and until the player leaves. What a player muted with its own client stays muted for `let_hear`, but not for 2 and 4 of `voice` (as with `set_speak` of AMX Mod X). The permission is `entities`. Rust: module `voice`, Go: `SetVoice`, `LetHear`, C++: `set_voice`, `let_hear`.

### What the server says about itself

`mod.server_info(key)` and `mod.set_server_info(key, value)` are the console command `serverinfo`: what a server browser and everybody else can ask for. A cvar of the same name changes with it; passwords and keys that begin with `*` are refused, and so is what `player.set_info` refuses; there is room for 512 bytes in all. `mod.local_info` and `mod.set_local_info` are `localinfo`, which only the server and its plugins see (AMXX: `get_localinfo`, `set_localinfo`); it lasts over map changes. `mod.is_map_valid(name)` says whether the server has a map. The permission is `cvars`. Rust: module `server`, Go: `ServerInfo`, `LocalInfo`, `IsMapValid`, C++: `server_info`, `local_info`, `is_map_valid`.

`mod.set_game_name("Zombie Escape")` changes what the list of servers shows as the game, until the plugin is unloaded (permission `cvars`); `mod.game_name()` reads it. `mod.is_dedicated_server()` is false in a game that a player hosts in its own client. `@mod.on_pause` and `@mod.on_unpause` (permission `timers`) are functions that hear that their own plugin is paused with `mod_pause` or in the web admin, and that it goes on: to take its entities away and bring them back. The plugin is paused with the next frame, after its function has run; it cannot take that back with a `mod_unpause` of its own.

### Hostages, weapons in the map and dropped boxes

- `e.hostage()` of a `hostage_entity` has `number`, `leader` (whom it follows), `last_use` and `next_use`; `e.set_hostage_leader(player)` lets it follow somebody, `None` nobody, and `e.set_hostage_next_use(mod.time + 5)` keeps players from using it.
- `e.armoury()` of an `armoury_entity` has `item` and `count`, `e.set_armoury(28, 5)` puts five AK-47 there.
- `e.box_weapon()` of a `weaponbox` has the `id` and the `clip` of the weapon in it.
- `mod.give_knives(False)` lets players spawn without a knife until the map changes, `mod.knives_given()` asks.

Reading needs no permission, changing `entities`. The other languages have the same: `live::things` in Rust, methods of `Entity` in Go, `live/things.hpp` in C++.

### What the game knows of a weapon

`mod.item("ak47")`, `mod.item(28)` or `mod.item("item_kevlar")` gives the number, the entity class, the names of the buy command, the kind (`rifle`, `pistol`, `equipment`...), the price, the price and the rounds of a clip, the size of the clip, the reserve, the ammo, and the place in the HUD. It is `None` for a name the game does not know. No permission is needed. Rust: `live::items::item(host, "ak47")`, Go: `FindItem("ak47")`, C++: `item("ak47")` and `read_item`.

### Which plugins there are

`mod.plugins()` lists the plugins of the server in every language, those of AMX Mod X last. Each has `id` (the file name of an AMXX plugin), `title`, `version`, `language`, `status` (`running`, `paused`, `stopped`, `error`; one that did not load is not there) and `cvars`, the names of the cvars it made. No permission is needed. Rust: `live::plugins::plugins(host)`, Go: `Plugins()`, C++: `plugin_at(number)`.

### Which parts a shot can hit

`mod.let_hit([1])` lets the shots of everybody hit only heads, `mod.let_hit([], attacker=p)` lets those of one player hurt nobody, and `target=` does it for one victim. A shot that meets a closed part ends there, as in AMX Mod X: it does not go on to somebody behind. The numbers are the hit groups: 0 the rest, 1 head, 2 chest, 3 stomach, 4 left arm, 5 right arm, 6 left leg, 7 right leg. `mod.let_hit()` opens every part again. A rule for everybody is also for who joins later; one for a player, as attacker or as target, ends when they leave. All of them end with the map, and those of a plugin when it is unloaded or loaded again. Of the rules of one plugin the last one that fits counts, and `mod.let_hit()` takes back only its own: a shot hits what every plugin allows. `p.can_hit(target)` is the list that counts now. Rust: `live::hits`, Go: `LetHit`, `player.CanHit`, C++: `let_hit`, `can_hit`.

### The menu a player looks at

`player.open_menu` is `None`, or it has `plugin` (the id of the plugin that shows it, the file name of an AMXX plugin, `None` for the game), `title` and `page`. Ask before you show a menu that nobody asked for. `player.close_menu()` closes it, and its plugin hears it as if the player had left the menu; the panels of the game for team, class and the buy window stay. When the game or another plugin shows a menu over that of a plugin, also as a plain message `ShowMenu`, it hears the same with the next frame, but only once a second for each player, and the keys go to the new one. The permission is `menus`. Rust: `player.open_menu(host)`, Go: `player.OpenMenu()`, C++: `open_menu(player)`.

### Entities, traces and the order of things

`player.entity`, `mod.entity(index)`, `mod.entities("func_door")`, `mod.entities_in_sphere(origin, radius)` and `mod.create_entity("info_target")` give entities, whose attributes are all fields of the original's `entvars_t`, to read and to write. `mod.trace_line` and `mod.trace_hull` say where a line or a box stops and at what. In Rust it is `Entity` with `get` and `set`, `trace_line` and `trace_hull`, in Go `Entity`, `TraceLineFull` and `TraceHullFull`, in C++ `live.hpp`.

Many at once: `mod.trace_lines([(start, end), ...])` gives a list of traces, and `mod.set_entities(["origin", "velocity"], [(e, origin, velocity), ...])` sets the same fields of many entities and gives back those that are gone. One call for all is much cheaper than one call for each: in a plugin in Rust, 480 traces in one frame cost 1.0 ms instead of 2.7, and two fields of 60 entities 0.1 ms instead of 1.0. Rust and C++ have the same names, Go `TraceLines` and `SetEntities`. `mod.contents_at([place, ...])` says where water is.

`entity.tie()` lets an entity go together with the plugin: when it is unloaded, loaded anew or stopped by an error.

`entity.goes_back()` lets an entity of a plugin go back in time with the game (`Rewind`, below): it is again where it was, with all its fields, and is there again if it was removed since. Without it, it stays as it is. Go: `GoesBack`.

`mod.redirect_bullet(start, direction)` in the hook `bullet` lets the bullet go on from another place instead of hitting (permission `weapons`). It keeps the distance it has left and loses damage over the whole way. The hook comes again for what it hits there, at most 8 times for one bullet, so that two portals cannot hold it for ever. A mirror:

```python
@mod.hook("bullet", 0)
def mirror(ev):
    if ev.entity and ev.entity.targetname == "mirror":
        flown = [b - a for a, b in zip(ev.start, ev.end)]
        into = sum(f * n for f, n in zip(flown, ev.normal))
        away = tuple(f - 2 * into * n for f, n in zip(flown, ev.normal))
        mod.redirect_bullet(tuple(e + n for e, n in zip(ev.end, ev.normal)), away)
```

```python
@mod.chat_command("/lamp")
def lamp(player, args):
    e = mod.create_entity("info_target")
    e.origin = mod.trace_line(player.origin, player.aim_origin, skip=player).end
    e.model = "models/w_c4.mdl"
    e.owner = player
    e.nextthink = mod.time + 5

@mod.hook("think")
def on_think(ev):
    if ev.entity.model == "models/w_c4.mdl":
        ev.entity.remove()
```

- These calls are answered at once, in the middle of the callback, and everything the callback asked for before them is done first. Without them the changes of a callback (`player.slay()`, `player.armor = 50`) are done when it returns. What was written is what a read gives, in both cases; what the game works out itself (dead after `slay`) shows after the next call of this kind. What such a call has done stays done if the callback fails later.
- While the plugin is loaded there is no map yet. `create_entity` then waits for the start of the map and gives no entity; other calls of this kind are an error that says so. Set things up in the hook `server_activate`.
- An entity that is gone stays gone: `valid` is false and a write is a `ValueError`, also when a new entity has its place. Of a gone entity `origin`, `velocity`, `health`, `flags` and `classname` are empty; to read another field is an error. What the game of a player cannot use is refused with the reason: a model that was not precached, `solid 4` without a brush model, a `movetype` that does not exist.
- `entity_sound`, `set_model` and the `pre` phase of `user_message` come in the middle of something the game does. What a plugin does to the game there is done when the game is back; what the game would have to answer (`player.weapon().clip`, `player.open_menu`, `mod.round`) is a `RuntimeError` there that says so. A plugin is not asked about the sounds and models it causes in these hooks itself, nor what a function of another plugin causes that it has called; other plugins are, but no plugin twice in such a chain, so that answers to answers end. More than 4096 answers to answers in one frame are not asked about at all, and the log names the plugins. That goes for the texts it sends (`player.chat`, `player.print`), too; only what `mod.send_message` sends there goes out at once, and no plugin is asked about it.
- What a plugin causes calls the hooks of all plugins, wherever it was caused. The plugin itself hears of it (`post` phase) when its callback is over, never in the middle of it. So its own `pre` hook cannot forbid what one of its callbacks causes before a later call of this kind: do such a thing (`player.damage()` in a mode with its own `round_end_check`) last in the callback, and the `pre` hook is asked as well. Hooks go four deep at most and 256 calls for one event; what comes after that happens without hooks, and the log names the plugin. Of what one of its own callbacks causes a plugin hears in the order in which it came, up to 1024 hooks, and up to 256 more that its hooks cause in answer.
- Plugins get an event in the order of `priority`, then as they were loaded, AMX Mod X plugins last. Each sees what the one before it changed.

### What the game does with an entity, and what it sees

```python
@mod.chat_command("/blast")
def blast(player, args):
    mod.radius_damage(player.aim_origin, 100, 300, attacker=player)

@mod.chat_command("/open")
def open_doors(player, args):
    for door in mod.entities("func_door"):
        door.use(player)
    for other in mod.players():
        if other != player and player.can_see(other):
            player.chat(f"You see {other.name}")
```

- `ent.damage(amount, attacker, inflictor, bits)` hurts a player, a hostage or a breakable as the game does, with the armour, the teams and the hooks of all plugins. `mod.radius_damage` is the blast of a grenade: less far away, through walls, not in or out of water.
- `ent.use(by, how, value)`, `ent.touch(other)` and `ent.think()` let the game do what the entity does when it is used, touched or when its time has come. They are not for players.
- `ent.drop_to_floor()` puts it on the floor at most 256 units below, `ent.walk(yaw, distance)` moves it a step over the ground, stairs too. Both say whether it worked.
- `ent.play("walk", speed=1.0)` plays a sequence of the model, `ent.find_sequence(name)` tells about it, `ent.set_controller(0, 45)` turns a part of the model, `ent.model_box(sequence)` is the box around it. They read the model file on the server; a model without sequences is an error.
- `player.can_see(other)` is true when no wall is between them, `player.in_view_cone(point)` whether the point is in front of the player. Together they are "does it see it now". Both work for entities, too.
- All of this needs the permission `entities`. In Rust it is in `live::acts` and in `Entity`, in Go methods of `Entity` and `Player` and `RadiusDamage`, in C++ functions in `live/acts.hpp`.

### The map and its light

The hook `map_key_values` comes for every entity of the map before it is made. `ev.keys` has its keys, `mod.set_map_key(key, value)` changes or adds one and with `None` takes it away. The class stays; to leave an entity out, stop it in `spawn_entity`. `mod.set_lights("b")` makes the whole map dark, letters after each other make it flicker, `None` gives it its own light back. Both need the permission `entities`.

```python
@mod.hook("map_key_values")
def slow_doors(ev):
    if ev.classname == "func_door":
        mod.set_map_key("speed", "20")
```

### Messages of the game

With the permission `raw_messages` a plugin sends every message the original client knows, by its name and value by value. With `messages` it hears of those the game and other plugins send; to change one takes `raw_messages` again.

```python
@mod.chat_command("/cold")
def cold(player, args):
    mod.send_message("StatusIcon", [1, "dmg_cold", 0, 100, 255], to=player)
    mod.send_message("temp_entity", [27, player.origin, 20, 0, 100, 255, 50, 10], to=player.origin)

@mod.hook("user_message", only="DeathMsg")
def no_headshots(ev):
    mod.set_message_value(2, 0)
```

- `to` is a player, a list of players, a place (everybody who can see it, with `heard=True` hear it) or nothing for everybody. `reliable=False` is for effects that may get lost. In Rust it is `Message::new("StatusIcon").value(1)...send(host)`, in Go `Message{...}.Send()`, in C++ `Message("StatusIcon").value(1)...send()`.
- The messages of the engine are called `temp_entity`, `weapon_anim`, `room_type` and `intermission`. The others, `svc_stufftext` among them, are not for plugins.
- A message is checked before it goes out: the number and the kind of its values, the length of texts, and that players, models, sprites and decals exist. What the original client could not read is an error that names the value, and nothing is sent. Not for plugins are messages that belong together in the game: menus and windows in parts (use `show_menu`, `show_motd`), corpses, the tutor.
- Other plugins hear of what a plugin sends only with `hooks=True`. The one that sends is not asked about its own message, only told (`post`). What a plugin sends with `mod.send_message` inside a hook of its own that runs before a message (`pre`) is heard by no other plugin, even with `hooks=True`; the texts of `player.chat` and the like are. The plugins of AMX Mod X come last and hear the message as it is by then.
- Name the messages you want (`only=`, in the other languages `message_only` while the module is loaded): without a name the hook runs for each one, many times in a frame.
- A message goes out in the middle of something the game does. What a plugin does to players in the hook before it (`pre`) is done when the game is back, and calls that need the game at once say so. The `post` phase comes when the game is back; what a plugin sends there is not told to plugins again.

### Classes for whole features

What AMX Mod X never had, with the same names in every language. The server does the work, so a feature needs a few lines. What a class has made belongs to the plugin and ends with it: when the plugin is unloaded, loaded anew or stopped by an error. Each class has a small example in `mods/examples/`, off in `configs/plugins.toml`.

| You want | Class |
|---|---|
| something to happen later, or every few seconds | `Scheduler` |
| points, levels, settings that a player finds again | `PlayerData` |
| player models and weapon skins, free, for sale or as prizes | `Skins` |
| a menu where players buy things | `Shop` |
| zombies, heroes, classes with a special ability | `PlayerClass` |
| an own mode with sides, a countdown and a winner | `GameMode` |
| a place that heals, starts a run or closes in | `Zone` |
| crates, doors, a plane: things to touch, use and move | `Prop` |
| a text that stays on the screen | `Hud` |
| a flight over the map | `Camera` |
| the last seconds once more | `Rewind` |

Each example below is a whole plugin when these lines stand above it. Save it as `my_plugin.py` in the folder that the server gets with `--mods-dir`, and write its commands in the chat. A real plugin asks only for the permissions it needs; they are named with each class.

```python
from cs16 import mod

@mod.info(id="my_plugin", version="1.0.0",
          permissions=["entities", "menus", "messages", "storage", "timers"])
def _meta(): pass
```

**`Scheduler`** (permission `timers`): functions that run later. A function cannot wait in its middle: one with a `yield` is named in the log when the plugin is loaded, and never runs.

```python
from cs16 import Scheduler
tasks = Scheduler()

@tasks.every(120)                               # again and again, from the start of the map
def tip():
    mod.print_all("Write /bomb in the chat")

@mod.chat_command("/bomb")
def bomb(player, args):
    tasks.every(1, tick, times=3, name="tick")          # three times; without `times` it has no end
    tasks.after(4, boom, player=player, name="bomb")    # once, in four seconds; the function gets
                                                        # the player, and takes the place of an
                                                        # older task "bomb"
def tick():
    mod.print_all(f"{tasks.left('bomb'):.0f} seconds")

def boom(player):
    player.chat("Boom!")
    tasks.next_frame(player.slay)

@mod.chat_command("/defuse")
def defuse(player, args):
    tasks.cancel("tick")
    if tasks.cancel("bomb"):                            # False: there is no such task
        player.chat("Defused")
```

- `tasks.after(60, boom)` gives the task: `task.change(5)` (now in five seconds), `task.cancel()`, `task.exists()`, `task.left()`. The same functions of `tasks` take the name.
- A task with a player ends when they leave. All tasks end with the map; `keep=True` goes on after it with the time that was left. What is asked for while the plugin is loaded starts again with every map.
- A task that is late runs once, it does not catch up. An error in one ends this run only. A plugin can have 512; one more is an error.
- Rust: `Scheduler::after(5.0).run(host, |host| ...)`, `Scheduler::every(1.0, 10).name("x").run_for(host, player, |host, player| ...)`. Go: `Scheduler{}.After(5, fn)`, `Scheduler{Name: "x"}.EveryFor(player, 1, 10, fn)`. C++: `Scheduler().after(5.0f, fn)`, `Scheduler{.name = "x"}.every(player, 1.0f, 10, fn)`, where the function is one without captures.

**`PlayerData`** (permission `storage`): values that are kept for each player.

```python
from cs16 import PlayerData
data = PlayerData(points=0, motto="", quiet=False)      # names, and what a new player has
bank = PlayerData("bank", money=100)                    # every plugin can open this one by its name

@mod.hook("player_killed", phase="post")
def killed(ev):
    if ev.attacker and ev.attacker != ev.victim:
        data[ev.attacker].points += 10

@mod.chat_command("/me")
def about(player, args):
    me = data[player]
    if args:
        me.motto = args
    bank.add(player, "money", 50)                       # the same as bank[player].money += 50
    player.chat(f"{me.points} points, {bank[player].money} in the bank: {me.motto}")
    if not data.saved(player):
        player.chat("This ends when you leave")         # a bot, a LAN server, this machine
```

- The default gives the kind: a whole number, a number, a text of at most 255 bytes, or yes and no (which come back as 1 and 0). Another kind, or a name that was not declared, is an error. A value whose kind has changed since the last version of the plugin starts with its default.
- Everything is read when the server starts, so the values are there before a player spawns. They are in `data/storage/players-<plugin>.json` or `shared-<name>.json`, written as described below, and a plugin that is loaded anew finds them again.
- A player is known by the id that `player.steamid` and `status` show. Bots, everybody on a server with `sv_lan 1` and who plays at the machine of the server have none: their values end when they leave, and the log says so. The server makes the id from the address of the player, so two players behind one address have the same one. The first of them has the values of that id. Who comes while the first is there gets values of their own, which they find again by their name.
- Rust: `PlayerData::own()` and `::shared("bank")` with `open`, `get`, `set`, `add`, `saved`. Go: `PlayerData{Name: "bank"}` with `Open`, `Int`, `Float`, `Text`, `Bool`, `Set`, `Add`, `Saved`. C++: `PlayerData{"bank"}` with `open`, `integer`, `number`, `get(...).text()`, `set`, `add`, `saved`.

**`Skins`** (permission `entities`): models for players and weapons. Players choose in a menu, the server puts the models on and remembers the choice as `PlayerData` does.

```python
from cs16 import Skins
skins = Skins("/skins", title="Skins")          # what players write in the chat, and the title

skins.add("Arctic", model="arctic", team="t")   # models/player/arctic/arctic.mdl
skins.add("VIP", model="vip", access="t")       # only for admins with this flag
skins.add("Gold", weapon="ak47", view="models/v_gold.mdl", hand="models/p_gold.mdl", world="models/w_gold.mdl")

@mod.chat_command("/gold")
def gold(player, args):                         # the plugin can choose, too
    if skins.chosen(player, weapon="ak47") == "Gold":
        skins.choose(player, weapon="ak47")     # without a name: the usual look
    else:
        skins.choose(player, "Gold", weapon="ak47")
    skins.show(player)                          # opens the menu
```

- **A shop of skins.** With `price=` a skin is for sale: the menu shows the price, and who chooses the skin pays once and has it for good, on every map and after a restart of the server. `Skins("/skins", currency=(data, "points"))` takes the price from a whole number in `PlayerData`; without it players pay with the money of the game. All of it in one plugin: [`mods/examples/skin_shop.py`](../mods/examples/skin_shop.py).
- With `prize=True` nobody can buy the skin. `skins.give(player, "Gold", weapon="ak47")` makes one theirs, `skins.take(...)` takes it away, `skins.owns(...)` tells. The first two answer whether that has changed something.
- What a player has is kept as the values of `PlayerData` are, by the name and by the files that the skin had when they got it. So it is still theirs when the price changes, and when the skin gets another name or new files; change only one of these two. Of a skin that is not in the plugin any more, `owns` and `take` still know by its name: `if skins.take(player, "Old"): data[player].points += 500` gives the points back.
- `view` is the weapon as its owner sees it, `hand` as the others see it, `world` on the ground; each may be left out. A shield in the hand keeps its own models.
- The files go into the folder of the server. Players with the original game download them (`sv_allowdownload 1`, or `sv_downloadurl` for a fast one). A file the server does not have is named in the log, and its skin is left out. A skin that is new in the middle of a map is there with the next one.
- A player model needs the 111 sequences of a Counter-Strike player model in the same order. The original client looks for it in `models/player/NAME/NAME.mdl` only.
- A map can have 511 models with those of the game and the map; from 450 on the log warns.
- Who chose a skin of another team wears the usual model until they are back. A model that another plugin sets with `player.set_model` stays.
- Rust: `Skins("/skins")` with `open(host, title)` (`open_with` for a `Currency`), `add(host, Skin { name, model, ..Skin::default() })`, `show`, `choose`, `chosen`, `give`, `take`, `owns`. Go: `Skins{Command: "/skins", Field: "points"}`, `Skin{Name: ..., Price: 500}`. C++: `Skins{"/skins"}`, `skins.add({.name = "Arctic", .model = "arctic"})`.

**`Zone`** (permission `entities`): places on the map that know who is in them.

```python
from cs16 import Zone
heal = Zone("heal")

@heal.on_enter                                  # and @heal.on_leave
def enter(player):
    player.chat("You are healed here")

@heal.on_inside(every=1.0)                      # again and again for each player inside
def inside(player):
    player.health = min(player.health + 5, 100)

@mod.chat_command("/box")                       # a box around the player
def box(player, args):
    x, y, z = player.origin
    heal.add((x - 64, y - 64, z - 40), (x + 64, y + 64, z + 60))    # two corners; gives a number
    heal.show(player, seconds=5, color=(0, 255, 0))     # draws the edges near this player

@mod.chat_command("/ring")                      # a ring that shrinks to nothing
def ring(player, args):
    for number, *place in heal.places():        # the corners, or the middle and the radius
        heal.remove(number)
    ring = heal.add_round(player.origin, 2000)  # without an end up and down; height=100 gives it one
    heal.resize(ring, 100, seconds=60)          # center=(500, 0, 0) lets it wander, too
    player.chat(f"{len(heal.players())} inside, you too: {heal.has(player)}")
```

- A zone may have many places. Who goes from one into another of the same zone neither leaves nor enters.
- The server follows the way of each player, not only where they are: nobody is too fast for a thin place, on a map to surf as well. In `on_enter` and `on_leave` `heal.time()` says when it was: the time of `mod.time` in seconds, exact to a thousandth, so the difference of two is the time for a run. Who is put elsewhere (a teleport, a new life) was not in the places between.
- In a box a part of the player is enough, in a round place it is their middle. Who dies or goes away leaves.
- Boxes that `configs/places/<map>.toml` has under the name of the zone belong to it on that map, without a line of code (see [tools for plugin authors](MODDING-TOOLS.md#named-places-of-a-map)). They have numbers below 0, and `remove` and `resize` do not change them.
- Places are there until the map ends, 512 for each plugin. Make them in the hook `server_activate` or when they are needed.
- The client can draw 128 beams at once. `show` takes the 96 nearest edges within 1500 units; call it again before the time is over.
- Rust: `Zone("heal")`, Go: `Zone{Name: "heal"}`, C++: `Zone{"heal"}`, with the same names (`OnEnter` and so on in Go).

**`Hud`** (permission `messages`): texts on the screen that do not overwrite those of other plugins. The original client shows four at once.

```python
from cs16 import Hud
score = Hud("score", x=0.02, y=0.2, color=(0, 255, 0), priority=5)

@mod.chat_command("/score")
def show(player, args):
    r = mod.round
    score.show(player, f"CT {r.ct_score} : {r.t_score} T", seconds=5)   # True: it is on the screen

@mod.chat_command("/all")
def show_all(player, args):
    score.show(None, args or "Hello")           # all players; without a time it stays

@mod.chat_command("/noscore")
def hide(player, args):
    score.clear(player)                         # None: all players
```

- `x` and `y` go from 0 (left, top) to 1; -1 is the middle. More to choose: `effect="flicker"` or `"type"` (letter by letter, `fade_in` is the time of one), `fade_in`, `fade_out`.
- The same name again changes the text without a blink, so call `show` when something changes, not each second.
- When all four places are taken, the text with the higher `priority` gets one. The other waits (`False`) and comes when there is room, if its time is not over.
- Texts that plugins send with a channel of their own (`player.hud`, `plain_hud`, AMX Mod X) keep it; the server moves its texts to the others.
- After a spawn, when the client empties its screen, the server sends them again. They end with the map and the plugin.
- Rust: `Hud { y: 0.1, ..Hud::named("score") }`, Go: `NewHud("score")`, C++: `Hud{.name = "score", .y = 0.1f}`; there `ShowAll` and `show_all` are for all players.

**`Prop`** (permission `entities`): things in the world that players touch and use, and that move.

```python
from cs16 import Prop
crate = Prop("models/w_c4.mdl", solid=True, size=(32, 32, 32))   # a kind of thing

@mod.chat_command("/crate")
def drop(player, args):
    x, y, z = player.origin
    box = crate.add((x + 60, y, z + 200), yaw=90)               # one of them: an entity
    crate.move(box, [(x + 80, y, z + 100), (x + 60, y, z)], seconds=2)    # a curve through these places

@crate.on_arrive
def landed(box):
    crate.animate(box, 0)                       # an animation of the model by its number or name

@crate.on_use                                   # the key E; and @crate.on_touch
def opened(player, box):
    player.add_money(1000)
    box.remove()

@mod.chat_command("/nocrates")
def clear(player, args):
    player.chat(f"{len(crate.all())} crates")
    crate.clear()                               # crate.stop(box) only holds one that moves
```

- The kind is made while the plugin is loaded, because the clients must know the model before the map starts. `add` then puts one into the world, as often as you like (512 for each plugin).
- More for a kind: `falls=True` (it drops to the ground), `animation=`, `keep=True` (it stays when a round starts; the others go), and `name=` when two kinds have the same model. All go with the map and the plugin.
- `move` has `loop=True` for a closed way without an end, and `turn=False` for a thing that does not look where it goes. 1 to 64 places.
- `on_touch` is called once when a player comes, and again when they have been away. A solid thing stops players, but they go through it while `move` moves it and while they are in it, so that nobody is ever stuck in one.
- Rust: `Prop { solid: true, ..Prop::of("models/w_c4.mdl") }` with `go` for `move`; Go: `Prop{Model: ...}`, C++: `Prop{.model = "models/w_c4.mdl"}`.

**`Camera`** (permission `entities`): a player sees the map from a place that flies along a curve.

```python
from cs16 import Camera
camera = Camera()                               # with a name when a plugin has more than one

@mod.chat_command("/tour")
def tour(player, args):
    x, y, z = player.origin
    way = [(x, y, z + 300), (x + 300, y, z + 200), (x, y + 300, z + 100)]
    camera.fly(player, way, seconds=4, look_at=player.origin)   # or an entity; without it: ahead

@mod.chat_command("/stop")
def stop(player, args):
    camera.stop(player)

@camera.on_end                                  # the way is over, they have their own eyes again
def end(player):
    player.chat("That was the map")
```

- With one place in the list the camera stays there; `loop=True` flies until `stop`. 1 to 64 places.
- The player is still in the game and can be hurt. A round, a new life or a death does not end the flight; the map and the end of the plugin do.
- Rust: `Camera("intro")`, Go: `Camera{Name: "intro"}`, C++: `Camera{"intro"}`, each with `open` while the plugin is loaded.

**`Shop`** (permission `menus`): a menu of things with prices.

```python
from cs16 import PlayerData, Shop
shop = Shop("Shop", command="/shop")            # the title, and what players write in the chat

@shop.item("Full health", 700, per_round=1)     # the function gives what was paid for
def health(player):
    if player.health >= 100:
        return "You are healthy"                # a text or False: they keep the money
    player.health = 100

data = PlayerData(points=100)
points = Shop("Points", command="/points", currency=(data, "points"))   # pays with this number

@points.item("Low gravity", 60, per_map=1)
def gravity(player):
    player.gravity = 0.5

@mod.chat_command("/fly")
def fly(player, args):
    points.buy(player, "Low gravity")           # as if they had chosen it
    points.show(player)                         # opens the menu
```

- More for an item: `per_map=`, `team="ct"`, `access="t"` (letters of admin flags), `player_class=zombie` (a `PlayerClass` of this plugin). The menu shows the price, what the player has, and why something is closed.
- The price is taken before the function runs. A `False`, a text or an error in the function gives it back. A purchase that was given back does not count for the limits.
- Only the living buy, unless the shop has `dead=True`. Without `currency` it is the money of the game.
- Rust: `Shop("/shop")` with `open(host, title, currency, dead)`, `item(host, Item::new("100 health", 1500), |host, player| ...)`. Go: `Shop{Command: "/shop", Title: "Shop"}`. C++: `Shop{"/shop"}`, `shop.item({.name = "100 health", .price = 1500}, fn)`.

**`PlayerClass`** (permission `entities`): what a player can take and do. A zombie in a few lines:

```python
from cs16 import PlayerClass
zombie = PlayerClass("Zombie", health=1500, speed=290, gravity=0.7, model="zombie",
                     knife_damage=60, weapons=[])

@zombie.ability("Leap", key="use", cooldown=5)
def leap(player):
    return player.leap(600, up=300)             # False in the air: then there is no need to wait

@mod.chat_command("/zombie")
def change(player, args):
    if not zombie.take(player):                 # as in the game again; False: was no zombie
        zombie.give(player)                     # at once, and in each new life
    player.chat(f"{len(zombie.players())} zombies, you too: {zombie.has(player)}")
```

- What is left out is as in the game. `weapons=["scout", "deagle"]` are all the weapons they can have besides the knife; others cannot be picked up or bought, and are gone when the class begins. Who has nothing but the knife when the class ends gets what a new life begins with, the pistol of the team for instance. With `weapons=[]` they can buy nothing at all, no armour or other equipment either.
- More to choose: `armor=`, `knife="models/v_claws.mdl"` (the knife as the player sees it), `keep=False` (only for this life), `team=`, `access=`, and `menu="/class"`: a menu of all classes with this command, where players choose for their next life; the chat tells them what they chose.
- `key` is `use`, `reload`, `attack2` or `duck`. `@zombie.on_begin`, `@zombie.on_spawn` and `@zombie.on_end` get the player.
- **Models.** `model="zombie"` is a zombie that comes with the server: a body of its own, which walks, runs, strikes and dies like a zombie, and claws in the place of the knife (another `knife=` goes before them). Players with the original game get both files, 0.9 MB, when they join. Every other `model` is a folder in `models/player`. It must be made for players of Counter-Strike, with their 111 sequences in the same order; the zombies of Half-Life have others and would stand and slide. If the server does not have the file, the log says so when the map starts, and the players wear their usual model: no client is asked for a file that is not there. Players get such files when a map starts: until the next one, the zombies of a plugin that is loaded in the middle of it glow green and hold a knife. A server that has a player model of its own in `models/player/zombie` keeps that one. A `glow` goes with every model.
- **Voice.** `voice=60` is the pitch of their cries when they are hit and when they die, 100 is usual; the sounds of their knife go half the way. With less than 100 they also groan every 5 to 11 seconds and growl when they `leap`. No player downloads anything for it: these are cries of the game, played slower. A class with `model="zombie"` has 60 when it says nothing about it; `voice=100` gives it the voice of a player. It is the same in every language: nothing said is `None` in Python and Rust, and 0 in Go and C++.
- A class with a model goes before the skin that the player has chosen. A player has one class at a time.
- Rust: `PlayerClass { health: Some(1500.0), ..PlayerClass::named("Zombie") }` with `open`; there `weapons: Some("ak47 deagle")` is a text. Go: `PlayerClass{Name: "Zombie", Health: 1500, Weapons: []string{}}`. C++: `PlayerClass{.name = "Zombie", .health = 1500, .only_knife = true}`; `leap(player, 600, 300)` is a function of its own there.

**`GameMode`** (permission `entities`): who plays on which side, when it begins, who wins, and what happens to the dead. An infection:

```python
from cs16 import GameMode, PlayerClass
zombie = PlayerClass("Zombie", health=1500, model="zombie", weapons=[])

mode = GameMode("Infection", countdown=15, infect=True, time_wins="humans")
mode.side("humans", team="ct", text="The humans live!")
mode.side("zombies", zombie, team="t", first=1, text="No human is left!", sound="zombie/zo_alert10.wav")

@mod.chat_command("/infection")
def switch(player, args):
    if not mode.stop():                         # the game has its rounds back; False: it did not run
        mode.start()                            # with a new round; auto=True: with every map

@mode.on_begin
def begin():
    mod.print_all(f"{len(mode.players('zombies'))} zombies, {len(mode.players('humans'))} humans")

@mode.on_infect
def infected(player, by):
    mod.print_all(f"{by.name} has bitten {player.name}")
```

- `first` is how many players begin on a side, or below 1 which part of them (`0.125` is one in eight, at least one). All others begin on the first side without it. The server chooses them when the `countdown` after the freeze time is over; until then players cannot hurt each other.
- `infect=True`: whom a side with `first` would kill joins it instead. `respawn=5` brings the dead back after so many seconds, `respawn_as="zombies"` on this side.
- A side wins when nobody else lives (`last_side_wins=False` turns that off), or when the time of the round is over and it is `time_wins`. `mode.win("humans", text=, sound=)` ends the round for a reason of your own, `mode.win()` with a draw.
- In a mode with `infect=True` nobody hurts their own side, also with `mp_friendlyfire 1`; they can still hurt themselves.
- While a mode runs, the bomb, hostages and the death of a team do not end the round; `round_ends=True` leaves that as it is. When the mode stops, its plugin goes or the map changes, everything is as in the game again.
- `@mode.on_round`, `@mode.on_countdown` (gets the seconds that are left; without it the server shows them), `@mode.on_begin`, `@mode.on_infect` (the player, and by whom), `@mode.on_end` (the side that won, or `None`).
- `mode.put(player, "zombies")` changes the side; who is put on one during the countdown stays there and counts for `first`. `mode.side_of(player)`, `mode.players("zombies")` are the living ones, `mode.running()`.
- One mode runs at a time; to start a second one is an error that names the first.
- Rust: `GameMode { infect: true, ..GameMode::named("Infection") }` and `Side { first: 1.0, ..Side::named("zombies") }`. Go: `GameMode{Name: ...}` with `OnBegin` and so on, where `Always: true` is `last_side_wins=False`. C++: `GameMode{.name = "Infection", .infect = true}`, `mode.side({.name = "zombies", .player_class = "Zombie"})`; `auto` is a word of that language, so it is `.autostart` there.

A whole mode with a shop, points and skins in 150 lines: [`mods/gamemodes/zombies.py`](../mods/gamemodes/zombies.py).

**`Rewind`** (permission `entities`): the last seconds of the game, to go back to and to see again. [`mods/show/rewind.py`](SHOWPIECES.md#rewind) is a whole plugin made with it.

```python
from cs16 import Rewind
past = Rewind(seconds=30)                       # so much is kept from now on, at most 60

past.back(6, speed=2)                           # everybody sees six seconds run backwards
past.left()                                     # how many are still to go, None when it is over
past.stop()                                     # it goes on from here
past.watch(dead, through=killer, seconds=4)     # one player sees the last four seconds again
past.watching(dead); past.unwatch(dead)
```

- On the way back all of them look through their own eyes: players walk backwards and get up, grenades fly back, and the money, the score and the round clock run back too. Then the game goes on from there with everything as it was. It works with the original client.
- A point to go on from is kept every half a second, so `back` goes up to half a second further than asked and answers how far. A new round and a new map are walls: `kept()` starts from 0.
- Who joined since then stays as they are, and who left does not come back. The votes and the chat stay, too.
- What plugins know is their own: variables, `PlayerData` and entities that a plugin made (but for those with `goes_back()`) do not go back, nor do classes of players and the sides of a `GameMode`: who became a zombie since then is one still; the hook `rewound` says when to put them right. `mod.time` is the time of the game and does; the tasks of `Scheduler` and `@mod.timer` have their own clock, which never does.
- On the way back the game stands still: no hook of the game comes, and what players type, apart from chat, is dropped.
- `watch` is for the dead and for spectators. Attack, jump and a respawn end it.
- Rust: `Rewind::keep(host, 30.0)` while the module is loaded, then `Rewind::back(host, 6.0, 2.0)` and the other names. Go: `Rewind{}.Keep(30)`, `Rewind{}.Back(6, 2)`. C++: `Rewind::keep(30.0f)`, `Rewind::back(6.0f, 2.0f)`.

### What a player may do and see

| Python | |
|---|---|
| `player.take_buttons(Button.USE \| Button.RELOAD)` | the game does not hear of these buttons any more; 0 gives them back |
| `player.taken_buttons()` | `(held, pressed)`: what is down now, and what was pressed since this plugin asked last, however short |
| `player.set_sees(entity, False)` | this player alone is not told of the entity any more; `True` shows it again |
| `player.sees(entity)` | |
| `player.observe(origin, angles, keys=False)` | the player, alive or dead, leaves the body and flies about freely from there until the next spawn |

The other languages have the same functions. The examples are `mods/examples/buttons.py` (a key that throws you forwards) and `mods/examples/hidden.py` (a player who hides the own team), and the commander of the [showpieces](SHOWPIECES.md) uses all of them.

- The original client does not know that a button is taken. That does not matter for attack, attack2, use and reload; whoever loses jump, duck or a walking key is pulled back all the time, because the own client still walks.
- When two plugins take the same button, both hear of it, and it is back when the last one lets go. It is the same with what is hidden. All of it ends when the plugin is unloaded, when the player leaves and with the map.
- Of a hidden player the client gets nothing: no body, no corpse, no weapon, no steps, shots and flashes, no name under the crosshair, no dot on the radar, no direction of a hit and no kill cam. What it still gets, because it belongs to the world and not to the player: marks of blood and bullets on the walls, grenades in the air, weapons and the bomb on the ground, the lines of the kill feed, the voice, and the push of a hit.
- A hidden player is still solid: whoever walks into one is stopped, and the own client, which does not know why, shakes. Hide players who do not meet, or make them not solid for each other (the hook `players_should_collide`).
- `observe` drops the bomb and takes the weapons, and the round counts the player as dead. Without `keys` jump and attack do not change the view, and the player hears the whole map, for nothing would reach a place outside of the walls.

### Orders for bots

With the permission `entities` a plugin commands bots:

```python
@mod.chat_command("/guard")
def guard(player, args):
    for bot in mod.players():
        if bot.is_bot and bot != player and bot.team == player.team and bot.bot_follow(player):
            player.chat(f"{bot.name} stays with you")
```

| Function | What the bot does |
|---|---|
| `bot_go(pos)` | goes there and stays |
| `bot_hold(pos)`, `bot_hold()` | watches from there, or from where it is; no noise lures it away |
| `bot_attack(target)` | goes after this player of the other team until they are dead |
| `bot_follow(leader)` | stays near this player |
| `bot_free()` | thinks for itself again; the answer is whether it had an order |
| `bot_buy("ak47")` | buys by the name of a buy command, with its own money and in its buy zone, and nothing else this round; the answer is whether it paid |

- An order is `True` when the bot takes it and `False` when it cannot: it is dead, the other player is dead, or no way leads there. A player who is not a bot, a place outside of the map, or an attack on a mate is a `ValueError`.
- Under every order the bot still shoots at the enemies it sees. A new order takes the place of the old one. An order ends with `bot_free`, with the bot's death, with the round, and when the player it is about is dead or gone.
- `player.bot_task` says what a bot is doing, in one word: with an order `go` (then `hold`, when it is there), `hold`, `attack`, `follow`; without one `idle`, `hunt`, `fight`, `blind`, `search`, `move`, `fetch`, `plant`, `defuse`, `guard`, `escape`, `rescue`, `escort`, `cover`, `ambush`, and also `follow` or `hold` when a player asked for it by radio; `dead`. For a human it is `None`.
- Rust and C++ have the same names, C++ as functions: `bot_go(bot, pos)`. Go: `BotGo`, `BotHold`, `BotHoldHere`, `BotAttack`, `BotFollow`, `BotFree`, `BotBuy`, `BotTask`.

### What plugins keep

`mod.storage` (up to 16 MB per plugin; a key has 1 to 128 bytes, so a Steam id is one), the vaults and the leaderboards are files in `data/storage/` of the folder `cs-server` runs in: `plugin-<id>.json`, `vaults.json`, `leaderboards.json`. The vaults of all plugins together take at most 15 MB, and so do the leaderboards: what is larger could not be read again. They are read at the start and written at most every two seconds, at a map change and at the end; a server that is killed loses what came after the last write. A file that cannot be read is renamed to `.json.broken0` with a line in the log, and that part starts empty. Two servers need two working folders: while one runs, a second one in the same folder saves nothing and says so in its log. In a local game of `cs-client` and in the browser plugins keep things only until the game ends.

What a plugin asks for while it is loaded (`on_init`, `cs_mod_init`: a cvar, a command of the server) is done when the map starts, or with the next frame if one runs.

A WASM plugin (Rust, C++, Go) that panics or traps cannot go on with its memory: it is started again with the next frame, with its `cs_mod_init` and what it keeps in `storage`, but without its variables, and the console says so. Its timers count from then. It is not compiled again: the server keeps the compiled module as long as a plugin has the same file. After five times within a minute it stays stopped until `mod_reload <id>`.

Go needs memory for its collector: a plugin with a hook that runs many times a frame (`add_to_full_pack`, `run_usercmd`) reaches the 4 MB it gets without a word in `mod.toml`. Write `max_memory_bytes = 16777216` there; 32 MB is the most.

A WASM plugin that calls a function without the permission gets -1, and the server's console names the permission, once.

**Files.** With the permission `files` a plugin has a folder of its own, `data/plugins/<id>/` in the folder `cs-server` runs in, for text files that people read and write, too: settings, lists, logs.

```python
@mod.hook("server_activate", phase="post")
def read_words(ev):
    text = mod.read_file("words.txt")
    if text is None:
        mod.write_file("words.txt", "# one word in a line\n")
        text = ""
    for line in text.splitlines():
        ...

@mod.hook("client_put_in_server", phase="post")
def joined(ev):
    mod.write_file("logs/joined.txt", f"{ev.player.name}\n", append=True)
```

- `read_file`, `write_file`, `delete_file`, `rename_file`, `list_files`, `file_info` (its bytes and when it was written). In Rust they are in `live::files`, in Go `ReadFile` and so on, in C++ `read_file`, which gives 4000 bytes at once, and `list_files(folder, from)`, which gives 4000 bytes of names at once.
- A path is below the folder of the plugin, with `/` between its parts, the same on every system. `..`, absolute paths, names that start with a dot, names Windows has for devices (`con`, `nul.txt`) and the characters `< > : " | ? * \` are refused, and links are not followed. Folders are made when they are needed.
- A plugin has at most 64 MB in 1024 files and folders, a file at most 4 MB. Text is UTF-8. A write that goes wrong leaves the old file as it was. When the plugin has too much, the server counts the folder again at most once a second.
- Work with files costs fuel by its size: about 8 for each KB that is read or written, twice that for a hash, and some hundred for each call.
- The disk is asked at once, in the middle of the game. Read a file once and keep what is in it, and do not write large files during a round. For values of players there is `mod.storage` and `PlayerData`.
- With the permission `game_files` a plugin also reads the files of the game folder, and of `valve` for what is not there: `mod.read_game_file("maps/de_dust2.txt")`, `mod.list_game_files("maps")`, `mod.game_file_info("maps/de_dust2.nav")`. It cannot write them. Maps, `.nav`, lists, sprites, models, sounds, `.ini` and `.txt` can be read. Refused is configuration (every `.cfg` and `.rc`). In `maps`, `models`, `sound`, `sprites`, `gfx`, `overviews` and `resource` the files of the game can be read whatever their name is; elsewhere texts and folders with names that look like passwords, admins, bans, accounts or a configuration of the server are refused, copies as well (`users.ini`, `old_server.txt`), and all of a folder for logs, data, demos or plugins (`data_old/`); a text `chatlog.txt` outside of such a folder can be read. A text is refused, wherever it is, when a line sets a secret (`rcon_password`, `sv_password`, `amx_sql_pass`, any protected cvar but `password`), bans somebody (`banid`, `addip`) or lists an admin as `users.ini` does. That catches the usual lines, not every copy of them: private files do not belong in the folder of the game. Rust: `files::read_game`, `list_game`, `game_info`, Go: `ReadGameFile` and so on, C++: `read_game_file` and so on.
- `mod.hash("text")`, `mod.hash_file("words.txt")` and, with `game_files`, `mod.hash_game_file("maps/de_dust2.bsp")` give a hash in hexadecimal digits: `sha256`, or with a second argument `crc32`, `md5`, `sha1`, `sha3_224` to `sha3_512`, `keccak_224` to `keccak_512`. A hash without a secret in it does not keep a password safe.
- Files of numbers: `mod.write_binary("grid.dat", [1, -2, 300], "i16")` and `mod.read_binary("grid.dat", "i16")`, with the kinds `u8` (when none is given), `i8`, `u16`, `i16`, `u32`, `i32` and `f32`, all with the small end first. `at=` is the byte to begin at, `count=` how many numbers; at most 65536 come at once. `append=True` writes behind what is there. `mod.read_game_binary` does it for a file of the game. The other languages have the bytes themselves: `files::read_bytes`, `write_bytes`, `read_game_bytes` in Rust, `ReadBytes` and so on in Go, `read_bytes` in C++, 4000 at once.
- `mod.log_event(text)` writes a line into the log of the server (`log on`), with its date and time.
- While the plugin is loaded there are no files yet: use the hook `server_activate`. A local game of `cs-client` and the browser have none.

**Values with an age.** A `Vault` (permission `storage`) keeps texts by name and knows when each was written, so that old ones can go. All plugins share the vaults, those of AMX Mod X too (`nvault`).

```python
from cs16 import Vault
bank = Vault("bank")

@mod.hook("server_activate", phase="post")
def tidy(ev):
    bank.prune(mod.now().unix - 30 * 86400)      # what nobody touched for 30 days

@mod.hook("client_put_in_server", phase="post")
def back(ev):
    money = int(bank.get(ev.player.steamid, "800"))
    bank.touch(ev.player.steamid)
```

`set(key, value, keep=True)` writes a value that `prune` leaves. `written(key)` is when it was written, `remove` and `keys` are there, too. A name and a key have at most 128 bytes, a value 4000. The values of one plugin may take 4 MB of the file and all vaults together 15 MB: a write that needs more is refused with a `ValueError` (the natives of AMXX and Wasm answer 0 or -1, and the log says once that they are full). `keys` is an error for a vault with more than 4096 of them. While the plugin is loaded there are no vaults yet.

### Date and time

`mod.now()` is the date and the time of the server in its time zone: `unix` (seconds since 1970), `year`, `month`, `day`, `hour`, `minute`, `second`, `weekday` from 0 for Sunday, `yearday`. `mod.now(at)` shows another time. `mod.format_time("%Y-%m-%d %H:%M", at)` writes a time and `mod.parse_time(text, format)` reads one, by the letters of C's `strftime`. They need no permission, and answer from `server_activate` on, not while the plugin is loaded. `mod.time` is the clock of the map: use it to measure how long something takes.

### Cvars

A plugin with the permission `cvars` makes its own settings. `server.cfg` runs after the plugins are loaded, so a line there sets them.

```python
speed = mod.register_cvar("jump_boost", 300, "how high the boost throws", min=100, max=900)

@mod.chat_command("/boost")
def boost(player, args):
    player.velocity = (0, 0, speed.float)
```

| Python | What it does | Example |
|---|---|---|
| `mod.register_cvar(name, default, description, min, max, flags)` | makes a cvar; one that is there keeps its value. Works while the plugin is loaded | `mod.register_cvar("jump_boost", 300, min=100)` |
| `mod.get_cvar(name)` | the object of a cvar of the server, or `None` | `mod.get_cvar("mp_timelimit")` |
| `cvar.value`, `.int`, `.float`, `.bool` | the value now. Reading it costs no call of the server | `if speed.int > 500:` |
| `cvar.set(value)` | sets it at once; a value outside the limits becomes the limit, whoever sets it | `speed.set(400)` |
| `cvar.default`, `.description`, `.flags`, `.min`, `.max` | what it was made with | `speed.max` |
| `cvar.set_bounds(min, max)` | the limits; `None` for no limit on a side. They go when the plugin is unloaded | `speed.set_bounds(max=600)` |
| `cvar.set_flags(f)`, `.add_flags(f)`, `.remove_flags(f)` | the `FCVAR_*` numbers; `False` for `sv_cheats` and the version cvars | `speed.add_flags(4)` |

A protected cvar (`flags=32`, for a password) is read only by the plugin that made it, and nobody can take the protection away.

A function can follow a cvar, or ask a client what one of theirs is set to:

```python
def changed(name, old, new):
    mod.log(f"{name}: {old} -> {new}")

@mod.hook("server_activate", phase="post")           # the cvars of the server are there now
def follow(ev):
    mod.get_cvar("mp_timelimit").on_change(changed)  # permission cvars; off_change(number) ends it

def told(player, name, value):
    player.chat(f"your {name} is {value}")

@mod.chat_command("/rate")
def rate(player, args):
    player.query_cvar("rate", told)                  # permission client_cmd; not for bots
```

In Rust the object is `Cvar` (`Cvar::register`, `Cvar::find`), in Go `Cvar` (`RegisterCvar`, `FindCvar`), in C++ `cs16::Cvar`.

### About a player

Every plugin reads these; they ask the server, so they show what has been set a line before. What sets something needs the permission `entities`, and admin flags need `admins`.

```python
@mod.chat_command("/who")
def who(player, args):
    hit, hitgroup, distance = player.aiming_at()
    player.chat(f"{player.userid}: {player.time_connected:.0f} s, zoom {player.zoom}, hit {hit}")
```

| Python | What it tells or does | Example |
|---|---|---|
| `userid`, `authorized`, `connecting`, `time_connected`, `time_in_game`, `is_hltv` | who it is and since when (seconds) | `if player.time_in_game > 60:` |
| `godmode`, `noclip`, `gravity`, `maxspeed`, `footsteps`, `rendering` | what was set on it; `rendering` is `(fx, (r, g, b), mode, amount)` | `if player.noclip:` |
| `model`, `submodel` | its look; `submodel` can be set | `player.submodel = 1` |
| `buttons`, `old_buttons` | the keys it holds, by its last command; in `player_pre_think` `old_buttons` has those of the command before | `if player.buttons & Button.USE:` |
| `in_buyzone`, `zones`, `can_plant`, `fov`, `zoom`, `has_primary`, `has_shield` | where it stands (`CS_MAPZONE_*` bits) and what it holds; `zoom` is the `CS_*_ZOOM` number | `if player.zoom == 2:` |
| `vip`, `has_bomb`, `hostage_kills`, `last_activity` | read and set, as the `cs_*_user_*` functions | `player.has_bomb = True` |
| `team_killer`, `set_team_killer(on, subtract=1)` | has just killed a teammate. Written as a field only the mark changes; the function takes frags too, as `cs_set_user_tked` | `player.set_team_killer(True, subtract=0)` |
| `last_attacker` | `(Player or None, weapon, hit place)` of the last damage | `who = player.last_attacker[0]` |
| `aiming_at(distance=9999)` | `(entity or None, hit group, distance)` of what it looks at | `player.aiming_at(100)[0]` |
| `hears(other)`, `set_hears(other, listen=True)` | the voice between two players; `set_hears` is `let_hear`, at once | `player.set_hears(other, False)` |
| `info(key)`, `set_info(key, value)` | a key of its userinfo. `_pw` and `password` need the permission `admins`, `*` keys cannot be set. A key and a value have at most 127 bytes and no quote, backslash, `..` or control character, and all of the info 255 bytes: more is an error | `player.info("lang")` |
| `set_flags(f)`, `add_flags(f)`, `remove_flags(f)` | admin flags as letters or bits (permission `admins`); AMX Mod X plugins see the same | `player.add_flags("b")` |
| `zoom = n`, `set_zoom(n, keep)` | zooms as `CS_*_ZOOM` says; `keep` holds it over shots and reloads | `player.set_zoom(2, keep=True)` |
| `mod.add_admin(auth, access, password, account)`, `mod.flush_admins()` | an admin as a line of `users.ini`. A player who is there gets the flags with the next change of their name or info or with the next map. The entry stays when the plugin goes and when the files are read again, until the server ends or somebody flushes the list, which empties all of it (permission `admins`) | `mod.add_admin("STEAM_0:1:2", "abc")` |

The hook `client_connect` has `address` (`ip:port`) beside `name`. When the map changes, `client_disconnect` comes for every player before the map ends, and `client_connect` again when the player asks for the new map; the `userid` stays. In Rust the same are methods of `Player` (`player.godmode(host)?`), in Go too (`player.Godmode()`), in C++ `cs16::PlayerState(player).godmode()`.

---

**What a player did.** `player.stats()` has `kills`, `deaths`, `headshots`, `teamkills`, `shots`, `hits`, `damage` and `body`, the hits by place, on this map. `player.stats(weapon=28)` is with one weapon, `player.stats(round=True)` since the player's last spawn. `player.stats_against(other)` is what the player did to another since that spawn, `player.stats_from(other)` what the other did to them; without `other` it is all of them. They are counted as `get_user_wstats`, `get_user_vstats` and so on count for AMX Mod X plugins. They start at 0 with each map and when a player joins; `player.reset_stats()` (permission `entities`) does it at once for all plugins but those of AMX Mod X, which have a count of their own. For numbers that stay there is the leaderboard.

```python
@mod.hook("player_killed", phase="post")
def report(ev):
    s = ev.victim.stats_against(ev.attacker) if ev.attacker else None
    if s and s.hits:
        ev.victim.chat(f"You hit {ev.attacker.name} {s.hits} times for {s.damage}")
```

### Weapons and the bomb

```python
weapon = player.weapon()          # the one in the hands; player.weapon(28) is the AK-47
if weapon and weapon.clip < 5:
    weapon.clip = 30
bomb = mod.bomb()
if bomb:
    mod.log(f"{bomb.explode_time() - mod.time:.0f} s left, defused by {bomb.defuser()}")
```

| Python | What it tells or does |
|---|---|
| `player.weapon(id=None)` | a `Weapon` the player carries, by its `CSW_*` number, or `None` |
| `player.hold_fire(seconds)` | the weapon in the hands does nothing for so long, also in what the client foresees; for tools that use the attack buttons for something else |
| `weapon.id`, `clip`, `reserve` | the number, the rounds in the weapon and beside it; the last two can be set |
| `weapon.silenced`, `burst` | silencer of the USP and M4A1, burst mode of the Glock and FAMAS; can be set |
| `weapon.entity_number` | the number AMX Mod X plugins know the weapon by (not an `Entity`) |
| `weapon.custom` | the id given to `register_custom_weapon`, `None` for a weapon of the game; it stays with the weapon that is dropped and picked up |
| `mod.bomb()` | the planted bomb as an `Entity`, or `None` |
| `bomb.set_defusing(False)` | throws away the time the defuser has spent; who keeps holding use starts again | `mod.bomb().set_defusing(False)` |
| `bomb.explode_time()`, `set_explode_time(t)` | when it goes off, in server time |
| `bomb.defuser()` | the `Player` who defuses it now, or `None` |

Reading needs no permission, setting needs `entities`. In Rust `player.weapon(host, None)?` and `bomb(host)?`, in Go `player.Weapon(0)` and `Bomb()`, in C++ `cs16::Weapon` and `cs16::PlantedBomb`.

### The round and the map

```python
r = mod.round
mod.log(f"round {r.number}: CT {r.ct_score}, T {r.t_score}, {r.time_left:.0f} s left")
if r.bomb == "planted" and mod.time_left:
    mod.log(f"{mod.time_left} s until the map ends")
```

| Python | What it tells |
|---|---|
| `mod.round.time_left` | seconds left on the round clock |
| `mod.round.freeze` | whether players still cannot move |
| `mod.round.number` | the round that is played, 1 for the first of a match; from the hook `round_start` on (also `pre`) the one that starts |
| `mod.round.ct_score`, `t_score` | rounds won |
| `mod.round.winner` | 1 terrorists, 2 counter-terrorists, 0 draw, `None` while it is played |
| `mod.round.bomb` | `carried`, `dropped`, `planted`, `defused`, `exploded` or `None` |
| `mod.end_round(winner=None, text=None)` | ends the round for `Team.T`, `Team.CT` or as a draw; all read the text in the middle. False when it is over already or a plugin does not let it end; then nothing is counted or shown. While a `GameMode` runs use `mode.win(side)`: `end_round` does nothing then |
| `mod.time_left` | seconds until `mp_timelimit` ends the map, 0 without a limit |
| `mod.objectives` | what the map has to do: 1 bomb, 2 hostages, 4 VIP, 8 escape |

Only `end_round` needs a permission, `entities`. In Rust `Round.number(host)?`, `Round.end(host, 0, "")?` and `time_left(host)?`, in Go `RoundNumber()` and `EndRound(0, "")`, in C++ `cs16::Round`.

### Commands

```python
@mod.chat_command("/slay", flags=16, description="slays a player")   # 16 is ADMIN_SLAY, the letter e
def slay(admin, args):
    target = mod.find_target(admin, args, 1 | 4)        # obey immunity, only the living
    if target:
        target.run_command("kill")
        mod.show_activity(admin, f"slays {target.name}")
```

| Python | What it does |
|---|---|
| `chat_command(..., flags=0, description="")`, `console_command` the same | a player needs one of `flags`, else reads "You have no access to that command" |
| `mod.commands()` | `[name, description, flags, console, plugin]` of every command |
| `player.has_access(flags)` | the same check for your own menus |
| `player.client_cmd(text)`, `mod.client_cmd(None, text)` | the client runs `text` in its console; `None` is everybody |
| `player.run_command(name, arg1, arg2)` | the game takes it as sent by the player, like `engclient_cmd`: other plugins do not hear of it |
| `mod.find_target(admin, word, flags=1)` | the one player a part of a name, an auth id or `#userid` means, or `None`, as AMX Mod X's `cmd_target`: 1 immunity, 2 allow self, 4 alive, 8 no bots |
| `mod.show_activity(admin, text)` | tells the players, as `amx_show_activity` says |

`client_cmd` and `run_command` need the permission `client_cmd`; flags, `find_target` and `has_access` need `commands`; `show_activity` needs `messages`. Rust: `add_command`, `find_target`, `player.client_cmd`; Go and C++ have the same names.

`mod.server_exec(line)` runs console commands of the host: `changelevel`, `kick`, bans, `exec` of a `.cfg`, `say`, cvars and the commands of plugins. A protected cvar (`rcon_password`, `sv_password`) is out of its reach: a command that names one is left out with a line in the log, and `set_cvar` changes one only for the plugin that made it. AMXX plugins are trusted as in AMX Mod X: their `server_cmd` is the server console, passwords and all, so install only ones you trust with the server.

### Weapons of your own

```python
from cs16 import mod, Weapon, WeaponId

mod.info(id="thunder", permissions=["entities", "messages"])

thunder = Weapon.custom("thunder", WeaponId.DEAGLE, "Thunder",
                        damage=1.6, fire_rate=0.6, clip=4, reserve=20, price=2000,
                        v_model="models/thunder/v_thunder.mdl")

@thunder.on_hit
def drain(player, victim, damage, hit_group):
    player.health = min(player.health + int(damage / 4), 100)

@mod.chat_command("/thunder")
def buy(player, args):
    if not player.buy_custom_weapon("thunder"):    # takes the price; give_custom_weapon("thunder") is free
        player.chat(f"Thunder costs ${thunder.cost}")
```

| Name | Meaning |
|---|---|
| `name` | what the plugin calls it |
| `v_model`, `p_model`, `w_model` | in the hands, as the others see it, on the ground |
| `damage`, `recoil`, `spread` | factors against the base weapon |
| `knockback` | 0 to 1: part of the base weapon's push. Above 1 a hit also pushes by damage × 4 × `knockback` units per second; below 0 it pulls |
| `fire_rate` | factor: 2.0 shoots twice as often |
| `clip`, `reserve` | rounds in a magazine, spare rounds that come with it |
| `reload_time` | seconds; the two pump shotguns load as their base does |
| `speed` | how fast its owner runs, in units per second; a scope slows as the base does |
| `price` | what `buy_custom_weapon` takes |
| `fire_sound`, `reload_sound`, `deploy_sound` | files under `sound/` |
| `on_shot(player)`, `on_hit(player, victim, damage, hit_group)` | called after the shot or the hit, with the next frame at the latest. Harm that `on_hit` does itself, `victim.damage(10, player)`, is not another hit: `damage` does not change it, and `on_hit` is not called for it |

It stays the same weapon when it is dropped and picked up, and `player.weapon().custom` tells its id. `on_shot`, `on_hit` and buying need the permission `entities`. In Rust `CustomWeapon::new("thunder", 26).damage(1.6).register(host)` and `CustomWeapon::on_hit(host, "thunder", ...)`; in Go `CustomWeapon{ID: "thunder", Base: 26, Damage: 1.6}.Register()`; in C++ `cs16::CustomWeapon` with `register_weapon()`.

**Players with the original client** see the models and hear the sounds, and the server decides every shot, hit and round of ammunition. Their client, however, predicts the base weapon, and no server can change that:

- A slower `fire_rate` is held by the server, and a reload waits as long as the next shot would. With a ping longer than the time between two shots the client may show a shot that does not happen. A faster one is fired by the server, but the shooter sees and hears fewer shots than there are.
- The sound of the base weapon is played by the client itself; `fire_sound` comes from the server, on the same channel, so the shooter may hear both starts.
- On its own screen the shooter's bullet holes and tracers use the base spread and recoil pattern.
- The reload animation has the length of the base weapon; a smaller `clip` shows the base's full magazine for a moment while reloading.
- Name, icon, crosshair and the picture in the kill feed are those of the base weapon. A view model needs the sequences of the base model.

The whole example is `mods/examples/custom_weapon.py`.

### Regular expressions

```python
import re

@mod.chat_command("/pm")
def pm(player, args):
    m = re.match(r"(\S+)\s+(.+)", args)
    if m:
        player.chat(f"to {m[1]}: {m[2]}")
```

Python plugins have `re`: `compile`, `search`, `match`, `fullmatch`, `findall`, `finditer`, `split`, `sub`, `subn`, `escape`, the flags `I`, `M`, `S`, `X`, and `re.error`; a match has `group`, `groups`, `groupdict`, `start`, `end`, `span` and `m[1]`. The patterns are PCRE, as in the `regex` natives of AMX Mod X: the same syntax for nearly everything. Texts up to 64 KiB, patterns up to 8 KiB, and up to 4096 matches in one call: more is an `re.error`, never a shorter answer. Fuel pays for searching and for what a pattern compiles to; compiled patterns and kept matches count against the plugin's memory. Values have limits too: tuples may be nested 100 deep, and one comparison goes at most 100 levels deep and through at most 200,000 values; more is a `ValueError`. Every compared value costs fuel, and so does looking for a key: one for every 64 keys of the dict or set.

## 5. Players With the Original Client

A Steam client of Counter-Strike 1.6 joins `cs-server` and plays with every plugin; it needs nothing. What our own plugins show goes out in the messages that AMX Mod X uses:

| Call | Message |
|---|---|
| `show_menu`, `PaginatedMenu` | `ShowMenu`, in parts of 175 bytes; the number keys answer. The client keeps 511 bytes of one page |
| `say` / `chat` | `SayText` from the player who reads it, so that `\x03` is the colour of the own team; 190 bytes |
| `hud` | `TE_TEXTMESSAGE`, 511 bytes, channels 1 to 4 |
| `dhud` | `svc_director`, 224 bytes, of which the original client shows 127 |
| `show_motd` | `MOTD` (1536 bytes) with the title in `ServerName`; the name of the server is sent again after it |
| `print`, `center_print`, `bar_time`, `screen_fade`, `screen_shake`, `vfx_*`, `emit_sound` | the message of the original game |

- A box that `client.wasm` draws is seen only by a client with client mods. Send its text with `plain_hud(text, x, y, rgb, channel)`: when the mod has a `client.wasm`, only the other clients get it; without one everybody does. It stays until the next one on the channel, the end of the map, or until the mod is paused or unloaded; an empty text takes it away.
- Put a status line where the original client draws nothing: the middle of the top edge (`x` -1, `y` 0.02, the default), one line of at most 48 letters: capitals are about 7 pixels wide, and at 640x480 there are 384 between the radar (128 pixels) and its mirror image. Left of the middle between `y` 0.2 and 0.8 a menu covers it; a menu starts the higher the more lines it has.
- The client takes a HUD text that begins with `#` as a whole for the name of a translation, and shows nothing if its language files have none of that name. The server therefore puts a space before such a text (`#1 of 5`, or a player who is called that) in `hud`, `dhud`, `plain_hud` and the HUD texts of AMXX plugins. A name of the game stays as it is, and each player reads it in the own language: `#Cstrike_...`, `#Valve_...`, `#Spec_...`, `#GameUI_...`, `#Career_...`, `#CZero_...`, `#Obs_...`, `#VGUI_...`. In the chat and in `center_print` an unknown name is shown as it is, and a known one is translated, too; words of the chat with more than 120 bytes from their `#` on are divided by spaces.
- In the right-aligned part of a menu line (`\R`) the original client showed words without their letter I ("ACT VE", "R FLE"). Write a word behind the name instead: `Rifle rounds: \yON`; numbers are fine.
- The original client takes colours only from a chat line that comes whole, not from the parameters of `#Cstrike_Chat_All`. When a `player_say` hook puts colour codes into the message, the server therefore sends one whole line to the same players: `*DEAD* [VIP] name :  text`. A coloured part at the start, up to `\x01`, is a tag and goes before the name.
- `send_custom_usermsg` and the client modules never go to an original client. A user message of more than 192 bytes is not sent and logged, because the client would stop with an error; for `send_custom_usermsg` the limit is 255.
- A spawn sends `ResetHUD`, which closes the menu and clears the HUD texts. What a `player_spawn` hook sends to the player who spawns (not to everybody) therefore waits for it.
- The client downloads the models of custom weapons, the sounds of `precache_sound` and the files of `precache_model` and `precache_generic` (call them when the plugin starts) as from any other server (`sv_allowdownload`, `sv_downloadurl`). A file that the server does not have is left out with a warning in the log: a custom weapon then looks like its base weapon.

---

## 6. AMX Mod X Plugins

`cs-server` runs compiled `.amxx` plugins themselves (`cs-amxx`, a Pawn 3.2 machine). Give it a complete AMX Mod X folder and it is used as the original uses it: `configs/plugins.ini` and `plugins-*.ini` (order, `disabled`, `debug`), `users.ini`, `amxx.cfg`, `configs/maps/`, `data/lang/*.txt`, `data/vault.ini`, nVault files, `logs/`.

```bash
cs-server --gamedir C:/hl --map de_dust2 --amxx-dir C:/hl/cstrike/addons/amxmodx
```

A folder that holds only `.amxx` files also works: all of them are loaded, in the order of their names.

| | |
|---|---|
| Modules present | core, `fun`, `engine`, `fakemeta`, `hamsandwich`, `cstrike`, `csx`, `nvault`, `regex`, `json` |
| Modules not present | `mysql`/`sqlite` (`sqlx`), `sockets`, `geoip`. A plugin that needs one is not loaded, as with the original when the module is missing |
| A native this server does not have | The plugin is not started; the error log names the native |
| A native called with wrong values | Run time error 10 with the text of the original; the call ends, the plugin stays |
| Private data (`get_pdata_*`, `get_ent_data`, `get_gamerules_*`) | The members that the game here has: of players, weapons, grenades, hostages, racks, weapon boxes and the rules. Any other one is an error, never a guess. Offsets are always those of the Windows build, also on Linux, and `find_ent_data_info` answers them for every class of the original. Several small members in one number (`get_pdata_int(id, 193)`) come out as in the original |
| `register_forward`, `RegisterHam` | A warning in the log when this server never calls that function |
| `engfunc` | A function this server does not have is an error in the log (`WalkMove`, `TraceModel`, `GetAttachment`, `RunPlayerMove`, `PlaybackEvent`, ...) |
| `server_exec` | Sets the cvars at the head of the queue at once; everything from the first other command on runs with the next frame |
| Weapons in a weapon box | They have a number of their own, as every weapon a player carries. It changes when somebody takes the weapon |
| Limits | 16 calls inside each other, 512 levels in one JSON value, 4096 server commands in one frame, 64 MB for all arrays, stacks, tries, strings and packs of one plugin together (error 10 above it; a plugin uses some hundred KB) |
| Hooks inside a native | What a plugin native causes itself (`ExecuteHam`, `give_item`, ...) does not call the hooks of plugins, unlike the original |

All 929 natives of the modules above are there. One of them can only say no: `GameConfGetAddress` always tells that nothing was found, because a signature is a place in the code of the original game. The offsets and keys of the same files (`data/gamedata`) are read, those for Windows.

What a plugin sets for a player ends with the connection (`set_speak`, `set_user_hitzones` of the attacker; what others may hit of the player in that slot stays, as in AMX Mod X). A part that is closed with `set_user_hitzones` lets shots and knives through; the shield stops them only while all parts are open.

`ExecuteHam` and `ExecuteHamB` give the hooks every type of parameter and result. When the game itself calls a function, it goes on with what the hooks before it leave in the parameters:

| Function | What a hook can change |
|---|---|
| `Ham_TakeDamage` | the inflictor, the attacker, the damage, its bits and the result |
| `Ham_TraceAttack` | the attacker, the damage, the direction, the trace (which part is hit, where) and the bits |
| `Ham_Killed` | the attacker, who gets the point, and `shouldgib`: 2 breaks the body in pieces |
| `Ham_Touch`, `Ham_Blocked` | the other entity |
| `Ham_Use` | who sets it off, what passes it on, the kind of use and the value |
| `Ham_Item_AddToPlayer`, `Ham_Item_AttachToPlayer` | the player |
| `Ham_Weapon_SendWeaponAnim`, `Ham_CS_Weapon_SendWeaponAnim` | the animation and `skiplocal` |
| `Ham_Item_Deploy` | the result |

`GetOrigHamReturn*` in a hook after the function gives what the game returned for `Ham_TakeDamage` and `Ham_Item_Deploy`; for `Ham_Item_AddToPlayer` it is always 1, and a changed result has no effect there. The other functions the game calls return nothing in the original either. The entity itself, the first parameter, cannot be exchanged. The parameter of `Ham_Item_Holster` is always 0, and nothing reads it.

The forwards `inconsistent_file` and `pfn_playbackevent` are never called.

Console: `amxx plugins`, `amxx modules`, `amxx cvars`, `amxx cmds`, `amxx pause|unpause`, `amxx version`.

### Moving to native plugins

`cargo xtask import-amxx` converts `users.ini`, `plugins*.ini`, `maps.ini`, `amxx.cfg` and `data/lang/*.txt` for the plugins of this repository, which replace `admin`, `mapchooser`, `statsx`, `restmenu`, `antiflood` and others:

```bash
cargo xtask import-amxx /path/to/cstrike/addons/amxmodx --out-dir .
cargo run -p cs-server --features mod-py -- --map de_dust2 --plugins-toml configs/plugins.toml --admin
```

---

## 7. Crash Replay & Resource Monitor

Plugin traps or `OutOfFuel` faults write a `<= 256 KiB` JSON dump to `logs/mod_faults/` (32-slot ring buffer). Replay offline in `< 10 ms`:

```bash
cargo xtask mod replay logs/mod_faults/<dump>.json
cargo xtask mod replay logs/mod_faults/<dump>.json --mod-path mods/community/my_mod.py
```

Console / RCON commands:
- `mod_list` / `amx_plugins`: loaded plugins, language, status, CPU `us/tick`, memory KB
- `mod_stats`: live `resmon` sorted by CPU (`AVG`, `P99`, `MAX`, fuel, calls, faults)
- `mod_pause <id>` / `mod_unpause <id>` / `mod_reload <id|all>`

Web Admin (`/admin` → **Mods & ResMon Studio**) provides live CPU bars, Pause/Resume/Reload, fault dump downloads, and a sandboxed editor for `mods/*.py` and `configs/*.{toml,cfg,txt}` that reloads them without a restart. It is there only on a server started with `--admin`, and then whoever knows the rcon password can change and load plugins.
