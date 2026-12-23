//! GoldSrc & native `cs16-rs` voice codecs and what the client does with received voice:
//! - Native `cs16-rs` wire header `CSVO` using real RFC 6716 Opus (`libopus` via `opus 0.4` on
//!   native, pure-Rust `opus-pure` on `wasm32`), with pure-Rust IMA-ADPCM as last-resort fallback.
//! - SteamPipe GoldSrc `OPUS_PLC` (`[u64 steam_id][0x0B sample_rate][0x06 outer_len][i16 frame_len][seq][opus]...[-1 reset][0x00 silence][u32 crc32]`).
//! - Classic `voice_miles` (4-bit IMA-ADPCM at 11025 Hz) and `voice_speex` (8000 Hz narrowband,
//!   headerless fixed-size Speex frames, see [`super::speex_codec`]).

use std::collections::{HashMap, VecDeque};

use cs_clientcore::VoiceEvent;

#[cfg(target_arch = "wasm32")]
use super::opus_pure::PureOpusCodec;
pub use super::speex_codec::speex_nb_frame_bytes;
use super::speex_codec::{
    SPEEX_NB_FRAME_SAMPLES, SPEEX_NB_SAMPLE_RATE, SpeexNbDecoder, SpeexNbEncoder,
};

pub const VOICE_SAMPLE_RATE: u32 = 24_000;
pub const VOICE_FRAME_SAMPLES: usize = 480; // 20 ms at 24 kHz

pub const STEAM_VOICE_MAGIC: u8 = 0x0B;
pub const STEAM_CODEC_OPUS_PLC: u8 = 0x06;
pub const STEAM_VOICE_TAG_SILENCE: u8 = 0x00;
pub const STEAM_VOICE_TAG_OPUS_PLC: u8 = 0x06;
pub const STEAM_VOICE_TAG_SAMPLE_RATE: u8 = 0x0B;
pub const STEAM_VOICE_RESET_LEN: i16 = -1;
pub const MAX_STEAM_SILENCE_SAMPLES: usize = 48_000;
pub const DEFAULT_STEAM_VOICE_ID: u64 = 76_561_197_960_265_728;

/// Rate voice is played at.
pub const VOICE_PLAY_RATE: u32 = 11_025;
/// Players that can be heard at once.
const VOICE_CHANNELS: usize = 5;
/// Seconds between a player's first packet and the start of its sound.
const VOICE_START_DELAY: f64 = 0.2;
/// `_snd_mixahead`: the mixer takes the voice this many seconds before it is heard.
const VOICE_MIX_AHEAD: f64 = 0.1;
/// Lost frames concealed at most.
const MAX_CONCEALED: u16 = 10;
/// The buffer `CL_SendVoice` gives Steam for the recorded voice.
const MAX_STEAM_PACKET: usize = 2048;

pub const CSVO_MAGIC: [u8; 4] = *b"CSVO";
pub const CSVO_CODEC_OPUS: u8 = 1;
pub const CSVO_CODEC_ADPCM: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceCodecKind {
    NativeOpus,
    SteamOpusPlc,
    MilesAdpcm,
    SpeexNb { quality: u8 },
    None,
}

impl VoiceCodecKind {
    /// A retail server names no codec: with Steam there the client uses Steam's (`Voice_Init`,
    /// hw.dll `0x10235280`).
    pub fn from_init(codec: &str, quality: u8) -> Self {
        let lower = codec.trim().to_ascii_lowercase();
        if lower == "none" {
            Self::None
        } else if lower.is_empty() || lower.contains("opus_plc") || lower.contains("steam") {
            Self::SteamOpusPlc
        } else if lower.contains("opus") {
            Self::NativeOpus
        } else if lower.contains("miles") {
            Self::MilesAdpcm
        } else if lower.contains("speex") {
            // Retail `voice_speex` maps the raw quality byte itself (unknown values fall back to
            // Speex quality 0), so the byte is kept unclamped.
            Self::SpeexNb { quality }
        } else {
            Self::NativeOpus
        }
    }

    pub fn nominal_sample_rate(self) -> u32 {
        match self {
            Self::NativeOpus | Self::SteamOpusPlc => VOICE_SAMPLE_RATE,
            Self::MilesAdpcm => 11_025,
            Self::SpeexNb { .. } => SPEEX_NB_SAMPLE_RATE,
            Self::None => VOICE_SAMPLE_RATE,
        }
    }
}

/// 4-bit IMA-ADPCM state (used cleanly by `voice_miles` & browser `wasm32` fallback).
#[derive(Debug, Clone, Copy, Default)]
pub struct ImaAdpcmState {
    pub predictor: i32,
    pub step_index: i32,
}

const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

impl ImaAdpcmState {
    fn encode_nibble(&mut self, sample: i16) -> u8 {
        let step = IMA_STEP_TABLE[self.step_index as usize];
        let mut diff = i32::from(sample) - self.predictor;
        let mut nibble = 0u8;
        if diff < 0 {
            nibble = 8;
            diff = -diff;
        }
        let mut delta = step >> 3;
        if diff >= step {
            nibble |= 4;
            diff -= step;
            delta += step;
        }
        if diff >= (step >> 1) {
            nibble |= 2;
            diff -= step >> 1;
            delta += step >> 1;
        }
        if diff >= (step >> 2) {
            nibble |= 1;
            delta += step >> 2;
        }
        if (nibble & 8) != 0 {
            self.predictor -= delta;
        } else {
            self.predictor += delta;
        }
        self.predictor = self.predictor.clamp(-32_768, 32_767);
        self.step_index = (self.step_index + IMA_INDEX_TABLE[usize::from(nibble)]).clamp(0, 88);
        nibble
    }

    fn decode_nibble(&mut self, nibble: u8) -> i16 {
        let step = IMA_STEP_TABLE[self.step_index as usize];
        let mut delta = step >> 3;
        if (nibble & 4) != 0 {
            delta += step;
        }
        if (nibble & 2) != 0 {
            delta += step >> 1;
        }
        if (nibble & 1) != 0 {
            delta += step >> 2;
        }
        if (nibble & 8) != 0 {
            self.predictor -= delta;
        } else {
            self.predictor += delta;
        }
        self.predictor = self.predictor.clamp(-32_768, 32_767);
        self.step_index =
            (self.step_index + IMA_INDEX_TABLE[usize::from(nibble & 15)]).clamp(0, 88);
        self.predictor as i16
    }
}

pub fn encode_ima_adpcm(samples: &[i16]) -> Vec<u8> {
    let mut state = ImaAdpcmState::default();
    if let Some(&first) = samples.first() {
        state.predictor = i32::from(first);
    }
    let mut out = Vec::with_capacity(4 + samples.len().div_ceil(2));
    out.extend_from_slice(&(state.predictor as i16).to_le_bytes());
    out.push(state.step_index as u8);
    out.push(0);
    for pair in samples.chunks(2) {
        let lo = state.encode_nibble(pair[0]);
        let hi = if pair.len() > 1 {
            state.encode_nibble(pair[1])
        } else {
            0
        };
        out.push((hi << 4) | lo);
    }
    out
}

pub fn decode_ima_adpcm(data: &[u8], expected_samples: Option<usize>) -> Option<Vec<i16>> {
    if data.len() < 4 {
        return None;
    }
    let mut state = ImaAdpcmState {
        predictor: i32::from(i16::from_le_bytes([data[0], data[1]])),
        step_index: i32::from(data[2]).clamp(0, 88),
    };
    let mut out = Vec::with_capacity((data.len() - 4) * 2);
    for &b in &data[4..] {
        out.push(state.decode_nibble(b & 0x0F));
        out.push(state.decode_nibble((b >> 4) & 0x0F));
    }
    if let Some(n) = expected_samples {
        out.truncate(n);
    }
    Some(out)
}

