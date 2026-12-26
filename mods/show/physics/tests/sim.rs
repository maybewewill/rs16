//! The bodies on a flat floor with a wall, without a server.

use glam::{Mat3, Quat, Vec3};
use physics::body::{Form, Wall};
use physics::sim::{Map, STEP, Seen, Sim};

/// A floor at 0, water up to `water`, and a wall at x = 500.
#[derive(Default)]
struct Yard {
    water: f32,
    rays: usize,
    /// The floor ends here.
    edge: Option<f32>,
}

impl Map for Yard {
    fn rays(&mut self, lines: &[(Vec3, Vec3)]) -> Vec<Seen> {
        self.rays += lines.len();
        let edge = self.edge.unwrap_or(1e9);
        let planes = [(Vec3::Z, 0.0), (Vec3::NEG_X, -500.0)];
        let look = |(from, to): &(Vec3, Vec3)| {
            let mut best = (1.0, Seen::Nothing);
            for (normal, at) in planes {
                let (a, b) = (from.dot(normal) - at, to.dot(normal) - at);
                if normal == Vec3::Z && from.lerp(*to, a / (a - b)).x > edge {
                    continue;
                }
                if a <= 0.0 {
                    return Seen::Inside;
                }
                let part = a / (a - b);
                if b < 0.0 && part < best.0 {
                    let wall = Wall {
                        at: from.lerp(*to, part),
                        normal,
                        entity: 0,
                        vel: Vec3::ZERO,
                    };
                    best = (part, Seen::Wall(wall));
                }
            }
            best.1
        };
        lines.iter().map(look).collect()
    }

    fn water(&mut self, places: &[Vec3]) -> Vec<bool> {
        places.iter().map(|p| p.z < self.water).collect()
    }
}

const HALF: Vec3 = Vec3::splat(16.0);

fn run(sim: &mut Sim, yard: &mut Yard, seconds: f32) {
    for _ in 0..(seconds / STEP) as usize {
        sim.step(yard);
    }
}

fn crate_at(sim: &mut Sim, x: f32, y: f32, z: f32) -> u32 {
    sim.add(Form::Box, Vec3::new(x, y, z), Quat::IDENTITY, HALF, 40.0)
}

#[test]
fn a_crate_falls_and_lies_still() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let id = sim.add(
        Form::Box,
        Vec3::new(0.0, 0.0, 200.0),
        Quat::from_euler(glam::EulerRot::ZYX, 0.3, 0.7, 0.4),
        HALF,
        40.0,
    );
    run(&mut sim, &mut yard, 0.5);
    // It falls as the game does: half of g times t squared.
    let fallen = 200.0 - sim.body(id).unwrap().at.z;
    assert!((fallen - 100.0).abs() < 6.0, "{fallen}");
    run(&mut sim, &mut yard, 4.0);
    let b = sim.body(id).unwrap();
    assert!(!b.awake, "{b:?}");
    assert!((b.at.z - 16.0).abs() < 0.5, "{}", b.at);
    let sides = [b.turn * Vec3::X, b.turn * Vec3::Y, b.turn * Vec3::Z];
    assert!(sides.iter().any(|s| s.z.abs() > 0.999), "{sides:?}");
    let rays = yard.rays;
    run(&mut sim, &mut yard, 2.0);
    assert!(yard.rays - rays <= 14 * 2 * 100, "{}", yard.rays - rays);
}

#[test]
fn a_tower_of_fifteen_stands() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let ids: Vec<u32> = (0..15)
        .map(|n| crate_at(&mut sim, 0.0, 0.0, 16.0 + 32.0 * n as f32))
        .collect();
    run(&mut sim, &mut yard, 3.0);
    assert_eq!(sim.moving(), 0);
    for (n, id) in ids.iter().enumerate() {
        let b = sim.body(*id).unwrap();
        let place = Vec3::new(0.0, 0.0, 16.0 + 32.0 * n as f32);
        assert!((b.at - place).length() < 6.0, "{n}: {}", b.at);
    }
}

/// 180 crates that touch each other in more than a hundred places.
#[test]
fn three_high_towers_stand() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    for n in 0..180 {
        let side = (n % 2 * 34 - 17, n / 2 % 2 * 34 - 17);
        let z = 16.1 + (n % 60 / 4) as f32 * 32.1;
        crate_at(&mut sim, (n / 60 * 200 + side.0) as f32, side.1 as f32, z);
    }
    run(&mut sim, &mut yard, 3.0);
    assert_eq!(sim.moving(), 0);
    let top = |b: &physics::body::Body| b.at.z > 455.0;
    assert_eq!(sim.bodies.iter().filter(|b| top(b)).count(), 12);
}

fn tower(sim: &mut Sim) -> Vec<u32> {
    let mut ids = Vec::new();
    for n in 0..60 {
        let (x, y, z) = (n % 3, n / 3 % 4, n / 12);
        ids.push(crate_at(
            sim,
            x as f32 * 32.5,
            y as f32 * 32.5,
            16.0 + 32.0 * z as f32,
        ));
    }
    ids
}

