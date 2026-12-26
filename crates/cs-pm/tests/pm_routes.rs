//! Surfing, strafe jumps, ladders, edges, water and pushes on maps with real hulls.
//!
//! The movement code of the original (client.dll and mp.dll) was run on the same maps with the same
//! keys, and had the same bits after each frame. The numbers here hold on to that.

mod routes;

use cs_pm::pm::pm_init;
use glam::Vec3;
use routes::{Ground, Place};

/// Where each way ends, how fast, and a sum over the place and the speed after every frame.
const ENDS: [(&str, Vec3, Vec3, u64); 9] = [
    (
        "surf with 10",
        Vec3::new(-75.62316, 78.58197, 36.03125),
        Vec3::new(-238.77386, 74.141136, 0.0),
        0xab06_be16_464c_9dd8,
    ),
    (
        "surf with 100",
        Vec3::new(-76.04211, 76.896706, 36.03125),
        Vec3::new(-238.7739, 74.14102, 0.0),
        0x01c9_1f16_7e0e_897a,
    ),
    (
        "strafe jumps",
        Vec3::new(-1893.7137, 4.7953143, -447.47366),
        Vec3::new(299.07855, 1.2691774, 86.30606),
        0x6c3a_8aeb_49bf_02e7,
    ),
    (
        "over the ladder",
        Vec3::new(-1.5642456e-5, 326.4328, 292.03125),
        Vec3::new(-1.1206228e-5, 250.0, 0.0),
        0xb413_dabe_4cac_08de,
    ),
    (
        "off the ladder",
        Vec3::new(-1.2776112e-5, 176.18356, 259.71384),
        Vec3::new(-4.3711384e-6, 0.0, 273.20508),
        0x3eda_3643_85dd_5d76,
    ),
    (
        "up the crates",
        Vec3::new(678.5847, -40.0, 160.59116),
        Vec3::new(111.19633, 0.0, -307.77155),
        0x0732_be4b_ae0f_92f3,
    ),
    (
        "stop at the edge",
        Vec3::new(218.79672, 0.0, 148.03125),
        Vec3::new(0.0, 0.0, 0.0),
        0x3293_85a2_bf1e_6933,
    ),
    (
        "into the water",
        Vec3::new(495.96875, 251.16002, 94.2461),
        Vec3::new(0.0, 82.444176, 12.598639),
        0xdd61_8d88_2843_df55,
    ),
    (
        "pushed",
        Vec3::new(0.0, -2768.0, 1468.0313),
        Vec3::new(0.0, 0.0, 0.0),
        0xd3c7_b102_97df_137a,
    ),
];

#[test]
fn ways_on_maps_of_players_end_where_the_original_ends() {
    let mut found = Vec::new();
    for route in routes::all() {
        let place = Place::new(&(route.map)());
        let mut world = Ground {
            place: &place,
            time: 0.0,
        };
        let (mut pm, mut shared) = (route.player(), pm_init(None));
        let mut sum = 0xcbf2_9ce4_8422_2325_u64;
        for frame in 0..route.frames {
            route.step(frame, &mut pm, &mut shared, &mut world);
            for value in [pm.origin, pm.velocity].iter().flat_map(Vec3::to_array) {
                sum = (sum ^ u64::from(value.to_bits())).wrapping_mul(0x0100_0000_01b3);
            }
        }
        found.push((route.name, pm.origin, pm.velocity, sum));
    }
    assert!(found == ENDS, "{found:#?}");
}
