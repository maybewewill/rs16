//! Where the sun stands. The entity list says so, but some maps were compiled with another sun than
//! the list names now: their light on the walls knows better.

use std::collections::HashSet;

use cs_assets::bsp::BspMap;
use glam::Vec3;

use super::accel::{Probe, luxels};

/// Places under the open sky that are asked, how many of them for a first look around, and the
/// fewest that can say something.
const PLACES: usize = 1000;
const FIRST: usize = 300;
const FEWEST: usize = 200;
/// The named sun stays if the light follows it this well. Where the entity list is right it is 0.5
/// to 0.98, and in the one original map where it is wrong it is below 0.
const FITS: f32 = 0.4;
/// Another one has to do as well, and be better than the named one by so much: with light that
/// follows no sun at all the best of all directions reaches 0.3 by chance.
const BETTER: f32 = 0.4;

const SOLID: i32 = -2;
const SKY: i32 = -6;
const FAR: f32 = 8192.0;

/// Whether the way from `a` to `b` through the world ends in the sky and not at a wall.
pub(super) fn sees_sky(map: &BspMap, a: Vec3, b: Vec3) -> bool {
    let Some(root) = map.models.first().map(|m| m.head_nodes[0]) else {
        return false;
    };
    let mut open = vec![(root, a, b)];
    // A broken map may lead back to itself.
    let mut left = 4 * (map.nodes.len() + map.leafs.len());
    while let Some((mut node, from, mut to)) = open.pop() {
        while node >= 0 {
            if left == 0 {
                return false;
            }
            left -= 1;
            let Some(n) = map.nodes.get(node as usize) else {
                return false;
            };
            let Some(plane) = map.planes.get(n.plane as usize) else {
                return false;
            };
            let [u, v] = [from, to].map(|p| plane.normal.dot(p) - plane.dist);
            let [front, back] = n.children.map(i32::from);
            node = match (u >= 0.0, v >= 0.0) {
                (true, true) => front,
                (false, false) => back,
                (first, _) => {
                    let mid = from.lerp(to, u / (u - v));
                    let (near, far) = if first { (front, back) } else { (back, front) };
                    open.push((far, mid, to));
                    to = mid;
                    near
                }
            };
        }
        let leaf = usize::try_from(-1 - i64::from(node)).unwrap_or(0);
        match map.leafs.get(leaf).map(|l| l.contents) {
            Some(SOLID) | None => return false,
            Some(SKY) => return true,
            Some(_) => {}
        }
    }
    false
}

/// How much of the way from `a` to `b` a brush model leaves free, from 0 to 1.
pub fn free_part(map: &BspMap, model: usize, a: Vec3, b: Vec3) -> f32 {
    let Some(root) = map.models.get(model).map(|m| m.head_nodes[0]) else {
        return 1.0;
    };
    let mut open = vec![(root, 0.0f32, 1.0f32)];
    let mut left = 4 * (map.nodes.len() + map.leafs.len());
    while let Some((mut node, from, mut to)) = open.pop() {
        while node >= 0 {
            let n = map.nodes.get(node as usize).filter(|_| left > 0);
            let Some((n, plane)) = n.and_then(|n| Some((n, map.planes.get(n.plane as usize)?)))
            else {
                return 1.0;
            };
            left -= 1;
            let side = |t: f32| plane.normal.dot(a.lerp(b, t)) - plane.dist;
            let (u, v) = (side(from), side(to));
            let [front, back] = n.children.map(i32::from);
            node = match (u >= 0.0, v >= 0.0) {
                (true, true) => front,
                (false, false) => back,
                (first, _) => {
                    let mid = from + (to - from) * u / (u - v);
                    let (near, far) = if first { (front, back) } else { (back, front) };
                    open.push((far, mid, to));
                    to = mid;
                    near
                }
            };
        }
        let leaf = usize::try_from(-1 - i64::from(node)).unwrap_or(0);
        if map.leafs.get(leaf).is_some_and(|l| l.contents == SOLID) {
            return from;
        }
    }
    1.0
}

/// How well the light of the places follows a sun that stands there: the correlation of the two.
fn agreement(map: &BspMap, places: &[Probe], to_sun: Vec3) -> f32 {
    let pairs: Vec<[f32; 2]> = places
        .iter()
        .map(|p| {
            let c = p.normal.dot(to_sun);
            let lit = c > 0.05 && sees_sky(map, p.at, p.at + to_sun * FAR);
            [if lit { c } else { 0.0 }, brightness(p.baked)]
        })
        .collect();
    let n = pairs.len().max(1) as f32;
    let [mx, my] = [0, 1].map(|k| pairs.iter().map(|p| p[k]).sum::<f32>() / n);
    let of = |f: &dyn Fn(f32, f32) -> f32| {
        let all = pairs.iter().map(|p| f(p[0] - mx, p[1] - my));
        all.sum::<f32>()
    };
    let spread = of(&|x, _| x * x) * of(&|_, y| y * y);
    if spread > 1e-9 {
        of(&|x, y| x * y) / spread.sqrt()
    } else {
        0.0
    }
}

