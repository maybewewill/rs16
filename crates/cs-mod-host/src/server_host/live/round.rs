//! The round and the map. All of it is read only, so it needs no permission.

use cs_game::rules::WinStatus;

use super::*;

pub(super) fn is_read(name: &str) -> bool {
    FUNCTIONS.iter().any(|f| f.0 == name)
}

macro_rules! round_fn {
    ($live:literal, |$c:ident| $body:expr) => {
        ($live, Permission::Entities, Live, |$c| $body)
    };
}

/// A read of the game rules; nothing without a game.
macro_rules! rule {
    ($live:literal, |$g:ident, $now:ident| $value:expr) => {
        round_fn!($live, |c| {
            let $now = c.eng.time();
            Ok(match c.game.as_deref() {
                Some($g) => $value,
                None => LiveValue::None,
            })
        })
    };
}

pub(super) const FUNCTIONS: &[Function] = &[
    // As `get_timeleft`: seconds until `mp_timelimit` ends the map, 0 without a limit.
    round_fn!("map_time_left", |c| {
        Ok(match c.game.as_deref() {
            Some(g) => LiveValue::Int(g.rules.time_left(c.eng).into()),
            None => LiveValue::None,
        })
    }),
    round_fn!("map_objectives", |c| {
        Ok(LiveValue::Int(cs_amxx::map_objectives(c.eng).into()))
    }),
    rule!("round_time_left", |g, now| {
        LiveValue::Float(g.rules.round_remaining(now).max(0.0) as f32)
    }),
    rule!("round_freeze", |g, _now| {
        LiveValue::Int(g.rules.is_freeze_period().into())
    }),
    rule!("round_number", |g, _now| {
        LiveValue::Int(i64::from(g.rules.total_rounds_played()) + 1)
    }),
    rule!("round_ct_score", |g, _now| LiveValue::Int(
        g.num_ct_wins.into()
    )),
    rule!("round_t_score", |g, _now| {
        LiveValue::Int(g.num_terrorist_wins.into())
    }),
    // The numbers of the `round_end` hook; nothing while the round is played.
    rule!("round_winner", |g, _now| match g.rules.win_status() {
        WinStatus::None => LiveValue::None,
        WinStatus::Terrorists => LiveValue::Int(1),
        WinStatus::Cts => LiveValue::Int(2),
        WinStatus::Draw => LiveValue::Int(0),
    }),
    round_fn!("round_bomb", |c| { Ok(c.bomb_state()) }),
];

/// `CSW_C4`.
const C4: u32 = 6;

impl Call<'_, '_> {
    /// Where the bomb of this round is; nothing when there is none.
    fn bomb_state(&mut self) -> LiveValue {
        let Some(g) = self.game.as_deref() else {
            return LiveValue::None;
        };
        let playing: Vec<u8> = (0..self.eng.max_clients())
            .filter(|s| g.players.get(usize::from(*s)).is_some_and(Option::is_some))
            .collect();
        let (defused, exploded, dropped) = (
            g.rules.bomb_defused,
            g.rules.target_bombed,
            g.rules.bomb_dropped,
        );
        let carried = playing.iter().any(|s| self.carries(*s) & (1 << C4) != 0);
        let planted =
            !defused && !exploded && self.eng.entity_ids().into_iter().any(|id| self.is_c4(id));
        let state = match () {
            () if defused => "defused",
            () if exploded => "exploded",
            () if planted => "planted",
            () if dropped => "dropped",
            () if carried => "carried",
            () => return LiveValue::None,
        };
        LiveValue::Text(state.to_string())
    }
}
