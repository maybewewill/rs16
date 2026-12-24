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
    let mut host = ServerModHost::new();
    host.load_amxx_plugin(name, plugin)
        .expect("the plugin loads");
    let mut cvars = CVarRegistry::new_with_defaults();
    cvars.set("mp_freezetime", "0");
    cvars.set("mp_buy_anywhere", "1");
    let mut keyed = entity("info_target", "0 0 0");
    for (key, value) in [("targetname", "keyed"), ("target", "old"), ("speed", "5")] {
        keyed.properties.push((key.into(), value.into()));
    }
    let spawns = vec![
        entity("worldspawn", "0 0 0"),
        keyed,
        entity("info_player_start", "0 0 64"),
        entity("info_player_deathmatch", "128 0 64"),
    ];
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

/// Runs `check_<name>` of the plugin and expects every check to pass.
fn checks(server: &mut Server<Game>, name: &str, args: &str) {
    let _ = server.console_command(&format!("check_{name} {args}"));
    let out = server.game().host.amxx_server_prints().join("\n");
    let report = out.lines().find(|l| l.starts_with(&format!("{name}: ")));
    assert!(!out.contains("CHECK FAILED"), "{out}");
    assert!(
        report.is_some_and(|l| l.contains(" 0 failed")),
        "{name}: {out}"
    );
}

#[test]
fn entities_players_and_forwards_work_as_plugins_expect() {
    let mut server = server("checks.amxx", include_bytes!("fixtures/checks.amxx"));
    let mut hub = LoopbackHub::new();
    let mut client = Connection::new(
        hub.connect(),
        PeerAddr::Loopback(0),
        ConnectionConfig::new("Checker", 76561198000000301, &md5_hex(b"checks")),
    );
    client.connect();
    let mut now = 0.0;
    for _ in 0..400 {
        run(&mut server, &mut hub, &mut client, &mut now, 1);
        if client.state() == &ConnState::InGame {
            break;
        }
    }
    for command in ["jointeam 1", "joinclass 1"] {
        client.send_stringcmd(command);
        run(&mut server, &mut hub, &mut client, &mut now, 30);
    }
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
