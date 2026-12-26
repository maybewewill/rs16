//! `Camera`: a player looks at the map from a place that flies along a curve.

use cs_engine::consts::MOVETYPE_NOCLIP;
use cs_mod_api::Permission::Entities;

use super::classes::{Plugins, lock, player_value};
use super::props::Way;
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("camera_open", Entities, Load, |c| c.camera_open()),
    ("camera_end", Entities, Load, |c| c.camera_end()),
    ("camera_fly", Entities, Live, |c| c.camera_fly()),
    ("camera_stop", Entities, Live, |c| c.camera_stop()),
];

/// A client is told only of entities with a model. This one is in every Counter-Strike, and the
/// camera shows it to nobody.
const MODEL: &str = "models/w_c4.mdl";
/// `kRenderTransColor`: with no amount it is not drawn.
const UNSEEN: u8 = 1;

/// Where it looks.
enum Look {
    /// The way it flies.
    Ahead,
    Place(Vec3),
    Entity(EdictId),
}

struct Kind {
    mod_id: String,
    name: String,
    end: Vec<i32>,
}

struct Shot {
    id: EdictId,
    mod_id: String,
    name: String,
    way: Way,
    look: Look,
}

#[derive(Default)]
pub(in crate::server_host) struct Cameras {
    kinds: Vec<Kind>,
    shots: BTreeMap<u8, Shot>,
    /// Whose view is to be their own again, and the camera to remove.
    gone: Vec<(u8, EdictId)>,
}

impl Cameras {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.kinds.retain(|k| k.mod_id != mod_id);
        let gone = self.shots.extract_if(.., |_, s| s.mod_id == mod_id);
        self.gone.extend(gone.map(|(slot, s)| (slot, s.id)));
    }

    pub fn client_left(&mut self, slot: u8) {
        let gone = self.shots.remove(&slot);
        self.gone.extend(gone.map(|s| (slot, s.id)));
    }

    /// The entities end with the map by themselves.
    pub fn map_end(&mut self) {
        self.shots.clear();
        self.gone.clear();
    }
}

/// The view angles for looking in this direction.
fn angles(to: Vec3) -> Vec3 {
    let yaw = to.y.atan2(to.x).to_degrees();
    let pitch = -to.z.atan2(to.truncate().length()).to_degrees();
    Vec3::new(pitch, yaw, 0.0)
}

fn give_back(eng: &mut EngineApi<'_>, slot: u8, camera: EdictId) {
    let me = eng.client_edict(slot);
    if eng.view_entity(slot) == Some(camera) {
        eng.set_view(me, me);
    }
    eng.remove_entity(camera);
}

/// Moves the cameras.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let now = eng.clock();
    let mut calls: Vec<(String, i32, u8)> = Vec::new();
    {
        let mut core = lock(core_arc);
        let Cameras { kinds, shots, gone } = &mut core.classes.cameras;
        for (slot, shot) in shots.iter() {
            let (at, ahead, over) = shot.way.at(now);
            let to = match shot.look {
                Look::Ahead => ahead,
                Look::Place(place) => place - at,
                Look::Entity(id) => eng.ent(id).map_or(ahead, |v| v.origin - at),
            };
            eng.set_origin(shot.id, at);
            if let Some(v) = eng.ent_mut(shot.id)
                && to.length() > 0.01
            {
                v.angles = angles(to);
            }
            // The game gives a player their own view back in a new life.
            if eng.view_entity(*slot) != Some(shot.id) {
                let me = eng.client_edict(*slot);
                eng.set_view(me, shot.id);
            }
            if over {
                gone.push((*slot, shot.id));
                let own = |k: &&Kind| k.mod_id == shot.mod_id && k.name == shot.name;
                let funcs = kinds.iter().filter(own).flat_map(|k| &k.end);
                calls.extend(funcs.map(|cb| (shot.mod_id.clone(), *cb, *slot)));
            }
        }
        for (slot, id) in std::mem::take(gone) {
            if shots.get(&slot).is_some_and(|s| s.id == id) {
                shots.remove(&slot);
            }
            give_back(eng, slot, id);
        }
    }
    if calls.is_empty() {
        return;
    }
    let mut plugins = Plugins::new(core_arc, game, eng);
    for (mod_id, cb, slot) in calls {
        plugins.call(&mod_id, cb, false, &[player_value(slot)]);
    }
}

