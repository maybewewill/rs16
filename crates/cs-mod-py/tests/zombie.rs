//! `PlayerClass(model="zombie")`, the zombie that comes with the server, as a player with the
//! original client sees and hears it.

mod bench;
mod plain;

use std::path::Path;
use std::sync::Arc;

use bench::logged;
use cs_engine::ServerAssets;
use cs_engine::walk_game::buttons::IN_ATTACK;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::messages::SvcMessage;
use plain::Bench;

const PLUGIN: &str = r#"
from cs16 import mod, PlayerClass, Skins

@mod.info(id="zombie", version="1", permissions=["entities", "messages", "commands", "timers"])
def _meta():
    pass

zombie = PlayerClass("Zombie", health=1500, speed=275,
                     model="zombie", weapons=[])
quiet = PlayerClass("Quiet", health=1500, model="zombie", voice=100)
deep = PlayerClass("Deep", health=1500, voice=80)
deepest = PlayerClass("Deepest", health=1500, voice=1)
skins = Skins("/skins")
skins.add("Zombie", model="zombie")

@mod.chat_command("/be")
def be(player, args):
    {"zombie": zombie, "quiet": quiet, "deep": deep, "deepest": deepest}[args].give(player)

@mod.chat_command("/skin")
def skin(player, args):
    skins.choose(player, "Zombie")

@mod.chat_command("/model")
def model(player, args):
    player.chat(f"model {player.model}")

# The other one stands in front of the player.
@mod.chat_command("/face")
def face(player, args):
    for p in mod.players():
        if p.name != player.name:
            x, y, z = player.origin
            p.set_origin((x + float(args), y, z))

@mod.chat_command("/leap")
def leap(player, args):
    player.chat(f"leap {player.leap(100, 500)}")

@mod.chat_command("/slay")
def slay(player, args):
    player.slay()
"#;

/// The server has its own models and no other files.
fn files() -> ServerAssets {
    let own = cs_mod_host::own_models();
    let read = move |name: &str| own.iter().find(|f| f.0 == name).map(|f| f.1.clone());
    ServerAssets {
        model_loader: Some(Arc::new(read)),
        ..ServerAssets::default()
    }
}

/// The server has this file, too.
fn files_and(place: &'static str, file: Vec<u8>) -> ServerAssets {
    let own = files().model_loader.unwrap();
    ServerAssets {
        model_loader: Some(Arc::new(move |name: &str| match name == place {
            true => Some(file.clone()),
            false => own(name),
        })),
        ..ServerAssets::default()
    }
}

fn load(host: &mut ServerModHost, plugin: &str) {
    host.load_python_source("zombie", "zombie.py", plugin, None)
        .unwrap();
}

/// Two players in two teams.
fn start(files: ServerAssets) -> Bench {
    start_with(files, Some(PLUGIN))
}

fn start_with(files: ServerAssets, plugin: Option<&str>) -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    if let Some(plugin) = plugin {
        load(&mut host, plugin);
    }
    let configs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    let mut b = Bench::on_map(host, &[], files, bench::walls(), &configs);
    join(&mut b);
    b
}

fn join(b: &mut Bench) {
    for line in ["mp_freezetime 0", "mp_autoteambalance 0", "mp_limitteams 0"] {
        let _ = b.server.console_command(line);
    }
    b.join("Shooter", 1, false);
    b.join("Target", 2, false);
    // The round starts anew once both teams have a player.
    b.run(6.0);
}

/// The same players on the next map.
fn next_map(b: &mut Bench) {
    for player in &mut b.players {
        player.probe.send_stringcmd("dropclient");
    }
    b.run(0.2);
    b.players.clear();
    b.server.change_map(bench::walls());
    join(b);
}

/// The body of the second player and what they have in their hand, as the first one sees them,
/// and their knife as they see it themselves.
fn looks(b: &Bench) -> [String; 3] {
    let seen = &b.players[0].probe.entities()[&2];
    let (body, hand) = (seen.modelindex, seen.weaponmodel);
    let view = b.players[1].probe.client_data().unwrap().viewmodel;
    [body, hand, view as u16].map(|index| match index {
        0 => "nothing".to_string(),
        index => listed(b, 2, index),
    })
}

/// The render effect and colour of the second player.
fn glow(b: &Bench) -> (u8, [u8; 3]) {
    let seen = &b.players[0].probe.entities()[&2];
    (seen.renderfx, seen.rendercolor)
}

