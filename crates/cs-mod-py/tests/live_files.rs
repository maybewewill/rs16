//! The folder of files that a plugin has for itself.

mod bench;

use std::path::PathBuf;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, plugin, said};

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
    let expected = "None [] one+zwei 9 ['logs/']['day.txt']None True True False None refused 5000";
    assert_eq!(said.trim(), expected);
    let old = std::fs::read_to_string(dir.0.join("notes/old.txt")).unwrap();
    assert_eq!(old, "one\nzwei\n");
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

#[test]
fn the_same_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let dir = Folder::new(id);
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities", "files""#;
        let mut host = host_with_wasm(id, needs, wasm);
        host.set_files_dir(&dir.0);
        let mut b = Bench::with_host(host);
        b.run(1.0);
        let done = b.stored(id, "files").unwrap_or_default();
        let expected = "false 10003 true 10004 logs/ day.txt true true refused";
        assert_eq!(done.trim(), expected, "{id}");
        // A letter of two bytes lies where a piece ends.
        let text = std::fs::read_to_string(dir.0.join(id).join("old.txt")).unwrap();
        assert_eq!(text, format!("x{}ß!", "ö".repeat(5000)), "{id}");
    }
}
