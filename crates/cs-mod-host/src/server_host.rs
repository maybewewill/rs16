//! Server-side mod host ([`ServerModHost`]) and [`ModdedGame<G>`] decorator wrapping any
//! [`cs_engine::GameDll`] (including [`cs_game::CsGame`]) with ABI v1 + v2 ReAPI pre/post hook
//! chains, CS/fun/engine/cstrike natives, custom weapons, 1-line VFX emission, paginated menus,
//! multilingual i18n, RBAC admin registry, synchronous polyglot RPC, `nvault` + $O(\log N)$
//! leaderboards, non-blocking allowlisted webhooks, hot reload, and client mod auto-download.

use std::any::Any;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use cs_amxx::camera::Cameras;
use cs_amxx::entities::SharedEntityMemory;
use cs_amxx::fakemeta::fm_forward;
use cs_amxx::messages::{
    args_to_wire_payload, cs_usermsg_to_args, msg_dest_to_amxx, raw_usermsg_to_args,
};
use cs_amxx::subject::Subject;
use cs_amxx::{
    AmxxCsHooks, AmxxExternalRpc, AmxxMsgArg, AmxxRuntime, HAM_SUPERCEDE, HamFunction,
    HudMessageStyle, MENU_EXIT, NoCsHooks, PLUGIN_HANDLED, PendingAmxxEvent, StructForwards,
    encode_weapon_ent,
};
use cs_engine::consts::{FL_WORLDBRUSH, SOLID_BBOX, SOLID_BSP};
use cs_engine::{
    EdictId, EngineApi, FullPackCtx, GameDll, LogReader, MAX_ENTITY_KEYS, MAX_KEY_BYTES,
    MAX_LIGHT_STYLE_BYTES, MAX_LIGHTSTYLES, MsgDest, Operator, SoundCall, UserMsgIntercept,
    UserMsgInterceptor,
};
use cs_game::amxx_hooks::GameStateAmxxHooks;
use cs_game::entity::EntityUse;
use cs_game::hit_hooks::{BulletHit, EntityDamage};
use cs_game::mod_hooks::{self as cs_hooks, CallValues, CsHookSink, PluginFile};
use cs_game::player::{ArmorType, Team};
use cs_game::{CsGame, GameState};
use cs_mod_api::services::{
    MenuSelectOutcome, PlatformServicesInner, PluginRuntimeKind, SharedPlatformServices,
};
use cs_mod_api::{
    BombEventCtx, CMD_MOD_REQUEST, CanBuyItemCtx, CanHavePlayerItemCtx, ClientModEntry,
    CustomWeaponSpec, DhudMessageSpec, GrenadeThrowCtx, HookAction, HookId, HookPhase,
    HostageEventCtx, HudMessageSpec, MenuSelectCtx, ModChunkPacket, ModManifestPacket, Permission,
    PlayerJumpCtx, PlayerKilledCtx, PlayerPostThinkCtx, PlayerPreThinkCtx, PlayerSayCtx,
    PlayerSpawnCtx, PlayerTakeDamageCtx, PlayersShouldCollideCtx, RoundEndCtx, RoundStartCtx,
    RpcValue, USERMSG_MOD_CHUNK, USERMSG_MOD_EVENT, USERMSG_MOD_MANIFEST, WeaponEventCtx,
};
use cs_platform::{ConfigStorage, MemoryStorage};
use cs_proto48::delta::{
    DeltaMarks, GoldSrcClientData, GoldSrcEntityState, GoldSrcUserCmd, GoldSrcWeaponData,
};
use cs_proto48::usermsg::{CsUserMsg, UserMsgRegistry};
use glam::Vec3;
use tracing::{info, warn};

use crate::admins::{load_admins_from_dir, sync_player_admin};
use crate::crash_dump::{
    DEFAULT_RNG_SEED, FAULT_DUMP_SCHEMA_VERSION, FaultDumpStore, FaultSummary, InvocationTrigger,
    ModFaultDump, PluginLanguage, catch_mod_call, current_timestamp_unix_ms, format_stack_trace,
    infer_fuel_consumed, plugin_sha256_hex, register_python_replay_runtime,
};
use crate::hookchain::{HookMask, HookTable};
use crate::lang::{handle_lang_chat_command, load_lang_dir, sync_player_lang_from_userinfo};
use crate::map_places::{MapPlaces, PLACES_DIR};
use crate::menu::{MAX_MENU_BYTES, send_menu_text, send_rendered_menu};
use crate::natives::{
    ActiveEvent, ClientSnap, EngineOp, EngineSnapshot, EntitySnap, HookRegistration, RpcDispatcher,
};
use crate::package::{LoadedPackage, PackageError, discover_packages};
use crate::places::{BrushEnt, BrushKind, EntBox};
use crate::runtime::{
    ModCallOutcome, ModExecContext, ModInstance, ModRuntime, PythonModRuntime, WasmiRuntime,
};
use crate::screen::Screens;
use crate::storage::{
    LEADERBOARD_STORAGE_KEY as STORAGE_LEADERBOARD_KEY, NVAULT_STORAGE_KEY as STORAGE_NVAULT_KEY,
    load_leaderboard_store, load_nvault_store,
};
use crate::view::{Refresh, Touched};
use crate::webhook::WebhookClient;

mod ham;
mod live;
mod slow;
mod testing;
mod typed;

use crate::live::LiveHost;
use ham::Ham;
use live::HostLive;
pub(crate) use live::at_load;
use live::messages::{AMXX, Chain, SideEffect, apply_side_ops};
pub use live::trial::Trial;
pub use testing::{RunningMod, TEST_FILE};
pub use typed::{CONSOLE_ID, PythonLines};

const MAX_HOOK_DEPTH: u8 = 4;
/// Hook calls that may follow from one event of the engine.
const MAX_HOOK_CHAIN: u32 = 256;
/// Hooks that wait for one plugin: what one of its callbacks may cause to 32 players at once.
const MAX_LATE_EVENTS: usize = 1024;
/// Hooks that a plugin may cause while it is told of those that waited. One that causes itself again
/// and again ends here.
const MAX_LATE_ANSWERS: usize = 256;

/// The hooks that a plugin caused itself and that wait until its callback is over.
#[derive(Default)]
struct Late {
    waiting: VecDeque<(HookId, ActiveEvent)>,
    /// It is told of them now.
    telling: bool,
    /// How many it caused in the meantime.
    answers: usize,
}

/// [`ConfigStorage`] key storing the persisted JSON snapshot of shared [`NVaultStore`] vaults.
pub const NVAULT_STORAGE_KEY: &str = STORAGE_NVAULT_KEY;
/// [`ConfigStorage`] key storing the persisted JSON snapshot of shared [`LeaderboardStore`] tables.
pub const LEADERBOARD_STORAGE_KEY: &str = STORAGE_LEADERBOARD_KEY;

/// Live lifecycle status of one server mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModStatus {
    Active,
    Paused,
    Faulted(String),
    Unloaded,
}

impl ModStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Active => "Active".to_string(),
            Self::Paused => "Paused".to_string(),
            Self::Faulted(reason) => format!("Faulted({reason})"),
            Self::Unloaded => "Unloaded".to_string(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PerfTimer(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl PerfTimer {
    fn start() -> Self {
        Self(std::time::Instant::now())
    }

    fn elapsed_us(&self) -> u64 {
        self.0.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
    }
}

#[cfg(target_arch = "wasm32")]
struct PerfTimer;

#[cfg(target_arch = "wasm32")]
impl PerfTimer {
    fn start() -> Self {
        Self
    }

    fn elapsed_us(&self) -> u64 {
        0
    }
}

/// Rolling per-plugin execution microsecond & call profiler (`128`-sample ring buffer).
#[derive(Debug, Clone)]
struct PluginProfiler {
    samples_us: [u64; 128],
    sample_len: usize,
    sample_cursor: usize,
    max_us: u64,
    hook_calls: u64,
    fault_count: u64,
}

impl Default for PluginProfiler {
    fn default() -> Self {
        Self {
            samples_us: [0; 128],
            sample_len: 0,
            sample_cursor: 0,
            max_us: 0,
            hook_calls: 0,
            fault_count: 0,
        }
    }
}

impl PluginProfiler {
    fn record_call(&mut self, duration_us: u64) {
        self.samples_us[self.sample_cursor] = duration_us;
        self.sample_cursor = (self.sample_cursor + 1) % self.samples_us.len();
        if self.sample_len < self.samples_us.len() {
            self.sample_len += 1;
        }
        if duration_us > self.max_us {
            self.max_us = duration_us;
        }
        self.hook_calls = self.hook_calls.saturating_add(1);
    }

    fn record_fault(&mut self) {
        self.fault_count = self.fault_count.saturating_add(1);
    }

    fn avg_us(&self) -> f64 {
        if self.sample_len == 0 {
            return 0.0;
        }
        let sum: u64 = self.samples_us[..self.sample_len].iter().copied().sum();
        sum as f64 / self.sample_len as f64
    }

    fn p99_us(&self) -> u64 {
        if self.sample_len == 0 {
            return 0;
        }
        let mut sorted: Vec<u64> = self.samples_us[..self.sample_len].to_vec();
        sorted.sort_unstable();
        let idx = ((self.sample_len * 99).div_ceil(100)).saturating_sub(1);
        sorted[idx.min(sorted.len() - 1)]
    }
}

/// Unified live ResMon snapshot row covering `.wasm`, `.py`, and `.amxx` plugins.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginResmon {
    pub id: String,
    pub version: String,
    pub language: String,
    pub status: String,
    pub enabled: bool,
    pub avg_us_per_tick: f64,
    pub p99_us_per_tick: u64,
    pub max_us: u64,
    pub fuel_used: u64,
    pub memory_bytes: usize,
    pub hook_calls: u64,
    pub fault_count: u64,
    pub source_path: Option<String>,
}

struct ServerTimer {
    #[allow(dead_code)]
    id: u32,
    local_id: u32,
    mod_id: String,
    due_secs: f64,
    delay_secs: f64,
    interval_secs: Option<f64>,
    cb_id: i32,
    arg: i32,
}

struct HostedMod {
    package: LoadedPackage,
    binary_sha256: String,
    display_language: String,
    instance: Option<Arc<Mutex<Box<dyn ModInstance>>>>,
    status: ModStatus,
    storage_cache: BTreeMap<String, String>,
    registered_commands: BTreeSet<String>,
    total_fuel_used: u64,
    last_memory_bytes: usize,
    profiler: PluginProfiler,
}

/// Summary row for `mod_list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInfo {
    pub id: String,
    pub version: String,
    pub status: ModStatus,
    pub total_fuel_used: u64,
}

struct ServerModHostCore {
    runtime: Box<dyn ModRuntime>,
    python_runtime: Option<Arc<dyn PythonModRuntime>>,
    mods: BTreeMap<String, HostedMod>,
    load_order: Vec<String>,
    hooks: HookTable,
    hook_mask: Arc<HookMask>,
    /// The folders of the game's own files, which AMXX plugins may read.
    game_dirs: Vec<PathBuf>,
    map_plugins: Vec<MapPlugin>,
    /// Who may type Python on this server.
    python_lines: PythonLines,
    /// The folder each plugin has for files of its own.
    files: crate::plugin_files::PluginFiles,
    timers: Vec<ServerTimer>,
    next_timer_id: u32,
    storage: Box<dyn ConfigStorage + Send>,
    mods_dir: Option<PathBuf>,
    configs_dir: Option<PathBuf>,
    /// The files of the admins were read: those who play get their flags anew.
    admins_reread: bool,
    custom_usermsgs: BTreeSet<String>,
    pending_client_requests: Vec<(u8, u8, u32)>,
    pending_custom_weapons: Vec<CustomWeaponSpec>,
    /// What plugins asked for while they were loaded, when there was no map to do it on.
    load_ops: Vec<(String, Vec<EngineOp>)>,
    /// What the log said about a plugin already, by kind.
    told: BTreeSet<(String, &'static str)>,
    /// The errors of each plugin since it was loaded.
    trouble: BTreeMap<String, Trouble>,
    /// Plugins that broke and are loaded again with the next frame.
    restart: BTreeSet<String>,
    /// The sounds that mods precache when they start, for every map.
    init_sounds: Vec<(String, String)>,
    /// Models and other files plugins want the clients to have.
    init_files: Vec<(String, PluginFile)>,
    /// The named places of the map that runs.
    places: MapPlaces,
    screens: Screens,
    classes: live::Classes,
    /// Measures the calls while somebody wants to know.
    watch: Option<live::CallWatch>,
    clock: slow::CallClock,
    /// The time of the last frame; a plugin can start between two frames. 0 before the first.
    now_secs: f64,
    services: SharedPlatformServices,
    webhooks: WebhookClient,
    rpc_side_effects: Arc<Mutex<Vec<SideEffect>>>,
    wasi_logs: Vec<(String, String)>,
    hook_depth: Arc<AtomicU8>,
    /// Hook calls that followed from the current event of the engine.
    chain: u32,
    /// Calls into plugins since the start.
    calls: u64,
    /// The plugin whose wishes are being carried out.
    acting: Option<String>,
    /// What happened to plugins that were waiting for a live call.
    late: BTreeMap<String, Late>,
    messages: live::messages::Messages,
    /// What players look through for a plugin.
    cameras: Cameras,
    /// What the hooks that run now are about, and whether that may be changed.
    subjects: Vec<(Subject, bool)>,
    /// The keys of the entry of the map that plugins are asked about.
    map_keys: Option<Vec<(String, String)>>,
    /// The players of whom `client_authorized` was told.
    authorized: BTreeSet<u8>,
    /// What plugins know about entities beside the engine; AMXX plugins have the same.
    entities: SharedEntityMemory,
    amxx: Option<Arc<Mutex<AmxxRuntime>>>,
    has_amxx: Arc<AtomicBool>,
    amxx_bridge: Arc<Mutex<AmxxInterceptBridge>>,
    #[cfg(not(target_arch = "wasm32"))]
    py_watch: BTreeMap<String, (PathBuf, Option<std::time::SystemTime>, u64)>,
    #[cfg(not(target_arch = "wasm32"))]
    last_autoreload_poll_secs: Option<f64>,
    faults: FaultDumpStore,
    /// Latest live engine snapshot captured by the host so synchronous `rpc_call`, external
    /// events, and hot-loaded `call_init` never see an empty `EngineSnapshot::default()`.
    latest_snapshot: Arc<EngineSnapshot>,
    /// The cvars as they were at this version; they change much less often than hooks run.
    cvars: (u64, Arc<BTreeMap<String, String>>),
    /// What plugins did to cvars, beside what the registry keeps.
    cvars_made: live::PluginCvars,
    tracks: live::PlayerTracks,
    /// Monotonic deterministic SplitMix64 counter generating distinct non-zero per-call PRNG
    /// seeds for live WASM/Python execution and exact offline fault replay.
    rng_counter: u64,
    last_persisted_nvault_rev: u64,
    last_persisted_leaderboard_rev: u64,
    /// Server-exec ban list (`banid`/`removeid`/`addip`/`removeip`) enforced in `client_connect`.
    ban_list: cs_engine::BanList,
}

impl ServerModHostCore {
    /// The runtime keeps compiled modules for the plugins that are there, also for those that broke
    /// and are about to start again.
    fn forget_compiled(&self) {
        let there = |m: &&HostedMod| m.status != ModStatus::Unloaded;
        let used = self.mods.values().filter(there);
        self.runtime
            .keep_only(&used.map(|m| m.binary_sha256.as_str()).collect());
    }

    /// Keeps a hook for a plugin that is waiting for a live call.
    fn come_back(&mut self, mod_id: &str, hook: HookId, event: &ActiveEvent) {
        let late = self.late.entry(mod_id.to_string()).or_default();
        late.answers += usize::from(late.telling);
        if late.waiting.len() < MAX_LATE_EVENTS && late.answers <= MAX_LATE_ANSWERS {
            late.waiting.push_back((hook, event.clone()));
        } else if self.told.insert((mod_id.to_string(), "late")) {
            warn!(
                "[{mod_id}] caused more than {MAX_LATE_EVENTS} hooks in one callback, or more than \
                 {MAX_LATE_ANSWERS} in its own hooks; it does not get the rest"
            );
        }
    }

    /// Puts a hook behind those that wait already, so that a plugin hears of everything in the
    /// order in which it came. `None` when nothing waits; else whether to tell it of them now.
    fn queue_up(&mut self, mod_id: &str, hook: HookId, event: &ActiveEvent) -> Option<bool> {
        let late = self.late.get(mod_id)?;
        let (some, telling) = (!late.waiting.is_empty(), late.telling);
        let plugin = self.mods.get(mod_id)?.instance.clone()?;
        // Taken: the plugin is waiting for a live call, further up.
        let free = plugin.try_lock().is_ok();
        some.then(|| self.come_back(mod_id, hook, event))?;
        Some(free && !telling)
    }

    /// Hooks that cause hooks that cause hooks end here.
    fn tell_chain(&mut self, hook: HookId) {
        let mod_id = self.acting.clone().unwrap_or_default();
        if self.told.insert((mod_id.clone(), "chain")) {
            warn!(
                "[{mod_id}] what it does inside of hooks causes hooks without end; `{}` and what \
                 follows from it is not reported to plugins",
                hook.as_name()
            );
        }
    }

    fn register_hooks(&mut self, mod_id: &str, hooks: &[HookRegistration]) {
        for h in hooks {
            if !h.hook.is_called(h.phase) {
                warn!(
                    "[{mod_id}] asks for `{}` {}, which this server never calls",
                    h.hook.as_name(),
                    if h.phase == HookPhase::Pre {
                        "pre"
                    } else {
                        "post"
                    }
                );
            }
            self.hooks.register(mod_id, h.hook, h.phase, h.priority);
        }
    }

    /// The folder `configs/<name>` of the server. What a host is told may be the folder with
    /// `configs` in it, or `configs` itself.
    fn config_folder(&self, name: &str) -> PathBuf {
        let dir = self.configs_dir.clone().unwrap_or_default();
        let last = dir.components().next_back();
        if last.is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("configs")) {
            return dir.join(name);
        }
        dir.join("configs").join(name)
    }

    fn load_places(&mut self, map: &str) {
        let dir = self.config_folder(PLACES_DIR);
        if let Err(why) = self.places.load(&dir, map) {
            warn!("the places of this map are not used: {why}");
        }
    }

    fn sync_hook_mask(&self) {
        self.hook_mask.set(self.hooks.wanted(|mod_id| {
            self.mods
                .get(mod_id)
                .is_some_and(|m| m.status == ModStatus::Active)
        }));
    }

    fn next_call_rng_seed(&mut self) -> u64 {
        self.rng_counter = self.rng_counter.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_counter;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let out = z ^ (z >> 31);
        if out == 0 { DEFAULT_RNG_SEED } else { out }
    }

    /// Saves the vaults and leaderboards when they changed. Both are written as a whole, so
    /// without `now` only when the storage is ready for it.
    fn persist_shared_services(&mut self, now: bool) {
        if !now && !self.storage.ready() {
            return;
        }
        let (nv_payload, lb_payload) = {
            let mut svc = self.services.lock();
            // Only the writes of plugins in Python and Wasm answer with an error of their own.
            if svc.nvault.take_refused() | svc.leaderboards.take_refused()
                && self.told.insert((String::new(), "full"))
            {
                warn!("the vaults or the leaderboards are full: writes that need more are refused");
            }
            let nv_rev = svc.nvault.revision();
            let lb_rev = svc.leaderboards.revision();
            let nv =
                (nv_rev != self.last_persisted_nvault_rev).then(|| (nv_rev, svc.nvault.to_json()));
            let lb = (lb_rev != self.last_persisted_leaderboard_rev)
                .then(|| (lb_rev, svc.leaderboards.to_json()));
            (nv, lb)
        };
        if let Some((rev, json)) = nv_payload
            && self.storage.save(NVAULT_STORAGE_KEY, &json).is_ok()
        {
            self.last_persisted_nvault_rev = rev;
        }
        if let Some((rev, json)) = lb_payload
            && self.storage.save(LEADERBOARD_STORAGE_KEY, &json).is_ok()
        {
            self.last_persisted_leaderboard_rev = rev;
        }
    }
}

impl ServerModHostCore {
    /// Prints what a mod logged on the server's console, and keeps up to 256 lines
    /// for [`ServerModHost::take_wasi_logs`].
    fn keep_logs(&mut self, mod_id: &str, lines: &[String]) {
        for line in lines {
            info!("[{mod_id}] {}", line.trim_end());
            if self.wasi_logs.len() < 256 {
                self.wasi_logs.push((mod_id.to_string(), line.clone()));
            }
        }
    }
}

impl Drop for ServerModHost {
    fn drop(&mut self) {
        self.flush_persistent_services();
        // The plugins hold the core for calls to each other, and the core holds the plugins.
        let (mods, amxx) = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            (std::mem::take(&mut core.mods), core.amxx.take())
        };
        drop((mods, amxx));
    }
}

fn refresh_snapshot_services(snap: &mut EngineSnapshot, services: &SharedPlatformServices) {
    let svc = services.lock();
    for client in &mut snap.clients {
        client.admin_flags = svc.admins.player_flags(client.slot).bits();
        client.lang = svc.lang.player_lang(Some(client.slot)).to_string();
    }
}

struct HostRpcDispatcher {
    core: Arc<Mutex<ServerModHostCore>>,
    services: SharedPlatformServices,
    side_effects: Arc<Mutex<Vec<SideEffect>>>,
}

impl RpcDispatcher for HostRpcDispatcher {
    fn call_rpc(&self, fn_name: &str, args: &[RpcValue]) -> Option<RpcValue> {
        let entry = {
            let svc = self.services.lock();
            svc.rpc.resolve_fn(fn_name).cloned()?
        };
        if entry.runtime == PluginRuntimeKind::Host {
            let svc = self.services.lock();
            return svc.rpc.call_host_fn(fn_name, args);
        }
        if entry.runtime == PluginRuntimeKind::Amxx {
            let amxx_arc = {
                let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                core.amxx.clone()
            }?;
            let Ok(mut amxx) = amxx_arc.try_lock() else {
                return None;
            };
            let core = || self.core.lock().unwrap_or_else(|e| e.into_inner());
            core().messages.calls(AMXX);
            let answer =
                amxx.invoke_registered_native_pure(entry.owner_index, &entry.callback_name, args);
            let _ = core().messages.called();
            return answer;
        }
        if !matches!(
            entry.runtime,
            PluginRuntimeKind::Wasm | PluginRuntimeKind::Python
        ) {
            return None;
        }
        let (inst_arc, storage, fuel_budget, mut snap, call_rng_seed) = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let snap = EngineSnapshot::clone(&core.latest_snapshot);
            let seed = core.next_call_rng_seed();
            let m = core.mods.get(&entry.owner_id)?;
            if m.status != ModStatus::Active {
                return None;
            }
            (
                m.instance.clone()?,
                m.storage_cache.clone(),
                m.package.manifest.fuel_per_frame,
                snap,
                seed,
            )
        };
        refresh_snapshot_services(&mut snap, &self.services);

        // Guard against self-reentrant RPC calls without deadlocking.
        let Ok(mut inst) = inst_arc.try_lock() else {
            return None;
        };

        let mut ev = ActiveEvent::default();
        let mut i32_cursor = 0usize;
        let mut f32_cursor = 0usize;
        let mut str_cursor = 0usize;
        for v in args {
            match v {
                RpcValue::Int(n) => {
                    if i32_cursor < ev.i32_args.len() {
                        ev.i32_args[i32_cursor] = *n;
                        i32_cursor += 1;
                    }
                }
                RpcValue::Float(f) => {
                    if f32_cursor < ev.f32_args.len() {
                        ev.f32_args[f32_cursor] = *f;
                        f32_cursor += 1;
                    }
                }
                RpcValue::Str(s) => {
                    if str_cursor < ev.str_args.len() {
                        ev.str_args[str_cursor] = s.clone();
                        str_cursor += 1;
                    }
                }
                RpcValue::Bytes(b) => {
                    ev.payload = b.clone();
                }
            }
        }
        if ev.payload.is_empty() {
            // All of them in their order, as many as there are.
            let all = args.iter().filter_map(RpcValue::to_live);
            all.for_each(|x| x.encode(&mut ev.payload));
        }
        let ctx = ModExecContext {
            snapshot: &snap,
            event: &ev,
            storage: &storage,
            fuel_budget,
            live: None,
        };
        inst.set_rng_seed(call_rng_seed);
        let trigger = InvocationTrigger::Rpc {
            cb_id: entry.callback_id,
            fn_name: fn_name.to_string(),
        };
        let lock = || self.core.lock().unwrap_or_else(|e| e.into_inner());
        lock().messages.calls(&entry.owner_id);
        let before = lock().clock.begin();
        let timer = PerfTimer::start();
        let call_res = call_mod(&mut **inst, |i| i.call_rpc(entry.callback_id, &ctx));
        let elapsed_us = timer.elapsed_us();
        let from = lock().messages.called();
        let times = (before, elapsed_us);
        lock().call_ended(times, &entry.owner_id, &**inst, &trigger, snap.time_secs);
        let mem_bytes = inst.memory_bytes();
        drop(inst);
        let (rc, outcome) = match call_res {
            Ok((rc, outcome)) => (Some(rc), outcome),
            Err(err) => {
                let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                let done = callback_failed(
                    &mut core,
                    &entry.owner_id,
                    trigger,
                    &ev,
                    &snap,
                    &storage,
                    fuel_budget,
                    call_rng_seed,
                    err,
                );
                (None, done?)
            }
        };
        {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(m) = core.mods.get_mut(&entry.owner_id) {
                m.profiler.record_call(elapsed_us);
                m.last_memory_bytes = mem_bytes;
            }
            core.persist_shared_services(false);
        }
        let ret = match outcome.rpc_return_str.clone() {
            Some(s) => RpcValue::Str(s),
            None => RpcValue::Int(rc.unwrap_or(0)),
        };
        let mut se = self.side_effects.lock().unwrap_or_else(|e| e.into_inner());
        se.push(SideEffect {
            mod_id: entry.owner_id,
            outcome,
            from,
        });
        // Who calls gets no answer from a function that failed.
        rc.map(|_| ret)
    }
}

/// Bridge handed to [`AmxxRuntime`] so `.amxx` dynamic natives and `ExecuteForward` invoke
/// `.wasm` / `.py` mods hosted by [`ServerModHost`] synchronously without deadlocking.
struct HostAmxxExternalRpc {
    core: Arc<Mutex<ServerModHostCore>>,
    services: SharedPlatformServices,
    side_effects: Arc<Mutex<Vec<SideEffect>>>,
}

impl AmxxExternalRpc for HostAmxxExternalRpc {
    fn call_external_rpc(&self, fn_name: &str, args: &[RpcValue]) -> Option<RpcValue> {
        let dispatcher = HostRpcDispatcher {
            core: Arc::clone(&self.core),
            services: self.services.clone(),
            side_effects: Arc::clone(&self.side_effects),
        };
        dispatcher.call_rpc(fn_name, args)
    }

    fn emit_external_event(&self, event_name: &str, args: &[RpcValue]) {
        let subs = {
            let svc = self.services.lock();
            svc.rpc.subscribers(event_name)
        };
        if subs.is_empty() {
            return;
        }
        let mut ev = ActiveEvent::default();
        ev.str_args[0] = event_name.to_string();
        let mut i32_cursor = 0usize;
        let mut f32_cursor = 0usize;
        let mut first_str: Option<String> = None;
        for v in args {
            match v {
                RpcValue::Int(n) => {
                    if i32_cursor < ev.i32_args.len() {
                        ev.i32_args[i32_cursor] = *n;
                        i32_cursor += 1;
                    }
                }
                RpcValue::Float(f) => {
                    if f32_cursor < ev.f32_args.len() {
                        ev.f32_args[f32_cursor] = *f;
                        f32_cursor += 1;
                    }
                }
                RpcValue::Str(s) => {
                    if first_str.is_none() {
                        first_str = Some(s.clone());
                    }
                }
                RpcValue::Bytes(b) => {
                    ev.payload = b.clone();
                }
            }
        }
        if let Some(s) = first_str {
            ev.payload = s.as_bytes().to_vec();
            ev.str_args[1] = s;
        }
        let mut snap = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            EngineSnapshot::clone(&core.latest_snapshot)
        };
        refresh_snapshot_services(&mut snap, &self.services);
        for sub in subs {
            if !matches!(
                sub.runtime,
                PluginRuntimeKind::Wasm | PluginRuntimeKind::Python
            ) {
                continue;
            }
            let target = {
                let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                let seed = core.next_call_rng_seed();
                core.mods.get(&sub.owner_id).and_then(|m| {
                    if m.status != ModStatus::Active {
                        return None;
                    }
                    m.instance.clone().map(|inst| {
                        (
                            inst,
                            m.storage_cache.clone(),
                            m.package.manifest.fuel_per_frame,
                            seed,
                        )
                    })
                })
            };
            let Some((inst_arc, storage, fuel_budget, call_rng_seed)) = target else {
                continue;
            };
            let Ok(mut inst) = inst_arc.try_lock() else {
                continue;
            };
            let ctx = ModExecContext {
                snapshot: &snap,
                event: &ev,
                storage: &storage,
                fuel_budget,
                live: None,
            };
            inst.set_rng_seed(call_rng_seed);
            let trigger = InvocationTrigger::RpcEvent {
                cb_id: sub.callback_id,
                event_name: event_name.to_string(),
            };
            let lock = || self.core.lock().unwrap_or_else(|e| e.into_inner());
            lock().messages.calls(&sub.owner_id);
            let before = lock().clock.begin();
            let timer = PerfTimer::start();
            let res = call_mod(&mut **inst, |i| i.call_event(sub.callback_id, &ctx));
            let times = (before, timer.elapsed_us());
            let from = lock().messages.called();
            lock().call_ended(times, &sub.owner_id, &**inst, &trigger, snap.time_secs);
            drop(inst);
            let done = match res {
                Ok(outcome) => Some(outcome),
                Err(err) => {
                    let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                    callback_failed(
                        &mut core,
                        &sub.owner_id,
                        trigger,
                        &ev,
                        &snap,
                        &storage,
                        fuel_budget,
                        call_rng_seed,
                        err,
                    )
                }
            };
            if let Some(outcome) = done {
                let mut se = self.side_effects.lock().unwrap_or_else(|e| e.into_inner());
                se.push(SideEffect {
                    mod_id: sub.owner_id,
                    outcome,
                    from,
                });
                drop(se);
                let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                core.persist_shared_services(false);
            }
        }
    }
}

/// Coordinates sandboxed server WASM mods, hook chains, timers, storage, shared platform
/// services (`MenuManager`, `LangCatalog`, `AdminRegistry`, `NVaultStore`, `LeaderboardStore`,
/// `RpcBus`), non-blocking webhooks, and client catalogs.
pub struct ServerModHost {
    core: Arc<Mutex<ServerModHostCore>>,
}

impl Default for ServerModHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerModHost {
    /// A host that forgets what plugins store when it is dropped; a server uses
    /// [`Self::with_data_dir`].
    pub fn new() -> Self {
        Self::with_runtime(
            Box::new(WasmiRuntime::new()),
            Box::new(MemoryStorage::default()),
        )
    }

