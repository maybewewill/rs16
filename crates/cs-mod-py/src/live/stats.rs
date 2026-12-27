//! What each player did on the map and in the round.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    player: &[
        Method("stats", "player_stats", &["weapon?", "round?"], stats),
        Method("stats_against", "player_stats_against", &["other?"], stats),
        Method("stats_from", "player_stats_from", &["other?"], stats),
        Method("reset_stats", "player_stats_reset", &[], from_live),
    ],
    ..Topic::EMPTY
};

fn stats(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let names = [
        "kills",
        "deaths",
        "headshots",
        "teamkills",
        "shots",
        "hits",
        "damage",
        "body",
        "weapon",
    ];
    record(vm, "Stats", &names, value)
}
