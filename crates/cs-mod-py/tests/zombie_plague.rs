//! `mods/gamemodes/zombie_plague`, as it is shipped, with players of the original client.

mod bench;
mod plain;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use cs_assets::bsp::Entity;
use cs_engine::walk_game::buttons::IN_ATTACK;
use cs_engine::{ConsoleOutcome, ServerAssets, ServerMap};
use cs_game::mod_hooks::snapshot_player_weapons;
use cs_game::player::Team;
use cs_game::rules::WinStatus;
use cs_mod_host::{ServerModHost, load_package_dir};
use cs_mod_py::attach_python_runtime;
use plain::{Bench, seen};

const MODE: &str = "mods/gamemodes/zombie_plague";
const USP: u8 = 16;
const GLOCK: u8 = 17;

/// What the test does with the players; they have the numbers of their slots.
const HAND: &str = r#"
from cs16 import mod

@mod.info(id="hand", version="1", permissions=["entities", "messages", "commands"])
def _meta():
    pass

def who(slot):
    return mod.player(int(slot))

# Who is hurt, and by whom.
@mod.chat_command("/hurt")
def hurt(player, args):
    victim, by, much = args.split()
    who(victim).damage(float(much), who(by))

# The first one stands where the second one looks to.
@mod.chat_command("/before")
def before(player, args):
    one, other = [who(slot) for slot in args.split()]
    x, y, z = other.origin
    one.set_origin((x + 45, y, z))

@mod.chat_command("/where")
def where(player, args):
    player.chat("at " + " ".join(str(round(x)) for x in who(args).origin))

@mod.chat_command("/health")
def health(player, args):
    player.chat(f"health {who(args).health:.0f}")

@mod.chat_command("/bomb")
def bomb(player, args):
    who(args).give_item("weapon_c4")

@mod.chat_command("/slay")
def slay(player, args):
    who(args).slay()
"#;

/// The server has its own models and no other files.
fn files() -> ServerAssets {
    let own = cs_mod_host::own_models();
    let read = move |name: &str| own.iter().find(|f| f.0 == name).map(|f| f.1.clone());
    ServerAssets {
        model_loader: Some(Arc::new(read)),
        ..ServerAssets::default()
    }
}

/// A map for the bomb.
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

/// A server with these plugins, and players in the teams 1 (terrorists) and 2. The first player
/// is an admin.
fn server(plugins: &[&str], teams: &[u8]) -> Bench {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("hand", "hand.py", HAND, None)
        .unwrap();
    let configs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs");
    let mut b = Bench::on_map(host, plugins, files(), map(), &configs);
    for line in ["mp_freezetime 0", "mp_friendlyfire 1", "mp_roundtime 2"] {
        let _ = b.server.console_command(line);
    }
    for (n, team) in teams.iter().enumerate() {
        b.join(["Admin", "One", "Two", "Three", "Four"][n], *team, false);
    }
    b
}

fn start(teams: &[u8]) -> Bench {
    server(&[MODE], teams)
}

/// The same at the moment of the outbreak.
fn outbreak(teams: &[u8]) -> Bench {
    let mut b = start(teams);
    wait_for_zombie(&mut b);
    b
}

fn wait(b: &mut Bench, seconds: u32, what: &str, done: impl Fn(&Bench) -> bool) {
    for _ in 0..seconds * 20 {
        if done(b) {
            return;
        }
        b.run(0.05);
    }
    panic!("not within {seconds} seconds: {what}, {:?}", all(b));
}

fn wait_for_zombie(b: &mut Bench) {
    wait(b, 20, "a zombie", |b| !zombies(b).is_empty());
    b.run(0.1);
}

/// Slot, team, whether they are alive, their health, and whether they have the body of a zombie.
fn all(b: &Bench) -> Vec<(u8, Team, bool, f32, bool)> {
    let game = b.server.game().inner.state();
    let players = game.players.iter().enumerate();
    let zombie = |model: &Option<String>| model.as_deref() == Some("zombie_torn");
    players
        .filter_map(|(slot, p)| {
            let p = p.as_ref()?;
            let health = p.max_health;
            Some((slot as u8, p.team, p.alive, health, zombie(&p.custom_model)))
        })
        .collect()
}

