//! The step from the rate a voice packet decodes at to the 11025 Hz the engine plays.

use std::f64::consts::PI;

use super::voice::VOICE_PLAY_RATE;

/// Steam's `DecompressVoice` turns 24000 Hz into 11025 Hz with a delay of 36 samples and, within a
/// few units of 32768, with the numbers of the Speex resampler at quality 2: 32 zero crossings
/// under a Kaiser window, read from a table with cubic interpolation. This is that resampler for
/// one channel.
#[derive(Debug, Clone)]
pub(super) struct VoiceRate {
    rate: u32,
    /// Input samples for so many output samples, without common divisor.
    num: usize,
    den: usize,
    taps: usize,
    oversample: usize,
    sinc: Vec<f32>,
    /// The last `taps - 1` samples of the packets before.
    history: Vec<f32>,
    /// Where the next output sample is in the input to come: whole samples and `den`ths.
    at: usize,
    part: usize,
}

const ZERO_CROSSINGS: usize = 32;
const OVERSAMPLE: usize = 4;
const DOWN_BANDWIDTH: f64 = 0.882;
const UP_BANDWIDTH: f64 = 0.910;
const KAISER_BETA: f64 = 6.0;

/// The modified Bessel function of the first kind, order 0.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        let half = x / 2.0 / f64::from(k);
        term *= half * half;
        sum += term;
    }
    sum
}

