//! Hooks about entities and the log, and that a plugin only hears of what it names.

mod bench;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, play_on, plugin, said};

const CLOCKS: &str = r#"
def clock(name):
    e = mod.create_entity("info_target")
    e.classname = name
    e.nextthink = mod.time + 0.1

@mod.timer(0.3, repeat=False)
def make():
    clock("lamp"); clock("fan"); clock("bell")

@mod.hook("think", only="lamp")
def lamp(e):
    note(f"only {e.entity.classname}")

@mod.hook("think", only=["fan", "bell"])
def others(e):
    note(f"others {e.entity.classname}")
"#;

const ALL: &str = r#"
seen = []

@mod.hook("think")
def think(e):
    if e.entity.classname in ("lamp", "fan", "bell"):
        note(e.entity.classname)

@mod.hook("think", only="lamp")
def lamp(e):
    note("lamp_too")
"#;

#[test]
fn a_hook_is_only_for_the_classes_it_names() {
    let both = said(&[("clocks", CLOCKS), ("all", ALL)], 0, 1.0);
    assert_eq!(both[0], "only lamp others fan others bell");
    assert_eq!(both[1], "lamp lamp_too fan bell");
}

const TOUCHES: &str = r#"
mine = []

@mod.timer(2.0, repeat=False)
def make():
    e = mod.create_entity("info_target")
    e.classname = "field"
    e.solid = 1
    e.origin = mod.players()[0].origin
    e.set_size((-40, -40, -40), (40, 40, 40))
    mine.append(e)

def told(e, word):
    if len(mod.storage.get("said", "")) < 24 and mine and mine[0] in (e.entity, e.other):
        note(word)

@mod.hook("touch", 0, only="field")
def before(e):
    told(e, "pre")

@mod.hook("touch", 1, only="field")
def after(e):
    told(e, "post")
"#;

#[test]
fn a_touch_is_told_once_before_and_once_after() {
    let touches = said(&[("touches", TOUCHES)], 1, 2.0);
    let words: Vec<&str> = touches[0].split(' ').collect();
    assert!(words.len() >= 4, "{words:?}");
    let once = words
        .as_chunks::<2>()
        .0
        .iter()
        .all(|pair| pair == &["pre", "post"]);
    assert!(once, "{words:?}");
}

const USES: &str = r#"
def entity(kind, **keys):
    e = mod.create_entity(kind)
    for key, value in keys.items():
        e.key_value(key, value)
    e.spawn()
    return e

@mod.timer(0.3, repeat=False)
def make():
    entity("trigger_relay", targetname="first", target="second")
    entity("trigger_relay", targetname="second", target="third")
    entity("trigger_relay", targetname="third")
    entity("trigger_auto", target="first")

@mod.hook("entity_use", 0, only="trigger_relay")
def before(e):
    note(f"pre {e.entity.targetname} {e.player}")
    if e.entity.targetname == "second":
        return HookAction.SUPERCEDE

@mod.hook("entity_use", 1, only="trigger_relay")
def after(e):
    note(f"post {e.entity.targetname}")
"#;

#[test]
fn a_use_can_be_stopped() {
    let uses = said(&[("uses", USES)], 0, 2.0);
    // The first uses the second from within its own.
    assert_eq!(uses[0], "pre first None pre second None post first");
}

const MODELS: &str = r#"
@mod.hook("set_model", 0, only="crate")
def before(e):
    note(f"{e.classname} {e.model}")
    if e.model == "models/w_c4.mdl":
        return HookAction.SUPERCEDE

@mod.hook("set_model", 1, only="crate")
def after(e):
    note(f"has {e.model}")
"#;

const MAKER: &str = r#"
def on_init():
    mod.precache_model("models/w_ak47.mdl")
    mod.precache_model("models/w_c4.mdl")

@mod.timer(0.3, repeat=False)
def make():
    e = mod.create_entity("info_target")
    e.classname = "crate"
    e.model = "models/w_ak47.mdl"
    e.model = "models/w_c4.mdl"
    note(e.model)
"#;

