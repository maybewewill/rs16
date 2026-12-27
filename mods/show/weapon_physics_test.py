# The tests of weapon_physics.py in the empty room, beside the plugins of this folder that move things.
# cs-server --test-plugin mods/show/weapon_physics.py
# --with physics
# --with gravity_gun.py
# --with portals
# --with rewind.py
# SPDX-License-Identifier: GPL-3.0-or-later

import math
from cs16 import mod, Plugin, WeaponId

physics = Plugin("physics")
TOSS, NOCLIP, ON_GROUND = 6, 8, 512
WALL = 1536  # of the empty room


def boxes():
    return mod.entities("weaponbox")


def place(player, x, y, to=None, t=None):
    player.entity.origin = (x, y, 37)
    player.entity.velocity = (0, 0, 0)
    if to:
        t.look_at(player, to)
    t.wait(0.1)


def throw(t, player, gun="weapon_ak47"):
    """The player throws a gun that is new; the box."""
    before = {e.index for e in mod.entities("weaponbox") + mod.entities("weapon_shield")}
    player.give_item(gun)
    t.wait(0.3)
    t.command(player, gun)
    t.wait(0.3)
    t.command(player, "drop")
    t.wait(0.05)
    new = [e for e in mod.entities("weaponbox") + mod.entities("weapon_shield") if e.index not in before]
    assert len(new) == 1, f"{player.name} dropped {len(new)} things"
    return new[0]


def lies(e):
    return e.velocity == (0, 0, 0) and e.flags & ON_GROUND


def flat(e):
    """The guns of a server without model files lie on one of their two large sides."""
    pitch, _, roll = (math.radians(a) for a in e.angles)
    return abs(math.cos(pitch) * math.cos(roll)) > 0.99


def test_a_thrown_gun_tumbles_and_lies_flat(t):
    ann = t.player("Ann")
    place(ann, 0, 0, (900, 0, 37), t)
    gun = throw(t, ann)
    start, most = gun.origin, 0
    assert gun.movetype == NOCLIP and physics.body(gun) and not gun.flags & ON_GROUND
    for _ in range(100):
        t.wait(0.02)
        most = max(most, *(abs(a) for a in gun.avelocity))
        assert -1 < gun.origin[2] < 80
    assert most > 60, f"it turned with {most} degrees a second"
    t.wait_until(lambda: lies(gun) and physics.moving() == 0)
    assert flat(gun) and 0 < gun.origin[2] < 3, (gun.origin, gun.angles)
    assert 100 < math.dist(start[:2], gun.origin[:2]) < 400
    assert gun.classname == "weaponbox" and gun.solid == 1 and gun.box_weapon().id == WeaponId.AK47


def test_every_kind_comes_to_rest(t):
    ann = t.player("Ann")
    place(ann, 0, 0, (900, 0, 37), t)
    for name in ("usp", "glock18", "deagle", "elite", "m3", "xm1014", "mac10", "mp5navy", "p90", "galil", "m4a1",
                 "sg552", "scout", "awp", "g3sg1", "m249", "shield"):
        gun = throw(t, ann, f"weapon_{name}")
        assert physics.body(gun), name
        t.wait_until(lambda: lies(gun), seconds=8)
        assert -0.5 < gun.origin[2] < 7, (name, gun.origin, gun.angles)
        gun.remove()
        ann.strip_weapons()
        t.wait(0.1)


def test_somebody_else_picks_it_up_with_its_rounds(t):
    ann, bob = t.player("Ann"), t.player("Bob")
    place(ann, 0, 0, (900, 0, 37), t)
    place(bob, 0, 600, None, t)
    gun = throw(t, ann)
    clip = gun.box_weapon().clip
    t.wait_until(lambda: lies(gun))
    t.wait(1)
    x, y, _ = gun.origin
    place(bob, x - 100, y, (x + 500, y, 37), t)
    t.press(bob, "forward", 0.6)
    t.wait_until(lambda: bob.has_weapon(WeaponId.AK47))
    assert not boxes() and physics.count() == 0 and clip == 30
    t.command(bob, "weapon_ak47")
    t.wait(1)
    assert bob.active_weapon == WeaponId.AK47


