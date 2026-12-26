//! Ways through the maps made in code, moved with the real hulls: a list of what the keys do in
//! each frame. The same way always gives the same bits.

use cs_assets::bsp::BspMap;
use cs_assets::test_maps::{self, MapSource};
use cs_pm::collision::WorldCollision;
use cs_pm::physent::{self as pe, PhysEnt, PhysEntView, PhysModel};
use cs_pm::pm::{MoveVars, PlayerMove, PmShared, PmTrace, PmWorld, pm_move};
use cs_vfs::Vfs;
use glam::Vec3;

pub const JUMP: u16 = 2;
pub const DUCK: u16 = 4;
const FORWARD: u16 = 8;
const LEFT: u16 = 512;
const RIGHT: u16 = 1024;

/// What the player holds in one frame.
#[derive(Default)]
pub struct Keys {
    /// 1 is forward, -1 back.
    pub ahead: f32,
    /// 1 is right, -1 left.
    pub side: f32,
    pub pitch: f32,
    pub yaw: f32,
    pub buttons: u16,
    /// What a `trigger_push` adds.
    pub push: Vec3,
}

pub struct Route {
    pub name: &'static str,
    pub map: fn() -> MapSource,
    pub start: Vec3,
    pub velocity: Vec3,
    pub airaccelerate: f32,
    pub frames: u32,
    pub keys: fn(u32, &PlayerMove) -> Keys,
}

/// Runs, then jumps each time the ground is touched and turns with the strafe key held.
fn strafe_jumps(frame: u32, pm: &PlayerMove) -> Keys {
    if frame < 80 {
        return Keys {
            ahead: 1.0,
            ..Keys::default()
        };
    }
    let turn = (frame - 80) % 24;
    let (side, swing) = if turn < 12 {
        (-1.0, turn as f32 * 2.0)
    } else {
        (1.0, (24 - turn) as f32 * 2.0)
    };
    let jump = pm.onground != -1 && pm.oldbuttons & i32::from(JUMP) == 0;
    Keys {
        side,
        yaw: swing - 12.0,
        buttons: if jump { JUMP } else { 0 },
        ..Keys::default()
    }
}

/// Left against the ramp, a little more to the outside with time.
fn along_the_ramp(frame: u32, _: &PlayerMove) -> Keys {
    Keys {
        side: -1.0,
        yaw: 90.0 - frame as f32 * 0.03,
        ..Keys::default()
    }
}

/// Up, looking up, and over the top.
fn up_the_ladder(_: u32, _: &PlayerMove) -> Keys {
    Keys {
        ahead: 1.0,
        pitch: -60.0,
        yaw: 90.0,
        ..Keys::default()
    }
}

/// Half way up, then off with a jump.
fn off_the_ladder(frame: u32, pm: &PlayerMove) -> Keys {
    Keys {
        buttons: if frame == 90 { JUMP } else { 0 },
        ..up_the_ladder(frame, pm)
    }
}

/// Runs to the edge and lets go of the keys just before it.
fn stops_at_the_edge(frame: u32, _: &PlayerMove) -> Keys {
    Keys {
        ahead: if frame < 158 { 1.0 } else { 0.0 },
        ..Keys::default()
    }
}

/// Over the edge into the water, down and up again.
fn into_the_water(frame: u32, _: &PlayerMove) -> Keys {
    Keys {
        ahead: 1.0,
        pitch: if frame < 260 { 40.0 } else { -40.0 },
        yaw: 10.0,
        ..Keys::default()
    }
}

/// A push ahead for a third of a second, on the ground and with a jump in it.
fn pushed(frame: u32, _: &PlayerMove) -> Keys {
    Keys {
        yaw: 90.0,
        buttons: if frame == 15 { JUMP } else { 0 },
        push: if frame < 33 {
            Vec3::Y * 400.0
        } else {
            Vec3::ZERO
        },
        ..Keys::default()
    }
}

/// From crate to crate with a jump and a duck in the air.
fn up_the_crates(frame: u32, pm: &PlayerMove) -> Keys {
    let step = frame % 100;
    let duck = (32..70).contains(&step) && pm.onground == -1;
    Keys {
        ahead: 1.0,
        buttons: if step == 30 { JUMP } else { 0 } | if duck { DUCK } else { 0 },
        ..Keys::default()
    }
}

