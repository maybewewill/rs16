//! Entities and traces: calls that the server answers in the middle of a callback.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, plugin, said};

const LIFE: &str = r#"
@mod.timer(0.3, repeat=False)
def life():
    e = mod.create_entity("info_target")
    e.origin = (100, 0, 0)
    e.netname = "crate"
    e.fuser1 = 2.5
    e.iuser2 = -7
    e.euser1 = e
    e.angles = (0, 90, 0)
    e.set_size((-8, -8, -8), (8, 8, 8))
    note(f"{e.classname} {e.origin[0]:.0f} {e.netname} {e.fuser1} {e.iuser2} {e.euser1 == e} {e.angles[1]:.0f}")
    note(str(e.absmax[0] >= 108))
    note(str(len([x for x in mod.entities("info_target") if x == e])))
    near = mod.entities_in_sphere((90, 0, 0), 50, "info_target")
    far = mod.entities_in_sphere((900, 0, 0), 50, "info_target")
    note(f"{near == [e]} {far == []}")
    e.remove()
    note(str(e.valid))
    try:
        e.netname = "ghost"
    except ValueError as why:
        note("gone" if "not there any more" in str(why) else str(why))
    other = mod.create_entity("info_target")
    note(str(other == e))
"#;

#[test]
fn an_entity_lives_and_dies_in_one_callback() {
    let life = said(&[("life", LIFE)], 0, 1.0);
    assert_eq!(
        life[0],
        "info_target 100 crate 2.5 -7 True 90 True 1 True True False gone False"
    );
}

const TRACE: &str = r#"
@mod.timer(2.0, repeat=False)
def look():
    a, b = mod.create_entity("info_target"), mod.players()[0].entity
    a.solid = 2
    a.set_size((-16, -16, -36), (16, 16, 36))
    a.origin = (200, 0, 500)
    t = mod.trace_line((0, 0, 500), (400, 0, 500))
    note(f"{t.entity == a} {0.4 < t.fraction < 0.5} {t.normal[0]:.0f} {t.start_solid}")
    t = mod.trace_line((0, 0, 500), (400, 0, 500), ignore=1)
    note(f"{t.entity} {t.fraction}")
    t = mod.trace_line((0, 0, 500), (400, 0, 500), skip=a)
    note(f"{t.entity}")
    b.origin = (200, 0, 500)
    t = mod.trace_hull((0, 0, 500), (400, 0, 500), 1, skip=a)
    note(f"{t.entity == b} {t.end[0]:.0f}")
"#;

#[test]
fn a_trace_says_what_it_hit() {
    let seen = said(&[("look", TRACE)], 2, 1.0);
    let words: Vec<&str> = seen[0].split(' ').collect();
    assert_eq!(
        words[..8],
        ["True", "True", "-1", "False", "None", "1.0", "None", "True"]
    );
    let end: f32 = words[8].parse().unwrap();
    assert!((165.0..170.0).contains(&end), "{end}");
}

const MANY: &str = r#"
@mod.timer(0.5, repeat=False)
def many():
    crates = [mod.create_entity("info_target") for _ in range(100)]
    rows = [(e, (30.0 * i, 0, 500), 2, "crate %d" % i) for i, e in enumerate(crates)]
    note(str(mod.set_entities(["origin", "solid", "netname"], rows)))
    for e in crates:
        e.set_size((-8, -8, -8), (8, 8, 8))
    note(f"{crates[99].origin} {crates[7].netname}")

    lines = [((30.0 * i, 0, 600), (30.0 * i, 0, 400)) for i in range(101)]
    hits = mod.trace_lines(lines)
    one = mod.trace_line(*lines[3])
    note(str(all(t.entity == e and 508 <= t.end[2] < 508.1 for t, e in zip(hits, crates))))
    note(f"{len(hits)} {hits[100].entity} {hits[3].fraction == one.fraction}")
    note(str(mod.trace_lines(lines[:2], skip=crates[0])[0].entity))

    crates[5].remove()
    gone = mod.set_entities(["health"], [(e, 10 + i) for i, e in enumerate(crates)])
    note(f"{gone == [crates[5]]} {crates[4].health} {crates[6].health}")

    for call in (lambda: mod.set_entities(["health"], [(crates[0], 1, 2)]),
                 lambda: mod.set_entities(["healt"], []),
                 lambda: mod.set_entities(["origin"], [(crates[0], 7)]),
                 lambda: mod.trace_lines([(1, 2, 3)]),
                 lambda: mod.trace_lines([((1, 2, 3), 4)])):
        try:
            call()
            note("done")
        except ValueError as error:
            note(str(error))
"#;

/// A plugin with many entities sets and traces them with one call, as if it did one after another.
#[test]
fn many_at_once_is_the_same_as_one_after_another() {
    let seen = said(&[("many", MANY)], 0, 1.0);
    let wanted = [
        "[]",
        "(2970.0, 0.0, 500.0) crate 7",
        "True",
        "101 None True",
        "None",
        "True 14.0 16.0",
        "a row is an entity and 1 values",
        "an entity has no field `healt`",
        "in a row, value 2 must be three numbers",
        "trace_lines(): lines must be a list of starts and ends",
        "in a line, value 2 must be three numbers",
    ];
    assert_eq!(seen[0], wanted.join(" "));
}

