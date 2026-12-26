# Tests of timer.py: cargo xtask mod test mods/gamemodes/timer.py
# SPDX-License-Identifier: GPL-3.0-or-later

from cs16 import mod


def boxes(t, stops=0):
    """The way goes along x: the start at 0, the end at 600."""
    mod.add_place("box", "kz_start", (-50, -50, -200), (50, 50, 200))
    mod.add_place("box", "kz_end", (600, -50, -200), (700, 50, 200))
    for number in range(1, stops + 1):
        mod.add_place("box", f"kz_stop_{number}", (number * 150, -50, -200), (number * 150 + 20, 50, 200))
    t.wait(5.2)


def go(t, player, x):
    player.set_origin((x, 0, player.origin[2]))
    t.wait(0.1)


def test_a_run_from_box_to_box_is_timed_and_kept(t):
    ann = t.player("Ann")
    boxes(t)
    go(t, ann, 0)
    go(t, ann, 100)
    t.wait(2)
    t.expect(ann, "00:0")
    go(t, ann, 650)
    line = t.expect(ann, "Ann: 00:0")
    assert "without /tp, place 1 of 1" in line, line
    t.say(ann, "/top")
    t.expect(ann, "1. 00:02")
    t.say(ann, "/best")
    t.expect(ann, "place 1 of 1")


def test_a_better_time_replaces_a_worse_one(t):
    ann = t.player("Ann")
    boxes(t)
    for wait, word in ((2, "place 1 of 1"), (1, "faster than your best"), (3, "slower than your best")):
        go(t, ann, 0)
        go(t, ann, 100)
        t.wait(wait)
        go(t, ann, 650)
        t.expect(ann, word)
    t.say(ann, "/best")
    t.expect(ann, "00:01.")


def test_who_uses_a_checkpoint_is_in_the_other_list(t):
    ann = t.player("Ann")
    boxes(t)
    t.say(ann, "/tp")
    t.expect(ann, "There is no checkpoint")
    go(t, ann, 550)
    t.wait(0.5)
    t.say(ann, "/cp")
    t.expect(ann, "Checkpoint 1")
    go(t, ann, 0)
    go(t, ann, 100)
    t.say(ann, "/tp")
    t.expect(ann, "There is no checkpoint")     # the one from before the run is gone
    t.say(ann, "/cp")
    t.expect(ann, "Checkpoint 1")
    go(t, ann, 300)
    t.say(ann, "/tp")
    t.wait(0.5)
    assert abs(ann.origin[0] - 100) < 1, ann.origin
    go(t, ann, 650)
    t.expect(ann, "1 times /tp, place 1 of 1")
    t.say(ann, "/top")
    t.expect(ann, "with /tp:")


def test_nobody_can_leave_out_a_stop(t):
    ann = t.player("Ann")
    boxes(t, stops=2)
    go(t, ann, 0)
    go(t, ann, 100)
    go(t, ann, 310)
    t.expect(ann, "left out a part of the way: kz_stop_1")
    go(t, ann, 650)
    t.expect(ann, "left out a part of the way: kz_stop_1")
    go(t, ann, 160)
    t.expect(ann, "1 of 2: 00:0")
    go(t, ann, 310)
    t.expect(ann, "2 of 2: 00:0")
    go(t, ann, 650)
    t.expect(ann, "place 1 of 1")


def test_noclip_death_and_other_rules_do_not_count(t):
    ann = t.player("Ann")
    boxes(t)
    go(t, ann, 0)
    go(t, ann, 100)
    ann.set_noclip(True)
    t.expect(ann, "The clock stops: noclip")
    ann.set_noclip(False)
    go(t, ann, 0)
    go(t, ann, 100)
    t.console("sv_gravity 400")
    go(t, ann, 650)
    t.expect(ann, "It does not count: the rules changed")
    # A whole run with other rules has a list of its own.
    go(t, ann, 0)
    go(t, ann, 100)
    go(t, ann, 650)
    t.expect(ann, "place 1 of 1")
    t.console("sv_gravity 800")
    t.say(ann, "/best")
    t.expect(ann, "You have not reached the end yet")
    go(t, ann, 0)
    go(t, ann, 100)
    ann.slay()
    t.expect(ann, "The clock stops: you are dead")


def test_buttons_with_the_usual_names_start_and_end_the_clock(t):
    ann = t.player("Ann")
    go(t, ann, 0)
    button = mod.create_entity("cycler")        # it can be used and needs no map
    button.key_value("model", "models/w_c4.mdl")
    button.key_value("targetname", "Counter_Start")
    button.spawn()
    x, y, z = ann.origin
    button.origin = (x + 40, y, z - 19)         # its middle is as high as the eyes
    t.look_at(ann, (x + 40, y, z + 17))
    t.press(ann, "use", 0.1)
    t.wait(1)
    t.expect(ann, "00:0")
    button.targetname = "counter_off"
    t.press(ann, "use", 0.1)
    t.expect(ann, "Ann: 00:01.")


def test_start_leads_back_and_ends_the_run(t):
    ann = t.player("Ann")
    boxes(t)
    go(t, ann, 10)
    t.wait(1)
    go(t, ann, 100)
    t.say(ann, "/start")
    t.wait(0.3)
    assert abs(ann.origin[0] - 10) < 2, ann.origin
    t.say(ann, "/stop")
    t.wait(0.3)
    assert not t.saw(ann, "The clock stops"), t.texts(ann)
    go(t, ann, 650)                             # from the start right into the end
    t.wait(0.5)
    assert not t.saw(ann, "place 1"), t.texts(ann)


def test_who_watches_is_named_and_sees_the_clock(t):
    ann, bob = t.player("Ann"), t.player("Bob")
    boxes(t)
    go(t, ann, 0)
    go(t, ann, 100)
    bob.slay()
    t.wait(6)
    bob.entity.iuser1, bob.entity.iuser2 = 4, ann.ent_index
    t.expect(ann, "Bob")
    t.expect(bob, "00:0")


def test_the_checkpoints_of_the_game_do_not_lead_past_the_clock(t):
    ann = t.player("Ann")
    boxes(t)
    t.console("sv_kz_mode 1")
    go(t, ann, 0)
    go(t, ann, 100)
    for number, how in ((1, "say /cp"), (2, "say_team /cp"), (3, "cp")):
        t.command(ann, how)
        assert "[KZ]" not in t.expect(ann, "heckpoint"), (how, t.texts(ann))
        assert t.saw(ann, f"Checkpoint {number}"), t.texts(ann)
        t.wait(1)
    go(t, ann, 300)
    for how in ("say /tp", "tp", "gocheck", "say_team /stuck", "stuck"):
        t.command(ann, how)
        t.wait(1)
        assert not t.saw(ann, "[KZ]"), t.texts(ann)
    assert abs(ann.origin[0] - 100) < 1, ann.origin
    go(t, ann, 650)
    t.expect(ann, "5 times /tp, place 1 of 1")
