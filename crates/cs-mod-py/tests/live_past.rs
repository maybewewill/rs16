//! `Rewind`: the game goes back in time for a plugin.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, plugin, said};

const BACK: &str = r#"
from cs16 import Rewind, Scheduler
past = Rewind(seconds=10)
tasks = Scheduler()

@mod.timer(6.0, repeat=False)
def start():
    one, two = mod.players()[0], mod.players()[1]
    one.money = 1234
    lamp = mod.create_entity("info_target")
    lamp.origin = (1.0, 0.0, 0.0)

    def change():
        one.money = 5000
        two.slay()
        lamp.origin = (2.0, 0.0, 0.0)
        note(f"{past.left()} {past.kept() > 3}")

    def back():
        went = past.back(2, speed=4)
        note(f"{2 <= went < 2.6} {past.back(1)}")

    def on_the_way():
        note(f"{0 < past.left() < 2.6}")

    def there():
        note(f"{past.left()} {one.money} {two.alive} {mod.time < 9}")
        # What a plugin made is its own: it stays as it is.
        note(str(lamp.origin[0]))

    tasks.after(2.0, change)
    tasks.after(2.5, back)
    tasks.after(2.7, on_the_way)
    tasks.after(4.0, there)
"#;

#[test]
fn the_game_goes_back_and_the_tasks_go_on() {
    let words = said(&[("back", BACK)], 2, 11.0);
    assert_eq!(words[0], "None True True None True None 1234 True True 2.0");
}

const OWN: &str = r#"
from cs16 import Rewind
past = Rewind(seconds=10)
lamps = []

@mod.timer(1.5, repeat=False)
def start():
    for name in ("moved", "gone", "stays"):
        lamp = mod.create_entity("info_target")
        lamp.targetname, lamp.origin = name, (1.0, 0.0, 0.0)
        lamp.tie()
        if name != "stays":
            lamp.goes_back()
        lamps.append(lamp)

@mod.timer(4.0, repeat=False)
def change():
    lamps[0].origin = lamps[2].origin = (2.0, 0.0, 0.0)
    lamps[1].remove()

@mod.timer(4.5, repeat=False)
def back():
    note(f"{lamps[1].valid} {past.back(1.5, speed=4) is not None}")

@mod.hook("rewound", phase="post")
def there(ev):
    note(" ".join(str(lamp.origin[0]) for lamp in lamps))
    note(lamps[1].maker())
"#;

/// What a plugin made goes back when it is asked to, and is there again when it was removed.
#[test]
fn an_entity_of_a_plugin_goes_back_with_the_game() {
    let mut b = Bench::new(&[("own", &bench::plugin("own", OWN))]);
    b.add_bots(1);
    b.run(6.0);
    assert_eq!(
        b.stored("own", "said").unwrap(),
        "False True 1.0 1.0 2.0 own "
    );
    b.server.game_mut().host.unload_mod("own");
    b.run(0.1);
    let mut all = b.server.edicts().iter_live();
    assert!(
        all.all(|(_, e)| e.vars.targetname.is_empty()),
        "is still tied"
    );
}

const HEARD: &str = r#"
@mod.hook("rewound", phase="post")
def heard(ev):
    note(f"{2 <= ev.seconds < 2.6} {mod.players()[0].money} {mod.time < 7}")
"#;

/// Every plugin is told, a moment after the game is what it was.
#[test]
fn all_plugins_hear_that_the_game_went_back() {
    let words = said(&[("back", BACK), ("other", HEARD)], 2, 11.0);
    assert_eq!(words[1], "True 1234 True");
}

const WRONG: &str = r#"
from cs16 import Rewind

def refused(what):
    try:
        what()
        note("done")
    except (ValueError, TypeError) as why:
        note(str(why).replace(" ", "_"))

past = Rewind()

@mod.timer(2.0, repeat=False)
def start():
    refused(lambda: Rewind(seconds=61))
    refused(lambda: Rewind(6, 7))
    refused(lambda: past.back(0))
    refused(lambda: past.back(1, speed=-1))
    refused(lambda: past.watch(mod.players()[0], None, 1))
"#;

#[test]
fn nonsense_is_refused() {
    let wrong = said(&[("wrong", WRONG)], 1, 3.0);
    let words: Vec<&str> = wrong[0].split(' ').collect();
    assert!(words[0].contains("from_0_to_60"), "{words:?}");
    assert!(words[1].contains("at_most_1_argument"), "{words:?}");
    assert!(words[2].contains("above_0"), "{words:?}");
    assert!(words[3].contains("above_0"), "{words:?}");
    assert!(words[4].contains("through_must_be_an_entity"), "{words:?}");
}

const KEEPS: &str = r#"
from cs16 import Rewind
past = Rewind(seconds=20)
"#;

/// How many seconds the engine could go back.
fn kept(b: &mut Bench) -> f64 {
    b.server.outside_frame(|_, eng| eng.past_kept())
}

#[test]
fn a_plugin_that_goes_takes_its_past_along() {
    let mut b = Bench::new(&[]);
    b.run(2.0);
    assert_eq!(kept(&mut b), 0.0, "nobody asked for it");
    let host = &mut b.server.game_mut().host;
    host.load_python_source("keeps", "keeps.py", &plugin("keeps", KEEPS), None)
        .unwrap();
    b.run(3.0);
    assert!(kept(&mut b) > 2.0);
    // Loaded anew: what it made must not come back without it, so the past begins now.
    let host = &mut b.server.game_mut().host;
    host.load_python_source("keeps", "keeps.py", &plugin("keeps", KEEPS), None)
        .unwrap();
    b.run(1.0);
    assert!((0.4..1.1).contains(&kept(&mut b)));
    b.change_map();
    b.run(1.5);
    assert!((0.9..1.6).contains(&kept(&mut b)), "it still wants it");
    assert!(b.server.game_mut().host.unload_mod("keeps"));
    b.run(1.0);
    assert_eq!(kept(&mut b), 0.0);
}

const ALL: &str = r#""entities", "timers", "storage""#;
/// `past_rs` and `past_go` do the same.
const SCENARIO: &str = "false false false true true false true true \
                        argument 1 must be a time in seconds, from 0 to 60";

fn plays(id: &str, wasm: Vec<u8>) -> String {
    let mut b = Bench::with_host(host_with_wasm(id, ALL, wasm));
    b.add_bots(2);
    b.run(8.0);
    assert!(b.active(id));
    b.stored(id, "said").unwrap()
}

#[test]
fn a_rust_plugin_can_do_the_same() {
    assert_eq!(plays("past_rs", rust_plugin("past_rs")), SCENARIO);
}

#[test]
fn a_go_plugin_can_do_the_same() {
    assert_eq!(plays("past_go", go_plugin("past_go")), SCENARIO);
}
