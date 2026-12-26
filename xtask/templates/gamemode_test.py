# Runs with: cargo xtask mod test FOLDER_OF_THE_PLUGIN
from cs16 import WeaponId


def test_one_bullet_kills_and_gives_the_next(t):
    ann = t.player("Ann", team="ct")
    bob = t.player("Bob", team="t")
    assert ann.clip == 1
    t.command(ann, "weapon_deagle")
    t.look_at(ann, bob)
    t.wait(1)
    t.press(ann, "attack")
    t.wait_until(lambda: not bob.alive, 1)
    assert ann.weapon_clip(WeaponId.DEAGLE) == 1
    t.expect(ann, "Ann: 1")

    t.wait_until(lambda: bob.alive, 3)  # Bob is back, and the round goes on
    assert bob.weapon_clip(WeaponId.DEAGLE) == 1


def test_a_miss_leaves_the_knife(t):
    ann = t.player("Ann", team="ct")
    t.command(ann, "weapon_deagle")
    t.look_at(ann, (0, 0, 2000))
    t.wait(1)
    t.press(ann, "attack")
    t.wait(1)
    assert ann.weapon_clip(WeaponId.DEAGLE) == 0
