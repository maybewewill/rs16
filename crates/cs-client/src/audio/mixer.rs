//! The client's sound mixer: [`SndMix`] (retail's mixing, `hw.dll` build 10210) behind the
//! client's sound commands, plus the ring of painted samples the output device reads.
//!
//! Retail paints `_snd_mixahead` seconds past the play position once per frame, so a sound that
//! starts in a frame is heard about that much later. [`GoldSrcMixer::end_frame`] does the same,
//! and is the only place the mix-ahead is used.
//!
//! The device never waits for the client: after a frame longer than the mix-ahead it goes on around
//! the ring and repeats what was there 0.74 s before. What the mixer then paints for the time that
//! has passed is not heard, and with it the start of the sounds of that frame.

use std::collections::HashMap;
use std::sync::Arc;

use cs_clientcore::SoundCommand;
use cs_clientcore::sound::{SoundStart, chan};
use cs_vfs::Vfs;
use glam::Vec3;

use crate::audio::mouth::MouthTable;
use crate::audio::sentences::{SentenceTable, VoxWord};
use crate::audio::sfx::{DMA_SPEED, Sfx, load_sfx};
use crate::audio::snd_mix::{self, FIRST_STATIC, Sample, SndMix, Start, Word};

/// Rate of the mix, stereo. The device's own rate is reached after it.
pub const MIX_SAMPLE_RATE: u32 = snd_mix::OUTPUT_RATE;
pub const MAX_DYNAMIC_CHANNELS: usize = FIRST_STATIC - snd_mix::FIRST_DYNAMIC;
pub const MAX_STATIC_CHANNELS: usize = snd_mix::MAX_CHANNELS - FIRST_STATIC;
pub const SOUND_NOMINAL_CLIP_DIST: f32 = 1000.0;

pub const SND_FL_STOP: u16 = snd_mix::SND_STOP;
pub const SND_FL_CHANGE_VOL: u16 = snd_mix::SND_CHANGE_VOL;
pub const SND_FL_CHANGE_PITCH: u16 = snd_mix::SND_CHANGE_PITCH;

/// Channel of a radio message that names a plain file, 501 in retail (`0x10195a70`). A
/// [`SoundStart`] has room for one byte; the wire only uses 0 to 7.
pub const CHAN_RADIO_FILE: u8 = (RADIO_FILE_CHANNEL & 0xff) as u8;
const RADIO_FILE_CHANNEL: i32 = 501;

/// Channel of the console's `speak`, -1 in retail: any channel of the entity will do.
pub const CHAN_SPEAK: u8 = 255;

/// Output frames of retail's DirectSound buffer (hw.dll `0x10203180`: 0x10000 bytes).
const RING_FRAMES: i64 = 16_384;

#[derive(Debug, Clone, Copy)]
pub struct ListenerState {
    pub origin: Vec3,
    pub right: Vec3,
    pub local_entity: Option<u16>,
    pub waterlevel: u8,
}

impl Default for ListenerState {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            right: Vec3::Y,
            local_entity: None,
            waterlevel: 0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SoundFadeState {
    target_percent: f32,
    hold_sec: f32,
    fade_out_sec: f32,
    fade_in_sec: f32,
    elapsed: f32,
    active: bool,
}

impl SoundFadeState {
    pub fn trigger(&mut self, percent: u8, hold_time: u8, fade_out: u8, fade_in: u8) {
        self.target_percent = (f32::from(percent.min(100))) / 100.0;
        self.hold_sec = f32::from(hold_time);
        self.fade_out_sec = f32::from(fade_out);
        self.fade_in_sec = f32::from(fade_in);
        self.elapsed = 0.0;
        self.active = true;
    }

    pub fn step(&mut self, dt: f32) {
        if !self.active {
            return;
        }
        self.elapsed += dt.max(0.0);
        let total = self.fade_out_sec + self.hold_sec + self.fade_in_sec;
        if self.elapsed >= total {
            self.active = false;
        }
    }

    pub fn gain(&self) -> f32 {
        if !self.active {
            return 1.0;
        }
        let min_gain = (1.0 - self.target_percent).clamp(0.0, 1.0);
        if self.elapsed < self.fade_out_sec && self.fade_out_sec > 0.0 {
            let t = self.elapsed / self.fade_out_sec;
            return 1.0 + (min_gain - 1.0) * t;
        }
        let t_hold = self.elapsed - self.fade_out_sec;
        if t_hold < self.hold_sec {
            return min_gain;
        }
        let t_in = t_hold - self.hold_sec;
        if t_in < self.fade_in_sec && self.fade_in_sec > 0.0 {
            let t = t_in / self.fade_in_sec;
            return min_gain + (1.0 - min_gain) * t;
        }
        1.0
    }
}

/// Brush-model sound origin (`0x101fd050`): the middle of the entity's bounding box,
/// `origin + (mins + maxs) * 0.5`.
#[inline]
pub fn brush_model_sound_origin(origin: Vec3, mins: Vec3, maxs: Vec3) -> Vec3 {
    origin + (mins + maxs) * 0.5
}

pub struct GoldSrcMixer {
    mix: SndMix,
    sentences: SentenceTable,
    /// `None` for a file that is there but is no sound retail can play.
    wavs: HashMap<String, Option<Arc<Sfx>>>,
    listener: ListenerState,
    /// Where the entities are, sorted by number.
    entities: Vec<(u16, Vec3)>,
    /// The device's buffer, interleaved: frame `t` is at `t % RING_FRAMES`.
    ring: Vec<i16>,
    paint_buf: Vec<i16>,
    /// Output frames painted so far.
    painted: i64,
    /// Output frames the device has read.
    read: i64,
    /// The furthest play position seen, and the place in the ring and the turns `GetSoundtime`
    /// counted from it.
    play: i64,
    ring_pos: i64,
    turns: i64,
    /// Whether [`GoldSrcMixer::end_frame`] drives the voices, the placement and the painting.
    framed: bool,
    /// Another window has the focus.
    silent: bool,
    nosound: bool,
    snd_occlusion: bool,
    occlusion_factor: f32,
    lerping: bool,
    fade: SoundFadeState,
}

impl Default for GoldSrcMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl GoldSrcMixer {
    pub fn new() -> Self {
        Self {
            mix: SndMix::new(),
            sentences: SentenceTable::default(),
            wavs: HashMap::new(),
            listener: ListenerState::default(),
            entities: Vec::new(),
            ring: vec![0; 2 * RING_FRAMES as usize],
            paint_buf: Vec::new(),
            painted: 0,
            read: 0,
            play: 0,
            ring_pos: 0,
            turns: 0,
            framed: false,
            silent: false,
            nosound: false,
            snd_occlusion: false,
            occlusion_factor: 0.0,
            lerping: false,
            fade: SoundFadeState::default(),
        }
    }

    /// `mouthopen` per entity, written while mixing.
    pub fn mouth_table(&self) -> Arc<MouthTable> {
        self.mix.mouth_table()
    }

    // ---- settings ------------------------------------------------------------------------

    /// `snd_occlusion` and `s_occfactor` belong to other engines: they are kept and reported,
    /// and change nothing, as `hw.dll` never muffles a sound behind a wall.
    pub fn snd_occlusion(&self) -> bool {
        self.snd_occlusion
    }

    pub fn set_snd_occlusion(&mut self, enabled: bool) {
        self.snd_occlusion = enabled;
    }

    pub fn occlusion_factor(&self) -> f32 {
        self.occlusion_factor
    }

