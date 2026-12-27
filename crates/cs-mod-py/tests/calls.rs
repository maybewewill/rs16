//! What a call of the plugin interface does with names, teams, items and nonsense, and what is said
//! about a mistake while the plugin is loaded.

mod bench;
mod plain;

use bench::{Bench, host_with, logged, plugin, said};
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;

/// `raises("ValueError", lambda: ..., "words of the sentence")` notes what is not as wanted.
///
/// What is asked for in one frame is there in the next, so a test has steps.
const RAISES: &str = r#"
from cs16 import Player, Plugin, Team, Armor, WeaponId, vfx

def raises(kind, what, *words):
    was = None
    try:
        note("nothing raised:", kind, words, what())
        return
    except ValueError as error:
        was, text = "ValueError", str(error)
    except TypeError as error:
        was, text = "TypeError", str(error)
    except KeyError as error:
        was, text = "KeyError", str(error)
    except RuntimeError as error:
        was, text = "RuntimeError", str(error)
    missing = [w for w in words if w not in text]
    if was != kind or missing:
        note("other:", was, text, missing)

def same(what, got, wanted):
    if got != wanted:
        note("wrong", what, repr(got), "not", repr(wanted))

steps = []

def step(func):
    steps.append(func)
    return func

@mod.timer(0.05)
def next_step():
    if mod.time < 2 or not steps:
        return
    steps.pop(0)()
    if not steps:
        note("done")
"#;

/// Runs the steps of `body` with two bots, who are in different teams; every line that it notes is
/// a mistake.
fn right(body: &str) {
    let body = format!("{RAISES}\n{body}");
    let said = said(&[("calls", &body)], 2, 4.0);
    assert_eq!(said[0], "done");
}

/// Why a plugin with this text is not loaded.
fn load(permissions: &str, body: &str) -> Result<String, String> {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    let source = format!(
        "from cs16 import *\nmod.info(id=\"x\", version=\"1\", permissions=[{permissions}])\n{body}\n"
    );
    host.load_python_source("x", "x.py", &source, None)
}

#[test]
fn a_value_goes_where_its_name_says() {
    right(
        r#"
@step
def look():
    p = Player(0)
    p.set_godmode(True)
    p.set_godmode(enabled=False)
    p.set_noclip(True)
    p.set_noclip(enabled=False)
    p.set_defuser(True)
    p.set_defuser(has=False)
    p.set_nvg(True)
    p.set_nvg(has=False)
    p.give_item(item_name="weapon_ak47")

@step
def named():
    p = Player(0)
    same("switches", (p.godmode, p.noclip, p.has_defuser, p.has_nvg), (False,) * 4)
    p.set_weapon_clip(weapon_id=WeaponId.AK47, clip=7)
    p.set_bpammo(weapon_id=WeaponId.AK47, amount=11)
    p.set_health(hp=55)
    p.set_money(amount=1234)

@step
def seen():
    p = Player(0)
    same("clip", p.weapon_clip(weapon_id=WeaponId.AK47), 7)
    same("reserve", p.bpammo_of(weapon_id=WeaponId.AK47), 11)
    same("numbers", (p.health, p.money), (55, 1234))
    mod.storage.set(key="there", value="x")
    same("there", mod.storage.get(key="there", default="y"), "x")
    same("not there", mod.storage.get("gone", default="y"), "y")
    raises("TypeError", lambda: p.set_health(health=5), "health", "hp")
    raises("TypeError", lambda: p.set_health(5, hp=5), "multiple values", "hp")
    raises("TypeError", lambda: p.set_health(), "missing", "hp")
    raises("TypeError", lambda: p.hud("x", colour=(1, 2, 3)), "colour")
    raises("TypeError", lambda: mod.players(alive=True), "alive", "alive_only")
    raises("TypeError", lambda: mod.info(id="a", perms=[]), "perms", "permissions")
    def forget():
        del mod.storage["gone"]
    raises("KeyError", forget)
"#,
    );
}

