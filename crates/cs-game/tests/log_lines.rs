//! The lines of the server's log, in the order the original writes them (recorded from its
//! dedicated server on 2026-12-26 with the same steps). The lines of the bomb, the hostages and the
//! VIP are checked where those are played (`bomb.rs`, `bomb_carrier.rs`, `hostages.rs`,
//! `vip_escape.rs`).

mod common;

use common::{Bench, command, enter, join, log_lines, log_on, spawn_at, spawns};
use cs_cvar::CVarRegistry;
use cs_engine::{GameDll, Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_game::player::dmg;
use cs_proto48::delta::DeltaRegistry;
use cs_transport::LoopbackHub;

fn two_teams() -> Bench {
    let mut entities = spawns(4, 4);
    entities.push(spawn_at("func_bomb_target", "1000 0 0"));
    let mut b = Bench::stub_slots(entities, 3);
    b.idle_cmds = true;
    b.step(6);
    b.run(|_, eng| eng.set_cvar("mp_freezetime", "1"));
    b
}

/// Measured on the original (build 10210), without the freeze time and with nobody there: 1.77 s
/// after `Started map` on the first map, and 0.63 to 0.95 s after a change of the map.
#[test]
fn the_first_round_begins_sooner_after_a_change_of_the_map() {
    let map = |name: &str| ServerMap::stub_with_entities(name, spawns(2, 2));
    let mut cvars = CVarRegistry::new_with_defaults();
    cvars.set("mp_freezetime", "0");
    let cfg = ServerConfig {
        max_clients: 4,
        ..ServerConfig::default()
    };
    let deltas = DeltaRegistry::cs16_default();
    let mut server = Server::new(cfg, map("de_one"), CsGame::new(), deltas, cvars);
    server.logger_mut().enabled = true;
    let mut hub = LoopbackHub::new();
    let mut now = 0.0;
    let mut wait = |server: &mut Server<CsGame>| {
        server.logger_mut().history.clear();
        // Loading a map takes longer than a frame can be.
        now += 1.0;
        let started = now;
        server.frame(&mut hub, now);
        while !server
            .logger()
            .history
            .iter()
            .any(|l| l.contains("Round_Start"))
        {
            now += 0.01;
            server.frame(&mut hub, now);
            assert!(now < started + 5.0, "no round");
        }
        now - started
    };
    let first = wait(&mut server);
    assert!((1.7..1.8).contains(&first), "{first}");
    server.change_map(map("de_two"));
    let next = wait(&mut server);
    assert!((0.6..1.0).contains(&next), "{next}");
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

/// Recorded with `quit` and with `map` over rcon: the players of a server that goes down have
/// neither number nor id any more (`"name<-1><><TERRORIST>"`), "Server shutdown" is the last line
/// of the old server, and no new round begins in it.
#[test]
fn the_end_of_a_server_reads_like_the_original() {
    let lines = |b: &Bench| -> Vec<String> {
        let all = b.server.logger().history.iter();
        all.map(|l| l.split_once(": ").map_or(l.as_str(), |(_, text)| text))
            .map(|l| l.trim_end().to_string())
            .collect()
    };
    let playing = || {
        let mut b = two_teams();
        join(&mut b, 0, 1, 1);
        b.step(450);
        log_on(&mut b);
        b
    };
    let end = [
        r#""p<-1><><TERRORIST>" triggered "Dropped_The_Bomb""#,
        r#""p<-1><><TERRORIST>" disconnected"#,
        r#"World triggered "Round_Draw" (CT "0") (T "0")"#,
        r#"World triggered "Round_End""#,
        "Server shutdown",
    ];

    let mut b = playing();
    b.server.shutdown(&mut b.hub, "Server shutting down");
    b.step(5);
    assert_eq!(lines(&b), end);

    let mut b = playing();
    let _ = b.server.console_command("map de_two");
    b.server
        .change_map(ServerMap::stub_with_entities("de_two", spawns(2, 2)));
    let told = lines(&b);
    assert_eq!(told[..end.len()], end);
    assert_eq!(told[end.len()], r#"Loading map "de_two""#);

    // The players of the next server have both again.
    enter(&mut b, 1);
    log_on(&mut b);
    join(&mut b, 1, 1, 1);
    let told = lines(&b);
    assert!(
        !told.is_empty() && told.iter().all(|l| !l.contains("<-1>")),
        "{told:?}"
    );
}
