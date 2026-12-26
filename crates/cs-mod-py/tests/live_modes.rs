//! `GameMode`: sides, the countdown, the winner, and that the game has its rounds back afterwards.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin};

/// Four bots; the game has begun at 5.0 for sure.
const MODE: &str = r#"
from cs16 import GameMode, PlayerClass
zombie = PlayerClass("Zombie", health=1500, weapons=[])
mode = GameMode("Infection", countdown=1, infect=True, time_wins="humans")
mode.side("humans", team="ct")
mode.side("zombies", zombie, team="t", first=1, text="Brains!")

def sides():
    zombies, humans = mode.players("zombies"), mode.players("humans")
    good = all(p.team == 1 and p.health == 1500 for p in zombies)
    good = good and all(p.team == 2 and p.health <= 100 for p in humans)
    return f"{len(zombies)}:{len(humans)}:{good}"

@mode.on_round
def new_round(): note("round")

@mode.on_countdown
def count(left): note(f"in{left}")

@mode.on_begin
def begin(): note("begin")

@mode.on_infect
def infect(player, by): note(f"infect{len(mode.players('humans'))}")

@mode.on_end
def end(side): note(f"end-{side}")
"#;

const START: &str = r#"
@mod.timer(5.0, repeat=False)
def start():
    mode.start()
"#;

/// Bots that do nothing.
fn calm(b: &mut Bench) {
    let _ = b.server.console_command("bot_stop 1");
    b.add_bots(4);
}

/// What a plugin with this has noted after `seconds`.
fn run(body: &str, seconds: f64) -> String {
    let mut b = Bench::with_host(host_with(&[("mode", &plugin("mode", body))]));
    calm(&mut b);
    b.run(seconds);
    assert!(b.active("mode"));
    let told = b.stored("mode", "said").unwrap_or_default();
    told.trim_end().to_string()
}

fn play(body: &str, seconds: f64) -> String {
    run(&format!("{MODE}{body}"), seconds)
}

#[test]
fn the_infection_goes_around_until_all_have_it() {
    let body = r#"
@mod.timer(6.6, repeat=False)
def peace():
    a, b = mod.players()[:2]
    b.damage(5000, a)
    note(f"{mode.running()} {mode.side_of(a)} {b.alive}")

@mod.timer(8.0, repeat=False)
def war():
    note(sides())
    hit()

def hit():
    mode.players("humans")[0].damage(5000, mode.players("zombies")[0])

@mod.timer(8.5, repeat=False)
def more():
    note(sides())
    hit()

@mod.timer(9.0, repeat=False)
def last():
    hit()

@mod.timer(10.0, repeat=False)
def over():
    note(f"{sides()} {sum(p.deaths for p in mod.players())} {sum(p.frags for p in mod.players())}")

@mod.timer(16.5, repeat=False)
def next_round():
    USP, GLOCK = 16, 17
    humans = [p.has_weapon(USP) and not p.has_weapon(GLOCK) for p in mode.players("humans")]
    one = mode.players("zombies")[0]
    note(f"{sides()} {humans} {one.has_weapon(USP) or one.has_weapon(GLOCK)}")
    mode.put(one, "humans")
    note(f"{sides()} {one.has_weapon(USP)}")
"#;
    let told = play(&format!("{START}{body}"), 17.0);
    // The second round is as the first one was, with nobody left over. All were zombies, and those
    // who are human again have the pistol of their side, also in the middle of the round.
    let expected = "round in1 True None True begin 1:3:True infect2 2:2:True infect1 infect0 \
                    end-zombies 4:0:True 0 3 round in1 begin 1:3:True [True, True, True] False \
                    0:4:True True end-humans";
    assert_eq!(told, expected);
}

#[test]
fn whom_the_plugin_chooses_in_the_countdown_stays_on_the_side() {
    let body = r#"
chosen = []

@mode.on_countdown
def choose(left):
    if not chosen:
        chosen.extend(mod.players()[1:3])
        for p in chosen:
            mode.put(p, "zombies")

@mod.timer(8.0, repeat=False)
def war():
    note(f"{sides()} {[p.slot for p in mode.players('zombies')]}")
"#;
    let told = play(&format!("{START}{body}"), 8.5);
    assert_eq!(told, "round in1 begin 2:2:True [1, 2]");
}

