//! The settings for each kind of map (`sv_map_kind_cfg`): the files of `configs/maps` beside the
//! program, and the same files inside it for a game that has no such folder, as in the browser.

const FOLDER: &str = "configs/maps/";

macro_rules! files {
    ($($kind:literal)*) => {
        &[$(($kind, include_str!(concat!("../../../configs/maps/", $kind, ".cfg")))),*]
    };
}

const FILES: &[(&str, &str)] = files![
    "35hp" "aim" "awp" "ba" "bhop" "bkz" "deathrun" "dr" "fy" "he" "hns" "jail" "jb" "ka" "kz" "surf" "ze" "zm"
];

/// A file that the game folder does not have; nothing for a path outside `configs/maps`.
pub(crate) fn read(path: &str) -> Option<Vec<u8>> {
    let kind = path.strip_prefix(FOLDER)?.strip_suffix(".cfg")?;
    if kind.is_empty() || !kind.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    std::fs::read(path).ok().or_else(|| {
        let (_, text) = FILES.iter().find(|(name, _)| *name == kind)?;
        Some(text.as_bytes().to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_of_the_folder_is_in_the_program_and_nothing_else_is_read() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../configs/maps");
        let mut on_disk: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .filter_map(|f| f.unwrap().file_name().into_string().ok())
            .filter_map(|name| Some(name.strip_suffix(".cfg")?.to_string()))
            .collect();
        on_disk.sort();
        let inside: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
        assert_eq!(on_disk, inside);
        for path in [
            "configs/maps/../admins.cfg",
            "configs/maps/kz",
            "configs/admins.toml",
            "configs/maps/.cfg",
            "maps/kz.cfg",
        ] {
            assert!(read(path).is_none(), "{path}");
        }
    }

    /// A misspelled setting would do nothing and nobody would see it.
    #[test]
    fn every_line_sets_a_cvar_that_exists_or_runs_another_of_the_files() {
        let cvars = cs_cvar::CVarRegistry::new_with_defaults();
        for (kind, text) in FILES {
            let lines = cs_engine::cfgexec::split_cfg_commands(text);
            assert!(!lines.is_empty(), "{kind}");
            for line in lines {
                let (name, value) = line.split_once(' ').expect(&line);
                if name == "exec" {
                    assert!(read(value).is_some(), "{kind}: {line}");
                } else {
                    assert!(cvars.get(name).is_some(), "{kind}: {line}");
                    assert!(value.parse::<f32>().is_ok(), "{kind}: {line}");
                }
            }
        }
    }
}
