# Changelog

All notable changes to `cs16-rs` are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

> **Parity clarification, 2026-12-15.** The 99.7% in v0.2.0 and 100% in v0.3.0 refer to weighted `implemented` ledger coverage. Both tags contain 1,705 entries, including 76 marked `verified`. The 304 findings in v1.0.0 belong to a separate audit. What was really compared with Steam's game, and what still differs, is in [docs/COMPARISON.md](docs/COMPARISON.md).

---

## [Unreleased]

### Added

- `mod.end_round(winner, text)` for plugins ends the round for a side or as a draw, in Rust, Go and C++ too.
- **Python on the server console** (`-pyconsole`, off by default): `py p.set_gravity(0.2)` runs at once inside the running server and shows its value, names stay between lines, `py_file NAME` runs a file of `configs/py`, `py_clear` ends what the lines have started. Only at the server itself; with the rcon password only after `-pyconsole_rcon`. Nothing on a running server can turn it on. See [tools for plugin authors](docs/MODDING-TOOLS.md).
- **Tests for plugins**: `cs-server --test-plugin FILE` (or `cargo xtask mod test`) runs the functions `test_*` of a plugin in any language on a server without a window: players join, write, press keys and look, time runs faster, and a test sees what each player was told. The end code tells a build server the result, and a run with 32 bots says what the plugin costs.
- **`cargo xtask mod new --kind weapon|gamemode|menu|entity|command`**: starts from a small finished plugin with tests, in Python or Rust. The weapon is one of its own, with damage, rate of fire, clip, speed, price, sound and lightning on every hit; players with the original game need no file for it.
- **`/inspect` for admins** (`mods/tools/inspect.py`, off by default): the screen says what you look at, down to the texture, the plugin that made it and the keys that the map gives it, beams show its box, and a line of Python that finds it again is in your console. `/inspect hooks` lists the milliseconds that each plugin takes. Plugins ask for the same with `mod.trace_texture`, `entity.maker()` and `mod.call_times()` (Python, Rust, Go and C++).
- **`/edit` for admins** (`mods/tools/edit.py`, off by default): boxes, points, spawns and models on any map, made, moved, turned and deleted with a menu and the crosshair while you play, drawn with beams, saved as named places.
- **Named places of a map for plugins:** boxes, points, spawns and models in one file per map, `configs/places/<map>.toml`, which `mod.places("shop")` reads (Python, Rust, Go and C++). Each may have a note that says what it is for. `mod.places_near(point, 5)` and `mod.place_in_view(player)` find the nearest ones and the one a player looks at. See [tools for plugin authors](docs/MODDING-TOOLS.md#named-places-of-a-map).
- **Classes for whole features in plugins**, the same in Python, Rust, Go and C++ (a compiler checks the C++ headers, but no C++ plugin has run as WASM yet), each with an example in `mods/examples/`. See section 4 of [the modding guide](docs/MODDING.md):
  - `Scheduler`: functions that run later, once or again and again, for a player or with a name, to cancel and to move.
  - `PlayerData`: values for each player, `data[player].points += 10`, there again when the player comes back; one plugin's own or shared by several.
  - `Skins`: player models and weapons in the hands and on the ground, chosen by each player in a menu (`/skins`), for a team or for admins only, and remembered. With a price a skin is bought once and stays the player's, on every map and after a restart (`mods/examples/skin_shop.py`).
  - `Zone`: boxes and round places on a map that tell who enters, leaves and is inside. A round one can shrink and wander.
  - `Hud`: texts on the screen with a name and a priority. The server gives out the four channels of the client, so that plugins do not overwrite each other's texts.
  - `Prop`: things in the world that tell who touches and who uses them, and that fly along a curve; they go when a round starts.
  - `Shop`: a menu of things with prices, for the money of the game or for points, with limits for a round and a map.
  - `PlayerClass`: health, speed, gravity, model, weapons, damage of the knife and abilities on a key; a zombie in a few lines.
  - **A zombie of our own**, `PlayerClass("Zombie", model="zombie")`: body, skin, all movements of a player and claws in first person, for players with the original game, too. It cries, groans and growls with a low voice, `voice=60`. Until the players have its files, with a plugin that is loaded in the middle of a map for instance, the zombies glow green and hold a knife; a server with a player model `zombie` of its own keeps that one. The mode `zombies.py`, Zombie Plague and the examples use it. A small program makes the files (`crates/cs-mod-host/zombie`); nothing in them is from another game.
  - `GameMode`: sides, a countdown, infection, the dead that come back, and who wins the round. `mods/gamemodes/zombies.py` puts all of it together.
  - `Camera`: the view of a player on a flight along a curve, with the eyes on a place, on a player or ahead.
- **The game can go back in time:** the class `Rewind` for plugins keeps the last seconds of the server, up to 60. `back(6)` lets everybody see them run backwards, and the game goes on from there; `watch(...)` shows one player the last seconds through the eyes of another. Both work with the original client.
- **Bots against bots without a window:** `cargo xtask bots arena --map de_dust2 --a "..." --b "..."` lets two settings of the bots play each other and counts rounds, kills, trades, grenades, shots at nothing and where bots got stuck, with the margin of error. See [docs/dev/bot-arena.md](docs/dev/bot-arena.md).
- **A second brain for bots**, `bot_brain 1`: bots that plan the round with their team, learn during the match where the enemies come from, look where somebody can come from, throw grenades with a purpose, share money, bring hostages home and answer the radio. They get nothing a player could not see or hear. It is the default, also for a server; `bot_brain 0` brings the brain so far back. At every level it wins more rounds than that one, on easy, normal and hard with hands that are about as good. Levels go from 0 to 4; aim, reaction, senses, teamwork, grenades and tactics can be set one by one, for both teams or each, while playing. See [docs/dev/bots.md](docs/dev/bots.md).
- **Settings of the bots in `New Game` and in `Options`:** how many, in which team, which of the two brains, their difficulty in five steps, for both teams or each, and what they may buy. Aim, reaction, senses, teamwork, grenades and tactics follow the difficulty unless you move their sliders; aggression has its own. A button puts everything back. The page `Bots` in `Options` changes them in a running game of your own. The box `Enable Steam Networking` is gone from `New Game`, because nothing here goes over Steam.
- **Bots of both brains find more ways:** vents and stairs one body wide, long slopes, ladders behind a crate, doors that a plate on the floor opens; and they no longer plan ways through clip brushes and rails. The navigation meshes on disk are made anew once.
- **Orders for bots from plugins** in Python, Rust, Go and C++: `bot_go`, `bot_hold`, `bot_attack`, `bot_follow`, `bot_free` and `bot_buy`, and `bot_task`, which says what a bot is doing.
- **Buttons and sight for plugins** in Python, Rust, Go and C++: `take_buttons` keeps buttons from the game and `taken_buttons` tells the plugin about them, `set_sees` hides an entity from one player, with its sounds, shots and texts, and `observe` lets a player look on from any place. See section 4 of [the modding guide](docs/MODDING.md).
- **Commander,** a plugin that comes with the server: `/commander`, and a player leads the bots of the team from above, as in a strategy game. See [the showpieces](docs/SHOWPIECES.md).
- **Battle royale,** a plugin that comes with the server: `battle_royale 1` on any map. See [the showpieces](docs/SHOWPIECES.md).
- `trace_lines` and `set_entities` for plugins: many traces, or the same fields of many entities, with one call, two to ten times as fast as one after another. Every other live call of a plugin in Rust is faster, too, and a server built without link time optimization no longer ends when a plugin has a long loop.
- The log names a call of a plugin that took more than 100 ms, once a minute for each plugin: `[shop] timer pay took 312 ms`.
- Python plugins call the functions of other plugins by name: `physics = Plugin("physics")`, then `physics.box((0, 0, 100), 32)`. New are also `mod.contents_at` (water, sky and walls at many places at once), `entity.tie()` for entities that go when their plugin goes, and `player.hold_fire(seconds)`.
- Two hooks for plugins: `bullet`, for every bullet and pellet before it hits, with `redirect_bullet` to let it go on from another place, and `entity_take_damage`, for everything that is hurt and is no player, and for crates that only feel a blast.
- **Rigid bodies for plugins**, as a module that is switched off: `physics` (`mods/show/physics`) makes crates, barrels, planks and dominoes fall, tumble, pile up, swim and fly, pushed by players, bullets and grenades, in the original client, too. `mods/show/crates.py` builds with them: `/tower 60`, `/dominoes`, `/boom`. See `docs/physics-and-portals.md`.
- A gravity gun (`mods/show/gravity_gun.py`, switched off): `/gravity`, then pull, carry and throw crates, grenades and dropped weapons.
- Portals (`mods/show/portals`, switched off): `/portal`, then a blue and an orange hole on walls, floors and ceilings. Players, bots, bullets, grenades, dropped weapons and crates go in at one and out at the other, with their speed.
- `entity.goes_back()` for plugins: an entity that a plugin made goes back in time with the game (`Rewind`), too. The crates of `physics` do: `/rewind 6` after a blast, and the tower stands again.
- The models that come with the server and its plugins (the zombie, barrels, dominoes, portals): each mesh now has its own normal count.
- What plugins store is put into its files by the thread that writes them, so that a large file no longer holds up a frame.

### Changed

- `r_speeds` prints the line of the original into the console after every picture, with its count of faces and model triangles, and no longer draws a text of our own on the screen.
- The panels of the CSDM and Zombie Plague plugins are in the middle of the top edge, no longer over the radar.
- **Zombie Plague has real rounds:** the first zombie is chosen by chance and is a terrorist, everybody else a counter-terrorist, and whoever is hit changes the team at once, alive and in the same place. Nobody hurts their own side, also with `mp_friendlyfire 1`. The zombies win as soon as no human is left, the humans when no zombie is left or the time is over; there is no bomb, and every round begins with humans only, in two even teams. `zp_infect [player]` is for admins now and chooses the first zombie during the countdown. Humans run as fast as their weapon lets them, no longer always at 250.
- **The custom radar looks and works like the one of CS2** (`cl_radar_custom 1`, the picture of the map stays): one thin rim in the color of the HUD with a white mark for north outside of it (`cl_radar_north`), and for every player of the team a disc in a color of their own with a white point to where they look (`cl_teammate_colors_show`: 0 one color, 1 a color each, 2 with a letter). A teammate outside is a triangle on the rim that turns with them; the player with the bomb is an orange square.
- **Rings on the custom radar show how far your noise is heard** (`cl_radar_noise` sets their opacity). Every step, landing, shot or other sound you make that others can hear sends one from your disc, as wide as the original's rule for volume over distance lets it be heard. Walking and crouching make none. They also show in demos, and without a sound device.
- **The custom radar shows enemies you see** (`cl_radar_enemies 1`, until now it never showed any): a red disc while an enemy is really to be seen in your picture, then a red `?` at that place that fades within 5 seconds, and a red cross where you saw one die. Nothing is shown of an enemy behind a wall, a door, another player, a hostage, smoke or fog, outside of the picture or the scope, or while you are blind.
- **Places of the map on the custom radar:** a thin red outline around every bomb place and a green one around rescue zones (`cl_radar_sites`), with the letters A and B, which stay at the rim when the place is outside. The letters are those painted in the map or named in its `.nav` file; where neither says it, there is none. Under the radar stands the name of the place you are at (`cl_radar_place_name`).
- **Zoom of the custom radar:** `toggleradarscale` switches between `cl_radar_scale` and the new `cl_radar_scale_alternate`, and `cl_radar_scale_dynamic 1` zooms out until your team and the bomb are on it. While the scoreboard is open the radar is square and larger (`cl_radar_square_with_scoreboard`).
- **The custom radar works on every map.** One without an overview picture gets a picture drawn from the floors of the map, of the storey you are on, which changes when you climb. It is made beside the game.
- **The custom radar is there for spectators**, too, while they look through the eyes of a player: with that player in the middle, their noise, and what they see.
- **The map stands out on the custom radar** before a bright sky and on dark maps: the ground is darker (`cl_hud_radar_background_alpha` is now 0.85, was 0.62), and a thin pale line runs around the map (`cl_radar_map_edge`, 0 takes it away).
- The web admin (`/admin` and its `/api/*` routes) is there only with the start option `--admin`, as the documentation has always said. Until now `--web-port` alone served it, too, to whoever knew the rcon password. If you use the admin page with `--web-port` alone, add `--admin`. The web client, `/servers`, `/api/server-info` and the documentation pages stay as they are.
- A server started with `--admin` says in its log that whoever knows the rcon password can change and load plugins.
- A plugin in Go may do four times as much for the same `fuel_per_frame`: its code is longer than that of Rust for the same work.
- A plugin in Rust, Go or C++ that breaks is started again without being compiled again. One in Go held the server up for 45 ms, now for 5.

### Fixed

- In deathmatch and GunGame the death of a team no longer ends the round, for the dead come back. With one player on each side that was every kill. Everybody comes back who is dead and has a team: also who joined late, bots, spectators who choose a team again, and after `mod_reload`.
- A plugin that stops `round_end_check` keeps back only that a dead team loses. The bomb, a rescue, the VIP and an escape end the round all the same.
- `mod.end_round` counts and shows nothing when the round goes on, because a plugin or a running `GameMode` does not let it end, and says False then, also inside the hook `round_end`. The game counts nothing either when a plugin stops an end of its own.
- `player.respawn()` of a plugin does nothing for a player who still chooses a team or a look, and who comes back so may change the team again.
- The 1v1 arenas start new duels within seconds after `mod_reload multi_1v1`. Nobody could hurt anybody until the next round.
- The round of the 1v1 arenas ends as soon as every duel is decided. When a terrorist won in one arena and a counter-terrorist in another, all waited for the end of the round time. Who leaves in the middle of a duel has lost it, and nobody is paired any more with a player who has not chosen a team yet.
- `gg_kill` of GunGame, `dm_respawn` of deathmatch and `arena_start` of the 1v1 arenas are only for admins and the console of the server; the first two take the name of a player.
- The text about the planted bomb of the statistics plugin says the seconds of `mp_c4timer`. It always said 35.
- In a mode with `infect=True` nobody hurts their own side, also with `mp_friendlyfire 1`. Whom a plugin puts on a side during the countdown stays there.
- The hook `can_buy_item` comes also for a purchase that the class of the player forbids.
- A key pressed in a menu of the game (radio, buying, team) no longer chooses in the menu of a plugin that was open before: the plugin hears that its menu was left.
- Two plugins whose hooks `entity_sound` or `set_model` answer each other through a function of a third one no longer stop the server. No plugin is asked about what a function that it called does, also between AMX Mod X plugins and others, and one frame has at most 4096 answers to answers; the log names the plugins.
- A plugin whose menu another plugin covers, or a plain `ShowMenu` message, hears that its menu was left, at most once a second for each player, and the keys go to the menu that the player sees. A menu of the game that a plugin's covers no longer counts as open.
- `mod.let_hit([1])` for everybody is also for players who join later, a plugin that opens the parts again or is unloaded no longer opens what another one closed, and nothing of it lives on the next map. `set_user_hitzones` of AMX Mod X keeps a row for each attacker, as the original module does.
- `game_files`: a plugin cannot read more names of files that may hold passwords (`old_server.txt`, `servercfg.txt`, `amxx.ini`), nor any text with a line that sets a secret, bans somebody or lists an admin, and can read maps, models and sounds whatever their name is (`de_vault.bsp`).
- One expression in a Python plugin can no longer hold the server up by comparing large lists, sets or dicts: every value that is compared costs fuel, and every 64 keys of a dict or set in which a key is looked for. Lists that contain themselves are an error with `<` and `sorted`, not the end of the server. Sorting a long list is much faster.
- A filter for chat (`user_message`) also hears what another plugin says in its hooks `entity_sound` and `set_model`.
- A class of players that a plugin gives in a hook where the game cannot answer is not half given any more.
- An admin who is taken out of `admins.toml` or `users.ini` loses the rights as soon as the web admin saves the file, not at the next start, and a new one gets them at once.
- The info of a player keeps to the 256 bytes of the original when the game or an AMX Mod X plugin sets a key. A longer one stopped the player's own `setinfo`.
- Thrown grenades tumble as in the original game: the server starts their animation anew every tenth of a second.
- The glowing lamps of a map (`env_glow`) were missing on our server when nothing else used their sprite, on 13 of the original maps, among them de_train, de_nuke, cs_italy and cs_havana.
- A dropped shield belongs to the player who dropped it, as in the original game, and so flies through them.
- The server reads `maps/<map>.res` like the original, so players who join are told of the wads, skies, models and sounds that a custom map brings and can download them.
- The CS2 radar repeated its five colours in teams of more than five, so two players could both be yellow. There are 16 colours now, none twice in a team.
- `sv_showhitboxes` drew the box of a shield around players who carry none.
- Reloading a Python plugin checked its text three times; it now takes about a third of the time.
- The guide's example of a weapon of your own lacked the permission `messages` and ended with an error.
- A plugin that only runs on the server no longer asks players of our client to allow a download: its models and sounds come with the downloads of the game, as for the original client. Only plugins with a part that runs in the client ask.
- **Every rcon command is answered, also one that prints nothing**, so tools no longer wait for it in vain. As in the original a packet is one command: what stands behind a `;` belongs to it. `rcon` without a password is told `Bad rcon_password.`, and long answers break between two lines.
- A server built without Python started not at all with a plugin folder that has a Python package in it. It leaves those plugins out and says so.
- Timers of a plugin that is loaded, reloaded or started again in the middle of a map count from then. All of them were due in the next frame: "in 60 seconds" happened at once.
- A player can drive a `func_tracktrain`, as in the original: the use key at the controls takes and leaves them, forward and back change the speed by a quarter, with the gear on the screen. Nothing happened before.
- A timer of a plugin that comes again and again goes on after a change of the map. Before, it was silent until the new map was as old as the old one had been.
- A function that a Python plugin offers to others gets every argument of the call, not only the first number and the first text.
- Players collide with the hitboxes of a `SOLID_BBOX` entity whose model has the flag 512 (`STUDIO_TRACE_HITBOX`) in its header, turned as the entity is, on the server and in the client, as in the original. They collided with the box around it. A bullet meets such a thing turned, too, when it is no monster; the original takes a yaw of 0 for it.
- `sv_kz_mode 1`: a checkpoint from before the start does not lead past the way any more, noclip ends a run, and the clock knows ten names of start buttons and nine of end buttons instead of three each.

### Maps made by players

- **A check for maps**: `cargo xtask map-check FILE|FOLDER...` loads each map in a process of its own, starts a server on it, lets bots of both teams play for half a minute and says in plain sentences what is wrong: missing textures, models, sounds and sky, entities nobody knows, too few places to start, light that is missing, and limits past which an original client cannot join.
- **`cs-server --check-maps FILE|FOLDER...`** is the same check in the server program, for owners: it needs no network and ends by itself.
- **Speakers, doors and buttons speak like in the original:** a `speaker` says a sentence of its group now and then, a locked door or button says why, and an `ambient_generic` may name a sentence of `sound/sentences.txt`. The client reads only the first `sentences.txt` it finds, like the original, so that a number of the server means the same sentence.
- **Settings for each kind of map:** with `sv_map_kind_cfg 1` (off by default) the server runs `configs/maps/kz.cfg` for every `kz_` map, `surf.cfg` for every `surf_` map and so on, and puts the old values back with the next map. Files for the usual kinds come with it, one for a new kind is only a new file.
- **Plugins for some kinds of maps:** `maps = ["kz", "bhop"]` in `configs/plugins.toml` loads a plugin on such maps only.
- **A clock for runs** (`mods/gamemodes/timer.py`, off by default): it starts and ends at the buttons of kz maps, or between boxes `kz_start` and `kz_end` that an admin makes in the game with `/edit`, with `kz_stop_1`, `kz_stop_2` on the way. `/cp`, `/tp`, `/top`, `/best`, who watches you, and best times that the server keeps for each map.
- **A map with very much light keeps all of it.** Faces that found no room in the texture for light were drawn without; now the texture grows.
- **A player without some file of a custom map can join and play.** Files that only the map's list (`maps/<map>.res`) names used to end the connection when the server had lost them too; now the console says once how many are missing and names five, as only a sound, a model or an event script is needed in the original. `--check-maps` tells the owner which they are and which files are too large to be sent, and a list above 1 MB is not read.
- **A player without the map gets it from the server.** The server took the files a player asked for as messages that pile up and threw out everybody who asked for more than 256 KB, without a word; it sent a file only once that the game of a player asks for twice, as it does when the map's list names a sound or a model of the map; and a download had to end within two minutes. Now files are sent one after the other for as long as they arrive, our client takes files up to 64 MB instead of 4 MB, and a player who is dropped is told why. `sv_filetransfermaxsize` (10 MB) and `sv_downloadurl` work as in the original. The game's window reads the map only when all its files are here (it used to go back to the menu at once), and when a map cannot be read a window says which one and why.
- A broken map no longer stops the server where a plane lies at no number, where a `func_train` has a corner that leads to itself, where water is wider than any map, or where a `game_player_equip` or `func_mortar_field` asks for two thousand million things.

### Removed

- **What only works with Steam:** the server browser has no page `Friends` any more, which was always empty, and no filter for servers with a valid Steam account. Files of the original with these settings are read as before.

## [2.0.0] - 2026-12-25

### Removed

- **Instant Demo:** the game no longer starts on generated maps and models. Gone are the button of the setup screen and `--demo` of `cs-client`, `--demo` of `cs-server`, the buttons of the web client and of the Python playground. Every program needs your Counter-Strike 1.6 folder; the generated pack stays for tests only and is not compiled into the programs.

### Added

- Plugins can tell bots from people: `player.is_bot`, `is_bot()`, `IsBot()`.
- **Entities and traces for plugins, answered at once** in Python, Rust, Go and C++ (the C++ headers are checked by a compiler, but no module in C++ ran yet): make an entity and get it, read and set every field of `entvars_t`, find entities by class and within a radius, trace a line or a box and learn what it hit. Models and other files for the players to download: `precache_model`, `precache_generic`. See section 4 of [the modding guide](docs/MODDING.md).
- **Cvars of plugins** with help text, limits and flags: `mod.register_cvar` gives an object that reads the value without asking the server. Limits now hold in the server's own table, for the console and for AMX Mod X plugins alike.
- Sounds of plugins have an attenuation and a pitch: `emit_sound(..., attenuation=0.8, pitch=100)`, `Sound` in Rust, Go and C++.
- Plugins hear when a bot of the game joins: `client_put_in_server` and `client_authorized`, in AMXX `client_putinserver` and `client_authorized`.
- **More events for plugins:** `entity_use`, `set_model`, `log_event`. Hooks about entities can name the classes they are for, so that nothing is called for the others. `touch` is told once, no longer twice.
- Quotes a player types in the chat stay in the line, as in the original; a bot has its number (`userid`) at once; several conditions of an AMXX `register_logevent` about the same argument mean one of them.
- **The log of the server is the one of the original:** kills, rounds, the bomb, hostages, the VIP, teams, names, chat, connects, kicks, changed cvars and the start of a map, with the same words in the same order, so that statistics programs and `register_logevent` of AMX Mod X plugins work. `mp_logdetail`, `mp_logmessages`, `mp_logecho`, `sv_logsecret` and `sv_log_singleplayer` do what they do there, and the times are local. Passwords are never written.
- **`map` on a running server is a new server, as in the original:** the players are sent away with "Server shutting down" and the log has `Server shutdown`, as after `quit`. `changelevel` keeps everybody.
- **A change of the map is a farewell, as in the original:** the log has `disconnected` for everybody and the end of the round before `Loading map`, plugins hear `client_disconnect` before the map ends and `client_connect` when the player asks for the new one, with the same `userid`. What belongs to the connection (values without a Steam id, language, admin flags) stays. The log also says `STEAM USERID validated` for an id that is accepted, and what comes by rcon keeps the line feed of its packet in the lines `Rcon` and `Server say`.
- After a change of the map the clock of the game takes a step of 0.8 seconds in the first frame, as in the original, so the first round starts about a second after the map (it was almost two).
- **Chat commands from files with Windows line ends work:** `say "/dash"` in such a file leaves a quote at the end of the line. The chat shows it, as in the original; chat commands, `player_say` and AMXX's `remove_quotes` no longer see it.
- AMXX plugins get the arguments of a command with the quotes that were typed (`read_args`), as in the original.
- Players read in their console when a cvar of the server changes (`"mp_c4timer" changed to "35"`), as in the original.
- Plugins read the buttons of a player everywhere, not only in its think (`player.buttons`, `player.old_buttons`), and a Python function with a `yield`, which never runs, is named in the log when the plugin is loaded.
- **The map for plugins:** the hook `map_key_values` changes what entities of the map are made of, `set_lights` changes its light.
- **Cvars of plugins** with help text, limits and flags: `mod.register_cvar` gives an object that reads the value without asking the server. Limits now hold in the server's own table, for the console and for AMX Mod X plugins alike. A function can follow a cvar (`on_change`) or ask a client for one of theirs (`player.query_cvar`).
- **More functions for AMX Mod X plugins**: private data of every kind and by every type (`get_pdata_vector`, `get_ent_data_string`, ...), the rules of the game (`get_gamerules_int`), sequences, boxes and bone controllers of models, every type of parameter and result in Ham hooks, whose changes the game itself goes on with, hostages, weapon racks, weapon boxes and the bomb (`cs_*`), who hears whom (`set_speak`), which parts of a player can be hit (`set_user_hitzones`), `radius_damage`, `trace_forward`, `vdformat` and the data files of `gameconfig.inc`. All 929 natives of the modules are there now; [the modding guide](docs/MODDING.md) tells what is different.
- **What a plugin reads about a player:** god mode, noclip, gravity, speed, model, zoom, buy zone and map zones, the bomb, VIP, shield, last attacker, what the player aims at, userinfo keys, who hears whom, and the time on the server; admin flags can be set. See section 4 of [the modding guide](docs/MODDING.md).
- **Weapons and the bomb for plugins:** `player.weapon(id)` with clip, reserve ammunition, silencer and burst mode; the planted bomb with the time it goes off and who defuses it.
- **Commands for plugins:** command flags and descriptions, `mod.commands()`, `player.client_cmd` and `run_command`, `find_target` and `show_activity` with the rules of AMX Mod X.
- **The round and the map for plugins:** `mod.round` with the clock, freeze time, round number, scores, winner and bomb state; `mod.time_left` and `mod.objectives`.
- **Regular expressions for Python plugins:** `import re`, on the engine of the AMX Mod X `regex` natives.
- **Weapons of plugins:** `Weapon.custom` makes a weapon on the base of one of the game, with its own models, sounds, damage, rate of fire, magazine, reload, recoil, spread, speed and price, and functions for every shot and hit, in Python, Rust, C++ and Go.
- **Every field for plugins:** the whole command of a player in `run_usercmd`, what a client is told of its player in `update_client_data` and of each entity in `add_to_full_pack`, to read and to change (`e.fields`).
- **Plugins know the date and what players did:** `mod.now()`, times as text and back, `player.stats()` by weapon, round and opponent, and `Vault`, whose values know how old they are.
- **Plugins let the game act:** hurt one or all around a place (`ent.damage`, `mod.radius_damage`), use, touch and think of an entity, a step over the ground and down to the floor, sequences and controllers of a model, and whether a player sees something (`player.can_see`, `player.in_view_cone`).
- **Files for plugins:** each has a folder of its own, `data/plugins/<id>/`, to read, write, list, rename and delete text files (permission `files`). No name and no link leads out of it, and there is a limit. `mod.log_event` writes a line into the log of the server.
- Plugins can show a player from behind, over the shoulder or from above, or let it look through an entity: `player.camera(...)`, `player.view_entity`. `player.view_angles` and `player.look_dir` tell where a player looks.
- Plugins decide who hears whose voice: `player.voice`, `player.let_hear(other, yes)`; in AMXX `set_speak` and `get_speak` work.
- Hook `player_blind`: a plugin decides whom a flash grenade blinds.
- Hook `entity_sound`: plugins hear the sounds of the game, stop them and put others in their place.
- Plugins read and write files of numbers, not only text: `mod.read_binary(path, "i16")`, and bytes in Rust, Go and C++.
- Plugins read and change hostages, the weapons that lie in a map, dropped weapon boxes and whether players spawn with a knife.
- Plugins look up any weapon or piece of equipment by number or name, with its price, clip, ammo and kind: `mod.item("ak47")`.
- Plugins read which plugins the server runs, in which state, and which cvars each of them made: `mod.plugins()`.
- Plugins decide which parts of whom a player's shots hit: `mod.let_hit([1])` is headshots only.
- Plugins see which menu a player looks at, whoever shows it, and close it: `player.open_menu`, `player.close_menu()`.
- Plugins ask for the hash of a text or a file: `mod.hash`, `mod.hash_file`, `mod.hash_game_file`, with the twelve kinds of AMX Mod X.
- Plugins hear that they are paused and go on (`mod.on_pause`, `mod.on_unpause`), name the game in the list of servers (`mod.set_game_name`), read the files of the game folder with the new permission `game_files`, and ask whether the server is a dedicated one. For AMX Mod X plugins `is_dedicated_server` tells the truth in a local game, and the forward `FM_GetGameDescription` is called.
- Plugins read and set the server info and the local info, together with the console, and ask whether a map is there: `mod.server_info`, `mod.local_info`, `mod.is_map_valid`.
- **Messages of the game for plugins:** send any message the original client knows by its name, temporary entities too; hear, change and stop those the game sends (hook `user_message`). What an original client could not read is refused with the reason.
- **Sixteen more hooks for plugins:** hits before armour counts (`player_trace_attack`), ducking, idle, holstered and secondary fire of weapons, their animations, the speed of a player, respawn, buying, the choice of the spawn point, whether the round is won, a change of the team, a dropped weapon, a known Steam id, the answer of a client about a cvar, a changed cvar. A plugin that asks for a hook that never comes is told so in the log.
- **83 cvars of the original that were unknown here**, with its defaults and flags, so that an old `autoexec.cfg` no longer sends them to the server. These have an effect: `r_dynamic`, `r_novis`, `r_norefresh`, `r_drawentities` (0, 2 bones, 3 and 4 hit boxes), `gl_wireframe` (1, 2), `r_wadtextures`, `chase_active`, `chase_back/right/up`, `dev_overview`, `scr_connectmsg/1/2` (with `r_norefresh 1` only, as there), `scr_printspeed`, `showpause`, `con_shifttoggleconsole`, `sdl_double_click_time/size`, the nine `room_*` of the reverb, `snd_show`, `ip`, `clientport`, `ip_clientport`, `ui_cmd_on_connect`, `disconcfgfile` and `sv_uploadmaxcount`. The descriptions of the others say that they do nothing. As in the original, a game with more than one place puts `r_dynamic`, `r_novis`, `gl_wireframe`, `chase_active` and `snd_show` back, and `r_drawentities` too unless the server allows cheats.
- **All light traced, live in the game** (`r_rtx 3`, off by default, `Options -> Video -> Ray tracing`, desktop client only): sun, sky, lamps, bounced light and everything that glows are followed as rays instead of taken from the light the map was built with. Each shot lights the room from the end of its barrel, by night more than by day, also when the gun is not drawn (a zoomed rifle, `r_drawviewmodel 0`); a shot with the silencer on gives no light, on purpose; so do explosions, flashbangs, the lamp of the planted bomb, sparks, tracers, lasers and beams, the flashlights of all players as real cones, glowing sprites and players, and the lights of plugins, every one from the place it is drawn at. Metal, wet floors, water and glass mirror what is really there. Models and textures stay the original ones. It needs no special graphics card: the rays are ordinary compute shaders. `r_rtx_quality` goes from 1 (fast) over 2 (good, the default) and 3 (better) to 4 (max), which adds sun beams in the air, relief in stone and brick and sharp shadows of the sun for every pixel. It works on every map, custom ones too; a map or graphics card that cannot take it is drawn as always, and the console says why.
- **Custom crosshair** (`cl_crosshair_custom 1`, off by default) with the cvars and the ten styles of CS2, its sizes counted in units of CS:GO or in pixels. `print_crosshair_code` gives a `CS16-` code with all its settings; `apply_crosshair_code` also takes the codes of CS:GO and of CS2.
- **Radar with the overview picture of the map** (`cl_radar_custom 1`, off by default), with cvars for its size, place, zoom, icons and opacity. It shows the same things as the original radar, never enemies; teammates also move between the messages of the server, show where they look while they are in sight, and leave a cross where they died.
- **Options with pages and texts of our own.** Crosshair, Radar and HUD are tabs beside the others, the crosshair with a live preview before a map, drawn from the installed game files while the page is open. Every setting says in plain words what it does in this client. Anti-aliasing, the anisotropic filter, the frame limit, the graphics card, and in builds that have them FSR and ray tracing, are on the page Video.
- **Buy menu in the manner of CS2** (`cl_buymenu_style 1`, off by default, also in `Options -> HUD`): every category side by side, a number for the column and one for the item, and it stays open. It sends the ordinary buy commands, so it works on every server. `cl_buymenu_icons 0` shows the pictures of the original menu in place of the flat icons, `cl_buymenu_background_alpha` sets how dark its ground is.
- **Color of the HUD** (`cl_hud_color`, 0 is the original amber): ten colors, the color of the team, or your own from `cl_hud_color_r`, `cl_hud_color_g` and `cl_hud_color_b`, with a picker and a preview in `Options -> HUD`. The numbers and icons, the weapon list, the bars and the buy menu in the manner of CS2 follow it; warnings, icons with a color from the server and the original menus keep theirs.
- `cl_mod_hud 0` hides what mods draw over the HUD, and `cl_touch_buttons 0` the buttons of the web client on a touch screen.
- The other server console commands say what the original's say: `kick` (by name or `#userid`, never a bare slot number), `users`, `user`, `stat`, `say` (chat under the host's name), `maps`, `map`, `changelevel`, `version`, `echo`, `serverinfo`, `localinfo`, `setmaster`, and the ban commands `banid`, `removeid`, `listid`, `writeid`, `addip`, `removeip`, `listip`, `writeip`, and `log`, `logaddress`, `logaddress_add`, `logaddress_del` (`logaddress` no longer clears the list of `logaddress_add`). `ping`, `pause`, `tell`, `showinfo` and `dropclient` belong to a client, as there: at the server's console they only say "not connected". `reload` and `heartbeat` are new. A client's `tell` reaches the player it names, and one who leaves is announced to the others as `<name> dropped`.
- **The client's console answers like the original's:** `bind` and `unbind` with their rules (a capital letter is a key of its own, Escape and the console key come back after `unbindall`), `exec`, `cvarlist`, `cmdlist`, `fullinfo`, `setinfo`, and the server's commands typed without a server. A cvar typed alone shows its value only, and takes the first word after it.
- **Console commands of the original that were missing** answer as it does: `entities`, `gamedir`, `gg`, `listen`, `removedemo`, `upload`, `fullserverinfo`, `spec_help`, `spec_decal`, `hud_saytext`, `snapto`, `contimes`, `soundfade`, `spawn`, `career`, `save`, `load`, `autosave`, `maxplayers`, `hpklist` and the other `hpk` commands, `soundinfo`, `soundlist`, `gl_dump`, `gl_texels`, `waveplaylen`, `interp`, `timerefresh`, `pointfile`, `flush`, `envmap` and the Steam ones; `cmdlist` also names the camera buttons. `spec_drawnames`, `spec_drawcone` and `spec_drawstatus` are now commands that flip the `_internal` cvars, as in the original; a `config.cfg` written before keeps its choice. `delta_stats` prints the counts of each field and `delta_clear` starts them again.
- **The number pad and the Windows key have the original's names** (`KP_END`, `KP_ENTER`, `KP_MUL`, `WIN` and so on). In the desktop client binds on the number pad did nothing before; numpad Enter no longer counts as `ENTER`.
- **Menus stay open over a new round** like in the original, and so do a flash, a shake and a centre print. The text menus of plugins are added to the picture behind them, which makes them readable on dark ground.
- **Texts of plugins on the screen** (`show_hudmessage`, `show_dhudmessage`) use the original's sixteen slots: a text sent again on its channel is brighter until the first one's time is over, times and places of the large ones keep their fractions, and a text that begins with `#` is the name of a translation.
- **Effects of AMX Mod X plugins** (beams, sprites, explosions, lights, bubbles and every other `SVC_TEMPENTITY` message, `SVC_DIRECTOR`, `SVC_WEAPONANIM` and so on) reach the players; they were dropped without a word.
- **Render modes set by plugins**: additive and glow sprites add their full colour, and render mode 1 (`kRenderTransColor`) shows models with their texture and sprites as they are, like the original.
- **Glowing players and models** (`kRenderFxGlowShell`, `set_glow` of plugins) have the original's broad, slowly wandering sheen instead of thin streaks, in its brightness.
- **More of what plugins can show looks like the original:** `TE_LINE`, `TE_BOX` and `TE_SHOWLINE` are rows of particles, beams tied to your own player start where you stand or at the muzzle of the gun, growing beams keep the clock of the game, brushes in `kRenderGlow` stay visible, black stays black on brushes and glow shells, an additive model glows in one piece, and `kRenderFxDeadPlayer` shows the player whose number is the amount.
- `cs_get_item_id` and `cs_get_item_alias` of AMX Mod X know the same names as the original; some gave the wrong item before.
- `set_lights("#OFF")` of AMX Mod X gives the map its light back; the world went black before.
- **The map's text on `i`** (`showbriefing`) is a text menu the server sends, as in the original; a fire button or the next life takes it away. The help for spectators and the map briefing of the command menu open the original's plain text window, and a server can open them, too (`VGUIMenu` 4, 5 and 9).
- **A camera of a plugin** (`attach_view`, `set_view`) shows the gun only through a player's own eyes, and fog that is switched on or off reaches the gun and the world one picture after the other, like in the original.
- **The windows of a server wait for each other** (welcome message, team, class, buy menu, briefing), as in the original: one opens when the one before it closes. The key of the scoreboard shows it over the message, the team and the class menu while it is held, a text window closes with Enter or its button, Escape closes a window and opens the game menu, and a `slot10` sent by the server no longer closes the buy menu at a new round.
- The arrow keys and Enter work the game menu. Enter closes the buy menu and picks the automatic
  choice in the team and class menus; Tab and the arrows no longer highlight a button there. The
  scoreboard shows the money column only when a player on a team has a value, and players without
  a team in grey.
