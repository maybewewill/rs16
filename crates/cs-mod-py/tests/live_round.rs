//! The round and the map.

mod bench;

use bench::Bench;
use bench::wasm::{host_with_wasm, rust_plugin};

use bench::said;

const WATCH: &str = r#"
from cs16 import Player

@mod.timer(2.0, repeat=False)
def look():
    r = mod.round
    note(f"{r.freeze} {r.number} {r.ct_score} {r.t_score} {r.winner} {r.time_left > 0}")
    note(f"{mod.time_left} {mod.objectives}")

@mod.timer(2.2, repeat=False)
def plant():
    note(f"{mod.round.bomb}")
    mod.server_exec("csmod_plant_c4 0 64 40")

@mod.timer(2.6, repeat=False)
def after():
    note(mod.round.bomb)
"#;

#[test]
fn a_plugin_reads_the_round_and_the_bomb() {
    // With one team only no round has started, so the freeze of the first one still holds.
    let seen = said(&[("watch", WATCH)], 1, 2.5);
    assert_eq!(seen[0], "True 1 0 0 None True 0 0 None planted");
}

#[test]
fn a_rust_plugin_reads_the_round() {
    let permissions = r#""entities", "timers", "storage", "commands""#;
    let wasm = rust_plugin("live_b_rs");
    let mut b = Bench::with_host(host_with_wasm("live_b_rs", permissions, wasm));
    b.add_bots(1);
    b.run(1.5);
    assert!(b.active("live_b_rs"));
    let said = b.stored("live_b_rs", "round");
    assert_eq!(said.as_deref(), Some("1 true 0 0"));
}
