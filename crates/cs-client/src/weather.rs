//! Rain, snow and what they leave behind: the splashes, the rings on water and the puffs the wind
//! drives over the ground (`client.dll` `0x1006fbb0`). The server only says which weather a map
//! has (`ReceiveW`); every drop is a sprite particle of the client, moved and drawn by
//! `particleman.dll`.

use cs_clientcore::tempents::FxRandom;
use cs_pm::collision::{Hull, WorldCollision};
use cs_pm::pm::math::{angle_vectors, angle_vectors_of, sin_cos_deg};
use glam::Vec3;

/// The sprites, in the order of [`WeatherQuad::sprite`].
pub const WEATHER_SPRITES: [&str; 5] = [
    "sprites/effects/rain.spr",
    "sprites/wsplash3.spr",
    "sprites/effects/ripple.spr",
    "sprites/gas_puff_01.spr",
    "sprites/effects/snowflake.spr",
];
/// The place of the splash in [`WEATHER_SPRITES`], the only one with moving frames.
pub const SPLASH_SPRITE: usize = 1;

/// The weather of `ReceiveW`.
const RAIN: u8 = 1;
const SNOW: u8 = 2;
/// Places tried per unit of `cl_weather` each time.
const TRIES: f32 = 150.0;
const RAIN_INTERVAL: f32 = 0.3;
const SNOW_INTERVAL: f32 = 0.7;
/// The middle of the weather above the origin of the player.
const ABOVE_PLAYER: f32 = 36.0;
const SKY: f32 = 8000.0;
/// One puff of wind for this many drops.
const DROPS_PER_PUFF: u32 = 15;
/// Seconds between two looks at the visibility of a particle.
const PVS_INTERVAL: f32 = 0.1;

/// Where a trace through the world ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherTrace {
    /// `1.0` when nothing was hit.
    pub fraction: f32,
    pub end: Vec3,
    pub normal: Vec3,
}

/// What the weather asks about the map.
pub trait WeatherWorld {
    /// A line through the world model alone.
    fn trace(&self, from: Vec3, to: Vec3) -> WeatherTrace;
    /// Whether the texture on the line `from..to` is a sky (`EV_TraceTexture`).
    fn sky(&self, from: Vec3, to: Vec3) -> bool;
    fn contents(&self, at: Vec3) -> i32;
    /// Whether the box can be seen from the leaf of the eye.
    fn box_in_pvs(&self, mins: Vec3, maxs: Vec3) -> bool;
    /// The pictures that show the box `reach` units around `at`, or the ball in it.
    fn seen(&self, at: Vec3, reach: f32, ball: bool) -> [bool; 2];
}

/// [`WeatherWorld`] of a loaded map.
pub struct MapWeather<'a> {
    pub world: &'a WorldCollision,
    /// `PM_PointContents`, which also knows the water of brush entities.
    pub contents: &'a dyn Fn(Vec3) -> i32,
    pub box_in_pvs: &'a dyn Fn(Vec3, Vec3) -> bool,
    pub seen: &'a dyn Fn(Vec3, f32, bool) -> [bool; 2],
}

impl WeatherWorld for MapWeather<'_> {
    fn trace(&self, from: Vec3, to: Vec3) -> WeatherTrace {
        let tr = self.world.trace_world(from, to, Hull::Point);
        // `EV_PlayerTrace` (`0x101e2dc0`): a line that starts in a wall ends there.
        let (fraction, end) = if tr.start_solid {
            (0.0, from)
        } else {
            (tr.fraction, tr.end_pos)
        };
        WeatherTrace {
            fraction,
            end,
            normal: tr.plane_normal,
        }
    }

    fn sky(&self, from: Vec3, to: Vec3) -> bool {
        self.world
            .trace_texture(0, from, to)
            .is_some_and(|name| name.starts_with("sky"))
    }

    fn contents(&self, at: Vec3) -> i32 {
        (self.contents)(at)
    }

    fn box_in_pvs(&self, mins: Vec3, maxs: Vec3) -> bool {
        (self.box_in_pvs)(mins, maxs)
    }

    fn seen(&self, at: Vec3, reach: f32, ball: bool) -> [bool; 2] {
        (self.seen)(at, reach, ball)
    }
}

/// One drawn frame, as the weather sees it.
#[derive(Debug, Clone, Copy)]
pub struct WeatherFrame {
    pub now: f64,
    /// `ReceiveW`: 1 rain, 2 snow.
    pub weather: u8,
    /// `cl_weather`.
    pub strength: f32,
    /// The origin of the own player, and its velocity: the weather is dropped ahead of it.
    pub player: Vec3,
    pub velocity: Vec3,
    /// The origin of the player a spectator watches.
    pub watched: Option<Vec3>,
    pub view_angles: Vec3,
    pub gravity: f32,
    /// Frames of the splash sprite.
    pub splash_frames: i32,
}

