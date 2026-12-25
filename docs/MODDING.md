# Modding Guide (ABI v2)

Online portals: [Docs & API (`/docs/`)](https://maybewewill.github.io/cs16-rs/docs/) · [Python Playground (`/playground/`)](https://maybewewill.github.io/cs16-rs/playground/) · [Plugin Hub (`/mods/`)](https://maybewewill.github.io/cs16-rs/mods/)

`cs16-rs` runs **Python 3**, **Rust**, **C++20**, **Go/WASI**, and legacy **AMX Mod X (`.amxx`)** plugins side-by-side on `cs-server`, `cs-local`, and `cs-web`. Each plugin is sandboxed with fuel and memory caps (`.amxx`: fuel, and the limits of section 6); a fault isolates only that plugin and writes a replayable dump to `logs/mod_faults/`.

---

## Built-In Plugins (`configs/plugins.toml`)

Build and validate all 15 plugins with `cargo xtask mod build`:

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
| Gamemode | `mods/gamemodes/semiclip` | Rust WASM | Teammate pass-through + fade |
| Gamemode | `mods/gamemodes/csdm` | Rust WASM | Deathmatch instant respawn, weapon menu, spawn protection |
| Gamemode | `mods/gamemodes/gungame` | Rust WASM | 24-level weapon ladder, knife steal, turbo |
| Gamemode | `mods/gamemodes/zombie_plague` | Rust WASM | Infection rounds, Nemesis/Survivor, laser mines, shop |
| Gamemode | `mods/gamemodes/retakes` | Rust WASM | 3T vs 4CT A/B post-plant scenarios, `/guns`, AWP cap, scramble |
| Gamemode | `mods/gamemodes/multi_1v1.py` | Python 3 | Multi-arena 1v1 ladder, `/guns`, Elo `/top1v1` & `!rank` |

---

## 1. Python 3 (`mods/*.py`)

Zero-compile pure-Rust interpreter (`cs-mod-py`). Put `.py` files into a folder and start the server with `--mods-dir <folder>`, or name them in `configs/plugins.toml`. A server you build yourself needs `--features mod-py`. Edits hot-reload in `< 5 ms` with `sv_mod_autoreload 1` while keeping `mod.storage`. Type stubs: [`sdk/python/cs16.pyi`](../sdk/python/cs16.pyi).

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

An error ends the callback it is in, and what the callback did before it stays done. The plugin goes on, with its other callbacks and its timers. The server's console shows the file, the line and the message; the same place once in five seconds, with the number of errors left out. A call without the permission it needs is an error too, and so is a name that does not exist (`player.is_bto`). 100 errors within ten seconds pause the plugin (a call that used up its fuel counts as ten); `mod_reload <id>` starts it again. An error in `on_init`, or outside of all functions, means that the plugin does not start. `player.is_bot` tells bots from people.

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

`fuel_per_frame` in `mod.toml` (500000 unless set, 10000000 at most) is what one call of a hook, timer or command may use. A call that needs more ends there with an error. Test with a full server: what loops over players or entities needs more there. Give a Go module the most, because its garbage collector can run inside any call.

---

## 4. Shared Platform APIs

| Primitive | Summary |
|---|---|
| `vfx_*` | Protocol 48 `SVC_TEMPENTITY` helpers (`laser_beam`, `shockwave_ring`, `explosion`, `aura_light`, `screen_fade`, etc.) |
| Places (`traces`) | `stand_spot` (where a standing player dropped from a point fits, on a floor, out of walls, water, sky and `trigger_hurt`) and `walk_area` (the spots that can be walked to from a box, with walking distance); `ent_get_bounds` and `ent_set_angles` under `entities` |
| `CustomWeaponSpec` | Declarative custom `v_`/`p_`/`w_` models, sound, damage, clip, recoil, knockback, and cost |
| `i18n` | `configs/lang/*.toml` + AMXX `data/lang/*.txt`; players switch via `/lang en` or `/lang ru` |
| RBAC Admins | `configs/admins.toml` + `users.ini` (`a..z` flags by SteamID, IP, or Name + `_pw`) |
| Paginated Menus | `MenuManager` (`1..7`, `8. Back`, `9. More`, `0. Exit`, `\y`/`\w`/`\r`/`\d`/`\R` styling) |
| Cross-Lang RPC | Synchronous `rpc_export`/`rpc_call` and events across Python, Rust, C++, Go, and AMXX |
| Webhooks | Non-blocking HTTP POST gated by `permissions = ["http:<host>"]` |

### Hooks

All hooks are listed in the generated documentation and in `cs16.pyi`. The newer ones, in Python with the fields of the event and in the other languages with the arguments in this order (`hook_arg_i32`, `hook_arg_f32`, `hook_arg_str`):

| Hook | Phase | Event | Can be |
|---|---|---|---|
| `player_trace_attack` | both | `victim_slot`, `attacker_slot` (-1 none), `hitgroup`, unused, `damage_bits`; `damage`, `direction` | stopped, `damage` changed |
| `player_duck`, `player_reset_max_speed`, `player_respawn` (for a new round) | both | `slot` | stopped |
| `weapon_secondary_attack`, `weapon_idle`, `weapon_holster` | both | `slot`, `weapon_id` | stopped |
| `weapon_animation` | both | `slot`, `weapon_id`, `anim`, `predicted` | stopped |
| `buy_attempt` | pre | `slot`, `item_id` | stopped |
| `round_end_check` | pre | nothing; the game looks whether a team has won. The end of the round time and `round_end` are apart from it | stopped: the round goes on |
| `spawn_point` | pre | `slot`, `team`; set `ev.spot` to an entity, or `Override` with its index | chosen |
| `team_change` | post | `slot`, `old_team`, `team` | |
| `weapon_box_dropped` | post | `entity`, `slot` of the owner (-1 none), `weapon_id`; the box has its model and may get another | |
| `client_authorized` | post | `slot`; `authid`, `BOT` for a bot; once for every player and map | |
| `client_cvar_value` | post | `slot`, `request`; `cvar`, `value` | |
| `cvar_changed` | post | `cvar`, `old`, `new`; once a frame, without passwords | |

`map_key_values`, `log_event`, `user_message`, `entity_use` and `set_model` have their numbers, but are not called yet. A plugin that asks for a hook or a phase that never comes is named in the log.

### Entities, traces and the order of things

`player.entity`, `mod.entity(index)`, `mod.entities("func_door")`, `mod.entities_in_sphere(origin, radius)` and `mod.create_entity("info_target")` give entities, whose attributes are all fields of the original's `entvars_t`, to read and to write. `mod.trace_line` and `mod.trace_hull` say where a line or a box stops and at what. In Rust it is `Entity` with `get` and `set`, `trace_line` and `trace_hull`, in Go `Entity`, `TraceLineFull` and `TraceHullFull`, in C++ `live.hpp`.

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
- An entity that is gone stays gone: `valid` is false and a write is a `ValueError`, also when a new entity has its place. Of a gone entity `origin`, `velocity`, `health`, `flags` and `classname` are empty; to read another field is an error. What would end the game of a player is refused with the reason: a model that was not precached, `solid 4` without a brush model, a `movetype` that does not exist.
- What a plugin causes calls the hooks of all plugins, wherever it was caused. The plugin itself hears of it (`post` phase) when its callback is over, never in the middle of it. Hooks go four deep at most and 256 calls for one event; what comes after that happens without hooks, and the log names the plugin.
- Plugins get an event in the order of `priority`, then as they were loaded, AMX Mod X plugins last. Each sees what the one before it changed.

### Classes for whole features

What AMX Mod X never had, with the same names in every language. The server does the work, so a feature needs a few lines. What a class has made belongs to the plugin and ends with it: when the plugin is unloaded, loaded anew or stopped by an error. Each class has a small example in `mods/examples/`, off in `configs/plugins.toml`.

**`Scheduler`** (permission `timers`): functions that run later.

```python
from cs16 import Scheduler
tasks = Scheduler()

tasks.after(5, open_door)                       # once, in five seconds
tasks.every(1, count_down, times=10)            # ten times; without `times` it has no end
tasks.next_frame(look)                          # once, with the next frame
tasks.after(3, protect_end, player=player)      # the function gets the player
task = tasks.after(60, boom, name="bomb")       # takes the place of the older task "bomb"
task.change(5)                                  # now in five seconds
task.cancel(); task.exists(); task.left()       # or tasks.cancel("bomb") by its name

@tasks.every(120)                               # as a decorator
def tip(): ...
```

- A task with a player ends when they leave. All tasks end with the map; `keep=True` goes on after it with the time that was left. What is asked for while the plugin is loaded starts again with every map.
- A task that is late runs once, it does not catch up. An error in one ends this run only. A plugin can have 512; one more is an error.
- Rust: `Scheduler::after(5.0).run(host, |host| ...)`, `Scheduler::every(1.0, 10).name("x").run_for(host, player, |host, player| ...)`. Go: `Scheduler{}.After(5, fn)`, `Scheduler{Name: "x"}.EveryFor(player, 1, 10, fn)`. C++: `Scheduler().after(5.0f, fn)`, `Scheduler{.name = "x"}.every(player, 1.0f, 10, fn)`, where the function is one without captures.

**`PlayerData`** (permission `storage`): values that are kept for each player.

```python
from cs16 import PlayerData
data = PlayerData(points=0, skin="", quiet=False)   # names, and what a new player has

me = data[player]
me.points += 10
me.skin = "pirate"

bank = PlayerData("bank", money=100)                # every plugin can open this one by its name
bank.add(player, "money", 50)                       # the same as bank[player].money += 50
data.saved(player)                                  # are they there when the player comes again?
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

skins.show(player)                              # opens the menu
skins.choose(player, "Gold", weapon="ak47")     # without a name: the usual look
skins.chosen(player, weapon="ak47")             # "Gold", or None
```

- `view` is the weapon as its owner sees it, `hand` as the others see it, `world` on the ground; each may be left out. A shield in the hand keeps its own models.
- The files go into the folder of the server. Players with the original game download them (`sv_allowdownload 1`, or `sv_downloadurl` for a fast one). A file the server does not have is named in the log, and its skin is left out. A skin that is new in the middle of a map is there with the next one.
- A player model needs the 111 sequences of a Counter-Strike player model in the same order. The original client looks for it in `models/player/NAME/NAME.mdl` only.
- A map can have 511 models with those of the game and the map; from 450 on the log warns.
- Who chose a skin of another team wears the usual model until they are back. A model that another plugin sets with `player.set_model` stays.
- Rust: `Skins("/skins")` with `open(host, title)`, `add(host, Skin { name, model, ..Skin::default() })`, `show`, `choose`, `chosen`. Go: `Skins{Command: "/skins"}`, `Skin{Name: ...}`. C++: `Skins{"/skins"}`, `skins.add({.name = "Arctic", .model = "arctic"})`.

### What plugins keep

`mod.storage` (up to 16 MB per plugin; a key has 1 to 128 bytes, so a Steam id is one), the vaults and the leaderboards are files in `data/storage/` of the folder `cs-server` runs in: `plugin-<id>.json`, `vaults.json`, `leaderboards.json`. They are read at the start and written at most every two seconds, at a map change and at the end; a server that is killed loses what came after the last write. A file that cannot be read is renamed to `.json.broken0` with a line in the log, and that part starts empty. Two servers need two working folders: while one runs, a second one in the same folder saves nothing and says so in its log. In a local game of `cs-client` and in the browser plugins keep things only until the game ends.

What a plugin asks for while it is loaded (`on_init`, `cs_mod_init`: a cvar, a command of the server) is done when the map starts, or with the next frame if one runs.

A WASM plugin (Rust, C++, Go) that panics or traps cannot go on with its memory: it is started again with the next frame, with its `cs_mod_init` and what it keeps in `storage`, but without its variables, and the console says so. After five times within a minute it stays stopped until `mod_reload <id>`.

A WASM plugin that calls a function without the permission gets -1, and the server's console names the permission, once.

---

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
| Private data (`get_pdata_*`, `get_ent_data`) | The offsets and names of players and weapons that the game here has. Any other one is an error, never a guess |
| `register_forward`, `RegisterHam` | A warning in the log when this server never calls that function |
| `engfunc` | A function this server does not have is an error in the log (`WalkMove`, `TraceModel`, `GetAttachment`, `RunPlayerMove`, `PlaybackEvent`, ...) |
| `server_exec` | Sets the cvars at the head of the queue at once; everything from the first other command on runs with the next frame |
| Limits | 16 calls inside each other, 512 levels in one JSON value, 4096 server commands in one frame, 64 MB for all arrays, stacks, tries, strings and packs of one plugin together (error 10 above it; a plugin uses some hundred KB) |
| Hooks inside a native | What a plugin native causes itself (`ExecuteHam`, `give_item`, ...) does not call the hooks of plugins, unlike the original |

Natives of the modules above that are missing (845 of 929 are there):

| | |
|---|---|
| `cstrike` | hostages (`cs_get_hostage_id`, `cs_get/set_hostage_foll`, `_lastuse`, `_nextuse`), `cs_get/set_no_knives`, `cs_get/set_armoury_type`, `cs_get/set_c4_defusing`, `cs_get_user_driving`, `cs_get_user_stationary`, `cs_set_user_zoom`, `cs_get_weaponbox_item`, `cs_get_translated_item_alias`, `cs_get_weapon_info` |
| `fakemeta` | `get/set_pdata_byte`, `_short`, `_vector`, `_ehandle`, `_string`; `get/set_ent_data_vector`, `_string`; `get_ent_data_size`, `find_ent_data_info`; `get/set_gamerules_*`, `get_gamerules_size`, `find_gamerules_info`; `pev_serial`, `copy_infokey_buffer`, `lookup_sequence`, `set_controller`, `GetModelBoundingBox` |
| `hamsandwich` | `Get/SetHamReturnVector`, `Get/SetHamReturnString`, `GetOrigHamReturnVector`, `GetOrigHamReturnString`, `SetHamParamEntity2`, `SetHamParamString`, `SetHamParamTraceResult`, `SetHamParamItemInfo`, `Create/Free/Get/SetHamItemInfo` |
| `engine` | `get/set_speak`, `get_info_keybuffer`, `get_global_edict`, `get_global_edict2`, `radius_damage`, `trace_forward` |
| others | `get/set_user_hitzones`, `get_stats2`, `get_user_stats2`, `vdformat`, the natives of `gameconfig.inc` |

`SetHamParamVector` works in `Ham_TraceAttack`. The forwards `inconsistent_file` and `pfn_playbackevent` are never called.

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
- `mod_list` / `amx_plugins` — loaded plugins, language, status, CPU `us/tick`, memory KB
- `mod_stats` — live `resmon` sorted by CPU (`AVG`, `P99`, `MAX`, fuel, calls, faults)
- `mod_pause <id>` / `mod_unpause <id>` / `mod_reload <id|all>`

Web Admin (`/admin` → **Mods & ResMon Studio**) provides live CPU bars, Pause/Resume/Reload, fault dump downloads, and a sandboxed editor for `mods/*.py` and `configs/*.{toml,cfg,txt}` with `< 5 ms` hot-reload.
