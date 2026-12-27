//! The interpreter of one plugin: its variables, memory and fuel, and the calls into it.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use cs_mod_api::services::{PluginRuntimeKind, SharedPlatformServices};
use cs_mod_api::{CustomWeaponSpec, HookId, HookPhase, Permissions};
use cs_mod_host::live::{LiveError, LiveHost, LiveValue, Trial, at_load};
use cs_mod_host::natives::{ActiveEvent, EngineOp, RpcDispatcher, TimerRequest};
use cs_mod_host::view::View;

use crate::ast::{Program, Stmt, StmtKind};
use crate::bindings;
use crate::builtins::{Args, Native};
use crate::clock::Instant;
use crate::code::Globals;
use crate::compile::compile;
use crate::error::{CallFrame, PyError, Raised};
use crate::run::{Frame, Ret};
use crate::runtime::testing::Loan;
use crate::value::{
    Heap, HeapObj, Inner, Kind, Name, NativeObjKind, ObjId, PyKey, PyPluginMeta, PyVal,
    collect_val_handles,
};

/// The most Python functions that wait for each other, as in CPython.
pub const MAX_CALL_DEPTH: usize = 1000;
/// The most functions of the interpreter that wait for a Python function: `sorted` for its key,
/// `sum` for a generator. They are on the stack of the server, which is not large.
pub const MAX_NATIVE_DEPTH: usize = 40;
/// The most calls of the interpreter inside each other, with those that never come to a function in
/// Python.
pub(crate) const MAX_NESTED: usize = 100;
pub const MAX_STR_LEN: usize = 256 * 1024;
pub const MAX_SEQ_LEN: usize = 65_536;
/// So much fuel is used between two looks at the clock: more of it when that took less than
/// `SHORT`, less of it when it took longer than `LONG`.
const FUEL_PART: (u64, u64) = (64, 1024);
const SHORT: Duration = Duration::from_millis(1);
const LONG: Duration = Duration::from_millis(8);
/// The most time in the game itself that does not count for a call.
const MOST_IN_GAME: Duration = Duration::from_secs(5);

/// How long one call from outside may take. The fuel ends a call long before, this is for what costs
/// more than its fuel: it is far above what a plugin needs on a slow and busy computer.
fn most_time(budget: u64) -> Duration {
    let time = Duration::from_millis(2000 + budget / 1000);
    time * if cfg!(debug_assertions) { 10 } else { 1 }
}
/// The most steps of the comparisons in one expression.
const MAX_COMPARED: u64 = 200_000;
/// How many keys are compared for one fuel where a key is looked for in a set or dict.
pub(crate) const KEYS_PER_FUEL: u64 = 64;
/// So many bytes are copied for one fuel, once a call copied `FREE_BYTES`.
const BYTES_PER_FUEL: usize = 4096;
const FREE_BYTES: usize = 16 << 20;

/// So many tuples can be inside each other.
const DEEPEST_TUPLE: usize = 100;

pub type Res<T = PyVal> = Result<T, PyError>;
pub type Host<'a, 'b> = Option<&'a mut HostBridge<'b>>;

/// For the time of a call, see [`PyVm::reset_fuel_and_time`].
#[derive(Debug, Default)]
struct Clock {
    most: Duration,
    seen: Option<Instant>,
    part: u64,
    in_game: Duration,
    late: bool,
}

/// Registered `@mod.hook(...)` callback.
#[derive(Debug, Clone)]
pub struct RegisteredPyHook {
    pub hook: HookId,
    pub phase: HookPhase,
    pub priority: i32,
    /// The messages it is for; none is all of them.
    pub only: Vec<String>,
    pub func: PyVal,
}

/// Registered `@mod.chat_command(...)` handler.
#[derive(Debug, Clone)]
pub struct RegisteredChatCmd {
    pub commands: Vec<String>,
    pub suppress: bool,
    pub description: String,
    /// Admin flags of which the player needs one; 0 is anybody.
    pub flags: u32,
    pub func: PyVal,
}

/// Registered `@mod.console_command(...)` handler.
#[derive(Debug, Clone)]
pub struct RegisteredConsoleCmd {
    pub commands: Vec<String>,
    pub description: String,
    pub flags: u32,
    pub func: PyVal,
}

/// Timer registered at import time via `@mod.timer(...)` or top-level `mod.set_timer`/`after`/`repeat`.
#[derive(Debug, Clone)]
pub struct RegisteredStartupTimer {
    pub local_id: u32,
    pub delay_ms: u32,
    pub repeat: bool,
    pub cb_id: i32,
    pub arg: i32,
}

/// Transient per-invocation bridge to `ServerModHost` snapshot, services, and transactional ops.
pub struct HostBridge<'a> {
    pub mod_id: String,
    pub snapshot: View<'a>,
    pub live: Option<&'a dyn LiveHost>,
    /// Only in a test.
    pub lent: Option<&'a dyn Loan>,
    pub event: &'a ActiveEvent,
    /// In a hook about a command of a player: its slot and the buttons of that command.
    pub command: Option<(i32, i32)>,
    pub storage_read: &'a BTreeMap<String, String>,
    pub storage_overlay: BTreeMap<String, Option<String>>,
    pub storage_writes: Vec<(String, Option<String>)>,
    pub permissions: Permissions,
    pub http_hosts: &'a [String],
    pub services: &'a SharedPlatformServices,
    pub rpc_dispatcher: Option<&'a Arc<dyn RpcDispatcher>>,
    pub ops: Vec<EngineOp>,
    pub timers: Vec<TimerRequest>,
    pub cancel_timers: Vec<u32>,
    pub next_local_timer_id: u32,
    pub override_i32: Option<i32>,
    pub override_i32_2: Option<i32>,
    pub override_f32: Option<f32>,
    pub override_str: Option<String>,
    pub rpc_return_str: Option<String>,
    pub logs: Vec<String>,
    pub runtime_kind: PluginRuntimeKind,
}

impl<'a> HostBridge<'a> {
    pub fn has_perm(&self, perm: cs_mod_api::Permission) -> bool {
        self.permissions.contains(perm)
    }

    /// Asks the engine for something, and shows the plugin its own change at once.
    pub fn ask(&mut self, op: EngineOp) {
        self.snapshot.own_change(&op);
        self.ops.push(op);
    }

    /// Asks the engine something that it answers at once, after what was asked for before.
    pub fn live(&mut self, name: &str, args: &[LiveValue]) -> Result<LiveValue, LiveError> {
        self.live_at_a_price(name, args).0
    }

    /// As [`live`](Self::live), and the fuel for the work that it was.
    pub fn live_at_a_price(
        &mut self,
        name: &str,
        args: &[LiveValue],
    ) -> (Result<LiveValue, LiveError>, u64) {
        let Some(live) = self.live else {
            return (self.live_later(name, args), 0);
        };
        let (result, refresh) = live.call(std::mem::take(&mut self.ops), name, args);
        let fuel = refresh.fuel();
        self.snapshot.refresh(refresh);
        (result, fuel)
    }

