//! Buttons that a plugin takes from a player, and entities that one player is not told of.

mod bench;
#[path = "../../cs-game/tests/common/boxes.rs"]
mod boxes;
mod plain;

use std::collections::BTreeSet;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use cs_assets::bsp::Entity;
use cs_engine::{ServerAssets, ServerMap};
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use glam::Vec3;
use plain::Bench;

const ATTACK: u16 = 1;
const JUMP: u16 = 2;
const USE: u16 = 32;

/// `do <name> <python>` on the console of the server runs a line of the plugin `name`, in which
/// the players are called by their names.
fn puppet(id: &str) -> String {
    format!(
        r#"
from cs16 import mod, Button, Rewind
past = Rewind(seconds=20)

@mod.info(id="{id}", version="1", permissions=["entities", "commands", "messages", "sound"])
def _meta():
    pass

def named(name):
    return [p for p in mod.players() if p.name == name][0]

def take(name, buttons):
    named(name).take_buttons(int(buttons))

def taken(name):
    return named(name).taken_buttons()

down = {{}}

@mod.hook("player_pre_think", phase="pre")
def think(ev):
    down[ev.slot] = ev.buttons

def buttons(name):
    return down[named(name).slot]

def ammo(name):
    return named(name).weapon_clip()

def hide(name, other):
    return named(name).set_sees(named(other), False)

def show(name, other):
    return named(name).set_sees(named(other))

def sees(name, other):
    return named(name).sees(named(other))

def put(name, x, y, z):
    named(name).set_origin((float(x), float(y), float(z)))

def shout(name):
    named(name).emit_sound("weapons/ak47-1.wav")

def hurt(name, by):
    named(name).damage(10, named(by))

def die(name):
    # Its weapons would lie about for everybody.
    named(name).strip_weapons()
    named(name).slay()

def fly(name):
    return named(name).observe((0, 0, 900), (60, 0, 0))

def watch(name, through):
    return past.watch(named(name), named(through), 2.0)

def back(seconds):
    return past.back(float(seconds), 2.0)

WORDS = {{"take": take, "taken": taken, "buttons": buttons, "ammo": ammo, "hide": hide, "show": show, "sees": sees, "put": put, "shout": shout, "hurt": hurt, "die": die, "fly": fly, "watch": watch, "back": back}}

@mod.console_command("{id}")
def run(player, words):
    return f"<{{WORDS[words[0]](*words[1:])}}>"
"#
    )
}

fn server(ids: &[&str]) -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    for id in ids {
        host.load_python_source(id, &format!("{id}.py"), &puppet(id), None)
            .unwrap();
    }
    Bench::with_host(host, &[], ServerAssets::default())
}

/// What the plugin answers, a frame later at the latest.
fn told(b: &mut Bench, words: &str) -> String {
    let answer = format!("{:?}", b.server.console_command(words));
    b.run(0.02);
    let inside = answer
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'));
    let Some((inside, _)) = inside else {
        panic!("`{words}`: {answer}");
    };
    inside.to_string()
}

#[test]
fn taken_buttons_do_nothing_in_the_game() {
    let mut b = server(&["one"]);
    let who = b.join("Ann", 1, false);
    b.join("Bob", 2, false);
    b.run(4.0);
    let full = told(&mut b, "one ammo Ann");
    assert_eq!(told(&mut b, "one taken Ann"), "(0, 0)");
    told(&mut b, &format!("one take Ann {}", ATTACK | USE));
    b.players[who].buttons = ATTACK | JUMP;
    b.run(1.0);
    assert_eq!(told(&mut b, "one buttons Ann"), JUMP.to_string());
    assert_eq!(told(&mut b, "one ammo Ann"), full);
    assert_eq!(told(&mut b, "one taken Ann"), "(1, 1)");
    assert_eq!(told(&mut b, "one taken Ann"), "(1, 0)", "pressed once");
    // Shorter than the plugin asks.
    b.players[who].buttons = USE;
    b.run(0.02);
    b.players[who].buttons = 0;
    b.run(0.5);
    assert_eq!(told(&mut b, "one taken Ann"), "(0, 32)");
    told(&mut b, "one take Ann 0");
    b.players[who].buttons = ATTACK;
    b.run(0.5);
    assert_ne!(told(&mut b, "one ammo Ann"), full);
    assert_eq!(told(&mut b, "one taken Ann"), "(0, 0)");
    b.finish();
}

