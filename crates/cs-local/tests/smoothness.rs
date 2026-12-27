//! How smoothly a game with bots moves in the client's own server: the player's steps and the
//! drawn steps of the bots, at several frame rates with uneven frames. No game directory needed.

use std::collections::BTreeMap;

use cs_clientcore::interp::EmitInputs;
use cs_game::player::Team;
use cs_local::{LocalGame, LocalOptions};
use cs_proto48::delta::GoldSrcUserCmd;
use glam::Vec3;

const IN_JUMP: u16 = 1 << 1;
const IN_FORWARD: u16 = 1 << 3;
const SECONDS: f64 = 20.0;

fn game_with_bots() -> Box<LocalGame> {
    let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
    let map = cs_assets::demo_pack::DEMO_MAP_NAME;
    let options = LocalOptions {
        bots: 4,
        initial_cvars: vec![
            ("mp_freezetime".into(), "0".into()),
            ("mp_roundtime".into(), "9".into()),
            // All in one team, so everyone stays alive.
            ("bot_join_team".into(), "ct".into()),
            ("mp_limitteams".into(), "0".into()),
            ("mp_autoteambalance".into(), "0".into()),
        ],
        ..LocalOptions::repeatable()
    };
    let mut game = LocalGame::start_boxed(&vfs, map, &options).expect("start");
    let world = cs_local::load_server_map(&vfs, map)
        .expect("map")
        .collision_arc();
    game.connection_mut().set_world_collision(world);
    game.connection_mut().execute_local("jointeam 2");
    game.run_frames(4);
    game.connection_mut().execute_local("joinclass 1");
    game.run_frames(300);
    let slot = usize::from(game.connection().player_slot().expect("slot"));
    let player = game.server().game().state().players[slot].as_ref();
    assert!(player.is_some_and(|p| p.team == Team::Ct && p.health > 0.0));
    game
}

/// Uneven frame times: most a little off, one in a hundred twice as long.
struct Jitter(u32);

impl Jitter {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.0 >> 8) / f64::from(1u32 << 24)
    }

    fn frame(&mut self, fps: f64) -> f64 {
        let long = self.next() < 0.01;
        (0.85 + 0.3 * self.next()) * if long { 2.0 } else { 1.0 } / fps
    }
}

#[derive(Default, Debug)]
struct Report {
    /// The player's steps over what its speed gives in the time of the command.
    steps: Vec<f64>,
    errors: Vec<f32>,
    /// Client clock less the time of the newest update, in seconds.
    clock: Vec<f64>,
    /// The drawn speed of a bot over its speed on the server, while that is steady.
    bots: Vec<f64>,
    /// The same for where the original draws it.
    original: Vec<f64>,
    /// How far a bot is drawn from where the original draws it, in units.
    off: Vec<f64>,
    /// Seconds between two commands of a bot.
    commands: Vec<f64>,
}

fn quantile(v: &[f64], q: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q) as usize]
}

fn spread(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
}

/// What a bot was after one of its commands.
#[derive(Clone, Copy)]
struct Moved {
    time: f64,
    origin: Vec3,
    velocity: Vec3,
}

/// `CL_PureOrigin` (hw.dll `0x101a0a10`): where the original draws a player at `at`.
fn original_origin(path: &[Moved], at: f64) -> Vec3 {
    let newer = path.partition_point(|m| m.time < at);
    let next = newer.clamp(1, path.len() - 1);
    let (a, b) = (path[next - 1], path[next]);
    let f = ((at - a.time) / (b.time - a.time)).clamp(0.0, 1.2);
    a.origin + (b.origin - a.origin) * f as f32
}

/// The speed of a bot that has run straight on for all of `path`.
fn steady_speed(path: &[Moved]) -> Option<f64> {
    let v = path.last()?.velocity;
    let steady = path.iter().all(|m| m.velocity.distance(v) < 2.0);
    (steady && v.length() > 200.0).then(|| f64::from(v.length()))
}

