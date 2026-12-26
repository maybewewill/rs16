//! `PlayerClass`: what players are, in one life and in the next.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{host_with, plugin, said};
use cs_engine::ServerAssets;
use cs_engine::walk_game::buttons::{IN_ATTACK, IN_USE};
use plain::seen;

const ZOMBIE: &str = r#"
from cs16 import PlayerClass
AK, KNIFE, USP = 28, 29, 16
zombie = PlayerClass("Zombie", health=1500, armor=70, speed=300, gravity=0.5, knife_damage=33,
                     weapons=["ak47"], glow=(0, 255, 0), model="guerilla")

def look(p):
    note(f"{int(p.health)} {p.armor} {p.gravity} {int(p.maxspeed)}")
"#;

fn play(body: &str, seconds: f64) -> String {
    said(&[("class", &format!("{ZOMBIE}{body}"))], 2, seconds).remove(0)
}

#[test]
fn a_zombie_is_one_in_the_next_life_too() {
    let body = r#"
@zombie.on_begin
def begin(player): note("begin")

@zombie.on_spawn
def spawn(player): note("spawn")

@zombie.on_end
def end(player): note("end")

# The game has begun by then.
@mod.timer(5.0, repeat=False)
def start():
    p = mod.players()[0]
    # Whatever a bot has bought.
    p.set_armor(0)
    p.strip_weapons(keep_knife=True)
    look(p)
    p.give_item("weapon_ak47")
    zombie.give(p)
    look(p)
    note(f"{p.has_weapon(AK)} {p.has_weapon(KNIFE)}")
    note(f"{zombie.has(p)} {[x.slot for x in zombie.players()] == [p.slot]}")

@mod.timer(5.5, repeat=False)
def again():
    p = mod.players()[0]
    note(p.model)
    p.give_item("weapon_deagle")
    p.slay()
    p.respawn()

@mod.timer(6.0, repeat=False)
def then():
    p = mod.players()[0]
    look(p)
    note(f"{p.has_weapon(26)} {len(p.weapons) if hasattr(p, 'weapons') else 1}")
    note(f"{zombie.take(p)} {zombie.take(p)}")
    look(p)
    note(f"{p.has_weapon(KNIFE)} {p.has_weapon(USP)}")

@mod.timer(6.5, repeat=False)
def model():
    note(f"{mod.players()[0].model != 'guerilla'}")
"#;
    let told = play(body, 7.0);
    let zombie = "1500 70 0.5 300";
    let expected = format!(
        "100 0 1.0 250 {zombie} True True True True begin guerilla spawn {zombie} False 1 True \
         False 100 70 1.0 250 True True end True"
    );
    assert_eq!(told, expected);
}

#[test]
fn a_class_of_one_life() {
    let body = r#"
weak = PlayerClass("Weak", health=50, keep=False)

@mod.timer(5.0, repeat=False)
def start():
    a, b = mod.players()
    weak.give(b)
    note(f"{int(b.health)}")
    b.slay()
    b.respawn()

@mod.timer(5.5, repeat=False)
def then():
    a, b = mod.players()
    note(f"{int(b.health)} {weak.has(b)}")
    zombie.give(a)
    weak.give(a)
    note(f"{zombie.has(a)} {weak.has(a)} {int(a.health)}")
"#;
    let told = play(body, 6.0);
    assert_eq!(told, "50 100 False False True 50");
}