#[test]
fn a_button_is_back_when_the_last_plugin_lets_go() {
    let mut b = server(&["one", "two"]);
    let who = b.join("Ann", 1, false);
    b.join("Bob", 2, false);
    b.run(4.0);
    let full = told(&mut b, "one ammo Ann");
    b.players[who].buttons = ATTACK;
    told(&mut b, "one take Ann 1");
    told(&mut b, "two take Ann 33");
    b.run(0.3);
    // It was down already when they took it.
    assert_eq!(told(&mut b, "two taken Ann"), "(1, 0)");
    b.players[who].buttons = 0;
    b.run(0.1);
    b.players[who].buttons = ATTACK;
    b.run(0.1);
    let fired = full != told(&mut b, "one ammo Ann");
    assert_eq!(told(&mut b, "one taken Ann"), "(1, 1)");
    assert_eq!(told(&mut b, "two taken Ann"), "(1, 1)");
    told(&mut b, "one take Ann 0");
    b.run(0.5);
    assert!(!fired && told(&mut b, "one ammo Ann") == full);
    assert!(b.server.game_mut().host.unload_mod("two"));
    b.players[who].buttons = 0;
    b.run(0.1);
    b.players[who].buttons = ATTACK;
    b.run(0.5);
    assert_ne!(told(&mut b, "one ammo Ann"), full);
    // Who comes into the slot next has all buttons.
    b.players[who].buttons = 0;
    told(&mut b, "one take Ann 1");
    b.leave(who);
    let next = b.join("Cid", 1, false);
    b.players[next].buttons = ATTACK;
    b.run(4.0);
    assert_eq!(told(&mut b, "one buttons Cid"), "1");
    b.finish();
}

/// A floor, and one box far away.
fn yard() -> ServerMap {
    let entity = |class: &str, origin: &str| Entity {
        properties: [("classname", class), ("origin", origin), ("model", "*1")]
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .to_vec(),
    };
    let mut all = vec![entity("worldspawn", "0 0 0"), entity("func_wall", "0 0 0")];
    for y in [0, 200] {
        all.push(entity("info_player_deathmatch", &format!("0 {y} 37")));
        all.push(entity("info_player_start", &format!("600 {y} 37")));
    }
    let far = Vec3::new(1000.0, 1000.0, 0.0);
    boxes::bsp_with_boxes("yard", all, &[(far, far + 50.0)])
}

/// What a story sends to the client of Ann, who looks along x, or flies about and hears the whole
/// map. `Bob` is at `place` most of the time, and does everything that others notice.
fn story(team: u8, place: Vec3, hidden: bool, flies: bool) -> Vec<String> {
    let mut b = server(&["one"]);
    b.server.change_map(yard());
    let ann = b.join("Ann", 1, false);
    b.join("Cid", 2, false);
    let bob = b.join("Bob", team, false);
    b.run(5.0);
    if hidden {
        assert_eq!(told(&mut b, "one hide Ann Bob"), "True");
    }
    if flies {
        assert_eq!(told(&mut b, "one fly Ann"), "True");
    }
    b.run(0.2);
    b.players[ann].all = Some(Vec::new());
    told(&mut b, "one put Ann 0 0 37");
    let [x, y, z] = place.to_array();
    told(&mut b, &format!("one put Bob {x} {y} {z}"));
    b.run(1.5);
    let hands = &mut b.players[bob];
    (hands.angles, hands.buttons, hands.forward) = ([-80.0, 0.0, 0.0], ATTACK, 250.0);
    b.run(0.5);
    told(&mut b, "one shout Bob");
    b.run(1.0);
    let hands = &mut b.players[bob];
    (hands.angles, hands.buttons, hands.forward) = ([0.0; 3], 0, 0.0);
    b.run(0.2);
    assert_eq!(told(&mut b, "one watch Ann Cid"), "True");
    b.run(2.5);
    let through_bob = if hidden { "False" } else { "True" };
    assert_eq!(told(&mut b, "one watch Ann Bob"), through_bob);
    b.run(2.5);
    told(&mut b, "one back 3");
    b.run(3.0);
    told(&mut b, "one die Bob");
    b.run(4.0);
    b.finish();
    b.players[ann].all.take().unwrap()
}

/// The kinds of messages that are not the same in both.
fn differences(a: &[String], b: &[String]) -> BTreeSet<String> {
    let kind = |line: &str| {
        let user = line.strip_prefix("UserMsg").and(line.split('"').nth(1));
        let word = line.split(|c: char| !c.is_alphanumeric()).next();
        user.or(word).unwrap_or_default().to_string()
    };
    let (in_a, in_b) = (a.iter().collect::<BTreeSet<_>>(), b.iter().collect());
    let only = in_a.symmetric_difference(&in_b);
    only.map(|line| kind(line)).collect()
}

