//! The new brain on a small made-up map: two halls and a wall with two gates between them, the
//! terrorists in the west, the CTs and the bomb site in the east. No server and no map files.

use cs_bot::nav_gen::{NavGenConfig, NavWorld, NavZoneHint, NavZoneKind, generate_nav_mesh};
use cs_bot::nav_mesh::NavMesh;
use cs_bot::path::{PathCostParams, PathObstacles, Shut, find_path_with_scratch};
use cs_bot::profile::{BotTeam, BotWeapon as W};
use cs_bot::smart::board::{Board, Contact};
use cs_bot::smart::map::{Maker, MapSense};
use cs_bot::smart::team::{Ask, Desk, Job, Style};
use cs_bot::smart::{
    Act, Around, Hostage, Id, Lying, Mate, Me, Mind, Noise, Other, Planted, Round, Scratch, Skill,
    Team, sight, throw,
};
use cs_bot::steps::{Ladder, Walker, past_mates, to_ladder};
use cs_bot::tactics::{RadioMessage, SmokeCloud, SoundKind};
use cs_pm::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, Hull, TraceResult};
use glam::{Vec2, Vec3};
use std::sync::OnceLock;

const DT: f32 = 1.0 / 30.0;

#[derive(Default)]
struct Boxes {
    solid: Vec<(Vec3, Vec3)>,
    zones: Vec<NavZoneHint>,
}

impl NavWorld for Boxes {
    fn trace_hull(&self, start: Vec3, end: Vec3, hull: Hull) -> TraceResult {
        let ext = hull.half_extents();
        let way = end - start;
        let mut best = (1.0f32, Vec3::Z, false);
        for (lo, hi) in &self.solid {
            let (lo, hi) = (*lo - ext, *hi + ext);
            if start.cmpgt(lo).all() && start.cmplt(hi).all() {
                best = (0.0, Vec3::Z, true);
                break;
            }
            let (mut enter, mut leave, mut normal) = (-1.0f32, 1.0f32, Vec3::Z);
            let mut misses = false;
            for k in 0..3 {
                if way[k].abs() < 1e-6 {
                    misses |= start[k] <= lo[k] || start[k] >= hi[k];
                    continue;
                }
                let (a, b) = ((lo[k] - start[k]) / way[k], (hi[k] - start[k]) / way[k]);
                if a.min(b) > enter {
                    enter = a.min(b);
                    normal = Vec3::ZERO;
                    normal[k] = -way[k].signum();
                }
                leave = leave.min(a.max(b));
            }
            if !misses && enter < leave && enter >= 0.0 && enter < best.0 {
                best = (enter, normal, false);
            }
        }
        TraceResult {
            fraction: best.0,
            end_pos: start.lerp(end, best.0),
            plane_normal: best.1,
            all_solid: best.2,
            start_solid: best.2,
            hit_sky: false,
            hit_solid: best.0 < 1.0,
            hitgroup: 0,
        }
    }

    fn point_contents(&self, pos: Vec3, hull: Hull) -> i32 {
        let ext = hull.half_extents();
        let inside =
            |(lo, hi): &(Vec3, Vec3)| pos.cmpgt(*lo - ext).all() && pos.cmplt(*hi + ext).all();
        if self.solid.iter().any(inside) {
            CONTENTS_SOLID
        } else {
            CONTENTS_EMPTY
        }
    }

    fn seed_points(&self) -> Vec<Vec3> {
        self.zones
            .iter()
            .map(|z| z.origin + Vec3::Z * 16.0)
            .collect()
    }

    fn zone_hints(&self) -> Vec<NavZoneHint> {
        self.zones.clone()
    }
}

const SITE: Vec3 = Vec3::new(1700.0, 1000.0, 0.0);

/// 2400 by 1200, the wall at x 1100 to 1200 with gates at y 150 to 350 and 850 to 1050.
fn halls() -> Boxes {
    let wall =
        |x0: f32, x1: f32, y0: f32, y1: f32| (Vec3::new(x0, y0, 0.0), Vec3::new(x1, y1, 200.0));
    let mut solid = vec![
        (
            Vec3::new(-64.0, -64.0, -64.0),
            Vec3::new(2464.0, 1264.0, 0.0),
        ),
        (
            Vec3::new(-64.0, -64.0, 200.0),
            Vec3::new(2464.0, 1264.0, 264.0),
        ),
        wall(-64.0, 0.0, -64.0, 1264.0),
        wall(2400.0, 2464.0, -64.0, 1264.0),
        wall(-64.0, 2464.0, -64.0, 0.0),
        wall(-64.0, 2464.0, 1200.0, 1264.0),
        wall(1100.0, 1200.0, 0.0, 150.0),
        wall(1100.0, 1200.0, 350.0, 850.0),
        wall(1100.0, 1200.0, 1050.0, 1200.0),
    ];
    // Something to stand behind.
    solid.push(wall(600.0, 680.0, 500.0, 700.0));
    solid.push(wall(1850.0, 1930.0, 500.0, 760.0));
    let zone = |kind, origin: Vec3, half: f32| NavZoneHint {
        kind,
        origin,
        mins: (half > 0.0).then(|| origin - Vec3::new(half, half, 8.0)),
        maxs: (half > 0.0).then(|| origin + Vec3::new(half, half, 90.0)),
        label: None,
    };
    let zones = vec![
        zone(NavZoneKind::TSpawn, Vec3::new(150.0, 600.0, 0.0), 0.0),
        zone(NavZoneKind::CtSpawn, Vec3::new(2250.0, 600.0, 0.0), 0.0),
        zone(NavZoneKind::BombSite, SITE, 120.0),
    ];
    Boxes { solid, zones }
}

struct Player {
    me: Me,
    mind: Mind,
    act: Act,
    shot: f32,
    had: u8,
}

/// Thrown grenades: who, what, and where it ends.
type Throws = Vec<(Id, W, Vec3)>;

/// A very small game: everybody walks, nobody dies unless a test wants it.
struct Game {
    world: Boxes,
    mesh: NavMesh,
    map: MapSense,
    crews: [Team; 2],
    round: Round,
    players: Vec<Player>,
    /// Enemies who only stand there: side and body.
    dolls: Vec<(usize, Other)>,
    noises: Vec<Noise>,
    smokes: Vec<SmokeCloud>,
    scratch: Scratch,
    skill: Skill,
    throws: Throws,
    obstacles: PathObstacles,
    lying: Vec<Lying>,
    /// Players who are people: they stand where they are.
    people: Vec<Id>,
    /// Who does not listen to the radio.
    loners: Vec<Id>,
    /// Whether the goals are left to people.
    polite: bool,
}

fn side(team: BotTeam) -> usize {
    usize::from(team == BotTeam::CounterTerrorist)
}

impl Game {
    fn new(level: i32) -> Self {
        let world = halls();
        // Made once for all games of the tests.
        static MAP: OnceLock<(NavMesh, MapSense)> = OnceLock::new();
        let (mesh, map) = MAP
            .get_or_init(|| {
                let mesh = generate_nav_mesh(&world, &NavGenConfig::default());
                let map = Maker::new(&mesh)
                    .work(&world, usize::MAX)
                    .expect("ready at once");
                (mesh, map)
            })
            .clone();
        assert_eq!(map.goals.len(), 1, "the bomb site");
        assert!(map.goals[0].routes.len() >= 2, "two gates, two ways");
        Self::on(world, mesh, map, level)
    }

