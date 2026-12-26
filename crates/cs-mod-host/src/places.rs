//! Places for players: whether a standing player fits at a point, and which spots can be walked
//! to from a box. Both go through the world and the solid brush entities.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};

use cs_mod_api::{MAX_WALK_SPOTS, WalkSpot};
use cs_pm::collision::{CONTENTS_EMPTY, Hull, TraceResult, WorldCollision, in_world};
use glam::{IVec3, Vec3};

const CONTENTS_SKY: i32 = -6;
/// The highest step a walking player climbs (`sv_stepsize`).
const STEP: f32 = 18.0;
/// The height a jump clears.
const JUMP: f32 = 45.0;
/// Distance between neighbouring spots of a walk, and the length of one move of it.
const GRID: f32 = 32.0;
const MOVE: f32 = 16.0;
/// Spots of one cell closer in height than this are the same spot.
const SAME_Z: f32 = 24.0;
/// The steepest floor a player stands on.
const FLOOR_NORMAL_Z: f32 = 0.7;
/// Grid cells to each side of a box's middle that are tried as starts of a walk.
const MAX_SEED_CELLS: i32 = 16;

/// An entity's absolute box, and its brush model if it has one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntBox {
    pub absmin: [f32; 3],
    pub absmax: [f32; 3],
    pub brush: Option<BrushEnt>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushEnt {
    pub model: usize,
    pub origin: [f32; 3],
    pub kind: BrushKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushKind {
    /// No player can be inside it.
    Solid,
    /// Solid, but it opens or breaks, so it does not end a walk.
    Opens,
    /// `trigger_hurt`.
    Hurt,
    Water,
    /// No bearing on places.
    Other,
}

impl BrushKind {
    /// The kind of a brush entity; `skin` holds the contents of a liquid brush. `shut`: no
    /// player can break it (glass that takes no damage).
    pub fn of(classname: &str, solid: bool, skin: i32, shut: bool) -> Self {
        match classname {
            "trigger_hurt" => Self::Hurt,
            "func_breakable" if shut && solid => Self::Solid,
            // A broken one is whole again in the next round.
            "func_breakable" | "func_pushable" => Self::Opens,
            "func_door" | "func_door_rotating" if solid => Self::Opens,
            _ if is_liquid(skin) => Self::Water,
            _ if solid => Self::Solid,
            _ => Self::Other,
        }
    }
}

/// Water, slime, lava and the water currents.
fn is_liquid(contents: i32) -> bool {
    matches!(contents, -5..=-3 | -14..=-9)
}

/// The area `node` belongs to: the walks that meet are one.
fn area(areas: &mut [usize], mut node: usize) -> usize {
    while areas[node] != node {
        areas[node] = areas[areas[node]];
        node = areas[node];
    }
    node
}

fn join(areas: &mut [usize], a: usize, b: usize) {
    let (a, b) = (area(areas, a), area(areas, b));
    areas[a] = b;
}

/// A node of a walk.
struct Node {
    pos: Vec3,
    dist: f32,
    parent: Option<usize>,
    done: bool,
    /// The spot written out for this node or for the nearest node before it that has one.
    out: i32,
}

pub struct PlaceWorld<'a> {
    coll: &'a WorldCollision,
    brushes: Vec<(BrushEnt, Vec3, Vec3)>,
}

impl<'a> PlaceWorld<'a> {
    pub fn new(coll: &'a WorldCollision, boxes: &BTreeMap<u16, EntBox>) -> Self {
        let brushes = boxes
            .values()
            .filter_map(|b| {
                let brush = b.brush.filter(|e| e.kind != BrushKind::Other)?;
                Some((
                    brush,
                    Vec3::from_array(b.absmin),
                    Vec3::from_array(b.absmax),
                ))
            })
            .collect();
        Self { coll, brushes }
    }

    /// A player's hull from `start` to `end`; `walk` leaves out what opens or breaks.
    fn trace(&self, start: Vec3, end: Vec3, hull: Hull, walk: bool) -> TraceResult {
        let mut best = self.coll.trace_world(start, end, hull);
        let half = hull.half_extents();
        let (lo, hi) = (start.min(end) - half, start.max(end) + half);
        for &(brush, absmin, absmax) in &self.brushes {
            let solid = brush.kind == BrushKind::Solid || (brush.kind == BrushKind::Opens && !walk);
            if !solid || !(lo.cmple(absmax).all() && absmin.cmple(hi).all()) {
                continue;
            }
            let origin = Vec3::from_array(brush.origin);
            let hit = self.coll.trace_model(brush.model, origin, start, end, hull);
            let start_solid = best.start_solid || hit.start_solid;
            if hit.fraction < best.fraction {
                best = hit;
            }
            best.start_solid = start_solid;
        }
        best
    }

