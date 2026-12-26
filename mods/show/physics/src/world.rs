//! The bodies as entities of the game: made, moved, heard and felt.

use std::collections::HashMap;

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::{Entity, HostBridge, LiveValue, set_entities};
use glam::{EulerRot, Quat, Vec3};

use crate::angles::{angles_of, turn_of};
use crate::body::{Body, Form};
use crate::ground::Ground;
use crate::shape::{self, Shape};
use crate::sim::{Bump, STEP, Sim};

/// The class of the entities, for other plugins: `mod.entities("physics_body")`.
pub const CLASS: &str = "physics_body";
/// More steps than this are left out when the server was away.
const CATCH_UP: usize = 3;
/// With more moving bodies than this a frame has room for half a step only, or the module would use up
/// its fuel and be stopped. Below 100 frames a second they then move slower than the clock.
const MANY: usize = 60;
/// Entities made in one frame: a tower of 60 is there after three.
const MADE_AT_ONCE: usize = 20;
/// The server keeps no more seconds of the past than this.
const PAST: f64 = 61.0;
/// The coordinates of the network end at 4096.
const WORLD: f32 = 4090.0;
const NOCLIP: i32 = 8;
const SOLID_NOT: i32 = 0;
const SOLID_BBOX: i32 = 2;
const ON_GROUND: i32 = 1 << 9;
const DUCKING: i32 = 1 << 14;
const CRUSH: u32 = 1;
/// Players weigh this much, crates 30.
const PERSON: f32 = 80.0;
/// What a player carries is lost when it is this far from its place for this long. From far away it
/// needs a moment to come, and it goes around the player when they turn quickly.
const AWAY: f32 = 60.0;
const LET_GO: f32 = 1.5;
/// How fast a player pushes a box.
const WALK: f32 = 110.0;

/// What a body looks and sounds like.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub model: String,
    pub metal: bool,
}

struct Thing {
    body: u32,
    look: Look,
    /// Until something touches it, it stays as it was put.
    waits: bool,
    entity: Option<Entity>,
    /// Where the entity was when it was told how to move, and how it moves since.
    from: (Vec3, Vec3),
    speed: (Vec3, Vec3),
    told: f64,
    /// Where it will be at the end of the step.
    goal: (Vec3, Quat),
    moves: bool,
    /// It was put somewhere else, and the server does not know it yet.
    jumped: bool,
    solid: bool,
    /// The box around it that the server knows.
    reach: Vec3,
    /// The last player who threw it or shot at it.
    by: Option<(u8, f64)>,
    heard: f64,
}

/// What an entity does not say of its body, for when the game goes back in time.
struct Known {
    body: u32,
    form: Form,
    half: Vec3,
    mass: f32,
    look: Look,
    waits: bool,
    /// When it was taken away.
    gone: Option<f64>,
}

/// A player who carries a body before their eyes.
struct Grip {
    body: u32,
    far: f32,
    /// For how long it is not where it should be: something is between them.
    away: f32,
}

#[derive(Default)]
struct Person {
    body: u32,
    falls: f32,
    /// Where they last trod on something.
    trod: Vec3,
    grip: Option<Grip>,
    /// No second hurt within half a second.
    hurt: f64,
}

pub struct World {
    pub sim: Sim,
    things: Vec<Thing>,
    /// Which thing an entity is.
    of_entity: HashMap<u16, u32>,
    /// Every entity that is there or may be there again, by its handle.
    known: HashMap<i64, Known>,
    people: Vec<Person>,
    /// The time of the entities, and until when the bodies are worked out.
    now: f64,
    due: f64,
    /// A step is prepared, and the next frame does it.
    waits: bool,
    /// Entities whose body is gone.
    old: Vec<Entity>,
    /// The last grenade, and when: it tells of each body it reaches.
    last_blast: (i32, f64),
}

