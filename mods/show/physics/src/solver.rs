//! Keeps bodies out of each other. Each point pushes only, softly, like a stiff spring; friction
//! holds each pair together with one force along the ground and one against turning.
//!
//! The way of doing it is known as "soft step": a step is cut in a few parts, and each part solves
//! the speeds twice: once with what pushes overlapping bodies apart, and, after they moved, once
//! without, so that the push adds no speed.
//!
//! The interpreter of the plugins makes each step of the work dear. So a contact works out once how
//! each of its forces changes the speed at the others, then finds all of them without a look at the
//! bodies, and tells those only the sum.

use glam::{Mat3, Vec3};

use crate::shape;

/// With 4 of them a column of ten crates never comes to rest.
const PARTS: usize = 5;
/// With more contacts than this it is less exact. Nobody sees that while things fly about, but high
/// towers that stand would fall: those need all parts.
const MANY: usize = 100;
const VERY_MANY: usize = 300;
/// Overlap that is left alone, and how fast more of it goes away.
const SLOP: f32 = 0.2;
const PUSH_OUT: f32 = 120.0;
/// How stiff the contacts are, in swings a second. Softer, and high towers bend and fall; more than a
/// quarter of the parts in a second, and they tremble.
const STIFF: f32 = 50.0;
/// Slower hits do not bounce.
const BOUNCE_FROM: f32 = 60.0;

/// What the solver needs to know of a body. Number 0 is the map and never moves.
#[derive(Debug, Clone, Copy, Default)]
pub struct Motion {
    pub vel: Vec3,
    pub spin: Vec3,
    /// How far it went and turned since the step began.
    pub moved: Vec3,
    pub turned: Vec3,
    pub inv_mass: f32,
}

/// The forces of a contact: one against turning, two along the ground, and one for each point.
const TWIST: usize = 0;
const SLIDE: usize = 1;
const POINTS: usize = 3;
const ROWS: usize = POINTS + 4;

/// One of the forces.
#[derive(Debug, Clone, Copy, Default)]
struct Row {
    /// How a turn of each body moves the place of the force along its direction.
    arm_a: Vec3,
    arm_b: Vec3,
    /// The same with the inertia: how the force turns each body.
    turn_a: Vec3,
    turn_b: Vec3,
    /// How much it changes the speed at the other forces, and what is needed to change its own.
    adds: [f32; ROWS],
    mass: f32,
    /// The speed of the ground along it, for lifts and doors.
    ground: f32,
    sum: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Point {
    /// From the middle of the second body, to know the point again in the next step.
    pub from_b: Vec3,
    pub gap: f32,
    /// How fast they came together when the step began.
    pub hit: f32,
    top: f32,
}

/// Two bodies that touch, or a body and a flat piece of the map.
#[derive(Debug, Clone, Copy, Default)]
pub struct Contact {
    /// `a` comes before `b`; 0 is the map.
    pub a: usize,
    pub b: usize,
    pub normal: Vec3,
    /// The two directions along the ground.
    slide: [Vec3; 2],
    pub friction: f32,
    pub bounce: f32,
    /// How far both bodies had gone when the contact was worked out.
    pub gone: f32,
    points: [Point; 4],
    /// With less than four points the last ones are all 0 and do nothing. The loops always do all of
    /// them: the compiler makes much better work of that.
    rows: [Row; ROWS],
    /// How many points there are.
    count: usize,
    /// How far the points are from their middle: the arm of the twist.
    reach: f32,
}

/// The turning of a body: its middle, and what a turning force does to it.
#[derive(Debug, Clone, Copy)]
pub struct Turning {
    pub at: Vec3,
    pub inertia: Mat3,
}

impl Contact {
    /// `points` are one to four places and gaps, `normal` goes from `a` to `b`, `ground` is the speed
    /// of `a` if that is a part of the map.
    pub fn new(
        (a, b): (usize, usize),
        normal: Vec3,
        points: &[shape::Point],
        (friction, bounce): (f32, f32),
        ground: Vec3,
        [ta, tb]: [&Turning; 2],
        motions: &[Motion],
    ) -> Self {
        let whole = motions[a].inv_mass + motions[b].inv_mass;
        let slide = normal.any_orthonormal_pair().into();
        let mut c = Self {
            a,
            b,
            normal,
            slide,
            friction,
            bounce,
            count: points.len(),
            ..Default::default()
        };
        // The map does not turn.
        let row = |row: &mut Row, arm_a: Vec3, arm_b: Vec3| {
            (row.arm_b, row.turn_b) = (arm_b, tb.inertia * arm_b);
            if a > 0 {
                (row.arm_a, row.turn_a) = (arm_a, ta.inertia * arm_a);
            }
        };
        let at = |to: &mut Row, place: Vec3, dir: Vec3| {
            let (from_a, from_b) = (place - ta.at, place - tb.at);
            row(to, from_a.cross(dir), from_b.cross(dir));
            to.ground = ground.dot(dir);
        };
        let part = 1.0 / points.len() as f32;
        let middle = points.iter().map(|p| p.at).sum::<Vec3>() * part;
        row(&mut c.rows[TWIST], normal, normal);
        at(&mut c.rows[SLIDE], middle, slide[0]);
        at(&mut c.rows[SLIDE + 1], middle, slide[1]);
        for (n, p) in points.iter().enumerate() {
            at(&mut c.rows[POINTS + n], p.at, normal);
            c.points[n].from_b = p.at - tb.at;
            c.points[n].gap = p.gap;
            c.reach += (p.at - middle).length() * part;
        }
        c.adds::<TWIST>(whole);
        c.adds::<SLIDE>(whole);
        c.adds::<{ SLIDE + 1 }>(whole);
        c.adds::<POINTS>(whole);
        c.adds::<{ POINTS + 1 }>(whole);
        c.adds::<{ POINTS + 2 }>(whole);
        c.adds::<{ POINTS + 3 }>(whole);
        c.meets(motions);
        c
    }

