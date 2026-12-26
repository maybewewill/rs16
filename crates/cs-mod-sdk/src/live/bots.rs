//! Orders for bots. Under every order a bot still shoots at the enemies it sees. An order ends with
//! [`Player::bot_free`], with the bot's death, with the round, and when the player it is about is
//! dead or gone. `false`: the bot cannot, for it is dead or no way leads there.

use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

impl Player {
    /// Goes there and stays.
    pub fn bot_go(self, host: &mut impl HostBridge, pos: [f32; 3]) -> Answer<bool> {
        ask(host, "bot_go", &[self.into(), pos.into()])
    }

    /// Watches from there, or from where it is; no noise lures it away.
    pub fn bot_hold(self, host: &mut impl HostBridge, pos: Option<[f32; 3]>) -> Answer<bool> {
        let pos = pos.map_or(cs_mod_api::LiveValue::None, Into::into);
        ask(host, "bot_hold", &[self.into(), pos])
    }

    /// Goes after this player of the other team until they are dead.
    pub fn bot_attack(self, host: &mut impl HostBridge, target: Player) -> Answer<bool> {
        ask(host, "bot_attack", &[self.into(), target.into()])
    }

    pub fn bot_follow(self, host: &mut impl HostBridge, leader: Player) -> Answer<bool> {
        ask(host, "bot_follow", &[self.into(), leader.into()])
    }

    /// The bot thinks for itself again; whether it had an order.
    pub fn bot_free(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "bot_free", &[self.into()])
    }

    /// Buys by the name of a buy command (`ak47`, `vesthelm`, `hegren`), with the bot's money and
    /// in its buy zone, and the bot buys nothing itself this round. Whether it paid.
    pub fn bot_buy(self, host: &mut impl HostBridge, item: &str) -> Answer<bool> {
        ask(host, "bot_buy", &[self.into(), item.into()])
    }

    /// What the bot is doing, in one word (the guide has them all); `None` for a human.
    pub fn bot_task(self, host: &mut impl HostBridge) -> Answer<Option<String>> {
        ask(host, "bot_task", &[self.into()])
    }
}