fn brightness(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

fn towards(yaw: f32, up: f32) -> Vec3 {
    let (yaw, up) = (yaw.to_radians(), up.to_radians());
    Vec3::new(yaw.cos() * up.cos(), yaw.sin() * up.cos(), up.sin())
}

/// The way to the sun: of those the map names the one its light follows best, or another one when
/// the light clearly follows that. Only one sun shines, its rays are the dearest.
pub fn find(map: &BspMap, named: &[Vec3], lamps: &HashSet<usize>) -> Option<Vec3> {
    let begin = std::time::Instant::now();
    let last = *named.last()?;
    let above = [
        Vec3::Z,
        Vec3::new(0.7, 0.0, 0.7),
        Vec3::new(-0.7, 0.0, 0.7),
        Vec3::new(0.0, 0.7, 0.7),
        Vec3::new(0.0, -0.7, 0.7),
    ];
    let mut places = luxels(map, PLACES * 6, lamps);
    places.retain(|p| {
        p.style == 0
            && above
                .iter()
                .any(|d| p.normal.dot(*d) > 0.0 && sees_sky(map, p.at, p.at + *d * FAR))
    });
    places.truncate(PLACES);
    let better = |best: &mut (f32, Vec3), of: &[Probe], to_sun: Vec3| {
        let r = agreement(map, of, to_sun);
        if r > best.0 {
            *best = (r, to_sun);
        }
    };
    let mut best = (agreement(map, &places, last), last);
    if places.len() >= FEWEST {
        for (i, other) in named.iter().enumerate() {
            if *other != last && !named[..i].contains(other) {
                better(&mut best, &places, *other);
            }
        }
        let (is, one) = best;
        if best.0 < FITS {
            let mut rough = (-1.0, last);
            for up in [25.0, 35.0, 45.0, 55.0, 65.0, 75.0, 85.0] {
                for yaw in 0..18 {
                    let to_sun = towards(yaw as f32 * 20.0, up);
                    better(&mut rough, &places[..FIRST.min(places.len())], to_sun);
                }
            }
            better(&mut best, &places, rough.1);
            for step in [10.0, 5.0, 2.5] {
                let up = best.1.z.clamp(-1.0, 1.0).asin().to_degrees();
                let yaw = best.1.y.atan2(best.1.x).to_degrees();
                for (a, b) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                    let up = (up + b * step).clamp(10.0, 89.0);
                    better(&mut best, &places, towards(yaw + a * step, up));
                }
            }
            tracing::debug!(
                "sun: {:.2} fits {:.2}, {one:.2} of the map {is:.2}",
                best.1,
                best.0
            );
            if best.0 < FITS || best.0 < is + BETTER {
                best = (is, one);
            }
        }
    }
    tracing::debug!(
        "sun: takes {:.2}, fits {:.2} by {} places; {} by the map, last {last:.2}, {:.1} ms",
        best.1,
        best.0,
        places.len(),
        named.len(),
        begin.elapsed().as_secs_f64() * 1e3
    );
    Some(best.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_assets::test_maps::{Block, MapSource, Thing};
    use cs_vfs::Vfs;

    /// A yard under the open sky with some pillars, its light compiled for a sun at `to_sun`.
    fn yard(to_sun: Vec3) -> BspMap {
        let mut source = MapSource::room([-512.0, -512.0, 0.0], [512.0, 512.0, 512.0]);
        for (x, y) in [(-300.0, -250.0), (200.0, -100.0), (-100.0, 250.0)] {
            source.block(Block::solid([x, y, 0.0], [x + 96.0, y + 64.0, 200.0]));
        }
        source.thing(Thing::at("info_player_start", 0.0, 0.0, 40.0));
        let vfs = Vfs::from_memory([]);
        let mut map = BspMap::parse("yard", &source.compile(), &vfs).expect("a map");
        for f in 0..map.faces.len() {
            let (at, Some(s)) = (map.faces[f].lightmap_offset, map.face_shape(f)) else {
                continue;
            };
            let Ok(at) = usize::try_from(at) else {
                continue;
            };
            let [w, h] = s.extents.map(|e| (e / 16.0) as usize + 1);
            for i in 0..w * h {
                let along = [i % w, i / w].map(|k| k as f32 * 16.0);
                let (sv, tv) = (s.texinfo.s_vec, s.texinfo.t_vec);
                let p = s.verts[0].0 * (Vec3::ONE - sv.abs() - tv.abs())
                    + sv * (along[0] + s.texture_mins[0] - s.texinfo.s_shift)
                    + tv * (along[1] + s.texture_mins[1] - s.texinfo.t_shift)
                    + s.normal;
                let c = s.normal.dot(to_sun).max(0.0);
                let lit = c > 0.0 && sees_sky(&map, p, p + to_sun * FAR);
                let light = if lit { 0.1 + 0.8 * c } else { 0.1 };
                let light = (light.sqrt() * 255.0) as u8;
                map.lighting[at + i * 3..at + i * 3 + 3].fill(light);
            }
        }
        map
    }

    #[test]
    fn the_light_of_the_map_corrects_a_wrong_sun() {
        let real = towards(200.0, 50.0);
        let map = yard(real);
        let found = find(&map, &[towards(80.0, 60.0)], &HashSet::new()).expect("a sun");
        assert!(found.dot(real) > 0.98, "{found} for {real}");
    }

    #[test]
    fn a_sun_the_light_agrees_with_stays() {
        let map = yard(towards(200.0, 50.0));
        let near = towards(212.0, 58.0);
        assert_eq!(find(&map, &[near], &HashSet::new()), Some(near));
        // Of several the one that lights the map.
        let two = [near, towards(80.0, 60.0)];
        assert_eq!(find(&map, &two, &HashSet::new()), Some(near));
    }

    #[test]
    fn light_that_says_nothing_changes_nothing() {
        let mut map = yard(Vec3::Z);
        map.lighting.fill(120);
        let named = towards(80.0, 60.0);
        assert_eq!(find(&map, &[named], &HashSet::new()), Some(named));
        assert_eq!(find(&map, &[], &HashSet::new()), None);
        map.lighting.clear();
        assert_eq!(find(&map, &[named], &HashSet::new()), Some(named));
    }
}
