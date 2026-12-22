//! Room effects of the retail mixer (`hw.dll` build 10210, `0x10200e30` and the functions it
//! calls): integer low-pass, amplitude modulation, two reverb lines, a mono echo and a stereo
//! delay, run on the whole mix before the master volume.

use super::dsp::ROOM_PRESETS;
use super::sfx::DMA_SPEED;
use super::snd_mix::SoundRng;

fn clamp16(v: i32) -> i32 {
    v.clamp(-32_768, 32_767)
}

fn wrap16(v: i32) -> i32 {
    i32::from(v as i16)
}

/// A delay line. A change of length fades from the old read position to the new one.
#[derive(Debug, Clone)]
struct Line {
    buf: Vec<i32>,
    delay: usize,
    write: usize,
    read: usize,
    /// Read position being faded in, and the steps left.
    fade_read: usize,
    fade: i32,
    lp: [i32; 2],
    period: i32,
    count: i32,
}

impl Line {
    fn new(seconds: f64, max_seconds: f64, shift: u32) -> Self {
        let samples = |s: f64| ((f64::from(DMA_SPEED) * s) as usize) << shift;
        let len = samples(max_seconds) + 1;
        let delay = samples(seconds.min(max_seconds));
        Self {
            buf: vec![0; len],
            delay,
            write: 0,
            read: len - delay,
            fade_read: 0,
            fade: 0,
            lp: [0; 2],
            period: 0,
            count: 0,
        }
        .wrapped()
    }

    fn wrapped(mut self) -> Self {
        self.read %= self.buf.len();
        self
    }

    /// Asks for a new length; retail never updates the stored one, so each change compares
    /// against the first.
    fn retarget(&mut self, seconds: f64, max_seconds: f64, shift: u32, steps: i32) {
        let delay = ((f64::from(DMA_SPEED) * seconds.min(max_seconds)) as usize) << shift;
        if delay != self.delay {
            let n = self.buf.len();
            self.fade_read = (self.write + n - delay % n) % n;
            self.fade = steps;
        }
    }

    fn cross_fade(&mut self, v: i32, steps: i32, bits: u32) -> i32 {
        let old = self.buf[self.fade_read];
        self.fade_read = (self.fade_read + 1) % self.buf.len();
        let out = ((self.fade * v) >> bits) + (((steps - self.fade) * old) >> bits);
        self.fade -= 1;
        if self.fade == 0 {
            self.read = self.fade_read;
        }
        wrap16(out)
    }

    fn put(&mut self, v: i32) {
        self.buf[self.write] = v;
        let n = self.buf.len();
        self.write = (self.write + 1) % n;
        self.read = (self.read + 1) % n;
    }
}

#[derive(Debug, Clone)]
struct Modulation {
    count: [i32; 2],
    period: [i32; 2],
    target: [i32; 2],
    gain: [i32; 2],
}

/// The whole effect chain and its state.
#[derive(Debug, Clone)]
pub struct RoomFx {
    room_type: f32,
    preset: usize,
    /// `room_size`, `room_delay` and `room_left` the lines were last set up for. A preset with
    /// the same value leaves its line alone, even one still at an older length.
    applied: [f32; 3],
    shift: u32,
    history: [i32; 4],
    history_right: [i32; 5],
    modulation: Modulation,
    reverb: [Option<Line>; 2],
    mono: Option<Line>,
    stereo: Option<Line>,
}

impl RoomFx {
    pub fn new(hisound: bool) -> Self {
        Self {
            room_type: 0.0,
            preset: 0,
            applied: [-1.0; 3],
            shift: u32::from(hisound),
            history: [0; 4],
            history_right: [0; 5],
            modulation: Modulation {
                // The draws below need a period of 0, which retail never sets.
                count: [350, 450],
                period: [350, 450],
                target: [255; 2],
                gain: [255; 2],
            },
            reverb: [None, None],
            mono: None,
            stereo: None,
        }
    }

    pub fn room_type(&self) -> f32 {
        self.room_type
    }

    /// Selects the preset for `room_type`; the same value again changes nothing.
    pub fn set_room_type(&mut self, room_type: f32) {
        if room_type == self.room_type {
            return;
        }
        self.room_type = room_type;
        if let Ok(i) = usize::try_from(room_type as i32)
            && i < ROOM_PRESETS.len()
        {
            self.preset = i;
        }
        let p = ROOM_PRESETS[self.preset];
        let shift = self.shift;
        let applied = std::mem::replace(&mut self.applied, [p.room_size, p.room_dly, p.room_left]);
        if p.room_size != applied[0] {
            for (i, period) in [(0usize, 500), (1, 700)] {
                if p.room_size == 0.0 {
                    self.reverb[i] = None;
                    continue;
                }
                let seconds = if i == 0 {
                    f64::from(p.room_size)
                } else {
                    f64::from(p.room_size) * 0.71
                };
                let line = match &mut self.reverb[i] {
                    Some(line) => {
                        line.retarget(seconds, 0.1, shift, 32);
                        line
                    }
                    empty => empty.insert(Line::new(seconds, 0.1, shift)),
                };
                line.period = period << shift;
                line.count = line.period;
            }
        }
        if p.room_dly != applied[1] {
            self.mono = (p.room_dly != 0.0).then(|| Line::new(f64::from(p.room_dly), 0.4, shift));
        }
        if p.room_left != applied[2] {
            if p.room_left == 0.0 {
                self.stereo = None;
            } else if let Some(line) = &mut self.stereo {
                line.retarget(f64::from(p.room_left), 0.1, shift, 128);
            } else {
                self.stereo = Some(Line::new(f64::from(p.room_left), 0.1, shift));
            }
        }
    }

