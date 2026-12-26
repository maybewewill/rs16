//! Props: things in the world with a model that tell who touches and who uses them, and that can
//! move along a curve.

use cs_engine::consts::{MOVETYPE_NOCLIP, MOVETYPE_NONE, MOVETYPE_TOSS, SOLID_BBOX, SOLID_TRIGGER};
use cs_engine::walk_game::buttons::IN_USE;
use cs_mod_api::Permission::Entities;

use super::classes::{Plugins, player_value};
use super::zones::{Body, body};
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("prop_open", Entities, Load, |c| c.prop_open()),
    ("prop_touch", Entities, Load, |c| c.prop_touch()),
    ("prop_use", Entities, Load, |c| c.prop_use()),
    ("prop_arrive", Entities, Load, |c| c.prop_arrive()),
    ("prop_add", Entities, Live, |c| c.prop_add()),
    ("prop_all", Entities, Live, |c| c.prop_all()),
    ("prop_clear", Entities, Live, |c| c.prop_clear()),
    ("prop_animate", Entities, Live, |c| c.prop_animate()),
    ("prop_move", Entities, Live, |c| c.prop_move()),
    ("prop_stop", Entities, Live, |c| c.prop_stop()),
];

/// One plugin can have so many at the same time.
const MAX_PROPS: usize = 512;
const MAX_POINTS: usize = 64;
/// A curve is a row of so many straight pieces from one point to the next.
const PIECES: u16 = 16;
/// As far as the game looks for something to use, and how near to the middle of the view.
const USE_WITHIN: f32 = 64.0;
const USE_VIEW: f32 = 0.7;
/// Who stands at a solid thing does not overlap with it.
const SKIN: Vec3 = Vec3::splat(2.0);

/// What a plugin makes many of.
struct Kind {
    mod_id: String,
    name: String,
    model: String,
    /// It stops players. Not while it moves, and not while somebody is in it: they could never get
    /// out again.
    solid: bool,
    falls: bool,
    size: Vec3,
    animation: LiveValue,
    /// It stays when a round starts.
    keep: bool,
    touch: Vec<i32>,
    using: Vec<i32>,
    arrive: Vec<i32>,
}

struct Prop {
    id: EdictId,
    mod_id: String,
    kind: String,
    touching: BTreeSet<u8>,
    way: Option<Way>,
    /// Players go through a solid thing now, see [`Kind::solid`].
    passes: bool,
}

/// A curve with the time for it.
pub(super) struct Way {
    /// The points of the curve and how far each is from the start.
    line: Vec<(f32, Vec3)>,
    start: f64,
    seconds: f64,
    again: bool,
    turn: bool,
}

#[derive(Default)]
pub(in crate::server_host) struct Props {
    kinds: Vec<Kind>,
    all: Vec<Prop>,
    /// Of plugins that are gone; the next frame removes them.
    gone: Vec<EdictId>,
    /// Who held the key to use things in the last frame.
    pressed: BTreeSet<u8>,
}

impl Kind {
    fn is(&self, (mod_id, name): (&str, &str)) -> bool {
        self.name == name && self.mod_id == mod_id
    }
}

impl Prop {
    fn is(&self, (mod_id, kind): (&str, &str)) -> bool {
        self.kind == kind && self.mod_id == mod_id
    }

    fn of(&self) -> (&str, &str) {
        (&self.mod_id, &self.kind)
    }
}

impl Props {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.kinds.retain(|k| k.mod_id != mod_id);
        let gone = self.all.extract_if(.., |p| p.mod_id == mod_id);
        self.gone.extend(gone.map(|p| p.id));
    }

    /// The entities end with the map by themselves.
    pub fn map_end(&mut self) {
        self.all.clear();
        self.gone.clear();
        self.pressed.clear();
    }

    /// The things of the last round go, those with `keep` stay.
    pub fn round_starts(&mut self) {
        let kinds = &self.kinds;
        let keeps = |p: &Prop| kinds.iter().any(|k| k.keep && k.is(p.of()));
        let gone = self.all.extract_if(.., |p| !keeps(p));
        self.gone.extend(gone.map(|p| p.id));
    }

    fn kind(&self, of: (&str, &str)) -> Option<&Kind> {
        self.kinds.iter().find(|k| k.is(of))
    }
}

