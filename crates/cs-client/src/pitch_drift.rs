//! The drift of the view back to level when mouse look is off.
//!
//! `V_DriftPitch`, `V_StartPitchDrift` and `V_StopPitchDrift` of retail `client.dll`
//! (`0x1006ab20`, `0x1006d570`, `0x1006d5e0`) and the ideal pitch of `hw.dll` (`0x101ab760`),
//! which looks along a slope in front of the player. Retail stops the drift in every frame with
//! mouse look, so it only shows after `-mlook`.

use glam::Vec3;

/// What one frame tells the drift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftFrame {
    pub frametime: f32,
    /// On the ground and not in `noclip`; anything else resets the drift.
    pub grounded: bool,
    /// `forwardmove` of the last command and the cvar `cl_forwardspeed`.
    pub forwardmove: f32,
    pub forwardspeed: f32,
    /// `v_centermove` and `v_centerspeed`.
    pub centermove: f32,
    pub centerspeed: f32,
    pub idealpitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PitchDrift {
    stopped: bool,
    pitchvel: f32,
    driftmove: f32,
    idealpitch: f32,
}

impl PitchDrift {
    /// The player looked up or down.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.pitchvel = 0.0;
    }

    pub fn start(&mut self, centerspeed: f32) {
        if self.stopped || self.pitchvel == 0.0 {
            self.stopped = false;
            self.driftmove = 0.0;
            self.pitchvel = centerspeed;
        }
    }

    /// The ideal pitch, kept from the last frame when this one has no answer.
    pub fn idealpitch(&mut self, new: Option<f32>) -> f32 {
        self.idealpitch = new.unwrap_or(self.idealpitch);
        self.idealpitch
    }

    /// One frame; returns the new pitch.
    pub fn step(&mut self, pitch: f32, f: &DriftFrame) -> f32 {
        if !f.grounded {
            self.driftmove = 0.0;
            self.pitchvel = 0.0;
            return pitch;
        }
        if self.stopped {
            // Walking at full speed for a moment starts it.
            if f.forwardmove.abs() < f.forwardspeed {
                self.driftmove = 0.0;
            } else {
                self.driftmove += f.frametime;
            }
            if self.driftmove > f.centermove {
                self.start(f.centerspeed);
            }
            return pitch;
        }
        let delta = f.idealpitch - pitch;
        if delta == 0.0 {
            self.pitchvel = 0.0;
            return pitch;
        }
        let mut step = f.frametime * self.pitchvel;
        self.pitchvel += f.frametime * f.centerspeed;
        if step > delta.abs() {
            self.pitchvel = 0.0;
            step = delta.abs();
        }
        pitch + step.copysign(delta)
    }
}

