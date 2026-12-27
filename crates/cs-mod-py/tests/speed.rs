//! What plugins cost a server with 32 bots. Prints, checks nothing:
//! `cargo test -p cs-mod-py --test speed -- --ignored --nocapture`

mod bench;
mod plain;

use std::path::Path;
use std::time::Instant;

use bench::wasm::{go_plugin, host_with_wasm};
use bench::{Bench, host_with};
use cs_engine::Operator;
use cs_mod_host::{PythonLines, ServerModHost, load_package_dir};
use cs_mod_py::attach_python_runtime;

/// How long the server stands still when a module in Go never comes back, and when it starts again.
#[test]
#[ignore = "a measurement"]
fn a_module_that_breaks_and_starts_again() {
    let host = host_with_wasm(
        "endless",
        "\"timers\", \"storage\"",
        go_plugin("endless_go"),
    );
    let mut b = Bench::with_host(host);
    for frame in 0..400 {
        let start = Instant::now();
        b.run(0.01);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if ms > 1.0 {
            println!("frame {frame}: {ms:.1} ms");
        }
    }
}

/// Asks every frame for every player, and looks at what all of them do.
const EVERY_COMMAND: &str = r#"
from cs16 import mod, HookAction

@mod.info(id="busy", version="1.0.0", permissions=["entities"])
def _meta():
    pass

@mod.hook("player_pre_think", phase="post")
def think(ev):
    if ev.player.health < 0:
        ev.player.set_health(1)
    return HookAction.CONTINUE
"#;

const EVERY_SOUND: &str = r#"
from cs16 import mod

@mod.info(id="sounds", version="1.0.0", permissions=["entities", "timers", "storage", "sound"])
def _meta():
    pass

heard = [0]

@HOOK
def sound(e):
    heard[0] += 1

@mod.hook("start_frame", 0)
def frame(e):
    for p in mod.players():
        p.emit_sound("player/die1.wav")

@mod.timer(1.0)
def tell():
    mod.storage.set("heard", heard[0])
"#;

const SELDOM: &str = r#"
from cs16 import mod

@mod.info(id="seldom", version="1.0.0", permissions=["entities", "timers"])
def _meta():
    pass

@mod.timer(1.0)
def tick():
    for p in mod.players():
        p.set_armor(50)
"#;

const KEEPS: &str = r#"
from cs16 import mod, Rewind

@mod.info(id="keeps", version="1.0.0", permissions=["entities"])
def _meta():
    pass

past = Rewind(seconds=30)
"#;

/// The memory of this program in megabytes.
fn memory() -> f64 {
    let id = std::process::id();
    if let Ok(text) = std::fs::read_to_string("/proc/self/statm") {
        let pages = text.split(' ').nth(1).and_then(|n| n.parse::<f64>().ok());
        return pages.unwrap_or(0.0) * 4096.0 / 1e6;
    }
    let told = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {id}"), "/FO", "CSV", "/NH"])
        .output();
    let text = told.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let text = text.unwrap_or_default();
    let digits = text.rsplit("\",\"").next().unwrap_or_default();
    let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
    digits.parse::<f64>().unwrap_or(0.0) * 1024.0 / 1e6
}

