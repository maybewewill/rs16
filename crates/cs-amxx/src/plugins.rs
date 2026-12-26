//! Calls between plugins: registered natives, forwards, `callfunc_*`, public variables; and what
//! happens when a plugin fails.

use cs_engine::EngineApi;
use cs_mod_api::RpcValue;
use cs_mod_api::services::{PluginRuntimeKind, RpcExportEntry};

use crate::containers::{read_cells, write_cells};
use crate::debug::TraceLine;
use crate::natives::{
    AmxxCsHooks, AmxxHostState, AmxxNativeDispatch, FP_ARRAY, FP_CELL, FP_FLOAT, FP_STRING,
    PLUGIN_CONTINUE, PLUGIN_HANDLED,
};
use crate::runtime::{
    AmxxPlugin, PluginStatus, invoke_plugin_in_slots, invoke_plugin_pure_in_slots,
};
use crate::strings::check_vararg;
use crate::table::{NativeFn, PeerFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// `FP_VAL_BYREF` of `amxconst.inc`.
const FP_VAL_BYREF: i32 = 5;

/// `ET_*` of `amxconst.inc`.
const ET_STOP: i32 = 1;
const ET_STOP2: i32 = 2;
const ET_CONTINUE: i32 = 3;

/// Libraries the host stands in for (`#pragma reqlib`).
const LIBRARIES: &[&str] = &[
    "cstrike",
    "csx",
    "engine",
    "fakemeta",
    "fun",
    "hamsandwich",
    "json",
    "nvault",
    "regex",
];
/// Classes of libraries (`#pragma reqclass`).
const CLASSES: &[&str] = &["xstats"];

/// Name, version and author that `amxx modules` and `get_module` show.
pub(crate) const MODULE_TITLES: &[(&str, &str)] = &[
    ("CStrike", "cstrike"),
    ("CSX", "csx"),
    ("Engine", "engine"),
    ("FakeMeta", "fakemeta"),
    ("Fun", "fun"),
    ("Ham Sandwich", "hamsandwich"),
    ("JSON", "json"),
    ("nVault", "nvault"),
    ("RegEx", "regex"),
];

/// A native of a plugin that is running for another plugin.
#[derive(Debug)]
pub(crate) struct NativeFrame {
    /// `None`: called over the shared bus, the arguments are in its call frame.
    caller: Option<usize>,
    /// The caller's argument block.
    params: i32,
    /// Registered with style 1: the arguments are passed directly.
    direct: bool,
    /// `log_error`: raised in the caller when the native returns.
    error: Option<AmxError>,
    /// Arrays `param_convert` copied: address here, address at the caller, cells.
    copies: Vec<(i32, i32, usize)>,
}

impl NativeFrame {
    pub(crate) fn from_bus() -> Self {
        Self {
            caller: None,
            params: 0,
            direct: false,
            error: None,
            copies: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Forward {
    name: String,
    /// `None`: `CreateMultiForward`, all plugins.
    only: Option<usize>,
    exec: i32,
    params: Vec<i32>,
}

/// One argument for a public function of another plugin.
#[derive(Debug, Clone)]
pub(crate) enum Arg {
    Cell(i32),
    /// An array; with an address its cells are copied back to the caller.
    Cells(Vec<i32>, Option<i32>),
}

impl Arg {
    /// An array that holds text.
    pub(crate) fn string(&self) -> Option<String> {
        let Self::Cells(cells, _) = self else {
            return None;
        };
        let bytes: Vec<u8> = cells
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(crate) fn text(s: &[u8], back: Option<i32>) -> Self {
        Self::Cells(s.iter().map(|&b| i32::from(b)).chain([0]).collect(), back)
    }
}

#[derive(Debug, Default)]
pub(crate) struct CallFunc {
    plugin: usize,
    func: usize,
    args: Vec<Arg>,
    /// Which argument a repeated address stands for.
    same: Vec<usize>,
}

/// What `plugins.ini` and the plugin itself say about its errors.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Options {
    /// `debug` in `plugins.ini`: errors come with a trace.
    pub(crate) debug: bool,
    pub(crate) error_filter: Option<usize>,
    pub(crate) native_filter: Option<usize>,
    pub(crate) module_filter: Option<usize>,
}

/// What an error filter may ask about (`dbg_*`).
#[derive(Debug, Default)]
pub(crate) struct Fault {
    text: String,
    trace: Vec<TraceLine>,
}

/// The parts of the host state that are about plugins calling plugins.
#[derive(Debug, Default)]
pub(crate) struct PluginCalls {
    /// The plugins that run right now, the innermost last.
    pub(crate) running: Vec<usize>,
    pub(crate) frames: Vec<NativeFrame>,
    forwards: Vec<Option<Forward>>,
    prepared: Vec<(i32, usize, bool)>,
    callfunc: Option<CallFunc>,
    fault: Option<Fault>,
    /// `register_library`: names other plugins may require.
    libraries: Vec<String>,
    /// `RequestFrame`: plugin, public function, argument.
    pub(crate) next_frame: Vec<(usize, usize, i32)>,
}

impl AmxxHostState {
    /// File name of the plugin that runs, for the tag of its log lines.
    pub(crate) fn running_file(&self) -> &str {
        self.calls
            .running
            .last()
            .and_then(|&i| self.plugin_metas.get(i))
            .map_or("AMXX", |m| m.file_name.as_str())
    }

    fn has_library(&self, name: &str, class: Option<bool>) -> bool {
        let lib = LIBRARIES.contains(&name) || self.calls.libraries.iter().any(|l| l == name);
        match class {
            Some(true) => CLASSES.contains(&name),
            Some(false) => lib,
            None => lib || CLASSES.contains(&name),
        }
    }
}

/// Runs `func` of a plugin that is not on the stack or parked, with arguments copied into it.
fn with_args<R>(
    slots: &mut [AmxxPlugin],
    idx: usize,
    args: &mut [Arg],
    run: impl FnOnce(&mut [AmxxPlugin], &[i32]) -> R,
) -> Result<R, AmxError> {
    let vm = &mut slots[idx].vm;
    let mark = vm.heap_mark();
    let mut cells = Vec::with_capacity(args.len());
    for a in args.iter() {
        cells.push(match a {
            Arg::Cell(v) => *v,
            Arg::Cells(v, _) => vm.allot_array(v)?,
        });
    }
    let r = run(slots, &cells);
    let vm = &mut slots[idx].vm;
    for (a, &addr) in args.iter_mut().zip(&cells) {
        if let Arg::Cells(v, Some(_)) = a {
            *v = read_cells(vm, addr, v.len())?;
        }
    }
    vm.release_heap(mark);
    Ok(r)
}

/// Calls a public function of one plugin while no plugin's machine is out of its place.
pub(crate) fn call_from_host(
    slots: &mut [AmxxPlugin],
    state: &mut AmxxHostState,
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    target: usize,
    func: &str,
    args: &mut [Arg],
) -> Option<i32> {
    let plugin = slots.get(target)?;
    if !plugin.is_running() || plugin.vm.find_public(func).is_none() {
        return None;
    }
    with_args(slots, target, args, |slots, cells| {
        invoke_plugin_in_slots(slots, state, target, eng, hooks, func, cells)
    })
    .ok()?
    .ok()?
}

impl AmxxNativeDispatch<'_, '_> {
    /// Puts the calling plugin's machine back in its place, so that it can be called itself and
    /// others can reach its memory; the same call takes it out again. The host's own code runs
    /// for no plugin: then nothing is out of its place.
    fn swap_vm(&mut self, vm: &mut PawnVm) {
        if self.state.calls.running.last() == Some(&self.plugin_idx) {
            std::mem::swap(vm, &mut self.peers[self.plugin_idx].vm);
        }
    }

    /// Calls a public function of any plugin, the calling one included. `None`: the plugin does
    /// not run, has no such function, or failed (which is logged).
    pub(crate) fn call_public(
        &mut self,
        vm: &mut PawnVm,
        target: usize,
        func: &str,
        args: &mut [Arg],
    ) -> Option<i32> {
        self.swap_vm(vm);
        let ret = self.call_parked(target, func, args);
        self.swap_vm(vm);
        for a in args.iter() {
            if let Arg::Cells(v, Some(addr)) = a {
                let _ = write_cells(vm, *addr, v);
            }
        }
        ret
    }

    fn call_parked(&mut self, target: usize, func: &str, args: &mut [Arg]) -> Option<i32> {
        call_from_host(
            self.peers, self.state, self.eng, self.hooks, target, func, args,
        )
    }

    /// [`Self::call_public`] with plain cells.
    pub(crate) fn call_with_cells(
        &mut self,
        vm: &mut PawnVm,
        target: usize,
        func: &str,
        cells: &[i32],
    ) -> Option<i32> {
        let mut args: Vec<Arg> = cells.iter().map(|&c| Arg::Cell(c)).collect();
        self.call_public(vm, target, func, &mut args)
    }

    /// A native nobody has: the plugin's filter may let the call pass.
    pub(crate) fn filtered_native(&mut self, vm: &mut PawnVm, index: usize, name: &str) -> Res {
        let missing = || AmxError::InvalidNative(name.to_string());
        let filter = self.peers[self.plugin_idx].options.native_filter;
        let filter = filter
            .and_then(|f| vm.publics().get(f))
            .ok_or_else(missing)?;
        let func = filter.name.clone();
        let mut args = [
            Arg::text(name.as_bytes(), None),
            Arg::Cell(index as i32),
            Arg::Cell(1),
        ];
        match self.call_public(vm, self.plugin_idx, &func, &mut args) {
            Some(r) if r != PLUGIN_CONTINUE => Ok(0),
            _ => Err(missing()),
        }
    }

    /// Runs a native another plugin registered.
    pub(crate) fn call_registered(&mut self, vm: &mut PawnVm, p: i32, e: &RpcExportEntry) -> Res {
        let args = push_frame(self.state, self.plugin_idx, vm, p, e)?;
        self.swap_vm(vm);
        let ret = invoke_plugin_in_slots(
            self.peers,
            self.state,
            e.owner_index,
            self.eng,
            self.hooks,
            &e.callback_name,
            &args,
        );
        let end = pop_frame(self.state, self.peers, e.owner_index);
        self.swap_vm(vm);
        end?;
        Ok(ret.ok().flatten().unwrap_or(0))
    }
}

fn push_frame(
    state: &mut AmxxHostState,
    caller: usize,
    vm: &PawnVm,
    p: i32,
    e: &RpcExportEntry,
) -> Result<Vec<i32>, AmxError> {
    let argc = vm.param_count(p)?;
    let direct = e.callback_id == 1;
    let mut frame = NativeFrame::from_bus();
    frame.caller = Some(caller);
    frame.params = p;
    frame.direct = direct;
    state.calls.frames.push(frame);
    if direct {
        (1..=argc).map(|i| vm.param(p, i)).collect()
    } else {
        Ok(vec![caller as i32, argc as i32])
    }
}

fn pop_frame(
    state: &mut AmxxHostState,
    peers: &mut [AmxxPlugin],
    owner: usize,
) -> Result<(), AmxError> {
    let Some(frame) = state.calls.frames.pop() else {
        return Ok(());
    };
    if let Some(caller) = frame.caller {
        for (here, there, n) in frame.copies {
            if let Ok(cells) = read_cells(&peers[owner].vm, here, n) {
                let _ = write_cells(&mut peers[caller].vm, there, &cells);
            }
        }
    }
    frame.error.map_or(Ok(()), Err)
}

/// [`AmxxNativeDispatch::call_registered`] without the engine.
pub(crate) fn call_registered_pure(
    state: &mut AmxxHostState,
    peers: &mut [AmxxPlugin],
    caller: usize,
    vm: &mut PawnVm,
    p: i32,
    e: &RpcExportEntry,
) -> Res {
    let args = push_frame(state, caller, vm, p, e)?;
    std::mem::swap(vm, &mut peers[caller].vm);
    let ret = invoke_plugin_pure_in_slots(peers, state, e.owner_index, &e.callback_name, &args);
    let end = pop_frame(state, peers, e.owner_index);
    std::mem::swap(vm, &mut peers[caller].vm);
    end?;
    Ok(ret.ok().flatten().unwrap_or(0))
}

/// Logs why a plugin stopped, the way the original does. `run` calls the plugin's own error
/// filter: function, arguments.
pub(crate) fn report_fault(
    state: &mut AmxxHostState,
    who: usize,
    options: Options,
    vm: &mut PawnVm,
    error: &AmxError,
    run: impl FnOnce(&mut AmxxHostState, &mut PawnVm, usize, &[i32]) -> Option<i32>,
) {
    if *error == AmxError::Sleep || *error == AmxError::Exit(0) {
        return;
    }
    let debug = options.debug;
    let number = error.number();
    let native = vm.last_native_name().to_string();
    let words = if *error == AmxError::FuelExhausted {
        "endless loop"
    } else {
        AmxError::text_of(number)
    };
    let mut text = format!("Run time error {number}: {words}");
    if matches!(number, 10 | 19) {
        text += &format!(" (native \"{native}\")");
    }
    let detail = error.detail().map(str::to_string);
    let trace = vm.trace();
    state.calls.fault = Some(Fault {
        text: text.clone(),
        trace: trace.clone(),
    });
    if let Some(filter) = options.error_filter {
        let message = detail.as_deref().unwrap_or("");
        let mark = vm.heap_mark();
        if let Ok(addr) = vm.allot_string(message) {
            let args = [number, i32::from(debug), addr];
            let ret = run(state, vm, filter, &args);
            vm.release_heap(mark);
            if ret.is_some_and(|r| r != PLUGIN_CONTINUE) {
                state.calls.fault = None;
                return;
            }
        }
    }
    state.calls.fault = None;
    if let Some(d) = detail {
        state.log_error(&d);
    }
    let (name, version) = (
        &state.plugin_metas[who].file_name,
        &state.plugin_metas[who].version,
    );
    let (name, version) = (name.clone(), version.clone());
    if !debug {
        let native = if matches!(number, 10 | 19) {
            format!(" (native \"{native}\")")
        } else {
            String::new()
        };
        let line = if number == 1 {
            format!("[AMXX] Run time error 1 (plugin \"{name}\") - forced exit")
        } else {
            format!(
                "[AMXX] Run time error {number} (plugin \"{name}\"){native} - debug not enabled!"
            )
        };
        state.log_error(&line);
        if number != 1 {
            state.log_error(
                "[AMXX] To enable debug mode, add \"debug\" after the plugin name in plugins.ini (without quotes).",
            );
        }
        return;
    }
    state.log_error(&format!(
        "[AMXX] Displaying debug trace (plugin \"{name}\", version \"{version}\")"
    ));
    state.log_error(&format!("[AMXX] {text}"));
    for (i, t) in trace.iter().enumerate() {
        let file = t.file.rsplit(['/', '\\']).next().unwrap_or("");
        state.log_error(&format!(
            "[AMXX]    [{i}] {file}::{} (line {})",
            t.function, t.line
        ));
    }
}

/// A library or class the plugin cannot do without (`#pragma reqlib`, `reqclass`).
pub(crate) fn missing_library(state: &AmxxHostState, tag: &str) -> Option<(String, bool)> {
    let library = tag.strip_prefix("?rl_").map(|l| (l, false));
    let (name, class) = library.or_else(|| tag.strip_prefix("?rc_").map(|c| (c, true)))?;
    (!state.has_library(name, Some(class))).then(|| (name.to_string(), class))
}

fn fail<T>(text: impl Into<String>) -> Result<T, AmxError> {
    Err(AmxError::Native(text.into()))
}

fn put(vm: &mut PawnVm, p: i32, out: usize, s: &str) -> Res {
    let addr = vm.param(p, out)?;
    let max = vm.param(p, out + 1)?.max(0) as usize;
    Ok(vm.set_bytes(addr, s.as_bytes(), max)? as i32)
}

// --- natives of a plugin: arguments ---

/// The frame of the native that runs, when it was registered with the given style.
fn frame(s: &AmxxHostState, direct: bool) -> Result<&NativeFrame, AmxError> {
    match s.calls.frames.last() {
        None => fail("Not currently in a dynamic native"),
        Some(f) if f.direct != direct => fail("Wrong style of dynamic native"),
        Some(f) => Ok(f),
    }
}

/// The caller's plugin index and the value of its argument `n`; `None` for a call over the bus.
fn caller_arg(
    s: &AmxxHostState,
    peers: &mut [AmxxPlugin],
    vm: &mut PawnVm,
    n: i32,
) -> Result<Option<(usize, i32)>, AmxError> {
    let f = frame(s, false)?;
    let Some(caller) = f.caller else {
        return Ok(None);
    };
    let params = f.params;
    let vm = machine(s, peers, vm, caller);
    if n < 1 || n as usize > vm.param_count(params)? {
        return fail(format!("Invalid parameter number: {n}"));
    }
    Ok(Some((caller, vm.param(params, n as usize)?)))
}

/// The machine of a plugin: `vm` when it is the one that runs now.
fn machine<'v>(
    s: &AmxxHostState,
    peers: &'v mut [AmxxPlugin],
    vm: &'v mut PawnVm,
    i: usize,
) -> &'v mut PawnVm {
    if s.calls.running.last() == Some(&i) {
        vm
    } else {
        &mut peers[i].vm
    }
}

fn get_param(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let n = vm.param(p, 1)?;
    Ok(match caller_arg(s, peers, vm, n)? {
        Some((_, v)) => v,
        None => s.read_rpc_param(n),
    })
}

fn get_byref(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let n = vm.param(p, 1)?;
    match caller_arg(s, peers, vm, n)? {
        Some((c, addr)) => machine(s, peers, vm, c).read_cell(addr),
        None => Ok(s.read_rpc_param(n)),
    }
}

fn set_byref(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let n = vm.param(p, 1)?;
    if let Some((c, addr)) = caller_arg(s, peers, vm, n)? {
        let v = vm.param(p, 2)?;
        machine(s, peers, vm, c).write_cell(addr, v)?;
    }
    Ok(1)
}

fn get_array(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let len = vm.param(p, 3)?.max(0) as usize;
    let n = vm.param(p, 1)?;
    if let Some((c, addr)) = caller_arg(s, peers, vm, n)? {
        let cells = read_cells(machine(s, peers, vm, c), addr, len)?;
        let out = vm.param(p, 2)?;
        write_cells(vm, out, &cells)?;
    }
    Ok(1)
}

fn set_array(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let len = vm.param(p, 3)?.max(0) as usize;
    let n = vm.param(p, 1)?;
    if let Some((c, addr)) = caller_arg(s, peers, vm, n)? {
        let cells = read_cells(vm, vm.param(p, 2)?, len)?;
        write_cells(machine(s, peers, vm, c), addr, &cells)?;
    }
    Ok(1)
}

/// `vdformat(buffer[], len, fmt_arg, vararg, ...)`: formats the arguments of the caller by a text
/// the caller gave too, or by the fifth parameter.
fn vdformat(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let f = frame(s, false)?;
    let (Some(caller), params) = (f.caller, f.params) else {
        return fail("The arguments of this call cannot be formatted");
    };
    let (max, template, first) = (vm.param(p, 2)?, vm.param(p, 3)?, vm.param(p, 4)?);
    let own = match template {
        0 if vm.param_count(p)? != 5 => {
            return fail("Expected fmtarg as fifth parameter, found none");
        }
        0 => Some(vm.param_bytes(p, 5)?),
        _ => None,
    };
    let theirs = machine(s, peers, vm, caller);
    let first = check_vararg(theirs, params, first)?;
    let template = match (own, usize::try_from(template)) {
        (Some(own), _) => own,
        (None, Ok(at)) if at <= theirs.param_count(params)? => theirs.param_bytes(params, at)?,
        _ => return fail(format!("Invalid fmtarg parameter passed: {template}")),
    };
    let text = s.format_template(theirs, &template, params, first, None)?;
    let out = vm.param(p, 1)?;
    Ok(vm.set_bytes(out, &text, max.max(0) as usize)? as i32)
}

/// Longest array `param_convert` can make visible to a native of style 1, in cells.
const MAX_CONVERT: usize = 4096;

fn param_convert(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let n = vm.param(p, 1)?;
    let Some(caller) = frame(s, true)?.caller else {
        return Ok(0);
    };
    let own = vm.caller_params();
    if n < 1 || n as usize > vm.param_count(own)? {
        return fail(format!("Invalid parameter number: {n}"));
    }
    let there = vm.param(own, n as usize)?;
    let mut cells = Vec::new();
    let max = MAX_CONVERT.min(vm.free_bytes().max(0) as usize / 8);
    while cells.len() < max
        && let Ok(v) =
            machine(s, peers, vm, caller).read_cell(there.wrapping_add(cells.len() as i32 * 4))
    {
        cells.push(v);
    }
    let here = vm.allot_array(&cells)?;
    vm.write_cell(own + n * 4, here)?;
    if let Some(f) = s.calls.frames.last_mut() {
        f.copies.push((here, there, cells.len()));
    }
    Ok(1)
}

pub(crate) const PEER_NATIVES: &[(&str, PeerFn)] = &[
    ("get_param", get_param),
    ("vdformat", vdformat),
    ("get_param_f", |s, peers, vm, p| {
        let n = vm.param(p, 1)?;
        Ok(match caller_arg(s, peers, vm, n)? {
            Some((_, v)) => v,
            None => s.read_rpc_param_f(n),
        })
    }),
    ("get_param_byref", get_byref),
    ("get_float_byref", get_byref),
    ("set_param_byref", set_byref),
    ("set_float_byref", set_byref),
    ("get_string", |s, peers, vm, p| {
        let n = vm.param(p, 1)?;
        let text = match caller_arg(s, peers, vm, n)? {
            Some((c, addr)) => machine(s, peers, vm, c).get_bytes(addr)?,
            None => s.read_rpc_string(n).into_bytes(),
        };
        let addr = vm.param(p, 2)?;
        let max = vm.param(p, 3)?.max(0) as usize;
        Ok(vm.set_bytes(addr, &text, max)? as i32)
    }),
    ("set_string", |s, peers, vm, p| {
        let n = vm.param(p, 1)?;
        let text = vm.param_bytes(p, 2)?;
        let max = vm.param(p, 3)?.max(0) as usize;
        match caller_arg(s, peers, vm, n)? {
            Some((c, addr)) => Ok(machine(s, peers, vm, c).set_bytes(addr, &text, max)? as i32),
            None => Ok(s.write_rpc_string(n, &String::from_utf8_lossy(&text), max)),
        }
    }),
    ("get_array", get_array),
    ("get_array_f", get_array),
    ("set_array", set_array),
    ("set_array_f", set_array),
    ("param_convert", param_convert),
    ("get_plugin", |s, peers, vm, p| {
        let i = match vm.param(p, 1)? {
            -1 => s.calls.running.last().copied().unwrap_or(0),
            i => match usize::try_from(i) {
                Ok(i) if i < peers.len() => i,
                _ => return Ok(-1),
            },
        };
        let m = s.plugin_metas[i].clone();
        let status = peers[i].status_word();
        let fields = [
            &m.file_name,
            &m.title,
            &m.version,
            &m.author,
            status,
            &m.url,
            &m.description,
        ];
        for (k, text) in fields.into_iter().enumerate() {
            let out = 2 + k * 2;
            if vm.param_count(p)? > out && vm.param(p, out + 1)? > 0 {
                put(vm, p, out, text)?;
            }
        }
        Ok(i as i32)
    }),
    ("get_pluginsnum", |_, peers, _, _| Ok(peers.len() as i32)),
    ("is_plugin_loaded", |s, _, vm, p| {
        let name = vm.param_string(p, 1)?;
        let by_file = vm.param_or(p, 2, 0)? != 0;
        let i = s.plugin_metas.iter().position(|m| {
            if by_file {
                m.file_name == name
            } else {
                m.title.eq_ignore_ascii_case(&name)
            }
        });
        Ok(i.map_or(-1, |i| i as i32))
    }),
    ("find_plugin_byfile", |s, _, vm, p| {
        let name = vm.param_string(p, 1)?;
        let any_case = vm.param_or(p, 2, 1)? != 0;
        let i = s.plugin_metas.iter().position(|m| {
            m.file_name == name || any_case && m.file_name.eq_ignore_ascii_case(&name)
        });
        Ok(i.map_or(-1, |i| i as i32))
    }),
    ("plugin_flags", |s, peers, vm, p| {
        let i = match vm.param_or(p, 2, -1)? {
            -1 => s.calls.running.last().copied().unwrap_or(0),
            i => i.max(0) as usize,
        };
        // AMX_FLAG_NTVREG and AMX_FLAG_RELOC: set on every plugin that runs.
        const STATE: i32 = 0x1000 | 0x8000;
        let Some(plugin) = peers.get(i) else {
            return Ok(0);
        };
        let header = if s.calls.running.last() == Some(&i) {
            vm.header_flags()
        } else {
            plugin.vm.header_flags()
        };
        Ok(if vm.param_or(p, 1, 0)? != 0 {
            header
        } else {
            header | STATE
        })
    }),
    ("get_func_id", |s, peers, vm, p| {
        let func = vm.param_string(p, 1)?;
        let own = s.calls.running.last().copied();
        let found = match vm.param_or(p, 2, -1)? {
            -1 => vm.find_public(&func),
            i if usize::try_from(i).ok() == own => vm.find_public(&func),
            i => usize::try_from(i)
                .ok()
                .and_then(|i| peers.get(i))
                .and_then(|p| p.vm.find_public(&func)),
        };
        Ok(found.map_or(-1, |i| i as i32))
    }),
    ("get_xvar_id", |s, peers, vm, p| {
        Ok(find_xvar(s, peers, vm, p)?.unwrap_or(-1))
    }),
    ("xvar_exists", |s, peers, vm, p| {
        Ok(i32::from(find_xvar(s, peers, vm, p)?.is_some()))
    }),
    ("get_xvar_num", get_xvar),
    ("get_xvar_float", get_xvar),
    ("set_xvar_num", set_xvar),
    ("set_xvar_float", set_xvar),
    ("set_error_filter", |s, peers, vm, p| {
        let f = own_public(vm, p)?;
        own_plugin(s, peers).options.error_filter = Some(f);
        Ok(1)
    }),
    ("set_native_filter", |s, peers, vm, p| {
        let f = own_public(vm, p)?;
        own_plugin(s, peers).options.native_filter = Some(f);
        Ok(1)
    }),
    ("set_module_filter", |s, peers, vm, p| {
        let f = own_public(vm, p)?;
        own_plugin(s, peers).options.module_filter = Some(f);
        Ok(1)
    }),
    ("set_fail_state", |s, peers, vm, p| {
        let why = s.format_str(vm, p, 1, 2, None)?;
        let plugin = own_plugin(s, peers);
        plugin.status = PluginStatus::Failed(why.clone());
        let name = plugin.name.clone();
        s.log_error(&format!(
            "[AMXX] Plugin (\"{name}\") is setting itself as failed."
        ));
        s.log_error(&format!("[AMXX] Plugin says: {why}"));
        Err(AmxError::Exit(0))
    }),
];

fn own_plugin<'p>(s: &AmxxHostState, peers: &'p mut [AmxxPlugin]) -> &'p mut AmxxPlugin {
    &mut peers[s.calls.running.last().copied().unwrap_or(0)]
}

