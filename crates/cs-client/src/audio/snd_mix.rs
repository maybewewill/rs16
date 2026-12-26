//! The retail software mixer (`hw.dll` build 10210), sample for sample: 8 bit sounds at 32
//! volume steps, nearest-sample pitch stepping, sentences, loops, duplicate skipping, channel
//! stealing, voice and its ducking. Time counts 11025 Hz samples; the output is 16 bit stereo
//! at 22050 Hz.
//!
//! Addresses in the comments are the functions the code follows. `tests/fixtures/snd_mix.txt`
//! holds what those functions themselves produced in an emulator.

use std::collections::VecDeque;
use std::sync::Arc;

use glam::Vec3;

use super::mouth::{MouthTable, MouthTracker};
use super::room_fx::RoomFx;
use super::sentences::VoxWord;
use super::sfx::{DMA_SPEED, Sfx, SfxData};

/// Rate of the mixed output.
pub const OUTPUT_RATE: u32 = 2 * DMA_SPEED as u32;
/// `MAX_CHANNELS`: 4 ambient channels (unused by the game's maps), 32 dynamic, the rest static.
pub const MAX_CHANNELS: usize = 128;
/// First dynamic channel.
pub const FIRST_DYNAMIC: usize = 4;
/// First static channel.
pub const FIRST_STATIC: usize = 36;
/// Sentences and pitch-shifted sounds that can play at once.
pub const VOX_SLOTS: usize = 16;
/// Players heard at once (`VOICE_NUM_CHANNELS`).
pub const VOICE_CHANNELS: usize = 5;

const CHAN_VOICE: i32 = 2;
const CHAN_STREAM: i32 = 5;
const CHAN_NETWORK_VOICE: i32 = 7;
const PITCH_NORM: i32 = 100;
/// Samples (11025 Hz stereo pairs) painted per pass.
const PAINT_SIZE: i32 = 512;
/// Length a voice channel claims.
const VOICE_LEN: i32 = 0x4000_0000;
/// Seconds between a speaker's first packet and the sound of it.
const VOICE_START_DELAY: f32 = 0.2;
/// Samples of a pitched sound that are played. The place in it is a 24.8 number, and a jump over
/// an eighth of it has to fit too.
const SLIDE_LEN: i32 = 7 << 20;
/// Samples a voice channel holds before the oldest are dropped (one second).
const VOICE_RING: usize = DMA_SPEED as usize;

/// `S_StartSound` flags.
pub const SND_STOP: u16 = 1 << 5;
pub const SND_CHANGE_VOL: u16 = 1 << 6;
pub const SND_CHANGE_PITCH: u16 = 1 << 7;

/// The random numbers the mixer draws (`RandomLong`).
#[derive(Debug, Clone)]
pub struct SoundRng(pub u32);

impl SoundRng {
    pub fn long(&mut self, low: i32, high: i32) -> i32 {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        low + ((self.0 >> 8) % (high - low + 1) as u32) as i32
    }
}

/// One word of a sentence, or the whole of a pitch-shifted sound.
#[derive(Debug, Clone)]
pub struct Word {
    /// `None` when the file did not load; the sentence ends there.
    pub sfx: Option<Arc<Sfx>>,
    pub volume: i32,
    /// Added to the channel's as `pitch - 100`; 0 and below leave the channel's alone.
    pub pitch: i32,
    /// Percent of the sample to start at and to stop at.
    pub start: i32,
    pub end: i32,
    /// Percent of each eighth to leave out.
    pub time_compress: i32,
}

impl Word {
    pub fn new(sfx: Option<Arc<Sfx>>) -> Self {
        Self {
            sfx,
            volume: 100,
            pitch: 100,
            start: 0,
            end: 100,
            time_compress: 0,
        }
    }

    /// A word as the sentence file has it.
    pub fn from_vox(w: &VoxWord, sfx: Option<Arc<Sfx>>) -> Self {
        Self {
            sfx,
            volume: (w.volume * 100.0).round() as i32,
            pitch: if w.pitch_set { i32::from(w.pitch) } else { -1 },
            start: i32::from(w.start_pct),
            end: i32::from(w.end_pct),
            time_compress: i32::from(w.time_compress),
        }
    }
}

/// What to play.
#[derive(Debug, Clone)]
pub enum Sample {
    Sfx(Arc<Sfx>),
    Sentence(Vec<Word>),
    /// Nothing loaded; only [`SND_STOP`] and the change flags have an effect. `sentence` tells
    /// how a playing sound is matched.
    Missing {
        name: Box<str>,
        sentence: bool,
    },
}

/// The arguments of `S_StartDynamicSound` / `S_StartStaticSound`.
#[derive(Debug, Clone)]
pub struct Start {
    pub entity: i32,
    pub channel: i32,
    pub origin: Vec3,
    pub volume: f32,
    pub attenuation: f32,
    pub flags: u16,
    pub pitch: i32,
    /// A `*name` sound: channel 5, never stolen, one copy at a time.
    pub stream: bool,
}

#[derive(Debug, Clone, Default)]
enum Source {
    #[default]
    None,
    Sfx(Arc<Sfx>),
    Voice(usize),
}

impl Source {
    fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    fn is_named(&self, name: &str) -> bool {
        matches!(self, Self::Sfx(s) if *s.name == *name)
    }
}

/// `channel_t`. A freed channel keeps everything but its sound, and the channel picker looks at
/// what it keeps.
#[derive(Debug, Clone)]
struct Channel {
    source: Source,
    left: i32,
    right: i32,
    /// Time the sound ends.
    end: i32,
    pos: i32,
    entity: i32,
    channel: i32,
    origin: Vec3,
    dist_mult: f32,
    master_vol: i32,
    /// Index into the sentence slots, -1 for a plain sound.
    slot: i32,
    word: usize,
    pitch: i32,
    stream: bool,
}

