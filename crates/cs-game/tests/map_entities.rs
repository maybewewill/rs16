//! Map objects against retail `mp.dll` (build 10210): what each class does at its spawn, when it
//! is used and at a round restart. The ambient sound sequences are those an HLDS of that build
//! sent for the same map keys.

mod common;

use common::{Bench, entity, stub_spawns};
use cs_engine::consts::{
    EF_NODRAW, FL_ONGROUND, FL_WORLDBRUSH, SOLID_BBOX, SOLID_NOT, SOLID_TRIGGER,
};
use cs_engine::{EdictId, EngineApi, GameDll};
use cs_game::CsGame;
use cs_game::entity::{DispatchEvent, UseType};
use cs_game::player::Team;
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

fn bench(extra: Vec<cs_assets::bsp::Entity>) -> Bench {
    let mut map = stub_spawns();
    map.extend(extra);
    let map = cs_engine::ServerMap::stub_with_entities("test", map);
    let mut b = Bench::with_userinfo(map, 1, &[]);
    b.idle_cmds = true;
    b.step(4);
    b.run(|game, eng| {
        eng.set_cvar("sv_gravity", "0");
        eng.set_cvar("mp_freezetime", "0");
        game.restart_round_now(eng);
        assert!(game.spawn_player(eng, 0, Team::Ct, 0));
    });
    b.step(2);
    b
}

/// A brush entity of `size` as the engine's entity parser hands it to the game.
fn brush(
    game: &mut CsGame,
    eng: &mut EngineApi<'_>,
    class: &str,
    origin: Vec3,
    size: Vec3,
    keys: &[(&str, &str)],
) -> EdictId {
    let id = eng.create_entity(class).expect("free edict");
    eng.set_origin(id, origin);
    eng.set_size(id, Vec3::ZERO, size);
    let v = eng.ent_mut(id).unwrap();
    for (key, value) in keys {
        match *key {
            "targetname" => v.targetname = (*value).to_string(),
            "target" => v.target = (*value).to_string(),
            "spawnflags" => v.spawnflags = value.parse().unwrap(),
            "speed" => v.speed = value.parse().unwrap(),
            "dmg" => v.dmg = value.parse().unwrap(),
            _ => {}
        }
    }
    let keys: Vec<(String, String)> = keys
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    assert!(game.spawn_entity(eng, id, class, &keys), "spawn {class}");
    id
}

fn target(name: &str) -> cs_assets::bsp::Entity {
    entity(&[("classname", "test_target"), ("targetname", name)])
}

/// The use types the `test_target`s got since the last call.
fn uses(game: &mut CsGame) -> Vec<UseType> {
    std::mem::take(&mut game.state_mut().dispatch_log)
        .iter()
        .filter_map(|e| match e {
            DispatchEvent::Use { use_type, .. } => Some(*use_type),
            _ => None,
        })
        .collect()
}

fn count_uses(b: &mut Bench) -> usize {
    b.run(|game, _| uses(game).len())
}

fn named(eng: &EngineApi<'_>, name: &str) -> EdictId {
    cs_game::targets::find_by_targetname(eng, None, name).unwrap()
}

// ------------------------------------------------------------------ ambient_generic

/// (volume, attenuation, pitch, flags)
type Ambient = (u8, u8, u8, u8);

/// What an `ambient_generic` sends in the five seconds from each of two round restarts.
fn ambient_after_restarts(keys: &[(&str, &str)]) -> [Vec<Ambient>; 2] {
    let mut all = vec![
        ("classname", "ambient_generic"),
        ("message", "ambience/wind2.wav"),
    ];
    all.extend_from_slice(keys);
    let mut b = bench(vec![entity(&all)]);
    b.step(300);
    [(); 2].map(|()| {
        b.probe.clear_messages();
        b.run(|game, eng| game.restart_round_now(eng));
        b.step(500);
        b.probe
            .messages()
            .iter()
            .filter_map(|m| match m {
                SvcMessage::SpawnStaticSound(s) => {
                    Some((s.volume, s.attenuation, s.pitch, s.flags))
                }
                _ => None,
            })
            .collect()
    })
}

const STOPPED: Ambient = (0, 0, 0, 32);

#[test]
fn ambient_restart_stops_a_loop_and_starts_it_again() {
    // as_oilrig: a pitch that is not above 0 is 100.
    for sent in ambient_after_restarts(&[("health", "10"), ("spawnflags", "8"), ("pitch", "-35")]) {
        assert_eq!(sent, [STOPPED, (255, 51, 100, 0)]);
    }
}

#[test]
fn ambient_restart_of_a_sound_that_does_not_loop_only_stops_it() {
    for sent in ambient_after_restarts(&[("health", "9"), ("spawnflags", "34"), ("pitch", "100")]) {
        assert_eq!(sent, [STOPPED]);
    }
}

#[test]
fn ambient_fades_in_after_a_restart() {
    // cs_747 `jet`.
    let keys = [
        ("spawnflags", "1"),
        ("health", "10"),
        ("fadein", "40"),
        ("fadeout", "40"),
        ("lforate", "400"),
        ("pitch", "100"),
        ("pitchstart", "100"),
    ];
    for sent in ambient_after_restarts(&keys) {
        let mut want = vec![STOPPED, (0, 0, 100, 0)];
        want.extend([38, 76, 114, 155, 193, 232, 255].map(|vol| (vol, 0, 101, 64)));
        assert_eq!(sent, want);
    }
}

