//! The keys a player holds, read wherever a plugin asks.

mod bench;
mod plain;

use bench::plugin;
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::Bench;

const KEYS: &str = r#"
from cs16 import Player

@mod.console_command("keys")
def keys(p, args):
    note(f"asked {p.buttons} {p.old_buttons} {p.entity.button} {by_timer[0]}")

by_timer = [0]

@mod.timer(0.05)
def now_and_then():
    by_timer[0] = Player(0).buttons

@mod.hook("client_command", 0)
def before(e):
    if e.command == "keys":
        note(f"hook {Player(0).buttons}")

wrong = []

@mod.hook("player_pre_think", 0)
def think(e):
    if e.player.buttons != e.buttons or e.player.old_buttons != e.oldbuttons:
        wrong.append("think")
    if e.buttons & ~e.player.old_buttons:
        note("pressed")

@mod.hook("run_usercmd", 0)
def command(e):
    if e.player.buttons != e.buttons:
        wrong.append("command")

@mod.console_command("wrongs")
def wrongs(p, args):
    note(f"wrong {wrong}")
"#;

#[test]
fn the_buttons_are_those_of_the_last_command() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    let source = plugin("keys", KEYS);
    host.load_python_source("keys", "keys.py", &source, None)
        .unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.run(0.5);
    // Use and reload.
    b.players[who].buttons = 1 << 5 | 1 << 13;
    b.run(0.3);
    b.send(who, "keys");
    b.players[who].buttons = 0;
    b.run(0.3);
    b.send(who, "keys");
    b.send(who, "wrongs");
    b.finish();
    let said = b.server.game().host.stored("keys").unwrap()["said"].clone();
    let expected = "pressed asked 8224 8224 8224 8224 hook 8224 asked 0 0 0 0 hook 0 wrong [] ";
    assert_eq!(said, expected);
}
