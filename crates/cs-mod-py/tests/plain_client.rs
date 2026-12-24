//! Every plugin of `mods/` as a player with the original client sees it: menus, chat, HUD texts and
//! windows come as messages of the original game, and nothing comes that the client cannot read.

use std::path::PathBuf;
use std::sync::Arc;

use cs_assets::bsp::Entity;
use cs_cvar::CVarRegistry;
use cs_engine::game::MOD_CAPABILITY_KEY;
use cs_engine::{Server, ServerAssets, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_mod_api::services::{AdminRegistry, MenuSelectOutcome};
use cs_mod_host::{ModStatus, ModdedGame, ServerModHost, load_package_dir};
use cs_mod_py::attach_python_runtime;
use cs_probe::plain::{PlainCheck, shown};
use cs_probe::{ProbeClient, ProbeConfig, ProbeState};
use cs_proto48::crypto::md5_hex;
use cs_proto48::delta::{DeltaRegistry, GoldSrcUserCmd};
use cs_proto48::messages::SvcMessage;
use cs_transport::{LoopbackEndpoint, LoopbackHub, PeerAddr};

struct Player {
    probe: ProbeClient<LoopbackEndpoint>,
    check: PlainCheck,
    seen: Vec<String>,
}

struct Bench {
    server: Server<ModdedGame<CsGame>>,
    hub: LoopbackHub,
    players: Vec<Player>,
    now: f64,
}

fn entity(class: &str, origin: &str) -> Entity {
    let pair = |k: &str, v: &str| (k.to_string(), v.to_string());
    Entity {
        properties: vec![pair("classname", class), pair("origin", origin)],
    }
}

fn map(path: &str) -> ServerMap {
    let entities = vec![
        entity("worldspawn", "0 0 0"),
        entity("info_player_start", "0 0 64"),
        entity("info_player_start", "0 128 64"),
        entity("info_player_deathmatch", "128 0 64"),
        entity("info_player_deathmatch", "128 128 64"),
    ];
    ServerMap::stub_with_entities(path, entities)
}

impl Bench {
    /// A server with the plugins of `paths` (under the repository) and an admin called "Admin".
    fn new(paths: &[&str]) -> Self {
        Self::with_files(paths, ServerAssets::default())
    }

    fn with_files(paths: &[&str], files: ServerAssets) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut host = ServerModHost::new();
        attach_python_runtime(&mut host);
        host.load_configs_dir(root.join("configs"));
        // Without the example entry that makes every player of this machine an admin.
        let mut admins = AdminRegistry::new();
        admins.load_admins_toml_str(
            "[[admins]]\nauth = \"Admin\"\naccess = \"abcdefghijklmnopqrstu\"\n",
        );
        host.services().lock().admins = admins;
        for path in paths {
            let path = root.join(path);
            if path.is_dir() {
                host.load_package(load_package_dir(&path).unwrap()).unwrap();
            } else {
                host.load_python_file(&path).unwrap();
            }
        }
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("mp_freezetime", "0");
        // The clients of the test have no game files to answer for.
        cvars.set("mp_consistency", "0");
        let server = Server::new_with_assets(
            ServerConfig {
                max_clients: 8,
                ..ServerConfig::default()
            },
            map("de_dust2"),
            ModdedGame::new(CsGame::new(), host),
            DeltaRegistry::cs16_default(),
            cvars,
            files,
        );
        Self {
            server,
            hub: LoopbackHub::new(),
            players: Vec::new(),
            now: 0.0,
        }
    }

    fn join(&mut self, name: &str, team: u8, client_mods: bool) -> usize {
        let endpoint = self.hub.connect();
        let config = ProbeConfig {
            name: name.to_string(),
            steam_id: 76_561_197_960_265_728 + u64::from(endpoint.id()),
            cdkey_md5_hex: md5_hex(name.as_bytes()),
        };
        let mut probe = ProbeClient::new(endpoint, PeerAddr::Loopback(0), config);
        if client_mods {
            probe.set_userinfo(MOD_CAPABILITY_KEY, "1");
        }
        probe.connect();
        self.players.push(Player {
            probe,
            check: PlainCheck::default(),
            seen: Vec::new(),
        });
        let who = self.players.len() - 1;
        for _ in 0..500 {
            self.run(0.01);
            if self.players[who].probe.state() == &ProbeState::InGame {
                break;
            }
        }
        assert_eq!(self.players[who].probe.state(), &ProbeState::InGame);
        self.send(who, &format!("jointeam {team}"));
        self.send(who, "joinclass 1");
        who
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds * 100.0).round() as u32 {
            for p in &mut self.players {
                if p.probe.state() == &ProbeState::InGame {
                    p.probe.queue_cmd(GoldSrcUserCmd {
                        msec: 10,
                        ..GoldSrcUserCmd::default()
                    });
                }
                p.probe.pump(self.now);
                let plain = p.probe.core().userinfo().get(MOD_CAPABILITY_KEY).is_none();
                for msg in p.probe.messages() {
                    p.seen.extend(shown(msg));
                    if let SvcMessage::ResourceList { resources, .. } = msg {
                        let names = resources.iter().map(|r| format!("file {}", r.filename));
                        p.seen.extend(names);
                        // 1 is `RES_FATALIFMISSING`: a client without the file leaves.
                        let needed = resources.iter().filter(|r| r.flags & 1 != 0);
                        p.seen
                            .extend(needed.map(|r| format!("needs {}", r.filename)));
                    }
                    if plain && let Some(why) = p.check.problem(msg) {
                        panic!("the original client cannot read {why}");
                    }
                }
                p.probe.clear_messages();
                assert_eq!(p.probe.stats().parse_errors, 0);
            }
            self.now += 0.01;
            self.server.frame(&mut self.hub, self.now);
        }
    }

    fn send(&mut self, who: usize, command: &str) {
        self.players[who].probe.send_stringcmd(command);
        self.run(0.4);
    }

    /// Sends the command and expects a line that starts with `kind` and has `text` in it.
    fn expect(&mut self, who: usize, command: &str, kind: &str, text: &str) {
        self.players[who].seen.clear();
        self.send(who, command);
        self.expect_seen(who, command, kind, text);
    }

    fn expect_seen(&self, who: usize, after: &str, kind: &str, text: &str) {
        let seen = &self.players[who].seen;
        assert!(
            seen.iter().any(|l| l.starts_with(kind) && l.contains(text)),
            "after `{after}` no {kind} with {text:?}: {seen:#?}"
        );
    }

    fn finish(&self) {
        let host = &self.server.game().host;
        for m in host.list_mods() {
            assert_eq!(m.status, ModStatus::Active, "{}", m.id);
        }
        assert!(host.list_faults().is_empty());
    }
}

