//! Maps made in code for tests: one of each kind people play and a few odd ones, so that no test
//! needs a file of a game.

mod compiler;
mod damage;
mod maps;

pub use compiler::{Block, Fill, MapSource, Thing};
pub use damage::{damage, damage_any};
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

    /// Floors above each other as wide as a map can be.
    #[test]
    fn a_map_with_very_much_light_keeps_all_of_it() {
        let mut map = MapSource::room((-4000.0, -4000.0, 0.0), (4000.0, 4000.0, 1600.0));
        for n in 1..8 {
            let z = n as f32 * 200.0;
            map.block(Block::solid(
                (-3900.0, -3900.0, z),
                (3900.0, 3900.0, z + 16.0),
            ));
        }
        let map = parse(&map);
        let atlas = &map.lightmap_atlas;
        let lit = map.faces.iter().filter(|f| f.lightmap_offset >= 0).count();
        assert_eq!(atlas.packed_faces, lit);
        let page = crate::bsp::LIGHTMAP_ATLAS_SIZE.pow(2);
        assert!(atlas.width * atlas.height > page, "{lit} faces");
        let rects = map.build_face_lightmap_rects();
        assert_eq!(rects.len(), lit);
        let inside = |r: &crate::bsp::FaceLightmapInfo| {
            r.atlas_x + r.width < atlas.width && r.atlas_y + r.height < atlas.height
        };
        assert!(rects.iter().all(inside));
        let mut uvs = map.render_vertices.iter().map(|v| v.lm_uv);
        assert!(uvs.all(|[u, v]| u > 0.0 && u < 1.0 && v > 0.0 && v < 1.0));
        // Both ways to the coordinates of the world agree.
        let (vertices, _, _) = map.build_world_face_meshes();
        let bits = |uv: [f32; 2]| uv.map(f32::to_bits);
        let mut one: Vec<_> = vertices.iter().map(|v| bits(v.lm_uv)).collect();
        let mut other: Vec<_> = map.render_vertices.iter().map(|v| bits(v.lm_uv)).collect();
        one.sort_unstable();
        other.sort_unstable();
        assert!(one == other);
    }

    #[test]
    fn water_is_water() {
        let tower = parse(&kz_tower());
        let contents = |z| tower.leafs[tower.find_leaf(Vec3::new(400.0, 400.0, z))].contents;
        assert_eq!((contents(50.0), contents(100.0)), (-3, -1));
    }
}