#[test]
fn ambient_that_starts_silent_fades_in_after_a_restart_too() {
    // de_torn `jetsound2`: start silent, but its think runs after the restart.
    let keys = [
        ("spawnflags", "56"),
        ("health", "10"),
        ("fadein", "30"),
        ("fadeout", "30"),
        ("pitch", "110"),
        ("pitchstart", "100"),
        ("targetname", "jet"),
    ];
    let keys: Vec<_> = keys.to_vec();
    for sent in ambient_after_restarts(&keys) {
        let mut want = vec![STOPPED];
        want.extend([43, 89, 135, 181, 224, 255].map(|vol| (vol, 51, 110, 64)));
        assert_eq!(sent, want);
    }
}

#[test]
fn ambient_random_lfo_moves_the_pitch() {
    // cs_747: `lfotype` 3 without a rate holds its first value.
    let keys = [
        ("spawnflags", "8"),
        ("health", "5"),
        ("lfotype", "3"),
        ("lfomodpitch", "20"),
        ("pitch", "100"),
        ("pitchstart", "100"),
    ];
    for sent in ambient_after_restarts(&keys) {
        assert_eq!(sent[..2], [STOPPED, (127, 51, 101, 0)]);
        assert!((24..=26).contains(&sent[2..].len()), "{}", sent.len());
        assert!(sent[2..].iter().all(|s| *s == (127, 51, 76, 128)));
    }
}

// ------------------------------------------------------------------ buttons

const BOX: Vec3 = Vec3::splat(16.0);

#[test]
fn button_fires_when_it_has_arrived() {
    let mut b = bench(vec![target("t")]);
    let button = b.run(|game, eng| {
        let keys = [("target", "t"), ("wait", "0.5"), ("speed", "20")];
        let id = brush(game, eng, "func_button", Vec3::ZERO, BOX, &keys);
        let p0 = eng.client_edict(0);
        game.test_use_entity_by(eng, id, p0);
        assert_eq!(uses(game), [], "nothing at the press");
        assert_eq!(eng.ent(id).unwrap().velocity, Vec3::new(20.0, 0.0, 0.0));
        id
    });
    // 16 - 2 - 4 (the lip) at 20 units a second.
    b.step(45);
    assert_eq!(count_uses(&mut b), 0, "on its way");
    b.step(10);
    b.run(move |game, eng| {
        assert_eq!(uses(game), [UseType::Toggle]);
        let v = eng.ent(button).unwrap();
        assert_eq!((v.origin.x, v.frame), (10.0, 1.0));
    });
    b.step(120);
    b.run(move |game, eng| {
        assert_eq!(uses(game), [], "the way back fires nothing");
        let v = eng.ent(button).unwrap();
        assert_eq!((v.origin.x, v.frame), (0.0, 0.0));
    });
}

#[test]
fn toggle_button_fires_again_when_it_is_out() {
    let mut b = bench(vec![target("t")]);
    // `SF_BUTTON_TOGGLE` | `SF_BUTTON_DONTMOVE`.
    let button = b.run(|game, eng| {
        let keys = [("target", "t"), ("spawnflags", "33")];
        let id = brush(game, eng, "func_button", Vec3::ZERO, BOX, &keys);
        game.test_use_entity_by(eng, id, eng.client_edict(0));
        assert_eq!(uses(game), [UseType::Toggle], "it stands there already");
        id
    });
    b.step(200);
    assert_eq!(count_uses(&mut b), 0, "a toggle button waits for a use");
    b.run(move |game, eng| {
        game.test_use_entity_by(eng, button, eng.client_edict(0));
        assert_eq!(uses(game), [UseType::Toggle], "ButtonBackHome");
        assert_eq!(eng.ent(button).unwrap().frame, 0.0);
    });
}

#[test]
fn shot_button_is_pressed_and_keeps_its_health() {
    let mut b = bench(vec![target("t")]);
    b.run(|game, eng| {
        let keys = [("target", "t"), ("health", "5"), ("spawnflags", "1")];
        let id = brush(game, eng, "func_button", Vec3::ZERO, BOX, &keys);
        assert_eq!(cs_game::entity::object_caps_of(eng, id), 0);
        let p0 = eng.client_edict(0);
        game.test_damage_entity(eng, id, Some(p0), 1.0, 2);
        assert_eq!(uses(game), [UseType::Toggle]);
        assert_eq!(eng.ent(id).unwrap().health, 5.0);
    });
}

#[test]
fn rot_button_without_distance_stands_still() {
    let mut b = bench(vec![target("t")]);
    b.run(|game, eng| {
        let id = brush(
            game,
            eng,
            "func_rot_button",
            Vec3::ZERO,
            BOX,
            &[("target", "t")],
        );
        game.test_use_entity_by(eng, id, eng.client_edict(0));
        assert_eq!(eng.ent(id).unwrap().avelocity, Vec3::ZERO);
        assert_eq!(uses(game), [UseType::Toggle]);
    });
}

#[test]
fn button_target_respects_the_use_type() {
    let mut b = bench(vec![target("t")]);
    b.run(|game, eng| {
        let keys = [("target", "t"), ("spawnflags", "1")];
        let id = brush(game, eng, "button_target", Vec3::ZERO, BOX, &keys);
        game.test_use_entity_typed(eng, id, UseType::Off);
        assert_eq!((eng.ent(id).unwrap().frame, uses(game).len()), (0.0, 0));
        game.test_use_entity_typed(eng, id, UseType::On);
        assert_eq!(eng.ent(id).unwrap().frame, 1.0);
        assert_eq!(uses(game), [UseType::On]);
    });
}

