# Runs with: cargo xtask mod test FOLDER_OF_THE_PLUGIN


def test_heals_once_in_a_round(t):
    ann = t.player("Ann")
    ann.set_health(20)
    t.say(ann, "/heal")
    t.expect(ann, "healthy again")
    assert ann.health == 100

    ann.set_health(20)
    t.say(ann, "/heal")
    t.expect(ann, "Only once")
    assert ann.health == 20

    t.new_round()
    ann.set_health(20)
    t.say(ann, "/heal")
    assert ann.health == 100


def test_only_admins_slap(t):
    ann = t.player("Ann")
    boss = t.player("Boss", team="t", admin=True)
    t.say(ann, "/slap boss")
    t.expect(ann, "for admins")
    assert boss.health == 100

    t.say(boss, "/slap ann")
    t.expect(ann, "Boss slapped Ann")
    assert ann.health == 95

    t.say(boss, "/slap nobody")
    t.expect(boss, "nobody alive")