fn own_public(vm: &PawnVm, p: i32) -> Result<usize, AmxError> {
    let func = vm.param_string(p, 1)?;
    match vm.find_public(&func) {
        Some(f) => Ok(f),
        None => fail(format!("Function not found: {func}")),
    }
}

/// `pause` and `unpause`: the plugin hears of it while it runs.
fn set_paused(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    p: i32,
    to: PluginStatus,
) -> Res {
    let flags = vm.param_string(p, 1)?;
    if flags.contains(['b', 'e']) {
        return fail("This usage of the native pause() has been deprecated!");
    }
    let idx = if flags.contains('c') {
        let file = vm.param_string(p, 2)?;
        let mut metas = d.state.plugin_metas.iter();
        match metas.position(|m| m.file_name.eq_ignore_ascii_case(&file)) {
            Some(i) => i,
            None => return Ok(0),
        }
    } else {
        d.plugin_idx
    };
    match (&d.peers[idx].status, &to) {
        (PluginStatus::Running, PluginStatus::Paused | PluginStatus::Stopped) => {
            d.call_public(vm, idx, "plugin_pause", &mut []);
            d.peers[idx].status = to;
        }
        (PluginStatus::Paused, PluginStatus::Running) => {
            d.peers[idx].status = to;
            d.call_public(vm, idx, "plugin_unpause", &mut []);
        }
        (PluginStatus::Paused, PluginStatus::Stopped) => d.peers[idx].status = to,
        _ => return Ok(0),
    }
    Ok(1)
}