#[test]
fn the_time_and_the_plugin_can_end_the_round() {
    let body = r#"
@mod.timer(8.5, repeat=False)
def win():
    note(f"{mode.win(None, text='Nobody')} {mode.win('humans')}")
"#;
    let told = play(&format!("{START}{body}"), 9.0);
    assert!(told.ends_with("begin True False end-None"), "{told}");

    let source = plugin("mode", &format!("{MODE}{START}"));
    let mut b = Bench::with_host(host_with(&[("mode", &source)]));
    let _ = b.server.console_command("mp_roundtime 1");
    calm(&mut b);
    b.run(64.0);
    let told = b.stored("mode", "said").unwrap();
    assert!(told.trim_end().ends_with("begin"), "{told}");
    b.run(4.0);
    let told = b.stored("mode", "said").unwrap();
    assert!(told.contains("begin end-humans"), "{told}");
    let game = b.server.game().inner.state();
    assert_eq!((game.num_ct_wins, game.num_terrorist_wins), (1, 0));
}

#[test]
fn the_dead_come_back() {
    let body = r#"
from cs16 import GameMode
duel = GameMode("Duel", countdown=0, respawn=1, respawn_as="red")
duel.side("blue", team="ct")
duel.side("red", team="t", first=0.5)

@duel.on_begin
def begin():
    note("begin")

@mod.timer(5.0, repeat=False)
def start():
    duel.start()

@mod.timer(8.0, repeat=False)
def kill():
    note(f"{len(duel.players('blue'))} {len(duel.players('red'))}")
    duel.players("blue")[0].slay()

@mod.timer(8.7, repeat=False)
def dead():
    note(f"{len(duel.players())}")

@mod.timer(9.5, repeat=False)
def back():
    note(f"{len(duel.players('blue'))} {len(duel.players('red'))}")
"#;
    let told = run(body, 10.0);
    assert_eq!(told, "begin 2 2 3 1 3");
}

/// Runs the mode, ends it with `end`, and lets all counter-terrorists die: the game has to end the
/// round for the terrorists as always.
fn rounds_come_back(end: impl FnOnce(&mut Bench)) {
    let helper = r#"
@mod.hook("round_end", phase="post")
def over(ev):
    note(f"over{ev.winner}")

@mod.timer(0.5)
def look():
    if mod.cvar_float("sv_gravity") == 799:
        mod.set_cvar("sv_gravity", 800)
        for p in mod.players():
            if p.team == 2:
                p.slay()
"#;
    let source = plugin("mode", &format!("{MODE}{START}"));
    let helper = plugin("helper", helper).replace("\"messages\"", "\"messages\", \"cvars\"");
    let mut b = Bench::with_host(host_with(&[("mode", &source), ("helper", &helper)]));
    calm(&mut b);
    b.run(9.0);
    let told = b.stored("mode", "said").unwrap();
    assert!(told.ends_with("begin "), "{told}");
    end(&mut b);
    b.run(6.0);
    let before = b.stored("helper", "said").unwrap_or_default();
    let _ = b.server.console_command("sv_gravity 799");
    b.run(2.0);
    let told = b.stored("helper", "said").unwrap_or_default();
    assert_eq!(told.strip_prefix(&before), Some("over1 "), "{before}");
}

#[test]
fn the_rounds_come_back_when_the_plugin_goes() {
    rounds_come_back(|b| assert!(b.server.game_mut().host.unload_mod("mode")));
}

#[test]
fn the_rounds_come_back_with_the_next_map() {
    rounds_come_back(|b| {
        b.change_map();
        b.add_bots(4);
        b.run(2.0);
    });
}

/// With `Rewind` the game goes back to before a bite and to before the end of the round. The sides
/// stay, and the players are what their side says.
#[test]
fn the_sides_stay_when_the_game_goes_back() {
    let body = r#"
from cs16 import Rewind
past = Rewind(seconds=10)

@mod.timer(8.0, repeat=False)
def bite():
    mode.players("humans")[0].damage(5000, mode.players("zombies")[0])
    note(sides())

@mod.timer(9.0, repeat=False)
def back():
    note(f"{past.back(1.5, speed=8) >= 1.5}")

@mod.timer(10.0, repeat=False)
def there():
    note(f"{sides()} {mode.win('humans')}")

@mod.timer(11.0, repeat=False)
def back_again():
    note(f"{past.back(1.5, speed=8) >= 1.5}")

@mod.timer(12.0, repeat=False)
def on():
    note(f"{sides()} {mode.win('humans')}")
"#;
    let told = play(&format!("{START}{body}"), 12.5);
    let expected = "round in1 begin 2:2:True infect2 True 2:2:True True end-humans True 2:2:True \
                    True end-humans";
    assert_eq!(told, expected);
}

