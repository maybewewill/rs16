# Bots against bots

`cargo xtask bots arena` lets the bots of two settings, A and B, play each other on a server without a window or a port, as fast as the computer allows, and says who is better and how sure that is.

```
cargo xtask bots arena --map de_dust2 --rounds 60 --a "bot_brain=0,bot_difficulty=3" --b "bot_brain=1,bot_difficulty=3" --seed 1
cargo xtask bots arena --maps all --jobs 8
```

It needs the maps and models of the game: `--gamedir`, `CS16_GAMEDIR`, or an installed one. Without them it says so and ends with 0. `--help` lists all options.

## How it plays

- 5 against 5 (`--players`). A match has two halves of 15 rounds (`--half`); A begins as terrorists. Halves are played beside each other, and each is a server of its own: nothing a bot learned and no money goes over the change of sides.
- A cvar that both sides give the same value is set for everybody. One that differs goes through the cvars `NAME_t` and `NAME_ct`, so it needs those two; without them the arena refuses to play instead of giving both teams the same.
- `--set` is for the server, for example `--set mp_roundtime=2`. Everything else has its default; `server.cfg` is not read.
- The navigation meshes are made anew for every run and kept in memory. The cache of the player is neither read nor written.
- The same seed gives the same games, whatever the number of jobs.

## What the table says

| Column | Meaning |
| --- | --- |
| `won`, `as T`, `as CT` | Rounds won, and by side |
| `goal`, `dead`, `time` | Rounds won by the goal of the map (bomb, defusal, hostages, VIP), by killing the other team, and by time |
| `accid` | Deaths without an enemy's hand: falls, water, the own grenade, the bomb |
| `head` | Share of the kills that were head shots |
| `plant`, `defus`, `explo`, `hosta`, `VIP` | Bombs planted, defused and exploded, hostages rescued, times the VIP got away |
| `trades` | Kills of somebody who had killed a teammate in the last 5 seconds |
| `HE dmg` | Health that explosions took from enemies |
| `stuck` | Share of the time alive in which a bot walked but stayed within 16 units for a second, or within 48 units for 10 seconds, without shooting at an enemy or at what blocks its way. No second counts twice, and the pause in which bots buy does not count |
| `things` | Share of the shots aimed at something near that can break (a pane, a vent) while no enemy was in sight, whatever they hit on the way |
| `unseen` | Share of the shots fired when no enemy had been in a free line for a second, without those at `things` |
| `at wall` | Those of them that went within 3 degrees of a hidden enemy: high numbers mean that the bots know more than they should |

Below it are the places where bots were stuck longest, with what stood in their way and how often. "nothing in the way" means that the bot pressed keys and did not get on, "goes to and fro" that it moved within 48 units.

The last line has the share of rounds B won with its bounds at 95 %. Rounds of one half depend on each other through money; with enough halves (10 of one map, or several maps) this is measured, and the bounds become wider where it matters. When the bounds contain 50 %, more rounds are needed: 60 rounds only show a difference of about 13 points, 400 one of about 5.

## Do they know what is hidden?

`cargo xtask bots arena --honest --maps de_dust2,cs_office` answers this without a doubt. It plays every game twice with the same random numbers: a team of bots against three enemies that have no brain, stand still and make no sound. An enemy is taken to another hidden place in the moment before a bot could see it. The second game differs from the first in one hidden thing only. Honest bots cannot know of it, so in every frame the view, the place, the speed, the keys and the weapon of every bot must be the same to the last bit.

| Hidden difference | What it finds |
| --- | --- |
| check: nothing is different | nothing: if these two games differ, chance or time is in the game and the rest proves nothing |
| never seen, and stands elsewhere | bots that know where enemies are |
| seen for a second, then elsewhere | bots that follow an enemy through the wall. To search or shoot at the last place is fine: that place is the same in both games |
| the same, but half a second after it | bots that still know then where the enemy is. A brain that looks around ten times in a second may be found by the row above for the time until its next look |
| another weapon, another health | bots that fight in another way because of what they cannot see |
| another one has the bomb or the kit | bots that know the carrier |
| dead, and nobody was told | bots that count the living by themselves. Only a note: in a normal game every death is in the kill feed |
| dies at another hidden place | bots that know where somebody died. That it happened is the same in both games |
| its weapon lies at another hidden place | bots that see things on the floor through walls |
| its bomb lies at another hidden place | CTs that know what only the radar of the terrorists shows |
| check: in plain sight in one game only | nothing: this one must be noticed, or the bots are blind and the rest proves nothing |

The report says how long the games were compared and how often the hidden thing became different, and for a bot that knew too much the first command that was different, with time, place and what had happened before. If something hidden comes into view after all (a door opens), the comparison of this pair ends there. A game that differs ends the run with 1.

Read the report from the top: bots that know places will also differ in the rows below that move somebody. What a bot knows shows in the first command that differs, not why. A bot that draws random numbers for every enemy it thinks about is found out as well, and rightly so.

Without more words the smart brain plays, which is the default; `--set bot_brain=0` and the like choose other bots, `--games` and `--secs` how much is played.

The two rows with things on the floor end when a bot comes to where it can see the thing. The report says when, and which bot could see it from where. So the things are dropped at places that can be seen from few others. A row proves something only if its games went on for 3 seconds after the hidden difference, all together; bots look for weapons every 0.4 to 0.8 seconds.

A small version of this is a test of the crate (`tests/honest.rs`). Its map is one open house where nothing on the floor stays hidden for long, so it plays more and shorter games for these two rows. The smart brain has to be clean in every row. The classic one has one known fault, which the test names: like the bots of the original it follows an enemy until its next look, up to a tenth of a second after the enemy went behind a wall ([why](bots.md)).

The enemies of these games stand still and are silent, so nothing here says whether bots hear more than they should. Two tests do that: `crates/cs-game/tests/bot_brain/ears.rs` and `crates/cs-clientcore/tests/shot_reach.rs`.

## Numbers from different times

Compare only numbers of the same program. The classic brain shares its legs with the new one: since both have the walking of `cs-bot/src/steps.rs` (passing teammates, one at a time on a ladder, a way out of a stuck place that is walked to its end), a mesh that also starts from points high in the air, and a limit for the search of ways in a frame, the classic brain plays other games than before. Its older results are no baseline any more and have to be measured again.

## In a script

`--need-b 55` ends with 1 unless B is better than 55 % at the lower bound. A half that breaks (the server crashes, a round does not end) ends with 1 as well, wrong options with 2.