/// Number of an `xvar`: plugin and public variable in one cell.
const XVAR_SHIFT: i32 = 16;

fn find_xvar(
    s: &AmxxHostState,
    peers: &[AmxxPlugin],
    vm: &PawnVm,
    p: i32,
) -> Result<Option<i32>, AmxError> {
    let name = vm.param_string(p, 1)?;
    let own = s.calls.running.last().copied();
    Ok(peers.iter().enumerate().find_map(|(i, plugin)| {
        let m = if own == Some(i) { vm } else { &plugin.vm };
        let v = m.pubvars().iter().position(|v| v.name == name)?;
        Some(((i as i32) << XVAR_SHIFT) | v as i32)
    }))
}

/// Plugin and address of an `xvar`.
fn xvar(
    s: &AmxxHostState,
    peers: &[AmxxPlugin],
    vm: &PawnVm,
    id: i32,
) -> Result<(Option<usize>, i32), AmxError> {
    let i = usize::try_from(id >> XVAR_SHIFT).unwrap_or(usize::MAX);
    let own = s.calls.running.last() == Some(&i);
    let m = if own {
        Some(vm)
    } else {
        peers.get(i).map(|p| &p.vm)
    };
    match m.and_then(|m| m.pubvars().get((id & 0xFFFF) as usize)) {
        Some(v) => Ok(((!own).then_some(i), v.address as i32)),
        None => fail("Invalid xvar id"),
    }
}