impl Channel {
    const EMPTY: Self = Self {
        source: Source::None,
        left: 0,
        right: 0,
        end: 0,
        pos: 0,
        entity: 0,
        channel: 0,
        origin: Vec3::ZERO,
        dist_mult: 0.0,
        master_vol: 0,
        slot: 0,
        word: 0,
        pitch: 0,
        stream: false,
    };
}

#[derive(Debug, Clone)]
struct SlotWord {
    word: Word,
    /// Where the word ends after trimming.
    trimmed_len: i32,
    /// Read position, 24.8 fixed point.
    frac: i32,
}

/// A speaker (`CVoiceChannel`).
#[derive(Debug, Clone)]
struct Speaker {
    /// The player's entity, -1 when the channel is free.
    entity: i32,
    ring: VecDeque<i16>,
    starved: bool,
    until_start: f32,
    carry: i16,
}

/// State of one playing channel, for `soundlist` and tests.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelInfo {
    pub index: usize,
    pub name: String,
    pub entity: i32,
    pub channel: i32,
    pub left: i32,
    pub right: i32,
    pub pos: i32,
    pub end: i32,
    pub pitch: i32,
}

pub struct SndMix {
    painted: i32,
    total: usize,
    channels: Vec<Channel>,
    slots: Vec<Vec<SlotWord>>,
    /// Last 11025 Hz frame, for the interpolation between it and the next.
    carry: [i32; 2],
    speakers: Vec<Speaker>,
    mouths: Arc<MouthTable>,
    mouth_state: Vec<MouthTracker>,
    pub rng: SoundRng,
    pub fx: RoomFx,
    /// `volume`.
    pub volume: f32,
    /// `room_type`, `waterroom_type` and `room_off`.
    pub room_type: f32,
    pub water_room_type: f32,
    pub room_off: bool,
    pub water_level: u8,
    /// `voice_overdrive`, `voice_overdrivefadetime`, `voice_fadeouttime`.
    pub voice_overdrive: f32,
    pub voice_overdrive_fade_time: f32,
    pub voice_fade_out_time: f32,
    ducking: bool,
    duck_time: f32,
    /// What every sound but voice is divided by.
    duck: f32,
    hisound: bool,
    /// `sys_timescale`.
    pub timescale: f32,
    pub listener_origin: Vec3,
    pub listener_right: Vec3,
    /// `cl.viewentity`.
    pub view_entity: i32,
    mix: Vec<i32>,
    voice_buf: Vec<i16>,
}

impl Default for SndMix {
    fn default() -> Self {
        Self::new()
    }
}

/// One mixing pass (`0x102015d0`): 11025 Hz sounds, 22050 Hz sounds, or voice.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    Low,
    High,
    Voice,
}

impl SndMix {
    pub fn new() -> Self {
        Self {
            painted: 0,
            total: FIRST_STATIC,
            channels: vec![Channel::EMPTY; MAX_CHANNELS],
            slots: vec![Vec::new(); VOX_SLOTS],
            carry: [0; 2],
            speakers: vec![
                Speaker {
                    entity: -1,
                    ring: VecDeque::new(),
                    starved: false,
                    until_start: 0.0,
                    carry: 0,
                };
                VOICE_CHANNELS
            ],
            mouths: MouthTable::shared(),
            mouth_state: Vec::new(),
            rng: SoundRng(1),
            fx: RoomFx::new(true),
            volume: 0.7,
            room_type: 0.0,
            water_room_type: 14.0,
            room_off: false,
            water_level: 0,
            voice_overdrive: 2.0,
            voice_overdrive_fade_time: 0.4,
            voice_fade_out_time: 0.1,
            ducking: false,
            duck_time: 0.0,
            duck: 1.0,
            hisound: true,
            timescale: 1.0,
            listener_origin: Vec3::ZERO,
            listener_right: Vec3::ZERO,
            view_entity: 0,
            mix: vec![0; 4 * PAINT_SIZE as usize],
            voice_buf: Vec::new(),
        }
    }

    pub fn mouth_table(&self) -> Arc<MouthTable> {
        Arc::clone(&self.mouths)
    }

    /// Time painted so far, in 11025 Hz samples.
    pub fn painted(&self) -> i32 {
        self.painted
    }

    pub fn duck(&self) -> f32 {
        self.duck
    }

    /// Forces the factor [`SndMix::voice_idle`] moves.
    pub fn set_duck(&mut self, duck: f32) {
        self.duck = duck;
    }

    pub fn hisound(&self) -> bool {
        self.hisound
    }

    /// `hisound`: 0 keeps everything at 11025 Hz. The room effects restart, being tied to the
    /// rate.
    pub fn set_hisound(&mut self, on: bool) {
        if on != self.hisound {
            self.hisound = on;
            self.fx = RoomFx::new(on);
        }
    }

