//! What a player looks through: an entity, or a camera that follows it.

mod bench;
mod plain;

use bench::plugin;
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

const VIEWS: &str = r#"
def on_init():
    mod.precache_model("models/w_ak47.mdl")

things = []

@mod.console_command("look")
def look(p, args):
    e = mod.create_entity("info_target")
    e.origin = (10, 20, 30)
    try:
        p.view_entity = e
    except ValueError:
        note("model")
    e.model = "models/w_ak47.mdl"
    p.view_entity = e
    note(f"entity {p.view_entity.index == e.index}")
    things.append(e)

@mod.console_command("gone")
def gone(p, args):
    things[0].remove()

@mod.console_command("cam")
def cam(p, args):
    where = args[0]
    note(f"{where} {p.camera(where)}")

@mod.console_command("eyes")
def eyes(p, args):
    p.view_entity = None
    note(f"eyes {p.view_entity.index}")

@mod.console_command("turn")
def turn(p, args):
    p.entity.v_angle = (30, 90, 0)
    x, y, z = p.look_dir
    note(f"{[round(a) for a in p.view_angles]} {x:.2f} {y:.2f} {z:.2f}")

@mod.console_command("wrong")
def wrong(p, args):
    try:
        p.camera("below")
    except ValueError:
        note("refused")
"#;

#[test]
fn a_player_looks_through_an_entity_and_a_camera() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    let source = plugin("views", VIEWS);
    host.load_python_source("views", "views.py", &source, None)
        .unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    b.run(0.5);
    // What the client was told last: 1 is the player itself.
    let view = |b: &Bench| {
        let views = seen(b, who, "view: ");
        let last = views.last().expect("told of a view");
        last["view: ".len()..].parse::<u16>().unwrap()
    };
    let place = |b: &Bench, index: u16| {
        let edict = b.server.edicts().by_index(index);
        edict.map(|e| e.1.vars.origin)
    };
    b.send(who, "look");
    let thing = view(&b);
    assert!(thing > 8);
    // The spawn of a new round takes the view away; it comes back.
    let _ = b.server.console_command("sv_restart 1");
    b.run(3.0);
    assert_eq!(view(&b), thing);
    b.send(who, "gone");
    assert_eq!(view(&b), 1);

    b.send(who, "cam behind");
    let camera = view(&b);
    assert!(camera > 8);
    let far = place(&b, camera).unwrap() - place(&b, 1).unwrap();
    assert!((10.0..200.0).contains(&far.length()), "{far}");
    // The client is told of the entity, or it would look from nowhere.
    assert!(b.players[who].probe.entities().contains_key(&camera));
    b.send(who, "cam above");
    assert_eq!(view(&b), camera, "the same camera");
    b.send(who, "wrong");
    b.send(who, "eyes");
    assert_eq!(view(&b), 1);
    assert!(place(&b, camera).is_none(), "nothing is left");
    b.send(who, "turn");
    b.finish();
    let said = b.server.game().host.stored("views").unwrap()["said"].clone();
    let expected =
        "model entity True behind True above True refused eyes 1 [30, 90, 0] -0.00 0.87 -0.50 ";
    assert_eq!(said, expected);
}
