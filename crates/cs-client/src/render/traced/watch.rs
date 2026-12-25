//! How long the pictures and each step of the traced light take. Only for a log at the level
//! `debug` (`RUST_LOG=cs_client::render::traced=debug`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const MOST: u32 = 64;
/// Pictures whose times may still be on their way back.
const TURNS: usize = 4;

pub fn is_on() -> bool {
    tracing::enabled!(tracing::Level::DEBUG)
}

/// The time from one picture to the next.
#[derive(Default)]
pub struct Frames {
    last: Option<Instant>,
    said: Option<Instant>,
    times: Vec<f32>,
    /// What the pictures show.
    kind: &'static str,
}

impl Frames {
    pub fn tick(&mut self, kind: &'static str) {
        if !is_on() {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.times.push((now - last).as_secs_f32() * 1e3);
        }
        let turned = kind != self.kind;
        if turned || (now - *self.said.get_or_insert(now)).as_secs_f32() > 4.0 {
            let all: Vec<_> = self.times.drain(..).map(|t| format!("{t:.2}")).collect();
            tracing::debug!("frame times, {}: {}", self.kind, all.join(" "));
            self.said = Some(now);
            self.kind = kind;
        }
    }
}

struct Turn {
    buffer: wgpu::Buffer,
    waiting: bool,
    there: Arc<AtomicBool>,
    names: Vec<&'static str>,
}

/// Times of the steps on the graphics card.
pub struct Steps {
    set: wgpu::QuerySet,
    raw: wgpu::Buffer,
    /// Milliseconds of one tick.
    unit: f32,
    turns: Vec<Turn>,
    turn: usize,
    /// For each step the times of some pictures.
    times: Vec<(&'static str, Vec<f32>)>,
}

impl Steps {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !is_on() || !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let size = u64::from(MOST) * 8;
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("step times"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("step times"),
                ty: wgpu::QueryType::Timestamp,
                count: MOST,
            }),
            raw: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            unit: queue.get_timestamp_period() * 1e-6,
            turns: (0..TURNS)
                .map(|_| Turn {
                    buffer: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
                    waiting: false,
                    there: Arc::default(),
                    names: Vec::new(),
                })
                .collect(),
            turn: 0,
            times: Vec::new(),
        })
    }

    /// Where the step with that number writes its times.
    pub fn of(&self, step: usize) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let at = step as u32 * 2;
        (at + 1 < MOST).then_some(wgpu::ComputePassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(at),
            end_of_pass_write_index: Some(at + 1),
        })
    }

    /// The same for a step that draws.
    pub fn of_drawing(&self, step: usize) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.of(step).map(|w| wgpu::RenderPassTimestampWrites {
            query_set: w.query_set,
            beginning_of_pass_write_index: w.beginning_of_pass_write_index,
            end_of_pass_write_index: w.end_of_pass_write_index,
        })
    }

    /// After the last step of a picture. Reads what earlier pictures left.
    pub fn end(&mut self, encoder: &mut wgpu::CommandEncoder, names: &[&'static str]) {
        for t in &mut self.turns {
            if !t.waiting || !t.there.swap(false, Ordering::Acquire) {
                continue;
            }
            t.waiting = false;
            if let Ok(view) = t.buffer.slice(..).get_mapped_range() {
                let ticks: &[u64] = bytemuck::cast_slice(&view);
                self.times.resize(t.names.len(), ("", Vec::new()));
                for ((times, name), at) in self.times.iter_mut().zip(&t.names).zip(ticks.chunks(2))
                {
                    times.0 = name;
                    times.1.push(at[1].saturating_sub(at[0]) as f32 * self.unit);
                }
            }
            t.buffer.unmap();
        }
        if self.times.first().is_some_and(|t| t.1.len() >= 200) {
            let mut sum = 0.0;
            let mut say = String::new();
            for (name, mut times) in self.times.drain(..) {
                times.sort_by(f32::total_cmp);
                let (middle, most) = (times[times.len() / 2], times[times.len() - 1]);
                sum += middle;
                say += &format!("{name}={middle:.3}/{most:.2} ");
            }
            tracing::debug!("steps, middle and longest:{say}all={sum:.2}");
        }
        self.turn = (self.turn + 1) % TURNS;
        let t = &mut self.turns[self.turn];
        if t.waiting {
            return;
        }
        let count = (names.len() as u32 * 2).min(MOST);
        encoder.resolve_query_set(&self.set, 0..count, &self.raw, 0);
        encoder.copy_buffer_to_buffer(&self.raw, 0, &t.buffer, 0, u64::from(MOST) * 8);
        t.names = names.to_vec();
        t.waiting = true;
        let there = t.there.clone();
        encoder.map_buffer_on_submit(&t.buffer, wgpu::MapMode::Read, .., move |done| {
            there.store(done.is_ok(), Ordering::Release);
        });
    }
}
