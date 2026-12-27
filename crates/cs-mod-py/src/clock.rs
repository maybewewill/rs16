//! The clock. In a browser that of the standard library panics, so nothing else in this crate asks
//! it: see the test below.

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use std::time::{Instant, SystemTime, UNIX_EPOCH};
#[cfg(target_arch = "wasm32")]
pub(crate) use web_time::{Instant, SystemTime, UNIX_EPOCH};

/// Seconds since 1970.
pub(crate) fn unix_seconds() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0.0, |t| t.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The parts of the standard library that a browser does not have, outside of tests and of
    /// what is built for servers only.
    #[test]
    fn nothing_here_asks_for_what_a_browser_does_not_have() {
        const NOT_THERE: [&str; 8] = [
            "Instant::now",
            "SystemTime::now",
            "UNIX_EPOCH",
            "std::time::Instant",
            "std::fs",
            "std::thread",
            "std::env",
            "unix_now",
        ];
        let mut looked_at = 0;
        let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let name = path.file_name().unwrap().to_str().unwrap();
                // `reload` finds plugins in a folder; a page has none and does not call it.
                let known = ["clock.rs", "reload.rs", "tests.rs"].contains(&name);
                if known || !name.ends_with(".rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap();
                let ours = code.contains("use crate::clock::");
                for (at, line) in code.lines().enumerate() {
                    let found = NOT_THERE.iter().find(|call| line.contains(**call));
                    let clock = |call: &&str| ours && call.starts_with("Instant");
                    assert!(found.is_none_or(clock), "{name}, line {}: {line}", at + 1);
                }
                looked_at += 1;
            }
        }
        assert!(looked_at > 30, "{looked_at} files");
    }
}