/// The pitch that looks along the ground ahead, from the heights at six places 36 to 96 units in
/// front of the eye. `ground(top, bottom)` is the height the line hits, `None` when it hits
/// nothing or starts in a wall. `None`: the ground is uneven or missing, the old value stays.
pub fn ideal_pitch(
    eye: Vec3,
    yaw_deg: f32,
    scale: f32,
    mut ground: impl FnMut(Vec3, Vec3) -> Option<f32>,
) -> Option<f32> {
    // hw.dll has its own arithmetic here, not that of `AngleVectors`.
    let half_turns = f64::from(yaw_deg) * std::f64::consts::PI;
    let (sin, cos) = f64::from(((half_turns + half_turns) / 360.0) as f32).sin_cos();
    let (sin, cos) = (sin as f32, cos as f32);
    let mut z = [0.0f32; 6];
    for (i, z) in z.iter_mut().enumerate() {
        let steps = (i + 3) as f32;
        let top = eye + Vec3::new(steps * cos * 12.0, steps * sin * 12.0, 0.0);
        *z = ground(top, top - Vec3::Z * 160.0)?;
    }
    let (mut dir, mut steps) = (0, 0);
    for pair in z.windows(2) {
        let step = (pair[1] - pair[0]) as i32;
        if step == 0 {
            continue;
        }
        if dir != 0 && step != dir {
            return None;
        }
        steps += 1;
        dir = step;
    }
    match (dir, steps) {
        (0, _) => Some(0.0),
        (_, 0 | 1) => None,
        _ => Some(-dir as f32 * scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: DriftFrame = DriftFrame {
        frametime: 0.01,
        grounded: true,
        forwardmove: 0.0,
        forwardspeed: 400.0,
        centermove: 0.15,
        centerspeed: 500.0,
        idealpitch: 0.0,
    };

    #[test]
    fn the_view_returns_faster_and_faster_and_stops_on_the_ideal_pitch() {
        let mut d = PitchDrift::default();
        d.stop();
        assert_eq!(d.step(20.0, &FRAME), 20.0);
        d.start(500.0);
        // 500 and 505 degrees a second for 10 ms each.
        let a = d.step(20.0, &FRAME);
        assert!((a - 15.0).abs() < 1e-4, "{a}");
        let b = d.step(a, &FRAME);
        assert!((b - 9.95).abs() < 1e-4, "{b}");
        let c = d.step(b, &FRAME);
        assert!((c - 4.85).abs() < 1e-4, "{c}");
        assert_eq!(d.step(c, &FRAME), 0.0);
        // From below, toward a slope.
        let mut up = PitchDrift::default();
        up.start(500.0);
        let slope = DriftFrame {
            idealpitch: -3.2,
            ..FRAME
        };
        assert!((up.step(-10.0, &slope) + 5.0).abs() < 1e-4);
        assert!((up.step(-5.0, &slope) + 3.2).abs() < 1e-4);
    }

    #[test]
    fn walking_at_full_speed_starts_it_and_the_air_resets_it() {
        // Ten frames of 1/64 s are more than 0.15 s; the view moves in the one after.
        let walk = DriftFrame {
            frametime: 1.0 / 64.0,
            forwardmove: -400.0,
            ..FRAME
        };
        let frames = |f: DriftFrame| {
            let mut d = PitchDrift::default();
            d.stop();
            (1..100).find(|_| d.step(30.0, &f) != 30.0)
        };
        assert_eq!(frames(walk), Some(11));
        // The original clamps the move to the speed of the weapon, so 250 never reaches 400.
        let slow = DriftFrame {
            forwardmove: 250.0,
            ..walk
        };
        assert_eq!(frames(slow), None);
        let mut d = PitchDrift::default();
        d.start(500.0);
        let air = DriftFrame {
            grounded: false,
            ..FRAME
        };
        assert_eq!(d.step(30.0, &air), 30.0);
        assert_eq!(d.step(30.0, &FRAME), 30.0, "from rest again");
        assert!((d.step(30.0, &FRAME) - 29.95).abs() < 1e-4);
    }

    #[test]
    fn the_ideal_pitch_follows_an_even_slope_only() {
        let eye = Vec3::new(100.0, 50.0, 64.0);
        // Heights by the distance ahead, looking along +y.
        let along = |height: &dyn Fn(f32) -> Option<f32>| {
            ideal_pitch(eye, 90.0, 0.8, |top, bottom| {
                assert!((top.x - 100.0).abs() < 1e-3);
                assert_eq!((top.z, bottom.z), (64.0, -96.0));
                height(top.y - 50.0)
            })
        };
        assert_eq!(along(&|_| Some(0.0)), Some(0.0));
        // Up by a little over 6 in 12 units: six whole units a step, times 0.8.
        let up = along(&|d| Some(d * 0.52)).unwrap();
        assert!((up + 4.8).abs() < 1e-5, "{up}");
        let down = along(&|d| Some(d * -0.52)).unwrap();
        assert!((down - 4.8).abs() < 1e-5, "{down}");
        // One stair, stairs of two heights, and a hole.
        assert_eq!(along(&|d| Some(if d > 65.0 { 16.0 } else { 0.0 })), None);
        assert_eq!(along(&|d| Some((d / 24.0).floor() * d)), None);
        assert_eq!(along(&|d| (d < 90.0).then_some(0.0)), None);
    }
}