/// The knife takes what the class says, another weapon what it does in the game.
#[test]
fn the_knife_of_a_class_has_its_own_damage() {
    let body = r#"
@mod.hook("player_take_damage", phase="post")
def hurt(ev):
    if ev.attacker is not None:
        ev.attacker.chat(f"hit {int(ev.damage)}")

# The map has no floor, so somebody has to hold them.
held = {}

@mod.timer(0.01)
def hold():
    for p in mod.players():
        if p.slot in held:
            p.set_origin((held[p.slot], 0, 500))
            p.set_velocity((0, 0, 0))

@mod.chat_command("/bite")
def bite(player, args):
    other = [p for p in mod.players() if p.slot != player.slot][0]
    held[player.slot], held[other.slot] = 0, 40
    if args:
        zombie.give(player)
    player.strip_weapons()
    player.give_item("weapon_knife")
"#;
    let source = plugin("class", &format!("{ZOMBIE}{body}"));
    let mut b = plain::Bench::with_host(
        host_with(&[("class", &source)]),
        &[],
        ServerAssets::default(),
    );
    let who = b.join("Biter", 1, false);
    b.join("Other", 2, false);
    b.run(5.0);
    let mut hit = |command: &str| {
        b.send(who, command);
        b.run(1.0);
        b.players[who].seen.clear();
        b.press(who, IN_ATTACK);
        seen(&b, who, "chat").concat()
    };
    let as_in_the_game = hit("say /bite");
    assert!(
        as_in_the_game.contains("hit ") && !as_in_the_game.contains("hit 33"),
        "{as_in_the_game}"
    );
    let bite = hit("say /bite yes");
    assert!(bite.contains("hit 33"), "{bite}");
}

/// The class goes with the plugin, and the players are as in the game again.
#[test]
fn nothing_stays_of_a_plugin_that_goes() {
    let give = r#"
@mod.timer(5.0, repeat=False)
def start():
    zombie.give(mod.players()[0])
"#;
    let watch = r#"
@mod.timer(5.5)
def look():
    p = mod.players()[0]
    note(f"{int(p.health)} {p.gravity} {int(p.maxspeed)}")
"#;
    let source = plugin("class", &format!("{ZOMBIE}{give}"));
    let host = host_with(&[("class", &source), ("watch", &plugin("watch", watch))]);
    let mut b = bench::Bench::with_host(host);
    b.add_bots(2);
    b.run(5.2);
    assert_eq!(b.stored("watch", "said").as_deref(), Some("1500 0.5 300 "));
    assert!(b.server.game_mut().host.unload_mod("class"));
    b.run(5.5);
    let told = b.stored("watch", "said").unwrap();
    assert_eq!(told, "1500 0.5 300 100 1.0 250 ");
}

#[test]
fn nonsense_is_refused() {
    let body = r#"
def refused(call, why):
    try:
        call()
        note("done")
    except ValueError as e:
        note("ok" if why in str(e) else str(e))

lonely = PlayerClass("Lonely")

@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    refused(lambda: PlayerClass(""), "a name of 1 to 48")
    refused(lambda: PlayerClass("Zombie"), "has a class `Zombie` already")
    refused(lambda: PlayerClass("X", health=0), "a number from 1 to")
    refused(lambda: PlayerClass("X", speed=-5), "a number from 1 to 2000")
    refused(lambda: PlayerClass("X", weapons=["banana"]), "a list of weapons")
    refused(lambda: PlayerClass("X", glow=(1, 2)), "0 to 255")
    refused(lambda: PlayerClass("X", team="red"), "\"t\" or \"ct\"")
    refused(lambda: zombie.ability("Fly", lambda p: None, key="fire"), "use, reload, attack2")
    refused(lambda: zombie.ability("Fly", lambda p: None, cooldown=-1), "0 to 3600")
    refused(lambda: lonely.show(p), "has no `menu`")
    refused(lambda: zombie.give(20), "a player who is in the game")
"#;
    assert_eq!(play(body, 2.5), ["ok"; 11].join(" "));
}

#[test]
fn the_example_has_a_menu_and_a_leap() {
    let mut b = plain::Bench::new(&["mods/examples/zombie_class.py"]);
    let admin = b.join("Admin", 1, false);
    let other = b.join("Other", 2, false);
    b.run(5.0);
    b.expect(other, "say /class", "menu", "Zombie (not for your team)");
    b.expect(
        other,
        "menuselect 2",
        "chat",
        "Your class in the next life: Scout",
    );
    assert!(seen(&b, other, "menu").is_empty());
    b.expect(other, "say /class", "menu", "Scout \\r*");
    b.expect(other, "say /zombie", "chat", "only for admins");
    b.expect(admin, "say /zombie", "chat", "Press E to leap");
    // In the air nothing happens, and so there is nothing to wait for.
    b.use_key(admin);
    b.use_key(admin);
    assert!(seen(&b, admin, "center").is_empty());
    b.finish();
}

