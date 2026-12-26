//! The last seconds of the game, kept in memory, and the two ways to use them:
//! [`EngineApi::go_back`] (everybody sees them run backwards, then the game goes on from there)
//! and [`EngineApi::watch_past`] (one player sees them again through the eyes of another one).
//!
//! Three lists hold them: *moments* (what every entity looked like and what every player saw,
//! about thirty a second, for the picture), *copies* (everything the engine and the game know,
//! two a second, to go on from) and *noises* (sounds, events and effects as they were sent).
//! Nothing is kept, and nothing is asked of a frame but one comparison, until somebody calls
//! [`EngineApi::keep_past`].
//!
//! The time of the game goes back with it, but a client's clock may not. What is sent therefore
//! carries [`EngineApi::clock`]: the time of the game plus everything that was taken back.

use std::any::Any;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use cs_proto48::bitbuf::MsgWriter;
use cs_proto48::delta::GoldSrcEntityState;
use cs_proto48::event::EventArgs;
use cs_proto48::info::InfoString;
use cs_proto48::messages::{SoundMsg, write_svc_setview, write_svc_updateuserinfo};
use glam::Vec3;

use crate::api_messages::MsgDest;
use crate::client::ClientState;
use crate::edict::{EdictId, EntVars};
use crate::game::EngineApi;
use crate::signon::public_userinfo;
use crate::world::EntLeaves;

mod record;
mod restore;
mod show;

/// Most seconds of the past a server keeps.
pub const MAX_PAST_SECONDS: f64 = 60.0;
/// Slowest and fastest playback, in seconds of the past per second.
const SPEEDS: std::ops::RangeInclusive<f64> = 0.1..=8.0;
/// Seconds between two moments.
const MOMENT_EVERY: f64 = 0.03;
/// Seconds between two copies.
const COPY_EVERY: f64 = 0.5;

/// So many entities outside of the past are remembered before those that are gone are dropped.
const MAX_OUTSIDE: usize = 4096;

/// An entity as it could be seen in one moment.
#[derive(Debug, PartialEq)]
struct Seen {
    id: EdictId,
    state: GoldSrcEntityState,
    absmin: Vec3,
    absmax: Vec3,
    /// When it came to this place, for what does not move in every frame: players move with
    /// their commands, hostages when they think. The client moves both by their `animtime`.
    moved: Option<f64>,
}

/// What a player saw in one moment, and what others need to look through the same eyes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub origin: Vec3,
    pub view_ofs: Vec3,
    pub angles: Vec3,
    pub punch: Vec3,
    pub velocity: Vec3,
    pub flags: u32,
    pub health: f32,
    pub fov: f32,
    pub viewmodel: u16,
    pub weaponanim: i32,
    /// Whose eyes these are: the slot of the player, or of the one a dead player followed.
    pub whose: u8,
}

struct Moment {
    time: f64,
    /// By entity number, the lowest first. An entity that did not change shares its `Seen` with
    /// the moment before.
    seen: Vec<Arc<Seen>>,
    /// By slot, with the time of the command that brought them there.
    eyes: Vec<Option<(f64, Eye)>>,
}

struct EdictCopy {
    id: EdictId,
    vars: Arc<EntVars>,
    private: Option<Box<dyn Any + Send>>,
    linked: bool,
}

/// Which client a slot held when a copy was made, and what the engine kept for it.
struct ClientCopy {
    userid: i32,
    playing: bool,
    view: Option<EdictId>,
    physinfo: InfoString,
}

struct Copy {
    time: f64,
    edicts: Vec<EdictCopy>,
    clients: Vec<ClientCopy>,
    light_styles: Vec<String>,
    game: Box<dyn Any + Send>,
}

/// Something sent that belongs to a moment and not to an entity.
#[derive(Debug, Clone)]
enum What {
    Sound(SoundMsg),
    Event {
        index: u16,
        invoker: i32,
        args: EventArgs,
    },
    /// The bytes of a `svc_temp_entity`.
    Effect(Vec<u8>),
}

#[derive(Debug, Clone)]
struct Noise {
    time: f64,
    what: What,
    /// Who hears it: those who can hear this place, or everybody.
    from: Option<Vec3>,
}

