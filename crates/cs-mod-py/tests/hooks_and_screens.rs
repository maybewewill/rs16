//! What several plugins make of one event, and what the original client gets of long texts, menus
//! and shakes.

mod bench;
mod plain;

use bench::{host_with, logged, plugin, said, walls};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

/// A server with the original client in the terrorists.
fn server(id: &str, body: &str) -> (Bench, usize) {
    let source = plugin(id, body).replace("\"files\"", "\"files\", \"menus\"");
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source(id, &format!("{id}.py"), &source, None)
        .unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Tester", 1, false);
    b.run(0.5);
    (b, who)
}

fn stored(b: &Bench, id: &str) -> String {
    let host = &b.server.game().host;
    let all = host.stored(id).unwrap();
    all.get("said").cloned().unwrap_or_default()
}

const FIRST: &str = r#"
@mod.hook("player_take_damage", 0, priority=-1)
def more(ev):
    ev.damage = ev.damage * 2
    note(ev.damage)
    return HookAction.HANDLED

@mod.timer(2.0, repeat=False)
def hit():
    victim = mod.players()[0]
    victim.set_armor(0)
    victim.damage(10)

@mod.timer(2.2, repeat=False)
def look():
    note(mod.players()[0].health)
"#;

const SECOND: &str = r#"
@mod.hook("player_take_damage", 0, priority=0)
def more(ev):
    note(ev.damage)
    ev.damage = ev.damage + 5

@mod.hook("player_take_damage", 1)
def after(ev):
    note(ev.damage)
"#;

/// As in AMX Mod X the later plugin sees what the one before has made of it.
#[test]
fn a_changed_damage_goes_on_to_the_next_plugin() {
    let said = said(&[("first", FIRST), ("second", SECOND)], 1, 2.5);
    assert_eq!(said[0], "20.0 75.0");
    assert_eq!(said[1], "20.0 25.0");
}

const LOUD: &str = r#"
@mod.hook("player_say", "pre", priority=-1)
def loud(ev):
    ev.message = ev.message.upper()
    return HookAction.HANDLED

@mod.hook("player_say", "post")
def after(ev):
    note(ev.message)
"#;
const POLITE: &str = r#"
@mod.hook("player_say", "pre")
def polite(ev):
    note(ev.message)
    ev.message = ev.message + ", PLEASE"
"#;

#[test]
fn a_changed_message_goes_on_to_the_next_plugin_and_to_the_players() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    for (id, body) in [("loud", LOUD), ("polite", POLITE)] {
        host.load_python_source(id, &format!("{id}.py"), &plugin(id, body), None)
            .unwrap();
    }
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Tester", 1, false);
    b.expect(who, "say go long", "chat", "GO LONG, PLEASE");
    assert_eq!(stored(&b, "polite"), "GO LONG ");
    assert_eq!(stored(&b, "loud"), "GO LONG, PLEASE ");
    b.finish();
}

const STUCK: &str = r#"
def refuses(ev, name, value, why):
    try:
        setattr(ev, name, value)
    except AttributeError as error:
        if why not in str(error):
            note(error)
    else:
        note("taken:", name)

@mod.hook("player_take_damage", 0)
def hurt(ev):
    refuses(ev, "health", 7, "cannot be changed")
    refuses(ev, "hitgroup", 1, "player_trace_attack")
    refuses(ev, "nonsense", 1, "cannot be changed")
    note("pre")

@mod.hook("player_take_damage", 1)
def after(ev):
    refuses(ev, "damage", 1, "\"pre\" only")
    note("post")

@mod.timer(2.0, repeat=False)
def hit():
    mod.players()[0].damage(10)
"#;

#[test]
fn a_field_that_cannot_be_changed_says_so() {
    let body = STUCK;
    assert_eq!(said(&[("stuck", body)], 1, 2.5)[0], "pre post");
}

/// Every hit becomes one of the head, which hurts four times as much.
const HEADS: &str = r#"
@mod.hook("player_trace_attack", 0)
def aim(ev):
    ev.hitgroup = 1
    ev.damage = 5.0

@mod.hook("player_take_damage", 0)
def hurt(ev):
    if ev.damage_bits & 2 and "said" not in mod.storage:
        note(ev.hitgroup, ev.damage)
"#;

#[test]
fn the_hit_group_is_changed_where_it_still_counts() {
    let source = plugin("heads", HEADS);
    let mut b = bench::Bench::on_map(host_with(&[("heads", &source)]), walls());
    b.add_bots(6);
    b.run(20.0);
    assert!(b.active("heads"));
    assert_eq!(b.stored("heads", "said").as_deref(), Some("1 20.0 "));
}

const UNKNOWN: &str = r#"
seen = {}

def look(ev, name):
    value = getattr(ev, name)
    phase = ("pre", "post")[ev.phase]
    key = f"{phase}:{name}" + ("" if (phase == "pre") == (value is None) else f"={value}")
    if key not in seen:
        seen[key] = True
        note(key)

