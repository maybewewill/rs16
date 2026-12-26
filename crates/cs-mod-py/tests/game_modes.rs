//! The game modes in `mods/gamemodes` as they are shipped, but for Zombie Plague, which has its
//! own file: how their rounds end, who can hurt whom, and what only admins may do.

mod bench;
mod plain;

use std::path::Path;

use cs_assets::bsp::Entity;
use cs_engine::{ServerAssets, ServerMap};
use cs_game::player::Team;
use cs_game::rules::WinStatus;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;
use plain::Bench;

const CSDM: &str = "mods/gamemodes/csdm";
const GUNGAME: &str = "mods/gamemodes/gungame";
const ARENAS: &str = "mods/gamemodes/multi_1v1.py";
const ZOMBIES: &str = "mods/gamemodes/zombies.py";
const PLAGUE: &str = "mods/gamemodes/zombie_plague";
const T: u8 = 1;
const CT: u8 = 2;
const ONLY_ADMINS: &str = "This is only for admins";

/// What the test does with the players; they have the numbers of their slots.
const HAND: &str = r#"
from cs16 import mod

@mod.info(id="hand", version="1", permissions=["entities", "messages", "commands"])
def _meta():
    pass

# Who is hurt, and by whom.
@mod.chat_command("/hurt")
def hurt(player, args):
    victim, by, much = [int(word) for word in args.split()]
    mod.player(victim).damage(float(much), mod.player(by))

@mod.chat_command("/health")
def health(player, args):
    player.chat(f"health {mod.player(int(args)).health:.0f} ")

@mod.chat_command("/end")
def end(player, args):
    player.chat(f"ended {mod.end_round(int(args), 'Enough')}")
"#;

/// A map for the bomb: on a map without a task the game does not end a round when its time is up.
fn map() -> ServerMap {
    let mut map = bench::walls();
    let place = |k: &str, v: &str| (k.to_string(), v.to_string());
    map.entities.push(Entity {
        properties: vec![
            place("classname", "func_bomb_target"),
            place("origin", "0 0 0"),
        ],
    });
    map
}

/// A server with the mode, and players in these teams. The first player is an admin.
fn server(mode: &str, teams: &[u8]) -> Bench {
    server_on(map(), mode, teams)
}

fn server_on(map: ServerMap, mode: &str, teams: &[u8]) -> Bench {
    let configs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    server_with(&configs, map, mode, teams)
}

fn server_with(configs: &Path, map: ServerMap, mode: &str, teams: &[u8]) -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("hand", "hand.py", HAND, None)
        .unwrap();
    let files = ServerAssets::default();
    let mut b = Bench::on_map(host, &[mode], files, map, configs);
    for line in ["mp_freezetime 0", "mp_friendlyfire 1", "mp_roundtime 1"] {
        let _ = b.server.console_command(line);
    }
    for (n, team) in teams.iter().enumerate() {
        b.join(["Admin", "One", "Two", "Three", "Four"][n], *team, false);
    }
    b.run(8.0);
    assert_eq!(wins(&b), (WinStatus::None, 0, 0));
    b
}

fn wins(b: &Bench) -> (WinStatus, u32, u32) {
    let game = b.server.game().inner.state();
    let (t, ct) = (game.num_terrorist_wins, game.num_ct_wins);
    (game.rules.win_status(), t as u32, ct as u32)
}

fn goes_on(b: &Bench) -> bool {
    wins(b).0 == WinStatus::None
}

/// The team of a player who lives.
fn team(b: &Bench, slot: u8) -> Option<Team> {
    let game = b.server.game().inner.state();
    let p = game.players[usize::from(slot)].as_ref()?;
    p.alive.then_some(p.team)
}

fn lives(b: &Bench, slot: u8) -> bool {
    team(b, slot).is_some()
}

