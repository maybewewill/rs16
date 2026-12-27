# Changelog

All notable changes to ReStrike are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

> **Parity clarification, 2026-12-15.** The 99.7% in v0.2.0 and 100% in v0.3.0 refer to weighted `implemented` ledger coverage. Both tags contain 1,705 entries, including 76 marked `verified`. The 304 findings in v1.0.0 belong to a separate audit. What was really compared with Steam's game, and what still differs, is in [docs/COMPARISON.md](docs/COMPARISON.md).

---

## [1.0.3] - 2026-12-27

### Added

- **Hints for old habits in Python plugins:** after an error such as `'dict' object has no attribute 'iteritems'` the log says what to write instead. The table below has the most important ones.
- **`cs-server --help`** prints the most important options.
- **Plugins with files can be tested:** `--test-plugin` gives every test an empty folder of its own. Before, `mod.read_file` and `mod.write_file` failed there.

### Changed

- **`permissions=[]` gives a plugin no permission at all.** It got the usual ones for the chat, commands, menus, timers, sounds and effects, as if it had no list. Without a list nothing changes.
- **A call of a Python plugin has a time limit** besides its fuel: 2.5 seconds with the usual fuel, one second more for each million. What the game itself needs for it does not count, and no `except` catches it.
- **Work with very long texts and large numbers costs fuel** by its size.
- **Python plugins need less memory:** an object takes a third of what it took, and a tuple that is in many places is there once.

### Fixed

- **A plugin hears of what it did to a full server, in the order in which it did it.** After 64 events of one callback the rest was lost, and what happened at the end of a callback was told first. The limit is 1,024 now. What one hook or chat command causes still ends at 256 hooks, and the log says so.
- **Python plugins with very deep or very large values** get an error now. Some of them could end or hold up the server before.
- **Patterns:** `a{,3}` means up to three, it was read as plain text.
- **Letters with accents** stay as they are in `repr` and in lists; `isalpha`, `isnumeric` and `isidentifier` are right for rare letters.
- **The game in the browser** keeps its hint to choose the folder of the game while there are no files yet.

### Known problem

- **When the plugin `physics` is stopped while it moves things,** with `mod_unload` or `mod_pause`, they fly on through walls. Set `weapon_physics 0` first. More than about 100 weapons in one pile stop it, too. Both will be repaired in the next version. Dropped weapons with physics are switched off by default.

### Python plugins: old habits and what to write now

Since 1.0.2 Python plugins run as real Python does. Up to 1.0.1 these lines worked, or did nothing without a word; now all but one are errors. `--test-plugin FILE` shows them with their line.

| Before | What happens now | Write |
| --- | --- | --- |
| `for k in d: del d[k]`, the same with a `set` | `RuntimeError: dictionary changed size during iteration` | `for k in list(d): del d[k]` |
| `d.items()[0]`, `d.keys()[0]`, `d.keys().sort()` | `TypeError`, `AttributeError` | `list(d.items())[0]`, `sorted(d)` |
| going twice through one `map`, `zip`, `filter` or generator | no error: the second time there is nothing left | `names = list(map(...))` |
| `x.sort(lambda a, b: ...)` | `TypeError: sort() takes no positional arguments` | `x.sort(key=lambda p: p.frags)`, or `key=functools.cmp_to_key(f)` |
| `"%s" % (1, 2)` | `TypeError: not all arguments converted` | `"%s %s" % (1, 2)`, or `f"{pair}"` |
| a function changes a global variable without `global` | `UnboundLocalError` | `global score` as the first line of the function |
| `e` after the `except ... as e:` block | `NameError` | keep it in the block: `error = e` |
| `print "a"` | `SyntaxError` | `print("a")` |
| `0777` | `SyntaxError` | `0o777` |

---

## [1.0.2] - 2026-12-27

### Before you update

- **Python plugins: what real Python refuses is an error now,** and some old plugins did it: deleting from a `dict` or `set` while a loop goes over it (write `for key in list(d):`), `d.items()[0]` (`list(d.items())[0]`), going twice through the same `map`, `zip` or generator (`list(...)` first), `x.sort(lambda a, b: ...)` (`x.sort(key=...)`), `"%s" % (1, 2)`, changing a global variable in a function without `global`, `e` after its `except` block, `print "a"` and `0777`. `--test-plugin FILE` shows such lines before your players do.

### Added

