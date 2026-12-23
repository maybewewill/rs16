//! The files a server asks its clients about (`mp_consistency`).

mod common;

use common::{Bench, stub_spawns};
use cs_engine::{RES_CHECKFILE, ServerFileProvider};

/// Has every file, each one with other contents.
struct AllFiles;

impl ServerFileProvider for AllFiles {
    fn read_file(&self, rel_path: &str) -> Option<Vec<u8>> {
        Some(rel_path.as_bytes().to_vec())
    }
}

/// What HLDS (build 10210) asks for on a map start, in its order.
const ASKED: [&str; 62] = [
    "sprites/scope_arc.tga",
    "sprites/scope_arc_nw.tga",
    "sprites/scope_arc_ne.tga",
    "sprites/scope_arc_sw.tga",
    "sprites/smokepuff.spr",
    "models/player.mdl",
    "models/player/leet/leet.mdl",
    "models/player/gign/gign.mdl",
    "models/player/vip/vip.mdl",
    "models/player/gsg9/gsg9.mdl",
    "models/player/guerilla/guerilla.mdl",
    "models/player/arctic/arctic.mdl",
    "models/player/sas/sas.mdl",
    "models/player/terror/terror.mdl",
    "models/player/urban/urban.mdl",
    "models/p_ak47.mdl",
    "models/p_aug.mdl",
    "models/p_awp.mdl",
    "models/p_c4.mdl",
    "models/w_c4.mdl",
    "models/p_deagle.mdl",
    "models/shield/p_shield_deagle.mdl",
    "models/p_flashbang.mdl",
    "models/shield/p_shield_flashbang.mdl",
    "models/p_hegrenade.mdl",
    "models/shield/p_shield_hegrenade.mdl",
    "models/p_glock18.mdl",
    "models/shield/p_shield_glock18.mdl",
    "models/p_p228.mdl",
    "models/shield/p_shield_p228.mdl",
    "models/p_smokegrenade.mdl",
    "models/shield/p_shield_smokegrenade.mdl",
    "models/p_usp.mdl",
    "models/shield/p_shield_usp.mdl",
    "models/p_fiveseven.mdl",
    "models/shield/p_shield_fiveseven.mdl",
    "models/p_knife.mdl",
    "models/shield/p_shield_knife.mdl",
    "models/w_flashbang.mdl",
    "models/w_hegrenade.mdl",
    "models/p_sg550.mdl",
    "models/p_g3sg1.mdl",
    "models/p_m249.mdl",
    "models/p_m3.mdl",
    "models/p_m4a1.mdl",
    "models/p_mac10.mdl",
    "models/p_mp5.mdl",
    "models/p_ump45.mdl",
    "models/p_p90.mdl",
    "models/p_scout.mdl",
    "models/p_sg552.mdl",
    "models/w_smokegrenade.mdl",
    "models/p_tmp.mdl",
    "models/p_elite.mdl",
    "models/p_xm1014.mdl",
    "models/p_galil.mdl",
    "models/p_famas.mdl",
    "sprites/black_smoke1.spr",
    "sprites/black_smoke2.spr",
    "sprites/black_smoke3.spr",
    "sprites/black_smoke4.spr",
    "sprites/fast_wallpuff1.spr",
];

#[test]
fn the_clients_are_asked_for_the_files_hlds_asks_for() {
    let mut b = Bench::stub_slots(stub_spawns(), 4);
    b.server.set_file_provider(Box::new(AllFiles));
    // The next client that joins is asked.
    let _second = b.add_probe("second");
    let asked: Vec<&str> = b
        .server
        .resource_cache()
        .iter()
        .filter(|r| r.flags & RES_CHECKFILE != 0)
        .map(|r| r.filename.as_str())
        .collect();
    assert_eq!(asked, ASKED);
}
