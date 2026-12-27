//! C6 fix-round regression tests for `app.rs` render-loop seams:
//! - GAP-216: `render_cam.position.z` must NOT receive `v.bob` (no world-camera double-bob),
//!   while `vm_eye` / viewmodel rendering DOES move with `v.bob`.
//! - GAP-223: `app.rs` scales `viewmodel_fov = base_vm_fov * (fov / default_fov)` so AUG/SG552
//!   55-degree zoom narrows the viewmodel FOV identically to retail CS 1.6.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static CAPTURE_SEQ: AtomicU64 = AtomicU64::new(0);

fn try_new_headless_demo_app(width: u32, height: u32) -> Option<Cs16App> {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let renderer = match Renderer::new_headless(width, height) {
        Ok(r) => r,
        Err(err) => {
            if std::env::var("CS16_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("CS16_REQUIRE_GPU=1 but headless wgpu renderer failed: {err}");
            }
            eprintln!("skipping headless GPU app test: {err}");
            return None;
        }
    };
    let launch = LaunchConfig {
        width,
        height,
        headless: true,
        ..LaunchConfig::default()
    };
    let mut app = Cs16App::new(launch);
    app.headless_fixed_dt = Some(0.016);
    app.cvars.set("bot_quota", "0");
    app.cvars.set("mp_freezetime", "0");
    app.cvars.set("mp_startmoney", "16000");
    app.cvars.set("mp_buy_anywhere", "1");
    app.cvars.set("v_idlescale", "0");
    app.cvars.set("cl_viewmodel_lag", "0");
    app.cvars.set("cl_rollangle", "0");
    app.cvars.set("cl_bobcycle", "0.8");
    app.cvars.set("cl_bobup", "0.5");

    let (egui_ctx, menu_background, brand_logo, hud_sprites, vgui_bank) = app.init_egui_context();
    app.runtime = Some(WindowRuntime {
        window: None,
        renderer,
        egui_ctx,
        egui_state: None,
        menu_background,
        brand_logo,
        hud_sprites,
        vgui_bank,
        cursor_captured: false,
    });

    let pack = build_instant_demo_pack();
    app.vfs = Some(pack.to_vfs());
    app.start_local_map(DEMO_MAP_NAME);
    app.session.server_console("mp_freezetime 0");
    app.session.server_console("mp_buy_anywhere 1");
    app.session.server_console("mp_startmoney 16000");
    Some(app)
}

fn spawn_on_team(app: &mut Cs16App, team: &str) {
    // Wait for signon -> in-game.
    for _ in 0..40 {
        app.render_and_step(None);
        if app.is_in_game() {
            break;
        }
    }
    assert!(app.is_in_game(), "headless demo session must enter game");

    app.session.send_stringcmd(team);
    app.session.send_stringcmd("joinclass 1");
    for _ in 0..40 {
        app.menu_ui.visible = false;
        app.motd_ui.open = false;
        app.session.with_hud_mut(|h| {
            h.close_vgui_menus();
            h.menu = None;
        });
        app.buy_team_class_ui.close();
        app.render_and_step(None);
        if app.frame_view.alive && app.frame_view.viewmodel.is_some() {
            break;
        }
    }
    app.menu_ui.visible = false;
    app.motd_ui.open = false;
    app.buy_team_class_ui.close();
    assert!(
        app.wants_mouse_capture(),
        "modals must be closed so usercmds reach the local server"
    );
    assert!(app.frame_view.alive, "local player must spawn alive");
    assert!(
        app.frame_view.viewmodel.is_some(),
        "spawned player must have an active viewmodel"
    );
}

fn capture_frame_rgba(app: &mut Cs16App) -> Vec<u8> {
    let id = CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("cs16_gap_c6_app_{}_{}.png", std::process::id(), id));
    app.pending_screenshot = Some(path.clone());
    app.render_and_step(None);
    let img = image::open(&path)
        .unwrap_or_else(|e| panic!("failed to read captured frame {}: {e}", path.display()))
        .to_rgba8();
    let _ = std::fs::remove_file(&path);
    img.into_raw()
}