fn living(b: &Bench, zombie: bool) -> Vec<u8> {
    let all = all(b).into_iter();
    all.filter(|p| p.2 && p.4 == zombie).map(|p| p.0).collect()
}

fn zombies(b: &Bench) -> Vec<u8> {
    living(b, true)
}

fn humans(b: &Bench) -> Vec<u8> {
    living(b, false)
}

/// Every living zombie is a terrorist, every living human a counter-terrorist.
#[track_caller]
fn teams_are_right(b: &Bench) {
    for (slot, team, alive, _, zombie) in all(b) {
        let wanted = if zombie { Team::Terrorist } else { Team::Ct };
        assert!(!alive || team == wanted, "{slot}: {:?}", all(b));
    }
}

fn hurt(b: &mut Bench, victim: u8, by: u8, much: u32) {
    b.send(0, &format!("say /hurt {victim} {by} {much}"));
}

fn health(b: &mut Bench, slot: u8) -> i32 {
    b.expect(0, &format!("say /health {slot}"), "chat", "health ");
    let line = seen(b, 0, "chat").pop().unwrap();
    let words = line.split("health ").nth(1).unwrap();
    words.split(' ').next().unwrap().parse().unwrap()
}

fn wins(b: &Bench) -> (WinStatus, u32, u32) {
    let game = b.server.game().inner.state();
    let (t, ct) = (game.num_terrorist_wins, game.num_ct_wins);
    (game.rules.win_status(), t as u32, ct as u32)
}

/// How often the player read that somebody has won, in whatever words.
fn told_of_the_win(b: &Bench, who: usize) -> Vec<&str> {
    let lines = b.players[who].seen.iter().map(String::as_str);
    let wins = |l: &str| {
        ["win", "Win", "survived", "taken over", "Target_Saved"]
            .iter()
            .any(|w| l.contains(w))
    };
    lines
        .filter(|l| wins(l) && !l.starts_with("stufftext"))
        .collect()
}

fn forget(b: &mut Bench) {
    b.players.iter_mut().for_each(|p| p.seen.clear());
}

/// The team of a player on the scoreboard of another one.
fn on_scoreboard(b: &Bench, who: usize, of: u8) -> String {
    let lines = b.players[who].all.as_ref().unwrap().iter();
    let start = format!("TeamInfo {{ player_id: {}, team_name: \"", of + 1);
    let last = lines.filter_map(|l| l.split(&start).nth(1)).next_back();
    last.map_or("", |l| l.split('"').next().unwrap())
        .to_string()
}

#[test]
fn at_the_outbreak_the_zombie_is_a_terrorist_and_all_others_are_not() {
    let mut b = start(&[1, 1, 2, 2, 2]);
    b.players.iter_mut().for_each(|p| p.all = Some(Vec::new()));
    wait_for_zombie(&mut b);
    b.run(0.5);
    let zombie = zombies(&b);
    assert_eq!((zombie.len(), humans(&b).len()), (1, 4));
    teams_are_right(&b);
    for (slot, _, _, health, is_zombie) in all(&b) {
        assert_eq!(health, if is_zombie { 2200.0 } else { 100.0 });
        let team = on_scoreboard(&b, 0, slot);
        assert_eq!(team, if is_zombie { "TERRORIST" } else { "CT" }, "{slot}");
        b.expect_seen(slot.into(), "the wait", "center", "outbreak in 5s");
        b.expect_seen(slot.into(), "the outbreak", "center", "is Patient Zero!");
    }
    assert_eq!(wins(&b), (WinStatus::None, 0, 0));
}

