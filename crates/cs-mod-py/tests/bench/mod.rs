//! A server on an empty map with plugins and bots, and what it writes into its log.
#![allow(dead_code)] // Each test program uses a part of it.

pub mod hand;
pub mod wasm;

use std::sync::{Arc, Mutex};

use cs_assets::bsp::{BspMap, Entity};
use cs_assets::demo_pack::{DEMO_MAP_NAME, build_instant_demo_pack};
use cs_cvar::CVarRegistry;
use cs_engine::{Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_mod_host::{ModStatus, ModdedGame, ServerModHost};
use cs_mod_py::attach_python_runtime;
use cs_proto48::delta::DeltaRegistry;
use cs_transport::LoopbackHub;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

pub struct Bench {
    pub server: Server<ModdedGame<CsGame>>,
    hub: LoopbackHub,
    now: f64,
}

fn entity(class: &str, origin: &str) -> Entity {
    let pair = |k: &str, v: &str| (k.to_string(), v.to_string());
    Entity {
        properties: vec![pair("classname", class), pair("origin", origin)],
    }
}

pub fn map() -> ServerMap {
    let mut entities = vec![entity("worldspawn", "0 0 0")];
    for n in 0..16 {
        let y = n * 64;
        entities.push(entity("info_player_start", &format!("0 {y} 64")));
        entities.push(entity("info_player_deathmatch", &format!("256 {y} 64")));
    }
    ServerMap::stub_with_entities("de_dust2", entities)
}

/// A map with walls and textures, which is made here.
pub fn walls() -> ServerMap {
    let files = build_instant_demo_pack().to_vfs();
    let raw = files.read_bytes(&format!("maps/{DEMO_MAP_NAME}.bsp"));
    let bsp = BspMap::load(&files, DEMO_MAP_NAME).unwrap();
    ServerMap::from_bsp(DEMO_MAP_NAME, &raw.unwrap(), Arc::new(bsp)).unwrap()
}

/// A host with the Python plugins `(name, source)`.
pub fn host_with(plugins: &[(&str, &str)]) -> ServerModHost {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    for (name, source) in plugins {
        host.load_python_source(name, &format!("{name}.py"), source, None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    host
}

impl Bench {
    pub fn new(plugins: &[(&str, &str)]) -> Self {
        Self::with_host(host_with(plugins))
    }

    pub fn with_host(host: ServerModHost) -> Self {
        Self::on_map(host, map())
    }

    pub fn on_map(host: ServerModHost, map: ServerMap) -> Self {
        Self::on(map, CsGame::new(), host)
    }

    pub fn on(map: ServerMap, game: CsGame, host: ServerModHost) -> Self {
        // `SHOW_LOG=1 cargo test ... -- --nocapture NAME` prints what the server writes.
        if std::env::var_os("SHOW_LOG").is_some() {
            let _ = tracing::subscriber::set_global_default(Lines(Default::default()));
        }
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("mp_freezetime", "0");
        let server = Server::new(
            ServerConfig {
                max_clients: 32,
                ..ServerConfig::default()
            },
            map,
            ModdedGame::new(game, host),
            DeltaRegistry::cs16_default(),
            cvars,
        );
        Self {
            server,
            hub: LoopbackHub::new(),
            now: 0.0,
        }
    }

    pub fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds * 100.0).round() as u32 {
            self.frame(0.01);
        }
    }

    /// One frame of the server that takes this long.
    pub fn frame(&mut self, seconds: f64) {
        self.now += seconds;
        self.server.frame(&mut self.hub, self.now);
    }

    /// The same map again, as `changelevel` does it.
    pub fn change_map(&mut self) {
        self.server.change_map(map());
    }

    pub fn add_bots(&mut self, count: usize) {
        for _ in 0..count {
            let _ = self.server.console_command("bot_add");
        }
        self.run(0.5);
    }

    /// What the plugin `id` stored under `key`.
    pub fn stored(&self, id: &str, key: &str) -> Option<String> {
        let host = &self.server.game().host;
        host.stored(id)?.get(key).cloned()
    }

    pub fn active(&self, id: &str) -> bool {
        self.status(id) == Some(ModStatus::Active)
    }

    pub fn status(&self, id: &str) -> Option<ModStatus> {
        let mods = self.server.game().host.list_mods();
        mods.into_iter().find(|m| m.id == id).map(|m| m.status)
    }
}

struct Text(Arc<Mutex<Vec<String>>>);

impl Visit for Text {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0.lock().unwrap().push(format!("{value:?}"));
        }
    }
}

struct Lines(Arc<Mutex<Vec<String>>>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        event.record(&mut Text(Arc::clone(&self.0)));
        if std::env::var_os("SHOW_LOG").is_some() {
            println!("log: {}", self.0.lock().unwrap().last().unwrap());
        }
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

/// What the log says while `run` runs.
pub fn logged<R>(run: impl FnOnce() -> R) -> (R, Vec<String>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let result = tracing::subscriber::with_default(Lines(Arc::clone(&lines)), run);
    let lines = std::mem::take(&mut *lines.lock().unwrap());
    (result, lines)
}

/// A plugin with every permission these tests need.
pub fn plugin(id: &str, body: &str) -> String {
    format!(
        r#"
from cs16 import mod, HookId, HookAction

@mod.info(id="{id}", version="1.0.0",
          permissions=["entities", "timers", "storage", "traces", "cvars", "commands",
                       "messages", "raw_messages", "sound", "vfx", "files"])
def _meta():
    pass

def note(*words):
    line = " ".join([str(word) for word in words])
    mod.storage.set("said", mod.storage.get("said", "") + line + " ")

# Notes nothing if it is refused for the reason `why`.
def refused(what, why):
    try:
        note("not refused:", what())
    except ValueError as error:
        if why not in str(error):
            note(error)

{body}
"#
    )
}

/// Runs the plugins with `bots` bots; what each of them noted. None of them may make a mistake.
pub fn said(plugins: &[(&str, &str)], bots: usize, seconds: f64) -> Vec<String> {
    let (said, lines) = logged(|| play(plugins, bots, seconds));
    let errors: Vec<&String> = lines.iter().filter(|l| l.contains("Error")).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    said
}

pub fn play(plugins: &[(&str, &str)], bots: usize, seconds: f64) -> Vec<String> {
    let sources: Vec<String> = plugins.iter().map(|(id, body)| plugin(id, body)).collect();
    let named = plugins.iter().zip(&sources);
    let named: Vec<(&str, &str)> = named.map(|((id, _), s)| (*id, s.as_str())).collect();
    play_on(host_with(&named), plugins, bots, seconds)
}

/// The same on a host that may have other plugins, too.
pub fn play_on(
    host: ServerModHost,
    plugins: &[(&str, &str)],
    bots: usize,
    seconds: f64,
) -> Vec<String> {
    let mut b = Bench::with_host(host);
    b.add_bots(bots);
    b.run(seconds);
    let of = |id: &str| {
        assert!(b.active(id), "{id} is stopped");
        b.stored(id, "said").unwrap_or_default().trim().to_string()
    };
    plugins.iter().map(|(id, _)| of(id)).collect()
}
