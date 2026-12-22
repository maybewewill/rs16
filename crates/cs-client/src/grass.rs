//! The green tufts the retail client grows around the player (`client.dll` `0x1006fd20`,
//! `0x1006f2a0`, drawn by `particleman.dll`). No map holds them and no server sends them: every
//! 100 units of walking the client looks for ground with a grass texture about 800 units away, puts
//! a tuft on it, and fades it in while the player comes near.

use cs_clientcore::tempents::FxRandom;
use glam::Vec3;

/// The two sprites, as `LongRandom(0, 1)` picks them.
pub const GRASS_SPRITES: [&str; 2] = ["sprites/grass_03.spr", "sprites/grass_01.spr"];

/// Places tried per unit of `cl_weather`.
const TRIES: f32 = 35.0;
/// Units to walk and seconds to wait before the next search.
const STEP: f32 = 100.0;
const INTERVAL: f64 = 0.3;
/// The search starts this far above the eye.
const ABOVE_EYE: f32 = 36.0;
const SEARCH_BOTTOM: f32 = -8000.0;
/// Middle of a tuft above the ground.
const ABOVE_GROUND: f32 = 10.0;
/// A tuft further from the player than this is gone.
const FAR: f32 = 855.0;
/// Up to this distance a tuft keeps its brightness; beyond it is one step darker per unit.
const FADE_FROM: f32 = 500.0;
/// Light level at which a tuft has the colours of its sprite.
const FULL_LIGHT: f32 = 125.0;

/// One tuft: an upright square that does not turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuft {
    pub origin: Vec3,
    pub yaw: f32,
    pub size: f32,
    /// Index into [`GRASS_SPRITES`].
    pub sprite: usize,
    /// `1.0..=255.0`.
    pub brightness: f32,
}

impl Tuft {
    /// The corners in the order top left, bottom left, bottom right, top right.
    pub fn corners(&self) -> [Vec3; 4] {
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        let right = Vec3::new(sin, -cos, 0.0) * self.size;
        let up = Vec3::Z * self.size;
        let bottom_left = self.origin - right * 0.5 - up * 0.5;
        [
            bottom_left + up,
            bottom_left,
            bottom_left + right,
            bottom_left + right + up,
        ]
    }

    pub fn alpha(&self) -> f32 {
        self.brightness.trunc() / 255.0
    }
}

/// The colour factor of a tuft from the light of the ground (`0.0..=1.0` per channel).
pub fn tuft_color(light: Vec3) -> [f32; 3] {
    light
        .to_array()
        .map(|c| ((c * 255.0 / FULL_LIGHT).min(1.0) * 255.9).trunc() / 255.0)
}

/// All tufts around the player.
#[derive(Debug, Clone, Default)]
pub struct GrassField {
    tufts: Vec<Tuft>,
    /// Where the last search was, and the time of the next one.
    searched_at: Vec3,
    next_search: f64,
}

impl GrassField {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn tufts(&self) -> &[Tuft] {
        &self.tufts
    }

