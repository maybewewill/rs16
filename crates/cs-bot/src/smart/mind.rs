//! One player: eyes and ears, what to do next, where to look, and the fight.

mod hands;
mod hostages;
mod look;
mod pick;
mod throws;

use glam::{Vec2, Vec3};

use super::board::Contact;
use super::fight::{burst, clip, draw, gun, load, mate_in_line};
use super::hand::{Grip, Hand};
use super::legs::{Legs, Step, towards};
use super::map::{Cell, DIRS, Goal, GoalKind};
use super::sight::{self, Glimpse};
use super::skill::{clumsy, lerp};
use super::team::{Ask, Job, Phase};
use super::throw::{self, Throw};
use super::{Act, Around, Dice, Id, Mate, Me, Scratch, Smart, Team};
use crate::combat::angle_diff;
use crate::profile::{BotTeam, BotWeapon as W};
use crate::tactics::{RadioMessage, SoundKind};

/// Seconds between two thoughts; the hand and the feet go on in between.
const THINK: f32 = 0.1;
/// Remembered places of an enemy in sight.
const TRAIL: usize = 8;

/// An enemy in sight, or just out of it.
#[derive(Debug, Clone)]
struct Eye {
    id: Id,
    first: f32,
    last: f32,
    /// 1: noticed.
    sure: f32,
    noticed: bool,
    /// When the finger can be on the trigger.
    ready: f32,
    glimpse: Glimpse,
    trail: [(f32, Vec3); TRAIL],
    /// Whether this one looks at us.
    faces: bool,
    weapon: Option<W>,
    vel: Vec3,
}

impl Eye {
    fn put(&mut self, now: f32, spot: Vec3) {
        if now - self.trail[0].0 > 0.02 {
            self.trail.rotate_right(1);
            self.trail[0] = (now, spot);
        }
    }

