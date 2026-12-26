//! The game-facing message calls of [`EngineApi`]: raw sends to a destination, typed helpers
//! for user messages, prints, sounds, temp entities and light styles. Every call refuses
//! quietly on bad game-supplied data (a slot out of range or not in the required state, a stale
//! entity, non-finite numbers, oversized messages): the message is dropped, nothing panics.

use cs_proto48::bitbuf::MsgWriter;
use cs_proto48::messages::{
    SND_FL_ATTENUATION, SND_FL_PITCH, SND_FL_SENTENCE, SND_FL_SPAWNING, SND_FL_STOP, SND_FL_VOLUME,
    SoundMsg, svc, write_svc_centerprint, write_svc_lightstyle, write_svc_print, write_svc_sound,
    write_svc_stufftext, write_svc_usermsg,
};
use cs_proto48::msgcheck::MAX_USER_MSG_DATA;
use cs_proto48::netchan::MAX_MSGLEN;
use cs_proto48::tempent::TempEntity;
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

use crate::client::ClientState;
use crate::edict::EdictId;
use crate::game::EngineApi;
use crate::signon::{INIT_BUFFER_BUDGET, MAX_LIGHTSTYLES, default_light_styles};
use crate::unlag::userinfo_lw;
use crate::world::consts::FL_PROXY;

/// Bytes of text `client_print`, `print_all`, `center_print` and `stufftext` send at most.
pub const MAX_MESSAGE_TEXT: usize = 1024;
/// Bytes one `send` may carry: the netchan's `MAX_MSGLEN`, above which queued reliable data
/// goes out as a fragment stream; a longer message is dropped.
const MAX_SEND_BYTES: usize = MAX_MSGLEN;

/// Bytes that a word of the chat may have from its `#` on: the client looks it up as the name of a
/// translation (client.dll 0x10064340), and no name is nearly as long.
const MAX_CHAT_NAME: usize = 120;

/// The payload of a `SayText` or `TextMsg` whose text has a longer word than that: spaces divide
/// it. The text stands behind a number; what comes after it are parameters, which are not looked up.
fn divide_long_names(payload: &[u8]) -> Option<Vec<u8>> {
    let mut out = payload.to_vec();
    let mut name = 0;
    let mut divided = false;
    // Whether a space takes the place of the letter that the byte belongs to.
    let mut gap = false;
    for byte in out.iter_mut().skip(1).take_while(|b| **b != 0) {
        let inside_a_letter = *byte & 0xC0 == 0x80;
        gap &= inside_a_letter;
        if gap {
            *byte = b' ';
            continue;
        }
        if byte.is_ascii_whitespace() {
            name = 0;
        } else if name > 0 || *byte == b'#' {
            name += 1;
        }
        if name > MAX_CHAT_NAME && (!inside_a_letter || name > MAX_CHAT_NAME + 4) {
            *byte = b' ';
            name = 0;
            divided = true;
            gap = true;
        }
    }
    divided.then_some(out)
}

/// Bytes of a light style pattern the engine keeps. ReHLDS `PF_lightstyle_I`
/// (`rehlds/engine/pr_cmds.cpp`, read 2026-11-21) copies the pattern with `Q_strlcpy` into a
/// buffer of `MAX_LIGHTSTYLE_SIZE` (64, `rehlds/common/qlimits.h`) bytes, which holds the
/// terminating NUL, so at most 63 bytes of pattern remain.
pub const MAX_LIGHT_STYLE_BYTES: usize = 63;
/// Highest entity index the `svc_sound` entity field (11 bits) can carry.
const MAX_SOUND_ENTITY: u16 = (1 << 11) - 1;
/// Whether the `svc_sound` entity field (11 bits) can carry entity `index`.
fn sound_entity_fits(index: u16) -> bool {
    index <= MAX_SOUND_ENTITY
}

/// Highest sound channel (3 bits on the wire).
const MAX_SOUND_CHANNEL: u8 = 7;
/// `CHAN_NETWORKVOICE_BASE`, which `SV_BuildSoundMsg` makes of a channel above 7.
const CHAN_NETWORKVOICE_BASE: u8 = 4;
/// The `svc_sound` flag bits that fit the wire (9).
const SND_FIELD_MASK: u32 = 0x1FF;
/// `CHAN_STATIC`: a sound on this channel is broadcast, not limited to the PAS.
const CHAN_STATIC: u8 = 6;
/// Highest sound attenuation (hw.dll `0x101e6dfe`). The byte on the wire is `attenuation * 64`,
/// at most 255.
const MAX_ATTENUATION: f32 = 4.0;
/// Volume byte of a sound at full volume, the default on the wire.
const FULL_VOLUME: u8 = 255;

/// `(int)(volume * 255)` as `PF_sound_I` (swds.dll `0x101e41dc`) and `PM_SV_PlaySound`
/// (`0x10213609`) send it: a single precision product cut toward zero, so 0.3 is 76, not 77.
fn wire_volume(volume: f32) -> u8 {
    (volume * 255.0) as u8
}
/// Pitch of a sound that is not shifted, the default on the wire.
const NORMAL_PITCH: u8 = 100;

/// Who a message goes to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MsgDest {
    /// The reliable stream of one slot, whatever stage its sign-on is in.
    One(u8),
    /// The unreliable queue of one slot, which must be in the game (past `spawn`).
    OneUnreliable(u8),
    /// The reliable stream of every client in the game (past `spawn`) at the end of the frame
    /// (`MSG_ALL`, `sv.reliable_datagram`): what the game sends to single clients in the same
    /// frame comes first.
    All,
    /// The unreliable queue of every client in the game at the end of the frame (`MSG_BROADCAST`,
    /// `sv.datagram`): what went to single clients, sounds and effects of the same frame come
    /// first, whatever the order they were sent in.
    Broadcast,
    /// The unreliable queue of every `Active` client in the potentially visible set of the
    /// point, as `SV_Multicast` with `MSG_FL_PVS` (ReHLDS `sv_main.cpp`, read 2026-11-21): a
    /// client gets it when the leaf of its edict's `origin` (not the eye) is in the PVS of the
    /// leaf of the point. A non-finite point reaches no one; a point in solid or outside the world, a map without visibility
    /// data and a single-client server reach every `Active` client.
    Pvs(Vec3),
    /// The unreliable queue of every `Active` client in the potentially audible set of the
    /// point, as `SV_Multicast` with `MSG_FL_PAS` (ReHLDS `sv_main.cpp`, read 2026-11-21): a
    /// client hears it when the leaf of its edict's `origin` (not the eye) is in the PAS row of
    /// the leaf of the point. A non-finite point reaches no one; a point in solid or outside the world, and a map without PAS
    /// (no visibility data, a single-client server, a map over the PAS caps), reach every
    /// `Active` client. The PAS reaches beyond the PVS.
    Pas(Vec3),
    /// The init buffer: stored, and replayed to every client that enters the server (in its
    /// `spawn` stage, after the light styles). Only while the map is being activated (in
    /// `spawn_entity` and `server_activate`) and while it fits
    /// [`INIT_BUFFER_BUDGET`](crate::INIT_BUFFER_BUDGET); otherwise
    /// the same as `All`.
    Init,
}

/// Outcome returned by a [`UserMsgInterceptor`] before a user message is written to the wire.
#[derive(Debug, Clone)]
pub enum UserMsgIntercept {
    /// Deliver the message unchanged.
    Pass,
    /// Suppress delivery completely (e.g. AMXX `PLUGIN_HANDLED` or `set_msg_block`).
    Block,
    /// Deliver a replacement typed [`CsUserMsg`].
    ReplaceMsg(Box<CsUserMsg>),
    /// Deliver replacement raw wire payload bytes under the same user message name.
    ReplacePayload(Vec<u8>),
}

