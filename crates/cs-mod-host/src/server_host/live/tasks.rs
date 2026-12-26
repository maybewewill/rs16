//! Tasks: functions of plugins that run later, once or again and again.

use cs_mod_api::Permission::Timers;

use super::classes::{Plugins, player_value};
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("task_after", Timers, Load, |c| c.task_after()),
    ("task_every", Timers, Load, |c| c.task_every()),
    ("task_soon", Timers, Load, |c| c.task_soon()),
    ("task_cancel", Timers, Live, |c| c.task_cancel()),
    ("task_change", Timers, Live, |c| c.task_change()),
    ("task_exists", Timers, Live, |c| c.task_exists()),
    ("task_left", Timers, Live, |c| c.task_left()),
];

/// The most tasks one plugin may have.
const MAX_TASKS: usize = 512;
/// The longest time until a task runs: 30 days.
const MAX_SECONDS: f32 = 30.0 * 24.0 * 3600.0;

struct Task {
    mod_id: String,
    /// The number of its function in the plugin, which is the number of the task, too.
    cb: i32,
    name: Option<String>,
    player: Option<u8>,
    keep: bool,
    /// Asked for while the plugin was loaded: it starts again with every map.
    every_map: bool,
    seconds: f64,
    /// How often it runs in all, 0 for without end.
    times: u32,
    /// How often it still runs, `None` for without end. At 0 it waits for the next map.
    runs: Option<u32>,
    due: f64,
}

impl Task {
    fn start(&mut self, now: f64) {
        self.runs = Some(self.times).filter(|n| *n > 0);
        self.due = now + self.seconds;
    }

    fn waits(&self) -> bool {
        self.runs != Some(0)
    }
}

#[derive(Default)]
pub(in crate::server_host) struct Tasks(Vec<Task>);

impl Tasks {
    /// Takes the tasks out for which `gone` is true, and gives their functions.
    fn end(&mut self, gone: impl Fn(&Task) -> bool) -> Vec<(String, i32)> {
        let ended = self.0.extract_if(.., |t| gone(t));
        ended.map(|t| (t.mod_id, t.cb)).collect()
    }

    pub fn forget_mod(&mut self, mod_id: &str) {
        self.0.retain(|t| t.mod_id != mod_id);
    }

    pub fn client_left(&mut self, slot: u8) -> Vec<(String, i32)> {
        self.end(|t| t.player == Some(slot))
    }

    /// The clock starts anew with a map, so what stays keeps the time that is left.
    pub fn map_end(&mut self, now: f64) -> Vec<(String, i32)> {
        let ended = self.end(|t| !t.keep && !t.every_map);
        for task in &mut self.0 {
            task.due -= now;
        }
        ended
    }

    pub fn map_start(&mut self, now: f64) {
        for task in &mut self.0 {
            match task.keep {
                true => task.due += now,
                false => task.start(now),
            }
        }
    }

    fn find(&mut self, mod_id: &str, which: &LiveValue) -> Option<&mut Task> {
        let mut own = self.0.iter_mut().filter(|t| t.mod_id == mod_id);
        match which {
            LiveValue::Text(name) => own.find(|t| t.name.as_ref() == Some(name)),
            LiveValue::Int(cb) => own.find(|t| i64::from(t.cb) == *cb),
            _ => None,
        }
    }
}

/// Runs what is due, the oldest first.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let now = eng.clock();
    let lock = || core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let mut due: Vec<(f64, String, i32)> = {
        let core = lock();
        let active = |t: &&Task| {
            let status = core.mods.get(&t.mod_id).map(|m| &m.status);
            status == Some(&ModStatus::Active)
        };
        let ready = |t: &&Task| t.waits() && t.due <= now;
        let ready = core.classes.tasks.0.iter().filter(ready).filter(active);
        ready.map(|t| (t.due, t.mod_id.clone(), t.cb)).collect()
    };
    if due.is_empty() {
        return;
    }
    due.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut plugins = Plugins::new(core_arc, game, eng);
    for (_, mod_id, cb) in due {
        let (player, last) = {
            let mut core = lock();
            let tasks = &mut core.classes.tasks;
            // A function that ran before this one may have ended or moved it.
            let which = LiveValue::from(cb);
            let Some(task) = tasks.find(&mod_id, &which).filter(|t| t.due <= now) else {
                continue;
            };
            task.due = now + task.seconds;
            task.runs = task.runs.map(|n| n.saturating_sub(1));
            let (player, last) = (task.player, !task.waits() && !task.every_map);
            if last {
                tasks.end(|t| t.mod_id == mod_id && t.cb == cb);
            }
            (player, last)
        };
        let args: Vec<LiveValue> = player.map(player_value).into_iter().collect();
        plugins.call(&mod_id, cb, last, &args);
    }
}

