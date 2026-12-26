//! Which parts of whom the shots of a player may hit. Parts are hit groups: 0 the rest, 1 head,
//! 2 chest, 3 stomach, 4 left arm, 5 right arm, 6 left leg, 7 right leg. The rules of an attacker
//! end when they leave.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// `parts` `None` is every part, and without an attacker or a target it goes for every player who is
/// there now, not for those who join later. A shot that meets a closed part ends there.
pub fn let_hit(
    host: &mut impl HostBridge,
    parts: Option<&[u8]>,
    attacker: Option<Player>,
    target: Option<Player>,
) -> Answer<()> {
    let list = |parts: &[u8]| LiveValue::List(parts.iter().map(|&p| p.into()).collect());
    let one = |player: Option<Player>| player.map_or(LiveValue::None, Into::into);
    let parts = parts.map_or(LiveValue::None, list);
    ask(host, "hits_let", &[parts, one(attacker), one(target)])
}

/// The parts of `target` that shots of `attacker` hit.
pub fn can_hit(host: &mut impl HostBridge, attacker: Player, target: Player) -> Answer<Vec<i32>> {
    ask(host, "hits_allowed", &[attacker.into(), target.into()])
}
