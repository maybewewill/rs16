//! Entities of the game that a body moves: against a small server that moves them as the real one.

use std::collections::BTreeMap;

use cs_mod_sdk::{Entity, HostBridge, LiveValue};
use glam::Vec3;
use physics::angles::turn_of;
use physics::calls::{Limits, answer};
use physics::taken::{Fit, Taken};
use physics::world::{NOCLIP, ON_GROUND, TOSS, World};

const FRAME: f32 = 0.01;
const LIMITS: Limits = Limits { bodies: 120 };
/// The numbers of the calls.
const REMOVE: i32 = 8;
const CLEAR: i32 = 9;
const ADOPT: i32 = 17;
const RELEASE: i32 = 18;
const REACH: i32 = 20;

#[derive(Debug, Clone, Default)]
struct Ent {
    serial: i64,
    origin: Vec3,
    angles: Vec3,
    velocity: Vec3,
    avelocity: Vec3,
    movetype: i32,
    flags: i32,
}

/// A floor at z = 0 and a wall at x = 200.
#[derive(Default)]
struct Server {
    ents: BTreeMap<u16, Ent>,
    sounds: Vec<String>,
}

impl Server {
    fn with_gun(index: u16, origin: [f32; 3], velocity: [f32; 3]) -> Self {
        let mut server = Self::default();
        server.gun(index, origin, velocity);
        server
    }

    fn gun(&mut self, index: u16, origin: [f32; 3], velocity: [f32; 3]) {
        let gun = Ent {
            serial: 7,
            origin: origin.into(),
            angles: Vec3::Y * 30.0,
            velocity: velocity.into(),
            movetype: TOSS,
            flags: 1 << 3,
            ..Ent::default()
        };
        self.ents.insert(index, gun);
    }

    /// The same frame for the module and for the entities.
    fn run(&mut self, world: &mut World, seconds: f32) {
        for _ in 0..(seconds / FRAME) as usize {
            world.frame(self, FRAME);
            for e in self.ents.values_mut().filter(|e| e.movetype == NOCLIP) {
                e.origin += e.velocity * FRAME;
                e.angles += e.avelocity * FRAME;
            }
        }
    }

    fn of(&mut self, handle: &LiveValue) -> Option<&mut Ent> {
        let LiveValue::Entity(handle) = handle else {
            return None;
        };
        let e = self.ents.get_mut(&((handle & 0xffff) as u16));
        e.filter(|e| e.serial == handle >> 16)
    }

    fn set(&mut self, handle: &LiveValue, field: &LiveValue, value: &LiveValue) -> bool {
        let Some(e) = self.of(handle) else {
            return false;
        };
        match (field, value) {
            (LiveValue::Text(name), LiveValue::Vec3(v)) => {
                let v = Vec3::from(*v);
                match name.as_str() {
                    "origin" => e.origin = v,
                    "angles" => e.angles = v,
                    "velocity" => e.velocity = v,
                    "avelocity" => e.avelocity = v,
                    _ => panic!("sets {name}"),
                }
            }
            (LiveValue::Text(name), LiveValue::Int(n)) if name == "movetype" => {
                e.movetype = *n as i32;
            }
            other => panic!("sets {other:?}"),
        }
        true
    }
}

fn trace(from: Vec3, to: Vec3) -> LiveValue {
    let (mut part, mut normal) = (1.0, Vec3::ZERO);
    let walls = [
        (from.z, to.z, Vec3::Z),
        (200.0 - from.x, 200.0 - to.x, Vec3::NEG_X),
    ];
    for (start, end, way) in walls {
        if end < 0.0 && start / (start - end) < part {
            (part, normal) = ((start / (start - end)).max(0.0), way);
        }
    }
    let inside = from.z < 0.0 || from.x > 200.0;
    let vec = |v: Vec3| LiveValue::Vec3(v.to_array());
    LiveValue::List(vec![
        LiveValue::Float(part),
        vec(from + (to - from) * part + normal * 0.03),
        vec(normal),
        LiveValue::None,
        LiveValue::Int(0),
        LiveValue::Int(0),
        LiveValue::Int(inside.into()),
    ])
}

impl HostBridge for Server {
    fn time_ms(&self) -> i64 {
        0
    }
    fn print_all(&mut self, text: &str) {
        panic!("{text}");
    }
    fn center_print(&mut self, _: Option<u8>, _: &str) {}
    fn say_text(&mut self, _: Option<u8>, _: &str) {}
    fn show_menu(&mut self, _: u8, _: u16, _: i8, _: &str) {}
    fn set_health(&mut self, _: u16, _: f32) {}
    fn storage_get(&self, _: &str) -> Option<String> {
        None
    }
    fn storage_set(&mut self, _: &str, _: &str) {}
    fn send_custom_usermsg(&mut self, _: Option<u8>, _: &str, _: &[u8]) {}