pub fn all() -> Vec<Route> {
    let route = |name, map: fn() -> MapSource, start: (f32, f32, f32), frames, keys| Route {
        name,
        map,
        start: start.into(),
        velocity: Vec3::ZERO,
        airaccelerate: 10.0,
        frames,
        keys,
    };
    // 2 units over the ramp: 1200 below the player, 68 from the middle of the hull to a corner.
    let surf = |name, airaccelerate| Route {
        velocity: Vec3::new(0.0, 600.0, -100.0),
        airaccelerate,
        ..route(
            name,
            test_maps::surf_ramps,
            (100.0, -2590.0, 1270.0),
            600,
            along_the_ramp,
        )
    };
    let yard = test_maps::hns_yard;
    let tower = test_maps::kz_tower;
    vec![
        surf("surf with 10", 10.0),
        surf("surf with 100", 100.0),
        route(
            "strafe jumps",
            test_maps::huge,
            (-3000.0, 0.0, 37.0),
            600,
            strafe_jumps,
        ),
        route(
            "over the ladder",
            yard,
            (0.0, 150.0, 37.0),
            250,
            up_the_ladder,
        ),
        route(
            "off the ladder",
            yard,
            (0.0, 150.0, 37.0),
            200,
            off_the_ladder,
        ),
        route(
            "up the crates",
            yard,
            (330.0, -40.0, 37.0),
            400,
            up_the_crates,
        ),
        route(
            "stop at the edge",
            tower,
            (-190.0, 0.0, 149.0),
            300,
            stops_at_the_edge,
        ),
        route(
            "into the water",
            tower,
            (-190.0, 0.0, 149.0),
            500,
            into_the_water,
        ),
        route(
            "pushed",
            test_maps::surf_ramps,
            (0.0, -2900.0, 1469.0),
            100,
            pushed,
        ),
    ]
}

/// The map and what is solid or a ladder in it.
pub struct Place {
    pub walls: WorldCollision,
    pub solid: Vec<PhysEnt>,
    pub ladders: Vec<PhysEnt>,
}

impl Place {
    pub fn new(source: &MapSource) -> Self {
        let map = BspMap::parse("test", &source.compile(), &Vfs::from_memory([])).expect("a map");
        let walls = WorldCollision::from_bsp(&map);
        let entity = |model: usize, info: i32, skin: i32| {
            let (mins, maxs) = walls.model_bounds(model).expect("a model");
            PhysEnt {
                view: PhysEntView {
                    info,
                    player: 0,
                    origin: Vec3::ZERO,
                    angles: Vec3::ZERO,
                    mins,
                    maxs,
                    solid: if skin == 0 { 4 } else { 0 },
                    skin,
                    rendermode: 0,
                    movetype: 7,
                    is_brush_model: true,
                    model_mins: mins,
                    model_maxs: maxs,
                },
                model: PhysModel::Brush(model),
                hitboxes: None,
            }
        };
        let (mut solid, mut ladders) = (vec![entity(0, 0, 0)], Vec::new());
        for thing in &map.entities {
            let model = thing.get("model").and_then(|m| m.strip_prefix('*'));
            let Some(model) = model.and_then(|m| m.parse().ok()) else {
                continue;
            };
            match thing.classname() {
                "func_ladder" => ladders.push(entity(model, 0, pe::CONTENTS_LADDER)),
                "func_wall" | "func_breakable" | "func_button" | "func_door" => {
                    solid.push(entity(model, solid.len() as i32 + 40, 0));
                }
                _ => {}
            }
        }
        Self {
            walls,
            solid,
            ladders,
        }
    }
}

/// The world for `pm_move`.
pub struct Ground<'a> {
    pub place: &'a Place,
    pub time: f64,
}

pub fn trace(t: pe::PmTraceResult) -> PmTrace {
    PmTrace {
        allsolid: t.allsolid,
        startsolid: t.startsolid,
        inopen: t.inopen,
        inwater: t.inwater,
        fraction: t.fraction,
        endpos: t.endpos,
        plane_normal: t.plane_normal,
        plane_dist: t.plane_dist,
        ent: t.ent,
        deltavelocity: Vec3::ZERO,
        hitgroup: t.hitgroup,
    }
}

