//! Thin, light bodies, as guns are: they are thrown, fall down stairs and come to rest.

use std::f32::consts::{FRAC_PI_2, PI};

use glam::{Mat3, Quat, Vec3};
use physics::body::{Body, Form, Wall};
use physics::sim::{Map, STEP, Seen, Sim};

/// A map of boxes: smallest and largest corner.
struct Blocks(Vec<(Vec3, Vec3)>);

impl Blocks {
    fn floor() -> Self {
        Self(vec![(
            Vec3::new(-4e3, -4e3, -64.0),
            Vec3::new(4e3, 4e3, 0.0),
        )])
    }

    fn with(mut self, from: [f32; 3], to: [f32; 3]) -> Self {
        self.0.push((from.into(), to.into()));
        self
    }

    /// Steps of the usual size, 16 high and 24 deep, down along x from x = 0.
    fn stairs(count: usize) -> Self {
        (0..count).fold(Self::floor(), |map, n| {
            let (x, top) = (n as f32 * 24.0, (count - n) as f32 * 16.0);
            let from = if n == 0 { -500.0 } else { x };
            map.with([from, -500.0, 0.0], [x + 24.0, 500.0, top])
        })
    }

    /// How deep a place is in the map, 0 outside.
    fn depth(&self, at: Vec3) -> f32 {
        let deep = |(from, to): &(Vec3, Vec3)| (at - *from).min(*to - at).min_element();
        self.0.iter().map(deep).fold(0.0, f32::max)
    }

    /// How deep the deepest part of a body is in the map.
    fn deepest(&self, b: &Body) -> f32 {
        let part = |n: i32| {
            Vec3::new(
                (n % 17 - 8) as f32 / 8.0,
                (n / 17 % 7 - 3) as f32 / 3.0,
                1.0,
            )
        };
        let spots = (0..17 * 7).flat_map(|n| [part(n), -part(n)]);
        let depth = |spot: Vec3| self.depth(b.at + b.turn * (spot * b.half));
        spots.map(depth).fold(0.0, f32::max)
    }
}

impl Map for Blocks {
    fn rays(&mut self, lines: &[(Vec3, Vec3)]) -> Vec<Seen> {
        let look = |&(from, to): &(Vec3, Vec3)| {
            let mut best = (1.0, Seen::Nothing);
            for (low, high) in &self.0 {
                let way = to - from;
                let (near, far) = ((*low - from) / way, (*high - from) / way);
                let (enter, leave) = (near.min(far), near.max(far));
                let part = enter.max_element();
                if leave.min_element() < part || leave.min_element() <= 0.0 || part >= best.0 {
                    continue;
                }
                if part <= 0.0 {
                    return Seen::Inside;
                }
                let axis = (0..3).find(|i| enter[*i] == part).unwrap();
                let wall = Wall {
                    // The server stops a hair before a wall.
                    at: from + way * part - way.normalize() * 0.03,
                    normal: -Vec3::AXES[axis] * way[axis].signum(),
                    entity: 0,
                    vel: Vec3::ZERO,
                };
                best = (part, Seen::Wall(wall));
            }
            best.1
        };
        lines.iter().map(look).collect()
    }

    fn water(&mut self, places: &[Vec3]) -> Vec<bool> {
        vec![false; places.len()]
    }
}

/// Half the sizes: a pistol, a rifle, a long sniper rifle, a shield. The map is seen with lines from the
/// middle of a body, so none is thinner than this.
const SIZES: [[f32; 3]; 4] = [
    [3.9, 2.6, 1.2],
    [18.3, 5.8, 1.2],
    [20.7, 3.4, 1.2],
    [31.0, 15.6, 3.0],
];
const WEIGHTS: [f32; 4] = [4.0, 14.0, 20.0, 30.0];

fn gun(sim: &mut Sim, kind: usize, at: Vec3, turn: Quat) -> u32 {
    let id = sim.add(Form::Box, at, turn, SIZES[kind].into(), WEIGHTS[kind]);
    let b = sim.body_mut(id).unwrap();
    *b = b.clone().soft();
    id
}

