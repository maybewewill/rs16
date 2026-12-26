//! Entities and traces.

use cs_amxx::entities::{self, Value, Var};
use cs_engine::MoveFilter;
use cs_engine::collision::Hull;
use glam::Vec3;

use super::*;
use crate::view::allowed_flags;

pub(super) const FUNCTIONS: &[Function] = &[
    ("ent_create", Permission::Entities, Load, |c| c.ent_create()),
    ("ent_handle", Permission::Entities, Live, |c| c.ent_handle()),
    ("ent_valid", Permission::Entities, Live, |c| c.ent_valid()),
    ("ent_remove", Permission::Entities, Live, |c| c.ent_remove()),
    ("ent_spawn", Permission::Entities, Live, |c| c.ent_spawn()),
    ("ent_key_value", Permission::Entities, Live, |c| {
        c.ent_key_value()
    }),
    ("ent_get", Permission::Entities, Live, |c| c.ent_get()),
    ("ent_set", Permission::Entities, Live, |c| c.ent_set()),
    ("ent_set_size", Permission::Entities, Live, |c| {
        c.ent_set_size()
    }),
    ("ents_by_class", Permission::Entities, Live, |c| {
        c.ents_by_class()
    }),
    ("ents_in_sphere", Permission::Entities, Live, |c| {
        c.ents_in_sphere()
    }),
    ("trace_line", Permission::Traces, Live, |c| c.trace_line()),
    ("trace_hull", Permission::Traces, Live, |c| c.trace_hull()),
];

pub(super) fn vec3(v: Vec3) -> LiveValue {
    LiveValue::Vec3(v.to_array())
}

impl Call<'_, '_> {
    fn ent_create(&mut self) -> Answer {
        let class = self.text(0)?;
        if class.is_empty() {
            return Err(LiveError::value("an entity needs a class name"));
        }
        self.touched.all = true;
        let game = self.game.as_deref_mut();
        Ok(entity_value(create_entity(
            self.core, game, self.eng, &class,
        )))
    }

    fn ent_handle(&mut self) -> Answer {
        Ok(entity_value(self.find(0)?))
    }

    fn ent_valid(&mut self) -> Answer {
        Ok(LiveValue::Int(self.find(0)?.is_some().into()))
    }

    fn ent_remove(&mut self) -> Answer {
        let id = self.entity(0)?;
        if id.index <= u16::from(self.eng.max_clients()) {
            return Err(LiveError::value("the world and players cannot be removed"));
        }
        self.touched.all = true;
        let game = self.game.as_deref_mut();
        remove_entity(self.core, game, self.eng, id);
        Ok(LiveValue::None)
    }

    fn ent_spawn(&mut self) -> Answer {
        let id = self.entity(0)?;
        if id.index <= u16::from(self.eng.max_clients()) {
            return Err(LiveError::value(
                "this is for entities; a player is spawned with `respawn`",
            ));
        }
        self.touched.all = true;
        let memory = self.memory;
        let ok = self.with_hooks(|eng, hooks| entities::spawn(eng, hooks, memory, id));
        Ok(LiveValue::Int(ok.into()))
    }

    fn ent_key_value(&mut self) -> Answer {
        let (id, key, value) = (self.entity(0)?, self.text(1)?, self.text(2)?);
        self.touched.entity(id.index);
        entities::key_value(self.eng, self.memory, id, &key, &value);
        Ok(LiveValue::None)
    }

    fn ent_get(&mut self) -> Answer {
        let (id, var) = (self.entity(0)?, self.field(1)?);
        let memory = self.memory;
        let value = self.with_hooks(|eng, hooks| entities::get(eng, hooks, memory, id, var));
        Ok(match value {
            Value::Int(x) => LiveValue::Int(x.into()),
            Value::Byte(x) => LiveValue::Int(x.into()),
            Value::Float(x) => LiveValue::Float(x),
            Value::Vector(v) => vec3(v),
            Value::Text(text) => LiveValue::Text(text),
            Value::Edict(id) => entity_value(id.filter(|id| self.eng.ent(*id).is_some())),
            Value::Bytes(all) => {
                let ints = all.into_iter().map(|x| LiveValue::Int(x.into()));
                LiveValue::List(ints.collect())
            }
        })
    }