impl Call<'_, '_> {
    /// `seconds, func, player, name, keep`
    fn task_after(&mut self) -> Answer {
        self.task(1, 2)
    }

    /// `seconds, func, times, player, name, keep`
    fn task_every(&mut self) -> Answer {
        let times = match self.arg(2) {
            LiveValue::None => 0,
            _ => u32::try_from(self.int(2)?).map_err(|_| self.wrong(2, "0 or more"))?,
        };
        self.task(times, 3)
    }

    /// The options start at the argument `rest`.
    fn task(&mut self, times: u32, rest: usize) -> Answer {
        let (seconds, cb) = (self.seconds(0)?, self.func(1)?);
        let player = self.player_or_none(rest)?;
        let name = match self.arg(rest + 1) {
            LiveValue::None => None,
            _ => Some(self.text(rest + 1)?),
        };
        let keep = self.yes(rest + 2)?;
        self.add_task(seconds, cb, times, player, name, keep)
    }

    /// `func, player`: with the next frame.
    fn task_soon(&mut self) -> Answer {
        let (cb, player) = (self.func(0)?, self.player_or_none(1)?);
        self.add_task(0.0, cb, 1, player, None, false)
    }

    fn add_task(
        &mut self,
        seconds: f64,
        cb: i32,
        times: u32,
        player: Option<u8>,
        name: Option<String>,
        keep: bool,
    ) -> Answer {
        let now = self.eng.clock();
        self.classes(|classes| {
            let every_map = classes.is_loading(self.mod_id) && player.is_none();
            let old = classes
                .tasks
                .end(|t| name.is_some() && t.name == name && t.mod_id == self.mod_id);
            for (mod_id, cb) in old {
                classes.unused(&mod_id, cb);
            }
            let tasks = &mut classes.tasks.0;
            if tasks.iter().filter(|t| t.mod_id == self.mod_id).count() >= MAX_TASKS {
                return Err(LiveError::value(format!(
                    "this plugin has {MAX_TASKS} tasks already: cancel some, or give them names"
                )));
            }
            let mut task = Task {
                mod_id: self.mod_id.to_string(),
                cb,
                name,
                player,
                keep,
                every_map,
                seconds,
                times,
                runs: None,
                due: 0.0,
            };
            task.start(now);
            tasks.push(task);
            Ok(cb.into())
        })
    }

    fn seconds(&self, at: usize) -> Result<f64, LiveError> {
        match self.float(at)? {
            x if (0.0..=MAX_SECONDS).contains(&x) => Ok(x.into()),
            _ => Err(self.wrong(at, "a time in seconds, from 0 to 30 days")),
        }
    }

    fn task_cancel(&mut self) -> Answer {
        self.which_task()?;
        Ok(self
            .classes(|classes| {
                let task = classes.tasks.find(self.mod_id, self.arg(0));
                let Some(cb) = task.map(|t| t.cb) else {
                    return false;
                };
                classes.tasks.end(|t| t.mod_id == self.mod_id && t.cb == cb);
                classes.unused(self.mod_id, cb);
                true
            })
            .into())
    }

    /// `task, seconds`: runs after this time, and from then on in this distance.
    fn task_change(&mut self) -> Answer {
        self.which_task()?;
        let (seconds, now) = (self.seconds(1)?, self.eng.clock());
        Ok(self
            .classes(|classes| {
                let task = classes.tasks.find(self.mod_id, self.arg(0));
                let Some(task) = task.filter(|t| t.waits()) else {
                    return false;
                };
                task.seconds = seconds;
                task.due = now + seconds;
                true
            })
            .into())
    }

    fn task_exists(&mut self) -> Answer {
        Ok((self.task_left()? != LiveValue::None).into())
    }

    /// The seconds until it runs next, nothing when there is no such task.
    fn task_left(&mut self) -> Answer {
        self.which_task()?;
        let now = self.eng.clock();
        let left = self.classes(|classes| {
            let task = classes.tasks.find(self.mod_id, self.arg(0))?;
            task.waits().then(|| (task.due - now).max(0.0) as f32)
        });
        Ok(left.map_or(LiveValue::None, LiveValue::from))
    }

    fn which_task(&self) -> Result<(), LiveError> {
        match self.arg(0) {
            LiveValue::Int(_) | LiveValue::Text(_) => Ok(()),
            _ => Err(self.wrong(0, "a task or its name")),
        }
    }
}
