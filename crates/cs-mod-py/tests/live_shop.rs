//! `Shop`: what players buy and what they pay.

mod bench;
mod plain;

use bench::plugin;
use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

const SHOP: &str = r#"
from cs16 import PlayerData, Shop
data = PlayerData(gold=5)
shop = Shop("Things")
gold = Shop("Gold", command="/gold", currency=(data, "gold"), dead=True)

@shop.item("Once a round", 100, per_round=1)
def once(player):
    player.chat("here you are")

@shop.item("Twice a map", 10, per_map=2)
def twice(player): pass

@shop.item("No", 200)
def no(player): return False

@shop.item("Reason", 200)
def reason(player): return "not on Sundays"

@shop.item("Broken", 200)
def broken(player): return [][1]

@shop.item("For ct", 1, team="ct")
def ct(player): pass

@shop.item("For admins", 1, access="t")
def admins(player): pass

@shop.item("Dear", 16001)
def dear(player): pass

gold.item("Ring", 3, twice)

@mod.chat_command("/have")
def have(player, args):
    player.chat(f"have {player.money} {data[player].gold}")

@mod.chat_command("/rich")
def rich(player, args):
    player.set_money(1000)

@mod.chat_command("/die")
def die(player, args):
    player.slay()

@mod.chat_command("/buy")
def buy(player, args):
    shop.buy(player, args)
"#;

fn load(host: &mut ServerModHost, id: &str, body: &str) {
    let source = plugin(id, body).replace("\"messages\"", "\"messages\", \"menus\"");
    host.load_python_source(id, &format!("{id}.py"), &source, None)
        .unwrap();
}

fn server() -> (Bench, usize) {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    load(&mut host, "shop", SHOP);
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Tester", 1, false);
    b.send(who, "say /rich");
    (b, who)
}

#[test]
fn players_pay_for_what_they_get() {
    let (mut b, who) = server();
    b.expect(who, "say /shop", "menu", "Things \\w$1000");
    let menu = seen(&b, who, "menu").join("");
    for line in [
        "Once a round \\y$100",
        "For ct $1 (not for your team)",
        "For admins $1 (you have no access)",
    ] {
        assert!(menu.contains(line), "{line}: {menu}");
    }
    b.expect(who, "menuselect 1", "chat", "here you are");
    b.expect_seen(who, "the choice", "chat", "You bought: Once a round");
    b.expect(who, "say /have", "chat", "have 900 5");
    b.expect(
        who,
        "say /shop",
        "menu",
        "Once a round $100 (no more in this round)",
    );
    b.send(who, "menuselect 1");
    b.expect(who, "say /have", "chat", "have 900 5");
    b.expect(who, "say /buy Twice a map", "chat", "You bought");
    b.expect(who, "say /buy Twice a map", "chat", "You bought");
    b.expect(who, "say /buy Twice a map", "chat", "no more on this map");
    b.expect(who, "say /have", "chat", "have 880 5");
    b.expect(who, "say /buy Dear", "chat", "too expensive");
    // Another round.
    let _ = b.server.console_command("sv_restart 1");
    b.run(2.0);
    b.expect(who, "say /buy Once a round", "chat", "You bought");
    b.expect(who, "say /buy Twice a map", "chat", "no more on this map");
    b.finish();
}

#[test]
fn a_no_gives_the_money_back() {
    let (mut b, who) = server();
    b.expect(
        who,
        "say /buy No",
        "chat",
        "No: not now, you keep your money",
    );
    b.expect(who, "say /buy Reason", "chat", "not on Sundays");
    b.expect(who, "say /have", "chat", "have 1000 5");
    b.expect(who, "say /buy Broken", "chat", "Broken: not now");
    b.expect(who, "say /have", "chat", "have 1000 5");
}

#[test]
fn points_are_money_and_the_dead_may_buy() {
    let (mut b, who) = server();
    b.send(who, "say /die");
    b.expect(who, "say /buy No", "chat", "only for the living");
    b.expect(who, "say /gold", "menu", "Gold \\w5 gold");
    b.expect(who, "menuselect 1", "chat", "You bought: Ring");
    b.expect(who, "say /have", "chat", " 2");
    b.expect(who, "say /gold", "menu", "Ring 3 gold (too expensive)");
    // The shop goes with its plugin, and its menu, too.
    assert!(b.server.game_mut().host.unload_mod("shop"));
    b.run(0.2);
    b.players[who].seen.clear();
    b.send(who, "menuselect 1");
    b.expect(who, "say /gold", "chat", "/gold");
    assert!(seen(&b, who, "menu").is_empty());
    load(&mut b.server.game_mut().host, "shop", SHOP);
    b.run(0.2);
    b.expect(who, "say /gold", "menu", "Gold");
    b.finish();
}

#[test]
fn nonsense_is_refused() {
    let body = r#"
from cs16 import PlayerData, Shop

def refused(call, why):
    try:
        call()
        note("done")
    except ValueError as e:
        note("ok" if why in str(e) else str(e))

data = PlayerData(name="x")
shop = Shop()

@shop.item("A", 1)
def a(player): pass

@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    refused(lambda: Shop(), "belongs to the plugin `refused`")
    refused(lambda: Shop(command="a b"), "one word")
    refused(lambda: Shop(command="/x", currency=(data, "name")), "must be a whole number")
    refused(lambda: Shop(command="/x", currency=(data, "gold")), "gold")
    refused(lambda: Shop(command="/x", currency=5), "the data and the name")
    refused(lambda: shop.item("B", -1, a), "a price from 0")
    refused(lambda: shop.item("A", 1, a), "an item `A` already")
    refused(lambda: shop.item("B", 1, a, per_round=-1), "0 or more")
    refused(lambda: shop.buy(p, "B"), "no item `B`")
    refused(lambda: shop.show(20), "a player who is in the game")
"#;
    let source = plugin("refused", body).replace("\"messages\"", "\"messages\", \"menus\"");
    let mut b = bench::Bench::with_host(bench::host_with(&[("refused", &source)]));
    b.add_bots(1);
    b.run(2.5);
    let told = b.stored("refused", "said").unwrap();
    assert_eq!(told.trim_end(), ["ok"; 10].join(" "));
}

/// `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_have_shops() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities", "messages", "menus""#;
        let host = host_with_wasm(id, permissions, wasm);
        let mut b = Bench::with_host(host, &[], ServerAssets::default());
        let who = b.join("Tester", 1, false);
        b.expect(who, "say /classes", "menu", "Classes \\w");
        b.expect(who, "menuselect 1", "chat", "You bought: Free");
        b.expect(who, "say /classes", "menu", "Reason \\y0 points");
        b.expect(who, "menuselect 2", "chat", "not today");
        b.finish();
    }
}
