# Dropped weapons are real things: they tumble, bounce off walls, slide down stairs and come to rest
# on any side. Shots, grenades and the feet of players push them. Needs the plugin `physics`.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   weapon_physics 1        0: weapons fall as they always did, also those that lie there now
#   weapon_physics_max 32   when so many bodies move at once, the next weapons fall as they always did
#   weapon_physics_spin 1   how much a weapon tumbles when it is thrown; 0: not at all
#
# Only the way they move is new. Who may pick them up and when, the ammo, the bomb and the end of a
# round are the game's. The bomb itself stays as it is.

import math
import random
from cs16 import mod, Plugin, Scheduler, WeaponId

physics = Plugin("physics")
tasks = Scheduler()
SOUND = "items/weapondrop1.wav"
TOSS, NOCLIP, ON_GROUND = 6, 8, 512


@mod.info(id="weapon_physics", version="1.0.0", permissions=["entities", "weapons", "rpc", "cvars", "timers", "sound"])
def _meta():
    pass


on = mod.register_cvar("weapon_physics", 1, "Dropped weapons tumble, bounce and slide", 0, 1)
most = mod.register_cvar("weapon_physics_max", 32, "How many bodies may move when a weapon is dropped", 0, 100)
tumble = mod.register_cvar("weapon_physics_spin", 1, "How much a thrown weapon tumbles", 0, 3)
mod.precache_sound(SOUND)

# A crate weighs 30, a player 80.
WEIGHT = {"grenade": 2, "pistol": 3, "smg": 7, "shotgun": 9, "rifle": 9, "sniper": 12, "machinegun": 16, "shield": 20}

# The weapons lie askew in their models. So for each: the smallest and the largest corner of the box
# around it, after the model was turned by some degrees, and those degrees. The last two numbers are the
# size of the model along x and y without a turn: another model of that name has others.
SIZES = {
    "ak47": ((-18.6, -3.6, -0.5), (18.2, 8, 2), -75, 15.4, 35.5),
    "aug": ((-18.8, -5.6, -0.3), (15.8, 5.8, 1.2), -50.5, 22.2, 30.6),
    "awp": ((-22.8, -4.6, -0.5), (17.4, 3.4, 1.6), -63.5, 17, 38),
    "deagle": ((-6.2, -1.7, -0.1), (3.4, 3.5, 0.8), -71.5, 7.5, 8.9),
    "elite": ((-7.3, -4.3, -0.1), (4.7, 7.3, 2.4), -55, 11, 13.8),
    "famas": ((-21.6, -7.4, 0), (23.2, 7.5, 2.1), 40, 40.8, 26.6),
    "fiveseven": ((-3, -3.1, -0.1), (4.5, 1.9, 0.7), 50.5, 5.5, 8.9),
    "g3sg1": ((-21.4, -5.2, -0.4), (20.4, 5.2, 2), -69.5, 17.7, 39.9),
    "galil": ((-24.2, -8.7, 0.1), (29, 4.4, 2.4), -15, 52.3, 16.6),
    "glock18": ((-4.7, -1.7, 0), (3.1, 3.2, 0.9), -71.5, 7, 7),
    "m249": ((-19.4, -6, -0.2), (15.2, 5, 4.5), -74, 11.6, 34.3),
    "m3": ((-14.6, -3.9, -0.2), (21.6, 3.6, 1.1), -48, 25.3, 29.3),
    "m4a1": ((-16.5, -6.8, -0.6), (23.8, 3.8, 1.7), 62.5, 23.1, 35.5),
    "mac10": ((-11, -11.7, 0.1), (12, 5.8, 2.2), 32.5, 21.4, 19.4),
    "mp5navy": ((-12, -5.1, -0.1), (16.8, 9.1, 2), -10, 28.7, 15.5),
    "p228": ((-3.4, -3.5, -0.1), (4.4, 1.9, 0.7), 60, 5.3, 9.5),
    "p90": ((-10.9, -5.6, -0.1), (11.3, 3.2, 1.5), -58, 16.9, 20),
    "scout": ((-19.4, -4.1, -0.2), (22.1, 2.7, 1.3), 75.5, 15, 40.3),
    "sg550": ((-22.9, -4, -0.3), (18.2, 5.5, 1.5), -62, 21, 38.2),
    "sg552": ((-15, -4.5, -0.7), (15.2, 6.1, 1.6), -51.5, 23.2, 23.7),
    "shield": ((-31, -15.4, -1.6), (31.2, 15.8, 4.5), 35.5, 65.3, 58.2),
    "tmp": ((-10.7, -3.4, -0.3), (5.9, 6.2, 1), -47, 15.7, 13.4),
    "ump45": ((-13.8, -7.5, -0.1), (8.4, 4.3, 0.8), 68, 15.7, 21.9),
    "usp": ((-3.1, -4.2, -0.2), (10.8, 1.6, 1), 63.5, 7, 14.8),
    "xm1014": ((-16.4, -4.1, -0.3), (27.8, 5, 2.5), -0.5, 44.2, 9.1),
}
# What is not in the list and has no model file either.
ELSE = {
    "grenade": "glock18", "pistol": "usp", "smg": "mp5navy", "shotgun": "m3", "sniper": "awp",
    "machinegun": "m249", "shield": "shield",
}