    pub fn set_occlusion_factor(&mut self, factor: f32) {
        if factor.is_finite() {
            self.occlusion_factor = factor.clamp(0.0, 0.9);
        }
    }

    pub fn room_off(&self) -> bool {
        self.mix.room_off
    }

    pub fn set_room_off(&mut self, off: bool) {
        self.mix.room_off = off;
    }

    /// `s_lerping` has no counterpart in retail and is only kept. `hisound` 0 mixes everything
    /// at 11025 Hz.
    pub fn set_resampling(&mut self, lerping: bool, hisound: bool) {
        self.lerping = lerping;
        if hisound != self.mix.hisound() {
            self.mix.set_hisound(hisound);
            self.wavs.clear();
        }
    }

    pub fn lerping(&self) -> bool {
        self.lerping
    }

    pub fn hisound(&self) -> bool {
        self.mix.hisound()
    }

    /// `volume`. (`suitvolume` is the game DLL's business.)
    pub fn set_volume(&mut self, volume: f32) {
        self.mix.volume = if volume.is_finite() { volume } else { 0.0 };
    }

    pub fn set_room_type(&mut self, rt: f32) {
        self.mix.room_type = rt;
    }

    /// `waterroom_type`: the preset while the listener is under water (retail default 14).
    pub fn set_water_room_type(&mut self, rt: f32) {
        self.mix.water_room_type = rt;
    }

    /// The `room_*` cvars while `room_type` is in effect.
    pub fn set_room_values(&mut self, room_type: f32, values: [f32; 9]) {
        self.mix.fx.set_values(room_type, values);
    }

    pub fn room_type(&self) -> usize {
        self.mix.room_type as usize
    }

    /// The preset in effect now (`waterroom_type` under water, else `room_type`).
    pub fn active_room_type(&self) -> usize {
        if self.mix.water_level > 2 {
            self.mix.water_room_type as usize
        } else {
            self.room_type()
        }
    }

    /// `nosound`: no dynamic sound starts; playing ones finish.
    pub fn set_nosound(&mut self, nosound: bool) {
        self.nosound = nosound;
    }

    pub fn nosound(&self) -> bool {
        self.nosound
    }

    /// `sys_timescale`: new sounds start at `(timescale + 1) / 2` times their pitch.
    pub fn set_timescale(&mut self, timescale: f32) {
        self.mix.timescale = if timescale.is_finite() && timescale > 0.0 {
            timescale
        } else {
            1.0
        };
    }

    /// `voice_overdrive`, `voice_overdrivefadetime` and `voice_fadeouttime`.
    pub fn set_voice_params(&mut self, overdrive: f32, fade_time: f32, fade_out: f32) {
        self.mix.voice_overdrive = overdrive;
        self.mix.voice_overdrive_fade_time = fade_time;
        self.mix.voice_fade_out_time = fade_out;
    }

    /// `svc_soundfade`. Retail does not apply it to the mix.
    pub fn trigger_fade(&mut self, percent: u8, hold_time: u8, fade_out: u8, fade_in: u8) {
        self.fade.trigger(percent, hold_time, fade_out, fade_in);
    }

    // ---- files ---------------------------------------------------------------------------

    pub fn set_sentences(&mut self, table: SentenceTable) {
        self.sentences = table;
    }

    pub fn sentences(&self) -> &SentenceTable {
        &self.sentences
    }

    pub fn insert_cached_wav(&mut self, path: &str, bytes: &[u8]) {
        let key = normalize_sound_path(path);
        let sfx = load_sfx(&key, bytes, self.hisound(), false).map(Arc::new);
        self.wavs.insert(key, sfx);
    }

    pub fn load_wav_arc_from_vfs(&mut self, vfs: Option<&Vfs>, path: &str) -> Option<Arc<Sfx>> {
        let key = normalize_sound_path(path);
        if let Some(cached) = self.wavs.get(&key) {
            return cached.clone();
        }
        // A file that is not there (yet) is never cached: FastDL may deliver it later. Only a file
        // that exists but does not decode is remembered as a failure.
        let bytes = vfs.and_then(|v| v.read_bytes(&key).ok())?;
        self.insert_cached_wav(path, &bytes);
        self.wavs[&key].clone()
    }

    // ---- state ---------------------------------------------------------------------------

    /// What `snd_show` prints: the two volumes and the name of every sound that can be heard, and
    /// how many there are (hw.dll `0x101fec50`).
    pub fn format_sound_list(&self) -> String {
        let mut out = String::new();
        let mut count = 0usize;
        for c in self.mix.channels() {
            if c.left != 0 || c.right != 0 {
                count += 1;
                // The original keeps the names without their folder.
                let name = c.name.strip_prefix("sound/").unwrap_or(&c.name);
                out.push_str(&format!("{:3} {:3} {name}\n", c.left, c.right));
            }
        }
        out.push_str(&format!("----({count})----\n"));
        out
    }

    fn channel(&self, entity: u16, channel: u8) -> Option<snd_mix::ChannelInfo> {
        self.mix
            .channels()
            .find(|c| c.entity == i32::from(entity) && c.channel == channel_id(channel))
    }

    pub fn channel_pitch(&self, entity: u16, channel: u8) -> Option<u8> {
        self.channel(entity, channel)
            .map(|c| c.pitch.clamp(0, 255) as u8)
    }

    /// Volume of the left and right side, 1.0 for 255.
    pub fn channel_gains(&self, entity: u16, channel: u8) -> Option<(f32, f32)> {
        self.channel(entity, channel)
            .map(|c| (c.left as f32 / 255.0, c.right as f32 / 255.0))
    }

    /// Dynamic and static channels in use.
    pub fn active_channel_counts(&self) -> (usize, usize) {
        let dynamic = self
            .mix
            .channels()
            .filter(|c| c.index < FIRST_STATIC)
            .count();
        (dynamic, self.mix.channels().count() - dynamic)
    }

    /// What the other sounds are divided by while somebody talks.
    pub fn voice_duck(&self) -> f32 {
        self.mix.duck()
    }

    // ---- sounds --------------------------------------------------------------------------

    pub fn stop_channel(&mut self, entity: u16, channel: u8) {
        self.mix.stop_sound(i32::from(entity), channel_id(channel));
    }

    /// Stops everything at once: what is painted but not heard yet turns silent too.
    pub fn stop_all(&mut self) {
        self.mix.stop_all();
        self.ring.fill(0);
    }

    /// Whether the window has the focus. Retail's sound buffer has no `DSBCAPS_GLOBALFOCUS`
    /// (hw.dll `0x10203180`), so it plays on unheard behind another window.
    pub fn set_focus(&mut self, focused: bool) {
        self.silent = !focused;
    }

    pub fn update_listener_and_entities(
        &mut self,
        listener: ListenerState,
        entity_positions: &HashMap<u16, Vec3>,
    ) {
        let mut sorted: Vec<(u16, Vec3)> =
            entity_positions.iter().map(|(&id, &at)| (id, at)).collect();
        sorted.sort_unstable_by_key(|&(id, _)| id);
        self.update_listener_and_sorted_entities(listener, sorted);
    }

    /// Where the listener and the entities are from now on. Playing sounds move with the next
    /// [`GoldSrcMixer::end_frame`], or at once when nobody calls that.
    pub fn update_listener_and_sorted_entities(
        &mut self,
        listener: ListenerState,
        entities: Vec<(u16, Vec3)>,
    ) {
        self.listener = listener;
        self.entities = entities;
        self.mix.view_entity = listener.local_entity.map_or(0, i32::from);
        if !self.framed {
            self.place();
        }
    }

