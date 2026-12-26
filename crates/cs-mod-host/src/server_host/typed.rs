//! Python that who runs the server types: `py`, `py_file` and `py_clear`.
//!
//! These are no console commands. The console also runs what plugins, config files, aliases and
//! the commands of players send, and none of them may have this power. A line comes here only
//! through [`GameDll::operator_line`](cs_engine::GameDll::operator_line), which the engine calls
//! for the server's own keyboard and for rcon.
//!
//! The lines run in a plugin of their own with the name [`CONSOLE_ID`], so the limits, the
//! permissions and the live calls are those of every plugin.

use cs_mod_api::{
    ABI_VERSION, DEFAULT_FUEL_PER_FRAME, DEFAULT_MEMORY_BYTES, LiveValue, ModManifest, ModSide,
    Permission, Permissions,
};

use super::*;

/// The plugin in which typed lines run.
pub const CONSOLE_ID: &str = "console";

/// The folder of the files for `py_file`, among the configs of the server.
const FILES: &str = "py";
const MAX_FILE_BYTES: u64 = 256 * 1024;
/// The names every line has.
const FIRST_LINES: &str = "from cs16 import *\nimport json, math, random\n";

const HELP: &str = "\
py <line>        runs a line of Python inside the server and shows its value; names stay
                 py mod.players()
                 py p = mod.players()[0]
                 py p.set_gravity(0.2)
py_file <name>   runs configs/py/<name>.py
py_clear         ends everything the lines have started and forgets their names
";

/// Who may type Python on this server.
///
/// It is settled with the host, before the server starts, and nothing can change it later: it is
/// no cvar, and [`ServerModHost::with_python_lines`] takes the host by value, which nobody has any
/// more once the game runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PythonLines {
    #[default]
    Off,
    /// Only at the server itself.
    Here,
    /// Also with the rcon password, over the network or in the web panel.
    HereAndRcon,
}

impl ServerModHost {
    /// Lets who runs the server type Python. Off without this call.
    #[must_use]
    pub fn with_python_lines(self, who: PythonLines) -> Self {
        self.core().python_lines = who;
        self
    }

    /// Starts the plugin of the lines, or starts it anew.
    pub(super) fn start_console(&mut self) -> Result<(), String> {
        self.start_package(with_all_rights(CONSOLE_ID, FIRST_LINES))
    }

    /// The text of `configs/py/<name>.py`. Only names, no paths: an error shows a line of the file.
    fn python_file(&self, name: &str) -> Result<(String, String), String> {
        let name = name.trim();
        let name = name.strip_suffix(".py").unwrap_or(name);
        let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
        if name.is_empty() || name.len() > 64 || !name.bytes().all(plain) {
            return Err(format!(
                "py_file <name>: a file in configs/{FILES}, without its folder"
            ));
        }
        let file = format!("{name}.py");
        let path = self.core().config_folder(FILES).join(&file);
        let fault = |e: std::io::Error| format!("cannot read {}: {e}", path.display());
        if std::fs::metadata(&path).map_err(fault)?.len() > MAX_FILE_BYTES {
            return Err(format!("{file} has more than {MAX_FILE_BYTES} bytes"));
        }
        let text = std::fs::read_to_string(&path).map_err(fault)?;
        Ok((file, text))
    }
}

/// A plugin in Python that may do everything.
pub(super) fn with_all_rights(id: &str, source: &str) -> LoadedPackage {
    let mut permissions = Permissions::NONE;
    // `http` needs the names of the hosts, which only a manifest can give.
    for p in Permission::ALL_VARIANTS {
        if p != Permission::Http {
            permissions.insert(p);
        }
    }
    LoadedPackage {
        manifest: ModManifest {
            id: id.to_string(),
            name: id.to_string(),
            version: "1.0.0".to_string(),
            api_version: ABI_VERSION,
            side: ModSide::Server,
            entry_server: Some(format!("{id}.py")),
            entry_client: None,
            dependencies: Vec::new(),
            permissions,
            http_hosts: Vec::new(),
            assets: Vec::new(),
            custom_usermsgs: Vec::new(),
            fuel_per_frame: DEFAULT_FUEL_PER_FRAME,
            max_memory_bytes: DEFAULT_MEMORY_BYTES,
        },
        source_path: None,
        server_wasm: Some(source.as_bytes().to_vec()),
        client_wasm: None,
        client_bundle: None,
        assets: BTreeMap::new(),
    }
}

