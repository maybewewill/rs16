mod common;

use common::{Bench, entity, stub_spawns};
use cs_engine::{EdictId, GameDll, ServerMap};
use cs_game::player::Team;
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

#[test]
fn player_pushes_and_rides_func_pushable() {
    let mut entities = stub_spawns();
    entities.push(entity(&[
        ("classname", "func_pushable"),
        ("targetname", "crate1"),
        ("origin", "46 0 36"),
        ("friction", "100"),
    ]));
    let mut b = Bench::with_userinfo(ServerMap::stub_with_entities("test", entities), 2, &[]);
    b.idle_cmds = true;
    b.step(4);
    let crate_id = b.run(|game, eng| {
        let floor = eng.create_entity("func_breakable").unwrap();
        eng.set_size(
            floor,
            Vec3::new(-500.0, -500.0, -16.0),
            Vec3::new(500.0, 500.0, 0.0),
        );
        assert!(game.spawn_entity(eng, floor, "func_breakable", &[]));

        let id = eng.find_by_classname(None, "func_pushable").unwrap();
        eng.set_size(
            id,
            Vec3::new(-24.0, -24.0, -36.0),
            Vec3::new(24.0, 24.0, 36.0),
        );
        eng.set_origin(id, Vec3::new(46.0, 0.0, 36.0));
        game.spawn_player(eng, 0, Team::Ct, 0);
        game.end_freeze_period(eng);
        game.place_player(eng, 0, Vec3::new(0.0, 0.0, 36.0));
        id
    });
    b.idle_cmds = false;

    let start_crate_x = b.run(move |_, eng| eng.ent(crate_id).unwrap().origin.x);
    let walk_cmd = GoldSrcUserCmd {
        msec: 10,
        forwardmove: 250.0,
        viewangles: Vec3::ZERO,
        ..GoldSrcUserCmd::default()
    };
    for _ in 0..45 {
        b.probe.queue_cmd(walk_cmd.clone());
        b.step(1);
    }

    let pushed_x = b.run(move |_, eng| eng.ent(crate_id).unwrap().origin.x);
    assert!(
        pushed_x > start_crate_x + 2.0,
        "pushable crate should slide forward when pushed: start={start_crate_x}, now={pushed_x}"
    );

    // Standing on top of the crate carries the player on it without pushing it sideways.
    b.run(move |game, eng| {
        if let Some(v) = eng.ent_mut(crate_id) {
            v.velocity = Vec3::ZERO;
        }
        eng.set_origin(crate_id, Vec3::new(200.0, 0.0, 36.0));
        game.place_player(eng, 0, Vec3::new(200.0, 0.0, 108.0));
    });
    let before_top = b.run(move |_, eng| eng.ent(crate_id).unwrap().origin.x);
    for _ in 0..10 {
        b.probe.queue_cmd(GoldSrcUserCmd {
            msec: 10,
            ..GoldSrcUserCmd::default()
        });
        b.step(1);
    }
    let after_top = b.run(move |_, eng| eng.ent(crate_id).unwrap().origin.x);
    assert!(
        (after_top - before_top).abs() < 0.01,
        "standing on top should not push crate sideways: {before_top} vs {after_top}"
    );
}

