//! How dangerous one bot is for a person who comes into its sight and does not shoot back: the
//! levels of both brains have to feel alike.

use cs_engine::consts::FL_FROZEN;
use glam::Vec3;

use super::fair::{Nav, server_of};

/// Where the bot stands and where the person comes into its sight, about 800 units away, on the
/// floor of de_dust.
const PLACES: [(Vec3, Vec3); 11] = [
    (Vec3::new(148.0, -812.0, 42.0), Vec3::new(63.0, -20.0, 36.0)),
    (Vec3::new(75.0, 310.0, 36.0), Vec3::new(665.0, 822.0, 44.0)),
    (
        Vec3::new(146.0, 1299.0, 68.0),
        Vec3::new(-77.0, 2059.0, 68.0),
    ),
    (
        Vec3::new(-561.0, -1570.0, 103.0),
        Vec3::new(188.0, -1238.0, 95.0),
    ),
    (
        Vec3::new(584.0, 1194.0, 68.0),
        Vec3::new(-174.0, 1369.0, 68.0),
    ),
    (Vec3::new(-61.0, -804.0, 36.0), Vec3::new(57.0, 12.0, 36.0)),
    (Vec3::new(74.0, -389.0, 36.0), Vec3::new(92.0, 407.0, 36.0)),
    (Vec3::new(328.0, 614.0, 36.0), Vec3::new(79.0, -152.0, 36.0)),
    (
        Vec3::new(258.0, 392.0, 36.0),
        Vec3::new(124.0, -418.0, 36.0),
    ),
    (Vec3::new(658.0, 784.0, 36.0), Vec3::new(77.0, 244.0, 36.0)),
    (
        Vec3::new(190.0, -40.0, 36.0),
        Vec3::new(221.0, -835.0, 44.0),
    ),
];

/// What a bot did to the person: seconds from the moment the person was in its view to the first
/// wound and to death.
#[derive(Debug, Default, Clone)]
pub struct Duel {
    pub wound: Vec<f32>,
    pub death: Vec<f32>,
    pub all: usize,
}

fn middle(all: &[f32]) -> f32 {
    let mut all = all.to_vec();
    all.sort_by(f32::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(f32::INFINITY)
}

impl Duel {
    /// The middle of the times. Bots that lose the person from sight and go elsewhere count in
    /// neither.
    pub fn middles(&self) -> (f32, f32) {
        (middle(&self.wound), middle(&self.death))
    }
}

/// `rounds` times each place, for at most eight seconds, `far` units from each other.
pub fn duel(brain: i32, level: i32, far: f32, rounds: usize) -> Option<Duel> {
    let mut p = server_of("de_dust", &Nav::default(), [1, 1])?;
    let (bot, person) = (p.cts[0], p.ts[0]);
    for line in [
        format!("bot_brain {brain}"),
        format!("bot_difficulty {level}"),
    ] {
        let _ = p.bench.server.console_command(&line);
    }
    let more = std::env::var("BOT_CVARS").unwrap_or_default();
    for line in more.split(',').filter(|l| !l.is_empty()) {
        let _ = p.bench.server.console_command(line);
    }
    let mut d = Duel::default();
    for n in 0..rounds * PLACES.len() {
        let (from, to) = PLACES[n % PLACES.len()];
        let to = from.lerp(to, (far / from.distance(to)).min(1.0));
        p.bench.run(|g, eng| {
            g.restart_round_now(eng);
            g.end_freeze_period(eng);
        });
        p.bench.step(20 + n * 3 % 17);
        p.bench.run(move |g, eng| {
            cs_game::mod_hooks::give_item(g.state_mut(), eng, bot, "weapon_m4a1");
        });
        p.bench.step(80);
        p.bench.run(move |g, eng| g.place_player(eng, bot, from));
        let mut wounded = false;
        let mut seen = None;
        for k in 0..800 {
            // To and fro as a person does who wants to live.
            let t = k as f32 * 0.01;
            let side = (to - from).truncate().normalize_or_zero().perp();
            let turn = std::f32::consts::TAU * (t / 1.3 + n as f32 * 0.37);
            let (off, speed) = (
                45.0 * turn.sin(),
                45.0 * std::f32::consts::TAU / 1.3 * turn.cos(),
            );
            let health = p.bench.run(move |g, eng| {
                g.place_player(eng, person, to + (side * off).extend(0.0));
                let at = to + (side * off).extend(0.0);
                let mut view = false;
                if let Some(v) = eng.ent_mut(eng.client_edict(bot)) {
                    v.health = 100.0;
                    let way = at - v.origin;
                    let yaw = way.y.atan2(way.x).to_degrees();
                    view = cs_bot::combat::angle_diff(v.v_angle.y, yaw).abs() < 45.0;
                }
                let v = eng.ent_mut(eng.client_edict(person))?;
                v.velocity = (side * speed).extend(0.0);
                v.flags |= FL_FROZEN;
                Some((v.health, view))
            });
            let (health, view) = health.unwrap_or_default();
            if view && seen.is_none() {
                seen = Some(t);
                d.all += 1;
            }
            let Some(seen) = seen else {
                p.bench.step(1);
                continue;
            };
            if health < 100.0 && !wounded {
                wounded = true;
                d.wound.push(t - seen);
            }
            if health <= 0.0 {
                d.death.push(t - seen);
                break;
            }
            p.bench.step(1);
        }
    }
    Some(d)
}

/// Both brains at every level, for somebody who sets the levels.
#[test]
#[ignore = "takes a minute"]
fn how_dangerous_each_level_is() {
    for (brain, level) in (0..2).flat_map(|b| (0..=4).map(move |l| (b, l))) {
        for far in [150.0, 400.0, 800.0] {
            let Some(d) = duel(brain, level, far, 6) else {
                return;
            };
            let (wound, death) = d.middles();
            eprintln!(
                "brain {brain} level {level} at {far}: first wound after {wound:.2} s, dead after \
                 {death:.2} s, {} of {} died",
                d.death.len(),
                d.all
            );
        }
    }
}
