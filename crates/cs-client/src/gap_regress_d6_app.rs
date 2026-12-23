//! D6 behavioural regression tests for `app.rs` seams:
//! - GAP-185: weapon selector confirm on any `+attack` key, cancel on `+attack2`.
//! - GAP-158: sequential `snapshot` file names and `hud_takesshots`.

use super::gap_regress_d4_app::{spawn_on_team, try_new_headless_demo_app};
use super::*;
use cs_client::ui::hud::PickupKind;

/// `CHudAmmo::Think` (client.dll 0x100458c0) works on the button, whatever presses it.
#[test]
fn gap_185_any_attack_takes_the_selected_weapon_and_does_not_fire() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    spawn_on_team(&mut app, "jointeam 2");
    app.cvars.set("hud_fastswitch", "0");

    // Enter is bound to `+attack` by default.
    app.select_slot(2);
    assert!(app.weapon_menu.is_open());
    assert_eq!(app.cvars.bind_for_key("enter"), Some("+attack"));
    assert!(app.handle_bound_key("enter", true, None));
    app.queue_usercmd(0.01);
    assert!(!app.weapon_menu.is_open());
    assert!(!app.input_state.attack_down(), "the press is used up");
    app.handle_bound_key("enter", false, None);

    // A tap within one frame counts too.
    app.select_slot(2);
    app.input_state.apply_action_input("attack", true);
    app.input_state.apply_action_input("attack", false);
    app.queue_usercmd(0.01);
    assert!(!app.weapon_menu.is_open());

    // `+attack2` has nothing to do with the bar.
    app.select_slot(2);
    assert!(app.handle_bound_key("mouse2", true, None));
    app.queue_usercmd(0.01);
    assert!(app.weapon_menu.is_open());
    assert!(app.input_state.active_actions.contains("attack2"));
    app.handle_bound_key("mouse2", false, None);
}

/// `invnext` in the bar moves to the next slot.
#[test]
fn the_wheel_moves_through_the_open_bar() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    spawn_on_team(&mut app, "jointeam 2");
    app.cvars.set("hud_fastswitch", "0");
    app.select_slot(2);
    assert_eq!(app.weapon_menu.selected(), Some(16));
    app.cycle_inventory(true);
    assert_eq!(app.weapon_menu.selected(), Some(29));
    app.cycle_inventory(false);
    assert_eq!(app.weapon_menu.selected(), Some(16));
}

/// `cancelselect` (client.dll 0x10045de0) closes the bar after the chat line, and an open text
/// menu takes every digit (0x10045764).
#[test]
fn escape_and_digits_know_the_bar_the_chat_and_the_text_menu() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    spawn_on_team(&mut app, "jointeam 2");
    app.cvars.set("hud_fastswitch", "0");
    app.menu_ui.visible = false;
    let escape = |app: &mut Cs16App| {
        let _ = app.process_actions(vec![EngineAction::ToggleMenu], None);
    };
    app.select_slot(2);
    app.chat_ui.open = true;
    escape(&mut app);
    assert!(!app.chat_ui.open && app.weapon_menu.is_open());
    escape(&mut app);
    assert!(!app.weapon_menu.is_open() && !app.menu_ui.visible);

    let menu = |app: &Cs16App| app.session.with_hud(|h| h.menu.is_some());
    app.session.with_hud_mut(|h| {
        h.menu = Some(cs_clientcore::hud::MenuState {
            keys: 0b1,
            display_time: -1,
            multipart: false,
            text: "1. One".into(),
        });
    });
    app.select_slot(2);
    assert_eq!(menu(&app), Some(true), "2 is not on offer");
    assert!(!app.weapon_menu.is_open(), "and does not reach the weapons");
    escape(&mut app);
    assert!(app.menu_ui.visible, "escape opens the game menu");
    assert_eq!(menu(&app), Some(true), "and leaves the text menu");
    app.menu_ui.visible = false;
    app.select_slot(1);
    assert_eq!(menu(&app), Some(false));
}

