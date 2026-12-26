//! Plays the halves: one server each, on as many threads as there are jobs.

use std::collections::{BTreeSet, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, mpsc};
use std::time::Instant;

use cs_assets::bsp::BspMap;
use cs_cvar::CVarRegistry;
use cs_engine::{Server, ServerAssets, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_game::mod_hooks::CsHookSink;
use cs_platform::{ConfigStorage, MemoryStorage};
use cs_proto48::delta::DeltaRegistry;
use cs_transport::LoopbackHub;
use cs_vfs::Vfs;
use glam::Vec3;

use crate::options::{Options, Settings};
use crate::stats::{Round, SideStats};
use crate::watch::{Stuck, Watch};

/// Frames of a second of the game, the default of `sys_ticrate`.
const FPS: f64 = 100.0;
/// The threads' stack: the server and the game are too big for the usual one on Windows.
const STACK: usize = 16 << 20;

/// What makes a server without players go on for ever. The rest are the server's defaults;
/// `server.cfg` and the like are not read, so the files of a player do not change the result.
const SERVER: [(&str, &str); 10] = [
    ("bot_quota", "0"),
    ("mp_autokick", "0"),
    ("mp_autoteambalance", "0"),
    ("mp_fraglimit", "0"),
    ("mp_limitteams", "0"),
    ("mp_maxrounds", "0"),
    ("mp_timelimit", "0"),
    ("mp_winlimit", "0"),
    ("mp_tkpunish", "0"),
    ("sv_lan", "1"),
];

/// One half: who played what, and what was seen.
#[derive(Debug, Clone)]
pub struct Half {
    /// Side A played the terrorists.
    pub a_is_t: bool,
    /// The terrorists and the counter-terrorists.
    pub teams: [SideStats; 2],
    pub rounds: Vec<Round>,
    pub stuck: Vec<(Stuck, String)>,
    pub game_secs: f64,
    pub wall_secs: f64,
}

impl Half {
    /// What side A (0) or B (1) did.
    pub fn side(&self, side: usize) -> &SideStats {
        &self.teams[side ^ usize::from(!self.a_is_t)]
    }
}

#[derive(Debug, Clone)]
pub struct MapReport {
    pub map: String,
    pub halves: Vec<Half>,
    pub errors: Vec<String>,
}

/// The navigation mesh of a map, made once and handed to all servers. It is not kept on the disk:
/// the arena measures the mesh this build makes.
#[derive(Clone, Default)]
struct Nav(Arc<Mutex<MemoryStorage>>);

impl Nav {
    fn with<T>(&self, f: impl FnOnce(&mut MemoryStorage) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl ConfigStorage for Nav {
    fn load(&self, key: &str) -> Option<String> {
        self.with(|s| s.load(key))
    }
    fn save(&mut self, key: &str, value: &str) -> Result<(), String> {
        self.with(|s| s.save(key, value))
    }
    fn remove(&mut self, key: &str) -> Result<(), String> {
        self.with(|s| s.remove(key))
    }
}

pub(crate) struct Map {
    pub(crate) name: String,
    raw: Vec<u8>,
    bsp: Arc<BspMap>,
    nav: Nav,
    /// Where a player can stand: the middles of the areas of the mesh.
    pub(crate) spots: Arc<Vec<Vec3>>,
}

/// The maps of a run. Each is read by the first who asks for it.
pub(crate) struct Maps<'a> {
    vfs: &'a Vfs,
    names: &'a [String],
    maps: Vec<OnceLock<Result<Map, String>>>,
}

impl<'a> Maps<'a> {
    pub(crate) fn new(vfs: &'a Vfs, names: &'a [String]) -> Self {
        let maps = names.iter().map(|_| OnceLock::new()).collect();
        Self { vfs, names, maps }
    }

    pub(crate) fn get(&self, m: usize) -> Result<&Map, String> {
        self.maps[m]
            .get_or_init(|| Map::load(self.vfs, &self.names[m]))
            .as_ref()
            .map_err(Clone::clone)
    }
}

/// A crash of one server is an error of that server only.
pub(crate) fn guarded<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err("the server crashed".to_string()))
}

pub(crate) fn big_thread() -> std::thread::Builder {
    std::thread::Builder::new().stack_size(STACK)
}

