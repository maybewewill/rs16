//! `vector.inc`, and the parts of `engine.inc` and `fun.inc` about space, key values, user
//! commands and impulses.

use cs_engine::MoveFilter;
use cs_engine::collision::Hull;
use cs_engine::consts::FL_GODMODE;
use glam::Vec3;

use crate::fakemeta::{find_entity_in_sphere, store_ent_trace, vec_to_angles};
use crate::natives::{AmxxHostState, AmxxNativeDispatch, read_amx_vec3, write_amx_vec3};
use crate::players::put;
use crate::plugins::Arg;
use crate::structs::{COMMAND_BY_ENGINE_NUMBER, command_member, read, write};
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// `register_impulse`.
#[derive(Debug, Clone)]
pub(crate) struct Impulse {
    pub id: i32,
    pub plugin: usize,
    pub impulse: i32,
    pub callback: String,
}

/// The pair `pfn_keyvalue` is asked about.
#[derive(Debug, Clone)]
pub(crate) struct MapKey {
    pub class: String,
    pub key: String,
    pub value: String,
}

fn fail<T>(text: String) -> Result<T, AmxError> {
    Err(AmxError::Native(text))
}

fn vector(vm: &PawnVm, p: i32, index: usize) -> Result<Vec3, AmxError> {
    read_amx_vec3(vm, vm.param(p, index)?)
}

impl AmxxNativeDispatch<'_, '_> {
    pub(crate) fn entity(
        &self,
        vm: &PawnVm,
        p: i32,
        index: usize,
    ) -> Result<cs_engine::EdictId, AmxError> {
        let ent = vm.param(p, index)?;
        match self.resolve_edict(ent) {
            Some(id) => Ok(id),
            None => fail(format!("Invalid entity {ent}")),
        }
    }

    /// The player whose number is argument `index`; `None` for 0, which means everybody.
    fn player_or_all(&self, vm: &PawnVm, p: i32, index: usize) -> Result<Option<u8>, AmxError> {
        match vm.param_or(p, index, 0)? {
            0 => Ok(None),
            _ => self.player(vm, p, index).map(Some),
        }
    }

    /// `radius_damage`: four spheres one inside the other. The health goes down directly, the
    /// armour does not help and nobody gets the kill.
    fn radius_damage(&mut self, vm: &PawnVm, p: i32) -> Res {
        let origin = vector(vm, p, 1)?;
        let (damage, radius) = (vm.param(p, 2)?, vm.param(p, 3)?);
        for (times, least, share) in [(5, 10, 1), (4, 25, 2), (3, 50, 3), (2, 0, 0)] {
            let reach = radius.saturating_mul(times) as f32;
            let mut at = 0;
            loop {
                at = find_entity_in_sphere(self.eng, at, origin, reach);
                if at <= 0 {
                    break;
                }
                let Some(slot) = self.valid_slot(at) else {
                    continue;
                };
                let Some(v) = self.eng.ent(self.eng.client_edict(slot)) else {
                    continue;
                };
                if v.flags & FL_GODMODE != 0 || v.health <= 0.0 {
                    continue;
                }
                let most = u64::from(damage.saturating_mul(share).unsigned_abs());
                let extra = self.state.next_rng_u64() % (most + 1);
                let left = v.health - (least as f32 + extra as f32);
                if times == 2 || left < 1.0 {
                    self.hooks.set_user_health(slot, self.eng, 0.0);
                } else {
                    self.hooks.set_pev_health(slot, self.eng, left);
                }
            }
        }
        Ok(1)
    }

    /// `trace_forward`: 73 lines one above the other find the nearest thing ahead and how high
    /// it goes.
    fn trace_forward(&self, vm: &mut PawnVm, p: i32) -> Res {
        let (start, angles) = (vector(vm, p, 1)?, vector(vm, p, 2)?);
        let give = match vm.param_f32(p, 3)? {
            g if g < 0.0 => 20.0,
            g => g,
        };
        let pass = match vm.param(p, 4)? {
            i32::MIN..=0 => None,
            _ => Some(self.entity(vm, p, 4)?),
        };
        let (ahead, ..) = cs_pm::pm::math::angle_vectors(angles);
        let (mut near, mut low, mut high) = (999_999.9_f32, 0, 0);
        let mut met = Vec3::ZERO;
        for up in -36..=36 {
            let z = start.z + up as f32;
            let from = start.with_z(z);
            // The end is a place of the map, as in the original, not one ahead of `start`.
            let to = Vec3::new(ahead.x * 4000.0, ahead.y * 4000.0, z);
            let end = self.eng.trace_line_fmove(from, to, 0, pass).trace.end_pos;
            let far = (end - from).length();
            if (far - near).abs() < give {
                high = up;
            } else if far < near {
                (near, low, high, met) = (far, up, up, end);
            }
        }
        let answers = [met.x, met.y, near, (low + 36) as f32, (high + 36) as f32];
        for (i, value) in answers.into_iter().enumerate() {
            vm.write_cell(vm.param(p, 5 + i)?, value.to_bits() as i32)?;
        }
        Ok(1)
    }