    /// Where it was `lag` seconds ago, and how fast it moved then.
    fn seen_at(&self, when: f32) -> (Vec3, Vec3) {
        let at = |t: f32| -> Vec3 {
            for w in self.trail.windows(2) {
                let ((t1, b), (t0, a)) = (w[0], w[1]);
                if t >= t1 {
                    return b;
                }
                if t >= t0 && t1 > t0 {
                    return a.lerp(b, (t - t0) / (t1 - t0));
                }
            }
            self.trail[TRAIL - 1].1
        };
        let oldest = self.trail[TRAIL - 1].0.max(when - 0.12);
        let (a, b) = (at(oldest), at(when));
        let vel = if when - oldest > 0.03 {
            (b - a) / (when - oldest)
        } else {
            Vec3::ZERO
        };
        (b, vel.clamp_length_max(320.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Throwing {
    throw: Throw,
    /// What it is thrown at, and how near it has to get.
    want: (Vec3, f32),
    /// Where one has to stand for it.
    from: Vec3,
    since: f32,
    pin: Option<f32>,
    had: u8,
}

/// Behind something, to load or to come back from somewhere else.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cover {
    cell: Cell,
    until: f32,
}

#[derive(Debug, Clone)]
pub struct Mind {
    pub id: Id,
    dice: Dice,
    pub hand: Hand,
    pub legs: Legs,
    eyes: Vec<Eye>,
    next_think: f32,
    last_command: f32,
    cell: Option<Cell>,
    round: u32,

    job: Job,
    /// The way over the places, and where on it we are.
    way: Vec<Cell>,
    way_made: f32,
    /// Where the feet go right now.
    goal: Option<Vec3>,
    quiet: bool,
    stand: bool,
    duck_until: f32,
    /// Places without a way to them.
    nope: Vec<(Cell, f32)>,

    look: Option<Vec3>,
    look_until: f32,
    /// When the eyes chose where to look.
    looked: f32,
    grip: Grip,

    target: Option<Id>,
    shots: u8,
    pause: f32,
    clip: u16,
    pulled: bool,
    dance: (f32, f32),
    cover: Option<Cover>,
    /// Until when it does not go into cover.
    dares: f32,
    /// Who pushes us back through a narrow way, and until when.
    pushed: (Id, f32),
    /// Since when mates want to pass while an enemy keeps us here, and when they last did.
    asked: (f32, f32),
    /// Since when a mate stands between us and an enemy in sight, and when that was last so.
    masked: (f32, f32),
    /// Until when we step out from behind them.
    beside: f32,
    /// Until when we go on although one is in sight.
    goes_on: f32,
    /// The last enemy seen and lost.
    lost: Option<(Id, Vec3, f32)>,
    spray: f32,
    /// How long the finger goes on after an enemy is gone.
    late: f32,
    head: bool,

    throwing: Option<Throwing>,
    /// This throw is the flash the group waits for: the seconds the others run until they see it,
    /// and the moment to start once it is in the air.
    opens: Option<(f32, Option<f32>)>,
    /// How many ways to throw it were tried.
    opens_tried: u8,
    next_idea: f32,
    away: Option<(Vec3, f32)>,

    heard: f32,
    health: f32,
    hurt: f32,
    /// The last sign of an enemy.
    alarm: f32,
    used: f32,
    say: Option<RadioMessage>,
    settled: bool,
    /// What we try to break or to open: where, since when, and when we last did.
    hit: (Vec3, f32, f32),
    /// Something that did not break, and until when we leave it alone.
    tough: Option<(Vec3, f32)>,
    /// Places we did not get to, and until when we go around them.
    barred: Vec<(Cell, f32)>,
    /// Something locked on the way, to tell the others.
    locked: Option<Cell>,
    /// Since when, or when everything was tried again.
    settled_at: f32,
    /// Until when we get away from a place no way begins at.
    astray: f32,
    /// Places the feet were at lately, the newest last.
    trail: Vec<Vec3>,
    /// Where the feet are since when, although they want to go.
    jam: (Vec3, f32),
    /// Since when the place for the bomb is near.
    at_plant: f32,
    /// Whether a wall is right in front of the eyes: nobody turns away from that slowly.
    hurry: bool,
    /// Where the view is wider than at `look`.
    wide: Option<Vec3>,
    /// A button that opens the way, and until when we try to get there.
    button: Option<(Vec3, f32)>,
    /// Since when we stand before it.
    at_button: f32,
    /// The hostage that stays behind: since when it comes no nearer, how far it was, and how often
    /// we went back for it.
    behind: (f32, f32, u8),
    /// A weapon on the floor that we get, and when to look for one again.
    gun: Option<pick::Gun>,
    gun_look: f32,
    drop: Option<W>,
}

/// Notes that something is so `now`: since when without a break, and when last.
fn since(t: &mut (f32, f32), now: f32) {
    if !(0.0..0.3).contains(&(now - t.1)) {
        t.0 = now;
    }
    t.1 = now;
}

/// Whether that is so now, and for longer than `secs`.
fn long(t: (f32, f32), secs: f32, now: f32) -> bool {
    (0.0..0.3).contains(&(now - t.1)) && now - t.0 > secs
}

impl Mind {
    pub fn new(id: Id, seed: u64) -> Self {
        let mut dice = Dice(seed);
        let first = dice.unit() * THINK;
        Self {
            id,
            dice,
            hand: Hand::default(),
            legs: Legs::default(),
            eyes: Vec::new(),
            next_think: first,
            last_command: 0.0,
            cell: None,
            round: u32::MAX,
            job: Job::Hunt,
            way: Vec::new(),
            way_made: -100.0,
            goal: None,
            quiet: false,
            stand: false,
            duck_until: 0.0,
            nope: Vec::new(),
            look: None,
            look_until: 0.0,
            looked: 0.0,
            grip: Grip::Calm,
            target: None,
            shots: 0,
            pause: 0.0,
            clip: 0,
            pulled: false,
            dance: (1.0, 0.0),
            cover: None,
            dares: -100.0,
            pushed: (0, -100.0),
            asked: (-100.0, -100.0),
            masked: (-100.0, -100.0),
            beside: -100.0,
            goes_on: -100.0,
            lost: None,
            spray: 0.0,
            late: 0.1,
            head: true,
            throwing: None,
            opens: None,
            opens_tried: 0,
            next_idea: 0.0,
            away: None,
            heard: 0.0,
            health: 100.0,
            hurt: -100.0,
            alarm: -100.0,
            used: -100.0,
            say: None,
            settled: false,
            hit: (Vec3::ZERO, -100.0, -100.0),
            tough: None,
            barred: Vec::new(),
            locked: None,
            settled_at: 0.0,
            astray: 0.0,
            trail: Vec::new(),
            jam: (Vec3::ZERO, 0.0),
            at_plant: 0.0,
            wide: None,
            hurry: false,
            button: None,
            at_button: -100.0,
            behind: (0.0, 0.0, 0),
            gun: None,
            gun_look: 0.0,
            drop: None,
        }
    }

    /// The enemies noticed right now.
    pub fn sees(&self) -> impl Iterator<Item = Id> + '_ {
        let now = self.last_command;
        self.eyes
            .iter()
            .filter(move |e| e.noticed && now - e.last < 0.15)
            .map(|e| e.id)
    }

    /// In a word, for people and plugins.
    pub fn doing(&self) -> &'static str {
        if self.target.is_some() {
            return "fight";
        }
        match self.job {
            Job::Hunt => "hunt",
            Job::Attack { .. } => "move",
            Job::Hold { .. } => "guard",
            Job::Plant { .. } => "plant",
            Job::Defuse => "defuse",
            Job::Fetch(_) => "fetch",
            Job::Rescue { .. } | Job::Lead { .. } => "rescue",
            Job::Follow(_) => "escort",
            Job::Save { .. } => "escape",
        }
    }

    /// For somebody who looks for a mistake: what it wants, and why it does not get on.
    pub fn why(&self) -> String {
        let fight = if self.target.is_some() {
            "fights, "
        } else {
            ""
        };
        let cover = if self.cover.is_some() {
            "into cover, "
        } else {
            ""
        };
        let throws = self
            .throwing
            .map(|t| format!("throws {:?} pin {:?}, ", t.throw.kind, t.pin));
        let throws = throws.unwrap_or_default();
        let look = self.wide.or(self.look).unwrap_or(Vec3::ZERO);
        format!(
            "{:?}, looks at {look:.0} {:?}{}, {fight}{cover}{throws}stand {}, no way to {:?}, {}",
            self.job,
            self.grip,
            if self.wide.is_some() { " wide" } else { "" },
            self.stand,
            self.nope,
            self.legs.why()
        )
    }

    /// Where the ladder is that the way goes over next.
    pub fn to_ladder(&self, me: &Me) -> Option<Vec2> {
        self.legs.climbs().then(|| self.legs.heading(me))
    }

    pub fn job(&self) -> Job {
        self.job
    }

    /// Nowhere to go on this map: only looks around and fights.
    pub fn settled(&self) -> bool {
        self.settled
    }

    fn new_round(&mut self, me: &Me, now: f32) {
        let settled = self.settled;
        let mut hand = Hand::default();
        hand.set(me.yaw, 0.0);
        *self = Self {
            hand,
            settled,
            ..Self::new(self.id, self.dice.0)
        };
        self.last_command = now;
        self.heard = now;
        self.health = me.health;
        self.next_think = now + self.dice.unit() * THINK;
    }

    /// What the player does now. To be called for every command, about 30 times a second.
    pub fn command(
        &mut self,
        me: &Me,
        a: &Around<'_>,
        team: &mut Team,
        scratch: &mut Scratch,
    ) -> Act {
        let now = a.round.now;
        if self.round != a.round.number || now < self.last_command - 0.5 {
            self.new_round(me, now);
            self.round = a.round.number;
        }
        let dt = (now - self.last_command).clamp(0.005, 0.1);
        self.last_command = now;
        if now >= self.next_think {
            // With nowhere to go there is little to think about.
            let pause = if self.settled && self.target.is_none() {
                3.0 * THINK
            } else {
                THINK
            };
            self.next_think = now + pause;
            self.think(me, a, team, scratch);
        }
        self.track(me, a);

        let mut act = Act {
            weapon: Some(me.weapon()),
            say: self.say.take(),
            drop: self.drop.take(),
            ..Act::default()
        };
        let mut step = Step::default();
        let moves = self.goal.is_some() && !self.stand;
        if moves || me.ladder.is_some() {
            step = self.legs.walk(me, a, &mut self.dice);
            if self.legs.halted(now) && me.ladder.is_none() {
                self.ask(me, self.legs.heading(me), a, team);
            }
        }
        (act.go, act.way) = (step.go, step.go);
        act.jump = step.jump;
        act.duck = step.duck || now < self.duck_until;
        // Ducked one makes no noise anyway, and with both keys, or with half of the speed as in
        // front of a ladder, one hardly moves at all.
        act.quiet = self.quiet && !step.ladder && !me.ducked && step.go.length() > 0.8;
        self.act_with_hands(me, a, &step, &mut act, dt);
        act.yaw = self.hand.yaw;
        act.pitch = self.hand.pitch;
        act
    }

    /// The enemy we aim at moves between two thoughts.
    fn track(&mut self, me: &Me, a: &Around<'_>) {
        let now = a.round.now;
        let Some(eye) = self.eyes.iter_mut().find(|e| Some(e.id) == self.target) else {
            return;
        };
        if let Some(o) = a.others.iter().find(|o| o.id == eye.id)
            && let Some(g) = sight::look(a.world, me, o, a.smokes)
        {
            eye.last = now;
            eye.glimpse = g;
            eye.vel = o.vel;
            eye.put(now, g.spot);
        }
    }

    // ---- Ten times a second: seeing, hearing, deciding. ----

    fn think(&mut self, me: &Me, a: &Around<'_>, team: &mut Team, scratch: &mut Scratch) {
        let now = a.round.now;
        self.cell = a.map.at(a.mesh, me.feet() + Vec3::Z * 8.0).or(self.cell);
        self.see(me, a, team);
        self.hear(me, a, team);
        if me.health < self.health - 1.0 {
            self.hurt = now;
            self.alarm = now;
        }
        self.health = me.health;
        self.choose_target(me, a);
        if self.job != team.job(self.id, now) {
            self.job = team.job(self.id, now);
            self.way_made = -100.0;
            self.stand = false;
        }
        self.decide(me, a, team, scratch);
        let free = self.throwing.is_none() && self.target.is_none() && a.order.is_none();
        self.flash_for_all(me, a, team, scratch, free);
        let free = free && self.throwing.is_none();
        if free && now >= self.next_idea {
            self.next_idea = now + 0.7 + self.dice.unit() * 0.6;
            self.throw_something(me, a, team, scratch);
        }
        if now >= self.look_until || self.look.is_none() || self.at_a_wall(me, a) {
            self.look_somewhere(me, a, team);
        }
        self.wide = self.widen(me, a);
        let nose = me.eye + Vec2::from_angle(self.hand.yaw.to_radians()).extend(0.0) * 900.0;
        self.hurry = self.goal.is_some() && self.clear(me, nose, a) < 270.0;
    }

    fn see(&mut self, me: &Me, a: &Around<'_>, team: &mut Team) {
        let now = a.round.now;
        let enters = self.enters(a);
        for o in a.others {
            let Some(g) = sight::look(a.world, me, o, a.smokes) else {
                continue;
            };
            let faces = {
                let (yaw, _) = Smart::angles(o.eye, me.eye);
                angle_diff(o.yaw, yaw).abs() < 20.0
            };
            let i = match self.eyes.iter().position(|e| e.id == o.id) {
                Some(i) if now - self.eyes[i].last < 1.2 => i,
                old => {
                    let new = Eye {
                        id: o.id,
                        first: now,
                        last: now,
                        sure: 0.0,
                        noticed: false,
                        ready: 0.0,
                        glimpse: g,
                        trail: [(now, g.spot); TRAIL],
                        faces,
                        weapon: o.weapon,
                        vel: o.vel,
                    };
                    match old {
                        Some(i) => {
                            self.eyes[i] = new;
                            i
                        }
                        None => {
                            self.eyes.push(new);
                            self.eyes.len() - 1
                        }
                    }
                }
            };
            let again = now - self.eyes[i].last > 0.25;
            let eye = &mut self.eyes[i];
            eye.last = now;
            eye.glimpse = g;
            eye.faces = faces;
            eye.weapon = o.weapon;
            eye.vel = o.vel;
            eye.put(now, g.spot);
            if !eye.noticed {
                // At the edge of the screen and far away things are noticed later.
                let wide = (g.aside / (me.fov * 0.5)).min(1.2);
                let small = (1500.0 / g.far.max(300.0)).min(1.0) * (90.0 / me.fov).min(2.5);
                let mut rate = lerp(12.0, 2.2, wide) * lerp(0.5, 1.25, a.skill.senses);
                rate *= small.clamp(0.35, 1.0);
                if o.vel.length_squared() > 100.0 * 100.0 {
                    rate *= 1.3;
                }
                if now - self.alarm < 3.0 || enters {
                    rate *= 1.5;
                }
                if a.noises.iter().any(|n| {
                    n.from == Some(o.id)
                        && n.kind == SoundKind::Gunfire
                        && now - n.time < 0.4
                        && me.pos.distance(n.pos) < n.reach * a.skill.ears()
                }) {
                    rate *= 2.0;
                }
                eye.sure += rate * THINK;
                if eye.sure >= 1.0 {
                    eye.noticed = true;
                    let react = a.skill.reaction_secs(&mut self.dice);
                    // Who waits for somebody right there is faster, but never faster than a person.
                    let waited = if g.aside < 7.0 && self.grip != Grip::Calm {
                        0.75
                    } else {
                        1.0
                    };
                    eye.ready = (now + react * waited).max(eye.first + 0.15);
                }
            } else if again {
                eye.ready = eye.ready.max(now + 0.15);
            }
            if self.eyes[i].noticed {
                self.alarm = now;
                if let Some(cell) = a.map.at(a.mesh, o.pos - Vec3::Z * 28.0) {
                    let seen = Contact {
                        pos: o.pos,
                        vel: o.vel,
                        cell,
                        time: now,
                        by: self.id,
                        seen: true,
                    };
                    let fresh = team
                        .board
                        .foe(o.id)
                        .and_then(|f| f.contact(self.id))
                        .is_none_or(|c| now - c.time > 12.0);
                    team.board.report(o.id, seen, a.skill.telling_secs());
                    team.met(cell, a.round.age);
                    if fresh && self.dice.chance(0.5) {
                        self.say = Some(RadioMessage::EnemySpotted);
                    }
                }
                if let Some(f) = team.board.foe_mut(o.id) {
                    f.weapon = o.weapon;
                    f.bomb |= o.bomb;
                }
                self.lost = Some((o.id, o.pos, now));
            }
        }
        self.eyes.retain(|e| now - e.last < 2.0);
    }

    fn hear(&mut self, me: &Me, a: &Around<'_>, team: &mut Team) {
        let now = a.round.now;
        let mut loudest: Option<(f32, Vec3)> = None;
        for n in a
            .noises
            .iter()
            .filter(|n| n.time > self.heard && n.time <= now)
        {
            if n.team == Some(me.team) || n.from == Some(self.id) {
                continue;
            }
            let far = me.pos.distance(n.pos);
            let ears = n.reach * a.skill.ears();
            if far > ears {
                continue;
            }
            // From far away one only knows about where.
            let miss = far * lerp(0.24, 0.05, a.skill.senses);
            let off = Vec3::new(self.dice.bell(), self.dice.bell(), 0.0) * miss;
            let at = n.pos + off;
            let near = 1.0 - far / ears;
            if loudest.is_none_or(|l| near > l.0) {
                loudest = Some((near, at));
            }
            if let Some(cell) = a.map.at(a.mesh, at)
                && let Some(id) = team
                    .board
                    .who(a.map, cell, now, self.id)
                    .filter(|_| n.from.is_some())
                && team
                    .board
                    .foe(id)
                    .and_then(|f| f.contact(self.id))
                    .is_none_or(|c| now - c.time > 0.4)
            {
                let heard = Contact {
                    pos: at,
                    vel: Vec3::ZERO,
                    cell,
                    time: now,
                    by: self.id,
                    seen: false,
                };
                team.board.report(id, heard, a.skill.telling_secs());
            }
        }
        self.heard = now;
        if let Some((near, at)) = loudest {
            self.alarm = now;
            // Hit from somewhere, or somebody right here: look there.
            let hit = now - self.hurt < 0.4;
            if self.target.is_none() && (hit || (near > 0.55 && now >= self.look_until - 0.3)) {
                self.look = Some(at.with_z(at.z.max(me.eye.z - 60.0)));
                self.look_until = now + 0.7;
                self.grip = Grip::Alert;
            }
        }
    }

    fn choose_target(&mut self, me: &Me, a: &Around<'_>) {
        let now = a.round.now;
        let near = |e: &Eye| {
            let mut s = 1000.0 / (300.0 + e.glimpse.far) - e.glimpse.aside * 0.006;
            s += if e.faces { 0.45 } else { 0.0 };
            s += if Some(e.id) == self.target { 0.5 } else { 0.0 };
            s += if a.round.planted.is_some_and(|p| p.defuser == Some(e.id)) {
                1.5
            } else {
                0.0
            };
            s
        };
        let seen = self.eyes.iter().filter(|e| e.noticed && now - e.last < 0.2);
        let best = seen
            .max_by(|x, y| near(x).total_cmp(&near(y)))
            .map(|e| (e.id, e.glimpse.far));
        let new = best.map(|b| b.0);
        if new != self.target {
            if let Some((_, far)) = best {
                self.new_burst(me, far, a);
                // Good players go for the head, as long as it is not too small.
                let head = gun(me.weapon()).head && far < 1900.0;
                self.head = head && self.dice.chance(lerp(0.15, 0.95, a.skill.aim));
                self.pause = 0.0;
            } else {
                let old = self.eyes.iter().find(|e| Some(e.id) == self.target);
                self.spray = old.map_or(now, |e| e.last + self.late);
            }
            self.target = new;
        }
    }

    fn new_burst(&mut self, me: &Me, far: f32, a: &Around<'_>) {
        let (shots, pause) = burst(me.weapon(), far, &a.skill, &mut self.dice);
        self.shots = shots;
        self.pause = a.round.now + pause;
        self.late = self.dice.between(0.05, lerp(0.1, 0.28, a.skill.tactics));
    }

    // ---- What to do ----

    fn decide(&mut self, me: &Me, a: &Around<'_>, team: &mut Team, scratch: &mut Scratch) {
        let now = a.round.now;
        self.quiet = false;
        if me.blind() {
            return self.blinded(me, a, scratch);
        }
        if self.throwing.is_some_and(|t| now - t.since < 6.0)
            || (now < self.astray && self.target.is_none())
        {
            self.stand = false;
            return;
        }
        if self.target.is_some() && a.order.is_none_or(|o| o.go.is_none()) {
            return self.in_fight(me, a, team, scratch);
        }
        if let Some(order) = a.order {
            return self.obey(me, order, a, team, scratch);
        }
        if let Some(c) = self.cover {
            let loading = me.reloading || load(&me.inv, me.weapon(), 0.0);
            if now < c.until || (loading && now < c.until + 3.0) {
                self.stand = false;
                self.go(me, a.map.place(c.cell).floor, a, scratch);
                return;
            }
            self.cover = None;
            self.way_made = -100.0;
        }
        // Just lost: they come out again, or we go after them.
        if let Some((_, at, when)) = self.lost {
            let sniper = me.weapon().is_sniper();
            let wait = lerp(1.6, 0.5, a.skill.aggression) + if sniper { 1.5 } else { 0.0 };
            let urgent = matches!(self.job, Job::Defuse | Job::Plant { .. } | Job::Lead { .. });
            let waits = now - when < wait && !urgent && !team.all_in;
            if waits && !self.gives_way(me, a, team) {
                self.stand = true;
                self.look = Some(at + Vec3::Z * 20.0);
                self.look_until = now + 0.2;
                self.grip = Grip::Alert;
                return;
            }
        }
        self.stand = false;
        self.do_job(me, a, team, scratch);
    }

    fn blinded(&mut self, me: &Me, a: &Around<'_>, scratch: &mut Scratch) {
        let now = a.round.now;
        self.target = None;
        self.throwing = None;
        // Where the enemy was, for a moment, then back into cover.
        if let Some((_, at, when)) = self.lost
            && now - when < 1.0
        {
            self.spray = self.spray.max(now + 0.15);
            self.look = Some(at);
            self.look_until = now + 0.3;
        }
        if self.cover.is_none() {
            self.take_cover(me, a, 2.0);
        }
        self.stand = self.cover.is_none();
        if let Some(c) = self.cover {
            self.go(me, a.map.place(c.cell).floor, a, scratch);
        }
    }

    /// Finds a near place that the enemies in sight cannot see.
    fn take_cover(&mut self, me: &Me, a: &Around<'_>, secs: f32) -> bool {
        let now = a.round.now;
        let Some(here) = self.cell else { return false };
        let mut from: Vec<Cell> = Vec::new();
        for e in self.eyes.iter().filter(|e| e.noticed && now - e.last < 1.5) {
            from.extend(a.map.at(a.mesh, e.trail[0].1 - Vec3::Z * 28.0));
        }
        if let Some((_, at, when)) = self.lost
            && now - when < 3.0
        {
            from.extend(a.map.at(a.mesh, at - Vec3::Z * 28.0));
        }
        if from.is_empty() {
            return false;
        }
        let mut best: Option<(f32, Cell)> = None;
        for c in 0..a.map.len() as Cell {
            let near = a.map.secs(here, c);
            if near > 1.8 || from.iter().any(|f| a.map.sees(*f, c)) {
                continue;
            }
            // Not past them.
            let floor = a.map.place(c).floor;
            let closer = from.iter().any(|f| {
                let f = a.map.place(*f).floor;
                f.distance(floor) + 60.0 < f.distance(me.pos)
            });
            let mates = a
                .mates
                .iter()
                .filter(|m| m.pos.distance(floor) < 500.0)
                .count()
                .min(2) as f32;
            let score = near + if closer { 1.0 } else { 0.0 } - mates * 0.15;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, c));
            }
        }
        self.cover = best.map(|(near, cell)| Cover {
            cell,
            until: now + near + secs,
        });
        self.cover.is_some()
    }

    /// An order stands above everything but the hands: they still shoot.
    fn obey(
        &mut self,
        me: &Me,
        order: super::Order,
        a: &Around<'_>,
        team: &Team,
        scratch: &mut Scratch,
    ) {
        let now = a.round.now;
        self.cover = None;
        self.stand = false;
        if let Some((yaw, pitch)) = order.look {
            let (sin, cos) = yaw.to_radians().sin_cos();
            let up = -pitch.to_radians().tan();
            self.look = Some(me.eye + Vec3::new(cos, sin, up) * 1000.0);
            self.look_until = now + 0.3;
            self.grip = Grip::Calm;
        }
        let Some(to) = order.go else {
            self.goal = None;
            self.legs.stop();
            return;
        };
        match a.map.at(a.mesh, to + Vec3::Z * 10.0) {
            Some(cell) => self.go_far(me, (cell, to), None, a, team, scratch),
            None => self.go(me, to, a, scratch),
        };
    }

    fn in_fight(&mut self, me: &Me, a: &Around<'_>, team: &mut Team, scratch: &mut Scratch) {
        let now = a.round.now;
        let seen: Vec<&Eye> = self
            .eyes
            .iter()
            .filter(|e| e.noticed && now - e.last < 0.3)
            .collect();
        let facing = seen.iter().filter(|e| e.faces).count();
        let far = seen
            .iter()
            .map(|e| e.glimpse.far)
            .fold(f32::INFINITY, f32::min);
        let sniped = seen
            .iter()
            .any(|e| e.faces && e.weapon.is_some_and(W::is_sniper) && e.glimpse.far > 900.0);
        let weapon = me.weapon();
        let (shots, _, reserve) = clip(&me.inv, weapon);
        let empty = weapon != W::Knife && shots == 0;
        let helpers = a
            .mates
            .iter()
            .filter(|m| m.pos.distance(me.pos) < 700.0)
            .count();
        // Worth it? Outnumbered, hurt or empty: away for a moment, and back from elsewhere.
        let mut fear = 0.0;
        fear += (1.0 - me.health / 100.0) * 0.7;
        fear += facing.saturating_sub(helpers + 1) as f32 * 0.45;
        fear += if empty && reserve > 0 && far > 350.0 {
            0.9
        } else {
            0.0
        };
        fear += if sniped && !weapon.is_sniper() {
            0.4
        } else {
            0.0
        };
        fear += if weapon == W::Knife && far > 220.0 {
            0.9
        } else {
            0.0
        };
        fear -= a.skill.aggression * 0.5;
        let brave = matches!(self.job, Job::Defuse) || facing == 0;
        let clever = a.skill.tactics;
        // Hidden long enough, or not getting there: for a moment no more hiding.
        if self.cover.is_some_and(|c| now > c.until + 1.0) {
            self.cover = None;
            self.dares = now + 3.0;
        }
        let hides = now > self.dares && !brave;
        if self.cover.is_none() && hides && fear > lerp(1.1, 0.55, clever) && far > 260.0 {
            let secs = self.dice.between(1.2, 2.6);
            self.take_cover(me, a, secs);
        }
        let cover = self.cover;
        match cover {
            Some(c) => {
                self.stand = false;
                self.go(me, a.map.place(c.cell).floor, a, scratch);
            }
            None if weapon == W::Knife => {
                // Straight at them.
                self.stand = false;
                if let Some(e) = self.eyes.iter().find(|e| Some(e.id) == self.target) {
                    let at = e.trail[0].1 - Vec3::Z * 40.0;
                    self.go(me, at, a, scratch);
                }
            }
            None if self.steps_out(me, a) => self.stand = false,
            None if self.gives_way(me, a, team) => {
                self.do_job(me, a, team, scratch);
                self.stand = self.goal.is_none();
            }
            None => self.stand = true,
        }
        // Low and still for a long shot with a rifle, now and then.
        if self.stand
            && far > 700.0
            && far < 1800.0
            && weapon.is_primary()
            && now - self.duck_until > 3.0
            && self.dice.chance(0.03 + 0.05 * clever)
        {
            self.duck_until = now + self.dice.between(0.6, 1.2);
        }
    }

    /// Whether mates want to get past somebody whom an enemy keeps here, and for long: then on with
    /// what we were about. In a door a whole team comes to stand otherwise.
    fn gives_way(&mut self, me: &Me, a: &Around<'_>, team: &Team) -> bool {
        let now = a.round.now;
        // A place to hold is held, and so is one we were told to be at.
        let holds = match self.job {
            Job::Hold { at, .. } | Job::Save { at } => {
                a.map.place(at).floor.distance(me.feet()) < 60.0
            }
            Job::Defuse => true,
            _ => a.order.is_some(),
        };
        if holds {
            return false;
        }
        if (0.0..2.0).contains(&(self.goes_on - now)) {
            return true;
        }
        let behind = |k: &Ask| {
            let off = (me.pos - k.pos).truncate();
            k.id != self.id
                && (0.0..0.3).contains(&(now - k.time))
                && (me.pos.z - k.pos.z).abs() < 90.0
                && off.length() < 62.0
                && off.normalize_or_zero().dot(k.dir) > 0.4
        };
        if team.asks.iter().any(behind) {
            since(&mut self.asked, now);
        }
        // Three seconds are for the fight: who gives up a good place sooner loses more rounds.
        if !long(self.asked, 3.0, now) {
            return false;
        }
        self.goes_on = now + 1.5;
        true
    }

    /// With a mate between us and the enemy: a step to where the line is free.
    fn steps_out(&mut self, me: &Me, a: &Around<'_>) -> bool {
        let now = a.round.now;
        if (0.0..1.5).contains(&(self.beside - now)) {
            if now - self.masked.1 < 0.1 {
                return true;
            }
            // Free already.
            self.beside = now;
            return false;
        }
        if a.order.is_some() || !long(self.masked, 0.5, now) {
            return false;
        }
        let Some(eye) = self.eyes.iter().find(|e| Some(e.id) == self.target) else {
            return false;
        };
        let to = (eye.trail[0].1 - me.pos).truncate().normalize_or_zero();
        let Some(at) = self.legs.aside(me, a, me.pos, to) else {
            return false;
        };
        self.goal = Some(at);
        self.beside = now + 1.0;
        true
    }

    /// Where the feet go: straight to a near place over the mesh, to a far one in pieces.
    fn go(&mut self, me: &Me, to: Vec3, a: &Around<'_>, scratch: &mut Scratch) -> bool {
        // On a ladder one thing counts: its end, and the floor behind it. No other way because the
        // floor below us changed, or because we think of something else just then.
        if self.legs.on_rungs(me, a.round.now)
            && self.legs.stuck() < 2
            && let Some(old) = self.legs.goal()
        {
            self.goal = Some(old);
            return true;
        }
        self.goal = Some(to);
        self.legs.plan(me, to, a, scratch)
    }

    /// Goes to `cell` (and there to `to`), on `route` if there is one, else around what is dangerous.
    fn go_far(
        &mut self,
        me: &Me,
        (cell, to): (Cell, Vec3),
        route: Option<&[Cell]>,
        a: &Around<'_>,
        team: &Team,
        scratch: &mut Scratch,
    ) -> bool {
        let now = a.round.now;
        let Some(here) = self.cell else { return false };
        if self
            .nope
            .iter()
            .any(|(c, until)| *c == cell && now < *until)
        {
            return false;
        }
        let near = a.map.secs(here, cell);
        if near < 1.2 {
            self.way.clear();
            self.way_made = -100.0;
            let stuck = self.legs.stuck() > 6;
            return (!stuck && self.go(me, to, a, scratch)) || self.no_way(me, a, cell);
        }
        let on_way = self
            .way
            .iter()
            .position(|c| *c == here || a.map.secs(here, *c) < 0.5);
        if self.way.last() != Some(&cell) || now - self.way_made > 9.0 || on_way.is_none() {
            let care = if team.all_in {
                0.0
            } else {
                a.skill.tactics * (1.2 - a.skill.aggression)
            };
            let hunt = matches!(self.job, Job::Hunt);
            let leads = matches!(self.job, Job::Lead { .. });
            let cost = |c: Cell| {
                let deaths = team.lessons.deaths[usize::from(c)].min(3.0);
                let threat = if hunt {
                    0.0
                } else {
                    team.board.threat(c).min(2.0)
                };
                let off = match route {
                    Some(r) if !r.contains(&c) => 0.7,
                    _ => 0.0,
                };
                let barred = self.barred.iter().any(|b| b.0 == c && now < b.1);
                let closed = if barred || team.closed.contains(&c) {
                    30.0
                } else {
                    0.0
                };
                let low = if leads && a.map.place(c).crouch {
                    15.0
                } else {
                    0.0
                };
                1.0 + care * (deaths * 0.4 + threat * 0.8) + off + closed + low
            };
            let Some(way) = a.map.way_for(here, cell, leads, cost) else {
                return self.no_way(me, a, cell);
            };
            self.way = way;
            self.way_made = now + self.dice.unit() * 2.0;
            self.settled = false;
        }
        let at = self
            .way
            .iter()
            .rposition(|c| *c == here || a.map.secs(here, *c) < 0.5)
            .unwrap_or(0);
        // A piece of the way at a time: about three seconds.
        let mut secs = 0.0;
        let mut k = at;
        while k + 1 < self.way.len() && secs < 3.2 {
            secs += a.map.secs(self.way[k], self.way[k + 1]);
            k += 1;
        }
        let last = k + 1 >= self.way.len();
        // The present piece is long enough still.
        if let Some(old) = self.legs.goal()
            && !last
            && old.distance(me.pos) > 380.0
            && self.way[at..=k]
                .iter()
                .any(|c| a.map.place(*c).floor.distance(old) < 8.0)
        {
            return self.go(me, old, a, scratch);
        }
        let piece = if last {
            to
        } else {
            a.map.place(self.way[k]).floor
        };
        let through = self.go(me, piece, a, scratch);
        if !through && self.legs.rest().next().is_none() {
            return self.no_way(me, a, cell);
        }
        // A locked door: the feet would go all around the house for this small piece.
        let around = self.legs.length(me) / 220.0;
        if around > secs * 3.0 + 4.0 || (!through && !a.obstacles.shut.is_empty()) {
            if team.closed.contains(&self.way[k]) && !through {
                return self.no_way(me, a, cell);
            }
            if !team.closed.contains(&self.way[k]) {
                self.locked = Some(self.way[k]);
                self.way_made = -100.0;
            }
        }
        if self.legs.stuck() > 6 {
            self.bar(a, me.feet());
            return self.no_way(me, a, cell);
        }
        true
    }

    /// The way does not go on at `spot`: for a while around the next place behind it.
    pub(super) fn bar(&mut self, a: &Around<'_>, spot: Vec3) {
        let now = a.round.now;
        let on = self.way.iter().rposition(|c| Some(*c) == self.cell);
        let next = &self.way[on.map_or(0, |i| i + 1).min(self.way.len())..];
        let far = |c: &Cell| a.map.place(*c).floor.distance(spot);
        self.barred.retain(|b| now < b.1);
        if let Some(c) = next.iter().min_by(|x, y| far(x).total_cmp(&far(y))) {
            self.barred.push((*c, now + 20.0));
        }
        self.way_made = -100.0;
    }

    fn no_way(&mut self, me: &Me, a: &Around<'_>, cell: Cell) -> bool {
        let now = a.round.now;
        self.nope.retain(|n| n.1 > now);
        self.nope.push((cell, now + 20.0));
        // Perhaps behind a door that somebody has to open.
        let place = a.map.place(cell).floor;
        let buttons = a.obstacles.shut.iter().filter_map(|s| s.button);
        let near = |b: &Vec3| b.distance(me.pos).min(b.distance(place));
        if self.button.is_none_or(|b| now > b.1 + 25.0) {
            let best = buttons.min_by(|x, y| near(x).total_cmp(&near(y)));
            self.button = best.map(|b| (b, now + 20.0)).or(self.button);
        }
        self.way_made = -100.0;
        self.legs.stop();
        self.legs.try_anew();
        self.goal = None;
        // Again and again nowhere: this map is not for walking.
        if self.nope.len() >= 6 && !self.settled {
            (self.settled, self.settled_at) = (true, now);
        }
        if self.nope.len() > 1 && !self.settled && me.ground && me.ladder.is_none() {
            // Nothing works from here: so from another place.
            self.goal = self.legs.stray(me, a, &mut self.dice);
            self.astray = now + if self.goal.is_some() { 1.0 } else { 0.0 };
        }
        false
    }

    fn do_job(&mut self, me: &Me, a: &Around<'_>, team: &mut Team, scratch: &mut Scratch) {
        let now = a.round.now;
        let Some(here) = self.cell else {
            self.goal = None;
            return;
        };
        if self.make_way(me, a, team, scratch) || self.go_press(me, a, scratch) {
            return;
        }
        team.closed.extend(self.locked.take());
        if self.back_off(me, a, scratch) {
            return;
        }
        let leads = matches!(self.job, Job::Lead { .. });
        self.legs.upright(leads);
        self.legs.exact(matches!(self.job, Job::Fetch(_)));
        if !leads {
            self.behind = (0.0, 0.0, 0);
        }
        if self.settled && (now - self.settled_at).abs() > 7.0 {
            // Perhaps somebody was in the way, or a door is open by now.
            self.settled_at = now;
            self.nope.clear();
            self.legs.forgive();
        }
        if self.help_a_mate(me, here, a, team, scratch)
            || (!a.lying.is_empty() && self.get_gun(me, here, a, team, scratch))
        {
            return;
        }
        match self.job {
            Job::Hunt => self.hunt(me, here, a, team, scratch),
            Job::Attack { goal, route, go } => {
                let g = &a.map.goals[usize::from(goal)];
                let Some(r) = g.routes.get(usize::from(route)) else {
                    return self.hunt(me, here, a, team, scratch);
                };
                let to = if go { g.cell } else { r.cells[r.gather] };
                // Beside each other, not in one heap.
                let to = self.beside(to, if go { 1.8 } else { 1.0 }, !go, a);
                let there = a.map.place(to).floor;
                let arrived = a.map.secs(here, to) < 0.35 && there.distance(me.feet()) < 60.0;
                if arrived {
                    return self.wait_here(me, a);
                }
                self.sneak(here, a, team, !go);
                if !self.go_far(me, (to, there), Some(&r.cells), a, team, scratch) {
                    self.hunt(me, here, a, team, scratch);
                }
            }
            Job::Hold { at, .. } | Job::Save { at } => {
                let floor = a.map.place(at).floor;
                if floor.distance(me.feet()) < 40.0 || (here == at && self.legs.stuck() > 2) {
                    return self.wait_here(me, a);
                }
                if a.map.secs(here, at) < 2.0 || matches!(self.job, Job::Save { .. }) {
                    self.sneak(here, a, team, true);
                }
                if !self.go_far(me, (at, floor), None, a, team, scratch) {
                    self.wait_here(me, a);
                }
            }
            Job::Plant { goal, at } => self.plant(me, goal, at, a, team, scratch),
            Job::Defuse => self.defuse(me, a, team, scratch),
            Job::Fetch(at) => {
                let cell = a.map.at(a.mesh, at + Vec3::Z * 10.0).unwrap_or(here);
                if !self.go_far(me, (cell, at), None, a, team, scratch) {
                    self.wait_here(me, a);
                }
            }
            Job::Rescue { goal } => self.get_hostage(me, goal, a, team, scratch),
            Job::Lead { home } => {
                let g = &a.map.goals[usize::from(home)];
                if now - self.alarm > 1.5 && self.wait_for_them(me, a, team, scratch) {
                    return;
                }
                if !self.go_far(me, (g.cell, g.pos), None, a, team, scratch) {
                    self.wait_here(me, a);
                }
            }
            Job::Follow(id) => {
                let Some(m) = a.mates.iter().find(|m| m.id == id) else {
                    return self.hunt(me, here, a, team, scratch);
                };
                let far = m.pos.distance(me.pos);
                if a.round.hostages.iter().any(|h| h.follows == Some(id)) {
                    return self.go_ahead(me, m, a, team, scratch);
                }
                let keep = 110.0 + f32::from(self.id % 4) * 45.0;
                if far < keep || (far < keep + 90.0 && m.vel.length() < 60.0) {
                    return self.wait_here(me, a);
                }
                let cell = a.map.at(a.mesh, m.pos - Vec3::Z * 28.0).unwrap_or(here);
                self.quiet = m.vel.length() < 150.0 && far < keep + 200.0;
                if !self.go_far(me, (cell, a.map.place(cell).floor), None, a, team, scratch) {
                    self.wait_here(me, a);
                }
            }
        }
    }

    /// To the button of a closed door, and presses it.
    fn go_press(&mut self, me: &Me, a: &Around<'_>, scratch: &mut Scratch) -> bool {
        let now = a.round.now;
        let Some((at, _)) = self.button.filter(|b| now < b.1) else {
            return false;
        };
        let off = at - me.eye;
        if off.truncate().length() < 46.0 && off.z.abs() < 70.0 {
            self.goal = None;
            return true;
        }
        self.go(me, at, a, scratch) || self.legs.rest().next().is_some()
    }

    /// Another place near `c`, each player their own.
    fn beside(&self, c: Cell, within: f32, hidden: bool, a: &Around<'_>) -> Cell {
        let near = (0..a.map.len() as Cell)
            .filter(|n| a.map.secs(*n, c) < within && !a.map.place(*n).crouch);
        // For the group that waits: not further than the last hidden place.
        let goal = match self.job {
            Job::Attack { goal, .. } => Some(a.map.goals[usize::from(goal)].cell),
            _ => None,
        };
        let ok = |n: &Cell| !hidden || goal.is_none_or(|g| !a.map.sees(*n, g));
        let all: Vec<Cell> = near.filter(ok).collect();
        if all.is_empty() {
            return c;
        }
        let key = usize::from(self.id) * 7 + self.round as usize * 3;
        all[key % all.len()]
    }

    fn wait_here(&mut self, me: &Me, a: &Around<'_>) {
        self.goal = None;
        self.legs.stop();
        self.quiet = true;
        // Somebody who waits with a long view sits down sometimes.
        let now = a.round.now;
        let open = self.cell.is_some_and(|c| a.map.exposed(c) > 60);
        if now > self.duck_until + 6.0
            && self.dice.chance(if open { 0.02 } else { 0.006 })
            && me.ground
        {
            self.duck_until = now + self.dice.between(1.5, 4.0);
        }
    }

    /// Walks where somebody could hear it.
    fn sneak(&mut self, here: Cell, a: &Around<'_>, team: &Team, patient: bool) {
        let now = a.round.now;
        if a.skill.tactics < 0.25 || a.round.left < 35.0 || now - self.alarm < 1.0 && !patient {
            return;
        }
        let close: f32 = a
            .map
            .links(here)
            .iter()
            .map(|(c, _)| team.board.threat(*c))
            .fold(0.0, f32::max);
        let near = team.board.foes.iter().filter(|f| f.alive).any(|f| {
            f.contact(self.id)
                .is_some_and(|c| now - c.time < 9.0 && a.map.secs(here, c.cell) < 3.2)
        });
        let bold = a.skill.aggression * if patient { 0.6 } else { 1.0 };
        self.quiet = !team.all_in && (near && bold < 0.8 || patient && close > 0.35);
    }

    fn hunt(&mut self, me: &Me, here: Cell, a: &Around<'_>, team: &Team, scratch: &mut Scratch) {
        let now = a.round.now;
        // The present direction for a while, so that nobody turns around all the time.
        let old = self
            .way
            .last()
            .copied()
            .filter(|_| now - self.way_made < 5.0);
        let to = old.filter(|c| a.map.secs(here, *c) > 0.8).or_else(|| {
            let mut best: Option<(f32, Cell)> = None;
            for c in 0..a.map.len() as Cell {
                let secs = a.map.secs(here, c);
                if !secs.is_finite() || self.nope.iter().any(|n| n.0 == c) {
                    continue;
                }
                let unseen = (team.board.unseen(c, now) / 25.0).clamp(0.0, 1.0);
                let score = (team.board.threat(c) + unseen * 0.05) / (2.5 + secs)
                    * if secs < 1.0 { 0.3 } else { 1.0 };
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, c));
                }
            }
            best.map(|b| b.1)
        });
        let Some(to) = to else {
            return self.wait_here(me, a);
        };
        self.sneak(here, a, team, false);
        if !self.go_far(me, (to, a.map.place(to).floor), None, a, team, scratch) {
            self.wait_here(me, a);
        }
    }

    /// A teammate near by fights: come and help from another side.
    fn help_a_mate(
        &mut self,
        me: &Me,
        here: Cell,
        a: &Around<'_>,
        team: &Team,
        scratch: &mut Scratch,
    ) -> bool {
        let now = a.round.now;
        let busy = matches!(
            self.job,
            Job::Defuse
                | Job::Plant { .. }
                | Job::Lead { .. }
                | Job::Save { .. }
                | Job::Rescue { .. }
        );
        if busy || me.health < 25.0 || a.skill.teamwork < 0.3 || me.vip {
            return false;
        }
        let near = team.board.foes.iter().filter(|f| f.alive).filter_map(|f| {
            let c = f.contact(self.id)?;
            let secs = a.map.secs(here, c.cell);
            (c.seen && c.by != self.id && now - c.time < 3.0 && secs < 3.5)
                .then_some((secs, c.cell, c.pos))
        });
        let Some((_, at, pos)) = near.min_by(|x, y| x.0.total_cmp(&y.0)) else {
            return false;
        };
        // To the first place on the way that sees it.
        if a.map.sees(here, at) {
            self.look = Some(pos + Vec3::Z * 17.0);
            self.look_until = now + 0.3;
            self.grip = Grip::Alert;
            if matches!(self.job, Job::Attack { go: true, .. }) {
                return false;
            }
            // There: the gun on the place until somebody comes or it is over.
            let middle = a.map.place(here).floor;
            if (middle - me.feet()).truncate().length() < 40.0 || !self.go(me, middle, a, scratch) {
                self.wait_here(me, a);
            }
            return true;
        }
        let Some(way) = a.map.way(here, at, |_| 1.0) else {
            return false;
        };
        let to = way
            .iter()
            .copied()
            .find(|c| a.map.sees(*c, at))
            .unwrap_or(at);
        self.go_far(me, (to, a.map.place(to).floor), None, a, team, scratch)
    }

    fn plant(
        &mut self,
        me: &Me,
        goal: u8,
        at: Vec3,
        a: &Around<'_>,
        team: &Team,
        scratch: &mut Scratch,
    ) {
        if !me.bomb {
            self.goal = None;
            return;
        }
        let near = (at - me.feet()).truncate().length();
        let now = a.round.now;
        if near > 130.0 || self.at_plant > now {
            self.at_plant = now;
        }
        // Close enough, or somebody or something is in the way a step before it.
        let blocked = self.legs.stuck() > 2 || now - self.at_plant > 2.5;
        if me.in_site && me.ground && (near < 24.0 || blocked || a.round.left < 6.0) {
            self.goal = None;
            self.stand = true;
            return;
        }
        let cell = a
            .map
            .at(a.mesh, at + Vec3::Z * 10.0)
            .unwrap_or(a.map.goals[usize::from(goal)].cell);
        if !self.go_far(me, (cell, at), None, a, team, scratch) {
            let g = &a.map.goals[usize::from(goal)];
            self.go_far(me, (g.cell, g.pos), None, a, team, scratch);
        }
    }

    fn defuse(&mut self, me: &Me, a: &Around<'_>, team: &Team, scratch: &mut Scratch) {
        // Only the site is known at first; there one hears it.
        let site = || team.bomb_at.map(|g| a.map.goals[usize::from(g)].pos);
        let Some(at) = a.round.planted.and_then(|b| b.pos.or_else(site)) else {
            self.goal = None;
            return;
        };
        let known = a.round.planted.is_some_and(|b| b.pos.is_some());
        if near_bomb(me, at) && !known {
            // It is not here.
            return self.wait_here(me, a);
        }
        if near_bomb(me, at) {
            self.goal = None;
            self.stand = true;
            self.look = Some(at);
            self.look_until = a.round.now + 0.3;
            self.grip = Grip::Alert;
            return;
        }
        let here = self.cell.unwrap_or(0);
        let cell = a.map.at(a.mesh, at + Vec3::Z * 10.0).unwrap_or(here);
        if !self.go_far(me, (cell, at), None, a, team, scratch) {
            self.wait_here(me, a);
        }
    }

    /// Tells the mates that one of them stands where we want to go.
    fn ask(&self, me: &Me, dir: Vec2, a: &Around<'_>, team: &mut Team) {
        let ahead = |m: &&Mate| {
            let off = m.pos - me.pos;
            off.z.abs() < 90.0
                && off.truncate().length() < 60.0
                && off.truncate().normalize_or_zero().dot(dir) > 0.4
        };
        if a.mates.iter().any(|m| ahead(&m)) {
            let now = a.round.now;
            team.asks
                .retain(|k| k.id != self.id && now - k.time < 1.0 && k.time <= now);
            // Whoever is pushed back pushes those behind with the same right.
            let right = match self.pushed {
                _ if matches!(self.job, Job::Plant { .. } | Job::Defuse) => Id::MAX,
                (id, until) if now < until => id.max(self.id),
                _ => self.id,
            };
            team.asks.push(Ask {
                id: self.id,
                right,
                pos: me.pos,
                dir,
                time: now,
            });
        }
    }

    /// Whoever gets nowhere for long goes back the way they came: head to head with somebody in a
    /// vent, or with somebody on the shoulders, no other step helps.
    fn back_off(&mut self, me: &Me, a: &Around<'_>, scratch: &mut Scratch) -> bool {
        let (now, feet) = (a.round.now, me.feet());
        if me.ground && self.trail.last().is_none_or(|t| t.distance(feet) > 70.0) {
            if self.trail.len() == 6 {
                self.trail.remove(0);
            }
            self.trail.push(feet);
        }
        let busy = matches!(self.job, Job::Defuse | Job::Plant { .. } | Job::Lead { .. });
        let wants = self.goal.is_some() && !self.stand && me.top >= 30.0 && !busy;
        let held = now - self.jam.1;
        if !wants || self.jam.0.distance(feet) > 80.0 || !(0.0..30.0).contains(&held) {
            self.jam = (feet, now);
            return false;
        }
        // Not all of them at once.
        if held < 7.0 + (self.id % 5) as f32 * 1.2 {
            return false;
        }
        self.jam = (feet, now);
        let far = |t: &&Vec3| t.distance(feet) > 120.0;
        let Some(back) = self.trail.iter().rev().find(far).copied() else {
            return false;
        };
        self.legs.give_up(now);
        if !self.legs.plan(me, back, a, scratch) {
            return false;
        }
        self.goal = Some(back);
        self.astray = now + 3.0;
        true
    }

    /// A mate wants to go where we stand, and we do not want to go anywhere or have the lower
    /// number: a step aside.
    fn make_way(&mut self, me: &Me, a: &Around<'_>, team: &Team, scratch: &mut Scratch) -> bool {
        let now = a.round.now;
        if me.ladder.is_some() || matches!(self.job, Job::Defuse) {
            return false;
        }
        let stands = self.goal.is_none() || self.stand;
        let ask = team.asks.iter().find(|k| {
            let off = (me.pos - k.pos).truncate();
            k.id != self.id
                && (0.0..0.3).contains(&(now - k.time))
                && (me.pos.z - k.pos.z).abs() < 90.0
                && off.length() < 62.0
                && off.normalize_or_zero().dot(k.dir) > 0.4
                && (stands || (self.legs.halted(now) && self.id < k.right))
        });
        let Some(k) = ask else { return false };
        // Where only one fits there is no aside: back to where there is room.
        if let Some((out, secs)) = self.way_out(me, k.pos, a) {
            self.stand = false;
            self.goal = Some(out);
            if self.legs.plan(me, out, a, scratch) {
                let until = now + (secs * 1.3 + 0.8).min(6.0);
                self.pushed = (k.right, until);
                self.astray = until;
                return true;
            }
        }
        self.goal = self.legs.aside(me, a, k.pos, k.dir);
        self.stand = false;
        self.pushed = (k.right, now + 1.5);
        self.astray = now + if self.goal.is_some() { 1.3 } else { 0.0 };
        self.goal.is_some()
    }
}

