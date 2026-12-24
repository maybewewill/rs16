//! Room effects of the retail mixer (`hw.dll` build 10210, `0x10200e30` and the functions it
//! calls): integer low-pass, amplitude modulation, two reverb lines, a mono echo and a stereo
//! delay, run on the whole mix before the master volume.

use super::dsp::{ROOM_CVARS, ROOM_PRESETS, RoomPreset, preset};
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

    /// A line without a delay is none (`0x10200280`).
    fn or_none(self) -> Option<Self> {
        (self.delay != 0).then_some(self)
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

/// The part of `SX_RoomFX` that works on cvars: whenever another room type comes into effect, its
/// row of the table goes into the nine `room_*` cvars, and it is them that make the sound.
#[derive(Debug, Clone, Default)]
pub struct RoomCvars {
    seen: Option<(f32, bool)>,
}

impl RoomCvars {
    /// The room type in effect and the values of [`ROOM_CVARS`], or nothing with `room_off`.
    pub fn update(
        &mut self,
        cvars: &mut cs_cvar::CVarRegistry,
        under_water: bool,
    ) -> Option<(f32, [f32; 9])> {
        if cvars.get_f32("room_off") != 0.0 {
            return None;
        }
        let room_type = cvars.get_f32(if under_water {
            "waterroom_type"
        } else {
            "room_type"
        });
        let now = (room_type, cvars.get_bool("hisound"));
        if self.seen != Some(now) {
            self.seen = Some(now);
            if let Some(room) = row(room_type) {
                for (name, value) in ROOM_CVARS.iter().zip(room.values()) {
                    // `Cvar_SetValue` (`0x101be110`).
                    let text = if (value - value.trunc()).abs() >= 0.000_001 {
                        format!("{value:.6}")
                    } else {
                        format!("{value:.0}")
                    };
                    cvars.set(name, text);
                }
            }
        }
        Some((room_type, ROOM_CVARS.map(|name| cvars.get_f32(name))))
    }
}

fn row(room_type: f32) -> Option<RoomPreset> {
    usize::try_from(room_type as i32)
        .ok()
        .and_then(|i| ROOM_PRESETS.get(i).copied())
}

/// The whole effect chain and its state.
#[derive(Debug, Clone)]
pub struct RoomFx {
    room_type: f32,
    room: RoomPreset,
    /// What the player made of the cvars, and for which room type.
    own: Option<(f32, RoomPreset)>,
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
            room: ROOM_PRESETS[0],
            own: None,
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
        if let Some(room) = row(room_type) {
            self.room = room;
        }
        self.set_up();
    }

    /// The values of the cvars ([`ROOM_CVARS`]) while `room_type` is in effect.
    pub fn set_values(&mut self, room_type: f32, values: [f32; 9]) {
        self.own = Some((room_type, preset(values)));
    }

    /// Makes the delay lines fit the values.
    fn set_up(&mut self) {
        let p = self.room;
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
                match &mut self.reverb[i] {
                    Some(line) => line.retarget(seconds, 0.1, shift, 32),
                    empty => *empty = Line::new(seconds, 0.1, shift).or_none(),
                }
                if let Some(line) = &mut self.reverb[i] {
                    line.period = period << shift;
                    line.count = line.period;
                }
            }
        }
        if p.room_dly != applied[1] {
            self.mono = Line::new(f64::from(p.room_dly), 0.4, shift).or_none();
        }
        if p.room_left != applied[2] {
            if p.room_left == 0.0 {
                self.stereo = None;
            } else if let Some(line) = &mut self.stereo {
                line.retarget(f64::from(p.room_left), 0.1, shift, 128);
            } else {
                self.stereo = Line::new(f64::from(p.room_left), 0.1, shift).or_none();
            }
        }
    }

    /// Runs the chain over interleaved stereo.
    pub fn process(&mut self, buf: &mut [i32], rng: &mut SoundRng) {
        if self.room_type == 0.0 {
            return;
        }
        if let Some((room_type, room)) = self.own
            && room_type == self.room_type
            && room != self.room
        {
            self.room = room;
            self.set_up();
        }
        let p = self.room;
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
                        out = clamp16(out.wrapping_add(feedback.wrapping_mul(v) >> 8));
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
                v = clamp16((l.wrapping_add(r) >> 1).wrapping_add(feedback.wrapping_mul(v) >> 8));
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

#[cfg(test)]
mod tests {
    use super::*;
    use cs_cvar::CVarRegistry;

    fn text(cvars: &CVarRegistry) -> Vec<String> {
        ROOM_CVARS
            .iter()
            .map(|name| cvars.get_str(name).to_owned())
            .collect()
    }

    /// The values of a running original in room 0, and those of rooms 5 and 14.
    #[test]
    fn a_new_room_type_fills_the_nine_cvars() {
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut room = RoomCvars::default();
        room.update(&mut cvars, false);
        assert_eq!(text(&cvars), ["0", "0", "0", "0", "1", "0", "0", "2", "0"]);
        cvars.set("room_type", "5");
        let (room_type, values) = room.update(&mut cvars, false).expect("no room_off");
        assert_eq!(room_type, 5.0);
        assert_eq!(values, ROOM_PRESETS[5].values());
        assert_eq!(cvars.get_str("room_refl"), "0.850000");
        // What the player sets stays until the next room type.
        cvars.set("room_refl", "0.5");
        assert_eq!(room.update(&mut cvars, false).expect("on").1[3], 0.5);
        let (room_type, values) = room.update(&mut cvars, true).expect("on");
        assert_eq!((room_type, values[0]), (14.0, 1.0));
        cvars.set("room_off", "1");
        cvars.set("room_type", "8");
        assert_eq!(room.update(&mut cvars, false), None);
        assert_eq!(cvars.get_str("room_lp"), "1");
    }

    fn heard(fx: &mut RoomFx) -> Vec<i32> {
        let mut buf = vec![0; 2 * 22_050];
        buf[..200].fill(20_000);
        fx.process(&mut buf, &mut SoundRng(0));
        buf
    }

    #[test]
    fn the_cvars_make_the_sound_of_the_room() {
        let mut table = RoomFx::new(true);
        table.set_room_type(1.0);
        let table = heard(&mut table);

        // Room 2 with the values of room 1 is room 1.
        let mut own = RoomFx::new(true);
        own.set_values(2.0, ROOM_PRESETS[1].values());
        own.set_room_type(2.0);
        assert_eq!(heard(&mut own), table);

        // Values for another room type than the one in effect wait.
        let mut late = RoomFx::new(true);
        late.set_room_type(1.0);
        late.set_values(2.0, ROOM_PRESETS[2].values());
        assert_eq!(heard(&mut late), table);

        // Room type 0 is dry whatever the cvars say.
        let mut dry = RoomFx::new(true);
        dry.set_values(0.0, ROOM_PRESETS[1].values());
        assert!(heard(&mut dry)[200..].iter().all(|&v| v == 0));

        // Without a delay there is no echo.
        let mut values = ROOM_PRESETS[1].values();
        values[5] = 0.0;
        values[8] = 0.0;
        let mut plain = RoomFx::new(true);
        plain.set_room_type(1.0);
        plain.set_values(1.0, values);
        assert!(heard(&mut plain)[200..].iter().all(|&v| v == 0));
    }

    #[test]
    fn absurd_values_break_nothing() {
        for value in [-1.0, 1e-9, 1e30, f32::INFINITY] {
            let mut fx = RoomFx::new(true);
            fx.set_room_type(5.0);
            fx.set_values(5.0, [value; 9]);
            heard(&mut fx);
            fx.set_values(5.0, ROOM_PRESETS[5].values());
            heard(&mut fx);
        }
    }
}
