//! `Skins` with prices: what players buy is theirs for good.

mod bench;
mod plain;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bench::plugin;
use cs_engine::ServerAssets;
use cs_mod_host::{ServerModHost, WasmiRuntime};
use cs_mod_py::attach_python_runtime;
use cs_platform::ConfigStorage;
use plain::{Bench, seen};

const SOLD: &str = r#"
from cs16 import PlayerData, Skins
data = PlayerData(points=100)
skins = Skins("/skins", currency=(data, "points"))
skins.add("Usual one", model="arctic")
skins.add("Gold", model="vip", price=150)
skins.add("Dragon", model="guerilla", prize=True)

@mod.chat_command("/earn")
def earn(player, args):
    data[player].points += int(args)
    player.chat(f"points {data[player].points}")

@mod.chat_command("/owns")
def owns(player, args):
    player.chat(f"{args}: {skins.owns(player, args)}, {data[player].points} points")

@mod.chat_command("/give")
def give(player, args):
    player.chat(f"given {skins.give(player, args)}")

@mod.chat_command("/take")
def take(player, args):
    player.chat(f"taken {skins.take(player, args)}")

@mod.chat_command("/wear")
def wear(player, args):
    try:
        skins.choose(player, args)
        player.chat("chosen")
    except ValueError as e:
        player.chat(str(e))

@mod.chat_command("/look")
def look(player, args):
    model = mod.entity(player.slot + 1).model.split("/")[-1]
    player.chat(f"look {model} {skins.chosen(player)}")
"#;

/// A folder for what the server keeps.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cs16-sold-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load(host: &mut ServerModHost, body: &str) {
    host.load_python_source("skins", "skins.py", &plugin("skins", body), None)
        .unwrap();
}

fn with(mut host: ServerModHost, body: &str) -> Bench {
    attach_python_runtime(&mut host);
    load(&mut host, body);
    let files = ServerAssets {
        model_loader: Some(Arc::new(|_: &str| Some(Vec::new()))),
        ..ServerAssets::default()
    };
    Bench::with_host(host, &[], files)
}

fn server(dir: &Folder, body: &str) -> Bench {
    with(ServerModHost::with_data_dir(&dir.0), body)
}

/// Line 1 of the menu is the usual look, 3 is Gold and 4 the Dragon.
const GOLD: &str = "menuselect 3";

#[test]
fn a_skin_is_paid_once_and_stays() {
    let dir = Folder::new("stays");
    let mut b = server(&dir, SOLD);
    let who = b.join_from_afar("Buyer", 1);

    // Too poor: the line is grey and does nothing.
    b.expect(who, "say /skins", "menu", "Gold 150 points (too expensive)");
    b.expect_seen(who, "say /skins", "menu", "\\w100 points");
    b.expect_seen(who, "say /skins", "menu", "Dragon (a prize, not for sale)");
    b.send(who, GOLD);
    b.expect(who, "say /owns Gold", "chat", "Gold: False, 100 points");
    b.expect(
        who,
        "say /wear Gold",
        "chat",
        "does not have the skin `Gold`",
    );
    b.expect(who, "say /look", "chat", "look terror.mdl None");

    b.expect(who, "say /earn 100", "chat", "points 200");
    b.expect(who, "say /skins", "menu", "Gold \\y150 points");
    b.expect(who, GOLD, "chat", "You bought: Gold");
    b.expect_seen(who, GOLD, "menu", "Gold \\r*");
    b.expect(who, "say /look", "chat", "look vip.mdl Gold");
    // A second time costs nothing.
    b.send(who, GOLD);
    assert!(seen(&b, who, "chat").iter().all(|l| !l.contains("bought")));
    b.expect(who, "say /owns Gold", "chat", "Gold: True, 50 points");

    // The plugin is loaded again.
    let host = &mut b.server.game_mut().host;
    assert!(host.unload_mod("skins"));
    load(host, SOLD);
    b.run(1.0);
    b.expect(who, "say /owns Gold", "chat", "Gold: True, 50 points");
    b.expect(who, "say /look", "chat", "look vip.mdl Gold");
    b.finish();
    drop(b);

    // The server is started again.
    let mut b = server(&dir, SOLD);
    let who = b.join_from_afar("Buyer", 1);
    b.expect(who, "say /owns Gold", "chat", "Gold: True, 50 points");
    b.expect(who, "say /look", "chat", "look vip.mdl Gold");
    b.finish();
}