    fn in_liquid(&self, p: Vec3) -> bool {
        is_liquid(self.coll.point_contents(p, Hull::Point))
            || self.brushes.iter().any(|&(brush, absmin, absmax)| {
                brush.kind == BrushKind::Water
                    && absmin.cmple(p).all()
                    && p.cmple(absmax).all()
                    && self.coll.model_point_contents(
                        brush.model,
                        Vec3::from_array(brush.origin),
                        p,
                        Hull::Point,
                    ) != CONTENTS_EMPTY
            })
    }

    fn hurts(&self, pos: Vec3) -> bool {
        let half = Hull::Standing.half_extents();
        let (lo, hi) = (pos - half, pos + half);
        self.brushes.iter().any(|&(brush, absmin, absmax)| {
            brush.kind == BrushKind::Hurt && lo.cmple(absmax).all() && absmin.cmple(hi).all()
        })
    }

    /// Whether a player whose origin is `pos`, on a floor, fits there and is safe.
    fn standable(&self, pos: Vec3) -> bool {
        let below = pos - Vec3::Z * 38.0;
        !self.trace(pos, pos, Hull::Standing, false).start_solid
            && !self.in_liquid(pos)
            && !self.in_liquid(pos - Vec3::Z * 35.0)
            && self.coll.point_contents(pos, Hull::Point) != CONTENTS_SKY
            && self.coll.point_contents(below, Hull::Point) != CONTENTS_SKY
            && !self.hurts(pos)
    }

    /// The origin of a standing player dropped from `point` onto a floor at most `max_drop`
    /// below it; `None` if it does not fit, or would stand in water, on the sky or in harm.
    pub fn stand(&self, point: Vec3, max_drop: f32) -> Option<Vec3> {
        if !in_world(point) || !max_drop.is_finite() {
            return None;
        }
        let max_drop = max_drop.clamp(0.0, 8192.0);
        // A point exactly on its floor counts as solid.
        [0.0, 1.0].into_iter().find_map(|lift| {
            let start = point + Vec3::Z * lift;
            let end = point - Vec3::Z * max_drop;
            let down = self.trace(start, end, Hull::Standing, false);
            (!down.start_solid
                && down.fraction < 1.0
                && down.plane_normal.z >= FLOOR_NORMAL_Z
                && self.standable(down.end_pos))
            .then_some(down.end_pos)
        })
    }

    /// One move of a player: up to `rise`, `delta` forward, down onto a floor at most `rise`
    /// below. A ducked player's `from` and result are those of the player standing there.
    fn step(&self, from: Vec3, delta: Vec3, hull: Hull, rise: f32) -> Option<Vec3> {
        let duck = Vec3::Z * (Hull::Standing.half_extents().z - hull.half_extents().z);
        let start = from - duck;
        let up = self.trace(start, start + Vec3::Z * rise, hull, true);
        if up.start_solid {
            return None;
        }
        let ahead = self.trace(up.end_pos, up.end_pos + delta, hull, true);
        if ahead.start_solid || ahead.fraction < 1.0 {
            return None;
        }
        let bottom = ahead.end_pos - Vec3::Z * (up.end_pos.z - start.z + rise);
        let mut down = self.trace(ahead.end_pos, bottom, hull, false);
        if down.start_solid {
            // Inside a door's or a breakable's box.
            down = self.trace(ahead.end_pos, bottom, hull, true);
        }
        (!down.start_solid && down.fraction < 1.0 && down.plane_normal.z >= FLOOR_NORMAL_Z)
            .then_some(down.end_pos + duck)
    }

    /// Where a player going from `from` straight towards `(x, y)` ends up there: walking, else
    /// jumping and ducking.
    fn walk(&self, from: Vec3, x: f32, y: f32) -> Option<Vec3> {
        let delta = Vec3::new(x - from.x, y - from.y, 0.0);
        if let Some(pos) = self.step(from, delta, Hull::Standing, STEP)
            && (pos.z - from.z).abs() <= 2.0
        {
            return Some(pos);
        }
        let moves = (delta.length() / MOVE).ceil().max(1.0);
        [(Hull::Standing, STEP), (Hull::Crouched, JUMP)]
            .into_iter()
            .find_map(|(hull, rise)| {
                (0..moves as u32).try_fold(from, |p, _| self.step(p, delta / moves, hull, rise))
            })
    }