fn play(fps: f64) -> Report {
    let mut game = game_with_bots();
    let mut jitter = Jitter(fps as u32);
    let mut report = Report::default();
    let (mut elapsed, mut remainder) = (0.0, 0.0);
    let mut last: Option<(Vec3, f64)> = None;
    let mut paths: BTreeMap<u16, Vec<Moved>> = BTreeMap::new();
    let mut drawn: BTreeMap<u16, (f64, Vec3, Vec3)> = BTreeMap::new();
    let mut apart = 0.0;
    while elapsed < SECONDS {
        let dt = jitter.frame(fps);
        elapsed += dt;
        remainder += dt * 1000.0;
        let msec = f64::floor(remainder);
        remainder -= msec;
        let strafe = if (elapsed as u32).is_multiple_of(2) {
            400.0
        } else {
            -400.0
        };
        let jump = elapsed % 3.0 < 0.05;
        game.connection_mut().queue_cmd(GoldSrcUserCmd {
            msec: msec as u8,
            buttons: IN_FORWARD | if jump { IN_JUMP } else { 0 },
            forwardmove: 400.0,
            sidemove: strafe,
            viewangles: Vec3::new(0.0, (elapsed * 90.0) as f32, 0.0),
            ..GoldSrcUserCmd::default()
        });
        game.frame(dt);

        let (now, clock_time) = {
            let clock = &game.connection().frames().clock;
            report.clock.push(clock.time - clock.mtime[0]);
            (elapsed, clock.time)
        };
        let origin = game.connection().predictor().prediction().simorg;
        let local = game.connection().player_slot().expect("slot") + 1;
        for number in (1..=game.server().edicts().max_clients()).filter(|n| *n != local) {
            let edict = game.server().edicts().client(number - 1);
            let Some(ent) = game.server().edicts().get(edict) else {
                continue;
            };
            // Whoever runs into a bot is stopped where the server has it, not where it is drawn.
            if ent.vars.origin.distance(origin) < 120.0 {
                apart = now + 0.5;
            }
            let path = paths.entry(u16::from(number)).or_default();
            // An update carries whole milliseconds in hundredths of a second
            // (`SV_AddToFullPack`, `DT_TIMEWINDOW_8`).
            let millis = (f64::from(ent.vars.animtime) * 1000.0).trunc() / 1000.0;
            let time = f64::from((millis as f32 * 100.0).trunc() / 100.0);
            if let Some(last) = path.last()
                && last.time != time
            {
                report.commands.push(time - last.time);
            }
            if path.last().is_none_or(|last| last.time != time) {
                path.push(Moved {
                    time,
                    origin: ent.vars.origin,
                    velocity: ent.vars.velocity,
                });
                path.retain(|m| time - m.time < 0.3);
            }
        }

        let predictor = game.connection().predictor();
        let p = predictor.prediction();
        assert!(p.predicted);
        let speed = f64::from(p.simvel.truncate().length());
        if now > apart {
            if let Some(check) = predictor.checks().back() {
                report.errors.push(check.error);
            }
            if let Some((from, before)) = last
                && speed > 150.0
                && before > 150.0
                && msec > 0.0
            {
                let moved = f64::from((origin - from).truncate().length());
                report.steps.push(moved / (speed * msec / 1000.0));
            }
        }
        last = Some((origin, speed));

        let shown = game.connection_mut().frames_mut().emit(&EmitInputs {
            simorg: Some(origin),
            standing_on: None,
            carried: Vec3::ZERO,
        });
        let before = std::mem::take(&mut drawn);
        for e in &shown.entities {
            // Before, the client sent no commands, so updates came again and the rounded times
            // of a bot's commands with them.
            let at = clock_time - 0.1;
            let Some(path) = paths.get(&e.number).filter(|_| now > 0.5) else {
                continue;
            };
            let expected = original_origin(path, at);
            drawn.insert(e.number, (clock_time, e.origin, expected));
            let Some((then, from, expected_from)) = before.get(&e.number) else {
                continue;
            };
            report.off.push(f64::from(e.origin.distance(expected)));
            if let Some(speed) = steady_speed(path) {
                let even = speed * (clock_time - then);
                report.bots.push(f64::from(e.origin.distance(*from)) / even);
                let moved = expected.distance(*expected_from);
                report.original.push(f64::from(moved) / even);
            }
        }
    }
    report
}

#[test]
fn a_game_with_bots_is_smooth_at_every_frame_rate() {
    for fps in [60.0, 100.0, 144.0, 300.0] {
        let r = play(fps);
        let worst = r.errors.iter().copied().fold(0.0, f32::max);
        eprintln!(
            "{fps} fps: steps {} spread {:.4}; error max {worst:.4}; clock {:.2}..{:.2} ms; \
             bot commands {:.1}..{:.1} ms; bot steps {} mean {:.3} spread {:.3}, {:.2}..{:.2}, \
             original spread {:.3}; off {:.3}, max {:.3}",
            r.steps.len(),
            spread(&r.steps),
            quantile(&r.clock, 0.0) * 1e3,
            quantile(&r.clock, 1.0) * 1e3,
            quantile(&r.commands, 0.01) * 1e3,
            quantile(&r.commands, 0.99) * 1e3,
            r.bots.len(),
            r.bots.iter().sum::<f64>() / r.bots.len() as f64,
            spread(&r.bots),
            quantile(&r.bots, 0.01),
            quantile(&r.bots, 0.99),
            spread(&r.original),
            quantile(&r.off, 0.5),
            quantile(&r.off, 1.0),
        );
        // Enough of everything was seen.
        assert!(r.steps.len() > 300 && r.errors.len() > 300);
        assert!(r.bots.len() > 100 && r.off.len() > 1000);
        assert!(
            spread(&r.steps) < 0.01,
            "{fps} fps: the player's steps are uneven"
        );
        assert!(worst < 0.2, "{fps} fps: prediction error {worst}");
        // The rest is the rounding of an origin to 1/32 unit on the way.
        assert!(
            quantile(&r.off, 1.0) < 0.1,
            "{fps} fps: a bot is not drawn where the original draws it"
        );
        assert!(
            (spread(&r.bots) - spread(&r.original)).abs() < 0.02,
            "{fps} fps: the bots' steps are less even than the original's"
        );
        // One command every 1/30 s, at the first frame after it.
        let frames = 1.0 / fps;
        let mean = r.commands.iter().sum::<f64>() / r.commands.len() as f64;
        assert!(
            (1.0 / 30.0 - 0.001..1.0 / 30.0 + 1.5 * frames).contains(&mean),
            "{fps} fps: a bot runs a command every {mean} s"
        );
        // Before, the clock ran up to 32 ms off.
        assert!(
            r.clock.iter().all(|c| c.abs() < 0.001),
            "{fps} fps: the client clock leaves the server's"
        );
    }
}
