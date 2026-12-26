//! The plugins of the server, in every language.

use super::*;

pub(super) const FUNCTIONS: &[Function] =
    &[("plugins", Permission::Entities, Live, |c| c.plugins())];

/// What anybody may ask.
pub(super) fn is_read(name: &str) -> bool {
    name == "plugins"
}

fn of_status(status: &ModStatus) -> &'static str {
    match status {
        ModStatus::Active => "running",
        ModStatus::Paused => "paused",
        ModStatus::Faulted(_) => "error",
        ModStatus::Unloaded => "stopped",
    }
}

fn of_amxx(status: &cs_amxx::PluginStatus) -> &'static str {
    use cs_amxx::PluginStatus;
    match status {
        PluginStatus::Running => "running",
        PluginStatus::Paused => "paused",
        PluginStatus::Stopped => "stopped",
        PluginStatus::BadLoad(_) | PluginStatus::Failed(_) => "error",
    }
}

impl Call<'_, '_> {
    /// `plugins(at)`: `[id, title, version, language, status, [cvars]]` of every plugin in the
    /// order they were loaded, those of AMX Mod X last; with `at` of one alone, or nothing.
    fn plugins(&mut self) -> Answer {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = Vec::with_capacity(core.load_order.len());
        for (id, m) in core
            .load_order
            .iter()
            .filter_map(|id| core.mods.get_key_value(id))
        {
            let manifest = &m.package.manifest;
            // "Rust/WASM"
            let language = m.display_language.split('/').next().unwrap_or_default();
            let cvars = core.cvars_made.of(id).map(LiveValue::from);
            all.push(LiveValue::List(vec![
                id.as_str().into(),
                manifest.name.as_str().into(),
                manifest.version.as_str().into(),
                language.to_ascii_lowercase().into(),
                of_status(&m.status).into(),
                LiveValue::List(cvars.collect()),
            ]));
        }
        let amxx = core.amxx.clone();
        drop(core);
        if let Some(amxx) = amxx {
            let Ok(amxx) = amxx.try_lock() else {
                let why = "a function that an AMX Mod X plugin calls cannot read the plugins";
                return Err(LiveError::value(why.to_string()));
            };
            for p in amxx.plugin_resmon() {
                let cvars = amxx.state.cvars_of(p.index).map(LiveValue::from);
                all.push(LiveValue::List(vec![
                    p.name.into(),
                    p.title.into(),
                    p.version.into(),
                    "amxx".into(),
                    of_amxx(&p.status).into(),
                    LiveValue::List(cvars.collect()),
                ]));
            }
        }
        match self.arg(0) {
            LiveValue::None => Ok(LiveValue::List(all)),
            _ => {
                let at = usize::try_from(self.int(0)?).ok();
                let one = at.filter(|&at| at < all.len());
                Ok(one.map_or(LiveValue::None, |at| all.swap_remove(at)))
            }
        }
    }
}
