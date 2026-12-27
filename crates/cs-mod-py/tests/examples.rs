//! The plugins of `mods/examples` as players with the original client see them.

mod plain;

use std::path::{Path, PathBuf};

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

@mod.chat_command("/up")
def up(player, args):
    for p in mod.players():
        if p.name == args:
            p.respawn()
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
fn skins_are_bought_with_points_for_kills() {
    let mut b = with_helper("mods/examples/skin_shop.py");
    let killer = b.join("Killer", 1, false);
    let _victim = b.join("Victim", 2, false);
    b.expect(
        killer,
        "say /skins",
        "menu",
        "Guerilla 50 points (too expensive)",
    );
    for _ in 0..5 {
        b.send(killer, "say /kill Victim");
        b.run(0.5);
        b.send(killer, "say /up Victim");
        b.run(0.5);
    }
    b.expect_seen(killer, "the kills", "hud", "50 points: /skins");
    b.expect(killer, "say /skins", "menu", "Guerilla \\y50 points");
    b.expect(killer, "menuselect 3", "chat", "You bought: Guerilla");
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
fn a_key_throws_the_player_forwards() {
    let mut b = Bench::new(&["mods/examples/buttons.py"]);
    let who = b.join("Admin", 1, false);
    b.join("Other", 2, false);
    b.run(4.0);
    // The map of the test has no floor: everybody falls, but for the moment of the dash.
    let flies_up = |b: &mut Bench| {
        b.players[who].buttons = 32;
        b.run(0.02);
        b.players[who].buttons = 0;
        b.run(0.15);
        b.players[who].probe.client_data().unwrap().velocity.z > 0.0
    };
    assert!(!flies_up(&mut b));
    b.send(who, "say /dash");
    assert!(flies_up(&mut b));
    b.run(0.8);
    assert!(!flies_up(&mut b), "it takes two seconds");
    b.run(1.5);
    assert!(flies_up(&mut b));
    b.send(who, "say /dash");
    b.run(3.0);
    assert!(!flies_up(&mut b));
    b.finish();
}

#[test]
fn a_player_hides_the_own_team() {
    let mut b = Bench::new(&["mods/examples/hidden.py"]);
    let who = b.join("Admin", 1, false);
    let friend = b.join("Friend", 1, false);
    let foe = b.join("Foe", 2, false);
    b.run(5.0);
    let sees = |b: &Bench, other: usize| {
        let slot = b.players[other].probe.player_slot().unwrap();
        let all = b.players[who].probe.entities();
        all.contains_key(&(u16::from(slot) + 1))
    };
    assert!(sees(&b, friend) && sees(&b, foe));
    b.expect(who, "say /hide", "chat", "Your team is hidden");
    b.run(0.1);
    assert!(!sees(&b, friend) && sees(&b, foe));
    // Somebody else comes into the team.
    b.leave(friend);
    let new = b.join("New", 1, false);
    let _ = b.server.console_command("sv_restart 1");
    b.run(3.0);
    assert!(!sees(&b, new) && sees(&b, foe));
    b.expect(who, "say /hide", "chat", "You see everybody");
    b.run(0.1);
    assert!(sees(&b, new) && sees(&b, foe));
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

/// The plugins in Python below `dir`: files, and folders with a `mod.toml`.
fn python_plugins(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.join("mod.toml").is_file() {
            if path.join("main.py").is_file() {
                out.push(path);
            }
        } else if path.is_dir() {
            python_plugins(&path, out);
        } else if path.extension().is_some_and(|e| e == "py") {
            out.push(path);
        }
    }
}

fn shipped() -> Vec<PathBuf> {
    let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods");
    let mut plugins = Vec::new();
    python_plugins(&mods, &mut plugins);
    plugins.retain(|f| !f.to_string_lossy().ends_with("_test.py"));
    plugins
}

/// None of them asks for something that is not possible, neither while it is loaded nor when the
/// first players come and go.
#[test]
fn every_plugin_that_is_shipped_starts_without_an_error() {
    let plugins = shipped();
    assert!(plugins.len() > 25, "{plugins:?}");
    for plugin in plugins {
        println!("{}", plugin.display());
        let mut b = Bench::new(&[plugin.to_str().unwrap()]);
        b.join("One", 1, false);
        let two = b.join("Two", 2, false);
        b.run(3.0);
        b.leave(two);
        b.run(0.5);
        b.finish();
    }
}

/// Two want the command /skins and two want /shop: the second one is told, and all of them go on.
#[test]
fn all_shipped_plugins_run_on_one_server() {
    let plugins = shipped();
    let paths: Vec<_> = plugins.iter().map(|p| p.to_str().unwrap()).collect();
    let mut b = Bench::new(&paths);
    b.join("One", 1, false);
    b.join("Two", 2, false);
    b.run(3.0);
    let host = &b.server.game().host;
    let all = host.list_mods();
    assert_eq!(all.len(), plugins.len());
    for m in all {
        assert_eq!(m.status, cs_mod_host::ModStatus::Active, "{}", m.id);
    }
    for fault in host.list_faults() {
        println!("{}: {}", fault.mod_id, fault.error);
        assert_eq!(fault.trigger, "init", "{fault:?}");
    }
}
