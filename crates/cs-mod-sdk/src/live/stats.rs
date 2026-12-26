//! What each player did on the map and in the round, by weapon and by opponent.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub kills: i32,
    pub deaths: i32,
    pub headshots: i32,
    /// Kills of the own team.
    pub teamkills: i32,
    pub shots: i32,
    pub hits: i32,
    pub damage: i32,
    /// Hits by place: anywhere, head, chest, stomach, left arm, right arm, left leg, right leg.
    pub body: [i32; 8],
    /// The weapon asked for, or the one used last; 0 for none.
    pub weapon: i32,
}

impl FromLive for Stats {
    fn from_live(value: LiveValue) -> Option<Self> {
        let mut all = Vec::<LiveValue>::from_live(value)?.into_iter();
        let mut next = || i32::from_live(all.next()?);
        Some(Self {
            kills: next()?,
            deaths: next()?,
            headshots: next()?,
            teamkills: next()?,
            shots: next()?,
            hits: next()?,
            damage: next()?,
            body: Vec::<i32>::from_live(all.next()?)?.try_into().ok()?,
            weapon: i32::from_live(all.next()?)?,
        })
    }
}

fn player(who: Option<Player>) -> LiveValue {
    who.map_or(LiveValue::None, LiveValue::from)
}

impl Player {
    /// With one weapon or all, on the map or, with `round`, since the last spawn.
    pub fn stats(
        self,
        host: &mut impl HostBridge,
        weapon: Option<i32>,
        round: bool,
    ) -> Answer<Stats> {
        let weapon = weapon.map_or(LiveValue::None, LiveValue::from);
        ask(host, "player_stats", &[self.into(), weapon, round.into()])
    }

    /// What this player did to the other, or to all, since its last spawn.
    pub fn stats_against(self, host: &mut impl HostBridge, other: Option<Player>) -> Answer<Stats> {
        ask(host, "player_stats_against", &[self.into(), player(other)])
    }

    /// What the other, or all, did to this player since its last spawn.
    pub fn stats_from(self, host: &mut impl HostBridge, other: Option<Player>) -> Answer<Stats> {
        ask(host, "player_stats_from", &[self.into(), player(other)])
    }

    /// All its numbers start at 0 again, for every plugin but those of AMXX.
    pub fn reset_stats(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "player_stats_reset", &[self.into()])
    }
}