/// The whole game on its way back.
struct Back {
    /// Time of the copy the game goes on from.
    to: f64,
    /// The moment shown now.
    at: f64,
    speed: f64,
    /// Seconds since it began.
    running: f64,
    /// Entity number of the camera the clients look through; 0 until the first step.
    camera: u16,
    /// Slots that fly about freely meanwhile (bit `n` for slot `n`): they are no part of the past.
    free: u32,
}

/// One player looks at the past while the game goes on.
#[derive(Debug, Clone)]
struct Watch {
    /// Slot of the player whose eyes are used.
    through: u8,
    at: f64,
    until: f64,
    speed: f64,
    /// Number the watching player's own body is shown under: a client never draws another
    /// body under the number of its own player.
    stand_in: Option<u16>,
    /// Buttons held when it began or since; a new one ends it.
    held: u16,
    /// Field of view and weapon the game was last told ([`crate::GameDll::watch_view`]).
    told: Option<(u8, u16)>,
}

/// What one client is shown instead of the present, for one update.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    at: f64,
    /// Seconds of the past per second; negative on the way back.
    speed: f64,
    eye: Eye,
    /// The camera entity of a client that looks through one.
    camera: Option<u16>,
    /// The client's own body and the number it is shown under.
    own: u16,
    stand_in: Option<u16>,
    /// The client flies about freely: only the entities are of the past.
    free: bool,
}

/// An entity as it is shown to everybody in one frame of the playback.
struct Posed {
    state: GoldSrcEntityState,
    leaves: Option<EntLeaves>,
}

/// See the module. Lives in the `Outbox`, where both the server and [`EngineApi`] reach it.
#[derive(Default)]
pub(crate) struct Past {
    /// Seconds the clients' clocks are ahead of the time of the game.
    pub(crate) shift: f64,
    /// Seconds to keep; 0 for nothing.
    pub(crate) keep: f64,
    /// Nobody goes back before this time.
    wall: f64,
    next_moment: f64,
    next_copy: f64,
    /// Players whose gun flashed since the last moment (bit `n` for slot `n`).
    flashed: u32,
    moments: VecDeque<Moment>,
    copies: VecDeque<Copy>,
    noises: VecDeque<Noise>,
    back: Option<Back>,
    watches: Vec<Option<Watch>>,
    /// Slots whose watching ended and whose game was not told yet (bit `n` for slot `n`).
    watches_ended: u32,
    /// Entities that are no part of the past ([`EngineApi::keep_out_of_past`]).
    outside: HashSet<EdictId>,
    /// The entities of the last playback time asked for, with that time and speed.
    posed: Option<(f64, f64, Vec<Posed>)>,
}

impl Past {
    /// A new map: nothing of the old one can be gone back to, and the clocks start together.
    pub(crate) fn new_map(&mut self) {
        *self = Self {
            keep: self.keep,
            ..Self::default()
        };
    }

    /// Turns the times in `state`, as the game has them, into times of the clients' clock.
    pub(crate) fn to_wire(&self, state: &mut GoldSrcEntityState) {
        if self.shift != 0.0 {
            let times = [
                &mut state.animtime,
                &mut state.starttime,
                &mut state.impacttime,
            ];
            for time in times.into_iter().filter(|t| **t != 0.0) {
                *time = (f64::from(*time) + self.shift) as f32;
            }
        }
    }

    fn forget(&mut self) {
        self.moments.clear();
        self.copies.clear();
        self.noises.clear();
        self.next_moment = 0.0;
        self.next_copy = 0.0;
    }

    pub(crate) fn is_going_back(&self) -> bool {
        self.back.is_some()
    }

    /// Whether the client of `slot` is shown the past while the game goes on.
    pub(crate) fn is_watching(&self, slot: usize) -> bool {
        self.watches.get(slot).is_some_and(Option::is_some)
    }

    /// Whether the client of `slot` sees the past through the eyes of the player with the entity
    /// number `index`.
    pub(crate) fn is_watching_through(&self, slot: u8, index: u16) -> bool {
        let watch = self.watches.get(usize::from(slot));
        let watch = watch.and_then(Option::as_ref);
        watch.is_some_and(|w| u16::from(w.through) + 1 == index)
    }

