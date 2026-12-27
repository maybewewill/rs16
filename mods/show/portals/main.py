# Portals: two holes in the walls; what goes into one comes out of the other.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /portal         takes the gun, or puts it away
#   left button     the blue portal where you look
#   right button    the orange one
#
# Players, bots, bullets, grenades, dropped weapons and the crates of `physics` go through and keep
# their speed. For admins with the flag of `portals_access`; an empty flag is for everybody.

import math
from cs16 import mod, Button, HookAction, Plugin

physics = Plugin("physics")

GUN = "models/v_egon.mdl"
BEAM = "sprites/xbeam1.spr"
SHOT, PASS, NO = "debris/beamstart8.wav", "ambience/port_suckout1.wav", "debris/zap4.wav"
KINDS = {  # model, colour
    "blue": ("models/portals/portal_blue.mdl", (30, 130, 255)),
    "orange": ("models/portals/portal_orange.mdl", (255, 130, 20)),
}
SIDE = 40  # half as wide as a portal
STEP = 8  # a wall is looked at every so many units
SKY = -6
STANDING, DUCKED = 1, 3  # hulls of a player
ON_GROUND = 512
FALL = 32
AXES = (1, 0, 0), (0, 1, 0), (0, 0, 1)


@mod.info(id="portals", version="1.0.0")
def _meta():
    pass


access = mod.register_cvar("portals_access", "l", "Admin flag for /portal; empty: everybody")
for file in (GUN, BEAM, *(model for model, _ in KINDS.values())):
    mod.precache_model(file)
for sound in (SHOT, PASS, NO):
    mod.precache_sound(sound)

portals = {}  # (slot, colour): Portal
guns = {}  # slot: Gun
views = {}  # slot: what was in the hands under the gun, also when it is put away
seen = {}  # what was near a portal: its speed one frame ago
rest = {}  # what came out of a portal: that portal, and when


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def along(start, *ways):
    """A place, and from there so far in each direction."""
    x, y, z = start
    for way, far in ways:
        x, y, z = x + way[0] * far, y + way[1] * far, z + way[2] * far
    return (x, y, z)


def between(a, b):
    return (b[0] - a[0], b[1] - a[1], b[2] - a[2])


def look(pitch, yaw):
    pitch, yaw = math.radians(pitch), math.radians(yaw)
    return (math.cos(pitch) * math.cos(yaw), math.cos(pitch) * math.sin(yaw), -math.sin(pitch))


def angles(ahead, up):
    """The angles of an entity that looks this way."""
    if abs(ahead[2]) > 0.999:
        turn = math.atan2(-up[1] * ahead[2], -up[0] * ahead[2])
        return (math.copysign(90, ahead[2]), math.degrees(turn), 0)
    left = cross(up, ahead)
    return (
        math.degrees(math.asin(ahead[2])),
        math.degrees(math.atan2(ahead[1], ahead[0])),
        math.degrees(math.atan2(left[2], up[2])),
    )


class Portal:
    def __init__(self, at, out, up, colour):
        self.at, self.out, self.up = at, out, up
        self.left = cross(up, out)
        self.model, self.rgb = KINDS[colour]
        self.light_at = 0
        e = self.entity = mod.create_entity("info_target")
        e.tie()
        e.classname, e.model = "portal", self.model
        e.movetype = 8  # turns, and nothing stops it
        e.origin, e.angles = along(at, (out, 0.5)), angles(out, up)
        e.avelocity = (0, 0, 120)

    def gap(self, place):
        return dot(between(self.at, place), self.out)

    def off(self, place):
        """How far from the middle, along the wall."""
        way = between(self.at, place)
        return math.hypot(dot(way, self.up), dot(way, self.left))

    def shine(self):
        if mod.time >= self.light_at:
            self.light_at = mod.time + 0.9
            mod.vfx.aura_light(along(self.at, (self.out, 24)), 14, self.rgb, 10, 0)

    def remove(self):
        if self.entity.valid:
            self.entity.remove()


def turned(way, a, b):
    """A direction that goes into `a`, as it comes out of `b`."""
    return along((0, 0, 0), (b.out, -dot(way, a.out)), (b.up, dot(way, a.up)), (b.left, -dot(way, a.left)))


