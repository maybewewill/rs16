//! Whether bots get from every place of a map to the others: up and down each ladder, and between
//! places far from each other. Long, so only on demand:
//! `BOT_MAPS=de_dust2,cs_assault cargo test -p cs-game --test bot_brain ways -- --ignored --nocapture`

use cs_game::bot_orders::{self, BotOrder};
use cs_game::bots;
use glam::Vec3;

use super::fair::{Nav, Play, any_server, server_of};

/// One way to walk.
#[derive(Debug, Clone)]
struct Walk {
    from: Vec3,
    to: Vec3,
    what: String,
}

fn ladders(p: &mut Play) -> Vec<Walk> {
    p.bench.run(|g, _| {
        let mesh = g.bot_nav_mesh().unwrap();
        let mut walks = Vec::new();
        for i in 0.. {
            let Some(l) = mesh.ladder(i) else { break };
            let area = |id: Option<u32>| {
                let area = mesh.areas().iter().find(|a| Some(a.id) == id)?;
                Some(area.center())
            };
            let tops = [
                l.top_forward_area_id,
                l.top_left_area_id,
                l.top_right_area_id,
                l.top_behind_area_id,
            ];
            let what = format!("ladder {i} {:.0} to {:.0} {:?}", l.bottom, l.top, l.dir);
            let (Some(low), Some(high)) = (area(l.bottom_area_id), tops.into_iter().find_map(area))
            else {
                println!("  without both ends: {what}");
                continue;
            };
            walks.push(Walk {
                from: low,
                to: high,
                what: format!("{what} up"),
            });
            walks.push(Walk {
                from: high,
                to: low,
                what: format!("{what} down"),
            });
        }
        walks
    })
}

/// Pairs of areas all over the map.
fn far_ways(p: &mut Play, count: usize) -> Vec<Walk> {
    p.bench.run(move |g, _| {
        let areas = g.bot_nav_mesh().unwrap().areas();
        let n = areas.len();
        let big = |i: usize| areas[i % n].size_x() * areas[i % n].size_y() > 60.0 * 60.0;
        let pick = |mut i: usize| {
            while !big(i) {
                i += 1;
            }
            areas[i % n].center()
        };
        (0..count)
            .map(|k| Walk {
                from: pick(k * 7919 + 13),
                to: pick(k * 104_729 + 977),
                what: "far".to_string(),
            })
            .collect()
    })
}

/// Sends the bots over all `walks`, each bot over one at a time; gives those that failed.
fn send(p: &mut Play, walks: Vec<Walk>) -> Vec<(Walk, Vec3, String)> {
    let trace = std::env::var("BOT_TRACE").is_ok();
    let mut todo: std::collections::VecDeque<Walk> = walks.into();
    let mut busy: Vec<Option<(Walk, usize)>> = vec![None; p.cts.len()];
    let mut failed = Vec::new();
    while !todo.is_empty() || busy.iter().any(Option::is_some) {
        for (i, slot) in p.cts.clone().into_iter().enumerate() {
            if let Some((walk, frames)) = busy[i].clone() {
                let at = super::place(&mut p.bench, slot) - Vec3::Z * 36.0;
                if trace && frames % 50 == 0 {
                    let why = p.bench.run(move |g, _| bots::smart_why(g.state(), slot));
                    println!("    {slot} {at:.0} {}", why.unwrap_or_default());
                }
                let off = walk.to - at;
                let there = off.truncate().length() < 90.0 && off.z.abs() < 60.0;
                let far = walk.from.distance(walk.to);
                let late = frames > 1500 + (far * 1.2) as usize;
                if !there && !late {
                    busy[i] = Some((walk, frames + 10));
                    continue;
                }
                if late {
                    let why = p.bench.run(move |g, _| bots::smart_why(g.state(), slot));
                    failed.push((walk, at, why.unwrap_or_default()));
                }
                busy[i] = None;
            }
            let Some(walk) = todo.pop_front() else {
                continue;
            };
            let (from, to) = (walk.from, walk.to);
            let ok = p.bench.run(move |g, eng| {
                g.place_player(eng, slot, from + Vec3::Z * 38.0);
                bot_orders::give(g.state_mut(), eng, slot, BotOrder::Go(to))
            });
            match ok {
                Ok(true) => busy[i] = Some((walk, 0)),
                other => failed.push((walk, from, format!("order: {other:?}"))),
            }
        }
        p.bench.step(10);
    }
    failed
}