/// Runs `seconds` and gives the usual frame, the usual one of those in which the whole game is
/// copied (one in fifty, always at the same distance), and the longest. The bots now and then need
/// much longer than all the rest; a mean would show nothing else.
fn frames(mut run: impl FnMut(f64), seconds: f64) -> [f64; 3] {
    let all: Vec<f64> = (0..(seconds * 100.0) as u32)
        .map(|_| {
            let start = Instant::now();
            run(0.01);
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    let usual = |of: &mut dyn Iterator<Item = &f64>| {
        let mut of: Vec<f64> = of.copied().collect();
        of.sort_by(f64::total_cmp);
        of[of.len() / 2]
    };
    let nth = |n: usize| usual(&mut all.iter().skip(n).step_by(50));
    let copied = (0..50).map(nth).fold(0.0, f64::max);
    let longest = all.iter().copied().fold(0.0, f64::max);
    [usual(&mut all.iter()), copied, longest]
}

/// On the map that is the largest file and on the one with the most entities.
#[test]
#[ignore = "a measurement"]
fn the_past_with_32_bots() {
    let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
        println!("no game files");
        return;
    };
    let size = |name: &String| {
        vfs.read_bytes(&format!("maps/{name}.bsp"))
            .map_or(0, |b| b.len())
    };
    let load = |name: &String| cs_assets::bsp::BspMap::load(&vfs, name).ok();
    let maps = vfs.list_maps();
    let largest = maps.iter().max_by_key(|name| size(name)).unwrap();
    let fullest = maps
        .iter()
        .max_by_key(|name| load(name).map_or(0, |b| b.entities.len()));
    for name in [largest, fullest.unwrap()] {
        for (what, plugins) in [("off", &[][..]), ("30 seconds", &[("keeps", KEEPS)][..])] {
            let raw = vfs.read_bytes(&format!("maps/{name}.bsp")).unwrap();
            let bsp = std::sync::Arc::new(load(name).unwrap());
            let map = cs_engine::ServerMap::from_bsp(name, &raw, bsp).unwrap();
            let mut game = cs_game::CsGame::new();
            game.load_bot_assets(&vfs);
            let mut bench = Bench::on(map, game, host_with(plugins));
            let _ = bench.server.console_command("mp_roundtime 9");
            bench.add_bots(32);
            bench.run(5.0);
            let before = memory();
            // The bots do the same in both, so the difference is the past.
            let first = frames(|s| bench.run(s), 30.0);
            let grown = memory() - before;
            let then = frames(|s| bench.run(s), 10.0);
            let kept = bench
                .server
                .outside_frame(|_, eng| (eng.past_kept(), eng.entity_ids().len()));
            println!("{name}, {what}: {} entities, {:.1} s kept", kept.1, kept.0);
            println!("  usual, with a copy, longest: {first:.3?} {then:.3?} ms; +{grown:.0} MB");
        }
    }
}

/// A player with the original client and 31 bots on a real map.
#[test]
#[ignore = "a measurement"]
fn the_showpieces_with_31_bots() {
    let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
        println!("no game files");
        return;
    };
    let nothing: &[&str] = &[];
    let commander = ["say /commander", "menuselect 1"];
    for name in ["de_dust2", "cs_assault"] {
        for (plugin, line, says) in [
            (None, "", nothing),
            (Some("mods/show/commander"), "", &commander[..]),
            (
                Some("mods/show/battle_royale"),
                "battle_royale 1; battle_time 60",
                nothing,
            ),
        ] {
            let raw = vfs.read_bytes(&format!("maps/{name}.bsp")).unwrap();
            let bsp = cs_assets::bsp::BspMap::load(&vfs, name).unwrap();
            let map = cs_engine::ServerMap::from_bsp(name, &raw, std::sync::Arc::new(bsp));
            let mut game = cs_game::CsGame::new();
            game.load_bot_assets(&vfs);
            let paths: Vec<&str> = plugin.into_iter().collect();
            let files = cs_engine::ServerAssets::default();
            let configs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
            let (host, map) = (host_with(&[("times", TIMES)]), map.unwrap());
            let mut b = plain::Bench::with_game(game, host, &paths, files, map, &configs);
            for line in ["mp_autoteambalance 0", "mp_limitteams 0", "mp_roundtime 9"]
                .into_iter()
                .chain(line.split("; "))
            {
                let _ = b.server.console_command(line);
            }
            let ann = b.join("Ann", 1, false);
            for _ in 0..31 {
                let _ = b.server.console_command("bot_add");
            }
            b.run(2.0);
            let _ = b.server.console_command("mp_freezetime 3");
            let _ = b.server.console_command("sv_restart 1");
            b.run(3.0);
            for words in says {
                b.send(ann, words);
                b.run(0.5);
            }
            let ms = frames(|s| b.run(s), 20.0);
            println!("{name}, {plugin:?}: usual, one of fifty, longest: {ms:.3?} ms");
            if !says.is_empty() {
                // An order to all of them, in eight directions.
                let orders = (0..8).map(|way| {
                    b.players[ann].angles = [40.0, 45.0 * way as f32, 0.0];
                    b.run(0.2);
                    b.players[ann].buttons = 1 << 11;
                    let [_, _, longest] = frames(|s| b.run(s), 1.0);
                    b.players[ann].buttons = 0;
                    b.run(0.2);
                    longest
                });
                let orders: Vec<f64> = orders.collect();
                println!("  the longest frame after an order to all: {orders:.1?} ms");
            }
            println!("  {:?}", b.server.console_command("worst"));
            b.finish();
        }
    }
}