// ------------------------------------------------------------------ brushes

#[test]
fn start_on_fan_turns_after_one_and_a_half_seconds() {
    let mut b = bench(vec![]);
    let fan = b.run(|game, eng| {
        let keys = [("spawnflags", "1"), ("speed", "180")];
        brush(game, eng, "func_rotating", Vec3::ZERO, BOX, &keys)
    });
    b.step(145);
    b.run(move |_, eng| assert_eq!(eng.ent(fan).unwrap().avelocity, Vec3::ZERO));
    b.step(10);
    b.run(move |_, eng| {
        assert_eq!(eng.ent(fan).unwrap().avelocity, Vec3::new(0.0, 180.0, 0.0));
    });
}

#[test]
fn momentary_door_goes_where_it_is_told_in_a_tenth_of_a_second() {
    let mut b = bench(vec![entity(&[
        ("classname", "test_target"),
        ("target", "door"),
        ("targetname", "wheel"),
        ("fires", "1"),
    ])]);
    b.run(|game, eng| {
        let size = Vec3::new(66.0, 32.0, 32.0);
        let door = brush(
            game,
            eng,
            "momentary_door",
            Vec3::ZERO,
            size,
            &[("targetname", "door")],
        );
        game.test_use_entity(eng, door);
        assert_eq!(eng.ent(door).unwrap().velocity, Vec3::ZERO, "only USE_SET");
        let wheel = named(eng, "wheel");
        cs_game::targets::fire_targets(
            game.state_mut(),
            eng,
            "door",
            Some(wheel),
            Some(wheel),
            UseType::Set,
            0.5,
        );
        // Half of 64 units.
        assert_eq!(eng.ent(door).unwrap().velocity, Vec3::new(320.0, 0.0, 0.0));
    });
}

#[test]
fn pushable_stands_a_unit_up_and_floats_by_its_size() {
    // cs_havana: HLDS has z + 1, SOLID_BBOX and `skin` 5 for a crate of this footprint.
    let mut b = bench(vec![]);
    b.run(|game, eng| {
        let keys = [("buoyancy", "20"), ("friction", "50"), ("size", "3")];
        let size = Vec3::new(24.0, 24.0, 40.0);
        let id = brush(game, eng, "func_pushable", Vec3::ZERO, size, &keys);
        let v = eng.ent(id).unwrap();
        assert_eq!((v.origin.z, v.solid, v.skin), (1.0, SOLID_BBOX, 5));
    });
}

#[test]
fn rain_is_a_trigger_brush() {
    let mut b = bench(vec![]);
    b.run(|game, eng| {
        for class in ["env_rain", "env_snow", "func_rain", "func_snow"] {
            let id = brush(game, eng, class, Vec3::ZERO, BOX, &[]);
            let v = eng.ent(id).unwrap();
            assert_eq!(v.solid, SOLID_TRIGGER, "{class}");
            assert_ne!(v.effects & EF_NODRAW, 0, "{class}");
        }
    });
}

// ------------------------------------------------------------------ plats and trains

#[test]
fn plat_is_called_by_its_trigger_and_not_by_its_brush() {
    let mut b = bench(vec![]);
    let plat = b.run(|game, eng| {
        let size = Vec3::new(128.0, 128.0, 16.0);
        let at = Vec3::new(0.0, 0.0, 500.0);
        let id = brush(game, eng, "func_plat", at, size, &[("height", "100")]);
        assert_eq!(eng.ent(id).unwrap().origin.z, 400.0);
        let trigger = eng
            .entity_ids()
            .into_iter()
            .find(|&e| {
                eng.ent(e)
                    .is_some_and(|v| v.solid == SOLID_TRIGGER && v.origin == at)
            })
            .expect("CPlatTrigger");
        let t = eng.ent(trigger).unwrap();
        assert_eq!(t.mins, Vec3::new(25.0, 25.0, -84.0));
        assert_eq!(t.maxs, Vec3::new(153.0, 153.0, 24.0));
        let p0 = eng.client_edict(0);
        game.touch(eng, id, p0);
        game.test_use_entity(eng, id);
        assert_eq!(eng.ent(id).unwrap().velocity, Vec3::ZERO);
        game.touch(eng, trigger, p0);
        // The default speed.
        assert_eq!(eng.ent(id).unwrap().velocity.z, 150.0);
        id
    });
    b.step(75);
    b.run(move |_, eng| assert_eq!(eng.ent(plat).unwrap().origin.z, 500.0));
    // Down again 3 s after it arrived.
    b.step(310);
    b.run(move |_, eng| assert_eq!(eng.ent(plat).unwrap().velocity.z, -150.0));
}

#[test]
fn named_plat_waits_at_the_top_for_one_use() {
    let mut b = bench(vec![]);
    let plat = b.run(|game, eng| {
        let keys = [("targetname", "lift"), ("height", "50")];
        let id = brush(game, eng, "func_plat", Vec3::ZERO, BOX, &keys);
        assert_eq!(eng.ent(id).unwrap().origin.z, 0.0);
        game.test_use_entity(eng, id);
        assert_eq!(eng.ent(id).unwrap().velocity.z, -150.0);
        id
    });
    b.step(100);
    b.run(move |game, eng| {
        game.test_use_entity(eng, plat);
        let v = eng.ent(plat).unwrap();
        assert_eq!((v.origin.z, v.velocity), (-50.0, Vec3::ZERO));
    });
}