fn health(b: &mut Bench, slot: u8) -> i32 {
    b.expect(0, &format!("say /health {slot}"), "chat", "health ");
    let line = lines(b, 0, "health ")[0];
    let words = line.split("health ").nth(1).unwrap();
    words.split(' ').next().unwrap().parse().unwrap()
}

/// What the player has read with this text in it.
fn lines<'a>(b: &'a Bench, who: usize, text: &str) -> Vec<&'a str> {
    let seen = b.players[who].seen.iter().map(String::as_str);
    seen.filter(|l| l.contains(text)).collect()
}

fn hurt(b: &mut Bench, victim: u8, by: u8, much: u32) {
    b.send(0, &format!("say /hurt {victim} {by} {much}"));
    b.run(0.1);
}

fn wait(b: &mut Bench, seconds: u32, what: &str, done: impl Fn(&Bench) -> bool) {
    for _ in 0..seconds * 20 {
        if done(b) {
            return;
        }
        b.run(0.05);
    }
    panic!("not within {seconds} seconds: {what}, {:?}", wins(b));
}

/// The dead come back, so the round goes on; it ends when its time is over.
fn a_death_does_not_end_the_round(mode: &str) {
    let mut b = server(mode, &[T, CT]);
    for _ in 0..3 {
        b.run(3.0);
        hurt(&mut b, 1, 0, 3000);
        assert!(!lives(&b, 1));
        assert!(goes_on(&b), "{mode}");
        wait(&mut b, 4, "they come back", |b| lives(b, 1));
        assert!(goes_on(&b), "{mode}");
    }
    wait(&mut b, 60, "the time is over", |b| !goes_on(b));
    // The next round is as the first.
    wait(&mut b, 10, "the next round", goes_on);
    b.run(3.0);
    let before = wins(&b);
    hurt(&mut b, 0, 1, 3000);
    b.run(0.2);
    assert_eq!(wins(&b), before);
}

/// Without players the server waits, and with new ones it begins again.
fn who_comes_after_all_have_left_can_play(mode: &str) {
    let mut b = server(mode, &[T, CT]);
    hurt(&mut b, 1, 0, 3000);
    b.leave(1);
    b.leave(0);
    // The time of the round ends, too, but that is no point for the new ones.
    b.run(70.0);
    let one = b.join("Three", T, false) as u8 - 2;
    let other = b.join("Four", CT, false) as u8 - 2;
    b.run(8.0);
    assert!(lives(&b, one) && lives(&b, other), "{mode}");
    assert_eq!(wins(&b), (WinStatus::None, 0, 0), "{mode}");
    assert!(b.server.game().inner.state().rules.game_started());
}

/// The game lets nobody in who comes later than 20 seconds after the start of a round, and on a map
/// without a task no other round follows.
fn who_joins_late_plays_at_once(mode: &str) {
    let mut b = server_on(bench::walls(), mode, &[T, CT]);
    b.run(20.0);
    let late = b.join("Two", CT, false) as u8;
    wait(&mut b, 4, "the late one plays", |b| lives(b, late));
    let _ = b.server.console_command("bot_add_t");
    wait(&mut b, 4, "the late bot plays", |b| lives(b, 3));
    assert!(goes_on(&b), "{mode}");
}

/// Who watches can play, as often as they like: the game would let them change their team only once
/// in a round.
fn spectators_can_play(mode: &str) {
    let mut b = server_on(bench::walls(), mode, &[T, CT, 0]);
    b.send(2, "jointeam 6");
    b.run(20.0);
    for team in [2, 1, 2] {
        assert!(!lives(&b, 2));
        b.send(2, &format!("jointeam {team}"));
        b.send(2, "joinclass 1");
        wait(&mut b, 4, "the spectator plays", |b| lives(b, 2));
        b.run(3.0);
        hurt(&mut b, 2, 0, 3000);
        b.send(2, "jointeam 6");
        b.run(4.0);
    }
    assert!(goes_on(&b), "{mode}");
}

