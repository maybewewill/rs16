//! What the game precaches, as the client's resource list shows it. The orders are those of the
//! original (the golden capture of the original server, read 2026-11-22): the index a sound or a
//! model has on the wire is its place in the precache order.

mod common;

use common::{Bench, command, entity, join, run_cmd, stub_spawns};
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::messages::{ResourceEntry, SvcMessage};
use cs_proto48::usermsg::CsUserMsg;

fn resources(b: &Bench) -> Vec<ResourceEntry> {
    b.probe
        .messages()
        .iter()
        .find_map(|m| match m {
            SvcMessage::ResourceList { resources, .. } => Some(resources.clone()),
            _ => None,
        })
        .expect("the probe was sent the resource list")
}

fn index_of(list: &[ResourceEntry], res_type: u8, name: &str) -> u16 {
    list.iter()
        .find(|r| r.res_type == res_type && r.filename == name)
        .unwrap_or_else(|| panic!("{name} (type {res_type}) is not in the resource list"))
        .index
}

const SOUND: u8 = 0;
const MODEL: u8 = 2;
const GENERIC: u8 = 4;

/// The sounds, models and generic files the original sends and this game did not: the
/// kevlar pickup sound opens the sound table (`item_suit`), the HUD and Geiger sounds, the scope
/// textures, `BotPrecache` (vanilla calls it with no bot around), the speaker icon of the voice
/// manager and the C4's own resources.
#[test]
fn the_resources_the_original_server_precaches_are_there() {
    let b = Bench::stub(stub_spawns());
    let list = resources(&b);
    // `CItemSuit::Precache` is the first precache of the first item: sound 1.
    assert_eq!(index_of(&list, SOUND, "items/tr_kevlar.wav"), 1);
    // ... and `CItemBattery::Precache` gives the second sound.
    assert_eq!(index_of(&list, SOUND, "items/gunpickup2.wav"), 2);
    for name in [
        "common/wpn_hudoff.wav",
        "common/wpn_select.wav",
        "common/wpn_denyselect.wav",
        "player/geiger6.wav",
        "player/geiger1.wav",
        "buttons/bell1.wav",
        "buttons/lightswitch2.wav",
        "ambience/quail1.wav",
        "events/tutor_msg.wav",
        "events/task_complete.wav",
        "weapons/c4_click.wav",
    ] {
        index_of(&list, SOUND, name);
    }
    for name in [
        "sprites/voiceicon.spr",
        "sprites/smoke.spr",
        "models/v_c4.mdl",
    ] {
        index_of(&list, MODEL, name);
    }
    for name in [
        "sprites/scope_arc.tga",
        "sprites/scope_arc_nw.tga",
        "sprites/scope_arc_ne.tga",
        "sprites/scope_arc_sw.tga",
    ] {
        index_of(&list, GENERIC, name);
    }
}

/// The order that matters for the indices clients use: the speaker icon comes before the weapons
/// (`InstallGameRules` runs `CVoiceGameMgr::Init`), the C4's view model sits between the
/// grenades' and its own world model, the grenades' world models are `ClientPrecache`'s (after
/// the player models), `sprites/smoke.spr` follows the bullet smoke sprites, and the sounds of
/// `BotPrecache` come right before `common/null.wav`.
#[test]
fn the_precache_order_is_the_originals() {
    let b = Bench::stub(stub_spawns());
    let list = resources(&b);
    let model = |n: &str| index_of(&list, MODEL, n);
    let sound = |n: &str| index_of(&list, SOUND, n);
    assert!(model("sprites/voiceicon.spr") < model("models/w_kevlar.mdl"));
    assert_eq!(model("models/v_c4.mdl") + 1, model("models/w_backpack.mdl"));
    assert_eq!(
        model("models/shield/v_shield_smokegrenade.mdl") + 1,
        model("models/v_c4.mdl")
    );
    assert!(model("models/player.mdl") < model("models/w_flashbang.mdl"));
    assert!(model("models/w_flashbang.mdl") > model("models/p_knife.mdl"));
    assert_eq!(
        model("sprites/rifle_smoke3.spr") + 1,
        model("sprites/smoke.spr")
    );
    assert_eq!(model("sprites/smoke.spr") + 1, model("models/hgibs.mdl"));
    assert_eq!(sound("buttons/bell1.wav") + 11, sound("common/null.wav"));
    // `WeaponsPrecache`'s sounds, in the source's order: the explosion debris, the grenades, the
    // bullets, the dropped weapon.
    assert_eq!(
        sound("weapons/debris1.wav") + 6,
        sound("weapons/bullet_hit1.wav")
    );
    assert_eq!(
        sound("weapons/bullet_hit2.wav") + 1,
        sound("items/weapondrop1.wav")
    );
    // The armoury's models are its entities' to precache, not `WeaponsPrecache`'s: this map has
    // none, so the grenades' `w_` models come once, from `ClientPrecache`.
    assert!(model("models/player.mdl") < model("models/w_hegrenade.mdl"));
}

