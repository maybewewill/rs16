//! The plugin `mods/show/commander`: what the commander sees from above, and what the bots do.

#[path = "../../cs-game/tests/common/boxes.rs"]
mod boxes;
mod plain;

use std::path::PathBuf;
use std::sync::Arc;

use cs_assets::bsp::Entity;
use cs_engine::{ServerAssets, ServerMap};
use cs_game::CsGame;
use cs_mod_host::{ServerModHost, load_package_dir};
use cs_mod_py::attach_python_runtime;
use glam::Vec3;
use plain::{Bench, seen};

const PLUGIN: &str = "mods/show/commander";
const ATTACK: u16 = 1;
const USE: u16 = 32;
const ATTACK2: u16 = 2048;
const RELOAD: u16 = 8192;

/// `see <function> <words>` on the console of the server.
const HELPER: &str = r#"
import math
from cs16 import mod

@mod.info(id="helper", version="1", fuel_per_frame=10000000, permissions=["entities", "commands", "traces"])
def _meta():
    pass

def named(name):
    return [p for p in mod.players() if p.name == name][0]

def bots():
    return " ".join(p.name for p in mod.players() if p.is_bot)

def tasks():
    return " ".join(sorted(str(p.bot_task) for p in mod.players() if p.is_bot))

def ask(name, what):
    return getattr(named(name), what)

down = {}

@mod.hook("player_pre_think", phase="pre")
def think(ev):
    down[ev.slot] = ev.buttons

def buttons(name):
    return down[named(name).slot]

def where(name):
    return " ".join(f"{n:.0f}" for n in named(name).origin)

def put(name, x, y, z):
    named(name).set_origin((float(x), float(y), float(z)))

def die(name):
    named(name).slay()