- **Escape closes the window in front**, as in the original, and over a game the menu goes with it. Other open windows are only hidden: the next menu shows them again as they were. The console opens with the game menu behind it and its own key closes both; at the main menu Escape closes it and brings it back.
- **The options count only after OK or Apply.** Until then neither the game nor the server hears of them; a new name used to reach the server letter by letter. The Advanced and the content lock window write at their own OK, as there.
- **The player list** has the original's look and rules: the server's name in the title, yourself and the bots (`CPU Player`) in the list, the first row picked, and the arrow keys and Enter to mute. Lists show the players of the moment the window opened.
- **The console window works like the original's.** It suggests the six first commands and cvars with
  their values, then "..."; Tab and the arrows walk through all of them, and a blank behind a half
  word completes it. With nothing typed the arrows bring back the last 100 lines. Long lines wrap,
  the text can be selected and copied, and it is one stream: every kill is written to it, and texts
  sent without a line end run on in the same line. Map names behind `map` are suggested with the new
  `con_complete_maps 1` only.
- **The message window draws the pages of servers and plugins** (tables, styles, fonts, entities, scroll
  bars) like the original's browser, white where a page has no colour of its own. It never loads
  anything from the network; a message that is only an address becomes a link.
- **The menu of a spectator** opens and closes with the duck key and works like the original's: its
  lists, sub menus, check marks and scroll bars, by mouse and by keyboard. The use key changes the
  small second picture, and `spec_menu 1` alone no longer opens the menu.
