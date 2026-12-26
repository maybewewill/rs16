//! `mods/show/physics` and `mods/show/crates.py` on a server with floor and walls.

mod bench;
#[path = "../../cs-mod-host/tests/place_truth/mod.rs"]
mod place_truth;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use bench::hand::Hand;
use bench::wasm::module;
use bench::{Bench, host_with, logged, plugin};
use cs_assets::bsp::BspMap;
use cs_engine::{EdictId, EntVars, ServerFileProvider, ServerMap};
use cs_mod_api::AdminFlags;
use cs_mod_host::{PluginResmon, ServerModHost, load_package_dir};
use cs_vfs::{Vfs, VfsConfig};
use glam::Vec3;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../mods/show/");

/// The models of the plugin, as the server mounts them.
struct Models;

impl ServerFileProvider for Models {
    fn read_file(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(format!("{DIR}physics/assets/{path}")).ok()
    }
}

/// The plugin as it is in the source, not as it was when somebody last built it.
fn host(plugins: &[(&str, &str)]) -> ServerModHost {
    let mut host = host_with(&[]);
    let dir = Path::new(DIR).join("physics");
    let mut package = load_package_dir(&dir).unwrap();
    package.server_wasm = Some(module(&dir, "physics", "release"));
    host.load_package(package).unwrap();
    for (id, source) in plugins {
        host.load_python_source(id, &format!("{id}.py"), source, None)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    host
}

fn yard() -> ServerMap {
    place_truth::server_map("yard", place_truth::yard())
}

/// A plugin that does `body`.
fn bench(body: &str) -> Bench {
    let source = plugin(
        "play",
        &format!("from cs16 import Plugin\nphysics = Plugin(\"physics\")\n{body}"),
    );
    let source = source.replace("\"entities\",", "\"entities\", \"rpc\", \"weapons\",");
    let mut b = Bench::with_host(host(&[("play", &source)]));
    b.server.set_file_provider(Box::new(Models));
    b.server.change_map(yard());
    b
}

const TOWER: &str = r#"
@mod.timer(2.0, repeat=False)
def build():
    for n in range(60):
        side = (n % 2 * 34 - 17, n // 2 % 2 * 34 - 17)
        assert physics.box((side[0], 400 + side[1], 16.1 + n // 4 * 32.1), 32)
"#;

/// A tower for tests that need only something that is there.
fn small_tower() -> String {
    TOWER.replace("range(60)", "range(8)")
}

/// The bodies as entities.
fn bodies(b: &Bench) -> Vec<(EdictId, EntVars)> {
    let all = b.server.edicts().iter_live();
    let ours = all.filter(|(_, e)| e.vars.classname == "physics_body");
    ours.map(|(id, e)| (id, e.vars.clone())).collect()
}

/// Keeps the past and lets the game go back at a time.
fn rewind(at: f32, seconds: f32) -> String {
    format!(
        r#"
from cs16 import Rewind
past = Rewind(seconds=20)

@mod.timer({at}, repeat=False)
def back():
    note(f"{{past.back({seconds}, speed=4) is not None}}")

@mod.hook("rewound", phase="post")
def there(ev):
    note("there")
"#
    )
}

/// Runs, and no plugin may make a mistake.
fn run(b: &mut Bench, seconds: f64) {
    let ((), lines) = logged(|| b.run(seconds));
    let wrong = |l: &&String| l.contains("Error") || l.contains("[physics]") || l.contains("trap");
    // Without optimization the interpreter of the plugins is very slow, which is told, too.
    let slow = |l: &&String| l.contains("ms; the server stands still");
    let wrong: Vec<_> = lines.iter().filter(|l| wrong(l) && !slow(l)).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Runs until the clock of the server shows this, as the timers of the plugins count.
fn run_to(b: &mut Bench, time: f64) {
    let left = time - b.server.sv_time();
    assert!(left > 0.0, "it is past {time}");
    run(b, left);
}

#[test]
fn a_crate_falls_and_lies_on_the_floor_as_a_thing_to_stand_on() {
    let mut b = bench(
        r#"
@mod.timer(2.0, repeat=False)
def make():
    body = physics.box((0, 400, 200), 32)
    note(f"{body} {physics.entity(body)}")
    assert physics.count() == 1

@mod.timer(3.0, repeat=False)
def look():
    e = mod.entity(physics.entity(1))
    note(f"{physics.body(e.index)} {physics.ray((0, 400, 100), (0, 400, 0))}")
"#,
    );
    run_to(&mut b, 2.3);
    let (_, falls) = bodies(&b).remove(0);
    assert!(falls.velocity.z < -50.0, "{:?}", falls.velocity);
    assert!(falls.origin.z < 195.0, "{:?}", falls.origin);
    run_to(&mut b, 5.3);
    let (_, lies) = bodies(&b).remove(0);
    assert!((lies.origin.z - 16.0).abs() < 0.5, "{:?}", lies.origin);
    assert_eq!(lies.velocity, Vec3::ZERO);
    assert_eq!(lies.solid, 2);
    assert_eq!(lies.model, "models/physics/crate.mdl");
    // The number is known at once, the entity with the next frame.
    assert_eq!(b.stored("play", "said").unwrap(), "1 0 1 1 ");
}

/// A grenade tells of what it reaches; a bullet pushes what it hits.
#[test]
fn blasts_and_bullets_of_the_game_move_crates() {
    let mut b = bench(
        r#"
@mod.timer(8.0, repeat=False)
def make():
    physics.box((0, 400, 16.1), 32)
    physics.box((600, 200, 16.1), 32)

@mod.timer(9.0, repeat=False)
def blast():
    bomb = mod.create_entity("env_explosion")
    bomb.key_value("iMagnitude", "100")
    bomb.key_value("targetname", "bomb")
    bomb.origin = (0.0, 340.0, 20.0)
    bomb.spawn()
    fuse = mod.create_entity("trigger_auto")
    fuse.key_value("target", "bomb")
    fuse.key_value("triggerstate", "2")
    fuse.spawn()

shots = []

# Every bullet of the bots hits the second crate from the side.
@mod.hook("bullet", 0)
def shot(e):
    if mod.time > 9 and len(shots) < 5 and e.start[2] != 20:
        shots.append(e.damage)
        mod.redirect_bullet((500.0, 200.0, 20.0), (1.0, 0.0, 0.0))
"#,
    );
    // The first bots start the round again after a while, and later ones end it.
    let _ = b.server.console_command("physics_keep 1");
    b.add_bots(8);
    let place = |b: &Bench, n: usize| bodies(b)[n].1.origin;
    run_to(&mut b, 8.5);
    let (first, second) = (place(&b, 0), place(&b, 1));
    run_to(&mut b, 11.5);
    assert!((place(&b, 0) - first).length() > 60.0, "{}", place(&b, 0));
    b.run(20.0);
    assert!(place(&b, 1).x > second.x + 10.0, "{}", place(&b, 1));
}

#[test]
fn nothing_is_left_after_a_round_a_map_a_reload_or_an_unload() {
    let mut b = bench(&small_tower());
    run(&mut b, 2.0);
    assert_eq!(bodies(&b).len(), 8);
    let _ = b.server.console_command("sv_restart 1");
    run(&mut b, 2.0);
    assert_eq!(bodies(&b).len(), 0, "a new round");

    let mut b = bench(&small_tower());
    run(&mut b, 2.0);
    b.server.change_map(yard());
    // The timer of the tower has not come again yet.
    run(&mut b, 0.1);
    assert_eq!(bodies(&b).len(), 0, "a new map");

    for how in ["mod_reload physics", "mod_unload physics"] {
        let mut b = bench(&small_tower());
        run(&mut b, 2.0);
        assert_eq!(bodies(&b).len(), 8);
        let _ = b.server.console_command(how);
        b.run(0.5);
        assert_eq!(bodies(&b).len(), 0, "{how}");
    }
}

/// `crates.py` in the hands of a player.
fn with_commands() -> (Bench, Hand) {
    let source = std::fs::read_to_string(format!("{DIR}crates.py")).unwrap();
    let mut b = Bench::with_host(host(&[("crates", &source)]));
    b.server.set_file_provider(Box::new(Models));
    b.server.change_map(yard());
    let mut hand = Hand::join(&mut b);
    // Looks down the yard at the floor.
    hand.view = Vec3::new(6.0, 90.0, 0.0);
    (b, hand)
}

fn allow(b: &Bench, hand: &Hand) {
    let services = b.server.game().host.services();
    let flags = AdminFlags::parse_str("l");
    services.lock().admins.set_slot_flags(hand.slot(), flags);
}

#[test]
fn an_admin_builds_with_commands() {
    let (mut b, mut hand) = with_commands();
    hand.say(&mut b, "/tower 8");
    assert_eq!(bodies(&b).len(), 0, "not an admin");
    allow(&b, &hand);
    for (text, count) in [
        ("/tower 8", 8),
        ("/crate barrel", 9),
        ("/pyramid 3", 15),
        ("/dominoes 10", 25),
        ("/boom", 25),
        ("/clear", 0),
    ] {
        let before: Vec<(EdictId, EntVars)> = bodies(&b);
        let ((), lines) = logged(|| hand.say(&mut b, text));
        let wrong: Vec<_> = lines.iter().filter(|l| l.contains("Error")).collect();
        assert!(wrong.is_empty(), "{text}: {wrong:#?}");
        assert_eq!(bodies(&b).len(), count, "{text}");
        if text == "/boom" {
            let flew = |(old, new): (&(_, EntVars), &(_, EntVars))| {
                (old.1.origin - new.1.origin).length() > 60.0
            };
            assert!(before.iter().zip(&bodies(&b)).any(flew));
        }
    }
}

#[test]
fn dominoes_stand_until_something_touches_them() {
    // Both lean so far that they would fall.
    let mut b = bench(
        r#"
@mod.timer(2.0, repeat=False)
def make():
    physics.add("domino", (0, 400, 34), (20, 0, 0), True)
    physics.add("domino", (300, 400, 34), (20, 0, 0))

@mod.timer(6.0, repeat=False)
def touch():
    physics.push(physics.box((-60, 400, 40), 32), (500, 0, 0))
"#,
    );
    let lies = |b: &Bench| {
        let all = bodies(b);
        [0, 1].map(|n| all[n].1.origin.z < 20.0)
    };
    run_to(&mut b, 5.5);
    assert_eq!(lies(&b), [false, true]);
    run_to(&mut b, 8.5);
    assert_eq!(lies(&b), [true, true]);
}

#[test]
fn a_row_of_dominoes_goes_around_what_stands_in_its_way() {
    let (mut b, mut hand) = with_commands();
    allow(&b, &hand);
    // To the north of it there is a crate of the map, 64 high.
    assert!((b.server).set_client_origin(hand.slot(), Vec3::new(752.0, 500.0, 36.1)));
    hand.view = Vec3::new(60.0, 0.0, 0.0);
    hand.run(&mut b, 0.2);
    hand.say(&mut b, "/dominoes 40");
    hand.run(&mut b, 2.0);
    let all = bodies(&b);
    assert!((30..40).contains(&all.len()), "{}", all.len());
    let stands = |v: &EntVars| (30.0..34.0).contains(&v.origin.z) && v.velocity == Vec3::ZERO;
    assert!(all.iter().all(|(_, v)| stands(v)));
}

/// What a client gets while a tower stands and while it falls.
#[test]
fn a_falling_tower_fits_into_the_packets_of_a_client() {
    let (mut b, mut hand) = with_commands();
    b.server.console_command("sv_maxupdaterate 100");
    b.server.console_command("sv_maxrate 0");
    allow(&b, &hand);
    let part = |b: &mut Bench, hand: &mut Hand, name: &str, seconds: f64| {
        let before = hand.probe.stats();
        let dropped = b.server.net_stats().entity_blocks_dropped;
        hand.run(b, seconds);
        let after = hand.probe.stats();
        println!(
            "{name}: {} entities, {:.0} bytes a second, largest packet {}",
            hand.probe.entities().len(),
            (after.bytes_in - before.bytes_in) as f64 / seconds,
            after.largest_datagram
        );
        let now = b.server.net_stats().entity_blocks_dropped;
        assert_eq!(now, dropped, "{name}");
        assert_eq!(after.parse_errors, 0);
    };
    part(&mut b, &mut hand, "nothing", 1.0);
    hand.say(&mut b, "/tower 60");
    hand.run(&mut b, 4.0);
    // The place is at the wall: the tower stands before it, and all of it.
    let still = |(_, v): &(EdictId, EntVars)| v.velocity == Vec3::ZERO && v.origin.y < 1400.0;
    assert!(bodies(&b).iter().all(still));
    assert!(hand.probe.entities().len() >= 60);
    part(&mut b, &mut hand, "at rest", 1.0);
    assert!(hand.probe.entities().len() >= 60);
    hand.probe.send_stringcmd("say /boom");
    part(&mut b, &mut hand, "falls", 2.0);
}

/// A map of the game for the numbers below, when `SPEED_MAP` has its name.
fn map_of_the_game() -> Option<ServerMap> {
    let name = std::env::var("SPEED_MAP").ok()?;
    let vfs = Vfs::discover(None, VfsConfig::default()).unwrap();
    let raw = vfs.read_bytes(&format!("maps/{name}.bsp")).unwrap();
    let bsp = BspMap::load(&vfs, &name).unwrap();
    Some(ServerMap::from_bsp(&name, &raw, Arc::new(bsp)).unwrap())
}

fn usage(b: &Bench) -> PluginResmon {
    let all = b.server.game().host.resmon_snapshot();
    all.into_iter().find(|m| m.id == "physics").unwrap()
}

#[test]
fn a_slow_server_does_not_lose_the_bodies() {
    // A blast between three towers, and ever longer frames.
    let mut b = bench(
        r#"
@mod.timer(2.0, repeat=False)
def build():
    for n in range(180):
        x, y = n // 60 % 2 * 80, n // 120 * 80
        side = (n % 2 * 34 - 17, n // 2 % 2 * 34 - 17)
        assert physics.box((x + side[0], 400 + y + side[1], 16.1 + n % 60 // 4 * 32.1), 32)
    note("built")

@mod.timer(2.3, repeat=False)
def boom():
    physics.explode((30, 430, 20), 900, 500)
"#,
    );
    let _ = b.server.console_command("physics_max 200");
    until(&mut b, "built");
    let most = most_fuel(
        &mut b,
        (0..100).map(|n| [0.01, 0.01, 0.02, 0.05, 0.1][n / 20]),
    );
    assert_eq!(bodies(&b).len(), 180, "the plugin was stopped");
    assert!(most < 8_000_000, "{most}");
}

#[test]
fn blasts_in_many_towers_at_once_do_not_stop_it() {
    // Each crate flies into others in the same moment, and all of them look for walls anew.
    let mut b = bench(
        r#"
towers = [(x * 150, 350 + y * 200) for x in range(-2, 2) for y in range(2)]

@mod.timer(2.0, repeat=False)
def build():
    for n in range(192):
        x, y = towers[n // 24]
        side = (n % 2 * 34 - 17, n // 2 % 2 * 34 - 17)
        assert physics.box((x + side[0], y + side[1], 16.1 + n % 24 // 4 * 32.1), 32)
    note("built")

@mod.timer(3.0, repeat=False)
def boom():
    note("boom")
    for x, y in towers:
        physics.explode((x, y - 60, 20), 900, 350)
"#,
    );
    let _ = b.server.console_command("physics_max 200");
    until(&mut b, "built");
    let most = most_fuel(&mut b, std::iter::repeat_n(0.01, 90));
    assert!(most < 8_000_000, "{most}");
    until(&mut b, "boom");
    let most = most_fuel(&mut b, std::iter::repeat_n(0.01, 150));
    assert_eq!(bodies(&b).len(), 192, "the plugin was stopped");
    assert!(most < 8_000_000, "{most}");
}

/// Runs until the plugin of the test has said this.
fn until(b: &mut Bench, word: &str) {
    while !b.stored("play", "said").is_some_and(|s| s.contains(word)) {
        run(b, 0.01);
    }
}

/// The most that the module needed in one of these frames. It may use 10 million.
fn most_fuel(b: &mut Bench, frames: impl Iterator<Item = f64>) -> u64 {
    let (mut most, mut before) = (0, usage(b).fuel_used);
    for seconds in frames {
        b.frame(seconds);
        let now = usage(b).fuel_used;
        most = most.max(now.saturating_sub(before));
        before = now;
    }
    most
}

/// A tower stands until a blast. Then the game goes back, and the tower stands as before, for the
/// players and for the physics: the next blast throws it, too, and all of it comes to rest.
#[test]
fn a_blown_up_tower_stands_again_when_the_game_goes_back() {
    let mut b = bench(&format!(
        "{TOWER}{}
@mod.timer(6.5, repeat=False)
def boom():
    physics.remove(60)
    physics.explode((0, 340, 20), 900, 350)

@mod.timer(11.0, repeat=False)
def look():
    note(str(physics.count()))
    physics.explode((0, 340, 20), 900, 350)
",
        rewind(8.0, 2.0)
    ));
    run_to(&mut b, 6.0);
    let before = bodies(&b);
    assert_eq!(before.len(), 60);
    let top = |all: &[(EdictId, EntVars)]| all.iter().map(|(_, v)| v.origin.z).fold(0.0, f32::max);
    assert!(top(&before) > 14.0 * 32.0, "{}", top(&before));
    assert!(before.iter().all(|(_, v)| v.velocity == Vec3::ZERO));
    run_to(&mut b, 7.0);
    let flying = bodies(&b);
    let fast = flying.iter().filter(|(_, v)| v.velocity.length() > 100.0);
    assert!(fast.count() > 20);
    run_to(&mut b, 7.9);
    let blown = bodies(&b);
    assert_eq!(blown.len(), 59);
    let far = |a: &[(EdictId, EntVars)], b: &[(EdictId, EntVars)]| {
        let of = |id| b.iter().find(|(other, _)| *other == id);
        let moved = |(id, v): &(EdictId, EntVars)| {
            of(*id).map_or(f32::MAX, |(_, w)| v.origin.distance(w.origin))
        };
        a.iter().map(moved).fold(0.0, f32::max)
    };
    assert!(far(&blown, &before) > 100.0);
    run_to(&mut b, 10.5);
    assert_eq!(b.stored("play", "said").unwrap(), "True there ");
    let again = bodies(&b);
    assert_eq!(again.len(), 60);
    // It was at rest then, and nothing pushes it now.
    let off = far(&before, &again);
    assert!(off < 1.0, "{off}");
    // The physics has all of them, too: another blast throws them.
    run_to(&mut b, 12.0);
    assert!(b.stored("play", "said").unwrap().ends_with("60 "));
    assert!(far(&again, &bodies(&b)) > 100.0);
    run(&mut b, 11.5);
    let after = bodies(&b);
    assert_eq!(after.len(), 60, "one has left the map");
    assert!(top(&after) < 300.0, "{}", top(&after));
    assert!(after.iter().all(|(_, v)| v.velocity == Vec3::ZERO));
    assert!(after.iter().all(|(_, v)| v.origin.z > 5.0));
}

/// Back into the middle of a blast: everything flies on from there, and nothing is lost. That what
/// flies comes to rest is in the test before, and for so many bodies in the tests of the plugin.
#[test]
fn many_bodies_go_back_into_the_air_and_fly_on() {
    let mut b = bench(&format!(
        "{}
@mod.timer(2.0, repeat=False)
def build():
    for n in range(200):
        physics.box((n % 12 * 60 - 330, 200 + n // 12 % 5 * 60, 40 + n // 60 * 60), 32)

@mod.timer(2.6, repeat=False)
def boom():
    for x in (-250, 250):
        physics.explode((x, 300, 0), 500, 300)
",
        rewind(3.8, 0.6)
    ));
    let _ = b.server.console_command("physics_max 200");
    run_to(&mut b, 3.7);
    let moving = |b: &Bench| {
        let all = bodies(b);
        all.iter().filter(|(_, v)| v.velocity != Vec3::ZERO).count()
    };
    let (mut there, mut before) = (false, 0);
    for _ in 0..200 {
        before = usage(&b).fuel_used;
        run(&mut b, 0.01);
        there = b.stored("play", "said").is_some_and(|s| s == "True there ");
        if there {
            break;
        }
    }
    assert!(there, "{:?}", b.stored("play", "said"));
    assert_eq!(bodies(&b).len(), 200);
    let flying = moving(&b);
    // The module may use 10 million in one call, and this is one call and a frame.
    let fuel = usage(&b).fuel_used - before;
    assert!(fuel < 8_000_000, "{fuel}");
    assert!(flying > 40, "{flying}");
    run(&mut b, 0.1);
    assert!(moving(&b) > flying / 2, "they stopped in the air");
    let all = bodies(&b);
    assert_eq!(all.len(), 200);
    assert!(all.iter().all(|(_, v)| v.origin.z > 0.0));
}

/// How long a frame takes, with towers that stand and that a blast throws over.
/// `cargo test --release -p cs-mod-py --test physics -- --ignored --nocapture speed`
#[test]
#[ignore = "prints numbers, for a release build"]
fn speed() {
    for (count, bots) in [(0, 31), (15, 31), (60, 31), (120, 31), (60, 0)] {
        let mut b = bench(&format!(
            r#"
towers = []

# Towers near the spawns, wherever there is room, up to 15 crates high.
@mod.timer(10.0, repeat=False)
def build():
    left = {count}
    for spawn in mod.entities("info_player_start") + mod.entities("info_player_deathmatch"):
        for dx, dy in ((0, 300), (300, 0), (0, -300), (-300, 0)):
            x, y, z = spawn.origin
            at = (x + dx, y + dy, z)
            if mod.trace_hull(spawn.origin, at, 1, 1).fraction < 1:
                continue
            x, y, z = mod.trace_line(at, (x + dx, y + dy, z - 1000), 1).end
            room = mod.trace_line(at, (x, y, z + 1000), 1).end[2] - z
            high = min(15, int(room / 32.1), left // 4)
            if high < 1 or any(abs(x - t[0]) + abs(y - t[1]) < 160 for t in towers):
                continue
            towers.append((x, y, z))
            for n in range(high * 4):
                side_x, side_y = n % 2 * 34 - 17, n // 2 % 2 * 34 - 17
                physics.box((x + side_x, y + side_y, z + 16.1 + n // 4 * 32.1), 32)
            left -= high * 4

@mod.timer(17.0, repeat=False)
def boom():
    note("boom")
    for x, y, z in towers:
        physics.explode((x, y - 60, z + 20), 900, 350)
"#
        ));
        if let Some(map) = map_of_the_game() {
            b.server.change_map(map);
        }
        b.add_bots(bots);
        // One player with the original's rates sees it all.
        let mut hand = Hand::join(&mut b);
        hand.run(&mut b, 4.0);
        let part = |b: &mut Bench, hand: &mut Hand, name: &str| {
            let frames = 128;
            let before = hand.probe.stats().bytes_in;
            let fuel = usage(b).fuel_used;
            let mut whole = Vec::new();
            for _ in 0..frames {
                let start = Instant::now();
                hand.run(b, 0.01);
                whole.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            let bytes = (hand.probe.stats().bytes_in - before) as f64 / frames as f64 * 100.0;
            let used = usage(b);
            let fuel = (used.fuel_used - fuel) / frames as u64;
            whole.sort_by(f64::total_cmp);
            // The host counts the last 128 calls.
            println!(
                "{} of {count} crates, {bots} bots, {name}: {fuel} fuel a frame, physics {:.2} ms, 99 % {:.2}; whole frame {:.2} ms, 99 % {:.2}; {bytes:.0} bytes a second, {} entities",
                bodies(b).len(),
                used.avg_us_per_tick / 1000.0,
                used.p99_us_per_tick as f64 / 1000.0,
                whole[frames / 2],
                whole[frames * 99 / 100],
                hand.probe.entities().len(),
            );
        };
        // Joining takes eight seconds; the towers are there after nine, the blast comes after 16.
        part(&mut b, &mut hand, "at rest");
        while !b.stored("play", "said").is_some_and(|s| s.contains("boom")) {
            hand.run(&mut b, 0.01);
        }
        part(&mut b, &mut hand, "falling");
    }
}
