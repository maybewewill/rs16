//! A team: what it knows together, the plan of the round, and who does what.

use glam::{Vec2, Vec3};

use super::board::Board;
use super::map::{Attackers, Cell, Goal, GoalKind, MapSense};
use super::money::Budget;
use super::skill::{Dice, Skill};
use super::{Hostage, Id, Mate, Round};
use crate::profile::{BotTeam, BotWeapon};
use crate::tactics::RadioMessage;

const PLAYERS: usize = 33;

/// What one player is to do. How is up to them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Job {
    /// Go where the enemies are.
    #[default]
    Hunt,
    /// Along a route to a goal; until `go`, only to the place where the group gathers.
    Attack {
        goal: u8,
        route: u8,
        go: bool,
    },
    /// Stay at a place and keep an eye on another one.
    Hold {
        at: Cell,
        watch: Option<Cell>,
    },
    /// Bring the bomb to this place and plant it.
    Plant {
        goal: u8,
        at: Vec3,
    },
    Defuse,
    /// Get the bomb from the floor.
    Fetch(Vec3),
    /// Get hostages, then lead them home.
    Rescue {
        goal: u8,
    },
    Lead {
        home: u8,
    },
    Follow(Id),
    /// Live on with the weapon.
    Save {
        at: Cell,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    /// Everybody at once and at full speed.
    Rush,
    /// Spread out, look, then go where few are.
    #[default]
    Default,
    /// One goal from two sides.
    Split,
    /// Noise at one goal, the bomb at the other.
    Fake,
    /// Quietly, late.
    Slow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Setup,
    Go,
    /// The bomb ticks, or the hostages are on their way.
    After,
    Save,
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub style: Style,
    pub phase: Phase,
    pub goal: u8,
    pub other: Option<u8>,
    /// When the group goes, ready or not.
    pub go_at: f32,
    since: f32,
}

/// What a team has learnt in this match; nothing of it is kept on disk.
#[derive(Debug, Clone, Default)]
pub struct Lessons {
    /// Where we died, fading from round to round.
    pub deaths: Vec<f32>,
    /// Where enemies were met early in a round.
    pub met: Vec<f32>,
    /// For each goal: rounds tried and won there, by us as attackers or by them.
    goals: Vec<[f32; 2]>,
    styles: [[f32; 2]; 5],
    /// Seconds into the round when the enemies came, on average.
    pub first_contact: f32,
}

#[derive(Debug, Clone)]
struct Seat {
    job: Job,
    since: f32,
    /// An order of a person, and until when.
    order: Option<(Job, f32)>,
}

#[derive(Debug, Clone)]
pub struct Team {
    pub side: BotTeam,
    pub board: Board,
    pub plan: Plan,
    pub lessons: Lessons,
    pub budget: Budget,
    seats: Vec<Seat>,
    round: u32,
    /// The bots of the team in the order in which they take the roles of this round.
    order: Vec<Id>,
    /// Which bomb site it is, once somebody saw or heard it.
    pub bomb_at: Option<u8>,
    /// Sites where somebody stood and did not hear it.
    not_at: Vec<u8>,
    next: f32,
    dice: Dice,
    /// The grenades thrown lately: where, what and when, so that no two do the same.
    pub thrown: Vec<(Vec3, BotWeapon, f32)>,
    contact_noted: bool,
    /// Places somebody found locked in this round, or behind something locked.
    pub closed: Vec<Cell>,
    /// Hostages nobody gets to, and until when to believe that.
    pub lost: Vec<(u32, f32)>,
    /// Since when some of us are near the hostages and nothing happens.
    calm_since: f32,
    /// Since when some of us are near them at all.
    near_since: f32,
    /// The round ends soon, and then the others have won: everybody goes in now, the short way.
    pub all_in: bool,
    /// "Let me through": who, where, which way and when.
    pub asks: Vec<Ask>,
    opening: Opening,
}

/// The flash a group goes in behind.
#[derive(Debug, Clone, Default)]
pub struct Opening {
    /// Those who wait at the gathering place and have one.
    ready: Vec<Id>,
    /// Those who found no throw: nobody waits for them again.
    tried: Vec<Id>,
    /// Who throws it, and since when.
    by: Option<(Id, f32)>,
    /// When the others start to run.
    go: Option<f32>,
    over: bool,
}

/// Somebody who cannot get on because of a mate.
#[derive(Debug, Clone, Copy)]
pub struct Ask {
    pub id: Id,
    /// The number that counts when two want past each other.
    pub right: Id,
    pub pos: Vec3,
    pub dir: Vec2,
    pub time: f32,
}

/// What the captain sees of the round.
pub struct Desk<'a> {
    pub map: &'a MapSense,
    pub round: &'a Round,
    /// Everybody alive in the team, people included.
    pub mates: &'a [Mate],
    /// Where each of `mates` stands.
    pub cells: &'a [Option<Cell>],
    pub skill: Skill,
    /// The bomb and the hostages are for people, as long as one of them has the time for it.
    pub defer_to_people: bool,
    /// Bots who do not do what others tell them.
    pub loners: &'a [Id],
}

impl Desk<'_> {
    /// Whether some person of the team can be at `at` with `needs(person)` seconds left for the
    /// work there, and the settings leave it to them.
    fn leave_it(&self, at: Cell, left: f32, needs: impl Fn(&Mate) -> f32) -> bool {
        let mut people = self.mates.iter().filter(|m| m.human && !m.vip);
        self.defer_to_people && people.any(|m| self.secs(m.id, at) + needs(m) < left)
    }

    fn cell(&self, id: Id) -> Option<Cell> {
        let i = self.mates.iter().position(|m| m.id == id)?;
        self.cells[i]
    }

    fn secs(&self, id: Id, to: Cell) -> f32 {
        self.cell(id)
            .map_or(f32::INFINITY, |c| self.map.secs(c, to))
    }

    fn goals(&self, kind: GoalKind) -> impl Iterator<Item = (u8, &Goal)> {
        let all = self.map.goals.iter().enumerate();
        all.filter(move |(_, g)| g.kind == kind)
            .map(|(i, g)| (i as u8, g))
    }
}

impl Team {
    pub fn new(side: BotTeam, map: &MapSense, seed: u64) -> Self {
        let seat = Seat {
            job: Job::Hunt,
            since: 0.0,
            order: None,
        };
        Self {
            side,
            board: Board::new(side, map),
            plan: Plan::default(),
            lessons: Lessons {
                deaths: vec![0.0; map.len()],
                met: vec![0.0; map.len()],
                goals: vec![[1.0, 0.5]; map.goals.len()],
                styles: [[1.0, 0.5]; 5],
                first_contact: 15.0,
            },
            budget: Budget::Full,
            seats: vec![seat; PLAYERS],
            round: u32::MAX,
            order: Vec::new(),
            bomb_at: None,
            not_at: Vec::new(),
            next: 0.0,
            dice: Dice(seed),
            thrown: Vec::new(),
            closed: Vec::new(),
            lost: Vec::new(),
            calm_since: 0.0,
            near_since: 0.0,
            all_in: false,
            asks: Vec::new(),
            opening: Opening::default(),
            contact_noted: false,
        }
    }

