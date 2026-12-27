//! What the game does with entities, set off by a plugin: hurt, use, touch, think, walk, play a
//! sequence. And what an entity sees.

use cs_amxx::models::StudioPoseData;
use cs_amxx::{entities, models};
use cs_engine::{MoveFilter, WalkMoveMode};
use cs_game::entity::UseType;

use super::entities::vec3;
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("ent_damage", Permission::Entities, Live, |c| c.ent_damage()),
    ("radius_damage", Permission::Entities, Live, |c| {
        c.radius_damage()
    }),
    ("ent_use", Permission::Entities, Live, |c| c.ent_use()),
    ("ent_touch", Permission::Entities, Live, |c| c.ent_touch()),
    ("ent_think", Permission::Entities, Live, |c| c.ent_think()),
    ("ent_drop", Permission::Entities, Live, |c| c.ent_drop()),
    ("ent_walk", Permission::Entities, Live, |c| c.ent_walk()),
    ("ent_sequence", Permission::Entities, Live, |c| {
        c.ent_sequence()
    }),
    ("ent_play", Permission::Entities, Live, |c| c.ent_play()),
    ("ent_controller", Permission::Entities, Live, |c| {
        c.ent_controller()
    }),
    ("ent_model_box", Permission::Entities, Live, |c| {
        c.ent_model_box()
    }),
    ("ent_in_cone", Permission::Entities, Live, |c| {
        c.ent_in_cone()
    }),
    ("ent_can_see", Permission::Entities, Live, |c| {
        c.ent_can_see()
    }),
];