impl Mind {
    /// From a place one body wide, with somebody at `from`: the next one with room on this side,
    /// and the seconds to it.
    fn way_out(&self, me: &Me, from: Vec3, a: &Around<'_>) -> Option<(Vec3, f32)> {
        let here = self.cell.filter(|c| a.map.place(*c).tight())?;
        let there = a.map.at(a.mesh, from - Vec3::Z * 28.0);
        let free = |c: &Cell| {
            let (secs, place) = (a.map.secs(here, *c), a.map.place(*c));
            !place.tight()
                && secs < 5.0
                && match there {
                    Some(t) if t != here => a.map.secs(t, *c) > secs,
                    _ => (place.floor - me.pos).dot(from - me.pos) < 0.0,
                }
        };
        let all = (0..a.map.len() as Cell).filter(free);
        let secs = |c: &Cell| a.map.secs(here, *c);
        let best = all.min_by(|x, y| secs(x).total_cmp(&secs(y)))?;
        Some((a.map.place(best).floor, secs(&best)))
    }
}

fn near_bomb(me: &Me, bomb: Vec3) -> bool {
    let to = bomb - me.feet();
    to.truncate().length() < 42.0 && to.z.abs() < 50.0
}

/// Against the own movement until it is over: faster than just letting go.
fn brake(me: &Me, slow: f32) -> Vec2 {
    let v = me.vel.truncate();
    if v.length() > slow.max(12.0) {
        -v.normalize_or_zero()
    } else {
        Vec2::ZERO
    }
}
