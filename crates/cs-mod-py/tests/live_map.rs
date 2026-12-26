//! The map: what its entities are made of, and its light.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, logged, play_on, plugin, said};
use cs_engine::ServerAssets;

const KEYS: &str = r#"
@mod.hook("map_key_values")
def keys(e):
    if e.classname != "info_player_deathmatch" or e.keys["origin"] != "256 0 64":
        return
    note(f"{len(e.keys)} {e.keys['classname']}")
    mod.set_map_key("targetname", "first")
    mod.set_map_key("origin", "256 0 96")
    mod.set_map_key("gravity", "0.5")
    mod.set_map_key("gravity", None)
    for key in ("classname", "", "k" * 200):
        try:
            mod.set_map_key(key, "x")
        except ValueError:
            note("no")

@mod.timer(0.5, repeat=False)
def look():
    first = [e for e in mod.entities("info_player_deathmatch") if e.targetname][0]
    note(f"{first.targetname} {first.origin[2]:.0f} {first.gravity == 0.5}")
    try:
        mod.set_map_key("targetname", "late")
    except RuntimeError:
        note("late")
"#;

const NEXT: &str = r#"
@mod.hook("map_key_values")
def keys(e):
    if e.keys.get("targetname") == "first":
        note(e.keys["origin"])
"#;

#[test]
fn the_keys_of_the_map_can_be_changed() {
    let both = said(&[("keys", KEYS), ("next", NEXT)], 0, 1.0);
    assert_eq!(
        both[0],
        "2 info_player_deathmatch no no no first 96 False late"
    );
    assert_eq!(both[1], "256 0 96");
}

/// `pfn_keyvalue` comes last and gets what the others have made of it.
#[test]
fn a_plugin_of_amxx_sees_the_changed_keys() {
    let mut host = host_with(&[("keys", &plugin("keys", KEYS))]);
    let amxx = include_bytes!("fixtures/map_keys.amxx");
    host.load_amxx_plugin("map_keys.amxx", amxx).unwrap();
    let (_, lines) = logged(|| play_on(host, &[("keys", "")], 0, 1.0));
    let seen: Vec<&String> = lines.iter().filter(|l| l.contains("amxx sees")).collect();
    assert_eq!(seen, ["amxx sees targetname first"], "{lines:#?}");
}

const LIGHTS: &str = r#"
from cs16 import mod

@mod.info(id="lights", version="1.0.0", permissions=["entities", "commands", "messages"])
def _meta():
    pass

@mod.console_command("dark")
def dark(player, args):
    mod.set_lights("b")
    mod.set_lights("az", 32)

@mod.console_command("day")
def day(player, args):
    mod.set_lights(None)

@mod.console_command("wrong")
def wrong(player, args):
    for pattern, style in (("B", 0), ("", 0), ("a" * 64, 0), ("a", 64), ("a", -1)):
        try:
            mod.set_lights(pattern, style)
            player.chat("DONE")
        except ValueError:
            player.chat("refused")
"#;

#[test]
fn the_light_of_the_map() {
    let host = host_with(&[("lights", LIGHTS)]);
    let mut b = plain::Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Tester", 1, false);
    b.expect(who, "dark", "light 0", "b");
    b.expect_seen(who, "dark", "light 32", "az");
    // Who comes later sees the same.
    let late = b.join("Late", 2, false);
    b.expect_seen(late, "joining", "light 0", "b");
    b.expect(who, "day", "light 0", "m");
    b.expect(who, "wrong", "chat", "refused");
    assert_eq!(plain::seen(&b, who, "light"), [""; 0]);
    let refused = plain::seen(&b, who, "chat").len();
    assert_eq!(refused, 5);
    b.finish();
}

#[test]
fn the_map_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities""#;
        let mut b = bench::Bench::with_host(host_with_wasm(id, needs, wasm));
        b.run(1.0);
        let said = b.stored(id, "map").unwrap_or_default();
        assert_eq!(said, "2 info_player_deathmatch refused first ", "{id}");
    }
}
