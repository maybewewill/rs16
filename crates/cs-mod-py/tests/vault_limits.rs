//! One plugin cannot fill the vaults of all, and what was taken is there at the next start.

mod bench;

use std::path::PathBuf;

use bench::{Bench, plugin};
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;

/// A folder for the saves, gone at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cs16-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn host(dir: &Folder, plugins: &[(&str, &str)]) -> ServerModHost {
    let mut host = ServerModHost::with_data_dir(&dir.0);
    attach_python_runtime(&mut host);
    for (name, body) in plugins {
        let source = plugin(name, body);
        host.load_python_source(name, &format!("{name}.py"), &source, None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    host
}

const FILL: &str = r#"
from cs16 import Vault

count = 0

@mod.timer(0.05)
def fill():
    global count
    vaults = [Vault("one"), Vault("two"), Vault("three")]
    for i in range(100):
        if count < 0 or count >= 2000:
            return
        try:
            vaults[count % 3].set(f"k{count}", "\x01" * 4000)
        except ValueError as error:
            note("full", count, "bytes" in str(error))
            count = -1
            return
        count += 1
"#;

const OTHER: &str = r#"
from cs16 import Vault

@mod.timer(3.0, repeat=False)
def keep():
    Vault("bank").set("money", "1600")
    note(Vault("bank").get("money"))
    try:
        Vault("x" * 200).set("a", "b")
    except ValueError:
        note("long name")

written = 0

# A part at a time: all of them are more than one call has the fuel for.
@mod.timer(0.05)
def many():
    global written
    vault = Vault("many")
    for i in range(written, min(written + 500, 4097)):
        vault.set(str(i), "")
        written += 1

@mod.timer(3.5, repeat=False)
def list_them():
    try:
        note("short", len(Vault("many").keys()))
    except ValueError as error:
        note("4096" in str(error))
"#;

#[test]
fn a_full_plugin_leaves_room_for_the_others_and_loses_nothing() {
    let dir = Folder::new("vault-limits");
    let mut b = Bench::with_host(host(&dir, &[("filler", FILL), ("other", OTHER)]));
    b.run(4.0);
    let filled = b.stored("filler", "said").unwrap_or_default();
    assert!(filled.starts_with("full "), "{filled}");
    assert!(filled.ends_with("True "), "{filled}");
    let other = b.stored("other", "said").unwrap_or_default();
    assert_eq!(other, "1600 long name True ");
    let kept: usize = filled.split(' ').nth(1).unwrap().parse().unwrap();
    drop(b);

    let host = host(&dir, &[]);
    let services = host.services();
    let mut svc = services.lock();
    let there: usize = ["one", "two", "three"]
        .iter()
        .map(|name| {
            let handle = svc.nvault.open(name);
            svc.nvault.vault_entries(handle).map_or(0, |v| v.len())
        })
        .sum();
    assert!(kept > 100, "{filled}");
    assert_eq!(there, kept);
    let bank = svc.nvault.open("bank");
    assert_eq!(svc.nvault.get(bank, "money"), Some("1600"));
}
