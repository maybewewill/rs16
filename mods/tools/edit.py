# Put named places on the map while you play: /edit
#
#   /edit             the menu; what you look at is where things go
#   /edit kz_start    the name of the next places, or of the one you carry
#   /edit note TEXT   what the place you look at is for
#
# They are kept in configs/places/<map>.toml, and any plugin reads them: mod.places("kz_start")
# SPDX-License-Identifier: GPL-3.0-or-later

import math

from cs16 import mod, vfx, Color, HookAction, Hud, Menu


@mod.info(
    id="edit",
    name="Editor of places",
    version="1.0.0",
    author="ReStrike",
    description="Boxes, points, spawns and models on the map, made with a menu and the crosshair (/edit)",
    permissions=["entities", "traces", "messages", "commands", "timers", "menus", "files", "admins",
                 "vfx", "cvars"],
)
def _meta():
    pass


access = mod.register_cvar("edit_flag", "l", "the admin flag that /edit needs")
# Right of the menu, above the crosshair. The server finds a free place among the texts of the client.
screen = Hud("places", x=0.36, y=0.15, priority=10)
GRID = 8  # places stand on lines this far apart
RANGE = 16384  # further than any map goes
DROP = 128  # so far below a spot on a wall the floor is looked for
NEAR = 2048  # places further away are not drawn
# Files that every player has. Another one: /edit models/name.mdl
MODELS = ["models/w_c4.mdl", "models/w_backpack.mdl", "models/w_kevlar.mdl",
          "models/w_thighpack.mdl", "models/w_ak47.mdl", "models/w_hegrenade.mdl"]
COLORS = {"box": (0, 255, 120, 255), "point": (255, 220, 0, 255), "model": (255, 120, 0, 255),
          "": (200, 200, 200, 255), "t": (255, 60, 40, 255), "ct": (70, 130, 255, 255)}
WHITE = (255, 255, 255, 255)


class Editor:
    """What one admin is doing."""

    def __init__(self):
        self.name = "place"  # of new places
        self.model = MODELS[0]
        self.held = None  # the number of the place that follows the crosshair
        self.aim = None  # the place under the crosshair
        self.corner = None  # the first corner of a new box
        self.height = 96
        self.spot = (0, 0, 0)  # where the player looks
        self.menu = None
        self.shown = None  # the lines of the menu on the screen
        self.steps = 0


editors = {}  # slot -> Editor
bodies = {}  # the number of a place of the kind "model" -> the entity that shows it
known = {"revision": None, "count": 0}  # of the places, when show_models has looked at them


@mod.chat_command("/edit")
def cmd_edit(player, args):
    if not player.has_flag(access.value):
        player.chat("/edit is for admins.")
        return HookAction.SUPERCEDE
    e = editors.setdefault(player.slot, Editor())
    e.shown = None
    word = args.strip()
    if word == "note" or word.startswith("note "):  # without a text the note is gone
        if e.aim:
            attempt(player, lambda: mod.note_place(e.aim.id, word[4:].strip()))
        else:
            player.chat("Look at the place that the note is for.")
    elif word.endswith(".mdl") or word.endswith(".spr"):
        e.model = word
    elif word:
        e.name = word
        if e.held:
            attempt(player, lambda: change(place(e.held), name=word))
    return HookAction.SUPERCEDE


@mod.hook("client_disconnect", phase="post")
def left(ev):
    editors.pop(ev.slot, None)


@mod.hook("server_activate", phase="post")
def new_map(ev):
    bodies.clear()
    known["revision"] = None
    editors.clear()
    show_models()


@mod.timer(0.1, repeat=False)
def loaded():
    # This plugin was loaded anew: the models that it had made before are still there.
    for thing in mod.entities("info_target"):
        if thing.maker() == mod.id:
            thing.remove()
    bodies.clear()
    known["revision"] = None
    show_models()


@mod.timer(0.1)
def tick():
    if editors:
        show_models()
    for slot, e in list(editors.items()):
        player = mod.player(slot)
        if player:
            step(player, e)


def step(player, e):
    me = mod.entity(player.index)
    eye, view = add(me.origin, me.view_ofs), forward(me.v_angle)
    e.spot = look(player, eye, view)
    held = mod.place(e.held) if e.held else None
    if held:
        held = move(held, e.spot)
    else:
        e.held = None
    e.aim = held or (None if e.corner else mod.place_in_view(player))
    if e.corner:
        low, high = new_box(e)
        for start, end in edges(low, high):
            beam(player, start, end, WHITE, 2)
    if e.aim:
        draw(player, e.aim, WHITE, 2)
    if e.steps % 10 == 0:
        # A client shows 128 beams at most, so only what is near.
        for p in mod.places_near(eye, 7, NEAR):
            draw(player, p, COLORS[p.team if p.kind == "spawn" else p.kind], 11)
    if e.steps % 2 == 0:
        screen.show(player, "\n".join([line[:40] for line in describe(e)]), seconds=0.4)
    e.steps += 1
    show_menu(player, e)


