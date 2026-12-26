//! What a plugin lets the game do with entities, and what an entity sees.

mod bench;
#[path = "../../cs-mod-host/tests/place_truth/mod.rs"]
mod place_truth;
#[path = "../../cs-mod-host/tests/two_sequences/mod.rs"]
mod two_sequences;

use std::sync::Arc;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, plugin};
use cs_assets::bsp::Entity;
use cs_engine::ServerMap;
use cs_mod_host::ServerModHost;
use place_truth::{b, box_bsp};

/// A floor with its top at 0 and a wall at x = 500. The brush model `*1` is a pane of glass, `*2` a
/// pool of water.
fn hall() -> ServerMap {
    let solids = [
        b(-1500.0, -1500.0, -64.0, 1500.0, 1500.0, 0.0),
        b(500.0, -400.0, 0.0, 532.0, 400.0, 400.0),
    ];
    let glass = b(-10.0, 700.0, 0.0, 10.0, 720.0, 64.0);
    let pool = b(-40.0, 870.0, 0.0, 40.0, 950.0, 64.0);
    let mut bsp = box_bsp(&solids, &[glass, pool]);
    let entity = |class: &str, origin: &str| {
        Entity::from_pairs(
            [("classname", class), ("origin", origin)]
                .map(|(k, v): (&str, &str)| (k, v.to_string())),
        )
    };
    bsp.entities.push(entity("worldspawn", "0 0 0"));
    let water = [("classname", "func_water"), ("model", "*2"), ("skin", "-3")];
    bsp.entities.push(Entity::from_pairs(water));
    for n in 0..4 {
        let y = n * 64 - 1200;
        for (class, x) in [("info_player_start", 0), ("info_player_deathmatch", 256)] {
            let origin = format!("{x} {y} 37");
            bsp.entities.push(entity(class, &origin));
        }
    }
    let mut raw = vec![0u8; 124];
    raw[0] = 30;
    ServerMap::from_bsp("de_hall", &raw, Arc::new(bsp)).unwrap()
}

fn bench_in_the_hall(host: ServerModHost) -> Bench {
    let mut b = Bench::on_map(host, hall());
    b.server.set_model_loader(Arc::new(|name| {
        (name == "models/w_ak47.mdl").then(two_sequences::model)
    }));
    b
}

fn said_in_the_hall(plugins: &[(&str, &str)]) -> Vec<String> {
    let sources: Vec<String> = plugins.iter().map(|(id, body)| plugin(id, body)).collect();
    let named = plugins.iter().zip(&sources);
    let named: Vec<(&str, &str)> = named.map(|((id, _), s)| (*id, s.as_str())).collect();
    let (said, lines) = logged(|| {
        let mut b = bench_in_the_hall(host_with(&named));
        b.add_bots(2);
        b.run(2.0);
        let of = |(id, _): &(&str, &str)| b.stored(id, "said").unwrap_or_default();
        plugins.iter().map(of).collect()
    });
    let errors: Vec<&String> = lines.iter().filter(|l| l.contains("Error")).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    said
}

const HARM: &str = r#"
@mod.timer(2.0, repeat=False)
def act():
    a, b = mod.players()[:2]
    for p in (a, b):
        p.set_health(100)
        p.set_armor(0)
    a.set_origin((0, 0, 1000))
    b.set_origin((100, 0, 100))
    mod.radius_damage((0, 0, 99), 100, 200)
    note(f"{b.entity.health:.0f} {a.entity.health:.0f}")
    note(f"{b.entity.damage(20)} {b.entity.health:.0f}")
    kit = mod.create_entity("item_healthkit")
    kit.origin = (0, 300, 50)
    kit.spawn()
    kit.touch(b)
    note(str(b.entity.health > 30))
    glass = mod.create_entity("func_breakable")
    glass.key_value("model", "*1")
    glass.key_value("health", "50")
    glass.spawn()
    glass.damage(20, attacker=b)
    note(f"{glass.health:.0f}")
    b.entity.damage(1000, attacker=a)
    note(str(b.alive))
"#;

#[test]
fn a_plugin_hurts_and_heals() {
    let harm = said_in_the_hall(&[("harm", HARM)]);
    assert_eq!(harm[0].trim(), "50 100 True 30 True 30 False");
}

const USED: &str = r#"
def relay(name, target=""):
    e = mod.create_entity("trigger_relay")
    e.key_value("targetname", name)
    e.key_value("target", target)
    e.spawn()
    return e

@mod.timer(2.0, repeat=False)
def act():
    first = relay("first", "second")
    relay("second")
    first.use(mod.players()[0], how=1, value=2.5)
    first.use()
    auto = mod.create_entity("trigger_auto")
    auto.key_value("target", "second")
    auto.spawn()
    auto.think()
"#;

const HEARS: &str = r#"
@mod.hook("entity_use", 0, only="trigger_relay")
def used(e):
    by = e.activator.index if e.activator else None
    note(f"{e.entity.targetname}/{by}/{e.use_type}/{e.value:.1f}")
"#;

