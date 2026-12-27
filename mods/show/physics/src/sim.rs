//! All bodies of the map, moved on in steps of the same length.

use glam::{Mat3, Quat, Vec3};

use crate::body::{Ask, Body, Form, Wall};
use crate::shape::{self, Shape};
use crate::solver::{self, Contact, Motion, Turning};

/// The length of a step in seconds.
pub const STEP: f32 = 0.02;
/// Bodies this near are looked at: they may touch within the step.
const NEAR: f32 = 1.0;
/// While two bodies go less than this, the points where they touch stay the same ones.
const SAME: f32 = 0.3;
/// Pairs that are worked out anew in one step at most, so that a step has an end however many bodies
/// fly about. The others have to wait.
const FRESH: usize = 350;
/// Lines to the map in one step at most, for the same reason. Who has to wait knows the way it went, and
/// looks at that first when its turn comes.
const LINES: usize = 500;
/// Slower than this for `REST` seconds, a body goes to sleep.
const QUIET: f32 = 4.0;
const QUIET_SPIN: f32 = 0.15;
const REST: f32 = 0.5;
/// While no part of a soft body is faster than this, it is about to rest.
const LAZY: f32 = 80.0;
/// While all of them are slower than this, they are worked out more exactly.
const CALM: f32 = 40.0;
/// How far a player who pushes is taken to be in the thing before them.
const PRESS: f32 = 0.6;
/// What holds a body from below is no steeper than this.
const FLOOR: f32 = 0.3;
const FASTEST: f32 = 2000.0;

/// What the bodies ask the server.
pub trait Map {
    /// Where the lines from start to end meet the map; `None` for a line that does not, `Inside` for one
    /// that starts in it.
    fn rays(&mut self, lines: &[(Vec3, Vec3)]) -> Vec<Seen>;
    /// Which places are under water.
    fn water(&mut self, places: &[Vec3]) -> Vec<bool>;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seen {
    Nothing,
    Inside,
    Wall(Wall),
}

/// Two things that came together: the numbers of the bodies, 0 for the map.
#[derive(Debug, Clone, Copy)]
pub struct Bump {
    pub a: u32,
    pub b: u32,
    /// From `a` to `b`.
    pub normal: Vec3,
    pub at: Vec3,
    /// How fast they came together.
    pub speed: f32,
    /// How much of that is the way of `a` and of `b`.
    pub parts: [f32; 2],
}

#[derive(Default)]
pub struct Sim {
    pub bodies: Vec<Body>,
    pub gravity: f32,
    contacts: Vec<Contact>,
    bumps: Vec<Bump>,
    /// Bodies that somebody has put into a wall.
    in_walls: Vec<u32>,
    /// The numbers of the bodies from left to right.
    order: Vec<usize>,
    steps: usize,
    next_id: u32,
    /// The first half of the next step is done, and nothing has changed since.
    ready: bool,
    /// Both halves have to be done in one frame, so the second one is short.
    pub hurry: bool,
}

/// What a step works out once for each body.
struct Pose {
    turn: Mat3,
    reach: Vec3,
    turning: Turning,
}

/// One flat piece of the map that a body touches, and where.
struct Flat {
    normal: Vec3,
    /// Of the door or lift.
    vel: Vec3,
    points: [shape::Point; 4],
    /// How near each of them comes in the next step.
    soon: [f32; 4],
    count: usize,
}

impl Flat {
    fn new(wall: &Wall) -> Self {
        Self {
            normal: wall.normal,
            vel: wall.vel,
            points: Default::default(),
            soon: [0.0; 4],
            count: 0,
        }
    }

    /// The corners come first, and four of them hold as well as five. But a thin thing has more
    /// places near a wall, and then the nearest count.
    fn add(&mut self, point: shape::Point, soon: f32, nearest: bool) {
        let mut place = self.count;
        if place < 4 {
            self.count += 1;
        } else if nearest {
            place = usize::from(self.soon[1] > self.soon[0]);
            for n in 2..4 {
                if self.soon[n] > self.soon[place] {
                    place = n;
                }
            }
            if self.soon[place] <= soon + 0.5 {
                return;
            }
        } else {
            return;
        }
        (self.points[place], self.soon[place]) = (point, soon);
    }
}

impl Sim {
    pub fn new() -> Self {
        Self {
            gravity: 800.0,
            next_id: 1,
            ..Default::default()
        }
    }