#[test]
fn a_blast_takes_a_tower_of_sixty_apart() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let ids = tower(&mut sim);
    run(&mut sim, &mut yard, 1.5);
    assert_eq!(sim.moving(), 0, "it stands before");
    sim.explode(Vec3::new(32.0, 48.0, 30.0), 900.0, 300.0);
    run(&mut sim, &mut yard, 0.3);
    let high = ids.iter().map(|id| sim.body(*id).unwrap().at.z);
    assert!(high.fold(0.0, f32::max) > 200.0);
    let fast = sim.bumps().iter().map(|b| b.speed).fold(0.0, f32::max);
    assert!(fast > 100.0, "{fast}");
    run(&mut sim, &mut yard, 12.0);
    for id in &ids {
        let b = sim.body(*id).unwrap();
        assert!(b.at.z > 15.0 && b.at.x < 485.0, "in the map: {}", b.at);
        assert!(b.vel.is_finite() && b.turn.is_finite());
    }
    assert_eq!(sim.moving(), 0, "all of them come to rest");
    let far = ids.iter().map(|id| sim.body(*id).unwrap().at.length());
    assert!(far.fold(0.0, f32::max) > 250.0);
}

/// Wherever the blast is and however strong.
#[test]
fn no_body_stays_in_another_or_in_the_map() {
    for n in 0..24 {
        after_a_blast(n);
    }
}

fn after_a_blast(n: usize) {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let ids = tower(&mut sim);
    let turn = n as f32 * 0.7;
    let at = Vec3::new(16.0 + turn.cos() * 40.0, 16.0 + turn.sin() * 40.0, 20.0);
    let strength = 500.0 + n as f32 * 60.0;
    sim.explode(at + Vec3::Z * (n % 5 * 60) as f32, strength, 400.0);
    run(&mut sim, &mut yard, 15.0);
    let moving = sim.bodies.iter().filter(|b| b.awake).count();
    assert_eq!(moving, 0, "blast {n}: still move");
    for b in &sim.bodies {
        let low = b.at.z - b.reach(&Mat3::from_quat(b.turn)).z;
        let far = b.at.x + b.reach(&Mat3::from_quat(b.turn)).x;
        assert!(low > -1.0 && far < 501.0, "blast {n}: {} {low}", b.at);
    }
    for (n, a) in ids.iter().enumerate() {
        for b in &ids[n + 1..] {
            let (a, b) = (sim.body(*a).unwrap(), sim.body(*b).unwrap());
            if let Some(touch) = physics::shape::touch(&a.shape(), &b.shape(), 0.0) {
                let deep = touch.points().iter().map(|p| -p.gap).fold(0.0, f32::max);
                assert!(deep < 1.0, "{deep}");
            }
        }
    }
}

/// The server gives a plugin only so much time. And all of them come to rest.
#[test]
fn a_step_has_an_end_however_many_bodies_fly() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let towers = [-450.0, -300.0, -150.0, 0.0].map(|x| [(x, 0.0), (x, 200.0)]);
    for (x, y) in towers.into_iter().flatten() {
        for n in 0..24 {
            let side = (n % 2 * 34 - 17, n / 2 % 2 * 34 - 17);
            let z = 16.0 + 32.0 * (n / 4) as f32;
            crate_at(&mut sim, x + side.0 as f32, y + side.1 as f32, z);
        }
    }
    run(&mut sim, &mut yard, 1.5);
    for (x, y) in towers.into_iter().flatten() {
        sim.explode(Vec3::new(x, y - 60.0, 20.0), 900.0, 350.0);
    }
    for _ in 0..700 {
        yard.rays = 0;
        sim.step(&mut yard);
        assert!(yard.rays < 520, "{}", yard.rays);
    }
    run(&mut sim, &mut yard, 5.0);
    assert_eq!(sim.moving(), 0);
    for b in &sim.bodies {
        let reach = b.reach(&Mat3::from_quat(b.turn));
        assert!(
            b.at.z - reach.z > -1.0 && b.at.x + reach.x < 501.0,
            "{}",
            b.at
        );
    }
}

#[test]
fn a_barrel_on_its_side_rolls_and_a_crate_does_not() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let size = Vec3::new(14.0, 14.0, 20.0);
    let side = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let barrel = sim.add(Form::Barrel, Vec3::new(0.0, 0.0, 14.2), side, size, 40.0);
    let block = crate_at(&mut sim, 0.0, 200.0, 16.0);
    for id in [barrel, block] {
        sim.body_mut(id).unwrap().vel = Vec3::X * 150.0;
    }
    run(&mut sim, &mut yard, 1.0);
    let (barrel, block) = (sim.body(barrel).unwrap(), sim.body(block).unwrap());
    assert!(barrel.at.x > 80.0, "{}", barrel.at);
    assert!((barrel.at.z - 14.0).abs() < 1.0, "{}", barrel.at);
    assert!(barrel.spin.y > 3.0, "{}", barrel.spin);
    assert!(block.at.x < 40.0, "{}", block.at);
}