/// The example of the modding guide, asked for by a timer instead of a player's chat.
#[test]
fn the_example_of_the_guide_works() {
    let guide = include_str!("../../../docs/MODDING.md");
    let from = guide.find("@mod.chat_command(\"/lamp\")").unwrap();
    let example = &guide[from..from + guide[from..].find("```").unwrap()];
    let body = format!(
        r#"
{example}
def lamps():
    return [e for e in mod.entities("info_target") if e.model == "models/w_c4.mdl"]

@mod.timer(2.0, repeat=False)
def ask():
    lamp(mod.players()[0], "")
    note(f"{{len(lamps())}} {{lamps()[0].owner == mod.players()[0].entity}}")

@mod.timer(8.0, repeat=False)
def later():
    note(str(len(lamps())))

@mod.hook("server_activate", phase="post")
def set_up(ev):
    note(str(mod.create_entity("info_target") is not None))
"#
    );
    let seen = said(&[("guide", &body)], 1, 7.5);
    assert_eq!(seen[0], "True 1 True 0");
}

const REFUSED: &str = r#"
def refused(what, why):
    try:
        what()
        note("done")
    except ValueError as error:
        note("ok" if why in str(error) else str(error))

@mod.timer(2.0, repeat=False)
def wrong():
    e = mod.create_entity("info_target")
    def model(): e.model = "models/not_there.mdl"
    def number(): e.modelindex = 499
    def brush(): e.solid = 4
    def fly(): e.movetype = 77
    def kind(): e.fuser1 = "x"
    def world(): mod.entity(0).key_value("a", "b"); mod.entity(0).spawn()
    refused(model, "precache_model")
    refused(number, "only read")
    refused(brush, "brush")
    refused(fly, "0 to 13")
    refused(kind, "a number")
    refused(world, "respawn")
    e.model = "models/w_ak47.mdl"
    note(f"{e.model} {e.modelindex > 0}")
    p = mod.players()[0].entity
    p.flags = 0
    note(str(p.flags & 8 != 0))
"#;

#[test]
fn what_would_hurt_the_clients_is_refused() {
    let wrong = said(&[("wrong", REFUSED)], 1, 1.0);
    assert_eq!(wrong[0], "ok ok ok ok ok ok models/w_ak47.mdl True True");
}

const NO_PERMISSION: &str = r#"
from cs16 import mod
@mod.info(id="poor", version="1.0.0", permissions=["timers", "storage"])
def _meta():
    pass
@mod.timer(0.3, repeat=False)
def look():
    for call in (lambda: mod.create_entity("info_target"),
                 lambda: mod.entity(0).netname,
                 lambda: mod.trace_line((0, 0, 0), (1, 1, 1))):
        try:
            call()
        except PermissionError as why:
            mod.storage.set("said", mod.storage.get("said", "") + str(why).split("'")[1] + " ")
"#;

#[test]
fn live_calls_need_their_permission() {
    let mut b = Bench::new(&[("poor", NO_PERMISSION)]);
    b.run(1.0);
    let said = b.stored("poor", "said");
    assert_eq!(said.as_deref(), Some("entities entities traces "));
}

const EARLY: &str = r#"
found = mod.entities_in_sphere((0, 0, 0), 10)
"#;

#[test]
fn a_live_call_while_the_plugin_is_loaded_says_what_to_do() {
    let mut host = cs_mod_host::ServerModHost::new();
    cs_mod_py::attach_python_runtime(&mut host);
    let error = host.load_python_source("early", "early.py", &plugin("early", EARLY), None);
    let error = error.expect_err("no engine yet").to_string();
    assert!(error.contains("not while the plugin is loaded"), "{error}");
}

const ALL: &str = r#""entities", "traces", "timers", "storage""#;

/// The entity the plugin asked for while it was loaded is there, and then the scenario.
const SCENARIO: &str = "1 100 crate -7 true true true true false \
                        the entity 33 is not there any more";

/// `SCENARIO` whatever place the entity had.
fn is_scenario(said: &str) {
    let words = |text: &str| -> Vec<String> {
        let words = text.split(' ').map(str::to_string);
        words
            .enumerate()
            .filter(|(n, _)| *n != 11)
            .map(|(_, w)| w)
            .collect()
    };
    assert_eq!(words(said), words(SCENARIO), "{said}");
}

#[test]
fn a_rust_plugin_can_do_the_same() {
    let wasm = rust_plugin("live_rs");
    let mut b = Bench::with_host(host_with_wasm("live_rs", ALL, wasm.clone()));
    b.run(1.0);
    assert!(b.active("live_rs"));
    is_scenario(&b.stored("live_rs", "said").unwrap());
    // It heard of its own entity when its callback was over, not in the middle of it.
    let heard = b.stored("live_rs", "heard");
    assert_eq!(heard.as_deref(), Some("while idle"));

    let mut b = Bench::with_host(host_with_wasm("live_rs", r#""timers", "storage""#, wasm));
    b.run(1.0);
    let said = b.stored("live_rs", "said");
    assert_eq!(
        said.as_deref(),
        Some("missing required permission 'entities'")
    );
}

#[test]
fn a_go_plugin_can_do_the_same() {
    let mut b = Bench::with_host(host_with_wasm("live_go", ALL, go_plugin("live_go")));
    b.run(1.0);
    assert!(b.active("live_go"));
    is_scenario(&b.stored("live_go", "said").unwrap());
}