pub fn maps() -> Vec<String> {
    match std::env::var("BOT_MAPS") {
        Ok(maps) => maps.split(',').map(ToString::to_string).collect(),
        Err(_) => vec!["de_dust2".to_string()],
    }
}

#[test]
#[ignore = "long: every ladder of the maps in BOT_MAPS"]
fn ways_over_ladders_and_far() {
    let run = || {
        let mut bad = 0;
        for map in maps() {
            let Some(mut p) = any_server(&map, &Nav::default(), [8, 0]).map(|p| p.0) else {
                eprintln!("skipped: no game files");
                return;
            };
            let _ = p.bench.server.console_command("mp_roundtime 9");
            for kind in ["ladders", "far"] {
                if std::env::var("BOT_WAYS").is_ok_and(|w| w != kind) {
                    continue;
                }
                let walks = if kind == "far" {
                    far_ways(&mut p, 80)
                } else {
                    ladders(&mut p)
                };
                let all = walks.len();
                let failed = send(&mut p, walks);
                println!("{map}: {} of {all} {kind} failed", failed.len());
                for (walk, at, why) in &failed {
                    println!(
                        "  {} from {:.0} to {:.0}: is at {at:.0}, {why}",
                        walk.what, walk.from, walk.to
                    );
                }
                bad += failed.len();
            }
        }
        assert_eq!(bad, 0);
    };
    let thread = std::thread::Builder::new().stack_size(16 << 20).spawn(run);
    if let Err(e) = thread.unwrap().join() {
        std::panic::resume_unwind(e);
    }
}

/// How long the frames of a server take with 31 bots, for both brains. Only an optimised build says
/// something: `--release`. The classic one first, both in the same rounds.
#[test]
#[ignore = "measures time: run it alone, optimised, with BOT_MAPS"]
fn frames_with_31_bots() {
    let run = || {
        for map in maps() {
            let Some(mut p) = server_of(&map, &Nav::default(), [16, 15]) else {
                eprintln!("skipped: no game files");
                return;
            };
            let _ = p.bench.server.console_command("mp_roundtime 3");
            let mut line = format!("{map:14}");
            for brain in [0, 1] {
                let _ = p
                    .bench
                    .server
                    .console_command(&format!("bot_brain {brain}"));
                p.bench.step(100);
                let mut all: Vec<f64> = Vec::new();
                for _ in 0..2 {
                    p.bench.run(|g, eng| {
                        g.restart_round_now(eng);
                        g.end_freeze_period(eng);
                    });
                    for _ in 0..4000 {
                        let start = std::time::Instant::now();
                        p.bench.step(1);
                        all.push(start.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                all.sort_by(f64::total_cmp);
                let at = |part: f64| all[((all.len() - 1) as f64 * part) as usize];
                let mean = all.iter().sum::<f64>() / all.len() as f64;
                line += &format!(
                    " | brain {brain}: mean {mean:5.2} ms, 99 % {:5.2}, 99.9 % {:5.2}, worst {:6.2}",
                    at(0.99),
                    at(0.999),
                    at(1.0)
                );
            }
            println!("{line}");
        }
    };
    let thread = std::thread::Builder::new().stack_size(16 << 20).spawn(run);
    if let Err(e) = thread.unwrap().join() {
        std::panic::resume_unwind(e);
    }
}