/// The lines of `who` since the last command that start with `kind`.
fn seen<'a>(b: &'a Bench, who: usize, kind: &str) -> Vec<&'a str> {
    let lines = b.players[who].seen.iter().map(String::as_str);
    lines.filter(|l| l.starts_with(kind)).collect()
}

#[test]
fn csdm_shows_its_box_as_a_text() {
    let mut b = Bench::new(&["mods/gamemodes/csdm"]);
    let who = b.join("Tester", 1, false);
    let own = b.join("Ours", 2, true);
    b.run(0.5);
    b.expect_seen(who, "joining", "menu", "CSDM Weapons");
    b.expect_seen(who, "joining", "hud 4", "PROTECTED | STREAK 0");
    let after_reset = |b: &Bench, kind: &str| {
        let seen = &b.players[who].seen;
        let reset = seen.iter().rposition(|l| l == "reset").unwrap();
        seen[reset..].iter().any(|l| l.starts_with(kind))
    };
    assert!(after_reset(&b, "menu"), "the reset of the spawn closes it");
    assert!(after_reset(&b, "hud 4"), "the reset of the spawn clears it");
    assert_eq!(seen(&b, own, "hud 4"), [""; 0], "it draws the box itself");
    b.expect(who, "menuselect 1", "chat", "Equipped AK47");
    b.expect(who, "say /guns", "menu", "CSDM Weapons");
    b.expect(who, "guns", "menu", "CSDM Weapons");
    b.run(3.0);
    b.expect_seen(who, "the protection", "hud 4", "STREAK 0 | /guns");
    b.players[who].seen.clear();
    b.run(2.1);
    b.expect_seen(who, "two seconds", "hud 4", "STREAK 0 | /guns");
    b.expect(who, "kill", "", "");
    b.run(2.0);
    b.expect_seen(who, "dying", "center", "DEATHMATCH RESPAWN");
    b.finish();
}

