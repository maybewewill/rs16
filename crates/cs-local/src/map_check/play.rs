//! A server on the map, with bots of both teams.

use std::collections::BTreeMap;
use std::time::Instant;

use cs_assets::bsp::BspMap;
use cs_engine::consts::FL_ONGROUND;
use cs_engine::{MAX_GENERIC, MAX_LEFT_OUT, MAX_MODELS, MAX_SOUNDS, Server, ServerMap};
use cs_game::CsGame;
use cs_game::player::Team;
use cs_vfs::Vfs;
use glam::Vec3;
use serde_json::Value;

use super::{CheckOptions, Report, Severity, count, files};
use crate::{FRAME_SECS, LocalGame, LocalOptions};

/// What the bots did.
#[derive(Default)]
struct Walk {
    last: Option<Vec3>,
    moved: f32,
    lived: bool,
    /// How often it stood somewhere, and how often the mesh of the bots had nothing there.
    stood: usize,
    lost: usize,
}

pub(super) fn check(
    game: &Vfs,
    map: ServerMap,
    bsp: &BspMap,
    options: &CheckOptions,
    report: &mut Report,
    stage: &mut dyn FnMut(&str),
) {
    let map_name = map.name.clone();
    classes(bsp, report);
    stage("start");
    let start = Instant::now();
    let setup = LocalOptions {
        max_clients: options.max_clients,
        ..LocalOptions::repeatable()
    };
    let mut local = match LocalGame::start_with_map_boxed(map, Some(game.clone()), &setup) {
        Ok(local) => local,
        Err(error) => {
            let text = format!("Nobody can join a server with this map: {error}.");
            report.problem(Severity::Error, "server", text, Vec::new());
            return;
        }
    };
    report.seconds("start_s", start);
    room(local.server(), report);
    files::check_precache(game, &map_name, local.server().precache(), report);
    let most = local.server().cvar_i32("sv_filetransfermaxsize");
    files::check_downloads(game, &map_name, local.server().precache(), most, report);
    let missing = files::missing_wads(game, bsp);
    if !missing.is_empty() && report.problems.iter().any(|p| p.topic == "textures") {
        let text = "Files with textures (.wad) that the map names are missing.";
        report.problem(Severity::Warning, "textures", text, missing);
    }

    // The way the bots take is made anew and stays in the memory.
    local.cs_game_mut().make_bot_nav_at_once();
    let storage = Box::new(cs_platform::MemoryStorage::default());
    cs_game::bots::set_nav_cache_storage(local.cs_game_mut().state_mut(), Some(storage));
    for (name, value) in [
        ("bot_join_after_player", "0".to_string()),
        ("bot_quota", options.bots.to_string()),
    ] {
        local.server_mut().set_cvar(name, &value);
    }
    stage("bots");
    let start = Instant::now();
    // The first frame with bots makes the navigation.
    let mut frames = 0u32;
    while local.server().game().bot_nav_mesh().is_none() && frames < 200 {
        local.step();
        frames += 1;
    }
    report.seconds("nav_s", start);
    navigation(local.server(), report);

    stage("play");
    let begin = Instant::now();
    let mut slowest = 0.0f64;
    let mut walks: BTreeMap<u8, Walk> = BTreeMap::new();
    let first = local.time();
    let total = (options.seconds / FRAME_SECS) as u32;
    for frame in 0..total {
        let at = Instant::now();
        local.step();
        slowest = slowest.max(at.elapsed().as_secs_f64());
        if frame % 25 == 0 {
            watch(local.server(), &mut walks);
        }
        if local.server().map_name() != map_name {
            let text = "The map changed to another one while it was played.";
            report.problem(Severity::Note, "server", text, Vec::new());
            break;
        }
    }
    let spent = begin.elapsed().as_secs_f64();
    let played = local.time() - first;
    report.number("played_s", played.round());
    report.number("frame_us", (spent / f64::from(total.max(1)) * 1e6).round());
    report.number("slowest_ms", (slowest * 1e3).round());
    bots(options, &walks, report);
    tables(local.server(), report);
    traffic(&local, report);
}

/// What compilers, editors and lights of the map's maker leave in it: no game ever reads it.
const TOOL_CLASSES: [&str; 6] = [
    "info_texlights",
    "info_compile_parameters",
    "info_hullshape",
    "info_overview_point",
    "info_detail",
    "light_surface",
];

/// Things of the single player game, which no server of this one ever had.
fn single_player(class: &str) -> bool {
    [
        "monster",
        "ammo_",
        "weapon_",
        "scripted_",
        "aiscripted_",
        "info_node",
        "item_",
    ]
    .iter()
    .any(|start| class.starts_with(start))
}

/// Classes of the map that the game does not know.
fn classes(bsp: &BspMap, report: &mut Report) {
    let mut unknown: BTreeMap<&str, usize> = BTreeMap::new();
    for entity in &bsp.entities {
        let class = entity.classname();
        if cs_game::entity::create_entity(class).is_none() {
            *unknown.entry(class).or_default() += 1;
        }
    }
    unknown.retain(|class, _| !TOOL_CLASSES.contains(class));
    let list = |of_half_life: bool| -> Vec<String> {
        let ours = unknown
            .iter()
            .filter(|(c, _)| single_player(c) == of_half_life);
        ours.map(|(class, n)| format!("{class} x{n}")).collect()
    };
    for (names, what) in [
        (list(true), "of the single player game Half-Life"),
        (list(false), "that no version of this game knows"),
    ] {
        if !names.is_empty() {
            let kinds = count(names.len(), "kind of thing", "kinds of things");
            let text = format!("The map has {kinds} {what}; left out.");
            report.problem(Severity::Note, "entities", text, names);
        }
    }
}