    /// A host that keeps what plugins store (`mod.storage`, vaults, leaderboards) as files in
    /// `dir`, see [`crate::DataDirStorage`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_data_dir(dir: impl Into<PathBuf>) -> Self {
        Self::with_runtime(
            Box::new(WasmiRuntime::new()),
            Box::new(crate::DataDirStorage::open(dir)),
        )
    }

    pub fn with_runtime(
        runtime: Box<dyn ModRuntime>,
        storage: Box<dyn ConfigStorage + Send>,
    ) -> Self {
        Self::with_runtime_and_services(runtime, storage, SharedPlatformServices::new())
    }

    pub fn with_runtime_and_services(
        runtime: Box<dyn ModRuntime>,
        storage: Box<dyn ConfigStorage + Send>,
        services: SharedPlatformServices,
    ) -> Self {
        let mut faults = FaultDumpStore::new();
        faults.load_from_storage(&*storage);
        let (nv_rev, lb_rev) = {
            let mut svc = services.lock();
            if let Err(err) = load_nvault_store(&*storage, &mut svc.nvault) {
                warn!(%err, "failed to hydrate persisted NVaultStore from storage");
            }
            if let Err(err) = load_leaderboard_store(&*storage, &mut svc.leaderboards) {
                warn!(%err, "failed to hydrate persisted LeaderboardStore from storage");
            }
            (svc.nvault.revision(), svc.leaderboards.revision())
        };
        let core = ServerModHostCore {
            runtime,
            python_runtime: None,
            mods: BTreeMap::new(),
            load_order: Vec::new(),
            hooks: HookTable::default(),
            hook_mask: Arc::default(),
            game_dirs: Vec::new(),
            map_plugins: Vec::new(),
            python_lines: PythonLines::Off,
            files: Default::default(),
            timers: Vec::new(),
            next_timer_id: 1,
            storage,
            mods_dir: None,
            configs_dir: None,
            admins_reread: false,
            custom_usermsgs: BTreeSet::new(),
            pending_client_requests: Vec::new(),
            pending_custom_weapons: Vec::new(),
            load_ops: Vec::new(),
            told: BTreeSet::new(),
            trouble: BTreeMap::new(),
            restart: BTreeSet::new(),
            init_sounds: Vec::new(),
            init_files: Vec::new(),
            places: MapPlaces::default(),
            screens: Screens::default(),
            classes: live::Classes::default(),
            watch: None,
            clock: slow::CallClock::default(),
            now_secs: 0.0,
            services,
            webhooks: WebhookClient::new(),
            rpc_side_effects: Arc::new(Mutex::new(Vec::new())),
            wasi_logs: Vec::new(),
            hook_depth: Arc::new(AtomicU8::new(0)),
            chain: 0,
            calls: 0,
            acting: None,
            late: BTreeMap::new(),
            messages: Default::default(),
            cameras: Cameras::default(),
            subjects: Vec::new(),
            map_keys: None,
            authorized: BTreeSet::new(),
            entities: SharedEntityMemory::default(),
            amxx: None,
            has_amxx: Arc::new(AtomicBool::new(false)),
            amxx_bridge: Arc::new(Mutex::new(AmxxInterceptBridge::default())),
            #[cfg(not(target_arch = "wasm32"))]
            py_watch: BTreeMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            last_autoreload_poll_secs: None,
            faults,
            latest_snapshot: Arc::default(),
            cvars: Default::default(),
            cvars_made: Default::default(),
            tracks: Default::default(),
            rng_counter: DEFAULT_RNG_SEED,
            last_persisted_nvault_rev: nv_rev,
            last_persisted_leaderboard_rev: lb_rev,
            ban_list: cs_engine::BanList::default(),
        };
        Self {
            core: Arc::new(Mutex::new(core)),
        }
    }

    /// Registers a pure-Rust Python scripting runtime (`cs-mod-py`) so `.py` plugins can be
    /// discovered, loaded, executed, and hot-reloaded seamlessly alongside `.wasm` and `.amxx`.
    pub fn set_python_runtime(&mut self, runtime: Box<dyn PythonModRuntime>) {
        let rt: Arc<dyn PythonModRuntime> = Arc::from(runtime);
        register_python_replay_runtime(Arc::clone(&rt));
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.python_runtime = Some(rt);
    }

    /// Explicitly permits outbound webhooks to connect to private/loopback/link-local IPs
    /// resolved from `host` (e.g. `"127.0.0.1"` or `"localhost"`), overriding the default
    /// post-DNS SSRF block per server-admin configuration.
    pub fn allow_private_webhook_host(&mut self, host: impl Into<String>) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.webhooks.allow_private_host(host);
    }

    /// Replaces the server-admin private/loopback webhook host allowlist.
    pub fn set_private_webhook_hosts(&mut self, hosts: Vec<String>) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.webhooks.set_private_host_allowlist(hosts);
    }

    /// What the plugin `mod_id` keeps in `mod.storage`.
    pub fn stored(&self, mod_id: &str) -> Option<BTreeMap<String, String>> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.mods.get(mod_id).map(|m| m.storage_cache.clone())
    }

    /// Writes everything the plugins keep (storage, vaults, leaderboards) and waits for it.
    pub fn flush_persistent_services(&self) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.persist_shared_services(true);
        core.storage.flush(true);
    }

    fn core(&self) -> std::sync::MutexGuard<'_, ServerModHostCore> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn hook_mask_arc(&self) -> Arc<HookMask> {
        Arc::clone(&self.core().hook_mask)
    }

    pub fn has_python_runtime(&self) -> bool {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.python_runtime.is_some()
    }

    pub fn services(&self) -> SharedPlatformServices {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.services.clone()
    }

    pub fn set_mods_dir(&mut self, dir: impl Into<PathBuf>) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.mods_dir = Some(dir.into());
    }

    /// Sets the root config directory searched by `ServerExec`'s `exec <file>.cfg`.
    pub fn set_configs_dir(&mut self, dir: impl Into<PathBuf>) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.configs_dir = Some(dir.into());
    }

    /// Returns whether `auth_id` is currently banned in the host's `ServerExec` ban list.
    pub fn is_auth_id_banned(&self, auth_id: &str, now: f64) -> bool {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.ban_list.is_id_banned(auth_id, now)
    }

    /// Returns whether an IPv4 address or peer label is banned in the host's `ServerExec` ban list.
    pub fn is_ip_str_banned(&self, ip_or_peer: &str, now: f64) -> bool {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.ban_list.prune(now);
        let trimmed = ip_or_peer.trim();
        let parsed_v4 = trimmed.parse::<std::net::Ipv4Addr>().ok();
        core.ban_list.ip_bans.iter().any(|b| {
            if let (Some((net, mask)), Some(v4)) = (b.ipv4_net, parsed_v4)
                && (u32::from(v4) & mask) == net
            {
                return true;
            }
            b.pattern == trimmed
        })
    }

    /// Returns whether `mod_id` is currently registered in the Python hot-reload file watcher.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn has_python_watch(&self, mod_id: &str) -> bool {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.py_watch.contains_key(mod_id)
    }

    /// Configures the disk directory (e.g. `logs/mod_faults`) where bounded JSON black-box
    /// crash dumps are written and ring-evicted (`<= 32` dumps).
    pub fn set_fault_dump_dir(&mut self, dir: impl Into<PathBuf>) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.set_disk_dir(Some(dir.into()));
    }

    /// Returns the configured disk directory for black-box crash dumps, if any.
    pub fn fault_dump_dir(&self) -> Option<PathBuf> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.disk_dir().map(Path::to_path_buf)
    }

    /// Hydrates retained crash dumps from a disk directory (e.g. `logs/mod_faults`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_fault_dumps_from_dir(&mut self, dir: &Path) -> Result<usize, String> {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.load_from_dir(dir)
    }

    /// Lists retained black-box fault dump summaries ordered newest-first (`<= 32` entries).
    pub fn list_faults(&self) -> Vec<FaultSummary> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.list_faults()
    }

    /// Serializes [`list_faults`](Self::list_faults) as JSON for `GET /api/mods/faults`.
    pub fn list_faults_json(&self) -> String {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.list_faults_json()
    }

    /// Returns the exact bounded JSON payload for dump `id` (`<id>` or `<id>.json`).
    pub fn get_fault_json(&self, id: &str) -> Option<String> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.get_fault_json(id).map(str::to_string)
    }

    /// Returns a parsed clone of fault dump `id` (`<id>` or `<id>.json`).
    pub fn get_fault(&self, id: &str) -> Option<ModFaultDump> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.get_fault(id).cloned()
    }

    /// Returns the most recently captured [`ModFaultDump`], if any.
    pub fn latest_fault(&self) -> Option<ModFaultDump> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.faults.latest().cloned()
    }

    /// Clears all retained fault dumps from memory, storage, and configured disk directory.
    pub fn clear_faults(&mut self) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let ServerModHostCore {
            faults, storage, ..
        } = &mut *core;
        faults.clear(Some(&mut **storage));
    }

    /// Records an externally produced fault dump (e.g. from `.py` or `.amxx` runtimes) into the
    /// unified bounded ring buffer and persistence backend.
    pub fn record_external_fault(&mut self, dump: ModFaultDump) -> FaultSummary {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let ServerModHostCore {
            faults, storage, ..
        } = &mut *core;
        faults.record(dump, Some(&mut **storage))
    }

    /// Loads `configs/lang/*.toml` + `data/lang/*.txt` and `configs/admins.toml` + `users.ini`
    /// rooted at `base_dir`.
    pub fn load_configs_dir(&mut self, base_dir: impl Into<PathBuf>) -> (usize, usize) {
        let dir = base_dir.into();
        let (services, amxx_opt) = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.configs_dir = Some(dir.clone());
            core.admins_reread = true;
            (core.services.clone(), core.amxx.clone())
        };
        let lang_dirs = [
            dir.join("configs").join("lang"),
            dir.join("lang"),
            dir.join("data").join("lang"),
            dir.join("addons").join("amxmodx").join("data").join("lang"),
        ];
        if let Some(amxx_arc) = amxx_opt {
            let mut amxx = amxx_arc.lock().unwrap_or_else(|e| e.into_inner());
            for ld in &lang_dirs {
                amxx.add_lang_search_dir(ld);
            }
        }
        let mut svc = services.lock();
        let mut lang_entries = 0usize;
        for ld in &lang_dirs {
            lang_entries += load_lang_dir(&mut svc.lang, ld);
        }
        let load = |admins: &mut crate::admins::AdminRegistry| load_admins_from_dir(admins, &dir);
        let admin_entries = svc.admins.reload_files(load);
        (lang_entries, admin_entries)
    }

    fn ensure_amxx(&self) -> Arc<Mutex<AmxxRuntime>> {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref existing) = core.amxx {
            return Arc::clone(existing);
        }
        let mut rt = AmxxRuntime::with_services(core.services.clone());
        rt.state.entities = Arc::clone(&core.entities);
        rt.set_external_rpc(Arc::new(HostAmxxExternalRpc {
            core: Arc::clone(&self.core),
            services: core.services.clone(),
            side_effects: Arc::clone(&core.rpc_side_effects),
        }));
        if let Some(ref cfg_dir) = core.configs_dir {
            rt.add_lang_search_dir(cfg_dir.join("configs").join("lang"));
            rt.add_lang_search_dir(cfg_dir.join("lang"));
            rt.add_lang_search_dir(cfg_dir.join("data").join("lang"));
            rt.add_lang_search_dir(
                cfg_dir
                    .join("addons")
                    .join("amxmodx")
                    .join("data")
                    .join("lang"),
            );
        }
        let arc = Arc::new(Mutex::new(rt));
        core.amxx = Some(Arc::clone(&arc));
        {
            let mut bridge = core.amxx_bridge.lock().unwrap_or_else(|e| e.into_inner());
            bridge.amxx = Some(Arc::clone(&arc));
        }
        core.has_amxx.store(true, Ordering::Release);
        arc
    }

    /// Loads one `.amxx` plugin into the unified runtime sharing `SharedPlatformServices`,
    /// `MenuManager`, `LangCatalog`, `AdminRegistry`, `NVaultStore`, `LeaderboardStore`, and `RpcBus`.
    pub fn load_amxx_plugin(
        &mut self,
        name: impl Into<String>,
        bytes: &[u8],
    ) -> Result<usize, cs_amxx::AmxError> {
        let amxx_arc = self.ensure_amxx();
        let mut amxx = amxx_arc.lock().unwrap_or_else(|e| e.into_inner());
        amxx.load_plugin(name, bytes)
    }

    /// Loads a batch of `(name, bytes)` `.amxx` plugins into the unified runtime.
    pub fn load_amxx_plugins(&mut self, plugins: Vec<(String, Vec<u8>)>) {
        if plugins.is_empty() {
            return;
        }
        let amxx_arc = self.ensure_amxx();
        let mut amxx = amxx_arc.lock().unwrap_or_else(|e| e.into_inner());
        amxx.load_plugins(plugins);
    }

    /// Where plugins with the permission `files` keep files of their own, each in a folder with its
    /// id. Without it they have none.
    pub fn set_files_dir(&mut self, dir: impl Into<PathBuf>) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.files.set_root(dir.into());
    }

    /// The game's own folders (`cstrike`, `valve`) for [`load_amxx_dir`](Self::load_amxx_dir).
    pub fn set_game_dirs(&mut self, dirs: Vec<PathBuf>) {
        self.core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .game_dirs = dirs;
    }

    /// Uses a complete AMX Mod X folder (`addons/amxmodx`) as the original does: the plugins of
    /// its `plugins.ini`, its configuration, dictionaries and logs. `game` are the folders of the
    /// game's own files, which plugins may read. Returns how many plugins the list names.
    pub fn load_amxx_install(&mut self, dir: &Path, game: Vec<PathBuf>) -> usize {
        let amxx_arc = self.ensure_amxx();
        let mut amxx = amxx_arc.lock().unwrap_or_else(|e| e.into_inner());
        let mut fs = cs_amxx::AmxxFs::from_base(dir);
        fs.read_only = game;
        amxx.set_install(fs)
    }

    /// Scans `dir` for `.amxx` / `.amx` plugins in lexicographical order and loads them into the
    /// unified runtime.
    pub fn load_amxx_dir(&mut self, dir: &Path) -> Result<usize, String> {
        if AmxxRuntime::is_install(dir) {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let game = core.game_dirs.clone();
            drop(core);
            return Ok(self.load_amxx_install(dir, game));
        }
        let entries = std::fs::read_dir(dir)
            .map_err(|e| format!("failed to scan amxx dir `{}`: {e}", dir.display()))?;
        let mut paths = Vec::new();
        for entry in entries {
            let entry =
                entry.map_err(|e| format!("failed to read amxx dir `{}`: {e}", dir.display()))?;
            let path = entry.path();
            let is_amxx = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("amxx") || e.eq_ignore_ascii_case("amx"));
            if path.is_file() && is_amxx {
                paths.push(path);
            }
        }
        paths.sort();
        let mut batch = Vec::with_capacity(paths.len());
        for path in paths {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("plugin.amxx")
                .to_string();
            let bytes = std::fs::read(&path)
                .map_err(|e| format!("failed to read AMXX plugin `{}`: {e}", path.display()))?;
            batch.push((name, bytes));
        }
        let count = batch.len();
        self.load_amxx_plugins(batch);
        Ok(count)
    }

    /// Parses a `configs/plugins.toml` manifest and loads declared WASM/package mods, `.amxx`
    /// plugins, localization catalogs, and admin registries into this unified [`ServerModHost`].
    /// Returns `(wasm_mods_loaded, amxx_plugins_loaded)`.
    pub fn load_plugins_toml(&mut self, path: &Path) -> Result<(usize, usize), String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read `{}`: {e}", path.display()))?;
        let toml_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let _ = self.load_configs_dir(toml_dir);
        if toml_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("configs"))
            && let Some(parent) = toml_dir.parent()
        {
            let _ = self.load_configs_dir(parent);
        }

        let cfg = parse_plugins_toml(&raw);
        if let Some(ref extra_cfg) = cfg.configs_dir {
            let _ = self.load_configs_dir(resolve_rel(toml_dir, extra_cfg));
        }

        let mut wasm_count = 0usize;
        let mut amxx_count = 0usize;

        if let Some(ref mods_dir) = cfg.mods_dir {
            let resolved = resolve_rel(toml_dir, mods_dir);
            if resolved.is_dir() {
                wasm_count += self
                    .load_dir_skip_gamemodes(&resolved)
                    .map_err(|e| format!("plugins.toml mods_dir `{}`: {e}", resolved.display()))?;
            }
        }
        if let Some(ref amxx_dir) = cfg.amxx_dir {
            let resolved = resolve_rel(toml_dir, amxx_dir);
            if resolved.is_dir() {
                amxx_count += self.load_amxx_dir(&resolved)?;
            }
        }

        // Track paths mapped from `[native].enabled` so we deduplicate with explicit `mods = [...]`
        // entries and degrade gracefully when optional native bundles aren't staged next to an
        // isolated imported `configs/plugins.toml`.
        let native_mapped: BTreeSet<String> = cfg
            .native_enabled
            .iter()
            .map(|n| crate::amxx_import::native_mod_rel_path(n))
            .collect();
        let mut combined_entries: Vec<(String, bool)> = Vec::new();
        let mut seen_entries: BTreeSet<String> = BTreeSet::new();
        for entry_path in cfg.mod_entries {
            let is_native = native_mapped.contains(&entry_path);
            if seen_entries.insert(entry_path.clone()) {
                combined_entries.push((entry_path, is_native));
            }
        }
        for native_name in cfg.native_enabled {
            let mapped = crate::amxx_import::native_mod_rel_path(&native_name);
            if seen_entries.insert(mapped.clone()) {
                combined_entries.push((mapped, true));
            }
        }

        for (entry_path, is_native) in combined_entries {
            let p = resolve_rel(toml_dir, &entry_path);
            if !p.exists() && is_native {
                warn!(
                    path = %p.display(),
                    entry = %entry_path,
                    "native mod enabled in plugins.toml is not present on disk; skipping"
                );
                continue;
            }
            if let Some(kinds) = cfg.maps.get(&entry_path) {
                self.core().map_plugins.push(MapPlugin {
                    path: p,
                    kinds: kinds.clone(),
                    loaded: None,
                });
                continue;
            }
            if self.load_entry(&p)?.is_some() {
                wasm_count += 1;
            }
        }

        for entry_path in cfg.amxx_entries {
            let p = resolve_rel(toml_dir, &entry_path);
            let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("plugin.amxx")
                .to_string();
            self.load_amxx_plugin(name, &bytes)
                .map_err(|e| format!("failed to load AMXX plugin `{}`: {e}", p.display()))?;
            amxx_count += 1;
        }

        Ok((wasm_count, amxx_count))
    }

    /// Loads the plugin at `p`: a Python file, a folder or a packed plugin. Gives its id, or
    /// nothing for a Python plugin on a server without Python.
    fn load_entry(&mut self, p: &Path) -> Result<Option<String>, String> {
        let is_py = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("py"));
        let main = p.join("main.py");
        let python = if p.is_file() && is_py {
            Some(p)
        } else if p.is_dir() && !p.join("mod.toml").is_file() && main.is_file() {
            Some(main.as_path())
        } else {
            None
        };
        if let Some(file) = python {
            if self.core().python_runtime.is_none() {
                warn!(
                    path = %p.display(),
                    "Python plugin of plugins.toml left out: built without --features mod-py"
                );
                return Ok(None);
            }
            return self.load_python_file(file).map(Some);
        }
        let pkg = if p.is_dir() {
            crate::package::load_package_dir(p).map_err(|e| e.to_string())?
        } else {
            let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
            crate::package::load_package_csmod(&bytes, Some(p.to_path_buf()))
                .map_err(|e| e.to_string())?
        };
        let id = pkg.manifest.id.clone();
        self.load_package(pkg)?;
        Ok(Some(id))
    }

    /// Loads the plugins that `plugins.toml` wants on this kind of map only (`maps = ["kz"]`), and
    /// unloads those that belong to another kind. A plugin with an error is named in the log and
    /// the map starts without it.
    fn load_for_map(&mut self, map: &str) {
        let kind = cs_engine::cfgexec::map_kind(map).unwrap_or_default();
        let mut plugins = std::mem::take(&mut self.core().map_plugins);
        for plugin in &mut plugins {
            let wanted = plugin.kinds.iter().any(|k| k.eq_ignore_ascii_case(&kind));
            if !wanted {
                if let Some(id) = plugin.loaded.take() {
                    self.unload_mod(&id);
                    tracing::info!("plugin {id} is not for {map}: unloaded");
                }
            } else if plugin.loaded.is_none() {
                match self.load_entry(&plugin.path) {
                    Ok(Some(id)) => {
                        tracing::info!("plugin {id} loaded for {map}");
                        plugin.loaded = Some(id);
                    }
                    Ok(None) => {}
                    Err(error) => warn!(path = %plugin.path.display(), "{error}"),
                }
            }
        }
        self.core().map_plugins = plugins;
    }

    pub fn has_amxx(&self) -> bool {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.amxx.is_some()
    }

    pub fn amxx_plugin_count(&self) -> usize {
        let amxx_opt = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.amxx.clone()
        };
        amxx_opt.map_or(0, |a| {
            a.lock().unwrap_or_else(|e| e.into_inner()).plugin_count()
        })
    }

    pub fn amxx_server_prints(&self) -> Vec<String> {
        let amxx_opt = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.amxx.clone()
        };
        amxx_opt.map_or_else(Vec::new, |a| {
            a.lock()
                .unwrap_or_else(|e| e.into_inner())
                .state
                .server_prints()
                .to_vec()
        })
    }

    pub fn amxx_runtime(&self) -> Option<Arc<Mutex<AmxxRuntime>>> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.amxx.clone()
    }

    /// Returns all bundled VFS assets across currently active mod packages so servers can mount
    /// them into [`cs_vfs::Vfs`].
    #[allow(clippy::type_complexity)]
    pub fn loaded_mod_assets(&self) -> Vec<(String, Vec<(String, Vec<u8>)>)> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for id in &core.load_order {
            if let Some(m) = core.mods.get(id)
                && !m.package.assets.is_empty()
            {
                let entries = m
                    .package
                    .assets
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                out.push((m.package.manifest.id.clone(), entries));
            }
        }
        out
    }

    /// Drains captured WASI `stdout`/`stderr` log lines `(mod_id, line)`.
    pub fn take_wasi_logs(&mut self) -> Vec<(String, String)> {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut core.wasi_logs)
    }

    /// Discovers and loads all mods from `mods_dir` in dependency order (both WASM packages and
    /// standalone Python `*.py` / `<dir>/main.py` plugins when a Python runtime is attached).
    pub fn load_dir(&mut self, mods_dir: impl Into<PathBuf>) -> Result<usize, PackageError> {
        self.load_dir_inner(mods_dir.into(), false)
    }

    fn load_dir_skip_gamemodes(&mut self, mods_dir: &Path) -> Result<usize, PackageError> {
        self.load_dir_inner(mods_dir.to_path_buf(), true)
    }

    fn load_dir_inner(
        &mut self,
        dir: PathBuf,
        skip_gamemodes: bool,
    ) -> Result<usize, PackageError> {
        let py_enabled = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.mods_dir = Some(dir.clone());
            core.python_runtime.is_some()
        };
        let packages: Vec<LoadedPackage> = discover_packages(&dir)?
            .into_iter()
            .filter(|pkg| {
                if !skip_gamemodes {
                    return true;
                }
                !pkg.source_path.as_ref().is_some_and(|p| {
                    p.strip_prefix(&dir).ok().is_some_and(|rel| {
                        rel.components().any(|c| {
                            c.as_os_str()
                                .to_str()
                                .is_some_and(|s| s.eq_ignore_ascii_case("gamemodes"))
                        })
                    })
                })
            })
            .collect();
        let mut count = 0usize;
        for pkg in packages {
            if let Err(err) = self.load_package(pkg) {
                warn!("failed to load mod package: {err}");
            } else {
                count += 1;
            }
        }
        if py_enabled && dir.is_dir() {
            let mut py_paths = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if testing::is_test_file(&p) {
                        continue;
                    }
                    if p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("py"))
                    {
                        py_paths.push(p);
                    } else if p.is_dir()
                        && !p.join("mod.toml").is_file()
                        && p.join("main.py").is_file()
                    {
                        py_paths.push(p.join("main.py"));
                    }
                }
            }
            py_paths.sort();
            for py_path in py_paths {
                match self.load_python_file(&py_path) {
                    Ok(_) => count += 1,
                    Err(err) => warn!("failed to load Python mod {}: {err}", py_path.display()),
                }
            }
        }
        Ok(count)
    }

    /// Loads or hot-reloads a standalone Python 3 script directly from source text while
    /// preserving any persisted `mod.storage`.
    ///
    /// Syntax and metadata are validated BEFORE replacing any previously running instance, so a
    /// broken edit leaves the previous live plugin intact.
    pub fn load_python_source(
        &mut self,
        mod_id_fallback: &str,
        file_name: &str,
        source: &str,
        source_path: Option<PathBuf>,
    ) -> Result<String, String> {
        let manifest = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let py_rt = core
                .python_runtime
                .as_ref()
                .ok_or_else(|| "Python mod runtime is not enabled on ServerModHost".to_string())?;
            py_rt.synthesize_manifest(mod_id_fallback, file_name, source)?
        };
        let id = manifest.id.clone();
        let pkg = LoadedPackage {
            manifest,
            source_path,
            server_wasm: Some(source.as_bytes().to_vec()),
            client_wasm: None,
            client_bundle: None,
            assets: BTreeMap::new(),
        };
        self.load_package(pkg)?;
        Ok(id)
    }

    /// Reads and loads (or hot-reloads) a `.py` script from disk, synthesizing its manifest from
    /// `@mod.info(...)` (or using an adjacent `mod.toml` when loading `<dir>/main.py`).
    pub fn load_python_file(&mut self, path: &Path) -> Result<String, String> {
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("plugin.py");
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("py_plugin");
        let fallback_id = if stem.eq_ignore_ascii_case("main") {
            path.parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("py_plugin")
        } else {
            stem
        };
        let source = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read Python mod `{}`: {e}", path.display()))?;
        if stem.eq_ignore_ascii_case("main")
            && let Some(parent) = path.parent()
            && parent.join("mod.toml").is_file()
        {
            let pkg = crate::package::load_package_dir(parent).map_err(|e| e.to_string())?;
            let id = pkg.manifest.id.clone();
            // Validate syntax before replacing the running instance.
            {
                let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                let py_rt = core.python_runtime.as_ref().ok_or_else(|| {
                    "Python mod runtime is not enabled on ServerModHost".to_string()
                })?;
                let _ = py_rt.synthesize_manifest(&id, file_name, &source)?;
            }
            self.load_package(pkg)?;
            return Ok(id);
        }
        self.load_python_source(fallback_id, file_name, &source, Some(path.to_path_buf()))
    }

    fn make_rpc_dispatcher(&self) -> Arc<dyn RpcDispatcher> {
        let (services, side_effects) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            (core.services.clone(), Arc::clone(&core.rpc_side_effects))
        };
        Arc::new(HostRpcDispatcher {
            core: Arc::clone(&self.core),
            services,
            side_effects,
        })
    }

    /// Loads or replaces a single mod package (`cs_mod_init` runs immediately).
    pub fn load_package(&mut self, pkg: LoadedPackage) -> Result<(), String> {
        if pkg.manifest.id == CONSOLE_ID && self.core().python_lines != PythonLines::Off {
            return Err(format!(
                "the name `{CONSOLE_ID}` belongs to the Python lines of this server; give the \
                 plugin another id"
            ));
        }
        self.start_package(pkg)
    }

    fn start_package(&mut self, pkg: LoadedPackage) -> Result<(), String> {
        let sha256 = plugin_sha256_hex(pkg.server_wasm.as_deref());
        self.start_known(pkg, sha256)
    }

    /// Starts a package whose file has this SHA-256.
    fn start_known(&mut self, pkg: LoadedPackage, sha256: String) -> Result<(), String> {
        let started = self.start_instance(pkg, sha256);
        self.core().forget_compiled();
        started
    }

    /// Refuses a plugin whose id another file has. The two would have one folder and one store,
    /// and only one of them would run.
    fn id_is_free(&self, pkg: &LoadedPackage) -> Result<(), String> {
        let id = &pkg.manifest.id;
        let Some(new) = &pkg.source_path else {
            return Ok(());
        };
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        // Without case, as the folders of Windows are.
        let mut there = core.mods.iter().filter(|(k, _)| k.eq_ignore_ascii_case(id));
        let taken = there.find_map(|(_, m)| {
            let old = m.package.source_path.as_ref()?;
            let same = match (old.canonicalize(), new.canonicalize()) {
                (Ok(old), Ok(new)) => old == new,
                _ => old == new,
            };
            // A file that was renamed or removed gives its id up.
            (!same && old.exists()).then_some(old)
        });
        match taken {
            Some(old) => Err(format!(
                "the plugin id `{id}` is taken by `{}`, so `{}` is not loaded: give one of them \
                 another id",
                old.display(),
                new.display()
            )),
            None => Ok(()),
        }
    }

    fn start_instance(&mut self, pkg: LoadedPackage, binary_sha256: String) -> Result<(), String> {
        self.id_is_free(&pkg)?;
        let id = pkg.manifest.id.clone();
        if id.eq_ignore_ascii_case(crate::OWN_MODELS_ID) {
            return Err(format!(
                "the name `{id}` belongs to the models of the server; give the plugin another id"
            ));
        }
        let is_py = is_python_manifest(&pkg.manifest);
        let rpc_dispatcher = self.make_rpc_dispatcher();
        if let Some(texts) = crate::package::texts(&pkg) {
            self.services().lock().lang.load_toml_str(&texts);
        }

        // Compile/instantiate before tearing down any existing live instance so broken reloads
        // cannot knock out an active plugin.
        let mut instance = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            match &pkg.server_wasm {
                Some(payload) => {
                    let mut boxed = if is_py {
                        let py_rt = core.python_runtime.as_ref().ok_or_else(|| {
                            format!("cannot load Python mod `{id}`: Python runtime is not enabled")
                        })?;
                        py_rt
                            .instantiate(
                                &id,
                                payload,
                                pkg.manifest.permissions,
                                pkg.manifest.max_memory_bytes,
                            )
                            .map_err(|e| e.to_string())?
                    } else {
                        core.runtime
                            .instantiate_known(
                                &binary_sha256,
                                &id,
                                payload,
                                pkg.manifest.permissions,
                                pkg.manifest.max_memory_bytes,
                            )
                            .map_err(|e| e.to_string())?
                    };
                    boxed.configure_v2(
                        core.services.clone(),
                        pkg.manifest.http_hosts.clone(),
                        Some(Arc::clone(&rpc_dispatcher)),
                    );
                    Some(boxed)
                }
                None => None,
            }
        };

        unload_mod_core(&mut self.core(), &id);

        let (storage_cache, services, mut init_snap, init_rng_seed) = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            for um in &pkg.manifest.custom_usermsgs {
                core.custom_usermsgs.insert(um.clone());
            }

            let mut storage_cache = BTreeMap::new();
            let index_key = format!("mod:{id}:__keys");
            if let Some(key_list) = core.storage.load(&index_key) {
                for k in key_list.lines().filter(|l| !l.is_empty()) {
                    let full = format!("mod:{id}:{k}");
                    if let Some(val) = core.storage.load(&full) {
                        storage_cache.insert(k.to_string(), val);
                    }
                }
            }
            let snap = EngineSnapshot::clone(&core.latest_snapshot);
            let seed = core.next_call_rng_seed();
            (storage_cache, core.services.clone(), snap, seed)
        };
        refresh_snapshot_services(&mut init_snap, &services);

        let display_language = detect_display_language(&pkg);
        let mut init_outcome = ModCallOutcome::default();
        let mut init_profiler = PluginProfiler::default();
        let mut init_mem_bytes = instance.as_ref().map_or(0, |i| i.memory_bytes());

        if let Some(ref mut inst) = instance {
            let mut ev = ActiveEvent::default();
            ev.str_args[0] = init_snap.map_name.clone();
            let fuel_budget = pkg.manifest.fuel_per_frame;
            let ctx = ModExecContext {
                snapshot: &init_snap,
                event: &ev,
                storage: &storage_cache,
                fuel_budget,
                live: None,
            };
            inst.set_rng_seed(init_rng_seed);
            let timer = PerfTimer::start();
            match catch_mod_call(|| inst.call_init(&ctx)) {
                Ok(out) => {
                    init_profiler.record_call(timer.elapsed_us());
                    init_mem_bytes = inst.memory_bytes();
                    init_outcome = out;
                }
                Err(err) => {
                    let msg = err.to_string();
                    let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                    let storage_snap = storage_cache.clone();
                    init_profiler.record_call(timer.elapsed_us());
                    core.mods.insert(
                        id.clone(),
                        HostedMod {
                            package: pkg,
                            binary_sha256,
                            display_language,
                            instance: None,
                            status: ModStatus::Faulted(msg.clone()),
                            storage_cache,
                            registered_commands: BTreeSet::new(),
                            total_fuel_used: 0,
                            last_memory_bytes: init_mem_bytes,
                            profiler: init_profiler,
                        },
                    );
                    core.load_order.push(id.clone());
                    warn!("[{id}] does not start:\n{msg}");
                    record_fault(
                        &mut core,
                        &id,
                        InvocationTrigger::Init,
                        &ev,
                        &init_snap,
                        &storage_snap,
                        fuel_budget,
                        init_rng_seed,
                        msg.clone(),
                    );
                    fault_mod_core(&mut core, &id, msg.clone());
                    return Err(msg);
                }
            }
        }

        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.init_sounds.retain(|(owner, _)| *owner != id);
        core.init_files.retain(|(owner, _)| *owner != id);
        core.register_hooks(&id, &init_outcome.hooks_registered);
        if !pkg.manifest.permissions.contains(Permission::Messages)
            && (init_outcome.hooks_registered.iter()).any(|h| h.hook == HookId::UserMessage)
        {
            warn!("[{id}] asks for `user_message` without the permission `messages`");
        }
        let mut registered_commands = BTreeSet::new();
        let mut load_ops = Vec::new();
        for op in std::mem::take(&mut init_outcome.ops) {
            live::messages::note_wanted(&mut core.hooks, &id, &op);
            match op {
                EngineOp::RegisterCommand { name } => {
                    registered_commands.insert(name);
                }
                EngineOp::RegisterCustomWeapon(spec) => {
                    core.pending_custom_weapons.push(spec);
                }
                EngineOp::PrecacheSound { sample } => {
                    core.init_sounds.push((id.clone(), sample));
                }
                EngineOp::PrecacheFile(file) => core.init_files.push((id.clone(), file)),
                op => load_ops.push(op),
            }
        }
        core.load_ops.retain(|(owner, _)| *owner != id);
        core.faults.forget_notes(&id);
        if !load_ops.is_empty() {
            core.load_ops.push((id.clone(), load_ops));
        }
        core.told.retain(|(owner, _)| *owner != id);
        core.keep_logs(&id, &init_outcome.wasi_logs);

        #[cfg(not(target_arch = "wasm32"))]
        if is_py && let Some(py_path) = resolve_python_watch_path(&pkg) {
            let (mtime, len) = py_file_stamp(&py_path);
            core.py_watch.insert(id.clone(), (py_path, mtime, len));
        }

        let _ = services;
        core.mods.insert(
            id.clone(),
            HostedMod {
                package: pkg,
                binary_sha256,
                display_language,
                instance: instance.map(|i| Arc::new(Mutex::new(i))),
                status: ModStatus::Active,
                storage_cache,
                registered_commands,
                total_fuel_used: init_outcome.fuel_used,
                last_memory_bytes: init_mem_bytes,
                profiler: init_profiler,
            },
        );
        core.load_order.push(id.clone());
        core.sync_hook_mask();
        let now = core.now_secs;
        schedule_timers_core(&mut core, &id, now, &init_outcome);
        persist_storage_writes_core(&mut core, &id, &init_outcome.storage_writes);
        core.persist_shared_services(false);
        Ok(())
    }

    /// Pauses an active mod (WASM, Python, or AMXX) without losing its loaded state.
    pub fn pause_mod(&mut self, mod_id: &str) -> bool {
        let amxx_opt = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if core.mods.contains_key(mod_id) {
                return live::pause(&mut core, mod_id);
            }
            core.amxx.clone()
        };
        amxx_opt.is_some_and(|a| {
            a.lock()
                .unwrap_or_else(|e| e.into_inner())
                .pause_plugin(mod_id)
        })
    }

    /// Resumes a paused mod (WASM, Python, or AMXX).
    pub fn unpause_mod(&mut self, mod_id: &str) -> bool {
        let amxx_opt = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if core.mods.contains_key(mod_id) {
                return live::unpause(&mut core, mod_id);
            }
            core.amxx.clone()
        };
        amxx_opt.is_some_and(|a| {
            a.lock()
                .unwrap_or_else(|e| e.into_inner())
                .unpause_plugin(mod_id)
        })
    }

    /// Starts the plugins again that broke in the last frame, and names the errors that were left
    /// out of the log.
    pub fn restart_broken(&mut self, now: f64) {
        let broken: Vec<_> = {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if core.trouble.is_empty() {
                return;
            }
            tell_left_out(&mut core, now);
            let ids = std::mem::take(&mut core.restart);
            let mut parts = |id: String| {
                let broken = core.mods.get(&id)?;
                let (package, sha256) = (broken.package.clone(), broken.binary_sha256.clone());
                let trouble = core.trouble.remove(&id)?;
                Some((id, package, sha256, trouble))
            };
            ids.into_iter().filter_map(&mut parts).collect()
        };
        for (id, package, sha256, trouble) in broken {
            if let Err(err) = self.start_known(package, sha256) {
                warn!("[{id}] stopped, starting it again failed: {err}");
                continue;
            }
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.trouble.insert(id, trouble);
        }
    }

    pub fn unload_mod(&mut self, mod_id: &str) -> bool {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let known = unload_mod_core(&mut core, mod_id);
        core.forget_compiled();
        known
    }

    /// Hot-reloads one mod from disk (`source_path` or `<mods_dir>/<id>`).
    pub fn reload_mod(&mut self, mod_id: &str) -> Result<(), String> {
        if mod_id == CONSOLE_ID && self.core().python_lines != PythonLines::Off {
            return self.start_console();
        }
        let src = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.mods
                .get(mod_id)
                .and_then(|m| m.package.source_path.clone())
                .or_else(|| core.mods_dir.as_ref().map(|d| d.join(mod_id)))
                .ok_or_else(|| format!("unknown source path for mod `{mod_id}`"))?
        };

        if src.is_file()
            && src
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("py"))
        {
            return self.load_python_file(&src).map(|_| ());
        }
        if src.is_dir() && !src.join("mod.toml").is_file() && src.join("main.py").is_file() {
            return self.load_python_file(&src.join("main.py")).map(|_| ());
        }

        let pkg = if src.is_dir() {
            crate::package::load_package_dir(&src).map_err(|e| e.to_string())?
        } else {
            let bytes = std::fs::read(&src).map_err(|e| format!("{}: {e}", src.display()))?;
            crate::package::load_package_csmod(&bytes, Some(src)).map_err(|e| e.to_string())?
        };
        self.load_package(pkg)
    }

    /// Hot-reloads every currently loaded mod that has a known disk source path.
    pub fn reload_all_mods(&mut self) -> Vec<(String, Result<(), String>)> {
        let ids: Vec<String> = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.load_order.clone()
        };
        let mut results = Vec::with_capacity(ids.len());
        for id in ids {
            let res = self.reload_mod(&id);
            results.push((id, res));
        }
        results
    }

    /// Hot-reloads any Python script mod backed by `path` (or loads it if newly created).
    pub fn reload_by_source_path(&mut self, path: &Path) -> Result<Option<String>, String> {
        let is_py = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("py"));
        if !is_py {
            return Ok(None);
        }
        let id = self.load_python_file(path)?;
        Ok(Some(id))
    }

    /// Re-reads `configs/lang/*.toml` and `configs/admins.toml` from the configured base dir.
    pub fn reload_configs(&mut self) -> (usize, usize) {
        let dir = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.configs_dir
                .clone()
                .unwrap_or_else(|| PathBuf::from("."))
        };
        self.load_configs_dir(dir)
    }

    pub fn mods_dir(&self) -> Option<PathBuf> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.mods_dir.clone()
    }

    pub fn configs_dir(&self) -> Option<PathBuf> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.configs_dir.clone()
    }

    /// Polls watched `.py` plugin files for `mtime`/size changes (at most once per `1.0 s` unless
    /// `force == true`) and hot-reloads any modified scripts while preserving `mod.storage`.
    pub fn poll_autoreload(
        &mut self,
        now_secs: f64,
        force: bool,
    ) -> Vec<(String, Result<(), String>)> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (now_secs, force);
            Vec::new()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let changed: Vec<(String, PathBuf)> = {
                let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                if core.py_watch.is_empty() {
                    return Vec::new();
                }
                if !force
                    && let Some(prev) = core.last_autoreload_poll_secs
                    && now_secs >= prev
                    && (now_secs - prev) < 1.0
                {
                    return Vec::new();
                }
                core.last_autoreload_poll_secs = Some(now_secs);
                let mut dirty = Vec::new();
                for (mod_id, (path, last_mtime, last_len)) in &mut core.py_watch {
                    let (mtime, len) = py_file_stamp(path);
                    if mtime != *last_mtime || len != *last_len {
                        *last_mtime = mtime;
                        *last_len = len;
                        dirty.push((mod_id.clone(), path.clone()));
                    }
                }
                dirty
            };
            let mut results = Vec::with_capacity(changed.len());
            for (mod_id, path) in changed {
                let res = self.load_python_file(&path).map(|_| ());
                results.push((mod_id, res));
            }
            results
        }
    }

    /// What the mods last read of the game.
    pub fn latest_snapshot(&self) -> Arc<EngineSnapshot> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(&core.latest_snapshot)
    }

    pub fn list_mods(&self) -> Vec<ModInfo> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.load_order
            .iter()
            .filter_map(|id| core.mods.get(id))
            .map(|m| ModInfo {
                id: m.package.manifest.id.clone(),
                version: m.package.manifest.version.clone(),
                status: m.status.clone(),
                total_fuel_used: m.total_fuel_used,
            })
            .collect()
    }

    /// Unified ResMon metrics across all loaded `.wasm`, `.py`, and `.amxx` plugins.
    pub fn resmon_snapshot(&self) -> Vec<PluginResmon> {
        let (mut rows, amxx_opt) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let mut rows = Vec::with_capacity(core.load_order.len());
            for id in &core.load_order {
                let Some(m) = core.mods.get(id) else {
                    continue;
                };
                let mem = m
                    .instance
                    .as_ref()
                    .and_then(|arc| arc.try_lock().ok().map(|i| i.memory_bytes()))
                    .unwrap_or(m.last_memory_bytes);
                rows.push(PluginResmon {
                    id: m.package.manifest.id.clone(),
                    version: m.package.manifest.version.clone(),
                    language: m.display_language.clone(),
                    status: m.status.label(),
                    enabled: m.status == ModStatus::Active,
                    avg_us_per_tick: m.profiler.avg_us(),
                    p99_us_per_tick: m.profiler.p99_us(),
                    max_us: m.profiler.max_us,
                    fuel_used: m.total_fuel_used,
                    memory_bytes: mem,
                    hook_calls: m.profiler.hook_calls,
                    fault_count: m.profiler.fault_count,
                    source_path: m
                        .package
                        .source_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().replace('\\', "/")),
                });
            }
            (rows, core.amxx.clone())
        };
        if let Some(amxx_arc) = amxx_opt {
            let amxx = amxx_arc.lock().unwrap_or_else(|e| e.into_inner());
            for p in amxx.plugin_resmon() {
                let (status_str, enabled) = match p.status {
                    cs_amxx::PluginStatus::Running => ("Active".to_string(), true),
                    cs_amxx::PluginStatus::Paused => ("Paused".to_string(), false),
                    cs_amxx::PluginStatus::Stopped => ("Unloaded".to_string(), false),
                    cs_amxx::PluginStatus::BadLoad(ref err)
                    | cs_amxx::PluginStatus::Failed(ref err) => (format!("Faulted({err})"), false),
                };
                rows.push(PluginResmon {
                    id: p.name,
                    version: p.version,
                    language: "AMXX".to_string(),
                    status: status_str,
                    enabled,
                    avg_us_per_tick: p.avg_us_per_tick,
                    p99_us_per_tick: p.p99_us_per_tick,
                    max_us: p.max_us,
                    fuel_used: p.fuel_used,
                    memory_bytes: p.memory_bytes,
                    hook_calls: p.hook_calls,
                    fault_count: p.fault_count,
                    source_path: None,
                });
            }
        }
        rows
    }

    /// Formats the unified `mod_list` / `amx_plugins` console table.
    pub fn list_plugins_table(&self) -> String {
        let rows = self.resmon_snapshot();
        if rows.is_empty() {
            return "no mods loaded\n".to_string();
        }
        let mut out = String::new();
        out.push_str(&format!(
            "{:<22} {:<10} {:<9} {:<10} {:>11} {:>8}\n",
            "ID", "LANGUAGE", "VERSION", "STATUS", "AVG us/tick", "MEM KB"
        ));
        for r in &rows {
            let status_short = if r.status.starts_with("Faulted(") {
                "Faulted"
            } else {
                r.status.as_str()
            };
            let mem_kb = r.memory_bytes as f64 / 1024.0;
            out.push_str(&format!(
                "{:<22} {:<10} {:<9} {:<10} {:>11.1} {:>8.1}\n",
                r.id, r.language, r.version, status_short, r.avg_us_per_tick, mem_kb
            ));
        }
        let amxx_n = rows.iter().filter(|r| r.language == "AMXX").count();
        if amxx_n > 0 {
            out.push_str(&format!(
                "{} plugins loaded (amxx plugins loaded: {amxx_n})\n",
                rows.len()
            ));
        } else {
            out.push_str(&format!("{} plugins loaded\n", rows.len()));
        }
        out
    }

    /// Formats the live `mod_stats` (`resmon`) console table sorted descending by CPU time.
    pub fn format_resmon_table(&self) -> String {
        let mut rows = self.resmon_snapshot();
        if rows.is_empty() {
            return "no mods loaded\n".to_string();
        }
        rows.sort_by(|a, b| {
            b.avg_us_per_tick
                .total_cmp(&a.avg_us_per_tick)
                .then_with(|| b.max_us.cmp(&a.max_us))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut out = String::new();
        out.push_str(&format!(
            "{:<22} {:<10} {:>8} {:>8} {:>8} {:>10} {:>8} {:>7} {:>6} {}\n",
            "PLUGIN",
            "LANG",
            "AVG us",
            "P99 us",
            "MAX us",
            "FUEL",
            "MEM KB",
            "CALLS",
            "FAULTS",
            "STATUS"
        ));
        for r in &rows {
            let mem_kb = r.memory_bytes as f64 / 1024.0;
            out.push_str(&format!(
                "{:<22} {:<10} {:>8.1} {:>8} {:>8} {:>10} {:>8.1} {:>7} {:>6} {}\n",
                r.id,
                r.language,
                r.avg_us_per_tick,
                r.p99_us_per_tick,
                r.max_us,
                r.fuel_used,
                mem_kb,
                r.hook_calls,
                r.fault_count,
                r.status
            ));
        }
        out
    }

    pub fn declared_custom_usermsgs(&self) -> Vec<String> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.custom_usermsgs.iter().cloned().collect()
    }

    /// Ordered client-downloadable mod packages (those with client WASM).
    pub fn client_catalog(&self) -> Vec<(ClientModEntry, Vec<u8>)> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for id in &core.load_order {
            let Some(m) = core.mods.get(id) else {
                continue;
            };
            if m.status != ModStatus::Active {
                continue;
            }
            if let Some((ref bundle, ref sha)) = m.package.client_bundle {
                out.push((
                    ClientModEntry {
                        id: m.package.manifest.id.clone(),
                        version: m.package.manifest.version.clone(),
                        sha256_hex: sha.clone(),
                        byte_len: bundle.len() as u32,
                        permissions_mask: m.package.manifest.permissions.bits(),
                    },
                    bundle.clone(),
                ));
            }
        }
        out
    }

    /// Dispatches a hook chain (`HookId`, `HookPhase`), replaying queued `EngineOp`s cleanly.
    pub fn dispatch_hook(
        &mut self,
        eng: &mut EngineApi<'_>,
        hook: HookId,
        phase: HookPhase,
        event: &ActiveEvent,
    ) -> HookDispatchResult {
        dispatch_hook_core(&self.core, None, eng, hook, phase, event)
    }

    pub fn dispatch_hook_with_game(
        &mut self,
        game: Option<&mut GameState>,
        eng: &mut EngineApi<'_>,
        hook: HookId,
        phase: HookPhase,
        event: &ActiveEvent,
    ) -> HookDispatchResult {
        dispatch_hook_core(&self.core, game, eng, hook, phase, event)
    }

    pub fn tick_timers(&mut self, eng: &mut EngineApi<'_>) {
        tick_timers_core(&self.core, None, eng);
    }

    pub fn tick_timers_with_game(&mut self, game: Option<&mut GameState>, eng: &mut EngineApi<'_>) {
        tick_timers_core(&self.core, game, eng);
    }

    pub fn poll_webhooks_with_game(
        &mut self,
        game: Option<&mut GameState>,
        eng: &mut EngineApi<'_>,
    ) {
        poll_webhooks_core(&self.core, game, eng);
    }

    fn core_arc(&self) -> Arc<Mutex<ServerModHostCore>> {
        Arc::clone(&self.core)
    }
}