impl Way {
    /// A curve through all points (Catmull and Rom), closed when it goes round and round.
    pub(super) fn new(points: &[Vec3], seconds: f64, again: bool, turn: bool, start: f64) -> Self {
        let last = points.len() - 1;
        let at = |i: isize| match again {
            true => points[i.rem_euclid(points.len() as isize) as usize],
            false => points[i.clamp(0, last as isize) as usize],
        };
        let mut line = vec![(0.0, points[0])];
        let parts = if again { points.len() } else { last };
        for part in 0..parts as isize {
            let [a, b, c, d] = [part - 1, part, part + 1, part + 2].map(at);
            for piece in 1..=PIECES {
                let t = f32::from(piece) / f32::from(PIECES);
                let point = 0.5
                    * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (3.0 * b - a - 3.0 * c + d) * t * t * t);
                let (far, before) = line[line.len() - 1];
                line.push((far + point.distance(before), point));
            }
        }
        Self {
            line,
            start,
            seconds,
            again,
            turn,
        }
    }

    /// The place at this time, the direction there, and whether that is the end.
    pub(super) fn at(&self, now: f64) -> (Vec3, Vec3, bool) {
        let part = ((now - self.start) / self.seconds).max(0.0);
        let over = part >= 1.0 && !self.again;
        let part = if self.again {
            part.fract()
        } else {
            part.min(1.0)
        };
        let (whole, end) = self.line[self.line.len() - 1];
        let far = part as f32 * whole;
        let next = self.line.partition_point(|(d, _)| *d <= far);
        let Some((b_far, b)) = self.line.get(next).copied() else {
            let before = self.line[self.line.len().saturating_sub(2)].1;
            return (end, end - before, over);
        };
        let (a_far, a) = self.line[next - 1];
        (a.lerp(b, (far - a_far) / (b_far - a_far)), b - a, over)
    }
}

/// The nearest point of the box of an entity.
fn nearest(v: &cs_engine::EntVars, to: Vec3) -> Vec3 {
    to.clamp(v.origin + v.mins, v.origin + v.maxs)
}

/// The thing in front of a player that can be used.
fn in_front<'a>(props: &'a Props, eng: &EngineApi<'_>, slot: u8) -> Option<&'a Prop> {
    let me = eng.ent(eng.client_edict(slot))?;
    let eyes = me.origin + me.view_ofs;
    let (down, yaw) = (me.v_angle.x.to_radians(), me.v_angle.y.to_radians());
    let forward = Vec3::new(down.cos() * yaw.cos(), down.cos() * yaw.sin(), -down.sin());
    let mut best = None;
    for prop in &props.all {
        if props.kind(prop.of()).is_none_or(|k| k.using.is_empty()) {
            continue;
        }
        let Some(v) = eng.ent(prop.id) else {
            continue;
        };
        let to_middle = v.origin + (v.mins + v.maxs) * 0.5 - eyes;
        let view = to_middle.normalize_or(forward).dot(forward);
        let near = nearest(v, me.origin).distance(me.origin) <= USE_WITHIN;
        if near && view >= best.map_or(USE_VIEW, |(view, _)| view) {
            best = Some((view, prop));
        }
    }
    best.map(|(_, prop)| prop)
}

/// Whether a living player is inside, not only beside it.
fn somebody_in(eng: &EngineApi<'_>, bodies: &[Option<Body>], id: EdictId) -> bool {
    let Some(v) = eng.ent(id) else {
        return false;
    };
    let (low, high) = (v.origin + v.mins, v.origin + v.maxs);
    let mut bodies = bodies.iter().flatten();
    bodies.any(|(mins, maxs)| mins.cmplt(high).all() && maxs.cmpgt(low).all())
}

fn remove_gone(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let gone = std::mem::take(&mut core.classes.props.gone);
    drop(core);
    for id in gone {
        remove_entity(core_arc, game.as_deref_mut(), eng, id);
    }
}

/// The things of the last round go, before a plugin puts new ones there.
pub(in crate::server_host) fn round_starts(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    core.classes.props.round_starts();
    drop(core);
    remove_gone(core_arc, Some(g), eng);
}

