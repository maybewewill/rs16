//! What a player who knows a map has in the head: places, how long the ways between them are, what
//! can be seen from where, the ways to the goals and good places to wait at them. Made from the
//! navigation mesh and the walls when the map starts; nothing in it is written by hand.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};

use cs_assets::nav::{HidingSpotFlags, NavAttribute, NavDir};
use glam::Vec3;

use crate::nav_gen::{NavWorld, NavZoneKind, STEP_HEIGHT};
use crate::nav_mesh::NavMesh;

/// Where the eyes are above the floor: standing, and what a gun sees of a standing player.
pub const EYES: f32 = 53.0;
const DUCKED_EYES: f32 = 30.0;
/// How fast players run.
pub const RUN: f32 = 250.0;
/// At most so many places on a map; they get larger until that is enough.
const MOST: usize = 700;
/// How far anybody looks for enemies.
const FAR: f32 = 4200.0;
/// Units of the table of times, in seconds.
const TICK: f32 = 0.05;
const NO_WAY: u16 = u16::MAX;
/// Directions in which each place knows how far one can look.
pub const DIRS: usize = 16;

pub type Cell = u16;

/// A piece of the floor, about four steps wide.
#[derive(Debug, Clone)]
pub struct Place {
    pub floor: Vec3,
    /// A spot of the navigation mesh here is behind cover.
    pub cover: bool,
    pub crouch: bool,
    /// How far one can look from here in each of the [`DIRS`] directions.
    pub far: [u16; DIRS],
    links: Vec<(Cell, f32)>,
    /// The places among them to which one only gets with a jump, a fall or on a ladder.
    steep: Vec<Cell>,
}

impl Place {
    /// Only one body wide, a doorway or a steep stair: who waits here is in everybody's way.
    pub fn tight(&self) -> bool {
        let (a, b) = self.far.split_at(DIRS / 2);
        a.iter().zip(b).any(|(a, b)| a + b < 70)
    }

    pub fn eyes(&self) -> Vec3 {
        // Where one has to duck the eyes of somebody who stands are in the ceiling.
        self.floor + Vec3::Z * if self.crouch { DUCKED_EYES } else { EYES }
    }
}

/// What a team wants to reach or to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalKind {
    Bomb,
    Hostages,
    Rescue,
    Safety,
}

/// A way from the spawn of the attackers to a goal.
#[derive(Debug, Clone)]
pub struct Route {
    pub cells: Vec<Cell>,
    /// Index in `cells` of the last place that nobody at the goal can see.
    pub gather: usize,
    pub secs: f32,
}

/// A place to wait for attackers.
#[derive(Debug, Clone, Copy)]
pub struct Post {
    pub cell: Cell,
    /// Where they come from.
    pub watch: Cell,
    pub route: u8,
    pub score: f32,
}

#[derive(Debug, Clone)]
pub struct Goal {
    pub kind: GoalKind,
    pub pos: Vec3,
    pub cell: Cell,
    /// The zone, for a bomb site.
    pub zone: Option<(Vec3, Vec3)>,
    pub routes: Vec<Route>,
    pub posts: Vec<Post>,
}

/// Who attacks on this map.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Attackers {
    #[default]
    Terrorists,
    Cts,
}

#[derive(Debug, Clone, Default)]
pub struct MapSense {
    pub places: Vec<Place>,
    /// The places on each area of the mesh.
    on_area: Vec<Vec<Cell>>,
    /// Bits: which place sees which.
    sight: Vec<u64>,
    row: usize,
    times: Vec<u16>,
    pub goals: Vec<Goal>,
    pub attackers: Attackers,
    /// Where the teams start, terrorists first.
    pub spawn: [Option<Cell>; 2],
    /// Where the teams meet when both run, the best first.
    pub meetings: Vec<Cell>,
}

#[derive(PartialEq)]
struct Open(f32, Cell);
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then(self.1.cmp(&other.1))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn flat(a: Vec3, b: Vec3) -> f32 {
    a.truncate().distance(b.truncate())
}

/// Makes a [`MapSense`] in pieces, so that no frame of a running game is late.
#[derive(Debug, Clone)]
pub struct Maker {
    map: MapSense,
    next: usize,
}

impl Maker {
    pub fn new(mesh: &NavMesh) -> Self {
        let mut size = 150.0;
        let mut map = lay_out(mesh, size);
        while map.places.len() > MOST && size < 2000.0 {
            size *= 1.25;
            map = lay_out(mesh, size);
        }
        if map.places.len() > MOST {
            forget_islands(&mut map, mesh);
        }
        link(&mut map, mesh);
        let n = map.places.len();
        map.row = n.div_ceil(64);
        map.sight = vec![0; map.row * n];
        Self { map, next: 0 }
    }

