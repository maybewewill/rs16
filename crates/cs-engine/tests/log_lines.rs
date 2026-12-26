//! The lines the engine writes to the server's log, as the original's dedicated server does
//! (recorded on 2026-12-26), and who hears them.

mod common;

use std::net::SocketAddr;

use common::Harness;
use cs_engine::{ConsoleOutcome, ServerMap};
use cs_probe::{ProbeClient, ProbeState};
use cs_proto48::handshake::{OobPacket, encode_challenge_rcon, encode_rcon, parse_oob_packet};
use cs_proto48::messages::SvcMessage;
use cs_transport::{LoopbackEndpoint, PacketTransport, PeerAddr, TransportError};

type Probe = ProbeClient<LoopbackEndpoint>;

/// The lines since the last call, without their time.
fn lines(h: &mut Harness) -> Vec<String> {
    let all = h.server.logger_mut().history.drain(..);
    all.map(|l| l.split_once(": ").expect("a time").1.trim_end().to_string())
        .collect()
}

fn say(h: &mut Harness, line: &str) {
    let done = h.server.console_command(line);
    assert!(
        matches!(done, ConsoleOutcome::Output(_)),
        "{line}: {done:?}"
    );
}

#[test]
fn cvars_talk_and_kicks_are_written_like_the_original() {
    let mut h = Harness::new(4);
    say(&mut h, "mp_logfile 0");
    say(&mut h, "log on");
    lines(&mut h);
    for line in [
        "mp_c4timer 40",
        "mp_c4timer 40",
        "sv_password secret",
        "sv_password none",
        "say words of the server",
    ] {
        say(&mut h, line);
    }
    assert_eq!(
        lines(&mut h),
        [
            r#"Server cvar "mp_c4timer" = "40""#,
            r#"Server cvar "sv_password" = "***PROTECTED***""#,
            r#"Server cvar "sv_password" = "***PROTECTED***""#,
            r#"Server say "words of the server""#,
        ]
    );
    let mut a = h.add_probe("a");
    for _ in 0..200 {
        h.step(&mut [&mut a], 1);
        if a.state() == &ProbeState::InGame {
            break;
        }
    }
    let joined = lines(&mut h);
    assert_eq!(joined.len(), 2, "{joined:#?}");
    let (who, address) = joined[0].split_once(" connected, address ").unwrap();
    assert!(
        who.starts_with(r#""a<1><"#) && who.ends_with(r#"><>""#),
        "{who}"
    );
    assert!(
        address.starts_with('"') && address.ends_with('"'),
        "{address}"
    );
    assert_eq!(joined[1], format!("{who} STEAM USERID validated"));
    say(&mut h, "kick a");
    let kicked = lines(&mut h);
    assert_eq!(kicked, [format!(r#"Kick: {who} was kicked by "Console""#)]);
}

#[test]
fn a_new_map_lists_the_cvars_and_hides_the_password() {
    let mut h = Harness::new(4);
    for line in ["mp_logfile 0", "sv_password hiddenpw", "log on"] {
        say(&mut h, line);
    }
    lines(&mut h);
    h.server
        .change_map(ServerMap::stub_with_entities("second", Vec::new()));
    let told = lines(&mut h);
    assert!(told[0].starts_with("Loading map \""), "{told:#?}");
    assert_eq!(told[1], "Server cvars start");
    let end = told.iter().position(|l| l == "Server cvars end").unwrap();
    assert!(told[2..end].iter().all(|l| l.starts_with("Server cvar \"")));
    assert!(told[2..end].is_sorted(), "{told:#?}");
    // Only passwords are hidden, and the mode is the one of the original's server.
    for line in [
        r#"Server cvar "deathmatch" = "1""#,
        r#"Server cvar "max_queries_sec" = "3.0""#,
        r#"Server cvar "sv_password" = "***PROTECTED***""#,
    ] {
        assert!(told.iter().any(|l| l == line), "{line}: {told:#?}");
    }
    assert!(told.last().unwrap().starts_with("Started map \""));
    assert!(told.last().unwrap().contains("(CRC \""), "{told:#?}");
    assert!(told.iter().all(|l| !l.contains("hiddenpw")), "{told:#?}");
}

#[derive(Default)]
struct Net {
    inbound: Vec<(PeerAddr, Vec<u8>)>,
    sent: Vec<(PeerAddr, Vec<u8>)>,
}

impl PacketTransport for Net {
    fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
        self.inbound.pop()
    }
    fn send(&mut self, to: PeerAddr, data: &[u8]) -> Result<(), TransportError> {
        self.sent.push((to, data.to_vec()));
        Ok(())
    }
}

impl Net {
    fn frame(&mut self, h: &mut Harness) -> Vec<(PeerAddr, Vec<u8>)> {
        h.now += 0.01;
        h.server.frame(self, h.now);
        std::mem::take(&mut self.sent)
    }
}

fn at(last: u8) -> PeerAddr {
    PeerAddr::Udp(SocketAddr::from(([198, 51, 100, last], 27500)))
}

#[test]
fn an_address_hears_the_lines_without_a_log_and_no_rcon_password() {
    let (mut h, mut net) = (Harness::new(4), Net::default());
    say(&mut h, "rcon_password topsecret");
    net.inbound.push((at(1), encode_challenge_rcon()));
    let reply = net.frame(&mut h);
    let OobPacket::S2cChallengeRcon(challenge) = parse_oob_packet(&reply[0].1).unwrap() else {
        panic!("no challenge");
    };
    say(&mut h, "logaddress_add 198.51.100.9 27500");
    say(&mut h, "sv_logsecret 77");
    let mut heard = String::new();
    for password in ["topsecret", "wrongsecret"] {
        let asked = encode_rcon(challenge, password, "mp_c4timer 21");
        net.inbound.push((at(1), asked));
        for _ in 0..2 {
            for (to, packet) in net.frame(&mut h) {
                if to == at(9) {
                    assert_eq!(&packet[..7], b"\xff\xff\xff\xffS77");
                    heard += &String::from_utf8_lossy(&packet[7..]);
                }
            }
        }
    }
    // The line feed at the end of the packet is a part of it.
    let rcon =
        format!("Rcon: \"rcon {challenge} \"***\" mp_c4timer 21\n\" from \"198.51.100.1:27500\"");
    assert!(heard.contains(&format!(": {rcon}\n")), "{heard}");
    assert!(
        heard.contains(r#"Server cvar "mp_c4timer" = "21""#),
        "{heard}"
    );
    assert!(heard.contains(&format!(": Bad {rcon}\n")), "{heard}");
    for password in ["topsecret", "wrongsecret"] {
        assert!(!heard.contains(password), "{heard}");
    }
}

#[test]
fn what_rcon_says_has_the_line_end_of_its_packet() {
    let (mut h, mut net) = (Harness::new(4), Net::default());
    for line in ["mp_logfile 0", "rcon_password pw", "log on"] {
        say(&mut h, line);
    }
    net.inbound.push((at(1), encode_challenge_rcon()));
    let reply = net.frame(&mut h);
    let OobPacket::S2cChallengeRcon(challenge) = parse_oob_packet(&reply[0].1).unwrap() else {
        panic!("no challenge");
    };
    lines(&mut h);
    let long = "x".repeat(70);
    let mut said = |text: &str, end: bool| {
        let mut packet = encode_rcon(challenge, "pw", &format!("say {text}"));
        if !end {
            packet.truncate(packet.iter().rposition(|&b| b == b'\n').unwrap());
        }
        net.inbound.push((at(1), packet));
        net.frame(&mut h);
        let all = lines(&mut h);
        all.into_iter()
            .find(|l| l.starts_with("Server say"))
            .unwrap()
    };
    assert_eq!(said("from afar", true), "Server say \"from afar\n\"");
    assert_eq!(said("from afar", false), "Server say \"from afar\"");
    assert_eq!(said("\"in quotes\"", true), "Server say \"in quotes\"\"");
    let cut = format!("Server say \"{}\"", &long[..63]);
    assert_eq!(said(&long, true), cut);
    // A line that is typed has none.
    say(&mut h, "say typed here");
    assert_eq!(lines(&mut h), ["Server say \"typed here\""]);
}

/// As hlds 10210 answered on 2026-12-26.
#[test]
fn every_rcon_packet_is_answered_and_is_one_command() {
    let (mut h, mut net) = (Harness::new(4), Net::default());
    say(&mut h, "rcon_password pw");
    net.inbound.push((at(1), encode_challenge_rcon()));
    let reply = net.frame(&mut h);
    let OobPacket::S2cChallengeRcon(challenge) = parse_oob_packet(&reply[0].1).unwrap() else {
        panic!("no challenge");
    };
    let old = h.server.map_name().to_string();
    let mut ask = |packet: Vec<u8>| {
        net.inbound.push((at(1), packet));
        let sent = net.frame(&mut h);
        let [(_, answer)] = &sent[..] else {
            panic!("{} answers", sent.len());
        };
        let text = answer.strip_prefix(b"\xff\xff\xff\xffl").unwrap();
        String::from_utf8(text.strip_suffix(b"\0\0").unwrap().to_vec()).unwrap()
    };
    for (command, answer) in [
        ("mp_c4timer 44", ""),
        ("nosuchcommand", ""),
        ("", ""),
        ("echo a; echo b", "a; echo b \n"),
        ("mp_c4timer", "\"mp_c4timer\" is \"44\"\n"),
        (
            "changelevel de_dust2",
            &format!("couldn't exec maps/{old}_unload.cfg\ncouldn't exec maps/de_dust2_load.cfg\n"),
        ),
    ] {
        assert_eq!(
            ask(encode_rcon(challenge, "pw", command)),
            answer,
            "{command}"
        );
    }
    for short in ["rcon\n".to_string(), format!("rcon {challenge}\n")] {
        let packet = [b"\xff\xff\xff\xff", short.as_bytes()].concat();
        assert_eq!(ask(packet), "Bad rcon_password.\n", "{short}");
    }
}

#[test]
fn a_refused_player_has_no_validated_id() {
    let mut h = Harness::new(4);
    for line in ["mp_logfile 0", "log on"] {
        say(&mut h, line);
    }
    lines(&mut h);
    h.server.game_mut().refuse = Some("no".to_string());
    let mut a = h.add_probe("a");
    h.step(&mut [&mut a], 60);
    let told = lines(&mut h);
    assert!(
        told.iter().any(|l| l.contains(" connected, address ")),
        "{told:#?}"
    );
    assert!(told.iter().all(|l| !l.contains("validated")), "{told:#?}");
}

/// The lines about cvars in the console of `p`, and none of them twice.
fn told(p: &mut Probe) -> Vec<String> {
    let all = p.messages().iter();
    let lines = all.filter_map(|m| match m {
        SvcMessage::Print(text) if text.contains(" changed to ") => Some(text.clone()),
        _ => None,
    });
    let lines = lines.collect();
    p.clear_messages();
    lines
}

#[test]
fn players_are_told_of_a_changed_server_cvar() {
    let mut h = Harness::new(4);
    let mut a = h.add_probe("a");
    for _ in 0..200 {
        h.step(&mut [&mut a], 1);
        if a.state() == &ProbeState::InGame {
            break;
        }
    }
    // The log is off: that is another matter.
    assert!(!h.server.logger().wanted());
    // One that is still on its way hears nothing.
    let mut late = h.add_probe("late");
    h.step(&mut [&mut a, &mut late], 2);
    assert_ne!(late.state(), &ProbeState::InGame);
    let mut after = |h: &mut Harness, line: &str| {
        told(&mut a);
        say(h, line);
        h.step(&mut [&mut a], 30);
        told(&mut a)
    };
    let changed = "\"mp_c4timer\" changed to \"33\"\n";
    assert_eq!(after(&mut h, "mp_c4timer 33"), [changed]);
    assert!(after(&mut h, "mp_c4timer 33").is_empty(), "the same value");
    let changed = "\"sv_password\" changed to \"***PROTECTED***\"\n";
    assert_eq!(after(&mut h, "sv_password secret"), [changed]);
    assert!(after(&mut h, "mp_timeleft 77").is_empty(), "unlogged");
    assert!(after(&mut h, "sv_skyname night").is_empty(), "not public");
    // The game tells them as well.
    h.server.game_mut().act(|eng| {
        eng.set_cvar("mp_c4timer", "44");
        eng.set_cvar("mp_c4timer", "44");
    });
    let changed = "\"mp_c4timer\" changed to \"44\"\n";
    assert_eq!(after(&mut h, "version"), [changed]);
    assert!(told(&mut late).is_empty());
}

/// `map` is a new server for the original: "Server shutting down" for the players and "Server
/// shutdown" in the log. `changelevel` and `restart` keep everybody.
#[test]
fn the_command_map_sends_everybody_away() {
    let mut h = Harness::new(4);
    say(&mut h, "mp_logfile 0");
    say(&mut h, "log on");
    let mut change = |h: &mut Harness, p: &mut Probe, line: &str| {
        for _ in 0..200 {
            h.step(&mut [&mut *p], 1);
        }
        assert_eq!(p.state(), &ProbeState::InGame, "before {line}");
        lines(h);
        let done = h.server.console_command(line);
        assert!(matches!(done, ConsoleOutcome::ChangeLevel(_)), "{line}");
        h.server.change_map(ServerMap::stub("second"));
        let told = lines(h);
        h.step(&mut [&mut *p], 20);
        let gone = told.iter().position(|l| l == "Server shutdown");
        let loading = told.iter().position(|l| l.starts_with("Loading map"));
        assert!(gone < loading, "{line}: {told:?}");
        gone.is_some()
    };
    let left = ProbeState::Disconnected("Server shutting down".to_string());

    let mut a = h.add_probe("a");
    for line in ["changelevel second", "restart"] {
        assert!(!change(&mut h, &mut a, line), "{line}");
        assert_ne!(a.state(), &left, "{line}");
    }
    assert!(change(&mut h, &mut a, "map second"));
    assert_eq!(a.state(), &left);
    assert_eq!(h.server.client_count(), 0);

    // The next change is an ordinary one again.
    let mut b = h.add_probe("b");
    assert!(!change(&mut h, &mut b, "changelevel second"));
    assert_ne!(b.state(), &left);

    // The host of a local game stays: the client starts a new game itself.
    h.server.set_listen_server(true);
    assert!(!change(&mut h, &mut b, "map second"));
    assert_ne!(b.state(), &left);
}
