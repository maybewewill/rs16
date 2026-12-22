//! Movement arithmetic to the last bit. The numbers are the original's: `PM_Move` of client.dll
//! and mp.dll (Steam build 10210) was run on some 190000 commands and compared bit by bit. Each
//! input here is one where another order of the same operations, or `float` for `double`, rounds
//! differently.

use glam::Vec3;

use super::consts::IN_DUCK;
use super::duck::pm_duck;
use super::math::angle_vectors;
use super::spectator::{RoamParams, spectator_roam};
use super::types::{PlayerMove, PmCtx, PmTrace, PmWorld};
use super::walk::{
    is_floor, is_steep, pm_add_correct_gravity, pm_fixup_gravity_velocity, pm_fly_move, pm_friction,
};
use super::water::pm_water_move;
use super::{pm_init, pm_move};

/// Empty space with floor below: every trace misses, or hits what `hits` holds first.
#[derive(Default)]
struct Air {
    hits: Vec<PmTrace>,
    target: Option<(Vec3, Vec3)>,
}

impl PmWorld for Air {
    fn player_trace(&mut self, _s: Vec3, e: Vec3, _h: i32, _f: i32, _i: i32) -> PmTrace {
        self.hits.pop().unwrap_or_else(|| PmTrace::miss(e))
    }
    fn test_player_position(&mut self, o: Vec3, _p: Vec3, _h: i32) -> (i32, PmTrace) {
        (-1, PmTrace::miss(o))
    }
    fn point_contents(&mut self, _p: Vec3) -> (i32, i32) {
        (-1, -1)
    }
    fn num_moveents(&self) -> usize {
        0
    }
    fn ladder_contains(&mut self, _m: usize, _o: Vec3, _h: i32) -> bool {
        false
    }
    fn moveent_bounds(&self, _m: usize) -> (Vec3, Vec3) {
        (Vec3::ZERO, Vec3::ZERO)
    }
    fn trace_model(&mut self, _m: usize, _s: Vec3, _e: Vec3) -> (f32, Vec3) {
        (1.0, Vec3::ZERO)
    }
    fn trace_texture(&mut self, _g: i32, _s: Vec3, _e: Vec3) -> Option<String> {
        None
    }
    fn play_sound(&mut self, _c: i32, _n: &str, _v: f32, _a: f32, _f: i32, _p: i32) {}
    fn random_long(&mut self, low: i32, _high: i32) -> i32 {
        low
    }
    fn sys_float_time(&mut self) -> f64 {
        0.0
    }
    fn physent_by_info(&self, _info: i32) -> Option<(Vec3, Vec3)> {
        self.target
    }
    fn physent_is_player(&self, _ent: i32) -> bool {
        false
    }
    fn physent_has_model(&self, _ent: i32) -> bool {
        false
    }
}

