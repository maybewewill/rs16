//! The hand on the mouse: it speeds up, slows down, goes a little too far and corrects itself.

use super::skill::{Dice, clumsy, lerp};
use crate::combat::angle_diff;

/// What the hand is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    /// Looking around.
    Calm,
    /// To a place where somebody will be in a moment.
    Alert,
    /// Aiming at somebody.
    Aim,
}

#[derive(Debug, Clone, Default)]
pub struct Hand {
    pub yaw: f32,
    pub pitch: f32,
    vel: [f32; 2],
    /// The hand is never quite still.
    drift: [f32; 2],
    /// How much too far or short the present movement goes.
    slip: [f32; 2],
    goal: (f32, f32),
}

impl Hand {
    pub fn set(&mut self, yaw: f32, pitch: f32) {
        *self = Self {
            yaw,
            pitch,
            goal: (yaw, pitch),
            ..Self::default()
        };
    }

    /// Degrees per second.
    pub fn speed(&self) -> f32 {
        self.vel[0].hypot(self.vel[1])
    }

    /// Moves towards `goal`, which itself moves with `follow` degrees per second. `aim` is the skill
    /// from 0 to 1.
    pub fn turn(
        &mut self,
        goal: (f32, f32),
        follow: (f32, f32),
        grip: Grip,
        aim: f32,
        dice: &mut Dice,
        dt: f32,
    ) {
        let (pull, top) = match grip {
            Grip::Calm => {
                // A long way to turn goes faster, as everybody does it.
                let off = angle_diff(self.yaw, goal.0).hypot(goal.1 - self.pitch);
                let long = ((off - 25.0) / 50.0).clamp(0.0, 1.0);
                (lerp(6.5, 9.0, long), lerp(260.0, 440.0, long))
            }
            Grip::Alert => (lerp(6.0, 9.5, aim), lerp(260.0, 420.0, aim)),
            Grip::Aim => (lerp(6.0, 17.0, aim), lerp(280.0, 660.0, aim)),
        };
        let push = top * lerp(9.0, 16.0, aim);
        // A new movement has a new mistake.
        let jump = angle_diff(self.goal.0, goal.0).hypot(goal.1 - self.goal.1);
        if jump > 6.0 {
            let far = angle_diff(self.yaw, goal.0).hypot(goal.1 - self.pitch);
            let slip = far * lerp(0.13, 0.045, aim);
            self.slip = [dice.bell() * slip, dice.bell() * slip * 0.5];
        }
        self.goal = goal;
        let shake = match grip {
            Grip::Aim => 0.2 + 4.5 * clumsy(aim) + 3.0 * clumsy(aim).powi(3),
            _ => 0.35,
        };
        let fade = (-dt * lerp(3.0, 7.0, aim)).exp();
        let keep = (-dt * 2.5).exp();
        for (i, part) in [1.0, 0.6].into_iter().enumerate() {
            self.slip[i] *= fade;
            let new = dice.bell() * shake * part * (1.0 - keep * keep).sqrt();
            self.drift[i] = self.drift[i] * keep + new;
        }
        // Small steps: the hand is stiffer than a command is short.
        let steps = (dt * 200.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            let off = [
                angle_diff(self.yaw, goal.0 + self.slip[0] + self.drift[0]),
                goal.1 + self.slip[1] + self.drift[1] - self.pitch,
            ];
            let mut acc = [0.0; 2];
            for i in 0..2 {
                let lead = [follow.0, follow.1][i];
                acc[i] = pull * pull * off[i] - 1.7 * pull * (self.vel[i] - lead);
            }
            let size = acc[0].hypot(acc[1]);
            let less = (push / size.max(1e-3)).min(1.0);
            for i in 0..2 {
                self.vel[i] += acc[i] * less * h;
            }
            let less = (top / self.speed().max(1e-3)).min(1.0);
            self.vel = [self.vel[0] * less, self.vel[1] * less];
            self.yaw = (self.yaw + self.vel[0] * h).rem_euclid(360.0);
            self.pitch = (self.pitch + self.vel[1] * h).clamp(-88.0, 88.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(hand: &mut Hand, goal: (f32, f32), aim: f32, secs: f32) -> f32 {
        let mut dice = Dice(3);
        let mut most: f32 = 0.0;
        for _ in 0..(secs * 30.0) as usize {
            hand.turn(goal, (0.0, 0.0), Grip::Aim, aim, &mut dice, 1.0 / 30.0);
            most = most.max(hand.speed());
        }
        most
    }

    #[test]
    fn a_good_hand_gets_there_and_a_bad_one_later() {
        let off = |aim: f32, secs: f32| {
            let mut hand = Hand::default();
            turn(&mut hand, (90.0, 10.0), aim, secs);
            angle_diff(hand.yaw, 90.0).hypot(hand.pitch - 10.0)
        };
        assert!(off(1.0, 0.5) < 2.0, "{}", off(1.0, 0.5));
        assert!(off(0.0, 0.25) > 25.0, "{}", off(0.0, 0.25));
        assert!(off(0.0, 1.5) < 5.0, "{}", off(0.0, 1.5));
    }

    #[test]
    fn no_hand_is_faster_than_a_hand() {
        let mut hand = Hand::default();
        assert!(turn(&mut hand, (180.0, 0.0), 1.0, 1.0) < 700.0);
        // The short way round.
        let mut hand = Hand::default();
        hand.set(350.0, 0.0);
        turn(&mut hand, (10.0, 0.0), 1.0, 0.15);
        assert!(hand.yaw > 350.0 || hand.yaw < 12.0);
    }
}