    fn place(&mut self) {
        self.mix.listener_origin = self.listener.origin;
        self.mix.listener_right = self.listener.right;
        self.mix.water_level = self.listener.waterlevel;
        let entities = &self.entities;
        self.mix.spatialize_all(|e| origin_of(entities, e));
    }

    pub fn handle_sound_command(&mut self, vfs: Option<&Vfs>, cmd: &SoundCommand) {
        match cmd {
            SoundCommand::Stop { entity, channel } => self.stop_channel(*entity, *channel),
            SoundCommand::Fade {
                percent,
                hold_time,
                fade_out,
                fade_in,
            } => self.trigger_fade(*percent, *hold_time, *fade_out, *fade_in),
            SoundCommand::RoomType(rt) => self.set_room_type(f32::from(*rt)),
            SoundCommand::CdTrack { .. } => {}
            SoundCommand::Start(s) => self.start_sound(vfs, s, false),
            SoundCommand::Ambient(s) => self.start_sound(vfs, s, true),
        }
    }

    pub fn start_sound(&mut self, vfs: Option<&Vfs>, s: &SoundStart, is_static: bool) {
        let Some(name) = s.name.as_deref() else {
            return;
        };
        let words = is_sentence_name(s).then(|| self.sentences.resolve(name));
        let sample = resolve_sample(name, words, |path| self.load_wav_arc_from_vfs(vfs, path));
        self.start_sample(s, is_static, &sample);
    }

    /// Starts, alters or stops a loaded sound (`S_StartDynamicSound`, `S_StartStaticSound`).
    pub fn start_sample(&mut self, s: &SoundStart, is_static: bool, sample: &Sample) {
        let entity = i32::from(s.entity);
        // A sound on a known entity is there from the start, whatever origin came with it.
        let origin = if entity > 0 && entity != self.mix.view_entity {
            origin_of(&self.entities, entity).unwrap_or(s.origin)
        } else {
            s.origin
        };
        let start = Start {
            entity,
            channel: channel_id(s.channel),
            origin,
            volume: s.volume,
            attenuation: s.attenuation,
            flags: s.flags,
            pitch: i32::from(s.pitch),
            stream: s.name.as_deref().is_some_and(|n| n.starts_with('*')),
        };
        if is_static || s.channel == chan::STATIC {
            self.mix.start_static(&start, sample);
        } else if !self.nosound {
            self.mix.start_dynamic(&start, sample);
        }
    }

    /// One packet of the voice of player `slot` (0-based), at 11025 Hz.
    pub fn push_voice(&mut self, slot: u8, pcm: &[i16]) {
        let entity = i32::from(slot) + 1;
        if self.mix.assign_voice(entity).is_some() {
            self.mix.push_voice(entity, pcm);
        }
    }

    /// `voice_enable 0`.
    pub fn stop_voices(&mut self) {
        self.mix.stop_voices();
    }

    // ---- time ----------------------------------------------------------------------------

    fn paint(&mut self, units: i64) {
        self.paint_buf.clear();
        let end = self.mix.painted().saturating_add(units as i32);
        self.mix.paint(end, &mut self.paint_buf);
        for frame in self.paint_buf.as_chunks::<2>().0 {
            let at = 2 * self.painted.rem_euclid(RING_FRAMES) as usize;
            self.ring[at..at + 2].copy_from_slice(frame);
            self.painted += 1;
        }
    }

    /// The end of a client frame of `dt` seconds (`Voice_Idle`, then `S_Update` `0x101fec50`):
    /// places every sound and paints up to `mix_ahead` seconds (`_snd_mixahead`) past the play
    /// position. That position is `lag` seconds before what has been read: the frame's age when
    /// this runs, and what the device still holds.
    pub fn end_frame(&mut self, dt: f32, mix_ahead: f32, lag: f64) {
        self.mix.voice_idle(dt);
        self.place();
        if !self.framed {
            self.framed = true;
            self.turns = self.read.div_euclid(RING_FRAMES);
        }
        // `GetSoundtime`: only the place in the ring is known, so a frame longer than a whole
        // turn loses it.
        let play = self.read - (lag * f64::from(MIX_SAMPLE_RATE)) as i64;
        self.play = self.play.max(play);
        let pos = self.play.rem_euclid(RING_FRAMES);
        if pos < self.ring_pos {
            self.turns += 1;
        }
        self.ring_pos = pos;
        let sound_time = self.turns * RING_FRAMES + pos;
        let end = (sound_time as f32 + MIX_SAMPLE_RATE as f32 * mix_ahead) as i64;
        let end = end.min(sound_time + RING_FRAMES);
        // Time counts pairs of output frames.
        let units = end.div_euclid(2) - self.painted.div_euclid(2);
        if units > 0 {
            self.paint(units);
        }
    }

    /// Reads the next samples, interleaved stereo at [`MIX_SAMPLE_RATE`]: whatever the ring has,
    /// painted in time or not. Without client frames they are painted here.
    pub fn read_frames(&mut self, out: &mut [i16]) {
        // In pieces that fit the ring, whatever the block.
        for piece in out.chunks_mut(RING_FRAMES as usize) {
            let frames = piece.len() as i64 / 2;
            if !self.framed {
                let units = (self.read + frames - self.painted + 1).div_euclid(2);
                if units > 0 {
                    self.mix.voice_idle(units as f32 / DMA_SPEED as f32);
                    self.place();
                    self.paint(units);
                }
            }
            for frame in piece.as_chunks_mut::<2>().0 {
                let at = 2 * self.read.rem_euclid(RING_FRAMES) as usize;
                frame.copy_from_slice(&self.ring[at..at + 2]);
                self.read += 1;
            }
        }
        if self.silent {
            out.fill(0);
        }
    }