impl World {
    pub fn new() -> Self {
        Self {
            sim: Sim::new(),
            things: Vec::new(),
            of_entity: HashMap::new(),
            known: HashMap::new(),
            people: Vec::new(),
            now: 0.0,
            due: 0.0,
            waits: false,
            old: Vec::new(),
            last_blast: (0, 0.0),
        }
    }

    pub fn count(&self) -> usize {
        self.things.len()
    }

    /// A new body; its entity is there with the next frame.
    pub fn add(&mut self, body: NewBody) -> u32 {
        let NewBody {
            form,
            at,
            angles,
            half,
            mass,
            look,
            waits,
        } = body;
        let turn = turn_of(angles);
        let id = self.sim.add(form, at, turn, half, mass);
        // It waits for its entity. All of a tower at once would be too much for one frame.
        if let Some(b) = self.sim.body_mut(id) {
            b.awake = false;
        }
        self.things.push(Thing {
            body: id,
            look,
            waits,
            entity: None,
            from: (at, angles),
            speed: (Vec3::ZERO, Vec3::ZERO),
            told: self.now,
            goal: (at, turn),
            moves: false,
            jumped: false,
            solid: false,
            reach: Vec3::ZERO,
            by: None,
            heard: 0.0,
        });
        id
    }

    /// The game went back in time. The entities are again what they were then, so the bodies are made
    /// anew from them, with the numbers they had.
    pub fn go_back(&mut self, host: &mut impl HostBridge) {
        self.sim.empty();
        self.things.clear();
        self.of_entity.clear();
        self.people.clear();
        self.old.clear();
        (self.due, self.waits) = (self.now, false);
        for known in self.known.values_mut() {
            known.gone.get_or_insert(self.now);
        }
        let entities = Entity::by_class(host, CLASS).unwrap_or_default();
        let mut then: Vec<_> = entities
            .into_iter()
            .filter_map(|e| self.read(host, e))
            .collect();
        then.sort_by_key(|(_, body)| body.id);
        for (thing, body) in then {
            self.of_entity
                .extend(thing.entity.map(|e| (e.index(), body.id)));
            self.things.push(thing);
            self.sim.put_back(body);
        }
    }

    /// The body that an entity shows.
    fn read(&mut self, host: &mut impl HostBridge, e: Entity) -> Option<(Thing, Body)> {
        let known = self.known.get_mut(&e.0)?;
        known.gone = None;
        let mut place = |field| e.get(host, field).ok().map(Vec3::from_array);
        let (angles, turning) = (place("angles")?, place("avelocity")?);
        // The two are cheaper this way, and there may be two hundred bodies.
        let at = Vec3::from(host.ent_get_origin(e.index())?);
        let speed = (Vec3::from(host.ent_get_velocity(e.index())?), turning);
        let turn = turn_of(angles);
        let mut body = Body::new(known.body, known.form, at, turn, known.half, known.mass);
        body.vel = speed.0;
        let next = turn_of(angles + speed.1 * STEP);
        body.spin = (next * turn.inverse()).to_scaled_axis() / STEP;
        let moves = speed != (Vec3::ZERO, Vec3::ZERO);
        body.awake = moves || !known.waits;
        let thing = Thing {
            body: body.id,
            look: known.look.clone(),
            waits: known.waits,
            entity: Some(e),
            from: (at, angles),
            speed,
            told: self.now,
            goal: (at, turn),
            moves,
            jumped: false,
            // The server is told of the box around it again.
            solid: false,
            reach: Vec3::ZERO,
            by: None,
            heard: 0.0,
        };
        Some((thing, body))
    }

    /// The numbers of the bodies only grow, so the list is in their order.
    fn place(&self, body: u32) -> Option<usize> {
        self.things.binary_search_by_key(&body, |t| t.body).ok()
    }

    pub fn remove(&mut self, body: u32) -> bool {
        let Some(at) = self.place(body) else {
            return false;
        };
        if let Some(e) = self.things.remove(at).entity {
            self.of_entity.remove(&e.index());
            if let Some(known) = self.known.get_mut(&e.0) {
                known.gone = Some(self.now);
            }
            self.old.push(e);
        }
        self.sim.remove(body);
        for p in &mut self.people {
            p.grip.take_if(|grip| grip.body == body);
        }
        true
    }

