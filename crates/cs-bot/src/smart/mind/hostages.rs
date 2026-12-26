//! Hostages: getting them, waiting for them, bringing them home.

use super::*;

impl Mind {
    /// With somebody who brings hostages home: ahead of them, so that nobody stands in their door,
    /// or behind the last one.
    pub(super) fn go_ahead(
        &mut self,
        me: &Me,
        leader: &Mate,
        a: &Around<'_>,
        team: &mut Team,
        scratch: &mut Scratch,
    ) {
        let there = a.map.at(a.mesh, leader.pos - Vec3::Z * 28.0);
        let (Some(here), Some(there)) = (self.cell, there) else {
            return self.wait_here(me, a);
        };
        let homes = a.map.goals.iter().filter(|g| g.kind == GoalKind::Rescue);
        let home = homes.min_by(|x, y| {
            let secs = |g: &Goal| a.map.secs(there, g.cell);
            secs(x).total_cmp(&secs(y))
        });
        let Some(home) = home else {
            return self.wait_here(me, a);
        };
        let far = leader.pos.distance(me.pos);
        let ahead = a.map.secs(here, home.cell) < a.map.secs(there, home.cell) + 0.3;
        let last = a
            .round
            .hostages
            .iter()
            .filter(|h| h.follows == Some(leader.id));
        let last = last.map(|h| h.pos.distance(me.pos)).fold(far, f32::min);
        let room = 60.0 * f32::from(self.id % 3);
        if if ahead {
            far > 420.0 + room
        } else {
            last < 170.0 + room
        } {
            return self.wait_here(me, a);
        }
        if !self.go_far(me, (home.cell, home.pos), None, a, team, scratch) {
            self.wait_here(me, a);
        }
    }

    pub(super) fn get_hostage(
        &mut self,
        me: &Me,
        goal: u8,
        a: &Around<'_>,
        team: &mut Team,
        scratch: &mut Scratch,
    ) {
        let now = a.round.now;
        let free = a.round.hostages.iter();
        let free = free.filter(|h| h.follows.is_none() && !team.left_behind(h.id, now));
        // Not to and fro between two that are as near.
        let far = |h: &crate::smart::Hostage| {
            let chosen = self.goal.is_some_and(|g| g.distance(h.pos) < 40.0);
            h.pos.distance(me.pos) - if chosen { 150.0 } else { 0.0 }
        };
        let near = free.min_by(|x, y| far(x).total_cmp(&far(y)));
        let Some(h) = near else {
            self.goal = None;
            return;
        };
        if h.pos.distance(me.pos) < 62.0 {
            self.goal = None;
            self.look = Some(h.pos + Vec3::Z * 36.0);
            self.look_until = now + 0.3;
            self.grip = Grip::Alert;
            return;
        }
        let cell = a
            .map
            .at(a.mesh, h.pos + Vec3::Z * 10.0)
            .unwrap_or(a.map.goals[usize::from(goal)].cell);
        if !self.go_far(me, (cell, h.pos), None, a, team, scratch) {
            team.lost.retain(|l| now < l.1);
            team.lost.push((h.id, now + 30.0));
            self.wait_here(me, a);
        }
    }

    /// Hostages are slower, and not every way is one for them: waits for the last one, goes back
    /// for it, and in the end takes another way. Whether that is what we do now.
    pub(super) fn wait_for_them(
        &mut self,
        me: &Me,
        a: &Around<'_>,
        team: &mut Team,
        scratch: &mut Scratch,
    ) -> bool {
        let now = a.round.now;
        let ours = a.round.hostages.iter();
        let ours = ours.filter(|h| h.follows == Some(self.id) && !team.left_behind(h.id, now));
        let last = ours.max_by(|x, y| x.pos.distance(me.pos).total_cmp(&y.pos.distance(me.pos)));
        let Some(h) = last else { return false };
        let far = h.pos.distance(me.pos);
        if far < 250.0 || (self.behind.0 == 0.0 && far < 330.0) {
            self.behind.0 = 0.0;
            return false;
        }
        if self.behind.0 == 0.0 || far < self.behind.1 - 30.0 || now < self.behind.0 {
            self.behind = (now, far, self.behind.2);
        }
        if now - self.behind.0 < 1.6 {
            self.goal = None;
            return true;
        }
        if now - self.behind.0 < 1.8 {
            self.behind.2 += 1;
            if self.behind.2 > 2 {
                // The others do not wait for it all round long; later somebody comes back for it.
                team.lost.retain(|l| now < l.1);
                team.lost.push((h.id, now + 45.0));
                self.behind = (0.0, 0.0, 0);
                return false;
            }
            if self.behind.2 == 2 {
                // Here they do not get through.
                let there = self.legs.never_over(h.pos + Vec3::Z * 8.0, me, a);
                let there = there.and_then(|p| a.map.at(a.mesh, p + Vec3::Z * 10.0));
                team.closed.extend(there.filter(|c| Some(*c) != self.cell));
                self.way_made = -100.0;
            }
        }
        let cell = a.map.at(a.mesh, h.pos + Vec3::Z * 10.0);
        cell.is_some_and(|c| self.go_far(me, (c, h.pos), None, a, team, scratch))
    }

    pub(super) fn touch_hostage(&mut self, me: &Me, a: &Around<'_>, act: &mut Act) {
        let Job::Rescue { .. } = self.job else { return };
        let now = a.round.now;
        let near = a.round.hostages.iter().filter(|h| h.follows.is_none());
        let near = near
            .filter(|h| h.pos.distance(me.pos) < 66.0)
            .min_by(|x, y| x.pos.distance(me.pos).total_cmp(&y.pos.distance(me.pos)));
        if let Some(h) = near {
            let (yaw, pitch) = towards(me, h.pos + Vec3::Z * 36.0);
            let off = angle_diff(self.hand.yaw, yaw).hypot(self.hand.pitch - pitch);
            act.go = Vec2::ZERO;
            if off < 18.0 && now - self.used > 0.6 {
                self.used = now;
                act.hold_use = true;
            }
        }
    }
}
