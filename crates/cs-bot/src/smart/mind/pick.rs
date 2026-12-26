//! Weapons on the floor: a better one that somebody saw is fetched. On maps without a shop this is
//! how everybody gets one.

use super::super::{Lying, money};
use super::*;

/// A weapon that was seen and is wanted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Gun {
    lies: Lying,
    until: f32,
}

/// Seconds between two looks at what lies around.
const LOOK: f32 = 0.5;
/// How much better a weapon has to be: nobody goes to and fro between two of a kind.
const BETTER: i32 = 15;

impl Mind {
    /// Goes for a better weapon; `false` when there is none, or something more urgent.
    pub(super) fn get_gun(
        &mut self,
        me: &Me,
        here: Cell,
        a: &Around<'_>,
        team: &Team,
        scratch: &mut Scratch,
    ) -> bool {
        let now = a.round.now;
        let urgent = matches!(
            self.job,
            Job::Defuse | Job::Plant { .. } | Job::Lead { .. } | Job::Fetch(_)
        );
        if urgent || me.vip || me.inv.has_shield || me.top < 30.0 {
            self.gun = None;
            return false;
        }
        if now >= self.gun_look {
            self.gun_look = now + LOOK * (0.8 + 0.4 * self.dice.unit());
            self.look_for_guns(me, here, a);
        }
        let Some(gun) = self.gun else { return false };
        let at = gun.lies.pos;
        let off = at - me.feet();
        let gone = || !a.lying.contains(&gun.lies);
        let sees = off.length() < 250.0 && sight::free(a.world, me.eye, at + UP, a.smokes);
        let cell = a.map.at(a.mesh, at + UP).unwrap_or(here);
        if now > gun.until || (sees && gone()) {
            self.gun = None;
            if now > gun.until {
                // Something keeps us from it: not again at once.
                self.gun_look = now + 40.0;
            }
            return false;
        }
        if off.truncate().length() < 70.0 && off.z.abs() < 40.0 {
            // Two hands, one rifle.
            self.drop = me.inv.primary;
            self.goal = Some(at);
        }
        let goes = self.go_far(me, (cell, at), None, a, team, scratch);
        if !goes {
            self.gun = None;
            self.gun_look = now + 6.0;
        }
        goes
    }

    /// The best of what is in sight and not too far for what it is worth.
    fn look_for_guns(&mut self, me: &Me, here: Cell, a: &Around<'_>) {
        let now = a.round.now;
        let empty = me.inv.primary_clip + me.inv.primary_reserve == 0;
        let has = me.inv.primary.filter(|_| !empty);
        let mine = has.map_or(0, money::worth);
        let patience = if has.is_some() { 2.5 } else { 9.0 };
        let mut good: Vec<(f32, f32, Lying)> = Vec::new();
        for l in a.lying {
            let worth = money::worth(l.weapon);
            let far = l.pos.distance(me.pos);
            if l.weapon.is_pistol() || worth < mine + BETTER || far > 1500.0 {
                continue;
            }
            // Who has none and is nearer gets it.
            let theirs = |m: &Mate| m.primary.is_none() && m.pos.distance(l.pos) < far;
            if a.mates.iter().any(theirs) {
                continue;
            }
            let Some(cell) = a.map.at(a.mesh, l.pos + UP) else {
                continue;
            };
            let secs = a.map.secs(here, cell);
            let shut = self
                .nope
                .iter()
                .any(|(c, until)| *c == cell && now < *until);
            if secs < patience && !shut {
                good.push(((worth - mine) as f32 - secs * 7.0, secs, *l));
            }
        }
        good.sort_by(|x, y| y.0.total_cmp(&x.0));
        let seen = |l: &Lying| {
            let known = self.gun.is_some_and(|g| g.lies == *l);
            let near = l.pos.distance(me.pos) < 120.0;
            (known || near || sight::on_screen(me, l.pos).is_some())
                && (known || sight::free(a.world, me.eye, l.pos + UP, a.smokes))
        };
        // Each look costs a trace.
        if let Some((_, secs, lies)) = good.into_iter().take(4).find(|g| seen(&g.2)) {
            let same = self.gun.filter(|g| g.lies == lies);
            self.gun = same.or(Some(Gun {
                lies,
                until: now + secs * 1.6 + 3.0,
            }));
        }
    }
}

/// From the floor to where a thing on it can be seen.
const UP: Vec3 = Vec3::new(0.0, 0.0, 6.0);
