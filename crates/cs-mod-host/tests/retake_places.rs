//! The places the shipped `retakes` plugin gives a full server: on a generated map, and with
//! `CS16_GAMEDIR` set on every `de_` map of the game.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use cs_assets::bsp::{BspMap, Entity};
use cs_cvar::CVarRegistry;
use cs_engine::{Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_mod_api::services::SharedPlatformServices;
use cs_mod_api::{HookId, HookPhase, WalkSpot};
use cs_mod_host::natives::{ActiveEvent, ClientSnap, EngineOp, EngineSnapshot, EntitySnap};
use cs_mod_host::places::{BrushKind, PlaceWorld};
use cs_mod_host::runtime::{ModExecContext, ModRuntime, WasmiRuntime};
use cs_mod_host::{ModdedGame, ServerModHost, load_package_dir};
use cs_proto48::delta::DeltaRegistry;
use cs_transport::LoopbackHub;
use cs_vfs::{Vfs, VfsConfig};
use glam::Vec3;

mod place_truth;
use place_truth::{Truth, apart, b, box_bsp, snapshot_of, yard};

const PLAYERS: u8 = 32;
const ROUNDS: i32 = 24;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[derive(Default)]
struct SiteRun {
    bomb: Option<Vec3>,
    t: BTreeMap<String, (Vec3, f32)>,
    ct: BTreeMap<String, (Vec3, f32)>,
}

struct Run {
    sites: [SiteRun; 2],
    most_fuel: u64,
    faults: Vec<String>,
}

/// Plays `ROUNDS` round starts of a full server through the plugin's shipped `server.wasm`.
fn run_plugin(mut snap: EngineSnapshot, map: &str) -> Run {
    let services = SharedPlatformServices::new();
    let pkg = load_package_dir(&repo_root().join("mods/gamemodes/retakes")).expect("retakes");
    let fuel = pkg.manifest.fuel_per_frame;
    let mut inst = WasmiRuntime::new()
        .instantiate(
            "retakes",
            &pkg.server_wasm.expect("server.wasm"),
            pkg.manifest.permissions,
            pkg.manifest.max_memory_bytes,
        )
        .expect("instantiate");
    inst.configure_v2(services, pkg.manifest.http_hosts, None);

    snap.max_clients = PLAYERS;
    snap.map_name = map.to_string();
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
            team: if slot < 14 { 1 } else { 2 },
            alive: true,
            ..ClientSnap::default()
        });
    }

    let mut storage = BTreeMap::new();
    let mut call = |snap: &EngineSnapshot, hook: Option<HookId>, ev: ActiveEvent| {
        let ctx = ModExecContext {
            snapshot: snap,
            event: &ev,
            storage: &storage,
            fuel_budget: fuel,
            live: None,
        };
        let out = match hook {
            Some(hook) => inst.call_hook(hook, HookPhase::Post, &ctx),
            None => inst.call_init(&ctx),
        }
        .expect("plugin call");
        for (key, value) in &out.storage_writes {
            match value {
                Some(value) => storage.insert(key.clone(), value.clone()),
                None => storage.remove(key),
            };
        }
        out
    };
    call(&snap, None, ActiveEvent::default());
    let activated = call(
        &snap,
        Some(HookId::ServerActivate),
        ActiveEvent {
            str_args: [map.to_string(), String::new(), String::new()],
            ..Default::default()
        },
    );

    let mut run = Run {
        sites: Default::default(),
        most_fuel: activated.fuel_used,
        faults: Vec::new(),
    };
    for round in 1..=ROUNDS {
        let out = call(
            &snap,
            Some(HookId::RoundStart),
            ActiveEvent {
                i32_args: [round, 0, 0, 0, 0, 0],
                ..Default::default()
            },
        );
        run.most_fuel = run.most_fuel.max(out.fuel_used);
        let site = &mut run.sites[usize::from(round % 2 == 0)];
        let mut moved = BTreeMap::new();
        let mut yaws = BTreeMap::new();
        for op in &out.ops {
            match op {
                EngineOp::SetOrigin { index, origin } => {
                    moved.insert(*index, Vec3::from_array(*origin));
                }
                EngineOp::SetAngles { index, angles } => {
                    yaws.insert(*index, angles[1]);
                }
                EngineOp::SetPlayerTeam { slot, team, .. } => {
                    snap.clients[usize::from(*slot)].team = *team as u8;
                }
                EngineOp::ServerExec { line } if line.starts_with("csmod_plant_c4") => {
                    let mut v = line.split(' ').skip(1).filter_map(|v| v.parse().ok());
                    let mut next = || v.next().unwrap_or(0.0);
                    site.bomb = Some(Vec3::new(next(), next(), next()));
                }
                _ => {}
            }
        }
        if moved.len() != usize::from(PLAYERS) {
            run.faults
                .push(format!("round {round}: {} players placed", moved.len()));
        }
        let all: Vec<Vec3> = moved.values().copied().collect();
        for (i, a) in all.iter().enumerate() {
            if all[i + 1..].iter().any(|b| !apart(*a, *b)) {
                run.faults
                    .push(format!("round {round}: players overlap at {a}"));
            }
        }
        for (index, at) in moved {
            let yaw = yaws.get(&index).copied().unwrap_or(f32::NAN);
            let list = if snap.clients[usize::from(index) - 1].team == 1 {
                &mut site.t
            } else {
                &mut site.ct
            };
            list.insert(format!("{at}"), (at, yaw));
        }
    }
    run
}

