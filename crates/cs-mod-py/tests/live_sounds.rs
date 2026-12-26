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
        let mut b = Bench::with_host(host);
        let (_, lines) = logged(|| {
            b.add_bots(1);
            b.run(1.5);
        });
        let expected = ["1 3 own/a.wav 0.50 2.00 140", "1 0 own/a.wav 1.00 0.80 100"];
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
    let expected = "1 player 1 player own 2 0.5 90 own 2 0.5 90";
    assert_eq!(said.trim(), expected, "{lines:#?}");
    let out = "1 2 own/growl.wav 0.50 0.80 90";
    assert_eq!(seen(&lines), [out, out], "{lines:#?}");
}
