# Runs with: cargo xtask mod test FOLDER_OF_THE_PLUGIN


def test_hello_gets_an_answer(t):
    ann = t.player("Ann")
    t.say(ann, "/hello")
    t.expect(ann, "Hello, Ann!")


def test_no_hit_takes_more_than_150(t):
    ann = t.player("Ann")
    ann.set_max_health(1000)
    ann.set_health(1000)
    ann.damage(400)
    t.wait(0.1)
    assert ann.health == 850
