//! The named places of the map, which `/edit` makes and `configs/places/<map>.toml` keeps.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// Its number on this server, for `place_change` and `place_remove`.
    pub id: i64,
    /// Others may have the same name.
    pub name: String,
    /// What it is for, in the words of who made it; may be empty.
    pub note: String,
    pub spot: Spot,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    Box {
        min: [f32; 3],
        max: [f32; 3],
    },
    Point {
        at: [f32; 3],
        yaw: f32,
    },
    /// `team` is `t`, `ct` or empty for both.
    Spawn {
        at: [f32; 3],
        yaw: f32,
        team: String,
    },
    Model {
        at: [f32; 3],
        yaw: f32,
        model: String,
    },
}

impl FromLive for Place {
    fn from_live(value: LiveValue) -> Option<Self> {
        let row = Vec::<LiveValue>::from_live(value)?;
        let [id, kind, name, a, b, yaw, what, note] = <[LiveValue; 8]>::try_from(row).ok()?;
        let at = <[f32; 3]>::from_live(a)?;
        let (yaw, what) = (f32::from_live(yaw)?, String::from_live(what)?);
        let spot = match String::from_live(kind)?.as_str() {
            "box" => Spot::Box {
                min: at,
                max: FromLive::from_live(b)?,
            },
            "point" => Spot::Point { at, yaw },
            "spawn" => Spot::Spawn {
                at,
                yaw,
                team: what,
            },
            "model" => Spot::Model {
                at,
                yaw,
                model: what,
            },
            _ => return None,
        };
        Some(Self {
            id: i64::from_live(id)?,
            name: String::from_live(name)?,
            note: String::from_live(note)?,
            spot,
        })
    }
}

/// The places with this name, in the order of the file; `None` for all of the map.
pub fn places(host: &mut impl HostBridge, name: Option<&str>) -> Answer<Vec<Place>> {
    let name = name.map_or(LiveValue::None, LiveValue::from);
    ask(host, "place_list", &[name])
}

/// The kind, the name and what the place has, as the server reads them.
fn row(name: &str, spot: &Spot) -> [LiveValue; 6] {
    let (kind, at, max, yaw, what) = match spot {
        Spot::Box { min, max } => ("box", min, LiveValue::Vec3(*max), 0.0, ""),
        Spot::Point { at, yaw } => ("point", at, LiveValue::None, *yaw, ""),
        Spot::Spawn { at, yaw, team } => ("spawn", at, LiveValue::None, *yaw, team.as_str()),
        Spot::Model { at, yaw, model } => ("model", at, LiveValue::None, *yaw, model.as_str()),
    };
    let at = LiveValue::Vec3(*at);
    [kind.into(), name.into(), at, max, yaw.into(), what.into()]
}

/// Makes a place and gives its number. This and all below need the permission `files`; other
/// plugins see the change at once, the next map only after [`save_places`].
pub fn add_place(host: &mut impl HostBridge, name: &str, spot: &Spot) -> Answer<i64> {
    ask(host, "place_add", &row(name, spot))
}

/// Puts something else under the number of a place. The note stays.
pub fn change_place(host: &mut impl HostBridge, id: i64, name: &str, spot: &Spot) -> Answer<()> {
    let mut args = vec![id.into()];
    args.extend(row(name, spot));
    ask(host, "place_change", &args)
}

/// Writes down what a place is for: at most 96 characters.
pub fn note_place(host: &mut impl HostBridge, id: i64, note: &str) -> Answer<()> {
    ask(host, "place_note", &[id.into(), note.into()])
}

/// Whether there was a place with this number.
pub fn remove_place(host: &mut impl HostBridge, id: i64) -> Answer<bool> {
    ask(host, "place_remove", &[id.into()])
}

/// Writes the file of the map and gives its name.
pub fn save_places(host: &mut impl HostBridge) -> Answer<String> {
    ask(host, "place_save", &[])
}

/// Whether there are changes that no file has yet.
pub fn unsaved_places(host: &mut impl HostBridge) -> Answer<bool> {
    ask(host, "place_unsaved", &[])
}
