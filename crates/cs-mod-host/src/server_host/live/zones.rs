//! Zones: places on a map that know who is in them. A place is a box, or a round one that can
//! change its size.

use cs_mod_api::Permission::Entities;

use cs_mod_api::VfxOp;

use super::classes::{Plugins, player_value};
use super::entities::vec3;
use super::*;
use crate::map_places::MapPlaces;

pub(super) const FUNCTIONS: &[Function] = &[
    ("zone_open", Entities, Load, |c| c.zone_open()),
    ("zone_enter", Entities, Load, |c| c.zone_enter()),
    ("zone_leave", Entities, Load, |c| c.zone_leave()),
    ("zone_inside", Entities, Load, |c| c.zone_inside()),
    ("zone_has", Entities, Live, |c| c.zone_has()),
    ("zone_players", Entities, Live, |c| c.zone_players()),
    ("zone_places", Entities, Live, |c| c.zone_places()),
    ("zone_add", Entities, Live, |c| c.zone_add()),
    ("zone_add_round", Entities, Live, |c| c.zone_add_round()),
    ("zone_resize", Entities, Live, |c| c.zone_resize()),
    ("zone_remove", Entities, Live, |c| c.zone_remove()),
    ("zone_show", Entities, Live, |c| c.zone_show()),
    ("zone_time", Entities, Live, |c| c.zone_time()),
];

/// The time between two looks at those who do not move.
const LOOK_EVERY: f64 = 0.01;
/// Nearer than this to an end of a way is the end.
const AT_END: f32 = 1e-5;
/// One plugin can make so many places.
const MAX_PLACES: usize = 512;
/// How far from the player the edges are drawn, and how many beams at once: the client has 128.
const DRAW_WITHIN: f32 = 1500.0;
const MAX_BEAMS: usize = 96;
/// The longest beam of a round edge.
const ARC: f32 = 160.0;
const GREEN: [u8; 3] = [0, 255, 0];

/// The places with one name, as one plugin uses them.
struct Zone {
    mod_id: String,
    name: String,
    enter: Vec<i32>,
    leave: Vec<i32>,
    /// With the time between two calls for the same player.
    inside: Vec<(i32, f64)>,
    /// Who is in it, and when each function of `inside` is due for them.
    players: BTreeMap<u8, Vec<f64>>,
    places: Vec<Place>,
}

/// The two corners of the box of a player.
pub(super) type Body = (Vec3, Vec3);

/// The way of a player in one of their commands, without what has put them elsewhere before or
/// after it.
struct Way {
    slot: u8,
    from: Body,
    to: Body,
    start: f64,
    end: f64,
}

/// Where one player was since the last look.
struct Trail<'a> {
    slot: u8,
    ways: &'a [Way],
    body: Option<Body>,
    /// The corners of the box around all of it.
    around: Body,
}

impl<'a> Trail<'a> {
    fn new(slot: u8, ways: &'a [Way], body: Option<Body>) -> Self {
        let bodies = ways.iter().flat_map(|w| [w.from, w.to]).chain(body);
        let nowhere = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        Self {
            slot,
            ways,
            body,
            around: bodies.fold(nowhere, |a, b| (a.0.min(b.0), a.1.max(b.1))),
        }
    }
}

/// A function to call because of a player.
#[derive(Debug, Clone, PartialEq)]
struct Crossing {
    time: f64,
    mod_id: String,
    cb: i32,
    slot: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Circle {
    center: Vec3,
    radius: f32,
}

enum Shape {
    Box(Vec3, Vec3),
    /// Goes from one circle to the other between the two times, and reaches this far down and up.
    Round {
        from: Circle,
        to: Circle,
        time: (f64, f64),
        height: f32,
    },
}

struct Place {
    /// Below 0 for a box that the file of the map has under the name of the zone.
    id: i64,
    shape: Shape,
}

#[derive(Default)]
pub(in crate::server_host) struct Zones {
    all: Vec<Zone>,
    /// Which state of the file of the map, and how many zones, the named boxes are from.
    named_from: (u64, usize),
    last_id: i64,
    next_look: f64,
    /// Since the last look.
    ways: Vec<Way>,
    /// When the last crossing of each player was: time never goes back.
    last: BTreeMap<u8, f64>,
    /// The time of the crossing that a plugin hears of now.
    crossed: Option<f64>,
}

impl Zones {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.all.retain(|z| z.mod_id != mod_id);
        self.named_from.1 = 0;
    }