    /// Goes on for about `lines` lines of sight. Gives the map when it is ready, once.
    pub fn work(&mut self, world: &dyn NavWorld, lines: usize) -> Option<MapSense> {
        let map = &mut self.map;
        let n = map.places.len();
        let mut done = 0;
        while self.next < n && done < lines {
            let a = self.next;
            let from = map.places[a].eyes();
            for (k, far) in map.places[a].far.iter_mut().enumerate() {
                let (s, c) = (k as f32 * std::f32::consts::TAU / DIRS as f32).sin_cos();
                let end = from + Vec3::new(c, s, 0.0) * 4000.0;
                *far = (world.trace_line_ignore_obstacles(from, end).fraction * 4000.0) as u16;
            }
            map.sight[a * map.row + a / 64] |= 1 << (a % 64);
            for b in a + 1..n {
                let to = map.places[b].eyes();
                if from.distance_squared(to) > FAR * FAR {
                    continue;
                }
                done += 1;
                if world.trace_line_ignore_obstacles(from, to).fraction >= 1.0 {
                    map.sight[a * map.row + b / 64] |= 1 << (b % 64);
                    map.sight[b * map.row + a / 64] |= 1 << (a % 64);
                }
            }
            self.next += 1;
        }
        if self.next < n {
            return None;
        }
        self.map.leave_out_pits(world);
        self.map.know_the_ways();
        self.map.find_goals(world);
        Some(std::mem::take(&mut self.map))
    }
}

/// The places: large areas in tiles, small ones together with what is beside them.
fn lay_out(mesh: &NavMesh, size: f32) -> MapSense {
    let areas = mesh.areas();
    let mut order: Vec<usize> = (0..areas.len()).collect();
    let extent = |i: usize| areas[i].size_x() * areas[i].size_y();
    order.sort_by(|a, b| extent(*b).total_cmp(&extent(*a)).then(a.cmp(b)));
    // On a map of very many pieces there is no place of its own for each height.
    let (rough, step) = (size > 400.0, 34.0f32.max(size * 0.2));
    let mut places: Vec<Place> = Vec::new();
    let mut on_area: Vec<Vec<Cell>> = vec![Vec::new(); areas.len()];
    let covered = |i: usize| {
        let hides = |s: &cs_assets::nav::HidingSpot| s.flags.contains(HidingSpotFlags::IN_COVER);
        areas[i].hiding_spots.iter().any(hides)
    };
    let low = |i: usize| areas[i].attributes.contains(NavAttribute::CROUCH);
    let tiles = |i: usize, places: &mut Vec<Place>, on_area: &mut Vec<Vec<Cell>>| {
        let area = &areas[i];
        let count = |len: f32| (len / size).round().max(1.0) as usize;
        let (nx, ny) = (count(area.size_x()), count(area.size_y()));
        for k in 0..nx * ny {
            let x = area.nw_corner.x + area.size_x() * ((k % nx) as f32 + 0.5) / nx as f32;
            let y = area.nw_corner.y + area.size_y() * ((k / nx) as f32 + 0.5) / ny as f32;
            on_area[i].push(places.len().min(usize::from(Cell::MAX)) as Cell);
            places.push(Place {
                floor: Vec3::new(x, y, area.z_at(x, y)),
                cover: covered(i),
                crouch: low(i),
                far: [0; DIRS],
                links: Vec::new(),
                steep: Vec::new(),
            });
        }
    };
    // From the large ones outwards: whoever comes later has a neighbour with a place already.
    let wide = |i: &usize| areas[*i].size_x().max(areas[*i].size_y()) >= size * 0.7;
    let mut next: VecDeque<usize> = order.iter().copied().filter(wide).collect();
    for i in &next {
        tiles(*i, &mut places, &mut on_area);
    }
    for start in order {
        if on_area[start].is_empty() && next.is_empty() {
            tiles(start, &mut places, &mut on_area);
            next.push_back(start);
        }
        while let Some(from) = next.pop_front() {
            for i in NavDir::ALL
                .into_iter()
                .flat_map(|d| mesh.adjacent_indices(from, d))
                .copied()
            {
                if !on_area[i].is_empty() {
                    continue;
                }
                next.push_back(i);
                // The nearest place beside it, if it is near enough.
                let center = areas[i].center();
                let beside = NavDir::ALL
                    .into_iter()
                    .flat_map(|d| mesh.adjacent_indices(i, d))
                    .copied();
                let beside = beside
                    .chain([from])
                    .flat_map(|j| on_area[j].iter().copied());
                let near = beside
                    .filter(|c| {
                        let p = &places[usize::from(*c)];
                        (rough || p.crouch == low(i)) && (p.floor.z - center.z).abs() < step
                    })
                    .map(|c| (flat(places[usize::from(c)].floor, center), c))
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                match near.filter(|(d, _)| *d < size * 0.65) {
                    Some((_, c)) => {
                        places[usize::from(c)].cover |= covered(i);
                        on_area[i].push(c);
                    }
                    None => tiles(i, &mut places, &mut on_area),
                }
            }
        }
    }
    MapSense {
        places,
        on_area,
        sight: Vec::new(),
        row: 0,
        times: Vec::new(),
        goals: Vec::new(),
        attackers: Attackers::Terrorists,
        spawn: [None; 2],
        meetings: Vec::new(),
    }
}

