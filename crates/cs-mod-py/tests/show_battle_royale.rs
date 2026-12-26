//! The plugin `mods/show/battle_royale`: from the jump to the last one alive.

#[path = "../../cs-game/tests/common/boxes.rs"]
mod boxes;
mod plain;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use cs_assets::bsp::Entity;
use cs_engine::{ServerAssets, ServerMap};
use cs_game::CsGame;
use cs_game::rules::WinStatus;
use cs_mod_host::{ServerModHost, load_package_dir};
use cs_mod_py::attach_python_runtime;
use glam::Vec3;
use plain::{Bench, seen};

const PLUGIN: &str = "mods/show/battle_royale";

/// `see <function> <words>` on the console of the server.
const HELPER: &str = r#"
from cs16 import mod

@mod.info(id="helper", version="1", permissions=["entities", "commands", "traces", "timers"])
def _meta():
    pass

def named(name):
    return [p for p in mod.players() if p.name == name][0]

def ask(name, what):
    return getattr(named(name), what)

def where(name):
    return " ".join(f"{n:.0f}" for n in named(name).origin)

def put(name, x, y, z):
    named(name).set_origin((float(x), float(y), float(z)))

def props(model):
    return len([e for e in mod.entities() if model in e.model])

def to_the_plane(name):
    x, y, z = named(name).origin
    a, b, c = [e for e in mod.entities() if "osprey" in e.model][0].origin
    return f"{a - x:.1f} {b - y:.1f} {c - z:.1f}"

def fit(name):
    if not named(name).alive:
        named(name).respawn()
    named(name).health = 9000.0

def die(name):
    named(name).slay()

deaths = []

@mod.hook("player_killed", phase="post")
def killed(ev):
    deaths.append(ev.weapon_name or "world")

ends = []

@mod.hook("round_end", phase="post")
def ended(ev):
    ends.append(f"{ev.reason}:{ev.winner}")

def ended_by():
    return " ".join(ends) or "nobody"

def vip():
    return " ".join(p.name for p in mod.players() if p.vip) or "nobody"

def forget():
    deaths.clear()
    return "yes"

def died():
    return " ".join(deaths) or "nobody"

hits = []

@mod.hook("player_trace_attack", phase="post")
def hit(ev):
    hits.extend([p.name for p in (ev.victim, ev.attacker) if p and p.gravity < 0.1])

def hit_in_the_air():
    return " ".join(hits) or "nobody"

def hands(name):
    return named(name).entity.viewmodel or "none"

def in_something(p):
    """What. The game itself frees who is less than two units in something, as on a slope."""
    x, y, z = p.origin
    hull = 3 if p.entity.flags & 1 << 14 else 1        # crouched or not
    here, above = [mod.trace_hull((x, y, up), (x, y, up), hull, skip=p) for up in (z, z + 2)]
    if here.start_solid and above.start_solid:
        return here.entity.classname if here.entity else "the map"

def stuck():
    all = [(p, in_something(p)) for p in mod.players(alive_only=True)]
    return "; ".join(f"{p.name} {p.origin} {p.on_ground} {p.gravity} {what}" for p, what in all if what) or "nobody"

up, down = set(), []

@mod.timer(0.1)
def watch():
    """Where they come down, and who is crouched then."""
    for p in mod.players():
        if p.alive and p.gravity < 0.1:
            up.add(p.slot)
        elif p.slot in up and (p.on_ground or p.entity.waterlevel or not p.alive):
            up.discard(p.slot)
            if p.alive:
                x, y, z = p.origin
                down.append(f"{x:.5f} {y:.5f} {z:.5f} {p.entity.flags >> 14 & 1}")

def landings():
    return ";".join(down)

def alive():
    return len(mod.players(alive_only=True))

def in_the_air():
    return len([p for p in mod.players(alive_only=True) if p.gravity < 0.1])

def on_the_ground():
    return len(mod.entities("armoury_entity"))

