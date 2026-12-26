//! Shots, deaths and pickups of a game without plugins, against what the game sent and did for
//! the same commands before hooks could change the values of a call (recorded 2026-12-26 with the
//! tree before that change). Every byte a client gets counts, and what the players have left.
//!
//! A change of the game itself changes these lines, too. If it is meant, take over the lines the
//! failed test prints into `fixtures/no_plugins.txt`.

mod common;

use common::{Bench, commands_of, stub_spawns};
use cs_engine::{EdictId, EngineApi, GameDll};
use cs_game::CsGame;
use cs_game::player::{ArmorType, Team};
use cs_probe::capture::{CaptureWriter, Direction, read_capture};
use cs_proto48::delta::GoldSrcUserCmd;
use glam::Vec3;

const ATTACK: u16 = 1 << 0;
const ATTACK2: u16 = 1 << 11;

const BEFORE: &str = include_str!("fixtures/no_plugins.txt");

/// A server and every state its players went through: health, armour, money, frags and deaths.
struct Play {
    b: Bench,
    seen: Vec<String>,
}

fn floor(game: &mut CsGame, eng: &mut EngineApi<'_>) {
    let id = eng.create_entity("func_breakable").unwrap();
    let (low, high) = (
        Vec3::new(-900.0, -900.0, -16.0),
        Vec3::new(900.0, 900.0, 0.0),
    );
    eng.set_size(id, low, high);
    assert!(game.spawn_entity(eng, id, "func_breakable", &[]));
}

fn make(
    game: &mut CsGame,
    eng: &mut EngineApi<'_>,
    class: &str,
    at: Vec3,
    keys: &[(&str, &str)],
) -> EdictId {
    let id = eng.create_entity(class).unwrap();
    eng.set_origin(id, at);
    let keys: Vec<_> = keys
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    assert!(game.spawn_entity(eng, id, class, &keys));
    id
}

/// A counter-terrorist (the client, slot 0) at the middle of a floor, looking along x, and a
/// terrorist in armour `distance` in front.
fn arena(distance: f32) -> Play {
    let mut b = Bench::stub_slots(stub_spawns(), 3);
    b.run(move |game, eng| {
        game.seed_random(7);
        floor(game, eng);
        game.client_put_in_server(eng, 1);
        eng.test_set_client_active(1, true);
        assert!(game.spawn_player(eng, 0, Team::Ct, 0));
        assert!(game.spawn_player(eng, 1, Team::Terrorist, 0));
        game.end_freeze_period(eng);
        game.test_set_kevlar(1, ArmorType::VestHelm, 100.0);
        game.place_player(eng, 0, Vec3::new(0.0, 0.0, 36.1));
        game.place_player(eng, 1, Vec3::new(distance, 0.0, 36.1));
    });
    Play {
        b,
        seen: Vec::new(),
    }
}

/// `frames` frames in which the client holds `buttons` and the other player stands there.
fn hold(play: &mut Play, buttons: u16, frames: usize) {
    for _ in 0..frames {
        play.b.probe.queue_cmd(GoldSrcUserCmd {
            msec: 10,
            buttons,
            ..GoldSrcUserCmd::default()
        });
        let now = play.b.run(|game, eng| {
            commands_of(game, eng, 1, 1);
            let players = game.state().players.iter().flatten();
            let players = players.map(|p| {
                let score = format!("{}:{}", p.frags, p.deaths);
                format!("{} {} ${} {score}", p.health, p.armor, p.money)
            });
            players.collect::<Vec<_>>().join(", ")
        });
        if play.seen.last() != Some(&now) {
            play.seen.push(now);
        }
    }
}

/// The client gets `weapon` and fires it `shots` times.
fn shoot(play: &mut Play, weapon: &'static str, shots: usize, button: u16) {
    play.b.run(move |game, eng| {
        game.test_give_named_item(eng, 0, weapon);
        game.client_command(eng, 0, &[weapon.to_string()]);
    });
    hold(play, 0, 160);
    for _ in 0..shots {
        hold(play, button, 12);
        hold(play, 0, 30);
    }
}

