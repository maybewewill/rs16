//! What bots do on a floor with walls: orders from outside, and a game that goes back in time.

#[path = "common/boxes.rs"]
mod boxes;
mod common;

use common::{Bench, entity};
use cs_assets::bsp::Entity;
use cs_engine::{GameDll, ServerConfig};
use cs_game::bot_orders::{self, BotOrder};
use cs_game::bots;
use cs_game::player::Team;
use glam::Vec3;

const CT_HOME: Vec3 = Vec3::new(-700.0, 0.0, 37.0);
const T_HOME: Vec3 = Vec3::new(700.0, 0.0, 37.0);

fn text(v: Vec3) -> String {
    format!("{} {} {}", v.x, v.y, v.z)
}

/// A field with a long wall across it, open at both ends, bots of both teams on their sides.
fn field(cts: usize, ts: usize) -> Bench {
    let mut ents: Vec<Entity> = vec![entity(&[("classname", "worldspawn")])];
    for n in 0..4 {
        let aside = Vec3::Y * 90.0 * n as f32;
        for (class, home) in [
            ("info_player_start", CT_HOME),
            ("info_player_deathmatch", T_HOME),
        ] {
            ents.push(entity(&[
                ("classname", class),
                ("origin", &text(home + aside)),
            ]));
        }
    }
    let walls = [(Vec3::new(-16.0, -600.0, 0.0), Vec3::new(16.0, 600.0, 160.0))];
    ents.push(entity(&[("classname", "func_wall"), ("model", "*1")]));
    let config = ServerConfig {
        max_clients: 10,
        max_edicts: 256,
        ..Default::default()
    };
    let map = boxes::bsp_with_boxes("field", ents, &walls);
    let mut b = Bench::with_config(map, config, &[], false);
    let settings = ["mp_freezetime 0", "mp_autoteambalance 0", "mp_limitteams 0"];
    for line in settings {
        let _ = b.server.console_command(line);
    }
    for (count, line) in [(cts, "bot_add_ct"), (ts, "bot_add_t")] {
        for _ in 0..count {
            let _ = b.server.console_command(line);
        }
    }
    b.step(400);
    b.run(|g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
    });
    // Until they have bought.
    b.step(500);
    b
}

fn team(b: &mut Bench, team: Team) -> Vec<u8> {
    b.run(move |g, eng| {
        let of = |s: &u8| g.state().players[usize::from(*s)].as_ref().map(|p| p.team);
        let all = (0..eng.max_clients()).filter(|s| eng.is_fake_client(*s));
        all.filter(|s| of(s) == Some(team)).collect()
    })
}

fn place(b: &mut Bench, slot: u8) -> Vec3 {
    b.run(move |_, eng| eng.ent(eng.client_edict(slot)).unwrap().origin)
}

fn put(b: &mut Bench, slot: u8, at: Vec3) {
    b.run(move |g, eng| {
        g.place_player(eng, slot, at);
    });
}

fn give(b: &mut Bench, slot: u8, order: BotOrder) -> Result<bool, &'static str> {
    b.run(move |g, eng| bot_orders::give(g.state_mut(), eng, slot, order))
}

fn task(b: &mut Bench, slot: u8) -> &'static str {
    b.run(move |g, _| bot_orders::task(g.state(), slot).unwrap())
}

/// Steps until `done`, at most `seconds`; whether it was.
fn until(b: &mut Bench, seconds: usize, mut done: impl FnMut(&mut Bench) -> bool) -> bool {
    (0..seconds * 10).any(|_| {
        b.step(10);
        done(b)
    })
}

#[test]
fn a_bot_goes_where_it_is_sent_and_stays() {
    let mut b = field(1, 0);
    let bot = team(&mut b, Team::Ct)[0];
    put(&mut b, bot, CT_HOME);
    let there = Vec3::new(500.0, 200.0, 0.0);
    assert_eq!(give(&mut b, bot, BotOrder::Go(there)), Ok(true));
    assert_eq!(task(&mut b, bot), "go");
    assert!(until(&mut b, 20, |b| task(b, bot) == "hold"));
    b.step(1000);
    let far = place(&mut b, bot).truncate().distance(there.truncate());
    assert!(far < 80.0, "it left: {far}");
    assert_eq!(task(&mut b, bot), "hold");

    let freed = b.run(move |g, _| bot_orders::free(g.state_mut(), bot));
    assert_eq!(freed, Ok(true));
    assert_ne!(task(&mut b, bot), "hold");
    let again = b.run(move |g, _| bot_orders::free(g.state_mut(), bot));
    assert_eq!(again, Ok(false));
}

#[test]
fn a_holding_bot_does_not_stare_at_the_wall() {
    let mut b = field(1, 0);
    let bot = team(&mut b, Team::Ct)[0];
    put(&mut b, bot, Vec3::new(-60.0, 0.0, 37.0));
    assert_eq!(give(&mut b, bot, BotOrder::Hold(None)), Ok(true));
    b.step(200);
    let mut yaws = Vec::new();
    for _ in 0..100 {
        b.step(10);
        yaws.push(b.run(move |_, eng| eng.ent(eng.client_edict(bot)).unwrap().v_angle.y));
    }
    // The wall is in the east, 44 units away.
    let at_wall = yaws.iter().filter(|y| y.to_radians().cos() > 0.5).count();
    assert!(at_wall < 10, "{yaws:?}");
    let turned = |y: &&f32| cs_bot::combat::angle_diff(yaws[0], **y).abs() > 40.0;
    assert!(yaws.iter().any(|y| turned(&y)), "{yaws:?}");
}

