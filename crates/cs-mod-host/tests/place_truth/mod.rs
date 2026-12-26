//! What a test itself knows of a map's places, shared with the tests of other plugins.

#![allow(dead_code)]

use std::sync::Arc;

use cs_assets::bsp::{BspMap, BspModel, ClipNode, Entity, Leaf, LightmapAtlas, Node, Plane};
use cs_engine::ServerMap;
use cs_mod_host::natives::{EngineSnapshot, EntitySnap};
use cs_mod_host::places::{BrushEnt, BrushKind, EntBox};
use cs_pm::collision::{Hull, WorldCollision};
use glam::Vec3;

const HALF: Vec3 = Vec3::new(16.0, 16.0, 36.0);

/// What a test itself knows of a map, read from the map and not through the mod host.
pub struct Truth {
    pub coll: Arc<WorldCollision>,
    solids: Vec<(usize, Vec3)>,
    water: Vec<(usize, Vec3)>,
    hurt: Vec<(Vec3, Vec3)>,
    /// The boxes of each bomb site's targets.
    pub sites: Vec<Vec<(Vec3, Vec3)>>,
}

pub fn brush(e: &Entity) -> Option<(usize, Vec3)> {
    let model = e.get("model")?.strip_prefix('*')?.parse().ok()?;
    let mut o = e
        .get("origin")
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|v| v.parse().ok());
    let mut next = || o.next().unwrap_or(0.0);
    Some((model, Vec3::new(next(), next(), next())))
}

pub fn passable(class: &str) -> bool {
    class.starts_with("trigger_")
        || class.starts_with("env_")
        || matches!(
            class,
            "func_illusionary"
                | "func_ladder"
                | "func_water"
                | "func_bomb_target"
                | "func_buyzone"
                | "func_hostage_rescue"
                | "func_vip_safetyzone"
                | "func_escapezone"
                | "func_monsterclip"
                | "func_friction"
                | "func_mortar_field"
        )
}

impl Truth {
    pub fn new(coll: Arc<WorldCollision>, entities: &[Entity]) -> Self {
        let mut truth = Self {
            coll,
            solids: Vec::new(),
            water: Vec::new(),
            hurt: Vec::new(),
            sites: Vec::new(),
        };
        for e in entities {
            let Some((model, origin)) = brush(e) else {
                continue;
            };
            let Some((mins, maxs)) = truth.coll.model_bounds(model) else {
                continue;
            };
            let bounds = (mins + origin, maxs + origin);
            match e.classname() {
                "func_water" => truth.water.push((model, origin)),
                "trigger_hurt" => truth.hurt.push(bounds),
                "func_bomb_target" => {
                    let near = |a: &(Vec3, Vec3)| {
                        a.0.cmple(bounds.1 + 128.0).all() && bounds.0.cmple(a.1 + 128.0).all()
                    };
                    let mut joined = vec![bounds];
                    truth.sites.retain(|site| {
                        let touches = site.iter().any(near);
                        if touches {
                            joined.extend(site);
                        }
                        !touches
                    });
                    truth.sites.push(joined);
                }
                class if !passable(class) => truth.solids.push((model, origin)),
                _ => {}
            }
        }
        truth
    }

    /// The first thing a standing player meets from `a` to `b`, as the share of the way.
    pub fn hull_trace(&self, a: Vec3, b: Vec3) -> (f32, bool) {
        let world = self.coll.trace_world(a, b, Hull::Standing);
        self.solids.iter().fold(
            (world.fraction, world.start_solid),
            |(fraction, solid), &(model, origin)| {
                let t = self.coll.trace_model(model, origin, a, b, Hull::Standing);
                (fraction.min(t.fraction), solid || t.start_solid)
            },
        )
    }

    pub fn sees(&self, from: Vec3, to: Vec3) -> bool {
        self.coll.trace_world(from, to, Hull::Point).fraction >= 1.0
    }

    /// Why a standing player must not be put at `p`.
    pub fn faults(&self, p: Vec3) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.hull_trace(p, p).1 {
            out.push("in solid");
        }
        let (fraction, _) = self.hull_trace(p, p - Vec3::Z * 20.0);
        if fraction >= 1.0 {
            out.push("no floor");
        }
        let drop = fraction.min(1.0) * 20.0;
        let liquid = |q: Vec3| {
            matches!(self.coll.point_contents(q, Hull::Point), -5..=-3 | -14..=-9)
                || self.water.iter().any(|&(model, origin)| {
                    self.coll
                        .model_point_contents(model, origin, q, Hull::Point)
                        != -1
                })
        };
        if liquid(p) || liquid(p - Vec3::Z * 35.0) {
            out.push("in water");
        }
        if self
            .coll
            .point_contents(p - Vec3::Z * (drop + 38.0), Hull::Point)
            == -6
        {
            out.push("on sky");
        }
        if self
            .hurt
            .iter()
            .any(|(mins, maxs)| (p - HALF).cmple(*maxs).all() && mins.cmple(p + HALF).all())
        {
            out.push("in trigger_hurt");
        }
        out
    }
}