    /// The entity the last trace met; -1 without one.
    fn global_edict(&self, vm: &PawnVm, p: i32) -> Res {
        match vm.param(p, 1)? {
            // `GL_trace_ent`.
            0 => Ok(self.state.fakemeta.trace_ref(0).p_hit),
            other => fail(format!("Undefined global_edict index {other}")),
        }
    }

    fn impulse_handlers(&self, impulse: i32) -> Vec<(usize, String)> {
        let list = self.state.impulses.iter().filter(|i| i.impulse == impulse);
        list.map(|i| (i.plugin, i.callback.clone())).collect()
    }

    /// The part of `pfnCmdStart` that belongs to the engine module: `register_impulse`,
    /// `client_impulse` and `client_cmdStart`.
    pub(crate) fn engine_command(&mut self, vm: &mut PawnVm, id: i32) -> bool {
        let command = self.state.fakemeta.structs.command.as_ref();
        let impulse = command.map_or(0, |c| i32::from(c.impulse));
        let mut nullify = false;
        if impulse != 0 {
            for (plugin, callback) in self.impulse_handlers(impulse) {
                let mut args = [Arg::Cell(id), Arg::Cell(impulse)];
                nullify |= self
                    .call_public(vm, plugin, &callback, &mut args)
                    .unwrap_or(0)
                    != 0;
            }
            for plugin in 0..self.peers.len() {
                let args = [id, impulse];
                let res = self.call_with_cells(vm, plugin, "client_impulse", &args);
                nullify |= res.unwrap_or(0) != 0;
            }
        }
        if let Some(c) = self
            .state
            .fakemeta
            .structs
            .command
            .as_mut()
            .filter(|_| nullify)
        {
            c.impulse = 0;
        }
        let mut stop = false;
        for plugin in 0..self.peers.len() {
            let res = self.call_with_cells(vm, plugin, "client_cmdStart", &[id]);
            stop |= res.unwrap_or(0) != 0;
        }
        stop
    }
}

fn usercmd(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, set: bool) -> Res {
    let number = vm.param(p, 1)?;
    let Some(command) = s.fakemeta.structs.command.as_mut() else {
        return Ok(0);
    };
    let known = COMMAND_BY_ENGINE_NUMBER.iter().find(|(n, _)| *n == number);
    let Some(member) = known.and_then(|&(_, member)| command_member(command, member)) else {
        return Ok(0);
    };
    if set {
        write(vm, p, 2, member)
    } else {
        read(vm, p, 2, member)
    }
}

