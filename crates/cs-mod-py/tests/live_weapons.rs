//! The weapons of players and the planted bomb.

mod bench;
#[path = "../../cs-mod-host/tests/place_truth/mod.rs"]
mod place_truth;
mod plain;

use std::path::Path;

use bench::hand::{ATTACK, Hand};
use bench::wasm::{host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin};

use bench::said;
use cs_engine::ServerAssets;

const ARMS: &str = r#"
from cs16 import Player

def why(what):
    try:
        what()
        return "done"
    except ValueError as e:
        return str(e).replace(" ", "_")

@mod.timer(2.0, repeat=False)
def arm():
    a = Player(0)
    a.strip_weapons()
    a.give_item("weapon_ak47")
    a.give_item("weapon_usp")
    ak, usp = a.weapon(28), a.weapon(16)
    note(f"{ak.id} {ak.clip} {ak.reserve} {ak.silenced} {ak.burst}")
    ak.clip = 5
    ak.reserve = 60
    note(f"{ak.clip} {ak.reserve} {ak.entity_number > 0}")
    usp.silenced = True
    note(f"{usp.silenced} {a.weapon(22)} {a.weapon().id in (16, 28)}")
    note(why(lambda: setattr(ak, "silenced", True)))
    note(why(lambda: setattr(ak, "burst", True)))
    note(why(lambda: setattr(ak, "clip", -1)))
    note(why(lambda: a.weapon(99)))
    a.strip_weapons()
    a.give_item("weapon_glock18")
    glock = a.weapon(17)
    glock.burst = True
    note(f"{glock.burst}")
    note(why(lambda: ak.clip))

@mod.timer(2.2, repeat=False)
def plant():
    note(f"{mod.bomb()}")
    mod.server_exec("csmod_plant_c4 0 64 40")

@mod.timer(2.6, repeat=False)
def look():
    bomb = mod.bomb()
    note(f"{bomb.explode_time() > 3} {bomb.defuser()}")
    bomb.set_explode_time(99.0)
    note(f"{bomb.explode_time()}")
    spawn = mod.entities("info_player_start")[0]
    note(f"{why(lambda: spawn.explode_time()).endswith('is_not_C4!')}")
"#;

#[test]
fn a_plugin_handles_the_weapons_a_player_carries_and_the_bomb() {
    let seen = said(&[("arms", ARMS)], 1, 2.5);
    assert_eq!(
        seen[0],
        "28 30 0 False False \
         5 60 True \
         True None True \
         weapon.silenced:_only_the_USP_and_the_M4A1_have_a_silencer \
         weapon.burst:_only_the_Glock_and_the_FAMAS_fire_in_bursts \
         weapon.clip:_argument_3_must_be_a_number_from_0_up \
         player.weapon:_Invalid_weapon_id_99 \
         True \
         weapon.clip:_Player_1_does_not_carry_weapon_28 \
         None \
         True None \
         99.0 \
         True"
    );
}

const HOLD: &str = r#"
@mod.hook("weapon_primary_attack", 1)
def shot(ev):
    note("shot")

@mod.chat_command("/arm")
def arm(player, args):
    player.strip_weapons()
    player.give_item("weapon_ak47")

@mod.chat_command("/hold")
def hold(player, args):
    player.hold_fire(1.0)
"#;

#[test]
fn a_held_weapon_does_not_shoot() {
    let mut b = Bench::with_host(host_with(&[("hold", &plugin("hold", HOLD))]));
    // The player needs a floor.
    b.server
        .change_map(place_truth::server_map("yard", place_truth::yard()));
    let mut hand = Hand::join(&mut b);
    hand.say(&mut b, "/arm");
    let shots = |b: &Bench| {
        let said = b.stored("hold", "said").unwrap_or_default();
        said.matches("shot").count()
    };
    hand.keys = ATTACK;
    hand.run(&mut b, 0.5);
    let before = shots(&b);
    assert!(before > 0, "it shoots");
    hand.probe.send_stringcmd("say /hold");
    hand.run(&mut b, 0.1);
    let held = shots(&b);
    hand.run(&mut b, 0.8);
    assert_eq!(shots(&b), held, "held");
    hand.run(&mut b, 0.6);
    assert!(shots(&b) > held, "it shoots again");
}

#[test]
fn a_rust_plugin_handles_a_weapon() {
    let permissions = r#""entities", "timers", "storage", "commands""#;
    let wasm = rust_plugin("live_b_rs");
    let mut b = Bench::with_host(host_with_wasm("live_b_rs", permissions, wasm));
    b.add_bots(1);
    b.run(1.5);
    assert!(b.active("live_b_rs"));
    let said = b.stored("live_b_rs", "weapons");
    assert_eq!(said.as_deref(), Some("7 40 true"));
}

const CUSTOM: &str = r#"
from cs16 import mod, CustomWeapon, WeaponId

@mod.info(id="custom", version="1.0.0", permissions=["entities", "commands", "storage"])
def _meta():
    pass

mod.register_custom_weapon(CustomWeapon("fire_ak", WeaponId.AK47))

