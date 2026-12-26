//! The lines the game writes to the server's log (`UTIL_LogPrintf`, `mp.dll:0x100b8a80`), with the
//! texts of the original. Nothing is put together while nobody reads the log.
//!
//! Left out: the lines of the career mode.

use cs_engine::EngineApi;

use crate::GameState;
use crate::player::{DEAD_NO, Team};
use crate::teams;

/// `GetTeam` (`mp.dll:0x10088050`): the team as a line names it, nothing for no team.
fn team_word(team: Team) -> &'static str {
    match team {
        Team::Unassigned => "",
        _ => teams::team_name(team),
    }
}

/// `"name<userid><id><TEAM>"` of the player of `slot`, as one of `team`.
fn player_of(eng: &EngineApi<'_>, slot: u8, team: Team) -> String {
    let name = teams::player_name(eng, slot);
    named(eng, slot, team, &name)
}

fn named(eng: &EngineApi<'_>, slot: u8, team: Team, name: &str) -> String {
    let (id, auth) = (eng.client_userid(slot), eng.client_auth_id(slot));
    format!("\"{name}<{id}><{auth}><{}>\"", team_word(team))
}

/// [`player_of`] its own team.
pub(crate) fn player(g: &GameState, eng: &EngineApi<'_>, slot: u8) -> String {
    let p = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    player_of(eng, slot, p.map_or(Team::Unassigned, |p| p.team))
}

/// `"player" <what>`.
pub(crate) fn about(g: &GameState, eng: &mut EngineApi<'_>, slot: u8, what: &str) {
    if eng.log_wanted() {
        let line = format!("{} {what}", player(g, eng, slot));
        eng.log_print(&line);
    }
}

/// `"player" triggered "event"`.
pub(crate) fn triggered(g: &GameState, eng: &mut EngineApi<'_>, slot: u8, event: &str) {
    if eng.log_wanted() {
        about(g, eng, slot, &format!("triggered \"{event}\""));
    }
}

/// `World triggered "event"`.
pub(crate) fn world(eng: &mut EngineApi<'_>, event: &str) {
    if eng.log_wanted() {
        eng.log_print(&format!("World triggered \"{event}\""));
    }
}

/// The lines of `EndRoundMessage`: who ended the round and how, with the rounds won, then the end
/// of the round. A round nobody won is ended by the world.
pub(crate) fn round_end(
    g: &GameState,
    eng: &mut EngineApi<'_>,
    winner: Option<Team>,
    sentence: &str,
) {
    if !eng.log_wanted() {
        return;
    }
    let who = winner.map_or("World".to_string(), |t| {
        format!("Team \"{}\"", team_word(t))
    });
    let event = sentence.trim_start_matches('#');
    let (ct, t) = (g.num_ct_wins, g.num_terrorist_wins);
    eng.log_print(&format!(
        "{who} triggered \"{event}\" (CT \"{ct}\") (T \"{t}\")"
    ));
    world(eng, "Round_End");
}

/// The rounds and the players of both teams, at a restart and at the end of the match.
pub(crate) fn scores(g: &GameState, eng: &mut EngineApi<'_>) {
    if !eng.log_wanted() {
        return;
    }
    let (ct, t) = (g.rules.num_ct, g.rules.num_terrorist);
    for (team, wins, players) in [
        ("CT", g.num_ct_wins, ct),
        ("TERRORIST", g.num_terrorist_wins, t),
    ] {
        eng.log_print(&format!(
            "Team \"{team}\" scored \"{}\" with \"{players}\" players",
            wins as i16
        ));
    }
}

/// The line of `DeathNotice` (`mp.dll:0x10087350`). `killer` is the slot of a killer that is a
/// player.
pub(crate) fn killed(
    g: &GameState,
    eng: &mut EngineApi<'_>,
    victim: u8,
    killer: Option<usize>,
    weapon: &str,
) {
    if !eng.log_wanted() {
        return;
    }
    let who = player(g, eng, victim);
    eng.log_print(&match killer {
        Some(k) if k == usize::from(victim) => {
            format!("{who} committed suicide with \"{weapon}\"")
        }
        Some(k) => {
            let killer = player(g, eng, k as u8);
            format!("{killer} killed {who} with \"{weapon}\"")
        }
        None => format!("{who} committed suicide with \"{weapon}\" (world)"),
    });
}

/// What `LogAttack` tells of a hit.
pub(crate) struct Hit {
    pub(crate) teammate: bool,
    pub(crate) damage: i32,
    /// Armor points lost, and what is left.
    pub(crate) armor_lost: i32,
    pub(crate) armor: i32,
    /// The health after the hit, below zero for a death.
    pub(crate) health: i32,
}

/// Whether `mp_logdetail` asks for the hits on teammates (2) or on enemies (1).
pub(crate) fn hits_wanted(eng: &EngineApi<'_>, teammate: bool) -> bool {
    let bit = if teammate { 2 } else { 1 };
    eng.log_wanted() && eng.cvar_f32("mp_logdetail") as i32 & bit != 0
}

/// `LogAttack` (`mp.dll:0x1009a440`).
pub(crate) fn attacked(
    g: &GameState,
    eng: &mut EngineApi<'_>,
    attacker: u8,
    victim: u8,
    weapon: &str,
    hit: &Hit,
) {
    if !hits_wanted(eng, hit.teammate) {
        return;
    }
    let (who, whom) = (player(g, eng, attacker), player(g, eng, victim));
    eng.log_print(&format!(
        "{who} attacked {whom} with \"{weapon}\" (damage \"{}\") (damage_armor \"{}\") \
         (health \"{}\") (armor \"{}\")",
        hit.damage, hit.armor_lost, hit.health, hit.armor
    ));
}

/// A player of the team `old` joined its team now; `auto` when the rules put it there.
pub(crate) fn joined(g: &GameState, eng: &mut EngineApi<'_>, slot: u8, old: Team, auto: bool) {
    let p = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    if let Some(p) = p.filter(|_| eng.log_wanted()) {
        let auto = if auto { " (auto)" } else { "" };
        let line = format!(
            "{} joined team \"{}\"{auto}",
            player_of(eng, slot, old),
            team_word(p.team)
        );
        eng.log_print(&line);
    }
}

/// The player that was called `old` has the name `new`.
pub(crate) fn renamed(g: &GameState, eng: &mut EngineApi<'_>, slot: u8, old: &str, new: &str) {
    let p = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    if let Some(p) = p.filter(|_| eng.log_wanted()) {
        let line = format!(
            "{} changed name to \"{new}\"",
            named(eng, slot, p.team, old)
        );
        eng.log_print(&line);
    }
}

/// The end of `Host_Say`: a line of the chat, with `mp_logmessages`. As in the original the quotes
/// in it stay as they are.
pub(crate) fn said(g: &GameState, eng: &mut EngineApi<'_>, slot: u8, team_only: bool, text: &str) {
    if !eng.log_wanted() || eng.cvar_f32("mp_logmessages") == 0.0 {
        return;
    }
    let p = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    let watching = p.is_some_and(|p| p.team == Team::Spectator);
    let body = eng.ent(eng.client_edict(slot));
    let dead = !watching && body.is_none_or(|v| v.deadflag != DEAD_NO);
    let (how, dead) = (
        if team_only { "say_team" } else { "say" },
        if dead { " (dead)" } else { "" },
    );
    about(g, eng, slot, &format!("{how} \"{text}\"{dead}"));
}