def step_on(name, item):
    """Onto the first thing of this model."""
    for e in mod.entities():
        if item in e.model:
            named(name).set_origin(e.origin)
            return True

def guns(name):
    return " ".join(str(id) for id in range(1, 31) if named(name).weapon(id))

WORDS = {"ended_by": ended_by, "vip": vip, "ask": ask, "where": where, "put": put, "props": props, "to_the_plane": to_the_plane, "fit": fit, "die": die, "alive": alive, "landings": landings, "stuck": stuck, "died": died, "forget": forget, "in_the_air": in_the_air, "on_the_ground": on_the_ground, "hit_in_the_air": hit_in_the_air, "hands": hands, "step_on": step_on, "guns": guns}

@mod.console_command("see")
def run(player, words):
    return f"<{WORDS[words[0]](*words[1:])}>"
"#;

/// So many seconds the plugin looks around on a map before the first battle.
const LOOKS: f64 = 10.0;

/// A floor with walls around it, and the sky open.
fn field() -> ServerMap {
    field_with(&[])
}

/// The same with these things on it: class and place.
fn field_with(things: &[(&str, &str)]) -> ServerMap {
    let entity = |pairs: &[(&str, &str)]| {
        let pair = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
        Entity {
            properties: pairs.iter().map(pair).collect(),
        }
    };
    let mut all = vec![entity(&[("classname", "worldspawn")])];
    for (class, origin) in things {
        all.push(entity(&[("classname", class), ("origin", origin)]));
    }
    for y in (-630..=630).step_by(180) {
        for (class, x) in [
            ("info_player_start", -900),
            ("info_player_start", -700),
            ("info_player_deathmatch", 700),
            ("info_player_deathmatch", 900),
        ] {
            let origin = format!("{x} {y} 37");
            all.push(entity(&[("classname", class), ("origin", &origin)]));
        }
    }
    for model in ["*1", "*2", "*3", "*4"] {
        all.push(entity(&[("classname", "func_wall"), ("model", model)]));
    }
    let wall = |x: f32, y: f32, wide: f32, deep: f32| {
        let half = Vec3::new(wide, deep, 0.0);
        let middle = Vec3::new(x, y, 0.0);
        (middle - half, middle + half + Vec3::Z * 3000.0)
    };
    let walls = [
        wall(-1216.0, 0.0, 16.0, 1232.0),
        wall(1216.0, 0.0, 16.0, 1232.0),
        wall(0.0, -1216.0, 1232.0, 16.0),
        wall(0.0, 1216.0, 1232.0, 16.0),
    ];
    boxes::bsp_with_boxes("field", all, &walls)
}

fn told(b: &mut Bench, words: &str) -> String {
    let answer = format!("{:?}", b.server.console_command(&format!("see {words}")));
    b.run(0.02);
    let inside = answer
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'));
    let Some((inside, _)) = inside else {
        panic!("`{words}`: {answer}");
    };
    inside.to_string()
}

/// Who is in a wall or in another player, and stays there.
fn stuck(b: &mut Bench) -> Option<String> {
    let name = |who: &str| who.split(' ').next().map(ToString::to_string);
    let before = told(b, "stuck");
    if before == "nobody" {
        return None;
    }
    b.run(3.0);
    let now = told(b, "stuck");
    let both = now
        .split("; ")
        .filter(|who| before.split("; ").any(|other| name(other) == name(who)));
    let both: Vec<&str> = both.filter(|who| *who != "nobody").collect();
    (!both.is_empty()).then(|| both.join("; "))
}

fn number(b: &mut Bench, words: &str) -> f32 {
    told(b, words).parse().unwrap()
}

fn vector(words: &str) -> Vec3 {
    let n: Vec<f32> = words.split(' ').map(|n| n.parse().unwrap()).collect();
    Vec3::new(n[0], n[1], n[2])
}

fn place(b: &mut Bench, name: &str) -> Vec3 {
    vector(&told(b, &format!("where {name}")))
}

