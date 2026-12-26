//! Maps nobody made for this game: bots go where one can go, do not kill themselves again and
//! again, and cost the server no time where there is nothing to do.

use std::time::Instant;

use glam::Vec3;

use super::fair::{Nav, any_server};

/// Seconds a map is played.
const LONG: usize = 60;
/// Frames in a second of the test.
const RATE: usize = 100;

#[derive(Debug, Default)]
struct Visit {
    /// The brain has a picture of the map.
    knows: bool,
    /// Mean way of a living bot, units in a second.
    way: f32,
    /// How often a bot died by its own fault, for all bots together.
    faults: i32,
    /// Milliseconds: mean and worst frame.
    mean: f64,
    worst: f64,
}

/// Four bots against four on `map`; `None` without the files or without places to start.
fn visit(map: &str) -> Option<Visit> {
    let (mut p, knows) = any_server(map, &Nav::default(), [4, 4])?;
    let bots: Vec<u8> = p.cts.iter().chain(&p.ts).copied().collect();
    if bots.is_empty() {
        return None;
    }
    let mut r = Visit {
        knows,
        ..Default::default()
    };
    let mut last: Vec<Option<Vec3>> = vec![None; bots.len()];
    let (mut way, mut time) = (0.0, 0.0);
    for _ in 0..LONG * 4 {
        for _ in 0..RATE / 4 {
            let start = Instant::now();
            p.bench.step(1);
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            r.mean += ms / (LONG * RATE) as f64;
            r.worst = r.worst.max(ms);
        }
        let who = bots.clone();
        let now: Vec<Option<Vec3>> = p.bench.run(move |g, eng| {
            let at = |s: &u8| {
                let player = g.state().players[usize::from(*s)].as_ref()?;
                player.alive.then_some(())?;
                Some(eng.ent(eng.client_edict(*s))?.origin)
            };
            who.iter().map(at).collect()
        });
        for (a, b) in last.iter().zip(&now) {
            if let (Some(a), Some(b)) = (a, b) {
                // Farther is a teleport or a new round.
                way += Some(a.distance(*b)).filter(|d| *d < 300.0).unwrap_or(0.0);
                time += 0.25;
            }
        }
        last = now;
    }
    r.way = way / f32::max(time, 0.25);
    let who = bots.clone();
    // A death counts for both sides of a kill; one's own fault takes a point away.
    let (deaths, frags) = p.bench.run(move |g, _| {
        let all = who
            .iter()
            .filter_map(|s| g.state().players[usize::from(*s)].as_ref());
        all.fold((0, 0), |n, p| (n.0 + p.deaths, n.1 + p.frags))
    });
    r.faults = (deaths - frags).max(0) / 2;
    Some(r)
}

#[test]
#[ignore = "long: the maps in BOT_MAPS, also from other games"]
fn foreign_maps_are_played_with_sense() {
    let run = || {
        let mut bad = Vec::new();
        for map in super::ways::maps() {
            let Some(r) = visit(&map) else {
                println!("{map}: nobody can play here");
                continue;
            };
            println!("{map}: {r:?}");
            if r.faults > 6 || (r.knows && r.way < 15.0) {
                bad.push(map);
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    };
    let thread = std::thread::Builder::new().stack_size(16 << 20).spawn(run);
    if let Err(e) = thread.unwrap().join() {
        std::panic::resume_unwind(e);
    }
}