/// A particle of the frame just stepped, ready to be drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherQuad {
    /// Index into [`WEATHER_SPRITES`].
    pub sprite: usize,
    pub frame: i32,
    pub origin: Vec3,
    /// Top left, bottom left, bottom right, top right.
    pub corners: [Vec3; 4],
    /// `None`: as bright as the light at `origin`.
    pub shade: Option<f32>,
    /// `0.0..=255.0`.
    pub brightness: f32,
    /// Added to the picture instead of blended over it.
    pub additive: bool,
    /// The pictures it is in.
    pub seen: [bool; 2],
    /// From the own player, also before the move.
    pub distance_sq: f32,
}

impl WeatherQuad {
    /// Blended particles have whole steps of brightness (`glColor4ub`), added ones do not.
    pub fn alpha(&self) -> f32 {
        if self.additive {
            self.brightness / 255.0
        } else {
            self.brightness.trunc() / 255.0
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Drop,
    Splash,
    Ripple,
    Puff,
    Flake,
}

impl Kind {
    /// Culled as a ball: flag 2 of the library (`client.dll` `0x1006f690`, `0x1006ee60`). Drops and
    /// flakes have flag 4, the box (`0x100701f0`, `0x1006fd20`).
    fn is_ball(self) -> bool {
        matches!(self, Self::Splash | Self::Ripple | Self::Puff)
    }
}

/// What the particles take from the angles of the view.
struct Facing {
    angles: Vec3,
    /// The sine and cosine of the yaw.
    yaw: (f32, f32),
    right: Vec3,
    up: Vec3,
}

impl Facing {
    fn new(angles: Vec3) -> Self {
        let (_, right, up) = angle_vectors(angles);
        Self {
            angles,
            yaw: sin_cos_deg(angles.y),
            right,
            up,
        }
    }

    /// The sides of a drop (`0x1006f370`): upright, and along its way in the picture.
    fn along(&self, velocity: Vec3) -> (Vec3, Vec3) {
        let lean = (self.right.dot(velocity) / velocity.z).atan() * 57.297_47;
        let (_, right, up) = angle_vectors_of([(0.0, 1.0), self.yaw, sin_cos_deg(lean)]);
        (right, up)
    }
}

/// `CBaseParticle`, as far as the weather uses it.
#[derive(Debug, Clone, Copy)]
struct Particle {
    kind: Kind,
    origin: Vec3,
    /// Where the last collision test ended.
    prev: Vec3,
    velocity: Vec3,
    /// Pitch and yaw of a ripple, roll of a puff.
    angles: Vec3,
    /// Degrees per 1/30 s, times itself.
    spin: f32,
    size: f32,
    orig_size: f32,
    /// Units per 1/30 s.
    growth: f32,
    brightness: f32,
    orig_brightness: f32,
    /// Brightness lost per 1/30 s; `0.0` fades until `die`, below that there is no fade.
    fade: f32,
    framerate: i32,
    frame: i32,
    created: f32,
    die: f32,
    collides: bool,
    touched: bool,
    /// A flake that swings, and when that changes.
    swings: bool,
    swing_change: f32,
    phase: f32,
    in_pvs: bool,
    next_pvs: f32,
}

impl Particle {
    fn new(kind: Kind, origin: Vec3, size: f32, brightness: f32, now: f32, life: f32) -> Self {
        Self {
            kind,
            origin,
            prev: origin,
            velocity: Vec3::ZERO,
            angles: Vec3::ZERO,
            spin: 0.0,
            size,
            orig_size: size,
            growth: 0.0,
            brightness,
            orig_brightness: brightness,
            fade: -1.0,
            framerate: 0,
            frame: 0,
            created: now,
            die: now + life,
            collides: false,
            touched: false,
            swings: false,
            swing_change: 0.0,
            phase: 0.0,
            in_pvs: false,
            next_pvs: 0.0,
        }
    }

    /// The box the library culls: a fifth of the size to each side.
    fn cull(&self) -> f32 {
        self.size / 5.0
    }

    fn animate(&mut self, now: f32, splash_frames: i32) {
        let last = splash_frames - 1;
        if self.framerate == 0 || last <= 0 {
            return;
        }
        let at = (now - self.created) * self.framerate as f32;
        if at <= last as f32 {
            self.frame = at as i32;
        } else {
            self.die = now;
        }
    }

    fn grow(&mut self, now: f32) {
        if self.growth != 0.0 {
            self.size = self.orig_size + (now - self.created) * self.growth * 30.0;
        }
    }

    fn fade(&mut self, now: f32) {
        if self.fade < -0.5 {
            return;
        }
        let age = now - self.created;
        self.brightness = if self.fade == 0.0 {
            (1.0 - age / (self.die - self.created)) * self.orig_brightness
        } else {
            self.orig_brightness - self.fade * 30.0 * age
        };
        if self.brightness < 1.0 {
            self.die = now;
        }
    }

    fn turn(&mut self, now: f32) {
        if self.spin != 0.0 {
            self.angles.z = self.spin * self.spin.abs() * 30.0 * (now - self.created);
        }
    }

    fn fall(&mut self, dt: f32, gravity: f32) {
        self.origin += self.velocity * dt;
        if self.kind == Kind::Splash {
            self.velocity.z -= dt * gravity * 0.1;
        }
    }

    /// The collision test of the library. The place and the normal of the first touch are for
    /// what the particle does then.
    fn collide(&mut self, now: f32, dt: f32, world: &impl WeatherWorld) -> Option<(Vec3, Vec3)> {
        let mut touch = None;
        // A drop and a splash end in water.
        let ends_in_water = matches!(self.kind, Kind::Drop | Kind::Splash);
        let hit = self
            .collides
            .then(|| world.trace(self.prev, self.origin))
            .filter(|tr| tr.fraction != 1.0);
        if let Some(tr) = hit {
            self.velocity *= 0.6;
            if self.velocity.length() < 10.0 {
                self.collides = false;
                self.velocity = Vec3::ZERO;
                self.spin = 0.0;
            }
            self.origin = self.prev + self.velocity * (dt * tr.fraction);
            if self.kind == Kind::Drop {
                self.die = now;
            } else {
                self.velocity = Vec3::ZERO;
            }
            touch = Some((tr.end, tr.normal));
        } else if ends_in_water && is_water(world.contents(self.origin)) {
            self.die = now;
            touch = Some((self.origin, Vec3::Z));
        }
        self.prev = self.origin;
        touch.filter(|_| !std::mem::replace(&mut self.touched, true))
    }

    fn quad(
        &self,
        now: f32,
        view: &Facing,
        drops: &Facing,
        seen: [bool; 2],
        distance_sq: f32,
    ) -> WeatherQuad {
        let turned = |angles| {
            let (_, right, up) = angle_vectors(angles);
            (right, up)
        };
        let (right, up) = match self.kind {
            // It has not moved yet: the clock stands still.
            Kind::Drop if self.created == now => turned(self.angles),
            Kind::Drop => drops.along(self.velocity),
            Kind::Ripple => turned(self.angles),
            Kind::Splash | Kind::Flake => (view.right, view.up),
            Kind::Puff => turned(view.angles.with_z(self.angles.z)),
        };
        // A drop is forty times as high as it is wide, and stands on its origin.
        let stretch = if self.kind == Kind::Drop { 40.0 } else { 1.0 };
        let bottom_left = self.origin - (right + up) * (self.size * 0.5);
        let (right, up) = (right * self.size, up * (self.size * stretch));
        WeatherQuad {
            sprite: match self.kind {
                Kind::Drop => 0,
                Kind::Splash => SPLASH_SPRITE,
                Kind::Ripple => 2,
                Kind::Puff => 3,
                Kind::Flake => 4,
            },
            frame: self.frame,
            origin: self.origin,
            corners: [
                bottom_left + up,
                bottom_left,
                bottom_left + right,
                bottom_left + right + up,
            ],
            shade: match self.kind {
                Kind::Drop => Some(1.0),
                Kind::Splash | Kind::Ripple => None,
                Kind::Puff | Kind::Flake => Some(128.0 / 255.0),
            },
            brightness: self.brightness.clamp(0.0, 255.0),
            additive: !matches!(self.kind, Kind::Drop | Kind::Puff),
            seen,
            distance_sq,
        }
    }
}

/// `CONTENTS_WATER` and the six currents.
fn is_water(contents: i32) -> bool {
    contents == -3 || (-14..=-9).contains(&contents)
}

/// The wind (`0x10070a80`): every 15 to 30 seconds it takes another strength at once and turns
/// to another side slowly.
#[derive(Debug, Clone, Copy, Default)]
struct Wind {
    current: Vec3,
    speed: f32,
    yaw: f32,
    next: f32,
}

impl Wind {
    fn step(&mut self, now: f32, dt: f32, rng: &mut FxRandom) {
        if now >= self.next {
            let x = rng.float(-80.0, 80.0);
            let to = Vec3::new(x, rng.float(-80.0, 80.0), 0.0);
            self.next = now + rng.float(15.0, 30.0);
            self.speed = to.length();
            #[expect(clippy::approx_constant, reason = "the number of the original")]
            let yaw = (f64::from(to.y).atan2(f64::from(to.x)) * 180.0 / 3.1415).trunc() as f32;
            self.yaw = if yaw < 0.0 { yaw + 360.0 } else { yaw };
        }
        let mut yaw = yaw_of(self.current);
        if yaw != self.yaw {
            let mut left = self.yaw - yaw;
            if left <= -180.0 {
                left += 360.0;
            } else if left >= 180.0 {
                left -= 360.0;
            }
            let most = dt * 0.5 * 10.0;
            yaw = (yaw + left.clamp(-most, most)).rem_euclid(360.0);
        }
        self.current = angle_vectors(Vec3::new(0.0, yaw, 0.0)).0 * self.speed;
    }
}

/// `VectorAngles`, the yaw alone.
fn yaw_of(v: Vec3) -> f32 {
    if v.x == 0.0 && v.y == 0.0 {
        0.0
    } else {
        v.y.atan2(v.x).to_degrees().rem_euclid(360.0)
    }
}

/// `VectorAngles` (`0x1006a990`).
fn vector_angles(v: Vec3) -> Vec3 {
    let pitch = if v.x == 0.0 && v.y == 0.0 {
        if v.z <= 0.0 { 270.0 } else { 90.0 }
    } else {
        v.z.atan2(v.truncate().length())
            .to_degrees()
            .rem_euclid(360.0)
    };
    Vec3::new(pitch, yaw_of(v), 0.0)
}

/// All weather around the player.
#[derive(Debug, Clone, Default)]
pub struct Weather {
    particles: Vec<Particle>,
    quads: Vec<WeatherQuad>,
    wind: Option<Wind>,
    next_drop: f32,
    /// The time of the last frame.
    last: Option<f32>,
    /// The angles of the view when the drops last moved.
    drop_angles: Vec3,
}

impl Weather {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// What the last [`Self::step`] shows in a picture, the far ones first.
    pub fn quads(&self) -> &[WeatherQuad] {
        &self.quads
    }

    /// One drawn frame: the particles there are move and are listed for drawing, then new ones
    /// fall. Those are first drawn in the next frame.
    pub fn step(&mut self, frame: &WeatherFrame, rng: &mut FxRandom, world: &impl WeatherWorld) {
        // `GetClientTime` is single precision.
        let now = frame.now as f32;
        // A clock that went back belongs to another game.
        if self.last.is_some_and(|last| now < last) {
            self.clear();
        }
        let dt = now - self.last.unwrap_or(now);
        let paused = self.last == Some(now);
        self.move_particles(frame, now, dt, paused, rng, world);

        let wind = self.wind.get_or_insert_with(|| {
            let x = rng.float(-80.0, 80.0);
            Wind {
                current: Vec3::new(x, rng.float(-80.0, 80.0), 0.0),
                ..Wind::default()
            }
        });
        wind.step(now, dt, rng);
        let wind = wind.current;
        if now >= self.next_drop {
            match frame.weather {
                RAIN => self.rain(frame, now, wind, rng, world),
                SNOW => self.snow(frame, now, wind, rng, world),
                _ => {}
            }
        }
        self.last = Some(now);
    }

    fn move_particles(
        &mut self,
        frame: &WeatherFrame,
        now: f32,
        dt: f32,
        paused: bool,
        rng: &mut FxRandom,
        world: &impl WeatherWorld,
    ) {
        self.quads.clear();
        if !paused {
            self.drop_angles = frame.view_angles;
        }
        let view = Facing::new(frame.view_angles);
        let drops = Facing::new(self.drop_angles);
        let mut born = Vec::new();
        let quads = &mut self.quads;
        self.particles.retain_mut(|p| {
            if now >= p.next_pvs {
                let half = Vec3::splat(p.cull());
                p.in_pvs = world.box_in_pvs(p.origin - half, p.origin + half);
                p.next_pvs = now + PVS_INTERVAL;
            }
            let distance_sq = (frame.player - p.origin).length_squared();
            let seen = if p.in_pvs {
                world.seen(p.origin, p.cull(), p.kind.is_ball())
            } else {
                [false; 2]
            };
            if !paused {
                think(p, frame, now, dt, rng, world, &mut born);
            }
            if seen.contains(&true) && p.die != now {
                quads.push(p.quad(now, &view, &drops, seen, distance_sq));
            }
            p.die > now
        });
        quads.sort_by(|a, b| b.distance_sq.total_cmp(&a.distance_sq));
        self.particles.append(&mut born);
    }

    /// The places of the frame new weather falls from: `reach` units to the sides, 100 to 300
    /// above the middle, and only under the sky.
    fn places(
        frame: &WeatherFrame,
        reach: f32,
        rng: &mut FxRandom,
        world: &impl WeatherWorld,
        mut fall: impl FnMut(Vec3, &mut FxRandom),
    ) {
        let from = frame.watched.unwrap_or(frame.player) + Vec3::Z * ABOVE_PLAYER + frame.velocity;
        let tries = (frame.strength.min(3.0) * TRIES).ceil().max(0.0) as u32;
        for _ in 0..tries {
            let mut x = rng.float(0.0, reach);
            if rng.long(0, 5) < 3 {
                x = -x;
            }
            let y = rng.float(-reach, reach);
            let at = from + Vec3::new(x, y, rng.float(100.0, 300.0));
            if under_sky(world, at) {
                fall(at, rng);
            }
        }
    }

    /// `0x100701f0`
    fn rain(
        &mut self,
        frame: &WeatherFrame,
        now: f32,
        wind: Vec3,
        rng: &mut FxRandom,
        world: &impl WeatherWorld,
    ) {
        self.next_drop = now + RAIN_INTERVAL;
        let mut drops = 0;
        let particles = &mut self.particles;
        Self::places(frame, 400.0, rng, world, |at, rng| {
            let mut drop = Particle::new(Kind::Drop, at, 2.0, 1.0, now, 1.0);
            drop.velocity = Vec3::new(
                rng.float(1.0, 2.0) * wind.x,
                rng.float(1.0, 2.0) * wind.y,
                rng.float(-1800.0, -500.0),
            );
            drop.collides = true;
            particles.push(drop);

            if drops == DROPS_PER_PUFF {
                drops = 0;
                let low = at.with_z(frame.player.z);
                if world.box_in_pvs(low, low) && under_sky(world, low) {
                    let ground = world.trace(low, low.with_z(-SKY)).end;
                    particles.push(puff(ground, now, wind, rng));
                }
            }
            drops += 1;
        });
    }

    /// `0x10070790`, `0x1006ebb0`
    fn snow(
        &mut self,
        frame: &WeatherFrame,
        now: f32,
        wind: Vec3,
        rng: &mut FxRandom,
        world: &impl WeatherWorld,
    ) {
        self.next_drop = now + SNOW_INTERVAL;
        let particles = &mut self.particles;
        Self::places(frame, 300.0, rng, world, |at, rng| {
            let mut flake = Particle::new(Kind::Flake, at, rng.float(2.0, 2.5), 1.0, now, 3.0);
            flake.velocity = Vec3::new(
                wind.x / rng.float(1.0, 2.0),
                wind.y / rng.float(1.0, 2.0),
                rng.float(-200.0, -100.0),
            );
            match rng.float(0.0, 1.0) {
                r if r < 0.1 => {
                    flake.velocity.x *= 0.5;
                    flake.velocity.y *= 0.5;
                }
                r if r < 0.2 => flake.velocity.z = -65.0,
                r if r < 0.3 => flake.velocity.z = -75.0,
                _ => {}
            }
            flake.collides = true;
            flake.swings = rng.long(0, 1) != 0;
            flake.swing_change = now + rng.long(2, 4) as f32;
            // The original takes the address of the flake.
            flake.phase = rng.float(0.0, std::f32::consts::TAU);
            particles.push(flake);
        });
    }
}

/// A place in the rock below a sky is one as well: the picture box of the sky face reaches there.
/// What starts in it does not move, and is in no leaf that shows.
fn under_sky(world: &impl WeatherWorld, at: Vec3) -> bool {
    let sky = at.with_z(SKY);
    world.sky(world.trace(at, sky).end, sky)
}

/// `CPartWind` (`0x1006ee60`)
fn puff(ground: Vec3, now: f32, wind: Vec3, rng: &mut FxRandom) -> Particle {
    let at = ground + Vec3::Z * 10.0;
    let mut puff = Particle::new(Kind::Puff, at, rng.float(50.0, 75.0), 1.0, now, 6.0);
    puff.velocity = Vec3::new(
        wind.x / rng.float(1.0, 2.0),
        wind.y / rng.float(1.0, 2.0),
        0.0,
    );
    if rng.float(0.0, 1.0) < 0.1 {
        puff.velocity *= 0.5;
    }
    puff.spin = rng.float(-1.0, 1.0);
    puff.growth = 0.4;
    puff.collides = true;
    puff
}

/// The `Think` of each class.
fn think(
    p: &mut Particle,
    frame: &WeatherFrame,
    now: f32,
    dt: f32,
    rng: &mut FxRandom,
    world: &impl WeatherWorld,
    born: &mut Vec<Particle>,
) {
    let age = now - p.created;
    match p.kind {
        // `0x1006f370`
        Kind::Drop => {
            if p.brightness < 155.0 {
                p.brightness += 6.5;
            }
        }
        // `0x1006f5e0`
        Kind::Puff => {
            if p.die - now > 3.0 {
                if p.brightness < 105.0 {
                    p.brightness += age * 5.0 + 4.0;
                }
            } else {
                if p.brightness > 0.0 {
                    p.brightness -= age * 0.4;
                }
                if p.brightness < 0.0 {
                    p.brightness = 0.0;
                    p.die = now;
                }
            }
        }
        // `0x1006f440`
        Kind::Flake => {
            if p.brightness < 130.0 && !p.touched {
                p.brightness += 4.5;
            }
            p.fade(now);
            if now >= p.swing_change {
                p.swings = !p.swings;
                p.swing_change = now + rng.long(2, 4) as f32;
            }
            p.fall(dt, frame.gravity);
            if p.swings && !p.touched {
                p.origin.x += 0.6 * (5.0 * now + p.phase).sin();
            }
            if p.collide(now, dt, world).is_some() {
                // `0x1006fae0`: it melts where it lies.
                p.velocity = Vec3::ZERO;
                p.orig_brightness = p.brightness;
                p.fade = 0.0;
                p.created = now;
                p.die = now + 0.5;
            }
            return;
        }
        Kind::Splash | Kind::Ripple => {}
    }
    p.animate(now, frame.splash_frames);
    p.grow(now);
    p.fade(now);
    p.turn(now);
    p.fall(dt, frame.gravity);
    let touch = p.collide(now, dt, world);
    if let (Kind::Drop, Some((_, normal))) = (p.kind, touch) {
        born.push(drop_end(p.origin, normal, now, rng, world));
    }
}

/// What a drop leaves at `at` (`0x1006f690`): a splash, or a ring where there is water.
fn drop_end(
    at: Vec3,
    normal: Vec3,
    now: f32,
    rng: &mut FxRandom,
    world: &impl WeatherWorld,
) -> Particle {
    let (mut above, below) = (at + Vec3::Z * 32.0, at - Vec3::Z * 16.0);
    let mut end = world.trace(above, below).end;
    if world.contents(end) == world.contents(above) {
        let size = rng.long(20, 25) as f32;
        let mut splash = Particle::new(Kind::Splash, at + normal, size, 125.0, now, 0.3);
        splash.framerate = rng.long(30, 45);
        return splash;
    }
    while (end - above).length() > 4.0 {
        let middle = above + (end - above) * 0.5;
        if world.contents(middle) == world.contents(above) {
            above = middle;
        } else {
            end = middle;
        }
    }
    let mut ring = Particle::new(Kind::Ripple, above, 15.0, 110.0, now, 2.0);
    ring.angles = vector_angles(Vec3::new(normal.x, normal.y, -normal.z));
    ring.fade = 2.0;
    ring.growth = 1.0;
    ring
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ground at 0 with a pool (surface at 32) for `y > 0`, under a sky at 1000 for `x > 0` and
    /// under a roof at 500 elsewhere.
    struct Yard;

    impl WeatherWorld for Yard {
        fn trace(&self, from: Vec3, to: Vec3) -> WeatherTrace {
            let top = if from.x > 0.0 { 1000.0 } else { 500.0 };
            let (z, normal) = if to.z < 0.0 {
                (0.0, Vec3::Z)
            } else if to.z > top {
                (top, Vec3::NEG_Z)
            } else {
                return WeatherTrace {
                    fraction: 1.0,
                    end: to,
                    normal: Vec3::ZERO,
                };
            };
            let fraction = (z - from.z) / (to.z - from.z);
            WeatherTrace {
                fraction,
                end: from + (to - from) * fraction,
                normal,
            }
        }

        fn sky(&self, from: Vec3, _: Vec3) -> bool {
            from.x > 0.0 && from.z == 1000.0
        }

        fn contents(&self, at: Vec3) -> i32 {
            if at.y > 0.0 && at.z < 32.0 { -3 } else { -1 }
        }

        fn box_in_pvs(&self, _: Vec3, _: Vec3) -> bool {
            true
        }

        fn seen(&self, _: Vec3, _: f32, _: bool) -> [bool; 2] {
            [true, false]
        }
    }

    fn frame(now: f64, weather: u8, player: Vec3) -> WeatherFrame {
        WeatherFrame {
            now,
            weather,
            strength: 1.0,
            player,
            velocity: Vec3::ZERO,
            watched: None,
            view_angles: Vec3::ZERO,
            gravity: 800.0,
            splash_frames: 14,
        }
    }

    fn of(w: &Weather, kind: Kind) -> Vec<Particle> {
        let all = w.particles.iter().copied();
        all.filter(|p| p.kind == kind).collect()
    }

    /// Steps of 1/100 s from 10 s on.
    fn run(w: &mut Weather, rng: &mut FxRandom, from: u32, steps: u32, weather: u8, at: Vec3) {
        for i in from..from + steps {
            let now = 10.0 + f64::from(i) * 0.01;
            w.step(&frame(now, weather, at), rng, &Yard);
        }
    }

    const DRY: Vec3 = Vec3::new(5000.0, -5000.0, 36.0);
    const POOL: Vec3 = Vec3::new(5000.0, 5000.0, 68.0);

    #[test]
    fn rain_falls_around_the_player_every_300_ms_and_only_under_the_sky() {
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(5));
        run(&mut w, &mut rng, 0, 1, RAIN, DRY);
        let drops = of(&w, Kind::Drop);
        assert_eq!(drops.len(), 150);
        assert!(w.quads().is_empty(), "drawn from the next frame on");
        for d in &drops {
            let from = d.origin - DRY;
            assert!(from.x.abs() <= 400.0 && from.y.abs() <= 400.0, "{from}");
            assert!((136.0..=336.0).contains(&from.z), "{from}");
            assert!((-1800.0..=-500.0).contains(&d.velocity.z));
        }
        // The 16th drop brings the first puff, then every 15th one.
        assert_eq!(of(&w, Kind::Puff).len(), 9);

        run(&mut w, &mut rng, 1, 1, RAIN, DRY);
        assert_eq!(of(&w, Kind::Drop).len(), 150);
        assert_eq!(w.quads().len(), 159);
        assert!(
            w.quads()
                .windows(2)
                .all(|q| q[0].distance_sq >= q[1].distance_sq)
        );

        let mut w = Weather::default();
        run(&mut w, &mut rng, 0, 40, RAIN, Vec3::new(-5000.0, 0.0, 36.0));
        assert!(w.particles.is_empty(), "under the roof");
        run(&mut w, &mut rng, 40, 40, 0, DRY);
        assert!(w.particles.is_empty(), "no weather on this map");
    }

    #[test]
    fn weather_falls_ahead_of_a_running_player_and_around_the_watched_one() {
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(5));
        let mut f = frame(10.0, RAIN, DRY);
        f.velocity = Vec3::new(1000.0, 0.0, 0.0);
        w.step(&f, &mut rng, &Yard);
        for d in of(&w, Kind::Drop) {
            assert!((600.0..=1400.0).contains(&(d.origin.x - DRY.x)));
        }
        let mut w = Weather::default();
        f.velocity = Vec3::ZERO;
        f.watched = Some(DRY + Vec3::X * 3000.0);
        w.step(&f, &mut rng, &Yard);
        for d in of(&w, Kind::Drop) {
            assert!((2600.0..=3400.0).contains(&(d.origin.x - DRY.x)));
        }
    }