    /// When the player of `slot`, who lives at `time`, began to live, as far as it is kept; 0 for
    /// the dead. The original client shows the eyes of the dead lying on their side.
    fn alive_since(&self, slot: u8, time: f64) -> f64 {
        let lives = |m: &&Moment| {
            let eye = m.eyes.get(usize::from(slot)).copied().flatten();
            eye.is_some_and(|(_, eye)| eye.whose == slot && eye.health > 0.0)
        };
        let so_far = self.moments.iter().rev().filter(|m| m.time <= time);
        so_far.take_while(lives).last().map_or(0.0, |m| m.time)
    }

    /// Whether the commands of `slot` run although the game stands still.
    pub(crate) fn flies_free(&self, slot: u8) -> bool {
        self.back
            .as_ref()
            .is_some_and(|b| b.free & (1 << slot) != 0)
    }

    /// The newest copy the game can go on from that is not newer than `time`.
    fn copy_before(&self, time: f64) -> Option<f64> {
        let usable = self.copies.iter().filter(|c| c.time >= self.wall);
        let times: Vec<f64> = usable.map(|c| c.time).collect();
        let before = times.iter().rev().find(|t| **t <= time);
        before.or(times.first()).copied()
    }

    fn note(&mut self, time: f64, from: Option<Vec3>, what: What) {
        if self.keep > 0.0 && self.back.is_none() {
            self.noises.push_back(Noise { time, what, from });
        }
    }

    pub(crate) fn note_sound(&mut self, time: f64, from: Option<Vec3>, msg: &SoundMsg) {
        if self.keep > 0.0 {
            self.note(time, from, What::Sound(msg.clone()));
        }
    }

    pub(crate) fn note_event(
        &mut self,
        time: f64,
        from: Option<Vec3>,
        index: u16,
        invoker: i32,
        args: EventArgs,
    ) {
        self.note(
            time,
            from,
            What::Event {
                index,
                invoker,
                args,
            },
        );
    }

    /// Notes a `svc_temp_entity` for more than one client. Texts and decals are left out: a text
    /// is no part of the world, and a decal is still there.
    pub(crate) fn note_effect(&mut self, time: f64, dest: MsgDest, bytes: &[u8]) {
        const LEFT_OUT: [u8; 8] = [13, 29, 104, 109, 112, 116, 117, 118];
        if self.keep == 0.0 || bytes.first().is_none_or(|kind| LEFT_OUT.contains(kind)) {
            return;
        }
        let from = match dest {
            MsgDest::Pvs(point) | MsgDest::Pas(point) => Some(point),
            MsgDest::All | MsgDest::Broadcast => None,
            _ => return,
        };
        self.note(time, from, What::Effect(bytes.to_vec()));
    }
}