    pub fn job(&self, id: Id, now: f32) -> Job {
        let Some(seat) = self.seats.get(usize::from(id)) else {
            return Job::Hunt;
        };
        match seat.order {
            Some((job, until)) if now < until => job,
            _ => seat.job,
        }
    }

    /// Since when somebody has this job.
    pub fn job_since(&self, id: Id) -> f32 {
        self.seats.get(usize::from(id)).map_or(0.0, |s| s.since)
    }

    fn give(&mut self, id: Id, job: Job, now: f32) {
        if let Some(seat) = self.seats.get_mut(usize::from(id))
            && seat.job != job
        {
            seat.job = job;
            seat.since = now;
        }
    }

    pub fn attacks(&self, map: &MapSense) -> bool {
        (map.attackers == Attackers::Terrorists) == (self.side == BotTeam::Terrorist)
    }

    /// Somebody of us died.
    pub fn died(&mut self, at: Cell) {
        if let Some(d) = self.lessons.deaths.get_mut(usize::from(at)) {
            *d += 1.0;
        }
        self.next = 0.0;
    }

    /// An enemy was seen.
    pub fn met(&mut self, at: Cell, age: f32) {
        if age < 45.0
            && let Some(m) = self.lessons.met.get_mut(usize::from(at))
        {
            *m += 0.05;
        }
        if !self.contact_noted && age > 0.0 {
            self.contact_noted = true;
            let first = &mut self.lessons.first_contact;
            *first += (age - *first) * 0.3;
        }
    }

    /// The round is over.
    pub fn ended(&mut self, map: &MapSense, won: bool) {
        let win = f32::from(u8::from(won));
        // Defenders learn where the attackers go.
        let mark = if self.attacks(map) { win } else { 1.0 };
        if let Some(g) = self.lessons.goals.get_mut(usize::from(self.plan.goal)) {
            *g = [g[0] * 0.85 + 1.0, g[1] * 0.85 + mark];
        }
        let s = &mut self.lessons.styles[self.plan.style as usize];
        *s = [s[0] * 0.85 + 1.0, s[1] * 0.85 + win];
        self.lessons.deaths.iter_mut().for_each(|d| *d *= 0.7);
        self.lessons.met.iter_mut().for_each(|m| *m *= 0.7);
    }

    /// A person said something on the radio. Gives back who answers, and what.
    pub fn hear(
        &mut self,
        from: Id,
        at: Option<Cell>,
        said: RadioMessage,
        d: &Desk<'_>,
    ) -> Option<(Id, RadioMessage)> {
        use RadioMessage as R;
        let now = d.round.now;
        let at = at.or_else(|| d.cell(from))?;
        let mut near: Vec<(f32, Id)> = d
            .mates
            .iter()
            .filter(|m| !m.human)
            .map(|m| (d.secs(m.id, at), m.id))
            .filter(|(secs, _)| secs.is_finite())
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let loner = near.first()?.1;
        near.retain(|(_, id)| !d.loners.contains(id));
        let (many, order) = match said {
            R::FollowMe | R::CoverMe => (2, Some((Job::Follow(from), now + 40.0))),
            R::RegroupTeam | R::StickTogether => {
                (near.len(), Some((Job::Follow(from), now + 20.0)))
            }
            R::HoldThisPosition | R::YouTakeThePoint | R::GetInPosition => {
                (1, Some((Job::Hold { at, watch: None }, now + 45.0)))
            }
            R::NeedBackup | R::TakingFire | R::EnemySpotted => {
                (2, Some((Job::Hold { at, watch: None }, now + 12.0)))
            }
            R::GoGoGo | R::StormTheFront => {
                if !near.is_empty() {
                    self.plan.go_at = now;
                }
                (near.len(), None)
            }
            R::TeamFallBack => (near.len(), Some((Job::Follow(from), now + 10.0))),
            _ => return None,
        };
        // The nearest one who listens answers; when nobody does, one says so.
        let Some(first) = near.first().map(|n| n.1) else {
            return Some((loner, R::Negative));
        };
        for (_, id) in near.iter().take(many) {
            // Who has the bomb in the hands goes on.
            let busy = matches!(self.job(*id, now), Job::Defuse | Job::Plant { .. });
            if !busy && let Some(seat) = self.seats.get_mut(usize::from(*id)) {
                seat.order = order;
                seat.since = now;
            }
        }
        Some((first, R::Affirmative))
    }

    /// Everything the captain does: twice a second, and at once after a death.
    pub fn lead(&mut self, d: &Desk<'_>, eyes: &[(Cell, f32)]) {
        let now = d.round.now;
        self.board.follow(d.map, d.round, eyes);
        if d.round.number != self.round {
            self.start_round(d);
        } else if self.next > now + 1.0 {
            self.next = now;
        }
        if now < self.next || d.round.age < 0.0 {
            return;
        }
        self.next = now + 0.5;
        self.thrown.retain(|t| now - t.2 < 20.0);
        // Who came in when the round had begun already.
        for m in d.mates {
            if !self.order.contains(&m.id) {
                self.order.push(m.id);
            }
        }
        for m in d.mates {
            // People do what they want; what they do is seen in where they are.
            if m.human {
                self.give(m.id, Job::Hunt, now);
            }
        }
        let bots: Vec<Id> = self
            .order
            .iter()
            .copied()
            .filter(|id| d.mates.iter().any(|m| m.id == *id && !m.human))
            .collect();
        if bots.is_empty() {
            return;
        }
        if d.map.goals.is_empty() {
            return self.fight(d, &bots);
        }
        if self.attacks(d.map) && !self.all_in && d.round.left < self.needed(d, &bots) {
            self.all_in = true;
            self.plan.style = Style::Rush;
            if self.plan.phase == Phase::Setup {
                self.plan.phase = Phase::Go;
            }
        }
        match (d.map.attackers, self.side) {
            (Attackers::Terrorists, BotTeam::Terrorist) => self.bomb_attack(d, &bots),
            (Attackers::Terrorists, BotTeam::CounterTerrorist) => self.bomb_defence(d, &bots),
            (Attackers::Cts, BotTeam::CounterTerrorist) => self.rescue(d, &bots),
            (Attackers::Cts, BotTeam::Terrorist) => self.keep(d, &bots),
        }
    }

    /// The seconds the attackers need for what they have to do, with some to spare for a fight.
    fn needed(&self, d: &Desk<'_>, bots: &[Id]) -> f32 {
        let goals = self.kinds(d.map);
        let cell = |g: &u8| d.map.goals[usize::from(*g)].cell;
        let nearest = |from: &dyn Fn(Cell) -> f32| {
            let all = goals.iter().map(|g| from(cell(g)));
            all.filter(|s| s.is_finite()).fold(f32::INFINITY, f32::min)
        };
        let vip = d.mates.iter().find(|m| m.vip);
        let bomb = d.mates.iter().find(|m| m.bomb);
        let need = if let Some(one) = vip.or(bomb) {
            nearest(&|c| d.secs(one.id, c)) + 35.0
        } else if d.map.attackers == Attackers::Terrorists {
            nearest(&|c| Self::slowest(d, bots, c)) + 35.0
        } else {
            // There, and back with somebody who walks slowly.
            let goal = d.map.goals.get(usize::from(self.plan.goal));
            let back = goal.map_or(0.0, |g| {
                let homes = d
                    .goals(GoalKind::Rescue)
                    .map(|h| d.map.secs(g.cell, h.1.cell));
                homes.fold(f32::INFINITY, f32::min)
            });
            goal.map_or(0.0, |g| Self::slowest(d, bots, g.cell)) + back * 1.7 + 45.0
        };
        if need.is_finite() { need } else { 0.0 }
    }