    pub fn clear(&mut self) {
        while let Some(thing) = self.things.last() {
            self.remove(thing.body);
        }
    }

    pub fn entity(&self, body: u32) -> u16 {
        let entity = self.place(body).and_then(|at| self.things[at].entity);
        entity.map_or(0, Entity::index)
    }

    pub fn body_of(&self, entity: u16) -> u32 {
        self.of_entity.get(&entity).copied().unwrap_or(0)
    }

    /// Who is to blame for what the body does in the next seconds.
    pub fn blame(&mut self, body: u32, slot: u8) {
        if let Some(at) = self.place(body) {
            self.things[at].by = Some((slot, self.now + 5.0));
        }
    }

    /// Puts a body somewhere else at once.
    pub fn move_to(&mut self, body: u32, at: Vec3, turn: Quat, vel: Vec3, spin: Vec3) {
        self.sim.wake(body);
        let Some(place) = self.place(body) else {
            return;
        };
        if let Some(b) = self.sim.body_mut(body) {
            b.put(at, turn);
            (b.vel, b.spin) = (vel, spin);
        }
        let thing = &mut self.things[place];
        thing.from = (at, angles_of(turn, thing.from.1));
        thing.speed = (Vec3::ZERO, Vec3::ZERO);
        thing.told = self.now;
        thing.goal = (at, turn);
        thing.jumped = true;
    }

    pub fn grab(&mut self, slot: u8, body: u32, far: f32) -> bool {
        let taken = (self.people.iter()).any(|p| p.grip.as_ref().is_some_and(|g| g.body == body));
        let Some(p) = self.people.get_mut(usize::from(slot)) else {
            return false;
        };
        if taken || p.body == 0 || self.sim.body(body).is_none() {
            return false;
        }
        let person = p.body;
        p.grip = Some(Grip {
            body,
            far,
            away: 0.0,
        });
        self.sim.wake(body);
        if let Some(b) = self.sim.body_mut(body) {
            b.held_by = person;
        }
        self.blame(body, slot);
        true
    }

    /// Lets go of what the player carries; the body, 0 if it was none.
    pub fn drop(&mut self, slot: u8) -> u32 {
        let p = self.people.get_mut(usize::from(slot));
        let Some(grip) = p.and_then(|p| p.grip.take()) else {
            return 0;
        };
        if let Some(b) = self.sim.body_mut(grip.body) {
            b.held_by = 0;
        }
        self.blame(grip.body, slot);
        grip.body
    }

    /// Before the game moves its entities for `frametime`.
    pub fn frame(&mut self, host: &mut impl HostBridge, frametime: f32) {
        let start = self.now;
        self.now += f64::from(frametime);
        for e in std::mem::take(&mut self.old) {
            // Someone else may have taken it away.
            let _ = e.remove(host);
        }
        if self.things.is_empty() {
            self.due = self.now;
            return;
        }
        let more = self.make(host);
        let step = f64::from(STEP);
        let behind = ((self.now - self.due) / step - 1e-3).ceil() as usize;
        let moving = self.sim.moving();
        let many = moving > MANY;
        if more && many {
            // It is work enough to make them; the others wait for this moment.
            self.prepare(host);
            (self.due, self.waits) = (self.now, false);
            return;
        }
        let at_most = (MANY / moving.max(1)).clamp(1, CATCH_UP);
        if behind > at_most {
            self.due = self.now - step * at_most as f64;
        }
        let mut stepped = false;
        while self.due < self.now - 1e-5 {
            self.sim.hurry = many && !self.sim.is_ready();
            if !self.sim.is_ready() {
                self.prepare(host);
                // A plugin that pushes something in every frame must not hold them up for ever.
                if many && !std::mem::replace(&mut self.waits, true) {
                    break;
                }
            }
            self.due += step;
            self.sim.step(&mut Ground(host));
            self.feel(host);
            stepped = true;
        }
        let frame = f64::from(frametime);
        if stepped {
            self.waits = false;
            if many && frame * 2.0 > step * 1.01 {
                // The next frame prepares the step, the one after it does it.
                self.due = self.now + frame.min(step);
            }
            self.tell(host, start);
        } else if self.due < self.now + frame - 1e-5 && !self.sim.is_ready() {
            // The next step comes with the next frame.
            self.prepare(host);
        }
    }

