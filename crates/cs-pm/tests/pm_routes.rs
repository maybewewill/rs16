//! Surfing, strafe jumps, ladders, edges, water and pushes on maps with real hulls.

mod routes;

use cs_pm::pm::pm_init;
use routes::{Ground, Place};

#[test]
fn print() {
    for route in routes::all() {
        let place = Place::new(&(route.map)());
        let mut world = Ground {
            place: &place,
            time: 0.0,
        };
        let (mut pm, mut shared) = (route.player(), pm_init(None));
        println!("== {}", route.name);
        for frame in 0..route.frames {
            route.step(frame, &mut pm, &mut shared, &mut world);
            if frame % 20 == 19 {
                println!(
                    "{frame} {:.2} v {:.2} speed {:.1} ground {} water {} type {} fuser2 {}",
                    pm.origin,
                    pm.velocity,
                    pm.velocity.truncate().length(),
                    pm.onground,
                    pm.waterlevel,
                    pm.movetype,
                    pm.fuser2
                );
            }
        }
    }
}
