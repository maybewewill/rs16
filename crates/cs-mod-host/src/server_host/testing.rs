//! For tools that run tests. A test of a plugin runs between two frames of the server, not in a
//! callback, but what it asks for goes the same way with the same permissions.

use cs_mod_api::LiveValue;

use super::*;
use crate::live::LiveError;

/// A plugin that runs; it is locked while a callback of it runs.
pub type RunningMod = Arc<Mutex<Box<dyn ModInstance>>>;

/// The end of the name of a file with tests, which is no plugin of a server: `shop_test.py` has
/// the tests of `shop`.
pub const TEST_FILE: &str = "_test.py";

/// Whether the file has only tests.
pub(super) fn is_test_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str());
    name.is_some_and(|n| n.ends_with(TEST_FILE))
}

impl ServerModHost {
    /// Loads a file with tests as a plugin of its own that may do everything, and gives its id.
    /// For tools and tests.
    pub fn load_test_file(&mut self, path: &Path) -> Result<String, String> {
        let id = path.file_stem().and_then(|n| n.to_str()).unwrap_or("test");
        let source = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        self.start_package(typed::with_all_rights(id, &source))?;
        Ok(id.to_string())
    }

    /// The running plugin itself, for tools and tests.
    pub fn running(&self, mod_id: &str) -> Option<RunningMod> {
        self.core().mods.get(mod_id)?.instance.clone()
    }
}

impl<G: GameDll + 'static> ModdedGame<G> {
    /// Does `ops` and then the live call `name` as if a callback of `mod_id` had asked for them.
    /// For tools and tests.
    pub fn call_for(
        &mut self,
        eng: &mut EngineApi<'_>,
        mod_id: &str,
        ops: Vec<EngineOp>,
        name: &str,
        args: &[LiveValue],
    ) -> (Result<LiveValue, LiveError>, Refresh) {
        let core = self.host.core_arc();
        let done = HostLive::new(&core, mod_id, self.cs_state_mut(), eng).call(ops, name, args);
        self.flush_amxx_post_call(eng);
        done
    }

    /// Does everything that a callback of `mod_id` would leave behind: ops, timers, stored values,
    /// lines for the log, the hooks that it caused itself. Gives the whole game as it is afterwards. For tools and tests.
    pub fn settle(
        &mut self,
        eng: &mut EngineApi<'_>,
        mod_id: &str,
        mut outcome: ModCallOutcome,
    ) -> Refresh {
        let core = self.host.core_arc();
        let services = self.host.services();
        let mut game = self.cs_state_mut();
        let ops = std::mem::take(&mut outcome.ops);
        let mut all = finalize_outcome_core(&core, mod_id, eng.clock(), 0, 0, &outcome);
        all.push((mod_id.to_string(), ops, Chain::default()));
        apply_side_ops(&core, game.as_deref_mut(), eng, all);
        let mut now = take_snapshot(&core, game.as_deref(), eng, &services);
        run_late_hooks(&core, game.as_deref_mut(), eng, &mut now, mod_id);
        let now = take_snapshot(&core, game.as_deref(), eng, &services);
        self.flush_amxx_post_call(eng);
        Refresh {
            whole: Some(now),
            ..Refresh::default()
        }
    }
}