#[test]
fn a_model_is_told_of_and_can_be_stopped() {
    let plugins = [("models", MODELS), ("maker", MAKER)];
    let mut host = host_with(&[
        ("models", &plugin("models", MODELS)),
        ("maker", &plugin("maker", MAKER)),
    ]);
    let amxx = include_bytes!("fixtures/events.amxx");
    host.load_amxx_plugin("events.amxx", amxx).unwrap();
    let (both, lines) = logged(|| play_on(host, &plugins, 0, 1.0));
    assert_eq!(
        both[0],
        "crate models/w_ak47.mdl has models/w_ak47.mdl crate models/w_c4.mdl"
    );
    assert_eq!(both[1], "models/w_ak47.mdl");
    let amxx = lines
        .iter()
        .filter(|l| l.contains("amxx sees models/w_ak47"));
    assert_eq!(amxx.count(), 1, "{lines:#?}");
}

const LOG: &str = r#"
@mod.hook("log_event", only="scored")
def score(e):
    mod.storage.set("said", f"{e.line} {len(e.parts)} {e.parts[0]}")

@mod.hook("log_event")
def all(e):
    mod.storage.set("lines", str(int(mod.storage.get("lines", "0")) + 1))
"#;

/// The game writes the score of both teams to its log when the time of the map is over.
fn end_the_map(b: &mut Bench) {
    b.add_bots(4);
    let _ = b.server.console_command("mp_timelimit 0.02");
    b.run(2.0);
}

#[test]
fn both_kinds_of_plugins_read_the_log() {
    let mut host = host_with(&[("log", &plugin("log", LOG))]);
    let amxx = include_bytes!("fixtures/events.amxx");
    host.load_amxx_plugin("events.amxx", amxx).unwrap();
    let ((), lines) = logged(|| {
        let mut b = Bench::with_host(host);
        end_the_map(&mut b);
        assert_eq!(
            b.stored("log", "said").as_deref(),
            Some("Team \"TERRORIST\" scored \"0\" with \"2\" players 7 Team")
        );
        let all: usize = b.stored("log", "lines").unwrap().parse().unwrap();
        assert!(all > 2, "{all}");
    });
    let amxx = lines.iter().filter(|l| l.contains("amxx hears the score"));
    assert_eq!(amxx.count(), 2, "{lines:#?}");
}

/// The lines AMXX plugins follow the rounds by, with the numbers and conditions they use.
#[test]
fn an_amxx_plugin_follows_the_rounds_by_the_log() {
    let mut host = host_with(&[]);
    let amxx = include_bytes!("fixtures/round_log.amxx");
    host.load_amxx_plugin("round_log.amxx", amxx).unwrap();
    let ((), lines) = logged(|| {
        let mut b = Bench::with_host(host);
        let _ = b.server.console_command("mp_freezetime 1");
        b.add_bots(4);
        b.run(6.0);
    });
    let mut told: Vec<_> = lines
        .iter()
        .filter_map(|l| l.split_once("amxx: ").map(|(_, told)| told.trim_end()))
        .collect();
    let from = told.iter().rposition(|l| *l == "start").expect("a round");
    let round = told.split_off(from);
    assert!(told.contains(&"joined BOT [] 1"), "{told:#?}");
    assert!(told.contains(&"end"), "the game that begins: {told:#?}");
    let story = ["start", "suicide", "suicide", "ct CT \"1\"", "end"];
    assert!(round.starts_with(&story), "{told:?} {round:?}");
}

#[test]
fn events_in_rust_and_go() {
    for (id, wasm) in [
        ("core_rs", rust_plugin("core_rs")),
        ("core_go", go_plugin("core_go")),
    ] {
        let needs = r#""timers", "storage", "messages", "raw_messages", "entities""#;
        let mut b = Bench::with_host(host_with_wasm(id, needs, wasm));
        end_the_map(&mut b);
        let said = b.stored(id, "events").unwrap_or_default();
        assert!(said.contains("lamp"), "{id}: {said}");
        assert!(said.contains("holds_"), "{id}: {said}");
        assert!(said.contains("TERRORIST"), "{id}: {said}");
        assert!(!said.contains("fan"), "{id}: {said}");
    }
}