fn get_xvar(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    match xvar(s, peers, vm, vm.param(p, 1)?)? {
        (Some(i), a) => peers[i].vm.read_cell(a),
        (None, a) => vm.read_cell(a),
    }
}

fn set_xvar(s: &mut AmxxHostState, peers: &mut [AmxxPlugin], vm: &mut PawnVm, p: i32) -> Res {
    let v = vm.param_or(p, 2, 0)?;
    match xvar(s, peers, vm, vm.param(p, 1)?)? {
        (Some(i), a) => peers[i].vm.write_cell(a, v)?,
        (None, a) => vm.write_cell(a, v)?,
    }
    Ok(1)
}

// --- forwards and callfunc ---

fn new_forward(s: &mut AmxxHostState, f: Forward) -> i32 {
    let list = &mut s.calls.forwards;
    let i = list.iter().position(Option::is_none).unwrap_or(list.len());
    if i == list.len() {
        list.push(None);
    }
    list[i] = Some(f);
    // Plugins check for "> 0".
    i as i32 + 1
}

fn param_types(vm: &PawnVm, p: i32, from: usize) -> Result<Vec<i32>, AmxError> {
    // The types are `any:...`, so they come by reference.
    (from..=vm.param_count(p)?)
        .map(|i| vm.read_cell(vm.param(p, i)?))
        .collect()
}