def describe(e):
    lines = ["%d places%s" % (known["count"], ", not saved" if mod.unsaved_places() else "")]
    lines.append("next name: %s (/edit NAME)" % e.name)
    if e.corner:
        low, high = new_box(e)
        lines.append("%d x %d x %d" % add(high, low, -1))
    elif e.aim:
        lines.append("%s %s" % (e.aim.kind, e.aim.name))
        if e.aim.kind == "box":
            lines.append("%d x %d x %d" % add(e.aim.max, e.aim.min, -1))
        else:
            lines.append("yaw %d %s" % (e.aim.yaw, file_or_team(e.aim)))
        if e.aim.note:
            lines.append(e.aim.note)
    lines.append("at %d %d %d" % e.spot)
    return lines


# --- The menu ---


def lines_of_menu(e):
    if e.corner:
        return [("The other corner is here", "box"), ("Higher", "higher"), ("Lower", "lower"),
                ("Cancel", "cancel")]
    if e.held:
        lines = [("Put it down", "drop")]
        if e.aim.kind == "box":
            lines += [("Higher", "higher"), ("Lower", "lower")]
        else:
            lines += [("Turn left", "left"), ("Turn right", "right")]
        if e.aim.kind == "spawn":
            lines.append(("Team: " + (e.aim.team or "both"), "team"))
        if e.aim.kind == "model":
            lines.append(("Another model", "model"))
        return lines + [("Delete", "delete")]
    lines = [("New box", "corner"), ("New point", "new point"), ("New spawn", "new spawn"),
             ("New model", "new model")]
    if e.aim:
        name = e.aim.name[:16]
        lines += [("Move " + name, "hold"), ("Delete " + name, "delete")]
    else:
        lines += [("Move: look at a place", ""), ("Delete", "")]
    return lines + [("Save", "save")]


def show_menu(player, e):
    lines = lines_of_menu(e)
    if lines == e.shown:
        return
    if e.menu:
        e.menu.destroy()
    e.shown = lines
    e.menu = Menu("Places of " + mod.map_name, callback=pick)
    for text, word in lines:
        e.menu.add_item(text, word, word != "")
    e.menu.show(player)


def pick(player, word):
    e = editors.get(player.slot)
    if e is None:
        return
    if word == "":  # 0: the end
        editors.pop(player.slot)
        screen.clear(player)
        if mod.unsaved_places():
            player.chat("The places are not saved yet: /edit, then 7.")
        return
    e.shown = None  # a menu closes when a key is pressed
    e.steps = 0  # the change is seen at once
    attempt(player, lambda: act(player, e, word))


def act(player, e, word):
    if word == "corner":
        e.corner = e.spot
    elif word == "cancel":
        e.corner = None
    elif word == "box":
        low, high = new_box(e)
        if low[0] == high[0] or low[1] == high[1]:
            player.chat("The box has no size yet: look at the place of its other corner.")
            return
        mod.add_place("box", e.name, low, high)
        e.corner = None
    elif word.startswith("new "):
        kind = word[4:]
        yaw = round(mod.entity(player.index).v_angle[1] / 15) * 15
        e.held = mod.add_place(kind, e.name, e.spot, yaw=yaw, what=e.model if kind == "model" else "")
    elif word == "save":
        player.chat(f"Saved: {Color.GREEN}{mod.save_places()}")
    elif word == "drop":
        e.held = None
    elif e.corner:
        e.height = max(GRID, e.height + (16 if word == "higher" else -16))
    elif not e.aim:
        player.chat("Look at the place that you mean.")
    elif word == "hold":
        e.held = e.aim.id
    elif word == "delete":
        mod.remove_place(e.aim.id)
        e.held = None
    elif word in ("left", "right"):
        turned = e.aim.yaw + (15 if word == "left" else -15)
        change(e.aim, yaw=(turned + 180) % 360 - 180)
    elif word in ("higher", "lower"):
        x, y, top = e.aim.max
        top += 16 if word == "higher" else -16
        change(e.aim, to=(x, y, max(top, e.aim.min[2] + GRID)))
    elif word == "team":
        change(e.aim, what={"": "t", "t": "ct", "ct": ""}[e.aim.team])
    elif word == "model":
        at = MODELS.index(e.aim.model) + 1 if e.aim.model in MODELS else 0
        e.model = MODELS[at % len(MODELS)]
        change(e.aim, what=e.model)


