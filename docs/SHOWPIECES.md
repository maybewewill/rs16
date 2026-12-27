# Showpieces

Plugins that come with the server and change the whole game. They work with the original client of Steam, are off at first, and each one is a short file of Python that can be read in a few minutes: copy it and make your own. Turn one on in `configs/plugins.toml` (`enabled = true`), or put its file into the folder of the plugins while the server runs.

## Rewind

`mods/show/rewind.py`: the round runs backwards for everybody, and goes on from there.

| | |
|---|---|
| `/rewind 6` in the chat, `rewind 6` in a console | six seconds go back; for admins with the flag `e`, and for the console of the server |
| `/rewind stop` | the game goes on from what is on the screen now |
| `rewind_speed 2` | seconds of the game per second on the way back, 0.1 to 8 |
| `rewind_on_death 1` | the dead see their last four seconds through the eyes of their killer; attack or jump ends it |

How it works:

1. `Rewind(seconds=30)` lets the server keep the last half a minute: every player and entity of every frame to show, and a whole copy of the game every half a second to go on from.
2. `past.back(6, speed=2)` plays those frames from the end. Every client looks through a camera that goes the way its own eyes went, so nobody has to do anything: walking, dying, reloading and flying grenades run backwards.
3. The health, the armor, the money, the ammo, the score and the round clock are counted back while it runs.
4. At the end the copy that is nearest becomes the game. The bomb, doors, broken glass, weapons on the ground, bots and what they had in mind are as they were then.
5. `past.watch(dead, killer, 4)` is the same for one player only, while the others play on.

The rest of the file is the blue tint (`mod.screen_fade`), two sounds that every client has, the text that counts (`mod.hud`), and the hook `rewound`, which every plugin gets when the game goes on. A new round is a wall: nothing goes back into the round before it.

## Commander

`mods/show/commander`: one player leaves the body and leads the bots of the team from above, as in a strategy game. The other team can have a commander, too; without one its bots play as always.

| | |
|---|---|
| `/commander` | the way up; once more, and you play yourself again from the next round on |
| mouse, walking keys | look around and fly, also through walls and roofs |
| left button | picks the bot under the crosshair; keep it down and sweep over more. Who listens has a green ring |
| right button | sends them there, or after the enemy there |
| use | they stay where they are and keep watch |
| reload | the menu: everybody, think for yourselves, buy rifles, sniper rifles or grenades |
| `commander 1` | who may: 0 nobody, 1 everybody, 2 admins with the flag `e` |
| `commander_fog 1` | the commander sees only the enemies that somebody of the team sees; 0 shows all |

How it works:

1. `player.observe(place, angles)` lets the player out of the body. The flight is the free flight of spectators, which the own client works out itself, so it is smooth with any ping.
2. **Roofs.** The game draws a wall only from the side it was made for. From outside of the map no ceiling is in the way, and one looks into the rooms as into a doll's house. Where nothing is drawn, outside of the map, the game leaves the old picture standing, so texts double there; `gl_clear 1` in the own console prevents it. Under the open sky houses have real roofs: a click on one goes through it to the floor of the room below, and one can fly in.
3. `player.take_buttons(...)` keeps attack, use and reload from the game, and `player.taken_buttons()` says which are down. `mod.trace_lines` finds the floors under the crosshair, with many lines that begin along the view, because one that begins in a wall or outside of the map ends there.
4. The rings are a sprite that the client itself keeps on a player (the message `temp_entity`), so they do not lag behind either. Only the commander is told of them.
5. `bot.bot_go`, `bot_attack`, `bot_hold`, `bot_buy` and `bot_free` are the orders; the bots still shoot at whom they see.
6. Three times a second `mod.trace_lines` looks who of the team sees which enemy, a few of them in each frame, and `player.set_sees` keeps the others from the commander: they are not even sent, so no cheat could show them.

## Battle royale

`mods/show/battle_royale`: a plane brings everybody, one after another they drop out of it with nothing but a knife, weapons lie all over the map, other planes bring crates, a ring of light closes in, and who is left last has won. It works on every map that has room, without a list of maps or places.