#[test]
fn who_is_hit_becomes_a_zombie_at_once_where_they_stand() {
    let mut b = outbreak(&[1, 1, 2, 2, 2]);
    let (zombie, human) = (zombies(&b)[0], humans(&b)[1]);
    let here = |b: &mut Bench| {
        b.expect(0, &format!("say /where {human}"), "chat", "at ");
        seen(b, 0, "chat").last().unwrap().to_string()
    };
    b.send(0, &format!("say /before {human} {zombie}"));
    b.run(0.5);
    let before = here(&mut b);
    forget(&mut b);
    b.players[usize::from(zombie)].buttons = IN_ATTACK;
    b.run(0.6);
    b.players[usize::from(zombie)].buttons = 0;
    assert_eq!(zombies(&b).len(), 2, "{:?}", all(&b));
    assert!(zombies(&b).contains(&human));
    teams_are_right(&b);
    b.expect_seen(0, "the bite", "chat", "was infected by");
    assert_eq!(all(&b)[usize::from(human)].3, 2200.0);
    assert_eq!(here(&mut b), before);
    let game = b.server.game().inner.state();
    let biter = game.players[usize::from(zombie)].as_ref().unwrap();
    assert_eq!(biter.frags, 1);
}

#[test]
fn nobody_hurts_their_own_side() {
    let mut b = outbreak(&[1, 1, 2, 2, 2]);
    let (zombie, human) = (zombies(&b)[0], humans(&b)[0]);
    hurt(&mut b, human, zombie, 500);
    assert_eq!((zombies(&b).len(), humans(&b).len()), (2, 3));
    let (friend, other) = (humans(&b)[0], humans(&b)[1]);
    let whole = health(&mut b, human);
    hurt(&mut b, human, zombie, 300);
    assert_eq!(health(&mut b, human), whole, "a zombie by a zombie");
    hurt(&mut b, friend, other, 30);
    assert_eq!(health(&mut b, friend), 100, "a human by a human");
    hurt(&mut b, human, friend, 300);
    assert!(health(&mut b, human) < whole, "a zombie by a human");
    b.expect_seen(friend.into(), "the hit", "hud 4", "AP: 26");
}

#[test]
fn the_zombies_win_when_the_last_human_is_one_of_them() {
    let mut b = outbreak(&[1, 1, 2, 2, 2]);
    let zombie = zombies(&b)[0];
    let all_humans = humans(&b);
    forget(&mut b);
    for human in &all_humans[1..] {
        hurt(&mut b, *human, zombie, 500);
    }
    assert_eq!(wins(&b), (WinStatus::None, 0, 0));
    hurt(&mut b, all_humans[0], zombie, 500);
    assert_eq!(wins(&b), (WinStatus::Terrorists, 1, 0));
    b.run(2.0);
    for who in 0..5 {
        let told = told_of_the_win(&b, who);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("zombies"), "{told:?}");
    }
    the_next_round_is_as_the_first(&mut b);
}

/// After the end of a round of five players.
#[track_caller]
fn the_next_round_is_as_the_first(b: &mut Bench) {
    wait(b, 8, "the next round", |b| {
        wins(b).0 == WinStatus::None && humans(b).len() == 5
    });
    b.run(0.3);
    let count = |team| all(b).iter().filter(|p| p.1 == team).count();
    let mut teams = [count(Team::Terrorist), count(Team::Ct)];
    teams.sort_unstable();
    assert_eq!(teams, [2, 3]);
    let game = b.server.game().inner.state();
    for (slot, p) in game.players.iter().flatten().enumerate() {
        assert_eq!(p.max_health, 100.0);
        assert!(!p.has_c4);
        let weapons = snapshot_player_weapons(game, slot as u8);
        let pistol = weapons.iter().any(|(id, ..)| [USP, GLOCK].contains(id));
        assert!(pistol, "{slot}: {weapons:?}");
    }
    wait_for_zombie(b);
    assert_eq!((zombies(b).len(), humans(b).len()), (1, 4));
    teams_are_right(b);
}

