# The gravity gun: pulls crates, grenades and dropped weapons to you, carries and throws them.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /gravity        takes the gun, or puts it away
#   right button    held: pulls what you look at and carries it; let go: it falls
#   left button     throws what you carry; without anything, it kicks what is before you
#
# Crates and barrels are bodies of the plugin `physics`; with `weapon_physics` the dropped weapons
# are, too. Without it the gun still takes grenades and weapons. For admins with the flag of
# `gravity_access`; an empty flag is for everybody.

import math
from cs16 import mod, Button, HookAction, Plugin

physics = Plugin("physics")

GUN = "models/v_gauss.mdl"
BEAM = "sprites/xbeam1.spr"
LOOSE = ("grenade", "weaponbox", "armoury_entity")
REACH = 700
FAR = 90  # how far before the eyes a thing is carried
THROW = 1300


@mod.info(id="gravity_gun", version="1.0.0",
          permissions=["entities", "weapons", "rpc", "traces", "messages", "raw_messages", "commands", "admins", "cvars", "sound"])
def _meta():
    pass


access = mod.register_cvar("gravity_access", "l", "Admin flag for /gravity; empty: everybody")
mod.precache_model(GUN)
mod.precache_model(BEAM)
for sound in ("weapons/gauss2.wav", "weapons/electro4.wav", "weapons/egon_off1.wav"):
    mod.precache_sound(sound)

guns = {}  # slot: what the gun of this player holds and was told
views = {}  # slot: what was in the hands under the gun, also when it is put away


class Gun:
    def __init__(self, player):
        self.weapon = player.active_weapon
        if player.entity.viewmodel != GUN:
            views[player.slot] = player.entity.viewmodel
        player.entity.viewmodel = GUN
        self.body = 0  # a crate, by its number in `physics`
        self.thing = None  # or an entity of the game
        self.buttons = player.entity.button
        self.beam_at = 0


def eyes(player):
    e = player.entity
    x, y, z = e.origin
    pitch, yaw = math.radians(e.v_angle[0]), math.radians(e.v_angle[1])
    flat = math.cos(pitch)
    return (x, y, z + e.view_ofs[2]), (flat * math.cos(yaw), flat * math.sin(yaw), -math.sin(pitch))


def along(start, way, far):
    return tuple(a + b * far for a, b in zip(start, way))


def loose_thing(eye, way, far):
    """The grenade or weapon nearest to the line of sight."""
    best, best_off = None, 40
    for name in LOOSE:
        for e in mod.entities(name):
            to = [a - b for a, b in zip(e.origin, eye)]
            ahead = sum(a * b for a, b in zip(to, way))
            if 0 < ahead < far:
                off = math.dist(to, [w * ahead for w in way])
                if off < best_off:
                    best, best_off = e, off
    return best


def aim(player):
    """A body or an entity before the eyes, and which way they look."""
    eye, way = eyes(player)
    end = mod.trace_line(eye, along(eye, way, REACH), 1).end
    thing = loose_thing(eye, way, math.dist(eye, end) + 20)
    body = 0
    try:
        body = physics.body(thing) if thing else physics.ray(eye, end)
        if body:
            thing = None  # `physics` moves it
    except AttributeError:
        pass
    return body, thing, way


def grab(player, gun):
    body, thing, _ = aim(player)
    if body and physics.grab(player, body, FAR):
        gun.body = body
    elif thing:
        gun.thing = thing
    else:
        return
    player.emit_sound("weapons/electro4.wav", 1, 0.8)


def let_go(player, gun, throw):
    way = eyes(player)[1]
    speed = tuple(w * THROW for w in way)
    if gun.body:
        physics.drop(player)
        if throw:
            physics.push(gun.body, speed, player)
    elif gun.thing and gun.thing.valid and throw:
        gun.thing.velocity = speed
    gun.body, gun.thing = 0, None
    player.emit_sound("weapons/gauss2.wav" if throw else "weapons/egon_off1.wav", 1, 0.8)


def kick(player):
    body, thing, way = aim(player)
    speed = tuple(w * THROW / 2 for w in way)
    if body:
        physics.push(body, speed, player)
    elif thing:
        thing.velocity = speed
    else:
        return
    player.emit_sound("weapons/gauss2.wav", 1, 0.8)


def carry(player, gun):
    """Something of the game flies to its place; a crate is moved by `physics` itself."""
    e = gun.thing
    if not e.valid:
        gun.thing = None
        return
    eye, way = eyes(player)
    want = along(eye, way, FAR)
    e.velocity = tuple(max(-900, min((w - o) * 12, 900)) for w, o in zip(want, e.origin))


def beam(player, index):
    # TE_BEAMENTS from the barrel of the gun to the thing: both ends move with them.
    ray = [8, player.index | 0x1000, index, BEAM, 0, 10, 2, 25, 6, 255, 150, 30, 200, 20]
    mod.send_message("temp_entity", ray, to=player.origin, reliable=False)


@mod.hook("start_frame", 0)
def frame(ev):
    for slot, gun in list(guns.items()):
        player = mod.player(slot)
        if player.alive:
            use(player, gun)
        else:
            put_away(player)


def use(player, gun):
    player.hold_fire(0.5)  # the weapon under it does not shoot
    if player.entity.viewmodel != GUN:
        if player.active_weapon == gun.weapon:
            put_away(player)  # another plugin put something into the hands
            return
        gun.weapon, views[player.slot] = player.active_weapon, player.entity.viewmodel
        player.entity.viewmodel = GUN
    buttons = player.entity.button
    new = buttons & ~gun.buttons
    if gun.body and physics.held(player) != gun.body:
        gun.body = 0  # it got stuck behind something or was taken away
    holds = gun.body or gun.thing
    if holds and new & Button.ATTACK:
        let_go(player, gun, True)
    elif holds and not buttons & Button.ATTACK2:
        let_go(player, gun, False)
    elif new & Button.ATTACK2:
        grab(player, gun)
    elif new & Button.ATTACK:
        kick(player)
    gun.buttons = buttons
    if gun.thing:
        carry(player, gun)
    index = physics.entity(gun.body) if gun.body else gun.thing.index if gun.thing else 0
    if index and mod.time >= gun.beam_at:
        gun.beam_at = mod.time + 0.1
        beam(player, index)


def put_away(player):
    gun = guns.pop(player.slot)
    if gun.body:
        physics.drop(player)
    if player.entity.viewmodel == GUN:
        player.entity.viewmodel = views[player.slot]
        player.hold_fire(0)


@mod.hook("client_disconnect", 0)
def leave(ev):
    gun = guns.pop(ev.slot, None)
    views.pop(ev.slot, None)
    if gun and gun.body:
        physics.drop(mod.player(ev.slot))


@mod.hook("server_deactivate", 0)
def map_end(ev):
    guns.clear()
    views.clear()


@mod.hook("rewound", phase="post")
def rewound(ev):
    """The game went back in time: who had the gun then has it again."""
    for player in mod.players():
        if player.slot in views and player.entity.viewmodel == GUN:
            guns[player.slot] = Gun(player)
        else:
            guns.pop(player.slot, None)


@mod.chat_command("/gravity")
def gravity(player, args):
    if access.value and not player.has_flag(access.value):
        player.chat("This is for admins.")
    elif player.slot in guns:
        put_away(player)
    elif player.alive:
        guns[player.slot] = Gun(player)
        player.center_print("Right button: take. Left button: throw.")
    return HookAction.SUPERCEDE
