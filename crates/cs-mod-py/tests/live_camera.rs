//! `Camera`: the view of a player on a way.

mod bench;
mod plain;

use bench::wasm::{go_plugin, host_with_wasm, rust_plugin};
use bench::{Bench, host_with, plugin, said};
use cs_engine::ServerAssets;
use cs_mod_py::attach_python_runtime;
use plain::seen;

const CAMERA: &str = r#"
from cs16 import Camera
camera = Camera()

@camera.on_end
def end(player):
    note(f"end{len(mod.entities('info_target'))}")

def look():
    for e in mod.entities("info_target"):
        x, y, z = e.origin
        a, b, c = e.angles
        note(f"{round(x)},{round(y)},{round(z)}>{round(a)},{round(b)}")
"#;

#[test]
fn it_flies_and_ends() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    note(f"{camera.stop(p)}")
    camera.fly(p, [(5, 5, 5)], 9)
    way = [(0, 0, 100), (100, 0, 100), (200, 0, 100)]
    note(f"{camera.fly(p, way, 1, look_at=(100, 0, 0))}")

@mod.timer(2.5, repeat=False)
def middle():
    look()

@mod.timer(3.5, repeat=False)
def again():
    p = mod.players()[0]
    camera.fly(p, [(0, 0, 100), (0, 100, 100)], 0.2, loop=True)

@mod.timer(4.5, repeat=False)
def stop():
    note(f"{len(mod.entities('info_target'))} {camera.stop(mod.players()[0])}")
    look()
"#;
    let told = said(&[("camera", &format!("{CAMERA}{body}"))], 1, 5.0).remove(0);
    assert_eq!(told, "False True 100,0,100>90,0 end0 1 True");
}

#[test]
fn nonsense_is_refused() {
    let body = r#"
def refused(call, why):
    try:
        call()
        note("done")
    except ValueError as e:
        note("ok" if why in str(e) else str(e))

@mod.timer(2.0, repeat=False)
def start():
    p = mod.players()[0]
    refused(lambda: Camera(), "a camera `camera` already")
    refused(lambda: camera.fly(p, [], 1), "1 to 64 places")
    refused(lambda: camera.fly(p, [(0, 0, 0)], 0), "0.05")
    refused(lambda: camera.fly(p, [(0, 0, 0)], 1, look_at="x"), "three numbers")
    refused(lambda: camera.fly(20, [(0, 0, 0)], 1), "a player who is in the game")
"#;
    let told = said(&[("camera", &format!("{CAMERA}{body}"))], 1, 2.5).remove(0);
    assert_eq!(told, ["ok"; 5].join(" "));
}

/// The original client gets the view, and has its own back in the end and when the plugin goes.
#[test]
fn a_player_sees_it() {
    let mut host = host_with(&[("other", &plugin("other", ""))]);
    attach_python_runtime(&mut host);
    let example = ["mods/examples/camera.py"];
    let mut b = plain::Bench::with_host(host, &example, ServerAssets::default());
    let who = b.join("Admin", 1, false);
    let own = format!("view: {}", who + 1);
    for ends in ["alone", "with /look", "with the plugin"] {
        b.players[who].seen.clear();
        b.send(who, "say /look");
        let views = seen(&b, who, "view").len();
        assert_eq!(views, 1, "{ends}");
        assert!(seen(&b, who, "view")[0] != own, "{ends}");
        match ends {
            "alone" => b.run(9.0),
            "with /look" => b.send(who, "say /look"),
            _ => {
                assert!(b.server.game_mut().host.unload_mod("example_camera"));
                b.run(0.2);
            }
        }
        assert_eq!(seen(&b, who, "view").last(), Some(&own.as_str()), "{ends}");
        let told = !seen(&b, who, "chat").concat().contains("own eyes");
        assert_eq!(told, ends != "alone", "{ends}");
    }
    b.finish();
}

/// The flight goes on when the game goes back, and ends with the player's own view.
#[test]
fn it_flies_on_when_the_game_goes_back() {
    let body = r#"
from cs16 import Camera, Rewind
camera = Camera()
past = Rewind(seconds=10)

@mod.chat_command("/fly")
def fly(player, args):
    camera.fly(player, [(0, 0, 100), (300, 0, 100)], 4)

@mod.chat_command("/back")
def back(player, args):
    player.chat(f"went back {past.back(1, speed=4) >= 1}")

@mod.chat_command("/there")
def there(player, args):
    player.chat(f"cameras {[round(e.origin[2]) for e in mod.entities('info_target')]}")

@camera.on_end
def end(player):
    player.chat(f"landed {len(mod.entities('info_target'))}")
"#;
    let host = host_with(&[("camera", &plugin("camera", body))]);
    let mut b = plain::Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Tester", 1, false);
    b.run(2.0);
    b.send(who, "say /fly");
    b.run(1.5);
    b.expect(who, "say /back", "chat", "went back True");
    b.run(1.0);
    b.expect(who, "say /there", "chat", "cameras [100]");
    b.run(3.0);
    b.expect_seen(who, "the flight", "chat", "landed 0");
    let own = format!("view: {}", who + 1);
    assert_eq!(seen(&b, who, "view").last(), Some(&own.as_str()));
    b.finish();
}

/// `fixtures/classes_rs` and `fixtures/classes_go`.
#[test]
fn rust_and_go_plugins_have_cameras() {
    for (id, wasm) in [
        ("classes_rs", rust_plugin("classes_rs")),
        ("classes_go", go_plugin("classes_go")),
    ] {
        let permissions = r#""timers", "storage", "entities", "messages", "menus""#;
        let mut b = Bench::with_host(host_with_wasm(id, permissions, wasm));
        b.add_bots(1);
        b.run(4.0);
        assert!(b.active(id));
        assert_eq!(b.stored(id, "camera").unwrap(), "true end ", "{id}");
    }
}
