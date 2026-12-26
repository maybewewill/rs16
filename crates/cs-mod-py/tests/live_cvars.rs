//! Cvars: made with help and limits, read through an object, protected ones kept from others.

mod bench;
mod plain;

use bench::wasm::{host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, play_on, plugin, said};

const MADE: &str = r#"
speed = mod.register_cvar("Py_Speed", 50, "how fast", min=1, max=100)
loading = f"{speed.name} {speed.value} {speed.int}"

@mod.timer(0.3, repeat=False)
def look():
    note(loading)
    note(f"{speed.value} {speed.float} {speed.bool} {speed.default} {speed.min} {speed.max}")
    note(speed.description.replace(" ", "_"))
    speed.set(7.5)
    note(speed.value)
    speed.set(1000)
    note(speed.value)
    speed.set_bounds(max=2)
    note(f"{speed.value} {speed.min}")
    again = mod.register_cvar("py_speed", 3)
    note(f"{again.value} {again.default}")
    note(f"{mod.get_cvar('MP_TIMELIMIT') is None} {mod.get_cvar('no_such_cvar') is None}")
    note(f"{speed.add_flags(4)} {speed.flags} {speed.remove_flags(4)} {speed.flags}")
    note(str(mod.get_cvar("sv_cheats").add_flags(4)))
    for wrong in (lambda: mod.register_cvar("a b"),
                  lambda: mod.register_cvar("py_bad", min=2, max=1),
                  lambda: speed.set_bounds(min=5, max=1)):
        try:
            wrong()
            note("done")
        except ValueError as why:
            note("refused" if "cvar" in str(why) or "minimum" in str(why) else str(why))
"#;

#[test]
fn a_cvar_has_help_limits_and_flags() {
    let seen = said(&[("made", MADE)], 0, 1.0);
    assert_eq!(
        seen[0],
        "py_speed 50 50 50 50.0 True 50 1.0 100.0 how_fast 7.5 100.0 2.0 None 2.0 50 \
         False True True 4 True 0 False refused refused refused"
    );
}

#[test]
fn the_limits_hold_for_the_console_and_go_with_the_plugin() {
    let body = r#"mod.register_cvar("py_speed", 50, min=1, max=100)"#;
    let mut b = Bench::new(&[("limits", &plugin("limits", body))]);
    b.run(0.2);
    let value = |b: &mut Bench| b.server.cvar_str("py_speed").to_string();
    let _ = b.server.console_command("py_speed 0");
    assert_eq!(value(&mut b), "1.0");
    assert!(b.server.game_mut().host.unload_mod("limits"));
    b.run(0.1);
    let _ = b.server.console_command("py_speed 0");
    assert_eq!(value(&mut b), "0");
}

const OWNER: &str = r#"
secret = mod.register_cvar("py_secret", "hunter2", flags=32)

@mod.timer(0.3, repeat=False)
def look():
    note(secret.value)
    note(str(mod.cvar("py_secret") == ""))
    secret.remove_flags(32)
    note(f"{secret.flags} {secret.value}")
"#;

const OTHER: &str = r#"
def refused(what):
    try:
        what()
        note("seen")
    except ValueError as why:
        note("kept" if "protect" in str(why) else str(why))

@mod.timer(0.6, repeat=False)
def pry():
    refused(lambda: mod.get_cvar("py_secret"))
    refused(lambda: mod.register_cvar("py_secret").value)
    refused(lambda: mod.register_cvar("rcon_password").value)
    refused(lambda: mod.get_cvar("sv_password"))
    refused(lambda: mod.get_cvar("mp_timelimit").add_flags(32))
"#;

#[test]
fn a_protected_cvar_is_read_only_by_its_plugin() {
    let seen = said(&[("owner", OWNER), ("other", OTHER)], 0, 1.0);
    assert_eq!(seen[0], "hunter2 True 32 hunter2");
    assert_eq!(seen[1], "kept kept kept kept kept");
}

const BESIDE_AMXX: &str = r#"
@mod.timer(0.6, repeat=False)
def look():
    cvar = mod.get_cvar("amx_limited")
    cvar.set_bounds(min=1, max=20)
    note(f"{mod.cvar('amx_result')} {cvar.value} {cvar.description} {cvar.max}".replace(" ", "_"))
