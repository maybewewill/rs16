//! What happens to the plugins from one map to the next: the lists of `plugins.ini`, loading, the
//! configuration files, clients coming and going, and the `amxx` console command.

use std::path::Path;

use cs_engine::{EngineApi, LogReader};

use crate::fakemeta::fm_forward;
use crate::files::AmxxFs;
use crate::format::PlayerIdent;
use crate::natives::{
    AmxxCsHooks, AmxxNativeDispatch, PLUGIN_HANDLED, PluginMeta, RegisteredCommand,
};
use crate::natives_modules::format_amxx_flags;
use crate::players::Arrival;
use crate::plugins::{Arg, MODULE_TITLES, call_from_host, missing_library};
use crate::runtime::{AmxxPlugin, AmxxRuntime, PluginStatus};
use crate::shared::AMXX_VERSION;
use crate::table::StateFn;
use crate::vm::PawnVm;

/// Seconds after the start of the map its own configs run.
const MAP_CONFIG_DELAY: f64 = 6.1;
/// Deepest `exec` inside `exec` followed.
const MAX_EXEC_DEPTH: u8 = 8;
/// The server drops what is above this in one frame anyway.
const MAX_COMMANDS: usize = 4096;

/// `AutoExecConfig`.
#[derive(Debug, Clone)]
pub(crate) struct AutoConfig {
    pub(crate) plugin: usize,
    /// Below the configuration folder.
    pub(crate) path: String,
    pub(crate) create: bool,
}

/// Which configuration files are still to come.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Configs {
    #[default]
    None,
    /// The map's own, at this time.
    MapAt(f64),
    /// All were queued: `OnConfigsExecuted` is due when they ran.
    Queued,
}

/// The lines of an `.ini` file without comments and quotes: words of each.
fn ini_words(text: &[u8]) -> Vec<Vec<String>> {
    let text = String::from_utf8_lossy(text);
    let lines = text.lines().map(|l| l.split(';').next().unwrap_or(""));
    lines
        .map(|l| {
            l.split_whitespace()
                .map(|w| w.trim_matches('"').to_string())
                .collect()
        })
        .filter(|w: &Vec<String>| !w.is_empty())
        .collect()
}

/// `%-W.Ps`: at most one less than the width.
fn col(text: &str, width: usize) -> String {
    let cut: String = text.chars().take(width - 1).collect();
    format!("{cut:<width$}")
}

/// The cvars of AMXX itself with their `FCVAR_*` flags (data of amxmodx_mm.dll).
const CORE_CVARS: [(&str, &str, i32); 5] = [
    ("amx_language", "en", 0x4),
    ("amx_client_languages", "1", 0x4),
    ("amx_debug", "1", 0x40),
    ("amx_mldebug", "", 0x40),
    ("amxmodx_version", AMXX_VERSION, 0x44),
];

impl AmxxRuntime {
    /// Uses a complete AMX Mod X folder (`addons/amxmodx`): its `plugins.ini`, configuration,
    /// dictionaries and logs. Returns how many plugins its list names.
    pub fn set_install(&mut self, fs: AmxxFs) -> usize {
        if let Some(base) = &fs.base {
            self.add_lang_search_dir(base.join("data").join("lang"));
        }
        self.state.set_fs(fs);
        for (key, dir) in [
            ("amxx_logs", "logs"),
            ("amxx_configsdir", "configs"),
            ("amxx_datadir", "data"),
            ("amxx_modules", "configs/modules.ini"),
            ("amxx_plugins", "configs/plugins.ini"),
            ("amxx_pluginsdir", "plugins"),
            ("amxx_modulesdir", "modules"),
            ("amxx_vault", "data/vault.ini"),
        ] {
            self.state
                .set_localinfo(key, &format!("addons/amxmodx/{dir}"));
        }
        let core = self.state.fs().read("addons/amxmodx/configs/core.ini");
        for words in ini_words(&core.unwrap_or_default()) {
            if let [key, value, ..] = &words[..] {
                self.state.set_localinfo(key, value);
            }
        }
        self.install = true;
        let list = self.state.fs().read(&self.info("amxx_plugins"));
        ini_words(&list.unwrap_or_default()).len()
    }

    /// True for a folder that holds a complete AMX Mod X.
    pub fn is_install(dir: &Path) -> bool {
        dir.join("configs").join("plugins.ini").is_file()
    }

