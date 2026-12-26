//! The round and the map.

use super::{Answer, ask};
use crate::HostBridge;

/// The round being played; every method asks the server.
#[derive(Debug, Clone, Copy)]
pub struct Round;

impl Round {
    /// Seconds left on the round clock.
    pub fn time_left(self, host: &mut impl HostBridge) -> Answer<f32> {
        ask(host, "round_time_left", &[])
    }

    pub fn freeze(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "round_freeze", &[])
    }

    /// 1 in the first round.
    pub fn number(self, host: &mut impl HostBridge) -> Answer<i32> {
        ask(host, "round_number", &[])
    }

    pub fn ct_score(self, host: &mut impl HostBridge) -> Answer<i32> {
        ask(host, "round_ct_score", &[])
    }

    pub fn t_score(self, host: &mut impl HostBridge) -> Answer<i32> {
        ask(host, "round_t_score", &[])
    }

    /// 1 terrorists, 2 counter-terrorists, 0 draw; `None` while the round is played.
    pub fn winner(self, host: &mut impl HostBridge) -> Answer<Option<i32>> {
        ask(host, "round_winner", &[])
    }

    /// `carried`, `dropped`, `planted`, `defused` or `exploded`; `None` without a bomb.
    pub fn bomb(self, host: &mut impl HostBridge) -> Answer<Option<String>> {
        ask(host, "round_bomb", &[])
    }

    /// Ends the round: 1 terrorists, 2 counter-terrorists, 0 draw. Everybody reads the text in the
    /// middle. False when the round is over already or a plugin does not let it end. While a
    /// `GameMode` runs use its `win`: this does nothing then.
    pub fn end(self, host: &mut impl HostBridge, winner: i32, text: &str) -> Answer<bool> {
        ask(host, "end_round", &[winner.into(), text.into()])
    }
}

/// Seconds until `mp_timelimit` ends the map; 0 without a limit.
pub fn time_left(host: &mut impl HostBridge) -> Answer<i32> {
    ask(host, "map_time_left", &[])
}

/// What the map has to do: 1 bomb, 2 hostages, 4 VIP, 8 escape.
pub fn map_objectives(host: &mut impl HostBridge) -> Answer<i32> {
    ask(host, "map_objectives", &[])
}