    #[test]
    fn a_drop_ends_in_a_splash_on_the_ground_and_in_a_ring_on_water() {
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(9));
        run(&mut w, &mut rng, 0, 30, RAIN, DRY);
        let splashes = of(&w, Kind::Splash);
        assert!(!splashes.is_empty() && of(&w, Kind::Ripple).is_empty());
        for s in &splashes {
            assert!((20.0..=25.0).contains(&s.size) && s.brightness == 125.0);
            assert!((30..=45).contains(&s.framerate) && (0..=13).contains(&s.frame));
            // One unit off the ground, plus the slower last step of the drop.
            assert!((-3.0..=10.0).contains(&s.origin.z), "{}", s.origin.z);
        }
        run(&mut w, &mut rng, 30, 200, 0, DRY);
        assert!(of(&w, Kind::Splash).is_empty() && of(&w, Kind::Drop).is_empty());

        let mut w = Weather::default();
        run(&mut w, &mut rng, 0, 30, RAIN, POOL);
        let rings = of(&w, Kind::Ripple);
        assert!(!rings.is_empty() && of(&w, Kind::Splash).is_empty());
        for r in &rings {
            assert!((32.0..=36.0).contains(&r.origin.z), "{}", r.origin.z);
            assert_eq!(r.angles, Vec3::new(270.0, 0.0, 0.0));
        }
        let ring = w.quads().iter().find(|q| q.sprite == 2).unwrap();
        assert!(ring.additive && ring.shade.is_none());
        let z = ring.origin.z;
        assert!(ring.corners.iter().all(|c| (c.z - z).abs() < 1e-3), "flat");
    }

    /// The high side of a drop points back along its way.
    #[test]
    fn a_drop_stands_along_its_fall_and_gets_brighter_every_frame() {
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(2));
        let mut drop = Particle::new(Kind::Drop, DRY + Vec3::Z * 900.0, 2.0, 1.0, 10.0, 1.0);
        drop.velocity = Vec3::new(0.0, -300.0, -600.0);
        w.particles.push(drop);
        w.last = Some(10.0);
        w.step(&frame(10.01, 0, DRY), &mut rng, &Yard);
        let q = w.quads()[0];
        assert_eq!((q.brightness, q.shade, q.additive), (7.5, Some(1.0), false));
        let side = q.corners[0] - q.corners[1];
        assert!((side.length() - 80.0).abs() < 1e-3);
        let back = Vec3::new(0.0, 300.0, 600.0).normalize();
        assert!((side.normalize() - back).length() < 1e-4, "{side}");
        assert!(((q.corners[2] - q.corners[1]).length() - 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_puff_grows_comes_up_and_goes_within_its_six_seconds() {
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(4));
        let mut p = puff(DRY.with_z(0.0), 10.0, Vec3::new(40.0, 0.0, 0.0), &mut rng);
        let size = p.orig_size;
        assert_eq!(p.origin.z, 10.0);
        assert!((10.0..=40.0).contains(&p.velocity.x));
        p.spin = -0.5;
        w.particles.push(p);
        w.last = Some(10.0);
        run(&mut w, &mut rng, 1, 200, 0, DRY);
        let q = w.quads()[0];
        assert!((105.0..119.0).contains(&q.brightness), "{}", q.brightness);
        assert_eq!((q.shade, q.additive), (Some(128.0 / 255.0), false));
        let p = w.particles[0];
        assert!((p.size - size - 24.0).abs() < 0.01, "{}", p.size - size);
        assert!((p.angles.z + 0.25 * 60.0).abs() < 0.01, "{}", p.angles.z);
        run(&mut w, &mut rng, 201, 400, 0, DRY);
        assert!(w.particles.is_empty() && w.quads().is_empty());
    }

    #[test]
    fn a_puff_stops_at_the_first_wall() {
        struct Wall;
        impl WeatherWorld for Wall {
            fn trace(&self, _: Vec3, to: Vec3) -> WeatherTrace {
                WeatherTrace {
                    fraction: if to.x > 50.0 { 0.5 } else { 1.0 },
                    end: to,
                    normal: Vec3::NEG_X,
                }
            }
            fn sky(&self, _: Vec3, _: Vec3) -> bool {
                false
            }
            fn contents(&self, _: Vec3) -> i32 {
                -1
            }
            fn box_in_pvs(&self, _: Vec3, _: Vec3) -> bool {
                false
            }
            fn seen(&self, _: Vec3, _: f32, _: bool) -> [bool; 2] {
                [true; 2]
            }
        }
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(4));
        let mut p = puff(Vec3::ZERO, 10.0, Vec3::ZERO, &mut rng);
        p.velocity.x = 100.0;
        w.particles.push(p);
        w.last = Some(10.0);
        for i in 1..=100 {
            let f = frame(10.0 + f64::from(i) * 0.01, 0, DRY);
            w.step(&f, &mut rng, &Wall);
        }
        assert_eq!(w.particles[0].velocity, Vec3::ZERO);
        assert!((49.0..=50.4).contains(&w.particles[0].origin.x));
        assert!(w.quads().is_empty(), "not in the PVS");
    }

    #[test]
    fn snow_falls_every_700_ms_and_melts_in_half_a_second() {
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(8));
        let low = DRY.with_z(-80.0);
        run(&mut w, &mut rng, 0, 1, SNOW, low);
        let flakes = of(&w, Kind::Flake);
        assert_eq!((flakes.len(), w.particles.len()), (150, 150));
        for p in &flakes {
            assert!((2.0..=2.5).contains(&p.size));
            assert!((-200.0..=-65.0).contains(&p.velocity.z));
            assert!((p.origin - low).truncate().abs().max_element() <= 300.0);
        }
        run(&mut w, &mut rng, 1, 69, SNOW, low);
        let first = |w: &Weather| {
            w.particles
                .iter()
                .filter(|p| p.phase == flakes[0].phase)
                .count()
        };
        assert!(first(&w) <= 1);
        run(&mut w, &mut rng, 70, 2, SNOW, low);
        assert!(w.particles.len() > 150);

        // On the ground it stays where it is and fades.
        let mut w = Weather::default();
        let mut flake = Particle::new(Kind::Flake, DRY.with_z(1.0), 2.0, 100.0, 10.0, 3.0);
        flake.velocity.z = -150.0;
        flake.collides = true;
        flake.swing_change = 100.0;
        w.particles.push(flake);
        w.last = Some(10.0);
        run(&mut w, &mut rng, 1, 1, 0, DRY);
        let lies = w.particles[0];
        assert!(lies.touched && lies.velocity == Vec3::ZERO);
        assert_eq!(lies.orig_brightness, 104.5);
        run(&mut w, &mut rng, 2, 25, 0, DRY);
        assert!((w.particles[0].brightness - 52.25).abs() < 0.1);
        assert_eq!(w.particles[0].origin, lies.origin);
        run(&mut w, &mut rng, 27, 30, 0, DRY);
        assert!(w.particles.is_empty());
    }

    #[test]
    fn the_wind_turns_five_degrees_a_second_and_takes_its_strength_at_once() {
        let mut rng = FxRandom::new(6);
        let mut wind = Wind {
            current: Vec3::new(10.0, 0.0, 0.0),
            speed: 10.0,
            yaw: 350.0,
            next: 1000.0,
        };
        wind.step(1.0, 1.0, &mut rng);
        assert!((yaw_of(wind.current) - 355.0).abs() < 1e-3, "the short way");
        wind.step(2.0, 1.0, &mut rng);
        wind.step(3.0, 1.0, &mut rng);
        assert!((yaw_of(wind.current) - 350.0).abs() < 1e-3);
        wind.step(1000.0, 0.0, &mut rng);
        assert!((1015.0..=1030.0).contains(&wind.next));
        assert!(wind.speed <= 80.0 * 1.4143 && wind.yaw == wind.yaw.trunc());
        assert!((wind.current.length() - wind.speed).abs() < 1e-3);
        assert!((yaw_of(wind.current) - 350.0).abs() < 1e-3);
    }

    /// The same frame twice (a stopped clock, or the second picture) moves nothing.
    #[test]
    fn splashes_rings_and_puffs_are_balls_drops_and_flakes_are_boxes() {
        for (kind, ball) in [
            (Kind::Drop, false),
            (Kind::Flake, false),
            (Kind::Splash, true),
            (Kind::Ripple, true),
            (Kind::Puff, true),
        ] {
            assert_eq!(kind.is_ball(), ball, "{kind:?}");
        }
    }

    #[test]
    fn a_ball_leaves_the_picture_before_its_box() {
        // Along +X with 45 degrees to the left: the plane there is X = Y.
        let seen = |at: Vec3, radius: f32| {
            let half = Vec3::splat(radius);
            let planes =
                crate::camera::SidePlanes::new(Vec3::ZERO, Vec3::ZERO, 90.0, 4.0 / 3.0, false);
            (
                planes.show_ball(at, radius),
                planes.show_box(at - half, at + half),
            )
        };
        let beside = |off: f32| Vec3::new(100.0, 100.0 + off * std::f32::consts::SQRT_2, 0.0);
        assert_eq!(seen(beside(4.9), 5.0), (true, true));
        assert_eq!(seen(beside(5.1), 5.0), (false, true));
        assert_eq!(seen(beside(7.2), 5.0), (false, false));
        assert_eq!(seen(Vec3::X * -100.0, 5.0), (false, false));
    }

    #[test]
    fn a_stopped_clock_stops_the_weather() {
        let (mut w, mut rng) = (Weather::default(), FxRandom::new(5));
        run(&mut w, &mut rng, 0, 20, RAIN, DRY);
        let before: Vec<Vec3> = w.particles.iter().map(|p| p.origin).collect();
        run(&mut w, &mut rng, 19, 1, RAIN, DRY);
        let after: Vec<Vec3> = w.particles.iter().map(|p| p.origin).collect();
        assert_eq!(before, after);
        w.step(&frame(1.0, 0, DRY), &mut rng, &Yard);
        assert!(w.particles.is_empty(), "the clock of another game");
    }
}