    fn info(&self, key: &str) -> String {
        self.state.localinfo.get(key).cloned().unwrap_or_default()
    }

    /// The plugins of `plugins.ini`, the other `plugins-*.ini`, and those only for this map.
    fn listed_plugins(&mut self, map: &str) -> Vec<AmxxPlugin> {
        let configs = self.info("amxx_configsdir");
        let mut lists = vec![self.info("amxx_plugins")];
        lists.extend(
            self.state
                .fs()
                .names(&configs)
                .into_iter()
                .filter(|n| n.starts_with("plugins-") && n.ends_with(".ini"))
                .map(|n| format!("{configs}/{n}")),
        );
        if let Some((prefix, _)) = map.split_once('_') {
            lists.push(format!("{configs}/maps/plugins-{prefix}.ini"));
        }
        lists.push(format!("{configs}/maps/plugins-{map}.ini"));
        let mut out = Vec::new();
        for (i, list) in lists.iter().enumerate() {
            let Some(text) = self.state.fs().read(list) else {
                if i == 0 {
                    let line = format!("[AMXX] Plugins list not found (file \"{list}\")");
                    self.state.log_error(&line);
                }
                continue;
            };
            for words in ini_words(&text) {
                let has = |w: &str| words[1..].iter().any(|x| x.eq_ignore_ascii_case(w));
                if has("disabled") {
                    continue;
                }
                let name = &words[0];
                let file = format!("{}/{name}", self.info("amxx_pluginsdir"));
                let plugin = match self.state.fs().read(&file) {
                    Some(bytes) => AmxxPlugin::from_amxx_bytes(name.as_str(), &bytes)
                        .map_err(|e| format!("Load error ({e})")),
                    None => Err("Plugin file open error".to_string()),
                };
                let mut plugin =
                    plugin.unwrap_or_else(|error| AmxxPlugin::not_loaded(name.as_str(), error));
                plugin.options.debug = has("debug");
                plugin.listed = true;
                out.push(plugin);
            }
        }
        out
    }

    /// Loads the plugins for a new map: every one starts from the state of its file.
    /// Does nothing when the map has begun already.
    pub fn start_map(&mut self, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        if std::mem::replace(&mut self.map_started, true) {
            return;
        }
        let map = eng.map_name().to_string();
        self.forget_map(eng);
        if self.install {
            self.state
                .log(&format!("-------- Mapchange to {map} --------"));
            let mut plugins = self.listed_plugins(&map);
            self.plugins.retain(|p| !p.listed);
            plugins.append(&mut self.plugins);
            self.plugins = plugins;
        }
        self.state.plugin_metas.clear();
        for p in &mut self.plugins {
            let options = p.options;
            p.options = crate::plugins::Options {
                debug: options.debug,
                ..Default::default()
            };
            if !p.listed {
                p.vm.reset();
                p.status = PluginStatus::Running;
            }
            self.state.plugin_metas.push(PluginMeta {
                file_name: p.name.clone(),
                ..PluginMeta::default()
            });
        }
        if !self.plugins.is_empty() {
            for (name, value, flags) in CORE_CVARS {
                eng.register_cvar(name, value, flags);
            }
        }
        let max_clients = i32::from(eng.max_clients());
        for i in 0..self.plugins.len() {
            let vm = &mut self.plugins[i].vm;
            if let Some(addr) = vm.find_pubvar("MaxClients") {
                let _ = vm.write_cell(addr, max_clients);
            }
            if let Some(addr) = vm.find_pubvar("MapName") {
                let _ = vm.set_amx_string(addr, &map, 63);
            }
            self.load(i, eng, hooks);
        }
        for i in 0..self.plugins.len() {
            self.check_natives(i, eng, hooks);
        }
        for (i, p) in self.plugins.iter().enumerate() {
            if let PluginStatus::BadLoad(error) = &p.status {
                let name = &self.state.plugin_metas[i].file_name;
                let line = format!("[AMXX] Plugin \"{name}\" failed to load: {error}");
                self.state.log_error(&line);
            }
        }
        self.dispatch_forward_all(eng, hooks, "plugin_precache", &[]);
    }

