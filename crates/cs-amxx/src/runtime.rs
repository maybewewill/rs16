//! AMX Mod X plugin runtime, task scheduler, forward/Ham/CSX/menu dispatcher, shared platform
//! services integration, and [`AmxxGame`] `GameDll` decorator.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cs_engine::{
    EdictId, EngineApi, FullPackCtx, GameDll, MsgDest, UserMsgIntercept, UserMsgInterceptor,
};
use cs_mod_api::RpcValue;
use cs_mod_api::services::SharedPlatformServices;
use cs_proto48::delta::{
    DeltaMarks, GoldSrcClientData, GoldSrcEntityState, GoldSrcUserCmd, GoldSrcWeaponData,
};
use cs_proto48::usermsg::{CsUserMsg, UserMsgRegistry};
use glam::Vec3;
use tracing::warn;

use crate::amxxfile::ParsedAmx;
use crate::events::{Receiver, callbacks};
use crate::fakemeta::{FMRES_SUPERCEDE, fm_forward};
use crate::messages::{
    ActiveEventCtx, ActiveMessageCtx, AmxxMsgArg, BLOCK_ONCE, BLOCK_SET, MSG_ALL, MSG_ONE,
    MSG_ONE_UNRELIABLE, PendingAmxxEvent, cs_usermsg_to_args, is_own_message, message_number,
    msg_dest_to_amxx, raw_usermsg_to_args,
};
use crate::natives::{
    AmxxCsHooks, AmxxExternalRpc, AmxxHostState, AmxxNativeDispatch, HAM_IGNORED, HAM_SUPERCEDE,
    HamFunction, HamReturn, PLUGIN_CONTINUE, PLUGIN_HANDLED, PluginMeta, PureRpcDispatch,
};
use crate::plugins::{Arg, NativeFrame, Options, report_fault};
use crate::vm::{AmxError, ExecEntry, PawnVm};

/// Rolling per-plugin execution profiler (128-sample ring buffer for avg/p99 microseconds).
#[derive(Debug, Clone)]
pub struct AmxxPluginProfiler {
    samples_us: [u64; 128],
    sample_len: usize,
    sample_cursor: usize,
    max_us: u64,
    total_steps: u64,
    hook_calls: u64,
    fault_count: u64,
}

impl Default for AmxxPluginProfiler {
    fn default() -> Self {
        Self {
            samples_us: [0; 128],
            sample_len: 0,
            sample_cursor: 0,
            max_us: 0,
            total_steps: 0,
            hook_calls: 0,
            fault_count: 0,
        }
    }
}

impl AmxxPluginProfiler {
    pub fn record_call(&mut self, duration_us: u64, steps: u64) {
        self.samples_us[self.sample_cursor] = duration_us;
        self.sample_cursor = (self.sample_cursor + 1) % self.samples_us.len();
        if self.sample_len < self.samples_us.len() {
            self.sample_len += 1;
        }
        if duration_us > self.max_us {
            self.max_us = duration_us;
        }
        self.total_steps = self.total_steps.saturating_add(steps);
        self.hook_calls = self.hook_calls.saturating_add(1);
    }

    pub fn record_fault(&mut self) {
        self.fault_count = self.fault_count.saturating_add(1);
    }

    pub fn avg_us(&self) -> f64 {
        if self.sample_len == 0 {
            return 0.0;
        }
        let sum: u64 = self.samples_us[..self.sample_len].iter().copied().sum();
        sum as f64 / self.sample_len as f64
    }

    pub fn p99_us(&self) -> u64 {
        if self.sample_len == 0 {
            return 0;
        }
        let mut sorted: Vec<u64> = self.samples_us[..self.sample_len].to_vec();
        sorted.sort_unstable();
        let idx = ((self.sample_len * 99).div_ceil(100)).saturating_sub(1);
        sorted[idx.min(sorted.len() - 1)]
    }

    pub fn max_us(&self) -> u64 {
        self.max_us
    }

    pub fn total_steps(&self) -> u64 {
        self.total_steps
    }

    pub fn hook_calls(&self) -> u64 {
        self.hook_calls
    }

    pub fn fault_count(&self) -> u64 {
        self.fault_count
    }
}

