//! The lines of the server's log, in the order the original writes them (recorded from its
//! dedicated server on 2026-12-26 with the same steps). The lines of the bomb, the hostages and the
//! VIP are checked where those are played (`bomb.rs`, `bomb_carrier.rs`, `hostages.rs`,
//! `vip_escape.rs`).

mod common;

use common::{Bench, command, enter, join, log_lines, log_on, spawn_at, spawns};
use cs_engine::GameDll;
use cs_game::player::dmg;

fn two_teams() -> Bench {
    let mut entities = spawns(4, 4);
    entities.push(spawn_at("func_bomb_target", "1000 0 0"));
    let mut b = Bench::stub_slots(entities, 3);
    b.idle_cmds = true;
    b.step(6);
    b.run(|_, eng| eng.set_cvar("mp_freezetime", "1"));
    b
}

#[test]
fn a_round_reads_like_the_original() {
    let mut b = two_teams();
    log_on(&mut b);
    join(&mut b, 0, 1, 1);
    enter(&mut b, 1);
    join(&mut b, 1, 2, 1);
    b.step(450);
    assert_eq!(
        log_lines(&b),
        [
            r#"<> joined team "TERRORIST""#,
            r#"<TERRORIST> triggered "Spawned_With_The_Bomb""#,
            r#"<> entered the game"#,
            r#"<> joined team "CT""#,
            r#"World triggered "Game_Commencing""#,
            r#"World triggered "Game_Commencing" (CT "0") (T "0")"#,
            r#"World triggered "Round_End""#,
            r#"<TERRORIST> triggered "Spawned_With_The_Bomb""#,
            r#"World triggered "Round_Start""#,
        ]
    );
    let _ = b.server.console_command("mp_logdetail 3");
    log_on(&mut b);
    b.run(|game, eng| {
        for _ in 0..2 {
            game.damage_player(eng, 0, Some(1), 66.0, dmg::BULLET);
        }
    });
    b.step(1);
    assert_eq!(
        log_lines(&b),
        [
            r#"<CT> attacked <TERRORIST> with "usp" (damage "66") (damage_armor "0") (health "34") (armor "0")"#,
            r#"<CT> attacked <TERRORIST> with "usp" (damage "66") (damage_armor "0") (health "-32") (armor "0")"#,
            r#"<CT> killed <TERRORIST> with "usp""#,
            r#"Team "CT" triggered "CTs_Win" (CT "1") (T "0")"#,
            r#"World triggered "Round_End""#,
        ]
    );
}

#[test]
fn a_restart_and_a_kick_read_like_the_original() {
    let mut b = two_teams();
    join(&mut b, 0, 1, 1);
    enter(&mut b, 1);
    join(&mut b, 1, 2, 1);
    b.step(450);
    log_on(&mut b);
    let _ = b.server.console_command("sv_restart 3");
    b.step(650);
    let _ = b.server.console_command("kick p");
    b.step(3);
    assert_eq!(
        log_lines(&b),
        [
            r#"Server cvar "sv_restart" = "3""#,
            r#"World triggered "Restart_Round_(3_seconds)""#,
            r#"Team "CT" scored "0" with "1" players"#,
            r#"Team "TERRORIST" scored "0" with "1" players"#,
            r#"Server cvar "sv_restart" = "0""#,
            r#"<TERRORIST> triggered "Spawned_With_The_Bomb""#,
            r#"World triggered "Round_Start""#,
            r#"Kick: <> was kicked by "Console""#,
            r#"<TERRORIST> triggered "Dropped_The_Bomb""#,
            r#"<TERRORIST> disconnected"#,
        ]
    );
}

#[test]
fn talk_and_names_read_like_the_original() {
    let mut b = two_teams();
    log_on(&mut b);
    command(&mut b, 0, "say from the menu");
    b.step(80);
    join(&mut b, 0, 1, 1);
    command(&mut b, 0, "say hello all");
    b.step(80);
    command(&mut b, 0, "say_team quoted\" word");
    b.step(80);
    // The first quote and the last sign go, whatever it is: `Host_Say`.
    b.probe.send_stringcmd("say \"quoted\" words");
    b.step(10);
    b.run(|game, eng| {
        eng.set_client_key(0, "name", "other");
        game.client_userinfo_changed(eng, 0);
    });
    b.step(80);
    b.probe.send_stringcmd("kill");
    b.step(10);
    command(&mut b, 0, "say dead words");
    assert_eq!(
        log_lines(&b),
        [
            r#"<> say "from the menu" (dead)"#,
            r#"<> joined team "TERRORIST""#,
            r#"<TERRORIST> triggered "Spawned_With_The_Bomb""#,
            r#"<TERRORIST> say "hello all""#,
            r#"<TERRORIST> say_team "quoted" word""#,
            r#"<TERRORIST> say "quoted" word""#,
            r#"<TERRORIST> changed name to "other""#,
            r#"<TERRORIST> committed suicide with "world""#,
            r#"World triggered "Round_Draw" (CT "0") (T "0")"#,
            r#"World triggered "Round_End""#,
            r#"<TERRORIST> say "dead words" (dead)"#,
        ]
    );
    // The name, the number and the id of the player; without `mp_logmessages` no talk.
    let line = b.server.logger().history.back().cloned().unwrap();
    assert!(line.contains(r#": "other<1><"#), "{line}");
    let _ = b.server.console_command("mp_logmessages 0");
    log_on(&mut b);
    b.step(80);
    command(&mut b, 0, "say quiet");
    assert!(log_lines(&b).is_empty(), "{:#?}", log_lines(&b));
}

#[test]
fn nothing_is_written_while_nobody_reads_the_log() {
    let mut b = two_teams();
    join(&mut b, 0, 1, 1);
    command(&mut b, 0, "say hello all");
    assert!(b.server.logger().history.is_empty());
}