/// Where two surfaces do not quite meet, a sample shows the last picture, so with the clock standing
/// still a picture is the same as another only once a few equal frames have been drawn.
fn capture_settled_rgba(app: &mut Cs16App) -> Vec<u8> {
    assert_eq!(app.headless_fixed_dt, Some(0.0), "the clock stands still");
    for _ in 0..8 {
        app.render_and_step(None);
    }
    capture_frame_rgba(app)
}

fn diff_pixel_count(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len(), "frame buffers must have identical size");
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

fn viewmodel_mask_stats(with_vm: &[u8], without_vm: &[u8], width: usize) -> (usize, usize, usize) {
    assert_eq!(with_vm.len(), without_vm.len());
    let mut count = 0usize;
    let mut min_x = usize::MAX;
    let mut max_x = 0usize;
    let mut min_y = usize::MAX;
    let mut max_y = 0usize;
    for (idx, (pa, pb)) in with_vm
        .as_chunks::<4>()
        .0
        .iter()
        .zip(without_vm.as_chunks::<4>().0.iter())
        .enumerate()
    {
        if pa != pb {
            let x = idx % width;
            let y = idx / width;
            count += 1;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let span_x = if count > 0 { max_x - min_x + 1 } else { 0 };
    let span_y = if count > 0 { max_y - min_y + 1 } else { 0 };
    (count, span_x, span_y)
}

#[test]
fn gap_216_app_camera_and_gun_ride_the_walk_bob() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let (w, h) = (256u32, 192u32);

    // Run two identical deterministic headless Cs16App instances:
    // - `app_zero`: `cl_bob 0` -> `frame_view.bob == 0.0`
    // - `app_bob`:  `cl_bob 0.08` -> large non-zero `frame_view.bob` while walking
    let Some(mut app_zero) = try_new_headless_demo_app(w, h) else {
        return;
    };
    let Some(mut app_bob) = try_new_headless_demo_app(w, h) else {
        return;
    };
    app_zero.cvars.set("cl_bob", "0");
    app_bob.cvars.set("cl_bob", "0.08");

    spawn_on_team(&mut app_zero, "jointeam 2");
    spawn_on_team(&mut app_bob, "jointeam 2");

    // Hold +forward in lockstep until `app_bob` accumulates a strong non-zero walk bob.
    app_zero.input_state.apply_action_input("forward", true);
    app_bob.input_state.apply_action_input("forward", true);
    // The first round's 2 s of freeze time come first.
    for _ in 0..160 {
        app_zero.render_and_step(None);
        app_bob.render_and_step(None);
        if app_bob.frame_view.bob.abs() > 2.5 {
            break;
        }
    }

    assert!(
        app_zero.frame_view.bob.abs() < 1e-6,
        "cl_bob 0 must yield zero FrameView.bob, got {}",
        app_zero.frame_view.bob
    );
    assert!(
        app_bob.frame_view.bob.abs() > 2.5,
        "cl_bob 0.08 while running must yield strong FrameView.bob, got {} (eye={:?})",
        app_bob.frame_view.bob,
        app_bob.frame_view.eye
    );
    assert!(
        (app_zero.frame_view.eye - app_bob.frame_view.eye).length() < 1e-4,
        "deterministic lockstep apps must share the eye without bob: {:?} vs {:?}",
        app_zero.frame_view.eye,
        app_bob.frame_view.eye
    );

    // Freeze simulation time (`dt = 0`) so `BobState::calc` holds its exact `last_bob` and
    // world/viewmodel captures occur at the identical instant.
    app_zero.headless_fixed_dt = Some(0.0);
    app_bob.headless_fixed_dt = Some(0.0);

    // 1. World-only render (`r_drawviewmodel 0`) uses `render_cam` directly.
    //    Retail's eye rides the bob, so the world image shifts with it.
    //    Also verify wall-clock jitter (100 ms sleep between captures) does not perturb frozen
    //    headless captures (`headless_time_sec` stays deterministic).
    app_zero.cvars.set("r_drawviewmodel", "0");
    app_bob.cvars.set("r_drawviewmodel", "0");
    let world_zero = capture_frame_rgba(&mut app_zero);
    std::thread::sleep(Duration::from_millis(100));
    let world_zero_delayed = capture_frame_rgba(&mut app_zero);
    let wallclock_diff = diff_pixel_count(&world_zero, &world_zero_delayed);
    assert_eq!(
        wallclock_diff, 0,
        "headless fixed-dt capture must be invariant to wall-clock sleep (diff = {wallclock_diff} px)"
    );
    let world_bob = capture_frame_rgba(&mut app_bob);
    let world_diff = diff_pixel_count(&world_zero, &world_bob);
    assert!(
        world_diff > 1000,
        "the camera must ride v.bob (world diff = {world_diff} px, bob = {})",
        app_bob.frame_view.bob
    );

    // 2. Viewmodel render (`r_drawviewmodel 1`) draws the gun at `refdef.gun_origin`.
    //    The gun's own pixels must move too, so more of the frame changes than the world alone.
    app_zero.cvars.set("r_drawviewmodel", "1");
    app_bob.cvars.set("r_drawviewmodel", "1");
    let vm_zero = capture_frame_rgba(&mut app_zero);
    let vm_bob = capture_frame_rgba(&mut app_bob);
    let vm_diff = diff_pixel_count(&vm_zero, &vm_bob);
    assert!(
        vm_diff > 100 && vm_diff != world_diff,
        "GAP-216: the gun must move with v.bob (diff = {vm_diff} px, bob = {})",
        app_bob.frame_view.bob
    );
}

fn equip_and_zoom_rifle(app: &mut Cs16App, team_cmd: &str, buy_cmd: &str, expected_substr: &str) {
    spawn_on_team(app, team_cmd);
    app.session.send_stringcmd(buy_cmd);
    for _ in 0..30 {
        app.render_and_step(None);
        if let Some(vm) = &app.frame_view.viewmodel
            && vm.path.to_ascii_lowercase().contains(expected_substr)
        {
            break;
        }
    }
    // Bought right after the spawn, the gun has the animation of the pistol until the next command.
    app.render_and_step(None);
    let vm_path = app
        .frame_view
        .viewmodel
        .as_ref()
        .map(|vm| vm.path.clone())
        .unwrap_or_default();
    assert!(
        vm_path.to_ascii_lowercase().contains(expected_substr),
        "expected {expected_substr} viewmodel after buying `{buy_cmd}`, got `{vm_path}`"
    );
    assert!(
        (app.frame_view.fov - 90.0).abs() < 0.5,
        "unzoomed rifle must start at fov=90, got {}",
        app.frame_view.fov
    );
}

fn trigger_zoom_55(app: &mut Cs16App) {
    // Wait out weapon deploy lock then pulse secondary attack (`+attack2`).
    for _ in 0..70 {
        app.render_and_step(None);
    }
    app.input_state.apply_action_input("attack2", true);
    for _ in 0..10 {
        app.render_and_step(None);
        if (app.frame_view.fov - 55.0).abs() < 0.5 {
            break;
        }
    }
    app.input_state.apply_action_input("attack2", false);
    assert!(
        (app.frame_view.fov - 55.0).abs() < 0.5,
        "AUG/SG552 secondary zoom must set FrameView.fov = 55, got {}",
        app.frame_view.fov
    );
    assert!(
        app.frame_view.viewmodel.is_some(),
        "AUG/SG552 55-deg zoom must keep viewmodel visible"
    );
}

#[test]
fn gap_223_app_aug_and_sg552_55_deg_zoom_narrows_viewmodel_fov_per_retail() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let (w, h) = (256u32, 192u32);

    // --- 1. AUG (CT) ---
    let Some(mut app_aug) = try_new_headless_demo_app(w, h) else {
        return;
    };
    app_aug.cvars.set("cl_bob", "0");
    app_aug.cvars.set("default_fov", "90");
    app_aug.cvars.set("viewmodel_fov", "90");
    equip_and_zoom_rifle(&mut app_aug, "jointeam 2", "aug", "v_aug");

    // Capture unzoomed AUG viewmodel silhouette (`fov=90`, `viewmodel_fov=90` -> 90 deg) at frozen dt.
    app_aug.headless_fixed_dt = Some(0.0);
    app_aug.cvars.set("r_drawviewmodel", "1");
    let unzoomed_with_vm = capture_settled_rgba(&mut app_aug);
    app_aug.cvars.set("r_drawviewmodel", "0");
    let unzoomed_no_vm = capture_frame_rgba(&mut app_aug);
    let (unzoomed_px, unzoomed_sx, unzoomed_sy) =
        viewmodel_mask_stats(&unzoomed_with_vm, &unzoomed_no_vm, w as usize);
    assert!(
        unzoomed_px > 200,
        "unzoomed AUG viewmodel must render visibly, got {unzoomed_px} px"
    );

    // Zoom AUG to 55 deg via real `+attack2`.
    app_aug.headless_fixed_dt = Some(0.016);
    app_aug.cvars.set("r_drawviewmodel", "1");
    trigger_zoom_55(&mut app_aug);
    app_aug.headless_fixed_dt = Some(0.0);

    // Case A (retail default): `viewmodel_fov=90, default_fov=90` -> app.rs computes `90*(55/90) = 55`.
    app_aug.cvars.set("default_fov", "90");
    app_aug.cvars.set("viewmodel_fov", "90");
    app_aug.cvars.set("r_drawviewmodel", "1");
    let zoomed_90_90 = capture_settled_rgba(&mut app_aug);
    app_aug.cvars.set("r_drawviewmodel", "0");
    let zoomed_no_vm = capture_frame_rgba(&mut app_aug);
    let (zoomed_px, zoomed_sx, zoomed_sy) =
        viewmodel_mask_stats(&zoomed_90_90, &zoomed_no_vm, w as usize);

    // Case B (proportional scaling invariance): `viewmodel_fov=60, default_fov=60`
    // -> app.rs computes `60*(55/60) = 55`, which MUST render identically to Case A!
    // If app.rs did NOT scale `base_vm_fov * (fov / default_fov)`, Case B would render at 60 deg
    // while Case A rendered at 90 deg, and they would differ massively.
    app_aug.cvars.set("default_fov", "60");
    app_aug.cvars.set("viewmodel_fov", "60");
    app_aug.cvars.set("r_drawviewmodel", "1");
    let zoomed_60_60 = capture_settled_rgba(&mut app_aug);
    let invariance_diff = diff_pixel_count(&zoomed_90_90, &zoomed_60_60);
    assert_eq!(
        invariance_diff, 0,
        "GAP-223: app.rs must compute viewmodel_fov = base_vm_fov * (fov / default_fov); \
         (90,90) and (60,60) at fov=55 both yield 55 deg and must match pixel-for-pixel (diff={invariance_diff})"
    );

    // Case C (non-vacuity check): changing `viewmodel_fov` to 120 while keeping `default_fov=90`
    // yields `120*(55/90) = 73.33 deg`, which MUST render differently from Case A (55 deg).
    app_aug.cvars.set("default_fov", "90");
    app_aug.cvars.set("viewmodel_fov", "120");
    app_aug.cvars.set("r_drawviewmodel", "1");
    let zoomed_120_90 = capture_settled_rgba(&mut app_aug);
    let wide_diff = diff_pixel_count(&zoomed_90_90, &zoomed_120_90);

    assert!(
        zoomed_px > unzoomed_px * 3 / 2 && zoomed_sx > unzoomed_sx && zoomed_sy > unzoomed_sy,
        "GAP-223: 55-deg AUG zoom must narrow viewmodel FOV and enlarge viewmodel silhouette: \
         unzoomed=({unzoomed_px}px, {unzoomed_sx}x{unzoomed_sy}) vs zoomed=({zoomed_px}px, {zoomed_sx}x{zoomed_sy})"
    );
    assert!(
        wide_diff > 500,
        "GAP-223: changing viewmodel_fov from 90 (55 deg) to 120 (73.33 deg) must change rendered viewmodel (diff={wide_diff}px)"
    );

    // --- 2. SG552 (T) ---
    let Some(mut app_sg) = try_new_headless_demo_app(w, h) else {
        return;
    };
    app_sg.cvars.set("cl_bob", "0");
    app_sg.cvars.set("default_fov", "90");
    app_sg.cvars.set("viewmodel_fov", "90");
    equip_and_zoom_rifle(&mut app_sg, "jointeam 1", "sg552", "v_sg552");

    app_sg.headless_fixed_dt = Some(0.0);
    app_sg.cvars.set("r_drawviewmodel", "1");
    let sg_unzoomed_vm = capture_settled_rgba(&mut app_sg);
    app_sg.cvars.set("r_drawviewmodel", "0");
    let sg_unzoomed_no_vm = capture_frame_rgba(&mut app_sg);
    let (sg_unzoomed_px, _, _) =
        viewmodel_mask_stats(&sg_unzoomed_vm, &sg_unzoomed_no_vm, w as usize);

    app_sg.headless_fixed_dt = Some(0.016);
    app_sg.cvars.set("r_drawviewmodel", "1");
    trigger_zoom_55(&mut app_sg);
    app_sg.headless_fixed_dt = Some(0.0);

    app_sg.cvars.set("default_fov", "90");
    app_sg.cvars.set("viewmodel_fov", "90");
    let sg_zoomed_90_90 = capture_settled_rgba(&mut app_sg);
    app_sg.cvars.set("r_drawviewmodel", "0");
    let sg_zoomed_no_vm = capture_frame_rgba(&mut app_sg);
    let (sg_zoomed_px, _, _) = viewmodel_mask_stats(&sg_zoomed_90_90, &sg_zoomed_no_vm, w as usize);

    app_sg.cvars.set("default_fov", "60");
    app_sg.cvars.set("viewmodel_fov", "60");
    app_sg.cvars.set("r_drawviewmodel", "1");
    let sg_zoomed_60_60 = capture_settled_rgba(&mut app_sg);
    assert_eq!(
        diff_pixel_count(&sg_zoomed_90_90, &sg_zoomed_60_60),
        0,
        "GAP-223: SG552 zoomed viewmodel_fov must satisfy base_vm_fov * (55 / default_fov)"
    );
    assert!(
        sg_zoomed_px > sg_unzoomed_px * 3 / 2,
        "GAP-223: 55-deg SG552 zoom must enlarge viewmodel silhouette: unzoomed={sg_unzoomed_px}px vs zoomed={sg_zoomed_px}px"
    );
}

