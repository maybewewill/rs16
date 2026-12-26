//! Hostages are brought home when nobody is in the way: the CTs find them, talk to them, wait for
//! them and know where home is.

use cs_engine::consts::{FL_FROZEN, FL_NOTARGET};
use glam::Vec3;

use super::fair::{Nav, server_of};

/// What the CTs did, in seconds since the start of the round.
#[derive(Debug, Default)]
struct Rescue {
    near: Option<f32>,
    follows: Option<f32>,
    first_home: Option<f32>,
    home: i32,
    all: usize,
    won: Option<f32>,
}

/// A round in which nobody stops `cts` CTs, for at most `secs`; each `luck` is another one.
fn rescue(map: &str, cts: usize, secs: usize, luck: usize) -> Option<Rescue> {
    // With BOT_FOES so many terrorists who play as well.
    let foes: Option<usize> = std::env::var("BOT_FOES").ok().and_then(|s| s.parse().ok());
    let mut p = server_of(map, &Nav::default(), [cts, foes.unwrap_or(1)])?;
    let enemy = p.ts[0];
    p.bench.step(luck * 7);
    p.bench.run(|g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
    });
    let mut r = Rescue::default();
    let places = |eng: &cs_engine::EngineApi<'_>| -> Vec<Vec3> {
        let all = eng.entity_ids().into_iter().filter_map(|id| eng.ent(id));
        let all = all.filter(|v| v.classname == "hostage_entity" && v.effects & 128 == 0);
        all.map(|v| v.origin).collect()
    };
    let start = p.bench.run(move |_, eng| places(eng));
    let first = p.cts[0];
    let home_of_cts = p
        .bench
        .run(move |_, eng| eng.ent(eng.client_edict(first)).map(|v| v.origin));
    let home_of_cts = home_of_cts.unwrap_or_default();
    r.all = start.len();
    for n in 0..secs * 4 {
        p.bench.step(24);
        let old = start.clone();
        let cts = p.cts.clone();
        let (near, moved, home, over) = p.bench.run(move |g, eng| {
            // The only enemy stands still and is seen by nobody, far from the hostages.
            let id = eng.client_edict(enemy);
            if n == 100 && foes.is_none() {
                g.place_player(eng, enemy, home_of_cts);
            }
            if let Some(v) = eng.ent_mut(id).filter(|_| foes.is_none()) {
                v.flags |= FL_FROZEN | FL_NOTARGET;
            }
            let at = |s: &u8| eng.ent(eng.client_edict(*s)).map(|v| v.origin);
            let near = cts
                .iter()
                .filter_map(at)
                .any(|c| old.iter().any(|h| h.distance(c) < 90.0));
            let now = places(eng);
            let moved = now
                .iter()
                .any(|h| old.iter().all(|o| o.distance(*h) > 60.0));
            let rules = &g.state().rules;
            let over = rules.round_remaining(eng.time()) <= 0.0;
            (near, moved, rules.hostages_rescued, over)
        });
        let t = Some(n as f32 * 0.25);
        let every = std::env::var("BOT_TRACE")
            .ok()
            .and_then(|s| s.parse::<f32>().ok());
        if every.is_some_and(|s| n % ((s * 4.0) as usize).max(1) == 0) {
            let all = p.cts.iter().chain(&p.ts);
            for slot in all.copied().collect::<Vec<u8>>() {
                let what = p.bench.run(move |g, eng| {
                    let at = eng
                        .ent(eng.client_edict(slot))
                        .map(|v| (v.origin, v.health, v.velocity, v.v_angle, v.movetype, v.flags));
                    let at = at.map_or(String::new(), |(at, health, vel, view, kind, flags)| {
                        let ducks = flags & cs_engine::consts::FL_DUCKING != 0;
                        format!("{at:.0} health {health} speed {vel:.0} view {view:.0} {kind:?} ducks {ducks}")
                    });
                    format!(
                        "{at} {}",
                        cs_game::bots::smart_why(g.state(), slot).unwrap_or_default()
                    )
                });
                eprintln!("  {:5.1} s bot {slot} {}", n as f32 * 0.25, what);
            }
            let left = p.bench.run(move |_, eng| places(eng));
            let left: Vec<String> = left.iter().map(|h| format!("{h:.0}")).collect();
            eprintln!("  {:5.1} s hostages {}", n as f32 * 0.25, left.join(" "));
        }
        r.near = r.near.or(t.filter(|_| near));
        r.follows = r.follows.or(t.filter(|_| moved));
        r.first_home = r.first_home.or(t.filter(|_| home > 0));
        if home < r.home || over {
            break;
        }
        r.home = home;
        if home as usize * 2 >= r.all && r.won.is_none() {
            r.won = t;
        }
    }
    Some(r)
}

/// How many rounds of each map.
fn luck() -> usize {
    let all = std::env::var("BOT_LUCK").ok().and_then(|s| s.parse().ok());
    all.unwrap_or(1)
}

/// All maps with hostages, for somebody who looks for a mistake.
#[test]
#[ignore = "takes minutes"]
fn hostages_get_home_everywhere() {
    let maps = std::env::var("BOT_MAPS").unwrap_or(
        "cs_747 cs_assault cs_backalley cs_estate cs_havana cs_italy cs_militia cs_office cs_siege"
            .into(),
    );
    for map in maps.split_whitespace() {
        for luck in 0..luck() {
            eprintln!("{map}: {:?}", rescue(map, 4, 280, luck));
        }
    }
}
