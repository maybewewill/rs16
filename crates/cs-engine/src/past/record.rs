//! Keeping the past: moments, copies, and throwing away what is too old.

use std::sync::Arc;

use super::{COPY_EVERY, ClientCopy, Copy, EdictCopy, Eye, MOMENT_EVERY, Moment, Seen, show};
use crate::edict::EntVars;
use crate::game::{GameDll, entity_state_from_vars};
use crate::server::Server;
use crate::world::consts::{EF_MUZZLEFLASH, EF_NODRAW, FL_SPECTATOR, MOVETYPE_STEP};

impl<G: GameDll> Server<G> {
    /// The end of a frame's physics: keeps what is due. Without [`keep_past`] it is one
    /// comparison.
    ///
    /// [`keep_past`]: crate::EngineApi::keep_past
    pub(crate) fn record_past(&mut self) {
        if self.outbox.past.keep == 0.0 {
            return;
        }
        for slot in 0..self.cfg.max_clients {
            let flash = |e: &crate::Edict| e.vars.effects & EF_MUZZLEFLASH != 0;
            if self.edicts.get(self.edicts.client(slot)).is_some_and(flash) {
                self.outbox.past.flashed |= 1 << slot;
            }
        }
        let now = self.sv_time;
        if now >= self.outbox.past.next_copy {
            self.outbox.past.next_copy = now + COPY_EVERY;
            if let Some(copy) = self.copy_game() {
                self.outbox.past.copies.push_back(copy);
            }
        }
        if now >= self.outbox.past.next_moment {
            self.outbox.past.next_moment = now + MOMENT_EVERY;
            let moment = self.take_moment();
            let past = &mut self.outbox.past;
            past.moments.push_back(moment);
            let oldest = now - past.keep;
            while past.copies.front().is_some_and(|c| c.time < oldest) {
                past.copies.pop_front();
            }
            while past.moments.front().is_some_and(|m| m.time < oldest) {
                past.moments.pop_front();
            }
            while past.noises.front().is_some_and(|n| n.time < oldest) {
                past.noises.pop_front();
            }
            self.call_game_synced(|game, eng| game.keep_moment(eng, oldest));
        }
    }

    fn take_moment(&mut self) -> Moment {
        let max_clients = self.cfg.max_clients;
        let flashed = std::mem::take(&mut self.outbox.past.flashed);
        let last = self.outbox.past.moments.back();
        let mut before = last.map_or(&[][..], |m| &m.seen).iter().peekable();
        let mut seen = Vec::with_capacity(last.map_or(64, |m| m.seen.len() + 8));
        for (id, edict) in self.edicts.iter_live_from(1) {
            let v = &edict.vars;
            if v.modelindex == 0 || v.effects & EF_NODRAW != 0 || v.flags & FL_SPECTATOR != 0 {
                continue;
            }
            let mut state = entity_state_from_vars(id.index, v, max_clients);
            let mut moved = (v.movetype == MOVETYPE_STEP && v.animtime != 0.0)
                .then(|| f64::from(v.animtime).min(self.sv_time));
            if id.index <= u16::from(max_clients) {
                moved = Some(self.moved_at(id.index as u8 - 1));
                if flashed & (1 << (id.index - 1)) != 0 {
                    state.effects |= EF_MUZZLEFLASH;
                }
            }
            let new = Seen {
                id,
                state,
                absmin: v.absmin,
                absmax: v.absmax,
                moved,
            };
            while before.next_if(|old| old.id.index < id.index).is_some() {}
            seen.push(match before.next_if(|old| ***old == new) {
                Some(same) => Arc::clone(same),
                None => Arc::new(new),
            });
        }
        Moment {
            time: self.sv_time,
            seen,
            eyes: (0..max_clients).map(|slot| self.eye_of(slot)).collect(),
        }
    }

    /// Up to one moment ahead of the time.
    fn moved_at(&self, slot: u8) -> f64 {
        let moved = self.clients[usize::from(slot)].moved_at;
        moved.min(self.sv_time + MOMENT_EVERY)
    }

    /// What the player of `slot` sees now; `None` without one.
    fn eye_of(&self, slot: u8) -> Option<(f64, Eye)> {
        let playing = |s: u8| {
            self.clients
                .get(usize::from(s))
                .is_some_and(|c| c.put_in_server)
        };
        let vars = |s: u8| self.edicts.get(self.edicts.client(s)).map(|e| &e.vars);
        if !playing(slot) {
            return None;
        }
        let own: &EntVars = vars(slot)?;
        // One who follows somebody sees what that one sees.
        let followed = (own.iuser1 != 0 && own.iuser1 != show::OBS_ROAMING)
            .then(|| u8::try_from(own.iuser2 - 1).ok())
            .flatten()
            .filter(|s| playing(*s));
        let whose = followed.unwrap_or(slot);
        let v = vars(whose)?;
        let eye = Eye {
            origin: v.origin,
            view_ofs: v.view_ofs,
            angles: v.v_angle,
            punch: v.punchangle,
            velocity: v.velocity,
            flags: v.flags,
            health: v.health,
            fov: v.fov,
            viewmodel: v.viewmodel,
            weaponanim: v.weaponanim,
            whose,
        };
        Some((self.moved_at(whose), eye))
    }

    /// Everything there is now, to go on from later; `None` when the game cannot copy itself.
    fn copy_game(&mut self) -> Option<Copy> {
        let game = self.game.copy_state()?;
        let last = self.outbox.past.copies.back();
        let mut before = last.map_or(&[][..], |c| &c.edicts).iter().peekable();
        let mut edicts = Vec::with_capacity(last.map_or(256, |c| c.edicts.len() + 8));
        for (id, edict) in self.edicts.iter_live_from(0) {
            let private = match &edict.private {
                Some(private) => Some(self.game.copy_private(private.as_ref())?),
                None => None,
            };
            while before.next_if(|old| old.id.index < id.index).is_some() {}
            let vars = match before.next_if(|old| old.id == id && *old.vars == edict.vars) {
                Some(same) => Arc::clone(&same.vars),
                None => Arc::new(edict.vars.clone()),
            };
            edicts.push(EdictCopy {
                id,
                vars,
                private,
                linked: self.world.is_linked(id),
            });
        }
        let clients = self.clients.iter().zip(&self.views);
        Some(Copy {
            time: self.sv_time,
            edicts,
            clients: clients
                .map(|(client, view)| ClientCopy {
                    userid: client.userid,
                    playing: client.put_in_server,
                    view: view.view_entity,
                    physinfo: view.physinfo.clone(),
                })
                .collect(),
            light_styles: self.outbox.light_styles.clone(),
            game,
        })
    }
}