/// Moves what moves, and looks who touches and uses what.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    // What a plugin moves does not go back with the game.
    let now = eng.clock();
    let stands_still = eng.going_back().is_some();
    let lock = || core_arc.lock().unwrap_or_else(|e| e.into_inner());
    remove_gone(core_arc, game.as_deref_mut(), eng);
    // The plugin, its function, the entity and the player.
    let mut calls: Vec<(String, i32, EdictId, Option<u8>)> = Vec::new();
    {
        let mut core = lock();
        let props = &mut core.classes.props;
        props.all.retain(|p| eng.ent(p.id).is_some());
        if props.all.is_empty() {
            return;
        }
        let bodies: Vec<_> = (0..eng.max_clients()).map(|slot| body(eng, slot)).collect();
        let Props { kinds, all, .. } = props;
        for prop in all.iter_mut() {
            let Some(kind) = kinds.iter().find(|k| k.is(prop.of())) else {
                continue;
            };
            let mut call = |funcs: &[i32], player| {
                let mod_id = || kind.mod_id.clone();
                calls.extend(funcs.iter().map(|cb| (mod_id(), *cb, prop.id, player)));
            };
            if let Some(way) = &prop.way {
                let (origin, direction, over) = way.at(now);
                eng.set_origin(prop.id, origin);
                if let Some(v) = eng.ent_mut(prop.id) {
                    if way.turn && direction.truncate().length() > 0.01 {
                        v.angles.y = direction.y.atan2(direction.x).to_degrees();
                    }
                    if over {
                        v.movetype = kind.movetype();
                    }
                }
                if over {
                    prop.way = None;
                    call(&kind.arrive, None);
                }
            }
            if kind.solid {
                let passes = prop.way.is_some() || somebody_in(eng, &bodies, prop.id);
                if passes != prop.passes {
                    prop.passes = passes;
                    let at = eng.ent_mut(prop.id).map(|v| {
                        v.solid = if passes { SOLID_TRIGGER } else { SOLID_BBOX };
                        v.origin
                    });
                    // The engine files solid things elsewhere.
                    if let Some(at) = at {
                        eng.set_origin(prop.id, at);
                    }
                }
            }
            if kind.touch.is_empty() || stands_still {
                continue;
            }
            let Some(v) = eng.ent(prop.id) else {
                continue;
            };
            let (low, high) = (v.origin + v.mins - SKIN, v.origin + v.maxs + SKIN);
            for (slot, body) in (0..).zip(&bodies) {
                let touches = body
                    .is_some_and(|(mins, maxs)| mins.cmple(high).all() && maxs.cmpge(low).all());
                if !touches {
                    prop.touching.remove(&slot);
                } else if prop.touching.insert(slot) {
                    call(&kind.touch, Some(slot));
                }
            }
        }
        if !stands_still && props.kinds.iter().any(|k| !k.using.is_empty()) {
            for slot in 0..eng.max_clients() {
                let v = body(eng, slot).and_then(|_| eng.ent(eng.client_edict(slot)));
                if v.is_none_or(|v| v.button & i32::from(IN_USE) == 0) {
                    props.pressed.remove(&slot);
                } else if props.pressed.insert(slot)
                    && let Some(prop) = in_front(props, eng, slot)
                    && let Some(kind) = props.kind(prop.of())
                {
                    let with = |cb: &i32| (kind.mod_id.clone(), *cb, prop.id, Some(slot));
                    calls.extend(kind.using.iter().map(with));
                }
            }
        }
    }
    if calls.is_empty() {
        return;
    }
    let mut plugins = Plugins::new(core_arc, game, eng);
    for (mod_id, cb, id, player) in calls {
        // The function before may have taken it away.
        if !plugins.has_entity(id) {
            continue;
        }
        let player = player.map(player_value).into_iter();
        let args: Vec<LiveValue> = player.chain([entity_value(Some(id))]).collect();
        plugins.call(&mod_id, cb, false, &args);
    }
}

impl Kind {
    fn movetype(&self) -> u8 {
        if self.falls {
            MOVETYPE_TOSS
        } else {
            MOVETYPE_NONE
        }
    }
}