    fn on(world: Boxes, mesh: NavMesh, map: MapSense, level: i32) -> Self {
        let crews = [BotTeam::Terrorist, BotTeam::CounterTerrorist].map(|t| Team::new(t, &map, 5));
        let round = Round {
            now: 10.0,
            number: 1,
            left: 150.0,
            gravity: 800.0,
            ..Round::default()
        };
        Self {
            world,
            mesh,
            map,
            crews,
            round,
            players: Vec::new(),
            dolls: Vec::new(),
            noises: Vec::new(),
            smokes: Vec::new(),
            scratch: Scratch::default(),
            skill: Skill::level(level),
            throws: Vec::new(),
            obstacles: PathObstacles::default(),
            lying: Vec::new(),
            people: Vec::new(),
            loners: Vec::new(),
            polite: true,
        }
    }

    fn add(&mut self, team: BotTeam, feet: Vec3, yaw: f32, seed: u64) -> usize {
        let id = self.players.len() as Id;
        let pos = feet + Vec3::Z * 36.0;
        let mut me = Me {
            id,
            team,
            pos,
            eye: pos + Vec3::Z * 17.0,
            vel: Vec3::ZERO,
            yaw,
            pitch: 0.0,
            punch: Vec3::ZERO,
            fov: 90.0,
            ground: true,
            ducked: false,
            ladder: None,
            health: 100.0,
            armor: 100.0,
            helmet: true,
            money: 800,
            inv: Default::default(),
            ready: true,
            reloading: false,
            top: 250.0,
            bomb: false,
            kit: false,
            vip: false,
            in_site: false,
            white: 0.0,
        };
        me.inv.primary = Some(W::M4a1);
        me.inv.primary_clip = 30;
        me.inv.primary_reserve = 90;
        me.inv.active_weapon = Some(W::M4a1);
        self.players.push(Player {
            me,
            mind: Mind::new(id, seed + u64::from(id)),
            act: Act::default(),
            shot: 0.0,
            had: 0,
        });
        self.players.len() - 1
    }

    /// Somebody who stands there and does nothing.
    fn doll(&mut self, id: Id, team: BotTeam, feet: Vec3, yaw: f32) -> usize {
        let pos = feet + Vec3::Z * 36.0;
        let eye = pos + Vec3::Z * 17.0;
        let weapon = Some(W::Ak47);
        let other = Other {
            id,
            pos,
            eye,
            vel: Vec3::ZERO,
            yaw,
            ducked: false,
            weapon,
            bomb: false,
            vip: false,
        };
        self.dolls.push((side(team), other));
        self.dolls.len() - 1
    }

    fn noise(&mut self, from: Id, team: BotTeam, pos: Vec3, kind: SoundKind) {
        self.noises.push(Noise {
            from: Some(from),
            team: Some(team),
            pos,
            kind,
            reach: kind.default_radius(),
            time: self.round.now,
        });
    }

    fn mate(&self, p: &Player) -> Mate {
        Mate {
            id: p.me.id,
            pos: p.me.pos,
            vel: p.me.vel,
            yaw: p.me.yaw,
            human: self.people.contains(&p.me.id),
            bomb: p.me.bomb,
            kit: p.me.kit,
            vip: false,
            health: p.me.health,
            weapon: p.me.inv.active_weapon,
            primary: p.me.inv.primary,
            money: p.me.money,
        }
    }

    /// Somebody of the CTs says something on the radio.
    fn radio(&mut self, from: Id, said: RadioMessage) -> Option<(Id, RadioMessage)> {
        let ours: Vec<Mate> = self.players.iter().map(|p| self.mate(p)).collect();
        let feet = |m: &Mate| self.map.at(&self.mesh, m.pos - Vec3::Z * 28.0);
        let cells: Vec<_> = ours.iter().map(feet).collect();
        let desk = Desk {
            map: &self.map,
            round: &self.round,
            mates: &ours,
            cells: &cells,
            skill: self.skill,
            defer_to_people: self.polite,
            loners: &self.loners,
        };
        self.crews[1].hear(from, None, said, &desk)
    }

    fn step(&mut self) {
        self.round.now += DT;
        self.round.age += DT;
        self.round.left -= DT;
        let now = self.round.now;
        self.noises.retain(|n| now - n.time < 1.0);
        self.scratch.throws = 2;
        let others = |p: &Player| Other {
            id: p.me.id,
            pos: p.me.pos,
            eye: p.me.eye,
            vel: p.me.vel,
            yaw: p.me.yaw,
            ducked: p.me.ducked,
            weapon: p.me.inv.active_weapon,
            bomb: p.me.bomb,
            vip: false,
        };
        let mut ours: [Vec<Mate>; 2] = Default::default();
        let mut bodies: [Vec<Other>; 2] = Default::default();
        for p in &self.players {
            ours[side(p.me.team)].push(self.mate(p));
            bodies[side(p.me.team)].push(others(p));
        }
        for (s, o) in &self.dolls {
            bodies[*s].push(*o);
        }
        self.round.alive = [0, 1].map(|s| bodies[s].iter().map(|o| o.id).collect());
        for s in 0..2 {
            let feet = |m: &Mate| self.map.at(&self.mesh, m.pos - Vec3::Z * 28.0);
            let cells: Vec<_> = ours[s].iter().map(feet).collect();
            let eyes: Vec<_> = ours[s]
                .iter()
                .zip(&cells)
                .filter_map(|(m, c)| Some(((*c)?, m.yaw)))
                .collect();
            let desk = Desk {
                map: &self.map,
                round: &self.round,
                mates: &ours[s],
                cells: &cells,
                skill: self.skill,
                defer_to_people: self.polite,
                loners: &self.loners,
            };
            self.crews[s].lead(&desk, &eyes);
        }
        let people = &self.people;
        for p in self
            .players
            .iter_mut()
            .filter(|p| !people.contains(&p.me.id))
        {
            let s = side(p.me.team);
            let others: Vec<Mate> = ours[s]
                .iter()
                .filter(|m| m.id != p.me.id)
                .copied()
                .collect();
            let around = Around {
                world: &self.world,
                mesh: &self.mesh,
                map: &self.map,
                round: &self.round,
                smokes: &self.smokes,
                noises: &self.noises,
                mates: &others,
                others: &bodies[1 - s],
                obstacles: &self.obstacles,
                lying: &self.lying,
                block: None,
                order: None,
                skill: self.skill,
            };
            let act = p
                .mind
                .command(&p.me, &around, &mut self.crews[s], &mut self.scratch);
            p.obey(act, &self.world, now, &mut self.throws);
        }
    }

    fn run(&mut self, secs: f32) {
        for _ in 0..(secs / DT) as usize {
            self.step();
        }
    }
}

