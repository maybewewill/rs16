//! Calls the server answers in the middle of a callback, one file per topic. They all go through
//! [`HostBridge::live`]: the name of a function of the server, its arguments, one value back.
//!
//! An `Err` has the reason in words: a permission the manifest does not list, a wrong argument, an
//! entity that is gone. While the module is loaded only few functions work (the guide names them);
//! they are done when the map starts and have no answer.

use cs_mod_api::LiveValue;

use crate::bridge::HostBridge;
use crate::player::Player;

pub mod call;
pub mod clients;
pub mod cvars;
pub mod data;
pub mod entities;
pub mod files;
pub mod messages;
pub mod round;
pub mod skins;
pub mod tasks;
pub mod weapons;

pub use call::Reply;
pub use data::PlayerData;
pub use entities::{Entity, Ignore, Trace, trace_hull, trace_line};
pub use skins::{Skin, Skins};
pub use tasks::{Plan, Scheduler, Task};

pub type Answer<T> = Result<T, String>;

/// What an answer can be read as.
pub trait FromLive: Sized {
    fn from_live(value: LiveValue) -> Option<Self>;
}

/// Calls `name` and reads the answer as `T`.
pub fn ask<T: FromLive>(host: &mut impl HostBridge, name: &str, args: &[LiveValue]) -> Answer<T> {
    let value = host.live(name, args)?;
    let what = format!("`{name}` answered with something else: {value:?}");
    T::from_live(value).ok_or(what)
}

/// An empty text stands for nothing.
fn or_none(text: &str) -> LiveValue {
    match text {
        "" => LiveValue::None,
        text => text.into(),
    }
}

macro_rules! from_live {
    ($($kind:ty: $($value:pat => $read:expr),*;)*) => {
        $(impl FromLive for $kind {
            fn from_live(value: LiveValue) -> Option<Self> {
                match value {
                    $($value => $read,)*
                    _ => None,
                }
            }
        })*
    };
}

from_live! {
    bool: LiveValue::Int(x) => Some(x != 0);
    i32: LiveValue::Int(x) => i32::try_from(x).ok();
    i64: LiveValue::Int(x) => Some(x);
    f32: LiveValue::Float(x) => Some(x), LiveValue::Int(x) => Some(x as f32);
    String: LiveValue::Text(x) => Some(x);
    [f32; 3]: LiveValue::Vec3(x) => Some(x);
    Entity: LiveValue::Entity(x) => Some(Entity(x));
}

/// An index alone is a player.
impl FromLive for Player {
    fn from_live(value: LiveValue) -> Option<Self> {
        match value {
            LiveValue::Entity(x @ 1..=32) => Some(Self::new((x - 1) as u8)),
            _ => None,
        }
    }
}

impl FromLive for () {
    fn from_live(_: LiveValue) -> Option<Self> {
        Some(())
    }
}

impl FromLive for LiveValue {
    fn from_live(value: LiveValue) -> Option<Self> {
        Some(value)
    }
}

impl<T: FromLive> FromLive for Option<T> {
    fn from_live(value: LiveValue) -> Option<Self> {
        match value {
            LiveValue::None => Some(None),
            value => T::from_live(value).map(Some),
        }
    }
}

impl<T: FromLive> FromLive for Vec<T> {
    fn from_live(value: LiveValue) -> Option<Self> {
        match value {
            LiveValue::List(all) => all.into_iter().map(T::from_live).collect(),
            _ => None,
        }
    }
}

/// The bytes of the arguments, for `live_call`.
pub fn encode(args: &[LiveValue]) -> Vec<u8> {
    let mut out = Vec::new();
    args.iter().for_each(|x| x.encode(&mut out));
    out
}

/// What `live_result` wrote: the answer, or the text of an error.
pub fn decode(ok: bool, bytes: &[u8]) -> Answer<LiveValue> {
    if !ok {
        return Err(String::from_utf8_lossy(bytes).into_owned());
    }
    let value = LiveValue::decode_all(bytes).and_then(|mut all| all.pop());
    value.ok_or_else(|| "the answer cannot be read".to_string())
}