/// `CBreakable::Precache` (func_break.cpp): a metal breakable with a gib model of its own
/// precaches the metal's bust and hurt sounds and the map's model, not the material's.
#[test]
fn a_metal_breakable_precaches_its_sounds_and_the_models_of_the_map() {
    let b = Bench::stub(vec![
        entity(&[("classname", "worldspawn")]),
        entity(&[
            ("classname", "func_breakable"),
            ("model", "*1"),
            ("material", "2"),
            ("gibmodel", "models/mil_crategibs.mdl"),
        ]),
    ]);
    let list = resources(&b);
    let bust = index_of(&list, SOUND, "debris/bustmetal1.wav");
    assert_eq!(index_of(&list, SOUND, "debris/bustmetal2.wav"), bust + 1);
    assert_eq!(index_of(&list, SOUND, "debris/metal1.wav"), bust + 2);
    assert_eq!(index_of(&list, SOUND, "debris/metal3.wav"), bust + 4);
    index_of(&list, MODEL, "models/mil_crategibs.mdl");
    assert!(
        !list
            .iter()
            .any(|r| r.filename == "models/metalplategibs.mdl"),
        "the map's `gibmodel` replaces the material's"
    );
}

fn bench_with_briefings(map_name: &str, files: &[&str]) -> Bench {
    let files: Vec<_> = files.iter().map(|f| (*f, "briefing")).collect();
    let world = vec![entity(&[("classname", "worldspawn")])];
    bench_with_texts(map_name, &files, world)
}

fn bench_with_texts(
    map_name: &str,
    files: &[(&str, &str)],
    entities: Vec<cs_assets::bsp::Entity>,
) -> Bench {
    let files = files
        .iter()
        .map(|(f, t)| (f.to_string(), t.as_bytes().to_vec()));
    let vfs = cs_vfs::Vfs::from_memory(files);
    let mut game = cs_game::CsGame::new();
    game.load_motd(&vfs);
    let map = cs_engine::ServerMap::stub_with_entities(map_name, entities);
    let cfg = cs_engine::ServerConfig {
        max_clients: 2,
        max_edicts: 256,
        ..Default::default()
    };
    Bench::with_game(map, cfg, &[], true, &[], game)
}

/// `CWorld::Spawn`: the map's briefing, else `maps/default.txt`, is a generic resource. The
/// names `Vfs` lists are lower case and the map's may not be.
#[test]
fn the_map_briefing_or_the_default_one_is_precached() {
    let b = bench_with_briefings("Test", &["maps/test.txt", "maps/default.txt"]);
    let list = resources(&b);
    index_of(&list, GENERIC, "maps/Test.txt");
    assert!(!list.iter().any(|r| r.filename == "maps/default.txt"));
    let b = bench_with_briefings("other", &["maps/default.txt"]);
    index_of(&resources(&b), GENERIC, "maps/default.txt");
    // An empty one does not count.
    let texts = [("maps/other.txt", ""), ("maps/default.txt", "text")];
    let world = vec![entity(&[("classname", "worldspawn")])];
    let b = bench_with_texts("other", &texts, world);
    index_of(&resources(&b), GENERIC, "maps/default.txt");
    let b = bench_with_briefings("other", &[]);
    assert!(
        !resources(&b)
            .iter()
            .any(|r| r.res_type == GENERIC && r.filename.starts_with("maps/"))
    );
}