    fn start_round(&mut self, d: &Desk<'_>) {
        let now = d.round.now;
        self.all_in = false;
        self.round = d.round.number;
        self.next = now;
        self.bomb_at = None;
        self.not_at.clear();
        self.contact_noted = false;
        self.thrown.clear();
        self.closed.clear();
        self.lost.clear();
        self.asks.clear();
        self.opening = Opening::default();
        self.dice.0 ^= u64::from(self.round) << 32;
        let mut order: Vec<(f32, Id)> = d.mates.iter().map(|m| (self.dice.unit(), m.id)).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.order = order.into_iter().map(|o| o.1).collect();
        self.seats.fill(Seat {
            job: Job::Hunt,
            since: now,
            order: None,
        });
        self.plan = self.make_plan(d);
    }

    fn kinds(&self, map: &MapSense) -> Vec<u8> {
        let main = match map.attackers {
            Attackers::Terrorists => [GoalKind::Bomb, GoalKind::Bomb],
            Attackers::Cts => [GoalKind::Hostages, GoalKind::Safety],
        };
        let good = |(i, g): (usize, &Goal)| {
            (main.contains(&g.kind) && !g.routes.is_empty()).then_some(i as u8)
        };
        map.goals.iter().enumerate().filter_map(good).collect()
    }

    fn make_plan(&mut self, d: &Desk<'_>) -> Plan {
        let goals = self.kinds(d.map);
        let rate = |[tried, won]: [f32; 2]| won / tried;
        let clever = d.skill.tactics;
        let weights: Vec<f32> = goals
            .iter()
            .map(|g| 0.35 + rate(self.lessons.goals[usize::from(*g)]).powi(2) * 2.0 * clever)
            .collect();
        let goal = self.dice.pick(&weights).map_or(0, |i| goals[i]);
        let others: Vec<u8> = goals.iter().copied().filter(|g| *g != goal).collect();
        let other = match others.len() {
            0 => None,
            n => Some(others[(self.dice.unit() * n as f32) as usize % n]),
        };
        let routes = d
            .map
            .goals
            .get(usize::from(goal))
            .map_or(0, |g| g.routes.len());
        let n = d.mates.len();
        let push = d.skill.aggression;
        let poor = self.budget == Budget::Save;
        let learnt = |s: Style| 0.3 + rate(self.lessons.styles[s as usize]) * 1.4;
        let can = |yes: bool, w: f32| if yes { w } else { 0.0 };
        // Where the others are long before us they have their places already, and who runs in
        // runs into their sights.
        let from = |side: usize| {
            let (home, goal) = (d.map.spawn[side], d.map.goals.get(usize::from(goal)));
            home.zip(goal).map_or(0.0, |(h, g)| d.map.secs(h, g.cell))
        };
        let ours = usize::from(self.side == BotTeam::CounterTerrorist);
        let first = from(ours) < from(1 - ours) + 4.0;
        let hurry = if first { 1.0 } else { 1.0 - 0.8 * clever };
        let styles = [
            Style::Rush,
            Style::Default,
            Style::Split,
            Style::Fake,
            Style::Slow,
        ];
        let weights = [
            (0.25 + push * 1.1 + can(poor, 1.0)) * hurry * learnt(Style::Rush),
            1.2 * learnt(Style::Default),
            can(routes > 1 && n > 2, 0.3 + clever) * learnt(Style::Split),
            can(other.is_some() && n > 3, clever * 0.8) * learnt(Style::Fake),
            can(!poor, 0.2 + clever * 0.6) * (1.3 - push) * learnt(Style::Slow),
        ];
        let style = self
            .dice
            .pick(&weights)
            .map_or(Style::Default, |i| styles[i]);
        let start = d.round.now - d.round.age.min(0.0);
        let long = (d.round.left + d.round.age.min(0.0)).clamp(60.0, 300.0);
        let wait = match style {
            Style::Rush => 0.0,
            Style::Default => self.dice.between(0.22, 0.4) * long,
            Style::Split => self.dice.between(0.16, 0.28) * long,
            Style::Fake => self.dice.between(0.2, 0.32) * long,
            Style::Slow => self.dice.between(0.35, 0.5) * long,
        };
        Plan {
            style,
            phase: Phase::Setup,
            goal,
            other,
            go_at: start + wait.min(75.0),
            since: start,
        }
    }

    /// The seconds the slowest of a group still needs to `at`.
    fn slowest(d: &Desk<'_>, ids: &[Id], at: Cell) -> f32 {
        ids.iter()
            .map(|id| d.secs(*id, at))
            .filter(|s| s.is_finite())
            .fold(0.0, f32::max)
    }

    fn enemies_at(&self, d: &Desk<'_>, goal: u8) -> f32 {
        self.board
            .near(d.map, d.map.goals[usize::from(goal)].cell, 3.0)
    }

    /// Whether enough of those who attack a goal are where their group gathers.
    fn gathered(&self, d: &Desk<'_>, goal: u8) -> bool {
        let g = &d.map.goals[usize::from(goal)];
        let (mut all, mut there) = (0, 0);
        for m in d.mates {
            if let Job::Attack {
                goal: mine, route, ..
            } = self.job(m.id, d.round.now)
                && mine == goal
                && let Some(r) = g.routes.get(usize::from(route))
            {
                all += 1;
                there += usize::from(d.secs(m.id, r.cells[r.gather]) < 1.6);
            }
        }
        all > 0 && there * 4 >= all * 3
    }

    /// Somebody stands where the group gathers and could throw a flash for it.
    pub fn has_flash(&mut self, id: Id) {
        let o = &mut self.opening;
        if !o.over && !o.ready.contains(&id) && !o.tried.contains(&id) {
            o.ready.push(id);
        }
    }

    pub fn throws_first(&self, id: Id) -> bool {
        self.opening.go.is_none() && self.opening.by.is_some_and(|b| b.0 == id)
    }

    /// The flash is in the air, and the others are where it can be seen in time if they start at
    /// `go`. `None`: there is no throw from here.
    pub fn flash_flies(&mut self, id: Id, go: Option<f32>) {
        if go.is_none() {
            self.opening.ready.retain(|r| *r != id);
            self.opening.tried.push(id);
            self.opening.by = None;
        }
        self.opening.go = go;
        self.next = go.map_or(self.next, |t| self.next.min(t));
    }

    /// Whether the group may go in: somebody throws a flash around the corner first.
    fn opened(&mut self, d: &Desk<'_>) -> bool {
        let now = d.round.now;
        let o = &mut self.opening;
        o.ready.retain(|id| d.mates.iter().any(|m| m.id == *id));
        if let Some(go) = o.go {
            o.over |= now >= go;
        }
        if o.over || o.go.is_some() {
            return o.over;
        }
        if let Some((id, since)) = o.by {
            if now - since < 4.5 && o.ready.contains(&id) {
                return false;
            }
            o.ready.retain(|r| *r != id);
            o.tried.push(id);
        }
        o.by = o.ready.first().map(|id| (*id, now));
        o.over = o.by.is_none();
        o.over
    }