    fn ent_get_origin(&self, index: u16) -> Option<[f32; 3]> {
        self.ents.get(&index).map(|e| e.origin.to_array())
    }
    fn ent_get_velocity(&self, index: u16) -> Option<[f32; 3]> {
        self.ents.get(&index).map(|e| e.velocity.to_array())
    }
    fn ent_get_flags(&self, index: u16) -> i32 {
        self.ents.get(&index).map_or(0, |e| e.flags)
    }
    fn ent_set_flags(&mut self, index: u16, flags: u32) -> i32 {
        if let Some(e) = self.ents.get_mut(&index) {
            e.flags = flags as i32;
        }
        0
    }
    fn emit_sound(&mut self, _: u16, _: u8, sample: &str, _: f32) -> i32 {
        self.sounds.push(sample.to_string());
        0
    }

    fn live(&mut self, name: &str, args: &[LiveValue]) -> Result<LiveValue, String> {
        let vec = |v: Vec3| LiveValue::Vec3(v.to_array());
        Ok(match (name, args) {
            ("ent_handle", [LiveValue::Int(index)]) => match self.ents.get(&(*index as u16)) {
                Some(e) => LiveValue::Entity(e.serial << 16 | index),
                None => LiveValue::None,
            },
            ("ent_valid", [e]) => LiveValue::Int(self.of(e).is_some().into()),
            ("ents_by_class", _) => LiveValue::List(Vec::new()),
            ("ent_model_box", _) => {
                let corners = [[-3.0, -4.5, -0.1], [2.5, 4.6, 0.7]];
                LiveValue::List(corners.map(LiveValue::Vec3).to_vec())
            }
            ("ent_get", [e, LiveValue::Text(field)]) => {
                let e = self.of(e).ok_or("it is gone")?;
                match field.as_str() {
                    "origin" => vec(e.origin),
                    "angles" => vec(e.angles),
                    "velocity" => vec(e.velocity),
                    "avelocity" => vec(e.avelocity),
                    "movetype" => LiveValue::Int(e.movetype.into()),
                    _ => panic!("asks for {field}"),
                }
            }
            ("ent_set", [e, field, value]) => {
                self.set(e, field, value);
                LiveValue::None
            }
            ("ents_set", [LiveValue::List(fields), LiveValue::List(rows)]) => {
                let mut gone = Vec::new();
                for row in rows {
                    let LiveValue::List(row) = row else { panic!() };
                    let pairs = fields.iter().zip(&row[1..]);
                    if !pairs.fold(true, |there, (field, value)| {
                        self.set(&row[0], field, value) && there
                    }) {
                        gone.push(row[0].clone());
                    }
                }
                LiveValue::List(gone)
            }
            ("trace_lines", [LiveValue::List(lines), ..]) => {
                let line = |line: &LiveValue| match line {
                    LiveValue::List(ends) => match ends[..] {
                        [LiveValue::Vec3(from), LiveValue::Vec3(to)] => {
                            trace(from.into(), to.into())
                        }
                        _ => panic!("{ends:?}"),
                    },
                    _ => panic!("{line:?}"),
                };
                LiveValue::List(lines.iter().map(line).collect())
            }
            ("contents_at", [LiveValue::List(places)]) => {
                LiveValue::List(vec![LiveValue::Int(-1); places.len()])
            }
            _ => panic!("{name} {args:?}"),
        })
    }
}

/// A rifle that lies askew in its model.
fn rifle(index: u16) -> Taken {
    let (mins, maxs) = (Vec3::new(-18.5, -3.6, -0.5), Vec3::new(18.2, 8.0, 2.0));
    Taken {
        index,
        fit: Fit::new(mins, maxs, -75.0),
        sound: "items/weapondrop1.wav".to_string(),
    }
}

/// How high the lowest corner of the picture of a rifle is.
fn low(e: &Ent) -> f32 {
    let turn = turn_of(e.angles) * turn_of(Vec3::Y * -75.0);
    let corner = |n: i32| {
        let pick = |bit: i32, low: f32, high: f32| if n >> bit & 1 == 0 { low } else { high };
        turn * Vec3::new(pick(0, -18.5, 18.2), pick(1, -3.6, 8.0), pick(2, -0.5, 2.0))
    };
    (0..8)
        .map(|n| e.origin.z + corner(n).z)
        .fold(f32::MAX, f32::min)
}