#[test]
fn platrot_turns_on_its_way() {
    let mut b = bench(vec![]);
    let plat = b.run(|game, eng| {
        let keys = [
            ("targetname", "lift"),
            ("height", "150"),
            ("rotation", "90"),
        ];
        let id = brush(game, eng, "func_platrot", Vec3::ZERO, BOX, &keys);
        assert_eq!(eng.ent(id).unwrap().angles.y, 90.0, "at the top");
        game.test_use_entity(eng, id);
        assert_eq!(eng.ent(id).unwrap().avelocity, Vec3::new(0.0, -90.0, 0.0));
        id
    });
    b.step(110);
    b.run(move |_, eng| {
        let v = eng.ent(plat).unwrap();
        assert_eq!((v.angles, v.avelocity), (Vec3::ZERO, Vec3::ZERO));
        assert_eq!(v.origin.z, -150.0);
    });
}

/// Three nodes 200 units apart along +Y, the second with a message and its own speed.
fn track() -> Vec<cs_assets::bsp::Entity> {
    let node = |name: &str, next: &str, at: &str, more: &[(&str, &str)]| {
        let mut keys = vec![
            ("classname", "path_track"),
            ("targetname", name),
            ("target", next),
            ("origin", at),
        ];
        keys.extend_from_slice(more);
        entity(&keys)
    };
    let second = [("message", "passed"), ("spawnflags", "2"), ("speed", "100")];
    vec![
        node("n1", "n2", "0 0 0", &[]),
        node("n2", "n3", "0 200 0", &second),
        node("n3", "", "0 400 0", &[("netname", "end")]),
        target("passed"),
        target("end"),
    ]
}

fn spawn_train(b: &mut Bench, keys: &'static [(&'static str, &'static str)]) -> EdictId {
    b.run(|game, eng| {
        let mut all = vec![("targetname", "tt"), ("target", "n1"), ("wheels", "100")];
        all.extend_from_slice(keys);
        let id = brush(game, eng, "func_tracktrain", Vec3::splat(900.0), BOX, &all);
        assert_eq!(eng.ent(id).unwrap().speed, 0.0);
        id
    })
}

#[test]
fn tracktrain_finds_its_path_and_takes_the_speed_of_the_nodes() {
    let mut b = bench(track());
    // de_survivor's flags: no control by players, passable.
    let keys = &[
        ("speed", "240"),
        ("startspeed", "240"),
        ("spawnflags", "10"),
    ];
    let train = spawn_train(&mut b, keys);
    // `Find` a tenth of a second after the spawn, `Next` as long after it.
    b.step(25);
    b.run(move |_, eng| {
        let v = eng.ent(train).unwrap();
        assert_eq!(v.angles.y, 270.0, "it points west");
        assert_eq!(v.speed, 240.0);
        let off = v.velocity - Vec3::new(0.0, 240.0, 0.0);
        assert!(off.length() < 0.01, "{} at {}", v.velocity, v.origin);
    });
    // It looks a tenth of a second ahead, so it has passed the second node a little early.
    b.step(80);
    b.run(move |game, eng| {
        assert_eq!(uses(game), [UseType::Toggle], "the node's message");
        assert_eq!(eng.ent(train).unwrap().speed, 100.0, "the node's speed");
    });
    b.step(260);
    b.run(move |game, eng| {
        assert_eq!(uses(game), [UseType::Toggle], "the end's netname");
        let v = eng.ent(train).unwrap();
        assert_eq!((v.speed, v.velocity), (0.0, Vec3::ZERO));
        assert!((v.origin - Vec3::new(0.0, 400.0, 0.0)).length() < 1.0);
        game.restart_round_now(eng);
    });
    // `Restart`: `Find` again a tenth of a second later.
    b.step(20);
    b.run(move |_, eng| {
        let v = eng.ent(train).unwrap();
        assert!(v.origin.y < 60.0, "{}", v.origin);
        assert_eq!(v.speed, 240.0);
    });
}

#[test]
fn tracktrain_set_use_changes_the_speed_by_quarters() {
    let mut b = bench(track());
    let train = spawn_train(&mut b, &[("speed", "200")]);
    b.step(15);
    b.run(move |game, eng| {
        assert_eq!(eng.ent(train).unwrap().speed, 0.0, "no startspeed");
        for (value, speed) in [(1.0, 50.0), (1.0, 100.0), (-1.0, 50.0), (-1.0, 0.0)] {
            cs_game::targets::fire_targets(
                game.state_mut(),
                eng,
                "tt",
                None,
                None,
                UseType::Set,
                value,
            );
            assert_eq!(eng.ent(train).unwrap().speed, speed);
        }
        game.test_use_entity_typed(eng, train, UseType::Off);
        assert_eq!(eng.ent(train).unwrap().speed, 0.0);
        game.test_use_entity_typed(eng, train, UseType::On);
        assert_eq!(eng.ent(train).unwrap().speed, 200.0);
    });
}

#[test]
fn tracktrain_blocked_pushes_without_damage() {
    let mut b = bench(track());
    let train = spawn_train(&mut b, &[("speed", "200"), ("dmg", "30")]);
    b.run(move |game, eng| {
        let p0 = eng.client_edict(0);
        let at = eng.ent(train).unwrap().origin;
        eng.set_origin(p0, at + Vec3::new(50.0, 0.0, 0.0));
        let v = eng.ent_mut(p0).unwrap();
        v.flags &= !FL_ONGROUND;
        let health = v.health;
        game.blocked(eng, train, p0);
        let v = eng.ent(p0).unwrap();
        assert_eq!(v.health, health);
        assert_eq!(v.velocity, Vec3::new(30.0, 0.0, 0.0));
    });
}

