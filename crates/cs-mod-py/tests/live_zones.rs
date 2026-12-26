//! `Zone`: who is where.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin, said};
use cs_engine::ServerAssets;
use cs_mod_py::attach_python_runtime;
use plain::seen;

const ZONE: &str = r#"
from cs16 import Zone
zone = Zone("heal")

@zone.on_enter
def enter(player):
    note("enter")

@zone.on_leave
def leave(player):
    note("leave")

@zone.on_inside(every=0.5)
def inside(player):
    note("in")

def go(x):
    mod.players()[0].set_origin((x, 0, 64))
"#;

fn play(body: &str, seconds: f64) -> String {
    said(&[("zone", &format!("{ZONE}{body}"))], 1, seconds).remove(0)
}

/// `inside` is called only once.
fn once(body: &str) -> String {
    format!("{}{body}", ZONE.replace("every=0.5", "every=60"))
}

#[test]
fn players_come_and_go() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def start():
    go(5000)
    first = zone.add((1100, 100, 4000), (1000, -100, -4000))
    zone.add((3000, -50, -4000), (3100, 50, 4000))
    note(f"{len(zone.places())} {zone.remove(first + 7)} {zone.players()}")

@mod.timer(2.5, repeat=False)
def in_it():
    go(1050)

@mod.timer(3.3, repeat=False)
def in_the_next():
    p = mod.players()[0]
    note(f"{zone.has(p)} {[x.slot for x in zone.players()]}")
    go(3050)

@mod.timer(3.7, repeat=False)
def out():
    go(5000)

@mod.timer(4.2, repeat=False)
def dead():
    go(1050)

@mod.timer(4.4, repeat=False)
def kill():
    mod.players()[0].slay()
"#;
    // From one box into the next of the same zone nobody comes or goes.
    let told = play(body, 5.0);
    let expected = "2 False [] enter in in True [0] in leave enter in leave ";
    assert_eq!(told, expected.trim_end());
}

/// Boxes of `configs/places/<map>.toml` belong to the zone with their name.
#[test]
fn a_zone_has_the_boxes_of_the_map() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def start():
    global box
    go(5000)
    zone.add_round((9000, 0, 0), 50)
    mod.add_place("point", "heal", (1050, 0, 0))
    mod.add_place("box", "other", (1000, -100, -4000), (1100, 100, 4000))
    box = mod.add_place("box", "heal", (3000, -100, -4000), (3100, 100, 4000))
    note(f"{[n for n, a, b in zone.places()]} {zone.remove(-1)}")

@mod.timer(2.2, repeat=False)
def other():
    go(1050)

@mod.timer(2.4, repeat=False)
def in_it():
    go(3050)
    note(f"{zone.has(mod.players()[0])}")

@mod.timer(2.6, repeat=False)
def gone():
    mod.remove_place(box)
"#;
    let source = plugin("zone", &once(body)).replace("\"sound\"]", "\"sound\", \"files\"]");
    let mut b = Bench::with_host(host_with(&[("zone", &source)]));
    b.add_bots(1);
    b.run(3.0);
    let told = b.stored("zone", "said").unwrap();
    assert_eq!(told, "[1, -1] False True enter in leave ");
}

#[test]
fn a_round_place_shrinks() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def start():
    global ring
    go(500)
    ring = zone.add_round((0, 0, 0), 1000)
    low = zone.add_round((500, 0, -500), 100, height=50)
    note(f"{zone.has(mod.players()[0])}")
    zone.remove(ring)
    note(f"{zone.has(mod.players()[0])}")
    ring = zone.add_round((0, 0, 0), 1000)
    note(f"{zone.resize(ring, 0, seconds=2)} {zone.resize(low + 9, 5)}")

@mod.timer(2.5, repeat=False)
def middle():
    _, _, radius = zone.places()[1]
    note(f"{700 < radius < 800}")

@mod.timer(3.5, repeat=False)
def grow():
    zone.resize(ring, 100, seconds=0, center=(500, 0, 0))
"#;
    let told = said(&[("zone", &once(body))], 1, 3.8).remove(0);
    assert_eq!(told, "True False True False enter in True leave enter in");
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
    p = mod.players()[0]
    refused(lambda: zone.add((0, 0, 0), "x"), "three numbers")
    refused(lambda: zone.add_round((0, 0, 0), -1), "a radius from 0")
    refused(lambda: zone.add_round((0, 0, 0), 5, height=0), "a height above 0")
    refused(lambda: zone.show(p, seconds=99), "0.1 to 25")
    refused(lambda: zone.show(p, color=(1, 2, 300)), "0 to 255")
    refused(lambda: zone.has(20), "a player who is in the game")
    refused(lambda: Zone("a b"), "a name of 1 to 32")
    for i in range(512):
        zone.add((9000, 0, 0), (9001, 1, 1))
    refused(lambda: zone.add((0, 0, 0), (1, 1, 1)), "has 512 places already")
"#;
    assert_eq!(play(body, 2.5), "ok ok ok ok ok ok ok ok");
}

