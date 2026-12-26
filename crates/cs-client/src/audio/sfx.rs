//! Sound files as the retail engine keeps them (`hw.dll` build 10210, `S_LoadSound`
//! `0x101ff610`, `GetWavinfo` `0x101ff1a0`, `ResampleSfx` `0x101ff3f0`): mono, 8 or 16 bit,
//! at 11025 Hz or untouched at 22050 Hz, resampled to the nearest earlier sample.

/// The rate the mixer counts time in (`shm->speed`).
pub const DMA_SPEED: i32 = 11_025;

/// Samples of a loaded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SfxData {
    I8(Box<[i8]>),
    I16(Box<[i16]>),
}

/// One loaded sound (`sfxcache_t`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sfx {
    /// The name a channel is matched by, as [`crate::audio::mixer::normalize_sound_path`] has it.
    pub name: Box<str>,
    /// First sample of the loop, -1 when the sound plays once.
    pub loop_start: i32,
    /// [`DMA_SPEED`], or 22050 for a sound mixed in the second pass.
    pub speed: i32,
    pub data: SfxData,
}

impl Sfx {
    pub fn len(&self) -> i32 {
        match &self.data {
            SfxData::I8(d) => d.len() as i32,
            SfxData::I16(d) => d.len() as i32,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Byte `i` of the sample memory, the way the sentence trimmer reads it whatever the width.
    pub(super) fn raw_byte(&self, i: i32) -> i8 {
        let Ok(i) = usize::try_from(i) else { return 0 };
        match &self.data {
            SfxData::I8(d) => d.get(i).copied().unwrap_or(0),
            SfxData::I16(d) => d.get(i / 2).map_or(0, |s| s.to_le_bytes()[i % 2] as i8),
        }
    }

    /// Playing time at normal pitch, in seconds.
    pub fn seconds(&self) -> f32 {
        self.len() as f32 / self.speed as f32
    }
}

/// Reads the RIFF chunks the way `FindNextChunk` (`0x101ff070`) walks them.
struct Riff<'a> {
    wav: &'a [u8],
    next: usize,
}

impl Riff<'_> {
    fn byte(&self, at: usize) -> i32 {
        i32::from(self.wav.get(at).copied().unwrap_or(0))
    }

    fn short(&self, at: usize) -> i32 {
        i32::from((self.byte(at) + (self.byte(at + 1) << 8)) as i16)
    }

    fn long(&self, at: usize) -> i32 {
        self.short(at) & 0xffff | self.short(at + 2) << 16
    }

    fn find(&mut self, tag: &[u8; 4]) -> Option<usize> {
        while self.next < self.wav.len() {
            let at = self.next;
            let size = self.long(at + 4);
            if !(0..=100 * 1024 * 1024).contains(&size)
                || (tag == b"LIST" && size as usize + at + 8 > self.wav.len())
            {
                return None;
            }
            self.next = at + 8 + ((size as usize + 1) & !1);
            if self.wav.get(at..at + 4) == Some(tag) {
                return Some(at);
            }
        }
        None
    }
}

struct WavInfo {
    rate: i32,
    width: i32,
    channels: i32,
    loop_start: i32,
    samples: i32,
    data_at: usize,
}

fn wav_info(wav: &[u8]) -> Option<WavInfo> {
    let mut r = Riff { wav, next: 0 };
    let riff = r.find(b"RIFF")?;
    if wav.get(riff + 8..riff + 12) != Some(b"WAVE") {
        return None;
    }
    let body = riff + 12;
    r.next = body;
    let fmt = r.find(b"fmt ")? + 8;
    if r.short(fmt) != 1 {
        return None;
    }
    let channels = r.short(fmt + 2);
    let rate = r.long(fmt + 4);
    let width = r.short(fmt + 14) / 8;
    if width == 0 {
        return None;
    }
    r.next = body;
    let (mut loop_start, mut samples) = (-1, 0);
    if let Some(cue) = r.find(b"cue ") {
        // The first cue point is taken whatever the chunk's count says.
        loop_start = r.long(cue + 32);
        if let Some(list) = r.find(b"LIST")
            && wav.get(list + 28..list + 32) == Some(b"mark")
        {
            samples = r.long(list + 24).wrapping_add(loop_start);
        }
    }
    r.next = body;
    let data = r.find(b"data")?;
    let in_file = r.long(data + 4) / width;
    if samples == 0 {
        samples = in_file;
    } else if in_file < samples {
        // Retail stops with "has a bad loop length".
        return None;
    }
    if channels < 0 || rate < 0 || width < 0 || samples < 0 {
        return None;
    }
    Some(WavInfo {
        rate,
        width,
        channels,
        loop_start,
        samples,
        data_at: data + 8,
    })
}

/// Loads a WAV file. `None` for everything retail refuses: compressed, stereo, no rate.
/// With `hisound` off a 22050 Hz file is halved; `load_as_8bit` is the cvar `loadas8bit`.
pub fn load_sfx(name: &str, wav: &[u8], hisound: bool, load_as_8bit: bool) -> Option<Sfx> {
    let info = wav_info(wav)?;
    if info.channels != 1 || info.rate == 0 || info.data_at >= wav.len() {
        return None;
    }
    let mut step = info.rate as f32 / DMA_SPEED as f32;
    let (mut len, mut loop_start, mut speed) = (info.samples, info.loop_start, info.rate);
    if step == 2.0 && hisound {
        step = 1.0;
    } else {
        len = (len as f32 / step) as i32;
        if loop_start != -1 {
            loop_start = (loop_start as f32 / step) as i32;
        }
        speed = DMA_SPEED;
    }
    let src = &wav[info.data_at..];
    let avail = src.len() as i32;
    let n = usize::try_from(len).ok()?;
    // The rate and the sample count come from the file; more than the file could hold at any
    // rate of a sound (345 Hz and up) would only fill the memory.
    if n > src.len().saturating_mul(32) {
        return None;
    }
    let wide = info.width == 2;
    let out_wide = wide && !load_as_8bit;
    if step == 1.0 && info.width == 1 {
        let data = if len <= avail {
            src[..n]
                .iter()
                .map(|&b| b.wrapping_add(0x80) as i8)
                .collect()
        } else {
            vec![0; n].into_boxed_slice()
        };
        return Some(Sfx {
            name: name.into(),
            loop_start,
            speed,
            data: SfxData::I8(data),
        });
    }
    let frac = (step * 256.0) as i32;
    let last = i64::from(frac) * (i64::from(len) - 1);
    let valid = len <= 0 || (last <= 0x7fff_ffff && (last >> 8) < i64::from(avail));
    let sample = |i: usize| -> i16 {
        if !valid {
            return 0;
        }
        let at = ((i as i64 * i64::from(frac)) >> 8) as usize;
        if wide {
            let b = |k: usize| src.get(k).copied().unwrap_or(0);
            i16::from_le_bytes([b(2 * at), b(2 * at + 1)])
        } else {
            (i16::from(src.get(at).copied().unwrap_or(0x80)) - 128) << 8
        }
    };
    let data = if out_wide {
        SfxData::I16((0..n).map(sample).collect())
    } else if info.width == 1 || wide {
        SfxData::I8((0..n).map(|i| (sample(i) >> 8) as i8).collect())
    } else {
        return None;
    };
    Some(Sfx {
        name: name.into(),
        loop_start,
        speed,
        data,
    })
}