impl<'e> Call<'_, 'e> {
    /// An entity that is neither the world nor a player.
    fn thing(&self, at: usize) -> Result<EdictId, LiveError> {
        let id = self.entity(at)?;
        if id.index <= u16::from(self.eng.max_clients()) {
            return Err(LiveError::value(
                "this is for entities, not for players or the world",
            ));
        }
        Ok(id)
    }

    fn maybe(&self, at: usize) -> Result<Option<EdictId>, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(None),
            _ => self.entity(at).map(Some),
        }
    }

    /// To let the game do something, which may change any entity.
    fn game(&mut self) -> Result<(&mut GameState, &mut EngineApi<'e>), LiveError> {
        self.in_reach()?;
        self.touched.all = true;
        match self.game.as_deref_mut() {
            Some(game) => Ok((game, self.eng)),
            None => Err(LiveError::Now("the game does not run yet".into())),
        }
    }

    /// Damage and its kind, a sum of `DMG_` numbers.
    fn harm(&self, damage: usize, bits: usize, usual: u32) -> Result<(f32, u32), LiveError> {
        let amount = self.float(damage)?;
        if amount < 0.0 {
            return Err(self.wrong(damage, "0 or more"));
        }
        let kind = match self.arg(bits) {
            LiveValue::None => usual,
            _ => {
                u32::try_from(self.int(bits)?).map_err(|_| self.wrong(bits, "a kind of damage"))?
            }
        };
        Ok((amount, kind))
    }

    /// `ent_damage(entity, damage, attacker, inflictor, bits)`: whether it was hurt.
    fn ent_damage(&mut self) -> Answer {
        let id = self.entity(0)?;
        let (damage, bits) = self.harm(1, 4, 0)?;
        let attacker = self.maybe(2)?;
        let inflictor = self.maybe(3)?.or(attacker);
        let (game, eng) = self.game()?;
        let hurt = cs_hooks::damage_entity(game, eng, id, inflictor, attacker, damage, bits);
        Ok(hurt.into())
    }

    /// `radius_damage(origin, damage, radius, attacker, inflictor, bits)`.
    fn radius_damage(&mut self) -> Answer {
        const DMG_BLAST: u32 = 1 << 6;
        let (origin, radius) = (self.vec3(0)?, self.float(2)?);
        if radius <= 0.0 {
            return Err(self.wrong(2, "more than 0"));
        }
        let (damage, bits) = self.harm(1, 5, DMG_BLAST)?;
        let attacker = self.maybe(3)?;
        let inflictor = self.maybe(4)?.or(attacker);
        let (game, eng) = self.game()?;
        cs_hooks::radius_damage(game, eng, origin, inflictor, attacker, damage, radius, bits);
        Ok(LiveValue::None)
    }

    /// `ent_use(entity, by, how, value)`.
    fn ent_use(&mut self) -> Answer {
        let (id, by) = (self.thing(0)?, self.maybe(1)?);
        let how = match self.arg(2) {
            LiveValue::None => UseType::Toggle,
            _ => match self.int(2)? {
                0 => UseType::Off,
                1 => UseType::On,
                2 => UseType::Set,
                3 => UseType::Toggle,
                n => return Err(LiveError::value(format!("there is no use {n}: 0 to 3"))),
            },
        };
        let value = match self.arg(3) {
            LiveValue::None => 0.0,
            _ => self.float(3)?,
        };
        let (game, eng) = self.game()?;
        cs_hooks::use_entity(game, eng, id, by, how, value);
        Ok(LiveValue::None)
    }

    /// `ent_touch(entity, other)`.
    fn ent_touch(&mut self) -> Answer {
        let (id, other) = (self.thing(0)?, self.entity(1)?);
        self.touched.all = true;
        self.with_hooks(|eng, hooks| entities::touch(eng, hooks, id, other));
        Ok(LiveValue::None)
    }

    fn ent_think(&mut self) -> Answer {
        let id = self.thing(0)?;
        self.touched.all = true;
        self.with_hooks(|eng, hooks| hooks.entity_think(id, eng));
        Ok(LiveValue::None)
    }

    /// Whether there was a floor within 256 units below.
    fn ent_drop(&mut self) -> Answer {
        let id = self.entity(0)?;
        self.touched.entity(id.index);
        Ok((self.eng.drop_to_floor(id) == 1).into())
    }

    /// `ent_walk(entity, yaw, distance)`: whether there was room.
    fn ent_walk(&mut self) -> Answer {
        let (id, yaw, distance) = (self.thing(0)?, self.float(1)?, self.float(2)?);
        self.touched.all = true;
        let moved = self.eng.walk_move(id, yaw, distance, WalkMoveMode::Normal);
        Ok(moved.into())
    }

    fn model_with_sequences(&self, id: EdictId) -> Result<Arc<StudioPoseData>, LiveError> {
        models::model_of(self.eng, id)
            .ok_or_else(|| LiveError::value("the entity has no model with sequences"))
    }

    /// `ent_sequence(entity, name)`: number, steps of the frame in a second, whether it loops,
    /// speed over the ground.
    fn ent_sequence(&mut self) -> Answer {
        let (id, name) = (self.entity(0)?, self.text(1)?);
        let model = self.model_with_sequences(id)?;
        Ok(
            models::sequence(&model, &name).map_or(LiveValue::None, |s| {
                LiveValue::List(vec![
                    LiveValue::Int(s.number.into()),
                    LiveValue::Float(s.frame_rate),
                    s.loops.into(),
                    LiveValue::Float(s.ground_speed),
                ])
            }),
        )
    }

    /// `ent_play(entity, sequence, speed)`: from its first frame.
    fn ent_play(&mut self) -> Answer {
        let id = self.entity(0)?;
        let model = self.model_with_sequences(id)?;
        let number = match self.arg(1) {
            LiveValue::Text(name) => {
                models::sequence(&model, name)
                    .ok_or_else(|| LiveError::value(format!("the model has no sequence `{name}`")))?
                    .number
            }
            _ => {
                let (n, count) = (self.int(1)?, model.sequences.len());
                let there = usize::try_from(n).is_ok_and(|n| n < count);
                if !there {
                    let why = format!("the model has {count} sequences and no {n}");
                    return Err(LiveError::value(why));
                }
                n as i32
            }
        };
        let speed = match self.arg(2) {
            LiveValue::None => 1.0,
            _ => self.float(2)?,
        };
        let now = self.eng.time() as f32;
        self.touched.entity(id.index);
        if let Some(v) = self.eng.ent_mut(id) {
            (v.sequence, v.frame) = (number as u16, 0.0);
            (v.framerate, v.animtime) = (speed, now);
        }
        Ok(LiveValue::None)
    }

    /// `ent_controller(entity, controller, value)`: turns a part of the model, and says where it
    /// is now.
    fn ent_controller(&mut self) -> Answer {
        let (id, value) = (self.entity(0)?, self.float(2)?);
        let controller = match self.int(1)? {
            n @ 0..=3 => n as usize,
            n => {
                let why = format!("there is no controller {n}: 0 to 3");
                return Err(LiveError::value(why));
            }
        };
        self.model_with_sequences(id)?;
        self.touched.entity(id.index);
        let now = self.eng.set_bone_controller(id, controller, value);
        Ok(now.map_or(LiveValue::None, LiveValue::Float))
    }

    /// `ent_model_box(entity, sequence)`: the box around one sequence, or the one of the whole
    /// model.
    fn ent_model_box(&mut self) -> Answer {
        let id = self.entity(0)?;
        let model = self.model_with_sequences(id)?;
        let found = match self.arg(1) {
            LiveValue::None => model.movement_box(),
            _ => usize::try_from(self.int(1)?)
                .ok()
                .and_then(|n| model.sequence_box(n)),
        };
        Ok(found.map_or(LiveValue::None, |(mins, maxs)| {
            LiveValue::List(vec![vec3(mins), vec3(maxs)])
        }))
    }

    /// `ent_in_cone(entity, point, height)`.
    fn ent_in_cone(&mut self) -> Answer {
        let (id, point) = (self.entity(0)?, self.vec3(1)?);
        let height = !matches!(self.arg(2), LiveValue::None | LiveValue::Int(0));
        let v = self.eng.ent(id);
        Ok(v.is_some_and(|v| entities::in_view_cone(v, point, height))
            .into())
    }

    /// `ent_can_see(entity, other)`: whether no wall is between its eyes and the eyes or the
    /// middle of the other. Where it looks does not matter.
    fn ent_can_see(&mut self) -> Answer {
        let (id, other) = (self.entity(0)?, self.entity(1)?);
        // The place of a player who has left is still there.
        let gone = [id, other].into_iter().any(|id| {
            let slot = u8::try_from(i32::from(id.index) - 1).ok();
            let slot = slot.filter(|s| *s < self.eng.max_clients());
            slot.is_some_and(|s| !self.eng.is_client_active(s))
        });
        let (Some(a), Some(b)) = (self.eng.ent(id), self.eng.ent(other)) else {
            return Ok(false.into());
        };
        if gone {
            return Ok(false.into());
        }
        let from = a.origin + a.view_ofs;
        let middle = (b.absmin + b.absmax) * 0.5;
        let eyes = (b.view_ofs != Vec3::ZERO).then(|| b.origin + b.view_ofs);
        let seen = [eyes.unwrap_or(middle), middle].into_iter().any(|to| {
            let hit = self
                .eng
                .trace_line(from, to, MoveFilter::NoMonsters, Some(id));
            !hit.trace.start_solid && (hit.trace.fraction == 1.0 || hit.ent == Some(other))
        });
        Ok(seen.into())
    }
}
