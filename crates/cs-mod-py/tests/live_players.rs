//! What plugins read about a player, and the few things they set on one.

mod bench;
mod plain;

use bench::wasm::{host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin, said};
use cs_clientcore::{Connection, ConnectionConfig, ViewAngleUpdate};
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use cs_proto48::crypto::md5_hex;
use cs_transport::{LoopbackHub, PeerAddr};

const STATE: &str = r#"
from cs16 import Player

@mod.timer(2.0, repeat=False)
def look():
    a, b = Player(0), Player(1)
    note(f"{a.userid > 0} {a.authorized} {a.connecting} {a.time_connected > 0.3} {a.time_in_game > 0.3} {a.is_hltv}")
    note(f"{a.godmode} {a.noclip} {a.footsteps} {round(a.gravity, 2)} {a.maxspeed > 0}")
    a.set_godmode(True)
    a.set_noclip(True)
    a.gravity = 0.5
    a.footsteps = False
    a.maxspeed = 320.0
    note(f"{a.godmode} {a.noclip} {a.footsteps} {round(a.gravity, 2)} {a.maxspeed}")
    a.set_rendering(3, (10, 20, 30), 5, 40)
    note(str(a.rendering).replace(" ", ""))
    note(f"{len(a.model) > 0} {a.submodel} {a.has_primary} {a.has_shield} {a.zoom} {a.fov}")
    a.give_item("weapon_ak47")
    note(str(a.has_primary))
    a.vip = True
    a.has_bomb = True
    a.team_killer = True
    a.hostage_kills = 3
    a.last_activity = 2.5
    a.submodel = 1
    note(f"{a.vip} {a.has_bomb} {a.team_killer} {a.hostage_kills} {a.last_activity} {a.submodel}")
    note(f"{a.in_buyzone in (True, False)} {a.can_plant} {a.zones >= 0}")
    a.set_info("py_key", "a_word")
    note(f"{a.info('py_key')} {a.info('name') == a.name}")
    a.set_hears(b, False)
    note(str(a.hears(b)))
    a.set_hears(b)
    note(str(a.hears(b)))
    note(str(a.last_attacker[0]))
    b.damage(5, attacker=a)

@mod.timer(2.4, repeat=False)
def hurt():
    who, weapon, place = Player(1).last_attacker
    note(f"{who.slot} {weapon >= 0} {place >= 0}")
"#;

#[test]
fn a_player_tells_what_it_is() {
    let seen = said(&[("state", STATE)], 2, 2.0);
    assert_eq!(
        seen[0],
        "True True False True True False \
         False False True 1.0 True \
         True True False 0.5 320.0 \
         (3,(10,20,30),5,40) \
         True 0 False False 0 90 True \
         True True True 3 2.5 1 \
         True False True \
         a_word True \
         False \
         True \
         None \
         0 True True"
    );
}

const AIM: &str = r#"
from cs16 import Player
import math

@mod.timer(2.0, repeat=False)
def look():
    a, b = Player(0), Player(1)
    view = a.entity.v_angle
    pitch, yaw = math.radians(view[0]), math.radians(view[1])
    ahead = (math.cos(pitch) * math.cos(yaw), math.cos(pitch) * math.sin(yaw), -math.sin(pitch))
    eyes = [a.origin[i] + a.entity.view_ofs[i] for i in range(3)]
    b.set_origin((eyes[0] + ahead[0] * 100, eyes[1] + ahead[1] * 100, eyes[2] + ahead[2] * 100))
    hit, group, far = a.aiming_at()
    # A player is a Player, and nothing is None.
    note(f"{hit == b} {isinstance(hit, Player)} {group >= 0} {60 < far < 100}")
    note(str(a.aiming_at(distance=10)[0]))
"#;

#[test]
fn a_player_aims_at_somebody() {
    let seen = said(&[("aim", AIM)], 2, 1.5);
    assert_eq!(seen[0], "True True True True None");
}

const POOR: &str = r#"
from cs16 import Player

def refused(what):
    try:
        what()
        note("done")
    except PermissionError as why:
        note(str(why).split("'")[1])
    except ValueError as why:
        note("refused")