    /// Sends all `bots` to the goals but those of `but`, who have something better to do. (Giving
    /// them this first and the other job then would begin the other one anew each time.)
    fn attack_jobs(&mut self, d: &Desk<'_>, bots: &[Id], go: bool, but: &[Id]) {
        let now = d.round.now;
        let plan = self.plan.clone();
        let routes = |g: u8| d.map.goals[usize::from(g)].routes.len().max(1);
        let main = plan.goal;
        // The first route is the short one; another round, another first.
        let first = if self.all_in {
            0
        } else {
            self.round as usize % routes(main)
        };
        for (i, id) in bots.iter().enumerate().filter(|(_, id)| !but.contains(id)) {
            let bomb = d.mates.iter().any(|m| m.id == *id && m.bomb);
            let (goal, route) = match plan.style {
                Style::Rush | Style::Slow => (main, first),
                Style::Split => (main, first + i % 2),
                Style::Fake => match plan.other {
                    Some(o) if !bomb && i % 4 == 1 => (o, i),
                    _ => (main, first),
                },
                Style::Default if plan.phase == Phase::Setup => match plan.other {
                    // Half of them look at the other goal; the bomb stays with the many.
                    Some(o) if !bomb && i % 2 == 1 => (o, i / 2),
                    _ => (main, first + i / 2),
                },
                Style::Default => match plan.other {
                    // One stays behind their backs.
                    Some(o) if !bomb && bots.len() > 3 && i == bots.len() - 1 => (o, i),
                    _ => (main, first + i % 2),
                },
            };
            let route = (route % routes(goal)) as u8;
            self.give(*id, Job::Attack { goal, route, go }, now);
        }
    }

    fn bomb_attack(&mut self, d: &Desk<'_>, bots: &[Id]) {
        let now = d.round.now;
        if let Some(bomb) = d.round.planted {
            self.plan.phase = Phase::After;
            let at = bomb
                .pos
                .unwrap_or(d.map.goals[usize::from(self.plan.goal)].pos);
            self.bomb_at = self.site_of(d, at);
            return self.guard_bomb(d, bots, at, bomb.blows - now);
        }
        let carrier = d.mates.iter().find(|m| m.bomb);
        if let (None, Some(at)) = (carrier, d.round.dropped) {
            self.fetch(d, bots, at);
            return;
        }
        // When there is little time left the nearest goal is the best.
        let secs = |g: u8| {
            let cell = d.map.goals[usize::from(g)].cell;
            carrier.map_or_else(|| Self::slowest(d, bots, cell), |c| d.secs(c.id, cell))
        };
        let goals = self.kinds(d.map);
        if goals.is_empty() {
            return self.fight(d, bots);
        }
        let late = self.all_in || d.round.left < secs(self.plan.goal) + 24.0;
        if self.plan.phase == Phase::Setup {
            // Where fewer of them wait.
            if now - self.plan.since > 8.0 && d.skill.tactics > 0.3 {
                let score = |g: u8| self.enemies_at(d, g) + secs(g) * 0.06;
                let best = goals
                    .iter()
                    .copied()
                    .min_by(|a, b| score(*a).total_cmp(&score(*b)));
                if let Some(best) = best
                    && score(best) + 1.2 < score(self.plan.goal)
                {
                    self.plan.other = Some(self.plan.goal);
                    self.plan.goal = best;
                    self.plan.since = now;
                }
            }
            let killed = self.order.len() > d.mates.len();
            let ahead = self.board.alive() < d.mates.len();
            let ready = now >= self.plan.go_at && self.gathered(d, self.plan.goal);
            let much = now >= self.plan.go_at + 14.0;
            let now_or_never = late || (killed && ahead) || self.plan.style == Style::Rush;
            if now_or_never || (ready || much) && self.opened(d) {
                self.plan.phase = Phase::Go;
                self.plan.since = now;
            }
        } else if self.plan.phase == Phase::Go && !late && now - self.plan.since > 6.0 {
            // It does not work here: everybody back, and to the other one.
            let lost = self.order.len() - d.mates.len().min(self.order.len());
            let hard = self.enemies_at(d, self.plan.goal) > d.mates.len() as f32 + 0.5;
            if let Some(o) = self
                .plan
                .other
                .filter(|o| hard && lost >= 1 && self.enemies_at(d, *o) < 1.2)
                && d.skill.tactics > 0.5
                && d.round.left > secs(o) + 30.0
            {
                self.plan.other = Some(self.plan.goal);
                self.plan.goal = o;
                self.plan.since = now;
            }
        }
        if late && d.skill.tactics > 0.2 {
            let near = goals
                .iter()
                .copied()
                .min_by(|a, b| secs(*a).total_cmp(&secs(*b)));
            self.plan.goal = near.unwrap_or(self.plan.goal);
            self.plan.style = Style::Rush;
        }
        // Who carries the bomb plants as soon as the place is reached.
        let mut plants = None;
        if let Some(c) = carrier.filter(|c| bots.contains(&c.id)) {
            let goal = self.plan.goal;
            let near = d.secs(c.id, d.map.goals[usize::from(goal)].cell);
            let at = match self.job(c.id, now) {
                Job::Plant { goal: g, at } if g == goal => Some(at),
                _ => None,
            };
            if self.plan.phase == Phase::Go && near < if at.is_some() { 6.0 } else { 4.0 } {
                let at = at.unwrap_or_else(|| self.plant_place(d, goal));
                self.give(c.id, Job::Plant { goal, at }, now);
                plants = Some(c.id);
            }
        }
        self.attack_jobs(d, bots, self.plan.phase == Phase::Go, plants.as_slice());
    }

    /// Where to plant: in the site, seen from few places, but from ours.
    fn plant_place(&mut self, d: &Desk<'_>, goal: u8) -> Vec3 {
        let g = &d.map.goals[usize::from(goal)];
        let Some((lo, hi)) = g.zone else { return g.pos };
        let inside = |p: Vec3| {
            p.x > lo.x + 20.0
                && p.x < hi.x - 20.0
                && p.y > lo.y + 20.0
                && p.y < hi.y - 20.0
                && p.z > lo.z - 40.0
                && p.z < hi.z + 10.0
        };
        let mut best = (f32::INFINITY, g.pos);
        for c in 0..d.map.len() as Cell {
            let p = d.map.place(c);
            if !inside(p.floor) || p.crouch || d.map.secs(g.cell, c) > 4.0 {
                continue;
            }
            let cover = if p.cover { 12.0 } else { 0.0 };
            let score = d.map.exposed(c) as f32 * d.skill.tactics - cover + self.dice.unit() * 14.0;
            if score < best.0 {
                best = (score, p.floor);
            }
        }
        best.1
    }

    fn site_of(&self, d: &Desk<'_>, at: Vec3) -> Option<u8> {
        let far = |g: &Goal| g.pos.distance_squared(at);
        let all = d.goals(GoalKind::Bomb);
        all.min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
            .map(|(i, _)| i)
    }

