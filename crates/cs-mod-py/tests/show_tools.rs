//! `mods/show/portals` and `mods/show/gravity_gun.py` in the hands of a player.

mod bench;
#[path = "../../cs-mod-host/tests/place_truth/mod.rs"]
mod place_truth;

use std::path::Path;

use bench::hand::{ATTACK, ATTACK2, FORWARD, Hand};
use bench::wasm::module;
use bench::{Bench, host_with, logged, plugin};
use cs_engine::{EntVars, ServerFileProvider};
use cs_mod_api::AdminFlags;
use cs_mod_host::{ServerModHost, load_package_dir};
use cs_proto48::messages::SvcMessage;
use glam::Vec3;
use place_truth::{server_map, yard};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../mods/show/");

struct Files;

impl ServerFileProvider for Files {
    fn read_file(&self, path: &str) -> Option<Vec<u8>> {
        let own = ["physics", "portals"].map(|p| format!("{DIR}{p}/assets/{path}"));
        let own = own.iter().find_map(|file| std::fs::read(file).ok());
        // What a client has of its own.
        let has = [
            "models/v_gauss.mdl",
            "models/v_egon.mdl",
            "sprites/xbeam1.spr",
        ];
        own.or_else(|| has.contains(&path).then(Vec::new))
    }
}

fn host() -> ServerModHost {
    let mut host = host_with(&[]);
    let dir = Path::new(DIR).join("physics");
    let mut package = load_package_dir(&dir).unwrap();
    package.server_wasm = Some(module(&dir, "physics", "release"));
    host.load_package(package).unwrap();
    let portals = load_package_dir(&Path::new(DIR).join("portals")).unwrap();
    host.load_package(portals).unwrap();
    host.load_python_file(&Path::new(DIR).join("gravity_gun.py"))
        .unwrap();
    host
}

/// A server with a player on it who may use the tools, and a plugin that does what a test asks.
fn start(body: &str) -> (Bench, Hand) {
    let mut host = host();
    let source = plugin(
        "play",
        &format!("from cs16 import Plugin, Player\nphysics = Plugin(\"physics\")\n{body}"),
    );
    let source = source.replace("\"entities\",", "\"entities\", \"rpc\", \"weapons\",");
    host.load_python_source("play", "play.py", &source, None)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut b = Bench::with_host(host);
    b.server.set_file_provider(Box::new(Files));
    b.server.change_map(server_map("yard", yard()));
    let hand = Hand::join(&mut b);
    let services = b.server.game().host.services();
    let flags = AdminFlags::parse_str("l");
    services.lock().admins.set_slot_flags(hand.slot(), flags);
    (b, hand)
}

/// Runs, and no plugin may make a mistake.
fn sound<R>(run: impl FnOnce() -> R) -> R {
    let (result, lines) = logged(run);
    let wrong: Vec<_> = lines.iter().filter(|l| l.contains("Error")).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    result
}

fn of_class(b: &Bench, class: &str) -> Vec<EntVars> {
    let all = b.server.edicts().iter_live();
    let ours = all.filter(|(_, e)| e.vars.classname == class);
    ours.map(|(_, e)| e.vars.clone()).collect()
}

/// Puts the player somewhere.
fn place(b: &mut Bench, hand: &mut Hand, at: Vec3, view: Vec3) {
    assert!(b.server.set_client_origin(hand.slot(), at));
    hand.view = view;
    hand.run(b, 0.2);
}

/// Shoots both portals from one place: the blue one with the first view.
fn shoot_both(b: &mut Bench, hand: &mut Hand, from: Vec3, blue: Vec3, orange: Vec3) {
    place(b, hand, from, blue);
    hand.say(b, "/portal");
    hand.press(b, ATTACK);
    place(b, hand, from, orange);
    hand.press(b, ATTACK2);
    hand.say(b, "/portal");
}

/// The middle wall is at y = -16, the one in the west at x = -1400.
const NORTH: Vec3 = Vec3::new(0.0, 90.0, 0.0);
const WEST: Vec3 = Vec3::new(0.0, 180.0, 0.0);
const DOWN: Vec3 = Vec3::new(89.0, 90.0, 0.0);
const YARD: Vec3 = Vec3::new(-300.0, -400.0, 36.1);