#[test]
fn a_use_and_a_think_reach_the_game_and_the_plugins() {
    let used = said_in_the_hall(&[("used", USED), ("hears", HEARS)]);
    let heard: Vec<&str> = used[1].split(' ').filter(|w| !w.is_empty()).collect();
    assert_eq!(heard[0], "first/1/1/2.5");
    // A relay passes itself on as the one who does it, and turns things off unless told otherwise.
    let relay = heard[1].strip_prefix("second/").expect("a name");
    let (by, how) = relay.split_once('/').expect("a number");
    assert!(by.parse::<u32>().is_ok_and(|n| n > 1), "{heard:?}");
    assert_eq!(how, "0/0.0");
    assert_eq!(heard[2], "first/None/3/0.0");
    assert!(heard[4].starts_with("second/"), "{heard:?}");
}

const MOVES: &str = r#"
def on_init():
    mod.precache_model("models/w_ak47.mdl")

def refused(what, why):
    try:
        what()
        note("done")
    except ValueError as error:
        note("ok" if why in str(error) else str(error))

@mod.timer(2.0, repeat=False)
def act():
    crate = mod.create_entity("info_target")
    crate.set_size((-8, -8, -8), (8, 8, 8))
    crate.origin = (0, 300, 50)
    note(f"{crate.drop_to_floor()} {crate.origin[2]:.0f}")
    note(f"{crate.walk(0, 10)} {crate.origin[0]:.0f}")
    crate.origin = (480, 300, crate.origin[2])
    note(f"{crate.walk(0, 20)} {crate.origin[0]:.0f}")
    crate.origin = (0, 300, 1000)
    note(str(crate.drop_to_floor()))

    refused(lambda: crate.play("walk"), "no model")
    crate.model = "models/w_ak47.mdl"
    note(str(crate.find_sequence("WALK")))
    note(str(crate.find_sequence("fly")))
    crate.play("walk", 0.5)
    note(f"{crate.sequence} {crate.framerate} {crate.frame}")
    crate.play(0)
    note(f"{crate.sequence} {crate.framerate}")
    refused(lambda: crate.play("fly"), "no sequence")
    refused(lambda: crate.play(2), "2 sequences")
    note(f"{crate.set_controller(0, 45):.0f} {crate.controller[0]}")
    refused(lambda: crate.set_controller(4, 0), "0 to 3")
    note(f"{crate.model_box()[1][2]:.0f} {crate.model_box(1)[0][0]:.0f} {crate.model_box(7)}")

    refused(lambda: crate.use(how=9), "0 to 3")
    refused(lambda: crate.damage(-1), "0 or more")
    refused(lambda: mod.radius_damage((0, 0, 0), 10, 0), "more than 0")
    refused(lambda: mod.players()[0].entity.think(), "not for players")
"#;

#[test]
fn an_entity_falls_walks_and_plays_a_sequence() {
    let moves = said_in_the_hall(&[("moves", MOVES)]);
    let expected = "True 8 True 10 False 480 False ok (1, 768.0, 1, 15.0) None 1 0.5 0.0 0 1.0 ok ok \
                    45 255 ok 72 -21 None ok ok ok ok";
    assert_eq!(moves[0].trim(), expected);
}

const SIGHT: &str = r#"
@mod.timer(2.0, repeat=False)
def act():
    a, b = mod.players()[:2]
    a.set_origin((0, 0, 100))
    a.entity.v_angle = (0, 0, 0)
    b.set_origin((100, 0, 100))
    note(f"{a.can_see(b)} {b.can_see(a)} {a.entity.can_see(b.entity)}")
    b.set_origin((900, 0, 100))
    note(f"{a.can_see(b)} {a.in_view_cone(b.origin)}")
    note(f"{a.in_view_cone((100, 10, 900))} {a.in_view_cone((100, 10, 900), height=True)}")
    note(str(a.in_view_cone((-100, 0, 100))))
"#;

#[test]
fn a_wall_hides_and_the_back_sees_nothing() {
    let sight = said_in_the_hall(&[("sight", SIGHT)]);
    let expected = "True True True False True True False False";
    assert_eq!(sight[0].trim(), expected);
}

#[test]
fn an_amxx_plugin_sees_the_same() {
    let mut host = host_with(&[]);
    let amxx = include_bytes!("fixtures/acts.amxx");
    host.load_amxx_plugin("acts.amxx", amxx).unwrap();
    let ((), lines) = logged(|| {
        let mut b = bench_in_the_hall(host);
        b.add_bots(1);
        b.run(2.5);
    });
    for told in ["contents -3 -2 -1 -3", "cone 1 0", "visible 1 0"] {
        assert!(lines.iter().any(|l| l.contains(told)), "{told}: {lines:#?}");
    }
}

#[test]
fn without_the_permission_nothing_happens() {
    let source = plugin("weak", HARM).replace("\"entities\", ", "");
    let ((), lines) = logged(|| {
        let mut b = bench_in_the_hall(host_with(&[("weak", &source)]));
        b.add_bots(2);
        b.run(2.0);
    });
    let told = |l: &&String| l.contains("PermissionError") && l.contains("entities");
    assert!(lines.iter().any(|l| told(&l)), "{lines:#?}");
}

#[test]
fn the_same_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities""#;
        let mut b = bench_in_the_hall(host_with_wasm(id, needs, wasm));
        b.add_bots(2);
        b.run(1.0);
        let done = b.stored(id, "acts").unwrap_or_default();
        let expected = "true 8 true 10 1 768 15 true 45 26 true false false";
        assert_eq!(done.trim(), expected, "{id}");
    }
}