    /// Keeps a call until the map starts, if it is one for that.
    fn live_later(&mut self, name: &str, args: &[LiveValue]) -> Result<LiveValue, LiveError> {
        let needed = at_load(name).ok_or_else(|| LiveError::nowhere(name))?;
        if !self.has_perm(needed) {
            return Err(LiveError::Permission(needed));
        }
        let (name, args) = (name.to_string(), args.to_vec());
        self.ops.push(EngineOp::Live { name, args });
        Ok(LiveValue::None)
    }

    pub fn storage_get(&self, key: &str) -> Option<String> {
        if let Some(ov) = self.storage_overlay.get(key) {
            return ov.clone();
        }
        self.storage_read.get(key).cloned()
    }

    pub fn storage_set(&mut self, key: String, val: String) {
        self.storage_overlay.insert(key.clone(), Some(val.clone()));
        self.storage_writes.push((key, Some(val)));
    }

    pub fn storage_delete(&mut self, key: String) -> bool {
        let existed = self.storage_get(&key).is_some();
        self.storage_overlay.insert(key.clone(), None);
        self.storage_writes.push((key, None));
        existed
    }

    /// What is stored has become `now`.
    pub fn stored_now(&mut self, now: BTreeMap<String, String>) {
        let gone = self.storage_read.keys().map(|k| (k.clone(), None));
        self.storage_overlay = gone.collect();
        let there = now.into_iter().map(|(k, v)| (k, Some(v)));
        self.storage_overlay.extend(there);
    }

    pub fn storage_snapshot_map(&self) -> BTreeMap<String, String> {
        let mut merged = self.storage_read.clone();
        for (k, v) in &self.storage_overlay {
            match v {
                Some(val) => {
                    merged.insert(k.clone(), val.clone());
                }
                None => {
                    merged.remove(k);
                }
            }
        }
        merged
    }
}

/// What a Python function that runs, or the server, has of the memory while something it called
/// runs in its turn. Values in the hands of the interpreter are not on the stack: nothing that was
/// there when the last safe point was passed goes away, nor what was made since.
#[derive(Debug, Default)]
pub struct Level {
    /// What was made up to here belongs to who called.
    old: u64,
    /// The count of objects at the last safe point.
    mark: u64,
    /// What was made since.
    held: Vec<ObjId>,
}

/// A module that is written in Python itself, see `crate::lib_py`.
#[derive(Debug)]
pub struct Lib {
    pub name: &'static str,
    pub globals: Globals,
    /// The bytes of its variables when it was loaded, which are not the plugin's.
    pub own: usize,
}

/// What `print` wrote without an end of line.
#[derive(Debug, Default)]
pub(crate) struct Line(pub String);

/// Self-contained pure-Rust Python 3 VM for a single plugin instance.
pub struct PyVm {
    /// The file of the code that is being loaded.
    pub file_name: Arc<str>,
    pub mod_id: String,
    pub heap: Heap,
    pub globals: Globals,
    pub(crate) libs: Vec<Lib>,
    pub builtins: BTreeMap<String, PyVal>,
    pub modules: BTreeMap<String, PyVal>,
    /// The variables and values of all functions that run.
    pub(crate) stack: Vec<PyVal>,
    pub frames: Vec<Frame>,
    /// The next step of the last frame.
    pub(crate) pc: u32,
    pub scopes: Vec<Level>,
    /// How many objects were ever made when the server made its last call.
    begun: u64,
    /// The next safe point clears up: see [`Self::check_memory_budget`].
    pub(crate) starved: Cell<bool>,
    /// See [`Self::nested`].
    pub(crate) nested: usize,
    /// The last [`run`](Self::run) ended at a `yield`.
    pub(crate) yielded: bool,
    /// Values that a function which stands still has in its hands, see `runtime::testing`.
    pub pinned: Vec<PyVal>,
    pub fuel_remaining: u64,
    pub fuel_budget: u64,
    /// See [`Self::reset_fuel_and_time`].
    fuel_later: u64,
    /// The steps of the comparisons that are not paid for yet, see [`Self::pay_compared`].
    compared: Cell<u64>,
    /// A comparison gave up; the expression that asked for it says so.
    too_far: Cell<bool>,
    deadline: Option<Instant>,
    /// The time that led to the deadline, the last look at the clock and the fuel until the next.
    clock: Clock,
    /// The bytes of texts and tuples that are not in the heap, when they were last counted.
    outside: usize,
    /// Those made since.
    loose: usize,
    /// The bytes of the long texts and tuples that were copied in this call.
    copied: usize,
    /// So much is made between two collections.
    gc_after: usize,
    pub rng_state: u64,
    /// What stands for players and entities (by their number in a live call) where a value is
    /// shown to a person.
    pub labels: BTreeMap<i64, String>,
    /// The texts that objects gave of themselves, for who can only read: as `str` and as `repr`.
    pub(crate) shown: HashMap<(ObjId, bool), String>,
    /// The same for whether an object is true.
    pub(crate) truths: HashMap<ObjId, bool>,
    /// The exception that is being handled.
    pub active_exc: Option<PyVal>,
    pub pending_logs: Vec<String>,
    pub(crate) line: Line,

    /// The classes of the interpreter by their [`Kind`].
    pub(crate) types: Vec<ObjId>,
    pub(crate) exceptions: BTreeMap<String, ObjId>,
    /// The classes of the objects of the game, for `type(player)`.
    pub(crate) game_types: BTreeMap<String, PyVal>,
    /// The objects of functions of the interpreter, by their address.
    pub(crate) natives: HashMap<usize, ObjId>,
    pub(crate) not_implemented: PyVal,
    pub(crate) ellipsis: PyVal,
    pub(crate) found: crate::object::Found,
    /// The random numbers after `random.seed(...)`; without it they are those of the game.
    pub(crate) twister: Option<crate::modules::Twister>,
    /// The last `assert a == b` that failed, with both values.
    pub(crate) failed_assert: String,
    /// When the plugin was loaded.
    pub(crate) born: Instant,

    // Plugin registrations collected via decorators or imperative calls
    pub meta: PyPluginMeta,
    pub hooks: Vec<RegisteredPyHook>,
    pub chat_commands: Vec<RegisteredChatCmd>,
    pub console_commands: Vec<RegisteredConsoleCmd>,
    pub startup_timers: Vec<RegisteredStartupTimer>,
    pub timer_callbacks: BTreeMap<i32, PyVal>,
    pub timer_id_to_cb: BTreeMap<u32, i32>,
    pub next_timer_id: u32,
    pub menu_callbacks: BTreeMap<i32, PyVal>,
    pub rpc_exports: BTreeMap<i32, (String, PyVal)>,
    pub event_callbacks: BTreeMap<i32, (String, PyVal)>,
    pub webhook_callbacks: BTreeMap<i32, PyVal>,
    /// Functions given to live calls, until the server is done with them.
    pub callbacks: BTreeMap<i32, PyVal>,
    pub next_cb_id: i32,
    pub init_ops: Vec<EngineOp>,
    /// The texts of `mod.load_lang_*` at the top of the file, whether they are in the format of
    /// AMX Mod X, for when the services are there.
    pub init_texts: Vec<(bool, String)>,
    /// The fields of `PlayerData` that are True or False, with the name of their store.
    pub yes_no_fields: BTreeSet<(String, String)>,
    /// Where declarations are tried out while the file runs for the first time.
    pub trial: Option<Trial>,
    /// What the plugin may do, once it is known; see `bindings::may_at_load`.
    pub permissions: Option<Permissions>,
    pub init_custom_weapons: Vec<CustomWeaponSpec>,
}