#[test]
fn a_player_walks_into_one_wall_and_out_of_another() {
    sound(|| {
        let (mut b, mut hand) = start("");
        shoot_both(&mut b, &mut hand, YARD, NORTH, WEST);
        let portals = of_class(&b, "portal");
        assert_eq!(portals.len(), 2);
        // It fits on the wall: the floor is as far below as the ring is wide.
        assert!((portals[0].origin.y + 16.5).abs() < 0.2, "{:?}", portals[0]);
        assert!(portals[0].origin.z >= 40.0, "{:?}", portals[0]);
        place(&mut b, &mut hand, Vec3::new(-300.0, -200.0, 36.1), NORTH);
        hand.heard.clear();
        hand.keys = FORWARD;
        hand.run(&mut b, 1.0);
        let me = hand.vars(&b);
        assert!(me.origin.x < -1200.0 && me.origin.x > -1390.0, "{me:?}");
        assert!(me.velocity.x > 200.0, "out of the wall: {:?}", me.velocity);
        // Only the turn is sent, so that the mouse keeps what it did.
        let turned = |m: &&SvcMessage| matches!(m, SvcMessage::AddAngle(_));
        assert_eq!(hand.heard.iter().filter(turned).count(), 1);
        assert!(hand.view.y.rem_euclid(360.0) < 1.0, "{:?}", hand.view);
        let before = me.origin;
        hand.run(&mut b, 0.5);
        assert!(hand.vars(&b).origin.x > before.x + 100.0, "is stuck");
    });
}

#[test]
fn a_fall_into_the_floor_becomes_a_jump_out_of_the_wall() {
    sound(|| {
        let (mut b, mut hand) = start("");
        shoot_both(&mut b, &mut hand, YARD, DOWN, WEST);
        // It does not go through the other one itself.
        let blue = of_class(&b, "portal")[0].origin;
        assert!(blue.z < 1.0, "{blue}");
        place(&mut b, &mut hand, YARD + Vec3::Z * 500.0, DOWN);
        let health = hand.vars(&b).health;
        hand.run(&mut b, 1.05);
        let me = hand.vars(&b);
        assert!(me.origin.x < -1000.0, "{:?}", me.origin);
        assert!(me.velocity.x > 500.0, "{:?}", me.velocity);
        assert!(hand.view.x.abs() < 5.0, "looks ahead: {:?}", hand.view);
        assert_eq!(me.health, health);
    });
}

/// From every wall into the floor and back, with every turn of the view, nobody gets stuck.
#[test]
fn nobody_is_ever_stuck() {
    sound(|| {
        let (mut b, mut hand) = start("");
        let views = [
            NORTH,
            WEST,
            Vec3::ZERO,
            Vec3::Y * 270.0,
            Vec3::new(30.0, 45.0, 0.0),
            DOWN,
        ];
        let mut through = 0;
        for blue in views {
            for orange in views {
                if blue == orange {
                    continue;
                }
                // Without the portals of the last turn, which may be where the player shoots from.
                let _ = b.server.console_command("sv_restart 1");
                hand.run(&mut b, 2.5);
                shoot_both(&mut b, &mut hand, YARD, blue, orange);
                let Some(portal) = of_class(&b, "portal").first().cloned() else {
                    continue;
                };
                let [yaw, pitch] = [portal.angles.y, portal.angles.x].map(f32::to_radians);
                let out = Vec3::new(
                    yaw.cos() * pitch.cos(),
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                );
                let mut at = portal.origin + out * 120.0;
                at.z = at.z.max(36.1);
                place(
                    &mut b,
                    &mut hand,
                    at,
                    Vec3::new(0.0, portal.angles.y + 180.0, 0.0),
                );
                // They walk into a wall and fall into a floor.
                hand.keys = if out.z > 0.7 { 0 } else { FORWARD };
                let before = hand.view;
                hand.run(&mut b, 1.0);
                // From one wall to the one across they go on in the same direction, but far away.
                let went = (hand.vars(&b).origin - at).length();
                through += usize::from(hand.view != before || went > 300.0);
                hand.keys = FORWARD;
                // Wherever they are now, they can walk somewhere.
                let there = hand.vars(&b).origin;
                let far = (0..8).map(|n| {
                    place(&mut b, &mut hand, there, Vec3::Y * n as f32 * 45.0);
                    hand.run(&mut b, 0.4);
                    (hand.vars(&b).origin - there).length()
                });
                let far = far.fold(0.0, f32::max);
                hand.keys = 0;
                assert!(far > 40.0, "stuck at {there} from {blue} to {orange}");
            }
        }
        assert!(through >= 28, "only {through} went through");
    });
}

