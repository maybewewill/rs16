//! What plugins wait for: what a client has set a cvar to, and changes of cvars.

use cs_mod_api::Permission::{ClientCmd, Cvars};

use super::classes::{Plugins, player_value};
use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("cvar_on_change", Cvars, Load, |c| c.cvar_on_change()),
    ("cvar_off_change", Cvars, Live, |c| c.cvar_off_change()),
    ("player_query_cvar", ClientCmd, Live, |c| c.query_cvar()),
];

/// The most functions one plugin may leave waiting, of each kind.
const MAX_WAITING: usize = 256;
/// The numbers of our questions start here; AMX Mod X counts its own from 1.
const FIRST_REQUEST: i32 = 1 << 30;

struct Watch {
    mod_id: String,
    cb: i32,
    name: String,
    last: String,
}

struct Query {
    mod_id: String,
    cb: i32,
    slot: u8,
    request: i32,
    cvar: String,
}

#[derive(Default)]
pub(in crate::server_host) struct Asks {
    watches: Vec<Watch>,
    queries: Vec<Query>,
    /// Questions that are answered: the function, the player and the value.
    answered: Vec<(Query, String)>,
    asked: i32,
    /// The version of the cvars at the last look for changes.
    seen: u64,
}

impl Asks {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.watches.retain(|w| w.mod_id != mod_id);
        self.queries.retain(|q| q.mod_id != mod_id);
        self.answered.retain(|(q, _)| q.mod_id != mod_id);
    }

    /// Gives the functions that will not be called any more.
    pub fn client_left(&mut self, slot: u8) -> Vec<(String, i32)> {
        let gone = self.queries.extract_if(.., |q| q.slot == slot);
        let mut gone: Vec<_> = gone.map(|q| (q.mod_id, q.cb)).collect();
        let late = self.answered.extract_if(.., |(q, _)| q.slot == slot);
        gone.extend(late.map(|(q, _)| (q.mod_id, q.cb)));
        gone
    }

    /// A client's answer; delivered with the next frame.
    pub fn answer(&mut self, slot: u8, request: i32, value: &str) {
        let asked = |q: &Query| q.slot == slot && q.request == request;
        if let Some(at) = self.queries.iter().position(asked) {
            let query = self.queries.remove(at);
            self.answered.push((query, value.to_string()));
        }
    }
}

/// Calls the functions whose answer or change is there.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let calls: Vec<(String, i32, bool, Vec<LiveValue>)> = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let core = &mut *core;
        let asks = &mut core.classes.asks;
        let answered = std::mem::take(&mut asks.answered);
        let answered = answered.into_iter().map(|(q, value)| {
            let args = vec![
                player_value(q.slot),
                LiveValue::Text(q.cvar),
                LiveValue::Text(value),
            ];
            (q.mod_id, q.cb, true, args)
        });
        let mut calls: Vec<_> = answered.collect();
        // Nothing to read while no cvar has another value.
        let version = eng.cvars_version();
        let changed = std::mem::replace(&mut asks.seen, version) != version;
        let watches = asks.watches.iter_mut().filter(|_| changed);
        for watch in watches {
            // Who protects a cvar after the watch was made takes it out of sight.
            if !core.cvars_made.shows(eng, &watch.mod_id, &watch.name) {
                continue;
            }
            let now = eng.cvar_str(&watch.name).unwrap_or_default();
            if now != watch.last {
                let old = std::mem::replace(&mut watch.last, now.clone());
                let args = [watch.name.clone(), old, now].map(LiveValue::Text);
                calls.push((watch.mod_id.clone(), watch.cb, false, args.into()));
            }
        }
        calls
    };
    if calls.is_empty() {
        return;
    }
    let mut plugins = Plugins::new(core_arc, game, eng);
    for (mod_id, cb, last, args) in calls {
        plugins.call(&mod_id, cb, last, &args);
    }
}

impl Call<'_, '_> {
    /// `name, func`: `func(name, old, new)` whenever the value is another one.
    fn cvar_on_change(&mut self) -> Answer {
        const OF: &str = "cvar.on_change";
        let name = self.cvar_name(OF)?;
        self.cvar_there(OF, &name)?;
        let cb = self.func(1)?;
        let last = self.eng.cvar_str(&name).unwrap_or_default();
        self.classes(|classes| {
            let watches = &mut classes.asks.watches;
            if watches.iter().filter(|w| w.mod_id == self.mod_id).count() >= MAX_WAITING {
                return Err(LiveError::value(format!(
                    "{OF}: this plugin watches {MAX_WAITING} cvars already"
                )));
            }
            watches.push(Watch {
                mod_id: self.mod_id.to_string(),
                cb,
                name,
                last,
            });
            Ok(cb.into())
        })
    }

    /// `watch`: the number `cvar.on_change` gave. Whether there was such a one.
    fn cvar_off_change(&mut self) -> Answer {
        let cb = i32::try_from(self.int(0)?).map_err(|_| self.wrong(0, "a number"))?;
        Ok(self
            .classes(|classes| {
                let mine = |w: &Watch| w.cb == cb && w.mod_id == self.mod_id;
                let Some(at) = classes.asks.watches.iter().position(mine) else {
                    return false;
                };
                classes.asks.watches.remove(at);
                classes.unused(self.mod_id, cb);
                true
            })
            .into())
    }

    /// `player, name, func`: `func(player, name, value)` when the client has answered.
    fn query_cvar(&mut self) -> Answer {
        const OF: &str = "player.query_cvar";
        let id = self.entity(0)?.index;
        let slot = u8::try_from(i32::from(id) - 1)
            .ok()
            .filter(|s| *s < self.eng.max_clients())
            .filter(|s| self.eng.is_client_active(*s) && !self.eng.is_fake_client(*s))
            .ok_or_else(|| {
                LiveError::value(format!(
                    "{OF}: Player {id} is either not connected or a bot"
                ))
            })?;
        let cvar = self.text(1)?;
        if cvar.is_empty() || cvar.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(LiveError::value(format!(
                "{OF}: `{cvar}` cannot be the name of a cvar"
            )));
        }
        let cb = self.func(2)?;
        let request = self.classes(|classes| {
            let asks = &mut classes.asks;
            if asks
                .queries
                .iter()
                .filter(|q| q.mod_id == self.mod_id)
                .count()
                >= MAX_WAITING
            {
                return Err(LiveError::value(format!(
                    "{OF}: {MAX_WAITING} questions of this plugin are not answered yet"
                )));
            }
            asks.asked = asks.asked.wrapping_add(1) & (FIRST_REQUEST - 1);
            let request = FIRST_REQUEST | asks.asked;
            asks.queries.push(Query {
                mod_id: self.mod_id.to_string(),
                cb,
                slot,
                request,
                cvar: cvar.clone(),
            });
            Ok(request)
        })?;
        self.eng.query_client_cvar(slot, request, &cvar);
        Ok(cb.into())
    }
}
