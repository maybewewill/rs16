# Tools for plugin authors

Part of the [Modding Guide](MODDING.md).

## Python on the server console

Start the server with `-pyconsole` (a server you build yourself also needs `--features mod-py`). Then a line that begins with `py` runs at once inside the running server and shows its value:

```text
py mod.players()
[<Player 0 'Tester', T, 100 hp>, <Player 1 'Bob', CT, 100 hp, bot>]
py p = mod.players()[0]
py p.set_gravity(0.2)
py p.health * 2
200.0
py nobody
NameError: name 'nobody' is not defined
```

- Names stay from line to line, also over a change of the map. `_` is the last value. `mod`, `vfx`, `Color`, `HookId` and the rest of `cs16` are there, and `json`, `math`, `random`.
- `py_file NAME` runs `configs/py/NAME.py`: for functions, hooks and everything else that needs more than one line. Only a name, no folder.
- `@mod.hook`, `@mod.chat_command`, `mod.set_timer` and so on work from a line as in a plugin. `py_clear` ends all of it and forgets the names.
- An endless loop is cut by the limit that plugins have, and after 50 milliseconds at the latest: so long the server stands still, 5 frames at 100 a second. Work that needs longer goes into a timer. An error is one line of text and stops nothing.
- The lines run in a plugin called `console`: `mod_list` and `mod_stats` show it, and it has every permission except `http`. No other plugin can take this name while the lines are on.

**Who may do it.** Such a line may do everything on the server that a plugin may, so it is off, and only the start of the server can turn it on:

| Start options | At the server's own console | With the rcon password (network, web panel) |
|---|---|---|
| none | no | no |
| `-pyconsole` | yes | no |
| `-pyconsole -pyconsole_rcon` | yes | yes |

There is no cvar and no command for it, so nothing can turn it on later. What a plugin, a config file, an alias or a player sends to the console never runs as Python, whatever the options are. With `-pyconsole_rcon`, whoever knows the rcon password controls the server; the server says so in its log when it starts.