/// `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_have_classes() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities", "messages", "menus""#;
        let host = host_with_wasm(id, permissions, wasm);
        let mut b = plain::Bench::with_host(host, &[], ServerAssets::default());
        let who = b.join("Tester", 1, false);
        b.expect(who, "say /class", "menu", "Tank");
        b.expect(who, "say /shop", "menu", "For tanks $0 (only for Tank)");
        b.expect(who, "menuselect 2", "chat", "You bought: Tank");
        b.expect(who, "say /shop", "menu", "For tanks \\y$0");
        b.players[who].seen.clear();
        b.press(who, IN_USE);
        b.expect_seen(who, "the key", "chat", "boom");
        b.press(who, IN_USE);
        b.expect_seen(who, "the key", "center", "Boom: ready in");
        b.finish();
    }
}

#[test]
fn a_class_without_weapons_buys_nothing() {
    let body = r#"
from cs16 import PlayerClass
bare = PlayerClass("Bare", weapons=[])
armed = PlayerClass("Armed", weapons=["ak47"])
bought = []

@mod.timer(0.1)
def shop():
    alive = [p for p in mod.players() if p.alive]
    if bought or len(alive) < 2:
        return
    bought.append(1)
    for p, kind in zip(alive, (bare, armed)):
        kind.give(p)
        p.money, p.armor, p.has_nvg = 16000, 0, False
        paid = [p.bot_buy(what) for what in ("vesthelm", "nvgs")]
        note(f"{paid[0]} {paid[1]} {p.armor} {p.has_nvg}")
"#;
    let told = said(&[("class", body)], 2, 2.0).remove(0);
    assert_eq!(told, "False False 0 False True True 100 True");
}

#[test]
fn a_class_without_weapons_buys_none_of_a_plugin() {
    let body = r#"
from cs16 import PlayerClass, Weapon, WeaponId
gun = Weapon.custom("thunder", WeaponId.DEAGLE, "Thunder", price=1000)
axe = Weapon.custom("axe", WeaponId.KNIFE, "Axe", price=500)
bare = PlayerClass("Bare", weapons=[])
armed = PlayerClass("Armed", weapons=["deagle"])
bought = []

@mod.timer(0.1)
def shop():
    alive = [p for p in mod.players() if p.alive]
    if bought or len(alive) < 2:
        return
    bought.append(1)
    for p, kind in zip(alive, (bare, armed)):
        kind.give(p)
        p.money = 16000
        for name in ("thunder", "axe"):
            note(f"{p.buy_custom_weapon(name)} {p.money}")
"#;
    let told = said(&[("class", body)], 2, 2.0).remove(0);
    assert_eq!(told, "False 16000 False 16000 True 15000 True 14500");
}

/// In the middle of something the game does nothing can be done to a player.
#[test]
fn what_cannot_be_done_in_a_hook_changes_nothing() {
    let body = r#"
state = {"what": None}

def tried(act):
    try:
        act()
    except RuntimeError as error:
        note("middle of something" in str(error))

def on_init():
    mod.precache_sound("own/a.wav")

@mod.hook("entity_sound", 0)
def heard(e):
    if e.sample != "own/a.wav":
        return
    p = mod.players()[0]
    if state["what"] == "give":
        tried(lambda: zombie.give(p))
        note(zombie.has(p))
    else:
        tried(lambda: zombie.take(p))
        note(zombie.has(p))
        tried(lambda: state["box"].damage(5))
        tried(lambda: state["box"].use())
        tried(lambda: mod.radius_damage(p.origin, 50, 100))

@mod.timer(2.0, repeat=False)
def go():
    state["box"] = mod.create_entity("info_target")
    state["what"] = "give"

@mod.timer(2.5, repeat=False)
def on():
    zombie.give(mod.players()[0])
    state["what"] = "take"
"#;
    let first = "
@mod.timer(2.2, repeat=False)
def go():
    mod.emit_sound(mod.players()[0], \"own/a.wav\")

@mod.timer(2.7, repeat=False)
def on():
    mod.emit_sound(mod.players()[0], \"own/a.wav\")
";
    let body = format!("{ZOMBIE}{body}");
    let told = said(&[("class", &body), ("other", first)], 1, 3.0);
    assert_eq!(told[0].trim(), "True False True True True True True");
}
