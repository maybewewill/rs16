//! The check of maps finds what is wrong with a map, and nothing where nothing is.

use std::path::{Path, PathBuf};

use cs_assets::test_maps::{self, Block, MapSource, TestMap, Thing};
use cs_local::map_check::{CheckOptions, LogLines, Report, Severity, check};

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("map_check_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a folder for the test");
        Self(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("a file for the test");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(file: &Path, seconds: f64) -> Report {
    let options = CheckOptions {
        seconds,
        bots: 4,
        ..CheckOptions::default()
    };
    let log = LogLines::default();
    let _guard = tracing::subscriber::set_default(log.clone());
    let game = test_maps::game_with([]);
    check(&game, file, &options, &log, &mut |_| {})
}

fn check_source(folder: &Folder, name: &str, source: &MapSource) -> Report {
    run(&folder.file(&format!("{name}.bsp"), &source.compile()), 1.0)
}

fn errors(report: &Report) -> Vec<&str> {
    let bad = report.problems.iter();
    bad.filter(|p| p.severity == Severity::Error)
        .map(|p| p.text.as_str())
        .collect()
}

#[test]
fn every_kind_of_map_can_be_played() {
    let folder = Folder::new("kinds");
    for TestMap { name, source } in test_maps::all() {
        let report = check_source(&folder, name, &source);
        assert_eq!(errors(&report), Vec::<&str>::new(), "{name}");
        assert_eq!(report.numbers["client_errors"], 0, "{name}");
        let says = |topic| report.problems.iter().any(|p| p.topic == topic);
        assert_eq!(says("light"), name == "de_dark", "{name}: {report:?}");
        assert_eq!(says("textures"), name == "de_nowad", "{name}: {report:?}");
    }
}

#[test]
fn a_map_with_too_many_sounds_or_models_is_an_error() {
    let folder = Folder::new("many");
    let mut loud = test_maps::aim_crates();
    for n in 0..600 {
        loud.thing(
            Thing::at("ambient_generic", 0.0, 0.0, 100.0)
                .key("message", format!("ambience/of_the_map_{n}.wav"))
                .key("health", 10),
        );
    }
    let mut walls = test_maps::aim_crates();
    for n in 0..520 {
        let (x, y) = (
            (n % 32) as f32 * 24.0 - 384.0,
            (n / 32) as f32 * 24.0 - 200.0,
        );
        let block = Block::solid((x, y, 300.0), (x + 8.0, y + 8.0, 308.0));
        walls.thing(Thing::new("func_wall").block(block));
    }
    for (name, source, what) in [("loud", loud, "sounds"), ("walls", walls, "models")] {
        let report = check_source(&folder, name, &source);
        let errors = errors(&report);
        assert!(
            errors.len() == 1 && errors[0].contains(what) && errors[0].contains("512"),
            "{name}: {errors:?}"
        );
    }
}

#[test]
fn a_file_that_is_no_map_is_an_error_and_not_a_crash() {
    let folder = Folder::new("broken");
    let whole = test_maps::aim_crates().compile();
    for (name, bytes) in [
        ("empty", &[][..]),
        ("text", b"this is not a map".as_slice()),
        ("head", &whole[..124]),
    ] {
        let report = run(&folder.file(&format!("{name}.bsp"), bytes), 1.0);
        assert_eq!(errors(&report).len(), 1, "{name}: {report:?}");
    }
}