    pub fn channels(&self) -> impl Iterator<Item = ChannelInfo> + '_ {
        self.channels
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.source.is_none())
            .map(|(index, c)| ChannelInfo {
                index,
                name: match &c.source {
                    Source::Sfx(s) => s.name.to_string(),
                    _ => "?VoiceData".to_string(),
                },
                entity: c.entity,
                channel: c.channel,
                left: c.left,
                right: c.right,
                pos: c.pos,
                end: c.end,
                pitch: c.pitch,
            })
    }

    // ---- starting and stopping -----------------------------------------------------------

    /// `S_FreeChannel` (`0x10201500`).
    fn free(&mut self, i: usize) {
        let voice = self.channels[i].channel - CHAN_NETWORK_VOICE;
        if let Ok(v) = usize::try_from(voice)
            && v < VOICE_CHANNELS
        {
            self.end_speaker(v);
        }
        let c = &mut self.channels[i];
        if let Ok(slot) = usize::try_from(c.slot)
            && let Some(words) = self.slots.get_mut(slot)
        {
            words.clear();
        }
        c.slot = -1;
        c.source = Source::None;
        if c.entity > 0 && matches!(c.channel, CHAN_VOICE | CHAN_STREAM) {
            let entity = c.entity;
            self.publish_mouth(entity, 0);
        }
    }

    /// `Voice_EndChannel` (`0x10234610`).
    fn end_speaker(&mut self, v: usize) {
        let entity = std::mem::replace(&mut self.speakers[v].entity, -1);
        if entity >= 0 {
            self.publish_mouth(entity, 0);
        }
    }

    fn publish_mouth(&self, entity: i32, open: u8) {
        if let Ok(e) = u16::try_from(entity) {
            self.mouths.set(e, open);
        }
    }

    fn mouth(&mut self, entity: i32) -> Option<&mut MouthTracker> {
        let i = usize::try_from(entity).ok().filter(|&i| i < 4096)?;
        if i >= self.mouth_state.len() {
            self.mouth_state.resize(i + 1, MouthTracker::default());
        }
        self.mouth_state.get_mut(i)
    }

    fn reset_mouth(&mut self, entity: i32) {
        if let Some(m) = self.mouth(entity) {
            *m = MouthTracker::default();
            self.publish_mouth(entity, 0);
        }
    }

    fn feed_mouth(&mut self, entity: i32, data: &[i8], len: usize) {
        if let Some(m) = self.mouth(entity) {
            m.feed(data, len);
            let open = m.mouthopen();
            self.publish_mouth(entity, open);
        }
    }

    /// `S_AlterChannel` (`0x101fd2b0`): the first channel playing this sound for this entity.
    /// Any sentence, and any pitched sound, matches a sentence name.
    fn alter(&mut self, s: &Start, channel: i32, name: Option<&str>, volume: i32) -> bool {
        let Some(i) = (FIRST_DYNAMIC..self.total).find(|&i| {
            let c = &self.channels[i];
            c.entity == s.entity
                && c.channel == channel
                && match name {
                    Some(name) => c.source.is_named(name),
                    None => !c.source.is_none() && c.slot >= 0,
                }
        }) else {
            return false;
        };
        let c = &mut self.channels[i];
        if s.flags & SND_CHANGE_PITCH != 0 {
            c.pitch = s.pitch;
        }
        if s.flags & SND_CHANGE_VOL != 0 {
            c.master_vol = volume;
        }
        if s.flags & SND_STOP != 0 {
            self.free(i);
        }
        true
    }

    /// What both start functions do first: `Some((channel, volume, pitch))` to go on.
    fn admit(&mut self, s: &Start, sample: &Sample) -> Option<(i32, i32, i32)> {
        let channel = if s.stream { CHAN_STREAM } else { s.channel };
        let mut pitch = s.pitch;
        if channel == CHAN_STREAM {
            pitch = PITCH_NORM;
        }
        let volume = ((s.volume * 255.0) as i32).min(255);
        if s.flags & (SND_STOP | SND_CHANGE_VOL | SND_CHANGE_PITCH) != 0 {
            let name = match sample {
                Sample::Sfx(sfx) => Some(&*sfx.name),
                Sample::Missing {
                    name,
                    sentence: false,
                } => Some(&**name),
                _ => None,
            };
            let altered = Start { pitch, ..s.clone() };
            if self.alter(&altered, channel, name, volume) || s.flags & SND_STOP != 0 {
                return None;
            }
        }
        if pitch == 0 {
            return None;
        }
        pitch = ((self.timescale + 1.0) * 0.5 * pitch as f32) as i32;
        Some((channel, volume, pitch))
    }

    /// `S_StartDynamicSound` (`0x101fe3e0`).
    pub fn start_dynamic(&mut self, s: &Start, sample: &Sample) {
        let Some((channel, volume, pitch)) = self.admit(s, sample) else {
            return;
        };
        if channel == CHAN_STREAM
            && let Sample::Sfx(sfx) = sample
            && (FIRST_DYNAMIC..self.total).any(|i| self.channels[i].source.is_named(&sfx.name))
        {
            return;
        }
        let Some(i) = self.pick(s.entity, channel) else {
            return;
        };
        // Whatever played there is cut now, even when the new sound turns out to be inaudible.
        if !self.channels[i].source.is_none() {
            self.free(i);
        }
        self.channels[i] = Channel {
            entity: s.entity,
            channel,
            origin: s.origin,
            dist_mult: s.attenuation / 1000.0,
            master_vol: volume,
            slot: -1,
            pitch,
            stream: s.stream,
            ..Channel::EMPTY
        };
        self.spatialize(i);
        let c = &self.channels[i];
        if c.left == 0 && c.right == 0 && channel != CHAN_STREAM {
            return;
        }
        if !self.load(i, sample, pitch) {
            return;
        }
        if matches!(channel, CHAN_VOICE | CHAN_STREAM) && s.entity > 0 {
            self.reset_mouth(s.entity);
        }
        // Two copies of a sound started in the same frame would only be louder: the second one
        // skips up to 0.1 s ahead.
        if let Sample::Sfx(sfx) = sample
            && (FIRST_DYNAMIC..FIRST_STATIC).any(|k| {
                let c = &self.channels[k];
                k != i && c.pos == 0 && c.source.is_named(&sfx.name)
            })
        {
            let mut skip = self.rng.long(0, (f64::from(DMA_SPEED) * 0.1) as i32);
            let c = &mut self.channels[i];
            // Retail compares with the end time, not the length.
            if skip >= c.end {
                skip = c.end - 1;
            }
            c.pos += skip;
            c.end -= skip;
        }
    }

    /// `S_StartStaticSound` (`0x101fe780`).
    pub fn start_static(&mut self, s: &Start, sample: &Sample) {
        let Some((channel, volume, pitch)) = self.admit(s, sample) else {
            return;
        };
        if s.stream
            && let Sample::Sfx(sfx) = sample
            && (FIRST_DYNAMIC..self.total).any(|i| self.channels[i].source.is_named(&sfx.name))
        {
            return;
        }
        let i = match (FIRST_STATIC..self.total).find(|&i| self.channels[i].source.is_none()) {
            Some(i) => i,
            None if self.total == MAX_CHANNELS => return,
            None => {
                self.total += 1;
                self.total - 1
            }
        };
        if matches!(sample, Sample::Missing { .. }) {
            return;
        }
        let c = &mut self.channels[i];
        c.origin = s.origin;
        c.master_vol = volume;
        c.dist_mult = s.attenuation / 1000.0;
        c.entity = s.entity;
        c.pitch = pitch;
        c.channel = channel;
        c.stream = s.stream;
        if self.load(i, sample, pitch) {
            self.spatialize(i);
        }
    }

    /// Puts the sound on channel `i`: `VOX_LoadSound` (`0x102023a0`) for a sentence,
    /// `VOX_MakeSingleWordSentence` (`0x102027c0`) for a pitched sound.
    fn load(&mut self, i: usize, sample: &Sample, pitch: i32) -> bool {
        let words = match sample {
            Sample::Missing { .. } => return false,
            Sample::Sfx(sfx) => {
                let c = &mut self.channels[i];
                c.source = Source::Sfx(Arc::clone(sfx));
                c.slot = -1;
                c.pos = 0;
                c.end = self.painted + sfx.len();
                if pitch == PITCH_NORM {
                    return true;
                }
                vec![Word::new(Some(Arc::clone(sfx)))]
            }
            Sample::Sentence(words) => words.clone(),
        };
        let slot = self.slots.iter().position(Vec::is_empty);
        let c = &mut self.channels[i];
        if matches!(sample, Sample::Sfx(_)) {
            let Some(slot) = slot else {
                c.pitch = PITCH_NORM;
                return true;
            };
            c.slot = slot as i32;
        } else {
            let (Some(slot), Some(first)) = (slot, words.first().and_then(|w| w.sfx.clone()))
            else {
                return false;
            };
            c.slot = slot as i32;
            c.pos = 0;
            c.end = self.painted + first.len();
            c.source = Source::Sfx(first);
        }
        c.word = 0;
        // A single word keeps its own pitch at 0 so that only the channel's counts.
        let single = matches!(sample, Sample::Sfx(_));
        self.slots[c.slot as usize] = words
            .into_iter()
            .take(32)
            .map(|mut word| {
                if single {
                    word.pitch = 0;
                }
                SlotWord {
                    word,
                    trimmed_len: 0,
                    frac: 0,
                }
            })
            .collect();
        self.trim(i);
        true
    }

    /// `SND_PickChannel`, inlined in `0x101fe3e0`: the same entity and channel is replaced,
    /// otherwise the channel whose sound ends first is taken, never one of the view entity.
    fn pick(&self, entity: i32, channel: i32) -> Option<usize> {
        let (mut best, mut left) = (None, i32::MAX);
        for i in FIRST_DYNAMIC..FIRST_STATIC {
            let c = &self.channels[i];
            if c.channel == CHAN_STREAM && c.stream && !c.source.is_none() {
                if channel == CHAN_VOICE {
                    return None;
                }
                continue;
            }
            if channel != 0 && c.entity == entity && (c.channel == channel || channel == -1) {
                return Some(i);
            }
            if (c.entity != self.view_entity || entity == self.view_entity || c.source.is_none())
                && c.end.wrapping_sub(self.painted) < left
            {
                left = c.end.wrapping_sub(self.painted);
                best = Some(i);
            }
        }
        best
    }

    /// `S_StopSound` (`0x101fec00`): every match.
    pub fn stop_sound(&mut self, entity: i32, channel: i32) {
        for i in FIRST_DYNAMIC..self.total {
            if self.channels[i].entity == entity && self.channels[i].channel == channel {
                self.free(i);
            }
        }
    }

    /// `S_StopAllSounds` (`0x101fea30`). The clock runs on; the room effects keep ringing.
    pub fn stop_all(&mut self) {
        for i in 0..MAX_CHANNELS {
            if !self.channels[i].source.is_none() {
                self.free(i);
            }
            self.channels[i] = Channel::EMPTY;
        }
        self.slots.iter_mut().for_each(Vec::clear);
        self.total = FIRST_STATIC;
    }

    // ---- placing -------------------------------------------------------------------------

    /// `SND_Spatialize` (`0x101fd050`).
    fn spatialize(&mut self, i: usize) {
        let c = &self.channels[i];
        let (mut left, mut right) = (c.master_vol, c.master_vol);
        let placed = c.entity != self.view_entity;
        if placed {
            let d = c.origin - self.listener_origin;
            let len = f64::from(d.x * d.x + d.y * d.y + d.z * d.z).sqrt() as f32;
            let d = if len == 0.0 { d } else { d * (1.0 / len) };
            let r = self.listener_right;
            let dot = f64::from(d.y * r.y + d.x * r.x + d.z * r.z);
            let gain = 1.0 - f64::from(len * c.dist_mult);
            let vol = c.master_vol as f32;
            let side = |scale: f64| ((f64::from(scale as f32) * gain) as f32 * vol) as i32;
            (left, right) = (side(1.0 - dot), side(1.0 + dot));
        }
        if let Ok(slot) = usize::try_from(c.slot)
            && let Some(w) = self.slots[slot].get(c.word)
            && w.word.volume != 100
        {
            let scale = (f64::from(w.word.volume as f32) / 100.0) as f32;
            left = (left as f32 * scale) as i32;
            right = (right as f32 * scale) as i32;
        }
        let c = &mut self.channels[i];
        (c.left, c.right) = if placed {
            (left.max(0), right.max(0))
        } else {
            (left, right)
        };
    }

    /// The first half of `S_Update` (`0x101fec50`): every channel follows its entity.
    pub fn spatialize_all(&mut self, origin_of: impl Fn(i32) -> Option<Vec3>) {
        for i in FIRST_DYNAMIC..self.total {
            let c = &mut self.channels[i];
            if c.source.is_none() {
                continue;
            }
            if c.entity > 0
                && c.entity != self.view_entity
                && let Some(at) = origin_of(c.entity)
            {
                c.origin = at;
            }
            self.spatialize(i);
        }
    }

    // ---- sentences -----------------------------------------------------------------------

    /// `VOX_TrimStartEndTimes` (`0x10202ca0`): cuts the word to its start and end percentages,
    /// moving each cut to the next quiet sample within 255.
    fn trim(&mut self, i: usize) {
        let c = &mut self.channels[i];
        let (Ok(slot), Source::Sfx(sfx)) = (usize::try_from(c.slot), &c.source) else {
            return;
        };
        let Some(w) = self.slots[slot].get_mut(c.word) else {
            return;
        };
        let len = sfx.len();
        w.trimmed_len = len;
        let (start, end) = (w.word.start as f32, w.word.end as f32);
        if start >= end {
            return;
        }
        let quiet = |at: i32| (-2..=2).contains(&sfx.raw_byte(at));
        if start > 0.0 && start < 100.0 {
            let cut = (f64::from(start) / 100.0 * f64::from(len)) as i32;
            c.pos += cut;
            if let Some(n) = (0..255.min(len - c.pos)).find(|&n| quiet(c.pos + n)) {
                c.pos += n;
                c.end -= n + cut;
            }
            if w.word.pitch != PITCH_NORM {
                w.frac += c.pos << 8;
            }
        }
        if end > 0.0 && end < 100.0 {
            let cut = ((100.0 - f64::from(end)) / 100.0 * f64::from(len)) as i32;
            c.end -= cut;
            let from = len - cut;
            if let Some(n) = (0..255.min(from - c.pos)).find(|&n| quiet(from - n)) {
                c.end -= n;
                w.trimmed_len -= n + cut;
            }
        }
    }

    /// What happens when a sound ends (`0x10201340`): loop, next word, or free. `true` when the
    /// channel is free.
    fn end_of_sound(&mut self, i: usize, sfx: &mut Arc<Sfx>, at: i32) -> bool {
        let c = &mut self.channels[i];
        let slot = usize::try_from(c.slot).ok();
        if sfx.loop_start >= 0 {
            c.pos = sfx.loop_start;
            c.end = at + sfx.len() - sfx.loop_start;
            if let Some(w) = slot.and_then(|s| self.slots[s].get_mut(c.word)) {
                w.frac = 0;
            }
            return false;
        }
        if c.channel != CHAN_STREAM
            && let Some(next) = slot
                .and_then(|s| self.slots[s].get(c.word + 1))
                .and_then(|w| w.word.sfx.clone())
        {
            c.pos = 0;
            c.word += 1;
            c.end = at + next.len();
            c.source = Source::Sfx(Arc::clone(&next));
            *sfx = next;
            self.trim(i);
            return false;
        }
        self.free(i);
        true
    }

    // ---- mixing --------------------------------------------------------------------------

    /// `S_PaintChannels` (`0x10201be0`): mixes up to time `end` and appends the output frames.
    pub fn paint(&mut self, end: i32, out: &mut Vec<i16>) {
        while self.painted < end {
            let to = end.min(self.painted + PAINT_SIZE);
            let n = (to - self.painted) as usize;
            let mut buf = std::mem::take(&mut self.mix);
            buf[..4 * n].fill(0);
            self.mix_pass(&mut buf, to, Pass::Low);
            if !self.hisound {
                self.room_effects(&mut buf[..2 * n]);
            }
            // Up to 22050 Hz: the mean of each neighbouring pair, then the sample itself.
            let last = [buf[2 * n - 2], buf[2 * n - 1]];
            for k in (0..n).rev() {
                for side in 0..2 {
                    let v = buf[2 * k + side];
                    let before = if k == 0 {
                        self.carry[side]
                    } else {
                        buf[2 * k - 2 + side]
                    };
                    buf[4 * k + 2 + side] = v;
                    buf[4 * k + side] = v.wrapping_add(before) >> 1;
                }
            }
            self.carry = last;
            if self.hisound {
                self.mix_pass(&mut buf, to, Pass::High);
                self.room_effects(&mut buf[..4 * n]);
            }
            self.mix_pass(&mut buf, to, Pass::Voice);
            // `S_TransferStereo16` (`0x10201e10`).
            let volume = (self.volume * 256.0) as i32;
            out.extend(
                buf[..4 * n]
                    .iter()
                    .map(|&v| (volume.wrapping_mul(v) >> 8).clamp(-32_768, 32_767) as i16),
            );
            self.mix = buf;
            self.painted = to;
        }
        // `0x101fec50` starts the clock over before it can run out.
        if self.painted > VOICE_LEN {
            self.stop_all();
            self.painted = 0;
        }
    }

    /// `SX_RoomFX` (`0x10200e30`).
    fn room_effects(&mut self, buf: &mut [i32]) {
        if self.room_off {
            return;
        }
        self.fx.set_room_type(if self.water_level > 2 {
            self.water_room_type
        } else {
            self.room_type
        });
        self.fx.process(buf, &mut self.rng);
    }

    /// `S_MixChannelsToPaintbuffer` (`0x102015d0`).
    fn mix_pass(&mut self, buf: &mut [i32], to: i32, pass: Pass) {
        for i in 0..self.total {
            match self.channels[i].source.clone() {
                Source::Sfx(sfx) if pass != Pass::Voice => {
                    self.mix_channel(i, sfx, buf, to, pass == Pass::High);
                }
                Source::Voice(v) if pass == Pass::Voice => self.mix_voice(i, v, buf, to),
                _ => {}
            }
        }
    }

    fn mix_channel(&mut self, i: usize, mut sfx: Arc<Sfx>, buf: &mut [i32], to: i32, high: bool) {
        let c = &self.channels[i];
        if c.left == 0 && c.right == 0 {
            // A loop waits where it is.
            if sfx.loop_start < 0 {
                self.free(i);
            }
            return;
        }
        if high == (sfx.speed <= DMA_SPEED) {
            return;
        }
        let shift = u32::from(high);
        // Both are read once: a word that starts inside this pass plays with the pitch and
        // compression of the one before until the pass ends.
        let (mut pitch, mut compress) = (c.pitch, 0);
        if let Ok(slot) = usize::try_from(c.slot)
            && let Some(w) = self.slots[slot].get(c.word)
        {
            if w.word.pitch > 0 {
                pitch += w.word.pitch - 100;
            }
            compress = w.word.time_compress;
        }
        let left = (c.left as f32 / self.duck) as i32;
        let right = (c.right as f32 / self.duck) as i32;
        let mut t = self.painted;
        let mut idle = 0;
        while t < to {
            let c = &self.channels[i];
            let mut end = c.end;
            if high {
                end += (sfx.len() >> 1) - sfx.len();
            }
            // The end is long ago for a loop that starts behind its sound.
            let n = end.min(to).saturating_sub(t).max(0) << shift;
            let mut done = false;
            if n > 0 {
                idle = 0;
                let at = 2 * ((t - self.painted) << shift) as usize;
                let dst = &mut buf[at..at + 2 * n as usize];
                let (pos, entity) = (c.pos, c.entity);
                let sliding = (pitch != PITCH_NORM || compress != 0) && c.slot >= 0;
                match &sfx.data {
                    SfxData::I8(data) => {
                        let from = (pos.max(0) as usize).min(data.len());
                        if entity > 0 && matches!(c.channel, CHAN_VOICE | CHAN_STREAM) {
                            self.feed_mouth(entity, &data[from..], n as usize);
                        }
                        let gain = [8 * (left.min(255) >> 3), 8 * (right.min(255) >> 3)];
                        if sliding {
                            done = self.mix_sliding(i, data, dst, pitch, compress, gain);
                        } else {
                            add(
                                dst,
                                data[from..]
                                    .iter()
                                    .map(|&s| [gain[0] * i32::from(s), gain[1] * i32::from(s)]),
                            );
                            self.channels[i].pos += n;
                        }
                    }
                    // Pitch and time compression do nothing to 16 bit sounds.
                    SfxData::I16(data) => {
                        let from = (pos.max(0) as usize).min(data.len());
                        add(
                            dst,
                            data[from..].iter().map(|&s| {
                                [(i32::from(s) * left) >> 8, (i32::from(s) * right) >> 8]
                            }),
                        );
                        self.channels[i].pos += n;
                    }
                }
                t += n >> shift;
            } else {
                // A loop of no length would never let retail go on; end it.
                idle += 1;
                if idle > 64 {
                    self.free(i);
                    return;
                }
            }
            // Compared with the end read before the samples were mixed.
            if !done && t < end {
                continue;
            }
            if self.end_of_sound(i, &mut sfx, t) {
                return;
            }
        }
    }

    /// `VOX_FPaintPitchChannelFrom8Offs` (`0x10202000`): nearest-sample stepping, and the
    /// leaving out of part of each eighth of the word. `true` when the word is over.
    fn mix_sliding(
        &mut self,
        i: usize,
        data: &[i8],
        dst: &mut [i32],
        pitch: i32,
        compress: i32,
        gain: [i32; 2],
    ) -> bool {
        let c = &mut self.channels[i];
        let Some(w) = usize::try_from(c.slot)
            .ok()
            .and_then(|s| self.slots.get_mut(s))
            .and_then(|s| s.get_mut(c.word))
        else {
            return true;
        };
        let step = ((f64::from(pitch) / 100.0) as f32 * 256.0) as i32;
        if step <= 0 {
            return true;
        }
        let len = w.trimmed_len.min(data.len() as i32).min(SLIDE_LEN);
        let want = dst.len() / 2;
        let (mut n, mut frac) = (0usize, w.frac);
        let mut pos = frac >> 8;
        // The stored fraction is one step ahead of the position in here.
        frac += step;
        let mut put = |pos: i32, n: &mut usize| {
            let s = i32::from(data[pos as usize]);
            dst[2 * *n] = dst[2 * *n].wrapping_add(gain[0] * s);
            dst[2 * *n + 1] = dst[2 * *n + 1].wrapping_add(gain[1] * s);
            *n += 1;
        };
        // "Loud" is an unsigned comparison: every negative sample is.
        let loud = |pos: i32| data[pos as usize] as u8 > 2;
        let block = len / 8;
        if compress == 0 || block == 0 {
            while n < want && pos < len {
                put(pos, &mut n);
                pos = frac >> 8;
                frac += step;
            }
        } else {
            let skip = compress * block / 100;
            let mut rest = 0;
            'words: while n < want && pos < len {
                let offset = pos % block;
                if pos < skip || offset >= skip {
                    rest = block - offset;
                } else {
                    // Play on to a quiet sample, then jump over the part left out.
                    let mut k = 0;
                    while n < want && pos < len && k < 255 && loud(pos) {
                        put(pos, &mut n);
                        pos = frac >> 8;
                        frac += step;
                        k += 1;
                    }
                    if pos >= len || n >= want {
                        break;
                    }
                    'jump: loop {
                        let offset = pos % block;
                        if offset < skip {
                            frac += (skip - offset) << 8;
                            pos += skip - offset;
                        }
                        let mut k = 0;
                        while pos < len && k < 255 && loud(pos) {
                            k += 1;
                            pos = frac >> 8;
                            frac += step;
                        }
                        if pos >= len {
                            break 'jump;
                        }
                        if pos % block >= skip {
                            rest = block - pos % block;
                            break 'jump;
                        }
                    }
                }
                let run = ((rest << 8) / step) as usize;
                for _ in 0..run.min(want - n).max(1) {
                    if pos >= len {
                        break 'words;
                    }
                    put(pos, &mut n);
                    pos = frac >> 8;
                    frac += step;
                    if n >= want {
                        break 'words;
                    }
                }
            }
        }
        w.frac = frac - step;
        let at = frac >> 8;
        // Retail stores the position after the next one here and the fraction before it.
        c.end += n as i32 + c.pos - at;
        c.pos = at;
        pos >= len
    }

    // ---- voice ---------------------------------------------------------------------------

    /// Samples of a player's voice at 11025 Hz (`Voice_AssignChannel` `0x10234ad0`,
    /// `Voice_AddIncomingData` `0x10234670`). The game turns down with the first of them; the
    /// voice itself starts 0.2 s later.
    pub fn push_voice(&mut self, entity: i32, samples: &[i16]) {
        if samples.is_empty() {
            return;
        }
        let Some(v) = self.assign_voice(entity) else {
            return;
        };
        let s = &mut self.speakers[v];
        s.ring.extend(samples);
        let extra = s.ring.len().saturating_sub(VOICE_RING);
        s.ring.drain(..extra);
    }

    /// Every packet of a player takes or keeps its channel, even one without a sample.
    pub fn assign_voice(&mut self, entity: i32) -> Option<usize> {
        let known = self.speakers.iter().position(|s| s.entity == entity);
        let v = known.or_else(|| self.speakers.iter().position(|s| s.entity == -1))?;
        let s = &mut self.speakers[v];
        if known.is_none() {
            s.entity = entity;
            s.ring.clear();
            s.until_start = VOICE_START_DELAY;
            self.ducking = true;
        }
        s.starved = false;
        Some(v)
    }

    /// `voice_enable 0`: `Voice_Deinit` (hw.dll `0x10234f90`) ends every voice at once.
    pub fn stop_voices(&mut self) {
        for v in 0..VOICE_CHANNELS {
            if self.speakers[v].entity != -1 {
                self.stop_sound(self.view_entity, CHAN_NETWORK_VOICE + v as i32);
                self.end_speaker(v);
            }
        }
    }

    /// `Voice_Idle` (`0x10234f90`), once per frame before the frame's sound update.
    pub fn voice_idle(&mut self, dt: f32) {
        let mut talking = false;
        for v in 0..VOICE_CHANNELS {
            if self.speakers[v].entity == -1 {
                continue;
            }
            if self.speakers[v].starved {
                self.stop_sound(self.view_entity, CHAN_NETWORK_VOICE + v as i32);
                self.end_speaker(v);
                continue;
            }
            let before = self.speakers[v].until_start;
            self.speakers[v].until_start = before - dt;
            if before > 0.0 && before - dt <= 0.0 {
                self.start_voice(v);
            }
            talking = true;
        }
        if !talking {
            self.ducking = false;
        }
        self.update_duck(dt);
    }

    /// `VoiceSE_StartChannel` (`0x10233de0`): a full-volume sound on the view entity.
    fn start_voice(&mut self, v: usize) {
        self.speakers[v].carry = 0;
        let channel = CHAN_NETWORK_VOICE + v as i32;
        let Some(i) = self.pick(self.view_entity, channel) else {
            return;
        };
        if !self.channels[i].source.is_none() {
            self.free(i);
        }
        self.channels[i] = Channel {
            source: Source::Voice(v),
            entity: self.view_entity,
            channel,
            master_vol: 255,
            left: 255,
            right: 255,
            slot: -1,
            pitch: PITCH_NORM,
            end: self.painted + VOICE_LEN,
            ..Channel::EMPTY
        };
        self.reset_mouth(self.speakers[v].entity);
    }

    /// `0x10233c10`: the other sounds go down by `voice_overdrive` along half a cosine.
    fn update_duck(&mut self, dt: f32) {
        let fade = self.voice_overdrive_fade_time;
        if self.ducking {
            if self.duck_time == fade {
                return;
            }
            self.duck_time = fade.min(self.duck_time + dt);
        } else {
            if self.duck_time == 0.0 {
                return;
            }
            self.duck_time = (self.duck_time - dt).max(0.0);
        }
        let phase = f64::from(self.duck_time / fade) * std::f64::consts::PI;
        let curve = (0.5 - phase.cos() * 0.5) as f32;
        self.duck = curve * (self.voice_overdrive - 1.0) + 1.0;
    }

    /// `Voice_GetOutputData` (`0x102344b0`) and its doubling to 22050 Hz (`0x10233b40`). Voice
    /// joins after the room effects and is not turned down; `volume` applies to it.
    fn mix_voice(&mut self, i: usize, v: usize, buf: &mut [i32], to: i32) {
        let want = (to - self.painted) as usize;
        let fade_len = ((self.voice_fade_out_time * DMA_SPEED as f32) as i32).max(2);
        let s = &mut self.speakers[v];
        let mut pcm = std::mem::take(&mut self.voice_buf);
        pcm.clear();
        let got = want.min(s.ring.len());
        pcm.extend(s.ring.drain(..got));
        let left = s.ring.len() as i32;
        if left < fade_len {
            let got = got as i32;
            let first = (got + left - fade_len).max(0);
            let into = (fade_len - left - got).max(0);
            let step = 1.0 / (fade_len - 1) as f32;
            for k in 0..got - first {
                let p = &mut pcm[(first + k) as usize];
                *p = ((1.0 - (k + into) as f32 * step) * f32::from(*p)) as i32 as i16;
            }
        }
        pcm.resize(want, 0);
        if s.ring.is_empty() {
            s.starved = true;
        }
        let entity = s.entity;
        let (gain_l, gain_r) = (self.channels[i].left, self.channels[i].right);
        for (frame, &p) in buf.as_chunks_mut::<4>().0.iter_mut().zip(&pcm) {
            let mid = (i32::from(p) + i32::from(s.carry)) >> 1;
            s.carry = p;
            for (out, v) in frame
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip([mid, i32::from(p)])
            {
                out[0] = out[0].wrapping_add((v * gain_l) >> 8);
                out[1] = out[1].wrapping_add((v * gain_r) >> 8);
            }
        }
        // `SND_MoveMouth16` (`0x101fffa0`).
        if entity > 0 {
            let bytes: Vec<i8> = pcm.iter().map(|s| (s >> 8) as i8).collect();
            self.feed_mouth(entity, &bytes, bytes.len());
        }
        self.channels[i].pos += 2 * want as i32;
        self.voice_buf = pcm;
    }
}

