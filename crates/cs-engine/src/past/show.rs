//! Showing the past: which moment, in what pose, and what a client's own data say meanwhile.

use cs_proto48::bitbuf::MsgWriter;
use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};
use cs_proto48::messages::{ENTITY_NORMAL, SND_FL_PITCH, SoundMsg, svc, write_svc_sound};
use glam::Vec3;

use super::{Eye, Noise, Past, Posed, Shown, What};
use crate::edict::EdictId;
use crate::events::EventInfo;
use crate::frame::MAX_PACKET_ENTITIES;
use crate::game::{GameDll, entity_state_from_vars};
use crate::server::Server;
use crate::world::consts::{EF_NODRAW, EF_NOINTERP, MOVETYPE_NOCLIP, MOVETYPE_NONE};
use crate::world::find_touched_leafs;

/// `OBS_ROAMING` and `OBS_IN_EYE` in `iuser1`: a spectator flying about, and one looking through
/// the eyes of the player whose number is in `iuser2`.
pub(super) const OBS_ROAMING: i32 = 3;
const OBS_IN_EYE: i32 = 4;
/// What moves farther than this between two moments was put there and did not go there.
const JUMP: f32 = 128.0;
/// The client moves an animation on from its `animtime`, but not before that time comes by its
/// own clock, which is a little behind.
const POSE_AHEAD: f64 = 0.1;
/// So many moments are looked through for the next place of a player.
const MAX_GAP: usize = 10;
/// `kRenderTransTexture`: with `renderamt` 0 nothing of the model is drawn.
const RENDER_TEXTURE: u8 = 2;
/// Pitch of a sound of the past on the way back, in percent of what it was.
const BACK_PITCH: u32 = 60;
/// Most noises one frame of the playback may give a client.
const MAX_NOISES: usize = 24;

/// The two buttons that end a [`watch_past`](crate::EngineApi::watch_past): attack and jump.
const IN_ATTACK_OR_JUMP: u16 = 1 | 2;

/// The short way from angle `a` to `b`, `f` of it.
fn turn(a: Vec3, b: Vec3, f: f32) -> Vec3 {
    a + (b - a).map(|d| (d + 180.0).rem_euclid(360.0) - 180.0) * f
}

fn between(a: Vec3, b: Vec3, f: f32) -> Vec3 {
    match a.distance_squared(b) < JUMP * JUMP {
        true => a.lerp(b, f),
        false if f < 0.5 => a,
        false => b,
    }
}

impl Past {
    /// The moments around `time` and how far it is from the first to the second.
    fn around(&self, time: f64) -> Option<(&super::Moment, &super::Moment, f32)> {
        let next = self.moments.partition_point(|m| m.time <= time);
        let a = self.moments.get(next.saturating_sub(1))?;
        let b = self.moments.get(next).unwrap_or(a);
        let span = b.time - a.time;
        let f = if span > 0.0 {
            (time - a.time) / span
        } else {
            0.0
        };
        Some((a, b, f.clamp(0.0, 1.0) as f32))
    }

    /// The same for what moves at times of its own: `of` finds it in a moment, with the time it
    /// came to its place. Between two such times it was on its way.
    fn on_its_way<'a, T: Copy>(
        &'a self,
        time: f64,
        of: impl Fn(&'a super::Moment) -> Option<(f64, T)>,
    ) -> Option<(T, T, f32)> {
        let next = self.moments.partition_point(|m| m.time <= time);
        let mut before = None;
        for (moved, now) in self
            .moments
            .iter()
            .skip(next.saturating_sub(2))
            .take(MAX_GAP)
            .filter_map(of)
        {
            if moved > time {
                let (then, old) = before.unwrap_or((time, now));
                return Some((old, now, ((time - then) / (moved - then)) as f32));
            }
            before = Some((moved, now));
        }
        before.map(|(_, last)| (last, last, 0.0))
    }