#[test]
fn a_dropped_gun_flies_lands_and_lies_on_the_floor() {
    let mut server = Server::with_gun(66, [0.0, 0.0, 36.0], [400.0, 0.0, 0.0]);
    let mut world = World::new();
    let body = world.adopt(rifle(66), 14.0);
    assert_eq!((world.body_of(66), world.moving()), (body, 1));
    // What is done to it before the server knows is not lost.
    world.sim.body_mut(body).unwrap().spin = Vec3::new(4.0, 7.0, 2.0);
    server.run(&mut world, 0.1);
    let gun = server.ents[&66].clone();
    assert_eq!(
        (gun.movetype, gun.flags),
        (NOCLIP, 1 << 3),
        "nobody gets it in the air"
    );
    assert!(
        gun.origin.x > 30.0 && gun.avelocity.length() > 100.0,
        "{gun:?}"
    );
    server.run(&mut world, 5.0);
    let gun = server.ents[&66].clone();
    assert_eq!(
        (world.moving(), gun.velocity, gun.avelocity),
        (0, Vec3::ZERO, Vec3::ZERO)
    );
    assert_eq!(gun.flags, 1 << 3 | ON_GROUND);
    assert!((-0.1..0.3).contains(&low(&gun)), "{} {gun:?}", low(&gun));
    assert!(gun.origin.z >= 0.0 && gun.origin.x < 200.0, "{gun:?}");
    assert!(server.sounds.iter().all(|s| s == "items/weapondrop1.wav"));
    assert!(!server.sounds.is_empty());
}

#[test]
fn it_is_the_box_of_the_model_when_nobody_says_another() {
    let mut server = Server::with_gun(66, [0.0, 0.0, 36.0], [0.0; 3]);
    let mut world = World::new();
    let args = [66, 4].map(LiveValue::Int).to_vec();
    assert_eq!(answer(&mut world, ADOPT, args.clone(), &LIMITS), 1);
    // A second time it is the same one, and players are none of ours.
    assert_eq!(answer(&mut world, ADOPT, args, &LIMITS), 1);
    assert_eq!(
        answer(&mut world, ADOPT, vec![LiveValue::Int(5)], &LIMITS),
        0
    );
    server.run(&mut world, 3.0);
    let half = world.sim.body(1).unwrap().half;
    assert!((half - Vec3::new(3.0, 4.8, 1.2)).length() < 0.01, "{half}");
    let reach = [1, 0, 0, 4].map(LiveValue::Int);
    assert_eq!(answer(&mut world, REACH, reach.to_vec(), &LIMITS), 2);
    let z = server.ents[&66].origin.z;
    assert!((0.0..0.4).contains(&z), "{z}");
}

/// Somebody picks it up while it moves, or while it lies, and a new gun gets its number.
#[test]
fn a_gun_that_the_game_takes_away_takes_its_body_along() {
    for time in [0.1, 4.0] {
        let mut server = Server::with_gun(66, [0.0, 0.0, 36.0], [300.0, 0.0, 0.0]);
        server.gun(67, [0.0, 90.0, 36.0], [300.0, 0.0, 0.0]);
        let mut world = World::new();
        let (first, second) = (world.adopt(rifle(66), 14.0), world.adopt(rifle(67), 14.0));
        server.run(&mut world, time);
        server.ents.remove(&66);
        server.run(&mut world, 0.05);
        assert_eq!((world.count(), world.body_of(66)), (1, 0), "after {time} s");
        assert!(world.sim.body(first).is_none());
        server.gun(66, [0.0, 0.0, 36.0], [0.0; 3]);
        server.run(&mut world, 0.05);
        assert_eq!(server.ents[&66].movetype, TOSS, "the new one is not ours");
        assert_eq!(world.body_of(67), second);
    }
    // Or in the same frame, before it had a body.
    let mut world = World::new();
    world.adopt(rifle(80), 14.0);
    Server::default().run(&mut world, 0.05);
    assert_eq!((world.count(), world.body_of(80)), (0, 0));
}

#[test]
fn the_game_has_it_again_after_a_release_and_nothing_of_it_is_lost() {
    for call in [RELEASE, REMOVE] {
        let mut server = Server::with_gun(66, [0.0, 0.0, 36.0], [300.0, 0.0, 0.0]);
        let mut world = World::new();
        let body = world.adopt(rifle(66), 14.0);
        server.run(&mut world, 4.0);
        // A new round takes only what was made here.
        answer(&mut world, CLEAR, Vec::new(), &LIMITS);
        assert_eq!(world.count(), 1);
        let args = vec![LiveValue::Int(body.into())];
        assert_eq!(answer(&mut world, call, args, &LIMITS), 1);
        server.run(&mut world, 0.02);
        let gun = &server.ents[&66];
        assert_eq!((gun.movetype, gun.flags), (TOSS, 1 << 3));
        assert_eq!((gun.angles.x, gun.angles.z), (0.0, 0.0));
        assert!(gun.origin.z > 0.0 && world.count() == 0, "{gun:?}");
    }
}

