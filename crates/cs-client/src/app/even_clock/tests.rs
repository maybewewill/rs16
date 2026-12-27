//! The real client with a local game on a map made in code, without a window: the input is written
//! in seconds and the pictures come at any rate.

use super::*;
use crate::win_mouse::tests::{AREA, FakeCursor};
use cs_assets::test_maps::{Block, MapSource, TestMap, Thing, game_with};
use cs_clientcore::tempents::FxRandom;

/// What a command left: everything the prediction and the server say of the player.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    at: f64,
    origin: Vec3,
    velocity: Vec3,
    on_ground: bool,
    /// Pitch and yaw.
    view: (f32, f32),
    /// Bits and all: the whole state of the prediction, the client data of the server, the view and
    /// the buttons.
    all: String,
}

/// What a picture showed.
#[derive(Debug, Clone, Copy)]
struct Picture {
    at: f64,
    origin: Vec3,
}

#[derive(Debug, Clone, Copy)]
enum Act {
    Key(&'static str, bool),
    /// A notch of the wheel.
    Wheel,
    Mouse(f64, f64),
}

/// How the events reach the client.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Feed {
    /// Each when it happens: the client waits for its next picture.
    AtOnce,
    /// All that came since the last picture at once: it took all the time to draw.
    WithPicture,
}

/// Input over real time.
struct Scene {
    name: &'static str,
    start: Vec3,
    seconds: f64,
    /// A key and when it is held.
    keys: Vec<(&'static str, f64, f64)>,
    wheel: Vec<f64>,
    /// From when to when the mouse moves by how much every millisecond.
    turns: Vec<(f64, f64, f64, f64)>,
}

/// When the events of a scene come.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Timing {
    /// All on the steps of 10 ms.
    OnSteps,
    /// Keys at odd moments, the mouse a thousand times a second.
    Anywhere,
}

const CENTER: f32 = 37.0;

/// Four lanes along x: a plain floor, crates to jump on with a duck, a hill, and a wall with a
/// ladder.
fn course() -> TestMap {
    let mut map = MapSource::room((-4000.0, -1000.0, 0.0), (4000.0, 1000.0, 1000.0));
    for (class, y) in [
        ("info_player_start", -900.0),
        ("info_player_deathmatch", 900.0),
    ] {
        for n in 0..4 {
            map.thing(Thing::at(class, -3900.0 + 80.0 * n as f32, y, CENTER));
        }
    }
    for n in 1..4 {
        let x = 200.0 + 110.0 * n as f32;
        let top = 56.0 * n as f32;
        map.block(Block::solid((x, -60.0, 0.0), (x + 110.0, 60.0, top)));
    }
    // Up at 27 degrees and down at 45.
    map.block(
        Block::solid((200.0, 300.0, 0.0), (800.0, 500.0, 200.0))
            .cut((-1.0, 0.0, 2.0), (200.0, 0.0, 0.0))
            .cut((1.0, 0.0, 1.0), (800.0, 0.0, 0.0)),
    );
    map.block(Block::solid((300.0, 700.0, 0.0), (500.0, 900.0, 256.0)));
    map.thing(Thing::new("func_ladder").volume((292.0, 780.0, 0.0), (300.0, 820.0, 256.0)));
    TestMap {
        name: "kz_course",
        source: map,
    }
}

/// Every `step` from `from` to `to`.
fn every(step: f64, from: f64, to: f64) -> Vec<f64> {
    let count = ((to - from) / step).round() as u32;
    (0..count).map(|n| from + f64::from(n) * step).collect()
}

/// Runs, jumps once and turns five times in the air, a strafe key with each turn.
fn long_jump() -> Scene {
    let mut keys = vec![("w", 0.0, 1.2), ("space", 1.2, 1.25)];
    let mut turns = Vec::new();
    for n in 0..5 {
        let from = 1.22 + 0.13 * f64::from(n);
        let (key, dx) = if n % 2 == 0 { ("a", -3.0) } else { ("d", 3.0) };
        keys.push((key, from, from + 0.13));
        turns.push((from, from + 0.13, dx, 0.0));
    }
    Scene {
        name: "long jump",
        start: Vec3::new(-3000.0, -600.0, CENTER),
        seconds: 2.4,
        keys,
        wheel: Vec::new(),
        turns,
    }
}

/// Jumps on and on with the wheel, and a strafe key with every turn of the mouse.
fn strafe_jumps() -> Scene {
    let mut keys = vec![("w", 0.0, 0.8)];
    let mut turns = Vec::new();
    for n in 0..14 {
        let from = 0.8 + 0.3 * f64::from(n);
        let (key, dx) = if n % 2 == 0 { ("a", -2.0) } else { ("d", 2.0) };
        keys.push((key, from, from + 0.3));
        turns.push((from, from + 0.3, dx, 0.0));
    }
    Scene {
        name: "strafe jumps",
        start: Vec3::new(-3000.0, -600.0, CENTER),
        seconds: 5.0,
        keys,
        wheel: every(0.03, 0.8, 5.0),
        turns,
    }
}