#[test]
fn the_humans_win_when_the_last_zombie_is_dead() {
    let mut b = outbreak(&[1, 1, 2, 2, 2]);
    let (zombie, human) = (zombies(&b)[0], humans(&b)[0]);
    forget(&mut b);
    hurt(&mut b, zombie, human, 5000);
    assert_eq!(wins(&b), (WinStatus::Cts, 0, 1));
    b.run(2.0);
    for who in 0..5 {
        let told = told_of_the_win(&b, who);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("humans"), "{told:?}");
    }
    the_next_round_is_as_the_first(&mut b);
}

#[test]
fn the_humans_win_when_the_time_is_over() {
    let mut b = start(&[1, 1, 2, 2, 2]);
    let _ = b.server.console_command("mp_roundtime 1");
    // From the next round on.
    let _ = b.server.console_command("sv_restart 1");
    b.run(2.0);
    wait_for_zombie(&mut b);
    b.run(50.0);
    assert_eq!(wins(&b), (WinStatus::None, 0, 0));
    forget(&mut b);
    b.run(6.0);
    assert_eq!(wins(&b), (WinStatus::Cts, 0, 1));
    let told = told_of_the_win(&b, 0);
    assert!(told.len() == 1 && told[0].contains("humans"), "{told:?}");
}

#[test]
fn a_bomb_does_not_end_the_round() {
    let mut b = outbreak(&[1, 1, 2, 2, 2]);
    let zombie = zombies(&b)[0];
    b.send(0, &format!("say /bomb {zombie}"));
    let game = b.server.game_mut().inner.state_mut();
    assert!(!game.players.iter().flatten().any(|p| p.has_c4));
    // As if one had gone off, and the game looks for a winner after the death of a player.
    game.rules.target_bombed = true;
    let human = humans(&b)[0];
    b.send(0, &format!("say /slay {human}"));
    b.run(1.0);
    assert_eq!(humans(&b).len(), 3);
    assert_eq!(wins(&b), (WinStatus::None, 0, 0));
}

#[test]
fn who_joins_during_the_round_is_a_human() {
    let mut b = outbreak(&[1, 1, 2, 2]);
    // The team that has fewer players now.
    let who = b.join("Late", 1, false) as u8;
    b.run(0.5);
    assert_eq!((zombies(&b).len(), humans(&b).len()), (1, 4));
    assert!(humans(&b).contains(&who));
    teams_are_right(&b);
    assert_eq!(wins(&b), (WinStatus::None, 0, 0));
}

#[test]
fn the_humans_win_when_the_only_zombie_leaves() {
    let mut b = outbreak(&[1, 1, 2, 2, 2]);
    let zombie = zombies(&b)[0];
    b.leave(zombie.into());
    b.run(0.5);
    assert_eq!(wins(&b), (WinStatus::Cts, 0, 1));
}

#[test]
fn the_first_zombie_is_chosen_by_chance() {
    let mut b = start(&[1, 1, 2, 2, 2]);
    let mut first = BTreeSet::new();
    for _ in 0..8 {
        wait_for_zombie(&mut b);
        first.extend(zombies(&b));
        let _ = b.server.console_command("sv_restart 1");
        wait(&mut b, 3, "a new round", |b| zombies(b).is_empty());
    }
    assert!(first.len() > 1, "always {first:?}");
}

#[test]
fn one_player_alone_stays_human() {
    let mut b = start(&[2]);
    b.run(15.0);
    assert!(zombies(&b).is_empty());
}

