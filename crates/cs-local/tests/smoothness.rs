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
        ..LocalOptions::default()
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
    /// The drawn speed of a bot over its mean speed in the frames around.
    bots: Vec<f64>,
    /// How old the shown bot positions are, in seconds.
    age: Vec<f64>,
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

/// When the bot was where it is drawn, from its positions on the server (newest last).
fn time_at(path: &[(f64, Vec3)], drawn: Vec3) -> Option<f64> {
    let mut best: Option<(f32, f64)> = None;
    for w in path.windows(2) {
        let ((t0, a), (t1, b)) = (w[0], w[1]);
        let ab = b - a;
        if ab.length_squared() < 0.01 {
            continue;
        }
        let f = ((drawn - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
        let off = (a + ab * f).distance(drawn);
        if best.is_none_or(|(o, _)| off < o) {
            best = Some((off, t0 + (t1 - t0) * f64::from(f)));
        }
    }
    best.filter(|(off, _)| *off < 1.0).map(|(_, t)| t)
}

fn play(fps: f64) -> Report {
    let mut game = game_with_bots();
    let mut jitter = Jitter(fps as u32);
    let mut report = Report::default();
    let (mut elapsed, mut remainder) = (0.0, 0.0);
    let mut last: Option<(Vec3, f64)> = None;
    let mut drawn: BTreeMap<u16, Vec<(f64, Vec3)>> = BTreeMap::new();
    let mut paths: BTreeMap<u16, Vec<(f64, Vec3)>> = BTreeMap::new();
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

        let predictor = game.connection().predictor();
        if let Some(check) = predictor.checks().back() {
            report.errors.push(check.error);
        }
        let p = predictor.prediction();
        assert!(p.predicted);
        let (origin, speed) = (p.simorg, f64::from(p.simvel.truncate().length()));
        if let Some((from, before)) = last
            && speed > 150.0
            && before > 150.0
            && msec > 0.0
        {
            let moved = f64::from((origin - from).truncate().length());
            report.steps.push(moved / (speed * msec / 1000.0));
        }
        last = Some((origin, speed));

        let time = game.server().sv_time();
        let clock = &game.connection().frames().clock;
        report.clock.push(clock.time - clock.mtime[0]);
        let local = game.connection().player_slot().expect("slot") + 1;
        for number in (1..=game.server().edicts().max_clients()).filter(|n| *n != local) {
            let edict = game.server().edicts().client(number - 1);
            if let Some(ent) = game.server().edicts().get(edict)
                && ent.vars.health > 0.0
            {
                let path = paths.entry(u16::from(number)).or_default();
                path.push((time, ent.vars.origin));
                path.retain(|(t, _)| time - t < 0.4);
            }
        }
        let shown = game.connection_mut().frames_mut().emit(&EmitInputs {
            simorg: Some(origin),
            standing_on: None,
        });
        for e in &shown.entities {
            let Some(path) = paths.get(&e.number) else {
                continue;
            };
            drawn.entry(e.number).or_default().push((time, e.origin));
            if path.last().is_none_or(|(t, _)| *t < time) {
                continue;
            }
            let moving = path
                .first()
                .is_some_and(|(_, o)| o.distance(e.origin) > 20.0);
            if moving && let Some(t) = time_at(path, e.origin) {
                report.age.push(time - t);
            }
        }
    }
    for path in drawn.values() {
        // A mean over about 0.1 s.
        let half = (fps * 0.05) as usize;
        for i in half + 1..path.len().saturating_sub(half) {
            let speed = |a: usize, b: usize| {
                let gone: f32 = (a + 1..=b).map(|k| path[k].1.distance(path[k - 1].1)).sum();
                f64::from(gone) / (path[b].0 - path[a].0)
            };
            let mean = speed(i - half - 1, i + half);
            if (150.0..400.0).contains(&mean) {
                report.bots.push(speed(i - 1, i) / mean);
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
             bot steps {} spread {:.3}, {:.2}..{:.2}; age {:.1}..{:.1} ms, spread {:.2}",
            r.steps.len(),
            spread(&r.steps),
            quantile(&r.clock, 0.0) * 1e3,
            quantile(&r.clock, 1.0) * 1e3,
            r.bots.len(),
            spread(&r.bots),
            quantile(&r.bots, 0.01),
            quantile(&r.bots, 0.99),
            quantile(&r.age, 0.01) * 1e3,
            quantile(&r.age, 0.99) * 1e3,
            spread(&r.age) * 1e3,
        );
        // Enough of everything was seen.
        assert!(r.steps.len() > 500 && r.errors.len() > 500);
        assert!(r.bots.len() > 1000 && r.age.len() > 1000);
        assert!(
            spread(&r.steps) < 0.03,
            "{fps} fps: the player's steps are uneven"
        );
        assert!(worst < 1.0, "{fps} fps: prediction error {worst}");
        // Before, the clock ran up to 32 ms off.
        assert!(
            r.clock.iter().all(|c| c.abs() < 0.001),
            "{fps} fps: the client clock leaves the server's"
        );
    }
}