fn scenes() -> Vec<Scene> {
    let run = Scene {
        name: "run, walk and stop",
        start: Vec3::new(-3000.0, -600.0, CENTER),
        seconds: 3.0,
        keys: vec![
            ("w", 0.0, 1.0),
            ("d", 0.5, 1.4),
            ("shift", 1.4, 2.2),
            ("a", 1.4, 2.5),
            ("leftarrow", 1.7, 2.6),
        ],
        wheel: Vec::new(),
        turns: vec![(0.3, 1.3, 1.0, 0.5), (1.5, 2.0, -2.0, -1.0)],
    };
    let mut keys = vec![("w", 0.0, 4.2)];
    for n in 0..5 {
        let at = 0.9 + 0.6 * f64::from(n);
        keys.extend([("space", at, at + 0.04), ("ctrl", at + 0.05, at + 0.45)]);
    }
    let crates = Scene {
        name: "duck jumps",
        start: Vec3::new(100.0, 0.0, CENTER),
        seconds: 4.4,
        keys,
        wheel: Vec::new(),
        turns: Vec::new(),
    };
    let hill = Scene {
        name: "slope",
        start: Vec3::new(50.0, 400.0, CENTER),
        seconds: 4.5,
        keys: vec![("w", 0.0, 4.4), ("space", 1.5, 1.6), ("a", 2.0, 2.2)],
        wheel: vec![2.75, 3.0],
        turns: vec![(1.8, 2.4, 0.5, 0.0), (2.6, 3.2, -0.5, 0.0)],
    };
    let ladder = Scene {
        name: "ladder",
        start: Vec3::new(240.0, 800.0, CENTER),
        seconds: 3.6,
        keys: vec![("w", 0.2, 2.6), ("a", 0.9, 1.0), ("space", 2.6, 2.7)],
        wheel: Vec::new(),
        turns: vec![(0.0, 0.3, 0.0, -3.0), (2.8, 3.2, 2.0, 2.0)],
    };
    vec![run, long_jump(), strafe_jumps(), crates, hill, ladder]
}

impl Scene {
    fn events(&self, timing: Timing) -> Vec<(f64, Act)> {
        let mut odd = 0;
        // Up to 9.6 ms later than on the step.
        let mut place = |at: f64| match timing {
            Timing::OnSteps => at,
            Timing::Anywhere => {
                odd = (odd + 7) % 17;
                at + f64::from(odd) * 0.0006
            }
        };
        let mut events = Vec::new();
        for &(key, from, to) in &self.keys {
            events.push((place(from), Act::Key(key, true)));
            events.push((place(to), Act::Key(key, false)));
        }
        for &at in &self.wheel {
            events.push((place(at), Act::Wheel));
        }
        for &(from, to, dx, dy) in &self.turns {
            let (step, late) = match timing {
                Timing::OnSteps => (0.01, 0.0),
                Timing::Anywhere => (0.001, 0.00037),
            };
            let counts = step * 1000.0;
            let report = |at| (at + late, Act::Mouse(dx * counts, dy * counts));
            events.extend(every(step, from, to).into_iter().map(report));
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        events
    }
}

/// The times of the pictures.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Rate {
    Even(u32),
    /// From 1 to 40 ms, mixed.
    Uneven,
}

const RATES: [Rate; 8] = [
    Rate::Even(30),
    Rate::Even(60),
    Rate::Even(100),
    Rate::Even(144),
    Rate::Even(240),
    Rate::Even(360),
    Rate::Even(1000),
    Rate::Uneven,
];

impl Rate {
    fn pictures(self, seconds: f64) -> Vec<f64> {
        let mut times = Vec::new();
        match self {
            Self::Even(rate) => {
                let count = (seconds * f64::from(rate) - 1e-6).ceil() as u32;
                let at = |n| f64::min(f64::from(n) / f64::from(rate), seconds);
                times.extend((1..=count).map(at));
            }
            Self::Uneven => {
                let (mut at, mut seed) = (0.0, 12345_u32);
                while at < seconds {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    at += 0.001 + f64::from((seed >> 16) % 3900) * 1e-5;
                    times.push(f64::min(at, seconds));
                }
            }
        }
        times
    }

    fn name(self) -> String {
        match self {
            Self::Even(rate) => format!("{rate} fps"),
            Self::Uneven => "1 to 40 ms".into(),
        }
    }
}

impl Cs16App {
    pub(super) fn note_step(&mut self) {
        if self.even.now.is_none() {
            return;
        }
        let at = self.session.now();
        let view = (self.camera.pitch_deg, self.camera.yaw_deg);
        let buttons = self.last_buttons;
        let step = self.session.with_local_game_mut(|game| {
            let conn = game.connection();
            let p = conn.predictor().prediction();
            Step {
                at,
                origin: p.simorg,
                velocity: p.simvel,
                on_ground: p.onground >= 0,
                view,
                all: format!("{p:?} {:?} {view:?} {buttons}", conn.client_data()),
            }
        });
        self.even.way.push(step.expect("a local game"));
    }
}

struct Rig {
    app: Cs16App,
    start: Instant,
    /// When the script began, in the time of the session.
    from: f64,
    /// Seconds since `start` of the last picture.
    at: f64,
}

impl Rig {
    /// A living player at `origin`, looking along x.
    fn new(clock: &str, origin: Vec3) -> Self {
        let mut rig = Self::on(course(), clock);
        rig.place(origin);
        rig
    }

    /// A living player on the map.
    fn on(map: TestMap, clock: &str) -> Self {
        let mut app = Cs16App::new(LaunchConfig {
            headless: true,
            ..LaunchConfig::default()
        });
        // Not what a `config.cfg` in the folder of the test says.
        app.cvars = CVarRegistry::new_with_defaults();
        app.vfs = Some(game_with([&map]));
        for (name, value) in [("bot_quota", "0"), ("mp_freezetime", "0")] {
            app.cvars.set(name, value);
        }
        app.cvars.set("cl_cmd_100hz", clock);
        app.cvars
            .execute_script("bind mwheeldown +jump\nbind leftarrow +left\n");
        app.headless_fixed_dt = Some(0.01);
        app.start_local_map(map.name);
        // The game gives the body one of several animations.
        let seeded = app
            .session
            .with_local_game_mut(|game| game.cs_game_mut().seed_random(1));
        assert!(seeded.is_some());
        for _ in 0..200 {
            app.render_and_step(None);
            if app.is_in_game() {
                break;
            }
        }
        app.session.send_stringcmd("jointeam 2");
        app.session.send_stringcmd("joinclass 1");
        for _ in 0..200 {
            app.menu_ui.visible = false;
            app.motd_ui.open = false;
            app.session.with_hud_mut(|h| {
                h.close_vgui_menus();
                h.menu = None;
            });
            app.buy_team_class_ui.close();
            app.render_and_step(None);
        }
        assert!(app.frame_view.alive && app.wants_mouse_capture());
        Self {
            app,
            start: Instant::now(),
            from: 0.0,
            at: 0.0,
        }
    }