def ways():
    """Each portal that is open, with its other end."""
    found = []
    for (slot, colour), a in portals.items():
        b = portals.get((slot, "orange" if colour == "blue" else "blue"))
        if b:
            found.append((a, b))
    return found


# Through a portal.


def pass_all(a, b):
    """Sends on what goes into `a`."""
    for e in mod.entities_in_sphere(a.at, 110):
        if e.index == 0 or e.solid == 4 or e.movetype in (0, 12):
            continue  # the world, doors and things that hang on others
        body = body_of(e)
        if e.movetype == 8 and not body:
            continue  # spectators and the portals themselves
        speed, now = e.velocity, mod.time
        before = seen.get(e.index)
        seen[e.index] = (speed, now)
        came_from, since = rest.get(e.index, (None, -1))
        # A crate moves with the next step of `physics`, and until then one still sees it here.
        if now - since < (0.4 if came_from is a else 0.05 if body else 0):
            continue
        # A wall takes the speed away at once, so the one before counts, too.
        if before and now - before[1] < 0.1 and dot(before[0], a.out) < dot(speed, a.out):
            speed = before[0]
        mins, maxs = e.mins, e.maxs
        middle = tuple(o + (p + q) / 2 for o, p, q in zip(e.origin, mins, maxs))
        half = tuple((q - p) / 2 for p, q in zip(mins, maxs))
        if body and half == (0, 0, 0):
            half = tuple(physics.reach(body, axis) for axis in AXES)  # a dropped weapon
        gap = a.gap(middle) - reach(half, a.out)
        into = -dot(speed, a.out)
        if a.out[2] > 0.7 or walks_into(e, a):
            into = max(into, 30)
        if into > 20 and -20 < gap < 1 + into * 0.03 and a.off(middle) < SIDE - 6:
            send(e, body, middle, half, speed, a, b)


def body_of(e):
    """The number of a crate or a weapon that `physics` moves; 0 for everything else."""
    if e.index <= 32 or e.movetype != 8:
        return 0
    try:
        return physics.body(e.index)
    except AttributeError:
        return 0


def reach(half, way):
    """How far a box goes from its middle in a direction."""
    return sum(h * abs(w) for h, w in zip(half, way))


def player_of(e):
    return mod.player(e.index - 1) if 1 <= e.index <= 32 else None


def walks_into(e, a):
    """A wall holds who walks against it, so their speed says nothing."""
    player = player_of(e)
    return player and player.entity.button & Button.FORWARD and dot(look(0, e.v_angle[1]), a.out) < -0.5


def send(e, body, middle, half, speed, a, b):
    way = turned(between(a.at, middle), a, b)
    # Players stay upright, and crates turn with the way.
    old = a if body else b
    # As far from the middle of the hole as before, but with the whole box in it.
    side = []
    for axis, was in ((b.up, old.up), (b.left, old.left)):
        room = max(SIDE - reach(half, was), 0)
        side.append((axis, max(-room, min(dot(way, axis), room))))
    to = along(b.at, (b.out, reach(half, old.out) + 1), *side)
    speed = turned(speed, a, b)
    # Out of a floor with a hop, or it would fall in again.
    more = max(0, (230 if b.out[2] > 0.7 else 80) - dot(speed, b.out))
    speed = along(speed, (b.out, more))
    player = player_of(e)
    if player:
        if not send_player(player, e, to, speed, a, b):
            return
    elif body:
        back = along((0, 0, 0), (a.out, -1))
        shift = between(along(b.at, (way, 1)), to)
        physics.through(body, a.at, angles(back, a.up), along(b.at, (shift, 1)), angles(b.out, b.up))
        physics.push(body, along((0, 0, 0), (b.out, more)))
    else:
        e.origin = along(e.origin, (between(middle, to), 1))
        e.velocity = speed
        e.flags &= ~ON_GROUND
    rest[e.index] = (b, mod.time)
    seen.pop(e.index, None)
    for portal in (a, b):
        mod.emit_sound(portal.entity, PASS, 3, 0.7)