#[test]
fn a_team_has_every_name_and_nonsense_is_refused() {
    right(
        r#"
def moves(word, team):
    @step
    def by_name():
        Player(0).team = word
    @step
    def there():
        same(word, int(Player(0).team), team)
        Player(0).set_team(team=3 - team)
    @step
    def back():
        same("the other", int(Player(0).team), 3 - team)
        Player(0).set_team(word)
    @step
    def there_again():
        same(word, int(Player(0).team), team)

for word, team in (("t", 1), ("ct", 2), ("T", 1), ("terrorist", 1), (2, 2), (Team.T, 1)):
    moves(word, team)

@step
def nonsense():
    p = Player(0)
    raises("ValueError", lambda: p.set_team("blue"), "blue", "ct")
    raises("ValueError", lambda: p.set_team(9), "9")

@step
def watch():
    p = Player(0)
    same("still", (int(p.team), p.alive), (1, True))
    p.set_team("spec")

@step
def watches():
    p = Player(0)
    same("spectator", (int(p.team), p.alive), (3, False))
    Player(1).team = "t"

@step
def groups():
    same("by team", [len(mod.players(team=t)) for t in ("t", 1, "ct", "spec")], [1, 1, 0, 1])
"#,
    );
}

#[test]
fn an_item_has_its_name_with_and_without_the_front() {
    right(
        r#"
@step
def look():
    p = Player(0)
    p.strip_weapons()

@step
def give():
    p = Player(0)
    same("empty hands", p.has_weapon(0), False)
    for name in ("ak47", "weapon_deagle", "kevlar"):
        p.give_item(name)

@step
def has():
    p = Player(0)
    for weapon in (WeaponId.AK47, WeaponId.DEAGLE):
        same(weapon, p.has_weapon(weapon), True)
    same("kevlar", (p.armor, p.armor_kind), (100, Armor.KEVLAR))
    raises("ValueError", lambda: p.give_item("ak74"), "ak74", "weapon_ak47")
    raises("ValueError", lambda: p.give_item(""), "")
    same("shield", (mod.item("shield").id, mod.item(WeaponId.SHIELD).id), (WeaponId.SHIELD,) * 2)
    p.set_armor(0)

@step
def bare():
    p = Player(0)
    same("no armor", (p.armor, p.armor_kind), (0, Armor.NONE))
    raises("ValueError", lambda: p.set_model("../secret"), "models/player")
    raises("ValueError", lambda: p.set_model("models/player/arctic"), "models/player")
    p.set_model("arctic")

@step
def dressed():
    same("model", Player(0).model, "arctic")
"#,
    );
}

#[test]
fn the_bomb_the_team_killer_and_the_view() {
    right(
        r#"
@step
def look():
    p, other = Player(0), Player(1)
    p.has_bomb = True
    p.set_score(5, 0)

@step
def bomb():
    p = Player(0)
    same("bomb", (p.has_bomb, p.has_weapon(WeaponId.C4)), (True, True))
    p.has_bomb = False
    p.set_team_killer(False)

@step
def none():
    p, other = Player(0), Player(1)
    same("no bomb", (p.has_bomb, p.has_weapon(WeaponId.C4)), (False, False))
    same("frags", p.frags, 5)
    same("own eyes", p.view_entity, None)
    p.view_entity = other
    same("other eyes", p.view_entity.index, other.index)
    p.view_entity = None
    seen = {p: 1, other: 2}
    same("a key", (seen[Player(0)], Player(1) in {other}, Player(0) == other), (1, True, False))
    same("sees", p.can_see(other), True)
    other.kick("bye")

@step
def later():
    p, other = Player(0), Player(1)
    same("who has left", p.can_see(other), False)
"#,
    );
}

#[test]
fn a_slot_that_is_nobody_is_refused() {
    right(
        r#"
@step
def look():
    at = (0, 0, 64)
    for show in (
        lambda slot: vfx.sparks(at, slot=slot),
        lambda slot: vfx.explosion(at, slot=slot),
        lambda slot: vfx.world_decal(at, "{bigshot1", slot=slot),
        lambda slot: mod.hud("x", slot=slot),
        lambda slot: mod.dhud("x", slot=slot),
        lambda slot: mod.screen_fade(slot=slot),
        lambda slot: mod.screen_shake(slot=slot),
    ):
        raises("TypeError", lambda: show("x"), "slot")
        show(None)
        show(Player(0))
        show(0)
"#,
    );
}

