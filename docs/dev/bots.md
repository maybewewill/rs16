# Bots

Two brains play the bots. `bot_brain 0` is the classic one, after the bots of Condition Zero. `bot_brain 1`, the default, thinks with its team: it plans the round, learns during the match where the enemies come from, throws grenades with a purpose, shares money and weapons, brings hostages home and answers the radio. Each team can have its own: `bot_brain_t` and `bot_brain_ct` (-1 = like `bot_brain`). All settings work at once, for bots that already play as well, and belong to the settings of the server.

## Settings of the second brain

| Setting | Values | Meaning |
| --- | --- | --- |
| `bot_difficulty` | 0 to 4 | easy, normal, hard, expert, elite (the classic brain plays 4 like 3) |
| `bot_difficulty_t`, `bot_difficulty_ct` | -1 to 4 | for one team, -1 = `bot_difficulty` |
| `bot_skill_aim` | -1 to 100 | how steady and how exact they aim |
| `bot_skill_reaction` | -1 to 100 | how soon they notice somebody and shoot, never below 0.15 s |
| `bot_skill_senses` | -1 to 100 | how soon they see somebody at the edge of the screen or far away, and how much of what a person hears they hear |
| `bot_skill_teamwork` | -1 to 100 | how soon they tell each other what they saw, and how few play alone |
| `bot_skill_grenades` | -1 to 100 | how often and how well they throw |
| `bot_skill_tactics` | -1 to 100 | how well they plan |
| `bot_aggression` | 0 to 100 | 0 = careful, 100 = always forward |

-1 takes the value from the difficulty. Every skill has one for each team, with `_t` or `_ct` at the end.

Two more settings are about people. With `bot_defer_to_human 1` bots leave the bomb and the hostages to the people of their team, and only cover them, as long as one of these people can still make it in time; after that they do it themselves. With `bot_allow_rogues 1` one to three bots in ten, others in each round and more of them on the lower levels, do not listen to the radio and say so. Orders from plugins reach these as well.

On easy, normal and hard the hands of both brains are about equally good, and what makes the second one win more rounds is how it plays; expert and elite also shoot better. Also the easiest bots find their way, plant, defuse and lead hostages. From the moment somebody who strafes can be seen until they are dead takes one bot with a rifle this long (150, 400 and 800 units away, the average of the three; for each the middle of 27 to 45 deaths, so a tenth of a second or two means nothing):

| | easy | normal | hard | expert | elite |
| --- | --- | --- | --- | --- | --- |
| second brain | 1.2 s | 0.9 s | 1.0 s | 0.7 s | 0.7 s |
| classic brain | 1.2 s | 0.9 s | 0.8 s | 0.8 s | 0.8 s |

The levels differ in the head as well: with the second brain on both sides, normal won 78 % of 400 rounds against easy, and hard 61 % against normal.

The brain gets only what a player could perceive: enemies in sight that are not behind smoke, sounds within hearing, the radio and the display. A test (`crates/cs-game/tests/bot_brain/fair.rs`) plays the same game twice with a hidden enemy in another place and compares every command.

Bots of both brains hear a sound at most as far as a player's client plays it, which is 1000 units divided by its attenuation: a silenced USP 500, a silenced M4A1 714, a pistol 1250, an M4A1 1923, an AK-47 2500, an AWP 3571, the bomb 667 at first and 5000 at the end, a reload 512. The second brain hears between 55 % (easy) and all (elite) of that. Steps that make no sound for players, with `mp_footsteps 0` or because a plugin says so, make none for bots.

The classic brain is like the original, also where that knows a little more than a player:

- It goes on aiming at the real place of an enemy until its next look, up to 0.1 s after the enemy went behind a wall. The original does the same: `CCSBot::Upkeep` (mp.dll `0x1002bb10`) aims with every command at where the enemy is, and whether the enemy is in sight is found out ten times a second.
- CTs know where their VIP is, as everybody on their radar does. Terrorists do not: like in the original (`IdleState::OnUpdate`, mp.dll `0x10015d90`) they go to one of the ways out, not all to the same one.
- The original never picks up weapons from the floor. Ours does, on maps without a shop: those that belong to the map are known to everybody, one that somebody dropped has to be in sight first.

## Any map

A bot knows a map from its floor: the server makes a navigation mesh in the background when a map has none, and keeps it in `nav_cache` in the data folder of the program (on Windows below `%LOCALAPPDATA%`, else below `$XDG_DATA_HOME` or `~/.local/share`). With `bot_nav_autogen 0` it makes none; then the bots stand on a map without a mesh, and the log says why. From the mesh the brain makes its own picture: places, what one sees from each, ways and good posts at the goals of the map, and where the teams meet when there is no goal. On a map without a way to walk (`surf_`, some `kz_`) the bots stand, look around and fight whom they see, and the log of the server says so once.

Doors that only a button opens count as walls until they are open. When there is no other way a bot goes and presses the button.

A way costs what one really walks: it is measured from where a bot enters each piece of floor, not from middle to middle. Whoever leads hostages takes a way without jumps, falls, ladders and low places, because hostages cannot follow there. When one does not get on, the others are brought home first and somebody comes back for it.

Glass and other things that break are hit when they are in the way. What is still there after a few seconds, and a door that does not open, closes that piece of the way for a while, and the bot looks for another one. In a vent only one body wide one of two who meet goes back, and pushes back those behind. Whoever still gets nowhere for eight seconds or more goes back the way they came for a while. In a fight, whoever has a mate in the line of fire steps to the side, and whoever keeps mates from passing for three seconds goes on.

When the time that is left is hardly enough to walk to the goal and do the work there, the side that would lose by time goes in, all together and by the shortest way.

A group that waits at a corner before it goes in sends a flash around it first, if there is a throw that no mate would look into, and starts to run so that the flash goes off just before anybody of them can be seen.

Bots pick up a better weapon that lies in their sight and that `bot_allow_*` lets them have, and who has money for two rifles throws one to a mate without any, bot or person.

## Where things are

- `crates/cs-bot/src/smart/`: the brain, without anything of the server. `map.rs` the picture of the map, `team.rs` the plan and who does what, `board.rs` what the team knows, `mind.rs` and `mind/` one player, `legs.rs` walking, `hand.rs` the hand on the mouse, `throw.rs` how grenades fly, `money.rs` buying.
- `crates/cs-game/src/bots/smart.rs`: what a player perceives on the server, and the commands back.
- `crates/cs-bot/src/nav_gen.rs`: the mesh, for both brains; `nav_gen/narrow.rs` adds the ways that are only one body wide, such as vents and steep stairs. Whoever changes it raises `NAV_MAKER_VERSION` in `crates/cs-platform/src/xdg.rs`, or the servers go on with the old files.

## Tests

- `cargo test -p cs-bot --test smart`: the brain on a small made-up map.
- `cargo test -p cs-game --test bot_brain`: orders, rewinding, settings and fairness on the server. With `--release -- --ignored --nocapture --test-threads 1` and the maps in `BOT_MAPS`: `frames_with_31_bots` (time of the frames), `ways_over_ladders_and_far` (whether bots get everywhere), `hostages_get_home_everywhere` (`BOT_LUCK=3` for three rounds of each map, `BOT_TRACE=2` prints every two seconds what each CT does), `foreign_maps_are_played_with_sense` (maps nobody made for these bots).
- `how_dangerous_each_level_is` in the same place measures the table of the levels above.
- [The arena](bot-arena.md): one brain or level against another, over many rounds.