fn run<R>(pm: &mut PlayerMove, world: &mut Air, f: impl FnOnce(&mut PmCtx<'_>) -> R) -> R {
    f(&mut PmCtx {
        pm,
        sh: &mut pm_init(None),
        w: world,
    })
}

#[track_caller]
fn same(ours: f32, retail: u32) {
    assert_eq!(
        ours.to_bits(),
        retail,
        "{ours:?} is not {:?}",
        f32::from_bits(retail)
    );
}

#[test]
fn angle_vectors_take_the_double_sine_and_cosine() {
    same(angle_vectors(Vec3::new(0.0, -128.1, 0.0)).0.y, 0xbf49_7492);
    same(angle_vectors(Vec3::new(0.0, 91.26, 0.0)).0.x, 0xbcb4_2320);
}

#[test]
fn ducking_slows_by_a_double_0_333() {
    let mut pm = PlayerMove::default();
    pm.cmd.buttons = IN_DUCK as u16;
    (pm.cmd.forwardmove, pm.cmd.sidemove, pm.cmd.upmove) = (137.0, 137.0, 137.0);
    run(&mut pm, &mut Air::default(), pm_duck);
    same(pm.cmd.forwardmove, 0x4236_7be7);
    same(pm.cmd.sidemove, 0x4236_7be7);
    same(pm.cmd.upmove, 0x4236_7be7);
}

#[test]
fn half_gravity_is_added_in_double() {
    let mut pm = PlayerMove {
        velocity: Vec3::new(0.0, 0.0, -27.9),
        frametime: 0.007,
        ..PlayerMove::default()
    };
    run(&mut pm, &mut Air::default(), pm_add_correct_gravity);
    same(pm.velocity.z, 0xc1f5_9999);

    let mut pm = PlayerMove {
        velocity: Vec3::new(0.0, 0.0, 9.64),
        frametime: 0.033,
        gravity: 0.6,
        ..PlayerMove::default()
    };
    run(&mut pm, &mut Air::default(), pm_fixup_gravity_velocity);
    same(pm.velocity.z, 0x3fdc_28f4);
}

#[test]
fn friction_multiplies_the_frame_time_last() {
    let mut pm = PlayerMove {
        velocity: Vec3::new(100.63, 0.0, 0.0),
        frametime: 0.01,
        friction: 1.5,
        onground: 0,
        ..PlayerMove::default()
    };
    pm.movevars.edgefriction = 1.0;
    pm.movevars.stopspeed = 75.0;
    run(&mut pm, &mut Air::default(), pm_friction);
    same(pm.velocity.x, 0x42bd_2f35);
}

#[test]
fn a_wall_bounces_a_slippery_player_by_a_float_product() {
    let mut pm = PlayerMove {
        velocity: Vec3::new(100.0, 0.0, 0.0),
        frametime: 0.01,
        friction: 0.41,
        ..PlayerMove::default()
    };
    pm.movevars.bounce = 1.96;
    let mut world = Air::default();
    world.hits.push(PmTrace {
        fraction: 0.0,
        plane_normal: Vec3::new(-1.0, 0.0, 0.0),
        ent: 0,
        ..PmTrace::miss(Vec3::ZERO)
    });
    run(&mut pm, &mut world, pm_fly_move);
    same(pm.velocity.x, 0xc2e7_47b0);
}

#[test]
fn swimming_multiplies_in_the_original_order() {
    let swim = |velocity: f32, forwardmove: f32, frametime: f32, friction: f32| {
        let mut pm = PlayerMove {
            velocity: Vec3::new(velocity, 0.0, 0.0),
            forward: Vec3::X,
            maxspeed: 320.0,
            frametime,
            friction,
            ..PlayerMove::default()
        };
        pm.movevars.accelerate = 5.0;
        pm.cmd.forwardmove = forwardmove;
        run(&mut pm, &mut Air::default(), pm_water_move);
        pm.velocity.x
    };
    // Too slow a wish to accelerate: friction alone.
    same(swim(140.19, 0.1, 0.033, 1.5), 0x42e0_dd62);
    same(swim(0.0, 250.0, 0.01, 1.0), 0x4120_0000);
    same(swim(0.0, 108.46, 0.033, 1.0), 0x4165_1149);
}

#[test]
fn an_observer_slows_down_in_the_original_order() {
    let mut velocity = Vec3::new(247.73, 0.0, 0.0);
    spectator_roam(
        &mut Vec3::ZERO.clone(),
        &mut velocity,
        &mut Vec3::X.clone(),
        &mut Vec3::Y.clone(),
        &RoamParams {
            fmove: 0.0,
            smove: 0.0,
            upmove: 0.0,
            frametime: 0.016,
            friction: 4.0,
            stopspeed: 75.0,
            accelerate: 5.0,
            spectatormaxspeed: 500.0,
        },
    );
    same(velocity.x, 0x435f_f2aa);
}

#[test]
fn a_slope_of_exactly_0_7_is_steep() {
    let slope = Vec3::new(0.0, 0.0, 0.7);
    assert!(is_steep(slope) && !is_floor(slope));
    let next = Vec3::new(0.0, 0.0, 0.7f32.next_up());
    assert!(!is_steep(next) && is_floor(next));
}

#[test]
fn only_the_server_moves_a_living_observer_as_a_player() {
    let target = Vec3::new(10.0, 20.0, 30.0);
    let watch = |server: bool, deadflag: i32| {
        let mut pm = PlayerMove {
            iuser1: 2,
            iuser2: 1,
            iuser3: 1,
            deadflag,
            ..PlayerMove::default()
        };
        let mut world = Air {
            target: Some((target, Vec3::ZERO)),
            ..Air::default()
        };
        pm_move(&mut pm, &mut pm_init(None), &mut world, server);
        pm.origin == target
    };
    assert!(watch(false, 0), "client.dll follows the target");
    assert!(!watch(true, 0), "mp.dll does not while the player lives");
    assert!(watch(true, 2));
}