impl<G: GameDll + 'static> ModdedGame<G> {
    /// Runs a line if it is one of the three. `None`: it is for the console.
    pub(super) fn python_line(
        &mut self,
        eng: &mut EngineApi<'_>,
        line: &str,
        from: Operator,
    ) -> Option<String> {
        let line = line.trim();
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let word = word.to_ascii_lowercase();
        if !matches!(word.as_str(), "py" | "py_file" | "py_clear") {
            return None;
        }
        let who = self.host.core().python_lines;
        let reply = match (who, from) {
            (PythonLines::Off, _) => {
                Err("Python lines are off; the server has to be started with -pyconsole".into())
            }
            (PythonLines::Here, Operator::Rcon) => Err(
                "Python lines work only at the server itself; for rcon it has to be started with \
                 -pyconsole -pyconsole_rcon"
                    .into(),
            ),
            _ => self.run_python_line(eng, &word, rest.trim()),
        };
        let mut reply = reply.unwrap_or_else(|why| why);
        if !reply.is_empty() && !reply.ends_with('\n') {
            reply.push('\n');
        }
        Some(reply)
    }

    fn run_python_line(
        &mut self,
        eng: &mut EngineApi<'_>,
        word: &str,
        rest: &str,
    ) -> Result<String, String> {
        let (file, text) = match word {
            "py_clear" => return self.host.start_console().map(|()| "cleared".to_string()),
            "py_file" => self.host.python_file(rest)?,
            _ if rest.is_empty() => return Ok(HELP.to_string()),
            _ => (String::new(), rest.to_string()),
        };
        let status = |host: &ServerModHost| {
            let core = host.core();
            core.mods.get(CONSOLE_ID).map(|m| m.status.clone())
        };
        match status(&self.host) {
            Some(ModStatus::Active) => {}
            Some(ModStatus::Paused | ModStatus::Faulted(_)) => {
                return Err(
                    "the lines are stopped, look into the log; py_clear starts them \
                            anew"
                        .to_string(),
                );
            }
            None | Some(ModStatus::Unloaded) => self.host.start_console()?,
        }
        let core_arc = self.host.core_arc();
        let services = self.host.services();
        let game = self.cs_state_mut();
        let mut snapshot = take_snapshot(&core_arc, game.as_deref(), eng, &services);
        let trigger = InvocationTrigger::ConsoleCmd {
            slot: None,
            command: word.to_string(),
            args: Vec::new(),
            phase: HookPhase::Pre,
        };
        let mut understood = true;
        let outcome = run_callback(
            &core_arc,
            game,
            eng,
            &mut snapshot,
            CONSOLE_ID,
            trigger,
            &ActiveEvent::default(),
            |instance, ctx| {
                let done = instance.call_text(&file, &text, ctx);
                understood = done.is_some();
                Ok(done.unwrap_or_default())
            },
        );
        self.flush_amxx_post_call(eng);
        let Some(outcome) = outcome.filter(|_| understood) else {
            return Err("this server runs no Python".to_string());
        };
        if !outcome.hooks_registered.is_empty() {
            let mut core = self.host.core();
            core.register_hooks(CONSOLE_ID, &outcome.hooks_registered);
            core.sync_hook_mask();
        }
        Ok(match outcome.answer {
            LiveValue::Text(text) => text,
            _ => String::new(),
        })
    }
}