    pub fn add(&mut self, form: Form, at: Vec3, turn: Quat, half: Vec3, mass: f32) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.put_back(Body::new(id, form, at, turn, half, mass));
        id
    }

    /// Everything goes, but no number is given out a second time.
    pub fn empty(&mut self) {
        *self = Self {
            next_id: self.next_id,
            ..Self::new()
        };
    }

    /// A body with the number that it had before. The numbers have to come in their order.
    pub fn put_back(&mut self, body: Body) {
        self.next_id = self.next_id.max(body.id + 1);
        self.bodies.push(body);
        self.ready = false;
    }

    pub fn body(&self, id: u32) -> Option<&Body> {
        self.place(id).map(|at| &self.bodies[at])
    }

    pub fn body_mut(&mut self, id: u32) -> Option<&mut Body> {
        self.ready = false;
        self.place(id).map(|at| &mut self.bodies[at])
    }

    /// The numbers only grow, so the list is in their order.
    fn place(&self, id: u32) -> Option<usize> {
        self.bodies.binary_search_by_key(&id, |b| b.id).ok()
    }

    pub fn remove(&mut self, id: u32) {
        let Some(at) = self.place(id) else {
            return;
        };
        self.wake_around(at, |_| true);
        self.bodies.remove(at);
        // The places in the list are others now.
        self.contacts.clear();
        self.order.clear();
        self.ready = false;
        for b in &mut self.bodies {
            b.walls_from = f32::MIN;
        }
    }

    /// Wakes what lies against a body, which is about to go or to move.
    fn wake_around(&mut self, at: usize, whom: impl Fn(&Body) -> bool) {
        let box_of = |b: &Body| (b.at, b.reach(&Mat3::from_quat(b.turn)) + NEAR * 2.0);
        let (middle, reach) = box_of(&self.bodies[at]);
        let touches = |b: &Body| {
            let (at, size) = box_of(b);
            (at - middle).abs().cmple(size + reach).all()
        };
        let groups: Vec<u32> = (self.bodies.iter())
            .filter(|b| !b.awake && b.form != Form::Player && whom(b) && touches(b))
            .map(|b| b.group)
            .collect();
        self.wake_groups(&groups);
    }

    fn wake_groups(&mut self, groups: &[u32]) {
        for b in &mut self.bodies {
            if !b.awake && b.form != Form::Player && groups.contains(&b.group) {
                b.wake();
                self.ready = false;
            }
        }
    }

    /// Where a player is now. `wish` is where they push with their legs, 0 if they do not.
    pub fn move_player(&mut self, id: u32, at: Vec3, half: Vec3, vel: Vec3, wish: Vec3) {
        let Some(place) = self.place(id) else { return };
        let old = self.bodies[place].at;
        if (at - old).length_squared() > 0.25 || half != self.bodies[place].half {
            // What leans on them falls. What they walk on lies on the ground.
            let feet = old.z - self.bodies[place].half.z;
            self.wake_around(place, |b| b.at.z > feet && !b.soft);
        }
        let b = &mut self.bodies[place];
        (b.at, b.half, b.vel) = (at, half, vel);
        b.awake = wish != Vec3::ZERO;
        if b.awake {
            // The game stops them a hair before a box. Here they press against it.
            b.at += wish.normalize() * PRESS;
            b.vel = wish;
        }
    }

    /// Wakes what is under the feet of a player, and gives it a push down.
    pub fn stamp(&mut self, id: u32, by: f32) {
        let Some(place) = self.place(id) else { return };
        let p = &self.bodies[place];
        let feet = p.at - Vec3::Z * p.half.z;
        let end = feet - Vec3::Z * 4.0;
        if let Some((under, _)) = self.first(feet + Vec3::Z * 2.0, end, |b| !b.soft) {
            self.push(under, Vec3::NEG_Z * by, feet);
        }
    }

    /// The first body that is no player on a line, and which part of the line is before it.
    pub fn ray(&self, start: Vec3, end: Vec3) -> Option<(u32, f32)> {
        self.first(start, end, |_| true)
    }