/// Like the gravity gun, which knows nothing of bodies, and a plugin that puts it elsewhere.
#[test]
fn what_others_do_with_the_entity_the_body_does_too() {
    let mut server = Server::with_gun(66, [0.0, 0.0, 10.0], [0.0; 3]);
    let mut world = World::new();
    world.adopt(rifle(66), 14.0);
    server.run(&mut world, 3.0);
    assert_eq!(world.moving(), 0);
    server.ents.get_mut(&66).unwrap().velocity = Vec3::new(0.0, 100.0, 300.0);
    server.run(&mut world, 0.3);
    let gun = server.ents[&66].clone();
    assert!(gun.origin.z > 30.0 && gun.flags & ON_GROUND == 0, "{gun:?}");
    server.run(&mut world, 4.0);
    server.ents.get_mut(&66).unwrap().origin = Vec3::new(-300.0, 0.0, 50.0);
    server.run(&mut world, 3.0);
    let gun = &server.ents[&66];
    assert!(
        (gun.origin.x + 300.0).abs() < 30.0 && low(gun) < 0.3,
        "{gun:?}"
    );
}

#[test]
fn a_shot_and_a_blast_kick_it_but_not_out_of_the_map() {
    let mut server = Server::with_gun(66, [0.0, 0.0, 10.0], [0.0; 3]);
    let mut world = World::new();
    let body = world.adopt(rifle(66), 4.0);
    server.run(&mut world, 3.0);
    let at = world.sim.body(body).unwrap().at;
    world.shot(0, 0, 90.0, at + Vec3::new(-200.0, 0.0, 60.0), at);
    let vel = world.sim.body(body).unwrap().vel;
    assert!(
        (100.0..270.0).contains(&vel.length()) && vel.z > 0.0,
        "{vel}"
    );
    server.run(&mut world, 4.0);
    let at = world.sim.body(body).unwrap().at;
    world.blast(at - Vec3::X * 30.0, None, 900.0, 350.0);
    let vel = world.sim.body(body).unwrap().vel;
    assert!((300.0..700.0).contains(&vel.length()), "{vel}");
    server.run(&mut world, 6.0);
    let gun = &server.ents[&66];
    assert!(
        world.moving() == 0 && gun.origin.x < 200.0 && gun.origin.z > 0.0,
        "{gun:?}"
    );
}

#[test]
fn it_goes_back_in_time_with_the_game() {
    let mut server = Server::with_gun(66, [0.0, 0.0, 36.0], [300.0, 0.0, 0.0]);
    let mut world = World::new();
    let body = world.adopt(rifle(66), 14.0);
    world.sim.body_mut(body).unwrap().spin = Vec3::new(0.0, 6.0, 0.0);
    server.run(&mut world, 0.2);
    let then = server.ents[&66].clone();
    let there = world.sim.body(body).unwrap().clone();
    server.run(&mut world, 4.0);
    // One that is dropped later is not yet there.
    server.gun(67, [0.0, 0.0, 36.0], [0.0; 3]);
    world.adopt(rifle(67), 14.0);
    server.run(&mut world, 0.1);
    server.ents.insert(66, then);
    server.ents.remove(&67);
    world.go_back(&mut server);
    assert_eq!(
        (world.count(), world.body_of(66), world.body_of(67)),
        (1, body, 0)
    );
    let b = world.sim.body(body).unwrap().clone();
    assert!((b.at - there.at).length() < 8.0, "{} {}", b.at, there.at);
    assert!(
        (b.vel - there.vel).length() < 60.0,
        "{} {}",
        b.vel,
        there.vel
    );
    assert!(b.soft && b.turn.dot(there.turn).abs() > 0.98);
    server.run(&mut world, 5.0);
    assert!(low(&server.ents[&66]).abs() < 0.3 && world.moving() == 0);
    // And to a time when the game still moved it.
    server.ents.get_mut(&66).unwrap().movetype = TOSS;
    world.go_back(&mut server);
    assert_eq!((world.count(), world.body_of(66)), (0, 0));
    assert!(Entity::at(&mut server, 66).unwrap().is_some());
}

/// Another plugin lets it fall by the rules of the game again, without a word to this one.
#[test]
fn what_somebody_else_moves_is_left_to_them() {
    let mut server = Server::with_gun(66, [0.0, 0.0, 36.0], [300.0, 0.0, 0.0]);
    let mut world = World::new();
    world.adopt(rifle(66), 14.0);
    server.run(&mut world, 0.2);
    let gun = server.ents.get_mut(&66).unwrap();
    gun.movetype = TOSS;
    gun.origin = Vec3::new(0.0, 0.0, 90.0);
    gun.velocity = Vec3::ZERO;
    server.run(&mut world, 0.1);
    assert_eq!((world.count(), world.body_of(66)), (0, 0));
    assert_eq!(server.ents[&66].movetype, TOSS);
    assert_eq!(server.ents[&66].origin.x, 0.0);
}
