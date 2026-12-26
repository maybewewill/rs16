//! What plugins cost a server with 32 bots. Prints, checks nothing:
//! `cargo test -p cs-mod-py --test speed -- --ignored --nocapture`

mod bench;

use std::path::Path;
use std::time::Instant;

use bench::{Bench, host_with};
use cs_engine::Operator;
use cs_mod_host::{PythonLines, ServerModHost, load_package_dir};
use cs_mod_py::attach_python_runtime;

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
