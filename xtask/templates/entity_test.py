# Runs with: cargo xtask mod test FOLDER_OF_THE_PLUGIN
from cs16 import mod


def test_heals_who_walks_over_it(t):
    ann = t.player("Ann")
    ann.set_health(50)
    t.say(ann, "/medkit")
    kit = mod.entities("medkit")[0]
    start = kit.origin
    t.wait(1.5)
    assert kit.origin != start  # it flew, and nobody took it
    assert ann.health == 50

    t.press(ann, "forward", 2)
    assert ann.health == 75
    assert mod.entities("medkit") == []


def test_who_is_healthy_leaves_it(t):
    ann = t.player("Ann")
    t.say(ann, "/medkit")
    t.press(ann, "forward", 2)
    assert len(mod.entities("medkit")) == 1


def test_is_gone_after_a_while(t):
    ann = t.player("Ann")
    t.say(ann, "/medkit")
    t.wait(31)
    assert mod.entities("medkit") == []
