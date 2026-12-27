//! The functions for other plugins: `physics.box((x, y, z), 32)` in Python, `callfunc` or a call of
//! another module from elsewhere. They cannot ask the server anything, so what they make is there
//! with the next frame, but its number is known at once.

use cs_mod_sdk::{HostBridge, LiveValue};
use glam::{Quat, Vec3};

use crate::angles::turn_of;
use crate::body::Form;
use crate::taken::{Fit, Taken};
use crate::world::{Look, NewBody, World};

/// Kinds with a model of their own: name, half the size, weight.
const KINDS: [(&str, Form, [f32; 3], f32); 6] = [
    ("crate", Form::Box, [16.0; 3], 30.0),
    ("crate_small", Form::Box, [10.0; 3], 10.0),
    ("crate_big", Form::Box, [26.0; 3], 90.0),
    ("plank", Form::Box, [64.0, 12.0, 3.0], 15.0),
    ("domino", Form::Box, [4.0, 16.0, 32.0], 15.0),
    ("barrel", Form::Barrel, [14.0, 14.0, 20.0], 35.0),
];

/// What a function was called with, taken one after the other.
struct Args(std::vec::IntoIter<LiveValue>);

impl Args {
    fn number(&mut self) -> Option<f32> {
        match self.0.next()? {
            LiveValue::Int(x) => Some(x as f32),
            LiveValue::Float(x) => Some(x).filter(|x| x.is_finite()),
            _ => None,
        }
    }

    fn vec(&mut self) -> Option<Vec3> {
        let [x, y, z] = [self.number()?, self.number()?, self.number()?];
        Some(Vec3::new(x, y, z))
    }

    fn whole(&mut self) -> Option<u32> {
        self.number().map(|x| x as u32)
    }

    fn text(&mut self) -> Option<String> {
        match self.0.next()? {
            LiveValue::Text(x) => Some(x),
            _ => None,
        }
    }

    /// A player comes as the number of their entity, from 1 on.
    fn player(&mut self) -> Option<u8> {
        let index = self.whole()?;
        (1..=32).contains(&index).then(|| (index - 1) as u8)
    }
}

type Call = fn(&mut World, &mut Args, &Limits) -> Option<u32>;

/// What the cvars say.
pub struct Limits {
    pub bodies: usize,
}

const CALLS: [(&str, Call); 21] = [
    ("physics.add", add),
    ("physics.box", add_box),
    ("physics.barrel", add_barrel),
    ("physics.push", push),
    ("physics.spin", spin),
    ("physics.move", move_to),
    ("physics.through", through),
    ("physics.explode", explode),
    ("physics.remove", |w, a, _| {
        Some(w.remove(a.whole()?).into())
    }),
    ("physics.clear", |w, _, _| {
        w.clear();
        Some(1)
    }),
    ("physics.count", |w, _, _| Some(w.count() as u32)),
    ("physics.entity", |w, a, _| {
        Some(w.entity(a.whole()?).into())
    }),
    ("physics.body", |w, a, _| Some(w.body_of(a.whole()? as u16))),
    ("physics.ray", |w, a, _| {
        Some(w.sim.ray(a.vec()?, a.vec()?)?.0)
    }),
    ("physics.grab", |w, a, _| {
        let (slot, body, far) = (a.player()?, a.whole()?, a.number().unwrap_or(80.0));
        Some(w.grab(slot, body, far.clamp(30.0, 200.0)).into())
    }),
    ("physics.held", |w, a, _| Some(w.held(a.player()?))),
    ("physics.drop", |w, a, _| Some(w.drop(a.player()?))),
    ("physics.adopt", adopt),
    ("physics.release", |w, a, _| {
        Some(w.release(a.whole()?).into())
    }),
    ("physics.moving", |w, _, _| Some(w.moving() as u32)),
    ("physics.reach", |w, a, _| {
        let (b, way) = (w.sim.body(a.whole()?)?, a.vec()?.normalize_or_zero());
        let own = b.turn.inverse() * way;
        Some(own.abs().dot(b.half).ceil() as u32)
    }),
];

pub fn files() -> impl Iterator<Item = String> {
    KINDS.iter().map(|kind| model_of(kind.0))
}

fn model_of(kind: &str) -> String {
    format!("models/physics/{kind}.mdl")
}

pub fn export(host: &mut impl HostBridge) {
    for (id, (name, _)) in CALLS.iter().enumerate() {
        host.rpc_export(name, id as i32);
    }
}

/// The answer to a call: 0 when something is wrong with it.
pub fn answer(world: &mut World, id: i32, args: Vec<LiveValue>, limits: &Limits) -> i32 {
    let call = usize::try_from(id).ok().and_then(|id| CALLS.get(id));
    let mut args = Args(args.into_iter());
    call.and_then(|(_, call)| call(world, &mut args, limits))
        .unwrap_or(0) as i32
}

fn new_body(w: &mut World, limits: &Limits, body: NewBody) -> Option<u32> {
    (w.count() < limits.bodies).then(|| w.add(body))
}

/// `add(kind, at, angles=(0, 0, 0), waits=False)`: one that waits stays as it is until something
/// touches it, also when it would tip over.
fn add(w: &mut World, a: &mut Args, limits: &Limits) -> Option<u32> {
    let (kind, at) = (a.text()?, a.vec()?);
    let (name, form, half, mass) = KINDS.iter().find(|k| k.0 == kind)?;
    let body = NewBody {
        form: *form,
        at,
        angles: a.vec().unwrap_or_default(),
        half: Vec3::from(*half),
        mass: *mass,
        look: Look {
            model: model_of(name),
            metal: *form == Form::Barrel,
        },
        waits: a.whole().is_some_and(|x| x != 0),
    };
    new_body(w, limits, body)
}