#[test]
fn zombie_plague_shows_its_box_as_a_text() {
    let mut b = Bench::new(&["mods/gamemodes/zombie_plague"]);
    let who = b.join("Tester", 1, false);
    let own = b.join("Ours", 2, true);
    b.run(0.5);
    b.expect_seen(who, "joining", "hud 4", "HUMAN | AP: 25 | /shop");
    assert_eq!(seen(&b, own, "hud 4"), [""; 0], "it draws the box itself");
    b.expect(who, "say /shop", "menu", "Zombie Plague Extra Items");
    b.expect(who, "menuselect 1", "chat", "Golden AK-47");
    b.expect_seen(who, "buying", "hud 4", "HUMAN | AP: 10 | /shop");
    b.expect(who, "say /zclass", "menu", "Select Zombie Class");
    b.expect(who, "menuselect 2", "chat", "Raptor Zombie");
    b.expect(who, "say /frost", "effect", "");
    b.expect(who, "say /lm", "effect", "");
    b.expect(who, "zp_infect", "hud 4", "ZOMBIE | AP: 10 | /shop");
    b.expect(who, "say /frost", "screen fade", "");
    b.send(who, "say /shop");
    b.expect(who, "menuselect 2", "hud 4", "ZOMBIE | AP: 2 | /shop");
    b.finish();
}

#[test]
fn gungame_shows_the_level_after_every_spawn() {
    let mut b = Bench::new(&["mods/gamemodes/gungame"]);
    let who = b.join("Tester", 1, false);
    let seen = &b.players[who].seen;
    let reset = seen.iter().rposition(|l| l == "reset").unwrap();
    let level = seen
        .iter()
        .rposition(|l| l.starts_with("hud 3: GG LVL 1/26"));
    assert!(level.unwrap() > reset, "{seen:#?}");
    b.expect(who, "gg_kill", "hud 3", "GG LVL 2/26");
    b.expect_seen(who, "gg_kill", "chat", "reached Level 2/26");
    b.finish();
}

#[test]
fn retakes_shows_menus_and_banners() {
    let mut b = Bench::new(&["mods/gamemodes/retakes"]);
    let admin = b.join("Admin", 1, false);
    let who = b.join("Tester", 2, false);
    b.expect(who, "say /guns", "menu", "Retakes Loadout Allocator");
    b.expect(who, "guns", "menu", "Retakes Loadout Allocator");
    b.expect(admin, "amx_retakes_site b", "chat", "B");
    b.expect(admin, "amx_retakes_round pistol", "chat", "");
    b.finish();
}

#[test]
fn multi_1v1_shows_the_match_and_the_table() {
    let mut b = Bench::new(&["mods/gamemodes/multi_1v1.py"]);
    let who = b.join("Tester", 1, false);
    b.join("Other", 2, false);
    b.run(8.0);
    b.expect_seen(who, "the start of a round", "chat", "Tester vs Other");
    b.expect_seen(who, "the start of a round", "dhud", "ARENA 1");
    b.expect(who, "say /guns", "menu", "");
    b.expect(who, "say !rank", "chat", "Elo");
    b.expect(who, "say /top1v1", "chat", "");
    b.finish();
}