#[test]
fn an_admin_chooses_the_zombie() {
    let mut b = start(&[1, 1, 2, 2, 2]);
    // In the first seconds of the round, before the outbreak.
    wait(&mut b, 9, "the wait", |b| {
        seen(b, 0, "center").iter().any(|l| l.contains("in 4s"))
    });
    b.expect(1, "zp_infect", "chat", "only for admins");
    b.expect(1, "zp_infect Two", "chat", "only for admins");
    assert!(zombies(&b).is_empty());
    b.send(0, "zp_infect Two");
    wait_for_zombie(&mut b);
    b.run(6.0);
    assert_eq!(zombies(&b), [2]);
    teams_are_right(&b);
    b.expect_seen(0, "the outbreak", "center", "Two is Patient Zero!");
    // By their number, also from the console of the server.
    let ConsoleOutcome::Output(list) = b.server.console_command("status") else {
        panic!("no list of players");
    };
    let line = list.lines().find(|l| l.contains("\"Three\"")).unwrap();
    let words = line.split("\"Three\"").nth(1).unwrap();
    let id = words.split_whitespace().next().unwrap();
    let _ = b.server.console_command(&format!("zp_infect #{id}"));
    b.run(0.2);
    assert_eq!(zombies(&b), [2, 3]);
    b.send(0, "zp_infect Nobody");
    b.send(0, "zp_infect");
    assert_eq!(zombies(&b), [0, 2, 3]);
    teams_are_right(&b);
    assert_eq!(wins(&b), (WinStatus::None, 0, 0));
}

#[test]
fn frost_mines_and_classes_do_their_work() {
    let mut b = outbreak(&[1, 1, 2, 2, 2]);
    let (zombie, human) = (zombies(&b)[0], humans(&b)[0]);
    let speed = |b: &Bench| {
        let data = b.players[usize::from(zombie)].probe.client_data();
        data.unwrap().maxspeed
    };
    b.expect(zombie.into(), "say /zclass", "menu", "Zombie Class");
    b.send(zombie.into(), "menuselect 3");
    assert_eq!(all(&b)[usize::from(zombie)].3, 4000.0);
    assert_eq!(speed(&b), 225.0);
    assert_eq!(zombies(&b), [zombie]);
    b.send(0, &format!("say /before {zombie} {human}"));
    b.send(human.into(), "say /frost");
    assert_eq!(speed(&b), 1.0);
    b.run(3.0);
    assert_eq!(speed(&b), 225.0);
    assert_eq!(glow(&b, zombie).0, 0);
    // The mine is a line from the human to what they look at.
    b.send(human.into(), "say /lm");
    b.run(0.5);
    assert_eq!(health(&mut b, zombie), 3400);
    // The zombie of the next round is one of the class that they have chosen.
    hurt(&mut b, zombie, human, 9000);
    the_next_round_is_as_the_first_but_for_classes(&mut b, zombie);
}

/// Who has chosen a class is as human as the others when a round starts.
#[track_caller]
fn the_next_round_is_as_the_first_but_for_classes(b: &mut Bench, slot: u8) {
    wait(b, 8, "the next round", |b| humans(b).len() == 5);
    b.run(0.3);
    assert_eq!(all(b)[usize::from(slot)].3, 100.0);
    b.send(0, &format!("zp_infect #{}", 1 + slot));
}

/// The render effect and colour of a player, as another one sees them.
fn glow(b: &Bench, slot: u8) -> (u8, [u8; 3]) {
    let other = usize::from(slot == 0);
    let seen = &b.players[other].probe.entities()[&(u16::from(slot) + 1)];
    (seen.renderfx, seen.rendercolor)
}

/// The players have the files of the zombie only on the next map.
#[test]
fn loaded_in_the_middle_of_a_map_the_zombies_glow() {
    let mut b = server(&[], &[1, 1, 2, 2, 2]);
    b.run(8.0);
    let mode = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(MODE);
    let package = load_package_dir(&mode).unwrap();
    b.server.game_mut().host.load_package(package).unwrap();
    wait(&mut b, 20, "a zombie", |b| {
        all(b).iter().any(|p| p.3 > 100.0)
    });
    b.run(0.5);
    let zombie = all(&b).into_iter().find(|p| p.3 > 100.0).unwrap();
    assert_eq!(zombie.1, Team::Terrorist);
    const GREEN: (u8, [u8; 3]) = (19, [80, 255, 80]);
    assert_eq!(glow(&b, zombie.0), GREEN);
    b.send(zombie.0.into(), "say /frost");
    assert_ne!(glow(&b, zombie.0), GREEN);
    b.run(3.0);
    assert_eq!(glow(&b, zombie.0), GREEN);
}
