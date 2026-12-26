//! What a team knows of its enemies: where each was, how sure that is, and where they can be now.

use glam::Vec3;

use super::map::{Attackers, Cell, GoalKind, MapSense};
use super::{Id, Round};
use crate::profile::{BotTeam, BotWeapon};

/// Seconds between two steps of the guesses.
const STEP: f32 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub pos: Vec3,
    pub vel: Vec3,
    pub cell: Cell,
    pub time: f32,
    pub by: Id,
    pub seen: bool,
}

#[derive(Debug, Clone)]
pub struct Foe {
    pub id: Id,
    pub alive: bool,
    /// What the last two who saw or heard them know by themselves, the newest first.
    own: [Option<Contact>; 2],
    /// What everybody was told last.
    known: Option<Contact>,
    pub weapon: Option<BotWeapon>,
    pub bomb: bool,
    /// Damage we have done to them this round.
    pub hurt: f32,
    /// How likely they are in each place, as far as it was told; together 1.
    at: Vec<f32>,
    /// When the last thing about them was told.
    told: f32,
}

impl Foe {
    /// What `who` knows: at once what they saw themselves, and what others told.
    pub fn contact(&self, who: Id) -> Option<&Contact> {
        let own = self.own.iter().flatten().filter(|c| c.by == who);
        own.chain(&self.known)
            .max_by(|a, b| a.time.total_cmp(&b.time))
    }

    /// What everybody knows.
    pub fn told(&self) -> Option<&Contact> {
        self.known.as_ref()
    }

    pub fn guess(&self, c: Cell) -> f32 {
        self.at.get(usize::from(c)).copied().unwrap_or(0.0)
    }
}

#[derive(Debug, Clone)]
pub struct Board {
    pub team: BotTeam,
    pub foes: Vec<Foe>,
    /// When a place was last seen empty.
    clear: Vec<f32>,
    /// How many enemies are at a place or beside it.
    threat: Vec<f32>,
    /// Seconds from each place to where the enemies want to go.
    pull: Vec<f32>,
    next_step: f32,
    round: u32,
    /// What somebody has seen and is about to tell: until when, whom, what.
    telling: Vec<(f32, Id, Contact)>,
}

impl Board {
    pub fn new(team: BotTeam, map: &MapSense) -> Self {
        let theirs = match (map.attackers, team) {
            // Attackers go to the goals, and defenders stay near them.
            (Attackers::Terrorists, _) => |k| k == GoalKind::Bomb,
            (Attackers::Cts, _) => |k| k != GoalKind::Rescue,
        };
        let goals: Vec<Cell> = map
            .goals
            .iter()
            .filter(|g| theirs(g.kind))
            .map(|g| g.cell)
            .collect();
        let goals = if goals.is_empty() {
            map.meetings.clone()
        } else {
            goals
        };
        let far = |c: u16| {
            goals
                .iter()
                .map(|g| map.secs(c, *g))
                .fold(f32::INFINITY, f32::min)
        };
        let n = map.len();
        Self {
            team,
            foes: Vec::new(),
            clear: vec![-1000.0; n],
            threat: vec![0.0; n],
            pull: (0..n as u16).map(far).collect(),
            next_step: 0.0,
            round: 0,
            telling: Vec::new(),
        }
    }

    fn other_side(&self) -> usize {
        usize::from(self.team == BotTeam::Terrorist)
    }

    /// The enemies are at home again.
    fn new_round(&mut self, map: &MapSense, round: &Round) {
        self.round = round.number;
        self.clear.fill(-1000.0);
        self.next_step = round.now;
        self.telling.clear();
        self.foes.clear();
        self.meet(map, &round.alive[self.other_side()]);
    }

    /// Takes in the enemies that are not known yet: they start at home.
    fn meet(&mut self, map: &MapSense, alive: &[Id]) {
        let home = map.spawn[self.other_side()];
        for id in alive {
            if self.foe(*id).is_some() {
                continue;
            }
            let mut at = vec![0.0; map.len()];
            match home {
                Some(home) => at[usize::from(home)] = 1.0,
                None => at.fill(1.0 / map.len().max(1) as f32),
            }
            self.foes.push(Foe {
                id: *id,
                alive: true,
                own: [None; 2],
                known: None,
                weapon: None,
                bomb: false,
                hurt: 0.0,
                at,
                told: -1000.0,
            });
        }
    }