    /// Puts the player there and lets the view come to rest.
    fn place(&mut self, origin: Vec3) {
        let app = &mut self.app;
        app.headless_fixed_dt = Some(0.01);
        let placed = app
            .session
            .with_local_game_mut(|game| game.set_client_origin(0, origin));
        assert_eq!(placed, Some(true));
        (app.camera.pitch_deg, app.camera.yaw_deg) = (0.0, 0.0);
        for _ in 0..100 {
            app.render_and_step(None);
        }
        let stands = app.frame_view.player_origin;
        assert!(stands.distance(origin) < 2.0, "{stands} {origin}");
        self.begin();
    }

    /// From now on the time of the test counts.
    fn begin(&mut self) {
        let app = &mut self.app;
        app.headless_fixed_dt = None;
        self.start = Instant::now();
        self.at = 0.0;
        self.from = app.session.now();
        app.last_frame = self.start;
        app.even.now = Some(self.start);
        app.even.way.clear();
    }

    fn when(&self, at: f64) -> Instant {
        self.start + Duration::from_secs_f64(at)
    }

    fn act(&mut self, act: Act) {
        let app = &mut self.app;
        match act {
            Act::Key(key, down) => {
                app.handle_bound_key(key, down, None);
            }
            Act::Wheel => {
                app.handle_bound_key("mwheeldown", true, None);
                app.handle_bound_key("mwheeldown", false, None);
            }
            Act::Mouse(dx, dy) => app.raw_mouse_motion(dx, dy),
        }
    }

    /// An event at `at` while the client waits for its next picture.
    fn act_at(&mut self, at: f64, act: Act) {
        self.app.even.now = Some(self.when(at));
        self.app.even.live = true;
        assert!(!self.app.input_comes(None));
        self.act(act);
    }

    fn picture(&mut self, at: f64) -> Picture {
        self.app.frame_due = Some(self.when(at));
        assert!(!self.app.render_and_step(None));
        self.at = at;
        if !self.app.has_even_clock() {
            self.app.note_step();
        }
        Picture {
            at,
            origin: self.app.frame_view.player_origin,
        }
    }

    fn play(&mut self, events: &[(f64, Act)], pictures: &[f64], feed: Feed) -> Vec<Picture> {
        let mut events = events.iter().peekable();
        let mut shown = Vec::new();
        for &at in pictures {
            // The clock of the system counts whole nanoseconds.
            while let Some((when, act)) = events.next_if(|(when, _)| *when < at + 1e-8) {
                match feed {
                    Feed::AtOnce => self.act_at(*when, *act),
                    Feed::WithPicture => self.act(*act),
                }
            }
            shown.push(self.picture(at));
        }
        shown
    }
}

struct Played {
    way: Vec<Step>,
    pictures: Vec<Picture>,
}

fn play(scene: &Scene, clock: &str, rate: Rate, timing: Timing, feed: Feed) -> Played {
    let mut rig = Rig::new(clock, scene.start);
    let pictures = rate.pictures(scene.seconds);
    let pictures = rig.play(&scene.events(timing), &pictures, feed);
    let from = rig.from;
    let mut way = std::mem::take(&mut rig.app.even.way);
    for step in &mut way {
        step.at -= from;
    }
    Played { way, pictures }
}

fn furthest_apart(a: &[Step], b: &[Step]) -> f32 {
    assert_eq!(a.len(), b.len(), "as many commands");
    let apart = a.iter().zip(b).map(|(a, b)| a.origin.distance(b.origin));
    apart.fold(0.0, f32::max)
}

/// The furthest from leaving the floor to standing on it again, and the top speed.
fn jump_and_speed(way: &[Step]) -> (f32, f32) {
    let (mut longest, mut top, mut left) = (0.0_f32, 0.0_f32, way[0].origin);
    let mut before = &way[0];
    for step in way {
        top = top.max(step.velocity.truncate().length());
        if before.on_ground && !step.on_ground {
            left = before.origin;
        }
        if step.on_ground && !before.on_ground {
            longest = longest.max((step.origin - left).truncate().length());
        }
        before = step;
    }
    (longest, top)
}

/// Runs `one` for every scene at once: each has a client and a server of its own.
fn for_every_scene(scenes: Vec<Scene>, one: impl Fn(&Scene) -> String + Sync) {
    std::thread::scope(|scope| {
        let one = &one;
        let running: Vec<_> = scenes
            .iter()
            .map(|scene| {
                std::thread::Builder::new()
                    .stack_size(8 << 20)
                    .spawn_scoped(scope, move || one(scene))
                    .expect("a thread")
            })
            .collect();
        for scene in running {
            match scene.join() {
                Ok(said) => print!("{said}"),
                Err(why) => std::panic::resume_unwind(why),
            }
        }
    });
}

fn assert_same_way(played: &Played, other: &Played, what: &str) {
    assert_eq!(played.way.len(), other.way.len(), "{what}");
    for (n, (a, b)) in played.way.iter().zip(&other.way).enumerate() {
        assert_eq!(a.all, b.all, "{what}: command {n}");
    }
}

