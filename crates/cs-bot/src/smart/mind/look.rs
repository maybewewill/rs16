//! Where the eyes go while nobody is in sight.

use super::*;

impl Mind {
    /// The corner from which the next enemy most likely comes, at the height of heads; and where
    /// nobody is expected, far along the way.
    pub(super) fn look_somewhere(&mut self, me: &Me, a: &Around<'_>, team: &Team) {
        let now = a.round.now;
        self.look_until = now + self.dice.between(0.35, 0.8);
        self.looked = now;
        let Some(here) = self.cell else {
            self.look = self.open_view(me, a, None);
            return;
        };
        let heading = self.goal.is_some().then(|| {
            let ahead = self.legs.ahead(me, 220.0).map(|p| (p - me.pos).truncate());
            ahead
                .filter(|d| d.length() > 20.0)
                .unwrap_or(me.vel.truncate())
                .normalize_or_zero()
        });
        let heading = heading.filter(|h| *h != Vec2::ZERO);
        let watch = match self.job {
            Job::Hold { watch, .. } if heading.is_none() => watch,
            _ => None,
        };
        let told = team.board.foes.iter().filter(|f| f.alive).any(|f| {
            f.contact(self.id)
                .is_some_and(|c| now - c.time < 6.0 && a.map.secs(here, c.cell) < 5.0)
        });
        let mut found: Vec<(f32, Cell, Cell)> = Vec::new();
        for v in a.map.seen_from(here) {
            let place = a.map.place(v);
            let to = place.eyes() - me.eye;
            let far = to.length();
            if !(150.0..3400.0).contains(&far) {
                continue;
            }
            let facing = heading.map_or(1.0, |h| match h.dot(to.truncate()) / far {
                c if c > 0.8 => 1.0,
                c if c > 0.3 => 0.65,
                c if c > -0.1 => 0.2,
                // Back only when somebody is known to be there.
                _ if told => 0.09,
                _ => 0.0,
            });
            let hidden = a.map.links(v).iter().filter(|(h, _)| !a.map.sees(here, *h));
            for (h, _) in hidden {
                let unseen = (team.board.unseen(*h, now) / 12.0).clamp(0.0, 1.0);
                let danger = team.board.threat(*h) + unseen * 0.03;
                let mut s = danger / (320.0 + far) * facing;
                if watch.is_some_and(|w| w == v || a.map.secs(w, v) < 0.5) {
                    s = s * 2.2 + 0.00006;
                }
                if self.look.is_some_and(|l| l.distance(place.eyes()) < 140.0) {
                    s *= 1.5;
                }
                found.push((s, v, *h));
            }
        }
        found.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
        let best = found.first().map_or(0.0, |f| f.0);
        // A quiet walk: the eyes go where the feet go, and to the sides now and then.
        let enough = if heading.is_some() { 0.00012 } else { 0.000015 };
        if best > enough || (best > 0.0 && self.dice.chance(0.25 + 0.3 * a.skill.senses)) {
            for (_, v, h) in found.iter().take(3) {
                if let Some(p) = self.edge(me, *v, *h, a) {
                    self.look = Some(p);
                    self.grip = if told || best > 0.0008 || self.enters(a) {
                        Grip::Alert
                    } else {
                        Grip::Calm
                    };
                    return;
                }
            }
        }
        self.grip = Grip::Calm;
        self.look = self.open_view(me, a, heading);
    }

    /// On the last seconds of the way to a goal: somebody waits there, that is sure.
    pub(super) fn enters(&self, a: &Around<'_>) -> bool {
        let (Job::Attack { goal, go: true, .. } | Job::Rescue { goal } | Job::Plant { goal, .. }) =
            self.job
        else {
            return false;
        };
        let goal = a.map.goals.get(usize::from(goal));
        goal.zip(self.cell)
            .is_some_and(|(g, here)| a.map.secs(here, g.cell) < 6.0)
    }

    /// How far one sees towards `to` in a moment, on the level and as the eyes go, up to 900.
    pub(super) fn clear(&self, me: &Me, to: Vec3, a: &Around<'_>) -> f32 {
        let dir = to - me.eye;
        let level = dir.with_z(0.0).normalize_or_zero();
        // The eyes need a moment to get there, the feet go on.
        let turn = angle_diff(towards(me, to).0, self.hand.yaw).abs();
        let soon = me.eye + me.vel.with_z(0.0) * (0.12 + turn / 300.0).min(0.45);
        let eye = match a.world.trace_line(me.eye, soon).fraction >= 1.0 {
            true => soon,
            false => me.eye,
        };
        let far = |d: Vec3| a.world.trace_line(eye, eye + d * 900.0).fraction * 900.0;
        far(level).min(far(dir.normalize_or_zero()))
    }

