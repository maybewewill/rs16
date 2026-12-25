//! Functions that run later.

use cs_mod_api::LiveValue;

use super::call::{Args, Reply, with_func};
use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// Makes tasks. They end with the map; one that is made while the module is loaded starts again
/// with every map.
///
/// ```ignore
/// Scheduler::after(5.0).run(host, |host| host.print_all("five seconds"))?;
/// Scheduler::every(1.0, 10).name("count").run(host, |host| { /* ... */ })?;
/// ```
pub struct Scheduler;

impl Scheduler {
    /// Once, after this time.
    pub fn after(seconds: f32) -> Plan {
        Plan::new(seconds, None)
    }

    /// Again and again in this distance; `times` 0 is without end.
    pub fn every(seconds: f32, times: u32) -> Plan {
        Plan::new(seconds, Some(times))
    }

    /// Once, with the next frame.
    pub fn next_frame() -> Plan {
        Self::after(0.0)
    }

    /// The task of this module with a name.
    pub fn named(name: &str) -> Task {
        Task(name.into())
    }
}

/// When a task runs, and what else is to know about it.
#[must_use = "a plan does nothing until `run`"]
pub struct Plan {
    seconds: f32,
    times: Option<u32>,
    name: LiveValue,
    keep: bool,
}

impl Plan {
    fn new(seconds: f32, times: Option<u32>) -> Self {
        Self {
            seconds,
            times,
            name: LiveValue::None,
            keep: false,
        }
    }

    /// A new task takes the place of the old one with its name.
    pub fn name(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// It goes on after a map change with the time that was left.
    pub fn keep(mut self) -> Self {
        self.keep = true;
        self
    }

    pub fn run<H: HostBridge, R: Into<Reply>>(
        self,
        host: &mut H,
        mut func: impl FnMut(&mut H) -> R + 'static,
    ) -> Answer<Task> {
        self.start(host, LiveValue::None, move |host, _| func(host).into())
    }

    /// The task is about a player: it ends when they leave.
    pub fn run_for<H: HostBridge, R: Into<Reply>>(
        self,
        host: &mut H,
        player: Player,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<Task> {
        self.start(host, player.into(), move |host, args| {
            func(host, args.player()).into()
        })
    }

    fn start<H: HostBridge>(
        self,
        host: &mut H,
        player: LiveValue,
        func: impl FnMut(&mut H, &mut Args) -> Reply + 'static,
    ) -> Answer<Task> {
        let mut args = vec![self.seconds.into()];
        args.extend(self.times.map(LiveValue::from));
        args.extend([player, self.name, self.keep.into()]);
        let name = match self.times {
            None => "task_after",
            Some(_) => "task_every",
        };
        with_func(host, name, args, 1, func).map(Task)
    }
}

/// One task.
#[derive(Debug, Clone, PartialEq)]
pub struct Task(LiveValue);

impl Task {
    /// False when it has ended already.
    pub fn cancel(&self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "task_cancel", std::slice::from_ref(&self.0))
    }

    /// It runs after this time, and from then on in this distance.
    pub fn change(&self, host: &mut impl HostBridge, seconds: f32) -> Answer<bool> {
        ask(host, "task_change", &[self.0.clone(), seconds.into()])
    }

    pub fn exists(&self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "task_exists", std::slice::from_ref(&self.0))
    }

    /// The seconds until it runs next.
    pub fn left(&self, host: &mut impl HostBridge) -> Answer<Option<f32>> {
        ask(host, "task_left", std::slice::from_ref(&self.0))
    }
}
