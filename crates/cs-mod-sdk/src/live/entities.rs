//! Entities and traces.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// One entity: the place in the server's table with a number that no other entity had there. When
/// the entity is gone every call is an error, also when the place has a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Entity(pub i64);

impl From<Entity> for LiveValue {
    fn from(x: Entity) -> Self {
        Self::Entity(x.0)
    }
}

impl From<Player> for LiveValue {
    fn from(x: Player) -> Self {
        Self::Entity(x.edict_index().into())
    }
}

fn or_none(entity: Option<Entity>) -> LiveValue {
    entity.map_or(LiveValue::None, LiveValue::from)
}

impl Entity {
    /// A new entity of a class; `None` if another plugin forbids it, and while the module is loaded.
    pub fn create(host: &mut impl HostBridge, classname: &str) -> Answer<Option<Self>> {
        ask(host, "ent_create", &[classname.into()])
    }

    /// The entity that is at `index` now.
    pub fn at(host: &mut impl HostBridge, index: u16) -> Answer<Option<Self>> {
        ask(host, "ent_handle", &[i32::from(index).into()])
    }

    pub fn by_class(host: &mut impl HostBridge, classname: &str) -> Answer<Vec<Self>> {
        ask(host, "ents_by_class", &[classname.into()])
    }

    /// The entities within `radius` units, of one class or of all.
    pub fn in_sphere(
        host: &mut impl HostBridge,
        origin: [f32; 3],
        radius: f32,
        classname: Option<&str>,
    ) -> Answer<Vec<Self>> {
        let class = classname.map_or(LiveValue::None, LiveValue::from);
        ask(
            host,
            "ents_in_sphere",
            &[origin.into(), radius.into(), class],
        )
    }

    pub fn index(self) -> u16 {
        (self.0 & 0xffff) as u16
    }

    /// Whether it is still there.
    pub fn valid(self, host: &mut impl HostBridge) -> bool {
        ask(host, "ent_valid", &[self.into()]).unwrap_or(false)
    }

    /// A field by its name in the original's `entvars_t`: `health`, `velocity`, `iuser1`.
    pub fn get<T: FromLive>(self, host: &mut impl HostBridge, field: &str) -> Answer<T> {
        ask(host, "ent_get", &[self.into(), field.into()])
    }

    /// Sets a field. `model`, `viewmodel` and `weaponmodel` need a file that was precached.
    pub fn set(
        self,
        host: &mut impl HostBridge,
        field: &str,
        value: impl Into<LiveValue>,
    ) -> Answer<()> {
        ask(host, "ent_set", &[self.into(), field.into(), value.into()])
    }

    pub fn set_size(
        self,
        host: &mut impl HostBridge,
        mins: [f32; 3],
        maxs: [f32; 3],
    ) -> Answer<()> {
        ask(
            host,
            "ent_set_size",
            &[self.into(), mins.into(), maxs.into()],
        )
    }

    /// A key and value as in a map, before [`spawn`](Self::spawn).
    pub fn key_value(self, host: &mut impl HostBridge, key: &str, value: &str) -> Answer<()> {
        ask(
            host,
            "ent_key_value",
            &[self.into(), key.into(), value.into()],
        )
    }

    /// Lets the game start the entity; `false` if it did not want to live.
    pub fn spawn(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "ent_spawn", &[self.into()])
    }

    pub fn remove(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "ent_remove", &[self.into()])
    }
}

/// What a trace goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ignore {
    #[default]
    Nothing,
    /// Players and everything else that is no brush.
    Monsters,
    /// Like the flight of a missile, with a larger box for monsters.
    Missile,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trace {
    /// How far it came: 1 is the whole way.
    pub fraction: f32,
    pub end: [f32; 3],
    pub normal: [f32; 3],
    /// What was hit; the world is entity 0.
    pub entity: Option<Entity>,
    pub hitgroup: i32,
    pub all_solid: bool,
    pub start_solid: bool,
}

impl FromLive for Trace {
    fn from_live(value: LiveValue) -> Option<Self> {
        let mut all = Vec::<LiveValue>::from_live(value)?.into_iter();
        let mut next = || all.next();
        Some(Self {
            fraction: f32::from_live(next()?)?,
            end: FromLive::from_live(next()?)?,
            normal: FromLive::from_live(next()?)?,
            entity: FromLive::from_live(next()?)?,
            hitgroup: i32::from_live(next()?)?,
            all_solid: bool::from_live(next()?)?,
            start_solid: bool::from_live(next()?)?,
        })
    }
}

/// A line from `start` to `end`, past the entity `skip`.
pub fn trace_line(
    host: &mut impl HostBridge,
    start: [f32; 3],
    end: [f32; 3],
    ignore: Ignore,
    skip: Option<Entity>,
) -> Answer<Trace> {
    let ignore = LiveValue::Int(ignore as i64);
    let args = [start.into(), end.into(), ignore, or_none(skip)];
    ask(host, "trace_line", &args)
}

/// The same with a box: `hull` 0 is a point, 1 a standing player, 2 a large monster, 3 a crouched
/// player.
pub fn trace_hull(
    host: &mut impl HostBridge,
    start: [f32; 3],
    end: [f32; 3],
    hull: u8,
    ignore: Ignore,
    skip: Option<Entity>,
) -> Answer<Trace> {
    let ignore = LiveValue::Int(ignore as i64);
    let args = [start.into(), end.into(), hull.into(), ignore, or_none(skip)];
    ask(host, "trace_hull", &args)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::MockHostBridge;

    #[test]
    fn a_plugin_can_be_tested_without_a_server() {
        let mut host = MockHostBridge::default();
        let answer = Ok(LiveValue::Entity(5 << 16 | 40));
        host.live_answers.insert("ent_create".to_string(), answer);
        let e = Entity::create(&mut host, "info_target").unwrap().unwrap();
        assert_eq!(e.index(), 40);
        e.set(&mut host, "origin", [1.0, 2.0, 3.0]).unwrap();
        assert_eq!(e.get(&mut host, "origin"), Ok([1.0, 2.0, 3.0]));
        assert!(e.get::<f32>(&mut host, "origin").is_err());
        assert_eq!(host.live_calls[0].0, "ent_create");

        let why = "the entity 40 is not there any more".to_string();
        host.live_answers
            .insert("ent_remove".to_string(), Err(why.clone()));
        assert_eq!(e.remove(&mut host), Err(why));
    }

    #[test]
    fn a_trace_is_read_from_its_list() {
        let all = [
            LiveValue::Float(0.5),
            LiveValue::Vec3([1.0; 3]),
            LiveValue::Vec3([0.0, 0.0, 1.0]),
            LiveValue::None,
            LiveValue::Int(2),
            LiveValue::Int(0),
            LiveValue::Int(1),
        ];
        let t = Trace::from_live(LiveValue::List(all.to_vec())).unwrap();
        assert_eq!((t.fraction, t.entity, t.hitgroup), (0.5, None, 2));
        assert!(!t.all_solid && t.start_solid);
        assert_eq!(Trace::from_live(LiveValue::List(all[1..].to_vec())), None);
    }
}