/// One line of the table, and what misses a criterion.
fn judge(map: &str, truth: &Truth, snap: &EngineSnapshot, run: &Run) -> (String, Vec<String>) {
    let mut faults = run.faults.clone();
    let mut line = format!("{map:14} sites {}", truth.sites.len());
    let world = PlaceWorld::new(&truth.coll, &snap.boxes);
    let eye = Vec3::Z * 17.0;
    let mut used = BTreeSet::new();
    for (name, site) in ["A", "B"].iter().zip(&run.sites) {
        let Some(bomb) = site.bomb else {
            faults.push(format!("{name}: no bomb"));
            continue;
        };
        for why in truth.faults(bomb) {
            faults.push(format!("{name} bomb {bomb}: {why}"));
        }
        let Some(k) = truth.sites.iter().position(|boxes| {
            boxes.iter().any(|(mins, maxs)| {
                let feet = bomb.z - 36.0;
                (mins.x - 1.0..=maxs.x + 1.0).contains(&bomb.x)
                    && (mins.y - 1.0..=maxs.y + 1.0).contains(&bomb.y)
                    && (mins.z - 40.0..=maxs.z + 8.0).contains(&feet)
            })
        }) else {
            faults.push(format!("{name}: bomb {bomb} is outside every bomb target"));
            continue;
        };
        used.insert(k);
        let (mins, maxs) = truth.sites[k].iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(a, b), (mins, maxs)| (a.min(*mins), b.max(*maxs)),
        );
        let walk = world.walk_area(mins, maxs, 4000.0);
        let on_foot = |p: Vec3| {
            walk.iter()
                .filter(|s| {
                    let d = Vec3::from_array(s.origin) - p;
                    d.truncate().length() < 24.0 && d.z.abs() < 24.0
                })
                .map(|s| s.distance)
                .min_by(f32::total_cmp)
        };
        let (mut far_t, mut near_ct, mut far_ct, mut seen) = (0.0f32, f32::MAX, 0.0f32, 0);
        for (team, list) in [("T", &site.t), ("CT", &site.ct)] {
            for &(p, yaw) in list.values() {
                let mut why = truth.faults(p);
                let (sin, cos) = yaw.to_radians().sin_cos();
                if !truth.sees(p + eye, p + eye + Vec3::new(cos, sin, 0.0) * 40.0) {
                    why.push("looks at a wall");
                }
                match on_foot(p) {
                    None => why.push("no way on foot to the site"),
                    Some(d) if team == "T" => {
                        far_t = far_t.max(d);
                        if d > 600.0 {
                            why.push("terrorist far from the site");
                        }
                    }
                    Some(d) => {
                        near_ct = near_ct.min(d);
                        far_ct = far_ct.max(d);
                        if !(600.0..=1800.0).contains(&d) {
                            why.push("counter-terrorist walk out of 600..1800");
                        }
                        if truth.sees(bomb + eye, p + eye) {
                            seen += 1;
                        }
                    }
                }
                for why in why {
                    faults.push(format!("{name} {team} {p}: {why}"));
                }
            }
        }
        if seen > 0 {
            faults.push(format!("{name}: {seen} counter-terrorists see the bomb"));
        }
        let _ = write!(
            line,
            " | {name}: T {:2} (walk <= {far_t:4.0}) CT {:2} (walk {near_ct:4.0}..{far_ct:4.0}, \
             {seen} see it)",
            site.t.len(),
            site.ct.len(),
        );
    }
    if used.len() != truth.sites.len().min(2) {
        faults.push("both rounds used one site".to_string());
    }
    let _ = write!(line, " | fuel {}", run.most_fuel);
    (line, faults)
}

