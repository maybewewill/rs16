//! Hostages, the weapons that lie in a map, dropped boxes and the knives.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, plugin};
use cs_engine::ServerAssets;
use plain::Bench;

const THINGS: &str = r#"
@mod.console_command("things")
def things(p, args):
    rack = mod.create_entity("armoury_entity")
    rack.key_value("item", "4")
    rack.key_value("count", "3")
    rack.spawn()
    a = rack.armoury()
    note(a.item, a.count)
    rack.set_armoury(18)
    a = rack.armoury()
    note(a.item, a.count, rack.effects & 128)
    rack.set_armoury(31, 0)
    a = rack.armoury()
    note(a.item, a.count, rack.effects & 128)
    refused(lambda: rack.set_armoury(29), "Unsupported weapon type! (29)")
    refused(lambda: rack.set_armoury(28, -1), "a number from 0 up")
    refused(lambda: rack.hostage(), "is not a hostage")
    refused(lambda: rack.box_weapon(), "is not a weaponbox")
    h = mod.create_entity("hostage_entity")
    h.spawn()
    note(h.hostage().number > 0, h.hostage().leader)
    h.set_hostage_leader(p)
    h.set_hostage_last_use(4.5)
    h.set_hostage_next_use(8)
    i = h.hostage()
    note(i.leader == p, i.last_use, i.next_use)
    h.set_hostage_leader(None)
    note(h.hostage().leader)

@mod.console_command("box")
def box(p, args):
    boxes = mod.entities("weaponbox")
    w = boxes[0].box_weapon()
    note(w.id, w.clip)

@mod.console_command("knives")
def knives(p, args):
    mod.give_knives(args[0] == "yes")
    note(mod.knives_given())
    p.slay()
    p.respawn()

@mod.console_command("has")
def has(p, args):
    note(p.has_weapon(29))
"#;

fn said(b: &Bench, id: &str, key: &str) -> String {
    let all = b.server.game().host.stored(id).unwrap();
    all.get(key).cloned().unwrap_or_default()
}

#[test]
fn a_plugin_changes_hostages_and_armouries() {
    let host = host_with(&[("things", &plugin("things", THINGS))]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.send(who, "things");
    let expected = "28 3 18 3 0 31 0 128 True None True 4.5 8.0 None ";
    assert_eq!(said(&b, "things", "said"), expected);
    b.finish();
}

#[test]
fn a_plugin_reads_a_dropped_weapon_and_takes_the_knives() {
    let host = host_with(&[("things", &plugin("things", THINGS))]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.send(who, "drop");
    b.send(who, "box");
    for command in ["knives no", "has", "knives yes", "has"] {
        b.send(who, command);
    }
    assert_eq!(said(&b, "things", "said"), "17 20 False False True True ");
    b.finish();
}

#[test]
fn the_things_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities", "menus""#;
        let host = host_with_wasm(id, needs, wasm);
        let mut b = Bench::with_host(host, &[], ServerAssets::default());
        b.join("One", 1, false);
        b.run(1.0);
        let said = said(&b, id, "things");
        assert_eq!(said.trim(), "28 3 18 7 true true 9 true false", "{id}");
    }
}
