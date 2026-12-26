//! A player looks through something else than its own eyes: an entity, or a camera behind, beside or
//! above it (`attach_view` and `set_view` of `engine.inc`).

use cs_engine::{EdictId, EngineApi, MoveFilter};
use cs_pm::pm::math::angle_vectors;
use glam::Vec3;

use crate::table::NativeFn;
use crate::vm::AmxError;

/// The camera needs a model, or no client is told of it; the plugin precaches this one.
const MODEL: &str = "models/rpgrocket.mdl";

const MOVETYPE_NOCLIP: u8 = 8;
const RENDER_TRANS_COLOR: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Behind,
    UpLeft,
    TopDown,
}

#[derive(Debug, Clone, Copy)]
struct Camera {
    entity: EdictId,
    /// `None`: an entity of the plugin, which stays where it is.
    mode: Option<Mode>,
}

/// What each player looks through, by slot.
#[derive(Debug, Default)]
pub struct Cameras([Option<Camera>; 32]);

impl Cameras {
    /// Looks through a camera of its own, for which any precached model will do: nobody sees it.
    /// `false` if there is no room for one more entity.
    pub fn look(&mut self, eng: &mut EngineApi<'_>, slot: u8, mode: Mode, model: &str) -> bool {
        if let Some(camera) = &mut self.0[usize::from(slot)]
            && camera.mode.is_some()
            && eng.ent(camera.entity).is_some()
        {
            camera.mode = Some(mode);
            return true;
        }
        let me = eng.client_edict(slot);
        let Some(entity) = eng.create_entity("info_target") else {
            return false;
        };
        eng.keep_out_of_past(entity);
        eng.set_model(entity, model);
        if let Some(v) = eng.ent_mut(entity) {
            v.classname = "VexdCam".to_string();
            v.movetype = MOVETYPE_NOCLIP;
            v.owner = Some(me);
            v.rendermode = RENDER_TRANS_COLOR;
            v.renderamt = 0;
        }
        self.show(eng, slot, entity, Some(mode));
        true
    }

    /// Looks through an entity, until [`end`](Self::end) or until it is gone.
    pub fn attach(&mut self, eng: &mut EngineApi<'_>, slot: u8, entity: EdictId) {
        self.drop_camera(eng, slot);
        self.show(eng, slot, entity, None);
    }

    fn show(&mut self, eng: &mut EngineApi<'_>, slot: u8, entity: EdictId, mode: Option<Mode>) {
        eng.set_view(eng.client_edict(slot), entity);
        self.0[usize::from(slot)] = Some(Camera { entity, mode });
    }

    /// Looks through its own eyes again.
    pub fn end(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        let me = eng.client_edict(slot);
        eng.set_view(me, me);
        self.drop_camera(eng, slot);
    }

    /// The player is gone, or looks through something else now.
    pub fn drop_camera(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        let camera = self.0[usize::from(slot)].take();
        if let Some(camera) = camera.filter(|c| c.mode.is_some()) {
            eng.remove_entity(camera.entity);
        }
    }

    /// The camera of the player, if it has one.
    pub fn mode(&self, slot: u8) -> Option<Mode> {
        self.0[usize::from(slot)]?.mode
    }

    /// Puts the camera of a player where its view is now.
    pub fn follow(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        let Some(camera) = self.0[usize::from(slot)] else {
            return;
        };
        let me = eng.client_edict(slot);
        if eng.ent(camera.entity).is_none() {
            self.0[usize::from(slot)] = None;
            eng.set_view(me, me);
            return;
        }
        if let Some(mode) = camera.mode {
            place(eng, me, camera.entity, mode);
        }
        // The game sets the view back to the player when it spawns.
        if eng.view_entity(slot) != Some(camera.entity) {
            eng.set_view(me, camera.entity);
        }
    }
}

fn place(eng: &mut EngineApi<'_>, me: EdictId, camera: EdictId, mode: Mode) {
    let Some(v) = eng.ent(me) else {
        return;
    };
    let (eyes, view) = (v.origin + v.view_ofs, v.v_angle);
    let (forward, right, up) = angle_vectors(view);
    let (to, filter) = match mode {
        Mode::Behind => (eyes - forward * 128.0, MoveFilter::NoMonsters),
        Mode::UpLeft => (
            eyes - (forward * 32.0 - (right * 15.0 + up * 15.0)),
            MoveFilter::NoMonsters,
        ),
        Mode::TopDown => (eyes + Vec3::Z * 2048.0, MoveFilter::Normal),
    };
    let mut at = eng.trace_line(eyes, to, filter, Some(me)).trace.end_pos;
    let mut angles = view;
    if mode == Mode::TopDown {
        at.z -= 40.0;
        angles = Vec3::new(90.0, view.y, 0.0);
    }
    eng.set_origin(camera, at);
    if let Some(c) = eng.ent_mut(camera) {
        c.angles = angles;
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[("set_view", |d, vm, p| {
    let id = vm.param(p, 1)?;
    let Some(slot) = d.connected_slot(id) else {
        return Err(AmxError::Native(format!("Invalid player {id}")));
    };
    let mode = match vm.param(p, 2)? {
        0 => {
            d.state.cameras.end(d.eng, slot);
            return Ok(1);
        }
        1 => Mode::Behind,
        2 => Mode::UpLeft,
        3 => Mode::TopDown,
        _ => return Ok(1),
    };
    if d.state.cameras.mode(slot).is_none() && d.eng.model_index(MODEL).is_none() {
        return Err(AmxError::Native(format!(
            "set_view needs \"{MODEL}\": precache it in plugin_precache()"
        )));
    }
    Ok(d.state.cameras.look(d.eng, slot, mode, MODEL).into())
})];