    /// Works out how much the force `ROW` changes the speed at itself and the ones after it.
    #[inline(always)]
    fn adds<const ROW: usize>(&mut self, whole: f32) {
        if ROW >= POINTS + self.count {
            return;
        }
        let of = self.rows[ROW];
        let mut adds = [0.0; ROWS];
        for i in ROW..ROWS {
            // The two slides and the points go in directions of their own.
            let same = (i == ROW && i != TWIST) || (i >= POINTS && ROW >= POINTS);
            adds[i] = of.turn_b.dot(self.rows[i].arm_b) + if same { whole } else { 0.0 };
        }
        if self.a > 0 {
            for i in ROW..ROWS {
                adds[i] += of.turn_a.dot(self.rows[i].arm_a);
            }
        }
        let row = &mut self.rows[ROW];
        row.adds = adds;
        row.mass = if adds[ROW] > 0.0 {
            1.0 / adds[ROW]
        } else {
            0.0
        };
    }

    /// The start of a step: how fast the bodies come together at each point.
    pub fn meets(&mut self, motions: &[Motion]) {
        let speeds = self.speeds(&motions[self.a], &motions[self.b]);
        for (p, speed) in self.points.iter_mut().zip(&speeds[POINTS..]) {
            (p.hit, p.top) = (-speed, 0.0);
        }
    }

    /// Starts with the forces of the last step: a tower stands because of that.
    pub fn go_on_from(&mut self, old: &[Contact]) {
        let Some(old) = old.iter().find(|c| c.normal.dot(self.normal) > 0.9) else {
            return;
        };
        for n in 0..self.count {
            let from = self.points[n].from_b;
            let near = |q: &Point| (q.from_b - from).length_squared();
            let (mut best, mut sum) = (9.0, 0.0);
            for (q, row) in old.points().iter().zip(&old.rows[POINTS..]) {
                if near(q) < best {
                    (best, sum) = (near(q), row.sum);
                }
            }
            self.rows[POINTS + n].sum = sum;
        }
        let held = old.slide[0] * old.rows[SLIDE].sum + old.slide[1] * old.rows[SLIDE + 1].sum;
        self.rows[SLIDE].sum = held.dot(self.slide[0]);
        self.rows[SLIDE + 1].sum = held.dot(self.slide[1]);
        self.rows[TWIST].sum = old.rows[TWIST].sum;
    }

    pub fn points(&self) -> &[Point] {
        &self.points[..self.count]
    }

    /// How hard the whole contact pressed at the end of the step.
    pub fn force(&self) -> f32 {
        let [.., a, b, c, d] = &self.rows;
        a.sum + b.sum + c.sum + d.sum
    }