@mod.timer(2.0, repeat=False)
def pry():
    a = Player(0)
    refused(lambda: a.info("_pw"))
    refused(lambda: a.set_info("_pw", "x"))
    refused(lambda: a.set_info("*sid", "x"))
    refused(lambda: a.set_info("k", "a\\b"))
    refused(lambda: a.set_flags("abc"))
    refused(lambda: a.info("password"))
    try:
        Player(7).godmode
    except ValueError as why:
        note(str(why).replace(" ", "_"))
"#;

#[test]
fn what_a_plugin_may_not_do_with_a_player() {
    let seen = said(&[("poor", POOR)], 1, 1.5);
    assert_eq!(
        seen[0],
        "admins admins refused refused admins admins player.godmode:_Player_8_is_not_connected"
    );
}

const ADMINS: &str = r#"
from cs16 import mod, Player

@mod.info(id="admins", version="1.0.0", permissions=["timers", "storage", "admins"])
def _meta():
    pass

@mod.timer(2.0, repeat=False)
def look():
    a = Player(0)
    a.set_flags("abc")
    first = a.admin_flags
    a.add_flags("d")
    a.remove_flags("a")
    mod.storage.set("said", f"{first} {a.admin_flags} {a.info('_pw') == ''}")
"#;

#[test]
fn a_plugin_with_the_permission_sets_admin_flags() {
    let mut b = Bench::with_host(host_with(&[("admins", ADMINS)]));
    b.add_bots(1);
    b.run(1.5);
    let said = b.stored("admins", "said");
    assert_eq!(said.as_deref(), Some("7 14 True"));
}

const ADDRESS: &str = r#"
from cs16 import mod, Player, HookId

@mod.info(id="door", version="1.0.0", permissions=["timers", "storage"])
def _meta():
    pass

@mod.hook("client_connect", phase="pre")
def coming(e):
    p = Player(e.slot)
    mod.storage.set("said", f"{e.address} {p.ip} {p.connecting} {p.authorized}")
"#;

const HELD: &str = r#"
from cs16 import mod, Player

@mod.info(id="strip", version="1.0.0", permissions=["timers", "storage", "admins"])
def _meta():
    pass

@mod.timer(3.0, repeat=False)
def look():
    a = Player(0)
    a.set_flags("")
    mod.storage.set("said", str(a.admin_flags))

"#;

#[test]
fn amx_mod_x_plugins_see_flags_taken_away() {
    let mut host = host_with(&[("strip", HELD)]);
    let amxx = include_bytes!("fixtures/user_flags.amxx");
    host.load_amxx_plugin("user_flags.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host);
    b.add_bots(1);
    b.run(3.5);
    // `abc` beside `z`, which whoever is no admin has; then nothing.
    assert_eq!(b.server.cvar_str("amx_seen"), "33554439 0");
}

#[test]
fn the_address_is_known_when_a_client_connects() {
    let mut b = Bench::with_host(host_with(&[("door", ADDRESS)]));
    let mut hub = LoopbackHub::new();
    let ep = hub.connect();
    let mut client = Connection::new(
        ep,
        PeerAddr::Loopback(0),
        ConnectionConfig::new("Guest", 76_561_197_960_265_730, &md5_hex(b"door")),
    );
    client.connect();
    for step in 1..200 {
        let now = f64::from(step) * 0.01;
        client.pump(now);
        b.server.frame(&mut hub, now);
    }
    let said = b.stored("door", "said");
    assert_eq!(said.as_deref(), Some("127.0.0.1:0 127.0.0.1:0 True False"));
}

const TURN: &str = r#"
@mod.console_command("turn")
def turn(p, args):
    p.set_angles((80, -41, 0))
"#;

#[test]
fn a_client_is_sent_the_view_a_plugin_sets() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("turn", "turn.py", &plugin("turn", TURN), None)
        .unwrap();
    let mut b = plain::Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.run(1.0);
    let core = |b: &mut plain::Bench| b.players[who].probe.core_mut().take_view_angle_updates();
    core(&mut b);
    b.send(who, "turn");
    // The whole pitch goes out in `svc_setangle`; only the model leans a third of it.
    let sent = core(&mut b);
    let [ViewAngleUpdate::Set(view)] = sent[..] else {
        panic!("{sent:?}");
    };
    let yaw = view.y.rem_euclid(360.0);
    assert!((view.x - 80.0).abs() < 0.01, "{view}");
    assert!((yaw - 319.0).abs() < 0.01, "{view}");
    b.finish();
}