pub(crate) const STATE_NATIVES: &[(&str, StateFn)] = &[
    ("vector_length", |_, vm, p| {
        Ok(vector(vm, p, 1)?.length().to_bits() as i32)
    }),
    ("vector_distance", |_, vm, p| {
        Ok((vector(vm, p, 1)? - vector(vm, p, 2)?).length().to_bits() as i32)
    }),
    ("vector_to_angle", |_, vm, p| {
        let angles = vec_to_angles(vector(vm, p, 1)?);
        write_amx_vec3(vm, vm.param(p, 2)?, angles)?;
        Ok(1)
    }),
    ("angle_vector", |_, vm, p| {
        let (forward, right, up) = cs_pm::pm::math::angle_vectors(vector(vm, p, 1)?);
        let v = match vm.param(p, 2)? {
            1 => forward,
            2 => right,
            3 => up,
            _ => Vec3::ZERO,
        };
        write_amx_vec3(vm, vm.param(p, 3)?, v)?;
        Ok(1)
    }),
    ("copy_keyvalue", |s, vm, p| {
        let Some(pair) = &s.map_key else {
            return Ok(0);
        };
        put(vm, p, 1, pair.class.as_bytes())?;
        put(vm, p, 3, pair.key.as_bytes())?;
        put(vm, p, 5, pair.value.as_bytes())?;
        Ok(1)
    }),
    ("get_usercmd", |s, vm, p| usercmd(s, vm, p, false)),
    ("set_usercmd", |s, vm, p| usercmd(s, vm, p, true)),
    ("unregister_impulse", |s, vm, p| {
        let id = vm.param(p, 1)?;
        let before = s.impulses.len();
        s.impulses.retain(|i| i.id != id);
        Ok(i32::from(s.impulses.len() < before))
    }),
    ("eng_get_string", |s, vm, p| {
        let text = s
            .fakemeta
            .string_from_index(vm.param(p, 1)?)
            .unwrap_or("")
            .to_string();
        put(vm, p, 2, text.as_bytes())
    }),
];

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("velocity_by_aim", |d, vm, p| {
        let id = d.entity(vm, p, 1)?;
        let angles = d.eng.ent(id).map_or(Vec3::ZERO, |v| v.v_angle);
        let (forward, ..) = cs_pm::pm::math::angle_vectors(angles);
        write_amx_vec3(vm, vm.param(p, 3)?, forward * vm.param(p, 2)? as f32)?;
        Ok(1)
    }),
    ("radius_damage", |d, vm, p| d.radius_damage(vm, p)),
    ("trace_forward", |d, vm, p| d.trace_forward(vm, p)),
    ("get_global_edict", |d, vm, p| {
        Ok(d.global_edict(vm, p)?.max(0))
    }),
    ("get_global_edict2", |d, vm, p| d.global_edict(vm, p)),
    ("get_info_keybuffer", |d, vm, p| {
        let of = match vm.param(p, 1)? {
            of @ (-1 | 0) => of,
            of if of <= i32::from(d.eng.max_clients()) => i32::from(d.player(vm, p, 1)?) + 1,
            of => return fail(format!("Invalid entity {of}")),
        };
        let text = d.info_string(of);
        put(vm, p, 2, text.as_bytes())
    }),
    ("get_speak", |d, vm, p| {
        Ok(d.eng.speak_flags(d.player(vm, p, 1)?))
    }),
    ("set_speak", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        d.eng.set_speak_flags(slot, vm.param(p, 2)?);
        Ok(1)
    }),
    ("get_user_hitzones", |d, vm, p| {
        let (attacker, target) = (d.player(vm, p, 1)?, d.player(vm, p, 2)?);
        Ok(d.eng.hit_zones(attacker, target).into())
    }),
    ("set_user_hitzones", |d, vm, p| {
        let (attacker, target) = (d.player_or_all(vm, p, 1)?, d.player_or_all(vm, p, 2)?);
        // There are eight parts; the other bits mean nothing.
        let zones = vm.param_or(p, 3, 255)? as u8;
        d.eng.set_hit_zones(attacker, target, zones);
        Ok(1)
    }),
    ("get_client_listen", |d, vm, p| {
        let (receiver, sender) = (d.player(vm, p, 1)?, d.player(vm, p, 2)?);
        Ok(i32::from(
            d.eng.voice_get_client_listening(receiver, sender),
        ))
    }),
    ("set_client_listen", |d, vm, p| {
        let (receiver, sender) = (d.player(vm, p, 1)?, d.player(vm, p, 2)?);
        let listen = vm.param(p, 3)? != 0;
        Ok(i32::from(
            d.eng.voice_set_client_listening(receiver, sender, listen),
        ))
    }),
    ("register_impulse", |d, vm, p| {
        let callback = vm.param_string(p, 2)?;
        if vm.find_public(&callback).is_none() {
            return fail(format!("Function {callback} was not found"));
        }
        let id = d.state.impulses.last().map_or(1, |i| i.id + 1);
        let (plugin, impulse) = (d.plugin_idx, vm.param(p, 1)?);
        d.state.impulses.push(Impulse {
            id,
            plugin,
            impulse,
            callback,
        });
        Ok(id)
    }),
    ("entity_intersects", |d, vm, p| {
        let (a, b) = (d.entity(vm, p, 1)?, d.entity(vm, p, 2)?);
        let (Some(a), Some(b)) = (d.eng.ent(a), d.eng.ent(b)) else {
            return Ok(0);
        };
        let meet = a.absmin.cmple(b.absmax).all() && b.absmin.cmple(a.absmax).all();
        Ok(i32::from(meet))
    }),
    ("is_in_viewcone", |d, vm, p| {
        let id = d.entity(vm, p, 1)?;
        let point = vector(vm, p, 2)?;
        let solid = vm.param_or(p, 3, 0)? != 0;
        let Some(v) = d.eng.ent(id) else {
            return Ok(0);
        };
        let (mut forward, ..) = cs_pm::pm::math::angle_vectors(v.v_angle);
        let mut to = point - (v.origin + v.view_ofs);
        if !solid {
            (forward.z, to.z) = (0.0, 0.0);
        }
        let inside = to.normalize_or_zero().dot(forward) >= (v.fov.to_radians() / 2.0).cos();
        Ok(i32::from(inside))
    }),
    ("trace_hull", |d, vm, p| {
        let start = vector(vm, p, 1)?;
        let hull = match vm.param(p, 2)? {
            1 => Hull::Standing,
            2 => Hull::Large,
            3 => Hull::Crouched,
            _ => Hull::Point,
        };
        let pass = d.resolve_edict(vm.param_or(p, 3, 0)?);
        let (filter, _) = MoveFilter::from_fmove(vm.param_or(p, 4, 0)?);
        let given = if vm.param_count(p)? >= 5 {
            vm.param(p, 5)?
        } else {
            0
        };
        let null = given == 0 || vm.find_pubvar("NULL_VECTOR") == Some(given);
        let end = if null {
            start
        } else {
            read_amx_vec3(vm, given)?
        };
        let hit = d.eng.trace_hull_ents(start, end, hull, filter, pass);
        store_ent_trace(&mut d.state.fakemeta.global_tr, &hit);
        let tr = &d.state.fakemeta.global_tr;
        Ok(i32::from(tr.start_solid) | i32::from(tr.all_solid) << 1 | i32::from(tr.in_open) << 2)
    }),
    ("DispatchKeyValue", |d, vm, p| {
        if vm.param_count(p)? == 3 {
            let ent = vm.arg(p, 1)?;
            let Some(id) = d.resolve_edict(ent) else {
                return fail(format!("Invalid entity {ent}"));
            };
            d.key_value(id, &vm.param_string(p, 2)?, &vm.param_string(p, 3)?);
            return Ok(1);
        }
        let (key, value) = (vm.param_string(p, 1)?, vm.param_string(p, 2)?);
        if let Some(pair) = &mut d.state.map_key {
            (pair.key, pair.value) = (key, value);
            return Ok(1);
        }
        fail(
            "DispatchKeyValue() with two arguments can only be used inside of pfn_keyvalue()"
                .into(),
        )
    }),
    ("get_keyvalue", |d, vm, p| {
        let ent = vm.param(p, 1)?;
        let Some(slot) = d.valid_slot(ent) else {
            return put(vm, p, 3, b"");
        };
        let key = vm.param_string(p, 2)?;
        let value = d.eng.client_key(slot, &key).unwrap_or("").to_string();
        put(vm, p, 3, value.as_bytes())
    }),
    ("get_grenade_id", |d, vm, p| {
        let owner = d.entity(vm, p, 1)?;
        let after = vm.param_or(p, 4, 0)?;
        let mut ids = d.eng.entity_ids();
        ids.sort_by_key(|id| id.index);
        let found = ids
            .into_iter()
            .filter(|id| i32::from(id.index) > after)
            .find_map(|id| {
                let v = d.eng.ent(id)?;
                let own = v.owner == Some(owner) && v.classname == "grenade";
                own.then(|| (id.index, v.model.clone()))
            });
        let Some((index, model)) = found else {
            return Ok(0);
        };
        put(vm, p, 2, model.as_bytes())?;
        Ok(i32::from(index))
    }),
    ("playback_event", |d, vm, p| {
        let event = vm.param(p, 3)?;
        let Ok(index) = u16::try_from(event) else {
            return fail(format!("Invalid event index {event}"));
        };
        let invoker = d.resolve_edict(vm.param(p, 2)?);
        let float = |i| vm.param_f32(p, i);
        d.eng.playback_event(
            vm.param(p, 1)?,
            invoker,
            index,
            float(4)?,
            vector(vm, p, 5)?,
            vector(vm, p, 6)?,
            float(7)?,
            float(8)?,
            vm.param(p, 9)?,
            vm.param(p, 10)?,
            vm.param(p, 11)? != 0,
            vm.param(p, 12)? != 0,
        );
        Ok(1)
    }),
];
