//! Orders for bots from plugins. How the bots carry them out is tested in cs-game.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, said};

/// Nobody dies while the plugin looks at them.
const PEACE: &str = r#"
@mod.hook("server_activate", phase="post")
def peace(ev):
    mod.set_cvar("bot_zombie", "1")
"#;

const ORDERS: &str = r#"
@mod.timer(4.0, repeat=False)
def order():
    a, b = mod.players()
    foe = b if a.team != b.team else None
    note(str(a.bot_task in ("idle", "hunt", "move", "fight", "search", "ambush", "guard")))
    x, y, z = a.origin
    note(f"{a.bot_go((x + 300, y, z))} {a.bot_task}")
    note(f"{a.bot_hold()} {a.bot_task}")
    note(f"{a.bot_hold((x, y, z))} {a.bot_task}")
    note(f"{a.bot_attack(foe)} {a.bot_task}")
    note(f"{a.bot_follow(leader=b)} {a.bot_task}")
    note(f"{a.bot_free()} {a.bot_free()} {a.bot_task in ('follow', 'hold')}")
"#;

#[test]
fn a_plugin_orders_a_bot_about() {
    let words = said(&[("orders", &format!("{PEACE}{ORDERS}"))], 2, 5.0);
    assert_eq!(
        words[0],
        "True True go True hold True hold True attack True follow True False False"
    );
}

/// The example of the modding guide, asked for by a timer instead of a player's chat.
#[test]
fn the_example_of_the_guide_works() {
    let guide = include_str!("../../../docs/MODDING.md").replace("\r\n", "\n");
    let from = guide.find("@mod.chat_command(\"/guard\")").unwrap();
    let example = &guide[from..from + guide[from..].find("```").unwrap()];
    let body = format!(
        r#"
{PEACE}
{example}
@mod.timer(4.0, repeat=False)
def ask():
    first = mod.players()[0]
    guard(first, "")
    note(" ".join(str(p.bot_task == "follow") for p in mod.players() if p.team == first.team))
"#
    );
    assert_eq!(said(&[("guide", &body)], 4, 5.0)[0], "False True");
}

const REFUSED: &str = r#"
def refused(what, why):
    try:
        note(f"did_{what()}")
    except ValueError as error:
        note("ok" if why in str(error) else str(error))

@mod.timer(4.0, repeat=False)
def wrong():
    a, b = mod.players()
    refused(lambda: a.bot_go((9000, 0, 0)), "`bot_go`: this place is outside of the map")
    refused(lambda: a.bot_go("there"), "three numbers")
    refused(lambda: a.bot_go(None), "three numbers")
    refused(lambda: a.bot_attack(a), "`bot_attack`: a bot cannot attack or follow itself")
    refused(lambda: a.bot_follow(mod.entity(0)), "`bot_follow`: the entity 0 is not a player")
    refused(lambda: a.bot_buy("a car"), "`bot_buy`: there is nothing of this name")
    refused(lambda: a.bot_buy("menuselect"), "`bot_buy`: there is nothing of this name")
    a.slay()
    note(f"{a.bot_hold()} {a.bot_task}")
"#;

#[test]
fn an_order_without_sense_says_why() {
    let words = said(&[("wrong", &format!("{PEACE}{REFUSED}"))], 2, 5.0);
    assert_eq!(words[0], "ok ok ok ok ok ok ok False dead");
}

const BUYING: &str = r#"
bought = []

@mod.timer(0.1)
def buy():
    a = ([p for p in mod.players() if p.alive] + [None])[0]
    if a is None or bought:
        return
    bought.append(1)
    a.money = 5000
    paid = a.bot_buy("AWP")
    note(f"{paid} {a.money} {a.bot_buy('awp')} {a.money}")

@mod.timer(6.0, repeat=False)
def later():
    note(str(mod.players()[0].money))
"#;

#[test]
fn a_plugin_buys_for_a_bot_and_the_bot_keeps_to_it() {
    let words = said(&[("buying", BUYING)], 1, 7.0);
    assert_eq!(words[0], "True 250 False 250 250");
}

const NO_PERMISSION: &str = r#"
from cs16 import mod
@mod.info(id="poor", version="1.0.0", permissions=["timers", "storage"])
def _meta():
    pass
@mod.timer(2.0, repeat=False)
def order():
    p = mod.players()[0]
    for call in (lambda: p.bot_go((0, 0, 0)), lambda: p.bot_hold(), lambda: p.bot_attack(p),
                 lambda: p.bot_follow(p), lambda: p.bot_free(), lambda: p.bot_buy("ak47"),
                 lambda: p.bot_task):
        try:
            call()
        except PermissionError as why:
            mod.storage.set("said", mod.storage.get("said", "") + str(why).split("'")[1] + " ")
"#;

#[test]
fn orders_need_their_permission() {
    let mut b = Bench::new(&[("poor", NO_PERMISSION)]);
    b.add_bots(1);
    b.run(3.0);
    assert_eq!(b.stored("poor", "said"), Some("entities ".repeat(7)));
}

const ALL: &str = r#""entities", "timers", "storage""#;
/// `bots_rs` and `bots_go` do the same.
const SCENARIO: &str = "true go true hold true hold true attack true follow true false \
                        `bot_buy`: there is nothing of this name to buy: use the names of the buy commands";

fn plays(id: &str, wasm: Vec<u8>) -> String {
    let mut b = Bench::with_host(host_with_wasm(id, ALL, wasm));
    let _ = b.server.console_command("bot_zombie 1");
    b.add_bots(2);
    b.run(5.0);
    assert!(b.active(id));
    b.stored(id, "said").unwrap()
}

#[test]
fn a_rust_plugin_can_do_the_same() {
    assert_eq!(plays("bots_rs", rust_plugin("bots_rs")), SCENARIO);
}

#[test]
fn a_go_plugin_can_do_the_same() {
    assert_eq!(plays("bots_go", go_plugin("bots_go")), SCENARIO);
}
