//! The bodies when the game goes back in time.

use std::f32::consts::FRAC_PI_2;

use cs_mod_sdk::mock::MockEntity;
use cs_mod_sdk::{Entity, LiveValue, MockHostBridge};
use glam::Vec3;
use physics::body::Form;
use physics::world::{Look, NewBody, World};

fn handle(index: u16) -> Entity {
    Entity(5 << 16 | i64::from(index))
}

fn body(form: Form, half: Vec3, mass: f32, waits: bool) -> NewBody {
    NewBody {
        form,
        at: Vec3::new(0.0, 0.0, 500.0),
        angles: Vec3::ZERO,
        half,
        mass,
        look: Look {
            model: "models/physics/crate.mdl".to_string(),
            metal: false,
        },
        waits,
    }
}

/// A new body, with the entity that has this index.
fn add(host: &mut MockHostBridge, world: &mut World, index: u16, new: NewBody) -> u32 {
    let made = Ok(handle(index).into());
    host.live_answers.insert("ent_create".to_string(), made);
    let id = world.add(new);
    world.frame(host, 0.01);
    assert_eq!(world.entity(id), index);
    id
}

/// An entity as the server brings it back.
fn put(host: &mut MockHostBridge, index: u16, speed: Vec3, turns: Vec3) -> LiveValue {
    let e = handle(index);
    let angles = [0.0, 90.0, 0.0];
    e.set(host, "angles", angles).unwrap();
    e.set(host, "avelocity", turns.to_array()).unwrap();
    let there = MockEntity {
        index,
        classname: "physics_body".to_string(),
        health: 0.0,
        origin: [10.0, 20.0, 30.0],
        velocity: speed.to_array(),
        flags: 0,
    };
    host.entities.insert(index, there);
    e.into()
}

#[test]
fn bodies_are_again_what_their_entities_were() {
    let (mut host, mut world) = (MockHostBridge::default(), World::default());
    let half = Vec3::new(14.0, 14.0, 20.0);
    // The server gives the numbers as it likes.
    let domino = body(Form::Box, Vec3::new(4.0, 16.0, 32.0), 15.0, true);
    assert_eq!(add(&mut host, &mut world, 41, domino), 1);
    let barrel = body(Form::Barrel, half, 45.0, false);
    assert_eq!(add(&mut host, &mut world, 40, barrel), 2);
    let late = body(Form::Box, half, 45.0, false);
    assert_eq!(add(&mut host, &mut world, 43, late), 3);
    assert!(world.remove(2));

    // Then there were only the first two, and an entity that is not from here.
    let (speed, turns) = (Vec3::new(300.0, 0.0, 50.0), Vec3::new(0.0, 90.0, 0.0));
    let then = vec![
        put(&mut host, 40, speed, turns),
        put(&mut host, 41, Vec3::ZERO, Vec3::ZERO),
        put(&mut host, 42, speed, turns),
    ];
    let then = Ok(LiveValue::List(then));
    host.live_answers.insert("ents_by_class".to_string(), then);
    world.go_back(&mut host);

    assert_eq!(world.count(), 2);
    assert_eq!([40, 41, 42, 43].map(|e| world.body_of(e)), [2, 1, 0, 0]);
    assert_eq!([1, 2, 3].map(|b| world.entity(b)), [41, 40, 0]);
    let barrel = world.sim.body(2).unwrap();
    assert_eq!(barrel.form, Form::Barrel);
    assert_eq!(barrel.half, half);
    assert_eq!(barrel.at, Vec3::new(10.0, 20.0, 30.0));
    assert!((barrel.inv_mass - 1.0 / 45.0).abs() < 1e-6);
    assert_eq!(barrel.vel, speed);
    assert!((barrel.spin - Vec3::Z * FRAC_PI_2).length() < 1e-3);
    // Nobody has touched the domino yet.
    assert!(barrel.awake && !world.sim.body(1).unwrap().awake);
    // What comes after it is not mixed up with a body of the time that is gone.
    let late = body(Form::Box, half, 45.0, false);
    assert_eq!(world.add(late), 4);
}