/// A `func_breakable` with no `material` is glass, one with a bad `material` is wood
/// (`CBreakable::KeyValue`, `Precache`), each with the gibs of its material.
#[test]
fn a_breakable_defaults_to_glass_and_a_bad_material_is_wood() {
    let brk = |extra: &[(&str, &str)]| {
        let mut keys = vec![("classname", "func_breakable"), ("model", "*1")];
        keys.extend_from_slice(extra);
        Bench::stub(vec![entity(&[("classname", "worldspawn")]), entity(&keys)])
    };
    let list = resources(&brk(&[]));
    index_of(&list, SOUND, "debris/bustglass1.wav");
    index_of(&list, MODEL, "models/glassgibs.mdl");
    let list = resources(&brk(&[("material", "42")]));
    index_of(&list, SOUND, "debris/bustcrate1.wav");
    index_of(&list, MODEL, "models/woodgibs.mdl");
}

/// `showbriefing` (mp.dll `0x100623ef`): the text of the map comes as a text menu in pieces of 50
/// bytes, at most 510 of them. A fire button (`0x1009c649`) or the next life (`0x100a0584`) takes
/// it away.
#[test]
fn the_briefing_command_shows_the_text_of_the_map_until_a_fire_button_is_pressed() {
    let menus = |b: &Bench| -> Vec<(u16, i8, bool, String)> {
        let menu = |m| match m {
            CsUserMsg::ShowMenu {
                keys_bitmask,
                display_time,
                multipart,
                text,
            } => Some((keys_bitmask, display_time, multipart, text)),
            _ => None,
        };
        b.messages().into_iter().filter_map(menu).collect()
    };
    let press = |b: &mut Bench, buttons: u16| {
        b.run(move |game, eng| {
            let cmd = GoldSrcUserCmd {
                msec: 10,
                buttons,
                ..Default::default()
            };
            run_cmd(game, eng, 0, &cmd, 0);
        });
        b.step(10);
    };
    let text = "0123456789".repeat(12) + "end";
    let texts = [("maps/test.txt", text.as_str())];
    let world = || {
        let mut all = vec![entity(&[("classname", "worldspawn")])];
        all.extend(stub_spawns());
        all
    };
    let mut b = bench_with_texts("test", &texts, world());
    b.probe.clear_messages();
    command(&mut b, 0, "showbriefing");
    b.step(10);
    assert_eq!(menus(&b), [], "without a team there is nothing");
    join(&mut b, 0, 2, 1);
    b.step(20);
    b.probe.clear_messages();
    command(&mut b, 0, "showbriefing");
    b.step(10);
    let piece = |from: usize, to: usize| (0xffff, -1, to - from == 50, text[from..to].to_string());
    assert_eq!(menus(&b), [piece(0, 50), piece(50, 100), piece(100, 123)]);
    b.probe.clear_messages();
    let closed = (0, 0, false, String::new());
    b.step(10);
    assert_eq!(menus(&b), []);
    press(&mut b, 1 << 11);
    assert_eq!(menus(&b), std::slice::from_ref(&closed));
    press(&mut b, 1);
    assert_eq!(menus(&b), [closed], "it is closed only once");

    let long = "x".repeat(600);
    let mut b = bench_with_texts("test", &[("maps/test.txt", &long)], world());
    join(&mut b, 0, 2, 1);
    b.step(20);
    b.probe.clear_messages();
    command(&mut b, 0, "showbriefing");
    b.step(10);
    let sizes: Vec<_> = menus(&b).iter().map(|m| (m.2, m.3.len())).collect();
    let mut expected = vec![(true, 50); 10];
    expected.push((false, 10));
    assert_eq!(sizes, expected);
}