#[test]
fn gap_187_pickup_history_life_follows_hud_drawhistory_time() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    app.cvars.set("hud_drawhistory_time", "2");
    let picked = |ammo_id| PickupKind::Ammo {
        ammo_id,
        amount: 30,
    };
    app.session.with_hud_mut(|h| {
        h.message_time = 100.0;
        h.pickups
            .extend([PickupKind::Weapon { weapon_id: 28 }, picked(4)]);
    });
    app.collect_hud_feeds(100.0);
    let cards: Vec<_> = app.feeds.pickups.slots().iter().flatten().collect();
    assert_eq!(cards.len(), 2, "{cards:?}");
    for e in cards {
        assert_eq!(e.end_time, 102.0, "cards live hud_drawhistory_time seconds");
    }
    // Default retail value is 5 seconds.
    app.cvars.set("hud_drawhistory_time", "5");
    app.session.with_hud_mut(|h| {
        h.message_time = 200.0;
        h.pickups.push_back(picked(7));
    });
    app.collect_hud_feeds(200.0);
    let fresh = app
        .feeds
        .pickups
        .slots()
        .iter()
        .flatten()
        .find(|e| e.kind == picked(7))
        .expect("new ammo card");
    assert_eq!(fresh.end_time, 205.0);
    // 0 hides new cards immediately.
    app.cvars.set("hud_drawhistory_time", "0");
    app.session.with_hud_mut(|h| {
        h.message_time = 300.0;
        h.pickups.push_back(picked(9));
    });
    app.collect_hud_feeds(300.0);
    assert!(
        app.feeds.pickups.slots().iter().all(Option::is_none),
        "0 seconds: the card is never shown"
    );
}

#[test]
fn gap_158_snapshot_names_are_sequential_map_prefixed_bmp() {
    let dir = std::env::temp_dir().join(format!("cs16_gap158_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = next_snapshot_path(&dir, "de_dust2").unwrap();
    assert_eq!(first.file_name().unwrap(), "de_dust20000.bmp");
    std::fs::write(&first, b"x").unwrap();
    std::fs::write(dir.join("de_dust20001.bmp"), b"x").unwrap();
    assert_eq!(
        next_snapshot_path(&dir, "de_dust2")
            .unwrap()
            .file_name()
            .unwrap(),
        "de_dust20002.bmp"
    );
    assert_eq!(
        next_snapshot_path(&dir, "Snapshot")
            .unwrap()
            .file_name()
            .unwrap(),
        "Snapshot0000.bmp"
    );
    for n in 0..1000 {
        std::fs::write(dir.join(format!("full{n:04}.bmp")), b"").unwrap();
    }
    assert_eq!(next_snapshot_path(&dir, "full"), None);
    let _ = std::fs::remove_dir_all(&dir);

    // The F5 key issues `snapshot`, which queues a sequential `.bmp` capture.
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    assert_eq!(app.cvars.bind_for_key("f5"), Some("snapshot"));
    app.queue_snapshot(None);
    let queued = app.pending_screenshot.clone().expect("queued");
    let name = queued.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.ends_with("0000.bmp") || name.ends_with(".bmp"),
        "{name}"
    );
    app.queue_snapshot(Some("custom.png".to_string()));
    assert_eq!(app.pending_screenshot, Some(PathBuf::from("custom.png")));
}

#[test]
fn gap_158_hud_takesshots_takes_one_snapshot_one_second_into_the_intermission() {
    let mut f = HudFeeds::default();
    // Not in intermission: nothing, and state is reset.
    assert!(!f.intermission_shot_due(false, true, 10.0));
    // Intermission starts: arm, then fire exactly once after 1.0 s.
    assert!(!f.intermission_shot_due(true, true, 20.0));
    assert!(!f.intermission_shot_due(true, true, 20.5));
    assert!(f.intermission_shot_due(true, true, 21.0));
    assert!(
        !f.intermission_shot_due(true, true, 22.0),
        "only one shot per intermission"
    );
    // The next map re-arms.
    assert!(!f.intermission_shot_due(false, true, 30.0));
    assert!(!f.intermission_shot_due(true, true, 40.0));
    assert!(f.intermission_shot_due(true, true, 41.2));
    // Disabled cvar never fires.
    let mut off = HudFeeds::default();
    assert!(!off.intermission_shot_due(true, false, 1.0));
    assert!(!off.intermission_shot_due(true, false, 5.0));
}

#[test]
fn gap_158_hud_takesshots_reads_intermission_from_the_session_hud() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    app.cvars.set("hud_takesshots", "1");
    app.pending_screenshot = None;
    app.session.with_hud_mut(|h| h.intermission = true);
    app.collect_hud_feeds(50.0);
    assert!(app.pending_screenshot.is_none(), "armed, not yet due");
    app.collect_hud_feeds(51.5);
    assert!(
        app.pending_screenshot.is_some(),
        "snapshot queued one second after intermission"
    );
}