def test_a_bot_picks_it_up(t):
    ann = t.player("Ann")
    place(ann, 0, 0, (900, 0, 37), t)
    gun = throw(t, ann)
    t.wait_until(lambda: lies(gun))
    bot = t.bot("ct")
    t.wait(1)
    bot.entity.origin = (gun.origin[0], gun.origin[1], 37)
    t.wait_until(lambda: bot.has_weapon(WeaponId.AK47))


def test_who_throws_it_at_a_wall_does_not_have_it_back_at_once(t):
    ann = t.player("Ann")
    for far, height in ((17, 60), (20, -300), (25, 60), (30, 60), (60, 60), (100, 60), (160, 60)):
        place(ann, WALL - far, 0, (WALL, 0, height), t)
        gun = throw(t, ann)
        while gun.valid and not gun.flags & ON_GROUND:
            assert not ann.has_weapon(WeaponId.AK47), f"{far} units from the wall, in the air"
            t.wait(0.01)
        place(ann, 0, 700, None, t)
        t.wait(3)
        if gun.valid:
            assert lies(gun) and gun.origin[0] < WALL and gun.origin[2] < 7, (far, gun.origin, gun.angles)
            gun.remove()
        ann.strip_weapons()
        t.wait(0.1)


def test_a_dead_player_loses_a_gun_that_tumbles(t):
    ann, bob = t.player("Ann"), t.player("Bob", team="t")
    ann.give_item("weapon_m4a1")
    t.wait(0.5)
    ann.slay()
    t.wait_until(boxes)
    t.wait(0.05)
    assert any(physics.body(e) for e in boxes())


def test_the_bomb_is_left_alone(t):
    ann = t.player("Ann", team="t")
    t.player("Bob")
    place(ann, 0, 0, (900, 0, 37), t)
    if not ann.has_weapon(WeaponId.C4):
        ann.give_item("weapon_c4")
        t.wait(0.2)
    t.command(ann, "weapon_c4")
    t.wait(0.3)
    t.command(ann, "drop")
    t.wait(0.1)
    bomb = [e for e in boxes() if e.box_weapon() and e.box_weapon().id == WeaponId.C4]
    assert len(bomb) == 1 and bomb[0].movetype == TOSS and physics.count() == 0


def test_no_more_than_the_limit_move(t):
    mod.set_cvar("weapon_physics_max", "2")
    everyone = [t.player(name) for name in ("Ann", "Bob", "Cid")]
    for n, player in enumerate(everyone):
        place(player, 0, n * 200, (900, n * 200, 37), t)
        player.give_item("weapon_ak47")
    t.wait(0.5)
    for player in everyone:
        t.command(player, "weapon_ak47")
    t.wait(0.5)
    for player in everyone:
        t.command(player, "drop")
    t.wait(0.1)
    assert sorted(e.movetype for e in boxes()) == [TOSS, NOCLIP, NOCLIP]


def test_a_new_round_takes_them_away(t):
    ann = t.player("Ann")
    t.player("Bob", team="t")
    gun = throw(t, ann)
    assert physics.count() == 1
    t.new_round()
    t.wait(0.5)
    assert not gun.valid and physics.count() == 0


def test_switched_off_they_fall_as_they_always_did(t):
    ann = t.player("Ann")
    place(ann, 0, 0, (900, 0, 37), t)
    first = throw(t, ann)
    mod.set_cvar("weapon_physics", "0")
    t.wait(1)
    assert first.movetype == TOSS and physics.count() == 0
    assert first.flags & ON_GROUND and first.angles[0] == first.angles[2] == 0 and first.origin[2] < 1
    second = throw(t, ann)
    assert second.movetype == TOSS and not physics.body(second)
    t.wait(1)
    mod.set_cvar("weapon_physics", "1")
    t.wait(0.2)
    assert physics.body(first) and physics.body(second)


