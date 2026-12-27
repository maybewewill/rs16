# Rigid bodies, dropped weapons, a gravity gun and portals

Five plugins in `mods/show/`, switched off in `configs/plugins.toml` until you set `enabled = true`.
They work with the original client: it only sees entities that move and turn.

| Plugin | What it is |
|---|---|
| `physics` | Crates, barrels, planks and dominoes that fall, tumble, pile up, swim and fly. A Rust module that other plugins call. |
| `crates.py` | Chat commands to build with them. |
| `weapon_physics.py` | Dropped weapons tumble, bounce off walls, slide down stairs and lie on any side. |
| `gravity_gun.py` | Pulls, carries and throws crates, grenades and dropped weapons. |
| `portals` | Two holes in the walls; what goes into one comes out of the other. |

`crates.py` and `weapon_physics.py` need `physics`. The other two work without it, then only with what
the game has.

## Commands

All of them are for admins with the flag of the cvar beside them. Set it to `""` and everybody may.

| Command | What it does | Cvar |
|---|---|---|
| `/crate [kind]` | One thing where you look: `crate`, `crate_small`, `crate_big`, `barrel`, `plank`, `domino` | `crates_access` (`l`) |
| `/tower [count]` | A tower, four crates in each layer; 60 without a number | |
| `/pyramid [rows]` | A wall that gets narrower | |
| `/dominoes [count]` | A row that ends in a curve | |
| `/boom` | A blast where you look | |
| `/clear` | Takes everything away | |
| `/gravity` | The gravity gun, or puts it away. Hold the right button to pull and carry, let go to drop, left button to throw | `gravity_access` (`l`) |
| `/portal` | The portal gun, or puts it away. Left button: blue, right button: orange | `portals_access` (`l`) |

| Cvar of `physics` | Without a change | What it does |
|---|---|---|
| `physics_max` | 120 | How many bodies there may be, 200 at most |
| `physics_hurt` | 300 | How fast a body must be to hurt a player; 0: never |
| `physics_blast` | 1 | How strong grenades push bodies |
| `physics_keep` | 0 | 1: bodies stay when a round starts |

## Dropped weapons

With `physics` and `weapon_physics.py` switched on, every weapon and shield that a player throws away or
loses with their life is a real thing. Shots and grenades push it, and who runs over one that they
cannot take kicks it along. It turns itself a little while it flies, bounces, slides and lies flat, on
its back, or leans against a wall.

| Cvar | Without a change | What it does |
|---|---|---|
| `weapon_physics` | 1 | 0: weapons fall as they always did, also those that lie there now |
| `weapon_physics_max` | 32 | When so many bodies move at once, the next weapons fall as they always did |
| `weapon_physics_spin` | 1 | How much a thrown weapon tumbles, 0 to 3 |

Only the way they move is new:

- Who may pick one up, and that it must have come down first, is the rule of the game. So whoever
  throws one at a wall does not have it back out of the air. The rounds in it, the skin and the owner
  stay, and bots find it.
- They go with the round, or stay, as the game decides.
- The bomb is left alone: it falls, blinks and is on the radar as always. So are grenades.
- Players walk through them, as before. Nobody gets stuck on a rifle.
- They fly a little further than before: an AK-47 thrown on flat ground stops after about 190 units,
  not 120, because it slides.

The plugin is short. It has a table with the size and the turn of each weapon in its model, because they
lie askew in there, and calls one function of `physics`. A model of your own, or a skin with another
size, gets the box of its file.

## Three things to try on de_dust2

All of them on the long way to bombsite A, where the walls are flat.

- **A tower that falls.** From `1420 900 40`, looking north and a little down (angles `5 92`):
  `/tower 56` stands up to the sky. Walk up to it, look at it, `/boom`.
- **A barrel as a ball.** From the same place: `/tower 24`, then look at the floor before you and
  `/crate barrel`. `/gravity`, hold the right button until the barrel is in your hands, turn to the
  tower, left button.
- **A walk without an end.** From `1450 1600 40`, looking west (angles `0 180`): `/portal`, left
  button. Turn around, look up a little (`-22 0`), right button. Turn back and walk: you go into the
  west wall and come out of the east one.

## Bodies in your own plugin

```python
from cs16 import mod, HookAction, Plugin

physics = Plugin("physics")


@mod.info(id="rain", version="1.0.0", permissions=["rpc", "commands"])
def _meta():
    pass


@mod.chat_command("/rain")
def rain(player, args):
    x, y, z = player.origin
    for n in range(10):
        physics.barrel((x + n * 40 - 200, y, z + 300))
    return HookAction.SUPERCEDE
```

