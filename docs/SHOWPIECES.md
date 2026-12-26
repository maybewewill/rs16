# Showpieces

Plugins that come with the server and change the whole game. They work with the original client of Steam, are off at first, and each one is a single file of Python that can be read in a few minutes: copy it and make your own. Turn one on in `configs/plugins.toml` (`enabled = true`), or put its file into the folder of the plugins while the server runs.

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
