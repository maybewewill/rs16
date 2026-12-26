//! `fakemeta.inc`: the models of entities, serial numbers and info strings.

use std::sync::Arc;

pub use cs_assets::mdl::StudioPoseData;
use cs_engine::{EdictId, EngineApi};
use glam::Vec3;

use crate::natives::{AmxxNativeDispatch, write_amx_vec3};
use crate::players::put;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// `STUDIO_LOOPING` of a sequence.
const LOOPING: i32 = 1;

fn fail<T>(text: &str) -> Result<T, AmxError> {
    Err(AmxError::Native(text.to_string()))
}

fn float(value: f32) -> i32 {
    value.to_bits() as i32
}

/// A sequence of a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sequence {
    pub number: i32,
    /// How much of the 256 steps of `frame` pass in a second.
    pub frame_rate: f32,
    pub loops: bool,
    /// How fast it is made to walk, in units a second.
    pub ground_speed: f32,
}

/// The model of an entity, if it is one with sequences.
pub fn model_of(eng: &EngineApi<'_>, id: EdictId) -> Option<Arc<StudioPoseData>> {
    eng.studio_model(eng.ent(id)?.modelindex)
}

/// The sequence of this name; big and small letters are the same.
pub fn sequence(model: &StudioPoseData, name: &str) -> Option<Sequence> {
    let mut all = model.sequences.iter();
    let at = all.position(|s| s.label.eq_ignore_ascii_case(name))?;
    let s = &model.sequences[at];
    // A sequence of one frame has no length to divide by: it does not move.
    let per_second = match s.numframes {
        ..=1 => 0.0,
        frames => s.fps / (frames - 1) as f32,
    };
    Some(Sequence {
        number: at as i32,
        frame_rate: 256.0 * per_second,
        loops: s.flags & LOOPING != 0,
        ground_speed: Vec3::from_array(s.linearmovement).length() * per_second,
    })
}

impl AmxxNativeDispatch<'_, '_> {
    fn model_of(&self, id: EdictId) -> Option<Arc<StudioPoseData>> {
        model_of(self.eng, id)
    }

    /// The info string a number from `EngFunc_GetInfoKeyBuffer` or `get_info_keybuffer` stands
    /// for: a client's, the server's (0) or the local one (-1).
    pub(crate) fn info_string(&self, buffer: i32) -> String {
        match (buffer, self.valid_slot(buffer)) {
            (_, Some(slot)) => self.eng.client_info(slot),
            (0, _) => self.eng.server_info_text(),
            (-1, _) => self.eng.local_info_text(),
            _ => String::new(),
        }
    }

    /// A number that is new for each entity that takes a place. A carried weapon has the one of
    /// its owner.
    fn serial(&self, vm: &PawnVm, p: i32) -> Res {
        if let Some((holder, _)) = self.held_weapon(vm.param(p, 1)?) {
            return Ok(holder.serial as i32);
        }
        Ok(self.entity(vm, p, 1)?.serial as i32)
    }

    fn lookup_sequence(&self, vm: &mut PawnVm, p: i32) -> Res {
        let id = self.entity(vm, p, 1)?;
        let Some(model) = self.model_of(id) else {
            return fail("Could not retrieve the model pointer from the entity provided.");
        };
        let name = vm.param_string(p, 2)?;
        let Some(s) = sequence(&model, &name) else {
            return Ok(-1);
        };
        let about = [float(s.frame_rate), s.loops.into(), float(s.ground_speed)];
        for (i, value) in (3..=vm.param_count(p)?).zip(about) {
            vm.write_cell(vm.param(p, i)?, value)?;
        }
        Ok(s.number)
    }

    fn set_controller(&mut self, vm: &PawnVm, p: i32) -> Res {
        let (id, value) = (self.entity(vm, p, 1)?, vm.param_f32(p, 3)?);
        let controller = vm.param(p, 2)?;
        if !(0..=3).contains(&controller) {
            return fail(&format!(
                "Invalid controller id passed. Expected 0 through 3, got {controller}."
            ));
        }
        match self.eng.set_bone_controller(id, controller as usize, value) {
            Some(now) => Ok(float(now)),
            None => fail("Could not find the model pointer for the entity."),
        }
    }

    fn model_box(&self, vm: &mut PawnVm, p: i32) -> Res {
        let id = self.entity(vm, p, 1)?;
        let Some(model) = self.model_of(id) else {
            return fail("Could not find the model pointer for the entity.");
        };
        let own = self.eng.ent(id).map_or(0, |v| v.sequence);
        let found = match vm.param_or(p, 4, -2)? {
            ..=-2 => model.movement_box(),
            asked => usize::try_from(asked)
                .ok()
                .and_then(|s| model.sequence_box(s))
                .or_else(|| model.sequence_box(usize::from(own))),
        };
        let Some((mins, maxs)) = found else {
            return Ok(0);
        };
        write_amx_vec3(vm, vm.param(p, 2)?, mins)?;
        write_amx_vec3(vm, vm.param(p, 3)?, maxs)?;
        Ok(1)
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("pev_serial", |d, vm, p| d.serial(vm, p)),
    ("copy_infokey_buffer", |d, vm, p| {
        let info = d.info_string(vm.param(p, 1)?);
        put(vm, p, 2, info.as_bytes())
    }),
    ("lookup_sequence", |d, vm, p| d.lookup_sequence(vm, p)),
    ("set_controller", |d, vm, p| d.set_controller(vm, p)),
    ("GetModelBoundingBox", |d, vm, p| d.model_box(vm, p)),
];