A function gives back the number of the body, or 0 when something is wrong or there are too many.
The number is there at once, its entity (class `physics_body`) with one of the next frames.

| Function | |
|---|---|
| `add(kind, at, angles, waits)` | One of the kinds of `/crate`. With `waits` it stays as it is until something touches it, also on a slope |
| `box(at, size, model)` | A cube of wood. Without a model the size is 20, 32 or 52 |
| `barrel(at, radius, height, model)` | A round one that rolls |
| `push(body, speed, player)` | Adds a speed. `player` is who gets the kill |
| `spin(body, turns)` | Adds a turn, in radians a second around x, y and z |
| `move(body, at, angles, speed)` | Puts it somewhere at once |
| `through(body, from, from_angles, to, to_angles)` | Takes it from one frame to another with its speed and turn, as a portal does |
| `explode(at, speed, radius, player)` | A blast for bodies only |
| `ray(start, end)` | The first body on a line |
| `grab(player, body, far)`, `held(player)`, `drop(player)` | The player carries it before their eyes |
| `adopt(entity, mass, sound, mins, maxs, yaw)` | Something the game already has moves like a body from now on, see below |
| `release(body)` | The game has it back, and it falls as before |
| `moving()` | How many bodies do not lie still |
| `reach(body, way)` | How far it goes from its middle in a direction, rounded up |
| `entity(body)`, `body(entity)` | From the number to the index of the entity and back |
| `remove(body)`, `clear()`, `count()` | |

### Things that the game already has

`adopt` takes an entity over: a dropped weapon, an item, whatever has a model. It stays what it is, with
its class, number, model, owner and touch. Only its place, angles, speed and the flag that says it is on
the ground come from the body.

```python
@mod.hook("weapon_box_dropped", phase="post")
def dropped(ev):
    tasks.next_frame(lambda: physics.adopt(ev.entity, 9, "items/weapondrop1.wav"))
```

- Without `mins` and `maxs` the size is the box of the first animation of its model. Wait a frame after
  the entity was made, or it has no model yet. With them the box is yours, after the picture was turned
  by `yaw` degrees: for a rifle that lies askew in its file. The middle of the box may be anywhere.
- A thin thing gets a body that is a little thicker than it looks, or it would fall through edges. The
  picture is moved by that much, so it touches the floor on whichever side it lies.
- `sound` is what one hears when it hits something. The plugin that calls must precache it.
- Such bodies let players through and do not hurt.
- When the game removes the entity, its body is gone with the next frame. When the game or another
  plugin sets its place or its speed, the body follows. When somebody sets its `movetype`, it is theirs.
- `clear()` and a new round leave them alone, `remove(body)` is the same as `release(body)`. The number
  is 0 when `physics_max` is reached: then the entity just stays as the game moves it.

### Models

A model of your own must have its middle at the origin, and one hitbox as large as the body. With the
flag 512 in its header (`$flags 512` for the compiler of the models), as those here have it, players
and bullets meet the hitbox as it lies there, so one can stand on a slope. Without it players collide
with the box around the body.

## How it works

- The bodies are solved 50 times a second. Between that the engine itself moves the entities with their
  speed, so every update a client gets has a new place and new angles, and the client draws the way
  between them.
- Each body looks at the map with a few lines from its corners. All lines of a frame go to the server in
  one call, and a body that has hardly moved does not ask again.
- What lies still sleeps and costs nearly nothing until something touches it.
- Crates hurt whoever they hit fast, also the one who threw them or stands there with a gravity gun
  (`physics_hurt`).
- With more than 60 bodies that move, a server below 100 frames a second shows them a little slower
  than they should be, so that no frame takes too long.
- A body that flies fast or is carried lets players through. When it is slow it is solid and can be
  stood on.
- A portal needs 80 units of flat wall, floor or ceiling that does not move. Speed and view turn with
  the hole. Out of a floor there is a small hop, so nobody falls back in.
- When the game goes back in time (`Rewind`, for example `/rewind 6`), the bodies go back with it, and
  a tower that was blown up stands again: `entity.goes_back()` makes their entities a part of the past,
  and the hook `rewound` reads the places and speeds from them. Portals stay where they are now.
- All of it goes with a new round (`physics_keep` 0), with the map, when a plugin is unloaded and, for
  portals, when their owner leaves.
