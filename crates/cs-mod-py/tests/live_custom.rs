//! Weapons of plugins, as a player with the original client shoots them.

mod bench;
mod plain;

use std::sync::Arc;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::messages::SvcMessage;
use plain::Bench;

const ATTACK: u16 = 1;
const RELOAD: u16 = 1 << 13;

/// `/gun` gives the weapon and puts the other player in front of the one who asks.
const GUN: &str = r#"
from cs16 import mod, Weapon, WeaponId

@mod.info(id="gun", version="1.0.0", permissions=["entities", "commands", "storage", "timers"])
def _meta():
    pass

gun = Weapon.custom("thunder", WeaponId.DEAGLE, "Thunder", damage=0.5, fire_rate=0.25,
                    clip=3, reserve=9, reload_time=4, speed=180, price=1000, recoil=2.0,
                    w_model="models/thunder/w_thunder.mdl",
                    v_model="models/thunder/v_thunder.mdl",
                    p_model="models/thunder/p_thunder.mdl",
                    fire_sound="weapons/thunder.wav")

def note(word):
    mod.storage.set("said", mod.storage.get("said", "") + word + " ")

@gun.on_shot
def shot(player):
    note("shot")

@gun.on_hit
def hit(player, victim, damage, hit_group):
    # Half the damage: the whole shot of the Desert Eagle would leave under 60.
    note(f"hit:{victim.name}:{20 <= damage <= 40}:{60 < victim.health < 90}")
    if more:
        more["left"] = victim.health
        victim.damage(10, player)

more = {}

@mod.chat_command("/more")
def harm(player, args):
    if more:
        for other in mod.players():
            if other.name != player.name:
                lost = more["left"] - other.health
                note(f"more:{lost:.0f}")
    else:
        more["left"] = 0

# The test map has no floor: both are held where they are, or they fall past each other.
def hold(player):
    player.set_gravity(0.001)
    player.set_velocity((0, 0, 0))

def face(player):
    hold(player)
    for other in mod.players():
        if other.name != player.name:
            x, y, z = player.origin
            hold(other)
            other.set_origin((x + 100, y, z))

@mod.chat_command("/gun")
def get(player, args):
    player.give_custom_weapon(gun)
    face(player)

@mod.chat_command("/wasm")
def wasm(player, args):
    player.give_custom_weapon("wasm_gun")
    face(player)

@mod.chat_command("/drop")
def drop(player, args):
    player.drop_slot(2)

@mod.chat_command("/box")
def box(player, args):
    for thing in mod.entities("weaponbox"):
        note(thing.model)

@mod.chat_command("/tell")
def tell(player, args):
    w = player.weapon()
    note(f"{w.custom}:{w.clip}:{w.reserve}:{player.maxspeed:.0f}")

@mod.chat_command("/buy")
def buy(player, args):
    had = player.money
    sold = player.buy_custom_weapon("thunder")
    note(f"{sold}:{had - player.money}")

@mod.chat_command("/rich")
def rich(player, args):
    player.add_money(2000)

@mod.chat_command("/bad")
def bad(player, args):
    for wrong in ({"fire_rate": 0}, {"clip": 0}, {"colour": 1}, {"damage": "much"}):
        try:
            mod.register_custom_weapon(Weapon.custom("x", WeaponId.AK47, **wrong))
        except (ValueError, TypeError):
            note("no")
"#;

/// The server has the files of the plugin's weapon. The game's own are left to the stand-ins: an
/// empty player model would have nothing that a bullet can hit.
fn files() -> ServerAssets {
    ServerAssets {
        model_loader: Some(Arc::new(|name: &str| {
            name.contains("thunder").then(Vec::new)
        })),
        ..ServerAssets::default()
    }
}