    /// The spots a standing player can walk to from inside the box `mins..maxs`, nearest first,
    /// no further than `max_distance` on foot. A spot's parent is before it in the list.
    ///
    /// Only the largest connected area is listed, so a sealed room that reaches into the box
    /// is left out.
    pub fn walk_area(&self, mins: Vec3, maxs: Vec3, max_distance: f32) -> Vec<WalkSpot> {
        self.walk_up_to(MAX_WALK_SPOTS, mins, maxs, max_distance)
    }

    /// [`walk_area`](Self::walk_area) of a much larger area, but only spots that are at least
    /// `spacing` from each other. The parent of a spot is the next of these on the way back.
    pub fn walk_area_apart(
        &self,
        mins: Vec3,
        maxs: Vec3,
        max_distance: f32,
        spacing: f32,
    ) -> Vec<WalkSpot> {
        if spacing.is_nan() || spacing < GRID {
            return self.walk_area(mins, maxs, max_distance);
        }
        let all = self.walk_up_to(8 * MAX_WALK_SPOTS, mins, maxs, max_distance);
        let mut cells: HashMap<IVec3, Vec<(Vec3, i32)>> = HashMap::new();
        let mut moved: Vec<i32> = Vec::with_capacity(all.len());
        let mut kept: Vec<WalkSpot> = Vec::new();
        for spot in all {
            let at = Vec3::from_array(spot.origin);
            let cell = (at / spacing).floor().as_ivec3();
            let near = |n: i32| {
                let next = cell + IVec3::new(n % 3, n / 3 % 3, n / 9) - IVec3::ONE;
                let there = cells.get(&next).map_or(&[][..], Vec::as_slice);
                let other = there.iter().find(|(place, _)| place.distance(at) < spacing);
                other.map(|(_, number)| *number)
            };
            let parent = usize::try_from(spot.parent).map_or(-1, |p| moved[p]);
            let near = (0..27).find_map(near);
            if near.is_some() || kept.len() >= MAX_WALK_SPOTS {
                moved.push(near.filter(|_| parent < 0).unwrap_or(parent));
                continue;
            }
            let number = kept.len() as i32;
            moved.push(number);
            cells.entry(cell).or_default().push((at, number));
            kept.push(WalkSpot { parent, ..spot });
        }
        kept
    }

