<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.png">
  <img src=".github/assets/logo.png" alt="cs16-rs" width="128">
</picture>

# cs16-rs

Counter-Strike 1.6 rewritten in Rust: game client, dedicated server, bots and plugins.
It uses the game files of your own Counter-Strike 1.6 and talks to original clients and servers.

[![CI](https://github.com/maybewewill/cs16-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/maybewewill/cs16-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/maybewewill/cs16-rs?include_prereleases&color=c4b550)](https://github.com/maybewewill/cs16-rs/releases)
[![Play in Browser](https://img.shields.io/badge/Play%20in%20Browser-WebGPU%2FWebGL2-4c5844?logo=webassembly&logoColor=c4b550)](https://maybewewill.github.io/cs16-rs/)
[![Docs](https://img.shields.io/badge/Docs-%2Fdocs%2F-4c5844?logo=readthedocs&logoColor=c4b550)](https://maybewewill.github.io/cs16-rs/docs/)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-3e4637.svg)](LICENSE)
[![Rust 1.100](https://img.shields.io/badge/Rust-1.100-dea584?logo=rust)](rust-toolchain.toml)
[![unsafe: forbidden](https://img.shields.io/badge/unsafe-forbidden-2e7d32.svg)](Cargo.toml)

</div>

<div align="center">

<a href="https://github.com/maybewewill/cs16-rs/releases/download/v2.0.0/comparison-1440p.mp4"><img src=".github/assets/compare.webp" alt="Counter-Strike 1.6 from Steam on the left, cs16-rs on the right, playing the same recording" width="100%"></a>

The same recording in both games: Counter-Strike 1.6 from Steam on the left, cs16-rs on the right.
[Whole comparison](https://github.com/maybewewill/cs16-rs/releases/download/v2.0.0/comparison-1440p.mp4) · [What is new, as a film](https://github.com/maybewewill/cs16-rs/releases/download/v2.0.0/promo-1440p.mp4)

</div>

The goal is a game that feels like the original, not one that resembles it. So the rewrite is compared with
Steam's Counter-Strike 1.6 (build 10210) by measuring, on the same PC and with the same game files. The results
are below, together with what still differs.

You need Counter-Strike 1.6 from Steam. No file of Valve is in this repository.

## How it compares with the original

Every row is a comparison with `hl.exe` or `hlds.exe` that was really run (December 2026, Windows 11,
RTX 5070 Laptop). How each one was done: [docs/COMPARISON.md](docs/COMPARISON.md).

| What | How it was compared | Result |
|---|---|---|
| Picture | The same recordings played in both games, picture by picture: tours of all 26 maps and 29 weapon and effect scenes | Typical difference of a picture 0.006 of 255 brightness steps |
| Movement | Recordings of the original replayed through our prediction | 95,805 of 95,805 frames equal in speed, view height and recoil |
| View | Camera of the original against ours, 22 maps | about 61,000 frames identical |
| Keys and mouse | Commands sent to the server while the same real keys were pressed | 76 of 76 and 82 of 82 stretches equal |
| Server | The same players on `hlds.exe` and on our server | doors, lifts and buttons: 338 of 339 events equal; all objects and ambient sounds of nine idle maps equal |
| Joining | Time from the command to the game | 1.30 s, original 1.56 s |
| Voice | A test sound of 6 s sent by our client, played by the original | 5.98 s heard |

### Speed

Pictures per second with the same recording and settings in both games: RTX 5070 Laptop, 1280×800 in a window, 4x MSAA, 16x anisotropic filtering, no limit. Middle values of four runs each, on December 25, 2026.

| Recording | Original | cs16-rs | | Lowest half second | 99.9 % of frames within |
|---|---:|---:|---:|---:|---:|
| de_dust2 | 2355 | 3769 | +60 % | 1814 → 2998 | 0.93 → 0.99 ms |
| de_aztec, rain | 1766 | 3042 | +72 % | 1134 → 2462 | 1.31 → 1.06 ms |
| de_inferno | 2132 | 3314 | +55 % | 1770 → 2932 | 0.99 → 1.04 ms |
| Rifles | 1829 | 3350 | +83 % | 1434 → 2670 | 1.21 → 1.02 ms |
| Pistols | 2052 | 3574 | +74 % | 1718 → 3120 | 1.00 → 0.99 ms |
| Grenades | 1888 | 3403 | +80 % | 1636 → 2874 | 1.06 → 1.03 ms |
| Bomb | 1746 | 3106 | +78 % | 639 → 1094 | 1.82 → 1.19 ms |

The original's runs of de_aztec lie far apart (1322 to 2018), so that row is the least certain one.
The longest single frame changes from run to run in both games: 1.2 to 113.5 ms in the original, 1.7 to 18.3 ms here. The middle value is 2.1 ms and 2.6 ms.

| Server, de_dust2, 32 slots | `hlds.exe` | `cs-server` |
|---|---:|---:|
| Start until it answers | 332 ms | 191 ms |
| Memory, empty / 10 players | 98 / 311 MB | 73 / 78 MB |
| One processor core, 100 frames a second, empty / 10 players | 4.3 / 7.0 % | 0.7 / 5.0 % |
| The same with 1000 frames a second | 5.8 / 8.4 % | 6.5 / 11.1 % |
| Frames it really makes when set to 1000 | 564 to 662 | 995 to 998 |

### What still differs

- The options menu looks like the original's, but has its own pages and texts: it also holds the settings that are new here.
- Bots are our own. Steam's Counter-Strike 1.6 has none to compare with.
- The original changes the mouse acceleration of Windows while it runs. The rewrite never touches it, so compare with `hl.exe -noforcemparms`.
- Things that are random in the original (muzzle flash angle, sparks, blood, smoke puffs, rain) are random here too and never match picture by picture.
- Steam avatars and muting by Steam account do not work, because the server cannot check Steam logins.
- Command line arguments, menus and plugins for other Half-Life mods are not a goal.
- Game controllers are not read, although their settings exist.
- Camera paths of HLTV are not followed.

## What it adds

Everything here is off until you switch it on. Without it the game looks and plays like the original.

| | |
|---|---|
| <img src=".github/assets/new-crosshair.jpg" alt="Crosshair editor" width="100%"><br><sub>Crosshair editor</sub> | <img src=".github/assets/new-radar.jpg" alt="Radar" width="100%"><br><sub>Radar</sub> |
| <img src=".github/assets/new-buymenu.jpg" alt="Buy menu in the style of CS2" width="100%"><br><sub>Buy menu in the style of CS2</sub> | <img src=".github/assets/new-colour.jpg" alt="HUD in another colour" width="100%"><br><sub>HUD in another colour</sub> |
| <img src=".github/assets/new-launcher.png" alt="Launcher" width="100%"><br><sub>Launcher</sub> | <img src=".github/assets/new-plugins.jpg" alt="A plugin seen by a player with the normal Steam game" width="100%"><br><sub>A plugin seen by a player with the normal Steam game</sub> |

- **Crosshair** as in newer Counter-Strike games: editor with preview on real maps, share codes, import of CS:GO and CS2 codes.
- **Radar** in the style of CS2 on the overview picture of the map: noise rings, bomb places, enemies you see, on every custom map, too. Round or square, with rotation, zoom, size and position.
- **Buy menu** in the style of CS2. The original one stays the default.
- **Colour of the HUD**: ten colours, the colour of your team or your own. The new buy menu follows it.
- **Launcher** that finds your Counter-Strike folder and starts the game.
- **Plugins** in Python, Rust, C++, Go and compiled AMX Mod X files (`.amxx`), side by side. Players who join with the normal Steam game see their menus and texts too.
- **Server** with web admin page, replays of rounds and a browser client.
- **Practice**: bullet impacts, grenade paths, hitboxes, checkpoints for climbing maps.

## Start

### Play

Ready programs for Windows, Linux and macOS are on the [release page](https://github.com/maybewewill/cs16-rs/releases). To build them yourself:

```bash
cargo build --release -p cs-client
cargo run --release -p cs-client --bin cs16-launcher
```

Choose the folder of your Counter-Strike 1.6 (Steam installs are found by themselves) and press **Play**.

Without the launcher:

```bash
cargo run --release -p cs-client -- --map de_dust2
cargo run --release -p cs-client -- --exec "connect 127.0.0.1:27015"
```

### Run a server

```bash
cargo run --release -p cs-server -- --map de_dust2 --port 27015 --maxplayers 16 --bots 9
```

With plugins and the web admin page:

```bash
cargo xtask mod build
cargo run --release -p cs-server --features mod-py -- --map de_dust2 --plugins-toml configs/plugins.toml --web-port 27016 --admin +rcon_password your-secret
```

The admin page is `http://127.0.0.1:27016/admin`; it asks for that password. `configs/plugins.toml` says which plugins run.

An existing AMX Mod X folder works as it is: `--amxx-dir path/to/addons/amxmodx`.
Of the 26 plugins that come with AMX Mod X 1.10 (build 5484), 25 load and run. Of its 929 functions for plugins, 845
exist. The modules `sqlx`, `sockets` and `geoip` do not, so `admin_sql` cannot run.

Docker: [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

### Play in the browser

```bash
cargo xtask web-build --release
cargo run --release -p cs-server -- --map de_dust2 --web-port 27016 --webtransport-port 27017 --web-dir dist/web
```

Open the page and choose your game folder. It is read on your PC and not uploaded.

## A small plugin

Save it as `my_plugins/hello.py`. The server loads it again whenever you save.

```python
from cs16 import mod, vfx, Color, HookAction

@mod.info(id="hello", version="1.0.0", permissions=["entities", "messages", "vfx", "commands"])
def _meta(): pass

@mod.chat_command("/rs")
def cmd_rs(player, args):
    player.reset_score()
    player.chat(f"{Color.GREEN}[RS]{Color.DEFAULT} Score reset for {player.name}!")
    vfx.aura_light(player.origin, radius=18, rgb=(255, 180, 30), life=6, decay=15)
    return HookAction.SUPERCEDE
```

```bash
cargo run --release -p cs-server --features mod-py -- --map de_dust2 --mods-dir my_plugins
```

More: [docs/MODDING.md](docs/MODDING.md).

## More to read

- [What the Rust version does differently inside](docs/REWRITE_ADVANTAGES.md)
- [Changes of every version](CHANGELOG.md)
- On the website: [documentation](https://maybewewill.github.io/cs16-rs/docs/), [plugins](https://maybewewill.github.io/cs16-rs/mods/) and a
  [place to try Python plugins](https://maybewewill.github.io/cs16-rs/playground/) in the browser

## Tests

```bash
cargo test --workspace --exclude cs-mod-py
```

More than 4,300 tests. The comparisons with the original need your own copy of the game and are described in [docs/COMPARISON.md](docs/COMPARISON.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE), [docs/LICENSING.md](docs/LICENSING.md) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Counter-Strike and Half-Life belong to Valve. This project is not connected with Valve.
