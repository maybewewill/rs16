//! The examples of docs/MODDING.md: each is loaded as the page has it, and a player with the
//! original client does what makes it run.

mod bench;
mod plain;

use std::sync::Arc;

use cs_assets::bsp::Entity;
use cs_engine::ServerAssets;
use cs_engine::walk_game::buttons::IN_ATTACK;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::Bench;

const GUIDE: &str = include_str!("../../../docs/MODDING.md");
const CLASSES: &str = "### Classes for whole features";

/// All the Python code of the page.
fn all_code() -> Vec<String> {
    let guide = GUIDE.replace("\r\n", "\n");
    let parts = guide.split("```python\n").skip(1);
    parts
        .map(|part| part[..part.find("```").unwrap()].to_string())
        .collect()
}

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

/// The examples outside of the classes, by a line that only they have. Each has its test below.
const OTHERS: [&str; 19] = [
    "def cmd_rs(",
    "def pack(",
    "def mirror(",
    "def lamp(",
    "def blast(",
    "def slow_doors(",
    "def cold(",
    "def guard(",
    "def read_words(",
    "def tidy(",
    "def boost(",
    "def rate(",
    "def who(",
    "def report(",
    "weapon = player.weapon()",
    "r.bomb == ",
    "def slay(",
    "def pm(",
    "past.watch(",
];

/// Code that nobody tries here is named.
#[test]
fn no_example_is_left_out() {
    for code in all_code() {
        let class = code.contains("from cs16 import") && !code.contains("import Vault");
        let tried = OTHERS.iter().filter(|line| code.contains(**line)).count();
        // Those of the classes and of the weapons are found by their titles, and the head of the
        // classes is in all of them.
        assert!(
            tried == 1 || (tried == 0 && class),
            "{tried} tests for:\n{code}"
        );
    }
}

const HEAD: &str = r#"
from cs16 import mod
@mod.info(id="guide", version="1.0.0", permissions=["entities", "messages", "raw_messages",
          "commands", "timers", "storage", "files", "cvars", "client_cmd", "admins", "traces",
          "weapons"])
def _meta(): pass
"#;

/// The example with this line, and `more` behind it, on a map with these entities. "Admin" is
/// there, and "Bob" of the other team in front of them.
fn other(line: &str, more: &str, entities: &[&[(&str, &str)]]) -> Bench {
    let code = all_code().into_iter().find(|code| code.contains(line));
    run(&code.unwrap_or_else(|| panic!("no {line}")), more, entities)
}

fn run(code: &str, more: &str, entities: &[&[(&str, &str)]]) -> Bench {
    let head = if code.contains("mod.info(") { "" } else { HEAD };
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.set_files_dir(folder());
    host.load_python_source("guide", "guide.py", &format!("{head}{code}{more}"), None)
        .unwrap_or_else(|e| panic!("{e}: {code}"));
    let mut map = bench::walls();
    map.entities
        .retain(|e| !e.classname().starts_with("info_player"));
    let places: [&[(&str, &str)]; 2] = [
        &[
            ("classname", "info_player_start"),
            ("origin", "-620 -300 40"),
        ],
        &[
            ("classname", "info_player_deathmatch"),
            ("origin", "-500 -300 40"),
        ],
    ];
    for entity in places.iter().chain(entities) {
        let pair = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
        map.entities.push(Entity {
            properties: entity.iter().map(pair).collect(),
        });
    }
    let configs = folder();
    let mut b = Bench::on_map(host, &[], ServerAssets::default(), map, &configs);
    b.join("Admin", 2, false);
    b.join_from_afar("Bob", 1);
    // The game begins anew when both teams have somebody.
    b.run(6.0);
    b
}

/// Where the plugins of the test that runs have their files.
fn folder() -> std::path::PathBuf {
    let test = std::thread::current().name().unwrap_or("guide").to_string();
    let name = format!("guide-{}-{}", test.replace(':', "-"), std::process::id());
    std::env::temp_dir().join(name)
}

/// Admin writes this into the chat, and somebody is told or shown the text.
fn say(b: &mut Bench, line: &str, who: usize, text: &str) {
    b.run(0.8);
    b.players[who].seen.clear();
    b.send(0, &format!("say {line}"));
    b.expect_seen(who, line, "", text);
}

/// They look at the other one and shoot.
fn shoot(b: &mut Bench, who: usize) {
    b.players[who].angles = [0.0, if who == 0 { 0.0 } else { 180.0 }, 0.0];
    b.run(0.3);
    b.press(who, IN_ATTACK);
    b.run(0.4);
}