/// Bit for bit: the state of the prediction, what the server says and the view after every command.
/// The events come while the client waits for its next picture.
#[test]
fn the_same_input_makes_the_same_way_at_any_frame_rate() {
    for_every_scene(scenes(), |scene| {
        for timing in [Timing::OnSteps, Timing::Anywhere] {
            let at_100 = play(scene, "1", Rate::Even(100), timing, Feed::AtOnce);
            assert_eq!(at_100.way.len(), (scene.seconds * 100.0).round() as usize);
            let moved = at_100.way[0]
                .origin
                .distance(at_100.way.last().unwrap().origin);
            assert!(moved > 100.0, "{}: {moved}", scene.name);
            for rate in RATES {
                let played = play(scene, "1", rate, timing, Feed::AtOnce);
                let what = format!("{} {timing:?} {}", scene.name, rate.name());
                assert_same_way(&played, &at_100, &what);
            }
        }
        String::new()
    });
}

/// At 100 pictures a second, which is what everybody plays the original with, both are the same.
#[test]
fn at_100_pictures_a_second_it_is_the_movement_of_the_original() {
    for_every_scene(scenes(), |scene| {
        for timing in [Timing::OnSteps, Timing::Anywhere] {
            let rate = Rate::Even(100);
            let ours = play(scene, "1", rate, timing, Feed::AtOnce);
            let original = play(scene, "0", rate, timing, Feed::AtOnce);
            assert_eq!(ours.way.len(), original.way.len());
            for (n, (a, b)) in ours.way.iter().zip(&original.way).enumerate() {
                let what = format!("{} {timing:?}: command {n}", scene.name);
                assert_eq!((a.origin, a.velocity), (b.origin, b.velocity), "{what}");
            }
        }
        String::new()
    });
}

/// A client that draws all the time sees the events once a picture, so one may count up to a
/// picture earlier. Keys on the steps of the commands lose nothing by it from 100 pictures a second
/// on. The way of the mouse is spread over the time of the picture.
#[test]
fn a_client_that_draws_all_the_time_takes_its_input_once_a_picture() {
    for_every_scene(scenes(), |scene| {
        let mut said = String::new();
        for timing in [Timing::OnSteps, Timing::Anywhere] {
            let at_100 = play(scene, "1", Rate::Even(100), timing, Feed::AtOnce);
            said += &format!("{:>18} {timing:?}, units apart at most:", scene.name);
            for rate in RATES {
                let played = play(scene, "1", rate, timing, Feed::WithPicture);
                let fast = matches!(rate, Rate::Even(100..));
                if timing == Timing::OnSteps && fast && scene.turns.is_empty() {
                    assert_same_way(&played, &at_100, &format!("{} {rate:?}", scene.name));
                }
                let apart = furthest_apart(&played.way, &at_100.way);
                said += &format!("  {} {apart:.2}", rate.name());
            }
            said += "\n";
        }
        said
    });
}

/// The longest jump and the top speed at each rate, with the movement of the original and with ours.
#[test]
fn the_original_jumps_as_far_as_its_frame_rate_lets_it_and_we_do_not() {
    for_every_scene(vec![long_jump(), strafe_jumps()], |scene| {
        let mut said = format!(
            "{}: longest jump and top speed in units, and commands\n{:>14} {:>26} {:>26} {:>26}\n",
            scene.name, "", "cl_cmd_100hz 0", "1, waits for its pictures", "1, draws all the time"
        );
        let mut results = [Vec::new(), Vec::new(), Vec::new()];
        for rate in RATES {
            said += &format!("{:>14}", rate.name());
            for (column, (clock, feed)) in [
                ("0", Feed::AtOnce),
                ("1", Feed::AtOnce),
                ("1", Feed::WithPicture),
            ]
            .into_iter()
            .enumerate()
            {
                let played = play(scene, clock, rate, Timing::Anywhere, feed);
                let (jump, speed) = jump_and_speed(&played.way);
                said += &format!(" {jump:>10.2} {speed:>8.2} {:>6}", played.way.len());
                results[column].push((jump, speed));
            }
            said += "\n";
        }
        let [original, ours, busy] = results;
        assert!(ours.iter().all(|r| *r == ours[0]), "{said}");
        let spread = |of: &[(f32, f32)]| {
            let speeds = || of.iter().map(|r| r.1);
            speeds().fold(0.0, f32::max) - speeds().fold(f32::MAX, f32::min)
        };
        assert!(spread(&original) > 15.0, "{said}");
        assert!(spread(&busy) < spread(&original), "{said}");
        said
    });
}

/// 1.5 s of running straight ahead after a start, at `rate`.
fn steady_run(rate: u32) -> Vec<Picture> {
    let scene = Scene {
        keys: vec![("w", 0.0, 9.0)],
        turns: Vec::new(),
        wheel: Vec::new(),
        seconds: 3.0,
        ..long_jump()
    };
    let played = play(
        &scene,
        "1",
        Rate::Even(rate),
        Timing::OnSteps,
        Feed::WithPicture,
    );
    let mut pictures = played.pictures;
    pictures.retain(|p| p.at > 1.5);
    pictures
}

#[test]
fn every_picture_of_a_steady_run_moves_by_the_same_step() {
    for rate in [144, 240, 1000] {
        let pictures = steady_run(rate);
        assert!(pictures.len() > rate as usize);
        // The eye has the bob of the walk along the view in it, which is a wave of its own.
        let steps: Vec<f32> = pictures
            .windows(2)
            .map(|p| p[1].origin.x - p[0].origin.x)
            .collect();
        let least = steps.iter().copied().fold(f32::MAX, f32::min);
        let most = steps.iter().copied().fold(0.0, f32::max);
        let mean = steps.iter().sum::<f32>() / steps.len() as f32;
        println!(
            "{rate} fps: {} steps of {least:.5} to {most:.5} units, {:.3} % apart",
            steps.len(),
            (most - least) / mean * 100.0
        );
        assert!((mean - 250.0 / rate as f32).abs() < 0.001, "{mean}");
        assert!(least > 0.0 && (most - least) / mean < 0.02);
    }
}

