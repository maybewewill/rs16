//! Every plugin of `mods/` as a player with the original client sees it: menus, chat, HUD texts and
//! windows come as messages of the original game, and nothing comes that the client cannot read.

mod plain;

use std::path::PathBuf;
use std::sync::Arc;

use cs_engine::ServerAssets;
use cs_mod_api::CMD_MOD_REQUEST;
use cs_mod_api::services::MenuSelectOutcome;
use cs_mod_host::ServerModHost;
use cs_mod_py::attach_python_runtime;

use plain::{Bench, FREE_PLACE, LONG_NAME, map, seen};

#[test]
fn csdm_shows_its_box_as_a_text() {
    let mut b = Bench::new(&["mods/gamemodes/csdm"]);
    let who = b.join("Tester", 1, false);
    let own = b.join("Ours", 2, true);
    b.run(0.5);
    b.expect_seen(who, "joining", "menu", "CSDM Weapons");
    b.expect_seen(who, "joining", FREE_PLACE, "CSDM | PROTECTED | STREAK 0");
    b.expect_seen(who, "joining", "menu", ": \\dOFF");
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
fn our_client_shows_the_text_until_its_player_takes_the_panel() {
    let mut b = Bench::new(&["mods/gamemodes/zombie_plague"]);
    let who = b.join_with("Refuses", 2, true, false);
    b.run(0.5);
    b.expect_seen(who, "saying no", "hud 4", "HUMAN | AP: 25 | /shop");
    b.players[who].seen.clear();
    b.send(who, &format!("{CMD_MOD_REQUEST} 0 0"));
    b.run(3.0);
    assert_eq!(seen(&b, who, "hud 4"), ["hud 4 at -1.00 0.02: "], "gone");
    b.finish();
}

/// The original client looks for a HUD text that begins with `#` in its language files.
const HASH: &str = r##"
from cs16 import mod

@mod.info(id="hash", version="1.0.0", permissions=["messages", "commands"])
def _meta():
    pass

@mod.chat_command("/hash")
def cmd_hash(player, args):
    player.hud("#1 of 5", channel=1)
    player.hud("#clan_boss", channel=2)
    player.hud("#Cstrike_TitlesTXT_Bomb_Planted", channel=3)
    player.dhud("#3 wins")
    player.center_print("#4 is out")
    player.chat("#5 is back")
"##;

#[test]
fn a_text_that_begins_with_a_hash_is_seen() {
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("hash", "hash.py", HASH, None)
        .unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("Tester", 1, false);
    b.send(who, "say /hash");
    let line = |kind: &str| seen(&b, who, kind).last().unwrap().to_string();
    assert!(line("hud 1").ends_with(":  #1 of 5"), "{}", line("hud 1"));
    assert!(line("hud 2").ends_with(":  #clan_boss"));
    assert!(line("hud 3").ends_with(": #Cstrike_TitlesTXT_Bomb_Planted"));
    assert_eq!(line("dhud"), "dhud:  #3 wins");
    assert_eq!(line("center"), "center: #4 is out");
    assert!(line("chat").contains("#5 is back"));
    // It sees to it that the client can read and show everything.
    b.finish();
}

#[test]
fn zombie_plague_shows_its_box_as_a_text() {
    let mut b = Bench::new(&["mods/gamemodes/zombie_plague"]);
    let who = b.join("Tester", 1, false);
    let own = b.join("Ours", 2, true);
    b.run(0.5);
    b.expect_seen(who, "joining", FREE_PLACE, "HUMAN | AP: 25 | /shop");
    assert_eq!(seen(&b, own, "hud 4"), [""; 0], "it draws the box itself");
    b.expect(who, "say /shop", "menu", "Zombie Plague Extra Items");
    b.expect(who, "menuselect 1", "chat", "Golden AK-47");
    b.expect_seen(who, "buying", "hud 4", "HUMAN | AP: 10 | /shop");
    b.expect(who, "say /zclass", "menu", "Select Zombie Class");
    b.expect(who, "menuselect 2", "chat", "Raptor Zombie");
    b.expect(who, "say /frost", "effect", "");
    b.expect(who, "say /lm", "effect", "");
    b.expect(who, "say /shop", "menu", "Zombie Plague Extra Items");
    let dead = b.join("Dead", 2, false);
    b.send(dead, "kill");
    b.expect(dead, "say /shop", "chat", "Only living humans");
    b.expect(who, "zp_infect", "hud 4", "ZOMBIE | AP: 10 | /zclass");
    b.expect(who, "menuselect 2", "chat", "Only living humans");
    b.expect(who, "say /shop", "chat", "Only living humans");
    assert_eq!(seen(&b, who, "menu"), [""; 0]);
    b.expect(who, "deagle", "center", "Zombies cannot buy");
    b.expect(who, "say /frost", "screen fade", "");
    b.run(2.1);
    b.expect_seen(who, "the refusal", "hud 4", "ZOMBIE | AP: 10 | /zclass");
    b.finish();
}

#[test]
fn gungame_always_shows_the_level() {
    let mut b = Bench::new(&["mods/gamemodes/gungame"]);
    let who = b.join("Tester", 1, false);
    let own = b.join("Ours", 2, true);
    const FIRST: &str = "Level 1/26 GLOCK18 | Next: USP";
    b.expect_seen(own, "joining", FREE_PLACE, FIRST);
    let seen = &b.players[who].seen;
    let reset = seen.iter().rposition(|l| l == "reset").unwrap();
    let level = seen
        .iter()
        .rposition(|l| l.starts_with(FREE_PLACE) && l.contains(FIRST));
    assert!(level.unwrap() > reset, "{seen:#?}");
    b.run(10.0);
    b.players[who].seen.clear();
    b.run(2.1);
    b.expect_seen(who, "ten seconds", FREE_PLACE, FIRST);
    b.expect(who, "deagle", "center", "Your level gives you the weapon");
    b.expect(own, "shield", "center", "Your level gives you the weapon");
    b.players[who].seen.clear();
    b.send(who, "kill");
    b.run(4.0);
    let seen = &b.players[who].seen;
    let reset = seen.iter().rposition(|l| l == "reset").unwrap();
    assert!(seen[reset..].iter().any(|l| l.starts_with(FREE_PLACE)));
    b.expect(who, "gg_kill", FREE_PLACE, "Level 2/26 USP | Next: P228");
    b.expect_seen(who, "gg_kill", "chat", "reached Level 2/26");
    for _ in 2..26 {
        b.send(who, "gg_kill");
    }
    b.expect_seen(
        who,
        "the last",
        FREE_PLACE,
        "Level 26/26 KNIFE | Next: VICTORY",
    );
    b.expect(who, "gg_kill", FREE_PLACE, FIRST);
    b.finish();
}

#[test]
fn retakes_shows_menus_and_banners() {
    let mut b = Bench::new(&["mods/gamemodes/retakes"]);
    let admin = b.join("Admin", 1, false);
    let who = b.join("Tester", 2, false);
    b.expect(who, "say /guns", "menu", "Retakes Loadout Allocator");
    b.expect(who, "guns", "menu", "M4A1 Carbine \\y[ACTIVE]");
    b.players[who].seen.clear();
    b.run(8.0);
    b.expect_seen(who, "the start", "dhud", "BOMBSITE");
    b.expect(who, "deagle", "center", "No buying here");
    b.expect(who, "shield", "center", "No buying here");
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
    b.expect(who, "say /guns", "menu", "Preferred Round Type: \\yRIFLE");
    b.expect(who, "usp", "center", "No buying here");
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
        (
            "/report Bob aimbot",
            "chat",
            "Your report about Bob is in the",
        ),
    ] {
        b.run(0.8);
        b.expect(who, &format!("say {say}"), kind, text);
    }
    b.run(1.0);
    b.expect(
        who,
        "shield",
        "chat",
        "Tactical Shield is currently restricted",
    );
    for (map, text) in [
        ("de_dust2", "is the map being played"),
        ("de_train", "nominated"),
        ("de_train", "is already nominated"),
    ] {
        b.run(0.8);
        b.expect(who, &format!("say nominate {map}"), "chat", text);
    }
    b.run(1.0);
    b.expect(who, "amx_votemap", "chat", "Admin flag 'j'");
    b.expect(admin, "amx_votemap", "menu", "Choose Next Map");
    b.expect(admin, "amx_votemap", "chat", "already running");
    b.run(1.0);
    b.expect(who, "say rtv", "chat", "already running");
    b.run(1.0);
    b.expect(who, "say one", "", "");
    b.expect(who, "say two", "chat", "Stop flooding");
    b.run(1.0);
    b.expect(admin, "say /restmenu", "menu", "Restrict Weapons");
    b.expect(who, "top15", "motd", "<");
    b.finish();
}

