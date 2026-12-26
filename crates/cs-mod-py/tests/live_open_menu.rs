//! The menu a player looks at: of a plugin, of the game and of an AMXX plugin.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, plugin};
use cs_engine::ServerAssets;
use plain::{Bench, console_line, seen};

const MENUS: &str = r#"
from cs16 import Menu

def chosen(player, menu, item):
    note(f"chosen {item}")

@mod.console_command("own")
def own(p, args):
    menu = Menu("Own title", chosen)
    for name in "abcdefghij":
        menu.add_item(name)
    menu.show(p, page=1)

@mod.console_command("look")
def look(p, args):
    open = p.open_menu
    note("nothing" if open is None else f"{open.plugin} {open.title} {open.page}")

@mod.console_command("health")
def health(p, args):
    mod.send_message("Health", [7], to=p, hooks=True)

@mod.console_command("shut")
def shut(p, args):
    note(f"{p.close_menu()} {p.open_menu is None}")
"#;

fn bench(id: &str) -> Bench {
    let menus = plugin(id, MENUS).replace("\"files\"", "\"menus\"");
    let mut host = host_with(&[(id, &menus)]);
    let amxx = include_bytes!("fixtures/open_menu.amxx");
    host.load_amxx_plugin("open_menu.amxx", amxx).unwrap();
    Bench::with_host(host, &[], ServerAssets::default())
}

fn said(b: &Bench, id: &str, key: &str) -> String {
    let all = b.server.game().host.stored(id).unwrap();
    all.get(key).cloned().unwrap_or_default()
}

#[test]
fn a_plugin_sees_and_closes_any_menu() {
    let mut b = bench("menus");
    let who = b.join("One", 1, false);
    for command in [
        "look", "own", "look", "shut", "look", "radio1", "look", "shut", "look", "theirs", "look",
        "shut", "look",
    ] {
        b.send(who, command);
        if command == "shut" {
            // An empty menu closes what the client shows.
            assert_eq!(seen(&b, who, "menu").last(), Some(&"menu 0x0: "));
        }
    }
    b.finish();
    let expected = "nothing menus Own title 1 True True chosen  nothing None radio1 0 True True \
                    nothing open_menu.amxx Theirs 0 True True nothing ";
    assert_eq!(said(&b, "menus", "said"), expected);
}

#[test]
fn an_amxx_plugin_hears_that_its_menu_was_closed() {
    let mut b = bench("menus");
    let who = b.join("One", 1, false);
    b.send(who, "theirs");
    b.send(who, "shut");
    b.send(who, "heard");
    assert_eq!(console_line(&b, who), "heard -3");
}

#[test]
fn the_panel_for_the_team_stays() {
    let mut b = bench("menus");
    let who = b.join("One", 1, false);
    b.send(who, "chooseteam");
    b.send(who, "look");
    b.send(who, "shut");
    assert_eq!(said(&b, "menus", "said"), "None team 0 False False ");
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
        b.send(who, "radio1");
        assert_eq!(said(&b, id, "menu").trim(), "true 0 true false", "{id}");
        b.finish();
    }
}

#[test]
fn a_menu_of_somebody_else_ends_that_of_a_plugin() {
    for other in ["radio1", "theirs", "chooseteam"] {
        let mut b = bench("menus");
        let who = b.join("One", 1, false);
        for command in ["own", other, "look", "menuselect 2", "look"] {
            b.send(who, command);
        }
        let said = said(&b, "menus", "said");
        // It hears that its menu was left, and not what was chosen in the other one.
        let shown = match other {
            "radio1" => "None radio1 0",
            "theirs" => "open_menu.amxx Theirs 0",
            _ => "None team 0",
        };
        let start = format!("chosen  {shown} ");
        assert!(said.starts_with(&start), "{other}: {said}");
        assert_eq!(said.matches("chosen").count(), 1, "{other}: {said}");
    }
}

/// The menu goes out in the middle of another message, where nobody hears of it.
#[test]
fn a_menu_of_amxx_in_a_message_covers_that_of_a_plugin() {
    let mut b = bench("menus");
    let who = b.join("One", 1, false);
    for command in ["own", "health", "look", "menuselect 2", "look"] {
        b.send(who, command);
    }
    let said = said(&b, "menus", "said");
    let theirs = "open_menu.amxx Theirs 0";
    assert_eq!(said.trim(), format!("{theirs} {theirs}"));
}