/// The picture is where the commands have the player at the time of the picture: neither the time of
/// a command behind nor ahead.
#[test]
fn the_pictures_are_not_late() {
    for rate in [Rate::Even(240), Rate::Even(1000), Rate::Uneven] {
        for scene in [long_jump(), strafe_jumps()] {
            let played = play(&scene, "1", rate, Timing::Anywhere, Feed::AtOnce);
            let (mut worst, mut all, mut count) = (0.0_f32, 0.0_f32, 0);
            for picture in &played.pictures {
                let after = played.way.partition_point(|s| s.at < picture.at - 1e-6);
                let Some(next) = played.way.get(after).filter(|_| after > 0) else {
                    continue;
                };
                let last = &played.way[after - 1];
                let share = (picture.at - last.at) / (next.at - last.at);
                let exact = last.origin.lerp(next.origin, share as f32);
                let off = picture.origin.distance(exact);
                (worst, all, count) = (worst.max(off), all + off, count + 1);
            }
            let mean = all / count as f32;
            println!(
                "{} {}: {count} pictures, {mean:.4} units off on average, {worst:.3} at most",
                scene.name,
                rate.name()
            );
            assert!(count > 100);
            // At 250 units a second a picture that is 1 ms late is 0.25 units off.
            assert!(mean < 0.05, "{mean}");
            // A landing or a jump in the next command is the most the trial cannot know.
            assert!(worst < 3.0, "{worst}");
        }
    }
}

/// The view follows the mouse in every picture, whatever the commands do.
#[test]
fn the_view_has_the_whole_mouse_in_every_picture() {
    let mut rig = Rig::new("1", Vec3::new(-3000.0, -600.0, CENTER));
    for n in 1..=100 {
        rig.act(Act::Mouse(-5.0, 2.0));
        rig.picture(f64::from(n) / 240.0);
        let want = Vec3::new(n as f32 * 2.0 * 0.066, n as f32 * 5.0 * 0.066, 0.0);
        let got = Vec3::new(rig.app.camera.pitch_deg, rig.app.camera.yaw_deg, 0.0);
        // The yaw is on the grid of 65536 steps after every command.
        assert!(got.distance(want) < 0.006 * n as f32, "{n}: {got} {want}");
        assert!(got.distance(want) < 0.15, "{n}: {got} {want}");
    }
}

/// A press and its release between two commands, both in the same moment for the client.
#[test]
fn a_press_shorter_than_a_command_is_in_the_next_one() {
    const JUMP: u16 = 2;
    const ATTACK: u16 = 1;
    for feed in [Feed::AtOnce, Feed::WithPicture] {
        for (acts, button) in [
            (
                &[Act::Key("space", true), Act::Key("space", false)][..],
                JUMP,
            ),
            (&[Act::Wheel], JUMP),
            (
                &[Act::Key("mouse1", true), Act::Key("mouse1", false)],
                ATTACK,
            ),
        ] {
            for rate in [30, 60, 240, 1000] {
                let mut rig = Rig::new("1", Vec3::new(-3000.0, -600.0, CENTER));
                let events: Vec<_> = (0..acts.len())
                    .map(|n| (0.2012 + n as f64 * 0.003, acts[n]))
                    .collect();
                let mut had = Vec::new();
                for at in Rate::Even(rate).pictures(0.5) {
                    let before = rig.app.even.way.len();
                    let since = rig.at;
                    for (when, act) in events.iter().filter(|e| (since..at).contains(&e.0)) {
                        match feed {
                            Feed::AtOnce => rig.act_at(*when, *act),
                            Feed::WithPicture => rig.act(*act),
                        }
                    }
                    rig.picture(at);
                    had.push(rig.app.even.way.len() - before);
                }
                let what = format!("{acts:?} {feed:?} {rate}");
                assert_eq!(had.iter().sum::<usize>(), 50, "{what}");
                let word = format!(" {button}");
                let with = |s: &&Step| s.all.ends_with(&word);
                assert_eq!(rig.app.even.way.iter().filter(with).count(), 1, "{what}");
                if button == JUMP {
                    let up = |s: &Step| s.origin.z > CENTER + 10.0;
                    assert!(rig.app.even.way.iter().any(up), "{what}");
                }
            }
        }
    }
}

#[test]
fn a_hitch_makes_no_more_commands_than_the_original_would_run_time() {
    let mut rig = Rig::new("1", Vec3::new(-3000.0, -600.0, CENTER));
    rig.picture(0.005);
    assert_eq!(rig.app.even.way.len(), 0);
    rig.picture(2.005);
    assert_eq!(rig.app.even.way.len(), 25, "a quarter of a second counts");
    rig.picture(2.010);
    rig.picture(2.015);
    assert_eq!(rig.app.even.way.len(), 26);
}

/// `wait` in an alias lasts one command, at 1000 pictures a second as at 30: as long as it does in
/// the original at 100.
#[test]
fn a_wait_lasts_a_command() {
    let ducks = |clock: &str, rate: u32| {
        let mut rig = Rig::new(clock, Vec3::new(-3000.0, -600.0, CENTER));
        let actions = rig.app.cvars.execute_script("+duck;wait;wait;wait;-duck\n");
        rig.app.process_actions(actions, None);
        for at in Rate::Even(rate).pictures(0.2) {
            rig.picture(at);
        }
        let ducked = |s: &&Step| s.all.ends_with(" 4");
        rig.app.even.way.iter().filter(ducked).count()
    };
    let original = ducks("0", 100);
    assert!(original > 1);
    for rate in [30, 100, 1000] {
        assert_eq!(ducks("1", rate), original, "{rate} fps");
    }
}

/// One start of an animation of the gun: the model, the sequence, and when.
type Start = (String, i32, f64);

