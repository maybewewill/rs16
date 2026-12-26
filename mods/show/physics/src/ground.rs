//! What the bodies ask the server: where lines meet the map, and where water is.

use cs_mod_sdk::{HostBridge, Ignore, contents_at, trace_lines};
use glam::Vec3;

use crate::body::Wall;
use crate::sim::{Map, Seen};

const WATER: i32 = -3;
const LAVA: i32 = -5;

pub struct Ground<'a, H: HostBridge>(pub &'a mut H);

impl<H: HostBridge> Map for Ground<'_, H> {
    fn rays(&mut self, lines: &[(Vec3, Vec3)]) -> Vec<Seen> {
        let ends: Vec<_> = lines
            .iter()
            .map(|(from, to)| (from.to_array(), to.to_array()))
            .collect();
        // Past everything that is no part of the map: the bodies know each other and the players.
        let Ok(hits) = trace_lines(self.0, &ends, Ignore::Monsters, None) else {
            return vec![Seen::Nothing; lines.len()];
        };
        let seen = hits.into_iter().map(|hit| {
            if hit.start_solid || hit.all_solid {
                return Seen::Inside;
            }
            if hit.fraction >= 1.0 {
                return Seen::Nothing;
            }
            let entity = hit.entity.map_or(0, |e| e.index());
            let vel = match entity {
                0 => None,
                index => self.0.ent_get_velocity(index),
            };
            Seen::Wall(Wall {
                at: hit.end.into(),
                normal: hit.normal.into(),
                entity: entity.into(),
                vel: vel.unwrap_or_default().into(),
            })
        });
        seen.collect()
    }

    fn water(&mut self, places: &[Vec3]) -> Vec<bool> {
        let places: Vec<_> = places.iter().map(Vec3::to_array).collect();
        let kinds = contents_at(self.0, &places).unwrap_or_default();
        let wet = kinds.iter().map(|kind| (LAVA..=WATER).contains(kind));
        wet.collect()
    }
}