#[test]
fn player_rides_func_plat_and_func_train() {
    // 1. `func_plat` lifts a standing player smoothly up to pos1.
    let map = ServerMap::stub_with_entities("test", stub_spawns());
    let mut b = Bench::with_userinfo(map, 2, &[]);
    b.idle_cmds = true;
    b.step(4);
    let plat_id = b.run(|game, eng| {
        // Its trigger takes the size the brush has at the spawn.
        let id = eng.create_entity("func_plat").unwrap();
        eng.set_origin(id, Vec3::new(0.0, 0.0, 200.0));
        eng.set_size(
            id,
            Vec3::new(-64.0, -64.0, -16.0),
            Vec3::new(64.0, 64.0, 0.0),
        );
        eng.ent_mut(id).unwrap().speed = 200.0;
        let keys = [("speed", "200"), ("height", "200"), ("wait", "2")]
            .map(|(k, v)| (k.to_string(), v.to_string()));
        assert!(game.spawn_entity(eng, id, "func_plat", &keys));
        game.spawn_player(eng, 0, Team::Ct, 0);
        game.end_freeze_period(eng);
        game.place_player(eng, 0, Vec3::new(0.0, 0.0, 36.0));
        id
    });
    // Step with idle commands so CategorizePosition lands player onto the plat and triggers it.
    b.step(60);
    let (plat_z, player_z) = b.run(move |_, eng| {
        let pz = eng.ent(plat_id).unwrap().origin.z;
        let cz = eng.ent(eng.client_edict(0)).unwrap().origin.z;
        (pz, cz)
    });
    assert!(
        plat_z > 50.0,
        "plat should rise from z=0 toward z=200 (got {plat_z})"
    );
    assert!(
        player_z > 86.0,
        "player riding plat should rise with it (got {player_z})"
    );

    // 2. `func_train` drives between `path_corner` waypoints and carries a riding player.
    let mut train_ents = stub_spawns();
    train_ents.push(entity(&[
        ("classname", "path_corner"),
        ("targetname", "p1"),
        ("target", "p2"),
        // The middle of the train, which is 16 units high, its top at 0.
        ("origin", "0 0 -8"),
    ]));
    train_ents.push(entity(&[
        ("classname", "path_corner"),
        ("targetname", "p2"),
        ("target", "p1"),
        ("origin", "300 0 -8"),
    ]));
    train_ents.push(entity(&[
        ("classname", "func_train"),
        ("target", "p1"),
        ("speed", "200"),
        ("origin", "0 0 0"),
    ]));
    let mut tb = Bench::with_userinfo(ServerMap::stub_with_entities("test", train_ents), 2, &[]);
    tb.idle_cmds = true;
    tb.step(4);
    let train_id = tb.run(|game, eng| {
        let id = eng.find_by_classname(None, "func_train").unwrap();
        eng.set_size(
            id,
            Vec3::new(-64.0, -64.0, -16.0),
            Vec3::new(64.0, 64.0, 0.0),
        );
        game.spawn_player(eng, 0, Team::Ct, 0);
        game.end_freeze_period(eng);
        // Out of the way of the train.
        game.place_player(eng, 0, Vec3::new(0.0, 400.0, 36.0));
        id
    });
    // The train started by itself at the map start: the player gets on when it leaves `p1`.
    let boarded = (0..600).any(|_| {
        tb.run(move |game, eng| {
            let train = eng.ent(train_id).unwrap();
            let leaves = train.origin.x.abs() < 8.0 && train.velocity.x > 0.0;
            if leaves {
                let top = train.origin + Vec3::new(0.0, 0.0, 36.0);
                game.place_player(eng, 0, top);
            }
            leaves
        })
    });
    assert!(boarded, "func_train should come back to its first corner");
    tb.step(50);
    let (train_x, rider_x) = tb.run(move |_, eng| {
        (
            eng.ent(train_id).unwrap().origin.x,
            eng.ent(eng.client_edict(0)).unwrap().origin.x,
        )
    });
    assert!(
        train_x > 40.0,
        "func_train should travel along path_corner toward x=300 (got {train_x})"
    );
    assert!(
        rider_x > 40.0,
        "player standing on train should be carried (got {rider_x})"
    );
}

#[test]
fn player_is_carried_by_func_conveyor() {
    let mut entities = stub_spawns();
    entities.push(entity(&[
        ("classname", "func_conveyor"),
        ("angles", "0 0 0"),
        ("speed", "150"),
        ("origin", "0 0 0"),
    ]));
    let mut b = Bench::with_userinfo(ServerMap::stub_with_entities("test", entities), 2, &[]);
    b.idle_cmds = true;
    b.step(4);
    b.run(|game, eng| {
        let id = eng.find_by_classname(None, "func_conveyor").unwrap();
        eng.set_size(
            id,
            Vec3::new(-256.0, -64.0, -16.0),
            Vec3::new(256.0, 64.0, 0.0),
        );
        eng.set_origin(id, Vec3::ZERO);
        game.spawn_player(eng, 0, Team::Ct, 0);
        game.end_freeze_period(eng);
        game.place_player(eng, 0, Vec3::new(0.0, 0.0, 36.0));
    });
    b.step(40);
    let x = b.run(|_, eng| eng.ent(eng.client_edict(0)).unwrap().origin.x);
    assert!(
        x > 20.0,
        "conveyor should carry standing player along +x (got {x})"
    );
}

