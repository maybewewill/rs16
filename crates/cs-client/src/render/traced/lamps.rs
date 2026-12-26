//! Everything that glows in a picture and is no lamp of the map, as the lamps of that picture.

use std::collections::HashMap;

use cs_assets::bsp::BspMap;
use glam::Vec3;

use super::accel::Probe;
use super::live::View;
use super::sun::free_part;
use crate::render::scene::{Glow, GlowShape, GunFlash};
use crate::render::sprite_renderer::Fire;

/// `lamp_at` of `near.wgsl`.
pub const MAX_LAMPS: usize = 24;
/// Below the highest level.
pub const FEWER_LAMPS: usize = 12;
/// Lamps that burn for long and keep the same rays: `STEADY` of `live.wgsl` for each.
const MAX_STEADY: usize = 2;
/// The light of a rifle's shot. Its picture says nothing: a flash is far whiter than white. This
/// makes a wall two steps away as bright as in the sun.
const SHOT: Vec3 = Vec3::new(12_000.0, 8_640.0, 4_800.0);
/// Units to each side of the flash of a rifle.
const FLASH_SIZE: f32 = 10.0;

/// Fires further apart than this are two, and one that is larger is the blast of a bomb, which
/// must not burn all colours away.
const ONE_FIRE: f32 = 150.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lamp {
    pub glow: Glow,
    /// Size of the flash that is drawn, if it is a shot.
    pub flash: f32,
    pub burns: bool,
    /// It will be there in the next picture too.
    pub steady: bool,
}

impl Lamp {
    fn new(glow: Glow) -> Self {
        Self {
            glow,
            flash: 0.0,
            burns: false,
            steady: false,
        }
    }

    fn strength(&self) -> f32 {
        luminance(self.glow.power)
    }

    /// How much it matters for an eye.
    fn rank(&self, eye: Vec3) -> f32 {
        let at = self.glow.at;
        let near = match self.glow.shape {
            GlowShape::Line(end) => {
                let way = end - at;
                let part = (eye - at).dot(way) / way.length_squared().max(1.0);
                at + way * part.clamp(0.0, 1.0)
            }
            _ => at,
        };
        self.strength() / (near.distance_squared(eye) + 200.0 * 200.0)
    }
}

fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

pub fn shot(flash: &GunFlash, at: Vec3) -> Lamp {
    let power = SHOT * flash.strength * (flash.scale / 0.4).clamp(0.2, 4.0).sqrt();
    Lamp {
        flash: FLASH_SIZE * flash.scale / 0.4,
        ..Lamp::new(Glow {
            margin: 6.0,
            ..Glow::point(at, 3.0, power)
        })
    }
}

/// How much light the walls of the map have already where a lamp of the server stands.
#[derive(Default)]
pub struct Baked {
    pub probes: Vec<Probe>,
    known: HashMap<[i32; 3], f32>,
}

impl Baked {
    pub fn new(probes: Vec<Probe>) -> Self {
        let known = HashMap::new();
        Self { probes, known }
    }

    /// The power of a lamp at this place that would explain the light around it.
    fn power_at(&mut self, map: &BspMap, at: Vec3) -> f32 {
        const FAR: f32 = 192.0;
        let cell = (at / 4.0).round().as_ivec3().to_array();
        if let Some(&power) = self.known.get(&cell) {
            return power;
        }
        let mut found: Vec<f32> = self
            .probes
            .iter()
            .filter_map(|p| {
                let to = at - p.at;
                let far = to.length();
                let facing = p.normal.dot(to / far.max(1.0));
                (far < FAR && facing > 0.2 && free_part(map, 0, p.at, at) >= 1.0)
                    .then(|| luminance(p.baked) * far.max(8.0).powi(2) / facing)
            })
            .collect();
        found.sort_by(f32::total_cmp);
        let power = found.get(found.len() / 2).copied().unwrap_or(0.0);
        if self.known.len() > 4096 {
            self.known.clear();
        }
        self.known.insert(cell, power);
        power
    }