#[test]
fn a_blast_spares_the_team_as_a_grenade_does() {
    right(
        r#"
@step
def together():
    Player(1).team = Player(0).team
    mod.set_cvar("mp_friendlyfire", 0)

def blast(friendly):
    a, b = Player(0), Player(1)
    a.set_health(100)
    b.set_health(100)
    mod.radius_damage(b.origin, 40, 300, attacker=a)
    same(f"friendly fire {friendly}", (b.health < 100, a.team == b.team), (friendly, True))

@step
def spared():
    blast(False)
    mod.set_cvar("mp_friendlyfire", 1)

@step
def hurt():
    blast(True)
"#,
    );
}

#[test]
fn files_and_sounds_after_the_loading_are_refused_with_a_sentence() {
    right(
        r#"
mod.precache_sound("own/bell.wav")
mod.precache_model("models/own/lamp.mdl")

@step
def look():
    for load in (mod.precache_model, mod.precache_generic, mod.precache_sound):
        raises("RuntimeError", lambda: load("models/own/late.mdl"), "models/own/late.mdl")
    raises("ValueError", lambda: mod.emit_sound(Player(0), "own/never.wav"), "own/never.wav")
    raises("ValueError", lambda: Player(0).emit_sound("own/never.wav"), "own/never.wav")
    mod.emit_sound(Player(0), "own/bell.wav")
    Player(0).emit_sound(sample="own/bell.wav")
    # What is there already may be asked for again.
    mod.precache_model("models/own/lamp.mdl")
    mod.precache_sound("own/bell.wav")
"#,
    );
}

#[test]
fn a_cvar_a_command_and_a_function_of_its_own() {
    let body = r#"
@mod.export_fn("calls.twice")
def twice(number, word="x"):
    return number * 2

@mod.export_fn("calls.wrong")
def wrong():
    raise ValueError("on purpose")

@mod.hook("server_command", 0)
def typed(ev):
    if ev.command.startswith("calls_say"):
        return "an answer to the console"

@mod.timer(2.0, repeat=False)
def look():
    mod.set_cvar("mp_footsteps", False)
    mod.set_cvar("mp_flashlight", True)
    same("call", mod.call_fn("calls.twice", 21), 42)
    same("as a plugin", Plugin("calls").twice(4), 8)
    raises("ValueError", lambda: mod.call_fn("calls.wrong"), "on purpose")
    same("nobody", mod.call_fn("calls.nobody"), None)
    mod.server_exec("no_such_command_here 1")
    mod.server_exec("calls_say")

@mod.timer(2.3, repeat=False)
def later():
    same("cvars", (mod.get_cvar("mp_footsteps").value, mod.cvar_int("mp_flashlight")), ("0", 1))
    note("done")
"#;
    let body = format!("{RAISES}\n{body}");
    let source = plugin("calls", &body).replace("\"files\"", "\"files\", \"rpc\"");
    let (b, lines) = logged(|| {
        let mut b = Bench::with_host(host_with(&[("calls", &source)]));
        b.add_bots(2);
        b.run(2.5);
        b
    });
    assert_eq!(b.stored("calls", "said").unwrap(), "done ");
    let has = |text: &str| lines.iter().any(|l| l.contains(text));
    assert!(has("no_such_command_here"), "{lines:#?}");
    assert!(has("an answer to the console"), "{lines:#?}");
}

#[test]
fn a_missing_cvar_is_none_without_the_permission_too() {
    let source = r#"
from cs16 import mod
mod.info(id="bare", version="1", permissions=["storage"])

@mod.timer(0.1, repeat=False)
def look():
    mod.storage.set("said", f"{mod.get_cvar('no_such_cvar')} {mod.get_cvar('mp_c4timer')}")
"#;
    let mut b = Bench::new(&[("bare", source)]);
    b.run(0.5);
    let said = b.stored("bare", "said").unwrap();
    assert!(
        said.starts_with("None ") && !said.ends_with("None"),
        "{said}"
    );
}

