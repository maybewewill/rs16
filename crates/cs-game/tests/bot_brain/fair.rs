//! Bots know nothing of an enemy they cannot see or hear. The same game is played twice; in the
//! second one a silent enemy out of everybody's sight stands somewhere else. Until the first moment
//! somebody could see that enemy, every command of every bot has to be the same to the last bit.

use std::sync::{Arc, Mutex, PoisonError};

use cs_engine::consts::{FL_FROZEN, FL_ONGROUND};
use cs_engine::{EngineApi, MoveFilter, ServerConfig};
use cs_game::player::Team;
use cs_game::{CsGame, bots};
use cs_platform::{ConfigStorage, MemoryStorage};
use glam::Vec3;

use super::common::{Bench, discover, map_named};

const CTS: usize = 5;
const TS: usize = 4;
/// Frames a game goes on, 100 in a second.
const LONG: usize = 3500;
/// Every so many frames somebody looks whether the enemy could be seen; bots move less often.
const LOOK: usize = 3;

/// The navigation mesh of a map, made once for all games on it.
#[derive(Clone, Default)]
pub struct Nav(Arc<Mutex<MemoryStorage>>);

impl Nav {
    fn with<T>(&self, f: impl FnOnce(&mut MemoryStorage) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl ConfigStorage for Nav {
    fn load(&self, key: &str) -> Option<String> {
        self.with(|s| s.load(key))
    }
    fn save(&mut self, key: &str, value: &str) -> Result<(), String> {
        self.with(|s| s.save(key, value))
    }
    fn remove(&mut self, key: &str) -> Result<(), String> {
        self.with(|s| s.remove(key))
    }
}

/// What a bot did in a frame, to the bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Did {
    view: [u32; 3],
    at: [u32; 3],
    speed: [u32; 3],
    keys: u32,
    weapon: u32,
}

/// One frame of a game.
#[derive(Default)]
struct Frame {
    cts: Vec<Did>,
    eyes: Vec<Vec3>,
    /// Whether some CT could see this terrorist, wherever that CT looks. Only in every
    /// [`LOOK`]th frame.
    seen: [bool; TS],
}

fn bits(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

fn free(eng: &EngineApi<'_>, a: Vec3, b: Vec3) -> bool {
    eng.trace_line(a, b, MoveFilter::NoMonsters, None)
        .trace
        .fraction
        >= 1.0
}

/// Whether any part of a standing player at `at` can be seen from `eye`, or nearly.
fn could_see(eng: &EngineApi<'_>, eye: Vec3, at: Vec3) -> bool {
    let to = (at - eye).truncate().normalize_or_zero();
    let side = Vec3::new(-to.y, to.x, 0.0);
    let heights = [-35.0, -24.0, -10.0, 0.0, 9.0, 17.0, 19.0, 30.0, 36.0];
    heights.into_iter().any(|z| {
        [0.0, -7.0, 7.0, -13.0, 13.0, -18.0, 18.0]
            .into_iter()
            .any(|x| free(eng, eye, at + side * x + Vec3::Z * z))
    })
}

pub struct Play {
    pub bench: Bench,
    pub cts: Vec<u8>,
    pub ts: Vec<u8>,
}

fn server(map: &str, nav: &Nav) -> Option<Play> {
    server_of(map, nav, [CTS, TS])
}

/// A server on `map` with so many CTs and terrorists that know the map.
pub fn server_of(map: &str, nav: &Nav, bots: [usize; 2]) -> Option<Play> {
    let (play, knows) = any_server(map, nav, bots)?;
    assert!(knows, "{map}: the new brain does not play");
    // Not every map has places for so many to start.
    assert!(!play.cts.is_empty() && !play.ts.is_empty(), "{map}");
    Some(play)
}

/// The same on a map that may be good for nothing, and whether the new brain has a picture of it.
pub fn any_server(map: &str, nav: &Nav, bots: [usize; 2]) -> Option<(Play, bool)> {
    let vfs = discover()?;
    let mut game = CsGame::new();
    game.seed_random(77);
    bots::set_nav_cache_storage(game.state_mut(), Some(Box::new(nav.clone())));
    // Nor the cache on this machine: no file can have this name.
    bots::set_nav_cache_dir(game.state_mut(), Some("\0".into()));
    let config = ServerConfig {
        max_clients: (bots[0] + bots[1] + 1).max(12) as u8,
        random_seed: 77,
        ..Default::default()
    };
    let mut bench = Bench::with_game(map_named(&vfs, map), config, &[], false, &[], game);
    for line in [
        "bot_brain 1",
        "bot_difficulty 3",
        "mp_freezetime 0",
        "mp_autoteambalance 0",
        "mp_limitteams 0",
    ] {
        let _ = bench.server.console_command(line);
    }
    for (count, line) in bots.into_iter().zip(["bot_add_ct", "bot_add_t"]) {
        for _ in 0..count {
            let _ = bench.server.console_command(line);
        }
    }
    // Until they have the picture of the map in their heads.
    let mut knows = false;
    for _ in 0..60 {
        bench.step(50);
        knows = bench.run(|g, eng| {
            (0..eng.max_clients()).any(|s| cs_game::bots::smart_doing(g.state(), s).is_some())
        });
        if knows {
            break;
        }
    }
    let (cts, ts) = (
        super::team(&mut bench, Team::Ct),
        super::team(&mut bench, Team::Terrorist),
    );
    Some((Play { bench, cts, ts }, knows))
}

/// A round in which everybody plays: where the CTs start, and places where players stand.
fn places(map: &str, nav: &Nav) -> Option<(Vec3, Vec<Vec3>)> {
    let mut p = server(map, nav)?;
    let all: Vec<u8> = p.cts.iter().chain(&p.ts).copied().collect();
    let mut found: Vec<Vec3> = Vec::new();
    p.bench.run(|g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
    });
    let start = super::place(&mut p.bench, p.cts[0]);
    for _ in 0..80 {
        p.bench.step(50);
        let all = all.clone();
        let now = p.bench.run(move |g, eng| {
            let stands = |s: &u8| {
                let alive = g.state().players[usize::from(*s)]
                    .as_ref()
                    .is_some_and(|p| p.alive);
                let v = eng.ent(eng.client_edict(*s)).filter(|_| alive)?;
                (v.flags & FL_ONGROUND != 0 && v.mins.z < -30.0).then_some(v.origin)
            };
            all.iter().filter_map(stands).collect::<Vec<_>>()
        });
        for at in now {
            if found.iter().all(|f| f.distance(at) > 120.0) {
                found.push(at);
            }
        }
    }
    Some((start, found))
}

/// A round in which the terrorists stand at `homes`, silent, and the CTs come for them.
fn play(map: &str, nav: &Nav, homes: [Vec3; TS]) -> Option<(Vec<Frame>, Play)> {
    let mut p = server(map, nav)?;
    let ts = p.ts.clone();
    p.bench.run(move |g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
        for (slot, home) in ts.iter().zip(homes) {
            g.place_player(eng, *slot, home);
            if let Some(v) = eng.ent_mut(eng.client_edict(*slot)) {
                v.flags |= FL_FROZEN;
            }
        }
    });
    let mut frames = Vec::with_capacity(LONG);
    for n in 0..LONG {
        let (cts, ts) = (p.cts.clone(), p.ts.clone());
        frames.push(p.bench.run(move |g, eng| {
            let mut frame = Frame::default();
            for slot in cts {
                let Some(player) = g.state().players[usize::from(slot)].as_ref() else {
                    continue;
                };
                let Some(v) = eng.ent(eng.client_edict(slot)) else {
                    continue;
                };
                frame.cts.push(Did {
                    view: bits(v.v_angle),
                    at: bits(v.origin),
                    speed: bits(v.velocity),
                    keys: v.button as u32,
                    weapon: player.active_item().map_or(0, |w| w as u32),
                });
                if player.alive {
                    frame.eyes.push(v.origin + v.view_ofs);
                }
            }
            for (i, slot) in ts.into_iter().enumerate() {
                let id = eng.client_edict(slot);
                let alive = g.state().players[usize::from(slot)]
                    .as_ref()
                    .is_some_and(|p| p.alive);
                if let Some(v) = eng.ent_mut(id) {
                    v.flags |= FL_FROZEN;
                }
                if n % LOOK == 0 && alive {
                    frame.seen[i] = frame.eyes.iter().any(|eye| could_see(eng, *eye, homes[i]));
                }
            }
            frame
        }));
    }
    Some((frames, p))
}