for phase in ("pre", "post"):
    @mod.hook("update_client_data", phase)
    def view(ev):
        look(ev, "fov")
        look(ev, "viewmodel")
    @mod.hook("get_weapon_data", phase)
    def weapons(ev):
        look(ev, "has_data")
    @mod.hook("add_to_full_pack", phase)
    def packed(ev):
        look(ev, "included")
    @mod.hook("grenade_throw", phase)
    def thrown(ev):
        look(ev, "ent_index")

@mod.chat_command("/throw")
def throw(player, args):
    player.give_item("hegrenade")
"#;

#[test]
fn what_is_not_known_yet_is_none() {
    let (mut b, who) = server("unknown", UNKNOWN);
    b.send(who, "say /throw");
    b.send(who, "weapon_hegrenade");
    b.run(1.0);
    b.players[who].buttons = 1;
    b.run(0.5);
    b.players[who].buttons = 0;
    b.run(2.0);
    let said = stored(&b, "unknown");
    let mut said: Vec<&str> = said.split_whitespace().collect();
    said.sort_unstable();
    let names = ["ent_index", "fov", "has_data", "included", "viewmodel"];
    let both = ["post", "pre"].map(|phase| names.map(|name| format!("{phase}:{name}")));
    assert_eq!(said, both.concat());
    b.finish();
}

const WAITING: &str = r#"
from cs16 import Menu

def chosen(player, item, info):
    note("chosen", item)

menu = Menu("Choose", chosen)
menu.add_item("One", "1").add_text(label="a line").add_item("Two", "2")

@mod.chat_command("/menu")
def show(player, args):
    menu.show(player, time=int(args))

@mod.chat_command("/away")
def away(player, args):
    menu.destroy()
"#;

/// The time of a menu ends on the server, too: a late key does nothing.
#[test]
fn a_menu_whose_time_is_over_takes_no_key() {
    let (mut b, who) = server("waiting", WAITING);
    b.expect(who, "say /menu 5", "menu", "a line");
    b.send(who, "menuselect 2");
    assert_eq!(stored(&b, "waiting"), "chosen 1 ");
    b.expect(who, "say /menu 1", "menu", "Choose");
    b.run(1.5);
    b.send(who, "menuselect 1");
    assert_eq!(stored(&b, "waiting"), "chosen 1 chosen -3 ");
    b.finish();
}

/// However often it is shown, the server keeps one menu of the object, and none after `destroy`.
#[test]
fn a_menu_object_frees_its_old_menus() {
    let (mut b, who) = server("waiting", WAITING);
    let kept = |b: &Bench| {
        let services = b.server.game().host.services();
        let services = services.lock();
        (1..200)
            .filter(|id| services.menus.menu(*id).is_some())
            .count()
    };
    let before = kept(&b);
    for _ in 0..20 {
        b.send(who, "say /menu 0");
        assert_eq!(kept(&b), before + 1);
    }
    b.send(who, "say /away");
    assert_eq!(kept(&b), before);
    b.send(who, "menuselect 1");
    assert!(!stored(&b, "waiting").contains("chosen 0"));
    b.finish();
}

const LONG: &str = r#"
from cs16 import Menu

def chosen(player, item, info):
    note(item)

menu = Menu("Long", chosen)
for n in range(9):
    menu.add_item(f"{n} " + "ж" * 60)

@mod.chat_command("/long")
def show(player, args):
    menu.show(player)

@mod.chat_command("/dhud")
def dhud(player, args):
    player.dhud("ж" * 100)

@mod.chat_command("/motd")
def motd(player, args):
    player.show_motd("Rules", "ж" * 2000)

@mod.chat_command("/hud")
def hud(player, args):
    player.hud("ж" * 400)

@mod.chat_command("/shake")
def shake(player, args):
    player.screen_shake(amplitude=5, duration=2, frequency=3)
"#;

#[test]
fn long_texts_are_broken_or_cut_for_the_original_client() {
    let ((mut b, who), _) = logged(|| server("long", LONG));
    // 9 items of 120 bytes: some on each page, and all of them there in their order.
    b.expect(who, "say /long", "menu", "0 ж");
    let first = seen(&b, who, "menu").concat();
    assert!(!first.contains("8 ж"), "{first}");
    let mut shown = 0;
    for _ in 0..9 {
        let page = seen(&b, who, "menu").concat();
        // The line of the test has the keys and a name before it.
        assert!(page.len() < 600, "{} bytes", page.len());
        while page.contains(&format!("{shown} ж")) {
            shown += 1;
        }
        if shown == 9 {
            break;
        }
        b.players[who].seen.clear();
        b.send(who, "menuselect 9");
    }
    assert_eq!(shown, 9);
    let page = seen(&b, who, "menu").concat();
    let first = (0..9).find(|n| page.contains(&format!("{n} ж")));
    b.send(who, "menuselect 1");
    let last = stored(&b, "long");
    assert_eq!(last.trim().parse().ok(), first, "{last}");
    for (command, kind, most) in [
        ("/dhud", "dhud", 127),
        ("/hud", "hud", 511),
        ("/motd", "motd", 1535),
    ] {
        let (_, lines) = logged(|| b.expect(who, &format!("say {command}"), kind, "ж"));
        let letters = seen(&b, who, kind).concat().matches('ж').count();
        assert!(
            letters * 2 <= most && letters * 2 > most - 80,
            "{kind}: {letters}"
        );
        let warned = lines.iter().filter(|l| l.contains("[long]")).count();
        assert_eq!(warned, 1, "{kind}: {lines:#?}");
    }
    b.finish();
}