#[test]
fn gap_158_video_mode_pick_matches_size_and_closest_refresh() {
    let modes = [
        (1920, 1080, 60_000),
        (1920, 1080, 144_000),
        (1920, 1080, 143_981),
        (2560, 1440, 144_000),
    ];
    assert_eq!(pick_video_mode_index(&modes, 1920, 1080, 144), Some(1));
    assert_eq!(pick_video_mode_index(&modes, 1920, 1080, 60), Some(0));
    assert_eq!(pick_video_mode_index(&modes, 1920, 1080, 75), None);
    assert_eq!(pick_video_mode_index(&modes, 1280, 720, 60), None);
}

#[test]
fn gap_158_nosound_engine_has_no_device_and_accepts_commands() {
    let mut audio = cs_client::audio::AudioEngine::new_muted();
    audio.set_snd_occlusion(true);
    assert_eq!(
        audio.dropped_commands(),
        0,
        "muted engine still accepts commands"
    );
}

#[test]
fn gap_158_game_flag_switches_the_mounted_game_directory() {
    let root = std::env::temp_dir().join(format!("cs16_gap158_game_{}", std::process::id()));
    for d in ["cstrike", "czero", "valve"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("czero/only_cz.txt"), b"cz").unwrap();
    let launch = LaunchConfig {
        gamedir: Some(root.clone()),
        game: Some("czero".to_string()),
        headless: true,
        ..LaunchConfig::default()
    };
    let app = Cs16App::new(launch);
    let vfs = app.vfs.as_ref().expect("temp game root mounts");
    assert_eq!(vfs.game_dir(), "czero");
    assert!(vfs.exists("only_cz.txt"));
    // An unknown mod keeps the default game directory instead of failing.
    let launch = LaunchConfig {
        gamedir: Some(root.clone()),
        game: Some("nomod".to_string()),
        headless: true,
        ..LaunchConfig::default()
    };
    let app = Cs16App::new(launch);
    assert_eq!(app.vfs.as_ref().unwrap().game_dir(), "cstrike");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn host_framerate_fixes_the_frame_time_of_a_demo() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Some(mut app) = try_new_headless_demo_app(320, 240) else {
        return;
    };
    // Not a demo: no movie, and the clock decides with more than one player slot.
    app.start_movie("run", 50.0);
    assert!(app.movie.is_none());
    assert_eq!(app.cvars.get_f32("host_framerate"), 0.0);
    assert_eq!(app.fixed_frame_seconds(), None);
    app.end_movie();

    let mut rec = cs_clientcore::DemoRecorder::new("de_dust2", "cstrike", 1, 48);
    rec.mark_signon_complete(0.0);
    app.session = Session::start_demo(None, &rec.finish().unwrap()).unwrap();
    app.start_movie("../run", 50.0);
    assert!(app.movie.is_none(), "outside the game directory");
    app.start_movie("run", 50.0);
    assert!(app.movie.is_some());
    assert_eq!(app.fixed_frame_seconds(), Some(f64::from(1.0f32 / 50.0)));
    assert_eq!(app.frame_target(), Duration::ZERO, "no waiting");

    // The clock moves by the fixed time, however long the frame took.
    app.headless_fixed_dt = None;
    app.last_frame = Instant::now();
    let before = app.host_seconds();
    std::thread::sleep(Duration::from_millis(60));
    app.movie = None;
    app.render_and_step(None);
    assert!((app.host_seconds() - before - 0.02).abs() < 1e-4);
    app.movie = Movie::start("run");
    app.end_movie();
    assert!(app.movie.is_none());
    assert_eq!(app.fixed_frame_seconds(), None);
}