/// Very many small pieces without a way between them: only the largest stay on the map.
fn forget_islands(map: &mut MapSense, mesh: &NavMesh) {
    let n = map.places.len();
    let mut group: Vec<usize> = (0..n).collect();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let mut size = vec![0.0f32; n];
    for (i, area) in mesh.areas().iter().enumerate() {
        let Some(first) = map.on_area[i].first().map(|c| usize::from(*c)) else {
            continue;
        };
        size[first] += area.size_x() * area.size_y();
        let beside = NavDir::ALL
            .into_iter()
            .flat_map(|d| mesh.adjacent_indices(i, d));
        let beside = beside
            .filter_map(|j| map.on_area[*j].first())
            .chain(&map.on_area[i]);
        for c in beside {
            let (a, b) = (root(&mut group, first), root(&mut group, usize::from(*c)));
            group[a.max(b)] = a.min(b);
        }
    }
    let of: Vec<usize> = (0..n).map(|i| root(&mut group, i)).collect();
    let (mut extent, mut count) = (vec![0.0f32; n], vec![0usize; n]);
    for (i, g) in of.iter().enumerate() {
        extent[*g] += size[i];
        count[*g] += 1;
    }
    let mut groups: Vec<usize> = (0..n).filter(|g| count[*g] > 0).collect();
    groups.sort_by(|a, b| extent[*b].total_cmp(&extent[*a]).then(a.cmp(b)));
    let (mut stays, mut room) = (vec![false; n], MOST);
    for g in groups {
        if count[g] <= room {
            room -= count[g];
            stays[g] = true;
        }
    }
    let mut new = vec![None; n];
    let old = std::mem::take(&mut map.places);
    for (i, p) in old.into_iter().enumerate().filter(|(i, _)| stays[of[*i]]) {
        new[i] = Some(map.places.len() as Cell);
        map.places.push(p);
    }
    for cells in &mut map.on_area {
        *cells = cells.iter().filter_map(|c| new[usize::from(*c)]).collect();
    }
}

fn link(map: &mut MapSense, mesh: &NavMesh) {
    let mut links: Vec<(Cell, Cell, f32, bool)> = Vec::new();
    let at = |c: Cell| map.places[usize::from(c)].floor;
    let nearest = |area: usize, to: Vec3| -> Option<Cell> {
        let all = map.on_area[area].iter().copied();
        all.min_by(|a, b| at(*a).distance(to).total_cmp(&at(*b).distance(to)))
    };
    for i in 0..mesh.areas().len() {
        let tiles = &map.on_area[i];
        let slow = |c: Cell| {
            if map.places[usize::from(c)].crouch {
                2.6
            } else {
                1.0
            }
        };
        for (n, a) in tiles.iter().enumerate() {
            for b in &tiles[n + 1..] {
                let secs = at(*a).distance(at(*b)) / RUN * slow(*b);
                links.push((*a, *b, secs, false));
                links.push((*b, *a, secs, false));
            }
        }
        for dir in NavDir::ALL {
            for &to in mesh.adjacent_indices(i, dir) {
                for &a in tiles {
                    let door = mesh.compute_closest_point_in_portal(i, to, dir, at(a));
                    let Some(b) = nearest(to, door).filter(|b| *b != a) else {
                        continue;
                    };
                    // From the place of the area that is nearest to the way through.
                    if nearest(i, door) != Some(a) {
                        continue;
                    }
                    let up = mesh.rise(i, to, door);
                    let jump = if up > STEP_HEIGHT { 0.4 } else { 0.0 };
                    let secs = (at(a).distance(door) + door.distance(at(b))) / RUN;
                    links.push((a, b, secs * slow(b) + jump, up.abs() > STEP_HEIGHT));
                }
            }
        }
        for &l in mesh.ladder_up_indices(i) {
            let ladder = &mesh.ladders()[l];
            let tops = [
                ladder.top_forward_area_id,
                ladder.top_left_area_id,
                ladder.top_right_area_id,
                ladder.top_behind_area_id,
            ];
            for top in tops.into_iter().flatten() {
                let to = mesh.area_index_by_id(top);
                if let (Some(a), Some(b)) = (
                    nearest(i, ladder.bottom),
                    to.and_then(|t| nearest(t, ladder.top)),
                ) {
                    links.push((a, b, 1.0 + ladder.length / 160.0, true));
                }
            }
        }
        for &l in mesh.ladder_down_indices(i) {
            let ladder = &mesh.ladders()[l];
            let to = ladder.bottom_area_id.and_then(|b| mesh.area_index_by_id(b));
            if let (Some(a), Some(b)) = (
                nearest(i, ladder.top),
                to.and_then(|t| nearest(t, ladder.bottom)),
            ) {
                links.push((a, b, 0.8 + ladder.length / 200.0, true));
            }
        }
    }
    for &(a, b, secs, steep) in links.iter().filter(|l| l.0 != l.1) {
        let Place {
            links: all,
            steep: hard,
            ..
        } = &mut map.places[usize::from(a)];
        match all.iter_mut().find(|(to, _)| *to == b) {
            Some(old) => {
                old.1 = old.1.min(secs);
                hard.retain(|c| steep || *c != b);
            }
            None => {
                all.push((b, secs));
                hard.extend(steep.then_some(b));
            }
        }
    }
}