    /// [`GoldSrcMixer::read_frames`] as floats, 1.0 for 32768.
    pub fn mix_frames(&mut self, out_stereo_interleaved: &mut [f32]) {
        let mut pcm = vec![0i16; out_stereo_interleaved.len()];
        self.read_frames(&mut pcm);
        for (o, s) in out_stereo_interleaved.iter_mut().zip(pcm) {
            *o = f32::from(s) / 32_768.0;
        }
    }
}

fn channel_id(channel: u8) -> i32 {
    match channel {
        CHAN_RADIO_FILE => RADIO_FILE_CHANNEL,
        CHAN_SPEAK => -1,
        _ => i32::from(channel),
    }
}

fn origin_of(entities: &[(u16, Vec3)], entity: i32) -> Option<Vec3> {
    let entity = u16::try_from(entity).ok()?;
    let i = entities.binary_search_by_key(&entity, |e| e.0).ok()?;
    Some(entities[i].1)
}

/// Whether the name is that of a sentence rather than a file.
pub fn is_sentence_name(s: &SoundStart) -> bool {
    s.is_sentence()
        || s.name
            .as_deref()
            .is_some_and(|n| n.starts_with(['!', '#', '%']))
}

/// The sample behind a name. `words` is `Some` for a sentence, `Some(None)` for an unknown one.
pub fn resolve_sample(
    name: &str,
    words: Option<Option<Vec<VoxWord>>>,
    mut load: impl FnMut(&str) -> Option<Arc<Sfx>>,
) -> Sample {
    let missing = |sentence| Sample::Missing {
        name: normalize_sound_path(name).into(),
        sentence,
    };
    match words {
        Some(Some(words)) => Sample::Sentence(
            words
                .iter()
                .map(|w| Word::from_vox(w, load(&w.path)))
                .collect(),
        ),
        Some(None) => missing(true),
        None => load(name).map_or_else(|| missing(false), Sample::Sfx),
    }
}

/// Left and right volume of a sound (`SND_Spatialize`, `0x101fd050`) before the mixer cuts them
/// to whole 255ths: full on the listener's entity, else a straight line down to silence at
/// `1000 / attenuation` units, and all to one side for a source at the side.
pub fn snd_spatialize(
    listener: &ListenerState,
    entity: u16,
    origin: Vec3,
    master_vol: f32,
    attenuation: f32,
) -> (f32, f32) {
    if listener.local_entity == Some(entity) {
        return (master_vol, master_vol);
    }
    let to = origin - listener.origin;
    let gain = 1.0 - to.length() * attenuation / SOUND_NOMINAL_CLIP_DIST;
    let dot = to.normalize_or_zero().dot(listener.right);
    let side = |scale: f32| (scale * gain * master_vol).max(0.0);
    (side(1.0 - dot), side(1.0 + dot))
}

/// How far away a sound can be heard at most: from there on [`snd_spatialize`], cut to whole
/// 255ths, gives nothing for the nearer ear of a listener who has it at their side. The volume
/// changes little about it. Without attenuation there is no end.
pub fn hearing_distance(volume: f32, attenuation: f32) -> f32 {
    let volume = ((volume * 255.0) as i32).min(255) as f32;
    if volume < 1.0 {
        return 0.0;
    }
    if attenuation <= 0.0 {
        return f32::INFINITY;
    }
    (1.0 - 0.5 / volume) * SOUND_NOMINAL_CLIP_DIST / attenuation
}

pub fn normalize_sound_path(rel: &str) -> String {
    let lower = rel.trim().replace('\\', "/").to_ascii_lowercase();
    let trimmed = lower.trim_start_matches(['/', '*']);
    if trimmed.starts_with("sound/") {
        trimmed.to_string()
    } else {
        format!("sound/{trimmed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::encode_test_wav_pcm16;
    use cs_clientcore::sound::PITCH_NORM;

    fn sine_wav(sample_rate: u32, freq_hz: f32, frames: usize, amp: f32) -> Vec<u8> {
        let pcm: Vec<i16> = (0..frames)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                let s = (2.0 * std::f32::consts::PI * freq_hz * t).sin() * amp;
                (s.clamp(-1.0, 1.0) * 32_767.0).round() as i16
            })
            .collect();
        encode_test_wav_pcm16(sample_rate, 1, &pcm, None, None)
    }

    /// An unsigned 8-bit mono WAV (what the retail lip-sync reads).
    fn sine_wav8(sample_rate: u32, freq_hz: f32, frames: usize, amp: f32) -> Vec<u8> {
        let pcm: Vec<u8> = (0..frames)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                let s = (2.0 * std::f32::consts::PI * freq_hz * t).sin() * amp;
                (128.0 + s.clamp(-1.0, 1.0) * 127.0).round() as u8
            })
            .collect();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(&pcm);
        out
    }

    fn start_2d(m: &mut GoldSrcMixer, entity: u16, channel: u8, wav: &[u8], vol: f32, pitch: u8) {
        let name = format!("{entity}.wav");
        m.insert_cached_wav(&name, wav);
        let s = SoundStart::by_name(&name, entity, channel, Vec3::ZERO, vol, 0.0, pitch);
        m.start_sound(None, &s, false);
    }

    /// `level` for `frames` samples, 16-bit.
    fn dc_wav(frames: usize, level: i16) -> Vec<u8> {
        encode_test_wav_pcm16(22_050, 1, &vec![level; frames], None, None)
    }

    fn on_view_entity(name: &str) -> SoundStart {
        SoundStart::by_name(name, 1, chan::AUTO, Vec3::ZERO, 1.0, 1.0, PITCH_NORM)
    }

    fn listener() -> ListenerState {
        ListenerState {
            origin: Vec3::ZERO,
            right: Vec3::Y,
            local_entity: Some(1),
            waterlevel: 0,
        }
    }

    /// A mixer of a client that ends its frames, with `a.wav` a constant.
    fn framed_mixer() -> GoldSrcMixer {
        let mut m = GoldSrcMixer::new();
        m.set_volume(1.0);
        m.set_room_off(true);
        m.insert_cached_wav("a.wav", &dc_wav(22_050, 8_000));
        m.update_listener_and_entities(listener(), &HashMap::new());
        m
    }

    /// Output frames from the start of the sound's client frame to its first sample, at `fps`.
    fn start_delay(mix_ahead: f32, fps: usize) -> usize {
        let mut m = framed_mixer();
        let step = MIX_SAMPLE_RATE as usize / fps;
        let dt = 1.0 / fps as f32;
        let mut heard = Vec::new();
        for frame in 0..120 {
            if frame == 20 {
                m.start_sound(None, &on_view_entity("a.wav"), false);
            }
            m.end_frame(dt, mix_ahead, 0.0);
            let mut out = vec![0i16; step * 2];
            m.read_frames(&mut out);
            heard.extend(out);
        }
        heard.iter().position(|&s| s != 0).expect("heard") / 2 - 20 * step
    }

    #[test]
    fn a_sound_starts_where_the_last_frame_stopped_painting() {
        // 0.1 s are 2205 frames, cut to whole pairs; the frame before painted from 220 earlier.
        assert_eq!(start_delay(0.1, 100), 2_204 - 220);
        assert_eq!(start_delay(0.1, 50), 2_204 - 441 + 1);
        // The cvar turns it down.
        assert_eq!(start_delay(0.05, 100), 1_102 - 220);
        // Without any the device is past what is painted: heard one turn of the ring later.
        assert_eq!(start_delay(0.0, 100), RING_FRAMES as usize - 220);
    }

    #[test]
    fn the_play_position_is_what_is_heard_not_what_the_device_has_read() {
        let mut m = framed_mixer();
        let mut out = vec![0i16; 2 * 4_410];
        m.read_frames(&mut out);
        // 0.03 s of the read samples are still to be played.
        m.end_frame(0.01, 0.1, 0.03);
        assert_eq!(m.painted - m.read, 2_205 - 661);
        // A second frame at the same position has nothing to add.
        m.end_frame(0.01, 0.1, 0.03);
        assert_eq!(m.painted - m.read, 2_205 - 661);
    }

    /// The next `frames` output frames, left side.
    fn hear(m: &mut GoldSrcMixer, frames: usize) -> Vec<i16> {
        let mut out = vec![0i16; 2 * frames];
        m.read_frames(&mut out);
        out.chunks(2).map(|f| f[0]).collect()
    }

    /// A mixer 80 frames of 10 ms into the ramp `ramp.wav`: every sample tells its time.
    fn ramp_mixer() -> (GoldSrcMixer, Vec<i16>) {
        let mut m = framed_mixer();
        let ramp: Vec<i16> = (0..44_100).map(|i| (1 + i / 2) as i16).collect();
        let ramp = encode_test_wav_pcm16(22_050, 1, &ramp, None, None);
        m.insert_cached_wav("ramp.wav", &ramp);
        m.end_frame(0.01, 0.1, 0.0);
        m.start_sound(None, &on_view_entity("ramp.wav"), false);
        let mut heard = Vec::new();
        for _ in 0..80 {
            heard.extend(hear(&mut m, 220));
            m.end_frame(0.01, 0.1, 0.0);
        }
        (m, heard)
    }

    #[test]
    fn a_long_frame_repeats_the_ring_and_skips_the_time_that_passed() {
        // hw.dll `0x101fec50` has no `if (paintedtime < soundtime)` of its ancestors. The test
        // before had the device wait for the mixer, which repeats and skips nothing.
        let (mut m, mut heard) = ramp_mixer();
        let (mut twin, mut steady) = ramp_mixer();
        let before = heard.len();
        // One frame of 0.3 s against thirty of 10 ms.
        heard.extend(hear(&mut m, 6_600));
        m.end_frame(0.3, 0.1, 0.0);
        heard.extend(hear(&mut m, 1_000));
        for _ in 0..35 {
            steady.extend(hear(&mut twin, 220));
            twin.end_frame(0.01, 0.1, 0.0);
        }
        let ring = RING_FRAMES as usize;
        let ahead = before + 2_204;
        assert_eq!(heard[..ahead], steady[..ahead], "the mix-ahead is heard");
        assert_eq!(
            heard[ahead..before + 6_600],
            heard[ahead - ring..before + 6_600 - ring]
        );
        assert_ne!(heard[ahead..before + 6_600], steady[ahead..before + 6_600]);
        let after = before + 6_600;
        assert_eq!(heard[after..after + 1_000], steady[after..after + 1_000]);
    }

    #[test]
    fn a_sound_of_the_frame_after_a_hitch_has_lost_its_start() {
        let mut m = framed_mixer();
        m.end_frame(0.01, 0.1, 0.0);
        hear(&mut m, 6_615);
        // Its start lies where painting stopped, 4411 frames before what plays now.
        m.start_sound(None, &on_view_entity("a.wav"), false);
        m.end_frame(0.3, 0.1, 0.0);
        let heard = hear(&mut m, 2_000);
        assert!(heard.iter().all(|&s| s != 0));
        let sfx_frames = 22_050 - 4_411 - 2_000;
        let mut left = 0;
        for _ in 0..100 {
            m.end_frame(0.01, 0.1, 0.0);
            left += hear(&mut m, 220).iter().filter(|&&s| s != 0).count();
        }
        assert!(left.abs_diff(sfx_frames) <= 4, "{left} of {sfx_frames}");
    }

    #[test]
    fn a_frame_longer_than_the_ring_loses_whole_turns() {
        let mut m = framed_mixer();
        m.end_frame(0.01, 0.1, 0.0);
        hear(&mut m, 22_050);
        m.end_frame(1.0, 0.1, 0.0);
        assert_eq!(m.painted, (22_050 - RING_FRAMES + 2_205) / 2 * 2);
    }

    #[test]
    fn behind_another_window_the_sound_goes_on_unheard() {
        let (mut m, _) = ramp_mixer();
        let (mut twin, _) = ramp_mixer();
        m.set_focus(false);
        assert!(hear(&mut m, 500).iter().all(|&s| s == 0));
        hear(&mut twin, 500);
        m.set_focus(true);
        assert_eq!(hear(&mut m, 500), hear(&mut twin, 500));
    }

    #[test]
    fn stopsound_silences_what_is_already_painted() {
        let mut m = framed_mixer();
        m.start_sound(None, &on_view_entity("a.wav"), false);
        m.end_frame(0.01, 0.1, 0.0);
        m.stop_all();
        let mut out = vec![1i16; 2 * 1_000];
        m.read_frames(&mut out);
        assert!(out.iter().all(|&s| s == 0));
    }

    #[test]
    fn a_missing_file_still_cuts_the_channel_it_was_meant_for() {
        let mut m = framed_mixer();
        let mut s = on_view_entity("a.wav");
        s.channel = chan::ITEM;
        m.start_sound(None, &s, false);
        assert_eq!(m.active_channel_counts(), (1, 0));
        s.name = Some("not/there.wav".into());
        m.start_sound(None, &s, false);
        assert_eq!(m.active_channel_counts(), (0, 0));
    }

    #[test]
    fn a_sound_on_a_known_entity_starts_at_the_entity() {
        let mut m = framed_mixer();
        m.update_listener_and_entities(listener(), &HashMap::from([(9, Vec3::X * 500.0)]));
        let s = SoundStart::by_name("a.wav", 9, chan::BODY, Vec3::ZERO, 1.0, 1.0, PITCH_NORM);
        m.start_sound(None, &s, false);
        let (l, r) = m.channel_gains(9, chan::BODY).expect("playing");
        assert!((l - 0.5).abs() < 0.01 && (r - 0.5).abs() < 0.01, "{l} {r}");
    }

    #[test]
    fn a_sound_is_heard_up_to_its_hearing_distance() {
        for (volume, attenuation) in [(1.0, 0.8), (0.35, 0.8), (1.0, 0.28), (0.02, 2.0)] {
            let reach = hearing_distance(volume, attenuation);
            let heard = |distance: f32| {
                let mut m = GoldSrcMixer::new();
                m.insert_cached_wav("a.wav", &dc_wav(22_050, 8_000));
                // At the side, where it is loudest.
                let ears = ListenerState {
                    right: Vec3::Y,
                    ..listener()
                };
                let at = ears.origin + Vec3::Y * distance;
                m.update_listener_and_entities(ears, &HashMap::from([(9, at)]));
                let s = SoundStart::by_name(
                    "a.wav",
                    9,
                    chan::BODY,
                    at,
                    volume,
                    attenuation,
                    PITCH_NORM,
                );
                m.start_sound(None, &s, false);
                m.channel_gains(9, chan::BODY)
                    .is_some_and(|(l, r)| l + r > 0.0)
            };
            assert!(heard(reach - 1.0), "{volume} {attenuation} {reach}");
            assert!(!heard(reach + 1.0), "{volume} {attenuation} {reach}");
        }
        assert_eq!(hearing_distance(0.003, 0.8), 0.0);
        assert_eq!(hearing_distance(f32::NAN, 0.8), 0.0);
        assert_eq!(hearing_distance(1.0, 0.0), f32::INFINITY);
    }

    #[test]
    fn the_radio_file_channel_is_501_and_speak_takes_any() {
        assert_eq!(channel_id(CHAN_RADIO_FILE), 501);
        assert_eq!(channel_id(CHAN_SPEAK), -1);
        assert_eq!(channel_id(chan::STATIC), 6);
    }

    #[test]
    fn the_game_is_halved_while_somebody_talks_and_voice_obeys_volume() {
        // The game sound alone, then under a silent voice.
        let mut m = framed_mixer();
        m.insert_cached_wav("a.wav", &dc_wav(60_000, 8_000));
        m.start_sound(None, &on_view_entity("a.wav"), false);
        let mut out = vec![0i16; 2 * 100];
        m.read_frames(&mut out);
        let alone = i32::from(out[198]);
        for _ in 0..100 {
            m.push_voice(4, &[0; 110]);
            m.end_frame(0.01, 0.1, 0.0);
            m.read_frames(&mut vec![0i16; 2 * 220]);
        }
        assert_eq!(m.voice_duck(), 2.0);
        m.read_frames(&mut out);
        let under = i32::from(out[198]);
        assert!((under * 2 - alone).abs() < alone / 50, "{under} of {alone}");

        let voice = |volume: f32| {
            let mut m = framed_mixer();
            m.set_volume(volume);
            let mut peak = 0;
            for _ in 0..60 {
                m.push_voice(4, &[8_192; 110]);
                m.end_frame(0.01, 0.1, 0.0);
                let mut out = vec![0i16; 2 * 220];
                m.read_frames(&mut out);
                peak = peak.max(out.iter().map(|s| i32::from(*s).abs()).max().unwrap());
            }
            peak
        };
        let (full, half) = (voice(1.0), voice(0.5));
        assert!(full > 4_000, "{full}");
        assert!((half * 2 - full).abs() < full / 20, "{half} of {full}");
    }

    #[test]
    fn defaults_are_unmuffled_and_dry_waveform() {
        let wav = sine_wav(22_050, 4_000.0, 2_205, 0.6);

        let mut mixer_wall = GoldSrcMixer::new();
        let mut mixer_open = GoldSrcMixer::new();
        assert!(
            !mixer_wall.snd_occlusion(),
            "snd_occlusion must default to false (0)"
        );
        assert_eq!(mixer_wall.occlusion_factor(), 0.0);
        assert_eq!(
            mixer_wall.room_type(),
            0,
            "room_type must default to 0 (dry)"
        );
        assert!(!mixer_wall.room_off());

        let listener = ListenerState {
            origin: Vec3::ZERO,
            right: Vec3::Y,
            local_entity: Some(1),
            waterlevel: 0,
        };
        for m in [&mut mixer_wall, &mut mixer_open] {
            m.set_volume(1.0);
            m.insert_cached_wav("weapons/ak47-1.wav", &wav);
            m.update_listener_and_entities(listener, &HashMap::new());
        }

        let shot = SoundStart::by_name(
            "weapons/ak47-1.wav",
            7,
            chan::WEAPON,
            Vec3::new(300.0, 0.0, 0.0),
            0.8,
            0.8,
            PITCH_NORM,
        );
        // The one with the other engines' occlusion cvars set sounds the same.
        mixer_wall.set_snd_occlusion(true);
        mixer_wall.set_occlusion_factor(0.5);
        mixer_wall.start_sound(None, &shot, false);
        mixer_open.start_sound(None, &shot, false);

        // Mix past the 100 ms sample to also prove room_type = 0 leaves zero reverb tail.
        let mut out_wall = vec![0.0f32; (MIX_SAMPLE_RATE as usize / 5) * 2];
        let mut out_open = vec![0.0f32; (MIX_SAMPLE_RATE as usize / 5) * 2];
        mixer_wall.mix_frames(&mut out_wall);
        mixer_open.mix_frames(&mut out_open);

        let max_diff = out_wall
            .iter()
            .zip(out_open.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert_eq!(max_diff, 0.0, "snd_occlusion must not change the sound");
        let tail_start = (MIX_SAMPLE_RATE as usize * 3 / 20) * 2;
        let tail_peak = out_open[tail_start..]
            .iter()
            .map(|s| s.abs())
            .fold(0.0f32, f32::max);
        assert_eq!(
            tail_peak, 0.0,
            "default room_type=0 must be 100% dry with zero tail"
        );
    }

    #[test]
    fn gap_131_hisound_0_keeps_every_other_sample() {
        let pcm: Vec<i16> = (0..8_000).map(|i| (i * 4 + (i % 2) * 400) as i16).collect();
        let wav = encode_test_wav_pcm16(22_050, 1, &pcm, None, None);
        let play = |hisound: bool| {
            let mut m = framed_mixer();
            m.set_resampling(false, hisound);
            m.insert_cached_wav("ramp.wav", &wav);
            m.start_sound(None, &on_view_entity("ramp.wav"), false);
            let mut out = vec![0i16; 2 * 4_000];
            m.read_frames(&mut out);
            out.chunks(2).map(|f| f[0]).collect::<Vec<_>>()
        };
        let (lo, hi) = (play(false), play(true));
        // The wobble between even and odd samples needs 22050 Hz; without it only the straight
        // line between the kept samples is left.
        let wobble = |v: &[i16]| {
            let bend = |w: &[i16]| (i32::from(w[0]) + i32::from(w[2]) - 2 * i32::from(w[1])).abs();
            v[100..3_900].windows(3).map(bend).max().unwrap()
        };
        assert!(wobble(&lo) <= 8, "11025 Hz: {}", wobble(&lo));
        assert!(wobble(&hi) > 700, "22050 Hz: {}", wobble(&hi));
        // Both run at the speed of the recording.
        assert!(
            (lo[3_990] - hi[3_990]).abs() < 432,
            "{} {}",
            lo[3_990],
            hi[3_990]
        );
    }

    #[test]
    fn snd_spatialize_local_centered_and_remote_linear_1000u_pan() {
        let listener = ListenerState {
            origin: Vec3::new(100.0, 200.0, 64.0),
            right: Vec3::new(0.0, -1.0, 0.0), // GoldSrc yaw=0 facing +X -> right is -Y
            local_entity: Some(1),
            waterlevel: 0,
        };

        // 1. Local entity: exact centered `left == right == vol` regardless of offset or angle.
        for origin in [
            Vec3::new(900.0, -900.0, 500.0),
            Vec3::new(-5000.0, 4000.0, -200.0),
            Vec3::new(100.0, 150.0, 64.0),
        ] {
            let (l, r) = snd_spatialize(&listener, 1, origin, 0.75, 0.8);
            assert_eq!(
                (l, r),
                (0.75, 0.75),
                "local entity must be centered at {origin:?}"
            );
        }

        // 2. Without attenuation distance does not matter, but the side still does.
        let (l2d, r2d) = snd_spatialize(&listener, 5, Vec3::new(100.0, -500.0, 64.0), 0.6, 0.0);
        assert!(l2d.abs() < 1e-5 && (r2d - 1.2).abs() < 1e-5, "{l2d} {r2d}");

        // 3. Remote entity straight ahead (`dot == 0.0`): exact linear `1000.0` nominal clip dist.
        for (dist, attn, expected) in [
            (0.0f32, 1.0f32, 1.0f32),
            (250.0, 1.0, 0.75),
            (500.0, 1.0, 0.50),
            (1000.0, 1.0, 0.0),
            (1200.0, 1.0, 0.0),
            (500.0, 0.8, 0.60),
        ] {
            let pos = listener.origin + Vec3::new(dist, 0.0, 0.0);
            let (l, r) = snd_spatialize(&listener, 2, pos, 1.0, attn);
            assert!(
                (l - expected).abs() < 1e-5 && (r - expected).abs() < 1e-5,
                "dist={dist} attn={attn}: got ({l}, {r}), expected {expected}"
            );
        }

        // 4. Remote entity directly to listener's right (-Y) vs left (+Y) at 500u, attn=1.0, vol=0.5.
        let right_pos = listener.origin + Vec3::new(0.0, -500.0, 0.0);
        let (lr, rr) = snd_spatialize(&listener, 3, right_pos, 0.5, 1.0);
        assert!(
            (lr - 0.0).abs() < 1e-5 && (rr - 0.5).abs() < 1e-5,
            "right ear: ({lr}, {rr})"
        );

        let left_pos = listener.origin + Vec3::new(0.0, 500.0, 0.0);
        let (ll, rl) = snd_spatialize(&listener, 4, left_pos, 0.5, 1.0);
        assert!(
            (ll - 0.5).abs() < 1e-5 && (rl - 0.0).abs() < 1e-5,
            "left ear: ({ll}, {rl})"
        );

        // A close source at the side is louder than 1.0 in that ear, which retail does not cut.
        let near_right = listener.origin + Vec3::new(0.0, -100.0, 0.0);
        let (ln, rn) = snd_spatialize(&listener, 6, near_right, 1.0, 0.8);
        assert!(ln.abs() < 1e-5 && (rn - 1.84).abs() < 1e-5, "{ln} {rn}");
    }

    #[test]
    fn zero_pitch_drift_across_20_consecutive_pitch_norm_shots() {
        let wav = sine_wav(22_050, 660.0, 2_205, 0.5);
        let mut mixer = GoldSrcMixer::new();
        mixer.set_volume(1.0);
        mixer.insert_cached_wav("weapons/ak47-1.wav", &wav);

        // Fire 20 overlapping dynamic shots on CHAN_AUTO: every single slot must keep exact 1.0x pitch.
        for i in 0..20u16 {
            let s = SoundStart::by_name(
                "weapons/ak47-1.wav",
                10 + i,
                chan::AUTO,
                Vec3::ZERO,
                0.8,
                0.0,
                PITCH_NORM,
            );
            mixer.start_sound(None, &s, false);
            assert_eq!(mixer.channel_pitch(10 + i, chan::AUTO), Some(PITCH_NORM));
        }
        assert_eq!(mixer.active_channel_counts().0, 20);

        // Compare rendered waveform of shot #1 vs shot #20 played consecutively: bit-exact match.
        mixer.stop_all();
        let mut first_pcm = vec![0.0f32; 1024 * 2];
        let mut last_pcm = vec![0.0f32; 1024 * 2];
        for i in 0..20 {
            let s = SoundStart::by_name(
                "weapons/ak47-1.wav",
                1,
                chan::WEAPON,
                Vec3::ZERO,
                0.8,
                0.0,
                PITCH_NORM,
            );
            mixer.start_sound(None, &s, false);
            let mut tmp = vec![0.0f32; 1024 * 2];
            mixer.mix_frames(&mut tmp);
            if i == 0 {
                first_pcm = tmp;
            } else if i == 19 {
                last_pcm = tmp;
            }
        }
        assert_eq!(
            first_pcm, last_pcm,
            "20 consecutive PITCH_NORM shots must have zero pitch drift"
        );
    }

    #[test]
    fn a_sound_replaces_the_one_on_its_entity_and_channel_except_auto() {
        let wav = sine_wav(22_050, 440.0, 11_025, 0.5);
        let mut mixer = GoldSrcMixer::new();
        mixer.set_volume(1.0);
        mixer.update_listener_and_entities(listener(), &HashMap::new());
        for name in [
            "weapons/ak47-1.wav",
            "weapons/ak47-2.wav",
            "weapons/ak47_clipout.wav",
            "weapons/ak47_clipin.wav",
            "weapons/ak47_boltpull.wav",
            "ambience/wind1.wav",
            "ambience/wind2.wav",
        ] {
            mixer.insert_cached_wav(name, &wav);
        }

        // Firing on (ent=1, CHAN_WEAPON) replaces previous (ent=1, CHAN_WEAPON).
        mixer.start_sound(
            None,
            &SoundStart::by_name(
                "weapons/ak47-1.wav",
                1,
                chan::WEAPON,
                Vec3::ZERO,
                0.9,
                0.0,
                100,
            ),
            false,
        );
        mixer.start_sound(
            None,
            &SoundStart::by_name(
                "weapons/ak47-2.wav",
                1,
                chan::WEAPON,
                Vec3::ZERO,
                0.7,
                0.0,
                100,
            ),
            false,
        );
        assert_eq!(mixer.active_channel_counts(), (1, 0));
        assert_eq!(
            mixer.channel_gains(1, chan::WEAPON),
            Some((178.0 / 255.0, 178.0 / 255.0))
        );

        // Sounds on CHAN_ITEM cut each other, not CHAN_WEAPON.
        for reload in [
            "weapons/ak47_clipout.wav",
            "weapons/ak47_clipin.wav",
            "weapons/ak47_boltpull.wav",
        ] {
            mixer.start_sound(
                None,
                &SoundStart::by_name(reload, 1, chan::ITEM, Vec3::ZERO, 0.8, 0.0, 100),
                false,
            );
        }
        assert_eq!(mixer.active_channel_counts(), (2, 0));

        // CHAN_AUTO layers freely without replacing anything.
        mixer.start_sound(
            None,
            &SoundStart::by_name(
                "weapons/ak47_clipout.wav",
                1,
                chan::AUTO,
                Vec3::ZERO,
                0.8,
                0.0,
                100,
            ),
            false,
        );
        mixer.start_sound(
            None,
            &SoundStart::by_name(
                "weapons/ak47_clipin.wav",
                1,
                chan::AUTO,
                Vec3::ZERO,
                0.8,
                0.0,
                100,
            ),
            false,
        );
        assert_eq!(mixer.active_channel_counts(), (4, 0));

        // Static world ambient sounds on entity 0 at distinct origins layer cleanly.
        mixer.start_sound(
            None,
            &SoundStart::by_name(
                "ambience/wind1.wav",
                0,
                chan::STATIC,
                Vec3::new(100.0, 0.0, 0.0),
                0.5,
                0.8,
                100,
            ),
            true,
        );
        mixer.start_sound(
            None,
            &SoundStart::by_name(
                "ambience/wind2.wav",
                0,
                chan::STATIC,
                Vec3::new(-100.0, 0.0, 0.0),
                0.5,
                0.8,
                100,
            ),
            true,
        );
        assert_eq!(mixer.active_channel_counts(), (4, 2));
    }

    #[test]
    fn gap_148_chan_voice_sound_drives_entity_mouth_and_closes_when_it_ends() {
        let mut mixer = GoldSrcMixer::new();
        let table = mixer.mouth_table();
        let wav = &sine_wav8(22_050, 300.0, 4_410, 0.5);
        start_2d(&mut mixer, 7, chan::VOICE, wav, 1.0, 100);
        // The same wave on a non-voice channel of another entity must not move a mouth.
        start_2d(&mut mixer, 9, chan::WEAPON, wav, 1.0, 100);
        // Channel type 5 (CHAN_STREAM) lip-syncs too, as in `hw.dll`.
        start_2d(&mut mixer, 10, chan::STREAM, wav, 1.0, 100);
        // A 16-bit wave never moves a mouth (retail only reads `width == 1`).
        let wav16 = &sine_wav(22_050, 300.0, 4_410, 0.5);
        start_2d(&mut mixer, 11, chan::VOICE, wav16, 1.0, 100);
        let mut out = vec![0.0f32; 2 * 4096];
        mixer.mix_frames(&mut out);
        let open = table.get(7);
        assert!(
            (16..=64).contains(&open),
            "a 0.5-scale tone averages ~ 0.64 * 64 = 40 mouthopen, got {open}"
        );
        assert_eq!(
            table.get(10),
            open,
            "CHAN_STREAM drives the mouth like CHAN_VOICE"
        );
        assert_eq!(table.get(9), 0, "CHAN_WEAPON does not lip-sync");
        assert_eq!(table.get(11), 0, "16-bit waves do not lip-sync");
        assert_eq!(table.get(8), 0);
        // 0.2 s of sound is long gone after another 0.5 s of mixing: the mouth closes.
        for _ in 0..6 {
            mixer.mix_frames(&mut out);
        }
        assert_eq!(table.get(7), 0, "mouth closes when the sound ends");
    }

    #[test]
    fn gap_148_louder_voice_opens_the_mouth_wider() {
        let open_for = |amp: f32| {
            let mut mixer = GoldSrcMixer::new();
            let table = mixer.mouth_table();
            let wav = &sine_wav8(22_050, 300.0, 22_050, amp);
            start_2d(&mut mixer, 3, chan::VOICE, wav, 1.0, 100);
            let mut out = vec![0.0f32; 2 * 4096];
            mixer.mix_frames(&mut out);
            table.get(3)
        };
        let quiet = open_for(0.1);
        let loud = open_for(0.9);
        assert!(quiet < loud, "quiet {quiet} loud {loud}");
        assert!(loud >= 30, "loud speech opens the mouth: {loud}");
    }

    #[test]
    fn gap_148_network_voice_stream_opens_the_speakers_entity_mouth() {
        let mut mixer = GoldSrcMixer::new();
        let table = mixer.mouth_table();
        // Player slot 2 speaks: entity 3.
        let pcm: Vec<i16> = (0..11_025)
            .map(|i| (19_660.0 * (i as f32 * 0.29).sin()) as i16)
            .collect();
        mixer.push_voice(2, &pcm);
        let mut out = vec![0.0f32; 2 * 4096];
        mixer.mix_frames(&mut out);
        assert_eq!(table.get(3), 0, "voice waits 0.2 s");
        mixer.mix_frames(&mut out);
        assert!(
            table.get(3) > 20,
            "speaking slot 2 -> entity 3: {}",
            table.get(3)
        );
        assert_eq!(table.get(2), 0);
        // Run the buffer dry (1 s of voice ~ 44100 output frames).
        for _ in 0..12 {
            mixer.mix_frames(&mut out);
        }
        assert_eq!(table.get(3), 0, "silent after the stream ends");
    }

    #[test]
    fn gap_134_a_stereo_file_does_not_play() {
        // `hw.dll`: "%s is a stereo sample", and the sound is not loaded.
        let wav = encode_test_wav_pcm16(22_050, 2, &[20_000, 0].repeat(8_000), None, None);
        let mut mixer = GoldSrcMixer::new();
        mixer.insert_cached_wav("ambience/st.wav", &wav);
        mixer.start_sound(None, &on_view_entity("ambience/st.wav"), false);
        assert_eq!(mixer.active_channel_counts(), (0, 0));
    }

    #[test]
    fn gap_134_underwater_listener_switches_dsp_to_waterroom_type() {
        let mut mixer = GoldSrcMixer::new();
        mixer.set_room_type(5.0);
        let dry = ListenerState::default();
        let wet = ListenerState {
            waterlevel: 3,
            ..ListenerState::default()
        };
        mixer.update_listener_and_entities(dry, &HashMap::new());
        assert_eq!(mixer.active_room_type(), 5);
        mixer.update_listener_and_entities(wet, &HashMap::new());
        assert_eq!(
            mixer.active_room_type(),
            14,
            "retail waterroom_type default"
        );
        mixer.set_water_room_type(9.0);
        assert_eq!(mixer.active_room_type(), 9);
        // waterlevel 2 (waist deep) is not underwater.
        let waist = ListenerState {
            waterlevel: 2,
            ..ListenerState::default()
        };
        mixer.update_listener_and_entities(waist, &HashMap::new());
        assert_eq!(mixer.active_room_type(), 5);
    }

    #[test]
    fn gap_134_nosound_prevents_new_sounds_from_starting() {
        let wav = sine_wav(22_050, 440.0, 8_000, 0.5);
        let mut mixer = GoldSrcMixer::new();
        mixer.insert_cached_wav("weapons/a.wav", &wav);
        let s = SoundStart::by_name("weapons/a.wav", 1, chan::WEAPON, Vec3::ZERO, 1.0, 0.0, 100);
        mixer.set_nosound(true);
        mixer.start_sound(None, &s, false);
        assert_eq!(mixer.active_channel_counts(), (0, 0));
        mixer.set_sentences(SentenceTable::parse("TEST weapons/a"));
        let sentence = on_view_entity("!TEST");
        mixer.start_sound(None, &sentence, false);
        assert_eq!(mixer.active_channel_counts(), (0, 0));
        mixer.set_nosound(false);
        mixer.start_sound(None, &s, false);
        assert_eq!(mixer.active_channel_counts(), (1, 0));
    }

    #[test]
    fn gap_134_a_time_compressed_word_is_over_sooner() {
        let frames_until_silent = |body: &str| {
            let mut mixer = GoldSrcMixer::new();
            mixer.insert_cached_wav("vox/w.wav", &sine_wav8(22_050, 440.0, 22_050, 0.5));
            mixer.set_sentences(SentenceTable::parse(&format!("X {body}")));
            let s = SoundStart::by_name("!X", 1, chan::VOICE, Vec3::ZERO, 1.0, 0.0, 100);
            mixer.start_sound(None, &s, false);
            let mut frames = 0usize;
            let mut out = vec![0.0f32; 2 * 256];
            while mixer.active_channel_counts().0 > 0 && frames < 200_000 {
                mixer.mix_frames(&mut out);
                frames += 256;
            }
            frames as f64
        };
        let (full, half) = (frames_until_silent("w"), frames_until_silent("w(t50)"));
        assert!(full > 20_000.0, "{full}");
        assert!(half < full * 0.6 && half > full * 0.3, "{half} vs {full}");
    }

    #[test]
    fn gap_269_pitch_update_alters_the_playing_channel_in_place_across_pools() {
        let wav = sine_wav(22_050, 220.0, 22_050, 0.5);
        let mut mixer = GoldSrcMixer::new();
        mixer.update_listener_and_entities(
            ListenerState {
                local_entity: Some(12),
                ..listener()
            },
            &HashMap::new(),
        );
        mixer.insert_cached_wav("plats/train.wav", &wav);
        let start = SoundStart::by_name(
            "plats/train.wav",
            12,
            chan::STATIC,
            Vec3::ZERO,
            0.8,
            0.0,
            100,
        );
        // The looping train sound is running in the static pool ...
        mixer.start_sound(None, &start, true);
        let mut out = vec![0.0f32; 2 * 1024];
        mixer.mix_frames(&mut out);
        assert_eq!(mixer.active_channel_counts(), (0, 1));
        // ... and the pitch update arrives as a dynamic-pool alter.
        let mut alter = start.clone();
        alter.flags = SND_FL_CHANGE_PITCH;
        alter.pitch = 140;
        mixer.start_sound(None, &alter, false);
        assert_eq!(
            mixer.active_channel_counts(),
            (0, 1),
            "no second channel was started (no restart from sample 0)"
        );
        assert_eq!(mixer.channel_pitch(12, chan::STATIC), Some(140));
        // Volume alters work the same way.
        let mut vol = start.clone();
        vol.flags = SND_FL_CHANGE_VOL;
        vol.volume = 0.3;
        mixer.start_sound(None, &vol, false);
        assert_eq!(mixer.active_channel_counts(), (0, 1));
        mixer.mix_frames(&mut out);
        assert_eq!(
            mixer.channel_gains(12, chan::STATIC),
            Some((76.0 / 255.0, 76.0 / 255.0))
        );
    }

    #[test]
    fn gap_269_missing_wav_is_not_negative_cached_before_fastdl_delivers_it() {
        let mut mixer = GoldSrcMixer::new();
        let vfs = Vfs::from_memory(Vec::<(String, Vec<u8>)>::new());
        assert!(
            mixer
                .load_wav_arc_from_vfs(Some(&vfs), "ambience/late.wav")
                .is_none()
        );
        // The download completes afterwards.
        assert!(vfs.store_download(
            "sound/ambience/late.wav",
            &sine_wav(22_050, 300.0, 1_000, 0.5)
        ));
        assert!(
            mixer
                .load_wav_arc_from_vfs(Some(&vfs), "ambience/late.wav")
                .is_some(),
            "the earlier miss must not stick"
        );
        // A file that exists but is not a WAV is remembered as a decode failure.
        assert!(vfs.store_download("sound/ambience/bad.wav", b"not a wav at all, sorry"));
        assert!(
            mixer
                .load_wav_arc_from_vfs(Some(&vfs), "ambience/bad.wav")
                .is_none()
        );
    }
}