    /// Who is still inside is told to have left with the next look, which finds no places.
    pub fn map_end(&mut self) {
        self.all.iter_mut().for_each(|z| z.places.clear());
        self.ways.clear();
        self.last.clear();
        self.next_look = 0.0;
        self.named_from.1 = 0;
    }

    /// Gives each zone the boxes that the map has under its name, anew when somebody has changed
    /// them.
    fn read_named(&mut self, map: &MapPlaces) {
        let from = (map.revision(), self.all.len());
        if self.named_from == from {
            return;
        }
        self.named_from = from;
        for zone in &mut self.all {
            zone.places.retain(|p| p.id > 0);
            let named = (1..).zip(map.boxes(&zone.name));
            zone.places.extend(named.map(|(n, (min, max))| Place {
                id: -n,
                shape: Shape::Box(min.into(), max.into()),
            }));
        }
    }

    /// What comes again and again must not wait until the time is where it was.
    pub fn went_back(&mut self, now: f64) {
        self.ways.clear();
        self.last.clear();
        self.next_look = 0.0;
        let players = self.all.iter_mut().flat_map(|z| z.players.values_mut());
        players.flatten().for_each(|due| *due = due.min(now));
    }

    fn zone(&self, (mod_id, name): (&str, &str)) -> Option<&Zone> {
        let own = |z: &&Zone| z.name == name && z.mod_id == mod_id;
        self.all.iter().find(own)
    }

    fn places<'a>(&'a self, of: (&str, &str)) -> impl Iterator<Item = &'a Place> {
        self.zone(of).into_iter().flat_map(|z| &z.places)
    }

    /// Who came and who went since the last look, in the order of time.
    fn look(&mut self, bodies: &[Option<Body>], now: f64) -> Vec<Crossing> {
        let mut found = Vec::new();
        let mut ways = std::mem::take(&mut self.ways);
        ways.sort_by_key(|w| w.slot);
        let of = |slot| {
            let first = ways.partition_point(|w| w.slot < slot);
            &ways[first..ways.partition_point(|w| w.slot <= slot)]
        };
        let trails = (0..).zip(bodies);
        let trails: Vec<Trail<'_>> = trails.map(|(s, b)| Trail::new(s, of(s), *b)).collect();
        for zone in &mut self.all {
            for trail in &trails {
                // Most players are far from most zones.
                if !zone.players.contains_key(&trail.slot) && !zone.is_near(trail) {
                    continue;
                }
                for way in trail.ways {
                    zone.go(way, self.last.get(&way.slot).copied(), &mut found);
                }
                let now = trail.ways.last().map_or(now, |w| w.end.max(now));
                zone.stand(trail.slot, trail.body, now, &mut found);
            }
        }
        for way in &ways {
            self.last.insert(way.slot, way.end);
        }
        found.sort_by(|a, b| a.time.total_cmp(&b.time));
        found
    }
}

impl Zone {
    fn enter(&mut self, slot: u8, time: f64, found: &mut Vec<Crossing>) {
        let due = self.inside.iter().map(|_| time).collect();
        self.players.insert(slot, due);
        tell(&self.mod_id, &self.enter, slot, time, found);
    }

    fn leave(&mut self, slot: u8, time: f64, found: &mut Vec<Crossing>) {
        self.players.remove(&slot);
        tell(&self.mod_id, &self.leave, slot, time, found);
    }

    /// Where the way goes in and out; nothing before `last`.
    fn go(&mut self, way: &Way, last: Option<f64>, found: &mut Vec<Crossing>) {
        let mut parts: Vec<(f32, f32)> = Vec::new();
        parts.extend(self.places.iter().filter_map(|p| p.shape.part_of(way)));
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        // From one place into the next is no way out.
        parts.dedup_by(|next, before| {
            let joined = next.0 <= before.1 + AT_END;
            if joined {
                before.1 = before.1.max(next.1);
            }
            joined
        });
        let time = |part: f32| {
            let time = way.start + (way.end - way.start) * f64::from(part);
            last.map_or(time, |last| time.max(last))
        };
        let slot = way.slot;
        if self.players.contains_key(&slot) && parts.first().is_none_or(|p| p.0 > 0.0) {
            self.leave(slot, time(0.0), found);
        }
        for (from, to) in parts {
            if !self.players.contains_key(&slot) {
                self.enter(slot, time(from), found);
            }
            if to < 1.0 {
                self.leave(slot, time(to), found);
            }
        }
    }