/// `x` from 0 in the middle to 1 at the edge.
fn kaiser(x: f64) -> f64 {
    bessel(KAISER_BETA * (1.0 - x * x).max(0.0).sqrt()) / bessel(KAISER_BETA)
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl VoiceRate {
    pub(super) fn new(rate: u32) -> Self {
        let (from, to) = (rate.max(1) as usize, VOICE_PLAY_RATE as usize);
        let common = gcd(from, to);
        let (num, den) = (from / common, to / common);
        let mut oversample = OVERSAMPLE;
        let (cutoff, taps) = if num > den {
            for shrink in [2, 4] {
                if shrink * den < num {
                    oversample /= 2;
                }
            }
            let taps = ZERO_CROSSINGS * num / den;
            let cutoff = DOWN_BANDWIDTH * den as f64 / num as f64;
            (cutoff, ((taps - 1) & !7) + 8)
        } else {
            (UP_BANDWIDTH, ZERO_CROSSINGS)
        };
        let half = taps as f64 / 2.0;
        let sinc = (0..taps * oversample + 8)
            .map(|i| {
                let x = (i as f64 - 4.0) / oversample as f64 - half;
                if x.abs() > half {
                    return 0.0;
                }
                let a = PI * x * cutoff;
                let sinc = if x.abs() < 1e-6 { 1.0 } else { a.sin() / a };
                (cutoff * sinc * kaiser(x / half)) as f32
            })
            .collect();
        Self {
            rate,
            num,
            den,
            taps,
            oversample,
            sinc,
            history: vec![0.0; taps - 1],
            at: 0,
            part: 0,
        }
    }

    pub(super) fn convert(&mut self, rate: u32, pcm: &[f32]) -> Vec<i16> {
        let whole = |s: f32| (s * 32_768.0).round() as i16;
        if rate == VOICE_PLAY_RATE {
            return pcm.iter().copied().map(whole).collect();
        }
        if rate != self.rate {
            *self = Self::new(rate);
        }
        let mut input = std::mem::take(&mut self.history);
        let clean = |&s: &f32| if s.is_finite() { s } else { 0.0 };
        input.extend(pcm.iter().map(clean));
        let mut out = Vec::with_capacity(pcm.len() * self.den / self.num + 1);
        while self.at < pcm.len() {
            out.push(whole(self.sample(&input[self.at..self.at + self.taps])));
            self.at += self.num / self.den;
            self.part += self.num % self.den;
            if self.part >= self.den {
                self.part -= self.den;
                self.at += 1;
            }
        }
        self.at -= pcm.len();
        self.history = input.split_off(pcm.len());
        out
    }

    fn sample(&self, input: &[f32]) -> f32 {
        let fine = self.part * self.oversample;
        let offset = fine / self.den;
        let f = (fine % self.den) as f32 / self.den as f32;
        let mut near = [0.0f32; 4];
        for (j, s) in input.iter().enumerate() {
            let from = 4 + (j + 1) * self.oversample - offset - 2;
            for (sum, g) in near.iter_mut().zip(&self.sinc[from..]) {
                *sum += s * g;
            }
        }
        let (f2, f3) = (f * f, f * f * f);
        let a = -0.166_67 * f + 0.166_67 * f3;
        let b = f + 0.5 * f2 - 0.5 * f3;
        let d = -0.333_33 * f + 0.5 * f2 - 0.166_67 * f3;
        near[0] * a + near[1] * b + near[2] * (1.0 - a - b - d) + near[3] * d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rising tone, as Steam's `DecompressVoice` gave it at 24000 and at 11025 Hz.
    const AT_24000: [i16; 120] = [
        9757, 8885, 7855, 6685, 5414, 4052, 2607, 1117, -379, -1874, -3341, -4744, -6069, -7290,
        -8366, -9298, -10098, -10736, -11178, -11421, -11465, -11312, -10980, -10478, -9790, -8926,
        -7922, -6789, -5533, -4180, -2751, -1273, 219, 1705, 3168, 4578, 5915, 7153, 8255, 9223,
        10058, 10703, 11145, 11424, 11525, 11414, 11106, 10615, 9937, 9088, 8088, 6950, 5703, 4365,
        2940, 1449, -69, -1571, -3035, -4461, -5826, -7075, -8175, -9142, -9981, -10659, -11134,
        -11401, -11477, -11367, -11081, -10625, -9974, -9116, -8101, -6967, -5717, -4366, -2948,
        -1485, 9, 1512, 2989, 4399, 5734, 6993, 8132, 9117, 9946, 10608, 11088, 11387, 11500,
        11412, 11120, 10640, 9994, 9184, 8198, 7070, 5848, 4530, 3124, 1665, 165, -1351, -2832,
        -4264, -5626, -6863, -7980, -8995, -9853, -10515, -11020, -11352, -11445, -11345, -11111,
        -10671,
    ];
    const AT_11025: [i16; 23] = [
        4581, 7352, 9542, 10961, 11511, 11155, 9890, 7826, 5161, 2061, -1223, -4389, -7213, -9410,
        -10910, -11471, -11146, -9962, -7906, -5237, -2168, 1085, 4249,
    ];

    #[test]
    fn voice_gets_the_samples_steam_gives_the_original() {
        let pcm: Vec<f32> = AT_24000.map(|s| f32::from(s) / 32_768.0).to_vec();
        let mut rate = VoiceRate::new(24_000);
        rate.history.copy_from_slice(&pcm[..71]);
        let out = rate.convert(24_000, &pcm[71..]);
        assert_eq!(out.len(), AT_11025.len());
        for (ours, steam) in out.iter().zip(AT_11025) {
            assert!((ours - steam).abs() <= 6, "{out:?}");
        }
    }

    #[test]
    fn packets_of_a_tenth_of_a_second_give_1103_and_1102_samples() {
        let mut rate = VoiceRate::new(24_000);
        let mut len = || rate.convert(24_000, &[0.25; 2400]).len();
        assert_eq!([len(), len(), len(), len()], [1103, 1102, 1103, 1102]);
    }

    #[test]
    fn a_steady_voice_keeps_its_level_at_every_rate_and_however_it_is_cut() {
        for rate in [8_000, 12_000, 16_000, 24_000, 48_000] {
            let mut v = VoiceRate::new(24_000);
            let pcm = vec![0.25f32; rate as usize / 10];
            let out: Vec<i16> = pcm.chunks(37).flat_map(|c| v.convert(rate, c)).collect();
            assert!((1102..=1103).contains(&out.len()), "{rate}: {}", out.len());
            let steady = &out[50..];
            assert!(
                steady.iter().all(|&s| (s - 8_192).abs() <= 40),
                "{rate}: {steady:?}"
            );
            assert_eq!(VoiceRate::new(rate).convert(rate, &pcm), out);
        }
        let mut same = VoiceRate::new(11_025);
        assert_eq!(same.convert(11_025, &[2.0, -2.0]), [i16::MAX, i16::MIN]);
        assert_eq!(same.convert(24_000, &[f32::NAN; 3]), [0, 0]);
    }
}
