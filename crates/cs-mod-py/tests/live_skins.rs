//! `Skins`: what players choose and what they look like then.

mod bench;
mod plain;

use std::sync::Arc;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{plugin, said};
use cs_engine::ServerAssets;
use cs_mod_host::{ModStatus, ServerModHost};
use cs_mod_py::attach_python_runtime;
use plain::{Bench, map, seen};

const SKINS: &str = r#"
from cs16 import Skins
skins = Skins("/skins", title="Looks")
skins.add("Arctic", model="arctic", team="t")
skins.add("Sas", model="sas", team="ct")
skins.add("Vip", model="vip", access="t")
skins.add("Gold", weapon="knife", view="models/v_gold.mdl", hand="models/p_gold.mdl")
skins.add("Red", weapon="weapon_glock18", world="models/w_red.mdl")
skins.add("Gone", weapon="knife", view="models/v_gone.mdl")

@mod.chat_command("/wear")
def wear(player, args):
    kind, name = args.split(",")
    skins.choose(player, name or None, kind or None)
    player.chat(f"worn {skins.chosen(player, kind or None)}")
"#;

const LOOK: &str = r#"
@mod.chat_command("/look")
def look(player, args):
    e = mod.entity(player.slot + 1)
    names = [f.split("/")[-1] for f in [e.model, e.viewmodel, e.weaponmodel]]
    player.chat("look " + " ".join(names))

@mod.chat_command("/team")
def team(player, args):
    player.set_team(int(args))
    player.respawn()

@mod.hook("weapon_box_dropped", 1)
def dropped(ev):
    mod.print_all("ground " + ev.entity.model)
"#;

/// The server has every file but `v_gone.mdl`.
fn files() -> ServerAssets {
    ServerAssets {
        model_loader: Some(Arc::new(|name: &str| {
            (!name.contains("gone")).then(Vec::new)
        })),
        ..ServerAssets::default()
    }
}

/// Nothing went wrong but the one skin without a file, which is said and is no silent loss.
fn finish(b: &Bench) {
    let host = &b.server.game().host;
    assert!(
        host.list_mods()
            .iter()
            .all(|m| m.status == ModStatus::Active)
    );
    let faults = host.list_faults();
    assert!(!faults.is_empty());
    for fault in faults {
        assert!(
            fault.error.contains("no file models/v_gone.mdl"),
            "{fault:?}"
        );
    }
}

fn load(host: &mut ServerModHost, id: &str, body: &str) {
    let source = plugin(id, body);
    host.load_python_source(id, &format!("{id}.py"), &source, None)
        .unwrap();
}

fn server() -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    load(&mut host, "skins", SKINS);
    load(&mut host, "look", LOOK);
    Bench::with_host(host, &[], files())
}

#[test]
fn a_player_chooses_in_the_menu_and_looks_like_it() {
    let mut b = server();
    let who = b.join("Tester", 1, false);
    b.expect(who, "say /look", "chat", "look terror.mdl");
    // The kinds, then the player models.
    b.expect(who, "say /skins", "menu", "KNIFE");
    b.expect(who, "menuselect 1", "menu", "Arctic");
    let menu = b.players[who].seen.join("\n");
    assert!(menu.contains("Sas (not for your team)"), "{menu}");
    assert!(menu.contains("Vip (you have no access)"), "{menu}");
    b.expect(who, "menuselect 2", "menu", "Arctic \\r*");
    b.expect(who, "say /look", "chat", "look arctic.mdl");
    // Grey lines do nothing.
    b.send(who, "menuselect 3");
    b.expect(who, "say /look", "chat", "look arctic.mdl");
    b.expect(who, "menuselect 1", "menu", "Usual \\r*");
    b.expect(who, "say /look", "chat", "look terror.mdl");
    // Back to the kinds. The skin whose file is missing is in no menu.
    b.expect(who, "menuselect 5", "menu", "KNIFE");
    b.expect(who, "menuselect 2", "menu", "Gold");
    assert!(!b.players[who].seen.join("\n").contains("Gone"));
    assert!(seen(&b, who, "chat").is_empty());
    finish(&b);
}

#[test]
fn weapons_change_in_the_hands_and_on_the_ground() {
    let mut b = server();
    let who = b.join("Tester", 1, false);
    b.send(who, "weapon_knife");
    b.expect(who, "say /look", "chat", "v_knife.mdl p_knife.mdl");
    b.expect(who, "say /wear knife,Gold", "chat", "worn Gold");
    b.expect(who, "say /look", "chat", "v_gold.mdl p_gold.mdl");
    b.send(who, "weapon_glock18");
    b.expect(who, "say /look", "chat", "v_glock18.mdl p_glock18.mdl");
    b.send(who, "weapon_knife");
    b.expect(who, "say /look", "chat", "v_gold.mdl p_gold.mdl");
    b.expect(who, "say /wear knife,", "chat", "worn None");
    b.expect(who, "say /look", "chat", "v_knife.mdl p_knife.mdl");
    b.send(who, "say /wear glock18,Red");
    b.send(who, "weapon_glock18");
    b.expect(who, "say /look", "chat", "v_glock18.mdl p_glock18.mdl");
    b.expect(who, "drop", "", "ground models/w_red.mdl");
    finish(&b);
}

