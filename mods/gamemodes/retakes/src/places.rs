//! The places of a retake round, found in the map itself: the bomb sites from the map's bomb
//! targets, and in each site's surroundings the spots the host says can be walked to.

use std::collections::BTreeMap;

use cs_mod_sdk::{HostBridge, StandSpot, WalkSpot};

/// Places kept per team; a full server needs 14 and 18.
const T_PLACES: usize = 24;
const CT_PLACES: usize = 20;
/// Terrorists wanted within reach of the site before the search widens.
const T_WANTED: usize = 14;
const CT_WANTED: usize = 18;
/// How far on foot from the site a terrorist starts, widening.
const T_REACH: [f32; 4] = [300.0, 500.0, 800.0, WALK_LIMIT];
/// How far on foot from the site a counter-terrorist starts: as wanted, then as a last choice.
const CT_REACH: (f32, f32) = (600.0, 1800.0);
const CT_REACH_WIDE: (f32, f32) = (400.0, WALK_LIMIT);
const CT_IDEAL: f32 = 1000.0;
const WALK_LIMIT: f32 = 2200.0;
/// Sight tests of one plan: on an open map every spot is in sight, and a plan has to fit in one
/// call's fuel.
const SIGHT_TESTS: u32 = 600;
/// Horizontal distance two players keep, unless they stand on different floors.
const APART: f32 = 48.0;
const FLOOR_APART: f32 = 72.0;
/// Bomb target brushes closer than this are one site.
const SITE_GAP: f32 = 128.0;
const EYE: f32 = 17.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub origin: [f32; 3],
    pub yaw: f32,
}

#[derive(Debug, Clone, Default)]
pub struct SitePlan {
    pub bomb: Option<[f32; 3]>,
    pub t: Vec<Place>,
    pub ct: Vec<Place>,
}

/// A bomb site: the box around its bomb targets and the largest of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Site {
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    main: ([f32; 3], [f32; 3]),
}

impl Site {
    fn new(mins: [f32; 3], maxs: [f32; 3]) -> Self {
        Self {
            mins,
            maxs,
            main: (mins, maxs),
        }
    }

    fn around(p: [f32; 3], half: f32) -> Self {
        Self::new(
            [p[0] - half, p[1] - half, p[2] - 36.0],
            [p[0] + half, p[1] + half, p[2] + 36.0],
        )
    }

    fn middle(&self) -> [f32; 3] {
        let (a, b) = self.main;
        [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, a[2] + 36.0]
    }

    fn touches(&self, other: &Self) -> bool {
        (0..3).all(|i| {
            self.mins[i] - SITE_GAP <= other.maxs[i] && other.mins[i] - SITE_GAP <= self.maxs[i]
        })
    }

    fn join(&mut self, other: &Self) {
        let volume = |(a, b): ([f32; 3], [f32; 3])| (b[0] - a[0]) * (b[1] - a[1]) * (b[2] - a[2]);
        if volume(other.main) > volume(self.main) {
            self.main = other.main;
        }
        for i in 0..3 {
            self.mins[i] = self.mins[i].min(other.mins[i]);
            self.maxs[i] = self.maxs[i].max(other.maxs[i]);
        }
    }
}

/// What a plan needs of the map's entities. Reading them costs much fuel on a big map, so it
/// is done in a call of its own, when the map starts.
#[derive(Debug, Clone, Default)]
pub struct MapFacts {
    pub sites: Vec<Site>,
    t_spawns: Vec<[f32; 3]>,
    ct_spawns: Vec<[f32; 3]>,
}

impl MapFacts {
    pub fn is_empty(&self) -> bool {
        self.sites.is_empty() && self.t_spawns.is_empty() && self.ct_spawns.is_empty()
    }
}

pub fn read_map(host: &impl HostBridge, map_name: &str) -> MapFacts {
    let list = entities(host);
    MapFacts {
        sites: find_sites(host, &list, map_name),
        t_spawns: origins(host, &list, "info_player_deathmatch"),
        ct_spawns: origins(host, &list, "info_player_start"),
    }
}

fn entities(host: &impl HostBridge) -> Vec<(u16, String)> {
    let last = (host.ent_count().max(0) as u32 + 256).min(4096) as u16;
    (1..=last)
        .filter_map(|i| host.ent_classname(i).map(|c| (i, c)))
        .collect()
}

fn origins(host: &impl HostBridge, list: &[(u16, String)], classname: &str) -> Vec<[f32; 3]> {
    list.iter()
        .filter(|(_, c)| c == classname)
        .filter_map(|(i, _)| host.ent_get_origin(*i))
        .collect()
}

