//! What tools for plugin authors look up: textures, who made an entity, how long plugins take.

use cs_mod_api::LiveValue;

use super::entities::Entity;
use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;

/// The texture that the line from `start` to `end` meets, as the map calls it: of the world, or of
/// `entity` if that has a brush model.
pub fn trace_texture(
    host: &mut impl HostBridge,
    start: [f32; 3],
    end: [f32; 3],
    entity: Option<Entity>,
) -> Answer<Option<String>> {
    let entity = entity.map_or(LiveValue::None, LiveValue::from);
    ask(host, "trace_texture", &[start.into(), end.into(), entity])
}

impl Entity {
    /// The plugin that made it; `None` for what is of the map or of the game.
    pub fn maker(self, host: &mut impl HostBridge) -> Answer<Option<String>> {
        ask(host, "ent_maker", &[self.into()])
    }
}

/// The calls of one plugin for one reason in the last whole second.
#[derive(Debug, Clone, PartialEq)]
pub struct CallTime {
    pub plugin: String,
    /// The name of the hook, `timer`, `command`, `menu`; of an AMXX plugin the public function.
    pub what: String,
    pub calls: i32,
    /// Milliseconds for each frame, without what other plugins did meanwhile.
    pub ms: f32,
    /// Milliseconds of the longest call.
    pub worst: f32,
}

impl FromLive for CallTime {
    fn from_live(value: LiveValue) -> Option<Self> {
        let row = Vec::<LiveValue>::from_live(value)?;
        let [plugin, what, calls, ms, worst] = <[LiveValue; 5]>::try_from(row).ok()?;
        Some(Self {
            plugin: String::from_live(plugin)?,
            what: String::from_live(what)?,
            calls: i32::from_live(calls)?,
            ms: f32::from_live(ms)?,
            worst: f32::from_live(worst)?,
        })
    }
}

/// How long the plugins take, the most expensive call first. The server measures from the first
/// question on, so the answer is `None` for a second, and stops 5 seconds after the last one.
pub fn call_times(host: &mut impl HostBridge) -> Answer<Option<Vec<CallTime>>> {
    ask(host, "call_times", &[])
}