/// The dead come back with the plugin, whose timers are new.
fn a_reload_leaves_nobody_dead(mode: &str) {
    let mut b = server_on(bench::walls(), mode, &[T, CT]);
    hurt(&mut b, 1, 0, 3000);
    let name = mode.rsplit('/').next().unwrap();
    let _ = b.server.console_command(&format!("mod_reload {name}"));
    assert!(!lives(&b, 1));
    wait(&mut b, 4, "they come back", |b| lives(b, 1));
    assert!(goes_on(&b), "{mode}");
}

/// Somebody who still looks at the menu of the looks is not in the game yet.
fn who_reads_a_menu_changes_nothing(mode: &str) {
    let mut b = server(mode, &[T, CT, 0]);
    b.send(2, "jointeam 2");
    b.run(20.0);
    assert!(!lives(&b, 2) && goes_on(&b), "{mode}");
    hurt(&mut b, 1, 0, 3000);
    assert!(goes_on(&b), "{mode}");
    wait(&mut b, 4, "they come back", |b| lives(b, 1));
    assert!(!lives(&b, 2));
    b.send(2, "joinclass 1");
    wait(&mut b, 4, "who has chosen plays", |b| lives(b, 2));
    assert!(goes_on(&b), "{mode}");
}

/// Only a dead team is held back: the bomb wins, whoever is dead.
fn the_bomb_ends_the_round(mode: &str) {
    for (dead, by, won) in [
        (0, 1, WinStatus::Terrorists), // it goes off while the only terrorist is dead
        (1, 0, WinStatus::Cts),        // defused, and the only counter-terrorist has died
    ] {
        let mut b = server(mode, &[T, CT]);
        b.run(3.0);
        hurt(&mut b, dead, by, 3000);
        assert!(goes_on(&b) && !lives(&b, dead));
        let rules = &mut b.server.game_mut().inner.state_mut().rules;
        rules.target_bombed = won == WinStatus::Terrorists;
        rules.bomb_defused = won == WinStatus::Cts;
        // The next death: the game looks who has won.
        hurt(&mut b, by, dead, 3000);
        assert_eq!(wins(&b).0, won, "{mode}");
        wait(&mut b, 10, "the next round", goes_on);
    }
}

/// On a map without a task the game ends no round when its time is up. The map ends all the same.
fn the_map_ends_in_the_middle_of_a_round(mode: &str, teams: &[u8]) {
    let mut b = server_on(bench::walls(), mode, teams);
    let _ = b.server.console_command("mp_timelimit 0.5");
    hurt(&mut b, 1, 0, 3000);
    let over = |b: &Bench| b.server.game().inner.state().rules.game_over();
    assert!(goes_on(&b) && !over(&b));
    wait(&mut b, 40, "the end of the map", over);
}

#[test]
fn a_menu_changes_nothing_in_deathmatch() {
    who_reads_a_menu_changes_nothing(CSDM);
}

#[test]
fn a_menu_changes_nothing_in_gungame() {
    who_reads_a_menu_changes_nothing(GUNGAME);
}

#[test]
fn every_mode_lets_a_map_without_a_task_end() {
    the_map_ends_in_the_middle_of_a_round(CSDM, &[T, CT]);
    the_map_ends_in_the_middle_of_a_round(GUNGAME, &[T, CT]);
    the_map_ends_in_the_middle_of_a_round(ARENAS, &[T, CT, T, CT]);
}

#[test]
fn a_death_does_not_end_the_round_of_deathmatch() {
    a_death_does_not_end_the_round(CSDM);
}

#[test]
fn a_death_does_not_end_the_round_of_gungame() {
    a_death_does_not_end_the_round(GUNGAME);
}

#[test]
fn deathmatch_begins_again_with_new_players() {
    who_comes_after_all_have_left_can_play(CSDM);
}

#[test]
fn gungame_begins_again_with_new_players() {
    who_comes_after_all_have_left_can_play(GUNGAME);
}