    /// What the player of `slot` saw at `time`.
    pub(super) fn eye_at(&self, slot: u8, time: f64) -> Option<Eye> {
        let of = |m: &super::Moment| m.eyes.get(usize::from(slot)).copied().flatten();
        let (a, b, f) = self.on_its_way(time, of)?;
        let nearest = if f < 0.5 { a } else { b };
        if a.whose != b.whose {
            return Some(nearest);
        }
        Some(Eye {
            origin: between(a.origin, b.origin, f),
            view_ofs: a.view_ofs.lerp(b.view_ofs, f),
            angles: turn(a.angles, b.angles, f),
            punch: a.punch.lerp(b.punch, f),
            velocity: a.velocity.lerp(b.velocity, f),
            ..nearest
        })
    }

    /// The noises of the past between two times, the later ones first when `back`.
    fn noises_between(&self, after: f64, until: f64, back: bool) -> Vec<Noise> {
        let from = self.noises.partition_point(|n| n.time <= after);
        let to = self.noises.partition_point(|n| n.time <= until);
        let mut found: Vec<Noise> = self.noises.range(from..to.max(from)).cloned().collect();
        if back {
            found.reverse();
        }
        found
    }
}

impl super::Moment {
    fn find(&self, id: EdictId) -> Option<(f64, &super::Seen)> {
        let at = self.seen.binary_search_by_key(&id.index, |s| s.id.index);
        let seen = self.seen[at.ok()?].as_ref();
        (seen.id == id).then_some((seen.moved?, seen))
    }
}

impl Eye {
    fn view(&self) -> Vec3 {
        self.origin + self.view_ofs
    }

    /// The angles of the picture; the dead see the world lying on its side.
    fn picture_angles(&self) -> Vec3 {
        let roll = if self.health <= 0.0 { 80.0 } else { 0.0 };
        self.angles + self.punch + Vec3::new(0.0, 0.0, roll)
    }
}

impl<G: GameDll> Server<G> {
    /// One frame of the way back: the game stands still, the clocks of the clients go on.
    pub(crate) fn step_back(&mut self) {
        let seconds = self.frametime;
        self.outbox.past.shift += seconds;
        if self
            .outbox
            .past
            .back
            .as_ref()
            .is_some_and(|b| b.camera == 0)
        {
            self.begin_back();
        }
        let Some(back) = self.outbox.past.back.as_mut() else {
            return;
        };
        back.running += seconds;
        // Gently into it and out of it.
        let left = (back.at - back.to) / back.speed;
        let ease = (0.2 + back.running * 2.0).min(0.2 + left * 2.0).min(1.0);
        let was = back.at;
        back.at = (was - back.speed * ease * seconds).max(back.to);
        let (at, over) = (back.at, back.at <= back.to);
        let noises = self.outbox.past.noises_between(at, was, true);
        for slot in 0..self.cfg.max_clients {
            if let Some(shown) = self.shown_to(slot) {
                self.play_noises(slot, &shown, &noises);
            }
        }
        self.call_game_synced(|game, eng| game.show_moment(eng, at));
        if over {
            self.finish_back();
        }
        self.drain_outbox();
    }

    /// Puts every client behind a camera of its own.
    fn begin_back(&mut self) {
        let camera = self.free_number();
        let Some(back) = self.outbox.past.back.as_mut() else {
            return;
        };
        back.camera = camera;
        let free = back.free;
        self.call_game(|_, eng| {
            for slot in 0..eng.max_clients() {
                if free & (1 << slot) == 0 && eng.is_client_active(slot) {
                    eng.send_view(slot, camera);
                }
            }
        });
    }

    /// An entity number nothing has now or had in the moments kept.
    fn free_number(&self) -> u16 {
        let first = u16::from(self.cfg.max_clients) + 1;
        let last = self.edicts.capacity().saturating_sub(1) as u16;
        let mut used = vec![false; usize::from(last) + 1];
        for (id, _) in self.edicts.iter_live() {
            used[usize::from(id.index)] = true;
        }
        for seen in self.outbox.past.moments.iter().flat_map(|m| &m.seen) {
            used[usize::from(seen.id.index)] = true;
        }
        (first..=last)
            .find(|n| !used[usize::from(*n)])
            .unwrap_or(last)
    }

