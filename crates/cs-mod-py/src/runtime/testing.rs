//! The functions `test_*` of a plugin, for the test runner. Nothing here runs on a server with
//! players.
//!
//! A test stands still in the middle of a function while the server goes on (`t.wait(2)`), and the
//! server calls the same plugin meanwhile. So a test runs with the interpreter taken out of the
//! plugin and puts it back for as long as the server runs. While the test itself runs the plugin
//! stays locked, as in every live call: no hook finds the empty place.

use std::cell::{Cell, RefCell};
use std::sync::{Mutex, MutexGuard};

use cs_mod_api::TeamKind;
use cs_mod_host::live::{LiveError, LiveHost};
use cs_mod_host::natives::{ActiveEvent, EngineSnapshot};
use cs_mod_host::view::Refresh;

use super::*;

/// The class of `t`.
pub(crate) const CLASS: &str = "Test";
/// What a test may do between two calls of `t`.
const FUEL: u64 = 20_000_000;
/// One look of `t.wait_until`, in seconds.
const LOOK: f32 = 0.05;

/// The server of a test, which stands still until the test asks for something.
pub trait Stage: LiveHost {
    /// Settles what the plugin asked for so far, then does `name`, a function `test_*`, for which
    /// the server may run. `Err` is the end of the test when `over` is true.
    fn act(&self, asked: ModCallOutcome, name: &str, args: &[LiveValue]) -> Acted;
}

pub struct Acted {
    pub answer: Result<LiveValue, LiveError>,
    /// The game as it is now, and what the plugin has stored.
    pub now: Refresh,
    pub storage: BTreeMap<String, String>,
    /// Nothing may follow: the test ran too long.
    pub over: bool,
}

type Plugin = Box<dyn ModInstance>;

/// The interpreter while a test has it.
pub trait Loan {
    /// Lets the server do something with the interpreter back in its place.
    fn act(
        &self,
        vm: &mut PyVm,
        asked: ModCallOutcome,
        name: &str,
        args: &[LiveValue],
    ) -> Option<Acted>;
}

struct Lent<'a> {
    home: &'a Mutex<Plugin>,
    /// Locked, except while the server runs.
    lock: RefCell<Option<MutexGuard<'a, Plugin>>>,
    stage: &'a dyn Stage,
    over: Cell<bool>,
}

fn python(plugin: &mut Plugin) -> Option<&mut PyModInstance> {
    plugin.as_any_mut()?.downcast_mut()
}

/// The names of the tests in a plugin, in the order of the file; none in one that is not Python.
pub fn tests(plugin: &Mutex<Plugin>) -> Vec<String> {
    let mut plugin = plugin.lock().unwrap_or_else(|e| e.into_inner());
    let Some(python) = python(&mut plugin) else {
        return Vec::new();
    };
    let vm = &python.vm;
    let line = |value: &PyVal| match value {
        PyVal::Handle(id) => match vm.heap.get(*id) {
            Some(HeapObj::Function(f)) => Some(f.line),
            _ => None,
        },
        _ => None,
    };
    let all = vm.globals.iter().filter(|(k, _)| k.starts_with("test_"));
    let mut found: Vec<(usize, String)> = all
        .filter_map(|(name, value)| Some((line(value)?, name.clone())))
        .collect();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

/// Runs one test. `Err` says in words what is wrong, with the place in the file.
pub fn run(plugin: &Mutex<Plugin>, test: &str, stage: &dyn Stage) -> Result<(), String> {
    let mut lock = plugin.lock().unwrap_or_else(|e| e.into_inner());
    let python = python(&mut lock).ok_or("only a plugin in Python has tests")?;
    let func = python.vm.globals.get(test).cloned();
    let func = func.ok_or_else(|| format!("there is no `{test}`"))?;
    let away = PyVm::new("", "", DEFAULT_MEMORY_BYTES).map_err(|e| e.to_string())?;
    let mut vm = std::mem::replace(&mut python.vm, away);
    let (snapshot, event) = (EngineSnapshot::default(), ActiveEvent::default());
    let storage = BTreeMap::new();
    let ctx = ModExecContext {
        snapshot: &snapshot,
        event: &event,
        storage: &storage,
        fuel_budget: FUEL,
        live: Some(stage),
    };
    let (mod_id, permissions, kind) = (
        python.mod_id.clone(),
        python.permissions,
        python.runtime_kind,
    );
    let (http, services) = (python.http_hosts.clone(), python.services.clone());
    let rpc = python.rpc_dispatcher.clone();
    let lent = Lent {
        home: plugin,
        lock: RefCell::new(Some(lock)),
        stage,
        over: Cell::new(false),
    };
    let mut bridge = make_bridge(
        &mod_id,
        permissions,
        &http,
        &services,
        rpc.as_ref(),
        kind,
        &ctx,
    );
    bridge.lent = Some(&lent);

    let done = (|| {
        act(&mut vm, &mut bridge, "test_begin", &[])?;
        let made = NativeObjKind::Made {
            class: CLASS,
            key: LiveValue::None,
        };
        let t = PyVal::Handle(vm.alloc(HeapObj::Native(made))?);
        vm.call_value(func, vec![t], BTreeMap::new(), Some(&mut bridge))?;
        // What it asked for last has to happen, too, and may go wrong.
        act(&mut vm, &mut bridge, "test_end", &[]).map(|_| ())
    })();
    vm.frames.clear();
    vm.scopes.clear();
    let compared = std::mem::take(&mut vm.failed_assert);
    lent.give_back(&mut vm);
    done.map_err(|why| told(&why, &compared))
}

impl Lent<'_> {
    /// Puts the interpreter where it belongs and unlocks the plugin.
    fn give_back(&self, vm: &mut PyVm) {
        let mut lock = self.lock.borrow_mut().take();
        if let Some(python) = lock.as_mut().and_then(|p| python(p)) {
            std::mem::swap(&mut python.vm, vm);
        }
    }

    fn take(&self, vm: &mut PyVm) {
        let mut lock = self.home.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(python) = python(&mut lock) {
            std::mem::swap(&mut python.vm, vm);
        }
        *self.lock.borrow_mut() = Some(lock);
    }
}