impl Call<'_, '_> {
    /// `name`
    fn camera_open(&mut self) -> Answer {
        let name = self.text(0)?;
        if name.is_empty() || name.len() > 64 {
            return Err(self.wrong(0, "a name of 1 to 64 bytes"));
        }
        self.want_models(&[MODEL.to_string()])?;
        self.classes(|c| {
            let kinds = &mut c.cameras.kinds;
            if kinds
                .iter()
                .any(|k| k.name == name && k.mod_id == self.mod_id)
            {
                return Err(LiveError::value(format!(
                    "this plugin has a camera `{name}` already"
                )));
            }
            kinds.push(Kind {
                mod_id: self.mod_id.to_string(),
                name: name.clone(),
                end: Vec::new(),
            });
            Ok(LiveValue::None)
        })
    }

    fn camera_kind<R>(&self, f: impl FnOnce(&mut Kind) -> R) -> Result<R, LiveError> {
        let name = self.text(0)?;
        self.classes(|c| {
            let mut kinds = c.cameras.kinds.iter_mut();
            let kind = kinds.find(|k| k.name == name && k.mod_id == self.mod_id);
            let none = || LiveError::value(format!("this plugin has no camera `{name}`"));
            kind.map(f).ok_or_else(none)
        })
    }

    /// `name, func`
    fn camera_end(&mut self) -> Answer {
        let cb = self.func(1)?;
        self.camera_kind(|k| k.end.push(cb)).map(|()| cb.into())
    }

    /// `name, player, points, seconds, look_at, loop`: the first point is where it begins. With
    /// only one it stays there for this time.
    fn camera_fly(&mut self) -> Answer {
        self.camera_kind(|_| ())?;
        let (slot, seconds) = (self.player(1)?, self.seconds_of_way(3)?);
        let mut points = self.points(2)?;
        if points.len() == 1 {
            points.push(points[0]);
        }
        let look = match self.arg(4) {
            LiveValue::None => Look::Ahead,
            LiveValue::Entity(_) => Look::Entity(self.entity(4)?),
            _ => Look::Place(self.vec3(4)?),
        };
        let again = self.yes(5)?;
        if self.eng.model_index(MODEL).is_none() {
            return Err(LiveError::value(
                "the camera is there with the next map: the plugin was loaded in the middle of \
                 this one",
            ));
        }
        self.touched.all = true;
        let game = self.game.as_deref_mut();
        let Some(id) = create_entity(self.core, game, self.eng, "info_target") else {
            return Ok(false.into());
        };
        self.eng.set_model(id, MODEL);
        self.eng.set_origin(id, points[0]);
        let me = self.eng.client_edict(slot);
        if let Some(v) = self.eng.ent_mut(id) {
            v.movetype = MOVETYPE_NOCLIP;
            v.owner = Some(me);
            v.rendermode = UNSEEN;
            v.renderamt = 0;
        }
        let shot = Shot {
            id,
            mod_id: self.mod_id.to_string(),
            name: self.text(0)?,
            way: Way::new(&points, seconds, again, true, self.eng.clock()),
            look,
        };
        // One that flies already ends here, without a word.
        self.classes(|c| {
            let before = c.cameras.shots.insert(slot, shot);
            c.cameras.gone.extend(before.map(|s| (slot, s.id)));
        });
        Ok(true.into())
    }

    /// `name, player`: the player has their own view again. False when this camera did not fly.
    fn camera_stop(&mut self) -> Answer {
        let slot = self.player(1)?;
        let name = self.text(0)?;
        self.camera_kind(|_| ())?;
        let own = |s: &Shot| s.name == name && s.mod_id == self.mod_id;
        let shot = self.classes(|c| {
            let shots = &mut c.cameras.shots;
            let is_own = shots.get(&slot).is_some_and(own);
            is_own.then(|| shots.remove(&slot))?
        });
        if let Some(shot) = &shot {
            self.touched.all = true;
            give_back(self.eng, slot, shot.id);
        }
        Ok(shot.is_some().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_looks_where_it_should() {
        let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-3;
        assert!(near(angles(Vec3::X), Vec3::ZERO));
        // Down is a pitch above 0.
        assert!(near(
            angles(Vec3::new(0.0, 5.0, -5.0)),
            Vec3::new(45.0, 90.0, 0.0)
        ));
    }
}
