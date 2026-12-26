//! The plugin `mods/show/rewind.py` as players with the original client see it.

mod bench;
mod plain;

use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

const PLUGIN: &str = "mods/show/rewind.py";

/// What the tests let players do.
const HELPER: &str = r#"
from cs16 import mod

@mod.info(id="helper", version="1", permissions=["entities", "commands", "cvars", "storage"])
def _meta():
    pass

@mod.chat_command("/kill")
def kill(player, name):
    for p in mod.players():
        if p.name == name:
            p.damage(500, player)

@mod.chat_command("/cvar")
def cvar(player, words):
    name, value = words.split()
    mod.set_cvar(name, value)

@mod.timer(0.1)
def look():
    mod.storage.set("alive", " ".join(p.name for p in mod.players() if p.alive))
"#;

fn server() -> (Bench, usize, usize) {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("helper", "helper.py", HELPER, None)
        .unwrap();
    let mut b = Bench::with_host(host, &[PLUGIN], ServerAssets::default());
    let admin = b.join("Admin", 1, false);
    let other = b.join("Other", 2, false);
    // The round that begins when both teams have somebody.
    b.run(5.0);
    (b, admin, other)
}

fn alive(b: &Bench) -> String {
    let host = &b.server.game().host;
    host.stored("helper").unwrap()["alive"].clone()
}

fn clear(b: &mut Bench) {
    for player in &mut b.players {
        player.seen.clear();
    }
}

#[test]
fn everybody_sees_the_round_run_backwards() {
    let (mut b, admin, other) = server();
    assert_eq!(alive(&b), "Admin Other");
    b.expect(other, "say /rewind 3", "chat", "Only an admin");
    b.send(admin, "say /kill Other");
    b.run(1.0);
    assert_eq!(alive(&b), "Admin");
    clear(&mut b);
    b.expect(admin, "say /rewind 2", "chat", "seconds back.");
    for who in [admin, other] {
        b.expect_seen(who, "the start", "screen fade", "");
        let camera = seen(&b, who, "view: ").len();
        assert_eq!(camera, 1, "looks through the camera");
    }
    b.expect(admin, "say /rewind 2", "chat", "nothing to go back to");
    clear(&mut b);
    b.run(1.5);
    for who in [admin, other] {
        let counted = seen(&b, who, "hud 4 at -1.00 0.22: <<");
        assert!(!counted.is_empty() && counted.len() < 12, "{counted:?}");
        b.expect_seen(who, "the end", "view: ", &(who + 1).to_string());
        b.expect_seen(who, "the end", "screen fade", "");
    }
    assert_eq!(alive(&b), "Admin Other");
    // Nothing is left of it.
    clear(&mut b);
    b.run(2.0);
    assert_eq!(seen(&b, other, "hud"), [""; 0]);
    b.finish();
}

#[test]
fn stopping_and_nonsense() {
    let (mut b, admin, other) = server();
    b.expect(admin, "say /rewind stop", "chat", "runs forwards");
    b.expect(admin, "rewind stop", "console", "runs forwards");
    b.expect(other, "rewind 3", "console", "Only an admin");
    b.expect(admin, "say /rewind much", "chat", "How many seconds");
    b.expect(admin, "say /rewind 0", "chat", "From 1 to 60");
    b.send(admin, "say /kill Other");
    b.run(1.5);
    b.send(admin, "say /cvar rewind_speed 0.5");
    b.expect(admin, "say /rewind 5", "chat", "seconds back.");
    b.expect(admin, "say /rewind stop", "chat", "goes on");
    // Slowly, to the last copy before that moment.
    b.run(1.5);
    clear(&mut b);
    b.run(1.0);
    assert_eq!(alive(&b), "Admin", "it was stopped long before the death");
    assert_eq!(seen(&b, admin, "hud"), [""; 0]);
    let answer = format!("{:?}", b.server.console_command("rewind 1"));
    assert!(answer.contains("seconds back"), "{answer}");
    b.run(3.0);
    b.finish();
}

#[test]
fn the_dead_look_through_the_eyes_of_their_killer() {
    let (mut b, admin, other) = server();
    b.send(admin, "say /kill Other");
    b.run(1.5);
    let eyes = "hud 4 at -1.00 0.22: THROUGH THE EYES OF Admin";
    assert_eq!(seen(&b, other, eyes), [""; 0], "it is off at first");
    b.send(admin, "say /rewind 4");
    b.run(3.0);
    b.send(admin, "say /cvar rewind_on_death 1");
    assert_eq!(alive(&b), "Admin Other");
    clear(&mut b);
    b.send(admin, "say /kill Other");
    b.run(0.4);
    assert_eq!(seen(&b, other, eyes), [""; 0], "it waits for a second");
    b.run(1.5);
    assert!(!seen(&b, other, eyes).is_empty());
    assert_eq!(seen(&b, admin, eyes), [""; 0]);
    b.run(3.5);
    clear(&mut b);
    b.run(1.0);
    assert_eq!(
        seen(&b, other, "hud 4 at -1.00 0.22"),
        [""; 0],
        "it is over"
    );
    b.finish();
}

#[test]
fn it_can_be_loaded_anew_on_the_way_back() {
    let (mut b, admin, other) = server();
    b.send(admin, "say /kill Other");
    b.run(2.0);
    b.send(admin, "say /cvar rewind_speed 1");
    b.expect(admin, "say /rewind 3", "chat", "seconds back.");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(PLUGIN);
    b.server.game_mut().host.load_python_file(&path).unwrap();
    b.run(4.0);
    clear(&mut b);
    // The players can move and be killed, and the new one starts with an empty past.
    b.run(1.0);
    assert_eq!(seen(&b, other, "hud"), [""; 0]);
    b.expect(admin, "say /rewind 1", "chat", "seconds back.");
    b.run(3.0);
    b.finish();
}

#[test]
fn thirty_two_bots_go_back_again_and_again() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(PLUGIN),
    );
    let source = source.unwrap();
    let mut b = bench::Bench::new(&[("rewind", &source)]);
    let (answers, lines) = bench::logged(|| {
        b.add_bots(32);
        b.run(5.0);
        let again = (0..5).map(|_| {
            let answer = b.server.console_command("rewind 3");
            b.run(6.0);
            format!("{answer:?}")
        });
        again.collect::<Vec<String>>()
    });
    assert!(b.active("rewind"));
    let errors: Vec<&String> = lines.iter().filter(|l| l.contains("Error")).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let went = |answer: &String| answer.contains("seconds back");
    assert!(answers.iter().all(went), "{answers:?} {lines:#?}");
    let bots = b.server.outside_frame(|_, eng| {
        let slots = 0..eng.max_clients();
        slots.filter(|slot| eng.is_client_active(*slot)).count()
    });
    assert_eq!(bots, 32);
}