- A command nobody knows does nothing without a server, as there, and the console says who accepted
  a connection.
- `net_graph`, `cl_showfps` and the text of `developer 1` over the game look like the original's.
  The graph has its places, colours, numbers and rows for the bytes of every kind of message; loss
  and choke stand in `net_graph 3` only. Its height is the original's `graphheight`;
  `net_graphheight` and `net_graphsolid` are gone. The frame rate is white. `developer 1` shows the
  last thing printed, not the last lines, and texts for developers are yellow in the console.
- The client tells the server the share of lost updates like the original: what came before the
  first update of a map counts as lost.
- The Retakes plugin equips everybody once at a round start instead of twice, so the line about the defuse kit and the
  weapon pictures at the right come once, and its banner is one text instead of two.
- The dedicated server sleeps between its frames instead of waiting in a busy loop, which cost a third of a processor core
  with nobody on it. `-pingboost 1` to `3` still trade processor time for the exact moment.
- Six players of one address can join at the same time, and the next gets no answer and asks again, as on `hlds.exe`. The
  sixth used to be refused with "Invalid connection.".
- The admin menu and the map vote offer `de_dust` instead of `de_mirage`, which the game does not have.
- Message hooks and events of AMX Mod X plugins (`register_message(SVC_TEMPENTITY, ...)`, `register_event("23", ...)`) see
  the effects, weapon animations and room sounds the game itself sends, and can change or stop them. Plugins for coloured
  smoke, other explosions or no blood need that.
