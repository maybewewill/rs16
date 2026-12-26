//! The fields of what clients are told and of the commands of players, read and changed in hooks.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::Bench;

fn python(source: &str) -> ServerModHost {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    let source = format!(
        r#"
from cs16 import mod, HookAction

@mod.info(id="fields", version="1.0.0", permissions=["entities", "storage", "timers"])
def _meta():
    pass

def note(word):
    if word not in mod.storage.get("said", ""):
        mod.storage.set("said", mod.storage.get("said", "") + word + " ")

{source}
"#
    );
    host.load_python_source("fields", "fields.py", &source, None)
        .unwrap();
    host
}

fn two(host: ServerModHost) -> (Bench, usize, usize) {
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let one = b.join("One", 1, false);
    let two = b.join("Two", 1, false);
    b.run(1.5);
    b.finish();
    (b, one, two)
}

fn said(b: &Bench) -> String {
    let stored = b.server.game().host.stored("fields");
    let said = stored.and_then(|s| s.get("said").cloned());
    said.unwrap_or_default().trim().to_string()
}

const SHOWN: &str = r#"
@mod.hook("add_to_full_pack", 1, only="player")
def pack(e):
    f = e.fields
    f.rendermode = 4
    f.renderamt = 77
    f.rendercolor = (1, 2, 3)
    for name, wrong in [("skin", -1), ("solid", 4), ("modelindex", 60000), ("rendermode", 9),
                        ("number", 3), ("renderamt", 256), ("nothing", 1), ("origin", 5)]:
        try:
            setattr(f, name, wrong)
        except ValueError:
            note(name)
    if f.number == 1:
        note(f"{f.usehull}")

@mod.hook("update_client_data", 1)
def data(e):
    e.fields.fov = 55
    e.fields.punchangle = (1.0, 0.0, 0.0)
"#;

/// What another player and the own view of a client look like to it.
fn looks(b: &Bench, viewer: usize) -> (u8, u8, f32) {
    let probe = &b.players[viewer].probe;
    let other = if viewer == 0 { 2 } else { 1 };
    let other = &probe.entities()[&other];
    let fov = probe.client_data().unwrap().fov;
    (other.rendermode, other.renderamt, fov)
}

#[test]
fn what_a_client_is_told_can_be_changed() {
    let (b, one, two) = two(python(SHOWN));
    assert_eq!(looks(&b, one), (4, 77, 55.0));
    assert_eq!(looks(&b, two), (4, 77, 55.0));
    let other = &b.players[one].probe.entities()[&2];
    assert_eq!(other.rendercolor, [1, 2, 3]);
    let refused = "skin solid modelindex rendermode number renderamt nothing origin 0";
    assert_eq!(said(&b), refused);
    // On the server nothing has changed.
    let v = b.server.edicts().by_index(2).unwrap().1;
    assert_eq!(v.vars.rendermode, 0);
}

#[test]
fn an_amxx_plugin_does_the_same() {
    let mut host = ServerModHost::new();
    let amxx = include_bytes!("fixtures/fields.amxx");
    host.load_amxx_plugin("fields.amxx", amxx).unwrap();
    let (b, one, two) = two(host);
    assert_eq!(looks(&b, one), (4, 77, 55.0));
    assert_eq!(looks(&b, two), (4, 77, 55.0));
}

const COMMANDS: &str = r#"
IN_DUCK = 4

@mod.hook("run_usercmd", 0)
def before(e):
    f = e.fields
    if e.player.name == "One":
        f.buttons |= IN_DUCK
        f.viewangles = (10.0, 45.0, 0.0)
    try:
        f.buttons = 70000
    except ValueError:
        note("refused")

@mod.hook("run_usercmd", 1)
def after(e):
    note(f"{e.player.name}:{e.buttons & IN_DUCK}")
    try:
        e.fields.msec = 1
    except RuntimeError:
        note("late")

@mod.timer(3.0, repeat=False)
def look():
    for p in mod.players():
        note(f"{p.name}={round(p.entity.v_angle[1])}")
"#;

#[test]
fn a_command_can_be_changed_before_the_game_runs_it() {
    let (mut b, _, _) = two(python(COMMANDS));
    b.run(2.0);
    let said = said(&b);
    for word in ["refused", "One:4", "Two:0", "late", "One=45", "Two=0"] {
        assert!(said.contains(word), "{word}: {said}");
    }
}

#[test]
fn fields_in_rust_and_go() {
    for (id, wasm) in [
        ("fields_rs", rust_plugin("core_rs")),
        ("fields_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities", "sound""#;
        let (b, one, _) = two(host_with_wasm(id, needs, wasm));
        let (mode, amount, fov) = looks(&b, one);
        assert_eq!((mode, amount, fov), (4, 77, 55.0), "{id}");
        let stored = b.server.game().host.stored(id);
        let said = stored.and_then(|s| s.get("fields").cloned());
        assert_eq!(said.as_deref(), Some("refused "), "{id}");
    }
}
