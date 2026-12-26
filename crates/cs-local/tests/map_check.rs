//! The check of maps finds what is wrong with a map, and nothing where nothing is.

use std::path::{Path, PathBuf};

use cs_assets::test_maps::{self, Block, MapSource, TestMap, Thing};
use cs_local::map_check::{CheckOptions, LogLines, Report, Severity, check};
use cs_vfs::{Vfs, VfsConfig};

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
    run_in(&test_maps::game_with([]), file, seconds)
}

fn run_in(game: &Vfs, file: &Path, seconds: f64) -> Report {
    let options = CheckOptions {
        seconds,
        bots: 4,
        ..CheckOptions::default()
    };
    let log = LogLines::default();
    let _guard = tracing::subscriber::set_default(log.clone());
    check(game, file, &options, &log, &mut |_| {})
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

/// `maps/<map>.res`: what it names and the server has not got is said once, by the name of the list.
#[test]
fn files_of_the_list_that_are_not_here_are_told() {
    let folder = Folder::new("listed");
    let file = folder.file("listed.bsp", &test_maps::aim_crates().compile());
    let told = |list: &str| {
        let mut files = cs_assets::demo_pack::build_instant_demo_pack().layered_entries();
        files.push(("cstrike/maps/listed.res".into(), list.into()));
        files.push(("cstrike/sound/here.wav".into(), b"RIFF".to_vec()));
        let report = run_in(
            &Vfs::from_layered_memory(files, VfsConfig::default()),
            &file,
            1.0,
        );
        assert_eq!(report.numbers["client_errors"], 0);
        let of_the_list = report.problems.iter();
        let of_the_list = of_the_list.filter(|p| p.text.contains("maps/listed.res names"));
        let details: Vec<_> = of_the_list.map(|p| p.details.clone()).collect();
        (details, report.numbers["files"].as_u64().unwrap())
    };
    let (none, before) = told("// nothing\n");
    assert!(none.is_empty());
    let (missing, now) = told("sound/here.wav\nsound\\Gone.wav\nserver.cfg\n");
    assert_eq!(missing, [["sound/Gone.wav"]]);
    assert_eq!(now, before + 2);
}

#[test]
fn files_too_large_for_a_player_to_fetch_are_told() {
    let folder = Folder::new("large");
    let mut map = test_maps::aim_crates().compile();
    let told = |map: &[u8], sound: usize| {
        let mut files = cs_assets::demo_pack::build_instant_demo_pack().layered_entries();
        files.push((
            "cstrike/maps/large.res".into(),
            b"sound/long.wav\n".to_vec(),
        ));
        files.push(("cstrike/sound/long.wav".into(), vec![0; sound]));
        let game = Vfs::from_layered_memory(files, VfsConfig::default());
        let report = run_in(&game, &folder.file("large.bsp", map), 1.0);
        let large = report.problems.iter();
        let large = large.filter(|p| p.text.contains("sv_filetransfermaxsize"));
        large.flat_map(|p| p.details.clone()).collect::<Vec<_>>()
    };
    assert!(told(&map, 10_485_760).is_empty());
    map.resize(10_485_761, 0);
    assert_eq!(told(&map, 10_485_761), ["maps/large.bsp", "sound/long.wav"]);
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
