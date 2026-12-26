//! The server console: `Server::console_command` driven against probe clients on the loopback.

mod common;

use common::Harness;
use cs_engine::{ClientState, ConsoleOutcome, LogReader, MAX_CONSOLE_LINE};
use cs_probe::{ProbeClient, ProbeState};
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::CsUserMsg;
use cs_transport::{LoopbackEndpoint, PacketTransport, PeerAddr};

type Probe = ProbeClient<LoopbackEndpoint>;

fn joined(h: &mut Harness, name: &str, others: &mut [&mut Probe]) -> Probe {
    let mut probe = h.add_probe(name);
    for _ in 0..300 {
        let mut all: Vec<&mut Probe> = others.iter_mut().map(|p| &mut **p).collect();
        all.push(&mut probe);
        h.step(&mut all, 1);
        if probe.state() == &ProbeState::InGame {
            return probe;
        }
    }
    panic!("{name} did not get in the game: {:?}", probe.state());
}

fn out(h: &mut Harness, line: &str) -> String {
    match h.server.console_command(line) {
        ConsoleOutcome::Output(text) => text,
        other => panic!("{line:?}: expected Output, got {other:?}"),
    }
}

fn prints(p: &Probe) -> Vec<String> {
    p.messages()
        .iter()
        .filter_map(|m| match m {
            SvcMessage::Print(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn status_prints_the_originals_table() {
    let mut h = Harness::new(4);
    let build = h.server.config().build;
    out(&mut h, "hostname Half-Life");
    let head = |players: usize| {
        format!(
            "hostname:  Half-Life\nversion :  48/1.1.2.7 {build} insecure  (10)\n\
             tcp/ip  :  loopback\nmap     :  test at: 0 x, 0 y, 0 z\n\
             players :  {players} active (4 max)\n\n\
             #      name userid uniqueid frag time ping loss adr\n"
        )
    };
    assert_eq!(out(&mut h, "status"), format!("{}0 users\n", head(0)));

    let mut a = joined(&mut h, "Alice", &mut []);
    let mut b = joined(&mut h, "Bob", &mut [&mut a]);
    h.step(&mut [&mut a, &mut b], 5);
    // `status full` is not a form of its own in the original: the same table.
    let text = out(&mut h, "STATUS full");
    let rows = text.strip_prefix(&head(2)).expect(&text);
    let rows: Vec<&str> = rows.lines().collect();
    assert_eq!(rows.len(), 3, "{text}");
    let id_a = h.server.client_userid(0).unwrap();
    let id_b = h.server.client_userid(1).unwrap();
    for (row, start) in [
        (
            rows[0],
            format!("# 1  \"Alice\" {id_a} VALVE_ID_LOOPBACK   0 00:"),
        ),
        (
            rows[1],
            format!("# 2    \"Bob\" {id_b} VALVE_ID_LOOPBACK   0 00:"),
        ),
    ] {
        assert!(row.starts_with(&start), "{row:?}");
        // Ping and loss end the row: a loopback player has no address to show.
        assert!(row.ends_with("    0"), "{row:?}");
    }
    assert_eq!(rows[2], "2 users");

    // One source for the name: the `hostname` cvar. After a console `hostname X`, `status`,
    // the `svc_serverinfo` of the next client and the server's name agree.
    out(&mut h, "hostname \"My Server\"");
    assert_eq!(h.server.hostname(), "My Server");
    assert!(out(&mut h, "status").starts_with("hostname:  My Server\n"));
    let c = joined(&mut h, "Carol", &mut [&mut a, &mut b]);
    let served = c.messages().iter().find_map(|m| match m {
        SvcMessage::ServerInfo(info) => Some(info.hostname.clone()),
        _ => None,
    });
    assert_eq!(served.as_deref(), Some("My Server"));
}

#[test]
fn a_clients_own_status_is_answered_with_the_table() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "Alice", &mut []);
    a.send_stringcmd("status \n");
    h.step(&mut [&mut a], 8);
    let got = prints(&a);
    for line in [
        "#      name userid uniqueid frag time ping loss adr\n",
        "\n",
        "1 users\n",
    ] {
        assert!(got.contains(&line.to_string()), "{line:?} in {got:?}");
    }
    assert!(
        got.iter().any(|l| l.starts_with("# 1  \"Alice\" ")),
        "{got:?}"
    );
}

#[test]
fn status_cleans_client_names() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "Alice", &mut []);
    h.server
        .game_mut()
        .act(|eng| eng.set_client_key(0, "name", "ev\x1b[2Jil\x07\n9 99 \"forged\""));
    h.step(&mut [&mut a], 3);
    let text = out(&mut h, "status");
    assert!(text.contains("\"ev?[2Jil??9 99 \"forged\"\""), "{text:?}");
    assert_eq!(text.lines().count(), 9, "forged line: {text:?}");
    assert!(!text.contains('\x1b') && !text.contains('\x07'));
}

