//! `Hud`: texts of several plugins on one screen.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{plugin, said};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

const HUD: &str = r#"
from cs16 import Hud

@mod.chat_command("/show")
def show(player, args):
    name, priority, seconds = args.split(",")
    hud = Hud(name, x=0.5, y=0.25, priority=int(priority))
    ok = hud.show(player, f"I am {name}", seconds=float(seconds) or None)
    player.chat(f"shown {ok}")

@mod.chat_command("/clear")
def clear(player, args):
    Hud(args).clear(None)

@mod.chat_command("/old")
def old(player, args):
    player.hud("old", channel=int(args), hold=1.0)

@mod.chat_command("/line")
def line(player, args):
    player.plain_hud("line", 0.1, 0.1, rgb=(255, 0, 0), channel=int(args))

@mod.chat_command("/again")
def again(player, args):
    player.respawn()
"#;

fn load(host: &mut ServerModHost, id: &str) {
    host.load_python_source(id, &format!("{id}.py"), &plugin(id, HUD), None)
        .unwrap();
}

fn server() -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    load(&mut host, "hud");
    Bench::with_host(host, &[], ServerAssets::default())
}

#[test]
fn each_text_has_its_place() {
    let mut b = server();
    let who = b.join("Tester", 1, false);
    let other = b.join("Other", 1, false);
    b.players[other].seen.clear();
    b.expect(who, "say /show a,0,0", "hud 4 at 0.50 0.25", "I am a");
    b.expect(who, "say /show b,1,3", "hud 3", "I am b");
    b.expect(who, "say /show c,1,0", "hud 2", "I am c");
    b.expect(who, "say /show d,1,0", "hud 1", "I am d");
    // Another of the same or a lower priority waits, a higher one takes the lowest.
    b.expect(who, "say /show e,0,0", "chat", "shown False");
    assert!(seen(&b, who, "hud").is_empty());
    b.expect(who, "say /show f,5,0", "hud 4", "I am f");
    b.expect_seen(who, "f", "chat", "shown True");
    // The same name stays where it is.
    b.expect(who, "say /show c,1,0", "hud 2", "I am c");
    // `b` is over, and the first who waits is back.
    b.players[who].seen.clear();
    b.run(2.0);
    assert_eq!(seen(&b, who, "hud"), ["hud 3 at 0.50 0.25: I am a"]);
    b.expect(who, "say /clear f", "hud 4", "I am e");
    b.expect(who, "say /clear e", "hud 4 at 0.00 0.00: ", "");
    // The spawn empties the screen of the client, and all come again.
    b.expect(who, "say /again", "hud 3", "I am a");
    b.expect_seen(who, "the spawn", "hud 2", "I am c");
    b.expect_seen(who, "the spawn", "hud 1", "I am d");
    assert!(seen(&b, other, "hud").is_empty());
    b.finish();
}

#[test]
fn a_text_goes_out_of_the_way_of_the_old_functions() {
    let mut b = server();
    let who = b.join("Tester", 1, false);
    b.expect(who, "say /show a,0,0", "hud 4", "I am a");
    b.expect(who, "say /old 4", "hud 4", "old");
    b.expect_seen(who, "/old", "hud 3", "I am a");
    b.expect(who, "say /line 3", "hud 3", "line");
    b.expect_seen(who, "/line", "hud 2", "I am a");
    // The old text is over by now.
    b.run(1.0);
    b.expect(who, "say /show b,0,0", "hud 4", "I am b");
    // Of a plugin that goes nothing stays.
    b.players[who].seen.clear();
    assert!(b.server.game_mut().host.unload_mod("hud"));
    b.run(0.2);
    let gone = seen(&b, who, "hud 2");
    assert!(gone.len() == 1 && gone[0].ends_with(": "), "{gone:?}");
    assert_eq!(seen(&b, who, "hud 4").len(), 1);
    load(&mut b.server.game_mut().host, "hud");
    b.players[who].seen.clear();
    b.run(3.0);
    assert!(seen(&b, who, "hud").is_empty());
    b.expect(who, "say /show c,0,0", "hud 4", "I am c");
    b.finish();
}

const BACK: &str = r#"
from cs16 import Rewind
past = Rewind(seconds=10)

@mod.chat_command("/back")
def back(player, args):
    past.back(float(args), speed=4)
"#;

#[test]
fn a_text_ends_on_time_when_the_game_goes_back() {
    let mut b = server();
    let host = &mut b.server.game_mut().host;
    host.load_python_source("back", "back.py", &plugin("back", BACK), None)
        .unwrap();
    let who = b.join("Tester", 1, false);
    b.run(4.0);
    b.expect(who, "say /show a,0,3", "hud 4", "I am a");
    // This takes half a second.
    b.send(who, "say /back 2");
    b.run(2.0);
    b.expect(who, "say /show b,0,0", "hud 3", "I am b");
    b.run(1.5);
    b.expect(who, "say /show c,0,0", "hud 4", "I am c");
    b.finish();
}

#[test]
fn nonsense_is_refused() {
    let body = r#"
from cs16 import Hud

def refused(call, why):
    try:
        call()
        note("done")
    except ValueError as e:
        note("ok" if why in str(e) else str(e))

@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    refused(lambda: Hud("a", x=3).show(p, "x"), "a place from 0 to 1")
    refused(lambda: Hud("a", effect="fire").show(p, "x"), "flicker")
    refused(lambda: Hud("a", fade_in=-1).show(p, "x"), "0 to 60")
    refused(lambda: Hud("a", color=5).show(p, "x"), "a color")
    refused(lambda: Hud("").show(p, "x"), "a name of 1")
    refused(lambda: Hud("a").show(p, "x" * 512), "511 bytes")
    refused(lambda: Hud("a").show(p, "x", seconds=0), "a time above 0")
    refused(lambda: Hud("a").show(20, "x"), "a player who is in the game")
    note(f"{Hud('a').show(p, 'bots see nothing')}")
"#;
    let told = said(&[("refused", body)], 1, 2.5);
    assert_eq!(told[0], "ok ok ok ok ok ok ok ok False");
}

/// `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_have_huds() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities", "messages""#;
        let host = host_with_wasm(id, permissions, wasm);
        let mut b = Bench::with_host(host, &[], ServerAssets::default());
        let who = b.join("Tester", 1, false);
        b.run(3.0);
        b.expect_seen(who, id, "hud 4 at 0.50 0.10", "hello");
        b.expect_seen(who, id, "hud 4 at 0.50 0.10", ": ");
        b.finish();
    }
}
