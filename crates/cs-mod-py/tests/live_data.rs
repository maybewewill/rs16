//! `PlayerData`: what plugins keep about players.

mod bench;
mod plain;

use std::path::{Path, PathBuf};

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{plugin, said};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::Bench;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cs16-players-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn text(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn server(dir: &Path, plugins: &[(&str, &str)]) -> Bench {
    let mut host = ServerModHost::with_data_dir(dir);
    attach_python_runtime(&mut host);
    for (id, body) in plugins {
        let source = plugin(id, body);
        host.load_python_source(id, &format!("{id}.py"), &source, None)
            .unwrap();
    }
    Bench::with_host(host, &[], ServerAssets::default())
}

const POINTS: &str = r#"
from cs16 import PlayerData
data = PlayerData(points=0, ratio=0.5, skin="none", hints=True)
bank = PlayerData("bank", money=100)

@mod.hook("player_spawn", phase="post")
def on_spawn(ev):
    ev.player.chat(f"spawn {data[ev.player].points}")

@mod.chat_command("/more")
def more(player, args):
    me = data[player]
    me.points += 10
    me.ratio = me.ratio * 2
    if args:
        me.skin = args
    if me.hints:
        me.hints = False
    bank.add(player, "money", 5)
    player.chat(f"{me.points} {me.ratio} {me.skin} {data.saved(player)} {me.hints == False}")
"#;

const BANK: &str = r#"
from cs16 import PlayerData
bank = PlayerData("bank", money=100)

@mod.chat_command("/bank")
def show(player, args):
    player.chat(f"money {bank[player].money}")
"#;

#[test]
fn values_are_there_again_when_the_player_comes_back() {
    let dir = Folder::new("back");
    let plugins = [("points", POINTS), ("bank", BANK)];
    let mut b = server(&dir.0, &plugins);
    let who = b.join_from_afar("Saver", 1);
    b.expect_seen(who, "joining", "chat", "spawn 0");
    b.expect(who, "say /more", "chat", "10 1.0 none True True");
    b.expect(who, "say /more pirate", "chat", "20 2.0 pirate True True");
    b.expect(who, "say /bank", "chat", "money 110");
    // The writing is not at the end of the server only.
    b.run(1.0);
    std::thread::sleep(std::time::Duration::from_millis(2100));
    b.run(0.1);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        dir.text("players-points.json")
            .contains(" points\": \"20\"")
    );
    b.finish();
    drop(b);
    assert!(dir.text("shared-bank.json").contains(" money\": \"110\""));

    // Another run of the server, and a newer version of the plugin, where the skin is a number.
    let newer = POINTS.replace("skin=\"none\"", "skin=7");
    let mut b = server(&dir.0, &[("points", &newer), ("bank", BANK)]);
    let who = b.join_from_afar("Saver", 1);
    b.expect_seen(who, "joining", "chat", "spawn 20");
    b.expect(who, "say /more", "chat", "30 4.0 7 True True");
    b.expect(who, "say /bank", "chat", "money 115");
    b.finish();
}

#[test]
fn two_players_behind_one_address_have_their_own_values() {
    let dir = Folder::new("house");
    let mut b = server(&dir.0, &[("points", POINTS)]);
    let first = b.join_from_afar("First", 1);
    let second = b.join_from_afar("Second", 2);
    b.expect(first, "say /more", "chat", "10 1.0 none True True");
    b.expect(second, "say /more sun", "chat", "10 1.0 sun True True");
    b.expect(first, "say /more", "chat", "20 2.0 none True True");
    b.leave(first);
    // Alone and first at the next visit, and still not the other one.
    b.leave(second);
    let second = b.join_from_afar("Second", 2);
    b.expect(second, "say /more", "chat", "20 2.0 sun True True");
    let first = b.join_from_afar("First", 1);
    b.expect(first, "say /more", "chat", "30 4.0 none True True");
    b.finish();
}

#[test]
fn who_has_no_id_keeps_values_until_they_leave() {
    let dir = Folder::new("guest");
    let mut b = server(&dir.0, &[("points", POINTS)]);
    let who = b.join("Guest", 1, false);
    b.expect(who, "say /more", "chat", "10 1.0 none False True");
    b.expect(who, "say /more", "chat", "20 2.0 none False True");
    b.leave(who);
    let again = b.join("Guest", 1, false);
    b.expect(again, "say /more", "chat", "10 1.0 none False True");
    b.finish();
    drop(b);
    assert_eq!(dir.text("players-points.json"), "");
}

const REFUSED: &str = r#"
from cs16 import PlayerData
data = PlayerData(points=0, name="x")

def refused(what, why):
    try:
        what()
        note("done")
    except ValueError as error:
        note("ok" if why in str(error) else str(error))

@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    me = data[p]
    refused(lambda: me.point, "only name, points")
    refused(lambda: data.set(p, "points", "many"), "`points` must be a whole number")
    refused(lambda: data.set(p, "points", 1.5), "`points` must be a whole number")
    refused(lambda: data.set(p, "name", "x" * 256), "at most 255 bytes")
    refused(lambda: data.add(p, "name", 1), "nothing to add")
    refused(lambda: data[20].points, "a player who is in the game")
    refused(lambda: PlayerData("Bank", x=0), "small letters")
    refused(lambda: PlayerData(), "1 to 64 fields")
    refused(lambda: PlayerData(points="many"), "is a whole number in the plugin")
    refused(lambda: PlayerData(at=(1, 2, 3)), "the default of `at`")
    note(f"{me.points} {me.name}")
"#;

#[test]
fn nonsense_is_refused() {
    let told = said(&[("refused", REFUSED)], 1, 2.5);
    assert_eq!(told[0], "ok ok ok ok ok ok ok ok ok ok 0 x");
}

/// The values of `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_keep_values() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let host = host_with_wasm(id, r#""timers", "storage""#, wasm);
        let mut b = bench::Bench::with_host(host);
        b.add_bots(1);
        b.run(1.0);
        assert!(b.active(id));
        let told = b.stored(id, "data").unwrap();
        assert_eq!(told, "0 none 15 pirate 0.5 false refused ", "{id}");
    }
}