def box_of(e, name, kind):
    """The box of a weapon for `physics.adopt`: nothing if the one of its model file will do."""
    try:
        found = e.model_box(0)
    except ValueError:
        found = None  # a server without the files of the game
    if name not in SIZES and not found:
        name = ELSE.get(kind, "ak47")
    if name not in SIZES:
        return ()
    mins, maxs, turn, long, wide = SIZES[name]
    if found:
        low, high = found
        if abs(high[0] - low[0] - long) > 1 or abs(high[1] - low[1] - wide) > 1:
            return ()
    return mins, maxs, turn


ours = {}  # what `physics` moves for us, by its index, with the last place where that was so


def take(e, thrown):
    """Lets `physics` move a weapon that was dropped."""
    if not e.valid or e.movetype != TOSS:
        return
    name = kind = "shield"
    if e.classname == "weaponbox":
        held = e.box_weapon()
        if not held or held.id == WeaponId.C4:
            return
        item = mod.item(held.id)
        name, kind = item.name.removeprefix("weapon_"), item.kind
    try:
        if physics.moving() >= most.int:
            return
        speed = e.velocity
        body = physics.adopt(e, WEIGHT.get(kind, 5), SOUND, *box_of(e, name, kind))
        if body:
            ours[e.index] = e, e.origin
        if body and thrown:
            physics.spin(body, spin_of(speed))
    except AttributeError:
        pass  # `physics` is not there: they fall as they always did


def spin_of(speed):
    """Head over heels in the direction of the throw, and a little of everything else."""
    x, y, _ = speed
    fast = math.hypot(x, y)
    turns = tumble.float * min(fast / 400, 1) * random.uniform(4, 12)
    side = (-y / fast, x / fast) if fast > 1 else (0, 0)
    chance = tumble.float * 2
    return (
        side[0] * turns + random.uniform(-chance, chance),
        side[1] * turns + random.uniform(-chance, chance),
        random.uniform(-3, 3) * chance,
    )


@mod.hook("weapon_box_dropped", phase="post")
@mod.hook("set_model", phase="post", only=["weapon_shield"])
def dropped(ev):
    e = ev.entity
    if on.int:
        # With the next frame it has its model, also when another plugin gives it one of its own.
        tasks.next_frame(lambda: take(e, True))


def all_weapons():
    return mod.entities("weaponbox") + mod.entities("weapon_shield")


def body_of(e):
    try:
        return physics.body(e)
    except AttributeError:
        return 0


@mod.timer(0.5)
def look_after():
    """What has no body any more, because `physics` was stopped, falls as it always did."""
    for index, (e, place) in list(ours.items()):
        if e.valid and e.movetype == NOCLIP:
            if body_of(e):
                ours[index] = e, e.origin
                continue
            e.movetype, e.origin = TOSS, place
            e.velocity = e.avelocity = (0, 0, 0)
            e.angles = (0, e.angles[1], 0)
            e.flags &= ~ON_GROUND
        del ours[index]


def take_all():
    for e in all_weapons():
        if on.int:
            take(e, False)
        if e.movetype == NOCLIP and body_of(e):
            ours[e.index] = e, e.origin


@mod.hook("cvar_changed", phase="post")
def switched(ev):
    if ev.cvar != "weapon_physics":
        return
    if on.int:
        take_all()
        return
    for e in all_weapons():
        body = body_of(e)
        if body:
            physics.release(body)


@mod.hook("rewound", phase="post")
def rewound(ev):
    """`physics` has its bodies of that time again. What fell without one then gets one."""
    tasks.next_frame(take_all)


# Those that lie there when the plugin is loaded.
tasks.next_frame(take_all)
