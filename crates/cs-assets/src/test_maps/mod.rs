//! Maps made in code for tests: one of each kind people play and a few odd ones, so that no test
//! needs a file of a game.

mod compiler;
mod maps;

pub use compiler::{Block, Fill, MapSource, Thing};
pub use maps::*;

use cs_vfs::{Vfs, VfsConfig};

/// The generated models and sounds with these maps beside them.
pub fn game_with<'a>(maps: impl IntoIterator<Item = &'a TestMap>) -> Vfs {
    let mut files = crate::demo_pack::build_instant_demo_pack().layered_entries();
    for map in maps {
        let path = format!("cstrike/maps/{}.bsp", map.name);
        files.push((path, map.source.compile()));
    }
    Vfs::from_layered_memory(files, VfsConfig::default())
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::bsp::{BspMap, SpawnTeam};

    fn parse(source: &MapSource) -> BspMap {
        BspMap::parse("test", &source.compile(), &Vfs::from_memory([])).expect("a map that loads")
    }

    #[test]
    fn every_map_loads_with_places_for_both_teams() {
        for map in all() {
            let bsp = parse(&map.source);
            let has = |team| bsp.spawns.iter().any(|s| s.team == team);
            assert!(has(SpawnTeam::Terrorist), "{}", map.name);
            let both = map.name != "de_oneteam";
            assert_eq!(has(SpawnTeam::CounterTerrorist), both, "{}", map.name);
            let lit = bsp.faces.iter().any(|f| f.lightmap_offset >= 0);
            assert_eq!(lit, map.name != "de_dark", "{}", map.name);
        }
    }

    #[test]
    fn water_is_water() {
        let tower = parse(&kz_tower());
        let contents = |z| tower.leafs[tower.find_leaf(Vec3::new(400.0, 400.0, z))].contents;
        assert_eq!((contents(50.0), contents(100.0)), (-3, -1));
    }
}
