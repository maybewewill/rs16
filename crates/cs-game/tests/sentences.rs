//! What speaks by the names of `sound/sentences.txt`: the loudspeaker, a sentence as the sound of
//! an `ambient_generic`, and doors that are locked.

mod common;

use common::{Bench, entity, stub_spawns};
use cs_assets::bsp::{BspMap, Entity};
use cs_assets::test_maps;
use cs_engine::{EngineApi, GameDll, Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_game::entity::UseType;
use cs_game::player::Team;
use cs_game::targets::fire_targets;
use cs_proto48::delta::{DeltaRegistry, GoldSrcUserCmd};
use cs_proto48::messages::{SND_FL_SENTENCE, SND_FL_STOP, SvcMessage};
use cs_transport::LoopbackHub;
use cs_vfs::Vfs;
use glam::Vec3;

/// Numbers 0 to 5.
const SENTENCES: &str = "\
// comments do not count\r\n\
HELLO vox/hello\r\n\
NA0 access denied\r\n\
NA1 go away\r\n\
C1A0_0 (p95) one\r\n\
C1A0_1 (p95) two\r\n\
C1A0_2 (p95) three\r\n";

fn bench(things: Vec<Entity>) -> Bench {
    let file = ("sound/sentences.txt".to_string(), SENTENCES.into());
    let mut game = CsGame::new();
    game.load_motd(&Vfs::from_memory([file]));
    let map = ServerMap::stub_with_entities("test", [stub_spawns(), things].concat());
    let cfg = ServerConfig {
        max_clients: 2,
        max_edicts: 256,
        ..ServerConfig::default()
    };
    let mut b = Bench::with_game(map, cfg, &[], true, &[], game);
    b.probe.clear_messages();
    b
}

/// `(channel, sentence, volume, attenuation, pitch)` of what was said on an entity since the last
/// call, as the bytes on the wire. `SV_BuildSoundMsg` (hw.dll `0x10206E40`) sends the volume times 255
/// and the attenuation times 64, cut to a whole number.
fn said(b: &mut Bench) -> Vec<(u8, u16, u8, f32, u8)> {
    let said = b.probe.messages().iter().filter_map(|m| match m {
        SvcMessage::Sound(s) if u32::from(s.flags) & SND_FL_SENTENCE != 0 => {
            let attenuation = s.attenuation * 64.0;
            Some((s.channel, s.sound_index, s.volume, attenuation, s.pitch))
        }
        _ => None,
    });
    let said = said.collect();
    b.probe.clear_messages();
    said
}

/// `CSpeaker::SpeakerThink` (mp.dll `0x100AE020`): the first time 5 to 15 s after the start, then
/// every 15 to 135 s, each sentence of the group once before one comes again.
#[test]
fn a_speaker_says_the_sentences_of_its_group_now_and_then() {
    let mut b = bench(vec![entity(&[
        ("classname", "speaker"),
        ("preset", "1"),
        ("health", "7"),
    ])]);
    let mut times = Vec::new();
    let mut numbers = Vec::new();
    while numbers.len() < 6 {
        b.step(10);
        for (channel, number, volume, attenuation, pitch) in said(&mut b) {
            // `health * 0.1`, 0.3 and 100.
            assert_eq!((channel, volume, attenuation, pitch), (2, 178, 19.0, 100));
            times.push(b.now);
            numbers.push(number);
        }
        assert!(b.now < 700.0, "only {numbers:?} by now");
    }
    assert!((5.0..16.5).contains(&times[0]), "{times:?}");
    for pair in times.windows(2) {
        let wait = pair[1] - pair[0];
        assert!((14.8..135.3).contains(&wait), "{times:?}");
    }
    for round in numbers.chunks_mut(3) {
        round.sort_unstable();
        assert_eq!(round, [3, 4, 5]);
    }
}

/// `SpeakerThink` does not ask whether anybody is there, and `SV_Frame` (hw.dll `0x1020A660`) moves
/// a server with more than one place on without players: the turns of a group go on unheard.
#[test]
fn a_speaker_talks_on_an_empty_server_too() {
    let speaker = entity(&[("classname", "speaker"), ("message", "NA"), ("health", "5")]);
    let map = ServerMap::stub_with_entities("test", [stub_spawns(), vec![speaker]].concat());
    let mut game = CsGame::new();
    let file = ("sound/sentences.txt".to_string(), SENTENCES.into());
    game.load_motd(&Vfs::from_memory([file]));
    let cfg = ServerConfig {
        max_clients: 2,
        max_edicts: 256,
        ..ServerConfig::default()
    };
    let deltas = DeltaRegistry::cs16_default();
    let mut server = Server::new(cfg, map, game, deltas, common::probe_cvars());
    let mut hub = LoopbackHub::new();
    let next = |server: &Server<CsGame>| {
        let mut things = server.edicts().iter_live();
        let (_, speaker) = things.find(|(_, e)| e.vars.classname == "speaker").unwrap();
        speaker.vars.nextthink
    };
    for frame in 1..=1600 {
        server.frame(&mut hub, f64::from(frame) * 0.01);
    }
    // It has spoken once, at 5 to 15 s, and will again 15 to 135 s after that.
    let due = next(&server);
    assert!((20.0..151.0).contains(&due), "{due}");
}

/// One that starts silent waits for its use, one with a single sentence says it once, and a group
/// that is not in the file makes no sound.
#[test]
fn a_speaker_is_switched_and_may_have_one_sentence_or_an_unknown_group() {
    let speaker = |name, message| {
        entity(&[
            ("classname", "speaker"),
            ("targetname", name),
            ("message", message),
            ("health", "10"),
            ("spawnflags", "1"),
        ])
    };
    let mut b = bench(vec![speaker("once", "!hello"), speaker("nobody", "WILD")]);
    b.step(2000);
    let ambient = |b: &mut Bench| {
        let messages = b.probe.messages();
        let list = messages.iter().filter_map(|m| match m {
            SvcMessage::SpawnStaticSound(s) => {
                Some((s.sound_index, s.flags, s.volume, s.attenuation, s.pitch))
            }
            _ => None,
        });
        let list: Vec<_> = list.collect();
        b.probe.clear_messages();
        list
    };
    assert!(b.probe.messages().iter().all(|m| !is_sound(m)));
    b.run(|game, eng| {
        for name in ["once", "nobody"] {
            fire_targets(
                game.state_mut(),
                eng,
                name,
                None,
                None,
                UseType::Toggle,
                0.0,
            );
        }
    });
    b.step(2000);
    let hello = (0, SND_FL_SENTENCE as u8, 255, 19, 100);
    assert_eq!(ambient(&mut b), [hello]);
    assert!(b.probe.messages().iter().all(|m| !is_sound(m)));
}

/// `UTIL_EmitAmbientSound` (`0x100B81B0`): the sentence as the sound of an `ambient_generic`.
#[test]
fn an_ambient_sound_may_be_a_sentence() {
    let ambient = |name, message| {
        entity(&[
            ("classname", "ambient_generic"),
            ("targetname", name),
            ("message", message),
            ("health", "10"),
            // Everywhere, silent at the start, not looping.
            ("spawnflags", "49"),
        ])
    };
    let mut b = bench(vec![ambient("known", "!NA1"), ambient("unknown", "!NA7")]);
    b.run(|game, eng| {
        for name in ["known", "unknown"] {
            fire_targets(
                game.state_mut(),
                eng,
                name,
                None,
                None,
                UseType::Toggle,
                0.0,
            );
        }
    });
    b.step(5);
    let messages = b.probe.messages();
    let started = messages.iter().filter_map(|m| match m {
        SvcMessage::SpawnStaticSound(s) if u32::from(s.flags) & SND_FL_STOP == 0 => {
            Some((s.sound_index, u32::from(s.flags), s.volume))
        }
        _ => None,
    });
    assert_eq!(started.collect::<Vec<_>>(), [(2, SND_FL_SENTENCE, 255)]);
}

fn is_sound(m: &SvcMessage) -> bool {
    matches!(m, SvcMessage::Sound(s) if u32::from(s.flags) & SND_FL_SENTENCE != 0)
}

fn touch_door(game: &mut CsGame, eng: &mut EngineApi<'_>) {
    let door = eng.find_by_classname(None, "func_door").expect("the door");
    let player = eng.client_edict(0);
    game.touch(eng, door, player);
}

/// `PlayLockSounds` (`0x1006E7C0`): the sentences of the group one after the other, 6 s apart and
/// none twice, and the sound at a quarter of its volume beside them.
#[test]
fn a_locked_door_says_so_until_it_has_said_everything() {
    let mut b = bench(vec![entity(&[
        ("classname", "func_door"),
        ("targetname", "vault"),
        ("origin", "300 300 0"),
        ("locked_sound", "2"),
        ("locked_sentence", "1"),
    ])]);
    b.run(|game, eng| {
        game.client_put_in_server(eng, 0);
        assert!(game.spawn_player(eng, 0, Team::Ct, 0));
    });
    b.step(100);
    b.probe.clear_messages();
    let button = b.run(|_, eng| eng.sound_index("buttons/button2.wav").expect("precached"));
    let mut heard = Vec::new();
    for _ in 0..4 {
        b.run(|game, eng| {
            touch_door(game, eng);
            touch_door(game, eng);
        });
        b.step(5);
        let volumes = b.probe.messages().iter().filter_map(|m| match m {
            SvcMessage::Sound(s) if s.channel == 3 && s.sound_index == button => Some(s.volume),
            _ => None,
        });
        let volumes: Vec<_> = volumes.collect();
        heard.push((said(&mut b), volumes));
        b.step(620);
        b.probe.clear_messages();
    }
    // 0.85, `ATTN_NORM` (0.8) and 100.
    let sentence = |number| vec![(2, number, 216, 51.0, 100)];
    assert_eq!(heard[0], (sentence(1), vec![63]));
    assert_eq!(heard[1], (sentence(2), vec![63]));
    // The third time it finds out that the last one was the last.
    assert_eq!(heard[2], (sentence(2), vec![63]));
    assert_eq!(heard[3], (vec![], vec![255]));
}

/// `ButtonActivate` (`0x1005AEC0`) of a locked button: the same as a door, but its sound comes again
/// after half a second.
#[test]
fn a_locked_button_says_so_too() {
    let mut b = bench(vec![
        entity(&[("classname", "multisource"), ("targetname", "power")]),
        entity(&[
            ("classname", "func_button"),
            ("master", "power"),
            ("locked_sound", "2"),
            ("locked_sentence", "1"),
        ]),
        // Without anything that fires it a `multisource` is on.
        entity(&[("classname", "func_button"), ("target", "power")]),
    ]);
    b.step(20);
    let sound = b.run(|_, eng| eng.sound_index("buttons/button2.wav").expect("precached"));
    let press = |b: &mut Bench| {
        b.probe.clear_messages();
        b.run(|game, eng| {
            let button = eng
                .find_by_classname(None, "func_button")
                .expect("a button");
            let player = eng.client_edict(0);
            game.test_use_entity_by(eng, button, player);
        });
        b.step(5);
        let sounds = b.probe.messages().iter().filter_map(|m| match m {
            SvcMessage::Sound(s) if s.channel == 3 && s.sound_index == sound => {
                Some((s.volume, s.attenuation * 64.0, s.pitch))
            }
            _ => None,
        });
        let sounds: Vec<_> = sounds.collect();
        (said(b), sounds)
    };
    let quiet = vec![(63, 51.0, 100)];
    assert_eq!(press(&mut b), (vec![(2, 1, 216, 51.0, 100)], quiet));
    b.step(60);
    assert_eq!(press(&mut b), (vec![], vec![(255, 51.0, 100)]));
}

/// The map made for listening, with the numbers measured on it in the original game (a listen server
/// that got the same commands): each voice is a straight walk from the start, and is heard with this
/// channel, volume, attenuation and pitch.
#[test]
fn every_voice_of_the_made_map_is_the_one_of_the_original() {
    const NAMES: [&str; 8] = ["NA0", "NA1", "ND0", "EA0", "ED0", "DR0", "WE0", "BA_HELLO0"];
    let lines = NAMES.map(|name| format!("{name} vox/hello\r\n")).concat();
    let mut game = CsGame::new();
    game.load_motd(&Vfs::from_memory([(
        "sound/sentences.txt".into(),
        lines.into(),
    )]));
    let bytes = test_maps::voices().compile();
    let bsp = BspMap::parse("de_voices", &bytes, &Vfs::from_memory([])).expect("a map");
    let map = ServerMap::from_bsp("de_voices", &bytes, bsp.into()).expect("a map");
    let cfg = ServerConfig {
        max_clients: 2,
        ..ServerConfig::default()
    };
    let mut b = Bench::with_game(map, cfg, &[], true, &[], game);
    let clicks = b.run(|game, eng| {
        game.client_put_in_server(eng, 0);
        assert!(game.spawn_player(eng, 0, Team::Ct, 0));
        game.end_freeze_period(eng);
        ["button2", "button3"].map(|name| {
            let index = eng.sound_index(&format!("buttons/{name}.wav"));
            (index.expect("precached"), name)
        })
    });
    b.step(20);
    // Walks from the start until something is in the way, presses use twice and walks on: how far
    // that was, and what was heard.
    let mut walk = |yaw: f32| {
        b.run(|_, eng| {
            let player = eng.client_edict(0);
            eng.set_origin(player, Vec3::new(0.0, 0.0, 37.0));
            eng.ent_mut(player).expect("the player").velocity = Vec3::ZERO;
        });
        b.step(5);
        b.probe.clear_messages();
        for frame in 0..700 {
            b.probe.queue_cmd(GoldSrcUserCmd {
                msec: 10,
                viewangles: Vec3::new(0.0, yaw, 0.0),
                forwardmove: 400.0,
                buttons: if [360, 500].contains(&frame) { 32 } else { 0 },
                ..Default::default()
            });
            b.step(1);
        }
        let at = b.run(|_, eng| eng.ent(eng.client_edict(0)).expect("the player").origin);
        let name = |index: u16, flags: u32| {
            if flags & SND_FL_STOP != 0 {
                None
            } else if flags & SND_FL_SENTENCE != 0 {
                Some(NAMES[usize::from(index)])
            } else {
                clicks.iter().find(|c| c.0 == index).map(|c| c.1)
            }
        };
        let heard = b.probe.messages().iter().filter_map(|m| match m {
            SvcMessage::Sound(s) => Some((
                name(s.sound_index, s.flags.into())?,
                Some(s.channel),
                s.volume,
                s.attenuation * 64.0,
                s.pitch,
            )),
            SvcMessage::SpawnStaticSound(s) => Some((
                name(s.sound_index, s.flags.into())?,
                None,
                s.volume,
                f32::from(s.attenuation),
                s.pitch,
            )),
            _ => None,
        });
        (at.truncate().length(), heard.collect::<Vec<_>>())
    };
    let says = |name| (name, Some(2), 216, 51.0, 100);
    let clicks = |name, volume| (name, Some(3), volume, 51.0, 100);
    // The second time comes within the 6 s of a sentence.
    let lock = |click, name| vec![clicks(click, 63), says(name), clicks(click, 255)];
    let places = [
        (0.0, 484.0, lock("button2", "NA0")),
        (90.0, 484.0, lock("button2", "ND0")),
        (180.0, 484.0, lock("button3", "EA0")),
        (270.0, 484.0, lock("button3", "ED0")),
        (45.0, 690.0, vec![("BA_HELLO0", None, 178, 80.0, 100); 2]),
        (135.0, 690.0, vec![("DR0", Some(2), 127, 19.0, 100)]),
        (225.0, 690.0, vec![("WE0", Some(2), 255, 19.0, 100)]),
    ];
    for (yaw, far, voices) in places {
        let (at, mut heard) = walk(yaw);
        assert!((at - far).abs() < 2.0, "yaw {yaw}: {at} units");
        // The speakers also talk by themselves, now and then.
        if ["DR0", "WE0"].contains(&voices[0].0) {
            assert!(heard.contains(&voices[0]), "yaw {yaw}: {heard:?}");
            continue;
        }
        heard.retain(|h| !["DR0", "WE0"].contains(&h.0));
        assert_eq!(heard, voices, "yaw {yaw}");
    }
}