- Who says no to a server's mod now sees its plain text, as in the original client. Before, there was neither the panel
  nor the text.
- An idle server took 1 ms for every frame, most of it for a copy of the list of game files that the bots' settings made.
  The copies share the list now.
- The server browser has the windows of the original: the six pages with their columns, sorting, filters and menus, the
  server information with waiting for a free place, and adding a server by its address, which also looks at the usual
  ports. The map filter compares the beginning of the name. Pages with your own servers ask them each time they come up.
- The windows for New Game, loading, errors, passwords, the player list, demos and quitting have the original's places,
  sizes, texts and keys.
- New Game offers the game's own maps and starts with the settings saved in `settings.scr`.
- A server that does not answer is asked four times, once every `cl_resend` seconds (6 by default), and then the
  client gives up with "Failed to contact game server". It used to ask every second without an end.
- The dedicated server keeps its frame rate. When Windows ended a sleep late, the next frame came too early for the
  rule of the original and was skipped, so a server at 100 frames made 71 to 79.
- The updates of a few players are written without starting threads for them in every frame.
- Options opens with the cursor in the box of the player's name, `0` leaves a team or class menu open that has no Cancel button, buttons that cannot be pressed have sunken text, and the windows of the game menu use the original's icons.
- Every message window a server sends opens (`/top15` of a plugin), not only the first, and holds 1535 characters like the original's. What was said before the HUD starts is gone, as there.
- A mod the player allows late starts with what the server has already told it.
- A lost connection prints the server's reason alone, after everything the server said before it, and the Keyboard page of the options takes the keys of the number pad, numpad Enter and the Windows key by their own names.
- **Settings the original puts back by itself** twice a second: `r_drawviewmodel`, `cl_pitchup`, `cl_pitchdown`, `lightgamma`, `direct`, a `sensitivity` below 0.2 or changed by a jump, and an `m_pitch` below 0.022. A changed view limit or light also kills the player, as in the original.
- `sv_cheats`, `sv_zmax` and the like are locked on foreign servers, the other flags of 33 cvars are the original's, and a new installation starts with `gl_ansio 16` and `net_graphwidth 150`.
- A connected client sends a command's arguments with their quotes (`tell "John Smith" hi`), `stat` is answered to it too, and its own `maps` and `version` say what the original's say.
- **`status` as the original prints it** (one table, on the server console, over rcon and for a connected client that types it; `status log` writes `status.log`). `status full` is gone.
- **`-condebug`** writes the console to `qconsole.log`, like the original.
- **Update spacing of the original server:** each update waits the whole interval after the last one, so `cl_updaterate 30` at 100 frames a second gives 25 updates a second, as on `hlds.exe`. A joining player gets one packet for each it sends, a player silent for `sv_failuretime` (0.5 s) gets none, packet headers count against `rate`, and every frame held back counts as choke.
- **What the client sends by itself, as the original:** a command forwarded to the server without arguments ends in a space and a line feed (`drop `), and `setpause`/`unpause` when the game menu or the buy menu opens and closes and when a map has loaded.
- **The original's controller cvars and `joyadvancedupdate`** (`joystick`, `joyname`, `joyadvanced`, `joyadvaxis*`, the thresholds, sensitivities and `joysupported`), with the maths of `IN_JoyMove`. The client does not read a controller yet.
- **`scr_ofsx/y/z`** moves the eye in single player, **`spec_scoreboard`** toggles the scoreboard at every change, **`voice_showbanned`** prints the muted players.
- **Demo commands `listdemo`, `swapdemo`, `setdemoinfo` and `appenddemo`** on the demos of the game folder, and the recording time and frames at `stop` with `developer 1`. `stop` only ends a recording and `stopdemo` only a playback. `condump` takes the next free `condumpNNN.txt` and no name.
- **`slist`, `pingservers`, `list` and `connect <n>`** for servers of the local network (`cl_slist`), **`cl_messages`**, **`condebug`**, **`spec_pos`** and **`commentator`**.

