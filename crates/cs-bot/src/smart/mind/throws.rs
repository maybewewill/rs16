//! Grenades: which, where to, and the hand that throws them.

use super::*;

impl Mind {
    pub(super) fn throw_something(
        &mut self,
        me: &Me,
        a: &Around<'_>,
        team: &mut Team,
        scratch: &mut Scratch,
    ) {
        let now = a.round.now;
        let inv = &me.inv;
        if inv.he_count + inv.flash_count + inv.smoke_count == 0
            || !self.dice.chance(0.15 + 0.85 * a.skill.grenades)
            || !me.ground
            || me.ladder.is_some()
            || scratch.throws == 0
        {
            return;
        }
        let Some(here) = self.cell else { return };
        // Where they were a moment ago and are not in sight any more.
        let fresh = team.board.foes.iter().filter(|f| f.alive).filter_map(|f| {
            let c = f.contact(self.id)?;
            (now - c.time < 3.5).then_some((c.pos, c.cell))
        });
        let fresh = fresh.min_by(|x, y| x.0.distance(me.pos).total_cmp(&y.0.distance(me.pos)));
        let entering = matches!(self.job, Job::Attack { go: true, .. } | Job::Plant { .. })
            || (team.plan.phase == Phase::After && me.team == BotTeam::CounterTerrorist);
        let wish: Option<(W, Vec3, f32)> = if let Some((at, _)) =
            fresh.filter(|f| inv.he_count > 0 && (380.0..1250.0).contains(&f.0.distance(me.pos)))
        {
            Some((W::HeGrenade, at - Vec3::Z * 30.0, 130.0))
        } else if inv.smoke_count > 0 && (entering || matches!(self.job, Job::Defuse)) {
            self.line_to_close(here, a, team)
                .map(|p| (W::SmokeGrenade, p, 110.0))
        } else if inv.flash_count > 0 && (entering || fresh.is_some()) {
            // Around the next corner, where they look at us.
            let ahead = self
                .way
                .iter()
                .copied()
                .find(|c| !a.map.sees(here, *c) && a.map.secs(here, *c) < 3.0);
            let danger = ahead.map_or(0.0, |c| team.board.near(a.map, c, 1.5));
            ahead
                .filter(|_| danger > 0.35 || fresh.is_some())
                .map(|c| (W::Flashbang, a.map.place(c).floor + Vec3::Z * 60.0, 190.0))
        } else {
            None
        };
        let Some((kind, want, near)) = wish else {
            return;
        };
        // Not what somebody else just did, and nothing for ourselves.
        if team
            .thrown
            .iter()
            .any(|t| t.1 == kind && t.0.distance(want) < 350.0)
        {
            return;
        }
        scratch.throws -= 1;
        let Some(t) = throw::aim(a.world, kind, me.eye, want, near) else {
            return;
        };
        if !safe(&t, me, a) {
            return;
        }
        team.thrown.push((want, kind, now));
        let had = match kind {
            W::HeGrenade => inv.he_count,
            W::Flashbang => inv.flash_count,
            _ => inv.smoke_count,
        };
        self.throwing = Some(Throwing {
            throw: t,
            want: (want, near),
            from: me.eye,
            since: now,
            pin: None,
            had,
        });
    }

