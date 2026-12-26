//! The folder of files that a plugin has for itself, and the files of the game.

mod bench;

use std::path::PathBuf;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, plugin, said};
use cs_mod_api::LiveValue;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("live-files-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const NOTES: &str = r#"
@mod.hook("server_activate", phase="post")
def start(e):
    note(str(mod.read_file("config.txt")))
    note(str(mod.list_files()))
    mod.write_file("logs/day.txt", "one\n")
    mod.write_file("logs/day.txt", "zwei\n", append=True)
    note("+".join(mod.read_file("logs/day.txt").splitlines()))
    note(str(mod.file_info("logs/day.txt")[0]))
    note(str(mod.list_files()) + str(mod.list_files("logs")) + str(mod.list_files("none")))
    note(mod.hash_file("logs/day.txt", "crc32") + str(mod.hash_file("none.txt")))
    note(f"{mod.rename_file('logs/day.txt', 'old.txt')} {mod.delete_file('logs')}")
    note(f"{mod.delete_file('logs')} {mod.file_info('logs/day.txt')}")
    try:
        mod.read_file("../theirs/a.txt")
    except ValueError as error:
        note("refused" if "does not lead out" in str(error) else str(error))
    mod.write_file("large.txt", "x" * 5000)
    note(str(len(mod.read_file("large.txt"))))
"#;

#[test]
fn a_plugin_reads_and_writes_in_its_folder() {
    let dir = Folder::new("notes");
    std::fs::create_dir_all(dir.0.join("theirs")).unwrap();
    std::fs::write(dir.0.join("theirs/a.txt"), "theirs").unwrap();
    let source = plugin("notes", NOTES);
    let mut host = host_with(&[("notes", &source)]);
    host.set_files_dir(&dir.0);
    let (said, lines) = logged(|| {
        let mut b = Bench::with_host(host);
        b.run(0.5);
        b.stored("notes", "said").unwrap_or_default()
    });
    let errors: Vec<&String> = lines.iter().filter(|l| l.contains("Error")).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let expected = "None [] one+zwei 9 ['logs/']['day.txt']None 87dbf806None True True False None refused 5000";
    assert_eq!(said.trim(), expected);
    let old = std::fs::read_to_string(dir.0.join("notes/old.txt")).unwrap();
    assert_eq!(old, "one\nzwei\n");
}

const NUMBERS: &str = r#"
@mod.hook("server_activate", phase="post")
def numbers(e):
    mod.write_binary("a.dat", [1, 2, 3], "i32")
    mod.write_binary("a.dat", [-2, 70000], "i32", append=True)
    note(mod.read_binary("a.dat", "i32"), len(mod.read_binary("a.dat")))
    note(mod.read_binary("a.dat", "i16", at=12, count=3))
    note(mod.read_binary("a.dat", "u16", at=12, count=1), mod.read_binary("a.dat", "i8", 12, 1))
    note(mod.read_binary("a.dat", "u32", at=12, count=1), mod.read_binary("a.dat", "u8", 100))
    mod.write_binary("b.dat", (0.5, 3), "f32")
    note(mod.read_binary("b.dat", "f32"), mod.read_binary("none.dat"))
    mod.write_binary("b.dat", [])
    note(mod.file_info("b.dat")[0])
    refused(lambda: mod.write_binary("b.dat", [1, 256]), "256 does not fit into u8")
    refused(lambda: mod.write_binary("b.dat", [0.5]), "0.5 does not fit into u8")
    refused(lambda: mod.write_binary("b.dat", ["a"], "f32"), "a does not fit into f32")
    refused(lambda: mod.read_binary("a.dat", "f64"), "the kinds are u8, i8, u16")
    refused(lambda: mod.read_binary("a.dat", count=-1), "count is a number from 0 to 65536")
    refused(lambda: mod.read_binary("../theirs/a.txt"), "does not lead out")
    for _ in range(9):
        mod.write_binary("c.dat", list(range(256)) * 32, append=True)
    refused(lambda: mod.read_binary("c.dat"), "at most 65536 numbers at once")
    note(mod.read_binary("c.dat", at=65536 + 8191), len(mod.read_binary("c.dat", at=8192)))
"#;

#[test]
fn a_plugin_reads_and_writes_numbers() {
    let dir = Folder::new("numbers");
    let source = plugin("numbers", NUMBERS);
    let mut host = host_with(&[("numbers", &source)]);
    host.set_files_dir(&dir.0);
    let mut b = Bench::with_host(host);
    b.run(0.5);
    let expected = "[1, 2, 3, -2, 70000] 20 [-2, -1, 4464] [65534] [-2] [4294967294] [] \
                    [0.5, 3.0] None 0 [255] 65536 ";
    assert_eq!(b.stored("numbers", "said").as_deref(), Some(expected));
    let first = std::fs::read(dir.0.join("numbers/a.dat")).unwrap();
    assert_eq!(first[8..16], [3, 0, 0, 0, 0xfe, 0xff, 0xff, 0xff]);
}

const LOGS: &str = r#"
@mod.timer(0.2)
def later():
    mod.log_event("Plugin wrote\na line")
"#;

#[test]
fn a_line_goes_into_the_log_of_the_server() {
    let source = plugin("logs", LOGS);
    let mut b = Bench::new(&[("logs", &source)]);
    for line in ["mp_logfile 0", "log on"] {
        let _ = b.server.console_command(line);
    }
    b.run(0.5);
    let log = &b.server.logger().history;
    assert!(
        log.iter().any(|l| l.contains(": Plugin wrote?a line")),
        "{log:#?}"
    );
}

const NONE: &str = r#"
@mod.timer(0.2, repeat=False)
def later():
    try:
        mod.write_file("a.txt", "x")
    except ValueError as error:
        note("nothing" if "keeps nothing" in str(error) else str(error))
"#;

#[test]
fn without_a_folder_or_the_permission_there_are_no_files() {
    assert_eq!(said(&[("none", NONE)], 0, 0.5)[0], "nothing");
    let source = plugin("weak", NONE).replace(", \"files\"", "");
    let ((), lines) = logged(|| Bench::new(&[("weak", &source)]).run(0.5));
    let told = |l: &String| l.contains("PermissionError") && l.contains("'files'");
    assert!(lines.iter().any(told), "{lines:#?}");
}

const GAME: &str = r#"
@mod.timer(0.2, repeat=False)
def later():
    note(str(mod.read_game_file("mapcycle.txt")))
    note(str(mod.list_game_files("maps")) + str(mod.list_game_files("none")))
    note(f"{mod.game_file_info('maps/de_own.nav')[0]} {mod.game_file_info('maps/a.nav')}")
    note(mod.hash("abc", "md5") + " " + str(mod.hash_game_file("mapcycle.txt", "crc32")))
    for path in ("server.cfg", "../own.txt"):
        try:
            mod.read_game_file(path)
        except ValueError:
            note("refused")
"#;

/// A folder of the game, which the plugins on `host` may read.
fn game(name: &str, host: &mut cs_mod_host::ServerModHost) -> Folder {
    let dir = Folder::new(name);
    std::fs::create_dir_all(dir.0.join("cstrike/maps")).unwrap();
    for (file, text) in [
        ("cstrike/mapcycle.txt", "de_own"),
        ("cstrike/server.cfg", "rcon_password x"),
        ("cstrike/maps/de_own.nav", "nav"),
        ("own.txt", "own"),
    ] {
        std::fs::write(dir.0.join(file), text).unwrap();
    }
    host.set_game_dirs(vec![dir.0.join("cstrike"), dir.0.join("valve")]);
    dir
}

#[test]
fn a_plugin_reads_files_of_the_game_when_it_may() {
    let source = plugin("game", GAME);
    let allowed = source.replace("\"files\"", "\"game_files\"");
    for (source, expected) in [
        (
            allowed,
            "de_own ['de_own.nav']None 3 None 900150983cd24fb0d6963f7d28e17f72 69e42455 refused refused",
        ),
        (source, ""),
    ] {
        let mut host = host_with(&[("game", &source)]);
        let _dir = game("game", &mut host);
        let (said, lines) = logged(|| {
            let mut b = Bench::with_host(host);
            b.run(0.5);
            b.stored("game", "said").unwrap_or_default()
        });
        assert_eq!(said.trim(), expected, "{lines:#?}");
        let refused = lines.iter().any(|l| l.contains("'game_files'"));
        assert_eq!(refused, expected.is_empty(), "{lines:#?}");
    }
}

#[test]
fn the_same_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let dir = Folder::new(id);
        let needs =
            r#""timers", "storage", "messages", "raw_messages", "entities", "files", "game_files""#;
        let mut host = host_with_wasm(id, needs, wasm);
        host.set_files_dir(&dir.0);
        let _game = game(&format!("game-{id}"), &mut host);
        let mut b = Bench::with_host(host);
        b.run(1.0);
        let done = b.stored(id, "files").unwrap_or_default();
        let expected = "false 10003 true 10004 logs/ day.txt true true refused de_own de_own.nav 3 true \
                        900150983cd24fb0d6963f7d28e17f72 69e42455 352441c2";
        assert_eq!(done.trim(), expected, "{id}");
        let bytes = b.stored(id, "bytes").unwrap_or_default();
        assert_eq!(bytes.trim(), "true true nav", "{id}");
        // A letter of two bytes lies where a piece ends.
        let text = std::fs::read_to_string(dir.0.join(id).join("old.txt")).unwrap();
        assert_eq!(text, format!("x{}ß!", "ö".repeat(5000)), "{id}");
    }
}

