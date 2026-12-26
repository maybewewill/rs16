//! A map in memory: a floor at `z = 0` and boxes on it.

use std::sync::Arc;

use cs_assets::bsp::{BspMap, BspModel, ClipNode, Entity, Leaf, LightmapAtlas, Node, Plane};
use cs_engine::ServerMap;
use cs_engine::collision::Hull;
use glam::Vec3;

const CONTENTS_EMPTY: i32 = -1;
const CONTENTS_SOLID: i32 = -2;

fn minimal_bsp_raw() -> Vec<u8> {
    let mut raw = vec![0u8; 4 + 15 * 8];
    raw[..4].copy_from_slice(&30i32.to_le_bytes());
    raw
}

/// Real `BspMap` with a solid floor at `z = 0` (`z < 0` solid across all 4 GoldSrc hulls)
/// plus axis-aligned brush submodels (`*1`, `*2`, ...), each baked in GoldSrc world coordinates
/// `(mins, maxs)` (so `origin = 0 0 0` matches real compiled HL/CS BSP brush models, including
/// `PM_LadderMove`'s `ladder_center = (modelmins + modelmaxs) * 0.5`).
pub fn bsp_with_boxes(name: &str, entities: Vec<Entity>, boxes: &[(Vec3, Vec3)]) -> ServerMap {
    let leaf = |contents: i32| Leaf {
        contents,
        vis_offset: -1,
        mins: [0; 3],
        maxs: [0; 3],
        first_mark_surface: 0,
        num_mark_surfaces: 0,
        ambient_levels: [0; 4],
    };
    let mut planes = vec![
        Plane {
            normal: Vec3::Z,
            dist: 0.0,
            plane_type: 2,
        },
        Plane {
            normal: Vec3::Z,
            dist: 36.0,
            plane_type: 2,
        },
        Plane {
            normal: Vec3::Z,
            dist: 32.0,
            plane_type: 2,
        },
        Plane {
            normal: Vec3::Z,
            dist: 18.0,
            plane_type: 2,
        },
    ];
    let mut nodes = vec![Node {
        plane: 0,
        children: [-2, -1],
        mins: [0; 3],
        maxs: [0; 3],
        first_face: 0,
        num_faces: 0,
    }];
    let mut clipnodes = vec![
        ClipNode {
            plane: 1,
            children: [CONTENTS_EMPTY as i16, CONTENTS_SOLID as i16],
        },
        ClipNode {
            plane: 2,
            children: [CONTENTS_EMPTY as i16, CONTENTS_SOLID as i16],
        },
        ClipNode {
            plane: 3,
            children: [CONTENTS_EMPTY as i16, CONTENTS_SOLID as i16],
        },
        // Sentinel clipnode so `hull_range(Hull::Crouched)` has `first (2) < last (>= 3)`
        // even when `boxes` is empty (ReHLDS `PM_RecursiveHullCheck` treats `first >= last`
        // as empty space!).
        ClipNode {
            plane: 3,
            children: [CONTENTS_EMPTY as i16, CONTENTS_SOLID as i16],
        },
    ];
    let mut leafs = vec![leaf(CONTENTS_SOLID), leaf(CONTENTS_EMPTY)];
    let mut models = vec![BspModel {
        mins: Vec3::new(-4096.0, -4096.0, -64.0),
        maxs: Vec3::new(4096.0, 4096.0, 4096.0),
        origin: Vec3::ZERO,
        head_nodes: [0, 0, 1, 2],
        vis_leafs: 1,
        first_face: 0,
        num_faces: 0,
    }];

    for (k, &(bmin, bmax)) in boxes.iter().enumerate() {
        leafs.push(leaf(CONTENTS_SOLID));
        let mut head_nodes = [0i32; 4];
        for hull in [Hull::Point, Hull::Standing, Hull::Large, Hull::Crouched] {
            let ext = match hull {
                Hull::Point => Vec3::ZERO,
                Hull::Standing => Vec3::new(16.0, 16.0, 36.0),
                Hull::Large => Vec3::new(32.0, 32.0, 32.0),
                Hull::Crouched => Vec3::new(16.0, 16.0, 18.0),
            };
            let lo = bmin - ext;
            let hi = bmax + ext;
            let plane_base = planes.len() as i32;
            for i in 0..6 {
                let axis = i >> 1;
                let mut normal = Vec3::ZERO;
                normal[axis] = 1.0;
                let dist = if i & 1 == 0 { hi[axis] } else { lo[axis] };
                planes.push(Plane {
                    normal,
                    dist,
                    plane_type: axis as i32,
                });
            }
            let first = if hull == Hull::Point {
                nodes.len()
            } else {
                clipnodes.len()
            } as i16;
            let outside = if hull == Hull::Point {
                -2
            } else {
                CONTENTS_EMPTY as i16
            };
            let inside_child = if hull == Hull::Point {
                -(2 + k as i16) - 1
            } else {
                CONTENTS_SOLID as i16
            };
            for i in 0..6i16 {
                let side = (i & 1) as usize;
                let mut children = [0i16; 2];
                children[side] = outside;
                children[side ^ 1] = if i != 5 { first + i + 1 } else { inside_child };
                if hull == Hull::Point {
                    nodes.push(Node {
                        plane: (plane_base + i32::from(i)) as u32,
                        children,
                        mins: [0; 3],
                        maxs: [0; 3],
                        first_face: 0,
                        num_faces: 0,
                    });
                } else {
                    clipnodes.push(ClipNode {
                        plane: plane_base + i32::from(i),
                        children,
                    });
                }
            }
            head_nodes[hull as usize] = i32::from(first);
        }
        models.push(BspModel {
            mins: bmin,
            maxs: bmax,
            origin: Vec3::ZERO,
            head_nodes,
            vis_leafs: 0,
            first_face: 0,
            num_faces: 0,
        });
    }

    let bsp = BspMap {
        name: name.into(),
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
        leafs,
        mark_surfaces: Vec::new(),
        edges: Vec::new(),
        surf_edges: Vec::new(),
        models,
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
    };
    ServerMap::from_bsp(name, &minimal_bsp_raw(), Arc::new(bsp)).expect("valid BSP")
}