/// Engine-level user message hook installed by mod hosts (e.g. AMX Mod X `register_message` and
/// `register_event`) to observe, rewrite, or suppress outgoing user messages.
pub trait UserMsgInterceptor: Send {
    /// Called before [`EngineApi::send_usermsg`] serializes `msg` to `dest`.
    fn on_usermsg(
        &mut self,
        eng: &mut EngineApi<'_>,
        dest: MsgDest,
        msg: &CsUserMsg,
    ) -> UserMsgIntercept;

    /// Called before [`EngineApi::send_raw_usermsg`] serializes raw `payload` for `name` to `dest`.
    fn on_raw_usermsg(
        &mut self,
        _eng: &mut EngineApi<'_>,
        _dest: MsgDest,
        _name: &str,
        _payload: &[u8],
    ) -> UserMsgIntercept {
        UserMsgIntercept::Pass
    }

    /// The game gives an entity a model (`pfnSetModel`); `post` once it has it. `false` before
    /// that leaves the entity as it is.
    fn on_set_model(
        &mut self,
        _eng: &mut EngineApi<'_>,
        _ent: EdictId,
        _model: &str,
        _post: bool,
    ) -> bool {
        true
    }

    /// The game plays a sound (`pfnEmitSound`); `post` once it is sent. `false` before that
    /// keeps everybody from hearing it.
    fn on_emit_sound(&mut self, _eng: &mut EngineApi<'_>, _: &SoundCall<'_>, _post: bool) -> bool {
        true
    }
}

/// The arguments of `pfnEmitSound`.
#[derive(Debug, Clone, Copy)]
pub struct SoundCall<'a> {
    pub ent: EdictId,
    pub channel: i32,
    pub sample: &'a str,
    pub volume: f32,
    pub attenuation: f32,
    pub flags: i32,
    pub pitch: i32,
}

/// `client_t::lw` of a client view in use: the one `cl_lw` reader, [`crate::unlag::userinfo_lw`].
pub(crate) fn lw_of(view: &crate::game::ClientView) -> bool {
    view.in_use && crate::unlag::userinfo_lw(&view.userinfo)
}