#[test]
fn path_track_use_switches_it_off_and_a_train_stops_before_it() {
    let mut b = bench(track());
    b.run(|game, eng| {
        let node = named(eng, "n2");
        game.test_use_entity_typed(eng, node, UseType::On);
        assert_eq!(eng.ent(node).unwrap().spawnflags & 1, 0);
        game.test_use_entity(eng, node);
        assert_eq!(eng.ent(node).unwrap().spawnflags & 1, 1);
    });
    let train = spawn_train(&mut b, &[("speed", "200"), ("startspeed", "200")]);
    b.step(50);
    b.run(move |_, eng| {
        let v = eng.ent(train).unwrap();
        assert_eq!((v.origin, v.speed), (Vec3::ZERO, 0.0));
    });
}

#[test]
fn traincontrols_hand_over_their_box_and_go() {
    let mut b = bench(track());
    let train = spawn_train(&mut b, &[("speed", "200")]);
    b.run(move |game, eng| {
        let at = eng.ent(train).unwrap().origin + Vec3::new(0.0, 100.0, 0.0);
        brush(
            game,
            eng,
            "func_traincontrols",
            at,
            BOX,
            &[("target", "tt")],
        );
    });
    b.step(3);
    b.run(move |_, eng| {
        assert!(eng.find_by_classname(None, "func_traincontrols").is_none());
        let p0 = eng.client_edict(0);
        let at = eng.ent(train).unwrap().origin;
        eng.set_origin(p0, at + Vec3::splat(8.0));
        assert!(!cs_game::entity::on_controls_of(eng, train, p0));
        eng.set_origin(p0, at + Vec3::new(8.0, 108.0, 8.0));
        assert!(cs_game::entity::on_controls_of(eng, train, p0));
    });
}

// ------------------------------------------------------------------ points

#[test]
fn glow_keeps_the_render_keys_of_the_map() {
    let mut b = bench(vec![entity(&[
        ("classname", "env_glow"),
        ("targetname", "glow"),
        ("model", "sprites/glow01.spr"),
        ("rendermode", "3"),
    ])]);
    b.run(|_, eng| {
        let v = eng.ent(named(eng, "glow")).unwrap();
        assert_eq!((v.rendermode, v.renderamt, v.scale), (3, 0, 0.0));
        assert_eq!(v.rendercolor, [0, 0, 0]);
    });
}

/// The lamps of de_aztec, de_airstrip and de_chateau: nothing else precaches their sprite.
#[test]
fn glow_shows_a_sprite_that_only_the_map_names() {
    let mut b = bench(vec![entity(&[
        ("classname", "env_glow"),
        ("targetname", "glow"),
        ("model", "sprites/glow02.spr"),
        ("rendermode", "3"),
        ("renderamt", "200"),
        ("scale", "1"),
    ])]);
    b.run(|_, eng| {
        let v = eng.ent(named(eng, "glow")).unwrap();
        assert_eq!(v.model, "sprites/glow02.spr");
        assert_eq!(eng.model_name(v.modelindex), Some("sprites/glow02.spr"));
    });
}

#[test]
fn light_ignores_a_use_for_the_state_it_has() {
    let mut b = bench(vec![entity(&[
        ("classname", "light"),
        ("targetname", "lamp"),
        ("style", "33"),
    ])]);
    b.probe.clear_messages();
    let styles = |b: &Bench| -> Vec<String> {
        b.probe
            .messages()
            .iter()
            .filter_map(|m| match m {
                SvcMessage::LightStyle { index: 33, pattern } => Some(pattern.clone()),
                _ => None,
            })
            .collect()
    };
    for (use_type, want) in [
        (UseType::On, &[][..]),
        (UseType::Off, &["a"][..]),
        (UseType::Off, &["a"][..]),
        (UseType::Toggle, &["a", "m"][..]),
    ] {
        b.run(move |game, eng| {
            let lamp = named(eng, "lamp");
            game.test_use_entity_typed(eng, lamp, use_type);
        });
        b.step(3);
        assert_eq!(styles(&b), want, "{use_type:?}");
    }
}

#[test]
fn relay_and_counter_fire_as_the_original() {
    let mut b = bench(vec![
        target("t"),
        entity(&[
            ("classname", "trigger_relay"),
            ("targetname", "relay"),
            ("target", "t"),
            ("triggerstate", "0"),
        ]),
        entity(&[
            ("classname", "trigger_counter"),
            ("targetname", "counter"),
            ("target", "t"),
            ("count", "2"),
        ]),
    ]);
    b.run(|game, eng| {
        uses(game);
        let relay = named(eng, "relay");
        let p0 = eng.client_edict(0);
        game.test_use_entity_by(eng, relay, p0);
        // `CTriggerRelay::Use` (`0x100B5FB0`) is its own activator.
        let log = std::mem::take(&mut game.state_mut().dispatch_log);
        assert!(
            matches!(log[..], [DispatchEvent::Use { use_type: UseType::Off, activator, .. }]
                if activator == Some(relay)),
            "{log:?}"
        );
        let counter = named(eng, "counter");
        game.test_use_entity_by(eng, counter, p0);
        assert_eq!(uses(game), []);
        game.test_use_entity_by(eng, counter, p0);
        assert_eq!(uses(game), [UseType::Toggle]);
    });
}