#[test]
fn who_joins_deathmatch_late_plays() {
    who_joins_late_plays_at_once(CSDM);
}

#[test]
fn who_joins_gungame_late_plays() {
    who_joins_late_plays_at_once(GUNGAME);
}

#[test]
fn spectators_can_play_in_deathmatch() {
    spectators_can_play(CSDM);
}

#[test]
fn spectators_can_play_in_gungame() {
    spectators_can_play(GUNGAME);
}

#[test]
fn a_reload_of_deathmatch_leaves_nobody_dead() {
    a_reload_leaves_nobody_dead(CSDM);
}

#[test]
fn a_reload_of_gungame_leaves_nobody_dead() {
    a_reload_leaves_nobody_dead(GUNGAME);
}

#[test]
fn the_bomb_ends_the_round_of_deathmatch() {
    the_bomb_ends_the_round(CSDM);
}

#[test]
fn the_bomb_ends_the_round_of_gungame() {
    the_bomb_ends_the_round(GUNGAME);
}

/// Who fights whom, as (terrorist, counter-terrorist).
fn duels(b: &Bench) -> Vec<(u8, u8)> {
    // The first two of the ladder are in the first arena, and so on.
    let pairs = [(0, 1), (2, 3)].into_iter();
    let fight =
        |(t, ct): &(u8, u8)| team(b, *t) == Some(Team::Terrorist) && team(b, *ct) == Some(Team::Ct);
    pairs.filter(fight).collect()
}

#[test]
fn the_arenas_end_the_round_when_every_duel_is_decided() {
    let mut b = server(ARENAS, &[T, CT, T, CT]);
    assert_eq!(duels(&b), [(0, 1), (2, 3)]);
    // A terrorist wins in the first arena, a counter-terrorist in the second.
    hurt(&mut b, 1, 0, 3000);
    b.run(1.0);
    assert!(goes_on(&b));
    b.players.iter_mut().for_each(|p| p.seen.clear());
    hurt(&mut b, 2, 3, 3000);
    b.run(0.2);
    assert_eq!(wins(&b), (WinStatus::Draw, 0, 0));
    assert!(lives(&b, 0) && lives(&b, 3));
    let told = lines(&b, 1, "All duels are decided");
    assert_eq!(told.len(), 1, "{:?}", b.players[1].seen);
    b.players.iter_mut().for_each(|p| p.seen.clear());
    wait(&mut b, 10, "the next round", goes_on);
    b.run(1.0);
    assert!((0..4).all(|slot| lives(&b, slot)));
    // The two who died have a duel again as well.
    for who in 0..4 {
        assert!(!lines(&b, who, " vs ").is_empty(), "{who}");
    }
}

#[test]
fn who_leaves_loses_the_duel() {
    let mut b = server(ARENAS, &[T, CT, T, CT]);
    // A counter-terrorist wins in the first arena; in the second one goes away.
    hurt(&mut b, 0, 1, 3000);
    b.run(1.0);
    assert!(goes_on(&b));
    b.leave(3);
    b.run(0.2);
    assert_eq!(wins(&b), (WinStatus::Draw, 0, 0));
    assert!(lives(&b, 1) && lives(&b, 2));
}

/// Without a task on the map only the duels end a round, so none may wait for somebody who does not
/// fight.
#[test]
fn only_who_plays_has_a_duel() {
    let mut b = server(ARENAS, &[T, CT, 0]);
    b.join("Three", CT, false);
    let _ = b.server.console_command("mp_freezetime 6");
    // A new round, with one who still reads the menu of the teams.
    b.send(0, "say /end 0");
    wait(&mut b, 10, "the next round", goes_on);
    b.run(1.0);
    assert!(lives(&b, 0) && lives(&b, 1) && !lives(&b, 2) && lives(&b, 3));
    let fights = |b: &Bench, who| !lines(b, who, "vs").is_empty();
    assert!(!fights(&b, 2), "{:?}", b.players[2].seen);
    // Who goes to the spectators, which the game allows before the fight, has lost.
    let one = if fights(&b, 1) { 1 } else { 3 };
    b.send(one, "jointeam 6");
    b.run(0.2);
    assert!(!goes_on(&b));
    wait(&mut b, 10, "the next round", goes_on);
}