    /// Where a smoke grenade closes a line of sight on us: between the way we take and a place where
    /// somebody waits for us, nearer to them. When the bomb is being defused: on the bomb.
    pub(super) fn line_to_close(
        &mut self,
        here: Cell,
        a: &Around<'_>,
        team: &Team,
    ) -> Option<Vec3> {
        if matches!(self.job, Job::Defuse) {
            let bomb = a.round.planted?.pos?;
            let many = team.board.alive() > 0;
            return (many && a.map.place(here).floor.distance(bomb) > 250.0).then_some(bomb);
        }
        let goal = a.map.goals.get(usize::from(team.plan.goal))?;
        let route = match self.job {
            Job::Attack { route, .. } => goal.routes.get(usize::from(route)),
            _ => goal.routes.first(),
        }?;
        // The part of the way that is still to come.
        let ahead = &route.cells[route.gather..];
        let mut best: Option<(f32, Vec3)> = None;
        for p in &goal.posts {
            let open: Vec<Cell> = ahead
                .iter()
                .copied()
                .filter(|c| a.map.sees(p.cell, *c))
                .collect();
            let Some(first) = open.first() else { continue };
            let (from, to) = (a.map.place(p.cell).floor, a.map.place(*first).floor);
            let far = from.distance(to);
            if far < 420.0 {
                continue;
            }
            let score = p.score + far / 2500.0 + team.board.threat(p.cell) + self.dice.unit() * 0.3;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, from + (to - from) * (170.0 / far)));
            }
        }
        best.map(|b| b.1)
    }

    /// The hands while a grenade is thrown. `false`: it is over.
    pub(super) fn throw_on(&mut self, me: &Me, a: &Around<'_>, act: &mut Act, dt: f32) -> bool {
        let now = a.round.now;
        let Some(mut t) = self.throwing else {
            return false;
        };
        let left = match t.throw.kind {
            W::HeGrenade => me.inv.he_count,
            W::Flashbang => me.inv.flash_count,
            _ => me.inv.smoke_count,
        };
        if left < t.had {
            // It flies. Nobody looks into their own flash.
            if t.throw.kind == W::Flashbang {
                self.away = Some((t.throw.flight.end, now + t.throw.flight.secs + 0.1));
            }
            self.throwing = None;
            self.next_idea = now + 2.5;
            return false;
        }
        let late = now - t.since > 3.5;
        let surprised = self.target.is_some() && t.pin.is_none();
        let out = me.weapon() == t.throw.kind;
        let mut lost = me.eye.distance(t.from) > 70.0;
        if t.pin.is_none() && !(late || surprised) {
            if !(out && me.ready) {
                // The feet go on while the hands get it out.
                self.look_on(me, a, act, dt);
                (act.weapon, act.reload, act.fire2) = (Some(t.throw.kind), false, false);
                return true;
            }
            if me.eye.distance(t.from) > 14.0 {
                let new = throw::aim(a.world, t.throw.kind, me.eye, t.want.0, t.want.1);
                let new = new.filter(|n| safe(n, me, a));
                lost = new.is_none();
                t.throw = new.unwrap_or(t.throw);
                t.from = me.eye;
            }
        }
        if late || surprised || lost {
            self.throwing = None;
            self.next_idea = now + 1.5;
            return false;
        }
        act.weapon = Some(t.throw.kind);
        act.duck = false;
        act.jump = false;
        act.go = brake(me, 20.0);
        self.hand.turn(
            (t.throw.yaw, t.throw.pitch),
            (0.0, 0.0),
            Grip::Alert,
            1.0,
            &mut self.dice,
            dt,
        );
        let off = angle_diff(self.hand.yaw, t.throw.yaw).hypot(self.hand.pitch - t.throw.pitch);
        match t.pin {
            None if off < 6.0 => {
                t.pin = Some(now);
                act.fire = true;
            }
            // The pin is out; the hand opens when everything points right.
            Some(since) => {
                let still = me.vel.truncate().length() < 25.0;
                act.fire = !(now - since > 0.2 && (off < 1.6 && still || now - since > 1.0));
                if now - since > 1.9 {
                    // It did not go off the hand: once more.
                    t.pin = None;
                }
            }
            None => {}
        }
        self.throwing = Some(t);
        true
    }
}

/// Whether a throw hurts or blinds none of us.
fn safe(t: &Throw, me: &Me, a: &Around<'_>) -> bool {
    let end = t.flight.end + Vec3::Z * 8.0;
    let free = |p: Vec3| a.world.trace_line(end, p).fraction >= 1.0;
    let ours = || {
        a.mates
            .iter()
            .map(|m| (m.pos, m.yaw))
            .chain([(me.pos, me.yaw)])
    };
    match t.kind {
        W::HeGrenade => ours().all(|(p, _)| p.distance(end) > 390.0 || !free(p)),
        W::Flashbang => a.mates.iter().all(|m| {
            let (yaw, _) = Smart::angles(m.pos, end);
            angle_diff(m.yaw, yaw).abs() > 75.0 || m.pos.distance(end) > 1400.0 || !free(m.pos)
        }),
        _ => me.pos.distance(end) > 160.0,
    }
}
