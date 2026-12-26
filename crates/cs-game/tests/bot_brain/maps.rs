//! What happens around the navigation mesh: another map, another mesh, or none at all.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use cs_engine::ServerConfig;
use cs_game::bot_orders::BotOrder;
use cs_game::{CsGame, bots};
use cs_platform::ConfigStorage;
use glam::Vec3;

use super::common::{Bench, discover, map_named};
use super::{CT_HOME, T_HOME, Team, field, field_map, give, put, team, until};

/// Waits in real time, for something another thread does.
fn soon(b: &mut Bench, secs: u64, mut done: impl FnMut(&mut Bench) -> bool) -> bool {
    let begun = Instant::now();
    while begun.elapsed().as_secs() < secs {
        if done(b) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
        b.step(1);
    }
    false
}

/// The map changes twice, the second time while the mesh of the first one is still being made:
/// that work ends, no frame waits for either of them, and bots walk on the last map.
#[test]
fn a_map_change_stops_the_work_on_the_old_mesh() {
    let Some(vfs) = discover() else { return };
    let mut b = field(1, 1, 1);
    b.run(|g, _| g.make_bot_nav_in_background());
    b.server.change_map(map_named(&vfs, "de_dust2"));
    let _ = b.server.console_command("bot_add_ct");
    b.step(2);
    assert!(!b.run(|g, _| g.bot_nav_built()), "a frame waited for it");
    assert!(bots::makes_nav("de_dust2"));
    b.server.change_map(field_map("yard", 260.0));
    assert!(
        soon(&mut b, 4, |_| !bots::makes_nav("de_dust2")),
        "still busy with the old map"
    );
    for line in ["bot_add_ct", "bot_add_t"] {
        let _ = b.server.console_command(line);
    }
    b.step(2);
    assert!(soon(&mut b, 120, |b| b.run(|g, _| g.bot_nav_built())));
    let there = Vec3::new(500.0, -200.0, 0.0);
    let bot = team(&mut b, Team::Ct)[0];
    put(&mut b, bot, CT_HOME);
    assert_eq!(give(&mut b, bot, BotOrder::Go(there)), Ok(true));
    assert!(
        until(&mut b, 25, |b| super::place(b, bot).distance(there) < 90.0),
        "walks on the mesh of the new map"
    );
}

/// Somebody loads another mesh while bots are on their way: what they knew of the old one is of
/// no use, and must not be looked up in the new one.
#[test]
fn another_mesh_while_bots_play() {
    let dir = std::env::temp_dir().join(format!("bot_mesh_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str| dir.join(name).to_str().unwrap().replace('\\', "/");
    let (small, large) = (file("small.nav"), file("large.nav"));
    let mut ents = super::spawns_at(
        Vec3::new(-300.0, -140.0, 37.0),
        Vec3::new(300.0, -140.0, 37.0),
    );
    for model in ["*1", "*2", "*3", "*4"] {
        ents.push(super::entity(&[
            ("classname", "func_wall"),
            ("model", model),
        ]));
    }
    let mut b = Bench::with_config(
        super::boxes::bsp_with_boxes("cell", ents, &super::fence(400.0, 200.0)),
        ServerConfig {
            max_clients: 4,
            ..Default::default()
        },
        &[],
        false,
    );
    let _ = b.server.console_command(&format!("bot_nav_save {small}"));
    let mut b = field(1, 3, 3);
    let _ = b.server.console_command(&format!("bot_nav_save {large}"));
    let size = |path: &str| std::fs::metadata(path).map_or(0, |m| m.len());
    let sizes = (size(&small), size(&large));
    assert!(sizes.0 > 100 && sizes.1 > sizes.0 * 2, "{sizes:?}");
    for _ in 0..6 {
        b.run(|g, eng| {
            g.restart_round_now(eng);
            g.end_freeze_period(eng);
        });
        // Everybody has a long way before them.
        for (side, to) in [(Team::Ct, T_HOME), (Team::Terrorist, CT_HOME)] {
            for bot in team(&mut b, side) {
                let _ = give(&mut b, bot, BotOrder::Go(to - Vec3::Z * 37.0));
            }
        }
        b.step(130);
        let _ = b.server.console_command(&format!("bot_nav_load {small}"));
        b.step(150);
        let _ = b.server.console_command(&format!("bot_nav_load {large}"));
        b.step(60);
    }
    let _ = std::fs::remove_dir_all(&dir);
    b.run(|g, eng| {
        g.restart_round_now(eng);
        g.end_freeze_period(eng);
    });
    b.step(100);
    for bot in team(&mut b, Team::Ct) {
        let plays = b.run(move |g, _| bots::smart_doing(g.state(), bot).is_some());
        assert!(plays, "the new brain goes on");
    }
}

/// Counts how often somebody looks for a kept mesh.
#[derive(Clone, Default)]
struct Looks(Arc<AtomicUsize>);

impl ConfigStorage for Looks {
    fn load(&self, _: &str) -> Option<String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        None
    }
    fn save(&mut self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn remove(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Without a mesh and without leave to make one the files of the map are read once, not in every
/// frame; and who allows it later gets one.
#[test]
fn a_map_without_a_mesh_is_looked_up_once() {
    let Some(vfs) = discover() else { return };
    let looks = Looks::default();
    let mut game = CsGame::new();
    game.load_bot_assets(&vfs);
    bots::set_nav_cache_storage(game.state_mut(), Some(Box::new(looks.clone())));
    bots::set_nav_cache_dir(game.state_mut(), Some("\0".into()));
    game.make_bot_nav_in_background();
    let config = ServerConfig {
        max_clients: 6,
        ..Default::default()
    };
    let map = map_named(&vfs, "cs_italy");
    let mut b = Bench::with_game(map, config, &[], false, &[], game);
    let _ = b.server.console_command("bot_nav_autogen 0");
    let _ = b.server.console_command("bot_add_ct");
    b.step(60);
    assert!(!team(&mut b, Team::Ct).is_empty());
    let first = looks.0.load(Ordering::Relaxed);
    assert!(first > 0, "nobody looked for a mesh");
    b.step(60);
    assert_eq!(looks.0.load(Ordering::Relaxed), first, "and again");
    assert!(!bots::makes_nav("cs_italy"));
    let _ = b.server.console_command("bot_nav_autogen 1");
    b.step(2);
    assert!(bots::makes_nav("cs_italy"), "allowed now");
}
