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

`fuel_per_frame` in `mod.toml` (500000 unless set, 10000000 at most) is what one call of a hook, timer or command may use. A call that needs more faults the plugin, and it stays unloaded until it is loaded again. Test with a full server: what loops over players or entities needs more there. Give a Go module the most, because its garbage collector can run inside any call.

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
- Gameplay hooks do not nest: when a plugin acts inside one (a chat command counts: `player_say`), the hooks of what it causes are not called. `player.respawn()` from a chat command brings no `player_spawn`; from a console command or a timer it does.
- The client downloads the models of custom weapons and the sounds of `precache_sound` (call it when the plugin starts) as from any other server (`sv_allowdownload`, `sv_downloadurl`). A file that the server does not have is left out with a warning in the log: a custom weapon then looks like its base weapon.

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