const HERE: Vec3 = Vec3::new(300.0, 0.0, 37.0);
const THERE: Vec3 = Vec3::new(-100.0, 500.0, 37.0);

#[test]
fn nothing_tells_a_player_where_the_hidden_one_is() {
    for (team, flies) in [(1, false), (2, false), (2, true)] {
        let shots = |story: &[String]| {
            let all = story.iter().filter(|line| line.starts_with("Event(["));
            all.cloned().collect::<Vec<_>>()
        };
        let seen = story(team, HERE, false, flies);
        let known = differences(&seen, &story(team, THERE, false, flies));
        assert_ne!(shots(&seen), [""; 0]);
        let on_foot = ["ClCorpse", "StatusValue"].iter().filter(|_| !flies);
        for kind in ["Entity", "Sound"].iter().chain(on_foot) {
            assert!(known.contains(*kind), "the story has no {kind}: {known:?}");
        }
        assert_eq!(known.contains("Radar"), team == 1, "{known:?}");
        let (here, there) = (
            story(team, HERE, true, flies),
            story(team, THERE, true, flies),
        );
        let first = here.iter().zip(&there).find(|(a, b)| a != b);
        let kinds = differences(&here, &there);
        assert!(first.is_none() && kinds.is_empty(), "{kinds:?} {first:#?}");
        assert_eq!(shots(&here), [""; 0]);
    }
}

#[test]
fn hidden_and_shown_again() {
    let mut b = server(&["one", "two"]);
    let ann = b.join("Ann", 1, false);
    let bob = b.join("Bob", 2, false);
    b.run(4.0);
    let there = |b: &Bench| {
        b.players[ann]
            .probe
            .entities()
            .contains_key(&(bob as u16 + 1))
    };
    assert!(there(&b));
    told(&mut b, "one hide Ann Bob");
    told(&mut b, "two hide Ann Bob");
    b.run(0.2);
    assert!(!there(&b) && told(&mut b, "one sees Ann Bob") == "False");
    assert_eq!(told(&mut b, "one sees Bob Ann"), "True");
    // No camera shows it either.
    assert_eq!(told(&mut b, "one watch Ann Bob"), "False");
    told(&mut b, "one show Ann Bob");
    b.run(0.2);
    assert!(!there(&b), "the other plugin still hides it");
    assert!(b.server.game_mut().host.unload_mod("two"));
    b.run(0.2);
    assert!(there(&b));
    // A hit shows no direction: the middle of the own body.
    told(&mut b, "one put Bob 300 0 64");
    told(&mut b, "one hide Ann Bob");
    b.players[ann].all = Some(Vec::new());
    told(&mut b, "one hurt Ann Bob");
    b.run(0.2);
    let all = b.players[ann].all.take().unwrap();
    let hit = all.iter().find(|line| line.contains("Damage {")).unwrap();
    assert!(!hit.contains("300.0"), "{hit}");
    // Who comes into the slot next is seen.
    b.leave(bob);
    let cid = b.join("Cid", 2, false);
    b.run(4.0);
    assert_eq!(told(&mut b, "one sees Ann Cid"), "True");
    let number = b.players[cid].probe.player_slot().unwrap() + 1;
    assert_eq!(usize::from(number), bob + 1, "it is the same slot");
    assert!(there(&b));
    // And after a change of the map nobody is hidden.
    told(&mut b, "one hide Ann Cid");
    assert_eq!(told(&mut b, "one sees Ann Cid"), "False");
    b.server.change_map(plain::map("de_dust2"));
    b.run(6.0);
    assert_eq!(told(&mut b, "one sees Ann Cid"), "True");
    b.finish();
}

/// `control_rs` and `control_go` do the same.
const SCENARIO: &str = "0 0 true false true argument 2 must be another entity than the player";

fn plays(id: &str, wasm: Vec<u8>) -> String {
    let all = r#""entities", "timers", "storage""#;
    let mut b = bench::Bench::with_host(host_with_wasm(id, all, wasm));
    b.add_bots(2);
    b.run(5.0);
    assert!(b.active(id));
    b.stored(id, "said").unwrap()
}

#[test]
fn a_rust_plugin_can_do_the_same() {
    assert_eq!(plays("control_rs", rust_plugin("control_rs")), SCENARIO);
}

#[test]
fn a_go_plugin_can_do_the_same() {
    assert_eq!(plays("control_go", go_plugin("control_go")), SCENARIO);
}
