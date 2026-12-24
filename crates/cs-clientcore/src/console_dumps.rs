//! What the console prints of the running game, in the formats of `hw.dll`.

use std::fmt::Write;

use cs_proto48::delta::DeltaRegistry;

use crate::entities::EntityStore;
use crate::precache::PrecacheTables;

/// `entities` (0x101a47b0): every slot up to the last one in use. A slot with no model gets no
/// line break, so such numbers stand side by side.
pub fn entity_list(entities: &EntityStore, precache: &PrecacheTables) -> String {
    let last = entities.iter().map(|e| e.index).max();
    let mut out = String::new();
    for number in 0..=last.unwrap_or(0) {
        let _ = write!(out, "{number:3}:");
        let entity = entities.get(number);
        let model = entity.map_or(0, |e| e.curstate.modelindex);
        // The world has no state of its own.
        let model = if number == 0 { 1 } else { model };
        let Some(name) = precache.model(model) else {
            continue;
        };
        let (frame, o, a) = entity.map_or_else(Default::default, |e| {
            (
                e.curstate.frame as i32,
                e.curstate.origin,
                e.curstate.angles,
            )
        });
        let _ = writeln!(
            out,
            "{name}:{frame:2}  ({:5.1},{:5.1},{:5.1}) [{:5.1} {:5.1} {:5.1}]",
            o.x, o.y, o.z, a.x, a.y, a.z
        );
    }
    out
}

/// `mcache` (0x102416e0). The original names where each model lies in memory; here that is its
/// number in the precache.
pub fn model_list(precache: &PrecacheTables) -> String {
    let mut out = String::from("Cached models:\n");
    for (index, entry) in &precache.models {
        let _ = writeln!(out, "{index:08X} : {}", entry.name);
    }
    out
}

/// The order of `delta_stats`: the last table the engine made comes first (0x101c1070).
const DELTA_TABLES: [&str; 7] = [
    "event_t",
    "weapon_data_t",
    "usercmd_t",
    "custom_entity_state_t",
    "entity_state_player_t",
    "entity_state_t",
    "clientdata_t",
];

/// `delta_stats` (0x101bfab0).
pub fn delta_stats(deltas: Option<&DeltaRegistry>) -> String {
    let mut out = String::from("Delta Stats\n");
    for name in DELTA_TABLES {
        let Some(schema) = deltas.and_then(|d| d.get(name)) else {
            continue;
        };
        let _ = writeln!(out, "Stats for '{name}'");
        for (i, field) in schema.fields.iter().enumerate() {
            let (sent, received) = schema.field_counts(i);
            // C's `% 5i`: a blank where the sign would be.
            let (sent, received) = (format!(" {sent}"), format!(" {received}"));
            let _ = writeln!(
                out,
                "  {:02} {:>10}:  s {sent:>5} r {received:>5}",
                i + 1,
                field.name
            );
        }
        out.push('\n');
    }
    out
}

/// `delta_clear` (0x101bfa50).
pub fn clear_delta_stats(deltas: &DeltaRegistry) {
    for schema in deltas.iter() {
        schema.clear_counts();
    }
}

/// `gl_dump` (0x10245a80).
pub fn gl_dump(vendor: &str, renderer: &str, version: &str, extensions: &str) -> String {
    format!(
        "GL Vendor: {vendor}\nGL Renderer: {renderer}\nGL Version: {version}\n\
         GL Extensions: {extensions}"
    )
}

/// The vendor name of a PCI vendor number.
pub fn gpu_vendor(id: u32) -> String {
    match id {
        0x10DE => "NVIDIA Corporation".to_string(),
        0x1002 | 0x1022 => "ATI Technologies Inc.".to_string(),
        0x8086 => "Intel".to_string(),
        0x106B => "Apple".to_string(),
        0 => "unknown".to_string(),
        other => format!("0x{other:04X}"),
    }
}

/// The sound output, as `soundinfo` (0x101fe280) names its numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundFormat {
    pub channels: u16,
    pub samples: u32,
    pub samplepos: u32,
    pub samplebits: u16,
    pub speed: u32,
    /// Sounds mixed now.
    pub playing: usize,
}

/// `soundinfo`. `None`: no output.
pub fn sound_info(format: Option<SoundFormat>) -> String {
    let Some(f) = format else {
        return "sound system not started\n".to_string();
    };
    format!(
        "{:5} stereo\n{:5} samples\n{:5} samplepos\n{:5} samplebits\n\
         {:5} submission_chunk\n{:5} speed\n0x0 dma buffer\n{:5} total_channels\n",
        i32::from(f.channels) - 1,
        f.samples,
        f.samplepos,
        f.samplebits,
        1,
        f.speed,
        f.playing
    )
}

/// One loaded sound, for `soundlist` (0x101fe340).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSound {
    pub name: String,
    pub looped: bool,
    pub bits: u16,
    pub bytes: usize,
}

/// `soundlist`.
pub fn sound_list(sounds: &[LoadedSound]) -> String {
    let mut out = String::new();
    for s in sounds {
        let mark = if s.looped { 'L' } else { ' ' };
        let _ = writeln!(out, "{mark}({:2}b) {:6} : {}", s.bits, s.bytes, s.name);
    }
    let total: usize = sounds.iter().map(|s| s.bytes).sum();
    let _ = writeln!(out, "Total resident: {total}");
    out
}

/// `waveplaylen` (0x1019c730). `None`: no such wave file.
pub fn wave_length(name: &str, milliseconds: Option<u64>) -> String {
    match milliseconds {
        Some(ms) if ms > 0 => format!("Play time is approximately {ms}ms"),
        _ => format!("Unable to read {name}, file may be missing or incorrectly formatted."),
    }
}

/// `pointfile` (0x101ee9d0): the points of the leak file of `map`, `None` when there is none.
pub fn point_file(map: &str, text: Option<&str>) -> String {
    let Some(text) = text else {
        return format!("couldn't open maps\\{map}.pts");
    };
    let numbers = text.split_whitespace().map_while(|w| w.parse::<f32>().ok());
    format!(
        "Reading maps\\{map}.pts...\n{} points read",
        numbers.count() / 3
    )
}

/// How many frames `timerefresh` turns the view through.
const REFRESH_FRAMES: u32 = 128;

/// `timerefresh` (0x10246700): a full turn of the view, timed. The original draws it at once;
/// here every frame shows one step.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TimeRefresh {
    frames: u32,
    seconds: f32,
}

impl TimeRefresh {
    /// Counts a frame of `dt` seconds. The line to print comes with the last one.
    pub fn step(&mut self, dt: f32) -> Option<String> {
        self.frames += 1;
        self.seconds += dt.max(0.0);
        (self.frames == REFRESH_FRAMES).then(|| {
            let fps = REFRESH_FRAMES as f32 / self.seconds.max(f32::EPSILON);
            format!("{:.6} seconds ({fps:.6} fps)", self.seconds)
        })
    }

    pub fn done(&self) -> bool {
        self.frames >= REFRESH_FRAMES
    }

    /// How far the view is turned, in degrees.
    pub fn yaw_offset(&self) -> f32 {
        self.frames as f32 * 360.0 / REFRESH_FRAMES as f32
    }
}
