//! The weapons of players and the planted bomb.

mod bench;

use bench::Bench;
use bench::wasm::{host_with_wasm, rust_plugin};

use bench::said;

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