def test_a_shot_and_a_grenade_push_them(t):
    ann = t.player("Ann")
    place(ann, 0, 0, (900, 0, 37), t)
    gun = throw(t, ann, "weapon_m4a1")
    t.wait_until(lambda: lies(gun) and physics.moving() == 0)
    before = gun.origin
    t.command(ann, "weapon_usp")
    t.wait(1)
    place(ann, before[0] - 80, before[1], (before[0], before[1], 1), t)
    t.press(ann, "attack")
    t.wait(1)
    after = gun.origin
    assert 60 < math.dist(before, after) < 300, (before, after)
    place(ann, after[0] - 400, after[1], after, t)
    ann.give_item("weapon_hegrenade")
    t.command(ann, "weapon_hegrenade")
    t.wait(1)
    t.press(ann, "attack")
    t.wait(4)
    assert math.dist(after, gun.origin) > 20 and lies(gun) and flat(gun), (after, gun.origin)


def test_who_runs_over_one_and_has_no_hand_free_kicks_it(t):
    ann = t.player("Ann")
    place(ann, 0, 0, (900, 0, 37), t)
    gun = throw(t, ann)
    t.wait_until(lambda: lies(gun) and physics.moving() == 0)
    before = gun.origin
    ann.give_item("weapon_m4a1")
    place(ann, before[0] - 150, before[1], (before[0] + 900, before[1], 37), t)
    t.press(ann, "forward", 1)
    t.wait(1)
    assert gun.valid and gun.origin[0] > before[0] + 10, (before, gun.origin)


def test_they_fall_as_always_when_physics_is_stopped(t):
    ann = t.player("Ann")
    place(ann, 0, 0, (900, 0, 37), t)
    gun = throw(t, ann)
    place(ann, 0, 700, None, t)
    t.console("mod_pause physics")
    t.wait(2)
    assert gun.movetype == TOSS and gun.flags & ON_GROUND and 0 <= gun.origin[2] < 1, gun.origin
    t.console("mod_unpause physics")
    t.wait(0.5)
    assert gun.movetype == TOSS and not physics.body(gun)


def test_the_gravity_gun_carries_and_kicks_them(t):
    ann = t.player("Ann", admin=True)
    place(ann, 0, 0, (900, 0, 37), t)
    gun = throw(t, ann)
    t.wait_until(lambda: lies(gun))
    t.say(ann, "/gravity")
    t.wait(1)
    t.look_at(ann, gun)
    t.wait(0.2)
    t.press(ann, "attack2", 1.5)
    held = gun.origin
    assert held[2] > 5, held
    t.wait(2)
    t.look_at(ann, gun)
    t.wait(0.1)
    t.press(ann, "attack")
    t.wait(3)
    assert gun.valid and physics.body(gun) and gun.origin[0] > held[0] + 80, (held, gun.origin)


def test_they_go_through_portals(t):
    ann = t.player("Ann", admin=True)
    place(ann, WALL - 300, 0, (WALL, 0, 45), t)
    t.say(ann, "/portal")
    t.wait(1)
    t.press(ann, "attack")
    t.wait(0.5)
    t.look_at(ann, (WALL - 300, WALL, 45))
    t.wait(0.1)
    t.press(ann, "attack2")
    t.wait(0.5)
    assert len(mod.entities("portal")) == 2
    t.say(ann, "/portal")
    place(ann, WALL - 120, 0, (WALL, 0, 60), t)
    gun = throw(t, ann)
    t.wait_until(lambda: gun.origin[1] > 700)
    t.wait_until(lambda: lies(gun))
    assert flat(gun) and gun.origin[1] < WALL, gun.origin


def test_time_goes_back_for_them(t):
    ann = t.player("Ann", admin=True)
    place(ann, 0, 0, (900, 0, 37), t)
    t.wait(1)
    gun = throw(t, ann)
    t.wait(0.3)
    middle = gun.origin
    t.wait(1.7)
    end = gun.origin
    t.say(ann, "/rewind 1.75")
    t.wait_until(lambda: gun.valid and math.dist(gun.origin, middle) < 60, seconds=8)
    t.wait(4)
    assert gun.valid and lies(gun) and physics.body(gun), gun.origin
    assert flat(gun) and math.dist(gun.origin, end) < 150, (end, gun.origin)
