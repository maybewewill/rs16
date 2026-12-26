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
        set: vec![("bot_brain".to_string(), "0".to_string())],
        ..Options::default()
    }
}

fn look(o: &Options) -> Honest {
    let vfs = build_instant_demo_pack().to_vfs();
    let mut maps = run_on(&vfs, o, |_| {}).expect("the options are fine");
    maps.remove(0)
}

/// Everything hidden that there is. The map is one open house: what lies on its floor soon comes
/// into sight, and then the comparison ends. So these games are short, and there are more of them.
fn look_at_all(brain: &str) -> Honest {
    let on_floor = |(vary, _): &(Vary, &str)| matches!(vary, Vary::Loot | Vary::Bomb);
    let kinds = |floor: bool| -> Vec<Vary> {
        let all = Vary::ALL.iter().filter(|v| on_floor(v) == floor);
        all.map(|(vary, _)| *vary).collect()
    };
    let set = vec![("bot_brain".to_string(), brain.to_string())];
    let mut seen = look(&Options {
        set: set.clone(),
        kinds: kinds(false),
        ..small()
    });
    let floor = look(&Options {
        set,
        kinds: kinds(true),
        games: 10,
        secs: 12,
        ..small()
    });
    seen.pairs.extend(floor.pairs);
    seen.errors.extend(floor.errors);
    println!("{}", seen.text());
    seen
}

#[test]
fn the_smart_brain_does_not_react_to_what_is_hidden() {
    let seen = look_at_all("1");
    assert!(seen.passed(), "{}", seen.text());
}

/// What the classic brain knows and a player would not, because the original does it as well: whoever
/// changes it takes it off this list, and the test asks for that.
const CLASSIC_KNOWS: [(Vary, &str); 1] = [(
    Vary::Gone,
    "it aims at the real place of an enemy until its next look, up to a tenth of a second after \
     the enemy went behind a wall, as the bots of the original do",
)];

#[test]
fn the_classic_brain_knows_one_hidden_thing_and_no_more() {
    let mut seen = look_at_all("0");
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