    pub fn foe(&self, id: Id) -> Option<&Foe> {
        self.foes.iter().find(|f| f.id == id)
    }

    pub fn foe_mut(&mut self, id: Id) -> Option<&mut Foe> {
        self.foes.iter_mut().find(|f| f.id == id)
    }

    pub fn alive(&self) -> usize {
        self.foes.iter().filter(|f| f.alive).count()
    }

    pub fn threat(&self, c: Cell) -> f32 {
        self.threat.get(usize::from(c)).copied().unwrap_or(0.0)
    }

    /// Seconds since a place was seen empty.
    pub fn unseen(&self, c: Cell, now: f32) -> f32 {
        now - self.clear.get(usize::from(c)).copied().unwrap_or(-1000.0)
    }

    /// Which enemy that most likely is whom `me` heard at a place: steps have no name.
    pub fn who(&self, map: &MapSense, c: Cell, now: f32, me: Id) -> Option<Id> {
        let here = |f: &Foe| {
            let beside = map.links(c).iter().map(|(to, _)| f.guess(*to)).sum::<f32>();
            f.guess(c) + beside * 0.6
        };
        // Not somebody who stands before our eyes somewhere else.
        let seen = |f: &Foe| {
            f.contact(me)
                .is_some_and(|l| l.seen && now - l.time < 0.6 && map.secs(l.cell, c) > 1.0)
        };
        let all = self.foes.iter().filter(|f| f.alive && !seen(f));
        let old = |f: &Foe| f.contact(me).map_or(-1000.0, |l| l.time);
        all.max_by(|a, b| here(a).total_cmp(&here(b)).then(old(b).total_cmp(&old(a))))
            .map(|f| f.id)
    }

    /// Somebody saw (or heard) an enemy, and tells it in `telling` seconds.
    pub fn report(&mut self, id: Id, new: Contact, telling: f32) {
        let Some(foe) = self.foes.iter_mut().find(|f| f.id == id) else {
            return;
        };
        match self
            .telling
            .iter_mut()
            .find(|t| t.1 == id && t.2.by == new.by)
        {
            Some(old) => old.2 = new,
            None => self.telling.push((new.time + telling, id, new)),
        }
        if foe.own[0].is_some_and(|c| c.by != new.by) {
            foe.own[1] = foe.own[0];
        }
        foe.own[0] = Some(new);
    }

    /// What was told by now. The dead tell nothing.
    fn listen(&mut self, now: f32, ours: &[Id]) {
        self.telling.retain(|t| ours.contains(&t.2.by));
        let due = |t: &(f32, Id, Contact)| t.0 <= now || t.0 > now + 10.0;
        for (_, id, new) in self.telling.iter().filter(|t| due(t)) {
            let Some(foe) = self.foes.iter_mut().find(|f| f.id == *id) else {
                continue;
            };
            foe.told = now;
            foe.known = Some(*new);
            if usize::from(new.cell) < foe.at.len() {
                // Heard: somewhere there. Seen: there.
                foe.at
                    .iter_mut()
                    .for_each(|p| *p *= if new.seen { 0.0 } else { 0.15 });
                foe.at[usize::from(new.cell)] += if new.seen { 1.0 } else { 0.85 };
            }
        }
        self.telling.retain(|t| !due(t));
    }

    /// Follows the round, and lets the guesses spread. `eyes` are the places the team looks from,
    /// with a direction.
    pub fn follow(&mut self, map: &MapSense, round: &Round, eyes: &[(Cell, f32)]) {
        let alive = &round.alive[self.other_side()];
        let new = alive.iter().any(|id| self.foe(*id).is_none());
        if round.number != self.round || (new && round.age < 25.0) {
            self.new_round(map, round);
        }
        // Somebody may come in later too, as in the modes where the dead come back.
        self.meet(map, alive);
        for foe in &mut self.foes {
            foe.alive = alive.contains(&foe.id);
        }
        self.listen(round.now, &round.alive[1 - self.other_side()]);
        if round.age <= 0.0 {
            self.next_step = round.now;
        }
        if round.now < self.next_step {
            return;
        }
        if self.next_step + 1.0 < round.now || self.next_step > round.now + 1.0 {
            self.next_step = round.now;
        }
        self.next_step += STEP;
        self.look_around(map, round.now, eyes);
        self.spread(map, round);
        self.feel(map);
    }