impl PmWorld for Ground<'_> {
    fn player_trace(&mut self, from: Vec3, to: Vec3, hull: i32, flags: i32, not: i32) -> PmTrace {
        let place = self.place;
        trace(pe::player_trace(
            &place.walls,
            &place.solid,
            from,
            to,
            hull,
            flags,
            not,
        ))
    }
    fn test_player_position(&mut self, origin: Vec3, at: Vec3, hull: i32) -> (i32, PmTrace) {
        let place = self.place;
        let (ent, t) = pe::test_player_position(&place.walls, &place.solid, origin, at, hull);
        (ent, trace(t))
    }
    fn point_contents(&mut self, p: Vec3) -> (i32, i32) {
        pe::point_contents(&self.place.walls, &self.place.solid, p)
    }
    fn num_moveents(&self) -> usize {
        self.place.ladders.len()
    }
    fn ladder_contains(&mut self, n: usize, origin: Vec3, hull: i32) -> bool {
        pe::ladder_contains(&self.place.walls, &self.place.ladders[n], origin, hull)
    }
    fn moveent_bounds(&self, n: usize) -> (Vec3, Vec3) {
        let view = &self.place.ladders[n].view;
        (view.model_mins, view.model_maxs)
    }
    fn trace_model(&mut self, n: usize, from: Vec3, to: Vec3) -> (f32, Vec3) {
        pe::trace_model(&self.place.walls, &self.place.ladders[n], from, to)
    }
    fn trace_texture(&mut self, ground: i32, from: Vec3, to: Vec3) -> Option<String> {
        pe::trace_texture(&self.place.walls, &self.place.solid, ground, from, to)
    }
    fn play_sound(&mut self, _: i32, _: &str, _: f32, _: f32, _: i32, _: i32) {}
    fn random_long(&mut self, low: i32, _: i32) -> i32 {
        low
    }
    fn sys_float_time(&mut self) -> f64 {
        self.time
    }
    fn physent_by_info(&self, _: i32) -> Option<(Vec3, Vec3)> {
        None
    }
    fn physent_is_player(&self, _: i32) -> bool {
        false
    }
    fn physent_has_model(&self, _: i32) -> bool {
        true
    }
}

impl Route {
    /// The player before the first frame.
    pub fn player(&self) -> PlayerMove {
        PlayerMove {
            origin: self.start,
            velocity: self.velocity,
            multiplayer: true,
            server: true,
            maxspeed: 320.0,
            clientmaxspeed: 250.0,
            movevars: MoveVars {
                stopspeed: 75.0,
                accelerate: 5.0,
                airaccelerate: self.airaccelerate,
                gravity: 800.0,
                maxspeed: 320.0,
                ..MoveVars::default()
            },
            ..PlayerMove::default()
        }
    }

    /// One frame of 10 ms in `world`.
    pub fn step(
        &self,
        frame: u32,
        pm: &mut PlayerMove,
        shared: &mut PmShared,
        world: &mut impl PmWorld,
    ) {
        self.press(frame, pm);
        pm_move(pm, shared, world, true);
        pm.oldbuttons = i32::from(pm.cmd.buttons);
    }

    pub fn press(&self, frame: u32, pm: &mut PlayerMove) {
        let keys = (self.keys)(frame, pm);
        let mut buttons = keys.buttons;
        for (held, button) in [
            (keys.ahead > 0.0, FORWARD),
            (keys.side < 0.0, LEFT),
            (keys.side > 0.0, RIGHT),
        ] {
            buttons |= if held { button } else { 0 };
        }
        pm.cmd.msec = 10;
        pm.cmd.viewangles = Vec3::new(keys.pitch, keys.yaw, 0.0);
        pm.cmd.forwardmove = keys.ahead * 400.0;
        pm.cmd.sidemove = keys.side * 400.0;
        pm.cmd.upmove = 0.0;
        pm.cmd.buttons = buttons;
        pm.angles = pm.cmd.viewangles;
        pm.frametime = (10.0f64 * 0.001) as f32;
        pm.time = (frame * 10 + 5000) as f32;
        pm.basevelocity = keys.push;
        pm.usehull = i32::from(pm.flags & 0x4000 != 0);
    }
}
