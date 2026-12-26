//! `set_view` of `engine.inc`: a player looks at itself from a camera behind, beside or above it.

use cs_engine::{EdictId, EngineApi, MoveFilter};
use cs_pm::pm::math::angle_vectors;
use glam::Vec3;

use crate::natives::AmxxHostState;
use crate::table::NativeFn;
use crate::vm::AmxError;

/// The camera needs a model, or no client is told of it; the plugin precaches this one.
const MODEL: &str = "models/rpgrocket.mdl";

const MOVETYPE_NOCLIP: u8 = 8;
const RENDER_TRANS_COLOR: u8 = 1;

#[derive(Debug, Clone, Copy)]
enum Mode {
    Behind,
    UpLeft,
    TopDown,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Camera {
    entity: EdictId,
    mode: Mode,
}

/// Puts the camera of a player where its view is now.
pub(crate) fn follow(state: &mut AmxxHostState, eng: &mut EngineApi<'_>, slot: u8) {
    let Some(camera) = state.cameras[usize::from(slot)] else {
        return;
    };
    let me = eng.client_edict(slot);
    let Some(v) = eng.ent(me) else {
        return;
    };
    let (eyes, view) = (v.origin + v.view_ofs, v.v_angle);
    let (forward, right, up) = angle_vectors(view);
    let (to, filter) = match camera.mode {
        Mode::Behind => (eyes - forward * 128.0, MoveFilter::NoMonsters),
        Mode::UpLeft => (
            eyes - (forward * 32.0 - (right * 15.0 + up * 15.0)),
            MoveFilter::NoMonsters,
        ),
        Mode::TopDown => (eyes + Vec3::Z * 2048.0, MoveFilter::Normal),
    };
    let mut at = eng.trace_line(eyes, to, filter, Some(me)).trace.end_pos;
    let mut angles = view;
    if matches!(camera.mode, Mode::TopDown) {
        at.z -= 40.0;
        angles = Vec3::new(90.0, view.y, 0.0);
    }
    eng.set_origin(camera.entity, at);
    if let Some(c) = eng.ent_mut(camera.entity) {
        c.angles = angles;
    }
    // The game sets the view back to the player when it spawns.
    if eng.view_entity(slot) != Some(camera.entity) {
        eng.set_view(me, camera.entity);
    }
}

pub(crate) fn remove(state: &mut AmxxHostState, eng: &mut EngineApi<'_>, slot: u8) {
    if let Some(camera) = state.cameras[usize::from(slot)].take() {
        eng.remove_entity(camera.entity);
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[("set_view", |d, vm, p| {
    let id = vm.param(p, 1)?;
    let Some(slot) = d.connected_slot(id) else {
        return Err(AmxError::Native(format!("Invalid player {id}")));
    };
    let mode = match vm.param(p, 2)? {
        0 => None,
        1 => Some(Mode::Behind),
        2 => Some(Mode::UpLeft),
        3 => Some(Mode::TopDown),
        _ => return Ok(1),
    };
    let me = d.eng.client_edict(slot);
    let Some(mode) = mode else {
        d.eng.set_view(me, me);
        remove(d.state, d.eng, slot);
        return Ok(1);
    };
    let place = usize::from(slot);
    if let Some(camera) = &mut d.state.cameras[place]
        && d.eng.ent(camera.entity).is_some()
    {
        camera.mode = mode;
        return Ok(1);
    }
    if d.eng.model_index(MODEL).is_none() {
        return Err(AmxError::Native(format!(
            "set_view needs \"{MODEL}\": precache it in plugin_precache()"
        )));
    }
    let Some(entity) = d.eng.create_entity("info_target") else {
        return Ok(0);
    };
    d.eng.keep_out_of_past(entity);
    d.eng.set_model(entity, MODEL);
    if let Some(v) = d.eng.ent_mut(entity) {
        v.classname = "VexdCam".to_string();
        v.movetype = MOVETYPE_NOCLIP;
        v.owner = Some(me);
        v.rendermode = RENDER_TRANS_COLOR;
        v.renderamt = 0;
    }
    d.eng.set_view(me, entity);
    d.state.cameras[place] = Some(Camera { entity, mode });
    Ok(1)
})];