impl Player {
    fn obey(&mut self, act: Act, world: &Boxes, now: f32, throws: &mut Throws) {
        let me = &mut self.me;
        me.yaw = act.yaw;
        me.pitch = act.pitch;
        let speed = me.top * if act.quiet { 0.52 } else { 1.0 };
        // Friction and acceleration as on the ground of the game: nobody stops or turns at once.
        let wish = act.go.clamp_length_max(1.0) * speed;
        let mut vel = me.vel.truncate();
        let v = vel.length();
        if v > 0.1 {
            vel *= (v - v.max(100.0) * 4.0 * DT).max(0.0) / v;
        }
        let want = wish.length();
        let add = want - vel.dot(wish.normalize_or_zero());
        if add > 0.0 {
            vel += wish.normalize_or_zero() * add.min(10.0 * want * DT);
        }
        me.vel = vel.extend(0.0);
        for axis in [Vec3::X, Vec3::Y] {
            let to = me.pos + me.vel * axis * DT;
            let lift = Vec3::Z * 0.1;
            if world
                .trace_hull(me.pos + lift, to + lift, Hull::Standing)
                .fraction
                >= 1.0
            {
                me.pos = to;
            } else {
                me.vel *= Vec3::ONE - axis;
            }
        }
        me.eye = me.pos + Vec3::Z * 17.0;
        me.in_site = (me.pos - SITE).truncate().abs().max_element() < 120.0;
        if let Some(w) = act.weapon {
            me.inv.active_weapon = Some(w);
        }
        let count = match me.weapon() {
            W::HeGrenade => &mut me.inv.he_count,
            W::SmokeGrenade => &mut me.inv.smoke_count,
            W::Flashbang => &mut me.inv.flash_count,
            _ => {
                if act.fire && now - self.shot > 0.1 && me.inv.primary_clip > 0 {
                    self.shot = now;
                    me.inv.primary_clip -= 1;
                }
                self.had = 0;
                self.act = act;
                return;
            }
        };
        // It flies when the button is let go.
        if self.act.fire
            && !act.fire
            && self.act.weapon == act.weapon
            && *count > 0
            && self.had == *count
        {
            *count -= 1;
            let kind = me.inv.active_weapon.unwrap();
            let (at, vel) = throw::start(me.eye, me.vel, act.yaw, act.pitch);
            throws.push((me.id, kind, throw::fly(world, kind, at, vel).end));
        }
        self.had = match me.inv.active_weapon.unwrap() {
            W::HeGrenade => me.inv.he_count,
            W::SmokeGrenade => me.inv.smoke_count,
            _ => me.inv.flash_count,
        };
        self.act = act;
    }
}

/// Whether anybody of the players could see a body: any part of it, in any direction.
fn near_sight(g: &Game, o: &Other) -> bool {
    g.players.iter().any(|p| {
        let spots = [sight::head(o), sight::chest(o), o.pos - Vec3::Z * 24.0];
        spots.into_iter().any(|s| {
            [-16.0, 0.0, 16.0].into_iter().any(|d| {
                g.world
                    .trace_line(p.me.eye, s + Vec3::new(d, 0.0, 0.0))
                    .fraction
                    >= 1.0
                    || g.world
                        .trace_line(p.me.eye, s + Vec3::new(0.0, d, 0.0))
                        .fraction
                        >= 1.0
            })
        })
    })
}

/// The same game twice, with an enemy hidden in another place: as long as nobody can see or hear
/// that one, every command is the same to the last bit.
#[test]
fn what_nobody_perceives_changes_nothing() {
    let mut compared = 0;
    for seed in 0..8 {
        let game = |feet: Vec3| {
            let mut g = Game::new(3);
            for k in 0..3 {
                g.add(
                    BotTeam::CounterTerrorist,
                    Vec3::new(2200.0, 500.0 + 90.0 * k as f32, 0.0),
                    180.0,
                    seed * 10,
                );
            }
            g.doll(20, BotTeam::Terrorist, feet, 0.0);
            g.doll(21, BotTeam::Terrorist, Vec3::new(60.0, 1100.0, 0.0), 0.0);
            g
        };
        let mut a = game(Vec3::new(60.0, 640.0, 0.0));
        let mut b = game(Vec3::new(560.0, 600.0, 0.0));
        for _ in 0..(40.0 / DT) as usize {
            if near_sight(&a, &a.dolls[0].1) || near_sight(&b, &b.dolls[0].1) {
                break;
            }
            a.step();
            b.step();
            compared += 1;
            for (x, y) in a.players.iter().zip(&b.players) {
                assert_eq!(x.act, y.act, "seed {seed}, at {:.2} s", a.round.age);
                assert_eq!(x.me.pos, y.me.pos);
            }
        }
    }
    assert!(compared > 600, "only {compared} commands to compare");
}

/// Steps have no name: whoever it was, the same comes out.
#[test]
fn a_noise_does_not_tell_who_made_it() {
    let game = |who: Id| {
        let mut g = Game::new(3);
        g.add(
            BotTeam::CounterTerrorist,
            Vec3::new(1300.0, 600.0, 0.0),
            180.0,
            3,
        );
        g.doll(20, BotTeam::Terrorist, Vec3::new(80.0, 80.0, 0.0), 0.0);
        g.doll(21, BotTeam::Terrorist, Vec3::new(80.0, 1100.0, 0.0), 0.0);
        g.run(1.0);
        g.noise(
            who,
            BotTeam::Terrorist,
            Vec3::new(1000.0, 500.0, 36.0),
            SoundKind::Footstep,
        );
        g.run(2.0);
        g.players[0].act.clone()
    };
    assert_eq!(game(20), game(21));
}

#[test]
fn nobody_fires_faster_than_a_person_or_never() {
    for level in 0..5 {
        let mut all = Vec::new();
        for seed in 0..12 {
            let mut g = Game::new(level);
            let feet = Vec3::new(1500.0, 300.0, 0.0);
            g.add(BotTeam::CounterTerrorist, feet, 0.0, seed * 77);
            g.run(0.5);
            // Right there in front of the eyes, out of nowhere.
            let me = &g.players[0].me;
            let place = |far: f32| {
                let ahead = Vec2::from_angle(me.yaw.to_radians()) * far;
                (me.feet() + ahead.extend(0.0))
                    .clamp(Vec3::new(1230.0, 40.0, 0.0), Vec3::new(2360.0, 1160.0, 0.0))
            };
            // Not behind one of the boxes.
            let open = |to: &Vec3| {
                let eyes = *to + Vec3::Z * 50.0;
                g.world.trace_line(me.eye, eyes).fraction >= 1.0
            };
            let to = [420.0, 320.0, 220.0].map(place);
            let to = *to.iter().find(|to| open(to)).unwrap_or(&to[2]);
            g.doll(20, BotTeam::Terrorist, to, 0.0);
            let (mut first, mut fire) = (None, None);
            for _ in 0..(6.0 / DT) as usize {
                let me = g.players[0].me.clone();
                if first.is_none() && sight::look(&g.world, &me, &g.dolls[0].1, &[]).is_some() {
                    first = Some(g.round.now);
                }
                g.step();
                if g.players[0].act.fire {
                    fire = Some(g.round.now);
                    break;
                }
            }
            let (Some(first), Some(fire)) = (first, fire) else {
                panic!("level {level}, seed {seed}: seen {first:?}, fired {fire:?}");
            };
            assert!(
                fire - first >= 0.15,
                "level {level}: after {:.3} s",
                fire - first
            );
            all.push(fire - first);
        }
        all.sort_by(f32::total_cmp);
        println!(
            "level {level}: the first shot after {:.2} s in the middle, {:.2} at least",
            all[6], all[0]
        );
    }
}

