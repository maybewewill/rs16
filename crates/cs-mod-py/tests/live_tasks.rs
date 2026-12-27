//! `Scheduler`: functions of plugins that run later.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, logged, plugin, said};
use cs_mod_host::crash_dump::{ModFaultDump, replay_fault_dump_python};

const SCHEDULER: &str = "from cs16 import Scheduler\ntasks = Scheduler()\n";

fn with_tasks(body: &str) -> String {
    format!("{SCHEDULER}{body}")
}

const ORDER: &str = r#"
def one(): note("one")
def thrice(): note("tick")

@mod.timer(0.1, repeat=False)
def start():
    tasks.after(0.35, one)
    t = tasks.every(0.1, thrice, times=3)
    tasks.next_frame(lambda: note("next"))
    note(f"{t.exists()} {0.05 < t.left() < 0.11}")
    tasks.after(0.6, lambda: note(f"{t.exists()} {t.left()} {t.cancel()}"))
"#;

#[test]
fn tasks_run_in_their_order_and_as_often_as_asked() {
    let order = said(&[("order", &with_tasks(ORDER))], 0, 1.0);
    assert_eq!(
        order[0],
        "True True next tick tick tick one False None False"
    );
}

const HANDLES: &str = r#"
def moved(): note("moved")

@mod.timer(0.1, repeat=False)
def start():
    gone = tasks.after(0.2, lambda: note("never"))
    note(f"{tasks.exists(gone)} {tasks.cancel(gone)} {tasks.exists(gone)} {tasks.cancel(gone)}")
    late = tasks.after(100, moved)
    note(str(late.change(0.1)))
    tasks.after(0.2, lambda: note("old"), name="door")
    tasks.after(0.2, lambda: note("new"), name="door")
    note(f"{tasks.exists('door')} {tasks.exists('window')}")
    loop = tasks.every(0.05, lambda: stop())
    def stop():
        note("stop")
        loop.cancel()
"#;

#[test]
fn a_task_can_be_cancelled_moved_and_replaced() {
    let handles = said(&[("handles", &with_tasks(HANDLES))], 0, 1.0);
    assert_eq!(
        handles[0],
        "True True False False True True False stop moved new"
    );
}

const PLAYER: &str = r#"
class Greeter:
    def hello(self, player):
        note("hello" if player == mod.players()[0] else "wrong")
    def bye(self):
        note("bye")

@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    tasks.after(0.1, Greeter().hello, player=p)
    tasks.after(0.2, Greeter().bye, player=p)
    tasks.after(0.5, lambda who: note("ghost"), player=p)
    tasks.after(0.6, lambda: note("still here"))
    tasks.after(0.3, lambda: p.kick("test"))
"#;

#[test]
fn a_task_of_a_player_gets_them_and_ends_when_they_leave() {
    let player = said(&[("player", &with_tasks(PLAYER))], 1, 3.0);
    assert_eq!(player[0], "hello bye still here");
}

const MAPS: &str = r#"
tasks.after(0.2, lambda: note("map"))

@tasks.every(0.4, times=1)
def once():
    note("once")
    if mod.storage.get("asked", "") == "":
        mod.storage.set("asked", "yes")
        tasks.after(1, lambda: note("lost"))
        tasks.after(1, lambda: note("kept"), keep=True)
"#;

#[test]
fn tasks_end_with_the_map_unless_they_are_kept() {
    let source = plugin("maps", &with_tasks(MAPS));
    let mut b = Bench::new(&[("maps", &source)]);
    b.run(0.6);
    assert_eq!(b.stored("maps", "said").unwrap(), "map once ");
    b.change_map();
    b.run(2.0);
    // What was asked for while loading starts again; `kept` had 0.8 seconds left.
    assert_eq!(b.stored("maps", "said").unwrap(), "map once map once kept ");
}

const WRONG: &str = r#"
def refused(what):
    try:
        what()
        note("done")
    except (ValueError, TypeError) as why:
        note(str(why).replace(" ", "_"))

@mod.timer(0.1, repeat=False)
def start():
    refused(lambda: tasks.after(-1, start))
    refused(lambda: tasks.after(1, "start"))
    refused(lambda: tasks.after(1, start, player=mod.entity(0)))
    for n in range(512):
        tasks.after(100, start)
    refused(lambda: tasks.after(100, start))
"#;

#[test]
fn nonsense_is_refused() {
    let wrong = said(&[("wrong", &with_tasks(WRONG))], 0, 0.5);
    let words: Vec<&str> = wrong[0].split(' ').collect();
    assert!(words[0].contains("from_0_to_30_days"), "{words:?}");
    assert!(
        words[1].contains("must_be_a_function,_not_str"),
        "{words:?}"
    );
    assert!(words[2].contains("a_player_who_is_in"), "{words:?}");
    assert!(words[3].contains("512_tasks_already"), "{words:?}");
}

const RELOAD: &str = r#"
@mod.timer(0.1, repeat=False)
def start():
    tasks.after(1, lambda: note("late"), keep=True)
    tasks.every(0.2, lambda: note("tick"))
"#;

#[test]
fn a_plugin_that_is_loaded_anew_or_gone_leaves_no_task() {
    let old = plugin("reload", &with_tasks(RELOAD));
    let new = plugin("reload", "");
    let mut b = Bench::new(&[("reload", &old)]);
    b.run(0.4);
    assert_eq!(b.stored("reload", "said").unwrap(), "tick ");
    let host = &mut b.server.game_mut().host;
    host.load_python_source("reload", "reload.py", &new, None)
        .unwrap();
    b.run(2.0);
    assert_eq!(b.stored("reload", "said").unwrap(), "tick ");
    let host = &mut b.server.game_mut().host;
    host.load_python_source("reload", "reload.py", &old, None)
        .unwrap();
    b.run(0.2);
    assert!(b.server.game_mut().host.unload_mod("reload"));
    let ((), lines) = logged(|| b.run(2.0));
    assert!(lines.iter().all(|l| !l.contains("reload")), "{lines:?}");
}

const BROKEN: &str = r#"
tasks.after(0.25, lambda: note("fine"))
@tasks.every(0.1, times=3)
def broken():
    note("x")
    return [][1]
"#;

#[test]
fn an_error_in_a_task_is_told_and_the_others_go_on() {
    let source = plugin("broken", &with_tasks(BROKEN));
    let mut b = Bench::new(&[("broken", &source)]);
    let ((), lines) = logged(|| b.run(1.0));
    assert_eq!(b.stored("broken", "said").unwrap(), "x x fine x ");
    let told = lines.iter().find(|l| l.contains("IndexError"));
    let told = told.expect("the error is in the log");
    assert!(
        told.contains("callback(") && told.contains("in broken"),
        "{told}"
    );
    // The recorded fault can be run again, with the old source and with a mended one.
    let dump = b.server.game().host.latest_fault().unwrap();
    let dump = ModFaultDump::from_json(&dump.to_json()).unwrap();
    let again = |source: &str| replay_fault_dump_python(&dump, source).outcome.is_fault();
    assert!(again(&source));
    assert!(!again(&source.replace("return [][1]", "return 1")));
}

/// The tasks of `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_have_tasks() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let mut b = Bench::with_host(host_with_wasm(id, r#""timers", "storage""#, wasm));
        b.add_bots(1);
        b.run(1.0);
        assert!(b.active(id));
        let told = b.stored(id, "tasks").unwrap();
        assert_eq!(
            told, "tick1 tick2 tick3 true Some(9.0) true refused slot0 ",
            "{id}"
        );
    }
}