def send_player(player, e, hole, speed, a, b):
    hull = DUCKED if e.maxs[2] - e.mins[2] < 50 else STANDING
    for far, rise in ((0, 0), (0, 10), (0, 19), (10, 0), (10, 19), (40, 0), (40, 19)):
        to = along(hole, (b.out, far), ((0, 0, 1), rise))
        if not mod.trace_hull(to, to, hull, 0, player).start_solid:
            break
    else:
        return False  # somebody stands there
    e.origin, e.velocity = to, speed
    e.flags &= ~ON_GROUND
    pitch, yaw = e.v_angle[0], e.v_angle[1]
    way = turned(look(pitch, yaw), a, b)
    new_yaw = math.degrees(math.atan2(way[1], way[0]))
    new_pitch = -math.degrees(math.asin(max(-1, min(way[2], 1))))
    if player.is_bot or abs(new_pitch - pitch) > 1:
        e.v_angle = e.angles = (new_pitch, new_yaw, 0)
        e.fixangle = 1
    else:
        # Only adds the turn: what the mouse did on the way to the player is not lost.
        e.avelocity = (0, new_yaw - yaw, 0)
        e.fixangle = 2
    return True


@mod.hook("bullet", 0)
def bullet(ev):
    for a, b in ways():
        way = between(ev.start, ev.end)
        if abs(a.gap(ev.end)) < 3 and a.off(ev.end) < SIDE and dot(way, a.out) < 0:
            there = turned(between(a.at, ev.end), a, b)
            mod.redirect_bullet(along(b.at, (there, 1), (b.out, 2)), turned(way, a, b))
            return


@mod.hook("player_take_damage", 0)
def fall(ev):
    """Who falls into a portal does not hit the floor."""
    at = ev.victim.origin
    if ev.damage_bits & FALL:
        for a, _ in ways():
            if a.out[2] > 0.7 and a.off(at) < SIDE and abs(a.gap(at)) < 60:
                return HookAction.SUPERCEDE


# Making one.


def room_on(wall, out, up, mine):
    """The place next to `wall` where a portal fits on something flat, or why there is none."""
    left = cross(up, out)
    # Lines into the wall, all at once; each that does not meet it as it should is a place to
    # keep away from.
    grid = [(i * STEP, j * STEP) for i in range(-11, 12) for j in range(-11, 12)]
    spots = [along(wall, (up, i), (left, j)) for i, j in grid]
    hits = mod.trace_lines([(along(p, (out, 8)), along(p, (out, -1))) for p in spots], 1)
    bad = [at for at, p, hit in zip(grid, spots, hits)
           if hit.start_solid or hit.fraction == 1 or dot(hit.normal, out) < 0.999 or math.dist(hit.end, p) > 0.6]
    for other in portals.values():
        if other is not mine and abs(other.gap(wall)) < 8 and dot(other.out, out) > 0.9:
            way = between(wall, other.at)
            middle = (dot(way, up), dot(way, left))
            bad += [(middle[0] + math.cos(n) * SIDE, middle[1] + math.sin(n) * SIDE) for n in range(7)] + [middle]
    x = y = 0
    for _ in range(12):
        near = min(bad, key=lambda p: (p[0] - x) ** 2 + (p[1] - y) ** 2, default=None)
        far = math.dist(near, (x, y)) if near else SIDE
        if far >= SIDE:
            break
        # Away from the nearest of them.
        push = (SIDE + 1 - far) / max(far, 0.1)
        x, y = x + (x - near[0]) * push, y + (y - near[1]) * push
    else:
        return None, "This wall is too small for a portal."
    if math.hypot(x, y) > 60:
        return None, "This wall is too small for a portal."
    at = along(wall, (up, x), (left, y))
    before = along(at, (out, 17 * (abs(out[0]) + abs(out[1])) + 19 * abs(out[2])))
    if mod.trace_hull(before, before, DUCKED, 1).start_solid:
        return None, "There is no room before this wall."
    return at, None