    /// Where the player is now, whatever brought them there.
    fn stand(&mut self, slot: u8, body: Option<Body>, now: f64, found: &mut Vec<Crossing>) {
        let is_in = body.is_some_and(|body| self.holds(body, now));
        match (self.players.contains_key(&slot), is_in) {
            (true, false) => self.leave(slot, now, found),
            (false, true) => self.enter(slot, now, found),
            _ => (),
        }
        let Some(due) = self.players.get_mut(&slot) else {
            return;
        };
        for ((cb, every), due) in self.inside.iter().zip(due) {
            if *due <= now {
                *due = now + every;
                tell(&self.mod_id, &[*cb], slot, now, found);
            }
        }
    }

    /// False when the player cannot have been in it.
    fn is_near(&self, trail: &Trail<'_>) -> bool {
        self.places.iter().any(|p| p.shape.touches(trail.around))
    }

    fn holds(&self, body: Body, now: f64) -> bool {
        self.places.iter().any(|p| p.shape.holds(body, now))
    }
}

fn tell(mod_id: &str, cbs: &[i32], slot: u8, time: f64, found: &mut Vec<Crossing>) {
    found.extend(cbs.iter().map(|cb| Crossing {
        time,
        mod_id: mod_id.to_string(),
        cb: *cb,
        slot,
    }));
}

/// Keeps of the way `part` where `at + step * part` is not above 0.
fn keep_below(part: &mut (f32, f32), at: f32, step: f32) {
    if step > 0.0 {
        part.1 = part.1.min(-at / step);
    } else if step < 0.0 {
        part.0 = part.0.max(-at / step);
    } else if at > 0.0 {
        part.1 = -1.0;
    }
}

impl Shape {
    /// Whether the box around the shape, at any time, touches this box.
    fn touches(&self, (mins, maxs): Body) -> bool {
        let (low, high) = match self {
            Self::Box(low, high) => (*low, *high),
            Self::Round {
                from, to, height, ..
            } => {
                let wide = from.radius.max(to.radius);
                let size = Vec3::new(wide, wide, *height);
                let (a, b) = (from.center, to.center);
                (a.min(b) - size, a.max(b) + size)
            }
        };
        mins.cmple(high).all() && maxs.cmpge(low).all()
    }

    fn circle(&self, now: f64) -> Option<Circle> {
        let Self::Round { from, to, time, .. } = self else {
            return None;
        };
        let part = match time.1 > time.0 {
            true => ((now - time.0) / (time.1 - time.0)).clamp(0.0, 1.0) as f32,
            false => 1.0,
        };
        Some(Circle {
            center: from.center.lerp(to.center, part),
            radius: from.radius + (to.radius - from.radius) * part,
        })
    }

    /// The part of the way that is inside, from 0 (its start) to 1, by the rules of `holds`.
    fn part_of(&self, way: &Way) -> Option<(f32, f32)> {
        let mut part = (0.0, 1.0);
        let (mins, maxs) = way.from;
        let (by_mins, by_maxs) = (way.to.0 - mins, way.to.1 - maxs);
        match (self, self.circle(way.end)) {
            (Self::Box(low, high), _) => {
                for i in 0..3 {
                    keep_below(&mut part, mins[i] - high[i], by_mins[i]);
                    keep_below(&mut part, low[i] - maxs[i], -by_maxs[i]);
                }
            }
            (Self::Round { height, .. }, Some(circle)) => {
                let at = (mins + maxs) * 0.5 - circle.center;
                let by = (by_mins + by_maxs) * 0.5;
                keep_below(&mut part, at.z - height, by.z);
                keep_below(&mut part, -at.z - height, -by.z);
                // |at + by * part| = radius
                let (at, by) = (at.truncate(), by.truncate());
                let (a, b) = (by.length_squared(), at.dot(by));
                let c = at.length_squared() - circle.radius * circle.radius;
                let root = b * b - a * c;
                if a > 0.0 && root >= 0.0 {
                    part.0 = part.0.max((-b - root.sqrt()) / a);
                    part.1 = part.1.min((-b + root.sqrt()) / a);
                } else if c > 0.0 {
                    return None;
                }
            }
            _ => return None,
        }
        if part.0 < AT_END {
            part.0 = 0.0;
        }
        if part.1 > 1.0 - AT_END {
            part.1 = 1.0;
        }
        (part.0 <= part.1).then_some(part)
    }