    /// The watching players' time goes on, and what is over ends. Runs once a frame.
    pub(crate) fn step_watches(&mut self) {
        for slot in 0..self.cfg.max_clients {
            let index = usize::from(slot);
            let ended = self.outbox.past.watches_ended & (1 << slot) != 0;
            if ended {
                self.outbox.past.watches_ended &= !(1 << slot);
                self.call_game(|game, eng| game.watch_view(eng, slot, None));
            }
            let Some(watch) = self
                .outbox
                .past
                .watches
                .get_mut(index)
                .and_then(Option::as_mut)
            else {
                continue;
            };
            let was = watch.at;
            watch.at += self.frametime * watch.speed;
            let (at, over) = (watch.at, watch.at >= watch.until);
            let alive = self
                .edicts
                .get(self.edicts.client(slot))
                .is_some_and(|e| e.vars.deadflag == 0 && e.vars.health > 0.0);
            if over || alive || self.clients[index].state != crate::ClientState::Active {
                self.call_game(|_, eng| eng.stop_watching(slot));
                continue;
            }
            let Some(shown) = self.shown_to(slot) else {
                continue;
            };
            let noises = self.outbox.past.noises_between(was, at, false);
            self.play_noises(slot, &shown, &noises);
            let now = (shown.eye.fov as u8, shown.eye.viewmodel);
            let watch = self.outbox.past.watches[index].as_mut();
            if let Some(watch) = watch.filter(|w| w.told != Some(now)) {
                watch.told = Some(now);
                self.call_game(|game, eng| game.watch_view(eng, slot, Some(&shown.eye)));
            }
        }
        self.drain_outbox();
    }

    /// A command of a watching player: a new press of attack or jump ends it.
    pub(crate) fn watch_buttons(&mut self, slot: u8, buttons: u16) {
        let watch = self.outbox.past.watches.get_mut(usize::from(slot));
        let Some(watch) = watch.and_then(Option::as_mut) else {
            return;
        };
        let pressed = buttons & !watch.held & IN_ATTACK_OR_JUMP;
        watch.held &= buttons;
        if pressed != 0 {
            self.call_game(|_, eng| eng.stop_watching(slot));
        }
    }

    /// What the client of `slot` is shown instead of the present; `None` for the present.
    pub(crate) fn shown_to(&self, slot: u8) -> Option<Shown> {
        let past = &self.outbox.past;
        let client = &self.clients[usize::from(slot)];
        if client.fake || client.state != crate::ClientState::Active {
            return None;
        }
        let own = u16::from(slot) + 1;
        if let Some(back) = &past.back {
            let free = back.free & (1 << slot) != 0;
            let eye = match past.eye_at(slot, back.at) {
                Some(eye) if !free => eye,
                _ => self.live_eye(slot)?,
            };
            return Some(Shown {
                at: back.at,
                speed: -back.speed,
                eye,
                camera: (!free && back.camera != 0).then_some(back.camera),
                own,
                stand_in: None,
                free,
            });
        }
        let watch = past.watches.get(usize::from(slot))?.as_ref()?;
        Some(Shown {
            at: watch.at,
            speed: watch.speed,
            eye: past.eye_at(watch.through, watch.at)?,
            camera: None,
            own,
            stand_in: watch.stand_in,
            free: false,
        })
    }

    fn live_eye(&self, slot: u8) -> Option<Eye> {
        let v = &self.edicts.get(self.edicts.client(slot))?.vars;
        Some(Eye {
            origin: v.origin,
            view_ofs: v.view_ofs,
            angles: v.v_angle,
            punch: Vec3::ZERO,
            velocity: Vec3::ZERO,
            flags: v.flags,
            health: 1.0,
            fov: v.fov,
            viewmodel: 0,
            weaponanim: 0,
            whose: slot,
        })
    }

