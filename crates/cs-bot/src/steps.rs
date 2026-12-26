//! Walking among others: past teammates, and onto ladders one after the other. Both brains use it.

use cs_pm::collision::Hull;
use glam::{Vec2, Vec3};

use crate::nav_gen::NavWorld;

/// A player on the move.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Walker {
    pub id: u8,
    /// The middle of the body, 36 above the floor when it stands.
    pub pos: Vec3,
    pub vel: Vec3,
}

impl Walker {
    /// Whether this one goes first where only one fits: who is on the way already, then the lower
    /// number.
    pub fn before(&self, other: &Walker) -> bool {
        let (mine, theirs) = (self.vel.truncate().length(), other.vel.truncate().length());
        if (mine - theirs).abs() > 60.0 {
            mine > theirs
        } else {
            self.id < other.id
        }
    }
}

/// A ladder: its middle at both ends, and the side one climbs on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ladder {
    pub top: Vec3,
    pub bottom: Vec3,
    pub out: Vec2,
}

/// Where to walk to get onto a ladder, from below or (over the edge) from above. The length is the
/// part of the speed; zero while somebody else is on it.
pub fn to_ladder(
    world: &dyn NavWorld,
    me: &Walker,
    feet: f32,
    ladder: &Ladder,
    up: bool,
    mates: &[Walker],
) -> Vec2 {
    if let Some(go) = wait_for(me, ladder, up, mates) {
        return go;
    }
    let out = ladder.out;
    let end = if up { ladder.bottom } else { ladder.top };
    let off = me.pos.truncate() - end.truncate();
    let (aside, before) = (off.dot(out.perp()), off.dot(out));
    if up {
        if before < -8.0 && aside.abs() < 44.0 {
            // Behind it: around the side that is free.
            let side = out.perp() * if aside < 0.0 { -1.0 } else { 1.0 };
            let blocked = |d: Vec2| {
                let to = me.pos + (d * 60.0).extend(0.0);
                world.trace_hull(me.pos, to, Hull::Standing).fraction < 0.9
            };
            return if blocked(side) && !blocked(-side) {
                -side
            } else {
                side
            };
        }
        let to = out * 14.0 - off;
        // In front of its middle before the first rung: the hole above may be one body wide.
        return if to.length() > 26.0 {
            to.normalize_or_zero()
        } else if aside.abs() > 7.0 {
            to.normalize_or_zero() * 0.5
        } else {
            -out
        };
    }
    if feet < ladder.top.z - 40.0 {
        // Below the upper end, and not on it: just towards it.
        return (out * 14.0 - off).normalize_or(-out);
    }
    // From the side one climbs on: up to it, and over the edge in front of it.
    let inward = before > 24.0 || (before > 15.0 && me.vel.truncate().dot(out) <= 0.0);
    if inward {
        let to = out * 14.0 - off;
        let slow = if to.length() > 60.0 { 1.0 } else { 0.5 };
        return to.normalize_or(-out) * slow;
    }
    // In front of the ladder first, then over the edge, slowly: until a whole body is over it.
    if aside.abs() > 12.0 && before < 14.0 {
        let go = (-out.perp() * aside - out * (before + 24.0)).normalize_or(out);
        let free = |d: Vec2| {
            let to = me.pos + (d * 20.0).extend(0.0);
            world.trace_hull(me.pos, to, Hull::Standing).fraction >= 0.9
        };
        // Something stands behind the ladder: around to the side one climbs on.
        return if !free(go) && free(out) { out } else { go };
    }
    (out * 30.0 - out.perp() * aside).normalize_or(out) * 0.5
}

/// Who has to wait for others on a ladder: stands still (zero), or makes room for them.
fn wait_for(me: &Walker, ladder: &Ladder, up: bool, mates: &[Walker]) -> Option<Vec2> {
    let far = |p: Vec3| p.truncate().distance(ladder.top.truncate());
    if far(me.pos) > 130.0 {
        return None;
    }
    let busy = mates.iter().any(|m| {
        if far(m.pos) > 42.0 || m.pos.z < ladder.bottom.z || m.pos.z > ladder.top.z + 24.0 {
            return false;
        }
        let same = if up { m.vel.z > 20.0 } else { m.vel.z < -20.0 };
        let room = if up {
            m.pos.z - me.pos.z
        } else {
            me.pos.z - m.pos.z
        };
        // On the floor below it: one of us first.
        let starts = m.pos.z < ladder.bottom.z + 60.0 && m.vel.z.abs() < 20.0;
        !(same && room > 90.0) && (!starts || m.before(me))
    });
    if !busy {
        return None;
    }
    let away = (me.pos - ladder.top).truncate();
    Some(if away.length() < 75.0 {
        away.normalize_or(ladder.out)
    } else {
        Vec2::ZERO
    })
}

/// The way `dir` past teammates, not into them, and whether one of them goes first where only one
/// fits.
pub fn past_mates(me: &Walker, dir: Vec2, mates: &[Walker]) -> (Vec2, bool) {
    let mut new = dir;
    let mut wait = false;
    for mate in mates {
        let to = (mate.pos - me.pos).truncate();
        let far = to.length();
        if far > 95.0 || (mate.pos.z - me.pos.z).abs() > 60.0 || far < 0.1 {
            continue;
        }
        if far < 48.0 {
            new -= to / far * (1.0 - far / 48.0) * 1.1;
        }
        if to.dot(dir) / far > 0.6 {
            // Everybody passes on the right.
            let meets = mate.vel.truncate().dot(dir) < 20.0;
            new += Vec2::new(dir.y, -dir.x) * (1.0 - far / 95.0) * if meets { 0.9 } else { 0.25 };
            wait |= mate.before(me);
        }
    }
    (new.clamp_length_max(1.0).normalize_or_zero(), wait)
}

/// Whether two do not fit beside each other right ahead.
pub fn narrow(world: &dyn NavWorld, pos: Vec3, dir: Vec2) -> bool {
    let at = pos + (dir * 50.0).extend(0.0);
    let side = (dir.perp() * 40.0).extend(0.0);
    world.trace_line(at, at + side).fraction + world.trace_line(at, at - side).fraction < 1.5
}
