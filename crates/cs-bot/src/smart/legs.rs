//! Walking: a way over the navigation mesh, smooth and with room to the walls, over boxes, up
//! ladders, around teammates, and out of every corner one gets stuck in.

use cs_assets::nav::{NavAttribute, NavDir};
use cs_pm::collision::Hull;
use glam::{Vec2, Vec3};

use super::{Around, Dice, Me, Scratch, Smart};
use crate::combat::angle_diff;
use crate::nav_gen::NavWorld;
use crate::nav_mesh::NavMesh;
use crate::path::{
    PathAction, PathCostParams, PathObstacles, PathWaypoint, TraverseKind, find_path,
    find_path_with_scratch,
};
use crate::steps::{Ladder, Walker, narrow, past_mates, to_ladder};

/// How far ahead on the way the feet aim: corners become curves.
const AHEAD: f32 = 46.0;

#[derive(Debug, Clone, Default)]
pub struct Legs {
    path: Vec<PathWaypoint>,
    at: usize,
    goal: Option<Vec3>,
    replan: f32,
    /// Where and when the feet last got on.
    mark: Vec3,
    mark_time: f32,
    /// The lowest and the highest place on this ladder so far, and when we were on it last.
    rungs: (f32, f32, f32),
    /// How often in a row they did not.
    stuck: u8,
    /// A way out: a direction, until when, and with a jump.
    out: Option<(Vec2, f32, bool)>,
    /// Areas that did not work, and until when.
    shun: [(u32, f32); 4],
    jumped: f32,
    /// Where we jump, since when, and when the last time.
    hops: (Vec3, f32, f32),
    waits: f32,
    /// Since when somebody else is on the ladder we want.
    queue: f32,
    /// Until when we go back on a ladder, because somebody comes the other way.
    back: f32,
    /// When a way from beside us was searched the last time.
    searched: f32,
    /// Whether the way has to do without ducking.
    upright: bool,
    /// Whether the feet have to be on the goal itself.
    exact: bool,
}

/// What the feet want.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Step {
    pub go: Vec2,
    pub jump: bool,
    pub duck: bool,
    /// Ladders need the eyes.
    pub look: Option<(f32, f32)>,
    pub ladder: bool,
    pub arrived: bool,
}

fn walkable(w: &PathWaypoint) -> bool {
    let flat = matches!(w.traverse, TraverseKind::Start | TraverseKind::Cardinal(_));
    w.action == PathAction::Walk && flat && !w.has_door && !w.has_breakable
}

/// Whether one can walk straight from `a` to `b` on the mesh, past the walls.
fn straight(world: &dyn NavWorld, mesh: &NavMesh, a: Vec3, b: Vec3) -> bool {
    let side = (b - a).truncate().normalize_or_zero().perp() * 15.0;
    for (up, side) in [(22.0, side), (22.0, -side), (54.0, Vec2::ZERO)] {
        let off = side.extend(up);
        if world.trace_line(a + off, b + off).fraction < 1.0 {
            return false;
        }
    }
    let steps = (a.distance(b) / 24.0).ceil().max(2.0) as usize;
    (0..=steps).all(|i| {
        let p = a.lerp(b, i as f32 / steps as f32);
        let Some(area) = mesh.get_nav_area(p + Vec3::Z * 12.0, 48.0) else {
            return false;
        };
        let a = &mesh.areas()[area];
        let bad = [
            NavAttribute::PRECISE,
            NavAttribute::JUMP,
            NavAttribute::CROUCH,
        ];
        !bad.into_iter().any(|x| a.attributes.contains(x))
            && !mesh.is_area_blocked(area)
            && (a.z_at(p.x, p.y) - p.z).abs() < 30.0
    })
}

/// `p` a little further from the walls beside it.
fn off_the_wall(world: &dyn NavWorld, mesh: &NavMesh, p: Vec3) -> Vec3 {
    const ROOM: f32 = 34.0;
    let from = p + Vec3::Z * 30.0;
    let mut push = Vec2::ZERO;
    for k in 0..8 {
        let dir = Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4);
        let free = world
            .trace_line(from, from + (dir * ROOM).extend(0.0))
            .fraction;
        push -= dir * (1.0 - free) * ROOM * 0.5;
    }
    let new = p + push.clamp_length_max(20.0).extend(0.0);
    match mesh.get_nav_area(new + Vec3::Z * 12.0, 48.0) {
        Some(area) => {
            let z = mesh.areas()[area].z_at(new.x, new.y);
            if (z - p.z).abs() < 18.0 {
                new.with_z(z)
            } else {
                p
            }
        }
        None => p,
    }
}

