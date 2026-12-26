//! The movement of the client meets a tilted plank where the server's does (`cs-engine`'s test
//! `a_player_meets_a_tilted_plank_by_its_hitbox` has the same numbers).

use cs_clientcore::frames::FrameEntity;
use cs_clientcore::predict::solid_entities;
use cs_clientcore::resources::res_type;
use cs_clientcore::{EntityStore, Frame, PrecacheTables};
use cs_pm::collision::NO_COLLISION;
use cs_pm::physent::{PM_NORMAL, player_trace};
use cs_pm::studio::model_with_hitboxes;
use cs_proto48::delta::GoldSrcEntityState;
use cs_proto48::messages::ResourceEntry;
use glam::Vec3;

const PLANK: &[u8] = include_bytes!("../../../mods/show/physics/assets/models/physics/plank.mdl");

/// The precached plank, its file read when `known`.
fn models(known: bool) -> PrecacheTables {
    let mut models = PrecacheTables::default();
    models.add(&[ResourceEntry {
        res_type: res_type::MODEL,
        filename: "models/physics/plank.mdl".to_string(),
        index: 7,
        download_size: 0,
        flags: 0,
        md5: None,
        reserved: None,
    }]);
    if known {
        models.boxes.insert(7, model_with_hitboxes(PLANK));
    }
    models
}

/// Where a player who falls at x 20 lands on a plank with a pitch of 30 and this solidity.
fn landing(models: &PrecacheTables, solid: u8) -> f32 {
    let plank = GoldSrcEntityState {
        number: 100,
        modelindex: 7,
        solid,
        angles: Vec3::new(30.0, 0.0, 0.0),
        mins: Vec3::new(-57.0, -12.0, -34.0),
        maxs: Vec3::new(57.0, 12.0, 34.0),
        ..GoldSrcEntityState::default()
    };
    let frame = Frame {
        entities: vec![FrameEntity {
            state: plank,
            is_new: false,
        }],
        ..Frame::default()
    };
    let solids = solid_entities(&EntityStore::default(), models, &frame, None);
    let from = Vec3::new(20.0, 0.0, 100.0);
    let to = Vec3::new(20.0, 0.0, 0.0);
    player_trace(
        &NO_COLLISION,
        solids.physents_slice(),
        from,
        to,
        0,
        PM_NORMAL,
        -1,
    )
    .endpos
    .z
}

#[test]
fn the_client_meets_a_tilted_plank_by_its_hitbox() {
    let tilted = landing(&models(true), 2);
    assert!((tilted - 60.2848).abs() < 0.0001, "{tilted}");
    // Its box when the file is not there, and for a thing that is no `SOLID_BBOX`.
    for z in [landing(&models(false), 2), landing(&models(true), 3)] {
        assert!((z - 70.03125).abs() < 0.0001, "{z}");
    }
}