    /// `plugin_modules`, the libraries the plugin asks for, `plugin_natives`.
    fn load(&mut self, i: usize, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        self.call_one(i, eng, hooks, "plugin_modules", &mut []);
        for tag in self.plugins[i].required.clone() {
            let Some((name, class)) = missing_library(&self.state, &tag) else {
                continue;
            };
            let vm = &self.plugins[i].vm;
            let filter = self.plugins[i].options.module_filter;
            let filter = filter
                .and_then(|f| vm.publics().get(f))
                .map(|f| f.name.clone());
            let mut args = [
                Arg::text(name.as_bytes(), None),
                Arg::Cell(i32::from(class)),
            ];
            let passed = filter.and_then(|f| self.call_one(i, eng, hooks, &f, &mut args));
            if passed.is_some_and(|r| r >= PLUGIN_HANDLED) {
                continue;
            }
            let kind = if class {
                "Module/Library Class"
            } else {
                "Module/Library"
            };
            self.plugins[i].status = PluginStatus::BadLoad(format!(
                "{kind} \"{name}\" required for plugin.  Check modules.ini."
            ));
            return;
        }
        self.call_one(i, eng, hooks, "plugin_natives", &mut []);
    }

    /// Every native must be there, or a native filter must answer for it.
    fn check_natives(&mut self, i: usize, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        if !self.plugins[i].is_running() {
            return;
        }
        let vm = &self.plugins[i].vm;
        let filter = self.plugins[i].options.native_filter;
        let filter = filter
            .and_then(|f| vm.publics().get(f))
            .map(|f| f.name.clone());
        let missing: Vec<(usize, String)> = {
            let svc = self.state.services.lock();
            let natives = vm.natives().iter().enumerate();
            natives
                .filter(|(_, n)| {
                    !crate::table::is_known(&n.name) && svc.rpc.resolve_fn(&n.name).is_none()
                })
                .map(|(k, n)| (k, n.name.clone()))
                .collect()
        };
        for (k, name) in missing {
            let mut args = [
                Arg::text(name.as_bytes(), None),
                Arg::Cell(k as i32),
                Arg::Cell(0),
            ];
            let passed = filter
                .as_ref()
                .and_then(|f| self.call_one(i, eng, hooks, f, &mut args));
            if passed.is_none_or(|r| r < PLUGIN_HANDLED) {
                self.plugins[i].status = PluginStatus::BadLoad(format!(
                    "Plugin uses an unknown function (name \"{name}\") - check your modules.ini."
                ));
                return;
            }
        }
    }

    /// Everything the plugins left behind on the last map.
    fn forget_map(&mut self, eng: &mut EngineApi<'_>) {
        eng.watch_log(LogReader::Amxx, false);
        {
            let mut svc = self.state.services.lock();
            for meta in &self.state.plugin_metas {
                svc.rpc.unregister_owner(&meta.file_name);
            }
        }
        self.state.cvars.drop_bounds(eng);
        self.state.forget_map();
    }

    /// Calls one plugin; the arguments that are arrays come back changed.
    fn call_one(
        &mut self,
        i: usize,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        func: &str,
        args: &mut [Arg],
    ) -> Option<i32> {
        call_from_host(
            &mut self.plugins,
            &mut self.state,
            eng,
            hooks,
            i,
            func,
            args,
        )
    }

    /// Calls every plugin that has the function.
    pub(crate) fn forward(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        func: &str,
        args: &mut [Arg],
    ) {
        for i in 0..self.plugins.len() {
            self.call_one(i, eng, hooks, func, args);
        }
    }

    /// Calls the plugins until one of them handles it.
    fn forward_until_handled(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        func: &str,
        args: &mut [Arg],
    ) -> bool {
        (0..self.plugins.len()).any(|i| {
            self.call_one(i, eng, hooks, func, args)
                .is_some_and(|r| r >= PLUGIN_HANDLED)
        })
    }