#[test]
fn kick_by_userid_and_name_as_the_originals() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "Alice", &mut []);
    let mut b = joined(&mut h, "Bob", &mut [&mut a]);
    let mut c = joined(&mut h, "Carol", &mut [&mut a, &mut b]);
    let id_a = h.server.client_userid(0).unwrap();
    let id_b = h.server.client_userid(1).unwrap();

    assert_eq!(
        out(&mut h, "kick"),
        "usage:  kick < name > | < # userid >\n"
    );
    // Nobody of that name or number: nothing is said. A bare number is a name.
    for line in [
        "kick 99",
        "kick 2",
        "kick nobody",
        "kick #4242",
        "kick #",
        "kick #x",
        "kick Al",
    ] {
        assert_eq!(out(&mut h, line), "", "{line}");
    }
    assert_eq!(h.server.client_count(), 3);

    // By userid; the reason is the rest of the line as it was typed. Nothing is printed here.
    assert_eq!(
        out(&mut h, &format!("kick #{id_a} too   good \"for here\"")),
        ""
    );
    h.step(&mut [&mut a, &mut b, &mut c], 8);
    assert_eq!(
        a.state(),
        &ProbeState::Disconnected("Kicked :too   good \"for here\"".to_string())
    );
    assert!(
        prints(&a).contains(&"Kicked by Console: too   good \"for here\"\n".to_string()),
        "console print before disconnect lost: {:?}",
        prints(&a)
    );
    assert_eq!(h.server.client_state(0), ClientState::Free);

    // `# <userid>` with the number apart.
    out(&mut h, &format!("kick # {id_b}"));
    h.step(&mut [&mut b, &mut c], 8);
    assert_eq!(b.state(), &ProbeState::Disconnected("Kicked".to_string()));
    assert!(
        prints(&b).contains(&"Kicked by Console\n".to_string()),
        "console print before disconnect lost: {:?}",
        prints(&b)
    );

    // By name, ignoring case.
    out(&mut h, "kick cAROL bye");
    h.step(&mut [&mut c], 8);
    assert_eq!(
        c.state(),
        &ProbeState::Disconnected("Kicked :bye".to_string())
    );
    assert_eq!(h.server.client_count(), 0);
}

#[test]
fn kick_takes_the_first_player_of_the_name() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "Twin", &mut []);
    let mut b = joined(&mut h, "Other", &mut [&mut a]);
    // The engine keeps names unique at connect; a game can still set a duplicate.
    h.server
        .game_mut()
        .act(|eng| eng.set_client_key(1, "name", "twin"));
    h.step(&mut [&mut a, &mut b], 3);
    out(&mut h, "kick TWIN");
    h.step(&mut [&mut a, &mut b], 8);
    assert_eq!(h.server.client_count(), 1);
    assert_eq!(a.state(), &ProbeState::Disconnected("Kicked".to_string()));
    assert_eq!(b.state(), &ProbeState::InGame);
}