    /// Whether a player with this body is inside: a part of them in a box, their middle in a
    /// round one.
    fn holds(&self, (mins, maxs): Body, now: f64) -> bool {
        match (self, self.circle(now)) {
            (Self::Round { height, .. }, Some(circle)) => {
                let away = ((mins + maxs) * 0.5 - circle.center).abs();
                away.truncate().length() <= circle.radius && away.z <= *height
            }
            (Self::Box(low, high), _) => mins.cmple(*high).all() && maxs.cmpge(*low).all(),
            _ => false,
        }
    }

    /// The edges as lines, those of a round one at the height of the feet.
    fn edges(&self, feet: Vec3, now: f64) -> Vec<(Vec3, Vec3)> {
        if let Self::Box(mins, maxs) = self {
            return box_edges(*mins, *maxs).collect();
        }
        let Some(Circle { center, radius }) = self.circle(now) else {
            return Vec::new();
        };
        let parts = (std::f32::consts::TAU * radius / ARC)
            .ceil()
            .clamp(12.0, 4096.0);
        let at = |n: f32| {
            let (sin, cos) = (n / parts * std::f32::consts::TAU).sin_cos();
            Vec3::new(
                center.x + cos * radius,
                center.y + sin * radius,
                feet.z + 8.0,
            )
        };
        let up = Vec3::Z * 48.0;
        let lines = (0..parts as u32).map(|n| (at(n as f32), at(n as f32 + 1.0)));
        lines
            .flat_map(|(a, b)| [(a, b), (a + up, b + up)])
            .collect()
    }
}

/// The twelve edges of a box.
fn box_edges(mins: Vec3, maxs: Vec3) -> impl Iterator<Item = (Vec3, Vec3)> {
    let corner = move |n: usize| {
        let pick = |axis: usize| if n >> axis & 1 == 0 { mins } else { maxs }[axis];
        Vec3::new(pick(0), pick(1), pick(2))
    };
    let from_low = |n: usize| (0..3).filter(move |axis| n >> axis & 1 == 0);
    (0..8usize).flat_map(move |n| from_low(n).map(move |axis| (corner(n), corner(n | 1 << axis))))
}

/// The box of a living player.
pub(super) fn body(eng: &EngineApi<'_>, slot: u8) -> Option<Body> {
    let v = eng.ent(eng.client_edict(slot))?;
    let alive = eng.is_client_active(slot) && v.deadflag == 0 && v.health > 0.0;
    alive.then(|| (v.origin + v.mins, v.origin + v.maxs))
}

/// Before a command of a player: where they are, when somebody wants to know their way.
pub(in crate::server_host) fn before_move(
    core: &Arc<Mutex<ServerModHostCore>>,
    eng: &EngineApi<'_>,
    slot: u8,
) -> Option<Body> {
    let wanted = {
        let core = core.lock().unwrap_or_else(|e| e.into_inner());
        core.classes.zones.all.iter().any(|z| !z.places.is_empty())
    };
    wanted.then(|| body(eng, slot))?
}

/// After the movement of a command, before it touches what teleports. The engine runs each
/// command, and the parts of a long one, with the time of its end.
pub(in crate::server_host) fn after_move(
    core: &Arc<Mutex<ServerModHostCore>>,
    eng: &EngineApi<'_>,
    slot: u8,
    from: Option<Body>,
) {
    let (Some(from), Some(to)) = (from, body(eng, slot)) else {
        return;
    };
    let seconds = eng.frametime();
    // A plugin or a new life can take the player elsewhere in the middle of a command. No way is
    // longer than the fastest player goes, with some room for what carries and pushes them.
    let fastest = eng.cvar_f32("sv_maxvelocity") * 3.0 * seconds + 64.0;
    if from == to || from.0.distance(to.0) > fastest {
        return;
    }
    let end = eng.time();
    let mut core = core.lock().unwrap_or_else(|e| e.into_inner());
    core.classes.zones.ways.push(Way {
        slot,
        from,
        to,
        start: end - f64::from(seconds),
        end,
    });
}

/// Looks who came and who went.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let now = eng.time();
    let found = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let core = &mut *core;
        let zones = &mut core.classes.zones;
        let rests = zones.ways.is_empty() && now < zones.next_look;
        if zones.all.is_empty() || rests {
            return;
        }
        zones.next_look = now + LOOK_EVERY;
        zones.read_named(&core.places);
        let bodies: Vec<_> = (0..eng.max_clients()).map(|slot| body(eng, slot)).collect();
        zones.look(&bodies, now)
    };
    if found.is_empty() {
        return;
    }
    let crossed = |time| {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.classes.zones.crossed = time;
    };
    let mut plugins = Plugins::new(core_arc, game, eng);
    for Crossing {
        time,
        mod_id,
        cb,
        slot,
    } in found
    {
        crossed(Some(time));
        plugins.call(&mod_id, cb, false, &[player_value(slot)]);
    }
    crossed(None);
}