impl Call<'_, '_> {
    /// `name, model, solid, falls, size, animation, keep`
    fn prop_open(&mut self) -> Answer {
        let (name, model) = (self.text(0)?, self.model_file(1)?);
        if name.is_empty() || name.len() > 64 {
            return Err(self.wrong(0, "a name of 1 to 64 bytes"));
        }
        if model.is_empty() {
            return Err(self.wrong(1, "a file like models/w_c4.mdl"));
        }
        let size = match self.arg(4) {
            LiveValue::None => Vec3::splat(32.0),
            _ => self.vec3(4)?,
        };
        if !size.cmpge(Vec3::ONE).all() || !size.cmple(Vec3::splat(4096.0)).all() {
            return Err(self.wrong(4, "width, depth and height from 1 to 4096"));
        }
        let kind = Kind {
            mod_id: self.mod_id.to_string(),
            name: name.clone(),
            model: model.clone(),
            solid: self.yes(2)?,
            falls: self.yes(3)?,
            size,
            animation: self.arg(5).clone(),
            keep: self.yes(6)?,
            touch: Vec::new(),
            using: Vec::new(),
            arrive: Vec::new(),
        };
        self.want_models(&[model])?;
        self.classes(|c| {
            if c.props.kind((self.mod_id, &name)).is_some() {
                return Err(LiveError::value(format!(
                    "this plugin has a prop `{name}` already: give this one another name"
                )));
            }
            c.props.kinds.push(kind);
            Ok(LiveValue::None)
        })
    }

    /// The kind that the call names.
    fn prop_kind<R>(&self, f: impl FnOnce(&mut Kind) -> R) -> Result<R, LiveError> {
        let name = self.text(0)?;
        self.classes(|c| {
            let kind = c.props.kinds.iter_mut();
            let kind = kind.into_iter().find(|k| k.is((self.mod_id, &name)));
            let gone = || {
                LiveError::value(format!(
                    "there is no prop `{name}`: make it while the plugin is loaded, and look in \
                     the log whether its model was missing"
                ))
            };
            kind.map(f).ok_or_else(gone)
        })
    }

    /// `name, func`
    fn prop_touch(&mut self) -> Answer {
        let cb = self.func(1)?;
        self.prop_kind(|k| k.touch.push(cb)).map(|()| cb.into())
    }

    /// `name, func`
    fn prop_use(&mut self) -> Answer {
        let cb = self.func(1)?;
        self.prop_kind(|k| k.using.push(cb)).map(|()| cb.into())
    }

    /// `name, func`
    fn prop_arrive(&mut self) -> Answer {
        let cb = self.func(1)?;
        self.prop_kind(|k| k.arrive.push(cb)).map(|()| cb.into())
    }

    /// `name, at, yaw`: gives the entity, or nothing when a plugin was against it.
    fn prop_add(&mut self) -> Answer {
        let (at, yaw) = (self.vec3(1)?, self.number_or(2, 0.0)?);
        if at.abs().max_element() > 32768.0 {
            return Err(self.wrong(1, "a place on the map"));
        }
        let (model, movetype, size, animation) =
            self.prop_kind(|k| (k.model.clone(), k.movetype(), k.size, k.animation.clone()))?;
        if self.eng.model_index(&model).is_none() {
            return Err(LiveError::value(format!(
                "{model} is there with the next map: the plugin was loaded in the middle of this one"
            )));
        }
        let own = |c: &mut Classes| {
            c.props
                .all
                .iter()
                .filter(|p| p.mod_id == self.mod_id && self.eng.ent(p.id).is_some())
                .count()
        };
        if self.classes(own) >= MAX_PROPS {
            return Err(LiveError::value(format!(
                "this plugin has {MAX_PROPS} props already"
            )));
        }
        self.touched.all = true;
        let game = self.game.as_deref_mut();
        let Some(id) = create_entity(self.core, game, self.eng, "info_target") else {
            return Ok(LiveValue::None);
        };
        self.eng.set_model(id, &model);
        if let Some(v) = self.eng.ent_mut(id) {
            v.solid = SOLID_TRIGGER;
            v.movetype = movetype;
            v.angles.y = yaw;
        }
        let (x, y) = (size.x * 0.5, size.y * 0.5);
        (self.eng).set_size(id, Vec3::new(-x, -y, 0.0), Vec3::new(x, y, size.z));
        self.eng.set_origin(id, at);
        if let Err(why) = self.animate(id, &animation, 1.0) {
            self.eng.remove_entity(id);
            return Err(why);
        }
        let (mod_id, kind) = (self.mod_id.to_string(), self.text(0)?);
        self.classes(|c| {
            c.props.all.push(Prop {
                id,
                mod_id,
                kind,
                touching: BTreeSet::new(),
                way: None,
                passes: true,
            });
        });
        Ok(entity_value(Some(id)))
    }