/// The frame in which the terrorist `i` could be seen first.
fn first_seen(frames: &[Frame], i: usize) -> usize {
    frames.iter().position(|f| f.seen[i]).unwrap_or(LONG)
}

/// When one of the CTs of `frames` could first see somebody at each of `at`; coarse and quick.
fn when_seen(p: &mut Play, frames: &[Frame], at: &[Vec3]) -> Vec<usize> {
    let eyes: Vec<(usize, Vec<Vec3>)> = frames
        .iter()
        .enumerate()
        .step_by(24)
        .map(|(n, f)| (n, f.eyes.clone()))
        .collect();
    let at = at.to_vec();
    p.bench.run(move |_, eng| {
        let sees = |at: Vec3, eyes: &[Vec3]| {
            let body = [Vec3::Z * 17.0, Vec3::ZERO, Vec3::Z * -24.0];
            eyes.iter()
                .any(|eye| body.iter().any(|b| free(eng, *eye, at + *b)))
        };
        let first = |at: &Vec3| {
            eyes.iter()
                .find(|(_, e)| sees(*at, e))
                .map_or(LONG, |e| e.0)
        };
        at.iter().map(first).collect()
    })
}

fn check(map: &str) {
    let nav = Nav::default();
    let Some((start, places)) = places(map, &nav) else {
        eprintln!("skipped: no game files");
        return;
    };
    // Four places far from the CTs and from each other.
    let mut far = places.clone();
    far.sort_by(|a, b| b.distance(start).total_cmp(&a.distance(start)));
    let mut homes: Vec<Vec3> = Vec::new();
    for at in &far {
        if homes.len() < TS && homes.iter().all(|h| h.distance(*at) > 350.0) {
            homes.push(*at);
        }
    }
    let homes: [Vec3; TS] = homes
        .try_into()
        .unwrap_or_else(|h| panic!("{map}: too small for {h:?}"));
    let (base, mut p) = play(map, &nav, homes).unwrap();
    let run: f32 = (0..CTS)
        .map(|i| {
            let at = |f: &Frame| Vec3::from_array(f.cts[i].at.map(f32::from_bits));
            base.windows(2)
                .map(|w| at(&w[0]).distance(at(&w[1])).min(10.0))
                .sum::<f32>()
        })
        .sum();
    assert!(run > 5000.0, "{map}: the bots hardly moved: {run}");

    // The places that stay hidden the longest, for the enemies that do.
    let hidden = when_seen(&mut p, &base, &places);
    let mut moves: Vec<(usize, usize, Vec3)> = Vec::new();
    for (i, home) in homes.iter().enumerate() {
        let until = first_seen(&base, i);
        let ok = places
            .iter()
            .zip(&hidden)
            .filter(|(at, _)| homes.iter().all(|h| h.distance(**at) > 100.0));
        let ok = ok.filter(|(at, _)| at.distance(*home) > 300.0);
        if let Some((at, h)) = ok.max_by_key(|(_, h)| **h) {
            moves.push(((*h).min(until), i, *at));
        }
    }
    moves.sort_by_key(|m| std::cmp::Reverse(m.0));
    let mut compared = 0;
    for (_, i, to) in moves {
        let mut other = homes;
        other[i] = to;
        let (twin, _) = play(map, &nav, other).unwrap();
        let until = first_seen(&base, i).min(first_seen(&twin, i));
        let differs = (0..until).find(|n| base[*n].cts != twin[*n].cts);
        eprintln!(
            "{map}: enemy {i} from {:.0} to {to:.0}: hidden {:.1} s, differs {differs:?}",
            homes[i],
            until as f32 / 100.0
        );
        assert_eq!(
            differs, None,
            "{map}: the bots know of an enemy they cannot see, moved from {} to {to}; seen in frame {until}",
            homes[i],
        );
        compared += until;
    }
    assert!(
        compared > 1000,
        "{map}: only {compared} frames were compared"
    );

    // The other way round, or the above would prove nothing: who is in plain sight changes it.
    let mut other = homes;
    let near = places
        .iter()
        .zip(&hidden)
        .filter(|(at, h)| **h < 400 && at.distance(start) > 250.0);
    if let Some((at, _)) = near.min_by_key(|(_, h)| **h) {
        other[0] = *at;
        let (twin, _) = play(map, &nav, other).unwrap();
        let same = base.iter().zip(&twin).all(|(a, b)| a.cts == b.cts);
        assert!(
            !same,
            "{map}: nobody noticed an enemy in plain sight at {at}"
        );
    }
}

/// Games need more room than the stack of a test has.
fn on_a_big_stack(map: &'static str) {
    let thread = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || check(map));
    if let Err(e) = thread.unwrap().join() {
        std::panic::resume_unwind(e);
    }
}

#[test]
fn a_hidden_enemy_changes_nothing_on_dust2() {
    on_a_big_stack("de_dust2");
}

#[test]
fn a_hidden_enemy_changes_nothing_on_inferno() {
    on_a_big_stack("de_inferno");
}

#[test]
fn a_hidden_enemy_changes_nothing_on_nuke() {
    on_a_big_stack("de_nuke");
}

#[test]
fn a_hidden_enemy_changes_nothing_on_italy() {
    on_a_big_stack("cs_italy");
}

#[test]
fn a_hidden_enemy_changes_nothing_on_office() {
    on_a_big_stack("cs_office");
}