fn heard(b: &Bench) -> u32 {
    let told = b.stored("sounds", "heard").unwrap_or_default();
    told.parse().unwrap_or(0)
}

/// The longest calls of the other plugins.
const TIMES: &str = r#"
from cs16 import mod

@mod.info(id="times", version="1", permissions=["entities", "commands", "timers"])
def _meta():
    pass

worst = []

@mod.timer(0.9)
def look():
    for call in mod.call_times() or []:
        if call.plugin != "times":
            worst.append((round(call.worst, 1), call.what, round(mod.time)))

@mod.console_command("worst")
def tell(player, words):
    """The ten longest: milliseconds, what, and when."""
    return str(sorted(worst, reverse=True)[:10])
"#;

fn milliseconds(mut bench: Bench) -> f64 {
    bench.add_bots(32);
    bench.run(2.0);
    let mut best = f64::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        bench.run(1.0);
        best = best.min(start.elapsed().as_secs_f64() * 10.0);
    }
    best
}

#[test]
#[ignore = "a measurement"]
fn a_frame_with_32_bots() {
    let none = milliseconds(Bench::new(&[]));
    println!("no plugin        {none:.3} ms a frame");
    let seldom = milliseconds(Bench::new(&[("seldom", SELDOM)]));
    println!("a timer (Python) {seldom:.3} ms");
    let busy = milliseconds(Bench::new(&[("busy", EVERY_COMMAND)]));
    println!("pre think (Python) {busy:.3} ms");
    for own in [false, true] {
        for hook in ["", "@mod.hook(\"entity_sound\", 0)"] {
            let mut source = EVERY_SOUND.replace("@HOOK", hook);
            if !own {
                source = source.replace("\"start_frame\"", "\"round_end\"");
            }
            let mut b = Bench::new(&[("sounds", &source)]);
            b.add_bots(32);
            b.run(2.0);
            let before = heard(&b);
            let [usual, _, longest] = frames(|s| b.run(s), 20.0);
            let heard = heard(&b) - before;
            println!(
                "own sounds {own}, {hook:?}: {usual:.3} ms, longest {longest:.3} ms, {heard} heard"
            );
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut host = host_with(&[]);
    let zombie = load_package_dir(&root.join("mods/gamemodes/zombie_plague")).unwrap();
    host.load_package(zombie).unwrap();
    let wasm = milliseconds(Bench::with_host(host));
    println!("Zombie Plague (WASM) {wasm:.3} ms");
}

/// How long a typed line holds up the server until its limit ends it.
#[test]
#[ignore = "a measurement"]
fn an_endless_typed_line() {
    let mut host = ServerModHost::new().with_python_lines(PythonLines::Here);
    let dir = std::env::temp_dir().join(format!("endless-{}", std::process::id()));
    host.set_configs_dir(&dir);
    attach_python_runtime(&mut host);
    let mut b = Bench::with_host(host);
    b.add_bots(31);
    for line in [
        "for i in range(500): mod.add_place('point', 'p%d' % i, (i, i, i))",
        "big = 'x' * 200000",
        "words = ['word'] * 20000",
        "data = PlayerData(points=0)",
    ] {
        let said = b
            .server
            .operator_command(&format!("py {line}"), Operator::Here);
        println!("{line} -> {said:?}");
    }
    for line in [
        "while True: pass",
        "while True: x = [1, 2, 3]",
        "while True: mod.players()",
        "while True: mod.entities()",
        "while True: mod.trace_line((0, 0, 64), (900, 900, 64))",
        "while True: mod.entities_in_sphere((0, 0, 0), 9999)",
        "while True: sorted(range(1000))",
        "while True: 'x' * 100000",
        "while True: mod.players()[0].chat('x')",
        "while True: mod.places()",
        "while True: mod.save_places()",
        "while True: 'y' in big",
        "while True: ' '.join(words)",
        "while True: json.dumps(words)",
        "while True: big.replace('x', 'yy')",
        "while True: sorted(words)",
        "while True: words + words",
        "while True: data[mod.players()[0]].points = 5",
        "while True: mod.create_entity('info_target')",
    ] {
        let start = Instant::now();
        let said = b
            .server
            .operator_command(&format!("py {line}"), Operator::Here);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        println!("{ms:7.1} ms  {line}  -> {said:?}");
        b.run(0.1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Plugin code of every kind, without a server around it: (name, passes, source). `work()` is one
/// pass.
const WORK: &[(&str, u32, &str)] = &[
    (
        "loops and numbers",
        20,
        r#"
def work():
    total = 0
    for i in range(3000):
        if i % 3 == 0:
            total += i * 2
        else:
            total -= 1
    n = 0
    while n < 2000:
        n += 1
    return total
"#,
    ),
    (
        "calls",
        20,
        r#"
def add(a, b=1):
    return a + b

def fib(n):
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)

def work():
    x = 0
    for i in range(1500):
        x = add(x, i)
        x = add(x)
    return x + fib(14)
"#,
    ),
    (
        "lists, dicts and texts",
        20,
        r#"
def work():
    seen = {}
    words = "the quick brown fox jumps over the lazy dog the end".split()
    for i in range(60):
        for w in words:
            seen[w] = seen.get(w, 0) + 1
    names = [w.upper() for w in words if len(w) > 3]
    pairs = sorted(seen.items(), key=lambda p: (-p[1], p[0]))
    text = ", ".join([f"{k}={v}" for k, v in pairs])
    rows = []
    for i in range(300):
        rows.append((i % 7, str(i)))
    rows.sort()
    return len(text) + len(names) + len(rows)
"#,
    ),
    (
        "classes",
        20,
        r#"
class Body:
    def __init__(self, x, y):
        self.x = x
        self.y = y
        self.hits = 0

    def move(self, dx, dy):
        self.x += dx
        self.y += dy
        return self.x * self.x + self.y * self.y

    def hit(self):
        self.hits += 1

def work():
    all = [Body(i, i * 2) for i in range(20)]
    far = 0
    for step in range(40):
        for b in all:
            if b.move(1, -1) > 500:
                b.hit()
                far += 1
    return far + sum([b.hits for b in all])
"#,
    ),
];

/// The time and the steps of plugin code alone. `OPT=1` in the name of the profile changes the
/// numbers, so compare only runs of the same build.
#[test]
#[ignore = "a measurement"]
fn plugin_code_alone() {
    use cs_mod_py::{parser::parse_source, vm::PyVm};
    for (name, passes, source) in WORK {
        let text = format!("{source}\nfor _ in range({passes}):\n    result = work()\n");
        let program = parse_source("work.py", &text).unwrap();
        let mut best = f64::MAX;
        let mut fuel = 0;
        for _ in 0..7 {
            let mut vm = PyVm::new("work", "work.py", 64 << 20).unwrap();
            let start = Instant::now();
            vm.exec_program(&program, 100_000_000, None).unwrap();
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
            fuel = vm.fuel_used();
        }
        let each = f64::from(*passes);
        println!(
            "{name}: {:.3} ms and {:.0} steps for one pass",
            best / each,
            fuel as f64 / each
        );
    }
}
