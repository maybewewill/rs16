//! Which parts of whom a shot can hit.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, plugin};
use cs_engine::ServerAssets;
use plain::Bench;

const HITS: &str = r#"
@mod.console_command("hits")
def hits(p, args):
    one, two = mod.players()
    note(one.can_hit(two) == [0, 1, 2, 3, 4, 5, 6, 7])
    mod.let_hit([1, 2], attacker=one)
    note(one.can_hit(two), two.can_hit(one) == list(range(8)))
    mod.let_hit([1, 2, 7])
    note(two.can_hit(one))
    mod.let_hit([1], target=two)
    mod.let_hit([], one, one)
    note(one.can_hit(two), one.can_hit(one))
    mod.let_hit()
    note(len(one.can_hit(two)), len(one.can_hit(one)))
    refused(lambda: mod.let_hit([8]), "a list of hit groups from 0 to 7")
    refused(lambda: mod.let_hit("head"), "must be a list")
"#;

#[test]
fn a_plugin_closes_parts_to_shots() {
    let host = host_with(&[("hits", &plugin("hits", HITS))]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.join("Two", 2, false);
    b.send(who, "hits");
    b.finish();
    let all = b.server.game().host.stored("hits").unwrap();
    let expected = "True [1, 2] True [1, 2, 7] [1] [] 8 8 ";
    assert_eq!(all.get("said").map(String::as_str), Some(expected));
}

#[test]
fn the_same_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities", "menus""#;
        let host = host_with_wasm(id, needs, wasm);
        let mut b = Bench::with_host(host, &[], ServerAssets::default());
        let who = b.join("One", 1, false);
        b.send(who, "radio2");
        b.finish();
        let all = b.server.game().host.stored(id).unwrap();
        assert_eq!(all.get("hits").map(|s| s.trim()), Some("[1, 7] 8"), "{id}");
    }
}