impl Call<'_, '_> {
    fn zone_name(&self) -> Result<String, LiveError> {
        let name = self.text(0)?;
        let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
        match (1..=32).contains(&name.len()) && name.bytes().all(plain) {
            true => Ok(name),
            false => Err(self.wrong(0, "a name of 1 to 32 letters, digits, `_` and `-`")),
        }
    }

    /// The zone of this plugin, which is made when it is new.
    fn zone<R>(&self, f: impl FnOnce(&mut Zone) -> R) -> Result<R, LiveError> {
        let name = self.zone_name()?;
        Ok(self.classes(|classes| {
            let all = &mut classes.zones.all;
            let own = |z: &Zone| z.name == name && z.mod_id == self.mod_id;
            let at = all.iter().position(own).unwrap_or_else(|| {
                all.push(Zone {
                    mod_id: self.mod_id.to_string(),
                    name: name.clone(),
                    enter: Vec::new(),
                    leave: Vec::new(),
                    inside: Vec::new(),
                    players: BTreeMap::new(),
                    places: Vec::new(),
                });
                all.len() - 1
            });
            f(&mut all[at])
        }))
    }

    /// `name`
    /// The zones, with the boxes that the map has now.
    fn zones<R>(&self, f: impl FnOnce(&mut Zones) -> R) -> R {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let core = &mut *core;
        core.classes.zones.read_named(&core.places);
        f(&mut core.classes.zones)
    }

    fn zone_open(&mut self) -> Answer {
        self.zone(|_| LiveValue::None)
    }

    /// `name, func`
    fn zone_enter(&mut self) -> Answer {
        let cb = self.func(1)?;
        self.zone(|z| z.enter.push(cb)).map(|()| cb.into())
    }

    /// `name, func`
    fn zone_leave(&mut self) -> Answer {
        let cb = self.func(1)?;
        self.zone(|z| z.leave.push(cb)).map(|()| cb.into())
    }

    /// `name, func, every`: once a second when `every` is left out.
    fn zone_inside(&mut self) -> Answer {
        let cb = self.func(1)?;
        let every = self.number_or(2, 1.0)?;
        if !(0.1..=3600.0).contains(&every) {
            return Err(self.wrong(2, "a time from 0.1 to 3600 seconds"));
        }
        self.zone(|z| {
            z.inside.push((cb, every.into()));
            z.players.values_mut().for_each(|due| due.push(0.0));
            cb.into()
        })
    }

    /// `name, player`
    fn zone_has(&mut self) -> Answer {
        let (name, slot, now) = (self.zone_name()?, self.player(1)?, self.eng.time());
        let body = body(self.eng, slot);
        let has = |body| {
            self.zones(|zones| {
                let zone = zones.zone((self.mod_id, &name));
                zone.is_some_and(|z| z.holds(body, now))
            })
        };
        Ok(body.is_some_and(has).into())
    }

    fn zone_players(&mut self) -> Answer {
        let (name, now) = (self.zone_name()?, self.eng.time());
        let bodies = (0..self.eng.max_clients()).filter_map(|s| Some((s, body(self.eng, s)?)));
        let bodies: Vec<_> = bodies.collect();
        let held = self.zones(|zones| {
            let zone = zones.zone((self.mod_id, &name));
            let is_in = |body| zone.is_some_and(|z| z.holds(body, now));
            let held = bodies.iter().filter(|(_, body)| is_in(*body));
            held.map(|(slot, _)| player_value(*slot)).collect()
        });
        Ok(LiveValue::List(held))
    }

    /// Of each place a list: its number, then the two corners of a box, or the middle and the
    /// radius of a round one.
    fn zone_places(&mut self) -> Answer {
        let (name, now) = (self.zone_name()?, self.eng.time());
        let line = |place: &Place| {
            let (a, b) = match (&place.shape, place.shape.circle(now)) {
                (Shape::Box(mins, maxs), _) => (*mins, vec3(*maxs)),
                (_, Some(circle)) => (circle.center, circle.radius.into()),
                _ => (Vec3::ZERO, LiveValue::None),
            };
            LiveValue::List(vec![place.id.into(), vec3(a), b])
        };
        let of = |zones: &mut Zones| zones.places((self.mod_id, &name)).map(line).collect();
        Ok(LiveValue::List(self.zones(of)))
    }