/// Chunk decoded from a SteamPipe GoldSrc `VOICE_OPUS_PLC` (`0x06` / `0x00`) payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteamVoiceChunk<'a> {
    OpusFrame { seq: u16, data: &'a [u8] },
    Reset,
    Silence { samples: u16 },
}

/// Parsed SteamPipe GoldSrc `VOICE_OPUS_PLC` wire packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamVoicePacket<'a> {
    pub steam_id: u64,
    pub sample_rate: u16,
    pub chunks: Vec<SteamVoiceChunk<'a>>,
}

/// Encodes a full SteamPipe GoldSrc `VOICE_OPUS_PLC` packet:
/// `[u64 steam_id][0x0B sample_rate][0x06 outer_len][i16 frame_len][seq][opus]...[-1 reset][0x00 silence][u32 crc32]`.
pub fn encode_steam_voice_packet(
    steam_id: u64,
    sample_rate: u16,
    chunks: &[SteamVoiceChunk<'_>],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + chunks.len() * 64);
    out.extend_from_slice(&steam_id.to_le_bytes());
    out.push(STEAM_VOICE_TAG_SAMPLE_RATE);
    out.extend_from_slice(&sample_rate.to_le_bytes());

    let mut opus_len_pos: Option<usize> = None;
    let flush_opus_block = |buf: &mut Vec<u8>, len_pos: &mut Option<usize>| {
        if let Some(pos) = len_pos.take() {
            let payload_len = buf.len().saturating_sub(pos + 2);
            let encoded_len = u16::try_from(payload_len).unwrap_or(u16::MAX).to_le_bytes();
            buf[pos] = encoded_len[0];
            buf[pos + 1] = encoded_len[1];
        }
    };

    for chunk in chunks {
        match *chunk {
            SteamVoiceChunk::OpusFrame { seq, data } => {
                if opus_len_pos.is_none() {
                    out.push(STEAM_VOICE_TAG_OPUS_PLC);
                    opus_len_pos = Some(out.len());
                    out.extend_from_slice(&0u16.to_le_bytes());
                }
                let frame_len =
                    i16::try_from(data.len().min(i16::MAX as usize)).unwrap_or(i16::MAX);
                out.extend_from_slice(&frame_len.to_le_bytes());
                out.extend_from_slice(&seq.to_le_bytes());
                out.extend_from_slice(&data[..frame_len as usize]);
            }
            SteamVoiceChunk::Reset => {
                if opus_len_pos.is_none() {
                    out.push(STEAM_VOICE_TAG_OPUS_PLC);
                    opus_len_pos = Some(out.len());
                    out.extend_from_slice(&0u16.to_le_bytes());
                }
                out.extend_from_slice(&STEAM_VOICE_RESET_LEN.to_le_bytes());
            }
            SteamVoiceChunk::Silence { samples } => {
                flush_opus_block(&mut out, &mut opus_len_pos);
                out.push(STEAM_VOICE_TAG_SILENCE);
                out.extend_from_slice(&samples.to_le_bytes());
            }
        }
    }
    flush_opus_block(&mut out, &mut opus_len_pos);

    let crc = crc32fast::hash(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

/// SteamPipe GoldSrc `OPUS_PLC` wire packet encoder (CRC32 validated).
pub fn encode_steam_opus_plc(
    steam_id: u64,
    sample_rate: u16,
    seq: u16,
    opus_frame: &[u8],
) -> Vec<u8> {
    encode_steam_voice_packet(
        steam_id,
        sample_rate,
        &[SteamVoiceChunk::OpusFrame {
            seq,
            data: opus_frame,
        }],
    )
}

/// Encodes an end-of-spurt SteamPipe `VOICE_OPUS_PLC` reset (`frame_len = -1`) packet.
pub fn encode_steam_opus_plc_reset(steam_id: u64, sample_rate: u16) -> Vec<u8> {
    encode_steam_voice_packet(steam_id, sample_rate, &[SteamVoiceChunk::Reset])
}

/// Decoded SteamPipe GoldSrc `OPUS_PLC` payload: `(sample_rate, Vec<(seq, opus_chunk)>)`.
pub type SteamOpusPlcPacket<'a> = (u16, Vec<(u16, &'a [u8])>);

/// Validates CRC32 and parses the full SteamPipe `VOICE_OPUS_PLC` packet grammar
/// (`0x0B` sample rate, `0x06` outer-length framed Opus + `-1` resets, `0x00` silence).
pub fn parse_steam_voice_packet(packet: &[u8]) -> Option<SteamVoicePacket<'_>> {
    if packet.len() < 15 {
        return None;
    }
    let (body, crc_bytes) = packet.split_at(packet.len() - 4);
    let expected_crc = u32::from_le_bytes([crc_bytes[0], crc_bytes[1], crc_bytes[2], crc_bytes[3]]);
    if crc32fast::hash(body) != expected_crc {
        return None;
    }
    let steam_id = u64::from_le_bytes([
        body[0], body[1], body[2], body[3], body[4], body[5], body[6], body[7],
    ]);
    let mut sample_rate = VOICE_SAMPLE_RATE as u16;
    let mut chunks = Vec::new();
    let mut pos = 8usize;
    while pos < body.len() {
        let tag = body[pos];
        pos += 1;
        match tag {
            STEAM_VOICE_TAG_SAMPLE_RATE => {
                if pos + 2 > body.len() {
                    return None;
                }
                sample_rate = u16::from_le_bytes([body[pos], body[pos + 1]]);
                pos += 2;
            }
            STEAM_VOICE_TAG_OPUS_PLC => {
                if pos + 2 > body.len() {
                    return None;
                }
                let outer_len = usize::from(u16::from_le_bytes([body[pos], body[pos + 1]]));
                pos += 2;
                if outer_len == 0 || pos + outer_len > body.len() {
                    return None;
                }
                let end = pos + outer_len;
                while pos < end {
                    if pos + 2 > end {
                        return None;
                    }
                    let frame_len = i16::from_le_bytes([body[pos], body[pos + 1]]);
                    pos += 2;
                    if frame_len == STEAM_VOICE_RESET_LEN {
                        chunks.push(SteamVoiceChunk::Reset);
                    } else if frame_len > 0 {
                        let len = frame_len as usize;
                        if pos + 2 + len > end {
                            return None;
                        }
                        let seq = u16::from_le_bytes([body[pos], body[pos + 1]]);
                        pos += 2;
                        chunks.push(SteamVoiceChunk::OpusFrame {
                            seq,
                            data: &body[pos..pos + len],
                        });
                        pos += len;
                    } else {
                        return None;
                    }
                }
            }
            STEAM_VOICE_TAG_SILENCE => {
                if pos + 2 > body.len() {
                    return None;
                }
                let samples = u16::from_le_bytes([body[pos], body[pos + 1]]);
                pos += 2;
                chunks.push(SteamVoiceChunk::Silence { samples });
            }
            _ => return None,
        }
    }
    (!chunks.is_empty()).then_some(SteamVoicePacket {
        steam_id,
        sample_rate,
        chunks,
    })
}

