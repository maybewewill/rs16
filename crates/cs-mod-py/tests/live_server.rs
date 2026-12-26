//! What the server says about itself, and plugins that are paused.

mod bench;
mod plain;

use std::sync::Arc;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, plugin};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, console_line};

const INFO: &str = r#"
def on_init():
    mod.set_local_info("Mode", "own")

@mod.console_command("info")
def info(p, args):
    note(str(mod.server_info("discord")))
    mod.set_server_info("discord", "example")
    note(str(mod.server_info("discord")))
    mod.set_server_info("sv_gravity", "700")
    note(mod.get_cvar("sv_gravity").value)
    for key, value in (("*gamedir", "x"), ("a\\b", "x"), ("rcon_password", "x"), ("big", "x" * 250)):
        try:
            mod.set_server_info(key, value)
            mod.set_server_info(key + "2", value)
        except ValueError:
            note("refused")
    note(str(mod.server_info("rcon_password")))
    note(f"{mod.is_map_valid('de_own')} {mod.is_map_valid('../de_own')}")

@mod.console_command("mode")
def mode(p, args):
    note(mod.local_info("mode"))
"#;

#[test]
fn plugins_share_the_info_of_the_server_with_its_console() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("info", "info.py", &plugin("info", INFO), None)
        .unwrap();
    let amxx = include_bytes!("fixtures/server.amxx");
    host.load_amxx_plugin("server.amxx", amxx).unwrap();
    let assets = ServerAssets {
        model_loader: Some(Arc::new(|name| {
            (name == "maps/de_own.bsp").then(|| b"map".to_vec())
        })),
        ..Default::default()
    };
    let mut b = Bench::with_host(host, &[], assets);
    let who = b.join("One", 1, false);
    b.send(who, "theirs");
    let line = console_line(&b, who);
    assert_eq!(line, "own 10");
    b.send(who, "mode");
    b.send(who, "info");
    let printed = |b: &mut Bench, line: &str| match b.server.console_command(line) {
        cs_engine::ConsoleOutcome::Output(text) => text,
        other => panic!("{other:?}"),
    };
    assert!(printed(&mut b, "localinfo").contains("theirs"));
    assert!(printed(&mut b, "serverinfo").contains("example"));
    b.finish();
    let said = b.server.game().host.stored("info").unwrap()["said"].clone();
    let expected = "theirs None example 700 refused refused refused refused None True False ";
    assert_eq!(said, expected);
}

const NAMED: &str = r#"
def on_init():
    mod.set_game_name("Own game")

@mod.console_command("named")
def named(p, args):
    note(f"{mod.game_name()} {mod.is_dedicated_server()}")
    try:
        mod.set_game_name("x" * 64)
    except ValueError:
        note("refused")
    mod.set_game_name()
    note(mod.game_name())
"#;

#[test]
fn a_plugin_names_the_game() {
    let named = plugin("named", NAMED);
    let host = host_with(&[("named", &named)]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    assert_eq!(b.game_in_list(), "Own game");
    let who = b.join("One", 1, false);
    b.send(who, "named");
    assert_eq!(b.game_in_list(), "Counter-Strike");
    b.finish();
    let said = b.server.game().host.stored("named").unwrap()["said"].clone();
    assert_eq!(said, "Own game True refused Counter-Strike ");
}

#[test]
fn the_name_goes_with_its_plugin() {
    let named = plugin("named", NAMED);
    let mut b = Bench::with_host(
        host_with(&[("named", &named)]),
        &[],
        ServerAssets::default(),
    );
    assert_eq!(b.game_in_list(), "Own game");
    assert!(b.server.game_mut().host.unload_mod("named"));
    assert_eq!(b.game_in_list(), "Counter-Strike");
}

#[test]
fn an_amxx_plugin_names_the_game_and_knows_the_server() {
    for listen_server in [false, true] {
        let mut host = host_with(&[]);
        let amxx = include_bytes!("fixtures/game_name.amxx");
        host.load_amxx_plugin("game_name.amxx", amxx).unwrap();
        let assets = ServerAssets {
            listen_server,
            ..Default::default()
        };
        let mut b = Bench::with_host(host, &[], assets);
        assert_eq!(b.game_in_list(), "Zombies");
        let who = b.join("One", 1, false);
        b.send(who, "kind");
        let dedicated = i32::from(!listen_server);
        assert_eq!(console_line(&b, who), format!("Counter-Strike {dedicated}"));
    }
}

const PAUSED: &str = r#"
@mod.on_pause
def rest():
    note("rest")

@mod.on_unpause
def back():
    note("back")

@mod.timer(0.1)
def tick():
    mod.storage.set("ticks", str(int(mod.storage.get("ticks", "0")) + 1))
"#;

fn stored(b: &Bench, id: &str, key: &str) -> String {
    let all = b.server.game().host.stored(id).unwrap();
    all.get(key).cloned().unwrap_or_default()
}

#[test]
fn a_plugin_hears_that_it_is_paused() {
    let paused = plugin("paused", PAUSED);
    let host = host_with(&[("paused", &paused)]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    b.run(0.5);
    assert!(b.server.game_mut().host.pause_mod("paused"));
    assert!(!b.server.game_mut().host.pause_mod("paused"));
    b.run(0.1);
    let ticks = stored(&b, "paused", "ticks");
    b.run(0.5);
    assert_eq!(stored(&b, "paused", "said"), "rest ");
    assert_eq!(stored(&b, "paused", "ticks"), ticks);
    let _ = b.server.console_command("mod_unpause paused");
    b.run(0.5);
    assert_eq!(stored(&b, "paused", "said"), "rest back ");
    assert_ne!(stored(&b, "paused", "ticks"), ticks);
    // On and off within one frame: nothing happened.
    assert!(b.server.game_mut().host.pause_mod("paused"));
    assert!(b.server.game_mut().host.unpause_mod("paused"));
    b.run(0.3);
    assert_eq!(stored(&b, "paused", "said"), "rest back ");
}

#[test]
fn the_same_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities", "cvars""#;
        let host = host_with_wasm(id, needs, wasm);
        let mut b = Bench::with_host(host, &[], ServerAssets::default());
        b.run(1.0);
        assert_eq!(b.game_in_list(), "Own game", "{id}");
        assert!(b.server.game_mut().host.pause_mod(id));
        b.run(0.1);
        assert!(b.server.game_mut().host.unpause_mod(id));
        b.run(0.1);
        let said = stored(&b, id, "server");
        assert_eq!(said.trim(), "Own game true rest back", "{id}");
    }
}