    /// 0 where the map has the light of such a lamp, 1 where it is dark for it.
    fn missing(&mut self, map: &BspMap, at: Vec3, power: f32) -> f32 {
        let there = self.power_at(map, at) / power.max(1e-6);
        let t = ((there - 0.25) / 0.45).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// Pictures of fire that overlap are one fire.
fn fires(all: &[Fire]) -> Vec<Lamp> {
    let mut out: Vec<Lamp> = Vec::new();
    for f in all {
        let new = f.power.element_sum();
        if new <= 0.0 {
            continue;
        }
        let near = |o: &&mut Lamp| {
            let far = ((o.glow.radius + f.radius) * 2.0).min(ONE_FIRE);
            !f.placed && !o.steady && o.glow.at.distance(f.at) < far
        };
        if let Some(o) = out.iter_mut().find(near) {
            let old = o.glow.power.element_sum();
            o.glow.at = o.glow.at.lerp(f.at, new / (old + new));
            o.glow.radius = o.glow.radius.max(f.radius);
            o.glow.power += f.power;
            o.burns |= f.burns;
        } else {
            out.push(Lamp {
                burns: f.burns,
                steady: f.placed,
                ..Lamp::new(Glow {
                    limit: if f.radius > ONE_FIRE { 0.8 } else { 0.0 },
                    ..Glow::point(f.at, f.radius, f.power)
                })
            });
        }
    }
    out
}

/// A lamp in a wall would light nothing.
fn out_of_walls(map: &BspMap, at: Vec3) -> Vec3 {
    let solid = |p: Vec3| free_part(map, 0, p, p + Vec3::Z * 0.01) <= 0.0;
    if !solid(at) {
        return at;
    }
    let ways = [Vec3::Z, Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, -Vec3::Z];
    let near = [3.0, 6.0, 12.0, 24.0].into_iter();
    near.flat_map(|far| ways.map(|way| at + way * far))
        .find(|p| !solid(*p))
        .unwrap_or(at)
}

/// Many hits at once are little brighter than one: a wall ten rifles shoot at must not flash.
fn calm_sparks(all: &mut [Glow], eye: Vec3) {
    let rank = |g: &Glow| Lamp::new(*g).rank(eye);
    let sparks = || all.iter().filter(|g| g.reach > 0.0).map(rank);
    let most = sparks().fold(0.0, f32::max);
    if most > 0.0 {
        let share = 1.0 / (1.0 + 0.6 * (sparks().sum::<f32>() / most - 1.0));
        for g in all.iter_mut().filter(|g| g.reach > 0.0) {
            g.power *= share;
        }
    }
}

/// The lamps of a picture, those first that burn for long, and how many these are. `shots` are at
/// the ends of the barrels.
pub fn gather(
    view: &View<'_>,
    baked: &mut Baked,
    shots: Vec<Lamp>,
    most: usize,
) -> (Vec<Lamp>, usize) {
    let mut all = fires(view.fires);
    if let Some(map) = view.map {
        for f in all.iter_mut().filter(|f| f.steady) {
            f.glow.power *= baked.missing(map, f.glow.at, f.strength());
        }
    }
    let mut told_glows: Vec<Glow> = view.glows.into_iter().flatten().copied().collect();
    calm_sparks(&mut told_glows, view.eye);
    let glows = || told_glows.iter();
    // A light of the engine for something whose picture gives light too is part of that.
    let mut told: Vec<Lamp> = Vec::new();
    for i in 0..(view.lights.counts[0] as usize).min(view.lights.dlight_col.len()) {
        let [x, y, z, radius] = view.lights.dlight_pos_rad[i];
        let [r, g, b, _] = view.lights.dlight_col[i];
        let at = Vec3::new(x, y, z);
        // As bright half way to its end as the light of the engine.
        let power = Vec3::new(r, g, b) * (radius / 512.0).powi(2) * (radius * 0.5).powi(2) * 2.0;
        if power.max_element() <= 0.0
            || glows().any(|g| g.instead.is_some_and(|o| o.distance(at) < 1.0))
        {
            continue;
        }
        let fire = all
            .iter_mut()
            .filter(|f| f.burns && !f.steady)
            .find(|f| f.glow.at.distance(at) < f.glow.radius * 2.4 + 64.0);
        if let Some(fire) = fire {
            fire.glow.power += power;
        } else {
            told.push(Lamp::new(Glow::point(at, 3.0, power)));
        }
    }
    all.append(&mut told);
    all.extend(glows().map(|g| Lamp {
        steady: matches!(g.shape, GlowShape::Cone(..)),
        ..Lamp::new(*g)
    }));
    if let Some(map) = view.map {
        for l in &mut all {
            if matches!(l.glow.shape, GlowShape::Point) {
                l.glow.at = out_of_walls(map, l.glow.at);
            }
        }
    }
    all.extend(shots);
    choose(all, view.eye, most)
}

/// The lamps that matter most. What comes after the last place in the list has none of its light
/// left when it gets there.
fn choose(mut all: Vec<Lamp>, eye: Vec3, most: usize) -> (Vec<Lamp>, usize) {
    all.retain(|l| l.glow.power.is_finite() && l.glow.at.is_finite() && l.strength() > 1e-3);
    all.sort_by(|a, b| b.rank(eye).total_cmp(&a.rank(eye)));
    if let Some(first_out) = all.get(most).map(|l| l.rank(eye)) {
        all.truncate(most);
        for l in &mut all {
            l.glow.power *= (l.rank(eye) / first_out.max(1e-12) - 1.0).clamp(0.0, 1.0);
        }
    }
    let mut left = MAX_STEADY;
    for l in &mut all {
        l.steady &= left > 0;
        left -= usize::from(l.steady);
    }
    // Keeps the order of each kind.
    all.sort_by_key(|l| !l.steady);
    (all, MAX_STEADY - left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(at: Vec3, power: f32) -> Lamp {
        Lamp::new(Glow::point(at, 3.0, Vec3::splat(power)))
    }

    #[test]
    fn no_lamp_jumps_when_another_takes_its_place() {
        let mut all: Vec<Lamp> = (0..40)
            .map(|i| lamp(Vec3::X * (100.0 + 20.0 * i as f32), 1000.0))
            .collect();
        all[30].steady = true;
        let (few, steady) = choose(all.clone(), Vec3::ZERO, MAX_LAMPS);
        assert_eq!((few.len(), steady), (MAX_LAMPS, 0));
        assert!(few[MAX_LAMPS - 1].strength() < 100.0);
        assert!(few[0].strength() > 999.0);
        all[3].steady = true;
        let (few, steady) = choose(all, Vec3::ZERO, MAX_LAMPS);
        assert_eq!(steady, 1);
        assert!(few[0].steady && !few[1].steady);
    }

    #[test]
    fn ten_hits_at_once_are_little_brighter_than_one() {
        let spark = |y: f32| Glow {
            reach: 60.0,
            ..Glow::point(Vec3::new(100.0, y, 0.0), 1.5, Vec3::splat(50.0))
        };
        let sum = |count: usize| {
            let mut all: Vec<Glow> = (0..count).map(|i| spark(i as f32)).collect();
            all.push(Glow::point(Vec3::ZERO, 3.0, Vec3::splat(9.0)));
            calm_sparks(&mut all, Vec3::ZERO);
            assert_eq!(all[count].power.x, 9.0);
            all[..count].iter().map(|g| g.power.x).sum::<f32>()
        };
        assert_eq!(sum(1), 50.0);
        assert!(sum(10) < 100.0, "{}", sum(10));
        assert!(sum(11) - sum(10) < 5.0);
    }

    #[test]
    fn a_fire_and_the_light_of_the_engine_for_it_are_one() {
        let at = Vec3::new(1.0, 2.0, 3.0);
        let fire = |at, placed| Fire {
            at,
            radius: 20.0,
            power: Vec3::splat(10.0),
            burns: true,
            placed,
        };
        let two = [fire(at, false), fire(at + Vec3::X * 10.0, false)];
        assert_eq!(fires(&two).len(), 1);
        // What the server placed stays where it is.
        assert_eq!(fires(&[fire(at, true), fire(at, false)]).len(), 2);
    }
}