#[test]
fn walk_area_goes_through_the_doorways_and_round_the_crate() {
    let (bsp, entities) = yard();
    let snap = snapshot_of(&bsp, &entities);
    let world = PlaceWorld::new(snap.collision.as_deref().unwrap(), &snap.boxes);

    // On the floor, on the crate, in the wall, in the hurt trigger.
    assert!(world.stand(Vec3::new(650.0, 650.0, 80.0), 64.0).is_some());
    assert!(world.stand(Vec3::new(752.0, 752.0, 80.0), 8.0).is_none());
    assert!(world.stand(Vec3::new(0.0, 0.0, 37.0), 64.0).is_none());
    assert!(world.stand(Vec3::new(-650.0, 860.0, 80.0), 64.0).is_none());

    let spots = world.walk_area(
        Vec3::new(600.0, 600.0, 0.0),
        Vec3::new(900.0, 900.0, 96.0),
        3000.0,
    );
    let at = |x: f32, y: f32| {
        spots
            .iter()
            .filter(|s| (s.origin[0] - x).hypot(s.origin[1] - y) < 24.0 && s.origin[2] < 50.0)
            .map(|s| s.distance)
            .min_by(f32::total_cmp)
    };
    // Straight through the doorway at x = 736 ...
    let south = at(736.0, -600.0).expect("south of the wall");
    assert!((1150.0..1600.0).contains(&south), "{south}");
    // ... and the long way round behind the middle of the wall.
    let behind = at(0.0, -200.0).expect("behind the wall");
    assert!(behind > 1400.0, "{behind}");
    for (i, spot) in spots.iter().enumerate() {
        assert!(spot.parent < i as i32);
        assert!(!(-32.0..32.0).contains(&spot.origin[1]) || spot.origin[0].abs() > 650.0);
    }

    // Fewer of them, all over the same area.
    let far = |a: &WalkSpot, b: &WalkSpot| {
        Vec3::from_array(a.origin).distance(Vec3::from_array(b.origin))
    };
    let few = world.walk_area_apart(
        Vec3::new(600.0, 600.0, 0.0),
        Vec3::new(900.0, 900.0, 96.0),
        3000.0,
        160.0,
    );
    assert!(few.len() * 10 < spots.len());
    for (i, spot) in few.iter().enumerate() {
        assert!(few[..i].iter().all(|other| far(other, spot) >= 160.0));
        assert!(spot.parent < i as i32 && (spot.parent >= 0) == (i > 0 && spot.distance > 0.0));
    }
    let covered = |spot: &WalkSpot| few.iter().any(|other| far(other, spot) < 160.0);
    assert!(spots.iter().all(covered));
}