/// `text` cut at its first NUL byte and then to [`MAX_MESSAGE_TEXT`] bytes on a character
/// boundary.
pub(crate) fn clip_text(text: &str) -> &str {
    let text = text.split('\0').next().unwrap_or_default();
    if text.len() <= MAX_MESSAGE_TEXT {
        return text;
    }
    let mut end = MAX_MESSAGE_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

impl EngineApi<'_> {
    /// Sends `bytes`, complete `svc_*` messages the game wrote, to `dest`. The engine does not
    /// look inside them. Nothing is sent for empty `bytes`, for more than `MAX_MSGLEN` bytes
    /// at once, or for a destination with no one in it (a slot out of range, free or not in
    /// the stage the destination needs). A target whose buffer for this call already holds more
    /// than [`MAX_RELIABLE_BACKLOG`](crate::MAX_RELIABLE_BACKLOG) bytes (a game looping sends
    /// within one call) is skipped; the message is dropped for it and counted in
    /// `NetStats::outbox_dropped`.
    pub fn send(&mut self, dest: MsgDest, bytes: &[u8]) {
        self.send_except(dest, bytes, 0);
    }

    /// [`send`](Self::send), skipping the clients `except` (bit `n` for slot `n`) where the
    /// destination is the unreliable queue of many (`SV_Multicast` with `MSG_FL_ONE` skips
    /// `host_client`, ReHLDS `rehlds/engine/sv_main.cpp`, read 2026-11-22). Only `Pas` honours
    /// it; the other destinations are not used with it.
    fn send_except(&mut self, dest: MsgDest, bytes: &[u8], except: u32) {
        if bytes.is_empty() || bytes.len() > MAX_SEND_BYTES {
            return;
        }
        if matches!(dest, MsgDest::Broadcast | MsgDest::Pvs(_) | MsgDest::Pas(_)) {
            self.outbox.push_replay_reliable(bytes);
        }
        match dest {
            MsgDest::One(slot) => {
                let slot = usize::from(slot);
                if self.outbox.discard_direct == Some(slot) {
                    return;
                }
                if self
                    .clients
                    .get(slot)
                    .is_some_and(|c| c.state != ClientState::Free)
                {
                    self.outbox.push_reliable(slot, bytes);
                }
            }
            MsgDest::OneUnreliable(slot) => {
                let slot = usize::from(slot);
                if self.outbox.discard_direct == Some(slot) {
                    return;
                }
                if self.clients.get(slot).is_some_and(|c| c.state.is_in_game()) {
                    self.outbox.push_unreliable(slot, bytes);
                }
            }
            // `MSG_ALL`: `sv.reliable_datagram`, which `SV_UpdateToReliableMessages` copies to
            // the clients in the game at the end of the frame (ReHLDS `sv_main.cpp`, read
            // 2026-11-22), after the messages sent to single clients during the frame.
            MsgDest::All => self.outbox.push_reliable_all(bytes),
            MsgDest::Broadcast => self.outbox.push_unreliable_all(bytes),
            MsgDest::Pvs(_) | MsgDest::Pas(_) => {
                let hearing = self.receivers(dest) & !except;
                for slot in (0..self.clients.len()).filter(|slot| hearing & (1 << slot) != 0) {
                    self.outbox.push_unreliable(slot, bytes);
                }
            }
            MsgDest::Init => {
                if self.outbox.init_open
                    && self.outbox.init.len() + bytes.len() <= INIT_BUFFER_BUDGET
                {
                    self.outbox.init.extend_from_slice(bytes);
                } else {
                    self.send(MsgDest::All, bytes);
                }
            }
        }
    }

    /// The clients that a message to `dest` reaches now (bit `n` for slot `n`).
    pub fn receivers(&self, dest: MsgDest) -> u32 {
        let of = |reached: &dyn Fn(usize) -> bool| {
            let slots = (0..self.clients.len()).filter(|slot| reached(*slot));
            slots.fold(0, |all, slot| all | 1 << slot)
        };
        let in_game = |slot: usize| self.clients[slot].state.is_in_game();
        match dest {
            MsgDest::One(one) => of(&|slot| {
                slot == usize::from(one) && self.clients[slot].state != ClientState::Free
            }),
            MsgDest::OneUnreliable(one) => of(&|slot| slot == usize::from(one) && in_game(slot)),
            MsgDest::All | MsgDest::Broadcast | MsgDest::Init => of(&in_game),
            MsgDest::Pvs(point) | MsgDest::Pas(point) if !point.is_finite() => 0,
            // `SV_Multicast` with `MSG_FL_PVS`: the PVS row of the leaf of the point against the
            // leaf of each client's origin; see [`MsgDest::Pvs`].
            MsgDest::Pvs(point) => {
                let row = match self.clients.len() > 1 {
                    true => self.map.pvs_row(point),
                    false => None,
                };
                of(&|slot| {
                    self.hears(slot, |origin| {
                        row.as_ref()
                            .is_none_or(|row| self.map.pvs_row_contains(row, origin))
                    })
                })
            }
            // `SV_Multicast` with `MSG_FL_PAS` (`rehlds/engine/sv_main.cpp`, read 2026-11-21): the
            // PAS row of the leaf of the point against the leaf of each client's origin (not its
            // eye). A point in solid or outside the world and a map without PAS (visibility data
            // missing, one client, over the caps) reach everyone.
            MsgDest::Pas(point) => {
                let row = self.map.pas_row(point);
                of(&|slot| {
                    self.hears(slot, |origin| {
                        row.is_none_or(|row| self.map.pas_row_contains(row, origin))
                    })
                })
            }
        }
    }

    /// Whether the client in the game gets what is sent to the places for which `near` holds. One
    /// whose edict is gone does not.
    fn hears(&self, slot: usize, near: impl Fn(Vec3) -> bool) -> bool {
        if !self.clients[slot].state.is_in_game() || self.outbox.past.is_watching(slot) {
            return false;
        }
        let edict = self.edicts.get(self.edicts.client(slot as u8));
        edict.is_some_and(|e| near(e.vars.origin)) || self.outbox.unseen.hears_all(slot)
    }

    /// `SV_Multicast` with `MSG_FL_BROADCAST` and `reliable` set (`SV_StartSound_internal` for
    /// `CHAN_STATIC` and `SND_STOP` sounds in multiplayer): the reliable stream of every client
    /// with `client->active`, which `SV_WriteSpawn` sets (`sv_main.cpp`, read 2026-11-22): the
    /// same set as [`MsgDest::All`] reaches ([`ClientState::is_in_game`]).
    fn send_reliable_to_active(&mut self, bytes: &[u8], except: u32) {
        for slot in 0..self.clients.len() {
            if self.clients[slot].state.is_in_game() && except & (1 << slot) == 0 {
                self.outbox.push_reliable(slot, bytes);
            }
        }
    }

    /// The same with `reliable` clear, as on a server with one slot: straight into the clients'
    /// datagrams.
    fn send_unreliable_to_active(&mut self, bytes: &[u8], except: u32) {
        for slot in 0..self.clients.len() {
            if self.clients[slot].state.is_in_game() && except & (1 << slot) == 0 {
                self.outbox.push_unreliable(slot, bytes);
            }
        }
    }

    /// Installs or clears the optional [`UserMsgInterceptor`] for outgoing user messages.
    pub fn set_usermsg_interceptor(&mut self, interceptor: Option<Box<dyn UserMsgInterceptor>>) {
        self.outbox.usermsg_interceptor = interceptor;
    }

    /// Runs `call` between the two questions `ask` puts to the interceptor; the bool it gets says
    /// whether the call is done. A refused call counts as done for the game.
    pub(crate) fn intercepted(
        &mut self,
        ask: impl Fn(&mut dyn UserMsgInterceptor, &mut Self, bool) -> bool,
        call: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        let put = |eng: &mut Self, post: bool| {
            let Some(mut interceptor) = eng.outbox.usermsg_interceptor.take() else {
                return true;
            };
            let answer = ask(interceptor.as_mut(), eng, post);
            eng.outbox.usermsg_interceptor = Some(interceptor);
            answer
        };
        let done = !put(self, false) || call(self);
        put(self, true);
        done
    }

    /// Returns whether a [`UserMsgInterceptor`] is currently installed.
    pub fn has_usermsg_interceptor(&self) -> bool {
        self.outbox.usermsg_interceptor.is_some()
    }

    /// Returns the game's registered [`UserMsgRegistry`](cs_proto48::usermsg::UserMsgRegistry).
    pub fn usermsg_registry(&self) -> &cs_proto48::usermsg::UserMsgRegistry {
        self.usermsgs
    }

    /// Encodes `msg` with the id the game registered for its name and sends it to `dest`.
    /// Returns `false`, sending nothing, when the game did not register that name; `true`
    /// otherwise, even if `dest` has no one in it.
    pub fn send_usermsg(&mut self, dest: MsgDest, msg: &CsUserMsg) -> bool {
        let mut w = MsgWriter::new();
        if let Some(mut interceptor) = self.outbox.usermsg_interceptor.take() {
            let outcome = interceptor.on_usermsg(self, dest, msg);
            self.outbox.usermsg_interceptor = Some(interceptor);
            match outcome {
                UserMsgIntercept::Block => return true,
                UserMsgIntercept::ReplaceMsg(replaced) => {
                    if !write_svc_usermsg(&mut w, self.usermsgs, &replaced) {
                        return false;
                    }
                    return self.send_checked(dest, w.as_slice());
                }
                UserMsgIntercept::ReplacePayload(payload) => {
                    let (name, _) = cs_proto48::usermsg::encode_cs_usermsg(msg);
                    if !cs_proto48::messages::write_svc_raw_usermsg(
                        &mut w,
                        self.usermsgs,
                        name,
                        &payload,
                    ) {
                        return false;
                    }
                    return self.send_checked(dest, w.as_slice());
                }
                UserMsgIntercept::Pass => {}
            }
        }
        if !write_svc_usermsg(&mut w, self.usermsgs, msg) {
            return false;
        }
        self.send_checked(dest, w.as_slice())
    }

    /// Sends one encoded user message, unless it is longer than a client reads: the original
    /// client stops with an error there, and the original server refuses such a message.
    fn send_checked(&mut self, dest: MsgDest, message: &[u8]) -> bool {
        // The number and the length come first.
        if message.len() > 2 + MAX_USER_MSG_DATA {
            let desc = self.usermsgs.get_by_id(message[0]);
            let name = desc.map_or("?", |d| d.name.as_str());
            let bytes = message.len() - 2;
            tracing::warn!(name, bytes, "user message too long for a client, not sent");
            return false;
        }
        let chat = match self.usermsgs.get_by_id(message[0]) {
            Some(d) if d.name == "SayText" => true,
            // `HUD_PRINTTALK` and `HUD_PRINTRADIO`; the others go elsewhere on the screen.
            Some(d) if d.name == "TextMsg" => matches!(message.get(2), Some(3 | 5)),
            _ => false,
        };
        if chat && let Some(divided) = divide_long_names(&message[2..]) {
            self.send(dest, &[&message[..2], &divided].concat());
            return true;
        }
        self.send(dest, message);
        true
    }

    /// Encodes `msg` with the id the game registered for its name for those who only watch the
    /// match: the server's round `.dem` replay stream and the HLTV proxies (`MSG_SPEC`).
    pub fn send_replay_usermsg(&mut self, msg: &CsUserMsg) -> bool {
        let mut w = MsgWriter::new();
        if !write_svc_usermsg(&mut w, self.usermsgs, msg) {
            return false;
        }
        let bytes = w.as_slice();
        if !bytes.is_empty() && bytes.len() <= MAX_SEND_BYTES {
            self.outbox.push_replay_reliable(bytes);
            for slot in 0..self.clients.len() as u8 {
                let edict = self.edicts.get(self.edicts.client(slot));
                if edict.is_some_and(|e| e.vars.flags & FL_PROXY != 0) {
                    self.send(MsgDest::One(slot), bytes);
                }
            }
        }
        true
    }

    /// Sends a pre-encoded user message by registered name, passing through any installed
    /// [`UserMsgInterceptor`].
    pub fn send_raw_usermsg(&mut self, dest: MsgDest, name: &str, payload: &[u8]) -> bool {
        if let Some(mut interceptor) = self.outbox.usermsg_interceptor.take() {
            let outcome = interceptor.on_raw_usermsg(self, dest, name, payload);
            self.outbox.usermsg_interceptor = Some(interceptor);
            match outcome {
                UserMsgIntercept::Block => return true,
                UserMsgIntercept::ReplaceMsg(replaced) => {
                    let mut w = MsgWriter::new();
                    if !write_svc_usermsg(&mut w, self.usermsgs, &replaced) {
                        return false;
                    }
                    return self.send_checked(dest, w.as_slice());
                }
                UserMsgIntercept::ReplacePayload(new_payload) => {
                    return self.send_raw_usermsg_unhooked(dest, name, &new_payload);
                }
                UserMsgIntercept::Pass => {}
            }
        }
        self.send_raw_usermsg_unhooked(dest, name, payload)
    }

    /// Sends a pre-encoded user message by registered name without invoking any
    /// [`UserMsgInterceptor`] (matching AMXX `message_begin` vs `emessage_begin`).
    pub fn send_raw_usermsg_unhooked(&mut self, dest: MsgDest, name: &str, payload: &[u8]) -> bool {
        let mut w = MsgWriter::new();
        if !cs_proto48::messages::write_svc_raw_usermsg(&mut w, self.usermsgs, name, payload) {
            return false;
        }
        self.send_checked(dest, w.as_slice())
    }

    /// Sends one of the engine's own messages for the game (`MESSAGE_BEGIN` with an `SVC_*`
    /// number). The [`UserMsgInterceptor`] sees it under its number in digits.
    pub fn send_engine_message(&mut self, dest: MsgDest, number: u8, payload: &[u8]) {
        let mut payload = std::borrow::Cow::Borrowed(payload);
        if let Some(mut interceptor) = self.outbox.usermsg_interceptor.take() {
            let outcome = interceptor.on_raw_usermsg(self, dest, &number.to_string(), &payload);
            self.outbox.usermsg_interceptor = Some(interceptor);
            match outcome {
                UserMsgIntercept::Block => return,
                UserMsgIntercept::ReplacePayload(new) => payload = new.into(),
                UserMsgIntercept::ReplaceMsg(_) | UserMsgIntercept::Pass => {}
            }
        }
        self.send_engine_message_unhooked(dest, number, &payload);
    }

    /// The same without asking the [`UserMsgInterceptor`] (`message_begin` of AMX Mod X, against
    /// `emessage_begin`).
    pub fn send_engine_message_unhooked(&mut self, dest: MsgDest, number: u8, payload: &[u8]) {
        self.send(dest, &[&[number], payload].concat());
    }

    /// Sends a custom mod user message ONLY to slots whose userinfo advertises mod support
    /// (`_cs16rs_mods = 1`); original CS 1.6 clients never receive extended mod traffic.
    /// A payload over 255 bytes, which the length byte cannot tell, is refused.
    pub fn send_mod_usermsg(&mut self, dest: MsgDest, name: &str, payload: &[u8]) -> bool {
        if payload.len() > 255 {
            let bytes = payload.len();
            tracing::warn!(name, bytes, "mod message over 255 bytes, not sent");
            return false;
        }
        let mut w = MsgWriter::new();
        if !cs_proto48::messages::write_svc_raw_usermsg(&mut w, self.usermsgs, name, payload) {
            return false;
        }
        let bytes = w.as_slice();
        match dest {
            MsgDest::One(slot) => {
                if self.client_supports_mods(slot) {
                    self.send(MsgDest::One(slot), bytes);
                }
            }
            MsgDest::OneUnreliable(slot) => {
                if self.client_supports_mods(slot) {
                    self.send(MsgDest::OneUnreliable(slot), bytes);
                }
            }
            MsgDest::All => {
                for slot in 0..self.clients.len() {
                    if self.clients[slot].state.is_in_game()
                        && self.client_supports_mods(slot as u8)
                    {
                        self.outbox.push_reliable(slot, bytes);
                    }
                }
            }
            MsgDest::Broadcast | MsgDest::Pvs(_) | MsgDest::Pas(_) => {
                for slot in 0..self.clients.len() {
                    if self.clients[slot].state.is_in_game()
                        && self.client_supports_mods(slot as u8)
                    {
                        self.outbox.push_unreliable(slot, bytes);
                    }
                }
            }
            MsgDest::Init => {
                // Never buffer extended mod usermsgs into `Init` because vanilla clients replay it.
                return false;
            }
        }
        true
    }

    /// `SET_VIEW` (`PF_setview_I`, ReHLDS `pr_cmds.cpp`, read 2026-11-22): the client of the
    /// edict `client` is told to look through `view` (`svc_setview` on its reliable stream; the
    /// original also keeps the entity for `SetupVisibility`, which the game here answers from its
    /// own state). Nothing for an edict that is not a client slot.
    pub fn set_view(&mut self, client: EdictId, view: EdictId) {
        let Some(slot) = client
            .index
            .checked_sub(1)
            .filter(|s| usize::from(*s) < self.clients.len())
        else {
            return;
        };
        self.clients[usize::from(slot)].view_entity =
            if view == client { None } else { Some(view) };
        let mut w = MsgWriter::new();
        cs_proto48::messages::write_svc_setview(&mut w, view.index);
        self.send(MsgDest::One(slot as u8), w.as_slice());
    }

    /// `pfnQueryClientCvarValue2`: asks the client of `slot` for one of its cvars; the answer
    /// comes to `GameDll::client_cvar_value` with the same `request`.
    pub fn query_client_cvar(&mut self, slot: u8, request: i32, cvar: &str) {
        let mut w = MsgWriter::new();
        cs_proto48::messages::write_svc_sendcvarvalue2(&mut w, request, cvar);
        self.send(MsgDest::One(slot), w.as_slice());
    }

    /// Prints `text` in the console of `slot` (`svc_print`). The text is cut at its first NUL
    /// byte and to [`MAX_MESSAGE_TEXT`] bytes; a slot that is out of range or free gets
    /// nothing.
    pub fn client_print(&mut self, slot: u8, text: &str) {
        let mut w = MsgWriter::new();
        write_svc_print(&mut w, clip_text(text));
        self.send(MsgDest::One(slot), w.as_slice());
    }

    /// Prints `text` in the console of every client past the `new` stage; cut like
    /// [`client_print`](Self::client_print).
    pub fn print_all(&mut self, text: &str) {
        let mut w = MsgWriter::new();
        write_svc_print(&mut w, clip_text(text));
        self.send(MsgDest::All, w.as_slice());
    }

    /// `SV_BroadcastPrintf` (`swds.dll:0x101d1c70`): prints `text` in the console of every
    /// client in the game, at its place among the messages for that client alone.
    pub(crate) fn print_to_active(&mut self, text: &str) {
        let mut w = MsgWriter::new();
        write_svc_print(&mut w, clip_text(text));
        self.send_reliable_to_active(w.as_slice(), 0);
    }

    /// Shows `text` in the middle of the screen of `slot` (`svc_centerprint`); cut and
    /// dropped like [`client_print`](Self::client_print).
    pub fn center_print(&mut self, slot: u8, text: &str) {
        let mut w = MsgWriter::new();
        write_svc_centerprint(&mut w, clip_text(text));
        self.send(MsgDest::One(slot), w.as_slice());
    }

    /// Makes the client of `slot` run `text` as console commands (`svc_stufftext`); cut and
    /// dropped like [`client_print`](Self::client_print).
    pub fn stufftext(&mut self, slot: u8, text: &str) {
        let mut w = MsgWriter::new();
        write_svc_stufftext(&mut w, clip_text(text));
        self.send(MsgDest::One(slot), w.as_slice());
    }

    /// Plays the precached sound `sample` on `channel` (0 to 7) from the centre of `ent`'s
    /// bounds, `origin + (mins + maxs) * 0.5`, to every client that can hear that point
    /// (`MsgDest::Pas`), with `volume` clamped to 0.0..=1.0, `attenuation` to 0.0..=4.0 and
    /// `pitch` as is (100 is normal). The wire origin is that same point, so a brush entity
    /// (origin zero, bounds around its model) sounds from the middle of the brush.
    ///
    /// ReHLDS `SV_StartSound_internal` (`rehlds/engine/sv_main.cpp`, read 2026-11-21) computes
    /// `origin[i] = (maxs[i] + mins[i]) * 0.5 + entity origin[i]` the same way and multicasts
    /// the sound with `MSG_FL_PAS` (potentially audible set), as this does, with the audience
    /// rule of `SV_Multicast` (see [`MsgDest::Pas`]). A sound on `CHAN_STATIC` (6) goes to
    /// every `Active` client instead, on their reliable stream (unreliable on a single-client
    /// server), as `SV_StartSound_internal` does (see [`stop_sound`](Self::stop_sound)).
    ///
    /// Returns `false`, sending nothing, for a stale entity or one whose index does not fit the
    /// 11-bit wire field (2048 and up), a non-finite position, a sample that is not in the
    /// sound precache (or is empty), a channel above 7 or a non-finite volume or attenuation;
    /// `true` once the message is queued, even if no client can hear it.
    pub fn emit_sound(
        &mut self,
        ent: crate::edict::EdictId,
        channel: u8,
        sample: &str,
        volume: f32,
        attenuation: f32,
        pitch: u8,
    ) -> bool {
        if !volume.is_finite() {
            return false;
        }
        let call = SoundCall {
            ent,
            channel: channel.into(),
            sample,
            volume,
            attenuation,
            flags: 0,
            pitch: pitch.into(),
        };
        let volume = wire_volume(volume);
        self.intercepted(
            |i, eng, post| i.on_emit_sound(eng, &call, post),
            |eng| eng.start_sound(ent, channel, sample, volume, attenuation, pitch, 0, None),
        )
    }

    /// `PM_SV_PlaySound` (ReHLDS `rehlds/engine/sv_pmove.cpp`, read 2026-11-22), the sound the
    /// movement code of the game plays for `player`: `SV_StartSound(1, ...)`, so the sound goes
    /// out as [`emit_sound`](Self::emit_sound) does (from the middle of the player's box, to the
    /// clients that can hear that point) except that the player's own client does not get it
    /// (`MSG_FL_ONE`: `SV_Multicast` skips `host_client`; that client predicts the sound
    /// itself). The same on `CHAN_STATIC`, which goes to every active client but that one.
    /// `volume` is sent as `(int)(volume * 255.0)`, truncated, not rounded.
    ///
    /// The arguments are cut to what the wire holds as `SV_BuildSoundMsg` does (`sv_main.cpp`,
    /// read 2026-11-22): a channel below 0 is 0 (`CHAN_AUTO`) and one above 7 is 4
    /// (`CHAN_NETWORKVOICE_BASE`), the volume is held to 0..=255, the pitch to 0..=255, and the
    /// attenuation to what [`emit_sound`](Self::emit_sound) holds it to. `flags` are the
    /// `SND_FL_*` bits, ORed into the message (only the low 9 bits fit the wire). Refused like
    /// `emit_sound` (a stale entity, a sample not in the sound precache, a non-finite volume or
    /// attenuation); `player` need not be a client, then nobody is skipped.
    #[allow(clippy::too_many_arguments)]
    pub fn pm_play_sound(
        &mut self,
        player: crate::edict::EdictId,
        channel: i32,
        sample: &str,
        volume: f32,
        attenuation: f32,
        flags: i32,
        pitch: i32,
    ) -> bool {
        if !volume.is_finite() {
            return false;
        }
        let volume = wire_volume(volume);
        let channel = match channel {
            ..=-1 => 0,
            0..=7 => channel as u8,
            _ => CHAN_NETWORKVOICE_BASE,
        };
        let pitch = pitch.clamp(0, 255) as u8;
        let flags = (flags as u32) & SND_FIELD_MASK;
        let except = (player.index >= 1 && usize::from(player.index) <= self.clients.len())
            .then(|| usize::from(player.index) - 1);
        self.start_sound(
            player,
            channel,
            sample,
            volume,
            attenuation,
            pitch,
            flags,
            except,
        )
    }

    /// `PF_sound_I` (ReHLDS `rehlds/engine/pr_cmds.cpp`, read 2026-11-22), the game's
    /// `EMIT_SOUND_DYN2`: `SV_StartSound(0, ...)`, so the sound goes out as
    /// [`emit_sound`](Self::emit_sound) does and reaches every client that can hear the point,
    /// the entity's own client included. `volume` is 0 to 1 and is sent as
    /// `(int)(volume * 255)`; `flags` are the `SND_FL_*` bits (`SND_FL_STOP`,
    /// `SND_FL_CHANGE_VOL`, `SND_FL_CHANGE_PITCH`), ORed into the message; the arguments are held
    /// to what the wire carries as `SV_BuildSoundMsg` does (see
    /// [`pm_play_sound`](Self::pm_play_sound)).
    ///
    /// Quirk kept: a `SND_FL_STOP` sound is never limited to the PAS. Where `PF_sound_I` stops
    /// the server with an error for an argument out of range (a volume over 255 as an int, a
    /// channel outside 0 to 7, a pitch outside 0 to 255) this holds it to the range instead.
    /// A sample `!12` is the sentence 12, as in [`emit_ambient_sound`](Self::emit_ambient_sound).
    #[allow(clippy::too_many_arguments)]
    pub fn emit_sound_flags(
        &mut self,
        ent: crate::edict::EdictId,
        channel: i32,
        sample: &str,
        volume: f32,
        attenuation: f32,
        flags: i32,
        pitch: i32,
    ) -> bool {
        if !volume.is_finite() {
            return false;
        }
        let call = SoundCall {
            ent,
            channel,
            sample,
            volume,
            attenuation,
            flags,
            pitch,
        };
        let volume = wire_volume(volume);
        let channel = match channel {
            ..=-1 => 0,
            0..=7 => channel as u8,
            _ => CHAN_NETWORKVOICE_BASE,
        };
        let pitch = pitch.clamp(0, 255) as u8;
        let flags = (flags as u32) & SND_FIELD_MASK;
        self.intercepted(
            |i, eng, post| i.on_emit_sound(eng, &call, post),
            |eng| {
                eng.start_sound(
                    ent,
                    channel,
                    sample,
                    volume,
                    attenuation,
                    pitch,
                    flags,
                    None,
                )
            },
        )
    }

    /// `PF_ambientsound_I` (ReHLDS `rehlds/engine/pr_cmds.cpp`, read 2026-11-22): a sound that
    /// plays from the point `origin`, as `svc_spawnstaticsound`: `origin` (coords), the sound
    /// index (`short`), `volume * 255` and `attenuation * 64` (bytes), the entity number
    /// (`short`), the pitch and the flags (bytes). It goes to every `Active` client on the
    /// unreliable stream (`g_psv.datagram`), or, with [`SND_FL_SPAWNING`], into the init buffer
    /// that every client entering the server is replayed (`g_psv.signon`; see
    /// [`MsgDest::Init`]).
    ///
    /// A sample starting with `!` is a sentence: the flags get `SND_FL_SENTENCE`, the number
    /// after the `!` is the sound index, and a number of 1536 and up is refused
    /// (`CVOXFILESENTENCEMAX`). Any other sample must be in the sound precache.
    ///
    /// Returns `false`, sending nothing, for a stale entity, a non-finite origin, volume or
    /// attenuation, and a sample that is not valid as above (the original prints and returns).
    /// Assumptions: an empty sample is refused (the original would match slot 0 of its table);
    /// the entity must be alive, which the original
    /// cannot ask.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_ambient_sound(
        &mut self,
        ent: crate::edict::EdictId,
        origin: Vec3,
        sample: &str,
        volume: f32,
        attenuation: f32,
        flags: i32,
        pitch: i32,
    ) -> bool {
        if !origin.is_finite()
            || !volume.is_finite()
            || !attenuation.is_finite()
            || !sound_entity_fits(ent.index)
            || self.edicts.get(ent).is_none()
        {
            return false;
        }
        let mut flags = flags as u32;
        let Some(sound_index) = self.sound_number(sample, &mut flags) else {
            return false;
        };
        let mut w = MsgWriter::new();
        w.write_u8(svc::SPAWNSTATICSOUND);
        w.write_coord(origin.x);
        w.write_coord(origin.y);
        w.write_coord(origin.z);
        w.write_u16(sound_index);
        // Single precision and the low byte of the integer, unchecked (0x101e3384, 0x101e339c):
        // an attenuation of 4 is sent as 0.
        w.write_u8((volume * 255.0) as i32 as u8);
        w.write_u8((attenuation * 64.0) as i32 as u8);
        w.write_u16(ent.index);
        w.write_u8(pitch as u8);
        w.write_u8(flags as u8);
        // Retail `swds.dll` `PF_ambientsound_I` (`0x101e3339`): `flags & SND_SPAWNING (0x100)`
        // writes into `g_psv.signon` (`MsgDest::Init`); runtime updates (e.g. `ramp_think`)
        // write into unreliable `g_psv.datagram` (`MsgDest::Broadcast`).
        let dest = if flags & SND_FL_SPAWNING != 0 {
            MsgDest::Init
        } else {
            MsgDest::Broadcast
        };
        self.send(dest, w.as_slice());
        true
    }

    /// `PF_DecalIndex` (ReHLDS `rehlds/engine/pr_cmds.cpp`, read 2026-11-22): the index of the
    /// decal `name` in `decals.wad` as the server holds it (see
    /// [`Server::set_decals`](crate::Server::set_decals)), the first match without regard to
    /// case, or -1 for a name it does not know.
    pub fn decal_index(&self, name: &str) -> i32 {
        self.precache.decal_index(name)
    }

    /// How many decals the server has told its clients of.
    pub fn decal_count(&self) -> usize {
        self.precache.decals().len()
    }

    /// Sends a temp entity built by one of the [`cs_proto48::tempent`] functions to `dest`;
    /// [`temp_entity`](Self::temp_entity) with the effect and its payload taken from `te`.
    pub fn send_temp_entity(&mut self, dest: MsgDest, te: &TempEntity) {
        self.temp_entity(dest, te.te_type, &te.payload);
    }

    /// Stops the sound `sample` on `channel` of `ent` (`svc_sound` with `SND_STOP`), for
    /// every `Active` client: such a message is never limited to the PAS
    /// (`SV_StartSound_internal` sends PAS only for `channel != CHAN_STATIC && !(flags &
    /// SND_STOP)`). Refused like [`emit_sound`](Self::emit_sound).
    pub fn stop_sound(&mut self, ent: crate::edict::EdictId, channel: u8, sample: &str) -> bool {
        self.start_sound(
            ent,
            channel,
            sample,
            0,
            0.0,
            NORMAL_PITCH,
            SND_FL_STOP,
            None,
        )
    }

    /// The number a sample goes to the clients with: its place in the sound precache, or for
    /// `!12` the sentence 12, which `flags` then say too.
    fn sound_number(&self, sample: &str, flags: &mut u32) -> Option<u16> {
        /// `CVOXFILESENTENCEMAX`: numbers from this on are not sentences (`cmp edi, 0x800`,
        /// `swds.dll 0x101e32a9`).
        const SENTENCE_MAX: i64 = 2048;
        let Some(number) = sample.strip_prefix('!') else {
            return self.precache.sound_index(sample).filter(|&i| i != 0);
        };
        *flags |= SND_FL_SENTENCE;
        // `Q_atoi`: the leading digits, 0 for none.
        let digits: String = number.chars().take_while(char::is_ascii_digit).collect();
        let n = digits
            .parse::<i64>()
            .unwrap_or(if digits.is_empty() { 0 } else { i64::MAX });
        (n < SENTENCE_MAX).then_some(n as u16)
    }

    /// `SV_StartSound_internal`: builds the message and picks the audience; `extra_flags` is
    /// added to the `svc_sound` flags, `volume` is the byte on the wire, and `except` is the
    /// slot `recipients == 1` (`MSG_FL_ONE`) leaves out.
    #[allow(clippy::too_many_arguments)]
    fn start_sound(
        &mut self,
        ent: crate::edict::EdictId,
        channel: u8,
        sample: &str,
        volume: u8,
        attenuation: f32,
        pitch: u8,
        extra_flags: u32,
        except: Option<usize>,
    ) -> bool {
        if channel > MAX_SOUND_CHANNEL || !sound_entity_fits(ent.index) || !attenuation.is_finite()
        {
            return false;
        }
        let Some(origin) = self
            .edicts
            .get(ent)
            .map(|e| e.vars.origin + (e.vars.mins + e.vars.maxs) * 0.5)
            .filter(|origin| origin.is_finite())
        else {
            return false;
        };
        let mut flags = extra_flags;
        let Some(sound_index) = self.sound_number(sample, &mut flags) else {
            return false;
        };
        let attenuation = attenuation.clamp(0.0, MAX_ATTENUATION);
        if volume != FULL_VOLUME {
            flags |= SND_FL_VOLUME;
        }
        if attenuation != 1.0 {
            flags |= SND_FL_ATTENUATION;
        }
        if pitch != NORMAL_PITCH {
            flags |= SND_FL_PITCH;
        }
        let mut w = MsgWriter::new();
        let sound = SoundMsg {
            flags: flags as u16,
            volume,
            attenuation,
            channel,
            entity: ent.index,
            sound_index,
            origin,
            pitch,
        };
        write_svc_sound(&mut w, &sound);
        if extra_flags & SND_FL_STOP == 0 {
            let from = (channel != CHAN_STATIC).then_some(origin);
            self.outbox.past.note_sound(self.sv_time, from, &sound);
        }
        let except = self.outbox.unseen.by(ent) | except.map_or(0, |slot| 1 << slot);
        if channel != CHAN_STATIC && extra_flags & SND_FL_STOP == 0 {
            self.send_except(MsgDest::Pas(origin), w.as_slice(), except);
            return true;
        }
        self.outbox.push_replay_reliable(w.as_slice());
        if self.clients.len() > 1 {
            self.send_reliable_to_active(w.as_slice(), except);
        } else {
            self.send_unreliable_to_active(w.as_slice(), except);
        }
        true
    }

    /// Sends a temp entity effect to `dest` (`svc_temp_entity`): the `te_type` byte, then
    /// `payload` as is, which the caller encodes for that effect. A message over `MAX_MSGLEN`
    /// bytes is dropped.
    pub fn temp_entity(&mut self, dest: MsgDest, te_type: u8, payload: &[u8]) {
        let message = [&[te_type], payload].concat();
        self.outbox.past.note_effect(self.sv_time, dest, &message);
        self.send_engine_message(dest, svc::TEMP_ENTITY, &message);
    }

    /// `svc_weaponanim` to the client of `slot`: the view model plays `sequence` with bodygroup
    /// `body`. Both are sent as bytes (`WRITE_BYTE`), so a wider value is cut to its low byte.
    /// Reliable, as the game's `MESSAGE_BEGIN(MSG_ONE, SVC_WEAPONANIM, ...)` is (ReGameDLL
    /// `CBasePlayerWeapon::SendWeaponAnim`, read 2026-11-22); the `skiplocal` rule (a client with
    /// `cl_lw` predicts its own animations and is not sent them) is the game's, see
    /// [`client_lw`](Self::client_lw). A slot that is out of range or free gets nothing.
    pub fn weapon_anim(&mut self, slot: u8, sequence: i32, body: i32) {
        self.send_engine_message(
            MsgDest::One(slot),
            svc::WEAPONANIM,
            &[sequence as u8, body as u8],
        );
    }

    /// The client's `cl_lw` (local weapons): `host_client->lw` of ReHLDS, set by
    /// `SV_ExtractFromUserinfo` (`rehlds/engine/sv_main.cpp`, read 2026-11-22) as
    /// `atoi(cl_lw) != 0`, false when the key is missing or empty. `false` for a slot that is
    /// out of range. This is also what `ENGINE_CANSKIP` (`PF_CanSkipPlayer`, `rehlds/engine/
    /// pr_cmds.cpp`, read 2026-11-22) answers for a slot that is a client.
    pub fn client_lw(&self, slot: u8) -> bool {
        self.clients
            .get(usize::from(slot))
            .is_some_and(|c| userinfo_lw(&c.userinfo))
    }

    /// Sets light style `index` to `pattern` (`a` dark to `z` bright, one letter per tenth of a
    /// second) and sends the change to every client past the `new` stage; clients that enter
    /// later are sent the stored styles. Ignored for an `index` of 64 or more and for a pattern
    /// with a NUL byte in it. A pattern longer than [`MAX_LIGHT_STYLE_BYTES`] (63) is cut to
    /// that many bytes, on a character boundary, as ReHLDS keeps at most 63 (see the constant).
    /// An empty pattern is allowed. The styles go back to their defaults (style 0 is `m`) when
    /// the map changes.
    pub fn light_style(&mut self, index: u8, pattern: &str) {
        if index >= MAX_LIGHTSTYLES || pattern.contains('\0') {
            return;
        }
        let mut end = pattern.len().min(MAX_LIGHT_STYLE_BYTES);
        while !pattern.is_char_boundary(end) {
            end -= 1;
        }
        let pattern = &pattern[..end];
        self.outbox.light_styles[usize::from(index)] = pattern.to_string();
        let mut w = MsgWriter::new();
        write_svc_lightstyle(&mut w, index, pattern);
        self.send(MsgDest::All, w.as_slice());
    }

    /// Gives light style `index` back what it has when a map starts.
    pub fn reset_light_style(&mut self, index: u8) {
        if let Some(pattern) = default_light_styles().get(usize::from(index)) {
            self.light_style(index, pattern);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sound_entity_fits;

    #[test]
    fn sound_entity_guard_stops_at_the_11_bit_field() {
        assert!(sound_entity_fits(0));
        assert!(sound_entity_fits(2047));
        assert!(!sound_entity_fits(2048));
        assert!(!sound_entity_fits(u16::MAX));
    }

    #[test]
    fn a_long_name_in_the_chat_is_divided() {
        let said = |text: &str, more: &str| {
            let payload = [b"\x01", text.as_bytes(), b"\0", more.as_bytes(), b"\0"].concat();
            divide_long_names(&payload).map(|out| {
                assert_eq!(out.len(), payload.len());
                assert!(out.ends_with(&[more.as_bytes(), b"\0"].concat()));
                String::from_utf8(out[1..=text.len()].to_vec()).unwrap()
            })
        };
        let long = "x".repeat(150);
        assert_eq!(said("#1 hello #2", ""), None);
        assert_eq!(said(&long, ""), None, "no name");
        assert_eq!(said("%s", &format!("#{long}")), None, "a parameter");
        assert_eq!(said(&format!("#{}", "x".repeat(119)), ""), None);
        let parts = |text: &str| {
            let text = said(text, "").unwrap();
            text.split(' ').map(str::len).collect::<Vec<_>>()
        };
        assert_eq!(parts(&format!("a#{long}")), [1 + 120, 30]);
        assert_eq!(parts(&format!("#{}", "ж".repeat(75)))[0], 121);
    }

    use super::*;
    use crate::edict::{DEFAULT_MAX_EDICTS, EdictPool};
    use crate::game::{ClientView, Outbox};
    use crate::map::ServerMap;
    use crate::precache::PrecacheTables;
    use crate::world::WorldLinks;
    use cs_cvar::CVarRegistry;
    use cs_proto48::usermsg::UserMsgRegistry;

    /// `svc_spawnstaticsound` byte by byte (`PF_ambientsound_I`): coords `(1, -2.5, 100)` are
    /// 8, -20, 800; the sound is index 1; volume `0.5 * 255` is 127; attenuation
    /// `0.8125 * 64` is 52; entity 1; pitch 90; flags 0x10 (the sentence flag is not set for a
    /// named sample, so the 0x10 is the flag the caller passed).
    #[test]
    fn ambient_sound_bytes_follow_pf_ambientsound() {
        let map = ServerMap::stub("de_test");
        let mut world = WorldLinks::new(map.world_bounds());
        let mut edicts = EdictPool::new(1, DEFAULT_MAX_EDICTS);
        let mut precache = PrecacheTables::new(&map.path, map.submodel_count);
        let mut cvars = CVarRegistry::new_empty();
        let usermsgs = UserMsgRegistry::cs16_default();
        let mut outbox = Outbox::new(1);
        let mut clients = vec![ClientView::default()];
        clients[0].state = ClientState::Active;
        assert_eq!(precache.precache_sound("ambience/fan.wav"), Ok(1));
        let mut eng = EngineApi::new(
            &mut edicts,
            &mut precache,
            &mut cvars,
            &usermsgs,
            &map,
            &mut world,
            1.0,
            0.0,
            &mut outbox,
            &mut clients,
        );
        let ent = eng.client_edict(0);
        assert!(eng.emit_ambient_sound(
            ent,
            Vec3::new(1.0, -2.5, 100.0),
            "ambience/fan.wav",
            0.5,
            0.8125,
            0x10,
            90
        ));
        // A sentence: `!12` is sound 12 with `SND_FL_SENTENCE` (0x10) added.
        assert!(eng.emit_ambient_sound(ent, Vec3::ZERO, "!12", 1.0, 1.0, 0, 100));
        let want = [
            vec![
                svc::SPAWNSTATICSOUND,
                0x08,
                0x00,
                0xEC,
                0xFF,
                0x20,
                0x03, // origin
                0x01,
                0x00, // sound index
                127,
                52, // volume, attenuation
                0x01,
                0x00, // entity
                90,
                0x10, // pitch, flags
            ],
            vec![
                svc::SPAWNSTATICSOUND,
                0,
                0,
                0,
                0,
                0,
                0, //
                12,
                0, //
                255,
                64, //
                0x01,
                0x00, //
                100,
                0x10,
            ],
        ]
        .concat();
        assert!(
            outbox.reliable_all.as_slice().is_empty(),
            "non-spawning emit_ambient_sound must use unreliable Broadcast, not reliable All"
        );
        assert_eq!(outbox.unreliable_all.as_slice(), &want[..]);
    }

    #[test]
    fn gap_286_emit_ambient_sound_routes_spawning_to_init_and_runtime_to_unreliable_broadcast() {
        let mut edicts = crate::edict::EdictPool::new(1, 16);
        let mut precache = crate::precache::PrecacheTables::new("maps/de_dust2.bsp", 1);
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        let usermsgs = UserMsgRegistry::cs16_default();
        let map = crate::map::ServerMap::stub("de_dust2");
        let mut world = crate::world::WorldLinks::new(map.world_bounds());
        let mut outbox = crate::game::Outbox::new(1);
        outbox.init_open = true;
        let mut clients = vec![crate::game::ClientView {
            in_use: true,
            active: true,
            state: ClientState::Active,
            ..Default::default()
        }];
        assert_eq!(precache.precache_sound("ambience/hum.wav"), Ok(1));
        let mut eng = EngineApi::new(
            &mut edicts,
            &mut precache,
            &mut cvars,
            &usermsgs,
            &map,
            &mut world,
            1.0,
            0.0,
            &mut outbox,
            &mut clients,
        );
        let ent = eng.client_edict(0);
        // `SND_FL_SPAWNING` (0x100) goes to `MsgDest::Init` (signon buffer).
        assert!(eng.emit_ambient_sound(
            ent,
            Vec3::ZERO,
            "ambience/hum.wav",
            1.0,
            0.8,
            SND_FL_SPAWNING as i32,
            100,
        ));
        assert!(!outbox.init.as_slice().is_empty());
        assert!(outbox.reliable_all.as_slice().is_empty());
        assert!(outbox.unreliable_all.as_slice().is_empty());

        // Runtime update (e.g. `SND_CHANGE_VOL` during `ramp_think`) goes to unreliable
        // `MsgDest::Broadcast`, never reliable `MsgDest::All`.
        outbox.init_open = false;
        let mut eng = EngineApi::new(
            &mut edicts,
            &mut precache,
            &mut cvars,
            &usermsgs,
            &map,
            &mut world,
            2.0,
            0.0,
            &mut outbox,
            &mut clients,
        );
        assert!(eng.emit_ambient_sound(ent, Vec3::ZERO, "ambience/hum.wav", 0.25, 0.8, 0x20, 100,));
        assert!(outbox.reliable_all.as_slice().is_empty());
        assert!(!outbox.unreliable_all.as_slice().is_empty());
    }

    #[test]
    fn text_is_cut_at_nul_and_on_a_character_boundary() {
        assert_eq!(clip_text("abc"), "abc");
        assert_eq!(clip_text("ab\0cd"), "ab");
        assert_eq!(clip_text("\0ab"), "");
        let long = "x".repeat(MAX_MESSAGE_TEXT + 10);
        assert_eq!(clip_text(&long).len(), MAX_MESSAGE_TEXT);
        // 1200 bytes of 3-byte characters: 341 of them fit.
        let wide = "\u{20ac}".repeat(400);
        assert_eq!(clip_text(&wide).len(), 1023);
        assert!(wide.starts_with(clip_text(&wide)));
        // A NUL after the limit does not matter; the limit does.
        let both = format!("{long}\0tail");
        assert_eq!(clip_text(&both).len(), MAX_MESSAGE_TEXT);
    }

    #[test]
    fn send_mod_usermsg_reaches_only_mod_capable_clients() {
        let mut edicts = crate::edict::EdictPool::new(2, 16);
        let mut precache = crate::precache::PrecacheTables::new("maps/de_dust2.bsp", 1);
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        let mut usermsgs = UserMsgRegistry::cs16_default();
        let msg_id = usermsgs.register_next(-1, "CsModEvent").unwrap();
        let map = crate::map::ServerMap::stub("de_dust2");
        let mut world = crate::world::WorldLinks::new(map.world_bounds());
        let mut outbox = crate::game::Outbox::new(2);
        let mut clients = [
            crate::game::ClientView {
                in_use: true,
                active: true,
                state: ClientState::Active,
                ..Default::default()
            },
            crate::game::ClientView {
                in_use: true,
                active: true,
                state: ClientState::Active,
                ..Default::default()
            },
        ];
        clients[1]
            .userinfo
            .set(crate::game::MOD_CAPABILITY_KEY, "1");

        let mut eng = EngineApi::new(
            &mut edicts,
            &mut precache,
            &mut cvars,
            &usermsgs,
            &map,
            &mut world,
            1.0,
            0.01,
            &mut outbox,
            &mut clients,
        );
        assert!(eng.send_mod_usermsg(MsgDest::All, "CsModEvent", b"ok"));
        assert!(!eng.send_mod_usermsg(MsgDest::Init, "CsModEvent", b"ok"));
        assert!(!eng.send_mod_usermsg(MsgDest::All, "CsModEvent", &[0; 256]));
        assert!(outbox.reliable[0].as_slice().is_empty());
        assert_eq!(outbox.reliable[1].as_slice(), &[msg_id, 2, b'o', b'k']);
    }

    /// Moves sparks, keeps tracers from everybody and lets the rest pass.
    struct Effects;

    impl UserMsgInterceptor for Effects {
        fn on_usermsg(
            &mut self,
            _: &mut EngineApi<'_>,
            _: MsgDest,
            _: &CsUserMsg,
        ) -> UserMsgIntercept {
            UserMsgIntercept::Pass
        }

        fn on_raw_usermsg(
            &mut self,
            _: &mut EngineApi<'_>,
            _: MsgDest,
            name: &str,
            payload: &[u8],
        ) -> UserMsgIntercept {
            match (name, payload[0]) {
                ("23", 9) => UserMsgIntercept::ReplacePayload(vec![9, 1, 0, 2, 0, 3, 0]),
                ("23", 6) => UserMsgIntercept::Block,
                _ => UserMsgIntercept::Pass,
            }
        }
    }

    #[test]
    fn an_interceptor_sees_the_effects_of_the_game() {
        let map = ServerMap::stub("de_test");
        let mut world = WorldLinks::new(map.world_bounds());
        let mut edicts = EdictPool::new(1, DEFAULT_MAX_EDICTS);
        let mut precache = PrecacheTables::new(&map.path, map.submodel_count);
        let mut cvars = CVarRegistry::new_empty();
        let usermsgs = UserMsgRegistry::cs16_default();
        let mut outbox = Outbox::new(1);
        let mut clients = vec![ClientView::default()];
        clients[0].state = ClientState::Active;
        let mut eng = EngineApi::new(
            &mut edicts,
            &mut precache,
            &mut cvars,
            &usermsgs,
            &map,
            &mut world,
            1.0,
            0.0,
            &mut outbox,
            &mut clients,
        );
        eng.set_usermsg_interceptor(Some(Box::new(Effects)));
        let (a, b) = (Vec3::ZERO, Vec3::splat(8.0));
        eng.send_temp_entity(MsgDest::One(0), &cs_proto48::tempent::sparks(b));
        eng.send_temp_entity(MsgDest::One(0), &cs_proto48::tempent::tracer(a, b));
        eng.send_temp_entity(MsgDest::One(0), &cs_proto48::tempent::kill_beam(5));
        eng.weapon_anim(0, 3, 1);
        assert!(eng.has_usermsg_interceptor());
        let want = [
            vec![23, 9, 1, 0, 2, 0, 3, 0],
            vec![23, 99, 5, 0],
            vec![35, 3, 1],
        ];
        assert_eq!(outbox.reliable[0].as_slice(), want.concat());
    }
}
