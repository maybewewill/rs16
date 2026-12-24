//! Native `cpal` output of [`GoldSrcMixer`], `rodio` music, `VoiceManager` and live microphone
//! capture.
//!
//! The mixer lives inside [`MixerFeed`] on the OS audio thread. The main thread loads `.wav`
//! files into `AudioEngine::wav_cache` and sends commands over a bounded non-blocking
//! `std::sync::mpsc::sync_channel` (`try_send` / `try_iter`), so the audio thread never locks and
//! never touches a disk.
//!
//! The stream is opened at the mixer's own 22050 Hz, as retail opens DirectSound, and the
//! operating system converts it. Only a device that refuses that rate gets [`OutputResampler`].

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cs_clientcore::console_dumps::{LoadedSound, SoundFormat};
use cs_clientcore::{PrecacheTables, SoundCommand, SoundStart, VoiceEvent};
use cs_vfs::Vfs;
use glam::Vec3;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use tracing::{info, warn};

use crate::audio::impacts;
use crate::audio::mixer::{
    CHAN_RADIO_FILE, CHAN_SPEAK, GoldSrcMixer, ListenerState, MIX_SAMPLE_RATE, is_sentence_name,
    normalize_sound_path, resolve_sample,
};
use crate::audio::mouth::MouthTable;
use crate::audio::music::{MusicCommand, MusicController};
use crate::audio::resample::OutputResampler;
use crate::audio::sentences::{SentenceTable, parse_vox_body};
use crate::audio::sfx::{Sfx, SfxData, load_sfx};
use crate::audio::snd_mix::Sample;
use crate::audio::voice::{VoiceGain, VoiceManager};

/// Bounded capacity of the lock-free render-thread -> audio-thread command queue.
pub const AUDIO_CMD_QUEUE_CAPACITY: usize = 1024;

/// Maximum individual `.wav` size (bytes) eagerly decoded during signon precache warmup.
/// Larger ambient tracks decode lazily on first play to keep signon snappy and bounded.
const MAX_WARMUP_WAV_BYTES: usize = 512 * 1024;

/// `CHAN_ITEM`: every engine play-by-name call uses it (`hw.dll` `0x10195870`, `0x101959c0`).
const CHAN_ITEM: u8 = 3;

/// Common client-side UI, footstep, reload, and bullet-ricochet WAVs warmed up on signon
/// alongside the server's `PrecacheTables` sound list so round 1 has zero decode hitches.
const COMMON_CLIENT_WARMUP_WAVS: &[&str] = &[
    "ui/launch_dnmenu1.wav",
    "ui/launch_selectmenu.wav",
    "player/pl_step1.wav",
    "player/pl_step2.wav",
    "player/pl_step3.wav",
    "player/pl_step4.wav",
    "player/pl_shell1.wav",
    "player/pl_shell2.wav",
    "player/pl_shell3.wav",
    "weapons/generic_reload.wav",
    "weapons/generic_shot_reload.wav",
    "weapons/sshell1.wav",
    "weapons/sshell2.wav",
    "weapons/sshell3.wav",
    "weapons/ric1.wav",
    "weapons/ric2.wav",
    "weapons/ric3.wav",
    "weapons/ric4.wav",
    "weapons/ric5.wav",
    "weapons/ric_conc-1.wav",
    "weapons/ric_conc-2.wav",
    "weapons/ric_metal-1.wav",
    "weapons/ric_metal-2.wav",
    "debris/metal1.wav",
    "debris/metal2.wav",
    "debris/metal3.wav",
    "debris/metal4.wav",
    "debris/metal5.wav",
    "debris/metal6.wav",
    "debris/wood1.wav",
    "debris/wood2.wav",
    "debris/wood3.wav",
    "debris/wood4.wav",
    "debris/glass1.wav",
    "debris/glass2.wav",
    "debris/glass3.wav",
    "debris/glass4.wav",
    "debris/bustflesh1.wav",
    "debris/bustflesh2.wav",
];

/// The mixer's cvars.
#[derive(Debug, Clone, Copy, PartialEq)]
struct MixerParams {
    volume: f32,
    room_off: bool,
    occlusion_factor: f32,
    lerping: bool,
    hisound: bool,
}

enum AudioCommand {
    SetParams(MixerParams),
    /// `voice_overdrive`, `voice_overdrivefadetime`, `voice_fadeouttime`.
    SetVoiceParams([f32; 3]),
    SetTimescale(f32),
    SetSndOcclusion(bool),
    SetRoomType(f32),
    SetWaterRoomType(f32),
    /// The `room_*` cvars and the room type they are for.
    SetRoomValues(f32, [f32; 9]),
    SetNoSound(bool),
    /// Whether the window has the focus.
    SetFocus(bool),
    UpdateListener {
        listener: ListenerState,
        /// Sorted `(entity_index, origin)` pairs for `O(log N)` lookup on the audio thread.
        entity_positions: Vec<(u16, Vec3)>,
    },
    StartSound {
        start: SoundStart,
        is_static: bool,
        sample: Sample,
    },
    StopChannel {
        entity: u16,
        channel: u8,
    },
    StopAll,
    TriggerFade {
        percent: u8,
        hold_time: u8,
        fade_out: u8,
        fade_in: u8,
    },
    PushVoice {
        slot: u8,
        samples: Vec<i16>,
    },
    StopVoices,
    /// Everything of one client frame has been sent.
    EndFrame {
        at: Instant,
        dt: f32,
        mix_ahead: f32,
    },
    FormatSoundList(mpsc::SyncSender<String>),
}

/// The most a device's own delay moves the play position.
const MAX_LATENCY: Duration = Duration::from_millis(50);

/// The audio thread's end of the queue, and the mixer it feeds.
struct MixerFeed {
    mixer: GoldSrcMixer,
    cmd_rx: mpsc::Receiver<AudioCommand>,
}

impl MixerFeed {
    fn new() -> (mpsc::SyncSender<AudioCommand>, Arc<MouthTable>, Self) {
        let (cmd_tx, cmd_rx) = mpsc::sync_channel::<AudioCommand>(AUDIO_CMD_QUEUE_CAPACITY);
        let mixer = GoldSrcMixer::new();
        (cmd_tx, mixer.mouth_table(), Self { mixer, cmd_rx })
    }

    /// Applies all queued commands without blocking. `clock` is the time now and how long the
    /// next sample handed to the device takes to be played; `None` when nothing plays it.
    fn drain_commands(&mut self, clock: Option<(Instant, Duration)>) -> usize {
        let mut count = 0usize;
        for cmd in self.cmd_rx.try_iter() {
            Self::apply_command(&mut self.mixer, cmd, clock);
            count += 1;
        }
        count
    }

    fn apply_command(
        mixer: &mut GoldSrcMixer,
        cmd: AudioCommand,
        clock: Option<(Instant, Duration)>,
    ) {
        match cmd {
            AudioCommand::SetParams(p) => {
                mixer.set_volume(p.volume);
                mixer.set_room_off(p.room_off);
                mixer.set_occlusion_factor(p.occlusion_factor);
                mixer.set_resampling(p.lerping, p.hisound);
            }
            AudioCommand::SetVoiceParams([overdrive, fade_time, fade_out]) => {
                mixer.set_voice_params(overdrive, fade_time, fade_out);
            }
            AudioCommand::SetTimescale(ts) => mixer.set_timescale(ts),
            AudioCommand::SetSndOcclusion(enabled) => mixer.set_snd_occlusion(enabled),
            AudioCommand::SetRoomType(rt) => mixer.set_room_type(rt),
            AudioCommand::SetWaterRoomType(rt) => mixer.set_water_room_type(rt),
            AudioCommand::SetRoomValues(rt, values) => mixer.set_room_values(rt, values),
            AudioCommand::SetNoSound(on) => mixer.set_nosound(on),
            AudioCommand::SetFocus(focused) => mixer.set_focus(focused),
            AudioCommand::UpdateListener {
                listener,
                entity_positions,
            } => mixer.update_listener_and_sorted_entities(listener, entity_positions),
            AudioCommand::StartSound {
                start,
                is_static,
                sample,
            } => mixer.start_sample(&start, is_static, &sample),
            AudioCommand::StopChannel { entity, channel } => {
                mixer.stop_channel(entity, channel);
            }
            AudioCommand::StopAll => mixer.stop_all(),
            AudioCommand::TriggerFade {
                percent,
                hold_time,
                fade_out,
                fade_in,
            } => mixer.trigger_fade(percent, hold_time, fade_out, fade_in),
            AudioCommand::PushVoice { slot, samples } => mixer.push_voice(slot, &samples),
            AudioCommand::StopVoices => mixer.stop_voices(),
            AudioCommand::EndFrame { at, dt, mix_ahead } => {
                let lag = clock.map_or(Duration::ZERO, |(now, latency)| {
                    now.saturating_duration_since(at) + latency
                });
                mixer.end_frame(dt, mix_ahead, lag.as_secs_f64());
            }
            AudioCommand::FormatSoundList(reply_tx) => {
                let _ = reply_tx.try_send(mixer.format_sound_list());
            }
        }
    }

