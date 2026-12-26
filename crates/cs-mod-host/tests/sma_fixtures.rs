//! Plugins compiled with the official compiler (`tests/fixtures/*.sma`) on a live server.

use cs_assets::bsp::Entity;
use cs_clientcore::{ConnState, Connection, ConnectionConfig};
use cs_cvar::CVarRegistry;
use cs_engine::{Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_mod_host::{ModdedGame, ServerModHost};
use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::{DeltaRegistry, GoldSrcUserCmd};
use cs_transport::{LoopbackHub, PacketTransport, PeerAddr};

type Game = ModdedGame<CsGame>;

fn entity(class: &str, origin: &str) -> Entity {
    Entity {
        properties: vec![
            ("classname".into(), class.into()),
            ("origin".into(), origin.into()),
        ],
    }
}

fn server(name: &str, plugin: &[u8]) -> Server<Game> {
    server_with(name, plugin, Vec::new())
}

/// The same with more entities on the map.
fn server_with(name: &str, plugin: &[u8], more: Vec<Entity>) -> Server<Game> {
    let mut host = ServerModHost::new();
    host.load_amxx_plugin(name, plugin)
        .expect("the plugin loads");
    server_of(host, more)
}

fn server_of(host: ServerModHost, more: Vec<Entity>) -> Server<Game> {
    let mut cvars = CVarRegistry::new_with_defaults();
    cvars.set("mp_freezetime", "0");
    cvars.set("mp_buy_anywhere", "1");
    let mut keyed = entity("info_target", "0 0 0");
    for (key, value) in [("targetname", "keyed"), ("target", "old"), ("speed", "5")] {
        keyed.properties.push((key.into(), value.into()));
    }
    let mut spawns = vec![
        entity("worldspawn", "0 0 0"),
        keyed,
        entity("info_player_start", "0 0 64"),
        entity("info_player_deathmatch", "128 0 64"),
    ];
    spawns.extend(more);
    Server::new(
        ServerConfig {
            max_clients: 4,
            ..ServerConfig::default()
        },
        ServerMap::stub_with_entities("de_dust2", spawns),
        ModdedGame::new(CsGame::new(), host),
        DeltaRegistry::cs16_default(),
        cvars,
    )
}

fn run<T: PacketTransport>(
    server: &mut Server<Game>,
    hub: &mut LoopbackHub,
    client: &mut Connection<T>,
    now: &mut f64,
    frames: usize,
) {
    for _ in 0..frames {
        client.queue_cmd(GoldSrcUserCmd {
            msec: 10,
            ..GoldSrcUserCmd::default()
        });
        client.pump(*now);
        *now += 0.01;
        server.frame(hub, *now);
    }
}

/// A client that plays for the terrorists.
fn joined(
    server: &mut Server<Game>,
    hub: &mut LoopbackHub,
    now: &mut f64,
) -> Connection<impl PacketTransport + use<>> {
    joined_to(server, hub, now, (301, 1))
}

/// A client with the number `who` that plays for the team the menu shows under `team`.
fn joined_to(
    server: &mut Server<Game>,
    hub: &mut LoopbackHub,
    now: &mut f64,
    (who, team): (u64, u8),
) -> Connection<impl PacketTransport + use<>> {
    let mut client = Connection::new(
        hub.connect(),
        PeerAddr::Loopback(0),
        ConnectionConfig::new("Checker", 76561198000000000 + who, &md5_hex(b"checks")),
    );
    client.connect();
    for _ in 0..400 {
        run(server, hub, &mut client, now, 1);
        if client.state() == &ConnState::InGame {
            break;
        }
    }
    for command in [&format!("jointeam {team}"), "joinclass 1"] {
        client.send_stringcmd(command);
        run(server, hub, &mut client, now, 30);
    }
    client
}

/// Runs `check_<name>` of the plugin and expects every check to pass.
fn checks(server: &mut Server<Game>, name: &str, args: &str) {
    let _ = server.console_command(&format!("check_{name} {args}"));
    let out = server.game().host.amxx_server_prints().join("\n");
    let report = out.lines().find(|l| l.starts_with(&format!("{name}: ")));
    let runtime = server.game().host.amxx_runtime().unwrap();
    let runtime = runtime.lock().unwrap();
    let errors = runtime.state.error_logs().join("\n");
    assert!(!out.contains("CHECK FAILED"), "{out}\n{errors}");
    assert!(
        report.is_some_and(|l| l.contains(" 0 failed")),
        "{name}: {out}\n{errors}"
    );
}

#[test]
fn entities_players_and_forwards_work_as_plugins_expect() {
    let mut server = server("checks.amxx", include_bytes!("fixtures/checks.amxx"));
    let mut hub = LoopbackHub::new();
    let mut now = 0.0;
    let mut client = joined(&mut server, &mut hub, &mut now);
    for command in ["scout", "vest", "cl_setautobuy \"hegren deagle\""] {
        client.send_stringcmd(command);
        run(&mut server, &mut hub, &mut client, &mut now, 10);
    }
    checks(&mut server, "buying", "1");
    checks(&mut server, "entities", "");
    checks(&mut server, "player", "1");
    let _ = server.console_command("ask 1");
    client.send_stringcmd("setinfo name Renamed");
    run(&mut server, &mut hub, &mut client, &mut now, 20);
    for _ in 0..2 {
        client.send_stringcmd("kill");
        run(&mut server, &mut hub, &mut client, &mut now, 10);
    }
    checks(&mut server, "forwards", "");
}

/// A model with two sequences, `idle` and `walk`, and one controller that turns by 45 degrees.
fn two_sequences() -> Vec<u8> {
    let mut data = vec![0u8; 244 + 112 + 24 + 2 * 176];
    let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
    let (bones, controllers, sequences) = (244, 356, 380);
    put(0, b"IDST");
    put(4, &10i32.to_le_bytes());
    for (at, value) in [(88, -16.0f32), (92, -16.0), (96, -36.0)] {
        put(at, &value.to_le_bytes());
    }
    for (at, value) in [(100, 16.0f32), (104, 16.0), (108, 72.0)] {
        put(at, &value.to_le_bytes());
    }
    let tables = [
        (140, 1, bones),
        (148, 1, controllers),
        (156, 0, 0),
        (164, 2, sequences),
        (172, 0, 0),
    ];
    for (at, count, from) in tables {
        put(at, &i32::to_le_bytes(count));
        put(at + 4, &i32::to_le_bytes(from as i32));
    }
    put(bones, b"root");
    for at in (bones + 32..bones + 64).step_by(4) {
        put(at, &(-1i32).to_le_bytes());
    }
    // `STUDIO_YR`, from -45 to 45.
    put(controllers + 4, &0x10i32.to_le_bytes());
    put(controllers + 8, &(-45.0f32).to_le_bytes());
    put(controllers + 12, &45.0f32.to_le_bytes());
    let walk: [(&[u8], i32, f32, f32); 2] = [(b"idle", 0, 0.0, 10.0), (b"walk", 1, 5.0, 20.0)];
    for (i, (label, looping, moves, half)) in walk.into_iter().enumerate() {
        let at = sequences + i * 176;
        put(at, label);
        put(at + 32, &30.0f32.to_le_bytes());
        put(at + 36, &looping.to_le_bytes());
        put(at + 56, &11i32.to_le_bytes());
        put(at + 76, &moves.to_le_bytes());
        put(at + 120, &1i32.to_le_bytes());
        for axis in 0..3 {
            put(at + 96 + axis * 4, &(-half - 1.0).to_le_bytes());
            put(at + 108 + axis * 4, &(half + 6.0).to_le_bytes());
        }
    }
    data
}

#[test]
fn members_rules_and_models_are_the_games_own() {
    let mut server = server("members.amxx", include_bytes!("fixtures/members.amxx"));
    server.set_model_loader(std::sync::Arc::new(|name| {
        (name == "models/check.mdl").then(two_sequences)
    }));
    let _ = server.console_command("serverinfo colour red");
    let mut hub = LoopbackHub::new();
    let mut now = 0.0;
    let _client = joined(&mut server, &mut hub, &mut now);
    checks(&mut server, "members", "1");
    checks(&mut server, "rules", "");
    checks(&mut server, "models", "");
}

#[test]
fn ham_functions_take_and_answer_every_type() {
    let mut server = server("hams.amxx", include_bytes!("fixtures/hams.amxx"));
    let mut hub = LoopbackHub::new();
    let mut now = 0.0;
    let _client = joined(&mut server, &mut hub, &mut now);
    checks(&mut server, "hams", "1");
}

#[test]
fn cstrike_natives_reach_the_things_of_the_game() {
    let mut armoury = entity("armoury_entity", "512 0 64");
    for (key, value) in [("item", "4"), ("count", "2")] {
        armoury.properties.push((key.into(), value.into()));
    }
    let more = vec![armoury, entity("hostage_entity", "768 0 64")];
    let plugin = include_bytes!("fixtures/strike.amxx");
    let mut server = server_with("strike.amxx", plugin, more);
    let mut hub = LoopbackHub::new();
    let mut now = 0.0;
    let mut client = joined(&mut server, &mut hub, &mut now);
    // Between two commands the game runs and tells the client what changed.
    for name in ["names", "strike", "zoom", "switched", "free", "spawned"] {
        checks(&mut server, name, "");
        run(&mut server, &mut hub, &mut client, &mut now, 20);
    }
}

/// A folder of an AMX Mod X with data files, removed at the end.
struct Install(std::path::PathBuf);

impl Install {
    fn new(plugin: &str, bytes: &[u8]) -> Self {
        let name = format!("amxx-install-{plugin}-{}", std::process::id());
        let install = Self(std::env::temp_dir().join(name));
        install.write("configs/plugins.ini", plugin.as_bytes());
        install.write(&format!("plugins/{plugin}"), bytes);
        install
    }

    fn write(&self, path: &str, data: &[u8]) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The text with every brace on its own line, and `;` for the end of a line.
fn lines(text: &str) -> Vec<u8> {
    let text = text.replace('{', "\n{\n").replace('}', "\n}\n");
    text.replace(';', "\n").into_bytes()
}

#[test]
fn space_statistics_and_data_files_are_those_of_the_original() {
    let install = Install::new("space.amxx", include_bytes!("fixtures/space.amxx"));
    let file = |name: &str, body: &str| {
        install.write(&format!("data/gamedata/{name}"), &lines(body));
    };
    install.write(
        "data/gamedata/test.games/master.games.txt",
        &lines(r#""Game Master" { "a.txt" { "game" "cstrike" ; } "b.txt" { "game" "dod" ; } }"#),
    );
    file(
        "test.games/a.txt",
        r##""Games" { "#default" { "Offsets" { "one" { "windows" "4" ; "linux" "9" ; } }
            "Classes" { "CThing" { "Offsets" { "m_iOne" { "windows" "16" ; } } } }
            "Keys" { "Word" "first" ; } } }"##,
    );
    file(
        "test.games/b.txt",
        r#""Games" { "*" { "Offsets" { "two" { "windows" "5" ; } } } }"#,
    );
    file(
        "test.games/custom/c.txt",
        r#""Games" { "cstrike" { "Keys" { "Word" "changed" ; } } }"#,
    );
    let mut host = ServerModHost::new();
    assert_eq!(host.load_amxx_install(&install.0, Vec::new()), 1);
    let mut server = server_of(host, vec![entity("info_bomb_target", "0 0 64")]);
    let mut hub = LoopbackHub::new();
    let mut now = 0.0;
    let mut client = joined(&mut server, &mut hub, &mut now);
    checks(&mut server, "config", "");
    checks(&mut server, "space", "");
    // Past the restart of the round after the first player has come.
    run(&mut server, &mut hub, &mut client, &mut now, 1000);
    checks(&mut server, "arm", "");
    run(&mut server, &mut hub, &mut client, &mut now, 100);
    client.send_stringcmd("weapon_c4");
    run(&mut server, &mut hub, &mut client, &mut now, 100);
    // Holds the trigger until the bomb is planted.
    for _ in 0..500 {
        client.queue_cmd(GoldSrcUserCmd {
            msec: 10,
            buttons: 1,
            ..GoldSrcUserCmd::default()
        });
        client.pump(now);
        now += 0.01;
        server.frame(&mut hub, now);
    }
    checks(&mut server, "stats", "");
}

#[test]
fn the_game_goes_on_with_what_ham_hooks_change() {
    let mut armoury = entity("armoury_entity", "512 0 64");
    armoury.properties.push(("item".into(), "4".into()));
    // A team takes no more players than it has places.
    let spawn = entity("info_player_deathmatch", "128 256 64");
    let plugin = include_bytes!("fixtures/calls.amxx");
    let mut server = server_with("calls.amxx", plugin, vec![armoury, spawn]);
    let mut hub = LoopbackHub::new();
    let mut now = 0.0;
    let mut shooter = joined(&mut server, &mut hub, &mut now);
    let mut others =
        [(302, 2), (303, 1)].map(|who| joined_to(&mut server, &mut hub, &mut now, who));
    let mut play = |server: &mut Server<Game>, frames: usize, buttons: u16, command: &str| {
        if !command.is_empty() {
            shooter.send_stringcmd(command);
        }
        for frame in 0..frames {
            // One short press of the trigger is one shot.
            let buttons = if frame < 3 { buttons } else { 0 };
            for client in &mut others {
                client.queue_cmd(GoldSrcUserCmd {
                    msec: 10,
                    ..GoldSrcUserCmd::default()
                });
                client.pump(now);
            }
            shooter.queue_cmd(GoldSrcUserCmd {
                msec: 10,
                buttons,
                ..GoldSrcUserCmd::default()
            });
            shooter.pump(now);
            now += 0.01;
            server.frame(&mut hub, now);
        }
    };
    // Past the restart of the round that two teams cause.
    play(&mut server, 1000, 0, "");
    checks(&mut server, "ready", "");
    play(&mut server, 200, 0, "");
    for (step, name) in ["wound", "refuse", "kill"].into_iter().enumerate() {
        checks(&mut server, "step", &(step + 1).to_string());
        play(&mut server, 40, 1, "");
        checks(&mut server, name, "");
    }
    checks(&mut server, "step", "0");
    play(&mut server, 1000, 0, "");
    checks(&mut server, "ready", "");
    checks(&mut server, "step", "5");
    play(&mut server, 200, 0, "weapon_knife");
    checks(&mut server, "drawn", "");
    checks(&mut server, "step", "4");
    play(&mut server, 40, 0, "");
    checks(&mut server, "take", "");
    checks(&mut server, "step", "6");
    play(&mut server, 40, 0, "");
    checks(&mut server, "blocked", "");
    checks(&mut server, "step", "7");
    play(&mut server, 40, 1 << 5, "");
    checks(&mut server, "pressed", "");
}