const ZOMBIE: [&str; 3] = [
    "models/player/zombie_torn/zombie_torn.mdl",
    "nothing",
    "models/v_zombie_torn.mdl",
];
const MAN: [&str; 3] = [
    "models/player/urban/urban.mdl",
    "models/p_knife.mdl",
    "models/v_knife.mdl",
];
/// `kRenderFxGlowShell`
const GREEN: (u8, [u8; 3]) = (19, [80, 255, 80]);
const NO_GLOW: (u8, [u8; 3]) = (0, [0, 0, 0]);

/// The names of the files of the original client's list: `res_type` 0 is a sound, 2 a model.
fn listed(b: &Bench, res_type: u8, index: u16) -> String {
    let resources = b.players[0].probe.core().resources();
    let needed = resources.needed().iter().map(|n| &n.entry);
    let mut all = resources.on_hand().iter().chain(needed);
    let found = all.find(|r| r.res_type == res_type && r.index == index);
    found.map_or_else(String::new, |r| r.filename.clone())
}

/// Lets time pass, and tells what the first player heard of the second one, with the pitch.
fn heard(b: &mut Bench, seconds: f64) -> Vec<(String, u8)> {
    let mut sounds = Vec::new();
    for _ in 0..(seconds * 100.0) as u32 {
        for (at, p) in b.players.iter_mut().enumerate() {
            p.probe.queue_cmd(GoldSrcUserCmd {
                msec: 10,
                buttons: p.buttons,
                viewangles: p.angles.into(),
                ..GoldSrcUserCmd::default()
            });
            p.probe.pump(b.now);
            for msg in p.probe.messages() {
                if let SvcMessage::Sound(sound) = msg
                    && (at, sound.entity) == (0, 2)
                {
                    sounds.push((sound.sound_index, sound.pitch));
                }
            }
            p.probe.clear_messages();
        }
        b.now += 0.01;
        b.server.frame(&mut b.net, b.now);
    }
    let named = |(index, pitch)| (listed(b, 0, index), pitch);
    sounds.into_iter().map(named).collect()
}

/// The pitches of the sounds with these words in their names.
fn pitches(sounds: &[(String, u8)], words: &[&str]) -> Vec<u8> {
    let named = sounds
        .iter()
        .filter(|s| words.iter().any(|w| s.0.contains(w)));
    named.map(|s| s.1).collect()
}

const CRIES: &[&str] = &["player/die", "player/death"];
const PAIN: &[&str] = &["player/bhit_flesh", "player/headshot"];

fn low(pitches: &[u8]) -> bool {
    !pitches.is_empty() && pitches.iter().all(|p| (55..=65).contains(p))
}

#[test]
fn the_zombie_has_its_body_and_claws_and_no_knife() {
    let mut b = start(files());
    b.send(1, "say /be zombie");
    b.run(1.0);
    b.expect(1, "say /model", "chat", "model zombie");
    assert_eq!(looks(&b), ZOMBIE);
    assert_eq!(glow(&b), NO_GLOW);
}

#[test]
fn a_zombie_whose_files_come_with_the_next_map_glows_and_has_a_knife() {
    let mut b = start_with(files(), None);
    load(&mut b.server.game_mut().host, PLUGIN);
    b.run(0.2);
    b.send(1, "say /be zombie");
    b.run(1.0);
    assert_eq!(looks(&b), MAN);
    assert_eq!(glow(&b), GREEN);
    next_map(&mut b);
    b.send(1, "say /be zombie");
    b.run(1.0);
    assert_eq!(looks(&b), ZOMBIE);
    assert_eq!(glow(&b), NO_GLOW);
}

const WEAR: &str = r#"
from cs16 import mod

@mod.info(id="zombie", version="1", permissions=["entities", "messages", "commands"])
def _meta():
    pass

@mod.chat_command("/wear")
def wear(player, args):
    player.set_model(args)

@mod.chat_command("/become")
def become(player, args):
    player.model = args

@mod.chat_command("/model")
def model(player, args):
    player.chat(f"model {player.model}")
"#;

#[test]
fn a_model_set_by_hand_waits_for_the_map_on_which_the_players_have_it() {
    for command in ["/wear", "/become"] {
        let mut b = start_with(files(), Some(WEAR));
        let ((), lines) = logged(|| {
            for _ in 0..3 {
                b.send(1, &format!("say {command} zombie"));
                b.run(0.5);
            }
        });
        let told = lines.iter().filter(|l| l.contains("the model `zombie`"));
        assert_eq!(told.count(), 1, "{lines:#?}");
        b.expect(1, "say /model", "chat", "model urban");
        assert_eq!(looks(&b)[0], MAN[0]);
        next_map(&mut b);
        b.send(1, &format!("say {command} zombie"));
        b.run(0.5);
        b.expect(1, "say /model", "chat", "model zombie");
        assert_eq!(looks(&b)[0], ZOMBIE[0]);
    }
}