fn persist_storage_writes_core(
    core: &mut ServerModHostCore,
    mod_id: &str,
    writes: &[(String, Option<String>)],
) {
    if writes.is_empty() {
        return;
    }
    let Some(m) = core.mods.get_mut(mod_id) else {
        return;
    };
    for (k, val_opt) in writes {
        if !is_storage_key(k) {
            if core.told.insert((mod_id.to_string(), "storage key")) {
                warn!(
                    "[{mod_id}] cannot store {k:?}: a key has 1 to 128 bytes without control \
                     characters"
                );
            }
            continue;
        }
        let full = format!("mod:{mod_id}:{k}");
        match val_opt {
            Some(v) => {
                if let Err(err) = core.storage.save(&full, v)
                    && core.told.insert((mod_id.to_string(), "storage"))
                {
                    warn!("[{mod_id}] storage key `{k}` is not kept: {err}");
                }
                m.storage_cache.insert(k.clone(), v.clone());
            }
            None => {
                m.storage_cache.remove(k);
                let _ = core.storage.remove(&full);
            }
        }
    }
    let index_val: String = m
        .storage_cache
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let _ = core
        .storage
        .save(&format!("mod:{mod_id}:__keys"), &index_val);
}

fn schedule_timers_core(
    core: &mut ServerModHostCore,
    mod_id: &str,
    now_secs: f64,
    out: &ModCallOutcome,
) {
    if !out.cancel_timers.is_empty() {
        core.timers
            .retain(|t| !(t.mod_id == mod_id && out.cancel_timers.contains(&t.local_id)));
    }
    for req in &out.timers {
        if out.cancel_timers.contains(&req.local_id) {
            continue;
        }
        if core.timers.len() >= 256 {
            if core.told.insert((mod_id.to_string(), "timers")) {
                warn!("[{mod_id}] a timer is not started: all plugins together have 256 already");
            }
            break;
        }
        let delay = (f64::from(req.delay_ms) / 1000.0).max(0.001);
        let id = core.next_timer_id;
        core.next_timer_id = core.next_timer_id.wrapping_add(1).max(1);
        let local_id = if req.local_id != 0 { req.local_id } else { id };
        core.timers.push(ServerTimer {
            id,
            local_id,
            mod_id: mod_id.to_string(),
            due_secs: now_secs + delay,
            delay_secs: delay,
            interval_secs: req.repeat.then_some(delay),
            cb_id: req.cb_id,
            arg: req.arg,
        });
    }
}

fn unload_mod_core(core: &mut ServerModHostCore, mod_id: &str) -> bool {
    core.load_ops.retain(|(owner, _)| owner != mod_id);
    core.faults.forget_notes(mod_id);
    core.trouble.remove(mod_id);
    core.restart.remove(mod_id);
    core.late.remove(mod_id);
    core.hooks.unregister_mod(mod_id);
    core.sync_hook_mask();
    core.init_sounds.retain(|(owner, _)| owner != mod_id);
    core.init_files.retain(|(owner, _)| owner != mod_id);
    core.timers.retain(|t| t.mod_id != mod_id);
    core.cvars_made.forget(mod_id);
    core.screens.clear_mod(mod_id);
    core.classes.forget_mod(mod_id);
    core.messages.forget_mod(mod_id);
    core.load_order.retain(|id| id != mod_id);
    #[cfg(not(target_arch = "wasm32"))]
    core.py_watch.remove(mod_id);
    {
        let mut svc = core.services.lock();
        svc.menus.clear_owner(mod_id);
        svc.rpc.unregister_owner(mod_id);
    }
    if let Some(m) = core.mods.get_mut(mod_id) {
        m.instance = None;
        m.status = ModStatus::Unloaded;
        true
    } else {
        false
    }
}

/// The log names an error at one place once in this many seconds, and how many it left out.
const SAME_ERROR_EVERY: f64 = 5.0;
/// This many errors within [`ERROR_WINDOW`] seconds pause a plugin.
const MAX_ERRORS: u32 = 100;
const ERROR_WINDOW: f64 = 10.0;
/// A call that used up its fuel held the server for long: it counts as this many errors.
const FUEL_ERROR_WEIGHT: u32 = 10;
/// A module that breaks more often than this within [`RESTART_WINDOW`] seconds stays stopped.
const MAX_RESTARTS: usize = 5;
const RESTART_WINDOW: f64 = 60.0;

/// The errors of one plugin.
#[derive(Default)]
struct Trouble {
    /// Per place: when the log last named it, and how many came since.
    places: BTreeMap<String, (f64, u32)>,
    recent: VecDeque<(f64, u32)>,
    restarts: VecDeque<f64>,
}

impl Trouble {
    /// How many errors at this place the log left out until now; `None` when it leaves out this
    /// one too.
    fn tell(&mut self, place: String, now: f64) -> Option<u32> {
        if let Some((last, left_out)) = self.places.get_mut(&place)
            && (0.0..SAME_ERROR_EVERY).contains(&(now - *last))
        {
            *left_out += 1;
            return None;
        }
        Some(self.places.insert(place, (now, 0)).map_or(0, |(_, n)| n))
    }

    fn too_many(&mut self, weight: u32, now: f64) -> bool {
        self.recent.push_back((now, weight));
        // The clock starts again with every map.
        self.recent
            .retain(|(at, _)| (0.0..ERROR_WINDOW).contains(&(now - at)));
        self.recent.iter().map(|(_, weight)| weight).sum::<u32>() >= MAX_ERRORS
    }

    fn may_restart(&mut self, now: f64) -> bool {
        self.restarts
            .retain(|at| (0.0..RESTART_WINDOW).contains(&(now - at)));
        self.restarts.push_back(now);
        self.restarts.len() <= MAX_RESTARTS
    }
}

/// Where an error is: the lines of the traceback that name the code, with the kind of the error.
/// Its text may name a player or a number, and differ each time.
fn error_place(reason: &str) -> String {
    let code: Vec<&str> = reason
        .lines()
        .filter(|l| l.starts_with("  File "))
        .collect();
    if code.is_empty() {
        return reason.to_string();
    }
    let last = reason.lines().last().unwrap_or("");
    let kind = last.split(':').next().unwrap_or("");
    format!("{}\n{kind}", code.join("\n"))
}

/// How a call into a plugin failed, and what the callback did until then if the plugin can go on.
struct Failed {
    reason: String,
    done: Option<Box<ModCallOutcome>>,
}

fn call_mod<T>(
    inst: &mut dyn ModInstance,
    call: impl FnOnce(&mut dyn ModInstance) -> Result<T, crate::RuntimeError>,
) -> Result<T, Failed> {
    catch_mod_call(|| call(inst)).map_err(|err| Failed {
        reason: err.to_string(),
        done: inst.after_error().map(Box::new),
    })
}

/// A callback ended with an error: names it in the log and says what the callback did before, if
/// the plugin goes on. A module that cannot be called again is started again with the next frame.
#[allow(clippy::too_many_arguments)]
fn callback_failed(
    core: &mut ServerModHostCore,
    mod_id: &str,
    trigger: InvocationTrigger,
    event: &ActiveEvent,
    snapshot: &EngineSnapshot,
    storage_cache: &BTreeMap<String, String>,
    fuel_budget: u64,
    rng_seed: u64,
    failed: Failed,
) -> Option<ModCallOutcome> {
    let now = snapshot.time_secs;
    let Failed { reason, done } = failed;
    let spent = infer_fuel_consumed(&reason, 1) == 1;
    let weight = if spent { FUEL_ERROR_WEIGHT } else { 1 };
    let trouble = core.trouble.entry(mod_id.to_string()).or_default();
    let told = trouble.tell(error_place(&reason), now);
    let flood = done.is_some() && trouble.too_many(weight, now);
    let restart = done.is_none() && trouble.may_restart(now);
    if let Some(left_out) = told {
        let before = match left_out {
            0 => String::new(),
            n => format!(" ({n} more like it since the last line)"),
        };
        warn!("[{mod_id}] error in {}{before}:\n{reason}", trigger.label());
        record_fault(
            core,
            mod_id,
            trigger,
            event,
            snapshot,
            storage_cache,
            fuel_budget,
            rng_seed,
            reason.clone(),
        );
    }
    if done.is_none() {
        if restart {
            warn!("[{mod_id}] cannot go on after this error: it is started again");
            core.restart.insert(mod_id.to_string());
        } else {
            warn!(
                "[{mod_id}] stopped: it broke more than {MAX_RESTARTS} times in a minute; \
                 `mod_reload {mod_id}` starts it again"
            );
        }
        fault_mod_core(core, mod_id, reason);
        return None;
    }
    if let Some(m) = core.mods.get_mut(mod_id) {
        m.profiler.record_fault();
        if flood && m.status == ModStatus::Active {
            m.status = ModStatus::Paused;
            warn!(
                "[{mod_id}] paused: too many errors within {ERROR_WINDOW} seconds; \
                 `mod_reload {mod_id}` starts it again"
            );
            core.trouble.remove(mod_id);
            core.sync_hook_mask();
            core.screens.clear_mod(mod_id);
            core.classes.forget_mod(mod_id);
            core.messages.forget_mod(mod_id);
        }
    }
    done.map(|mut done| {
        done.failed = true;
        *done
    })
}

/// When a menu that is shown now for `time_sec` seconds is gone from the screen of the player, with
/// a bit of time for a key that is on its way.
fn menu_end(eng: &EngineApi<'_>, time_sec: i8) -> Option<f64> {
    const ON_ITS_WAY: f64 = 0.5;
    (time_sec > 0).then(|| eng.clock() + f64::from(time_sec) + ON_ITS_WAY)
}

/// Cuts a text after the last whole letter that the game of a player keeps, and says so.
fn fit_screen(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    eng: &EngineApi<'_>,
    mod_id: &str,
    what: &str,
    text: &mut String,
    most: usize,
) {
    if text.len() > most {
        text.truncate(text.floor_char_boundary(most));
        too_long(core_arc, eng, mod_id, what, most);
    }
}

fn too_long(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    eng: &EngineApi<'_>,
    mod_id: &str,
    what: &str,
    most: usize,
) {
    let why = format!("{what} has more than {most} bytes: players do not see its end");
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let trouble = core.trouble.entry(mod_id.to_string()).or_default();
    if trouble.tell(why.clone(), eng.clock()).is_some() {
        warn!("[{mod_id}] {why}");
    }
}

/// What a plugin asked for while it was loaded cannot be done on this map. The rest of the plugin
/// goes on; the error is in the list of the errors, and `--test-plugin` fails.
fn declaration_failed(core: &mut ServerModHostCore, mod_id: &str, now: f64, why: String) {
    let snapshot = EngineSnapshot {
        time_secs: now,
        ..EngineSnapshot::default()
    };
    let dump = fault_dump(
        core,
        mod_id,
        InvocationTrigger::Init,
        &ActiveEvent::default(),
        &snapshot,
        &BTreeMap::new(),
        0,
        0,
        why,
    );
    core.faults.note(dump);
}

/// Names the errors the log left out, once their place is quiet.
fn tell_left_out(core: &mut ServerModHostCore, now: f64) {
    for (mod_id, trouble) in &mut core.trouble {
        trouble.places.retain(|place, (last, left_out)| {
            if (0.0..SAME_ERROR_EVERY).contains(&(now - *last)) {
                return true;
            }
            if *left_out > 0 {
                warn!("[{mod_id}] {left_out} more errors like this one:\n{place}");
            }
            false
        });
    }
}

fn fault_mod_core(core: &mut ServerModHostCore, mod_id: &str, reason: String) {
    core.screens.clear_mod(mod_id);
    core.classes.forget_mod(mod_id);
    core.messages.forget_mod(mod_id);
    core.hooks.unregister_mod(mod_id);
    core.sync_hook_mask();
    core.timers.retain(|t| t.mod_id != mod_id);
    core.cvars_made.forget(mod_id);
    {
        let mut svc = core.services.lock();
        svc.menus.clear_owner(mod_id);
        svc.rpc.unregister_owner(mod_id);
    }
    if let Some(m) = core.mods.get_mut(mod_id) {
        m.profiler.record_fault();
        m.instance = None;
        m.status = ModStatus::Faulted(reason);
    }
}

/// Keeps what is needed to run the failed call again.
#[allow(clippy::too_many_arguments)]
fn record_fault(
    core: &mut ServerModHostCore,
    mod_id: &str,
    trigger: InvocationTrigger,
    event: &ActiveEvent,
    snapshot: &EngineSnapshot,
    storage_cache: &BTreeMap<String, String>,
    fuel_budget: u64,
    rng_seed: u64,
    reason: String,
) {
    let dump = fault_dump(
        core,
        mod_id,
        trigger,
        event,
        snapshot,
        storage_cache,
        fuel_budget,
        rng_seed,
        reason,
    );
    let ServerModHostCore {
        faults, storage, ..
    } = &mut *core;
    let _ = faults.record(dump, Some(&mut **storage));
}

#[allow(clippy::too_many_arguments)]
fn fault_dump(
    core: &ServerModHostCore,
    mod_id: &str,
    trigger: InvocationTrigger,
    event: &ActiveEvent,
    snapshot: &EngineSnapshot,
    storage_cache: &BTreeMap<String, String>,
    fuel_budget: u64,
    rng_seed: u64,
    reason: String,
) -> ModFaultDump {
    let timestamp_unix_ms = current_timestamp_unix_ms(snapshot.time_secs);
    let (
        version,
        language,
        source_path,
        binary_sha256,
        permissions_mask,
        http_hosts,
        max_memory_bytes,
    ) = match core.mods.get(mod_id) {
        Some(m) => (
            m.package.manifest.version.clone(),
            PluginLanguage::infer_from_entry(
                m.package.manifest.entry_server.as_deref(),
                m.package.server_wasm.is_some(),
            ),
            m.package
                .source_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            m.binary_sha256.clone(),
            m.package.manifest.permissions.bits(),
            m.package.manifest.http_hosts.clone(),
            m.package.manifest.max_memory_bytes,
        ),
        None => (
            String::new(),
            PluginLanguage::Unknown,
            None,
            String::new(),
            0,
            Vec::new(),
            cs_mod_api::DEFAULT_MEMORY_BYTES,
        ),
    };

    let fuel_consumed = infer_fuel_consumed(&reason, fuel_budget);
    let stack_trace = format_stack_trace(
        mod_id,
        language,
        &trigger,
        &reason,
        fuel_consumed,
        fuel_budget,
    );
    let dump_id = ModFaultDump::make_dump_id(timestamp_unix_ms, mod_id, &trigger);
    ModFaultDump {
        schema_version: FAULT_DUMP_SCHEMA_VERSION,
        dump_id,
        timestamp_unix_ms,
        mod_id: mod_id.to_string(),
        version,
        language,
        source_path,
        binary_sha256,
        permissions_mask,
        http_hosts,
        fuel_budget,
        max_memory_bytes,
        trigger,
        event: event.clone(),
        snapshot: snapshot.clone(),
        storage_cache: storage_cache.clone(),
        rng_seed: if rng_seed == 0 {
            DEFAULT_RNG_SEED
        } else {
            rng_seed
        },
        fuel_consumed_before_trap: fuel_consumed,
        error: reason.clone(),
        stack_trace,
        truncated: false,
    }
}

fn flush_rpc_side_effects_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let now_secs = eng.clock();
    let queued = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let side_effects = {
            let mut se = core
                .rpc_side_effects
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *se)
        };
        if side_effects.is_empty() {
            return;
        }
        let mut ops_out = Vec::new();
        for SideEffect {
            mod_id: callee_id,
            outcome: callee_out,
            from,
        } in side_effects
        {
            if let Some(m) = core.mods.get_mut(&callee_id) {
                m.total_fuel_used = m.total_fuel_used.saturating_add(callee_out.fuel_used);
            }
            core.keep_logs(&callee_id, &callee_out.wasi_logs);
            persist_storage_writes_core(&mut core, &callee_id, &callee_out.storage_writes);
            schedule_timers_core(&mut core, &callee_id, now_secs, &callee_out);
            if !callee_out.ops.is_empty() {
                ops_out.push((callee_id, callee_out.ops, from));
            }
        }
        ops_out
    };
    apply_side_ops(core_arc, game, eng, queued);
}

#[derive(Debug, Clone, Default)]
struct AmxxPlayerCache {
    money: i32,
    team: i32,
    deaths: i32,
    armor: i32,
    active_weapon: i32,
    active_clip: i32,
    active_bpammo: i32,
    has_defuse: bool,
    has_nvg: bool,
    frags: i32,
    model: String,
    model_id: i32,
}

#[derive(Debug, Clone)]
enum PendingAmxxCsOp {
    SetMoney(u8, i32, bool),
    /// Slot, team, model, whether to tell the clients.
    SetTeam(u8, i32, i32, bool),
    SetDeaths(u8, i32, bool),
    GiveItem(u8, String),
    StripWeapons(u8),
    SetArmor(u8, i32, i32),
    SetHealth(u8, f32),
    SetPevHealth(u8, f32),
    SetMaxSpeed(u8, f32),
    RoundRespawn(u8),
    SetWeaponClip(u8, u8, i32),
    SetUserBpammo(u8, u8, i32),
    SetDefuse(u8, bool),
    SetNvg(u8, bool),
    SetModel(u8, String),
    ResetModel(u8),
    SetFrags(u8, i32),
    SetFootsteps(u8, bool),
    SlapUser(u8, i32, bool),
    ResetMaxSpeed(u8),
    ClientCommand(u8, Vec<String>),
    /// Slot, VIP, whether to change the model, whether to tell the scoreboard.
    SetVip(u8, bool, bool, bool),
    /// Entity, member, element, value.
    SetEntData(u16, String, usize, i32),
}

#[derive(Debug, Clone)]
enum PendingAmxxPostHook {
    Spawn(u16, String),
    CsRoundRespawn(u16),
    CsPlayerResetMaxSpeed(u16),
    ItemDeploy(u16, String, CallValues),
    ItemHolster(u16, String),
    ItemAttachToPlayer(u16, String, u8),
    Killed(PlayerKilledCtx, CallValues),
}

struct DeferredAmxxCsHooks {
    cache: BTreeMap<u8, AmxxPlayerCache>,
    ops: Vec<PendingAmxxCsOp>,
}

impl AmxxCsHooks for DeferredAmxxCsHooks {
    fn weapon_info(&self, weapon_id: u8) -> Option<[i32; 6]> {
        cs_game::amxx_hooks::weapon_info(weapon_id)
    }
    fn get_user_money(&self, slot: u8) -> i32 {
        self.cache.get(&slot).map_or(0, |c| c.money)
    }
    fn set_user_money(&mut self, slot: u8, _eng: &mut EngineApi<'_>, amount: i32, flash: bool) {
        self.cache.entry(slot).or_default().money = amount.clamp(0, 16_000);
        self.ops
            .push(PendingAmxxCsOp::SetMoney(slot, amount, flash));
    }
    fn get_user_team(&self, slot: u8) -> i32 {
        self.cache.get(&slot).map_or(0, |c| c.team)
    }
    fn set_user_team(
        &mut self,
        slot: u8,
        _eng: &mut EngineApi<'_>,
        team: i32,
        model: i32,
        tell: bool,
    ) {
        let cached = self.cache.entry(slot).or_default();
        cached.team = team;
        if model > 0 {
            cached.model_id = model;
        }
        self.ops
            .push(PendingAmxxCsOp::SetTeam(slot, team, model, tell));
    }
    fn get_user_model_id(&self, slot: u8) -> i32 {
        self.cache.get(&slot).map_or(0, |c| c.model_id)
    }
    fn get_user_deaths(&self, slot: u8) -> i32 {
        self.cache.get(&slot).map_or(0, |c| c.deaths)
    }
    fn set_user_deaths(
        &mut self,
        slot: u8,
        _eng: &mut EngineApi<'_>,
        deaths: i32,
        scoreboard: bool,
    ) {
        self.cache.entry(slot).or_default().deaths = deaths;
        self.ops
            .push(PendingAmxxCsOp::SetDeaths(slot, deaths, scoreboard));
    }
    fn give_item(&mut self, slot: u8, _eng: &mut EngineApi<'_>, item: &str) -> bool {
        self.ops
            .push(PendingAmxxCsOp::GiveItem(slot, item.to_string()));
        true
    }
    fn strip_user_weapons(&mut self, slot: u8, _eng: &mut EngineApi<'_>) {
        self.ops.push(PendingAmxxCsOp::StripWeapons(slot));
    }
    fn get_user_armor(&self, slot: u8, _eng: &EngineApi<'_>) -> i32 {
        self.cache.get(&slot).map_or(0, |c| c.armor)
    }
    fn set_user_armor(&mut self, slot: u8, _eng: &mut EngineApi<'_>, armor: i32, armor_type: i32) {
        self.cache.entry(slot).or_default().armor = armor.clamp(0, 999);
        self.ops
            .push(PendingAmxxCsOp::SetArmor(slot, armor, armor_type));
    }
    fn set_user_health(&mut self, slot: u8, _eng: &mut EngineApi<'_>, hp: f32) -> bool {
        self.ops.push(PendingAmxxCsOp::SetHealth(slot, hp));
        true
    }
    fn set_pev_health(&mut self, slot: u8, _eng: &mut EngineApi<'_>, hp: f32) -> bool {
        self.ops.push(PendingAmxxCsOp::SetPevHealth(slot, hp));
        true
    }
    fn set_user_maxspeed(&mut self, slot: u8, _eng: &mut EngineApi<'_>, speed: f32) -> bool {
        self.ops.push(PendingAmxxCsOp::SetMaxSpeed(slot, speed));
        true
    }
    fn set_user_vip(
        &mut self,
        slot: u8,
        _: &mut EngineApi<'_>,
        vip: bool,
        model: bool,
        scoreboard: bool,
    ) {
        self.ops
            .push(PendingAmxxCsOp::SetVip(slot, vip, model, scoreboard));
    }
    fn round_respawn(&mut self, slot: u8, _eng: &mut EngineApi<'_>) -> bool {
        self.ops.push(PendingAmxxCsOp::RoundRespawn(slot));
        true
    }
    fn get_active_weapon(&self, slot: u8) -> (i32, i32, i32) {
        self.cache.get(&slot).map_or((0, 0, 0), |c| {
            (c.active_weapon, c.active_clip, c.active_bpammo)
        })
    }
    fn get_weapon_clip(&self, slot: u8, _weapon_id: u8) -> i32 {
        self.cache.get(&slot).map_or(0, |c| c.active_clip)
    }
    fn set_weapon_clip(&mut self, slot: u8, weapon_id: u8, clip: i32) {
        self.cache.entry(slot).or_default().active_clip = clip.max(0);
        self.ops
            .push(PendingAmxxCsOp::SetWeaponClip(slot, weapon_id, clip));
    }
    fn get_user_bpammo(&self, slot: u8, _weapon_id: u8) -> i32 {
        self.cache.get(&slot).map_or(0, |c| c.active_bpammo)
    }
    fn set_user_bpammo(&mut self, slot: u8, _eng: &mut EngineApi<'_>, weapon_id: u8, amount: i32) {
        self.cache.entry(slot).or_default().active_bpammo = amount.clamp(0, 255);
        self.ops
            .push(PendingAmxxCsOp::SetUserBpammo(slot, weapon_id, amount));
    }
    fn get_user_defuse(&self, slot: u8) -> bool {
        self.cache.get(&slot).is_some_and(|c| c.has_defuse)
    }
    fn set_user_defuse(&mut self, slot: u8, _eng: &mut EngineApi<'_>, has: bool) {
        self.cache.entry(slot).or_default().has_defuse = has;
        self.ops.push(PendingAmxxCsOp::SetDefuse(slot, has));
    }
    fn get_user_nvg(&self, slot: u8) -> bool {
        self.cache.get(&slot).is_some_and(|c| c.has_nvg)
    }
    fn set_user_nvg(&mut self, slot: u8, _eng: &mut EngineApi<'_>, has: bool) {
        self.cache.entry(slot).or_default().has_nvg = has;
        self.ops.push(PendingAmxxCsOp::SetNvg(slot, has));
    }
    fn get_user_model(&self, slot: u8, eng: &EngineApi<'_>) -> String {
        if let Some(c) = self.cache.get(&slot)
            && !c.model.is_empty()
        {
            return c.model.clone();
        }
        eng.client_key(slot, "model").unwrap_or("").to_string()
    }
    fn set_user_model(&mut self, slot: u8, _eng: &mut EngineApi<'_>, model: &str) {
        self.cache.entry(slot).or_default().model = model.to_string();
        self.ops
            .push(PendingAmxxCsOp::SetModel(slot, model.to_string()));
    }
    fn reset_user_model(&mut self, slot: u8, _eng: &mut EngineApi<'_>) {
        self.cache.entry(slot).or_default().model.clear();
        self.ops.push(PendingAmxxCsOp::ResetModel(slot));
    }
    fn get_user_frags(&self, slot: u8, eng: &EngineApi<'_>) -> i32 {
        self.cache.get(&slot).map(|c| c.frags).unwrap_or_else(|| {
            eng.ent(eng.client_edict(slot))
                .map_or(0, |v| v.frags as i32)
        })
    }
    fn set_user_frags(&mut self, slot: u8, _eng: &mut EngineApi<'_>, frags: i32) {
        self.cache.entry(slot).or_default().frags = frags;
        self.ops.push(PendingAmxxCsOp::SetFrags(slot, frags));
    }
    fn set_user_footsteps(&mut self, slot: u8, _eng: &mut EngineApi<'_>, silent: bool) {
        self.ops.push(PendingAmxxCsOp::SetFootsteps(slot, silent));
    }
    fn slap_user(&mut self, slot: u8, _eng: &mut EngineApi<'_>, power: i32, rnd: bool) -> bool {
        self.ops.push(PendingAmxxCsOp::SlapUser(slot, power, rnd));
        true
    }
    fn reset_max_speed(&mut self, slot: u8, _eng: &mut EngineApi<'_>) -> bool {
        self.ops.push(PendingAmxxCsOp::ResetMaxSpeed(slot));
        true
    }
    fn run_client_command(&mut self, slot: u8, _eng: &mut EngineApi<'_>, argv: &[String]) {
        self.ops
            .push(PendingAmxxCsOp::ClientCommand(slot, argv.to_vec()));
    }
    /// What the handler itself has set, the team and the money: the rest is out of reach while
    /// the game is sending.
    fn ent_data(&self, ent: u16, _: &EngineApi<'_>, member: &str, element: usize) -> Option<i32> {
        let set = self.ops.iter().rev().find_map(|op| match op {
            PendingAmxxCsOp::SetEntData(e, m, at, value)
                if (*e, m.as_str(), *at) == (ent, member, element) =>
            {
                Some(*value)
            }
            _ => None,
        });
        let cached = || {
            let c = self.cache.get(&u8::try_from(ent.checked_sub(1)?).ok()?)?;
            match member {
                "m_iTeam" => Some(c.team),
                "m_iAccount" => Some(c.money),
                _ => None,
            }
        };
        set.or_else(cached)
    }
    fn set_ent_data(
        &mut self,
        ent: u16,
        _: &mut EngineApi<'_>,
        member: &str,
        element: usize,
        value: i32,
    ) -> bool {
        self.ops.push(PendingAmxxCsOp::SetEntData(
            ent,
            member.to_string(),
            element,
            value,
        ));
        true
    }
    fn send_hud_message(
        &mut self,
        slot: Option<u8>,
        eng: &mut EngineApi<'_>,
        style: &HudMessageStyle,
        text: &str,
    ) {
        if style.dhud {
            cs_hooks::send_dhud_message(
                eng,
                &DhudMessageSpec {
                    slot,
                    x: style.x,
                    y: style.y,
                    rgb: [style.r, style.g, style.b],
                    effect: style.effects,
                    fadein: style.fadein,
                    hold: style.holdtime,
                    fadeout: style.fadeout,
                    fxtime: style.fxtime,
                    text: text.to_string(),
                },
            );
        } else {
            let channel = if style.channel < 0 {
                1
            } else {
                (style.channel as u8).clamp(1, 4)
            };
            cs_hooks::send_hud_message(
                eng,
                &HudMessageSpec {
                    slot,
                    channel,
                    x: style.x,
                    y: style.y,
                    rgba1: [style.r, style.g, style.b, 255],
                    rgba2: [style.r, style.g, style.b, 255],
                    effect: style.effects,
                    fadein: style.fadein,
                    hold: style.holdtime,
                    fadeout: style.fadeout,
                    fxtime: style.fxtime,
                    text: text.to_string(),
                },
            );
        }
    }
}