#[test]
fn a_bot_follows_and_attacks_who_it_is_told_to() {
    let mut b = field(1, 1);
    let (ct, t) = (team(&mut b, Team::Ct)[0], team(&mut b, Team::Terrorist)[0]);
    b.run(|g, eng| {
        assert!(g.spawn_player(eng, 0, Team::Ct, 0));
        g.place_player(eng, 0, Vec3::new(-700.0, -900.0, 37.0));
    });
    // The other one stands behind the wall and does nothing.
    assert_eq!(give(&mut b, t, BotOrder::Hold(None)), Ok(true));
    put(&mut b, ct, CT_HOME);
    put(&mut b, t, Vec3::new(300.0, 0.0, 37.0));
    assert_eq!(give(&mut b, ct, BotOrder::Follow(0)), Ok(true));
    assert_eq!(task(&mut b, ct), "follow");
    let leader = place(&mut b, 0);
    assert!(until(&mut b, 20, |b| place(b, ct).distance(leader) < 110.0));

    assert_eq!(give(&mut b, ct, BotOrder::Attack(t)), Ok(true));
    assert_eq!(task(&mut b, ct), "attack");
    let alive = move |b: &mut Bench, slot: u8| {
        b.run(move |g, _| g.state().players[usize::from(slot)].as_ref().unwrap().alive)
    };
    assert!(until(&mut b, 60, |b| !alive(b, t) || !alive(b, ct)));
    // Whoever of the two won, the order is over.
    b.step(20);
    assert_ne!(task(&mut b, ct), "attack");
}

#[test]
fn an_order_ends_with_the_round_and_with_the_death() {
    let mut b = field(2, 1);
    let all = team(&mut b, Team::Ct);
    let far = Vec3::new(-900.0, 700.0, 0.0);
    for &bot in &all {
        assert_eq!(give(&mut b, bot, BotOrder::Hold(Some(far))), Ok(true));
    }
    let (dead, other) = (all[0], all[1]);
    b.run(move |g, eng| g.client_command(eng, dead, &["kill".to_string()]));
    b.step(5);
    assert_eq!(task(&mut b, dead), "dead");
    assert_eq!(give(&mut b, dead, BotOrder::Hold(None)), Ok(false));
    assert_eq!(task(&mut b, other), "hold");
    b.run(|g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
    });
    b.step(20);
    for bot in all {
        assert!(!["hold", "dead"].contains(&task(&mut b, bot)));
    }
}

#[test]
fn an_order_without_sense_is_refused() {
    let mut b = field(2, 1);
    let (cts, t) = (team(&mut b, Team::Ct), team(&mut b, Team::Terrorist)[0]);
    let mut why = |bot, order| give(&mut b, bot, order).unwrap_err();
    assert!(why(0, BotOrder::Hold(None)).contains("not a bot"));
    assert!(why(9, BotOrder::Follow(t)).contains("not a bot"));
    assert!(why(t, BotOrder::Follow(t)).contains("itself"));
    assert!(why(t, BotOrder::Follow(9)).contains("not in the game"));
    assert!(why(cts[0], BotOrder::Attack(cts[1])).contains("other team"));
    // Nobody can walk to a place high above the floor.
    let up = Vec3::new(0.0, 800.0, 900.0);
    assert_eq!(give(&mut b, t, BotOrder::Go(up)), Ok(false));
    assert!(!["go", "hold"].contains(&task(&mut b, t)));
}

#[test]
fn what_the_bots_know_can_be_put_back() {
    let mut b = field(2, 2);
    let (cts, ts) = (team(&mut b, Team::Ct), team(&mut b, Team::Terrorist));
    let (bot, t) = (cts[0], ts[0]);
    let far = Vec3::new(-900.0, 700.0, 0.0);
    assert_eq!(give(&mut b, bot, BotOrder::Go(far)), Ok(true));
    b.step(30);
    let (then, text) = b.run(|g, _| {
        let state = bots::snapshot(g.state());
        let text = format!("{state:?}");
        (state, text)
    });
    // A death: danger on the map, radio, another state of everybody. And another order.
    assert_eq!(give(&mut b, bot, BotOrder::Hold(None)), Ok(true));
    b.run(move |g, eng| g.client_command(eng, t, &["kill".to_string()]));
    b.step(300);
    let _ = b.server.console_command("bot_add_ct");
    b.step(10);
    let all = team(&mut b, Team::Ct);
    let new = all.into_iter().find(|s| !cts.contains(s)).unwrap();

    for _ in 0..2 {
        b.step(50);
        let state = then.clone();
        let (now, task, new_task) = b.run(move |g, _| {
            let before = bots::snapshot(g.state());
            assert_ne!(format!("{before:?}").len(), 0);
            bots::restore(g.state_mut(), &state);
            let state = g.state();
            let task = |slot| bot_orders::task(state, slot);
            (bots::snapshot(state), task(bot), task(new))
        });
        assert_eq!(task, Some("go"));
        assert!(new_task.is_some(), "who came since then is still there");
        // All but the new bot, whose slot was empty then.
        let now = format!("{now:?}");
        let end = text.find(", None, None").unwrap();
        assert_eq!(now[..end], text[..end]);
    }
    // They go on: the times of a state from the past are over, not in the future.
    let from = place(&mut b, bot);
    b.step(200);
    assert!(place(&mut b, bot).distance(from) > 100.0);

    let _ = b.server.console_command("bot_kick");
    b.step(5);
    b.run(move |g, _| bots::restore(g.state_mut(), &then));
    assert!(team(&mut b, Team::Ct).is_empty(), "nobody comes back");
}