    fn walk_up_to(&self, most: usize, mins: Vec3, maxs: Vec3, max_distance: f32) -> Vec<WalkSpot> {
        if !in_world(mins) || !in_world(maxs) || !max_distance.is_finite() {
            return Vec::new();
        }
        let middle = (mins + maxs) * 0.5;
        let cells = ((maxs - mins) * 0.5 / GRID)
            .floor()
            .clamp(Vec3::ZERO, Vec3::splat(MAX_SEED_CELLS as f32));
        let (cells_x, cells_y) = (cells.x as i32, cells.y as i32);

        let mut nodes: Vec<Node> = Vec::new();
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut heap = BinaryHeap::new();
        let key = |dist: f32| (dist * 16.0) as u32;

        // A box whose own lattice points are all blocked (a target around a pillar) is tried
        // again with a ring around it.
        for ring in [0, 2] {
            let (cells_x, cells_y) = (cells_x + ring, cells_y + ring);
            for i in -cells_x..=cells_x {
                for j in -cells_y..=cells_y {
                    for level in [maxs.z, middle.z, mins.z] {
                        let top = level + 37.0;
                        let point =
                            Vec3::new(middle.x + i as f32 * GRID, middle.y + j as f32 * GRID, top);
                        let Some(pos) = self.stand(point, top - mins.z + 4.0) else {
                            continue;
                        };
                        let cell = grid.entry((i, j)).or_default();
                        if pos.z - 36.0 <= maxs.z + 8.0
                            && !cell
                                .iter()
                                .any(|&n| (nodes[n].pos.z - pos.z).abs() < SAME_Z)
                        {
                            cell.push(nodes.len());
                            heap.push(Reverse((0, nodes.len())));
                            nodes.push(Node {
                                pos,
                                dist: 0.0,
                                parent: None,
                                done: false,
                                out: -1,
                            });
                        }
                    }
                }
            }
            if !nodes.is_empty() {
                break;
            }
        }

        let mut areas: Vec<usize> = (0..nodes.len()).collect();
        for (&(i, j), cell) in &grid {
            for (di, dj) in [(1, 0), (0, 1), (1, 1), (1, -1)] {
                let Some(other) = grid.get(&(i + di, j + dj)) else {
                    continue;
                };
                for (&a, &b) in cell.iter().flat_map(|a| other.iter().map(move |b| (a, b))) {
                    let to = nodes[b].pos;
                    if area(&mut areas, a) != area(&mut areas, b)
                        && self
                            .walk(nodes[a].pos, to.x, to.y)
                            .is_some_and(|p| (p.z - to.z).abs() < SAME_Z)
                    {
                        join(&mut areas, a, b);
                    }
                }
            }
        }

        let cell_of = |p: Vec3| {
            (
                ((p.x - middle.x) / GRID).round() as i32,
                ((p.y - middle.y) / GRID).round() as i32,
            )
        };
        let mut spots: Vec<WalkSpot> = Vec::new();
        // The node of each spot.
        let mut spot_nodes: Vec<usize> = Vec::new();
        while let Some(Reverse((_, at))) = heap.pop() {
            if nodes[at].done {
                continue;
            }
            nodes[at].done = true;
            let (pos, dist) = (nodes[at].pos, nodes[at].dist);
            let back = nodes[at].parent.map_or(-1, |p| nodes[p].out);
            nodes[at].out = back;
            if self.hurts(pos) {
                continue;
            }
            if self.standable(pos) {
                nodes[at].out = spots.len() as i32;
                spot_nodes.push(at);
                spots.push(WalkSpot {
                    origin: pos.to_array(),
                    distance: dist,
                    parent: back,
                });
                if spots.len() >= most {
                    break;
                }
            }
            let (ci, cj) = cell_of(pos);
            for (di, dj) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (ni, nj) = (ci + di, cj + dj);
                let x = middle.x + ni as f32 * GRID;
                let y = middle.y + nj as f32 * GRID;
                let next = dist + (x - pos.x).hypot(y - pos.y);
                if next > max_distance || nodes.len() >= 2 * most {
                    continue;
                }
                // Already as near on the same floor: no need to trace.
                let near = grid.get(&(ni, nj)).and_then(|cell| {
                    cell.iter()
                        .copied()
                        .find(|&n| (nodes[n].pos.z - pos.z).abs() < SAME_Z && nodes[n].dist <= next)
                });
                if let Some(n) = near {
                    // Unless that one was reached from another start: two walks may meet here.
                    let to = nodes[n].pos;
                    if area(&mut areas, at) != area(&mut areas, n)
                        && self
                            .walk(pos, to.x, to.y)
                            .is_some_and(|p| (p.z - to.z).abs() < SAME_Z)
                    {
                        join(&mut areas, at, n);
                    }
                    continue;
                }
                let Some(to) = self.walk(pos, x, y) else {
                    continue;
                };
                let cell = grid.entry((ni, nj)).or_default();
                let found = cell
                    .iter()
                    .copied()
                    .find(|&n| (nodes[n].pos.z - to.z).abs() < SAME_Z);
                if let Some(n) = found {
                    join(&mut areas, at, n);
                }
                let n = match found {
                    Some(n) if nodes[n].done || nodes[n].dist <= next => continue,
                    Some(n) => {
                        nodes[n].pos = to;
                        nodes[n].dist = next;
                        nodes[n].parent = Some(at);
                        n
                    }
                    None => {
                        cell.push(nodes.len());
                        let of_at = area(&mut areas, at);
                        areas.push(of_at);
                        nodes.push(Node {
                            pos: to,
                            dist: next,
                            parent: Some(at),
                            done: false,
                            out: -1,
                        });
                        nodes.len() - 1
                    }
                };
                heap.push(Reverse((key(next), n)));
            }
        }

        let mut sizes: HashMap<usize, usize> = HashMap::new();
        for n in 0..nodes.len() {
            *sizes.entry(area(&mut areas, n)).or_default() += 1;
        }
        let Some((&largest, _)) = sizes.iter().max_by_key(|&(&root, &size)| (size, root)) else {
            return spots;
        };
        // Where each spot goes in the list that is kept; a parent is always of the same area.
        let mut moved = vec![-1; spots.len()];
        let mut kept = Vec::with_capacity(spots.len());
        for (i, mut spot) in spots.into_iter().enumerate() {
            if area(&mut areas, spot_nodes[i]) == largest {
                spot.parent = usize::try_from(spot.parent).map_or(-1, |p| moved[p]);
                moved[i] = kept.len() as i32;
                kept.push(spot);
            }
        }
        kept
    }
}