impl Map {
    fn load(vfs: &Vfs, name: &str) -> Result<Self, String> {
        let raw = vfs
            .read_bytes(&format!("maps/{name}.bsp"))
            .map_err(|e| format!("cannot read the map: {e}"))?;
        let mut bsp = BspMap::load(vfs, name).map_err(|e| format!("cannot load the map: {e}"))?;
        // Only pictures need these.
        bsp.lightmap_atlas.rgba = Vec::new();
        bsp.render_vertices = Vec::new();
        bsp.render_indices = Vec::new();
        bsp.batches = Vec::new();
        for t in &mut bsp.textures {
            t.rgba = Vec::new();
        }
        let mut map = Self {
            name: name.to_string(),
            raw,
            bsp: Arc::new(bsp),
            nav: Nav::default(),
            spots: Arc::default(),
        };
        // The first bot makes the mesh, which goes into `nav`.
        let mut table = Table::new(&map, vfs, &[], 1, 1, None)?;
        table.server.console_command("bot_add_t");
        table.step(5);
        let mesh = table.server.game().bot_nav_mesh();
        let areas = mesh.ok_or("no navigation mesh")?.areas();
        // The middle of a standing player is 36 above its feet.
        let spots = areas.iter().map(|a| a.center() + Vec3::Z * 37.0).collect();
        map.spots = Arc::new(spots);
        Ok(map)
    }
}

/// A server and its clock.
pub(crate) struct Table {
    pub(crate) server: Box<Server<CsGame>>,
    hub: LoopbackHub,
    frames: u32,
}

impl Table {
    pub(crate) fn new(
        map: &Map,
        vfs: &Vfs,
        cvars: &[(String, String)],
        slots: u8,
        seed: u32,
        watch: Option<Box<dyn CsHookSink>>,
    ) -> Result<Self, String> {
        let mut registry = CVarRegistry::new_with_defaults();
        for (name, value) in SERVER {
            registry.set(name, value);
        }
        for (name, value) in cvars {
            registry.set(name, value.as_str());
        }
        let server_map = ServerMap::from_bsp(&map.name, &map.raw, map.bsp.clone())
            .ok_or("the map has no valid header")?;
        let mut game = CsGame::new();
        game.load_motd(vfs);
        game.seed_random(seed);
        cs_game::bots::set_nav_cache_storage(game.state_mut(), Some(Box::new(map.nav.clone())));
        // Nor the cache of the player on this machine, with meshes of older versions: no file can
        // have this name.
        cs_game::bots::set_nav_cache_dir(game.state_mut(), Some("\0".into()));
        if let Some(watch) = watch {
            game.set_hook_sink(watch);
        }
        let models = vfs.clone();
        let server = Server::new_with_assets_boxed(
            ServerConfig {
                max_clients: slots,
                random_seed: seed,
                ..ServerConfig::default()
            },
            server_map,
            game,
            DeltaRegistry::cs16_default(),
            registry,
            ServerAssets {
                // The players' models have the hit boxes.
                model_loader: Some(Arc::new(move |name| models.read_bytes(name).ok())),
                ..ServerAssets::default()
            },
        );
        Ok(Self {
            server,
            hub: LoopbackHub::new(),
            frames: 0,
        })
    }

    pub(crate) fn step(&mut self, frames: u32) {
        for _ in 0..frames {
            self.frames += 1;
            self.server
                .frame(&mut self.hub, f64::from(self.frames) / FPS);
        }
    }

    fn now(&self) -> f64 {
        f64::from(self.frames) / FPS
    }
}