#[test]
fn blind_means_blind() {
    let mut g = Game::new(4);
    g.add(
        BotTeam::CounterTerrorist,
        Vec3::new(1500.0, 300.0, 0.0),
        0.0,
        9,
    );
    g.players[0].me.white = 1.0;
    g.doll(20, BotTeam::Terrorist, Vec3::new(1700.0, 300.0, 0.0), 180.0);
    for _ in 0..90 {
        g.step();
        assert!(
            !g.players[0].act.fire,
            "fires at somebody it has never seen"
        );
    }
    g.players[0].me.white = 0.0;
    // It has turned away: right before its eyes now.
    let me = &g.players[0].me;
    let ahead = me.pos + (Vec2::from_angle(me.yaw.to_radians()) * 200.0).extend(0.0);
    (g.dolls[0].1.pos, g.dolls[0].1.eye) = (ahead, ahead + Vec3::Z * 17.0);
    g.run(2.0);
    assert!(
        g.players[0].me.inv.primary_clip < 30,
        "sees again and does not fire"
    );
}

#[test]
fn the_dead_tell_nothing() {
    let g = Game::new(3);
    let mut board = Board::new(BotTeam::CounterTerrorist, &g.map);
    let mut round = Round {
        now: 10.0,
        number: 1,
        alive: [vec![20], vec![1, 2]],
        ..Round::default()
    };
    board.follow(&g.map, &round, &[]);
    let cell = g.map.at(&g.mesh, Vec3::new(1500.0, 1000.0, 8.0)).unwrap();
    let before = board.threat(cell);
    let seen = Contact {
        pos: Vec3::ZERO,
        vel: Vec3::ZERO,
        cell,
        time: 10.0,
        by: 1,
        seen: true,
    };
    board.report(20, seen, 0.7);
    // Number 1 sees somebody and dies before a word is said.
    round.now = 10.3;
    round.alive[1] = vec![2];
    board.follow(&g.map, &round, &[]);
    round.now = 11.5;
    board.follow(&g.map, &round, &[]);
    assert!(board.foe(20).unwrap().contact(2).is_none());
    assert!(
        board.threat(cell) < before + 0.2,
        "{} after {before}",
        board.threat(cell)
    );
    // The other one lives and tells it, after a moment.
    board.report(
        20,
        Contact {
            by: 2,
            time: 11.5,
            ..seen
        },
        0.7,
    );
    round.now = 11.8;
    board.follow(&g.map, &round, &[]);
    assert!(board.threat(cell) < before + 0.2, "known at once");
    round.now = 12.3;
    board.follow(&g.map, &round, &[]);
    assert!(
        board.threat(cell) > 0.3,
        "never told: {}",
        board.threat(cell)
    );
}

#[test]
fn an_enemy_who_comes_in_late_is_known_too() {
    let g = Game::new(3);
    let mut board = Board::new(BotTeam::CounterTerrorist, &g.map);
    let mut round = Round {
        now: 10.0,
        number: 1,
        age: 20.0,
        alive: [vec![20], vec![1, 2]],
        ..Round::default()
    };
    board.follow(&g.map, &round, &[]);
    board.foe_mut(20).unwrap().hurt = 40.0;
    (round.now, round.age) = (30.0, 40.0);
    round.alive[0].push(21);
    board.follow(&g.map, &round, &[]);
    assert_eq!(board.alive(), 2);
    // What was known of the others stays.
    assert_eq!(board.foe(20).unwrap().hurt, 40.0);
    round.alive[0] = vec![21];
    board.follow(&g.map, &round, &[]);
    assert_eq!(board.alive(), 1);
    assert!(board.foe(21).unwrap().alive);
}

#[test]
fn the_bomb_is_found_and_defused_in_time() {
    for kit in [true, false] {
        let mut g = Game::new(3);
        for k in 0..2 {
            let i = g.add(
                BotTeam::CounterTerrorist,
                Vec3::new(2250.0, 300.0 + 90.0 * k as f32, 0.0),
                180.0,
                4,
            );
            g.players[i].me.kit = kit;
        }
        g.run(1.0);
        let bomb = SITE + Vec3::new(50.0, -40.0, 0.0);
        let blows = g.round.now + 35.0;
        g.round.planted = Some(Planted {
            pos: None,
            blows,
            defuser: None,
            done: None,
        });
        let mut since: Option<(Id, f32)> = None;
        let mut done = false;
        while g.round.now < blows && !done {
            g.step();
            let near = |p: &Player| p.me.pos.distance(bomb) < 600.0;
            let known = g.players.iter().any(near);
            let hands =
                |p: &&Player| p.act.hold_use && (bomb - p.me.feet()).truncate().length() < 48.0;
            let who = g.players.iter().find(hands).map(|p| p.me.id);
            since = match (who, since) {
                (Some(id), Some(old)) if old.0 == id => Some(old),
                (Some(id), _) => Some((id, g.round.now)),
                (None, _) => None,
            };
            let need = if kit { 5.0 } else { 10.0 };
            done = since.is_some_and(|s| g.round.now - s.1 >= need);
            let planted = g.round.planted.as_mut().unwrap();
            planted.pos = planted.pos.or(known.then_some(bomb));
            planted.defuser = since.map(|s| s.0);
            planted.done = since.map(|s| s.1 + need);
        }
        assert!(
            done,
            "with a kit: {kit}; still {:.1} s left",
            blows - g.round.now
        );
    }
}

/// One of us falls: the other one comes for whoever did it.
#[test]
fn a_mate_is_avenged() {
    let mut came = 0;
    for seed in 0..6 {
        let mut g = Game::new(3);
        g.add(
            BotTeam::CounterTerrorist,
            Vec3::new(1300.0, 250.0, 0.0),
            180.0,
            seed,
        );
        g.add(
            BotTeam::CounterTerrorist,
            Vec3::new(1260.0, 460.0, 0.0),
            180.0,
            seed,
        );
        g.doll(20, BotTeam::Terrorist, Vec3::new(850.0, 250.0, 0.0), 0.0);
        g.run(1.3);
        g.players.remove(0);
        // Two steps behind the corner, not on the way to somewhere else already.
        g.players[0].me.pos = Vec3::new(1260.0, 460.0, 36.0);
        for _ in 0..(9.0 / DT) as usize {
            g.step();
            if g.players[0].mind.sees().next().is_some() {
                came += 1;
                break;
            }
        }
    }
    assert!(came >= 4, "only {came} of 6 came");
}

#[test]
fn smoke_closes_a_line_and_no_grenade_hurts_us() {
    let mut good = 0;
    let mut smoke = 0;
    for seed in 0..8 {
        let mut g = Game::new(4);
        for k in 0..4 {
            let i = g.add(
                BotTeam::Terrorist,
                Vec3::new(200.0, 420.0 + 90.0 * k as f32, 0.0),
                0.0,
                seed * 31,
            );
            g.players[i].me.inv.he_count = 1;
            g.players[i].me.inv.smoke_count = 1;
            g.players[i].me.bomb = k == 0;
        }
        // Behind the wall between the gates.
        g.doll(
            20,
            BotTeam::CounterTerrorist,
            Vec3::new(1300.0, 500.0, 0.0),
            180.0,
        );
        g.doll(
            21,
            BotTeam::CounterTerrorist,
            Vec3::new(1300.0, 700.0, 0.0),
            180.0,
        );
        for _ in 0..(60.0 / DT) as usize {
            g.step();
            // Ten shots are enough for one of them.
            if g.players.iter().any(|p| p.me.inv.primary_clip <= 20) {
                g.dolls.pop();
                g.players
                    .iter_mut()
                    .for_each(|p| p.me.inv.primary_clip = 30);
            }
            for (_, kind, end) in std::mem::take(&mut g.throws) {
                if kind == W::HeGrenade {
                    for p in &g.players {
                        let free =
                            g.world.trace_line(end + Vec3::Z * 8.0, p.me.pos).fraction >= 1.0;
                        assert!(
                            p.me.pos.distance(end) > 300.0 || !free,
                            "seed {seed}: into our own feet"
                        );
                    }
                } else if kind == W::SmokeGrenade {
                    smoke += 1;
                    // It closes a line between a place where they wait and our way.
                    let cloud = [SmokeCloud {
                        center: end + Vec3::Z * 40.0,
                        radius: 150.0,
                    }];
                    let goal = &g.map.goals[0];
                    let closes = goal.posts.iter().any(|p| {
                        goal.routes
                            .iter()
                            .flat_map(|r| &r.cells[r.gather..])
                            .any(|c| {
                                let (a, b) = (g.map.place(p.cell).eyes(), g.map.place(*c).eyes());
                                g.map.sees(p.cell, *c) && !sight::free(&g.world, a, b, &cloud)
                            })
                    });
                    if closes {
                        good += 1;
                    } else {
                        eprintln!("seed {seed}: smoke at {end} for nothing");
                    }
                }
            }
        }
    }
    assert!(smoke > 0, "nobody threw smoke");
    // A hand is not a machine: one may go wide.
    assert!(good * 5 >= smoke * 4, "{good} of {smoke} close a line");
}