    /// `CS_InternalCommand`: a command of a bot or of quick buying; `true`: a plugin stops it.
    pub fn on_internal_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        command: &str,
    ) -> bool {
        let mut args = [
            Arg::Cell(i32::from(slot) + 1),
            Arg::text(command.as_bytes(), None),
        ];
        self.forward_until_handled(eng, hooks, "CS_InternalCommand", &mut args)
    }

    /// Lets natives' code run outside of any plugin.
    pub(crate) fn with_host<R>(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        f: impl FnOnce(&mut AmxxNativeDispatch<'_, '_>, &mut PawnVm) -> R,
    ) -> R {
        let mut host = AmxxNativeDispatch {
            plugin_idx: 0,
            state: &mut self.state,
            eng,
            hooks,
            peers: &mut self.plugins,
        };
        f(&mut host, &mut PawnVm::default())
    }

    /// `plugin_init` and `plugin_cfg`, after the game has set the map up; then the configs.
    pub fn on_server_activate_init(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
    ) {
        self.start_map(eng, hooks);
        self.dispatch_forward_all(eng, hooks, "plugin_init", &[]);
        self.dispatch_forward_all(eng, hooks, "plugin_cfg", &[]);
        if self.install {
            let main = format!("{}/amxx.cfg", self.info("amxx_configsdir"));
            self.queue_config(&main);
        }
        for auto in std::mem::take(&mut self.state.auto_configs) {
            let path = format!("{}/{}", self.info("amxx_configsdir"), auto.path);
            if auto.create && self.state.fs().read_path(&path).is_none() {
                self.write_config(eng, &path, auto.plugin);
            }
            self.queue_config(&path);
        }
        self.dispatch_forward_all(eng, hooks, "OnAutoConfigsBuffered", &[]);
        self.state.configs = Configs::MapAt(eng.clock() + MAP_CONFIG_DELAY);
    }

    fn queue_config(&mut self, path: &str) {
        if self.state.fs().read_path(path).is_some() {
            self.state.pending_server_cmds.push(format!("exec {path}"));
        }
    }

    /// The file `AutoExecConfig` makes: every cvar of the plugin with its default.
    fn write_config(&mut self, eng: &EngineApi<'_>, path: &str, plugin: usize) {
        let meta = &self.state.plugin_metas[plugin];
        let mut text = format!("// This file was auto-generated by AMX Mod X (v{AMXX_VERSION})\n");
        text += &if meta.title.is_empty() {
            format!("// Cvars for plugin \"{}\"\n", meta.file_name)
        } else {
            format!(
                "// Cvars for plugin \"{}\" by \"{}\" ({}, v{})\n",
                meta.title, meta.author, meta.file_name, meta.version
            )
        };
        text += "\n\n";
        for cvar in self
            .state
            .plugin_cvars()
            .filter(|c| c.owner() == Some(plugin))
        {
            text += &cvar.config_lines(eng);
        }
        let file = self.state.fs().write_path(path);
        let written = file.is_some_and(|f| {
            f.parent()
                .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
                && std::fs::write(&f, text).is_ok()
        });
        if !written {
            self.state.log_error(&format!(
                "Failed to auto generate config for {}, make sure the directory has write permission.",
                self.state.plugin_metas[plugin].file_name
            ));
        }
    }

    /// `plugin_end`; the next map loads the plugins again.
    pub fn on_server_deactivate(&mut self, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        let forward = fm_forward::FM_SERVER_DEACTIVATE;
        self.dispatch_fm_forward(eng, hooks, forward, false, &[]);
        self.dispatch_forward_all(eng, hooks, "plugin_end", &[]);
        self.dispatch_fm_forward(eng, hooks, forward, true, &[]);
        self.forget_map(eng);
        self.map_started = false;
    }

    /// `client_connect` and `client_connectex`; `Err` with the reason when a plugin refuses.
    pub fn on_client_connect(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
    ) -> Result<(), String> {
        let id = i32::from(slot) + 1;
        self.state.arrivals[usize::from(slot)] = Arrival {
            connecting: true,
            connected: eng.clock(),
            entered: eng.clock(),
        };
        self.state.refresh_player(eng, hooks, slot);
        let mut refused = false;
        let mut reason = "Rejected by AMX Mod X plugin".to_string();
        if self.dispatch_forward_stop(eng, hooks, "client_connect", &[id]) >= PLUGIN_HANDLED {
            refused = true;
        } else {
            let name = eng.client_key(slot, "name").unwrap_or("").to_string();
            let mut args = [
                Arg::Cell(id),
                Arg::text(name.as_bytes(), None),
                Arg::text(eng.client_ip_port(slot).as_bytes(), None),
                Arg::Cells(vec![0; 128], Some(0)),
            ];
            if self.forward_until_handled(eng, hooks, "client_connectex", &mut args) {
                refused = true;
                if let Some(text) = args[3].string().filter(|t| !t.is_empty()) {
                    reason = text;
                }
            }
        }
        if refused { Err(reason) } else { Ok(()) }
    }

    /// `client_authorized`, once in every connection.
    pub fn on_client_authorized(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
    ) {
        let i = usize::from(slot);
        if std::mem::replace(&mut self.state.authorized_slots[i], true) {
            return;
        }
        self.state.refresh_player(eng, hooks, slot);
        let authid = match self.state.players[i].authid.as_str() {
            "" => "STEAM_ID_PENDING".to_string(),
            id => id.to_string(),
        };
        let mut args = [
            Arg::Cell(i32::from(slot) + 1),
            Arg::text(authid.as_bytes(), None),
        ];
        self.forward(eng, hooks, "client_authorized", &mut args);
    }

    /// `client_putinserver`.
    pub fn on_client_put_in_server(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
    ) {
        let i = usize::from(slot);
        self.state.connected_slots[i] = true;
        let arrival = &mut self.state.arrivals[i];
        if !arrival.connecting {
            // A bot is put in without connecting first.
            arrival.connected = eng.clock();
        }
        arrival.connecting = false;
        arrival.entered = eng.clock();
        self.state.map_stats.joined(i + 1);
        self.state.hud_channels[i] = Default::default();
        self.on_client_authorized(eng, hooks, slot);
        self.state.refresh_player(eng, hooks, slot);
        let id = i32::from(slot) + 1;
        self.dispatch_fm_forward(
            eng,
            hooks,
            fm_forward::FM_CLIENT_PUT_IN_SERVER,
            false,
            &[id],
        );
        self.dispatch_forward_all(eng, hooks, "client_putinserver", &[id]);
        self.dispatch_fm_forward(eng, hooks, fm_forward::FM_CLIENT_PUT_IN_SERVER, true, &[id]);
    }

    /// `client_disconnect` and `client_disconnected`, while the client is still there.
    pub fn on_client_disconnect(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
    ) {
        let id = i32::from(slot) + 1;
        self.with_host(eng, hooks, |host, vm| host.drop_menu(vm, slot));
        crate::camera::remove(&mut self.state, eng, slot);
        self.dispatch_forward_all(eng, hooks, "client_disconnect", &[id]);
        let mut args = [
            Arg::Cell(id),
            Arg::Cell(0),
            Arg::Cells(vec![0; 256], None),
            Arg::Cell(255),
        ];
        self.forward(eng, hooks, "client_disconnected", &mut args);
        for post in [false, true] {
            self.dispatch_fm_forward(eng, hooks, fm_forward::FM_CLIENT_DISCONNECT, post, &[id]);
        }
    }

    /// `client_remove`: the client is gone.
    pub fn on_client_removed(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
    ) {
        let i = usize::from(slot);
        self.state.connected_slots[i] = false;
        self.state.authorized_slots[i] = false;
        self.state.arrivals[i] = Arrival::default();
        self.state.silent_footsteps[i] = false;
        self.state.last_attackers[i] = (0, 0, 0);
        let mut args = [
            Arg::Cell(i32::from(slot) + 1),
            Arg::Cell(0),
            Arg::text(b"", None),
        ];
        self.forward(eng, hooks, "client_remove", &mut args);
        self.state.client_cvars.forget_client(slot);
        self.state.players[i] = PlayerIdent::default();
    }

    /// `client_infochanged`.
    pub fn on_client_userinfo_changed(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
    ) {
        // While it runs `get_user_name` still gives the old name.
        let id = i32::from(slot) + 1;
        // `EngFunc_GetInfoKeyBuffer` too gives a client's number for its buffer.
        let args = [id, id];
        let forward = fm_forward::FM_CLIENT_USER_INFO_CHANGED;
        self.dispatch_fm_forward(eng, hooks, forward, false, &args);
        self.dispatch_forward_all(eng, hooks, "client_infochanged", &[id]);
        self.dispatch_fm_forward(eng, hooks, forward, true, &args);
        self.state.refresh_player(eng, hooks, slot);
    }

    /// The start of a frame: cvars, the log, `RequestFrame`, `server_frame`.
    pub fn dispatch_server_frame(&mut self, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        if self.plugins.is_empty() {
            return;
        }
        for slot in 0..eng.max_clients() {
            if self.state.connected_slots[usize::from(slot)] {
                self.state.refresh_player(eng, hooks, slot);
                let (weapon, clip, _) = hooks.get_active_weapon(slot);
                self.state.weapon_seen(eng, slot, weapon, clip);
            }
        }
        self.state.map_stats.frame(eng.clock());
        self.with_host(eng, hooks, |host, vm| host.sync_cvars(vm));
        self.read_log(eng, hooks);
        self.run_configs(eng, hooks);
        for (plugin, func, data) in std::mem::take(&mut self.state.calls.next_frame) {
            let func = self
                .plugins
                .get(plugin)
                .and_then(|p| p.vm.publics().get(func));
            if let Some(func) = func.map(|f| f.name.clone()) {
                self.call_one(plugin, eng, hooks, &func, &mut [Arg::Cell(data)]);
            }
        }
        self.dispatch_fm_forward(eng, hooks, fm_forward::FM_START_FRAME, false, &[]);
        for i in 0..self.plugins.len() {
            if self.plugins[i].has_server_frame {
                self.call_one(i, eng, hooks, "server_frame", &mut []);
            }
        }
        self.dispatch_fm_forward(eng, hooks, fm_forward::FM_START_FRAME, true, &[]);
    }

    /// Hands new lines of the server log to the plugins that listen.
    pub fn read_log(&mut self, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        let listens = |p: &AmxxPlugin| p.is_running() && p.vm.find_public("plugin_log").is_some();
        let on = !self.state.log_events.is_empty() || self.plugins.iter().any(listens);
        eng.watch_log(LogReader::Amxx, on);
        for line in eng.take_watched_log(LogReader::Amxx) {
            self.with_host(eng, hooks, |host, vm| host.log_line(vm, &line));
        }
    }

    fn run_configs(&mut self, eng: &mut EngineApi<'_>, hooks: &mut dyn AmxxCsHooks) {
        match self.state.configs {
            Configs::MapAt(time) if eng.clock() >= time => {
                let map = eng.map_name().to_string();
                let dir = format!("{}/maps", self.info("amxx_configsdir"));
                if self.install {
                    if let Some((prefix, _)) = map.split_once('_') {
                        self.queue_config(&format!("{dir}/prefix_{prefix}.cfg"));
                    }
                    self.queue_config(&format!("{dir}/{map}.cfg"));
                }
                self.state.configs = Configs::Queued;
            }
            Configs::Queued => {
                self.state.configs = Configs::None;
                self.dispatch_forward_all(eng, hooks, "OnConfigsExecuted", &[]);
            }
            _ => {}
        }
    }

    /// Hands what the plugins gave to `server_cmd` to the server's console, in its order. A
    /// config of AMX Mod X is put in place of its `exec`.
    pub fn flush_server_cmds(&mut self, eng: &mut EngineApi<'_>) {
        let mut left = MAX_COMMANDS;
        for text in std::mem::take(&mut self.state.pending_server_cmds) {
            for command in cs_engine::cfgexec::split_cfg_commands(&text) {
                self.send_command(eng, &command, 0, &mut left);
            }
        }
        if left == 0 {
            self.state
                .log_error("[AMXX] Too many server commands at once; the rest is dropped");
        }
    }

    fn send_command(&self, eng: &mut EngineApi<'_>, command: &str, depth: u8, left: &mut usize) {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let mut words = command.split_whitespace();
        if words.next().is_some_and(|w| w.eq_ignore_ascii_case("exec"))
            && let Some(file) = words.next().map(|f| f.trim_matches('"'))
            && depth < MAX_EXEC_DEPTH
            && let Some(text) = self.state.fs().read(file)
        {
            for inner in cs_engine::cfgexec::split_cfg_commands(&String::from_utf8_lossy(&text)) {
                self.send_command(eng, &inner, depth + 1, left);
            }
            return;
        }
        eng.server_command(command);
    }

    /// The console command `amxx`.
    pub(crate) fn amxx_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        args: &[String],
    ) -> String {
        let arg = args.get(1).map_or("", String::as_str);
        match args.first().map(|a| a.to_ascii_lowercase()).as_deref() {
            Some("plugins" | "list") => self.plugin_table(arg),
            Some("plugin") => self.plugin_details(arg),
            Some("modules") => module_table(),
            Some("cvars") => self.cvar_table(eng, arg),
            Some("cmds") => self.command_table(arg),
            Some("version") => format!("AMX Mod X {AMXX_VERSION} (cs-amxx, natives in Rust)\n"),
            Some("pause") => self.pause_command(eng, hooks, arg),
            Some("unpause") => self.unpause_command(eng, hooks, arg),
            _ => USAGE.to_string(),
        }
    }

    fn plugin_table(&self, criteria: &str) -> String {
        let row = |a: &str, v: [&str; 6]| {
            format!(
                "{a} {} {} {} {} {} {}\n",
                col(v[0], 23),
                col(v[1], 11),
                col(v[2], 17),
                col(v[3], 32),
                col(v[4], 12),
                col(v[5], 9)
            )
        };
        let mut out = "Currently loaded plugins:\n".to_string();
        out += &row(
            "       id ",
            ["name", "version", "author", "url", "file", "status"],
        );
        let (mut shown, mut running, mut errors) = (0, 0, String::new());
        let wanted = criteria.to_ascii_lowercase();
        for (i, p) in self.plugins.iter().enumerate() {
            let m = &self.state.plugin_metas[i];
            let known = |s: &str| if s.is_empty() { "unknown" } else { s }.to_string();
            let title = known(&m.title);
            if ![&title, &p.name]
                .iter()
                .any(|t| t.to_ascii_lowercase().contains(&wanted))
            {
                continue;
            }
            shown += 1;
            running += usize::from(p.is_running());
            let (version, author, url) = (known(&m.version), known(&m.author), known(&m.url));
            let head = format!(" [{shown:3}] {i:<3}");
            out += &row(
                &head,
                [&title, &version, &author, &url, &p.name, p.status_word()],
            );
            match &p.status {
                PluginStatus::BadLoad(e) => {
                    errors += &format!("({shown:3}) Load fails: {e}\n");
                }
                PluginStatus::Failed(e) => errors += &format!("({shown:3}) Error: {e}\n"),
                _ => {}
            }
        }
        out + &errors + &format!("{shown} plugins, {running} running\n")
    }

    fn plugin_details(&self, id: &str) -> String {
        if id.is_empty() {
            return "Usage: amxx plugin [ id ]\nFor a list of plugins, use the \"amxx plugins\" command\n"
                .to_string();
        }
        let Ok(i) = id.parse::<usize>() else {
            return format!("Invalid plugin index {id}.\n");
        };
        let Some(p) = self.plugins.get(i) else {
            return format!("Plugin index {i} not found.\n");
        };
        let m = &self.state.plugin_metas[i];
        [
            ("Name", m.title.as_str()),
            ("Version", &m.version),
            ("Author", &m.author),
            ("URL", &m.url),
            ("Description", &m.description),
            ("Filename", &p.name),
            ("Status", p.status_word()),
        ]
        .iter()
        .map(|(what, value)| format!("   {what}: {value}\n"))
        .collect()
    }

    fn cvar_table(&self, eng: &EngineApi<'_>, plugin: &str) -> String {
        let mut out = "\nManaged cvars:\n".to_string();
        let row = |a: &str, v: [&str; 6]| {
            let [name, value, plugin, hooked, min, max] = v;
            format!(
                "{a} {} {} {} {} {} {}\n",
                col(name, 24),
                col(value, 24),
                col(plugin, 18),
                col(hooked, 8),
                col(min, 8),
                col(max, 8)
            )
        };
        out += &row(
            "      ",
            ["NAME", "VALUE", "PLUGIN", "HOOKED", "MIN", "MAX"],
        );
        out += &format!(" {}\n", ["-"; 53].join(" "));
        let mut n = 0;
        for c in self.state.plugin_cvars() {
            let owner = c.owner().and_then(|o| self.plugins.get(o));
            let owner = owner.map_or("", |p| p.name.as_str());
            if !owner
                .to_ascii_lowercase()
                .contains(&plugin.to_ascii_lowercase())
            {
                continue;
            }
            n += 1;
            let value = eng.cvar_str(&c.name).unwrap_or_default();
            let bound = |b: Option<f32>| b.map_or("-".to_string(), |b| format!("{b:.2}"));
            let [low, high] = eng.cvar_bounds(&c.name);
            let hooked = if self.state.cvars.is_hooked(&c.name) {
                "yes"
            } else {
                "no"
            };
            let values = [&*c.name, &value, owner, hooked, &bound(low), &bound(high)];
            out += &row(&format!(" [{n:3}]"), values);
        }
        out
    }

    fn command_table(&self, plugin: &str) -> String {
        let row = |a: &str, name: &str, access: &str, kind: &str, plugin: &str| {
            format!(
                "{a} {} {} {} {}\n",
                col(name, 24),
                col(access, 16),
                col(kind, 8),
                col(plugin, 16)
            )
        };
        let mut out = "Registered commands:\n".to_string();
        out += &row("      ", "name", "access", "type", "plugin");
        let mut n = 0;
        let kinds: [(&[RegisteredCommand], &str); 3] = [
            (&self.state.concmds, "console"),
            (&self.state.srvcmds, "server"),
            (&self.state.clcmds, "client"),
        ];
        for (list, kind) in kinds {
            for c in list {
                let file = &self.plugins[c.plugin_idx].name;
                if file
                    .to_ascii_lowercase()
                    .contains(&plugin.to_ascii_lowercase())
                {
                    n += 1;
                    let access = format_amxx_flags(c.flags.max(0));
                    out += &row(&format!(" [{n:3}]"), &c.command, &access, kind, file);
                }
            }
        }
        out + &format!("{n} commands\n")
    }

    /// The plugin a console command means: the start of its file name.
    fn named_plugin(&self, name: &str) -> Option<usize> {
        let fits = |p: &AmxxPlugin| {
            let start = p.name.get(..name.len());
            start.is_some_and(|s| s.eq_ignore_ascii_case(name))
        };
        (!name.is_empty()).then(|| self.plugins.iter().position(fits))?
    }

    fn pause_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        name: &str,
    ) -> String {
        let Some(i) = self.named_plugin(name) else {
            return format!("Couldn't find plugin matching \"{name}\"\n");
        };
        let file = self.plugins[i].name.clone();
        match self.plugins[i].status {
            PluginStatus::Running => {
                self.call_one(i, eng, hooks, "plugin_pause", &mut []);
                self.plugins[i].status = PluginStatus::Paused;
                format!("Paused plugin \"{file}\"\n")
            }
            PluginStatus::Paused => format!("Plugin \"{file}\" is already paused.\n"),
            _ => format!("Plugin \"{file}\" is stopped and may not be paused.\n"),
        }
    }

    fn unpause_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        name: &str,
    ) -> String {
        let Some(i) = self.named_plugin(name) else {
            return format!("Couldn't find plugin matching \"{name}\"\n");
        };
        let file = self.plugins[i].name.clone();
        match self.plugins[i].status {
            PluginStatus::Paused => {
                self.plugins[i].status = PluginStatus::Running;
                self.call_one(i, eng, hooks, "plugin_unpause", &mut []);
                format!("Unpaused plugin \"{file}\"\n")
            }
            PluginStatus::Running => format!("Plugin {file} can't be unpaused right now.\n"),
            _ => format!("Plugin \"{file}\" is stopped and may not be unpaused.\n"),
        }
    }
}