/// The map's bomb sites, `A` first: in the order of the map's entities, except on `de_dust2`,
/// whose first bomb target is the one the map calls B.
fn find_sites(host: &impl HostBridge, list: &[(u16, String)], map_name: &str) -> Vec<Site> {
    let brushes: Vec<Site> = list
        .iter()
        .filter(|(_, c)| c == "func_bomb_target")
        .filter_map(|(i, _)| host.ent_get_bounds(*i))
        .map(|(mins, maxs)| Site::new(mins, maxs))
        .collect();
    let found = if brushes.is_empty() {
        origins(host, list, "info_bomb_target")
            .into_iter()
            .map(|p| Site::around(p, 96.0))
            .collect()
    } else {
        brushes
    };
    let mut sites: Vec<Site> = Vec::new();
    for mut next in found {
        let mut at = sites.len();
        while let Some(i) = sites.iter().position(|s| s.touches(&next)) {
            let mut joined = sites.remove(i);
            joined.join(&next);
            next = joined;
            at = at.min(i);
        }
        sites.insert(at.min(sites.len()), next);
    }
    if map_name.eq_ignore_ascii_case("de_dust2") && sites.len() > 1 {
        sites.sort_by(|a, b| b.middle()[0].total_cmp(&a.middle()[0]));
    }
    sites
}

/// Whether two players at `a` and `b` are clear of each other.
pub fn apart(a: [f32; 3], b: [f32; 3], distance: f32) -> bool {
    (a[0] - b[0]).abs() >= distance
        || (a[1] - b[1]).abs() >= distance
        || flat(a, b) >= distance
        || (a[2] - b[2]).abs() >= FLOOR_APART
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    // `hypot` is a library routine; a plan measures tens of thousands of distances.
    (x * x + y * y).sqrt()
}

fn eye(p: [f32; 3]) -> [f32; 3] {
    [p[0], p[1], p[2] + EYE]
}

fn sees(host: &impl HostBridge, from: [f32; 3], to: [f32; 3]) -> bool {
    host.trace_line(eye(from), eye(to)) >= 1.0
}

fn yaw_to(from: [f32; 3], to: [f32; 3]) -> f32 {
    (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees()
}

/// The direction with the most room, leaning towards `wanted`.
fn open_yaw(host: &impl HostBridge, from: [f32; 3], wanted: f32) -> f32 {
    let start = eye(from);
    let mut best = (f32::MIN, wanted);
    for i in 0..16 {
        let yaw = wanted + i as f32 * 22.5;
        let (sin, cos) = yaw.to_radians().sin_cos();
        let end = [start[0] + cos * 256.0, start[1] + sin * 256.0, start[2]];
        let room = host.trace_line(start, end).clamp(0.0, 1.0) * 256.0;
        let score = room.min(192.0) + 64.0 * (yaw - wanted).to_radians().cos();
        if score > best.0 {
            best = (score, yaw);
        }
    }
    best.1
}

/// Takes up to `most` spots as far from each other and from the bomb as they go.
fn spread(spots: &[WalkSpot], of: &[usize], bomb: [f32; 3], chosen: &mut Vec<usize>, most: usize) {
    let gap = |a: [f32; 3], b: [f32; 3]| {
        if (a[2] - b[2]).abs() >= FLOOR_APART {
            f32::MAX
        } else {
            flat(a, b)
        }
    };
    let mut room: Vec<f32> = of
        .iter()
        .map(|&i| {
            chosen.iter().fold(gap(spots[i].origin, bomb), |r, &c| {
                r.min(gap(spots[i].origin, spots[c].origin))
            })
        })
        .collect();
    while chosen.len() < most {
        let Some(k) = (0..of.len()).max_by(|&a, &b| room[a].total_cmp(&room[b])) else {
            return;
        };
        if room[k] < APART {
            return;
        }
        chosen.push(of[k]);
        for (j, r) in room.iter_mut().enumerate() {
            *r = r.min(gap(spots[of[j]].origin, spots[of[k]].origin));
        }
    }
}

/// The spot in the site nearest its middle, one with floor around it if there is one.
fn bomb_spot(spots: &[WalkSpot], site: &Site) -> Option<[f32; 3]> {
    let near: Vec<[f32; 3]> = spots
        .iter()
        .filter(|s| s.distance <= 64.0)
        .map(|s| s.origin)
        .collect();
    let open = |p: [f32; 3]| {
        near.iter()
            .filter(|q| {
                (q[0] - p[0]).abs() <= 40.0
                    && (q[1] - p[1]).abs() <= 40.0
                    && (q[2] - p[2]).abs() < 20.0
            })
            .count()
    };
    let middle = site.middle();
    let mut inside: Vec<(f32, [f32; 3])> = spots
        .iter()
        .filter(|s| s.distance == 0.0)
        .map(|s| {
            let off = flat(s.origin, middle) + (s.origin[2] - middle[2]).abs();
            (off, s.origin)
        })
        .collect();
    inside.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    // Only the few nearest the middle are looked around.
    inside
        .into_iter()
        .take(16)
        .map(|(off, p)| (off - 24.0 * open(p) as f32, p))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p)| p)
}