/// Steps until all of them lie still, and calls `each` after every step.
fn until_rest(
    sim: &mut Sim,
    map: &mut Blocks,
    most: f32,
    mut each: impl FnMut(&Sim, &Blocks),
) -> f32 {
    let mut time = 0.0;
    while sim.moving() > 0 {
        assert!(time < most, "still moves after {time} s: {:?}", sim.bodies);
        sim.step(map);
        each(sim, map);
        time += STEP;
    }
    time
}

/// The lowest point of a body.
fn low(b: &Body) -> f32 {
    b.at.z - b.reach(&Mat3::from_quat(b.turn)).z
}

/// Numbers that look like chance and are the same every time.
fn mix(n: usize) -> impl FnMut() -> f32 {
    let mut x = n as u32 * 7919 + 1;
    move || {
        x = x.wrapping_mul(0x9e37_79b1).rotate_left(13) ^ 0x5bd1_e995;
        (x >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    }
}

/// Throws a gun of each kind many times and tells for each how long it took until it lay, how deep it
/// is in the map then, and for how many steps its middle was in the map.
fn throw(
    map: &mut Blocks,
    at: Vec3,
    vel: impl Fn(&mut dyn FnMut() -> f32) -> Vec3,
) -> Vec<(f32, f32, usize)> {
    let one = |n: usize| {
        let (mut sim, mut any) = (Sim::new(), mix(n));
        let turn = Quat::from_rotation_z(any() * PI);
        let id = gun(&mut sim, n % SIZES.len(), at, turn);
        let b = sim.body_mut(id).unwrap();
        b.vel = vel(&mut any);
        b.spin = Vec3::new(any(), any(), any()) * 12.0;
        let mut inside = 0;
        let time = until_rest(&mut sim, map, 12.0, |sim, map| {
            inside += usize::from(map.depth(sim.bodies[0].at) > 0.0);
        });
        (time, map.deepest(&sim.bodies[0]), inside)
    };
    (0..800).map(one).collect()
}

fn check(thrown: &[(f32, f32, usize)], time: f32, deep: f32) {
    let count = thrown.len() as f32;
    let mean = |what: fn(&(f32, f32, usize)) -> f32| thrown.iter().map(what).sum::<f32>() / count;
    let inside = thrown.iter().filter(|t| t.2 > 0).count();
    println!(
        "they rest after {} s, {} deep, {inside} were in a wall",
        mean(|t| t.0),
        mean(|t| t.1)
    );
    assert!(mean(|t| t.0) < time, "{}", mean(|t| t.0));
    assert!(mean(|t| t.1) < deep, "{}", mean(|t| t.1));
    // The edge of a wall may pass between the lines. The next step sees that.
    assert!(thrown.iter().all(|t| t.2 <= 1));
    assert!(inside * 50 < thrown.len(), "{inside}");
    let deepest = thrown.iter().map(|t| t.1).fold(0.0, f32::max);
    assert!(deepest < 8.0, "{deepest}");
}

#[test]
fn a_gun_lies_on_every_side_that_it_is_put_on() {
    let sides = [
        ("top up", Quat::IDENTITY),
        ("top down", Quat::from_rotation_x(PI)),
        ("on its edge", Quat::from_rotation_x(FRAC_PI_2)),
        ("on the other edge", Quat::from_rotation_x(-FRAC_PI_2)),
        ("on its nose", Quat::from_rotation_y(FRAC_PI_2)),
        ("on its end", Quat::from_rotation_y(-FRAC_PI_2)),
    ];
    for kind in 0..SIZES.len() {
        for (side, turn) in sides {
            let (mut sim, mut map) = (Sim::new(), Blocks::floor());
            let id = gun(&mut sim, kind, Vec3::Z * 40.0, turn);
            until_rest(&mut sim, &mut map, 6.0, |_, _| {});
            let b = sim.body(id).unwrap();
            assert!(low(b).abs() < 0.3, "{kind} {side}: {}", low(b));
            assert_eq!(b.in_air, 0.0);
        }
    }
}

/// From the hand in all directions, also against walls that are near.
#[test]
fn thrown_guns_come_to_rest_and_not_in_a_wall() {
    let mut map = Blocks::floor()
        .with([60.0, -4e3, -64.0], [64.0, 4e3, 300.0])
        .with([-200.0, -90.0, -64.0], [-100.0, 90.0, 40.0]);
    let thrown = throw(&mut map, Vec3::new(10.0, 0.0, 36.0), |any| {
        Quat::from_rotation_z(any() * PI) * Vec3::new(400.0, 0.0, any() * 150.0)
    });
    check(&thrown, 2.0, 0.25);
}

#[test]
fn guns_that_fall_down_the_stairs_come_to_rest_on_them() {
    let mut map = Blocks::stairs(10);
    let thrown = throw(&mut map, Vec3::new(10.0, 0.0, 196.0), |any| {
        Vec3::new(150.0 + any() * 150.0, any() * 100.0, 0.0)
    });
    check(&thrown, 3.0, 0.6);
}

/// Guns that fall at once, in rows of `row` with a place between them, and the time until they lie.
fn heap(count: usize, row: usize, apart: f32) -> f32 {
    let (mut sim, mut map) = (Sim::new(), Blocks::floor());
    for n in 0..count {
        let at = Vec3::new((n % row) as f32, (n / row) as f32, 0.0) * apart;
        let up = 20.0 + n as f32 * 4.0 / apart.max(1.0).sqrt();
        gun(
            &mut sim,
            n % 3,
            at + Vec3::Z * up,
            Quat::from_rotation_z(n as f32),
        );
    }
    let time = until_rest(&mut sim, &mut map, 20.0, |_, _| {});
    println!("{count} of them lie after {time} s");
    for b in &sim.bodies {
        assert!(map.deepest(b) < 1.5, "{b:?}");
    }
    time
}

#[test]
fn sixty_guns_at_once_come_to_rest() {
    assert!(heap(60, 10, 25.0) < 6.0);
}

#[test]
fn guns_that_fall_on_one_spot_come_to_rest() {
    assert!(heap(32, 4, 5.0) < 10.0);
}

#[test]
fn players_walk_through_a_gun_and_it_does_not_wake() {
    let (mut sim, mut map) = (Sim::new(), Blocks::floor());
    let id = gun(&mut sim, 1, Vec3::Z * 5.0, Quat::IDENTITY);
    until_rest(&mut sim, &mut map, 3.0, |_, _| {});
    let half = Vec3::new(15.0, 15.0, 35.0);
    let person = sim.add(
        Form::Player,
        Vec3::new(-60.0, 0.0, 36.0),
        Quat::IDENTITY,
        half,
        80.0,
    );
    let there = sim.body(id).unwrap().at;
    for n in 0..60 {
        let at = Vec3::new(-60.0 + n as f32 * 2.0, 0.0, 36.0);
        sim.move_player(person, at, half, Vec3::X * 100.0, Vec3::X * 100.0);
        sim.stamp(person, 20000.0);
        sim.step(&mut map);
    }
    assert_eq!(sim.body(id).unwrap().at, there);
    assert_eq!(sim.moving(), 0);
}

#[test]
fn a_gun_sinks() {
    struct Pool(Blocks);
    impl Map for Pool {
        fn rays(&mut self, lines: &[(Vec3, Vec3)]) -> Vec<Seen> {
            self.0.rays(lines)
        }
        fn water(&mut self, places: &[Vec3]) -> Vec<bool> {
            places.iter().map(|p| p.z < 200.0).collect()
        }
    }
    let (mut sim, mut pool) = (Sim::new(), Pool(Blocks::floor()));
    let id = gun(&mut sim, 1, Vec3::Z * 190.0, Quat::IDENTITY);
    for _ in 0..(6.0 / STEP) as usize {
        sim.step(&mut pool);
    }
    let b = sim.body(id).unwrap();
    assert!(!b.awake && low(b).abs() < 0.4, "{b:?}");
}