fn server() -> Bench {
    let mut b = server_on(field(), CsGame::new(), &[PLUGIN]);
    b.run(LOOKS);
    b
}

fn server_on(map: ServerMap, game: CsGame, plugins: &[&str]) -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("helper", "helper.py", HELPER, None)
        .unwrap();
    let configs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    let files = ServerAssets::default();
    let mut b = Bench::with_game(game, host, plugins, files, map, &configs);
    for line in ["mp_autoteambalance 0", "mp_limitteams 0", "mp_freezetime 1"] {
        let _ = b.server.console_command(line);
    }
    b
}

/// These maps of the installed game, or all of them.
fn real_maps(only: &str) -> Vec<(ServerMap, CsGame)> {
    let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
        println!("no game files");
        return Vec::new();
    };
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

/// Where the beams of light stand that the client of `who` sees.
fn beams(b: &Bench, who: usize) -> Vec<Vec3> {
    let all = b.players[who].probe.entities().values();
    let beams = all.filter(|state| state.entity_type & 2 != 0);
    beams.map(|state| state.origin).collect()
}

/// A new round, and in it a moment after the freeze time.
fn begin(b: &mut Bench) {
    let _ = b.server.console_command("sv_restart 1");
    b.run(3.4);
}

#[test]
fn from_the_jump_to_the_last_one_alive() {
    let mut b = server();
    let all: Vec<usize> = [("Ann", 1), ("Bob", 2), ("Cid", 1)]
        .map(|(name, team)| b.join(name, team, false))
        .to_vec();
    b.run(3.0);
    assert_eq!(told(&mut b, "on_the_ground"), "0", "it is off at first");
    let _ = b.server.console_command("battle_royale 1");
    begin(&mut b);
    for name in ["Ann", "Bob", "Cid"] {
        assert!(place(&mut b, name).z > 300.0, "{name} is in the air");
        assert_eq!(told(&mut b, &format!("guns {name}")), "29", "a knife");
    }
    for (who, yaw) in all.iter().zip([0.0, 120.0, 240.0]) {
        b.players[*who].angles = [0.0, yaw, 0.0];
    }
    // Until they drop themselves they see it from outside.
    let own = format!("view: {}", all[0] + 1);
    let eyes = |b: &Bench| {
        seen(b, all[0], "view")
            .last()
            .map(|view| (*view).to_string())
    };
    assert!(eyes(&b).is_some_and(|view| view != own));
    assert_eq!(told(&mut b, "hands Ann"), "none");
    // They hang below the plane, and nobody lags behind or runs ahead.
    assert_eq!(told(&mut b, "props osprey"), "1");
    let mut away = Vec::new();
    for _ in 0..10 {
        b.run(0.03);
        away.push(told(&mut b, "to_the_plane Cid"));
    }
    let away: Vec<Vec3> = away.iter().map(|words| vector(words)).collect();
    assert!(away[0].z > 100.0 && away[0].length() < 700.0, "{}", away[0]);
    assert!(away.iter().all(|a| a.distance(away[0]) < 12.0), "{away:?}");
    // Nobody can buy.
    b.send(all[0], "ak47");
    assert_eq!(told(&mut b, "guns Ann"), "29");
    b.run(14.0);
    b.expect_seen(all[0], "the drop", "hud", "Look where you want to fly to");
    assert_eq!(told(&mut b, "props osprey"), "0", "the plane is away");
    assert_eq!(eyes(&b), Some(own));
    assert_eq!(told(&mut b, "hands Ann"), "models/v_knife.mdl");
    for name in ["Ann", "Bob", "Cid"] {
        assert!(place(&mut b, name).z < 60.0, "{name} has landed");
        assert_eq!(told(&mut b, &format!("ask {name} health")), "100.0");
        assert_eq!(told(&mut b, &format!("ask {name} gravity")), "1.0");
    }
    // What lies there is for who comes first.
    assert_eq!(told(&mut b, "on_the_ground"), "70");
    assert_eq!(told(&mut b, "step_on Ann ak47"), "True");
    b.run(0.3);
    assert!(told(&mut b, "guns Ann").contains("28"));
    // Everybody sees all beams of the ring, wherever they are.
    assert_eq!(beams(&b, all[1]).len(), 28);
    b.players[all[1]].seen.clear();
    b.run(1.1);
    b.expect_seen(all[1], "a second", "hud", "3 left");
    // Two friends are left, so they are none any more.
    told(&mut b, "die Bob");
    b.run(0.5);
    assert_eq!(told(&mut b, "alive"), "2");
    let teams = ["Ann", "Cid"].map(|name| told(&mut b, &format!("ask {name} team")));
    assert_ne!(teams[0], teams[1]);
    b.expect_seen(all[0], "the split", "hud", "not your friends");
    told(&mut b, "die Cid");
    b.run(0.5);
    b.expect_seen(all[1], "the end", "hud", "Ann is the last one alive!");
    b.expect(all[2], "say /wins", "hud", "1. Ann  1");
    // The next round is the next battle.
    b.run(8.0);
    assert_eq!(told(&mut b, "alive"), "3");
    assert_eq!(told(&mut b, "guns Ann"), "29");
    let _ = b.server.console_command("battle_royale 0");
    begin(&mut b);
    assert_eq!(told(&mut b, "on_the_ground"), "0");
    assert_ne!(told(&mut b, "guns Ann"), "29");
    assert!(beams(&b, all[1]).is_empty());
    b.finish();
}

