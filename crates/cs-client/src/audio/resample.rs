//! The last step to an output device that refuses the mixer's rate. Everywhere else the operating
//! system does it.

use std::f64::consts::PI;

/// Input frames on each side of an output frame.
const HALF: usize = 32;

/// Windowed-sinc rate conversion of stereo 16-bit audio, cut at half the lower rate so that no
/// mirror images of the mix are heard above it.
pub struct OutputResampler {
    /// Input frames per output frame.
    step: f64,
    /// Where the next output frame is, in input frames after the middle of `history`.
    at: f64,
    cutoff: f64,
    history: Vec<[f32; 2]>,
}

impl OutputResampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = f64::from(from.max(1)) / f64::from(to.max(1));
        Self {
            step,
            at: 0.0,
            cutoff: 0.94 * (1.0 / step).min(1.0),
            history: vec![[0.0; 2]; 2 * HALF],
        }
    }

    /// Input frames the next `out_frames` output frames take.
    pub fn frames_needed(&self, out_frames: usize) -> usize {
        (self.at + self.step * out_frames as f64) as usize
    }

    /// Fills `out` (`channels` interleaved) from exactly [`Self::frames_needed`] stereo frames.
    pub fn process(&mut self, pcm: &[i16], out: &mut [f32], channels: usize) {
        self.history.extend(
            pcm.as_chunks::<2>()
                .0
                .iter()
                .map(|f| [f32::from(f[0]) / 32_768.0, f32::from(f[1]) / 32_768.0]),
        );
        for frame in out.chunks_exact_mut(channels.max(1)) {
            let (whole, frac) = (self.at as usize, self.at.fract());
            let mut sum = [0.0f64; 2];
            for (k, s) in self.history[whole..].iter().take(2 * HALF).enumerate() {
                let x = k as f64 - (HALF - 1) as f64 - frac;
                let w = 0.42
                    + 0.5 * (PI * x / HALF as f64).cos()
                    + 0.08 * (2.0 * PI * x / HALF as f64).cos();
                let g = if x.abs() < 1e-9 {
                    self.cutoff
                } else {
                    (PI * x * self.cutoff).sin() / (PI * x)
                };
                sum[0] += f64::from(s[0]) * w * g;
                sum[1] += f64::from(s[1]) * w * g;
            }
            frame.fill(0.0);
            match frame {
                [mono] => *mono = ((sum[0] + sum[1]) * 0.5) as f32,
                [left, right, ..] => (*left, *right) = (sum[0] as f32, sum[1] as f32),
                [] => {}
            }
            self.at += self.step;
        }
        let used = (self.at as usize).min(self.history.len() - 2 * HALF);
        self.history.drain(..used);
        self.at -= used as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Strength of `hz` in the left channel.
    fn tone(out: &[f32], rate: f64, hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        let frames = out.len() / 2;
        for (i, f) in out.as_chunks::<2>().0.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / frames as f64).cos();
            let a = 2.0 * PI * hz * i as f64 / rate;
            re += f64::from(f[0]) * w * a.cos();
            im += f64::from(f[0]) * w * a.sin();
        }
        4.0 * (re * re + im * im).sqrt() / frames as f64
    }

    #[test]
    fn keeps_the_mix_and_leaves_no_image_above_11_khz() {
        let mut r = OutputResampler::new(22_050, 48_000);
        let mut out = Vec::new();
        let mut n = 0u32;
        // Uneven blocks, as devices ask for them.
        for block in [480usize, 441, 1, 1024].into_iter().cycle().take(80) {
            let need = r.frames_needed(block);
            let pcm: Vec<i16> = (0..need)
                .flat_map(|_| {
                    let t = f64::from(n) / 22_050.0;
                    n += 1;
                    let s =
                        8_000.0 * ((2.0 * PI * 1_000.0 * t).sin() + (2.0 * PI * 9_000.0 * t).sin());
                    [s as i16, 0]
                })
                .collect();
            let mut part = vec![0.0f32; block * 2];
            r.process(&pcm, &mut part, 2);
            out.extend(part);
        }
        let out = &out[4_800..];
        let full = 8_000.0 / 32_768.0;
        for hz in [1_000.0, 9_000.0] {
            let got = tone(out, 48_000.0, hz);
            assert!((got / full - 1.0).abs() < 0.02, "{hz} Hz: {got}");
        }
        for image in [13_050.0, 21_050.0] {
            let got = tone(out, 48_000.0, image);
            assert!(got / full < 1e-3, "image at {image} Hz: {got}");
        }
        assert!(out.as_chunks::<2>().0.iter().all(|f| f[1] == 0.0));
    }
}
