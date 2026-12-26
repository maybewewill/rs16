//! One box, barrel or player, and where it touches the map.

use glam::{Mat3, Quat, Vec3};

use crate::shape::Shape;
use crate::sim::STEP;

/// Places of a body that are watched for the map: eight corners and the middles of six sides.
pub const SPOTS: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Box,
    /// Stands along its own z and rolls on its side.
    Barrel,
    /// Goes where the game wants and only pushes.
    Player,
}

/// A piece of the map that a ray of a body has met.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wall {
    pub at: Vec3,
    pub normal: Vec3,
    /// The door or lift, 0 for the map itself.
    pub entity: u32,
    /// How fast it moves.
    pub vel: Vec3,
}

/// What a ray is for.
#[derive(Debug, Clone, Copy)]
pub enum Ask {
    /// The way that the body went.
    Way,
    /// How much room is around it, while nothing is near.
    Room,
    /// Whether the map is at one of its spots: the number, and where it is from the middle.
    Spot(usize, Vec3),
}

/// What a ray from the middle past a spot has found, and for which place of the spot.
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    spot: Vec3,
    /// How far the spot may move until the ray is old.
    good_for: f32,
    wall: Option<Wall>,
}

#[derive(Debug, Clone)]
pub struct Body {
    /// Its number for the outside; the place in the list changes.
    pub id: u32,
    pub form: Form,
    pub half: Vec3,
    pub at: Vec3,
    pub turn: Quat,
    pub vel: Vec3,
    /// Radians a second around the axes of the world.
    pub spin: Vec3,
    pub inv_mass: f32,
    /// Around its own axes.
    pub inv_inertia: Vec3,
    pub friction: f32,
    pub bounce: f32,
    pub awake: bool,
    /// How long it has been quiet.
    pub still: f32,
    /// The bodies that sleep and wake together.
    pub group: u32,
    /// How much of it is under water, 0 to 1.
    pub wet: f32,
    /// A player who stands on a body: their weight counts, but it wakes nothing.
    pub leans: bool,
    /// The player who carries it: it does not fall and does not push them. 0 is nobody.
    pub held_by: u32,
    /// How far it went and turned in its life, in units; more when something else about it changed.
    /// What was worked out for it is good as long as this is nearly the same.
    pub gone: f32,
    /// How far its middle went, and until when there is nothing of the map around it, however it turns.
    pub went: f32,
    room_until: f32,
    /// Something of the map is near, so that each spot looks for itself. Until `looks_until`, counted
    /// as `gone` is, no ray is too old.
    near: bool,
    looks_until: f32,
    /// The walls near it are the ones of then.
    pub walls_from: f32,
    looks: [Look; SPOTS],
    /// The last place where it was not inside of the map, if there was one.
    pub free: Vec3,
    pub was_free: bool,
}

impl Body {
    pub fn new(id: u32, form: Form, at: Vec3, turn: Quat, half: Vec3, mass: f32) -> Self {
        let sq = half * half;
        let inertia = match form {
            Form::Box => Vec3::new(sq.y + sq.z, sq.x + sq.z, sq.x + sq.y) * (mass / 3.0),
            Form::Barrel => {
                let across = mass * (sq.x / 4.0 + sq.z / 3.0);
                Vec3::new(across, across, mass * sq.x / 2.0)
            }
            Form::Player => Vec3::ONE,
        };
        Self {
            id,
            form,
            half,
            at,
            turn,
            vel: Vec3::ZERO,
            spin: Vec3::ZERO,
            inv_mass: 1.0 / mass,
            inv_inertia: inertia.recip(),
            friction: 0.6,
            bounce: 0.15,
            awake: true,
            still: 0.0,
            group: id,
            wet: 0.0,
            leans: false,
            held_by: 0,
            gone: 1.0,
            went: 0.0,
            room_until: 0.0,
            near: true,
            looks_until: 0.0,
            walls_from: f32::MIN,
            looks: Default::default(),
            free: at,
            was_free: false,
        }
    }

    pub fn shape(&self) -> Shape {
        Shape {
            at: self.at,
            turn: Mat3::from_quat(self.turn),
            half: self.half,
        }
    }

    /// Half the size of the straight box around it.
    pub fn reach(&self, turn: &Mat3) -> Vec3 {
        turn.x_axis.abs() * self.half.x
            + turn.y_axis.abs() * self.half.y
            + turn.z_axis.abs() * self.half.z
    }

    /// The watched places, from its middle. A barrel has them where it is lowest, so it rolls.
    pub fn spots(&self, turn: &Mat3) -> [Vec3; SPOTS] {
        let up = turn.z_axis * self.half.z;
        let (x, y) = if self.form == Form::Barrel {
            let down = Vec3::NEG_Z + turn.z_axis * turn.z_axis.z;
            let down = down.try_normalize().unwrap_or(turn.x_axis);
            (down * self.half.x, turn.z_axis.cross(down) * self.half.x)
        } else {
            (turn.x_axis * self.half.x, turn.y_axis * self.half.y)
        };
        let (p, q) = match self.form {
            Form::Barrel => (x, y),
            _ => (x + y, x - y),
        };
        [
            up + p,
            up - p,
            up + q,
            up - q,
            p - up,
            -p - up,
            q - up,
            -q - up,
            up,
            -up,
            x,
            -x,
            y,
            -y,
        ]
    }

    fn speed(&self) -> f32 {
        self.vel.length()
    }