impl PyVm {
    pub fn new(mod_id: &str, file_name: &str, max_memory_bytes: usize) -> Res<Self> {
        let mut vm = Self {
            file_name: file_name.into(),
            mod_id: mod_id.to_string(),
            heap: Heap::new(max_memory_bytes),
            globals: Globals::default(),
            libs: Vec::new(),
            builtins: BTreeMap::new(),
            modules: BTreeMap::new(),
            stack: Vec::new(),
            frames: Vec::new(),
            pc: 0,
            scopes: Vec::new(),
            begun: 0,
            starved: Cell::new(false),
            nested: 0,
            yielded: false,
            pinned: Vec::new(),
            fuel_remaining: 500_000,
            fuel_budget: 500_000,
            fuel_later: 0,
            compared: Default::default(),
            too_far: Default::default(),
            deadline: None,
            clock: Clock::default(),
            outside: 0,
            loose: 0,
            copied: 0,
            gc_after: 0,
            rng_state: 0x2545_F491_4F6C_DD1D,
            labels: BTreeMap::new(),
            shown: HashMap::new(),
            truths: HashMap::new(),
            active_exc: None,
            pending_logs: Vec::new(),
            line: Line::default(),
            types: Vec::new(),
            exceptions: BTreeMap::new(),
            game_types: BTreeMap::new(),
            natives: HashMap::new(),
            not_implemented: PyVal::None,
            ellipsis: PyVal::None,
            found: Default::default(),
            twister: None,
            failed_assert: String::new(),
            born: Instant::now(),
            meta: PyPluginMeta::default(),
            hooks: Vec::new(),
            chat_commands: Vec::new(),
            console_commands: Vec::new(),
            startup_timers: Vec::new(),
            timer_callbacks: BTreeMap::new(),
            timer_id_to_cb: BTreeMap::new(),
            next_timer_id: 1,
            menu_callbacks: BTreeMap::new(),
            rpc_exports: BTreeMap::new(),
            event_callbacks: BTreeMap::new(),
            webhook_callbacks: BTreeMap::new(),
            callbacks: BTreeMap::new(),
            next_cb_id: 1,
            init_ops: Vec::new(),
            init_texts: Vec::new(),
            yes_no_fields: BTreeSet::new(),
            trial: None,
            permissions: None,
            init_custom_weapons: Vec::new(),
        };
        // What the interpreter itself needs is not the plugin's memory.
        vm.heap.begin_free();
        vm.make_types()?;
        vm.make_exceptions()?;
        crate::builtins::install(&mut vm)?;
        bindings::install_cs16_module(&mut vm)?;
        vm.heap.end_free();
        let name = PyVal::text("__main__");
        vm.globals.insert("__name__".to_string(), name);
        let file = PyVal::text(file_name);
        vm.globals.insert("__file__".to_string(), file);
        vm.globals.insert("__doc__".to_string(), PyVal::None);
        vm.plan_gc();
        Ok(vm)
    }

    // Memory

    pub fn memory_limit_err(&self) -> PyError {
        PyError::MemoryLimit {
            limit: self.heap.max_bytes(),
            frames: self.trace(),
        }
    }

    pub fn used_memory_bytes(&self) -> usize {
        let outside = self.outside.saturating_add(self.loose);
        self.heap.approx_bytes().saturating_add(outside)
    }

    pub fn remaining_memory_bytes(&self) -> usize {
        self.heap
            .max_bytes()
            .saturating_sub(self.used_memory_bytes())
    }

    /// Whether there is room for so many bytes more. What nobody needs any more still counts until
    /// it is cleared away, and that is not possible in the middle of a step. So a step may use as
    /// much again; the next safe point clears up, and there it is an error if it is still too much.
    pub fn check_memory_budget(&self, needed_bytes: usize) -> Res<()> {
        let max = self.heap.max_bytes();
        let all = self.used_memory_bytes().saturating_add(needed_bytes);
        if all <= max || self.starved.get() && needed_bytes <= max && all <= 2 * max {
            return Ok(());
        }
        // What is outside of the heap may be gone already.
        let outside = self.weigh_outside().saturating_add(needed_bytes);
        let all = self.heap.approx_bytes().saturating_add(outside);
        if all > max {
            if needed_bytes > max || all > 2 * max {
                return Err(self.memory_limit_err());
            }
            self.starved.set(true);
        }
        Ok(())
    }

    /// The bytes of the texts and tuples on the stack and in the global variables.
    fn weigh_outside(&self) -> usize {
        let one = |v: &PyVal| match v {
            PyVal::Str(text) => text.len(),
            // It is there once, however many places have it.
            PyVal::Tuple(items) => items.share(),
            _ => 0,
        };
        let stack: usize = self.stack.iter().map(one).sum();
        let more = |lib: &Lib| lib.globals.bytes().saturating_sub(lib.own);
        let libs: usize = self.libs.iter().map(more).sum();
        stack + self.globals.bytes() + libs
    }

    #[cold]
    pub(crate) fn pay_copy(&mut self, bytes: usize) -> Res<()> {
        self.copied = self.copied.saturating_add(bytes);
        match self.copied > FREE_BYTES {
            true => self.consume_fuel((bytes / BYTES_PER_FUEL) as u64),
            false => Ok(()),
        }
    }

    /// Counts a text that was made or copied, and pays for the copying.
    pub(crate) fn made(&mut self, bytes: usize) -> Res<()> {
        if bytes >= BYTES_PER_FUEL {
            if bytes > self.heap.max_bytes() {
                return Err(self.memory_limit_err());
            }
            self.pay_copy(bytes)?;
        }
        self.count(bytes)
    }

    /// Counts a text or tuple that is outside of the heap now.
    pub(crate) fn count(&mut self, bytes: usize) -> Res<()> {
        self.loose = self.loose.saturating_add(bytes);
        if self.used_memory_bytes() > self.heap.max_bytes() {
            if !self.starved.get() {
                self.outside = self.weigh_outside() + bytes;
                self.loose = 0;
            }
            self.make_room(0)?;
        }
        Ok(())
    }

