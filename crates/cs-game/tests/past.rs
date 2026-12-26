//! The game goes back in time (`EngineApi::go_back`): the state of every player, the rules and
//! the entities are again what they were, and the HUDs run backwards on the way.

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use common::{Bench, entity, spawns};
use cs_engine::consts::{FL_ONGROUND, SOLID_TRIGGER};
use cs_engine::{EdictId, EngineApi, GameDll, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_game::player::{Team, dmg};
use cs_game::weapons::WeaponId;
use cs_probe::{ProbeClient, ProbeState};
use cs_proto48::delta::GoldSrcUserCmd;
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::CsUserMsg;
use cs_transport::LoopbackEndpoint;
use glam::Vec3;

const IN_ATTACK: u16 = 1 << 0;
const ZONE_AT: Vec3 = Vec3::new(1000.0, 0.0, 0.0);

/// A round with real clients: slot 0 is a terrorist with the bomb, the others are
/// counter-terrorists. They move only when the test says so.
struct Story {
    b: Bench,
    others: Vec<ProbeClient<LoopbackEndpoint>>,
    /// Everything the game knew at the start of each frame, by the time in milliseconds.
    book: BTreeMap<i64, Vec<String>>,
}

impl Story {
    fn new(cts: usize) -> Self {
        let mut entities = spawns(4, 4);
        entities.push(entity(&[
            ("classname", "func_bomb_target"),
            ("origin", "1000 0 0"),
        ]));
        let config = ServerConfig {
            max_clients: 5,
            max_edicts: 256,
            ..Default::default()
        };
        let map = ServerMap::stub_with_entities("test", entities);
        let b = Bench::with_config(map, config, &[("cl_lw", "0")], false);
        let mut story = Self {
            b,
            others: Vec::new(),
            book: BTreeMap::new(),
        };
        for _ in 0..cts {
            story.enter();
        }
        story.run(|_, eng| {
            eng.set_cvar("sv_gravity", "0");
            eng.set_cvar("mp_roundtime", "5");
            for id in eng.entity_ids() {
                if eng.ent(id).is_some_and(|v| v.solid == SOLID_TRIGGER) {
                    eng.set_size(id, Vec3::splat(-150.0), Vec3::splat(150.0));
                    eng.set_origin(id, ZONE_AT);
                }
            }
        });
        for slot in 0..=cts as u8 {
            story.play(slot, if slot == 0 { Team::Terrorist } else { Team::Ct });
        }
        story.run(move |game, eng| {
            game.restart_round_now(eng);
            game.end_freeze_period(eng);
            for slot in 0..=cts as u8 {
                let id = eng.client_edict(slot);
                eng.set_origin(id, Vec3::new(f32::from(slot) * 3000.0, 0.0, 0.0));
                eng.ent_mut(id).unwrap().flags |= FL_ONGROUND;
            }
            game.test_give_c4(eng, 0);
            eng.keep_past(30.0);
        });
        story.rest(1.0);
        story.clear();
        story
    }

    /// One more client enters the game.
    fn enter(&mut self) {
        let name = format!("p{}", self.others.len());
        let endpoint = self.b.hub.connect();
        let config = cs_probe::ProbeConfig {
            name: name.clone(),
            steam_id: 76_561_197_960_265_728 + u64::from(endpoint.id()),
            cdkey_md5_hex: cs_proto48::crypto::md5_hex(name.as_bytes()),
        };
        let to = cs_transport::PeerAddr::Loopback(0);
        let mut probe = ProbeClient::new(endpoint, to, config);
        probe.suppress_moves(true);
        probe.connect();
        self.others.push(probe);
        for _ in 0..400 {
            self.frame();
            if self.others.last().unwrap().state() == &ProbeState::InGame {
                return;
            }
        }
        panic!("{name} did not get into the game");
    }

    fn play(&mut self, slot: u8, team: Team) {
        self.commands(slot, 0, 3);
        let team = if team == Team::Terrorist { "1" } else { "2" };
        for words in [["jointeam", team], ["joinclass", "1"]] {
            let words = words.map(str::to_string);
            self.run(move |game, eng| game.client_command(eng, slot, &words));
            self.commands(slot, 0, 2);
        }
    }

    fn frame(&mut self) {
        for probe in &mut self.others {
            probe.pump(self.b.now);
        }
        self.b.step(1);
    }

    /// Runs `f` as the game at the start of the next frame that is not part of the way back.
    fn run<T: 'static>(
        &mut self,
        f: impl FnOnce(&mut CsGame, &mut EngineApi<'_>) -> T + 'static,
    ) -> T {
        let out = Rc::new(RefCell::new(None));
        let sink = Rc::clone(&out);
        self.b
            .server
            .game_mut()
            .actions
            .push(Box::new(move |game, eng| {
                let page = (millis(eng.time()), everything(game, eng));
                *sink.borrow_mut() = Some((page, f(game, eng)));
            }));
        for _ in 0..2000 {
            self.frame();
            if let Some(((time, page), result)) = out.borrow_mut().take() {
                self.book.entry(time).or_insert(page);
                return result;
            }
        }
        panic!("the game stands still");
    }

    fn rest(&mut self, seconds: f64) {
        for _ in 0..(seconds * 100.0).round() as u32 {
            self.run(|_, _| ());
        }
    }

    /// `frames` commands of the player in `slot`, one in each frame.
    fn commands(&mut self, slot: u8, buttons: u16, frames: usize) {
        for _ in 0..frames {
            self.run(move |game, eng| {
                let id = eng.client_edict(slot);
                let v = eng.ent_mut(id).unwrap();
                v.flags |= FL_ONGROUND;
                v.button = i32::from(buttons);
                let command = GoldSrcUserCmd {
                    msec: 10,
                    buttons,
                    ..Default::default()
                };
                game.run_usercmd(eng, slot, &command, 0);
                eng.ent_mut(id).unwrap().flags |= FL_ONGROUND;
                touch_triggers(game, eng, id);
                game.post_usercmd(eng, slot, &command);
            });
        }
    }

    fn clear(&mut self) {
        self.b.probe.clear_messages();
        for probe in &mut self.others {
            probe.clear_messages();
        }
    }

    /// Back by `seconds` at four times the speed; ends with the first frame that goes on.
    /// Compares what the game knows then with what it knew at that time. The slots in `flying` are
    /// spectators that fly about: they know what they knew before, and only their clocks go back.
    fn back(&mut self, seconds: f64, flying: &[u8]) {
        let (clock_before, before) = self.run(|game, eng| (eng.clock(), everything(game, eng)));
        let (left, clock) = self.run(move |_, eng| (eng.go_back(seconds, 4.0), eng.clock()));
        let left = left.expect("there is something to go back to");
        assert!(clock >= clock_before && left >= seconds - 0.02 && left < seconds + 0.6);
        let (time, clock_now, now) =
            self.run(|game, eng| (eng.time(), eng.clock(), everything(game, eng)));
        assert!(clock_now > clock, "the clients' clock never goes back");
        let flies = |line: &String| {
            let mut names = flying
                .iter()
                .flat_map(|slot| [format!("player {slot}:"), format!("entity {} ", slot + 1)]);
            names.any(|name| line.starts_with(&name))
        };
        let (free, now): (Vec<_>, Vec<_>) = now.into_iter().partition(flies);
        let free_before: Vec<_> = before.into_iter().filter(flies).collect();
        assert_eq!(free.len(), free_before.len());
        // All clocks by the same, which is what the game went back, to the frame.
        let mut all = None;
        for (now, before) in free.iter().zip(&free_before).filter(|(a, b)| a != b) {
            let by = earlier(now, before).unwrap_or_else(|| panic!("{before} {now}"));
            let all = *all.get_or_insert(by);
            assert!((by - all).abs() < 1e-5, "{before} {now} {all}");
            assert!((left - all).abs() < 0.03, "{before} {now} {left}");
        }
        let then = self.book[&millis(time)].iter().filter(|line| !flies(line));
        let then: Vec<String> = then.cloned().collect();
        let only_in = |a: &[String], b: &[String]| {
            let mut left: Vec<&String> = b.iter().collect();
            let alone = a.iter().filter(|line| {
                let at = left.iter().position(|other| other == line);
                at.map(|at| left.remove(at)).is_none()
            });
            alone.cloned().collect::<Vec<_>>()
        };
        let (gone, new) = (only_in(&then, &now), only_in(&now, &then));
        assert!(
            gone.is_empty() && new.is_empty(),
            "only then: {gone:#?}, only now: {new:#?}"
        );
    }
}

/// By how much the moment in one line is before the one in the other, which is the same field.
fn earlier(now: &str, before: &str) -> Option<f64> {
    let number = |line: &str| -> Option<(String, f64)> {
        let (name, value) = line.trim_end_matches(',').rsplit_once(' ')?;
        Some((name.to_string(), value.parse().ok()?))
    };
    let (now, before) = (number(now)?, number(before)?);
    (now.0 == before.0).then_some(before.1 - now.1)
}

fn millis(time: f64) -> i64 {
    (time * 1000.0).round() as i64
}

fn touch_triggers(game: &mut CsGame, eng: &mut EngineApi<'_>, id: EdictId) {
    let (min, max) = eng.ent(id).map(|v| (v.absmin, v.absmax)).unwrap();
    for other in eng.entity_ids() {
        let touches = eng.ent(other).is_some_and(|v| {
            v.solid == SOLID_TRIGGER && v.absmin.cmple(max).all() && v.absmax.cmpge(min).all()
        });
        if touches && other != id {
            game.touch(eng, other, id);
        }
    }
}

/// Every field of the players, the rules and the entities as a line with its whole name, but for
/// those that say only what the client of a player has on its screen.
fn everything(game: &CsGame, eng: &EngineApi<'_>) -> Vec<String> {
    // The HUD starts over, so the game says that the client shows nothing of these, and the next
    // command of the player sends them all. That cannot be seen in the game itself.
    const ON_THE_SCREEN: [&str; 12] = [
        "ammo_last",
        "client_battery",
        "client_fov",
        "client_health",
        "client_hide_hud",
        "f_weapon",
        "hud.next_sbar_update",
        "hud.sbar_state",
        "hud.sbar_string",
        "info_next_time",
        "obs.weapon",
        "train_new",
    ];
    // Which hints the player has read, and who has read one does not need it again.
    const READ: [&str; 1] = ["display_history"];
    let mut lines = Vec::new();
    let mut add = |whose: String, text: String| {
        // The names of the fields the line is in, and how far each is from the left.
        let mut inside: Vec<(usize, &str)> = Vec::new();
        for line in text.lines() {
            let word = line.trim_start();
            let depth = line.len() - word.len();
            inside.retain(|(outer, _)| *outer < depth);
            let (name, value) = word.split_once(": ").unwrap_or(("", word));
            let names = inside.iter().map(|(_, name)| *name).chain([name]);
            let name = names
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
                .join(".");
            if value.ends_with(['{', '[', '(']) {
                let own = word.split_once(": ").map_or("", |(name, _)| name);
                inside.push((depth, own));
            }
            if !ON_THE_SCREEN.contains(&&*name) && !READ.contains(&&*name) {
                lines.push(format!("{whose}: {name}: {value}"));
            }
        }
    };
    let state = game.state();
    for (slot, p) in state.players.iter().enumerate() {
        if let Some(p) = p {
            add(format!("player {slot}"), format!("{p:#?}"));
        }
    }
    add("rules".into(), format!("{:#?}", state.rules));
    let wins = (state.num_terrorist_wins, state.num_ct_wins);
    add("wins".into(), format!("{wins:?}"));
    for id in eng.entity_ids() {
        let v = eng.ent(id).unwrap();
        add(
            format!("entity {} {}", id.index, v.classname),
            format!("{v:#?}"),
        );
    }
    lines
}

fn shot(game: &mut CsGame, eng: &mut EngineApi<'_>, victim: u8, by: u8, damage: f32) {
    game.damage_player(eng, victim, Some(by), damage, dmg::BULLET);
}

#[test]
fn the_game_goes_on_from_what_it_was() {
    let mut story = Story::new(2);
    story.run(|game, eng| {
        game.test_give_named_item(eng, 0, "weapon_ak47");
        shot(game, eng, 1, 0, 30.0);
    });
    story.rest(2.0);
    // The first one runs, throws away the bomb and the gun, kills one and wounds the other.
    story.run(|game, eng| {
        let id = eng.client_edict(0);
        eng.set_origin(id, Vec3::new(500.0, 40.0, 8.0));
        eng.ent_mut(id).unwrap().velocity = Vec3::new(100.0, 0.0, 0.0);
        game.client_command(eng, 0, &["drop".to_string(), "weapon_c4".to_string()]);
        shot(game, eng, 1, 0, 500.0);
        shot(game, eng, 2, 0, 20.0);
        let p = game.state().players[0].as_ref().unwrap();
        assert!(!p.has_c4 && p.frags == 1);
    });
    story.commands(0, IN_ATTACK, 20);
    story.rest(0.7);
    story.back(2.0, &[]);
    let (alive, health, frags, bomb, dropped) = story.run(|game, eng| {
        let player = |slot: usize| game.state().players[slot].as_ref().unwrap();
        let on_ground = eng.find_by_classname(None, "weaponbox").is_some();
        (
            player(1).alive && player(2).alive,
            (player(1).health, player(2).health),
            player(0).frags,
            player(0).has_c4,
            on_ground,
        )
    });
    assert!(alive && bomb && !dropped);
    assert_eq!((health, frags), ((70.0, 100.0), 0));
    // The game does go on: the dead who got up can be killed again.
    story.run(|game, eng| shot(game, eng, 1, 0, 500.0));
    story.commands(1, 0, 5);
    story.rest(1.0);
    assert!(!story.run(|game, _| game.state().players[1].as_ref().unwrap().alive));
    // And go back a second time, over the first one.
    story.back(1.5, &[]);
    assert!(story.run(|game, _| game.state().players[1].as_ref().unwrap().alive));
}

fn messages(story: &Story) -> Vec<CsUserMsg> {
    story.b.messages()
}

#[test]
fn the_huds_run_backwards() {
    let mut story = Story::new(2);
    // Money, health and score change one after the other.
    for step in 1..=3 {
        story.run(move |game, eng| {
            shot(game, eng, 0, 1, 10.0);
            let p = game.state_mut().players[0].as_mut().unwrap();
            p.money = 1000 * step;
            p.frags = step;
        });
        story.commands(0, 0, 3);
        story.rest(0.5);
    }
    story.clear();
    story.back(2.0, &[]);
    story.frame();
    let seen = messages(&story);
    let money: Vec<i32> = seen
        .iter()
        .filter_map(|m| match m {
            CsUserMsg::Money { amount, .. } => Some(*amount),
            _ => None,
        })
        .collect();
    assert!(money.starts_with(&[2000, 1000]), "{money:?}");
    let frags: Vec<i16> = seen
        .iter()
        .filter_map(|m| match m {
            CsUserMsg::ScoreInfo {
                player_id: 1,
                frags,
                ..
            } => Some(*frags),
            _ => None,
        })
        .collect();
    assert!(frags.starts_with(&[2, 1, 0]), "{frags:?}");
    let health: Vec<u8> = seen
        .iter()
        .filter_map(|m| match m {
            CsUserMsg::Health(health) => Some(*health),
            _ => None,
        })
        .collect();
    assert!(health.starts_with(&[80, 90, 100]), "{health:?}");
    let clock: Vec<u16> = seen
        .iter()
        .filter_map(|m| match m {
            CsUserMsg::RoundTime(seconds) => Some(*seconds),
            _ => None,
        })
        .collect();
    assert!(clock.len() > 2 && clock.is_sorted(), "{clock:?}");
}

#[test]
fn a_planted_bomb_flies_back_into_the_hands() {
    let mut story = Story::new(1);
    story.run(|_, eng| {
        let id = eng.client_edict(0);
        eng.set_origin(id, ZONE_AT);
    });
    story.commands(0, 0, 60);
    story.run(|game, eng| {
        game.select_weapon(eng, 0, WeaponId::C4);
        game.set_next_attack(0, 0.0);
        game.weapon_mut(0, WeaponId::C4)
            .unwrap()
            .next_primary_attack = 0.0;
    });
    let mut planted = false;
    for _ in 0..400 {
        story.commands(0, IN_ATTACK, 1);
        planted = story.run(|game, eng| !game.grenades(eng).is_empty());
        if planted {
            break;
        }
    }
    assert!(planted);
    story.rest(0.5);
    story.clear();
    story.back(1.5, &[]);
    story.frame();
    let (bombs, carries) = story.run(|game, eng| {
        let bombs = game.grenades(eng).len();
        (bombs, game.state().players[0].as_ref().unwrap().has_c4)
    });
    assert_eq!((bombs, carries), (0, true));
    let seen = messages(&story);
    let at = |wanted: fn(&CsUserMsg) -> bool| seen.iter().position(wanted);
    let taken = at(|m| matches!(m, CsUserMsg::BombPickup)).expect("the bomb is off the radar");
    let clock = at(|m| matches!(m, CsUserMsg::RoundTime(_))).expect("the round clock is back");
    assert!(at(|m| matches!(m, CsUserMsg::ShowTimer)).is_some());
    assert!(clock > taken);
}

#[test]
fn the_dead_get_up_and_the_older_bodies_stay() {
    let mut story = Story::new(3);
    story.run(|game, eng| shot(game, eng, 1, 0, 500.0));
    // Dying, three seconds on the ground, then only the clients have the body.
    story.commands(1, 0, 450);
    let bodies = |story: &Story| {
        let bodies = messages(story).into_iter().filter_map(|m| match m {
            CsUserMsg::ClCorpse {
                player_id,
                time_diff,
                ..
            } => Some((player_id, time_diff)),
            _ => None,
        });
        bodies.collect::<Vec<_>>()
    };
    assert_eq!(bodies(&story).len(), 1);
    story.run(|game, eng| shot(game, eng, 2, 0, 500.0));
    story.commands(2, 0, 450);
    assert_eq!(bodies(&story).len(), 2);
    story.clear();
    story.back(2.0, &[1, 2]);
    story.rest(0.3);
    // The ground is cleaned, and the bodies lie there again without falling once more.
    let cleaned = story.b.probe.messages().iter().any(|m| {
        matches!(
            m,
            SvcMessage::Event { .. } | SvcMessage::EventReliable { .. }
        )
    });
    assert!(cleaned);
    // Both lie there at first, and once more only the older one when the other gets up.
    assert_eq!(bodies(&story), [(2, -1000), (3, -1000), (2, -1000)]);
}

#[test]
fn who_came_since_stays_and_there_is_one_bomb() {
    let mut story = Story::new(2);
    story.rest(2.0);
    let one_bomb = |story: &mut Story| {
        story.run(|game, _| {
            let players = game.state().players.iter().flatten();
            players.filter(|p| p.has_c4).count()
        })
    };
    // Somebody comes, picks the terrorists and gets the bomb; the one who had it leaves.
    story.enter();
    story.play(3, Team::Terrorist);
    story.run(|game, eng| {
        game.respawn_player(eng, 3);
        game.client_command(eng, 0, &["drop".to_string(), "weapon_c4".to_string()]);
        let on_ground = eng.find_by_classname(None, "weaponbox").unwrap();
        eng.remove_entity(on_ground);
        game.test_give_c4(eng, 3);
        game.state_mut().players[3].as_mut().unwrap().money = 4321;
    });
    assert_eq!(one_bomb(&mut story), 1);
    let before = story.run(|_, eng| eng.time());
    story.run(|_, eng| eng.go_back(2.5, 8.0)).unwrap();
    let (time, money, has) = story.run(|game, eng| {
        let p = game.state().players[3].as_ref().unwrap();
        let carrier = game.state().players[0].as_ref().unwrap();
        (eng.time(), p.money, (carrier.has_c4, p.has_c4))
    });
    assert!(time < before - 2.0);
    assert_eq!((money, has), (4321, (true, false)));
    assert_eq!(one_bomb(&mut story), 1);
}

/// Nobody dies by typing `kill` while the time runs backwards, but the chat goes on: its limit of
/// lines a second is one of the server's clock, not of the time of the game, which stands still.
#[test]
fn on_the_way_back_there_is_only_chat() {
    let mut story = Story::new(1);
    story.rest(2.0);
    story.b.probe.send_stringcmd("say before");
    story.rest(0.1);
    story.run(|_, eng| eng.go_back(2.0, 1.0)).unwrap();
    for command in ["kill", "say meanwhile"] {
        for _ in 0..80 {
            story.frame();
        }
        story.b.probe.send_stringcmd(command);
    }
    for _ in 0..20 {
        story.frame();
    }
    let said = |text: &str| {
        let mut all = messages(&story).into_iter();
        all.any(|m| matches!(m, CsUserMsg::SayText { params, .. } if params.iter().any(|p| p.trim_end() == text)))
    };
    assert!(
        said("before") && said("meanwhile"),
        "{:#?}",
        messages(&story)
    );
    let alive = story.run(|game, _| game.state().players[0].as_ref().unwrap().alive);
    assert!(alive);
}

#[test]
fn a_new_round_is_a_wall() {
    let mut story = Story::new(1);
    story.rest(1.0);
    story.run(|game, eng| game.restart_round_now(eng));
    story.rest(0.05);
    let kept = story.run(|_, eng| eng.past_kept());
    assert!(kept < 0.1, "{kept}");
    story.rest(1.0);
    let kept = story.run(|_, eng| eng.past_kept());
    assert!((0.9..1.1).contains(&kept), "{kept}");
}

#[test]
fn a_dead_player_gets_the_scope_of_the_killer() {
    let mut story = Story::new(1);
    story.run(|game, eng| {
        game.test_give_named_item(eng, 1, "weapon_awp");
        game.set_fov(1, 40);
        let id = eng.client_edict(1);
        eng.ent_mut(id).unwrap().fov = 40.0;
    });
    story.commands(1, 0, 60);
    story.run(|game, eng| shot(game, eng, 0, 1, 500.0));
    story.commands(0, 0, 60);
    story.clear();
    assert!(story.run(|_, eng| eng.watch_past(0, 1, 1.0, 0.5, 1.0)));
    let fovs = |story: &Story| {
        let all = messages(story).into_iter().filter_map(|m| match m {
            CsUserMsg::SetFov(fov) => Some(fov),
            _ => None,
        });
        all.collect::<Vec<u8>>()
    };
    story.rest(0.3);
    assert_eq!(fovs(&story), [40]);
    story.rest(0.5);
    assert_eq!(fovs(&story).last(), Some(&90));
}