#[test]
fn a_dead_vip_does_not_decide_who_wins() {
    let map = field_with(&[
        ("info_vip_start", "0 0 37"),
        ("func_vip_safetyzone", "1100 1100 37"),
    ]);
    let mut b = server_on(map, CsGame::new(), &[PLUGIN]);
    b.run(LOOKS);
    for (name, team) in [("Ann", 1), ("Bob", 2), ("Cid", 2)] {
        b.join(name, team, false);
    }
    let _ = b.server.console_command("battle_royale 1");
    begin(&mut b);
    b.run(15.0);
    let vip = told(&mut b, "vip");
    assert!(["Bob", "Cid"].contains(&vip.as_str()), "{vip}");
    told(&mut b, &format!("die {vip}"));
    b.run(1.0);
    assert_eq!(told(&mut b, "alive"), "2");
    let before = told(&mut b, "ended_by");
    told(&mut b, "die Ann");
    b.run(1.0);
    assert_eq!(told(&mut b, "alive"), "1");
    // The counter-terrorists win, by the plugin (0), not the terrorists by the dead VIP (3:1).
    let after = told(&mut b, "ended_by");
    assert_eq!(after.strip_prefix(&before).map(str::trim), Some("0:2"));
    b.finish();
}

#[test]
fn outside_of_the_ring_it_hurts() {
    let mut b = server();
    let ann = b.join("Ann", 1, false);
    b.join("Bob", 2, false);
    let _ = b.server.console_command("bot_zombie 1");
    let _ = b.server.console_command("battle_royale 1");
    let _ = b.server.console_command("battle_time 60");
    begin(&mut b);
    // The ring is closed after a minute, wherever they are: only one can live that long.
    b.run(15.0);
    // It moves smoothly: at every look a little.
    let mut wide = Vec::new();
    for _ in 0..20 {
        b.run(0.1);
        let all = beams(&b, ann);
        wide.push(all[0].distance(all[14]));
    }
    let steps: Vec<f32> = wide.windows(2).map(|w| w[0] - w[1]).collect();
    let usual = (wide[0] - wide[19]) / 19.0;
    assert!(usual > 5.0, "{wide:?}");
    assert!(steps.iter().all(|s| (s - usual).abs() < usual), "{steps:?}");
    b.run(3.0);
    assert_eq!(told(&mut b, "alive"), "2");
    let mut last = 200.0;
    for _ in 0..50 {
        b.run(1.0);
        if told(&mut b, "alive") != "2" {
            last = 0.0;
            break;
        }
        last = number(&mut b, "ask Ann health") + number(&mut b, "ask Bob health");
    }
    assert_eq!(last, 0.0, "somebody has to die");
    b.run(0.5);
    b.expect_seen(ann, "the ring", "hud", "is the last one alive!");
    b.finish();
}

