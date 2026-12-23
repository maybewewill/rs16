//! One server frame per rendered frame, as `Host_Frame` of a listen server does it (hw.dll
//! `0x101d43d0`). Plays the demo map, so no game directory is needed.

use cs_game::player::Team;
use cs_local::{LocalGame, LocalOptions};
use cs_proto48::delta::GoldSrcUserCmd;
use glam::Vec3;

const IN_FORWARD: u16 = 1 << 3;

fn joined() -> Box<LocalGame> {
    let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
    let map = cs_assets::demo_pack::DEMO_MAP_NAME;
    let mut game = LocalGame::start_boxed(&vfs, map, &LocalOptions::repeatable()).expect("start");
    let world = cs_local::load_server_map(&vfs, map)
        .expect("map")
        .collision_arc();
    assert!(world.is_some());
    game.connection_mut().set_world_collision(world);
    let _ = game.console("mp_freezetime 0");
    let slot = usize::from(game.connection().player_slot().expect("slot"));
    // Joining goes on with the player's commands (`JoiningThink`).
    idle(&mut game, 100);
    game.connection_mut().send_stringcmd("jointeam 2");
    idle(&mut game, 20);
    game.connection_mut().send_stringcmd("joinclass 1");
    idle(&mut game, 1000);
    let walks = game.server().game().state().players[slot]
        .as_ref()
        .is_some_and(|p| p.team == Team::Ct && p.health > 0.0)
        && game
            .connection()
            .client_data()
            .is_some_and(|c| c.maxspeed > 200.0);
    assert!(walks, "the player joined and may walk");
    game
}

fn idle(game: &mut LocalGame, frames: usize) {
    for _ in 0..frames {
        game.connection_mut().queue_cmd(GoldSrcUserCmd {
            msec: 10,
            ..GoldSrcUserCmd::default()
        });
        game.step();
    }
}

/// Makes the command of each frame as the client does: whole milliseconds, the rest kept.
#[derive(Default)]
struct Walker {
    remainder: f64,
    yaw: f32,
}

impl Walker {
    fn command(&mut self, dt: f64) -> GoldSrcUserCmd {
        let ms = self.remainder + dt * 1000.0;
        let msec = ms.floor().min(255.0);
        self.remainder = ms - msec;
        GoldSrcUserCmd {
            msec: msec as u8,
            buttons: IN_FORWARD,
            forwardmove: 400.0,
            viewangles: Vec3::new(0.0, self.yaw, 0.0),
            ..GoldSrcUserCmd::default()
        }
    }
}

/// Standard deviation of the frames' shares.
fn spread(ratios: &[f64]) -> f64 {
    let n = ratios.len() as f64;
    let mean = ratios.iter().sum::<f64>() / n;
    (ratios.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / n).sqrt()
}

/// Walks in circles for 300 frames and returns, for each frame at walking speed, how far the
/// predicted player went over how far its speed takes it in that time.
fn steps(game: &mut LocalGame, dt: f64) -> Vec<f64> {
    let mut walker = Walker::default();
    let mut ratios = Vec::new();
    let mut last: Option<(Vec3, f64)> = None;
    for _ in 0..300 {
        walker.yaw += (dt * 180.0) as f32;
        let time = game.server().sv_time();
        let sent = game.connection().stats().delta_updates;
        let cmd = walker.command(dt);
        game.connection_mut().queue_cmd(cmd);
        game.frame(dt);
        assert!(
            (game.server().sv_time() - time - dt).abs() < 1e-9,
            "the server ran this frame, {dt} s long"
        );
        assert_eq!(
            game.connection().stats().delta_updates,
            sent + 1,
            "and sent the local client an update"
        );
        let p = game.connection().predictor().prediction();
        assert!(p.predicted);
        assert_eq!(
            game.connection().predictor().unacked(),
            0,
            "the server's answer to the command of a frame is read in the same frame"
        );
        let speed = f64::from(p.simvel.truncate().length());
        if let Some((origin, before)) = last
            && speed > 150.0
            && before > 150.0
        {
            let moved = f64::from((p.simorg - origin).truncate().length());
            ratios.push(moved / (speed * dt));
        }
        last = Some((p.simorg, speed));
    }
    assert!(ratios.len() > 50, "walked {} frames", ratios.len());
    ratios
}

#[test]
fn the_player_moves_every_rendered_frame() {
    let mut game = joined();
    for fps in [107.5, 165.0, 60.0] {
        let dt = 1.0 / fps;
        let ratios = steps(&mut game, dt);
        // Commands are whole milliseconds: a frame may be one shorter or longer than its time.
        let slack = 0.001 / dt + 0.06;
        eprintln!("{fps} fps: {} frames, {:.4}", ratios.len(), spread(&ratios));
        let (min, max) = ratios
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), &r| (a.min(r), b.max(r)));
        assert!(
            min > 1.0 - slack && max < 1.0 + slack,
            "{fps} fps: a frame moves {min:.3} to {max:.3} of its share"
        );
    }
}

#[test]
fn a_hitch_is_one_frame_of_at_most_250_ms() {
    let mut game = joined();
    let mut walker = Walker::default();
    for _ in 0..20 {
        let cmd = walker.command(0.01);
        game.connection_mut().queue_cmd(cmd);
        game.frame(0.01);
    }
    let time = game.server().sv_time();
    let cmd = walker.command(0.25);
    assert_eq!(cmd.msec, 250);
    game.connection_mut().queue_cmd(cmd);
    game.frame(0.7);
    assert!((game.server().sv_time() - time - 0.25).abs() < 1e-9);
    for _ in 0..20 {
        let cmd = walker.command(0.01);
        game.connection_mut().queue_cmd(cmd);
        game.frame(0.01);
    }
    // The server ran all 250 ms of the command, so the prediction still fits.
    let checks = game.connection().predictor().checks();
    assert!(checks.len() >= 21);
    for c in checks.iter().rev().take(21) {
        assert!(
            c.error < 0.1 && !c.teleport,
            "off by {} after the hitch",
            c.error
        );
    }
}

/// A caller that joins the moment the game has started is in it at once: the team menu of
/// `JoiningThink` is already up, so it cannot come after the `jointeam` and undo it.
#[test]
fn joining_right_after_the_start_works() {
    let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
    let map = cs_assets::demo_pack::DEMO_MAP_NAME;
    let mut game = LocalGame::start_boxed(&vfs, map, &LocalOptions::repeatable()).expect("start");
    let slot = usize::from(game.connection().player_slot().expect("slot"));
    game.connection_mut().execute_local("jointeam 2");
    game.run_frames(4);
    game.connection_mut().execute_local("joinclass 1");
    game.run_frames(8);
    let player = game.server().game().state().players[slot]
        .as_ref()
        .expect("player");
    assert_eq!(player.team, Team::Ct);
    assert_eq!(player.num_spawns, 1, "spawned: {:?}", player.joining);
    let weapons = game.connection().client_data().map_or(0, |c| c.weapons);
    assert_ne!(weapons, 0, "the client has the weapons");
}