    fn ent_set(&mut self) -> Answer {
        let (id, var) = (self.entity(0)?, self.field(1)?);
        self.set(id, var)?;
        self.touched.entity(id.index);
        Ok(LiveValue::None)
    }

    fn ent_set_size(&mut self) -> Answer {
        let (id, mins, maxs) = (self.entity(0)?, self.vec3(1)?, self.vec3(2)?);
        self.eng.set_size(id, mins, maxs);
        self.touched.entity(id.index);
        let size = self.eng.ent(id).map(|v| (v.mins, v.maxs));
        match size == Some((mins, maxs)) {
            true => Ok(LiveValue::None),
            false => Err(LiveError::value("not a box: mins must be below maxs")),
        }
    }

    fn ents_by_class(&mut self) -> Answer {
        let class = self.text(0)?;
        let ids = self.eng.entity_ids().into_iter();
        let of_class = ids.filter(|id| self.is_class(*id, &class));
        Ok(LiveValue::List(
            of_class.map(|id| entity_value(Some(id))).collect(),
        ))
    }

    fn ents_in_sphere(&mut self) -> Answer {
        let (center, radius) = (self.vec3(0)?, self.float(1)?);
        let class = match self.arg(2) {
            LiveValue::None => None,
            _ => Some(self.text(2)?),
        };
        let ids = self.eng.entities_in_sphere(center, radius).into_iter();
        let wanted = ids.filter(|id| class.as_ref().is_none_or(|c| self.is_class(*id, c)));
        Ok(LiveValue::List(
            wanted.map(|id| entity_value(Some(id))).collect(),
        ))
    }

    fn trace_line(&mut self) -> Answer {
        self.trace(2, None)
    }

    fn trace_hull(&mut self) -> Answer {
        let hull = match self.int(2)? {
            0 => Hull::Point,
            1 => Hull::Standing,
            2 => Hull::Large,
            3 => Hull::Crouched,
            n => return Err(LiveError::value(format!("there is no hull {n}: 0 to 3"))),
        };
        self.trace(3, Some(hull))
    }

    /// `start`, `end`, and from `at` on what to pass through: 0 nothing, 1 players and all else
    /// that is no brush, 2 as a missile; an entity to leave out.
    fn trace(&mut self, at: usize, hull: Option<Hull>) -> Answer {
        let (start, end) = (self.vec3(0)?, self.vec3(1)?);
        let filter = match self.arg(at) {
            LiveValue::None | LiveValue::Int(0) => MoveFilter::Normal,
            LiveValue::Int(1) => MoveFilter::NoMonsters,
            LiveValue::Int(2) => MoveFilter::Missile,
            _ => return Err(LiveError::value("what to ignore is 0, 1 or 2")),
        };
        let skip = self.find(at + 1)?;
        let hit = match hull {
            None => self.eng.trace_line(start, end, filter, skip),
            Some(hull) => self.eng.trace_hull_ents(start, end, hull, filter, skip),
        };
        let t = hit.trace;
        Ok(LiveValue::List(vec![
            LiveValue::Float(t.fraction),
            vec3(t.end_pos),
            vec3(t.plane_normal),
            entity_value(hit.ent.filter(|_| t.fraction < 1.0 || t.start_solid)),
            LiveValue::Int(t.hitgroup.into()),
            LiveValue::Int(t.all_solid.into()),
            LiveValue::Int(t.start_solid.into()),
        ]))
    }

