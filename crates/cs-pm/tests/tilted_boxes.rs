//! Moves against a thing whose model says that its hitboxes are met (`STUDIO_TRACE_HITBOX`), in the
//! pose it is shown in. The numbers are worked out by hand from the size of the plank.

use cs_pm::collision::NO_COLLISION;
use cs_pm::physent::{
    PM_NORMAL, PM_STUDIO_BOX, PM_STUDIO_IGNORE, PhysEnt, PhysEntView, PhysModel, PmTraceResult,
    player_trace, test_player_position, world_physent,
};
use cs_pm::studio::{Shown, StudioPoseData, hitboxes_for_moves, model_with_hitboxes};
use glam::Vec3;

/// 128 units long, 24 wide and 6 high, with its middle at its origin.
const PLANK: &[u8] = include_bytes!("../../../mods/show/physics/assets/models/physics/plank.mdl");

/// How far a trace stays in front of a plane.
const GAP: f32 = 0.03125;

fn shown(angles: Vec3) -> Shown {
    Shown {
        origin: Vec3::ZERO,
        angles,
        frame: 0.0,
        sequence: 0,
        controller: [0; 4],
        blending: [0; 2],
    }
}

/// The world, which is empty, and a plank with `angles`.
fn plank(angles: Vec3) -> [PhysEnt; 2] {
    let model = model_with_hitboxes(PLANK).expect("the plank is met by its hitbox");
    let view = PhysEntView {
        info: 1,
        player: 0,
        origin: Vec3::ZERO,
        angles,
        mins: Vec3::splat(-64.0),
        maxs: Vec3::splat(64.0),
        solid: 2,
        skin: 0,
        rendermode: 0,
        movetype: 8,
        is_brush_model: false,
        model_mins: Vec3::ZERO,
        model_maxs: Vec3::ZERO,
    };
    let hitboxes = hitboxes_for_moves(&model, &shown(angles));
    assert!(hitboxes.is_some());
    let plank = PhysEnt {
        view,
        model: PhysModel::None,
        hitboxes,
    };
    [world_physent(None), plank]
}

fn trace(ents: &[PhysEnt], from: Vec3, to: Vec3, hull: i32, flags: i32) -> PmTraceResult {
    player_trace(&NO_COLLISION, ents, from, to, hull, flags, -1)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.0001
}

#[test]
fn a_player_lands_on_the_slope_of_a_raised_plank() {
    let ents = plank(Vec3::new(30.0, 0.0, 0.0));
    let (from, to) = (Vec3::new(20.0, 0.0, 100.0), Vec3::new(20.0, 0.0, 0.0));

    // A pitch of 30 raises the front end. The upper side has the normal (-1/2, 0, 0.8660254) and is
    // 3 units from the middle. Half a standing player (16, 16, 36) moves it out by
    // 16 / 2 + 36 * 0.8660254 = 39.1769145, to 42.1769145.
    let hit = trace(&ents, from, to, 0, PM_NORMAL);
    assert_eq!(hit.ent, 1);
    assert!(near(hit.fraction, 0.397_152), "{}", hit.fraction);
    assert!(near(hit.endpos.z, 60.2848), "{}", hit.endpos.z);
    let normal = Vec3::new(-0.5, 0.0, 0.866_025_4);
    assert!((hit.plane_normal - normal).length() < 0.0001);

    // The same for the point that a line is: (3 + 10) / 0.8660254 above the middle.
    let line = trace(&ents, from, to, 2, PM_NORMAL);
    assert!(near(line.endpos.z, 15.011_107 + GAP / 0.866_025_4));

    // The upper side is 60.2487 above the middle at x 20, for the middle of a player.
    let inside = |z| {
        let at = Vec3::new(20.0, 0.0, z);
        test_player_position(&NO_COLLISION, &ents, at, at, 0).0
    };
    assert_eq!((inside(60.2), inside(60.3)), (1, -1));
}

#[test]
fn a_plank_is_as_wide_as_it_looks_when_it_is_turned() {
    let from = Vec3::new(0.0, 200.0, 0.0);
    // 12 units and half a player, and turned by 90 degrees 64 units and half a player.
    for (yaw, reach) in [(0.0, 28.0), (90.0, 80.0)] {
        let ents = plank(Vec3::new(0.0, yaw, 0.0));
        let hit = trace(&ents, from, Vec3::ZERO, 0, PM_NORMAL);
        assert!(near(hit.endpos.y, reach + GAP), "{yaw}: {}", hit.endpos.y);
        assert!((hit.plane_normal - Vec3::Y).length() < 0.0001);
    }
}

#[test]
fn a_move_that_begins_in_a_plank_does_not_get_away() {
    let ents = plank(Vec3::ZERO);
    let hit = trace(&ents, Vec3::ZERO, Vec3::new(0.0, 5.0, 0.0), 0, PM_NORMAL);
    assert!(hit.allsolid && hit.startsolid);
    assert_eq!((hit.fraction, hit.endpos), (0.0, Vec3::ZERO));
}

#[test]
fn the_flags_of_a_trace_leave_the_plank_out_or_keep_its_hitbox() {
    let ents = plank(Vec3::ZERO);
    let (from, to) = (Vec3::new(0.0, 0.0, 100.0), Vec3::ZERO);
    assert_eq!(trace(&ents, from, to, 0, PM_STUDIO_IGNORE).fraction, 1.0);
    let boxed = trace(&ents, from, to, 0, PM_STUDIO_BOX);
    assert!(near(boxed.endpos.z, 39.0 + GAP), "{}", boxed.endpos.z);
}

#[test]
fn a_model_that_does_not_ask_for_it_is_met_by_its_box() {
    let mut bytes = PLANK.to_vec();
    bytes[136..140].fill(0);
    assert!(model_with_hitboxes(&bytes).is_none());
    let model = StudioPoseData::parse(&bytes).expect("still a model");
    assert!(hitboxes_for_moves(&model, &shown(Vec3::ZERO)).is_none());
    assert!(model_with_hitboxes(&PLANK[..200]).is_none());
}
