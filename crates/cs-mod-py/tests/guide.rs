//! The examples of docs/MODDING.md for the classes: each is loaded as the page has it, and a
//! player with the original client writes its commands.

mod plain;

use std::sync::Arc;

use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::Bench;

const GUIDE: &str = include_str!("../../../docs/MODDING.md");
const CLASSES: &str = "### Classes for whole features";

/// The first Python code after `title`.
fn code_after(title: &str) -> String {
    let guide = GUIDE.replace("\r\n", "\n");
    let from = guide.find(title).unwrap_or_else(|| panic!("no {title}"));
    let (_, code) = guide[from..].split_once("```python\n").unwrap();
    code[..code.find("```").unwrap()].to_string()
}

/// A server with the example of this class as its only plugin, and one player.
fn example(class: &str) -> (Bench, usize) {
    let head = code_after(CLASSES);
    let body = code_after(&format!("**`{class}`** (permission"));
    loaded(class, &format!("{head}{body}"))
}

/// A server with this code as its only plugin, and one player.
fn loaded(name: &str, code: &str) -> (Bench, usize) {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source(name, &format!("{name}.py"), code, None)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let files = ServerAssets {
        model_loader: Some(Arc::new(|_: &str| Some(Vec::new()))),
        ..ServerAssets::default()
    };
    let mut b = Bench::with_host(host, &[], files);
    let who = b.join("Tester", 1, false);
    (b, who)
}

/// The player writes each command, and is told or shown the text within the seconds.
fn play(class: &str, steps: &[(&str, f64, &str)]) {
    let (mut b, who) = example(class);
    for (command, seconds, text) in steps {
        b.players[who].seen.clear();
        // The chat takes a line every 0.75 seconds.
        b.run(0.8);
        b.send(who, &format!("say {command}"));
        b.run(*seconds);
        b.expect_seen(who, &format!("{class}: {command}"), "", text);
    }
    b.finish();
}

#[test]
fn scheduler() {
    play(
        "Scheduler",
        &[
            ("/bomb", 1.0, "3 seconds"),
            ("/defuse", 0.0, "Defused"),
            ("/bomb", 4.0, "Boom!"),
        ],
    );
}

#[test]
fn player_data() {
    let steps = [
        ("/me", 0.0, "150 in the bank"),
        ("/me hello", 0.0, "200 in the bank: hello"),
    ];
    play("PlayerData", &steps);
}

#[test]
fn skins() {
    let steps = [
        ("/gold", 0.0, "\\yGold"),
        ("/skins", 0.0, "Player model"),
        ("/gold", 0.0, "Usual"),
    ];
    play("Skins", &steps);
}

#[test]
fn zone() {
    let steps = [
        ("/box", 0.0, "You are healed here"),
        ("/ring", 0.5, "1 inside, you too: True"),
    ];
    play("Zone", &steps);
}

#[test]
fn hud() {
    let steps = [
        ("/score", 0.0, "CT 0 : 0 T"),
        ("/all Look", 0.0, "Look"),
        ("/noscore", 0.0, ""),
    ];
    play("Hud", &steps);
}

#[test]
fn prop() {
    let steps = [("/crate", 2.5, ""), ("/nocrates", 0.0, "1 crates")];
    play("Prop", &steps);
}

#[test]
fn camera() {
    play("Camera", &[("/tour", 4.0, "That was the map")]);
    play("Camera", &[("/tour", 0.0, "view"), ("/stop", 0.0, "view")]);
}

#[test]
fn shop() {
    let steps = [
        ("/shop", 0.0, "Full health"),
        ("/fly", 0.0, "You bought: Low gravity"),
        ("/fly", 0.0, "no more on this map"),
    ];
    play("Shop", &steps);
}

#[test]
fn player_class() {
    let steps = [
        ("/zombie", 0.0, "1 zombies, you too: True"),
        ("/zombie", 0.0, "0 zombies, you too: False"),
    ];
    play("PlayerClass", &steps);
}

#[test]
fn game_mode() {
    let (mut b, _) = example("GameMode");
    for (name, team) in [("Ann", 2), ("Bob", 2)] {
        b.join(name, team, false);
    }
    b.send(0, "say /infection");
    // The countdown is 15 seconds, then one of three is a zombie.
    b.run(22.0);
    b.expect_seen(0, "the countdown", "", "1 zombies, 2 humans");
    b.send(0, "say /infection");
    b.run(1.0);
    b.finish();
}

#[test]
fn weapon_of_your_own() {
    let (mut b, who) = loaded("thunder", &code_after("### Weapons of your own"));
    b.run(0.8);
    b.send(who, "say /thunder");
    b.expect_seen(
        who,
        "/thunder with the first money",
        "",
        "Thunder costs $2000",
    );
    b.finish();
}

/// A class whose example nobody tries here is named.
#[test]
fn no_class_is_left_out() {
    let guide = GUIDE.replace("\r\n", "\n");
    let from = guide.find(CLASSES).unwrap();
    let part = guide[from..].split("\n### ").next().unwrap();
    let titles = part.lines().filter(|l| l.contains("`** (permission"));
    let names: Vec<&str> = titles.map(|l| l.split('`').nth(1).unwrap()).collect();
    let tried = [
        "Scheduler",
        "PlayerData",
        "Skins",
        "Zone",
        "Hud",
        "Prop",
        "Camera",
        "Shop",
        "PlayerClass",
        "GameMode",
        // Its lines are apart from each other; tests/live_past.rs has them all.
        "Rewind",
    ];
    assert_eq!(names, tried);
}