    fn set(&mut self, id: EdictId, var: Var) -> Result<(), LiveError> {
        let refuse = |why: &str| Err(LiveError::value(why));
        match var {
            Var::Model => {
                let name = self.model(2)?;
                if name.is_empty() {
                    if let Some(v) = self.eng.ent_mut(id) {
                        v.model.clear();
                        v.modelindex = 0;
                    }
                } else {
                    self.eng.set_model(id, &name);
                }
                return Ok(());
            }
            Var::Origin => {
                let origin = self.vec3(2)?;
                self.eng.set_origin(id, origin);
                return match self.eng.ent(id).is_some_and(|v| v.origin == origin) {
                    true => Ok(()),
                    false => refuse("this place is outside of the world"),
                };
            }
            Var::Viewmodel2 | Var::Weaponmodel2 => drop(self.model(2)?),
            // A number that is in no table ends the game of everybody who sees the entity.
            Var::Modelindex => return refuse("`modelindex` is only read; set `model`"),
            Var::ContainingEntity => return refuse("`containing_entity` is only read"),
            Var::Solid => {
                let brush = self.eng.ent(id).is_some_and(|v| v.model.starts_with('*'));
                match self.int(2)? {
                    0..=3 => {}
                    4 if brush => {}
                    4 => return refuse("only an entity with a brush model (`*1`) can be solid 4"),
                    n => return refuse(&format!("there is no `solid` {n}: 0 to 4")),
                }
            }
            Var::Movetype if !(0..=13).contains(&self.int(2)?) => {
                return refuse("`movetype` is 0 to 13");
            }
            _ => {}
        }
        let memory = self.memory;
        let old = self.with_hooks(|eng, hooks| entities::get(eng, hooks, memory, id, var));
        let mut value = self.like(&old)?;
        if let (Var::Flags, Value::Int(new), Value::Int(old)) = (var, &mut value, &old) {
            *new = allowed_flags(*old as u32, *new as u32) as i32;
        }
        self.with_hooks(|eng, hooks| entities::set(eng, hooks, memory, id, var, value));
        // `solid` and the boxes count from when the entity is put into the world again.
        if matches!(var, Var::Solid | Var::Mins | Var::Maxs) {
            self.eng.link_entity(id, false);
        }
        Ok(())
    }

    /// The new value of a field, which has to be of the same kind as the old one.
    fn like(&self, old: &Value) -> Result<Value, LiveError> {
        Ok(match old {
            Value::Int(_) => {
                let x = self.int(2)?;
                // Bits of an unsigned number are all right too.
                let bits = || u32::try_from(x).map(|x| x as i32);
                let value = i32::try_from(x).or_else(|_| bits());
                Value::Int(value.map_err(|_| LiveError::value(format!("{x} is too big")))?)
            }
            Value::Byte(_) => Value::Byte(byte(self.arg(2))?),
            Value::Float(_) => Value::Float(self.float(2)?),
            Value::Vector(_) => Value::Vector(self.vec3(2)?),
            Value::Text(_) => Value::Text(self.text(2)?),
            Value::Edict(_) => Value::Edict(match self.arg(2) {
                LiveValue::None => None,
                _ => Some(self.entity(2)?),
            }),
            Value::Bytes(old) => match self.arg(2) {
                LiveValue::List(all) if all.len() == old.len() => {
                    Value::Bytes(all.iter().map(byte).collect::<Result<_, _>>()?)
                }
                _ => {
                    let n = old.len();
                    return Err(LiveError::value(format!(
                        "this field is a list of {n} numbers"
                    )));
                }
            },
        })
    }

    fn field(&self, at: usize) -> Result<Var, LiveError> {
        let name = self.text(at)?;
        entities::field(&name)
            .ok_or_else(|| LiveError::value(format!("an entity has no field `{name}`")))
    }
}

fn byte(value: &LiveValue) -> Result<u8, LiveError> {
    let number = match value {
        LiveValue::Int(x) => u8::try_from(*x).ok(),
        _ => None,
    };
    number.ok_or_else(|| LiveError::value("this field is a number from 0 to 255"))
}