    /// Plays a sequence of the model, by its name or its number.
    fn animate(&mut self, id: EdictId, which: &LiveValue, speed: f32) -> Result<(), LiveError> {
        let model = self.eng.ent(id).map_or(0, |v| v.modelindex);
        let model = self.eng.studio_model(model);
        let sequences = model.as_deref().map(|m| &m.sequences);
        let sequence = match which {
            LiveValue::None => Some(0),
            LiveValue::Int(x) => u16::try_from(*x).ok(),
            LiveValue::Text(name) => sequences.map_or(Some(0), |all| {
                let at = all.iter().position(|s| s.label.eq_ignore_ascii_case(name));
                at.and_then(|at| u16::try_from(at).ok())
            }),
            _ => None,
        };
        let there = |s: &u16| sequences.is_none_or(|all| usize::from(*s) < all.len().max(1));
        let Some(sequence) = sequence.filter(there) else {
            let names = sequences.into_iter().flatten().map(|s| s.label.as_str());
            let names: Vec<&str> = names.take(20).collect();
            return Err(LiveError::value(format!(
                "the model has no such animation; it has {}",
                names.join(", ")
            )));
        };
        let now = self.eng.time() as f32;
        if let Some(v) = self.eng.ent_mut(id) {
            v.sequence = sequence;
            v.frame = 0.0;
            v.framerate = speed;
            v.animtime = now;
        }
        Ok(())
    }

    /// The entity of this call, which has to be one of the props that the call names.
    fn prop(&self, at: usize) -> Result<EdictId, LiveError> {
        let (name, id) = (self.text(0)?, self.entity(at)?);
        let own = |p: &Prop| p.id == id && p.is((self.mod_id, &name));
        match self.classes(|c| c.props.all.iter().any(own)) {
            true => Ok(id),
            false => Err(self.wrong(at, "an entity that `add` of this prop gave")),
        }
    }

    fn prop_all(&mut self) -> Answer {
        let name = self.text(0)?;
        self.prop_kind(|_| ())?;
        let ids: Vec<EdictId> = self.classes(|c| {
            let own = c.props.all.iter().filter(|p| p.is((self.mod_id, &name)));
            own.map(|p| p.id).collect()
        });
        let there = ids.into_iter().filter(|id| self.eng.ent(*id).is_some());
        Ok(LiveValue::List(
            there.map(|id| entity_value(Some(id))).collect(),
        ))
    }

    /// Removes all of this name.
    fn prop_clear(&mut self) -> Answer {
        let name = self.text(0)?;
        let ids: Vec<EdictId> = self.classes(|c| {
            let own = |p: &mut Prop| p.is((self.mod_id, &name));
            c.props.all.extract_if(.., own).map(|p| p.id).collect()
        });
        self.touched.all = true;
        for id in ids {
            remove_entity(self.core, self.game.as_deref_mut(), self.eng, id);
        }
        Ok(LiveValue::None)
    }

    /// `name, entity, animation, speed`
    fn prop_animate(&mut self) -> Answer {
        let (id, speed) = (self.prop(1)?, self.number_or(3, 1.0)?);
        if !(0.0..=10.0).contains(&speed) {
            return Err(self.wrong(3, "a speed from 0 to 10"));
        }
        let which = self.arg(2).clone();
        self.touched.entity(id.index);
        self.animate(id, &which, speed).map(|()| LiveValue::None)
    }