#[test]
fn a_battle_can_begin_at_once() {
    let mut b = server();
    let ann = b.join("Ann", 1, false);
    b.join("Bob", 2, false);
    b.join("Cid", 2, false);
    b.run(3.0);
    b.expect(ann, "battle_now", "console", "Only an admin");
    let _ = b.server.console_command("battle_wait 3");
    told(&mut b, "die Bob");
    for _ in 0..2 {
        // Also in the middle of another one.
        let _ = b.server.console_command("battle_now");
        b.run(1.0);
        assert_eq!(told(&mut b, "alive"), "3");
        assert!(place(&mut b, "Ann").z > 300.0);
    }
    b.run(1.5);
    assert_eq!(beams(&b, ann).len(), 28);
    b.players[ann].seen.clear();
    b.run(2.0);
    b.expect_seen(ann, "three seconds", "hud", "The ring closes in!");
    assert_eq!(told(&mut b, "on_the_ground"), "70", "the old ones are gone");
    // Somebody has won, so there is nothing to begin before the next round.
    told(&mut b, "die Bob");
    told(&mut b, "die Cid");
    b.run(0.5);
    let answer = b.server.console_command("battle_now");
    assert!(format!("{answer:?}").contains("with the next round"));
    b.finish();
}

#[test]
fn neither_a_bomb_nor_an_empty_team_ends_a_battle() {
    let mut map = field();
    let class = ("classname".to_string(), "func_bomb_target".to_string());
    map.entities.push(Entity {
        properties: vec![class],
    });
    let mut b = server_on(map, CsGame::new(), &[PLUGIN]);
    b.run(LOOKS);
    let bob = b.join("Bob", 2, false);
    for name in ["Ann", "Cid"] {
        b.join(name, 1, false);
    }
    let _ = b.server.console_command("battle_royale 1");
    begin(&mut b);
    let state = |b: &mut Bench| {
        let game = b.server.game_mut().inner.state_mut();
        game.rules.target_bombed = true;
        let round = game.rules.round_number();
        (game.rules.win_status(), game.num_terrorist_wins, round)
    };
    let (_, _, round) = state(&mut b);
    b.leave(bob);
    b.run(6.0);
    assert_eq!(state(&mut b), (WinStatus::None, 0, round));
    told(&mut b, "die Cid");
    b.run(0.5);
    assert_eq!(state(&mut b), (WinStatus::Terrorists, 1, round));
    b.finish();
}

#[test]
fn a_plane_drops_a_crate() {
    let mut b = server();
    let ann = b.join("Ann", 1, false);
    b.join("Bob", 2, false);
    let _ = b.server.console_command("battle_royale 1");
    let _ = b.server.console_command("battle_time 60");
    let _ = b.server.console_command("battle_wait 10");
    begin(&mut b);
    let mut seconds = 0;
    while told(&mut b, "props w_weaponbox") == "0" {
        b.run(1.0);
        seconds += 1;
        assert!(seconds < 25);
    }
    b.expect_seen(ann, "the drop", "hud", "A crate comes down");
    b.run(6.0);
    let lights = beams(&b, ann).len();
    assert_eq!(told(&mut b, "step_on Ann w_weaponbox"), "True");
    b.run(0.3);
    let guns = told(&mut b, "guns Ann");
    assert!(guns.contains("18") && guns.contains("4"), "{guns}");
    assert_eq!(told(&mut b, "props w_weaponbox"), "0");
    assert_eq!(beams(&b, ann).len(), lights - 1);
    b.run(3.0);
    assert_eq!(told(&mut b, "props osprey"), "0", "the plane is away");
    b.finish();
}

