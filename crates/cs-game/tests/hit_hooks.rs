//! What plugins hear of bullets and of damage to entities, and that nothing changes for a game
//! in which none of them does anything.

mod common;

use std::sync::{Arc, Mutex};

use common::{Bench, entity, stub_spawns};
use cs_engine::{EdictId, EngineApi, GameDll};
use cs_game::GameState;
use cs_game::bullets::Bullet;
use cs_game::hit_hooks::{BulletHit, EntityDamage};
use cs_game::mod_hooks::CsHookSink;
use cs_game::player::{Team, dmg};
use cs_game::weapons::BulletType;
use cs_mod_api::{HookAction, HookId, HookPhase};
use glam::Vec3;

type BulletDo = Box<dyn FnMut(&mut GameState, &BulletHit) -> HookAction + Send>;
type DamageDo = Box<dyn FnMut(&mut f32) -> HookAction + Send>;

#[derive(Default, Clone)]
struct Heard {
    bullets: Arc<Mutex<Vec<BulletHit>>>,
    damage: Arc<Mutex<Vec<(HookPhase, EntityDamage, f32)>>>,
}

struct Sink {
    listens: bool,
    heard: Heard,
    bullet: BulletDo,
    damage: DamageDo,
}

impl CsHookSink for Sink {
    fn listens(&self, _hook: HookId) -> bool {
        self.listens
    }

    fn on_bullet(
        &mut self,
        g: &mut GameState,
        _eng: &mut EngineApi<'_>,
        hit: &BulletHit,
    ) -> HookAction {
        self.heard.bullets.lock().unwrap().push(*hit);
        (self.bullet)(g, hit)
    }

    fn on_entity_take_damage(
        &mut self,
        _g: &mut GameState,
        _eng: &mut EngineApi<'_>,
        phase: HookPhase,
        event: &EntityDamage,
        damage: &mut f32,
    ) -> HookAction {
        let action = match phase {
            HookPhase::Pre => (self.damage)(damage),
            _ => HookAction::Continue,
        };
        let told = (phase, *event, *damage);
        self.heard.damage.lock().unwrap().push(told);
        action
    }
}

fn quiet() -> Sink {
    Sink {
        listens: true,
        heard: Heard::default(),
        bullet: Box::new(|_, _| HookAction::Continue),
        damage: Box::new(|_| HookAction::Continue),
    }
}

/// The probe at the origin looking along +X, two terrorists, a target that takes damage and one
/// that does not.
fn arena(sink: Option<Sink>) -> (Bench, Heard) {
    let mut entities = stub_spawns();
    for (origin, hurts) in [("0 600 0", "1"), ("0 -600 0", "0")] {
        entities.push(entity(&[
            ("classname", "test_target"),
            ("origin", origin),
            ("health", "1000"),
            ("damageable", hurts),
        ]));
    }
    let mut b = Bench::stub_slots(entities, 3);
    let heard = sink.as_ref().map(|s| s.heard.clone()).unwrap_or_default();
    b.run(|game, eng| {
        if let Some(sink) = sink {
            game.set_hook_sink(Box::new(sink));
        }
        eng.set_cvar("sv_gravity", "0");
        for slot in [1, 2] {
            game.client_put_in_server(eng, slot);
            eng.test_set_client_active(slot, true);
        }
        assert!(game.spawn_player(eng, 0, Team::Ct, 0));
        for (slot, x) in [(1, 216.0), (2, 416.0)] {
            assert!(game.spawn_player(eng, slot, Team::Terrorist, 0));
            let id = eng.client_edict(slot);
            eng.set_origin(id, Vec3::new(x, 0.0, 0.0));
        }
        let me = eng.client_edict(0);
        eng.set_origin(me, Vec3::ZERO);
    });
    (b, heard)
}

const EYE: Vec3 = Vec3::new(0.0, 0.0, 17.0);

fn rifle(dir: Vec3, penetration: i32, spread: f32, seed: u32) -> Bullet {
    Bullet {
        src: EYE,
        dir,
        spread,
        distance: 8192.0,
        penetration,
        kind: BulletType::Player762mm,
        damage: 36,
        range_modifier: 0.98,
        pistol: false,
        shared_rand: seed,
    }
}