/// Draws, shoots, reloads and changes guns, once in the middle of a draw, and writes down what
/// every picture shows of the gun, and the starts of its animations.
fn use_guns(clock: &str, rate: u32, look_ahead: bool) -> (Vec<String>, Vec<Start>) {
    let mut rig = Rig::new(clock, Vec3::new(-3000.0, -600.0, CENTER));
    rig.app.even.blind = !look_ahead;
    // Which of its three animations a shot has is a throw of the effects' dice.
    let seeded = rig
        .app
        .session
        .with_local_game_mut(|game| game.connection_mut().fx_mut().rng = FxRandom::new(1));
    assert!(seeded.is_some());
    let mut script = [
        (1.403, "+attack"),
        (1.807, "-attack"),
        (2.103, "+reload"),
        (2.153, "-reload"),
        (5.603, "weapon_knife"),
        (5.803, "weapon_usp"),
        (6.803, "+attack"),
        (6.853, "-attack"),
    ]
    .into_iter()
    .peekable();
    let (mut pictures, mut starts) = (Vec::new(), Vec::<Start>::new());
    for at in Rate::Even(rate).pictures(8.5) {
        while let Some((when, line)) = script.next_if(|(when, _)| *when < at) {
            rig.app.even.now = Some(rig.when(when));
            rig.app.even.live = true;
            assert!(!rig.app.input_comes(None));
            let actions = rig.app.cvars.execute_script(&format!("{line}\n"));
            rig.app.process_actions(actions, None);
        }
        rig.picture(at);
        let gun = rig.app.frame_view.viewmodel.as_ref().expect("a gun");
        let (_, shots, _) = rig.app.session.local_crosshair_state();
        let start = f64::from(gun.animtime) - rig.from;
        let new = starts.last().is_none_or(|(path, sequence, when)| {
            (path, *sequence) != (&gun.path, gun.sequence) || (*when - start).abs() > 1e-6
        });
        if new {
            assert!(
                rig.app.even.in_picture > 0 || clock == "0" || starts.is_empty(),
                "{rate} fps, {at}: {gun:?} without a command"
            );
            starts.push((gun.path.clone(), gun.sequence, start));
        }
        pictures.push(format!("{at:.4} {gun:?} {shots}"));
    }
    (pictures, starts)
}

/// The look ahead tries the movement only: with it and without it every picture has the same gun
/// in the same animation. And the animations are those of the original at 100 pictures a second,
/// started in the first picture after the same command.
#[test]
fn the_look_ahead_starts_no_animation_of_the_gun() {
    let (_, original) = use_guns("0", 100, true);
    println!("the original at 100 fps: {original:?}");
    assert!(original.len() > 8, "{original:?}");
    for rate in [60, 100, 144, 240, 1000] {
        let (with, starts) = use_guns("1", rate, true);
        let (without, _) = use_guns("1", rate, false);
        assert_eq!(with, without, "{rate} fps");
        // At another rate the effects have thrown their dice more often or less: the three
        // animations of a shot of the USP (9 to 11) count as one.
        let names = |starts: &[Start]| -> Vec<(String, i32)> {
            let one = |(path, sequence, _): &Start| match (path.as_str(), sequence) {
                ("models/v_usp.mdl", 9..=11) => (path.clone(), 9),
                (_, sequence) => (path.clone(), *sequence),
            };
            starts.iter().map(one).collect()
        };
        assert_eq!(names(&starts), names(&original), "{rate} fps");
        let late = starts.iter().zip(&original).map(|(a, b)| (a.2 - b.2).abs());
        let latest = late.fold(0.0, f64::max);
        println!(
            "{rate} fps: {} starts, {latest:.4} s off at most",
            starts.len()
        );
        assert!(
            latest < 0.01 + 1.0 / f64::from(rate),
            "{rate} fps: {latest}"
        );
    }
}

/// What the original does once in every picture is done a hundred times a second: the crosshair
/// closes as fast at 1000 pictures a second as at 100.
#[test]
fn the_effects_take_the_steps_of_100_pictures_a_second() {
    let steps = |clock: &str, rate: u32| {
        let mut rig = Rig::new(clock, Vec3::new(-3000.0, -600.0, CENTER));
        let mut sum = 0;
        for at in Rate::Even(rate).pictures(1.0) {
            rig.picture(at);
            assert_eq!(
                rig.app.crosshair_state.steps,
                rig.app.session.view.effect_steps
            );
            sum += rig.app.crosshair_state.steps;
        }
        sum
    };
    for rate in [30, 60, 100, 144, 1000] {
        assert_eq!(steps("0", rate), rate, "the original at {rate} fps");
        assert_eq!(steps("1", rate), 100, "{rate} fps");
    }
}

#[test]
fn only_the_game_in_front_goes_without_a_limit() {
    let mut rig = Rig::new("1", Vec3::new(-3000.0, -600.0, CENTER));
    let app = &mut rig.app;
    let of = |fps: f32| FramePacer::target(fps, 1.0);
    let no_limit = FramePacer::no_limit(1.0);
    let mut target = |clock: &str, max: &str, more: &str, vsync: &str| {
        for (name, value) in [
            ("cl_cmd_100hz", clock),
            ("fps_max", max),
            ("fps_override", more),
            ("gl_vsync", vsync),
        ] {
            app.cvars.set(name, value);
        }
        app.frame_target()
    };
    for vsync in ["0", "1"] {
        // The pair of the original's own files is no wish.
        assert_eq!(target("1", "100.0", "0", vsync), no_limit);
        assert_eq!(target("1", "100", "1", vsync), of(100.0));
        assert_eq!(target("1", "300", "0", vsync), of(300.0));
        assert_eq!(target("1", "60", "0", vsync), of(60.0));
    }
    assert_eq!(target("0", "100", "0", "0"), of(100.0));
    assert_eq!(target("0", "300", "0", "0"), of(100.0));
    assert_eq!(target("1", "100", "0", "1"), no_limit);

    let menu = |app: &mut Cs16App, on| app.menu_ui.visible = on;
    let console = |app: &mut Cs16App, on| app.console_ui.open = on;
    let loading = |app: &mut Cs16App, on| app.loading_ui.visible = on;
    for over in [menu, console, loading] {
        over(app, true);
        assert_eq!(app.frame_target(), of(100.0));
        over(app, false);
        assert_eq!(app.frame_target(), no_limit);
    }
    let area = ClientArea {
        left: 0,
        top: 0,
        width: 640,
        height: 480,
    };
    app.fake_window = Some((false, area));
    assert_eq!(app.frame_target(), of(100.0));
    app.fake_window = Some((true, area));
    assert_eq!(app.frame_target(), no_limit);
    app.fake_window = None;
    app.end_session();
    assert_eq!(app.frame_target(), of(100.0));
}

