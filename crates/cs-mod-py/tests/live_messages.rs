//! Messages to the clients: sent, heard, changed and held back by plugins.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, logged, play_on, plugin, said};
use cs_engine::ServerAssets;
use plain::{Bench, seen};

const SENDER: &str = r#"
@mod.timer(1.5, repeat=False)
def go():
    p = mod.players()[0]
    mod.send_message("StatusIcon", [1, "dmg_cold", 0, 0, 255], to=p, hooks=True)
    mod.send_message("StatusIcon", [2, "silent"], to=p)
    mod.send_message("StatusIcon", [2, "held"], to=p, hooks=True)
    mod.send_message("Health", [7], to=p, hooks=True)
"#;

const FIRST: &str = r#"
@mod.hook("user_message", 0, only="StatusIcon")
def before(e):
    if e.values[1] in ("c4", "buyzone"):
        return  # From the game.
    if e.values[1] == "held":
        return HookAction.SUPERCEDE
    note(f"{e.name} {e.player.slot} {e.values}")
    mod.set_message_value(1, "dmg_heat")
    mod.set_message_value(4, 9)
    try:
        mod.set_message_value(0, 300)
    except ValueError as why:
        note("refused")
"#;

const SECOND: &str = r#"
@mod.hook("user_message", 0, only=["StatusIcon", "Health"])
def before(e):
    note(f"pre {e.name} {e.values[-1]}")

@mod.hook("user_message", 1, only="StatusIcon")
def after(e):
    note(f"post {e.values[1]}")
    try:
        mod.set_message_value(0, 1)
    except Exception:
        note("too late")
"#;

#[test]
fn plugins_hear_change_and_hold_back_a_message() {
    let plugins = [("sender", SENDER), ("first", FIRST), ("second", SECOND)];
    let all = said(&plugins, 1, 1.5);
    assert_eq!(all[1], "StatusIcon 0 [1, 'dmg_cold', 0, 0, 255] refused");
    let second: Vec<&str> = all[2].split(' ').filter(|w| !w.is_empty()).collect();
    let second = second.join(" ");
    // The next plugin sees what the one before it changed.
    assert!(second.contains("pre StatusIcon 9"), "{second}");
    assert!(second.contains("pre Health 7"), "{second}");
    assert!(second.contains("post dmg_heat too late"), "{second}");
    assert!(!second.contains("held"), "{second}");
    assert!(!second.contains("silent"), "{second}");
}

const ANSWERS: &str = r#"
@mod.timer(1.5, repeat=False)
def go():
    mod.players()[0].health = 50

@mod.hook("user_message", 0, only="Health")
def before(e):
    if e.values[0] == 51:
        note("again")
    if e.player is not None and e.values[0] == 50:
        # The game is busy sending: this is done when it comes back.
        e.player.money = 1234
        note(f"in {e.player.health}")

@mod.hook("user_message", 1, only="Health")
def after(e):
    if e.values[0] == 50:
        note(f"after {e.player.money}")
        # Sent while plugins are told of a message: nobody is told of this one.
        mod.send_message("Health", [51], to=e.player, hooks=True)
    if e.values[0] == 51:
        note("again")
"#;

#[test]
fn what_a_plugin_does_in_the_hook_comes_when_the_game_is_back() {
    let all = said(&[("answers", ANSWERS)], 1, 1.5);
    // The game sends the new health twice.
    assert_eq!(all[0], ["in 50.0 after 1234"; 2].join(" "));
}

const WRONG: &str = r#"
def refused(*args, **more):
    try:
        mod.send_message(*args, **more)
        note("SENT")
    except ValueError as why:
        note("no")

@mod.timer(1.5, repeat=False)
def go():
    p = mod.players()[0]
    refused("NoSuchMessage", [1], to=p)
    refused("DeathMsg", [33, 1, 0, "ak47"])
    refused("DeathMsg", [1, 1, 0, "x" * 40])
    refused("Health", [1, 2], to=p)
    refused("Health", ["full"], to=p)
    refused("Health", [256], to=p)
    refused("HudText", ["x" * 300], to=p)
    refused("TextMsg", [4, "%n%n"], to=p)
    refused("temp_entity", [17, 0, 0, 0, 9999, 10, 200])
    refused("temp_entity", [17, 0, 0, 0, "sprites/not_there.spr", 10, 200])
    refused("temp_entity", [17, 9000, 0, 0, 1, 10, 200])
    refused("stufftext", ["quit"], to=p)
    refused("9", ["quit"], to=p)
    refused("Health", [1], to="everybody")
    try:
        mod.set_message_value(0, 1)
    except Exception:
        note("outside")
"#;

#[test]
fn what_a_client_cannot_read_is_refused() {
    let all = said(&[("wrong", WRONG)], 1, 1.5);
    assert_eq!(all[0], format!("{}outside", "no ".repeat(14)));
}

const SHY: &str = r#"
from cs16 import mod

@mod.info(id="shy", version="1.0.0", permissions=["storage", "timers"])
def _meta():
    pass

@mod.hook("user_message", 0)
def before(e):
    mod.storage.set("said", "heard")

@mod.timer(1.5, repeat=False)
def go():
    try:
        mod.send_message("Health", [1])
    except PermissionError:
        mod.storage.set("tried", "refused")
"#;

#[test]
fn both_need_their_permission() {
    let (host, lines) = logged(|| host_with(&[("shy", SHY)]));
    let told = lines
        .iter()
        .any(|l| l.contains("without the permission `messages`"));
    assert!(told, "{lines:#?}");
    let mut b = bench::Bench::with_host(host);
    b.add_bots(1);
    b.run(1.5);
    assert_eq!(b.stored("shy", "said"), None);
    assert_eq!(b.stored("shy", "tried").as_deref(), Some("refused"));
}

