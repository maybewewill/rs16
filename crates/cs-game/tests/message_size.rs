//! The engine sends no user message of more than 192 bytes, so the longest texts that players,
//! maps and settings can bring must still arrive.

mod common;

use common::{Bench, entity, join, spawns};
use cs_engine::GameDll;
use cs_game::mod_hooks::{send_hud_message, send_motd_window};
use cs_mod_api::{HudMessageSpec, ShowMotdSpec};
use cs_proto48::messages::SvcMessage;
use cs_proto48::tempent::{TempEffect, te};
use cs_proto48::usermsg::CsUserMsg;

const NAME: &str = "abcdefghijklmnopqrstuvwxyz01234";

/// The probe, alive and with the longest name, on a map with a long message.
fn bench() -> Bench {
    let mut map = spawns(3, 3);
    map.push(entity(&[
        ("classname", "env_message"),
        ("message", &"m".repeat(400)),
    ]));
    let mut b = Bench::stub_slots(map, 3);
    b.idle_cmds = true;
    b.step(6);
    join(&mut b, 0, 1, 1);
    b.step(100);
    assert!(alive(&b));
    rename(&mut b, NAME);
    b
}

fn alive(b: &Bench) -> bool {
    let player = &b.server.game().game.state().players[0];
    player.as_ref().is_some_and(|p| p.alive)
}

fn rename(b: &mut Bench, name: &'static str) {
    b.probe.clear_messages();
    b.run(move |game, eng| {
        eng.set_client_key(0, "name", name);
        game.client_userinfo_changed(eng, 0);
    });
    b.step(10);
}

/// What the probe gets after it sent `argv`.
fn after(b: &mut Bench, argv: &[&str]) -> Vec<CsUserMsg> {
    b.step(70);
    b.probe.clear_messages();
    let argv: Vec<String> = argv.iter().map(|s| (*s).to_string()).collect();
    b.run(move |game, eng| game.client_command(eng, 0, &argv));
    b.step(10);
    b.messages()
}

/// The parameters of the first chat line in `messages`.
fn said(messages: &[CsUserMsg]) -> Option<&[String]> {
    messages.iter().find_map(|m| match m {
        CsUserMsg::SayText { params, .. } => Some(params.as_slice()),
        _ => None,
    })
}

#[test]
fn the_longest_chat_of_the_longest_name_arrives() {
    let mut b = bench();
    let text = "x".repeat(127);
    for dead in [false, true] {
        if dead {
            b.run(|game, eng| game.damage_player(eng, 0, None, 500.0, 0));
            b.step(10);
        }
        assert_eq!(alive(&b), !dead);
        for command in ["say", "say_team"] {
            let got = after(&mut b, &[command, &text]);
            // The client knows the name of the sender: the first parameter is empty.
            let Some([_, line]) = said(&got) else {
                panic!("{command}, dead {dead}: {got:?}");
            };
            assert!(line.trim_end().len() >= 90, "{line}");
            assert!(text.starts_with(line.trim_end()), "{line}");
        }
    }
}

#[test]
fn a_change_from_and_to_the_longest_name_arrives() {
    const OTHER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ01234";
    let mut b = bench();
    rename(&mut b, OTHER);
    let got = b.messages();
    assert_eq!(said(&got), Some(&[NAME.to_string(), OTHER.to_string()][..]));
}

#[test]
fn a_long_unknown_command_is_answered() {
    let mut b = bench();
    let got = after(&mut b, &[&"c".repeat(1000)]);
    let answer = |m: &CsUserMsg| {
        matches!(m, CsUserMsg::TextMsg { message, params, .. }
            if message == "#Game_unknown_command" && params[0].len() == 127)
    };
    assert!(got.iter().any(answer), "{got:?}");
}

#[test]
fn a_long_message_of_a_map_is_cut() {
    let mut b = bench();
    b.run(|game, eng| {
        let id = eng.find_by_classname(None, "env_message").unwrap();
        let player = eng.client_edict(0);
        game.test_use_entity_by(eng, id, player);
    });
    b.step(10);
    let shown = b.messages().into_iter().find_map(|m| match m {
        CsUserMsg::HudText { text, .. } => Some(text),
        _ => None,
    });
    assert_eq!(shown, Some("m".repeat(190)));
}

#[test]
fn a_long_server_name_is_cut_and_the_longest_motd_arrives() {
    let mut b = Bench::stub_slots(spawns(3, 3), 3);
    b.idle_cmds = true;
    b.run(|game, eng| {
        // Two bytes a letter: no letter may be cut in half.
        eng.set_cvar("hostname", &"й".repeat(200));
        game.state_mut().motd = vec![b'a'; 1536];
    });
    b.probe.clear_messages();
    b.run(|game, eng| {
        game.client_disconnect(eng, 0);
        game.client_put_in_server(eng, 0);
    });
    b.step(30);
    let got = b.messages();
    let name = got.iter().find_map(|m| match m {
        CsUserMsg::ServerName(name) => Some(name.len()),
        _ => None,
    });
    assert_eq!(name, Some(190));
    let motd: usize = got
        .iter()
        .map(|m| match m {
            CsUserMsg::Motd { text, .. } => text.len(),
            _ => 0,
        })
        .sum();
    assert_eq!(motd, 1536);
}

#[test]
fn a_long_title_of_a_plugin_window_is_cut() {
    let mut b = bench();
    b.probe.clear_messages();
    b.run(|_, eng| {
        let spec = ShowMotdSpec {
            slot: 0,
            title: "t".repeat(400),
            body: "text".to_string(),
        };
        send_motd_window(eng, &spec);
    });
    b.step(10);
    let title = CsUserMsg::ServerName("t".repeat(191));
    let got = b.messages();
    assert!(got.contains(&title), "{got:?}");
}

/// The client divides by 8192 and centres a text at -1 only; anything else below 0 counts from
/// the right edge.
#[test]
fn a_plugin_text_at_minus_one_is_centred() {
    let mut b = bench();
    b.probe.clear_messages();
    b.run(|_, eng| {
        let spec = HudMessageSpec {
            slot: Some(0),
            channel: 2,
            x: -1.0,
            y: 0.55,
            rgba1: [255, 0, 0, 0],
            rgba2: [255, 255, 250, 0],
            effect: 0,
            fadein: 0.5,
            hold: 6.0,
            fadeout: 0.15,
            fxtime: 6.0,
            text: "text".to_string(),
        };
        send_hud_message(eng, &spec);
    });
    b.step(10);
    let place = b.probe.messages().iter().find_map(|m| match m {
        SvcMessage::TempEntity { te_type, raw } if *te_type == te::TEXTMESSAGE => {
            match TempEffect::parse(*te_type, raw) {
                Ok(TempEffect::TextMessage { x, y, fadeout, .. }) => Some((x, y, fadeout)),
                other => panic!("{other:?}"),
            }
        }
        _ => None,
    });
    // `FixedSigned16` cuts the fraction off: 0.55 * 8192 = 4505.6, 0.15 * 256 = 38.4.
    assert_eq!(place, Some((-8192, 4505, 38)));
}
