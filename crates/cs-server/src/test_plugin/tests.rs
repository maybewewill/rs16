use super::*;

use cs_mod_api::CsModArchive;

/// A folder with the files of a plugin.
struct Files(Folder);

impl Files {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("runner-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        Self(Folder(dir))
    }

    /// The report without the milliseconds, and how many passed and failed.
    fn run(&self, file: &str, more: &[&str]) -> (Vec<String>, Result<(usize, usize), String>) {
        let file = self.0.0.join(file).to_string_lossy().into_owned();
        let mut args = vec!["--test-plugin".to_string(), file];
        args.extend(more.iter().map(|a| a.to_string()));
        let mut lines = Vec::new();
        let done = run(&args, &mut |line| lines.push(line));
        (lines, done)
    }
}

/// A plugin with everything a test has to get along with: a timer in every frame that makes many
/// new values, hooks, a menu, stored values.
const SHOP: &str = r#"
from cs16 import mod

@mod.info(id="shop", permissions=["entities", "messages", "menus", "timers"])
def info():
    pass

ticks = [0]

@mod.timer(0.01)
def busy():
    ticks[0] += 1
    many = [[i, str(i)] for i in range(300)]

@mod.chat_command("/shop")
def shop(player, args):
    menu = mod.menu("Shop", callback=pick)
    menu.add_item("Armor", "armor")
    menu.add_item("Nothing", "nothing")
    player.show_menu(menu)

def pick(player, info):
    if info == "armor":
        player.set_armor(100)
        player.print("You bought armor")
"#;

#[test]
fn a_plugin_hears_at_once_what_its_test_did() {
    let plugin = r#"
from cs16 import mod, Team

mod.info(id="ends", permissions=["entities"])
heard = []

@mod.hook("round_end", phase="post")
def ended(ev):
    heard.append(mod.round.winner)

def test_the_end_of_a_round(t):
    t.player("Ann", team="t")
    t.player("Bob")
    heard.clear()
    assert mod.end_round(Team.CT)
    assert heard == [], heard
    t.wait(0.1)
    assert heard == [2], heard
"#;
    let files = Files::new("ends", &[("ends.py", plugin)]);
    let (lines, done) = files.run("ends.py", &[]);
    assert_eq!(done, Ok((2, 0)), "{lines:?}");
}

#[test]
fn every_player_has_an_own_id() {
    let plugin = r#"
from cs16 import mod, PlayerData

mod.info(id="ids", permissions=["storage"])
data = PlayerData(wins=0)

def test_two_players(t):
    ann, bob = t.player("Ann"), t.player("Bob", team="t")
    assert ann.steamid != bob.steamid, ann.steamid
    data[ann].wins = 3
    mod.storage[bob.steamid] = 5
    t.change_map("other")
    assert (data[ann].wins, data[bob].wins) == (3, 0)
    assert mod.storage.get(bob.steamid) == "5" and mod.storage.get(ann.steamid) is None
"#;
    let files = Files::new("ids", &[("ids.py", plugin)]);
    let (lines, done) = files.run("ids.py", &[]);
    assert_eq!(done, Ok((2, 0)), "{lines:?}");
}

#[test]
fn a_test_waits_while_the_server_calls_its_plugin() {
    let files = Files::new(
        "good",
        &[
            ("shop.py", SHOP),
            (
                "shop_test.py",
                r#"from cs16 import mod

def far(a, b):
    return sum([(a.origin[i] - b.origin[i]) ** 2 for i in range(3)]) ** 0.5

def test_a_loop_goes_on_after_every_wait(t):
    seen = []
    for i in [1, 2, 3]:
        name = "round " + str(i)
        t.wait(1)
        seen.append(name)
    assert seen == ["round 1", "round 2", "round 3"]

def test_the_menu_sells_armor(t):
    p = t.player("Ann")
    p.set_armor(0)
    t.say(p, "/shop")
    t.expect(p, "Armor")
    t.choose(p, 1)
    assert "You bought armor" in t.expect(p, "bought")
    assert p.armor == 100
    assert not t.saw(p, "Shop")

def test_players_move_and_look(t):
    p, bot = t.player("Ann", "ct"), t.bot("t")
    assert bot.team != p.team
    t.look_at(p, bot)
    before = far(p, bot)
    t.press(p, "forward", 0.5)
    assert far(p, bot) < before - 50
    t.wait(0.1)
    t.wait_until(lambda: p.is_alive, 1)
    assert t.console("mp_freezetime").count("0") > 0
    t.new_round()
    t.change_map("other_room")
    assert mod.map_name == "other_room"
    t.say(p, "/shop")
    t.expect(p, "Armor")
"#,
            ),
        ],
    );
    let (lines, done) = files.run("shop.py", &[]);
    assert_eq!(done, Ok((4, 0)), "{lines:#?}");
    assert!(lines[3].starts_with("ok      a server with 32 bots: the plugin takes "));
    let (lines, done) = files.run("shop.py", &["--test", "menu"]);
    assert_eq!(done, Ok((2, 0)), "{lines:#?}");
}

