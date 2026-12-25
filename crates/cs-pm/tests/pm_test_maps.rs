//! The maps made in code are solid where they should be: only then do tests on them say anything
//! about movement.

use cs_assets::bsp::BspMap;
use cs_assets::test_maps::{self, MapSource};
use cs_pm::collision::{Hull, WorldCollision};
use cs_vfs::Vfs;
use glam::Vec3;

fn world(source: &MapSource) -> (BspMap, WorldCollision) {
    let map = BspMap::parse("test", &source.compile(), &Vfs::from_memory([])).expect("a map");
    let world = WorldCollision::from_bsp(&map);
    (map, world)
}

#[test]
fn spawns_are_free_and_on_the_floor() {
    for map in test_maps::all() {
        let (bsp, world) = world(&map.source);
        for spawn in &bsp.spawns {
            let at = spawn.position;
            let fall = world.trace_world(at, at - Vec3::new(0.0, 0.0, 8.0), Hull::Standing);
            assert!(!fall.start_solid, "{}: {at} is in a wall", map.name);
            assert!(fall.fraction < 1.0, "{}: {at} floats", map.name);
        }
    }
}

#[test]
fn a_slope_stops_every_hull_at_its_own_distance() {
    let (_, world) = world(&test_maps::surf_ramps());
    let above = Vec3::new(128.0, -1000.0, 1390.0);
    for hull in [Hull::Point, Hull::Standing, Hull::Large, Hull::Crouched] {
        let hit = world.trace_world(above, above - Vec3::new(0.0, 0.0, 600.0), hull);
        let normal = Vec3::new(2.0, 0.0, 1.0).normalize();
        assert!(hit.plane_normal.distance(normal) < 1e-3, "{hull:?} {hit:?}");
        // The surface at x = 128 is 256 below the ridge at 1400.
        let gap = normal.dot(hit.end_pos - Vec3::new(128.0, -1000.0, 1144.0));
        let want = normal.dot(hull.half_extents());
        assert!(
            (gap - want).abs() < 0.1,
            "{hull:?}: {gap} from the ramp, not {want}"
        );
    }
}

#[test]
fn every_wall_of_the_widest_map_holds() {
    let (_, world) = world(&test_maps::huge());
    for axis in 0..2 {
        for sign in [-1.0, 1.0] {
            let mut far = Vec3::ZERO;
            far[axis] = sign * 5000.0;
            let hit = world.trace_world(Vec3::ZERO, far, Hull::Standing);
            let stop = hit.end_pos[axis] * sign;
            assert!((stop - 4048.0).abs() < 0.1, "stopped at {stop}");
        }
    }
}
