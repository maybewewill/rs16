//! The map tests run on: one large empty room, made here, so that a test needs no file of the game.

use std::sync::Arc;

use cs_assets::bsp::{BspMap, BspModel, ClipNode, Entity, Leaf, LightmapAtlas, Node, Plane};
use cs_engine::ServerMap;
use cs_pm::collision::Hull;
use glam::Vec3;

/// The room: the floor is at 0.
const MINS: Vec3 = Vec3::new(-1536.0, -1536.0, 0.0);
const MAXS: Vec3 = Vec3::new(1536.0, 1536.0, 768.0);
const SOLID: i32 = -2;
const EMPTY: i32 = -1;

/// The six sides as planes, each with the side that is outside. Leaf 0 is solid, leaf 1 the room.
fn sides(shrink: Vec3) -> impl Iterator<Item = (Plane, usize)> {
    let (mins, maxs) = (MINS + shrink, MAXS - shrink);
    (0..3).flat_map(move |axis| {
        let plane = move |dist| Plane {
            normal: Vec3::AXES[axis],
            dist,
            plane_type: axis as i32,
        };
        [(plane(mins[axis]), 1), (plane(maxs[axis]), 0)]
    })
}

fn bsp(entities: Vec<Entity>) -> BspMap {
    let mut planes = Vec::new();
    let mut nodes = Vec::new();
    for (plane, outside) in sides(Vec3::ZERO) {
        let next = nodes.len() as i16 + 1;
        let inside = if next == 6 { -2 } else { next };
        let mut children = [inside; 2];
        children[outside] = -1;
        nodes.push(Node {
            plane: planes.len() as u32,
            children,
            mins: [0; 3],
            maxs: [0; 3],
            first_face: 0,
            num_faces: 0,
        });
        planes.push(plane);
    }
    let mut clipnodes = Vec::new();
    let mut head_nodes = [0; 4];
    let hulls = [Hull::Standing, Hull::Large, Hull::Crouched];
    for (head, hull) in head_nodes.iter_mut().skip(1).zip(hulls) {
        *head = clipnodes.len() as i32;
        for (side, (plane, outside)) in sides(hull.half_extents()).enumerate() {
            let next = clipnodes.len() as i16 + 1;
            let mut children = [if side == 5 { EMPTY as i16 } else { next }; 2];
            children[outside] = SOLID as i16;
            clipnodes.push(ClipNode {
                plane: planes.len() as i32,
                children,
            });
            planes.push(plane);
        }
    }
    let leaf = |contents| Leaf {
        contents,
        vis_offset: -1,
        mins: [0; 3],
        maxs: [0; 3],
        first_mark_surface: 0,
        num_mark_surfaces: 0,
        ambient_levels: [0; 4],
    };
    BspMap {
        name: String::new(),
        skyname: String::new(),
        entities,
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
        leafs: vec![leaf(SOLID), leaf(EMPTY)],
        mark_surfaces: Vec::new(),
        edges: Vec::new(),
        surf_edges: Vec::new(),
        models: vec![BspModel {
            mins: MINS,
            maxs: MAXS,
            origin: Vec3::ZERO,
            head_nodes,
            vis_leafs: 1,
            first_face: 0,
            num_faces: 0,
        }],
        textures: Vec::new(),
        lightmap_atlas: LightmapAtlas {
            width: 0,
            height: 0,
            rgba: Vec::new(),
            packed_faces: 0,
        },
        render_vertices: Vec::new(),
        render_indices: Vec::new(),
        batches: Vec::new(),
    }
}

fn entity(pairs: &[(&str, &str)]) -> Entity {
    let pair = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
    Entity {
        properties: pairs.iter().map(pair).collect(),
    }
}

/// The room with 16 places to start for each team: the counter-terrorists at the west wall look
/// east, the terrorists opposite look at them.
pub(super) fn map(name: &str) -> ServerMap {
    let mut entities = vec![entity(&[("classname", "worldspawn")])];
    for n in 0..16 {
        let y = n * 96 - 720;
        let (west, east) = (format!("-512 {y} 37"), format!("512 {y} 37"));
        entities.push(entity(&[
            ("classname", "info_player_start"),
            ("origin", &west),
        ]));
        entities.push(entity(&[
            ("classname", "info_player_deathmatch"),
            ("origin", &east),
            ("angles", "0 180 0"),
        ]));
    }
    // The checksum reads only the header of the file.
    let mut header = vec![0; 4 + 15 * 8];
    header[0] = 30;
    let bsp = Arc::new(bsp(entities));
    ServerMap::from_bsp(name, &header, bsp).unwrap_or_else(|| ServerMap::stub(name))
}