/// Validates CRC32 & framing of a SteamPipe GoldSrc `OPUS_PLC` packet, returning `(sample_rate, Vec<(seq, opus_chunk)>)`.
pub fn decode_steam_opus_plc(packet: &[u8]) -> Option<SteamOpusPlcPacket<'_>> {
    let parsed = parse_steam_voice_packet(packet)?;
    let frames: Vec<(u16, &[u8])> = parsed
        .chunks
        .into_iter()
        .filter_map(|chunk| match chunk {
            SteamVoiceChunk::OpusFrame { seq, data } => Some((seq, data)),
            SteamVoiceChunk::Reset | SteamVoiceChunk::Silence { .. } => None,
        })
        .collect();
    (!frames.is_empty()).then_some((parsed.sample_rate, frames))
}

/// Result of per-packet codec sniffing on incoming `svc_voicedata` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SniffedVoicePacket {
    CsvoOpus {
        seq: u16,
    },
    CsvoAdpcm {
        seq: u16,
    },
    SteamOpusPlc {
        first_seq: Option<u16>,
        sample_rate: u16,
        has_reset: bool,
        has_silence: bool,
    },
    /// Raw headerless `voice_speex` frames (identified by the `svc_voiceinit` codec).
    SpeexNb {
        quality: u8,
    },
    /// Raw headerless `voice_miles` IMA-ADPCM (identified by the `svc_voiceinit` codec).
    MilesAdpcm,
    /// Unframed bytes that match no known wire format for the negotiated codec; dropped.
    Unrecognized,
}

/// Detects the wire codec of a single voice packet. Self-describing framings (`CSVO`, SteamPipe
/// `OPUS_PLC` with a valid CRC32) are recognised regardless of `svc_voiceinit`; headerless
/// `voice_speex` / `voice_miles` payloads carry no marker at all, so they are classified by
/// the codec the server announced in `svc_voiceinit` (`codec`).
pub fn sniff_voice_packet(data: &[u8], codec: VoiceCodecKind) -> SniffedVoicePacket {
    if let Some((seq, tag, _)) = parse_csvo_packet(data) {
        return match tag {
            CSVO_CODEC_OPUS => SniffedVoicePacket::CsvoOpus { seq },
            CSVO_CODEC_ADPCM => SniffedVoicePacket::CsvoAdpcm { seq },
            _ => SniffedVoicePacket::Unrecognized,
        };
    }
    if let Some(steam) = parse_steam_voice_packet(data) {
        let first_seq = steam.chunks.iter().find_map(|c| match c {
            SteamVoiceChunk::OpusFrame { seq, .. } => Some(*seq),
            _ => None,
        });
        let has_reset = steam
            .chunks
            .iter()
            .any(|c| matches!(c, SteamVoiceChunk::Reset));
        let has_silence = steam
            .chunks
            .iter()
            .any(|c| matches!(c, SteamVoiceChunk::Silence { .. }));
        return SniffedVoicePacket::SteamOpusPlc {
            first_seq,
            sample_rate: steam.sample_rate,
            has_reset,
            has_silence,
        };
    }
    match codec {
        VoiceCodecKind::SpeexNb { quality } if data.len() >= speex_nb_frame_bytes(quality) => {
            SniffedVoicePacket::SpeexNb { quality }
        }
        VoiceCodecKind::MilesAdpcm if !data.is_empty() => SniffedVoicePacket::MilesAdpcm,
        _ => SniffedVoicePacket::Unrecognized,
    }
}

/// Encode `CSVO` native packet (`[CSVO][seq LE u16][codec_tag][payload]`).
pub fn encode_csvo_packet(seq: u16, codec_tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(7 + payload.len());
    out.extend_from_slice(&CSVO_MAGIC);
    out.extend_from_slice(&seq.to_le_bytes());
    out.push(codec_tag);
    out.extend_from_slice(payload);
    out
}

pub fn parse_csvo_packet(packet: &[u8]) -> Option<(u16, u8, &[u8])> {
    if packet.len() < 7 || packet[0..4] != CSVO_MAGIC {
        return None;
    }
    let seq = u16::from_le_bytes([packet[4], packet[5]]);
    let tag = packet[6];
    Some((seq, tag, &packet[7..]))
}

/// 11025 Hz mono from whatever rate the voice codec decodes at: the mean over each output sample.
#[derive(Debug, Clone, Default)]
struct VoiceRate {
    sum: f32,
    filled: f32,
}

impl VoiceRate {
    fn convert(&mut self, rate: u32, pcm: &[f32]) -> Vec<i16> {
        let share = VOICE_PLAY_RATE as f32 / rate.max(1) as f32;
        let mut out = Vec::with_capacity((pcm.len() as f32 * share) as usize + 1);
        for &s in pcm {
            let s = if s.is_finite() { s } else { 0.0 };
            let mut rest = share;
            while self.filled + rest >= 1.0 {
                let part = 1.0 - self.filled;
                out.push(((self.sum + s * part) * 32_768.0) as i16);
                rest -= part;
                (self.sum, self.filled) = (0.0, 0.0);
            }
            self.sum += s * rest;
            self.filled += rest;
        }
        out
    }
}

/// `voice_avggain`, `voice_maxgain` and `voice_scale` (with the player's own volume), read when
/// a player starts to talk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceGain {
    pub avg: f32,
    pub max: f32,
    pub scale: f32,
}

/// Samples between two changes of the gain.
const AGC_BLOCK: i32 = 128;

/// The gain control of received voice (`CAutoGain`, hw.dll `0x10232640`). The original never
/// moves its position in the block, so the end of every packet also ends a block.
#[derive(Debug, Clone)]
pub struct AutoGain {
    gain: VoiceGain,
    current: f32,
    next: f32,
    /// The gain of the first sample and its change per sample, both times 128.
    fixed: i32,
    step: i32,
}

/// `(int)` of a double on x86: `0x80000000` for what does not fit.
fn x86_int(v: f64) -> i32 {
    let v = v.trunc();
    if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v) {
        v as i32
    } else {
        i32::MIN
    }
}

impl AutoGain {
    pub fn new(gain: VoiceGain) -> Self {
        Self {
            gain,
            current: 1.0,
            next: 1.0,
            fixed: AGC_BLOCK,
            step: 0,
        }
    }

    pub fn process(&mut self, samples: &mut [i16]) {
        for block in samples.chunks_mut(AGC_BLOCK as usize) {
            let (mut total, mut max) = (0i32, 0i32);
            for (i, s) in block.iter_mut().enumerate() {
                let v = i32::from(*s);
                total += v.abs();
                max = max.max(v.abs());
                let gain = self.fixed.wrapping_add(self.step.wrapping_mul(i as i32));
                *s = (v.wrapping_mul(gain) >> 7).clamp(-32_768, 32_767) as i16;
            }
            self.current = self.next;
            self.fixed = x86_int(f64::from(self.current) * 128.0);
            let mean = total / AGC_BLOCK;
            let level = (max - mean) as f32 * self.gain.avg + mean as f32;
            let wanted = 32_767.0 / level;
            let wanted = if wanted > self.gain.max {
                self.gain.max
            } else {
                wanted
            };
            self.next = wanted * self.gain.scale;
            self.step =
                x86_int(f64::from((self.next - self.current) / (AGC_BLOCK - 1) as f32) * 128.0);
        }
    }
}

/// A player's received voice on its way to the mixer (`CVoiceChannel`).
#[derive(Debug, Clone)]
pub struct VoiceReceiver {
    rate: VoiceRate,
    gain: AutoGain,
    /// Place of the next output sample in the next packet.
    pos: f64,
}