const JUMP: u16 = 1 << 1;
const FORWARD: u16 = 1 << 3;
const BACK: u16 = 1 << 4;
const USE: u16 = 1 << 5;
const LEFT: u16 = 1 << 9;

/// A player on a train of 200 units a second that stands on a straight track, with a
/// `func_traincontrols` over the half of it with x above 0 if `controls`.
fn on_a_train(controls: bool) -> (Bench, EdictId) {
    let track = |name: &str, next: &str, origin: &str| {
        let keys = [
            ("classname", "path_track"),
            ("targetname", name),
            ("target", next),
            ("origin", origin),
        ];
        entity(&keys)
    };
    let mut entities = stub_spawns();
    entities.extend([track("t1", "t2", "0 0 0"), track("t2", "", "4000 0 0")]);
    let map = ServerMap::stub_with_entities("test", entities);
    let mut b = Bench::with_userinfo(map, 2, &[]);
    b.idle_cmds = true;
    b.step(4);
    let train = b.run(move |game, eng| {
        let id = eng.create_entity("func_tracktrain").unwrap();
        let (low, high) = (Vec3::new(-64.0, -64.0, -16.0), Vec3::new(64.0, 64.0, 0.0));
        eng.set_size(id, low, high);
        let v = eng.ent_mut(id).unwrap();
        (v.target, v.targetname) = ("t1".into(), "train".into());
        let keys = [("speed", "200"), ("height", "0"), ("wheels", "50")];
        let keys = keys.map(|(k, v)| (k.to_string(), v.to_string()));
        assert!(game.spawn_entity(eng, id, "func_tracktrain", &keys));
        if controls {
            let id = eng.create_entity("func_traincontrols").unwrap();
            let (low, high) = (Vec3::new(0.0, -64.0, 0.0), Vec3::new(64.0, 64.0, 72.0));
            eng.set_size(id, low, high);
            eng.ent_mut(id).unwrap().target = "train".into();
            assert!(game.spawn_entity(eng, id, "func_traincontrols", &[]));
        }
        id
    });
    // It looks for its first track by itself.
    b.step(60);
    b.run(move |game, eng| {
        game.spawn_player(eng, 0, Team::Ct, 0);
        game.end_freeze_period(eng);
        let top = eng.ent(train).unwrap().origin + Vec3::new(0.0, 0.0, 36.0);
        game.place_player(eng, 0, top);
    });
    b.step(120);
    b.idle_cmds = false;
    (b, train)
}

/// Presses `buttons` for one command: whether the player drives, the speed of the train and
/// where the player is.
fn press(b: &mut Bench, train: EdictId, buttons: u16) -> (bool, f32, Vec3) {
    for buttons in [buttons, 0, 0] {
        b.probe.queue_cmd(GoldSrcUserCmd {
            msec: 10,
            buttons,
            ..GoldSrcUserCmd::default()
        });
        b.step(1);
    }
    b.run(move |_, eng| {
        let player = eng.ent(eng.client_edict(0)).unwrap();
        let drives = player.flags & (1 << 24) != 0;
        (drives, eng.ent(train).unwrap().speed, player.origin)
    })
}

/// The gears the client was told since `from` messages.
fn gears(b: &Bench, from: usize) -> Vec<u8> {
    let messages = b.messages();
    let gears = messages[from..].iter().filter_map(|m| match m {
        CsUserMsg::Train(gear) => Some(*gear),
        _ => None,
    });
    gears.collect()
}