def spots(count):
    """Places the first bot can walk to, all over the map."""
    x, y, z = [p for p in mod.players() if p.is_bot][0].origin
    all = [s["origin"] for s in mod.walk_area((x - 60, y - 60, z - 60), (x + 60, y + 60, z + 60), 1500)]
    step = max(1, len(all) // int(count))
    return " ".join(f"{n:.0f}" for spot in all[step // 2::step] for n in spot)

def nearest(x, y, z):
    place = (float(x), float(y), float(z))
    return min(math.dist(p.origin, place) for p in mod.players() if p.is_bot)

def aim(name, x, y, z):
    a, b, c = [float(n) - m for n, m in zip((x, y, z), named(name).origin)]
    return f"{-math.degrees(math.atan2(c, math.hypot(a, b)))} {math.degrees(math.atan2(b, a))}"

WORDS = {"bots": bots, "tasks": tasks, "ask": ask, "buttons": buttons, "where": where, "put": put, "die": die, "spots": spots, "nearest": nearest, "aim": aim}

@mod.console_command("see")
def run(player, words):
    return f"<{WORDS[words[0]](*words[1:])}>"
"#;

/// A roof on nothing over the middle of a floor, the terrorists on one side of a long wall, the
/// others on the other side.
fn field() -> ServerMap {
    let entity = |pairs: &[(&str, &str)]| {
        let pair = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
        Entity {
            properties: pairs.iter().map(pair).collect(),
        }
    };
    let mut all = vec![entity(&[("classname", "worldspawn")])];
    for y in [-180, -90, 0, 90, 180, 270] {
        for (class, x) in [("info_player_start", -900), ("info_player_deathmatch", 600)] {
            let origin = format!("{x} {y} 37");
            all.push(entity(&[("classname", class), ("origin", &origin)]));
        }
    }
    for model in ["*1", "*2"] {
        all.push(entity(&[("classname", "func_wall"), ("model", model)]));
    }
    let wall = (
        Vec3::new(-516.0, -900.0, 0.0),
        Vec3::new(-484.0, 900.0, 400.0),
    );
    let roof = (
        Vec3::new(-250.0, -250.0, 200.0),
        Vec3::new(250.0, 250.0, 216.0),
    );
    boxes::bsp_with_boxes("field", all, &[wall, roof])
}

fn told(b: &mut Bench, words: &str) -> String {
    let answer = format!("{:?}", b.server.console_command(&format!("see {words}")));
    b.run(0.02);
    let inside = answer
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'));
    let Some((inside, _)) = inside else {
        let faults = b.server.game().host.list_faults_json();
        panic!("`{words}`: {answer} {faults}");
    };
    inside.to_string()
}

/// The maps of the installed game, or those of the environment variable `SHOW_MAPS`.
fn real_maps() -> Vec<(ServerMap, CsGame)> {
    let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
        println!("no game files");
        return Vec::new();
    };
    let only = std::env::var("SHOW_MAPS").unwrap_or_default();
    let wanted = |name: &String| only.is_empty() || only.split(' ').any(|n| n == name);
    let names = vfs.list_maps().into_iter().filter(wanted);
    let load = |name: String| {
        let raw = vfs.read_bytes(&format!("maps/{name}.bsp")).ok()?;
        let bsp = cs_assets::bsp::BspMap::load(&vfs, &name).ok()?;
        let mut game = CsGame::new();
        game.load_bot_assets(&vfs);
        Some((ServerMap::from_bsp(&name, &raw, Arc::new(bsp))?, game))
    };
    names.filter_map(load).collect()
}

/// A server with this many bots of the terrorists, and Ann, who leads them.
fn server(bots: usize) -> (Bench, usize) {
    let (mut b, ann) = server_on(field(), CsGame::new(), bots);
    assert_eq!(told(&mut b, "bots").split(' ').count(), bots);
    (b, ann)
}

fn server_on(map: ServerMap, game: CsGame, bots: usize) -> (Bench, usize) {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("helper", "helper.py", HELPER, None)
        .unwrap();
    let configs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    let files = ServerAssets::default();
    let mut b = Bench::with_game(game, host, &[PLUGIN], files, map, &configs);
    for line in [
        "mp_autoteambalance 0",
        "mp_limitteams 0",
        "bot_quota_mode normal",
    ] {
        let _ = b.server.console_command(line);
    }
    let ann = b.join("Ann", 1, false);
    for _ in 0..bots {
        let _ = b.server.console_command("bot_add_t");
    }
    b.run(5.0);
    (b, ann)
}

/// The commander looks at this place and presses these buttons for a moment.
fn click(b: &mut Bench, who: usize, buttons: u16, at: Vec3) {
    let aim = told(b, &format!("aim Ann {} {} {}", at.x, at.y, at.z));
    let angles: Vec<f32> = aim.split(' ').map(|n| n.parse().unwrap()).collect();
    b.players[who].angles = [angles[0], angles[1], 0.0];
    b.run(0.2);
    b.players[who].buttons = buttons;
    b.run(0.1);
    b.players[who].buttons = 0;
    b.run(0.2);
}

fn place(b: &mut Bench, name: &str) -> Vec3 {
    let words = told(b, &format!("where {name}"));
    let n: Vec<f32> = words.split(' ').map(|n| n.parse().unwrap()).collect();
    Vec3::new(n[0], n[1], n[2])
}

/// The players with a ring that the client of `who` is told of meanwhile.
fn rings(b: &mut Bench, who: usize, seconds: f64) -> Vec<u8> {
    b.players[who].all = Some(Vec::new());
    b.run(seconds);
    let all = b.players[who].all.take().unwrap();
    let ring = |line: &String| {
        let raw = line.strip_prefix("TempEntity { te_type: 124, raw: [")?;
        raw.split(',').next()?.parse().ok()
    };
    let mut of: Vec<u8> = all.iter().filter_map(ring).collect();
    of.sort_unstable();
    of.dedup();
    of
}

/// Whether the client of `who` is told of this player.
fn sees(b: &Bench, who: usize, player: u16) -> bool {
    b.players[who].probe.entities().contains_key(&player)
}

#[test]
fn a_commander_leads_the_bots_from_above() {
    let (mut b, ann) = server(2);
    b.expect(ann, "say /commander", "menu", "Buy rifles and armor");
    let middle = |line: &&str| line.starts_with("text 4") || line.starts_with("center");
    let last = seen(&b, ann, "").into_iter().rfind(middle);
    let own = last.is_some_and(|text| text.contains("Left button picks"));
    assert!(own, "in place of Free Look: {last:?}");
    assert_eq!(told(&mut b, "ask Ann alive"), "False");
    assert_eq!(told(&mut b, "ask Ann team"), "1");
    assert!(place(&mut b, "Ann").z > 600.0);
    let first = told(&mut b, "bots").split(' ').next().unwrap().to_string();
    // Nobody listens yet.
    click(&mut b, ann, ATTACK2, Vec3::new(0.0, 500.0, 0.0));
    assert!(!told(&mut b, "tasks").contains("go"));
    let at = place(&mut b, &first);
    click(&mut b, ann, ATTACK, at);
    b.expect_seen(ann, "a click", "hud", &format!("> {first}"));
    assert_eq!(rings(&mut b, ann, 1.0).len(), 1);
    click(&mut b, ann, ATTACK2, Vec3::new(0.0, 500.0, 0.0));
    assert!(told(&mut b, "tasks").contains("go"));
    b.run(9.0);
    let there = place(&mut b, &first);
    assert!(
        there.distance(Vec3::new(0.0, 500.0, 37.0)) < 90.0,
        "{there}"
    );
    click(&mut b, ann, USE, Vec3::ZERO);
    assert!(told(&mut b, "tasks").contains("hold"));
    // Everybody, below the roof.
    b.expect(ann, "menuselect 1", "menu", "Everybody");
    assert_eq!(rings(&mut b, ann, 1.0).len(), 2);
    let roof = Vec3::new(0.0, 0.0, 216.0);
    // She looks at it from the side, from wherever her bots were when she went up.
    let eye = place(&mut b, "Ann");
    let below = eye + (roof - eye) * (eye.z / (eye.z - roof.z));
    click(&mut b, ann, ATTACK2, roof);
    assert_eq!(told(&mut b, "tasks"), "go go");
    // One of them was free until now and may be anywhere, also behind the wall.
    for name in told(&mut b, "bots").split(' ') {
        let there = |at: Vec3| at.distance(below) < 160.0 && at.z < 60.0;
        for _ in 0..20 {
            if !there(place(&mut b, name)) {
                b.run(1.0);
            }
        }
        let at = place(&mut b, name);
        assert!(there(at), "{name} is at {at}");
    }
    b.expect(ann, "menuselect 2", "menu", "Everybody");
    assert!(!told(&mut b, "tasks").contains("go"));
    b.players[ann].seen.clear();
    click(&mut b, ann, RELOAD, Vec3::ZERO);
    b.expect_seen(ann, "reload", "menu", "Everybody");
    b.finish();
}

#[test]
fn enemies_are_there_when_the_team_sees_them() {
    let (mut b, ann) = server(1);
    let eve = b.join("Eve", 2, false);
    b.join("Bob", 1, false);
    let _ = b.server.console_command("bot_zombie 1");
    b.run(6.0);
    let number = u16::from(b.players[eve].probe.player_slot().unwrap()) + 1;
    let there = |b: &Bench| sees(b, ann, number);
    b.send(ann, "say /commander");
    b.run(1.0);
    assert!(!there(&b), "there is a wall between them");
    told(&mut b, "put Eve 600 -300 37");
    b.run(0.6);
    assert!(there(&b));
    assert_eq!(rings(&mut b, ann, 0.6), [number as u8]);
    told(&mut b, "put Eve -900 -300 37");
    b.run(1.0);
    assert!(there(&b), "for a moment longer");
    b.run(1.2);
    assert!(!there(&b));
    let _ = b.server.console_command("commander_fog 0");
    b.run(0.6);
    assert!(there(&b));
    // The bot goes after her.
    let _ = b.server.console_command("bot_zombie 0");
    b.send(ann, "menuselect 1");
    told(&mut b, "put Eve 600 -300 37");
    let at = place(&mut b, "Eve");
    click(&mut b, ann, ATTACK2, at);
    assert_eq!(told(&mut b, "tasks"), "attack");
    b.finish();
}

#[test]
fn a_bot_may_leave_before_it_hears_the_order() {
    let (mut b, ann) = server(4);
    b.send(ann, "say /commander");
    b.send(ann, "menuselect 1");
    let to = Vec3::new(-700.0, -500.0, 0.0);
    let aim = told(&mut b, &format!("aim Ann {} {} {}", to.x, to.y, to.z));
    let angles: Vec<f32> = aim.split(' ').map(|n| n.parse().unwrap()).collect();
    b.players[ann].angles = [angles[0], angles[1], 0.0];
    b.run(0.2);
    b.players[ann].buttons = ATTACK2;
    while !told(&mut b, "tasks").contains("go") {
        b.run(0.01);
    }
    let last = told(&mut b, "bots").rsplit(' ').next().unwrap().to_string();
    let _ = b.server.console_command(&format!("bot_kick {last}"));
    b.run(1.0);
    assert_eq!(told(&mut b, "tasks"), "go go go");
    b.finish();
}

#[test]
fn a_round_and_a_map_end_with_a_commander_in_the_air() {
    let (mut b, ann) = server(1);
    let eve = b.join("Eve", 2, false);
    let _ = b.server.console_command("bot_zombie 1");
    b.run(6.0);
    let number = u16::from(b.players[eve].probe.player_slot().unwrap()) + 1;
    b.send(ann, "say /commander");
    b.run(1.0);
    assert!(!sees(&b, ann, number), "there is a wall between them");
    // The last one of the team dies: the round is lost, and the next one begins.
    let bot = told(&mut b, "bots");
    told(&mut b, &format!("die {bot}"));
    b.run(1.0);
    assert_eq!(told(&mut b, &format!("ask {bot} alive")), "False");
    b.run(8.0);
    assert_eq!(told(&mut b, &format!("ask {bot} alive")), "True");
    assert_eq!(told(&mut b, "ask Ann alive"), "False");
    assert!(place(&mut b, "Ann").z > 600.0);
    assert!(!sees(&b, ann, number), "nobody has seen her yet");
    let at = place(&mut b, &bot);
    click(&mut b, ann, ATTACK, at);
    assert_eq!(rings(&mut b, ann, 1.0).len(), 1);
    // On the next map nobody is above, and nobody is hidden.
    b.server.change_map(field());
    b.run(4.0);
    for (who, team) in [(ann, 1), (eve, 2)] {
        b.send(who, &format!("jointeam {team}"));
        b.send(who, "joinclass 1");
    }
    b.run(4.0);
    assert_eq!(told(&mut b, "ask Ann alive"), "True");
    assert_eq!(told(&mut b, "ask Eve alive"), "True");
    assert!(sees(&b, ann, number));
    assert_eq!(rings(&mut b, ann, 1.0), [0u8; 0]);
    b.finish();
}

#[test]
fn nothing_is_left_of_a_commander() {
    let (mut b, ann) = server(1);
    let eve = b.join("Eve", 2, false);
    let _ = b.server.console_command("bot_zombie 1");
    b.run(6.0);
    b.send(ann, "say /commander");
    b.expect(eve, "say /commander", "menu", "Everybody");
    b.send(eve, "say /commander");
    b.run(1.0);
    // A new round begins, and Ann is above again.
    let _ = b.server.console_command("sv_restart 1");
    b.run(3.0);
    assert_eq!(told(&mut b, "ask Ann alive"), "False");
    assert_eq!(told(&mut b, "ask Eve alive"), "True");
    assert!(place(&mut b, "Ann").z > 600.0);
    b.send(ann, "menuselect 1");
    b.expect(ann, "say /commander", "chat", "from the next round on");
    assert_eq!(rings(&mut b, ann, 1.0), [0u8; 0]);
    let _ = b.server.console_command("sv_restart 1");
    b.run(3.0);
    assert_eq!(told(&mut b, "ask Ann alive"), "True");
    b.players[ann].seen.clear();
    b.players[ann].buttons = ATTACK;
    b.run(1.0);
    assert_eq!(told(&mut b, "buttons Ann"), "1", "her buttons are hers");
    assert_eq!(seen(&b, ann, "effect: 124"), [""; 0]);
    b.players[ann].buttons = 0;
    // Loaded anew, on another map, and when the commander leaves.
    b.send(ann, "say /commander");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(PLUGIN);
    let host = &mut b.server.game_mut().host;
    host.load_package(load_package_dir(&path).unwrap()).unwrap();
    b.run(2.0);
    assert_eq!(rings(&mut b, ann, 1.0), [0u8; 0]);
    b.expect(ann, "say /commander", "menu", "Everybody");
    b.server.change_map(field());
    b.run(4.0);
    b.send(ann, "jointeam 1");
    b.send(ann, "joinclass 1");
    b.run(4.0);
    assert_eq!(told(&mut b, "ask Ann alive"), "True");
    b.expect(ann, "say /commander", "menu", "Everybody");
    b.leave(ann);
    b.run(1.0);
    let cid = b.join("Cid", 1, false);
    b.expect(cid, "say /commander", "menu", "Everybody");
    b.finish();
}

#[test]
fn who_may_be_a_commander() {
    let (mut b, ann) = server(1);
    b.send(ann, "say /commander");
    let bob = b.join("Bob", 1, false);
    b.expect(bob, "say /commander", "chat", "Your team has a commander");
    b.send(ann, "say /commander");
    let _ = b.server.console_command("commander 0");
    b.expect(bob, "say /commander", "chat", "cannot be a commander");
    let _ = b.server.console_command("commander 2");
    b.expect(bob, "say /commander", "chat", "cannot be a commander");
    let _ = b.server.console_command("allow_spectators 1");
    b.send(bob, "kill");
    b.send(bob, "jointeam 6");
    let _ = b.server.console_command("commander 1");
    b.expect(bob, "say /commander", "chat", "Join a team first");
    b.finish();
}

/// Prints how often a bot comes to the place that was clicked at from above, on real maps.
#[test]
#[ignore = "needs the game files and some minutes"]
fn on_real_maps() {
    for (map, game) in real_maps() {
        let name = map.name.clone();
        let (mut b, ann) = server_on(map, game, 12);
        let _ = b.server.console_command("mp_roundtime 9");
        b.send(ann, "say /commander");
        b.run(0.5);
        let rows = |line: &&str| line.matches("  100  ").count();
        let list = seen(&b, ann, "hud").iter().map(rows).max();
        let words = told(&mut b, "spots 12");
        let n: Vec<f32> = words.split(' ').map(|n| n.parse().unwrap()).collect();
        let (mut came, mut refused, mut all) = (0, 0, 0);
        for spot in n
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .map(Vec3::from)
            .take(12)
        {
            b.send(ann, "menuselect 1");
            let from = spot + Vec3::new(-250.0, 100.0, 600.0);
            told(&mut b, &format!("put Ann {} {} {}", from.x, from.y, from.z));
            b.players[ann].seen.clear();
            click(&mut b, ann, ATTACK2, spot);
            all += 1;
            let lines = &b.players[ann].seen;
            if lines.iter().any(|l| l.contains("Nobody can go there")) {
                refused += 1;
                continue;
            }
            let near = format!("nearest {} {} {}", spot.x, spot.y, spot.z);
            came += i32::from((0..25).any(|_| {
                b.run(1.0);
                told(&mut b, &near).parse::<f32>().unwrap() < 120.0
            }));
        }
        println!(
            "{name}: {list:?} in the list, {all} clicks, a bot came {came} times, refused {refused}"
        );
        // Many of these clicks are made outside of the map, where a line ends at once.
        assert!(refused * 2 < all, "{name}");
        b.finish();
    }
}