impl VoiceReceiver {
    /// `Voice_AssignChannel` (hw.dll `0x10234ad0`).
    pub fn new(gain: VoiceGain) -> Self {
        Self {
            rate: VoiceRate::default(),
            gain: AutoGain::new(gain),
            pos: 0.999,
        }
    }

    /// `Voice_AddIncomingData` (hw.dll `0x10234670`) for one whole packet, at 11025 Hz.
    pub fn add(&mut self, sample_rate: u32, pcm: &[f32]) -> Vec<i16> {
        let mut src = self.rate.convert(sample_rate, pcm);
        self.add_decoded(&mut src)
    }

    /// The same for samples that are at 11025 Hz already.
    pub fn add_decoded(&mut self, src: &mut [i16]) -> Vec<i16> {
        self.gain.process(src);
        let mut out = Vec::with_capacity(src.len());
        let mut pos = self.pos;
        while pos < src.len() as f64 - 1.0 {
            let at = pos as usize;
            let (a, b) = (f64::from(src[at]), f64::from(src[at + 1]));
            out.push(((pos - pos.floor()) * (b - a) + a) as i32 as i16);
            pos += 1.0;
        }
        self.pos = pos - pos.floor();
        out
    }
}

/// A player whose voice plays, or waits to.
#[derive(Debug, Clone)]
struct Talker {
    receiver: VoiceReceiver,
    /// When the sound starts and when it has used up what came in.
    start: f64,
    until: f64,
}

/// Opus backend: `libopus` on native targets, pure-Rust `opus-pure` on `wasm32`.
#[cfg(not(target_arch = "wasm32"))]
type OpusBackend = NativeOpusCodec;
#[cfg(target_arch = "wasm32")]
type OpusBackend = PureOpusCodec;

