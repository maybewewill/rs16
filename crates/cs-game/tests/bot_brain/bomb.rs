//! The bomb on the floor.

use cs_engine::consts::{FL_FROZEN, FL_NOTARGET};
use cs_game::mod_hooks;
use cs_game::player::Team;

use super::common::Bench;
use super::fair::{Nav, server_of};

/// It flies and slides from where somebody dropped it: the mate has to go where it lies.
#[test]
fn a_dropped_bomb_is_fetched_from_where_it_lies() {
    let Some(mut p) = server_of("de_dust2", &Nav::default(), [1, 2]) else {
        eprintln!("skipped: no game files");
        return;
    };
    let b = &mut p.bench;
    let enemy = p.cts[0];
    b.run(move |g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
        if let Some(v) = eng.ent_mut(eng.client_edict(enemy)) {
            v.flags |= FL_FROZEN | FL_NOTARGET;
        }
    });
    b.step(300);
    let has = |b: &mut Bench, slot: u8| {
        b.run(move |g, _| {
            let p = g.state().players[usize::from(slot)].as_ref();
            p.is_some_and(|p| p.has_c4)
        })
    };
    let ts = super::team(b, Team::Terrorist);
    let carrier = ts.iter().copied().find(|s| has(b, *s));
    let carrier = carrier.expect("somebody has the bomb");
    let mate = ts.into_iter().find(|s| *s != carrier).unwrap();
    b.run(move |g, eng| {
        assert!(mod_hooks::drop_slot(g.state_mut(), eng, carrier, 5));
        mod_hooks::apply_damage(g.state_mut(), eng, carrier, None, 1000.0, 0);
    });
    let done = super::until(b, 40, |b| has(b, mate));
    let at = super::place(b, mate);
    let why = b.run(move |g, _| cs_game::bots::smart_why(g.state(), mate));
    assert!(done, "still at {at}: {why:?}");
}
