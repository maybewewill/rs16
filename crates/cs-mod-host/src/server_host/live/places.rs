//! The named places of the map, see [`crate::map_places`].

use cs_engine::MoveFilter;
use cs_mod_api::Permission::{Entities, Files, Traces};
use cs_mod_api::TeamKind;
use cs_pm::pm::math::angle_vectors;

use super::*;
use crate::map_places::{Named, Place, PlaceTeam, short_name};

pub(super) const FUNCTIONS: &[Function] = &[
    ("place_list", Entities, Live, |c| c.place_list()),
    ("place_get", Entities, Live, |c| {
        let id = c.place_id()?;
        c.with_places(|p| Ok(p.get(id).map_or(LiveValue::None, row)))
    }),
    ("place_near", Entities, Live, |c| c.place_near()),
    ("place_in_view", Traces, Live, |c| c.place_in_view()),
    ("place_add", Files, Live, |c| c.place_add()),
    ("place_change", Files, Live, |c| c.place_change()),
    ("place_note", Files, Live, |c| c.place_note()),
    ("place_remove", Files, Live, |c| c.place_remove()),
    ("place_save", Files, Live, |c| c.place_save()),
    ("place_unsaved", Entities, Live, |c| {
        Ok(c.with_places(|p| Ok(p.unsaved()))?.into())
    }),
    ("place_revision", Entities, Live, |c| {
        let revision = c.with_places(|p| Ok(p.revision()))?;
        Ok(LiveValue::Int(revision.cast_signed()))
    }),
];

/// Of the places in view so many are looked at closely.
const IN_VIEW: usize = 5;
/// The sight ends so far above a point, which may stand on the floor.
const ABOVE: Vec3 = Vec3::new(0.0, 0.0, 8.0);

/// `[id, kind, name, min or at, max or none, yaw, team or model, note]`
fn row(p: &Named) -> LiveValue {
    let vec = |v: &[f32; 3]| LiveValue::Vec3(*v);
    let (a, b, yaw, extra) = match &p.place {
        Place::Box { min, max } => (vec(min), vec(max), 0.0, String::new()),
        Place::Point { at, yaw } => (vec(at), LiveValue::None, *yaw, String::new()),
        Place::Spawn { at, yaw, team } => {
            let team = match team {
                PlaceTeam::Both => "",
                PlaceTeam::T => "t",
                PlaceTeam::Ct => "ct",
            };
            (vec(at), LiveValue::None, *yaw, team.to_string())
        }
        Place::Model { at, yaw, model } => (vec(at), LiveValue::None, *yaw, model.clone()),
    };
    LiveValue::List(vec![
        LiveValue::Int(p.id.into()),
        p.place.kind().into(),
        p.name.as_str().into(),
        a,
        b,
        LiveValue::Float(yaw),
        extra.as_str().into(),
        p.note.as_str().into(),
    ])
}