#[test]
fn bots_fight_until_one_is_left() {
    let mut b = server();
    let ann = b.join("Ann", 1, false);
    let _ = b.server.console_command("battle_royale 1");
    let _ = b.server.console_command("battle_time 60");
    let _ = b.server.console_command("mp_limitteams 0");
    for _ in 0..31 {
        let _ = b.server.console_command("bot_add");
    }
    b.run(5.0);
    begin(&mut b);
    assert_eq!(told(&mut b, "alive"), "32");
    b.run(3.0);
    assert!(number(&mut b, "in_the_air") > 20.0);
    b.players[ann].seen.clear();
    let mut seconds = 0;
    while seen(&b, ann, "hud")
        .iter()
        .all(|l| !l.contains("is the last one alive!"))
    {
        b.run(1.0);
        seconds += 1;
        assert!(seconds < 80, "{} are left", told(&mut b, "alive"));
    }
    assert_eq!(told(&mut b, "hit_in_the_air"), "nobody");
    b.finish();
}

#[test]
fn it_can_be_loaded_anew_in_the_air_and_on_another_map() {
    let mut b = server();
    let ann = b.join("Ann", 1, false);
    let bob = b.join("Bob", 2, false);
    let _ = b.server.console_command("battle_royale 1");
    begin(&mut b);
    assert!(place(&mut b, "Ann").z > 300.0);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(PLUGIN);
    b.server
        .game_mut()
        .host
        .load_package(load_package_dir(&path).unwrap())
        .unwrap();
    b.run(0.2);
    assert_eq!(told(&mut b, "ask Ann gravity"), "1.0");
    assert!(place(&mut b, "Ann").z < 60.0, "nobody falls to death");
    assert_eq!(told(&mut b, "on_the_ground"), "0");
    b.run(LOOKS);
    begin(&mut b);
    b.run(2.0);
    assert!(number(&mut b, "on_the_ground") > 40.0);
    b.server.change_map(field());
    b.run(4.0);
    for (who, team) in [(ann, 1), (bob, 2)] {
        b.send(who, &format!("jointeam {team}"));
        b.send(who, "joinclass 1");
    }
    b.run(LOOKS);
    begin(&mut b);
    assert!(place(&mut b, "Ann").z > 300.0);
    b.finish();
}