impl Loan for Lent<'_> {
    fn act(
        &self,
        vm: &mut PyVm,
        asked: ModCallOutcome,
        name: &str,
        args: &[LiveValue],
    ) -> Option<Acted> {
        if self.over.get() {
            return None;
        }
        self.give_back(vm);
        let acted = self.stage.act(asked, name, args);
        self.take(vm);
        self.over.set(acted.over);
        Some(acted)
    }
}

/// Lets the server do `name`, which starts with `test_`. The test goes on where it was.
pub(crate) fn act(
    vm: &mut PyVm,
    host: &mut HostBridge<'_>,
    name: &str,
    args: &[LiveValue],
) -> Result<LiveValue, PyError> {
    let Some(lent) = host.lent else {
        return Err(vm.runtime_err("RuntimeError", "this works only in a test"));
    };
    let mut args = args.to_vec();
    let team = match name {
        "test_player" => args.get_mut(1),
        "test_bot" => args.first_mut(),
        _ => None,
    };
    if let Some(team) = team {
        // The runner knows one word for each team.
        let kind = match &*team {
            LiveValue::Int(number @ 1..=3) => Some(TeamKind::from_i32(*number as i32)),
            LiveValue::Text(name) => TeamKind::parse(name),
            _ => None,
        };
        match kind {
            Some(TeamKind::Terrorist) => *team = "t".into(),
            Some(TeamKind::Ct) => *team = "ct".into(),
            Some(TeamKind::Spectator) => *team = "spectator".into(),
            _ => {}
        }
    }
    let asked = asked_so_far(vm, host);
    let frames = std::mem::take(&mut vm.frames);
    let scopes = std::mem::take(&mut vm.scopes);
    let error = vm.active_exc.take();
    // Values that only the standing function knows must not be cleared away.
    vm.pinned = vm.heap.all();
    let acted = lent.act(vm, asked, name, &args);
    vm.pinned.clear();
    (vm.frames, vm.scopes, vm.active_exc) = (frames, scopes, error);
    vm.reset_fuel(FUEL);
    let Some(acted) = acted else {
        // It caught the error that should have ended it.
        vm.fuel_remaining = 0;
        return Err(vm.consume_fuel(1).err().unwrap_or(PyError::OutOfFuel {
            budget: FUEL,
            frames: Vec::new(),
        }));
    };
    host.stored_now(acted.storage);
    host.snapshot.refresh(acted.now);
    acted.answer.map_err(|why| {
        let kind = match why {
            LiveError::Now(_) => "AssertionError",
            LiveError::Value(_) => "ValueError",
            LiveError::Permission(_) => "PermissionError",
        };
        vm.runtime_err(kind, why.to_string())
    })
}

/// What a call has asked for up to now, so that it happens before the call is done.
fn asked_so_far(vm: &mut PyVm, bridge: &mut HostBridge<'_>) -> ModCallOutcome {
    use std::mem::take;
    let mut wasi_logs = take(&mut vm.pending_logs);
    wasi_logs.append(&mut bridge.logs);
    ModCallOutcome {
        ops: take(&mut bridge.ops),
        timers: take(&mut bridge.timers),
        cancel_timers: take(&mut bridge.cancel_timers),
        storage_writes: take(&mut bridge.storage_writes),
        wasi_logs,
        ..ModCallOutcome::default()
    }
}

/// `t.wait_until(func, seconds)`: the first value of `func` that is not false.
pub(crate) fn look_until(
    vm: &mut PyVm,
    host: &mut HostBridge<'_>,
    func: &PyVal,
    seconds: f64,
) -> Result<PyVal, PyError> {
    let mut left = seconds;
    loop {
        let value = vm.call_value(func.clone(), Vec::new(), BTreeMap::new(), Some(host))?;
        if vm.is_truthy(&value) {
            return Ok(value);
        }
        if left <= 0.0 {
            let why = format!("still not so after {seconds} seconds");
            return Err(vm.runtime_err("AssertionError", why));
        }
        act(vm, host, "test_wait", &[LOOK.into()])?;
        left -= f64::from(LOOK);
    }
}

/// An error in the words of a test: its last line when it is only an assertion.
fn told(error: &PyError, compared: &str) -> String {
    match (error.exception_kind(), error.frames().last()) {
        (_, None) => error.to_string(),
        ("AssertionError", Some(at)) => {
            let text = error.message_text();
            let text = if text.is_empty() { compared } else { &text };
            format!("{}, line {}: {text}", at.file, at.line)
        }
        ("OutOfFuel", Some(at)) => format!(
            "{}, line {}: stopped, it does not end by itself",
            at.file, at.line
        ),
        _ => error.to_string(),
    }
}