impl Legs {
    pub fn goal(&self) -> Option<Vec3> {
        self.goal
    }

    pub fn stop(&mut self) {
        self.goal = None;
        self.path.clear();
        self.at = 0;
    }

    /// The next goal is another one: what did not work before does not count.
    pub fn try_anew(&mut self) {
        self.stuck = 0;
    }

    /// Off the mesh, where no way begins: a few steps to where there is floor again. Where to.
    pub fn stray(&mut self, me: &Me, a: &Around<'_>, dice: &mut Dice) -> Option<Vec3> {
        let hull = if me.ducked {
            Hull::Crouched
        } else {
            Hull::Standing
        };
        let mine = a.mesh.get_nav_area(me.pos, 120.0);
        let mut best: Option<(f32, Vec3)> = None;
        for k in 0..12 {
            let turn = k as f32 * std::f32::consts::FRAC_PI_6;
            let dir = Vec2::from_angle(turn).extend(0.0);
            let hit = a.world.trace_hull(me.pos, me.pos + dir * 90.0, hull);
            if hit.start_solid || hit.fraction < 0.3 {
                continue;
            }
            let end = me.pos + dir * (90.0 * hit.fraction - 2.0);
            let down = a.world.trace_hull(end, end - Vec3::Z * 230.0, hull);
            if down.fraction >= 1.0 {
                continue;
            }
            let new = a.mesh.get_nav_area(down.end_pos, 120.0);
            let known = if new.is_some() && new != mine {
                1.0
            } else {
                0.0
            };
            let score = hit.fraction + known + dice.unit() * 0.8;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, down.end_pos));
            }
        }
        let to = best?.1;
        self.stop();
        self.goal = Some(to);
        self.replan = a.round.now + 1.0;
        Some(to)
    }

    pub fn stuck(&self) -> u8 {
        self.stuck
    }

    /// Where we would go if nobody were in the way.
    pub fn heading(&self, me: &Me) -> Vec2 {
        let to = self.path.get(self.at).map(|w| w.pos).or(self.goal);
        to.map_or(Vec2::ZERO, |to| {
            (to - me.pos).truncate().normalize_or_zero()
        })
    }

    /// Whether the feet get nowhere just now.
    pub fn halted(&self, now: f32) -> bool {
        self.goal.is_some() && now - self.mark_time > 0.3
    }

    /// Out of the way of a mate at `from` who wants to go along `dir`. Where to.
    pub fn aside(&mut self, me: &Me, a: &Around<'_>, from: Vec3, dir: Vec2) -> Option<Vec3> {
        let hull = if me.ducked {
            Hull::Crouched
        } else {
            Hull::Standing
        };
        let mut best: Option<(f32, Vec3)> = None;
        for k in 0..12 {
            let to = Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_6);
            let hit = a
                .world
                .trace_hull(me.pos, me.pos + (to * 80.0).extend(0.0), hull);
            if hit.start_solid || hit.fraction < 0.2 {
                continue;
            }
            let end = me.pos + (to * (80.0 * hit.fraction - 2.0)).extend(0.0);
            let down = a.world.trace_hull(end, end - Vec3::Z * 60.0, hull);
            if down.fraction >= 1.0 {
                continue;
            }
            let off = (end - from).truncate();
            // Beside the line is best; in a corridor further along it.
            let beside = off.perp_dot(dir).abs().min(48.0) / 48.0;
            let along = (off.dot(dir) / 160.0).clamp(-0.3, 1.0);
            let mates = a.mates.iter().filter(|m| m.pos.distance(end) < 40.0);
            let score = beside + along * 0.6 - mates.count() as f32 * 0.7;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, down.end_pos));
            }
        }
        let to = best?.1;
        self.stop();
        self.goal = Some(to);
        self.replan = a.round.now + 1.5;
        Some(to)
    }

    /// For somebody who looks for a mistake.
    pub fn why(&self) -> String {
        let next = self.path.iter().skip(self.at).take(3);
        let next: Vec<String> = next
            .map(|w| {
                format!(
                    "{:.0} area {} {:?} {:?}",
                    w.pos, w.area_id, w.action, w.traverse
                )
            })
            .collect();
        format!(
            "goal {:?} stuck {} at {} of {}: {}",
            self.goal.map(Vec3::round),
            self.stuck,
            self.at,
            self.path.len(),
            next.join(" > "),
        )
    }

    /// The rest of the way.
    pub fn rest(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.path.iter().skip(self.at).map(|w| w.pos)
    }

    /// Whether the feet have to be on the goal itself, as for something on the floor.
    pub fn exact(&mut self, on: bool) {
        self.exact = on;
    }

    /// Whether hostages come along, who only walk upright.
    pub fn upright(&mut self, on: bool) {
        self.replan = if self.upright == on { self.replan } else { 0.0 };
        self.upright = on;
    }

    /// Somebody who follows us does not get on at `from`: for a while not over the next place on
    /// their way to us. Returns where that is.
    pub fn never_over(&mut self, from: Vec3, me: &Me, a: &Around<'_>) -> Option<Vec3> {
        let (how, free) = (PathCostParams::upright(), PathObstacles::default());
        let way = find_path(a.mesh, from, me.feet(), &how, &free)?;
        let mut next = way.waypoints.iter().skip(1);
        let next = next.find(|w| w.pos.distance(from) >= 40.0)?;
        let oldest =
            (0..self.shun.len()).min_by(|x, y| self.shun[*x].1.total_cmp(&self.shun[*y].1));
        self.shun[oldest.unwrap_or(0)] = (next.area_id, a.round.now + 60.0);
        self.replan = 0.0;
        Some(next.pos)
    }

    /// How long the way is that is left, in units.
    pub fn length(&self, me: &Me) -> f32 {
        let mut at = me.feet();
        let steps = self
            .rest()
            .map(|p| p.distance(std::mem::replace(&mut at, p)));
        steps.sum()
    }

    /// Tries again what did not work.
    pub fn forgive(&mut self) {
        self.shun = Default::default();
        self.stuck = 0;
    }

    /// Whether the next steps go up or down a ladder.
    pub fn climbs(&self) -> bool {
        let next = self.path.get(self.at);
        next.is_some_and(|w| matches!(w.action, PathAction::LadderTraverse { .. }))
    }

    /// On a ladder of the way, or in the air just behind its end.
    pub fn on_rungs(&self, me: &Me, now: f32) -> bool {
        match me.ladder {
            Some(_) => self.climbs(),
            None => !me.ground && (0.0..0.8).contains(&(now - self.rungs.2)),
        }
    }

    /// Makes the way to `goal` when it is new, old, or lost. `false`: there is none.
    pub fn plan(&mut self, me: &Me, goal: Vec3, a: &Around<'_>, scratch: &mut Scratch) -> bool {
        let now = a.round.now;
        let same = self
            .goal
            .is_some_and(|g| g.distance_squared(goal) < 40.0 * 40.0);
        if same && !self.path.is_empty() && now < self.replan {
            return true;
        }
        // Not in the middle of a ladder or a jump.
        if !self.path.is_empty() && same && (me.ladder.is_some() || !me.ground) {
            return true;
        }
        if scratch.path.tired() {
            // Everybody wants a new way in this frame: the old one until the next thought.
            if self.path.is_empty() {
                self.goal = None;
            }
            return true;
        }
        let shun = self
            .shun
            .map(|(area, until)| if until > now { area } else { 0 });
        let params = if self.upright {
            PathCostParams {
                shun,
                ..PathCostParams::upright()
            }
        } else {
            PathCostParams {
                shun,
                crouch_penalty: 6.0,
                ..PathCostParams::default()
            }
        };
        self.goal = Some(goal);
        self.replan = now + 3.0;
        let from = me.feet() + Vec3::Z * 8.0;
        let before = scratch.path.spent();
        let mut path =
            find_path_with_scratch(a.mesh, from, goal, &params, a.obstacles, &mut scratch.path);
        let small = scratch.path.spent().saturating_sub(before) < 60;
        let none = path.as_ref().is_none_or(|p| !p.reached_goal);
        if none && small && me.ground && now > self.searched + 1.5 {
            self.searched = now;
            // In a corner the mesh has no way out of: from the next piece of floor beside it.
            for start in others_near(a, from) {
                let new = find_path_with_scratch(
                    a.mesh,
                    start,
                    goal,
                    &params,
                    a.obstacles,
                    &mut scratch.path,
                );
                if new.as_ref().is_some_and(|p| p.reached_goal) {
                    path = new;
                    break;
                }
            }
        }
        let Some(path) = path else {
            self.path.clear();
            return false;
        };
        self.path = self.pull(path.waypoints, a);
        self.at = usize::from(self.path.len() > 1);
        path.reached_goal
    }

    /// Leaves out the points one can walk past, and gives the others room.
    fn pull(&self, path: Vec<PathWaypoint>, a: &Around<'_>) -> Vec<PathWaypoint> {
        let mut new: Vec<PathWaypoint> = Vec::with_capacity(path.len());
        let mut i = 0;
        while i < path.len() {
            let mut w = path[i].clone();
            if i > 0 && i + 1 < path.len() && walkable(&w) {
                w.pos = off_the_wall(a.world, a.mesh, w.pos);
            }
            new.push(w);
            let from = new[new.len() - 1].pos;
            let mut next = i + 1;
            // No further than makes sense to look: most of a long way is walked later.
            while next + 1 < path.len()
                && walkable(&path[next])
                && walkable(&path[next + 1])
                && straight(a.world, a.mesh, from, path[next + 1].pos)
            {
                next += 1;
            }
            i = next;
        }
        new
    }

    fn advance(&mut self, me: &Me, a: &Around<'_>) {
        let (feet, mesh) = (me.feet(), a.mesh);
        let hull = if me.ducked {
            Hull::Crouched
        } else {
            Hull::Standing
        };
        // Whether there is no corner between us and the next point.
        let open = |to: Vec3| {
            let off = (to - feet).truncate().clamp_length_max(140.0);
            let from = me.pos + Vec3::Z;
            let hit = a.world.trace_body(from, from + off.extend(0.0), hull);
            hit.fraction >= 1.0 || hit.start_solid
        };
        while self.at + 1 < self.path.len() {
            let w = &self.path[self.at];
            let done = match w.action {
                PathAction::LadderTraverse {
                    ladder_idx,
                    ascending,
                    ..
                } => {
                    let ladder = mesh.ladder(ladder_idx);
                    me.ladder.is_none()
                        && ladder.is_none_or(|l| match ascending {
                            true => feet.z >= l.top.z - 12.0,
                            false => feet.z <= l.bottom.z + 18.0,
                        })
                }
                _ => {
                    let off = (w.pos - feet).truncate();
                    let after = self.path[self.at + 1].pos;
                    let next = (after - w.pos).truncate();
                    let near = off.length_squared() < 30.0 * 30.0;
                    // Or already past it.
                    let past = off.length_squared() < 90.0 * 90.0 && off.dot(next) < 0.0;
                    (near || (past && walkable(w) && open(after)))
                        && (w.pos.z - feet.z).abs() < 40.0
                }
            };
            if !done {
                break;
            }
            self.at += 1;
        }
    }

    /// The next step on the way.
    pub fn walk(&mut self, me: &Me, a: &Around<'_>, dice: &mut Dice) -> Step {
        let now = a.round.now;
        let Some(goal) = self.goal else {
            self.rest_here(me, now);
            return Step {
                arrived: true,
                ..Step::default()
            };
        };
        if me.top < 30.0 {
            // Held at the start of a round: that is not being stuck.
            self.rest_here(me, now);
        }
        let feet = me.feet();
        let near = if self.exact { 9.0 } else { 20.0 };
        let there = (goal - feet).truncate().length() < near && (goal.z - feet.z).abs() < 60.0;
        if there && me.ladder.is_none() {
            self.rest_here(me, now);
            return Step {
                arrived: true,
                ..Step::default()
            };
        }
        self.advance(me, a);
        let z = me.pos.z;
        if me.ladder.is_none() || now < self.back || self.rungs.2 > now {
            (self.rungs.0, self.rungs.1) = (z, z);
        }
        if me.ladder.is_some() {
            self.rungs.2 = now;
        }
        if let Some(mut step) = self.climb(me, a, goal) {
            if step.go == Vec2::ZERO && me.ladder.is_none() {
                // Somebody else is on it. Not for ever: then another way.
                if self.queue == 0.0 {
                    self.queue = now;
                }
                if now - self.queue < 9.0 {
                    self.mark_time = now;
                    return step;
                }
                self.shun_next(now);
            }
            self.queue = 0.0;
            if let Some((out, _, _)) = self.out.filter(|o| now < o.1 && me.ladder.is_none()) {
                return Step { go: out, ..step };
            }
            if me.ladder.is_some() && now >= self.back && now - self.mark_time > 0.7 {
                // Head to head with a mate: back, one of us has to. Who stands beside the ladder
                // is not in the way.
                let meets = a.mates.iter().any(|m| {
                    let off = m.pos - me.pos;
                    off.truncate().length() < 44.0 && (30.0..100.0).contains(&off.z.abs())
                });
                if meets {
                    self.back = now + 2.5;
                    self.mark_time = now;
                }
            }
            // Hanging for long without getting anywhere: let go and think again. At once when the
            // feet rest on an edge behind the ladder and it is not far down.
            let patience = match me.ladder {
                None => 1.5,
                // One that only stands beside the way.
                Some(_) if !self.climbs() => 1.2,
                Some((low, _)) if feet.z - low.z < 160.0 && goal.z < feet.z - 40.0 => 0.7,
                Some(_) => 2.5,
            };
            if self.no_progress(me, now, patience) {
                if me.ladder.is_some() {
                    self.stuck = self.stuck.saturating_add(1);
                    self.mark_time = now;
                    step.jump = true;
                    if self.stuck >= 2 {
                        self.shun_next(now);
                    }
                } else {
                    self.get_out(me, a, step.go.normalize_or_zero(), dice);
                }
                self.replan = 0.0;
            }
            return step;
        }
        self.queue = 0.0;
        let mut step = Step::default();
        let next = self.path.get(self.at);
        let to = next.map_or(goal, |w| w.pos);
        let off = (to - feet).truncate();
        let mut dir = off.normalize_or_zero();
        if let Some(w) = next {
            // Down before a low place, and up only behind it.
            let low =
                |i: usize| self.path.get(i).map(|w| w.action) == Some(PathAction::CrouchRequired);
            step.duck = low(self.at) || (me.ducked && self.at > 0 && low(self.at - 1));
            // A curve, where the next piece is flat as well.
            if walkable(w)
                && off.length() < AHEAD
                && let Some(after) = self.path.get(self.at + 1).filter(|n| walkable(n))
            {
                let on = (after.pos - w.pos).truncate().normalize_or_zero();
                let point = w.pos.truncate() + on * (AHEAD - off.length());
                // Not through the corner itself.
                let hull = if me.ducked || step.duck {
                    Hull::Crouched
                } else {
                    Hull::Standing
                };
                let from = me.pos + Vec3::Z;
                let hit = a.world.trace_body(from, point.extend(from.z), hull);
                if hit.fraction >= 1.0 || hit.start_solid {
                    dir = (point - feet.truncate()).normalize_or_zero();
                }
            }
            let up = w.pos.z - feet.z;
            let jumps = w.action == PathAction::JumpRequired || up > 18.5;
            // Early enough in full run; later when it stops us before that.
            let slow = me.vel.truncate().length() < 60.0;
            let near = if slow { 110.0 } else { 74.0 };
            step.jump = jumps && up > 8.0 && up < 62.0 && off.length() < near;
        }
        self.feel_ahead(me, a.world, &mut dir, &mut step);
        dir = self.make_room(me, a, dir, dice);

        if self.no_progress(me, now, 0.45) {
            self.get_out(me, a, dir, dice);
        }
        if let Some((out, until, jump)) = self.out {
            if now < until && !(step.jump && !jump) {
                dir = out;
                step.jump |= jump;
            } else {
                self.out = None;
            }
        }
        // Over a box: the legs up while in the air.
        let far = (me.pos - self.hops.0).truncate().length();
        if far > 40.0 || !(0.0..3.0).contains(&(now - self.hops.2)) {
            self.hops = (me.pos, now, now);
        }
        // Jumping in one place for two seconds was enough.
        let vain = now - self.hops.1 > 2.0;
        if step.jump && me.ground && now - self.jumped > 0.7 && !vain {
            (self.jumped, self.hops.2) = (now, now);
        } else {
            if step.jump && me.ground && vain && now > self.replan - 2.5 {
                self.shun_next(now);
            }
            step.jump = false;
        }
        let air = now - self.jumped;
        if (0.05..0.6).contains(&air) {
            step.duck = true;
        }
        step.go = dir;
        step
    }

    /// The next piece of the way is closed for good.
    pub fn give_up(&mut self, now: f32) {
        self.shun_next(now);
    }

    /// Standing is what we want just now.
    pub fn rest_here(&mut self, me: &Me, now: f32) {
        self.mark = me.pos;
        self.mark_time = now;
        self.stuck = 0;
        self.out = None;
    }

    fn no_progress(&mut self, me: &Me, now: f32, secs: f32) -> bool {
        // A jump in one place is no progress.
        let flat = (me.pos - self.mark).truncate().length();
        let far = if me.ladder.is_some() {
            // Nor is up and down on a ladder: only a rung where we were not yet.
            let (low, high, _) = self.rungs;
            flat.max(me.pos.z - high).max(low - me.pos.z)
        } else if me.ground {
            me.pos.distance(self.mark)
        } else {
            flat
        };
        // Ducked and quiet one is three to six times slower.
        let on = far > if me.ducked { 9.0 } else { 22.0 };
        if on || self.mark_time > now {
            if on && now - self.mark_time < secs {
                self.stuck = self.stuck.saturating_sub(u8::from(self.out.is_none()));
            }
            self.mark = me.pos;
            self.mark_time = now;
            self.rungs.0 = self.rungs.0.min(me.pos.z);
            self.rungs.1 = self.rungs.1.max(me.pos.z);
        }
        now - self.mark_time > secs
    }

    /// Something is in the way that the mesh does not know.
    fn get_out(&mut self, me: &Me, a: &Around<'_>, dir: Vec2, dice: &mut Dice) {
        let now = a.round.now;
        self.stuck = self.stuck.saturating_add(1);
        self.mark = me.pos;
        self.mark_time = now;
        let hull = if me.ducked {
            Hull::Crouched
        } else {
            Hull::Standing
        };
        let free = |d: Vec2| {
            a.world
                .trace_hull(me.pos, me.pos + (d * 60.0).extend(0.0), hull)
                .fraction
        };
        let side = dir.perp();
        let (l, r) = (
            free((dir * 0.4 + side).normalize_or_zero()),
            free((dir * 0.4 - side).normalize_or_zero()),
        );
        let aside = match l > r + 0.1 || (l > r - 0.1 && dice.chance(0.5)) {
            true => side,
            false => -side,
        };
        self.out = Some(match self.stuck {
            0 | 1 => ((dir * 0.4 + aside).normalize_or_zero(), now + 0.3, false),
            2 => (dir, now + 0.45, true),
            3 => ((aside - dir * 0.6).normalize_or_zero(), now + 0.45, true),
            _ => {
                // The most open way, and from now on another one.
                let best = (0..12).map(|k| {
                    let d = Vec2::from_angle(
                        k as f32 * std::f32::consts::FRAC_PI_6 + dice.unit() * 0.4,
                    );
                    (free(d) + dice.unit() * 0.3, d)
                });
                let best = best
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .map_or(-dir, |b| b.1);
                (best, now + 0.6, self.stuck == 4)
            }
        });
        if self.stuck >= 3 {
            self.shun_next(now);
        }
    }

    /// The next piece of the way does not work: for a while another one.
    fn shun_next(&mut self, now: f32) {
        if let Some(w) = self.path.get(self.at) {
            let oldest =
                (0..self.shun.len()).min_by(|a, b| self.shun[*a].1.total_cmp(&self.shun[*b].1));
            self.shun[oldest.unwrap_or(0)] = (w.area_id, now + 12.0);
        }
        self.replan = 0.0;
    }

    /// Along the walls instead of against them, and over what is low.
    fn feel_ahead(&self, me: &Me, world: &dyn NavWorld, dir: &mut Vec2, step: &mut Step) {
        if *dir == Vec2::ZERO || !me.ground {
            return;
        }
        let duck = me.ducked || step.duck;
        let hull = if duck { Hull::Crouched } else { Hull::Standing };
        let from = if duck && !me.ducked {
            me.pos - Vec3::Z * 18.0
        } else {
            me.pos
        };
        let ahead = (*dir * 30.0).extend(0.0);
        // A door opens when one leans on it.
        let hit = world.trace_body(from + Vec3::Z, from + ahead + Vec3::Z, hull);
        if hit.fraction >= 1.0 || hit.start_solid || hit.plane_normal.z > 0.7 {
            return;
        }
        let over = |up: f32| {
            let from = from + Vec3::Z * up;
            let hit = world.trace_body(from, from + ahead, hull);
            hit.fraction >= 1.0 && !hit.start_solid
        };
        if over(18.0) {
            return;
        }
        // The middle of a ducked body above the floor.
        let small = |up: f32| {
            let from = me.feet() + Vec3::Z * up;
            let hit = world.trace_body(from, from + ahead, Hull::Crouched);
            hit.fraction >= 1.0 && !hit.start_solid
        };
        if !duck && (small(19.0) || small(36.0)) {
            // Under something the mesh does not know.
            step.duck = true;
            return;
        }
        let low = over(44.0) || [48.0, 62.0, 80.0].into_iter().any(small);
        let next = self.path.get(self.at);
        let up = next.map_or(0.0, |w| w.pos.z - me.feet().z);
        if low && (up > 8.0 || self.stuck > 1) {
            step.jump = true;
        }
        let normal = hit.plane_normal.truncate().normalize_or_zero();
        let along = *dir - normal * dir.dot(normal);
        if along.length() < 0.8 {
            // Rather against it: around the nearer end of it, if that is near.
            let free = |a: Vec3, b: Vec3| {
                let hit = world.trace_body(a, b, hull);
                hit.fraction >= 1.0 && !hit.start_solid
            };
            let from = from + Vec3::Z;
            let side = match normal.perp() {
                s if s.dot(*dir) < 0.0 => -s,
                s => s,
            };
            for far in [12.0, 24.0, 40.0, 60.0] {
                for side in [side, -side] {
                    let beside = from + (side * far + normal).extend(0.0);
                    if free(from, beside) && free(beside, beside + ahead) {
                        *dir = side;
                        return;
                    }
                }
            }
            if low {
                // A sill or a box with nothing beside it: over it, straight.
                step.jump = true;
                return;
            }
        }
        *dir = (along.normalize_or_zero() + normal * 0.25).normalize_or_zero();
    }

    /// Past teammates, not into them; and not two in one door.
    fn make_room(&mut self, me: &Me, a: &Around<'_>, dir: Vec2, dice: &mut Dice) -> Vec2 {
        let now = a.round.now;
        let (new, wait) = past_mates(&walker(me), dir, &walkers(a));
        if wait && narrow(a.world, me.pos, dir) {
            if self.waits == 0.0 {
                self.waits = now + 1.0 + dice.unit() * 0.5;
            }
            if now < self.waits {
                self.mark_time = now;
                return Vec2::ZERO;
            }
        } else if now > self.waits + 1.0 {
            self.waits = 0.0;
        }
        new
    }

    fn climb(&self, me: &Me, a: &Around<'_>, goal: Vec3) -> Option<Step> {
        let feet = me.feet();
        let planned = self.path.get(self.at).and_then(|w| match w.action {
            PathAction::LadderTraverse {
                ladder_idx,
                ascending,
                dir,
                ..
            } => {
                let ladder = a.mesh.ladder(ladder_idx)?;
                let exit = self.path.get(self.at + 1).map_or(goal, |n| n.pos);
                Some((ladder.top, ladder.bottom, ascending, dir, exit))
            }
            _ => None,
        });
        let (top, bottom, up, out, exit) = match (planned, me.ladder) {
            (Some((top, bottom, up, dir, exit)), _) => (top, bottom, up, dir.to_vec2(), exit),
            // On a ladder that is not on the way: towards the goal.
            (None, Some((lo, hi))) => {
                let mid = (lo + hi) * 0.5;
                let to = self.path.get(self.at).map_or(goal, |w| w.pos);
                let out = (me.pos - mid).truncate();
                let out = match out.x.abs() / (hi.x - lo.x) > out.y.abs() / (hi.y - lo.y) {
                    true => Vec2::X * out.x.signum(),
                    false => Vec2::Y * out.y.signum(),
                };
                // Only as high or as low as the way goes on.
                (
                    mid.with_z(hi.z.min(to.z.max(lo.z))),
                    mid.with_z(lo.z.max(to.z.min(hi.z))),
                    to.z > feet.z - 4.0,
                    out,
                    to,
                )
            }
            (None, None) => return None,
        };
        let on = me.ladder.is_some();
        let (up, exit) = if a.round.now < self.back {
            (!up, me.pos + (out * 90.0).extend(0.0))
        } else {
            (up, exit)
        };
        let mut step = Step {
            ladder: on,
            ..Step::default()
        };
        let yaw = |d: Vec2| d.to_angle().to_degrees().rem_euclid(360.0);
        let aside = (top.truncate() - me.pos.truncate()).dot(out.perp());
        let middle = out.perp() * (aside * 0.02).clamp(-0.3, 0.3);
        // Far from its middle: with a key to the side as well.
        let across = if aside.abs() > 6.0 {
            out.perp() * aside.signum() * 0.8
        } else {
            Vec2::ZERO
        };
        let ladder = Ladder { top, bottom, out };
        let mount = || {
            let go = to_ladder(a.world, &walker(me), feet.z, &ladder, up, &walkers(a));
            // Slowly over the edge; ducked one is slow enough.
            if me.ducked {
                go.normalize_or_zero()
            } else {
                go
            }
        };
        if up {
            // Well over the edge, or the edge stops the legs.
            if feet.z >= top.z + if on { 5.0 } else { -1.0 } {
                step.go = (exit - feet).truncate().normalize_or_zero();
                step.look = Some((yaw(step.go), 0.0));
                step.ladder = false;
            } else if on {
                step.look = Some((yaw(middle - out), -28.0));
                step.go = (across - out).normalize_or_zero();
            } else {
                step.go = mount();
                step.look = Some((yaw(-out), -12.0));
            }
        } else if feet.z > bottom.z + 12.0 {
            if on {
                // Down with the back to the wall: one sees where one gets to.
                step.go = (out + middle + across).normalize_or_zero();
                step.look = Some((yaw(out), 14.0));
            } else {
                step.go = mount();
                step.look = Some((yaw(out), 25.0));
            }
        } else {
            step.go = (exit - feet).truncate().normalize_or(out);
            step.ladder = on;
        }
        // The keys only work along the view on a ladder.
        if on
            && step.ladder
            && let Some((want, _)) = step.look
            && angle_diff(me.yaw, want).abs() > 35.0
        {
            step.go = Vec2::ZERO;
        }
        Some(step)
    }

    /// A place about `far` units on along the way, at the height of eyes.
    pub fn ahead(&self, me: &Me, far: f32) -> Option<Vec3> {
        let mut from = me.feet();
        let mut left = far;
        for w in self.path.iter().skip(self.at) {
            let len = from.distance(w.pos);
            if len >= left && len > 0.1 {
                return Some(from.lerp(w.pos, left / len) + Vec3::Z * super::map::EYES);
            }
            left -= len;
            from = w.pos;
        }
        self.path.last().map(|w| w.pos + Vec3::Z * super::map::EYES)
    }
}