/// Plugins that come with the server and have a `NAME_test.py` beside them.
#[test]
fn our_own_plugins_pass_their_tests() {
    let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods");
    let mut tested = Vec::new();
    for folder in std::fs::read_dir(mods).unwrap() {
        for file in std::fs::read_dir(folder.unwrap().path()).unwrap() {
            let file = file.unwrap().path().to_string_lossy().into_owned();
            let Some(name) = file.strip_suffix("_test.py") else {
                continue;
            };
            let args = ["--test-plugin".to_string(), format!("{name}.py")];
            let mut lines = Vec::new();
            let done = run(&args, &mut |line| lines.push(line));
            assert!(matches!(done, Ok((1.., 0))), "{name}: {done:?} {lines:#?}");
            tested.push(name.replace('\\', "/"));
        }
    }
    assert!(
        tested.iter().any(|name| name.ends_with("/timer")),
        "{tested:?}"
    );
}

/// The tests are in the plugin itself, and each of them is red in its own way.
#[test]
fn a_red_test_says_what_is_wrong_and_where() {
    let files = Files::new(
        "bad",
        &[(
            "bad.py",
            r#"from cs16 import mod

@mod.chat_command("/boom")
def boom(player, args):
    return {}["nothing"]

def test_compares(t):
    assert 1 + 1 == 3

def test_misses_a_text(t):
    p = t.player("Ann")
    p.print("something else")
    t.expect(p, "hello", 1)

def test_the_plugin_makes_an_error(t):
    p = t.player("Ann")
    t.say(p, "/boom")

def test_never_ends(t):
    t.wait(1)
    while True: pass

def test_waits_for_ever(t):
    while True:
        t.wait(100)

def test_catches_the_end(t):
    while True:
        try:
            t.wait(100)
        except AssertionError:
            pass

def test_a_bot_has_no_menu(t):
    t.choose(t.bot(), 1)

def test_loads_itself_anew(t):
    t.console("mod_reload bad")
    t.wait(1)
"#,
        )],
    );
    let (lines, done) = files.run("bad.py", &[]);
    let report = lines.join("\n");
    assert_eq!(done, Ok((1, 8)), "{report}");
    for part in [
        "FAILED  test_compares\n        bad.py, line 8: assertion failed: 2 == 3",
        "FAILED  test_misses_a_text\n        bad.py, line 13: Ann saw no \"hello\"; they were told:",
        "something else",
        "bad made an error in ",
        "KeyError",
        "FAILED  test_never_ends\n        bad.py, line 21: stopped, it does not end by itself",
        "FAILED  test_waits_for_ever\n        bad.py, line 25: stopped: the test runs for too long",
        "FAILED  test_catches_the_end\n",
        "only for players that `t.player` made, not for bots",
        "bad was loaded anew or stopped during the test",
        "ok      a server with 32 bots",
    ] {
        assert!(report.contains(part), "{part:?} is not in\n{report}");
    }
}

#[test]
fn what_cannot_run_says_why() {
    let files = Files::new(
        "none",
        &[
            ("empty.py", "from cs16 import mod\n"),
            ("broken.py", "def f(:\n"),
        ],
    );
    let why = |file: &str, more: &[&str]| files.run(file, more).1.unwrap_err();
    assert!(why("empty.py", &[]).contains("has no test: write `def test_something(t):`"));
    assert!(why("missing.py", &[]).starts_with("there is no "));
    let broken = why("broken.py", &[]);
    assert!(
        broken.contains("broken.py") && broken.contains("SyntaxError"),
        "{broken}"
    );
    assert!(why("empty.py", &["--tset", "x"]).starts_with("unknown option --tset"));
}