impl EngineApi<'_> {
    /// The time as the clients know it: [`time`](Self::time) plus everything the game went back.
    /// It never goes back and it also runs while the game stands still for a
    /// [`go_back`](Self::go_back), so it is the clock for whatever is not part of the game.
    pub fn clock(&self) -> f64 {
        self.time + self.outbox.past.shift
    }

    /// The same for a time the client is sent.
    pub(crate) fn wire_time(&self) -> f64 {
        self.sv_time + self.outbox.past.shift
    }

    /// Keeps the last `seconds` of the game from now on (at most [`MAX_PAST_SECONDS`]); 0 stops
    /// that and frees the memory.
    pub fn keep_past(&mut self, seconds: f64) {
        let past = &mut self.outbox.past;
        past.keep = seconds.clamp(0.0, MAX_PAST_SECONDS);
        if past.keep == 0.0 && past.back.is_none() {
            past.forget();
        }
    }

    /// How many seconds the game could go back now.
    pub fn past_kept(&self) -> f64 {
        let past = &self.outbox.past;
        let first = past.copies.iter().find(|c| c.time >= past.wall);
        first.map_or(0.0, |c| (self.sv_time - c.time).max(0.0))
    }

    /// From now on nobody can go back to before this moment: a new round began, or something
    /// went away that must not come back.
    pub fn close_past(&mut self) {
        let past = &mut self.outbox.past;
        past.wall = self.sv_time;
        past.next_copy = 0.0;
    }

    /// Entity `id` is not part of the past: when the game goes back it stays what and where it is
    /// then, and it does not come back once it is gone. For what a plugin made and looks after.
    pub fn keep_out_of_past(&mut self, id: EdictId) {
        let past = &mut self.outbox.past;
        if past.outside.len() >= MAX_OUTSIDE {
            let edicts = &*self.edicts;
            past.outside.retain(|id| edicts.get(*id).is_some());
        }
        past.outside.insert(id);
    }

    /// Entity `id` is part of the past after all, like those the game made.
    pub fn take_into_past(&mut self, id: EdictId) {
        self.outbox.past.outside.remove(&id);
    }

    /// Whether `id` was there in the kept past, so that it can be there again.
    pub fn may_come_back(&self, id: EdictId) -> bool {
        let past = &self.outbox.past;
        let had = |copy: &Copy| {
            let at = copy.edicts.binary_search_by_key(&id.index, |e| e.id.index);
            at.is_ok_and(|at| copy.edicts[at].id == id)
        };
        !past.outside.contains(&id) && past.copies.iter().any(|c| c.time >= past.wall && had(c))
    }

    /// Sends the whole game back by about `seconds` (the copies are half a second apart). Every
    /// client sees the time run backwards, `speed` seconds in each, through its own eyes; then
    /// the game goes on from there. The answer is the number of seconds it goes back; `None`
    /// when nothing is kept, the game is already on its way, or nobody asked to keep the past.
    pub fn go_back(&mut self, seconds: f64, speed: f64) -> Option<f64> {
        let now = self.sv_time;
        let past = &self.outbox.past;
        if past.back.is_some() || !seconds.is_finite() || !speed.is_finite() || seconds <= 0.0 {
            return None;
        }
        let to = past.copy_before(now - seconds)?;
        if to >= now {
            return None;
        }
        // A player who flies about as a spectator, now as well as then, goes on flying.
        let copy = past.copies.iter().find(|c| c.time == to)?;
        let roams = |v: &EntVars| v.iuser1 == show::OBS_ROAMING;
        let free = (0..self.clients.len() as u8).filter(|slot| {
            let id = self.edicts.client(*slot);
            let then = copy.edicts.iter().find(|e| e.id == id);
            self.edicts.get(id).is_some_and(|e| roams(&e.vars))
                && then.is_some_and(|e| e.vars.iuser1 != 0)
        });
        let free = free.fold(0, |all, slot| all | 1 << slot);
        for slot in 0..self.clients.len() as u8 {
            self.stop_watching(slot);
        }
        self.outbox.past.back = Some(Back {
            to,
            at: now,
            speed: speed.clamp(*SPEEDS.start(), *SPEEDS.end()),
            running: 0.0,
            camera: 0,
            free,
        });
        Some(now - to)
    }

    /// Whether the game is on its way back, and how many of its seconds are left.
    pub fn going_back(&self) -> Option<f64> {
        let back = self.outbox.past.back.as_ref()?;
        Some((back.at - back.to).max(0.0))
    }

    /// The game goes on from about the moment that is shown now.
    pub fn stop_going_back(&mut self) {
        let past = &self.outbox.past;
        let to = past.back.as_ref().and_then(|b| past.copy_before(b.at));
        if let (Some(to), Some(back)) = (to, self.outbox.past.back.as_mut()) {
            back.to = back.to.max(to.min(back.at));
        }
    }

    /// Shows the client of `slot`, who should be dead or a spectator, the past through the eyes
    /// of the player in slot `through`: `length` seconds that began `ago` seconds before now, at
    /// `speed`, but nothing from before the last spawn of `through`. Not through the eyes of one
    /// that is [hidden](Self::set_sees) from the client.
    /// The game goes on for everybody else. A new press of attack or jump ends it, and
    /// so do [`stop_watching`](Self::stop_watching), a respawn and [`go_back`](Self::go_back).
    pub fn watch_past(&mut self, slot: u8, through: u8, ago: f64, length: f64, speed: f64) -> bool {
        let index = usize::from(slot);
        let given = [ago, length, speed].iter().all(|n| n.is_finite());
        let shows = |c: &crate::game::ClientView| c.state == ClientState::Active && !c.fake;
        let past = &self.outbox.past;
        if !given
            || length <= 0.0
            || past.back.is_some()
            || !self.clients.get(index).is_some_and(shows)
            || !self.sees(slot, self.edicts.client(through))
        {
            return false;
        }
        let Some(first) = past.moments.front().map(|m| m.time.max(past.wall)) else {
            return false;
        };
        let at = (self.sv_time - ago).max(first);
        let until = at + length;
        let at = past.alive_since(through, until.min(self.sv_time)).max(at);
        if past.eye_at(through, at).is_none() {
            return false;
        }
        self.stop_watching(slot);
        let stand_in = self.pick_stand_in(slot, through, at, until);
        if let Some(number) = stand_in {
            self.dress_stand_in(slot, number);
        }
        let held = self
            .edicts
            .get(self.edicts.client(slot))
            .map_or(0, |e| e.vars.button as u16)
            | self.outbox.hands.held(slot);
        let watches = &mut self.outbox.past.watches;
        if watches.len() <= index {
            watches.resize(index + 1, None);
        }
        watches[index] = Some(Watch {
            through,
            at,
            until,
            speed: speed.clamp(*SPEEDS.start(), *SPEEDS.end()),
            stand_in,
            held,
            told: None,
        });
        true
    }

    /// Whether the client of `slot` is shown the past ([`watch_past`](Self::watch_past)), and how
    /// many of its seconds are left.
    pub fn watching_past(&self, slot: u8) -> Option<f64> {
        let watch = self.outbox.past.watches.get(usize::from(slot))?.as_ref()?;
        Some((watch.until - watch.at).max(0.0))
    }

    /// The client of `slot` sees the present again.
    pub fn stop_watching(&mut self, slot: u8) {
        let watch = self.outbox.past.watches.get_mut(usize::from(slot));
        let Some(watch) = watch.and_then(Option::take) else {
            return;
        };
        if let Some(number) = watch.stand_in {
            self.send_userinfo(slot, number, None);
        }
        self.outbox.past.watches_ended |= 1 << slot;
    }

    /// Finds a player number the client of `slot` will not miss: a free one, or else the player
    /// who is farthest away in the middle of what is shown.
    fn pick_stand_in(&self, slot: u8, through: u8, at: f64, until: f64) -> Option<u16> {
        let others = (0..self.clients.len() as u8).filter(|s| *s != slot && *s != through);
        let past = &self.outbox.past;
        let middle = (at + until) * 0.5;
        let here = past.eye_at(through, middle).map(|e| e.origin)?;
        let moment = past.moments.iter().rev().find(|m| m.time <= middle)?;
        let distance = |s: u8| {
            let number = u16::from(s) + 1;
            let seen = moment.seen.iter().find(|e| e.state.number == number);
            match seen {
                _ if !self.clients[usize::from(s)].in_use => f32::INFINITY,
                None => f32::MAX,
                Some(e) => e.state.origin.distance(here),
            }
        };
        others
            .max_by(|a, b| distance(*a).total_cmp(&distance(*b)))
            .map(|s| u16::from(s) + 1)
    }

    /// Tells the client of `slot` that the player `number` looks like the client's own one.
    fn dress_stand_in(&mut self, slot: u8, number: u16) {
        let own = self.clients[usize::from(slot)].userinfo.clone();
        let model = own.get("model").unwrap_or_default().to_string();
        self.send_userinfo(slot, number, Some(&model));
    }

    /// The userinfo of the player `number` for one client, with another `model` when given.
    fn send_userinfo(&mut self, slot: u8, number: u16, model: Option<&str>) {
        let index = number - 1;
        let Some(client) = self.clients.get(usize::from(index)) else {
            return;
        };
        let mut info = client.userinfo.clone();
        if let Some(model) = model {
            info.set("model", model);
        }
        let text = match client.in_use || model.is_some() {
            true => public_userinfo(&info),
            false => String::new(),
        };
        let mut w = MsgWriter::new();
        write_svc_updateuserinfo(&mut w, index as u8, client.userid, &text, &[0; 16]);
        self.send(MsgDest::One(slot), w.as_slice());
    }

    /// `svc_setview` for a client's screen only; what the game set as its view stays noted.
    fn send_view(&mut self, slot: u8, number: u16) {
        let mut w = MsgWriter::new();
        write_svc_setview(&mut w, number);
        self.send(MsgDest::One(slot), w.as_slice());
    }
}