    /// Runs the chain over interleaved stereo.
    pub fn process(&mut self, buf: &mut [i32], rng: &mut SoundRng) {
        if self.room_type == 0.0 {
            return;
        }
        let p = ROOM_PRESETS[self.preset];
        if p.room_lp || p.room_mod_depth != 0.0 {
            self.low_pass_and_modulate(buf, p.room_lp, p.room_mod_depth != 0.0, rng);
        }
        self.run_reverb(buf, (p.room_refl * 255.0) as i32, p.room_rvblp, rng);
        self.run_mono(
            buf,
            (p.room_feedback * 255.0) as i32,
            p.room_dlylp as i32 != 0,
        );
        if let Some(line) = &mut self.stereo {
            for frame in buf.as_chunks_mut::<2>().0 {
                let mut v = line.buf[line.read];
                if line.fade != 0 {
                    v = line.cross_fade(v, 128, 7);
                }
                line.put(clamp16(frame[0]));
                frame[0] = v;
            }
        }
    }

    fn low_pass_and_modulate(&mut self, buf: &mut [i32], lp: bool, md: bool, rng: &mut SoundRng) {
        for frame in buf.as_chunks_mut::<2>().0 {
            let (mut l, mut r) = (frame[0], frame[1]);
            if lp {
                let (h, q) = (&mut self.history, &mut self.history_right);
                let (a, b) = (l, r);
                l = a.wrapping_add(h[0] + h[1] + h[2] + h[3]).wrapping_add(q[4]) >> 2;
                r = b.wrapping_add(2 * q[0] + q[1] + q[2] + q[3]) >> 2;
                *h = [a, h[0], h[1], h[2]];
                *q = [b, q[0], q[1], q[2], q[3]];
            }
            if md {
                let m = &mut self.modulation;
                for side in 0..2 {
                    m.count[side] -= 1;
                    if m.count[side] < 0 {
                        m.count[side] = m.period[side];
                    }
                    // Both sides draw into the left target.
                    if m.period[side] == 0 {
                        m.target[0] = rng.long(32, 255);
                    }
                }
                l = (m.gain[0].wrapping_mul(l)) >> 8;
                r = (m.gain[1].wrapping_mul(r)) >> 8;
                for side in 0..2 {
                    m.gain[side] += (m.target[side] - m.gain[side]).signum();
                }
            }
            frame[0] = clamp16(l);
            frame[1] = clamp16(r);
        }
    }

    fn run_reverb(&mut self, buf: &mut [i32], feedback: i32, lp: bool, rng: &mut SoundRng) {
        if self.reverb[0].is_none() {
            return;
        }
        for frame in buf.as_chunks_mut::<2>().0 {
            let (l, r) = (frame[0], frame[1]);
            let mut total = 0i32;
            for line in self.reverb.iter_mut().flatten() {
                line.count -= 1;
                if line.count < 0 {
                    line.count = line.period;
                }
                let mut v = line.buf[line.read];
                let mut out = 0;
                let mut silent = false;
                if line.fade != 0 {
                    v = line.cross_fade(v, 32, 5);
                } else if v == 0 && l == 0 && r == 0 {
                    line.lp[0] = 0;
                    silent = true;
                } else if line.period == 0 {
                    // Retail tests the period, not the counter; no stock preset gets here.
                    let n = line.buf.len();
                    line.fade_read =
                        ((line.delay as i32 * rng.long(0, 255)) >> 9) as usize + line.read;
                    if line.fade_read >= n {
                        line.fade_read -= n;
                    }
                    line.fade = 32;
                    v = line.cross_fade(v, 32, 5);
                }
                if !silent {
                    out = l.wrapping_add(r) >> 1;
                    if v != 0 {
                        out = clamp16(out.wrapping_add((feedback * v) >> 8));
                    }
                    if lp {
                        (out, line.lp[0]) = (line.lp[0].wrapping_add(out) >> 1, out);
                    }
                }
                // The 16-bit store wraps when the line is empty and the mix is loud.
                line.put(wrap16(out));
                total = total.wrapping_add(out);
            }
            let add = total.wrapping_mul(11) >> 6;
            frame[0] = clamp16(l.wrapping_add(add));
            frame[1] = clamp16(r.wrapping_add(add));
        }
    }

    fn run_mono(&mut self, buf: &mut [i32], feedback: i32, lp: bool) {
        let Some(line) = &mut self.mono else { return };
        for frame in buf.as_chunks_mut::<2>().0 {
            let (l, r) = (frame[0], frame[1]);
            let mut v = line.buf[line.read];
            if v != 0 || l != 0 || r != 0 {
                v = clamp16((l.wrapping_add(r) >> 1).wrapping_add((feedback * v) >> 8));
                if lp {
                    let out = (line.lp[0] + line.lp[1] + 2 * v) >> 2;
                    line.lp = [v, line.lp[0]];
                    v = out;
                }
                line.put(v);
                frame[0] = clamp16(l.wrapping_add(v >> 2));
                frame[1] = clamp16(r.wrapping_add(v >> 2));
            } else {
                line.lp = [0; 2];
                line.put(0);
            }
        }
    }
}
