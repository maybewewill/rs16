//! Weapons on the floor that bots may not use, and the end of a ladder.

use cs_game::bot_orders::BotOrder;
use cs_game::bots;
use cs_game::weapons::WeaponId;
use glam::Vec3;

use super::common::{Bench, entity};
use super::{Team, boxes, field, give, place, put, team, until};

/// Nobody throws a rifle away for a weapon the server does not let bots have.
#[test]
fn a_forbidden_weapon_stays_where_it_is() {
    for allowed in [true, false] {
        let mut b = field(1, 1, 0);
        let bot = team(&mut b, Team::Ct)[0];
        put(&mut b, bot, Vec3::new(-500.0, 0.0, 37.0));
        b.run(move |g, eng| {
            let has = g.carried_weapons(bot);
            for id in has.iter().filter(|id| **id != WeaponId::Knife) {
                g.drop_weapon_with_life(eng, bot, *id, 0.1);
            }
            assert!(g.test_give_named_item(eng, bot, "weapon_awp"));
            let awp = g.drop_weapon_with_life(eng, bot, WeaponId::Awp, 60.0);
            let awp = eng.ent_mut(awp.expect("an AWP")).unwrap();
            // On the way around the wall.
            awp.origin = Vec3::new(-370.0, -180.0, 10.0);
            assert!(g.test_give_named_item(eng, bot, "weapon_mp5navy"));
        });
        let line = format!("bot_allow_snipers {}", u8::from(allowed));
        let _ = b.server.console_command(&line);
        let mut had = true;
        let mut got = false;
        for _ in 0..60 {
            b.step(20);
            let has = b.run(move |g, _| g.carried_weapons(bot));
            had &= has.contains(&WeaponId::Mp5n) || has.contains(&WeaponId::Awp);
            got |= has.contains(&WeaponId::Awp);
        }
        let why = b.run(move |g, _| bots::smart_why(g.state(), bot));
        assert_eq!((had, got), (true, allowed), "allowed {allowed}: {why:?}");
    }
}

/// Who climbs a ladder gets off at its end, whatever it thinks of just then: on the way over the
/// edge nobody turns around and falls down again.
#[test]
fn nobody_turns_around_on_the_last_rung() {
    let ents = vec![
        entity(&[("classname", "worldspawn")]),
        entity(&[("classname", "info_player_start"), ("origin", "60 0 36")]),
        entity(&[("classname", "func_wall"), ("model", "*1")]),
        entity(&[("classname", "func_ladder"), ("model", "*2")]),
    ];
    let walls = [
        (
            Vec3::new(160.0, -140.0, 0.0),
            Vec3::new(420.0, 140.0, 160.0),
        ),
        (Vec3::new(148.0, -28.0, 0.0), Vec3::new(160.0, 28.0, 160.0)),
    ];
    let config = cs_engine::ServerConfig {
        max_clients: 4,
        ..Default::default()
    };
    let map = boxes::bsp_with_boxes("ledge", ents, &walls);
    let mut b = Bench::with_config(map, config, &[], false);
    for line in [
        "mp_freezetime 0",
        "bot_join_after_player 0",
        "bot_brain 1",
        "bot_add_ct",
    ] {
        let _ = b.server.console_command(line);
    }
    b.step(300);
    let bot = team(&mut b, Team::Ct)[0];
    let (up, down) = (Vec3::new(330.0, 0.0, 160.0), Vec3::new(-300.0, 0.0, 0.0));
    let mut ends = Vec::new();
    // The other order comes on different rungs, and in the air behind the last one.
    for high in [150.0, 170.0, 185.0, 192.0, 198.0, 204.0] {
        put(&mut b, bot, Vec3::new(0.0, 0.0, 37.0));
        assert_eq!(give(&mut b, bot, BotOrder::Go(up)), Ok(true));
        let climbs = until(&mut b, 12, |b| {
            let on = b.run(move |g, _| bots::bot_on_ladder(g.state(), bot));
            let at = place(b, bot);
            at.z > high && (on || at.x < 176.0)
        });
        if !climbs {
            continue;
        }
        assert_eq!(give(&mut b, bot, BotOrder::Go(down)), Ok(true));
        let mut lands = false;
        until(&mut b, 4, |b| {
            let at = place(b, bot);
            lands |= at.x > 160.0 && at.z < 198.0;
            lands || at.z < 100.0
        });
        ends.push((high, lands, place(&mut b, bot)));
    }
    assert!(ends.len() >= 4, "climbs too rarely: {ends:?}");
    assert!(ends.iter().all(|e| e.1), "{ends:?}");
}

/// A ladder that does not lead to where one wants to go, under a ceiling: who gets hold of it lets
/// go again and takes the stairs.
fn lets_go_of_a_pole(brain: u8) {
    let mut ents = vec![
        entity(&[("classname", "worldspawn")]),
        entity(&[("classname", "info_player_start"), ("origin", "300 0 36")]),
    ];
    // The pole with its ladder, the ceiling over it, and stairs to a platform.
    let mut walls = vec![
        (Vec3::new(4.0, -16.0, 0.0), Vec3::new(36.0, 16.0, 200.0)),
        (Vec3::new(0.0, -16.0, 0.0), Vec3::new(32.0, 16.0, 200.0)),
        (Vec3::new(-60.0, -60.0, 200.0), Vec3::new(90.0, 60.0, 216.0)),
    ];
    for step in 0..10 {
        let (x, z) = (-300.0 - 40.0 * step as f32, 16.0 * (step + 1) as f32);
        let end = if step == 9 { x - 240.0 } else { x - 40.0 };
        walls.push((Vec3::new(end, -100.0, 0.0), Vec3::new(x, 100.0, z)));
    }
    for i in 1..=walls.len() {
        let class = if i == 1 { "func_ladder" } else { "func_wall" };
        ents.push(entity(&[("classname", class), ("model", &format!("*{i}"))]));
    }
    let config = cs_engine::ServerConfig {
        max_clients: 4,
        ..Default::default()
    };
    let map = boxes::bsp_with_boxes("pole", ents, &walls);
    let mut b = Bench::with_config(map, config, &[], false);
    let _ = b.server.console_command(&format!("bot_brain {brain}"));
    for line in ["mp_freezetime 0", "bot_join_after_player 0", "bot_add_ct"] {
        let _ = b.server.console_command(line);
    }
    b.step(300);
    let bot = team(&mut b, Team::Ct)[0];
    put(&mut b, bot, Vec3::new(120.0, 0.0, 37.0));
    let there = Vec3::new(-800.0, 0.0, 160.0);
    assert_eq!(give(&mut b, bot, BotOrder::Go(there)), Ok(true));
    b.step(20);
    put(&mut b, bot, Vec3::new(51.0, 0.0, 100.0));
    let mut hung = 0;
    let arrives = until(&mut b, 25, |b| {
        hung += usize::from(b.run(move |g, _| bots::bot_on_ladder(g.state(), bot)));
        place(b, bot).distance(there + Vec3::Z * 36.0) < 90.0
    });
    let at = place(&mut b, bot);
    assert!(hung > 0, "it never had hold of the pole");
    assert!(
        arrives,
        "brain {brain} is at {at:.0}, {hung} looks on the pole"
    );
}

#[test]
fn the_classic_brain_lets_go_of_a_pole() {
    lets_go_of_a_pole(0);
}

#[test]
fn the_second_brain_lets_go_of_a_pole() {
    lets_go_of_a_pole(1);
}