- **Dropped weapons with real physics** (`mods/show/weapon_physics.py`, switched off): they tumble, bounce, slide down stairs and pile up, and shots and grenades send them on. Who may pick up what stays as it was. Works for players with the original game. `weapon_physics`, `weapon_physics_max` and `weapon_physics_spin` set it. See [docs/SHOWPIECES.md](docs/SHOWPIECES.md).
- **Physics for other plugins:** `physics.adopt` gives any thing of the game a body, `physics.release` takes it back, `physics.moving` counts what moves.
- **Python for plugins is Python 3.12 now:** classes with everything that belongs to them, `match`, generators, closures, decorators, big whole numbers, all of the formatting, and 22 modules, among them `dataclasses`, `enum`, `itertools`, `datetime` and `typing`. Its results are compared with those of the Python of python.org by several hundred programs. What is left out names what to use instead ([docs/MODDING.md](docs/MODDING.md#1-python-3-modspy)).
- **Tests of plugins that need others:** `--test-plugin` runs more plugins beside the tested one with `--with PLUGIN`, or with a line `# --with PLUGIN` in the file with the tests. With `--gamedir` the models of the game are there, too. Each player of a test has a Steam id of their own now.
- **Website** at <https://maybewewill.github.io/rs16/>: the whole film with sound, what the game can do to try out in a console, downloads, and the game in the browser under `play/`.
- **Documentation for plugins like the one of AMX Mod X:** a page for every topic with all functions, hooks and constants in Python, Rust, C++ and Go, each with parameters, the permission it needs and an example that was run. A search for everything, and a table that says for each name of AMX Mod X what does the same here. `cargo xtask docs-build --out DIR` makes the pages from the source.
- **Let an AI write your plugin:** `docs/ai-prompt.txt` on the website holds the rules, three working plugins and the whole interface. Copy it into any AI and say what you want.

### Changed

- **The movement no longer depends on the frame rate.** It runs 100 times a second at any frame rate, and the picture in between stays smooth. A running jump is 167.5 units long at 30, 60, 100, 250 and over 2,000 frames a second; in the original it goes from 172.1 down to 166.0 ([numbers](docs/COMPARISON.md#jumps-at-different-frame-rates)). Smoke clouds and the crosshair keep the pace of 100 frames a second too. `cl_cmd_100hz 0`, or the check box on the Video page, brings the original's behaviour back.
- **No limit of 100 frames a second in the game.** `fps_max 100`, which the config files of the original hold, is no longer a limit while you play. Any other number above 0 still is, and so is 100 with `fps_override 1`.
- **Ray traced light says no without a graphics card.** On a computer where the processor draws, every picture would take seconds. `r_rtx 3` now draws the map as always there and says why in the console, and the options do not offer it.

### Fixed

- **Functions for plugins take every argument by its name**, as the documentation shows them. A wrong name, a wrong type, an unknown item, model, team or permission is an error that says what is right; before, many calls did nothing without a word. A test compares all functions with `sdk/python/cs16.pyi`.
- **Two plugins that want the same command** are named in the list of errors.
- **`hitgroup` can be changed** in the hook `player_trace_attack`, fields that cannot be changed say so, and `None` stands for what is not known before the game acted.
- **Knockback** set by a plugin works for every weapon, and players can be keys of a `dict`.
- **`radius_damage` of a plugin spares the teammates** of the attacker while `mp_friendlyfire` is 0.
- **Long menus** of plugins go on to a next page instead of losing their end in the original client.
- **The screen shakes as in the original:** the frequency of `env_shake` was sent 16 times too high.

---

## [1.0.1] - 2026-12-27

The project is called **ReStrike** now, `rs16` for short. It was `cs16-rs` up to 1.0.0.

### Before you update

- **No more Instant Demo:** every program now needs your Counter-Strike 1.6 folder. The demo button of the setup screen, `--demo` of `cs-client` and of `cs-server`, and the demo buttons of the web client and the Python playground are gone. The game no longer contains the generated maps and models.
- **A server loads plugins only when told to:** with `--plugins-toml`, `--mods-dir`, `--amxx-dir`, or a `cstrike/configs/plugins.toml` in the game folder. The `configs/plugins.toml` beside the program no longer counts by itself, so a plain start is the original game.
- **The web admin needs `--admin`:** `/admin` and its `/api/*` routes are no longer served with `--web-port` alone. If you use the admin page that way, add `--admin`. The web client, `/servers`, `/api/server-info` and the documentation pages stay as they are.
- **Bots have a new brain,** also on servers. `bot_brain 0` brings the old one back (see Bots below).
- **`map` on a running server starts a new server,** as in the original: players are sent away with "Server shutting down" and the log has `Server shutdown`, as after `quit`. `changelevel` keeps everybody.
- **The server log is now the one of the original,** with other words and order, and local times.
- **Server commands changed:** `kick` takes a name or `#userid`, never a bare slot number. `status full` is gone. `condump` takes no name (it writes the next free `condumpNNN.txt`), `stop` only ends a recording and `stopdemo` only a playback. `logaddress` no longer clears the list of `logaddress_add`.
- **One rcon packet is one command,** as in the original: what stands behind a `;` belongs to it.
- **Plugin changes:** the hook `round_start` now gives the number of the round that starts (it was too small by one). In Python, `run_usercmd` and `post_usercmd` give the command length as `ev.msec`, not `oldbuttons` (that one is in `player_pre_think` only). Retakes now needs the `traces` permission. In Python an unknown name on a player, an entity or `mod` is now an error. `touch` is told once, not twice.
- **Old client settings:** `net_graphheight` and `net_graphsolid` are gone (use `graphheight`). Number pad binds use the names of the original, and numpad Enter is no longer `ENTER`. `spec_menu 1` alone no longer opens the menu.
- **Some settings are reset by themselves,** twice a second, as in the original: `r_drawviewmodel`, `cl_pitchup`, `cl_pitchdown`, `lightgamma`, `direct`, a `sensitivity` below 0.2 or changed by a jump, and an `m_pitch` below 0.022. A changed view limit or light also kills the player.

### Added

#### Game

- **All light traced, live** (`r_rtx 3`, off by default, `Options -> Video -> Ray tracing`, desktop only): everything that glows lights the world from the very point where it is drawn: sun, sky, lamps, fire, shots at the tip of the barrel, tracers, sparks, explosions, flashbangs, the lamp of the bomb, beams and glows of plugins, and flashlights. A shot through a silencer gives none. Light bounces off the walls, and metal, wet floors, water and glass mirror the scene. Models and textures stay original. It does not use the ray tracing units of the card, so it should start on other cards too; only an RTX 5070 Laptop was tested. It works on custom maps too.
- **Ray tracing quality:** `r_rtx_quality` goes from 1 (fast) to 4 (max), default 2. Level 4 adds sun beams, relief in stone and brick and sharp sun shadows. A map or card that cannot take it is drawn as always, and the console says why.
- **Custom crosshair** (`cl_crosshair_custom 1`, off by default) with the cvars and ten styles of CS2, sized in CS:GO units or pixels. `print_crosshair_code` gives a `CS16-` code, and `apply_crosshair_code` also takes codes of CS:GO and CS2.
- **Radar like CS2** (`cl_radar_custom 1`, off by default) with the overview picture of the map and cvars for size, place, zoom, icons and opacity. One thin rim in the HUD color, a north mark (`cl_radar_north`), and a disc for each teammate with their view direction (`cl_teammate_colors_show`: 0 one color, 1 a color each, 2 with a letter). 16 colors, none twice in a team.
- **Teammates on the radar:** a teammate outside is a turning triangle on the rim, the bomb carrier is an orange square, and dead teammates leave a cross.
- **Noise rings** (`cl_radar_noise` sets opacity) show how far your steps, landings, shots and other sounds are heard. Walking and crouching make none. They show in demos and without a sound device.
- **Enemies on the radar** (`cl_radar_enemies 1`): a red disc only while you really see them, then a red `?` that fades in 5 seconds, and a red cross where you saw one die. Walls, doors, players, hostages, smoke, fog, the scope and blindness hide them.
- **Places on the radar:** red outlines around bomb places and green ones around rescue zones (`cl_radar_sites`), with letters A and B from the map or its `.nav` file. The name of your place is under it (`cl_radar_place_name`).
- **Radar zoom and size:** `toggleradarscale` switches between `cl_radar_scale` and `cl_radar_scale_alternate`, `cl_radar_scale_dynamic 1` zooms out to your team and bomb, and `cl_radar_square_with_scoreboard` makes it square and larger with the scoreboard.
- **Radar on every map and for spectators:** a map without overview picture gets one drawn from its floors, of your storey. The darkness of the ground is set with `cl_hud_radar_background_alpha` (0.85), and a thin line runs around the map (`cl_radar_map_edge`, 0 removes it).
- **Buy menu like CS2** (`cl_buymenu_style 1`, off by default, also in `Options -> HUD`): all categories side by side, two number keys to buy, and it stays open. It works on every server. `cl_buymenu_icons 0` shows the original pictures, `cl_buymenu_background_alpha` sets how dark it is.
- **HUD color** (`cl_hud_color`, 0 is the original amber): ten colors, the team color, or your own with `cl_hud_color_r`, `cl_hud_color_g` and `cl_hud_color_b`, with a picker in `Options -> HUD`.
- **Hide extras:** `cl_mod_hud 0` hides what mods draw over the HUD, and `cl_touch_buttons 0` hides the touch buttons of the web client.
- **Options with our own pages:** tabs for Crosshair, Radar and HUD, a live crosshair preview, plain explanations for every setting, and a Video page for anti-aliasing, anisotropic filter, frame limit, graphics card and ray tracing.

#### Bots

- **A second brain, `bot_brain 1` (default):** bots plan the round with their team, learn where enemies come from, use grenades with a purpose, share money, rescue hostages and answer the radio. They know only what a player could see or hear. At every level it wins more rounds than the old one. See [docs/dev/bots.md](docs/dev/bots.md).
- **Levels 0 to 4:** aim, reaction, senses, teamwork, grenades and tactics can be set one by one, for both teams or each, while playing.
- **Bot settings in `New Game` and `Options`:** number, team, brain, difficulty, what they may buy, and sliders for their skills and aggression. A button resets them. The page `Bots` changes them in a running game of your own.
- **Bots find more ways:** vents and narrow stairs, long slopes, ladders behind crates and doors opened by floor plates, and they avoid clip brushes and rails. Navigation meshes are made anew once.
- **Bots against bots without a window:** `cargo xtask bots arena --map de_dust2 --a "..." --b "..."` compares two bot settings and counts rounds, kills, trades, grenades, wasted shots and stuck bots. See [docs/dev/bot-arena.md](docs/dev/bot-arena.md).
- **Bots hear what a player at the same place would hear:** steps near by, silenced shots only from close, rifles and the AWP from far. Lower levels hear less.

#### Maps made by players

- **A map check:** `cargo xtask map-check FILE|FOLDER...` loads each map, plays it with bots for half a minute and says in plain words what is wrong, such as missing files, unknown entities, too few spawns or limits of the original client.
- **For server owners,** `cs-server --check-maps FILE|FOLDER...` does the same check. It needs no network.
- **Speakers, doors and buttons speak** like in the original: a `speaker` says a sentence of its group, a locked door or button says why, and an `ambient_generic` may name a sentence of `sound/sentences.txt`. The client reads only the first `sentences.txt` it finds, like the original.
- **Settings for each kind of map:** with `sv_map_kind_cfg 1` (off by default) the server runs `configs/maps/kz.cfg` for `kz_` maps, `surf.cfg` for `surf_` maps and so on, then restores the old values.
- **Plugins for some kinds of maps:** `maps = ["kz", "bhop"]` in `configs/plugins.toml` loads a plugin on such maps only.
- **A clock for runs** (`mods/gamemodes/timer.py`, off by default): starts and ends at kz buttons or at boxes `kz_start` and `kz_end` made with `/edit`, with stops `kz_stop_1`, `kz_stop_2`, and `/cp`, `/tp`, `/top`, `/best`. The server keeps best times.

#### Plugins

- **Python on the server console** (`-pyconsole`, off by default): `py p.set_gravity(0.2)` runs at once, `py_file NAME` runs a file of `configs/py`, `py_clear` ends what was started. Only at the server itself, or with the rcon password after `-pyconsole_rcon`. See [tools for plugin authors](docs/MODDING-TOOLS.md).
- **Tests for plugins:** `cs-server --test-plugin FILE` (or `cargo xtask mod test`) runs the `test_*` functions on a server without a window, with players that join, chat and press keys. The exit code tells a build server the result. See [testing a plugin](docs/MODDING-TOOLS.md#testing-a-plugin).
- **New plugins from a template:** `cargo xtask mod new NAME --lang py|rust --kind weapon|gamemode|menu|entity|command`, with tests. Players with the original game need no file for the new weapon.
- **`/inspect` for admins** (`mods/tools/inspect.py`, off by default): shows what you look at, with its texture, plugin and map keys. `/inspect hooks` lists the time each plugin takes (`mod.trace_texture`, `entity.maker()`, `mod.call_times()`).
- **`/edit` for admins** (`mods/tools/edit.py`, off by default): make, move, turn and delete boxes, points, spawns and models in the game, saved as named places.
- **Named places of a map:** one file per map, `configs/places/<map>.toml`, read with `mod.places("shop")`, `mod.places_near(point, 5)` and `mod.place_in_view(player)`. See [the guide](docs/MODDING-TOOLS.md#named-places-of-a-map).
- **Classes for whole features** in Python, Rust, Go and C++: `Scheduler`, `PlayerData`, `Skins` (with `/skins` and `mods/examples/skin_shop.py`), `Zone`, `Hud`, `Prop`, `Shop`, `PlayerClass`, `GameMode` (`mods/gamemodes/zombies.py`) and `Camera`, with examples in `mods/examples/`. Far fewer plugins have run in C++ than in the other languages. See section 4 of [the modding guide](docs/MODDING.md).
- **A zombie of our own** for `PlayerClass(model="zombie")`: body, skin, hands with claws, all movements and a deep voice are made by a program in this repository, and players get the files when they join (about half a megabyte). The zombie mode, Zombie Plague and the infection modes use it.
- **The game can go back in time:** `Rewind` keeps up to 60 seconds. `back(6)` runs them backwards for everybody and `watch(...)` shows one player the past through another's eyes, also with the original client. `entity.goes_back()` includes your entities. See [the showpieces](docs/SHOWPIECES.md).
- **Commander,** a plugin that comes with the server: with `/commander` a player leads the team's bots from above. See [the showpieces](docs/SHOWPIECES.md).
- **Battle royale,** a plugin that comes with the server: `battle_royale 1` on any map. See [the showpieces](docs/SHOWPIECES.md).
- **Physics** (`physics` in `mods/show/physics`, switched off): crates, barrels, planks and dominoes fall, pile up and are pushed by players, bullets and grenades. `mods/show/crates.py` has `/tower 60`, `/dominoes` and `/boom`, and `/rewind 6` brings a blown up tower back. See [docs/physics-and-portals.md](docs/physics-and-portals.md).
- **Gravity gun** (`mods/show/gravity_gun.py`, switched off): `/gravity` pulls, carries and throws crates, grenades and dropped weapons.
- **Portals** (`mods/show/portals`, switched off): `/portal` makes a blue and an orange hole. Players, bots, bullets, grenades, weapons and crates go through with their speed.
- **Entities and traces, answered at once** in Python, Rust, Go and C++: make entities, read and set every field of `entvars_t`, find them by class or radius, trace a line or box. Download files with `precache_model` and `precache_generic`. `trace_lines` and `set_entities` do many at once. See [the modding guide](docs/MODDING.md).
- **Orders for bots:** `bot_go`, `bot_hold`, `bot_attack`, `bot_follow`, `bot_free`, `bot_buy` and `bot_task`, which says what a bot is doing.
- **Buttons and sight:** `take_buttons` and `taken_buttons` keep buttons from the game, `set_sees` hides an entity from one player, and `observe` lets a player look from any place.
- **Call other Python plugins by name:** `physics = Plugin("physics")`, then `physics.box((0, 0, 100), 32)`. Also new: `mod.contents_at`, `entity.tie()` and `player.hold_fire(seconds)`.
- **Bullets and damage:** the hook `bullet` with `redirect_bullet`, and `entity_take_damage` for everything that is hurt and is no player.
- **Sixteen more hooks:** `player_trace_attack` (hits before armour), ducking, weapon idle, holster, secondary fire and animations, speed, respawn, buying, spawn choice, round end, team change, dropped weapon, Steam id, cvar answers and changes. A hook that never comes is named in the log.
- **More hooks:** `entity_use`, `set_model`, `log_event`, `player_blind` (who a flash blinds), `entity_sound` (stop or replace sounds) and `map_key_values` (map entities). `set_lights` changes the light of the map. Entity hooks can name the classes they are for.
- **Messages of the game:** send any message the original client knows, temporary entities too, and hear, change or stop the game's (hook `user_message`). What the client could not read is refused with the reason.
- **Weapons of your own:** `Weapon.custom` builds on a game weapon with its own models, sounds, damage, fire rate, magazine, reload, recoil, spread, speed and price, with functions for shots and hits (Python, Rust, C++, Go).
- **Weapons and items:** `player.weapon(id)` (clip, ammo, silencer, burst), `mod.item("ak47")`, the planted bomb with its time and defuser, dropped weapons and boxes, hostages and spawning with a knife.
- **Player data:** `player.is_bot`, `is_bot()`, `IsBot()`, `player.stats()`, god mode, noclip, gravity, speed, model, zoom, zones, bomb, VIP, shield, last attacker, aim target, userinfo and time on server; admin flags can be set. `player.buttons` and `player.old_buttons` work everywhere.
- **Sight and cameras:** `player.can_see`, `player.in_view_cone`, `player.view_angles`, `player.look_dir`, `player.camera(...)` and `player.view_entity`.
- **Voice, menus and hits:** `player.voice`, `player.let_hear(other, yes)`, `set_speak` and `get_speak` in AMXX, `player.open_menu`, `player.close_menu()`, and `mod.let_hit([1])` for headshots only.
- **World actions:** `ent.damage`, `mod.radius_damage`, use, touch and think of an entity, step and drop to floor, model sequences and controllers.
- **Round, map and server:** `mod.round`, `mod.end_round`, `mod.time_left`, `mod.objectives`, `mod.now()`, `mod.server_info`, `mod.local_info`, `mod.is_map_valid`, `mod.set_game_name`, `mod.on_pause`, `mod.on_unpause` and whether the server is dedicated.
- **Commands:** command flags and descriptions, `mod.commands()`, `player.client_cmd`, `run_command`, `find_target` and `show_activity`, as in AMX Mod X.
- **Cvars of plugins** with help text, limits and flags: `mod.register_cvar`, `on_change` and `player.query_cvar`. Limits also hold for the console and AMX Mod X plugins.
- **Every field of a command:** the whole command in `run_usercmd`, and what a client gets in `update_client_data` and `add_to_full_pack`, to read and change (`e.fields`).
- **Files and hashes:** each plugin has a folder `data/plugins/<id>/` (permission `files`), `mod.log_event` writes to the server log, `mod.read_binary(path, "i16")` reads numbers, and `mod.hash`, `mod.hash_file`, `mod.hash_game_file` give hashes. The new permission `game_files` lets a plugin read files of the game folder.
- **Also for plugins:** `Vault` values know how old they are, `mod.plugins()` lists the plugins, their state and cvars. Sounds take `attenuation` and `pitch`, as in `emit_sound(..., attenuation=0.8, pitch=100)` or `Sound`. Python has `import re`.
- **More AMX Mod X:** all 929 natives of the modules, such as `get_pdata_vector`, `get_ent_data_string`, `get_gamerules_int`, `cs_*`, `set_speak`, `set_user_hitzones`, `radius_damage`, `trace_forward`, `vdformat`, `gameconfig.inc` and every Ham hook type. `FM_GetGameDescription` is called and `is_dedicated_server` is right in local games.
- **Bots that join** are now heard by `client_put_in_server` and `client_authorized` (in AMXX `client_putinserver` and `client_authorized`).
- **Slow plugin calls are logged** above 100 ms, for example `[shop] timer pay took 312 ms`. A Python function with `yield`, which never runs, is named in the log.
- **Go plugins** may do four times as much for the same `fuel_per_frame`.
- **Release archives** hold every plugin of this repository, the showpieces and examples too, and the plugin modules that the tests have run.

#### Server

- **A warning in the log** of a server started with `--admin`: whoever knows the rcon password can change and load plugins.
- **The Docker image has a health check.**

### Like the original

- **Game windows** wait for each other (welcome, team, class, buy menu, briefing). The scoreboard key shows it over these, Enter closes a text window, Escape closes the window in front, and a server `slot10` no longer closes the buy menu at a new round. Menus, a flash, a shake and a centre print stay over a new round.
- **Keyboard in menus:** arrows and Enter work the game menu. Enter closes the buy menu and picks the automatic choice in team and class menus. `0` leaves a menu open that has no Cancel button. Options opens with the cursor in your name.
- **Game menu and console:** Escape over a game closes the menu too, and other windows come back with the next menu. The console opens with the menu behind it and its key closes both.
- **Windows and lists:** New Game, loading, errors, passwords, player list, demos and quitting have the original's places, sizes, texts and keys. New Game offers the game's own maps and starts with the settings in `settings.scr`. The player list shows you and the bots (`CPU Player`) and mutes with Enter.
- **The options count only after OK or Apply,** so a new name no longer reaches the server letter by letter. The Advanced and content lock windows write at their own OK.
- **The server browser** has the windows of the original: pages with their columns, sorting, filters and menus, server information with waiting for a free place, and adding a server by address, which also tries the usual ports. The map filter compares the start of the name. A silent server is asked four times, every `cl_resend` seconds, then you get "Failed to contact game server". `cl_masterserver` names the master server that knows the internet servers (`cs-master`); before, only one on your own computer was asked.
- **Number pad and Windows key** have the names `KP_END`, `KP_ENTER`, `KP_MUL`, `WIN` and so on. Number pad binds did nothing before on desktop, and the Keyboard page now takes these keys.
- **Network timing:** each update waits the whole interval, so `cl_updaterate 30` at 100 frames a second gives 25 updates a second, as on `hlds.exe`. A silent player (`sv_failuretime`) gets none, packet headers count against `rate`, held back frames count as choke, and lost updates are reported as the original does.
- **First round sooner:** it starts about a second after the map (it was almost two), because the first frame after a map change takes 0.8 seconds of game time.
- **Grenades** tumble as in the original, and a dropped shield belongs to the player who dropped it.
- **Driving a train:** a player can drive a `func_tracktrain` with the use key and forward and back. Nothing happened before.
- **Custom maps:** the server reads `maps/<map>.res`, so players can download the wads, skies, models and sounds a map brings.
- **The server log:** kills, rounds, the bomb, hostages, the VIP, teams, names, chat, connects, kicks, changed cvars and map starts, in the same words, so that statistics programs and `register_logevent` of AMX Mod X work. `mp_logdetail`, `mp_logmessages`, `mp_logecho`, `sv_logsecret` and `sv_log_singleplayer` work as there. Passwords are never written.
- **A change of the map:** the log shows `disconnected` for everybody and the end of the round before `Loading map`. Plugins hear `client_disconnect` before the map ends and `client_connect` for the new one, with the same `userid`. The connection keeps its own values. The log says `STEAM USERID validated`, and rcon lines in `Rcon` and `Server say` keep their line feed.
- **Server console commands say what the original says:** `kick`, `users`, `user`, `stat`, `say`, `maps`, `map`, `changelevel`, `version`, `echo`, `serverinfo`, `localinfo`, `setmaster`, `reload`, `heartbeat`, `log`, `logaddress`, `logaddress_add` and `logaddress_del`. `ping`, `pause`, `tell`, `showinfo` and `dropclient` belong to a client. A client's `tell` reaches the named player, and a player who leaves is announced as `<name> dropped`.
- **Bans:** `banid`, `removeid`, `listid`, `writeid`, `addip`, `removeip`, `listip` and `writeip` work as in the original.
- **`status` prints the table of the original** on the server console, over rcon and for a player who types it. `status log` writes `status.log`.
- **rcon answers every command,** also one that prints nothing, so tools no longer wait for it. `rcon` without a password is told `Bad rcon_password.`, and long answers break between two lines.
- **The client console:** `bind` and `unbind` with their rules (a capital letter is its own key, Escape and the console key return after `unbindall`), `exec`, `cvarlist`, `cmdlist`, `fullinfo`, `setinfo`, and server commands without a server. A cvar typed alone only shows its value. An unknown command does nothing without a server.
- **The console window:** it suggests commands and cvars, Tab and the arrows walk through them, the arrows also bring back the last 100 lines, long lines wrap and text can be copied. Every kill is written to it. Map names after `map` are suggested only with `con_complete_maps 1`.
- **Missing console commands now exist:** `entities`, `gamedir`, `gg`, `listen`, `removedemo`, `upload`, `fullserverinfo`, `spec_help`, `spec_decal`, `hud_saytext`, `snapto`, `contimes`, `soundfade`, `spawn`, `career`, `save`, `load`, `autosave`, `maxplayers`, `hpklist` and the other `hpk` commands, `soundinfo`, `soundlist`, `gl_dump`, `gl_texels`, `waveplaylen`, `interp`, `timerefresh`, `pointfile`, `flush`, `envmap` and the Steam ones.
- **Demo and player commands:** `listdemo`, `swapdemo`, `setdemoinfo`, `appenddemo`, recording time at `stop` with `developer 1`, `spec_scoreboard`, `voice_showbanned`, `scr_ofsx/y/z`, `slist`, `pingservers`, `list`, `connect <n>` (with `cl_slist` for local servers), `cl_messages`, `spec_pos` and `commentator`. `delta_stats` and `delta_clear` count fields.
- **More spectator and camera commands:** `cmdlist` also names the camera buttons. `spec_drawnames`, `spec_drawcone` and `spec_drawstatus` now flip the `_internal` cvars; an older `config.cfg` keeps its choice.
- **`-condebug`** (also `condebug`) writes the console to `qconsole.log`.
- **83 cvars that were unknown** exist, so an old `autoexec.cfg` no longer sends them to the server. These work: `r_dynamic`, `r_novis`, `r_norefresh`, `r_drawentities`, `gl_wireframe`, `r_wadtextures`, `chase_active`, `chase_back/right/up`, `dev_overview`, `scr_connectmsg/1/2` (with `r_norefresh 1`), `scr_printspeed`, `showpause`, `con_shifttoggleconsole`, `sdl_double_click_time/size`, the nine `room_*` of the reverb and `snd_show`.
- **More of these cvars:** `ip`, `clientport`, `ip_clientport`, `ui_cmd_on_connect`, `disconcfgfile` and `sv_uploadmaxcount` work too. The others say that they do nothing. In a game with more than one place, `r_dynamic`, `r_novis`, `gl_wireframe`, `chase_active`, `snd_show` and, without cheats, `r_drawentities` are put back.
- **Controller cvars** of the original (`joystick`, `joyname`, `joyadvanced`, `joyadvaxis*`, `joyadvancedupdate`, `joysupported`) exist. The client does not read a controller yet.
- **Locked cvars:** `sv_cheats`, `sv_zmax` and the like are locked on foreign servers, and the flags of 33 cvars are the original's. A new installation starts with `gl_ansio 16` and `net_graphwidth 150`.
- **Messages to the server:** a command sent without arguments ends in a space and a line feed (`drop `), arguments keep their quotes (`tell "John Smith" hi`), `setpause`/`unpause` are sent when menus open and close and after a map loads, and `stat`, `maps` and `version` answer a client.
- **Cvar changes** are shown in the players' console (`"mp_c4timer" changed to "35"`).
- **Chat:** typed quotes stay in the line, and AMXX plugins get them with `read_args`. A `say "/dash"` from a file with Windows line ends now works as a chat command, and `player_say` and `remove_quotes` no longer see the extra quote.
- **AMX Mod X log events:** several conditions of `register_logevent` about the same argument mean one of them. A bot has its `userid` at once.
- **Message window and scoreboard:** the message window shows pages of servers and plugins (tables, styles, fonts, scroll bars), holds 1535 characters, opens every window a server sends (`/top15`, but not text sent before the HUD starts) and never loads anything from the network. The scoreboard shows money only when a player on a team has a value, and players without a team in grey. Kills stay readable beside the open scoreboard.
- **The menu of a spectator** opens with the duck key and works like the original's, with mouse and keyboard. The use key changes the small second picture.
- **The briefing on `i`** (`showbriefing`) is a text menu from the server. Spectator help and briefing open the plain text window, and a server can open it too (`VGUIMenu` 4, 5 and 9).
- **`net_graph`, `cl_showfps` and `developer 1`** look like the original's. Loss and choke are in `net_graph 3` only. The frame rate is white. `developer 1` shows the last thing printed.
- **Glow and `r_speeds`:** glowing players and models have the original's broad, slowly moving sheen (`kRenderFxGlowShell`, `set_glow`). `r_speeds` prints the line of the original into the console and no longer draws our own text on the screen.
- **Players collide with hitboxes** of a `SOLID_BBOX` entity whose model has flag 512 (`STUDIO_TRACE_HITBOX`), turned as the entity is.
- **Player info** keeps to 256 bytes. A longer one stopped your own `setinfo`.
- **Six players of one address** can join at once; the next one asks again. The sixth used to be refused.
- **Effects of AMX Mod X plugins** (beams, sprites, explosions, lights, bubbles and other `SVC_TEMPENTITY`, `SVC_DIRECTOR`, `SVC_WEAPONANIM` messages) now reach players. Additive and glow sprites add full colour, and `kRenderTransColor` shows models with their texture.
- **More plugin effects look right:** `TE_LINE`, `TE_BOX`, `TE_SHOWLINE`, beams tied to your own player, growing beams, brushes in `kRenderGlow`, black on brushes and glow shells, additive models and `kRenderFxDeadPlayer`. A plugin camera (`attach_view`, `set_view`) shows the gun only through your own eyes.
- **Plugin texts on screen** (`show_hudmessage`, `show_dhudmessage`) use the original's sixteen slots. Text menus are easier to read on dark ground.

### Faster

- **The client** makes more pictures per second than the original in all seven recordings that were measured, 47 to 83 % on an RTX 5070 Laptop. Numbers: [docs/COMPARISON.md](docs/COMPARISON.md).
- **The dedicated server sleeps** between frames. An empty server no longer uses a third of a processor core. `-pingboost 1` to `3` still trade processor time for timing.
- **The server keeps its frame rate:** at 100 frames it made only 71 to 79 when Windows woke it late.
- **An idle server** no longer spends 1 ms per frame copying the list of game files, and few players no longer start threads every frame.
- **Plugin reload:** reloading a Python plugin takes about a third of the time.

### Fixed

- **A wrong file request** of a player can no longer stop the server, and a wrong file list of a server no longer stops the client. Files that are too big are refused before they are read.
- **Map downloads work:** players without the map get it. Large files, repeated requests and slow downloads no longer drop them. Our client takes files up to 64 MB, and `sv_filetransfermaxsize` and `sv_downloadurl` work as in the original.
- **Missing custom files:** a player without some file named only in `maps/<map>.res` can join. The console says how many are missing and names five. `--check-maps` shows which are missing or too large. A list above 1 MB is not read.
- **A map that cannot be read** shows a window with the reason. A broken map no longer stops the server.
- **Odd data stops nothing:** what players, servers, recordings, sprays, sounds and other files send or hold is checked before it is used, in the server, the client, the browser port and the web admin.
- **Rounds recorded by the server** are watched like recordings of HLTV, here and in the original game: with names, scores, health and round time, the shots and sounds of the whole map, through the eyes of any player, from behind or in free flight, and with a camera that goes on to a living player by itself. A downloaded recording had no models and sounds before. The replay in the web admin names the weapon of each player and marks only the real carrier of the bomb. In long rounds the players no longer flicker.
- **The original game can watch through `cs-hltv`.** It connected and was sent away after half a minute. Now it sees the players, names, score and round time, and it goes along to the next map. In front of an original server the relay has to be there before the match: when it came later, teams, score and time were missing. `--ip` picks the address the relay uses.
- **Glowing lamps** (`env_glow`) are back on 13 original maps, such as de_train, de_nuke, cs_italy and cs_havana.
- **A map with very much light** keeps all of it.
- **Spray:** your chosen picture and color are sprayed (kept as `tempdecal.wad`).
- **Tabs and lost connections:** a tab click in a menu window turns the page again, and a lost connection shows the server's reason.
- **Crosshair in free look** (`cl_observercrosshair`) is drawn.
- **Bots drop to the floor** in freeze time instead of floating.
- **The first bot of a new map** plays. After a map change it stood still until the next map.
- **`sv_showhitboxes`** no longer covers your view or shows a shield box on players without one.
- **A key in a game menu** (radio, buying, team) no longer chooses in an older plugin menu.
- **What plugins store survives a restart.** `mod.storage`, vaults and `/rank`, `/top15` were only in memory. They are now files in `data/storage/`. A broken file is put aside, a second server in the folder saves nothing and says so, and keys with a `:` are no longer dropped.
- **One error no longer ends a plugin.** Only its callback stops. A crashed WASM module is started again. Only 100 errors in ten seconds pause a plugin, and `mod_reload` brings it back.
- **Plugin mistakes show on the server console** with name, file, line and message. A missing permission is named, and calls made while loading run at map start. Output of `print` and `mod.log` shows up too.
- **Plugin texts:** `lang.toml` beside `mod.toml` is now read also for Python and C++.
- **HUD texts with `#`:** a plugin text such as `#1 of 5` or a player name is seen. The original client took it for the name of a translation and showed nothing.
- **Long words with `#`** in the chat of a plugin are divided by the server.
- **Plugin weapons:** what a plugin writes into the clip during a shot is no longer lost.
- **Plugin timers** loaded or restarted in the middle of a map count from that moment, not all at once. Repeating timers keep going after a map change.
- **Python calls between plugins** get every argument.
- **`set_angles`** turns the view the right way. Before, looking down turned up.
- **AMXX hooks and events** (`register_message(SVC_TEMPENTITY, ...)`, `register_event("23", ...)`) also see the game's effects, weapon animations and room sounds.
- **`cs_get_item_id` and `cs_get_item_alias`** know the same names as the original.
- **`set_lights("#OFF")`** gives the map its light back.
- **Plugin downloads:** a plugin that only runs on the server no longer asks players to allow a download. A player who says no to a mod sees its text, and a mod allowed late gets what the server already told.
- **A server built without Python** (`--features mod-py`) leaves Python plugins out and says so, also with a Python package in the plugin folder.
- **Retakes** equips everybody once per round, finds bomb sites in the map itself and, like Multi-1v1, puts no player inside a wall. Mods get `stand_spot`, `walk_area`, `ent_get_bounds` and `ent_set_angles`.
- **`/vipmenu` key 0** closes the menu.
- **`/report`** writes to the log and tells the admins.
- **Admins removed** from `admins.toml` or `users.ini` lose their rights when the web admin saves the file, and new ones get them at once.
- **Admin menu and map vote** offer `de_dust` instead of the missing `de_mirage`.
- **Modes with infection:** nobody hurts their own side, whatever `mp_friendlyfire` says.
- **Zombie Plague:** whoever is infected changes the team at once, the first zombie is chosen by chance and not always the first player, a round ends when no human or no zombie is left, and `zp_infect` is for admins only.
- **Deathmatch, GunGame and 1v1 arenas:** a death no longer ends the round while the dead come back or other duels go on. Everybody comes back who has a team, also who joined late or chose a team again. After `mod_reload` the arenas start new duels within seconds. `gg_kill`, `dm_respawn` and `arena_start` are for admins only, and the arenas show their texts with older language files too.
- **Who ends a round:** a plugin that stops `round_end_check` keeps back only that a dead team loses; the bomb, a rescue, the VIP and an escape still end the round. When a plugin stops the end itself, nothing is counted or shown, and `mod.end_round` says `False`.
- **The bomb text of the statistics plugin** names the time that `mp_c4timer` sets, not always 35 seconds.
- **The panels of CSDM and Zombie Plague** are at the top middle, not over the radar.
- **Long plugin loops** no longer end a server that was built without link time optimization.
- **`give`** works with `sv_cheats 1` (`give ak47`, `give item_assaultsuit`).
- **`sv_kz_mode 1`:** checkpoints from before the start no longer shortcut the way, noclip ends a run, and more start and end button names are known.

### Removed

- **What only works with Steam:** the `Friends` page of the server browser, its filter for a valid Steam account, and `Enable Steam Networking` in `New Game`. Files of the original with these settings are read as before.

## [1.0.0] - 2026-11-29

First stable `1.0.0` release of **`cs16-rs`**, closing all **304 / 304** items from the exhaustive zero-gap Steam Build 10210 parity audit (`291 VERIFIED` implementations + `13 INVALID-CONFIRMED` claims independently proven against retail Build 10210 DLLs and `cstrike/delta.lst`), completing two rounds of red-team binary disassembly and security hardening (`RT1` + `RT2`), finishing Lane E AMXX/Mod/Browser VGUI2 parity, and adding opt-in FSR 1.0 & Hybrid RTX rendering (`r_fsr 0` / `r_rtx 0`).

### Added & Changed

- **304 / 304 Exhaustive Zero-Gap Parity Closure (Steam Build 10210):**
  - Closed every tracked item across all 7 audit tracks (`T1` Engine/Proto/Server/HLTV/Master: 77, `T2` Cross-Cutting Weapons/Anim/Sound: 16, `T3` Client Render/Audio/Prediction/Demo: 59, `T4` Client UI/HUD/VGUI2/CVars/Binds: 54, `T5` Game Rules/Entities/ZBots: 61, `T6` Browser/Web/Mod Ecosystem: 33, `T8` Docs/Portal/Packaging/Python Safety: 4) — **`291 VERIFIED`** implementations and **`13 INVALID-CONFIRMED`** audit claims independently proven against retail `mp.dll`, `swds.dll`, `hw.dll`, `client.dll`, `DemoPlayer.dll`, and `cstrike/delta.lst`.
  - Delivered retail Build 10210 server & client fidelity across server hitbox bone posing (`SV_StudioSetupBones`), `CVoiceGameMgr` team/dead/observer voice routing with pure-Rust `oxideav-speex` + `opus-pure` codecs, mid-game `HLDEMO` v5 recording & `DemoPlayer.dll` `dem_forcehltv` roaming spectator playback, persistent `custom.hpk` (`hpk_maxsize`, `hpklist`/`hpkextract`/`hpkremove`/`hpkval`), `r_shadows` pelvis-bone `shadow_circle.spr` + `r_traceglow` studio occlusion, `GL_EXP2` fog, `kRenderFxGlowShell` chrome orbit, bonemerged `p_*.mdl` body inheritance, retail `CleanUpMap` / voting / mover / ZBot parity, `svc_stufftext` filtering & `Cmd_ExecuteString` precedence, and exact `SV_Impact` velocity restoration.
- **Red-Team Binary Parity & Security Hardening (`RT1` + `RT2`):**
  - Resolved all 10 red-team binary disassembly discrepancies (`GAP-004`, `GAP-043`, `GAP-090`, `GAP-106`, `GAP-116`, `GAP-137`, `GAP-143`, `GAP-147`, `GAP-149`, `GAP-240`) with regression tests pinned to retail `swds.dll`/`mp.dll`/`hw.dll`/`client.dll` VAs.
  - **`SEC-01..19` Network, Auth, RCON, Relay & Master Server Hardening:**
    - Replaced deterministic RCON challenge generation with per-server OS-entropy keyed SipHash challenges, constant-time `rcon_password` comparison, single-use challenge invalidation on failed authentication, and active-ban-preserving failure-table eviction (`SEC-07`, `SEC-10`, `SEC-11`).
    - Added IPv4-mapped IPv6 (`::ffff:a.b.c.d`) normalization and IPv6/CIDR ban matching across `addip`/`SV_FilterPacket`/RCON auto-bans, plumbed remote client IPs from WebSocket & WebTransport transports (`PacketTransport::peer_ip` -> `Server::set_peer_ip`) with active-slot-protected LRU eviction (`MAX_PEER_IPS = 4096`) and disconnect cleanup, silenced banned non-OOB packet replies behind rate/budget guards, rejected negative/`NaN` ban durations, and keyed `OobLimiter`/`ChallengeIssuer` by normalized base IP (`SEC-01..06`, `SEC-09`).
    - Registered `sv_allow_legacy_queries` defaulting to `"0"` to block unchallenged legacy OOB query amplification (`SEC-08`).
    - Hardened `cs-relay` with bounded pre-upgrade worker permits (`WorkerPermit`), bounded `mpsc::sync_channel(64)` + `2 s` TCP write timeout + rate-limited WebSocket `Ping` frames, `allow_rcon` defaulting to `false` (explicit `--allow-rcon` / `--relay-allow-rcon` opt-in), strict `challenge rcon` gating, and exact `5|9`-byte A2S `U`/`V`/`W` validation (`SEC-12..15`).
    - Hardened `cs-master` with per-IP & global UDP `0x31` rate limits and a uniform unverified `12`-entry page cap regardless of cursor, a non-blocking off-loop bounded HTTP worker pool (`HttpBridge`: 16 workers, 64 queue) with a `250 ms` absolute connection deadline, per-IP caps on registered servers (`16`), challenges (`32`), and lobbies (`8`, IPv4-mapped normalized), configurable `--allow-origin` CORS (default strict same-origin), and mandatory 128-bit OS-entropy capability `signal_token` authorization synced into Web P2P invites (`#signal_token` / `X-Lobby-Token`) (`SEC-16..19`).
  - **Parser, Archive & Webhook Security (`BSP-1..5`, `MDL-1`, `ARCHIVE-1`, `MANIFEST-1..2`, `TRANSFER-1..3`):**
    - Eliminated slice-index, UTF-8 animated-texture, `i64` decal-grid wrap, multi-GiB aliased texture/submodel OOM (`4096`-texture / `32M`-pixel caps), and debug signed-overflow panics in `cs-assets/src/bsp.rs` (`BSP-1..5`), plus `Vec::with_capacity(present_events)` budget enforcement in `mdl.rs` (`MDL-1`).
    - Enforced `wasm32`-safe `checked_add` ZIP offsets (`ARCHIVE-1`), full TOML escaping & unclosed multiline array / port-`0` rejection (`MANIFEST-1..2`), duplicate `entry.id` approval guards, explicit `http_hosts` consent prior to mount/load, and immediate download buffer release (`TRANSFER-1..3`).
    - Wired pure-Rust `rustls` + `webpki-roots` HTTPS webhooks with post-DNS SSRF filtering (including IPv6 6to4 & SIIT ranges) and strict HTTP request-line validation (`GAP-207`).
- **Lane E Mod Ecosystem, AMXX & Browser VGUI2 Completion:**
  - **`GAP-203` AMXX Pawn 3.2 VM & Module Parity:** Complete `ham_const.inc` (`0..=481`) table with live synthetic weapon handles, canonical `EV_ENT_*` (`0..=5`), `cellarray`/`celltrie` container natives, live `register_event`/`register_message` wire interception & `set_msg_block(..., BLOCK_ONCE)`, disjoint `CMD_CID_BASE` command enumeration, `OP_FLOAT_ROUND` rounding modes, and leak-free `PawnVm` heap reclamation across repeating `set_task` & `ExecuteForward` calls.
  - **Polyglot Mod Host, Python 3 & C++20 SDK:** Added Python 3 `HookId` callbacks (`UpdateClientData`, `GetWeaponData`, `AddToFullPack`, event overrides), per-call SplitMix64 RNG seeds with deterministic `.py`/`.csmod` `FaultDump` replay, `NVaultStore`/`LeaderboardStore` RFC 8259 JSON persistence, live `EngineSnapshot` propagation (`public_cvars()` redacting `PROTECTED` secrets + live ping/loss), per-mod timer IDs, Python VM arithmetic-overflow/OOM/nesting-depth (`64`) guards (`GAP-303`/`GAP-304`), C++20 `CS16_EXPORT_PLUGIN()` covering all 11 ABI v2 exports, `#[cs_mod_cmd]` exact-verb matching, `ClientModHost` storage/exec propagation, and `ServerExec` quote-aware multi-line `.cfg`/`.rc` execution (`<= 256 KiB`), command dispatch, `banid`/`addip` connect enforcement, `csmod_plant_c4`, and `mod_unload` watcher cleanup.
  - **Showcase Mod Fixes:** Updated `retakes` (live armed ticking C4 plant), `multi_1v1.py` (trace-validated spawn clearance & disconnect cleanup), `zombie_plague` (stock retail models/sounds, tripwire `LaserMine`, `Frost Grenade`), `csdm` (identity-keyed preferences & weaponbox cleanup), `mapmanager` (UTC `thetime` & initial map cache), `admin` (flag/immunity/auth-ID hardened `banid`/`kick`), plus `gungame`, `statsx`, `semiclip`, `restmenu`, and community `.py` plugin fixes.
  - **Browser (`cs-web` + `web/`) VGUI2, Audio & VFS Completion:** Full DOM-to-`egui` VGUI2 dialogs & `ClientScheme`/`TrackerScheme` fonts, `spec_pip` 3D & overview inset, `m_filter`/`m_customaccel`/zoom mouse parity, `getUserMedia`/`AudioWorklet` mic capture + 29 deterministic `RoomDsp` IR presets + race-free audio mixer, `OPFS` + chunked IndexedDB + `.zip` VFS import, `svc_stufftext` shell parity, `Hor+`/`viewmodel_fov` projection, disconnect mod-asset unmounting on both desktop and browser, Web P2P `#signal_token`/`X-Lobby-Token` sync, and portal light/dark/print theming + single-pass syntax highlighter (`xtask`).
- **Track 7 Opt-In FSR 1.0 + Hybrid RTX, Stability & Verification:**
  - Added opt-in **FSR 1.0** (`r_fsr 0`) and **Hybrid RTX** (`r_rtx 0`) rendering pipelines with bit-identical vanilla restore verified on `de_dust2` and `de_aztec`.
  - Fixed Windows default 2 MiB test-thread stack overflow in `phase14_zbot_arena` via boxed per-phase helper (`cs-game` passes `825/825` without `RUST_MIN_STACK`), fixed `v1_true_1to1_release_gate` (`5/5` green under parallel execution with serialized headless GPU lock), fixed `ClientScheme.res` Windows GDI font-height scaling for retail buy-menu ammo captions, added the Xiph/Speex BSD-3-Clause notice to `THIRD-PARTY-NOTICES.md` and `docs/LICENSING.md`, refreshed all 8 showcase screenshots at `1920x1080` Full HD and the supersampled `1280x720` `30 FPS` `de_dust2` gameplay preview (`.github/assets/`), and completed full Wave 3 verification (**`3,315`** passing workspace tests across **`265`** targets under `CS16_REQUIRE_RETAIL=1`, `0` failed, `4` ignored).

---

## [0.4.0] - 2026-11-26

Major release delivering the **1-to-1 Steam Build 10210 Visual, Audio, UI & Bot Fidelity Overhaul** alongside the **Interactive Developer Portal (`/docs/`)**, **15-Plugin Hub (`/mods/`)**, **Live Browser Python Mod Playground (`/playground/`)**, and two new competitive gamemodes (**Retakes** in Rust WASM and **Multi-1v1 Arena Ladder** in Python 3).

### Added

- **1-to-1 Steam Build 10210 UI, HUD, Menus & Options Overhaul (Stage 1):**
  - **HiDPI Physical-Pixel Grid & Input Routing:** Locked VGUI2 and HUD rendering to exact 1:1 physical pixels (`pixels_per_point = 1.0`), authentic `CCSBuyMenu` (`BuyRifles_CT.res` `B-4-2` hotkey navigation with matching `.tga` weapon previews and `ItemInfo` prices/caliber/RPM stats), authentic `DrawWList` weapon-bucket switcher (removing the non-vanilla `[1..5]` bottom bar), dynamic CS 1.6 crosshair scaling, `sniper_scope.spr` scopes, `BarTime` defuse/plant bars, 80° GoldSrc DeathCam roll tilt, `New Game` Bots tab, and all 7 live Options tabs with zero dead controls.
  - **StudioModel Viewmodels, 3rd-Person Animation & Crimson Blood:** Exact GoldSrc backface culling, right-hand viewmodel mirror normal preservation, depth-range isolation, live BSP world lighting on first-person `v_*.mdl` hands/weapons, silencer visual persistence across reloads/holsters, 3rd-person player/bot gait & pitch/yaw aim blending, and vivid crimson blood sprites & wall decals.
  - **Authentic GoldSrc Audio & Footsteps:** Crisp dry `SND_Spatialize` default (removing fake occlusion muffling and pitch jitter), firing all `.mdl` `5004` weapon animation keyframe events, echo-free 300 ms predicted material footsteps, and exact `HUD_PRINTRADIO` wire formatting (`Player @ Location (RADIO): Message`).
  - **1-to-1 `CCSBot` AI & Server Gameplay Parity:** Continuous ZBot movement steering, freeze-time economy buying, knife rollout on round start, tick-0 buyzone `SIGNAL_BUY` & complete classic weapon aliases (`ak47`, `m4a1`, `awp`, `vesthelm`, etc.), weapon special states, C4/observer parity, and server-side footstep PAS filtering.
  - **Native + Browser HUD `TE_TEXTMESSAGE` & `DRC_CMD_MESSAGE` Glue:** Wired `RenderEffect::TextMessage` (`player.hud(...)`) through `ViewBuilder` and `SvcMessage::Director` `DRC_CMD_MESSAGE` (`player.dhud(...)`) through `HudState::handle` with channel replacement, 8-banner DHUD stacking, multi-line layout, and automatic expiration on both Native (`cs-client`) and Browser (`cs-web`) HUDs.
- **Competitive Gamemodes (15 Built-In Plugins Total):**
  - **`mods/gamemodes/retakes/` (Rust -> WASM, `#![forbid(unsafe_code)]`):** 3T vs 4CT Bombsite A/B retake scenarios with tuned spawn/site presets for `de_dust2`, `de_inferno`, `de_nuke`, `de_mirage`, `de_train` + custom map fallback, Pistol/Force-Buy/Full-Buy round cycle, CT defuser allocation, GoldSrc `/guns` preference menu + max-1-per-team AWP lottery, win-streak team rotation/scramble (`retakes_scramble_streak`), admin overrides, and bilingual EN/RU DHUD+HUD banners.
  - **`mods/gamemodes/multi_1v1.py` (Zero-Compile Python 3):** Competitive Arena `1..N` ladder (`Arena 1 [Server Champion]` .. `Arena N`) with winner-up/loser-down promotion, odd-player wait queue, spatial arena isolation + cross-arena damage guard, `/guns` Rifle/Pistol/AWP preference resolution, persistent Elo ratings + Arena-1 crown defenses, and bilingual EN/RU `/top1v1` & `!rank` commands.
- **Static Developer Portal (`/docs/`) & Plugin Hub (`/mods/`):**
  - Added `xtask/src/docs_gen.rs` and `xtask/src/mods_hub_gen.rs` (`cargo xtask docs-build` and integrated into `cargo xtask web-build --release` + GitHub Pages deployment).
  - `/docs/` generates 6 interactive Steam-2003 VGUI2 pages indexing all `52` `HookId` variants (with 5-language code tabs), `92` SDK API methods, `736` CVars & console commands, `138` AMXX natives + `25` stock plugin upgrades + live `.sma` converter, interactive GoldSrc Menu/HUD/VFX studio, and `Ctrl+K` instant search.
  - `/mods/` dynamically discovers all 15 built-in plugins across `mods/{std,community,gamemodes}` with searchable cards, source browser, 1-click `.py`/`.csmod` downloads, `plugins.json` contract, and *"Open in Playground"* handoff.
- **Live Browser Python Mod Playground (`/playground/`):**
  - Wired `ServerModHost` + pure-Rust `cs-mod-py` (`#![forbid(unsafe_code)]`, `wasm32`-clean) into `cs-local` and `cs-web` with JS-callable `reloadPythonPlugin` (`< 5 ms` hot-reload latency), `unloadPythonPlugin`, `modResmonJson`, `drainModLogsJson`, `execCommand`, and pre-session plugin queueing.
  - Shipped `web/playground/` split-pane VGUI2 code editor with synchronized line gutter & Python syntax highlight overlay, 4 starter templates (`vampire_shockwave.py`, `golden_ak_damager.py`, `moon_gravity_parachute.py`, `vip_menu.py`), live `< 5 ms` reload latency badge, ResMon fuel/calls panel, 1-click test actions, `?mod=<id>` import from `/mods/`, shared 5-link portal navbar across `/`, `/admin`, `/docs/`, `/playground/`, `/mods/`, and updated `web/sw.js` (`cs16-rs-shell-v5`).
- **Refreshed 1-to-1 Release Showcase Media:**
  - Re-captured all 8 `1280x720` screenshots (`.github/assets/shot-*.jpg`) and dual-format `800x450` animated `de_dust2` gameplay preview (`.github/assets/gameplay-preview.webp` + `.github/assets/gameplay-preview.gif` fallback) on the perfected 1-to-1 `--release` build.

---

## [0.3.0] - 2026-11-26

Milestone release reaching **`100.0%` Parity Ledger completion** (`1,783 / 1,783` tracked items across all 15 categories), introducing a **1-Click Clean-Room Instant Demo (`dm_rusthouse`)** playable in the browser or natively with zero external Valve files, zero-`unsafe` Rust guest mod export macros, animated gameplay showcase footage, and verified production **`--release` LTO** benchmarks head-to-head against retail Steam `hlds.exe` (Build 10210).

### Added

- **1-Click Browser & Native Instant Demo (`dm_rusthouse` Clean-Room Pack):**
  - Procedural 100% clean-room `cs_assets::demo_pack` builder (`0` Valve bytes, GPL-3.0-or-later) synthesizing a symmetric `BSP v30` arena (`maps/dm_rusthouse.bsp`) with baked GoldSrc RGB lightmaps, valid PVS, and exact Hull 0/1/2/3 clipnodes, prebaked ZBot `maps/dm_rusthouse.nav`, retro `WAD3` textures, articulated `MDL v10` player and weapon viewmodels, `SPR v2` HUD/muzzle/smoke sprites, and synthesized PCM `.wav` audio cues in memory in `< 150 ms`.
  - Wired into `cs-web` + `web/index.html` / `web/app.js` (**`▶ Play Instant Demo (No Steam Files Needed — 5v5 Bots on dm_rusthouse)`**) and native `cs-client --demo` / `cs-server --demo`. Mounts strictly as a lowest-priority VFS fallback layer only when explicitly launched so retail Steam files are never shadowed.
- **100.0% Parity Ledger Completion — Server-Side HTTP/3 `WebTransport` Datagrams (`web_transport_webtransport_datagrams`):**
  - Pure-Rust, `#![forbid(unsafe_code)]` native HTTP/3 WebTransport datagram endpoint (`crates/cs-transport/src/wt_native.rs`) powered by `wtransport` / `quinn` + `rustls` (`ring` crypto provider, zero `aws-lc-rs` native build dependencies), keeping `wasm32-unknown-unknown` zero-bloat.
  - Supports automatic ephemeral ECDSA P-256 self-signed certificates advertised via `GET /api/server-info` (`cert_sha256_base64` / `cert_sha256_hex`) for browser `serverCertificateHashes`, plus optional `--wt-cert` / `--wt-key` production PEM TLS and `--webtransport-port <port>`.
  - Updated `web/transport.js` (`WebGameTransport`) to negotiate WebTransport datagrams automatically with seamless WebSocket fallback, closing `docs/parity/web.toml` to **`100.0%` implemented** (`96.6%` automated test coverage).
- **Zero-`unsafe` Rust Guest Mod Export Macros & Repo Hygiene:**
  - Added `cs16_wasm_host_bridge!` and `cs16_wasm_exports!` macros in `cs-mod-sdk` and migrated all shipped Rust showcase mods (`std_admin`, `std_statsx`, `csdm`, `gungame`, `zombie_plague`) plus `README.md` / `docs/MODDING.md` snippets and compile-tested them under `#![forbid(unsafe_code)]`.
  - Pruned stale worktrees and removed 29 merged leftover `worktree-agent-*` local branches.
- **Headless Gameplay Recording & Showcase Upgrade:**
  - Added `--record-dir <dir> --record-frames <N> --record-fps <fps>` deterministic fixed-step headless capture to `cs-client`, recorded the animated `de_dust2` gameplay preview (`.github/assets/gameplay-preview.webp`, `800x450` @ `22 FPS`, `3.37 MiB`) and clean-room `dm_rusthouse` Instant Demo showcase (`.github/assets/shot-instant-demo.jpg`), and upgraded `xtask visual-diff` to automatically target `target/release/` when compiled in release mode.

### Benchmarks (`--release` LTO vs `dev` vs Retail Steam `hlds.exe` Build 10210)

- **Server Cold Startup (`32p de_dust2` -> first `A2S_INFO`):** `152.41 ms` (`cs-server --release`, 0 bots) / `156.92 ms` (31 ZBots) / `192.84 ms` (31 ZBots + 9 polyglot mods) vs `324.28 ms` retail `hlds.exe` (**2.13x** faster vanilla, **1.68x** faster loaded).
- **Server Memory Footprint (`32p de_dust2`):** `77.34 MiB` WS idle / `77.52 MiB` WS with 31 active ZBots (`97.20 MiB` WS with 32p + 9 mods) vs `89.93 MiB` idle / `110.44 MiB` with 1 player on retail `hlds.exe` (**-29.8%** / **-12.0%** WS).
- **32p + 31 ZBots Tick Performance (`--release` LTO):** `0.3991 ms` avg (`2,506 Hz` theoretical ceiling — **3.88x** uncapped 0-bot idle `hlds.exe` at `646.12 Hz`), `0.7627 ms` p99, `62.81 ms` in-process boot (**2.96x** faster tick vs `dev`).
- **Protocol 48 Delta Codec (`--release` LTO):** `770.99 ns/op` (`155.07 ns` decode), **`1,297,035 entities/sec`** (**4.79x** vs `dev`, **20.2x** vs pre-Phase 16, `0 B` wire diff).
- **Client CPU & Vulkan GPU (`--release` LTO, RTX 5070 Laptop GPU):** `36.78 us` client CPU avg (`27,189 FPS` ceiling, **11.12x** vs `dev`); `0.4098 ms` GPU frame avg (**`2,440.2 FPS`**, **5.41x** vs `dev`, `(-0.4, -0.8, +0.0)` RGB visual parity).
- **Production Footprints:** `cs-server.exe` `15.87 MiB` single binary (`-46.8%` vs `29.83 MiB` across 12 retail HLDS/Steam runtime DLLs), `cs-client.exe` `26.61 MiB`, `cs_web_bg.wasm` `14.64 MiB` raw / **`4.67 MiB`** (`4,785.6 KiB`) `gzip -9`.

---

## [0.2.0] - 2026-11-26

First flagship release delivering 1:1 Steam Build 10210 feel (`99.7%` parity across 15 ledgers), a 5-language sandboxed modding platform, Phase 16 performance optimizations, official branding, live GitHub Pages Web PWA, and multi-OS release automation — all under `#![forbid(unsafe_code)]` and `GPL-3.0-or-later`.

### Added

- **Phase 14 — Classic CS 1.6 Feel & Opt-In "Beyond 1.6":**
  - **100% Vanilla Console & CVar Parity (`735/735`):** Frame-deferred `wait` scripting, `bindtoggle`, `incrementvar`, `multvar`, `condump`, `cfg_diff`, live `FCVAR_USERINFO` `setinfo` sync, `mouse1..5`, `mwheelup`/`mwheeldown` scroll-bhop/duck with GoldSrc `kbutton_t` impulse latching.
  - **Visual & Gameplay Authenticity:** Authentic `sprites/sniper_scope.spr` quadrant arcs, eye-to-origin `RenderMode::Glow` wall occlusion traces, `cl_shadows 1` octagonal ground shadows, `cl_minmodels 1`, brush-entity local decals (`func_door`/`func_breakable`), classic 32-bit smoke clouds, `PM_TraceTexture` predicted material footsteps, GoldSrc `net_graph 1/2/3`, `cl_showpos`, `r_speeds`, `100 Hz` high-refresh command grid (`cl_cmd_100hz 1`), `visents` boost/runboost prediction, AWP quick-switch polish, live `sv_*rate`/`sv_*updaterate` pacing, `IN_SCORE`-gated `svc_pings`, and classic `s_occfactor 0` + `s_lerping`/`hisound` resampling.
  - **3-Way Steam Voice Bridge:** CRC32-signed SteamPipe `OPUS_PLC <-> CSVO ADPCM` transcoding (`sv_voice_transcode 1`) bridging retail `hl.exe`, native `cs-client`, and browser `cs-web`.
  - **1-Click Browser WebRTC P2P Rooms:** `MultiPeerChannel` listen-server hosting inside `wasm32` + public CORS `/lobbies` signaling and `?p2p=<room>&signal=<origin>` shareable invite links.
  - **Opt-In "Beyond 1.6" Suite (all default `0`):** Wallbang & Nade Lab (`sv_showimpacts`, `sv_grenade_trajectory`, `rethrow`, `sv_showhitboxes`, `mp_buy_anywhere`, `mp_warmup_mode`), Scrim commands (`lo3`, `mp_knife_round`, `sv_damage_print`), built-in KZ/Bhop checkpoints & `+32 u` LongJump stats (`sv_kz_mode`, `cl_ljstats`, `cl_showspeed`, `cl_showkeys`), and spectator/demo `spec_xray` + `spec_hud_bars` (`HealthInfo`/`Account`).
  - **Web Admin 2D Round Replay Player:** 10 Hz `Round2dTimeline` capture alongside `.dem` replays, `/api/map-overview/<map>.png` chromakey exporter, and interactive `<canvas>` HLTV-style replay modal in `/admin`.

- **Phase 15 — Polyglot Modding Platform & AMXX+ Ecosystem:**
  - **ABI v2 & Unified AMXX Coexistence:** ReAPI `Pre`/`Post` hook chains, CS/fun/engine/cstrike natives, declarative `CustomWeaponSpec`, 12 Protocol 48 `vfx_*` primitives, paginated `MenuManager`, simultaneous `en`/`ru` `LangCatalog` (`/lang`), `admins.toml` + `users.ini` RBAC, `nvault` + $O(\log N)$ leaderboards, synchronous polyglot `RpcBus`, minimal safe `wasi_snapshot_preview1` shims, and allowlisted non-blocking webhooks.
  - **Zero-Compile Python 3 Runtime (`cs-mod-py`):** Pure-Rust, `wasm32`-clean, fuel-metered Python 3 interpreter with `sv_mod_autoreload` live hot-reload and IDE stubs (`sdk/python/cs16.pyi`).
  - **Polyglot SDKs & CLI:** Rust (`cs-mod-sdk`, `cs-mod-macros`), C++20 (`sdk/cpp/cs16_mod.hpp`), Go/WASI (`sdk/go/cs16mod`), and `cargo xtask mod {new,build,replay}`.
  - **13-Plugin Localized Showcase Suite (`0` `.wat` files):** `std_admin`, `std_mapmanager` (Go), `std_statsx`, `std_restmenu` (C++20); Python community plugins (`resetscore.py`, `vip_system.py`, `afk_control.py`, `damager_and_parachute.py`, `antiflood_admanager.py`); overhaul gamemodes (`csdm`, `gungame`, `zombie_plague`, `semiclip`).
  - **Operations & DevEx:** 5-second legacy AMXX server migrator (`--import-amxx` / `cargo xtask import-amxx`), `ModFaultDump` black-box crash recorder & `< 10 ms` offline replay (`cargo xtask mod replay`), live `mod_stats` ResMon profiler, and `/admin` **Mods & ResMon Studio** with `< 5 ms` browser hot-reload editor.

- **Phase 16 — Blazing Performance, Zero-Alloc Hot Paths & Sub-ms Latency:**
  - Precompiled zero-alloc Protocol 48 `CompiledPlan` delta codec (**4.56x** faster, `292,197 ent/s` in `dev`, **0 B** wire drift).
  - GPU `.mdl` bone skinning (`<= 6 KiB` UBO, WebGPU + WebGL2) + cached `GammaTables` + 1-draw-call smoke/sprite batching (`45 -> 1` draw calls, **-95.9%** upload traffic, **7.35x** faster headless GPU frames on `de_dust2`, `(-0.4, -0.8, +0.0)` RGB visual parity).
  - Bit-packed `u64` PVS/PAS, persistent 32-entry `StudioCache`, $O(1)$-reset ZBot `PathScratch`, deterministic multi-core snapshot compression (`std::thread::scope`), lock-free audio callback thread + signon WAV warmup, `gl_vsync 0` / `gl_lowlatency 1` swapchain controls, and zero-alloc `ViewBuilder` (**1.36x** faster client CPU).
  - Tuned `[profile.release]` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`), `[profile.bench]`, and 4-pillar `cargo xtask bench --suite all --gpu`.

- **Release Polish, Branding, Web PWA & CI/CD:**
  - Official `cs16-rs` logo, OpenGraph social preview, multi-res desktop window/taskbar icon (`icon-64.png` / `icon.ico`), installable PWA icons (`192x192`, `512x512`, `apple-touch-icon`, `favicon.ico`), and `--embed-web` binary serving with exact MIME types.
  - Authentic Counter-Strike 1.6 VGUI2 (`TrackerScheme.res`) & HUD (`ClientScheme.res`) styling audit: enforced `0px` crisp corners, 1px bevels/borders, and authentic palette across `cl_showspeed`, `cl_showkeys`, `cl_ljstats`, `spec_hud_bars`, `draw_voice_speakers`, `mod_hud`, mod approval dialog, and pre-VFS folder setup screen.
  - Dual-mode Web Launcher (`web/index.html`, `web/app.js`) auto-detecting GitHub Pages static HTTPS (with 3-step onboarding card + Mixed Content `ws://` guidance) vs self-hosted `cs-server --web-port`.
  - Automated GitHub Actions workflows: multi-OS CI (`windows-latest` + `ubuntu-latest`), GitHub Pages deployment (`.github/workflows/pages.yml`), cross-platform tagged releases (`windows-x86_64`, `linux-x86_64`, `macos-arm64`, `web-pwa`, `SHA256SUMS.txt`), and GHCR Docker publishing.
  - Flagship `README.md`, `docs/REWRITE_ADVANTAGES.md`, and `.github/repo-meta.yml`.

---

## [0.1.0] - 2026-11-25

Initial foundation through Phases 0–13:

- Core GoldSrc VFS, BSP/WAD/MDL/SPR asset loaders, Protocol 48 wire engine (`cs-proto48`, `cs-engine`, `cs-clientcore`), shared `pm_shared` movement (`cs-pm`), all 28 weapons + Tactical Shield + `160/160` entities (`cs-game`), `de_*`/`cs_*`/`as_*`/`es_*` modes, `wgpu` renderer + VGUI2 `.res` UI (`cs-client`), `wasm32` browser client (`cs-web`), ZBot `.nav` AI (`cs-bot`), HLTV (`cs-hltv`), Master Server (`cs-master`), Pawn 3.2 `.amxx` VM (`cs-amxx`), Web Admin (`/admin`), and single-binary / Docker deployment.
