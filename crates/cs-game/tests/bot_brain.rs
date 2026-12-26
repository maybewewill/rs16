//! What bots do on a floor with walls: orders from outside, and a game that goes back in time.

#[path = "bot_brain/bomb.rs"]
mod bomb;
#[path = "common/boxes.rs"]
mod boxes;
mod common;
#[path = "bot_brain/duel.rs"]
mod duel;
#[path = "bot_brain/ears.rs"]
mod ears;
#[path = "bot_brain/fair.rs"]
mod fair;
#[path = "bot_brain/floor.rs"]
mod floor;
#[path = "bot_brain/foreign.rs"]
mod foreign;
#[path = "bot_brain/glass.rs"]
mod glass;
#[path = "bot_brain/maps.rs"]
mod maps;
#[path = "bot_brain/people.rs"]
mod people;
#[path = "bot_brain/rescue.rs"]
mod rescue;
#[path = "bot_brain/ways.rs"]
mod ways;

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

/// Four places for each team beside each other.
fn spawns_at(ct: Vec3, t: Vec3) -> Vec<Entity> {
    let mut ents: Vec<Entity> = vec![entity(&[("classname", "worldspawn")])];
    for n in 0..4 {
        let aside = Vec3::Y * 90.0 * n as f32;
        for (class, home) in [("info_player_start", ct), ("info_player_deathmatch", t)] {
            ents.push(entity(&[
                ("classname", class),
                ("origin", &text(home + aside)),
            ]));
        }
    }
    ents
}

/// Four walls around the middle: `x` and `y` are half the lengths.
fn fence(x: f32, y: f32) -> [(Vec3, Vec3); 4] {
    let wall =
        |a: [f32; 2], b: [f32; 2]| (Vec3::new(a[0], a[1], 0.0), Vec3::new(b[0], b[1], 160.0));
    [
        wall([-x - 16.0, -y], [-x, y]),
        wall([x, -y], [x + 16.0, y]),
        wall([-x, -y - 16.0], [x, -y]),
        wall([-x, y], [x, y + 16.0]),
    ]
}

/// A field with a wall across it, `half` units to both sides, open at both ends.
fn field_map(name: &str, half: f32) -> cs_engine::ServerMap {
    let walls = [(Vec3::new(-16.0, -half, 0.0), Vec3::new(16.0, half, 160.0))];
    let mut ents = spawns_at(CT_HOME, T_HOME);
    ents.push(entity(&[("classname", "func_wall"), ("model", "*1")]));
    boxes::bsp_with_boxes(name, ents, &walls)
}