/// How the mouse reaches the client.
#[derive(Debug, Clone, Copy, PartialEq)]
enum MouseBy {
    /// `m_rawinput 0`: the cursor is read.
    Cursor,
    Raw,
}

/// Plays a scene in the loop of the real client, with a frame limit and pictures that take `draw`
/// seconds each.
fn play_with_limit(scene: &Scene, by: MouseBy, limit: u32, draw: f64) -> Vec<Step> {
    play_in_window(scene, by, limit, draw, AREA)
}

fn play_in_window(
    scene: &Scene,
    by: MouseBy,
    limit: u32,
    draw: f64,
    area: ClientArea,
) -> Vec<Step> {
    let mut rig = Rig::new("1", scene.start);
    let raw = by == MouseBy::Raw;
    for (name, value) in [
        ("m_rawinput", u32::from(raw)),
        ("fps_max", limit),
        ("fps_override", 1),
    ] {
        rig.app.cvars.set(name, value.to_string());
    }
    let os = FakeCursor::default();
    let mut look = CursorLook::new(Box::new(os.clone()));
    look.hold(area, true);
    rig.app.cursor_look = (!raw).then_some(look);
    rig.app.fake_window = Some((true, area));

    let mut events = scene.events(Timing::Anywhere).into_iter().peekable();
    let mut drawn_at = 0.0;
    for tick in 1..=(scene.seconds * 4000.0) as u32 {
        let at = f64::from(tick) / 4000.0;
        if at < drawn_at {
            continue;
        }
        let now = rig.when(at);
        rig.app.even.now = Some(now);
        while let Some((_, act)) = events.next_if(|(when, _)| *when <= at) {
            if let Act::Mouse(dx, dy) = act {
                os.push(dx as i32, dy as i32);
            }
            assert!(!rig.app.input_comes(None));
            rig.act(act);
        }
        let pace = rig.app.after_events(now);
        assert!(!rig.app.events_handled(pace, None));
        if pace == Pace::Run {
            assert!(!rig.app.render_and_step(None));
            drawn_at = at + draw;
        }
    }
    std::mem::take(&mut rig.app.even.way)
}

/// How far the view of each command is from the one before.
fn turns(way: &[Step]) -> Vec<f32> {
    let apart = |a: &Step, b: &Step| (b.view.1 - a.view.1 + 540.0).rem_euclid(360.0) - 180.0;
    way.windows(2).map(|w| apart(&w[0], &w[1])).collect()
}

#[test]
fn the_mouse_turns_alike_with_any_frame_limit() {
    for scene in [strafe_jumps(), long_jump()] {
        for by in [MouseBy::Cursor, MouseBy::Raw] {
            let at_100 = play_with_limit(&scene, by, 100, 0.0);
            assert!(at_100.len() > 200);
            for limit in [30, 60, 72, 144, 240, 500] {
                let way = play_with_limit(&scene, by, limit, 0.0);
                let count = way.len().min(at_100.len());
                let apart = furthest_apart(&way[..count], &at_100[..count]);
                assert_eq!(apart, 0.0, "{} by {by:?} at {limit} fps", scene.name);
            }
        }
    }
}

#[test]
fn a_small_window_loses_no_motion() {
    let scene = strafe_jumps();
    let whole = play_with_limit(&scene, MouseBy::Cursor, 100, 0.0);
    for (width, height) in [(640, 480), (400, 300), (320, 240)] {
        let area = ClientArea {
            width,
            height,
            ..AREA
        };
        for limit in [60, 100, 144, 240, 500] {
            let way = play_in_window(&scene, MouseBy::Cursor, limit, 0.0, area);
            let count = way.len().min(whole.len());
            let apart = furthest_apart(&way[..count], &whole[..count]);
            assert_eq!(apart, 0.0, "{width}x{height} at {limit} fps");
        }
    }
}

#[test]
fn motion_counts_once_when_the_way_of_reading_it_changes() {
    for limit in [30, 100, 240] {
        let mut rig = Rig::new("1", Vec3::new(-3000.0, -600.0, CENTER));
        for (name, value) in [("m_rawinput", 0), ("fps_max", limit), ("fps_override", 1)] {
            rig.app.cvars.set(name, value.to_string());
        }
        let os = FakeCursor::default();
        let mut look = CursorLook::new(Box::new(os.clone()));
        look.hold(AREA, true);
        rig.app.cursor_look = Some(look);
        rig.app.fake_window = Some((true, AREA));
        let before = rig.app.camera.yaw_deg;
        for tick in 1..=300 {
            let now = rig.when(f64::from(tick) * 0.001);
            rig.app.even.now = Some(now);
            if tick <= 200 {
                os.push(-5, 0);
                rig.act(Act::Mouse(-5.0, 0.0));
            }
            if tick == 100 {
                rig.app.cvars.set("m_rawinput", "1");
            }
            let pace = rig.app.after_events(now);
            assert!(!rig.app.events_handled(pace, None));
            if pace == Pace::Run {
                assert!(!rig.app.render_and_step(None));
            }
        }
        let turned = (rig.app.camera.yaw_deg - before + 540.0).rem_euclid(360.0) - 180.0;
        let counts = turned / 0.066;
        assert!(counts < 1000.5, "{limit} fps: {counts} of 1000");
        // What the cursor went since it was last read is lost.
        assert!(
            counts > 1000.0 - 5.0 * 40.0,
            "{limit} fps: {counts} of 1000"
        );
    }
}

