//! Ways one row of samples wide. A cell of the mesh needs floor under four samples; in a duct or on
//! a stair not much wider than a body the grid may find one line of floor only, and what lies
//! behind would be out of reach.

use super::*;

/// How far beside its samples such a way may reach.
const BESIDE: f32 = 12.0;

/// Two samples next to each other that belong to no cell, and how far a body can stand on both
/// sides of the line between them.
#[derive(Debug, Clone, Copy)]
struct Link {
    from: usize,
    to: usize,
    dir: NavDir,
    low: f32,
    high: f32,
}

fn next(nodes: &[NavNode], i: usize, dir: NavDir) -> Option<usize> {
    nodes[i].to[dir.as_index()]
}

/// Whether the cell on one of the sides of this link is whole.
fn in_cell(nodes: &[NavNode], i: usize, dir: NavDir) -> bool {
    let back = if dir == NavDir::South {
        NavDir::West
    } else {
        NavDir::North
    };
    let beside = next(nodes, i, back)
        .is_some_and(|n| next(nodes, n, back.opposite()) == Some(i) && is_closed_cell(nodes, n));
    beside || is_closed_cell(nodes, i)
}

/// The free room beside the line, if a body fits there at all.
fn room<W: NavWorld + ?Sized>(world: &W, a: Vec3, b: Vec3, dir: NavDir) -> Option<(f32, f32)> {
    let side = dir.to_vec2().perp().abs().extend(0.0);
    let middle = a.lerp(b, 0.5);
    let floor = get_ground_height(world, middle.with_z(a.z.max(b.z)));
    let middle = middle.with_z(floor.map_or(middle.z, |f| f.0));
    let free = |off: f32| {
        let on = [a, middle, b];
        on.iter()
            .all(|p| fits(world, *p + side * off, Hull::Crouched))
    };
    let step = 4.0;
    let most = (BESIDE / step) as i32;
    let near = (0..=most * 2).map(|i| if i % 2 == 0 { i / 2 } else { -(i + 1) / 2 });
    let mut near = near.filter(|i| i.abs() <= most);
    let first = near.find(|i| free(*i as f32 * step))?;
    let (mut low, mut high) = (first, first);
    while low > -most && free((low - 1) as f32 * step) {
        low -= 1;
    }
    while high < most && free((high + 1) as f32 * step) {
        high += 1;
    }
    let (low, high) = (low as f32 * step, high as f32 * step);
    // Some width it must have.
    let more = ((8.0 - (high - low)) * 0.5).max(0.0);
    Some((low - more, high + more))
}

fn holds(area: &NavArea, p: Vec3) -> bool {
    let inside = |v: f32, a: f32, b: f32| v >= a - 0.1 && v <= b + 0.1;
    inside(p.x, area.nw_corner.x, area.se_corner.x)
        && inside(p.y, area.nw_corner.y, area.se_corner.y)
        && (area.z_at(p.x, p.y) - p.z).abs() <= STEP_HEIGHT + 0.5
}

fn connect(areas: &mut [NavArea], from: usize, to: usize, dir: NavDir) {
    let id = areas[to].id;
    let list = &mut areas[from].connections[dir.as_index()];
    if !list.contains(&id) {
        list.push(id);
    }
}

