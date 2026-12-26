//! Who hears whose voice: the flags of a player and the word for two of them.

mod bench;
mod plain;

use bench::plugin;
use cs_engine::ServerAssets;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::{Bench, console_line};

const VOICES: &str = r#"
@mod.console_command("voice")
def voice(p, args):
    p.voice = int(args[0])
    note(f"{p.voice}")

@mod.console_command("pair")
def pair(p, args):
    word = args[0]
    one, two = mod.players()
    if word == "held":
        one.set_hears(two, False)
        return
    one.let_hear(two, {"yes": True, "no": False, "rules": None}[word])

@mod.console_command("wrong")
def wrong(p, args):
    try:
        p.voice = 8
    except ValueError:
        note("refused")
"#;

#[test]
fn a_plugin_decides_who_hears_whom() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("voices", "voices.py", &plugin("voices", VOICES), None)
        .unwrap();
    let amxx = include_bytes!("fixtures/voice.amxx");
    host.load_amxx_plugin("voice.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    // In two teams: by the rules they do not hear each other.
    let one = b.join("One", 1, false);
    let two = b.join("Two", 2, false);
    for who in [one, two] {
        b.send(who, "VModEnable 1");
    }
    let heard = |b: &mut Bench, does: &[(usize, &str)]| {
        for (who, command) in does {
            b.send(*who, command);
        }
        b.run(0.4);
        b.send(one, "who");
        console_line(b, one)
    };
    // First whether One hears Two, then the other way round.
    assert_eq!(heard(&mut b, &[]), "00");
    assert_eq!(heard(&mut b, &[(two, "voice 2")]), "10", "Two to all");
    assert_eq!(heard(&mut b, &[(two, "voice 6")]), "11", "and hears all");
    assert_eq!(heard(&mut b, &[(one, "voice 1")]), "10", "One is muted");
    assert_eq!(heard(&mut b, &[(one, "pair no")]), "00", "the pair first");
    assert_eq!(heard(&mut b, &[(one, "pair rules")]), "10");
    assert_eq!(heard(&mut b, &[(one, "pair held")]), "00", "it lasts");
    assert_eq!(heard(&mut b, &[(one, "pair rules")]), "10");
    // The mute of the client itself goes before a pair.
    assert_eq!(heard(&mut b, &[(one, "pair yes")]), "10");
    let mute = |b: &mut Bench, mask| b.players[one].probe.core_mut().voice_bans_changed(mask);
    mute(&mut b, 2);
    b.run(0.3);
    assert_eq!(heard(&mut b, &[]), "00");
    mute(&mut b, 0);
    b.run(0.3);
    assert_eq!(heard(&mut b, &[]), "10");
    assert_eq!(heard(&mut b, &[(one, "pair rules")]), "10");
    assert_eq!(heard(&mut b, &[(two, "shut")]), "00", "the AMXX plugin");
    assert_eq!(heard(&mut b, &[(two, "free"), (one, "voice 0")]), "00");
    let _ = b.server.console_command("sv_alltalk 1");
    assert_eq!(heard(&mut b, &[]), "11");
    b.send(one, "wrong");
    let said = b.server.game().host.stored("voices").unwrap()["said"].clone();
    assert!(said.ends_with("refused "), "{said}");
    b.finish();
}
