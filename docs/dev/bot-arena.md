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
| `head` | Share of the kills that were head shots |
| `plant`, `defus`, `explo`, `hosta` | Bombs planted, defused and exploded, hostages rescued |
| `trades` | Kills of somebody who had killed a teammate in the last 5 seconds |
| `HE dmg` | Health that explosions took from enemies |
| `stuck` | Share of the time alive in which a bot walked but stayed within 16 units for a second, or within 48 units for 10 seconds, without shooting. No second counts twice |
| `unseen` | Share of the shots fired when no enemy had been in a free line for a second |
| `at wall` | Those of them that went within 3 degrees of a hidden enemy: high numbers mean that the bots know more than they should |

Below it are the places where bots were stuck longest, with what stood in their way most often.

The last line has the share of rounds B won with its bounds at 95 %. Rounds of one half depend on each other through money; with enough halves (10 of one map, or several maps) this is measured, and the bounds become wider where it matters. When the bounds contain 50 %, more rounds are needed: 60 rounds only show a difference of about 13 points, 400 one of about 5.

## Numbers from different times

Compare only numbers of the same program. The classic brain shares its legs with the new one: since both have the walking of `cs-bot/src/steps.rs` (passing teammates, one at a time on a ladder, a way out of a stuck place that is walked to its end), a mesh that also starts from points high in the air, and a limit for the search of ways in a frame, the classic brain plays other games than before. Its older results are no baseline any more and have to be measured again.

## In a script

`--need-b 55` ends with 1 unless B is better than 55 % at the lower bound. A half that breaks (the server crashes, a round does not end) ends with 1 as well, wrong options with 2.