const HEALTH: &str = r#"
@mod.chat_command("/health")
def health(player, args):
    for one in mod.players():
        player.chat(f"{one.name} has {one.health:.0f}, alive {one.alive}")
"#;

#[test]
fn a_command_and_a_hook() {
    let hurt = r#"
@mod.chat_command("/hurt")
def hurt(player, args):
    for other in mod.players():
        if other != player:
            other.damage(20, player)
"#;
    let mut b = other("def cmd_rs(", &format!("{hurt}{HEALTH}"), &[]);
    say(&mut b, "/rs", 0, "[RS]");
    // An admin does 15 % more harm.
    b.run(0.8);
    b.send(0, "say /hurt");
    say(&mut b, "/health", 0, "Bob has 77");
    b.finish();
}

#[test]
fn what_one_viewer_sees() {
    let mut b = other("def pack(", "", &[]);
    b.players[0].all = Some(Vec::new());
    b.run(0.5);
    let all = b.players[0].all.take().unwrap();
    let seen = all
        .iter()
        .any(|l| l.contains("rendermode: 5") && l.contains("renderamt: 80"));
    assert!(seen, "{:?}", all.iter().rfind(|l| l.starts_with("Entity")));
    b.finish();
}

#[test]
fn a_mirror_for_bullets() {
    let more = r#"
@mod.chat_command("/mirror")
def make(player, args):
    for other in mod.players():
        if other != player:
            other.origin = (-620, 0, 40)

@mod.hook("bullet", 0)
def told(ev):
    mod.print_all(f"it flies {'back' if ev.end[0] < ev.start[0] else 'there'}")
"#;
    // Behind the place of Bob, who goes away.
    let wall: &[(&str, &str)] = &[
        ("classname", "func_wall"),
        ("model", "*1"),
        ("origin", "300 0 0"),
        ("targetname", "mirror"),
    ];
    let mut b = other("def mirror(", more, &[wall]);
    b.send(0, "say /mirror");
    b.players[0].seen.clear();
    shoot(&mut b, 0);
    b.expect_seen(0, "a shot", "", "it flies there");
    b.expect_seen(0, "a shot", "", "it flies back");
    b.finish();
}

#[test]
fn a_thing_that_goes_by_itself() {
    let count = r#"
@mod.chat_command("/lamps")
def lamps(player, args):
    all = [e for e in mod.entities("info_target") if e.model == "models/w_c4.mdl"]
    player.chat(f"{len(all)} lamps")
"#;
    let mut b = other("def lamp(", count, &[]);
    b.send(0, "say /lamp");
    say(&mut b, "/lamps", 0, "1 lamps");
    b.run(5.0);
    say(&mut b, "/lamps", 0, "0 lamps");
    b.finish();
}

#[test]
fn a_blast_and_a_door() {
    // Behind Bob.
    let door: &[(&str, &str)] = &[
        ("classname", "func_door"),
        ("model", "*1"),
        ("origin", "300 0 0"),
    ];
    let mut b = other("def blast(", HEALTH, &[door]);
    say(&mut b, "/open", 0, "You see Bob");
    b.players[0].angles = [20.0, 0.0, 0.0];
    b.run(0.8);
    b.send(0, "say /blast");
    b.run(0.8);
    b.expect(0, "say /health", "", "Bob has ");
    let whole = b.players[0].seen.iter().any(|l| l.contains("Bob has 100"));
    assert!(!whole, "{:#?}", b.players[0].seen);
    b.finish();
}

#[test]
fn a_key_of_the_map() {
    let speed = r#"
@mod.chat_command("/speed")
def speed(player, args):
    for door in mod.entities("func_door"):
        player.chat(f"speed {door.speed:.0f}")
"#;
    let door: &[(&str, &str)] = &[
        ("classname", "func_door"),
        ("model", "*1"),
        ("speed", "100"),
    ];
    let mut b = other("def slow_doors(", speed, &[door]);
    say(&mut b, "/speed", 0, "speed 20");
    b.finish();
}

#[test]
fn messages_of_the_game() {
    let kill = r#"
@mod.chat_command("/slay")
def slay(player, args):
    player.slay()

@mod.hook("user_message", 1, only="DeathMsg")
def told(ev):
    mod.print_all("somebody died")
"#;
    let mut b = other("def cold(", kill, &[]);
    b.players[0].all = Some(Vec::new());
    b.run(0.8);
    b.send(0, "say /cold");
    let all = b.players[0].all.take().unwrap();
    assert!(all.iter().any(|l| l.contains("StatusIcon")), "no icon");
    say(&mut b, "/slay", 1, "somebody died");
    b.finish();
}

