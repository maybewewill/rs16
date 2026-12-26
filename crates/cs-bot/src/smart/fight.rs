//! The weapons: how fast one may move with each, where to aim, how many shots at a time.

use glam::Vec3;

use super::skill::{Dice, Skill, clumsy, lerp};
use super::{Mate, Me};
use crate::combat::CombatInventory;
use crate::profile::{BotWeapon as W, WeaponCategory};

/// How a weapon is used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gun {
    /// It shoots straight up to this speed.
    pub still: f32,
    pub auto: bool,
    /// Worth aiming at the head.
    pub head: bool,
    /// Further than this it hardly hurts.
    pub reach: f32,
}

pub fn gun(w: W) -> Gun {
    let (still, auto, head, reach) = match w {
        W::Awp => (8.0, false, false, 8000.0),
        W::Scout => (150.0, false, true, 8000.0),
        W::Sg550 | W::G3sg1 => (8.0, false, true, 8000.0),
        W::Deagle => (30.0, false, true, 2600.0),
        W::Glock18 | W::Usp | W::P228 | W::FiveSeven | W::Elite => (60.0, false, true, 1700.0),
        W::P90 => (160.0, true, true, 1600.0),
        W::M3 | W::Xm1014 => (250.0, false, false, 750.0),
        W::Knife => (250.0, true, false, 70.0),
        _ if w.category() == WeaponCategory::Smg => (250.0, true, true, 1500.0),
        _ => (130.0, true, true, 4000.0),
    };
    Gun {
        still,
        auto,
        head,
        reach,
    }
}

/// Shots at a time and the pause after them, at a distance. A bad player holds the button longer
/// than is good.
pub fn burst(w: W, far: f32, skill: &Skill, dice: &mut Dice) -> (u8, f32) {
    let close = lerp(0.6, 1.0, skill.aim);
    let far = far * close;
    // And needs longer to find the enemy again.
    let slow = lerp(1.0, 3.0, clumsy(skill.aim));
    let wait = |a: f32, b: f32, dice: &mut Dice| dice.between(a, b) * slow;
    match w {
        W::Awp | W::Scout => (1, 0.1),
        W::Deagle => match far {
            f if f < 350.0 => (1, wait(0.02, 0.12, dice)),
            f if f < 900.0 => (1, wait(0.15, 0.3, dice)),
            _ => (1, wait(0.35, 0.55, dice)),
        },
        _ if w.is_pistol() => match far {
            f if f < 400.0 => (1, wait(0.0, 0.05, dice)),
            f if f < 900.0 => (1, wait(0.06, 0.16, dice)),
            _ => (1, wait(0.2, 0.35, dice)),
        },
        W::Sg550 | W::G3sg1 => (1, wait(0.12, 0.3, dice)),
        W::M3 | W::Xm1014 => (1, 0.0),
        _ => {
            let smg = w.category() == WeaponCategory::Smg;
            let far = if smg { far * 0.75 } else { far };
            match far {
                f if f < 380.0 => (30, 0.05),
                f if f < 750.0 => (5 + (dice.unit() * 4.0) as u8, wait(0.16, 0.3, dice)),
                f if f < 1300.0 => (3 + (dice.unit() * 2.0) as u8, wait(0.25, 0.4, dice)),
                _ => (1 + (dice.unit() * 2.0) as u8, wait(0.32, 0.5, dice)),
            }
        }
    }
}

/// The best weapon in the bag at this distance; `now` is out already and gets a bonus, because
/// drawing another takes time.
pub fn draw(inv: &CombatInventory, far: f32, ok: impl Fn(W) -> bool) -> W {
    let value = |w: W, clip: u16, reserve: u16| -> f32 {
        if !ok(w) || (clip == 0 && reserve == 0) {
            return -1.0;
        }
        let gun = gun(w);
        let mut v = if w.is_primary() { 10.0 } else { 6.0 };
        if far > gun.reach {
            v *= 0.4;
        }
        if matches!(w, W::Awp | W::Scout) && far < 220.0 {
            v *= 0.55;
        }
        if clip == 0 {
            // It would have to be loaded first: only far away.
            v *= if far > 900.0 { 0.65 } else { 0.2 };
        }
        if inv.active_weapon == Some(w) {
            v * 1.15
        } else {
            v
        }
    };
    let mut best = (0.0, W::Knife);
    if let Some(w) = inv.primary {
        let v = value(w, inv.primary_clip, inv.primary_reserve);
        best = if v > best.0 { (v, w) } else { best };
    }
    if let Some(w) = inv.secondary {
        let v = value(w, inv.secondary_clip, inv.secondary_reserve);
        best = if v > best.0 { (v, w) } else { best };
    }
    best.1
}

/// Shots in the weapon and how many fit in, and what is left in the bag.
pub fn clip(inv: &CombatInventory, w: W) -> (u16, u16, u16) {
    if inv.primary == Some(w) {
        (inv.primary_clip, w.max_clip(), inv.primary_reserve)
    } else if inv.secondary == Some(w) {
        (inv.secondary_clip, w.max_clip(), inv.secondary_reserve)
    } else {
        (0, 0, 0)
    }
}

/// Whether to load now that nobody is near. `calm`: seconds without a sign of an enemy.
pub fn load(inv: &CombatInventory, w: W, calm: f32) -> bool {
    let (clip, most, reserve) = clip(inv, w);
    if most == 0 || reserve == 0 || clip >= most {
        return false;
    }
    let full = f32::from(clip) / f32::from(most);
    clip == 0
        || (full < 0.35 && calm > 1.0)
        || (full < 0.7 && calm > 3.0)
        || (full < 0.95 && calm > 8.0)
}

/// Whether a teammate stands in the line of fire.
pub fn mate_in_line(me: &Me, spot: Vec3, mates: &[Mate]) -> bool {
    let to = spot - me.eye;
    let far = to.length();
    let dir = to / far.max(1.0);
    mates.iter().any(|m| {
        let off = m.pos + Vec3::Z * 8.0 - me.eye;
        let along = off.dot(dir);
        along > 0.0 && along < far - 20.0 && {
            let beside = off - dir * along;
            beside.truncate().length() < 22.0 && beside.z.abs() < 40.0
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_weapon_for_the_distance() {
        let mut inv = CombatInventory {
            primary: Some(W::M3),
            primary_clip: 8,
            primary_reserve: 32,
            active_weapon: Some(W::M3),
            ..Default::default()
        };
        assert_eq!(draw(&inv, 300.0, |_| true), W::M3);
        assert_eq!(draw(&inv, 1500.0, |_| true), W::Usp);
        assert_eq!(draw(&inv, 300.0, |w| w.is_pistol()), W::Usp);
        inv.primary = Some(W::Ak47);
        inv.active_weapon = Some(W::Ak47);
        inv.primary_clip = 0;
        assert_eq!(draw(&inv, 300.0, |_| true), W::Usp, "no time to load");
        inv.secondary_clip = 0;
        inv.secondary_reserve = 0;
        inv.primary_reserve = 0;
        assert_eq!(draw(&inv, 300.0, |_| true), W::Knife);
    }

    #[test]
    fn long_shots_are_few_at_a_time() {
        let skill = Skill::level(4);
        for seed in 0..50 {
            let mut dice = Dice(seed);
            assert!(burst(W::Ak47, 200.0, &skill, &mut dice).0 > 10);
            assert!(burst(W::Ak47, 1000.0, &skill, &mut dice).0 <= 5);
            assert!(burst(W::M4a1, 2000.0, &skill, &mut dice).0 <= 3);
        }
    }
}