| | |
|---|---|
| `battle_royale 1` | from the next round on; 0 ends it with the round |
| `battle_now` | the same at once, also in the middle of another battle: for the console of the server and for admins with the flag `e`. When the round is won already, it begins with the next one |
| `battle_time 210` | so many seconds until the ring is closed; never longer than the round |
| `battle_wait 0` | so many seconds the ring stands still before each of its four moves; 0: a part of `battle_time` |
| `battle_loot 70` | so many weapons lie on the ground |
| `battle_crates 1` | a crate comes with each move of the ring |
| `/wins` | who of the players has won how often; it is remembered |

How it works:

1. `mod.walk_area(...)` finds the places that a player can walk to from where players begin, a short walk at a time, and the largest of these areas is the land of the battle. Lifts and boxes are left out. The weapons, the middle of the ring and the places to come down are out of this list, so nothing lies in a wall, and from everywhere there is a way to the ring.
2. Traces upwards find where the sky is open, and others the long free ways below it. All this is done once, in the first ten to fifteen seconds of a map, in about a thousand small steps of a few milliseconds, so the server does not stand still. A plane flies for six seconds at least, so over a small map it is slow. Where there is no way for it, everybody jumps from the sky at once, and on a map without a sky the battle begins on the ground.
3. The players hang below the plane, in rows of four, as fast as the plane. Until their own drop players see all this from outside: a `Camera` flies beside the plane and looks at it. On the way down there is little gravity and ten times a second a new speed: in the direction of the view, nearly level, faster down for who looks down or flies against a wall. The view begins in the direction with the longest free way. The trails are messages only to those who see them from the plane or from the ground: near the eyes a trail is a wide ribbon.
4. Nobody fights before they are down. `player_trace_attack` is stopped before the blood is drawn, `player_take_damage` for grenades and falls, and a flag of the engine keeps bots from aiming at who still flies.
5. What lies on the ground is `armoury_entity`, the weapons that some maps have on the ground anyway. The color of the light around it says how good it is.
6. The ring is a round `Zone`: it shrinks and wanders by itself, always to a place inside the old one where one can walk. Twenty-eight beams of light stand on it, seen from everywhere. Each is an entity with the flag that lets the client draw it as light from its `origin` to its `angles`, and `mod.set_entities` moves half of them with one call, each about ten times a second, so nothing flickers. Outside of it every second hurts, more with each stage, and the screen says how far it is and which way to run.
7. The planes and the crates are two kinds of `Prop`. A crate falls slowly over a place inside the new ring, a golden light shows where, and `on_touch` gives the sniper rifle to whoever comes first.
8. The game knows two teams. When only one is left it is split in two, until one player is left. So bots fight to the end without a word about battle royale in them. The plugin only leads them: each comes down over a weapon of its own, `bot_go` sends who has none to the nearest one and in time to where the ring will be, and `bot_free` lets them play again.
9. Whatever is much work is done a little at a time. About fifty times a second `clock` does one thing: it steers all who fly with one call of `mod.set_entities`, or moves half of the beams, or takes the next thing from a list: a player boards or drops, a weapon is laid down, a bot is led, a crate is called. What the last battle left is cleared away in the same manner. So a battle with 32 players does not hold the server up.
10. `PlayerData` remembers the battles won.

## Dropped weapons with weight

`mods/show/weapon_physics.py`, with `mods/show/physics`: a weapon that is thrown away, or falls out of the hands of who dies, tumbles, bounces off the wall, slides down the stairs and lies as it fell. A shot or a grenade sends it on.

| | |
|---|---|
| `weapon_physics 1` | 0: they fall as always, also those that lie there now |
| `weapon_physics_max 32` | when so many bodies move at once, the next weapons fall as always |
| `weapon_physics_spin 1` | how much a thrown weapon tumbles, 0 to 3 |

How it works:

1. The hook `weapon_box_dropped` comes when a weapon leaves the hand, and `set_model` for a shield. One frame later `physics.adopt(entity, ...)` gives it a body: from then on `physics` moves it, and it stays the `weaponbox` of the game.
2. The weapons lie askew in their models. The plugin has a table with the box of each and by how many degrees it is turned, measured on the models of the game. A model with another size gets the box of its own file.
3. The game lets nobody pick up what is not on the ground. `physics` sets and clears that flag as the body touches the floor, so all rules about who may take what are those of the game, for players and bots.
4. The bomb is left out, and so is everything over `weapon_physics_max`.

More about bodies in your own plugin: [physics-and-portals.md](physics-and-portals.md).