/// The middle of the areas around, the nearest first, that one can get to in a straight line.
fn others_near(a: &Around<'_>, from: Vec3) -> Vec<Vec3> {
    let mine = a.mesh.get_nearest_nav_area(from, true);
    let mut near: Vec<(f32, Vec3)> = Vec::new();
    for (i, area) in a.mesh.areas().iter().enumerate() {
        let p = area.closest_point(from);
        let far = p.distance(from);
        if Some(i) == mine || far > 150.0 || (p.z - from.z).abs() > 50.0 {
            continue;
        }
        let eyes = Vec3::Z * 20.0;
        if a.world.trace_line(from + eyes, p + eyes).fraction >= 1.0 {
            let inside = p + (area.center() - p).clamp_length_max(8.0);
            near.push((far, inside + Vec3::Z * 4.0));
        }
    }
    near.sort_by(|x, y| x.0.total_cmp(&y.0));
    near.truncate(6);
    near.into_iter().map(|n| n.1).collect()
}

fn walker(me: &Me) -> Walker {
    Walker {
        id: me.id,
        pos: me.pos,
        vel: me.vel,
    }
}

fn walkers(a: &Around<'_>) -> Vec<Walker> {
    a.mates
        .iter()
        .map(|m| Walker {
            id: m.id,
            pos: m.pos,
            vel: m.vel,
        })
        .collect()
}