    fn cell_at(&self, d: &Desk<'_>, at: Vec3) -> Option<Cell> {
        let far = |c: &Cell| {
            let to = d.map.place(*c).floor - at;
            to.truncate().length_squared() + to.z * to.z * 4.0
        };
        (0..d.map.len() as Cell).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Places around `at` from which it can be seen, far apart from each other, in cover, each
    /// watching another way there. `within`: how many seconds away at most.
    fn ring(&self, d: &Desk<'_>, at: Cell, within: f32, ids: &[Id], see: bool) -> Vec<(Id, Job)> {
        let mut free: Vec<Id> = ids.to_vec();
        let mut taken: Vec<Cell> = Vec::new();
        let mut watched: Vec<Cell> = Vec::new();
        let mut jobs = Vec::new();
        let total = d.map.len().max(1) as f32;
        while !free.is_empty() {
            let mut best: Option<(f32, usize, Cell)> = None;
            for c in 0..d.map.len() as Cell {
                let (near, place) = (d.map.secs(c, at), d.map.place(c));
                if near > within || place.crouch || place.tight() || see && !d.map.sees(c, at) {
                    continue;
                }
                let apart = taken.iter().map(|t| d.map.secs(c, *t)).fold(3.0, f32::min);
                if apart < 0.5 {
                    continue;
                }
                let base = d.map.exposed(c) as f32 / total * 1.8
                    - if d.map.place(c).cover { 0.4 } else { 0.0 }
                    + (near - within * 0.5).abs() * 0.15
                    - apart * 0.35
                    + self.lessons.deaths[usize::from(c)] * 0.15;
                for (i, id) in free.iter().enumerate() {
                    let score = base + d.secs(*id, c) * 0.16;
                    if best.is_none_or(|b| score < b.0) {
                        best = Some((score, i, c));
                    }
                }
            }
            let Some((_, i, c)) = best else { break };
            let id = free.swap_remove(i);
            let watch = self.watch_from(d, c, &watched);
            watched.extend(watch);
            taken.push(c);
            jobs.push((id, Job::Hold { at: c, watch }));
        }
        jobs.extend(
            free.into_iter()
                .map(|id| (id, Job::Hold { at, watch: None })),
        );
        jobs
    }

    /// The place an enemy most likely comes into sight, seen from `c`; not one of `taken`.
    pub fn watch_from(&self, d: &Desk<'_>, c: Cell, taken: &[Cell]) -> Option<Cell> {
        let mut best: Option<(f32, Cell)> = None;
        for v in d.map.seen_from(c) {
            let far = d.map.place(c).floor.distance(d.map.place(v).floor);
            if far < 220.0 {
                continue;
            }
            let hidden = d.map.links(v).iter().filter(|(h, _)| !d.map.sees(c, *h));
            let danger = hidden
                .map(|(h, _)| {
                    self.board.threat(*h) + self.lessons.met[usize::from(*h)] * 0.5 + 0.02
                })
                .fold(0.0, f32::max);
            let again = taken.iter().any(|t| d.map.secs(*t, v) < 1.0);
            let score = danger / (500.0 + far) * if again { 0.3 } else { 1.0 };
            if danger > 0.0 && best.is_none_or(|b| score > b.0) {
                best = Some((score, v));
            }
        }
        best.map(|b| b.1)
    }

    /// Jobs of a ring only change when somebody died or came, not with every thought.
    fn keep_ring(&mut self, d: &Desk<'_>, bots: &[Id], at: Cell, within: f32, see: bool) {
        let now = d.round.now;
        let settled = |t: &Self, id: &Id| {
            matches!(t.job(*id, now), Job::Hold { at: c, .. } if d.map.secs(c, at) <= within + 0.1)
                && now - t.job_since(*id) < 14.0
        };
        let fresh: Vec<Id> = bots
            .iter()
            .copied()
            .filter(|id| !settled(self, id))
            .collect();
        if fresh.is_empty() {
            return;
        }
        for (id, job) in self.ring(d, at, within, bots, see) {
            if fresh.contains(&id) {
                self.give(id, job, now);
                if let Some(seat) = self.seats.get_mut(usize::from(id)) {
                    seat.since = now;
                }
            }
        }
    }

    fn guard_bomb(&mut self, d: &Desk<'_>, bots: &[Id], bomb: Vec3, left: f32) {
        let Some(at) = self.cell_at(d, bomb) else {
            return;
        };
        // Nobody can stop it any more: away from it.
        if left < 6.0 && d.skill.tactics > 0.15 {
            return self.run_from(d, bots, at);
        }
        if self.board.alive() == 0 {
            return self.run_from(d, bots, at);
        }
        self.keep_ring(d, bots, at, 3.6, true);
    }

    fn run_from(&mut self, d: &Desk<'_>, bots: &[Id], at: Cell) {
        let now = d.round.now;
        for id in bots {
            if matches!(self.job(*id, now), Job::Save { .. }) {
                continue;
            }
            let Some(here) = d.cell(*id) else { continue };
            let far = |c: &Cell| {
                let away = d
                    .map
                    .place(*c)
                    .floor
                    .distance(d.map.place(at).floor)
                    .min(2600.0)
                    / 250.0;
                let hidden = if d.map.sees(at, *c) { 0.0 } else { 2.0 };
                away + hidden - d.map.secs(here, *c) * 0.9 - self.board.threat(*c) * 3.0
            };
            let room = |c: &Cell| d.map.secs(here, *c) < 14.0 && !d.map.place(*c).tight();
            let all = (0..d.map.len() as Cell).filter(room);
            if let Some(c) = all.max_by(|a, b| far(a).total_cmp(&far(b))) {
                self.give(*id, Job::Save { at: c }, now);
            }
        }
    }

    fn fetch(&mut self, d: &Desk<'_>, bots: &[Id], at: Vec3) {
        let now = d.round.now;
        let Some(cell) = self.cell_at(d, at) else {
            return;
        };
        // A person who is as near as we are may have it.
        let person = d
            .mates
            .iter()
            .filter(|m| m.human)
            .map(|m| d.secs(m.id, cell))
            .fold(f32::INFINITY, f32::min);
        let mut near: Vec<(f32, Id)> = bots.iter().map(|id| (d.secs(*id, cell), *id)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let polite = d.defer_to_people && person < near[0].0 + 4.0 && d.round.left > 35.0;
        let skip = usize::from(!polite);
        if !polite {
            self.give(near[0].1, Job::Fetch(at), now);
        }
        let others: Vec<Id> = near.iter().skip(skip).map(|n| n.1).collect();
        self.keep_ring(d, &others, cell, 3.0, false);
    }

    /// Where a defender waits: the best places of the goal, each with another way to watch.
    fn posts(&mut self, d: &Desk<'_>, goal: u8, ids: &[Id]) {
        let now = d.round.now;
        let g = &d.map.goals[usize::from(goal)];
        let mut taken: Vec<(Cell, u8)> = Vec::new();
        for id in ids {
            if let Job::Hold { at, .. } = self.job(*id, now)
                && let Some(p) = g.posts.iter().find(|p| p.cell == at)
            {
                taken.push((at, p.route));
            }
        }
        for id in ids {
            let has = matches!(self.job(*id, now), Job::Hold { at, .. } if g.posts.iter().any(|p| p.cell == at));
            // Not all round at one place: they would know where.
            let bored = now - self.job_since(*id) > 25.0 + f32::from(*id % 7) * 3.0
                && self.board.near(d.map, g.cell, 4.0) < 0.5;
            if has && !bored {
                continue;
            }
            let mut weights = Vec::new();
            for p in &g.posts {
                let busy = taken.iter().any(|(c, _)| d.map.secs(*c, p.cell) < 0.6);
                let same = taken.iter().filter(|(_, r)| *r == p.route).count() as f32;
                let died = self.lessons.deaths[usize::from(p.cell)];
                let met = self.lessons.met[usize::from(p.watch)];
                let score = p.score - same * 0.5 - died * 0.25 * d.skill.tactics + met * 0.4
                    - d.secs(*id, p.cell).min(20.0) * 0.03;
                weights.push(if busy { 0.0 } else { (score * 3.0).exp() });
            }
            match self.dice.pick(&weights) {
                Some(i) => {
                    let p = g.posts[i];
                    taken.push((p.cell, p.route));
                    self.give(
                        *id,
                        Job::Hold {
                            at: p.cell,
                            watch: Some(p.watch),
                        },
                        now,
                    );
                }
                None if !has => self.keep_ring(d, &[*id], g.cell, 3.0, false),
                None => {}
            }
        }
    }

    /// Nobody came for a long while: some of those who wait go and look, one more every quarter of
    /// a minute. Returns who stays.
    fn look_for_them<'b>(&mut self, d: &Desk<'_>, bots: &'b [Id]) -> &'b [Id] {
        let now = d.round.now;
        let known = self.board.foes.iter().filter_map(|f| f.told());
        let last = known.map(|c| now - c.time).fold(d.round.age, f32::min);
        let patience = 35.0 + 45.0 * (1.0 - d.skill.aggression);
        if d.round.age < 70.0 || last < patience {
            return bots;
        }
        let go = 1 + ((last - patience) / 15.0) as usize;
        let stay = bots.len().saturating_sub(go).max(1);
        for id in &bots[stay..] {
            self.give(*id, Job::Hunt, now);
        }
        &bots[..stay]
    }

    /// Defenders for each goal: more where the enemies are, or usually come.
    fn share(&mut self, d: &Desk<'_>, bots: &[Id], goals: &[u8]) -> Vec<Vec<Id>> {
        let mut groups: Vec<Vec<Id>> = vec![Vec::new(); goals.len()];
        let mut need: Vec<f32> = goals
            .iter()
            .map(|g| {
                let seen = self.enemies_at(d, *g);
                let [tried, came] = self.lessons.goals[usize::from(*g)];
                let bomb = self.board.foes.iter().any(|f| {
                    f.alive
                        && f.bomb
                        && f.told().is_some_and(|c| {
                            d.map.secs(c.cell, d.map.goals[usize::from(*g)].cell) < 4.0
                        })
                });
                1.0 + 0.3 * came / tried
                    + d.skill.tactics * (seen * 0.9 + if bomb { 3.0 } else { 0.0 })
            })
            .collect();
        // People count where they are.
        for m in d.mates.iter().filter(|m| m.human) {
            let near = goals
                .iter()
                .position(|g| d.secs(m.id, d.map.goals[usize::from(*g)].cell) < 4.0);
            if let Some(i) = near {
                need[i] -= 0.5;
            }
        }
        let mut free = bots.to_vec();
        while !free.is_empty() {
            let load = |i: usize| (groups[i].len() as f32 + 0.5) / need[i].max(0.2);
            let Some(i) = (0..goals.len()).min_by(|a, b| load(*a).total_cmp(&load(*b))) else {
                break;
            };
            let cell = d.map.goals[usize::from(goals[i])].cell;
            // Who is there already stays.
            let here = |id: &Id| {
                let mine = matches!(self.job(*id, d.round.now), Job::Hold { at, .. } if d.map.secs(at, cell) < 5.0);
                d.secs(*id, cell) - if mine { 3.0 } else { 0.0 }
            };
            let k = (0..free.len())
                .min_by(|a, b| here(&free[*a]).total_cmp(&here(&free[*b])))
                .unwrap_or(0);
            groups[i].push(free.swap_remove(k));
        }
        groups
    }

    fn bomb_defence(&mut self, d: &Desk<'_>, bots: &[Id]) {
        let now = d.round.now;
        if let Some(bomb) = d.round.planted {
            return self.retake(d, bots, bomb.pos, bomb.blows - now, bomb.defuser);
        }
        let goals = self.kinds(d.map);
        if goals.is_empty() {
            return self.fight(d, bots);
        }
        // The bomb lies where we have seen it: nobody gets it.
        let few = self.board.alive() <= 1 && d.mates.len() >= 3;
        if few && d.round.age > 20.0 && d.skill.aggression > 0.3 {
            for (i, id) in bots.iter().enumerate() {
                if i > 0 {
                    self.give(*id, Job::Hunt, now);
                }
            }
            return self.posts(d, goals[0], &bots[..1]);
        }
        let bots = self.look_for_them(d, bots);
        let groups = self.share(d, bots, &goals);
        for (g, ids) in goals.iter().zip(groups) {
            self.posts(d, *g, &ids);
        }
        if let Some(most) = goals
            .iter()
            .copied()
            .max_by(|a, b| self.enemies_at(d, *a).total_cmp(&self.enemies_at(d, *b)))
        {
            self.plan.goal = most;
        }
    }

    fn retake(
        &mut self,
        d: &Desk<'_>,
        bots: &[Id],
        bomb: Option<Vec3>,
        left: f32,
        defuser: Option<Id>,
    ) {
        let now = d.round.now;
        self.plan.phase = Phase::After;
        let mut sites: Vec<u8> = self.kinds(d.map);
        if bomb.is_none() {
            let there = |g: &u8| {
                let cell = d.map.goals[usize::from(*g)].cell;
                bots.iter().any(|id| d.secs(*id, cell) < 1.0)
            };
            sites.retain(|g| !self.not_at.contains(g));
            self.not_at.extend(sites.extract_if(.., |g| there(g)));
            self.bomb_at = self.bomb_at.filter(|g| sites.contains(g));
            if sites.is_empty() {
                // Somewhere nobody thinks of: everybody looks for it.
                for id in bots {
                    self.give(*id, Job::Hunt, now);
                }
                return;
            }
        }
        // The beeping tells where it is; from far away one has to go and see.
        match bomb {
            Some(at) => self.bomb_at = self.site_of(d, at),
            None if sites.len() == 1 => self.bomb_at = Some(sites[0]),
            None => {}
        }
        let Some(site) = self.bomb_at else {
            // They were seen near one of them, or everybody looks somewhere else.
            for (i, id) in bots.iter().enumerate() {
                let likely = |g: &u8| self.enemies_at(d, *g);
                let best = sites
                    .iter()
                    .copied()
                    .max_by(|a, b| likely(a).total_cmp(&likely(b)));
                let g = match best {
                    Some(g) if likely(&g) > 0.8 => g,
                    _ => sites[i % sites.len()],
                };
                self.give(
                    *id,
                    Job::Hold {
                        at: d.map.goals[usize::from(g)].cell,
                        watch: None,
                    },
                    now,
                );
            }
            return;
        };
        let bomb = bomb.unwrap_or(d.map.goals[usize::from(site)].pos);
        let Some(cell) = self.cell_at(d, bomb) else {
            return;
        };
        if self.board.alive() == 0 && defuser.is_some_and(|id| !bots.contains(&id)) {
            return self.keep_ring(d, bots, cell, 2.0, true);
        }
        // The one with a kit, or who is nearest.
        let time = |id: Id| {
            let kit = d.mates.iter().any(|m| m.id == id && m.kit);
            d.secs(id, cell) + if kit { 5.5 } else { 10.5 }
        };
        let mut by_time: Vec<(f32, Id)> = bots.iter().map(|id| (time(*id), *id)).collect();
        by_time.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let (need, first) = by_time[0];
        if need > left + 0.3 {
            // Too late for it: the weapons are worth more, and the explosion is large.
            self.plan.phase = Phase::Save;
            return self.run_from(d, bots, cell);
        }
        let person = defuser.is_some_and(|id| d.mates.iter().any(|m| m.id == id && m.human))
            // Somebody has to do it when they do not, so not until the last moment.
            || defuser.is_none()
                && left > need + 3.0
                && d.leave_it(cell, left, |m| if m.kit { 5.5 } else { 10.5 });
        let enemies = self.board.alive();
        let spare = left - need;
        let close: Vec<Id> = bots
            .iter()
            .copied()
            .filter(|id| d.secs(*id, cell) < 5.0)
            .collect();
        let together = close.len() * 4 >= bots.len() * 3;
        let hopeless = d.mates.len() == 1 && enemies >= 3 && spare < 12.0 && d.skill.tactics > 0.6;
        if hopeless {
            self.plan.phase = Phase::Save;
            return self.run_from(d, bots, cell);
        }
        let go = enemies == 0 || together || spare < 9.0 || self.plan.style == Style::Rush;
        if go {
            // Once gone they do not stop again.
            self.plan.style = Style::Rush;
            let near = self.board.near(d.map, cell, 2.5);
            let safe = near < 0.5 || spare < 4.0;
            let mut cover: Vec<Id> = by_time.iter().skip(1).map(|t| t.1).collect();
            if person {
                cover.push(first);
            } else if safe || d.mates.len() == 1 {
                self.give(first, Job::Defuse, now);
            } else {
                cover.push(first);
            }
            self.keep_ring(d, &cover, cell, 2.2, true);
            return;
        }
        // First to the last place out of their sight, each from their side.
        for id in bots {
            if matches!(self.job(*id, now), Job::Attack { goal, .. } if goal == site) {
                continue;
            }
            let routes = &d.map.goals[usize::from(site)].routes;
            let best = |r: &super::map::Route| d.secs(*id, r.cells[r.gather]);
            let near =
                (0..routes.len()).min_by(|a, b| best(&routes[*a]).total_cmp(&best(&routes[*b])));
            let home = d.cell(*id).and_then(|c| d.map.way(c, cell, |_| 1.0));
            // On the own way, two and a half seconds before the bomb.
            let stop = home.and_then(|w| w.into_iter().find(|c| d.map.secs(*c, cell) < 3.6));
            match (stop, near) {
                (Some(at), _) => self.give(*id, Job::Hold { at, watch: None }, now),
                (None, Some(r)) => self.give(
                    *id,
                    Job::Attack {
                        goal: site,
                        route: r as u8,
                        go: false,
                    },
                    now,
                ),
                _ => {}
            }
        }
    }

    /// Whether hostage `id` could not follow a moment ago: the others do not wait for it.
    pub fn left_behind(&self, id: u32, now: f32) -> bool {
        self.lost.iter().any(|l| l.0 == id && now < l.1)
    }

    /// CTs who get hostages, or bring a VIP to safety.
    fn rescue(&mut self, d: &Desk<'_>, bots: &[Id]) {
        let now = d.round.now;
        if let Some(vip) = d.mates.iter().find(|m| m.vip) {
            return self.escort(d, bots, vip);
        }
        let waiting: Vec<&Hostage> = d
            .round
            .hostages
            .iter()
            .filter(|h| h.follows.is_none() && !self.left_behind(h.id, now))
            .collect();
        let with_us = d.round.hostages.iter();
        let with_us: Vec<Id> = with_us
            .filter(|h| !self.left_behind(h.id, now))
            .filter_map(|h| h.follows)
            .collect();
        let led = |id: Id| with_us.contains(&id);
        let leaders: Vec<Id> = d.mates.iter().map(|m| m.id).filter(|id| led(*id)).collect();
        let home = |id: Id| {
            let homes = d.goals(GoalKind::Rescue);
            homes
                .min_by(|a, b| d.secs(id, a.1.cell).total_cmp(&d.secs(id, b.1.cell)))
                .map(|h| h.0)
        };
        // The goal where hostages still wait.
        let left_at = |g: &Goal| {
            waiting
                .iter()
                .filter(|h| h.pos.distance(g.pos) < 700.0)
                .count()
        };
        if self.plan.phase != Phase::After && !leaders.is_empty() {
            self.plan.phase = Phase::After;
        }
        let goals = self.kinds(d.map);
        let here = d.map.goals.get(usize::from(self.plan.goal));
        if here.is_none_or(|g| left_at(g) == 0) {
            let next = goals
                .iter()
                .copied()
                .filter(|g| left_at(&d.map.goals[usize::from(*g)]) > 0);
            let sum = |g: &u8| Self::slowest(d, bots, d.map.goals[usize::from(*g)].cell);
            if let Some(g) = next.min_by(|a, b| sum(a).total_cmp(&sum(b))) {
                self.plan.goal = g;
            } else if waiting.is_empty() && leaders.is_empty() {
                return self.fight(d, bots);
            }
        }
        let goal = self.plan.goal;
        let cell = d.map.goals[usize::from(goal)].cell;
        let ready = now >= self.plan.go_at && self.gathered(d, goal);
        let late = self.all_in || d.round.left < Self::slowest(d, bots, cell) * 2.0 + 40.0;
        if self.plan.phase == Phase::Setup
            && (late
                || self.plan.style == Style::Rush
                || (ready || now >= self.plan.go_at + 14.0) && self.opened(d))
        {
            self.plan.phase = Phase::Go;
        }
        let near = |id: Id| d.secs(id, cell);
        // Nobody of them was seen or heard right there just now.
        let calm = !self.board.foes.iter().filter(|f| f.alive).any(|f| {
            let told = f.told();
            told.is_some_and(|c| now - c.time < 3.5 && d.map.secs(c.cell, cell) < 2.5)
        });
        let mut free: Vec<Id> = Vec::new();
        // Those who walk home with hostages now; people among them.
        let person = |id: &Id| d.mates.iter().any(|m| m.id == *id && m.human);
        let mut leading: Vec<Id> = leaders.iter().copied().filter(person).collect();
        let more = left_at(&d.map.goals[usize::from(goal)]) > 0;
        for id in bots {
            // With some behind them they go, once no other one waits right there.
            if led(*id) && !(more && calm && near(*id) < 3.0) {
                if let Some(home) = home(*id) {
                    self.give(*id, Job::Lead { home }, now);
                    leading.push(*id);
                }
            } else {
                free.push(*id);
            }
        }
        if self.plan.phase == Phase::Setup {
            return self.attack_jobs(d, &free, false, &[]);
        }
        let there = bots.iter().any(|id| near(*id) < 1.8);
        // Around it for a while and nothing happened: somebody has to go in. And when they are in
        // there, all of us: waiting is what they want.
        if !bots.iter().any(|id| near(*id) < 3.5) {
            (self.calm_since, self.near_since) = (now, now);
        }
        if !calm {
            self.calm_since = now;
        }
        let long = now - self.calm_since > 4.0 + 6.0 * (1.0 - d.skill.aggression);
        let storm = !calm && self.all_in
            || !calm && now - self.near_since > 8.0 + 10.0 * (1.0 - d.skill.aggression);
        let taken = self.plan.phase == Phase::After;
        let quiet =
            (calm && (there || taken)) || long || self.board.near(d.map, cell, 2.0) < 0.6 || late;
        let hand = free
            .iter()
            .copied()
            .filter(|id| near(*id) < 4.0 || self.plan.phase == Phase::After);
        // Who has begun with it goes on.
        let far = |id: Id| {
            near(id)
                - if matches!(self.job(id, now), Job::Rescue { .. }) {
                    7.0
                } else if led(id) {
                    4.0
                } else {
                    0.0
                }
        };
        let hand = hand.min_by(|a, b| far(*a).total_cmp(&far(*b)));
        // There, and home again with them.
        let homes = d.goals(GoalKind::Rescue);
        let back = homes
            .map(|h| d.map.secs(cell, h.1.cell))
            .fold(f32::INFINITY, f32::min);
        let theirs = !late && d.leave_it(cell, d.round.left, |_| back * 1.7 + 20.0);
        let quiet = quiet && !theirs;
        if let Some(id) = hand.filter(|_| quiet && left_at(&d.map.goals[usize::from(goal)]) > 0) {
            self.give(id, Job::Rescue { goal }, now);
            free.retain(|f| *f != id);
        }
        // Whoever has some behind them and nothing to fetch goes home with them.
        for id in free.clone().into_iter().filter(|id| led(*id)) {
            if let Some(home) = home(id) {
                self.give(id, Job::Lead { home }, now);
                leading.push(id);
                free.retain(|f| *f != id);
            }
        }
        // The others go with those who lead, or keep the place.
        let ours: Vec<Id> = free.iter().copied().filter(|id| near(*id) < 3.0).collect();
        let on_way: Vec<Id> = free.iter().copied().filter(|id| near(*id) >= 3.0).collect();
        if !leading.is_empty() && self.all_in && !waiting.is_empty() {
            // No time to walk home together first.
            self.attack_jobs(d, &free, true, &[]);
        } else if !leading.is_empty() {
            for (i, id) in free.iter().enumerate() {
                self.give(*id, Job::Follow(leading[i % leading.len()]), now);
            }
        } else {
            if storm {
                for id in &ours {
                    self.give(*id, Job::Hunt, now);
                }
            } else {
                self.keep_ring(d, &ours, cell, 2.5, false);
            }
            self.attack_jobs(d, &on_way, true, &[]);
        }
    }

    fn escort(&mut self, d: &Desk<'_>, bots: &[Id], vip: &Mate) {
        let now = d.round.now;
        if self.plan.phase == Phase::Setup
            && (self.plan.style == Style::Rush
                || (self.gathered(d, self.plan.goal)
                    && now >= self.plan.go_at.min(d.round.now - d.round.age + 40.0)
                    || now >= self.plan.go_at + 14.0)
                    && self.opened(d))
        {
            self.plan.phase = Phase::Go;
        }
        let go = self.plan.phase == Phase::Go;
        if vip.human {
            let guards = &bots[..bots.len().min(3)];
            for id in guards {
                self.give(*id, Job::Follow(vip.id), now);
            }
            return self.attack_jobs(d, bots, go, guards);
        }
        self.attack_jobs(d, bots, go, &[vip.id]);
        // The VIP goes behind somebody, and alone when nobody is left.
        let goal = d.map.goals[usize::from(self.plan.goal)].cell;
        let first = bots.iter().copied().filter(|id| *id != vip.id);
        let old = match self.job(vip.id, now) {
            Job::Follow(id) => Some(id),
            _ => None,
        };
        let far = |id: Id| d.secs(id, goal) - if old == Some(id) { 3.0 } else { 0.0 };
        let first = first.min_by(|a, b| far(*a).total_cmp(&far(*b)));
        if let Some(first) =
            first.filter(|f| d.secs(vip.id, goal) > 3.0 && d.secs(*f, goal) + 1.0 < 60.0)
        {
            self.give(vip.id, Job::Follow(first), now);
        } else {
            self.give(
                vip.id,
                Job::Attack {
                    goal: self.plan.goal,
                    route: 0,
                    go: true,
                },
                now,
            );
        }
    }

    /// Terrorists who keep hostages, or wait for a VIP.
    fn keep(&mut self, d: &Desk<'_>, bots: &[Id]) {
        let now = d.round.now;
        let gone: Vec<&Hostage> = d
            .round
            .hostages
            .iter()
            .filter(|h| h.follows.is_some())
            .collect();
        let goals = self.kinds(d.map);
        if goals.is_empty() {
            return self.fight(d, bots);
        }
        // Hostages are missed, or heard on their way: half of us to where they are brought.
        if !gone.is_empty() {
            let homes: Vec<Cell> = d.goals(GoalKind::Rescue).map(|g| g.1.cell).collect();
            for (i, id) in bots.iter().enumerate() {
                match homes.get(i / 2 % homes.len().max(1)) {
                    Some(home) if i % 2 == 0 => self.keep_ring(d, &[*id], *home, 4.0, false),
                    _ => self.give(*id, Job::Hunt, now),
                }
            }
            return;
        }
        let bots = self.look_for_them(d, bots);
        let groups = self.share(d, bots, &goals);
        for (g, ids) in goals.iter().zip(groups) {
            self.posts(d, *g, &ids);
        }
    }

    /// A map without a goal, or a round where it is lost: good places, then the enemies.
    fn fight(&mut self, d: &Desk<'_>, bots: &[Id]) {
        let now = d.round.now;
        let calm = 14.0 + 22.0 * (1.0 - d.skill.aggression);
        for (i, id) in bots.iter().enumerate() {
            let old = now - self.job_since(*id) > calm + f32::from(*id % 5) * 2.0;
            let wait = !d.map.meetings.is_empty() && i % 3 != 0 && d.skill.tactics > 0.25;
            let job = self.job(*id, now);
            if !wait || (old && matches!(job, Job::Hold { .. })) {
                // Not again to the same place at once.
                if !matches!(job, Job::Hunt) || !wait {
                    self.give(*id, Job::Hunt, now);
                }
            } else if matches!(job, Job::Hunt)
                && (now - self.job_since(*id) > 12.0 || d.round.age < 2.0)
            {
                let meeting = d.map.meetings[(i + self.round as usize) % d.map.meetings.len()];
                let found = self.ring(d, meeting, 2.4, &[*id], true);
                for (id, job) in found {
                    self.give(id, job, now);
                }
            }
        }
    }
}