This is about `py` only. A server started with `--admin` has the [web admin](DEPLOYMENT.md#3-web-admin-admin--http-api), too, where whoever knows the rcon password can change and load plugins, with or without `-pyconsole_rcon`.

## What is that? `/inspect`

`mods/tools/inspect.py`, off in `configs/plugins.toml`; for admins with the flag `l`, or the one in the cvar `inspect_flag`. Works in every client.

- `/inspect` in the chat, and the right side of the screen says what you look at: class, number, model, size, health, owner, name, the plugin that made it, and of a surface the texture, its direction, the distance and the position. Beams that only you see show the edges of its box.
- Of an entity of the map it says what the map gives it, such as `speed`, `wait` or `target`, with what other plugins have changed: the first six on the screen, all of them in your console. After `mod_reload inspect` that comes back with the next map.
- Look at the same thing for a moment, and a line of Python that finds it again is in your console, to copy into a plugin or behind `py`:

  ```python
  e = [e for e in mod.entities('func_door') if e.model == '*12'][0]
  ```

- `/inspect hooks`: the milliseconds that each plugin takes of a frame, and the calls of the last second, the most expensive first. AMXX plugins are in the list, too.
- The same command again ends it.

Plugins can ask for the same:

| Python | What it gives |
|---|---|
| `mod.trace_texture(start, end, entity=None)` | the texture that the line meets, of the world or of an entity with a brush model; `None` if there is none. Permission `traces` |
| `entity.maker()` | the id of the plugin that made the entity, of an AMXX plugin the file; `None` for what is of the map or of the game |
| `mod.call_times()` | the calls of the last whole second: `plugin`, `what`, `calls`, `ms` per frame, `worst`. `None` in the first second, because the server measures only while somebody asks; what other plugins did during a call is not in its time |

Rust: `trace_texture(host, start, end, None)`, `entity.maker(host)`, `call_times(host)`. Go: `sdk.TraceTexture(start, end, 0)`, `entity.Maker()`, `sdk.CallTimes()`. C++: `cs16::trace_texture(start, end, {}, [&](StrView name) { ... })`, `cs16::maker(entity, ...)`, `cs16::call_times(...)`.

## Testing a plugin

A function `test_*` in a plugin, or in a file `NAME_test.py` beside `NAME.py`, is a test. It gets a server of its own, made for it alone, and an object `t` that lets players come and time go by:

```python
def test_the_shop_sells_armor(t):
    ann = t.player("Ann")
    t.say(ann, "/shop")
    t.expect(ann, "Armor")          # a line of the menu
    t.choose(ann, 1)
    t.expect(ann, "is yours")
    assert ann.armor == 100
```

```bash
cargo xtask mod test mods/shop.py        # in the source code; builds plugins in Rust, C++ and Go first
cs-server --test-plugin shop.py          # with a released server, nothing else is needed
```

- No window, no network, none of the files of the game: the map is an empty room, and seconds of the game pass much faster than real ones. `--map de_dust2 --gamedir DIR` takes a real map.
- A plugin that calls another one needs it there: `--with mods/show/physics`, once for each. Or the file with the tests names it, as seen from there, in a line of its own: `# --with physics`. The milliseconds in the report are what the tested plugin adds.
- The end code is 0 only when every test passed (1: one failed, 2: none could run), so a build server can use it.
- A failed test says the line, both sides of `==`, and for `t.expect` what the player saw instead. An error anywhere in the plugin while a test runs fails that test. A test that never ends is stopped and says so.
- At the end the plugin runs with 32 bots and is loaded anew once; that must go without an error, too. The report says how many milliseconds of a frame the plugin takes. Those are true only with `--release` or on a released server.
- The players that `t.player` makes have the original client: a message it could not read fails the test.
- Plugins in Rust, C++, Go and AMX Mod X are tested the same way, by a file `NAME_test.py` in their folder. A server never loads files that end in `_test.py` as plugins.

| Call | What happens |
|---|---|
| `t.player(name, team="ct", admin=False)` | a player joins and can move; what comes back is a `Player` as in a plugin |
| `t.bot(team)` | a bot joins |
| `t.say(p, text)`, `t.command(p, line)`, `t.choose(p, 1)` | the player writes in the chat (as soon as the game lets them write again), types in the console, presses a key of a menu |
| `t.press(p, "forward jump", 0.5)`, `t.look_at(p, target)` | the player holds keys, turns to a place or an entity |
| `t.expect(p, text, seconds=2)` | waits until the player is told a line with `text` (chat, menu, HUD, console) and gives the line |
| `t.saw(p, text)`, `t.texts(p)`, `t.clear(p)` | what the player was told since the last thing they did |
| `t.wait(seconds)`, `t.wait_until(func, seconds=5)` | the server runs on |
| `t.console(line)`, `t.new_round()`, `t.change_map(name)` | the console of the server, the first round of a new match, another map |

## A new plugin

```bash
cargo xtask mod new my_shop --lang py --kind menu
cargo xtask mod test mods/my_shop
```

`--kind` starts from a small finished plugin instead of the plain one: `weapon` (an own weapon to buy), `gamemode` (one bullet each, with respawns and a score), `menu` (a shop), `entity` (a medkit that is thrown), `command` (for players and for admins). They exist for `--lang py` and `--lang rust`, do the same in both, and each comes with its tests. The plain plugin of all four languages has a test, too; the one in C++ is not compiled by us so far.

### A weapon of your own

```bash
cargo xtask mod new my_gun --lang py --kind weapon
cargo xtask mod test mods/my_gun
```

makes this `main.py`, and `mod.toml` with the permissions it needs. Every number is yours to change. The tests beside it know the damage (against a usual Desert Eagle), the price, the rounds and the speed: change one of them in the plugin, and they are red until `plugin_test.py` says the same.

```python
# My Gun: /thunder buys a heavy Desert Eagle whose hits call down lightning.
from cs16 import Color, Weapon, WeaponId, mod, vfx


@mod.info(id="my_gun", name="My Gun", version="0.1.0")
def info():
    pass


# It looks like the weapon it is made of. What is left out here is as with that one, too.
thunder = Weapon.custom(
    "my_gun",
    WeaponId.DEAGLE,
    "Thunder",
    damage=1.6,  # times that of a Desert Eagle
    fire_rate=0.6,  # 6 shots in the time of 10
    clip=4,
    reserve=20,
    speed=230,  # how fast one runs with it; a Desert Eagle has 250
    price=2000,
    fire_sound="weapons/electro5.wav",  # a file of the game, so every player has it
    # Own models: v_model="models/thunder/v_thunder.mdl", p_model=..., w_model=...
)


@thunder.on_hit
def lightning(player, victim, damage, hit_group):
    x, y, z = victim.origin
    vfx.laser_beam((x, y, z), (x, y, z + 600), (120, 170, 255, 255), 4, 40, 40)
    vfx.aura_light((x, y, z), 40, (120, 170, 255), 3)
    victim.set_velocity((0, 0, 300))  # up into the air


@mod.chat_command("/thunder")
def buy(player, args):
    if player.buy_custom_weapon(thunder.id):
        player.chat(f"{Color.GREEN}Thunder{Color.DEFAULT} is in your hands.")
    else:
        player.chat(f"Thunder costs ${thunder.cost} and is for the living.")
```

`--lang rust` makes the same weapon in `src/lib.rs`:

```rust
//! My Gun: /thunder buys a heavy Desert Eagle whose hits call down lightning.

use cs_mod_sdk::live::custom::{CustomWeapon, Hit};
use cs_mod_sdk::{HookAction, HookId, HookPhase, HostBridge, Player, vfx, weapon_id};

cs_mod_sdk::cs16_wasm_host_bridge!();

const THUNDER: &str = "my_gun";
const PRICE: i32 = 2000;

pub fn init(host: &mut impl HostBridge) -> i32 {
    // It looks like the weapon it is made of. What is left out here is as with that one, too.
    CustomWeapon::new(THUNDER, weapon_id::DEAGLE)
        .name("Thunder")
        .damage(1.6) // times that of a Desert Eagle
        .fire_rate(0.6) // 6 shots in the time of 10
        .clip(4)
        .reserve(20)
        .speed(230.0) // how fast one runs with it; a Desert Eagle has 250
        .price(PRICE)
        .fire_sound("weapons/electro5.wav") // a file of the game, so every player has it
        // Own models: .v_model("models/thunder/v_thunder.mdl").p_model(...).w_model(...)
        .register(host);
    host.hook_register(HookId::PlayerSay, HookPhase::Pre, 0);
    let ready = CustomWeapon::on_hit(host, THUNDER, lightning);
    i32::from(ready.is_err()) // anything but 0: the plugin does not start
}

fn lightning(host: &mut impl HostBridge, hit: Hit) {
    let Some([x, y, z]) = hit.victim.origin(host) else {
        return;
    };
    let (body, sky) = ([x, y, z], [x, y, z + 600.0]);
    vfx::laser_beam(host, body, sky, [120, 170, 255, 255], 4, 40, 40, None);
    vfx::aura_light(host, body, 40, [120, 170, 255], 3, 15, None);
    host.ent_set_velocity(hit.victim.edict_index(), [0.0, 0.0, 300.0]); // up into the air
}

pub fn on_say(host: &mut impl HostBridge) -> HookAction {
    let player = Player::new(host.hook_arg_i32(0) as u8);
    if host.hook_arg_str(0).as_deref() != Some("/thunder") {
        return HookAction::Continue;
    }
    if player.buy_custom_weapon(host, THUNDER) == Ok(true) {
        player.say(host, "\x04Thunder\x01 is in your hands.");
    } else {
        player.say(host, &format!("Thunder costs ${PRICE} and is for the living."));
    }
    HookAction::Supercede // the others do not see the command
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [(HookId::PlayerSay, HookPhase::Pre) => on_say],
}
```

Players with the original game join and use it at once. It needs no file that they do not have.

- **They get** the damage, the 4 rounds, the slower shots and running, the price, the lightning, the flight into the air and the sound of `fire_sound`: all of it comes from the server.
- **They do not get** its name or a picture of its own. The kill feed, the icon and the crosshair are those of the Desert Eagle, and "Thunder" stands only where the plugin writes it. The buy menu belongs to their game, too, and takes no new line: `/thunder` sells the weapon, anywhere and at any time. `--kind menu` makes a menu with prices.
- **Who shoots** may hear the Desert Eagle as well, because their own game plays its shot. What else that game does on its own, with a high ping for example, stands in [the modding guide](MODDING.md) under "Weapons of your own", with all the values of a weapon.

## Named places of a map

`configs/places/<map>.toml` keeps boxes, points, spawns and models under names of your choice. A plugin reads them with one line, at any time while the map runs:

```python
@mod.hook("server_activate", phase="post")
def flags(ev):
    for flag in mod.places("flag"):
        lamp = mod.create_entity("info_target")
        lamp.origin = flag.at
        lamp.model = "models/w_c4.mdl"
```

A `Zone` knows who is in such a box:

```python
heal = Zone("heal")

@mod.hook("server_activate", phase="post")
def boxes(ev):
    for box in mod.places("heal", kind="box"):
        heal.add(box.min, box.max)

@heal.on_enter
def enter(player):
    player.chat("You are healed here")
```

| Kind | What a place has |
|---|---|
| `box` | `min`, `max` |
| `point` | `at`, `yaw` |
| `spawn` | `at`, `yaw`, `team` (`"t"`, `"ct"`, or `""` for both) |
| `model` | `at`, `yaw`, `model`: a file the server lets the players download when the map starts |

Each has `id`, `kind`, `name` and `note`, too. Names are free, and many places may share one: the plugin that reads them says which it looks for, for example the boxes `kz_start` and `kz_end`. The note is for people: what the place is for. `mod.places()` gives all of the map, `mod.places(kind="spawn")` all of a kind. Reading needs the permission `entities`.

| Python | What it gives |
|---|---|
| `mod.places_near(point, count=1, radius=None, name=None, kind=None)` | the nearest places, the nearest first; in a box the distance is 0 |
| `mod.place_in_view(player)` | the place that the player looks at, or `None`; one in sight comes before one behind a wall. Permission `traces`, too |
| `mod.place(id)` | the place with this number, or `None` |
| `mod.places_revision()` | another number after every change of a place: read the list again only then |

These search on the server, so they are fast with 512 places, too; a loop over `mod.places()` in every frame is not.

### Making them in the game: `/edit`

`mods/tools/edit.py`, off in `configs/plugins.toml`; for admins with the flag `l`, or the one in the cvar `edit_flag`. Works in every client and on every map, also on tall ones with many levels.

1. `/edit kz_start` in the chat opens the menu. The name is for the next places you make. Right of the menu stands how many places there are, whether they are saved, and what you look at. `/inspect` may be on at the same time.
2. *New box*: look at one corner, press 1, look at the other corner. The box grows with your crosshair; *Higher* and *Lower* change its height. Press 1 again.
3. *New point*, *New spawn* and *New model* follow your crosshair until you *put them down*; meanwhile they can be turned, and a spawn gets its team. `/edit models/name.mdl` chooses a model.
4. Look at a place, and the menu can move or delete it. The one that is meant is white. `/edit note the run starts here` writes down what it is for.
5. *Save* writes the file; the log of the server has its whole path. Until then other plugins see the changes already, but the next map forgets them.

Coordinates are rounded to 8 units, so boxes meet. Beams show the seven places that are nearest to you, only to you. Places of the kind `model` stand in the world as long as the plugin is on; a file that the players do not have yet comes with the next start of the map.

### The file

`configs/places/<map>.toml`, one for each map, can be written by hand, too:

```toml
[[box]]
name = "shop"                    # letters, digits, _ and -, at most 32
note = "both teams buy here"     # may be left out, at most 96
min = [-64.0, 0.0, 0.0]          # below max on every axis
max = [64.0, 128.0, 96.0]

[[spawn]]
name = "start"
at = [0.0, 0.0, 36.0]
yaw = 180.0                      # may be left out
team = "ct"                      # may be left out
```

A map has at most 512 places. A file with a mistake is not used at all: the log names the line, and nothing writes over the file until it is right.

A plugin with the permission `files` can change the places: `mod.add_place(kind, name, at, to, yaw, what)` gives the new `id` (`to` is the other corner of a box, `what` the team or the model), `mod.change_place(id, kind, name, ...)`, `mod.note_place(id, text)`, `mod.remove_place(id)`. Every plugin sees the change at once; `mod.save_places()` writes the file and `mod.unsaved_places()` says whether that is needed.

The same in the other languages:

| Rust | Go | C++ |
|---|---|---|
| `places(host, Some("flag"))` | `sdk.Places("flag")` | `cs16::places("flag", [&](const cs16::Place &p) { ... })` |
| `places_near(host, Some("flag"), point, 3, None)` | `sdk.PlacesNear("flag", point, 3, 0)` | `cs16::places_near("flag", point, 3, 0, [&](const cs16::Place &p) { ... })` |
| `place_in_view(host, player)` | `sdk.PlaceInView(player)` | `cs16::place_in_view(player, [&](const cs16::Place &p) { ... })` |
| `place(host, id)` | `sdk.PlaceByID(id)` | `cs16::place_by_id(id, [&](const cs16::Place &p) { ... })` |
| `add_place(host, "flag", &spot)` | `sdk.AddPlace(place)` | `cs16::add_place(place)` |
| `change_place(host, id, "flag", &spot)` | `sdk.ChangePlace(place)` | `cs16::change_place(place)` |
| `note_place(host, id, "text")` | `sdk.NotePlace(id, "text")` | `cs16::note_place(id, "text")` |
| `remove_place(host, id)` | `sdk.RemovePlace(id)` | `cs16::remove_place(id)` |
| `save_places(host)` | `sdk.SavePlaces()` | `cs16::save_places()` |
| `unsaved_places(host)` | `sdk.UnsavedPlaces()` | `cs16::unsaved_places()` |
| `places_revision(host)` | `sdk.PlacesRevision()` | `cs16::places_revision()` |
