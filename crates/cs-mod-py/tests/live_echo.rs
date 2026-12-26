//! Plugins that hear of what follows from their own answers, in ways that never end by themselves.

mod bench;

use std::time::Instant;

use bench::{host_with, logged, play_on, plugin};
use cs_mod_host::ServerModHost;

/// Its functions do what the others hear of.
const LIB: &str = r#"
def on_init():
    mod.precache_sound("own/a.wav")

@mod.export_fn("lib_play")
def play():
    for i in range(2):
        mod.emit_sound(mod.players()[0], "own/a.wav")

@mod.export_fn("lib_again")
def again():
    mod.call_fn("lib_play")

@mod.export_fn("lib_pay")
def pay():
    mod.players()[0].set_money(1000)

@mod.export_fn("lib_drop")
def drop():
    p = mod.players()[0]
    for i in range(2):
        p.give_item("weapon_ak47")
        p.drop_slot(1)
"#;

/// The first sound comes from a plugin that nobody's answer has called.
const FIRST: &str = r#"
@mod.timer(1.5, repeat=False)
def go():
    mod.emit_sound(mod.players()[0], "own/a.wav")
"#;

fn rpc(id: &str, body: &str) -> String {
    plugin(id, body).replace("\"timers\"", "\"timers\", \"rpc\"")
}

fn host(plugins: &[(&str, &str)]) -> ServerModHost {
    let sources: Vec<String> = plugins.iter().map(|(id, body)| rpc(id, body)).collect();
    let named = plugins.iter().zip(&sources);
    host_with(&named.map(|(p, s)| (p.0, s.as_str())).collect::<Vec<_>>())
}

fn said(plugins: &[(&str, &str)]) -> Vec<String> {
    play_on(host(plugins), plugins, 1, 3.5)
}

/// Asks for `call` when it hears of `hook`, and stops the test at 20000.
fn caller(hook: &str, only: &str, call: &str) -> String {
    format!(
        r#"
heard = {{"n": 0}}

@mod.hook("{hook}", 0{only})
def before(e):
    if "{hook}" == "entity_sound" and e.sample != "own/a.wav":
        return
    heard["n"] += 1
    if heard["n"] < 20000:
        {call}

@mod.timer(3.0, repeat=False)
def end():
    note(heard["n"])
"#
    )
}

#[test]
fn a_plugin_does_not_hear_what_another_one_plays_for_it() {
    for call in ["mod.call_fn(\"lib_play\")", "mod.call_fn(\"lib_again\")"] {
        let caller = caller("entity_sound", "", call);
        let said = said(&[("lib", LIB), ("caller", &caller), ("first", FIRST)]);
        assert_eq!(said[1], "1", "{call}");
    }
}

