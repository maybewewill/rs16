//! Calls the server answers in the middle of a callback, one file per topic. They all go through
//! [`HostBridge::live`]: the name of a function of the server, its arguments, one value back.
//!
//! An `Err` has the reason in words: a permission the manifest does not list, a wrong argument, an
//! entity that is gone. While the module is loaded only few functions work (the guide names them);
//! they are done when the map starts and have no answer.

use cs_mod_api::LiveValue;

use crate::bridge::HostBridge;
use crate::player::Player;

pub mod acts;
pub mod bots;
pub mod call;
pub mod camera;
pub mod clients;
pub mod clock;
pub mod commands;
pub mod control;
pub mod custom;
pub mod cvars;
pub mod data;
pub mod entities;
pub mod events;
pub mod fields;
pub mod files;
pub mod hits;
pub mod huds;
pub mod items;
pub mod looking;
pub mod map;
pub mod messages;
pub mod modes;
pub mod open_menu;
pub mod past;
pub mod places;
pub mod player_class;
pub mod plugins;
pub mod props;
pub mod round;
pub mod server;
pub mod shop;
pub mod skins;
pub mod sounds;
pub mod stats;
pub mod tasks;
pub mod things;
pub mod vaults;
pub mod view;
pub mod voice;
pub mod weapons;
pub mod zones;

pub use call::Reply;
pub use camera::Camera;
pub use commands::{add_command, commands, find_target, show_activity};
pub use cvars::{Cvar, CvarInfo};
pub use data::PlayerData;
pub use entities::{
    Entity, Ignore, Trace, contents_at, redirect_bullet, set_entities, trace_hull, trace_line,
    trace_lines,
};
pub use huds::Hud;
pub use looking::{CallTime, call_times, trace_texture};
pub use messages::Message;
pub use modes::{GameMode, Side};
pub use open_menu::OpenMenu;
pub use past::Rewind;
pub use places::{
    Place, Spot, add_place, change_place, note_place, place, place_in_view, places, places_near,
    places_revision, remove_place, save_places, unsaved_places,
};
pub use player_class::PlayerClass;
pub use props::Prop;
pub use shop::{Currency, Item, Shop};
pub use skins::{Skin, Skins};
pub use sounds::Sound;
pub use tasks::{Plan, Scheduler, Task};
pub use zones::Zone;

pub type Answer<T> = Result<T, String>;

/// What an answer can be read as.
pub trait FromLive: Sized {
    fn from_live(value: LiveValue) -> Option<Self>;
}

/// Calls `name` and reads the answer as `T`.
pub fn ask<T: FromLive>(host: &mut impl HostBridge, name: &str, args: &[LiveValue]) -> Answer<T> {
    let value = host.live(name, args)?;
    T::from_live(value).ok_or_else(|| format!("`{name}` answered with something else"))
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
    let mut out = Vec::with_capacity(32 * args.len());
    args.iter().for_each(|x| x.encode(&mut out));
    out
}

/// The answer in what `live_result` wrote.
pub fn decode(mut bytes: &[u8]) -> Answer<LiveValue> {
    LiveValue::decode(&mut bytes).ok_or_else(unreadable)
}

pub(crate) fn unreadable() -> String {
    "the answer cannot be read".to_string()
}