    /// A little beside what we look at, when that is right in front of the nose and one sees more
    /// there: nobody walks with a wall in the face.
    pub(super) fn widen(&self, me: &Me, a: &Around<'_>) -> Option<Vec3> {
        const ENOUGH: f32 = 280.0;
        let look = self.look?;
        if self.goal.is_none() || self.target.is_some() || me.ladder.is_some() {
            return None;
        }
        // From here, and from where we are in a moment.
        let far = |to: Vec3| {
            let dir = (to - me.eye).with_z(0.0).normalize_or_zero();
            let now = a.world.trace_line(me.eye, me.eye + dir * 400.0).fraction * 400.0;
            now.min(self.clear(me, to, a))
        };
        let mut best = (far(look), None);
        if best.0 >= ENOUGH {
            return None;
        }
        let (off, up) = ((look - me.eye).truncate().normalize_or_zero(), -12.0);
        // Rather to the side the way goes on.
        let ahead = self.legs.ahead(me, 160.0).unwrap_or(look);
        let side = off.perp_dot((ahead - me.eye).truncate());
        let side = if side < 0.0 { -1.0 } else { 1.0 };
        for k in 1..=7_i8 {
            for side in [side, -side] {
                let dir = Vec2::from_angle(side * f32::from(k) * 0.175).rotate(off);
                let to = me.eye + (dir * 900.0).extend(up);
                let far = far(to);
                if far > best.0 + 40.0 {
                    best = (far, Some(to));
                }
            }
            if best.0 >= ENOUGH {
                break;
            }
        }
        best.1
    }

    /// Whether the eyes rest on something near or behind, because one walked up to it or past it.
    pub(super) fn at_a_wall(&self, me: &Me, a: &Around<'_>) -> bool {
        let Some(look) = self.look else { return false };
        if self.goal.is_none() || a.round.now < self.looked + 0.15 {
            return false;
        }
        let go = me.vel.truncate();
        let past = go.length() > 100.0
            && go
                .normalize()
                .dot((look - me.eye).truncate().normalize_or_zero())
                < 0.2;
        let calm = self.grip == Grip::Calm;
        calm && past || self.clear(me, look, a) < if calm { 320.0 } else { 200.0 }
    }

    /// The edge of what can be seen between a place in sight and a hidden one beside it.
    pub(super) fn edge(&self, me: &Me, v: Cell, h: Cell, a: &Around<'_>) -> Option<Vec3> {
        let (mut seen, mut hidden) = (a.map.place(v).eyes(), a.map.place(h).eyes());
        let free = |p: Vec3| a.world.trace_line(me.eye, p).fraction >= 1.0;
        if !free(seen) {
            return None;
        }
        for _ in 0..3 {
            let mid = (seen + hidden) * 0.5;
            if free(mid) { seen = mid } else { hidden = mid }
        }
        // Not the wall beside it: who looks there sees nobody come.
        let room = if self.goal.is_some() { 340.0 } else { 200.0 };
        (seen.distance(me.eye) > 140.0 && self.clear(me, seen, a) > room).then_some(seen)
    }

    /// A direction with a long view: along the way if there is one.
    pub(super) fn open_view(
        &mut self,
        me: &Me,
        a: &Around<'_>,
        heading: Option<Vec2>,
    ) -> Option<Vec3> {
        if let Some(heading) = heading {
            for far in [700.0, 520.0, 380.0, 260.0] {
                if let Some(p) = self.legs.ahead(me, far)
                    && p.distance(me.eye) > 200.0
                    && self.clear(me, p, a) > 340.0
                {
                    return Some(p);
                }
            }
            // The way turns right here: past the corner, where most can be seen.
            let mut best = (0.0, heading);
            for k in -5..=5_i8 {
                let dir = Vec2::from_angle(f32::from(k) * 0.28).rotate(heading);
                let far = self.clear(me, me.eye + dir.extend(0.0), a);
                let score = far.min(700.0) * (0.45 + dir.dot(heading).max(0.0));
                if score > best.0 {
                    best = (score, dir);
                }
            }
            return Some(me.eye + (best.1 * 900.0).extend(-12.0));
        }
        // The most open of the directions.
        let place = self.cell.map(|c| a.map.place(c));
        let mut best: Option<(f32, Vec2)> = None;
        for k in 0..DIRS {
            let dir = Vec2::from_angle(k as f32 * std::f32::consts::TAU / DIRS as f32);
            let far = place.map_or_else(
                || self.clear(me, me.eye + dir.extend(0.0), a),
                |p| f32::from(p.far[k]),
            );
            let far = far.min(1600.0);
            let score = far * (0.6 + 0.8 * self.dice.unit());
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, dir));
            }
        }
        let dir = best?.1;
        self.look_until = a.round.now + self.dice.between(1.2, 3.5);
        Some(me.eye + (dir * 900.0).extend(-18.0))
    }
}
