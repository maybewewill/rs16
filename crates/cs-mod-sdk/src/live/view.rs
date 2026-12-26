//! What a player looks through.

use cs_mod_api::LiveValue;

use super::{Answer, Entity, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// Where a camera of the server is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Camera {
    Behind,
    /// Close, over the left shoulder.
    Left,
    Above,
}

/// The entity the player looks through; its own, if there is no other.
pub fn entity(host: &mut impl HostBridge, player: Player) -> Answer<Entity> {
    ask(host, "view_get", &[player.into()])
}

/// The player looks through this entity, which needs a model, until it is gone.
pub fn attach(host: &mut impl HostBridge, player: Player, to: Entity) -> Answer<()> {
    ask(host, "view_set", &[player.into(), to.into()])
}

/// The player sees itself from outside. `false` if there is no room for one more entity.
pub fn camera(host: &mut impl HostBridge, player: Player, at: Camera) -> Answer<bool> {
    let at = match at {
        Camera::Behind => "behind",
        Camera::Left => "left",
        Camera::Above => "above",
    };
    ask(host, "view_camera", &[player.into(), at.into()])
}

/// Where the player looks: pitch (down is more), yaw and roll.
pub fn angles(host: &mut impl HostBridge, player: Player) -> Answer<[f32; 3]> {
    ask(host, "player_view_angles", &[player.into()])
}

/// The way the player looks, of length one.
pub fn look_dir(host: &mut impl HostBridge, player: Player) -> Answer<[f32; 3]> {
    ask(host, "player_look_dir", &[player.into()])
}

/// Through its own eyes again.
pub fn reset(host: &mut impl HostBridge, player: Player) -> Answer<()> {
    ask(host, "view_set", &[player.into(), LiveValue::None])
}