fn execute_forward(d: &mut AmxxNativeDispatch<'_, '_>, vm: &mut PawnVm, p: i32) -> Res {
    let id = vm.param(p, 1)?;
    let slot = usize::try_from(id - 1).ok();
    let Some(f) = slot
        .and_then(|i| d.state.calls.forwards.get(i))
        .cloned()
        .flatten()
    else {
        return fail(format!("Invalid forward {id}"));
    };
    let given = vm.param_count(p)?.saturating_sub(2);
    if given != f.params.len() {
        return fail(format!(
            "Expected {} parameters, got {given}",
            f.params.len()
        ));
    }
    let mut args = Vec::with_capacity(given);
    let mut bus = Vec::with_capacity(given);
    for (i, &kind) in f.params.iter().enumerate() {
        let addr = vm.param(p, i + 3)?;
        let (arg, value) = match kind {
            FP_STRING => {
                let s = vm.get_bytes(addr)?;
                let text = String::from_utf8_lossy(&s).into_owned();
                (Arg::text(&s, None), RpcValue::Str(text))
            }
            FP_ARRAY => {
                let handle = vm.read_cell(addr)?;
                let prepared = usize::try_from(handle - 1)
                    .ok()
                    .and_then(|i| d.state.calls.prepared.get(i));
                let Some(&(from, n, back)) = prepared else {
                    return fail(format!("Invalid prepared array {handle}"));
                };
                let cells = read_cells(vm, from, n)?;
                (
                    Arg::Cells(cells, back.then_some(from)),
                    RpcValue::Int(handle),
                )
            }
            FP_VAL_BYREF => {
                let v = vm.read_cell(addr)?;
                (Arg::Cells(vec![v], Some(addr)), RpcValue::Int(v))
            }
            FP_FLOAT => {
                let v = vm.read_cell(addr)?;
                (Arg::Cell(v), RpcValue::Float(f32::from_bits(v as u32)))
            }
            FP_CELL => {
                let v = vm.read_cell(addr)?;
                (Arg::Cell(v), RpcValue::Int(v))
            }
            other => return fail(format!("Invalid parameter type {other}")),
        };
        args.push(arg);
        bus.push(value);
    }
    d.state.calls.prepared.clear();
    let mut result = PLUGIN_CONTINUE;
    let targets = match f.only {
        Some(i) => i..i + 1,
        None => 0..d.peers.len(),
    };
    for i in targets {
        let Some(ret) = d.call_public(vm, i, &f.name, &mut args) else {
            continue;
        };
        if f.only.is_some() {
            result = ret;
            break;
        }
        match f.exec {
            ET_STOP if ret > 0 => {
                result = ret;
                break;
            }
            ET_STOP2 | ET_CONTINUE => {
                result = result.max(ret);
                if f.exec == ET_STOP2 && ret == PLUGIN_HANDLED {
                    result = ret;
                    break;
                }
            }
            _ => {}
        }
    }
    if f.only.is_none() {
        // Plugins of the other runtimes listen on the shared bus.
        d.state
            .services
            .lock()
            .rpc
            .record_event(f.name.clone(), String::new(), bus.clone());
        if let Some(ext) = d.state.external_rpc.clone() {
            ext.emit_external_event(&f.name, &bus);
        }
    }
    if vm.param_count(p)? >= 2 {
        let out = vm.param(p, 2)?;
        vm.write_cell(out, result)?;
    }
    Ok(1)
}

