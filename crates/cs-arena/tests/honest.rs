//! Bots must not react to what they can neither see nor hear. On the generated test map, so it
//! needs no game files; `cargo xtask bots arena --honest` does the same on the real maps.

use cs_arena::Options;
use cs_arena::honest::{Honest, Pair, Vary, run_on};
use cs_assets::demo_pack::{DEMO_MAP_NAME, build_instant_demo_pack};

fn small() -> Options {
    Options {
        maps: vec![DEMO_MAP_NAME.to_string()],
        players: 3,
        games: 2,
        secs: 20,
        jobs: 2,
        ..Options::default()
    }
}

fn look(o: &Options) -> Honest {
    let vfs = build_instant_demo_pack().to_vfs();
    let mut maps = run_on(&vfs, o, |_| {}).expect("the options are fine");
    maps.remove(0)
}

#[test]
fn the_smart_brain_does_not_react_to_what_is_hidden() {
    let seen = look(&Options {
        set: vec![("bot_brain".to_string(), "1".to_string())],
        ..small()
    });
    assert!(seen.passed(), "{}", seen.text());
}

/// What the classic brain knows and should not. These are faults, no passes: whoever repairs one
/// takes it off this list, and the test asks for that.
const CLASSIC_KNOWS: [(Vary, &str); 2] = [
    (
        Vary::Gone,
        "it aims at the real place of an enemy until its next look, up to a tenth of a second \
         after the enemy went behind a wall",
    ),
    (
        Vary::Loot,
        "it chooses from all weapons on the floor of the map, seen or not \
         (`collect_ground_pickups`)",
    ),
];

#[test]
fn the_classic_brain_knows_two_hidden_things_and_no_more() {
    let mut seen = look(&small());
    for (vary, why) in CLASSIC_KNOWS {
        let of = |p: &&Pair| p.vary == vary;
        let knew = seen.pairs.iter().filter(of).any(|p| p.apart.is_some());
        assert!(
            knew,
            "repaired? Then take it off the list: {vary:?}, {why}\n{}",
            seen.text()
        );
    }
    let text = seen.text();
    seen.pairs
        .retain(|p| CLASSIC_KNOWS.iter().all(|(vary, _)| *vary != p.vary));
    assert!(seen.passed(), "{text}");
}

#[test]
fn a_bot_that_drifts_towards_hidden_enemies_is_found_out() {
    let seen = look(&Options {
        kinds: vec![Vary::Place],
        secs: 10,
        cheat: true,
        ..small()
    });
    assert_eq!(seen.cheats(), 2, "{}", seen.text());
}