impl MapSense {
    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// The place with this number. One of another map is nowhere: no way leads there, and nothing
    /// can be seen from it.
    pub fn place(&self, c: Cell) -> &Place {
        static NOWHERE: Place = Place {
            floor: Vec3::ZERO,
            cover: false,
            crouch: false,
            far: [0; DIRS],
            links: Vec::new(),
            steep: Vec::new(),
        };
        self.places.get(usize::from(c)).unwrap_or(&NOWHERE)
    }

    fn knows(&self, c: Cell) -> bool {
        usize::from(c) < self.places.len()
    }

    pub fn links(&self, c: Cell) -> &[(Cell, f32)] {
        &self.place(c).links
    }

    /// The place of an area that is nearest to `pos`.
    pub fn on_area(&self, area: usize, pos: Vec3) -> Option<Cell> {
        let all = self.on_area.get(area)?.iter().copied();
        let far = |c: &Cell| self.place(*c).floor.distance_squared(pos);
        all.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    pub fn at(&self, mesh: &NavMesh, pos: Vec3) -> Option<Cell> {
        self.on_area(mesh.get_nearest_nav_area(pos, false)?, pos)
    }

    /// Whether players at the two places see each other.
    pub fn sees(&self, a: Cell, b: Cell) -> bool {
        let b = usize::from(b);
        let bits = self.view(a).get(b / 64);
        bits.is_some_and(|bits| bits >> (b % 64) & 1 != 0)
    }

    /// The places that can be seen from `a`, as bits.
    pub fn view(&self, a: Cell) -> &[u64] {
        let from = usize::from(a) * self.row;
        self.sight.get(from..from + self.row).unwrap_or(&[])
    }

    /// How many places can be seen from `a`: an open place has many.
    pub fn exposed(&self, a: Cell) -> u32 {
        self.view(a).iter().map(|x| x.count_ones()).sum()
    }

    pub fn seen_from(&self, a: Cell) -> impl Iterator<Item = Cell> + '_ {
        self.view(a).iter().enumerate().flat_map(|(i, bits)| {
            let mut bits = *bits;
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let b = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    (i * 64 + b) as Cell
                })
            })
        })
    }

    /// Seconds a running player needs from `a` to `b`; infinite without a way.
    pub fn secs(&self, a: Cell, b: Cell) -> f32 {
        if !self.knows(a) || !self.knows(b) {
            return f32::INFINITY;
        }
        match self.times[usize::from(a) * self.places.len() + usize::from(b)] {
            NO_WAY => f32::INFINITY,
            t => f32::from(t) * TICK,
        }
    }

    /// Times from `start` to everywhere, where a step onto a place costs its time multiplied with
    /// `cost`; and from where each place is reached. `upright` is for who cannot jump or climb.
    fn spread(
        &self,
        start: Cell,
        upright: bool,
        cost: impl Fn(Cell) -> f32,
    ) -> (Vec<f32>, Vec<Cell>) {
        let n = self.places.len();
        let (mut secs, mut from) = (vec![f32::INFINITY; n], vec![Cell::MAX; n]);
        let mut open = BinaryHeap::from([Open(0.0, start)]);
        secs[usize::from(start)] = 0.0;
        while let Some(Open(t, c)) = open.pop() {
            if t > secs[usize::from(c)] {
                continue;
            }
            for (to, step) in self.links(c) {
                let hard = upright && self.place(c).steep.contains(to);
                let new = t + step * cost(*to) + if hard { 60.0 } else { 0.0 };
                if new < secs[usize::from(*to)] {
                    secs[usize::from(*to)] = new;
                    from[usize::from(*to)] = c;
                    open.push(Open(new, *to));
                }
            }
        }
        (secs, from)
    }

    /// Takes out the ways into small places that nothing leads out of, such as a shaft: who falls
    /// into one is out of the game. One with a goal of the map in it stays.
    fn leave_out_pits(&mut self, world: &dyn NavWorld) {
        const MOST: usize = 8;
        if self.places.len() < MOST * 10 {
            return;
        }
        let ends = |c: usize| {
            let mut all = vec![c as Cell];
            let mut i = 0;
            while i < all.len() && all.len() <= MOST {
                for (to, _) in self.links(all[i]) {
                    if !all.contains(to) {
                        all.push(*to);
                    }
                }
                i += 1;
            }
            all.len() <= MOST
        };
        let mut pit: Vec<bool> = (0..self.places.len()).map(ends).collect();
        for hint in world.zone_hints() {
            let near = |p: &Place| p.floor.distance(hint.origin) < 300.0;
            for (pit, _) in pit.iter_mut().zip(&self.places).filter(|(_, p)| near(p)) {
                *pit = false;
            }
        }
        for (place, _) in self.places.iter_mut().zip(&pit).filter(|(_, pit)| !**pit) {
            place.links.retain(|(to, _)| !pit[usize::from(*to)]);
        }
    }

    fn know_the_ways(&mut self) {
        let n = self.places.len();
        let mut times = Vec::with_capacity(n * n);
        for a in 0..n {
            let (secs, _) = self.spread(a as Cell, false, |_| 1.0);
            let short = |t: f32| {
                if t.is_finite() {
                    (t / TICK).min(65_000.0) as u16
                } else {
                    NO_WAY
                }
            };
            times.extend(secs.into_iter().map(short));
        }
        self.times = times;
    }

    /// The way from `a` to `b` on which each step onto a place costs its time multiplied with
    /// `cost`.
    pub fn way(&self, a: Cell, b: Cell, cost: impl Fn(Cell) -> f32) -> Option<Vec<Cell>> {
        self.way_for(a, b, false, cost)
    }

    /// The same; `upright` is for somebody who cannot jump, fall or climb.
    pub fn way_for(
        &self,
        a: Cell,
        b: Cell,
        upright: bool,
        cost: impl Fn(Cell) -> f32,
    ) -> Option<Vec<Cell>> {
        if !self.knows(a) || !self.knows(b) {
            return None;
        }
        let (secs, from) = self.spread(a, upright, cost);
        if !secs[usize::from(b)].is_finite() {
            return None;
        }
        let mut way = vec![b];
        let mut at = b;
        while at != a {
            at = from[usize::from(at)];
            way.push(at);
        }
        way.reverse();
        Some(way)
    }

    /// Different ways from `a` to `b`: each next one avoids the middle of those before it.
    pub fn ways(&self, a: Cell, b: Cell, most: usize) -> Vec<Vec<Cell>> {
        let mut used = vec![0u8; self.places.len()];
        let mut ways: Vec<Vec<Cell>> = Vec::new();
        let length = |way: &[Cell]| -> f32 { way.windows(2).map(|w| self.secs(w[0], w[1])).sum() };
        for _ in 0..most * 2 {
            let Some(way) = self.way(a, b, |c| 1.0 + 1.5 * f32::from(used[usize::from(c)])) else {
                break;
            };
            let ends = |c: Cell| self.secs(a, c) < 2.0 || self.secs(c, b) < 1.6;
            // What is beside the way belongs to it.
            for c in way.iter().copied().filter(|c| !ends(*c)) {
                used[usize::from(c)] = used[usize::from(c)].saturating_add(1);
                for (to, secs) in self.links(c) {
                    if *secs < 0.7 {
                        used[usize::from(*to)] = used[usize::from(*to)].max(1);
                    }
                }
            }
            let new = |old: &Vec<Cell>| {
                let same = way.iter().filter(|c| old.contains(c)).count();
                (same as f32) < 0.6 * way.len() as f32
            };
            let short = ways
                .first()
                .is_none_or(|w| length(&way) < length(w) * 1.9 + 3.0);
            if short && ways.iter().all(new) {
                ways.push(way);
                if ways.len() == most {
                    break;
                }
            }
        }
        ways
    }

    fn nearest_to(&self, pos: Vec3) -> Option<Cell> {
        self.nearest_of(pos, |_| true)
    }

    fn nearest_of(&self, pos: Vec3, good: impl Fn(Cell) -> bool) -> Option<Cell> {
        let far = |c: &Cell| {
            let d = self.place(*c).floor - pos;
            // A floor above or below is another place.
            d.truncate().length_squared() + d.z * d.z * 4.0
        };
        let all = (0..self.places.len() as Cell).filter(|c| good(*c));
        all.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The place of a goal: the nearest one to its middle that one gets to. The very nearest can be
    /// on top of a box that stands there.
    fn goal_cell(&self, kind: GoalKind, pos: Vec3) -> Option<Cell> {
        let who = self.spawn[usize::from(kind != GoalKind::Bomb)];
        let near = |c: Cell| {
            let d = self.place(c).floor - pos;
            d.truncate().length() < 250.0 && d.z.abs() < 90.0
        };
        let good = |c: Cell| near(c) && who.is_some_and(|s| self.secs(s, c).is_finite());
        self.nearest_of(pos, good).or_else(|| self.nearest_to(pos))
    }

    fn find_goals(&mut self, world: &dyn NavWorld) {
        let hints = world.zone_hints();
        let of = |kind| hints.iter().filter(move |h| h.kind == kind);
        let middle = |kind| {
            let all: Vec<Vec3> = of(kind).map(|h| h.origin).collect();
            let sum: Vec3 = all.iter().sum();
            let middle = sum / all.len().max(1) as f32;
            all.into_iter()
                .min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle)))
        };
        let spawn = |kind| middle(kind).and_then(|p| self.nearest_to(p));
        self.spawn = [spawn(NavZoneKind::TSpawn), spawn(NavZoneKind::CtSpawn)];
        let mut goals: Vec<Goal> = Vec::new();
        for (kind, goal) in [
            (NavZoneKind::BombSite, GoalKind::Bomb),
            (NavZoneKind::Hostage, GoalKind::Hostages),
            (NavZoneKind::HostageRescue, GoalKind::Rescue),
            (NavZoneKind::VipRescue, GoalKind::Safety),
        ] {
            for hint in of(kind) {
                let zone = hint.mins.zip(hint.maxs);
                let near = |g: &&mut Goal| g.kind == goal && g.pos.distance(hint.origin) < 480.0;
                match goals.iter_mut().find(near) {
                    // Two boxes of one site.
                    Some(old) => {
                        if let (Some(a), Some(b)) = (&mut old.zone, zone) {
                            *a = (a.0.min(b.0), a.1.max(b.1));
                        }
                    }
                    None => goals.extend(self.goal_cell(goal, hint.origin).map(|cell| Goal {
                        kind: goal,
                        pos: hint.origin,
                        cell,
                        zone,
                        routes: Vec::new(),
                        posts: Vec::new(),
                    })),
                }
            }
        }
        // Without a zone for them the hostages go home.
        let rescues = goals.iter().any(|g| g.kind == GoalKind::Rescue);
        let hostages = goals.iter().any(|g| g.kind == GoalKind::Hostages);
        if hostages
            && !rescues
            && let Some(cell) = self.spawn[1]
        {
            goals.push(Goal {
                kind: GoalKind::Rescue,
                pos: self.place(cell).floor,
                cell,
                zone: None,
                routes: Vec::new(),
                posts: Vec::new(),
            });
        }
        self.attackers = match goals.iter().any(|g| g.kind == GoalKind::Bomb) {
            true => Attackers::Terrorists,
            false if goals.is_empty() => Attackers::Terrorists,
            false => Attackers::Cts,
        };
        let (from, home) = match self.attackers {
            Attackers::Terrorists => (self.spawn[0], self.spawn[1]),
            Attackers::Cts => (self.spawn[1], self.spawn[0]),
        };
        for goal in &mut goals {
            let Some(from) = from else { break };
            goal.routes = self.routes(from, goal.cell);
            goal.posts = self.posts(goal, home);
            let posts = std::mem::take(&mut goal.posts);
            for route in &mut goal.routes {
                route.gather = self.out_of_sight(route, &posts);
            }
            goal.posts = posts;
        }
        self.goals = goals;
        self.meetings = self.find_meetings();
    }

    /// Ways from `from` to `to`, with the place where a group gathers before it goes in.
    pub fn routes(&self, from: Cell, to: Cell) -> Vec<Route> {
        let ways = self.ways(from, to, 4);
        ways.into_iter()
            .map(|cells| {
                let near = |c: &Cell| self.secs(*c, to) < 1.2;
                let inside: Vec<Cell> = cells.iter().copied().filter(near).collect();
                let hidden = |c: &Cell| inside.iter().all(|i| !self.sees(*c, *i));
                let room = |c: &Cell| hidden(c) && !self.place(*c).tight();
                let gather = cells.iter().rposition(room);
                let gather = gather.or_else(|| cells.iter().rposition(hidden));
                let gather = gather.unwrap_or(0);
                let secs = cells.windows(2).map(|w| self.secs(w[0], w[1])).sum();
                Route {
                    cells,
                    gather,
                    secs,
                }
            })
            .collect()
    }

    /// The place to gather on `route` that fewest of the `posts` look at: whoever goes past them
    /// alone, to wait behind them, does not get there. Not far back, though.
    fn out_of_sight(&self, route: &Route, posts: &[Post]) -> usize {
        let mut best = (f32::MAX, route.gather);
        let mut back = 0.0;
        for i in (0..=route.gather).rev() {
            let c = route.cells[i];
            if i < route.gather {
                back += self.secs(c, route.cells[i + 1]);
            }
            if back > 10.0 {
                break;
            }
            if self.place(c).tight() && i != route.gather {
                continue;
            }
            let seen = posts.iter().filter(|p| self.sees(p.cell, c)).count();
            let score = seen as f32 + back * 0.15;
            if score < best.0 {
                best = (score, i);
            }
        }
        best.1
    }

    /// Where to wait for those who come on the routes of `goal`, seen from people who start at
    /// `home`: not on the way itself, near cover, with one long look and few others.
    fn posts(&self, goal: &Goal, home: Option<Cell>) -> Vec<Post> {
        let mut posts: Vec<Post> = Vec::new();
        let n = self.places.len() as f32;
        for (r, route) in goal.routes.iter().enumerate() {
            let from = route.cells[0];
            let mut best: Vec<Post> = Vec::new();
            for c in 0..self.places.len() as u16 {
                let near = self.secs(c, goal.cell);
                if near > 4.5 || self.place(c).crouch || self.place(c).tight() {
                    continue;
                }
                // In time, before the first of them can be there.
                if home.is_some_and(|h| self.secs(h, c) > self.secs(from, c) + 1.0) {
                    continue;
                }
                let on_way = route.cells.contains(&c);
                // The first place of the way that is seen from here.
                let first = route.cells.iter().find(|w| {
                    let d = flat(self.place(**w).floor, self.place(c).floor);
                    self.sees(c, **w) && (260.0..2600.0).contains(&d)
                });
                let Some(&watch) = first else { continue };
                let d = flat(self.place(watch).floor, self.place(c).floor);
                let mut score = 1.0 - (d - 850.0).abs() / 2200.0;
                score -= 1.6 * self.exposed(c) as f32 / n;
                score += if self.place(c).cover { 0.35 } else { 0.0 };
                score -= if on_way { 0.35 } else { 0.0 };
                score -= (near - 1.6).max(0.0) * 0.12;
                best.push(Post {
                    cell: c,
                    watch,
                    route: r as u8,
                    score,
                });
            }
            best.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.cell.cmp(&b.cell)));
            for post in best {
                let mine = || posts.iter().filter(|p| usize::from(p.route) == r);
                if mine().count() >= 5 {
                    break;
                }
                if mine().all(|p| self.secs(p.cell, post.cell) > 0.8) {
                    posts.push(post);
                }
            }
        }
        posts.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.cell.cmp(&b.cell)));
        posts
    }

    fn find_meetings(&self) -> Vec<Cell> {
        let [Some(t), Some(ct)] = self.spawn else {
            return Vec::new();
        };
        let mut found: Vec<(f32, Cell)> = Vec::new();
        for c in 0..self.places.len() as u16 {
            let (a, b) = (self.secs(t, c), self.secs(ct, c));
            if !(a.is_finite() && b.is_finite()) || (a - b).abs() > 2.5 {
                continue;
            }
            // Early, and with room to look around.
            let room = self.exposed(c).min(60) as f32 / 60.0;
            let score = (a + b) * 0.5 + (a - b).abs() - 5.0 * room;
            found.push((score, c));
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut meetings: Vec<Cell> = Vec::new();
        for (_, c) in found {
            if meetings.iter().all(|m| self.secs(*m, c) > 3.0) {
                meetings.push(c);
                if meetings.len() == 6 {
                    break;
                }
            }
        }
        meetings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_assets::nav::{NAV_VERSION, NavArea, NavFile};
    use cs_pm::collision::{CONTENTS_EMPTY, Hull, TraceResult};

    use crate::nav_gen::NavZoneHint;

    /// A floor of small squares, `wide` times `long`, each beside the next.
    fn floor(areas: &mut Vec<NavArea>, at: Vec3, wide: u32, long: u32) {
        let first = areas.len() as u32 + 1;
        for k in 0..wide * long {
            let (x, y) = (k % wide, k / wide);
            let corner = at + Vec3::new(x as f32, y as f32, 0.0) * 25.0;
            let mut area = NavArea {
                id: first + k,
                attributes: if k % 3 == 0 {
                    NavAttribute::CROUCH
                } else {
                    NavAttribute::NONE
                },
                nw_corner: corner,
                se_corner: corner + Vec3::new(25.0, 25.0, 0.0),
                ne_z: corner.z,
                sw_z: corner.z,
                connections: Default::default(),
                hiding_spots: Vec::new(),
                approach_spots: Vec::new(),
                encounters: Vec::new(),
                place_id: 0,
                ladders_up: Vec::new(),
                ladders_down: Vec::new(),
            };
            let mut beside = |dir: NavDir, there: bool, id: u32| {
                area.connections[dir.as_index()] = if there { vec![id] } else { Vec::new() };
            };
            beside(NavDir::West, x > 0, (first + k).wrapping_sub(1));
            beside(NavDir::East, x + 1 < wide, first + k + 1);
            beside(NavDir::North, y > 0, (first + k).wrapping_sub(wide));
            beside(NavDir::South, y + 1 < long, first + k + wide);
            areas.push(area);
        }
    }

    fn mesh(areas: Vec<NavArea>) -> NavMesh {
        NavMesh::from_nav_file(NavFile {
            version: NAV_VERSION,
            bsp_size: 1,
            places: Vec::new(),
            areas,
            ladders: Vec::new(),
        })
    }

    /// Thousands of tiny areas, or of steps in the air without a way between them: it ends, and
    /// the large piece stays on the map.
    #[test]
    fn a_map_of_very_many_pieces_gets_few_places() {
        let mut areas = Vec::new();
        floor(&mut areas, Vec3::ZERO, 90, 60);
        let one = Maker::new(&mesh(areas.clone())).map;
        assert!(
            (40..=MOST).contains(&one.places.len()),
            "{} places",
            one.places.len()
        );
        assert!(one.on_area.iter().all(|c| !c.is_empty()));
        for k in 0..3000 {
            floor(
                &mut areas,
                Vec3::new(
                    (k % 50) as f32 * 300.0,
                    4000.0 + (k / 50) as f32 * 300.0,
                    90.0,
                ),
                2,
                1,
            );
        }
        let mesh = mesh(areas);
        let many = Maker::new(&mesh).map;
        assert!(many.places.len() <= MOST, "{} places", many.places.len());
        assert!(
            many.on_area[..5400].iter().all(|c| !c.is_empty()),
            "the large piece is on it"
        );
        assert!(many.on_area.iter().any(|c| c.is_empty()));
    }

    /// Nothing to see, and these goals.
    struct Bare(Vec<(NavZoneKind, Vec3)>);

    impl NavWorld for Bare {
        fn trace_hull(&self, _: Vec3, end: Vec3, _: Hull) -> TraceResult {
            TraceResult::clear(end)
        }
        fn point_contents(&self, _: Vec3, _: Hull) -> i32 {
            CONTENTS_EMPTY
        }
        fn seed_points(&self) -> Vec<Vec3> {
            Vec::new()
        }
        fn zone_hints(&self) -> Vec<NavZoneHint> {
            let hint = |&(kind, origin)| NavZoneHint {
                kind,
                origin,
                mins: None,
                maxs: None,
                label: None,
            };
            self.0.iter().map(hint).collect()
        }
    }

    fn picture(areas: Vec<NavArea>, goals: &[(NavZoneKind, Vec3)]) -> MapSense {
        let mut maker = Maker::new(&mesh(areas));
        let world = Bare(goals.to_vec());
        std::iter::repeat_with(|| maker.work(&world, 100_000))
            .find_map(|m| m)
            .unwrap()
    }

    const START: (NavZoneKind, Vec3) = (NavZoneKind::TSpawn, Vec3::new(60.0, 60.0, 0.0));

    /// The bomb place of de_piranesi has a box in its middle that nobody can climb.
    #[test]
    fn a_goal_is_where_one_gets_to() {
        let mut areas = Vec::new();
        floor(&mut areas, Vec3::ZERO, 60, 30);
        floor(&mut areas, Vec3::new(1000.0, 300.0, 70.0), 4, 4);
        let site = Vec3::new(1050.0, 350.0, 80.0);
        let map = picture(areas, &[START, (NavZoneKind::BombSite, site)]);
        let goal = &map.goals[0];
        assert_eq!(map.place(goal.cell).floor.z, 0.0);
        assert!(!goal.routes.is_empty());
    }

    /// Down into a shaft and never out again: no way leads there, unless a goal is in it.
    #[test]
    fn a_shaft_without_a_way_out_is_left_out() {
        let shaft = Vec3::new(2250.0, 100.0, -150.0);
        let areas = || {
            let mut areas = Vec::new();
            floor(&mut areas, Vec3::ZERO, 90, 60);
            floor(&mut areas, shaft, 2, 2);
            let below = areas.len() as u32 - 3;
            areas[4 * 90 + 89].connections[NavDir::East.as_index()] = vec![below];
            areas
        };
        let secs = |map: &MapSense| {
            let at = |p: Vec3| map.nearest_to(p).unwrap();
            map.secs(at(START.1), at(shaft + Vec3::new(25.0, 25.0, 0.0)))
        };
        let far = (NavZoneKind::BombSite, Vec3::new(100.0, 1200.0, 0.0));
        assert!(secs(&picture(areas(), &[START, far])).is_infinite());
        let there = (NavZoneKind::BombSite, shaft);
        assert!(secs(&picture(areas(), &[START, there])).is_finite());
    }
}