fn add(dst: &mut [i32], src: impl Iterator<Item = [i32; 2]>) {
    for (frame, [l, r]) in dst.as_chunks_mut::<2>().0.iter_mut().zip(src) {
        frame[0] = frame[0].wrapping_add(l);
        frame[1] = frame[1].wrapping_add(r);
    }
}

#[cfg(test)]
mod tests {
    use cs_assets::test_maps::damage_any;

    use super::*;
    use crate::audio::sfx::load_sfx;
    use crate::audio::wav::{decode_wav, encode_test_wav_pcm16};

    fn start(pitch: i32, sfx: Sfx) -> SndMix {
        let mut mix = SndMix::new();
        let start = Start {
            entity: 3,
            channel: CHAN_VOICE,
            origin: Vec3::ZERO,
            volume: 1.0,
            attenuation: 0.0,
            flags: 0,
            pitch,
            stream: false,
        };
        mix.start_static(&start, &Sample::Sfx(Arc::new(sfx)));
        mix
    }

    /// The place in a pitched sound has 24 bits before its point: a sound of a quarter of an
    /// hour is longer.
    #[test]
    fn a_pitched_sound_of_any_length_ends() {
        let mut mix = start(
            255,
            Sfx {
                name: "long.wav".into(),
                loop_start: -1,
                speed: DMA_SPEED,
                data: SfxData::I8(vec![9; 9 << 20].into()),
            },
        );
        let channel = &mut mix.channels[FIRST_STATIC];
        (channel.pos, channel.end) = (7 << 20, 9 << 20);
        mix.slots[0][0].frac = 7 << 28;
        let mut out = Vec::new();
        for _ in 0..900 {
            let to = mix.painted() + PAINT_SIZE;
            mix.paint(to, &mut out);
            out.clear();
        }
        assert_eq!(mix.channels().count(), 0);
    }

