//! The end of the way back: everything is again what it was when the copy was made.

use std::collections::BTreeMap;

use cs_proto48::bitbuf::MsgWriter;
use cs_proto48::messages::write_svc_setangle;

use super::Copy;
use crate::api_messages::MsgDest;
use crate::game::GameDll;
use crate::server::Server;
use crate::world::consts::EF_NOINTERP;

impl<G: GameDll> Server<G> {
    /// The playback reached its copy: the game goes on from it.
    pub(super) fn finish_back(&mut self) {
        let past = &mut self.outbox.past;
        let Some(back) = past.back.take() else {
            return;
        };
        while past.copies.back().is_some_and(|c| c.time > back.to) {
            past.copies.pop_back();
        }
        let copy = past.copies.pop_back().filter(|c| c.time == back.to);
        past.posed = None;
        let Some(copy) = copy else {
            // The copy went away meanwhile; the game goes on from where it stands.
            self.show_present(back.free);
            return;
        };
        let seconds = self.sv_time - copy.time;
        // Slots that keep the present: another client sits there now, or it just joined, or it
        // flies about freely.
        let mut kept = back.free;
        for (slot, then) in copy.clients.iter().enumerate() {
            let now = &self.clients[slot];
            if now.userid != then.userid || now.put_in_server != then.playing || !then.playing {
                kept |= 1 << slot;
            }
        }
        self.sv_time = copy.time;
        self.outbox.past.shift += seconds;
        let restarted = |past: &mut super::Past| {
            past.moments.retain(|m| m.time <= copy.time);
            past.noises.retain(|n| n.time <= copy.time);
            past.next_moment = copy.time;
            past.next_copy = copy.time + super::COPY_EVERY;
            past.flashed = 0;
            // Closed on the way back.
            past.wall = past.wall.min(copy.time);
        };
        restarted(&mut self.outbox.past);
        self.restore_edicts(&copy, kept, seconds);
        for (slot, then) in copy.clients.iter().enumerate() {
            if kept & (1 << slot) == 0 {
                self.views[slot].view_entity =
                    then.view.filter(|id| self.edicts.get(*id).is_some());
                self.views[slot].physinfo = then.physinfo.clone();
            }
        }
        let styles = copy.light_styles.iter().enumerate();
        let changed: Vec<(u8, String)> = styles
            .filter(|(i, style)| self.outbox.light_styles[*i] != **style)
            .map(|(i, style)| (i as u8, style.clone()))
            .collect();
        self.call_game(|game, eng| {
            for (index, style) in &changed {
                eng.light_style(*index, style);
            }
            game.restore_state(eng, copy.game.as_ref(), seconds, kept);
        });
        self.show_present(back.free);
        // It is as good for the next time.
        self.outbox.past.copies.push_back(copy);
        if self.outbox.past.keep == 0.0 {
            self.outbox.past.forget();
        }
    }

    /// Every client looks through its own eyes again.
    fn show_present(&mut self, free: u32) {
        self.call_game(|_, eng| {
            for slot in 0..eng.max_clients() {
                if free & (1 << slot) != 0 || !eng.is_client_active(slot) {
                    continue;
                }
                let own = eng.client_edict(slot);
                let view = eng.view_entity(slot).unwrap_or(own);
                eng.send_view(slot, view.index);
                if let Some(v) = eng.ent_mut(own) {
                    v.effects |= EF_NOINTERP;
                    let mut w = MsgWriter::new();
                    write_svc_setangle(&mut w, v.v_angle);
                    eng.send(MsgDest::One(slot), w.as_slice());
                }
            }
        });
    }

    fn restore_edicts(&mut self, copy: &Copy, kept: u32, seconds: f64) {
        let now = self.sv_time;
        let max_clients = u16::from(self.cfg.max_clients);
        let outside = &self.outbox.past.outside;
        let is_kept =
            |index: u16| (1..=max_clients).contains(&index) && kept & (1 << (index - 1)) != 0;
        // What is only in the present goes, what is out of the past stays, and both are told
        // the new time.
        let mut then: BTreeMap<u16, &super::EdictCopy> = copy
            .edicts
            .iter()
            .filter(|e| !is_kept(e.id.index) && !outside.contains(&e.id))
            .map(|e| (e.id.index, e))
            .collect();
        let present: Vec<crate::EdictId> = self.edicts.iter_live().map(|(id, _)| id).collect();
        for id in present {
            if is_kept(id.index) || outside.contains(&id) && !then.contains_key(&id.index) {
                if let Some(edict) = self.edicts.get_mut(id) {
                    edict.vars.go_back(seconds);
                }
            } else if !then.contains_key(&id.index) && id.index > max_clients {
                self.world.forget(id.index);
                self.edicts.free(id, now);
            }
        }
        self.edicts.clock_went_back(now);
        let mut linked = Vec::new();
        for (index, old) in std::mem::take(&mut then) {
            let private = match &old.private {
                Some(private) => self.game.copy_private(private.as_ref()),
                None => None,
            };
            self.world.forget(index);
            self.edicts
                .put_back(old.id, old.vars.as_ref().clone(), private);
            if old.linked {
                linked.push(old.id);
            }
        }
        // Those that follow another one are linked after it.
        let follows = |id: &crate::EdictId| {
            let vars = self.edicts.get(*id).map(|e| &e.vars);
            vars.is_some_and(|v| v.aiment.is_some())
        };
        let (last, first): (Vec<_>, Vec<_>) = linked.into_iter().partition(follows);
        self.world.clear_touches();
        self.call_game(|_, eng| {
            for id in first.into_iter().chain(last) {
                eng.link_entity(id, false);
            }
        });
        self.world.clear_touches();
    }
}