    /// [`Self::check_memory_budget`]; if it is too much for now the next step clears up.
    #[cold]
    fn make_room(&mut self, needed: usize) -> Res<()> {
        self.check_memory_budget(needed)?;
        if self.starved.get() {
            // Without steps left the loop comes to `slow_step`.
            self.fuel_later += std::mem::take(&mut self.fuel_remaining);
        }
        Ok(())
    }

    /// Before a step when the steps have run out, or when it is time to clear up.
    #[cold]
    pub(crate) fn slow_step(&mut self) -> Res<()> {
        if self.starved.get() {
            self.clear_up()?;
        }
        self.consume_fuel(1)
    }

    /// A text as a value; its bytes count.
    pub(crate) fn new_text(&mut self, text: String) -> Res {
        if text.len() > MAX_STR_LEN {
            return Err(self.too_long(text.len()));
        }
        self.made(text.len())?;
        Ok(PyVal::Str(text))
    }

    pub(crate) fn too_long(&self, bytes: usize) -> PyError {
        let why = format!("a text of {bytes} bytes is longer than the most, {MAX_STR_LEN}");
        self.runtime_err("MemoryError", why)
    }

    /// Copying, comparing and dropping a tuple go through all its levels on the server's stack.
    pub(crate) fn new_tuple(&mut self, items: Vec<PyVal>) -> Res {
        self.check_depth(&items)?;
        let own = items
            .iter()
            .map(|v| v.as_str().map_or(24, |t| 24 + t.len()));
        let own: usize = own.sum();
        let tuple = PyVal::tuple(items);
        let bytes = tuple.approx_size();
        if bytes > self.heap.max_bytes() {
            return Err(self.memory_limit_err());
        }
        if own >= BYTES_PER_FUEL {
            self.pay_copy(own)?;
        }
        self.count(bytes)?;
        Ok(tuple)
    }

    pub(crate) fn check_depth(&self, items: &[PyVal]) -> Res<()> {
        let deep = |v: &PyVal| matches!(v, PyVal::Tuple(all) if all.levels() >= DEEPEST_TUPLE);
        if items.iter().any(deep) {
            let why = format!("a tuple is nested more than {DEEPEST_TUPLE} deep");
            return Err(self.value_err(why));
        }
        Ok(())
    }

    /// `added` bytes came to an object that is there already.
    #[inline]
    pub(crate) fn grow(&mut self, added: usize) -> Res<()> {
        self.heap.grow(added);
        if self.used_memory_bytes() > self.heap.max_bytes() {
            self.make_room(0)?;
        }
        Ok(())
    }

    pub fn alloc(&mut self, obj: HeapObj) -> Res<ObjId> {
        let size = obj.approx_size();
        if size >= BYTES_PER_FUEL {
            self.pay_copy(size)?;
        }
        if self.used_memory_bytes().saturating_add(size) > self.heap.max_bytes() {
            self.make_room(size)?;
        }
        let id = self.heap.put(obj, size);
        if let Some(level) = self.scopes.last_mut() {
            level.held.push(id);
        }
        Ok(id)
    }

    pub(crate) fn new_obj(&mut self, obj: HeapObj) -> Res {
        Ok(PyVal::Handle(self.alloc(obj)?))
    }

    pub(crate) fn new_list(&mut self, items: Vec<PyVal>) -> Res {
        self.new_obj(HeapObj::List(items))
    }

    pub(crate) fn new_dict(&mut self, entries: Vec<(PyKey, PyVal)>) -> Res {
        self.new_obj(HeapObj::Dict(entries))
    }

    /// Does something for the interpreter itself, such as loading a module that is written in
    /// Python: the plugin pays neither fuel nor memory for it.
    pub(crate) fn unpaid<T>(&mut self, work: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        const FUEL: u64 = 20_000_000;
        if !self.heap.begin_free() {
            return work(self);
        }
        let fuel = (
            self.fuel_remaining,
            self.fuel_later,
            self.fuel_budget,
            self.deadline.take(),
        );
        (self.fuel_remaining, self.fuel_later, self.fuel_budget) = (FUEL, 0, FUEL);
        let memory = (self.outside, self.loose);
        (self.outside, self.loose, self.gc_after) = (0, 0, usize::MAX);
        let (old, begun) = (self.heap.born(), Instant::now());
        let result = work(self);
        (
            self.fuel_remaining,
            self.fuel_later,
            self.fuel_budget,
            self.deadline,
        ) = fuel;
        self.deadline = self.deadline.map(|end| end + begun.elapsed());
        // What it left behind goes at once, so that what stays can be counted.
        let mut roots = self.roots();
        roots.extend(
            self.scopes
                .iter()
                .flat_map(|l| &l.held)
                .map(|id| PyVal::Handle(*id)),
        );
        self.heap.gc_collect(&roots, old);
        self.found.forget();
        self.heap.end_free();
        (self.outside, self.loose) = memory;
        self.plan_gc();
        result
    }

    fn plan_gc(&mut self) {
        let max = self.heap.max_bytes();
        let left = max.saturating_sub(self.heap.approx_bytes() + self.outside);
        self.gc_after = (left / 4).max(max / 64);
    }

    /// Nothing is in the hands of the interpreter here but what is on the stack.
    #[inline]
    pub(crate) fn safe_point(&mut self) -> Res<()> {
        if self.starved.get() {
            self.clear_up()?;
        }
        if self.heap.fresh().saturating_add(self.loose) > self.gc_after {
            // Texts and tuples outside of the heap go by themselves: often a look is enough.
            if self.loose > self.gc_after / 2 {
                self.outside = self.weigh_outside();
                self.loose = 0;
                self.consume_fuel(self.stack.len() as u64 / 64)?;
            }
            if self.heap.fresh() > self.gc_after / 2 {
                self.collect()?;
            }
        }
        let born = self.heap.born();
        if let Some(level) = self.scopes.last_mut() {
            level.mark = born;
            level.held.clear();
        }
        Ok(())
    }

    /// The memory is full.
    #[cold]
    fn clear_up(&mut self) -> Res<()> {
        self.collect()?;
        if self.used_memory_bytes() > self.heap.max_bytes() {
            return Err(self.memory_limit_err());
        }
        self.consume_fuel(self.heap.approx_bytes() as u64 / 1024)
    }

    #[cold]
    fn collect(&mut self) -> Res<()> {
        let mut roots = self.roots();
        let old = self.scopes.last().map_or(0, |l| l.old);
        if let [.., caller, _] = &self.scopes[..] {
            roots.extend(caller.held.iter().map(|id| PyVal::Handle(*id)));
        }
        // What is there from the start costs nothing: what fills the memory paid for the copying.
        let cost = (self.heap.slots() + roots.len()).saturating_sub(4096) as u64 / 16;
        self.heap.gc_collect(&roots, old);
        self.after_gc();
        self.consume_fuel(cost)
    }

    /// What a failed call held is garbage, and it may be nearly all there is room for. The server
    /// may still hold what was there before the call.
    pub(crate) fn drop_the_rest(&mut self, error: &PyError) {
        let mut roots = self.roots();
        if let PyError::Runtime { value, .. } = error {
            roots.extend(value.0.clone());
        }
        self.heap.gc_collect(&roots, self.begun);
        self.after_gc();
    }