fn lost(b: &mut Bench, slot: usize) -> f32 {
    b.run(move |game, _| 100.0 - game.state().players[slot].as_ref().unwrap().health)
}

fn target(eng: &EngineApi<'_>, n: usize) -> EdictId {
    let mut at = None;
    for _ in 0..=n {
        at = eng.find_by_classname(at, "test_target");
    }
    at.unwrap()
}

/// Everything a volley of bullets, pellets and blasts leaves behind.
fn volley(sink: Option<Sink>) -> (Vec<String>, Heard) {
    let (mut b, heard) = arena(sink);
    let mut out = Vec::new();
    for seed in 0..12 {
        let state = b.run(move |game, eng| {
            for slot in [1, 2] {
                game.state_mut().players[slot].as_mut().unwrap().health = 9000.0;
            }
            let bullet = rifle(Vec3::X, 2, 0.05, seed);
            let spread = game.test_fire_bullets3(eng, 0, None, Vec3::ZERO, &bullet);
            game.test_fire_buckshot(eng, 0, Vec3::ZERO, 9, EYE, Vec3::splat(0.05), 3000.0);
            let me = eng.client_edict(0);
            let blast = [Vec3::new(300.0, 0.0, 0.0), Vec3::new(0.0, 500.0, 0.0)];
            for at in blast {
                game.test_radius_damage(eng, at, Some(me), None, Some(me), 60.0, 200.0, dmg::BLAST);
            }
            let health = [1, 2].map(|s| game.state().players[s].as_ref().unwrap().health);
            let targets = [0, 1].map(|n| eng.ent(target(eng, n)).unwrap().health);
            let shoved = [1, 2].map(|s| eng.ent(eng.client_edict(s)).unwrap().velocity);
            format!(
                "{spread} {health:?} {targets:?} {shoved:?} {}",
                game.test_rng()
            )
        });
        out.push(state);
    }
    b.step(5);
    out.push(format!("{:?}", b.probe.messages()));
    (out, heard)
}

#[test]
fn nothing_changes_while_no_plugin_does_anything() {
    let (vanilla, _) = volley(None);
    assert!(vanilla.windows(2).any(|w| w[0] != w[1]), "{vanilla:?}");
    let (deaf, heard) = volley(Some(Sink {
        listens: false,
        ..quiet()
    }));
    assert_eq!(deaf, vanilla);
    assert!(heard.bullets.lock().unwrap().is_empty());
    assert!(heard.damage.lock().unwrap().is_empty());
    let (listening, heard) = volley(Some(quiet()));
    assert_eq!(listening, vanilla);
    assert!(heard.bullets.lock().unwrap().len() > 24);
    assert!(heard.damage.lock().unwrap().len() > 24);
}

fn shoot(b: &mut Bench, dir: Vec3) {
    b.run(move |game, eng| {
        let bullet = rifle(dir, 1, 0.0, 0);
        game.test_fire_bullets3(eng, 0, None, Vec3::ZERO, &bullet);
    });
}

#[test]
fn a_stopped_bullet_hurts_nobody() {
    let (mut b, heard) = arena(Some(Sink {
        bullet: Box::new(|_, _| HookAction::Supercede),
        ..quiet()
    }));
    shoot(&mut b, Vec3::X);
    b.run(|game, eng| {
        game.test_fire_buckshot(eng, 0, Vec3::ZERO, 9, EYE, Vec3::ZERO, 3000.0);
    });
    assert_eq!(lost(&mut b, 1), 0.0);
    let heard = heard.bullets.lock().unwrap();
    assert_eq!(heard.len(), 10);
    let hit = heard[0];
    assert_eq!(hit.start, EYE);
    assert!((hit.end - EYE - Vec3::X * 200.0).length() < 0.1);
    assert_eq!(hit.normal, Vec3::NEG_X);
    assert_eq!(hit.damage, (36.0 * 0.98_f64.powf(0.4)).trunc() as f32);
}