    /// Makes `data`, the client data of the present, say what goes with `shown`.
    pub(crate) fn past_client_data(&self, shown: &Shown, data: &mut GoldSrcClientData) {
        // Nothing to shoot with: the client would play the shots of a gun it does not have.
        data.m_i_id = 0;
        data.m_fl_next_attack = 1.0;
        if shown.free {
            return;
        }
        let eye = &shown.eye;
        data.origin = eye.origin;
        data.view_ofs = eye.view_ofs;
        data.flags = eye.flags;
        data.health = eye.health;
        data.deadflag = 0;
        if shown.camera.is_some() {
            data.velocity = Vec3::ZERO;
            data.punchangle = Vec3::ZERO;
            data.viewmodel = 0;
            data.iuser1 = 0;
            data.iuser2 = 0;
        } else {
            data.velocity = eye.velocity;
            data.punchangle = eye.punch;
            data.viewmodel = i32::from(eye.viewmodel);
            data.weaponanim = eye.weaponanim;
            data.fov = eye.fov;
            data.iuser1 = OBS_IN_EYE;
            data.iuser2 = i32::from(eye.whose) + 1;
        }
    }

    /// The entities of `shown`, as [`visible_entities`](Self::visible_entities) gives those of
    /// the present.
    pub(crate) fn past_entities(&mut self, slot: u8, shown: &Shown) -> Vec<GoldSrcEntityState> {
        self.pose_past(shown.at, shown.speed);
        let max_clients = self.cfg.max_clients;
        let own = self.edicts.get(self.edicts.client(slot));
        let own = own.map(|e| entity_state_from_vars(shown.own, &e.vars, max_clients));
        let own = own.map(|mut state| {
            if !shown.free {
                state.effects |= EF_NODRAW;
                state.movetype = MOVETYPE_NONE;
            }
            state
        });
        let hidden = u16::from(shown.eye.whose) + 1;
        let row = self.map.viewer_pvs_row(shown.eye.view());
        let visible = |leaves: &Option<crate::world::EntLeaves>| match (leaves, self.map.bsp(), row)
        {
            (Some(leaves), Some(bsp), Some(row)) => leaves.visible(bsp, row),
            _ => true,
        };
        let mut out: Vec<GoldSrcEntityState> = own.into_iter().collect();
        let posed = self.outbox.past.posed.as_ref();
        for posed in posed.map_or(&[][..], |(_, _, list)| list) {
            let mut state = posed.state.clone();
            let number = state.number;
            if self.is_unseen(slot, number) || self.is_unseen(slot, state.aiment) {
                continue;
            }
            let is_own = number == shown.own && !shown.free;
            let skipped = match shown.stand_in {
                // The number is taken by the own body.
                Some(stand_in) => number == stand_in,
                None => is_own,
            };
            if skipped
                || number == shown.own && shown.free
                // Who looks through these eyes. In first person the client itself hides that
                // body, and turns the view with it.
                || number == hidden && shown.camera.is_some()
                || !visible(&posed.leaves)
            {
                continue;
            }
            if let Some(stand_in) = shown.stand_in {
                for field in [&mut state.number, &mut state.aiment, &mut state.owner] {
                    if *field == shown.own {
                        *field = stand_in;
                    }
                }
            }
            out.push(state);
        }
        out.sort_by_key(|s| s.number);
        out.truncate(MAX_PACKET_ENTITIES - 1);
        if let Some(number) = shown.camera {
            out.push(GoldSrcEntityState {
                number,
                entity_type: ENTITY_NORMAL,
                origin: shown.eye.view(),
                angles: shown.eye.picture_angles(),
                modelindex: self.camera_model(),
                movetype: MOVETYPE_NOCLIP,
                rendermode: RENDER_TEXTURE,
                renderamt: 0,
                ..Default::default()
            });
            out.sort_by_key(|s| s.number);
        }
        out
    }