const TURN_BOT: &str = r#"
from cs16 import Player

def look():
    e = Player(0).entity
    note(f"{round(e.v_angle[0])} {round(e.v_angle[1])} {round(e.angles[0])}")

@mod.timer(2.0, repeat=False)
def turn():
    p = Player(0)
    yaw = (p.entity.v_angle[1] + 180) % 360
    p.set_angles((30, yaw, 0))
    note(str(round(yaw)))
    look()

@mod.timer(2.03, repeat=False)
def later():
    look()
"#;

#[test]
fn a_bot_looks_where_a_plugin_turns_it() {
    let seen = said(&[("turn", TURN_BOT)], 1, 1.6);
    let seen: Vec<f32> = seen[0].split(' ').map(|n| n.parse().unwrap()).collect();
    let [yaw, now @ .., _, _, _] = &seen[..] else {
        panic!("{seen:?}");
    };
    assert_eq!(now, [30.0, *yaw, -10.0], "{seen:?}");
    // It goes on from there with its own turn.
    let [pitch, late_yaw, lean] = seen[4..] else {
        panic!("{seen:?}");
    };
    let turned = (late_yaw - yaw + 180.0).rem_euclid(360.0) - 180.0;
    assert!(turned.abs() < 60.0, "{seen:?}");
    assert!((lean + pitch / 3.0).abs() <= 1.0, "{seen:?}");
}

#[test]
fn a_rust_plugin_reads_the_same() {
    let mut b = Bench::with_host(host_with_wasm(
        "live_b_rs",
        r#""entities", "timers", "storage""#,
        rust_plugin("live_b_rs"),
    ));
    b.add_bots(1);
    b.run(1.5);
    assert!(b.active("live_b_rs"));
    let said = b.stored("live_b_rs", "players");
    assert_eq!(said.as_deref(), Some("true true 1 true 0.5 true word true"));
}

const ROSTER: &str = r#"
from cs16 import mod, Player

@mod.info(id="roster", version="1.0.0", permissions=["timers", "storage", "admins", "entities"])
def _meta():
    pass

def why(call):
    try:
        call()
    except Exception as e:
        return str(e).replace(" ", "_")

@mod.timer(2.0, repeat=False)
def look():
    a = Player(0)
    a.give_item("weapon_awp")
    a.zoom = 2
    first = f"{a.zoom} {a.fov}"
    a.set_zoom(3, keep=True)
    near = f"{a.zoom} {a.fov}"
    a.set_zoom(0)
    wrong = why(lambda: a.set_zoom(9))
    mod.add_admin("Somebody", "abc")
    mod.add_admin("Somebody", "d")
    bad = why(lambda: mod.add_admin("", "a"))
    worse = why(lambda: mod.add_admin("x", "A1"))
    mod.storage.set("said", f"{first} {near} {a.zoom} {a.fov} {wrong} {bad} {worse}")
"#;

#[test]
fn a_plugin_sets_the_zoom_and_adds_admins() {
    let mut b = Bench::with_host(host_with(&[("roster", ROSTER)]));
    b.add_bots(1);
    b.run(1.5);
    let said = b.stored("roster", "said").unwrap_or_default();
    assert!(
        said.starts_with("2 40 3 10 0 90 player.set_zoom:_Invalid_zoom_type_9 "),
        "{said}"
    );
    assert!(
        said.contains("admin_add") || said.contains("add_admin"),
        "{said}"
    );
    let services = b.server.game().host.services();
    let admins = services.lock();
    let listed: Vec<_> = admins.admins.entries().iter().collect();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].auth, "Somebody");
    assert_eq!(listed[0].access_flags.bits(), 1 << 3);
}
