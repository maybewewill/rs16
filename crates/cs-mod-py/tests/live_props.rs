//! `Prop`: things that are touched, used and moved.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin, said};
use cs_engine::ServerAssets;
use cs_mod_py::attach_python_runtime;

const PROP: &str = r#"
from cs16 import Prop
c4 = Prop("models/w_c4.mdl", size=(40, 40, 40))
stays = Prop("models/w_c4.mdl", name="stays", keep=True)

@c4.on_touch
def touched(player, e):
    note(f"touch{e in c4.all()}")

@c4.on_arrive
def arrived(e):
    x, y, z = e.origin
    note(f"there{round(x)},{round(y)}")

def go(x):
    mod.players()[0].set_origin((x, 0, 64))
"#;

fn play(body: &str, seconds: f64) -> String {
    said(&[("prop", &format!("{PROP}{body}"))], 1, seconds).remove(0)
}

#[test]
fn a_touch_is_told_once_for_each_visit() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def start():
    go(5000)
    c4.add((1000, 0, -2000))
    e = c4.add((1000, 0, 40), yaw=90)
    note(f"{len(c4.all())} {e.angles[1]} {e.model} {e.mins} {len(stays.all())}")

@mod.timer(2.5, repeat=False)
def come():
    go(1000)

@mod.timer(2.6, repeat=False)
def leave():
    go(5000)

@mod.timer(2.7, repeat=False)
def again():
    go(1000)
    c4.clear()
    note(f"{len(c4.all())}")
"#;
    let told = play(body, 3.0);
    let expected = "2 90.0 models/w_c4.mdl (-20.0, -20.0, 0.0) 0 touchTrue 0";
    assert_eq!(told, expected);
}

#[test]
fn a_thing_goes_along_its_way() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def start():
    global e, round_and_round
    e = c4.add((0, 500, 40))
    c4.move(e, [(100, 500, 40), (200, 500, 40)], seconds=1)
    round_and_round = c4.add((0, 900, 40))
    c4.move(round_and_round, [(100, 900, 40), (100, 1000, 40)], 0.3, loop=True)

@mod.timer(2.5, repeat=False)
def middle():
    x, y, z = e.origin
    note(f"{80 < x < 120} {round(e.angles[1])}")

@mod.timer(3.5, repeat=False)
def later():
    note(f"{c4.stop(e)} {c4.stop(round_and_round)}")
"#;
    let told = play(body, 3.8);
    assert_eq!(told, "True 0 there200,500 False True");
}

/// Players go through a solid thing while it moves and while they are in it. The map has no floor,
/// so who is not stuck falls.
#[test]
fn a_solid_thing_holds_nobody() {
    let body = r#"
crate = Prop("models/w_c4.mdl", name="crate", solid=True, size=(64, 64, 64))

def fly_into(x):
    global e
    e = crate.add((x + 200, 0, 40))
    crate.move(e, [(x, 0, 40)], seconds=0.3)

@mod.timer(2.0, repeat=False)
def start():
    global still
    go(1000)
    still = crate.add((1000, 0, 40))
    fly_into(3000)

@mod.timer(2.2, repeat=False)
def flying():
    note(f"moving {e.solid}")
    go(3000)

@mod.timer(2.25, repeat=False)
def inside():
    note(f"free {still.solid} fast {mod.players()[0].entity.velocity[2] < -10}")

@mod.timer(3.0, repeat=False)
def later():
    z = mod.players()[0].origin[2]
    note(f"fell {z < 30} rest {e.solid if z < -40 else 'early'}")
"#;
    let told = play(body, 3.3);
    assert_eq!(told, "moving 1 free 2 fast True fell True rest 2");
}