/// Live per-plugin ResMon snapshot for `.amxx` plugins.
#[derive(Debug, Clone, PartialEq)]
pub struct AmxxPluginResmon {
    pub index: usize,
    pub name: String,
    pub title: String,
    pub version: String,
    pub status: PluginStatus,
    pub avg_us_per_tick: f64,
    pub p99_us_per_tick: u64,
    pub max_us: u64,
    pub fuel_used: u64,
    pub memory_bytes: usize,
    pub hook_calls: u64,
    pub fault_count: u64,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PerfTimer(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl PerfTimer {
    pub(crate) fn start() -> Self {
        Self(std::time::Instant::now())
    }

    pub(crate) fn elapsed_us(&self) -> u64 {
        self.0.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct PerfTimer;

#[cfg(target_arch = "wasm32")]
impl PerfTimer {
    pub(crate) fn start() -> Self {
        Self
    }

    pub(crate) fn elapsed_us(&self) -> u64 {
        0
    }
}

/// Runtime status of a loaded AMX Mod X plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStatus {
    Running,
    Paused,
    Stopped,
    BadLoad(String),
    /// `set_fail_state`.
    Failed(String),
}

/// One loaded `.amxx` plugin instance with its [`PawnVm`], lifecycle status, and profiler.
#[derive(Debug, Clone)]
pub struct AmxxPlugin {
    pub name: String,
    pub status: PluginStatus,
    pub vm: PawnVm,
    pub profiler: AmxxPluginProfiler,
    pub(crate) options: Options,
    pub(crate) has_server_frame: bool,
    pub(crate) has_client_prethink: bool,
    pub(crate) has_client_postthink: bool,
    pub(crate) has_pfn_think: bool,
    pub(crate) has_pfn_touch: bool,
    pub(crate) has_pfn_spawn: bool,
    /// It comes from `plugins.ini`, which is read again for every map.
    pub(crate) listed: bool,
    /// Libraries it asks for (`#pragma reqlib`), as they stand in the file.
    pub(crate) required: Vec<String>,
}

impl AmxxPlugin {
    /// Parses a `.amxx` container (or raw `.amx` image) and instantiates its [`PawnVm`].
    pub fn from_amxx_bytes(name: impl Into<String>, bytes: &[u8]) -> Result<Self, AmxError> {
        let name = name.into();
        let parsed = ParsedAmx::parse_amxx(bytes)?;
        let vm = PawnVm::from_parsed(&parsed)?;
        let has_server_frame = vm.find_public("server_frame").is_some();
        let has_client_prethink = vm.find_public("client_PreThink").is_some();
        let has_client_postthink = vm.find_public("client_PostThink").is_some();
        let has_pfn_think = vm.find_public("pfn_think").is_some();
        let has_pfn_touch = vm.find_public("pfn_touch").is_some();
        let has_pfn_spawn = vm.find_public("pfn_spawn").is_some();
        Ok(Self {
            name,
            status: PluginStatus::Running,
            vm,
            profiler: AmxxPluginProfiler::default(),
            options: Options::default(),
            has_server_frame,
            has_client_prethink,
            has_client_postthink,
            has_pfn_think,
            has_pfn_touch,
            has_pfn_spawn,
            listed: false,
            required: parsed
                .tags
                .into_iter()
                .map(|t| t.name)
                .filter(|t| t.starts_with("?r"))
                .collect(),
        })
    }

    /// The place of a plugin whose file is not good.
    pub(crate) fn not_loaded(name: impl Into<String>, error: String) -> Self {
        Self {
            name: name.into(),
            status: PluginStatus::BadLoad(error),
            vm: PawnVm::default(),
            profiler: AmxxPluginProfiler::default(),
            options: Options::default(),
            has_server_frame: false,
            has_client_prethink: false,
            has_client_postthink: false,
            has_pfn_think: false,
            has_pfn_touch: false,
            has_pfn_spawn: false,
            listed: false,
            required: Vec::new(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.status == PluginStatus::Running
    }

    /// The word `amxx plugins` and `get_plugin` use.
    pub(crate) fn status_word(&self) -> &'static str {
        match self.status {
            PluginStatus::Running if self.options.debug => "debug",
            PluginStatus::Running => "running",
            PluginStatus::Paused => "paused",
            PluginStatus::Stopped => "stopped",
            PluginStatus::BadLoad(_) => "bad load",
            PluginStatus::Failed(_) => "error",
        }
    }
}

/// How deep plugins may call each other. A call takes far more of the server's own stack than of
/// the plugin's, so the plugin's stack check comes too late.
const MAX_NESTED_CALLS: usize = 16;

/// Runs a public function of `slots[idx]`. Its machine is out of its slot meanwhile; a native
/// that calls other plugins puts it back for that time. A failure is logged here.
fn invoke(
    slots: &mut [AmxxPlugin],
    state: &mut AmxxHostState,
    idx: usize,
    func_name: &str,
    args: &[i32],
    mut exec: impl FnMut(
        &mut [AmxxPlugin],
        &mut AmxxHostState,
        &mut PawnVm,
        ExecEntry,
        &[i32],
    ) -> Result<i32, AmxError>,
) -> Result<Option<i32>, AmxError> {
    let Some(plugin) = slots.get_mut(idx).filter(|p| p.is_running()) else {
        return Ok(None);
    };
    let Some(func) = plugin.vm.find_public(func_name) else {
        return Ok(None);
    };
    let mut vm = std::mem::take(&mut plugin.vm);
    if state.calls.running.len() >= MAX_NESTED_CALLS {
        let options = plugin.options;
        let error = AmxError::StackErr;
        report_fault(state, idx, options, &mut vm, &error, |_, _, _, _| None);
        slots[idx].vm = vm;
        return Err(error);
    }
    state.calls.running.push(idx);
    let timer = PerfTimer::start();
    let result = exec(slots, state, &mut vm, ExecEntry::Public(func), args);
    let us = timer.elapsed_us();
    let profiler = &mut slots[idx].profiler;
    profiler.record_call(us, vm.last_steps());
    if let Err(error) = &result {
        if *error != AmxError::Exit(0) {
            profiler.record_fault();
        }
        let options = slots[idx].options;
        report_fault(state, idx, options, &mut vm, error, |state, vm, f, args| {
            exec(slots, state, vm, ExecEntry::Public(f), args).ok()
        });
    }
    state.calls.running.pop();
    slots[idx].vm = vm;
    result.map(Some)
}

/// Runs a public function with everything natives may need.
pub(crate) fn invoke_plugin_in_slots(
    slots: &mut [AmxxPlugin],
    state: &mut AmxxHostState,
    plugin_idx: usize,
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    func_name: &str,
    args: &[i32],
) -> Result<Option<i32>, AmxError> {
    invoke(
        slots,
        state,
        plugin_idx,
        func_name,
        args,
        |peers, state, vm, entry, args| {
            let mut dispatch = AmxxNativeDispatch {
                plugin_idx,
                state,
                eng: &mut *eng,
                hooks: &mut *hooks,
                peers,
            };
            vm.exec(entry, args, &mut dispatch)
        },
    )
}

/// Runs a public function without the engine ([`PureRpcDispatch`]).
pub(crate) fn invoke_plugin_pure_in_slots(
    slots: &mut [AmxxPlugin],
    state: &mut AmxxHostState,
    plugin_idx: usize,
    func_name: &str,
    args: &[i32],
) -> Result<Option<i32>, AmxError> {
    invoke(
        slots,
        state,
        plugin_idx,
        func_name,
        args,
        |peers, state, vm, entry, args| {
            let mut dispatch = PureRpcDispatch {
                plugin_idx,
                state,
                peers,
            };
            vm.exec(entry, args, &mut dispatch)
        },
    )
}

/// Coordinates all loaded `.amxx` plugins, timers, commands, forwards, Ham hooks, CSX stats,
/// paginated menus, localization, nvault, and cross-plugin RPC.
#[derive(Debug, Default)]
pub struct AmxxRuntime {
    pub plugins: Vec<AmxxPlugin>,
    pub state: AmxxHostState,
    /// The plugins are loaded for the map that runs.
    pub(crate) map_started: bool,
    /// The plugins come from a complete AMX Mod X folder.
    pub(crate) install: bool,
}

impl AmxxRuntime {
    pub fn new() -> Self {
        Self::with_services(SharedPlatformServices::new())
    }

    pub fn with_services(services: SharedPlatformServices) -> Self {
        Self {
            plugins: Vec::new(),
            state: AmxxHostState::with_services(services),
            map_started: false,
            install: false,
        }
    }

    pub fn services(&self) -> SharedPlatformServices {
        self.state.services.clone()
    }

    pub fn set_external_rpc(&mut self, rpc: Arc<dyn AmxxExternalRpc>) {
        self.state.external_rpc = Some(rpc);
    }

    pub fn add_lang_search_dir(&mut self, dir: impl Into<PathBuf>) {
        self.state.lang_search_dirs.push(dir.into());
    }

    /// Loads one `.amxx` plugin from raw file bytes and returns its plugin index.
    pub fn load_plugin(
        &mut self,
        name: impl Into<String>,
        bytes: &[u8],
    ) -> Result<usize, AmxError> {
        let name = name.into();
        let plugin = AmxxPlugin::from_amxx_bytes(name.clone(), bytes)?;
        let idx = self.plugins.len();
        self.plugins.push(plugin);
        self.state.plugin_metas.push(PluginMeta {
            file_name: name,
            ..PluginMeta::default()
        });
        Ok(idx)
    }

    /// Loads a batch of `(name, bytes)` plugins; malformed plugins are logged and skipped.
    pub fn load_plugins(&mut self, plugins: Vec<(String, Vec<u8>)>) {
        for (name, bytes) in plugins {
            if let Err(err) = self.load_plugin(name.clone(), &bytes) {
                warn!(plugin = %name, error = %err, "failed to load AMXX plugin");
            }
        }
    }

    pub fn plugin_count(&self) -> usize {
        self.plugins.len()
    }

    fn matches_plugin_query(&self, idx: usize, query: &str) -> bool {
        let Some(p) = self.plugins.get(idx) else {
            return false;
        };
        if p.name.eq_ignore_ascii_case(query) {
            return true;
        }
        let stem = p
            .name
            .strip_suffix(".amxx")
            .or_else(|| p.name.strip_suffix(".amx"))
            .unwrap_or(&p.name);
        if stem.eq_ignore_ascii_case(query) {
            return true;
        }
        self.state
            .plugin_metas
            .get(idx)
            .is_some_and(|m| !m.title.is_empty() && m.title.eq_ignore_ascii_case(query))
    }

    /// Pauses a running `.amxx` plugin matched by filename, stem, or registered title.
    pub fn pause_plugin(&mut self, query: &str) -> bool {
        let Some(idx) = (0..self.plugins.len()).find(|&i| self.matches_plugin_query(i, query))
        else {
            return false;
        };
        if self.plugins[idx].status == PluginStatus::Running {
            self.plugins[idx].status = PluginStatus::Paused;
            true
        } else {
            false
        }
    }

    /// Resumes a paused `.amxx` plugin matched by filename, stem, or registered title.
    pub fn unpause_plugin(&mut self, query: &str) -> bool {
        let Some(idx) = (0..self.plugins.len()).find(|&i| self.matches_plugin_query(i, query))
        else {
            return false;
        };
        if self.plugins[idx].status == PluginStatus::Paused {
            self.plugins[idx].status = PluginStatus::Running;
            true
        } else {
            false
        }
    }

    /// Returns live per-plugin ResMon metrics for every loaded `.amxx` plugin.
    pub fn plugin_resmon(&self) -> Vec<AmxxPluginResmon> {
        self.plugins
            .iter()
            .enumerate()
            .map(|(index, plugin)| {
                let meta = self.state.plugin_metas.get(index);
                let title = meta
                    .map(|m| m.title.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| plugin.name.clone());
                let version = meta
                    .map(|m| m.version.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "amxx".to_string());
                AmxxPluginResmon {
                    index,
                    name: plugin.name.clone(),
                    title,
                    version,
                    status: plugin.status.clone(),
                    avg_us_per_tick: plugin.profiler.avg_us(),
                    p99_us_per_tick: plugin.profiler.p99_us(),
                    max_us: plugin.profiler.max_us(),
                    fuel_used: plugin.profiler.total_steps(),
                    memory_bytes: plugin.vm.memory_bytes(),
                    hook_calls: plugin.profiler.hook_calls(),
                    fault_count: plugin.profiler.fault_count(),
                }
            })
            .collect()
    }

    /// Executes a public function by name on one specific plugin index.
    pub fn call_public(
        &mut self,
        plugin_idx: usize,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        func_name: &str,
        args: &[i32],
    ) -> Result<Option<i32>, AmxError> {
        if plugin_idx >= self.plugins.len() {
            return Ok(None);
        }
        invoke_plugin_in_slots(
            &mut self.plugins,
            &mut self.state,
            plugin_idx,
            eng,
            hooks,
            func_name,
            args,
        )
    }

    /// Synchronously invokes an AMXX `register_native` handler on `plugin_idx` from an external
    /// polyglot caller (e.g. a `.wasm` or `.py` plugin via `RpcBus`).
    pub fn invoke_registered_native_from_rpc(
        &mut self,
        plugin_idx: usize,
        callback: &str,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        args: &[RpcValue],
    ) -> Option<RpcValue> {
        let original_args = args.to_vec();
        {
            let mut svc = self.state.services.lock();
            svc.rpc.push_call_frame(args.to_vec());
        }
        self.state.calls.frames.push(NativeFrame::from_bus());
        let rc = self
            .call_public(plugin_idx, eng, hooks, callback, &[-1, args.len() as i32])
            .ok()
            .flatten();
        self.state.calls.frames.pop();
        let popped = {
            let mut svc = self.state.services.lock();
            svc.rpc.pop_call_frame()
        };
        let rc = rc?;
        // If the handler mutated a string param via `set_string`, return that string if changed!
        if let Some(frame) = popped {
            for (i, val) in frame.into_iter().enumerate() {
                if let RpcValue::Str(s) = val
                    && original_args.get(i) != Some(&RpcValue::Str(s.clone()))
                {
                    return Some(RpcValue::Str(s));
                }
            }
        }
        Some(RpcValue::Int(rc))
    }

    /// Synchronously invokes an AMXX `register_native` handler without requiring `&mut EngineApi`
    /// (used by `cs-mod-host` when a `.wasm` plugin calls `rpc_call` into an `.amxx` plugin).
    pub fn invoke_registered_native_pure(
        &mut self,
        plugin_idx: usize,
        callback: &str,
        args: &[RpcValue],
    ) -> Option<RpcValue> {
        if plugin_idx >= self.plugins.len() {
            return None;
        }
        let original_args = args.to_vec();
        {
            let mut svc = self.state.services.lock();
            svc.rpc.push_call_frame(args.to_vec());
        }
        self.state.calls.frames.push(NativeFrame::from_bus());
        let rc = invoke_plugin_pure_in_slots(
            &mut self.plugins,
            &mut self.state,
            plugin_idx,
            callback,
            &[-1, args.len() as i32],
        )
        .ok()
        .flatten();
        self.state.calls.frames.pop();
        let popped = {
            let mut svc = self.state.services.lock();
            svc.rpc.pop_call_frame()
        };
        let rc = rc?;
        if let Some(frame) = popped {
            for (i, val) in frame.into_iter().enumerate() {
                if let RpcValue::Str(s) = val
                    && original_args.get(i) != Some(&RpcValue::Str(s.clone()))
                {
                    return Some(RpcValue::Str(s));
                }
            }
        }
        Some(RpcValue::Int(rc))
    }

    /// Delivers a polyglot RPC event (e.g. emitted by a `.wasm` mod via `rpc_emit_event`) to all
    /// running `.amxx` plugins exposing `public <event_name>(...)`.
    pub fn dispatch_rpc_event(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        event_name: &str,
        args: &[RpcValue],
    ) {
        let count = self.plugins.len();
        for idx in 0..count {
            let Some(plugin) = self.plugins.get_mut(idx) else {
                continue;
            };
            if !plugin.is_running() || plugin.vm.find_public(event_name).is_none() {
                continue;
            }
            let heap_mark = plugin.vm.heap_mark();
            let mut pawn_args = Vec::with_capacity(args.len());
            for v in args {
                match v {
                    RpcValue::Int(n) => pawn_args.push(*n),
                    RpcValue::Float(f) => pawn_args.push(f.to_bits() as i32),
                    RpcValue::Str(s) => {
                        if let Ok(addr) = plugin.vm.allot_string(s) {
                            pawn_args.push(addr);
                        } else {
                            pawn_args.push(0);
                        }
                    }
                    RpcValue::Bytes(b) => {
                        let s = String::from_utf8_lossy(b);
                        if let Ok(addr) = plugin.vm.allot_string(&s) {
                            pawn_args.push(addr);
                        } else {
                            pawn_args.push(0);
                        }
                    }
                }
            }
            if let Err(err) = self.call_public(idx, eng, hooks, event_name, &pawn_args) {
                warn!(
                    plugin = %self.plugins[idx].name,
                    event = event_name,
                    error = %err,
                    "AMXX RPC event callback error"
                );
            }
            if let Some(plugin) = self.plugins.get_mut(idx) {
                plugin.vm.release_heap(heap_mark);
            }
        }
    }

    /// Dispatches `Ham_Player_PreThink`, `FM_PlayerPreThink`, and (on Pre) `client_PreThink(id)`.
    /// Returns `HAM_SUPERCEDE` if a Pre hook requested supercede.
    pub fn dispatch_client_pre_think(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        post: bool,
    ) -> i32 {
        let player_id = i32::from(slot) + 1;
        let ham_ret = self.dispatch_ham(
            eng,
            hooks,
            HamFunction::PlayerPreThink,
            "player",
            post,
            &[player_id],
        );
        if !post && ham_ret >= HAM_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        let fm_ret = self.dispatch_fm_forward(
            eng,
            hooks,
            fm_forward::FM_PLAYER_PRE_THINK,
            post,
            &[player_id],
        );
        if !post && fm_ret >= FMRES_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        if !post {
            for idx in 0..self.plugins.len() {
                if self.plugins[idx].is_running()
                    && self.plugins[idx].has_client_prethink
                    && let Ok(Some(ret)) =
                        self.call_public(idx, eng, hooks, "client_PreThink", &[player_id])
                    && ret >= PLUGIN_HANDLED
                {
                    return HAM_SUPERCEDE;
                }
            }
        } else {
            crate::camera::follow(&mut self.state, eng, slot);
        }
        ham_ret
    }

    /// Dispatches `Ham_Player_PostThink`, `FM_PlayerPostThink`, and (on Pre) `client_PostThink(id)`.
    pub fn dispatch_client_post_think(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        post: bool,
    ) -> i32 {
        let player_id = i32::from(slot) + 1;
        let ham_ret = self.dispatch_ham(
            eng,
            hooks,
            HamFunction::PlayerPostThink,
            "player",
            post,
            &[player_id],
        );
        if !post && ham_ret >= HAM_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        let fm_ret = self.dispatch_fm_forward(
            eng,
            hooks,
            fm_forward::FM_PLAYER_POST_THINK,
            post,
            &[player_id],
        );
        if !post && fm_ret >= FMRES_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        if !post {
            for idx in 0..self.plugins.len() {
                if self.plugins[idx].is_running()
                    && self.plugins[idx].has_client_postthink
                    && let Ok(Some(ret)) =
                        self.call_public(idx, eng, hooks, "client_PostThink", &[player_id])
                    && ret >= PLUGIN_HANDLED
                {
                    return HAM_SUPERCEDE;
                }
            }
        }
        ham_ret
    }

    /// Dispatches `engine.inc` `register_think`, `pfn_think`, and `FM_Think`.
    pub fn dispatch_engine_think(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        let ent = i32::from(ent_index);
        let fm = self.dispatch_fm_forward(eng, hooks, fm_forward::FM_THINK, post, &[ent]);
        if !post && fm >= FMRES_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        if !post {
            let matching: Vec<(usize, String)> = self
                .state
                .engine_thinks
                .iter()
                .filter(|h| h.classname == classname)
                .map(|h| (h.plugin_idx, h.callback.clone()))
                .collect();
            for (plugin_idx, callback) in matching {
                if let Ok(Some(ret)) = self.call_public(plugin_idx, eng, hooks, &callback, &[ent])
                    && ret >= PLUGIN_HANDLED
                {
                    return HAM_SUPERCEDE;
                }
            }
            for idx in 0..self.plugins.len() {
                if self.plugins[idx].is_running()
                    && self.plugins[idx].has_pfn_think
                    && let Ok(Some(ret)) = self.call_public(idx, eng, hooks, "pfn_think", &[ent])
                    && ret >= PLUGIN_HANDLED
                {
                    return HAM_SUPERCEDE;
                }
            }
        }
        HAM_IGNORED
    }

    /// Dispatches `engine.inc` `register_touch`, `pfn_touch`, and `FM_Touch`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_engine_touch(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        touched: u16,
        touched_cls: &str,
        toucher: u16,
        toucher_cls: &str,
        post: bool,
    ) -> i32 {
        let args = [i32::from(touched), i32::from(toucher)];
        let fm = self.dispatch_fm_forward(eng, hooks, fm_forward::FM_TOUCH, post, &args);
        if !post && fm >= FMRES_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        if !post {
            let matching: Vec<(usize, String)> = self
                .state
                .engine_touches
                .iter()
                .filter(|h| {
                    (h.touched.is_empty() || h.touched == "*" || h.touched == touched_cls)
                        && (h.toucher.is_empty() || h.toucher == "*" || h.toucher == toucher_cls)
                })
                .map(|h| (h.plugin_idx, h.callback.clone()))
                .collect();
            for (plugin_idx, callback) in matching {
                if let Ok(Some(ret)) = self.call_public(plugin_idx, eng, hooks, &callback, &args)
                    && ret >= PLUGIN_HANDLED
                {
                    return HAM_SUPERCEDE;
                }
            }
            for idx in 0..self.plugins.len() {
                if self.plugins[idx].is_running()
                    && self.plugins[idx].has_pfn_touch
                    && let Ok(Some(ret)) = self.call_public(idx, eng, hooks, "pfn_touch", &args)
                    && ret >= PLUGIN_HANDLED
                {
                    return HAM_SUPERCEDE;
                }
            }
        }
        HAM_IGNORED
    }

    /// Dispatches `pfn_spawn` and `FM_Spawn`.
    pub fn dispatch_pfn_spawn(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        id: EdictId,
        post: bool,
    ) -> i32 {
        let ent = i32::from(id.index);
        if !post && let Some(v) = eng.ent(id) {
            self.state.map_classes.insert(v.classname.clone());
        }
        let fm = self.dispatch_fm_forward(eng, hooks, fm_forward::FM_SPAWN, post, &[ent]);
        if !post && fm >= FMRES_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        if !post {
            for idx in 0..self.plugins.len() {
                if self.plugins[idx].is_running()
                    && self.plugins[idx].has_pfn_spawn
                    && let Ok(Some(ret)) = self.call_public(idx, eng, hooks, "pfn_spawn", &[ent])
                    && ret >= PLUGIN_HANDLED
                {
                    return HAM_SUPERCEDE;
                }
            }
        }
        HAM_IGNORED
    }

    /// `pfn_keyvalue` for the keys of a map entity: a plugin changes a pair or drops it. The key
    /// that names the class is only shown.
    pub fn dispatch_map_keys(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        id: EdictId,
        class: &str,
        keys: &mut Vec<(String, String)>,
    ) {
        const NAME: &str = "pfn_keyvalue";
        let asked = |p: &AmxxPlugin| p.is_running() && p.vm.find_public(NAME).is_some();
        if !self.plugins.iter().any(asked) {
            return;
        }
        for (key, value) in std::mem::take(keys) {
            let names_class = key == "classname";
            self.state.map_key = Some(crate::engine::MapKey {
                class: class.to_string(),
                key: key.clone(),
                value: value.clone(),
            });
            let args = [i32::from(id.index)];
            let dropped = self.dispatch_forward_stop(eng, hooks, NAME, &args) >= PLUGIN_HANDLED;
            let shown = self.state.map_key.take();
            if names_class {
                keys.push((key, value));
            } else if let Some(shown) = shown
                && !dropped
            {
                keys.push((shown.key, shown.value));
            }
        }
    }

    /// `CS_OnBuyAttempt` (`attempt`) and `CS_OnBuy`; `true`: a plugin stops it.
    pub fn on_buy(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        item: i32,
        attempt: bool,
    ) -> bool {
        let name = if attempt {
            "CS_OnBuyAttempt"
        } else {
            "CS_OnBuy"
        };
        let args = [i32::from(slot) + 1, item];
        self.dispatch_forward_stop(eng, hooks, name, &args) >= PLUGIN_HANDLED
    }

    /// Calls `func_name` across all running plugins (`ET_IGNORE`: runs all plugins).
    pub fn dispatch_forward_all(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        func_name: &str,
        args: &[i32],
    ) -> i32 {
        let mut highest = PLUGIN_CONTINUE;
        for idx in 0..self.plugins.len() {
            match self.call_public(idx, eng, hooks, func_name, args) {
                Ok(Some(ret)) => highest = highest.max(ret),
                Ok(None) => {}
                Err(err) => {
                    warn!(
                        plugin = %self.plugins[idx].name,
                        func = func_name,
                        error = %err,
                        "AMXX forward error"
                    );
                }
            }
        }
        highest
    }

    /// Calls `func_name` across running plugins, stopping if any returns `>= PLUGIN_HANDLED`.
    pub fn dispatch_forward_stop(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        func_name: &str,
        args: &[i32],
    ) -> i32 {
        let mut result = PLUGIN_CONTINUE;
        for idx in 0..self.plugins.len() {
            match self.call_public(idx, eng, hooks, func_name, args) {
                Ok(Some(ret)) if ret >= PLUGIN_HANDLED => {
                    return ret;
                }
                Ok(Some(ret)) => result = result.max(ret),
                Ok(None) => {}
                Err(err) => {
                    warn!(
                        plugin = %self.plugins[idx].name,
                        func = func_name,
                        error = %err,
                        "AMXX forward error"
                    );
                }
            }
        }
        result
    }

    // --- CSX Forwards (`csx.inc`) ---

    /// Dispatches `client_damage(attacker, victim, damage, wpnindex, hitplace, TA)` and updates
    /// shared `"csx"` leaderboard stats.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_client_damage(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        attacker_slot: Option<u8>,
        victim_slot: u8,
        damage: i32,
        weapon: i32,
        hitplace: i32,
        team_attack: bool,
    ) {
        self.state
            .record_csx_damage(eng, attacker_slot, damage, hitplace);
        let attacker = attacker_slot.map_or(0, |s| i32::from(s) + 1);
        self.state.map_stats.damage(
            attacker as usize,
            usize::from(victim_slot) + 1,
            weapon,
            damage,
            hitplace,
        );
        if let Some(slot_entry) = self.state.last_attackers.get_mut(usize::from(victim_slot)) {
            *slot_entry = (attacker, weapon, hitplace);
        }
        let victim = i32::from(victim_slot) + 1;
        let args = [
            attacker,
            victim,
            damage,
            weapon,
            hitplace,
            i32::from(team_attack),
        ];
        self.dispatch_forward_all(eng, hooks, "client_damage", &args);
    }

    /// Dispatches `client_death(killer, victim, wpnindex, hitplace, TK)` and updates shared `"csx"`
    /// leaderboard stats.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_client_death(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        killer_slot: Option<u8>,
        victim_slot: u8,
        weapon: i32,
        hitplace: i32,
        team_kill: bool,
    ) {
        self.state
            .record_csx_death(eng, killer_slot, victim_slot, hitplace, team_kill);
        let killer = killer_slot.map_or(0, |s| i32::from(s) + 1);
        let victim = i32::from(victim_slot) + 1;
        self.state.map_stats.death(
            killer as usize,
            victim as usize,
            weapon,
            hitplace,
            team_kill,
        );
        let args = [killer, victim, weapon, hitplace, i32::from(team_kill)];
        self.dispatch_forward_all(eng, hooks, "client_death", &args);
    }

    pub fn dispatch_bomb_planting(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        planter: u8,
    ) {
        self.dispatch_forward_all(eng, hooks, "bomb_planting", &[i32::from(planter) + 1]);
    }

    pub fn dispatch_bomb_planted(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        planter: u8,
    ) {
        self.dispatch_forward_all(eng, hooks, "bomb_planted", &[i32::from(planter) + 1]);
    }

    pub fn dispatch_bomb_explode(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        planter: Option<u8>,
        defuser: Option<u8>,
    ) {
        let p = planter.map_or(0, |s| i32::from(s) + 1);
        let d = defuser.map_or(0, |s| i32::from(s) + 1);
        self.dispatch_forward_all(eng, hooks, "bomb_explode", &[p, d]);
    }

    pub fn dispatch_bomb_defusing(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        defuser: u8,
    ) {
        self.dispatch_forward_all(eng, hooks, "bomb_defusing", &[i32::from(defuser) + 1]);
    }

    pub fn dispatch_bomb_defused(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        defuser: u8,
    ) {
        self.dispatch_forward_all(eng, hooks, "bomb_defused", &[i32::from(defuser) + 1]);
    }

    pub fn dispatch_grenade_throw(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        grenade_ent: u16,
        weapon_id: u8,
    ) {
        self.dispatch_forward_all(
            eng,
            hooks,
            "grenade_throw",
            &[
                i32::from(slot) + 1,
                i32::from(grenade_ent),
                i32::from(weapon_id),
            ],
        );
    }

    // --- Hamsandwich Forwards ---

    /// Dispatches registered `Ham_Spawn` pre/post hooks for `classname`.
    pub fn dispatch_ham_spawn(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        edict_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        if post && classname == "player" {
            self.state
                .map_stats
                .spawned(usize::from(edict_index), eng.time());
        }
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::Spawn,
            classname,
            post,
            &[i32::from(edict_index)],
        )
    }