    /// The speed at each force, along it.
    #[inline(always)]
    fn speeds(&self, a: &Motion, b: &Motion) -> [f32; ROWS] {
        let way = b.vel - a.vel;
        let down = self.normal.dot(way);
        let slide = self.slide.map(|dir| dir.dot(way));
        let mut out = [0.0, slide[0], slide[1], down, down, down, down];
        for i in 0..ROWS {
            let row = &self.rows[i];
            out[i] += row.arm_b.dot(b.spin) - row.ground;
        }
        if self.a > 0 {
            for i in 0..ROWS {
                out[i] -= self.rows[i].arm_a.dot(a.spin);
            }
        }
        out
    }

    /// How far each point went along the normal since the step began.
    #[inline(always)]
    fn moved(&self, a: &Motion, b: &Motion) -> [f32; 4] {
        let mut out = [self.normal.dot(b.moved - a.moved); 4];
        for i in 0..4 {
            out[i] += self.rows[POINTS + i].arm_b.dot(b.turned);
        }
        if self.a > 0 {
            for i in 0..4 {
                out[i] -= self.rows[POINTS + i].arm_a.dot(a.turned);
            }
        }
        out
    }

    /// Gives the bodies the push of all forces together.
    #[inline(always)]
    fn push(&self, a: &mut Motion, b: &mut Motion, by: &[f32; ROWS]) {
        let mut turn = b.spin;
        for i in 0..ROWS {
            turn += self.rows[i].turn_b * by[i];
        }
        b.spin = turn;
        let down = by[POINTS] + by[POINTS + 1] + by[POINTS + 2] + by[POINTS + 3];
        let slide = self.slide[0] * by[SLIDE] + self.slide[1] * by[SLIDE + 1];
        let push = self.normal * down + slide;
        b.vel += push * b.inv_mass;
        if self.a > 0 {
            let mut turn = a.spin;
            for i in 0..ROWS {
                turn -= self.rows[i].turn_a * by[i];
            }
            a.spin = turn;
            a.vel -= push * a.inv_mass;
        }
    }

    fn start(&self, a: &mut Motion, b: &mut Motion) {
        if self.is_idle() {
            return;
        }
        let mut sums = [0.0; ROWS];
        for i in 0..ROWS {
            sums[i] = self.rows[i].sum;
        }
        self.push(a, b, &sums);
    }

    fn solve(&mut self, a: &mut Motion, b: &mut Motion, soft: Option<&Soft>, h: f32) {
        let mut speeds = self.speeds(a, b);
        let moved = self.moved(a, b);
        // Many are only near each other, or fly apart.
        let mut apart = self.is_idle();
        for i in 0..4 {
            let used = i < self.count;
            apart &= !used || self.points[i].gap + moved[i] + speeds[POINTS + i] * h > 0.0;
        }
        if apart {
            return;
        }
        let limit = self.friction * self.force();
        let pushes = [
            self.hold::<TWIST>(&mut speeds, limit * self.reach),
            self.hold::<SLIDE>(&mut speeds, limit),
            self.hold::<{ SLIDE + 1 }>(&mut speeds, limit),
            self.press::<0, POINTS>(&mut speeds, &moved, soft, h),
            self.press::<1, { POINTS + 1 }>(&mut speeds, &moved, soft, h),
            self.press::<2, { POINTS + 2 }>(&mut speeds, &moved, soft, h),
            self.press::<3, { POINTS + 3 }>(&mut speeds, &moved, soft, h),
        ];
        self.push(a, b, &pushes);
    }

    /// Whether it has no force at all.
    #[inline(always)]
    fn is_idle(&self) -> bool {
        let [a, b, c, ..] = &self.rows;
        self.force() == 0.0 && a.sum == 0.0 && b.sum == 0.0 && c.sum == 0.0
    }

    /// Brings the speed along the ground to 0 with at most `limit` of force.
    #[inline(always)]
    fn hold<const ROW: usize>(&mut self, speeds: &mut [f32; ROWS], limit: f32) -> f32 {
        let row = &self.rows[ROW];
        let new = (row.sum - row.mass * speeds[ROW]).max(-limit).min(limit);
        self.now::<ROW>(speeds, new)
    }