#[test]
fn semiclip_only_changes_who_blocks_whom() {
    let mut b = Bench::new(&["mods/gamemodes/semiclip"]);
    b.join("Tester", 1, false);
    b.join("Other", 1, false);
    b.run(1.0);
    b.finish();
}

#[test]
fn the_default_plugins_answer_in_messages_of_the_original_game() {
    let mut b = Bench::new(&[
        "mods/std/admin",
        "mods/std/mapmanager",
        "mods/std/statsx",
        "mods/std/restmenu",
        "mods/community/resetscore.py",
        "mods/community/vip_system.py",
        "mods/community/afk_control.py",
        "mods/community/damager_and_parachute.py",
        "mods/community/antiflood_admanager.py",
    ]);
    let admin = b.join("Admin", 1, false);
    let who = b.join("Tester", 2, false);
    b.run(1.0);

    b.expect(who, "say /admin", "chat", "You have no access");
    b.expect(who, "amx_kick Admin", "chat", "You have no access");
    b.expect(admin, "amxmodmenu", "menu", "AMX Mod Menu");
    b.expect(admin, "menuselect 1", "menu", "Tester");
    b.expect(admin, "menuselect 0", "", "");
    b.expect(admin, "amx_who", "console", "Tester");
    b.expect(admin, "amx_help", "console", "");
    b.expect(admin, "say @hello", "hud 1", "Admin: hello");
    b.expect_seen(who, "say @hello", "hud 1", "Admin: hello");

    b.run(1.0);
    for (say, kind, text) in [
        ("/rank", "chat", "Your rank is"),
        ("/top15", "motd", "<"),
        ("/me", "chat", "Round damage dealt"),
        ("/hp", "chat", "You have not been killed"),
        ("nextmap", "chat", "Next map"),
        ("timeleft", "chat", "Time remaining"),
        ("rtv", "chat", "Rock The Vote"),
        ("/maps", "menu", ""),
        ("/restmenu", "chat", "Admin flag 'g'"),
        ("/rs", "chat", "Your score has been reset, Tester!"),
        ("/vipmenu", "chat", "VIP members"),
        ("/vip", "motd", "VIP PRIVILEGES"),
        ("/damager", "chat", "indicator disabled"),
        ("/report", "chat", "Usage: /report"),
    ] {
        b.run(0.8);
        b.expect(who, &format!("say {say}"), kind, text);
    }
    b.expect(who, "say one", "", "");
    b.expect(who, "say two", "chat", "Stop flooding");
    b.run(1.0);
    b.expect(admin, "say /restmenu", "menu", "Restrict Weapons");
    b.expect(who, "top15", "motd", "<");
    b.finish();
}

/// Writes a plugin for one test, in a directory of its own.
fn plugin(name: &str, code: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cs16_plain_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, code).unwrap();
    path
}

const MENU_AT_SPAWN: &str = r#"
from cs16 import mod, Menu

@mod.info(id="menu_at_spawn", permissions=["entities", "menus", "commands"])
def _meta():
    pass

@mod.hook("player_spawn", phase="post")
def on_spawn(ev):
    menu = Menu("At spawn")
    menu.add_item("One")
    ev.player.show_menu(menu)

@mod.console_command("again")
def again(p, *args):
    p.respawn()
"#;