/// What one scene sent, and the states of the players, in a line.
fn scene(name: &str, mut play: Play, acts: impl FnOnce(&mut Play)) -> String {
    let file = format!("no-plugins-{}-{name}.cap", std::process::id());
    let path = std::env::temp_dir().join(file);
    let capture = CaptureWriter::create(&path).unwrap();
    play.b.probe.set_capture(capture);
    acts(&mut play);
    hold(&mut play, 0, 60);
    assert!(play.b.probe.capture_error().is_none());
    let records = read_capture(&std::fs::read(&path).unwrap()).unwrap();
    let seen = play.seen.join(" > ");
    drop(play);
    let _ = std::fs::remove_file(&path);
    // FNV-1a, which is the same with every compiler.
    let (mut sum, mut bytes) = (0xcbf2_9ce4_8422_2325_u64, 0);
    for r in records.iter().filter(|r| r.dir == Direction::Received) {
        for byte in &r.data {
            sum = (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
        bytes += r.data.len();
    }
    format!("{name}: {bytes} bytes {sum:016x}; {seen}")
}

fn play_all() -> Vec<String> {
    let mut lines = Vec::new();
    for (weapon, distance, shots, button) in [
        ("weapon_ak47", 300.0, 3, ATTACK),
        ("weapon_m4a1", 700.0, 4, ATTACK),
        ("weapon_m3", 90.0, 2, ATTACK),
        ("weapon_awp", 500.0, 1, ATTACK),
        ("weapon_deagle", 200.0, 3, ATTACK),
        ("weapon_mp5navy", 250.0, 8, ATTACK),
        ("weapon_knife", 45.0, 3, ATTACK),
        ("weapon_knife", 45.0, 2, ATTACK2),
        ("weapon_hegrenade", 160.0, 1, ATTACK),
        ("weapon_flashbang", 160.0, 1, ATTACK),
    ] {
        let name = format!("{weapon}-{button}");
        lines.push(scene(&name, arena(distance), |p| {
            shoot(p, weapon, shots, button);
            hold(p, 0, 200);
        }));
    }
    lines.push(scene("damage", arena(100.0), |p| {
        // Fire, a fall, water, a blast, the own team's and one's own, down to a death.
        for (slot, attacker, damage, bits) in [
            (0, None, 7.0, 1 << 3),
            (0, None, 12.0, 1 << 5),
            (0, None, 5.0, 1 << 14),
            (1, Some(0), 40.0, 1 << 6),
            (0, Some(1), 30.0, 1 << 1),
            (1, Some(1), 10.0, 1 << 24),
            (1, None, 0.0, 0),
            (0, Some(1), 500.0, 1 << 1),
        ] {
            p.b.run(move |game, eng| {
                game.damage_player(eng, slot, attacker, damage, bits);
            });
            hold(p, 0, 40);
        }
        // The dead lie, and the corpse stays when the camera goes on.
        hold(p, 0, 500);
    }));
    lines.push(scene("headshot-and-kill", arena(100.0), |p| {
        p.b.run(|game, eng| {
            game.set_last_hit_group(1, 1);
            game.damage_player(eng, 1, Some(0), 400.0, 1 << 1);
        });
        hold(p, 0, 300);
        p.b.run(|game, eng| game.client_command(eng, 0, &["kill".to_string()]));
        hold(p, 0, 300);
    }));
    lines.push(scene("own-team", arena(100.0), |p| {
        p.b.run(|game, eng| {
            eng.set_cvar("mp_friendlyfire", "1");
            game.client_put_in_server(eng, 2);
            eng.test_set_client_active(2, true);
            assert!(game.spawn_player(eng, 2, Team::Ct, 0));
            game.place_player(eng, 2, Vec3::new(0.0, 100.0, 36.1));
            game.damage_player(eng, 2, Some(0), 60.0, 1 << 1);
            game.damage_player(eng, 2, Some(0), 300.0, 1 << 1);
        });
        hold(p, 0, 300);
    }));
    lines.push(scene("pickups", arena(100.0), |p| {
        p.b.run(|game, eng| {
            game.test_give_named_item(eng, 1, "weapon_ak47");
            game.client_command(eng, 1, &["drop".to_string()]);
        });
        hold(p, 0, 80);
        p.b.run(|game, eng| {
            while let Some(id) = eng.find_by_classname(None, "weaponbox") {
                let me = eng.client_edict(0);
                game.touch(eng, id, me);
                if eng.find_by_classname(None, "weaponbox") == Some(id) {
                    break;
                }
            }
            for (item, count) in [("1", "1"), ("6", "2"), ("15", "1"), ("16", "1")] {
                let at = Vec3::new(0.0, 300.0, 20.0);
                let keys = [("item", item), ("count", count)];
                let rack = make(game, eng, "armoury_entity", at, &keys);
                let me = eng.client_edict(0);
                game.touch(eng, rack, me);
            }
        });
        hold(p, 0, 120);
        shoot(p, "weapon_ak47", 2, ATTACK);
        hold(p, 0, 100);
    }));
    lines.push(scene("things", arena(300.0), |p| {
        p.b.run(|game, eng| {
            let hostage = make(
                game,
                eng,
                "hostage_entity",
                Vec3::new(100.0, 200.0, 1.0),
                &[],
            );
            let keys = [("health", "50"), ("material", "0")];
            let pane = make(
                game,
                eng,
                "func_breakable",
                Vec3::new(200.0, -200.0, 40.0),
                &keys,
            );
            let me = eng.client_edict(0);
            game.test_damage_entity(eng, pane, Some(me), 20.0, 1 << 1);
            game.test_damage_entity(eng, pane, Some(me), 60.0, 1 << 1);
            game.test_damage_entity(eng, hostage, Some(me), 30.0, 1 << 1);
            let door = make(
                game,
                eng,
                "func_door",
                Vec3::new(-300.0, 0.0, 40.0),
                &[("dmg", "9"), ("speed", "100"), ("wait", "-1")],
            );
            game.blocked(eng, door, me);
            game.touch(eng, door, me);
        });
        hold(p, 0, 200);
    }));
    lines
}

#[test]
fn without_plugins_nothing_has_changed() {
    let now = play_all();
    assert_eq!(now, play_all(), "the scenes are the same every time");
    let before: Vec<_> = BEFORE.lines().collect();
    assert!(now == before, "now:\n{}\nend", now.join("\n"));
}