/// Whether two players at `a` and `b` are clear of each other.
pub fn apart(a: Vec3, b: Vec3) -> bool {
    (a.truncate() - b.truncate()).length() >= 40.0 || (a.z - b.z).abs() >= 72.0
}

/// A map of solid boxes in an open world, with `models` as the boxes of brush models 1 and up.
/// Every box has all four hulls, grown by the half size of the hull's player.
pub fn box_bsp(solids: &[(Vec3, Vec3)], models: &[(Vec3, Vec3)]) -> BspMap {
    const EMPTY: i16 = -1;
    const SOLID: i16 = -2;
    let leaf = |contents: i32| Leaf {
        contents,
        vis_offset: -1,
        mins: [0; 3],
        maxs: [0; 3],
        first_mark_surface: 0,
        num_mark_surfaces: 0,
        ambient_levels: [0; 4],
    };
    let mut planes: Vec<Plane> = Vec::new();
    let mut nodes: Vec<Node> = Vec::new();
    let mut clipnodes: Vec<ClipNode> = Vec::new();
    let mut tree = |boxes: &[(Vec3, Vec3)]| {
        let mut heads = [0i32; 4];
        for hull in [Hull::Point, Hull::Standing, Hull::Large, Hull::Crouched] {
            let point = hull == Hull::Point;
            let first = if point { nodes.len() } else { clipnodes.len() };
            heads[hull as usize] = first as i32;
            for (k, (mins, maxs)) in boxes.iter().enumerate() {
                let (lo, hi) = (*mins - hull.half_extents(), *maxs + hull.half_extents());
                // A point tree ends in leaves (leaf 0 solid, 1 empty), a clip tree in contents.
                let (empty, solid) = if point { (-2, -1) } else { (EMPTY, SOLID) };
                let outside = if k + 1 < boxes.len() {
                    (first + 6 * (k + 1)) as i16
                } else {
                    empty
                };
                for i in 0..6 {
                    let (axis, side) = (i >> 1, i & 1);
                    let mut normal = Vec3::ZERO;
                    normal[axis] = 1.0;
                    planes.push(Plane {
                        normal,
                        dist: if side == 0 { hi[axis] } else { lo[axis] },
                        plane_type: axis as i32,
                    });
                    let mut children = [0i16; 2];
                    children[side] = outside;
                    children[side ^ 1] = if i < 5 {
                        (first + 6 * k + i + 1) as i16
                    } else {
                        solid
                    };
                    let plane = planes.len() - 1;
                    if point {
                        nodes.push(Node {
                            plane: plane as u32,
                            children,
                            mins: [0; 3],
                            maxs: [0; 3],
                            first_face: 0,
                            num_faces: 0,
                        });
                    } else {
                        clipnodes.push(ClipNode {
                            plane: plane as i32,
                            children,
                        });
                    }
                }
            }
        }
        heads
    };
    let model = |mins: Vec3, maxs: Vec3, head_nodes: [i32; 4]| BspModel {
        mins,
        maxs,
        origin: Vec3::ZERO,
        head_nodes,
        vis_leafs: 0,
        first_face: 0,
        num_faces: 0,
    };
    let mut out = vec![model(
        Vec3::splat(-4096.0),
        Vec3::splat(4096.0),
        tree(solids),
    )];
    for b in models {
        out.push(model(b.0, b.1, tree(std::slice::from_ref(b))));
    }
    // A hull ends at the last node, which therefore must not be a root.
    nodes.push(Node {
        plane: 0,
        children: [-1, -1],
        mins: [0; 3],
        maxs: [0; 3],
        first_face: 0,
        num_faces: 0,
    });
    clipnodes.push(ClipNode {
        plane: 0,
        children: [SOLID, SOLID],
    });
    BspMap {
        name: "boxes".into(),
        skyname: String::new(),
        entities: Vec::new(),
        spawns: Vec::new(),
        hostage_spawns: Vec::new(),
        brush_entities: Vec::new(),
        planes,
        vertices_raw: Vec::new(),
        visibility: Vec::new(),
        nodes,
        texinfos: Vec::new(),
        faces: Vec::new(),
        lighting: Vec::new(),
        clipnodes,
        leafs: vec![leaf(-2), leaf(-1)],
        mark_surfaces: Vec::new(),
        edges: Vec::new(),
        surf_edges: Vec::new(),
        models: out,
        render_vertices: Vec::new(),
        render_indices: Vec::new(),
        batches: Vec::new(),
        textures: Vec::new(),
        lightmap_atlas: LightmapAtlas {
            width: 0,
            height: 0,
            rgba: Vec::new(),
            packed_faces: 0,
        },
    }
}