#[test]
fn say_reaches_everyone_as_the_hostnames_chat() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "A", &mut []);
    let mut b = joined(&mut h, "B", &mut [&mut a]);
    out(&mut h, "hostname Home");
    let said = |p: &Probe| -> Vec<String> {
        p.messages()
            .iter()
            .filter_map(|m| match m {
                SvcMessage::UserMsg {
                    decoded:
                        CsUserMsg::SayText {
                            sender_id: 0, text, ..
                        },
                    ..
                } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(out(&mut h, "say"), "");
    assert_eq!(out(&mut h, "say hello   \"big world\""), "");
    // A quote in front takes the last character with it.
    assert_eq!(out(&mut h, "say \"quoted line\""), "");
    let long = "x".repeat(80);
    assert_eq!(out(&mut h, &format!("say {long}")), "");
    h.step(&mut [&mut a, &mut b], 8);
    for p in [&a, &b] {
        assert_eq!(
            said(p),
            [
                "\u{1}<Home> hello   \"big world\"\n".to_string(),
                "\u{1}<Home> quoted line\n".to_string(),
                format!("\u{1}<Home> {}\n", "x".repeat(63)),
            ]
        );
    }
}

#[test]
fn changelevel_validates_the_name() {
    let mut h = Harness::new(2);
    assert_eq!(
        h.server.console_command("changelevel de_dust2"),
        ConsoleOutcome::ChangeLevel("de_dust2".to_string())
    );
    assert_eq!(
        h.server.console_command("MAP cs_Office-2"),
        ConsoleOutcome::ChangeLevel("cs_Office-2".to_string())
    );
    let max = "a".repeat(50);
    assert_eq!(
        h.server.console_command(&format!("map {max}")),
        ConsoleOutcome::ChangeLevel(max)
    );
    let invalid = "Invalid map name: use 1 to 64 letters, digits, '_' or '-'\n";
    for (line, expected) in [
        ("changelevel ../x", invalid),
        (
            "changelevel",
            "changelevel <levelname> : continue game on a new level\n",
        ),
        ("map", "map <levelname> : changes server to specified map\n"),
        ("changelevel \"\"", invalid),
        (&format!("changelevel {}", "a".repeat(65)), invalid),
        (
            &format!("map {}", "a".repeat(55)),
            "map change failed: command string is too long.\n",
        ),
        ("changelevel a/b", invalid),
        ("changelevel a\\b", invalid),
        ("changelevel \u{43a}arta", invalid),
        ("changelevel a.bsp", invalid),
    ] {
        assert_eq!(out(&mut h, line), expected, "{line}");
    }
    // `map` takes the file name too; `changelevel` a landmark after the map.
    assert_eq!(
        h.server.console_command("map de_dust.bsp"),
        ConsoleOutcome::ChangeLevel("de_dust".to_string())
    );
    h.server.set_available_maps(vec!["de_dust2".into()]);
    assert_eq!(
        out(&mut h, "map nowhere"),
        "map change failed: 'nowhere' not found on server.\n"
    );
    assert_eq!(
        out(&mut h, "changelevel nowhere"),
        "changelevel failed: 'nowhere' not found on server.\n"
    );
    assert_eq!(
        h.server.console_command("changelevel DE_DUST2 spot"),
        ConsoleOutcome::ChangeLevel("DE_DUST2".to_string())
    );
}

#[test]
fn log_and_logaddress_answer_as_the_originals() {
    let mut h = Harness::new(2);
    assert_eq!(
        out(&mut h, "log"),
        "usage:  log < on | off >\nnot currently logging\n"
    );
    assert_eq!(out(&mut h, "log off"), "");
    assert_eq!(
        out(&mut h, "log maybe"),
        "log:  unknown parameter maybe, 'on' and 'off' are valid\n"
    );
    assert_eq!(out(&mut h, "log on"), "Server logging data to console.\n");
    assert_eq!(
        out(&mut h, "logaddress"),
        "logaddress:  usage\nlogaddress ip port\n"
    );
    assert_eq!(
        out(&mut h, "logaddress 10.0.0.1 x"),
        "logaddress:  must specify a valid port\n"
    );
    assert_eq!(
        out(&mut h, "logaddress nowhere 27500"),
        "logaddress:  unable to resolve nowhere:27500\n"
    );
    assert_eq!(
        out(&mut h, "logaddress 10.0.0.1 27500"),
        "logaddress:  10.0.0.1:27500\n"
    );
    assert_eq!(
        out(&mut h, "logaddress_del 10.0.0.2 27500"),
        "logaddress_del:  No addresses added yet\n"
    );
    assert_eq!(
        out(&mut h, "logaddress_add 10.0.0.2 27500"),
        "logaddress_add:  10.0.0.2:27500\n"
    );
    assert_eq!(
        out(&mut h, "logaddress_add 10.0.0.2 27500"),
        "logaddress_add:  address already in list\n"
    );
    // The one address and the list are apart.
    assert_eq!(
        out(&mut h, "logaddress"),
        "logaddress:  usage\nlogaddress ip port\ncurrent:  10.0.0.1:27500\n"
    );
    assert_eq!(
        out(&mut h, "logaddress_add"),
        "logaddress_add:  usage\nlogaddress_add ip port\ncurrent:  10.0.0.2:27500\n"
    );
    assert_eq!(
        out(&mut h, "logaddress_del 10.0.0.3 27500"),
        "logaddress_del:  Couldn't find address in list\n"
    );
    assert_eq!(
        out(&mut h, "logaddress_del localhost 1"),
        "logaddress_del:  Couldn't find address in list\n"
    );
    assert_eq!(
        out(&mut h, "logaddress_del 10.0.0.2 27500"),
        "deleting:  10.0.0.2:27500\n"
    );
    // What is logged goes to the one address and to each of the list.
    out(&mut h, "logaddress_add 10.0.0.2 27500");
    out(&mut h, "say hi");
    let tap = h.step_tapped(&mut []);
    for last in [1, 2] {
        let to = PeerAddr::Udp(std::net::SocketAddr::from(([10, 0, 0, last], 27500)));
        assert!(tap.sent_to(to) > 0, "{to:?}");
    }
    assert_eq!(out(&mut h, "log off"), "Server logging disabled.\n");
}

/// The hub with every peer seen as a computer elsewhere: probe `n` is `10.0.0.n`.
struct Remote<'a>(&'a mut cs_transport::LoopbackHub);

impl PacketTransport for Remote<'_> {
    fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
        let (from, data) = self.0.recv()?;
        let from = match from {
            PeerAddr::Loopback(n) => {
                PeerAddr::Udp(std::net::SocketAddr::from(([10, 0, 0, n as u8], 27005)))
            }
            other => other,
        };
        Some((from, data))
    }

    fn send(&mut self, to: PeerAddr, data: &[u8]) -> Result<(), cs_transport::TransportError> {
        let to = match to {
            PeerAddr::Udp(a) => match a.ip() {
                std::net::IpAddr::V4(ip) => PeerAddr::Loopback(ip.octets()[3].into()),
                std::net::IpAddr::V6(_) => to,
            },
            other => other,
        };
        self.0.send(to, data)
    }
}

fn step_remote(h: &mut Harness, probes: &mut [&mut Probe], frames: usize) {
    for _ in 0..frames {
        h.now += 0.01;
        for probe in probes.iter_mut() {
            probe.pump(h.now);
        }
        h.server.frame(&mut Remote(&mut h.hub), h.now);
    }
}