#[test]
fn gravity_trigger_sets_the_gravity_of_players_only() {
    let mut b = bench(vec![target("t")]);
    b.run(|game, eng| {
        let id = brush(
            game,
            eng,
            "trigger_gravity",
            Vec3::ZERO,
            BOX,
            // `SF_TRIGGER_NOCLIENTS` means nothing to `GravityTouch` (`0x100B2D70`).
            &[("gravity", "0.5"), ("spawnflags", "2")],
        );
        let (p0, other) = (eng.client_edict(0), named(eng, "t"));
        let before = eng.ent(other).unwrap().gravity;
        game.touch(eng, id, p0);
        game.touch(eng, id, other);
        assert_eq!(eng.ent(p0).unwrap().gravity, 0.5);
        assert_eq!(eng.ent(other).unwrap().gravity, before);
    });
}

// ------------------------------------------------------------------ sounds of movers

/// The sound indices sent since the messages were last cleared.
fn sounds(b: &Bench) -> Vec<u16> {
    b.probe
        .messages()
        .iter()
        .filter_map(|m| match m {
            SvcMessage::Sound(s) => Some(s.sound_index),
            _ => None,
        })
        .collect()
}

#[test]
fn a_door_without_sound_keys_plays_null_and_never_its_noise_keys() {
    let mut b = bench(vec![]);
    let (door, null) = b.run(|game, eng| {
        let keys = [
            ("speed", "100"),
            ("wait", "-1"),
            ("noise1", "doors/doormove3.wav"),
        ];
        let id = brush(game, eng, "func_door", Vec3::ZERO, BOX, &keys);
        (id, eng.precache_sound("common/null.wav").unwrap())
    });
    b.step(3);
    b.probe.clear_messages();
    b.run(move |game, eng| game.test_use_entity(eng, door));
    b.step(40);
    // At the start, the stop of the moving sound on arrival, and the arrival itself.
    let sent = sounds(&b);
    assert_eq!(sent.iter().filter(|s| **s == null).count(), 3, "{sent:?}");
    assert_eq!(sent.len(), 3, "{sent:?}");
}

// ------------------------------------------------------------------ effects for the screen

fn user_messages(b: &Bench) -> Vec<CsUserMsg> {
    b.probe
        .messages()
        .iter()
        .filter_map(|m| match m {
            SvcMessage::UserMsg { decoded, .. } => Some(decoded.clone()),
            _ => None,
        })
        .collect()
}

/// Uses `name` for the player, with it standing on the ground, and returns what was sent.
fn screen(b: &mut Bench, name: &'static str, by_player: bool) -> Vec<CsUserMsg> {
    b.probe.clear_messages();
    b.run(move |game, eng| {
        let p0 = eng.client_edict(0);
        eng.ent_mut(p0).unwrap().flags |= FL_ONGROUND;
        let id = named(eng, name);
        if by_player {
            game.test_use_entity_by(eng, id, p0);
        } else {
            game.test_use_entity(eng, id);
        }
    });
    b.step(3);
    user_messages(b)
}

#[test]
fn shake_sends_what_the_map_says_in_fixed_point() {
    let mut b = bench(vec![
        entity(&[
            ("classname", "env_shake"),
            ("targetname", "shake"),
            ("spawnflags", "1"),
            ("amplitude", "2.5"),
            ("frequency", "3.7"),
            ("duration", "1.3"),
        ]),
        entity(&[("classname", "env_shake"), ("targetname", "nothing")]),
    ]);
    let sent = screen(&mut b, "shake", true);
    let want = CsUserMsg::ScreenShake {
        amplitude: 10240,
        duration: 5324,
        frequency: 947,
    };
    assert!(sent.contains(&want), "{sent:?}");
    let sent = screen(&mut b, "nothing", true);
    assert!(
        !sent
            .iter()
            .any(|m| matches!(m, CsUserMsg::ScreenShake { .. })),
        "no keys: no amplitude"
    );
}

#[test]
fn fade_has_no_defaults_and_only_one_needs_a_player() {
    let mut b = bench(vec![entity(&[
        ("classname", "env_fade"),
        ("targetname", "fade"),
        ("spawnflags", "4"),
        ("holdtime", "0.3"),
        ("rendercolor", "10 20 30"),
        ("renderamt", "40"),
    ])]);
    let fades = |sent: Vec<CsUserMsg>| -> Vec<CsUserMsg> {
        sent.into_iter()
            .filter(|m| matches!(m, CsUserMsg::ScreenFade { .. }))
            .collect()
    };
    assert_eq!(fades(screen(&mut b, "fade", false)), []);
    let want = CsUserMsg::ScreenFade {
        duration: 0,
        hold_time: 1228,
        flags: 1,
        color: [10, 20, 30, 40],
    };
    assert_eq!(fades(screen(&mut b, "fade", true)), [want]);
}

#[test]
fn message_once_goes_away_for_good() {
    let mut b = bench(vec![entity(&[
        ("classname", "env_message"),
        ("targetname", "message"),
        ("message", "HELLO"),
        ("spawnflags", "1"),
    ])]);
    let sent = screen(&mut b, "message", false);
    let shown = |m: &CsUserMsg| matches!(m, CsUserMsg::HudText { text, .. } if text == "HELLO");
    assert_eq!(sent.iter().filter(|m| shown(m)).count(), 1, "{sent:?}");
    b.run(|game, eng| {
        game.restart_round_now(eng);
        assert!(eng.find_by_classname(None, "env_message").is_none());
    });
}

