//! Functions of other plugins, entities that go with their plugin, and what is where in the map.

mod bench;
#[path = "../../cs-mod-host/tests/place_truth/mod.rs"]
mod place_truth;

use bench::{Bench, host_with, plugin};
use place_truth::{server_map, yard};

const SHOP: &str = r#"
@mod.export_fn("shop.price")
def price(count, what):
    return count * (300 if what == "flash" else 1)
"#;

const USER: &str = r#"
from cs16 import Player, Plugin
shop = Plugin("shop")

def why(what):
    try:
        return str(what())
    except (AttributeError, TypeError) as e:
        return str(e).replace(" ", "_")

@mod.timer(1.5, repeat=False)
def ask():
    note(why(lambda: shop.price(2, "flash")))
    note(why(lambda: shop.price(Player(6), "")))
    note(why(lambda: shop.rent(1)))
    note(why(lambda: shop.price(count=1)))
    note(why(lambda: Plugin("bank").money(1)))
"#;

#[test]
fn a_plugin_calls_the_functions_of_another_one_by_name() {
    let rpc = |id: &str, body: &str| plugin(id, body).replace("\"timers\"", "\"timers\", \"rpc\"");
    let (shop, user) = (rpc("shop", SHOP), rpc("user", USER));
    let mut b = Bench::with_host(host_with(&[("shop", &shop), ("user", &user)]));
    b.run(1.5);
    assert!(b.active("user"));
    let said = b.stored("user", "said").unwrap();
    assert_eq!(
        said,
        "600 7 \
         no_plugin_has_the_function_shop.rent() \
         shop.price()_takes_its_arguments_in_their_order,_without_names \
         no_plugin_has_the_function_bank.money() "
    );
}

#[test]
fn a_tied_entity_goes_with_its_plugin() {
    let made = plugin(
        "maker",
        r#"
@mod.timer(2.0, repeat=False)
def make():
    for name in ("tied", "free"):
        e = mod.create_entity("info_target")
        e.targetname = name
        if name == "tied":
            e.tie()
"#,
    );
    for again in [false, true] {
        let mut b = Bench::with_host(host_with(&[("maker", &made)]));
        b.run(1.5);
        let there = |b: &Bench, name: &str| {
            let mut all = b.server.edicts().iter_live();
            all.any(|(_, e)| e.vars.targetname == name)
        };
        assert!(there(&b, "tied") && there(&b, "free"));
        let host = &mut b.server.game_mut().host;
        if again {
            host.load_python_source("maker", "maker.py", &plugin("maker", ""), None)
                .unwrap();
        } else {
            host.unload_mod("maker");
        }
        b.run(0.1);
        assert!(!there(&b, "tied"), "again: {again}");
        assert!(there(&b, "free"), "again: {again}");
    }
}

#[test]
fn timers_go_on_after_a_change_of_the_map() {
    let clock = plugin(
        "clock",
        "@mod.timer(0.5)\ndef tick():\n    note(\"tick\")\n",
    );
    let mut b = Bench::with_host(host_with(&[("clock", &clock)]));
    let ticks = |b: &Bench| b.stored("clock", "said").unwrap().split(' ').count();
    b.run(4.0);
    let before = ticks(&b);
    // The clock of the new map starts at 1 again.
    b.change_map();
    b.run(1.2);
    assert!((before + 1..=before + 4).contains(&ticks(&b)));
}

#[test]
fn a_plugin_asks_what_is_in_many_places() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def ask():
    spawn = mod.entities("info_player_start")[0].origin
    x, y, z = spawn
    note(f"{mod.contents_at([spawn, (x, y, -30.0)])} {mod.contents_at([])}")
"#;
    let ask = plugin("ask", body);
    let mut b = Bench::with_host(host_with(&[("ask", &ask)]));
    b.server.change_map(server_map("yard", yard()));
    b.run(1.5);
    assert_eq!(b.stored("ask", "said").unwrap(), "[-1, -2] [] ");
}