#[test]
fn a_full_server_gets_sound_places_on_a_generated_map() {
    let (bsp, entities) = yard();
    let snap = snapshot_of(&bsp, &entities);
    let truth = Truth::new(snap.collision.clone().unwrap(), &entities);
    assert_eq!(truth.sites.len(), 2);
    // The check sees what it has to.
    assert_eq!(truth.faults(Vec3::new(752.0, 752.0, 37.0)), ["in solid"]);
    assert_eq!(
        truth.faults(Vec3::new(-650.0, 860.0, 37.0)),
        ["in trigger_hurt"]
    );
    assert_eq!(truth.faults(Vec3::new(400.0, 400.0, 100.0)), ["no floor"]);

    let run = run_plugin(snap.clone(), "de_yard");
    let (line, faults) = judge("de_yard", &truth, &snap, &run);
    println!("{line}");
    assert!(faults.is_empty(), "{faults:#?}");
    assert!(run.most_fuel < 8_000_000, "fuel {}", run.most_fuel);
}

/// A floor and four walls `half` from the middle.
fn walled(half: f32) -> Vec<(Vec3, Vec3)> {
    let out = half + 32.0;
    vec![
        b(-out, -out, -64.0, out, out, 0.0),
        b(-out, -out, 0.0, -half, out, 256.0),
        b(half, -out, 0.0, out, out, 256.0),
        b(-half, -out, 0.0, half, -half, 256.0),
        b(-half, half, 0.0, half, out, 256.0),
    ]
}

fn entity(pairs: &[(&str, String)]) -> Entity {
    Entity::from_pairs(pairs.iter().map(|(k, v)| (*k, v.clone())))
}

/// A bomb target for each of the models, from model 1 on.
fn targets(models: usize) -> Vec<Entity> {
    (1..=models)
        .map(|i| {
            entity(&[
                ("classname", "func_bomb_target".to_string()),
                ("model", format!("*{i}")),
            ])
        })
        .collect()
}

#[test]
fn a_wide_open_map_stays_within_the_plugins_fuel() {
    // Nothing to hide behind: every spot is in sight of the site, the most work a plan can be.
    let models = [
        b(600.0, 600.0, 0.0, 900.0, 900.0, 96.0),
        b(-900.0, 600.0, 0.0, -600.0, 900.0, 96.0),
    ];
    let mut entities = targets(2);
    for i in 0..16 {
        let x = i as f32 * 64.0 - 512.0;
        for (class, y) in [
            ("info_player_start", -1900.0),
            ("info_player_deathmatch", 1900.0),
        ] {
            entities.push(entity(&[
                ("classname", class.to_string()),
                ("origin", format!("{x} {y} 37")),
            ]));
        }
    }
    for half in [960.0, 2000.0, 4000.0] {
        let bsp = box_bsp(&walled(half), &models);
        let mut snap = snapshot_of(&bsp, &entities);
        // As many entities besides as a big custom map has.
        for index in 100..2100 {
            snap.entities.insert(
                index,
                EntitySnap {
                    index,
                    serial: 0,
                    classname: "info_target".to_string(),
                    origin: [0.0; 3],
                    velocity: [0.0; 3],
                    health: 0.0,
                    flags: 0,
                },
            );
        }
        let truth = Truth::new(snap.collision.clone().unwrap(), &entities);
        let run = run_plugin(snap.clone(), "de_open");
        let (line, faults) = judge("de_open", &truth, &snap, &run);
        println!("{half}: {line}");
        assert!(run.most_fuel < 9_000_000, "fuel {}", run.most_fuel);
        let faults: Vec<_> = faults
            .iter()
            .filter(|f| !f.contains("see the bomb") && !f.contains("walk out of"))
            .collect();
        assert!(half < 2000.0 || faults.is_empty(), "{faults:#?}");
    }
}