#[derive(Default)]
struct AmxxInterceptBridge {
    amxx: Option<Arc<Mutex<AmxxRuntime>>>,
    pending_events: Vec<PendingAmxxEvent>,
    pending_cs_ops: Vec<PendingAmxxCsOp>,
    pending_post_hooks: Vec<PendingAmxxPostHook>,
    player_cache: BTreeMap<u8, AmxxPlayerCache>,
}

struct ServerHostUserMsgInterceptor {
    core: Arc<Mutex<ServerModHostCore>>,
    hook_mask: Arc<HookMask>,
    has_amxx: Arc<AtomicBool>,
    bridge: Arc<Mutex<AmxxInterceptBridge>>,
    /// The sound that plugins are asked about was stopped.
    sound_stopped: bool,
}

impl ServerHostUserMsgInterceptor {
    /// Asks the plugins about a call of the game to the engine. A plugin's own calls and those
    /// that run inside one of its natives are not asked about.
    fn engine_call(
        &self,
        forward: i32,
        ask: impl FnOnce(&mut AmxxRuntime, &mut DeferredAmxxCsHooks) -> bool,
    ) -> bool {
        if !self.has_amxx.load(Ordering::Acquire) {
            return true;
        }
        let bridge = || self.bridge.lock().unwrap_or_else(|e| e.into_inner());
        let Some(amxx) = bridge().amxx.clone() else {
            return true;
        };
        let Ok(mut amxx) = amxx.try_lock() else {
            return true;
        };
        if !amxx.has_fm_forward(forward) {
            return true;
        }
        let what = match forward {
            cs_amxx::FM_EMIT_SOUND => "FM_EmitSound",
            _ => "FM_SetModel",
        };
        let Some(outer) = live::messages::start_forward(&self.core, what) else {
            return true;
        };
        let mut hooks = DeferredAmxxCsHooks {
            cache: bridge().player_cache.clone(),
            ops: Vec::new(),
        };
        let superceded = ask(&mut amxx, &mut hooks);
        live::messages::end_forward(&self.core, outer);
        let mut bridge = bridge();
        bridge.player_cache = hooks.cache;
        bridge.pending_cs_ops.extend(hooks.ops);
        !superceded
    }

    fn wanted(&self) -> bool {
        self.has_amxx.load(Ordering::Acquire) || self.hook_mask.has(HookId::UserMessage)
    }

    /// Plugins of our own first, then those of AMX Mod X with what has become of the message.
    fn intercept(
        &mut self,
        eng: &mut EngineApi<'_>,
        dest: MsgDest,
        name: &str,
        build_args: impl FnOnce() -> Vec<AmxxMsgArg>,
    ) -> UserMsgIntercept {
        use live::messages::{Told, ask, note_sent};
        if cs_amxx::is_own_message() || !self.hook_mask.has(HookId::UserMessage) {
            return self.intercept_amxx(eng, dest, name, build_args);
        }
        let mut args = build_args();
        let told = ask(&self.core, eng, dest, name, &mut args);
        if matches!(told, Told::Block) {
            return UserMsgIntercept::Block;
        }
        let answer = match self.intercept_amxx(eng, dest, name, || args.clone()) {
            UserMsgIntercept::Pass if matches!(told, Told::Changed) => {
                UserMsgIntercept::ReplacePayload(args_to_wire_payload(&args))
            }
            answer => answer,
        };
        match &answer {
            UserMsgIntercept::Block => {}
            UserMsgIntercept::ReplacePayload(new) => {
                note_sent(&self.core, dest, name, || raw_usermsg_to_args(name, new));
            }
            _ => note_sent(&self.core, dest, name, || args),
        }
        answer
    }

    fn intercept_amxx(
        &mut self,
        eng: &mut EngineApi<'_>,
        dest: MsgDest,
        msg_name: &str,
        build_args: impl FnOnce() -> Vec<AmxxMsgArg>,
    ) -> UserMsgIntercept {
        if !self.has_amxx.load(Ordering::Acquire) || cs_amxx::is_own_message() {
            return UserMsgIntercept::Pass;
        }
        let Some(amxx_arc) = ({
            let bridge = self.bridge.lock().unwrap_or_else(|e| e.into_inner());
            bridge.amxx.clone()
        }) else {
            return UserMsgIntercept::Pass;
        };
        let Ok(mut amxx) = amxx_arc.try_lock() else {
            // Re-entrant send from inside an AMXX native (e.g. `ExecuteHamB(Ham_TakeDamage)`,
            // `user_kill`, `cs_user_spawn`, `give_item`): skip synchronous `register_message`
            // recursion, but still record the event so `register_event` fires immediately once
            // the outer AMXX callback unwinds.
            // The engine's own messages (their name is a number) are only effects, and would crowd
            // out the others.
            if msg_name.starts_with(|c: char| c.is_ascii_digit()) {
                return UserMsgIntercept::Pass;
            }
            let msg_id = cs_amxx::message_number(eng, msg_name);
            let (msg_dest, ent_index, _) = msg_dest_to_amxx(dest);
            let mut bridge = self.bridge.lock().unwrap_or_else(|e| e.into_inner());
            if bridge.pending_events.len() < 128 {
                bridge.pending_events.push(PendingAmxxEvent {
                    msg_id,
                    msg_name: msg_name.to_string(),
                    msg_dest,
                    ent_index,
                    args: build_args(),
                });
            }
            return UserMsgIntercept::Pass;
        };
        let msg_id = cs_amxx::message_number(eng, msg_name);
        let has_msg = amxx.has_message_hook_or_block(msg_id);
        let has_ev = amxx.has_event_hook(msg_name);
        let menu = match dest {
            MsgDest::One(slot) if matches!(msg_name, "ShowMenu" | "VGUIMenu") => Some(slot),
            _ => None,
        };
        if !has_msg && !has_ev && menu.is_none() {
            return UserMsgIntercept::Pass;
        }
        let (msg_dest, ent_index, origin) = msg_dest_to_amxx(dest);
        let initial_args = build_args();
        if has_msg || menu.is_some() {
            let cache = {
                let bridge = self.bridge.lock().unwrap_or_else(|e| e.into_inner());
                bridge.player_cache.clone()
            };
            let mut deferred = DeferredAmxxCsHooks {
                cache,
                ops: Vec::new(),
            };
            if let Some(slot) = menu {
                amxx.on_foreign_menu(eng, &mut deferred, slot, msg_name, &initial_args);
            }
            let asked = match has_msg {
                true => live::messages::start_forward(&self.core, msg_name),
                false => None,
            };
            let (ret, modified, final_args) = match asked {
                None if amxx.blocks_message(msg_id) => (PLUGIN_HANDLED, false, initial_args),
                None => (0, false, initial_args),
                Some(outer) => {
                    let answer = amxx.dispatch_message_with_args(
                        eng,
                        &mut deferred,
                        msg_id,
                        msg_name,
                        msg_dest,
                        ent_index,
                        origin,
                        initial_args,
                    );
                    live::messages::end_forward(&self.core, outer);
                    answer
                }
            };
            drop(amxx);
            let mut bridge = self.bridge.lock().unwrap_or_else(|e| e.into_inner());
            bridge.player_cache = deferred.cache;
            bridge.pending_cs_ops.extend(deferred.ops);
            if ret >= PLUGIN_HANDLED {
                return UserMsgIntercept::Block;
            }
            if has_ev && live::messages::tells_event(&self.core, msg_name) {
                bridge.pending_events.push(PendingAmxxEvent {
                    msg_id,
                    msg_name: msg_name.to_string(),
                    msg_dest,
                    ent_index,
                    args: final_args.clone(),
                });
            }
            drop(bridge);
            if modified {
                UserMsgIntercept::ReplacePayload(args_to_wire_payload(&final_args))
            } else {
                UserMsgIntercept::Pass
            }
        } else {
            drop(amxx);
            if !live::messages::tells_event(&self.core, msg_name) {
                return UserMsgIntercept::Pass;
            }
            let mut bridge = self.bridge.lock().unwrap_or_else(|e| e.into_inner());
            bridge.pending_events.push(PendingAmxxEvent {
                msg_id,
                msg_name: msg_name.to_string(),
                msg_dest,
                ent_index,
                args: initial_args,
            });
            UserMsgIntercept::Pass
        }
    }

    /// Lets a sound of a player go out in the voice of their class. False for all others.
    fn say_with_own_voice(&self, eng: &mut EngineApi<'_>, sound: &SoundCall<'_>) -> bool {
        let slot = sound.ent.index.wrapping_sub(1);
        if slot >= u16::from(eng.max_clients()) {
            return false;
        }
        let pitch = {
            let Ok(core) = self.core.try_lock() else {
                return false;
            };
            let classes = &core.classes.player_classes;
            classes.pitch_of(slot as u8, sound.sample, sound.pitch, eng.clock())
        };
        pitch.is_some_and(|pitch| {
            let (ent, channel, sample) = (sound.ent, sound.channel, sound.sample);
            let (volume, attenuation, flags) = (sound.volume, sound.attenuation, sound.flags);
            // This one is not asked about again.
            eng.emit_sound_flags(ent, channel, sample, volume, attenuation, flags, pitch);
            true
        })
    }
}

impl UserMsgInterceptor for ServerHostUserMsgInterceptor {
    fn on_set_model(
        &mut self,
        eng: &mut EngineApi<'_>,
        ent: EdictId,
        model: &str,
        post: bool,
    ) -> bool {
        let has_it = || eng.ent(ent).is_some_and(|v| v.model == model);
        // Plugins of ours are told afterwards only of what was not stopped.
        if self.hook_mask.has(HookId::SetModel) && (!post || has_it()) {
            let phase = if post {
                HookPhase::Post
            } else {
                HookPhase::Pre
            };
            let class = eng.ent(ent).map(|v| v.classname.clone());
            let ev = ActiveEvent {
                i32_args: [ent.index.into(), 0, 0, 0, 0, 0],
                str_args: [class.unwrap_or_default(), model.to_string(), String::new()],
                ..Default::default()
            };
            let hook = (HookId::SetModel, phase);
            if live::messages::ask_plugins(&self.core, eng, hook, &ev) == HookAction::Supercede {
                return false;
            }
        }
        self.engine_call(cs_amxx::FM_SET_MODEL, |amxx, hooks| {
            amxx.forward_set_model(eng, hooks, ent, model, post)
        })
    }

    fn on_emit_sound(
        &mut self,
        eng: &mut EngineApi<'_>,
        sound: &SoundCall<'_>,
        post: bool,
    ) -> bool {
        // Plugins of ours are told afterwards only of what was not stopped.
        let was_stopped = std::mem::take(&mut self.sound_stopped);
        if self.hook_mask.has(HookId::EntitySound) && !(post && was_stopped) {
            let phase = if post {
                HookPhase::Post
            } else {
                HookPhase::Pre
            };
            let class = eng.ent(sound.ent).map(|v| v.classname.clone());
            let (ent, channel) = (sound.ent.index.into(), sound.channel);
            let ev = ActiveEvent {
                i32_args: [ent, channel, sound.pitch, sound.flags, 0, 0],
                f32_args: [sound.volume, sound.attenuation, 0.0, 0.0],
                str_args: [
                    class.unwrap_or_default(),
                    sound.sample.to_string(),
                    String::new(),
                ],
                ..Default::default()
            };
            let hook = (HookId::EntitySound, phase);
            let said = live::messages::ask_plugins(&self.core, eng, hook, &ev);
            if said == HookAction::Supercede && !post {
                self.sound_stopped = true;
                return false;
            }
        }
        let goes_out = self.engine_call(cs_amxx::FM_EMIT_SOUND, |amxx, hooks| {
            amxx.forward_emit_sound(eng, hooks, sound, post)
        });
        self.sound_stopped = !post && !goes_out;
        if goes_out && !post && self.say_with_own_voice(eng, sound) {
            return false;
        }
        goes_out
    }

    fn on_usermsg(
        &mut self,
        eng: &mut EngineApi<'_>,
        dest: MsgDest,
        msg: &CsUserMsg,
    ) -> UserMsgIntercept {
        let answer = match self.wanted() {
            true => {
                let (name, args) = cs_usermsg_to_args(msg);
                self.intercept(eng, dest, name, || args)
            }
            false => UserMsgIntercept::Pass,
        };
        let is_menu = matches!(msg, CsUserMsg::ShowMenu { .. } | CsUserMsg::VguiMenu { .. });
        if is_menu && !matches!(answer, UserMsgIntercept::Block) {
            live::note_menu(&self.core, eng, dest);
        }
        answer
    }

    fn on_raw_usermsg(
        &mut self,
        eng: &mut EngineApi<'_>,
        dest: MsgDest,
        name: &str,
        payload: &[u8],
    ) -> UserMsgIntercept {
        let answer = match self.wanted() {
            true => self.intercept(eng, dest, name, || raw_usermsg_to_args(name, payload)),
            false => UserMsgIntercept::Pass,
        };
        if matches!(name, "ShowMenu" | "VGUIMenu") && !matches!(answer, UserMsgIntercept::Block) {
            live::note_menu(&self.core, eng, dest);
        }
        answer
    }
}

fn apply_pending_amxx_cs_ops(
    hooks: &mut dyn AmxxCsHooks,
    eng: &mut EngineApi<'_>,
    ops: Vec<PendingAmxxCsOp>,
) {
    for op in ops {
        match op {
            PendingAmxxCsOp::SetMoney(s, amt, flash) => hooks.set_user_money(s, eng, amt, flash),
            PendingAmxxCsOp::SetTeam(s, team, model, tell) => {
                hooks.set_user_team(s, eng, team, model, tell);
            }
            PendingAmxxCsOp::SetVip(s, vip, model, sb) => {
                hooks.set_user_vip(s, eng, vip, model, sb);
            }
            PendingAmxxCsOp::SetDeaths(s, d, sb) => hooks.set_user_deaths(s, eng, d, sb),
            PendingAmxxCsOp::GiveItem(s, item) => {
                let _ = hooks.give_item(s, eng, &item);
            }
            PendingAmxxCsOp::StripWeapons(s) => hooks.strip_user_weapons(s, eng),
            PendingAmxxCsOp::SetArmor(s, a, t) => hooks.set_user_armor(s, eng, a, t),
            PendingAmxxCsOp::SetHealth(s, hp) => {
                let _ = hooks.set_user_health(s, eng, hp);
            }
            PendingAmxxCsOp::SetPevHealth(s, hp) => {
                let _ = hooks.set_pev_health(s, eng, hp);
            }
            PendingAmxxCsOp::SetMaxSpeed(s, sp) => {
                let _ = hooks.set_user_maxspeed(s, eng, sp);
            }
            PendingAmxxCsOp::RoundRespawn(s) => {
                let _ = hooks.round_respawn(s, eng);
            }
            PendingAmxxCsOp::SetWeaponClip(s, wid, clip) => hooks.set_weapon_clip(s, wid, clip),
            PendingAmxxCsOp::SetUserBpammo(s, wid, amt) => hooks.set_user_bpammo(s, eng, wid, amt),
            PendingAmxxCsOp::SetDefuse(s, has) => hooks.set_user_defuse(s, eng, has),
            PendingAmxxCsOp::SetNvg(s, has) => hooks.set_user_nvg(s, eng, has),
            PendingAmxxCsOp::SetModel(s, m) => hooks.set_user_model(s, eng, &m),
            PendingAmxxCsOp::ResetModel(s) => hooks.reset_user_model(s, eng),
            PendingAmxxCsOp::SetFrags(s, f) => hooks.set_user_frags(s, eng, f),
            PendingAmxxCsOp::SetFootsteps(s, silent) => hooks.set_user_footsteps(s, eng, silent),
            PendingAmxxCsOp::SlapUser(s, pow, rnd) => {
                let _ = hooks.slap_user(s, eng, pow, rnd);
            }
            PendingAmxxCsOp::ResetMaxSpeed(s) => {
                let _ = hooks.reset_max_speed(s, eng);
            }
            PendingAmxxCsOp::ClientCommand(s, argv) => hooks.run_client_command(s, eng, &argv),
            PendingAmxxCsOp::SetEntData(ent, member, element, value) => {
                hooks.set_ent_data(ent, eng, &member, element, value);
            }
        }
    }
}

fn push_amxx_post_hook_core(core_arc: &Arc<Mutex<ServerModHostCore>>, hook: PendingAmxxPostHook) {
    let (has_amxx, bridge_arc) = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        (
            core.has_amxx.load(Ordering::Acquire),
            Arc::clone(&core.amxx_bridge),
        )
    };
    if !has_amxx {
        return;
    }
    let mut bridge = bridge_arc.lock().unwrap_or_else(|e| e.into_inner());
    if bridge.pending_post_hooks.len() < 64 {
        bridge.pending_post_hooks.push(hook);
    }
}

fn refresh_amxx_player_cache_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
) {
    let Some(g) = game else {
        return;
    };
    let (has_amxx, bridge_arc) = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        (
            core.has_amxx.load(Ordering::Acquire),
            Arc::clone(&core.amxx_bridge),
        )
    };
    if !has_amxx {
        return;
    }
    let mut cache = BTreeMap::new();
    for (idx, opt_p) in g.players.iter().enumerate() {
        let Some(p) = opt_p.as_ref() else {
            continue;
        };
        let slot = idx as u8;
        let wid = p.active_item().map_or(0, |w| w as i32);
        let clip = cs_hooks::get_weapon_clip(g, slot, 0).max(0);
        let bpammo = cs_hooks::get_user_bpammo(g, slot, 0).max(0);
        let model = p
            .custom_model
            .clone()
            .or_else(|| eng.client_key(slot, "model").map(str::to_string))
            .unwrap_or_default();
        cache.insert(
            slot,
            AmxxPlayerCache {
                money: p.money,
                team: i32::from(p.team.id()),
                deaths: p.deaths,
                armor: p.armor.round() as i32,
                active_weapon: wid,
                active_clip: clip,
                active_bpammo: bpammo,
                has_defuse: p.has_defuser,
                has_nvg: p.has_night_vision(),
                frags: p.frags,
                model,
                model_id: cs_game::amxx_hooks::model_id(p),
            },
        );
    }
    let mut bridge = bridge_arc.lock().unwrap_or_else(|e| e.into_inner());
    bridge.player_cache = cache;
}

fn flush_amxx_post_call_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let (has_amxx, bridge_arc) = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        (
            core.has_amxx.load(Ordering::Acquire),
            Arc::clone(&core.amxx_bridge),
        )
    };
    if !has_amxx {
        return;
    }
    for _ in 0..4 {
        let (ops, events, post_hooks) = {
            let mut bridge = bridge_arc.lock().unwrap_or_else(|e| e.into_inner());
            if bridge.pending_cs_ops.is_empty()
                && bridge.pending_events.is_empty()
                && bridge.pending_post_hooks.is_empty()
            {
                break;
            }
            (
                std::mem::take(&mut bridge.pending_cs_ops),
                std::mem::take(&mut bridge.pending_events),
                std::mem::take(&mut bridge.pending_post_hooks),
            )
        };
        if !ops.is_empty() {
            if let Some(g) = game.as_deref_mut() {
                let mut hooks = GameStateAmxxHooks(g);
                apply_pending_amxx_cs_ops(&mut hooks, eng, ops);
            } else {
                let mut hooks = NoCsHooks;
                apply_pending_amxx_cs_ops(&mut hooks, eng, ops);
            }
        }
        if !post_hooks.is_empty() {
            let _ = with_amxx_core(core_arc, game.as_deref_mut(), eng, |amxx, eng, hooks| {
                for hook in post_hooks {
                    match hook {
                        PendingAmxxPostHook::Spawn(ent, cls) => {
                            let _ = amxx.dispatch_ham_spawn(eng, hooks, ent, &cls, true);
                        }
                        PendingAmxxPostHook::CsRoundRespawn(ent) => {
                            let _ = amxx.dispatch_ham_cs_round_respawn(eng, hooks, ent, true);
                        }
                        PendingAmxxPostHook::CsPlayerResetMaxSpeed(ent) => {
                            let _ =
                                amxx.dispatch_ham_cs_player_reset_max_speed(eng, hooks, ent, true);
                        }
                        PendingAmxxPostHook::ItemDeploy(ent, cls, mut call) => {
                            Ham { amxx, eng, hooks }.deploy(HookPhase::Post, ent, &cls, &mut call);
                        }
                        PendingAmxxPostHook::ItemHolster(ent, cls) => {
                            let _ = amxx.dispatch_ham_item_holster(eng, hooks, ent, &cls, true);
                        }
                        PendingAmxxPostHook::ItemAttachToPlayer(ent, cls, mut slot) => {
                            Ham { amxx, eng, hooks }.attach(HookPhase::Post, ent, &cls, &mut slot);
                        }
                        PendingAmxxPostHook::Killed(ctx, mut call) => {
                            Ham { amxx, eng, hooks }.killed(HookPhase::Post, &ctx, &mut call);
                            amxx.dispatch_client_death(
                                eng,
                                hooks,
                                ctx.killer,
                                ctx.victim,
                                i32::from(ctx.weapon_id),
                                i32::from(ctx.hitgroup),
                                ctx.team_kill,
                            );
                        }
                    }
                }
            });
        }
        if !events.is_empty() {
            live::messages::telling_events(core_arc, || {
                let _ = with_amxx_core(core_arc, game.as_deref_mut(), eng, |amxx, eng, hooks| {
                    for ev in events {
                        amxx.dispatch_event_with_args(
                            eng,
                            hooks,
                            ev.msg_id,
                            &ev.msg_name,
                            ev.msg_dest,
                            ev.ent_index,
                            &ev.args,
                        );
                    }
                });
            });
        }
    }
    refresh_amxx_player_cache_core(core_arc, game.as_deref(), eng);
}

fn with_amxx_core<R>(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    f: impl FnOnce(&mut AmxxRuntime, &mut EngineApi<'_>, &mut dyn AmxxCsHooks) -> R,
) -> Option<R> {
    let amxx_arc = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.calls += 1;
        core.amxx.clone()
    }?;
    let res = {
        let Ok(mut amxx) = amxx_arc.try_lock() else {
            return None;
        };
        with_hooks(core_arc, game.as_deref_mut(), eng, |game, eng| match game {
            Some(g) => f(&mut amxx, eng, &mut GameStateAmxxHooks(g)),
            None => f(&mut amxx, eng, &mut NoCsHooks),
        })
    };
    flush_rpc_side_effects_core(core_arc, game, eng);
    {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.persist_shared_services(false);
    }
    Some(res)
}

fn finalize_outcome_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mod_id: &str,
    now_secs: f64,
    elapsed_us: u64,
    mem_bytes: usize,
    outcome: &ModCallOutcome,
) -> Vec<(String, Vec<EngineOp>, Chain)> {
    let mut queued = Vec::new();
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = core.mods.get_mut(mod_id) {
        m.total_fuel_used = m.total_fuel_used.saturating_add(outcome.fuel_used);
        m.profiler.record_call(elapsed_us);
        m.last_memory_bytes = mem_bytes;
    }
    core.keep_logs(mod_id, &outcome.wasi_logs);
    persist_storage_writes_core(&mut core, mod_id, &outcome.storage_writes);
    schedule_timers_core(&mut core, mod_id, now_secs, outcome);

    let side_effects = {
        let mut se = core
            .rpc_side_effects
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *se)
    };
    for SideEffect {
        mod_id: callee_id,
        outcome: callee_out,
        from,
    } in side_effects
    {
        if let Some(m) = core.mods.get_mut(&callee_id) {
            m.total_fuel_used = m.total_fuel_used.saturating_add(callee_out.fuel_used);
        }
        core.keep_logs(&callee_id, &callee_out.wasi_logs);
        persist_storage_writes_core(&mut core, &callee_id, &callee_out.storage_writes);
        schedule_timers_core(&mut core, &callee_id, now_secs, &callee_out);
        if !callee_out.ops.is_empty() {
            queued.push((callee_id, callee_out.ops, from));
        }
    }
    core.persist_shared_services(false);
    queued
}

fn cache_snapshot_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
) {
    let services = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.services.clone()
    };
    take_snapshot(core_arc, game, eng, &services);
}

fn dispatch_hook_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    hook: HookId,
    phase: HookPhase,
    event: &ActiveEvent,
) -> HookDispatchResult {
    let subscribers = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.hooks.listeners(hook, phase, &event.str_args)
    };
    dispatch_to(core_arc, game, eng, (hook, phase), event, subscribers)
}

struct PluginSound {
    sample: String,
    channel: u8,
    volume: f32,
    attenuation: f32,
    pitch: u8,
}

/// An entity makes a sound for a plugin, unless another plugin stops it. Whether it went out.
fn emit_plugin_sound(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    from: EdictId,
    sound: &PluginSound,
) -> bool {
    let (channel, pitch) = (sound.channel, sound.pitch);
    let ev = ActiveEvent {
        i32_args: [from.index.into(), channel.into(), pitch.into(), 0, 0, 0],
        f32_args: [sound.volume, sound.attenuation, 0.0, 0.0],
        str_args: [sound.sample.clone(), String::new(), String::new()],
        ..Default::default()
    };
    let (hook, phase) = (HookId::EngEmitSound, HookPhase::Pre);
    if dispatch_hook_core(core_arc, game, eng, hook, phase, &ev).action == HookAction::Supercede {
        return false;
    }
    let (volume, attenuation) = (sound.volume, sound.attenuation);
    eng.emit_sound(from, channel, &sound.sample, volume, attenuation, pitch)
}

/// `client_authorized`, once for every player and map.
fn tell_authorized(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
) {
    if !core_arc
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .authorized
        .insert(slot)
    {
        return;
    }
    let authid = match eng.client_auth_id(slot) {
        _ if eng.is_fake_client(slot) => "BOT",
        "" => "STEAM_ID_PENDING",
        id => id,
    };
    let ev = ActiveEvent {
        i32_args: [i32::from(slot), 0, 0, 0, 0, 0],
        str_args: [authid.to_string(), String::new(), String::new()],
        ..Default::default()
    };
    let (hook, phase) = (HookId::ClientAuthorized, HookPhase::Post);
    let _ = dispatch_hook_core(core_arc, game, eng, hook, phase, &ev);
}

/// [`dispatch_hook_core`] for some of the plugins.
fn dispatch_to(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    (hook, phase): (HookId, HookPhase),
    event: &ActiveEvent,
    subscribers: Vec<String>,
) -> HookDispatchResult {
    if subscribers.is_empty() {
        return HookDispatchResult::default();
    }
    let (depth_counter, services) = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        (Arc::clone(&core.hook_depth), core.services.clone())
    };

    let depth = depth_counter.fetch_add(1, Ordering::SeqCst);
    {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        if depth == 0 {
            core.chain = 0;
        }
        if depth >= MAX_HOOK_DEPTH || core.chain >= MAX_HOOK_CHAIN {
            depth_counter.fetch_sub(1, Ordering::SeqCst);
            core.tell_chain(hook);
            return HookDispatchResult::default();
        }
        core.chain += subscribers.len() as u32;
    }

    let mut combined = HookDispatchResult::default();
    let mut event = Cow::Borrowed(event);
    let mut snapshot = take_snapshot(core_arc, game.as_deref(), eng, &services);

    for mod_id in subscribers {
        let outcome = run_callback(
            core_arc,
            game.as_deref_mut(),
            eng,
            &mut snapshot,
            &mod_id,
            InvocationTrigger::Hook { hook, phase },
            &event,
            |i, ctx| i.call_hook(hook, phase, ctx),
        );
        let Some(outcome) = outcome else {
            continue;
        };

        let changed = outcome.override_i32.is_some()
            || outcome.override_i32_2.is_some()
            || outcome.override_f32.is_some()
            || outcome.override_str.is_some();
        // The text of a handled command is the answer for who typed it, no change.
        let command = matches!(hook, HookId::ClientCommand | HookId::ServerCommand);
        match outcome.action {
            HookAction::Continue => continue,
            HookAction::Handled if command || !changed => {
                if combined.action == HookAction::Continue {
                    combined.action = HookAction::Handled;
                    combined.override_str = outcome.override_str;
                }
                continue;
            }
            // What a plugin changed counts, whichever of the two it says.
            HookAction::Handled | HookAction::Override => combined.action = HookAction::Override,
            HookAction::Supercede => combined.action = HookAction::Supercede,
        }
        tell_changes(hook, phase, &mut event, &outcome);
        combined.override_i32 = outcome.override_i32.or(combined.override_i32);
        combined.override_i32_2 = outcome.override_i32_2.or(combined.override_i32_2);
        combined.override_f32 = outcome.override_f32.or(combined.override_f32);
        combined.override_str = outcome.override_str.or(combined.override_str);
        if combined.action == HookAction::Supercede {
            break;
        }
    }

    depth_counter.fetch_sub(1, Ordering::SeqCst);
    combined
}

/// Puts what a plugin changed into the event, for the plugins that come after it.
fn tell_changes(
    hook: HookId,
    phase: HookPhase,
    event: &mut Cow<'_, ActiveEvent>,
    done: &ModCallOutcome,
) {
    // Where the number, the number with a point and the text of the event are.
    let (int, float, text) = match hook {
        HookId::AddToFullPack => (Some(5), None, false),
        HookId::GetWeaponData => (Some(2), None, false),
        HookId::UpdateClientData => (Some(2), Some(0), false),
        // The others can only be changed before they happen.
        _ if phase == HookPhase::Post => return,
        HookId::CanBuyItem | HookId::PlayersShouldCollide | HookId::SpawnPoint => {
            (Some(2), None, false)
        }
        HookId::EntityTakeDamage => (None, Some(0), false),
        HookId::PlayerSay => (None, None, true),
        HookId::PlayerTakeDamage | HookId::PlayerTraceAttack => (Some(2), Some(0), false),
        _ => return,
    };
    if let (Some(at), Some(new)) = (int, done.override_i32) {
        let event = event.to_mut();
        event.i32_args[at] = new;
        event.new_i32 = Some(new);
    }
    if let (Some(at), Some(new)) = (float, done.override_f32.filter(|x| x.is_finite())) {
        let event = event.to_mut();
        event.f32_args[at] = new;
        event.new_f32 = Some(new);
    }
    if let (true, Some(new)) = (text, &done.override_str) {
        event.to_mut().str_args[0].clone_from(new);
    }
}

/// Calls a plugin and does everything that follows from it: its errors, what it asked for, the hooks
/// that waited for it. `snapshot` is up to date afterwards. `None` when the plugin was not called.
#[allow(clippy::too_many_arguments)]
fn run_callback(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    snapshot: &mut Arc<EngineSnapshot>,
    mod_id: &str,
    trigger: InvocationTrigger,
    event: &ActiveEvent,
    call: impl FnOnce(
        &mut dyn ModInstance,
        &ModExecContext<'_>,
    ) -> Result<ModCallOutcome, crate::RuntimeError>,
) -> Option<ModCallOutcome> {
    if let InvocationTrigger::Hook { hook, phase } = trigger
        && phase == HookPhase::Post
    {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(now) = core.queue_up(mod_id, hook, event) {
            drop(core);
            if now {
                run_late_hooks(core_arc, game, eng, snapshot, mod_id);
            }
            return None;
        }
    }
    let outcome = call_once(
        core_arc,
        game.as_deref_mut(),
        eng,
        snapshot,
        mod_id,
        trigger,
        event,
        call,
    )?;
    run_late_hooks(core_arc, game, eng, snapshot, mod_id);
    Some(outcome)
}

/// Tells a plugin what a live call caused while the plugin was waiting for it.
fn run_late_hooks(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    snapshot: &mut Arc<EngineSnapshot>,
    mod_id: &str,
) {
    let mut outer = None;
    loop {
        let next = {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            let Some(late) = core.late.get_mut(mod_id) else {
                break;
            };
            // Nested in itself: the outer one counts on.
            let outer = *outer.get_or_insert(late.telling);
            if !outer && !late.telling {
                late.answers = 0;
            }
            let next = late.waiting.pop_front();
            late.telling = outer || next.is_some();
            next
        };
        let Some((hook, event)) = next else {
            break;
        };
        let phase = HookPhase::Post;
        let trigger = InvocationTrigger::Hook { hook, phase };
        let call =
            |i: &mut dyn ModInstance, ctx: &ModExecContext<'_>| i.call_hook(hook, phase, ctx);
        call_once(
            core_arc,
            game.as_deref_mut(),
            eng,
            snapshot,
            mod_id,
            trigger,
            &event,
            call,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn call_once(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    snapshot: &mut Arc<EngineSnapshot>,
    mod_id: &str,
    trigger: InvocationTrigger,
    event: &ActiveEvent,
    call: impl FnOnce(
        &mut dyn ModInstance,
        &ModExecContext<'_>,
    ) -> Result<ModCallOutcome, crate::RuntimeError>,
) -> Option<ModCallOutcome> {
    let (inst_arc, storage_cache, fuel_budget, call_rng_seed) = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let seed = core.next_call_rng_seed();
        core.calls += 1;
        let m = core.mods.get(mod_id)?;
        if m.status != ModStatus::Active {
            return None;
        }
        let fuel = m.package.manifest.fuel_per_frame;
        (m.instance.clone()?, m.storage_cache.clone(), fuel, seed)
    };
    let now = eng.clock();
    let (res, elapsed_us, mem_bytes, mut touched) = {
        // Taken: the plugin is waiting for a live call, further up. It is never entered twice.
        let Ok(mut inst) = inst_arc.try_lock() else {
            if let InvocationTrigger::Hook {
                hook,
                phase: HookPhase::Post,
            } = trigger
            {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                core.come_back(mod_id, hook, event);
            }
            return None;
        };
        let live = HostLive::new(core_arc, mod_id, game.as_deref_mut(), &mut *eng);
        let ctx = ModExecContext {
            snapshot,
            event,
            storage: &storage_cache,
            fuel_budget,
            live: Some(&live),
        };
        inst.set_rng_seed(call_rng_seed);
        let lock = || core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let (before, outer) = {
            let mut core = lock();
            (core.clock.begin(), core.messages.enter(mod_id))
        };
        let timer = PerfTimer::start();
        let res = call_mod(&mut **inst, |i| call(i, &ctx));
        let elapsed_us = timer.elapsed_us();
        lock().messages.leave(outer);
        lock().call_ended((before, elapsed_us), mod_id, &**inst, &trigger, now);
        (res, elapsed_us, inst.memory_bytes(), live.touched())
    };
    let mut outcome = match res {
        Ok(outcome) => outcome,
        Err(failed) => {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            callback_failed(
                &mut core,
                mod_id,
                trigger,
                event,
                snapshot,
                &storage_cache,
                fuel_budget,
                call_rng_seed,
                failed,
            )?
        }
    };
    let side_ops = finalize_outcome_core(core_arc, mod_id, now, elapsed_us, mem_bytes, &outcome);
    touched.add(apply_side_ops(core_arc, game.as_deref_mut(), eng, side_ops));
    let ops = std::mem::take(&mut outcome.ops);
    touched.add(apply_ops_core(
        core_arc,
        game.as_deref_mut(),
        eng,
        mod_id,
        ops,
    ));
    refresh_snapshot(core_arc, game.as_deref(), eng, snapshot, touched);
    Some(outcome)
}

/// Reads the touched parts again, so that the next plugin sees what this one has done.
fn refresh_snapshot(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    snapshot: &mut Arc<EngineSnapshot>,
    touched: Touched,
) {
    if touched.is_empty() {
        return;
    }
    let new = read_touched(core_arc, game, eng, touched);
    if let Some(whole) = new.whole {
        *snapshot = whole;
        return;
    }
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    // The only other holder lets go of it, so that nothing has to be copied.
    core.latest_snapshot = Arc::default();
    Arc::make_mut(snapshot).refresh(new);
    core.latest_snapshot = Arc::clone(snapshot);
}

fn read_touched(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    touched: Touched,
) -> Refresh {
    let services = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.services.clone()
    };
    if touched.all {
        return Refresh {
            whole: Some(take_snapshot(core_arc, game, eng, &services)),
            ..Refresh::default()
        };
    }
    let cvars = touched.cvars.then(|| current_cvars(core_arc, eng));
    let ids: Vec<EdictId> = match touched.entities.is_empty() {
        true => Vec::new(),
        false => eng.entity_ids(),
    };
    let entity = |index: u16| {
        let id = ids.iter().find(|id| id.index == index);
        (index, id.and_then(|id| entity_snap(eng, *id)))
    };
    let entities = touched.entities.into_iter().map(entity).collect();
    let svc = services.lock();
    let slots = (0..32u8).filter(|slot| touched.clients & (1 << slot) != 0);
    let clients = slots.map(|slot| {
        let mut client = client_snap(game, eng, &svc, slot);
        if game.is_none()
            && let Some(client) = &mut client
        {
            let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            if core.messages.asking() {
                keep_game_part(client, &core.latest_snapshot);
            }
        }
        (slot, client)
    });
    Refresh {
        work: 0,
        whole: None,
        cvars,
        clients: clients.collect(),
        entities,
    }
}

/// Does what plugins asked for while they were loaded.
fn run_load_ops(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let (waiting, dropped) = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let dropped = core.cvars_made.take_dropped();
        (std::mem::take(&mut core.load_ops), dropped)
    };
    // Before the load ops: a plugin that was loaded again sets its limits anew.
    for name in dropped {
        eng.set_cvar_bounds(&name, [None; 2]);
    }
    let loading = |mod_id: Option<&str>| {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.classes.set_loading(mod_id);
    };
    for (mod_id, ops) in waiting {
        loading(Some(&mod_id));
        apply_ops_core(core_arc, game.as_deref_mut(), eng, &mod_id, ops);
        loading(None);
    }
}