#[test]
fn a_round_a_map_and_a_plugin_take_theirs_with_them() {
    let body = r#"
@mod.hook("round_start", phase="post")
def start(ev):
    note(f"{len(c4.all())}{len(stays.all())}{len(mod.entities('info_target'))}")
    for kind in [c4, stays]:
        kind.add((1000, 0, 40))
"#;
    let source = plugin("prop", &format!("{PROP}{body}"));
    let mut b = Bench::new(&[("prop", &source)]);
    b.add_bots(1);
    b.run(4.0);
    for _ in 0..3 {
        let _ = b.server.console_command("sv_restart 1");
        b.run(2.0);
    }
    let told = b.stored("prop", "said").unwrap();
    let rounds: Vec<&str> = told.split_whitespace().collect();
    let last = rounds.len() as u32;
    assert!(last >= 3, "{told}");
    // Those of the round before are gone, with their entities.
    let expected: Vec<String> = (0..last).map(|n| format!("0{n}{n}")).collect();
    assert_eq!(rounds, expected);
    let count = |b: &Bench| {
        let game = b.server.game();
        game.host.stored("count").unwrap().get("said").cloned()
    };
    let counter = r#"
@mod.timer(0.5)
def count():
    mod.storage.set("said", str(len(mod.entities("info_target"))))
"#;
    let host = &mut b.server.game_mut().host;
    host.load_python_source("count", "count.py", &plugin("count", counter), None)
        .unwrap();
    b.run(1.0);
    assert_eq!(count(&b), Some((last + 1).to_string()));
    b.server.game_mut().host.unload_mod("prop");
    b.run(1.0);
    assert_eq!(count(&b), Some("0".to_string()));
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

@mod.timer(2.0, repeat=False)
def start():
    e = c4.add((0, 0, 0))
    refused(lambda: Prop("models/w_c4.mdl"), "already")
    refused(lambda: Prop("w_c4"), "a file like")
    refused(lambda: Prop("models/w_c4.mdl", name="x", size=(0, 1, 1)), "1 to 4096")
    refused(lambda: c4.add((0, 0, 99999)), "a place on the map")
    refused(lambda: stays.stop(e), "of this prop gave")
    refused(lambda: c4.move(e, [], 1), "1 to 64 places")
    refused(lambda: c4.move(e, [(1, 2, 3)], 0), "0.05")
    refused(lambda: c4.animate(e, "x", speed=99), "a speed")
    e.remove()
    refused(lambda: c4.stop(e), "not there any more")
    for i in range(512):
        c4.add((9000, 0, 0))
    refused(lambda: c4.add((0, 0, 0)), "has 512 props already")
"#;
    assert_eq!(play(body, 2.5), ["ok"; 10].join(" "));
}

/// The map has no floor, so somebody has to hold the player.
const STILL: &str = r#"
@mod.timer(0.01)
def hold():
    for player in mod.players():
        player.set_origin((0, 0, 500))
        player.set_velocity((0, 0, 0))
"#;

/// Uses with the key, as `mods/examples/prop.py` does it.
#[test]
fn a_player_opens_a_crate() {
    let still = plugin("still", STILL);
    let mut host = host_with(&[("still", &still)]);
    attach_python_runtime(&mut host);
    let example = ["mods/examples/prop.py"];
    let mut b = plain::Bench::with_host(host, &example, ServerAssets::default());
    let who = b.join("Admin", 1, false);
    b.send(who, "say /crate");
    b.run(4.5);
    b.expect_seen(who, "/crate", "chat", "A crate has landed");
    // It is 60 units in front of where the player stood, below the eyes.
    b.players[who].seen.clear();
    b.use_key(who);
    b.expect_seen(who, "the key", "chat", "You find $1000");
    b.players[who].seen.clear();
    b.use_key(who);
    assert!(plain::seen(&b, who, "chat").is_empty());
    b.finish();
}

/// `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_have_props() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities", "messages""#;
        let mut b = Bench::with_host(host_with_wasm(id, permissions, wasm));
        b.add_bots(1);
        b.run(4.0);
        assert!(b.active(id));
        let told = b.stored(id, "props").unwrap();
        assert_eq!(told, "one arrived touch gone ", "{id}");
    }
}
