//! The plugins of `mods/examples` as players with the original client see them.

mod plain;

use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

/// What the tests let players do.
const HELPER: &str = r#"
from cs16 import mod, HookAction

@mod.info(id="helper", version="1", permissions=["entities", "commands"])
def _meta():
    pass

@mod.chat_command("/kill")
def kill(player, args):
    for p in mod.players():
        if p.name == args:
            p.damage(500, player)
    return HookAction.SUPERCEDE
"#;

fn with_helper(path: &str) -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("helper", "helper.py", HELPER, None)
        .unwrap();
    Bench::with_host(host, &[path], ServerAssets::default())
}

#[test]
fn the_scheduler_greets_and_counts_down() {
    let mut b = Bench::new(&["mods/examples/scheduler.py"]);
    let admin = b.join("Admin", 1, false);
    let short = b.join("Short", 2, false);
    b.leave(short);
    b.run(11.0);
    b.expect_seen(admin, "joining", "chat", "Welcome, Admin!");
    b.send(admin, "say /restartin 5");
    // The second one takes the place of the first.
    b.send(admin, "say /restartin 2");
    b.run(1.0);
    assert_eq!(seen(&b, admin, "center"), ["center: Restart in 1"]);
    b.run(3.0);
    b.expect_seen(admin, "the end", "", "Game_will_restart");
    b.players[admin].seen.clear();
    b.send(admin, "say /restartin 2");
    b.send(admin, "say /restartin 0");
    b.run(3.0);
    assert_eq!(seen(&b, admin, "center"), [""; 0]);
    b.finish();
}

#[test]
fn skins_are_chosen_in_a_menu() {
    let mut b = Bench::new(&["mods/examples/skins.py"]);
    let admin = b.join("Admin", 1, false);
    let other = b.join("Other", 2, false);
    b.expect(admin, "say /skins", "menu", "Arctic Avenger");
    b.expect(admin, "menuselect 6", "menu", "VIP \\r*");
    b.expect(other, "say /skins", "menu", "VIP (you have no access)");
    b.expect(other, "menuselect 4", "menu", "SAS \\r*");
    b.finish();
}

#[test]
fn texts_tell_the_kill_and_the_best() {
    let mut b = with_helper("mods/examples/hud.py");
    let killer = b.join("Killer", 1, false);
    let victim = b.join("Victim", 2, false);
    b.send(killer, "say /kill Victim");
    b.expect_seen(killer, "the kill", "hud 3 at 0.01 0.25", "Best: Killer (1)");
    b.expect_seen(killer, "the kill", "hud 4 at -1.00 0.60", "+1 kill");
    b.expect_seen(victim, "the kill", "hud 4 at 0.01 0.25", "Best: Killer (1)");
    b.finish();
}

#[test]
fn player_data_counts_points() {
    let mut b = with_helper("mods/examples/playerdata.py");
    let killer = b.join("Killer", 1, false);
    b.join("Victim", 2, false);
    b.expect(killer, "say /points", "chat", "You have 0 points");
    b.expect_seen(killer, "asking", "chat", "You have no id here");
    b.send(killer, "say /kill Victim");
    b.expect_seen(killer, "the kill", "chat", "+1, now you have 1 points");
    b.expect(killer, "say /quiet", "chat", "Quiet: on");
    b.expect(killer, "say /points", "chat", "You have 1 points");
    b.finish();
}