#[cfg(not(target_arch = "wasm32"))]
fn sanitize_opus_rate(rate: u32) -> u32 {
    match rate {
        8_000 | 12_000 | 16_000 | 24_000 | 48_000 => rate,
        _ => VOICE_SAMPLE_RATE,
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct NativeOpusCodec {
    encoder: opus::Encoder,
    decoders: HashMap<u8, (u32, opus::Decoder)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl NativeOpusCodec {
    fn new_encoder() -> Option<opus::Encoder> {
        let mut encoder = opus::Encoder::new(
            VOICE_SAMPLE_RATE,
            opus::Channels::Mono,
            opus::Application::Voip,
        )
        .ok()?;
        let _ = encoder.set_bitrate(opus::Bitrate::Bits(24_000));
        Some(encoder)
    }

    fn new() -> Option<Self> {
        let encoder = Self::new_encoder()?;
        Some(Self {
            encoder,
            decoders: HashMap::new(),
        })
    }

    fn reset_encoder(&mut self) {
        if let Some(enc) = Self::new_encoder() {
            self.encoder = enc;
        }
    }

    fn reset_decoder(&mut self, slot: u8) {
        self.decoders.remove(&slot);
    }

    fn encode_frame(&mut self, pcm_i16: &[i16]) -> Option<Vec<u8>> {
        let mut out = vec![0u8; 512];
        let len = self.encoder.encode(pcm_i16, &mut out).ok()?;
        out.truncate(len);
        Some(out)
    }

    fn decode_frame(
        &mut self,
        slot: u8,
        sample_rate: u32,
        payload: Option<&[u8]>,
    ) -> Option<Vec<i16>> {
        let rate = sanitize_opus_rate(sample_rate);
        let needs_new = self
            .decoders
            .get(&slot)
            .is_none_or(|(existing_rate, _)| *existing_rate != rate);
        if needs_new {
            let dec = opus::Decoder::new(rate, opus::Channels::Mono).ok()?;
            self.decoders.insert(slot, (rate, dec));
        }
        let (_, dec) = self.decoders.get_mut(&slot)?;
        let plc_frame = (rate as usize) / 50;
        let max_frame = (plc_frame).max(VOICE_FRAME_SAMPLES) * 2;
        let mut out = vec![0i16; max_frame];
        let samples = match payload {
            Some(bytes) => dec.decode(bytes, &mut out, false).ok()?,
            // Opus built-in PLC: conceal exactly one 20 ms frame.
            None => dec.decode(&[], &mut out[..plc_frame], false).ok()?,
        };
        out.truncate(samples);
        Some(out)
    }
}

/// Something recorded that waits for a packet.
enum Outgoing {
    /// An Opus frame or the end of the recording; all that wait share one Steam packet.
    Steam(Option<(u16, Vec<u8>)>),
    Packet(Vec<u8>),
}

pub struct VoiceManager {
    codec: VoiceCodecKind,
    quality: u8,
    steam_compat: bool,
    steam_id: u64,
    was_recording: bool,
    transmitted_in_spurt: bool,
    send_seq: u16,
    capture_buf: Vec<f32>,
    /// Packets that came in and were not decoded yet: player, bytes, time.
    incoming: VecDeque<(u8, Vec<u8>, f64)>,
    /// Number of the frame each player sends next.
    expected: HashMap<u8, u16>,
    talkers: HashMap<u8, Talker>,
    outgoing: VecDeque<Outgoing>,
    opus: Option<OpusBackend>,
    speex_decoders: HashMap<u8, SpeexNbDecoder>,
    speex_encoder: Option<SpeexNbEncoder>,
}

impl Default for VoiceManager {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceManager {
    pub fn new() -> Self {
        Self {
            codec: VoiceCodecKind::NativeOpus,
            quality: 3,
            steam_compat: true,
            steam_id: DEFAULT_STEAM_VOICE_ID,
            was_recording: false,
            transmitted_in_spurt: false,
            send_seq: 0,
            capture_buf: Vec::with_capacity(VOICE_FRAME_SAMPLES * 2),
            incoming: VecDeque::new(),
            expected: HashMap::new(),
            talkers: HashMap::new(),
            outgoing: VecDeque::new(),
            opus: OpusBackend::new(),
            speex_decoders: HashMap::new(),
            speex_encoder: None,
        }
    }

    pub fn codec(&self) -> VoiceCodecKind {
        self.codec
    }

    pub fn quality(&self) -> u8 {
        self.quality
    }

    pub fn steam_compat(&self) -> bool {
        self.steam_compat
    }

    pub fn set_steam_compat(&mut self, enabled: bool) {
        self.steam_compat = enabled;
    }

    pub fn steam_id(&self) -> u64 {
        self.steam_id
    }

    pub fn set_steam_id(&mut self, steam_id: u64) {
        self.steam_id = steam_id;
    }

    /// Updates `-voicerecord` / `+voicerecord` state. When a transmission spurt ends in
    /// Steam compat mode (`voice_steam_compat 1`), emits a `frame_len = -1` reset packet.
    pub fn set_recording(&mut self, recording: bool) {
        if self.was_recording && !recording {
            self.flush_speex_tail();
            self.capture_buf.clear();
            if self.transmitted_in_spurt {
                self.transmitted_in_spurt = false;
                if self.uses_steam_outbound() {
                    // The receiver counts from 0 after a reset (as the open ReVoice decoder
                    // does; Steam's own was not read).
                    self.push_outgoing(Outgoing::Steam(None));
                    self.send_seq = 0;
                    self.reset_opus_encoder();
                }
            }
        }
        self.was_recording = recording;
    }

    /// Retail frame codecs flush a partial frame zero-padded when the spurt ends (`bFinal`).
    fn flush_speex_tail(&mut self) {
        let VoiceCodecKind::SpeexNb { quality } = self.codec else {
            return;
        };
        if self.uses_steam_outbound()
            || self.steam_compat
            || self.capture_buf.is_empty()
            || self.capture_buf.len() >= SPEEX_NB_FRAME_SAMPLES
        {
            return;
        }
        let mut pcm_i16: Vec<i16> = self
            .capture_buf
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32_767.0).round() as i16)
            .collect();
        pcm_i16.resize(SPEEX_NB_FRAME_SAMPLES, 0);
        if let Some(pkt) = self.encode_speex_frame(quality, &pcm_i16) {
            self.push_outgoing(Outgoing::Packet(pkt));
        }
    }

    fn push_outgoing(&mut self, pkt: Outgoing) {
        if self.outgoing.len() >= 64 {
            self.outgoing.pop_front();
        }
        self.outgoing.push_back(pkt);
    }

    fn uses_steam_outbound(&self) -> bool {
        let has_opus = self.opus.is_some();
        if !has_opus || self.codec == VoiceCodecKind::None {
            return false;
        }
        match self.codec {
            VoiceCodecKind::SteamOpusPlc => true,
            VoiceCodecKind::NativeOpus
            | VoiceCodecKind::MilesAdpcm
            | VoiceCodecKind::SpeexNb { .. } => self.steam_compat,
            VoiceCodecKind::None => false,
        }
    }

    fn reset_opus_encoder(&mut self) {
        if let Some(ref mut opus) = self.opus {
            opus.reset_encoder();
        }
    }

    fn reset_opus_decoder(&mut self, slot: u8) {
        if let Some(ref mut opus) = self.opus {
            opus.reset_decoder(slot);
        }
    }

    pub fn handle_event(&mut self, ev: VoiceEvent, now: f64) {
        match ev {
            VoiceEvent::Init { codec, quality } => {
                self.codec = VoiceCodecKind::from_init(&codec, quality);
                self.quality = quality;
                // A new `svc_voiceinit` restarts every codec stream (frame size may change).
                self.speex_decoders.clear();
                self.speex_encoder = None;
                self.incoming.clear();
                self.talkers.clear();
                for (slot, _) in std::mem::take(&mut self.expected) {
                    self.reset_opus_decoder(slot);
                }
            }
            VoiceEvent::Data { player_slot, data } => {
                self.push_incoming_packet(player_slot, &data, now);
            }
        }
    }

    pub fn push_incoming_packet(&mut self, player_slot: u8, data: &[u8], now: f64) {
        if data.is_empty() {
            return;
        }
        if self.incoming.len() >= 256 {
            self.incoming.pop_front();
        }
        self.incoming.push_back((player_slot, data.to_vec(), now));
    }

    pub fn push_mic_samples(
        &mut self,
        mono_samples: &[f32],
        input_sample_rate: u32,
        now: f64,
        voice_enable: bool,
        voice_loopback: bool,
    ) {
        if !voice_enable || self.codec == VoiceCodecKind::None || mono_samples.is_empty() {
            return;
        }
        let outbound_steam = self.uses_steam_outbound();
        let compat_adpcm_fallback = self.steam_compat
            && !outbound_steam
            && matches!(
                self.codec,
                VoiceCodecKind::SpeexNb { .. } | VoiceCodecKind::MilesAdpcm
            );
        let target_rate = if outbound_steam || compat_adpcm_fallback {
            VOICE_SAMPLE_RATE
        } else {
            self.codec.nominal_sample_rate()
        };
        resample_into(
            mono_samples,
            input_sample_rate.max(8000),
            target_rate,
            &mut self.capture_buf,
        );

        let frame_len = if outbound_steam || compat_adpcm_fallback {
            VOICE_FRAME_SAMPLES
        } else {
            match self.codec {
                VoiceCodecKind::NativeOpus | VoiceCodecKind::SteamOpusPlc => VOICE_FRAME_SAMPLES,
                VoiceCodecKind::MilesAdpcm => 512,
                VoiceCodecKind::SpeexNb { .. } => 160,
                VoiceCodecKind::None => return,
            }
        };

        while self.capture_buf.len() >= frame_len {
            let pcm_i16: Vec<i16> = self
                .capture_buf
                .drain(..frame_len)
                .map(|s| (s.clamp(-1.0, 1.0) * 32_767.0).round() as i16)
                .collect();
            let seq = self.send_seq;
            self.send_seq = self.send_seq.wrapping_add(1);
            if let Some(frame) =
                self.encode_packet(seq, &pcm_i16, outbound_steam, compat_adpcm_fallback)
            {
                self.was_recording = true;
                self.transmitted_in_spurt = true;
                if voice_loopback {
                    let pkt = match &frame {
                        Outgoing::Packet(pkt) => pkt.clone(),
                        Outgoing::Steam(frame) => self.steam_packet(std::slice::from_ref(frame)),
                    };
                    self.push_incoming_packet(255, &pkt, now);
                }
                self.push_outgoing(frame);
            }
        }
    }

    fn encode_packet(
        &mut self,
        seq: u16,
        pcm_i16: &[i16],
        outbound_steam: bool,
        compat_adpcm_fallback: bool,
    ) -> Option<Outgoing> {
        if outbound_steam
            && let Some(ref mut opus) = self.opus
            && let Some(payload) = opus.encode_frame(pcm_i16)
        {
            return Some(Outgoing::Steam(Some((seq, payload))));
        }
        if compat_adpcm_fallback {
            let adpcm = encode_ima_adpcm(pcm_i16);
            return Some(Outgoing::Packet(encode_csvo_packet(
                seq,
                CSVO_CODEC_ADPCM,
                &adpcm,
            )));
        }
        match self.codec {
            VoiceCodecKind::NativeOpus => {
                if let Some(ref mut opus) = self.opus
                    && let Some(payload) = opus.encode_frame(pcm_i16)
                {
                    return Some(Outgoing::Packet(encode_csvo_packet(
                        seq,
                        CSVO_CODEC_OPUS,
                        &payload,
                    )));
                }
                let adpcm = encode_ima_adpcm(pcm_i16);
                Some(Outgoing::Packet(encode_csvo_packet(
                    seq,
                    CSVO_CODEC_ADPCM,
                    &adpcm,
                )))
            }
            VoiceCodecKind::SteamOpusPlc => {
                if let Some(ref mut opus) = self.opus
                    && let Some(payload) = opus.encode_frame(pcm_i16)
                {
                    return Some(Outgoing::Steam(Some((seq, payload))));
                }
                let adpcm = encode_ima_adpcm(pcm_i16);
                Some(Outgoing::Packet(encode_csvo_packet(
                    seq,
                    CSVO_CODEC_ADPCM,
                    &adpcm,
                )))
            }
            VoiceCodecKind::MilesAdpcm => Some(Outgoing::Packet(encode_ima_adpcm(pcm_i16))),
            VoiceCodecKind::SpeexNb { quality } => self
                .encode_speex_frame(quality, pcm_i16)
                .map(Outgoing::Packet),
            VoiceCodecKind::None => None,
        }
    }

    /// Encodes one 160-sample frame as a raw, headerless retail `voice_speex` frame.
    fn encode_speex_frame(&mut self, quality: u8, pcm_i16: &[i16]) -> Option<Vec<u8>> {
        if self
            .speex_encoder
            .as_ref()
            .map(SpeexNbEncoder::voice_quality)
            != Some(quality)
        {
            self.speex_encoder = SpeexNbEncoder::new(quality);
        }
        self.speex_encoder.as_mut()?.encode_frame(pcm_i16)
    }

    fn steam_packet(&self, frames: &[Option<(u16, Vec<u8>)>]) -> Vec<u8> {
        let chunks: Vec<SteamVoiceChunk<'_>> = frames
            .iter()
            .map(|frame| match frame {
                Some((seq, data)) => SteamVoiceChunk::OpusFrame { seq: *seq, data },
                None => SteamVoiceChunk::Reset,
            })
            .collect();
        encode_steam_voice_packet(self.steam_id, VOICE_SAMPLE_RATE as u16, &chunks)
    }

    /// What was recorded since the last call: as `CL_SendVoice` (hw.dll `0x101d24f0`) takes it
    /// from Steam, one packet of at most 2048 bytes. Codecs that carry one frame per packet
    /// give all their packets.
    pub fn take_outgoing(&mut self) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        let mut frames = Vec::new();
        // Steam id, sample rate, length of the Opus block, checksum.
        let mut size = 8 + 3 + 3 + 4;
        while let Some(next) = self.outgoing.front() {
            if let Outgoing::Steam(frame) = next {
                size += frame.as_ref().map_or(2, |(_, data)| 4 + data.len());
                if size > MAX_STEAM_PACKET {
                    break;
                }
            }
            match self.outgoing.pop_front() {
                Some(Outgoing::Steam(frame)) => frames.push(frame),
                Some(Outgoing::Packet(pkt)) => packets.push(pkt),
                None => break,
            }
        }
        if !frames.is_empty() {
            packets.push(self.steam_packet(&frames));
        }
        packets
    }

    /// Decodes what came in: `(player, sample rate, samples)` of every packet, without samples
    /// when it could not be decoded.
    pub fn drain_decoded(&mut self, voice_enable: bool) -> Vec<(u8, u32, Vec<f32>)> {
        self.decode_incoming(voice_enable, |_, _, _| true)
            .into_iter()
            .map(|(slot, rate, pcm, _)| (slot, rate, pcm))
            .collect()
    }

    /// `wanted` is asked about each packet before it is decoded.
    fn decode_incoming(
        &mut self,
        voice_enable: bool,
        mut wanted: impl FnMut(&mut HashMap<u8, Talker>, u8, f64) -> bool,
    ) -> Vec<(u8, u32, Vec<f32>, f64)> {
        let mut out = Vec::new();
        for (slot, data, at) in std::mem::take(&mut self.incoming) {
            if voice_enable && wanted(&mut self.talkers, slot, at) {
                let (rate, pcm) = self.decode_packet(slot, &data);
                out.push((slot, rate, pcm, at));
            }
        }
        out
    }

    /// Decodes what came in for the mixer: `(player, samples at 11025 Hz)` of every packet that
    /// got one of the five voice channels. `gain` gives the settings of a player that starts to
    /// talk, `None` for one that is not to be heard.
    pub fn drain_played(
        &mut self,
        voice_enable: bool,
        gain: impl Fn(u8) -> Option<VoiceGain>,
    ) -> Vec<(u8, Vec<i16>)> {
        if !voice_enable {
            // `Voice_Idle` shuts the voice system down.
            self.talkers.clear();
        }
        // The channel is taken before the packet is decoded.
        let decoded = self.decode_incoming(voice_enable, |talkers, slot, at| {
            let Some(gain) = gain(slot) else {
                return false;
            };
            talkers.retain(|_, t| at < t.until.max(t.start));
            if talkers.contains_key(&slot) {
                return true;
            }
            if talkers.len() >= VOICE_CHANNELS {
                return false;
            }
            let start = at + VOICE_START_DELAY;
            talkers.insert(
                slot,
                Talker {
                    receiver: VoiceReceiver::new(gain),
                    start,
                    until: start - VOICE_MIX_AHEAD,
                },
            );
            true
        });
        decoded
            .into_iter()
            .filter_map(|(slot, rate, pcm, _)| {
                let talker = self.talkers.get_mut(&slot)?;
                let samples = talker.receiver.add(rate, &pcm);
                talker.until += samples.len() as f64 / f64::from(VOICE_PLAY_RATE);
                Some((slot, samples))
            })
            .collect()
    }

    /// Follows the frame numbers of a player: a lower one than expected starts the decoder anew,
    /// after a gap at most ten lost frames are concealed. This is what the open ReVoice decoder
    /// does with Steam's packets; Steam's own was not read.
    fn follow_seq(&mut self, slot: u8, seq: u16, first: u16, rate: u32, opus: bool) -> Vec<f32> {
        let expected = self
            .expected
            .insert(slot, seq.wrapping_add(1))
            .unwrap_or(first);
        if seq < expected {
            self.reset_opus_decoder(slot);
            return Vec::new();
        }
        let mut pcm = Vec::new();
        for _ in 0..(seq - expected).min(MAX_CONCEALED) {
            let frame = self
                .opus
                .as_mut()
                .filter(|_| opus)
                .and_then(|o| o.decode_frame(slot, rate, None));
            match frame {
                Some(frame) => pcm.extend(to_f32(frame)),
                None => pcm.resize(pcm.len() + rate as usize / 50, 0.0),
            }
        }
        pcm
    }

    fn decode_packet(&mut self, slot: u8, pkt: &[u8]) -> (u32, Vec<f32>) {
        let nothing = (VOICE_SAMPLE_RATE, Vec::new());
        if let Some((seq, tag, payload)) = parse_csvo_packet(pkt) {
            let opus = tag == CSVO_CODEC_OPUS;
            if !opus && tag != CSVO_CODEC_ADPCM {
                return nothing;
            }
            let mut pcm = self.follow_seq(slot, seq, seq, VOICE_SAMPLE_RATE, opus);
            let frame = if opus {
                self.opus
                    .as_mut()
                    .and_then(|o| o.decode_frame(slot, VOICE_SAMPLE_RATE, Some(payload)))
            } else {
                decode_ima_adpcm(payload, None)
            };
            pcm.extend(to_f32(frame.unwrap_or_default()));
            return (VOICE_SAMPLE_RATE, pcm);
        }
        if let Some(steam) = parse_steam_voice_packet(pkt) {
            let rate = u32::from(steam.sample_rate);
            let mut pcm = Vec::new();
            for chunk in steam.chunks {
                match chunk {
                    SteamVoiceChunk::OpusFrame { seq, data } => {
                        pcm.extend(self.follow_seq(slot, seq, 0, rate, true));
                        if let Some(ref mut opus) = self.opus
                            && let Some(frame) = opus.decode_frame(slot, rate, Some(data))
                        {
                            pcm.extend(to_f32(frame));
                        }
                    }
                    SteamVoiceChunk::Silence { samples } => {
                        // No more than a second in one packet.
                        let count = usize::from(samples).min(MAX_STEAM_SILENCE_SAMPLES);
                        pcm.resize((pcm.len() + count).min((rate as usize).max(pcm.len())), 0.0);
                    }
                    SteamVoiceChunk::Reset => {
                        self.reset_opus_decoder(slot);
                        self.expected.insert(slot, 0);
                    }
                }
            }
            return (rate, pcm);
        }
        // Headerless payloads are only meaningful for the codec the server announced.
        match self.codec {
            VoiceCodecKind::SpeexNb { quality } => {
                let decoder = match self.speex_decoders.entry(slot) {
                    std::collections::hash_map::Entry::Occupied(e) => Some(e.into_mut()),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        SpeexNbDecoder::new().map(|d| e.insert(d))
                    }
                };
                let pcm = decoder.and_then(|d| d.decode(quality, pkt));
                (SPEEX_NB_SAMPLE_RATE, to_f32(pcm.unwrap_or_default()))
            }
            VoiceCodecKind::MilesAdpcm => (
                11_025,
                to_f32(decode_ima_adpcm(pkt, None).unwrap_or_default()),
            ),
            _ => nothing,
        }
    }

    /// The players whose voice sounds now (`HUD_VoiceStatus`): from the start of the sound,
    /// 0.2 s after the first packet, until the mixer has taken all that came in.
    pub fn active_speakers(&self, now: f64) -> Vec<u8> {
        let mut active: Vec<u8> = self
            .talkers
            .iter()
            .filter_map(|(&slot, t)| (t.start <= now && now < t.until).then_some(slot))
            .collect();
        active.sort_unstable();
        active
    }

    /// The microphone sign follows the recording itself, not what is said
    /// (`HUD_VoiceStatus(-1, ..)`).
    pub fn is_local_transmitting(&self) -> bool {
        self.was_recording
    }
}