/// In a folder and packed; the plugin itself does not load them.
#[test]
fn the_texts_of_a_package_come_with_it() {
    let parts = [
        (
            "mod.toml",
            "id = \"polite\"\nversion = \"1.0.0\"\napi_version = 2\nentry_server = \"main.py\"\n\
             permissions = [\"messages\"]\n",
        ),
        ("lang.toml", "[en]\nPOLITE_HI = \"Hello, {player}!\"\n"),
        (
            "main.py",
            "from cs16 import mod\n\n@mod.chat_command(\"/hi\")\ndef hi(player, args):\n    \
             player.chat(player.tr(\"POLITE_HI\", player=player.name))\n",
        ),
        (
            "polite_test.py",
            "def test_says_hello(t):\n    p = t.player(\"Ann\")\n    t.say(p, \"/hi\")\n    \
             t.expect(p, \"Hello, Ann!\")\n",
        ),
    ];
    let files = Files::new("polite", &parts);
    let (lines, done) = files.run("", &[]);
    assert_eq!(done, Ok((2, 0)), "{lines:#?}");

    let entries = parts.map(|(name, text)| (name, text.as_bytes()));
    let packed = CsModArchive::write_zip(entries).unwrap();
    std::fs::write(files.0.0.join("polite.csmod"), packed).unwrap();
    let (lines, done) = files.run("polite.csmod", &[]);
    assert_eq!(done, Ok((2, 0)), "{lines:#?}");
}

/// The number of the hook is that of the round that starts, before and after the restart.
#[test]
fn rounds_are_counted_from_one() {
    let source = r#"from cs16 import mod

@mod.info(id="rounds", permissions=["entities"])
def info():
    pass

started = []

@mod.hook("round_start", phase="pre")
def before(ev):
    assert mod.round.number == ev.round_num
    started.append(("pre", ev.round_num))

@mod.hook("round_start", phase="post")
def after(ev):
    assert mod.round.number == ev.round_num
    started.append(("post", ev.round_num))

def rounds(t, last):
    bot = t.bot("t")
    for number in range(2, last + 1):
        bot.slay()
        t.wait_until(lambda: ("post", number) in started, 15)
        t.wait(0.5)
    both = []
    for number in range(1, last + 1):
        both += [("pre", number), ("post", number)]
    return both

def test_four_rounds_and_a_restart(t):
    t.player("Ann", "ct")
    started.clear()
    want = rounds(t, 4)
    assert started == want
    started.clear()
    t.new_round()
    assert started == [("pre", 1), ("post", 1)]

def test_another_map_begins_with_one(t):
    ann = t.player("Ann", "ct")
    rounds(t, 3)
    started.clear()
    t.change_map("other_room")
    t.command(ann, "jointeam 2")
    t.command(ann, "joinclass 1")
    t.bot("t")
    assert started[:2] == [("pre", 1), ("post", 1)]
"#;
    let files = Files::new("rounds", &[("rounds.py", source)]);
    let (lines, done) = files.run("rounds.py", &[]);
    assert_eq!(done, Ok((3, 0)), "{lines:#?}");
}

/// A greeting comes while the player still joins.
#[test]
fn what_a_plugin_says_to_a_player_who_joins_is_seen() {
    let source = r#"
from cs16 import mod

@mod.info(id="hello", permissions=["messages"])
def info():
    pass

@mod.hook("client_put_in_server", phase="post")
def joined(ev):
    ev.player.chat(f"Welcome, {ev.player.name}")

def test_greeting(t):
    ann = t.player("Ann")
    t.expect(ann, "Welcome, Ann")
    t.command(ann, "say hi")
    assert not t.saw(ann, "Welcome, Ann")
    ben = t.player("Ben", team="spectator")
    assert len([line for line in t.texts(ben) if "Welcome, Ben" in line]) == 1
    assert not t.saw(ann, "Welcome, Ben")
"#;
    let files = Files::new("hello", &[("hello.py", source)]);
    let (lines, done) = files.run("hello.py", &[]);
    assert_eq!(done, Ok((2, 0)), "{lines:#?}");
}

/// What only the map can refuse is an error too: here a command that another plugin has.
#[test]
fn a_declaration_that_fails_on_the_map_fails_the_run() {
    let shop = |id: &str, more: &str| {
        format!(
            "from cs16 import mod, Shop\n\
             @mod.info(id=\"{id}\", permissions=[\"menus\", \"messages\"])\n\
             def info():\n    pass\n\
             shop = Shop(\"{id}\", command=\"/goods\")\n{more}"
        )
    };
    let test = shop("two_test", "def test_nothing(t):\n    t.wait(1)\n");
    let files = Files::new(
        "two",
        &[("two.py", &shop("two", "")), ("two_test.py", &test)],
    );
    let (lines, done) = files.run("two.py", &[]);
    assert!(
        done.is_err() || done.is_ok_and(|(_, bad)| bad > 0),
        "{lines:#?}"
    );
    assert!(lines.join("\n").contains("/goods"), "{lines:#?}");
}

