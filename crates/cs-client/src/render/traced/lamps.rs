//! Everything that glows in a picture and is no lamp of the map, as the lamps of that picture.

use std::collections::HashMap;

use cs_assets::bsp::BspMap;
use glam::Vec3;

use super::accel::Probe;
use super::live::View;
use super::sun::free_part;
use crate::render::lighting::GpuLightsUniform;
use crate::render::scene::{Glow, GlowShape, GunFlash};
use crate::render::sprite_renderer::Fire;

/// `lamp_at` of `near.wgsl`.
pub const MAX_LAMPS: usize = 32;
/// Lamps that have a place. The other places are for those that fade away.
pub const MOST_LAMPS: usize = 24;
/// The same below the highest level.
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

    /// It could be the other one a picture later.
    fn is_like(&self, other: &Self) -> bool {
        let kind = |l: &Self| {
            let shape = std::mem::discriminant(&l.glow.shape);
            (shape, l.flash > 0.0, l.burns, l.steady, l.glow.reach > 0.0)
        };
        kind(self) == kind(other)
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

/// The lights of the engine (`TE_DLIGHT` and its own). One for something whose picture gives light
/// too is part of that.
fn lights_of_engine(lights: &GpuLightsUniform, fires: &mut [Lamp], glows: &[Glow]) -> Vec<Lamp> {
    let mut told: Vec<Lamp> = Vec::new();
    for i in 0..(lights.counts[0] as usize).min(lights.dlight_col.len()) {
        let [x, y, z, radius] = lights.dlight_pos_rad[i];
        let [r, g, b, _] = lights.dlight_col[i];
        let at = Vec3::new(x, y, z);
        // As bright half way to its end as the light of the engine.
        let power = Vec3::new(r, g, b) * (radius / 512.0).powi(2) * (radius * 0.5).powi(2) * 2.0;
        let shown = |g: &Glow| g.instead.is_some_and(|o| o.distance(at) < 1.0);
        if power.max_element() <= 0.0 || glows.iter().any(shown) {
            continue;
        }
        let fire = fires
            .iter_mut()
            .filter(|f| f.burns && !f.steady)
            .find(|f| f.glow.at.distance(at) < f.glow.radius * 2.4 + 64.0);
        if let Some(fire) = fire {
            fire.glow.power += power;
        } else {
            told.push(Lamp::new(Glow::point(at, 3.0, power)));
        }
    }
    told
}

/// The lamps of a picture. `shots` are at the ends of the barrels.
pub fn gather(view: &View<'_>, baked: &mut Baked, shots: Vec<Lamp>) -> Vec<Lamp> {
    let mut all = fires(view.fires);
    if let Some(map) = view.map {
        for f in all.iter_mut().filter(|f| f.steady) {
            f.glow.power *= baked.missing(map, f.glow.at, f.strength());
        }
    }
    let mut told_glows: Vec<Glow> = view.glows.into_iter().flatten().copied().collect();
    calm_sparks(&mut told_glows, view.eye);
    let mut told = lights_of_engine(view.lights, &mut all, &told_glows);
    all.append(&mut told);
    all.extend(told_glows.iter().map(|g| Lamp {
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
    all
}

/// A lamp of the last picture, and how much of its light was shown.
struct Seen {
    lamp: Lamp,
    share: f32,
}

/// Which lamps have a place. One that loses it to another fades away, and one that was there before
/// and gets a place fades in; all the others have all of their light.
#[derive(Default)]
pub struct Kept {
    seen: Vec<Seen>,
    last: Option<(f32, Vec3)>,
}

impl Kept {
    /// The lamps that matter most, those first that burn for long, and how many these are.
    pub fn choose(
        &mut self,
        mut all: Vec<Lamp>,
        eye: Vec3,
        most: usize,
        time: f32,
    ) -> (Vec<Lamp>, usize) {
        /// Seconds from nothing to all of its light. A shot that takes a place is over before
        /// much of the other lamp is gone.
        const FADE: f32 = 0.25;
        /// What a lamp moves at most between two pictures.
        const STEP: f32 = 64.0;
        /// A lamp with a place keeps it against one that matters only a little more.
        const STAYS: f32 = 1.25;
        /// Further down the list nothing gets a place soon.
        const LOOKED_AT: usize = 128;
        /// Who gets this far in one picture is somewhere else, and nothing fades there.
        const JUMP: f32 = 256.0;
        let (passed, moved) = self
            .last
            .map_or((-1.0, 0.0), |(t, at)| (time - t, at.distance(eye)));
        self.last = Some((time, eye));
        if !(0.0..1.0).contains(&passed) || moved > JUMP {
            self.seen.clear();
        }
        all.retain(|l| l.glow.power.is_finite() && l.glow.at.is_finite() && l.strength() > 1e-3);
        let mut all: Vec<(Lamp, f32)> = all.into_iter().map(|l| (l, l.rank(eye))).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.truncate(LOOKED_AT);
        // `None`: it was not there before.
        let mut all: Vec<(Lamp, f32, Option<f32>)> = all
            .into_iter()
            .map(|(lamp, rank)| {
                let far = |s: &Seen| s.lamp.glow.at.distance_squared(lamp.glow.at);
                let same = (self.seen.iter().enumerate())
                    .filter(|(_, s)| s.lamp.is_like(&lamp) && far(s) < STEP * STEP)
                    .min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
                    .map(|(i, _)| i);
                let share = same.map(|i| self.seen.swap_remove(i).share);
                let stays = if share > Some(0.0) { STAYS } else { 1.0 };
                (lamp, rank * stays, share)
            })
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.seen.clear();
        let step = passed.max(0.0) / FADE;
        let mut out = Vec::new();
        for (i, (mut lamp, _, share)) in all.into_iter().enumerate() {
            let has_place = i < most;
            let share = match share {
                None => f32::from(u8::from(has_place)),
                Some(share) if has_place => (share + step).min(1.0),
                Some(share) if out.len() < MAX_LAMPS => (share - step).max(0.0),
                Some(_) => 0.0,
            };
            self.seen.push(Seen { lamp, share });
            if share > 0.0 {
                lamp.glow.power *= share;
                out.push(lamp);
            }
        }
        let mut left = MAX_STEADY;
        for l in &mut out {
            l.steady &= left > 0;
            left -= usize::from(l.steady);
        }
        // Keeps the order of each kind.
        out.sort_by_key(|l| !l.steady);
        (out, MAX_STEADY - left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(at: Vec3, power: f32) -> Lamp {
        Lamp::new(Glow::point(at, 3.0, Vec3::splat(power)))
    }

    /// The light of all lamps together, picture after picture.
    struct Film(Kept, f32);

    impl Film {
        fn next(&mut self, all: &[Lamp], most: usize, seconds: f32) -> Vec<Lamp> {
            self.1 += seconds;
            let (few, _) = self.0.choose(all.to_vec(), Vec3::ZERO, most, self.1);
            assert!(few.len() <= MAX_LAMPS);
            few
        }
    }

    fn light(all: &[Lamp]) -> f32 {
        all.iter().map(Lamp::strength).sum()
    }

    /// `count` lamps, all as strong and as far away.
    fn circle(count: usize) -> Vec<Lamp> {
        let way = |i: usize| (i as f32 / count as f32 * std::f32::consts::TAU).sin_cos();
        (0..count)
            .map(|i| lamp(Vec3::new(way(i).0, way(i).1, 0.0) * 600.0, 1000.0))
            .collect()
    }

    #[test]
    fn one_lamp_too_many_does_not_dim_the_others() {
        for most in [FEWER_LAMPS, MOST_LAMPS] {
            for count in [most - 1, most, most + 1, most * 2, 200] {
                let mut film = Film(Kept::default(), 1.0);
                for _ in 0..60 {
                    let few = film.next(&circle(count), most, 0.01);
                    assert_eq!(few.len(), count.min(most));
                    assert!(few.iter().all(|l| l.strength() > 999.0), "{count}");
                }
            }
        }
    }

    #[test]
    fn a_shot_beside_a_full_list_lights_and_does_not_darken_the_room() {
        let most = FEWER_LAMPS;
        let mut film = Film(Kept::default(), 1.0);
        let room = circle(most + 3);
        let before = light(&film.next(&room, most, 0.01));
        let mut with = room.clone();
        with.push(Lamp {
            flash: 10.0,
            ..lamp(Vec3::X * 50.0, 5000.0)
        });
        for i in 0..5 {
            let few = film.next(&with, most, 0.01);
            assert!(few.iter().any(|l| l.flash > 0.0 && l.strength() > 4999.0));
            let left = light(&few) - 5000.0;
            assert!(left > before * 0.98, "picture {i}: {left} of {before}");
        }
        for _ in 0..40 {
            let left = light(&film.next(&room, most, 0.01));
            assert!(left > before * 0.98, "{left} of {before}");
        }
    }

    #[test]
    fn no_lamp_jumps_when_another_takes_its_place() {
        // The eye goes along a row of lamps.
        for fps in [30.0, 100.0, 300.0] {
            let mut film = Film(Kept::default(), 1.0);
            let mut last: Vec<Lamp> = Vec::new();
            for i in 0..(4.0 * fps) as usize {
                let eye = 250.0 * i as f32 / fps;
                let row: Vec<Lamp> = (0..60)
                    .map(|k| lamp(Vec3::X * (40.0 * k as f32 - eye), 1000.0))
                    .collect();
                let few = film.next(&row, FEWER_LAMPS, 1.0 / fps);
                let of = |all: &[Lamp], at: f32| {
                    let there = all.iter().find(|l| (l.glow.at.x - at).abs() < 1.0);
                    there.map_or(0.0, Lamp::strength)
                };
                for l in last.iter().chain(&few).filter(|_| i > 0) {
                    let was = l.glow.at.x + if last.contains(l) { 0.0 } else { 250.0 / fps };
                    let jump = (of(&few, was - 250.0 / fps) - of(&last, was)).abs();
                    assert!(jump <= 4001.0 / fps, "{fps}: {jump}");
                }
                last = few;
            }
        }
        // Another place: all the lamps there are lit at once.
        let mut film = Kept::default();
        film.choose(circle(FEWER_LAMPS * 2), Vec3::ZERO, FEWER_LAMPS, 1.0);
        let all = circle(FEWER_LAMPS * 2);
        let there = all[FEWER_LAMPS + 6].glow.at;
        let (few, _) = film.choose(all, there, FEWER_LAMPS, 1.01);
        assert!(few.iter().all(|l| l.strength() > 999.0));
        // What burns for long comes first.
        let mut all = circle(8);
        all[3].steady = true;
        let (few, steady) = Kept::default().choose(all, Vec3::ZERO, MOST_LAMPS, 0.0);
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

        let mut lights = GpuLightsUniform::default();
        lights.counts[0] = 2;
        lights.dlight_pos_rad[0] = [1.0, 2.0, 40.0, 300.0];
        lights.dlight_pos_rad[1] = [500.0, 2.0, 40.0, 300.0];
        lights.dlight_col[0] = [1.0, 0.5, 0.0, 1.0];
        lights.dlight_col[1] = [1.0, 0.5, 0.0, 1.0];
        let mut fires = fires(&two);
        let before = fires[0].glow.power;
        let told = lights_of_engine(&lights, &mut fires, &[]);
        assert_eq!(told.len(), 1, "the one that is far away");
        assert_eq!(told[0].glow.at.x, 500.0);
        assert_eq!(fires[0].glow.power, before + told[0].glow.power);
    }
}
