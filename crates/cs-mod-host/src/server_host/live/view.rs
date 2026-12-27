//! What a player looks through.

use cs_amxx::camera::Mode;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("view_get", Permission::Entities, Live, |c| c.view_get()),
    ("view_other", Permission::Entities, Live, |c| c.view_other()),
    ("view_set", Permission::Entities, Live, |c| c.view_set()),
    ("view_camera", Permission::Entities, Live, |c| {
        c.view_camera()
    }),
];

/// The game itself needs one of these, so that every client has it.
const MODELS: [&str; 3] = [
    "models/w_c4.mdl",
    "models/w_backpack.mdl",
    "models/player.mdl",
];

impl Call<'_, '_> {
    /// `view_get(player)`: the entity it looks through; itself, if there is no other.
    fn view_get(&mut self) -> Answer {
        let slot = self.player(0)?;
        let own = self.eng.client_edict(slot);
        Ok(entity_value(Some(
            self.eng.view_entity(slot).unwrap_or(own),
        )))
    }

    /// `view_other(player)`: the entity it looks through, nothing if these are its own eyes.
    fn view_other(&mut self) -> Answer {
        let slot = self.player(0)?;
        let own = self.eng.client_edict(slot);
        let through = self.eng.view_entity(slot).filter(|id| *id != own);
        Ok(entity_value(through))
    }

    /// `view_set(player, entity)`: through its own eyes again without an entity.
    fn view_set(&mut self) -> Answer {
        let slot = self.player(0)?;
        let through = match self.arg(1) {
            LiveValue::None => None,
            _ => Some(self.entity(1)?).filter(|id| *id != self.eng.client_edict(slot)),
        };
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let Some(id) = through else {
            core.cameras.end(self.eng, slot);
            return Ok(LiveValue::None);
        };
        // A client is not told of an entity without a model, and would look from the middle of the
        // map.
        if self.eng.ent(id).is_none_or(|v| v.modelindex == 0) {
            return Err(LiveError::value("the entity needs a model for this"));
        }
        core.cameras.attach(self.eng, slot, id);
        Ok(LiveValue::None)
    }

    /// `view_camera(player, where)`: "behind", "left", "above", or nothing.
    fn view_camera(&mut self) -> Answer {
        let slot = self.player(0)?;
        let mode = match self.arg(1) {
            LiveValue::None => None,
            _ => Some(match self.text(1)?.as_str() {
                "behind" => Mode::Behind,
                "left" => Mode::UpLeft,
                "above" => Mode::TopDown,
                _ => return Err(self.wrong(1, "\"behind\", \"left\", \"above\" or nothing")),
            }),
        };
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mode) = mode else {
            core.cameras.end(self.eng, slot);
            return Ok(true.into());
        };
        let own = |eng: &EngineApi<'_>| {
            let index = eng.ent(eng.client_edict(slot))?.modelindex;
            eng.model_name(index).map(str::to_string)
        };
        let usual = MODELS.iter().find(|m| self.eng.model_index(m).is_some());
        let model = usual.map(|m| m.to_string()).or_else(|| own(self.eng));
        let Some(model) = model.filter(|m| !m.is_empty()) else {
            return Err(LiveError::Now("the map has no model for a camera".into()));
        };
        Ok(core.cameras.look(self.eng, slot, mode, &model).into())
    }
}
