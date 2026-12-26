//! How good a bot is, and its dice.

use crate::profile::mix64;

/// How good a player is at the parts of the game, each from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skill {
    pub aim: f32,
    pub reaction: f32,
    pub senses: f32,
    pub teamwork: f32,
    pub grenades: f32,
    pub tactics: f32,
    /// How gladly it fights.
    pub aggression: f32,
}

impl Default for Skill {
    fn default() -> Self {
        Self::level(1)
    }
}

impl Skill {
    /// The part of the reach of a sound that these ears have: never more than those of a person.
    pub fn ears(&self) -> f32 {
        0.55 + 0.45 * self.senses.clamp(0.0, 1.0)
    }

    /// Whether somebody does not listen to the others in a round; `n` stands for both. A few of
    /// them, and fewer in a good team.
    pub fn plays_alone(&self, n: u64) -> bool {
        Dice(n).chance(lerp(0.3, 0.1, self.teamwork))
    }

    /// The levels of `bot_difficulty`: easy, normal, hard, expert, elite. The best ones differ in
    /// what they know and do together, less in how they shoot. The hands are measured: somebody who
    /// comes into sight 800 units away is dead after about 2, 1.4, 1.3 and 0.7 seconds, the first
    /// three like with the classic brain.
    pub fn level(level: i32) -> Self {
        let (aim, reaction, head) = match level {
            i32::MIN..=0 => (0.25, 0.55, 0.05),
            1 => (0.32, 0.74, 0.35),
            2 => (0.36, 0.8, 0.65),
            3 => (0.83, 0.83, 0.85),
            _ => (0.92, 0.92, 1.0),
        };
        Self {
            aim,
            reaction,
            senses: head,
            teamwork: head,
            grenades: head,
            tactics: head,
            aggression: 0.5,
        }
    }

    /// Seconds from noticing an enemy to the first shot; no person is faster than 0.15, and who
    /// seldom plays has to look twice.
    pub fn reaction_secs(&self, dice: &mut Dice) -> f32 {
        let slow = 1.0 - self.reaction.clamp(0.0, 1.0);
        let least = 0.17 + 1.6 * slow.powf(1.5) + 0.5 * slow.powi(6);
        (least + dice.unit() * lerp(0.06, 0.5, slow)).max(0.15)
    }

    /// Seconds until a teammate knows what this one has seen.
    pub fn telling_secs(&self) -> f32 {
        lerp(3.0, 0.7, self.teamwork)
    }
}

/// How bad the hand of somebody with this aim is: 0 for the best, and much more at the lower end.
pub fn clumsy(aim: f32) -> f32 {
    (1.0 - aim.clamp(0.0, 1.0)).powi(2)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// Chance that comes out the same again from the same seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dice(pub u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix64(self.0)
    }

    /// From 0 to 1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    /// Around 0, mostly within 1.
    pub fn bell(&mut self) -> f32 {
        (self.unit() + self.unit() + self.unit() - 1.5) * 1.4
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }

    /// One of `weights`, by weight.
    pub fn pick(&mut self, weights: &[f32]) -> Option<usize> {
        let all: f32 = weights.iter().map(|w| w.max(0.0)).sum();
        if all <= 0.0 {
            return None;
        }
        let mut at = self.unit() * all;
        for (i, w) in weights.iter().enumerate() {
            at -= w.max(0.0);
            if at < 0.0 {
                return Some(i);
            }
        }
        weights.iter().rposition(|w| *w > 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_reacts_faster_than_a_person() {
        let mut dice = Dice(1);
        for level in 0..=4 {
            let mut skill = Skill::level(level);
            for _ in 0..500 {
                assert!(skill.reaction_secs(&mut dice) >= 0.15);
                skill.reaction = 1.0;
            }
        }
    }

    #[test]
    fn dice_are_fair_and_repeat() {
        let (mut a, mut b) = (Dice(7), Dice(7));
        let all: Vec<f32> = (0..4000).map(|_| a.unit()).collect();
        assert!(all.iter().all(|x| (0.0..1.0).contains(x)));
        assert!((all.iter().sum::<f32>() / 4000.0 - 0.5).abs() < 0.03);
        assert!(all.iter().all(|x| *x == b.unit()));
        assert_eq!(a.pick(&[0.0, 0.0]), None);
        assert_eq!(a.pick(&[0.0, 2.0, -1.0]), Some(1));
    }
}