impl Call<'_, '_> {
    fn with_places<R>(
        &mut self,
        f: impl FnOnce(&mut crate::map_places::MapPlaces) -> Result<R, String>,
    ) -> Result<R, LiveError> {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut core.places).map_err(LiveError::value)
    }

    /// Which places are meant: those with the name at `at`, of the kind after it, each may be none.
    fn wanted(&self, at: usize) -> Result<impl Fn(&&Named) -> bool + use<>, LiveError> {
        let word = |at: usize| match self.arg(at) {
            LiveValue::None => Ok(None),
            _ => self.text(at).map(Some),
        };
        let (name, kind) = (word(at)?, word(at + 1)?);
        Ok(move |p: &&Named| {
            name.as_ref().is_none_or(|n| *n == p.name)
                && kind.as_ref().is_none_or(|k| k == p.place.kind())
        })
    }

    /// `(point, count, radius or none, name or none, kind or none)`, the nearest first.
    fn place_near(&mut self) -> Answer {
        let at = self.vec3(0)?;
        let count = match self.arg(1) {
            LiveValue::None => 1,
            _ => usize::try_from(self.int(1)?).map_err(|_| self.wrong(1, "how many places"))?,
        };
        let radius = match self.arg(2) {
            LiveValue::None => f32::INFINITY,
            _ => self.float(2)?,
        };
        let wanted = self.wanted(3)?;
        self.with_places(|places| {
            let near = places.near(at, radius, wanted);
            Ok(LiveValue::List(
                near.into_iter().take(count).map(row).collect(),
            ))
        })
    }

    /// The place that a player looks at, or none. One in sight comes before one behind a wall or on
    /// another level.
    fn place_in_view(&mut self) -> Answer {
        let slot = self.player(0)?;
        let me = self.eng.client_edict(slot);
        let Some(v) = self.eng.ent(me) else {
            return Ok(LiveValue::None);
        };
        let (eye, view) = (v.origin + v.view_ofs, angle_vectors(v.v_angle).0);
        let seen = self.with_places(|places| {
            let seen = places.in_view(eye, view).into_iter().take(IN_VIEW);
            Ok(seen
                .map(|p| (p.place.middle() + ABOVE, row(p)))
                .collect::<Vec<_>>())
        })?;
        let free = seen.iter().position(|(middle, _)| {
            let hit = self
                .eng
                .trace_line(eye, *middle, MoveFilter::NoMonsters, Some(me));
            hit.trace.fraction >= 1.0
        });
        let place = seen.into_iter().nth(free.unwrap_or(0));
        Ok(place.map_or(LiveValue::None, |(_, place)| place))
    }

    /// `(name or none, kind or none)`
    fn place_list(&mut self) -> Answer {
        let wanted = self.wanted(0)?;
        self.with_places(|places| {
            let rows = places.all().iter().filter(wanted).map(row);
            Ok(LiveValue::List(rows.collect()))
        })
    }

    /// `(kind, name, min or at, max or none, yaw, team or model)` from the argument `from` on.
    fn place(&self, from: usize) -> Result<(String, Place), LiveError> {
        let kind = self.text(from)?;
        let name = self.text(from + 1)?;
        let a = self.vec3(from + 2)?.to_array();
        let yaw = match self.arg(from + 4) {
            LiveValue::None => 0.0,
            _ => self.float(from + 4)?,
        };
        let extra = match self.arg(from + 5) {
            LiveValue::None => String::new(),
            LiveValue::Int(team) => team.to_string(),
            _ => self.text(from + 5)?,
        };
        let place = match kind.as_str() {
            "box" => {
                let b = self.vec3(from + 3)?.to_array();
                Place::Box {
                    min: std::array::from_fn(|i| a[i].min(b[i])),
                    max: std::array::from_fn(|i| a[i].max(b[i])),
                }
            }
            "point" => Place::Point { at: a, yaw },
            "spawn" => {
                let team = match TeamKind::parse(&extra) {
                    None if extra.is_empty() => PlaceTeam::Both,
                    Some(TeamKind::Terrorist) => PlaceTeam::T,
                    Some(TeamKind::Ct) => PlaceTeam::Ct,
                    _ => return Err(self.wrong(from + 5, "\"t\", \"ct\" or nothing")),
                };
                Place::Spawn { at: a, yaw, team }
            }
            "model" => Place::Model {
                at: a,
                yaw,
                model: extra,
            },
            _ => return Err(self.wrong(from, "\"box\", \"point\", \"spawn\" or \"model\"")),
        };
        Ok((name, place))
    }

    fn place_id(&self) -> Result<u32, LiveError> {
        u32::try_from(self.int(0)?).map_err(|_| self.wrong(0, "the number of a place"))
    }

    fn place_add(&mut self) -> Answer {
        let (name, place) = self.place(0)?;
        let id = self.with_places(|places| places.add(&name, place))?;
        Ok(LiveValue::Int(id.into()))
    }

    /// `(id, kind, name, ...)`
    fn place_change(&mut self) -> Answer {
        let (id, (name, place)) = (self.place_id()?, self.place(1)?);
        self.with_places(|places| places.change(id, &name, place))?;
        Ok(LiveValue::None)
    }

    fn place_note(&mut self) -> Answer {
        let (id, note) = (self.place_id()?, self.text(1)?);
        self.with_places(|places| places.set_note(id, &note))?;
        Ok(LiveValue::None)
    }

    fn place_remove(&mut self) -> Answer {
        let id = self.place_id()?;
        Ok(self.with_places(|places| Ok(places.remove(id)))?.into())
    }

    /// The file that was written, without the folder of the server; the log has the whole path.
    fn place_save(&mut self) -> Answer {
        let file = self.with_places(crate::map_places::MapPlaces::save)?;
        info!("[{}] wrote {}", self.mod_id, file.display());
        Ok(LiveValue::Text(short_name(&file)))
    }
}
