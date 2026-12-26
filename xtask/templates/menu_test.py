# Runs with: cargo xtask mod test FOLDER_OF_THE_PLUGIN


def test_sells(t):
    ann = t.player("Ann")
    ann.set_money(5000)
    ann.set_health(20)
    t.say(ann, "/shop")
    t.expect(ann, "Full health")
    t.choose(ann, 1)
    t.expect(ann, "is yours")
    assert ann.health == 100
    assert ann.money == 4000


def test_who_has_no_money_gets_nothing(t):
    ann = t.player("Ann")
    ann.set_money(500)
    ann.set_health(20)
    t.say(ann, "/shop")
    t.choose(ann, 1)
    assert ann.health == 20
    assert ann.money == 500


def test_money_that_is_gone_while_the_menu_is_open(t):
    ann = t.player("Ann")
    ann.set_money(5000)
    ann.set_health(20)
    t.say(ann, "/shop")
    ann.set_money(100)
    t.choose(ann, 1)
    t.expect(ann, "cannot buy")
    assert ann.money == 100