#[test]
fn the_vip_menu_opens_in_round_two_and_key_0_gives_nothing() {
    let tests = r#"

def test_the_menu(t):
    ann, bot = t.player("Ann", "ct", admin=True), t.bot("t")
    t.say(ann, "/vipmenu")
    t.wait(0.3)
    assert not t.saw(ann, "AK-47")
    bot.slay()
    t.wait_until(lambda: round_num == 2, 15)
    t.wait(0.5)
    ann.set_armor(5)
    t.say(ann, "/vipmenu")
    t.expect(ann, "AK-47")
    t.choose(ann, 0)
    t.wait(0.3)
    assert ann.armor == 5
    t.say(ann, "/vipmenu")
    t.expect(ann, "AK-47")
    t.choose(ann, 1)
    t.wait(0.3)
    assert ann.armor == 100
"#;
    let vip = include_str!("../../../../mods/community/vip_system.py");
    let files = Files::new("vip", &[("vip_system.py", &format!("{vip}{tests}"))]);
    let (lines, done) = files.run("vip_system.py", &["--test", "the_menu"]);
    assert_eq!(done, Ok((2, 0)), "{lines:#?}");
}

/// What `cargo xtask mod new --kind` starts from.
#[path = "../../../../xtask/src/mod_kinds.rs"]
#[expect(dead_code, reason = "used by xtask")]
mod mod_kinds;

/// The folder of a new plugin of the kind.
fn new_plugin(kind: &mod_kinds::Kind, server: &str, file: &str, source: &[u8]) -> Files {
    let permissions = kind.permissions;
    let manifest = format!(
        "id = \"{}\"\nversion = \"1.0.0\"\napi_version = 2\nentry_server = \"{file}\"\n\
         permissions = [{permissions}]\nfuel_per_frame = 500000\n",
        kind.name
    );
    let files = Files::new(
        &format!("{server}-{}", kind.name),
        &[("mod.toml", &manifest), (mod_kinds::TESTS, kind.test)],
    );
    std::fs::write(files.0.0.join(file), source).unwrap();
    files
}

fn all_green(files: &Files, what: &str) {
    let (lines, done) = files.run("", &[]);
    let (passed, bad) = done.unwrap_or_else(|why| panic!("{what}: {why}"));
    assert!(bad == 0 && passed > 1, "{what}: {lines:#?}");
}

#[test]
fn every_new_python_plugin_passes_its_tests() {
    for kind in &mod_kinds::KINDS {
        let source = kind.python.replace("{{id}}", kind.name);
        let source = source.replace("{{name}}", kind.name);
        let files = new_plugin(kind, "py", "main.py", source.as_bytes());
        all_green(&files, kind.name);
    }
}

/// The author of a weapon changes its numbers, and its tests say so.
#[test]
fn the_tests_of_a_new_weapon_notice_another_damage() {
    let kind = mod_kinds::find("weapon").unwrap();
    for damage in ["damage=1.55", "damage=1.65"] {
        let source = kind.python.replace("damage=1.6", damage);
        assert_ne!(source, kind.python);
        let files = new_plugin(kind, "changed", "main.py", source.as_bytes());
        let (lines, done) = files.run("", &["--test", "a_hit"]);
        assert_eq!(done.map(|(_, bad)| bad), Ok(1), "{damage}: {lines:#?}");
    }
}

