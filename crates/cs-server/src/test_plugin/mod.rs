//! `cs-server --test-plugin FILE`: runs the tests of a plugin on a server of its own, without a
//! window, without the network and without the files of the game, and says what went wrong.
//!
//! Every function `test_*` of the plugin, or of the file `NAME_test.py` beside it, gets a fresh
//! server and an object `t` with which it lets players come and time go by. A test in Python can
//! test a plugin in any language.

mod room;
mod world;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use cs_assets::bsp::BspMap;
use cs_engine::ServerMap;
use cs_engine::precache::ModelLoader;
use cs_mod_host::{ServerModHost, TEST_FILE, load_package_csmod, load_package_dir};
use cs_mod_py::runtime::testing;
use cs_vfs::{Vfs, VfsConfig};

use world::{Play, World};

pub const HELP: &str = "\
cs-server --test-plugin FILE [--with PLUGIN] [--tests PLACE] [--test NAME] [--map NAME]
          [--gamedir DIR]
  FILE      a plugin: .py, .csmod, .amxx or a folder with mod.toml
  --with    another plugin that runs beside it because FILE needs it; may be given again.
            A file with tests names those it always needs: a line `# --with PLUGIN`, the
            place as seen from that file
  --tests   where the tests are: a file or a folder with files NAME_test.py; usually beside
            or in FILE, or functions of the plugin itself
  --test    only the tests with this in their name
  --map     a map of the game instead of the empty room
  --gamedir the folder of the game, for --map; its models are there then, too
The end code is 0 when every test passed, 1 when one failed, 2 when none could run.";

/// The map without `--map`.
const ROOM: &str = "test_room";
const BOTS: usize = 32;
/// Seconds of game time: until the bots walk, then those that are measured.
const FIRST: f64 = if cfg!(test) { 0.5 } else { 2.0 };
const MEASURED: f64 = if cfg!(test) { 0.5 } else { 10.0 };

#[derive(Debug, Default)]
struct Options {
    file: PathBuf,
    with: Vec<PathBuf>,
    tests: Option<PathBuf>,
    only: String,
    map: Option<String>,
    gamedir: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--test-plugin" => o.file = value()?.into(),
            "--with" => o.with.push(value()?.into()),
            "--tests" => o.tests = Some(value()?.into()),
            "--test" => o.only = value()?,
            "--map" => o.map = Some(value()?),
            "--gamedir" => o.gamedir = Some(value()?.into()),
            _ => return Err(format!("unknown option {arg}\n{HELP}")),
        }
    }
    Ok(o)
}

/// A folder that is gone when the run ends: what the plugin stores must not reach a real server.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Runner {
    options: Options,
    folder: Folder,
    game: Option<Vfs>,
}

/// Loads a plugin in any language; its id.
fn load(host: &mut ServerModHost, file: &Path) -> Result<String, String> {
    let read = || std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()));
    let end = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    if file.is_dir() && !file.join("mod.toml").is_file() {
        host.load_python_file(&file.join("main.py"))
    } else if file.is_dir() || end == "csmod" {
        let package = match file.is_dir() {
            true => load_package_dir(file),
            false => load_package_csmod(&read()?, Some(file.to_path_buf())),
        };
        let package = package.map_err(|e| e.to_string())?;
        let id = package.manifest.id.clone();
        host.load_package(package)?;
        Ok(id)
    } else if end == "amxx" {
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        host.load_amxx_plugin(name, &read()?)
            .map_err(|e| e.to_string())?;
        Ok(name.to_string())
    } else {
        host.load_python_file(file)
    }
}

/// Runs the program; the end code.
pub fn main(args: &[String]) -> u8 {
    let start = Instant::now();
    match run(args, &mut |line| println!("{line}")) {
        Ok((passed, 0)) => {
            println!("{passed} passed, {:.1} s", start.elapsed().as_secs_f64());
            0
        }
        Ok((passed, bad)) => {
            println!("{bad} FAILED, {passed} passed");
            1
        }
        Err(why) => {
            eprintln!("{why}");
            2
        }
    }
}