/// Coming and going with the exact time, for a player who is fast.
const FAST: &str = r#"
from cs16 import Zone
thin = Zone("thin")
times = {}

@thin.on_enter
def enter(player):
    times["in"] = thin.time()
    note("enter")

@thin.on_leave
def leave(player):
    took = (thin.time() - times["in"]) * 1000
    note(f"leave{round(took, 1)}")

@mod.chat_command("/go")
def go(player, args):
    x, speed = [int(v) for v in args.split(",")]
    me = player.entity
    me.gravity = 0.0001
    player.set_origin((x, 0, 500))
    me.velocity = (speed, 0, 0)

@mod.hook("server_activate", phase="post")
def start(ev):
    mod.set_cvar("sv_maxvelocity", 4000)
    mod.set_cvar("sv_airaccelerate", 0)
    thin.add((0, -500, 0), (1, 500, 1000))
"#;

/// A player with 20 frames in a second flies 175 units in each.
#[test]
fn a_fast_player_is_timed_exactly() {
    let source = plugin("fast", FAST);
    let host = host_with(&[("fast", &source)]);
    let mut b = plain::Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Admin", 1, false);
    let stored = |b: &plain::Bench| {
        let host = &b.server.game().host;
        host.stored("fast").and_then(|s| s.get("said").cloned())
    };
    // 20 commands in a second.
    let go = |b: &mut plain::Bench, to: &str| {
        b.players[who]
            .probe
            .send_stringcmd(&format!("say /go {to}"));
        b.frames(50, 5);
    };
    go(&mut b, "-500,3500");
    // 33 units at 3500 units a second.
    assert_eq!(stored(&b).as_deref(), Some("enter leave9.4 "));
    // A teleport to the other side is no way through it.
    go(&mut b, "-300,0");
    go(&mut b, "300,0");
    assert_eq!(stored(&b).as_deref(), Some("enter leave9.4 "));
    // Who goes away inside leaves.
    go(&mut b, "0,0");
    assert_eq!(stored(&b).as_deref(), Some("enter leave9.4 enter "));
    b.leave(who);
    b.run(0.5);
    let told = stored(&b).unwrap();
    assert!(told.starts_with("enter leave9.4 enter leave"), "{told}");
    assert_eq!(told.matches("leave").count(), 2, "{told}");
}

/// The places go with the map and with the plugin; the functions stay for the next map.
#[test]
fn nothing_stays_of_a_map_or_a_plugin() {
    let body = r#"
@mod.timer(2.0)
def start():
    note(f"{len(zone.places())}")
    go(1050)
    zone.add((1000, -100, -9000), (1100, 100, 9000))
"#;
    let source = plugin("zone", &once(body));
    let mut b = Bench::new(&[("zone", &source)]);
    b.add_bots(1);
    b.run(2.0);
    assert_eq!(b.stored("zone", "said").unwrap(), "0 enter in ");
    b.change_map();
    b.add_bots(1);
    b.run(3.0);
    let told = b.stored("zone", "said").unwrap();
    let after = told.strip_prefix("0 enter in ").unwrap();
    assert!(
        after.contains("leave ") && after.contains("0 enter in "),
        "{told}"
    );
    let host = &mut b.server.game_mut().host;
    host.load_python_source("zone", "zone.py", &source, None)
        .unwrap();
    b.run(1.0);
    let before = b.stored("zone", "said").unwrap();
    b.run(0.9);
    assert_eq!(b.stored("zone", "said").unwrap(), before);
    assert!(b.server.game_mut().host.unload_mod("zone"));
    b.run(1.0);
}

const STILL: &str = r#"
@mod.chat_command("/still")
def still(player, args):
    me = mod.entity(player.slot + 1)
    me.movetype = 0
    me.velocity = (0, 0, 0)
"#;

#[test]
fn the_edges_are_for_one_player() {
    // The map has no floor.
    let still = plugin("still", STILL);
    let mut host = host_with(&[("still", &still)]);
    attach_python_runtime(&mut host);
    let example = ["mods/examples/zone.py"];
    let mut b = plain::Bench::with_host(host, &example, ServerAssets::default());
    let admin = b.join("Admin", 1, false);
    let other = b.join("Other", 2, false);
    // The round starts anew when both teams have players.
    b.run(5.0);
    b.send(admin, "say /still");
    b.expect(admin, "say /healhere", "chat", "You are healed here");
    // Twelve beams of a box.
    assert_eq!(seen(&b, admin, "effect: 0").len(), 12);
    assert!(seen(&b, other, "effect: 0").is_empty());
    b.expect(other, "say /healhere", "chat", "only for admins");
    b.finish();
}

/// `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_have_zones() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities", "messages""#;
        let mut b = Bench::with_host(host_with_wasm(id, permissions, wasm));
        b.add_bots(1);
        b.run(3.0);
        assert!(b.active(id));
        let told = b.stored(id, "zones").unwrap();
        assert_eq!(told, "true true enter inside leave ", "{id}");
    }
}