fn tick_timers_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let now = eng.clock();
    let (due, services) = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.now_secs = now;
        let mut due = Vec::new();
        let timers = std::mem::take(&mut core.timers);
        let mut keep = Vec::with_capacity(timers.len());
        for mut t in timers {
            let active = core
                .mods
                .get(&t.mod_id)
                .is_some_and(|m| m.status == ModStatus::Active);
            // The clock starts again with every map.
            t.due_secs = t.due_secs.min(now + t.delay_secs);
            if t.due_secs <= now && active {
                due.push((t.mod_id.clone(), t.local_id, t.cb_id, t.arg));
                if let Some(interval) = t.interval_secs {
                    t.due_secs = now + interval;
                    keep.push(t);
                }
            } else {
                keep.push(t);
            }
        }
        core.timers = keep;
        (due, core.services.clone())
    };
    if due.is_empty() {
        return;
    }

    let mut snapshot = take_snapshot(core_arc, game.as_deref(), eng, &services);
    let ev = ActiveEvent::default();
    let mut cancelled_this_tick: BTreeSet<(String, u32)> = BTreeSet::new();
    for (mod_id, local_id, cb_id, arg) in due {
        if cancelled_this_tick.contains(&(mod_id.clone(), local_id)) {
            continue;
        }
        let outcome = run_callback(
            core_arc,
            game.as_deref_mut(),
            eng,
            &mut snapshot,
            &mod_id,
            InvocationTrigger::Timer { cb_id, arg },
            &ev,
            |i, ctx| i.call_timer(cb_id, arg, ctx),
        );
        for cid in outcome.map(|o| o.cancel_timers).unwrap_or_default() {
            cancelled_this_tick.insert((mod_id.clone(), cid));
        }
    }
}

fn poll_webhooks_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let (results, services) = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let results = core.webhooks.poll_results();
        (results, core.services.clone())
    };
    if results.is_empty() {
        return;
    }

    let mut snapshot = take_snapshot(core_arc, game.as_deref(), eng, &services);
    for result in results {
        let ev = ActiveEvent {
            i32_args: [
                i32::from(result.status_code),
                result.callback_id,
                0,
                0,
                0,
                0,
            ],
            str_args: [
                result.body.clone(),
                result.error.clone().unwrap_or_default(),
                String::new(),
            ],
            payload: result.body.as_bytes().to_vec(),
            ..Default::default()
        };
        let (cb_id, status) = (result.callback_id, i32::from(result.status_code));
        run_callback(
            core_arc,
            game.as_deref_mut(),
            eng,
            &mut snapshot,
            &result.mod_id,
            InvocationTrigger::Webhook {
                cb_id,
                status_code: status,
            },
            &ev,
            |i, ctx| i.call_webhook(cb_id, status, ctx),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_menu_callback_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    owner_id: &str,
    cb_id: i32,
    slot: u8,
    menu_id: u32,
    item_index: i32,
    info: &str,
) {
    let services = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.services.clone()
    };
    let mut snapshot = take_snapshot(core_arc, game.as_deref(), eng, &services);
    let ev = ActiveEvent {
        i32_args: [i32::from(slot), menu_id as i32, item_index, cb_id, 0, 0],
        str_args: [info.to_string(), String::new(), String::new()],
        ..Default::default()
    };
    let trigger = InvocationTrigger::MenuSelect {
        cb_id,
        slot,
        menu_id,
        item_index,
        info: info.to_string(),
    };
    run_callback(
        core_arc,
        game,
        eng,
        &mut snapshot,
        owner_id,
        trigger,
        &ev,
        |i, ctx| i.call_menu(cb_id, slot, menu_id, item_index, ctx),
    );
}

fn dispatch_rpc_event_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    event_name: &str,
    payload_json: &str,
    args: Vec<RpcValue>,
) {
    let (subs, services) = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let mut svc = core.services.lock();
        svc.rpc.record_event(
            event_name.to_string(),
            payload_json.to_string(),
            args.clone(),
        );
        let subs = svc.rpc.subscribers(event_name);
        drop(svc);
        (subs, core.services.clone())
    };

    if !subs.is_empty() {
        let mut snapshot = take_snapshot(core_arc, game.as_deref(), eng, &services);
        let ev = ActiveEvent {
            str_args: [
                event_name.to_string(),
                payload_json.to_string(),
                String::new(),
            ],
            payload: payload_json.as_bytes().to_vec(),
            ..Default::default()
        };

        for sub in subs {
            if !matches!(
                sub.runtime,
                PluginRuntimeKind::Wasm | PluginRuntimeKind::Python
            ) {
                continue;
            }
            let trigger = InvocationTrigger::RpcEvent {
                cb_id: sub.callback_id,
                event_name: event_name.to_string(),
            };
            run_callback(
                core_arc,
                game.as_deref_mut(),
                eng,
                &mut snapshot,
                &sub.owner_id,
                trigger,
                &ev,
                |i, ctx| i.call_event(sub.callback_id, ctx),
            );
        }
    }

    let _ = with_amxx_core(core_arc, game, eng, |amxx, eng, hooks| {
        amxx.dispatch_rpc_event(eng, hooks, event_name, &args);
    });
}

/// The most a chat text may take: with the sender and the end it fills the 192 bytes a client
/// reads.
const MAX_SAY_BYTES: usize = 190;

fn send_line(eng: &mut EngineApi<'_>, line: &HudMessageSpec) {
    if line.slot.is_some_and(|s| eng.is_client_active(s)) {
        cs_hooks::send_hud_message(eng, line);
    }
}

/// Sends what waited for the `ResetHUD` of a spawn or for a player to be in the game, and the status
/// lines that are due.
fn tick_screens_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let (ops, lines) = core_arc
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .screens
        .due(
            eng.clock(),
            |slot| game.as_deref().is_some_and(|g| g.hud_reset_pending(slot)),
            |slot| eng.is_client_active(slot),
        );
    for (mod_id, op) in ops {
        apply_ops_core(core_arc, game.as_deref_mut(), eng, &mod_id, vec![op]);
    }
    for line in lines {
        send_line(eng, &line);
    }
}

/// Runs `act` with the hooks of the game connected. While the game is inside a hook they are not,
/// and what a plugin causes there would pass by all others.
fn with_hooks<R>(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    act: impl FnOnce(Option<&mut GameState>, &mut EngineApi<'_>) -> R,
) -> R {
    let sink = || -> Box<dyn CsHookSink> { Box::new(ServerModHostSink::new(core_arc)) };
    let connected = game.as_deref_mut().is_some_and(|g| g.connect_hooks(sink));
    let result = act(game.as_deref_mut(), eng);
    if connected && let Some(g) = game {
        g.disconnect_hooks();
    }
    result
}

/// Does what a plugin asked for, with the hooks that follow from it. Says what changed.
fn apply_ops_core(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    mod_id: &str,
    ops: Vec<EngineOp>,
) -> Touched {
    if ops.is_empty() {
        return Touched::default();
    }
    if game.is_none() {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        if core.messages.asking() {
            core.messages.wait(mod_id, ops);
            return Touched::default();
        }
    }
    let ((), touched) = acting(core_arc, game, eng, mod_id, |game, eng| {
        let mut touched = Touched::default();
        ops.iter().for_each(|op| touched.op(op));
        run_ops(core_arc, game, eng, mod_id, ops);
        ((), touched)
    });
    touched
}

/// Runs what `mod_id` does to the game, with the hooks that follow from it. `act` says what it
/// changed.
fn acting<R>(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    mod_id: &str,
    act: impl FnOnce(Option<&mut GameState>, &mut EngineApi<'_>) -> (R, Touched),
) -> (R, Touched) {
    let lock = || core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let (calls, outer) = {
        let mut core = lock();
        (core.calls, core.acting.replace(mod_id.to_string()))
    };
    let (result, mut touched) = with_hooks(core_arc, game, eng, act);
    let mut core = lock();
    core.acting = outer;
    // Other plugins heard of it and may have done anything.
    touched.all |= core.calls != calls;
    (result, touched)
}

/// Makes an entity, unless a plugin is against it.
fn create_entity(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    class: &str,
) -> Option<EdictId> {
    let mut ev = ActiveEvent {
        str_args: [class.to_string(), String::new(), String::new()],
        ..Default::default()
    };
    let hook = HookId::EngCreateEntity;
    let pre = dispatch_hook_core(
        core_arc,
        game.as_deref_mut(),
        eng,
        hook,
        HookPhase::Pre,
        &ev,
    );
    if pre.action == HookAction::Supercede {
        return None;
    }
    let (memory, maker) = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let maker = core.acting.clone().unwrap_or_default();
        (Arc::clone(&core.entities), maker)
    };
    let created = cs_amxx::entities::create(eng, &memory, class, &maker);
    ev.i32_args[0] = created.map_or(-1, |id| i32::from(id.index));
    dispatch_hook_core(core_arc, game, eng, hook, HookPhase::Post, &ev);
    created.filter(|id| eng.ent(*id).is_some())
}

/// Removes an entity, unless a plugin is against it.
fn remove_entity(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    id: EdictId,
) {
    let ev = ActiveEvent {
        i32_args: [i32::from(id.index), 0, 0, 0, 0, 0],
        ..Default::default()
    };
    let hook = HookId::EngRemoveEntity;
    let pre = dispatch_hook_core(core_arc, game, eng, hook, HookPhase::Pre, &ev);
    if pre.action != HookAction::Supercede {
        eng.remove_entity(id);
    }
}

fn run_ops(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    mod_id: &str,
    ops: Vec<EngineOp>,
) {
    let ops = core_arc
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .screens
        .hold_back(mod_id, ops);
    for op in ops {
        match op {
            EngineOp::RegisterCommand { name } => {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(m) = core.mods.get_mut(mod_id) {
                    m.registered_commands.insert(name);
                }
            }
            EngineOp::CreateEntity { classname } => {
                create_entity(core_arc, game.as_deref_mut(), eng, &classname);
            }
            EngineOp::RemoveEntity { index } => {
                if let Some(id) = resolve_edict(eng, index) {
                    remove_entity(core_arc, game.as_deref_mut(), eng, id);
                }
            }
            EngineOp::SetHealth { index, health } => {
                if let Some(id) = resolve_edict(eng, index)
                    && let Some(vars) = eng.ent_mut(id)
                {
                    vars.health = health;
                }
            }
            EngineOp::SetOrigin { index, origin } => {
                if let Some(id) = resolve_edict(eng, index) {
                    eng.set_origin(id, Vec3::from_array(origin));
                }
            }
            EngineOp::SetAngles { index, angles } => {
                if let Some(id) = resolve_edict(eng, index) {
                    let angles = Vec3::from_array(angles);
                    if (1..=u16::from(eng.max_clients())).contains(&id.index) {
                        let slot = (id.index - 1) as u8;
                        cs_game::player::turn_view(game.as_deref_mut(), eng, slot, angles);
                    } else if let Some(vars) = eng.ent_mut(id) {
                        vars.angles = angles;
                    }
                }
            }
            EngineOp::SetVelocity { index, velocity } => {
                if let Some(id) = resolve_edict(eng, index)
                    && let Some(vars) = eng.ent_mut(id)
                {
                    vars.velocity = Vec3::from_array(velocity);
                }
            }
            EngineOp::SetFlags { index, flags } => {
                if let Some(id) = resolve_edict(eng, index)
                    && let Some(vars) = eng.ent_mut(id)
                {
                    vars.flags = crate::view::allowed_flags(vars.flags, flags);
                }
            }
            EngineOp::PrintClient { slot, text } => {
                let ev = ActiveEvent {
                    i32_args: [i32::from(slot), 0, 0, 0, 0, 0],
                    str_args: [text.clone(), String::new(), String::new()],
                    ..Default::default()
                };
                let res = dispatch_hook_core(
                    core_arc,
                    game.as_deref_mut(),
                    eng,
                    HookId::EngClientPrint,
                    HookPhase::Pre,
                    &ev,
                );
                if res.action == HookAction::Supercede {
                    continue;
                }
                eng.client_print(slot, &text);
            }
            EngineOp::PrintAll { text } => {
                eng.print_all(&text);
            }
            EngineOp::CenterPrint { slot, text } => {
                let ev = ActiveEvent {
                    i32_args: [slot.map_or(-1, i32::from), 0, 0, 0, 0, 0],
                    str_args: [text.clone(), String::new(), String::new()],
                    ..Default::default()
                };
                let res = dispatch_hook_core(
                    core_arc,
                    game.as_deref_mut(),
                    eng,
                    HookId::EngCenterPrint,
                    HookPhase::Pre,
                    &ev,
                );
                if res.action == HookAction::Supercede {
                    continue;
                }
                match slot {
                    Some(s) => eng.center_print(s, &text),
                    None => {
                        for s in 0..eng.max_clients() {
                            if eng.is_client_active(s) {
                                eng.center_print(s, &text);
                            }
                        }
                    }
                }
            }
            EngineOp::SayText { slot, text } => {
                // As `client_print_color`: the reader is the sender (`\x03` is the colour of the
                // sender's team), and the text starts with a colour.
                let colored = text.bytes().next().is_some_and(|b| b <= 4);
                let mut text = if colored { text } else { format!("\x01{text}") };
                text.truncate(text.floor_char_boundary(MAX_SAY_BYTES));
                for s in slot.map_or(0..eng.max_clients(), |s| s..s.saturating_add(1)) {
                    if eng.is_client_active(s) && !eng.is_fake_client(s) {
                        let msg = CsUserMsg::SayText {
                            sender_id: s + 1,
                            text: text.clone(),
                            params: Vec::new(),
                        };
                        let _ = eng.send_usermsg(MsgDest::One(s), &msg);
                    }
                }
            }
            EngineOp::ShowMenu {
                slot,
                keys,
                time_sec,
                mut text,
            } => {
                fit_screen(core_arc, eng, mod_id, "a menu", &mut text, MAX_MENU_BYTES);
                send_menu_text(eng, slot, keys, time_sec, &text);
            }
            EngineOp::SendCustomUserMsg { slot, name, data } => {
                let ev = ActiveEvent {
                    i32_args: [slot.map_or(-1, i32::from), 0, 0, 0, 0, 0],
                    str_args: [name.clone(), String::new(), String::new()],
                    payload: data.clone(),
                    ..Default::default()
                };
                let res = dispatch_hook_core(
                    core_arc,
                    game.as_deref_mut(),
                    eng,
                    HookId::EngSendUserMsg,
                    HookPhase::Pre,
                    &ev,
                );
                if res.action == HookAction::Supercede {
                    continue;
                }
                let dest = slot.map_or(MsgDest::All, MsgDest::One);
                let _ = eng.send_mod_usermsg(dest, &name, &data);
            }
            EngineOp::SetCvar { name, value } => {
                // A password is for the plugin that made it, and for the server's operator.
                let allowed = mod_id == CONSOLE_ID || {
                    let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                    core.cvars_made.shows(eng, mod_id, &name)
                };
                if allowed {
                    eng.set_cvar(&name, &value);
                } else {
                    warn!("[{mod_id}] may not set the protected cvar `{name}`");
                }
            }
            EngineOp::EmitSound {
                ent_index,
                channel,
                sample,
                volume,
                attenuation,
                pitch,
            } => {
                let sound = PluginSound {
                    sample,
                    channel,
                    volume,
                    attenuation,
                    pitch,
                };
                if let Some(id) = resolve_edict(eng, ent_index) {
                    let _ = emit_plugin_sound(core_arc, game.as_deref_mut(), eng, id, &sound);
                }
            }
            EngineOp::PrecacheSound { sample } => {
                cs_hooks::precache_plugin_sound(eng, &sample);
            }
            EngineOp::PrecacheFile(file) => cs_hooks::precache_plugin_file(eng, mod_id, &file),
            EngineOp::Live { name, args } => {
                let live = HostLive::new(core_arc, mod_id, game.as_deref_mut(), eng);
                if let (Err(why), _) = live.call(Vec::new(), &name, &args) {
                    warn!("[{mod_id}] {name}: {why}");
                    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                    if core.classes.is_loading(mod_id) {
                        declaration_failed(
                            &mut core,
                            mod_id,
                            eng.clock(),
                            format!("{name}: {why}"),
                        );
                    }
                }
            }
            EngineOp::Kick { slot, reason } => {
                let ev = ActiveEvent {
                    i32_args: [i32::from(slot), 0, 0, 0, 0, 0],
                    str_args: [reason.clone(), String::new(), String::new()],
                    ..Default::default()
                };
                let res = dispatch_hook_core(
                    core_arc,
                    game.as_deref_mut(),
                    eng,
                    HookId::EngKick,
                    HookPhase::Pre,
                    &ev,
                );
                if res.action == HookAction::Supercede {
                    continue;
                }
                eng.kick(slot, &reason);
            }
            EngineOp::ChangeLevel { map } => {
                let ev = ActiveEvent {
                    str_args: [map.clone(), String::new(), String::new()],
                    ..Default::default()
                };
                let res = dispatch_hook_core(
                    core_arc,
                    game.as_deref_mut(),
                    eng,
                    HookId::EngChangeLevel,
                    HookPhase::Pre,
                    &ev,
                );
                if res.action == HookAction::Supercede {
                    continue;
                }
                let _ = eng.change_level(&map);
            }
            EngineOp::ServerExec { line } => {
                execute_server_exec_line(core_arc, game.as_deref_mut(), eng, mod_id, &line, 0);
            }
            EngineOp::ClientExec { .. } => {}

            // --- ABI v2 CS / Fun / Engine / CStrike Natives ---
            EngineOp::SetPlayerHealth { slot, health } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_player_health(g, eng, slot, health);
                } else {
                    let id = eng.client_edict(slot);
                    if let Some(v) = eng.ent_mut(id) {
                        v.health = health;
                    }
                }
            }
            EngineOp::SetPlayerMaxHealth { slot, max_health } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_player_max_health(g, slot, max_health);
                }
            }
            EngineOp::SetPlayerArmor { slot, armor, kind } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_player_armor(g, eng, slot, armor, kind);
                }
            }
            EngineOp::SetPlayerMoney {
                slot,
                amount,
                flash,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_player_money(g, eng, slot, amount, flash);
                }
            }
            EngineOp::AddPlayerMoney { slot, delta, flash } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::add_player_money(g, eng, slot, delta, flash);
                }
            }
            EngineOp::SetPlayerScore {
                slot,
                frags,
                deaths,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_player_score(g, eng, slot, frags, deaths);
                }
            }
            EngineOp::SetPlayerTeam {
                slot,
                team,
                model_class,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = match team {
                        cs_mod_api::TeamKind::Spectator => {
                            cs_hooks::move_to_spectators(g, eng, slot)
                        }
                        team => cs_hooks::set_player_team(g, eng, slot, team, model_class),
                    };
                }
            }
            EngineOp::RespawnPlayer { slot } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::bring_back(g, eng, slot);
                }
            }
            EngineOp::SlapPlayer {
                slot,
                power,
                random_dir,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::slap_player(g, eng, slot, power, random_dir);
                }
            }
            EngineOp::SlayPlayer {
                slot,
                preserve_frags,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::slay_player(g, eng, slot, preserve_frags);
                }
            }
            EngineOp::DamagePlayer {
                victim,
                attacker,
                damage,
                bits,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::apply_damage(g, eng, victim, attacker, damage, bits);
                }
            }
            EngineOp::SetPlayerGodmode { slot, enabled } => {
                let _ = cs_hooks::set_player_godmode(eng, slot, enabled);
            }
            EngineOp::SetPlayerNoclip { slot, enabled } => {
                let _ = cs_hooks::set_player_noclip(eng, slot, enabled);
            }
            EngineOp::SetPlayerMaxspeed { slot, maxspeed } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_player_maxspeed(g, eng, slot, maxspeed);
                } else {
                    let id = eng.client_edict(slot);
                    if let Some(v) = eng.ent_mut(id) {
                        v.max_speed = maxspeed;
                    }
                }
            }
            EngineOp::SetPlayerGravity { slot, gravity } => {
                let _ = cs_hooks::set_player_gravity(eng, slot, gravity);
            }
            EngineOp::SetPlayerFootsteps { slot, silent } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_player_footsteps(g, slot, silent);
                }
            }
            EngineOp::SetPlayerRendering {
                slot,
                fx,
                rgb,
                mode,
                amount,
            } => {
                let _ = cs_hooks::set_player_rendering(eng, slot, fx, rgb, mode, amount);
            }
            EngineOp::SetPlayerModel { slot, model } => {
                if let Some(g) = game.as_deref_mut()
                    && let Some(model) = live::model_to_wear(core_arc, eng, mod_id, &model)
                {
                    let _ = cs_hooks::set_player_model(g, eng, slot, &model);
                }
            }
            EngineOp::ResetPlayerModel { slot } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::reset_player_model(g, eng, slot);
                }
            }
            EngineOp::GiveItem { slot, item } => {
                if let Some(g) = game.as_deref_mut() {
                    match live::item_class(&item) {
                        Some(class) => drop(cs_hooks::give_item(g, eng, slot, &class)),
                        None => warn!("[{mod_id}] there is no item `{item}` to give"),
                    }
                }
            }
            EngineOp::StripUserWeapons { slot } => {
                if let Some(g) = game.as_deref_mut() {
                    cs_hooks::strip_user_weapons(g, eng, slot);
                }
            }
            EngineOp::SetWeaponClip {
                slot,
                weapon_id,
                clip,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_weapon_clip(g, slot, weapon_id, clip);
                }
            }
            EngineOp::SetUserBpAmmo {
                slot,
                weapon_id,
                amount,
            } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_user_bpammo(g, eng, slot, weapon_id, amount);
                }
            }
            EngineOp::SetUserDefuser { slot, has } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_user_defuser(g, eng, slot, has);
                }
            }
            EngineOp::SetUserNvg { slot, has } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::set_user_nvg(g, eng, slot, has);
                }
            }
            EngineOp::DropSlot { slot, inv_slot } => {
                if let Some(g) = game.as_deref_mut() {
                    let _ = cs_hooks::drop_slot(g, eng, slot, inv_slot);
                }
            }
            EngineOp::RegisterCustomWeapon(spec) => {
                if let Some(g) = game.as_deref_mut() {
                    cs_hooks::register_custom_weapon(g, Some(eng), spec);
                } else {
                    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                    core.pending_custom_weapons.push(spec);
                }
            }
            EngineOp::GiveCustomWeapon { slot, id_name } => {
                if let Some(g) = game.as_deref_mut() {
                    if g.custom_weapons.get(&id_name).is_none() {
                        warn!("[{mod_id}] there is no custom weapon `{id_name}` to give");
                    }
                    let _ = cs_hooks::give_custom_weapon(g, eng, slot, &id_name);
                }
            }
            EngineOp::EmitVfx(vfx) => {
                cs_hooks::emit_vfx(eng, &vfx);
            }
            EngineOp::MenuDisplay(spec) => {
                let rendered = {
                    let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                    let mut svc = core.services.lock();
                    svc.menus.cover_with(spec.slot, spec.menu_id);
                    let rendered =
                        svc.menus
                            .display(spec.slot, spec.menu_id, spec.page, spec.time_sec);
                    svc.menus.set_end(spec.slot, menu_end(eng, spec.time_sec));
                    rendered
                };
                if let Some(rendered) = rendered {
                    if rendered.cut {
                        too_long(core_arc, eng, mod_id, "a page of a menu", MAX_MENU_BYTES);
                    }
                    send_rendered_menu(eng, &rendered);
                    live::leave_menu_of_game(game.as_deref_mut(), eng, rendered.slot);
                }
            }
            EngineOp::HudMessage(mut spec) => {
                let most = cs_hooks::MAX_HUD_BYTES;
                fit_screen(core_arc, eng, mod_id, "a HUD text", &mut spec.text, most);
                live::other_text(core_arc, eng, &spec);
                cs_hooks::send_hud_message(eng, &spec);
            }
            EngineOp::DhudMessage(mut spec) => {
                let most = cs_hooks::MAX_DHUD_BYTES;
                fit_screen(core_arc, eng, mod_id, "a dhud text", &mut spec.text, most);
                cs_hooks::send_dhud_message(eng, &spec);
            }
            EngineOp::PlainHud(mut spec) => {
                if eng.is_fake_client(spec.slot) {
                    continue;
                }
                let most = cs_hooks::MAX_HUD_BYTES;
                fit_screen(core_arc, eng, mod_id, "a HUD text", &mut spec.text, most);
                let line = {
                    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                    // The op before may have unloaded the mod.
                    let active = |m: &&HostedMod| m.status == ModStatus::Active;
                    let Some(owner) = core.mods.get(mod_id).filter(active) else {
                        continue;
                    };
                    if owner.package.client_wasm.is_some()
                        && core.screens.has_panel(spec.slot, mod_id)
                    {
                        continue;
                    }
                    core.screens.set_line(mod_id, spec, eng.clock())
                };
                if let Some(line) = line {
                    send_line(eng, &line);
                }
            }
            EngineOp::ShowMotd(mut spec) => {
                let most = cs_hooks::MAX_MOTD_BYTES;
                fit_screen(core_arc, eng, mod_id, "a MOTD", &mut spec.body, most);
                cs_hooks::send_motd_window(eng, &spec);
            }
            EngineOp::ScreenFade(spec) => {
                cs_hooks::send_screen_fade(eng, &spec);
            }
            EngineOp::ScreenShake(spec) => {
                cs_hooks::send_screen_shake(eng, &spec);
            }
            EngineOp::BarTime(spec) => {
                if let Some(g) = game.as_deref_mut() {
                    cs_hooks::send_bar_time(g, eng, &spec);
                } else {
                    let _ = eng
                        .send_usermsg(MsgDest::One(spec.slot), &CsUserMsg::BarTime(spec.seconds));
                }
            }
            EngineOp::RpcEmitEvent(ev) => {
                dispatch_rpc_event_core(
                    core_arc,
                    game.as_deref_mut(),
                    eng,
                    &ev.event_name,
                    &ev.payload_json,
                    ev.args,
                );
            }
            EngineOp::HttpPostJson(spec) => {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                let allowed = core
                    .mods
                    .get(mod_id)
                    .map(|m| m.package.manifest.http_hosts.clone())
                    .unwrap_or_default();
                if let Err(err) = core.webhooks.enqueue(mod_id, &allowed, spec) {
                    warn!(mod_id, %err, "rejected webhook request");
                }
            }
        }
    }
}

const MAX_SERVER_EXEC_DEPTH: u8 = 4;
const MAX_SERVER_EXEC_CFG_BYTES: usize = 256 * 1024;

fn clip_console_line(raw: &str) -> &str {
    let line = raw.split('\0').next().unwrap_or("");
    let mut end = line.len().min(cs_engine::MAX_CONSOLE_LINE);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}

fn split_single_line_commands(raw_line: &str, cmds: &mut Vec<String>) {
    let line = clip_console_line(raw_line);
    let bytes = line.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut in_quotes = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                let seg = line[start..i].trim();
                if !seg.is_empty() {
                    cmds.push(seg.to_string());
                }
                return;
            }
            if b == b';' {
                let seg = line[start..i].trim();
                if !seg.is_empty() {
                    cmds.push(seg.to_string());
                }
                i += 1;
                start = i;
                continue;
            }
        }
        i += 1;
    }
    if start < line.len() {
        let seg = line[start..].trim();
        if !seg.is_empty() {
            cmds.push(seg.to_string());
        }
    }
}

/// Splits a GoldSrc `server_exec` command buffer into individual commands (`Cbuf_Execute` style):
/// - clips at the first NUL byte and at [`cs_engine::MAX_CONSOLE_LINE`] bytes on a char boundary;
/// - splits physical lines on `\n`/`\r` first so an unclosed `"` never swallows subsequent lines;
/// - splits on `;` outside `"..."` quotes while preserving `;` and `//` inside quotes verbatim;
/// - strips `//` comments outside quotes through the end of the current line.
pub fn split_server_exec_commands(line: &str) -> Vec<String> {
    let clipped = clip_console_line(line);
    let mut cmds = Vec::new();
    for phys_line in clipped.split(['\n', '\r']) {
        split_single_line_commands(phys_line, &mut cmds);
    }
    cmds
}

/// Splits a multi-line `.cfg`/`.rc` buffer loaded by `exec` (up to [`MAX_SERVER_EXEC_CFG_BYTES`])
/// line-by-line, clipping each individual command line to [`cs_engine::MAX_CONSOLE_LINE`] and
/// resetting quote state on every newline (matching `cs-engine/src/cfgexec.rs`).
pub fn split_server_exec_cfg(cfg_text: &str) -> Vec<String> {
    let text = cfg_text.split('\0').next().unwrap_or("");
    let mut end = text.len().min(MAX_SERVER_EXEC_CFG_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut cmds = Vec::new();
    for phys_line in text[..end].split(['\n', '\r']) {
        split_single_line_commands(phys_line, &mut cmds);
    }
    cmds
}

fn resolve_exec_cfg_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains("..")
        || name.contains(':')
        || name.contains('\0')
    {
        return None;
    }
    let normalized = name.replace('\\', "/");
    if normalized
        .split('/')
        .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return None;
    }
    let lower = normalized.to_ascii_lowercase();
    if !(lower.ends_with(".cfg") || lower.ends_with(".rc")) {
        return None;
    }
    Some(normalized)
}

fn find_server_exec_client(eng: &EngineApi<'_>, query: &str) -> Option<u8> {
    let q = query.trim().trim_matches('"');
    if q.is_empty() {
        return None;
    }
    let max_clients = eng.max_clients();
    if let Some(rest) = q.strip_prefix('#') {
        let uid: i32 = rest.parse().ok()?;
        if let Some(slot) = (0..max_clients).find(|&s| {
            (eng.is_client_active(s) || !eng.client_auth_id(s).is_empty())
                && eng.client_userid(s) == uid
        }) {
            return Some(slot);
        }
        if uid >= 1 && uid <= i32::from(max_clients) {
            let slot = (uid - 1) as u8;
            if eng.is_client_active(slot) || !eng.client_auth_id(slot).is_empty() {
                return Some(slot);
            }
        }
        return None;
    }
    if let Ok(slot_1based) = q.parse::<u8>()
        && slot_1based >= 1
        && slot_1based <= max_clients
    {
        let slot = slot_1based - 1;
        if eng.is_client_active(slot) || !eng.client_auth_id(slot).is_empty() {
            return Some(slot);
        }
    }
    if let Some(slot) = (0..max_clients).find(|&s| {
        let auth = eng.client_auth_id(s);
        !auth.is_empty() && auth.eq_ignore_ascii_case(q)
    }) {
        return Some(slot);
    }
    let q_low = q.to_ascii_lowercase();
    if let Some(slot) = (0..max_clients).find(|&s| {
        eng.is_client_active(s)
            && eng
                .client_key(s, "name")
                .is_some_and(|n| n.eq_ignore_ascii_case(q))
    }) {
        return Some(slot);
    }
    let matches: Vec<u8> = (0..max_clients)
        .filter(|&s| {
            eng.is_client_active(s)
                && eng
                    .client_key(s, "name")
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&q_low))
        })
        .collect();
    if matches.len() == 1 {
        Some(matches[0])
    } else {
        None
    }
}

fn kick_client_with_hook(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
    reason: &str,
) {
    let ev = ActiveEvent {
        i32_args: [i32::from(slot), 0, 0, 0, 0, 0],
        str_args: [reason.to_string(), String::new(), String::new()],
        ..Default::default()
    };
    let res = dispatch_hook_core(core_arc, game, eng, HookId::EngKick, HookPhase::Pre, &ev);
    if res.action != HookAction::Supercede {
        eng.kick(slot, reason);
    }
}

