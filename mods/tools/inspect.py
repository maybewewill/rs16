# What is that? Look at a thing: /inspect
# How long do the plugins take? /inspect hooks
# SPDX-License-Identifier: GPL-3.0-or-later

import math

from cs16 import mod, vfx, HookAction


@mod.info(
    id="inspect",
    name="Inspector",
    version="1.0.0",
    author="cs16-rs",
    description="Describes what an admin looks at (/inspect) and measures the plugins (/inspect hooks)",
    permissions=["entities", "traces", "messages", "commands", "timers", "admins",
                 "vfx"],
)
def _meta():
    pass


ACCESS = "l"  # the admin flag that is needed
RANGE = 16384  # further than any map goes
STEP = 0.2  # seconds between two looks

watching = {}  # slot -> "things" or "hooks"
found = {}  # slot -> the line for the console, and the one that is there already


@mod.chat_command("/inspect")
def cmd_inspect(player, args):
    if not player.has_flag(ACCESS):
        player.chat("/inspect is for admins.")
        return HookAction.SUPERCEDE
    wanted = "hooks" if "hooks" in args else "things"
    if watching.get(player.slot) == wanted:
        forget(player.slot)
        player.chat("Inspector off.")
    else:
        watching[player.slot] = wanted
        player.chat("Inspector on. /inspect hooks measures the plugins; the same command again: off.")
    return HookAction.SUPERCEDE


@mod.hook("client_disconnect", phase="post")
def left(ev):
    forget(ev.slot)


def forget(slot):
    watching.pop(slot, None)
    found.pop(slot, None)


@mod.timer(STEP)
def look():
    for slot, wanted in list(watching.items()):
        player = mod.player(slot)
        if player:
            show(player, times() if wanted == "hooks" else describe(player))


def show(player, lines):
    """At the right, where no menu is; long lines are cut to stay there."""
    text = "\n".join([line[:42] for line in lines])[:470]
    player.hud(text, x=0.6, y=0.36, channel=3, rgba=(120, 230, 255, 255), fadein=0, hold=STEP * 2,
               fadeout=0)


def write_down(player, line):
    """Writes the line into the player's console, once, when they look at the same thing twice."""
    before, written = found.get(player.slot, ("", ""))
    if line == before and line != written:
        player.print(line + "\n")
        written = line
    found[player.slot] = (line, written)


# --- What the player looks at ---


def describe(player):
    me = mod.entity(player.index)
    eye = add(me.origin, me.view_ofs)
    far = add(eye, forward(me.v_angle), RANGE)
    hit = mod.trace_line(eye, far, skip=player)
    if hit.fraction == 1:
        return ["nothing"]
    thing = hit.entity or mod.entity(0)
    if thing.index == 0:
        thing = lying_at(hit.end) or thing
    if thing.index:
        lines = describe_entity(thing)
        draw_box(player, thing.absmin, thing.absmax)
        write_down(player, line_for(thing))
    else:
        lines = ["the world"]
        beam(player, hit.end, add(hit.end, hit.normal, 24), (255, 200, 0, 255))
        write_down(player, "hit = mod.trace_line(%s, %s)" % (numbers(eye), numbers(far)))
    texture = mod.trace_texture(eye, far, hit.entity)
    if texture:
        lines += ["texture " + texture, "normal " + numbers(hit.normal)]
    lines.append("distance %.0f, at %s" % (distance(eye, hit.end), numbers(hit.end)))
    return lines


def lying_at(point):
    """A thing on the floor, such as a weapon: a line goes through it."""
    for thing in mod.entities_in_sphere(point, 32):
        if thing.model and thing.model[0] != "*" and not mod.player(thing.index - 1):
            return thing
    return None


def describe_entity(e):
    lines = ["%s %d" % (e.classname, e.index)]
    player = mod.player(e.index - 1)
    if player:
        lines.append("%s, %d hp, %d armor" % (player.name, player.health, player.armor))
    elif e.health:
        lines.append("health %.0f" % e.health)
    if e.model:
        lines.append("model " + e.model)
    size = add(e.maxs, e.mins, -1)
    lines.append("size %.0f x %.0f x %.0f" % (size[0], size[1], size[2]))
    if e.owner:
        lines.append("owner #%d %s" % (e.owner.index, e.owner.netname or e.owner.classname))
    if not player:
        lines.append("made by " + (e.maker() or "the map or the game"))
    for key in ("targetname", "target", "message", "spawnflags"):
        value = getattr(e, key)
        if value:
            lines.append("%s = %s" % (key, value))
    return lines


def line_for(e):
    """A line of Python that finds the entity again, also after a restart of the map."""
    if mod.player(e.index - 1):
        return "p = [p for p in mod.players() if p.name == %r][0]" % e.netname
    for key, value in (("targetname", e.targetname), ("model", e.model)):
        if value and (key == "targetname" or value[0] == "*"):
            return "e = [e for e in mod.entities(%r) if e.%s == %r][0]" % (e.classname, key, value)
    return "e = mod.entities_in_sphere(%s, 8, %r)[0]" % (numbers(e.origin), e.classname)


def beam(player, start, end, color):
    vfx.laser_beam(start, end, color, life=3, width=6, slot=player)


def draw_box(player, low, high):
    """The 12 edges, for this player alone."""
    for axis in range(3):
        a, b = (axis + 1) % 3, (axis + 2) % 3
        for side_a in (low[a], high[a]):
            for side_b in (low[b], high[b]):
                start = [0, 0, 0]
                start[axis], start[a], start[b] = low[axis], side_a, side_b
                end = list(start)
                end[axis] = high[axis]
                beam(player, start, end, (0, 255, 120, 255))


# --- How long the plugins take ---


def times():
    calls = mod.call_times()
    if calls is None:
        return ["measuring..."]
    total = {}
    for call in calls:
        total[call.plugin] = total.get(call.plugin, 0) + call.ms
    lines = ["PLUGINS, ms per frame"]
    for name in sorted(total, key=lambda name: -total[name])[:5]:
        lines.append("%.3f  %s" % (total[name], name))
    lines.append("LAST SECOND, calls and the longest in ms")
    for call in calls[:8]:
        lines.append("%s %s  %d, %.2f" % (call.plugin, call.what, call.calls, call.worst))
    return lines


# --- Vectors ---


def add(a, b, times=1):
    return (a[0] + b[0] * times, a[1] + b[1] * times, a[2] + b[2] * times)


def distance(a, b):
    x, y, z = add(a, b, -1)
    return math.sqrt(x * x + y * y + z * z)


def forward(angles):
    pitch, yaw = math.radians(angles[0]), math.radians(angles[1])
    return (math.cos(pitch) * math.cos(yaw), math.cos(pitch) * math.sin(yaw), -math.sin(pitch))


def numbers(v):
    short = [round(x, 1) for x in v]
    return "(%s)" % ", ".join([str(int(x) if x == int(x) else x) for x in short])
