//! Server info, local info and the maps of the server.

mod bench;
mod plain;

use std::sync::Arc;

use bench::plugin;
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