/// Somebody was seen and is gone behind the wall: there goes the explosive one.
#[test]
fn an_explosive_one_goes_where_somebody_just_was() {
    let mut near = 0;
    for seed in 0..8 {
        let mut g = Game::new(4);
        let i = g.add(
            BotTeam::Terrorist,
            Vec3::new(880.0, 250.0, 0.0),
            0.0,
            seed * 31,
        );
        g.players[i].me.inv.he_count = 1;
        let was = Vec3::new(1700.0, 280.0, 0.0);
        g.doll(20, BotTeam::CounterTerrorist, was, 180.0);
        g.run(0.9);
        g.dolls[0].1.pos.y = 640.0;
        g.dolls[0].1.eye.y = 640.0;
        g.run(5.0);
        near += g
            .throws
            .iter()
            .filter(|(_, kind, end)| *kind == W::HeGrenade && end.distance(was) < 260.0)
            .count();
    }
    assert!(near >= 5, "only {near} of 8 threw it there");
}

/// A map without a floor to walk on: they stand, look around and fight.
#[test]
fn without_a_way_they_still_fight() {
    let mut g = Game::new(3);
    let empty = Boxes {
        solid: g.world.solid.clone(),
        zones: Vec::new(),
    };
    g.mesh = generate_nav_mesh(&empty, &NavGenConfig::default());
    assert!(g.mesh.areas().is_empty());
    let map = Maker::new(&g.mesh)
        .work(&empty, usize::MAX)
        .expect("ready at once");
    g.crews = [BotTeam::Terrorist, BotTeam::CounterTerrorist].map(|t| Team::new(t, &map, 5));
    g.map = map;
    g.add(
        BotTeam::CounterTerrorist,
        Vec3::new(1500.0, 300.0, 0.0),
        0.0,
        9,
    );
    g.run(5.0);
    assert!(g.players[0].me.pos.distance(Vec3::new(1500.0, 300.0, 36.0)) < 40.0);
    g.doll(20, BotTeam::Terrorist, Vec3::new(1900.0, 300.0, 0.0), 180.0);
    g.run(20.0);
    assert!(
        g.players[0].me.inv.primary_clip < 30,
        "saw nobody in 20 seconds"
    );
}

/// The eyes of somebody who walks: not into a wall, not at the floor, not at the sky.
#[test]
fn walkers_look_where_somebody_may_come_from() {
    let mut free = Vec::new();
    for seed in 0..5 {
        let mut g = Game::new(3);
        for k in 0..3 {
            g.add(
                BotTeam::Terrorist,
                Vec3::new(150.0, 500.0 + 90.0 * k as f32, 0.0),
                0.0,
                seed * 13,
            );
        }
        g.doll(
            20,
            BotTeam::CounterTerrorist,
            Vec3::new(2350.0, 60.0, 0.0),
            0.0,
        );
        for _ in 0..(25.0 / DT) as usize {
            g.step();
            for p in g.players.iter().filter(|p| p.me.vel.length() > 60.0) {
                let (sin, cos) = p.me.yaw.to_radians().sin_cos();
                let end = p.me.eye + Vec3::new(cos, sin, -p.me.pitch.to_radians().tan()) * 2000.0;
                free.push(g.world.trace_line(p.me.eye, end).fraction * 2000.0);
            }
        }
    }
    free.sort_by(f32::total_cmp);
    let near = free.iter().filter(|f| **f < 200.0).count() as f32 / free.len() as f32;
    println!(
        "{} looks, {:.1} % at something nearer than 200, middle {:.0}",
        free.len(),
        near * 100.0,
        free[free.len() / 2]
    );
    assert!(near < 0.08, "{:.1} % at a wall", near * 100.0);
}

#[test]
fn nobody_gets_stuck_in_the_halls() {
    let mut g = Game::new(3);
    for k in 0..5 {
        g.add(
            BotTeam::Terrorist,
            Vec3::new(100.0, 400.0 + 70.0 * k as f32, 0.0),
            0.0,
            1,
        );
        g.add(
            BotTeam::CounterTerrorist,
            Vec3::new(2300.0, 400.0 + 70.0 * k as f32, 0.0),
            180.0,
            1,
        );
    }
    let mut still = vec![(Vec3::ZERO, 0.0f32); g.players.len()];
    for _ in 0..(60.0 / DT) as usize {
        g.step();
        for (p, s) in g.players.iter().zip(&mut still) {
            // Who wants to get on does so.
            if p.act.go.length() < 0.3 || p.me.pos.distance(s.0) > 24.0 {
                *s = (p.me.pos, g.round.now);
            }
            assert!(
                g.round.now - s.1 < 4.0,
                "{} at {}: {}",
                p.me.id,
                p.me.pos,
                p.mind.why()
            );
        }
    }
}

/// Both gates closed.
fn shut_gates(button: Option<Vec3>) -> [Shut; 2] {
    [(150.0, 350.0), (850.0, 1050.0)].map(|(y0, y1)| Shut {
        low: Vec3::new(1140.0, y0, 0.0),
        high: Vec3::new(1160.0, y1, 190.0),
        button,
    })
}

#[test]
fn a_closed_door_sends_one_the_other_way() {
    let mut g = Game::new(3);
    let (from, to) = (Vec3::new(1000.0, 250.0, 8.0), Vec3::new(1300.0, 250.0, 8.0));
    let mut far = |shut: &[Shut]| {
        let mut all = PathObstacles::default();
        all.shut = shut.to_vec();
        let params = PathCostParams::default();
        let path = find_path_with_scratch(&g.mesh, from, to, &params, &all, &mut g.scratch.path);
        path.filter(|p| p.reached_goal)
            .map(|p| p.waypoints.iter().map(|w| w.pos.y).fold(0.0, f32::max))
    };
    let gates = shut_gates(None);
    assert!(far(&[]).unwrap() < 500.0, "straight through the near gate");
    assert!(far(&gates[..1]).unwrap() > 800.0, "through the other one");
    assert_eq!(far(&gates), None);
}