/// Every other spot of the lattice each way: choice enough where there are many spots, and a
/// plan has to fit in one call's fuel.
fn every_other(s: &WalkSpot) -> bool {
    let odd = (s.origin[0] / 32.0).floor() as i32 | (s.origin[1] / 32.0).floor() as i32;
    odd & 1 == 0
}

/// The spot on the way from `at` to the site that is `distance` from it on foot.
fn back_to(spots: &[WalkSpot], mut at: usize, distance: f32) -> usize {
    while spots[at].distance > distance {
        match usize::try_from(spots[at].parent) {
            Ok(p) if p < at => at = p,
            _ => break,
        }
    }
    at
}

/// Where a counter-terrorist looks: as far along the way to the site as it can see.
fn ct_yaw(host: &impl HostBridge, spots: &[WalkSpot], at: usize, bomb: [f32; 3]) -> f32 {
    let from = spots[at].origin;
    let mut look = None;
    let mut next = at;
    while let Ok(p) = usize::try_from(spots[next].parent) {
        if p >= next || spots[at].distance - spots[p].distance > 500.0 {
            break;
        }
        next = p;
        if flat(from, spots[p].origin) >= 64.0 && sees(host, from, spots[p].origin) {
            look = Some(spots[p].origin);
        }
    }
    match look {
        Some(to) => yaw_to(from, to),
        None => open_yaw(host, from, yaw_to(from, bomb)),
    }
}

/// Where a terrorist looks: at the nearest way in that it can see, else away from the site.
fn t_yaw(host: &impl HostBridge, from: [f32; 3], ways_in: &[[f32; 3]], bomb: [f32; 3]) -> f32 {
    ways_in
        .iter()
        .filter(|&&p| flat(from, p) >= 128.0 && sees(host, from, p))
        .min_by(|&&a, &&b| flat(from, a).total_cmp(&flat(from, b)))
        .map_or_else(
            || open_yaw(host, from, yaw_to(bomb, from)),
            |&p| yaw_to(from, p),
        )
}

/// A place from a map spawn point, if a player fits there; unchecked without collision data.
fn checked(host: &impl HostBridge, p: [f32; 3]) -> Option<[f32; 3]> {
    match host.stand_spot(p, 512.0) {
        StandSpot::At(at) => Some(at),
        StandSpot::Unknown => Some(p),
        StandSpot::Blocked => None,
    }
}

/// Fills `places` up to `wanted` from the map's own spawn points, the last resort.
fn add_spawns(
    host: &impl HostBridge,
    places: &mut Vec<Place>,
    other: &[Place],
    spawns: &[[f32; 3]],
    wanted: usize,
    yaw: impl Fn([f32; 3]) -> f32,
) {
    for &spawn in spawns {
        if places.len() >= wanted {
            break;
        }
        if let Some(origin) = checked(host, spawn)
            && places
                .iter()
                .chain(other)
                .all(|p| apart(p.origin, origin, APART))
        {
            places.push(Place {
                origin,
                yaw: yaw(origin),
            });
        }
    }
}