#[test]
fn a_server_keeps_its_own_player_model_zombie() {
    const OWN: &str = "models/player/zombie/zombie.mdl";
    let player = cs_mod_host::own_models().remove(0).1;
    let of_half_life = b"IDST with other movements".to_vec();
    for (file, body) in [(player, OWN), (of_half_life, ZOMBIE[0])] {
        for command in ["/be zombie", "/skin"] {
            let mut b = start(files_and(OWN, file.clone()));
            b.send(1, &format!("say {command}"));
            b.run(1.0);
            let seen = looks(&b);
            assert_eq!(seen[0], body, "{command}");
            // Only the zombie of the server has claws.
            let hands: &[&str] = match (command, body == OWN) {
                ("/skin", _) => &["models/p_usp.mdl", "models/v_usp.mdl"],
                (_, true) => &MAN[1..],
                (_, false) => &ZOMBIE[1..],
            };
            assert_eq!(&seen[1..], hands, "{command}");
            assert_eq!(glow(&b), NO_GLOW, "{command}");
        }
        // The plugin that sets it offers a file of the server itself.
        if body == OWN {
            let mut b = start_with(files_and(OWN, file), Some(WEAR));
            b.send(1, "say /wear zombie");
            b.expect(1, "say /model", "chat", "model zombie");
        }
    }
}

#[test]
fn no_plugin_has_the_name_of_the_servers_own_models() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    let id = cs_mod_host::OWN_MODELS_ID;
    let plugin = PLUGIN.replace("id=\"zombie\"", &format!("id=\"{id}\""));
    let answer = host.load_python_source(id, "own.py", &plugin, None);
    let why = answer.unwrap_err();
    assert!(why.contains("belongs to the models of the server"), "{why}");
}

#[test]
fn a_zombie_cries_lower_than_a_player() {
    for (class, voice) in [("zombie", 60), ("quiet", 100), ("", 100), ("deepest", 1)] {
        let mut b = start(files());
        if !class.is_empty() {
            b.send(1, &format!("say /be {class}"));
        }
        b.send(0, "say /face 60");
        b.players[0].buttons = IN_ATTACK;
        let pain = pitches(&heard(&mut b, 0.4), PAIN);
        b.players[0].buttons = 0;
        b.players[1].probe.send_stringcmd("say /slay");
        let death = pitches(&heard(&mut b, 0.3), CRIES);
        if voice == 60 {
            assert!(low(&pain) && low(&death), "{class}: {pain:?} {death:?}");
        } else {
            assert!(!pain.is_empty() && !death.is_empty(), "{class}");
            let all = [pain, death].concat();
            assert!(all.iter().all(|p| *p == voice), "{class}: {all:?}");
        }
    }
}

#[test]
fn a_zombie_groans_now_and_then() {
    let mut b = start(files());
    b.send(1, "say /be zombie");
    b.send(0, "say /face 100");
    let groans = pitches(&heard(&mut b, 60.0), CRIES);
    assert!((5..=12).contains(&groans.len()), "{groans:?}");
    assert!(low(&groans), "{groans:?}");
    // Others say nothing.
    b.send(1, "say /be quiet");
    assert!(pitches(&heard(&mut b, 15.0), CRIES).is_empty());
}

#[test]
fn a_zombie_growls_when_it_leaps() {
    let mut b = start(files());
    for (class, voice) in [("quiet", None), ("zombie", Some(()))] {
        b.send(1, &format!("say /be {class}"));
        b.run(1.0);
        b.players[1].probe.send_stringcmd("say /leap");
        let growl = pitches(&heard(&mut b, 0.3), CRIES);
        assert_eq!(growl.len(), voice.iter().count(), "{class}");
        // Lower still than the other cries.
        assert!(growl.iter().all(|p| (40..55).contains(p)), "{growl:?}");
        // It is still in the air.
        b.run(0.5);
        b.expect(1, "say /leap", "chat", "leap False");
        b.run(1.5);
    }
}

#[test]
fn without_the_file_a_zombie_looks_like_a_player() {
    let nothing = ServerAssets {
        model_loader: Some(Arc::new(|_: &str| None)),
        ..ServerAssets::default()
    };
    let (mut b, lines) = logged(|| start(nothing));
    let missing = "the server has no file models/player/zombie_torn/zombie_torn.mdl";
    let told = lines.iter().filter(|l| l.contains(missing)).count();
    assert_eq!(told, 3, "one line for each class and skin: {lines:#?}");
    b.send(1, "say /be zombie");
    b.run(1.0);
    b.expect(1, "say /model", "chat", "model urban");
    assert_eq!(looks(&b), MAN);
    assert_eq!(glow(&b), GREEN);
}