    /// One callback of the output device.
    fn fill(&mut self, out: &mut [i16], info: &cpal::OutputCallbackInfo) {
        let t = info.timestamp();
        // Retail's play cursor knows nothing of a slow device behind it; what it holds counts
        // up to half the mix-ahead, or the device would read what is not painted yet.
        let latency = t.playback.duration_since(t.callback).min(MAX_LATENCY);
        self.drain_commands(Some((Instant::now(), latency)));
        self.mixer.read_frames(out);
    }
}

fn stream_error(err: cpal::Error) {
    warn!(%err, "audio output stream error");
}

/// Opens the default device at the mixer's rate, or failing that at the device's own.
fn open_output() -> Result<
    (
        cpal::Stream,
        mpsc::SyncSender<AudioCommand>,
        Arc<MouthTable>,
    ),
    cpal::Error,
> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| {
            cpal::Error::with_message(
                cpal::ErrorKind::DeviceNotAvailable,
                "no default output device",
            )
        })?;
    let native = cpal::StreamConfig {
        channels: 2,
        sample_rate: MIX_SAMPLE_RATE,
        buffer_size: cpal::BufferSize::Default,
    };
    let (cmd_tx, mouths, mut feed) = MixerFeed::new();
    let stream = device.build_output_stream(
        native,
        move |out: &mut [i16], info: &cpal::OutputCallbackInfo| feed.fill(out, info),
        stream_error,
        None,
    );
    let (stream, cmd_tx, mouths) = match stream {
        Ok(stream) => (stream, cmd_tx, mouths),
        Err(err) => {
            let own = device.default_output_config()?;
            let (rate, channels) = (own.sample_rate(), usize::from(own.channels().max(1)));
            info!(%err, rate, "output device refuses the mixer's rate; resampling");
            let (cmd_tx, mouths, mut feed) = MixerFeed::new();
            let mut resampler = OutputResampler::new(MIX_SAMPLE_RATE, rate);
            let mut pcm = Vec::new();
            let stream = device.build_output_stream(
                own.config(),
                move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    pcm.resize(resampler.frames_needed(out.len() / channels) * 2, 0);
                    feed.fill(&mut pcm, info);
                    resampler.process(&pcm, out, channels);
                },
                stream_error,
                None,
            )?;
            (stream, cmd_tx, mouths)
        }
    };
    stream.play()?;
    Ok((stream, cmd_tx, mouths))
}

/// Detached consumer returned by [`AudioEngine::new_offline`], running the same [`MixerFeed`] as
/// the output device.
pub struct OfflineAudioMixer {
    feed: MixerFeed,
}

impl OfflineAudioMixer {
    /// Drains all currently queued commands without blocking.
    pub fn drain_commands(&mut self) -> usize {
        self.feed.drain_commands(None)
    }

    /// Drains the queue, then pulls `out_stereo_interleaved.len()` interleaved stereo samples.
    pub fn mix_samples(&mut self, out_stereo_interleaved: &mut [f32]) {
        self.drain_commands();
        self.feed.mixer.mix_frames(out_stereo_interleaved);
    }

    pub fn active_channel_counts(&self) -> (usize, usize) {
        self.feed.mixer.active_channel_counts()
    }

    pub fn room_type(&self) -> usize {
        self.feed.mixer.room_type()
    }

    pub fn room_off(&self) -> bool {
        self.feed.mixer.room_off()
    }

    pub fn snd_occlusion(&self) -> bool {
        self.feed.mixer.snd_occlusion()
    }

    pub fn channel_gains(&self, entity: u16, channel: u8) -> Option<(f32, f32)> {
        self.feed.mixer.channel_gains(entity, channel)
    }

    pub fn format_sound_list(&self) -> String {
        self.feed.mixer.format_sound_list()
    }
}

/// Down-mix interleaved device frames of any cpal sample type to normalized mono `f32`.
fn downmix_to_mono<T: cpal::SizedSample>(data: &[T], channels: usize) -> Vec<f32>
where
    f32: cpal::FromSample<T>,
{
    let channels = channels.max(1);
    data.chunks(channels)
        .map(|frame| {
            let sum: f32 = frame
                .iter()
                .map(|&s| cpal::Sample::to_sample::<f32>(s))
                .sum();
            sum / (frame.len() as f32)
        })
        .collect()
}

fn build_mic_stream<T>(
    device: &cpal::Device,
    cfg: cpal::StreamConfig,
    channels: usize,
    tx: mpsc::SyncSender<Vec<f32>>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + Send + 'static,
    f32: cpal::FromSample<T>,
{
    device.build_input_stream(
        cfg,
        move |data: &[T], _| {
            let mono = downmix_to_mono(data, channels);
            if !mono.is_empty() {
                let _ = tx.try_send(mono);
            }
        },
        |err| warn!(%err, "voice mic input stream error"),
        None,
    )
}

struct MicCapture {
    _stream: cpal::Stream,
    sample_rate: u32,
    rx: mpsc::Receiver<Vec<f32>>,
}

impl MicCapture {
    fn try_open() -> Option<Self> {
        let host = cpal::default_host();
        let device = host.default_input_device()?;
        let config = device.default_input_config().ok()?;
        let sample_rate = config.sample_rate();
        let channels = usize::from(config.channels().max(1));
        let sample_format = config.sample_format();
        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(64);
        let stream_cfg: cpal::StreamConfig = config.into();
        let stream = match sample_format {
            cpal::SampleFormat::F32 => build_mic_stream::<f32>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::F64 => build_mic_stream::<f64>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::I8 => build_mic_stream::<i8>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::I16 => build_mic_stream::<i16>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::I24 => {
                build_mic_stream::<cpal::I24>(&device, stream_cfg, channels, tx)
            }
            cpal::SampleFormat::I32 => build_mic_stream::<i32>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::I64 => build_mic_stream::<i64>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::U8 => build_mic_stream::<u8>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::U16 => build_mic_stream::<u16>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::U24 => {
                build_mic_stream::<cpal::U24>(&device, stream_cfg, channels, tx)
            }
            cpal::SampleFormat::U32 => build_mic_stream::<u32>(&device, stream_cfg, channels, tx),
            cpal::SampleFormat::U64 => build_mic_stream::<u64>(&device, stream_cfg, channels, tx),
            other => {
                warn!(format = ?other, "unsupported microphone sample format");
                return None;
            }
        };
        let stream = stream.ok()?;
        stream.play().ok()?;
        Some(Self {
            _stream: stream,
            sample_rate,
            rx,
        })
    }

    fn drain(&self) -> Vec<f32> {
        let max_samples = (self.sample_rate as usize) * 2;
        let mut out = Vec::new();
        for chunk in self.rx.try_iter() {
            if out.len().saturating_add(chunk.len()) > max_samples {
                out.clear();
            }
            out.extend_from_slice(&chunk);
        }
        out
    }
}

/// What `voice_inputfromfile` says instead of the microphone, as fast as it was spoken (hw.dll
/// `0x10234cb0`).
struct VoiceFile {
    samples: Vec<f32>,
    said: usize,
    since: f64,
}

impl VoiceFile {
    const RATE: u32 = 11_025;
    const MOST_AT_ONCE: usize = 0x2000;

    /// Of the header only the size counts (`0x10233f00`): what follows has to be 16-bit mono.
    fn new(wav: &[u8], now: f64) -> Option<Self> {
        let size = u32::from_le_bytes(wav.get(40..44)?.try_into().ok()?) as usize;
        let data = wav.get(44..)?;
        let samples = data[..size.min(data.len())]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| f32::from(i16::from_le_bytes(*s)) / 32_768.0)
            .collect();
        Some(Self {
            samples,
            said: 0,
            since: now,
        })
    }

    /// What is said between the last call and `now`.
    fn take(&mut self, now: f64) -> &[f32] {
        let left = self.samples.len() - self.said;
        let due = ((now - self.since) * f64::from(Self::RATE)).max(0.0) as usize;
        let n = due.min(Self::MOST_AT_ONCE);
        self.since += n as f64 / f64::from(Self::RATE);
        let from = self.said;
        self.said += n.min(left);
        &self.samples[from..self.said]
    }
}

