//! `sv_map_kind_cfg`: settings for each kind of map, and their undoing at the next map.

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use common::Harness;
use cs_engine::{ServerFileProvider, ServerMap};

type Asked = Arc<Mutex<Vec<String>>>;

/// Files, and which of them the server asked for.
struct Files(BTreeMap<String, String>, Asked);

impl ServerFileProvider for Files {
    fn read_file(&self, path: &str) -> Option<Vec<u8>> {
        self.1.lock().unwrap().push(path.to_string());
        self.0.get(path).map(|text| text.clone().into_bytes())
    }
}

fn server(files: &[(&str, &str)]) -> (Harness, Asked) {
    let mut h = Harness::new(4);
    let asked = Asked::default();
    let files = files.iter().map(|(k, v)| (k.to_string(), v.to_string()));
    h.server
        .set_file_provider(Box::new(Files(files.collect(), asked.clone())));
    h.server.set_cvar("mp_freezetime", "6");
    h.server.set_cvar("mp_roundtime", "5");
    (h, asked)
}

/// `maps/<map>.res`: the players hear of the files that a map needs besides itself.
#[test]
fn the_files_that_a_map_names_are_offered_until_the_next_map() {
    let list = (
        "maps/kz_tower.res",
        "// made by hand\r\nkz_tower.wad\r\nsound/kz/wind.wav\r\nserver.cfg\r\n",
    );
    let (mut h, _) = server(&[list]);
    let offered = |h: &Harness| h.server.precache().generic_names().to_vec();
    let before = offered(&h);
    h.server.change_map(ServerMap::stub("kz_tower"));
    let now = offered(&h);
    assert_eq!(now[now.len() - 2..], ["kz_tower.wad", "sound/kz/wind.wav"]);
    assert_eq!(now.len(), before.len() + 2);
    h.server.change_map(ServerMap::stub("kz_other"));
    assert_eq!(offered(&h), before);
}

const KZ: (&str, &str) = (
    "configs/maps/kz.cfg",
    "mp_freezetime 0\nmp_roundtime 9 // long\n",
);

#[test]
fn without_the_setting_no_such_file_is_even_looked_for() {
    let (mut h, asked) = server(&[KZ]);
    h.server.change_map(ServerMap::stub("kz_tower"));
    assert_eq!(h.server.cvar_str("sv_map_kind_cfg"), "0");
    assert_eq!(h.server.cvar_str("mp_freezetime"), "6");
    let asked = asked.lock().unwrap();
    assert!(asked.iter().any(|f| f == "maps/kz_tower_load.cfg"));
    assert!(!asked.iter().any(|f| f.starts_with("configs/")));

    // Who asks a server for its rules gets only the cvars with this flag: nothing new there.
    let cvars = cs_cvar::CVarRegistry::new_with_defaults();
    for name in ["sv_map_kind_cfg", "sv_kz_timer"] {
        let flags = cvars.get(name).unwrap().flags;
        assert!(!flags.contains(cs_cvar::CVarFlags::SERVER), "{name}");
    }
}

#[test]
fn the_next_map_has_the_old_settings_again() {
    let (mut h, _) = server(&[KZ]);
    h.server.set_cvar("sv_map_kind_cfg", "1");
    for map in ["kz_tower", "KZ_Tower2"] {
        h.server.change_map(ServerMap::stub(map));
        assert_eq!(h.server.cvar_str("mp_freezetime"), "0", "{map}");
        assert_eq!(h.server.cvar_str("mp_roundtime"), "9", "{map}");
    }
    h.server.change_map(ServerMap::stub("de_tower"));
    assert_eq!(h.server.cvar_str("mp_freezetime"), "6");
    assert_eq!(h.server.cvar_str("mp_roundtime"), "5");

    // Switched off in the middle of a map: that map still gives its settings back.
    h.server.change_map(ServerMap::stub("kz_tower"));
    h.server.set_cvar("sv_map_kind_cfg", "0");
    h.server.change_map(ServerMap::stub("kz_tower"));
    assert_eq!(h.server.cvar_str("mp_freezetime"), "6");
}

#[test]
fn what_an_admin_changed_meanwhile_stays() {
    let (mut h, _) = server(&[KZ]);
    h.server.set_cvar("sv_map_kind_cfg", "1");
    h.server.change_map(ServerMap::stub("kz_tower"));
    h.server.set_cvar("mp_roundtime", "3");
    h.server.change_map(ServerMap::stub("de_tower"));
    assert_eq!(h.server.cvar_str("mp_roundtime"), "3");
    assert_eq!(h.server.cvar_str("mp_freezetime"), "6");
}

#[test]
fn the_file_of_the_one_map_comes_after_the_one_of_its_kind() {
    let (mut h, _) = server(&[
        KZ,
        ("maps/kz_tower_load.cfg", "mp_roundtime 7\n"),
        ("maps/kz_tower_unload.cfg", "mp_roundtime 4\n"),
        ("configs/maps/bkz.cfg", "exec configs/maps/kz.cfg\n"),
    ]);
    h.server.set_cvar("sv_map_kind_cfg", "1");
    h.server.change_map(ServerMap::stub("kz_tower"));
    assert_eq!(h.server.cvar_str("mp_roundtime"), "7");
    assert_eq!(h.server.cvar_str("mp_freezetime"), "0");
    // A kind that runs the file of another one, and is undone as well.
    h.server.change_map(ServerMap::stub("bkz_tower"));
    assert_eq!(h.server.cvar_str("mp_roundtime"), "9");
    h.server.change_map(ServerMap::stub("de_tower"));
    assert_eq!(h.server.cvar_str("mp_roundtime"), "4");
    assert_eq!(h.server.cvar_str("mp_freezetime"), "6");
}

/// The config of a listen server runs for every map, after everything else.
#[test]
fn it_wins_over_the_config_of_a_listen_server_that_turns_it_on() {
    let (mut h, _) = server(&[
        KZ,
        (
            "listenserver.cfg",
            "sv_map_kind_cfg 1\nmp_freezetime 3\nmp_roundtime 2\n",
        ),
        ("maps/kz_tower_load.cfg", "mp_roundtime 7\n"),
    ]);
    h.server.set_listen_server(true);
    h.server.change_map(ServerMap::stub("kz_tower"));
    assert_eq!(h.server.cvar_str("mp_freezetime"), "0");
    assert_eq!(h.server.cvar_str("mp_roundtime"), "7");
    h.server.change_map(ServerMap::stub("de_tower"));
    assert_eq!(h.server.cvar_str("mp_freezetime"), "3");
    assert_eq!(h.server.cvar_str("mp_roundtime"), "2");
}

/// Names from strangers must not lead anywhere else.
#[test]
fn only_letters_and_digits_make_a_kind() {
    let (mut h, asked) = server(&[KZ]);
    h.server.set_cvar("sv_map_kind_cfg", "1");
    for map in ["_kz", "..", "a.b_c", "k-z_1", ""] {
        h.server.change_map(ServerMap::stub(map));
    }
    let asked = asked.lock().unwrap();
    assert!(
        !asked.iter().any(|f| f.starts_with("configs/")),
        "{asked:?}"
    );
}
