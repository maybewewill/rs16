//! Bots hear what a person hears at the same place, and no more: `1000 / attenuation` units.

use cs_bot::tactics::SoundKind;
use cs_engine::EngineApi;
use cs_game::bot_orders::BotOrder;
use cs_game::weapons::WeaponId;
use cs_game::{CsGame, bots};
use cs_proto48::delta::GoldSrcUserCmd;
use glam::Vec3;

use super::common::{Bench, run_cmd};
use super::{Team, field, give, put, team};

/// One command of the person.
fn press(g: &mut CsGame, eng: &mut EngineApi<'_>, buttons: u16) {
    let me = eng.client_edict(0);
    eng.ent_mut(me).unwrap().button = i32::from(buttons);
    let cmd = GoldSrcUserCmd {
        buttons,
        msec: 10,
        ..Default::default()
    };
    run_cmd(g, eng, 0, &cmd, 0);
}

/// The person of this server is a terrorist behind the long wall, one bot listens on this side.
fn quiet_field() -> (Bench, u8) {
    let mut b = field(1, 1, 0);
    b.run(|g, eng| {
        assert!(g.spawn_player(eng, 0, Team::Terrorist, 0));
        g.end_freeze_period(eng);
        press(g, eng, 0);
    });
    b.step(200);
    let bot = team(&mut b, Team::Ct)[0];
    put(&mut b, bot, Vec3::new(-560.0, 0.0, 37.0));
    put(&mut b, 0, Vec3::new(240.0, 0.0, 37.0));
    assert_eq!(give(&mut b, bot, BotOrder::Hold(None)), Ok(true));
    b.step(200);
    (b, bot)
}

/// One shot of the person, with or without a silencer.
fn shoot(b: &mut Bench, class: &'static str, id: WeaponId, silencer: i32) {
    b.run(move |g, eng| {
        // The gun before this one is in the way.
        for old in g.carried_weapons(0) {
            g.drop_weapon_with_life(eng, 0, old, 0.1);
        }
        assert!(g.test_give_named_item(eng, 0, class));
        g.select_weapon(eng, 0, id);
        let w = g.weapon_mut(0, id).expect("carried");
        (w.weapon_state, w.next_primary_attack, w.clip) = (silencer, 0.0, 7);
        g.set_next_attack(0, 0.0);
        press(g, eng, 1);
        assert_eq!(g.weapon_mut(0, id).unwrap().clip, 6, "{class} did not fire");
    });
}

#[test]
fn a_shot_reaches_as_far_as_players_hear_it() {
    let (mut b, _) = quiet_field();
    let mut wrong = Vec::new();
    for (class, id, silencer, far) in [
        ("weapon_usp", WeaponId::Usp, 0, 1250.0),
        ("weapon_usp", WeaponId::Usp, 1, 500.0),
        ("weapon_m4a1", WeaponId::M4a1, 0, 1923.0),
        ("weapon_m4a1", WeaponId::M4a1, 4, 714.0),
        ("weapon_tmp", WeaponId::Tmp, 0, 625.0),
        ("weapon_ak47", WeaponId::Ak47, 0, 2500.0),
        ("weapon_m3", WeaponId::M3, 0, 2083.0),
    ] {
        // The one before is forgotten.
        b.step(400);
        shoot(&mut b, class, id, silencer);
        let heard = b.run(|g, _| bots::sounds(g.state()));
        let shots: Vec<f32> = heard
            .iter()
            .filter(|s| s.0 == SoundKind::Gunfire)
            .map(|s| s.1)
            .collect();
        if shots.len() != 1 || (shots[0] - far).abs() > 1.0 {
            wrong.push((class, silencer, far, shots));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Where a bot looks in the seconds after a shot 800 units away, behind a wall.
fn looks(shot: Option<(&'static str, WeaponId, i32)>) -> Vec<u32> {
    let (mut b, bot) = quiet_field();
    if let Some((class, id, silencer)) = shot {
        shoot(&mut b, class, id, silencer);
    } else {
        b.step(1);
    }
    (0..100)
        .map(|_| {
            b.step(3);
            let yaw = b.run(move |_, eng| eng.ent(eng.client_edict(bot)).unwrap().v_angle.y);
            yaw.to_bits()
        })
        .collect()
}

#[test]
fn a_silencer_keeps_a_far_shot_from_bots() {
    let nothing = looks(None);
    let loud = looks(Some(("weapon_ak47", WeaponId::Ak47, 0)));
    assert!(nothing != loud, "it hears a rifle");
    for silent in [
        ("weapon_usp", WeaponId::Usp, 1),
        ("weapon_m4a1", WeaponId::M4a1, 4),
    ] {
        assert!(looks(Some(silent)) == nothing, "{silent:?} was heard");
    }
}