#[test]
fn somebody_presses_the_button_of_a_closed_door() {
    let mut g = Game::new(3);
    let button = Vec3::new(20.0, 1000.0, 45.0);
    g.obstacles.shut = shut_gates(Some(button)).to_vec();
    g.add(BotTeam::Terrorist, Vec3::new(700.0, 250.0, 0.0), 0.0, 3);
    let mut pressed = false;
    for _ in 0..(60.0 / DT) as usize {
        g.step();
        let p = &g.players[0];
        if p.act.hold_use && p.me.eye.distance(button) < 80.0 {
            pressed = true;
            g.obstacles.shut.clear();
        }
        if pressed && p.me.pos.x > 1300.0 {
            return;
        }
    }
    let p = &g.players[0];
    panic!("pressed {pressed}, at {}: {}", p.me.pos, p.mind.why());
}

/// Defenders wait for the attack, but not for the whole round when nobody comes.
#[test]
fn when_nobody_comes_some_go_and_look() {
    let mut g = Game::new(3);
    for n in 0..4 {
        let feet = Vec3::new(2250.0, 500.0 + 60.0 * n as f32, 0.0);
        g.add(BotTeam::CounterTerrorist, feet, 180.0, n);
    }
    // Three who stay in their hall, behind the box.
    for n in 0..3 {
        let feet = Vec3::new(575.0, 560.0 + 40.0 * f32::from(n), 0.0);
        g.doll(20 + n, BotTeam::Terrorist, feet, 0.0);
    }
    let hunters = |g: &Game| {
        let jobs = g
            .players
            .iter()
            .map(|p| g.crews[1].job(p.me.id, g.round.now));
        jobs.filter(|j| *j == Job::Hunt).count()
    };
    g.run(50.0);
    assert_eq!(hunters(&g), 0, "they wait at first");
    // Whoever finds one tells the others, and then they wait again.
    let most = (0..60).map(|_| {
        g.run(1.0);
        hunters(&g)
    });
    let most = most.max().unwrap();
    assert!((1..4).contains(&most), "{most} of 4 look for them");
}

/// The defenders win by time, so the others do not wait until it is too late.
#[test]
fn when_time_runs_short_all_go_in() {
    let mut g = Game::new(3);
    for n in 0..4 {
        let feet = Vec3::new(575.0, 500.0 + 60.0 * n as f32, 0.0);
        let i = g.add(BotTeam::Terrorist, feet, 0.0, n);
        g.players[i].me.bomb = n == 0;
    }
    g.round.left = 300.0;
    g.run(3.0);
    assert!(!g.crews[0].all_in, "there is time");
    g.round.left = 30.0;
    g.run(1.5);
    assert!(g.crews[0].all_in);
    for p in &g.players {
        let job = g.crews[0].job(p.me.id, g.round.now);
        let in_there = matches!(job, Job::Attack { go: true, .. } | Job::Plant { .. });
        assert!(in_there, "{job:?}");
    }
}

/// Who waits at the corner with a flash throws it, and only then the group goes in, so that it goes
/// off before anybody of them can be seen. Not when a mate would look into it, and then nobody
/// waits for a flash for ever.
#[test]
fn a_group_goes_in_behind_a_flash() {
    let (mut without, mut behind) = (0, 0);
    for seed in 0..12 {
        let mut g = Game::new(3);
        g.crews[0] = Team::new(BotTeam::Terrorist, &g.map, seed);
        for n in 0..3 {
            let feet = Vec3::new(150.0, 450.0 + 70.0 * n as f32, 0.0);
            let i = g.add(BotTeam::Terrorist, feet, 0.0, seed * 16 + n);
            g.players[i].me.bomb = n == 0;
            g.players[i].me.inv.flash_count = 2;
        }
        g.run(0.5);
        if g.crews[0].plan.style == Style::Rush {
            continue;
        }
        let mut thrown = None;
        let went = (0..(90.0 / DT) as usize).any(|_| {
            g.step();
            let now = g.round.now;
            if thrown.is_none() && g.throws.iter().any(|t| t.1 == W::Flashbang) {
                thrown = Some(now);
            }
            g.players.iter().any(|p| {
                let job = g.crews[0].job(p.me.id, now);
                matches!(job, Job::Attack { go: true, .. })
            })
        });
        assert!(went, "seed {seed}: they still wait");
        let now = g.round.now;
        match thrown {
            Some(t) => {
                assert!(
                    now - t < 3.0,
                    "seed {seed}: thrown at {t}, they go at {now}"
                );
                behind += 1;
            }
            // The slow groups all wait at one corner, and a mate would look into each flash from
            // there: they find that out within a second and go in without one.
            None => {
                assert_eq!(g.crews[0].plan.style, Style::Slow, "seed {seed}");
                without += 1;
            }
        }
    }
    assert!(
        behind >= 4 && without >= 2,
        "{behind} with, {without} without"
    );
}

/// A rifle in sight is fetched by who has none, or a worse one, and a worse one is left alone.
#[test]
fn a_better_weapon_in_sight_is_fetched() {
    let fetches = |has: Option<W>, lies: W, yaw: f32| {
        let mut g = Game::new(3);
        g.add(
            BotTeam::CounterTerrorist,
            Vec3::new(2300.0, 250.0, 0.0),
            yaw,
            5,
        );
        let inv = &mut g.players[0].me.inv;
        (inv.primary, inv.secondary) = (has, Some(W::Usp));
        (inv.secondary_clip, inv.secondary_reserve) = (12, 24);
        if has.is_none() {
            (inv.primary_clip, inv.primary_reserve) = (0, 0);
            inv.active_weapon = Some(W::Usp);
        }
        let gun = Lying {
            pos: Vec3::new(2300.0, 750.0, 0.0),
            weapon: lies,
        };
        g.lying = vec![gun];
        (0..90).find_map(|_| {
            g.step();
            let p = &g.players[0];
            (p.me.feet().distance(gun.pos) < 34.0).then_some(p.act.drop)
        })
    };
    assert_eq!(fetches(None, W::Ak47, 90.0), Some(None), "it has no rifle");
    let better = fetches(Some(W::Mp5n), W::Ak47, 90.0);
    assert!(better.is_some(), "a better one");
    assert_eq!(fetches(Some(W::M4a1), W::M3, 90.0), None, "a worse one");
}

#[test]
fn who_stands_in_the_way_steps_aside() {
    let mut g = Game::new(3);
    g.add(
        BotTeam::CounterTerrorist,
        Vec3::new(1700.0, 900.0, 0.0),
        0.0,
        4,
    );
    let mut still = 0.0;
    for _ in 0..(60.0 / DT) as usize {
        g.step();
        let slow = g.players[0].me.vel.length() < 5.0;
        still = if slow { still + DT } else { 0.0 };
        if still > 1.0 {
            break;
        }
    }
    assert!(still > 1.0, "it never stands");
    let at = g.players[0].me.pos;
    let mut off: f32 = 0.0;
    for n in 0..(1.4 / DT) as usize {
        if n < 6 {
            g.crews[1].asks = vec![Ask {
                id: 9,
                right: 9,
                pos: at - Vec3::X * 40.0,
                dir: Vec2::X,
                time: g.round.now,
            }];
        }
        g.step();
        off = off.max((g.players[0].me.pos - at).y.abs());
    }
    assert!(off > 25.0, "only {off:.0} beside the way");
}

/// Where the hostages are brought, and where the two of them wait.
const HOME: Vec3 = Vec3::new(2250.0, 1000.0, 0.0);
const HOSTAGES: [Vec3; 2] = [Vec3::new(300.0, 1000.0, 0.0), Vec3::new(380.0, 1050.0, 0.0)];