fn begin_call(s: &mut AmxxHostState, plugin: usize, func: usize) -> Res {
    s.calls.callfunc = Some(CallFunc {
        plugin,
        func,
        ..CallFunc::default()
    });
    Ok(1)
}

fn no_call_yet(s: &AmxxHostState) -> Result<(), AmxError> {
    if s.calls.callfunc.is_some() {
        return fail("callfunc_begin called without callfunc_end");
    }
    Ok(())
}

fn push_arg(s: &mut AmxxHostState, addr: Option<i32>, arg: Arg) -> Res {
    let Some(c) = &mut s.calls.callfunc else {
        return fail("callfunc_push_xxx called without callfunc_begin");
    };
    // The same array pushed twice is one array for the function that is called.
    let same = addr.and_then(|a| {
        c.args
            .iter()
            .position(|x| matches!(x, Arg::Cells(_, Some(b)) if *b == a))
    });
    if let Some(i) = same {
        c.same.push(i);
    } else {
        c.args.push(arg);
        c.same.push(c.args.len() - 1);
    }
    Ok(1)
}

fn push_ref(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    let a = vm.param(p, 1)?;
    push_arg(s, Some(a), Arg::Cells(vec![vm.read_cell(a)?], Some(a)))
}

fn push_cell(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    push_arg(s, None, Arg::Cell(vm.param(p, 1)?))
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("ExecuteForward", execute_forward),
    ("pause", |d, vm, p| {
        let stop = vm.param_string(p, 1)?.contains('d');
        let to = if stop {
            PluginStatus::Stopped
        } else {
            PluginStatus::Paused
        };
        set_paused(d, vm, p, to)
    }),
    ("unpause", |d, vm, p| {
        set_paused(d, vm, p, PluginStatus::Running)
    }),
    ("callfunc_begin", |d, vm, p| {
        no_call_yet(d.state)?;
        let func = vm.param_string(p, 1)?;
        let file = vm.param_string(p, 2)?;
        let plugin = if file.is_empty() {
            Some(d.plugin_idx)
        } else {
            d.state
                .plugin_metas
                .iter()
                .position(|m| m.file_name.eq_ignore_ascii_case(&file))
        };
        let Some(plugin) = plugin else {
            return Ok(-1);
        };
        d.swap_vm(vm);
        let found = d.peers[plugin].vm.find_public(&func);
        d.swap_vm(vm);
        match found {
            Some(f) => begin_call(d.state, plugin, f),
            None => Ok(-2),
        }
    }),
    ("callfunc_begin_i", |d, vm, p| {
        no_call_yet(d.state)?;
        let func = vm.param(p, 1)?;
        let plugin = match vm.param_or(p, 2, -1)? {
            i if i < 0 => d.plugin_idx,
            i if (i as usize) < d.peers.len() => i as usize,
            _ => return Ok(-1),
        };
        if func < 0 || !d.peers[plugin].is_running() {
            return Ok(-2);
        }
        begin_call(d.state, plugin, func as usize)
    }),
    ("callfunc_end", |d, vm, p| {
        let _ = p;
        let Some(c) = d.state.calls.callfunc.take() else {
            return fail("callfunc_end called without callfunc_begin");
        };
        d.swap_vm(vm);
        let func = d.peers[c.plugin]
            .vm
            .publics()
            .get(c.func)
            .map(|f| f.name.clone());
        d.swap_vm(vm);
        let Some(func) = func else {
            return Ok(-2);
        };
        let mut args = c.args;
        let same = c.same;
        d.swap_vm(vm);
        let (state, eng, hooks) = (&mut *d.state, &mut *d.eng, &mut *d.hooks);
        let ret = with_args(d.peers, c.plugin, &mut args, |slots, cells| {
            let all: Vec<i32> = same.iter().map(|&i| cells[i]).collect();
            invoke_plugin_in_slots(slots, state, c.plugin, eng, hooks, &func, &all)
        });
        d.swap_vm(vm);
        for a in &args {
            if let Arg::Cells(v, Some(addr)) = a {
                write_cells(vm, *addr, v)?;
            }
        }
        Ok(ret?.ok().flatten().unwrap_or(0))
    }),
];

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("register_native", |s, vm, p| {
        let owner_index = s.calls.running.last().copied().unwrap_or(0);
        let handler = vm.param_string(p, 2)?;
        if vm.find_public(&handler).is_none() {
            return fail(format!("Function \"{handler}\" not found"));
        }
        let entry = RpcExportEntry {
            fn_name: vm.param_string(p, 1)?,
            owner_id: s.running_file().to_string(),
            runtime: PluginRuntimeKind::Amxx,
            owner_index,
            callback_id: vm.param_or(p, 3, 0)?,
            callback_name: handler,
        };
        s.services.lock().rpc.export_fn(entry);
        Ok(1)
    }),
    ("register_library", |s, vm, p| {
        s.calls.libraries.push(vm.param_string(p, 1)?);
        Ok(1)
    }),
    ("LibraryExists", |s, vm, p| {
        let name = vm.param_string(p, 1)?;
        Ok(i32::from(s.has_library(&name, Some(vm.param(p, 2)? == 1))))
    }),
    ("module_exists", |s, vm, p| {
        Ok(i32::from(s.has_library(&vm.param_string(p, 1)?, None)))
    }),
    ("require_module", |_, _, _| Ok(1)),
    ("is_module_loaded", |_, vm, p| {
        let name = vm.param_string(p, 1)?;
        let i = MODULE_TITLES
            .iter()
            .position(|(title, _)| title.eq_ignore_ascii_case(&name));
        Ok(i.map_or(-1, |i| i as i32))
    }),
    ("get_modulesnum", |_, _, _| Ok(MODULE_TITLES.len() as i32)),
    ("get_module", |_, vm, p| {
        const LOADED: i32 = 3;
        let i = vm.param(p, 1)?;
        let Some((title, _)) = usize::try_from(i).ok().and_then(|i| MODULE_TITLES.get(i)) else {
            return Ok(-1);
        };
        put(vm, p, 2, title)?;
        put(vm, p, 4, "ReStrike")?;
        put(vm, p, 6, env!("CARGO_PKG_VERSION"))?;
        let out = vm.param(p, 8)?;
        vm.write_cell(out, LOADED)?;
        Ok(i)
    }),
    ("CreateMultiForward", |s, vm, p| {
        let f = Forward {
            name: vm.param_string(p, 1)?,
            only: None,
            exec: vm.param(p, 2)?,
            params: param_types(vm, p, 3)?,
        };
        Ok(new_forward(s, f))
    }),
    ("CreateOneForward", |s, vm, p| {
        let id = vm.param(p, 1)?;
        let only = usize::try_from(id)
            .ok()
            .filter(|&i| i < s.plugin_metas.len());
        if only.is_none() {
            return fail(format!("Invalid plugin id {id}"));
        }
        let f = Forward {
            name: vm.param_string(p, 2)?,
            only,
            exec: 0,
            params: param_types(vm, p, 3)?,
        };
        Ok(new_forward(s, f))
    }),
    ("DestroyForward", |s, vm, p| {
        let i = usize::try_from(vm.param(p, 1)? - 1).ok();
        if let Some(slot) = i.and_then(|i| s.calls.forwards.get_mut(i)) {
            *slot = None;
        }
        Ok(1)
    }),
    ("PrepareArray", |s, vm, p| {
        let item = (
            vm.param(p, 1)?,
            vm.param(p, 2)?.max(0) as usize,
            vm.param_or(p, 3, 0)? != 0,
        );
        s.calls.prepared.push(item);
        Ok(s.calls.prepared.len() as i32)
    }),
    ("callfunc_push_int", push_cell),
    ("callfunc_push_float", push_cell),
    ("callfunc_push_intrf", push_ref),
    ("callfunc_push_floatrf", push_ref),
    ("callfunc_push_str", |s, vm, p| {
        let a = vm.param(p, 1)?;
        let back = (vm.param_or(p, 2, 1)? != 0).then_some(a);
        push_arg(s, back, Arg::text(&vm.get_bytes(a)?, back))
    }),
    ("callfunc_push_array", |s, vm, p| {
        let a = vm.param(p, 1)?;
        let back = (vm.param_or(p, 3, 1)? != 0).then_some(a);
        let cells = read_cells(vm, a, vm.param(p, 2)?.max(0) as usize)?;
        push_arg(s, back, Arg::Cells(cells, back))
    }),
    ("RequestFrame", |s, vm, p| {
        let func = vm.param_string(p, 1)?;
        let Some(f) = vm.find_public(&func) else {
            return fail(format!("Function \"{func}\" was not found"));
        };
        let me = s.calls.running.last().copied().unwrap_or(0);
        s.calls.next_frame.push((me, f, vm.param_or(p, 2, 0)?));
        Ok(1)
    }),
    ("log_error", |s, vm, p| {
        let error = AmxError::Raised(vm.param(p, 1)?, s.format_str(vm, p, 2, 3, None)?);
        match s.calls.frames.last_mut() {
            Some(f) => {
                f.error = Some(error);
                Ok(1)
            }
            None => fail("Not currently in a dynamic native"),
        }
    }),
    ("abort", |s, vm, p| {
        let text = s.format_str(vm, p, 2, 3, None)?;
        s.log_error(&format!("[{}] {text}", s.running_file()));
        Err(AmxError::Raised(vm.param(p, 1)?, String::new()))
    }),
    ("dbg_trace_begin", |s, _, _| {
        Ok(i32::from(
            s.calls.fault.as_ref().is_some_and(|f| !f.trace.is_empty()),
        ))
    }),
    ("dbg_trace_next", |s, vm, p| {
        let next = vm.param(p, 1)? + 1;
        let n = s.calls.fault.as_ref().map_or(0, |f| f.trace.len() as i32);
        Ok(if next <= n { next } else { 0 })
    }),
    ("dbg_trace_info", |s, vm, p| {
        let i = usize::try_from(vm.param(p, 1)? - 1).ok();
        let Some(t) = i.and_then(|i| s.calls.fault.as_ref()?.trace.get(i)) else {
            return Ok(0);
        };
        let line = vm.param(p, 2)?;
        vm.write_cell(line, t.line)?;
        put(vm, p, 3, &t.function)?;
        put(vm, p, 5, &t.file)?;
        Ok(1)
    }),
    ("dbg_fmt_error", |s, vm, p| match &s.calls.fault {
        Some(f) => {
            put(vm, p, 1, &f.text)?;
            Ok(1)
        }
        None => Ok(0),
    }),
    ("get_var_addr", |_, vm, p| vm.param(p, 1)),
    ("get_addr_val", |_, vm, p| vm.read_cell(vm.param(p, 1)?)),
    ("set_addr_val", |_, vm, p| {
        let (a, v) = (vm.param(p, 1)?, vm.param(p, 2)?);
        vm.write_cell(a, v)?;
        Ok(1)
    }),
];
