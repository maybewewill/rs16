//! The tables, and the line that says who won.

use std::fmt::Write as _;

use crate::options::{Command, Options, Settings, USAGE};
use crate::play::{Half, MapReport, run};
use crate::stats::{End, Share, SideStats, share};
use crate::watch::Stuck;

fn percent(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        100.0 * part / whole
    } else {
        0.0
    }
}

fn bounds(s: Share) -> String {
    format!(
        "{:.1} % (between {:.0} and {:.0})",
        100.0 * s.value,
        100.0 * s.low,
        100.0 * s.high
    )
}

/// The share of the rounds a side (0 A, 1 B) won. Halves on the same map and side are compared.
fn side_share(maps: &[MapReport], side: usize) -> Option<Share> {
    let mut groups = Vec::new();
    for (m, map) in maps.iter().enumerate() {
        for h in &map.halves {
            let s = h.side(side);
            groups.push((
                s.rounds_won(),
                s.played[0] + s.played[1],
                2 * m + usize::from(h.a_is_t),
            ));
        }
    }
    share(&groups)
}

/// The share of the rounds the terrorists won, whoever they were.
fn terrorist_share(halves: &[Half]) -> Option<Share> {
    let groups: Vec<_> = halves
        .iter()
        .map(|h| {
            (
                h.teams[0].won[0],
                h.teams[0].played[0],
                usize::from(h.a_is_t),
            )
        })
        .collect();
    share(&groups)
}

fn total(maps: &[MapReport], side: usize) -> SideStats {
    let mut sum = SideStats::default();
    for h in maps.iter().flat_map(|m| &m.halves) {
        sum.add(h.side(side));
    }
    sum
}

const HEAD: &str = "      won  as T as CT  goal  dead  time   kills deaths accid  head  plant  defus  explo  \
                    hosta  VIP  trades  HE dmg   stuck  things  unseen  at wall";

fn row(name: &str, s: &SideStats) -> String {
    format!(
        "  {name} {:>5} {:>6} {:>5} {:>5} {:>5} {:>5}  {:>6} {:>6} {:>5} {:>4.0}% {:>6} {:>6} {:>6} \
         {:>6} {:>4} {:>7} {:>7.0} \
         {:>6.2}% {:>6.1}% {:>6.1}% {:>7.2}%",
        s.rounds_won(),
        s.won[0],
        s.won[1],
        s.by[0],
        s.by[1],
        s.by[2],
        s.kills,
        s.deaths,
        s.accidents,
        percent(s.headshots.into(), s.kills.into()),
        s.planted,
        s.defused,
        s.exploded,
        s.hostages,
        s.vip,
        s.trades,
        s.grenade_damage,
        percent(s.stuck_secs, s.alive_secs),
        percent(s.at_things.into(), s.shots.into()),
        percent(s.unseen.into(), s.shots.into()),
        percent(s.unseen_at_enemy.into(), s.shots.into()),
    )
}

/// Where bots were stuck longest, with the halves put together.
pub fn stuck_places(halves: &[Half]) -> Vec<(Stuck, String)> {
    let mut all: Vec<(Stuck, String)> = Vec::new();
    for (s, place) in halves.iter().flat_map(|h| &h.stuck) {
        let same = all
            .iter_mut()
            .find(|(o, _)| o.team == s.team && o.pos.distance(s.pos) < 96.0);
        if let Some((o, _)) = same {
            o.times += s.times;
            o.secs += s.secs;
            o.longest = o.longest.max(s.longest);
            for (by, n) in &s.by {
                *o.by.entry(by.clone()).or_default() += n;
            }
        } else {
            all.push((s.clone(), place.clone()));
        }
    }
    all.sort_by(|a, b| b.0.secs.total_cmp(&a.0.secs));
    all
}