    /// The places of a way: a list, or only one.
    pub(super) fn points(&self, at: usize) -> Result<Vec<Vec3>, LiveError> {
        let all = match self.arg(at) {
            LiveValue::List(all) => all.as_slice(),
            one => std::slice::from_ref(one),
        };
        let point = |value: &LiveValue| match value {
            LiveValue::Vec3(p) => Some(Vec3::from_array(*p)),
            _ => None,
        };
        let points: Option<Vec<Vec3>> = all.iter().map(point).collect();
        let points = points.ok_or_else(|| self.wrong(at, "a list of places"))?;
        let good = |p: &Vec3| p.is_finite() && p.abs().max_element() <= 32768.0;
        match (1..=MAX_POINTS).contains(&points.len()) && points.iter().all(good) {
            true => Ok(points),
            false => Err(self.wrong(at, "1 to 64 places on the map")),
        }
    }

    pub(super) fn seconds_of_way(&self, at: usize) -> Result<f64, LiveError> {
        let seconds = self.float(at)?;
        match (0.05..=86400.0).contains(&seconds) {
            true => Ok(seconds.into()),
            false => Err(self.wrong(at, "a time from 0.05 to 86400 seconds")),
        }
    }

    /// `name, entity, points, seconds, loop, turn`
    fn prop_move(&mut self) -> Answer {
        let id = self.prop(1)?;
        let start = self.eng.ent(id).map_or(Vec3::ZERO, |v| v.origin);
        let mut points = self.points(2)?;
        points.insert(0, start);
        let seconds = self.seconds_of_way(3)?;
        let turn = *self.arg(5) == LiveValue::None || self.yes(5)?;
        let (again, now) = (self.yes(4)?, self.eng.clock());
        let way = Way::new(&points, seconds, again, turn, now);
        if let Some(v) = self.eng.ent_mut(id) {
            v.movetype = MOVETYPE_NOCLIP;
            v.velocity = Vec3::ZERO;
        }
        self.touched.entity(id.index);
        self.classes(|c| {
            let prop = c.props.all.iter_mut().find(|p| p.id == id);
            if let Some(prop) = prop {
                prop.way = Some(way);
            }
        });
        Ok(LiveValue::None)
    }

    /// `name, entity`: it stays where it is, or falls when it is of that kind.
    fn prop_stop(&mut self) -> Answer {
        let id = self.prop(1)?;
        let movetype = self.prop_kind(|k| k.movetype())?;
        let moved = self.classes(|c| {
            let prop = c.props.all.iter_mut().find(|p| p.id == id);
            prop.is_some_and(|p| p.way.take().is_some())
        });
        if moved && let Some(v) = self.eng.ent_mut(id) {
            v.movetype = movetype;
        }
        self.touched.entity(id.index);
        Ok(moved.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_goes_through_all_points_with_one_speed() {
        let points = [
            Vec3::ZERO,
            Vec3::new(100.0, 0.0, 0.0),
            Vec3::new(100.0, 300.0, 50.0),
        ];
        let way = Way::new(&points, 10.0, false, true, 5.0);
        assert_eq!(way.at(0.0).0, points[0]);
        assert_eq!(way.at(15.0), (points[2], way.at(15.0).1, true));
        assert!(way.line.iter().any(|(_, p)| p.distance(points[1]) < 0.01));
        let place = |t: f64| way.at(5.0 + t).0;
        let speeds: Vec<f32> = (0..100)
            .map(|i| f64::from(i) * 0.1)
            .map(|t| place(t).distance(place(t + 0.1)))
            .collect();
        let whole: f32 = speeds.iter().sum();
        assert!(
            speeds.iter().all(|s| (s - whole / 100.0).abs() < 0.5),
            "{speeds:?}"
        );
    }

    #[test]
    fn a_closed_way_begins_again() {
        let points = [Vec3::ZERO, Vec3::X * 100.0, Vec3::Y * 100.0];
        let way = Way::new(&points, 3.0, true, true, 0.0);
        let (there, _, over) = way.at(30.0);
        assert!(there.length() < 0.1 && !over);
        assert_eq!(way.at(1.0).0, way.at(4.0).0);
        // From a point to itself: no way at all, and no division by it.
        let still = Way::new(&[Vec3::ONE, Vec3::ONE], 1.0, false, true, 0.0);
        assert_eq!(still.at(0.5).0, Vec3::ONE);
    }
}