    fn first(&self, start: Vec3, end: Vec3, which: impl Fn(&Body) -> bool) -> Option<(u32, f32)> {
        let mut first: Option<(u32, f32)> = None;
        let bodies = self.bodies.iter();
        for b in bodies.filter(|b| b.form != Form::Player && which(b)) {
            let own = b.turn.inverse();
            let (from, way) = (own * (start - b.at), own * (end - start));
            let (near, far) = ((-b.half - from) / way, (b.half - from) / way);
            let (enter, leave) = (near.min(far), near.max(far));
            let (enter, leave) = (enter.max_element().max(0.0), leave.min_element());
            if enter <= leave && enter <= first.map_or(1.0, |f| f.1) {
                first = Some((b.id, enter));
            }
        }
        first
    }

    /// Wakes a body and all that sleep with it.
    pub fn wake(&mut self, id: u32) {
        if let Some(group) = self.body(id).map(|b| b.group) {
            self.wake_groups(&[group]);
        }
    }

    /// Changes the speed of a body as a hit at a place does.
    pub fn push(&mut self, id: u32, by: Vec3, at: Vec3) {
        self.wake(id);
        if let Some(b) = self.body_mut(id) {
            b.push(by, at);
        }
    }

    /// A blast: `speed` is what a body of the weight of a person gets in the middle.
    pub fn explode(&mut self, at: Vec3, speed: f32, radius: f32) {
        let mut hit = Vec::new();
        for b in self.bodies.iter().filter(|b| b.form != Form::Player) {
            let way = b.at - at;
            let away = way.length();
            if away < radius {
                hit.push((b.id, way / away.max(1.0), 1.0 - away / radius, b.group));
            }
        }
        let mut groups: Vec<u32> = hit.iter().map(|h| h.3).collect();
        groups.sort_unstable();
        groups.dedup();
        self.wake_groups(&groups);
        for (id, way, part, _) in hit {
            let Some(b) = self.body_mut(id) else { continue };
            // Heavy ones fly less far, and all of them a little up. A gun is light, but small.
            let most = if b.soft { 0.7 } else { 1.5 };
            let gain = speed * part * (80.0 * b.inv_mass).min(most);
            let way = (way + Vec3::Z * 0.35).normalize();
            b.vel += way * gain;
            // Which side the blast meets is as good as chance.
            let mix = (b.id.wrapping_mul(0x9e37_79b1) >> 8) as f32;
            let side = Vec3::new(mix.sin(), (mix * 1.7).sin(), (mix * 2.3).sin());
            b.spin += (way.cross(Vec3::Z) + side) * (gain * 0.02);
            b.wake();
        }
    }

    /// The bumps since the last call.
    pub fn bumps(&mut self) -> Vec<Bump> {
        std::mem::take(&mut self.bumps)
    }