#[test]
fn a_plugin_does_not_hear_of_models_that_another_one_sets_for_it() {
    let caller = caller(
        "set_model",
        ", only=\"weaponbox\"",
        "mod.call_fn(\"lib_drop\")",
    );
    let first = "
@mod.timer(1.5, repeat=False)
def go():
    p = mod.players()[0]
    p.give_item(\"weapon_ak47\")
    p.drop_slot(1)
";
    let said = said(&[("lib", LIB), ("caller", &caller), ("first", first)]);
    // The first box, which gets two models from the game.
    assert_eq!(said[1], "2");
}

#[test]
fn plugins_of_amxx_do_not_hear_what_a_plugin_does_for_them() {
    let first = format!("{FIRST}    mod.players()[0].set_money(900)\n");
    let plugins = [("lib", LIB), ("first", first.as_str())];
    let mut host = host(&plugins);
    let amxx = include_bytes!("fixtures/echo.amxx");
    host.load_amxx_plugin("echo.amxx", amxx).unwrap();
    let (_, lines) = logged(|| play_on(host, &plugins, 1, 3.5));
    let told = lines.iter().find_map(|l| l.split_once("amxx "));
    let told = told.map(|(_, counts)| counts.trim_end_matches(['"', '\\', 'n']));
    let counts: Vec<u32> = told
        .into_iter()
        .flat_map(str::split_whitespace)
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(counts[0], 1, "{lines:#?}");
    // `register_event` hears of all messages; they double until the limit of a frame ends it.
    assert!((1..2 * 4096).contains(&counts[1]), "{counts:?}");
}

/// Each one answers all the others with two sounds: some hundred thousand calls.
#[test]
fn a_frame_has_a_limit_for_answers_to_answers() {
    let one = caller(
        "entity_sound",
        "",
        "mod.emit_sound(e.entity, \"own/a.wav\"); mod.emit_sound(e.entity, \"own/a.wav\")",
    );
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut plugins: Vec<(&str, &str)> = ids.iter().map(|id| (*id, one.as_str())).collect();
    plugins.extend([("lib", LIB), ("first", FIRST)]);
    let start = Instant::now();
    let (said, lines) = logged(|| said(&plugins));
    let calls: u32 = said[..8].iter().map(|n| n.parse::<u32>().unwrap()).sum();
    // The first frames stay below the limit, then one frame reaches it.
    assert!((5000..5600).contains(&calls), "{calls}");
    let told: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("in one frame"))
        .collect();
    assert_eq!(told.len(), 1, "{told:#?}");
    // Those of the last round of answers.
    let names = told[0]
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'));
    let names = names.unwrap().0.split(", ").filter(|id| ids.contains(id));
    assert!(names.count() > 1, "{told:#?}");
    assert!(start.elapsed().as_secs() < 60);
}

/// Two plugins that call each other's functions, and a third one that hears what comes of it and
/// calls them as well.
#[test]
fn functions_that_call_each_other_end_too() {
    let half = |own: &str, other: &str| {
        format!(
            r#"
calls = {{"n": 0}}

@mod.export_fn("{own}")
def play(deep):
    calls["n"] += 1
    mod.emit_sound(mod.players()[0], "own/a.wav")
    if deep > 0:
        mod.call_fn("{other}", deep - 1)

@mod.hook("entity_sound", 0)
def heard(e):
    if e.sample == "own/a.wav":
        mod.call_fn("{other}", 1)

@mod.timer(3.0, repeat=False)
def end():
    note(calls["n"] < 50)
"#
        )
    };
    let (one, two) = (half("one_play", "two_play"), half("two_play", "one_play"));
    let third = caller("entity_sound", "", "mod.call_fn(\"one_play\", 1)");
    let plugins = [
        ("lib", LIB),
        ("one", &one),
        ("two", &two),
        ("third", &third),
        ("first", FIRST),
    ];
    let (said, lines) = logged(|| said(&plugins));
    assert_eq!((said[1].as_str(), said[2].as_str()), ("True", "True"));
    assert!(said[3].parse::<u32>().unwrap() < 50, "{said:?}");
    assert!(
        !lines.iter().any(|l| l.contains("in one frame")),
        "{lines:#?}"
    );
}

/// 32 sounds in one frame, each answered with seven others that ten plugins hear.
#[test]
fn the_limit_is_far_above_a_busy_frame() {
    let busy = r#"
@mod.hook("entity_sound", 0)
def heard(e):
    if e.sample == "own/a.wav":
        for i in range(7):
            mod.emit_sound(e.entity, "own/b.wav")

def on_init():
    mod.precache_sound("own/b.wav")
"#;
    let hears = r#"
heard = {"n": 0}

@mod.hook("entity_sound", 1)
def after(e):
    if e.sample == "own/b.wav":
        heard["n"] += 1

@mod.timer(3.0, repeat=False)
def end():
    note(heard["n"])
"#;
    let first = FIRST.replace("mod.emit_sound(", "for i in range(32): mod.emit_sound(");
    let mut plugins = vec![("lib", LIB), ("busy", busy), ("first", first.as_str())];
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    plugins.extend(ids.map(|id| (id, hears)));
    let (said, lines) = logged(|| said(&plugins));
    assert!(said[3..].iter().all(|n| n == "224"), "{said:?}");
    assert!(
        !lines.iter().any(|l| l.contains("in one frame")),
        "{lines:#?}"
    );
}