#[test]
fn a_wrong_declaration_is_an_error_in_its_line() {
    let all = r#""entities", "menus", "storage", "timers", "messages", "rpc""#;
    for (body, why) in [
        ("Prop(\"\")", "models/"),
        ("Prop(\"models/w_c4.mdl\", size=(0, 0, 0))", "4096"),
        (
            "Prop(\"models/w_c4.mdl\", name=\"a\")\nProp(\"models/w_c4.mdl\", name=\"a\")",
            "already",
        ),
        ("Shop().item(\"Gun\", -1, print)", "price"),
        ("Shop().item(\"\", 1, print)", "name"),
        ("Shop().item(\"Gun\", 1, print, team=\"blue\")", "team"),
        ("Shop()\nShop()", "/shop"),
        ("PlayerClass(\"Heavy\", health=-5)", "health"),
        ("PlayerClass(\"Heavy\", weapons=[\"ak74\"])", "ak74"),
        ("PlayerClass(\"Heavy\")\nPlayerClass(\"Heavy\")", "Heavy"),
        (
            "PlayerClass(\"Heavy\").ability(\"Jump\", print, key=\"x\")",
            "key",
        ),
        ("GameMode(\"Tag\", countdown=-1)", "countdown"),
        ("GameMode(\"Tag\").side(\"\")", "side"),
        ("GameMode(\"Tag\").side(\"It\", team=\"blue\")", "team"),
        ("GameMode(\"Tag\", time_wins=\"nobody\").side(\"It\")", ""),
        ("Zone(\"\")", "name"),
        ("Zone(\"a\").on_inside(-1)(print)", "every"),
        ("Skins().add(\"\")", "name"),
        (
            "Skins().add(\"Gold\", weapon=\"ak74\", view=\"models/v.mdl\")",
            "ak74",
        ),
        ("Scheduler().every(-1, print)", "seconds"),
        ("PlayerData(\"p\", kills=[1])", "kills"),
        ("Rewind(seconds=-3)", "seconds"),
        (
            "mod.register_custom_weapon(Weapon.custom(\"x\", WeaponId.AK47, clip=0))",
            "clip",
        ),
    ] {
        match load(all, body) {
            Ok(_) if why.is_empty() => {}
            Ok(id) => panic!("`{body}` is taken as {id}"),
            Err(error) => {
                assert!(
                    error.contains("ValueError") || error.contains("TypeError"),
                    "`{body}`: {error}"
                );
                assert!(error.contains(why), "`{body}`: {error}");
                let line = body.lines().count() + 2;
                assert!(error.contains(&format!("line {line}")), "`{body}`: {error}");
            }
        }
    }
}

#[test]
fn a_right_declaration_is_taken() {
    let all = r#""entities", "menus", "storage", "timers", "messages", "rpc""#;
    let body = r#"
money = PlayerData("money", coins=5, vip=False)
heavy = PlayerClass("Heavy", health=200, weapons=["ak47", "weapon_deagle"], team="ct", menu="/class")
light = PlayerClass("Light", speed=320, team=2, menu="/class")
light.ability("Leap", print, key="use", cooldown=3)
shop = Shop(currency=(money, "coins"))
shop.item("Gun", 100, print, team="t")
shop.item("Armor", 100, print, team=1, player_class=heavy)
Shop("Other", "/other").item("Gun", 100, print)
Prop("models/w_c4.mdl", name="a")
Prop("models/w_c4.mdl", name="b")
mode = GameMode("Tag", time_wins="It")
mode.side("It", team="t", first=1)
mode.side("Runner", heavy, team=2)
Zone("a").on_inside(0.5)(print)
Camera("c")
Skins().add("Gold", weapon="ak47", view="models/v_gold.mdl")
Scheduler().every(1, print)
Rewind(seconds=5)
mod.export_fn("x.y")(print)
mod.on_event("x.z")(print)
"#;
    assert_eq!(load(all, body), Ok("x".to_string()));
}

#[test]
fn a_missing_or_misspelt_permission_is_an_error_in_its_line() {
    for (body, permission) in [
        ("Scheduler()", "timers"),
        ("Shop()", "menus"),
        ("Zone(\"a\")", "entities"),
        ("Prop(\"models/w_c4.mdl\")", "entities"),
        ("PlayerClass(\"a\")", "entities"),
        ("GameMode(\"a\")", "entities"),
        ("Skins()", "entities"),
        ("PlayerData(a=1)", "storage"),
        ("mod.export_fn(\"a\")(print)", "rpc"),
        ("mod.on_event(\"a\")(print)", "rpc"),
        ("mod.set_cvar(\"a\", 1)", "cvars"),
    ] {
        let error = load("\"sound\"", body).expect_err(body);
        assert!(error.contains("PermissionError"), "`{body}`: {error}");
        assert!(error.contains(permission), "`{body}`: {error}");
    }
    let error = load("\"entity\"", "").unwrap_err();
    assert!(error.contains("ValueError"), "{error}");
    assert!(
        error.contains("entity") && error.contains("entities"),
        "{error}"
    );
    assert!(load("\"http:example.com\", \"entities\"", "").is_ok());
}