#[test]
fn an_order_for_bots() {
    let start = |origin| [("classname", "info_player_start"), ("origin", origin)];
    let (one, two) = (start("-620 -100 40"), start("-620 100 40"));
    let peace = r#"
@mod.hook("server_activate", phase="post")
def peace(ev):
    mod.set_cvar("bot_zombie", "1")
"#;
    let mut b = other("def guard(", peace, &[&one, &two]);
    for _ in 0..2 {
        let _ = b.server.console_command("bot_add_ct");
    }
    let _ = b.server.console_command("sv_restart 1");
    b.run(4.0);
    say(&mut b, "/guard", 0, "stays with you");
    b.finish();
}

#[test]
fn files_of_the_plugin() {
    let b = other("def read_words(", "", &[]);
    b.finish();
    let read = |name: &str| std::fs::read_to_string(folder().join("guide").join(name));
    assert_eq!(read("words.txt").unwrap(), "# one word in a line\n");
    assert_eq!(read("logs/joined.txt").unwrap(), "Admin\nBob\n");
    let _ = std::fs::remove_dir_all(folder());
}

#[test]
fn a_vault() {
    let more = r#"
@mod.chat_command("/money")
def money(player, args):
    for other in mod.players():
        bank.set(other.steamid, "1600")
        player.chat(f"{other.name}: {bank.get(other.steamid)}")
"#;
    let mut b = other("def tidy(", more, &[]);
    say(&mut b, "/money", 0, "Bob: 1600");
    b.join_from_afar("Ann", 1);
    b.finish();
    let _ = std::fs::remove_dir_all(folder());
}

#[test]
fn a_cvar() {
    let more = r#"
@mod.hook("player_pre_think", phase="post")
def think(ev):
    if ev.player.velocity[2] > 200:
        ev.player.chat("up")
"#;
    let mut b = other("def boost(", more, &[]);
    say(&mut b, "/boost", 0, "up");
    b.finish();
}

#[test]
fn a_change_and_a_question() {
    let mut b = other("def rate(", "", &[]);
    let _ = b.server.console_command("mp_timelimit 33");
    say(&mut b, "/rate", 0, "your rate is");
    b.finish();
}

#[test]
fn about_a_player() {
    let mut b = other("def who(", "", &[]);
    say(&mut b, "/who", 0, "zoom");
    b.finish();
}

#[test]
fn who_hit_whom() {
    let weak = r#"
@mod.chat_command("/weak")
def weak(player, args):
    for one in mod.players():
        one.health = 60 if one == player else 5
"#;
    let mut b = other("def report(", weak, &[]);
    b.send(0, "say /weak");
    shoot(&mut b, 1);
    b.players[1].seen.clear();
    shoot(&mut b, 0);
    b.expect_seen(1, "their death", "", "You hit Admin 1 times for ");
    b.finish();
}

/// Lines that stand for themselves on the page, as a command.
fn lines(line: &str, before: &str, more: &str) -> Bench {
    let code = all_code().into_iter().find(|code| code.contains(line));
    let body = code.unwrap().replace('\n', "\n    ");
    let code = format!("@mod.chat_command(\"/go\")\ndef go(player, args):\n{before}    {body}\n");
    run(&code, more, &[])
}

#[test]
fn a_weapon_and_the_bomb() {
    let more = "    player.chat(f'{weapon.clip} rounds')\n";
    let mut b = lines(OTHERS[14], "    player.weapon().clip = 2\n", more);
    say(&mut b, "/go", 0, "30 rounds");
    b.finish();
}

#[test]
fn the_round() {
    let mut b = lines(OTHERS[15], "", "    player.chat(f'round {r.number}')\n");
    say(&mut b, "/go", 0, "round ");
    b.finish();
}

#[test]
fn the_past() {
    let code = all_code().into_iter().find(|c| c.contains(OTHERS[18]));
    let code = code.unwrap();
    let (first, then) = code.split_once("\n\n").unwrap();
    let then = then.trim_end().replace('\n', "\n    ");
    let code = format!(
        "{first}\n@mod.chat_command(\"/go\")\ndef go(player, args):\n    \
         dead, killer = player, mod.players()[1]\n    {then}\n    player.chat('seen')\n"
    );
    let mut b = run(&code, "", &[]);
    say(&mut b, "/go", 0, "seen");
    b.finish();
}

#[test]
fn a_command_for_admins() {
    let mut b = other("def slay(", HEALTH, &[]);
    say(&mut b, "/slay bob", 1, "slays Bob");
    say(&mut b, "/health", 0, "alive False");
    b.finish();
}

#[test]
fn a_regular_expression() {
    let mut b = other("def pm(", "", &[]);
    say(&mut b, "/pm Bob hello there", 0, "to Bob: hello there");
    b.finish();
}