/// The settings of the server for a half: a cvar both sides give the same value is set for all,
/// one that differs through its `_t` and `_ct`.
pub fn side_cvars(
    registry: &CVarRegistry,
    a: &Settings,
    b: &Settings,
    a_is_t: bool,
) -> Result<Settings, String> {
    let find = |list: &Settings, name: &str| {
        list.iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let mut names: Vec<&String> = a.iter().chain(b).map(|(n, _)| n).collect();
    names.sort();
    names.dedup();
    let mut out = Vec::new();
    for name in names {
        if registry.get(name).is_none() {
            return Err(format!("this build has no cvar `{name}`"));
        }
        let (va, vb) = (find(a, name), find(b, name));
        if va == vb {
            out.extend(va.map(|v| (name.clone(), v)));
            continue;
        }
        let (t, ct) = (format!("{name}_t"), format!("{name}_ct"));
        if registry.get(&t).is_none() || registry.get(&ct).is_none() {
            return Err(format!(
                "`{name}` is the same for both teams in this build (there is no `{t}` and \
                 `{ct}`): give A and B the same value, or none"
            ));
        }
        let (vt, vct) = if a_is_t { (va, vb) } else { (vb, va) };
        out.extend(vt.map(|v| (t, v)));
        out.extend(vct.map(|v| (ct, v)));
    }
    Ok(out)
}

pub(crate) fn check(o: &Options) -> Result<(), String> {
    let registry = CVarRegistry::new_with_defaults();
    side_cvars(&registry, &o.a, &o.b, true)?;
    match o.set.iter().find(|(n, _)| registry.get(n).is_none()) {
        Some((name, _)) => Err(format!("this build has no cvar `{name}`")),
        None => Ok(()),
    }
}

/// Rounds of each half and the number of halves: whole matches, both halves equally long.
fn plan(o: &Options) -> (u32, u32) {
    let halves = 2 * o.rounds.div_ceil(2 * o.half);
    (o.rounds.div_ceil(halves), halves)
}

/// What the random numbers of a half (or another part of the run) start from.
pub(crate) fn seed_of(o: &Options, map: &str, half: u32) -> u32 {
    // FNV-1a over what makes this half another one.
    let mut h = 0x811c_9dc5_u32;
    for b in o
        .seed
        .to_le_bytes()
        .into_iter()
        .chain(map.bytes())
        .chain(half.to_le_bytes())
    {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h
}

fn play_half(map: &Map, vfs: &Vfs, o: &Options, half: u32, rounds: u32) -> Result<Half, String> {
    let start = Instant::now();
    let a_is_t = half.is_multiple_of(2);
    let mut cvars = o.set.clone();
    cvars.extend(side_cvars(
        &CVarRegistry::new_with_defaults(),
        &o.a,
        &o.b,
        a_is_t,
    )?);
    let watch = Watch::default();
    let slots = 2 * o.players;
    let seed = seed_of(o, &map.name, half);
    let mut t = Table::new(map, vfs, &cvars, slots, seed, Some(Box::new(watch.clone())))?;
    t.step(10);
    for _ in 0..o.players {
        for add in ["bot_add_t", "bot_add_ct"] {
            t.server.console_command(add);
            t.step(3);
        }
    }
    let joined = t.server.fake_client_count();
    if joined != usize::from(slots) {
        return Err(format!("only {joined} of {slots} bots could join"));
    }
    // The match starts by itself once both teams have a player; then again, with everybody.
    t.step(500);
    t.server.console_command("sv_restart 1");
    watch.arm();
    t.step(300);
    if !watch.is_live() {
        return Err("the match does not start".to_string());
    }
    let cvar = |name: &str| f64::from(t.server.cvar_str(name).parse::<f32>().unwrap_or(0.0));
    let longest = cvar("mp_roundtime") * 60.0 + cvar("mp_freezetime") + cvar("mp_c4timer") + 60.0;
    let (from, clock) = (t.now(), t.server.sv_time());
    for round in 0..rounds as usize {
        let begun = t.now();
        while watch.rounds_done() <= round {
            if t.now() - begun > longest {
                return Err(format!("round {} did not end", round + 1));
            }
            t.step(10);
        }
    }
    // What goes off with the round end is counted a moment later.
    t.step(50);
    let late = (t.now() - from) - (t.server.sv_time() - clock);
    if late.abs() > 0.5 {
        return Err(format!("the clock of the server is {late:.1} s off"));
    }
    let seen = watch.finish();
    let mesh = t.server.game().bot_nav_mesh();
    let place = |s: &Stuck| {
        mesh.and_then(|m| m.get_place(s.pos))
            .unwrap_or_default()
            .to_string()
    };
    Ok(Half {
        a_is_t,
        teams: seen.teams,
        rounds: seen.rounds,
        stuck: seen.stuck.values().map(|s| (s.clone(), place(s))).collect(),
        game_secs: t.now() - from,
        wall_secs: start.elapsed().as_secs_f64(),
    })
}

/// Plays all maps. `done` gets each map in the order asked for, as soon as it is played.
pub fn run_on(
    vfs: &Vfs,
    o: &Options,
    mut done: impl FnMut(&MapReport),
) -> Result<Vec<MapReport>, String> {
    check(o)?;
    let (rounds, halves) = plan(o);
    let maps = Maps::new(vfs, &o.maps);
    let jobs: Mutex<VecDeque<(usize, u32)>> = Mutex::new(
        // Every map once before any map again: its first half also makes the mesh, and the others
        // would only wait for it.
        (0..halves)
            .flat_map(|h| (0..o.maps.len()).map(move |m| (m, h)))
            .collect(),
    );
    let next = || {
        jobs.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    };
    let work = |tx: mpsc::Sender<(usize, u32, Result<Half, String>)>| {
        while let Some((m, h)) = next() {
            let result = guarded(|| play_half(maps.get(m)?, vfs, o, h, rounds));
            if tx.send((m, h, result)).is_err() {
                return;
            }
        }
    };
    let mut reports: Vec<MapReport> = Vec::new();
    std::thread::scope(|scope| -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        for _ in 0..o.jobs.clamp(1, (o.maps.len() * halves as usize).max(1)) {
            let tx = tx.clone();
            big_thread()
                .spawn_scoped(scope, || work(tx))
                .map_err(|e| format!("no thread: {e}"))?;
        }
        drop(tx);
        type Slots = Vec<Option<Result<Half, String>>>;
        let mut slots: Vec<Slots> = o.maps.iter().map(|_| vec![None; halves as usize]).collect();
        for (m, h, result) in rx {
            slots[m][h as usize] = Some(result);
            while let Some(row) = slots
                .get(reports.len())
                .filter(|row| row.iter().all(Option::is_some))
            {
                let mut report = MapReport {
                    map: o.maps[reports.len()].clone(),
                    halves: Vec::new(),
                    errors: Vec::new(),
                };
                for (h, result) in row.iter().flatten().enumerate() {
                    match result {
                        Ok(half) => report.halves.push(half.clone()),
                        Err(e) => report.errors.push(format!("half {}: {e}", h + 1)),
                    }
                }
                let every: BTreeSet<&String> = row
                    .iter()
                    .flatten()
                    .filter_map(|r| r.as_ref().err())
                    .collect();
                if let (Some(e), 1, true) = (every.first(), every.len(), report.halves.is_empty()) {
                    report.errors = vec![format!("every half: {e}")];
                }
                done(&report);
                reports.push(report);
            }
        }
        Ok(())
    })?;
    Ok(reports)
}

/// [`run_on`] with the game files of the options. `Ok(None)` when there are none.
pub fn run(o: &Options, done: impl FnMut(&MapReport)) -> Result<Option<Vec<MapReport>>, String> {
    let Ok(vfs) = Vfs::discover(o.gamedir.as_deref(), Default::default()) else {
        return Ok(None);
    };
    run_on(&vfs, o, done).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> Settings {
        crate::options::settings(text).unwrap()
    }

    #[test]
    fn a_setting_reaches_only_the_bots_of_its_side() {
        let mut r = CVarRegistry::new_with_defaults();
        for name in ["test_x", "test_x_t", "test_x_ct"] {
            r.register(name, "-1", cs_cvar::CVarFlags::SERVER, "");
        }
        let (a, b) = (list("test_x=1"), list("test_x=2"));
        let t_first = side_cvars(&r, &a, &b, true).unwrap();
        assert_eq!(t_first, list("test_x_t=1,test_x_ct=2"));
        let ct_first = side_cvars(&r, &a, &b, false).unwrap();
        assert_eq!(ct_first, list("test_x_t=2,test_x_ct=1"));
        // One side keeps the general value.
        let one = side_cvars(&r, &a, &list(""), false).unwrap();
        assert_eq!(one, list("test_x_ct=1"));
        // The same for both is the general one.
        assert_eq!(side_cvars(&r, &a, &a, true).unwrap(), a);
    }

    #[test]
    fn what_cannot_differ_is_refused() {
        let r = CVarRegistry::new_with_defaults();
        let e = side_cvars(&r, &list("bot_walk=1"), &list("bot_walk=0"), true).unwrap_err();
        assert!(e.contains("bot_walk_t"), "{e}");
        let e = side_cvars(&r, &list("bot_wings=1"), &list("bot_wings=1"), true).unwrap_err();
        assert!(e.contains("bot_wings"), "{e}");
    }

    #[test]
    fn halves_are_equally_long_and_have_other_numbers() {
        let mut o = Options::default();
        assert_eq!(plan(&o), (15, 4));
        o.rounds = 10;
        assert_eq!(plan(&o), (5, 2));
        o.rounds = 31;
        assert_eq!(plan(&o), (8, 4));
        let seeds: std::collections::BTreeSet<u32> = ["a", "b"]
            .iter()
            .flat_map(|m| (0..4).map(|h| seed_of(&o, m, h)).collect::<Vec<_>>())
            .collect();
        assert_eq!(seeds.len(), 8);
    }
}