/// The same tests for the same plugins in Rust.
#[test]
fn every_new_rust_plugin_passes_its_tests() {
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cs-mod-sdk");
    let sdk = sdk.to_string_lossy().replace('\\', "/");
    let target = std::env::temp_dir().join(format!("runner-wasm-{}", std::process::id()));
    let target = Folder(target);
    for kind in &mod_kinds::KINDS {
        let name = kind.name;
        let manifest = format!(
            "[workspace]\n[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
             [lib]\ncrate-type = [\"cdylib\"]\n[dependencies]\ncs-mod-sdk = {{ path = \"{sdk}\" }}\n"
        );
        let source = Files::new(
            &format!("rs-src-{name}"),
            &[("Cargo.toml", &manifest), ("lib.rs", kind.rust)],
        );
        let dir = &source.0.0;
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::rename(dir.join("lib.rs"), dir.join("src/lib.rs")).unwrap();
        // The versions of the game's own list: one that was withdrawn since would be refused without.
        let list = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock");
        std::fs::copy(list, dir.join("Cargo.lock")).unwrap();
        let mut cargo = std::process::Command::new(env!("CARGO"));
        cargo.args(["build", "--offline", "--release", "--jobs", "2"]);
        cargo.args(["--target", "wasm32-unknown-unknown", "--target-dir"]);
        let out = cargo.arg(&target.0).current_dir(dir).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: {said}");
        assert!(!said.contains("warning"), "{name}: {said}");
        let wasm = target.0.join("wasm32-unknown-unknown/release");
        let wasm = std::fs::read(wasm.join(format!("{name}.wasm"))).unwrap();
        all_green(&new_plugin(kind, "rs", "server.wasm", &wasm), name);
    }
}

#[test]
fn a_plugin_that_the_tested_one_needs_runs_beside_it() {
    let files = Files::new(
        "with",
        &[
            (
                "sums.py",
                r#"
from cs16 import mod

@mod.info(id="sums", permissions=["rpc"])
def info():
    pass

@mod.export_fn("sums.add")
def add(a, b):
    return a + b
"#,
            ),
            (
                "asks.py",
                r#"
from cs16 import mod, Plugin

@mod.info(id="asks", permissions=["rpc"])
def info():
    pass

def test_it_answers(t):
    assert Plugin("sums").add(2, 3) == 5
"#,
            ),
        ],
    );
    let sums = files.0.0.join("sums.py").to_string_lossy().into_owned();
    let (lines, done) = files.run("asks.py", &["--with", &sums]);
    assert_eq!(done, Ok((2, 0)), "{lines:?}");
    let (lines, done) = files.run("asks.py", &[]);
    assert_eq!(done, Ok((1, 1)), "{lines:?}");
    let (_, done) = files.run("asks.py", &["--with", "nowhere.py"]);
    assert!(done.unwrap_err().contains("nowhere.py"));

    // The file with the tests can name it, too; given twice it still runs once.
    let test = "def test_more(t):\n    pass\n";
    let write = |name: &str| {
        let text = format!("# --with {name}\n{test}");
        std::fs::write(files.0.0.join("asks_test.py"), text).unwrap();
    };
    write("sums.py");
    for more in [&[][..], &["--with", &sums]] {
        let (lines, done) = files.run("asks.py", more);
        assert_eq!(done, Ok((3, 0)), "{lines:?}");
    }
    write("gone.py");
    let (_, done) = files.run("asks.py", &[]);
    assert!(done.unwrap_err().contains("gone.py"));
}

const WORDS: &str = r#"
from cs16 import mod
mod.info(id="words", permissions=["files"])

@mod.hook("server_activate", phase="post")
def read(ev):
    if mod.read_file("words.txt") is None:
        mod.write_file("words.txt", "first\n")

@mod.chat_command("/word")
def word(player, args):
    mod.write_file("words.txt", "more\n", append=True)

def test_a_word_is_kept(t):
    t.say(t.player("Ann"), "/word")
    assert mod.read_file("words.txt") == "first\nmore\n"

def test_the_next_test_begins_without_it(t):
    assert mod.read_file("words.txt") == "first\n"
"#;

/// Each test has files of its own, and none of them stays.
#[test]
fn a_plugin_with_files_can_be_tested() {
    let files = Files::new("words", &[("words.py", WORDS)]);
    let (lines, done) = files.run("words.py", &[]);
    assert_eq!(done, Ok((3, 0)), "{lines:#?}");
    assert!(!files.0.0.join("words").exists());
}

const NO_RIGHTS: &str = r#"
from cs16 import mod
mod.info(id="nothing", permissions=[])

def test_it_may_do_nothing(t):
    ann = t.player("Ann")
    for what in (
        lambda: ann.kick("x"),
        lambda: ann.chat("x"),
        lambda: mod.server_exec("echo x"),
        lambda: mod.set_timer(1, print),
    ):
        try:
            what()
        except PermissionError:
            continue
        assert False, "it was allowed to"
    assert ann.name == "Ann"
"#;

#[test]
fn an_empty_list_of_permissions_gives_none() {
    let files = Files::new("nothing", &[("nothing.py", NO_RIGHTS)]);
    let (lines, done) = files.run("nothing.py", &[]);
    assert_eq!(done, Ok((2, 0)), "{lines:#?}");
    let without = NO_RIGHTS.replace(", permissions=[]", "");
    let files = Files::new("usual", &[("usual.py", &without)]);
    let (lines, done) = files.run("usual.py", &[]);
    assert_eq!(done, Ok((1, 1)), "{lines:#?}");
}