#[test]
fn bullets_grenades_and_crates_go_through() {
    sound(|| {
        let (mut b, mut hand) = start(
            r#"
@mod.hook("bullet", 0)
def shot(ev):
    note(f"{ev.start[0]:.0f},{ev.end[0]:.0f}")

@mod.chat_command("/throw")
def throw(player, args):
    e = mod.create_entity("info_target")
    e.classname = "grenade"
    e.movetype = 10
    e.origin = (-300.0, -200.0, 60.0)
    e.velocity = (0.0, 500.0, 50.0)
    body = physics.box((-300, -120, 30), 32)
    physics.push(body, (0, 600, 100))
"#,
        );
        shoot_both(&mut b, &mut hand, YARD, NORTH, WEST);
        place(&mut b, &mut hand, YARD, NORTH);
        hand.probe.send_stringcmd("weapon_glock18");
        hand.run(&mut b, 1.5);
        hand.press(&mut b, ATTACK);
        // It leaves the wall in the west and hits the one in the east.
        let said = b.stored("play", "said").unwrap_or_default();
        let hits: Vec<&str> = said.split_whitespace().collect();
        assert_eq!(hits.len(), 2, "{said}");
        assert!(
            hits[1].starts_with("-139") && hits[1].ends_with(",1400"),
            "{said}"
        );

        hand.say(&mut b, "/throw");
        for class in ["grenade", "physics_body"] {
            let all = of_class(&b, class);
            assert_eq!(all.len(), 1, "{class}");
            assert!(all[0].origin.x < -700.0, "{class}: {:?}", all[0].origin);
        }
    });
}

/// A crate over a portal in the floor comes out of the wall and stays in the map, however it is
/// turned. From another height it comes at another moment between two steps of the physics.
#[test]
fn a_crate_falls_into_the_floor_and_comes_out_of_the_wall() {
    sound(|| {
        let (mut b, mut hand) = start(
            r#"
@mod.chat_command("/drop")
def drop(player, args):
    physics.clear()
    x, y, z, turn = [int(word) for word in args.split()]
    physics.add("crate", (x, y, z), (0, turn, 0))
"#,
        );
        let floor = Vec3::new(30.0, 90.0, 0.0);
        shoot_both(&mut b, &mut hand, YARD, floor, WEST);
        let portals = of_class(&b, "portal");
        let hole = portals.iter().find(|p| p.origin.z < 10.0).unwrap().origin;
        for (z, turn) in [(17, 0), (17, 45), (22, 20), (28, 70), (35, 45), (43, 0)] {
            let (x, y) = (hole.x as i32, hole.y as i32);
            hand.say(&mut b, &format!("/drop {x} {y} {z} {turn}"));
            hand.run(&mut b, 0.8);
            let all = of_class(&b, "physics_body");
            assert_eq!(all.len(), 1, "it is lost, from {z}, turned by {turn}");
            let at = all[0].origin;
            assert!(
                at.x < -1000.0 && at.z > 10.0,
                "from {z}, turned by {turn}: {at}"
            );
        }
    });
}

#[test]
fn a_portal_needs_a_wall_that_is_large_and_does_not_move() {
    sound(|| {
        let (mut b, mut hand) = start("");
        place(&mut b, &mut hand, YARD, Vec3::new(-60.0, 90.0, 0.0));
        hand.say(&mut b, "/portal");
        let refused = |b: &mut Bench, hand: &mut Hand, why: &str| {
            hand.heard.clear();
            hand.press(b, ATTACK);
            let told = format!("{:?}", hand.heard);
            assert!(told.contains(why), "{why}");
            assert_eq!(of_class(b, "portal").len(), 0, "{why}");
        };
        refused(&mut b, &mut hand, "There is no wall");
        // The box in the middle of the bomb site is 72 wide and 64 high.
        place(&mut b, &mut hand, Vec3::new(752.0, 640.0, 36.1), NORTH);
        refused(&mut b, &mut hand, "too small");
    });
}