    /// Whether it may have come to something that it has not seen.
    pub fn is_due(&self) -> bool {
        match self.near {
            true => self.gone >= self.looks_until,
            false => self.went + self.speed() * STEP * 2.0 >= self.room_until,
        }
    }

    /// Whether something of the map is near.
    pub fn is_near(&self) -> bool {
        self.near
    }

    /// Something is near since a moment, so all its spots have to look.
    pub fn wants_all(&self) -> bool {
        self.awake && self.near && self.looks_until == 0.0
    }

    /// It went where it cannot be, and is here now.
    pub fn back_to(&mut self, at: Vec3) {
        (self.at, self.free) = (at, at);
        (self.near, self.looks_until) = (true, 0.0);
        self.looks = Default::default();
        self.changed();
    }

    /// The rays that have to be sent now, from start to end. While it sleeps, those that met
    /// something.
    pub fn ask(&mut self, turn: &Mat3, mut ray: impl FnMut(Ask, Vec3, Vec3)) {
        let at = self.at;
        // The way it went must be free: a fast body is never behind a wall.
        if (at - self.free).length_squared() > 16.0 {
            ray(Ask::Way, self.free, at);
        }
        let touches = self.looks.iter().any(|look| look.wall.is_some());
        if self.awake && !(self.near && (touches || self.looks_until == 0.0)) {
            self.near = false;
            let room = self.margin();
            self.room_until = self.went + room;
            // A wall may be seen at a slant by each of them.
            let far = (self.half.length() + room) * 1.75;
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                ray(Ask::Room, at, at + axis * far);
                ray(Ask::Room, at, at - axis * far);
            }
            return;
        }
        let planes = self.planes();
        let mut left = f32::MAX;
        for (n, spot) in self.spots(turn).into_iter().enumerate() {
            let (look, place) = (&self.looks[n], at + spot);
            let moved = (place - look.spot).length();
            let fresh = match look.wall {
                Some(wall) if wall.entity != 0 || !self.awake => 0.0,
                _ if !self.awake => continue,
                Some(_) => look.good_for - moved,
                // It has met nothing, but another spot has, and this one may come there from the side.
                None => planes
                    .iter()
                    .flatten()
                    .fold(look.good_for - moved, |left, wall| {
                        let gap = (place - wall.at).dot(wall.normal);
                        left.min(if gap > 1.0 { gap } else { 2.0 - moved })
                    }),
            };
            left = left.min(fresh);
            if fresh <= 0.0 {
                let past = 1.0 + self.margin() / spot.length();
                ray(Ask::Spot(n, spot), at, at + spot * past);
            }
        }
        self.looks_until = self.gone + left;
    }

    /// The first three flats that its spots have met.
    fn planes(&self) -> [Option<Wall>; 3] {
        let mut planes: [Option<Wall>; 3] = [None; 3];
        for wall in self.looks.iter().filter_map(|look| look.wall) {
            for plane in &mut planes {
                match plane {
                    Some(old) if old.normal.dot(wall.normal) > 0.999 => break,
                    Some(_) => {}
                    None => {
                        *plane = Some(wall);
                        break;
                    }
                }
            }
        }
        planes
    }

    fn margin(&self) -> f32 {
        8.0 + self.speed() * 0.1
    }

    /// A ray for the room around it has met something.
    pub fn saw_room(&mut self, wall: Wall) {
        let room = (wall.at - self.at).dot(wall.normal).abs() - self.half.length();
        self.room_until = self.room_until.min(self.went + room);
        if room < 4.0 + (self.speed() + wall.vel.length()) * STEP * 2.0 {
            self.near = true;
            self.looks_until = 0.0;
        }
    }

    pub fn saw(&mut self, n: usize, spot: Vec3, wall: Option<Wall>) {
        self.looks[n] = Look {
            spot: self.at + spot,
            good_for: match wall {
                // The wall may end beside the spot.
                Some(_) => 3.0,
                None => self.margin() * 0.5,
            },
            wall,
        };
        self.walls_from = f32::MIN;
    }

    /// Puts it somewhere else: nothing it knew of the map counts any more.
    pub fn put(&mut self, at: Vec3, turn: Quat) {
        (self.at, self.free, self.turn) = (at, at, turn);
        self.was_free = false;
        self.looks = Default::default();
        (self.near, self.looks_until) = (true, 0.0);
        self.wake();
        self.changed();
    }

    pub fn wall(&self, n: usize) -> Option<&Wall> {
        self.looks[n].wall.as_ref()
    }

    pub fn wake(&mut self) {
        if !self.awake {
            self.changed();
            self.looks_until = 0.0;
        }
        self.awake = true;
        self.still = 0.0;
    }

    /// What was worked out for it does not count any more.
    pub fn changed(&mut self) {
        self.gone += 1.0;
    }

    /// Changes the speed as a hit at a place does.
    pub fn push(&mut self, by: Vec3, at: Vec3) {
        self.wake();
        self.vel += by * self.inv_mass;
        let turn = Mat3::from_quat(self.turn);
        self.spin += self.inertia(&turn) * (at - self.at).cross(by);
    }

    /// What a turning force does to the spin; nothing while it sleeps.
    pub fn inertia(&self, turn: &Mat3) -> Mat3 {
        if !self.awake || self.form == Form::Player {
            return Mat3::ZERO;
        }
        let i = self.inv_inertia;
        let own = Mat3::from_cols(turn.x_axis * i.x, turn.y_axis * i.y, turn.z_axis * i.z);
        own * turn.transpose()
    }
}