#[test]
fn it_stays_theirs_when_the_plugin_changes() {
    let dir = Folder::new("changes");
    let mut b = server(&dir, SOLD);
    let who = b.join_from_afar("Buyer", 1);
    b.send(who, "say /earn 100");
    b.send(who, "say /skins");
    b.expect(who, GOLD, "chat", "You bought: Gold");
    b.finish();
    drop(b);

    let gold = "\"Gold\", model=\"vip\", price=150";
    assert!(SOLD.contains(gold));
    let versions = [
        // Dearer, with another name, with other files.
        ("\"Gold\", model=\"vip\", price=900", "Gold"),
        ("\"Golden\", model=\"vip\", price=150", "Golden"),
        ("\"Gold\", model=\"leet\", price=150", "Gold"),
    ];
    for (now, name) in versions {
        let mut b = server(&dir, &SOLD.replace(gold, now));
        let who = b.join_from_afar("Buyer", 1);
        let owns = format!("{name}: True, 50 points");
        b.expect(who, &format!("say /owns {name}"), "chat", &owns);
        b.expect(who, &format!("say /wear {name}"), "chat", "chosen");
        b.finish();
    }

    // The skin that the player wears is not in the plugin any more. They can get their points back.
    let without = SOLD.replace(&format!("skins.add({gold})"), "");
    let mut b = server(&dir, &without);
    let who = b.join_from_afar("Buyer", 1);
    b.expect(who, "say /look", "chat", "look terror.mdl");
    b.expect(who, "say /skins", "menu", "Usual one");
    b.expect(who, "say /owns Gold", "chat", "Gold: True");
    b.expect(who, "say /take Gold", "chat", "taken True");
    b.expect(who, "say /take Gold", "chat", "taken False");
    b.expect(who, "say /owns Gold", "chat", "Gold: False");
    b.finish();
}

#[test]
fn two_players_behind_one_address_have_their_own_skins() {
    let dir = Folder::new("house");
    let mut b = server(&dir, SOLD);
    let first = b.join_from_afar("First", 1);
    let second = b.join_from_afar("Second", 1);
    b.expect(second, "say /give Gold", "chat", "given True");
    b.expect(second, "say /give Gold", "chat", "given False");
    b.expect(first, "say /owns Gold", "chat", "Gold: False");
    b.leave(first);
    b.leave(second);
    let second = b.join_from_afar("Second", 1);
    b.expect(second, "say /owns Gold", "chat", "Gold: True, 100 points");
    b.finish();
}

#[test]
fn prizes_are_given_and_taken() {
    let mut b = with(ServerModHost::new(), SOLD);
    let who = b.join("Tester", 1, false);
    b.send(who, "say /earn 9000");
    b.send(who, "say /skins");
    b.send(who, "menuselect 4");
    b.expect(
        who,
        "say /owns Dragon",
        "chat",
        "Dragon: False, 9100 points",
    );
    b.expect(who, "say /give Dragon", "chat", "given True");
    b.expect(who, "say /skins", "menu", "\\r4.\\w Dragon\n");
    b.send(who, "menuselect 4");
    b.expect(who, "say /look", "chat", "look guerilla.mdl Dragon");
    // Who loses it wears the usual look.
    b.expect(who, "say /take Dragon", "chat", "taken True");
    b.expect(who, "say /look", "chat", "look terror.mdl None");
    // What has no price is everybody's.
    b.expect(who, "say /owns Usual one", "chat", "Usual one: True");
    b.finish();
}

#[test]
fn without_a_currency_it_is_the_money_of_the_game() {
    let body = SOLD.replace(", currency=(data, \"points\")", "")
        + r#"
@mod.chat_command("/money")
def money(player, args):
    if args:
        player.set_money(int(args))
    player.chat(f"money {player.money}")
"#;
    let mut b = with(ServerModHost::new(), &body);
    let who = b.join("Tester", 1, false);
    b.send(who, "say /money 1000");
    b.expect(who, "say /skins", "menu", "Gold \\y$150");
    b.expect(who, GOLD, "chat", "You bought: Gold");
    b.expect(who, "say /money", "chat", "money 850");
    b.finish();
}

/// Keeps values in memory, and writes nothing whose name has `refuses` in it.
#[derive(Clone, Default)]
struct Memory {
    values: BTreeMap<String, String>,
    refuses: Arc<Mutex<Option<&'static str>>>,
}

impl ConfigStorage for Memory {
    fn load(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }

    fn save(&mut self, key: &str, value: &str) -> Result<(), String> {
        if self
            .refuses
            .lock()
            .unwrap()
            .is_some_and(|x| key.contains(x))
        {
            return Err("full".to_string());
        }
        self.values.insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn remove(&mut self, key: &str) -> Result<(), String> {
        self.values.remove(key);
        Ok(())
    }
}

#[test]
fn the_money_goes_and_the_skin_comes_or_neither() {
    let memory = Memory::default();
    let refuses = Arc::clone(&memory.refuses);
    let runtime = Box::new(WasmiRuntime::new());
    let mut b = with(ServerModHost::with_runtime(runtime, Box::new(memory)), SOLD);
    let who = b.join_from_afar("Buyer", 1);
    b.send(who, "say /earn 100");
    // The name of the skin, its files, and the money cannot be written.
    for what in [" own_", " files_", " points"] {
        *refuses.lock().unwrap() = Some(what);
        b.send(who, "say /skins");
        b.expect(who, GOLD, "chat", "Gold: not now, you keep your money");
        *refuses.lock().unwrap() = None;
        b.expect(who, "say /owns Gold", "chat", "Gold: False, 200 points");
    }
    b.send(who, "say /skins");
    b.expect(who, GOLD, "chat", "You bought: Gold");
    b.expect(who, "say /owns Gold", "chat", "Gold: True, 50 points");
    b.finish();
}