/// Adds areas for the narrow ways that join what is not joined directly, or that lead to one of the
/// `ends`: a ladder, somebody's start, a hostage.
pub(super) fn add_narrow_ways<W: NavWorld + ?Sized>(
    world: &W,
    nodes: &[NavNode],
    ends: &[Vec3],
    areas: &mut Vec<NavArea>,
) {
    let wanted = |n: usize| {
        let feet = nodes[n].pos;
        ends.iter().any(|e| {
            let off = *e - feet;
            off.truncate().length() < 40.0 && (-20.0..80.0).contains(&off.z)
        })
    };
    let mut links = Vec::new();
    for from in 0..nodes.len() {
        for dir in [NavDir::East, NavDir::South] {
            if !is_bi_linked(nodes, from, dir) || in_cell(nodes, from, dir) {
                continue;
            }
            let Some(to) = next(nodes, from, dir) else {
                continue;
            };
            if let Some((low, high)) = room(world, nodes[from].pos, nodes[to].pos, dir) {
                links.push(Link {
                    from,
                    to,
                    dir,
                    low,
                    high,
                });
            }
        }
    }
    let mut at: HashMap<usize, Vec<usize>> = HashMap::new();
    for l in &links {
        for n in [l.from, l.to] {
            at.entry(n).or_insert_with(|| {
                let all = areas.iter().enumerate();
                all.filter(|(_, a)| holds(a, nodes[n].pos))
                    .map(|(i, _)| i)
                    .collect()
            });
        }
    }
    // What ends nowhere leads nowhere.
    let mut tied: HashMap<usize, usize> = HashMap::new();
    for l in &links {
        *tied.entry(l.from).or_default() += 1;
        *tied.entry(l.to).or_default() += 1;
    }
    loop {
        let before = links.len();
        links.retain(|l| {
            let loose = [l.from, l.to]
                .iter()
                .any(|n| tied[n] < 2 && at[n].is_empty() && !wanted(*n));
            if loose {
                for n in [l.from, l.to] {
                    *tied.entry(n).or_default() -= 1;
                }
            }
            !loose
        });
        if links.len() == before {
            break;
        }
    }
    // The links of one way, and the areas it joins.
    let mut way = vec![usize::MAX; links.len()];
    let mut ways = 0;
    for first in 0..links.len() {
        if way[first] != usize::MAX {
            continue;
        }
        let (mut open, mut joins) = (vec![first], Vec::new());
        let mut leads = false;
        way[first] = ways;
        while let Some(i) = open.pop() {
            for n in [links[i].from, links[i].to] {
                leads |= at[&n].is_empty() && wanted(n);
                if !at[&n].is_empty() {
                    joins.extend(&at[&n]);
                    continue;
                }
                for (j, l) in links.iter().enumerate() {
                    if way[j] == usize::MAX && (l.from == n || l.to == n) {
                        way[j] = ways;
                        open.push(j);
                    }
                }
            }
        }
        joins.sort_unstable();
        joins.dedup();
        let joined = |a: usize, b: usize| {
            let id = areas[b].id;
            a == b || areas[a].connections.iter().any(|c| c.contains(&id))
        };
        let known = joins
            .iter()
            .all(|a| joins.iter().all(|b| joined(*a, *b) || joined(*b, *a)));
        if known && !leads {
            for w in way.iter_mut().filter(|w| **w == ways) {
                *w = usize::MAX - 1;
            }
        }
        ways += 1;
    }
    let mut kept = way.iter().map(|w| *w < usize::MAX - 1);
    links.retain(|_| kept.next().unwrap_or(false));

    let first = areas.len();
    let last = areas.iter().map(|a| a.id).max().unwrap_or(0);
    for (id, l) in (last + 1..).zip(&links) {
        let (a, b) = (&nodes[l.from], &nodes[l.to]);
        let side = l.dir.to_vec2().perp().abs().extend(0.0);
        let (ne_z, sw_z) = if l.dir == NavDir::South {
            (a.pos.z, b.pos.z)
        } else {
            (b.pos.z, a.pos.z)
        };
        let mut area = NavArea {
            id,
            attributes: NavAttribute::NONE,
            nw_corner: a.pos + side * l.low,
            se_corner: b.pos + side * l.high,
            ne_z,
            sw_z,
            connections: Default::default(),
            hiding_spots: Vec::new(),
            approach_spots: Vec::new(),
            encounters: Vec::new(),
            place_id: UNDEFINED_PLACE,
            ladders_up: Vec::new(),
            ladders_down: Vec::new(),
        };
        if a.attributes.contains(NavAttribute::CROUCH)
            || b.attributes.contains(NavAttribute::CROUCH)
        {
            area.attributes.insert(NavAttribute::CROUCH);
        }
        areas.push(area);
    }
    for (i, l) in links.iter().enumerate() {
        for (n, out) in [(l.from, l.dir.opposite()), (l.to, l.dir)] {
            for (j, o) in links.iter().enumerate() {
                if j != i && (o.from == n || o.to == n) {
                    connect(areas, first + i, first + j, out);
                }
            }
            for &wide in &at[&n] {
                // It may begin at the side of the area.
                let dirs = [
                    out,
                    NavDir::North,
                    NavDir::East,
                    NavDir::South,
                    NavDir::West,
                ];
                let beyond = dirs.into_iter().find(|d| {
                    let p = nodes[n].pos + (d.to_vec2() * 2.0).extend(0.0);
                    holds(&areas[wide], p)
                });
                let dir = beyond.unwrap_or(out);
                connect(areas, first + i, wide, dir);
                connect(areas, wide, first + i, dir.opposite());
            }
        }
    }
    debug!("{} narrow pieces", links.len());
}
