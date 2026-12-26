//! Two files with one plugin id: the second is refused, not put in the place of the first.

mod bench;

use std::path::PathBuf;

use bench::logged;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_second_file_with_the_id_of_a_plugin_is_refused() {
    let name = format!("cs16-same-id-{}", std::process::id());
    let dir = Folder(std::env::temp_dir().join(name));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    // Both become `twin_a`.
    std::fs::write(dir.0.join("Twin A.py"), "x = 1\n").unwrap();
    std::fs::write(dir.0.join("twin.a.py"), "x = 2\n").unwrap();

    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    let (loaded, lines) = logged(|| host.load_dir(&dir.0).unwrap());
    assert_eq!(loaded, 1);
    assert_eq!(host.list_mods().len(), 1);
    let refused = |l: &String| l.contains("Twin A.py") && l.contains("twin.a.py");
    assert!(lines.iter().any(refused), "{lines:?}");

    // The file that has the id is still loaded again when it changes.
    let first = dir.0.join("Twin A.py");
    std::fs::write(&first, "x = 3\n").unwrap();
    assert_eq!(host.load_python_file(&first), Ok("twin_a".to_string()));
    assert!(host.load_python_file(&dir.0.join("twin.a.py")).is_err());

    // Once it is gone, another file may have the id.
    std::fs::remove_file(&first).unwrap();
    let other = dir.0.join("twin.a.py");
    assert_eq!(host.load_python_file(&other), Ok("twin_a".to_string()));
}