    /// A model for the camera: any studio model will do, nobody sees it.
    fn camera_model(&self) -> u16 {
        let players = 1..=u16::from(self.cfg.max_clients);
        let model = |n| self.edicts.by_index(n).map(|(_, e)| e.vars.modelindex);
        let player = players.filter_map(model).find(|m| *m != 0);
        player
            .or_else(|| self.precache.model_index("models/player.mdl"))
            .unwrap_or(1)
    }

    /// Fills `Past::posed` with every entity of the past at `time`, once for all clients.
    fn pose_past(&mut self, time: f64, speed: f64) {
        let posed = &self.outbox.past.posed;
        if posed.as_ref().is_some_and(|p| p.0 == time && p.1 == speed) {
            return;
        }
        let clock = self.clock();
        // The client blends the places of players and hostages by the time of their animation. It
        // is told that they are here now, reads this in whole hundredths of a second, and gets
        // the place they had then.
        let told = ((clock * 100.0).trunc() + 0.5) / 100.0;
        let read = (f64::from(clock as f32) * 100.0).trunc() / 100.0;
        let moved_time = time - (clock - read) * speed;
        let past = &self.outbox.past;
        let mut out = Vec::new();
        if let Some((a, b, f)) = past.around(time) {
            let mut others = b.seen.iter().peekable();
            let mut add = |seen: &super::Seen, origin: Vec3, angles: Vec3| {
                let mut state = seen.state.clone();
                let moved = origin - state.origin;
                (state.origin, state.angles) = (origin, angles);
                state.effects &= !EF_NOINTERP;
                if seen.moved.is_some() {
                    self.pose(&mut state, moved_time, speed);
                    state.animtime = told as f32;
                } else if state.animtime != 0.0 {
                    let posed = self.pose(&mut state, time - speed * POSE_AHEAD, speed);
                    state.animtime = match posed {
                        true => clock - POSE_AHEAD,
                        false => f64::from(state.animtime) + clock - time,
                    } as f32;
                }
                let (min, max) = (seen.absmin + moved, seen.absmax + moved);
                let leaves = self.map.bsp().map(|bsp| find_touched_leafs(bsp, min, max));
                out.push(Posed { state, leaves });
            };
            for old in &a.seen {
                while let Some(new) = others.next_if(|e| e.id.index < old.id.index) {
                    if f >= 0.5 {
                        add(new, new.state.origin, new.state.angles);
                    }
                }
                match others.next_if(|e| e.id.index == old.id.index) {
                    Some(new) if new.id == old.id => {
                        let (old, new, f) = match old.moved {
                            Some(_) => past
                                .on_its_way(moved_time, |m| m.find(old.id))
                                .unwrap_or((old, new, f)),
                            None => (&**old, &**new, f),
                        };
                        let base = if f < 0.5 { old } else { new };
                        let origin = between(old.state.origin, new.state.origin, f);
                        add(base, origin, turn(old.state.angles, new.state.angles, f));
                    }
                    Some(new) if f >= 0.5 => add(new, new.state.origin, new.state.angles),
                    _ if f < 0.5 => add(old, old.state.origin, old.state.angles),
                    _ => {}
                }
            }
            for new in others.filter(|_| f >= 0.5) {
                add(new, new.state.origin, new.state.angles);
            }
        }
        self.outbox.past.posed = Some((time, speed, out));
    }

    /// Puts `state` into its pose of `time`, from where its animation runs at `speed`; `false`
    /// when that is not known.
    fn pose(&self, state: &mut GoldSrcEntityState, time: f64, speed: f64) -> bool {
        let model = self.precache.studio_model(state.modelindex);
        let sequence = model.and_then(|m| m.sequences.get(usize::from(state.sequence)));
        let Some(sequence) = sequence.filter(|_| state.animtime != 0.0) else {
            return false;
        };
        let elapsed = (time - f64::from(state.animtime)) as f32;
        let last = (sequence.numframes - 1).max(1) as f32;
        let mut frame = state.frame + elapsed * state.framerate * sequence.fps * 256.0 / last;
        if sequence.flags & 1 != 0 {
            frame = frame.rem_euclid(256.0);
        }
        state.frame = frame.clamp(0.0, 255.0);
        state.framerate *= speed as f32;
        true
    }

