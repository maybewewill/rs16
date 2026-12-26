//! Commands: flags and the list of them, on a client and in a player's name, whom an admin means.

mod bench;
mod plain;

use bench::plugin;
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

const TOOLS: &str = r#"
@mod.chat_command("/admin", flags=8, description="admins only")
def admin(player, args):
    player.chat("let in")

@mod.chat_command("/list")
def listed(player, args):
    rows = [r for r in mod.commands() if r[0] == "/admin"]
    player.chat(f"{rows[0]} {player.has_access(8)}")

@mod.chat_command("/pick")
def pick(player, args):
    target = mod.find_target(player, args)
    if target:
        mod.show_activity(player, f"picked {target.name}")

@mod.chat_command("/press")
def press(player, args):
    player.client_cmd("echo hello")

@mod.chat_command("/die")
def die(player, args):
    player.run_command("kill")

@mod.chat_command("/alive")
def alive(player, args):
    target = mod.find_target(player, args, 4)
    player.chat(f"got {target.name if target else None}")
"#;

fn server() -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    let more = r#""commands", "client_cmd""#;
    let source = plugin("tools", TOOLS).replace(r#""commands""#, more);
    host.load_python_source("tools", "tools.py", &source, None)
        .unwrap();
    Bench::with_host(host, &[], ServerAssets::default())
}

#[test]
fn a_plugin_names_commands_and_those_an_admin_means() {
    let mut b = server();
    let admin = b.join("Admin", 1, false);
    let bob = b.join("Bob", 2, false);
    let bobby = b.join("Bobby", 2, false);

    b.expect(
        bob,
        "say /admin",
        "console",
        "You have no access to that command",
    );
    assert!(!seen(&b, bob, "chat").iter().any(|l| l.contains("let in")));
    b.expect(admin, "say /admin", "chat", "let in");
    b.expect(
        bob,
        "say /list",
        "chat",
        "'admins only', 8, 0, 'tools'] False",
    );

    b.expect(bob, "say /pick adm", "text", "has immunity");
    b.expect(bob, "say /pick bob", "text", "more than one client");
    b.expect(bob, "say /pick nobody", "text", "not found");
    b.players[bobby].seen.clear();
    b.expect(bob, "say /pick bobb", "text", "PLAYER Bob: picked Bobby");
    b.expect_seen(bobby, "the activity", "text", "PLAYER Bob: picked Bobby");
    b.expect(admin, "say /pick bobb", "text", "ADMIN Admin: picked Bobby");

    b.expect(bob, "say /press", "stufftext", "echo hello");
    b.send(bobby, "say /die");
    b.expect(bob, "say /alive bobb", "text", "dead client");
    b.expect_seen(bob, "say /alive bobb", "chat", "got None");
    b.finish();
}

#[test]
fn a_rust_plugin_lists_a_command_and_asks_who_may_use_it() {
    let permissions = r#""entities", "timers", "storage", "commands""#;
    let wasm = bench::wasm::rust_plugin("live_b_rs");
    let host = bench::wasm::host_with_wasm("live_b_rs", permissions, wasm);
    let mut b = bench::Bench::with_host(host);
    b.add_bots(1);
    b.run(2.0);
    assert!(b.active("live_b_rs"));
    let said = b.stored("live_b_rs", "commands");
    assert_eq!(said.as_deref(), Some("1 true false"));
}