/// The two halls as a map with hostages.
fn hostage_halls() -> Game {
    let mut world = halls();
    let zone = |kind, origin: Vec3, half: f32| NavZoneHint {
        kind,
        origin,
        mins: (half > 0.0).then(|| origin - Vec3::new(half, half, 8.0)),
        maxs: (half > 0.0).then(|| origin + Vec3::new(half, half, 90.0)),
        label: None,
    };
    world.zones = vec![
        zone(NavZoneKind::TSpawn, Vec3::new(150.0, 600.0, 0.0), 0.0),
        zone(NavZoneKind::CtSpawn, Vec3::new(2250.0, 600.0, 0.0), 0.0),
        zone(NavZoneKind::HostageRescue, HOME, 100.0),
        zone(NavZoneKind::Hostage, HOSTAGES[0], 0.0),
        zone(NavZoneKind::Hostage, HOSTAGES[1], 0.0),
    ];
    let mesh = generate_nav_mesh(&world, &NavGenConfig::default());
    let map = Maker::new(&mesh)
        .work(&world, usize::MAX)
        .expect("ready at once");
    Game::on(world, mesh, map, 3)
}

/// Bots leave the hostages to a person of the team who can still bring them home. Then they go.
#[test]
fn hostages_are_left_to_a_person_who_has_the_time() {
    // The seconds that were left when the bot was told to get them.
    let told = |polite: bool| {
        let mut g = hostage_halls();
        g.polite = polite;
        for y in [600.0, 700.0] {
            let at = Vec3::new(2250.0, y, 0.0);
            g.add(BotTeam::CounterTerrorist, at, 180.0, 5);
        }
        g.people = vec![0];
        g.round.left = 150.0;
        for _ in 0..(149.0 / DT) as usize {
            let waits = |(id, pos): (u32, Vec3)| Hostage {
                id,
                pos,
                follows: None,
            };
            g.round.hostages = (0..).zip(HOSTAGES).map(waits).collect();
            g.step();
            if matches!(g.crews[1].job(1, g.round.now), Job::Rescue { .. }) {
                return Some(g.round.left);
            }
        }
        None
    };
    let at_once = told(false).expect("the bot gets them");
    assert!(at_once > 90.0, "with {at_once} s left");
    let later = told(true).expect("the bot goes when it gets late");
    assert!((40.0..80.0).contains(&later), "with {later} s left");
}

/// One of them stops on the way: who leads goes back for it, and brings both home.
#[test]
fn hostages_are_brought_home() {
    let (home, mut hostages) = (HOME, HOSTAGES);
    let mut g = hostage_halls();
    g.add(
        BotTeam::CounterTerrorist,
        Vec3::new(2250.0, 600.0, 0.0),
        180.0,
        5,
    );
    let mut follows = [false; 2];
    let mut saved = [false; 2];
    let mut waits: f32 = 5.0;
    for _ in 0..(140.0 / DT) as usize {
        let ours = (0..2).filter(|i| !saved[*i]).map(|i| Hostage {
            id: i as u32,
            pos: hostages[i],
            follows: follows[i].then_some(0),
        });
        g.round.hostages = ours.collect();
        g.step();
        for h in hostages {
            // Nobody walks through them.
            let me = &mut g.players[0].me;
            let off = (me.pos - h).truncate();
            if off.length() < 34.0 {
                me.pos += (off.normalize_or(Vec2::X) * (34.0 - off.length())).extend(0.0);
            }
        }
        let me = &g.players[0].me;
        for i in 0..2 {
            let off = (me.pos - hostages[i]).truncate();
            if g.players[0].act.hold_use && off.length() < 70.0 {
                follows[i] = true;
            }
            // The second one rests for a while in the middle of the hall.
            if i == 1 && hostages[1].x > 700.0 && waits > 0.0 {
                waits -= DT;
                continue;
            }
            if follows[i] && off.length() > 70.0 {
                let from = hostages[i] + Vec3::Z * 36.1;
                for axis in [Vec3::X, Vec3::Y] {
                    let step = off.normalize().extend(0.0) * axis * 200.0 * DT;
                    if g.world
                        .trace_hull(from, from + step, Hull::Standing)
                        .fraction
                        >= 1.0
                    {
                        hostages[i] += step;
                    }
                }
            }
            saved[i] |= hostages[i].distance(home) < 130.0;
        }
        if saved == [true; 2] {
            return;
        }
    }
    let p = &g.players[0];
    panic!(
        "{follows:?} {saved:?} {hostages:?}, at {}: {}",
        p.me.pos,
        p.mind.why()
    );
}

// ---- Steps: both brains ----

fn walker(id: u8, x: f32, y: f32) -> Walker {
    Walker {
        id,
        pos: Vec3::new(x, y, 36.0),
        vel: Vec3::ZERO,
    }
}

#[test]
fn two_who_meet_walk_past_each_other() {
    let mut a = walker(1, 0.0, 0.0);
    let mut b = walker(2, 400.0, 2.0);
    let mut near = f32::INFINITY;
    for _ in 0..120 {
        let (ga, _) = past_mates(&a, Vec2::X, &[b]);
        let (gb, _) = past_mates(&b, -Vec2::X, &[a]);
        a.vel = (ga * 250.0).extend(0.0);
        b.vel = (gb * 250.0).extend(0.0);
        a.pos += a.vel * DT;
        b.pos += b.vel * DT;
        near = near.min(a.pos.distance(b.pos));
    }
    assert!(a.pos.x > 600.0 && b.pos.x < -200.0, "{} {}", a.pos, b.pos);
    assert!(near > 26.0, "through each other: {near:.0}");
}

#[test]
fn one_at_a_time_on_a_ladder() {
    let world = Boxes::default();
    let ladder = Ladder {
        top: Vec3::new(0.0, 0.0, 300.0),
        bottom: Vec3::ZERO,
        out: Vec2::X,
    };
    let me = walker(1, 60.0, 0.0);
    let free = to_ladder(&world, &me, 0.0, &ladder, true, &[]);
    assert!(free.x < -0.5, "straight to it: {free}");
    let climbs = |z: f32, up: f32| Walker {
        id: 0,
        pos: Vec3::new(18.0, 0.0, z),
        vel: Vec3::Z * up,
    };
    // Somebody comes down: room for them. Somebody right above: wait. Somebody far up: after them.
    assert!(to_ladder(&world, &me, 0.0, &ladder, true, &[climbs(150.0, -150.0)]).x > 0.0);
    let wait = to_ladder(
        &world,
        &walker(1, 90.0, 0.0),
        0.0,
        &ladder,
        true,
        &[climbs(80.0, 150.0)],
    );
    assert_eq!(wait, Vec2::ZERO);
    assert!(to_ladder(&world, &me, 0.0, &ladder, true, &[climbs(220.0, 150.0)]).x < 0.0);
    // From above: over the edge until a whole body is over it, not before.
    let on_top = Walker {
        id: 1,
        pos: Vec3::new(-20.0, 3.0, 336.0),
        vel: Vec3::ZERO,
    };
    let over = to_ladder(&world, &on_top, 300.0, &ladder, false, &[]);
    assert!(
        over.x > 0.2 && over.length() < 0.8,
        "slowly over it: {over}"
    );
    // From the side one climbs on, from far away: to it, not away from it.
    for (x, y) in [(400.0, 0.0), (120.0, -90.0), (30.0, 0.0)] {
        let front = Walker {
            id: 1,
            pos: Vec3::new(x, y, 336.0),
            vel: Vec3::ZERO,
        };
        let go = to_ladder(&world, &front, 300.0, &ladder, false, &[]);
        assert!(go.x < -0.2 && go.y * y <= 0.0, "from {x} {y}: {go}");
    }
}