#[test]
fn a_bullet_sent_elsewhere_loses_damage_over_the_whole_way() {
    let start = Vec3::new(416.0, 1000.0, 17.0);
    let send = |g: &mut GameState, hit: &BulletHit| {
        if hit.start == EYE {
            assert!(g.redirect_bullet(Vec3::new(416.0, 1000.0, 17.0), Vec3::NEG_Y));
        }
        HookAction::Continue
    };
    let (mut b, heard) = arena(Some(Sink {
        bullet: Box::new(send),
        ..quiet()
    }));
    shoot(&mut b, Vec3::X);
    // 200 to the first player and 984 from the new start to the second.
    let first = (36.0 * 0.98_f64.powf(200.0 / 500.0)).trunc();
    let second = (first * 0.98_f64.powf(984.0 / 500.0)).trunc() as f32;
    assert_eq!(lost(&mut b, 1), 0.0);
    assert_eq!(lost(&mut b, 2), second);
    assert_eq!(heard.bullets.lock().unwrap()[1].start, start);

    // A pellet: what it does falls with the part of the 3000 units that is behind it.
    b.run(|game, eng| {
        game.state_mut().players[2].as_mut().unwrap().health = 100.0;
        game.test_fire_buckshot(eng, 0, Vec3::ZERO, 9, EYE, Vec3::ZERO, 3000.0);
    });
    let pellet = ((1.0 - 1184.0_f32 / 3000.0) * 20.0).trunc();
    assert_eq!(lost(&mut b, 1), 0.0);
    assert_eq!(lost(&mut b, 2), pellet * 9.0);
}

#[test]
fn no_bullet_goes_in_circles_for_ever() {
    let send = |g: &mut GameState, _: &BulletHit| {
        g.redirect_bullet(EYE, Vec3::X);
        HookAction::Continue
    };
    let (mut b, heard) = arena(Some(Sink {
        bullet: Box::new(send),
        ..quiet()
    }));
    shoot(&mut b, Vec3::X);
    assert_eq!(heard.bullets.lock().unwrap().len(), 8);
    assert!(lost(&mut b, 1) > 0.0, "after the last turn it hits");
    b.run(|game, eng| {
        game.test_fire_buckshot(eng, 0, Vec3::ZERO, 2, EYE, Vec3::ZERO, 3000.0);
        assert!(!game.state_mut().redirect_bullet(EYE, Vec3::X));
    });
    assert_eq!(heard.bullets.lock().unwrap().len(), 24);
}

#[test]
fn damage_to_entities_can_be_changed_and_stopped() {
    let run = |damage: DamageDo| {
        let (mut b, heard) = arena(Some(Sink { damage, ..quiet() }));
        let health = b.run(|game, eng| {
            let (id, me) = (target(eng, 0), eng.client_edict(0));
            game.test_damage_entity(eng, id, Some(me), 40.0, dmg::BLAST);
            eng.ent(id).unwrap().health
        });
        let phases: Vec<_> = heard.damage.lock().unwrap().iter().map(|d| d.0).collect();
        (health, phases)
    };
    let both = vec![HookPhase::Pre, HookPhase::Post];
    assert_eq!(
        run(Box::new(|_| HookAction::Continue)),
        (960.0, both.clone())
    );
    let half: DamageDo = Box::new(|damage| {
        *damage *= 0.5;
        HookAction::Override
    });
    assert_eq!(run(half), (980.0, both));
    let stopped = run(Box::new(|_| HookAction::Supercede));
    assert_eq!(stopped, (1000.0, vec![HookPhase::Pre]));
}

#[test]
fn an_entity_that_takes_no_damage_is_told_too() {
    let (mut b, heard) = arena(Some(quiet()));
    let id = b.run(|game, eng| {
        let (id, me) = (target(eng, 1), eng.client_edict(0));
        let at = Vec3::new(0.0, -560.0, 0.0);
        game.test_radius_damage(eng, at, Some(me), None, Some(me), 60.0, 200.0, dmg::BLAST);
        id
    });
    shoot(&mut b, (Vec3::NEG_Y * 600.0 - EYE).normalize());
    let told = heard.damage.lock().unwrap();
    let told: Vec<_> = told.iter().filter(|d| d.1.entity == id).collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told.iter()
            .all(|d| d.0 == HookPhase::Pre && !d.1.hurts && d.2 > 0.0)
    );
    assert_ne!(told[0].1.bits & dmg::BLAST, 0);
    assert_ne!(told[1].1.bits & dmg::BULLET, 0);
}
