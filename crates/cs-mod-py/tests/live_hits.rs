//! Which parts of whom a shot can hit.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, plugin};
use cs_engine::ServerAssets;
use plain::{Bench, console_line};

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

const RULES: &str = r#"
@mod.console_command("guard")
def guard(p, args):
    mod.let_hit([], target=p)

@mod.console_command("none")
def none(p, args):
    mod.let_hit([])

@mod.hook("server_deactivate", 1)
def over(e):
    mod.let_hit([])
"#;
const LOOKS: &str = r#"
@mod.console_command("look")
def look(p, args):
    everybody = mod.players()
    note("".join([str(len(a.can_hit(b))) for a in everybody for b in everybody if a.slot != b.slot]))
"#;

fn ruled() -> Bench {
    let (rules, looks) = (plugin("rules", RULES), plugin("looks", LOOKS));
    let host = host_with(&[("rules", &rules), ("looks", &looks)]);
    Bench::with_host(host, &[], ServerAssets::default())
}

fn looked(b: &mut Bench, who: usize) -> String {
    b.send(who, "look");
    let all = b.server.game().host.stored("looks").unwrap();
    let said = all.get("said").cloned().unwrap_or_default();
    said.split_whitespace().last().unwrap().to_string()
}

#[test]
fn the_rules_for_a_target_end_when_it_leaves() {
    let mut b = ruled();
    let one = b.join("One", 1, false);
    let two = b.join("Two", 2, false);
    b.send(two, "guard");
    assert_eq!(looked(&mut b, one), "08");
    b.leave(two);
    b.join("Three", 2, false);
    assert_eq!(looked(&mut b, one), "88");
}

#[test]
fn a_rule_for_everybody_is_for_who_joins_later_too() {
    let mut b = ruled();
    let one = b.join("One", 1, false);
    b.send(one, "none");
    let two = b.join("Two", 2, false);
    assert_eq!(looked(&mut b, one), "00");
    b.leave(two);
    b.join("Three", 2, false);
    assert_eq!(looked(&mut b, one), "00");
    // From anybody at one of them.
    let mut b = ruled();
    let one = b.join("One", 1, false);
    b.send(one, "guard");
    b.join("Two", 2, false);
    assert_eq!(looked(&mut b, one), "80");
}

#[test]
fn no_plugin_opens_what_another_one_closes() {
    let (rules, looks) = (plugin("rules", RULES), plugin("looks", LOOKS));
    let head = "\n@mod.console_command(\"head\")\ndef head(p, args):\n    mod.let_hit([1])\n\
                \n@mod.console_command(\"open\")\ndef open_all(p, args):\n    mod.let_hit()\n";
    let head = plugin("head", head);
    let plugins = [
        ("rules", rules.as_str()),
        ("looks", &looks),
        ("head", &head),
    ];
    let mut b = Bench::with_host(host_with(&plugins), &[], ServerAssets::default());
    let one = b.join("One", 1, false);
    b.join("Two", 2, false);
    for (command, expected) in [("head", "11"), ("none", "00"), ("open", "00")] {
        b.send(one, command);
        assert_eq!(looked(&mut b, one), expected, "{command}");
    }
    b.send(one, "head");
    let _ = b.server.console_command("mod_unload rules");
    b.run(0.2);
    assert_eq!(looked(&mut b, one), "11");
}

/// As the module `fun`: a row for each attacker, which opens only when that one connects.
#[test]
fn rows_of_amxx_stay_for_who_comes_into_the_slot() {
    let mut host = host_with(&[("looks", &plugin("looks", LOOKS))]);
    let amxx = include_bytes!("fixtures/hitzones.amxx");
    host.load_amxx_plugin("hitzones.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let one = b.join("One", 1, false);
    let two = b.join("Two", 2, false);
    b.join("Three", 1, false);
    assert_eq!(looked(&mut b, one), "111111");
    b.leave(two);
    b.join("Four", 2, false);
    assert_eq!(looked(&mut b, one), "111111");
    b.send(one, "rows");
    assert_eq!(console_line(&b, one), "rows 2 2");
    // `plugin_end` closes everything for a map that is over.
    b.server.change_map(plain::map("de_dust2"));
    b.run(5.0);
    b.send(one, "rows");
    assert_eq!(console_line(&b, one), "rows 2 2");
}

#[test]
fn the_rules_end_with_the_map() {
    let mut b = ruled();
    let one = b.join("One", 1, false);
    b.join("Two", 2, false);
    b.send(one, "none");
    assert_eq!(looked(&mut b, one), "00");
    b.server.change_map(plain::map("de_dust2"));
    b.run(5.0);
    assert_eq!(looked(&mut b, one), "88");
}

#[test]
fn the_rules_go_with_the_plugin() {
    let file = std::env::temp_dir().join(format!("live-hits-{}.py", std::process::id()));
    std::fs::write(&file, plugin("rules", RULES)).unwrap();
    for command in ["mod_unload rules", "mod_reload rules"] {
        let mut host = host_with(&[("looks", &plugin("looks", LOOKS))]);
        host.load_python_file(&file).unwrap();
        let mut b = Bench::with_host(host, &[], ServerAssets::default());
        let one = b.join("One", 1, false);
        b.join("Two", 2, false);
        b.send(one, "none");
        assert_eq!(looked(&mut b, one), "00", "{command}");
        let _ = b.server.console_command(command);
        b.run(0.2);
        assert_eq!(looked(&mut b, one), "88", "{command}");
        b.send(one, "none");
        let again = if command.contains("reload") {
            "00"
        } else {
            "88"
        };
        assert_eq!(looked(&mut b, one), again, "{command}");
    }
    let _ = std::fs::remove_file(&file);
}
