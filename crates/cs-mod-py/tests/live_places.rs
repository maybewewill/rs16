//! The named places of a map: plugins read them, change them and save them for the next time.

mod bench;

use std::path::PathBuf;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, logged, plugin};
use cs_mod_host::{ModStatus, ServerModHost};

const FILE: &str = r#"# made by hand
[[box]]
name = "shop"
note = "buy here"
min = [-64.0, 0.0, 0.0]
max = [64.0, 128.0, 96.0]
[[point]]
name = "flag"
at = [10.5, 20.0, 36.0]
yaw = 90.0
[[spawn]]
name = "start"
at = [0.0, 0.0, 36.0]
team = "ct"
[[model]]
name = "lamp"
at = [0.0, 0.0, 0.0]
model = "models/w_c4.mdl"
"#;

/// A folder of a server; `text` are the places of its map.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, text: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("live-places-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("configs/places")).unwrap();
        std::fs::write(dir.join("configs/places/de_dust2.toml"), text).unwrap();
        Self(dir)
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.0.join("configs/places/de_dust2.toml")).unwrap()
    }

    fn bench(&self, mut host: ServerModHost) -> Bench {
        host.load_configs_dir(&self.0);
        Bench::with_host(host)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn editor(body: &str) -> String {
    plugin("editor", body)
}

const READ: &str = r#"
@mod.timer(0.3, repeat=False)
def look():
    shop = mod.places("shop")[0]
    flag, start, lamp = mod.places("flag")[0], mod.places(kind="spawn")[0], mod.places("lamp")[0]
    note(f"{len(mod.places())} {len(mod.places('nothing'))}")
    note(f"{shop.kind} {shop.min[0]:.0f} {shop.max[2]:.0f} {shop.note}{flag.note}")
    note(f"{flag.at[0]} {flag.yaw} {start.team} {lamp.model}")
"#;

#[test]
fn a_plugin_reads_the_places_with_one_line() {
    let folder = Folder::new("read", FILE);
    let mut b = folder.bench(host_with(&[("look", &plugin("look", READ))]));
    b.run(1.0);
    assert!(b.active("look"));
    assert_eq!(
        b.stored("look", "said").as_deref(),
        Some("4 0 box -64 96 buy here 10.5 90.0 ct models/w_c4.mdl ")
    );
}

const SEARCH: &str = r#"
def names(places):
    note("+".join([p.name for p in places]) or "none")

@mod.timer(0.3, repeat=False)
def look():
    here = (10, 20, 36)
    names(mod.places_near(here))
    names(mod.places_near(here, 9))
    names(mod.places_near(here, 9, 5))
    names(mod.places_near(here, 9, name="lamp"))
    names(mod.places_near(here, 9, kind="house"))
    flag = mod.places("flag")[0]
    note(f"{mod.place(flag.id).yaw} {mod.place(12345)}")
    before = mod.places_revision()
    note(str(mod.places_revision() == before))
    for count in (-1, "many"):
        try:
            mod.places_near(here, count)
        except (ValueError, TypeError):
            note("no")
"#;

#[test]
fn a_plugin_finds_the_places_around_a_point() {
    let folder = Folder::new("search", FILE);
    let mut b = folder.bench(host_with(&[("look", &plugin("look", SEARCH))]));
    b.run(1.0);
    assert!(b.active("look"));
    assert_eq!(
        b.stored("look", "said").as_deref(),
        Some("shop shop+flag+start+lamp shop+flag lamp none 90.0 None True no no ")
    );
}

const CHANGE: &str = r#"
@mod.timer(0.3, repeat=False)
def change():
    note(str(mod.unsaved_places()))
    before = mod.places_revision()
    new = mod.add_place("box", "door", (50, 50, 50), (0, 0, 0))
    note(str(mod.places_revision() == before))
    door = mod.places("door")[0]
    note(f"{door.id == new} {door.min[0]:.0f} {door.max[0]:.0f}")
    mod.note_place(new, "opens at noon")
    mod.change_place(new, "box", "gate", (0, 0, 0), (9, 9, 9))
    note(f"{len(mod.places('door'))} {len(mod.places('gate'))}")
    mod.remove_place(mod.places("flag")[0].id)
    note(f"{mod.unsaved_places()} {mod.remove_place(12345)}")
    note(mod.save_places().split("/")[-1])
    note(str(mod.unsaved_places()))
"#;

#[test]
fn a_change_is_there_at_once_and_after_the_next_map() {
    let folder = Folder::new("change", FILE);
    let mut b = folder.bench(host_with(&[("editor", &editor(CHANGE))]));
    b.run(1.0);
    assert_eq!(
        b.stored("editor", "said").as_deref(),
        Some("False False True 0 50 0 1 True False de_dust2.toml False ")
    );
    let text = folder.text();
    assert!(text.contains("name = \"gate\"\nnote = \"opens at noon\"\n"));
    assert!(text.contains("note = \"buy here\"") && !text.contains("flag"));

    let mut again = folder.bench(host_with(&[(
        "names",
        &plugin(
            "names",
            "@mod.timer(0.3, repeat=False)\ndef look():\n    \
             note(','.join([p.name for p in mod.places()]))\n",
        ),
    )]));
    again.run(1.0);
    let said = again.stored("names", "said");
    assert_eq!(said.as_deref(), Some("shop,start,lamp,gate "));
}

#[test]
fn the_example_of_the_guide_works() {
    let guide = include_str!("../../../docs/MODDING-TOOLS.md");
    let from = guide.find("def flags(ev)").unwrap();
    let from = guide[..from].rfind("@mod.hook").unwrap();
    let example = &guide[from..from + guide[from..].find("```").unwrap()];
    let body = format!(
        "{example}\n@mod.timer(0.3, repeat=False)\ndef look():\n    lamps = [e for e in \
         mod.entities('info_target') if e.model == 'models/w_c4.mdl']\n    \
         note(' '.join([str(e.origin[0]) for e in lamps]))\n"
    );
    let folder = Folder::new("guide", FILE);
    let mut b = folder.bench(host_with(&[("guide", &plugin("guide", &body))]));
    b.run(1.0);
    assert!(b.active("guide"));
    assert_eq!(b.stored("guide", "said").as_deref(), Some("10.5 "));
}

const NONSENSE: &str = r#"
def refused(what, why):
    try:
        what()
        note("done")
    except ValueError as error:
        note("ok" if why in str(error) else str(error))

@mod.timer(0.3, repeat=False)
def wrong():
    at = (0, 0, 0)
    refused(lambda: mod.add_place("house", "a", at), "\"box\"")
    refused(lambda: mod.add_place("point", "a b", at), "letters")
    refused(lambda: mod.add_place("point", "", at), "letters")
    refused(lambda: mod.add_place("point", "a", (0, 0, 1e9)), "further out")
    refused(lambda: mod.add_place("point", "a", at, yaw=1e9), "yaw")
    refused(lambda: mod.add_place("box", "a", at), "three numbers")
    refused(lambda: mod.add_place("box", "a", at, at), "below")
    refused(lambda: mod.add_place("spawn", "a", at, what="red"), "ct")
    refused(lambda: mod.add_place("model", "a", at, what="../../a.mdl"), "file like")
    refused(lambda: mod.note_place(mod.places()[0].id, "a # b"), "without")
    refused(lambda: mod.change_place(99999, "point", "a", at), "no such place")
    note(str(len(mod.places())))
"#;

#[test]
fn nonsense_is_refused_and_a_broken_file_is_kept() {
    let folder = Folder::new("wrong", FILE);
    let mut b = folder.bench(host_with(&[("editor", &editor(NONSENSE))]));
    b.run(1.0);
    let ok = "ok ".repeat(11);
    assert_eq!(b.stored("editor", "said"), Some(format!("{ok}4 ")));

    let broken = "[[box]]\nname = \"shop\"\nmin = 5\n";
    let folder = Folder::new("broken", broken);
    let body = "@mod.timer(0.3, repeat=False)\ndef save():\n    note(str(len(mod.places())))\n    \
                try:\n        mod.save_places()\n    except ValueError as why:\n        \
                note('kept' if 'line 1' in str(why) else str(why))\n";
    let ((), lines) = logged(|| {
        let mut b = folder.bench(host_with(&[("editor", &editor(body))]));
        b.run(1.0);
        assert_eq!(b.stored("editor", "said").as_deref(), Some("0 kept "));
    });
    assert_eq!(folder.text(), broken);
    let told = lines.iter().find(|l| l.contains("places of this map"));
    assert!(told.is_some_and(|l| l.contains("line 1")), "{told:?}");
}

#[test]
fn only_a_plugin_with_the_permission_for_files_changes_them() {
    let folder = Folder::new("poor", FILE);
    let body = "@mod.timer(0.3, repeat=False)\ndef go():\n    for call in (lambda: \
                mod.add_place('point', 'a', (0, 0, 0)), lambda: mod.save_places()):\n        \
                try:\n            call()\n        except PermissionError as why:\n            \
                note(str(why).split(\"'\")[1])\n    note(str(len(mod.places())))\n";
    let source = plugin("poor", body).replace(", \"files\"", "");
    let mut b = folder.bench(host_with(&[("poor", &source)]));
    b.run(1.0);
    assert_eq!(b.stored("poor", "said").as_deref(), Some("files files 4 "));
}

const MADE: &str = r#"name = "gate"
note = "opens at noon"
min = [0.0, 0.0, 0.0]
max = [8.0, 8.0, 64.0]

[[spawn]]
name = "start"
at = [1.0, 2.0, 36.0]
yaw = 90.0
team = "t"
"#;
const SAID: &str = "4 1, shop -64 to 64 [buy here], flag turned 90 [], start 36 for ct [], \
                    lamp models/w_c4.mdl []";

#[test]
fn a_rust_and_a_go_plugin_do_the_same() {
    for (id, wasm) in [
        ("places_rs", rust_plugin("places_rs")),
        ("places_go", go_plugin("places_go")),
    ] {
        let folder = Folder::new(id, FILE);
        let rights = r#""entities", "timers", "storage", "files", "traces""#;
        let mut b = folder.bench(host_with_wasm(id, rights, wasm));
        b.run(1.0);
        assert_eq!(b.status(id), Some(ModStatus::Active), "{id}");
        assert_eq!(b.stored(id, "said").as_deref(), Some(SAID), "{id}");
        let near = b.stored(id, "near");
        assert_eq!(
            near.as_deref(),
            Some("shop flag, start, true false"),
            "{id}"
        );
        let did = b.stored(id, "did");
        assert_eq!(did.as_deref(), Some("true false true false true"), "{id}");
        let text = folder.text();
        assert!(
            text.contains(MADE) && !text.contains("flag"),
            "{id}: {text}"
        );
    }
}
