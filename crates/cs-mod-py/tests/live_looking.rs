//! What tools for plugin authors look up: textures, who made an entity, how long plugins take.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin, said, walls};

const TEXTURE: &str = r#"
@mod.timer(0.3, repeat=False)
def look():
    here, below = (-608, -64, 40), (-608, -64, -40)
    note(str(mod.trace_texture(here, below)))
    note(str(mod.trace_texture(here, (-608, -64, 20))))
    # A wall that moves is asked for itself, where it is now.
    wall = mod.create_entity("func_wall")
    wall.model = "*1"
    note(str(mod.trace_texture(here, below, wall)))
    box = mod.create_entity("info_target")
    note(str(mod.trace_texture(here, below, box)))
    box.remove()
    for wrong in (lambda: mod.trace_texture(here, below, box), lambda: mod.trace_texture(1, 2)):
        try:
            wrong()
        except (ValueError, TypeError) as why:
            note(f"{why}.")
"#;

#[test]
fn a_line_finds_the_texture_of_the_world() {
    let mut b = Bench::on_map(host_with(&[("look", &plugin("look", TEXTURE))]), walls());
    b.run(1.0);
    assert!(b.active("look"));
    assert_eq!(
        b.stored("look", "said").as_deref(),
        Some(
            "RH_SPAWNCT None None None the entity 53 is not there any more. \
             trace_texture(): start must be three numbers. "
        )
    );
}

const MAKE: &str = r#"
@mod.timer(0.2, repeat=False)
def make():
    mod.create_entity("info_target").targetname = "mine"
"#;

const ASK: &str = r#"
# The clock starts at 1.
@mod.timer(2.0, repeat=False)
def ask():
    for name in ("mine", "from_amxx"):
        note(str([e.maker() for e in mod.entities("info_target") if e.targetname == name]))
    note(str(mod.entities("info_player_start")[0].maker()))
    # The next one in the same place is of somebody else.
    old = [e for e in mod.entities("info_target") if e.targetname == "mine"][0]
    old.remove()
    note(mod.create_entity("info_target").maker())
"#;

#[test]
fn an_entity_knows_the_plugin_that_made_it() {
    let (make, ask) = (plugin("make", MAKE), plugin("ask", ASK));
    let mut host = host_with(&[("make", &make), ("ask", &ask)]);
    let amxx = include_bytes!("fixtures/shared_state.amxx");
    host.load_amxx_plugin("shared_state.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host);
    b.run(1.5);
    assert_eq!(
        b.stored("ask", "said").as_deref(),
        Some("['make'] ['shared_state.amxx'] None ask ")
    );
}

/// `slow` asks `quick` for something in each of its calls: that time is not counted twice.
const SLOW: &str = r#"
@mod.timer(0.1)
def work():
    mod.create_entity("info_target").remove()
    sum(range(3000))
"#;

const QUICK: &str = r#"
@mod.hook("eng_create_entity", phase="post")
def seen(ev):
    sum(range(30000))
"#;

const WATCH: &str = r#"
asked = 0

@mod.timer(0.1)
def ask():
    global asked
    asked += 1
    calls = mod.call_times()
    if asked == 1:
        note(str(calls))
    if asked == 25:
        row = {c.plugin + " " + c.what: c for c in calls}
        slow, quick = row["slow timer"], row["quick eng_create_entity"]
        note(f"{slow.calls in (9, 10, 11)} {quick.calls == slow.calls}")
        note(f"{quick.ms > slow.ms > 0} {quick.worst > quick.ms} {calls[0].plugin}")
"#;

#[test]
fn the_times_say_who_is_slow() {
    let all = [("slow", SLOW), ("quick", QUICK), ("watch", WATCH)];
    let notes = said(&all, 0, 3.0);
    assert_eq!(notes[2], "None True True True True quick");
}

#[test]
fn the_functions_of_an_amxx_plugin_are_in_the_times() {
    let body = "@mod.timer(0.1)\ndef ask():\n    for c in mod.call_times() or []:\n        if \
                c.plugin == 'shared_state.amxx':\n            mod.storage.set(c.what, \
                str(c.calls))\n";
    let mut host = host_with(&[("ask", &plugin("ask", body))]);
    let amxx = include_bytes!("fixtures/shared_state.amxx");
    host.load_amxx_plugin("shared_state.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host);
    b.run(4.0);
    for function in ["make", "look"] {
        assert_eq!(
            b.stored("ask", function).as_deref(),
            Some("1"),
            "{function}"
        );
    }
}

#[test]
fn a_rust_and_a_go_plugin_look_at_the_same() {
    let rights = r#""entities", "traces", "timers", "storage""#;
    let rust = r#"Some("RH_SPAWNCT") None ["make"] true Some(("timer", 1, true))"#;
    let go = r#"RH_SPAWNCT "" make "" <nil> timer 1 true"#;
    for (id, wasm, wanted) in [
        ("looking_rs", rust_plugin("looking_rs"), rust),
        ("looking_go", go_plugin("looking_go"), go),
    ] {
        let mut host = host_with_wasm(id, rights, wasm);
        host.load_python_source("make", "make.py", &plugin("make", MAKE), None)
            .unwrap();
        let mut b = Bench::on_map(host, walls());
        b.run(3.0);
        assert!(b.active(id));
        assert_eq!(b.stored(id, "said").as_deref(), Some(wanted), "{id}");
    }
}