const MUCH: &str = r#"
@mod.timer(0.4, repeat=False)
def read():
    for _ in range(400):
        mod.read_file("large.txt")
    note("read")

@mod.timer(0.6, repeat=False)
def hashes():
    for _ in range(400):
        mod.hash_file("large.txt", "crc32")
    note("hashed")

@mod.timer(0.8, repeat=False)
def names():
    for _ in range(9):
        mod.read_file("small.txt")
        mod.list_files()
    note("a little")
"#;

#[test]
fn work_with_files_costs_what_it_is() {
    let dir = Folder::new("much");
    std::fs::create_dir_all(dir.0.join("much")).unwrap();
    std::fs::write(dir.0.join("much/large.txt"), "x".repeat(4_000_000)).unwrap();
    std::fs::write(dir.0.join("much/small.txt"), "x").unwrap();
    let source = plugin("much", MUCH);
    let mut host = host_with(&[("much", &source)]);
    host.set_files_dir(&dir.0);
    let (said, lines) = logged(|| {
        let mut b = Bench::with_host(host);
        b.run(1.0);
        b.stored("much", "said").unwrap_or_default()
    });
    assert_eq!(said.trim(), "a little", "{lines:#?}");
    assert!(lines.iter().any(|l| l.contains("fuel")), "{lines:#?}");
}

