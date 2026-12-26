//! Plugins that are paused and go on: they hear of it.

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("on_pause", Permission::Timers, Load, |c| c.on_pause(true)),
    ("on_unpause", Permission::Timers, Load, |c| {
        c.on_pause(false)
    }),
];

#[derive(Default)]
pub(in crate::server_host) struct Pauses {
    /// The functions of plugins that hear of a pause (`true`) or its end.
    heard_by: Vec<(String, bool, i32)>,
    /// What is still to be told. A plugin is paused after it has heard of it.
    due: Vec<(String, bool)>,
}

impl Pauses {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.heard_by.retain(|(owner, ..)| owner != mod_id);
        self.due.retain(|(owner, _)| owner != mod_id);
    }

    fn hears(&self, mod_id: &str, pause: bool) -> bool {
        self.heard_by.iter().any(|h| h.0 == mod_id && h.1 == pause)
    }
}

/// Pauses a plugin: at once, or with the next frame when it wants to hear of it. False if it does
/// not run.
pub(in crate::server_host) fn pause(core: &mut ServerModHostCore, mod_id: &str) -> bool {
    let runs = |m: &HostedMod| m.status == ModStatus::Active;
    let going = |pauses: &Pauses| pauses.due.iter().any(|d| d.0 == mod_id && d.1);
    if !core.mods.get(mod_id).is_some_and(runs) || going(&core.classes.pauses) {
        return false;
    }
    if core.classes.pauses.hears(mod_id, true) {
        core.classes.pauses.due.push((mod_id.to_string(), true));
    } else {
        stop(core, mod_id);
    }
    true
}

fn stop(core: &mut ServerModHostCore, mod_id: &str) {
    if let Some(m) = core.mods.get_mut(mod_id)
        && m.status == ModStatus::Active
    {
        m.status = ModStatus::Paused;
        core.sync_hook_mask();
        core.screens.clear_mod(mod_id);
    }
}

/// Lets a paused plugin go on. False if it is not paused, or if it is the one that asks: nobody
/// takes back the pause that waits for it.
pub(in crate::server_host) fn unpause(core: &mut ServerModHostCore, mod_id: &str) -> bool {
    if core.acting.as_deref() == Some(mod_id) {
        return false;
    }
    let due = &mut core.classes.pauses.due;
    if let Some(at) = due.iter().position(|d| d.0 == mod_id && d.1) {
        due.remove(at);
        return true;
    }
    let Some(m) = core.mods.get_mut(mod_id) else {
        return false;
    };
    if m.status != ModStatus::Paused {
        return false;
    }
    m.status = ModStatus::Active;
    core.sync_hook_mask();
    if core.classes.pauses.hears(mod_id, false) {
        core.classes.pauses.due.push((mod_id.to_string(), false));
    }
    true
}

/// Tells the plugins, and pauses those that have heard it.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let lock = || core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let due = std::mem::take(&mut lock().classes.pauses.due);
    if due.is_empty() {
        return;
    }
    let mut plugins = classes::Plugins::new(core_arc, game, eng);
    for (mod_id, pause) in due {
        let heard_by = lock().classes.pauses.heard_by.clone();
        for (_, _, cb) in heard_by.iter().filter(|h| h.0 == mod_id && h.1 == pause) {
            plugins.call(&mod_id, *cb, false, &[]);
        }
        if pause {
            stop(&mut lock(), &mod_id);
        }
    }
}

impl Call<'_, '_> {
    fn on_pause(&mut self, pause: bool) -> Answer {
        const MOST: usize = 16;
        let cb = self.func(0)?;
        self.classes(|classes| {
            let all = &mut classes.pauses.heard_by;
            if all.iter().filter(|h| h.0 == self.mod_id).count() >= MOST {
                let why = format!("a plugin has at most {MOST} functions for its pauses");
                return Err(LiveError::value(why));
            }
            all.push((self.mod_id.to_string(), pause, cb));
            Ok(LiveValue::None)
        })
    }
}
