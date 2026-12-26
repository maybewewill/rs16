# Crates, barrels and dominoes that fall and fly, to play with. Needs the plugin `physics`.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /crate [kind]       one thing where you look: crate, crate_small, crate_big, barrel, plank, domino
#   /tower [count]      a tower, four crates in each layer
#   /pyramid [rows]     a wall that gets narrower
#   /dominoes [count]   a row that ends in a curve; push or shoot the first one
#   /boom               a blast where you look
#   /clear              takes everything away
#
# For admins with the flag of `crates_access`; an empty flag is for everybody.

import math
from cs16 import mod, HookAction, Plugin

physics = Plugin("physics")
ROOM = 40
STEP = 18
HEIGHT = {"crate": 32, "crate_small": 20, "crate_big": 52, "barrel": 40, "plank": 6, "domino": 64}


@mod.info(id="crates", version="1.0.0", permissions=["entities", "rpc", "traces", "messages", "commands", "admins", "cvars", "vfx"])
def _meta():
    pass


access = mod.register_cvar("crates_access", "l", "Admin flag for /crate, /tower and the others; empty: everybody")


def ground(at):
    """The floor under a place, or the place itself."""
    x, y, z = at
    hit = mod.trace_line((x, y, z + 8), (x, y, z - 500), ignore=1)
    return hit.end if hit.fraction < 1 else at


def with_room(at):
    """The place, away from walls that are nearer than ROOM."""
    x, y, z = at
    for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
        end = (x + dx * ROOM, y + dy * ROOM, z + 20)
        back = ROOM * (1 - mod.trace_line((x, y, z + 20), end, ignore=1).fraction)
        x, y = x - dx * back, y - dy * back
    return x, y, z


def ahead(player):
    """Which way the player looks, along the floor."""
    yaw = math.radians(player.entity.v_angle[1])
    return math.cos(yaw), math.sin(yaw)


def build(player, made, wanted):
    if made < wanted:
        player.chat(f"{made} of {wanted}: there is no room for more (cvar physics_max)")


def command(*names):
    """A chat command for admins; its function gets the player, the floor where they look and a word."""

    def wrap(func):
        @mod.chat_command(*names)
        def run(player, args):
            if access.value and not player.has_flag(access.value):
                player.chat("This is for admins.")
                return HookAction.SUPERCEDE
            try:
                func(player, with_room(ground(player.aim_origin)), args.strip())
            except AttributeError:
                player.chat("The plugin `physics` is not there.")
            return HookAction.SUPERCEDE

        return func

    return wrap


def number(word, default, most):
    return max(1, min(int(word), most)) if word.isdigit() else default


@command("/crate")
def crate(player, at, word):
    kind = word or "crate"
    if kind not in HEIGHT:
        player.chat("Kinds: " + ", ".join(HEIGHT))
        return
    x, y, z = at
    build(player, 1 if physics.add(kind, (x, y, z + HEIGHT[kind] / 2 + 1), (0, player.entity.v_angle[1], 0)) else 0, 1)


@command("/tower")
def tower(player, at, word):
    x, y, z = at
    count = number(word, 60, 120)
    made = 0
    for n in range(count):
        # Four columns; every second layer is a little wider, so that one sees the crates.
        layer, corner = n // 4, n % 4
        side_x, side_y = corner % 2 * 2 - 1, corner // 2 * 2 - 1
        gap = 17 + layer % 2
        if physics.box((x + side_x * gap, y + side_y * gap, z + 16.1 + layer * 32.1), 32):
            made += 1
    build(player, made, count)


@command("/pyramid")
def pyramid(player, at, word):
    x, y, z = at
    dx, dy = ahead(player)
    rows = number(word, 6, 12)
    made = 0
    for row in range(rows):
        for n in range(rows - row):
            # To the side of where the player looks.
            off = (n - (rows - row - 1) / 2) * 33
            place = (x - dy * off, y + dx * off, z + 16.1 + row * 32.1)
            if physics.add("crate", place, (0, player.entity.v_angle[1], 0)):
                made += 1
    build(player, made, rows * (rows + 1) // 2)


@command("/dominoes")
def dominoes(player, at, word):
    x, y, z = at
    count = number(word, 40, 120)
    yaw = player.entity.v_angle[1] + 90
    made = 0
    for n in range(count):
        # What is more than a step higher than the one before gets none.
        floor = mod.trace_line((x, y, z + STEP), (x, y, z - 500), ignore=1)
        if floor.fraction < 1 and not floor.start_solid:
            z = floor.end[2]
            # Also on a slope they stand until something touches them.
            made += physics.add("domino", (x, y, z + 32.1), (0, yaw, 0), True) > 0
        # Straight on for a while, then around.
        if n > count // 3:
            yaw += 6
        x += math.cos(math.radians(yaw)) * 24
        y += math.sin(math.radians(yaw)) * 24
    build(player, made, count)


@command("/boom")
def boom(player, at, word):
    # Something as thick as a crate is stopped where a line slips between two of them.
    e = player.entity
    eyes = [a + b for a, b in zip(e.origin, e.view_ofs)]
    x, y, z = ground(mod.trace_hull(eyes, player.aim_origin, 3, 0, player).end)
    physics.explode((x, y, z + 10), 900, 350, player)
    mod.vfx.explosion((x, y, z + 30))


@command("/clear")
def clear(player, at, word):
    physics.clear()