"#;

#[test]
fn amx_mod_x_cvars_have_the_same_limits() {
    let mut host = host_with(&[("beside", &plugin("beside", BESIDE_AMXX))]);
    let amxx = include_bytes!("fixtures/cvar_bounds.amxx");
    host.load_amxx_plugin("cvar_bounds.amxx", amxx).unwrap();
    let (said, lines) = logged(|| play_on(host, &[("beside", "")], 0, 1.0));
    assert_eq!(said[0], "100_1_10_500_0_20.0_from_pawn_20.0", "{lines:#?}");
}

#[test]
fn cvars_need_their_permission() {
    let poor = r#"
from cs16 import mod
@mod.info(id="poor", version="1.0.0", permissions=["timers", "storage"])
def _meta():
    pass
@mod.timer(0.3, repeat=False)
def look():
    try:
        mod.register_cvar("py_poor", 1)
    except PermissionError as why:
        mod.storage.set("said", str(why).split("'")[1])
"#;
    let mut b = Bench::with_host(host_with(&[("poor", poor)]));
    b.run(1.0);
    assert_eq!(b.stored("poor", "said").as_deref(), Some("cvars"));
    assert_eq!(b.server.cvar_str("py_poor"), "");
}

#[test]
fn a_rust_plugin_does_the_same() {
    let mut b = Bench::with_host(host_with_wasm(
        "live_b_rs",
        r#""cvars", "timers", "storage""#,
        rust_plugin("live_b_rs"),
    ));
    b.run(1.0);
    assert!(b.active("live_b_rs"));
    let said = b.stored("live_b_rs", "cvars");
    assert_eq!(
        said.as_deref(),
        Some("50 10 1.0 50 how fast Some(10.0) true true")
    );
}

const WATCH: &str = r#"
gravity = mod.register_cvar("py_gravity", 800)

def changed(name, old, new):
    note(f"{name} {old} {new}")

watch = gravity.on_change(changed)

@mod.timer(2.0, repeat=False)
def first():
    gravity.set(400)

@mod.timer(2.2, repeat=False)
def stop():
    note(f"{gravity.off_change(watch)} {gravity.off_change(watch)}")
    gravity.set(200)
"#;

#[test]
fn a_function_hears_every_change_of_a_cvar_until_it_is_taken_away() {
    let seen = said(&[("watch", WATCH)], 0, 2.6);
    assert_eq!(seen[0], "py_gravity 800 400 True False");
}

#[test]
fn a_bot_is_not_asked_for_its_cvars() {
    let body = r#"
from cs16 import Player

def told(who, name, value):
    note("told")

@mod.timer(2.0, repeat=False)
def ask():
    try:
        Player(0).query_cvar("rate", told)
    except ValueError as why:
        note(str(why).replace(" ", "_"))
"#;
    let more = r#""commands", "client_cmd""#;
    let source = plugin("ask", body).replace(r#""commands""#, more);
    let host = host_with(&[("ask", &source)]);
    let mut b = Bench::with_host(host);
    b.add_bots(1);
    b.run(2.0);
    assert_eq!(
        b.stored("ask", "said").as_deref(),
        Some("player.query_cvar:_Player_1_is_either_not_connected_or_a_bot ")
    );
}

const ASK: &str = r#"
def told(who, name, value):
    who.chat(f"told {who.name} {name} [{value}]")

@mod.chat_command("/ask")
def ask(player, args):
    player.query_cvar(args, told)
"#;

#[test]
fn a_client_tells_what_its_cvar_is_set_to() {
    let mut host = cs_mod_host::ServerModHost::new();
    cs_mod_py::attach_python_runtime(&mut host);
    let more = r#""commands", "client_cmd""#;
    let source = plugin("ask", ASK).replace(r#""commands""#, more);
    host.load_python_source("ask", "ask.py", &source, None)
        .unwrap();
    let files = cs_engine::ServerAssets::default();
    let mut b = plain::Bench::with_host(host, &[], files);
    let who = b.join("Tester", 1, false);
    b.expect(who, "say /ask rate", "chat", "told Tester rate [");
    b.finish();
}