/// A plugin in C++ reads a folder in pages. The folder is paid for once.
#[test]
fn the_pages_of_a_folder_cost_only_their_own_names() {
    let source = plugin("game", GAME).replace("\"files\"", "\"game_files\"");
    let mut host = host_with(&[("game", &source)]);
    let dir = game("pages", &mut host);
    for i in 0..1000 {
        std::fs::write(dir.0.join(format!("cstrike/maps/map_{i:04}.nav")), "").unwrap();
    }
    let mut b = Bench::with_host(host);
    b.run(0.5);
    let (mut names, mut fuel) = (Vec::new(), Vec::new());
    loop {
        let args = [
            "maps".into(),
            LiveValue::Int(names.len() as i64),
            LiveValue::Int(4000),
        ];
        let (page, cost) = b.server.outside_frame(|game, eng| {
            game.call_for(eng, "game", Vec::new(), "game_file_list", &args)
        });
        let Ok(LiveValue::List(page)) = page else {
            panic!("{page:?}");
        };
        if page.is_empty() {
            break;
        }
        // What comes into the folder meanwhile moves nothing.
        std::fs::write(dir.0.join("cstrike/maps/a.nav"), "").unwrap();
        names.extend(page);
        fuel.push(cost.fuel());
    }
    assert_eq!(names.len(), 1001);
    assert!(fuel.len() > 4 && fuel[0] > 8000, "{fuel:?}");
    assert!(fuel[1..].iter().all(|cost| *cost < 500), "{fuel:?}");
}

const LOOKS: &str = r#"
@mod.timer(0.2, repeat=False)
def later():
    for path in PATHS:
        try:
            note("ok" if mod.read_game_binary(path) == [] else path)
        except ValueError:
            note("no")
    note(str(mod.list_game_files("sound")) + str(mod.list_game_files("maps")))
"#;

/// Names of maps, models and sounds say nothing about passwords; names of texts do, and so does
/// what is in them.
#[test]
fn a_file_with_passwords_is_private_whatever_its_name_is() {
    let open = [
        "maps/de_vault.bsp",
        "maps/server.nav",
        "models/vault_door.mdl",
        "sound/admin/pass.wav",
        "sprites/bank.spr",
        "maps/cs_bansko.txt",
    ];
    let closed = [
        ("old_server.txt", ""),
        ("servercfg.txt", ""),
        ("logs2/a.txt", ""),
        ("notes.txt", "hostname x\n rcon_password \"y\""),
        (
            "maps/notes.txt",
            "\"Ann\" \"her word\" \"abcdefghijklmnopqrstu\" \"a\"",
        ),
    ];
    let names: Vec<&str> = open
        .into_iter()
        .chain(closed.map(|(path, _)| path))
        .collect();
    let source = plugin("looks", &format!("PATHS = {names:?}\n{LOOKS}"));
    let source = source.replace("\"files\"", "\"game_files\"");
    let mut host = host_with(&[("looks", &source)]);
    let dir = game("private", &mut host);
    for (path, text) in open.map(|path| (path, "")).into_iter().chain(closed) {
        let at = dir.0.join("cstrike").join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    let mut b = Bench::with_host(host);
    b.run(0.5);
    let said = b.stored("looks", "said").unwrap_or_default();
    let lists =
        "['admin/']['cs_bansko.txt', 'de_own.nav', 'de_vault.bsp', 'notes.txt', 'server.nav']";
    assert_eq!(
        said.trim(),
        format!("{}{}{lists}", "ok ".repeat(6), "no ".repeat(5))
    );
}