    fn after_gc(&mut self) {
        self.starved.set(false);
        // The number of an object that went may be that of another one now.
        self.found.forget();
        self.outside = self.weigh_outside();
        self.loose = 0;
        self.plan_gc();
    }

    fn roots(&self) -> Vec<PyVal> {
        let mut roots = Vec::with_capacity(self.stack.len() + self.globals.values.len() + 256);
        // A copy of a text would be for nothing.
        let holds = |v: &&PyVal| match v {
            PyVal::Handle(_) => !v.is_unbound(),
            PyVal::Tuple(items) => items.has_handles(),
            _ => false,
        };
        roots.extend(self.stack.iter().filter(holds).cloned());
        for globals in self.libs.iter().map(|l| &l.globals).chain([&self.globals]) {
            roots.extend(globals.values.iter().filter(holds).cloned());
        }
        roots.extend(self.builtins.values().cloned());
        roots.extend(self.modules.values().cloned());
        roots.extend(self.frames.iter().filter_map(Frame::root));
        roots.extend(self.frames.iter().filter_map(|f| f.outer.clone()));
        roots.extend(self.active_exc.clone());
        roots.extend(self.types.iter().map(|id| PyVal::Handle(*id)));
        roots.extend(self.exceptions.values().map(|id| PyVal::Handle(*id)));
        roots.extend(self.natives.values().map(|id| PyVal::Handle(*id)));
        roots.extend(self.game_types.values().cloned());
        roots.extend([self.not_implemented.clone(), self.ellipsis.clone()]);
        roots.extend(self.hooks.iter().map(|h| h.func.clone()));
        roots.extend(self.chat_commands.iter().map(|c| c.func.clone()));
        roots.extend(self.console_commands.iter().map(|c| c.func.clone()));
        roots.extend(self.timer_callbacks.values().cloned());
        roots.extend(self.menu_callbacks.values().cloned());
        roots.extend(self.rpc_exports.values().map(|(_, f)| f.clone()));
        roots.extend(self.event_callbacks.values().map(|(_, f)| f.clone()));
        roots.extend(self.webhook_callbacks.values().cloned());
        roots.extend(self.callbacks.values().cloned());
        roots.extend(self.pinned.iter().cloned());
        roots
    }

    /// Runs between-call GC if heap has grown significantly.
    pub fn maybe_gc(&mut self) {
        self.end_line();
        let max = self.heap.max_bytes();
        let fresh = self.heap.fresh().saturating_add(self.loose);
        let little = fresh < max / 32 && (self.used_memory_bytes() < max / 2 || fresh < max / 128);
        if little && !self.starved.get() {
            return;
        }
        // In the middle of a call, see `runtime::testing`: the values of that call are pinned.
        let roots = self.roots();
        self.heap.gc_collect(&roots, 0);
        self.after_gc();
    }

    // Fuel

    pub fn next_callback_id(&mut self) -> i32 {
        let id = self.next_cb_id;
        self.next_cb_id = self.next_cb_id.wrapping_add(1).max(1);
        id
    }

    /// Allocates the next non-zero monotonic per-mod timer ID shared across startup and runtime
    /// `set_timer` / `after` / `repeat` / `@mod.timer` registrations.
    pub fn alloc_timer_id(&mut self) -> u32 {
        let id = self.next_timer_id.max(1);
        self.next_timer_id = id.wrapping_add(1).max(1);
        id
    }

    pub fn reset_fuel(&mut self, budget: u64) {
        self.reset_fuel_and_time(budget, most_time(budget));
    }

    /// The same with a limit of its own for the time. The fuel comes in parts, and the clock is read
    /// before each: a function of the interpreter can take longer than what it costs.
    pub fn reset_fuel_and_time(&mut self, budget: u64, time: Duration) {
        self.copied = 0;
        self.fuel_budget = budget;
        self.fuel_remaining = budget.min(FUEL_PART.0);
        self.fuel_later = budget - self.fuel_remaining;
        let now = Instant::now();
        self.deadline = Some(now + time);
        self.clock = Clock {
            most: time,
            seen: Some(now),
            part: FUEL_PART.0,
            in_game: Duration::ZERO,
            late: false,
        };
    }

    /// Asks the game for something. The time that it takes there is not that of the plugin.
    pub(crate) fn in_game<T>(&mut self, ask: impl FnOnce() -> T) -> T {
        let Some(end) = self.deadline else {
            return ask();
        };
        let before = Instant::now();
        let answer = ask();
        let took = before.elapsed().min(MOST_IN_GAME - self.clock.in_game);
        self.clock.in_game += took;
        self.deadline = Some(end + took);
        self.clock.seen = self.clock.seen.map(|seen| seen + took);
        answer
    }

    /// Looks at the clock. `false`: the time is over.
    fn in_time(&mut self) -> bool {
        let Some(end) = self.deadline else {
            return true;
        };
        let now = Instant::now();
        let took = self
            .clock
            .seen
            .map(|seen| now.saturating_duration_since(seen));
        self.clock.part = match took {
            Some(took) if took > LONG => (self.clock.part / 8).max(1),
            Some(took) if took > SHORT => self.clock.part,
            _ => (self.clock.part * 2).min(FUEL_PART.1),
        };
        self.clock.seen = Some(now);
        self.clock.late = now >= end;
        !self.clock.late
    }

    #[cold]
    fn next_fuel(&mut self, cost: u64) -> bool {
        let part = match (self.starved.get(), self.deadline) {
            (true, _) => cost - self.fuel_remaining,
            (false, None) => u64::MAX,
            (false, Some(_)) => {
                if !self.in_time() {
                    return false;
                }
                cost.max(self.clock.part)
            }
        };
        let part = self.fuel_later.min(part);
        self.fuel_later -= part;
        self.fuel_remaining += part;
        self.fuel_remaining >= cost
    }

    pub fn fuel_used(&self) -> u64 {
        self.fuel_budget
            .saturating_sub(self.fuel_remaining + self.fuel_later)
    }

    /// All that the call may still use, the parts not yet given out too.
    pub(crate) fn fuel_left(&self) -> u64 {
        self.fuel_remaining + self.fuel_later
    }

    #[inline]
    pub fn consume_fuel(&mut self, cost: u64) -> Res<()> {
        if self.fuel_remaining < cost && !self.next_fuel(cost) {
            return Err(self.out_of_fuel());
        }
        self.fuel_remaining -= cost;
        Ok(())
    }

    #[cold]
    pub(crate) fn out_of_fuel(&mut self) -> PyError {
        self.fuel_remaining = 0;
        self.fuel_later = 0;
        PyError::OutOfFuel {
            budget: self.fuel_budget,
            time: self
                .clock
                .late
                .then_some(self.clock.most.as_millis() as u64),
            frames: self.trace(),
        }
    }