/// The places of one site; `b` picks what stands in for a site on a map without bomb targets.
pub fn plan_site(host: &impl HostBridge, map: &MapFacts, b: bool) -> SitePlan {
    let site = map.sites.get(usize::from(b)).or(map.sites.first()).copied();
    let mut t_spawns = map.t_spawns.clone();
    let ct_spawns = &map.ct_spawns;
    let stand_in = if b { ct_spawns } else { &t_spawns };
    let Some(site) = site.or_else(|| {
        stand_in
            .first()
            .or(t_spawns.first())
            .or(ct_spawns.first())
            .map(|&p| Site::around(p, 64.0))
    }) else {
        return SitePlan::default();
    };

    let spots = host.walk_area(site.mins, site.maxs, WALK_LIMIT);
    let mut plan = SitePlan {
        bomb: bomb_spot(&spots, &site),
        ..SitePlan::default()
    };
    if let Some(bomb) = plan.bomb {
        let mut t: Vec<usize> = Vec::new();
        for reach in T_REACH {
            let mut near: Vec<usize> = (0..spots.len())
                .filter(|&i| spots[i].distance <= reach)
                .collect();
            if near.len() > 150 {
                near.retain(|&i| every_other(&spots[i]));
            }
            spread(&spots, &near, bomb, &mut t, T_PLACES);
            if t.len() >= T_WANTED {
                break;
            }
        }

        // Counter-terrorists: out of sight of the site first, on the side of their spawns.
        let n = ct_spawns.len().max(1) as f32;
        let home = ct_spawns.iter().fold([0.0; 3], |a, p| {
            [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n]
        });
        let cost = |s: &WalkSpot| {
            let to_home = if ct_spawns.is_empty() {
                0.0
            } else {
                flat(s.origin, home)
            };
            (s.distance - CT_IDEAL).abs() + 0.5 * to_home
        };
        let mut ct: Vec<usize> = Vec::new();
        let mut hidden: BTreeMap<usize, bool> = BTreeMap::new();
        let mut tests_left = SIGHT_TESTS;
        let order = |thinned: bool| {
            let mut by_cost: Vec<(f32, usize)> = (0..spots.len())
                .filter(|&i| {
                    (CT_REACH_WIDE.0..=CT_REACH_WIDE.1).contains(&spots[i].distance)
                        && (!thinned || every_other(&spots[i]))
                })
                .map(|i| (cost(&spots[i]), i))
                .collect();
            by_cost.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            by_cost
        };
        let few = order(true);
        let mut all = None;
        // All the spots only where the thinned ones are not enough.
        for (thinned, reach, unseen, most) in [
            (true, CT_REACH, true, CT_PLACES),
            (false, CT_REACH, true, CT_WANTED),
            (true, CT_REACH, false, CT_WANTED),
            (false, CT_REACH, false, CT_WANTED),
            (false, CT_REACH_WIDE, true, CT_WANTED),
            (false, CT_REACH_WIDE, false, CT_WANTED),
        ] {
            if ct.len() >= most || (unseen && tests_left == 0) {
                continue;
            }
            let by_cost = if thinned {
                &few
            } else {
                &*all.get_or_insert_with(|| order(false))
            };
            for &(_, i) in by_cost {
                if ct.len() >= most {
                    break;
                }
                let s = spots[i];
                if s.distance < reach.0
                    || s.distance > reach.1
                    || !ct
                        .iter()
                        .chain(&t)
                        .all(|&c| apart(spots[c].origin, s.origin, APART))
                {
                    continue;
                }
                if unseen {
                    let out_of_sight = match hidden.get(&i) {
                        Some(&known) => known,
                        None if tests_left == 0 => break,
                        None => {
                            tests_left -= 1;
                            let unseen = !sees(host, bomb, s.origin);
                            hidden.insert(i, unseen);
                            unseen
                        }
                    };
                    if !out_of_sight {
                        continue;
                    }
                }
                ct.push(i);
            }
        }

        let ways_in: Vec<[f32; 3]> = ct
            .iter()
            .map(|&i| spots[back_to(&spots, i, 400.0)].origin)
            .collect();
        plan.t = t
            .iter()
            .map(|&i| Place {
                origin: spots[i].origin,
                yaw: t_yaw(host, spots[i].origin, &ways_in, bomb),
            })
            .collect();
        plan.ct = ct
            .iter()
            .map(|&i| Place {
                origin: spots[i].origin,
                yaw: ct_yaw(host, &spots, i, bomb),
            })
            .collect();
    }

    let middle = plan.bomb.unwrap_or_else(|| site.middle());
    t_spawns.sort_by(|&a, &b| flat(a, middle).total_cmp(&flat(b, middle)));
    // Each side takes its own spawn points first; one still short then takes what is left of
    // the other's.
    for (for_t, for_ct) in [(&t_spawns, ct_spawns), (ct_spawns, &t_spawns)] {
        let (ct, t) = (plan.ct.clone(), &mut plan.t);
        add_spawns(host, t, &ct, for_t, T_WANTED, |p| yaw_to(middle, p));
        let t = plan.t.clone();
        add_spawns(host, &mut plan.ct, &t, for_ct, CT_WANTED, |p| {
            yaw_to(p, middle)
        });
    }
    if plan.bomb.is_none() {
        plan.bomb = checked(host, site.middle()).or_else(|| plan.t.first().map(|p| p.origin));
    }
    plan
}
