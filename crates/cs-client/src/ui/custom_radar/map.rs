//! What the radar knows of the map: its places, and a picture when it comes without one.

use std::sync::Arc;

use cs_assets::bsp::BspMap;
use cs_assets::nav::NavFile;
use cs_vfs::Vfs;
use glam::Vec3;

use super::places::MapPlaces;
use super::plan::Plan;

/// From the origin of a player down to their feet.
const FEET: f32 = 36.0;

#[derive(Default)]
pub struct RadarMap {
    map: Option<Arc<BspMap>>,
    pub(super) places: MapPlaces,
    pub(super) plan: Option<Plan>,
    /// The console has been told that the map gets no picture.
    told: bool,
}

impl RadarMap {
    #[cfg(test)]
    pub(super) fn with(places: MapPlaces) -> Self {
        Self {
            places,
            ..Self::default()
        }
    }

    /// The names of the marked places in one line, for tools.
    pub fn told_places(&self) -> String {
        let zones = self.places.zones.iter();
        let names: Vec<_> = zones
            .filter_map(|z| self.places.name_at(z.middle))
            .collect();
        names.join(", ")
    }

    /// To call in each picture while the radar is on. `pictured` tells that the map has a picture
    /// of its own; `me` is where the player is. Gives a line for the console.
    pub fn step(
        &mut self,
        ctx: &egui::Context,
        map: Option<&Arc<BspMap>>,
        vfs: Option<&Vfs>,
        pictured: bool,
        me: Vec3,
    ) -> Option<String> {
        let same = match (&self.map, map) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (old, new) => old.is_none() && new.is_none(),
        };
        if !same {
            let nav = map.and_then(|map| NavFile::load(vfs?, &map.name).ok());
            *self = Self {
                map: map.cloned(),
                places: map.map_or_else(MapPlaces::default, |m| MapPlaces::of(m, nav.as_ref())),
                ..Self::default()
            };
        }
        let map = self.map.as_ref()?;
        if pictured {
            self.plan = None;
            return None;
        }
        let plan = self.plan.get_or_insert_with(|| Plan::of(map));
        plan.step(ctx, me.z - FEET);
        if !plan.is_none() || std::mem::replace(&mut self.told, true) {
            return None;
        }
        Some(format!(
            "The radar has no picture of {}: the map has none, and it is too large to draw one.",
            map.name
        ))
    }
}