#[test]
fn the_time_ends_the_round_of_the_arenas_too() {
    let mut b = server(ARENAS, &[T, CT, T, CT]);
    hurt(&mut b, 1, 0, 3000);
    wait(&mut b, 70, "the time is over", |b| !goes_on(b));
}

/// On a map without a task the round may never end, so the duels cannot wait for the next one.
#[test]
fn a_reload_of_the_arenas_begins_new_duels() {
    let mut b = server_on(bench::walls(), ARENAS, &[T, CT, T, CT, T]);
    b.players.iter_mut().for_each(|p| p.seen.clear());
    let _ = b.server.console_command("mod_reload multi_1v1");
    b.run(4.0);
    assert_eq!(duels(&b), [(0, 1), (2, 3)]);
    for who in 0..4 {
        let told = lines(&b, who, "\u{1} Admin vs One").len();
        assert_eq!(told, usize::from(who < 2), "{:?}", b.players[who].seen);
    }
    hurt(&mut b, 1, 0, 40);
    assert!(health(&mut b, 1) < 100);
    // They are not begun again and again.
    b.run(8.0);
    assert!(health(&mut b, 1) < 100);
    hurt(&mut b, 1, 0, 3000);
    hurt(&mut b, 2, 3, 3000);
    assert!(!goes_on(&b));
    wait(&mut b, 10, "the next round", goes_on);
}

/// A game mode ends its rounds itself, with `mode.win`. An end it does not allow leaves no trace.
#[test]
fn nothing_is_counted_when_a_mode_goes_on() {
    for mode in [ZOMBIES, PLAGUE] {
        let mut b = server(mode, &[T, CT, T, CT, CT]);
        for winner in [1, 2, 0] {
            b.expect(0, &format!("say /end {winner}"), "chat", "ended False");
            assert_eq!(wins(&b), (WinStatus::None, 0, 0), "{mode}");
        }
        b.run(1.0);
        assert_eq!(wins(&b), (WinStatus::None, 0, 0), "{mode}");
        for player in &b.players {
            assert!(!player.seen.iter().any(|l| l.contains("Enough")), "{mode}");
        }
    }
}

#[test]
fn nobody_hurts_their_own_side_in_an_infection() {
    let mut b = server(ZOMBIES, &[T, CT, T, CT, CT]);
    // The mode sets the teams: the zombie is the only terrorist.
    let zombies = |b: &Bench| {
        let all = 0..5;
        all.filter(|slot| team(b, *slot) == Some(Team::Terrorist))
            .collect::<Vec<u8>>()
    };
    wait(&mut b, 60, "a zombie", |b| zombies(b).len() == 1);
    b.run(0.5);
    let zombie = zombies(&b)[0];
    let mut humans = (0..5).filter(|slot| *slot != zombie);
    let (one, other) = (humans.next().unwrap(), humans.next().unwrap());
    hurt(&mut b, one, other, 30);
    assert_eq!(health(&mut b, one), 100);
    // The other side can, and they themselves.
    hurt(&mut b, one, zombie, 30);
    assert!(health(&mut b, one) < 100);
    hurt(&mut b, zombie, other, 300);
    let left = health(&mut b, zombie);
    assert!(left < 1500);
    hurt(&mut b, other, other, 30);
    assert!(health(&mut b, other) < 100);
    // Two zombies.
    hurt(&mut b, one, zombie, 3000);
    b.run(0.5);
    assert_eq!(zombies(&b).len(), 2);
    hurt(&mut b, zombie, one, 300);
    assert_eq!(health(&mut b, zombie), left);
}

