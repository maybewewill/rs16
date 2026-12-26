//! Bots hear a shot as far as the client plays it, and not one unit further.

use cs_clientcore::weapon_shot_attenuation;
use cs_game::bots::shot_reach;
use cs_game::weapons::{WeaponId, item_infos};

#[test]
fn bots_hear_shots_as_far_as_players() {
    let mut guns = 0;
    for info in item_infos() {
        let name = info.name.trim_start_matches("weapon_");
        let name = match info.id {
            WeaponId::Mp5n => "mp5n",
            WeaponId::Elite => "elite_left",
            _ => name,
        };
        let quiet = [
            WeaponId::Knife,
            WeaponId::C4,
            WeaponId::HeGrenade,
            WeaponId::Flashbang,
            WeaponId::SmokeGrenade,
        ];
        if quiet.contains(&info.id) {
            continue;
        }
        guns += 1;
        for silenced in [false, true] {
            let players = 1000.0 / weapon_shot_attenuation(name, silenced);
            let bots = shot_reach(info.id, silenced);
            assert!(
                (bots - players).abs() < 0.1,
                "{name} {silenced}: {bots} {players}"
            );
        }
    }
    assert!(guns >= 24, "{guns}");
}
