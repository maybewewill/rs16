//! `maps = ["kz"]` in `configs/plugins.toml`: a plugin runs on some kinds of maps only.

mod bench;

use std::path::PathBuf;

use bench::{Bench, plugin};
use cs_engine::ServerMap;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Counts its loads and the maps that it saw begin.
const COUNTS: &str = r#"
def on_init():
    note("load")

@mod.hook("server_activate", phase="post")
def begin(ev):
    note(mod.map_name)
"#;

fn started(name: &str, list: &str, map: &str) -> (Bench, Folder) {
    let dir = std::env::temp_dir().join(format!("map-plugins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let folder = Folder(dir);
    for id in ["always", "climb"] {
        std::fs::write(folder.0.join(format!("{id}.py")), plugin(id, COUNTS)).unwrap();
    }
    std::fs::write(folder.0.join("broken.py"), "def (").unwrap();
    let toml = folder.0.join("plugins.toml");
    std::fs::write(&toml, list).unwrap();
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_plugins_toml(&toml).unwrap();
    let mut b = Bench::on_map(host, ServerMap::stub(map));
    b.run(0.1);
    (b, folder)
}

const LIST: &str = r#"
[[plugins]]
path = "climb.py"
maps = ["kz", "BHOP"]   # two kinds

[[plugins]]
path = "always.py"
"#;

#[test]
fn a_plugin_is_there_on_its_kinds_of_maps_only() {
    let (mut b, _folder) = started("kinds", LIST, "de_tower");
    assert_eq!(b.status("climb"), None);
    assert!(b.active("always"));

    let go = |b: &mut Bench, map: &str| {
        b.server.change_map(ServerMap::stub(map));
        b.run(0.1);
        assert!(b.active("always"), "{map}");
        b.active("climb")
    };
    assert!(go(&mut b, "kz_tower"));
    assert!(go(&mut b, "bhop_tower"));
    // It heard the start of both maps and was loaded once.
    assert_eq!(
        b.stored("climb", "said").as_deref(),
        Some("load kz_tower bhop_tower ")
    );
    assert!(!go(&mut b, "kzz_tower"));
    assert!(!go(&mut b, "de_kz_tower"));
    assert!(go(&mut b, "KZ_other"));
    assert_eq!(
        b.stored("always", "said").as_deref(),
        Some("load de_tower kz_tower bhop_tower kzz_tower de_kz_tower KZ_other ")
    );
}

#[test]
fn a_broken_one_does_not_hold_up_the_map() {
    let list = "[[plugins]]\npath = \"broken.py\"\nmaps = [\"kz\"]\n\n[[plugins]]\npath = \"nothing.py\"\nmaps = [\"kz\"]\n";
    let (b, _folder) = started("broken", &format!("{list}{LIST}"), "kz_tower");
    assert!(b.active("climb"));
    assert_eq!(b.status("broken"), None);
}