#[test]
fn a_room_sealed_above_the_site_and_a_pillar_in_it() {
    // A closed attic over the site, which the bomb target reaches into.
    let mut solids = walled(400.0);
    solids.push(b(-400.0, -400.0, 128.0, 400.0, 400.0, 144.0));
    solids.push(b(-400.0, -400.0, 256.0, 400.0, 400.0, 272.0));
    let bsp = box_bsp(&solids, &[b(-100.0, -100.0, 0.0, 100.0, 100.0, 200.0)]);
    let snap = snapshot_of(&bsp, &targets(1));
    let world = PlaceWorld::new(snap.collision.as_deref().unwrap(), &snap.boxes);
    let spots = world.walk_area(
        Vec3::new(-100.0, -100.0, 0.0),
        Vec3::new(100.0, 100.0, 200.0),
        2000.0,
    );
    assert!(spots.len() > 100, "{}", spots.len());
    assert!(spots.iter().all(|s| s.origin[2] < 100.0));

    // A target no wider than a pillar and the room a player takes beside it.
    let mut solids = walled(400.0);
    solids.push(b(-32.0, -32.0, 0.0, 32.0, 32.0, 256.0));
    let bsp = box_bsp(&solids, &[b(-48.0, -48.0, 0.0, 48.0, 48.0, 96.0)]);
    let snap = snapshot_of(&bsp, &targets(1));
    let world = PlaceWorld::new(snap.collision.as_deref().unwrap(), &snap.boxes);
    let spots = world.walk_area(
        Vec3::new(-48.0, -48.0, 0.0),
        Vec3::new(48.0, 48.0, 96.0),
        1000.0,
    );
    assert!(spots.len() > 100, "{}", spots.len());
}

#[test]
fn only_glass_that_cannot_break_ends_a_walk() {
    for class in ["func_breakable", "func_door", "func_door_rotating"] {
        assert_eq!(BrushKind::of(class, true, 0, false), BrushKind::Opens);
    }
    let shut = BrushKind::of("func_breakable", true, 0, true);
    assert_eq!(shut, BrushKind::Solid);
}

#[test]
fn every_bomb_map_gets_sound_places() {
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

    let mut table = String::new();
    let mut dump = String::new();
    let mut all_faults = Vec::new();
    for map in &maps {
        let bsp = BspMap::load(&vfs, map).unwrap_or_else(|e| panic!("{map}: {e:?}"));
        let raw = vfs
            .read_bytes(&format!("maps/{map}.bsp"))
            .expect("map file");
        let entities = bsp.entities.clone();
        let server_map = ServerMap::from_bsp(map, &raw, Arc::new(bsp)).expect("BSP header");

        // The host's own view of the map, taken of a server running it.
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

        let run = run_plugin(snap.clone(), map);
        let (line, faults) = judge(map, &truth, &snap, &run);
        let _ = writeln!(table, "{line}");
        for (name, site) in ["A", "B"].iter().zip(&run.sites) {
            let mut put = |kind: &str, p: Vec3, yaw: f32| {
                let _ = writeln!(dump, "{map} {name} {kind} {} {} {} {yaw}", p.x, p.y, p.z);
            };
            if let Some(bomb) = site.bomb {
                put("bomb", bomb, 0.0);
            }
            site.t.values().for_each(|&(p, yaw)| put("T", p, yaw));
            site.ct.values().for_each(|&(p, yaw)| put("CT", p, yaw));
        }
        all_faults.extend(faults.into_iter().map(|f| format!("{map} {f}")));
    }
    println!("{table}");
    println!(
        "{} places, {} faults",
        dump.lines().count(),
        all_faults.len()
    );
    if let Some(out) = std::env::var_os("CS16_PLACES_OUT") {
        std::fs::write(out, &dump).expect("write places");
    }
    assert!(all_faults.is_empty(), "{all_faults:#?}");
}