/// What is wrong only on the map is a fault of the plugin, as `--test-plugin` reports it.
#[test]
fn a_declaration_that_fails_on_the_map_is_a_fault() {
    use cs_engine::ServerAssets;
    use std::sync::Arc;
    let source = r#"
from cs16 import mod, Prop
mod.info(id="lamps", version="1", permissions=["entities"])
Prop("models/not_there.mdl", name="lamp")
"#;
    let files = ServerAssets {
        model_loader: Some(Arc::new(|_: &str| None)),
        ..ServerAssets::default()
    };
    let dumps = std::env::temp_dir().join(format!("calls-dumps-{}", std::process::id()));
    let mut host = ServerModHost::new();
    host.set_fault_dump_dir(&dumps);
    attach_python_runtime(&mut host);
    host.load_python_source("lamps", "lamps.py", source, None)
        .unwrap();
    let mut b = plain::Bench::with_host(host, &[], files);
    b.run(0.1);
    let faults = b.server.game().host.list_faults();
    assert_eq!(faults.len(), 1, "{faults:#?}");
    assert!(faults[0].error.contains("models/not_there.mdl"));
    // It is no crash that somebody has to run again.
    assert!(!dumps.exists());
    // The rest of the plugin goes on.
    let mods = b.server.game().host.list_mods();
    assert_eq!(mods[0].status, cs_mod_host::ModStatus::Active);
}

const HELLO: &str = r#"
from cs16 import mod
mod.info(id="hello", version="1", permissions=["messages"])

@mod.hook("client_put_in_server", phase="post")
def hello(ev):
    ev.player.chat("welcome to the server")
    ev.player.hud("welcome on the screen")
"#;

#[test]
fn what_is_said_to_a_player_who_enters_arrives() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("hello", "hello.py", HELLO, None)
        .unwrap();
    let mut b = plain::Bench::with_host(host, &[], cs_engine::ServerAssets::default());
    for name in ["One", "Two"] {
        let who = b.join(name, 1, false);
        b.run(0.5);
        b.expect_seen(who, "joining", "chat", "welcome to the server");
        b.expect_seen(who, "joining", "hud", "welcome on the screen");
        let chats = plain::seen(&b, who, "chat");
        let mine = chats.iter().filter(|l| l.contains("welcome")).count();
        assert_eq!(mine, 1, "{chats:?}");
    }
    b.finish();
}

#[test]
fn a_field_declared_true_or_false_stays_one() {
    let body = r#"
from cs16 import PlayerData, Player
data = PlayerData("p", vip=False, on=True, kills=0, name="x")

@mod.timer(2.0, repeat=False)
def look():
    p = Player(0)
    mine = data[p]
    note(repr(mine.vip), repr(mine.on), repr(mine.kills), repr(mine.name))
    mine.vip = True
    mine.kills = 1
    note(repr(mine.vip), repr(data.get(p, "vip")), repr(mine.kills), repr(data.get(p, "kills")))
"#;
    let said = said(&[("data", body)], 1, 2.5);
    assert_eq!(said[0], "False True 0 'x' True True 1 1");
}

/// Every public class of the stub can be imported, also those that are there for type hints only.
#[test]
fn every_class_of_the_stub_can_be_imported() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/python/cs16.pyi");
    let stub = std::fs::read_to_string(path).unwrap();
    let names = stub.lines().filter_map(|line| {
        let name = line.strip_prefix("class ")?;
        let end = name.find(['(', ':'])?;
        let name = &name[..end];
        (!name.starts_with('_')).then_some(name)
    });
    let names: Vec<&str> = names.collect();
    assert!(names.len() > 40, "{names:?}");
    let missing: Vec<_> = names
        .iter()
        .filter(|name| load("", &format!("from cs16 import {name}")).is_err())
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    let hints = "from cs16 import Cvar, Task\n\
                 def a(c: Cvar, t: Task) -> Task:\n    return t";
    load("", hints).unwrap();
}