/// With the permission for admins, too.
fn allowed(source: String) -> String {
    source.replace("\"files\"]", "\"files\", \"admins\"]")
}

const PAIRS: &str = r#"
WRONG = (("a\nb", "x"), ("a", "x\ny"), ("a", "x\x01"), ("a", "b..c"), ("a", "x" * 128), ("a" * 128, "x"),
         ("", "x"), ("*bot", "1"), ("a", 'x"y'))

@mod.console_command("pairs")
def pairs(p, args):
    for key, value in WRONG:
        refused(lambda: mod.set_server_info(key, value), "")
        refused(lambda: mod.set_local_info(key, value), "")
        refused(lambda: p.set_info(key, value), "")
    p.set_info("long", "x" * 40)
    refused(lambda: p.set_info("other", "x" * 127), "is full")
    note(len(p.info("long")), str(p.info("other")))
    p.set_info("long", "short")
    for n in range(3):
        mod.set_server_info(f"n{n}", "x" * 127)
    refused(lambda: mod.set_server_info("n3", "x" * 127), "is full")

@mod.console_command("mine")
def mine(p, args):
    note(p.info("color"))
"#;

#[test]
fn an_info_string_stays_one_that_the_original_reads() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("pairs", "pairs.py", &allowed(plugin("pairs", PAIRS)), None)
        .unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.send(who, "pairs");
    // Their own changes still have room.
    b.send(who, "setinfo color blue");
    b.send(who, "mine");
    b.finish();
    let said = b.server.game().host.stored("pairs").unwrap()["said"].clone();
    assert_eq!(said.trim(), "40  blue");
}

#[test]
fn who_is_taken_out_of_the_file_is_no_admin_any_more() {
    let source = r#"
@mod.console_command("add")
def add(p, args):
    mod.add_admin("Two", "t")

@mod.console_command("flags")
def flags(p, args):
    note(",".join(f"{one.name} {one.has_flag('t')}" for one in mod.players()))
"#;
    let dir = std::env::temp_dir().join(format!("admins-file-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("configs")).unwrap();
    let write = |names: &[&str]| {
        let entry = |name: &&str| format!("[[admin]]\nauth = \"{name}\"\nflags = \"t\"\n");
        let text: String = names.iter().map(entry).collect();
        std::fs::write(dir.join("configs/admins.toml"), text).unwrap();
    };
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source(
        "admins",
        "admins.py",
        &allowed(plugin("admins", source)),
        None,
    )
    .unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let reload = |b: &mut Bench, names: &[&str]| {
        write(names);
        b.server.game_mut().host.load_configs_dir(&dir);
        b.run(0.1);
        b.send(0, "flags");
    };
    b.join("One", 1, false);
    b.join("Two", 2, false);
    b.join("Three", 2, false);
    reload(&mut b, &["One"]);
    b.send(0, "add");
    reload(&mut b, &["Three"]);
    b.finish();
    let _ = std::fs::remove_dir_all(&dir);
    let said = b.server.game().host.stored("admins").unwrap()["said"].clone();
    let expected = "One True,Two False,Three False One False,Two True,Three True";
    assert_eq!(said.trim(), expected);
}

const STUBBORN: &str = r#"
@mod.on_pause
def rest():
    note("rest")

@mod.timer(0.01)
def tick():
    mod.server_exec("mod_unpause stubborn")
"#;

#[test]
fn a_plugin_does_not_take_back_its_own_pause() {
    let host = host_with(&[("stubborn", &plugin("stubborn", STUBBORN))]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    b.run(0.5);
    for _ in 0..3 {
        let _ = b.server.console_command("mod_pause stubborn");
        b.run(0.03);
    }
    b.run(0.3);
    let mods = b.server.game().host.list_mods();
    let status = mods
        .into_iter()
        .find(|m| m.id == "stubborn")
        .map(|m| m.status);
    assert_eq!(status, Some(cs_mod_host::ModStatus::Paused));
    assert_eq!(stored(&b, "stubborn", "said"), "rest ");
}