    /// Makes the entities of new bodies, and tells whether some still have none.
    fn make(&mut self, host: &mut impl HostBridge) -> bool {
        let (mut made, mut lost) = (Vec::new(), Vec::new());
        let new = self.things.iter_mut().filter(|t| t.entity.is_none());
        for t in new.take(MADE_AT_ONCE) {
            match make_entity(host, t) {
                Ok(e) => {
                    t.entity = Some(e);
                    self.of_entity.insert(e.index(), t.body);
                    if let Some(b) = self.sim.body(t.body) {
                        let known = Known {
                            body: b.id,
                            form: b.form,
                            half: b.half,
                            mass: 1.0 / b.inv_mass,
                            look: t.look.clone(),
                            waits: t.waits,
                            gone: None,
                        };
                        self.known.insert(e.0, known);
                    }
                    if !t.waits {
                        made.push(t.body);
                    }
                }
                Err(why) => {
                    host.print_all(&format!("[physics] {why}\n"));
                    lost.push(t.body);
                }
            }
        }
        if self.known.len() > self.things.len() + 500 {
            let since = self.now - PAST;
            self.known
                .retain(|_, k| k.gone.is_none_or(|gone| gone > since));
        }
        for body in made {
            self.sim.wake(body);
        }
        for body in lost {
            self.remove(body);
        }
        self.things.last().is_some_and(|t| t.entity.is_none())
    }

    /// The first half of a step.
    fn prepare(&mut self, host: &mut impl HostBridge) {
        self.meet_people(host);
        self.carry(host);
        self.sim.prepare(&mut Ground(host));
    }

    /// Where the players are, and whom they push.
    fn meet_people(&mut self, host: &mut impl HostBridge) {
        let count = usize::from(host.player_max_clients()).min(32);
        self.people.resize_with(count, Person::default);
        for slot in 0..count as u8 {
            let index = u16::from(slot) + 1;
            let alive = host.player_is_active(slot) && host.player_is_alive(slot);
            let bounds = if alive {
                host.ent_get_bounds(index)
            } else {
                None
            };
            let Some((min, max)) = bounds else {
                let p = &mut self.people[usize::from(slot)];
                // Out of the way until they live again.
                let body = std::mem::take(&mut p.body);
                if body != 0 {
                    self.drop(slot);
                    self.sim.remove(body);
                }
                continue;
            };
            let (min, max) = (Vec3::from(min) + 1.0, Vec3::from(max) - 1.0);
            let (at, half) = ((min + max) / 2.0, (max - min) / 2.0);
            let vel = Vec3::from(host.ent_get_velocity(index).unwrap_or_default());
            let p = &mut self.people[usize::from(slot)];
            if p.body == 0 {
                p.body = self.sim.add(Form::Player, at, Quat::IDENTITY, half, PERSON);
            }
            let stands = host.ent_get_flags(index) & ON_GROUND != 0;
            let feet = Vec3::new(at.x, at.y, min.z);
            let landed = stands && p.falls > 120.0;
            if landed || (stands && (feet - p.trod).length_squared() > 256.0) {
                let falls = if landed { p.falls } else { 0.0 };
                p.trod = feet;
                self.sim.stamp(p.body, falls * PERSON * 0.5);
            }
            p.falls = -vel.z;
            let body = p.body;
            let near = stands && self.touches_body(at, half + 2.0);
            let wish = if near {
                wish_of(host, slot)
            } else {
                Vec3::ZERO
            };
            self.sim.move_player(body, at, half, vel, wish);
        }
    }