/// A place one step beside, in one of the four directions, for who has nowhere to go.
pub fn beside(mesh: &NavMesh, at: Vec3, dice: &mut Dice) -> Option<Vec3> {
    let area = mesh.get_nearest_nav_area(at, true)?;
    let all: Vec<usize> = NavDir::ALL
        .into_iter()
        .flat_map(|d| mesh.adjacent_indices(area, d).iter().copied())
        .collect();
    let pick = (dice.unit() * all.len() as f32) as usize;
    all.get(pick).map(|a| mesh.areas()[*a].center())
}

/// Yaw and pitch from the eyes to a place.
pub fn towards(me: &Me, to: Vec3) -> (f32, f32) {
    Smart::angles(me.eye, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::BotTeam;

    /// Seconds until the feet are said to get nowhere on a ladder, where `z` is the height then.
    fn hangs(z: impl Fn(f32) -> f32) -> Option<f32> {
        let mut legs = Legs::default();
        let mut me = Me {
            id: 0,
            team: BotTeam::Terrorist,
            pos: Vec3::ZERO,
            eye: Vec3::Z * 17.0,
            vel: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            punch: Vec3::ZERO,
            fov: 90.0,
            ground: false,
            ducked: false,
            ladder: Some((Vec3::ZERO, Vec3::Z * 300.0)),
            health: 100.0,
            armor: 0.0,
            helmet: false,
            money: 0,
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
        me.pos.z = z(0.0);
        (legs.mark, legs.rungs) = (me.pos, (me.pos.z, me.pos.z, 0.0));
        (0..300).map(|i| i as f32 * 0.03).find(|now| {
            me.pos.z = z(*now);
            legs.no_progress(&me, *now, 1.2)
        })
    }

    /// Up and down between the same rungs is no progress; one rung after the other is.
    #[test]
    fn who_only_swings_on_a_ladder_gets_nowhere() {
        let swings = |t: f32| 217.0 + 13.0 * (t * 4.0).sin();
        assert!(hangs(swings).is_some_and(|t| t < 4.0));
        assert_eq!(hangs(|t| 30.0 + 30.0 * t), None);
        assert_eq!(hangs(|t| 300.0 - 30.0 * t), None);
    }
}
