//! Sounds of plugins, with their volume, their reach and their pitch.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, play_on, plugin};

const PLAYER: &str = r#"
def on_init():
    mod.precache_sound("own/a.wav")
    mod.precache_sound("own/b.wav")

# The clock of the bench starts at 1.
@mod.timer(1.5, repeat=False)
def go():
    p = mod.players()[0]
    p.emit_sound("own/a.wav", 2, 0.5, 2.0, 140)
    p.emit_sound("own/a.wav", pitch=80)
    mod.emit_sound(p, "own/b.wav", volume=0.25, attenuation=0.5, pitch=999)
    mod.emit_sound(p, "own/b.wav")
    mod.emit_sound(p, "own/held.wav")
"#;

const LISTENER: &str = r#"
@mod.hook("eng_emit_sound", 0)
def before(e):
    if e.sample.endswith("held.wav"):
        return HookAction.SUPERCEDE
    note(f"{e.entity.index} {e.channel} {e.volume} {e.pitch}")
"#;

/// The lines of the plugin of AMX Mod X, which sees what goes out.
fn seen(lines: &[String]) -> Vec<&str> {
    let seen = lines.iter().filter_map(|l| l.split_once("amxx "));
    seen.map(|(_, sound)| sound.trim_end_matches(['"', '\\', 'n']))
        .collect()
}

#[test]
fn a_sound_has_volume_attenuation_and_pitch() {
    let plugins = [("player", PLAYER), ("listener", LISTENER)];
    let mut host = host_with(&[
        ("player", &plugin("player", PLAYER)),
        ("listener", &plugin("listener", LISTENER)),
    ]);
    let amxx = include_bytes!("fixtures/sounds.amxx");
    host.load_amxx_plugin("sounds.amxx", amxx).unwrap();
    let (said, lines) = logged(|| play_on(host, &plugins, 1, 1.0));
    assert_eq!(said[1], "1 2 0.5 140 1 0 1.0 80 1 0 0.25 255 1 0 1.0 100");
    let expected = [
        "1 2 own/a.wav 0.50 2.00 140",
        "1 0 own/a.wav 1.00 0.80 80",
        "1 0 own/b.wav 0.25 0.50 255",
        "1 0 own/b.wav 1.00 0.80 100",
    ];
    assert_eq!(seen(&lines), expected, "{lines:#?}");
}

const ASKER: &str = r#"
@mod.timer(1.5, repeat=False)
def go():
    p = mod.players()[0]
    p.emit_sound("own/a.wav", 3, pitch=70)
    p.emit_sound("own/a.wav", 4, pitch=71)
"#;

#[test]
fn sounds_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities", "sound""#;
        let mut host = host_with_wasm(id, needs, wasm);
        let amxx = include_bytes!("fixtures/sounds.amxx");
        host.load_amxx_plugin("sounds.amxx", amxx).unwrap();
        cs_mod_py::attach_python_runtime(&mut host);
        let loaded = host.load_python_source("asker", "asker.py", &plugin("asker", ASKER), None);
        loaded.unwrap();
        let mut b = Bench::with_host(host);
        let (_, lines) = logged(|| {
            b.add_bots(1);
            b.run(2.0);
        });
        // The module answers the sound of the other plugin in `entity_sound`; that goes out when
        // the game is back.
        let expected = [
            "1 3 own/a.wav 1.00 0.80 70",
            "1 4 own/a.wav 1.00 0.80 71",
            "1 3 own/a.wav 0.50 2.00 140",
            "1 0 own/a.wav 1.00 0.80 100",
            "1 5 own/a.wav 1.00 0.80 90",
        ];
        assert_eq!(seen(&lines), expected, "{id}: {lines:#?}");
        let said = b.stored(id, "sounds").unwrap_or_default();
        assert_eq!(said, "true true false refused ", "{id}");
    }
}

const OTHER_VOICE: &str = r#"
def on_init():
    mod.precache_sound("own/growl.wav")

@mod.hook("entity_sound", 0, only="player")
def before(e):
    if e.sample.startswith("own/"):
        note("own", e.channel, e.volume, e.pitch)
    elif "/die" in e.sample or "/death" in e.sample:
        note(e.entity.index, e.classname)
        mod.emit_sound(e.entity, "own/growl.wav", e.channel, 0.5, pitch=90)
        return HookAction.SUPERCEDE

@mod.hook("entity_sound", 1)
def after(e):
    if "/die" in e.sample or "/death" in e.sample:
        note("heard")

