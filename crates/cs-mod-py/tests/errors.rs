//! An error ends the callback it is in, not the plugin.

mod bench;

use bench::{Bench, host_with, logged};
use cs_mod_host::ModStatus;

fn about(lines: &[String], id: &str) -> Vec<String> {
    let tag = format!("[{id}]");
    lines.iter().filter(|l| l.contains(&tag)).cloned().collect()
}

fn status(b: &Bench, id: &str) -> ModStatus {
    let mods = b.server.game().host.list_mods();
    mods.into_iter().find(|m| m.id == id).unwrap().status
}

const ONE_PLAYER: &str = r#"
from cs16 import mod

@mod.info(id="one", version="1.0.0", permissions=["entities", "timers", "storage"])
def _meta():
    pass

calls = [0]

@mod.hook("player_post_think", phase="post")
def first(ev):
    if ev.player.slot != 1:
        return
    calls[0] += 1
    if 10 < calls[0] <= 50:
        ev.player.set_armor(77)
        ev.player.no_such_thing()

@mod.hook("player_post_think", phase="post")
def second(ev):
    mod.storage.set("second" + str(ev.player.slot), "yes")
    if ev.player.armor == 77:
        mod.storage.set("armored", str(ev.player.slot))
"#;

#[test]
fn an_error_for_one_player_leaves_the_others_alone() {
    let (b, lines) = logged(|| {
        let mut b = Bench::new(&[("one", ONE_PLAYER)]);
        b.add_bots(3);
        b.run(8.0);
        b
    });
    assert!(b.active("one"));
    for slot in 0..3 {
        let key = format!("second{slot}");
        assert_eq!(b.stored("one", &key).as_deref(), Some("yes"), "slot {slot}");
    }
    let armored = b.stored("one", "armored");
    assert_eq!(
        armored.as_deref(),
        Some("1"),
        "what it did before the error stays done"
    );
    let about = about(&lines, "one");
    assert_eq!(about.len(), 2, "the error, then how many more: {about:#?}");
    for part in ["one.py", "line 17", "no_such_thing"] {
        assert!(about[0].contains(part), "no {part:?} in {}", about[0]);
    }
    assert!(about[1].contains("39 more"), "{}", about[1]);
}

const TIMER: &str = r#"
from cs16 import mod

@mod.info(id="clock", version="1.0.0", permissions=["entities", "timers", "storage"])
def _meta():
    pass

count = [0]

@mod.timer(0.5)
def tick():
    count[0] += 1
    mod.storage.set("count", str(count[0]))
    if count[0] == 2:
        raise ValueError("only once")
"#;

#[test]
fn an_error_in_a_timer_keeps_the_timer() {
    let mut b = Bench::new(&[("clock", TIMER)]);
    b.run(3.2);
    assert!(b.active("clock"));
    let count: i32 = b.stored("clock", "count").unwrap().parse().unwrap();
    assert!(count >= 5, "{count}");
}

const FLOOD: &str = r#"
from cs16 import mod

@mod.info(id="flood", version="1.0.0", permissions=["entities", "storage"])
def _meta():
    pass

@mod.hook("start_frame", phase="post")
def frame(ev):
    raise ValueError("always")
"#;

const QUIET: &str = r#"
from cs16 import mod

@mod.info(id="quiet", version="1.0.0", permissions=["entities"])
def _meta():
    pass
"#;

#[test]
fn a_flood_of_errors_pauses_the_plugin() {
    let (mut b, lines) = logged(|| {
        let mut b = Bench::new(&[("flood", FLOOD), ("quiet", QUIET)]);
        b.run(0.7);
        assert!(b.active("flood"), "70 errors are not too many");
        b.run(3.0);
        b
    });
    assert_eq!(status(&b, "flood"), ModStatus::Paused);
    assert!(b.active("quiet"));
    let about = about(&lines, "flood");
    assert_eq!(about.len(), 2, "{about:#?}");
    assert!(about[1].contains("paused") && about[1].contains("mod_reload flood"));
    assert!(b.server.game_mut().host.unpause_mod("flood"));
    b.run(0.5);
    assert!(b.active("flood"), "it starts from zero");
}

/// Counts the frames in its memory, and breaks in every frame from the `$at`th on.
fn breaks(id: &str, at: u32) -> cs_mod_host::LoadedPackage {
    let manifest = format!(
        "id = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\napi_version = 2\nside = \"server\"\n\
         entry_server = \"server.wasm\"\npermissions = [\"storage\"]\n"
    );
    let wat = format!(
        r#"(module
            (import "cs16_mod" "hook_register" (func $reg (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (global $frames (mut i32) (i32.const 0))
            (func (export "cs_mod_init") (result i32)
                (drop (call $reg (i32.const 11) (i32.const 1) (i32.const 0)))
                (i32.const 0))
            (func (export "cs_mod_hook") (param i32 i32) (result i32)
                (global.set $frames (i32.add (global.get $frames) (i32.const 1)))
                (if (i32.ge_u (global.get $frames) (i32.const {at})) (then (unreachable)))
                (i32.const 0)))"#
    );
    cs_mod_host::LoadedPackage {
        manifest: cs_mod_api::ModManifest::parse_toml(&manifest).unwrap(),
        server_wasm: Some(wat.into_bytes()),
        client_wasm: None,
        client_bundle: None,
        assets: Default::default(),
        source_path: None,
    }
}

#[test]
fn a_module_that_trapped_is_started_again() {
    let (b, lines) = logged(|| {
        let mut host = host_with(&[]);
        host.load_package(breaks("seldom", 150)).unwrap();
        host.load_package(breaks("always", 2)).unwrap();
        let mut b = Bench::with_host(host);
        b.run(4.0);
        b
    });
    assert!(b.active("seldom"), "{:?}", status(&b, "seldom"));
    let seldom = about(&lines, "seldom");
    let again = seldom.iter().filter(|l| l.contains("started again"));
    assert_eq!(again.count(), 2, "{seldom:#?}");
    assert!(matches!(status(&b, "always"), ModStatus::Faulted(_)));
    let always = about(&lines, "always");
    let end = always.last().unwrap();
    assert!(end.contains("mod_reload always"), "{always:#?}");
    assert!(always.len() <= 8, "{always:#?}");
}

const WAITS: &str = r#"
from cs16 import mod

@mod.info(id="waits", version="1.0.0", permissions=["entities", "timers", "storage"])
def _meta():
    pass

@mod.timer(0.2, repeat=False)
def blink():
    mod.storage.set("blink", "ran")
    for _ in range(3):
        yield 1.0
    x = yield

@mod.timer(0.2, repeat=False)
def works():
    mod.storage.set("works", "ran")
"#;

/// Python makes a generator of such a function and runs nothing of it.
#[test]
fn a_function_with_a_yield_is_named_when_the_plugin_is_loaded() {
    let (host, lines) = logged(|| host_with(&[("waits", WAITS)]));
    let told = about(&lines, "waits");
    let told: Vec<_> = told.iter().filter(|l| l.contains("yield")).collect();
    assert_eq!(told.len(), 1, "{lines:#?}");
    for part in ["waits.py:12", "`blink`", "mod.after", "Scheduler"] {
        assert!(told[0].contains(part), "{part}: {}", told[0]);
    }
    let mut b = Bench::with_host(host);
    b.run(1.0);
    assert!(b.active("waits"));
    assert_eq!(b.stored("waits", "works").as_deref(), Some("ran"));
    assert_eq!(b.stored("waits", "blink"), None);
}