    /// A file with a very low rate is stretched to the rate of the mixer.
    #[test]
    fn a_slow_sound_fills_no_memory() {
        let mut wav = encode_test_wav_pcm16(40, 1, &[0; 1 << 19], None, None);
        wav[34] = 8;
        let len = load_sfx("slow.wav", &wav, true, false).map_or(0, |sfx| sfx.len());
        assert!(len <= 1 << 26, "{len} samples");
    }

    /// A map or a server brings its own sounds.
    #[test]
    fn no_broken_sound_stops_the_mixer() {
        let samples: Vec<i16> = (0..900).map(|n| (n * 37 % 9000) as i16 - 4000).collect();
        let wide = encode_test_wav_pcm16(22_050, 1, &samples, Some(100), Some((50, 800)));
        // The same bytes as 8 bit samples.
        let mut narrow = encode_test_wav_pcm16(11_025, 1, &samples, Some(100), None);
        narrow[34] = 8;
        let (mut played, mut decoded) = (0, 0);
        for seed in 0..4000 {
            let whole = if seed % 2 == 0 { &wide } else { &narrow };
            let wav = damage_any(whole, seed);
            decoded += u32::from(decode_wav(&wav).is_ok());
            let Some(sfx) = load_sfx("x.wav", &wav, seed % 3 != 0, seed % 5 == 0) else {
                continue;
            };
            assert!(sfx.len() <= 1 << 20, "{seed}: {} samples", sfx.len());
            played += 1;
            let mut mix = start([100, 255, 1, 60][seed as usize / 2 % 4], sfx);
            let mut out = Vec::new();
            for _ in 0..4 {
                let to = mix.painted() + PAINT_SIZE;
                mix.paint(to, &mut out);
            }
        }
        println!("{played} played, {decoded} decoded of 4000");
        assert!(played > 400 && decoded > 400, "{played} {decoded}");
    }
}