/// The names of the files of the original client's list: `res_type` 0 is a sound, 2 a model.
fn listed(b: &Bench, who: usize, res_type: u8, index: u16) -> String {
    let resources = b.players[who].probe.core().resources();
    let needed = resources.needed().iter().map(|n| &n.entry);
    let mut all = resources.on_hand().iter().chain(needed);
    let found = all.find(|r| r.res_type == res_type && r.index == index);
    found.map_or_else(String::new, |r| r.filename.clone())
}

/// One shot, and the sounds `who` was told to play for it.
fn heard(b: &mut Bench, who: usize) -> Vec<String> {
    let mut indices = Vec::new();
    for frame in 0..10 {
        b.players[who].buttons = if frame < 5 { ATTACK } else { 0 };
        for (at, p) in b.players.iter_mut().enumerate() {
            p.probe.queue_cmd(GoldSrcUserCmd {
                msec: 10,
                buttons: p.buttons,
                viewangles: p.angles.into(),
                ..GoldSrcUserCmd::default()
            });
            p.probe.pump(b.now);
            for msg in p.probe.messages() {
                if let SvcMessage::Sound(sound) = msg
                    && at == who
                {
                    indices.push(sound.sound_index);
                }
            }
            p.probe.clear_messages();
        }
        b.now += 0.01;
        b.server.frame(&mut b.net, b.now);
    }
    indices.into_iter().map(|i| listed(b, who, 0, i)).collect()
}

fn start(mut host: ServerModHost) -> (Bench, usize) {
    attach_python_runtime(&mut host);
    host.load_python_source("gun", "gun.py", GUN, None).unwrap();
    let mut b = Bench::with_host(host, &[], files());
    for line in ["mp_freezetime 0", "mp_autoteambalance 0", "mp_limitteams 0"] {
        let _ = b.server.console_command(line);
    }
    let shooter = b.join("Shooter", 1, false);
    b.join("Target", 2, false);
    // The round starts anew once both teams have a player.
    b.run(6.0);
    (b, shooter)
}

fn said(b: &Bench, id: &str, key: &str) -> String {
    let host = &b.server.game().host;
    let stored = host.stored(id).and_then(|m| m.get(key).cloned());
    stored.unwrap_or_default().trim().to_string()
}

fn take(b: &mut Bench, who: usize, buttons: u16) {
    b.players[who].buttons = buttons;
    b.run(0.05);
    b.players[who].buttons = 0;
    b.run(0.05);
}

fn told(b: &mut Bench, who: usize) -> String {
    let before = said(b, "gun", "said");
    b.send(who, "say /tell");
    said(b, "gun", "said")[before.len()..].trim().to_string()
}

#[test]
fn a_weapon_of_a_plugin_shoots_reloads_and_tells() {
    let (mut b, who) = start(bench::host_with(&[]));
    b.send(who, "say /gun");
    // The draw of the weapon ends.
    b.run(2.0);
    assert_eq!(told(&mut b, who), "thunder:3:9:180");
    // What the original client draws: its own view, and the gun in the hands for the other.
    let view = b.players[who].probe.client_data().unwrap().viewmodel;
    let view = u16::try_from(view).unwrap();
    assert_eq!(listed(&b, who, 2, view), "models/thunder/v_thunder.mdl");
    let other = b.players[1].probe.entities()[&1].weaponmodel;
    assert_eq!(listed(&b, 1, 2, other), "models/thunder/p_thunder.mdl");

    let sounds = heard(&mut b, who);
    assert!(
        sounds.iter().any(|s| s.ends_with("weapons/thunder.wav")),
        "{sounds:?}"
    );
    assert_eq!(
        said(&b, "gun", "said"),
        "thunder:3:9:180 shot hit:Target:True:True"
    );
    // Twice the recoil: the view of the plain gun would be back under 2 degrees by now.
    let punch = b.players[who].probe.client_data().unwrap().punchangle;
    assert!(punch.x < -2.0, "{punch:?}");
    // A quarter of the rate: the Desert Eagle would be ready again after 0.225 s.
    b.run(0.2);
    take(&mut b, who, ATTACK);
    assert_eq!(told(&mut b, who), "thunder:2:9:180", "too early");
    b.run(0.6);
    take(&mut b, who, ATTACK);
    assert_eq!(told(&mut b, who), "thunder:1:9:180");

    // Reload waits until the gun is ready again.
    b.run(1.2);
    take(&mut b, who, RELOAD);
    b.run(2.5);
    assert_eq!(told(&mut b, who), "thunder:1:9:180", "not yet full");
    b.run(2.0);
    assert_eq!(told(&mut b, who), "thunder:3:7:180");
    // Dropped, it lies there with the model of its own.
    b.send(who, "say /drop");
    let before = said(&b, "gun", "said");
    b.send(who, "say /box");
    assert_eq!(
        said(&b, "gun", "said")[before.len()..].trim(),
        "models/thunder/w_thunder.mdl"
    );
    b.finish();
}