#[test]
fn a_player_at_its_controls_drives_a_func_tracktrain() {
    let (mut b, train) = on_a_train(false);
    let (drives, speed, start) = press(&mut b, train, FORWARD);
    assert!(!drives && speed == 0.0, "nobody drives yet: {speed}");
    let told = b.messages().len();
    let (drives, speed, _) = press(&mut b, train, USE);
    assert!(drives && speed == 0.0, "the use key takes the controls");
    let sample = b.run(|_, eng| eng.sound_index("plats/train_use1.wav"));
    let sample = sample.expect("the server lists the sound of the controls");
    let heard =
        b.probe.messages().iter().filter(
            |m| matches!(m, SvcMessage::Sound(s) if s.sound_index == sample && s.channel == 3),
        );
    assert_eq!(heard.count(), 1, "the sound of the controls");
    // A quarter of the speed with every press, up to the whole.
    let speeds: Vec<f32> = (0..5).map(|_| press(&mut b, train, FORWARD).1).collect();
    assert_eq!(speeds, [50.0, 100.0, 150.0, 200.0, 200.0]);
    assert_eq!(gears(&b, told), [1, 2, 3, 4, 4, 4]);
    for _ in 0..20 {
        press(&mut b, train, 0);
    }
    let told = b.messages().len();
    let (drives, speed, at) = press(&mut b, train, LEFT);
    assert!(drives && speed == 200.0, "a step aside changes nothing");
    assert!(at.x > start.x + 60.0, "the train takes its driver along");
    let speeds: Vec<f32> = (0..5).map(|_| press(&mut b, train, BACK).1).collect();
    assert_eq!(speeds, [150.0, 100.0, 50.0, 0.0, -50.0]);
    assert_eq!(gears(&b, told), [4, 3, 2, 1, 5]);
    let told = b.messages().len();
    assert!(!press(&mut b, train, USE).0, "the key leaves the controls");
    assert_eq!(gears(&b, told), [0]);
    let (drives, speed, _) = press(&mut b, train, FORWARD);
    assert!(!drives && speed == -50.0, "the train goes on by itself");
}

#[test]
fn a_jump_dead_controls_and_death_end_the_driving() {
    let (mut b, train) = on_a_train(false);
    assert!(!press(&mut b, train, USE | JUMP).0, "not with a jump");
    b.idle_cmds = true;
    b.step(120);
    b.idle_cmds = false;
    assert!(press(&mut b, train, USE).0);
    assert!(!press(&mut b, train, JUMP).0, "a jump");
    b.idle_cmds = true;
    b.step(120);
    b.idle_cmds = false;
    assert!(press(&mut b, train, USE).0);
    let told = b.messages().len();
    b.run(move |_, eng| eng.ent_mut(train).unwrap().spawnflags |= 2);
    assert!(!press(&mut b, train, 0).0, "controls that are dead");
    assert_eq!(gears(&b, told), [0]);
    assert!(!press(&mut b, train, USE).0, "nobody gets those");
    b.run(move |_, eng| eng.ent_mut(train).unwrap().spawnflags &= !2);
    assert!(press(&mut b, train, USE).0);
    common::command(&mut b, 0, "kill");
    assert!(!press(&mut b, train, 0).0, "the dead do not drive");
}

#[test]
fn func_traincontrols_says_where_the_driver_stands() {
    let (mut b, train) = on_a_train(true);
    let place = |b: &mut Bench, x: f32| {
        b.run(move |game, eng| {
            let top = eng.ent(train).unwrap().origin + Vec3::new(0.0, 0.0, 36.0);
            // The train looks to the west: its front is at the negative side.
            game.place_player(eng, 0, top + Vec3::new(x, 0.0, 0.0));
        });
        b.idle_cmds = true;
        b.step(60);
        b.idle_cmds = false;
    };
    place(&mut b, 30.0);
    assert!(!press(&mut b, train, USE).0, "outside of the controls");
    place(&mut b, -30.0);
    assert!(press(&mut b, train, USE).0, "at the controls");
}

/// Corners in a ring without any way between them: the original goes round until its stack is full.
/// Ours goes on with the map, and the train with its next corner when there is one.
#[test]
fn a_train_without_a_way_does_not_stop_the_server() {
    let corner = |name, target, spawnflags| {
        entity(&[
            ("classname", "path_corner"),
            ("targetname", name),
            ("target", target),
            ("spawnflags", spawnflags),
            ("origin", "100 0 0"),
        ])
    };
    // To itself, and two that send it to each other at once (2: teleport).
    for ring in [
        vec![corner("a", "a", "0")],
        vec![corner("a", "b", "2"), corner("b", "a", "2")],
    ] {
        let train = entity(&[
            ("classname", "func_train"),
            ("target", "a"),
            ("speed", "200"),
        ]);
        let things = [stub_spawns(), ring, vec![train]].concat();
        let mut b = Bench::on(ServerMap::stub_with_entities("test", things));
        b.step(100);
        let (at, again) = b.run(|_, eng| {
            let id = eng.find_by_classname(None, "func_train").unwrap();
            let train = eng.ent(id).unwrap();
            (train.origin, train.nextthink > train.ltime)
        });
        assert_eq!(at, Vec3::new(100.0, 0.0, 0.0));
        assert!(again);
    }
}