pub fn map_table(map: &MapReport, places: usize) -> String {
    let mut out = String::new();
    let rounds: Vec<_> = map.halves.iter().flat_map(|h| &h.rounds).collect();
    let one = std::slice::from_ref(map);
    let _ = write!(out, "{}: {} rounds", map.map, rounds.len());
    if let Some(t) = terrorist_share(&map.halves) {
        let _ = write!(out, ", terrorists won {}", bounds(t));
        if t.low > 0.5 || t.high < 0.5 {
            let who = if t.low > 0.5 { "T" } else { "CT" };
            let _ = write!(out, ", {who} side favoured");
        }
    }
    // The sum of nothing is -0.
    let secs = rounds.iter().map(|r| r.secs).fold(0.0, |a, b| a + b);
    let _ = write!(
        out,
        ", a round {:.0} s\n  ended by:",
        secs / rounds.len().max(1) as f64
    );
    for (end, name) in End::ALL {
        let n = rounds.iter().filter(|r| r.end == end).count();
        if n > 0 {
            let _ = write!(out, " {name} {n},");
        }
    }
    let drawn = rounds.iter().filter(|r| r.winner.is_none()).count();
    let _ = writeln!(out, " drawn {drawn}\n{HEAD}");
    for (side, name) in ["A", "B"].into_iter().enumerate() {
        let _ = writeln!(out, "{}", row(name, &total(one, side)));
    }
    for (s, place) in stuck_places(&map.halves).iter().take(places) {
        let mut by: Vec<(&String, &u32)> = s.by.iter().collect();
        by.sort_by(|a, b| b.1.cmp(a.1));
        let by: Vec<String> = (by.iter().take(3).map(|(by, n)| format!("{by} {n}"))).collect();
        let _ = writeln!(
            out,
            "  stuck: {} {} times, {:.0} s, longest {:.0} s at {:.0} {:.0} {:.0} {place} ({})",
            ["T", "CT"][s.team],
            s.times,
            s.secs,
            s.longest,
            s.pos.x,
            s.pos.y,
            s.pos.z,
            by.join(", "),
        );
    }
    for e in &map.errors {
        let _ = writeln!(out, "  BROKEN {e}");
    }
    out
}

/// The line that counts.
pub fn verdict(maps: &[MapReport]) -> String {
    let Some(b) = side_share(maps, 1) else {
        return "Result: no round was decided.".to_string();
    };
    let sum = total(maps, 1);
    let who = if b.low > 0.5 {
        "B is better"
    } else if b.high < 0.5 {
        "A is better"
    } else {
        "too close to say who is better"
    };
    format!(
        "Result: B won {} of {} rounds, 95 % sure: {who}.",
        bounds(b),
        sum.played[0] + sum.played[1]
    )
}

fn named(list: &Settings) -> String {
    if list.is_empty() {
        return "the defaults".to_string();
    }
    let parts: Vec<String> = list.iter().map(|(n, v)| format!("{n}={v}")).collect();
    parts.join(" ")
}

/// Runs the arena and returns the exit code.
pub fn main_with(args: impl IntoIterator<Item = String>) -> u8 {
    let o: Options = match Command::parse(args) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            return 0;
        }
        Ok(Command::Run(o)) if o.honest => return crate::honest::main(&o),
        Ok(Command::Run(o)) => *o,
        Err(e) => {
            eprintln!("error: {e}\n{USAGE}");
            return 2;
        }
    };
    println!(
        "A: {}\nB: {}\nserver: {}; {} against {}, sides change after {} rounds, seed {}\n",
        named(&o.a),
        named(&o.b),
        named(&o.set),
        o.players,
        o.players,
        o.half.min(o.rounds.div_ceil(2)),
        o.seed
    );
    let start = std::time::Instant::now();
    let maps = match run(&o, |map| println!("{}", map_table(map, o.stuck))) {
        Ok(Some(maps)) => maps,
        Ok(None) => {
            println!(
                "No game files found: nothing to play on. Give --gamedir or set CS16_GAMEDIR."
            );
            return 0;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    if maps.len() > 1 {
        println!("all maps\n{HEAD}");
        for (side, name) in ["A", "B"].into_iter().enumerate() {
            println!("{}", row(name, &total(&maps, side)));
        }
    }
    let halves: Vec<&Half> = maps.iter().flat_map(|m| &m.halves).collect();
    let game = halves.iter().map(|h| h.game_secs).fold(0.0, |a, b| a + b);
    let work = halves.iter().map(|h| h.wall_secs).fold(0.0, |a, b| a + b);
    let wall = start.elapsed().as_secs_f64();
    println!(
        "{:.1} hours of play in {wall:.0} s ({:.0} times real time), {:.2} ms a server frame",
        game / 3600.0,
        game / wall.max(0.001),
        10.0 * work / game.max(0.001),
    );
    println!("{}", verdict(&maps));
    let broken = maps.iter().any(|m| !m.errors.is_empty());
    let short = o.need_b.is_some_and(|need| {
        let low = side_share(&maps, 1).map_or(0.0, |s| 100.0 * s.low);
        if low <= need {
            println!("B had to win more than {need} % for sure, and has {low:.0} %.");
        }
        low <= need
    });
    u8::from(broken || short)
}