/// Wood of this size.
fn weight(half: Vec3) -> f32 {
    (half.x * half.y * half.z * 30.0 / 4096.0).clamp(3.0, 300.0)
}

/// `box(at, size=32, model="")`: without a model the size is 20, 32 or 52.
fn add_box(w: &mut World, a: &mut Args, limits: &Limits) -> Option<u32> {
    let (at, size) = (a.vec()?, a.number().unwrap_or(32.0));
    let half = Vec3::splat(size / 2.0);
    let own = KINDS
        .iter()
        .find(|k| k.1 == Form::Box && k.2 == half.to_array());
    let model = match a.text().filter(|m| !m.is_empty()) {
        Some(model) => model,
        None => model_of(own?.0),
    };
    let body = NewBody {
        form: Form::Box,
        at,
        angles: Vec3::ZERO,
        half: (4.0..=128.0).contains(&half.x).then_some(half)?,
        mass: weight(half),
        look: Look {
            model,
            metal: false,
        },
        waits: false,
    };
    new_body(w, limits, body)
}

/// `barrel(at, radius=14, height=40, model="")`
fn add_barrel(w: &mut World, a: &mut Args, limits: &Limits) -> Option<u32> {
    let at = a.vec()?;
    let (radius, height) = (a.number().unwrap_or(14.0), a.number().unwrap_or(40.0));
    let half = Vec3::new(radius, radius, height / 2.0);
    let fits = half.cmpge(Vec3::splat(3.0)).all() && half.cmple(Vec3::splat(128.0)).all();
    let body = NewBody {
        form: Form::Barrel,
        at,
        angles: Vec3::ZERO,
        half: fits.then_some(half)?,
        mass: weight(half) * 1.2,
        look: Look {
            model: a.text().unwrap_or_else(|| model_of("barrel")),
            metal: true,
        },
        waits: false,
    };
    new_body(w, limits, body)
}

/// `push(body, speed, player=None)`
fn push(w: &mut World, a: &mut Args, _: &Limits) -> Option<u32> {
    let (body, by) = (a.whole()?, a.vec()?);
    w.sim.wake(body);
    let b = w.sim.body_mut(body)?;
    b.wake();
    b.vel += by;
    if let Some(slot) = a.player() {
        w.blame(body, slot);
    }
    Some(1)
}

/// `spin(body, turns)`: radians a second around the axes of the world.
fn spin(w: &mut World, a: &mut Args, _: &Limits) -> Option<u32> {
    let (body, by) = (a.whole()?, a.vec()?);
    w.sim.wake(body);
    let b = w.sim.body_mut(body)?;
    b.wake();
    b.spin += by;
    Some(1)
}

/// `move(body, at, angles=(0, 0, 0), speed=(0, 0, 0))`
fn move_to(w: &mut World, a: &mut Args, _: &Limits) -> Option<u32> {
    let (body, at) = (a.whole()?, a.vec()?);
    w.sim.body(body)?;
    let turn = a.vec().map_or(Quat::IDENTITY, turn_of);
    let (at, turn) = w.behind(body, at, turn);
    w.move_to(body, at, turn, a.vec().unwrap_or_default(), Vec3::ZERO);
    Some(1)
}

/// `through(body, from, from_angles, to, to_angles)`: what has a place, a turn and a speed relative
/// to the first frame gets the same relative to the second, as with a portal or a lift.
fn through(w: &mut World, a: &mut Args, _: &Limits) -> Option<u32> {
    let body = a.whole()?;
    let (from, old) = (a.vec()?, turn_of(a.vec()?));
    let (to, new) = (a.vec()?, turn_of(a.vec()?));
    let b = w.sim.body(body)?;
    let turn = new * old.inverse();
    let at = to + turn * (b.at - from);
    let (turned, vel, spin) = (turn * b.turn, turn * b.vel, turn * b.spin);
    w.move_to(body, at, turned.normalize(), vel, spin);
    Some(1)
}

/// `explode(at, speed=800, radius=300, player=None)`
fn explode(w: &mut World, a: &mut Args, _: &Limits) -> Option<u32> {
    let at = a.vec()?;
    let (speed, radius) = (a.number().unwrap_or(800.0), a.number().unwrap_or(300.0));
    let by = a.player();
    w.blast(at, by, speed.clamp(0.0, 4000.0), radius.clamp(0.0, 4000.0));
    Some(1)
}

/// `adopt(entity, mass=10, sound="", mins, maxs, yaw=0)`: an entity of the game moves like a body from
/// now on and stays what it is. The box is the one of its picture, after the picture was turned by
/// `yaw`; without one it is the box of its model.
fn adopt(w: &mut World, a: &mut Args, limits: &Limits) -> Option<u32> {
    let index = u16::try_from(a.whole()?).ok().filter(|index| *index > 32)?;
    let (mass, sound) = (a.number().unwrap_or(10.0), a.text().unwrap_or_default());
    let fit = match (a.vec(), a.vec()) {
        (Some(mins), Some(maxs)) => Some(Fit::new(mins, maxs, a.number().unwrap_or(0.0))?),
        _ => None,
    };
    let taken = Taken { index, fit, sound };
    match w.body_of(index) {
        0 => (w.count() < limits.bodies).then(|| w.adopt(taken, mass.clamp(1.0, 300.0))),
        body => Some(body),
    }
}