/// How full the server is before the first player comes.
fn room(server: &Server<CsGame>, report: &mut Report) {
    let tables = server.precache();
    let entities = server.edicts().iter_live().count();
    report.number("models", tables.model_names().len());
    report.number("sounds", tables.sound_names().len());
    report.number("files", tables.generic_names().len());
    report.number("entities", entities);
    report.number("entity_places", server.edicts().capacity());
    report.number("baselines", server.baseline_count());
    report.number("first_message", server.init_buffer_len());
    let free = server.edicts().capacity().saturating_sub(entities);
    if free < 100 {
        let text = format!(
            "Only {free} places for things are free after the start; dropped weapons and grenades need them."
        );
        report.problem(Severity::Warning, "limits", text, Vec::new());
    }
}

/// The lists every client gets when it joins. The original stops with an error when one is full,
/// server and client, so such a map never worked there.
fn tables(server: &Server<CsGame>, report: &mut Report) {
    let left_out = server.precache().left_out();
    for (what, most, left_out) in [
        ("models", MAX_MODELS, left_out[0]),
        ("sounds", MAX_SOUNDS, left_out[1]),
        ("files", MAX_GENERIC, left_out[2]),
    ] {
        if !left_out.is_empty() {
            let n = left_out.len();
            let least = if n < MAX_LEFT_OUT { "" } else { "at least " };
            let text = format!(
                "The map needs {least}{n} {what} more than the {most} there is room for. The original game cannot run it at all; here they are missing."
            );
            report.problem(Severity::Error, "limits", text, left_out.to_vec());
        }
    }
}

fn navigation(server: &Server<CsGame>, report: &mut Report) {
    let Some(mesh) = server.game().bot_nav_mesh() else {
        let text = "Bots found no way through the map.";
        report.problem(Severity::Warning, "bots", text, Vec::new());
        return;
    };
    report.number("nav_areas", mesh.areas().len());
    report.number("nav_ladders", mesh.ladders().len());
    let bytes = mesh.to_nav_file().to_bytes().map_or(0, |b| b.len());
    report.number("nav_bytes", bytes);
    if mesh.areas().is_empty() {
        let text = "Bots found no floor to walk on.";
        report.problem(Severity::Warning, "bots", text, Vec::new());
    }
}

fn watch(server: &Server<CsGame>, walks: &mut BTreeMap<u8, Walk>) {
    let mesh = server.game().bot_nav_mesh();
    let players = &server.game().state().players;
    for (slot, player) in (0u8..).zip(players.iter()) {
        let Some(player) = player else { continue };
        if !server.is_fake_client(slot) || !matches!(player.team, Team::Terrorist | Team::Ct) {
            continue;
        }
        let Some(edict) = server.edicts().get(server.edicts().client(slot)) else {
            continue;
        };
        let walk = walks.entry(slot).or_default();
        if edict.vars.deadflag != 0 || edict.vars.health <= 0.0 {
            walk.last = None;
            continue;
        }
        walk.lived = true;
        let at = edict.vars.origin;
        if let Some(last) = walk.last {
            walk.moved += (at - last).length();
        }
        walk.last = Some(at);
        if edict.vars.flags & FL_ONGROUND != 0 {
            let known = mesh.is_some_and(|m| m.get_nav_area(at, 120.0).is_some());
            walk.stood += 1;
            walk.lost += usize::from(!known);
        }
    }
}

fn bots(options: &CheckOptions, walks: &BTreeMap<u8, Walk>, report: &mut Report) {
    let lived = walks.values().filter(|w| w.lived).count();
    let walked = walks.values().filter(|w| w.moved > 200.0).count();
    report.number("bots", walks.len());
    report.number("bots_lived", lived);
    report.number("bots_walked", walked);
    if options.bots == 0 {
        return;
    }
    let stood: usize = walks.values().map(|w| w.stood).sum();
    let lost: usize = walks.values().map(|w| w.lost).sum();
    let percent = (lost * 100).checked_div(stood).unwrap_or(0);
    report.number("bots_lost_percent", percent);
    let areas = report.numbers.get("nav_areas").and_then(Value::as_u64);
    if percent >= 30 && areas.is_some_and(|n| n > 0) {
        let text = format!("Bots do not know the floor they stand on in {percent} % of the time.");
        report.problem(Severity::Warning, "bots", text, Vec::new());
    }
    if lived == 0 {
        let text = "No bot came into the game: the map has no place where they can start.";
        report.problem(Severity::Error, "bots", text, Vec::new());
    } else if walked * 2 < lived {
        let text = format!("Only {walked} of {lived} bots walked about.");
        report.problem(Severity::Warning, "bots", text, Vec::new());
    }
}

fn traffic(local: &LocalGame, report: &mut Report) {
    let stats = local.server().net_stats();
    report.number("entity_blocks_dropped", stats.entity_blocks_dropped);
    report.number("unreliable_dropped", stats.unreliable_dropped);
    report.number("client_errors", local.connection().stats().parse_errors);
    if stats.entity_blocks_dropped > 0 {
        let text = format!(
            "{} times there was more to see at one place than fits in one message, and players saw nothing new.",
            stats.entity_blocks_dropped
        );
        report.problem(Severity::Warning, "limits", text, Vec::new());
    }
}