fn plant_armed_c4_at(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    origin: Vec3,
    timer_override: Option<f32>,
) {
    let Some(g) = game else {
        return;
    };
    // Remove any previously planted C4 entities before placing the new armed bomb.
    let old_c4s: Vec<EdictId> = eng
        .entity_ids()
        .into_iter()
        .filter(|&eid| {
            eng.private::<Box<dyn cs_game::GameEntity>>(eid)
                .is_some_and(|e| e.is_planted_c4())
        })
        .collect();
    for eid in old_c4s {
        eng.remove_entity(eid);
    }

    let Some(tmp_id) = eng.create_entity("weapon_c4") else {
        return;
    };
    let timer_secs = timer_override
        .filter(|t| t.is_finite() && *t > 0.0)
        .unwrap_or_else(|| {
            let cv = eng.cvar_f32("mp_c4timer");
            if cv.is_finite() && cv >= 10.0 {
                cv
            } else {
                45.0
            }
        })
        .clamp(10.0, 90.0);
    if let Some(v) = eng.ent_mut(tmp_id) {
        v.origin = origin;
        v.targetname = "__csmod_plant_c4".to_string();
        v.speed = timer_secs;
    }
    let Some(mut ent) = cs_game::create_entity("weapon_c4") else {
        eng.remove_entity(tmp_id);
        return;
    };
    if !ent.spawn(eng, tmp_id, &[]) {
        eng.remove_entity(tmp_id);
        return;
    }

    // `WorldWeapon::use_` checks `g.players[0].is_some()`; temporarily borrow any connected player
    // slot if slot 0 is vacant so scripted planting still succeeds cleanly.
    let swapped_slot = if g.players[0].is_none() {
        let first_some = g.players.iter().position(Option::is_some);
        if let Some(s) = first_some {
            g.players.swap(0, s);
            Some(s)
        } else {
            None
        }
    } else {
        None
    };

    ent.use_(
        g,
        eng,
        tmp_id,
        None,
        None,
        cs_game::entity::UseType::Toggle,
        0.0,
    );

    if let Some(s) = swapped_slot {
        g.players.swap(0, s);
    }
    if eng.ent(tmp_id).is_some() {
        eng.remove_entity(tmp_id);
    }

    let planted_id = eng.entity_ids().into_iter().find(|&eid| {
        eng.private::<Box<dyn cs_game::GameEntity>>(eid)
            .is_some_and(|e| e.is_planted_live_c4())
    });
    if let Some(c4_id) = planted_id {
        let planted_origin = eng.ent(c4_id).map_or(origin, |v| v.origin);
        let _ = eng.send_usermsg(
            MsgDest::All,
            &CsUserMsg::BombDrop {
                origin: planted_origin,
                planted: true,
            },
        );
        let _ = eng.send_usermsg(
            MsgDest::All,
            &CsUserMsg::Scenario {
                active: true,
                sprite: "bombticking".to_string(),
                alpha: 255,
                flash: Some((140, 0)),
            },
        );
        let _ = eng.send_usermsg(
            MsgDest::All,
            &CsUserMsg::SendAudio {
                sender_id: 0,
                audio_code: "%!MRAD_BOMBPL".to_string(),
                pitch: 100,
            },
        );
        let _ = eng.send_usermsg(
            MsgDest::All,
            &CsUserMsg::TextMsg {
                dest: 4,
                message: "#Bomb_Planted".to_string(),
                params: Vec::new(),
            },
        );
        // Nobody planted it.
        let ctx = BombEventCtx {
            slot: None,
            origin: planted_origin.to_array(),
            has_kit: false,
        };
        let (hook, phase) = (HookId::BombPlanted, HookPhase::Post);
        dispatch_bomb_hook(core_arc, g, eng, hook, phase, &ctx);
    }
}

fn load_server_exec_cfg(core_arc: &Arc<Mutex<ServerModHostCore>>, rel: &str) -> Option<String> {
    let (configs_dir, mods_dir, from_storage) = {
        let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let from_storage = core.storage.load(&format!("cfg:{rel}"));
        (
            core.configs_dir.clone(),
            core.mods_dir.clone(),
            from_storage,
        )
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut candidates = Vec::new();
        if let Some(ref cfg_dir) = configs_dir {
            candidates.push(cfg_dir.join(rel));
            candidates.push(cfg_dir.join("configs").join(rel));
        }
        if let Some(ref m_dir) = mods_dir {
            candidates.push(m_dir.join(rel));
            if let Some(parent) = m_dir.parent() {
                candidates.push(parent.join(rel));
            }
        }
        for path in candidates {
            if let Ok(meta) = std::fs::metadata(&path)
                && meta.is_file()
                && meta.len() <= MAX_SERVER_EXEC_CFG_BYTES as u64
                && let Ok(bytes) = std::fs::read(&path)
            {
                return Some(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (configs_dir, mods_dir);
    from_storage.filter(|s| s.len() <= MAX_SERVER_EXEC_CFG_BYTES)
}

fn execute_server_exec_line(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    who: &str,
    line: &str,
    depth: u8,
) {
    if depth >= MAX_SERVER_EXEC_DEPTH {
        return;
    }
    for cmd_str in split_server_exec_commands(line) {
        execute_server_exec_single(core_arc, game.as_deref_mut(), eng, who, &cmd_str, depth);
    }
}

fn execute_server_exec_cfg(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    who: &str,
    cfg_text: &str,
    depth: u8,
) {
    if depth >= MAX_SERVER_EXEC_DEPTH {
        warn!("[{who}] `exec` goes more than {MAX_SERVER_EXEC_DEPTH} files deep: left out");
        return;
    }
    for cmd_str in split_server_exec_cfg(cfg_text) {
        execute_server_exec_single(core_arc, game.as_deref_mut(), eng, who, &cmd_str, depth);
    }
}

fn execute_server_exec_single(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    who: &str,
    cmd_str: &str,
    depth: u8,
) {
    let argv = cs_proto48::handshake::tokenize_goldsrc_line(cmd_str);
    let Some(first) = argv.first() else {
        return;
    };
    let verb = first.to_ascii_lowercase();
    match verb.as_str() {
        "changelevel" | "changelevel2" | "map" => {
            if let Some(map) = argv.get(1)
                && cs_engine::valid_map_name(map)
            {
                let ev = ActiveEvent {
                    str_args: [map.clone(), String::new(), String::new()],
                    ..Default::default()
                };
                let res = dispatch_hook_core(
                    core_arc,
                    game.as_deref_mut(),
                    eng,
                    HookId::EngChangeLevel,
                    HookPhase::Pre,
                    &ev,
                );
                if res.action != HookAction::Supercede {
                    let _ = eng.change_level(map);
                }
            }
        }
        "kick" => {
            if let Some(target) = argv.get(1)
                && let Some(slot) = find_server_exec_client(eng, target)
            {
                let reason = if argv.len() > 2 {
                    argv[2..].join(" ")
                } else {
                    "Kicked".to_string()
                };
                kick_client_with_hook(core_arc, game, eng, slot, &reason);
            }
        }
        "banid" => {
            let Some(minutes) = argv
                .get(1)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|m| m.is_finite() && *m >= 0.0)
            else {
                return;
            };
            let Some(target) = argv.get(2) else {
                return;
            };
            let kick_after = argv.get(3).is_some_and(|s| s.eq_ignore_ascii_case("kick"));
            let (auth_id, direct_slot) = if target.starts_with('#') {
                let Some(slot) = find_server_exec_client(eng, target) else {
                    return;
                };
                (eng.client_auth_id(slot).to_string(), Some(slot))
            } else {
                let matched_slot = (0..eng.max_clients()).find(|&s| {
                    let a = eng.client_auth_id(s);
                    !a.is_empty() && a.eq_ignore_ascii_case(target)
                });
                (target.clone(), matched_slot)
            };
            if auth_id.is_empty() {
                return;
            }
            let added = {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                core.ban_list.add_id(minutes, &auth_id, eng.clock()).is_ok()
            };
            if added && kick_after {
                let mut to_kick = Vec::new();
                for s in 0..eng.max_clients() {
                    let a = eng.client_auth_id(s);
                    if !a.is_empty() && a.eq_ignore_ascii_case(&auth_id) {
                        to_kick.push(s);
                    }
                }
                if let Some(ds) = direct_slot
                    && !to_kick.contains(&ds)
                {
                    to_kick.push(ds);
                }
                for slot in to_kick {
                    kick_client_with_hook(
                        core_arc,
                        game.as_deref_mut(),
                        eng,
                        slot,
                        "Kicked and banned",
                    );
                }
            }
        }
        "removeid" => {
            if let Some(auth_id) = argv.get(1) {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                let _ = core.ban_list.remove_id(auth_id);
            }
        }
        "addip" => {
            if let (Some(minutes), Some(pattern)) = (
                argv.get(1)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|m| m.is_finite() && *m >= 0.0),
                argv.get(2),
            ) {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                let _ = core.ban_list.add_ip(minutes, pattern, eng.clock());
            }
        }
        "removeip" => {
            if let Some(pattern) = argv.get(1) {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                let _ = core.ban_list.remove_ip(pattern);
            }
        }
        "exec" => {
            if let Some(raw_name) = argv.get(1) {
                let text = resolve_exec_cfg_name(raw_name)
                    .and_then(|rel| load_server_exec_cfg(core_arc, &rel));
                if let Some(cfg_text) = text {
                    execute_server_exec_cfg(core_arc, game, eng, who, &cfg_text, depth + 1);
                } else {
                    warn!(
                        "[{who}] cannot exec `{raw_name}`: a .cfg or .rc of at most \
                         {MAX_SERVER_EXEC_CFG_BYTES} bytes in the server's folders is needed"
                    );
                }
            }
        }
        "say" => {
            if argv.len() > 1 {
                let mut text = format!("Console: {}", argv[1..].join(" "));
                text.truncate(text.floor_char_boundary(MAX_SAY_BYTES - 1));
                text.push('\n');
                let msg = CsUserMsg::SayText {
                    sender_id: 0,
                    text,
                    params: Vec::new(),
                };
                let _ = eng.send_usermsg(MsgDest::All, &msg);
            }
        }
        "echo" => {
            eng.log_print(&argv[1..].join(" "));
        }
        "csmod_plant_c4" => {
            if let (Some(x), Some(y), Some(z)) = (
                argv.get(1).and_then(|s| s.parse::<f32>().ok()),
                argv.get(2).and_then(|s| s.parse::<f32>().ok()),
                argv.get(3).and_then(|s| s.parse::<f32>().ok()),
            ) && x.is_finite()
                && y.is_finite()
                && z.is_finite()
            {
                let timer_override = argv.get(4).and_then(|s| s.parse::<f32>().ok());
                plant_armed_c4_at(core_arc, game, eng, Vec3::new(x, y, z), timer_override);
            }
        }
        "mod_pause" => {
            if let Some(target) = argv.get(1) {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                live::pause(&mut core, target);
            }
        }
        "mod_unpause" => {
            if let Some(target) = argv.get(1) {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                live::unpause(&mut core, target);
            }
        }
        "mod_unload" => {
            if let Some(target) = argv.get(1) {
                let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                unload_mod_core(&mut core, target);
                core.forget_compiled();
            }
        }
        _ => {
            // No password as a cvar line, and none as an argument of an admin's command
            // (`amx_cvar rcon_password x`). The server's operator may type what they like.
            let mut words = argv.iter();
            if who != CONSOLE_ID
                && let Some(name) = words.find(|w| live::PluginCvars::protected(eng, w))
            {
                warn!("[{who}] server_exec may not touch the protected cvar `{name}`");
                return;
            }
            if let Some(value) = eng.cvar_str(first) {
                match argv.get(1) {
                    Some(value) => eng.set_cvar(first, value),
                    None if live::PluginCvars::protected(eng, first) => {
                        info!("\"{first}\" is not shown here");
                    }
                    None => info!("\"{first}\" is \"{value}\""),
                }
                return;
            }
            if let Some(Some(_)) =
                with_amxx_core(core_arc, game.as_deref_mut(), eng, |amxx, eng, hooks| {
                    amxx.dispatch_server_command(eng, hooks, &argv)
                })
            {
                return;
            }
            let ev = ActiveEvent {
                str_args: [
                    first.clone(),
                    argv.get(1).cloned().unwrap_or_default(),
                    argv.join(" "),
                ],
                ..Default::default()
            };
            let pre = dispatch_hook_core(
                core_arc,
                game.as_deref_mut(),
                eng,
                HookId::ServerCommand,
                HookPhase::Pre,
                &ev,
            );
            if pre.action != HookAction::Supercede && pre.action != HookAction::Handled {
                let _ = dispatch_hook_core(
                    core_arc,
                    game,
                    eng,
                    HookId::ServerCommand,
                    HookPhase::Post,
                    &ev,
                );
                let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                let mut mods = core.mods.values();
                if !mods.any(|m| m.registered_commands.contains(first.as_str())) {
                    warn!(
                        "[{who}] server_exec: `{first}` is no command for plugins: only cvars, \
                         changelevel, map, kick, banid, removeid, addip, removeip, exec, say, echo, \
                         mod_pause, mod_unpause, mod_unload and the commands of plugins"
                    );
                }
            } else if let Some(answer) = pre.override_str.filter(|a| !a.is_empty()) {
                info!("{answer}");
            }
        }
    }
}

#[derive(Debug)]
pub struct HookDispatchResult {
    pub action: HookAction,
    pub override_i32: Option<i32>,
    pub override_i32_2: Option<i32>,
    pub override_f32: Option<f32>,
    pub override_str: Option<String>,
}

impl Default for HookDispatchResult {
    fn default() -> Self {
        Self {
            action: HookAction::Continue,
            override_i32: None,
            override_i32_2: None,
            override_f32: None,
            override_str: None,
        }
    }
}

/// [`CsHookSink`] installed into [`CsGame`] by [`ModdedGame<CsGame>`] to dispatch every ReAPI
/// Pre/Post gameplay hook into [`ServerModHost`].
struct ServerModHostSink {
    core: Arc<Mutex<ServerModHostCore>>,
    wanted: Arc<HookMask>,
}

impl ServerModHostSink {
    /// `HookId::EntityUse` for the plugins that ask for it.
    fn tell_entity_use(
        &self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        call: &EntityUse,
    ) -> HookAction {
        let index = |id: Option<EdictId>| id.map_or(-1, |id| i32::from(id.index));
        let class = eng.ent(call.entity).map(|v| v.classname.clone());
        let ev = ActiveEvent {
            i32_args: [
                call.entity.index.into(),
                index(call.activator),
                index(call.caller),
                call.use_type as i32,
                0,
                0,
            ],
            f32_args: [call.value, 0.0, 0.0, 0.0],
            str_args: [class.unwrap_or_default(), String::new(), String::new()],
            ..Default::default()
        };
        dispatch_hook_core(&self.core, Some(g), eng, HookId::EntityUse, phase, &ev).action
    }

    fn new(core: &Arc<Mutex<ServerModHostCore>>) -> Self {
        let wanted = Arc::clone(&core.lock().unwrap_or_else(|e| e.into_inner()).hook_mask);
        Self {
            core: Arc::clone(core),
            wanted,
        }
    }

    /// Tells the plugins that are not AMXX about something that happens often.
    fn tell(
        &self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        hook: HookId,
        phase: HookPhase,
        event: impl FnOnce() -> ActiveEvent,
    ) -> HookDispatchResult {
        if !self.wanted.has(hook) {
            return HookDispatchResult::default();
        }
        dispatch_hook_core(&self.core, Some(g), eng, hook, phase, &event())
    }

    /// The same for an event of one player, or of a weapon of it; whether it is stopped.
    fn tell_stops(
        &self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        hook: HookId,
        phase: HookPhase,
        args: [i32; 4],
    ) -> bool {
        let [a, b, c, d] = args;
        let event = || ActiveEvent {
            i32_args: [a, b, c, d, 0, 0],
            ..Default::default()
        };
        let stopped = self.tell(g, eng, hook, phase, event).action == HookAction::Supercede;
        stopped && phase == HookPhase::Pre
    }
}

impl CsHookSink for ServerModHostSink {
    fn on_player_spawn(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerSpawnCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), 0, 0, 0, 0, 0],
            ..Default::default()
        };
        let lock = || self.core.lock().unwrap_or_else(|e| e.into_inner());
        let outer = lock().screens.spawning.replace(ctx.slot);
        if phase == HookPhase::Post {
            live::player_spawned(&self.core, g, eng, ctx.slot);
            let stats = &mut lock().tracks.stats;
            stats.spawned(usize::from(ctx.slot) + 1, eng.time());
        }
        let wasm_act =
            dispatch_hook_core(&self.core, Some(g), eng, HookId::PlayerSpawn, phase, &ev).action;
        {
            let screens = &mut lock().screens;
            screens.spawning = outer;
            screens.spawned(ctx.slot, eng.clock());
        }
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let ent = u16::from(ctx.slot) + 1;
        let amxx_res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_spawn(eng, hooks, ent, "player", post)
        });
        if amxx_res.is_none() && post {
            push_amxx_post_hook_core(
                &self.core,
                PendingAmxxPostHook::Spawn(ent, "player".to_string()),
            );
        }
        if !post && amxx_res.unwrap_or(0) >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_player_take_damage(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerTakeDamageCtx,
    ) -> HookAction {
        if phase == HookPhase::Pre
            && let Some(damage) = live::knife_damage(&self.core, ctx)
        {
            ctx.damage = damage;
        }
        if phase == HookPhase::Pre
            && ctx
                .attacker
                .is_some_and(|a| a != ctx.victim && live::spares(&self.core, ctx.victim, a))
        {
            return HookAction::Supercede;
        }
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.victim),
                ctx.attacker.map_or(-1, i32::from),
                i32::from(ctx.hitgroup),
                i32::from(ctx.weapon_id),
                ctx.damage_bits as i32,
                i32::from(ctx.team_attack),
            ],
            f32_args: [ctx.damage, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let res = dispatch_hook_core(
            &self.core,
            Some(g),
            eng,
            HookId::PlayerTakeDamage,
            phase,
            &ev,
        );
        let mut overridden = false;
        if phase == HookPhase::Pre {
            if res.action == HookAction::Supercede {
                return HookAction::Supercede;
            }
            if res.action == HookAction::Override {
                overridden = true;
                if let Some(dmg) = res.override_f32 {
                    ctx.damage = dmg.max(0.0);
                }
                if let Some(hg) = res.override_i32 {
                    ctx.hitgroup = hg.clamp(0, 15) as u8;
                }
            }
        }
        let post = phase == HookPhase::Post;
        let mut call = g.call;
        let amxx_res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            let r = Ham { amxx, eng, hooks }.take_damage(phase, ctx, &mut call);
            if post {
                amxx.dispatch_client_damage(
                    eng,
                    hooks,
                    ctx.attacker,
                    ctx.victim,
                    ctx.damage.round() as i32,
                    i32::from(ctx.weapon_id),
                    i32::from(ctx.hitgroup),
                    ctx.team_attack,
                );
            }
            r
        });
        if post {
            let (weapon, hitplace) = (i32::from(ctx.weapon_id), i32::from(ctx.hitgroup));
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.tracks.hurt(ctx.victim, ctx.attacker, weapon, hitplace);
            core.tracks.stats.damage(
                ctx.attacker.map_or(0, |a| usize::from(a) + 1),
                usize::from(ctx.victim) + 1,
                weapon,
                ctx.damage.round() as i32,
                hitplace,
            );
        }
        g.call = call;
        if !post && let Some((ham_ret, changed)) = amxx_res {
            if ham_ret >= HAM_SUPERCEDE {
                return HookAction::Supercede;
            }
            overridden |= changed;
        }
        if overridden {
            HookAction::Override
        } else {
            res.action
        }
    }

    fn on_player_damage_refused(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        ctx: &mut PlayerTakeDamageCtx,
    ) {
        let mut call = g.call;
        with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            Ham { amxx, eng, hooks }.take_damage(HookPhase::Post, ctx, &mut call)
        });
        g.call = call;
    }

    fn on_player_killed(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerKilledCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.victim),
                ctx.killer.map_or(-1, i32::from),
                i32::from(ctx.weapon_id),
                i32::from(ctx.hitgroup),
                i32::from(ctx.headshot),
                i32::from(ctx.team_kill),
            ],
            str_args: [ctx.weapon_name.clone(), String::new(), String::new()],
            ..Default::default()
        };
        let res = dispatch_hook_core(&self.core, Some(g), eng, HookId::PlayerKilled, phase, &ev);
        if phase == HookPhase::Pre
            && (res.action == HookAction::Supercede
                || live::infected(&self.core, g, eng, ctx.victim, ctx.killer))
        {
            return HookAction::Supercede;
        }
        if phase == HookPhase::Post {
            {
                let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                core.tracks.stats.death(
                    ctx.killer.map_or(0, |k| usize::from(k) + 1),
                    usize::from(ctx.victim) + 1,
                    i32::from(ctx.weapon_id),
                    i32::from(ctx.hitgroup),
                    ctx.team_kill,
                );
            }
            let _ = dispatch_hook_core(&self.core, Some(g), eng, HookId::PlayerDeath, phase, &ev);
        }
        let post = phase == HookPhase::Post;
        let mut call = g.call;
        let amxx_res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            let r = Ham { amxx, eng, hooks }.killed(phase, ctx, &mut call);
            if post {
                amxx.dispatch_client_death(
                    eng,
                    hooks,
                    ctx.killer,
                    ctx.victim,
                    i32::from(ctx.weapon_id),
                    i32::from(ctx.hitgroup),
                    ctx.team_kill,
                );
            }
            r
        });
        g.call = call;
        if amxx_res.is_none() && post {
            push_amxx_post_hook_core(&self.core, PendingAmxxPostHook::Killed(ctx.clone(), call));
        }
        if !post && amxx_res.unwrap_or(0) >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        res.action
    }

    fn on_player_pre_think(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerPreThinkCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.slot),
                i32::from(ctx.buttons),
                i32::from(ctx.oldbuttons),
                0,
                0,
                0,
            ],
            ..Default::default()
        };
        let wasm_act =
            dispatch_hook_core(&self.core, Some(g), eng, HookId::PlayerPreThink, phase, &ev).action;
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        if post {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.cameras.follow(eng, ctx.slot);
        }
        let amxx_ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_client_pre_think(eng, hooks, ctx.slot, post)
        })
        .unwrap_or(0);
        if !post && amxx_ret >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_player_post_think(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerPostThinkCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), 0, 0, 0, 0, 0],
            ..Default::default()
        };
        let wasm_act = dispatch_hook_core(
            &self.core,
            Some(g),
            eng,
            HookId::PlayerPostThink,
            phase,
            &ev,
        )
        .action;
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let amxx_ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_client_post_think(eng, hooks, ctx.slot, post)
        })
        .unwrap_or(0);
        if !post && amxx_ret >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_player_jump(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerJumpCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), 0, 0, 0, 0, 0],
            ..Default::default()
        };
        let wasm_act =
            dispatch_hook_core(&self.core, Some(g), eng, HookId::PlayerJump, phase, &ev).action;
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let amxx_ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_player_jump(eng, hooks, u16::from(ctx.slot) + 1, post)
        })
        .unwrap_or(0);
        if !post && amxx_ret >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_players_should_collide(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        ctx: &mut PlayersShouldCollideCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.slot_a),
                i32::from(ctx.slot_b),
                i32::from(ctx.should_collide),
                0,
                0,
                0,
            ],
            ..Default::default()
        };
        let res = dispatch_hook_core(
            &self.core,
            Some(g),
            eng,
            HookId::PlayersShouldCollide,
            HookPhase::Pre,
            &ev,
        );
        if matches!(res.action, HookAction::Override | HookAction::Supercede) {
            if let Some(v) = res.override_i32 {
                ctx.should_collide = v != 0;
            } else if res.action == HookAction::Supercede {
                ctx.should_collide = false;
            }
        }
        res.action
    }

    fn on_can_buy_item(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut CanBuyItemCtx,
    ) -> HookAction {
        let refused = phase == HookPhase::Pre && !live::may_have(&self.core, ctx.slot, ctx.item_id);
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.slot),
                i32::from(ctx.item_id),
                ctx.price,
                0,
                0,
                0,
            ],
            ..Default::default()
        };
        // The plugins hear of it all the same, so that they can tell the player why.
        let res = dispatch_hook_core(&self.core, Some(g), eng, HookId::CanBuyItem, phase, &ev);
        if refused {
            return HookAction::Supercede;
        }
        if phase == HookPhase::Pre
            && res.action == HookAction::Override
            && let Some(new_price) = res.override_i32
        {
            ctx.price = new_price.max(0);
        }
        res.action
    }

    fn on_buy(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        slot: u8,
        item: i32,
        attempt: bool,
    ) -> HookAction {
        if attempt {
            let args = [i32::from(slot), item, 0, 0];
            if self.tell_stops(g, eng, HookId::BuyAttempt, HookPhase::Pre, args) {
                return HookAction::Supercede;
            }
        }
        let stopped = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.on_buy(eng, hooks, slot, item, attempt)
        });
        match stopped {
            Some(true) => HookAction::Supercede,
            _ => HookAction::Continue,
        }
    }

    fn on_internal_command(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        slot: u8,
        command: &str,
    ) -> HookAction {
        let stopped = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.on_internal_command(eng, hooks, slot, command)
        });
        match stopped {
            Some(true) => HookAction::Supercede,
            _ => HookAction::Continue,
        }
    }

    fn on_can_have_player_item(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut CanHavePlayerItemCtx,
    ) -> HookAction {
        if phase == HookPhase::Pre && !live::may_have(&self.core, ctx.slot, ctx.weapon_id) {
            return HookAction::Supercede;
        }
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), i32::from(ctx.weapon_id), 0, 0, 0, 0],
            ..Default::default()
        };
        let wasm_act = dispatch_hook_core(
            &self.core,
            Some(g),
            eng,
            HookId::CanHavePlayerItem,
            phase,
            &ev,
        )
        .action;
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(ctx.weapon_id);
        let wpn_ent = encode_weapon_ent(ctx.slot, ctx.weapon_id) as u16;
        let amxx_res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            Ham { amxx, eng, hooks }.attach(phase, wpn_ent, cls, &mut ctx.slot)
        });
        if amxx_res.is_none() && post {
            push_amxx_post_hook_core(
                &self.core,
                PendingAmxxPostHook::ItemAttachToPlayer(wpn_ent, cls.to_string(), ctx.slot),
            );
        }
        if !post && amxx_res.unwrap_or(0) >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_weapon_deploy(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut WeaponEventCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), i32::from(ctx.weapon_id), 0, 0, 0, 0],
            ..Default::default()
        };
        // A weapon that could not be deployed: only the original function has been called.
        let failed = g.call.returned == Some(0);
        if phase == HookPhase::Post && !failed {
            live::weapon_deployed(&self.core, g, eng, ctx.slot);
        }
        let wasm_act = if failed {
            HookAction::Continue
        } else {
            dispatch_hook_core(&self.core, Some(g), eng, HookId::WeaponDeploy, phase, &ev).action
        };
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(ctx.weapon_id);
        let wpn_ent = encode_weapon_ent(ctx.slot, ctx.weapon_id) as u16;
        let mut call = g.call;
        let amxx_res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            Ham { amxx, eng, hooks }.deploy(phase, wpn_ent, cls, &mut call)
        });
        g.call = call;
        if amxx_res.is_none() && post {
            push_amxx_post_hook_core(
                &self.core,
                PendingAmxxPostHook::ItemDeploy(wpn_ent, cls.to_string(), call),
            );
        }
        if !post && amxx_res.unwrap_or(0) >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_weapon_primary_attack(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut WeaponEventCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), i32::from(ctx.weapon_id), 0, 0, 0, 0],
            ..Default::default()
        };
        let wasm_act = dispatch_hook_core(
            &self.core,
            Some(g),
            eng,
            HookId::WeaponPrimaryAttack,
            phase,
            &ev,
        )
        .action;
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(ctx.weapon_id);
        let wpn_ent = encode_weapon_ent(ctx.slot, ctx.weapon_id) as u16;
        let amxx_ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_weapon_primary_attack(eng, hooks, wpn_ent, cls, post)
        })
        .unwrap_or(0);
        if !post && amxx_ret >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_weapon_reload(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut WeaponEventCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), i32::from(ctx.weapon_id), 0, 0, 0, 0],
            ..Default::default()
        };
        let wasm_act =
            dispatch_hook_core(&self.core, Some(g), eng, HookId::WeaponReload, phase, &ev).action;
        if phase == HookPhase::Pre && wasm_act == HookAction::Supercede {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(ctx.weapon_id);
        let wpn_ent = encode_weapon_ent(ctx.slot, ctx.weapon_id) as u16;
        let amxx_ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_weapon_reload(eng, hooks, wpn_ent, cls, post)
        })
        .unwrap_or(0);
        if !post && amxx_ret >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        wasm_act
    }

    fn on_player_say(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerSayCtx,
    ) -> HookAction {
        if phase == HookPhase::Pre {
            let handled_lang = {
                let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
                let services = core.services.clone();
                let mut svc = services.lock();
                handle_lang_chat_command(
                    &mut svc.lang,
                    eng,
                    ctx.slot,
                    &ctx.message,
                    &mut *core.storage,
                )
            };
            if handled_lang || live::said_in_chat(&self.core, ctx.slot, &ctx.message) {
                return HookAction::Supercede;
            }
        }
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), i32::from(ctx.team_only), 0, 0, 0, 0],
            str_args: [ctx.message.clone(), String::new(), String::new()],
            ..Default::default()
        };
        let res = dispatch_hook_core(&self.core, Some(g), eng, HookId::PlayerSay, phase, &ev);
        if phase == HookPhase::Pre
            && res.action == HookAction::Override
            && let Some(rewritten) = res.override_str
        {
            ctx.message = rewritten;
        }
        res.action
    }

    fn on_menu_select(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut MenuSelectCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.slot),
                ctx.menu_id as i32,
                ctx.item_index as i32,
                0,
                0,
                0,
            ],
            str_args: [ctx.info.clone(), String::new(), String::new()],
            ..Default::default()
        };
        dispatch_hook_core(&self.core, Some(g), eng, HookId::MenuSelect, phase, &ev).action
    }

    fn on_freeze_time_end(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
    ) -> HookAction {
        let ev = ActiveEvent::default();
        dispatch_hook_core(&self.core, Some(g), eng, HookId::FreezeTimeEnd, phase, &ev).action
    }

    fn on_round_start(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut RoundStartCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [ctx.round_num as i32, 0, 0, 0, 0, 0],
            ..Default::default()
        };
        if phase == HookPhase::Pre {
            live::round_starts(&self.core, g, eng);
        }
        dispatch_hook_core(&self.core, Some(g), eng, HookId::RoundStart, phase, &ev).action
    }

    fn on_round_end(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut RoundEndCtx,
    ) -> HookAction {
        if phase == HookPhase::Pre && live::stops_end(&self.core, g) {
            return HookAction::Supercede;
        }
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.winner),
                i32::from(ctx.reason),
                ctx.bonus,
                0,
                0,
                0,
            ],
            ..Default::default()
        };
        dispatch_hook_core(&self.core, Some(g), eng, HookId::RoundEnd, phase, &ev).action
    }

    fn on_bomb_planting(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut BombEventCtx,
    ) -> HookAction {
        dispatch_bomb_hook(&self.core, g, eng, HookId::BombPlanting, phase, ctx)
    }

    fn on_bomb_planted(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut BombEventCtx,
    ) -> HookAction {
        dispatch_bomb_hook(&self.core, g, eng, HookId::BombPlanted, phase, ctx)
    }

    fn on_bomb_defusing(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut BombEventCtx,
    ) -> HookAction {
        dispatch_bomb_hook(&self.core, g, eng, HookId::BombDefusing, phase, ctx)
    }

    fn on_bomb_defused(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut BombEventCtx,
    ) -> HookAction {
        dispatch_bomb_hook(&self.core, g, eng, HookId::BombDefused, phase, ctx)
    }

    fn on_bomb_exploded(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut BombEventCtx,
    ) -> HookAction {
        dispatch_bomb_hook(&self.core, g, eng, HookId::BombExploded, phase, ctx)
    }

    fn on_hostage_touched(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut HostageEventCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), i32::from(ctx.ent_index), 0, 0, 0, 0],
            ..Default::default()
        };
        dispatch_hook_core(&self.core, Some(g), eng, HookId::HostageTouched, phase, &ev).action
    }

    fn on_hostage_rescued(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut HostageEventCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [i32::from(ctx.slot), i32::from(ctx.ent_index), 0, 0, 0, 0],
            ..Default::default()
        };
        dispatch_hook_core(&self.core, Some(g), eng, HookId::HostageRescued, phase, &ev).action
    }

    fn on_grenade_throw(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut GrenadeThrowCtx,
    ) -> HookAction {
        let ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.slot),
                i32::from(ctx.weapon_id),
                i32::from(ctx.ent_index),
                0,
                0,
                0,
            ],
            ..Default::default()
        };
        let act =
            dispatch_hook_core(&self.core, Some(g), eng, HookId::GrenadeThrow, phase, &ev).action;
        if phase == HookPhase::Post {
            let _ = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
                amxx.dispatch_grenade_throw(eng, hooks, ctx.slot, ctx.ent_index, ctx.weapon_id);
            });
        }
        act
    }

    fn on_bot_joined(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8) {
        let _ = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.on_client_put_in_server(eng, hooks, slot);
        });
        tell_authorized(&self.core, Some(g), eng, slot);
        let ev = ActiveEvent {
            i32_args: [slot.into(), i32::from(slot) + 1, 0, 0, 0, 0],
            ..Default::default()
        };
        let (hook, phase) = (HookId::ClientPutInServer, HookPhase::Post);
        let _ = dispatch_hook_core(&self.core, Some(g), eng, hook, phase, &ev);
    }

    fn on_entity_use(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        call: &mut EntityUse,
    ) -> HookAction {
        let amxx = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.amxx.clone()
        };
        // Things are used all the time: without a hook there is nothing to prepare.
        let ham = amxx.is_some_and(|amxx| {
            amxx.try_lock()
                .is_ok_and(|amxx| amxx.hooks_ham(HamFunction::Use))
        });
        let native = if self.wanted.has(HookId::EntityUse) {
            self.tell_entity_use(g, eng, phase, call)
        } else {
            HookAction::Continue
        };
        if phase == HookPhase::Pre && native == HookAction::Supercede {
            return native;
        }
        if !ham {
            return native;
        }
        let status = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            Ham { amxx, eng, hooks }.use_(phase, call)
        });
        if phase == HookPhase::Pre && status.unwrap_or(0) >= HAM_SUPERCEDE {
            return HookAction::Supercede;
        }
        native
    }

    fn on_player_trace_attack(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        victim_slot: u8,
        attacker: Option<u8>,
        damage: &mut f32,
        dir: &mut Vec3,
        damage_bits: &mut u32,
        hitgroup: i32,
    ) -> HookAction {
        let event = || ActiveEvent {
            i32_args: [
                i32::from(victim_slot),
                attacker.map_or(-1, i32::from),
                hitgroup,
                0,
                *damage_bits as i32,
                0,
            ],
            f32_args: [*damage, dir.x, dir.y, dir.z],
            ..Default::default()
        };
        let native = self.tell(g, eng, HookId::PlayerTraceAttack, phase, event);
        if phase == HookPhase::Pre {
            if native.action == HookAction::Supercede {
                return HookAction::Supercede;
            }
            if native.action == HookAction::Override
                && let Some(d) = native.override_f32.filter(|d| d.is_finite())
            {
                *damage = d.max(0.0);
            }
            if native.action == HookAction::Override
                && let Some(group) = native.override_i32
                && let Some(trace) = &mut g.call.trace
            {
                trace.trace.hitgroup = group.clamp(0, 8); // the last one is the shield
            }
        }
        let post = phase == HookPhase::Post;
        let mut call = g.call;
        let ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            let values = (damage, dir, damage_bits);
            Ham { amxx, eng, hooks }.trace_attack(phase, victim_slot, values, &mut call)
        });
        g.call = call;
        if !post && ret.is_some_and(|r| r >= HAM_SUPERCEDE) {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }

    fn listens(&self, hook: HookId) -> bool {
        self.wanted.has(hook)
    }

    fn on_bullet(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        hit: &BulletHit,
    ) -> HookAction {
        let (start, end) = (hit.start.to_array(), hit.end.to_array());
        let event = || ActiveEvent {
            i32_args: [
                i32::from(hit.shooter.index),
                i32::from(hit.hit.index),
                i32::from(hit.weapon_id),
                hit.hitgroup,
                0,
                0,
            ],
            f32_args: [hit.damage, start[0], start[1], start[2]],
            more_f32: [end, hit.normal.to_array()].concat(),
            ..Default::default()
        };
        self.tell(g, eng, HookId::Bullet, HookPhase::Pre, event)
            .action
    }

    fn on_entity_take_damage(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        event: &EntityDamage,
        damage: &mut f32,
    ) -> HookAction {
        let index = |id: Option<EdictId>| id.map_or(0, |id| i32::from(id.index));
        let args = || ActiveEvent {
            i32_args: [
                index(Some(event.entity)),
                index(event.inflictor),
                index(event.attacker),
                event.bits as i32,
                event.hurts.into(),
                0,
            ],
            f32_args: [*damage, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let said = self.tell(g, eng, HookId::EntityTakeDamage, phase, args);
        if phase == HookPhase::Pre
            && said.action == HookAction::Override
            && let Some(new) = said.override_f32.filter(|d| d.is_finite())
        {
            *damage = new.max(0.0);
        }
        said.action
    }

    fn on_win_check(&mut self, g: &GameState) -> HookAction {
        match live::holds_round(&self.core, g) {
            true => HookAction::Supercede,
            false => HookAction::Continue,
        }
    }

    fn on_round_end_check(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>) -> HookAction {
        match self.tell_stops(g, eng, HookId::RoundEndCheck, HookPhase::Pre, [0; 4]) {
            true => HookAction::Supercede,
            false => HookAction::Continue,
        }
    }

    fn on_player_blind(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        slot: u8,
        attacker: Option<u8>,
        alpha: i32,
        [seconds, hold]: [f32; 2],
    ) -> HookAction {
        let event = || ActiveEvent {
            i32_args: [slot.into(), attacker.map_or(-1, i32::from), alpha, 0, 0, 0],
            f32_args: [seconds, hold, 0.0, 0.0],
            ..Default::default()
        };
        let (hook, phase) = (HookId::PlayerBlind, HookPhase::Pre);
        self.tell(g, eng, hook, phase, event).action
    }

    fn on_team_change(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        slot: u8,
        old: u8,
        new: u8,
    ) {
        let args = [i32::from(slot), i32::from(old), i32::from(new), 0];
        self.tell_stops(g, eng, HookId::TeamChange, HookPhase::Post, args);
    }

    fn on_weapon_box_dropped(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        ent: EdictId,
        owner: Option<u8>,
        weapon_id: u8,
    ) {
        let args = [
            i32::from(ent.index),
            owner.map_or(-1, i32::from),
            i32::from(weapon_id),
            0,
        ];
        live::box_dropped(&self.core, g, eng, ent, (owner, weapon_id));
        self.tell_stops(g, eng, HookId::WeaponBoxDropped, HookPhase::Post, args);
    }

    fn on_spawn_point(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        slot: u8,
        team: u8,
    ) -> Option<EdictId> {
        let event = || ActiveEvent {
            i32_args: [i32::from(slot), i32::from(team), 0, 0, 0, 0],
            ..Default::default()
        };
        let said = self.tell(g, eng, HookId::SpawnPoint, HookPhase::Pre, event);
        let index = said
            .override_i32
            .filter(|_| said.action == HookAction::Override)?;
        // The world and the players are no places to spawn.
        let index = u16::try_from(index)
            .ok()
            .filter(|i| *i > u16::from(eng.max_clients()))?;
        resolve_edict(eng, index)
    }

    fn on_player_round_respawn(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        slot: u8,
    ) -> HookAction {
        if self.tell_stops(
            g,
            eng,
            HookId::PlayerRespawn,
            phase,
            [i32::from(slot), 0, 0, 0],
        ) {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let ent = u16::from(slot) + 1;
        let res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_cs_round_respawn(eng, hooks, ent, post)
        });
        if res.is_none() && post {
            push_amxx_post_hook_core(&self.core, PendingAmxxPostHook::CsRoundRespawn(ent));
        }
        if !post && res.unwrap_or(0) >= HAM_SUPERCEDE {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }

    fn on_player_reset_max_speed(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        slot: u8,
    ) -> HookAction {
        if self.tell_stops(
            g,
            eng,
            HookId::PlayerResetMaxSpeed,
            phase,
            [i32::from(slot), 0, 0, 0],
        ) {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let ent = u16::from(slot) + 1;
        let res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_cs_player_reset_max_speed(eng, hooks, ent, post)
        });
        if res.is_none() && post {
            push_amxx_post_hook_core(&self.core, PendingAmxxPostHook::CsPlayerResetMaxSpeed(ent));
        }
        if !post && res.unwrap_or(0) >= HAM_SUPERCEDE {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }

    fn on_player_duck(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        slot: u8,
    ) -> HookAction {
        if self.tell_stops(
            g,
            eng,
            HookId::PlayerDuck,
            phase,
            [i32::from(slot), 0, 0, 0],
        ) {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_player_duck(eng, hooks, u16::from(slot) + 1, post)
        })
        .unwrap_or(0);
        if !post && ret >= HAM_SUPERCEDE {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }

    fn on_weapon_secondary_attack(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut WeaponEventCtx,
    ) -> HookAction {
        if self.tell_stops(
            g,
            eng,
            HookId::WeaponSecondaryAttack,
            phase,
            [i32::from(ctx.slot), i32::from(ctx.weapon_id), 0, 0],
        ) {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(ctx.weapon_id);
        let wpn_ent = encode_weapon_ent(ctx.slot, ctx.weapon_id) as u16;
        let ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_weapon_secondary_attack(eng, hooks, wpn_ent, cls, post)
        })
        .unwrap_or(0);
        if !post && ret >= HAM_SUPERCEDE {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }

    fn on_weapon_idle(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut WeaponEventCtx,
    ) -> HookAction {
        if self.tell_stops(
            g,
            eng,
            HookId::WeaponIdle,
            phase,
            [i32::from(ctx.slot), i32::from(ctx.weapon_id), 0, 0],
        ) {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(ctx.weapon_id);
        let wpn_ent = encode_weapon_ent(ctx.slot, ctx.weapon_id) as u16;
        let ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_weapon_idle(eng, hooks, wpn_ent, cls, post)
        })
        .unwrap_or(0);
        if !post && ret >= HAM_SUPERCEDE {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }

    fn on_weapon_holster(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut WeaponEventCtx,
    ) -> HookAction {
        if self.tell_stops(
            g,
            eng,
            HookId::WeaponHolster,
            phase,
            [i32::from(ctx.slot), i32::from(ctx.weapon_id), 0, 0],
        ) {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(ctx.weapon_id);
        let wpn_ent = encode_weapon_ent(ctx.slot, ctx.weapon_id) as u16;
        let res = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_item_holster(eng, hooks, wpn_ent, cls, post)
        });
        if res.is_none() && post {
            push_amxx_post_hook_core(
                &self.core,
                PendingAmxxPostHook::ItemHolster(wpn_ent, cls.to_string()),
            );
        }
        if !post && res.unwrap_or(0) >= HAM_SUPERCEDE {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }

    fn on_weapon_send_anim(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        slot: u8,
        weapon_id: u8,
    ) -> HookAction {
        let mut call = g.call;
        if self.tell_stops(
            g,
            eng,
            HookId::WeaponAnimation,
            phase,
            [
                i32::from(slot),
                i32::from(weapon_id),
                call.anim,
                i32::from(call.skiplocal),
            ],
        ) {
            return HookAction::Supercede;
        }
        let post = phase == HookPhase::Post;
        let cls = weapon_id_to_classname(weapon_id);
        let wpn_ent = encode_weapon_ent(slot, weapon_id) as u16;
        let ret = with_amxx_core(&self.core, Some(g), eng, |amxx, eng, hooks| {
            Ham { amxx, eng, hooks }.send_weapon_anim(phase, wpn_ent, cls, &mut call)
        })
        .unwrap_or(0);
        g.call = call;
        if !post && ret >= HAM_SUPERCEDE {
            HookAction::Supercede
        } else {
            HookAction::Continue
        }
    }
}

fn dispatch_bomb_hook(
    core: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    hook: HookId,
    phase: HookPhase,
    ctx: &BombEventCtx,
) -> HookAction {
    let ev = ActiveEvent {
        i32_args: [
            ctx.slot.map_or(-1, i32::from),
            i32::from(ctx.has_kit),
            0,
            0,
            0,
            0,
        ],
        f32_args: [ctx.origin[0], ctx.origin[1], ctx.origin[2], 0.0],
        ..Default::default()
    };
    let act = dispatch_hook_core(core, Some(g), eng, hook, phase, &ev).action;
    if phase == HookPhase::Post {
        let _ = with_amxx_core(core, Some(g), eng, |amxx, eng, hooks| match hook {
            HookId::BombPlanting => {
                if let Some(s) = ctx.slot {
                    amxx.dispatch_bomb_planting(eng, hooks, s);
                }
            }
            HookId::BombPlanted => {
                if let Some(s) = ctx.slot {
                    amxx.dispatch_bomb_planted(eng, hooks, s);
                }
            }
            HookId::BombDefusing => {
                if let Some(s) = ctx.slot {
                    amxx.dispatch_bomb_defusing(eng, hooks, s);
                }
            }
            HookId::BombDefused => {
                if let Some(s) = ctx.slot {
                    amxx.dispatch_bomb_defused(eng, hooks, s);
                }
            }
            HookId::BombExploded => {
                amxx.dispatch_bomb_explode(eng, hooks, ctx.slot, None);
            }
            _ => {}
        });
    }
    act
}

/// [`GameDll`] wrapper weaving [`ServerModHost`] pre/post hookchains (and automatic
/// [`CsHookSink`] attachment when wrapping [`CsGame`]) around any inner game.
pub struct ModdedGame<G: GameDll + 'static> {
    pub inner: G,
    pub host: ServerModHost,
    hook_mask: Arc<HookMask>,
    was_client_command_claimed: bool,
    pending_catalog_slots: BTreeSet<u8>,
    /// What AMXX plugins hook of the calls below, as of this frame.
    amxx_structs: StructForwards,
    /// The cvars of which the plugins know, while one listens to their changes.
    told_cvars: Option<Arc<BTreeMap<String, String>>>,
}