pub struct AudioEngine {
    /// The mixer's stream, open for as long as this lives.
    output: Option<cpal::Stream>,
    /// Music has a stream of its own, opened with the first track.
    music_sink: Option<MixerDeviceSink>,
    cmd_tx: mpsc::SyncSender<AudioCommand>,
    wav_cache: HashMap<String, Option<Arc<Sfx>>>,
    sentences: SentenceTable,
    last_mixer_params: Option<MixerParams>,
    last_voice_params: Option<[f32; 3]>,
    last_room_type: Option<f32>,
    last_water_room_type: Option<f32>,
    last_room_values: Option<(f32, [f32; 9])>,
    last_nosound: Option<bool>,
    music_player: Option<Player>,
    music: MusicController,
    voice: VoiceManager,
    voice_was_enabled: bool,
    mic: Option<MicCapture>,
    mic_attempted: bool,
    voice_file: Option<VoiceFile>,
    recording: bool,
    sentences_loaded: bool,
    /// `loadas8bit`: 16-bit sounds are cut to 8 bits, which lets them follow a pitch.
    load_as_8bit: bool,
    dropped_commands: u64,
    mouths: Arc<MouthTable>,
    /// `cl.viewentity` of the last listener update; sounds on it play at full volume.
    view_entity: u16,
    listener_origin: Vec3,
    /// Entity number the next console `play` sound gets (retail counts up from 345).
    next_play_entity: u16,
    /// `-nosound`: keeps the detached mixer consumer alive so queued commands are accepted.
    _muted_keepalive: Option<OfflineAudioMixer>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        match open_output() {
            Ok((stream, cmd_tx, mouths)) => {
                info!("Initialized lock-free GoldSrc audio mixer stream");
                Self::with_queue(Some(stream), cmd_tx, mouths)
            }
            Err(err) => {
                warn!(%err, "Audio output unavailable; running muted");
                // The other end of the queue is gone, so commands are thrown away.
                let (cmd_tx, mouths, _) = MixerFeed::new();
                Self::with_queue(None, cmd_tx, mouths)
            }
        }
    }

    fn with_queue(
        output: Option<cpal::Stream>,
        cmd_tx: mpsc::SyncSender<AudioCommand>,
        mouths: Arc<MouthTable>,
    ) -> Self {
        Self {
            output,
            music_sink: None,
            cmd_tx,
            wav_cache: HashMap::new(),
            sentences: SentenceTable::default(),
            last_mixer_params: None,
            last_voice_params: None,
            last_room_type: None,
            last_water_room_type: None,
            last_room_values: None,
            last_nosound: None,
            music_player: None,
            music: MusicController::new(),
            voice: VoiceManager::new(),
            voice_was_enabled: true,
            mic: None,
            voice_file: None,
            mic_attempted: false,
            recording: false,
            sentences_loaded: false,
            load_as_8bit: false,
            dropped_commands: 0,
            mouths,
            view_entity: 0,
            listener_origin: Vec3::ZERO,
            next_play_entity: 345,
            _muted_keepalive: None,
        }
    }

    /// `-nosound`: an engine that never opens an OS audio device (commands are accepted and
    /// mixed by a detached offline consumer that is kept alive but never pulled).
    pub fn new_muted() -> Self {
        let (mut engine, offline) = Self::new_offline();
        engine._muted_keepalive = Some(offline);
        engine
    }

    /// Creates a deterministic `(AudioEngine, OfflineAudioMixer)` pair with no OS audio device
    /// for headless verification and unit/integration testing.
    pub fn new_offline() -> (Self, OfflineAudioMixer) {
        let (cmd_tx, mouths, feed) = MixerFeed::new();
        (
            Self::with_queue(None, cmd_tx, mouths),
            OfflineAudioMixer { feed },
        )
    }

    fn try_send(&mut self, cmd: AudioCommand) -> bool {
        match self.cmd_tx.try_send(cmd) {
            Ok(()) => true,
            Err(mpsc::TrySendError::Full(_)) => {
                self.dropped_commands = self.dropped_commands.saturating_add(1);
                false
            }
            Err(mpsc::TrySendError::Disconnected(_)) => false,
        }
    }

    /// Number of commands dropped because the bounded lock-free audio queue was full.
    pub fn dropped_commands(&self) -> u64 {
        self.dropped_commands
    }

    pub fn load_sentences(&mut self, vfs: &Vfs) {
        if self.sentences_loaded {
            return;
        }
        // Layer `valve/sound/sentences.txt` first, then overlay `cstrike/sound/sentences.txt`
        // (and higher-priority layers like `cstrike_downloads`) so Valve VOX + CS radio sentences
        // are both available.
        let mut table = SentenceTable::default();
        let mut loaded_any = false;
        for bytes in vfs.read_all_layers("sound/sentences.txt") {
            let text = String::from_utf8_lossy(&bytes);
            table.parse_append(&text);
            loaded_any = true;
        }
        if loaded_any {
            self.sentences = table;
            self.sentences_loaded = true;
        }
    }

    pub fn set_sentences(&mut self, table: SentenceTable) {
        self.sentences = table;
        self.sentences_loaded = true;
    }

    /// `hisound`, on unless the cvar says otherwise.
    fn hisound(&self) -> bool {
        self.last_mixer_params.is_none_or(|p| p.hisound)
    }

    /// Loads raw WAV bytes into `wav_cache` on the main thread, returning `true` on success.
    pub fn insert_cached_wav(&mut self, path: &str, bytes: &[u8]) -> bool {
        let key = normalize_sound_path(path);
        let sfx = load_sfx(&key, bytes, self.hisound(), self.load_as_8bit).map(Arc::new);
        let ok = sfx.is_some();
        self.wav_cache.insert(key, sfx);
        ok
    }

    /// Returns a cached sound or loads it from `vfs` on the main thread.
    pub fn load_or_decode_wav(&mut self, vfs: Option<&Vfs>, path: &str) -> Option<Arc<Sfx>> {
        let key = normalize_sound_path(path);
        if let Some(cached) = self.wav_cache.get(&key) {
            return cached.clone();
        }
        // A missing file is not cached (FastDL may deliver it later); only a decode failure is.
        // `S_LoadSound` (hw.dll 0x101ff610) looks in sound/ first, then takes the name as it is.
        let vfs = vfs?;
        let bare = key.strip_prefix("sound/").unwrap_or(&key);
        let bytes = vfs
            .read_bytes(&key)
            .or_else(|_| vfs.read_bytes(bare))
            .ok()?;
        self.insert_cached_wav(path, &bytes);
        self.wav_cache[&key].clone()
    }

    pub fn is_wav_cached(&self, path: &str) -> bool {
        self.wav_cache
            .get(&normalize_sound_path(path))
            .is_some_and(Option::is_some)
    }

    pub fn cached_wav_count(&self) -> usize {
        self.wav_cache.values().filter(|v| v.is_some()).count()
    }

    /// The sounds in memory, for `soundlist`, in the order of their names.
    pub fn loaded_sounds(&self) -> Vec<LoadedSound> {
        let mut list: Vec<LoadedSound> = self
            .wav_cache
            .values()
            .flatten()
            .map(|sfx| {
                let bits: u16 = match sfx.data {
                    SfxData::I8(_) => 8,
                    SfxData::I16(_) => 16,
                };
                LoadedSound {
                    name: sfx.name.to_string(),
                    looped: sfx.loop_start >= 0,
                    bits,
                    bytes: sfx.len() as usize * usize::from(bits / 8),
                }
            })
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    /// What the sound goes out as, for `soundinfo`; `None` without an output. The mixer keeps
    /// no ring buffer of the device, so its two numbers are 0.
    pub fn sound_format(&self) -> Option<SoundFormat> {
        self.output.as_ref()?;
        let mixed = self.format_sound_list();
        let playing = mixed
            .lines()
            .next()
            .and_then(|l| l.rsplit(' ').next())
            .and_then(|n| n.parse().ok());
        Some(SoundFormat {
            channels: 2,
            samples: 0,
            samplepos: 0,
            samplebits: 16,
            speed: MIX_SAMPLE_RATE,
            playing: playing.unwrap_or(0),
        })
    }

    /// `soundfade` typed at the console.
    pub fn console_fade(&mut self, percent: u8, hold_time: u8, fade_out: u8, fade_in: u8) {
        let _ = self.try_send(AudioCommand::TriggerFade {
            percent,
            hold_time,
            fade_out,
            fade_in,
        });
    }

    /// Eagerly decodes common weapon, footstep, player, item, debris, radio, and UI WAVs
    /// from `precache.sounds` (plus core client-side UI/footstep/reload WAVs) into `wav_cache`
    /// on signon so Round 1's first shot has 0.00 ms decode hitch.
    ///
    /// Returns the number of newly decoded WAVs inserted into `wav_cache`.
    pub fn warmup_precache(&mut self, vfs: &Vfs, precache: &PrecacheTables) -> usize {
        let mut warmed = 0usize;
        // The server names the voices of the radio by sentence, never by file.
        let radio = vfs.list_dir("sound/radio", Some("wav"));
        let radio: Vec<String> = radio.iter().map(|file| format!("radio/{file}")).collect();
        let candidates = precache
            .sounds
            .values()
            .map(|e| e.name.as_str())
            .chain(COMMON_CLIENT_WARMUP_WAVS.iter().copied())
            .chain(radio.iter().map(String::as_str));

        for raw in candidates {
            if !is_warmup_candidate(raw) {
                continue;
            }
            let key = normalize_sound_path(raw);
            if self.wav_cache.contains_key(&key) {
                continue;
            }
            let Ok(bytes) = vfs.read_bytes(&key) else {
                continue;
            };
            if bytes.len() > MAX_WARMUP_WAV_BYTES {
                continue;
            }
            warmed += usize::from(self.insert_cached_wav(raw, &bytes));
        }
        warmed
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_params(
        &mut self,
        volume: f32,
        // `suitvolume` belongs to the game DLL (the suit's own voice); the mixer has no use for it.
        _suit_volume: f32,
        room_off: bool,
        occlusion_factor: f32,
        lerping: bool,
        hisound: bool,
        mp3_volume: f32,
        bgm_enabled: bool,
        mp3_fade_time: f32,
    ) {
        let params = MixerParams {
            volume,
            room_off,
            occlusion_factor,
            lerping,
            hisound,
        };
        let had_hisound = self.hisound();
        if self.last_mixer_params != Some(params) && self.try_send(AudioCommand::SetParams(params))
        {
            self.last_mixer_params = Some(params);
            if hisound != had_hisound {
                self.wav_cache.clear();
            }
        }
        self.music
            .set_params(mp3_volume, bgm_enabled, mp3_fade_time);
    }

    /// `loadas8bit`, for sounds loaded from now on.
    pub fn set_load_as_8bit(&mut self, on: bool) {
        if on != self.load_as_8bit {
            self.load_as_8bit = on;
            self.wav_cache.clear();
        }
    }

    /// `voice_overdrive`, `voice_overdrivefadetime` and `voice_fadeouttime`.
    pub fn set_voice_params(&mut self, overdrive: f32, fade_time: f32, fade_out: f32) {
        let params = [overdrive, fade_time, fade_out];
        if self.last_voice_params != Some(params)
            && self.try_send(AudioCommand::SetVoiceParams(params))
        {
            self.last_voice_params = Some(params);
        }
    }

    /// Ends a client frame of `dt` seconds: what it started is mixed up to `mix_ahead` seconds
    /// (`_snd_mixahead`) past what plays now, and the next frame's sounds start after that.
    pub fn end_frame(&mut self, dt: f32, mix_ahead: f32) {
        let _ = self.try_send(AudioCommand::EndFrame {
            at: Instant::now(),
            dt,
            mix_ahead,
        });
    }

    /// Without the focus nothing is heard, but time goes on.
    pub fn set_focus(&mut self, focused: bool) {
        let _ = self.try_send(AudioCommand::SetFocus(focused));
    }

    pub fn set_timescale(&mut self, timescale: f32) {
        let _ = self.try_send(AudioCommand::SetTimescale(timescale));
    }

    /// `room_type`: the room effect preset.
    pub fn set_room_type(&mut self, room_type: f32) {
        if self.last_room_type != Some(room_type)
            && self.try_send(AudioCommand::SetRoomType(room_type))
        {
            self.last_room_type = Some(room_type);
        }
    }

    /// `waterroom_type`: the preset while the listener is underwater (retail default 14).
    pub fn set_water_room_type(&mut self, room_type: f32) {
        if self.last_water_room_type != Some(room_type)
            && self.try_send(AudioCommand::SetWaterRoomType(room_type))
        {
            self.last_water_room_type = Some(room_type);
        }
    }

    /// The `room_*` cvars and the room type they are for ([`super::room_fx::RoomCvars`]).
    pub fn set_room_values(&mut self, room_type: f32, values: [f32; 9]) {
        if self.last_room_values != Some((room_type, values))
            && self.try_send(AudioCommand::SetRoomValues(room_type, values))
        {
            self.last_room_values = Some((room_type, values));
        }
    }

    /// `nosound`: stops the mixer starting new sounds (retail cvar, default 0).
    pub fn set_nosound(&mut self, nosound: bool) {
        if self.last_nosound != Some(nosound) && self.try_send(AudioCommand::SetNoSound(nosound)) {
            self.last_nosound = Some(nosound);
        }
    }

    /// `snd_occlusion` is kept and reported only: retail never muffles a sound behind a wall.
    pub fn set_snd_occlusion(&mut self, enabled: bool) {
        let _ = self.try_send(AudioCommand::SetSndOcclusion(enabled));
    }

    pub fn format_sound_list(&self) -> String {
        if self.output.is_none() {
            return format!(
                "Audio output unavailable (muted); cached WAVs: {}\n",
                self.cached_wav_count()
            );
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel::<String>(1);
        if self
            .cmd_tx
            .try_send(AudioCommand::FormatSoundList(reply_tx))
            .is_err()
        {
            return "Audio mixer queue busy\n".to_string();
        }
        reply_rx
            .recv_timeout(Duration::from_millis(50))
            .unwrap_or_else(|_| "Audio mixer busy\n".to_string())
    }

    /// A menu sound: the surface of hw.dll (0x1022e720) hands it to the play-by-name call at
    /// full volume.
    pub fn play_ui_sound(&mut self, vfs: Option<&Vfs>, path: &str) {
        self.play_by_name(vfs, path, 1.0);
    }

    pub fn sync_menu_music(
        &mut self,
        vfs: Option<&Vfs>,
        should_play: bool,
        mp3_vol: f32,
        bgm_enabled: bool,
        fade_time: f32,
        dt: f32,
    ) {
        self.music.set_params(mp3_vol, bgm_enabled, fade_time);
        let menu_path = vfs.and_then(|v| {
            v.exists("media/gamestartup.mp3")
                .then_some("media/gamestartup.mp3")
        });
        self.music.sync_menu_music(should_play, menu_path);
        self.step_music(vfs, dt);
    }

    pub fn handle_mp3_command(&mut self, args: &[String]) {
        self.music.handle_mp3_command(args);
    }

    pub fn handle_cd_command(&mut self, args: &[String]) {
        self.music.handle_cd_command(args);
    }

    pub fn step_music(&mut self, vfs: Option<&Vfs>, dt: f32) {
        for cmd in self.music.step(dt) {
            match cmd {
                MusicCommand::Play {
                    path,
                    looping,
                    volume,
                } => {
                    if let Some(p) = self.music_player.take() {
                        p.stop();
                    }
                    if self.music_sink.is_none() && self.output.is_some() {
                        self.music_sink = DeviceSinkBuilder::from_default_device()
                            .and_then(|b| b.open_stream())
                            .map(|mut sink| {
                                sink.log_on_drop(false);
                                sink
                            })
                            .inspect_err(|err| warn!(%err, "music output unavailable"))
                            .ok();
                    }
                    let (Some(sink), Some(v)) = (&self.music_sink, vfs) else {
                        continue;
                    };
                    if let Ok(bytes) = v.read_bytes(&path)
                        && let Ok(decoder) =
                            Decoder::new(Cursor::new(SharedBytes(Arc::from(bytes))))
                    {
                        let player = Player::connect_new(sink.mixer());
                        player.set_volume(volume.clamp(0.0, 1.0));
                        if looping {
                            player.append(decoder.repeat_infinite());
                        } else {
                            player.append(decoder);
                        }
                        self.music_player = Some(player);
                    }
                }
                MusicCommand::SetVolume(vol) => {
                    if let Some(ref p) = self.music_player {
                        p.set_volume(vol.clamp(0.0, 1.0));
                    }
                }
                MusicCommand::Pause => {
                    if let Some(ref p) = self.music_player {
                        p.pause();
                    }
                }
                MusicCommand::Resume => {
                    if let Some(ref p) = self.music_player {
                        p.play();
                    }
                }
                MusicCommand::Stop => {
                    if let Some(p) = self.music_player.take() {
                        p.stop();
                    }
                }
            }
        }
    }

    /// The entity the listener is attached to, 0 when there is none.
    pub fn view_entity(&self) -> u16 {
        self.view_entity
    }

    pub fn update_listener(
        &mut self,
        listener: ListenerState,
        entity_positions: &HashMap<u16, Vec3>,
        occlusion_fn: Option<&dyn Fn(Vec3) -> bool>,
    ) {
        let _ = occlusion_fn;
        self.view_entity = listener.local_entity.unwrap_or(0);
        self.listener_origin = listener.origin;
        let mut sorted: Vec<(u16, Vec3)> = entity_positions
            .iter()
            .map(|(&id, &pos)| (id, pos))
            .collect();
        sorted.sort_unstable_by_key(|&(id, _)| id);
        let _ = self.try_send(AudioCommand::UpdateListener {
            listener,
            entity_positions: sorted,
        });
    }

    /// Lock-free listener update reading from a flat `entity_index -> Option<Vec3>` table
    /// (already strictly sorted by entity index, zero hashing and zero sorting).
    pub fn update_listener_indexed(
        &mut self,
        listener: ListenerState,
        entity_positions: &[Option<Vec3>],
    ) {
        self.view_entity = listener.local_entity.unwrap_or(0);
        self.listener_origin = listener.origin;
        let mut sorted = Vec::new();
        for (idx, pos) in entity_positions.iter().enumerate() {
            if let (Some(origin), Ok(id)) = (*pos, u16::try_from(idx)) {
                sorted.push((id, origin));
            }
        }
        let _ = self.try_send(AudioCommand::UpdateListener {
            listener,
            entity_positions: sorted,
        });
    }

    fn dispatch_sound_start(&mut self, vfs: Option<&Vfs>, s: &SoundStart, is_static: bool) {
        // No name: the server means a sound it never precached.
        let Some(name) = s.name.as_deref() else {
            return;
        };
        let words = is_sentence_name(s).then(|| self.sentences.resolve(name));
        let sample = resolve_sample(name, words, |path| self.load_or_decode_wav(vfs, path));
        let _ = self.try_send(AudioCommand::StartSound {
            start: s.clone(),
            is_static,
            sample,
        });
    }

    pub fn handle_sound_command(
        &mut self,
        vfs: Option<&Vfs>,
        cmd: &SoundCommand,
        occlusion_fn: Option<&dyn Fn(Vec3) -> bool>,
    ) {
        let _ = occlusion_fn;
        match cmd {
            SoundCommand::CdTrack { track, loop_track } => {
                self.music.handle_svc_cdtrack(*track, *loop_track);
            }
            SoundCommand::Stop { entity, channel } => {
                let _ = self.try_send(AudioCommand::StopChannel {
                    entity: *entity,
                    channel: *channel,
                });
            }
            SoundCommand::Fade {
                percent,
                hold_time,
                fade_out,
                fade_in,
            } => {
                let _ = self.try_send(AudioCommand::TriggerFade {
                    percent: *percent,
                    hold_time: *hold_time,
                    fade_out: *fade_out,
                    fade_in: *fade_in,
                });
            }
            SoundCommand::RoomType(rt) => {
                self.set_room_type(f32::from(*rt));
            }
            SoundCommand::Start(s) => self.dispatch_sound_start(vfs, s, false),
            SoundCommand::Ambient(s) => self.dispatch_sound_start(vfs, s, true),
        }
    }

    /// Console `speak` and `spk` (`hw.dll` `0x101fdd50`, `0x101fe080`): a sentence by `!name`, or
    /// the words themselves, at full volume on the view entity. `spk` (`reliable`) takes a static
    /// channel, where nothing cuts it off; a second `speak` takes the place of the first.
    pub fn play_sentence(&mut self, vfs: Option<&Vfs>, spec: &str, reliable: bool) {
        let spec = spec.trim();
        if spec.is_empty() {
            return;
        }
        let words = if spec.starts_with('!') {
            self.sentences.resolve(spec)
        } else {
            Some(parse_vox_body(spec))
        };
        let sample = resolve_sample(spec, Some(words), |path| self.load_or_decode_wav(vfs, path));
        let start = SoundStart::by_name(
            spec,
            self.view_entity,
            if reliable {
                cs_clientcore::sound::chan::STATIC
            } else {
                CHAN_SPEAK
            },
            Vec3::ZERO,
            1.0,
            1.0,
            100,
        );
        let _ = self.try_send(AudioCommand::StartSound {
            start,
            is_static: reliable,
            sample,
        });
    }

    /// Dispatch a GoldSrc `SendAudio` message (`client.dll` `FUN_10064bc0`): `"%!"` plays a
    /// sentence at `pitch`, otherwise plays a WAV sample directly via `start_sound`.
    pub fn play_send_audio(&mut self, vfs: Option<&Vfs>, raw_spec: &str, volume: f32, pitch: u8) {
        let spec = if raw_spec.trim().is_empty() {
            "misc/talk.wav"
        } else {
            raw_spec.trim()
        };
        if let Some(rest) = spec.strip_prefix("%!") {
            let tok: String = rest
                .chars()
                .take_while(|c| (' '..='z').contains(c))
                .take(31)
                .collect();
            if tok.is_empty() {
                return;
            }
            let tok = format!("!{tok}");
            let s = SoundStart::by_name(
                &tok,
                self.view_entity,
                CHAN_ITEM,
                Vec3::ZERO,
                volume,
                1.0,
                pitch,
            );
            self.dispatch_sound_start(vfs, &s, false);
        } else {
            let s = SoundStart::by_name(
                spec,
                self.view_entity,
                CHAN_RADIO_FILE,
                Vec3::ZERO,
                volume,
                1.0,
                pitch,
            );
            self.dispatch_sound_start(vfs, &s, false);
        }
    }

    pub fn play_reload_sound(&mut self, vfs: Option<&Vfs>, volume: u8, kind: u8) {
        let vol = f32::from(volume) / 255.0;
        let path = impacts::reload_sound_path(kind);
        self.play_by_name(vfs, path, vol);
    }

    /// The client DLL's play-by-name call (`hw.dll` `0x10195870`): weapon select, `ReloadSound`.
    /// On the ITEM channel of the view entity, so these cut each other, the radio, and are cut
    /// by any item sound the server puts on the player. `volume` is applied by the mixer.
    pub fn play_by_name(&mut self, vfs: Option<&Vfs>, path: &str, volume: f32) {
        self.play_on_view_entity(vfs, path, volume, CHAN_ITEM);
    }

    /// Model event 5004 of the gun in the hands (`HUD_StudioEvent`, then `hw.dll` `0x10195920`):
    /// full volume on the view entity's AUTO channel, so reload clicks layer.
    pub fn play_model_event(&mut self, vfs: Option<&Vfs>, path: &str) {
        self.play_on_view_entity(vfs, path, 1.0, 0);
    }

    /// Console `play` / `playvol` (`hw.dll` `0x101fd950`, `0x101fdac0`): a sound in the world
    /// where the listener stands, attenuation 1.0, on a fresh entity number so nothing cuts it.
    pub fn play_console(&mut self, vfs: Option<&Vfs>, path: &str, volume: f32) {
        let entity = self.next_play_entity;
        self.next_play_entity = entity.checked_add(1).unwrap_or(345);
        let s = SoundStart::by_name(path, entity, 0, self.listener_origin, volume, 1.0, 100);
        self.dispatch_sound_start(vfs, &s, false);
    }

    fn play_on_view_entity(&mut self, vfs: Option<&Vfs>, path: &str, volume: f32, channel: u8) {
        let volume = volume.clamp(0.0, 1.0);
        let s = SoundStart::by_name(
            path,
            self.view_entity,
            channel,
            Vec3::ZERO,
            volume,
            1.0,
            100,
        );
        self.dispatch_sound_start(vfs, &s, false);
    }

    pub fn stop_channel(&mut self, entity: u16, channel: u8) {
        let _ = self.try_send(AudioCommand::StopChannel { entity, channel });
    }

    pub fn stop_music_immediate(&mut self) {
        self.music.stop_immediate();
        if let Some(p) = self.music_player.take() {
            p.stop();
        }
    }

    pub fn stop_all(&mut self) {
        let _ = self.try_send(AudioCommand::StopAll);
        self.stop_music_immediate();
    }

    pub fn play_2d(&mut self, vfs: Option<&Vfs>, sound_path: &str, volume: f32) {
        self.play_2d_tracked(vfs, sound_path, volume, None);
    }

    pub fn play_2d_tracked(
        &mut self,
        vfs: Option<&Vfs>,
        sound_path: &str,
        volume: f32,
        target: Option<(u16, u8)>,
    ) {
        // Only a sound on the view entity is centred.
        let (entity, channel) = target.unwrap_or((self.view_entity, 0));
        let s = SoundStart::by_name(sound_path, entity, channel, Vec3::ZERO, volume, 0.0, 100);
        self.dispatch_sound_start(vfs, &s, false);
    }

    pub fn play_3d_tracked(
        &mut self,
        vfs: Option<&Vfs>,
        sound_path: &str,
        pos: Vec3,
        _listener_pos: Vec3,
        volume: f32,
        target: Option<(u16, u8)>,
    ) {
        let (entity, channel) = target.unwrap_or((0, 0));
        let s = SoundStart::by_name(sound_path, entity, channel, pos, volume, 0.8, 100);
        self.dispatch_sound_start(vfs, &s, false);
    }

    /// See [`VoiceManager::set_speaker`].
    pub fn set_voice_speaker(&mut self, slot: u8) {
        self.voice.set_speaker(slot);
    }

    pub fn set_voice_steam_compat(&mut self, enabled: bool) {
        self.voice.set_steam_compat(enabled);
    }

    /// `file` gives the sound file to talk with when a recording starts, `None` for the microphone,
    /// which then stays closed.
    pub fn set_voice_recording(
        &mut self,
        recording: bool,
        force_mic_record: bool,
        now: f64,
        file: impl FnOnce() -> Option<Vec<u8>>,
    ) {
        if recording != self.recording {
            let wav = if recording { file() } else { None };
            self.voice_file = wav.and_then(|wav| VoiceFile::new(&wav, now));
        }
        self.recording = recording;
        self.voice.set_recording(recording);
        if recording
            && self.voice_file.is_none()
            && self.mic.is_none()
            && (!self.mic_attempted || force_mic_record)
        {
            self.mic_attempted = true;
            self.mic = MicCapture::try_open();
        }
    }

    pub fn push_voice_event(&mut self, ev: VoiceEvent, now: f64) {
        self.voice.handle_event(ev, now);
    }

    /// Takes what the microphone recorded and plays what came in. `gain` gives the settings of a
    /// player that starts to talk, `None` for one that is not to be heard.
    pub fn step_voice(
        &mut self,
        now: f64,
        voice_enable: bool,
        voice_loopback: bool,
        gain: impl Fn(u8) -> Option<VoiceGain>,
    ) {
        let heard = self.mic.as_ref().map(|mic| (mic.drain(), mic.sample_rate));
        if let Some(file) = &mut self.voice_file {
            let rate = VoiceFile::RATE;
            let said = file.take(now);
            (self.voice).push_mic_samples(said, rate, now, voice_enable, voice_loopback);
        } else if let Some((pcm, sample_rate)) = heard
            && self.recording
            && !pcm.is_empty()
        {
            self.voice
                .push_mic_samples(&pcm, sample_rate, now, voice_enable, voice_loopback);
        }
        if voice_enable != self.voice_was_enabled
            && (voice_enable || self.try_send(AudioCommand::StopVoices))
        {
            self.voice_was_enabled = voice_enable;
        }
        for (slot, samples) in self.voice.drain_played(voice_enable, gain) {
            let _ = self.try_send(AudioCommand::PushVoice { slot, samples });
        }
    }

    /// The recorded voice for the next packet to the server.
    pub fn take_outgoing_voice(&mut self) -> Vec<Vec<u8>> {
        self.voice.take_outgoing()
    }

    /// `cl_entity_t.mouth.mouthopen` of every entity, driven by `CHAN_VOICE` sounds and network
    /// voice amplitude on the audio thread (index = entity number).
    pub fn entity_mouths(&self) -> Vec<u8> {
        self.mouths.snapshot()
    }

    pub fn active_speakers(&self, now: f64) -> Vec<u8> {
        self.voice.active_speakers(now)
    }

    pub fn is_local_transmitting(&self) -> bool {
        self.voice.is_local_transmitting()
    }
}

fn is_warmup_candidate(raw_name: &str) -> bool {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() || trimmed.starts_with(['!', '#', '%']) {
        return false;
    }
    let norm = normalize_sound_path(trimmed);
    if !norm.ends_with(".wav") {
        return false;
    }
    const PREFIXES: &[&str] = &[
        "sound/weapons/",
        "sound/player/",
        "sound/ui/",
        "sound/items/",
        "sound/common/",
        "sound/debris/",
        "sound/radio/",
    ];
    PREFIXES.iter().any(|p| norm.starts_with(p))
}

struct SharedBytes(Arc<[u8]>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use cs_clientcore::PrecacheEntry;
    use cs_vfs::{VfsBackend, VfsError};

    use super::*;
    use crate::audio::wav::encode_test_wav_pcm16;

    fn sine_wav(freq_hz: f32, frames: usize) -> Vec<u8> {
        let pcm: Vec<i16> = (0..frames)
            .map(|i| {
                let t = i as f32 / 22_050.0;
                ((2.0 * std::f32::consts::PI * freq_hz * t).sin() * 0.75 * 32_767.0).round() as i16
            })
            .collect();
        encode_test_wav_pcm16(22_050, 1, &pcm, None, None)
    }

    #[test]
    fn a_voice_file_is_said_as_fast_as_it_was_spoken() {
        let pcm: Vec<i16> = (0..11_025).collect();
        let wav = encode_test_wav_pcm16(11_025, 1, &pcm, None, None);
        let mut file = VoiceFile::new(&wav, 5.0).expect("a wav file");
        let mut said: Vec<i16> = Vec::new();
        // 0.7 ms are 7.7 samples: the rest must not get lost.
        for frame in 1..=1000 {
            let part = file.take(5.0 + f64::from(frame) * 0.0007);
            assert!(part.len() <= 8);
            said.extend(part.iter().map(|s| (s * 32_768.0) as i16));
        }
        assert!((7716..=7717).contains(&said.len()), "{}", said.len());
        assert_eq!(said, pcm[..said.len()]);
        // A long pause says no more than the original's buffer holds, and the end is the end.
        assert_eq!(file.take(9.0).len(), 11_025 - said.len());
        assert!(file.take(10.0).is_empty());
        assert!(VoiceFile::new(&wav[..43], 0.0).is_none());
    }

    #[test]
    fn gap_133_mic_downmix_handles_i32_u8_i24_and_f64() {
        let i32_mono = downmix_to_mono::<i32>(&[i32::MAX / 2, i32::MIN / 2], 1);
        assert!((i32_mono[0] - 0.5).abs() < 1e-3 && (i32_mono[1] + 0.5).abs() < 1e-3);
        // u8 origin is 128; stereo frame (255, 1) averages to ~0.
        let u8_mono = downmix_to_mono::<u8>(&[255, 1, 128, 128], 2);
        assert_eq!(u8_mono.len(), 2);
        assert!(u8_mono[0].abs() < 0.02 && u8_mono[1].abs() < 1e-6);
        let f64_mono = downmix_to_mono::<f64>(&[0.5, -0.25, 1.0], 3);
        assert!((f64_mono[0] - 0.416_667).abs() < 1e-4);
        let i24 = cpal::I24::new(1 << 22).expect("i24");
        let i24_mono = downmix_to_mono::<cpal::I24>(&[i24], 1);
        assert!((i24_mono[0] - 0.5).abs() < 1e-3);
    }

    fn rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum: f32 = samples.iter().map(|s| s * s).sum();
        (sum / samples.len() as f32).sqrt()
    }

    #[derive(Debug)]
    struct CountingVfsBackend {
        files: HashMap<String, Vec<u8>>,
        reads: Arc<AtomicUsize>,
    }

    impl VfsBackend for CountingVfsBackend {
        fn list_paths(&self) -> Vec<String> {
            self.files.keys().cloned().collect()
        }

        fn contains(&self, normalized_path: &str) -> bool {
            self.files.contains_key(normalized_path)
        }

        fn read_bytes(&self, normalized_path: &str) -> Result<Vec<u8>, VfsError> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            self.files
                .get(normalized_path)
                .cloned()
                .ok_or_else(|| VfsError::NotFound(normalized_path.to_string()))
        }
    }

    /// A looped constant sample, so the mixer's output level is its gain.
    fn dc_wav() -> Vec<u8> {
        encode_test_wav_pcm16(22_050, 1, &[8_000; 8_000], None, None)
    }

    fn peak_after(volume: f32, play: impl Fn(&mut AudioEngine)) -> f32 {
        let (mut engine, mut offline) = AudioEngine::new_offline();
        engine.set_sentences(SentenceTable::parse("MRAD_GO radio/go"));
        for name in [
            "weapons/a.wav",
            "radio/go.wav",
            "weapons/generic_reload.wav",
        ] {
            assert!(engine.insert_cached_wav(name, &dc_wav()));
        }
        engine.set_params(volume, 0.25, true, 0.0, true, true, 0.5, true, 2.0);
        engine.update_listener_indexed(
            ListenerState {
                origin: Vec3::new(900.0, -40.0, 12.0),
                right: Vec3::Y,
                local_entity: Some(3),
                waterlevel: 0,
            },
            &[],
        );
        play(&mut engine);
        let mut buf = vec![0.0f32; 512];
        offline.mix_samples(&mut buf);
        assert!((buf[400] - buf[401]).abs() < 1e-6, "centred");
        buf[400]
    }

    #[test]
    fn client_sounds_follow_volume_once() {
        type Play = fn(&mut AudioEngine);
        let plays: [(&str, Play); 6] = [
            ("reload event", |e| {
                e.play_model_event(None, "weapons/a.wav")
            }),
            ("radio sentence", |e| {
                e.play_send_audio(None, "%!MRAD_GO", 1.0, 100)
            }),
            ("radio file", |e| {
                e.play_send_audio(None, "radio/go.wav", 1.0, 100)
            }),
            ("ReloadSound", |e| e.play_reload_sound(None, 255, 1)),
            ("weapon select", |e| {
                e.play_by_name(None, "weapons/a.wav", 1.0)
            }),
            ("play", |e| e.play_console(None, "weapons/a.wav", 1.0)),
        ];
        for (what, play) in plays {
            let full = peak_after(1.0, play);
            let half = peak_after(0.5, play);
            assert!((full - 8_000.0 / 32_768.0).abs() < 0.01, "{what}: {full}");
            assert!((half / full - 0.5).abs() < 0.01, "{what}: {half} of {full}");
        }
    }

    /// Output frames from the frame that starts a sound to its first sample, through the queue.
    fn heard_after(mix_ahead: f32) -> usize {
        let (mut engine, mut offline) = AudioEngine::new_offline();
        assert!(engine.insert_cached_wav("weapons/a.wav", &dc_wav()));
        engine.set_params(1.0, 0.25, true, 0.0, false, true, 0.5, true, 2.0);
        let mut heard = Vec::new();
        for frame in 0..20 {
            if frame == 10 {
                engine.play_model_event(None, "weapons/a.wav");
            }
            engine.end_frame(0.01, mix_ahead);
            let mut out = vec![0.0f32; 2 * 220];
            offline.mix_samples(&mut out);
            heard.extend(out);
        }
        let first = heard.iter().position(|&s| s != 0.0);
        first.map_or(usize::MAX, |i| i / 2 - 10 * 220)
    }

    #[test]
    fn snd_mixahead_sets_how_long_a_sound_waits() {
        assert_eq!(heard_after(0.1), 2_204 - 220);
        assert_eq!(heard_after(0.03), 660 - 220);
        // Nothing is painted in time: heard after a turn of the ring.
        assert_eq!(heard_after(0.0), usize::MAX);
    }

    #[test]
    fn speak_takes_a_sentence_name_or_plain_words() {
        for spec in ["!HELLO", "vox/hello hello(p120)"] {
            let (mut engine, mut offline) = AudioEngine::new_offline();
            engine.set_sentences(SentenceTable::parse("HELLO vox/hello"));
            assert!(engine.insert_cached_wav("vox/hello.wav", &dc_wav()));
            engine.play_sentence(None, spec, false);
            let mut out = vec![0.0f32; 512];
            offline.mix_samples(&mut out);
            assert!(rms(&out) > 0.05, "{spec}");
        }
    }

    #[test]
    fn a_second_spk_joins_the_first_and_a_second_speak_replaces_it() {
        for (reliable, voices) in [(true, 2), (false, 1)] {
            let (mut engine, mut offline) = AudioEngine::new_offline();
            for name in ["vox/a.wav", "vox/b.wav"] {
                assert!(engine.insert_cached_wav(name, &dc_wav()));
            }
            engine.play_sentence(None, "vox/a", reliable);
            engine.play_sentence(None, "vox/b", reliable);
            offline.mix_samples(&mut vec![0.0f32; 64]);
            let (dynamic, statics) = offline.active_channel_counts();
            assert_eq!(dynamic + statics, voices, "reliable: {reliable}");
        }
    }

    #[test]
    fn hisound_and_loadas8bit_reload_the_sounds() {
        let (mut engine, _offline) = AudioEngine::new_offline();
        let len = |e: &mut AudioEngine| {
            assert!(e.cached_wav_count() == 0);
            assert!(e.insert_cached_wav("weapons/a.wav", &dc_wav()));
            e.load_or_decode_wav(None, "weapons/a.wav").unwrap().speed
        };
        assert_eq!(len(&mut engine), 22_050);
        engine.set_params(1.0, 0.25, true, 0.0, false, false, 0.5, true, 2.0);
        assert_eq!(len(&mut engine), 11_025);
        engine.set_load_as_8bit(true);
        len(&mut engine);
        let sfx = engine.load_or_decode_wav(None, "weapons/a.wav").unwrap();
        assert!(matches!(sfx.data, crate::audio::sfx::SfxData::I8(_)));
    }

    #[test]
    fn lock_free_channel_delivers_commands_and_never_blocks_when_full() {
        let (mut engine, mut offline) = AudioEngine::new_offline();
        let wav = sine_wav(440.0, 4_000);
        assert!(engine.insert_cached_wav("weapons/ak47-1.wav", &wav));

        engine.set_params(1.0, 0.25, true, 0.0, true, true, 0.5, true, 2.0);
        engine.handle_sound_command(None, &SoundCommand::RoomType(14), None);
        engine.update_listener_indexed(
            ListenerState {
                origin: Vec3::ZERO,
                right: Vec3::Y,
                local_entity: Some(1),
                waterlevel: 0,
            },
            &[None, Some(Vec3::ZERO), Some(Vec3::new(0.0, 120.0, 0.0))],
        );
        engine.play_3d_tracked(
            None,
            "weapons/ak47-1.wav",
            Vec3::new(0.0, 120.0, 0.0),
            Vec3::ZERO,
            1.0,
            Some((2, 1)),
        );

        let mut buf = vec![0.0f32; 2048];
        offline.mix_samples(&mut buf);
        assert_eq!(offline.room_type(), 14);
        assert_eq!(offline.active_channel_counts(), (1, 0));
        assert!(rms(&buf) > 0.1, "audio thread must mix pre-decoded WAV PCM");

        // Flood beyond bounded queue capacity without draining: must never block.
        for _ in 0..(AUDIO_CMD_QUEUE_CAPACITY + 64) {
            engine.stop_channel(99, 1);
        }
        assert!(
            engine.dropped_commands() >= 64,
            "overflowing bounded lock-free queue must drop cleanly without blocking"
        );
        assert!(offline.drain_commands() >= AUDIO_CMD_QUEUE_CAPACITY);
    }

    #[test]
    fn predecoded_wav_cache_reuses_arc_with_zero_repeated_vfs_reads() {
        let reads = Arc::new(AtomicUsize::new(0));
        let mut files = HashMap::new();
        files.insert(
            "sound/weapons/ak47-1.wav".to_string(),
            sine_wav(520.0, 2_000),
        );
        let vfs = Vfs::from_backend(Arc::new(CountingVfsBackend {
            files,
            reads: Arc::clone(&reads),
        }));

        let (mut engine, mut offline) = AudioEngine::new_offline();
        engine.set_params(1.0, 0.25, true, 0.0, true, true, 0.5, true, 2.0);

        let first = engine
            .load_or_decode_wav(Some(&vfs), "weapons/ak47-1.wav")
            .expect("first decode");
        assert_eq!(reads.load(Ordering::Relaxed), 1);

        let second = engine
            .load_or_decode_wav(Some(&vfs), "WEAPONS\\AK47-1.WAV")
            .expect("cache hit");
        assert_eq!(
            reads.load(Ordering::Relaxed),
            1,
            "cache hit must not touch VFS"
        );
        assert!(
            Arc::ptr_eq(&first, &second),
            "cache hit must share identical Arc<DecodedWav>"
        );

        engine.play_2d(Some(&vfs), "weapons/ak47-1.wav", 1.0);
        assert_eq!(
            reads.load(Ordering::Relaxed),
            1,
            "playing cached WAV must not touch VFS"
        );

        let mut buf = vec![0.0f32; 1024];
        offline.mix_samples(&mut buf);
        assert!(rms(&buf) > 0.1);
    }

    #[test]
    fn signon_precache_warmup_decodes_common_wavs_before_round_one() {
        let reads = Arc::new(AtomicUsize::new(0));
        let mut files = HashMap::new();
        files.insert(
            "sound/weapons/ak47-1.wav".to_string(),
            sine_wav(440.0, 2_000),
        );
        files.insert(
            "sound/player/pl_step1.wav".to_string(),
            sine_wav(220.0, 1_500),
        );
        files.insert(
            "sound/ui/launch_selectmenu.wav".to_string(),
            sine_wav(880.0, 1_000),
        );
        files.insert(
            "sound/ambience/wind_long.wav".to_string(),
            sine_wav(110.0, 2_000),
        );
        files.insert("sound/radio/bombpl.wav".to_string(), sine_wav(330.0, 1_000));
        let vfs = Vfs::from_backend(Arc::new(CountingVfsBackend {
            files,
            reads: Arc::clone(&reads),
        }));

        let mut precache = PrecacheTables::default();
        for (idx, name) in [
            (1u16, "weapons/ak47-1.wav"),
            (2, "player/pl_step1.wav"),
            (3, "ambience/wind_long.wav"),
            (4, "!MRAD_LOCKNLOAD"),
        ] {
            precache.sounds.insert(
                idx,
                PrecacheEntry {
                    name: name.to_string(),
                    download_size: 0,
                    flags: 0,
                },
            );
        }

        let (mut engine, mut offline) = AudioEngine::new_offline();
        let warmed = engine.warmup_precache(&vfs, &precache);
        assert_eq!(
            warmed, 4,
            "expected ak47, pl_step1, ui/launch_selectmenu and the radio warmed"
        );
        assert!(engine.is_wav_cached("radio/bombpl.wav"));
        assert!(engine.is_wav_cached("weapons/ak47-1.wav"));
        assert!(engine.is_wav_cached("player/pl_step1.wav"));
        assert!(engine.is_wav_cached("UI/launch_selectmenu.wav"));
        assert!(
            !engine.is_wav_cached("ambience/wind_long.wav"),
            "ambient loops are decoded lazily, not eagerly warmed"
        );

        let reads_after_warmup = reads.load(Ordering::Relaxed);
        // Round 1 first shot + first footstep + UI click perform ZERO VFS reads.
        engine.set_params(1.0, 0.25, true, 0.0, true, true, 0.5, true, 2.0);
        engine.play_2d(Some(&vfs), "weapons/ak47-1.wav", 1.0);
        engine.play_2d(Some(&vfs), "player/pl_step1.wav", 0.8);
        engine.play_ui_sound(Some(&vfs), "UI/launch_selectmenu.wav");
        assert_eq!(
            reads.load(Ordering::Relaxed),
            reads_after_warmup,
            "warmed round-1 sounds must hit wav_cache with 0 VFS reads"
        );
        assert_eq!(
            engine.warmup_precache(&vfs, &precache),
            0,
            "second warmup call must be a no-op for already-cached entries"
        );

        let mut out = vec![0.0f32; 2048];
        offline.mix_samples(&mut out);
        assert!(rms(&out) > 0.1);
    }

    #[test]
    fn vox_sentences_predecode_on_main_thread_and_mix_on_audio_thread() {
        let mut files = HashMap::new();
        files.insert(
            "sound/radio/locknload.wav".to_string(),
            sine_wav(380.0, 2_000),
        );
        let vfs = Vfs::from_memory(files);

        let (mut engine, mut offline) = AudioEngine::new_offline();
        engine.set_sentences(SentenceTable::parse(
            "MRAD_LOCKNLOAD radio/locknload(v100 s10 e90)",
        ));
        engine.set_params(1.0, 1.0, true, 0.0, true, true, 0.5, true, 2.0);
        engine.play_send_audio(Some(&vfs), "%!MRAD_LOCKNLOAD", 1.0, 100);

        let mut out = vec![0.0f32; 2048];
        offline.mix_samples(&mut out);
        assert!(
            rms(&out) > 0.1,
            "pre-decoded VOX sentence must render on audio thread"
        );
    }

    #[test]
    fn gap_269_engine_wav_loader_does_not_cache_a_miss_before_fastdl_delivers_the_file() {
        let (mut engine, _offline) = AudioEngine::new_offline();
        let vfs = Vfs::from_memory(Vec::<(String, Vec<u8>)>::new());
        assert!(
            engine
                .load_or_decode_wav(Some(&vfs), "ambience/fastdl.wav")
                .is_none()
        );
        assert!(!engine.is_wav_cached("ambience/fastdl.wav"));
        // FastDL stores the file afterwards; the very next request finds and decodes it.
        assert!(vfs.store_download("sound/ambience/fastdl.wav", &sine_wav(300.0, 2_000)));
        assert!(
            engine
                .load_or_decode_wav(Some(&vfs), "ambience/fastdl.wav")
                .is_some()
        );
        assert!(engine.is_wav_cached("ambience/fastdl.wav"));
        // An existing but undecodable file is a remembered failure, not retried every call.
        assert!(vfs.store_download("sound/ambience/junk.wav", b"definitely not a wav"));
        assert!(
            engine
                .load_or_decode_wav(Some(&vfs), "ambience/junk.wav")
                .is_none()
        );
        assert!(!engine.is_wav_cached("ambience/junk.wav"));
    }

    #[test]
    fn gap_128_load_sentences_merges_layered_vfs_without_disk_root() {
        let vfs = Vfs::from_layered_memory(
            [
                (
                    "valve/sound/sentences.txt".to_string(),
                    b"C0A0_BASE vox/hello\nSHARED_SENT vox/from_valve\n".to_vec(),
                ),
                (
                    "cstrike/sound/sentences.txt".to_string(),
                    b"SHARED_SENT radio/from_cstrike\nCS_ONLY radio/go\n".to_vec(),
                ),
            ],
            cs_vfs::VfsConfig::default(),
        );

        let (mut engine, _offline) = AudioEngine::new_offline();
        engine.load_sentences(&vfs);
        assert_eq!(engine.sentences.get_body("C0A0_BASE"), Some("vox/hello"));
        assert_eq!(engine.sentences.get_body("CS_ONLY"), Some("radio/go"));
        assert_eq!(
            engine.sentences.get_body("SHARED_SENT"),
            Some("radio/from_cstrike")
        );
    }
}

#[cfg(test)]
#[path = "gap_regress_c6_audio.rs"]
mod gap_regress_c6_audio;