    /// Whether the client of `slot` is not told of the entity that has this number now.
    fn is_unseen(&self, slot: u8, number: u16) -> bool {
        let entity = self.edicts.by_index(number);
        entity.is_some_and(|(id, _)| self.outbox.unseen.by(id) & (1 << slot) != 0)
    }

    /// Gives the client of `slot` the noises it could hear from where it is shown to be.
    fn play_noises(&mut self, slot: u8, shown: &Shown, noises: &[Noise]) {
        let ear = shown.eye.view();
        let number = |n: i32| match shown.stand_in {
            Some(stand_in) if n == i32::from(shown.own) => i32::from(stand_in),
            _ => n,
        };
        let back = shown.speed < 0.0;
        let hears = |n: &&Noise| {
            n.from.is_none_or(|from| {
                let row = self.map.pas_row(from);
                row.is_none_or(|row| self.map.pas_row_contains(row, ear))
            })
        };
        let told = |n: &&Noise| {
            let entity = match &n.what {
                What::Sound(sound) => i32::from(sound.entity),
                What::Event { invoker, .. } => *invoker,
                What::Effect(_) => 0,
            };
            u16::try_from(entity).is_ok_and(|n| n == 0 || !self.is_unseen(slot, n))
        };
        let heard = noises.iter().filter(hears).filter(told);
        let heard: Vec<&Noise> = heard.take(MAX_NOISES).collect();
        let index = usize::from(slot);
        for noise in heard {
            let mut w = MsgWriter::new();
            match &noise.what {
                What::Effect(bytes) => {
                    w.write_u8(svc::TEMP_ENTITY);
                    w.write_bytes(bytes);
                }
                What::Sound(sound) => {
                    let mut sound = sound.clone();
                    sound.entity = number(i32::from(sound.entity)) as u16;
                    if back {
                        sound.pitch = lower(sound.pitch);
                        sound.flags |= SND_FL_PITCH as u16;
                    }
                    write_svc_sound(&mut w, &sound);
                }
                // A shot on the way back is only heard: its flash is in the picture, and its
                // bullet must not make a new hole.
                What::Event {
                    index: event,
                    invoker,
                    args,
                } if back => {
                    let name = self.precache.event_name(*event);
                    let sample = name.and_then(|name| self.game.sound_of_event(name));
                    let sound = sample.and_then(|s| self.precache.sound_index(s));
                    let (Some(sound_index), Ok(entity)) = (sound, u16::try_from(*invoker)) else {
                        continue;
                    };
                    write_svc_sound(
                        &mut w,
                        &SoundMsg {
                            flags: SND_FL_PITCH as u16,
                            volume: 255,
                            attenuation: 1.0,
                            channel: 1,
                            entity,
                            sound_index,
                            origin: noise.from.unwrap_or(args.origin),
                            pitch: lower(100),
                        },
                    );
                }
                What::Event {
                    index: event,
                    invoker,
                    args,
                } => {
                    let queue = &mut self.outbox.events[index];
                    if let Some(free) = queue.ei.iter_mut().find(|e| e.index == 0) {
                        *free = EventInfo {
                            index: *event,
                            packet_index: -1,
                            entity_index: number(*invoker),
                            args: *args,
                            fire_time: 0.0,
                        };
                    }
                    continue;
                }
            }
            self.outbox.push_unreliable(index, w.as_slice());
        }
    }
}

fn lower(pitch: u8) -> u8 {
    (u32::from(pitch) * BACK_PITCH / 100).max(1) as u8
}