    /// Keeps a point out of the other body.
    #[inline(always)]
    fn press<const POINT: usize, const ROW: usize>(
        &mut self,
        speeds: &mut [f32; ROWS],
        moved: &[f32; 4],
        soft: Option<&Soft>,
        h: f32,
    ) -> f32 {
        let (row, p) = (&self.rows[ROW], &mut self.points[POINT]);
        let gap = p.gap + moved[POINT];
        let new = match soft {
            _ if gap > 0.0 => row.sum - row.mass * (speeds[ROW] + gap / h),
            Some(soft) => {
                let push = (soft.rate * (gap + SLOP).min(0.0)).max(-PUSH_OUT);
                let by = row.mass * soft.mass * (speeds[ROW] + push);
                row.sum - by - soft.give * row.sum
            }
            None => row.sum - row.mass * speeds[ROW],
        };
        let new = new.max(0.0);
        p.top = p.top.max(new);
        self.now::<ROW>(speeds, new)
    }

    /// The force of a row is `new` from now on; how much more that is than before.
    #[inline(always)]
    fn now<const ROW: usize>(&mut self, speeds: &mut [f32; ROWS], new: f32) -> f32 {
        let row = &mut self.rows[ROW];
        let by = new - row.sum;
        row.sum = new;
        for i in ROW + 1..ROWS {
            speeds[i] += row.adds[i] * by;
        }
        by
    }

    fn bounce(&mut self, a: &mut Motion, b: &mut Motion) {
        let mut points = self.points().iter();
        if !points.any(|p| p.hit >= BOUNCE_FROM && p.top > 0.0) {
            return;
        }
        let mut speeds = self.speeds(a, b);
        let mut pushes = [0.0; ROWS];
        for i in POINTS..ROWS {
            let p = &mut self.points[i - POINTS];
            if p.hit < BOUNCE_FROM || p.top == 0.0 {
                continue;
            }
            let row = &mut self.rows[i];
            let new = row.sum - row.mass * (speeds[i] - self.bounce * p.hit);
            let new = new.max(0.0);
            p.top = p.top.max(new);
            pushes[i] = new - row.sum;
            row.sum = new;
            for j in i + 1..ROWS {
                speeds[j] += row.adds[j] * pushes[i];
            }
        }
        self.push(a, b, &pushes);
    }

    /// After the step: the points went on with the bodies.
    fn end(&mut self, a: &Motion, b: &Motion) {
        let moved = self.moved(a, b);
        for (p, moved) in self.points.iter_mut().zip(moved) {
            p.gap += moved;
        }
    }
}

/// How a stiff spring with much damping behaves in one part of a step.
struct Soft {
    rate: f32,
    mass: f32,
    give: f32,
}

impl Soft {
    fn new(per_second: f32, h: f32) -> Self {
        let omega = std::f32::consts::TAU * per_second;
        let a = 2.0 * 10.0 + h * omega;
        let b = h * omega * a;
        Self {
            rate: omega / a,
            mass: b / (1.0 + b),
            give: 1.0 / (1.0 + b),
        }
    }
}

/// Moves everything on by `dt`. `pull` gives the change of the speeds of a body in a part of that;
/// `calm` says that nothing is fast.
pub fn solve(
    motions: &mut [Motion],
    contacts: &mut [Contact],
    dt: f32,
    calm: bool,
    pull: impl Fn(usize, &mut Motion, f32),
) {
    let parts = match contacts.len() {
        0..MANY => PARTS,
        MANY..VERY_MANY if calm => PARTS,
        MANY..VERY_MANY => 3,
        _ if calm => 3,
        _ => 2,
    };
    let h = dt / parts as f32;
    let soft = Soft::new(STIFF.min(0.25 / h), h);
    for _ in 0..parts {
        for (i, m) in motions.iter_mut().enumerate().skip(1) {
            pull(i, m, h);
        }
        for c in contacts.iter() {
            both(motions, c.a, c.b, |a, b| c.start(a, b));
        }
        for c in contacts.iter_mut() {
            both(motions, c.a, c.b, |a, b| c.solve(a, b, Some(&soft), h));
        }
        for m in &mut *motions {
            m.moved += m.vel * h;
            m.turned += m.spin * h;
        }
        for c in contacts.iter_mut() {
            both(motions, c.a, c.b, |a, b| c.solve(a, b, None, h));
        }
    }
    for c in contacts.iter_mut() {
        both(motions, c.a, c.b, |a, b| {
            if c.bounce > 0.0 {
                c.bounce(a, b);
            }
            c.end(a, b);
        });
    }
}

/// `a` comes before `b`.
fn both(motions: &mut [Motion], a: usize, b: usize, f: impl FnOnce(&mut Motion, &mut Motion)) {
    let (low, high) = motions.split_at_mut(b);
    f(&mut low[a], &mut high[0]);
}
