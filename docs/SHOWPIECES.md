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
2. **Roofs.** The game draws a wall only from the side it was made for. From outside of the map no ceiling is in the way, and one looks into the rooms as into a doll's house. Under the open sky houses have real roofs: a click on one goes through it to the floor of the room below, and one can fly in.
3. `player.take_buttons(...)` keeps attack, use and reload from the game, and `player.taken_buttons()` says which are down. `mod.trace_lines` finds the floors under the crosshair, with many lines that begin along the view, because one that begins in a wall or outside of the map ends there.
4. The rings are a sprite that the client itself keeps on a player (the message `temp_entity`), so they do not lag behind either. Only the commander is told of them.
5. `bot.bot_go`, `bot_attack`, `bot_hold`, `bot_buy` and `bot_free` are the orders; the bots still shoot at whom they see.
6. Three times a second `mod.trace_lines` looks who of the team sees which enemy, a few of them in each frame, and `player.set_sees` keeps the others from the commander: they are not even sent, so no cheat could show them.