pub fn b(x1: f32, y1: f32, z1: f32, x2: f32, y2: f32, z2: f32) -> (Vec3, Vec3) {
    (Vec3::new(x1, y1, z1), Vec3::new(x2, y2, z2))
}

/// A walled yard cut in two by a wall with two doorways: both bomb sites to the north, one with
/// a `func_wall` crate and one with a `trigger_hurt`, the counter-terrorists' spawns to the south.
pub fn yard() -> (BspMap, Vec<Entity>) {
    let solids = [
        b(-1500.0, -1500.0, -64.0, 1500.0, 1500.0, 0.0),
        b(-1432.0, -1432.0, 0.0, -1400.0, 1432.0, 256.0),
        b(1400.0, -1432.0, 0.0, 1432.0, 1432.0, 256.0),
        b(-1400.0, -1432.0, 0.0, 1400.0, -1400.0, 256.0),
        b(-1400.0, 1400.0, 0.0, 1400.0, 1432.0, 256.0),
        b(-1400.0, -16.0, 0.0, -800.0, 16.0, 192.0),
        b(-672.0, -16.0, 0.0, 672.0, 16.0, 192.0),
        b(800.0, -16.0, 0.0, 1400.0, 16.0, 192.0),
    ];
    let models = [
        b(600.0, 600.0, 0.0, 900.0, 900.0, 96.0),
        b(-900.0, 600.0, 0.0, -600.0, 900.0, 96.0),
        b(716.0, 716.0, 0.0, 788.0, 788.0, 64.0),
        b(-700.0, 820.0, 0.0, -600.0, 900.0, 64.0),
    ];
    let entity =
        |pairs: &[(&str, String)]| Entity::from_pairs(pairs.iter().map(|(k, v)| (*k, v.clone())));
    let mut entities: Vec<Entity> = [
        "func_bomb_target",
        "func_bomb_target",
        "func_wall",
        "trigger_hurt",
    ]
    .iter()
    .enumerate()
    .map(|(i, class)| {
        entity(&[
            ("classname", (*class).to_string()),
            ("model", format!("*{}", i + 1)),
        ])
    })
    .collect();
    for i in 0..4 {
        let x = i as f32 * 64.0;
        for (class, y) in [
            ("info_player_start", -1200.0),
            ("info_player_deathmatch", 1200.0),
        ] {
            entities.push(entity(&[
                ("classname", class.to_string()),
                ("origin", format!("{x} {y} 37")),
            ]));
        }
    }
    (box_bsp(&solids, &models), entities)
}

/// The same for a server that runs.
pub fn server_map(name: &str, (mut bsp, entities): (BspMap, Vec<Entity>)) -> ServerMap {
    bsp.entities = entities;
    let mut raw = vec![0u8; 4 + 15 * 8];
    raw[0] = 30;
    ServerMap::from_bsp(name, &raw, Arc::new(bsp)).unwrap()
}

/// A snapshot of `entities` on `bsp`, as the host takes it of a running map.
pub fn snapshot_of(bsp: &BspMap, entities: &[Entity]) -> EngineSnapshot {
    let mut snap = EngineSnapshot {
        collision: Some(Arc::new(WorldCollision::from_bsp(bsp))),
        ..EngineSnapshot::default()
    };
    for (i, e) in entities.iter().enumerate() {
        let index = 40 + i as u16;
        let class = e.classname().to_string();
        let brush = brush(e);
        let mut origin = [0.0; 3];
        for (o, v) in origin
            .iter_mut()
            .zip(e.get("origin").unwrap_or_default().split_whitespace())
        {
            *o = v.parse().expect("origin");
        }
        if let Some((model, at)) = brush {
            let solid = !passable(&class);
            snap.boxes.insert(
                index,
                EntBox {
                    absmin: (bsp.models[model].mins + at).to_array(),
                    absmax: (bsp.models[model].maxs + at).to_array(),
                    brush: Some(BrushEnt {
                        model,
                        origin: at.to_array(),
                        kind: BrushKind::of(&class, solid, 0, false),
                    }),
                },
            );
        }
        snap.entities.insert(
            index,
            EntitySnap {
                index,
                serial: 0,
                classname: class,
                origin,
                velocity: [0.0; 3],
                health: 0.0,
                flags: 0,
            },
        );
    }
    snap
}