#[test]
fn harm_done_for_a_hit_is_not_another_hit() {
    let (mut b, who) = start(bench::host_with(&[]));
    b.send(who, "say /gun");
    b.run(2.0);
    b.send(who, "say /more");
    take(&mut b, who, ATTACK);
    b.run(1.0);
    b.send(who, "say /more");
    let expected = "shot hit:Target:True:True more:10";
    assert_eq!(said(&b, "gun", "said"), expected);
    b.finish();
}

#[test]
fn a_weapon_of_a_plugin_is_bought_and_nonsense_is_refused() {
    let (mut b, who) = start(bench::host_with(&[]));
    b.send(who, "say /buy");
    b.send(who, "say /rich");
    b.send(who, "say /buy");
    b.send(who, "say /tell");
    b.send(who, "say /bad");
    assert_eq!(
        said(&b, "gun", "said"),
        "False:0 True:1000 thunder:3:9:180 no no no no"
    );
    b.finish();
}

#[test]
fn a_rust_plugin_makes_a_weapon_and_hears_of_its_shots() {
    let permissions = r#""timers", "storage", "entities", "commands", "cvars""#;
    let wasm = rust_plugin("live_b_rs");
    let (mut b, who) = start(host_with_wasm("live_b_rs", permissions, wasm));
    b.send(who, "say /wasm");
    b.run(2.0);
    // The fixture has made the first player the VIP, who runs at 227.
    assert_eq!(told(&mut b, who), "wasm_gun:4:0:227");
    take(&mut b, who, ATTACK);
    b.run(0.2);
    assert_eq!(said(&b, "live_b_rs", "shot"), "0");
    assert_eq!(said(&b, "live_b_rs", "hit"), "1 true");
}

#[test]
fn a_go_plugin_makes_a_weapon_and_hears_of_its_shots() {
    let permissions = r#""timers", "storage", "entities""#;
    let wasm = go_plugin("custom_go");
    let (mut b, who) = start(host_with_wasm("custom_go", permissions, wasm));
    b.send(who, "say /wasm");
    b.run(2.0);
    assert_eq!(told(&mut b, who), "wasm_gun:4:0:250");
    take(&mut b, who, ATTACK);
    b.run(0.2);
    assert_eq!(said(&b, "custom_go", "error"), "");
    assert_eq!(said(&b, "custom_go", "shot"), "0");
    assert_eq!(said(&b, "custom_go", "hit"), "1 true");
}

#[test]
fn the_example_weapon_is_bought_with_a_word() {
    let mut b = Bench::new(&["mods/examples/custom_weapon.py"]);
    let who = b.join("Tester", 1, false);
    b.run(6.0);
    b.expect(who, "say /thunder", "chat", "costs $2000");
    let _ = b.server.console_command("mp_startmoney 16000");
    b.join("Other", 2, false);
    b.run(6.0);
    b.expect(who, "say /thunder", "chat", "Thunder is in your hands");
    b.finish();
}