fn to_f32(pcm: Vec<i16>) -> Vec<f32> {
    pcm.into_iter().map(|s| f32::from(s) / 32_768.0).collect()
}

fn resample_into(src: &[f32], src_rate: u32, dst_rate: u32, dst: &mut Vec<f32>) {
    if src_rate == dst_rate {
        dst.extend_from_slice(src);
        return;
    }
    let ratio = f64::from(src_rate) / f64::from(dst_rate);
    let out_len = ((src.len() as f64) / ratio).floor() as usize;
    for i in 0..out_len {
        let pos = (i as f64) * ratio;
        let idx = pos as usize;
        let frac = (pos - (idx as f64)) as f32;
        let s0 = src[idx.min(src.len() - 1)];
        let s1 = src[(idx + 1).min(src.len() - 1)];
        dst.push(s0 + (s1 - s0) * frac);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_steam_opus_plc_wire_layout_with_reset_and_silence() {
        let steam_id: u64 = 0x0110_0001_0000_04D2;
        let opus_bytes = [0xF8u8, 0x11, 0x22, 0x33];
        let pkt = encode_steam_voice_packet(
            steam_id,
            24_000,
            &[
                SteamVoiceChunk::OpusFrame {
                    seq: 7,
                    data: &opus_bytes,
                },
                SteamVoiceChunk::Reset,
                SteamVoiceChunk::Silence { samples: 480 },
            ],
        );

        let mut expected_body = Vec::new();
        expected_body.extend_from_slice(&steam_id.to_le_bytes()); // 8 bytes
        expected_body.push(0x0B); // SampleRate tag
        expected_body.extend_from_slice(&24_000u16.to_le_bytes());
        expected_body.push(0x06); // OpusPLC tag
        // outer_len = 2 (frame_len) + 2 (seq) + 4 (opus) + 2 (-1 reset) = 10
        expected_body.extend_from_slice(&10u16.to_le_bytes());
        expected_body.extend_from_slice(&4i16.to_le_bytes());
        expected_body.extend_from_slice(&7u16.to_le_bytes());
        expected_body.extend_from_slice(&opus_bytes);
        expected_body.extend_from_slice(&(-1i16).to_le_bytes());
        expected_body.push(0x00); // Silence tag
        expected_body.extend_from_slice(&480u16.to_le_bytes());

        let expected_crc = crc32fast::hash(&expected_body);
        let mut expected = expected_body;
        expected.extend_from_slice(&expected_crc.to_le_bytes());

        assert_eq!(pkt, expected);

        let parsed = parse_steam_voice_packet(&pkt).expect("valid SteamPipe OPUS_PLC packet");
        assert_eq!(parsed.steam_id, steam_id);
        assert_eq!(parsed.sample_rate, 24_000);
        assert_eq!(
            parsed.chunks,
            vec![
                SteamVoiceChunk::OpusFrame {
                    seq: 7,
                    data: &opus_bytes,
                },
                SteamVoiceChunk::Reset,
                SteamVoiceChunk::Silence { samples: 480 },
            ]
        );
        assert_eq!(
            decode_steam_opus_plc(&pkt),
            Some((24_000, vec![(7, opus_bytes.as_slice())]))
        );

        // Standalone reset packet (`frame_len = -1` / 0xFFFF) parses cleanly too.
        let reset_pkt = encode_steam_opus_plc_reset(steam_id, 24_000);
        let reset_parsed = parse_steam_voice_packet(&reset_pkt).expect("valid reset packet");
        assert_eq!(reset_parsed.chunks, vec![SteamVoiceChunk::Reset]);
        assert!(decode_steam_opus_plc(&reset_pkt).is_none());
    }

    #[test]
    fn per_packet_sniffing_decodes_mixed_speakers_regardless_of_voiceinit() {
        let mut mgr = VoiceManager::new();
        // Server advertised legacy `voice_speex` (like retail hlds.exe).
        mgr.handle_event(
            VoiceEvent::Init {
                codec: "voice_speex".to_string(),
                quality: 5,
            },
            0.0,
        );
        assert_eq!(mgr.codec(), VoiceCodecKind::SpeexNb { quality: 5 });

        let sine_i16: Vec<i16> = (0..960)
            .map(|i| {
                let s = (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 24_000.0).sin();
                (s * 12_000.0) as i16
            })
            .collect();

        // Speaker 1 sends CSVO ADPCM (e.g. cs-web browser).
        let c0 = encode_csvo_packet(0, CSVO_CODEC_ADPCM, &encode_ima_adpcm(&sine_i16[..480]));
        let c1 = encode_csvo_packet(1, CSVO_CODEC_ADPCM, &encode_ima_adpcm(&sine_i16[480..]));
        assert_eq!(
            sniff_voice_packet(&c0, mgr.codec()),
            SniffedVoicePacket::CsvoAdpcm { seq: 0 }
        );
        mgr.handle_event(
            VoiceEvent::Data {
                player_slot: 1,
                data: c0,
            },
            1.0,
        );
        mgr.handle_event(
            VoiceEvent::Data {
                player_slot: 1,
                data: c1,
            },
            1.02,
        );

        // Speaker 2 sends SteamOpusPlc (e.g. retail hl.exe) + silence tag.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut enc = NativeOpusCodec::new().unwrap();
            let op0 = enc.encode_frame(&sine_i16[..480]).unwrap();
            let op1 = enc.encode_frame(&sine_i16[480..]).unwrap();
            let s0 = encode_steam_voice_packet(
                76561197960265729,
                24_000,
                &[
                    SteamVoiceChunk::OpusFrame { seq: 0, data: &op0 },
                    SteamVoiceChunk::Silence { samples: 120 },
                ],
            );
            let s1 = encode_steam_opus_plc(76561197960265729, 24_000, 1, &op1);
            assert!(matches!(
                sniff_voice_packet(&s0, mgr.codec()),
                SniffedVoicePacket::SteamOpusPlc {
                    first_seq: Some(0),
                    sample_rate: 24_000,
                    has_reset: false,
                    has_silence: true,
                }
            ));
            mgr.handle_event(
                VoiceEvent::Data {
                    player_slot: 2,
                    data: s0,
                },
                1.0,
            );
            mgr.handle_event(
                VoiceEvent::Data {
                    player_slot: 2,
                    data: s1,
                },
                1.02,
            );
        }

        let decoded = mgr.drain_decoded(true);
        let s1_frames: Vec<_> = decoded.iter().filter(|(slot, _, _)| *slot == 1).collect();
        assert_eq!(s1_frames.len(), 2);
        assert!(
            s1_frames
                .iter()
                .all(|(_, rate, pcm)| *rate == 24_000 && pcm.len() == 480)
        );

        #[cfg(not(target_arch = "wasm32"))]
        {
            let s2_frames: Vec<_> = decoded.iter().filter(|(slot, _, _)| *slot == 2).collect();
            assert_eq!(s2_frames.len(), 2);
            assert_eq!(s2_frames[0].1, 24_000);
            assert_eq!(s2_frames[0].2.len(), 480 + 120);
            assert!(s2_frames[0].2[480..].iter().all(|&s| s == 0.0));
            assert_eq!(s2_frames[1].2.len(), 480);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn outbound_steam_compat_emits_steam_opus_plc_and_reset_on_release() {
        let mut mgr = VoiceManager::new();
        assert!(
            mgr.steam_compat(),
            "voice_steam_compat must default to enabled"
        );
        mgr.handle_event(
            VoiceEvent::Init {
                codec: "voice_speex".to_string(),
                quality: 5,
            },
            0.0,
        );

        let mic: Vec<f32> = (0..960)
            .map(|i| 0.35 * (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 24_000.0).sin())
            .collect();
        mgr.set_recording(true);
        mgr.push_mic_samples(&mic, 24_000, 1.0, true, false);
        mgr.set_recording(false);

        let out = mgr.take_outgoing();
        assert_eq!(
            out.len(),
            1,
            "the engine asks once a packet and gets all that waits"
        );
        let sent = parse_steam_voice_packet(&out[0]).expect("valid Steam packet");
        assert!(matches!(
            sent.chunks[..],
            [
                SteamVoiceChunk::OpusFrame { seq: 0, .. },
                SteamVoiceChunk::OpusFrame { seq: 1, .. },
                SteamVoiceChunk::Reset
            ]
        ));

        // Subsequent spurt restarting at lower seq after reset is still accepted cleanly.
        let mut rx = VoiceManager::new();
        rx.handle_event(
            VoiceEvent::Data {
                player_slot: 5,
                data: out[0].clone(),
            },
            1.0,
        );
        let spurt1 = rx.drain_decoded(true);
        assert_eq!(spurt1.len(), 1);
        assert_eq!(spurt1[0].2.len(), 2 * 480);

        // New spurt with seq = 0 must not be dropped by the previous spurt's next_seq!
        let mut enc = NativeOpusCodec::new().unwrap();
        let pcm_i16: Vec<i16> = vec![1000; 480];
        let op = enc.encode_frame(&pcm_i16).unwrap();
        let spurt2_a = encode_steam_opus_plc(DEFAULT_STEAM_VOICE_ID, 24_000, 0, &op);
        let spurt2_b = encode_steam_opus_plc(DEFAULT_STEAM_VOICE_ID, 24_000, 1, &op);
        rx.handle_event(
            VoiceEvent::Data {
                player_slot: 5,
                data: spurt2_a,
            },
            2.0,
        );
        rx.handle_event(
            VoiceEvent::Data {
                player_slot: 5,
                data: spurt2_b,
            },
            2.02,
        );
        let spurt2 = rx.drain_decoded(true);
        assert_eq!(spurt2.len(), 2);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn outbound_steam_compat_disabled_uses_native_csvo_for_voice_opus() {
        let mut mgr = VoiceManager::new();
        mgr.set_steam_compat(false);
        mgr.handle_event(
            VoiceEvent::Init {
                codec: "voice_opus".to_string(),
                quality: 4,
            },
            0.0,
        );
        let mic = vec![0.25f32; 480];
        mgr.set_recording(true);
        mgr.push_mic_samples(&mic, 24_000, 1.0, true, false);
        mgr.set_recording(false);
        let out = mgr.take_outgoing();
        assert_eq!(
            out.len(),
            1,
            "no Steam reset packet when steam_compat=false"
        );
        assert!(matches!(
            sniff_voice_packet(&out[0], mgr.codec()),
            SniffedVoicePacket::CsvoOpus { seq: 0 }
        ));
    }

    const GAIN: VoiceGain = VoiceGain {
        avg: 0.5,
        max: 5.0,
        scale: 1.0,
    };

    #[test]
    fn voice_is_averaged_down_to_11025_hz() {
        let mut v = VoiceRate::default();
        let out: Vec<i16> = [0.25f32; 160]
            .chunks(37)
            .flat_map(|c| v.convert(16_000, c))
            .collect();
        assert_eq!(out.len(), 160 * 11_025 / 16_000);
        assert!(out.iter().all(|&s| (s - 8_192).abs() <= 1), "{out:?}");
        let up = VoiceRate::default().convert(8_000, &[0.25; 80]);
        assert_eq!(up.len(), 80 * 11_025 / 8_000);
        assert!(up.iter().all(|&s| (s - 8_192).abs() <= 1));
        assert_eq!(
            VoiceRate::default().convert(11_025, &[2.0, -2.0]),
            [i16::MAX, i16::MIN]
        );
    }

    #[test]
    fn the_gain_takes_a_packet_as_a_whole() {
        // The end of a packet ends a block of 128 samples, so where packets end is heard.
        let speech: Vec<i16> = (0..660)
            .map(|i| ((f64::from(i) * 0.31).sin() * f64::from(400 + i * 6)) as i16)
            .collect();
        let play = |sizes: &[usize]| {
            let mut receiver = VoiceReceiver::new(GAIN);
            let mut rest = speech.clone();
            let mut out = Vec::new();
            for &size in sizes {
                let after = rest.split_off(size);
                out.extend(receiver.add_decoded(&mut rest));
                rest = after;
            }
            out
        };
        let whole = play(&[660]);
        let frames = play(&[220, 220, 220]);
        assert_ne!(whole[..600], frames[..600]);
        // Quiet speech gets louder, by `voice_maxgain` at most.
        assert!(whole.iter().any(|s| s.unsigned_abs() > 5_000));
    }

    #[test]
    fn five_players_talk_at_once_and_no_more() {
        let pcm = vec![4_000i16; 480];
        let mut mgr = VoiceManager::new();
        let say = |mgr: &mut VoiceManager, slot: u8, seq: u16, at: f64| {
            mgr.handle_event(
                VoiceEvent::Data {
                    player_slot: slot,
                    data: encode_csvo_packet(seq, CSVO_CODEC_ADPCM, &encode_ima_adpcm(&pcm)),
                },
                at,
            );
        };
        for slot in 1..=6 {
            for seq in 0..10 {
                say(&mut mgr, slot, seq, 1.0);
            }
        }
        let slots: std::collections::BTreeSet<u8> = mgr
            .drain_played(true, |_| Some(GAIN))
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        assert_eq!(slots.into_iter().collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        // 0.2 s of waiting, then 0.2 s of voice of which the mixer takes 0.1 s ahead.
        assert!(mgr.active_speakers(1.19).is_empty());
        assert_eq!(mgr.active_speakers(1.25), [1, 2, 3, 4, 5]);
        assert!(mgr.active_speakers(1.31).is_empty());
        // Their channels are free again; a muted player takes none.
        say(&mut mgr, 6, 10, 2.0);
        assert!(mgr.drain_played(true, |_| None).is_empty());
        say(&mut mgr, 6, 11, 2.1);
        assert_eq!(mgr.drain_played(true, |_| Some(GAIN)).len(), 1);
        assert!(mgr.drain_played(false, |_| Some(GAIN)).is_empty());
        assert!(mgr.active_speakers(2.35).is_empty());
    }
}