#[test]
fn levels_of_gungame_are_only_for_admins_to_give() {
    let mut b = server(GUNGAME, &[T, CT, CT]);
    b.expect(1, "gg_kill", "chat", ONLY_ADMINS);
    b.expect(1, "gg_kill Two", "chat", ONLY_ADMINS);
    b.run(1.0);
    b.players.iter_mut().for_each(|p| p.seen.clear());
    b.expect(0, "gg_kill", "chat", "Admin reached Level 2/26");
    b.expect(0, "gg_kill Two", "chat", "Two reached Level 2/26");
    let _ = b.server.console_command("gg_kill One");
    b.run(0.2);
    assert_eq!(lines(&b, 0, "One reached Level 2/26").len(), 1);
}

#[test]
fn a_new_life_in_deathmatch_is_only_for_admins_to_give() {
    let mut b = server(CSDM, &[T, CT, CT]);
    b.run(2.0);
    hurt(&mut b, 1, 0, 40);
    let left = health(&mut b, 1);
    assert!(left < 100);
    b.expect(1, "dm_respawn", "chat", ONLY_ADMINS);
    assert_eq!(health(&mut b, 1), left);
    b.send(0, "dm_respawn One");
    b.run(0.2);
    assert_eq!(health(&mut b, 1), 100);
    b.run(3.0);
    hurt(&mut b, 1, 0, 40);
    let _ = b.server.console_command("dm_respawn One");
    b.run(0.2);
    assert_eq!(health(&mut b, 1), 100);
}

#[test]
fn only_admins_begin_the_duels_again() {
    let mut b = server(ARENAS, &[T, CT, T, CT]);
    hurt(&mut b, 1, 0, 40);
    let left = health(&mut b, 1);
    assert!(left < 100);
    b.expect(1, "arena_start", "chat", ONLY_ADMINS);
    assert_eq!(health(&mut b, 1), left);
    b.send(0, "arena_start");
    b.run(0.2);
    assert_eq!(health(&mut b, 1), 100);
    hurt(&mut b, 1, 0, 40);
    let _ = b.server.console_command("arena_start");
    b.run(0.2);
    assert_eq!(health(&mut b, 1), 100);
}

#[test]
fn a_plugin_ends_the_round() {
    let mut b = server(CSDM, &[T, CT]);
    b.expect(0, "say /end 2", "chat", "ended True");
    assert_eq!(wins(&b), (WinStatus::Cts, 0, 1));
    assert_eq!(lines(&b, 1, "Enough").len(), 1);
    b.run(1.0);
    b.expect(0, "say /end 1", "chat", "ended False");
    assert_eq!(wins(&b), (WinStatus::Cts, 0, 1));
    wait(&mut b, 10, "the next round", goes_on);
}

/// Who updates may keep the language files of an older version, with own changes.
#[test]
fn the_arenas_know_their_texts_with_old_language_files() {
    let configs = std::env::temp_dir().join(format!("old_language_files_{}", std::process::id()));
    std::fs::create_dir_all(configs.join("lang")).unwrap();
    let old =
        "[en]\nM1V1_CHAMP_TAG = \"<Ring of the best>\"\nM1V1_ARENA_TAG = \"<Ring {arena}>\"\n";
    std::fs::write(configs.join("lang/gamemodes.toml"), old).unwrap();
    let mut b = server_with(&configs, map(), ARENAS, &[T, CT, T, CT]);
    std::fs::remove_dir_all(&configs).unwrap();
    b.expect(1, "arena_start", "chat", ONLY_ADMINS);
    let told: String = (0..4)
        .flat_map(|who| lines(&b, who, "vs"))
        .collect::<Vec<_>>()
        .join("|");
    assert!(told.contains("<Ring of the best>"), "{told}");
    assert!(!told.contains("M1V1_"), "{told}");
}
