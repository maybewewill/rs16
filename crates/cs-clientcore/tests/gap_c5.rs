//! GAP-112: the weapon extras the server packs into `weapon_data_t` reach the prediction.

use std::collections::BTreeMap;

use cs_clientcore::Frame;
use cs_clientcore::predict::LocalState;
use cs_clientcore::weapons_predict::{PredictWeaponExtras, run_weapon_step};
use cs_proto48::delta::{GoldSrcClientData, GoldSrcUserCmd, GoldSrcWeaponData};

/// The weapon objects after a command that starts from a frame of the server with `slot`.
fn step_from(
    slot: GoldSrcWeaponData,
    mut weapons: BTreeMap<i32, PredictWeaponExtras>,
) -> BTreeMap<i32, PredictWeaponExtras> {
    let mut weapon_data = BTreeMap::new();
    weapon_data.insert(slot.m_i_id as u8, slot);
    let frame = Frame {
        sequence: 1,
        valid: true,
        clientdata: Some(GoldSrcClientData::default()),
        weapon_data,
        ..Frame::default()
    };
    let mut state = LocalState::from_frame(&frame, 1, None).expect("clientdata present");
    run_weapon_step(
        &mut state,
        &mut weapons,
        20.0,
        &mut |_| 1.0,
        &GoldSrcUserCmd::default(),
        0,
        0,
        true,
        false,
        true,
        true,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    weapons
}

#[test]
fn gap_112_a_step_loads_shots_fired_swing_and_grenade_state_from_the_server() {
    let ak = GoldSrcWeaponData {
        m_i_id: 28,
        m_f_in_zoom: 6,
        m_f_aimed_damage: 4.5,
        iuser1: 3,
        ..Default::default()
    };
    // No object yet: it is created from the server's packing.
    let ex = step_from(ak, BTreeMap::new())[&28];
    assert_eq!((ex.shots_fired, ex.swing), (6, 3));
    assert_eq!(ex.last_fire, 4.5);
    assert!(!ex.grenade_start_throw);

    // An object of an earlier command takes the server's values for the fields the server
    // owns, while what only the client knows (accuracy) is kept.
    let kept = PredictWeaponExtras {
        shots_fired: 14,
        swing: 9,
        accuracy: 0.77,
        ..PredictWeaponExtras::default()
    };
    let ex = step_from(ak, BTreeMap::from([(28, kept)]))[&28];
    assert_eq!((ex.shots_fired, ex.swing), (6, 3));
    assert_eq!(ex.last_fire, 4.5);
    assert_eq!(ex.accuracy, 0.77);

    // A grenade whose pin is pulled (`m_flStartThrow > 0`) and released.
    let he = GoldSrcWeaponData {
        m_i_id: 4,
        fuser2: 12.0,
        fuser3: 13.0,
        ..Default::default()
    };
    let ex = step_from(he, BTreeMap::new())[&4];
    assert!(ex.grenade_start_throw && ex.grenade_released);
}