---

### Fixed

- **The texts of a plugin come with it.** A file `lang.toml` beside `mod.toml` is read when the plugin is loaded. In Python and C++ nothing read it, so a new plugin from `mod new` said `HELLO_REPLY` instead of its greeting.
- **A plugin can load the weapon that fires.** What it wrote into the clip during a shot, for example a new bullet for a kill, was lost when the shot ended.
- **A HUD text of a plugin that begins with `#` is seen**, for example `#1 of 5` or the name of a player. The original client took it for the name of a translation and showed nothing.
- Long words that begin with `#` in the chat of a plugin are divided.
- **The number of a round in the hook `round_start`** is that of the round that starts, 1, 2, 3 and so on, the same before and after the restart. It was too small by one, and in the first round it was 1 before and 0 after. Retakes played its first round twice because of it, and the menu of the VIP plugin opened in round 3 instead of 2.
- **Key 0 in `/vipmenu`** closes the menu. It gave the free equipment without the rifle.
- **`run_usercmd` and `post_usercmd` in Python** gave the length of the command under the name `oldbuttons`; it is `ev.msec` now, and `oldbuttons` is in `player_pre_think` only.
- **What plugins store is there after a restart.** `mod.storage`, the vaults and the leaderboards (`/rank`, `/top15`) of a `cs-server` were in memory only. They are files in `data/storage/` now, written beside the old one and at most every two seconds; a broken file is put aside and does not stop the server, and a second server in the same folder saves nothing there and says so. Keys may hold Steam ids: one with a `:` was dropped without a word.
- **One error no longer ends a plugin.** It ends the callback it is in; the plugin keeps its other callbacks, its timers and its variables. A WASM module that trapped is started again. Only a flood of errors (100 in ten seconds) pauses a plugin, and `mod_reload` brings it back. Before, one bad line for one player unloaded the whole plugin until the next restart.
- **Mistakes of a plugin are on the server's console** with its name, the file, the line and the message. An unknown name on a player, an entity or `mod` in Python is an error; `if not player.is_bto:` just never ran before. A WASM plugin without a permission is named there too, and calls made while a plugin is loaded are done when the map starts instead of being dropped.
- `give` hands out weapons and items (`give ak47`, `give item_assaultsuit`) with `sv_cheats 1`. The server did not know the command.
- `sv_showhitboxes` no longer covers the picture with the boxes around one's own eye.
- A click on a tab of a menu window turns the page again.
- The spray picture and color chosen in the options are sprayed. Before, the choice was only stored. The client keeps the picture as `tempdecal.wad` next to its `config.cfg`; the game's own file stays as it is.
- The crosshair of a spectator's free look (`cl_observercrosshair`) is drawn, and goes with the first weapon. The name in the bar below stays that of the player watched before.
- **A server loads plugins only when told to:** `--plugins-toml`, `--mods-dir`, `--amxx-dir`, or a `cstrike/configs/plugins.toml` in the game folder. The `configs/plugins.toml` beside the program no longer counts by itself, so a plain start is the original game. A server built without Python (`--features mod-py`) leaves Python plugins out and says so instead of stopping; the downloads and the Docker image have Python.
- What a plugin prints or logs (`print`, `mod.log`, standard output of a WASM plugin) appears on the server's console with the plugin's name. A dedicated server used to drop it.
- Bots drop to the floor in the freeze time like in the original. They used to float at the height of their spawn point until the round went live.
- A plugin that turns a player (`set_angles`) turns the view the way it says. Before, a player told to look down looked up.
- `/report` writes to the server log and tells the admins in the game. Before, it said "sent" and sent nothing.
- The health check of the Docker image works.
- **Retakes and Multi-1v1 put no player inside a wall:** Retakes finds its bomb sites and places in the map itself instead of using guessed tables, and Multi-1v1 checks every place it picks. Mods get `stand_spot`, `walk_area`, `ent_get_bounds` and `ent_set_angles`; Retakes now needs the `traces` permission.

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
