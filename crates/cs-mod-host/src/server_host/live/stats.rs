//! What each player did on the map and in the round, by weapon and by opponent.

use cs_amxx::csx::Counts;

use super::*;

/// Reading needs no permission, as with the frags of a player.
pub(super) fn is_read(name: &str) -> bool {
    READS.iter().any(|f| f.0 == name)
}

pub(super) const READS: &[Function] = &[
    ("player_stats", Permission::Entities, Live, |c| {
        c.player_stats()
    }),
    ("player_stats_against", Permission::Entities, Live, |c| {
        c.stats_of_two(|stats, id, other| stats.against(id, other))
    }),
    ("player_stats_from", Permission::Entities, Live, |c| {
        c.stats_of_two(|stats, id, other| stats.by_attacker(id, other))
    }),
];

pub(super) const FUNCTIONS: &[Function] =
    &[("player_stats_reset", Permission::Entities, Live, |c| {
        let id = usize::from(c.known_player(0)?) + 1;
        let mut core = c.core.lock().unwrap_or_else(|e| e.into_inner());
        core.tracks.stats.joined(id);
        Ok(LiveValue::None)
    })];

/// Kills, deaths, headshots, kills of the own team, shots, hits, damage, the hits by place, and the
/// weapon used last or 0.
fn counts(counts: Counts, weapon: usize) -> LiveValue {
    let Counts {
        kills,
        deaths,
        headshots,
        teamkills,
        shots,
        hits,
        damage,
        body,
    } = counts;
    let int = |x: i32| LiveValue::Int(x.into());
    let all = [kills, deaths, headshots, teamkills, shots, hits, damage];
    let mut all: Vec<LiveValue> = all.map(int).into();
    all.push(LiveValue::List(body.map(int).into()));
    all.push(LiveValue::Int(weapon as i64));
    LiveValue::List(all)
}

impl Call<'_, '_> {
    /// `player_stats(player, weapon, round)`: with one weapon or all, on the map or since the last
    /// spawn.
    fn player_stats(&mut self) -> Answer {
        let id = usize::from(self.known_player(0)?) + 1;
        let weapon = match self.arg(1) {
            LiveValue::None => 0,
            _ => usize::from(self.weapon_id(1)?),
        };
        let round = !matches!(self.arg(2), LiveValue::None | LiveValue::Int(0));
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        Ok(counts(
            core.tracks.stats.with_weapon(id, weapon, round),
            weapon,
        ))
    }

    fn stats_of_two(
        &mut self,
        read: impl Fn(&cs_amxx::csx::MapStats, usize, usize) -> (Counts, usize),
    ) -> Answer {
        let id = usize::from(self.known_player(0)?) + 1;
        let other = match self.arg(1) {
            LiveValue::None => 0,
            _ => usize::from(self.known_player(1)?) + 1,
        };
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let (all, weapon) = read(&core.tracks.stats, id, other);
        Ok(counts(all, weapon))
    }
}

/// Fewer rounds in the same weapon are a shot. Once in a frame, as for AMXX plugins.
pub(in super::super) fn count_shots(
    core: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &EngineApi<'_>,
) {
    let lock = || core.lock().unwrap_or_else(|e| e.into_inner());
    let Some(game) = game.filter(|_| !lock().mods.is_empty()) else {
        return;
    };
    let hooks = GameStateAmxxHooks(game);
    let slots = (0..eng.max_clients()).filter(|slot| eng.is_client_active(*slot));
    let held: Vec<_> = slots
        .map(|slot| (slot, hooks.get_active_weapon(slot)))
        .collect();
    let stats = &mut lock().tracks.stats;
    for (slot, (weapon, clip, _)) in held {
        stats.weapon(usize::from(slot) + 1, weapon, clip);
    }
    stats.frame(eng.time());
}