#[test]
fn the_menu_of_a_spawn_waits_for_a_client_that_stands_still() {
    let path = plugin("menu_at_spawn.py", MENU_AT_SPAWN);
    let mut b = Bench::new(&[path.to_str().unwrap()]);
    let who = b.join("Tester", 1, false);
    b.run(0.5);
    b.expect_seen(who, "joining", "menu", "At spawn");
    b.players[who].probe.suppress_moves(true);
    b.run(0.2);
    b.players[who].seen.clear();
    b.send(who, "again");
    b.run(1.0);
    assert_eq!(seen(&b, who, "reset"), [""; 0]);
    assert_eq!(seen(&b, who, "menu"), [""; 0], "the reset would close it");
    b.players[who].probe.suppress_moves(false);
    b.run(2.0);
    let shown = &b.players[who].seen;
    let place = |kind: &str| shown.iter().position(|l| l.starts_with(kind));
    assert!(place("reset").is_some(), "{shown:#?}");
    assert!(place("reset") < place("menu"), "{shown:#?}");
    b.finish();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_status_line_ends_with_the_map_and_with_its_mod() {
    let mut b = Bench::new(&["mods/gamemodes/csdm"]);
    let who = b.join("Tester", 1, false);
    b.run(0.5);
    b.expect_seen(who, "joining", "hud 4", "CSDM");
    b.expect(who, "say /guns", "menu", "CSDM Weapons");
    b.server.change_map(map("de_aztec"));
    let services = b.server.game().host.services();
    let key = services.lock().menus.handle_menuselect(0, 1);
    assert_eq!(key, MenuSelectOutcome::NotOwned, "the menu of the old map");
    // It leaves before it is in the game of the new map.
    b.players[who].probe.send_stringcmd("dropclient");
    b.run(0.05);
    b.players.pop();
    let own = b.join("Ours", 1, true);
    b.run(3.0);
    assert_eq!(
        seen(&b, own, "hud 4"),
        [""; 0],
        "the line of the one before"
    );

    let who = b.join("Other", 2, false);
    b.run(3.0);
    b.expect_seen(who, "joining", "hud 4", "CSDM");
    b.server.game_mut().host.pause_mod("csdm");
    b.players[who].seen.clear();
    b.run(5.0);
    assert_eq!(seen(&b, who, "hud 4"), [""; 0], "paused");
    b.server.game_mut().host.unpause_mod("csdm");
    b.expect(who, "say /guns", "", "");
    b.send(who, "kill");
    b.run(3.0);
    b.expect_seen(who, "going on", "hud 4", "CSDM");
    b.server.game_mut().host.unload_mod("csdm");
    b.players[who].seen.clear();
    b.run(5.0);
    assert_eq!(seen(&b, who, "hud 4"), [""; 0], "unloaded");
}

const OWN_WEAPON: &str = r#"
from cs16 import mod

mod.register_custom_weapon("own", v_model="!models/own/v.mdl", p_model="models/own/p.mdl")
"#;

#[test]
fn an_optional_model_stays_optional_on_the_next_map() {
    let path = plugin("own_weapon.py", OWN_WEAPON);
    let mut b = Bench::new(&[path.to_str().unwrap()]);
    for next in ["de_aztec", "de_nuke"] {
        let who = b.join("Tester", 1, false);
        let mut files = seen(&b, who, "file models/own/");
        files.sort_unstable();
        assert_eq!(files, ["file models/own/p.mdl", "file models/own/v.mdl"]);
        assert_eq!(
            seen(&b, who, "needs models/own/"),
            ["needs models/own/p.mdl"]
        );
        b.players[who].probe.send_stringcmd("dropclient");
        b.run(0.2);
        b.players.clear();
        b.server.change_map(map(next));
    }
    b.finish();
    std::fs::remove_file(path).unwrap();
}

const TWO_SOUNDS: &str = r#"
from cs16 import mod

def on_init():
    mod.precache_sound("own/here.wav")
    mod.precache_sound("own/gone.wav")
"#;

#[test]
fn a_plain_client_is_only_asked_for_files_that_the_server_has() {
    let path = plugin("two_sounds.py", TWO_SOUNDS);
    let files = ServerAssets {
        model_loader: Some(Arc::new(|name: &str| {
            (name != "sound/own/gone.wav").then(Vec::new)
        })),
        ..ServerAssets::default()
    };
    let mut b = Bench::with_files(&[path.to_str().unwrap()], files);
    let who = b.join("Tester", 1, false);
    assert_eq!(seen(&b, who, "file own/"), ["file own/here.wav"]);
    b.finish();
    std::fs::remove_file(path).unwrap();
}