/// A field with a long wall across it, open at both ends, bots of both teams on their sides.
fn field(brain: u8, cts: usize, ts: usize) -> Bench {
    let config = ServerConfig {
        max_clients: 10,
        max_edicts: 256,
        ..Default::default()
    };
    let mut b = Bench::with_config(field_map("field", 600.0), config, &[], false);
    let settings = ["mp_freezetime 0", "mp_autoteambalance 0", "mp_limitteams 0"];
    for line in settings {
        let _ = b.server.console_command(line);
    }
    let _ = b.server.console_command(&format!("bot_brain {brain}"));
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

fn a_bot_goes_where_it_is_sent_and_stays(brain: u8) {
    let mut b = field(brain, 1, 0);
    let bot = team(&mut b, Team::Ct)[0];
    put(&mut b, bot, CT_HOME);
    let there = Vec3::new(500.0, 200.0, 0.0);
    assert_eq!(give(&mut b, bot, BotOrder::Go(there)), Ok(true));
    assert_eq!(task(&mut b, bot), "go");
    let there_soon = until(&mut b, 20, |b| {
        if std::env::var("BOT_TRACE").is_ok() {
            let why = b.run(move |g, _| bots::smart_why(g.state(), bot));
            println!("{:.0} {why:?}", place(b, bot));
        }
        task(b, bot) == "hold"
    });
    let why = b.run(move |g, _| bots::smart_why(g.state(), bot));
    assert!(there_soon, "at {}: {why:?}", place(&mut b, bot));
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

/// One of them is near, the other one has to go around the end of the wall.
fn two_bots_get_to_the_same_place(brain: u8) {
    let mut b = field(brain, 0, 2);
    let ts = team(&mut b, Team::Terrorist);
    let there = Vec3::new(400.0, 0.0, 0.0);
    put(&mut b, ts[0], Vec3::new(400.0, 500.0, 37.0));
    put(&mut b, ts[1], Vec3::new(-400.0, 100.0, 37.0));
    for &bot in &ts {
        assert_eq!(give(&mut b, bot, BotOrder::Go(there)), Ok(true));
    }
    let near = |b: &mut Bench, bot: u8| place(b, bot).distance(there) < 160.0;
    let both = until(&mut b, 14, |b| ts.iter().all(|bot| near(b, *bot)));
    let at: Vec<Vec3> = ts.iter().map(|bot| place(&mut b, *bot)).collect();
    assert!(both, "{at:?}");
    // And both stay there.
    b.step(300);
    assert!(ts.iter().all(|bot| near(&mut b, *bot)));
}

fn a_holding_bot_does_not_stare_at_the_wall(brain: u8) {
    let mut b = field(brain, 1, 0);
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

fn a_bot_follows_and_attacks_who_it_is_told_to(brain: u8) {
    let mut b = field(brain, 1, 1);
    let (ct, t) = (team(&mut b, Team::Ct)[0], team(&mut b, Team::Terrorist)[0]);
    b.run(|g, eng| {
        // They may have found each other already.
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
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

fn an_order_ends_with_the_round_and_with_the_death(brain: u8) {
    let mut b = field(brain, 2, 1);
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

fn an_order_without_sense_is_refused(brain: u8) {
    let mut b = field(brain, 2, 1);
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

fn what_the_bots_know_can_be_put_back(brain: u8) {
    let mut b = field(brain, 2, 2);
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
    b.run(move |g, eng| {
        g.client_command(eng, t, &["kill".to_string()]);
        // Whether it wins against the other one is not the question here.
        if let Some(v) = eng.ent_mut(eng.client_edict(bot)) {
            v.health = 1.0e6;
        }
    });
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

/// Everything above for the classic brain and for the new one.
macro_rules! both {
    ($($name:ident)*) => {
        mod classic {
            $(#[test] fn $name() { super::$name(0); })*
        }
        mod smart {
            $(#[test] fn $name() { super::$name(1); })*
        }
    };
}

both! {
    a_bot_goes_where_it_is_sent_and_stays
    two_bots_get_to_the_same_place
    a_holding_bot_does_not_stare_at_the_wall
    a_bot_follows_and_attacks_who_it_is_told_to
    an_order_ends_with_the_round_and_with_the_death
    an_order_without_sense_is_refused
    what_the_bots_know_can_be_put_back
}

/// Another brain or level works at once, for the bots that already play as well.
#[test]
fn settings_reach_the_bots_that_play() {
    let mut b = field(0, 1, 1);
    let (ct, t) = (team(&mut b, Team::Ct)[0], team(&mut b, Team::Terrorist)[0]);
    let smart =
        move |b: &mut Bench, slot| b.run(move |g, _| bots::smart_doing(g.state(), slot).is_some());
    assert!(!smart(&mut b, ct) && !smart(&mut b, t));
    let _ = b.server.console_command("bot_brain_ct 1");
    b.step(100);
    assert!(smart(&mut b, ct) && !smart(&mut b, t), "only one team");
    let _ = b.server.console_command("bot_brain 1");
    let _ = b.server.console_command("bot_brain_ct -1");
    b.step(100);
    assert!(smart(&mut b, ct) && smart(&mut b, t), "both");
    let _ = b.server.console_command("bot_brain 0");
    b.step(100);
    assert!(
        !smart(&mut b, ct) && !smart(&mut b, t),
        "back to the classic one"
    );
}

/// Who has money for two rifles gives one to a mate who has none, and buys again.
#[test]
fn the_rich_give_a_rifle_to_the_poor() {
    let mut b = field(1, 2, 1);
    let cts = team(&mut b, Team::Ct);
    let (rich, poor) = (cts[0], cts[1]);
    let _ = b.server.console_command("bot_difficulty 3");
    let _ = b.server.console_command("mp_freezetime 6");
    b.step(5);
    b.run(move |g, eng| {
        g.restart_round_now(eng);
        for (slot, money) in [(rich, 12000), (poor, 0)] {
            let p = g.state_mut().players[usize::from(slot)].as_mut();
            p.unwrap().money = money;
        }
    });
    let armed = move |b: &mut Bench, slot: u8| {
        b.run(move |g, _| g.weapons_mask(slot).is_some_and(|mask| mask.1))
    };
    assert!(
        until(&mut b, 20, |b| armed(b, poor)),
        "nothing for the poor"
    );
    assert!(armed(&mut b, rich), "it bought a new one");
}

/// The mesh of a new map is made beside the game: no frame waits for it, and it is ready soon.
#[test]
fn a_new_mesh_does_not_stop_the_game() {
    let mut b = field(1, 1, 1);
    b.run(|g, _| {
        g.make_bot_nav_in_background();
        bots::clear_nav_cache_mesh(g.state_mut());
        assert!(!g.bot_nav_built());
    });
    b.step(1);
    let first = b.run(|g, _| g.bot_nav_built());
    // Real time, not the time of the game: a slow computer with many tests needs its while.
    let begun = std::time::Instant::now();
    let mut ready = false;
    while !ready && begun.elapsed().as_secs() < 180 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        b.step(1);
        ready = b.run(|g, _| g.bot_nav_built());
    }
    assert!(ready && !first, "ready {ready}, in the first frame {first}");
    let bot = team(&mut b, Team::Ct)[0];
    let from = place(&mut b, bot);
    assert!(
        until(&mut b, 20, |b| place(b, bot).distance(from) > 100.0),
        "walks on the new mesh"
    );
}
