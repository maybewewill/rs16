//! What plugins cost a server with 32 bots. Prints, checks nothing:
//! `cargo test -p cs-mod-py --test speed -- --ignored --nocapture`

mod bench;

use std::path::Path;
use std::time::Instant;

use bench::{Bench, host_with};
use cs_mod_host::load_package_dir;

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