/// Prints how the plugin does with 31 bots and a player on real maps.
#[test]
#[ignore = "needs the game files and some minutes"]
fn on_real_maps() {
    let only = std::env::var("SHOW_MAPS").unwrap_or_default();
    for (map, game) in real_maps(&only) {
        let name = map.name.clone();
        let mut b = server_on(map, game, &[PLUGIN]);
        let _ = b.server.console_command("battle_time 60");
        let ann = b.join("Ann", 1, false);
        for _ in 0..31 {
            let _ = b.server.console_command("bot_add");
        }
        b.run(2.0 * LOOKS);
        let _ = b.server.console_command("battle_royale 1");
        let _ = b.server.console_command("sv_restart 1");
        let mut longest = 0.0_f64;
        for _ in 0..340 {
            let start = Instant::now();
            b.run(0.01);
            longest = longest.max(start.elapsed().as_secs_f64() * 1000.0);
        }
        told(&mut b, "forget");
        let [all, jumped, planes] =
            ["alive", "in_the_air", "props osprey"].map(|words| number(&mut b, words));
        let mut landed = 0;
        while number(&mut b, "in_the_air") > 0.0 && landed < 40 {
            b.run(1.0);
            landed += 1;
        }
        b.run(1.5);
        let alive = number(&mut b, "alive");
        let died = told(&mut b, "died");
        let mut held: Vec<String> = stuck(&mut b).into_iter().collect();
        b.players[ann].seen.clear();
        let mut seconds = landed;
        let over = |b: &Bench| {
            let lines = seen(b, ann, "hud");
            lines.iter().any(|l| l.contains("is the last one alive!"))
        };
        while !over(&b) && seconds < 120 {
            b.run(1.0);
            seconds += 1;
        }
        let end = if over(&b) { "a winner" } else { "NO WINNER" };
        if !over(&b) {
            let last = seen(&b, ann, "hud").last().map(ToString::to_string);
            println!("{} are left: {last:?}", told(&mut b, "alive"));
        }
        println!(
            "{name}: {planes} plane, {longest:.0} ms to begin, {jumped} of {all} jumped, down after {landed} s, {alive} alive then ({died}), {end} after {seconds} s"
        );
        // One after another, and nothing stays of them.
        for _ in 0..5 {
            let _ = b.server.console_command("battle_now");
            b.run(20.0);
            held.extend(stuck(&mut b));
        }
        let _ = b.server.console_command("battle_royale 0");
        begin(&mut b);
        for thing in ["osprey", "weaponbox", "laserbeam"] {
            let left = told(&mut b, &format!("props {thing}"));
            assert_eq!(left, "0", "{name}: {thing}");
        }
        assert_eq!(number(&mut b, "in_the_air"), 0.0, "{name}");
        assert!(held.is_empty(), "{name}: in a wall or a player: {held:?}");
        // From everywhere where somebody came down one can walk away.
        let landings = told(&mut b, "landings");
        let _ = b.server.console_command("bot_kick");
        let _ = b.server.console_command("mp_roundtime 9");
        let _ = b.server.console_command("mp_freezetime 0");
        begin(&mut b);
        b.players[ann].forward = 400.0;
        let [mut deadly, mut lifts] = [0, 0];
        for spot in landings.split(';').filter(|spot| !spot.is_empty()) {
            let (spot, crouched) = spot.rsplit_once(' ').expect("a landing");
            // Who is crouched is slow.
            let (buttons, time) = [(0, 0.4), (1 << 2, 1.0)][usize::from(crouched == "1")];
            b.players[ann].buttons = buttons;
            told(&mut b, "fit Ann");
            b.run(0.5);
            told(&mut b, &format!("put Ann {spot}"));
            if told(&mut b, "stuck").contains("Ann ") {
                lifts += 1; // It was somewhere else when they came down.
                continue;
            }
            let mut far = 0.0_f32;
            for yaw in [0.0, 90.0, 180.0, 270.0, 45.0, 135.0, 225.0, 315.0] {
                told(&mut b, &format!("put Ann {spot}"));
                b.players[ann].angles = [0.0, yaw, 0.0];
                b.run(time);
                far = far.max(place(&mut b, "Ann").distance(vector(spot)));
                if far > 20.0 {
                    break;
                }
            }
            if told(&mut b, "ask Ann alive") == "False" {
                deadly += 1;
            } else if far < 20.0 {
                held.push(format!("{spot}, crouched: {crouched}"));
            }
        }
        let count = landings.matches(' ').count() / 3;
        println!(
            "{name}: {count} landings, {deadly} where the map kills, {lifts} where a lift is now"
        );
        assert!(held.is_empty(), "{name}: no way from {held:?}");
        b.finish();
    }
}

/// The longest calls of the plugin, by what they are.
const TIMES: &str = r#"
from cs16 import mod

@mod.info(id="times", version="1", permissions=["entities", "commands", "timers"])
def _meta():
    pass

worst = {}

@mod.timer(0.9)
def look():
    for call in mod.call_times() or []:
        if call.plugin == "battle_royale":
            worst[call.what] = max(worst.get(call.what, 0), call.worst)

@mod.console_command("worst")
def tell(player, words):
    return ", ".join(f"{what} {ms:.1f}" for what, ms in sorted(worst.items(), key=lambda w: -w[1])[:4])
"#;