def attempt(player, action):
    """The server refuses a wrong name or a file it cannot write, and says why."""
    try:
        action()
    except ValueError as why:
        player.chat(str(why))


# --- Places ---


def place(number):
    p = mod.place(number)
    if not p:
        raise ValueError("Somebody else has deleted this place.")
    return p


def file_or_team(p):
    return p.team if p.kind == "spawn" else p.model if p.kind == "model" else ""


def change(p, name=None, at=None, to=None, yaw=None, what=None):
    """Changes some values of a place; the others stay."""
    if p.kind == "box":
        mod.change_place(p.id, "box", name or p.name, at or p.min, to or p.max)
        return
    mod.change_place(p.id, p.kind, name or p.name, at or p.at, yaw=p.yaw if yaw is None else yaw,
                     what=file_or_team(p) if what is None else what)


def move(p, spot):
    """Moves a place to the spot under the crosshair; the place as it is then."""
    if p.kind == "box":
        size = add(p.max, p.min, -1)
        low = (snap(spot[0] - size[0] / 2), snap(spot[1] - size[1] / 2), spot[2])
        if low != p.min:
            change(p, at=low, to=add(low, size))
    else:
        at = add(spot, (0, 0, 36)) if p.kind == "spawn" else spot
        if at != p.at:
            change(p, at=at)
    return place(p.id)


def new_box(e):
    low = [min(e.corner[i], e.spot[i]) for i in range(3)]
    high = [max(e.corner[i], e.spot[i]) for i in range(3)]
    high[2] += e.height
    return tuple(low), tuple(high)


def show_models():
    """Puts the places of the kind `model` into the world, and moves them along."""
    if mod.places_revision() == known["revision"]:
        return
    known["revision"], known["count"] = mod.places_revision(), len(mod.places())
    wanted = {p.id: p for p in mod.places(kind="model")}
    for number in list(bodies):
        if number not in wanted:
            bodies.pop(number).remove()
    for number, p in wanted.items():
        if number not in bodies:
            bodies[number] = mod.create_entity("info_target")
        body = bodies[number]
        body.origin, body.angles = p.at, (0, p.yaw, 0)
        if body.model != p.model:
            try:
                body.model = p.model
            except ValueError:
                pass  # the players do not have it yet: from the next start of the map on


# --- What the player looks at ---


def look(player, eye, view):
    hit = mod.trace_line(eye, add(eye, view, RANGE), skip=player)
    end = hit.end
    if hit.normal[2] < 0.7:
        # A wall: in front of it, on the floor if that is near.
        end = add(end, hit.normal, 17)
        floor = mod.trace_line(end, add(end, (0, 0, -DROP)), skip=player)
        end = floor.end if floor.fraction < 1 else end
    return (snap(end[0]), snap(end[1]), round(end[2]))


def snap(x):
    return round(x / GRID) * GRID


# --- Beams, for this player alone ---


def beam(player, start, end, color, life):
    vfx.laser_beam(start, end, color, life=life, width=8, slot=player)


def draw(player, p, color, life):
    if p.kind == "box":
        lines = edges(p.min, p.max)
    else:
        foot = add(p.at, (0, 0, -36)) if p.kind == "spawn" else p.at
        top = add(foot, (0, 0, 72 if p.kind == "spawn" else 40))
        chest = add(foot, (0, 0, 32))
        lines = [(foot, top), (chest, add(chest, forward((0, p.yaw, 0)), 32))]
    for start, end in lines:
        beam(player, start, end, color, life)


def edges(low, high):
    lines = []
    for axis in range(3):
        a, b = (axis + 1) % 3, (axis + 2) % 3
        for side_a in (low[a], high[a]):
            for side_b in (low[b], high[b]):
                start = [0, 0, 0]
                start[axis], start[a], start[b] = low[axis], side_a, side_b
                end = list(start)
                end[axis] = high[axis]
                lines.append((start, end))
    return lines


# --- Vectors ---


def add(a, b, times=1):
    return (a[0] + b[0] * times, a[1] + b[1] * times, a[2] + b[2] * times)


def forward(angles):
    pitch, yaw = math.radians(angles[0]), math.radians(angles[1])
    return (math.cos(pitch) * math.cos(yaw), math.cos(pitch) * math.sin(yaw), -math.sin(pitch))