// ------------------------------------------------------------------ game_*

#[test]
fn game_counter_fires_at_its_health_and_starts_over() {
    let mut b = bench(vec![
        target("t"),
        entity(&[
            ("classname", "game_counter"),
            ("targetname", "count"),
            ("target", "t"),
            ("frags", "1"),
            ("health", "3"),
            ("spawnflags", "2"),
        ]),
    ]);
    b.run(|game, eng| {
        uses(game);
        let id = named(eng, "count");
        for _ in 0..2 {
            game.test_use_entity(eng, id);
            assert_eq!(uses(game), []);
            game.test_use_entity(eng, id);
            assert_eq!(uses(game), [UseType::Toggle]);
        }
        game.test_use_entity_typed(eng, id, UseType::Off);
        assert_eq!(eng.ent(id).unwrap().frags, 0.0);
    });
}

#[test]
fn game_score_stops_at_nothing_without_its_negative_flag() {
    let mut b = bench(vec![
        entity(&[
            ("classname", "game_score"),
            ("targetname", "stop"),
            ("points", "-5"),
        ]),
        entity(&[
            ("classname", "game_score"),
            ("targetname", "below"),
            ("points", "-5"),
            ("spawnflags", "1"),
        ]),
    ]);
    b.run(|game, eng| {
        let p0 = eng.client_edict(0);
        let frags = |game: &CsGame| game.state().players[0].as_ref().unwrap().frags;
        game.state_mut().players[0].as_mut().unwrap().frags = 2;
        let (stop, below) = (named(eng, "stop"), named(eng, "below"));
        game.test_use_entity_by(eng, stop, p0);
        assert_eq!(frags(game), 0);
        game.test_use_entity_by(eng, below, p0);
        assert_eq!(frags(game), -5);
        game.test_use_entity_by(eng, stop, p0);
        assert_eq!(frags(game), -5, "already below 0");
    });
}

#[test]
fn game_player_hurt_heals_with_a_negative_damage() {
    let mut b = bench(vec![
        entity(&[
            ("classname", "game_player_hurt"),
            ("targetname", "heal"),
            ("dmg", "-30"),
        ]),
        entity(&[("classname", "game_player_hurt"), ("targetname", "none")]),
    ]);
    b.run(|game, eng| {
        let p0 = eng.client_edict(0);
        game.state_mut().players[0].as_mut().unwrap().health = 50.0;
        let (heal, none) = (named(eng, "heal"), named(eng, "none"));
        game.test_use_entity_by(eng, heal, p0);
        // Without the key it does nothing.
        game.test_use_entity_by(eng, none, p0);
        assert_eq!(game.state().players[0].as_ref().unwrap().health, 80.0);
    });
}

// ------------------------------------------------------------------ masters, managers, trains

#[test]
fn a_master_that_is_none_or_missing_locks_nothing() {
    let mut b = bench(vec![target("t")]);
    b.run(|game, eng| {
        let p0 = eng.client_edict(0);
        for master in ["nobody", "t"] {
            uses(game);
            let keys = [("target", "t"), ("master", master)];
            let id = brush(game, eng, "trigger_multiple", Vec3::ZERO, BOX, &keys);
            game.touch(eng, id, p0);
            assert_eq!(uses(game), [UseType::Toggle], "{master}");
        }
    });
}

#[test]
fn trigger_once_is_gone_for_the_rest_of_the_map() {
    let mut b = bench(vec![target("t")]);
    b.run(|game, eng| {
        let p0 = eng.client_edict(0);
        let id = brush(
            game,
            eng,
            "trigger_once",
            Vec3::ZERO,
            BOX,
            &[("target", "t")],
        );
        game.touch(eng, id, p0);
        assert_eq!(uses(game).len(), 1);
    });
    b.step(20);
    b.run(|game, eng| {
        game.restart_round_now(eng);
        assert!(eng.find_by_classname(None, "trigger_once").is_none());
    });
}

#[test]
fn multi_manager_goes_on_through_a_round_restart() {
    let mut b = bench(vec![
        target("t"),
        target("delay"),
        entity(&[
            ("classname", "multi_manager"),
            ("targetname", "mm"),
            ("t", "0.5"),
            // Not a key of the class: a target like any other.
            ("delay", "0.4"),
        ]),
    ]);
    b.run(|game, eng| {
        let id = named(eng, "mm");
        game.test_use_entity(eng, id);
        game.restart_round_now(eng);
        uses(game);
    });
    b.step(60);
    assert_eq!(count_uses(&mut b), 2, "`CMultiManager` has no `Restart`");
}

#[test]
fn trigger_auto_looks_at_its_global_state_once() {
    let mut b = bench(vec![
        target("t"),
        entity(&[
            ("classname", "env_global"),
            ("globalstate", "on"),
            ("initialstate", "1"),
            ("spawnflags", "1"),
        ]),
        entity(&[
            ("classname", "trigger_auto"),
            ("globalstate", "on"),
            ("target", "t"),
            ("triggerstate", "2"),
        ]),
        entity(&[
            ("classname", "trigger_auto"),
            ("globalstate", "off"),
            ("target", "t"),
        ]),
    ]);
    b.step(20);
    b.run(|game, eng| {
        assert_eq!(uses(game), [UseType::Toggle]);
        game.restart_round_now(eng);
    });
    b.step(20);
    assert_eq!(count_uses(&mut b), 0, "not in a new round");
}