    /// One drawn frame. `player` is the own player's origin, `eye` the camera or, for a spectator of
    /// a player, that player's origin. `ground` gives the place of the grass below a point.
    pub fn step(
        &mut self,
        now: f64,
        player: Vec3,
        eye: Vec3,
        cl_weather: f32,
        rng: &mut FxRandom,
        mut ground: impl FnMut(Vec3, Vec3) -> Option<Vec3>,
    ) {
        self.tufts.retain_mut(|t| {
            let distance = (t.origin - player).length();
            if distance > FADE_FROM {
                let brightness = 255.0 - (distance - FADE_FROM);
                t.brightness = if brightness > 0.0 { brightness } else { 1.0 };
            }
            distance <= FAR
        });
        // The library draws the far ones first.
        self.tufts.sort_by(|a, b| {
            (b.origin - player)
                .length_squared()
                .total_cmp(&(a.origin - player).length_squared())
        });

        let from = eye + Vec3::Z * ABOVE_EYE;
        if now < self.next_search || (from - self.searched_at).length() < STEP {
            return;
        }
        self.searched_at = from;
        self.next_search = now + INTERVAL;
        let tries = (cl_weather.min(3.0) * TRIES).ceil().max(0.0) as u32;
        for _ in 0..tries {
            let mut x = rng.float(800.0, 850.0);
            if rng.long(0, 5) < 3 {
                x = -x;
            }
            let start = from + Vec3::new(x, rng.float(-800.0, 800.0), 0.0);
            let yaw = rng.float(0.0, 359.0);
            let Some(at) = ground(start, start.with_z(SEARCH_BOTTOM)) else {
                continue;
            };
            let sprite = usize::from(rng.long(0, 1) != 0);
            self.tufts.push(Tuft {
                origin: at + Vec3::Z * ABOVE_GROUND,
                yaw,
                size: rng.float(60.0, 75.0) * 0.5,
                sprite,
                brightness: 1.0,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(_: Vec3, bottom: Vec3) -> Option<Vec3> {
        assert_eq!(bottom.z, -8000.0);
        Some(bottom.with_z(0.0))
    }

    #[test]
    fn grass_grows_every_hundred_units_and_not_more_often_than_every_300_ms() {
        let mut field = GrassField::default();
        let mut rng = FxRandom::new(7);
        let start = Vec3::new(1000.0, 0.0, 0.0);
        let mut calls = 0;
        let mut step = |field: &mut GrassField, now: f64, at: Vec3, weather: f32| {
            calls = 0;
            field.step(now, at, at, weather, &mut rng, |from, _| {
                assert_eq!(from.z, at.z + 36.0);
                let dx = (from.x - at.x).abs();
                assert!((799.99..=850.01).contains(&dx), "{dx}");
                assert!((from.y - at.y).abs() <= 800.0);
                calls += 1;
                None
            });
            calls
        };
        assert_eq!(step(&mut field, 10.0, start, 1.0), 35);
        assert_eq!(step(&mut field, 20.0, start + Vec3::X * 99.0, 1.0), 0);
        assert_eq!(step(&mut field, 20.0, start + Vec3::X * 101.0, 3.0), 105);
        assert_eq!(step(&mut field, 20.2, start + Vec3::X * 300.0, 1.0), 0);
        assert_eq!(step(&mut field, 20.31, start + Vec3::X * 300.0, 9.0), 105);
        assert_eq!(step(&mut field, 30.0, start, 0.0), 0);
    }

    #[test]
    fn grass_fades_in_from_755_units_and_is_gone_beyond_855() {
        let mut field = GrassField::default();
        let mut rng = FxRandom::new(3);
        let player = Vec3::new(500.0, 0.0, 0.0);
        field.step(1.0, player, player, 3.0, &mut rng, flat);
        assert_eq!(field.tufts().len(), 105);
        for t in field.tufts() {
            assert_eq!((t.origin.z, t.brightness), (10.0, 1.0));
            assert!((30.0..=37.5).contains(&t.size));
            assert!((0.0..=359.0).contains(&t.yaw));
        }
        assert!((0..2).all(|s| field.tufts().iter().any(|t| t.sprite == s)));

        // The next frame takes away what was put too far to the side.
        field.step(1.01, player, player, 3.0, &mut rng, flat);
        assert!((1..105).contains(&field.tufts().len()));
        assert!(field.tufts().iter().all(|t| t.brightness == 1.0));
        let far = |t: &Tuft| (t.origin - player).length();
        assert!(field.tufts().iter().all(|t| far(t) <= 855.0));
        assert!(field.tufts().windows(2).all(|w| far(&w[0]) >= far(&w[1])));

        field.tufts.truncate(1);
        let at = field.tufts[0].origin;
        let mut seen_from = |distance: f32| {
            let p = at + Vec3::X * distance;
            field.step(1.02, p, p, 1.0, &mut rng, flat);
            field.tufts().first().map(|t| t.brightness)
        };
        assert_eq!(seen_from(800.0), Some(1.0));
        assert_eq!(seen_from(700.0), Some(55.0));
        assert_eq!(seen_from(500.5), Some(254.5));
        // Near by it stays as it was.
        assert_eq!(seen_from(20.0), Some(254.5));
        assert_eq!(seen_from(856.0), None);
    }

    #[test]
    fn a_tuft_stands_upright_around_its_origin() {
        let tuft = Tuft {
            origin: Vec3::new(100.0, 200.0, 10.0),
            yaw: 90.0,
            size: 32.0,
            sprite: 0,
            brightness: 254.5,
        };
        let want = [
            [84.0, 200.0, 26.0],
            [84.0, 200.0, -6.0],
            [116.0, 200.0, -6.0],
            [116.0, 200.0, 26.0],
        ];
        for (got, want) in tuft.corners().iter().zip(want) {
            assert!((*got - Vec3::from(want)).length() < 1e-4, "{got}");
        }
        assert_eq!(tuft.alpha(), 254.0 / 255.0);
    }

    /// Light 125 and more shows the sprite as it is.
    #[test]
    fn the_light_of_the_ground_colours_a_tuft() {
        let light = Vec3::new(50.0, 125.0, 200.0) / 255.0;
        assert_eq!(tuft_color(light), [102.0 / 255.0, 1.0, 1.0]);
        assert_eq!(tuft_color(Vec3::ZERO), [0.0; 3]);
    }
}