    /// Dispatches registered `Ham_Killed` pre/post hooks for `classname`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_ham_killed(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        victim: u16,
        classname: &str,
        attacker: u16,
        should_gib: i32,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::Killed,
            classname,
            post,
            &[i32::from(victim), i32::from(attacker), should_gib],
        )
    }

    /// Dispatches registered `Ham_TakeDamage` pre/post hooks for `classname`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_ham_take_damage(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        victim: u16,
        classname: &str,
        inflictor: u16,
        attacker: u16,
        damage: f32,
        damage_bits: i32,
        post: bool,
    ) -> i32 {
        self.dispatch_ham_take_damage_mut(
            eng,
            hooks,
            victim,
            classname,
            inflictor,
            attacker,
            damage,
            damage_bits,
            post,
        )
        .0
    }

    /// Dispatches `Ham_TakeDamage` and returns `(ham_result, overridden_damage, overridden_bits)`
    /// populated by `SetHamParamFloat(4, ...)` / `SetHamParamInteger(5, ...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_ham_take_damage_mut(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        victim: u16,
        classname: &str,
        inflictor: u16,
        attacker: u16,
        damage: f32,
        damage_bits: i32,
        post: bool,
    ) -> (i32, Option<f32>, Option<i32>) {
        self.state.ham_param_overrides.clear();
        let ret = self.dispatch_ham(
            eng,
            hooks,
            HamFunction::TakeDamage,
            classname,
            post,
            &[
                i32::from(victim),
                i32::from(inflictor),
                i32::from(attacker),
                damage.to_bits() as i32,
                damage_bits,
            ],
        );
        let overrides = std::mem::take(&mut self.state.ham_param_overrides);
        let new_dmg = overrides.get(&4).map(|&bits| f32::from_bits(bits as u32));
        let new_bits = overrides.get(&5).copied();
        (ret, new_dmg, new_bits)
    }

    pub fn dispatch_ham_touch(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        toucher: u16,
        classname: &str,
        other: u16,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::Touch,
            classname,
            post,
            &[i32::from(toucher), i32::from(other)],
        )
    }

    pub fn dispatch_ham_item_deploy(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::ItemDeploy,
            classname,
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_weapon_primary_attack(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::WeaponPrimaryAttack,
            classname,
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_player_jump(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::PlayerJump,
            "player",
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_player_duck(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::PlayerDuck,
            "player",
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_think(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::Think,
            classname,
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_blocked(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        pusher: u16,
        classname: &str,
        other: u16,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::Blocked,
            classname,
            post,
            &[i32::from(pusher), i32::from(other)],
        )
    }

    /// `Ham_TraceAttack`; each hook sees the damage, the direction and the damage bits as the
    /// hooks before it left them.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_ham_trace_attack(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        victim: u16,
        classname: &str,
        attacker: u16,
        damage: &mut f32,
        dir: &mut Vec3,
        damage_bits: &mut u32,
        post: bool,
    ) -> i32 {
        let matching: Vec<(usize, String)> = self
            .state
            .ham_hooks
            .iter()
            .filter(|h| {
                h.enabled
                    && h.function == Some(HamFunction::TraceAttack)
                    && h.post == post
                    && h.classname == classname
            })
            .map(|h| (h.plugin_idx, h.callback.clone()))
            .collect();
        let mut highest = HAM_IGNORED;
        for (plugin_idx, callback) in matching {
            let Some(plugin) = self.plugins.get_mut(plugin_idx) else {
                continue;
            };
            if !plugin.is_running() {
                continue;
            }
            self.state.ham_param_overrides.clear();
            self.state.ham_vector_overrides.clear();
            let heap_mark = plugin.vm.heap_mark();
            let dir_cells = dir.to_array().map(|f| f.to_bits() as i32);
            let dir_addr = plugin.vm.allot_array(&dir_cells).unwrap_or(0);
            let args = [
                i32::from(victim),
                i32::from(attacker),
                damage.to_bits() as i32,
                dir_addr,
                0, // global TraceResult handle 0
                *damage_bits as i32,
            ];
            let res = self.call_public(plugin_idx, eng, hooks, &callback, &args);
            if let Some(plugin) = self.plugins.get_mut(plugin_idx) {
                plugin.vm.release_heap(heap_mark);
            }
            if let Some(&bits) = self.state.ham_param_overrides.get(&3) {
                *damage = f32::from_bits(bits as u32).max(0.0);
            }
            if let Some(&v) = self.state.ham_vector_overrides.get(&4) {
                *dir = v;
            }
            if let Some(&bits) = self.state.ham_param_overrides.get(&6) {
                *damage_bits = bits as u32;
            }
            match res {
                Ok(ret) => highest = highest.max(ret.unwrap_or(HAM_IGNORED)),
                Err(err) => {
                    warn!(plugin_idx, callback = %callback, error = %err, "Ham_TraceAttack error");
                }
            }
            if !post && highest >= HAM_SUPERCEDE {
                break;
            }
        }
        highest
    }

    pub fn dispatch_ham_cs_round_respawn(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::CsRoundRespawn,
            "player",
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_cs_player_reset_max_speed(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::CsPlayerResetMaxSpeed,
            "player",
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_item_holster(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::ItemHolster,
            classname,
            post,
            &[i32::from(ent_index), 0],
        )
    }

    pub fn dispatch_ham_item_attach_to_player(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        player_ent: u16,
        post: bool,
    ) -> i32 {
        let r1 = self.dispatch_ham(
            eng,
            hooks,
            HamFunction::ItemAttachToPlayer,
            classname,
            post,
            &[i32::from(ent_index), i32::from(player_ent)],
        );
        if !post && r1 >= HAM_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        let r2 = self.dispatch_ham(
            eng,
            hooks,
            HamFunction::ItemAddToPlayer,
            classname,
            post,
            &[i32::from(ent_index), i32::from(player_ent)],
        );
        r1.max(r2)
    }

    pub fn dispatch_ham_weapon_secondary_attack(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::WeaponSecondaryAttack,
            classname,
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_weapon_reload(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::WeaponReload,
            classname,
            post,
            &[i32::from(ent_index)],
        )
    }

    pub fn dispatch_ham_weapon_idle(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        post: bool,
    ) -> i32 {
        self.dispatch_ham(
            eng,
            hooks,
            HamFunction::WeaponWeaponIdle,
            classname,
            post,
            &[i32::from(ent_index)],
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_ham_weapon_send_anim(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent_index: u16,
        classname: &str,
        anim: i32,
        skiplocal: i32,
        post: bool,
    ) -> i32 {
        let r1 = self.dispatch_ham(
            eng,
            hooks,
            HamFunction::WeaponSendWeaponAnim,
            classname,
            post,
            &[i32::from(ent_index), anim, skiplocal],
        );
        if !post && r1 >= HAM_SUPERCEDE {
            return HAM_SUPERCEDE;
        }
        let r2 = self.dispatch_ham(
            eng,
            hooks,
            HamFunction::CsWeaponSendWeaponAnim,
            classname,
            post,
            &[i32::from(ent_index), anim, skiplocal],
        );
        r1.max(r2)
    }

    fn dispatch_ham(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        function: HamFunction,
        classname: &str,
        post: bool,
        args: &[i32],
    ) -> i32 {
        if self.state.ham_hooks.is_empty() {
            return HAM_IGNORED;
        }
        let matching: Vec<(usize, String)> = self
            .state
            .ham_hooks
            .iter()
            .filter(|h| {
                h.enabled
                    && h.function == Some(function)
                    && h.post == post
                    && h.classname == classname
            })
            .map(|h| (h.plugin_idx, h.callback.clone()))
            .collect();

        if !post {
            self.state.ham_return = HamReturn::default();
        }
        let mut highest = HAM_IGNORED;
        for (plugin_idx, callback) in matching {
            match self.call_public(plugin_idx, eng, hooks, &callback, args) {
                Ok(Some(ret)) => {
                    highest = highest.max(ret);
                    let status = &mut self.state.ham_return.status;
                    *status = (*status).max(ret);
                }
                Ok(None) => {}
                Err(err) => {
                    warn!(plugin_idx, callback = %callback, error = %err, "Ham callback error");
                }
            }
        }
        highest
    }

    /// Returns true if any plugin has registered a `register_message` hook or `set_msg_block` for `msg_id`.
    pub fn has_message_hook_or_block(&self, msg_id: i32) -> bool {
        self.state.msg_blocks.contains_key(&msg_id)
            || self.state.messages.iter().any(|m| m.msg_id == msg_id)
    }

    /// Returns true if any plugin has registered a `register_event` hook for `event_name`.
    pub fn has_event_hook(&self, event_name: &str) -> bool {
        self.state
            .events
            .iter()
            .any(|e| e.enabled && e.event == event_name)
    }

    /// Dispatches registered `register_event` hooks matching `event_name` (backwards-compatible
    /// helper without typed payload args).
    pub fn dispatch_event(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        event_name: &str,
        player_slot: Option<u8>,
    ) {
        let msg_id = eng
            .usermsg_registry()
            .id_for_name(event_name)
            .map_or(0, i32::from);
        let (msg_dest, ent_index) = match player_slot {
            Some(s) => (MSG_ONE, i32::from(s) + 1),
            None => (MSG_ALL, 0),
        };
        self.dispatch_event_with_args(eng, hooks, msg_id, event_name, msg_dest, ent_index, &[]);
    }

    /// Dispatches registered `register_event` hooks with typed `read_data(...)` arguments,
    /// honouring AMXX flags (`a`/`b`/`d`/`e`) and condition filters (`"1=1"`, `"2>0"`, etc.).
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_event_with_args(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        msg_id: i32,
        event_name: &str,
        msg_dest: i32,
        ent_index: i32,
        args: &[AmxxMsgArg],
    ) {
        if self.state.events.is_empty() {
            return;
        }
        let slot = u8::try_from(ent_index - 1)
            .ok()
            .filter(|&s| s < eng.max_clients());
        let to = slot.map(|slot| Receiver {
            alive: eng
                .ent(eng.client_edict(slot))
                .is_some_and(|v| v.deadflag == 0 && v.health > 0.0),
            bot: eng.is_fake_client(slot),
        });
        let to = to.filter(|_| matches!(msg_dest, MSG_ONE | MSG_ONE_UNRELIABLE));
        let matching = callbacks(&mut self.state.events, eng.time(), event_name, to, args);
        if matching.is_empty() {
            return;
        }
        let prev = self.state.active_event.replace(ActiveEventCtx {
            msg_id,
            msg_name: event_name.to_string(),
            args: args.to_vec(),
        });
        for (plugin_idx, callback) in matching {
            if let Err(err) = self.call_public(plugin_idx, eng, hooks, &callback, &[ent_index]) {
                warn!(plugin_idx, callback = %callback, error = %err, "event callback error");
            }
        }
        self.state.active_event = prev;
    }

    /// Dispatches registered `register_message` hooks matching `msg_id` (backwards-compatible
    /// helper without typed args).
    pub fn dispatch_message(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        msg_id: i32,
        msg_dest: i32,
        ent_index: i32,
    ) -> i32 {
        let name = u8::try_from(msg_id)
            .ok()
            .and_then(|id| eng.usermsg_registry().get_by_id(id))
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.dispatch_message_with_args(
            eng,
            hooks,
            msg_id,
            &name,
            msg_dest,
            ent_index,
            Vec3::ZERO,
            Vec::new(),
        )
        .0
    }

    /// Dispatches `set_msg_block` and registered `register_message` hooks with full typed
    /// [`AmxxMsgArg`] access/mutation (`get_msg_arg_*`, `set_msg_arg_*`).
    ///
    /// Returns `(return_code, was_modified, final_args)`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_message_with_args(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        msg_id: i32,
        msg_name: &str,
        msg_dest: i32,
        ent_index: i32,
        origin: Vec3,
        args: Vec<AmxxMsgArg>,
    ) -> (i32, bool, Vec<AmxxMsgArg>) {
        if let Some(&block) = self.state.msg_blocks.get(&msg_id) {
            if block == BLOCK_SET {
                return (PLUGIN_HANDLED, false, args);
            }
            if block == BLOCK_ONCE {
                self.state.msg_blocks.remove(&msg_id);
                return (PLUGIN_HANDLED, false, args);
            }
        }
        let matching: Vec<(usize, String)> = self
            .state
            .messages
            .iter()
            .filter(|m| m.msg_id == msg_id)
            .map(|m| (m.plugin_idx, m.callback.clone()))
            .collect();
        if matching.is_empty() {
            return (PLUGIN_CONTINUE, false, args);
        }
        let prev = self.state.active_message.replace(ActiveMessageCtx {
            msg_id,
            msg_name: msg_name.to_string(),
            msg_dest,
            ent_index,
            origin,
            args,
            modified: false,
        });
        let mut highest = PLUGIN_CONTINUE;
        for (plugin_idx, callback) in matching {
            match self.call_public(
                plugin_idx,
                eng,
                hooks,
                &callback,
                &[msg_id, msg_dest, ent_index],
            ) {
                Ok(Some(ret)) => {
                    highest = highest.max(ret);
                    if ret >= PLUGIN_HANDLED {
                        break;
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    warn!(plugin_idx, callback = %callback, error = %err, "message hook error");
                }
            }
        }
        let finished = self.state.active_message.take();
        self.state.active_message = prev;
        match finished {
            Some(ctx) => (highest, ctx.modified, ctx.args),
            None => (highest, false, Vec::new()),
        }
    }

    /// Runs the `set_task` calls whose time has come.
    pub fn tick_tasks(&mut self, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        if self.state.tasks.is_empty() {
            return;
        }
        let limited = eng.cvar_f32("mp_timelimit") > 0.0;
        let left = limited.then(|| f64::from(hooks.get_timeleft(eng)));
        let now = eng.time();
        let due = self.state.tasks.iter().filter(|t| t.is_due(now, left));
        let due: Vec<i32> = due.map(|t| t.handle).collect();
        for handle in due {
            self.run_task(eng, hooks, handle);
        }
    }

    fn run_task(&mut self, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks, handle: i32) {
        let Some(t) = self.state.tasks.iter_mut().find(|t| t.handle == handle) else {
            return;
        };
        t.running = true;
        let t = t.clone();
        if t.calls() {
            let mut args = vec![Arg::Cell(t.id)];
            if !t.params.is_empty() {
                args.insert(0, Arg::Cells(t.params, None));
            }
            self.with_host(eng, hooks, |host, vm| {
                host.call_public(vm, t.plugin, &t.callback, &mut args)
            });
        }
        // The call itself may have removed or changed it.
        if let Some(i) = self.state.tasks.iter().position(|t| t.handle == handle) {
            match self.state.tasks[i].next() {
                Some(next) => self.state.tasks[i] = next,
                None => {
                    self.state.tasks.remove(i);
                }
            }
        }
    }

    /// A client's command: `client_command`, then the registered commands, then the menus. True
    /// when a plugin keeps it from the game.
    pub fn dispatch_client_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        argv: &[String],
    ) -> bool {
        let Some(command) = argv.first() else {
            return false;
        };
        if command.eq_ignore_ascii_case("amxx") {
            eng.client_print(
                slot,
                &format!("AMX Mod X {}\n", crate::shared::AMXX_VERSION),
            );
            return true;
        }
        let kept = self.with_host(eng, hooks, |host, vm| host.client_command(vm, slot, argv));
        let id = i32::from(slot) + 1;
        self.state.current_argv = argv.to_vec();
        let fm = self.dispatch_fm_forward(eng, hooks, fm_forward::FM_CLIENT_COMMAND, false, &[id]);
        self.state.current_argv.clear();
        if kept || fm >= FMRES_SUPERCEDE {
            return true;
        }
        command.eq_ignore_ascii_case("kill") && self.client_kill(eng, hooks, id)
    }

    /// The game, or a plugin of another kind, sent `ShowMenu` or `VGUIMenu` to one client.
    pub fn on_foreign_menu(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        name: &str,
        args: &[AmxxMsgArg],
    ) {
        let (id, keys, text) = match (name, args) {
            ("ShowMenu", [keys, _, _, AmxxMsgArg::Str(text), ..]) => {
                (0, keys.as_int(), text.as_str())
            }
            ("VGUIMenu", [id, keys, ..]) => (-id.as_int(), keys.as_int(), ""),
            _ => return,
        };
        self.with_host(eng, hooks, |host, vm| {
            host.foreign_menu(vm, slot, id, keys, text)
        });
    }

    /// Handles a server console command (`amxx` built-ins, `register_srvcmd`, `register_concmd`,
    /// or plugin-registered CVars).
    pub fn dispatch_server_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        argv: &[String],
    ) -> Option<String> {
        let cmd = argv.first()?.to_ascii_lowercase();

        if cmd == "amxx" {
            return Some(self.amxx_command(eng, hooks, &argv[1..]));
        }

        self.state.current_argv = argv.to_vec();
        let matching: Vec<(usize, String, i32, i32)> = self
            .state
            .srvcmds
            .iter()
            .chain(self.state.concmds.iter())
            .filter(|c| c.command == cmd)
            .map(|c| (c.plugin_idx, c.callback.clone(), c.flags, c.cid))
            .collect();

        let registered = !matching.is_empty();
        let before = std::mem::take(&mut self.state.server_prints);
        for (plugin_idx, callback, req_flags, cid) in matching {
            let level = if req_flags == -1 { 0 } else { req_flags };
            match self.call_public(plugin_idx, eng, hooks, &callback, &[0, level, cid]) {
                Ok(Some(ret)) if ret >= PLUGIN_HANDLED => break,
                Ok(_) => {}
                Err(err) => {
                    warn!(plugin_idx, callback = %callback, error = %err, "srvcmd callback error");
                }
            }
        }
        self.state.current_argv.clear();

        let printed = std::mem::replace(&mut self.state.server_prints, before);
        let captured = printed.join("\n");
        self.state.server_prints.extend(printed);
        // Its name is a command of the server now, whatever the plugins return.
        if registered {
            return Some(if captured.is_empty() {
                String::new()
            } else {
                format!("{captured}\n")
            });
        }

        None
    }
}

struct AmxxGameMsgInterceptor {
    pending_events: Arc<Mutex<Vec<PendingAmxxEvent>>>,
}

impl UserMsgInterceptor for AmxxGameMsgInterceptor {
    fn on_usermsg(
        &mut self,
        eng: &mut EngineApi<'_>,
        dest: MsgDest,
        msg: &CsUserMsg,
    ) -> UserMsgIntercept {
        if is_own_message() {
            return UserMsgIntercept::Pass;
        }
        let (name, args) = cs_usermsg_to_args(msg);
        let msg_id = message_number(eng, name);
        let (msg_dest, ent_index, _) = msg_dest_to_amxx(dest);
        if let Ok(mut q) = self.pending_events.lock() {
            q.push(PendingAmxxEvent {
                msg_id,
                msg_name: name.to_string(),
                msg_dest,
                ent_index,
                args,
            });
        }
        UserMsgIntercept::Pass
    }

    fn on_raw_usermsg(
        &mut self,
        eng: &mut EngineApi<'_>,
        dest: MsgDest,
        name: &str,
        payload: &[u8],
    ) -> UserMsgIntercept {
        let msg_id = message_number(eng, name);
        let (msg_dest, ent_index, _) = msg_dest_to_amxx(dest);
        let args = raw_usermsg_to_args(name, payload);
        if let Ok(mut q) = self.pending_events.lock() {
            q.push(PendingAmxxEvent {
                msg_id,
                msg_name: name.to_string(),
                msg_dest,
                ent_index,
                args,
            });
        }
        UserMsgIntercept::Pass
    }
}

/// [`GameDll`] decorator wrapping any inner `G: GameDll + AmxxCsHooks` with an
/// [`AmxxRuntime`].
pub struct AmxxGame<G: GameDll + AmxxCsHooks> {
    inner: G,
    runtime: AmxxRuntime,
    pending_events: Arc<Mutex<Vec<PendingAmxxEvent>>>,
}

impl<G: GameDll + AmxxCsHooks> AmxxGame<G> {
    /// Creates an [`AmxxGame`] wrapping `inner` and loading all `(name, bytes)` `.amxx` plugins.
    pub fn new(inner: G, plugins: Vec<(String, Vec<u8>)>) -> Self {
        let mut runtime = AmxxRuntime::new();
        runtime.load_plugins(plugins);
        Self {
            inner,
            runtime,
            pending_events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Creates an [`AmxxGame`] with a pre-populated [`AmxxRuntime`].
    pub fn with_runtime(inner: G, runtime: AmxxRuntime) -> Self {
        Self {
            inner,
            runtime,
            pending_events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn flush_pending_events(&mut self, eng: &mut EngineApi<'_>) {
        let events = {
            let mut q = self
                .pending_events
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if q.is_empty() {
                return;
            }
            std::mem::take(&mut *q)
        };
        for ev in events {
            self.runtime.dispatch_event_with_args(
                eng,
                &mut self.inner,
                ev.msg_id,
                &ev.msg_name,
                ev.msg_dest,
                ev.ent_index,
                &ev.args,
            );
        }
    }

    pub fn inner(&self) -> &G {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut G {
        &mut self.inner
    }

    pub fn runtime(&self) -> &AmxxRuntime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut AmxxRuntime {
        &mut self.runtime
    }

    pub fn parts_mut(&mut self) -> (&mut AmxxRuntime, &mut G) {
        (&mut self.runtime, &mut self.inner)
    }

    pub fn into_inner(self) -> G {
        self.inner
    }

    /// Helper to dispatch `client_damage` from game damage handlers.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_client_damage(
        &mut self,
        eng: &mut EngineApi<'_>,
        attacker_slot: Option<u8>,
        victim_slot: u8,
        damage: i32,
        weapon: i32,
        hitplace: i32,
        team_attack: bool,
    ) {
        self.runtime.dispatch_client_damage(
            eng,
            &mut self.inner,
            attacker_slot,
            victim_slot,
            damage,
            weapon,
            hitplace,
            team_attack,
        );
    }

    /// Helper to dispatch `client_death` from game death handlers.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_client_death(
        &mut self,
        eng: &mut EngineApi<'_>,
        killer_slot: Option<u8>,
        victim_slot: u8,
        weapon: i32,
        hitplace: i32,
        team_kill: bool,
    ) {
        self.runtime.dispatch_client_death(
            eng,
            &mut self.inner,
            killer_slot,
            victim_slot,
            weapon,
            hitplace,
            team_kill,
        );
    }

    /// Helper to dispatch `Ham_TakeDamage` pre/post hooks.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_ham_take_damage(
        &mut self,
        eng: &mut EngineApi<'_>,
        victim: u16,
        classname: &str,
        inflictor: u16,
        attacker: u16,
        damage: f32,
        damage_bits: i32,
        post: bool,
    ) -> i32 {
        self.runtime.dispatch_ham_take_damage(
            eng,
            &mut self.inner,
            victim,
            classname,
            inflictor,
            attacker,
            damage,
            damage_bits,
            post,
        )
    }

    /// Helper to dispatch `Ham_Killed` pre/post hooks.
    #[allow(clippy::too_many_arguments)]
    pub fn notify_ham_killed(
        &mut self,
        eng: &mut EngineApi<'_>,
        victim: u16,
        classname: &str,
        attacker: u16,
        should_gib: i32,
        post: bool,
    ) -> i32 {
        self.runtime.dispatch_ham_killed(
            eng,
            &mut self.inner,
            victim,
            classname,
            attacker,
            should_gib,
            post,
        )
    }
}

impl<G: GameDll + AmxxCsHooks> GameDll for AmxxGame<G> {
    fn usermsgs(&self) -> UserMsgRegistry {
        self.inner.usermsgs()
    }

    fn server_activate(&mut self, eng: &mut EngineApi<'_>) {
        if !eng.has_usermsg_interceptor() {
            eng.set_usermsg_interceptor(Some(Box::new(AmxxGameMsgInterceptor {
                pending_events: Arc::clone(&self.pending_events),
            })));
        }
        self.runtime.start_map(eng, &mut self.inner);
        self.inner.server_activate(eng);
        self.runtime.on_server_activate_init(eng, &mut self.inner);
        self.runtime.flush_server_cmds(eng);
        self.flush_pending_events(eng);
    }

    fn server_deactivate(&mut self, eng: &mut EngineApi<'_>) {
        self.runtime.on_server_deactivate(eng, &mut self.inner);
        self.inner.server_deactivate(eng);
        if let Ok(mut q) = self.pending_events.lock() {
            q.clear();
        }
    }

    fn map_entity_keys(
        &mut self,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        classname: &str,
        keys: &mut Vec<(String, String)>,
    ) {
        self.inner.map_entity_keys(eng, id, classname, keys);
        self.runtime.start_map(eng, &mut self.inner);
        self.runtime
            .dispatch_map_keys(eng, &mut self.inner, id, classname, keys);
    }

    fn spawn_entity(
        &mut self,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        classname: &str,
        keys: &[(String, String)],
    ) -> bool {
        self.runtime.start_map(eng, &mut self.inner);
        let pfn_pre = self
            .runtime
            .dispatch_pfn_spawn(eng, &mut self.inner, id, false);
        if pfn_pre >= HAM_SUPERCEDE {
            return false;
        }
        let pre = self
            .runtime
            .dispatch_ham_spawn(eng, &mut self.inner, id.index, classname, false);
        if pre >= HAM_SUPERCEDE {
            return false;
        }
        let keep = self.inner.spawn_entity(eng, id, classname, keys);
        if keep {
            let _ =
                self.runtime
                    .dispatch_ham_spawn(eng, &mut self.inner, id.index, classname, true);
            let _ = self
                .runtime
                .dispatch_pfn_spawn(eng, &mut self.inner, id, true);
        }
        self.flush_pending_events(eng);
        keep
    }

    fn client_connect(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> Result<(), String> {
        self.runtime.on_client_connect(eng, &mut self.inner, slot)?;
        let res = self.inner.client_connect(eng, slot);
        if res.is_ok() {
            self.runtime
                .on_client_authorized(eng, &mut self.inner, slot);
        }
        self.flush_pending_events(eng);
        res
    }

    fn client_put_in_server(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        self.inner.client_put_in_server(eng, slot);
        self.runtime
            .on_client_put_in_server(eng, &mut self.inner, slot);
        self.flush_pending_events(eng);
    }

    fn client_disconnect(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        self.runtime
            .on_client_disconnect(eng, &mut self.inner, slot);
        {
            let mut svc = self.runtime.state.services.lock();
            svc.menus.clear_slot(slot);
        }
        self.inner.client_disconnect(eng, slot);
        self.runtime.on_client_removed(eng, &mut self.inner, slot);
        self.flush_pending_events(eng);
    }

    fn client_command(&mut self, eng: &mut EngineApi<'_>, slot: u8, argv: &[String]) {
        if !self
            .runtime
            .dispatch_client_command(eng, &mut self.inner, slot, argv)
        {
            self.inner.client_command(eng, slot, argv);
        }
        self.flush_pending_events(eng);
    }

    fn client_cvar_value(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        request: i32,
        cvar: &str,
        value: &str,
    ) {
        self.runtime
            .on_client_cvar(eng, &mut self.inner, slot, request, cvar, value);
        self.inner
            .client_cvar_value(eng, slot, request, cvar, value);
    }

    fn client_userinfo_changed(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        self.runtime
            .on_client_userinfo_changed(eng, &mut self.inner, slot);
        self.inner.client_userinfo_changed(eng, slot);
        self.flush_pending_events(eng);
    }

    fn run_usercmd(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        cmd: &GoldSrcUserCmd,
        random_seed: u32,
    ) {
        let pre = self
            .runtime
            .dispatch_client_pre_think(eng, &mut self.inner, slot, false);
        if pre < HAM_SUPERCEDE {
            self.inner.run_usercmd(eng, slot, cmd, random_seed);
            let _ = self
                .runtime
                .dispatch_client_pre_think(eng, &mut self.inner, slot, true);
        }
        self.flush_pending_events(eng);
    }

    fn post_usercmd(&mut self, eng: &mut EngineApi<'_>, slot: u8, cmd: &GoldSrcUserCmd) {
        let pre = self
            .runtime
            .dispatch_client_post_think(eng, &mut self.inner, slot, false);
        if pre < HAM_SUPERCEDE {
            self.inner.post_usercmd(eng, slot, cmd);
            let _ = self
                .runtime
                .dispatch_client_post_think(eng, &mut self.inner, slot, true);
        }
        self.flush_pending_events(eng);
    }

    fn start_frame(&mut self, eng: &mut EngineApi<'_>, frametime: f32) {
        self.runtime.tick_tasks(eng, &mut self.inner);
        self.runtime.dispatch_server_frame(eng, &mut self.inner);
        self.runtime.flush_server_cmds(eng);
        self.inner.start_frame(eng, frametime);
        self.flush_pending_events(eng);
    }

    fn think(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        let classname = eng.ent(id).map(|v| v.classname.clone()).unwrap_or_default();
        let pre_eng =
            self.runtime
                .dispatch_engine_think(eng, &mut self.inner, id.index, &classname, false);
        let pre_ham =
            self.runtime
                .dispatch_ham_think(eng, &mut self.inner, id.index, &classname, false);
        if pre_eng < HAM_SUPERCEDE && pre_ham < HAM_SUPERCEDE {
            self.inner.think(eng, id);
            let _ =
                self.runtime
                    .dispatch_ham_think(eng, &mut self.inner, id.index, &classname, true);
            let _ = self.runtime.dispatch_engine_think(
                eng,
                &mut self.inner,
                id.index,
                &classname,
                true,
            );
        }
        self.flush_pending_events(eng);
    }

    fn touch(&mut self, eng: &mut EngineApi<'_>, toucher: EdictId, other: EdictId) {
        let classname = eng
            .ent(toucher)
            .map(|v| v.classname.clone())
            .unwrap_or_default();
        let other_cls = eng
            .ent(other)
            .map(|v| v.classname.clone())
            .unwrap_or_default();
        let pre_eng = self.runtime.dispatch_engine_touch(
            eng,
            &mut self.inner,
            toucher.index,
            &classname,
            other.index,
            &other_cls,
            false,
        );
        let pre = self.runtime.dispatch_ham_touch(
            eng,
            &mut self.inner,
            toucher.index,
            &classname,
            other.index,
            false,
        );
        if pre_eng >= HAM_SUPERCEDE || pre >= HAM_SUPERCEDE {
            return;
        }
        self.inner.touch(eng, toucher, other);
        let _ = self.runtime.dispatch_ham_touch(
            eng,
            &mut self.inner,
            toucher.index,
            &classname,
            other.index,
            true,
        );
        let _ = self.runtime.dispatch_engine_touch(
            eng,
            &mut self.inner,
            toucher.index,
            &classname,
            other.index,
            &other_cls,
            true,
        );
        self.flush_pending_events(eng);
    }

    fn blocked(&mut self, eng: &mut EngineApi<'_>, pusher: EdictId, other: EdictId) {
        let classname = eng
            .ent(pusher)
            .map(|v| v.classname.clone())
            .unwrap_or_default();
        let pre = self.runtime.dispatch_ham_blocked(
            eng,
            &mut self.inner,
            pusher.index,
            &classname,
            other.index,
            false,
        );
        if pre < HAM_SUPERCEDE {
            self.inner.blocked(eng, pusher, other);
            let _ = self.runtime.dispatch_ham_blocked(
                eng,
                &mut self.inner,
                pusher.index,
                &classname,
                other.index,
                true,
            );
        }
        self.flush_pending_events(eng);
    }

    fn update_client_data(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> GoldSrcClientData {
        self.inner.update_client_data(eng, slot)
    }

    fn get_weapon_data(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        out: &mut [GoldSrcWeaponData; 64],
    ) -> bool {
        self.inner.get_weapon_data(eng, slot, out)
    }

    fn client_frags(&self, slot: u8) -> i32 {
        self.inner.client_frags(slot)
    }

    fn server_command(&mut self, eng: &mut EngineApi<'_>, argv: &[String]) -> Option<String> {
        if let Some(reply) = self
            .runtime
            .dispatch_server_command(eng, &mut self.inner, argv)
        {
            return Some(reply);
        }
        self.inner.server_command(eng, argv)
    }

    fn setup_visibility(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> Option<Vec3> {
        self.inner.setup_visibility(eng, slot)
    }

    fn add_to_full_pack(
        &mut self,
        eng: &mut EngineApi<'_>,
        ctx: &FullPackCtx<'_>,
        state: &mut GoldSrcEntityState,
    ) -> bool {
        self.inner.add_to_full_pack(eng, ctx, state)
    }

    fn delta_encode(
        &mut self,
        encoder: &str,
        current_player: u8,
        from: &GoldSrcEntityState,
        to: &GoldSrcEntityState,
        marks: &mut DeltaMarks<'_>,
    ) {
        self.inner
            .delta_encode(encoder, current_player, from, to, marks);
    }

    fn has_delta_encoder(&self) -> bool {
        self.inner.has_delta_encoder()
    }

    fn manages_voice(&self) -> bool {
        self.inner.manages_voice()
    }
}
