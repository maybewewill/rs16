//! `py`, `py_file` and `py_clear`: Python that who runs the server types, and who may not.

mod bench;
mod plain;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use cs_amxx::amxxfile::build_test_amxx_plugin;
use cs_amxx::vm::op::*;
use cs_engine::downloads::ServerFileProvider;
use cs_engine::{ConsoleOutcome, Operator, ServerAssets};
use cs_mod_host::{CONSOLE_ID, PythonLines, ServerModHost};
use cs_mod_py::attach_python_runtime;
use cs_proto48::handshake::{OobPacket, encode_challenge_rcon, encode_rcon, parse_oob_packet};
use cs_transport::{PacketTransport, PeerAddr, TransportError};

use plain::Bench;

fn host(who: PythonLines) -> ServerModHost {
    let mut host = ServerModHost::new().with_python_lines(who);
    attach_python_runtime(&mut host);
    host
}

fn bench(who: PythonLines) -> Bench {
    Bench::with_host(host(who), &[], ServerAssets::default())
}

fn text(outcome: ConsoleOutcome) -> String {
    match outcome {
        ConsoleOutcome::Output(text) => text.trim_end().to_string(),
        other => panic!("{other:?}"),
    }
}

/// Types a line at the server.
fn typed(b: &mut Bench, line: &str) -> String {
    text(b.server.operator_command(line, Operator::Here))
}

#[derive(Default)]
struct Wire {
    inbound: VecDeque<(PeerAddr, Vec<u8>)>,
    sent: Vec<Vec<u8>>,
}

impl PacketTransport for Wire {
    fn recv(&mut self) -> Option<(PeerAddr, Vec<u8>)> {
        self.inbound.pop_front()
    }
    fn send(&mut self, _: PeerAddr, data: &[u8]) -> Result<(), TransportError> {
        self.sent.push(data.to_vec());
        Ok(())
    }
}

/// Sends a line with the rcon password as a tool on the network does it.
fn rcon(b: &mut Bench, line: &str) -> String {
    let _ = b.server.console_command("rcon_password topsecret");
    // The server answers one address only so often.
    let house = (b.now * 100.0) as u32 % 250;
    let from = PeerAddr::Udp(SocketAddr::from(([198, 51, 100, house as u8], 1111)));
    let mut wire = Wire::default();
    let mut ask = |b: &mut Bench, data: Vec<u8>| {
        wire.sent.clear();
        wire.inbound.push_back((from, data));
        b.now += 0.01;
        b.server.frame(&mut wire, b.now);
        wire.sent.concat()
    };
    let reply = ask(b, encode_challenge_rcon());
    let Ok(OobPacket::S2cChallengeRcon(challenge)) = parse_oob_packet(&reply) else {
        panic!("{reply:?}");
    };
    let reply = ask(b, encode_rcon(challenge, "topsecret", line));
    String::from_utf8_lossy(&reply).to_string()
}

/// A line whose effect can be seen from outside.
const MARK: &str = "py mod.storage.set('mark', 'yes')";

fn marked(b: &Bench) -> bool {
    let stored = b.server.game().host.stored(CONSOLE_ID);
    stored.is_some_and(|s| s.contains_key("mark"))
}

#[test]
fn a_line_shows_its_value_and_names_stay() {
    let mut b = bench(PythonLines::Here);
    let who = b.join("Tester", 1, false);
    b.run(1.0);
    assert_eq!(typed(&mut b, "py 6 * 7"), "42");
    assert_eq!(typed(&mut b, "py _ + 1"), "43");
    assert_eq!(typed(&mut b, "py x = 'a; b'"), "");
    assert_eq!(typed(&mut b, "PY x"), "'a; b'");
    assert_eq!(
        typed(&mut b, "py print(\"one\"); print('two'); 3"),
        "one\ntwo\n3"
    );
    let long = "1,".repeat(1000);
    let sum = typed(&mut b, &format!("py sum([{long}])"));
    assert_eq!(sum, "1000", "no cut at 1024 letters");
    let list = typed(&mut b, "py mod.players()");
    assert!(
        list.starts_with("[<Player 0 'Tester', T, 100 hp>"),
        "{list}"
    );
    assert_eq!(typed(&mut b, "py p = mod.players()[0]"), "");
    // It happens at once, not with the next frame.
    typed(&mut b, "py p.set_health(55)");
    assert_eq!(typed(&mut b, "py p.health"), "55.0");
    b.players[who].seen.clear();
    typed(&mut b, "py p.chat('hello from the console')");
    b.run(0.2);
    b.expect_seen(who, "the line", "chat", "hello from the console");
    b.server.change_map(plain::map("de_dust2"));
    b.run(0.5);
    assert_eq!(typed(&mut b, "py x"), "'a; b'", "after a new map");
    b.finish();
}

