//! The plugins of `mods/tools` as an admin with the original client sees them.

mod plain;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use cs_assets::bsp::{BspMap, Entity};
use cs_assets::demo_pack::{DEMO_MAP_NAME, build_instant_demo_pack};
use cs_engine::{ServerAssets, ServerMap};
use cs_mod_host::{ModStatus, PluginResmon, ServerModHost};
use cs_mod_py::attach_python_runtime;

use plain::{Bench, LONG_NAME, seen};

/// Where the texts of the two tools stand.
const THINGS: &str = " at 0.60 0.36: ";
const PLACES: &str = " at 0.36 0.15: ";

const INSPECT: &str = "mods/tools/inspect.py";
const EDIT: &str = "mods/tools/edit.py";

/// Puts a crate with a name before the counter-terrorists.
const CRATE: &str = r#"
from cs16 import mod

@mod.info(id="crates", version="1.0.0", permissions=["entities", "timers"])
def _meta():
    pass

@mod.timer(0.3, repeat=False)
def put():
    e = mod.create_entity("info_target")
    e.targetname, e.health = "box1", 40
    e.set_size((-16, -400, -16), (16, 400, 16))
    e.origin = (-400, 0, 60)
    e.solid = 2
"#;

/// The folder of a server.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tool-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("configs")).unwrap();
        Self(dir)
    }

    fn bench(&self, plugin: &str) -> Bench {
        self.bench_with(&[plugin])
    }

    fn bench_with(&self, plugins: &[&str]) -> Bench {
        self.bench_on(plugins, |_| ())
    }

    fn bench_on(&self, plugins: &[&str], change: impl FnOnce(&mut ServerMap)) -> Bench {
        let mut host = ServerModHost::new();
        attach_python_runtime(&mut host);
        host.load_python_source("crates", "crates.py", CRATE, None)
            .unwrap();
        let files = build_instant_demo_pack().to_vfs();
        let raw = files.read_bytes(&format!("maps/{DEMO_MAP_NAME}.bsp"));
        let bsp = BspMap::load(&files, DEMO_MAP_NAME).unwrap();
        let mut map = ServerMap::from_bsp(DEMO_MAP_NAME, &raw.unwrap(), Arc::new(bsp)).unwrap();
        let rifles = [
            ("classname", "armoury_entity"),
            ("origin", "-500 -260 40"),
            ("item", "3"),
            ("count", "7"),
        ];
        map.entities.push(Entity {
            properties: rifles.map(|(k, v)| (k.into(), v.into())).to_vec(),
        });
        change(&mut map);
        Bench::on_map(host, plugins, ServerAssets::default(), map, &self.0)
    }

    fn places(&self) -> String {
        let file = format!("configs/places/{DEMO_MAP_NAME}.toml");
        std::fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the player `who` sees after looking somewhere for a second.
fn looking(b: &mut Bench, who: usize, pitch: f32, yaw: f32) -> Vec<String> {
    b.players[who].angles = [pitch, yaw, 0.0];
    b.run(0.5);
    b.players[who].seen.clear();
    b.run(1.0);
    b.finish();
    b.players[who].seen.clone()
}

/// A text of the screen at this place says `text`, whatever channel the server has given it.
fn has(seen: &[String], place: &str, text: &str) {
    let found = seen.iter().any(|l| l.contains(place) && l.contains(text));
    assert!(found, "nothing{place}with {text:?}: {seen:#?}");
}

/// The direction from the eyes of a standing player to a point. Nobody has left before.
fn direction(b: &Bench, who: usize, to: [f32; 3]) -> (f32, f32) {
    let (_, me) = b.server.edicts().by_index(who as u16 + 1).unwrap();
    let at = me.vars.origin;
    let (x, y, z) = (to[0] - at.x, to[1] - at.y, to[2] - at.z - 17.0);
    (-z.atan2(x.hypot(y)).to_degrees(), y.atan2(x).to_degrees())
}

fn nothing_at(b: &Bench, who: usize, place: &str) -> bool {
    !b.players[who].seen.iter().any(|l| l.contains(place))
}

#[test]
fn an_admin_sees_what_a_thing_is() {
    let folder = Folder::new("inspect");
    let mut b = folder.bench(INSPECT);
    let (who, other) = (b.join("Admin", 2, false), b.join("Tester", 1, false));
    b.expect(other, "say /inspect", "chat", "is for admins");
    b.send(who, "say /inspect");

    let floor = looking(&mut b, who, 80.0, 0.0);
    has(&floor, THINGS, "the world\ntexture RH_");
    has(&floor, THINGS, "\nnormal (0, 0, 1)\ndistance ");

    let thing = looking(&mut b, who, 0.0, 0.0);
    has(
        &thing,
        THINGS,
        "\nhealth 40\nsize 32 x 800 x 32\nmade by crates",
    );
    has(&thing, THINGS, ": info_target ");
    has(&thing, THINGS, "targetname = box1");
    let beams = thing.iter().filter(|l| *l == "effect: 0").count();
    assert!(beams >= 4 * 12, "{beams} beams");
    let line = "console: e = [e for e in mod.entities('info_target') if e.targetname == 'box1'][0]";
    b.players[who].angles = [80.0, 0.0, 0.0];
    b.run(1.0);
    b.players[who].seen.clear();
    b.players[who].angles = [0.0, 0.0, 0.0];
    b.run(2.0);
    assert_eq!(seen(&b, who, "console: e = "), [line], "it is written once");

    // Rifles that the map has put on the floor, with keys that no field of an entity has.
    let (pitch, yaw) = direction(&b, who, [-500.0, -260.0, 0.0]);
    b.players[who].angles = [pitch, yaw, 0.0];
    b.players[who].seen.clear();
    b.run(2.0);
    let rifles = b.players[who].seen.clone();
    has(&rifles, THINGS, ": armoury_entity ");
    has(&rifles, THINGS, "\nmade by the map or the game\n");
    has(&rifles, THINGS, "\nitem = 3\ncount = 7\n");
    assert_eq!(seen(&b, who, "console: # count"), ["console: # count = 7"]);

    b.players[other].seen.clear();
    b.expect(who, "say /inspect hooks", "", "");
    b.run(2.0);
    b.expect_seen(who, "hooks", "hud", "PLUGINS, ms per frame\n0.");
    b.expect_seen(who, "hooks", "hud", "inspect timer  ");
    assert!(nothing_at(&b, other, THINGS), "only for the one who asked");
    assert_eq!(seen(&b, other, "effect: 0"), [""; 0]);

    b.send(who, "say /inspect hooks");
    b.run(0.5);
    b.players[who].seen.clear();
    b.run(1.0);
    assert!(nothing_at(&b, who, THINGS), "off");

    // The flag that is needed can be another one: this admin has only `t`.
    let small = b.join(LONG_NAME, 1, false);
    b.expect(small, "say /inspect", "chat", "is for admins");
    let _ = b.server.console_command("inspect_flag t");
    b.run(1.0);
    b.expect(small, "say /inspect", "chat", "Inspector on");
    b.finish();
}

/// The coordinates behind `key = ` in the file, for each place.
fn coordinates(text: &str, key: &str) -> Vec<[f32; 3]> {
    let lines = text.lines().filter_map(|l| l.strip_prefix(key));
    let numbers = |l: &str| -> Vec<f32> {
        let l = l.trim_matches([' ', '=', '[', ']']);
        l.split(", ").map(|n| n.parse().unwrap()).collect()
    };
    lines.map(|l| numbers(l).try_into().unwrap()).collect()
}

#[test]
fn an_admin_makes_places_with_the_crosshair() {
    let folder = Folder::new("edit");
    let mut b = folder.bench(EDIT);
    let (who, other) = (b.join("Admin", 2, false), b.join("Tester", 1, false));
    b.expect(other, "say /edit", "chat", "is for admins");

    // A box: one corner, the other corner.
    looking(&mut b, who, 30.0, 20.0);
    b.expect(who, "say /edit kz_start", "menu", "New box");
    b.expect_seen(who, "/edit", "menu", "Move: look at a place");
    b.expect(who, "menuselect 1", "menu", "The other corner is here");
    b.expect(who, "menuselect 1", "chat", "The box has no size yet");
    let growing = looking(&mut b, who, 20.0, -20.0);
    has(&growing, PLACES, "0 places\nnext name: kz_start");
    assert!(growing.iter().filter(|l| *l == "effect: 0").count() >= 8 * 12);
    b.expect(who, "menuselect 2", "menu", "The other corner");
    b.expect(who, "menuselect 1", "menu", "New box");

    // What the player looks at is chosen, and carried away.
    let seen_box = looking(&mut b, who, 20.0, 0.0);
    has(&seen_box, PLACES, "1 places, not saved\n");
    has(&seen_box, PLACES, "box kz_start\n");
    b.send(who, "say /edit note the run begins behind it");
    // Where the server is on its disk is not for players.
    b.expect(who, "menuselect 7", "chat", "Saved: ");
    let line = seen(&b, who, "chat: ").last().unwrap().to_string();
    let end = format!("configs/places/{DEMO_MAP_NAME}.toml");
    assert!(
        line.contains(&end) && !line.contains("tool-plugins"),
        "{line}"
    );
    let before = folder.places();
    assert!(before.contains("[[box]]\nname = \"kz_start\"\nnote = \"the run begins behind it\"\n"));
    b.expect(who, "menuselect 5", "menu", "Put it down");
    looking(&mut b, who, 25.0, 40.0);
    b.expect(who, "menuselect 1", "menu", "Move kz_start");
    b.expect(who, "menuselect 7", "chat", "Saved: ");
    let after = folder.places();
    let size = |text: &str| {
        let (min, max) = (coordinates(text, "min")[0], coordinates(text, "max")[0]);
        [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
    };
    assert_eq!(size(&before), size(&after));
    assert_eq!(size(&before)[2], 112.0, "higher by one step");
    assert_ne!(coordinates(&before, "min"), coordinates(&after, "min"));
    b.expect(who, "menuselect 6", "menu", "Delete");
    let empty = looking(&mut b, who, 25.0, 40.0);
    has(&empty, PLACES, "0 places, not saved");
    b.send(who, "menuselect 5");
    let still = looking(&mut b, who, 25.0, 40.0);
    has(&still, PLACES, "0 places, not saved");

    // A point that is turned, a start for one team, a model.
    b.send(who, "say /edit flag");
    b.expect(who, "menuselect 2", "menu", "Turn left");
    b.send(who, "menuselect 2");
    b.send(who, "menuselect 1");
    looking(&mut b, who, 25.0, 0.0);
    b.expect(who, "menuselect 3", "menu", "Team: both");
    b.expect(who, "menuselect 4", "menu", "Team: t");
    b.expect(who, "menuselect 4", "menu", "Team: ct");
    b.send(who, "menuselect 1");
    looking(&mut b, who, 25.0, -40.0);
    b.expect(who, "menuselect 4", "menu", "Another model");
    b.send(who, "menuselect 4");
    b.send(who, "say /edit lamp");
    b.send(who, "menuselect 1");
    b.expect(who, "menuselect 7", "chat", "Saved: ");
    let text = folder.places();
    assert_eq!(text.matches("name = \"flag\"").count(), 2);
    assert!(
        text.contains("yaw = 60.0\n"),
        "along the view and one step: {text}"
    );
    assert!(text.contains("team = \"ct\"\n"));
    assert!(text.contains("model = \"models/w_backpack.mdl\"\n"));
    // It stands in the world, once, also when the plugin is loaded anew.
    let bodies = |b: &Bench| {
        let all = b.server.edicts().iter_live();
        all.filter(|(_, e)| e.vars.model == "models/w_backpack.mdl" && e.vars.origin.z < 8.0)
            .count()
    };
    assert_eq!(bodies(&b), 1);
    b.server.game_mut().host.reload_mod("edit").unwrap();
    b.run(1.0);
    assert_eq!(bodies(&b), 1);

    b.expect(who, "say /edit", "menu", "New box");
    b.send(who, "menuselect 10");
    b.players[who].seen.clear();
    b.run(1.0);
    assert!(nothing_at(&b, who, PLACES), "the end");
    assert_eq!(
        seen(&b, other, "effect: 0"),
        [""; 0],
        "nobody else sees beams"
    );
    b.finish();
}

/// The example of docs/MODDING-TOOLS.md.
const HEAL: &str = r#"
from cs16 import mod, Zone

@mod.info(id="heal", version="1.0.0", permissions=["entities", "messages"])
def _meta():
    pass

heal = Zone("heal")

@mod.hook("server_activate", phase="post")
def boxes(ev):
    for box in mod.places("heal", kind="box"):
        heal.add(box.min, box.max)

@heal.on_enter
def enter(player):
    player.chat("You are healed here")
"#;

#[test]
fn a_zone_is_made_of_named_places() {
    let folder = Folder::new("zone");
    let places = folder.0.join("configs/places");
    std::fs::create_dir_all(&places).unwrap();
    // All places where counter-terrorists begin.
    let text = "[[box]]\nname = \"heal\"\nmin = [-700, -500, 0]\nmax = [-450, 500, 120]\n";
    std::fs::write(places.join(format!("{DEMO_MAP_NAME}.toml")), text).unwrap();
    std::fs::write(folder.0.join("heal.py"), HEAL).unwrap();
    let mut b = folder.bench(folder.0.join("heal.py").to_str().unwrap());
    let (inside, outside) = (b.join("Admin", 2, false), b.join("Tester", 1, false));
    b.run(1.0);
    let healed = |who| {
        let lines = seen(&b, who, "chat: ");
        lines
            .iter()
            .filter(|l| l.contains("You are healed"))
            .count()
    };
    assert_eq!((healed(inside), healed(outside)), (1, 0));
    b.finish();
}

/// Also when nobody edits, and on a map with as many entities as the server takes.
#[test]
fn the_tools_are_ready_on_a_large_map() {
    let folder = Folder::new("large");
    let places = folder.0.join("configs/places");
    std::fs::create_dir_all(&places).unwrap();
    let text = "[[model]]\nname = \"bag\"\nat = [0, 0, 4]\nmodel = \"models/w_backpack.mdl\"\n";
    std::fs::write(places.join(format!("{DEMO_MAP_NAME}.toml")), text).unwrap();
    let mut b = folder.bench_on(&[EDIT, INSPECT], |map| {
        for i in 0..800 {
            let keys = (0..10).map(|k| (format!("key{k}"), format!("a value of the map {i}")));
            let class = ("classname".to_string(), "info_target".to_string());
            map.entities.push(Entity {
                properties: std::iter::once(class).chain(keys).collect(),
            });
        }
    });
    b.run(1.0);
    let all = b.server.edicts().iter_live();
    let bags = all.filter(|(_, e)| e.vars.model == "models/w_backpack.mdl");
    assert_eq!(bags.count(), 1);
    let host = &b.server.game().host;
    for plugin in host.list_mods() {
        assert_eq!(plugin.status, ModStatus::Active, "{}", plugin.id);
    }
    let memory = |m: &PluginResmon| m.id == "inspect" && m.memory_bytes < 2 << 20;
    assert!(host.resmon_snapshot().iter().any(memory));
    b.finish();
}

const SIGHT: &str = r#"
from cs16 import mod

@mod.info(id="sight", version="1.0.0",
          permissions=["entities", "messages", "commands", "traces", "files"])
def _meta():
    pass

@mod.chat_command("/put")
def put(player, args):
    x, y, z = player.origin
    mod.add_place("point", "under", (x, y + 200, z - 336))
    mod.add_place("point", "here", (x, y + 38, z - 36))

@mod.chat_command("/what")
def what(player, args):
    seen = mod.place_in_view(player)
    player.chat("It is " + (seen.name if seen else "nothing"))
    if seen:
        mod.remove_place(seen.id)
"#;

#[test]
fn a_place_in_sight_comes_before_one_under_the_floor() {
    let folder = Folder::new("sight");
    std::fs::write(folder.0.join("sight.py"), SIGHT).unwrap();
    let mut b = folder.bench(folder.0.join("sight.py").to_str().unwrap());
    let who = b.join("Admin", 2, false);
    b.run(1.0);
    b.expect(who, "say /what", "chat", "It is nothing");
    b.send(who, "say /put");
    // Exactly at the one under the floor.
    looking(&mut b, who, (353.0_f32 / 200.0).atan().to_degrees(), 90.0);
    b.expect(who, "say /what", "chat", "It is here");
    b.expect(who, "say /what", "chat", "It is under");
    b.expect(who, "say /what", "chat", "It is nothing");
    b.finish();
}

/// Where a text is on the screen: left, top, right, bottom.
type Area = [f32; 4];

fn meet(a: Area, b: Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The areas of the last menu and of the last text at a place, on a screen of `size` with letters
/// so high. Most letters of the font are narrower than half their height.
fn areas(seen: &[String], place: &str, size: [f32; 2], tall: f32) -> (Area, Area) {
    let last = |kind: &str| seen.iter().rfind(|l| l.contains(kind)).unwrap();
    let lines = |text: &str| text.lines().count() as f32;
    let width = |text: &str| {
        let longest = text.lines().map(|l| l.chars().count()).max();
        longest.unwrap() as f32 * tall / 2.0
    };
    // `CHudMenu::Draw`: 20 from the left, its middle above that of the screen.
    let menu = seen.iter().rfind(|l| l.starts_with("menu")).unwrap();
    let menu = menu.split_once(": ").unwrap().1;
    let menu = menu
        .replace("\\w", "")
        .replace("\\y", "")
        .replace("\\r", "");
    let above = tall * ((lines(&menu) / 2.0).floor() + 3.0) + tall / 3.0;
    let top = size[1] / 2.0 - above;
    let bottom = top + lines(&menu) * (tall + 2.0);
    let menu = [20.0, top, 20.0 + width(&menu), bottom];
    let text = last(place).split_once(": ").unwrap().1;
    let (x, y) = place[4..].trim_end_matches(": ").split_once(' ').unwrap();
    let left = x.parse::<f32>().unwrap() * size[0];
    let left = left.min(size[0] - width(text));
    let top = y.parse::<f32>().unwrap() * size[1];
    let bottom = top + lines(text) * tall;
    (menu, [left, top, left + width(text), bottom])
}

#[test]
fn both_tools_leave_room_for_each_other_and_for_the_menu() {
    let folder = Folder::new("both");
    let mut b = folder.bench_with(&[INSPECT, EDIT]);
    let who = b.join("Admin", 2, false);
    b.send(who, "say /inspect");
    b.send(who, "say /edit a_name_as_long_as_they_can_be_32");
    looking(&mut b, who, 25.0, 30.0);
    b.send(who, "menuselect 2");
    b.send(
        who,
        "say /edit note a note that is a lot longer than a line of the text can ever be",
    );
    b.expect(who, "menuselect 1", "menu", "Move a_name");
    let menu = seen(&b, who, "menu").last().unwrap().to_string();
    let mut seen = looking(&mut b, who, 25.0, 30.0);
    has(&seen, PLACES, "\na note that is");
    has(&seen, THINGS, ": the world\n");
    let thing = looking(&mut b, who, 0.0, 0.0);
    has(&thing, THINGS, "targetname = box1");
    seen.push(menu);
    seen.push(thing.iter().rfind(|l| l.contains(THINGS)).unwrap().clone());
    // The heights of the font are those of the original `TrackerScheme.res`.
    let screens = [
        ([640.0, 480.0], 16.0),
        ([800.0, 600.0], 20.0),
        ([1280.0, 720.0], 20.0),
        ([1280.0, 1024.0], 30.0),
        ([1920.0, 1080.0], 30.0),
        ([2560.0, 1440.0], 40.0),
    ];
    for (size, tall) in screens {
        let (menu, editor) = areas(&seen, PLACES, size, tall);
        let (_, inspector) = areas(&seen, THINGS, size, tall);
        assert!(!meet(menu, editor), "{size:?}: {menu:?} {editor:?}");
        assert!(!meet(menu, inspector), "{size:?}: {menu:?} {inspector:?}");
        assert!(
            !meet(editor, inspector),
            "{size:?}: {editor:?} {inspector:?}"
        );
        let middle = [0, 1].map(|i| size[i] / 2.0);
        let crosshair = [
            middle[0] - tall,
            middle[1] - tall,
            middle[0] + tall,
            middle[1] + tall,
        ];
        assert!(!meet(editor, crosshair), "{size:?}: {editor:?}");
        assert!(!meet(inspector, crosshair), "{size:?}: {inspector:?}");
        assert!(inspector[3] < size[1] * 0.86, "above the money");
    }
    b.finish();
}

/// Milliseconds of a frame with an admin, 31 bots and 500 places, after the admin has said `lines`:
/// the average, and one that only one of a hundred is above.
fn milliseconds(plugin: &str, lines: &[&str]) -> (f64, f64) {
    let folder = Folder::new("speed");
    let places = folder.0.join("configs/places");
    std::fs::create_dir_all(&places).unwrap();
    let mut text = String::new();
    for i in 0..500 {
        let (x, y) = (i % 25 * 48 - 640, i / 25 * 48 - 480);
        text += &format!("[[box]]\nname = \"b{i}\"\nmin = [{x}, {y}, 0]\n");
        text += &format!("max = [{}, {}, 64]\n", x + 40, y + 40);
    }
    std::fs::write(places.join(format!("{DEMO_MAP_NAME}.toml")), text).unwrap();
    let mut b = folder.bench(plugin);
    let who = b.join("Admin", 2, false);
    for _ in 0..31 {
        let _ = b.server.console_command("bot_add");
    }
    b.run(2.0);
    for line in lines {
        b.send(who, line);
    }
    looking(&mut b, who, 20.0, 0.0);
    let mut frames: Vec<f64> = (0..500)
        .map(|_| {
            let start = Instant::now();
            b.run(0.01);
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    b.finish();
    let whole: f64 = frames.iter().sum();
    frames.sort_by(f64::total_cmp);
    (whole / 500.0, frames[494])
}

#[test]
#[ignore = "a measurement"]
fn a_frame_with_the_tools() {
    for (plugin, lines) in [
        (INSPECT, &[][..]),
        (INSPECT, &["say /inspect"]),
        (INSPECT, &["say /inspect", "say /inspect hooks"]),
        (EDIT, &[]),
        (EDIT, &["say /edit"]),
    ] {
        let (average, long) = milliseconds(plugin, lines);
        println!("{average:.3} ms, long {long:.3} ms  {plugin} {lines:?}");
    }
}