#[test]
fn a_skin_goes_with_the_team_and_comes_back() {
    let mut b = server();
    let who = b.join_from_afar("Tester", 1);
    b.send(who, "say /wear ,Arctic");
    b.expect(who, "say /look", "chat", "look arctic.mdl");
    b.send(who, "say /team 2");
    b.expect(who, "say /look", "chat", "look urban.mdl");
    b.send(who, "say /team 1");
    b.expect(who, "say /look", "chat", "look arctic.mdl");
    b.server.change_map(map("de_aztec"));
    b.run(3.0);
    b.leave(who);
    let who = b.join_from_afar("Tester", 1);
    b.expect(who, "say /look", "chat", "look arctic.mdl");
    finish(&b);
}

const DRESSES: &str = r#"
@mod.chat_command("/dress")
def dress(player, args):
    try:
        player.set_model(args)
        player.chat("dressed")
    except ValueError as why:
        player.chat(f"no: {why}")
"#;

/// The name of a folder or a file; what the server does not have is an error in the plugin.
#[test]
fn a_model_that_is_not_there_is_an_error() {
    let mut b = server();
    load(&mut b.server.game_mut().host, "dresses", DRESSES);
    let who = b.join("Tester", 1, false);
    b.expect(who, "say /dress vip", "chat", "dressed");
    b.expect(who, "say /look", "chat", "look vip.mdl");
    b.expect(
        who,
        "say /dress gone",
        "chat",
        "no: there is no player model",
    );
    b.expect(who, "say /look", "chat", "look vip.mdl");
    let file = "say /dress models/player/arctic/arctic.mdl";
    b.expect(who, file, "chat", "dressed");
    b.expect(who, "say /look", "chat", "look arctic.mdl");
    for wrong in [
        "models/player/gone/gone.mdl",
        "models/../x.mdl",
        "a/b",
        "x\\y",
    ] {
        b.expect(who, &format!("say /dress {wrong}"), "chat", "no: ");
    }
    b.expect(who, "say /look", "chat", "look arctic.mdl");
    finish(&b);
}

#[test]
fn nothing_stays_of_a_plugin_that_goes() {
    let mut b = server();
    let who = b.join("Tester", 1, false);
    b.send(who, "weapon_knife");
    b.send(who, "say /wear ,Arctic");
    b.send(who, "say /wear knife,Gold");
    b.expect(who, "say /skins", "menu", "KNIFE");
    let host = &mut b.server.game_mut().host;
    assert!(host.unload_mod("skins"));
    b.run(0.2);
    b.expect(
        who,
        "say /look",
        "chat",
        "look terror.mdl v_knife.mdl p_knife.mdl",
    );
    b.players[who].seen.clear();
    b.send(who, "menuselect 1");
    b.send(who, "say /skins");
    assert!(seen(&b, who, "menu").is_empty());
    b.expect_seen(who, "say /skins", "chat", "/skins");
    // In the middle of the map again: the files are there already, the choice too.
    load(&mut b.server.game_mut().host, "skins", SKINS);
    b.run(0.2);
    b.expect(
        who,
        "say /look",
        "chat",
        "look arctic.mdl v_gold.mdl p_gold.mdl",
    );
    b.expect(who, "say /skins", "menu", "KNIFE");
    finish(&b);
}

const REFUSED: &str = r#"
from cs16 import Skins

def refused(call, why):
    try:
        call()
        note("done")
    except ValueError as e:
        note("ok" if why in str(e) else str(e))

skins = Skins()
skins.add("Arctic", model="arctic")

@mod.timer(2.0, repeat=False)
def later():
    p = mod.players()[0]
    refused(lambda: skins.choose(p, "Sas"), "no skin `Sas`")
    refused(lambda: skins.choose(p, "Arctic", "ak47"), "no skin `Arctic`")
    refused(lambda: skins.choose(p, "Arctic", "spoon"), "a weapon, like")
    refused(lambda: skins.show(20), "a player who is in the game")
    skins.choose(p, "Arctic")
    note(skins.chosen(p))
"#;

#[test]
fn nonsense_is_refused() {
    let told = said(&[("refused", REFUSED)], 1, 2.5);
    assert_eq!(told[0], "ok ok ok ok Arctic");
}

#[test]
fn rust_and_go_plugins_have_skins() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities""#;
        let mut b = bench::Bench::with_host(host_with_wasm(id, permissions, wasm));
        b.add_bots(1);
        b.run(2.0);
        assert!(b.active(id));
        let told = b.stored(id, "skins").unwrap();
        assert_eq!(told, "none Arctic refused own ", "{id}");
    }
}