#[test]
fn a_player_elsewhere_cannot_kick_and_the_filter_list_can_be_who_stays() {
    let mut h = Harness::new(4);
    let mut a = h.add_probe("Alice");
    step_remote(&mut h, &mut [&mut a], 300);
    let mut b = h.add_probe("Bob");
    step_remote(&mut h, &mut [&mut a, &mut b], 300);
    assert_eq!(
        (a.state(), b.state()),
        (&ProbeState::InGame, &ProbeState::InGame)
    );

    a.send_stringcmd("kick Bob");
    step_remote(&mut h, &mut [&mut a, &mut b], 20);
    assert_eq!(h.server.client_count(), 2);
    assert!(
        prints(&a)
            .contains(&"You can't 'kick' because you are not a server operator\n".to_string()),
        "{:?}",
        prints(&a)
    );

    // With `sv_filterban` 0 a new filter drops those it does not name.
    out(&mut h, "sv_filterban 0");
    assert_eq!(out(&mut h, "addip 0 10.0.0.1"), "");
    step_remote(&mut h, &mut [&mut a, &mut b], 20);
    assert_eq!(a.state(), &ProbeState::InGame);
    assert_eq!(
        b.state(),
        &ProbeState::Disconnected("Added to banned list".to_string())
    );
}

#[test]
fn ban_times_are_read_as_far_as_they_are_numbers() {
    let mut h = Harness::new(2);
    out(&mut h, "banid 30m STEAM_0:0:7");
    out(&mut h, "banid 0x10 STEAM_0:0:8");
    out(&mut h, "banid x STEAM_0:0:9");
    assert_eq!(
        out(&mut h, "listid"),
        "UserID filter list: 3 entries\n1 STEAM_0:0:7 : 30.000 min\n2 STEAM_0:0:8 : 16.000 min\n3 STEAM_0:0:9 : permanent\n"
    );
}

#[test]
fn the_ban_commands_answer_as_the_originals() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "Alice", &mut []);
    let mut b = joined(&mut h, "Bob", &mut [&mut a]);
    let id_a = h.server.client_userid(0).unwrap();
    for (line, said) in [
        ("listid", "UserID filter list: empty\n"),
        ("listip", "IP filter list: empty\n"),
        (
            "banid",
            "Usage:  banid <minutes> <uniqueid or #userid> { kick }\nUse 0 minutes for permanent\n",
        ),
        ("banid 0 #999", "SV_BanId_f:  Couldn't find #userid 999\n"),
        ("banid 0 #", "Insufficient arguments to banid\n"),
        ("banid 15 STEAM_0:0:5", ""),
        ("banid 0 STEAM_0:0:6", ""),
        (
            "listid",
            "UserID filter list: 2 entries\n1 STEAM_0:0:5 : 15.000 min\n2 STEAM_0:0:6 : permanent\n",
        ),
        ("removeid", "Usage:  removeid <uniqueid | #slotnumber>\n"),
        ("removeid #3", "SV_RemoveId_f:  invalid slot #3\n"),
        (
            "removeid #1",
            "UserID filter removed for #1, id STEAM_0:0:5\n",
        ),
        (
            "removeid STEAM_0:0:6",
            "UserID filter removed for STEAM_0:0:6\n",
        ),
        (
            "removeid STEAM_0:0:6",
            "removeid: couldn't find STEAM_0:0:6\n",
        ),
        (
            "addip 0",
            "Usage: addip <minutes> <ipaddress>\nUse 0 minutes for permanent\n",
        ),
        (
            "addip 0 x",
            "Bad filter address: x\nInvalid IP address!\nUsage: addip <minutes> <ipaddress>\nUse 0 minutes for permanent\n",
        ),
        ("addip 10 198.51.100.7", ""),
        ("listip", "IP filter list:\n198. 51.100.  7 : 10.000 min\n"),
        ("removeip 198.51.100.7", "IP filter removed.\n"),
        (
            "removeip 198.51.100.7",
            "removeip: couldn't find 198.51.100.7.\n",
        ),
        ("removeip zzz", "Bad filter address: zzz\n"),
        ("bannedcfgfile pwned.txt", ""),
        (
            "writeid",
            "Couldn't open pwned.txt (wrong file extension, must be .cfg).\n",
        ),
        ("bannedcfgfile ../x.cfg", ""),
        (
            "writeid",
            "Couldn't open ../x.cfg (contains illegal characters).\n",
        ),
        ("bannedcfgfile \"\"", ""),
        (
            "writeid",
            "Couldn't open banned config file, no file name specified.\n",
        ),
    ] {
        assert_eq!(out(&mut h, line), said, "{line}");
    }

    assert_eq!(out(&mut h, &format!("banid 0 #{id_a} kick")), "");
    h.step(&mut [&mut a, &mut b], 8);
    assert_eq!(
        a.state(),
        &ProbeState::Disconnected("Kicked and banned".to_string())
    );
    assert!(
        prints(&a).contains(
            &"You have been kicked and banned permanently by the server op.\n".to_string()
        ),
        "{:?}",
        prints(&a)
    );

    // A new filter drops the players it catches.
    for n in 0..8 {
        assert_eq!(out(&mut h, &format!("addip 0 loopback:{n}")), "");
    }
    h.step(&mut [&mut b], 8);
    assert_eq!(
        b.state(),
        &ProbeState::Disconnected("Added to banned list".to_string())
    );
    assert_eq!(h.server.client_count(), 0);
}

