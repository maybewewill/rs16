//! The noise rings of the custom radar in a whole client that makes no sound: in a game and in the
//! playback of a demo of it.

use super::gap_regress_d4_app::{spawn_on_team, try_new_headless_demo_app};
use super::*;

/// The rings that have grown so far, by how far they reach, while `frames` pictures go by.
fn grown_rings(
    app: &mut Cs16App,
    frames: usize,
    mut each: impl FnMut(&mut Cs16App, usize),
) -> Vec<f32> {
    let mut reaches: Vec<f32> = Vec::new();
    for frame in 0..frames {
        each(app, frame);
        app.render_and_step(None);
        let now = app.session.now();
        // As large as they get.
        let grown = app.hud_anim.radar.rings(now + 0.5).filter(|r| r.1 > 0.0);
        for (reach, _) in grown {
            if !reaches.iter().any(|r| (r - reach).abs() < 1.0) {
                reaches.push(reach);
            }
        }
    }
    reaches.sort_by(f32::total_cmp);
    reaches
}

fn mute(app: &mut Cs16App) {
    app.cvars.set("cl_radar_custom", "1");
    app.cvars.set("volume", "0");
    app.audio = cs_client::audio::AudioEngine::new_muted();
}

#[test]
fn a_muted_game_and_its_demo_show_the_noise_of_the_player() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    spawn_on_team(&mut app, "jointeam 2");
    mute(&mut app);
    let quiet = grown_rings(&mut app, 70, |_, _| ());
    // Taking the knife and standing around is no noise.
    app.select_slot(3);
    let _ = grown_rings(&mut app, 70, |_, _| ());
    let quiet = (quiet, grown_rings(&mut app, 60, |_, _| ()).len());
    app.session.start_recording("cstrike", -1);
    let act = |app: &mut Cs16App, frame: usize| {
        app.input_state
            .apply_action_input("forward", (10..70).contains(&frame));
        app.input_state
            .apply_action_input("attack", (90..94).contains(&frame));
    };
    let live = grown_rings(&mut app, 160, act);
    assert_eq!(quiet.1, 0, "{quiet:?}");
    // The steps and the knife.
    assert!(live.len() >= 2, "{live:?}");
    let demo = app.session.stop_recording().unwrap().expect("a demo");

    app.session = Session::start_demo(app.vfs.as_ref(), &demo).unwrap();
    let played = grown_rings(&mut app, 400, |_, _| ());
    assert_eq!(played, live);
}

/// The movement of the recorded player is in a demo as sounds, everything else as messages.
#[test]
fn the_sounds_in_a_demo_are_those_of_the_recorded_player() {
    use cs_proto48::messages::{
        ResourceEntry, ServerInfoMsg, SoundMsg, write_svc_resourcelist, write_svc_serverinfo,
        write_svc_sound,
    };
    let mut signon = cs_proto48::bitbuf::MsgWriter::new();
    let info = ServerInfoMsg {
        protocol: 48,
        spawn_count: 1,
        map_crc: 0,
        client_dll_md5: [0; 16],
        max_clients: 8,
        player_slot: 2,
        is_deathmatch: true,
        game_dir: "cstrike".into(),
        hostname: "x".into(),
        map_path: "maps/x.bsp".into(),
        map_cycle: String::new(),
        vac_secure: false,
    };
    write_svc_serverinfo(&mut signon, &info);
    let shot = ResourceEntry {
        res_type: 0,
        filename: "weapons/usp1.wav".into(),
        index: 1,
        download_size: 0,
        flags: 0,
        md5: None,
        reserved: None,
    };
    write_svc_resourcelist(&mut signon, &[shot]);
    let picture = cs_proto48::demo::DemoNetMsgInfo::default();
    let rings = |own: bool, entity: u16| {
        let mut rec = cs_clientcore::DemoRecorder::new("x", "cstrike", 1, 48);
        rec.record_svc_packet(0.0, true, signon.as_slice(), picture.clone(), [1; 7]);
        rec.mark_signon_complete(0.0);
        if own {
            let sound = cs_clientcore::PredictedSound {
                channel: 4,
                sample: "player/pl_step1.wav".into(),
                volume: 0.5,
                attenuation: 0.8,
                flags: 0,
                pitch: 100,
            };
            rec.record_sound(0.1, &sound);
        }
        let mut sound = cs_proto48::bitbuf::MsgWriter::new();
        let msg = SoundMsg {
            // Not the usual volume and attenuation.
            flags: 3,
            volume: 255,
            attenuation: 2.0,
            channel: 1,
            entity,
            sound_index: 1,
            origin: Vec3::ZERO,
            pitch: 100,
        };
        write_svc_sound(&mut sound, &msg);
        rec.record_svc_packet(0.1, false, sound.as_slice(), picture.clone(), [2; 7]);
        rec.record_svc_packet(0.5, false, b"\x01", picture.clone(), [3; 7]);
        let mut app = Cs16App::new(LaunchConfig {
            headless: true,
            ..LaunchConfig::default()
        });
        mute(&mut app);
        app.session = Session::start_demo(None, &rec.finish().unwrap()).unwrap();
        for _ in 0..30 {
            app.session.advance(0.01);
        }
        let local = app.session.local_slot().map(|slot| u16::from(slot) + 1);
        assert_eq!(local, Some(3));
        app.play_sounds_from_frame_view(local);
        let now = app.session.now() + 0.5;
        app.hud_anim
            .radar
            .rings(now)
            .map(|r| r.0)
            .collect::<Vec<_>>()
    };
    let (step, shot) = (1245.0, 499.0);
    let near = |reaches: &[f32], wanted: &[f32]| {
        assert_eq!(reaches.len(), wanted.len(), "{reaches:?}");
        let same = |(a, b): (&f32, &f32)| (a - b).abs() < 2.0;
        assert!(reaches.iter().zip(wanted).all(same), "{reaches:?}");
    };
    near(&rings(true, 5), &[step]);
    near(&rings(false, 5), &[]);
    near(&rings(false, 3), &[shot]);
    near(&rings(true, 3), &[step, shot]);
}
