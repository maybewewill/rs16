//! What tools for plugin authors look up: the texture of a surface, who made an entity, and how
//! long the plugins take.

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("trace_texture", Permission::Traces, Live, |c| {
        c.trace_texture()
    }),
    ("ent_maker", Permission::Entities, Live, |c| c.ent_maker()),
    ("call_times", Permission::Entities, Live, |c| c.call_times()),
];

/// The calls are measured this long, then the list is ready.
const WINDOW_SECS: f64 = 1.0;
/// Nobody has asked for so long: no more measuring.
const FORGET_SECS: f64 = 5.0;

/// Calls of one plugin for one reason.
#[derive(Debug, Default, Clone, Copy)]
struct Times {
    calls: u32,
    us: u64,
    worst_us: u64,
}

/// By plugin and reason.
type Calls = BTreeMap<(String, String), Times>;

/// How long each plugin took for what, while somebody looks at it.
#[derive(Debug)]
pub(in crate::server_host) struct CallWatch {
    asked: f64,
    since: f64,
    frames: u32,
    now: Calls,
    /// The last whole window: its frames and calls.
    done: Option<(u32, Calls)>,
    /// What calls inside of the call that runs took: they are counted for themselves.
    inside_us: u64,
}

impl CallWatch {
    fn new(now: f64) -> Self {
        Self {
            asked: now,
            since: now,
            frames: 0,
            now: BTreeMap::new(),
            done: None,
            inside_us: 0,
        }
    }

    /// A call begins; what this gives goes to [`end`](Self::end).
    pub fn begin(&mut self) -> u64 {
        std::mem::take(&mut self.inside_us)
    }

    pub fn end(&mut self, before: u64, plugin: &str, what: String, us: u64) {
        self.add(plugin, what, us.saturating_sub(self.inside_us));
        self.inside_us = before + us;
    }

    fn add(&mut self, plugin: &str, what: String, us: u64) {
        let times = self.now.entry((plugin.to_string(), what)).or_default();
        times.calls += 1;
        times.us += us;
        times.worst_us = times.worst_us.max(us);
    }
}

/// Once for each frame. Turns the page after a second, and stops when nobody looks any more.
pub(in crate::server_host) fn tick_watch(core_arc: &Arc<Mutex<ServerModHostCore>>, now: f64) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let Some(watch) = &mut core.watch else { return };
    // The clock starts anew with a map.
    let over = now - watch.asked > FORGET_SECS || now < watch.since;
    if let Some(amxx) = core.amxx.clone() {
        let Ok(mut amxx) = amxx.try_lock() else {
            return;
        };
        for (plugin, function, us) in amxx.hear_calls(!over) {
            if let Some(watch) = &mut core.watch {
                watch.add(&plugin, function, us);
            }
        }
    }
    let Some(watch) = &mut core.watch else { return };
    if over {
        core.watch = None;
        return;
    }
    watch.frames += 1;
    if now - watch.since >= WINDOW_SECS {
        watch.done = Some((watch.frames, std::mem::take(&mut watch.now)));
        (watch.since, watch.frames) = (now, 0);
    }
}

impl Call<'_, '_> {
    /// `start`, `end`, and the entity with a brush model, or nothing for the world.
    fn trace_texture(&mut self) -> Answer {
        let (start, end) = (self.vec3(0)?, self.vec3(1)?);
        let entity = match self.arg(2) {
            LiveValue::None => resolve_edict(self.eng, 0),
            _ => Some(self.entity(2)?),
        };
        let name = entity.and_then(|id| self.eng.trace_texture(id, start, end));
        Ok(name.map_or(LiveValue::None, LiveValue::Text))
    }

    /// The plugin that made an entity; nothing for what is of the map or the game.
    fn ent_maker(&mut self) -> Answer {
        let id = self.entity(0)?;
        let maker = cs_amxx::entities::maker(self.memory, id);
        Ok(maker.map_or(LiveValue::None, LiveValue::Text))
    }

    /// The calls of the last whole second, the most expensive first; nothing in the first second
    /// after somebody began to ask.
    fn call_times(&mut self) -> Answer {
        let now = self.eng.time();
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let watch = core.watch.get_or_insert_with(|| CallWatch::new(now));
        watch.asked = now;
        let Some((frames, calls)) = &watch.done else {
            return Ok(LiveValue::None);
        };
        let mut rows: Vec<_> = calls.iter().collect();
        rows.sort_by_key(|(_, times)| std::cmp::Reverse(times.us));
        let ms = |us: u64| us as f32 / 1000.0;
        let row = |((plugin, what), times): (&(String, String), &Times)| {
            LiveValue::List(vec![
                LiveValue::Text(plugin.clone()),
                LiveValue::Text(what.clone()),
                LiveValue::Int(times.calls.into()),
                LiveValue::Float(ms(times.us) / (*frames).max(1) as f32),
                LiveValue::Float(ms(times.worst_us)),
            ])
        };
        Ok(LiveValue::List(rows.into_iter().map(row).collect()))
    }
}