    /// Counts steps of a comparison. `false`: it has to give up, for good if the fuel is gone.
    pub(crate) fn step(&self, steps: u64) -> bool {
        let all = self.compared.get().saturating_add(steps);
        self.compared.set(all);
        if all > MAX_COMPARED.min(self.fuel_left()) {
            self.too_far.set(true);
        }
        !self.too_far.get()
    }

    /// The comparison goes too deep.
    pub(crate) fn give_up(&self) {
        self.too_far.set(true);
    }

    /// Pays for what was compared since the last time.
    pub(crate) fn pay_compared(&mut self) -> Res<()> {
        if self.compared.get() == 0 && !self.too_far.get() {
            return Ok(());
        }
        let steps = self.compared.take();
        let too_far = self.too_far.take();
        self.consume_fuel(steps)?;
        if too_far {
            let why = "the values are too large or too deeply nested to compare";
            return Err(self.runtime_err("ValueError", why));
        }
        Ok(())
    }

    /// Pays for looking for each of `a` keys among `b` others.
    pub(crate) fn pay_lookups(&mut self, a: usize, b: usize) -> Res<()> {
        self.consume_fuel((a as u64).saturating_mul(b as u64) / KEYS_PER_FUEL)
    }

    pub fn next_rand_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        if x == 0 {
            x = 0x9E37_79B9_7F4A_7C15;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    // Errors

    /// The functions that run. Those of the modules of Python itself are left out: a plugin's
    /// author can do nothing about them.
    pub(crate) fn trace(&self) -> Vec<CallFrame> {
        const FIRST: usize = 20;
        const LAST: usize = 60;
        let len = self.frames.len();
        let mut all = Vec::with_capacity(len.min(FIRST + LAST + 1));
        for (at, frame) in self.frames.iter().enumerate() {
            if len > FIRST + LAST && (FIRST..len - LAST).contains(&at) {
                if at == FIRST {
                    all.push(CallFrame::left_out(len - LAST - FIRST));
                }
                continue;
            }
            if frame.space != 0 && len > 1 {
                continue;
            }
            let pc = if at + 1 == len { self.pc } else { frame.pc };
            all.push(CallFrame {
                file: Arc::clone(&frame.code.file),
                func_name: crate::error::FuncName(Arc::clone(&frame.code.name)),
                line: frame.code.line_of(pc),
            });
        }
        all
    }

    pub fn runtime_err(&self, kind: &str, msg: impl Into<String>) -> PyError {
        PyError::runtime(kind, msg, self.trace())
    }

    pub(crate) fn type_err(&self, msg: impl Into<String>) -> PyError {
        self.runtime_err("TypeError", msg)
    }

    pub(crate) fn value_err(&self, msg: impl Into<String>) -> PyError {
        self.runtime_err("ValueError", msg)
    }

    /// An error with an exception object as its argument, as a `KeyError` has.
    pub(crate) fn err_with(&mut self, kind: &str, args: Vec<PyVal>) -> PyError {
        let frames = self.trace();
        match self.new_exception(kind, args, frames) {
            Ok(value) => self.error_of(&value),
            Err(error) => error,
        }
    }

    // Running

    pub(crate) fn space(&self, space: u32) -> &Globals {
        match space {
            0 => &self.globals,
            n => &self.libs[n as usize - 1].globals,
        }
    }

    pub(crate) fn space_mut(&mut self, space: u32) -> &mut Globals {
        match space {
            0 => &mut self.globals,
            n => &mut self.libs[n as usize - 1].globals,
        }
    }

    /// Looks up the builtins for the names that the code of this space uses.
    pub(crate) fn fill_builtins(&mut self, space: u32) {
        let globals = match space {
            0 => &mut self.globals,
            n => &mut self.libs[n as usize - 1].globals,
        };
        for at in 0..globals.layout().len() {
            if globals.builtins[at].is_unbound()
                && let Some(value) = self.builtins.get(globals.name(at as u32))
            {
                globals.builtins[at] = value.clone();
            }
        }
    }

    /// Executes top-level module code.
    pub fn exec_program(
        &mut self,
        program: &Program,
        fuel_budget: u64,
        host: Option<&mut HostBridge<'_>>,
    ) -> Res<()> {
        self.reset_fuel(fuel_budget);
        let file = Arc::clone(&self.file_name);
        self.exec(&file, program, false, host)?;
        Ok(())
    }

    fn exec(&mut self, file: &Arc<str>, program: &Program, typed: bool, mut host: Host) -> Res {
        self.frames.clear();
        self.scopes.clear();
        self.stack.clear();
        self.active_exc = None;
        let code = compile(file, program, &mut self.globals, typed)?;
        self.fill_builtins(0);
        if let Some(doc) = &code.doc {
            self.globals.insert("__doc__".to_string(), PyVal::text(doc));
        }
        let result = self.run_code(code, 0, None, host.as_deref_mut());
        self.end_line_to(None);
        self.trial = None;
        result.map_err(|error| self.finish(error, host))
    }

    /// Runs the code of a file or of a class.
    pub(crate) fn run_code(
        &mut self,
        code: Arc<crate::code::Code>,
        space: u32,
        names: Option<ObjId>,
        host: Host,
    ) -> Res {
        let start = self.stack.len();
        let count = code.locals.len();
        self.stack.resize(start + count, crate::value::UNBOUND);
        self.push_frame(Frame {
            code,
            pc: 0,
            start: start as u32,
            base: start as u32,
            space,
            names,
            ret: Ret::Out,
            outer: None,
        })?;
        self.run_nested(host)
    }

    /// Runs statements at the end of a program that is loaded already. The value of the last one,
    /// if it is an expression, is the answer, and has the name `_` from then on.
    pub fn exec_typed(&mut self, file: &str, program: &Program, host: &mut HostBridge<'_>) -> Res {
        let last = matches!(
            program.body.last(),
            Some(Stmt {
                kind: StmtKind::Expr(_),
                ..
            })
        );
        let value = self.exec(&file.into(), program, true, Some(host))?;
        if !last || value.is_none() {
            return Ok(PyVal::None);
        }
        self.globals.insert("_".to_string(), value.clone());
        // Who shows it can only read.
        let before = std::mem::take(&mut self.shown);
        let done = self.prepare(&value, true, Some(host));
        if done.is_err() {
            self.shown = before;
        }
        done?;
        Ok(value)
    }

    /// Runs the last frame until it ends, for a function of the interpreter or the server.
    pub(crate) fn run_nested(&mut self, host: Host) -> Res {
        if self.scopes.len() >= MAX_NATIVE_DEPTH {
            self.drop_frame();
            return Err(self.too_deep());
        }
        let born = self.heap.born();
        if self.scopes.is_empty() {
            self.begun = born;
        }
        let old = self.scopes.last().map_or(born, |l| l.mark);
        self.scopes.push(Level {
            old,
            mark: born,
            held: Vec::new(),
        });
        let pc = std::mem::replace(&mut self.pc, 0);
        let floor = self.frames.len() - 1;
        let result = self.run(floor, host);
        self.pc = pc;
        self.scopes.pop();
        if let (Ok(value), Some(level)) = (&result, self.scopes.last_mut()) {
            collect_val_handles(value, &mut level.held);
        }
        result
    }

    /// What a `with` keeps on the stack: the way out, and what `__enter__` gives.
    pub(crate) fn enter_with(&mut self, manager: &PyVal, host: Host) -> Res<()> {
        for name in ["__exit__", "__enter__"] {
            if self.special(manager, name).is_none() {
                let of = self.type_name(manager);
                let why = format!(
                    "'{of}' object does not support the context manager protocol (missed {name} \
                     method)"
                );
                return Err(self.type_err(why));
            }
        }
        let class = self.class_of(manager);
        let exit = self.special(manager, "__exit__").unwrap_or(PyVal::None);
        let exit = self.bound(exit, manager, class, None)?;
        self.stack.push(exit);
        let value = self.call_special(manager, "__enter__", Vec::new(), host)?;
        self.stack.push(value.unwrap_or(PyVal::None));
        Ok(())
    }

    /// Calls a function for the interpreter itself.
    pub(crate) fn call(&mut self, callee: &PyVal, args: Args, host: Host) -> Res {
        if let Some(frame) = self.frames.last_mut() {
            frame.pc = self.pc;
        }
        self.invoke(callee, args, host)
    }

    pub(crate) fn call1(&mut self, callee: &PyVal, arg: PyVal, host: Host) -> Res {
        self.call(callee, Args::of(vec![arg]), host)
    }

    /// Calls a function of the plugin for the server.
    pub fn call_value(
        &mut self,
        callee: PyVal,
        args: Vec<PyVal>,
        kwargs: BTreeMap<String, PyVal>,
        host: Option<&mut HostBridge<'_>>,
    ) -> Res {
        self.consume_fuel(2)?;
        let named = kwargs
            .into_iter()
            .map(|(k, v)| (Name::from(k), v))
            .collect();
        let args = Args { pos: args, named };
        let mut host = host;
        let first = self.frames.is_empty() && self.scopes.is_empty();
        let result = self.call(&callee, args, host.as_deref_mut());
        // The server does not go through a generator: nothing in its function runs, as in Python.
        let result = result.and_then(|value| match self.heap.of(&value) {
            Some(HeapObj::Generator(_)) => Ok(PyVal::None),
            _ => self.lowered(value, host.as_deref_mut()),
        });
        if first {
            self.end_line_to(host.as_deref_mut());
            return result.map_err(|error| self.finish(error, host));
        }
        result
    }

    /// Calls a Python callback passing at most as many positional args as it accepts (when it
    /// doesn't take `*args`), so hooks/commands/timers with fewer params work ergonomically.
    pub fn call_callback_flexible(
        &mut self,
        cb: PyVal,
        args: Vec<PyVal>,
        host: Option<&mut HostBridge<'_>>,
    ) -> Res {
        let most = self.takes(&cb, 0).unwrap_or(usize::MAX);
        let trimmed = args.into_iter().take(most).collect();
        self.call_value(cb, trimmed, BTreeMap::new(), host)
    }

    /// How many arguments a function takes by their place; `None` is any number.
    fn takes(&self, func: &PyVal, deep: usize) -> Option<usize> {
        if deep > 8 {
            return None;
        }
        let without_self = |func: &PyVal| self.takes(func, deep + 1).map(|n| n.saturating_sub(1));
        match self.heap.of(func)? {
            HeapObj::Function(f) => match f.params.vararg {
                Some(_) => None,
                None => Some(f.params.positional.len()),
            },
            HeapObj::BoundMethod { func, receiver } => match self.heap.of(receiver) {
                // `functools.partial` is kept as its `__call__`.
                Some(HeapObj::Instance(obj))
                    if obj.attrs.get("func").is_some()
                        && matches!(obj.attrs.get("args"), Some(PyVal::Tuple(_)))
                        && let Some(call) = self.class_attr(obj.class_id, "__call__")
                        && self.is_same(&call, func) =>
                {
                    self.takes(receiver, deep + 1)
                }
                _ => without_self(func),
            },
            HeapObj::Builtin(native) => native.most(),
            HeapObj::BoundBuiltin { native, .. } => native.most().map(|n| n.saturating_sub(1)),
            HeapObj::Class(class) if !class.native => {
                let PyVal::Handle(id) = func else {
                    return None;
                };
                without_self(&self.class_attr(*id, "__init__")?)
            }
            HeapObj::Instance(obj) => {
                // `functools.partial` has some of them already.
                if let (Some(inner), Some(PyVal::Tuple(given))) =
                    (obj.attrs.get("func"), obj.attrs.get("args"))
                {
                    let most = self.takes(inner, deep + 1)?;
                    // What it has by name cannot come by its place too, nor what is behind it.
                    let named = match obj.attrs.get("keywords").map(|k| self.heap.of(k)) {
                        Some(Some(HeapObj::Dict(entries))) => {
                            self.place_names(inner).iter().position(|name| {
                                entries
                                    .iter()
                                    .any(|(key, _)| key.to_val().as_str() == Some(&**name))
                            })
                        }
                        _ => None,
                    };
                    let most = named.map_or(most, |at| most.min(at));
                    return Some(most.saturating_sub(given.len()));
                }
                without_self(&self.class_attr(obj.class_id, "__call__")?)
            }
            _ => None,
        }
    }

    /// The names of the parameters that a call fills by their places.
    fn place_names(&self, func: &PyVal) -> &[Name] {
        match self.heap.of(func) {
            Some(HeapObj::Function(f)) => &f.params.positional,
            Some(HeapObj::BoundMethod { func, .. }) => {
                self.place_names(func).get(1..).unwrap_or(&[])
            }
            _ => &[],
        }
    }

    /// The value as the functions of the game understand it: they know numbers, texts, lists,
    /// dicts and objects of the game, and ask nobody.
    pub(crate) fn lowered(&mut self, value: PyVal, mut host: Host) -> Res {
        let PyVal::Handle(id) = value else {
            return Ok(value);
        };
        match self.heap.get(id) {
            Some(HeapObj::Instance(obj)) => {
                if let Inner::Value(inner) = &obj.inner {
                    return Ok(inner.clone());
                }
                if self.class_attr(obj.class_id, "__call__").is_some() {
                    return self.get_attr(&value, "__call__", host);
                }
                self.prepare(&value, false, host.as_deref_mut())?;
                let truth = self.truth(&value, host)?;
                self.truths.insert(id, truth);
                Ok(value)
            }
            Some(
                HeapObj::Iter(_)
                | HeapObj::Generator(_)
                | HeapObj::Range { .. }
                | HeapObj::View { .. }
                | HeapObj::Deque { .. }
                | HeapObj::FrozenSet(_)
                | HeapObj::Bytes(_),
            ) => {
                let items = self.collect_items(&value, host)?;
                self.new_list(items)
            }
            Some(HeapObj::List(items)) => {
                // Members of an enum in a list, and objects in it that have a text of their own.
                if items.iter().any(|v| matches!(v, PyVal::Handle(_))) {
                    let items = items.clone();
                    let mut plain = Vec::with_capacity(items.len());
                    let mut other = false;
                    for item in items {
                        self.consume_fuel(1)?;
                        let has_value = matches!(self.heap.of(&item),
                            Some(HeapObj::Instance(obj)) if matches!(obj.inner, Inner::Value(_)));
                        other |= has_value;
                        plain.push(match has_value {
                            true => self.lowered(item, host.as_deref_mut())?,
                            false => item,
                        });
                    }
                    if other {
                        return self.new_list(plain);
                    }
                    self.prepare(&value, false, host)?;
                }
                Ok(value)
            }
            Some(HeapObj::Dict(_)) => {
                self.prepare(&value, false, host)?;
                Ok(value)
            }
            _ => Ok(value),
        }
    }

    /// Calls a function of the game.
    pub(crate) fn call_game(
        &mut self,
        receiver: Option<PyVal>,
        name: &str,
        args: Args,
        mut host: Host,
    ) -> Res {
        self.consume_fuel(1)?;
        let mut pos = Vec::with_capacity(args.pos.len());
        for value in args.pos {
            self.no_generator(&value)?;
            pos.push(self.lowered(value, host.as_deref_mut())?);
        }
        let mut named = BTreeMap::new();
        for (name, value) in args.named {
            self.no_generator(&value)?;
            named.insert(name.to_string(), self.lowered(value, host.as_deref_mut())?);
        }
        let result = match receiver {
            Some(receiver) => bindings::call_native_method(self, receiver, name, pos, named, host),
            None => match name.split_once('.') {
                Some(("cs16", name)) => bindings::call_cs16_fn(self, name, pos, named, host),
                Some(("re", name)) => crate::regexp::call_function(self, name, pos, named, host),
                _ => Err(self.type_err(format!("unknown function '{name}'"))),
            },
        };
        self.shown.clear();
        self.truths.clear();
        result.and_then(|value| self.counted(value))
    }

    /// The server would call it, get a generator, and nothing would run.
    fn no_generator(&self, value: &PyVal) -> Res<()> {
        let func = match self.heap.of(value) {
            Some(HeapObj::BoundMethod { func, .. }) => func,
            _ => value,
        };
        match self.heap.of(func) {
            Some(HeapObj::Function(f)) if f.code.generator => {
                let why = format!(
                    "`{}` has a `yield`, so the server cannot call it: nothing in it would run. \
                     For what comes later use `mod.after(seconds, function)` or a `Scheduler`",
                    f.name
                );
                Err(self.type_err(why))
            }
            _ => Ok(()),
        }
    }

    // Texts for the log

    pub(crate) fn say(&mut self, line: String, host: Host) {
        const MOST: usize = 128;
        const MOST_BYTES: usize = 4 * MAX_STR_LEN;
        let logs = match host {
            Some(host) => &mut host.logs,
            None => &mut self.pending_logs,
        };
        if logs.len() < MOST && logs.iter().map(String::len).sum::<usize>() < MOST_BYTES {
            logs.push(line);
        }
    }

    fn end_line_to(&mut self, host: Host) {
        if !self.line.0.is_empty() {
            let line = std::mem::take(&mut self.line.0);
            self.say(line, host);
        }
    }

    fn end_line(&mut self) {
        self.end_line_to(None);
    }

    pub(crate) fn kind_id(&self, kind: Kind) -> ObjId {
        self.types[kind as usize]
    }

    /// The object of a function of the interpreter.
    pub(crate) fn native_fn(&mut self, native: &'static Native) -> Res {
        let at = crate::scope::address(native);
        if let Some(id) = self.natives.get(&at) {
            return Ok(PyVal::Handle(*id));
        }
        let id = self.alloc(HeapObj::Builtin(native))?;
        self.natives.insert(at, id);
        Ok(PyVal::Handle(id))
    }

    /// The exception object of an error, which is made when somebody catches it.
    pub(crate) fn exception_of(&mut self, error: PyError) -> Res {
        match error {
            PyError::Runtime {
                value: Raised(Some(value)),
                ..
            } => Ok(value),
            PyError::Runtime {
                kind,
                message,
                frames,
                ..
            } => {
                let args = match message.is_empty() {
                    true => Vec::new(),
                    false => vec![PyVal::Str(message)],
                };
                self.new_exception(&kind, args, frames)
            }
            other => Err(other),
        }
    }

    /// Whether the value is an object of the game of this kind.
    pub(crate) fn game(&self, value: &PyVal) -> Option<&NativeObjKind> {
        match self.heap.of(value) {
            Some(HeapObj::Native(kind)) => Some(kind),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, budget: u64, time: Duration) -> (PyError, Duration) {
        let mut vm = PyVm::new("slow", "slow.py", 4 << 20).unwrap();
        let program = crate::parser::parse_source("slow.py", source).unwrap();
        let begun = Instant::now();
        vm.reset_fuel_and_time(budget, time);
        let error = vm
            .exec(&"slow.py".into(), &program, false, None)
            .unwrap_err();
        (error, begun.elapsed())
    }

    #[test]
    fn a_call_ends_when_its_time_is_over_and_nothing_catches_that() {
        let source = "
n = 0
while True:
    try:
        while True:
            n += 1
    except BaseException:
        n = 0
    finally:
        n = 1
";
        let (error, took) = run(source, u64::MAX / 4, Duration::from_millis(200));
        assert!(error.is_out_of_fuel(), "{error}");
        assert_eq!(
            error.message_text(),
            "this call took longer than 0.2 seconds, and all players waited for it"
        );
        // The time can be over at any line of the inner loop.
        let place = |line| {
            error
                .to_string()
                .contains(&format!("slow.py\", line {line}"))
        };
        assert!(place(5) || place(6), "{error}");
        assert!(took >= Duration::from_millis(200), "{took:?}");
        assert!(took < Duration::from_secs(3), "{took:?}");
    }

    #[test]
    fn the_fuel_ends_a_call_long_before_its_time() {
        let (error, _) = run("while True: pass", 500_000, most_time(500_000));
        let text = error.message_text();
        assert_eq!(text, "exceeded per-call instruction fuel budget (500000)");
        assert!(most_time(500_000) >= Duration::from_millis(2500));
    }

    #[test]
    fn the_time_in_the_game_does_not_count_but_not_for_ever() {
        let mut vm = PyVm::new("slow", "slow.py", 4 << 20).unwrap();
        vm.reset_fuel_and_time(1000, Duration::from_millis(50));
        let wait = |time| move || std::thread::sleep(Duration::from_millis(time));
        vm.in_game(wait(120));
        assert!(vm.in_time());
        vm.clock.in_game = MOST_IN_GAME;
        vm.in_game(wait(120));
        assert!(!vm.in_time());
    }
}
