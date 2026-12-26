//! A small run on the generated test map: it needs no game files.

use cs_arena::options::settings;
use cs_arena::report::{map_table, verdict};
use cs_arena::{MapReport, Options, run_on};
use cs_assets::demo_pack::{DEMO_MAP_NAME, build_instant_demo_pack};

fn small() -> Options {
    Options {
        maps: vec![DEMO_MAP_NAME.to_string()],
        rounds: 4,
        half: 2,
        players: 3,
        // Nobody can hide for long.
        set: settings("mp_roundtime=1,mp_freezetime=1").unwrap(),
        jobs: 2,
        ..Options::default()
    }
}

fn play(o: &Options) -> Vec<MapReport> {
    run_on(&build_instant_demo_pack().to_vfs(), o, |_| {}).expect("the options are fine")
}

fn text(maps: &[MapReport]) -> String {
    let tables: String = maps.iter().map(|m| map_table(m, 5)).collect();
    tables + &verdict(maps)
}

#[test]
fn a_match_is_played_counted_and_the_same_again() {
    let o = small();
    let maps = play(&o);
    let map = &maps[0];
    assert!(map.errors.is_empty(), "{:?}", map.errors);
    assert_eq!(map.halves.len(), 2);
    assert!(map.halves[0].a_is_t && !map.halves[1].a_is_t);
    for h in &map.halves {
        assert_eq!(h.rounds.len(), 2);
        let decided = h.rounds.iter().filter(|r| r.winner.is_some()).count() as u32;
        assert_eq!(h.side(0).rounds_won() + h.side(1).rounds_won(), decided);
        // Every kill is somebody's death.
        for (team, other) in [(0, 1), (1, 0)] {
            assert!(h.teams[team].kills + h.teams[other].accidents <= h.teams[other].deaths);
        }
        for t in &h.teams {
            assert_eq!(t.by.iter().sum::<u32>(), t.rounds_won(), "{h:?}");
        }
        assert!(h.teams.iter().all(|t| t.alive_secs > 5.0), "{h:?}");
    }
    let shots: u32 = map.halves.iter().map(|h| h.teams[0].shots).sum();
    let kills: u32 = (map.halves.iter())
        .flat_map(|h| h.teams)
        .map(|t| t.kills)
        .sum();
    assert!(shots > 0 && kills > 0, "{}", text(&maps));

    // The same seed gives the same game, whatever the number of jobs; another seed another one.
    let again = play(&Options {
        jobs: 1,
        ..o.clone()
    });
    assert_eq!(text(&maps), text(&again));
    let other = play(&Options { seed: 2, ..o });
    assert_ne!(text(&maps), text(&other));
}

#[test]
fn a_map_that_is_not_there_is_an_error_of_the_map() {
    let maps = play(&Options {
        maps: vec!["de_nowhere".to_string()],
        ..small()
    });
    assert_eq!(maps[0].errors.len(), 1, "{:?}", maps[0].errors);
    assert!(maps[0].errors[0].contains("cannot read the map"));
}

#[test]
fn a_setting_that_does_not_exist_plays_nothing() {
    let vfs = build_instant_demo_pack().to_vfs();
    let o = Options {
        b: settings("bot_wings=1").unwrap(),
        ..small()
    };
    let e = run_on(&vfs, &o, |_| panic!("played")).unwrap_err();
    assert!(e.contains("bot_wings"), "{e}");
}
