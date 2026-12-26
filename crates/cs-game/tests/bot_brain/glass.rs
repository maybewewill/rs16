//! A pane of glass across the only short way: who walks there has to break it.

use cs_engine::consts::{FL_FROZEN, FL_NOTARGET};
use cs_game::bot_orders::BotOrder;
use cs_game::bots;
use glam::Vec3;

use super::fair::{Nav, server_of};

/// The cellar of de_chateau: a CT alone, who shall go past the pane at y 2315.
fn through_the_glass(brain: u8, from: Vec3) {
    let Some(mut p) = server_of("de_chateau", &Nav::default(), [1, 1]) else {
        eprintln!("skipped: no game files");
        return;
    };
    let b = &mut p.bench;
    let (bot, enemy) = (p.cts[0], p.ts[0]);
    let _ = b.server.console_command(&format!("bot_brain {brain}"));
    b.run(move |g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
        g.place_player(eng, bot, from);
        // The other one stands far away and is seen by nobody.
        let id = eng.client_edict(enemy);
        if let Some(v) = eng.ent_mut(id) {
            v.flags |= FL_FROZEN | FL_NOTARGET;
        }
    });
    let there = Vec3::new(1617.0, 2200.0, 0.0);
    assert_eq!(super::give(b, bot, BotOrder::Go(there)), Ok(true));
    let mut hops = 0;
    let done = super::until(b, 15, |b| {
        let at = super::place(b, bot);
        hops += usize::from(at.y > 2316.0 && at.z > 50.0);
        if std::env::var("BOT_TRACE").is_ok() {
            let why = b.run(move |g, _| bots::smart_why(g.state(), bot));
            println!("{at:.0} {why:?}");
        }
        at.y < 2250.0
    });
    let at = super::place(b, bot);
    let why = b.run(move |g, _| bots::smart_why(g.state(), bot));
    assert!(done, "still at {at}: {why:?}");
    // A look every tenth of a second.
    assert!(hops < 20, "it jumped before the glass for {hops} tenths");
}

/// From the start of the round, and right before it.
const FROM: [Vec3; 2] = [
    Vec3::new(1527.0, 2598.0, 30.0),
    Vec3::new(1617.0, 2370.0, 38.0),
];

#[test]
fn the_classic_brain_gets_past_the_glass() {
    FROM.into_iter().for_each(|at| through_the_glass(0, at));
}

#[test]
fn the_second_brain_gets_past_the_glass() {
    FROM.into_iter().for_each(|at| through_the_glass(1, at));
}