impl<G: GameDll + 'static> ModdedGame<G> {
    pub fn new(mut inner: G, host: ServerModHost) -> Self {
        if let Some(cs_game) = (&mut inner as &mut dyn Any).downcast_mut::<CsGame>() {
            cs_game.set_hook_sink(Box::new(ServerModHostSink::new(&host.core_arc())));
        }
        let hook_mask = host.hook_mask_arc();
        Self {
            inner,
            host,
            hook_mask,
            was_client_command_claimed: false,
            pending_catalog_slots: BTreeSet::new(),
            amxx_structs: StructForwards::default(),
            told_cvars: None,
        }
    }

    /// `run_usercmd`; before the game runs the command plugins can change it.
    fn ask_about_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        cmd: &GoldSrcUserCmd,
        phase: HookPhase,
    ) -> (HookDispatchResult, Option<Subject>) {
        let ev = ActiveEvent {
            i32_args: [slot.into(), cmd.buttons.into(), cmd.msec.into(), 0, 0, 0],
            ..Default::default()
        };
        let core = self.host.core_arc();
        let subject = Subject::Command(Box::new(cmd.clone()));
        live::fields::about(&core, subject, phase == HookPhase::Pre, || {
            dispatch_hook_core(
                &core,
                self.cs_state_mut(),
                eng,
                HookId::RunUsercmd,
                phase,
                &ev,
            )
        })
    }

    /// `FM_CmdStart` before (`post` false) or after the game has started the command.
    fn amxx_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        cmd: &mut GoldSrcUserCmd,
        seed: u32,
        post: bool,
    ) -> bool {
        let core_arc = self.host.core_arc();
        with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.forward_command(eng, hooks, slot, cmd, seed, post)
        })
        .unwrap_or(false)
    }

    fn amxx_client_data(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        data: &mut GoldSrcClientData,
        post: bool,
    ) -> bool {
        let core_arc = self.host.core_arc();
        with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.forward_client_data(eng, hooks, slot, data, post)
        })
        .unwrap_or(false)
    }

    fn amxx_full_pack(
        &mut self,
        eng: &mut EngineApi<'_>,
        ctx: &FullPackCtx<'_>,
        state: &mut GoldSrcEntityState,
        sent: Option<bool>,
    ) -> Option<bool> {
        let core_arc = self.host.core_arc();
        with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.forward_full_pack(eng, hooks, ctx, state, sent)
        })
        .flatten()
    }

    fn game_client_data(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> GoldSrcClientData {
        if !self.amxx_structs.client_data {
            return self.inner.update_client_data(eng, slot);
        }
        let mut data = GoldSrcClientData::default();
        if !self.amxx_client_data(eng, slot, &mut data, false) {
            data = self.inner.update_client_data(eng, slot);
        }
        self.amxx_client_data(eng, slot, &mut data, true);
        data
    }

    fn game_full_pack(
        &mut self,
        eng: &mut EngineApi<'_>,
        ctx: &FullPackCtx<'_>,
        state: &mut GoldSrcEntityState,
    ) -> bool {
        if !self.amxx_structs.full_pack {
            return self.inner.add_to_full_pack(eng, ctx, state);
        }
        let sent = match self.amxx_full_pack(eng, ctx, state, None) {
            Some(sent) => sent,
            None => self.inner.add_to_full_pack(eng, ctx, state),
        };
        self.amxx_full_pack(eng, ctx, state, Some(sent))
            .unwrap_or(sent)
    }

    /// Runs what the plugins wait for that is no hook: loads, web answers, timers, screens and
    /// the classes for whole features.
    fn tick_plugins(&mut self, eng: &mut EngineApi<'_>) {
        let core_arc = self.host.core_arc();
        {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            core.tracks.sync(eng);
            core.messages.new_frame();
            core.classes.drop_hit_rules(eng);
        }
        live::count_shots(&core_arc, self.cs_state_mut(), eng);
        run_load_ops(&core_arc, self.cs_state_mut(), eng);
        poll_webhooks_core(&core_arc, self.cs_state_mut(), eng);
        tick_timers_core(&core_arc, self.cs_state_mut(), eng);
        self.tell_authorized_bots(eng);
        self.tell_changed_cvars(eng);
        self.tell_log_lines(eng);
        tick_screens_core(&core_arc, self.cs_state_mut(), eng);
        live::tick_classes(&core_arc, self.cs_state_mut(), eng);
        live::tick_watch(&core_arc, eng.clock());
    }

    /// Bots that a plugin has made join without the game.
    fn tell_authorized_bots(&mut self, eng: &mut EngineApi<'_>) {
        if !self.has_hook(HookId::ClientAuthorized) {
            return;
        }
        let core_arc = self.host.core_arc();
        for slot in 0..eng.max_clients() {
            if eng.is_fake_client(slot) {
                tell_authorized(&core_arc, self.cs_state_mut(), eng, slot);
            }
        }
    }

    /// The lines the game wrote to the server log since the last frame.
    fn tell_log_lines(&mut self, eng: &mut EngineApi<'_>) {
        let on = self.has_hook(HookId::LogEvent);
        eng.watch_log(LogReader::Plugins, on);
        if !on {
            return;
        }
        let core_arc = self.host.core_arc();
        for line in eng.take_watched_log(LogReader::Plugins) {
            let parts = cs_amxx::log_parts(&line);
            let parts = parts.into_iter().map(cs_mod_api::LiveValue::from).collect();
            let mut payload = Vec::new();
            cs_mod_api::LiveValue::List(parts).encode(&mut payload);
            let ev = ActiveEvent {
                str_args: [line, String::new(), String::new()],
                payload,
                ..Default::default()
            };
            let hook = (HookId::LogEvent, HookPhase::Post);
            let _ = dispatch_hook_core(&core_arc, self.cs_state_mut(), eng, hook.0, hook.1, &ev);
        }
    }

    /// `cvar_changed` for every public cvar that is not what it was in the last frame.
    fn tell_changed_cvars(&mut self, eng: &mut EngineApi<'_>) {
        if !self.has_hook(HookId::CvarChanged) {
            self.told_cvars = None;
            return;
        }
        let core_arc = self.host.core_arc();
        let now = current_cvars(&core_arc, eng);
        let Some(before) = self.told_cvars.replace(Arc::clone(&now)) else {
            return;
        };
        if Arc::ptr_eq(&before, &now) {
            return;
        }
        for (name, new) in now.iter() {
            let Some(old) = before.get(name).filter(|old| *old != new) else {
                continue;
            };
            let ev = ActiveEvent {
                str_args: [name.clone(), old.clone(), new.clone()],
                ..Default::default()
            };
            let game = self.cs_state_mut();
            let _ = dispatch_hook_core(
                &core_arc,
                game,
                eng,
                HookId::CvarChanged,
                HookPhase::Post,
                &ev,
            );
        }
    }

    #[inline]
    fn has_hook(&self, hook: HookId) -> bool {
        self.hook_mask.has(hook)
    }

    fn cs_state_mut(&mut self) -> Option<&mut GameState> {
        (&mut self.inner as &mut dyn Any)
            .downcast_mut::<CsGame>()
            .map(CsGame::state_mut)
    }

    fn is_cs_game(&self) -> bool {
        (&self.inner as &dyn Any).is::<CsGame>()
    }

    /// Applies any deferred CS mutations from `register_message` hooks and dispatches queued
    /// AMXX `register_event` callbacks with full mutable game state access.
    pub fn flush_amxx_post_call(&mut self, eng: &mut EngineApi<'_>) {
        let core_arc = self.host.core_arc();
        // What was asked for or sent while the game was not at hand.
        let asked = [HookId::UserMessage, HookId::SetModel, HookId::EntitySound];
        if asked.into_iter().any(|hook| self.has_hook(hook)) {
            live::messages::catch_up(&core_arc, self.cs_state_mut(), eng);
        }
        flush_amxx_post_call_core(&core_arc, self.cs_state_mut(), eng);
    }

    fn send_client_catalog(&self, eng: &mut EngineApi<'_>, slot: u8) {
        if !eng.client_supports_mods(slot) {
            return;
        }
        let catalog = self.host.client_catalog();
        let total = u8::try_from(catalog.len()).unwrap_or(u8::MAX);
        for (idx, (entry, _)) in catalog.into_iter().take(usize::from(u8::MAX)).enumerate() {
            let pkt = ModManifestPacket {
                mod_index: idx as u8,
                total_mods: total,
                entry,
            };
            if let Some(payload) = pkt.encode() {
                let _ = eng.send_mod_usermsg(MsgDest::One(slot), USERMSG_MOD_MANIFEST, &payload);
            }
        }
    }

    fn flush_client_chunk_requests(&mut self, eng: &mut EngineApi<'_>) {
        let reqs = {
            let mut core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut core.pending_client_requests)
        };
        if reqs.is_empty() {
            return;
        }
        let catalog = self.host.client_catalog();
        for (slot, mod_index, offset) in reqs {
            if !eng.client_supports_mods(slot) {
                continue;
            }
            let Some((entry, bundle)) = catalog.get(usize::from(mod_index)) else {
                continue;
            };
            let lines = {
                let mut core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
                core.screens.take_panel(slot, &entry.id)
            };
            for line in &lines {
                send_line(eng, line);
            }
            let off = offset as usize;
            if off >= bundle.len() {
                continue;
            }
            let end = (off + cs_mod_api::MOD_CHUNK_MAX_DATA).min(bundle.len());
            let pkt = ModChunkPacket {
                mod_index,
                offset,
                data: bundle[off..end].to_vec(),
            };
            if let Some(payload) = pkt.encode() {
                let _ = eng.send_mod_usermsg(MsgDest::One(slot), USERMSG_MOD_CHUNK, &payload);
            }
        }
    }
}

