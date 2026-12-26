//! The timers of a plugin that starts in the middle of a map count from then.

mod bench;

use bench::wasm::host_with_wasm;
use bench::{Bench, host_with, logged, plugin};
use cs_mod_host::{ModStatus, compile_wat_to_wasm};

const LATER: &str = r#"
@mod.timer(2.0, repeat=False)
def later():
    note("once")

@mod.timer(2.0)
def often():
    note("again")
"#;

/// A server that has run for 20 seconds with the plugin `later`, which is there as a file.
fn bench(name: &str) -> Bench {
    let dir = std::env::temp_dir().join(format!("live-timers-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("later.py");
    std::fs::write(&file, plugin("later", LATER)).unwrap();
    let mut host = host_with(&[]);
    host.load_python_file(&file).unwrap();
    let mut b = Bench::with_host(host);
    b.run(20.0);
    b
}

fn reload(b: &mut Bench) {
    let answer = b.server.console_command("mod_reload later");
    assert!(format!("{answer:?}").contains("reloaded"), "{answer:?}");
}

/// What the timers note within `seconds`.
fn new(b: &mut Bench, seconds: f64) -> String {
    let before = b.stored("later", "said").unwrap().len();
    b.run(seconds);
    b.stored("later", "said").unwrap()[before..].to_string()
}

#[test]
fn a_plugin_loaded_anew_waits_as_long_as_the_first_time() {
    let mut b = bench("reload");
    reload(&mut b);
    assert_eq!(new(&mut b, 1.8), "");
    assert_eq!(new(&mut b, 0.4), "once again ");
    assert_eq!(new(&mut b, 1.6), "");
    assert_eq!(new(&mut b, 0.4), "again ");
}

/// The clock of the server starts again with a map.
#[test]
fn a_change_of_the_map_does_not_make_a_timer_late() {
    let mut b = bench("before");
    reload(&mut b);
    b.change_map();
    // Timers count on the clock of the map, and that begins with a step of 0.8 seconds.
    assert_eq!(new(&mut b, 1.0), "", "the plugin is loaded on the old map");
    assert_eq!(new(&mut b, 0.4), "once again ");

    let mut b = bench("after");
    b.change_map();
    reload(&mut b);
    assert_eq!(new(&mut b, 1.8), "", "it is loaded before the first frame");
    assert_eq!(new(&mut b, 0.4), "once again ");
}

/// Its timer traps 1 second after each start.
const BREAKS: &str = r#"(module
    (import "cs16_mod" "timer_after" (func $after (param i32 i32 i32) (result i32)))
    (func (export "cs_mod_init") (result i32)
        (drop (call $after (i32.const 1000) (i32.const 1) (i32.const 0)))
        (i32.const 0))
    (func (export "cs_mod_timer") (param i32 i32) (result i32)
        unreachable))"#;

/// Before, all of its five starts were over after five frames.
#[test]
fn a_module_that_is_started_again_waits_too() {
    let wasm = compile_wat_to_wasm(BREAKS).unwrap();
    let (b, lines) = logged(|| {
        let mut b = Bench::with_host(host_with_wasm("breaks", "\"timers\"", wasm));
        b.run(3.5);
        b
    });
    let again = lines.iter().filter(|l| l.contains("it is started again"));
    assert!((3..=4).contains(&again.count()), "{lines:#?}");
    assert_eq!(b.status("breaks"), Some(ModStatus::Active));
}