    /// Keeps a place until the map or the plugin ends, and gives its number.
    fn new_place(&self, shape: Shape) -> Answer {
        let id = self.classes(|c| {
            let own = c.zones.all.iter().filter(|z| z.mod_id == self.mod_id);
            if own.flat_map(|z| &z.places).filter(|p| p.id > 0).count() >= MAX_PLACES {
                return Err(LiveError::value(format!(
                    "this plugin has {MAX_PLACES} places already"
                )));
            }
            c.zones.last_id += 1;
            Ok(c.zones.last_id)
        })?;
        self.zone(|z| z.places.push(Place { id, shape }))?;
        Ok(id.into())
    }

    /// `name, corner, corner`
    fn zone_add(&mut self) -> Answer {
        let (a, b) = (self.vec3(1)?, self.vec3(2)?);
        self.new_place(Shape::Box(a.min(b), a.max(b)))
    }

    fn radius(&self, at: usize) -> Result<f32, LiveError> {
        let radius = self.float(at)?;
        match (0.0..=65536.0).contains(&radius) {
            true => Ok(radius),
            false => Err(self.wrong(at, "a radius from 0 to 65536")),
        }
    }

    /// `name, center, radius, height`: up and down there is no end without `height`.
    fn zone_add_round(&mut self) -> Answer {
        let circle = Circle {
            center: self.vec3(1)?,
            radius: self.radius(2)?,
        };
        let height = self.number_or(3, f32::INFINITY)?;
        if height.is_nan() || height <= 0.0 {
            return Err(self.wrong(3, "a height above 0"));
        }
        let (from, to, time) = (circle, circle, (0.0, 0.0));
        self.new_place(Shape::Round {
            from,
            to,
            time,
            height,
        })
    }

    /// `name, place, radius, seconds, center`: a round place gets another size, and another middle
    /// if there is one, in this time. False when it is gone or a box.
    fn zone_resize(&mut self) -> Answer {
        let (id, radius) = (self.int(1)?, self.radius(2)?);
        let seconds = self.number_or(3, 0.0)?;
        if !(0.0..=86400.0).contains(&seconds) {
            return Err(self.wrong(3, "a time from 0 to 86400 seconds"));
        }
        let center = match self.arg(4) {
            LiveValue::None => None,
            _ => Some(self.vec3(4)?),
        };
        let now = self.eng.time();
        let moved = self.zone(|zone| {
            let shape = &mut zone.places.iter_mut().find(|p| p.id == id)?.shape;
            let old = shape.circle(now)?;
            if let Shape::Round { from, to, time, .. } = shape {
                *from = old;
                *to = Circle {
                    center: center.unwrap_or(old.center),
                    radius,
                };
                *time = (now, now + f64::from(seconds));
            }
            Some(())
        })?;
        Ok(moved.is_some().into())
    }

    /// `name, place`: false when the plugin has made none with this number.
    fn zone_remove(&mut self) -> Answer {
        let id = self.int(1)?;
        self.zone(|zone| {
            let before = zone.places.len();
            zone.places.retain(|p| p.id != id || id < 0);
            (zone.places.len() < before).into()
        })
    }

    /// `name`: when the player crossed the edge, for the function that hears of it; else the time
    /// now. In millionths of a second, because a number of 32 bits is not exact enough.
    fn zone_time(&mut self) -> Answer {
        self.zone_name()?;
        let crossed = self.classes(|c| c.zones.crossed);
        let time = crossed.unwrap_or_else(|| self.eng.time());
        Ok(((time * 1e6).round() as i64).into())
    }