#[test]
fn a_clients_tell_and_dropclient_are_the_engines() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "Alice", &mut []);
    let mut b = joined(&mut h, "Bob", &mut [&mut a]);
    let told = |p: &Probe| -> Vec<String> {
        p.messages()
            .iter()
            .filter_map(|m| match m {
                SvcMessage::UserMsg {
                    decoded:
                        CsUserMsg::SayText {
                            sender_id: 0, text, ..
                        },
                    ..
                } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    a.send_stringcmd("tell bob not the case of the name");
    a.send_stringcmd("tell Bob are you there");
    a.send_stringcmd("showinfo \n");
    h.step(&mut [&mut a, &mut b], 10);
    // The name is found whatever its case, and is left out of what was typed.
    assert_eq!(
        told(&b),
        [
            "Alice TELL:  not the case of the name\n".to_string(),
            "Alice TELL:  are you there\n".to_string(),
        ]
    );
    assert!(told(&a).is_empty());
    assert!(h.server.game().server_commands.is_empty());

    // A client's `stat` is the table without the addresses.
    a.send_stringcmd("stat");
    h.step(&mut [&mut a, &mut b], 10);
    let rows = prints(&a);
    assert!(
        rows.iter()
            .any(|line| line.contains("\"Bob\"")
                && line.ends_with(&format!("\t{}\n", " ".repeat(21))))
            && rows.contains(&"2 users\n".to_string()),
        "{rows:?}"
    );

    b.send_stringcmd("dropclient \n");
    h.step(&mut [&mut a, &mut b], 10);
    assert!(
        prints(&a).contains(&"Bob dropped\n".to_string()),
        "{:?}",
        prints(&a)
    );
    assert_eq!(
        b.state(),
        &ProbeState::Disconnected("Client sent 'drop'".to_string())
    );
    assert_eq!(h.server.client_count(), 1);
}

#[test]
fn a_listen_servers_console_kicks_in_the_hosts_name() {
    let mut h = Harness::new(4);
    h.server.set_listen_server(true);
    let mut host = joined(&mut h, "Host", &mut []);
    h.server.game_mut().act(|eng| {
        eng.create_fake_client("Bot");
    });
    h.step(&mut [&mut host], 3);
    assert_eq!(
        out(&mut h, "kick Host"),
        "The local player cannot be kicked!\n"
    );
    out(&mut h, "log on");
    assert_eq!(out(&mut h, "kick Bot"), "");
    assert!(
        h.server
            .logger()
            .history
            .iter()
            .any(|l| l.contains("was kicked by \"Host\"")),
        "{:?}",
        h.server.logger().history
    );
}

#[test]
fn quit_and_exit_are_quit() {
    let mut h = Harness::new(2);
    assert_eq!(h.server.console_command("quit"), ConsoleOutcome::Quit);
    assert_eq!(
        h.server.console_command("  Exit  now"),
        ConsoleOutcome::Quit
    );
}

#[test]
fn cvars_can_be_read_and_set() {
    let mut h = Harness::new(2);
    let before = h.server.console_command("sv_gravity");
    assert_eq!(
        before,
        ConsoleOutcome::Output("\"sv_gravity\" is \"800\"\n".to_string())
    );
    assert_eq!(out(&mut h, "sv_gravity 600 extra ignored"), "");
    assert_eq!(out(&mut h, "SV_Gravity"), "\"sv_gravity\" is \"600\"\n");
    assert_eq!(out(&mut h, "sv_gravity \"700\""), "");
    assert_eq!(out(&mut h, "sv_gravity"), "\"sv_gravity\" is \"700\"\n");
    // The original says nothing of what it does not know.
    assert_eq!(out(&mut h, "nosuch 1"), "");
    assert_eq!(out(&mut h, "nosuch"), "");
}

#[test]
fn a_part_of_an_address_bans_the_whole_net() {
    let mut h = Harness::new(2);
    assert_eq!(out(&mut h, "addip 5 10.1.3"), "");
    assert_eq!(out(&mut h, "addip 0 172"), "");
    let list = "IP filter list:\n 10.  1.  3.  0 : 5.000 min\n172.  0.  0.  0 : permanent\n";
    assert_eq!(out(&mut h, "listip"), list);
    let from = |a, b, c, d| PeerAddr::Udp(std::net::SocketAddr::from(([a, b, c, d], 27005)));
    let mut bans = cs_engine::bans::BanList::default();
    bans.add_ip(0.0, "10.1.3", 0.0).expect("a net");
    assert!(bans.is_ip_banned(&from(10, 1, 3, 200), 1.0));
    assert!(!bans.is_ip_banned(&from(10, 1, 4, 200), 1.0));
    assert!(bans.write_ip_cfg(1.0).contains("addip 0.0 10.1.3.0\n"));
    // The same net written in full is the same entry.
    assert_eq!(out(&mut h, "addip 0 10.1.3.0"), "");
    assert_eq!(out(&mut h, "removeip 10.1.3.0"), "IP filter removed.\n");
    assert_eq!(out(&mut h, "removeip 172"), "IP filter removed.\n");
    assert_eq!(out(&mut h, "listip"), "IP filter list: empty\n");
    for bad in ["10.1.x", "10..1", "300", "1.2.3.4.5", "10."] {
        assert!(out(&mut h, &format!("addip 0 {bad}")).starts_with("Bad filter address"));
    }
}

#[test]
fn an_alias_is_listed_and_run() {
    let mut h = Harness::new(2);
    let head = "Current alias commands:\n";
    assert_eq!(out(&mut h, "alias"), head);
    assert_eq!(
        out(&mut h, "alias low \"sv_gravity 300; echo floating\""),
        ""
    );
    assert_eq!(out(&mut h, "alias hi echo hi"), "");
    assert_eq!(
        out(&mut h, "alias"),
        format!("{head}hi : echo hi \n\nlow : sv_gravity 300; echo floating \n\n")
    );
    assert_eq!(out(&mut h, "LOW"), "floating \n");
    assert_eq!(h.server.cvar_str("sv_gravity"), "300");
    // A second one of the name takes the place of the first.
    assert_eq!(out(&mut h, "alias low echo again"), "");
    assert_eq!(out(&mut h, "low"), "again \n");
    assert_eq!(out(&mut h, "alias low"), "");
    assert_eq!(out(&mut h, "low"), "");
    // One that calls itself comes to an end.
    out(&mut h, "alias loop \"loop; echo x\"");
    assert!(out(&mut h, "loop").ends_with("x \n"));

    let invalid = "Alias name is invalid\n";
    assert_eq!(out(&mut h, "alias sv_gravity echo"), invalid);
    assert_eq!(out(&mut h, "alias _special echo"), invalid);
    assert_eq!(
        out(&mut h, &format!("alias {} echo", "a".repeat(32))),
        "Alias name is too long\n"
    );
}

#[test]
fn game_commands_are_dispatched() {
    let mut h = Harness::new(2);
    assert_eq!(out(&mut h, "gamecmd 1 \"two words\""), "game says hi\n");
    assert_eq!(
        h.server.game().server_commands,
        vec![vec![
            "gamecmd".to_string(),
            "1".to_string(),
            "two words".to_string()
        ]]
    );
    // The game's text is cleaned of control characters but keeps its newlines.
    assert_eq!(out(&mut h, "gameesc"), "a?[31mb\nc");
    // Engine commands and cvars come first; the game is not asked.
    h.server.game_mut().server_commands.clear();
    out(&mut h, "status");
    out(&mut h, "sv_gravity");
    assert!(h.server.game().server_commands.is_empty());
    // An unclaimed command is offered to the game.
    assert_eq!(out(&mut h, "bogus\x1b[1m"), "");
    assert_eq!(h.server.game().server_commands.len(), 1);
}

#[test]
fn hostile_console_input_is_harmless() {
    let mut h = Harness::new(4);
    let mut a = joined(&mut h, "Alice", &mut []);
    let huge = "x".repeat(100 * 1024);
    let multibyte = "\u{44f}".repeat(MAX_CONSOLE_LINE); // cut lands inside a character
    let lines = [
        "".to_string(),
        "   \t ".to_string(),
        huge.clone(),
        format!("say {huge}"),
        format!("kick {huge}"),
        format!("sv_gravity {huge}"),
        format!("say {multibyte}"),
        "say \"unclosed quote".to_string(),
        "kick \"".to_string(),
        "\"".to_string(),
        "\"\"".to_string(),
        "say a\0kick 1".to_string(),
        "\0".to_string(),
        "\x01\x02\x1b[2J\x7f".to_string(),
        "kick".to_string(),
        "kick #".to_string(),
        "kick #99999999999999999999".to_string(),
        "kick 99999999999999999999".to_string(),
        "kick -1".to_string(),
        "changelevel".to_string(),
        "map \"\"".to_string(),
        "status extra args".to_string(),
        "\u{feff}status".to_string(),
    ];
    for line in &lines {
        match h.server.console_command(line) {
            ConsoleOutcome::Output(text) => {
                assert!(
                    !text.chars().any(|c| (c < ' ' && c != '\n') || c == '\x7f'),
                    "control character in the output for {:.40?}",
                    line
                );
            }
            other => panic!("{:.40?}: {other:?}", line),
        }
        h.step(&mut [&mut a], 1);
    }
    // NUL cut the line: nothing after it ran, and the client is still in the game.
    h.step(&mut [&mut a], 10);
    assert_eq!(a.state(), &ProbeState::InGame);
    assert_eq!(h.server.client_count(), 1);
    // The NUL cut: nothing after the NUL is parsed.
    assert_eq!(out(&mut h, "sv_gravity 5\0 7"), "");
    assert_eq!(out(&mut h, "sv_gravity"), "\"sv_gravity\" is \"5\"\n");
    // The length clip: a command that starts after the limit never runs...
    let late = format!("{}kick 1", " ".repeat(MAX_CONSOLE_LINE + 6));
    assert_eq!(out(&mut h, &late), "");
    // ...and a long value is cut at the limit minus the prefix.
    assert_eq!(out(&mut h, &format!("sv_gravity {}", "9".repeat(2000))), "");
    assert_eq!(
        out(&mut h, "sv_gravity").len(),
        "\"sv_gravity\" is \"\"\n".len() + MAX_CONSOLE_LINE - "sv_gravity ".len()
    );
    h.step(&mut [&mut a], 5);
    assert_eq!(a.state(), &ProbeState::InGame);
    // A blank line and an empty quoted name are no-ops.
    assert_eq!(out(&mut h, "  "), "");
    assert_eq!(out(&mut h, "\"\""), "");
    // The line is cut at the limit: the long `say` arrived with a bounded text.
    let said = prints(&a);
    assert!(
        said.iter().all(|t| t.len() <= MAX_CONSOLE_LINE + 16),
        "{}",
        said.len()
    );
}

#[test]
fn the_game_can_ask_for_a_map_change() {
    let mut h = Harness::new(2);
    assert_eq!(h.server.take_pending_change_level(), None);
    let accepted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = std::rc::Rc::clone(&accepted);
    h.server.game_mut().act(move |eng| {
        let mut sink = sink.borrow_mut();
        // Names the console's `changelevel` refuses are ignored and nothing is recorded.
        for bad in ["", "../x", "a/b", "a b", "a.bsp", &"a".repeat(65)] {
            sink.push(eng.change_level(bad));
        }
        sink.push(eng.change_level("de_dust2"));
        // The last valid request wins.
        sink.push(eng.change_level("cs_office"));
        sink.push(eng.change_level("not/valid"));
    });
    h.step(&mut [], 1);
    assert_eq!(
        *accepted.borrow(),
        [false, false, false, false, false, false, true, true, false]
    );
    assert_eq!(
        h.server.take_pending_change_level(),
        Some("cs_office".to_string())
    );
    // Taken once.
    assert_eq!(h.server.take_pending_change_level(), None);
}

#[test]
fn server_admin_commands_maps_version_ping_stats_user_serverinfo_localinfo_dropclient_pause_resetrcon_tell()
 {
    let mut h = Harness::new(4);
    h.server.set_available_maps(vec![
        "de_dust2".into(),
        "cs_office".into(),
        "de_inferno".into(),
    ]);
    let mut a = joined(&mut h, "Alice", &mut []);
    let mut b = joined(&mut h, "Bob", &mut [&mut a]);
    h.step(&mut [&mut a, &mut b], 5);

    let header = "-------------\n";
    assert_eq!(
        out(&mut h, "maps *"),
        format!("{header}cs_office.bsp\nde_dust2.bsp\nde_inferno.bsp\n")
    );
    // The start of the file name, not any part of it.
    assert_eq!(
        out(&mut h, "maps DE_"),
        format!("{header}de_dust2.bsp\nde_inferno.bsp\n")
    );
    assert_eq!(out(&mut h, "maps office"), header);
    assert_eq!(
        out(&mut h, "maps"),
        "Usage:  maps <substring>\nmaps * for full listing\n"
    );

    let build = h.server.config().build;
    assert_eq!(
        out(&mut h, "version"),
        format!(
            "Protocol version 48\nExe version 1.1.2.7 (cstrike)\nExe build: 19:00:16 Oct  7 2024 ({build})\n"
        )
    );

    // The number of slots stays what it was at the start.
    let slots = h.server.config().max_clients;
    for name in ["maxplayers", "maxplayers 5 6"] {
        let text = format!("\"maxplayers\" is \"{slots}\"\n");
        assert_eq!(out(&mut h, name), text);
    }
    assert_eq!(
        out(&mut h, "maxplayers 5"),
        "maxplayers cannot be changed while a server is running.\n"
    );

    // Typed at the console these go on to a server, which this one is not connected to.
    for name in [
        "ping",
        "pause",
        "tell",
        "showinfo",
        "dropclient",
        "god",
        "notarget",
        "fly",
        "noclip",
    ] {
        assert_eq!(
            out(&mut h, &format!("{name} 1 x")),
            format!("Can't \"{name}\", not connected\n")
        );
    }
    assert!(!h.server.is_paused());
    assert_eq!(h.server.client_count(), 2);
    assert_eq!(out(&mut h, "fullinfo"), "fullinfo <complete info string>\n");
    assert_eq!(out(&mut h, "heartbeat"), "");
    assert_eq!(out(&mut h, "echo a  \"b c\""), "a b c \n");

    let stats_out = out(&mut h, "stats");
    assert!(
        stats_out.contains("CPU") && stats_out.contains("FPS"),
        "{stats_out}"
    );
    let stat_out = out(&mut h, "stat");
    let columns = "# \tname     \tuserid \tuniqueid            \tfrag\ttime    \tping\tloss\tadr                  \n";
    assert!(stat_out.contains(columns), "{stat_out:?}");
    let ids = [0, 1].map(|s| h.server.client_userid(s).unwrap());
    let row = format!(
        "1 \t\"Alice\"  \t{:<7}\tVALVE_ID_LOOPBACK   \t0   \t00:",
        ids[0]
    );
    assert!(stat_out.contains(&row), "{stat_out:?}");
    assert!(
        stat_out.ends_with("\tloopback             \n2 users\n"),
        "{stat_out:?}"
    );

    assert_eq!(
        out(&mut h, "users"),
        format!(
            "userid : uniqueid : name\n------ : ---------: ----\n\
             {:>6} : VALVE_ID_LOOPBACK : Alice\n{:>6} : VALVE_ID_LOOPBACK : Bob\n2 users\n",
            ids[0], ids[1]
        )
    );
    assert_eq!(out(&mut h, "user"), "Usage: user <username / userid>\n");
    assert_eq!(out(&mut h, "user alice"), "User not in server.\n");
    let user_out = out(&mut h, &format!("user {}", ids[0]));
    assert!(
        user_out.contains("name                Alice\n"),
        "{user_out}"
    );
    assert_eq!(out(&mut h, "user Alice"), user_out);

    // The game directory and what was set here, not every cvar of the server.
    let sinfo = "Server info settings:\n*gamedir            cstrike\n";
    assert_eq!(out(&mut h, "serverinfo"), sinfo);
    assert_eq!(out(&mut h, "serverinfo zz 5"), "");
    assert_eq!(
        out(&mut h, "serverinfo"),
        format!("{sinfo}zz                  5\n")
    );

    assert_eq!(out(&mut h, "localinfo"), "Local info settings:\n");
    assert_eq!(out(&mut h, "localinfo nextmap de_nuke"), "");
    assert_eq!(
        out(&mut h, "localinfo"),
        "Local info settings:\nnextmap             de_nuke\n"
    );
    assert_eq!(
        out(&mut h, "localinfo nextmap"),
        "usage: localinfo [ <key> <value> ]\n"
    );
    assert_eq!(
        out(&mut h, "setmaster"),
        "Usage:\nSetmaster <enable | disable>\n"
    );
    assert_eq!(out(&mut h, "setmaster disable"), "");

    // A client's own `ping`, and a `kick` from the computer the server runs on.
    a.clear_messages();
    a.send_stringcmd("ping \n");
    h.step(&mut [&mut a, &mut b], 8);
    assert!(prints(&a).contains(&"Client ping times:\n".to_string()));
    assert!(
        prints(&a).iter().any(|t| t.ends_with(" Bob\n")),
        "{:?}",
        prints(&a)
    );

    assert!(
        out(&mut h, "resetrcon").contains("RCON"),
        "resetrcon output"
    );

    match h.server.console_command("changelevel2 de_dust2") {
        ConsoleOutcome::ChangeLevel(m) => assert_eq!(m, "de_dust2"),
        other => panic!("expected ChangeLevel, got {other:?}"),
    }

    a.send_stringcmd("kick Bob");
    h.step(&mut [&mut a, &mut b], 8);
    assert_eq!(b.state(), &ProbeState::Disconnected("Kicked".to_string()));
    assert!(prints(&b).contains(&"Kicked by Alice\n".to_string()));
    assert_eq!(h.server.client_count(), 1);
}

#[test]
fn a_line_of_the_game_runs_when_the_next_frame_starts() {
    let mut h = Harness::new(2);
    h.server.game_mut().act(|eng| {
        eng.watch_log(LogReader::Amxx, true);
        eng.server_command("hostname \"Set by the game\"");
        eng.server_command("no_such_command; hostname");
        assert_ne!(eng.cvar_str("hostname").as_deref(), Some("Set by the game"));
        eng.log_print("World triggered \"Test\"");
        assert_eq!(
            eng.take_watched_log(LogReader::Amxx),
            ["World triggered \"Test\""]
        );
        assert!(eng.take_watched_log(LogReader::Amxx).is_empty());
        assert!(eng.take_watched_log(LogReader::Plugins).is_empty());
    });
    h.step(&mut [], 1);
    assert_ne!(h.server.cvar_str("hostname"), "Set by the game");
    h.step(&mut [], 1);
    assert_eq!(h.server.cvar_str("hostname"), "Set by the game");
}

#[test]
fn flags_of_a_cvar_are_the_ones_of_the_original() {
    let mut h = Harness::new(2);
    h.server.game_mut().act(|eng| {
        const FCVAR_SERVER: i32 = 1 << 2;
        const FCVAR_PROTECTED: i32 = 1 << 5;
        assert!(eng.register_cvar("test_new", "1", FCVAR_SERVER));
        assert!(!eng.register_cvar("test_new", "2", 0));
        assert_eq!(eng.cvar_str("test_new").as_deref(), Some("1"));
        assert_eq!(eng.cvar_flags("test_new"), Some(FCVAR_SERVER));
        eng.set_cvar_flags("test_new", FCVAR_SERVER | FCVAR_PROTECTED);
        assert_eq!(
            eng.cvar_flags("test_new"),
            Some(FCVAR_SERVER | FCVAR_PROTECTED)
        );
        assert_eq!(eng.cvar_flags("test_none"), None);
    });
    h.step(&mut [], 1);
}