#[test]
fn a_mode_starts_with_every_map_and_only_once() {
    let source = plugin(
        "mode",
        &MODE.replace("countdown=1", "countdown=1, auto=True"),
    );
    let other = plugin(
        "other",
        r#"
from cs16 import GameMode
other = GameMode("Other")

@mod.timer(2.0, repeat=False)
def start():
    try:
        other.start()
    except ValueError as e:
        note(str(e))
"#,
    );
    let mut b = Bench::with_host(host_with(&[("mode", &source), ("other", &other)]));
    calm(&mut b);
    b.run(9.0);
    let told = b.stored("mode", "said").unwrap();
    assert!(told.contains("begin"), "{told}");
    let refused = b.stored("other", "said").unwrap();
    assert!(
        refused.contains("the mode `Infection` of the plugin `mode` runs already"),
        "{refused}"
    );
    b.change_map();
    b.add_bots(4);
    b.run(9.0);
    let after = b.stored("mode", "said").unwrap();
    assert!(
        after.strip_prefix(&told).unwrap().contains("begin"),
        "{after}"
    );
}

#[test]
fn nonsense_is_refused() {
    let body = r#"
def refused(call, why):
    try:
        call()
        note("done")
    except ValueError as e:
        note("ok" if why in str(e) else str(e))

lost = GameMode("Lost", time_wins="nobody")

@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    refused(lambda: GameMode("Infection"), "has a mode `Infection` already")
    refused(lambda: GameMode("X", countdown=-1), "0 to 600 seconds")
    refused(lambda: mode.side("humans"), "a side with this name already")
    refused(lambda: mode.side("x", "Ghost"), "has no class `Ghost`")
    refused(lambda: mode.side("x", first=-1), "a number of players")
    refused(lambda: mode.side("x", sound="a;quit.wav"), "a file in sound/")
    refused(lambda: lost.start(), "has no side `nobody`")
    refused(lambda: mode.win("humans"), "does not run now")
    refused(lambda: mode.put(p, "humans"), "does not run now")
"#;
    assert_eq!(play(body, 2.5), ["ok"; 9].join(" "));
}

/// `fixtures/classes_rs` and `fixtures/classes_go`: each infects until all have it.
#[test]
fn rust_and_go_plugins_have_modes() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities", "messages", "menus""#;
        let mut b = Bench::with_host(host_with_wasm(id, permissions, wasm));
        calm(&mut b);
        b.run(12.0);
        let told = b.stored(id, "modes").unwrap_or_default();
        assert_eq!(told, "round left1 begin infect end-tanks ", "{id}");
        assert!(b.active(id));
    }
}

/// `mods/gamemodes/zombies.py` with players of the original client.
#[test]
fn the_zombie_mode_runs() {
    let mut b = plain::Bench::new(&["mods/gamemodes/zombies.py"]);
    let admin = b.join("Admin", 1, false);
    let other = b.join("Other", 2, false);
    b.run(25.0);
    b.expect_seen(admin, "the first zombie", "dhud", "First zombie: ");
    b.expect_seen(other, "the count", "hud", "Humans: 1");
    let bitten = |b: &plain::Bench, who| plain::seen(b, who, "chat").concat().contains("a zombie");
    assert!(bitten(&b, admin) != bitten(&b, other));
    b.expect(admin, "say /shop", "menu", "Thick skin");
    b.expect(admin, "say /top", "chat", "1. ");
    b.expect(admin, "say /zombies", "chat", "The zombies are gone");
    b.finish();
}

/// `mods/examples/gamemode.py`.
#[test]
fn the_example_seeks() {
    let mut b = plain::Bench::new(&["mods/examples/gamemode.py"]);
    let admin = b.join("Admin", 1, false);
    let other = b.join("Other", 2, false);
    b.expect(other, "say /seek", "chat", "only for admins");
    b.send(admin, "say /seek");
    b.run(27.0);
    let seeks = |who| plain::seen(&b, who, "chat").concat().contains("You seek!");
    assert!(seeks(admin) != seeks(other));
    b.finish();
}