    fn touches_body(&self, at: Vec3, half: Vec3) -> bool {
        self.things.iter().any(|t| {
            let near = (t.goal.0 - at).abs().cmplt(half + t.reach);
            near.all()
        })
    }

    /// What a player carries, or 0.
    pub fn held(&self, slot: u8) -> u32 {
        let p = self.people.get(usize::from(slot));
        p.and_then(|p| p.grip.as_ref()).map_or(0, |g| g.body)
    }

    /// Pulls what players carry to the place before their eyes.
    fn carry(&mut self, host: &mut impl HostBridge) {
        for slot in 0..self.people.len() {
            let Some(grip) = &mut self.people[slot].grip else {
                continue;
            };
            let Some((eyes, ahead)) = eyes_of(host, slot as u8) else {
                continue;
            };
            let want = eyes + ahead * grip.far;
            let lost = match self.sim.body_mut(grip.body) {
                Some(b) => {
                    let way = want - b.at;
                    b.wake();
                    b.vel = (way * 14.0).clamp_length_max(900.0);
                    b.spin *= 0.8;
                    let away = way.length() > AWAY;
                    grip.away = if away { grip.away + STEP } else { 0.0 };
                    grip.away > LET_GO
                }
                None => true,
            };
            if lost {
                self.drop(slot as u8);
            }
        }
    }

    /// Bumps are heard, and hurt when a body comes fast against a player.
    fn feel(&mut self, host: &mut impl HostBridge) {
        let mut bumps = self.sim.bumps();
        bumps.sort_by(|a, b| b.speed.total_cmp(&a.speed));
        for bump in &bumps {
            self.hurt(host, bump);
        }
        let mut heard = 0;
        for bump in bumps {
            for body in [bump.b, bump.a] {
                let Some(at) = self.place(body) else { continue };
                let t = &mut self.things[at];
                let Some(e) = t.entity.filter(|_| t.heard < self.now && heard < 3) else {
                    continue;
                };
                t.heard = self.now + 0.25;
                heard += 1;
                let volume = (bump.speed / 500.0).clamp(0.15, 1.0);
                let kind = if t.look.metal { "metal" } else { "wood" };
                let which = 1 + body % 3;
                host.emit_sound(e.index(), 0, &format!("debris/{kind}{which}.wav"), volume);
                break;
            }
        }
        let lost = |b: &&Body| b.at.abs().max_element() > WORLD;
        let bodies = self.sim.bodies.iter().filter(lost);
        let mut out: Vec<u32> = bodies.map(|b| b.id).collect();
        out.extend(self.sim.in_walls());
        for body in out {
            self.remove(body);
        }
    }

    fn hurt(&mut self, host: &mut impl HostBridge, bump: &Bump) {
        let limit = host.cvar_get_f32("physics_hurt");
        let person = |id: u32| self.people.iter().position(|p| p.body == id && id != 0);
        // The direction is from the body to the player.
        let (slot, body, normal, speed) = match (person(bump.a), person(bump.b)) {
            (Some(slot), None) => (slot, bump.b, -bump.normal, bump.parts[1]),
            (None, Some(slot)) => (slot, bump.a, bump.normal, bump.parts[0]),
            _ => return,
        };
        let (Some(b), Some(at)) = (self.sim.body(body), self.place(body)) else {
            return;
        };
        let p = &mut self.people[slot];
        if limit <= 0.0 || speed < limit || p.hurt > self.now {
            return;
        }
        p.hurt = self.now + 0.5;
        let mass = b.inv_mass.recip();
        let damage = (speed - limit * 0.5) * 0.15 * (mass / 30.0).sqrt().min(2.0);
        let by = self.things[at].by.filter(|(_, until)| *until > self.now);
        host.player_damage(slot as u8, by.map(|(slot, _)| slot), damage, CRUSH);
        let index = slot as u16 + 1;
        let old = Vec3::from(host.ent_get_velocity(index).unwrap_or_default());
        let new = old + normal * (speed * mass / (mass + PERSON)) + Vec3::Z * 60.0;
        host.ent_set_velocity(index, new.to_array());
    }

