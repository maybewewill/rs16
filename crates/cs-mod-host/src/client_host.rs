//! Client-side sandboxed WASM mod host ([`ClientModHost`]) running custom HUD draw commands,
//! custom usermsg listeners, and client input hooks.

use std::collections::BTreeMap;

use cs_mod_api::{HookAction, HudDrawCmd, ModManifest};
use tracing::warn;

use crate::natives::{ActiveEvent, EngineOp, EngineSnapshot};
use crate::runtime::{ModExecContext, ModInstance, ModRuntime, WasmiRuntime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientModStatus {
    Active,
    Faulted(String),
}

struct ClientMod {
    manifest: ModManifest,
    instance: Option<Box<dyn ModInstance>>,
    status: ClientModStatus,
    storage: BTreeMap<String, String>,
    last_hud_cmds: Vec<HudDrawCmd>,
}

/// Runs approved client-side WASM mods safely inside `cs-client` and `cs-web`.
pub struct ClientModHost {
    runtime: Box<dyn ModRuntime>,
    mods: BTreeMap<String, ClientMod>,
    order: Vec<String>,
    pending_execs: Vec<String>,
    /// The newest payload of each message, for the mods that load later: a player may allow a
    /// mod long after the server has told it its state.
    newest: BTreeMap<String, Vec<u8>>,
}

/// Names whose newest payload is kept.
const NEWEST_CAPACITY: usize = 64;

impl Default for ClientModHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientModHost {
    pub fn new() -> Self {
        Self {
            runtime: Box::new(WasmiRuntime::new()),
            mods: BTreeMap::new(),
            order: Vec::new(),
            pending_execs: Vec::new(),
            newest: BTreeMap::new(),
        }
    }

    pub fn load_client_mod(
        &mut self,
        manifest: ModManifest,
        wasm_or_wat: &[u8],
    ) -> Result<(), String> {
        let id = manifest.id.clone();
        self.unload_mod(&id);
        let mut instance = self
            .runtime
            .instantiate(
                &id,
                wasm_or_wat,
                manifest.permissions,
                manifest.max_memory_bytes,
            )
            .map_err(|e| e.to_string())?;
        let snap = EngineSnapshot::default();
        let ev = ActiveEvent::default();
        let mut storage = BTreeMap::new();
        let ctx = ModExecContext {
            snapshot: &snap,
            event: &ev,
            storage: &storage,
            fuel_budget: manifest.fuel_per_frame,
            live: None,
        };
        let init_out = instance.call_init(&ctx).map_err(|e| e.to_string())?;
        Self::apply_storage_writes(&mut storage, init_out.storage_writes);
        self.push_client_execs(init_out.ops);

        self.mods.insert(
            id.clone(),
            ClientMod {
                manifest,
                instance: Some(instance),
                status: ClientModStatus::Active,
                storage,
                last_hud_cmds: Vec::new(),
            },
        );
        self.order.push(id.clone());
        for (name, payload) in self.newest.clone() {
            self.tell(&id, &name, &payload);
        }
        Ok(())
    }

    fn apply_storage_writes(
        storage: &mut BTreeMap<String, String>,
        writes: Vec<(String, Option<String>)>,
    ) {
        for (k, v) in writes {
            match v {
                Some(val) => {
                    storage.insert(k, val);
                }
                None => {
                    storage.remove(&k);
                }
            }
        }
    }

    fn push_client_execs(&mut self, ops: Vec<EngineOp>) {
        for op in ops {
            if let EngineOp::Live { name, .. } = &op {
                tracing::warn!(
                    "`{name}` is for plugins on the server; on a client it does nothing"
                );
            }
            if let EngineOp::ClientExec { line } = op {
                self.pending_execs.push(line);
            }
        }
    }

    fn apply_outcome(
        &mut self,
        id: &str,
        storage_writes: Vec<(String, Option<String>)>,
        ops: Vec<EngineOp>,
    ) {
        if let Some(m) = self.mods.get_mut(id) {
            Self::apply_storage_writes(&mut m.storage, storage_writes);
        }
        self.push_client_execs(ops);
    }

    pub fn unload_mod(&mut self, id: &str) -> bool {
        self.order.retain(|x| x != id);
        self.mods.remove(id).is_some()
    }

    pub fn status(&self, id: &str) -> Option<&ClientModStatus> {
        self.mods.get(id).map(|m| &m.status)
    }

    pub fn storage_get(&self, id: &str, key: &str) -> Option<&str> {
        self.mods.get(id)?.storage.get(key).map(String::as_str)
    }

    /// Hands a message of the server to every mod. A mod that loads later gets the newest one
    /// of each name.
    pub fn on_usermsg(&mut self, msg_name: &str, payload: &[u8]) {
        if self.newest.len() < NEWEST_CAPACITY || self.newest.contains_key(msg_name) {
            self.newest.insert(msg_name.to_string(), payload.to_vec());
        }
        for id in self.order.clone() {
            self.tell(&id, msg_name, payload);
        }
    }

    fn tell(&mut self, id: &str, msg_name: &str, payload: &[u8]) {
        let snap = EngineSnapshot::default();
        let ev = ActiveEvent {
            str_args: [msg_name.to_string(), String::new(), String::new()],
            payload: payload.to_vec(),
            ..Default::default()
        };
        let Some(m) = self.mods.get_mut(id) else {
            return;
        };
        let Some(ref mut inst) = m.instance else {
            return;
        };
        let ctx = ModExecContext {
            snapshot: &snap,
            event: &ev,
            storage: &m.storage,
            fuel_budget: m.manifest.fuel_per_frame,
            live: None,
        };
        match inst.call_client_usermsg(&ctx) {
            Ok(out) => self.apply_outcome(id, out.storage_writes, out.ops),
            Err(err) => self.fault_mod(id, err.to_string()),
        }
    }

    pub fn on_input(&mut self, key: i32, pressed: bool) -> HookAction {
        let snap = EngineSnapshot::default();
        let ev = ActiveEvent::default();
        let ids = self.order.clone();
        let mut final_action = HookAction::Continue;
        for id in ids {
            let res = {
                let Some(m) = self.mods.get_mut(&id) else {
                    continue;
                };
                let Some(ref mut inst) = m.instance else {
                    continue;
                };
                let ctx = ModExecContext {
                    snapshot: &snap,
                    event: &ev,
                    storage: &m.storage,
                    fuel_budget: m.manifest.fuel_per_frame,
                    live: None,
                };
                inst.call_client_input(key, pressed, &ctx)
            };
            match res {
                Ok(out) => {
                    self.apply_outcome(&id, out.storage_writes, out.ops);
                    if out.action == HookAction::Supercede {
                        return HookAction::Supercede;
                    }
                    if out.action == HookAction::Handled {
                        final_action = HookAction::Handled;
                    }
                }
                Err(err) => self.fault_mod(&id, err.to_string()),
            }
        }
        final_action
    }

    /// Runs `cs_mod_client_hud` across all active client mods and returns combined draw commands.
    pub fn render_hud(
        &mut self,
        dt_ms: i32,
        health: i32,
        armor: i32,
        money: i32,
    ) -> Vec<HudDrawCmd> {
        let snap = EngineSnapshot {
            client_health: health,
            client_armor: armor,
            client_money: money,
            ..Default::default()
        };
        let ev = ActiveEvent::default();
        let mut all_cmds = Vec::new();
        let ids = self.order.clone();
        for id in ids {
            let res = {
                let Some(m) = self.mods.get_mut(&id) else {
                    continue;
                };
                let Some(ref mut inst) = m.instance else {
                    continue;
                };
                let ctx = ModExecContext {
                    snapshot: &snap,
                    event: &ev,
                    storage: &m.storage,
                    fuel_budget: m.manifest.fuel_per_frame,
                    live: None,
                };
                inst.call_client_hud(dt_ms, &ctx)
            };
            match res {
                Ok(out) => {
                    let hud_cmds = out.hud_cmds;
                    self.apply_outcome(&id, out.storage_writes, out.ops);
                    if let Some(m) = self.mods.get_mut(&id) {
                        m.last_hud_cmds = hud_cmds.clone();
                    }
                    all_cmds.extend(hud_cmds);
                }
                Err(err) => self.fault_mod(&id, err.to_string()),
            }
        }
        all_cmds
    }

    pub fn take_execs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_execs)
    }

    fn fault_mod(&mut self, id: &str, reason: String) {
        warn!(mod_id = id, %reason, "client mod faulted; disabling");
        if let Some(m) = self.mods.get_mut(id) {
            m.instance = None;
            m.status = ClientModStatus::Faulted(reason);
        }
    }
}