def note(word):
    mod.storage.set("said", mod.storage.get("said", "") + word + " ")

def held(p):
    gun = p.weapon(WeaponId.AK47)
    return "-" if gun is None else str(gun.custom)

def both():
    a, b = mod.players()
    note(f"{held(a)},{held(b)}")

def take(p):
    box = mod.entities("weaponbox")
    note(str(len(box)))
    x, y, z = box[0].origin
    p.set_origin((x, y, z + 36))

@mod.chat_command("/give")
def give(player, args):
    a, b = mod.players()
    a.strip_weapons()
    b.strip_weapons()
    a.give_custom_weapon("fire_ak")
    b.give_item("weapon_ak47")
    both()
    b.strip_weapons()

@mod.chat_command("/drop")
def drop(player, args):
    mod.players()[0].drop_slot(1)

@mod.chat_command("/take")
def pick_up(player, args):
    take(mod.players()[1])

@mod.chat_command("/both")
def tell(player, args):
    both()

@mod.chat_command("/slay")
def slay(player, args):
    mod.players()[int(args)].slay()

@mod.chat_command("/round")
def number(player, args):
    note(str(mod.round.number))

@mod.chat_command("/mine")
def take_back(player, args):
    a = mod.players()[0]
    a.strip_weapons()
    take(a)

@mod.chat_command("/first")
def first(player, args):
    note(held(mod.players()[0]))

@mod.chat_command("/plain")
def plain_again(player, args):
    a = mod.players()[0]
    a.strip_weapons()
    a.give_item("weapon_ak47")
    note(held(a))
"#;

#[test]
fn a_custom_weapon_stays_one_wherever_it_goes() {
    // A box is picked up where it lies on a floor, which only a map with walls has.
    let mut host = bench::host_with(&[]);
    host.load_python_source("custom", "custom.py", CUSTOM, None)
        .unwrap();
    let configs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    let files = ServerAssets::default();
    let mut b = plain::Bench::on_map(host, &[], files, bench::walls(), &configs);
    for line in ["mp_freezetime 0", "mp_autoteambalance 0", "mp_limitteams 0"] {
        let _ = b.server.console_command(line);
    }
    let a = b.join("Keeper", 1, false);
    b.join("Finder", 2, false);
    b.run(6.0);
    b.send(a, "say /give");
    b.send(a, "say /drop");
    // The box flies and comes to lie.
    b.run(2.0);
    b.send(a, "say /take");
    b.run(0.5);
    b.send(a, "say /both");
    // The round is over; the next one starts, and the survivor keeps the gun.
    b.send(a, "say /slay 0");
    b.run(7.0);
    b.send(a, "say /round");
    b.send(a, "say /both");
    b.send(a, "say /slay 1");
    b.run(1.0);
    b.send(a, "say /mine");
    b.run(0.5);
    b.send(a, "say /first");
    b.run(7.0);
    b.send(a, "say /first");
    b.send(a, "say /plain");
    let host = &b.server.game().host;
    let said = host.stored("custom").and_then(|m| m.get("said").cloned());
    assert_eq!(
        said.unwrap_or_default().trim(),
        "fire_ak,None 1 -,fire_ak 2 -,fire_ak 1 fire_ak fire_ak None"
    );
    b.finish();
}

const DEFUSE: &str = r#"
from cs16 import mod, HookId

@mod.info(id="defuse", version="1.0.0", permissions=["entities", "commands", "storage"])
def _meta():
    pass

@mod.chat_command("/plant")
def plant(player, args):
    x, y, z = player.origin
    mod.server_exec(f"csmod_plant_c4 {x} {y} {z - 36}")

@mod.chat_command("/stop")
def stop(player, args):
    mod.bomb().set_defusing(False)

@mod.hook("bomb_defused", phase="post")
def defused(event):
    mod.storage.set("said", "defused")
"#;

#[test]
fn a_plugin_throws_away_the_time_of_a_defuser() {
    // A defuser stands on a floor, which only a map with walls has.
    let host = bench::host_with(&[("defuse", DEFUSE)]);
    let configs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    let files = ServerAssets::default();
    let mut b = plain::Bench::on_map(host, &[], files, bench::walls(), &configs);
    for line in ["mp_freezetime 0", "mp_autoteambalance 0", "mp_limitteams 0"] {
        let _ = b.server.console_command(line);
    }
    let defuser = b.join("Saver", 2, false);
    b.join("Planter", 1, false);
    b.run(6.0);
    b.send(defuser, "say /plant");
    // Looks down at the bomb and holds use; without a kit it takes 10 seconds.
    b.players[defuser].angles = [89.0, 0.0, 0.0];
    b.players[defuser].buttons = 32;
    b.run(8.0);
    b.send(defuser, "say /stop");
    b.run(4.0);
    let host = &b.server.game().host;
    assert_eq!(
        host.stored("defuse").and_then(|m| m.get("said").cloned()),
        None
    );
    b.run(8.0);
    let host = &b.server.game().host;
    let said = host.stored("defuse").and_then(|m| m.get("said").cloned());
    assert_eq!(said.as_deref(), Some("defused"));
    b.finish();
}