    /// The bodies that somebody has put into a wall, since the last call. They will never come out.
    pub fn in_walls(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.in_walls)
    }

    /// How many bodies move.
    pub fn moving(&self) -> usize {
        let moves = |b: &&Body| b.awake && b.form != Form::Player;
        self.bodies.iter().filter(moves).count()
    }

    /// Moves everything on by [`STEP`].
    pub fn step(&mut self, map: &mut impl Map) {
        if !self.ready {
            self.prepare(map);
        }
        self.finish();
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// The first half of a step: finds out what touches what. It may be done a frame before the
    /// second, so that not all of the work falls into one.
    pub fn prepare(&mut self, map: &mut impl Map) {
        self.steps += 1;
        let mut poses = self.poses();
        self.look(map, &poses);
        if self.moving() == 0 {
            self.ready = true;
            return;
        }
        if self.steps.is_multiple_of(4) {
            self.swim(map, &poses);
        }
        self.lean();
        let mut motions = self.motions();
        let mut contacts = Vec::with_capacity(self.contacts.len() + 16);
        if self.pairs(&poses, &motions, &mut contacts) {
            // Who slept was like a wall for the others. Awake, they take the hit with their own weight.
            (poses, motions) = (self.poses(), self.motions());
            contacts.clear();
            self.pairs(&poses, &motions, &mut contacts);
        }
        self.walls(&poses, &motions, &mut contacts);
        contacts.sort_by_key(|c| (c.a, c.b));
        self.contacts = contacts;
        self.ready = true;
    }

    fn poses(&self) -> Vec<Pose> {
        let pose = |b: &Body| {
            let turn = Mat3::from_quat(b.turn);
            Pose {
                turn,
                reach: b.reach(&turn),
                turning: Turning {
                    at: b.at,
                    inertia: b.inertia(&turn),
                },
            }
        };
        self.bodies.iter().map(pose).collect()
    }

    fn motions(&self) -> Vec<Motion> {
        let mut motions = vec![Motion::default()];
        motions.extend(self.bodies.iter().map(|b| Motion {
            vel: b.vel,
            spin: b.spin,
            inv_mass: if b.awake || b.leans { b.inv_mass } else { 0.0 },
            ..Default::default()
        }));
        motions
    }

    /// The second half: finds the forces and moves the bodies.
    fn finish(&mut self) {
        self.ready = false;
        if self.moving() == 0 {
            return;
        }
        let mut motions = self.motions();
        let mut contacts = std::mem::take(&mut self.contacts);
        self.solve(&mut motions, &mut contacts);
        self.note(&contacts);
        self.contacts = contacts;
        self.go(&motions);
        self.rest();
    }

    /// Players who stand on a body press it down with their weight. Everyone else is as firm as a wall
    /// for what falls against them.
    fn lean(&mut self) {
        let mut stands = Vec::new();
        for c in self.contacts.iter().filter(|c| c.a > 0) {
            let up = c.normal.z;
            let above = if up > 0.0 { c.b } else { c.a };
            if up.abs() > 0.7 && self.bodies[above - 1].form == Form::Player {
                stands.push(above - 1);
            }
        }
        for (i, b) in self.bodies.iter_mut().enumerate() {
            let leans = stands.contains(&i);
            if leans != b.leans {
                b.leans = leans;
                b.changed();
            }
        }
    }

    /// The contacts of the last step between these two.
    fn old(&self, a: usize, b: usize) -> &[Contact] {
        let from = self.contacts.partition_point(|c| (c.a, c.b) < (a, b));
        let old = &self.contacts[from..];
        let len = old.iter().take_while(|c| (c.a, c.b) == (a, b)).count();
        &old[..len]
    }

    /// Sends the rays that are too old, and wakes bodies whose ground is gone.
    fn look(&mut self, map: &mut impl Map, poses: &[Pose]) {
        // Of those that sleep, two look at their ground in each step.
        let count = self.bodies.len().max(1);
        let turn = [self.steps * 2 % count, (self.steps * 2 + 1) % count];
        let sent = self.send(map, poses, LINES, |i, b| match b.awake {
            true => b.is_due(),
            false => turn.contains(&i),
        });
        // Some have found that something is near: now each of their corners has to know.
        self.send(map, poses, LINES.saturating_sub(sent), |_, b| b.wants_all());
        self.look_down(map, poses);
    }

    /// Looks for what the spots of thin bodies cannot see.
    fn look_down(&mut self, map: &mut impl Map, poses: &[Pose]) {
        if !self.bodies.iter().any(|b| b.soft) {
            return;
        }
        let (mut lines, mut whose) = (Vec::new(), Vec::new());
        for (i, b) in self.bodies.iter_mut().enumerate() {
            b.ask_down(&poses[i].turn, |n, from, to| {
                lines.push((from, to));
                whose.push((i, n));
            });
        }
        if lines.is_empty() {
            return;
        }
        let (mut lost, mut asked) = (Vec::new(), Vec::new());
        for ((i, n), seen) in whose.into_iter().zip(map.rays(&lines)) {
            let floor = match seen {
                Seen::Wall(wall) => Some(wall),
                _ => None,
            };
            let b = &mut self.bodies[i];
            if b.saw_floor(n, floor) && !b.awake {
                lost.push(b.group);
            }
            asked.push(i);
        }
        asked.dedup();
        for i in asked {
            self.bodies[i].saw_floors();
        }
        self.wake_groups(&lost);
    }

    /// Sends the rays of these bodies, about `most` of them, and tells how many that were.
    fn send(
        &mut self,
        map: &mut impl Map,
        poses: &[Pose],
        most: usize,
        who: impl Fn(usize, &Body) -> bool,
    ) -> usize {
        let (mut lines, mut whose) = (Vec::new(), Vec::new());
        // Not always the same ones wait.
        let count = self.bodies.len();
        let first = self.steps * (count / 3 + 1) % count.max(1);
        for i in (first..count).chain(0..first) {
            let b = &mut self.bodies[i];
            // A new one would fall through what it stands on.
            let waits = lines.len() >= most && b.was_free;
            if b.form != Form::Player && !waits && who(i, b) {
                b.ask(&poses[i].turn, |ask, from, to| {
                    lines.push((from, to));
                    whose.push((i, ask));
                });
            }
        }
        if lines.is_empty() {
            return 0;
        }
        let mut lost = Vec::new();
        for ((i, ask), seen) in whose.into_iter().zip(map.rays(&lines)) {
            let b = &mut self.bodies[i];
            // The lines of `Way` do not begin where it is.
            if !b.was_free && !matches!(ask, Ask::Way) {
                match seen {
                    Seen::Inside if !self.in_walls.contains(&b.id) => self.in_walls.push(b.id),
                    Seen::Inside => {}
                    _ => b.was_free = true,
                }
            }
            match (ask, seen) {
                (Ask::Way, Seen::Wall(wall)) => {
                    b.vel -= wall.normal * b.vel.dot(wall.normal).min(0.0) * (1.0 + b.bounce);
                    b.back_to(wall.at + wall.normal * 2.0);
                }
                (Ask::Way, Seen::Nothing) => b.free = b.at,
                (_, Seen::Inside) => {
                    b.vel *= 0.5;
                    b.back_to(b.free);
                }
                (Ask::Room, Seen::Wall(wall)) => b.saw_room(wall),
                (Ask::Room, Seen::Nothing) => {}
                (Ask::Spot(n, spot), seen) => {
                    let wall = match seen {
                        Seen::Wall(wall) => Some(wall),
                        _ => None,
                    };
                    let had = b.wall(n).is_some();
                    let moved = wall.is_some_and(|w| w.vel != Vec3::ZERO);
                    if !b.awake && (moved || had != wall.is_some()) {
                        lost.push(b.group);
                    }
                    b.saw(n, spot, wall);
                }
            }
        }
        if !lost.is_empty() {
            self.wake_groups(&lost);
        }
        lines.len()
    }

    fn swim(&mut self, map: &mut impl Map, poses: &[Pose]) {
        let bodies = self.bodies.iter_mut().zip(poses);
        let mut bodies: Vec<_> = bodies
            .filter(|(b, _)| b.awake && b.form != Form::Player)
            .collect();
        for (b, _) in &mut bodies {
            b.wet = 0.0;
        }
        // From below: what is dry there is dry above, too.
        for part in [-0.75, -0.25, 0.25, 0.75] {
            let place = |(b, pose): &(&mut Body, &Pose)| b.at + Vec3::Z * (pose.reach.z * part);
            let places: Vec<_> = bodies.iter().map(place).collect();
            if places.is_empty() {
                return;
            }
            let mut wet = map.water(&places).into_iter();
            bodies.retain_mut(|(b, _)| {
                let wet = wet.next().unwrap_or(false);
                b.wet += if wet { 0.25 } else { 0.0 };
                wet
            });
        }
    }

    /// The bodies that touch each other. Tells whether some of them woke up from it.
    fn pairs(&mut self, poses: &[Pose], motions: &[Motion], contacts: &mut Vec<Contact>) -> bool {
        let bodies = &self.bodies;
        let left = |i: usize| bodies[i].at.x - poses[i].reach.x;
        if self.order.len() != bodies.len() {
            self.order = (0..bodies.len()).collect();
        }
        self.order.sort_by(|i, j| left(*i).total_cmp(&left(*j)));
        let mut near = Vec::new();
        for (n, &i) in self.order.iter().enumerate() {
            let (b, reach) = (&bodies[i], poses[i].reach + NEAR);
            let right = b.at.x + reach.x;
            for &j in self.order[n + 1..].iter() {
                if left(j) > right {
                    break;
                }
                let c = &bodies[j];
                let apart = (c.at - b.at).abs();
                let size = reach + poses[j].reach;
                // Players walk through each other and through what is soft.
                let through = || match (b.form == Form::Player, c.form == Form::Player) {
                    (false, false) => false,
                    (one, other) => one && other || b.soft || c.soft,
                };
                let carried = || b.held_by == c.id || c.held_by == b.id;
                if (b.awake || c.awake)
                    && apart.y < size.y
                    && apart.z < size.z
                    && !through()
                    && !carried()
                {
                    near.push((i.min(j), i.max(j)));
                }
            }
        }
        if near.len() > FRESH {
            // Not always the same ones wait. Otherwise the order stays, a stack needs that to rest.
            let first = self.steps * FRESH % near.len();
            near.rotate_left(first);
        }
        let mut fresh = 0;
        let mut woken = Vec::new();
        for (i, j) in near {
            let (a, b) = (&bodies[i], &bodies[j]);
            let gone = a.gone + b.gone;
            let old = self.old(i + 1, j + 1);
            let contact = match old {
                [old] if gone - old.gone < SAME => {
                    let mut contact = *old;
                    contact.meets(motions);
                    contact
                }
                _ if fresh == FRESH => continue,
                _ => {
                    fresh += 1;
                    let shape = |i: usize| Shape {
                        at: bodies[i].at,
                        turn: poses[i].turn,
                        half: bodies[i].half,
                    };
                    let Some(touch) = shape::touch(&shape(i), &shape(j), NEAR) else {
                        continue;
                    };
                    let hold = ((a.friction * b.friction).sqrt(), a.bounce.max(b.bounce));
                    let turning = [&poses[i].turning, &poses[j].turning];
                    let bodies = (i + 1, j + 1);
                    let normal = touch.normal;
                    let mut new = Contact::new(
                        bodies,
                        normal,
                        touch.points(),
                        hold,
                        Vec3::ZERO,
                        turning,
                        motions,
                    );
                    new.gone = gone;
                    new.go_on_from(old);
                    new
                }
            };
            // Or they come together within this step.
            let hits = |p: &solver::Point| p.hit > QUIET && p.hit * STEP > p.gap;
            let pressed = contact.points().iter().any(|p| p.gap < 0.0 || hits(p));
            for (one, other) in [(a, b), (b, a)] {
                if !one.awake && other.awake && pressed {
                    woken.push(one.group);
                }
            }
            contacts.push(contact);
        }
        self.wake_groups(&woken);
        !woken.is_empty()
    }

    /// Where the bodies touch the map.
    fn walls(&mut self, poses: &[Pose], motions: &[Motion], contacts: &mut Vec<Contact>) {
        let still = Turning {
            at: Vec3::ZERO,
            inertia: Mat3::ZERO,
        };
        let mut flats: Vec<Flat> = Vec::new();
        for (i, b) in self.bodies.iter().enumerate() {
            if !b.awake || b.form == Form::Player || !b.is_near() {
                continue;
            }
            if b.gone - b.walls_from < SAME {
                for old in self.old(0, i + 1) {
                    let mut contact = *old;
                    contact.meets(motions);
                    contacts.push(contact);
                }
                continue;
            }
            flats.clear();
            let fast = b.vel.length();
            b.touches(&poses[i].turn, |spot, wall| {
                let place = b.at + spot;
                let gap = (place - wall.at).dot(wall.normal);
                let way = match b.soft {
                    true => (b.vel + b.spin.cross(spot) - wall.vel).dot(wall.normal),
                    false => -fast,
                };
                let soon = gap + way.min(0.0) * STEP;
                if soon > NEAR {
                    return;
                }
                let at = place - wall.normal * (gap * 0.5);
                let same = |f: &&mut Flat| f.normal.dot(wall.normal) > 0.999;
                let flat = match flats.iter_mut().find(same) {
                    Some(flat) => flat,
                    None => {
                        flats.push(Flat::new(wall));
                        let last = flats.len() - 1;
                        &mut flats[last]
                    }
                };
                flat.add(shape::Point { at, gap }, soon, b.soft);
            });
            for flat in &flats {
                let (hold, turning) = ((b.friction, b.bounce), [&still, &poses[i].turning]);
                let (normal, points) = (flat.normal, &flat.points[..flat.count]);
                let mut new =
                    Contact::new((0, i + 1), normal, points, hold, flat.vel, turning, motions);
                new.go_on_from(self.old(0, i + 1));
                contacts.push(new);
            }
        }
        for b in self.bodies.iter_mut().filter(|b| b.awake) {
            if b.gone - b.walls_from >= SAME {
                b.walls_from = b.gone;
            }
        }
    }

    fn solve(&self, motions: &mut [Motion], contacts: &mut [Contact]) {
        let (bodies, gravity) = (&self.bodies, self.gravity);
        let mut moving = bodies.iter().filter(|b| b.awake && b.form != Form::Player);
        let calm = !self.hurry && moving.all(|b| b.vel.length_squared() < CALM * CALM);
        solver::solve(motions, contacts, STEP, calm, |i, m, h| {
            let b = &bodies[i - 1];
            if !(b.awake || b.leans) || b.held_by != 0 {
                return;
            }
            m.vel.z -= gravity * (1.0 - b.lift * b.wet) * h;
            if b.form != Form::Player {
                m.vel *= 1.0 - (0.05 + 4.0 * b.lies + 2.5 * b.wet) * h;
                m.spin *= 1.0 - (0.4 + 6.0 * b.lies + 3.0 * b.wet) * h;
            }
        });
    }

    fn note(&mut self, contacts: &[Contact]) {
        for b in self.bodies.iter_mut().filter(|b| b.soft && b.awake) {
            b.in_air += STEP;
        }
        for c in contacts {
            // The normal goes from `a` to `b`.
            let above = if c.normal.z > 0.0 { c.b } else { c.a };
            if above > 0
                && self.bodies[above - 1].soft
                && c.normal.z.abs() > FLOOR
                && c.force() > 0.0
            {
                self.bodies[above - 1].in_air = 0.0;
            }
            let hardest = c.points().iter().max_by(|p, q| p.hit.total_cmp(&q.hit));
            if let Some(p) = hardest.filter(|p| p.hit > 80.0 && c.force() > 0.0) {
                let number = |i: usize| i.checked_sub(1).map_or(0, |i| self.bodies[i].id);
                let part = |i: usize| match i.checked_sub(1) {
                    Some(i) => self.bodies[i].vel.dot(c.normal),
                    None => 0.0,
                };
                self.bumps.push(Bump {
                    a: number(c.a),
                    b: number(c.b),
                    normal: c.normal,
                    at: self.bodies[c.b - 1].at + p.from_b,
                    speed: p.hit,
                    parts: [part(c.a), -part(c.b)],
                });
            }
        }
    }

    /// Takes over what the solver found.
    fn go(&mut self, motions: &[Motion]) {
        for (b, m) in self.bodies.iter_mut().zip(&motions[1..]) {
            if b.form == Form::Player || !b.awake {
                continue;
            }
            b.vel = m.vel.clamp_length_max(FASTEST);
            b.spin = m.spin.clamp_length_max(b.fastest_spin());
            b.at += m.moved;
            let went = m.moved.length();
            b.went += went;
            b.gone += went + m.turned.length() * b.half.length();
            // Good enough for a small turn, and quicker than with its sine.
            let half = m.turned * 0.5;
            b.turn = (Quat::from_xyzw(half.x, half.y, half.z, 1.0) * b.turn).normalize();
            let mut more = 1.0;
            if b.soft {
                let slow = b.in_air < 0.1 && b.next_way() < LAZY * STEP;
                b.lies = (b.lies + if slow { STEP } else { -STEP * 2.0 }).clamp(0.0, 5.0);
                more += 3.0 * b.lies;
            }
            let quiet = b.vel.length() < QUIET * more && b.spin.length() < QUIET_SPIN * more;
            b.still = if quiet { b.still + STEP } else { 0.0 };
        }
    }

    /// Bodies that touch each other go to sleep together.
    fn rest(&mut self) {
        let mut root: Vec<usize> = (0..=self.bodies.len()).collect();
        fn find(root: &mut [usize], mut i: usize) -> usize {
            while root[i] != i {
                root[i] = root[root[i]];
                i = root[i];
            }
            i
        }
        let moves = |i: usize| i > 0 && self.bodies[i - 1].form != Form::Player;
        for c in self.contacts.iter().filter(|c| moves(c.a) && moves(c.b)) {
            let (a, b) = (find(&mut root, c.a), find(&mut root, c.b));
            root[a.max(b)] = a.min(b);
        }
        let mut still = vec![f32::MAX; root.len()];
        for (i, b) in self.bodies.iter().enumerate() {
            let top = find(&mut root, i + 1);
            still[top] = still[top].min(b.still);
        }
        for i in 0..self.bodies.len() {
            let top = find(&mut root, i + 1);
            let group = self.bodies[top - 1].id;
            let b = &mut self.bodies[i];
            if b.form == Form::Player || !b.awake {
                continue;
            }
            b.group = group;
            if still[top] >= REST {
                b.awake = false;
                (b.vel, b.spin) = (Vec3::ZERO, Vec3::ZERO);
            }
        }
    }
}