/// The chat of plugins, of players (this plugin gives the line of a VIP colours) and of the console.
#[test]
fn a_long_word_behind_a_hash_is_divided_in_every_chat() {
    let source = r##"
from cs16 import mod

@mod.info(id="long", version="1.0.0", permissions=["messages", "commands"])
def _meta():
    pass

@mod.chat_command("/long")
def cmd_long(player, args):
    player.chat("#" + "p" * 150)
    mod.chat_all("Read this:#" + "a" * 150)
"##;
    let mut host = ServerModHost::new();
    attach_python_runtime(&mut host);
    host.load_python_source("long", "long.py", source, None)
        .unwrap();
    let vip = ["mods/community/vip_system.py"];
    let mut b = Bench::with_host(host, &vip, ServerAssets::default());
    let who = b.join("Admin", 1, false);
    let whole = |b: &Bench, letter: &str| {
        let chat = seen(b, who, "chat");
        let line = chat.iter().find(|l| l.contains(&letter.repeat(9)));
        let line = line.unwrap_or_else(|| panic!("no {letter} in {chat:#?}"));
        !line.contains(&format!("{} {letter}", letter.repeat(9)))
    };
    b.send(who, "say /long");
    assert!(!whole(&b, "p") && !whole(&b, "a"));
    b.run(1.0);
    b.send(who, &format!("say #{}", "s".repeat(126)));
    // The client reads each of these lines, or the bench stops here.
    assert!(!seen(&b, who, "chat").is_empty());
    let _ = b
        .server
        .console_command(&format!("say #{}", "c".repeat(150)));
    b.run(0.5);
    assert!(
        !seen(&b, who, "chat")
            .last()
            .unwrap()
            .contains(&"c".repeat(130))
    );
    b.finish();
}