#[test]
fn portals_go_with_the_round_the_map_the_plugin_and_the_player() {
    let ends = [
        "sv_restart 1",
        "mod_unload portals",
        "mod_reload portals",
        "kick Player",
        "",
    ];
    for how in ends {
        sound(|| {
            let (mut b, mut hand) = start("");
            shoot_both(&mut b, &mut hand, YARD, NORTH, WEST);
            assert_eq!(of_class(&b, "portal").len(), 2);
            if how.is_empty() {
                b.server.change_map(server_map("yard", yard()));
            } else {
                let _ = b.server.console_command(how);
            }
            b.run(2.0);
            assert_eq!(of_class(&b, "portal").len(), 0, "{how}");
        });
    }
}

#[test]
fn the_gravity_gun_pulls_carries_and_throws() {
    sound(|| {
        let (mut b, mut hand) = start(
            r#"
@mod.chat_command("/box")
def box(player, args):
    physics.box((-300, -100, 16.1), 32)
"#,
        );
        place(&mut b, &mut hand, YARD, Vec3::new(4.0, 90.0, 0.0));
        hand.say(&mut b, "/box");
        let own = hand.vars(&b).viewmodel;
        hand.say(&mut b, "/gravity");
        assert_ne!(hand.vars(&b).viewmodel, own);
        hand.keys = ATTACK2;
        hand.run(&mut b, 1.5);
        let near = |b: &Bench, hand: &Hand| {
            (of_class(b, "physics_body")[0].origin - hand.vars(b).origin).length()
        };
        let far = near(&b, &hand);
        assert!((60.0..130.0).contains(&far), "is carried: {far}");
        // It comes along when the player turns.
        hand.view = Vec3::new(0.0, 270.0, 0.0);
        hand.run(&mut b, 1.0);
        let at = of_class(&b, "physics_body")[0].origin;
        assert!(at.y < YARD.y - 50.0, "{at}");
        hand.press(&mut b, ATTACK);
        hand.keys = 0;
        hand.run(&mut b, 0.5);
        assert!(near(&b, &hand) > 400.0, "was thrown");
        assert_eq!(hand.vars(&b).health, 100.0);
        hand.say(&mut b, "/gravity");
        assert_eq!(hand.vars(&b).viewmodel, own);
    });
}

/// The gun of then is in the hands again, and nothing waits for a time that is far away now.
#[test]
fn portals_and_guns_go_on_when_the_game_goes_back() {
    sound(|| {
        let (mut b, mut hand) = start(
            r#"
from cs16 import Rewind
past = Rewind(seconds=20)

@mod.chat_command("/back")
def back(player, args):
    past.back(float(args[0]), speed=8)
"#,
        );
        shoot_both(&mut b, &mut hand, YARD, NORTH, WEST);
        let gun = |hand: &Hand, b: &Bench| hand.vars(b).viewmodel;
        let own = gun(&hand, &b);
        for tool in ["/portal", "/gravity"] {
            hand.say(&mut b, tool);
            hand.run(&mut b, 1.5);
            let with = gun(&hand, &b);
            assert_ne!(with, own, "{tool}");
            hand.say(&mut b, tool);
            hand.run(&mut b, 0.5);
            assert_eq!(gun(&hand, &b), own, "{tool}");
            hand.say(&mut b, "/back 2");
            hand.run(&mut b, 1.0);
            assert_eq!(gun(&hand, &b), with, "{tool}");
            hand.say(&mut b, tool);
            hand.run(&mut b, 0.2);
            assert_eq!(gun(&hand, &b), own, "{tool} is put away again");
        }
        // Through the portal, back to before it, and through it again.
        for _ in 0..2 {
            place(&mut b, &mut hand, Vec3::new(-300.0, -200.0, 36.1), NORTH);
            hand.run(&mut b, 1.0);
            hand.keys = FORWARD;
            hand.run(&mut b, 1.0);
            hand.keys = 0;
            assert!(
                hand.vars(&b).origin.x < -1000.0,
                "{:?}",
                hand.vars(&b).origin
            );
            hand.say(&mut b, "/back 1.5");
            hand.run(&mut b, 1.0);
            assert!(
                hand.vars(&b).origin.x > -400.0,
                "{:?}",
                hand.vars(&b).origin
            );
        }
    });
}
