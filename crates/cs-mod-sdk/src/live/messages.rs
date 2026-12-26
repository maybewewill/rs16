//! Messages to the clients.
//!
//! The hook is `HookId::UserMessage` with the name of the message in `hook_arg_str(0)` and the slot
//! of its player, or -1, in `hook_arg_i32(0)`. [`only`] keeps the other messages away.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// A message of the game or, as `temp_entity`, `weapon_anim`, `room_type` and `intermission`, of the
/// engine. The server refuses what the original client could not read.
///
/// ```ignore
/// Message::new("ScreenFade")
///     .values([4096, 1024, 0, 255, 0, 0, 120])
///     .to(player)
///     .send(host)?;
/// Message::new("temp_entity")
///     .value(17)
///     .value(place)
///     .value("sprites/smoke.spr")
///     .values([10, 200])
///     .near(place)
///     .send(host)?;
/// ```
#[derive(Debug, Clone)]
#[must_use = "a message goes out with `send`"]
pub struct Message {
    name: String,
    values: Vec<LiveValue>,
    to: LiveValue,
    reliable: bool,
    heard: bool,
    hooks: bool,
}

impl Message {
    /// To everybody, if no receiver follows.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            values: Vec::new(),
            to: LiveValue::None,
            reliable: true,
            heard: false,
            hooks: false,
        }
    }

    /// The next value: a number, a text, a place for three coordinates, the name of a precached
    /// model for its number.
    pub fn value(mut self, value: impl Into<LiveValue>) -> Self {
        self.values.push(value.into());
        self
    }

    pub fn values<T: Into<LiveValue>>(mut self, values: impl IntoIterator<Item = T>) -> Self {
        self.values.extend(values.into_iter().map(T::into));
        self
    }

    pub fn to(mut self, player: Player) -> Self {
        self.to = player.into();
        self
    }

    /// To everybody who can see this place.
    pub fn near(mut self, place: [f32; 3]) -> Self {
        self.to = place.into();
        self
    }

    /// To everybody who can hear something from this place.
    pub fn heard_from(mut self, place: [f32; 3]) -> Self {
        self.heard = true;
        self.near(place)
    }

    /// It may get lost: for effects that nobody misses.
    pub fn unreliable(mut self) -> Self {
        self.reliable = false;
        self
    }

    /// Other plugins hear of it as if the game had sent it.
    pub fn with_hooks(mut self) -> Self {
        self.hooks = true;
        self
    }

    pub fn send(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(
            host,
            "message_send",
            &[
                self.name.into(),
                self.values.into(),
                self.to,
                self.reliable.into(),
                self.heard.into(),
                self.hooks.into(),
            ],
        )
    }
}

/// The hook of this module is for this message, and for others named the same way. While the module
/// is loaded.
pub fn only(host: &mut impl HostBridge, name: &str) -> Answer<()> {
    ask(host, "message_only", &[name.into()])
}

/// The values of the message, in the hook.
pub fn values(host: &mut impl HostBridge) -> Answer<Vec<LiveValue>> {
    ask(host, "message_args", &[])
}

/// Changes a value of the message, in the hook before it is sent.
pub fn set_value(host: &mut impl HostBridge, index: u8, value: impl Into<LiveValue>) -> Answer<()> {
    ask(host, "message_set", &[index.into(), value.into()])
}
