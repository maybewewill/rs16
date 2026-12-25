//! What a plugin stores is there after the server was started again.

use std::path::PathBuf;

use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cs16-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const COUNTER: &str = r#"
from cs16 import mod

@mod.info(id="counter", version="1.0.0", permissions=["storage"])
def _meta():
    pass

def on_init():
    mod.storage.set("starts", str(int(mod.storage.get("starts", "0")) + 1))
"#;

fn started(dir: &Folder) -> ServerModHost {
    let mut host = ServerModHost::with_data_dir(&dir.0);
    attach_python_runtime(&mut host);
    host.load_python_source("counter", "counter.py", COUNTER, None)
        .expect("loads");
    host
}

#[test]
fn storage_vaults_and_leaderboards_outlive_the_server() {
    let dir = Folder::new("all");
    let host = started(&dir);
    {
        let services = host.services();
        let mut svc = services.lock();
        let vault = svc.nvault.open("bank");
        assert!(svc.nvault.pset(vault, "STEAM_0:1:2", "1600"));
        svc.leaderboards
            .upsert("kills", "STEAM_0:1:2", 31.0, "{\"name\":\"A\"}");
    }
    drop(host);

    let host = started(&dir);
    {
        let services = host.services();
        let mut svc = services.lock();
        let vault = svc.nvault.open("bank");
        assert_eq!(svc.nvault.get(vault, "STEAM_0:1:2"), Some("1600"));
        let (entry, rank) = svc.leaderboards.rank("kills", "STEAM_0:1:2").expect("kept");
        assert_eq!((entry.score, rank), (31.0, 1));
    }
    drop(host);

    let text = std::fs::read_to_string(dir.0.join("plugin-counter.json")).expect("a file");
    assert!(text.contains("\"starts\": \"2\""), "{text}");
}

/// A server on a folder it cannot use runs all the same.
#[test]
fn a_folder_that_cannot_be_made_does_not_stop_the_server() {
    let dir = Folder::new("blocked");
    std::fs::write(&dir.0, "a file where the folder should be").unwrap();
    drop(started(&dir));
    let _ = std::fs::remove_file(&dir.0);
}