#[test]
fn a_fast_crate_does_not_leave_the_map() {
    for speed in [600.0, 1500.0, 2000.0] {
        let (mut sim, mut yard) = (Sim::new(), Yard::default());
        let id = crate_at(&mut sim, 0.0, 0.0, 60.0);
        sim.body_mut(id).unwrap().vel = Vec3::new(speed, 0.0, -speed);
        for _ in 0..200 {
            sim.step(&mut yard);
            let at = sim.body(id).unwrap().at;
            assert!(at.x < 500.0 && at.z > 0.0, "{speed}: {at}");
        }
        let at = sim.body(id).unwrap().at;
        assert!(at.x < 486.0 && at.z > 15.0, "{speed}: {at}");
    }
}

#[test]
fn wood_swims() {
    let mut yard = Yard {
        water: 200.0,
        ..Default::default()
    };
    let mut sim = Sim::new();
    let id = crate_at(&mut sim, 0.0, 0.0, 40.0);
    run(&mut sim, &mut yard, 6.0);
    let z = sim.body(id).unwrap().at.z;
    assert!((185.0..210.0).contains(&z), "{z}");
}

#[test]
fn a_body_wakes_when_its_ground_goes_or_a_neighbour_is_taken() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let (low, high) = (
        crate_at(&mut sim, 0.0, 0.0, 16.0),
        crate_at(&mut sim, 0.0, 0.0, 48.0),
    );
    run(&mut sim, &mut yard, 2.0);
    assert_eq!(sim.moving(), 0);
    sim.remove(low);
    assert_eq!(sim.moving(), 1);
    run(&mut sim, &mut yard, 2.0);
    assert!((sim.body(high).unwrap().at.z - 16.0).abs() < 1.0);
    assert_eq!(sim.moving(), 0);
    yard.edge = Some(-100.0);
    run(&mut sim, &mut yard, 0.5);
    assert!(sim.body(high).unwrap().at.z < 0.0);
}

#[test]
fn a_crate_over_an_edge_falls_down_and_one_with_its_middle_on_it_stays() {
    let mut yard = Yard {
        edge: Some(0.0),
        ..Default::default()
    };
    let mut sim = Sim::new();
    let (stays, falls) = (
        crate_at(&mut sim, -6.0, 0.0, 16.0),
        crate_at(&mut sim, 6.0, 100.0, 16.0),
    );
    run(&mut sim, &mut yard, 2.0);
    assert!((sim.body(stays).unwrap().at.z - 16.0).abs() < 1.0);
    assert!(sim.body(falls).unwrap().at.z < 0.0);
}

#[test]
fn a_crate_that_somebody_puts_into_a_wall_is_told_of_and_does_not_come_out() {
    let (mut sim, mut yard) = (Sim::new(), Yard::default());
    let half_in = crate_at(&mut sim, 490.0, 0.0, 16.0);
    let inside = crate_at(&mut sim, 510.0, 100.0, 16.0);
    run(&mut sim, &mut yard, 2.0);
    assert_eq!(sim.in_walls(), [inside]);
    assert!((sim.body(half_in).unwrap().at.x - 484.0).abs() < 1.0);
    assert!((sim.body(inside).unwrap().at.x - 510.0).abs() < 1.0);
}

/// Dominoes that wait asleep in a row, 24 apart, as `/dominoes` puts them.
fn row(n: usize) -> (Yard, Sim, Vec<u32>) {
    let mut sim = Sim::new();
    let ids: Vec<u32> = (0..n)
        .map(|i| {
            let at = Vec3::new(i as f32 * 24.0 - 400.0, 0.0, 32.1);
            sim.add(Form::Box, at, Quat::IDENTITY, Vec3::new(4.0, 16.0, 32.0), 15.0)
        })
        .collect();
    for id in &ids {
        sim.body_mut(*id).unwrap().awake = false;
    }
    (Yard::default(), sim, ids)
}

#[test]
fn a_row_of_waiting_dominoes_falls_to_the_last_one() {
    for (what, speed) in [("a shot", 60.0), ("a push", 25.0), ("a kick", 250.0)] {
        let (mut yard, mut sim, ids) = row(24);
        run(&mut sim, &mut yard, 0.3);
        sim.wake(ids[0]);
        sim.body_mut(ids[0]).unwrap().vel = Vec3::new(speed, 0.0, 0.0);
        sim.body_mut(ids[0]).unwrap().spin = Vec3::new(0.0, speed / 32.0, 0.0);
        run(&mut sim, &mut yard, 8.0);
        let stand: Vec<usize> = (0..ids.len())
            .filter(|i| sim.body(ids[*i]).unwrap().at.z > 26.0)
            .collect();
        assert!(stand.is_empty(), "after {what} these still stand: {stand:?}");
    }
}
