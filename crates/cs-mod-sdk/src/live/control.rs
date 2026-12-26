//! Buttons that a module takes from a player and gets itself, and what a player does not see.

use super::{Answer, Entity, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

impl Player {
    /// Takes these buttons (bits as in `IN_ATTACK`) from the player before the game sees them;
    /// 0 gives them back. The player's own client does not know, so take attack, use and reload;
    /// one whose jump, duck or walking keys are taken is pulled back all the time.
    pub fn take_buttons(self, host: &mut impl HostBridge, buttons: u16) -> Answer<()> {
        ask(
            host,
            "take_buttons",
            &[self.into(), i32::from(buttons).into()],
        )
    }

    /// Of the taken buttons those that are down, and those pressed since the last question.
    pub fn taken_buttons(self, host: &mut impl HostBridge) -> Answer<(u16, u16)> {
        let both: Vec<i32> = ask(host, "taken_buttons", &[self.into()])?;
        match both.as_slice() {
            &[held, pressed] => Ok((held as u16, pressed as u16)),
            _ => Err("`taken_buttons` answered with something else".to_string()),
        }
    }

    /// Whether the player is told of the entity; see [`set_sees`](Self::set_sees).
    pub fn sees(self, host: &mut impl HostBridge, entity: Entity) -> Answer<bool> {
        ask(host, "sees", &[self.into(), entity.into()])
    }

    /// Hides an entity from this player alone, with its sounds and shots, or shows it again.
    pub fn set_sees(self, host: &mut impl HostBridge, entity: Entity, sees: bool) -> Answer<bool> {
        ask(host, "set_sees", &[self.into(), entity.into(), sees.into()])
    }

    /// The player, alive or dead, leaves the body and flies about freely from there until the next
    /// spawn. With `keys` jump and attack change the view as they do for the dead.
    pub fn observe(
        self,
        host: &mut impl HostBridge,
        origin: [f32; 3],
        angles: [f32; 3],
        keys: bool,
    ) -> Answer<bool> {
        let args = [self.into(), origin.into(), angles.into(), keys.into()];
        ask(host, "observe", &args)
    }
}