fn module_table() -> String {
    let row = |a: &str, name: &str, version: &str, author: &str, status: &str| {
        format!(
            "{a} {} {} {} {}\n",
            col(name, 23),
            col(version, 11),
            col(author, 20),
            col(status, 11)
        )
    };
    let mut out = "Currently loaded modules:\n".to_string();
    out += &row("     ", "name", "version", "author", "status");
    for (i, (title, _)) in MODULE_TITLES.iter().enumerate() {
        out += &row(
            &format!(" [{:2}]", i + 1),
            title,
            AMXX_VERSION,
            "AMX Mod X Dev Team",
            "running",
        );
    }
    out + &format!("{0} modules, {0} correct\n", MODULE_TITLES.len())
}

const USAGE: &str = "Usage: amxx < command > [ argument ]
Commands:
   version                    - display amxx version info
   plugins [ criteria ]       - list plugins currently loaded or ones matching given search criteria
   plugin [ id ]              - information about a plugin
   modules                    - list modules currently loaded
   cvars [ plugin ]           - list cvars handled by amxx
   cmds [ plugin ]            - list commands registered by plugins
   pause < plugin >           - pause a running plugin
   unpause < plugin >         - unpause a previously paused plugin
";

pub(crate) const NATIVES: &[(&str, StateFn)] = &[("AutoExecConfig", |s, vm, p| {
    let plugin = s.calls.running.last().copied().unwrap_or(0);
    let count = vm.param_count(p)?;
    let text = |i| {
        if count >= i {
            vm.param_string(p, i)
        } else {
            Ok(String::new())
        }
    };
    let (mut name, folder) = (text(2)?, text(3)?);
    if name.is_empty() {
        let file = s.running_file();
        name = format!("plugin-{}", file.split('.').next().unwrap_or(file));
    }
    let folder = if folder.is_empty() {
        folder
    } else {
        format!("{folder}/")
    };
    s.auto_configs.push(AutoConfig {
        plugin,
        path: format!("plugins/{folder}{name}.cfg"),
        create: vm.param_or(p, 1, 1)? != 0,
    });
    Ok(1)
})];
