//! The bots of the game join like people: both kinds of plugins are told.

mod bench;

use bench::{Bench, host_with, logged, plugin};

const JOINS: &str = r#"
@mod.hook("client_authorized", 1)
def authorized(e):
    note(f"auth {e.player.slot} {e.authid}")

@mod.hook("client_put_in_server", 1)
def joined(e):
    note(f"in {e.player.slot} {e.player.name} {e.player.is_bot}")

@mod.hook("player_spawn", 1)
def spawned(e):
    note(f"spawn {e.player.slot}")

@mod.hook("client_disconnect", 1)
def left(e):
    note(f"out {e.slot}")
"#;

#[test]
fn both_kinds_of_plugins_hear_of_bots() {
    let mut host = host_with(&[("joins", &plugin("joins", JOINS))]);
    let amxx = include_bytes!("fixtures/bots_join.amxx");
    host.load_amxx_plugin("bots_join.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host);
    let (_, lines) = logged(|| {
        b.run(0.1);
        let _ = b.server.console_command("bot_add normal Zed");
        b.run(1.0);
        let _ = b.server.console_command("kick Zed");
        b.run(0.5);
    });
    let errors: Vec<&String> = lines.iter().filter(|l| l.contains("Error")).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let said = b.stored("joins", "said").unwrap_or_default();
    let (joined, rest) = said.split_once("spawn 0").expect(&said);
    let name = joined
        .split(" in 0 ")
        .nth(1)
        .and_then(|s| s.split_once(" True"));
    let name = name.expect(&said).0;
    assert!(name.contains("Zed"), "{said}");
    assert_eq!(joined, format!("auth 0 BOT in 0 {name} True "));
    assert!(rest.trim_end().ends_with("out 0"), "{said}");

    let amxx: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.split_once("amxx "))
        .map(|l| l.1)
        .collect();
    let amxx = amxx.iter().map(|l| l.trim_end_matches(['"', '\\', 'n']));
    let amxx: Vec<&str> = amxx.collect();
    let inside = format!("in 1 {name} 1");
    assert_eq!(amxx, ["auth 1 BOT", inside.as_str(), "out 1"], "{lines:#?}");
}

#[test]
fn bots_are_told_of_once_on_each_map() {
    let mut b = Bench::new(&[("joins", &plugin("joins", JOINS))]);
    b.add_bots(3);
    b.run(1.0);
    let count = |b: &Bench, word: &str| {
        let said = b.stored("joins", "said").unwrap_or_default();
        said.split(' ').filter(|w| *w == word).count()
    };
    let bots = count(&b, "in");
    assert_eq!((bots, count(&b, "auth")), (3, 3));
    // A new map drops every bot, and the game adds new ones.
    b.change_map();
    b.run(1.0);
    assert_eq!((count(&b, "out"), count(&b, "in")), (3, 3));
    b.add_bots(3);
    b.run(1.0);
    assert_eq!((count(&b, "in"), count(&b, "auth")), (6, 6));
}
