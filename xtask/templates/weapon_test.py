# Runs with: cargo xtask mod test FOLDER_OF_THE_PLUGIN
from cs16 import WeaponId

DAMAGE = 1.6  # as in the plugin: who changes it there changes it here


def shot(t, ann, bob, health=1000):
    """The health that one shot of Ann takes from Bob, and how high it throws them."""
    x, y, z = ann.origin
    bob.set_origin((x + 150, y, z))
    bob.set_health(health)
    t.wait(1)
    t.look_at(ann, bob)
    t.press(ann, "attack")
    t.wait(0.2)
    return health - bob.health, bob.origin[2] - z


def test_a_hit_is_harder_and_calls_down_lightning(t):
    ann = t.player("Ann", team="ct")
    bob = t.player("Bob", team="t")
    bob.set_max_health(1000)
    ann.give_item("weapon_deagle")
    t.command(ann, "weapon_deagle")
    usual, height = shot(t, ann, bob)
    assert usual > 0 and height < 1
    ann.set_money(2000)
    t.say(ann, "/thunder")
    t.expect(ann, "in your hands")
    own, height = shot(t, ann, bob)
    assert abs(own - usual * DAMAGE) < 2
    assert height > 20


def test_a_kill(t):
    ann = t.player("Ann", team="ct")
    bob = t.player("Bob", team="t")
    ann.set_money(2000)
    t.say(ann, "/thunder")
    t.expect(ann, "in your hands")
    shot(t, ann, bob, health=20)
    assert not bob.alive and ann.frags == 1


def test_what_it_costs_and_holds(t):
    ann = t.player("Ann")
    ann.set_money(100)
    t.say(ann, "/thunder")
    t.expect(ann, "costs $2000")
    ann.set_money(5000)
    t.say(ann, "/thunder")
    t.expect(ann, "in your hands")
    assert ann.money == 3000
    gun = ann.weapon()
    assert (gun.id, gun.clip, gun.reserve) == (WeaponId.DEAGLE, 4, 20)
    t.wait(1)
    assert ann.maxspeed == 230