/// `UTIL_ScreenShake`: `FixedUnsigned16` with 1 << 12 for strength and time and 1 << 8 for the
/// frequency.
#[test]
fn a_shake_has_the_numbers_of_the_original() {
    let (mut b, who) = server("long", LONG);
    b.players[who].all = Some(Vec::new());
    b.send(who, "say /shake");
    let all = b.players[who].all.take().unwrap();
    let shake = all.iter().find(|l| l.contains("ScreenShake")).unwrap();
    for number in ["amplitude: 20480", "duration: 8192", "frequency: 768"] {
        assert!(shake.contains(number), "{shake}");
    }
}

const ROUND: &str = r#"
from cs16 import GameMode

mode = GameMode("Tag", countdown=1)
mode.side("It", first=1)
mode.side("Runner")

@mode.on_begin
def begins():
    note("begins", len(mode.players()))

@mod.chat_command("/start")
def start(player, args):
    mode.start()
    note("started", mode.running())
"#;

/// With one team the game itself waits. The mode says so and begins when the other team has
/// somebody.
#[test]
fn a_mode_waits_for_the_second_team() {
    let ((mut b, who), _) = logged(|| server("round", ROUND));
    let (_, lines) = logged(|| {
        b.send(who, "say /start");
        b.run(5.0);
    });
    assert_eq!(stored(&b, "round"), "started True ");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Tag") && l.contains("both teams")),
        "{lines:#?}"
    );
    b.join("Other", 2, false);
    b.run(8.0);
    assert_eq!(stored(&b, "round"), "started True begins 2 ");
    b.finish();
}

const BOMB: &str = r#"
@mod.hook("bomb_planted", 1)
def planted(ev):
    note(ev.player, ev.slot, ev.has_kit)

@mod.chat_command("/plant")
def plant(player, args):
    mod.server_exec("csmod_plant_c4 100 100 64 30")
"#;

/// A bomb that a plugin plants has no player who planted it.
#[test]
fn a_bomb_of_a_plugin_has_no_planter() {
    let (mut b, who) = server("bomb", BOMB);
    b.send(who, "say /plant");
    assert_eq!(stored(&b, "bomb"), "None -1 False ");
    b.finish();
}

/// Whether another player is sent: said before or after, with or without a word for the server.
#[test]
fn a_player_is_not_sent_whichever_way_a_plugin_says_so() {
    let seen_by_the_first = |body: &str| {
        let (mut b, who) = server("hide", body);
        b.join("Other", 2, false);
        b.run(0.5);
        b.finish();
        b.players[who].probe.entities().contains_key(&2)
    };
    let hook = |phase: &str, end: &str| {
        seen_by_the_first(&format!(
            "@mod.hook(\"add_to_full_pack\", \"{phase}\", only=\"player\")\ndef hide(ev):\n    \
             if ev.viewer != ev.ent_index:\n        ev.included = False\n    {end}\n"
        ))
    };
    assert!(seen_by_the_first("def nothing():\n    pass\n"));
    assert!(!hook("pre", "pass"));
    assert!(!hook("pre", "return HookAction.HANDLED"));
    assert!(!hook("post", "pass"));
    assert!(!hook("post", "return HookAction.HANDLED"));
}

/// The answer goes to who typed it and the hooks after it still run, but the game does not do the
/// command: that is HANDLED for a command.
#[test]
fn a_text_that_a_hook_returns_answers_a_command() {
    let body = r#"
@mod.hook("client_command", 0, priority=-1)
def answer(ev):
    if ev.command == "say" and ev.arg1 == "hello":
        return "that was heard"

@mod.hook("client_command", 0, priority=1)
def next_one(ev):
    if ev.command == "say" and ev.arg1 == "hello":
        note("next")
"#;
    let (mut b, who) = server("answers", body);
    b.send(who, "say hello");
    let last = seen(&b, who, "console").pop();
    assert_eq!(last, Some("console: that was heard"));
    assert_eq!(seen(&b, who, "chat"), [""; 0]);
    assert_eq!(stored(&b, "answers").trim(), "next");
    b.expect(who, "say goodbye", "chat", "goodbye");
    b.finish();
}
