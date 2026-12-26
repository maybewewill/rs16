//! What speaks by the names of `sound/sentences.txt`: the loudspeaker, a sentence as the sound of
//! an `ambient_generic`, and doors that are locked.

mod common;

use common::{Bench, entity, stub_spawns};
use cs_assets::bsp::Entity;
use cs_engine::{EngineApi, GameDll, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_game::entity::UseType;
use cs_game::player::Team;
use cs_game::targets::fire_targets;
use cs_proto48::messages::{SND_FL_SENTENCE, SND_FL_STOP, SvcMessage};
use cs_vfs::Vfs;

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

/// `(channel, sentence, volume, attenuation)` of what was said on an entity since the last call.
fn said(b: &mut Bench) -> Vec<(u8, u16, u8, f32)> {
    let said = b.probe.messages().iter().filter_map(|m| match m {
        SvcMessage::Sound(s) if u32::from(s.flags) & SND_FL_SENTENCE != 0 => {
            Some((s.channel, s.sound_index, s.volume, s.attenuation))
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
        for (channel, number, volume, attenuation) in said(&mut b) {
            assert_eq!((channel, volume), (2, 178));
            assert!((attenuation - 0.3).abs() < 0.02, "{attenuation}");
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
            SvcMessage::SpawnStaticSound(s) => Some((s.sound_index, s.flags)),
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
    assert_eq!(ambient(&mut b), [(0, SND_FL_SENTENCE as u8)]);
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
    let sentence = |number| vec![(2, number, 216, 0.796_875)];
    assert_eq!(heard[0], (sentence(1), vec![63]));
    assert_eq!(heard[1], (sentence(2), vec![63]));
    // The third time it finds out that the last one was the last.
    assert_eq!(heard[2], (sentence(2), vec![63]));
    assert_eq!(heard[3], (vec![], vec![255]));
}
