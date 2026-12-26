//! What the game knows of its weapons and equipment.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin};

const ITEMS: &str = r#"
@mod.timer(1.0, repeat=False)
def ask():
    a = mod.item("weapon_ak47")
    note(a.id, a.name, a.alias, a.other_alias, a.kind, a.price, a.clip_price, a.clip_bought)
    note(a.clip, a.reserve, a.ammo, a.slot, a.position, a.weight, a.flags)
    vest = mod.item(31)
    note(vest.name, vest.alias, vest.kind, vest.price, vest.clip)
    note([mod.item(n).kind for n in ("knife", 6, "shield", "awp", "hegren", "deagle")])
    note(mod.item("AK47"), mod.item(2), mod.item(-1), mod.item(10 ** 12), mod.item(""))
    note(len([n for n in range(40) if mod.item(n)]))
    refused(lambda: mod.item(None), "the number or the name of an item")
"#;

#[test]
fn a_plugin_looks_up_items() {
    let mut b = Bench::with_host(host_with(&[("items", &plugin("items", ITEMS))]));
    b.run(1.5);
    let said = b.stored("items", "said").unwrap();
    let expected = [
        "28 weapon_ak47 ak47 cv47 rifle 2500 80 30",
        "30 90 762Nato 0 1 25 0",
        "item_kevlar vest equipment 0 0",
        "['knife', 'c4', 'shield', 'sniper', 'grenade', 'pistol']",
        "None None None None None",
        "36 ",
    ];
    assert_eq!(said, expected.join(" "));
}

#[test]
fn the_items_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities", "menus""#;
        let mut b = Bench::with_host(host_with_wasm(id, needs, wasm));
        b.run(1.0);
        let said = b.stored(id, "items").unwrap_or_default();
        let expected = "28 weapon_ak47 rifle 2500 762Nato 31 item_kevlar equipment 0 true";
        assert_eq!(said.trim(), expected, "{id}");
    }
}