#[test]
fn an_armoury_item_is_a_point() {
    // de_storm: `CArmoury::Spawn` (`0x100C0F90`) sets its model after its size, and a studio
    // model has no size.
    let mut b = bench(vec![entity(&[
        ("classname", "armoury_entity"),
        ("targetname", "gun"),
        ("item", "4"),
    ])]);
    b.run(|_, eng| {
        let v = eng.ent(named(eng, "gun")).unwrap();
        assert_eq!((v.mins, v.maxs), (Vec3::ZERO, Vec3::ZERO));
        assert_eq!(v.solid, SOLID_TRIGGER);
    });
}

// ------------------------------------------------------------------ the rest of the map classes

#[test]
fn conveyor_is_part_of_the_world_and_a_visual_one_has_no_contents() {
    // `CFuncConveyor::Spawn` runs `CFuncWall::Spawn` first; "not solid" also clears `skin`.
    let mut b = bench(vec![]);
    b.run(|game, eng| {
        let id = brush(game, eng, "func_conveyor", Vec3::ZERO, BOX, &[]);
        assert_ne!(eng.ent(id).unwrap().flags & FL_WORLDBRUSH, 0);

        let id = eng.create_entity("func_conveyor").unwrap();
        eng.set_size(id, Vec3::ZERO, BOX);
        let v = eng.ent_mut(id).unwrap();
        v.spawnflags = 2;
        v.skin = -3;
        assert!(game.spawn_entity(eng, id, "func_conveyor", &[]));
        let v = eng.ent(id).unwrap();
        assert_eq!((v.solid, v.skin), (SOLID_NOT, 0));
    });
}

#[test]
fn breakable_without_a_health_key_has_none() {
    let mut b = bench(vec![]);
    b.run(|game, eng| {
        let id = brush(game, eng, "func_breakable", Vec3::ZERO, BOX, &[]);
        assert_eq!(eng.ent(id).unwrap().health, 0.0);
    });
}

#[test]
fn camera_is_transparent_and_holds_its_player() {
    let mut b = bench(vec![
        target("t"),
        entity(&[
            ("classname", "trigger_camera"),
            ("targetname", "cam"),
            ("target", "t"),
            ("wait", "1"),
            ("origin", "0 0 200"),
        ]),
    ]);
    b.run(|game, eng| {
        let (cam, p0) = (named(eng, "cam"), eng.client_edict(0));
        assert_eq!(eng.ent(cam).unwrap().effects & EF_NODRAW, 0);
        game.test_use_entity_by(eng, cam, p0);
        // "pev->maxspeed = 0.001".
        assert_eq!(eng.ent(p0).unwrap().max_speed, 0.001);
        // Without `EF_NODRAW` the client gets the entity it looks through.
        assert_eq!(eng.ent(cam).unwrap().effects & EF_NODRAW, 0);
    });
    b.step(150);
    b.run(|_, eng| assert!(eng.ent(eng.client_edict(0)).unwrap().max_speed > 100.0));
}

#[test]
fn beam_without_a_width_key_has_none() {
    // `m_boltWidth` has no default.
    let mut b = bench(vec![
        entity(&[("classname", "info_target"), ("targetname", "a")]),
        entity(&[
            ("classname", "info_target"),
            ("targetname", "b"),
            ("origin", "0 0 64"),
        ]),
        entity(&[
            ("classname", "env_beam"),
            ("targetname", "beam"),
            ("LightningStart", "a"),
            ("LightningEnd", "b"),
            ("texture", "sprites/laserbeam.spr"),
        ]),
    ]);
    b.run(|_, eng| assert_eq!(eng.ent(named(eng, "beam")).unwrap().scale, 0.0));
}

#[test]
fn button_sounds_12_and_13_are_the_latches() {
    for (number, name) in [
        ("12", "buttons/latchlocked1.wav"),
        ("13", "buttons/latchunlocked1.wav"),
    ] {
        // In the map: sounds can only be precached while it loads.
        let mut b = bench(vec![entity(&[
            ("classname", "func_button"),
            ("targetname", "button"),
            ("sounds", number),
            ("spawnflags", "1"),
        ])]);
        b.probe.clear_messages();
        let sound = b.run(|game, eng| {
            let id = named(eng, "button");
            game.test_use_entity_by(eng, id, eng.client_edict(0));
            eng.sound_index(name)
        });
        b.step(3);
        assert!(sound.is_some(), "{name}");
        assert_eq!(sounds(&b).first().copied(), sound, "{name}");
    }
}

#[test]
fn plat_and_button_without_sound_keys_play_null() {
    for class in ["func_plat", "func_button"] {
        let mut b = bench(vec![]);
        let (id, null) = b.run(move |game, eng| {
            let keys = [("targetname", "x"), ("height", "50"), ("spawnflags", "0")];
            let id = brush(game, eng, class, Vec3::ZERO, BOX, &keys);
            (id, eng.precache_sound("common/null.wav").unwrap())
        });
        b.step(3);
        b.probe.clear_messages();
        b.run(move |game, eng| game.test_use_entity_by(eng, id, eng.client_edict(0)));
        b.step(3);
        assert!(sounds(&b).contains(&null), "{class}: {:?}", sounds(&b));
    }
}