const NATIVE: &str = r#"
@mod.hook("user_message", 0, only="StatusIcon")
def before(e):
    if e.values[1] == "from_amxx":
        note(e.values[1])
        mod.set_message_value(1, "changed")

@mod.hook("user_message", 1, only="StatusIcon")
def after(e):
    if e.values[1] in ("changed", "amxx"):
        note(f"sent_{e.values[1]}")

@mod.timer(3.0, repeat=False)
def go():
    mod.send_message("StatusIcon", [1, "from_python", 1, 2, 3], to=mod.players()[0], hooks=True)
"#;

/// The plugin of AMX Mod X sends an icon with its hooks on, says what its own hook sees and puts
/// "amxx" in the place of `from_python`. Neither is asked about what it sends itself.
#[test]
fn a_plugin_of_amxx_hears_the_same_messages() {
    let mut host = host_with(&[("native", &plugin("native", NATIVE))]);
    let amxx = include_bytes!("fixtures/messages.amxx");
    host.load_amxx_plugin("messages.amxx", amxx).unwrap();
    let (said, lines) = logged(|| play_on(host, &[("native", "")], 1, 3.0));
    assert_eq!(said[0], "from_amxx sent_changed sent_amxx", "{lines:#?}");
    let heard = |what: &str| lines.iter().any(|l| l.contains(what));
    assert!(heard("amxx heard from_python"), "{lines:#?}");
}

const SHOW: &str = r#"
from cs16 import mod, HookAction

@mod.info(id="show", version="1.0.0", permissions=["messages", "raw_messages", "commands"])
def _meta():
    pass

@mod.console_command("fade")
def fade(player, args):
    mod.send_message("ScreenFade", [4096, 1024, 0, 255, 0, 0, 120], to=player)

@mod.console_command("light")
def light(player, args):
    x, y, z = player.origin
    mod.send_message("temp_entity", [27, (x, y, z), 20, 255, 0, 0, 50, 10], to=(x, y, z))

@mod.console_command("words")
def words(player, args):
    mod.send_message("SayText", [player.entity, "\x04green"], to=[player])

@mod.console_command("nobody")
def nobody(player, args):
    mod.send_message("SayText", [1, "to nobody"], to=[])

@mod.hook("user_message", only="Money")
def money(e):
    mod.set_message_value(0, 4321)
"#;

#[test]
fn the_original_client_reads_what_plugins_send() {
    let host = host_with(&[("show", SHOW)]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Tester", 1, false);
    let other = b.join("Other", 2, false);
    b.run(1.0);
    b.players[other].seen.clear();
    b.expect(who, "fade", "screen fade", "");
    assert_eq!(seen(&b, other, "screen fade"), [""; 0]);
    b.expect(who, "light", "effect", "");
    b.expect(who, "words", "chat", "green");
    b.players[who].seen.clear();
    b.send(who, "nobody");
    assert_eq!(seen(&b, who, "chat"), [""; 0]);
    b.finish();
}

const OTHER: &str = r#"
@mod.timer(2.0, repeat=False)
def go():
    p = mod.players()[0]
    mod.send_message("StatusIcon", [1, "cold", 1, 2, 3], to=p, hooks=True)
    mod.send_message("StatusIcon", [1, "held"], to=p, hooks=True)
    mod.send_message("StatusIcon", [1, "silent"], to=p)
    mod.send_message("Health", [5], to=p, hooks=True)
"#;

#[test]
fn messages_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages""#;
        let mut host = host_with_wasm(id, needs, wasm);
        host.load_python_source("other", "other.py", &plugin("other", OTHER), None)
            .unwrap();
        let mut b = bench::Bench::with_host(host);
        b.add_bots(1);
        b.run(1.0);
        let said = b.stored(id, "messages").unwrap_or_default();
        assert_eq!(said, "refused after_own StatusIcon 0 5 after_heat ", "{id}");
    }
}

/// What a plugin says in a hook in the middle of the game does not go past the filters of others.
#[test]
fn a_filter_hears_what_is_said_in_a_hook_of_a_sound() {
    let says = r#"
def on_init():
    mod.precache_sound("own/a.wav")

@mod.hook("entity_sound", 0)
def heard(e):
    if e.sample == "own/a.wav":
        p = mod.players()[0]
        p.chat("bad one")
        mod.chat_all("bad two")
        p.chat("good")

@mod.hook("user_message", 0)
def own(e):
    if e.name == "SayText" and "bad" in str(e.values):
        note("own")
    if e.name == "StatusIcon" and e.values[1] == "own":
        mod.players()[0].chat("bad three")
"#;
    let filter = r#"
@mod.hook("user_message", 0)
def before(e):
    if e.name == "SayText" and "bad" in str(e.values):
        note("stopped")
        return HookAction.SUPERCEDE

@mod.console_command("go")
def go(p, args):
    mod.emit_sound(p, "own/a.wav")
    mod.send_message("StatusIcon", [1, "own", 0, 0, 255], to=p, hooks=True)
"#;
    let (says, filter) = (plugin("says", says), plugin("filter", filter));
    let host = host_with(&[("says", &says), ("filter", &filter)]);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.players[who].seen.clear();
    b.send(who, "go");
    b.finish();
    let seen = seen(&b, who, "chat");
    assert!(seen.len() == 1 && seen[0].contains("good"), "{seen:?}");
    let host = &b.server.game().host;
    let said = |id| host.stored(id).and_then(|all| all.get("said").cloned());
    assert_eq!(said("filter").as_deref(), Some("stopped stopped stopped "));
    assert_eq!(said("says"), None);
}