#[test]
fn a_tag_of_a_plugin_colours_the_whole_line() {
    let mut b = Bench::new(&["mods/community/vip_system.py"]);
    let vip = b.join("Admin", 1, false);
    let who = b.join("Tester", 2, false);
    let long = b.join(LONG_NAME, 1, false);
    b.run(1.0);
    let line = "chat: \u{1}\u{4}[VIP] \u{3}Admin\u{1} :  hello #1 100%%\n []";
    b.expect(vip, "say hello #1 100%", line, "");
    b.expect_seen(who, "say", line, "");
    b.run(1.0);
    b.expect(
        vip,
        "say_team hello",
        "chat: \u{1}(Terrorist) \u{4}[VIP] \u{3}Admin",
        "",
    );
    b.expect_seen(long, "say_team", "chat: \u{1}(Terrorist) \u{4}[VIP] ", "");
    b.run(1.0);
    b.expect(
        who,
        "say hello",
        "chat: #Cstrike_Chat_All [\"\", \"hello\\n\"]",
        "",
    );
    // A player cannot make up a tag.
    b.run(1.0);
    b.expect(
        who,
        "say \u{4}[VIP]\u{1} hello",
        "chat: #Cstrike_Chat_All [\"\", \"[VIP] hello\\n\"]",
        "",
    );
    b.run(1.0);
    b.players[who].seen.clear();
    b.send(vip, "say_team hello");
    assert_eq!(seen(&b, who, "chat"), [""; 0], "the other team");

    b.send(long, "kill");
    b.run(1.0);
    let dead = format!("chat: \u{1}*DEAD*(Terrorist) \u{4}[VIP] \u{3}{LONG_NAME}\u{1} :  xxx");
    b.expect(long, &format!("say_team {}", "x".repeat(127)), &dead, "");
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

const OWN_FILES: &str = r#"
from cs16 import mod

@mod.info(id="own_files", version="1.0.0", permissions=["entities"])
def _meta():
    pass

mod.precache_model("models/own/box.mdl")
mod.precache_model("models/own/gone.mdl")
mod.precache_generic("sound/own/song.mp3")
"#;

/// A model brings what is kept beside it: its textures, and animations until the first gap.
#[test]
fn a_model_of_a_plugin_comes_with_its_parts() {
    let path = plugin("own_files.py", OWN_FILES);
    let here = ["box.mdl", "boxT.mdl", "box01.mdl", "box03.mdl", "song.mp3"];
    let files = ServerAssets {
        model_loader: Some(Arc::new(move |name: &str| {
            here.iter().any(|h| name.ends_with(h)).then(Vec::new)
        })),
        ..ServerAssets::default()
    };
    let mut b = Bench::with_files(&[path.to_str().unwrap()], files);
    let who = b.join("Tester", 1, false);
    let mut asked = seen(&b, who, "file models/own/");
    asked.sort_unstable();
    let parts = ["box.mdl", "box01.mdl", "boxT.mdl"].map(|p| format!("file models/own/{p}"));
    assert_eq!(asked, parts);
    assert_eq!(
        seen(&b, who, "file sound/own/"),
        ["file sound/own/song.mp3"]
    );
    b.finish();
    std::fs::remove_file(path).unwrap();
}

const LISTENER: &str = r#"
from cs16 import mod, HookAction

@mod.info(id="listener", version="1.0.0", permissions=["entities", "messages", "storage"])
def _meta():
    pass

@mod.hook("client_authorized", 1)
def known(e):
    mod.print_all(f"known {e.slot} {len(e.authid) > 0}")
    mod.storage["known"] = mod.storage.get("known", "") + f"{e.slot} "

@mod.hook("buy_attempt", 0)
def ask(e):
    mod.print_all(f"wants {e.item_id} {e.player.slot}")
    return HookAction.SUPERCEDE

@mod.hook("client_cvar_value", 1)
def answer(e):
    mod.print_all(f"has {e.request} {e.cvar} {e.value}")
"#;

#[test]
fn a_plugin_hears_what_a_client_asks_and_answers() {
    let path = plugin("listener.py", LISTENER);
    let mut b = Bench::new(&[path.to_str().unwrap()]);
    let first = b.join("Tester", 1, false);
    b.players[first].seen.clear();
    b.join("Second", 2, false);
    let known = seen(&b, first, "console");
    let known = known.iter().filter(|l| l.contains("known 1 True"));
    assert_eq!(known.count(), 1, "{:#?}", b.players[first].seen);
    // The Desert Eagle, which the player does not get.
    b.expect(first, "deagle", "console", "wants 26 0");
    assert!(b.server.query_client_cvar2(0, 7, "rate"));
    b.run(0.4);
    b.expect_seen(first, "the question", "console", "has 7 rate ");
    // On the next map they are known again, before they are in it.
    b.server.change_map(map("de_dust2"));
    b.run(5.0);
    let known = b.server.game().host.stored("listener").unwrap()["known"].clone();
    assert_eq!(known, "0 1 0 1 ");
    b.finish();
    std::fs::remove_file(path).unwrap();
}

const COMES_AND_GOES: &str = r#"
from cs16 import mod, Player, PlayerData

@mod.info(id="ways", version="1.0.0", permissions=["storage"])
def _meta():
    pass

points = PlayerData(points=0)

def note(word):
    mod.storage["said"] = mod.storage.get("said", "") + word + " "

@mod.hook("client_connect", phase="pre")
def comes(e):
    note(f"connect:{Player(e.slot).userid}")

@mod.hook("client_put_in_server", phase="post")
def inside(e):
    p = Player(e.slot)
    points[p].points += 1
    note(f"in:{p.userid}:{points[p].points}")

@mod.hook("client_disconnect", phase="pre")
def goes(e):
    note(f"out:{Player(e.slot).name}")

@mod.hook("server_deactivate", phase="pre")
def ends(e):
    note("end")
"#;

/// The lines of the log since the last call, each player as `<team>`.
fn log_lines(b: &mut Bench) -> Vec<String> {
    let all = b.server.logger_mut().history.drain(..);
    all.map(|l| {
        let line = l.split_once(": ").expect("a time").1.trim_end().to_string();
        match line.strip_prefix('"').and_then(|l| l.split_once("><")) {
            Some((_, rest)) => rest.split_once("><").map_or("", |(_, r)| r).to_string(),
            None => line,
        }
    })
    .filter(|l| !l.starts_with("Server cvar"))
    .collect()
}

#[test]
fn a_new_map_is_left_and_entered_like_in_the_original() {
    let path = plugin("ways.py", COMES_AND_GOES);
    let mut b = Bench::new(&[path.to_str().unwrap()]);
    for line in ["mp_logfile 0", "log on"] {
        let _ = b.server.console_command(line);
    }
    b.join("Tester", 1, false);
    b.run(1.0);
    log_lines(&mut b);
    b.server.change_map(map("de_aztec"));
    let ending = log_lines(&mut b);
    let loading = ending.iter().position(|l| l.starts_with("Loading map"));
    assert_eq!(
        ending[..loading.expect("a new map")],
        [
            r#"TERRORIST>" disconnected"#,
            r#"World triggered "Round_Draw" (CT "0") (T "0")"#,
            r#"World triggered "Round_End""#,
        ],
        "{ending:#?}"
    );
    b.run(5.0);
    let after = log_lines(&mut b);
    assert!(
        after.iter().any(|l| l == r#">" entered the game"#),
        "{after:#?}"
    );
    let said = b.server.game().host.stored("ways").unwrap()["said"].clone();
    let id = b.server.client_userid(0).unwrap();
    // The one who has no Steam id keeps the values as long as the connection lasts.
    let ways = format!("connect:{id} in:{id}:1 out:Tester end connect:{id} in:{id}:2 ");
    assert_eq!(said, ways);
    b.finish();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_amxx_plugin_reads_the_quotes_of_a_command() {
    let mut host = cs_mod_host::ServerModHost::new();
    let amxx = include_bytes!("fixtures/args.amxx");
    host.load_amxx_plugin("args.amxx", amxx).unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    let read = |b: &Bench| b.server.cvar_str("hostname").to_string();
    b.send(who, r#"words "John Smith" hi"#);
    assert_eq!(read(&b), "'John Smith' hi='John Smith' hi");
    b.send(who, r#"say "hi there""#);
    assert_eq!(read(&b), "'hi there'=hi there");
    // From a file with CR LF.
    b.send(who, "say \"hi there\"\r");
    assert_eq!(read(&b).split_once('=').unwrap().1, "hi there");
    b.send(who, "words");
    assert_eq!(read(&b), "=");
    let _ = b.server.console_command(r#"words 5 "a  b""#);
    assert_eq!(read(&b), "5 'a  b'=5 'a  b'");
}

const DASH: &str = r#"
from cs16 import mod, HookAction

@mod.info(id="dash", version="1.0.0", permissions=["commands", "storage"])
def _meta():
    pass

@mod.chat_command("/dash")
def dash(player, args):
    mod.storage.set("said", mod.storage.get("said", "") + args + ";")
    return HookAction.CONTINUE
"#;

/// Bound to a key in a file with CR LF line ends, a command has a character after its last quote.
#[test]
fn a_chat_command_from_a_file_of_windows_works_and_the_chat_is_as_ever() {
    let mut host = cs_mod_host::ServerModHost::new();
    cs_mod_py::attach_python_runtime(&mut host);
    host.load_python_source("dash", "dash.py", DASH, None)
        .unwrap();
    let mut b = Bench::with_host(host, &[], ServerAssets::default());
    let who = b.join("One", 1, false);
    for (typed, shown) in [
        ("say \"/dash 1 2\"", "/dash 1 2"),
        ("say \"/dash 1 2\"\r", "/dash 1 2\\\""),
        ("say /dash 1 2", "/dash 1 2"),
        ("say_team \"/dash 1 2\"\r", "/dash 1 2\\\""),
    ] {
        b.run(1.0);
        b.expect(who, typed, "chat", &format!("\"{shown}\\n\""));
    }
    let said = b.server.game().host.stored("dash").unwrap()["said"].clone();
    assert_eq!(said, "1 2;".repeat(4));
    b.finish();
}