// ---- What people want ----

/// Weapons behind a wall do not keep one from the one that lies in sight.
#[test]
fn hidden_weapons_do_not_hide_one_in_sight() {
    let mut g = Game::new(3);
    g.add(
        BotTeam::CounterTerrorist,
        Vec3::new(2300.0, 250.0, 0.0),
        105.0,
        5,
    );
    let inv = &mut g.players[0].me.inv;
    (inv.primary, inv.secondary) = (None, Some(W::Usp));
    (inv.primary_clip, inv.primary_reserve) = (0, 0);
    (inv.secondary_clip, inv.secondary_reserve) = (12, 24);
    inv.active_weapon = Some(W::Usp);
    let gun = |x: f32, y: f32, weapon| Lying {
        pos: Vec3::new(x, y, 0.0),
        weapon,
    };
    let seen = gun(2300.0, 800.0, W::Galil);
    // Behind the block in the middle of the hall, straight ahead but out of sight.
    g.lying = [
        (1825.0, 700.0),
        (1825.0, 720.0),
        (1825.0, 740.0),
        (1820.0, 755.0),
        (1815.0, 730.0),
    ]
    .map(|(x, y)| gun(x, y, W::Awp))
    .to_vec();
    g.lying.push(seen);
    let got = (0..90).any(|_| {
        g.step();
        g.players[0].me.feet().distance(seen.pos) < 34.0
    });
    assert!(got, "{}", g.players[0].mind.why());
}

/// A bomb beside a person who can still defuse it, and one bot. When the bot begins, if it does.
fn begins_to_defuse(leave_it: bool, left: f32) -> Option<f32> {
    let mut g = Game::new(3);
    g.polite = leave_it;
    for x in [1600.0, 1900.0] {
        let at = Vec3::new(x, 1000.0, 0.0);
        g.add(BotTeam::CounterTerrorist, at, 180.0, 4);
    }
    g.people = vec![0];
    g.run(1.0);
    let bomb = SITE + Vec3::new(50.0, -40.0, 0.0);
    let start = g.round.now;
    g.round.planted = Some(Planted {
        pos: Some(bomb),
        blows: start + left,
        defuser: None,
        done: None,
    });
    while g.round.now < start + left {
        g.step();
        let p = &g.players[1];
        if p.act.hold_use && (bomb - p.me.feet()).truncate().length() < 48.0 {
            return Some(start + left - g.round.now);
        }
    }
    None
}

#[test]
fn the_bomb_is_left_to_a_person_who_has_the_time() {
    let at_once = begins_to_defuse(false, 40.0).expect("the bot defuses it");
    assert!(at_once > 25.0, "with {at_once} s left");
    // The person does nothing: then the bot, once it is too late for the person.
    // It has no kit.
    let later = begins_to_defuse(true, 40.0).expect("the bot after all");
    assert!((10.2..16.0).contains(&later), "with {later} s left");
}

/// A few in each round, not always the same ones.
#[test]
fn some_play_alone() {
    let alone = |level: i32, id: u64| {
        let one = |round: &u64| Skill::level(level).plays_alone(round << 8 ^ id);
        (0..1000).filter(one).count()
    };
    for id in 0..32 {
        assert!((240..360).contains(&alone(0, id)), "{}", alone(0, id));
        assert!((60..140).contains(&alone(4, id)), "{}", alone(4, id));
    }
}

/// Some bots do not do what people say on the radio; the others do.
#[test]
fn loners_do_not_come_along() {
    let mut g = Game::new(3);
    for y in [300.0, 400.0, 500.0] {
        let at = Vec3::new(2250.0, y, 0.0);
        g.add(BotTeam::CounterTerrorist, at, 180.0, 4);
    }
    g.people = vec![0];
    g.run(1.0);
    let follows = |g: &Game, id| g.crews[1].job(id, g.round.now) == Job::Follow(0);
    g.loners = vec![1];
    assert_eq!(
        g.radio(0, RadioMessage::FollowMe),
        Some((2, RadioMessage::Affirmative))
    );
    assert!(!follows(&g, 1) && follows(&g, 2));
    g.loners = vec![1, 2];
    let none = g.radio(0, RadioMessage::RegroupTeam);
    assert_eq!(none, Some((1, RadioMessage::Negative)));
}

/// Who joins when the round has begun already has something to do in it like the others.
#[test]
fn who_joins_late_gets_a_job() {
    let mut g = Game::new(3);
    let at = |y: f32| Vec3::new(150.0, y, 0.0);
    g.add(BotTeam::Terrorist, at(500.0), 0.0, 5);
    g.run(3.0);
    g.add(BotTeam::Terrorist, at(700.0), 0.0, 6);
    g.run(1.5);
    let jobs = [0, 1].map(|id| g.crews[0].job(id, g.round.now));
    let goes = |j: &Job| matches!(j, Job::Attack { .. } | Job::Plant { .. });
    assert!(jobs.iter().all(goes), "{jobs:?}");
}

/// Whoever has an enemy in sight goes on or steps aside when mates want to get past for long.
#[test]
fn a_fight_in_a_door_lets_mates_pass() {
    let mut g = Game::new(2);
    g.add(BotTeam::Terrorist, Vec3::new(1130.0, 250.0, 0.0), 0.0, 5);
    let enemy = Vec3::new(2300.0, 250.0, 0.0);
    g.doll(9, BotTeam::CounterTerrorist, enemy, 180.0);
    g.run(2.0);
    let at = g.players[0].me.pos;
    let mut far: f32 = 0.0;
    for _ in 0..(6.5 / DT) as usize {
        let me = g.players[0].me.pos;
        g.crews[0].asks = vec![Ask {
            id: 5,
            right: 5,
            pos: me - Vec3::X * 40.0,
            dir: Vec2::X,
            time: g.round.now,
        }];
        g.step();
        far = far.max(g.players[0].me.pos.distance(at));
    }
    assert!(far > 130.0, "only {far:.0} units away");
}

/// Whoever has a mate in the line of fire goes where the line is free, and does not stand behind
/// them with the gun up.
#[test]
fn nobody_stays_behind_a_mate_in_the_line() {
    let mut g = Game::new(2);
    g.add(BotTeam::Terrorist, Vec3::new(1130.0, 250.0, 0.0), 0.0, 5);
    g.people = vec![0];
    let bot = g.add(BotTeam::Terrorist, Vec3::new(1070.0, 250.0, 0.0), 0.0, 6);
    // Nobody dances with this one.
    g.players[bot].me.inv.primary = Some(W::Awp);
    g.players[bot].me.inv.primary_clip = 10;
    let enemy = Vec3::new(2300.0, 250.0, 0.0);
    g.doll(9, BotTeam::CounterTerrorist, enemy, 180.0);
    g.run(3.0);
    let (me, mate) = (g.players[bot].me.pos, g.players[0].me.pos);
    let line = (enemy - me).truncate().normalize();
    let beside = line.perp_dot((mate - me).truncate()).abs();
    assert!(beside > 24.0 && me.distance(mate) < 200.0, "at {me:.0}");
}
