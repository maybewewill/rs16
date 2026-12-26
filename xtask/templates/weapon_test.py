# Runs with: cargo xtask mod test FOLDER_OF_THE_PLUGIN
from cs16 import WeaponId


def shot(t, buys):
    """The health that one shot at the chest takes."""
    ann = t.player("Ann", team="ct")
    bob = t.player("Bob", team="t")
    bob.set_max_health(1000)
    bob.set_health(1000)
    ann.set_money(5000)
    if buys:
        t.say(ann, "/thunder")
        t.expect(ann, "in your hands")
        assert ann.money == 3000
        assert ann.weapon_clip(WeaponId.DEAGLE) == 5
    else:
        ann.give_item("weapon_deagle")
    t.command(ann, "weapon_deagle")
    t.look_at(ann, bob)
    t.wait(1)
    t.press(ann, "attack")
    return 1000 - bob.health


def test_hits_harder_than_a_usual_one(t):
    assert shot(t, buys=True) > 60


def test_a_usual_one_stays_as_it_is(t):
    assert 0 < shot(t, buys=False) < 60


def test_costs_money(t):
    ann = t.player("Ann")
    ann.set_money(100)
    t.say(ann, "/thunder")
    t.expect(ann, "It costs $2000")
    assert ann.money == 100