@mod.hook("entity_sound", 0, only="func_door")
def door(e):
    note("door")

@mod.timer(2.0, repeat=False)
def end():
    mod.players()[0].slay()
"#;

#[test]
fn a_plugin_puts_a_sound_in_the_place_of_one_of_the_game() {
    let mut host = host_with(&[("voice", &plugin("voice", OTHER_VOICE))]);
    let amxx = include_bytes!("fixtures/sounds.amxx");
    host.load_amxx_plugin("sounds.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host);
    b.add_bots(1);
    let ((), lines) = logged(|| b.run(3.0));
    assert!(b.active("voice"), "{lines:#?}");
    let said = b.stored("voice", "said").unwrap_or_default();
    // The animation and the death each have one, as in the original.
    // It does not hear what it plays itself.
    let expected = "1 player 1 player";
    assert_eq!(said.trim(), expected, "{lines:#?}");
    let out = "1 2 own/growl.wav 0.50 0.80 90";
    assert_eq!(seen(&lines), [out, out], "{lines:#?}");
}

const ANSWERS: &str = r#"
def on_init():
    mod.precache_sound("own/a.wav")

heard = {"pre": 0, "post": 0}

@mod.hook("entity_sound", 0)
def before(e):
    if e.sample == "own/a.wav" and heard["pre"] < 500:
        heard["pre"] += 1
        mod.emit_sound(e.entity, "own/a.wav")
        mod.emit_sound(e.entity, "own/a.wav")

@mod.hook("entity_sound", 1)
def after(e):
    if e.sample == "own/a.wav" and heard["post"] < 500:
        heard["post"] += 1
        mod.emit_sound(e.entity, "own/a.wav")

@mod.timer(3.0, repeat=False)
def end():
    note(heard["pre"], heard["post"])
"#;
const FIRST: &str = r#"
@mod.timer(1.5, repeat=False)
def go():
    mod.emit_sound(mod.players()[0], "own/a.wav")
"#;

#[test]
fn a_plugin_does_not_hear_what_it_plays_in_its_own_hook() {
    let plugins = [("echo", ANSWERS), ("first", FIRST)];
    assert_eq!(bench::said(&plugins, 1, 3.5)[0], "1 1");
}

#[test]
fn plugins_that_answer_each_other_come_to_an_end() {
    let plugins = [("one", ANSWERS), ("two", ANSWERS), ("first", FIRST)];
    // The first sound, and the three answers of the other one, but no answers to those.
    assert_eq!(bench::said(&plugins, 1, 3.5)[..2], ["4 4", "4 4"]);
}

const BOXES: &str = r#"
calls = {"n": 0}

def drop(times):
    p = mod.players()[0]
    for i in range(times):
        p.give_item("weapon_ak47")
        p.drop_slot(1)

@mod.hook("set_model", 0, only="weaponbox")
def model(e):
    calls["n"] += 1
    note(e.model)
    if calls["n"] < 100:
        drop(2)

@mod.timer(1.5, repeat=False)
def go():
    drop(1)
"#;

#[test]
fn a_plugin_does_not_hear_of_the_models_of_its_own_hook() {
    let said = bench::said(&[("boxes", BOXES)], 1, 3.5);
    // Those of the first box: the game gives it two, one after the other.
    let expected = "models/w_weaponbox.mdl models/w_ak47.mdl";
    assert_eq!(said[0], expected);
}

const ASKS: &str = r#"
def on_init():
    mod.precache_sound("own/a.wav")

@mod.hook("entity_sound", 0)
def before(e):
    if e.sample != "own/a.wav":
        return
    p = mod.players()[0]
    note(mod.item("weapon_ak47").price, mod.item("weapon_ak47").slot)
    for ask in (lambda: p.open_menu, lambda: p.weapon().clip, lambda: mod.round.number):
        try:
            note("answered", ask())
        except RuntimeError as error:
            note("later" if "cannot answer" in str(error) else error)

@mod.timer(1.5, repeat=False)
def go():
    mod.emit_sound(mod.players()[0], "own/a.wav")
"#;

#[test]
fn what_needs_the_game_says_so_in_the_middle_of_it() {
    let asks = plugin("asks", ASKS).replace("\"files\"", "\"menus\"");
    let mut b = Bench::with_host(host_with(&[("asks", &asks)]));
    b.add_bots(1);
    b.run(2.0);
    let said = b.stored("asks", "said").unwrap_or_default();
    assert_eq!(said.trim(), "2500 0 later later later");
}
