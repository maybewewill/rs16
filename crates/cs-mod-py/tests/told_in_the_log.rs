//! Mistakes of a plugin are on the server's console, and what it asks for while it is loaded is done.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm};
use bench::{Bench, logged};
use cs_mod_host::ModStatus;

const ONLY_PEOPLE: &str = r#"
from cs16 import mod

@mod.info(id="people", version="1.0.0", permissions=["entities", "timers", "storage"])
def _meta():
    pass

@mod.timer(0.5)
def tick():
    for p in mod.players():
        if not p.is_bot:
            p.set_godmode(True)
    mod.storage.set("bots", " ".join([str(p.is_bot) for p in mod.players()]))
"#;

#[test]
fn a_plugin_knows_bots() {
    let mut b = Bench::new(&[("people", ONLY_PEOPLE)]);
    b.add_bots(3);
    b.run(1.5);
    assert!(b.active("people"));
    assert_eq!(
        b.stored("people", "bots").as_deref(),
        Some("True True True")
    );
}

const MISTAKE: &str = r#"
from cs16 import mod

@mod.info(id="mistake", version="1.0.0", permissions=["entities", "timers"])
def _meta():
    pass

@mod.timer(0.5)
def tick():
    for p in mod.players():
        if not p.is_bto:
            p.set_godmode(True)
"#;

/// Before, `p.is_bto` was a method object, which is true: nothing happened and nobody was told.
#[test]
fn a_name_that_does_not_exist_is_an_error_with_its_line() {
    let ((), lines) = logged(|| {
        let mut b = Bench::new(&[("mistake", MISTAKE)]);
        b.add_bots(1);
        b.run(3.0);
        assert!(b.active("mistake"), "it goes on");
    });
    let about: Vec<&String> = lines.iter().filter(|l| l.contains("[mistake]")).collect();
    assert_eq!(about.len(), 1, "once: {lines:#?}");
    for part in [
        "mistake.py",
        "line 11",
        "'player' has no attribute 'is_bto'",
    ] {
        assert!(about[0].contains(part), "no {part:?} in {}", about[0]);
    }
}

const NO_PERMISSION: &str = r#"
from cs16 import mod

@mod.info(id="poor", version="1.0.0", permissions=["timers"])
def _meta():
    pass

@mod.timer(0.5)
def tick():
    mod.set_cvar("sv_gravity", "100")
"#;

#[test]
fn a_refused_permission_is_named() {
    let ((), lines) = logged(|| Bench::new(&[("poor", NO_PERMISSION)]).run(2.0));
    let named = |l: &String| l.contains("[poor]") && l.contains("cvars") && l.contains("line 10");
    assert!(lines.iter().any(named), "{lines:#?}");
}

const AT_THE_START: &str = r#"
from cs16 import mod

@mod.info(id="start", version="1.0.0", permissions=["cvars", "storage", "timers"])
def _meta():
    pass

def on_init():
    mod.set_cvar("sv_gravity", "300")
    mod.storage.set("STEAM_0:1:23", "kept")

@mod.timer(0.2)
def tick():
    mod.storage.set("gravity", mod.cvar("sv_gravity"))
"#;

/// Before, both were dropped without a word.
#[test]
fn what_a_plugin_does_while_it_is_loaded_happens() {
    let mut b = Bench::new(&[("start", AT_THE_START)]);
    b.run(0.5);
    assert_eq!(b.stored("start", "gravity").as_deref(), Some("300"));
    assert_eq!(b.stored("start", "STEAM_0:1:23").as_deref(), Some("kept"));
}

const SLOW: &str = r#"
import json
from cs16 import mod

@mod.info(id="slow", version="1.0.0", permissions=["timers", "storage"])
def _meta():
    pass

words = ["word"] * 20000

@mod.timer(0.3)
def busy():
    for i in range(100):
        json.dumps(words)
    mod.storage.set("ready", "yes")

@mod.timer(0.1)
def quick():
    pass
"#;

/// It is not cut, only named: once in a minute, with the function.
#[test]
fn a_call_that_holds_the_server_up_is_named() {
    let (b, lines) = logged(|| {
        let mut b = Bench::new(&[("slow", SLOW)]);
        b.run(1.0);
        b
    });
    assert!(b.active("slow"));
    assert_eq!(b.stored("slow", "ready").as_deref(), Some("yes"));
    let named: Vec<_> = lines.iter().filter(|l| l.contains("[slow]")).collect();
    assert_eq!(named.len(), 1, "{named:?}");
    assert!(named[0].starts_with("[slow] timer busy took "), "{named:?}");
    assert!(named[0].contains(" ms; the server stands still"));
}

#[test]
fn a_go_loop_without_an_end_is_cut() {
    let wasm = go_plugin("endless_go");
    let (mut b, lines) = logged(|| {
        let host = host_with_wasm("endless", "\"timers\", \"storage\"", wasm);
        let mut b = Bench::with_host(host);
        b.run(0.8);
        b
    });
    let of_it: Vec<_> = lines.iter().filter(|l| l.contains("[endless]")).collect();
    assert!(of_it.iter().any(|l| l.contains("fuel")), "{of_it:#?}");
    assert_eq!(b.stored("endless", "ended"), None);
    // It is started again some times, and then it stays off.
    b.run(5.0);
    assert!(
        matches!(b.status("endless"), Some(ModStatus::Faulted(_))),
        "{:?}",
        b.status("endless")
    );
}

#[test]
fn a_changed_cvar_is_on_the_console_for_developers() {
    let ((), lines) = logged(|| {
        let mut b = Bench::new(&[]);
        for line in ["mp_c4timer 33", "developer 1", "mp_c4timer 44"] {
            let _ = b.server.console_command(line);
        }
    });
    let told = |value: &str| {
        let line = format!("\"mp_c4timer\" changed to \"{value}\"");
        lines.iter().any(|l| l.contains(&line))
    };
    assert_eq!([told("33"), told("44")], [false, true], "{lines:#?}");
}