#[test]
fn slow_pictures_spread_the_way_of_the_mouse() {
    let scene = strafe_jumps();
    let rough = |way: &[Step]| {
        let turns = turns(way);
        let still = turns.iter().filter(|t| t.abs() < 1e-3).count();
        (
            still,
            turns.iter().fold(0.0, |most: f32, t| most.max(t.abs())),
        )
    };
    for by in [MouseBy::Cursor, MouseBy::Raw] {
        let (still, most) = rough(&play_with_limit(&scene, by, 100, 0.0));
        for (limit, draw) in [(30, 0.025), (30, 0.04), (60, 0.012), (100, 0.025)] {
            let (slow_still, slow_most) = rough(&play_with_limit(&scene, by, limit, draw));
            let what = format!("{by:?}, {limit} fps, {draw} s a picture");
            assert!(slow_still <= still + 4, "{what}: {slow_still}, not {still}");
            assert!(slow_most < most * 1.5, "{what}: {slow_most}, not {most}");
        }
    }
}

#[test]
fn a_menu_keeps_the_way_of_the_mouse_before_it() {
    for filter in ["0", "1"] {
        let mut rig = Rig::new("1", Vec3::new(-3000.0, -600.0, CENTER));
        rig.app.cvars.set("m_filter", filter);
        rig.picture(0.010);
        for n in 1..=8 {
            let at = 0.010 + f64::from(n) * 0.001;
            rig.act_at(at - 0.0005, Act::Mouse(-20.0, 0.0));
            rig.picture(at);
        }
        let shown = rig.app.camera.yaw_deg;
        assert!(shown > 4.0, "{shown}");
        rig.app.menu_ui.visible = true;
        for (at, open) in [(0.019, true), (0.031, true), (0.033, false), (0.045, false)] {
            rig.app.menu_ui.visible = open;
            rig.picture(at);
            let yaw = rig.app.camera.yaw_deg;
            assert!((yaw - shown).abs() < 0.3, "{yaw} at {at}, not {shown}");
        }
    }
}

/// On a long wagon that goes to the east with 200 units a second; the number of the wagon.
fn on_a_train() -> (Rig, u16) {
    let mut map = course();
    map.name = "kz_train";
    for (name, next, x) in [("a", "b", -2300.0), ("b", "a", 3000.0)] {
        let corner = Thing::at("path_corner", x, -500.0, 60.0);
        map.source
            .thing(corner.key("targetname", name).key("target", next));
    }
    let wagon = Block::solid((-2900.0, -564.0, 52.0), (-1700.0, -436.0, 68.0));
    let train = Thing::new("func_train").key("target", "a").block(wagon);
    map.source.thing(train.key("speed", 200));

    let mut rig = Rig::on(map, "1");
    let app = &mut rig.app;
    app.cvars.execute_script("bind w +forward\n");
    let find = |game: &mut cs_local::LocalGame| {
        let found = (1..200_u16).find_map(|n| {
            let (_, e) = game.edicts().by_index(n)?;
            let place = (e.vars.absmin + e.vars.absmax) * 0.5;
            (e.vars.classname == "func_train").then_some((n, place, e.vars.absmax.z))
        });
        let (number, place, top) = found.expect("the train");
        game.set_client_origin(0, Vec3::new(place.x - 500.0, place.y, top + CENTER));
        number
    };
    let train = app.session.with_local_game_mut(find).expect("a local game");
    (app.camera.pitch_deg, app.camera.yaw_deg) = (0.0, 0.0);
    app.headless_fixed_dt = Some(0.01);
    for _ in 0..60 {
        app.render_and_step(None);
    }
    rig.begin();
    (rig, train)
}

/// Every picture of a ride has to go as far as the one before it, both the eye and the player on
/// the wagon, who walks there with `walk` units a second.
fn ride(walk: f32) {
    let (mut rig, train) = on_a_train();
    let mut end = 0.0;
    if walk > 0.0 {
        rig.act_at(0.005, Act::Key("w", true));
        for at in Rate::Even(100).pictures(0.5) {
            rig.picture(at);
        }
        end = 0.5;
    }
    for rate in [100, 144, 240, 1000] {
        let (even, start) = ((200.0 + walk) / rate as f32, end);
        let mut before: Option<(f32, f32)> = None;
        for at in Rate::Even(rate).pictures(0.5) {
            rig.picture(start + at);
            end = start + at;
            let view = &rig.app.frame_view;
            let wagon = view.entity_positions[usize::from(train)].expect("in the picture");
            let now = (view.refdef.eye.x, view.player_origin.x - wagon.x);
            // The first pictures still have the length of a command in them.
            if let Some((eye, on_it)) = before.filter(|_| at > 0.05) {
                let step = now.0 - eye;
                let what = format!("{rate} fps at {at}, walks with {walk}");
                assert!((step - even).abs() < 0.15, "{what}: {step}, not {even}");
                let slides = now.1 - on_it - walk / rate as f32;
                assert!(slides.abs() < 0.05, "{what}: slides {slides} on it");
            }
            before = Some(now);
        }
    }
}

#[test]
fn a_ride_is_smooth_at_any_frame_rate() {
    ride(0.0);
}

#[test]
fn a_walk_on_a_train_is_smooth_at_any_frame_rate() {
    ride(250.0);
}