def shoot(player, colour):
    e = player.entity
    eye, way = along(e.origin, ((0, 0, 1), e.view_ofs[2])), look(e.v_angle[0], e.v_angle[1])
    hit = mod.trace_line(eye, along(eye, (way, 8000)), 1, player)
    if hit.fraction < 1:
        # TE_BEAMENTPOINT: from the gun to where it hits.
        ray = [1, player.index | 0x1000, hit.end, BEAM, 0, 10, 2, 20, 3, *KINDS[colour][1], 220, 30]
        mod.send_message("temp_entity", ray, to=hit.end, reliable=False)
    at, why = None, "There is no wall."
    if hit.entity and hit.entity.index and hit.entity.classname != "func_wall":
        why = "A portal does not hold on what can move."
    elif hit.fraction < 1 and mod.contents_at([along(hit.end, (hit.normal, -2))])[0] != SKY:
        out = hit.normal
        # What is up for the portal; on floors and ceilings it is where the player looks.
        up = (0, 0, 1) if abs(out[2]) < 0.7 else look(0, e.v_angle[1])
        up = along(up, (out, -dot(up, out)))
        up = tuple(c / math.hypot(*up) for c in up)
        at, why = room_on(hit.end, out, up, portals.get((player.slot, colour)))
    if at is None:
        player.center_print(why)
        player.emit_sound(NO, 1, 0.5)
        return
    close(player.slot, colour)
    portals[player.slot, colour] = Portal(at, out, up, colour)
    player.emit_sound(SHOT, 1, 0.8)


def close(slot, colour):
    portal = portals.pop((slot, colour), None)
    if portal:
        portal.remove()


# The gun.


class Gun:
    def __init__(self, player):
        self.weapon = player.active_weapon
        self.buttons = player.entity.button
        if player.entity.viewmodel != GUN:
            views[player.slot] = player.entity.viewmodel
        player.entity.viewmodel = GUN


@mod.hook("start_frame", 0)
def frame(ev):
    for slot, gun in list(guns.items()):
        player = mod.player(slot)
        if player.active and player.alive:
            use(player, gun)
        else:
            put_away(player)
    for portal in portals.values():
        portal.shine()
    for a, b in ways():
        pass_all(a, b)


def use(player, gun):
    e = player.entity
    if e.viewmodel != GUN:
        if player.active_weapon == gun.weapon:
            del guns[player.slot]  # another plugin put something into the hands
            return
        gun.weapon, views[player.slot] = player.active_weapon, e.viewmodel
        e.viewmodel = GUN
    player.hold_fire(0.5)  # the weapon under it does not shoot
    new, gun.buttons = player.entity.button & ~gun.buttons, player.entity.button
    if new & Button.ATTACK:
        shoot(player, "blue")
    if new & Button.ATTACK2:
        shoot(player, "orange")


def put_away(player):
    del guns[player.slot]
    if player.active and player.entity.viewmodel == GUN:
        player.entity.viewmodel = views[player.slot]
        player.hold_fire(0)


@mod.chat_command("/portal")
def portal(player, args):
    if access.value and not player.has_flag(access.value):
        player.chat("This is for admins.")
    elif player.slot in guns:
        put_away(player)
    elif player.alive:
        guns[player.slot] = Gun(player)
        player.center_print("Left button: blue. Right button: orange.")
    return HookAction.SUPERCEDE


# Nothing stays behind.


@mod.hook("client_disconnect", 0)
def leave(ev):
    guns.pop(ev.slot, None)
    views.pop(ev.slot, None)
    for colour in KINDS:
        close(ev.slot, colour)


@mod.hook("round_start", 1)
def clear(ev):
    for slot, colour in list(portals):
        close(slot, colour)


@mod.hook("server_deactivate", 0)
def map_end(ev):
    for things in (portals, guns, views, seen, rest):
        things.clear()


@mod.hook("rewound", phase="post")
def rewound(ev):
    """The game went back in time. The portals stay; who had the gun then has it again."""
    seen.clear()
    rest.clear()
    for portal in portals.values():
        portal.light_at = 0
    for player in mod.players():
        if player.slot in views and player.entity.viewmodel == GUN:
            guns[player.slot] = Gun(player)
        else:
            guns.pop(player.slot, None)