impl<G: GameDll + 'static> GameDll for ModdedGame<G> {
    fn usermsgs(&self) -> UserMsgRegistry {
        let mut reg = self.inner.usermsgs();
        let _ = reg.register_next(-1, USERMSG_MOD_MANIFEST);
        let _ = reg.register_next(-1, USERMSG_MOD_CHUNK);
        let _ = reg.register_next(-1, USERMSG_MOD_EVENT);
        for name in self.host.declared_custom_usermsgs() {
            let _ = reg.register_next(-1, &name);
        }
        reg
    }

    fn server_activate(&mut self, eng: &mut EngineApi<'_>) {
        let core_arc = self.host.core_arc();
        self.host.load_for_map(eng.map_name());
        self.host.core().load_places(eng.map_name());
        if !eng.has_usermsg_interceptor() {
            let (has_amxx, bridge) = {
                let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
                (Arc::clone(&core.has_amxx), Arc::clone(&core.amxx_bridge))
            };
            eng.set_usermsg_interceptor(Some(Box::new(ServerHostUserMsgInterceptor {
                core: Arc::clone(&core_arc),
                hook_mask: Arc::clone(&self.hook_mask),
                has_amxx,
                bridge,
                sound_stopped: false,
            })));
        }
        let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.start_map(eng, hooks);
        });

        let ev = ActiveEvent {
            i32_args: [i32::from(eng.max_clients()), 0, 0, 0, 0, 0],
            str_args: [eng.map_name().to_string(), String::new(), String::new()],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ServerActivate,
            HookPhase::Pre,
            &ev,
        );
        if pre.action != HookAction::Supercede {
            self.inner.server_activate(eng);
        }

        // Flush queued custom weapons and precache mod VFX sprites + custom weapon assets while
        // the engine's precache tables are still open (vanilla servers never hit this path).
        if let Some(cs_game) = (&mut self.inner as &mut dyn Any).downcast_mut::<CsGame>() {
            let (pending_weapons, sounds, files) = {
                let mut core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
                let weapons = std::mem::take(&mut core.pending_custom_weapons);
                let models = core.places.models().map(PluginFile::Model);
                let models = models.map(|model| (PLACES_DIR.to_string(), model));
                let files = core.init_files.iter().cloned().chain(models).collect();
                (weapons, core.init_sounds.clone(), files)
            };
            let files: Vec<(String, PluginFile)> = files;
            for (_, sample) in sounds {
                cs_hooks::precache_plugin_sound(eng, &sample);
            }
            for (mod_id, file) in files {
                cs_hooks::precache_plugin_file(eng, &mod_id, &file);
            }
            for spec in pending_weapons {
                cs_hooks::register_custom_weapon(cs_game.state_mut(), Some(eng), spec);
            }
            cs_game.precache_mod_resources(eng);
        }

        self.host.core().classes.map_start(eng.clock());
        self.host.core().tracks.stats = Default::default();
        run_load_ops(&core_arc, self.cs_state_mut(), eng);
        let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.on_server_activate_init(eng, hooks);
            amxx.flush_server_cmds(eng);
        });

        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ServerActivate,
            HookPhase::Post,
            &ev,
        );
        cache_snapshot_core(&core_arc, self.cs_state_mut().map(|g| &*g), eng);
        if !self.is_cs_game() {
            let _ = dispatch_hook_core(
                &core_arc,
                None,
                eng,
                HookId::RoundStart,
                HookPhase::Post,
                &ev,
            );
        }
        self.flush_amxx_post_call(eng);
    }

    fn server_deactivate(&mut self, eng: &mut EngineApi<'_>) {
        self.host.core().authorized.clear();
        // Their entities go with the map.
        self.host.core().cameras = Cameras::default();
        let ev = ActiveEvent::default();
        let core_arc = self.host.core_arc();
        let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.on_server_deactivate(eng, hooks);
        });
        {
            let bridge_arc = {
                let core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
                Arc::clone(&core.amxx_bridge)
            };
            let mut bridge = bridge_arc.lock().unwrap_or_else(|e| e.into_inner());
            bridge.pending_events.clear();
            bridge.pending_cs_ops.clear();
            bridge.pending_post_hooks.clear();
            bridge.player_cache.clear();
        }
        self.host.core().classes.map_end(eng.clock());
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ServerDeactivate,
            HookPhase::Pre,
            &ev,
        );
        if pre.action != HookAction::Supercede {
            self.inner.server_deactivate(eng);
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ServerDeactivate,
            HookPhase::Post,
            &ev,
        );
        let memory = Arc::clone(&core_arc.lock().unwrap_or_else(|e| e.into_inner()).entities);
        cs_amxx::entities::forget(&memory);
        // Players may leave while the next map loads, without another `client_disconnect`.
        core_arc.lock().unwrap_or_else(|e| e.into_inner()).screens = Screens::default();
        self.host.services().lock().menus.close_all();
        self.host.flush_persistent_services();
    }

    fn map_entity_keys(
        &mut self,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        classname: &str,
        keys: &mut Vec<(String, String)>,
    ) {
        self.inner.map_entity_keys(eng, id, classname, keys);
        let core = self.host.core_arc();
        if self.has_hook(HookId::MapKeyValues) {
            let mut payload = Vec::new();
            live::map::keys_to_live(keys).encode(&mut payload);
            let ev = ActiveEvent {
                i32_args: [i32::from(id.index), 0, 0, 0, 0, 0],
                str_args: [classname.to_string(), String::new(), String::new()],
                payload,
                ..Default::default()
            };
            self.host.core().map_keys = Some(std::mem::take(keys));
            let hook = (HookId::MapKeyValues, HookPhase::Pre);
            let _ = dispatch_hook_core(&core, self.cs_state_mut(), eng, hook.0, hook.1, &ev);
            *keys = self.host.core().map_keys.take().unwrap_or_default();
        }
        with_amxx_core(&core, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.start_map(eng, hooks);
            amxx.dispatch_map_keys(eng, hooks, id, classname, keys);
        });
    }

    fn spawn_entity(
        &mut self,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        classname: &str,
        keys: &[(String, String)],
    ) -> bool {
        let core_arc = self.host.core_arc();
        let pfn_pre = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.start_map(eng, hooks);
            amxx.dispatch_pfn_spawn(eng, hooks, id, false)
        })
        .unwrap_or(0);
        if pfn_pre >= HAM_SUPERCEDE {
            return false;
        }
        let amxx_pre = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.dispatch_ham_spawn(eng, hooks, id.index, classname, false)
        })
        .unwrap_or(0);
        if amxx_pre >= HAM_SUPERCEDE {
            return false;
        }
        let ev = ActiveEvent {
            i32_args: [i32::from(id.index), 0, 0, 0, 0, 0],
            str_args: [classname.to_string(), String::new(), String::new()],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::SpawnEntity,
            HookPhase::Pre,
            &ev,
        );
        let keep = if pre.action == HookAction::Supercede {
            pre.override_i32.is_some_and(|v| v != 0)
        } else {
            self.inner.spawn_entity(eng, id, classname, keys)
        };
        if keep {
            let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                let _ = amxx.dispatch_ham_spawn(eng, hooks, id.index, classname, true);
                let _ = amxx.dispatch_pfn_spawn(eng, hooks, id, true);
            });
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::SpawnEntity,
            HookPhase::Post,
            &ev,
        );
        self.flush_amxx_post_call(eng);
        if pre.action == HookAction::Override
            && let Some(v) = pre.override_i32
        {
            return v != 0;
        }
        keep
    }

    fn client_connect(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> Result<(), String> {
        self.host.core().authorized.remove(&slot);
        // Enforce server-exec ban list (`banid` / `addip`) before allowing entry.
        {
            let mut core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
            let now = eng.clock();
            let auth_id = eng.client_auth_id(slot);
            if !auth_id.is_empty() && core.ban_list.is_id_banned(auth_id, now) {
                return Err(format!("STEAM UserID {auth_id} is banned"));
            }
            if let Some(addr) = eng.client_addr(slot)
                && core.ban_list.is_ip_banned(&addr, now)
            {
                return Err("You have been banned from this server.".to_string());
            }
        }
        // Authenticate admin entry early so invalid `_pw` with kick flag rejects cleanly.
        {
            let services = self.host.services();
            let mut svc = services.lock();
            sync_player_admin(&mut svc.admins, eng, slot)?;
        }
        let core_arc = self.host.core_arc();
        {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            core.tracks
                .connect(slot, eng.client_userid(slot), eng.clock());
        }
        if let Some(Err(reason)) =
            with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                amxx.on_client_connect(eng, hooks, slot)
            })
        {
            return Err(reason);
        }
        let ev = ActiveEvent {
            i32_args: [i32::from(slot), 0, 0, 0, 0, 0],
            str_args: [
                eng.client_key(slot, "name").unwrap_or("").to_string(),
                eng.client_ip_port(slot),
                String::new(),
            ],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientConnect,
            HookPhase::Pre,
            &ev,
        );
        let res = if pre.action == HookAction::Supercede {
            Err("rejected by server mod".to_string())
        } else {
            self.inner.client_connect(eng, slot)
        };
        if res.is_ok() {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            core.tracks.authorize(slot);
            drop(core);
            let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                amxx.on_client_authorized(eng, hooks, slot);
            });
            tell_authorized(&core_arc, self.cs_state_mut(), eng, slot);
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientConnect,
            HookPhase::Post,
            &ev,
        );
        self.flush_amxx_post_call(eng);
        res
    }

    fn client_put_in_server(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        {
            let mut core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
            core.tracks.put_in(slot, eng.clock());
            let mut svc = core.services.lock();
            sync_player_lang_from_userinfo(&mut svc.lang, eng, slot, &*core.storage);
            let _ = sync_player_admin(&mut svc.admins, eng, slot);
        }
        live::player_joined(&mut self.host.core(), eng, slot);
        let ev = ActiveEvent {
            i32_args: [i32::from(slot), i32::from(slot) + 1, 0, 0, 0, 0],
            ..Default::default()
        };
        let core_arc = self.host.core_arc();
        let outer = self.host.core().screens.entering.replace(slot);
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientPutInServer,
            HookPhase::Pre,
            &ev,
        );
        if pre.action != HookAction::Supercede {
            self.inner.client_put_in_server(eng, slot);
        }
        let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.on_client_put_in_server(eng, hooks, slot);
        });
        // Whoever connected has been told already; a bot is put in without connecting.
        tell_authorized(&core_arc, self.cs_state_mut(), eng, slot);
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientPutInServer,
            HookPhase::Post,
            &ev,
        );
        self.host.core().screens.entering = outer;
        if eng.client_supports_mods(slot) {
            self.pending_catalog_slots.insert(slot);
        }
        cache_snapshot_core(&core_arc, self.cs_state_mut().map(|g| &*g), eng);
        self.flush_amxx_post_call(eng);
    }

    fn client_disconnect(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        // At a change of the map the player is still connected and comes back: what belongs to
        // the connection stays, and what belongs to the map goes with `server_deactivate`.
        let stays = eng.changing_map();
        self.pending_catalog_slots.remove(&slot);
        self.host.core().authorized.remove(&slot);
        let core_arc = self.host.core_arc();
        let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.on_client_disconnect(eng, hooks, slot);
        });
        if !stays {
            let services = self.host.services();
            let mut svc = services.lock();
            svc.menus.clear_slot(slot);
            svc.lang.clear_slot(slot);
            svc.admins.clear_slot(slot);
        }
        let ev = ActiveEvent {
            i32_args: [i32::from(slot), 0, 0, 0, 0, 0],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientDisconnect,
            HookPhase::Pre,
            &ev,
        );
        if pre.action != HookAction::Supercede {
            self.inner.client_disconnect(eng, slot);
        }
        let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.on_client_removed(eng, hooks, slot);
        });
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientDisconnect,
            HookPhase::Post,
            &ev,
        );
        core_arc
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .screens
            .clear_slot(slot);
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        core.tracks.gone(slot);
        if !stays {
            core.classes.client_left(slot);
        }
        core.cameras.drop_camera(eng, slot);
        drop(core);
        cache_snapshot_core(&core_arc, self.cs_state_mut().map(|g| &*g), eng);
        self.flush_amxx_post_call(eng);
    }

    fn client_command(&mut self, eng: &mut EngineApi<'_>, slot: u8, argv: &[String]) {
        if let Some(first) = argv.first()
            && first == CMD_MOD_REQUEST
            && argv.len() >= 3
            && let (Ok(mod_idx), Ok(offset)) = (argv[1].parse::<u8>(), argv[2].parse::<u32>())
        {
            {
                let mut core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
                core.pending_client_requests.push((slot, mod_idx, offset));
            }
            self.flush_client_chunk_requests(eng);
            return;
        }

        let cmd = argv.first().cloned().unwrap_or_default();
        let arg1 = argv.get(1).cloned().unwrap_or_default();

        // Route `menuselect` through host `MenuManager` first so WASM & AMXX plugins share menu
        // ownership cleanly without stealing presses or leaking into vanilla CS 1.6 menus.
        if cmd.eq_ignore_ascii_case("menuselect")
            && let Ok(choice) = arg1.parse::<i32>()
        {
            let outcome = {
                let services = self.host.services();
                let mut svc = services.lock();
                svc.menus.handle_menuselect(slot, choice)
            };
            match outcome {
                MenuSelectOutcome::NotOwned => {}
                MenuSelectOutcome::PageTurned(rendered) => {
                    let end = menu_end(eng, rendered.time_sec);
                    self.host.services().lock().menus.set_end(slot, end);
                    send_rendered_menu(eng, &rendered);
                    return;
                }
                MenuSelectOutcome::Ignored => return,
                MenuSelectOutcome::Selected {
                    owner_id,
                    owner_runtime,
                    menu_id,
                    callback_id,
                    item_index,
                    info,
                    ..
                } => {
                    let core_arc = self.host.core_arc();
                    let ev = ActiveEvent {
                        i32_args: [i32::from(slot), menu_id as i32, item_index as i32, 0, 0, 0],
                        str_args: [info.clone(), owner_id.clone(), String::new()],
                        ..Default::default()
                    };
                    let pre = dispatch_hook_core(
                        &core_arc,
                        self.cs_state_mut(),
                        eng,
                        HookId::MenuSelect,
                        HookPhase::Pre,
                        &ev,
                    );
                    if pre.action != HookAction::Supercede {
                        match owner_runtime {
                            PluginRuntimeKind::Host => {
                                let chosen = Some((item_index, info.as_str()));
                                live::chose_in_menu(&core_arc, slot, menu_id, chosen);
                            }
                            PluginRuntimeKind::Wasm | PluginRuntimeKind::Python => {
                                dispatch_menu_callback_core(
                                    &core_arc,
                                    self.cs_state_mut(),
                                    eng,
                                    &owner_id,
                                    callback_id,
                                    slot,
                                    menu_id,
                                    item_index as i32,
                                    &info,
                                );
                            }
                            _ => {}
                        }
                    }
                    let _ = dispatch_hook_core(
                        &core_arc,
                        self.cs_state_mut(),
                        eng,
                        HookId::MenuSelect,
                        HookPhase::Post,
                        &ev,
                    );
                    return;
                }
                MenuSelectOutcome::Exited {
                    owner_id,
                    owner_runtime,
                    menu_id,
                    callback_id,
                    ..
                } => {
                    let core_arc = self.host.core_arc();
                    match owner_runtime {
                        PluginRuntimeKind::Host => {
                            live::chose_in_menu(&core_arc, slot, menu_id, None);
                        }
                        PluginRuntimeKind::Wasm | PluginRuntimeKind::Python => {
                            dispatch_menu_callback_core(
                                &core_arc,
                                self.cs_state_mut(),
                                eng,
                                &owner_id,
                                callback_id,
                                slot,
                                menu_id,
                                MENU_EXIT,
                                "",
                            );
                        }
                        _ => {}
                    }
                    return;
                }
            }
        }

        // Built-in `/lang <code>` chat command (works identically on both CsGame & WalkGame).
        if (cmd.eq_ignore_ascii_case("say") || cmd.eq_ignore_ascii_case("say_team"))
            && argv.len() >= 2
        {
            let msg_text = argv[1..].join(" ");
            let trimmed = msg_text.trim().trim_matches('"');
            let handled_lang = {
                let mut core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
                let services = core.services.clone();
                let mut svc = services.lock();
                handle_lang_chat_command(&mut svc.lang, eng, slot, trimmed, &mut *core.storage)
            };
            if handled_lang {
                return;
            }
        }

        let ev = ActiveEvent {
            i32_args: [i32::from(slot), argv.len() as i32, 0, 0, 0, 0],
            str_args: [cmd.clone(), arg1, argv.join(" ")],
            ..Default::default()
        };
        let core_arc = self.host.core_arc();
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientCommand,
            HookPhase::Pre,
            &ev,
        );
        self.was_client_command_claimed = {
            let core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
            core.mods
                .values()
                .any(|m| m.status == ModStatus::Active && m.registered_commands.contains(&cmd))
        };
        if pre.action == HookAction::Handled
            && let Some(answer) = pre.override_str.filter(|a| !a.is_empty())
        {
            eng.client_print(slot, &format!("{answer}\n"));
        }
        if pre.action != HookAction::Supercede && pre.action != HookAction::Handled {
            let amxx_handled =
                with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                    amxx.dispatch_client_command(eng, hooks, slot, argv)
                })
                .unwrap_or(false);
            if !amxx_handled {
                self.inner.client_command(eng, slot, argv);
            }
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientCommand,
            HookPhase::Post,
            &ev,
        );
        self.flush_amxx_post_call(eng);
    }

    fn client_cvar_value(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        request: i32,
        cvar: &str,
        value: &str,
    ) {
        let core = self.host.core_arc();
        self.host.core().classes.asks.answer(slot, request, value);
        let _ = with_amxx_core(&core, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.on_client_cvar(eng, hooks, slot, request, cvar, value);
        });
        self.inner
            .client_cvar_value(eng, slot, request, cvar, value);
        let ev = ActiveEvent {
            i32_args: [i32::from(slot), request, 0, 0, 0, 0],
            str_args: [cvar.to_string(), value.to_string(), String::new()],
            ..Default::default()
        };
        let _ = dispatch_hook_core(
            &core,
            self.cs_state_mut(),
            eng,
            HookId::ClientCvarValue,
            HookPhase::Post,
            &ev,
        );
    }

    fn client_userinfo_changed(&mut self, eng: &mut EngineApi<'_>, slot: u8) {
        {
            let core = self.host.core.lock().unwrap_or_else(|e| e.into_inner());
            let mut svc = core.services.lock();
            sync_player_lang_from_userinfo(&mut svc.lang, eng, slot, &*core.storage);
            let _ = sync_player_admin(&mut svc.admins, eng, slot);
        }
        let core_arc = self.host.core_arc();
        let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.on_client_userinfo_changed(eng, hooks, slot);
        });
        let ev = ActiveEvent {
            i32_args: [i32::from(slot), 0, 0, 0, 0, 0],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientUserinfoChanged,
            HookPhase::Pre,
            &ev,
        );
        if pre.action != HookAction::Supercede {
            self.inner.client_userinfo_changed(eng, slot);
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ClientUserinfoChanged,
            HookPhase::Post,
            &ev,
        );
        cache_snapshot_core(&core_arc, self.cs_state_mut().map(|g| &*g), eng);
        self.flush_amxx_post_call(eng);
    }

    fn run_usercmd(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        cmd: &GoldSrcUserCmd,
        random_seed: u32,
    ) {
        let mut own;
        let mut cmd = cmd;
        if self.amxx_structs.command {
            own = cmd.clone();
            self.amxx_command(eng, slot, &mut own, random_seed, false);
            self.amxx_command(eng, slot, &mut own, random_seed, true);
            cmd = &own;
        }
        let core_arc = self.host.core_arc();
        let asked = self.has_hook(HookId::RunUsercmd);
        let mut pre = HookDispatchResult::default();
        if asked {
            let subject;
            (pre, subject) = self.ask_about_command(eng, slot, cmd, HookPhase::Pre);
            if let Some(Subject::Command(changed)) = subject {
                own = *changed;
                cmd = &own;
            }
        }
        let non_cs = !self.is_cs_game();
        let mut amxx_superceded = false;
        if non_cs && pre.action != HookAction::Supercede {
            let ret = with_amxx_core(&core_arc, None, eng, |amxx, eng, hooks| {
                amxx.dispatch_client_pre_think(eng, hooks, slot, false)
            })
            .unwrap_or(0);
            if ret >= HAM_SUPERCEDE {
                amxx_superceded = true;
            }
        }
        if pre.action != HookAction::Supercede && !amxx_superceded {
            let from = live::before_move(&core_arc, eng, slot);
            self.inner.run_usercmd(eng, slot, cmd, random_seed);
            live::after_move(&core_arc, eng, slot, from);
            if non_cs {
                let _ = with_amxx_core(&core_arc, None, eng, |amxx, eng, hooks| {
                    amxx.dispatch_client_pre_think(eng, hooks, slot, true)
                });
            }
        }
        if asked {
            let _ = self.ask_about_command(eng, slot, cmd, HookPhase::Post);
        }
        self.flush_amxx_post_call(eng);
    }

    fn post_usercmd(&mut self, eng: &mut EngineApi<'_>, slot: u8, cmd: &GoldSrcUserCmd) {
        let ev = ActiveEvent {
            i32_args: [slot.into(), cmd.buttons.into(), cmd.msec.into(), 0, 0, 0],
            ..Default::default()
        };
        let core_arc = self.host.core_arc();
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::PostUsercmd,
            HookPhase::Pre,
            &ev,
        );
        let non_cs = !self.is_cs_game();
        let mut amxx_superceded = false;
        if non_cs && pre.action != HookAction::Supercede {
            let ret = with_amxx_core(&core_arc, None, eng, |amxx, eng, hooks| {
                amxx.dispatch_client_post_think(eng, hooks, slot, false)
            })
            .unwrap_or(0);
            if ret >= HAM_SUPERCEDE {
                amxx_superceded = true;
            }
        }
        if pre.action != HookAction::Supercede && !amxx_superceded {
            self.inner.post_usercmd(eng, slot, cmd);
            if non_cs {
                let _ = with_amxx_core(&core_arc, None, eng, |amxx, eng, hooks| {
                    amxx.dispatch_client_post_think(eng, hooks, slot, true)
                });
            }
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::PostUsercmd,
            HookPhase::Post,
            &ev,
        );
        if self.amxx_structs.command {
            let args = [i32::from(slot) + 1];
            let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                for post in [false, true] {
                    amxx.dispatch_fm_forward(eng, hooks, fm_forward::FM_CMD_END, post, &args);
                }
            });
        }
        self.flush_amxx_post_call(eng);
    }

    fn start_frame(&mut self, eng: &mut EngineApi<'_>, frametime: f32) {
        if !self.pending_catalog_slots.is_empty() {
            let slots: Vec<u8> = self.pending_catalog_slots.iter().copied().collect();
            for slot in slots {
                if eng.is_client_active(slot) {
                    self.pending_catalog_slots.remove(&slot);
                    self.send_client_catalog(eng, slot);
                }
            }
        }
        let core_arc = self.host.core_arc();
        if eng.cvar_f32("sv_mod_autoreload") >= 1.0 {
            for (mod_id, res) in self.host.poll_autoreload(eng.clock(), false) {
                if let Err(err) = res {
                    warn!(%mod_id, %err, "auto-reload of Python mod failed; keeping previous instance");
                }
            }
        }
        self.host.restart_broken(eng.clock());
        if std::mem::take(&mut self.host.core().admins_reread) {
            let services = self.host.services();
            let mut svc = services.lock();
            for slot in (0..32).filter(|slot| eng.is_client_active(*slot)) {
                let _ = sync_player_admin(&mut svc.admins, eng, slot);
            }
        }
        self.tick_plugins(eng);
        let structs = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.dispatch_server_frame(eng, hooks);
            amxx.tick_tasks(eng, hooks);
            amxx.flush_server_cmds(eng);
            amxx.struct_forwards()
        });
        self.amxx_structs = structs.unwrap_or_default();
        self.flush_client_chunk_requests(eng);

        let ev = ActiveEvent {
            f32_args: [frametime, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::StartFrame,
            HookPhase::Pre,
            &ev,
        );
        if pre.action != HookAction::Supercede {
            self.inner.start_frame(eng, frametime);
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::StartFrame,
            HookPhase::Post,
            &ev,
        );
        {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            core.persist_shared_services(false);
            core.storage.flush(false);
        }
        self.flush_amxx_post_call(eng);
    }

    fn think(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        let core_arc = self.host.core_arc();
        let classname = eng.ent(id).map(|v| v.classname.clone()).unwrap_or_default();
        let ev = ActiveEvent {
            i32_args: [i32::from(id.index), 0, 0, 0, 0, 0],
            str_args: [classname.clone(), String::new(), String::new()],
            ..Default::default()
        };
        let amxx_pre = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            let r1 = amxx.dispatch_ham_think(eng, hooks, id.index, &classname, false);
            if r1 >= HAM_SUPERCEDE {
                return HAM_SUPERCEDE;
            }
            amxx.dispatch_engine_think(eng, hooks, id.index, &classname, false)
        })
        .unwrap_or(0);
        if amxx_pre >= HAM_SUPERCEDE || eng.ent(id).is_none() {
            self.flush_amxx_post_call(eng);
            return;
        }
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::Think,
            HookPhase::Pre,
            &ev,
        );
        // A plugin has removed it.
        if eng.ent(id).is_none() {
            self.flush_amxx_post_call(eng);
            return;
        }
        if pre.action != HookAction::Supercede {
            self.inner.think(eng, id);
            let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                let _ = amxx.dispatch_ham_think(eng, hooks, id.index, &classname, true);
                let _ = amxx.dispatch_engine_think(eng, hooks, id.index, &classname, true);
            });
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::Think,
            HookPhase::Post,
            &ev,
        );
        self.flush_amxx_post_call(eng);
    }

    fn touch(&mut self, eng: &mut EngineApi<'_>, toucher: EdictId, other: EdictId) {
        let core_arc = self.host.core_arc();
        // Whom the game's own function gets: a hook may name another entity.
        let mut touched = other;
        let classname = eng
            .ent(toucher)
            .map(|v| v.classname.clone())
            .unwrap_or_default();
        let other_cls = eng
            .ent(other)
            .map(|v| v.classname.clone())
            .unwrap_or_default();
        let amxx_pre = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            let (r1, new) = Ham { amxx, eng, hooks }.meet(
                HamFunction::Touch,
                HookPhase::Pre,
                toucher,
                &classname,
                other,
            );
            touched = new;
            if r1 >= HAM_SUPERCEDE {
                return HAM_SUPERCEDE;
            }
            amxx.dispatch_engine_touch(
                eng,
                hooks,
                toucher.index,
                &classname,
                other.index,
                &other_cls,
                false,
            )
        })
        .unwrap_or(0);
        let gone = |eng: &EngineApi<'_>| eng.ent(toucher).is_none() || eng.ent(other).is_none();
        if amxx_pre >= HAM_SUPERCEDE || gone(eng) {
            self.flush_amxx_post_call(eng);
            return;
        }
        let ev = ActiveEvent {
            i32_args: [i32::from(toucher.index), i32::from(other.index), 0, 0, 0, 0],
            str_args: [classname.clone(), other_cls.clone(), String::new()],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::Touch,
            HookPhase::Pre,
            &ev,
        );
        // A plugin has removed one of them.
        if gone(eng) {
            self.flush_amxx_post_call(eng);
            return;
        }
        if pre.action != HookAction::Supercede {
            self.inner.touch(eng, toucher, touched);
            let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                Ham { amxx, eng, hooks }.meet(
                    HamFunction::Touch,
                    HookPhase::Post,
                    toucher,
                    &classname,
                    touched,
                );
                let _ = amxx.dispatch_engine_touch(
                    eng,
                    hooks,
                    toucher.index,
                    &classname,
                    other.index,
                    &other_cls,
                    true,
                );
            });
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::Touch,
            HookPhase::Post,
            &ev,
        );
        self.flush_amxx_post_call(eng);
    }

    fn blocked(&mut self, eng: &mut EngineApi<'_>, pusher: EdictId, other: EdictId) {
        let ev = ActiveEvent {
            i32_args: [i32::from(pusher.index), i32::from(other.index), 0, 0, 0, 0],
            ..Default::default()
        };
        let core_arc = self.host.core_arc();
        let mut blocker = other;
        let classname = eng
            .ent(pusher)
            .map(|v| v.classname.clone())
            .unwrap_or_default();
        let amxx_pre = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            let (status, new) = Ham { amxx, eng, hooks }.meet(
                HamFunction::Blocked,
                HookPhase::Pre,
                pusher,
                &classname,
                other,
            );
            blocker = new;
            status
        })
        .unwrap_or(0);
        if amxx_pre >= HAM_SUPERCEDE {
            self.flush_amxx_post_call(eng);
            return;
        }
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::Blocked,
            HookPhase::Pre,
            &ev,
        );
        if pre.action != HookAction::Supercede {
            self.inner.blocked(eng, pusher, blocker);
            let _ = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                Ham { amxx, eng, hooks }.meet(
                    HamFunction::Blocked,
                    HookPhase::Post,
                    pusher,
                    &classname,
                    blocker,
                )
            });
        }
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::Blocked,
            HookPhase::Post,
            &ev,
        );
        self.flush_amxx_post_call(eng);
    }

    fn update_client_data(&mut self, eng: &mut EngineApi<'_>, slot: u8) -> GoldSrcClientData {
        if !self.has_hook(HookId::UpdateClientData) {
            return self.game_client_data(eng, slot);
        }
        let core_arc = self.host.core_arc();
        let send_weapons = i32::from(eng.client_lw(slot));
        let ev_pre = ActiveEvent {
            i32_args: [i32::from(slot), send_weapons, 0, 0, 0, 0],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::UpdateClientData,
            HookPhase::Pre,
            &ev_pre,
        );
        let mut cd = if pre.action == HookAction::Supercede {
            GoldSrcClientData::default()
        } else {
            self.game_client_data(eng, slot)
        };
        if matches!(pre.action, HookAction::Override | HookAction::Supercede) {
            if let Some(fov) = pre.override_f32
                && fov.is_finite()
            {
                cd.fov = fov;
            }
            if let Some(vm) = pre.override_i32
                && vm >= 0
            {
                cd.viewmodel = vm;
            }
        }
        let ev_post = ActiveEvent {
            i32_args: [i32::from(slot), send_weapons, cd.viewmodel, 0, 0, 0],
            f32_args: [cd.fov, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let subject = Subject::Client(Box::new(cd.clone()));
        let (post, changed) = live::fields::about(&core_arc, subject, true, || {
            dispatch_hook_core(
                &core_arc,
                self.cs_state_mut(),
                eng,
                HookId::UpdateClientData,
                HookPhase::Post,
                &ev_post,
            )
        });
        if let Some(Subject::Client(changed)) = changed {
            cd = *changed;
        }
        if matches!(post.action, HookAction::Override | HookAction::Supercede) {
            if let Some(fov) = post.override_f32
                && fov.is_finite()
            {
                cd.fov = fov;
            }
            if let Some(vm) = post.override_i32
                && vm >= 0
            {
                cd.viewmodel = vm;
            }
        }
        self.flush_amxx_post_call(eng);
        cd
    }

    fn get_weapon_data(
        &mut self,
        eng: &mut EngineApi<'_>,
        slot: u8,
        out: &mut [GoldSrcWeaponData; 64],
    ) -> bool {
        if !self.has_hook(HookId::GetWeaponData) {
            return self.inner.get_weapon_data(eng, slot, out);
        }
        let core_arc = self.host.core_arc();
        let send_weapons = i32::from(eng.client_lw(slot));
        let ev_pre = ActiveEvent {
            i32_args: [i32::from(slot), send_weapons, 0, 0, 0, 0],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::GetWeaponData,
            HookPhase::Pre,
            &ev_pre,
        );
        let mut sent = if pre.action == HookAction::Supercede {
            pre.override_i32.is_some_and(|v| v != 0)
        } else {
            let inner_sent = self.inner.get_weapon_data(eng, slot, out);
            if pre.action == HookAction::Override
                && let Some(v) = pre.override_i32
            {
                v != 0
            } else {
                inner_sent
            }
        };
        let ev_post = ActiveEvent {
            i32_args: [i32::from(slot), send_weapons, i32::from(sent), 0, 0, 0],
            ..Default::default()
        };
        let post = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::GetWeaponData,
            HookPhase::Post,
            &ev_post,
        );
        if matches!(post.action, HookAction::Override | HookAction::Supercede)
            && let Some(v) = post.override_i32
        {
            sent = v != 0;
        }
        self.flush_amxx_post_call(eng);
        sent
    }

    fn game_description(&mut self, eng: &mut EngineApi<'_>) -> Option<String> {
        let core_arc = self.host.core_arc();
        let hooked = with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
            amxx.forward_game_description(eng, hooks)
        });
        hooked.flatten().or_else(|| {
            let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            core.classes.game_name.current()
        })
    }

    fn recording_started(&mut self, eng: &mut EngineApi<'_>) {
        self.inner.recording_started(eng);
    }

    fn client_frags(&self, slot: u8) -> i32 {
        self.inner.client_frags(slot)
    }

    fn server_command(&mut self, eng: &mut EngineApi<'_>, argv: &[String]) -> Option<String> {
        let cmd = argv.first()?.as_str();
        // The timers of a plugin that is loaded here count from now, not from the last frame.
        self.host.core().now_secs = eng.clock();
        match cmd {
            "mod_list" | "amx_plugins" => {
                return Some(self.host.list_plugins_table());
            }
            "mod_stats" => {
                return Some(self.host.format_resmon_table());
            }
            "mod_pause" => {
                let target = argv.get(1)?;
                return Some(if self.host.pause_mod(target) {
                    format!("paused `{target}`\n")
                } else {
                    format!("mod `{target}` is not active or not found\n")
                });
            }
            "mod_unpause" => {
                let target = argv.get(1)?;
                return Some(if self.host.unpause_mod(target) {
                    format!("unpaused `{target}`\n")
                } else {
                    format!("mod `{target}` is not paused or not found\n")
                });
            }
            "mod_unload" => {
                let target = argv.get(1)?;
                return Some(if self.host.unload_mod(target) {
                    format!("unloaded `{target}`\n")
                } else {
                    format!("mod `{target}` not found\n")
                });
            }
            "mod_reload" => {
                let target = argv.get(1)?;
                if target.eq_ignore_ascii_case("all") {
                    let results = self.host.reload_all_mods();
                    if results.is_empty() {
                        return Some("no mods loaded to reload\n".to_string());
                    }
                    let mut out = String::new();
                    for (id, res) in results {
                        match res {
                            Ok(()) => out.push_str(&format!("reloaded `{id}`\n")),
                            Err(e) => out.push_str(&format!("failed to reload `{id}`: {e}\n")),
                        }
                    }
                    return Some(out);
                }
                return Some(match self.host.reload_mod(target) {
                    Ok(()) => format!("reloaded `{target}`\n"),
                    Err(e) => format!("failed to reload `{target}`: {e}\n"),
                });
            }
            _ => {}
        }

        let core_arc = self.host.core_arc();
        if let Some(Some(reply)) =
            with_amxx_core(&core_arc, self.cs_state_mut(), eng, |amxx, eng, hooks| {
                amxx.dispatch_server_command(eng, hooks, argv)
            })
        {
            return Some(reply);
        }

        let ev = ActiveEvent {
            str_args: [
                cmd.to_string(),
                argv.get(1).cloned().unwrap_or_default(),
                argv.join(" "),
            ],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ServerCommand,
            HookPhase::Pre,
            &ev,
        );
        if pre.action == HookAction::Supercede || pre.action == HookAction::Handled {
            return Some(pre.override_str.unwrap_or_default());
        }
        let inner_res = self.inner.server_command(eng, argv);
        let _ = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::ServerCommand,
            HookPhase::Post,
            &ev,
        );
        self.flush_amxx_post_call(eng);
        inner_res
    }

    fn operator_line(
        &mut self,
        eng: &mut EngineApi<'_>,
        line: &str,
        from: Operator,
    ) -> Option<String> {
        self.python_line(eng, line, from)
            .or_else(|| self.inner.operator_line(eng, line, from))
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
        if !self.has_hook(HookId::AddToFullPack) {
            return self.game_full_pack(eng, ctx, state);
        }
        let core_arc = self.host.core_arc();
        let class = eng.ent(ctx.ent_id).map(|v| v.classname.clone());
        let mut ev = ActiveEvent {
            i32_args: [
                i32::from(ctx.viewer),
                i32::from(ctx.ent),
                i32::from(ctx.hostflags),
                i32::from(ctx.in_pvs),
                i32::from(ctx.ent_id == ctx.viewer_id),
                0,
            ],
            str_args: [class.unwrap_or_default(), String::new(), String::new()],
            ..Default::default()
        };
        let pre = dispatch_hook_core(
            &core_arc,
            self.cs_state_mut(),
            eng,
            HookId::AddToFullPack,
            HookPhase::Pre,
            &ev,
        );
        let mut include = if pre.action == HookAction::Supercede {
            pre.override_i32.is_some_and(|v| v != 0)
        } else {
            let inner_inc = self.game_full_pack(eng, ctx, state);
            if pre.action == HookAction::Override
                && let Some(v) = pre.override_i32
            {
                v != 0
            } else {
                inner_inc
            }
        };
        ev.i32_args[5] = i32::from(include);
        let subject = Subject::Entity(Box::new(state.clone()));
        let (post, changed) = live::fields::about(&core_arc, subject, true, || {
            dispatch_hook_core(
                &core_arc,
                self.cs_state_mut(),
                eng,
                HookId::AddToFullPack,
                HookPhase::Post,
                &ev,
            )
        });
        if let Some(Subject::Entity(changed)) = changed {
            *state = *changed;
        }
        if matches!(post.action, HookAction::Override | HookAction::Supercede)
            && let Some(v) = post.override_i32
        {
            include = v != 0;
        }
        self.flush_amxx_post_call(eng);
        include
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

    fn copy_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        self.inner.copy_state()
    }

    fn copy_private(
        &self,
        private: &(dyn std::any::Any + Send),
    ) -> Option<Box<dyn std::any::Any + Send>> {
        self.inner.copy_private(private)
    }

    fn restore_state(
        &mut self,
        eng: &mut EngineApi<'_>,
        state: &(dyn std::any::Any + Send),
        seconds: f64,
        kept: u32,
    ) {
        self.inner.restore_state(eng, state, seconds, kept);
        let event = ActiveEvent {
            f32_args: [seconds as f32, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let core_arc = self.host.core_arc();
        {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            core.classes.went_back(eng.time());
        }
        let game = self.cs_state_mut();
        dispatch_hook_core(
            &core_arc,
            game,
            eng,
            HookId::Rewound,
            HookPhase::Post,
            &event,
        );
    }

    fn keep_moment(&mut self, eng: &mut EngineApi<'_>, oldest: f64) {
        self.inner.keep_moment(eng, oldest);
    }

    /// The game stands still, the plugins do not: their timers and what they show go on.
    fn show_moment(&mut self, eng: &mut EngineApi<'_>, time: f64) {
        self.inner.show_moment(eng, time);
        self.tick_plugins(eng);
        self.flush_amxx_post_call(eng);
    }

    fn watch_view(&mut self, eng: &mut EngineApi<'_>, slot: u8, eye: Option<&cs_engine::Eye>) {
        self.inner.watch_view(eng, slot, eye);
    }

    fn sound_of_event(&self, script: &str) -> Option<&'static str> {
        self.inner.sound_of_event(script)
    }

    fn manages_voice(&self) -> bool {
        self.inner.manages_voice()
    }
}

fn detect_display_language(pkg: &LoadedPackage) -> String {
    if is_python_manifest(&pkg.manifest) {
        return "Python".to_string();
    }
    if let Some(ref src) = pkg.source_path {
        let dir = if src.is_dir() {
            Some(src.as_path())
        } else {
            src.parent()
        };
        if let Some(d) = dir {
            if d.join("go.mod").is_file() || d.join("main.go").is_file() {
                return "Go/WASM".to_string();
            }
            if d.join("main.cpp").is_file() || d.join("CMakeLists.txt").is_file() {
                return "C++/WASM".to_string();
            }
            if d.join("Cargo.toml").is_file() {
                return "Rust/WASM".to_string();
            }
        }
    }
    if let Some(bytes) = pkg.server_wasm.as_deref()
        && bytes
            .windows(b"wasi_snapshot_preview1".len())
            .any(|w| w == b"wasi_snapshot_preview1")
    {
        return "Go/WASM".to_string();
    }
    "Rust/WASM".to_string()
}

fn current_cvars(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    eng: &EngineApi<'_>,
) -> Arc<BTreeMap<String, String>> {
    let lock = || core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let (version, mut cvars) = lock().cvars.clone();
    if version != eng.cvars_version() {
        let all = eng.public_cvars();
        cvars = Arc::new(all.map(|(n, v)| (n.to_string(), v.to_string())).collect());
        lock().cvars = (eng.cvars_version(), Arc::clone(&cvars));
    }
    cvars
}

/// Captures what mods read of the game and keeps it as the latest state.
fn take_snapshot(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    services: &SharedPlatformServices,
) -> Arc<EngineSnapshot> {
    let cvars = current_cvars(core_arc, eng);
    let mut snapshot = capture_snapshot(game, eng, services, cvars);
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    if game.is_none() && core.messages.asking() {
        for client in &mut snapshot.clients {
            keep_game_part(client, &core.latest_snapshot);
        }
    }
    let snapshot = Arc::new(snapshot);
    core.latest_snapshot = Arc::clone(&snapshot);
    snapshot
}

fn entity_snap(eng: &EngineApi<'_>, id: EdictId) -> Option<(EntitySnap, EntBox)> {
    let vars = eng.ent(id)?;
    let brush = vars
        .model
        .strip_prefix('*')
        .and_then(|n| n.parse().ok())
        .map(|model| BrushEnt {
            model,
            origin: vars.origin.to_array(),
            kind: BrushKind::of(
                &vars.classname,
                vars.solid == SOLID_BSP || vars.solid == SOLID_BBOX,
                i32::from(vars.skin),
                // A breakable of the trigger only, or unbreakable glass.
                vars.classname == "func_breakable"
                    && (vars.spawnflags & 1 != 0 || vars.flags & FL_WORLDBRUSH != 0),
            ),
        });
    let bounds = EntBox {
        absmin: vars.absmin.to_array(),
        absmax: vars.absmax.to_array(),
        brush,
    };
    let entity = EntitySnap {
        index: id.index,
        serial: id.serial,
        classname: vars.classname.clone(),
        origin: vars.origin.to_array(),
        velocity: vars.velocity.to_array(),
        health: vars.health,
        flags: vars.flags,
    };
    Some((entity, bounds))
}

/// What plugins know about the player in `slot`; `None` when nobody is there.
fn client_snap(
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    svc: &PlatformServicesInner,
    slot: u8,
) -> Option<ClientSnap> {
    let active = eng.is_client_active(slot);
    let name = eng.client_key(slot, "name").unwrap_or("").to_string();
    let player = game.and_then(|g| g.players.get(usize::from(slot))?.as_ref());
    if !active && player.is_none() && name.is_empty() {
        return None;
    }
    let mut snap = ClientSnap {
        slot,
        active,
        is_bot: eng.is_fake_client(slot),
        supports_mods: eng.client_supports_mods(slot),
        name,
        steamid: eng.client_auth_id(slot).to_string(),
        ip: eng.client_ip_port(slot),
        ping: i32::from(eng.client_ping(slot)),
        loss: i32::from(eng.client_loss(slot)),
        aim_origin: cs_hooks::get_aim_origin(eng, slot).unwrap_or([0.0; 3]),
        admin_flags: svc.admins.player_flags(slot).bits(),
        lang: svc.lang.player_lang(Some(slot)).to_string(),
        ..ClientSnap::default()
    };
    if let Some(g) = game
        && let Some(p) = g.players.get(usize::from(slot)).and_then(Option::as_ref)
    {
        snap.health = p.health;
        snap.max_health = p.max_health;
        snap.armor = p.armor.round() as i32;
        snap.armor_kind = match p.kevlar {
            ArmorType::None => 0,
            ArmorType::Vest => 1,
            ArmorType::VestHelm => 2,
        };
        snap.money = p.money;
        snap.frags = p.frags;
        snap.deaths = p.deaths;
        snap.team = match p.team {
            Team::Unassigned => 0,
            Team::Terrorist => 1,
            Team::Ct => 2,
            Team::Spectator => 3,
        };
        snap.alive = cs_hooks::is_player_alive(g, eng, slot);
        snap.active_weapon = p.active_item().map_or(0, |w| w as i32 as u8);
        snap.clip = cs_hooks::get_weapon_clip(g, slot, 0);
        snap.bpammo = cs_hooks::get_user_bpammo(g, slot, 0);
        for (wid, clip, bpammo) in cs_hooks::snapshot_player_weapons(g, slot) {
            snap.weapon_clips.insert(wid, clip);
            snap.weapon_bpammo.insert(wid, bpammo);
        }
        snap.has_defuser = p.has_defuser;
        snap.has_nvg = p.has_night_vision();
    } else if let Some(v) = eng.ent(eng.client_edict(slot)) {
        snap.health = v.health;
        snap.alive = v.deadflag == 0 && v.health > 0.0;
    }
    Some(snap)
}

/// While a message goes out the game is not at hand: what only the game knows of a player is then
/// what plugins knew before.
fn keep_game_part(client: &mut ClientSnap, before: &EngineSnapshot) {
    let same = |c: &&ClientSnap| c.slot == client.slot && c.steamid == client.steamid;
    let Some(before) = before.clients.iter().find(same) else {
        return;
    };
    *client = ClientSnap {
        active: client.active,
        name: std::mem::take(&mut client.name),
        ip: std::mem::take(&mut client.ip),
        lang: std::mem::take(&mut client.lang),
        ping: client.ping,
        loss: client.loss,
        aim_origin: client.aim_origin,
        admin_flags: client.admin_flags,
        health: client.health,
        alive: client.alive,
        ..before.clone()
    };
}

fn capture_snapshot(
    game: Option<&GameState>,
    eng: &EngineApi<'_>,
    services: &SharedPlatformServices,
    cvars: Arc<BTreeMap<String, String>>,
) -> EngineSnapshot {
    let mut entities = BTreeMap::new();
    let mut boxes = BTreeMap::new();
    for id in eng.entity_ids() {
        if let Some((entity, bounds)) = entity_snap(eng, id) {
            entities.insert(id.index, entity);
            boxes.insert(id.index, bounds);
        }
    }
    let svc = services.lock();
    let slots = 0..eng.max_clients();
    let clients = slots.filter_map(|slot| client_snap(game, eng, &svc, slot));
    let clients = clients.collect();
    drop(svc);

    EngineSnapshot {
        time_secs: eng.time(),
        frametime: eng.frametime(),
        max_clients: eng.max_clients(),
        map_name: eng.map_name().to_string(),
        entities,
        boxes,
        clients,
        cvars,
        collision: eng.world_collision_arc(),
        client_health: 0,
        client_armor: 0,
        client_money: 0,
    }
}

fn resolve_edict(eng: &EngineApi<'_>, index: u16) -> Option<EdictId> {
    eng.entity_ids().into_iter().find(|id| id.index == index)
}

/// Steam ids (`STEAM_0:1:23`) and names of players are good keys. `__keys` is the host's own.
fn is_storage_key(key: &str) -> bool {
    (1..=128).contains(&key.len()) && !key.chars().any(char::is_control) && key != "__keys"
}

fn weapon_id_to_classname(weapon_id: u8) -> &'static str {
    match weapon_id {
        1 => "weapon_p228",
        3 => "weapon_scout",
        4 => "weapon_hegrenade",
        5 => "weapon_xm1014",
        6 => "weapon_c4",
        7 => "weapon_mac10",
        8 => "weapon_aug",
        9 => "weapon_smokegrenade",
        10 => "weapon_elite",
        11 => "weapon_fiveseven",
        12 => "weapon_ump45",
        13 => "weapon_sg550",
        14 => "weapon_galil",
        15 => "weapon_famas",
        16 => "weapon_usp",
        17 => "weapon_glock18",
        18 => "weapon_awp",
        19 => "weapon_mp5navy",
        20 => "weapon_m249",
        21 => "weapon_m3",
        22 => "weapon_m4a1",
        23 => "weapon_tmp",
        24 => "weapon_g3sg1",
        25 => "weapon_flashbang",
        26 => "weapon_deagle",
        27 => "weapon_sg552",
        28 => "weapon_ak47",
        29 => "weapon_knife",
        30 => "weapon_p90",
        _ => "weapon_knife",
    }
}

/// A plugin that runs on some kinds of maps only.
struct MapPlugin {
    path: PathBuf,
    kinds: Vec<String>,
    /// Its id while it runs.
    loaded: Option<String>,
}

#[derive(Default)]
struct PluginsTomlConfig {
    mods_dir: Option<String>,
    amxx_dir: Option<String>,
    configs_dir: Option<String>,
    mod_entries: Vec<String>,
    /// The kinds of maps that an entry of `mod_entries` is for, if not for all.
    maps: BTreeMap<String, Vec<String>>,
    native_enabled: Vec<String>,
    amxx_entries: Vec<String>,
}

fn resolve_rel(base: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

fn parse_plugins_toml(src: &str) -> PluginsTomlConfig {
    let mut cfg = PluginsTomlConfig::default();
    let mut in_plugin_table = false;
    let mut cur_section = String::new();
    let mut cur_path: Option<String> = None;
    let mut cur_enabled = true;
    let mut cur_kind: Option<String> = None;
    let mut cur_maps: Vec<String> = Vec::new();

    let flush = |cfg: &mut PluginsTomlConfig,
                 path: &mut Option<String>,
                 enabled: &mut bool,
                 kind: &mut Option<String>,
                 maps: &mut Vec<String>| {
        let maps = std::mem::take(maps);
        if let Some(p) = path.take()
            && *enabled
        {
            let lower = p.to_ascii_lowercase();
            let is_amxx = kind
                .as_deref()
                .is_some_and(|k| k.eq_ignore_ascii_case("amxx"))
                || lower.ends_with(".amxx")
                || lower.ends_with(".amx");
            if is_amxx {
                cfg.amxx_entries.push(p);
            } else {
                if !maps.is_empty() {
                    cfg.maps.insert(p.clone(), maps);
                }
                cfg.mod_entries.push(p);
            }
        }
        *enabled = true;
        *kind = None;
    };

    for raw_line in src.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line == "[[plugins]]" {
            flush(
                &mut cfg,
                &mut cur_path,
                &mut cur_enabled,
                &mut cur_kind,
                &mut cur_maps,
            );
            in_plugin_table = true;
            cur_section.clear();
            continue;
        }
        if line.starts_with('[') {
            flush(
                &mut cfg,
                &mut cur_path,
                &mut cur_enabled,
                &mut cur_kind,
                &mut cur_maps,
            );
            in_plugin_table = false;
            cur_section = line
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        let unquoted = val.trim_matches('"').trim_matches('\'').to_string();
        if in_plugin_table {
            match key {
                "path" => cur_path = Some(unquoted),
                "enabled" => cur_enabled = !val.eq_ignore_ascii_case("false"),
                "type" | "runtime" => cur_kind = Some(unquoted),
                "maps" => cur_maps = parse_toml_string_array(val),
                _ => {}
            }
        } else if cur_section == "native" {
            if key == "enabled" {
                for item in parse_toml_string_array(val) {
                    cfg.native_enabled.push(item);
                }
            }
        } else if cur_section == "amxx.missing" || cur_section == "amxx.disabled" {
            // Informational sections only; never auto-loaded.
        } else {
            match key {
                "mods_dir" => cfg.mods_dir = Some(unquoted),
                "amxx_dir" => cfg.amxx_dir = Some(unquoted),
                "configs_dir" => cfg.configs_dir = Some(unquoted),
                "mods" | "python" => {
                    for item in parse_toml_string_array(val) {
                        cfg.mod_entries.push(item);
                    }
                }
                "amxx" => {
                    for item in parse_toml_string_array(val) {
                        cfg.amxx_entries.push(item);
                    }
                }
                _ => {}
            }
        }
    }
    flush(
        &mut cfg,
        &mut cur_path,
        &mut cur_enabled,
        &mut cur_kind,
        &mut cur_maps,
    );
    cfg
}

/// Whether the plugin needs the Python runtime.
pub fn is_python_manifest(manifest: &cs_mod_api::ModManifest) -> bool {
    manifest
        .entry_server
        .as_deref()
        .is_some_and(|e| e.to_ascii_lowercase().ends_with(".py"))
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_python_watch_path(pkg: &LoadedPackage) -> Option<PathBuf> {
    let src = pkg.source_path.as_ref()?;
    if src.is_file()
        && src
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("py"))
    {
        return Some(src.clone());
    }
    if src.is_dir()
        && let Some(ref entry) = pkg.manifest.entry_server
    {
        let cand = src.join(entry);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn py_file_stamp(path: &Path) -> (Option<std::time::SystemTime>, u64) {
    match std::fs::metadata(path) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => (None, 0),
    }
}

fn parse_toml_string_array(val: &str) -> Vec<String> {
    let trimmed = val.trim().trim_start_matches('[').trim_end_matches(']');
    trimmed
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}