/// How many tests passed and how many did not. `say` gets the lines of the report.
fn run(args: &[String], say: &mut dyn FnMut(String)) -> Result<(usize, usize), String> {
    Runner::new(args)?.all(say)
}

impl Runner {
    fn new(args: &[String]) -> Result<Self, String> {
        let options = parse(args)?;
        for file in options.with.iter().chain([&options.file]) {
            if !file.exists() {
                return Err(format!("there is no {}", file.display()));
            }
        }
        let game = match (&options.map, &options.gamedir) {
            (None, None) => None,
            (_, dir) => Some(
                Vfs::discover(dir.as_deref(), VfsConfig::default())
                    .map_err(|e| format!("cannot find the files of the game for --map: {e}"))?,
            ),
        };
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let name = format!("plugin-test-{}-{run}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&folder.0);
        std::fs::create_dir_all(folder.0.join("configs")).map_err(|e| e.to_string())?;
        let mut runner = Self {
            options,
            folder,
            game,
        };
        for file in runner.test_files()? {
            runner.add_named(&file)?;
        }
        Ok(runner)
    }

    /// The plugins that a file with tests names in lines `# --with PLUGIN`.
    fn add_named(&mut self, tests: &Path) -> Result<(), String> {
        // One that cannot be read says so when it is loaded.
        let text = std::fs::read_to_string(tests).unwrap_or_default();
        let place = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        for name in text.lines().filter_map(|l| l.strip_prefix("# --with ")) {
            let file = tests.with_file_name(name.trim());
            if !file.exists() {
                let tests = tests.display();
                return Err(format!("there is no {}, named in {tests}", file.display()));
            }
            if !self.options.with.iter().any(|w| place(w) == place(&file)) {
                self.options.with.push(file);
            }
        }
        Ok(())
    }

    fn all(&self, say: &mut dyn FnMut(String)) -> Result<(usize, usize), String> {
        let files = self.test_files()?;
        let mut found = Vec::new();
        for file in std::iter::once(None).chain(files.iter().map(|f| Some(f.as_path()))) {
            let mut host = self.host()?;
            // Without a file of its own the tests are in the plugin.
            let id = self.load(&mut host, file)?;
            let names = host.running(&id).map(|p| testing::tests(&p));
            found.extend(names.unwrap_or_default().into_iter().map(|n| (file, n)));
        }
        found.retain(|(_, name)| name.contains(&self.options.only));
        if found.is_empty() {
            let file = self.options.file.display();
            return Err(format!(
                "{file} has no test: write `def test_something(t):` in it, or in a file \
                 NAME{TEST_FILE} beside it"
            ));
        }
        let (mut passed, mut bad) = (0, 0);
        let mut tell = |name: &str, result: Result<String, String>| match result {
            Ok(more) => {
                passed += 1;
                say(format!("ok      {name}{more}"));
            }
            Err(why) => {
                bad += 1;
                let why = why.replace('\n', "\n        ");
                say(format!("FAILED  {name}\n        {why}"));
            }
        };
        for (file, name) in &found {
            tell(name, self.one(*file, name).map(|()| String::new()));
        }
        tell("a server with 32 bots", self.with_bots());
        Ok((passed, bad))
    }

    /// The files with tests that belong to the plugin.
    fn test_files(&self) -> Result<Vec<PathBuf>, String> {
        let file = self.options.tests.as_ref().unwrap_or(&self.options.file);
        if file.to_string_lossy().ends_with(TEST_FILE) {
            return Ok(vec![file.clone()]);
        }
        if file.is_dir() {
            let entries = std::fs::read_dir(file).map_err(|e| e.to_string())?;
            let mut all: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            all.retain(|p| p.to_string_lossy().ends_with(TEST_FILE));
            all.sort();
            return Ok(all);
        }
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let beside = file.with_file_name(format!("{stem}{TEST_FILE}"));
        Ok(beside.is_file().then_some(beside).into_iter().collect())
    }

    /// A server with the plugins that the tested one needs.
    fn host(&self) -> Result<ServerModHost, String> {
        let mut host = ServerModHost::new();
        cs_mod_py::attach_python_runtime(&mut host);
        host.set_configs_dir(self.folder.0.join("configs"));
        // Each run of the server begins without files.
        let files = self.folder.0.join("files");
        let _ = std::fs::remove_dir_all(&files);
        host.set_files_dir(files);
        for file in &self.options.with {
            load(&mut host, file)?;
        }
        Ok(host)
    }

    /// Loads the plugin and then the file with tests; the id of what has the tests.
    fn load(&self, host: &mut ServerModHost, tests: Option<&Path>) -> Result<String, String> {
        let id = load(host, &self.options.file)?;
        match tests {
            Some(tests) => host.load_test_file(tests),
            None => Ok(id),
        }
    }

    fn world(&self, host: ServerModHost) -> Result<World, String> {
        let game = self.game.clone();
        let maps = move |name: &str| -> Result<ServerMap, String> {
            let Some(game) = &game else {
                return Ok(room::map(name));
            };
            let raw = game
                .read_bytes(&format!("maps/{name}.bsp"))
                .map_err(|e| format!("cannot read the map {name}: {e}"))?;
            let bsp = BspMap::load(game, name).map_err(|e| e.to_string())?;
            ServerMap::from_bsp(name, &raw, bsp.into())
                .ok_or_else(|| format!("{name} is no map of the game"))
        };
        let map = self.options.map.as_deref().unwrap_or(ROOM);
        let files = self.game.clone();
        let models =
            files.map(|f| -> ModelLoader { Arc::new(move |name| f.read_bytes(name).ok()) });
        World::new(host, map, Box::new(maps), models)
    }

    fn one(&self, file: Option<&Path>, test: &str) -> Result<(), String> {
        let mut host = self.host()?;
        let id = self.load(&mut host, file)?;
        let plugin = host.running(&id).ok_or("the plugin does not run")?;
        let world = RefCell::new(self.world(host)?);
        let play = Play {
            world: &world,
            mod_id: &id,
        };
        testing::run(&plugin, test, &play)
    }

    /// No error with a full server, also after a reload, and what the plugin costs.
    fn with_bots(&self) -> Result<String, String> {
        let measure = |host: ServerModHost, id: Option<&str>| -> Result<_, String> {
            let mut world = self.world(host)?;
            for _ in 0..BOTS {
                world.add_bot("").map_err(|e| e.to_string())?;
            }
            world.run(FIRST).map_err(|e| e.to_string())?;
            world.frames.clear();
            world.run(MEASURED).map_err(|e| e.to_string())?;
            let frames = std::mem::take(&mut world.frames);
            let average = frames.iter().sum::<f64>() / frames.len() as f64;
            let longest = frames.iter().copied().fold(0.0, f64::max);
            if let Some(id) = id {
                world.host().reload_mod(id)?;
                world.run(FIRST).map_err(|e| e.to_string())?;
            }
            match world.new_faults() {
                Some(why) => Err(why),
                None => Ok((average, longest)),
            }
        };
        let mut host = self.host()?;
        let id = self.load(&mut host, None)?;
        let reloads = host.running(&id).is_some();
        let (with, longest) = measure(host, reloads.then_some(&id))?;
        let (without, _) = measure(self.host()?, None)?;
        let slow = match cfg!(debug_assertions) {
            true => " (a server without --release is many times slower)",
            false => "",
        };
        Ok(format!(
            ": the plugin takes {:.3} ms of a frame, the longest frame was {longest:.1} ms{slow}",
            (with - without).max(0.0)
        ))
    }
}

#[cfg(test)]
mod tests;