fn set_black_fade(app: &mut Cs16App, on: bool) {
    let now = app.session.now();
    app.session.with_hud_mut(|h| {
        h.screen_fade = on.then_some(cs_clientcore::hud::ScreenFade {
            duration: 0,
            hold_time: 0,
            // `FFADE_OUT | FFADE_STAYOUT`
            flags: 5,
            color: [0, 0, 0, 255],
            started_at: now,
        });
    });
}

/// `hw.dll` `0x103230cc` is 1: retail draws the scene with four samples and resolves the picture
/// before it draws the HUD.
#[test]
fn four_samples_smooth_the_world_and_the_gun_but_not_the_hud_or_the_scope() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let (w, h) = (256u32, 192u32);
    let Some(mut app) = try_new_headless_demo_app(w, h) else {
        return;
    };
    assert_eq!(app.cvars.get_str("gl_msaa"), "4", "the default");
    let can = app.runtime.as_ref().unwrap().renderer.max_samples();
    if std::env::var("CS16_REQUIRE_GPU").as_deref() == Ok("1") {
        assert_eq!(can, 4, "this adapter cannot show the difference");
    }
    app.cvars.set("cl_bob", "0");
    equip_and_zoom_rifle(&mut app, "jointeam 2", "awp", "v_awp");
    app.headless_fixed_dt = Some(0.0);

    let shot = |app: &mut Cs16App, samples: &str| {
        app.cvars.set("gl_msaa", samples);
        let px = capture_frame_rgba(app);
        let used = app.runtime.as_ref().unwrap().renderer.samples();
        assert_eq!(used, if samples == "4" { can } else { 1 });
        px
    };
    let gun_and_world = |app: &mut Cs16App, samples: &str| {
        let with = shot(app, samples);
        app.cvars.set("r_drawviewmodel", "0");
        let without = shot(app, samples);
        app.cvars.set("r_drawviewmodel", "1");
        (with, without)
    };
    let (four, four_no_gun) = gun_and_world(&mut app, "4");
    let (one, one_no_gun) = gun_and_world(&mut app, "1");
    let (gun4, ..) = viewmodel_mask_stats(&four, &four_no_gun, w as usize);
    let (gun1, ..) = viewmodel_mask_stats(&one, &one_no_gun, w as usize);
    assert!(gun1 > 200 && gun4 > 200, "the gun is drawn: {gun1}, {gun4}");
    if can == 4 {
        assert!(diff_pixel_count(&four_no_gun, &one_no_gun) > 50, "world");
        assert!(gun4 > gun1, "its outline covers parts of more pixels");
    }

    // Behind a black screen fade only the HUD is left: the same to the pixel.
    set_black_fade(&mut app, true);
    let hud4 = shot(&mut app, "4");
    let hud1 = shot(&mut app, "1");
    let lit = hud1.as_chunks::<4>().0.iter().filter(|p| p[1] > 40).count();
    assert!(lit > 50, "the HUD is drawn: {lit}");
    assert_eq!(diff_pixel_count(&hud4, &hud1), 0);
    set_black_fade(&mut app, false);

    // The scope's black border.
    app.headless_fixed_dt = Some(0.016);
    for _ in 0..100 {
        app.render_and_step(None);
    }
    app.input_state.apply_action_input("attack2", true);
    for _ in 0..10 {
        app.render_and_step(None);
        if app.frame_view.fov <= 40.5 {
            break;
        }
    }
    app.input_state.apply_action_input("attack2", false);
    assert!(app.frame_view.fov <= 40.5, "{}", app.frame_view.fov);
    app.headless_fixed_dt = Some(0.0);
    let scope4 = shot(&mut app, "4");
    let scope1 = shot(&mut app, "1");
    let black = |px: &[u8]| -> Vec<bool> {
        px.as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[..3] == [0, 0, 0])
            .collect()
    };
    let (black4, black1) = (black(&scope4), black(&scope1));
    let count = black1.iter().filter(|b| **b).count();
    assert!(count > 1000, "the scope covers the sides: {count}");
    assert_eq!(black4, black1, "sharp in both");

    // A window blends the light of the samples, the full screen their values: never brighter.
    app.cvars.set("fullscreen", "1");
    let full = shot(&mut app, "4");
    if can == 4 {
        let darker = full.iter().zip(&scope4).filter(|(f, w)| f < w).count();
        assert!(darker > 50, "edges: {darker}");
        assert!(
            full.iter()
                .zip(&scope4)
                .all(|(f, w)| *f <= w.saturating_add(1))
        );
    }

    // `-nomsaa` counts on the full screen only. There it wins over the cvar and leaves its value.
    app.launch.no_msaa = true;
    app.cvars.set("fullscreen", "0");
    let _ = shot(&mut app, "4");
    app.cvars.set("fullscreen", "1");
    app.cvars.set("gl_msaa", "4");
    let _ = capture_frame_rgba(&mut app);
    assert_eq!(app.runtime.as_ref().unwrap().renderer.samples(), 1);
    assert_eq!(app.cvars.get_str("gl_msaa"), "4");
}