/// Prints how long the frames take after a map has begun, while the plugin looks around on it.
#[test]
#[ignore = "needs the game files, a release build and a quiet machine"]
fn how_long_a_map_begins() {
    for (map, game) in real_maps(&std::env::var("SHOW_MAPS").unwrap_or_default()) {
        let name = map.name.clone();
        let mut b = server_on(map, game, &[PLUGIN]);
        let host = &mut b.server.game_mut().host;
        host.load_python_source("times", "times.py", TIMES, None)
            .unwrap();
        b.join("Ann", 1, false);
        let _ = b.server.console_command("mp_freezetime 0");
        let _ = b.server.console_command("battle_now");
        let mut frames = Vec::new();
        let mut ready = 0;
        while ready == 0 && frames.len() < 6000 {
            let start = Instant::now();
            b.run(0.01);
            frames.push(start.elapsed().as_secs_f64() * 1000.0);
            if frames.len() % 20 == 0 && told(&mut b, "on_the_ground") != "0" {
                ready = frames.len();
            }
        }
        b.run(1.0);
        frames.sort_by(f64::total_cmp);
        let [most, last] = [frames.len() * 99 / 100, frames.len() - 1].map(|n| frames[n]);
        println!(
            "{name}: ready after {:.1} s, 99 % below {most:.1}, longest {last:.1} ms, calls {:?}",
            ready as f64 / 100.0,
            b.server.console_command("worst")
        );
    }
}

/// Prints how long the frames of the server take with 31 bots and a player.
#[test]
#[ignore = "needs the game files, a release build and a quiet machine"]
fn how_long_frames_take() {
    for name in ["de_dust2", "cs_assault"] {
        for plugins in [&[][..], &[PLUGIN]] {
            let Some((map, game)) = real_maps(name).pop() else {
                return;
            };
            let mut b = server_on(map, game, plugins);
            let host = &mut b.server.game_mut().host;
            host.load_python_source("times", "times.py", TIMES, None)
                .unwrap();
            let _ = b.server.console_command("mp_roundtime 9");
            let _ = b.server.console_command("battle_time 40");
            b.join("Ann", 1, false);
            for _ in 0..31 {
                let _ = b.server.console_command("bot_add");
            }
            b.run(5.0);
            let _ = b.server.console_command("battle_royale 1");
            let _ = b.server.console_command("sv_restart 1");
            b.run(1.5);
            // Two seconds before the battle begins and the 35 after that.
            let (mut frames, mut came) = (Vec::new(), Vec::new());
            let mut before = [0, 0];
            for n in 0..3500_usize {
                let start = Instant::now();
                b.run(0.01);
                frames.push(start.elapsed().as_secs_f64() * 1000.0);
                let now = ["osprey", "weaponbox"].map(|thing| {
                    let words = format!("see props {thing}");
                    let answer = format!("{:?}", b.server.console_command(&words));
                    let count = answer.split(['<', '>']).nth(1);
                    count.and_then(|n| n.parse().ok()).unwrap_or(0)
                });
                for (kind, what) in ["a plane", "a crate"].into_iter().enumerate() {
                    if now[kind] > before[kind] {
                        came.push((what, n));
                    }
                }
                before = now;
            }
            let with = if plugins.is_empty() {
                "without"
            } else {
                "with"
            };
            for (what, n) in came {
                // The way of the plane is looked for just before it comes.
                let around = &frames[n.saturating_sub(30)..(n + 5).min(frames.len())];
                let longest = around.iter().fold(0.0_f64, |a, b| a.max(*b));
                println!(
                    "{name} {with}: {what} after {:.1} s: longest frame {longest:.1} ms",
                    n as f64 / 100.0
                );
            }
            println!(
                "{name} {with}: longest calls {:?}",
                b.server.console_command("worst")
            );
            frames.sort_by(f64::total_cmp);
            let mean = frames.iter().sum::<f64>() / frames.len() as f64;
            let [most, last] = [frames.len() * 99 / 100, frames.len() - 1].map(|n| frames[n]);
            println!("{name} {with}: mean {mean:.2}, 99 % below {most:.2}, longest {last:.1} ms");
            b.finish();
        }
    }
}