    /// Tells the server how the entities move until the end of the step.
    fn tell(&mut self, host: &mut impl HostBridge, now: f64) {
        let left = (self.due - now) as f32;
        let (mut moving, mut placed, mut solids) = (Vec::new(), Vec::new(), Vec::new());
        let people = self.people.iter().filter(|p| p.body != 0);
        let people: Vec<_> = people.filter_map(|p| self.sim.body(p.body)).collect();
        let people: Vec<_> = people.into_iter().map(Body::shape).collect();
        for i in 0..self.things.len() {
            let t = &self.things[i];
            let (Some(e), Some(b)) = (t.entity, self.sim.body(t.body)) else {
                continue;
            };
            let moved = (b.at - t.goal.0).length_squared() > 0.05 * 0.05
                || b.turn.dot(t.goal.1).abs() < 1.0 - 2e-6;
            if !b.awake && !moved && !t.moves && t.solid {
                continue;
            }
            let since = (now - t.told).max(0.0) as f32;
            let shown = |(at, by): (Vec3, Vec3)| at + by * since;
            let place = (shown((t.from.0, t.speed.0)), shown((t.from.1, t.speed.1)));
            let goal = if moved { (b.at, b.turn) } else { t.goal };
            let shape = b.shape();
            let reach = b.reach(&shape.turn);
            let solid = firm(b, t.solid, &shape, reach, &people);
            let t = &mut self.things[i];
            let angles = angles_of(goal.1, place.1);
            if moved {
                t.from = place;
                t.speed = ((goal.0 - place.0) / left, (angles - place.1) / left);
            } else {
                t.from = (goal.0, angles);
                t.speed = (Vec3::ZERO, Vec3::ZERO);
            }
            let speed = [vec(t.speed.0), vec(t.speed.1)];
            if t.jumped || (t.moves && !moved) {
                let [vel, turning] = speed;
                placed.push((e, [vec(t.from.0), vec(t.from.1), vel, turning]));
            } else if moved {
                moving.push((e, speed));
            }
            t.moves = moved;
            t.jumped = false;
            t.told = now;
            t.goal = goal;
            let grown = (reach - t.reach).abs().max_element() > 0.5;
            if solid != t.solid || (solid && grown) {
                t.solid = solid;
                solids.push((e, [if solid { SOLID_BBOX } else { SOLID_NOT }.into()]));
                if solid {
                    t.reach = reach;
                    let _ = e.set_size(host, (-reach).to_array(), reach.to_array());
                }
            }
        }
        let mut gone = Vec::new();
        if !solids.is_empty() {
            gone.extend(set_entities(host, ["solid"], &solids).unwrap_or_default());
        }
        if !moving.is_empty() {
            let fields = ["velocity", "avelocity"];
            gone.extend(set_entities(host, fields, &moving).unwrap_or_default());
        }
        if !placed.is_empty() {
            let fields = ["origin", "angles", "velocity", "avelocity"];
            gone.extend(set_entities(host, fields, &placed).unwrap_or_default());
        }
        // Someone else took the entity away, so the body goes, too.
        for e in gone {
            self.remove(self.body_of(e.index()));
        }
    }

    /// A bullet that ends at `end`: pushes what it hits, and what flies through its way.
    pub fn shot(&mut self, shooter: u8, hit: u16, damage: f32, start: Vec3, end: Vec3) {
        let way = (end - start).normalize_or_zero();
        let body = match self.body_of(hit) {
            0 => match self.sim.ray(start, end) {
                Some((body, _)) => body,
                None => return,
            },
            body => body,
        };
        let Some(b) = self.sim.body(body) else { return };
        // Where it goes in: the box that the game knows may be a little larger.
        let at = b.at + (end - b.at).clamp(-b.half, b.half);
        self.sim.push(body, way * (damage * 90.0), at);
        self.blame(body, shooter);
    }

