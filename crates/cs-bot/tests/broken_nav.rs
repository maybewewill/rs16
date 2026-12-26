//! Files of areas with faults: they are refused, or the bots find their way with them.

use std::time::Instant;

use cs_assets::demo_pack::nav_builder::build_dm_rusthouse_nav;
use cs_assets::nav::{HidingSpotFlags, NavDir, NavFile};
use cs_assets::test_maps::damage_any;
use cs_bot::nav_mesh::NavMesh;
use cs_bot::path::{PathScratch, find_path_simple, reachable};
use glam::Vec3;

#[test]
fn no_broken_areas_stop_a_bot() {
    let whole = build_dm_rusthouse_nav(1000);
    let (mut accepted, mut ways) = (0, 0);
    let start = Instant::now();
    for seed in 0..2500u64 {
        let file = damage_any(&whole, seed);
        let Ok(nav) = NavFile::parse(&file) else {
            continue;
        };
        println!("{seed}");
        accepted += 1;
        let one = Instant::now();
        let mesh = NavMesh::from_nav_file(nav);
        let places: Vec<Vec3> = mesh
            .areas()
            .iter()
            .step_by(1 + mesh.areas().len() / 5)
            .map(|area| area.center())
            .chain([Vec3::ZERO, Vec3::splat(1e30), Vec3::splat(-9000.0)])
            .collect();
        for (from, to) in places.iter().zip(places.iter().skip(1)) {
            if let Some(path) = find_path_simple(&mesh, *from, *to) {
                ways += 1;
                path.length();
                path.point_along_path(100.0);
            }
        }
        reachable(&mesh, places[0], &places, &mut PathScratch::new());
        mesh.find_hiding_spots(places[0], 500.0, HidingSpotFlags::IN_COVER, None, true);
        for dir in NavDir::ALL {
            mesh.is_edge(0, dir);
        }
        assert!(one.elapsed().as_secs() < 3, "{:?}", one.elapsed());
    }
    println!("{accepted} read, {ways} ways, {:?}", start.elapsed());
    assert!(accepted > 200 && ways > 200, "{accepted} {ways}");
}