    fn look_around(&mut self, map: &MapSense, now: f32, eyes: &[(Cell, f32)]) {
        for (from, yaw) in eyes {
            let at = map.place(*from).floor;
            let ahead = glam::Vec2::from_angle(yaw.to_radians());
            for c in map.seen_from(*from) {
                let to = (map.place(c).floor - at).truncate();
                let far = to.length();
                if far < 90.0 || (far < 2200.0 && to.dot(ahead) > far * 0.76) {
                    self.clear[usize::from(c)] = now;
                }
            }
        }
    }

    fn spread(&mut self, map: &MapSense, round: &Round) {
        let attack = (map.attackers == Attackers::Terrorists) == (self.team != BotTeam::Terrorist);
        // Attackers go on; defenders run to their places first and then stay near them.
        let busy = match (attack, round.age) {
            (true, _) => 0.75,
            (false, age) if age < 14.0 => 0.9,
            _ => 0.3,
        };
        let now = round.now;
        let mut new = vec![0.0; map.len()];
        for foe in self.foes.iter_mut().filter(|f| f.alive) {
            if now - foe.told < STEP {
                continue;
            }
            new.fill(0.0);
            for (c, p) in foe.at.iter().enumerate().filter(|(_, p)| **p > 1e-5) {
                let links = map.links(c as Cell);
                let here = self.pull[c];
                let weight = |to: Cell| {
                    let closer = here - self.pull[usize::from(to)];
                    let closer = if closer.is_finite() { closer } else { 0.0 };
                    (closer * 1.6).clamp(-3.0, 3.0).exp()
                };
                let all: f32 = links.iter().map(|(to, _)| weight(*to)).sum();
                let mut stay = *p;
                for (to, secs) in links {
                    let go = p * weight(*to) / all * (busy * STEP / secs.max(STEP)).min(1.0);
                    new[usize::from(*to)] += go;
                    stay -= go;
                }
                new[c] += stay;
            }
            // Not where we look.
            let mut left = 0.0;
            for (p, clear) in new.iter_mut().zip(&self.clear) {
                if now - clear < STEP * 1.5 {
                    *p *= 0.12;
                }
                left += *p;
            }
            if left > 0.02 {
                new.iter_mut().for_each(|p| *p /= left);
                std::mem::swap(&mut foe.at, &mut new);
                continue;
            }
            // Nowhere we thought: anywhere they can be by now and nobody has looked for long.
            let from = foe.known.map(|c| (c.cell, now - c.time));
            let from =
                from.or(
                    map.spawn[usize::from(self.team == BotTeam::Terrorist)].map(|s| (s, round.age))
                );
            let mut all = 0.0;
            for (c, p) in new.iter_mut().enumerate() {
                let reach = from.is_none_or(|(s, secs)| map.secs(s, c as Cell) < secs + 1.0);
                *p = if reach {
                    ((now - self.clear[c]) / 20.0).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                all += *p;
            }
            if all > 0.0 {
                new.iter_mut().for_each(|p| *p /= all);
                std::mem::swap(&mut foe.at, &mut new);
            }
        }
    }

    fn feel(&mut self, map: &MapSense) {
        let mut sum = vec![0.0; map.len()];
        for foe in self.foes.iter().filter(|f| f.alive) {
            for (s, p) in sum.iter_mut().zip(&foe.at) {
                *s += p;
            }
        }
        for c in 0..map.len() {
            let beside = map
                .links(c as Cell)
                .iter()
                .map(|(to, secs)| sum[usize::from(*to)] * (1.0 - secs / 2.5).max(0.0) * 0.6);
            self.threat[c] = sum[c] + beside.sum::<f32>();
        }
    }

    /// How many enemies are within `secs` of a place, as far as the team knows.
    pub fn near(&self, map: &MapSense, c: Cell, secs: f32) -> f32 {
        let close: Vec<bool> = (0..map.len() as u16)
            .map(|a| map.secs(a, c) < secs)
            .collect();
        let of = |f: &Foe| -> f32 {
            f.at.iter()
                .zip(&close)
                .filter(|(_, near)| **near)
                .map(|(p, _)| p)
                .sum()
        };
        self.foes.iter().filter(|f| f.alive).map(of).sum()
    }
}