    /// `name, player, seconds, color`: draws the edges that are near the player, for nobody else.
    fn zone_show(&mut self) -> Answer {
        let (name, slot) = (self.zone_name()?, self.player(1)?);
        let seconds = self.number_or(2, 1.0)?;
        if !(0.1..=25.0).contains(&seconds) {
            return Err(self.wrong(2, "a time from 0.1 to 25 seconds"));
        }
        let [r, g, b] = self.color(3, GREEN)?;
        let now = self.eng.time();
        let v = self.eng.ent(self.eng.client_edict(slot));
        let feet = v.map_or(Vec3::ZERO, |v| v.origin + v.mins * Vec3::Z);
        let mut lines: Vec<(Vec3, Vec3)> = self.zones(|zones| {
            let places = zones.places((self.mod_id, &name));
            places.flat_map(|p| p.shape.edges(feet, now)).collect()
        });
        let far = |line: &(Vec3, Vec3)| {
            let (a, b) = line;
            feet.clamp(a.min(*b), a.max(*b)).distance(feet)
        };
        lines.retain(|line| far(line) < DRAW_WITHIN);
        lines.sort_by(|a, b| far(a).total_cmp(&far(b)));
        for (start, end) in lines.into_iter().take(MAX_BEAMS) {
            let beam = VfxOp::LaserBeam {
                start: start.to_array(),
                end: end.to_array(),
                rgba: [r, g, b, 255],
                life_decisec: (seconds * 10.0) as u8,
                width: 8,
                noise: 0,
                slot: Some(slot),
            };
            cs_hooks::emit_vfx(self.eng, &beam);
        }
        Ok(LiveValue::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_has_twelve_edges() {
        let (mins, maxs) = (Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0));
        let all: Vec<_> = box_edges(mins, maxs).collect();
        assert_eq!(all.len(), 12);
        let length: f32 = all.iter().map(|(a, b)| a.distance(*b)).sum();
        assert!((length - 4.0 * 6.0).abs() < 1e-4, "{all:?}");
    }

    #[test]
    fn a_round_place_shrinks_and_wanders() {
        let circle = |x, radius| Circle {
            center: Vec3::new(x, 0.0, 0.0),
            radius,
        };
        let shape = Shape::Round {
            from: circle(0.0, 1000.0),
            to: circle(100.0, 200.0),
            time: (10.0, 20.0),
            height: 50.0,
        };
        assert_eq!(shape.circle(5.0), Some(circle(0.0, 1000.0)));
        assert_eq!(shape.circle(15.0), Some(circle(50.0, 600.0)));
        assert_eq!(shape.circle(99.0), Some(circle(100.0, 200.0)));
        let player = |x, z| (Vec3::new(x, 0.0, z), Vec3::new(x, 0.0, z));
        assert!(shape.holds(player(600.0, 0.0), 15.0));
        assert!(!shape.holds(player(600.0, 0.0), 20.0));
        assert!(!shape.holds(player(0.0, 60.0), 5.0));
        let edges = shape.edges(Vec3::ZERO, 20.0);
        let on_it = |p: &Vec3| (p.truncate() - Vec3::X.truncate() * 100.0).length();
        assert!(edges.iter().all(|(a, _)| (on_it(a) - 200.0).abs() < 0.01));
    }

    /// A player standing at `x`, 32 wide.
    fn at(x: f32) -> Body {
        (
            Vec3::new(x - 16.0, -16.0, 0.0),
            Vec3::new(x + 16.0, 16.0, 72.0),
        )
    }

    fn way(from: f32, to: f32, start: f64, end: f64) -> Way {
        let (from, to) = (at(from), at(to));
        Way {
            slot: 0,
            from,
            to,
            start,
            end,
        }
    }

    /// One zone with these places; its functions are 1 for coming and 2 for going.
    fn zones(shapes: Vec<Shape>) -> Zones {
        let place = |(id, shape)| Place { id, shape };
        let zone = Zone {
            mod_id: "m".into(),
            name: "z".into(),
            enter: vec![1],
            leave: vec![2],
            inside: Vec::new(),
            players: BTreeMap::new(),
            places: (0..).zip(shapes).map(place).collect(),
        };
        Zones {
            all: vec![zone],
            ..Zones::default()
        }
    }

    fn wall(x: f32, thick: f32) -> Shape {
        let y = Vec3::new(0.0, 500.0, 500.0);
        Shape::Box(Vec3::X * x - y, Vec3::X * (x + thick) + y)
    }

    fn told(zones: &mut Zones, body: Option<Body>, now: f64) -> Vec<(i32, f64)> {
        let found = zones.look(&[body], now);
        let rounded = |time: f64| (time * 1e5).round() / 1e5;
        found.iter().map(|c| (c.cb, rounded(c.time))).collect()
    }

    /// 3500 units a second and 20 commands in a second: 175 units in one command.
    #[test]
    fn nobody_is_too_fast_for_a_thin_place() {
        let mut z = zones(vec![wall(100.0, 1.0)]);
        z.ways.push(way(0.0, 175.0, 10.0, 10.05));
        // The front of the player is there after 84 units, the back is through after 117.
        let expected = [(1, 10.024), (2, 10.033_43)];
        assert_eq!(told(&mut z, Some(at(175.0)), 10.05), expected);
        // Back again, and to a stop in it.
        z.ways.push(way(175.0, 100.0, 10.05, 10.1));
        assert_eq!(told(&mut z, Some(at(100.0)), 10.1), [(1, 10.088_67)]);
        assert_eq!(told(&mut z, Some(at(100.0)), 10.2), []);
    }

    #[test]
    fn only_a_way_goes_through_a_place() {
        // No way was told: something has put the player on the other side.
        let mut z = zones(vec![wall(100.0, 50.0)]);
        assert_eq!(told(&mut z, Some(at(0.0)), 1.0), []);
        assert_eq!(told(&mut z, Some(at(500.0)), 2.0), []);
        assert_eq!(told(&mut z, Some(at(120.0)), 3.0), [(1, 3.0)]);
        // Who is dead or gone is nowhere.
        assert_eq!(told(&mut z, None, 4.0), [(2, 4.0)]);
        // From inside to a place far away, and from there on a way that does not meet it.
        assert_eq!(told(&mut z, Some(at(120.0)), 5.0), [(1, 5.0)]);
        z.ways.push(way(700.0, 800.0, 5.0, 5.05));
        assert_eq!(told(&mut z, Some(at(800.0)), 5.05), [(2, 5.0)]);
    }

    #[test]
    fn it_goes_on_when_the_time_goes_back() {
        let mut z = zones(vec![wall(100.0, 50.0)]);
        z.all[0].inside.push((3, 1.0));
        z.ways.push(way(0.0, 120.0, 99.0, 100.0));
        let entered = told(&mut z, Some(at(120.0)), 100.0);
        assert_eq!(entered, [(1, 99.7), (3, 100.0)]);
        z.went_back(90.0);
        assert_eq!(told(&mut z, Some(at(120.0)), 90.0), [(3, 90.0)]);
        assert_eq!(told(&mut z, Some(at(120.0)), 90.5), []);
        z.ways.push(way(120.0, 320.0, 90.5, 91.5));
        let left = told(&mut z, Some(at(320.0)), 91.5);
        assert_eq!(left, [(2, 90.73)]);
    }

    #[test]
    fn two_places_side_by_side_are_one() {
        let mut z = zones(vec![wall(150.0, 50.0), wall(100.0, 50.0), wall(400.0, 1.0)]);
        z.ways.push(way(0.0, 1000.0, 0.0, 1.0));
        let expected = [(1, 0.084), (2, 0.216), (1, 0.384), (2, 0.417)];
        assert_eq!(told(&mut z, Some(at(1000.0)), 1.0), expected);
    }

    #[test]
    fn a_way_crosses_a_round_place() {
        let circle = Circle {
            center: Vec3::new(500.0, 30.0, 0.0),
            radius: 50.0,
        };
        let ring = |height| Shape::Round {
            from: circle,
            to: circle,
            time: (0.0, 0.0),
            height,
        };
        // The middle of the player is 36 above the feet and passes 30 beside the center.
        let mut z = zones(vec![ring(40.0)]);
        z.ways.push(way(0.0, 1000.0, 0.0, 1.0));
        let through = [(1, 0.46), (2, 0.54)];
        assert_eq!(told(&mut z, Some(at(1000.0)), 1.0), through);
        let mut z = zones(vec![ring(f32::INFINITY)]);
        z.ways.push(way(0.0, 1000.0, 0.0, 1.0));
        assert_eq!(told(&mut z, Some(at(1000.0)), 1.0), through);
        let mut z = zones(vec![ring(30.0)]);
        z.ways.push(way(0.0, 1000.0, 0.0, 1.0));
        assert_eq!(told(&mut z, Some(at(1000.0)), 1.0), []);
    }

    /// 32 players who all move and 100 zones. Run it with `--ignored --nocapture` for the time.
    #[test]
    #[ignore = "a measurement"]
    fn how_long_a_look_takes() {
        let mut z = Zones::default();
        for n in 0..100 {
            let mut one = zones(vec![wall(n as f32 * 100.0, 1.0)]).all.remove(0);
            one.name = n.to_string();
            z.all.push(one);
        }
        let frames = 2000;
        let begin = std::time::Instant::now();
        let mut crossings = 0;
        for frame in 0..frames {
            let x = (frame % 1000) as f32 * 10.0;
            let now = f64::from(frame) * 0.01;
            z.ways.extend((0..32).map(|slot| Way {
                slot,
                ..way(x, x + 10.0, now, now + 0.01)
            }));
            crossings += z.look(&[Some(at(x + 10.0)); 32], now + 0.01).len();
        }
        let each = begin.elapsed() / frames as u32;
        println!("{each:?} for a frame, {crossings} crossings");
    }
}