    /// Whether this grenade has not been told yet.
    pub fn new_blast(&mut self, grenade: i32) -> bool {
        let this = (grenade, self.now);
        std::mem::replace(&mut self.last_blast, this) != this
    }

    pub fn blast(&mut self, at: Vec3, by: Option<u8>, strength: f32, radius: f32) {
        self.sim.explode(at, strength, radius);
        let Some(slot) = by else { return };
        let near = |t: &&mut Thing| (t.goal.0 - at).length() < radius;
        for t in self.things.iter_mut().filter(near) {
            t.by = Some((slot, self.now + 5.0));
        }
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

pub struct NewBody {
    pub form: Form,
    pub at: Vec3,
    pub angles: Vec3,
    pub half: Vec3,
    pub mass: f32,
    pub look: Look,
    /// It stays as it is until something touches it.
    pub waits: bool,
}

fn vec(v: Vec3) -> LiveValue {
    LiveValue::Vec3(v.to_array())
}

fn make_entity(host: &mut impl HostBridge, t: &Thing) -> Answer<Entity> {
    let made = Entity::create(host, "info_target")?;
    let e = made.ok_or("another plugin does not let the crates be made")?;
    // It goes when the plugin goes, and back in time with the game.
    e.tie(host)?;
    e.goes_back(host)?;
    e.set(host, "classname", CLASS)?;
    e.set(host, "model", t.look.model.as_str())?;
    e.set(host, "movetype", NOCLIP)?;
    e.set(host, "angles", t.from.1.to_array())?;
    e.set(host, "origin", t.from.0.to_array())?;
    Ok(e)
}

/// The keys a player holds, as a speed over the ground; 0 without one.
fn wish_of(host: &mut impl HostBridge, slot: u8) -> Vec3 {
    let e = Entity(i64::from(slot) + 1);
    let keys: i32 = e.get(host, "button").unwrap_or(0);
    let held = |key: i32| f32::from(u8::from(keys & key != 0));
    let (ahead, side) = (held(1 << 3) - held(1 << 4), held(1 << 10) - held(1 << 9));
    if ahead == 0.0 && side == 0.0 {
        return Vec3::ZERO;
    }
    let view: [f32; 3] = e.get(host, "v_angle").unwrap_or_default();
    let turn = Quat::from_rotation_z(view[1].to_radians());
    let wish = turn * Vec3::new(ahead, -side, 0.0);
    wish.normalize_or_zero() * WALK
}

/// The eyes of a player and where they look.
fn eyes_of(host: &mut impl HostBridge, slot: u8) -> Option<(Vec3, Vec3)> {
    let index = u16::from(slot) + 1;
    let at = Vec3::from(host.ent_get_origin(index)?);
    let up = match host.ent_get_flags(index) & DUCKING {
        0 => 17.0,
        _ => 12.0,
    };
    let view: [f32; 3] = Entity(index.into()).get(host, "v_angle").ok()?;
    let [pitch, yaw, _] = view.map(f32::to_radians);
    let ahead = Quat::from_euler(EulerRot::ZYX, yaw, pitch, 0.0) * Vec3::X;
    Some((at + Vec3::Z * up, ahead))
}

/// Whether players can stand on it and walk against it: not while it flies, is carried, or is
/// where a player is.
fn firm(b: &Body, is: bool, own: &Shape, reach: Vec3, people: &[Shape]) -> bool {
    let most = if is { 250.0 } else { 150.0 };
    if b.held_by != 0 || b.vel.length_squared() > most * most {
        return false;
    }
    !people.iter().any(|p| {
        let near = (p.at - b.at).abs().cmplt(p.half + reach).all();
        // A player stands a hair above the box; half a unit in it is not yet stuck.
        near && shape::touch(own, p, 0.0)
            .is_some_and(|touch| touch.points().iter().any(|p| p.gap < -1.0))
    })
}
