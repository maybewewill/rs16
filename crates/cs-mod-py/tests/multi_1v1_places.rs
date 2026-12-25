//! The places `multi_1v1.py` gives the sixteen arenas of a full server, with `CS16_GAMEDIR` set
//! on every `de_` map of the game.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use cs_assets::bsp::{BspMap, Entity};
use cs_cvar::CVarRegistry;
use cs_engine::{Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_mod_api::services::SharedPlatformServices;
use cs_mod_api::{HookId, HookPhase};
use cs_mod_host::natives::{ActiveEvent, ClientSnap, EngineOp, EngineSnapshot, EntitySnap};
use cs_mod_host::runtime::{ModExecContext, ModInstance};
use cs_mod_host::{ModdedGame, ServerModHost, load_package_dir};
use cs_mod_py::{PyModInstance, synthesize_manifest_from_py};
use cs_proto48::delta::DeltaRegistry;
use cs_transport::LoopbackHub;
use cs_vfs::{Vfs, VfsConfig};
use glam::Vec3;

#[path = "../../cs-mod-host/tests/place_truth/mod.rs"]
mod place_truth;
use place_truth::{Truth, apart, b, box_bsp, snapshot_of, yard};

const PLAYERS: u8 = 32;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// The places of one round start of a full server, by slot, and the fuel it took.
fn round_start(mut snap: EngineSnapshot) -> (BTreeMap<u8, Vec3>, u64, u64) {
    let path = repo_root().join("mods/gamemodes/multi_1v1.py");
    let src = std::fs::read_to_string(path).expect("multi_1v1.py");
    let manifest = synthesize_manifest_from_py("multi_1v1", "multi_1v1.py", &src).expect("meta");
    let fuel = manifest.fuel_per_frame;
    let mut inst = PyModInstance::from_source(
        "multi_1v1",
        "multi_1v1.py",
        &src,
        manifest.permissions,
        manifest.max_memory_bytes,
    )
    .expect("load");
    inst.configure_v2(SharedPlatformServices::new(), Vec::new(), None);

    snap.max_clients = PLAYERS;
    snap.clients.clear();
    for slot in 0..PLAYERS {
        snap.entities.insert(
            u16::from(slot) + 1,
            EntitySnap {
                index: u16::from(slot) + 1,
                serial: 0,
                classname: "player".to_string(),
                origin: [0.0; 3],
                velocity: [0.0; 3],
                health: 100.0,
                flags: 0,
            },
        );
        snap.clients.push(ClientSnap {
            slot,
            active: true,
            name: format!("P{slot}"),
            health: 100.0,
            max_health: 100.0,
            team: 1 + slot % 2,
            alive: true,
            steamid: format!("STEAM_0:0:{slot}"),
            ..ClientSnap::default()
        });
    }

    let storage = BTreeMap::new();
    inst.call_init(&ModExecContext {
        snapshot: &snap,
        event: &ActiveEvent::default(),
        storage: &storage,
        fuel_budget: fuel,
        live: None,
    })
    .expect("init");
    let out = inst
        .call_hook(
            HookId::RoundStart,
            HookPhase::Post,
            &ModExecContext {
                snapshot: &snap,
                event: &ActiveEvent {
                    i32_args: [1, 0, 0, 0, 0, 0],
                    ..Default::default()
                },
                storage: &storage,
                fuel_budget: fuel,
                live: None,
            },
        )
        .expect("round start");
    let mut places = BTreeMap::new();
    for op in &out.ops {
        if let EngineOp::SetOrigin { index, origin } = op {
            places.insert(*index as u8 - 1, Vec3::from_array(*origin));
        }
    }
    (places, out.fuel_used, fuel)
}

/// Every place is sound and nobody stands in anybody.
fn judge(map: &str, truth: &Truth, places: &BTreeMap<u8, Vec3>) -> (Vec<String>, f32) {
    let mut faults = Vec::new();
    if places.len() != usize::from(PLAYERS) {
        faults.push(format!("{map}: {} players placed", places.len()));
    }
    let all: Vec<Vec3> = places.values().copied().collect();
    let mut closest = f32::MAX;
    for (i, &p) in all.iter().enumerate() {
        for why in truth.faults(p) {
            faults.push(format!("{map} {p}: {why}"));
        }
        for &q in &all[i + 1..] {
            if !apart(p, q) {
                faults.push(format!("{map}: players overlap at {p} and {q}"));
            }
            if (p.z - q.z).abs() < 72.0 {
                closest = closest.min((p - q).truncate().length());
            }
        }
    }
    (faults, closest)
}

#[test]
fn a_full_server_gets_sound_arenas_on_a_generated_map() {
    // Four spawn points a side: the other places are found beside them.
    let (bsp, entities) = yard();
    let snap = snapshot_of(&bsp, &entities);
    let truth = Truth::new(snap.collision.clone().expect("collision"), &entities);
    let (places, used, fuel) = round_start(snap);
    let (faults, _) = judge("yard", &truth, &places);
    assert!(faults.is_empty(), "{faults:#?}");
    assert!(used < fuel / 2, "fuel {used}");
}

#[test]
fn arenas_without_room_keep_their_spawns_and_nobody_is_put_on_them() {
    // A closet of a map with one spawn point a side. Everybody stands at its middle.
    let solids = vec![
        b(-192.0, -192.0, -64.0, 192.0, 192.0, 0.0),
        b(-192.0, -192.0, 0.0, -160.0, 192.0, 256.0),
        b(160.0, -192.0, 0.0, 192.0, 192.0, 256.0),
        b(-160.0, -192.0, 0.0, 160.0, -160.0, 256.0),
        b(-160.0, 160.0, 0.0, 160.0, 192.0, 256.0),
    ];
    let entities: Vec<Entity> = [
        ("info_player_deathmatch", "-100 0 37"),
        ("info_player_start", "100 0 37"),
    ]
    .iter()
    .map(|&(class, origin)| Entity::from_pairs([("classname", class), ("origin", origin)]))
    .collect();
    let snap = snapshot_of(&box_bsp(&solids, &[]), &entities);
    let (places, _, _) = round_start(snap);
    assert!(!places.is_empty() && places.len() < usize::from(PLAYERS));
    assert_eq!(places.len() % 2, 0, "half an arena moved");
    let stayed = Vec3::ZERO;
    let all: Vec<Vec3> = places.values().copied().collect();
    for (i, &p) in all.iter().enumerate() {
        assert!(apart(p, stayed), "{p} is where others stayed");
        assert!(all[i + 1..].iter().all(|&q| apart(p, q)), "overlap at {p}");
    }
}

#[test]
fn every_arena_has_two_sound_places() {
    let Some(dir) = std::env::var_os("CS16_GAMEDIR") else {
        return;
    };
    let vfs = Vfs::discover(None, VfsConfig::default()).expect("CS16_GAMEDIR");
    let mut maps: Vec<String> = std::fs::read_dir(PathBuf::from(dir).join("cstrike/maps"))
        .expect("cstrike/maps")
        .filter_map(|f| f.ok()?.file_name().into_string().ok())
        .filter_map(|f| Some(f.strip_suffix(".bsp")?.to_string()))
        .filter(|f| f.starts_with("de_"))
        .collect();
    maps.sort();
    assert!(!maps.is_empty());

    let mut faults = Vec::new();
    for map in &maps {
        let bsp = BspMap::load(&vfs, map).unwrap_or_else(|e| panic!("{map}: {e:?}"));
        let raw = vfs
            .read_bytes(&format!("maps/{map}.bsp"))
            .expect("map file");
        let entities = bsp.entities.clone();
        let server_map = ServerMap::from_bsp(map, &raw, Arc::new(bsp)).expect("BSP header");

        // The host's own view of the map; it takes one only for a server with a mod.
        let mut host = ServerModHost::new();
        host.load_package(load_package_dir(&repo_root().join("mods/gamemodes/retakes")).unwrap())
            .unwrap();
        let mut server = Server::new(
            ServerConfig {
                max_clients: PLAYERS,
                ..ServerConfig::default()
            },
            server_map,
            ModdedGame::new(CsGame::new(), host),
            DeltaRegistry::cs16_default(),
            CVarRegistry::new_with_defaults(),
        );
        let mut hub = LoopbackHub::new();
        for i in 1..20 {
            server.frame(&mut hub, f64::from(i) * 0.01);
        }
        let snap = EngineSnapshot::clone(&server.game_mut().host.latest_snapshot());
        let truth = Truth::new(snap.collision.clone().expect("collision"), &entities);
        let spawns: Vec<Vec3> = snap
            .entities
            .values()
            .filter(|e| {
                matches!(
                    e.classname.as_str(),
                    "info_player_start" | "info_player_deathmatch"
                )
            })
            .map(|e| Vec3::from_array(e.origin))
            .collect();

        let (places, used, fuel) = round_start(snap);
        let (found, closest) = judge(map, &truth, &places);
        faults.extend(found);
        let all: Vec<Vec3> = places.values().copied().collect();
        // Slots are paired in order: 0 and 1 are arena one.
        let mut duel = f32::MAX;
        let mut arenas = 0;
        for a in 0..PLAYERS / 2 {
            if let (Some(p), Some(q)) = (places.get(&(a * 2)), places.get(&(a * 2 + 1))) {
                arenas += 1;
                duel = duel.min(p.distance(*q));
            }
        }
        let added = all
            .iter()
            .filter(|p| spawns.iter().all(|s| (**p - *s).truncate().length() > 8.0))
            .count();
        println!(
            "{map:14} spawns {:2} | arenas {arenas:2}, places {:2} ({added:2} beside the spawns), \
             closest two {closest:3.0}, shortest duel {duel:4.0} | fuel {used} of {fuel}",
            spawns.len(),
            all.len(),
        );
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