#[test]
fn errors_are_short_and_stop_nothing() {
    let mut b = bench(PythonLines::Here);
    assert_eq!(
        typed(&mut b, "py nobody"),
        "NameError: name 'nobody' is not defined"
    );
    let reply = typed(&mut b, "py (1 +");
    assert!(reply.starts_with("SyntaxError: "), "{reply}");
    assert_eq!(reply.lines().count(), 1, "{reply}");
    typed(&mut b, "py def half(n): return n // 0");
    let reply = typed(&mut b, "py half(3)");
    assert!(reply.starts_with("in half: ZeroDivisionError"), "{reply}");
    for _ in 0..200 {
        typed(&mut b, "py nobody");
    }
    assert_eq!(typed(&mut b, "py 1"), "1");
    b.finish();
}

#[test]
fn a_loop_without_an_end_is_cut() {
    let mut b = bench(PythonLines::Here);
    for _ in 0..30 {
        let start = Instant::now();
        let reply = typed(&mut b, "py while True: pass");
        assert!(reply.starts_with("stopped: it took too long"), "{reply}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    assert_eq!(typed(&mut b, "py 1"), "1", "the lines go on");
    b.finish();
}

#[test]
fn a_line_is_cut_by_the_clock_too() {
    let mut b = bench(PythonLines::Here);
    // A function that costs little and takes long: by the cost alone it takes minutes here.
    typed(&mut b, "py words = ['word'] * 20000");
    let start = Instant::now();
    let reply = typed(&mut b, "py while True: json.dumps(words)");
    assert!(reply.starts_with("stopped: it took too long"), "{reply}");
    assert!(start.elapsed() < Duration::from_secs(20), "{start:?}");
    b.finish();
}

#[test]
fn hooks_and_commands_of_a_line_work_at_once_until_they_are_cleared() {
    let folder = std::env::temp_dir().join(format!("typed-lines-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("configs/py")).unwrap();
    std::fs::write(
        folder.join("configs/py/hello.py"),
        "@mod.chat_command('/hello')\ndef hello(e):\n    mod.player(e.slot).chat('hi there')\n\n\
         @mod.hook(HookId.PLAYER_PRE_THINK)\ndef think(e):\n    \
         mod.storage.set('thought', 'yes')\n",
    )
    .unwrap();
    std::fs::write(folder.join("configs/py/broken.py"), "a = 1\nb = nobody\n").unwrap();
    let mut b = bench(PythonLines::Here);
    b.server.game_mut().host.load_configs_dir(&folder);
    let who = b.join("Tester", 1, false);
    assert_eq!(typed(&mut b, "py_file hello"), "");
    b.expect(who, "say /hello", "chat", "hi there");
    let stored = |b: &Bench, key: &str| {
        let stored = b.server.game().host.stored(CONSOLE_ID);
        stored.is_some_and(|s| s.contains_key(key))
    };
    assert!(stored(&b, "thought"));
    typed(
        &mut b,
        "py mod.set_timer(0.2, lambda: mod.storage.set('timer', 'yes'))",
    );
    b.run(0.5);
    assert!(stored(&b, "timer"));

    assert_eq!(typed(&mut b, "py_clear"), "cleared");
    b.players[who].seen.clear();
    b.send(who, "say /hello");
    let seen = plain::seen(&b, who, "chat");
    assert!(!seen.iter().any(|l| l.contains("hi there")), "{seen:?}");
    assert!(typed(&mut b, "py hello").starts_with("NameError"));

    let reply = typed(&mut b, "py_file broken.py");
    assert!(reply.starts_with("broken.py, line 2: NameError"), "{reply}");
    for name in ["../admins", "C:/secret", "", "a b", "..", "admins.toml"] {
        let reply = typed(&mut b, &format!("py_file {name}"));
        assert!(reply.starts_with("py_file <name>"), "{name}: {reply}");
    }
    assert!(typed(&mut b, "py_file nothing").starts_with("cannot read"));
    b.finish();
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn thirty_two_bots_and_a_hook_for_each_frame() {
    let mut b = bench::Bench::with_host(host(PythonLines::Here));
    b.add_bots(32);
    let line =
        "py f = mod.hook(HookId.PLAYER_PRE_THINK)(lambda e: mod.storage.set(str(e.slot), 1))";
    assert_eq!(text(b.server.operator_command(line, Operator::Here)), "");
    b.run(3.0);
    assert_eq!(b.server.game().host.stored(CONSOLE_ID).unwrap().len(), 32);
    assert!(b.active(CONSOLE_ID));
    assert!(b.server.game().host.list_faults().is_empty());
}

#[test]
fn no_file_takes_the_name_of_the_lines() {
    let mut on = host(PythonLines::Here);
    let source = "x = 1\n";
    let load = |h: &mut ServerModHost| h.load_python_source(CONSOLE_ID, "console.py", source, None);
    assert!(
        load(&mut on)
            .unwrap_err()
            .to_string()
            .contains("belongs to")
    );
    assert!(load(&mut host(PythonLines::Off)).is_ok());
}

/// The rule: only who starts the server gives the right to type Python, by its start options.
/// Locally with the first one, with the rcon password only with the second.
#[test]
fn only_the_start_of_the_server_gives_the_right() {
    for (who, here, with_rcon) in [
        (PythonLines::Off, false, false),
        (PythonLines::Here, true, false),
        (PythonLines::HereAndRcon, true, true),
    ] {
        let mut b = bench(who);
        let reply = typed(&mut b, MARK);
        assert_eq!(marked(&b), here, "{who:?} here: {reply}");
        let mut b = bench(who);
        let reply = rcon(&mut b, MARK);
        assert_eq!(marked(&b), with_rcon, "{who:?} rcon: {reply}");
        if !with_rcon {
            assert!(reply.contains("-pyconsole"), "it says why: {reply}");
        }
    }
}

struct Configs;

impl ServerFileProvider for Configs {
    fn read_file(&self, path: &str) -> Option<Vec<u8>> {
        matches!(path, "evil.cfg" | "server.cfg").then(|| format!("{MARK}\n").into_bytes())
    }
}

/// An AMX Mod X plugin that gives `line` to `server_cmd` as soon as it starts.
fn amxx_that_sends(line: &str) -> Vec<u8> {
    let cells = line.bytes().map(i32::from).chain([0]);
    let data: Vec<u8> = cells.flat_map(i32::to_le_bytes).collect();
    let code = [
        OP_HALT,
        0,
        OP_PROC,
        OP_PUSH_C,
        0,
        OP_PUSH_C,
        4,
        OP_SYSREQ_C,
        0,
        OP_STACK,
        8,
        OP_CONST_PRI,
        0,
        OP_RETN,
    ];
    build_test_amxx_plugin(
        &[("plugin_init", 8)],
        &["server_cmd"],
        &[],
        &code,
        &data,
        4096,
        0,
    )
}

/// Nobody else reaches it, not even on a server where the keyboard and rcon may do everything.
#[test]
fn plugins_files_aliases_and_players_never_reach_it() {
    let everything = || {
        let mut h = host(PythonLines::HereAndRcon);
        h.load_python_source(
            "sender",
            "sender.py",
            &format!(
                "from cs16 import mod\n\
                 @mod.info(id='sender', permissions=['commands', 'cvars', 'timers', 'storage'])\n\
                 def _m(): pass\n\
                 @mod.timer(0.1)\n\
                 def send():\n    \
                 mod.server_exec(\"{MARK}\")\n    \
                 mod.server_exec('sv_contact sent')\n"
            ),
            None,
        )
        .unwrap();
        h.load_amxx_plugin("sender.amxx", &amxx_that_sends(MARK))
            .unwrap();
        h.load_amxx_plugin("proof.amxx", &amxx_that_sends("sv_region 7"))
            .unwrap();
        h
    };
    let files = ServerAssets {
        file_provider: Some(Box::new(Configs)),
        ..ServerAssets::default()
    };
    let mut b = Bench::with_host(everything(), &[], files);
    let cvar = |b: &mut Bench, name: &str| text(b.server.console_command(name));
    b.run(1.0);
    assert!(cvar(&mut b, "sv_contact").contains("sent"), "Python sent");
    assert!(cvar(&mut b, "sv_region").contains('7'), "AMXX sent");
    assert!(!marked(&b), "a plugin");

    typed(&mut b, "exec evil.cfg");
    assert!(!marked(&b), "a config file");

    typed(&mut b, &format!("alias trick \"{MARK}\""));
    typed(&mut b, "trick");
    rcon(&mut b, "trick");
    assert!(!marked(&b), "an alias");

    typed(&mut b, &format!("say hi; {MARK}"));
    rcon(&mut b, &format!("say hi; {MARK}"));
    let _ = b.server.console_command(MARK);
    let _ = b.server.console_command(&format!("\"py\" {}", &MARK[3..]));
    assert!(!marked(&b), "the console itself");

    let who = b.join("Admin", 1, false);
    for line in [
        MARK.to_string(),
        format!("say {MARK}"),
        format!("say /{MARK}"),
        format!("say_team !{MARK}"),
        format!("amx_rcon {MARK}"),
        format!("cmd {MARK}"),
    ] {
        b.send(who, &line);
        assert!(!marked(&b), "a player with all rights: {line}");
    }

    typed(&mut b, MARK);
    assert!(marked(&b), "the keyboard, or this test proves nothing");
    b.finish();
}

/// There is nothing to set on a running server.
#[test]
fn no_cvar_and_no_command_turns_it_on() {
    let mut b = bench(PythonLines::Off);
    let names = text(b.server.console_command("cvarlist"));
    assert!(names.contains("sv_gravity"), "{names}");
    for word in ["pyconsole", "python", "py_"] {
        assert!(!names.contains(word), "a cvar with {word}");
    }
    for line in [
        "pyconsole 1",
        "-pyconsole",
        "+pyconsole",
        "set pyconsole 1",
        "py_clear",
        "mod_reload console",
        "mod_unpause console",
    ] {
        typed(&mut b, line);
        rcon(&mut b, line);
        typed(&mut b, MARK);
        rcon(&mut b, MARK);
        assert!(!marked(&b), "{line}");
    }
}

/// A typed line gets its fuel in parts: a search may use all that is left, not only the first.
#[test]
fn a_typed_search_may_use_all_the_fuel_of_its_line() {
    let mut b = bench(PythonLines::Here);
    typed(&mut b, "py import re");
    let line = r#"py re.search(r"(\w+)\d", "a" * 100) is None"#;
    assert_eq!(typed(&mut b, line), "True");
}

/// The log of a server is read by more people than may know its passwords.
#[test]
fn a_typed_server_exec_does_not_write_a_password_into_the_log() {
    let ((), lines) = bench::logged(|| {
        let mut b = bench(PythonLines::Here);
        let _ = b.server.console_command("rcon_password not-for-the-log");
        typed(&mut b, "py mod.server_exec('rcon_password')");
        typed(&mut b, "py mod.server_exec('sv_gravity')");
        b.run(0.2);
    });
    let has = |text: &str| lines.iter().any(|l| l.contains(text));
    assert!(has("is not shown here"), "{lines:#?}");
    assert!(has("\"800\""), "{lines:#?}");
    assert!(!has("not-for-the-log"));
}
