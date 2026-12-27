<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.png">
  <img src=".github/assets/logo.png" alt="ReStrike" width="128">
</picture>

# ReStrike

Counter-Strike 1.6 rewritten in Rust: game client, dedicated server, bots and plugins.
It uses the game files of your own Counter-Strike 1.6 and talks to original clients and servers.

### [Website](https://maybewewill.github.io/rs16/) | [Plugin docs](https://maybewewill.github.io/rs16/docs/) | [AI prompt for plugins](https://maybewewill.github.io/rs16/docs/ai.html) | [Play in the browser](https://maybewewill.github.io/rs16/play/)

[![CI](https://github.com/maybewewill/rs16/actions/workflows/ci.yml/badge.svg)](https://github.com/maybewewill/rs16/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/maybewewill/rs16?include_prereleases&color=c4b550)](https://github.com/maybewewill/rs16/releases)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-3e4637.svg)](LICENSE)
[![Rust 1.100](https://img.shields.io/badge/Rust-1.100-dea584?logo=rust)](rust-toolchain.toml)
[![unsafe: forbidden](https://img.shields.io/badge/unsafe-forbidden-2e7d32.svg)](Cargo.toml)

</div>

<div align="center">

<a href="https://maybewewill.github.io/rs16/#film"><img src="web/media/play.jpg" alt="Play the film: 4 minutes 21 seconds, with sound" width="100%"></a>

The film plays on the website. To keep it: [1080p, 209 MB](https://github.com/maybewewill/rs16/releases/download/v1.0.1/promo-1080p.mp4) or [1440p, 392 MB](https://github.com/maybewewill/rs16/releases/download/v1.0.1/promo-1440p.mp4)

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
| Picture | The same recordings played in both games, picture by picture: tours of all 25 original maps and 29 weapon and effect scenes | Typical difference of a picture 0.007 of 255 brightness steps |
| Movement | Recordings of the original replayed through our prediction | 95,805 of 95,805 frames equal in speed, view height and recoil |
| View | Camera of the original against ours, 22 maps | about 61,000 frames identical |
| Keys and mouse | Commands sent to the server while the same real keys were pressed | 76 of 76 and 82 of 82 stretches equal |
| Server | The same players on `hlds.exe` and on our server | doors, lifts and buttons: 338 of 339 events equal; all objects and ambient sounds of nine idle maps equal |
| Joining | Time from the command to the game | 1.30 s, original 1.56 s |
| Voice | A test sound of 6 s sent by our client, played by the original | 5.98 s heard |

### Speed

Pictures per second with the same recording and settings in both games: RTX 5070 Laptop, 1280×800 in a window, 4x MSAA, 16x anisotropic filtering, no limit. Middle values of four runs each, on December 27, 2026.

| Recording | Original | ReStrike | | Lowest half second | 99.9 % of frames within |
|---|---:|---:|---:|---:|---:|
| de_dust2 | 2349 | 3651 | +55 % | 1874 → 3067 | 0.97 → 0.96 ms |
| de_aztec, rain | 1884 | 3034 | +61 % | 1264 → 2537 | 1.15 → 1.00 ms |
| de_inferno | 2272 | 3336 | +47 % | 1731 → 2852 | 1.03 → 0.96 ms |
| Rifles | 1756 | 3216 | +83 % | 1504 → 2710 | 1.11 → 0.96 ms |
| Pistols | 2041 | 3390 | +66 % | 1781 → 3021 | 1.04 → 0.96 ms |
| Grenades | 1966 | 3353 | +71 % | 1694 → 2938 | 1.03 → 0.94 ms |
| Bomb | 2124 | 3418 | +61 % | 1888 → 3054 | 0.97 → 0.94 ms |

In three recordings the original's first run was slower than its other three (Bomb: 1643 against 2113 to 2155), because other programs were running then. That is why the middle values count.
The run through de_dust2 in the film above, 4 runs each: 1396 in the original, 2537 here (+82 %).
The longest single frame changes from run to run in both games: 1.2 to 109.9 ms in the original, 1.4 to 17.4 ms here. The middle value is 2.5 ms and 3.1 ms.

| Server, de_dust2, 32 slots | `hlds.exe` | `cs-server` |
|---|---:|---:|
| Start until it answers | 322 ms | 224 ms |
| Memory, empty / 10 players | 98 / 311 MB | 74 / 80 MB |
| One processor core, 100 frames a second, empty / 10 players | 4.3 / 7.0 % | 1.5 / 4.7 % |
| The same with 1000 frames a second | 5.8 / 8.4 % | 6.2 / 11.3 % |
| Frames it really makes when set to 1000 | 564 to 662 | 995 to 997 |

### What still differs

- The options menu looks like the original's, but has its own pages and texts: it also holds the settings that are new here.
- The movement no longer depends on the frame rate, and 100 frames a second are no longer the limit ([numbers](#same-movement-at-any-frame-rate)). `cl_cmd_100hz 0` brings the original's behaviour back.
- Bots are our own. Steam's Counter-Strike 1.6 has none to compare with.
- The original changes the mouse acceleration of Windows while it runs. The rewrite never touches it, so compare with `hl.exe -noforcemparms`.
- Things that are random in the original (muzzle flash angle, sparks, blood, smoke puffs, rain) are random here too and never match picture by picture.
- Steam avatars and muting by Steam account do not work, because the server cannot check Steam logins.
- Command line arguments, menus and plugins for other Half-Life mods are not a goal.
- Game controllers are not read, although their settings exist.
- Camera paths of HLTV are not followed.
- `cs-hltv` in front of an original server shows no teams, score and time if it joins while the match is running, and ReStrike's own client has no free flight through the relay. Once, after a change of map, the view from behind sat inside the player; we have not found out why.

## What it adds

Everything here is off until you switch it on, except the bots, which the original does not have, and the movement that is the same at any frame rate. Without it the game looks and plays like the original.

| | |
|---|---|
| <img src=".github/assets/new-crosshair.jpg" alt="Crosshair editor" width="100%"><br><sub>Crosshair editor</sub> | <img src=".github/assets/new-radar.jpg" alt="Radar" width="100%"><br><sub>Radar</sub> |
| <img src=".github/assets/new-buymenu.jpg" alt="Buy menu in the style of CS2" width="100%"><br><sub>Buy menu in the style of CS2</sub> | <img src=".github/assets/new-colour.jpg" alt="HUD in another colour" width="100%"><br><sub>HUD in another colour</sub> |
| <img src=".github/assets/new-launcher.png" alt="Launcher" width="100%"><br><sub>Launcher</sub> | <img src=".github/assets/new-plugins.jpg" alt="A plugin seen by a player with the normal Steam game" width="100%"><br><sub>A plugin seen by a player with the normal Steam game</sub> |

- **Ray traced light** (`r_rtx 3`): everything that glows lights the world as you play, from the very point where you see it:
  sun, sky, lamps, fire, shots at the tip of the barrel, tracers, sparks, explosions, flashbangs, the lamp of the bomb, beams and
  glows of plugins, flashlights. With shadows, coloured light from the walls and reflections. Maps, models and textures stay the
  original ones. Four levels, `r_rtx_quality 1` to `4`; numbers below.
- **Crosshair** as in newer Counter-Strike games: editor with preview on real maps, share codes, import of CS:GO and CS2 codes.
- **Radar** in the style of CS2: a disc in its own colour for each of up to 16 teammates, red ones for enemies you can see, a red question mark where one was
  last seen, rings for the noise you make, the bomb and its places. Round or square, with zoom, size and position. It works on
  every map: without an overview picture it draws one from the map itself.
- **Buy menu** in the style of CS2. The original one stays the default.
- **Colour of the HUD**: ten colours, the colour of your team or your own. The new buy menu follows it.
- **Launcher** that finds your Counter-Strike folder and starts the game.
- **Plugins** in Python, Rust, C++, Go and compiled AMX Mod X files (`.amxx`), side by side. Players who join with the normal Steam game see their menus and texts too.
  Most of what AMX Mod X offers its plugins is there in all four languages, plus ready classes for skins, player classes, game modes, zones, shops, saved player data, timers and HUD texts.
- **Bots that play as a team.** They wait at a corner and go in behind a flash, avenge a mate, close a line of sight with smoke,
  give a rifle to a mate without money, defuse in time and bring hostages home. They get only what a player could see or hear.
  Five levels from easy to elite; aim, reaction, senses, teamwork, grenades and tactics can also be set one by one, for everybody
  or for each team. Against the simpler bots that `bot_brain 0` brings back they win 71 % of the rounds on normal and
  94 % on expert ([all numbers](docs/COMPARISON.md#bots), [settings](docs/dev/bots.md)).
- **Any map**: light, radar, bots and plugins read the map itself, there is no list of names behind them. Tried on the 25 original
  maps and on 16 popular ones made by players (climbing, surfing, bunny hopping, jail, deathrun, zombie, small arenas).
  `sv_map_kind_cfg 1` gives every kind its own settings (`configs/maps/kz.cfg` for `kz_tower`), the timer plugin adds a run clock
  with checkpoints and a list of best times, and `cs-server --check-maps FOLDER` plays through maps and says what is wrong with them.
  Who does not have the map gets it from the server with its sounds and models, in the normal Steam game and in this one
  ([how fast, and from a web address](docs/DEPLOYMENT.md#maps-made-by-players)).
- **Server** with web admin page, replays of rounds and a browser client.
- **Practice**: bullet impacts, grenade paths, hitboxes, checkpoints for climbing maps.

### Same movement at any frame rate

In the original your frame rate decides how far you jump and how fast you get, which is why everybody plays at 100.
ReStrike runs the movement 100 times a second however many pictures it draws. It plays like 100 frames a second at 60, 144 or
360 Hz, the picture in between stays smooth, and nothing caps your frame rate in the game any more.

| Frames a second | Running jump, original | Running jump, ReStrike |
|---:|---:|---:|
| 30 | 172.1 units | 167.5 units |
| 60 | 169.4 units | 167.5 units |
| 100 | 166.9 units | 167.5 units |
| 250 | 166.4 units | 167.5 units |
| 1000 | 166.0 units | 167.5 units (no limit: over 2,000 frames) |

Measured in both games with the same keys on the same spot ([more](docs/COMPARISON.md#jumps-at-different-frame-rates)).
A limit of your own still works: `fps_max 144`, or Options, Video.

### Ray traced light in numbers

RTX 5070 Laptop, 1920×1080, full size, no limit, runs through the maps with weapon in hand. It is written as ordinary compute shaders and does not use the ray tracing units of the card, so it should start on other cards too; only this one was tested.

| Map | Level 2 (default) | Level 4 (highest) | Slowest 1 % at level 4 |
|---|---:|---:|---:|
| de_dust2 | 260 or more | 155 | 104 |
| de_inferno | 260 or more | 157 | 111 |
| de_aztec | 260 or more | 156 | 118 |
| de_train | 260 or more | 165 | 114 |
| cs_havana | 260 or more | 148 | 109 |
| cs_assault | 260 or more | 173 | 131 |
| all 25 original maps | | 151 | 101 |

Pictures per second of the running game on December 26, 2026, each over a recorded run of up to 35 seconds. Level 2 stood at 260 on all six maps, so something else than the light holds it there. At level 4 the slowest maps are cs_747 and de_piranesi with 127, and single pictures took up to 44 ms (de_survivor).

<img src=".github/assets/rtx-off-on.jpg" alt="The same moment without and with ray traced light at the highest level" width="100%">

## Start

### Play

Ready programs for Windows, Linux and macOS are on the [release page](https://github.com/maybewewill/rs16/releases): unpack the archive and start `restrike`. To build it yourself:

```bash
cargo build --release -p cs-client
cargo run --release -p cs-client --bin restrike
```

Choose the folder of your Counter-Strike 1.6 (Steam installs are found by themselves) and press **Play**.

Without the launcher:

```bash
cargo run --release -p cs-client -- --map de_dust2
cargo run --release -p cs-client -- --exec "connect 127.0.0.1:27015"
```

### Run a server

With the ready programs write `cs-server` instead of everything from `cargo run` to the lone `--`, and leave out `cargo xtask mod build`.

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
Of the 26 plugins that come with AMX Mod X 1.10 (build 5484), 25 load and run. All of its 929 functions for plugins
exist; one of them, `GameConfGetAddress`, can only answer "not found", because there is no original program to look into.
The modules `sqlx`, `sockets` and `geoip` do not exist, so `admin_sql` cannot run.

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

Every function with its parameters and an example: [plugin docs](https://maybewewill.github.io/rs16/docs/).
You don't write code? [Copy the AI prompt](https://maybewewill.github.io/rs16/docs/ai.html) into Claude, ChatGPT or Gemini and say what
the plugin should do. The guide as one text: [docs/MODDING.md](docs/MODDING.md).

### Whole features in a few lines

A zombie mode, complete. Some players become zombies, whoever is bitten joins them, the dead come back after five seconds, and a zombie leaps with the key E.
`model="zombie"` is a body of our own with claws and a deep voice; players get it when they join, about half a megabyte:

```python
from cs16 import mod, GameMode, PlayerClass

mod.info(id="my_zombies", permissions=["entities"])

zombie = PlayerClass("Zombie", health=1500, speed=275,
                     model="zombie", weapons=[])

mode = GameMode("Zombies", infect=True, respawn=5, auto=True)
mode.side("humans", team="ct")
mode.side("zombies", zombie, team="t", first=0.4)

@zombie.ability("Leap", key="use")
def leap(player):
    return player.leap(650, up=320)
```

`mods/gamemodes/zombies.py` is the same mode with a countdown, shops, points and skins.

| | |
|---|---|
| `Skins` | Models for players and weapons, chosen in a menu and remembered: free, for sale (`price=`) or given as prizes. The original game downloads them |
| `PlayerClass` | Health, speed, model, voice, weapons and abilities with a waiting time |
| `GameMode` | Rounds with your own rules: who plays what, when it ends and who wins |
| `Zone` | Places that know who is in them, also at full surf speed: heal, shop, race timer. Draw them in the game with `/edit` |
| `Weapon.custom` | A weapon of your own made of one of the game: damage, speed of fire, clip, recoil, spread, price, own model and sounds, and what happens on a hit |
| `Shop` | A menu with prices in money or in points of your own |
| `Prop` | Things in the world that players touch and use, and that fly along a curve |
| `Camera` | Flights of the view along a path, for the start of a round or a tour of the map |
| `PlayerData`, `Hud`, `Scheduler` | What a player keeps after leaving, texts that do not cover each other, functions that run later |

The same names in Python, Rust, C++ and Go. When a plugin is unloaded, everything it made goes with it.

### Plugins to show what is possible

They come with the server, switched off. All of them work for players with the normal Steam game.

| | |
|---|---|
| `/tower 32`, `/pyramid`, `/dominoes`, `/boom` | Crates, barrels and dominoes that fall, tumble and pile up. A physics engine as a plugin, other plugins can use it |
| `weapon_physics 1` | Dropped weapons with weight: they tumble, bounce off walls, slide down stairs and pile up. Shots and grenades send them on |
| `/gravity` | A gravity gun: pull, carry and throw crates, grenades and dropped weapons |
| `/portal` | Two holes in the walls. Players, bullets, grenades and crates go into one and come out of the other |
| `/rewind 4` | The last seconds run backwards for everybody: players, grenades, bomb, doors, money and score. Then the game goes on from there |
| `rewind_on_death 1` | The dead see their last seconds through the eyes of their killer |
| `battle_royale 1` | A battle royale on any map with room for it: a plane, drops, weapons on the ground, crates from the air and a ring of light that closes in |
| `/commander` | Leave your body and lead the bots of your team from above, as in a strategy game: pick them, send them somewhere, let them keep watch or buy. You only see the enemies your team sees |

### Tools for plugin authors

| | |
|---|---|
| `cargo xtask mod new my_gun --lang py --kind weapon` | Starts from a small finished plugin with tests: a weapon, a game mode, a menu, an entity or a command |
| Save the file | The running server takes the new version in about half a second, nobody has to join again |
| `cargo xtask mod test` | Players join, write, press keys and shoot on a server without a window; says what the plugin costs per frame with 32 bots |
| `py p.set_gravity(0.2)` | Python on the server console, inside the running game (`-pyconsole`, off by default) |
| `/inspect` | The screen says what you look at, down to the texture and the plugin that made it, and which plugin takes how long |
| `/edit` | Draws boxes, spawns and models on any map while you play and saves them for plugins |
| `cargo xtask map-check my_map.bsp` | Starts a server on the map, lets bots play and says what is missing or slow |

The two chat commands are for admins and work in the original Steam game, too.

## More to read

- [What the Rust version does differently inside](docs/REWRITE_ADVANTAGES.md)
- [Changes of every version](CHANGELOG.md)
- On the website: [documentation](https://maybewewill.github.io/rs16/docs/), [plugins](https://maybewewill.github.io/rs16/mods/) and a
  [place to try Python plugins](https://maybewewill.github.io/rs16/playground/) in the browser

## Tests

```bash
cargo test --workspace --exclude cs-mod-py
```

More than 5,200 tests. The comparisons with the original need your own copy of the game and are described in [docs/COMPARISON.md](docs/COMPARISON.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE), [docs/LICENSING.md](docs/LICENSING.md) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Counter-Strike and Half-Life belong to Valve. This project is not connected with Valve.
