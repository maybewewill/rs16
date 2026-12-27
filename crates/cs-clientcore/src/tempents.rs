//! Temporary entities: the pool, the spawn recipes behind each `TE_*` the server sends, the
//! per-frame update, and the render list the shell draws.
//!
//! Ported from Xash3D FWGS `engine/client/cl_tent.c` (GPL-3.0-or-later), read 2026-11-23:
//! - the pool and its two priorities: `CL_TempEntAlloc`, `CL_TempEntAllocHigh`,
//!   `CL_FreeLowPriorityTempEnt`, `CL_PrepareTEnt` (defaults of a fresh entry);
//! - the recipes `R_DefaultSprite`, `R_Sprite_Explode`, `R_Sprite_Smoke`, `R_TempSprite`,
//!   `R_SparkShower`, `R_BloodSprite`, `R_BreakModel`, `R_TempModel`, `R_Explosion`;
//! - the dispatch of `CL_ParseTempEntity`, with the wire layouts read by
//!   `cs_proto48::tempent::TempEffect`;
//!
//! The recipes' numbers and the per-frame update follow the behaviour of build 10210: `hw.dll`
//! `0x101b1f70`..`0x101b4660` and `HUD_TempEntUpdate` (`client.dll` `0x10048c90`).
//!
//! Decals, dynamic lights, beams and particle bursts are not entities of the pool: they leave as
//! [`RenderEffect`]s for the shell. Sprites and models need a frame count and a trace against
//! the world, which the core does not have; [`FxWorld`] is where the shell provides them.

use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};

use cs_proto48::event::EventArgs;
use cs_proto48::tempent::TempEffect;
use glam::Vec3;

use crate::precache::PrecacheTables;
use crate::sound::{PITCH_NORM, SoundCommand, SoundQueue, SoundStart, chan};

/// The size of the pool (`GI->max_tents`; 500 is the default of Xash3D's game info,
/// assumption).
pub const MAX_TEMP_ENTITIES: usize = 500;

/// Lifetime of a fresh entry (`CL_PrepareTEnt`: `die = cl.time + 0.75f`).
pub const DEFAULT_LIFE: f64 = 0.75;

/// The `FTENT_*` flags (`common/const.h`, the engine's public numbering).
pub mod ftent {
    pub const NONE: u32 = 0;
    pub const SINEWAVE: u32 = 0x0000_0001;
    pub const GRAVITY: u32 = 0x0000_0002;
    pub const ROTATE: u32 = 0x0000_0004;
    pub const SLOWGRAVITY: u32 = 0x0000_0008;
    pub const SMOKETRAIL: u32 = 0x0000_0010;
    pub const COLLIDEWORLD: u32 = 0x0000_0020;
    pub const FLICKER: u32 = 0x0000_0040;
    pub const FADEOUT: u32 = 0x0000_0080;
    pub const SPRANIMATE: u32 = 0x0000_0100;
    pub const HITSOUND: u32 = 0x0000_0200;
    pub const SPIRAL: u32 = 0x0000_0400;
    pub const SPRCYCLE: u32 = 0x0000_0800;
    pub const COLLIDEALL: u32 = 0x0000_1000;
    pub const PERSIST: u32 = 0x0000_2000;
    pub const COLLIDEKILL: u32 = 0x0000_4000;
    pub const PLYRATTACHMENT: u32 = 0x0000_8000;
    pub const SPRANIMATELOOP: u32 = 0x0001_0000;
    pub const SPARKSHOWER: u32 = 0x0002_0000;
    pub const NOMODEL: u32 = 0x0004_0000;
    pub const CLIENTCUSTOM: u32 = 0x0008_0000;
    /// `HUD_TempEntUpdate` treats an entry with this bit as a special one: its animation wraps
    /// for ever and a bounce keeps its angles.
    pub const SPECIAL: u32 = 0x0010_0000;
    /// No collision and no gravity whatever the other bits say.
    pub const NOPHYSICS: u32 = 0x0020_0000;
}

/// `BOUNCE_*` / `BREAK_*` (`common/const.h`): what a tempent sounds like when it hits the world.
pub mod bounce {
    pub const NONE: u8 = 0;
    pub const GLASS: u8 = 0x01;
    pub const METAL: u8 = 0x02;
    pub const FLESH: u8 = 0x04;
    pub const WOOD: u8 = 0x08;
    pub const SMOKE: u8 = 0x10;
    pub const TRANS: u8 = 0x20;
    pub const CONCRETE: u8 = 0x40;
    pub const TYPEMASK: u8 = 0x4F;
    pub const SHRAP: u8 = 0x10;
    pub const SHELL: u8 = 0x20;
    pub const SHOTSHELL: u8 = 0x80;
}

/// `TE_BOUNCE_*`: the sound type an ejected shell asks `R_TempModel` for.
pub mod te_bounce {
    pub const NULL: u8 = 0;
    pub const SHELL: u8 = 1;
    pub const SHOTSHELL: u8 = 2;
}

/// `TE_EXPLFLAG_*` bits the proto crate does not name.
pub mod explflag {
    pub use cs_proto48::tempent::explflag::*;
    pub const DRAWALPHA: u8 = 16;
    pub const ROTATE: u8 = 32;
}

/// `kRender*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderMode {
    #[default]
    Normal,
    TransColor,
    TransTexture,
    Glow,
    TransAlpha,
    TransAdd,
}

/// `kRenderFx*` values the recipes use.
pub mod renderfx {
    pub const NONE: u8 = 0;
    /// `kRenderFxFadeSlow`.
    pub const FADE_SLOW: u8 = 5;
    pub const NO_DISSIPATION: u8 = 14;
    pub const CLAMP_MIN_SCALE: u8 = 20;
}

/// The model of a temp entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelRef {
    /// No model (`FTENT_NOMODEL`): a point that moves, a spark.
    #[default]
    None,
    /// An index of the model precache table: the server named it in the message.
    Precached(u16),
    /// A file the client loads by itself (`CL_LoadClientSprites`, the shell models).
    Client(&'static str),
}

/// The glow of an entity with `EF_LIGHT`.
pub const ROCKET_FLARE_SPRITE: &str = "sprites/animglow01.spr";

/// The sprites the engine loads for its own effects (`cl_default_sprites`).
pub const CLIENT_SPRITES: [&str; 7] = [
    "sprites/muzzleflash1.spr",
    "sprites/muzzleflash2.spr",
    "sprites/muzzleflash3.spr",
    "sprites/dot.spr",
    ROCKET_FLARE_SPRITE,
    "sprites/richo1.spr",
    "sprites/shellchrome.spr",
];

/// A result of tracing a short move against the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxTrace {
    /// How much of the move was free, 0.0 to 1.0.
    pub fraction: f32,
    pub end: Vec3,
    /// The normal of the plane that was hit.
    pub normal: Vec3,
}

/// What temp entities need to know about the world and the loaded models. The core has neither
/// the map nor the model files; the shell implements this, or passes [`NoWorld`].
pub trait FxWorld {
    /// The frame count of a sprite, or the body count of a studio model (`model->numframes`).
    fn frame_count(&self, _model: &ModelRef) -> u32 {
        1
    }

    /// The first thing a point travelling from `from` to `to` hits, or `None` if it is free.
    fn trace_line(&self, _from: Vec3, _to: Vec3) -> Option<FxTrace> {
        None
    }

    /// Whether the model is a sprite: a random piece of it is a frame, not a body.
    fn is_sprite(&self, _model: &ModelRef) -> bool {
        false
    }

    /// Where an entity stands (`GetEntityByIndex()->origin`), for the entries attached to it.
    fn entity_origin(&self, _entity: u16) -> Option<Vec3> {
        None
    }

    /// The corners the engine gives a brush model (`model->mins`, `maxs`).
    fn brush_bounds(&self, _model: &ModelRef) -> Option<(Vec3, Vec3)> {
        None
    }

    /// The brush entity a `TE_FIZZ` names.
    fn fizz_source(&self, _entity: u16) -> Option<FizzSource> {
        None
    }

    /// Whether the point is inside solid world (`PM_CL_PointContents == CONTENTS_SOLID`).
    fn point_solid(&self, _point: Vec3) -> bool {
        false
    }

    /// Whether the box of the model at `origin` reaches a leaf the last picture could see
    /// (`hw.dll` `0x101ad3a0`).
    fn in_view(&self, _model: &ModelRef, _origin: Vec3) -> bool {
        true
    }
}

/// What the bubbles of a `TE_FIZZ` take from its entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FizzSource {
    /// The corners of its brush model.
    pub mins: Vec3,
    pub maxs: Vec3,
    pub yaw: f32,
    /// The speed of the current, hidden in the render colour: high byte, low byte, and whether it
    /// runs backwards.
    pub color: [u8; 3],
}

/// A world with nothing in it: no collisions, one frame per model.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoWorld;

impl FxWorld for NoWorld {}

/// The pseudo random numbers of the effects: xorshift64*, seeded, so a test replays exactly.
/// Xash3D uses its own generator (`COM_RandomLong`); effects do not depend on the sequence.
#[derive(Debug, Clone)]
pub struct FxRandom(u64);

impl FxRandom {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    /// An integer in `low..=high`; `low` when the range is empty (`COM_RandomLong`).
    pub fn long(&mut self, low: i32, high: i32) -> i32 {
        if high <= low {
            return low;
        }
        let span = (i64::from(high) - i64::from(low) + 1) as u64;
        low + (u64::from(self.next_u32()) % span) as i32
    }

    /// A float in `low..high` (`COM_RandomFloat`; the bounds may come in either order).
    pub fn float(&mut self, low: f32, high: f32) -> f32 {
        let t = self.next_u32() as f32 / (u32::MAX as f32 + 1.0);
        low + (high - low) * t
    }
}

impl Default for FxRandom {
    fn default() -> Self {
        Self::new(0x9E37_79B9_7F4A_7C15)
    }
}

/// A seed no other start of the program has. The original takes the clock when it starts (hw.dll
/// `0x101e7870`), so its grass, puffs and sparks never fall the same way twice; [`FxRandom`] alone
/// starts from a fixed number, for the tests. In a browser this has no source of its own: the page
/// brings the seed.
pub fn fresh_seed() -> u64 {
    RandomState::new().hash_one(0x5EED_u16)
}

/// `TENTPRIORITY_*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Low,
    High,
}

/// The dead bodies a new round removes (client.dll `0x101098b8` has room for 64).
const MAX_ROUND_CORPSES: usize = 64;

/// What makes an entry the body of a dead player (client.dll `0x100012a0`).
#[derive(Debug, Clone, PartialEq)]
pub struct Corpse {
    /// The model as the message names it: `leet`, or a whole path.
    pub model: String,
    /// The file the shell chose for it when it came.
    pub path: Option<String>,
    /// 1 Terrorist, 2 Counter-Terrorist.
    pub team: u8,
    /// The slot of the player, from 1.
    pub player_id: u8,
    pub sequence: i32,
    /// Client time the animation of the death began.
    pub animtime: f64,
    /// The time of the HUD plus `cl_corpsestay` when it came.
    pub stay_until: f64,
}

/// One entry of the pool (`TEMPENTITY`). The fields Xash3D keeps in `baseline` as scratch are
/// named here: `velocity` is `baseline.origin`, `angular_velocity` is `baseline.angles`.
#[derive(Debug, Clone, PartialEq)]
pub struct TempEnt {
    pub flags: u32,
    pub priority: Priority,
    /// Priority: [`Priority::High`] survives when the pool is full.
    pub born: f64,
    pub die: f64,
    pub model: ModelRef,
    /// The last frame number.
    pub frame_max: u32,
    /// The frame an animation ends or starts over at (`frameMax`): the frame count for most.
    pub frame_end: f32,
    pub frame: f32,
    pub framerate: f32,
    pub origin: Vec3,
    pub angles: Vec3,
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
    pub render_mode: RenderMode,
    pub render_fx: u8,
    /// The opacity now, 0 to 255.
    pub render_amt: f32,
    /// The opacity the entry was given; a fade starts from it.
    pub base_render_amt: f32,
    pub render_color: [u8; 3],
    /// A palette index the shell turns into `render_color` (`clgame.palette[i]`); the core has
    /// no palette.
    pub palette_color: Option<u8>,
    pub scale: f32,
    pub body: u32,
    pub fade_speed: f32,
    pub bounce_factor: f32,
    /// A `bounce::*` value: the sound it makes on a hit.
    pub hit_sound: u8,
    /// Removed when a new round starts (`events/decal_reset.sc`).
    pub round_scoped: bool,
    /// Bounces so far (our own bookkeeping).
    pub bounces: u32,
    /// The last update drew it. An entry made by an event waits for the next update.
    pub drawn: bool,
    /// Client time a spark shower throws sparks next.
    pub next_think: f64,
    /// The number of the piece in its burst: a flickering piece lights up one frame in 32.
    pub piece: u8,
    /// Where a sine wave entry would be without the wave (`TEMPENTITY::x`, `y`).
    pub wave_origin: glam::Vec2,
    /// Attached entity index (`FTENT_PLYRATTACHMENT`).
    pub client_entity: u16,
    /// Offset from the entity for `FTENT_PLYRATTACHMENT`.
    pub attachment_offset: Vec3,
    /// A ParticleMan smoke grenade puff (`CPartSmokeGrenade`): moved and faded by its own
    /// retail think instead of the generic temp entity motion.
    pub smoke: Option<SmokePuff>,
    /// A smoke sprite made by client.dll `sub_100017D0`: grows or drifts by its own retail
    /// callback (`0x10003240`, `0x10002FB0`, `0x10003030`) and turns on a world hit
    /// (`0x10002DC0`).
    pub retail_puff: Option<RetailPuff>,
    /// The body of a dead player.
    pub corpse: Option<Box<Corpse>>,
}

/// The `a8` kinds of client.dll `sub_100017D0` (the smoke sprite maker the `createsmoke` and
/// the bullet smoke effects share).
pub mod puff_kind {
    /// `black_smoke1..4.spr` (also the `createsmoke` follow-up when `a8 == 0`).
    pub const BLACK_SMOKE_SLOW: u8 = 0;
    /// `black_smoke1..4.spr` capped at scale 1 (the `createsmoke` ticks).
    pub const BLACK_SMOKE: u8 = 1;
    /// `wall_puff1..4.spr`.
    pub const WALL_PUFF: u8 = 2;
    /// `pistol_smoke1..2.spr`.
    pub const PISTOL_SMOKE: u8 = 3;
    /// `rifle_smoke1..3.spr`.
    pub const RIFLE_SMOKE: u8 = 4;
}

/// The arguments of client.dll `sub_100017D0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetailSmoke {
    /// `a1`.
    pub origin: Vec3,
    /// `a2`: the direction the velocity is taken from.
    pub direction: Vec3,
    /// `a3`: the speed multiplier (a random `0..=5` is added when it is not zero).
    pub speed: i32,
    /// `a4`: the scale before the random `0..0.5` share is added.
    pub scale: f32,
    /// `a5..a7`: the grey.
    pub grey: u8,
    /// `a8`: a [`puff_kind`].
    pub kind: u8,
    /// `a9`: a velocity the sprite inherits (0.9 of x and y, 0.5 of z).
    pub base_velocity: Option<Vec3>,
    /// `a10`: the wobbling callback.
    pub wobble: bool,
    /// `a11`: the animation rate.
    pub framerate: f32,
}

/// What the per-frame callback and the hit callback of a [`puff_kind`] sprite need.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetailPuff {
    /// The `a8` kind.
    pub kind: u8,
    /// `+352`: the scale a black smoke sprite grows towards.
    pub max_scale: f32,
    /// `a10`: the callback `0x10003030` (sideways wobble) instead of `0x10002FB0`.
    pub wobble: bool,
}

/// The globals `0x10003030` keeps between frames: `dword_10109A40/44` (how fast the sprite is
/// pushed sideways) and `dword_100EB000/04` (which way, `1` or `0`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct PuffWobble {
    amount: [f32; 2],
    dir: [i32; 2],
}

impl Default for PuffWobble {
    fn default() -> Self {
        Self {
            amount: [0.0; 2],
            dir: [1, 1],
        }
    }
}

/// The state of one `CPartSmokeGrenade` puff (client.dll `0x1006a0c0` creates it, `0x1006a540`
/// is its think; particleman.dll `0x100036b0` moves it). Field names carry the object offsets
/// of the original.
#[derive(Debug, Clone, PartialEq)]
pub struct SmokePuff {
    /// `a7`: a stationary puff of the second ring (`+276`): lives 30 s instead of 20 s.
    pub stationary: bool,
    /// `a8` (`+277`): this puff spawns the second ring when it first thinks after its burst.
    pub spawns_ring: bool,
    /// Where the cloud was created (`+280`).
    pub origin0: Vec3,
    /// `+72`: the time of the next velocity damping, `0` when done.
    pub trigger: f64,
    /// `+278`: the burst phase is over.
    pub damped: bool,
    /// `+44`: the brightness / opacity of the puff, 0 to 255.
    pub alpha: f32,
    /// `+52`: the time the fade-out is measured from (the creation time).
    pub start: f64,
    /// `+56`: when the puff dies.
    pub die: f64,
    /// `+240`: how wide the puff was made, in units.
    pub size: f32,
    /// `+28`: how fast it grows, in thirtieths of a unit a second.
    pub growth: f32,
    /// `+124`: how fast it turns.
    pub spin: f32,
    /// Bit `0x20` of `+16`: the puff still hits the world.
    pub collides: bool,
    /// `+260`: where it was one frame ago.
    pub prev: Vec3,
}

impl TempEnt {
    /// A fresh entry, as `CL_PrepareTEnt` sets it up.
    fn prepared(model: ModelRef, frame_count: u32, now: f64) -> Self {
        let mut flags = ftent::NONE;
        if model == ModelRef::None {
            flags |= ftent::NOMODEL;
        }
        Self {
            flags,
            priority: Priority::Low,
            born: now,
            die: now + DEFAULT_LIFE,
            model,
            frame_max: frame_count.saturating_sub(1),
            frame_end: frame_count as f32,
            frame: 0.0,
            framerate: 0.0,
            origin: Vec3::ZERO,
            angles: Vec3::ZERO,
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            render_mode: RenderMode::Normal,
            render_fx: renderfx::NONE,
            render_amt: 255.0,
            base_render_amt: 0.0,
            render_color: [255, 255, 255],
            palette_color: None,
            scale: 1.0,
            body: 0,
            fade_speed: 0.5,
            bounce_factor: 1.0,
            hit_sound: bounce::NONE,
            round_scoped: false,
            smoke: None,
            retail_puff: None,
            corpse: None,
            bounces: 0,
            drawn: false,
            next_think: 0.0,
            piece: 0,
            wave_origin: glam::Vec2::ZERO,
            client_entity: 0,
            attachment_offset: Vec3::ZERO,
        }
    }

    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// An entry without a model is never looked for.
    fn in_view(&self, world: &dyn FxWorld) -> bool {
        self.has(ftent::NOMODEL) || world.in_view(&self.model, self.origin)
    }
}

/// Default Half-Life / GoldSrc `host.palette` RGB fallback (`valve/gfx/palette.lmp`) for
/// `R_BloodSprite` and other palette-indexed temp entities when the client VFS does not supply a
/// custom `gfx/palette.lmp`. Indices `247..=251` are the authentic dark-crimson blood ramp.
pub fn goldsrc_palette_rgb(index: u8) -> [u8; 3] {
    match index {
        // Human crimson blood ramp (`BLOOD_COLOR_RED = 247` + `1..=3` -> `247..=250`).
        247 => [103, 0, 0],
        248 => [139, 0, 0],
        249 => [179, 0, 0],
        250 => [215, 0, 0],
        251 => [255, 0, 0],
        252 => [255, 243, 147],
        253 => [255, 247, 199],
        254 => [255, 255, 255],
        255 => [159, 91, 83],
        244 => [0, 255, 0],
        245 => [171, 231, 255],
        246 => [215, 255, 255],
        // Alien / yellow blood (`BLOOD_COLOR_YELLOW = 195`, and HL `70..=73` green-yellow ramp).
        195 => [195, 195, 0],
        196 => [215, 215, 0],
        197 => [235, 235, 0],
        198 => [255, 255, 0],
        70 => [115, 131, 27],
        71 => [135, 151, 35],
        72 => [155, 171, 43],
        73 => [175, 191, 51],
        // Clean-room monotonic greyscale ramp for any other unmounted palette index.
        other => [other, other, other],
    }
}

/// Kinds of particle burst the shell draws.
#[derive(Debug, Clone, PartialEq)]
pub enum ParticleEffect {
    /// `TE_GUNSHOT`: `R_RunParticleEffect( pos, vec3_origin, 0, 20 )`.
    Gunshot { position: Vec3, count: u16 },
    /// `R_FlickerParticles`, from an explosion or `FTENT_FLICKER`.
    Flicker { position: Vec3 },
    /// `R_EntityParticles`: the cloud around an entity with `EF_BRIGHTFIELD`.
    BrightField { position: Vec3 },
    /// `R_ParticleExplosion2`.
    Explosion2 {
        position: Vec3,
        color: u8,
        count: u8,
    },
    /// `R_BloodStream`.
    BloodStream {
        origin: Vec3,
        direction: Vec3,
        color: u8,
        count: u8,
    },
    /// `TE_BLOOD`.
    Blood {
        origin: Vec3,
        direction: Vec3,
        color: u8,
        speed: u8,
    },
    /// `R_StreakSplash`.
    StreakSplash {
        start: Vec3,
        direction: Vec3,
        color: u8,
        count: u16,
        speed: f32,
        random_velocity: u16,
    },
    /// `R_BulletImpactParticles`, from `TE_GUNSHOTDECAL`.
    BulletImpact { position: Vec3 },
    /// `TE_SPARKS` / `FTENT_SPARKSHOWER` micro-sparks.
    Sparks { position: Vec3 },
    /// `TE_TAREXPLOSION`.
    TarExplosion { position: Vec3 },
    /// `TE_LAVASPLASH`.
    LavaSplash { position: Vec3 },
    /// `TE_TELEPORT`.
    Teleport { position: Vec3 },
    /// `TE_IMPLOSION`.
    Implosion {
        position: Vec3,
        radius: u8,
        count: u8,
        life: f32,
    },
    /// `TE_LARGEFUNNEL`.
    LargeFunnel { position: Vec3, flags: u16 },
    /// `TE_PARTICLEBURST`.
    ParticleBurst {
        position: Vec3,
        radius: u16,
        color: u8,
        duration: f32,
    },
    /// `TE_USERTRACER`.
    UserTracer {
        origin: Vec3,
        velocity: Vec3,
        life: f32,
        color: u8,
        length: u8,
    },
    /// `TE_LINE`.
    Line {
        start: Vec3,
        end: Vec3,
        life: f32,
        color: [u8; 3],
    },
    /// `TE_BOX`.
    Box {
        min: Vec3,
        max: Vec3,
        life: f32,
        color: [u8; 3],
    },
    /// `TE_SHOWLINE`.
    ShowLine { start: Vec3, end: Vec3 },
    /// `svc_particle`.
    SvcParticle {
        origin: Vec3,
        direction: Vec3,
        count: u32,
        color: u8,
    },
    /// `FTENT_SMOKETRAIL`: smoke along the way a piece took in one frame.
    SmokeTrail { start: Vec3, end: Vec3 },
}

/// A dynamic light (`dlight_t`): a point light that decays.
#[derive(Debug, Clone, PartialEq)]
pub struct DynamicLight {
    /// 0 for a light of `TE_DLIGHT` or an explosion; the entity of `TE_ELIGHT`.
    pub key: u16,
    /// An entity light (`TE_ELIGHT`) as opposed to a world light.
    pub entity_light: bool,
    pub origin: Vec3,
    pub radius: f32,
    pub color: [u8; 3],
    /// Client time the light dies at.
    pub die: f64,
    /// Radius lost per second.
    pub decay: f32,
}

/// What a `TE_*` asks the renderer for that is not an entry of the pool.
#[derive(Debug, Clone, PartialEq)]
pub enum RenderEffect {
    /// `CL_DecalShoot`: a decal on the world or on an entity.
    Decal {
        position: Vec3,
        /// The decal index the server sent (high variants already add 256).
        decal: u16,
        /// The name from the decal precache table, when it has the index.
        decal_name: Option<String>,
        entity: u16,
        /// The model index of the entity, for `TE_BSPDECAL`; 0 for the world.
        model: u16,
        /// `FDECAL_PERMANENT` (`TE_BSPDECAL`).
        permanent: bool,
    },
    Particles(ParticleEffect),
    Light(DynamicLight),
    /// A beam, a killed beam or a tracer: the effect as decoded, with the time it came.
    Beam {
        time: f64,
        effect: TempEffect,
    },
    /// `TE_PLAYERDECAL`: spray decal on wall/entity from a player (`tempdecal.wad`).
    PlayerDecal {
        player: u8,
        position: Vec3,
        entity: u16,
        decal: u8,
    },
}

/// The time of one update of the pool.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempEntClock {
    /// Client time now.
    pub time: f64,
    /// Seconds since the last update.
    pub frametime: f32,
    /// `movevars.gravity`.
    pub gravity: f32,
}

/// Sprite path used by CS 1.6 32-bit layered smoke clouds (`events/createsmoke.sc`).
pub const GAS_PUFF_SPRITE: &str = "sprites/gas_puff_01.spr";

/// Client CVar/event options controlling 32-bit CS 1.6 smoke cloud spawning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmokeCloudConfig {
    /// `bparam1 != 0`: another smoke exploded within 250u, producing slightly lighter grey puffs.
    pub light_smoke: bool,
    /// `max_smokepuffs` (default `120`): hard cap on total active `gas_puff_01.spr` tempents.
    pub max_smokepuffs: usize,
    /// `fastsprites` (`0` = 20 layered puffs, `1` = 10 simpler puffs, `2` = 5 coarse puffs).
    pub fastsprites: u8,
}

impl Default for SmokeCloudConfig {
    fn default() -> Self {
        Self {
            light_smoke: false,
            max_smokepuffs: 120,
            fastsprites: 0,
        }
    }
}

/// The bounded queue of effects waiting for the shell.
const MAX_PENDING_EFFECTS: usize = 256;

/// The pool of temp entities and the effects not kept in it.
/// Particles `particleman.dll` has room for (`0x10003580`); beyond that it makes no more.
const LIBRARY_PARTICLES: usize = 1875;

/// When the smoke sprites of the last second were made (client.dll `0x10106538`). Wall puffs, the
/// smoke of guns and the later puffs of a smoke grenade count together against `max_smokepuffs`,
/// however long they stay.
#[derive(Debug, Clone, Default)]
pub struct SmokeList(VecDeque<f64>);

impl SmokeList {
    /// Counts one more sprite; `false` when the list is full.
    pub fn admit(&mut self, now: f64, max: usize) -> bool {
        // A clock that went back (a new map) must not keep the old puffs counted.
        self.0.retain(|&t| t <= now && now - t <= 1.0);
        let room = self.0.len() < max;
        if room {
            self.0.push_back(now);
        }
        room
    }
}

#[derive(Debug, Clone)]
pub struct TempEnts {
    /// Active entries, oldest first. Xash3D's active list is a stack: the newest is at its
    /// head, and `CL_FreeLowPriorityTempEnt` takes the first low priority entry from the head.
    active: Vec<TempEnt>,
    capacity: usize,
    effects: VecDeque<RenderEffect>,
    /// Allocations refused because the pool was full.
    pub overflows: u32,
    /// Recipes skipped because the server named a model it never precached.
    pub missing_models: u32,
    pub smoke_list: SmokeList,
    /// The wobble globals of client.dll `0x10003030`.
    puff_wobble: PuffWobble,
    /// Counts the updates, 0 to 31 (`gTempEntFrame`).
    frame: u8,
    /// `cl_corpsestay`.
    pub corpse_stay: f64,
    /// Some of the original's effects take one step in every picture, however long it was: the end
    /// of a smoke cloud, the drift of the puffs. So many the next picture takes: 1 as in the
    /// original, or as many as a client at 100 frames a second would have drawn by then.
    pub steps: u32,
}

impl Default for TempEnts {
    fn default() -> Self {
        Self::with_capacity(MAX_TEMP_ENTITIES)
    }
}

/// The arguments the recipes share.
struct Spawn<'a> {
    now: f64,
    world: &'a dyn FxWorld,
    precache: &'a PrecacheTables,
    rng: &'a mut FxRandom,
    sounds: &'a mut SoundQueue,
}

impl TempEnts {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            active: Vec::new(),
            capacity,
            smoke_list: SmokeList::default(),
            puff_wobble: PuffWobble::default(),
            frame: 0,
            corpse_stay: 600.0,
            steps: 1,
            effects: VecDeque::new(),
            overflows: 0,
            missing_models: 0,
        }
    }

    /// The live entries, oldest first.
    pub fn active(&self) -> &[TempEnt] {
        &self.active
    }

    /// The entries the shell draws: those with a model that the last update showed.
    pub fn render_list(&self) -> impl Iterator<Item = &TempEnt> {
        self.active
            .iter()
            .filter(|t| t.drawn && (t.model != ModelRef::None || t.corpse.is_some()))
    }

    /// Takes the decals, lights, beams and particle bursts asked for since the last call.
    pub fn take_effects(&mut self) -> Vec<RenderEffect> {
        self.effects.drain(..).collect()
    }

    /// Forgets everything (`CL_ClearTempEnts`, at a map change).
    pub fn clear(&mut self) {
        self.active.clear();
        self.effects.clear();
    }

    fn push_effect(&mut self, effect: RenderEffect) {
        if self.effects.len() >= MAX_PENDING_EFFECTS {
            self.effects.pop_front();
        }
        self.effects.push_back(effect);
    }

    /// `CL_TempEntAlloc`: a low priority entry; `None` when the pool is full.
    pub fn alloc(
        &mut self,
        origin: Vec3,
        model: ModelRef,
        world: &dyn FxWorld,
        now: f64,
    ) -> Option<&mut TempEnt> {
        if self.pool_is_full() {
            self.overflows = self.overflows.saturating_add(1);
            return None;
        }
        Some(self.insert(origin, model, Priority::Low, world, now))
    }

    /// `CL_TempEntAllocHigh`: a high priority entry. A full pool gives up the newest low
    /// priority entry; `None` when every entry is high priority.
    pub fn alloc_high(
        &mut self,
        origin: Vec3,
        model: ModelRef,
        world: &dyn FxWorld,
        now: f64,
    ) -> Option<&mut TempEnt> {
        if self.pool_is_full() {
            // `CL_FreeLowPriorityTempEnt`: the head of the list is the newest entry.
            let victim = self
                .active
                .iter()
                .rposition(|t| t.priority == Priority::Low && t.smoke.is_none())?;
            self.active.remove(victim);
        }
        Some(self.insert(origin, model, Priority::High, world, now))
    }

    fn insert(
        &mut self,
        origin: Vec3,
        model: ModelRef,
        priority: Priority,
        world: &dyn FxWorld,
        now: f64,
    ) -> &mut TempEnt {
        let frames = if model == ModelRef::None {
            0
        } else {
            world.frame_count(&model)
        };
        let mut tent = TempEnt::prepared(model, frames, now);
        tent.priority = priority;
        tent.origin = origin;
        self.active.push(tent);
        self.active.last_mut().expect("an entry was just pushed")
    }

    /// Whether the engine's pool has no place left. The clouds of the smoke grenades are kept here
    /// too, but in the original they belong to `particleman.dll` and take no place in the pool.
    fn pool_is_full(&self) -> bool {
        self.active.len() >= self.capacity
            && self.active.len() - self.active_smoke_puff_count() >= self.capacity
    }

    // ---- the recipes -------------------------------------------------------------------

    /// `R_TempModel`: a shell or a gib with gravity and a bounce sound. It keeps all its speed in
    /// a bounce off a wall and half of it off anything while it falls. `kind` is a
    /// `te_bounce::*` value. Returns whether an entry was allocated.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_temp_model(
        &mut self,
        position: Vec3,
        velocity: Vec3,
        angles: Vec3,
        life: f32,
        model: ModelRef,
        kind: u8,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) -> bool {
        self.temp_model(
            position, velocity, angles, life, model, kind, world, rng, now,
        )
        .is_some()
    }

    /// `EV_EjectBrass` (`client.dll` `0x10049af0`): a shell that lives two seconds and spins as
    /// fast as its weapon says.
    pub fn spawn_shell(
        &mut self,
        shell: &crate::events::ShellEject,
        position: Vec3,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) {
        let angles = Vec3::new(0.0, shell.yaw, 0.0);
        let model = ModelRef::Client(shell.model);
        if let Some(t) = self.temp_model(
            position,
            shell.velocity,
            angles,
            2.0,
            model,
            shell.kind,
            world,
            rng,
            now,
        ) {
            t.angular_velocity *= shell.spin;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn temp_model(
        &mut self,
        position: Vec3,
        velocity: Vec3,
        angles: Vec3,
        life: f32,
        model: ModelRef,
        kind: u8,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) -> Option<&mut TempEnt> {
        let t = self.alloc(position, model, world, now)?;
        t.flags = ftent::COLLIDEWORLD | ftent::GRAVITY;
        t.velocity = velocity;
        t.angles = angles;
        match kind {
            te_bounce::SHELL => {
                t.hit_sound = bounce::SHELL;
                t.angular_velocity = Vec3::new(
                    rng.float(-512.0, 511.0),
                    rng.float(-256.0, 255.0),
                    rng.float(-256.0, 255.0),
                );
                t.flags |= ftent::ROTATE;
            }
            te_bounce::SHOTSHELL => {
                t.hit_sound = bounce::SHOTSHELL;
                t.angular_velocity = Vec3::new(
                    rng.float(-512.0, 511.0),
                    rng.float(-256.0, 255.0),
                    rng.float(-256.0, 255.0),
                );
                t.flags |= ftent::ROTATE | ftent::SLOWGRAVITY;
            }
            _ => {}
        }
        random_piece(t, world, rng);
        t.die = now + f64::from(life);
        Some(t)
    }

    /// `ClCorpse` (client.dll `0x1004f420`, `0x100012a0`): the body falls from where the player
    /// was until there is a floor less than 36 units below, and stays there. `stay` is
    /// `cl_corpsestay`, `hud_time` the time of the last picture.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_corpse(
        &mut self,
        corpse: Corpse,
        origin: Vec3,
        angles: Vec3,
        body: u8,
        stay: f64,
        world: &dyn FxWorld,
        now: f64,
    ) {
        let bodies = |t: &&TempEnt| t.corpse.is_some() && t.round_scoped;
        let round_scoped = self.active.iter().filter(bodies).count() < MAX_ROUND_CORPSES;
        let Some(t) = self.alloc(origin, ModelRef::None, world, now) else {
            return;
        };
        t.flags = ftent::COLLIDEWORLD
            | ftent::GRAVITY
            | ftent::FADEOUT
            | ftent::SPRANIMATE
            | ftent::PERSIST
            | ftent::CLIENTCUSTOM
            | ftent::SPECIAL;
        t.angles = angles;
        t.body = u32::from(body);
        t.framerate = 1.0;
        t.frame_end = 255.0;
        t.base_render_amt = 255.0;
        t.bounce_factor = 0.0;
        t.die = now + stay + 9.0;
        t.round_scoped = round_scoped;
        t.corpse = Some(Box::new(corpse));
    }

    /// The bodies of dead players, for the shell to choose their models.
    pub fn corpses_mut(&mut self) -> impl Iterator<Item = &mut Corpse> {
        self.active
            .iter_mut()
            .filter_map(|t| t.corpse.as_deref_mut())
    }

    /// Removes what a new round clears (`events/decal_reset.sc`).
    pub fn clear_round(&mut self) {
        self.active.retain(|t| !t.round_scoped);
    }

    /// Removes active player attachments for `entity` (`TE_KILLPLAYERATTACHMENTS`).
    pub fn kill_player_attachments(&mut self, entity: u8) {
        let target = u16::from(entity);
        self.active
            .retain(|t| !(t.has(ftent::PLYRATTACHMENT) && t.client_entity == target));
    }

    /// Spawns particles from `svc_particle`.
    pub fn spawn_particle_msg(&mut self, msg: &cs_proto48::messages::ParticleMsg) {
        self.push_effect(RenderEffect::Particles(ParticleEffect::SvcParticle {
            origin: msg.origin,
            direction: msg.direction(),
            count: msg.effective_count(),
            color: msg.color,
        }));
    }

    /// Spawns a shell casing from decoded Build 10210 `Brass` usermsg fields
    /// (`CBasePlayerWeapon::EjectBrassLate`: AWP, Scout, M3).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_brass(
        &mut self,
        origin: Vec3,
        left: Vec3,
        velocity: Vec3,
        rotation: f32,
        model_index: u16,
        sound_type: u8,
        player_id: u8,
        local_player: u16,
        right_hand: bool,
        now: f64,
        precache: &PrecacheTables,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
    ) -> bool {
        // `client.dll` `0x100530d0` works out the side from the yaw; the vector on the wire and
        // the life are not looked at. Only the short form of the message has no side at all.
        // The original has the rounded constant.
        #[allow(clippy::approx_constant)]
        let turn = f64::from(rotation) * 3.1416 / 180.0;
        let to_left = Vec3::new(-turn.sin() as f32, turn.cos() as f32, 0.0);
        let mut pos = origin;
        let mut velocity = velocity;
        if left != Vec3::ZERO {
            if local_player != 0 && u16::from(player_id) == local_player && !right_hand {
                pos += to_left * 9.0;
            } else {
                pos -= to_left * 9.0;
                velocity += to_left * 120.0;
            }
        }
        let mref = if model_index != 0 && precache.models.contains_key(&model_index) {
            ModelRef::Precached(model_index)
        } else if sound_type == te_bounce::SHOTSHELL {
            ModelRef::Client("models/shotgunshell.mdl")
        } else {
            ModelRef::Client("models/rshell.mdl")
        };
        self.spawn_temp_model(
            pos,
            velocity,
            // The original hands on the radians it just made as the yaw in degrees.
            Vec3::new(0.0, turn as f32, 0.0),
            2.0,
            mref,
            sound_type,
            world,
            rng,
            now,
        )
    }

    /// Spawns a shell casing from a raw `Brass` usermsg payload (Build 10210 25-byte 9-coord
    /// layout or compact 17/18-byte `TE_MODEL` layout).
    pub fn spawn_brass_usermsg(
        &mut self,
        payload: &[u8],
        now: f64,
        precache: &PrecacheTables,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
    ) {
        if let Ok(cs_proto48::usermsg::CsUserMsg::Brass {
            origin,
            left,
            velocity,
            rotation,
            model_index,
            sound_type,
            player_id,
            ..
        }) = cs_proto48::usermsg::decode_cs_usermsg("Brass", payload)
        {
            self.spawn_brass(
                origin,
                left,
                velocity,
                rotation,
                model_index,
                sound_type,
                player_id,
                0,
                true,
                now,
                precache,
                world,
                rng,
            );
        }
    }

    /// Spawns a client-side bullet impact decal (`{bproof1` on metal/vent/grate/computer,
    /// `{bigshot1..5` on heavy caliber penetrations, `{shot1..5` otherwise) plus `TE_SPARKS`
    /// ricochet shower on metallic surfaces.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_bullet_impact(
        &mut self,
        position: Vec3,
        entity: u16,
        tex_type: u8,
        bullet: crate::events::BulletType,
        penetration_step: i32,
        seed: u32,
        precache: &PrecacheTables,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) -> crate::events::BulletImpactSpec {
        let spec = crate::events::bullet_impact_spec(tex_type, bullet, penetration_step, seed);
        let decal_id = precache
            .decals
            .iter()
            .find(|(_, e)| e.name.eq_ignore_ascii_case(spec.decal_name))
            .map_or(0, |(&id, _)| id);
        self.push_effect(RenderEffect::Decal {
            position,
            decal: decal_id,
            decal_name: Some(spec.decal_name.to_string()),
            entity,
            model: 0,
            permanent: false,
        });
        if spec.emit_sparks {
            let mut sounds = SoundQueue::default();
            let mut s = Spawn {
                now,
                precache,
                world,
                rng,
                sounds: &mut sounds,
            };
            self.spark_effect(&mut s, position);
        }
        spec
    }

    /// Count active smoke puff tempents (`sprites/gas_puff_01.spr`).
    pub fn active_smoke_puff_count(&self) -> usize {
        self.active.iter().filter(|t| t.smoke.is_some()).count()
    }

    /// The clouds of a smoke grenade (`EV_CreateSmoke`, `events/event_createsmoke.cpp`,
    /// GPL-2.0-or-later, read 2026-11-23): layered 32-bit grey puffs using `sprites/gas_puff_01.spr`
    /// that hold ~25s and fade over the final 5s (`~115-130 u` effective cloud radius).
    ///
    /// The detonation burst of a smoke grenade (`events/createsmoke.sc` with `iparam2 == 1`,
    /// client.dll `0x10001410`): 18 `CPartSmokeGrenade` puffs thrown outward - two rings of 8 at
    /// `forward * 375 + up * 165` and `forward * 375 + up * 265`, then one each at yaw 45 and 270
    /// with `up * 120` (the yaw 270 one also spawns the stationary second ring, see
    /// [`SmokePuff`]). `max_smokepuffs` does not count here: any number of grenades smokes fully.
    pub fn spawn_smoke_clouds(
        &mut self,
        origin: Vec3,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) {
        let mut launches: Vec<(Vec3, bool)> = Vec::with_capacity(18);
        for (up, count) in [(165.0f32, 8), (265.0, 8)] {
            for i in 0..count {
                let yaw = (i * 45) as f32;
                let (sy, cy) = yaw.to_radians().sin_cos();
                launches.push((Vec3::new(cy * 375.0, sy * 375.0, up), false));
            }
        }
        let (s45, c45) = 45f32.to_radians().sin_cos();
        launches.push((Vec3::new(c45 * 375.0, s45 * 375.0, 120.0), false));
        let (s270, c270) = 270f32.to_radians().sin_cos();
        launches.push((Vec3::new(c270 * 375.0, s270 * 375.0, 120.0), true));
        for (velocity, spawns_ring) in launches {
            self.spawn_retail_puff(origin, velocity, false, spawns_ring, world, rng, now);
        }
    }

    /// `sub_1006A0C0`: one `CPartSmokeGrenade`.
    #[allow(clippy::too_many_arguments)]
    fn spawn_retail_puff(
        &mut self,
        origin: Vec3,
        velocity: Vec3,
        stationary: bool,
        spawns_ring: bool,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) {
        if self.active_smoke_puff_count() >= LIBRARY_PARTICLES {
            return;
        }
        // `RandomFloat( 175, 225 )` units wide; the sprite is 64 pixels.
        let size = rng.float(175.0, 225.0);
        let frame = rng.long(0, 1) as f32;
        let (life, growth, turn) = if stationary {
            (30.0, 0.05, 0.8)
        } else {
            (20.0, 0.1, 1.0)
        };
        let spin = rng.float(-turn, turn);
        let grey = rng.float(155.0, 175.0).round() as u8;
        let gas = ModelRef::Client(GAS_PUFF_SPRITE);
        let t = self.insert(origin, gas, Priority::Low, world, now);
        t.flags &= !ftent::NOMODEL;
        t.frame = frame;
        t.framerate = 0.0;
        t.die = now + life + 60.0;
        t.render_mode = RenderMode::TransAlpha;
        t.render_amt = 190.0;
        t.base_render_amt = 190.0;
        t.render_color = [grey, grey, grey];
        t.scale = size / 64.0;
        t.angles.z = -1.0;
        t.velocity = velocity;
        t.round_scoped = true;
        t.smoke = Some(SmokePuff {
            stationary,
            spawns_ring,
            origin0: origin,
            trigger: if stationary { 0.0 } else { now + 0.001 },
            damped: false,
            alpha: 190.0,
            start: now,
            die: now + life,
            size,
            growth,
            spin,
            collides: true,
            prev: origin,
        });
    }

    /// `sub_10069c50`: the second ring of 19 stationary puffs around the detonation point.
    fn spawn_smoke_second_ring(
        &mut self,
        origin: Vec3,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) {
        let mut spots: Vec<Vec3> = Vec::with_capacity(19);
        for i in 0..8 {
            let (sy, cy) = ((i * 45) as f32).to_radians().sin_cos();
            let r = rng.float(90.0, 110.0);
            spots.push(origin + Vec3::new(cy * r, sy * r, 45.0));
        }
        for i in 0..8 {
            let (sy, cy) = ((i * 45) as f32).to_radians().sin_cos();
            spots.push(origin + Vec3::new(cy * 90.0, sy * 90.0, 60.0));
        }
        let (s45, c45) = 45f32.to_radians().sin_cos();
        spots.push(origin + Vec3::new(c45 * 45.0, s45 * 45.0, 55.0));
        let (s270, c270) = 270f32.to_radians().sin_cos();
        spots.push(origin + Vec3::new(c270 * 45.0, s270 * 45.0, 55.0));
        spots.push(origin);
        for spot in spots {
            self.spawn_retail_puff(spot, Vec3::ZERO, true, false, world, rng, now);
        }
    }

    /// `events/createsmoke.sc` for every event whose `iparam2 != 1` (the 1 Hz `SG_Smoke` ticks
    /// send `iparam2 = 4`): client.dll `0x100032A0` from `0x100032C6` on. With the hardware
    /// renderer (`dword_1012EA18()` true, which gates the burst too) it makes two black smoke
    /// sprites through `sub_100017D0`:
    ///
    /// 1. at the event origin, drifting along `(fparam1, fparam2, iparam1 / 100)`, speed
    ///    `(int)RANDOM_FLOAT(5, 10)`, scale 1.0, kind 1, animated at 25 fps;
    /// 2. the same origin, the drift turned by 15 degrees and scaled by 0.75, speed
    ///    `(int)RANDOM_FLOAT(2, 5)`, scale 1.2, kind 1, animated at 20 fps.
    ///
    /// Both use one grey, `RANDOM_LONG(155, 175)`.
    pub fn spawn_smoke_follow_up(
        &mut self,
        args: &EventArgs,
        cfg: SmokeCloudConfig,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) {
        let origin = args.origin;
        let drift = Vec3::new(args.fparam1, args.fparam2, args.iparam1 as f32 / 100.0);
        let grey = rng.long(155, 175) as u8;
        let speed = rng.float(5.0, 10.0) as i32;
        self.spawn_retail_smoke(
            RetailSmoke {
                origin,
                direction: drift,
                speed,
                scale: 1.0,
                grey,
                kind: puff_kind::BLACK_SMOKE,
                base_velocity: None,
                wobble: true,
                framerate: 25.0,
            },
            cfg,
            world,
            rng,
            now,
        );
        // `qword_100BFC70` = 0.2618 rad (15 degrees), `qword_100BFCA8` = 0.75.
        let (sin, cos) = (15.0f64.to_radians()).sin_cos();
        let (fx, fy) = (f64::from(drift.x), f64::from(drift.y));
        let turned = Vec3::new(
            ((fx * cos - fy * sin) * 0.75) as f32,
            ((fx * sin + fy * cos) * 0.75) as f32,
            drift.z * 0.75,
        );
        let speed = rng.float(2.0, 5.0) as i32;
        self.spawn_retail_smoke(
            RetailSmoke {
                origin,
                direction: turned,
                speed,
                scale: 1.2,
                grey,
                kind: puff_kind::BLACK_SMOKE,
                base_velocity: None,
                wobble: true,
                framerate: 20.0,
            },
            cfg,
            world,
            rng,
            now,
        );
    }

    /// The live smoke sprites of `sub_100017D0`.
    pub fn active_retail_smoke_count(&self) -> usize {
        self.active
            .iter()
            .filter(|t| t.retail_puff.is_some())
            .count()
    }

    /// client.dll `sub_100017D0`: one smoke sprite, unless [`SmokeList`] is full; only kind `0` is
    /// made even then. Returns whether a sprite was made.
    pub fn spawn_retail_smoke(
        &mut self,
        spec: RetailSmoke,
        cfg: SmokeCloudConfig,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) -> bool {
        let counted = self.smoke_list.admit(now, cfg.max_smokepuffs);
        if spec.kind != puff_kind::BLACK_SMOKE_SLOW && !counted {
            return false;
        }
        const WALL_PUFFS: [&str; 4] = [
            "sprites/wall_puff1.spr",
            "sprites/wall_puff2.spr",
            "sprites/wall_puff3.spr",
            "sprites/wall_puff4.spr",
        ];
        const BLACK_SMOKES: [&str; 4] = [
            "sprites/black_smoke1.spr",
            "sprites/black_smoke2.spr",
            "sprites/black_smoke3.spr",
            "sprites/black_smoke4.spr",
        ];
        const RIFLE_SMOKES: [&str; 3] = [
            "sprites/rifle_smoke1.spr",
            "sprites/rifle_smoke2.spr",
            "sprites/rifle_smoke3.spr",
        ];
        let sprite: &'static str = match spec.kind {
            puff_kind::WALL_PUFF => WALL_PUFFS[rng.long(0, 3) as usize],
            puff_kind::BLACK_SMOKE_SLOW | puff_kind::BLACK_SMOKE => {
                let pick = BLACK_SMOKES[rng.long(0, 3) as usize];
                if cfg.fastsprites > 1 {
                    "sprites/fast_wallpuff1.spr"
                } else {
                    pick
                }
            }
            puff_kind::PISTOL_SMOKE => {
                if rng.long(0, 1) == 0 {
                    "sprites/pistol_smoke2.spr"
                } else {
                    "sprites/pistol_smoke1.spr"
                }
            }
            puff_kind::RIFLE_SMOKE => RIFLE_SMOKES[rng.long(0, 2) as usize],
            _ => return false,
        };
        let Some(t) = self.alloc(spec.origin, ModelRef::Client(sprite), world, now) else {
            return false;
        };
        // `R_DefaultSprite( origin, sprite, framerate )`, then `flags |= 0x80020`.
        t.flags &= !ftent::NOMODEL;
        t.flags |= ftent::SPRANIMATE | ftent::CLIENTCUSTOM | ftent::COLLIDEWORLD;
        let framerate = if spec.framerate == 0.0 {
            10.0
        } else {
            spec.framerate
        };
        t.framerate = framerate;
        t.die = now + f64::from(t.frame_end / framerate);
        t.frame = 0.0;
        t.scale = spec.scale + rng.float(0.0, spec.scale * 0.5);
        let mut max_scale = 0.0;
        if spec.kind < puff_kind::WALL_PUFF {
            match cfg.fastsprites {
                0 => {
                    t.render_mode = RenderMode::TransAlpha;
                    t.render_amt = 200.0;
                }
                1 => {
                    t.render_mode = RenderMode::TransAdd;
                    t.render_amt = 200.0;
                }
                _ => t.render_mode = RenderMode::Normal,
            }
            max_scale = if spec.kind == puff_kind::BLACK_SMOKE {
                1.0
            } else {
                8.5
            };
            if cfg.fastsprites > 1 {
                max_scale -= 3.0;
            }
        } else {
            t.render_mode = RenderMode::TransAdd;
            t.render_amt = 150.0;
            t.render_fx = renderfx::FADE_SLOW;
        }
        t.base_render_amt = t.render_amt;
        t.render_color = [spec.grey; 3];
        t.round_scoped = true;
        t.retail_puff = Some(RetailPuff {
            kind: spec.kind,
            max_scale,
            wobble: spec.wobble,
        });
        let speed = if spec.speed != 0 {
            spec.speed + rng.long(0, 5)
        } else {
            spec.speed
        };
        // The velocity is only set when every component of the direction differs from the
        // origin's (three nested compares in the original).
        let (o, d) = (spec.origin, spec.direction);
        if o.x != d.x && o.y != d.y && o.z != d.z {
            let mut velocity = d * speed as f32;
            if let Some(base) = spec.base_velocity {
                velocity.x += base.x * 0.9;
                velocity.y += base.y * 0.9;
                velocity.z += base.z * 0.5;
            }
            t.velocity = velocity;
        }
        true
    }

    /// `R_DefaultSprite`: an animated sprite that dies at the end of its animation.
    fn default_sprite(
        &mut self,
        s: &mut Spawn,
        position: Vec3,
        sprite: u16,
        framerate: f32,
    ) -> Option<usize> {
        if !s.precache.models.contains_key(&sprite) {
            self.missing_models = self.missing_models.saturating_add(1);
            return None;
        }
        let now = s.now;
        let t = self.alloc(position, ModelRef::Precached(sprite), s.world, now)?;
        t.scale = 1.0;
        t.flags |= ftent::SPRANIMATE;
        let framerate = if framerate == 0.0 { 10.0 } else { framerate };
        t.framerate = framerate;
        t.die = now + f64::from(t.frame_end / framerate);
        t.frame = 0.0;
        Some(self.active.len() - 1)
    }

    /// `R_TempSprite`: a sprite with a velocity, a render mode and a life.
    #[allow(clippy::too_many_arguments)]
    fn temp_sprite(
        &mut self,
        s: &mut Spawn,
        position: Vec3,
        direction: Vec3,
        scale: f32,
        sprite: u16,
        mode: RenderMode,
        fx: u8,
        alpha: f32,
        life: f32,
        flags: u32,
    ) {
        if !s.precache.models.contains_key(&sprite) {
            self.missing_models = self.missing_models.saturating_add(1);
            return;
        }
        let now = s.now;
        let Some(t) = self.alloc(position, ModelRef::Precached(sprite), s.world, now) else {
            return;
        };
        t.framerate = 10.0;
        t.render_mode = mode;
        t.render_fx = fx;
        t.scale = scale;
        t.base_render_amt = (alpha * 255.0).trunc();
        t.render_amt = t.base_render_amt;
        t.flags |= flags;
        t.velocity = direction;
        t.die = if life != 0.0 {
            now + f64::from(life)
        } else {
            now + f64::from(t.frame_end * 0.1) + 1.0
        };
        t.frame = 0.0;
    }

    /// `R_RicochetSprite` (`hw.dll` `0x101b3a10`): a glow turned by a multiple of 45 degrees
    /// that is gone after an eighth of a second.
    fn ricochet_sprite(
        &mut self,
        position: Vec3,
        scale: f32,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        now: f64,
    ) {
        let model = ModelRef::Client("sprites/richo1.spr");
        let Some(t) = self.alloc(position, model, world, now) else {
            return;
        };
        t.render_mode = RenderMode::Glow;
        t.render_fx = renderfx::NO_DISSIPATION;
        t.render_amt = 200.0;
        t.base_render_amt = 200.0;
        t.scale = scale;
        t.flags = ftent::FADEOUT;
        t.fade_speed = 8.0;
        t.die = now;
        t.frame = 0.0;
        t.angles.z = 45.0 * rng.long(0, 7) as f32;
    }

    /// `R_RocketFlare` (`hw.dll` `0x101b3ae0`): a glow for this picture, of a random frame of a
    /// sprite with `frames` of them. It comes after the update of the pool, so it is drawn at once.
    pub fn rocket_flare(&mut self, position: Vec3, frames: u32, rng: &mut FxRandom, now: f64) {
        if self.pool_is_full() {
            self.overflows = self.overflows.saturating_add(1);
            return;
        }
        let model = ModelRef::Client(ROCKET_FLARE_SPRITE);
        let mut t = TempEnt::prepared(model, frames, now);
        t.origin = position;
        t.die = now + 0.01;
        t.render_mode = RenderMode::Glow;
        t.render_fx = renderfx::NO_DISSIPATION;
        t.frame = rng.long(0, frames.saturating_sub(1) as i32) as f32;
        t.drawn = true;
        self.active.push(t);
    }

    /// `R_SparkEffect` (`TE_SPARKS`): eight streaks and a glow.
    fn spark_effect(&mut self, s: &mut Spawn, position: Vec3) {
        self.push_effect(RenderEffect::Particles(ParticleEffect::Sparks { position }));
        let scale = s.rng.float(0.5, 1.0);
        self.ricochet_sprite(position, scale, s.world, s.rng, s.now);
    }

    /// `R_BloodSprite` (`hw.dll` `0x101b13b0`): a spatter of drops and one large high priority
    /// sprite.
    fn blood_sprite(
        &mut self,
        s: &mut Spawn,
        position: Vec3,
        color: u8,
        sprite: u16,
        drop_sprite: u16,
        size: f32,
    ) {
        let color = color.wrapping_add(s.rng.long(1, 3) as u8);
        let drop_color = color.wrapping_sub(1);
        let now = s.now;

        if s.precache.models.contains_key(&drop_sprite) {
            let drops = (s.rng.long(1, 8) as f32 + s.rng.long(1, 8) as f32 + size) as i32;
            for _ in 0..drops {
                let model = ModelRef::Precached(drop_sprite);
                let Some(t) = self.alloc(position, model, s.world, now) else {
                    break;
                };
                t.render_mode = RenderMode::Normal;
                t.render_fx = renderfx::CLAMP_MIN_SCALE;
                t.base_render_amt = 250.0;
                t.render_amt = 250.0;
                t.palette_color = Some(drop_color);
                t.render_color = goldsrc_palette_rgb(drop_color);
                t.scale = s.rng.float(size / 15.0, size / 25.0);
                t.flags = ftent::ROTATE | ftent::SLOWGRAVITY | ftent::COLLIDEWORLD;
                t.velocity = Vec3::new(
                    s.rng.float(-96.0, 95.0),
                    s.rng.float(-96.0, 95.0),
                    s.rng.float(-32.0, 95.0),
                );
                // Really `RandomFloat(-256, -255)`, not a typo of ours.
                t.angular_velocity = Vec3::new(
                    s.rng.float(-256.0, -255.0),
                    s.rng.float(-256.0, -255.0),
                    s.rng.float(-256.0, -255.0),
                );
                t.framerate = 0.0;
                t.die = now + f64::from(s.rng.float(1.0, 2.0));
                // Any frame but the first; past frame 8 the last one.
                let frame = s.rng.long(1, t.frame_max as i32);
                t.frame = if frame > 8 {
                    t.frame_max as f32
                } else {
                    frame as f32
                };
                t.angles.z = s.rng.long(0, 360) as f32;
                t.bounce_factor = 0.0;
            }
        } else if drop_sprite != 0 {
            self.missing_models = self.missing_models.saturating_add(1);
        }

        if s.precache.models.contains_key(&sprite) {
            let model = ModelRef::Precached(sprite);
            if let Some(t) = self.alloc_high(position, model, s.world, now) {
                t.render_mode = RenderMode::Normal;
                t.render_fx = renderfx::CLAMP_MIN_SCALE;
                t.base_render_amt = 250.0;
                t.render_amt = 250.0;
                t.palette_color = Some(color);
                t.render_color = goldsrc_palette_rgb(color);
                t.scale = s.rng.float(size / 25.0, size / 35.0);
                t.flags = ftent::SPRANIMATE;
                // The whole animation in a quarter of a second.
                t.framerate = t.frame_end * 4.0;
                t.die = now + 0.25;
                t.frame = 0.0;
                t.angles.z = s.rng.long(0, 360) as f32;
                t.bounce_factor = 0.0;
            }
        } else if sprite != 0 {
            self.missing_models = self.missing_models.saturating_add(1);
        }
    }

    /// `R_BreakModel` (`hw.dll` `0x101b1740`): shards filling a box.
    #[allow(clippy::too_many_arguments)]
    fn break_model(
        &mut self,
        s: &mut Spawn,
        position: Vec3,
        size: Vec3,
        direction: Vec3,
        random: f32,
        life: f32,
        mut count: i32,
        model: u16,
        flags: u8,
    ) {
        /// `SHARD_VOLUME`.
        const SHARD_VOLUME: f32 = 12.0;
        if !s.precache.models.contains_key(&model) {
            self.missing_models = self.missing_models.saturating_add(1);
            return;
        }
        let kind = flags & bounce::TYPEMASK;
        if count == 0 {
            // Assume a surface, not a volume.
            count = ((size.x * size.y + size.y * size.z + size.z * size.x)
                / (3.0 * SHARD_VOLUME * SHARD_VOLUME)) as i32;
        }
        count = count.min(100);
        let now = s.now;
        for _ in 0..count {
            let spot = position
                + Vec3::new(
                    s.rng.float(-0.5, 0.5) * size.x,
                    s.rng.float(-0.5, 0.5) * size.y,
                    s.rng.float(-0.5, 0.5) * size.z,
                );
            let Some(t) = self.alloc(spot, ModelRef::Precached(model), s.world, now) else {
                return;
            };
            // Keeps the kind so the bounce sound is the right one.
            t.hit_sound = kind;
            random_piece(t, s.world, s.rng);
            t.flags |= ftent::COLLIDEWORLD | ftent::FADEOUT | ftent::SLOWGRAVITY;
            if s.rng.long(0, 255) < 200 {
                t.flags |= ftent::ROTATE;
                t.angular_velocity = Vec3::new(
                    s.rng.float(-256.0, 255.0),
                    s.rng.float(-256.0, 255.0),
                    s.rng.float(-256.0, 255.0),
                );
            }
            if s.rng.long(0, 255) < 100 && flags & bounce::SMOKE != 0 {
                t.flags |= ftent::SMOKETRAIL;
            }
            if kind == bounce::GLASS || flags & bounce::TRANS != 0 {
                t.render_mode = RenderMode::TransTexture;
                t.render_amt = 128.0;
                t.base_render_amt = 128.0;
            } else {
                t.render_mode = RenderMode::Normal;
                t.render_amt = 255.0;
                t.base_render_amt = 255.0;
            }
            t.velocity = Vec3::new(
                direction.x + s.rng.float(-random, random),
                direction.y + s.rng.float(-random, random),
                direction.z + s.rng.float(0.0, random),
            );
            t.die = now + f64::from(life) + f64::from(s.rng.float(0.0, 1.0));
        }
    }

    /// `R_Explosion`: the sprite, the light and the sound of an explosion.
    fn explosion(
        &mut self,
        s: &mut Spawn,
        position: Vec3,
        sprite: u16,
        scale: f32,
        framerate: f32,
        flags: u8,
    ) {
        if scale != 0.0 {
            if let Some(i) = self.default_sprite(s, position, sprite, framerate) {
                // `R_Sprite_Explode`.
                let t = &mut self.active[i];
                t.scale = scale;
                t.velocity.z = 8.0;
                t.origin.z += 10.0;
                let no_additive = flags & explflag::NOADDITIVE != 0;
                t.render_mode = if no_additive {
                    RenderMode::Normal
                } else {
                    RenderMode::TransAdd
                };
                t.render_amt = if no_additive { 255.0 } else { 180.0 };
                t.render_fx = 0;
                t.render_color = [0, 0, 0];
            }
            if flags & explflag::NOPARTICLES == 0 {
                self.push_effect(RenderEffect::Particles(ParticleEffect::Flicker {
                    position,
                }));
            }
            if flags & explflag::NODLIGHTS == 0 {
                // The big flash, then the red glow.
                self.push_effect(RenderEffect::Light(DynamicLight {
                    key: 0,
                    entity_light: false,
                    origin: position,
                    radius: 200.0,
                    color: [250, 250, 150],
                    die: s.now + 0.01,
                    decay: 800.0,
                }));
                self.push_effect(RenderEffect::Light(DynamicLight {
                    key: 0,
                    entity_light: false,
                    origin: position,
                    radius: 150.0,
                    color: [255, 190, 40],
                    die: s.now + 1.0,
                    decay: 200.0,
                }));
            }
        }
        if flags & explflag::NOSOUND == 0 {
            let name = EXPLODE_SOUNDS[s.rng.long(0, EXPLODE_SOUNDS.len() as i32 - 1) as usize];
            // `hw.dll` `0x101b1f70`: a dynamic sound on the AUTO channel.
            s.sounds.push(SoundCommand::Start(SoundStart::by_name(
                name,
                0,
                chan::AUTO,
                position,
                1.0,
                0.3,
                PITCH_NORM,
            )));
        }
    }

    /// `R_FunnelSprite` (`hw.dll` `0x101b2680`): a grid of glows that fall into `position`, or
    /// rise from it (`reverse`).
    fn funnel_sprite(&mut self, s: &mut Spawn, position: Vec3, sprite: u16, reverse: bool) {
        for i in -4..=4 {
            for j in -4..=4 {
                let height = s.rng.float(100.0, 800.0) + position.z;
                let far = Vec3::new(
                    position.x + (i * 64) as f32,
                    position.y + (j * 64) as f32,
                    height,
                );
                let (from, to) = if reverse {
                    (position, far)
                } else {
                    (far, position)
                };
                let model = ModelRef::Precached(sprite);
                let Some(t) = self.alloc(from, model, s.world, s.now) else {
                    return;
                };
                t.flags = ftent::FADEOUT | ftent::ROTATE;
                t.render_mode = RenderMode::Glow;
                t.render_fx = renderfx::NO_DISSIPATION;
                t.render_amt = 200.0;
                t.base_render_amt = 200.0;
                t.framerate = s.rng.float(0.1, 0.4);
                t.fade_speed = 2.0;
                let speed = (height * 0.125).max(64.0) + s.rng.float(64.0, 128.0);
                let way = to - from;
                t.velocity = way.normalize_or_zero() * speed;
                t.die = s.now + f64::from(way.length() / speed) - 0.5;
            }
        }
    }

    /// One bubble of `R_Bubbles` / `R_BubbleTrail` (`hw.dll` `0x101b1c80`, `0x101b1a70`).
    fn bubble(
        &mut self,
        s: &mut Spawn,
        position: Vec3,
        bottom: f32,
        height: f32,
        model: u16,
        speed: f32,
    ) {
        let model = ModelRef::Precached(model);
        let Some(t) = self.alloc(position, model, s.world, s.now) else {
            return;
        };
        t.flags |= ftent::SINEWAVE;
        t.wave_origin = position.truncate();
        let angle = s.rng.long(-3, 3) as f32;
        let rise = s.rng.long(80, 140) as f32;
        t.velocity = Vec3::new(angle.cos() * speed, angle.sin() * speed, rise);
        t.die = s.now + f64::from((height - (position.z - bottom)) / rise) - 0.1;
        t.frame = s.rng.long(0, t.frame_max as i32) as f32;
        t.render_mode = RenderMode::TransAlpha;
        t.render_amt = 255.0;
        t.scale = 1.0 / s.rng.float(2.0, 5.0);
    }

    /// `R_FizzEffect` (`hw.dll` `0x101b23e0`): bubbles from the floor of a brush model that rise
    /// to its top and drift with its current.
    fn fizz(&mut self, s: &mut Spawn, entity: u16, model: u16, density: u8) {
        let Some(source) = s.world.fizz_source(entity) else {
            return;
        };
        if model == 0 {
            return;
        }
        if !s.precache.models.contains_key(&model) {
            self.missing_models = self.missing_models.saturating_add(1);
            return;
        }
        let size = source.maxs - source.mins;
        let [high, low, back] = source.color;
        let mut current = f32::from(high) * 256.0 + f32::from(low);
        if back != 0 {
            current = -current;
        }
        let (sin, cos) = source.yaw.to_radians().sin_cos();
        for _ in 0..=density {
            let at = Vec3::new(
                source.mins.x + s.rng.long(0, size.x as i32 - 1) as f32,
                source.mins.y + s.rng.long(0, size.y as i32 - 1) as f32,
                source.mins.z,
            );
            let Some(t) = self.alloc(at, ModelRef::Precached(model), s.world, s.now) else {
                return;
            };
            t.flags |= ftent::SINEWAVE;
            t.wave_origin = at.truncate();
            let rise = s.rng.long(80, 140) as f32;
            t.velocity = Vec3::new(cos * current, sin * current, rise);
            t.die = s.now + f64::from(size.z / rise) - 0.1;
            t.frame = s.rng.long(0, t.frame_max as i32) as f32;
            t.scale = 1.0 / s.rng.float(2.0, 5.0);
            t.render_mode = RenderMode::TransAlpha;
            t.render_amt = 255.0;
        }
    }

    /// `R_FireField` (`hw.dll` `0x101b2120`).
    #[allow(clippy::too_many_arguments)]
    fn fire_field(
        &mut self,
        s: &mut Spawn,
        position: Vec3,
        radius: f32,
        model: u16,
        count: i32,
        flags: u8,
        life: f32,
    ) {
        const ALL_FLOAT: u8 = 1;
        const SOME_FLOAT: u8 = 2;
        const LOOP: u8 = 4;
        const ALPHA: u8 = 8;
        const PLANAR: u8 = 16;
        const ADDITIVE: u8 = 32;
        for _ in 0..count {
            let mut at = position;
            at.x += s.rng.float(-radius, radius);
            at.y += s.rng.float(-radius, radius);
            if flags & PLANAR == 0 {
                at.z += s.rng.float(-radius, radius);
            }
            let model = ModelRef::Precached(model);
            let Some(t) = self.alloc(at, model, s.world, s.now) else {
                return;
            };
            if flags & ALPHA != 0 {
                t.render_mode = RenderMode::TransAlpha;
                t.render_fx = renderfx::NO_DISSIPATION;
                t.render_amt = 128.0;
                t.base_render_amt = 128.0;
            } else if flags & ADDITIVE != 0 {
                t.render_mode = RenderMode::TransAdd;
                t.render_amt = 180.0;
            } else {
                t.render_fx = renderfx::NO_DISSIPATION;
                t.render_amt = 255.0;
                t.base_render_amt = 255.0;
            }
            t.framerate = s.rng.float(0.75, 1.25);
            let life = s.rng.float(-0.25, 0.5) + life;
            t.die = s.now + f64::from(life);
            t.frame_end = t.frame_max as f32;
            if t.frame_max > 1 {
                t.flags |= ftent::SPRANIMATE;
                if flags & LOOP != 0 {
                    t.flags |= ftent::SPRANIMATELOOP;
                    t.framerate = 15.0;
                } else {
                    t.framerate = t.frame_end / life;
                }
            }
            if flags & ALL_FLOAT != 0 || (flags & SOME_FLOAT != 0 && s.rng.long(0, 1) == 0) {
                t.velocity.z = s.rng.float(10.0, 30.0);
            }
        }
    }

    // ---- svc_temp_entity ---------------------------------------------------------------

    /// `CL_ParseTempEntity`: spawns what one decoded `svc_temp_entity` asks for. An effect
    /// this client has no recipe for is ignored; its bytes were consumed by the stream parser.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_effect(
        &mut self,
        effect: &TempEffect,
        now: f64,
        precache: &PrecacheTables,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        sounds: &mut SoundQueue,
    ) {
        let mut s = Spawn {
            now,
            world,
            precache,
            rng,
            sounds,
        };
        match effect {
            TempEffect::Gunshot { position } => {
                ricochet_sound(&mut s, *position);
                self.push_effect(RenderEffect::Particles(ParticleEffect::Gunshot {
                    position: *position,
                    count: 20,
                }));
            }
            TempEffect::Explosion {
                position,
                sprite,
                scale,
                framerate,
                flags,
            } => self.explosion(
                &mut s,
                *position,
                *sprite,
                f32::from(*scale) * 0.1,
                f32::from(*framerate),
                *flags,
            ),
            TempEffect::Smoke {
                position,
                sprite,
                scale,
                framerate,
            } => {
                if let Some(i) =
                    self.default_sprite(&mut s, *position, *sprite, f32::from(*framerate))
                {
                    // `R_Sprite_Smoke`.
                    let grey = s.rng.long(20, 35) as u8;
                    let t = &mut self.active[i];
                    t.render_mode = RenderMode::TransAlpha;
                    t.render_fx = renderfx::NONE;
                    t.render_amt = 255.0;
                    t.velocity.z = 30.0;
                    t.render_color = [grey; 3];
                    t.origin.z += 20.0;
                    t.scale = f32::from(*scale) * 0.1;
                }
            }
            TempEffect::Sparks { position } => self.spark_effect(&mut s, *position),
            TempEffect::Explosion2 {
                position,
                color,
                count,
            } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::Explosion2 {
                    position: *position,
                    color: *color,
                    count: *count,
                }));
                // hw.dll `0x101afaa0` (TE_EXPLOSION2): `R_AllocDlight(0)` zeroes the 0x28 byte
                // struct (`0x101a0fc0`) and the case writes only origin, radius 350, die
                // `time + 0.5` and decay 300: the light is black in retail too (GAP-120).
                self.push_effect(RenderEffect::Light(DynamicLight {
                    key: 0,
                    entity_light: false,
                    origin: *position,
                    radius: 350.0,
                    color: [0, 0, 0],
                    die: now + 0.5,
                    decay: 300.0,
                }));
                s.sounds.push(SoundCommand::Start(SoundStart::by_name(
                    EXPLODE_SOUNDS[0],
                    0,
                    chan::AUTO,
                    *position,
                    1.0,
                    1.0,
                    PITCH_NORM,
                )));
            }
            TempEffect::BspDecal {
                position,
                decal,
                entity,
                model,
            } => self.push_effect(decal_effect(
                precache,
                *position,
                *decal,
                *entity,
                model.unwrap_or(0),
                true,
            )),
            TempEffect::Decal {
                position,
                decal,
                entity,
            } => self.push_effect(decal_effect(
                precache,
                *position,
                u16::from(*decal),
                *entity,
                0,
                false,
            )),
            TempEffect::DecalHigh {
                position,
                decal,
                entity,
            } => self.push_effect(decal_effect(
                precache,
                *position,
                u16::from(*decal) + 256,
                *entity,
                0,
                false,
            )),
            TempEffect::WorldDecal { position, decal } => self.push_effect(decal_effect(
                precache,
                *position,
                u16::from(*decal),
                0,
                0,
                false,
            )),
            TempEffect::WorldDecalHigh { position, decal } => self.push_effect(decal_effect(
                precache,
                *position,
                u16::from(*decal) + 256,
                0,
                0,
                false,
            )),
            TempEffect::GunshotDecal {
                position,
                entity,
                decal,
            } => {
                let eff = decal_effect(precache, *position, u16::from(*decal), *entity, 0, false);
                self.push_effect(eff);
                self.push_effect(RenderEffect::Particles(ParticleEffect::BulletImpact {
                    position: *position,
                }));
                // `flags = COM_RandomLong( 0, 0x7fff ); if( flags < 0x3fff ) ...`: about half
                // of the hits ricochet, with the sound `flags % count`.
                let roll = s.rng.long(0, 0x7fff);
                if roll < 0x3fff {
                    let name = RICOCHET_SOUNDS[roll as usize % RICOCHET_SOUNDS.len()];
                    s.sounds.push(SoundCommand::Start(SoundStart::by_name(
                        name,
                        0,
                        chan::AUTO,
                        *position,
                        1.0,
                        1.0,
                        100,
                    )));
                }
            }
            TempEffect::Sprite {
                position,
                sprite,
                scale,
                brightness,
            } => self.temp_sprite(
                &mut s,
                *position,
                Vec3::ZERO,
                f32::from(*scale) * 0.1,
                *sprite,
                RenderMode::TransAdd,
                renderfx::NONE,
                f32::from(*brightness) / 255.0,
                0.0,
                ftent::SPRANIMATE,
            ),
            TempEffect::GlowSprite {
                position,
                model,
                life,
                scale,
                brightness,
            } => self.temp_sprite(
                &mut s,
                *position,
                Vec3::ZERO,
                f32::from(*scale) * 0.1,
                *model,
                RenderMode::Glow,
                renderfx::NO_DISSIPATION,
                f32::from(*brightness) / 255.0,
                f32::from(*life) * 0.1,
                ftent::FADEOUT,
            ),
            TempEffect::StreakSplash {
                start,
                direction,
                color,
                count,
                speed,
                random_velocity,
            } => self.push_effect(RenderEffect::Particles(ParticleEffect::StreakSplash {
                start: *start,
                direction: *direction,
                color: *color,
                count: *count,
                speed: f32::from(*speed),
                random_velocity: *random_velocity,
            })),
            TempEffect::Dlight {
                position,
                radius,
                color,
                life,
                decay,
            } => self.push_effect(RenderEffect::Light(DynamicLight {
                key: 0,
                entity_light: false,
                origin: *position,
                radius: f32::from(*radius) * 10.0,
                color: *color,
                die: now + f64::from(f32::from(*life) * 0.1),
                decay: f32::from(*decay) * 10.0,
            })),
            TempEffect::Elight {
                entity,
                position,
                radius,
                color,
                life,
                decay,
            } => {
                let life_s = f32::from(*life) * 0.1;
                self.push_effect(RenderEffect::Light(DynamicLight {
                    key: *entity,
                    entity_light: true,
                    origin: *position,
                    radius: *radius,
                    color: *color,
                    die: now + f64::from(life_s),
                    decay: if life_s != 0.0 {
                        *decay / life_s
                    } else {
                        *decay
                    },
                }));
            }
            TempEffect::BloodStream {
                origin,
                direction,
                color,
                count,
            } => self.push_effect(RenderEffect::Particles(ParticleEffect::BloodStream {
                origin: *origin,
                direction: *direction,
                color: *color,
                count: *count,
            })),
            TempEffect::BloodSprite {
                position,
                spray,
                drop,
                color,
                scale,
            } => self.blood_sprite(&mut s, *position, *color, *spray, *drop, f32::from(*scale)),
            TempEffect::BreakModel {
                position,
                size,
                velocity,
                random_velocity,
                model,
                count,
                life,
                flags,
            } => self.break_model(
                &mut s,
                *position,
                *size,
                *velocity,
                f32::from(*random_velocity) * 10.0,
                f32::from(*life) * 0.1,
                i32::from(*count),
                *model,
                *flags,
            ),
            TempEffect::BeamPoints { .. }
            | TempEffect::BeamEntPoint { .. }
            | TempEffect::BeamEnts { .. }
            | TempEffect::BeamFollow { .. }
            | TempEffect::KillBeam { .. }
            | TempEffect::Tracer { .. }
            | TempEffect::Lightning { .. }
            | TempEffect::BeamSprite { .. }
            | TempEffect::BeamTorus { .. }
            | TempEffect::BeamDisk { .. }
            | TempEffect::BeamCylinder { .. }
            | TempEffect::BeamRing { .. } => self.push_effect(RenderEffect::Beam {
                time: now,
                effect: effect.clone(),
            }),
            TempEffect::Fizz {
                entity,
                model,
                density,
            } => self.fizz(&mut s, *entity, *model, *density),
            TempEffect::TarExplosion { position } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::TarExplosion {
                    position: *position,
                }));
                s.sounds.push(SoundCommand::Start(SoundStart::by_name(
                    EXPLODE_SOUNDS[0],
                    0,
                    chan::AUTO,
                    *position,
                    1.0,
                    1.0,
                    PITCH_NORM,
                )));
            }
            TempEffect::LavaSplash { position } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::LavaSplash {
                    position: *position,
                }));
            }
            TempEffect::Teleport { position } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::Teleport {
                    position: *position,
                }));
            }
            TempEffect::Implosion {
                position,
                radius,
                count,
                life,
            } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::Implosion {
                    position: *position,
                    radius: *radius,
                    count: *count,
                    life: f32::from(*life) * 0.1,
                }));
            }
            TempEffect::SpriteTrail {
                start,
                end,
                sprite,
                count,
                life,
                scale,
                noise,
                speed,
            } => {
                if !s.precache.models.contains_key(sprite) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    // `R_Sprite_Trail` (`hw.dll` `0x101b4380`).
                    let dir = (*end - *start).normalize_or_zero();
                    let spread = f32::from(*noise) * 10.0 / 256.0;
                    let life = f64::from(*life) * 0.1;
                    let last = (f32::from(*count) - 1.0).max(1.0);
                    for i in 0..*count {
                        let at = start.lerp(*end, f32::from(i) / last);
                        let model = ModelRef::Precached(*sprite);
                        let Some(t) = self.alloc(at, model, s.world, now) else {
                            break;
                        };
                        t.flags |= ftent::COLLIDEWORLD
                            | ftent::SPRCYCLE
                            | ftent::FADEOUT
                            | ftent::SLOWGRAVITY;
                        t.velocity = dir * f32::from(*speed) * 10.0
                            + Vec3::new(
                                s.rng.long(-127, 128) as f32,
                                s.rng.long(-127, 128) as f32,
                                s.rng.long(-127, 128) as f32,
                            ) * spread;
                        t.render_mode = RenderMode::Glow;
                        t.render_fx = renderfx::NO_DISSIPATION;
                        t.render_amt = 255.0;
                        t.base_render_amt = 255.0;
                        t.scale = if *scale == 0 {
                            1.0
                        } else {
                            f32::from(*scale) * 0.1
                        };
                        t.die = now + life + f64::from(s.rng.float(0.0, 4.0));
                        t.frame = s.rng.long(0, t.frame_max as i32) as f32;
                    }
                }
            }
            // Text goes to the HUD, not to the pool.
            TempEffect::TextMessage { .. } => {}
            TempEffect::Line {
                start,
                end,
                life,
                color,
            } => self.push_effect(RenderEffect::Particles(ParticleEffect::Line {
                start: *start,
                end: *end,
                life: f32::from(*life) * 0.1,
                color: *color,
            })),
            TempEffect::Box {
                min,
                max,
                life,
                color,
            } => self.push_effect(RenderEffect::Particles(ParticleEffect::Box {
                min: *min,
                max: *max,
                life: f32::from(*life) * 0.1,
                color: *color,
            })),
            TempEffect::LargeFunnel {
                position,
                sprite,
                flags,
            } => {
                if s.precache.models.contains_key(sprite) {
                    self.funnel_sprite(&mut s, *position, *sprite, *flags != 0);
                }
                self.push_effect(RenderEffect::Particles(ParticleEffect::LargeFunnel {
                    position: *position,
                    flags: *flags,
                }));
            }
            TempEffect::ShowLine { start, end } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::ShowLine {
                    start: *start,
                    end: *end,
                }));
            }
            TempEffect::Blood {
                origin,
                direction,
                color,
                speed,
            } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::Blood {
                    origin: *origin,
                    direction: *direction,
                    color: *color,
                    speed: *speed,
                }));
            }
            TempEffect::Model {
                position,
                velocity,
                angle,
                model,
                sound_type,
                life,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    let yaw = f32::from(*angle) * (360.0 / 256.0);
                    self.spawn_temp_model(
                        *position,
                        *velocity,
                        Vec3::new(0.0, yaw, 0.0),
                        f32::from(*life) * 0.1,
                        ModelRef::Precached(*model),
                        *sound_type,
                        s.world,
                        s.rng,
                        now,
                    );
                }
            }
            TempEffect::ExplodeModel {
                position,
                velocity,
                model,
                count,
                life,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    // `R_TempSphereModel` (`hw.dll` `0x101b4820`).
                    for i in 0..*count {
                        let model = ModelRef::Precached(*model);
                        let Some(t) = self.alloc(*position, model, s.world, now) else {
                            break;
                        };
                        t.body = s.rng.long(0, t.frame_max as i32) as u32;
                        t.flags |= ftent::COLLIDEWORLD | ftent::FLICKER;
                        t.flags |= if s.rng.long(0, 255) < 10 {
                            ftent::SLOWGRAVITY
                        } else {
                            ftent::GRAVITY
                        };
                        if s.rng.long(0, 255) < 220 {
                            t.flags |= ftent::ROTATE;
                            t.angular_velocity = Vec3::new(
                                s.rng.float(-256.0, -255.0),
                                s.rng.float(-256.0, -255.0),
                                s.rng.float(-256.0, -255.0),
                            );
                        }
                        if s.rng.long(0, 255) < 100 {
                            t.flags |= ftent::SMOKETRAIL;
                        }
                        t.piece = (i & 31) as u8;
                        t.velocity = Vec3::new(
                            s.rng.float(-1.0, 1.0),
                            s.rng.float(-1.0, 1.0),
                            s.rng.float(-1.0, 1.0),
                        )
                        .normalize_or_zero()
                            * *velocity;
                        t.die = now + f64::from(*life) * 0.1;
                    }
                }
            }
            TempEffect::SpriteSpray {
                position,
                direction,
                sprite,
                count,
                speed,
                noise,
            } => {
                if !s.precache.models.contains_key(sprite) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    // `R_Sprite_Spray` (`hw.dll` `0x101b4160`).
                    for _ in 0..*count {
                        let model = ModelRef::Precached(*sprite);
                        let Some(t) = self.alloc(*position, model, s.world, now) else {
                            break;
                        };
                        t.flags |= ftent::FADEOUT | ftent::SLOWGRAVITY;
                        t.render_mode = RenderMode::TransAlpha;
                        t.render_fx = renderfx::NO_DISSIPATION;
                        t.render_amt = 255.0;
                        t.base_render_amt = 255.0;
                        t.framerate = 0.5;
                        t.fade_speed = 2.0;
                        t.velocity = spray_velocity(
                            *direction,
                            f32::from(*speed) * 2.0,
                            f32::from(*noise) / 100.0,
                            s.rng,
                        );
                        t.die = now + 0.35;
                        t.frame = s.rng.long(0, t.frame_max as i32) as f32;
                    }
                }
            }
            TempEffect::ArmorRicochet { position, scale } => {
                self.ricochet_sprite(*position, f32::from(*scale) * 0.1, s.world, s.rng, now);
                ricochet_sound(&mut s, *position);
            }
            TempEffect::PlayerDecal {
                player,
                position,
                entity,
                decal,
            } => {
                self.push_effect(RenderEffect::PlayerDecal {
                    player: *player,
                    position: *position,
                    entity: *entity,
                    decal: *decal,
                });
            }
            TempEffect::Bubbles {
                mins,
                maxs,
                height,
                model,
                count,
                speed,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    for _ in 0..*count {
                        let pos = Vec3::new(
                            s.rng.long(mins.x as i32, maxs.x as i32) as f32,
                            s.rng.long(mins.y as i32, maxs.y as i32) as f32,
                            s.rng.long(mins.z as i32, maxs.z as i32) as f32,
                        );
                        self.bubble(&mut s, pos, mins.z, *height, *model, *speed);
                    }
                }
            }
            TempEffect::BubbleTrail {
                mins,
                maxs,
                height,
                model,
                count,
                speed,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    for _ in 0..*count {
                        let pos = mins.lerp(*maxs, s.rng.float(0.0, 1.0));
                        self.bubble(&mut s, pos, mins.z, *height, *model, *speed);
                    }
                }
            }
            TempEffect::Projectile {
                position,
                velocity,
                model,
                life,
                owner: _,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else if let Some(t) =
                    self.alloc(*position, ModelRef::Precached(*model), s.world, now)
                {
                    // `R_Projectile`; the owner it may pass through is not looked at.
                    t.velocity = *velocity;
                    t.flags |= ftent::COLLIDEALL | ftent::PERSIST | ftent::COLLIDEKILL;
                    t.die = now + f64::from(*life) * 0.1;
                }
            }
            TempEffect::Spray {
                position,
                direction,
                model,
                count,
                speed,
                noise,
                rendermode,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    let mode = match *rendermode {
                        1 => RenderMode::TransColor,
                        2 => RenderMode::TransTexture,
                        3 => RenderMode::Glow,
                        4 => RenderMode::TransAlpha,
                        5 => RenderMode::TransAdd,
                        _ => RenderMode::Normal,
                    };
                    // `R_Spray` (`hw.dll` `0x101b3ce0`).
                    for _ in 0..*count {
                        let model = ModelRef::Precached(*model);
                        let Some(t) = self.alloc(*position, model, s.world, now) else {
                            break;
                        };
                        t.flags |= ftent::SLOWGRAVITY | ftent::COLLIDEWORLD;
                        t.render_mode = mode;
                        t.render_fx = renderfx::NO_DISSIPATION;
                        t.render_amt = 255.0;
                        t.base_render_amt = 255.0;
                        t.framerate = 1.0;
                        t.die = now + 0.35;
                        if t.frame_max > 1 {
                            t.flags |= ftent::SPRANIMATE;
                            t.framerate = 10.0;
                            t.die = now + f64::from(t.frame_max) * 0.1;
                        }
                        t.frame_end = t.frame_max as f32;
                        t.velocity = spray_velocity(
                            *direction,
                            f32::from(*speed),
                            f32::from(*noise) / 100.0,
                            s.rng,
                        );
                    }
                }
            }
            TempEffect::PlayerSprites {
                entity,
                model,
                count,
                variance,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    // `R_PlayerSprites` (`hw.dll` `0x101b3420`): the first piece flies off, the
                    // others stay with the player.
                    for i in 0..*count {
                        let offset = Vec3::new(
                            s.rng.float(-10.0, 10.0),
                            s.rng.float(-10.0, 10.0),
                            s.rng.float(-20.0, 36.0),
                        );
                        let model = ModelRef::Precached(*model);
                        let at = s.world.entity_origin(*entity).unwrap_or(Vec3::ZERO) + offset;
                        let Some(t) = self.alloc(at, model, s.world, now) else {
                            break;
                        };
                        t.attachment_offset = offset;
                        if i == 0 {
                            t.velocity = offset.normalize_or_zero() * 60.0;
                            t.velocity.z = s.rng.float(20.0, 60.0);
                        } else {
                            t.flags |= ftent::PLYRATTACHMENT;
                            t.client_entity = *entity;
                        }
                        t.render_amt = 255.0;
                        t.base_render_amt = 255.0;
                        t.render_fx = renderfx::NO_DISSIPATION;
                        t.framerate = s.rng.float(1.0 - f32::from(*variance) / 100.0, 1.0);
                        t.die = now + 0.35;
                        if t.frame_max > 1 {
                            t.flags |= ftent::SPRANIMATE;
                            t.framerate = 20.0;
                            t.die = now + f64::from(t.frame_max) * 0.05;
                        }
                        t.frame_end = t.frame_max as f32;
                    }
                }
            }
            TempEffect::ParticleBurst {
                position,
                radius,
                color,
                duration,
            } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::ParticleBurst {
                    position: *position,
                    radius: *radius,
                    color: *color,
                    duration: f32::from(*duration) * 0.1,
                }));
            }
            TempEffect::FireField {
                position,
                radius,
                model,
                count,
                flags,
                life,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else {
                    self.fire_field(
                        &mut s,
                        *position,
                        f32::from(*radius),
                        *model,
                        i32::from(*count),
                        *flags,
                        f32::from(*life) * 0.1,
                    );
                }
            }
            TempEffect::PlayerAttachment {
                entity,
                offset_z,
                model,
                life,
            } => {
                if !s.precache.models.contains_key(model) {
                    self.missing_models = self.missing_models.saturating_add(1);
                } else if let Some(t) =
                    self.alloc(Vec3::ZERO, ModelRef::Precached(*model), s.world, now)
                {
                    // `R_AttachTentToPlayer`.
                    t.client_entity = u16::from(*entity);
                    t.attachment_offset = Vec3::new(0.0, 0.0, *offset_z);
                    t.render_amt = 255.0;
                    t.base_render_amt = 255.0;
                    t.render_fx = renderfx::NO_DISSIPATION;
                    t.framerate = 1.0;
                    t.flags |= ftent::PLYRATTACHMENT | ftent::PERSIST;
                    if s.world.is_sprite(&t.model) {
                        t.flags |= ftent::SPRANIMATE | ftent::SPRANIMATELOOP;
                        t.framerate = 10.0;
                    }
                    t.die = now + f64::from(*life) * 0.1;
                }
            }
            TempEffect::KillPlayerAttachments { entity } => {
                self.kill_player_attachments(*entity);
            }
            TempEffect::MultiGunshot {
                origin,
                direction,
                x_noise,
                y_noise,
                count,
                decal,
            } => {
                // `R_MultiGunshot` (`hw.dll` `0x101b2e50`): every shot is a circular-gaussian pellet traced 4096 units
                // out of `origin`; each one that hits the world throws impact particles and
                // paints the message's decal, and two in four whine. The message carries the
                // direction in tenths and the spread in hundredths. `VectorAngles` counts the pitch
                // up and `AngleVectors` down, so of a slanted shot the upward spread leans the
                // wrong way in retail too.
                let direction = *direction / 10.0;
                let (x_noise, y_noise) = (*x_noise / 100.0, *y_noise / 100.0);
                let (_, right, up) =
                    cs_pm::pm::math::angle_vectors(crate::interp::vector_angles(direction));
                for i in 0..*count {
                    let (x, y) = loop {
                        let x = s.rng.float(-0.5, 0.5) + s.rng.float(-0.5, 0.5);
                        let y = s.rng.float(-0.5, 0.5) + s.rng.float(-0.5, 0.5);
                        if x * x + y * y <= 1.0 {
                            break (x, y);
                        }
                    };
                    let dir = direction + right * (x * x_noise) + up * (y * y_noise);
                    let end = *origin + dir * 4096.0;
                    if let Some(hit) = s.world.trace_line(*origin, end)
                        && hit.fraction < 1.0
                    {
                        if i & 2 != 0 {
                            ricochet_sound(&mut s, hit.end);
                        }
                        self.push_effect(RenderEffect::Particles(ParticleEffect::BulletImpact {
                            position: hit.end,
                        }));
                        self.push_effect(decal_effect(
                            s.precache,
                            hit.end,
                            u16::from(*decal),
                            0,
                            0,
                            false,
                        ));
                    }
                }
            }
            TempEffect::UserTracer {
                origin,
                velocity,
                life,
                color,
                length,
            } => {
                self.push_effect(RenderEffect::Particles(ParticleEffect::UserTracer {
                    origin: *origin,
                    velocity: *velocity,
                    life: f32::from(*life) * 0.1,
                    color: *color,
                    length: *length,
                }));
            }
            TempEffect::Other { .. } => {}
        }
    }

    // ---- the per-frame update ----------------------------------------------------------

    /// `HUD_TempEntUpdate` (`client.dll` `0x10048c90`): one step of every live entry.
    pub fn update(
        &mut self,
        clock: TempEntClock,
        world: &dyn FxWorld,
        rng: &mut FxRandom,
        sounds: &mut SoundQueue,
    ) {
        self.frame = (self.frame + 1) & 31;
        if clock.frametime.is_nan() || clock.frametime <= 0.0 {
            // The game stands still: everything is drawn where it is.
            for t in self.active.iter_mut().filter(|t| t.smoke.is_none()) {
                t.drawn = t.in_view(world);
            }
            return;
        }
        let mut step = Step {
            time: clock.time,
            dt: clock.frametime,
            gravity: if clock.gravity.is_finite() {
                clock.gravity
            } else {
                800.0
            },
            frame: self.frame,
            steps: self.steps,
            corpse_stay: self.corpse_stay,
            world,
            rng,
            sounds,
            wobble: &mut self.puff_wobble,
            emitted: Vec::new(),
            sparks: Vec::new(),
        };
        self.active.retain_mut(|t| {
            if t.smoke.is_some() {
                return true;
            }
            t.drawn = false;
            step.entry(t)
        });
        let Step {
            emitted, sparks, ..
        } = step;
        for fx in emitted {
            self.push_effect(fx);
        }
        for position in sparks {
            self.push_effect(RenderEffect::Particles(ParticleEffect::Sparks { position }));
            let scale = rng.float(0.5, 1.0);
            self.ricochet_sprite(position, scale, world, rng, clock.time);
        }
    }

    /// One step of the clouds of smoke grenades. particleman.dll `0x10003260` moves them while it
    /// draws, after the events of the frame: a burst moves and shows in the frame it is made in.
    /// The puffs a puff makes wait for the next frame.
    pub fn update_smoke(&mut self, clock: TempEntClock, world: &dyn FxWorld, rng: &mut FxRandom) {
        let moves = clock.frametime > 0.0;
        let steps = self.steps;
        let mut second_rings: Vec<Vec3> = Vec::new();
        self.active.retain_mut(|t| {
            if t.smoke.is_none() {
                return true;
            }
            t.drawn = true;
            !moves || smoke_think(t, clock, steps, world, &mut second_rings)
        });
        for origin in second_rings {
            self.spawn_smoke_second_ring(origin, world, rng, clock.time);
        }
    }
}

/// What one update of the pool works with.
struct Step<'a> {
    time: f64,
    dt: f32,
    gravity: f32,
    frame: u8,
    steps: u32,
    corpse_stay: f64,
    world: &'a dyn FxWorld,
    rng: &'a mut FxRandom,
    sounds: &'a mut SoundQueue,
    wobble: &'a mut PuffWobble,
    emitted: Vec<RenderEffect>,
    sparks: Vec<Vec3>,
}

impl Step<'_> {
    /// Moves one entry; `false` removes it.
    fn entry(&mut self, t: &mut TempEnt) -> bool {
        let (time, dt) = (self.time, self.dt);
        // A fading entry lives on after its time: it loses `fade_speed` of its opacity a second.
        let life = (t.die - time) as f32;
        if life < 0.0 {
            if !t.has(ftent::FADEOUT) {
                return false;
            }
            if t.render_mode == RenderMode::Normal {
                t.render_mode = RenderMode::TransTexture;
            }
            t.render_amt = (t.base_render_amt * (1.0 + life * t.fade_speed)).trunc();
            if t.render_amt <= 0.0 {
                return false;
            }
        }
        let prev = t.origin;
        self.travel(t);
        // An animation that ends hides the entry in the same frame.
        if t.has(ftent::SPRANIMATE) {
            t.frame += dt * t.framerate;
            if t.frame >= t.frame_end {
                t.frame -= t.frame.trunc();
                if t.has(ftent::SPECIAL) {
                    return true;
                }
                if !t.has(ftent::SPRANIMATELOOP) {
                    t.die = time;
                    return true;
                }
            }
        } else if t.has(ftent::SPRCYCLE) {
            t.frame += dt * 10.0;
            if t.frame >= t.frame_end {
                t.frame -= t.frame.trunc();
            }
        }
        if t.has(ftent::ROTATE) {
            t.angles += t.angular_velocity * dt;
        }
        self.collide(t, prev);
        if t.has(ftent::FLICKER) && self.frame == t.piece {
            self.emitted.push(RenderEffect::Light(DynamicLight {
                key: 0,
                entity_light: false,
                origin: t.origin,
                radius: 60.0,
                color: [255, 120, 0],
                die: time + 0.01,
                decay: 0.0,
            }));
        }
        if t.has(ftent::SMOKETRAIL) {
            self.emitted
                .push(RenderEffect::Particles(ParticleEffect::SmokeTrail {
                    start: prev,
                    end: t.origin,
                }));
        }
        if !t.has(ftent::NOPHYSICS) {
            if t.has(ftent::GRAVITY) {
                t.velocity.z -= dt * self.gravity;
            } else if t.has(ftent::SLOWGRAVITY) {
                t.velocity.z -= dt * self.gravity * 0.5;
            }
        }
        if let Some(puff) = t.retail_puff {
            for _ in 0..self.steps {
                puff_callback(t, puff, self.wobble, self.rng);
            }
        }
        if t.render_fx == renderfx::FADE_SLOW {
            // `CL_FxBlend` takes one step of opacity in every frame it draws the entry.
            t.render_amt = (t.render_amt - self.steps as f32).max(0.0);
        }
        // client.dll `0x10002f50`: a body that is still there long after its time sinks.
        if let Some(c) = &t.corpse
            && time >= c.stay_until + 5.0 + self.corpse_stay
        {
            t.origin.z -= dt * 5.0;
        }
        t.drawn = t.in_view(self.world);
        if !t.drawn && !t.has(ftent::PERSIST) {
            t.flags &= !ftent::FADEOUT;
            t.die = time;
        }
        true
    }

    /// The entry's own motion, before it looks for something to hit.
    fn travel(&mut self, t: &mut TempEnt) {
        let (time, dt) = (self.time, self.dt);
        if t.has(ftent::SPARKSHOWER) {
            // It stays where it is and throws sparks every tenth of a second.
            if time > t.next_think {
                self.sparks.push(t.origin);
                t.framerate -= 0.1;
                if t.framerate > 0.0 {
                    t.die = time + 0.5;
                    t.next_think = time + 0.1;
                } else {
                    t.die = time;
                }
            }
        } else if t.has(ftent::PLYRATTACHMENT) {
            if let Some(origin) = self.world.entity_origin(t.client_entity) {
                t.origin = origin + t.attachment_offset;
            }
        } else if t.has(ftent::SINEWAVE) {
            t.wave_origin += t.velocity.truncate() * dt;
            let phase = f64::from(t.velocity.z);
            // The first wave has the rate `prevstate.frame`, which nothing sets.
            let sway = Vec3::new(
                phase.sin() as f32 * (t.framerate * 10.0),
                (phase + time * 5.5 + 0.7).sin() as f32 * (t.framerate * 8.0),
                0.0,
            );
            t.origin = t.wave_origin.extend(t.origin.z + t.velocity.z * dt) + sway;
        } else {
            t.origin += t.velocity * dt;
            if t.has(ftent::SPIRAL) {
                // The original adds the entry's address to the phase.
                let phase = f64::from(t.piece);
                t.origin.x += 8.0 * (time * 20.0 + phase).sin() as f32;
                t.origin.y += 4.0 * (time * 30.0 + phase).sin() as f32;
            }
        }
    }

    /// The part of the update for an entry that hits something on the way from `prev`.
    fn collide(&mut self, t: &mut TempEnt, prev: Vec3) {
        if !t.has(ftent::COLLIDEWORLD | ftent::COLLIDEALL) || t.has(ftent::NOPHYSICS) {
            return;
        }
        let to = if t.has(ftent::SPECIAL) && !t.has(ftent::COLLIDEALL) {
            prev + t.velocity.normalize_or_zero() * 36.0
        } else {
            t.origin
        };
        let Some(hit) = self
            .world
            .trace_line(prev, to)
            .filter(|h| h.fraction != 1.0)
        else {
            return;
        };
        let normal = hit.normal;
        // client.dll `0x10002da0`: a body on a floor stays where it is.
        if t.corpse.is_some() && normal.z > 0.0 {
            t.flags |= ftent::NOPHYSICS;
        }
        if t.has(ftent::SPARKSHOWER) && !t.has(ftent::COLLIDEALL) {
            t.velocity *= 0.6;
            if t.velocity.length() < 10.0 {
                t.framerate = 0.0;
            }
        }
        if t.retail_puff.is_some() {
            t.velocity = puff_hit_velocity(t.velocity, normal);
        }
        // The entry stops where it hit; the rest of the frame's way is lost.
        t.origin = prev + t.velocity * (hit.fraction * self.dt);
        t.bounces += 1;
        let mut damp = t.bounce_factor;
        if t.has(ftent::GRAVITY | ftent::SLOWGRAVITY) {
            damp *= 0.5;
            let rest = -self.dt * self.gravity * 3.0;
            if normal.z > 0.9 && t.velocity.z <= 0.0 && t.velocity.z >= rest {
                // It comes to rest on the floor, flat.
                damp = 0.0;
                t.flags &= !(ftent::ROTATE
                    | ftent::GRAVITY
                    | ftent::SLOWGRAVITY
                    | ftent::SMOKETRAIL
                    | ftent::COLLIDEWORLD);
                t.angles.x = 0.0;
                t.angles.z = 0.0;
            }
        }
        if damp > 0.0 {
            play_hit_sound(t, self.rng, self.sounds);
        }
        if t.has(ftent::COLLIDEKILL) {
            t.flags &= !ftent::FADEOUT;
            t.die = self.time;
            return;
        }
        if damp != 0.0 {
            t.velocity -= normal * (2.0 * t.velocity.dot(normal));
            t.angles.y = -t.angles.y;
        }
        if damp != 1.0 {
            t.velocity *= damp;
            if !t.has(ftent::SPECIAL) {
                t.angles *= 0.9;
            }
        }
    }
}

/// The random frame (a sprite) or body (a studio model) of a piece.
fn random_piece(t: &mut TempEnt, world: &dyn FxWorld, rng: &mut FxRandom) {
    let piece = rng.long(0, t.frame_max as i32);
    if world.is_sprite(&t.model) {
        t.frame = piece as f32;
    } else {
        t.body = piece as u32;
    }
}

/// The velocity of one piece of `R_Sprite_Spray` / `R_Spray`.
fn spray_velocity(direction: Vec3, speed: f32, noise: f32, rng: &mut FxRandom) -> Vec3 {
    let up = (noise * 1.5).min(1.0);
    let way = direction
        + Vec3::new(
            rng.float(-noise, noise),
            rng.float(-noise, noise),
            rng.float(0.0, up),
        );
    way * rng.float(speed * 0.8, speed * 1.2)
}

/// The `0.6` of particleman.dll `0x10003840` (a puff that hit the world keeps this much speed).
const SMOKE_HIT_SPEED_KEEP: f32 = 0.6;

/// particleman.dll `0x10003840`: what the world (nothing else, trace flags 10) does to a puff that
/// moved from `s.prev` to `t.origin`. A line that starts in a wall ends there (`EV_PlayerTrace`,
/// hw.dll `0x101e2dc0`), so a puff made inside a wall stops turning at once.
fn smoke_hit(t: &mut TempEnt, s: &mut SmokePuff, dt: f32, world: &dyn FxWorld) {
    if !s.collides {
        return;
    }
    let hit = if world.point_solid(s.prev) {
        Some((0.0, Vec3::ZERO))
    } else {
        let hit = world.trace_line(s.prev, t.origin);
        hit.filter(|h| h.fraction < 1.0)
            .map(|h| (h.fraction, h.normal))
    };
    if let Some((fraction, normal)) = hit {
        t.velocity *= SMOKE_HIT_SPEED_KEEP;
        if t.velocity.length() < 10.0 {
            t.velocity = Vec3::ZERO;
            s.spin = 0.0;
            s.collides = false;
        }
        t.origin = s.prev + t.velocity * (dt * fraction);
        if normal.z > 0.9 && t.velocity.z == 0.0 {
            t.velocity = Vec3::ZERO;
            s.spin = 0.0;
            s.collides = false;
        }
        t.velocity = (t.velocity - normal * (2.0 * t.velocity.dot(normal))) * 0.5;
        t.angles *= 0.9;
    }
    s.prev = t.origin;
}

/// One frame of a `CPartSmokeGrenade`: client.dll `0x1006a540` (think) and particleman.dll
/// `0x100048a0`: `0x10004390` (growth), `0x100047b0` (turn), `0x100036b0` (motion) and
/// `0x10003840` (world hit). Returns whether the puff lives on.
fn smoke_think(
    t: &mut TempEnt,
    clock: TempEntClock,
    steps: u32,
    world: &dyn FxWorld,
    second_rings: &mut Vec<Vec3>,
) -> bool {
    let (now, dt) = (clock.time, clock.frametime);
    let Some(mut s) = t.smoke.take() else {
        return true;
    };
    // The brightness only ever falls in the last 5 s: `+48` stays -1, so the original never makes
    // a puff brighter.
    let age = (now - s.start) as f32;
    if (s.die - now) <= 5.0 && s.alpha > 0.0 {
        for _ in 0..steps {
            s.alpha -= age * 0.1;
        }
    }
    if s.alpha <= 0.0 || now >= s.die {
        return false;
    }
    t.scale = (s.size + age * s.growth * 30.0) / 64.0;
    if s.spin != 0.0 {
        // The library starts at one degree (the `(0, 0, 1)` it is given as angles) and turns the
        // other way than a sprite's roll.
        t.angles.z = -(1.0 + age * s.spin.abs() * 30.0 * s.spin);
    }
    t.origin += t.velocity * dt;
    smoke_hit(t, &mut s, dt, world);
    if s.trigger != 0.0 && now >= s.trigger && !s.damped {
        s.damped = true;
        s.trigger = now + 0.2;
        if s.spawns_ring {
            second_rings.push(s.origin0);
        }
    }
    if s.trigger != 0.0 && now >= s.trigger && s.damped {
        s.trigger = 0.0;
        t.velocity *= 0.035;
    }
    t.render_amt = s.alpha;
    t.base_render_amt = s.alpha;
    t.smoke = Some(s);
    true
}

/// The per-frame callbacks of a `sub_100017D0` sprite: `0x10003240` (black smoke) and
/// `0x10002FB0` / `0x10003030` (the other kinds).
fn puff_callback(t: &mut TempEnt, puff: RetailPuff, wobble: &mut PuffWobble, rng: &mut FxRandom) {
    if puff.kind < puff_kind::WALL_PUFF {
        // `0x10003240`: a sprite at 75 or more loses one point one frame in ten; the scale
        // grows by 1/40 until it reaches `+352`.
        if t.render_amt >= 75.0 && rng.long(0, 9) == 0 {
            t.render_amt -= 1.0;
        }
        if puff.max_scale > t.scale {
            t.scale += t.scale / 40.0;
        }
        return;
    }
    let frame = t.frame;
    if frame > 7.0 {
        t.velocity.x *= 0.97;
        t.velocity.y *= 0.97;
        t.velocity.z = (t.velocity.z * 0.97 + 0.7).min(70.0);
    }
    if !puff.wobble || frame <= 6.0 {
        return;
    }
    for axis in 0..2 {
        let step = |amount: &mut f32| {
            *amount += 0.075;
            if *amount > 5.0 {
                *amount = 5.0;
            }
            *amount
        };
        let push = match wobble.dir[axis] {
            1 => step(&mut wobble.amount[axis]),
            0 => -step(&mut wobble.amount[axis]),
            _ => continue,
        };
        if axis == 0 {
            t.velocity.x += push;
        } else {
            t.velocity.y += push;
        }
    }
    // The y axis is rolled first, then x.
    for axis in [1usize, 0] {
        if rng.long(0, 10) == 0 && wobble.amount[axis] > 3.0 {
            wobble.amount[axis] = 0.0;
            wobble.dir[axis] = 1 - wobble.dir[axis];
        }
    }
}

/// client.dll `0x10002DC0`, the hit callback of a `sub_100017D0` sprite: the speed (at most
/// 2000, times 1.5) goes along `(u x N) x N`, that is minus the part of the direction that runs
/// along the surface.
fn puff_hit_velocity(velocity: Vec3, normal: Vec3) -> Vec3 {
    let speed = velocity.length();
    if speed == 0.0 {
        return Vec3::ZERO;
    }
    let u = velocity / speed;
    let c = u.cross(normal);
    c.cross(normal) * (speed.min(2000.0) * 1.5)
}

/// The files of each hit sound type are the stock game's (assumption).
fn hit_sound_list(kind: u8) -> Option<&'static [&'static str]> {
    Some(match kind {
        bounce::GLASS => &[
            "debris/glass1.wav",
            "debris/glass2.wav",
            "debris/glass3.wav",
        ],
        bounce::METAL => &[
            "debris/metal1.wav",
            "debris/metal2.wav",
            "debris/metal3.wav",
        ],
        bounce::FLESH => &[
            "debris/flesh1.wav",
            "debris/flesh2.wav",
            "debris/flesh3.wav",
            "debris/flesh5.wav",
            "debris/flesh6.wav",
            "debris/flesh7.wav",
        ],
        bounce::WOOD => &["debris/wood1.wav", "debris/wood2.wav", "debris/wood3.wav"],
        bounce::SHRAP => &RICOCHET_SOUNDS,
        bounce::CONCRETE => &[
            "debris/concrete1.wav",
            "debris/concrete2.wav",
            "debris/concrete3.wav",
        ],
        bounce::SHELL => &[
            "player/pl_shell1.wav",
            "player/pl_shell2.wav",
            "player/pl_shell3.wav",
        ],
        bounce::SHOTSHELL => &[
            "weapons/sshell1.wav",
            "weapons/sshell2.wav",
            "weapons/sshell3.wav",
        ],
        _ => return None,
    })
}

/// `hw.dll` `0x101b0df0`, called for every collision: the vertical speed alone sets chance and
/// volume. A shell at 200 units/s or more always clinks, a slower one 1 time in 4, any other
/// piece 1 time in 6. Entity -1 on the AUTO channel in retail, so they layer; the wire type has
/// no -1, and entity 0 on AUTO behaves the same.
fn play_hit_sound(t: &TempEnt, rng: &mut FxRandom, sounds: &mut SoundQueue) {
    let Some(list) = hit_sound_list(t.hit_sound) else {
        return;
    };
    let speed = (t.velocity.z as i32).unsigned_abs();
    let shell = matches!(t.hit_sound, bounce::SHELL | bounce::SHOTSHELL);
    let heard = if shell {
        speed >= 200 || rng.long(0, 3) == 0
    } else {
        rng.long(0, 5) == 0
    };
    if !heard {
        return;
    }
    let base = if t.hit_sound == bounce::SHOTSHELL {
        0.5
    } else {
        0.8
    };
    let full = if shell { 350.0 } else { 450.0 };
    let volume = (speed as f32 / full).min(1.0) * base;
    let pitch = if rng.long(0, 3) == 0 && !shell {
        rng.long(90, 124) as u8
    } else {
        PITCH_NORM
    };
    let name = list[rng.long(0, list.len() as i32 - 1) as usize];
    sounds.push(SoundCommand::Start(SoundStart::by_name(
        name,
        0,
        chan::AUTO,
        t.origin,
        volume,
        1.0,
        pitch,
    )));
}

/// `R_RicochetSound`: `S_StartSound( pos, 0, CHAN_AUTO, handle, VOL_NORM, 1.0, 100, 0 )`.
fn ricochet_sound(s: &mut Spawn, position: Vec3) {
    let name = RICOCHET_SOUNDS[s.rng.long(0, RICOCHET_SOUNDS.len() as i32 - 1) as usize];
    s.sounds.push(SoundCommand::Start(SoundStart::by_name(
        name,
        0,
        chan::AUTO,
        position,
        1.0,
        1.0,
        100,
    )));
}

fn decal_effect(
    precache: &PrecacheTables,
    position: Vec3,
    decal: u16,
    entity: u16,
    model: u16,
    permanent: bool,
) -> RenderEffect {
    RenderEffect::Decal {
        position,
        decal,
        decal_name: precache.decals.get(&decal).map(|e| e.name.clone()),
        entity,
        model,
        permanent,
    }
}

// The sound lists of Xash3D's `SoundList_*`. The files are the game's own; their names are not
// in the fetched sources and are the ones of the stock game (assumption).
const RICOCHET_SOUNDS: [&str; 5] = [
    "weapons/ric1.wav",
    "weapons/ric2.wav",
    "weapons/ric3.wav",
    "weapons/ric4.wav",
    "weapons/ric5.wav",
];
const EXPLODE_SOUNDS: [&str; 3] = [
    "weapons/explode3.wav",
    "weapons/explode4.wav",
    "weapons/explode5.wav",
];

#[cfg(test)]
mod tests {
    use super::*;
    use cs_proto48::messages::ResourceEntry;
    use cs_proto48::tempent as wire;

    fn precache_with_models(indices: &[u16]) -> PrecacheTables {
        let mut t = PrecacheTables::default();
        let entries: Vec<ResourceEntry> = indices
            .iter()
            .map(|&i| ResourceEntry {
                res_type: crate::resources::res_type::MODEL,
                filename: format!("sprites/s{i}.spr"),
                index: i,
                download_size: 0,
                flags: 0,
                md5: None,
                reserved: None,
            })
            .collect();
        t.add(&entries);
        t
    }

    /// A world whose floor is the plane `z = 0` and whose sprites have `frames` frames.
    struct Floor {
        frames: u32,
    }

    impl FxWorld for Floor {
        fn frame_count(&self, _m: &ModelRef) -> u32 {
            self.frames
        }

        fn trace_line(&self, from: Vec3, to: Vec3) -> Option<FxTrace> {
            if from.z > 0.0 && to.z <= 0.0 {
                let fraction = from.z / (from.z - to.z);
                Some(FxTrace {
                    fraction,
                    end: from + (to - from) * fraction,
                    normal: Vec3::Z,
                })
            } else {
                None
            }
        }
    }

    fn clock(time: f64) -> TempEntClock {
        TempEntClock {
            time,
            frametime: 0.05,
            gravity: 800.0,
        }
    }

    fn spawn(
        ents: &mut TempEnts,
        effect: &TempEffect,
        now: f64,
        precache: &PrecacheTables,
        world: &dyn FxWorld,
    ) -> SoundQueue {
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(7);
        ents.spawn_effect(effect, now, precache, world, &mut rng, &mut sounds);
        sounds
    }

    /// `hw.dll` `0x101b3ae0`: mode 3, fx 14, alpha 255, scale 1, 0.01 s, a random frame.
    #[test]
    fn every_fresh_seed_is_another_one() {
        let (a, b) = (fresh_seed(), fresh_seed());
        assert_ne!(a, b);
        assert_ne!(FxRandom::new(a).next_u32(), FxRandom::new(b).next_u32());
    }

    #[test]
    fn a_rocket_flare_glows_for_one_picture() {
        let mut pool = TempEnts::default();
        let mut rng = FxRandom::new(3);
        let mut frames = std::collections::BTreeSet::new();
        for _ in 0..200 {
            pool.clear();
            pool.rocket_flare(Vec3::X, 3, &mut rng, 5.0);
            let t = pool.render_list().next().expect("drawn at once");
            assert_eq!((t.render_mode, t.render_fx), (RenderMode::Glow, 14));
            assert_eq!((t.render_amt, t.scale, t.origin), (255.0, 1.0, Vec3::X));
            assert!((t.die - 5.01).abs() < 1e-9);
            frames.insert(t.frame as i32);
        }
        assert_eq!(frames.into_iter().collect::<Vec<_>>(), [0, 1, 2]);
        let mut sounds = SoundQueue::default();
        pool.update(clock(5.02), &NoWorld, &mut rng, &mut sounds);
        assert_eq!(pool.active().len(), 0);
    }

    #[test]
    fn tempents_expire() {
        let precache = precache_with_models(&[5]);
        let world = Floor { frames: 4 };
        let mut ents = TempEnts::default();
        // A glow sprite lives `life` tenths of a second.
        spawn(
            &mut ents,
            &TempEffect::GlowSprite {
                position: Vec3::new(1.0, 2.0, 3.0),
                model: 5,
                life: 10,
                scale: 5,
                brightness: 255,
            },
            100.0,
            &precache,
            &world,
        );
        assert_eq!(ents.active().len(), 1);
        let t = &ents.active()[0];
        assert_eq!(t.die, 101.0);
        assert!(t.has(ftent::FADEOUT));
        assert_eq!(t.render_mode, RenderMode::Glow);
        assert_eq!(t.scale, 0.5);

        let mut rng = FxRandom::new(1);
        let mut sounds = SoundQueue::default();
        // Opaque until `die`.
        ents.update(clock(100.9), &world, &mut rng, &mut sounds);
        assert_eq!(ents.active()[0].render_amt, 255.0);
        // Then it loses half of its opacity a second: int(255 * (1 - 0.1 * 0.5)).
        ents.update(clock(101.1), &world, &mut rng, &mut sounds);
        assert_eq!(ents.active()[0].render_amt, 242.0);
        ents.update(clock(102.9), &world, &mut rng, &mut sounds);
        assert_eq!(ents.active()[0].render_amt, 12.0);
        ents.update(clock(103.0), &world, &mut rng, &mut sounds);
        assert!(ents.active().is_empty());
    }

    fn body(ents: &mut TempEnts, origin: Vec3, world: &dyn FxWorld) {
        let corpse = Corpse {
            model: "leet".into(),
            path: None,
            team: 1,
            player_id: 2,
            sequence: 105,
            animtime: -3.0,
            stay_until: 600.0,
        };
        ents.spawn_corpse(corpse, origin, Vec3::ZERO, 0, 600.0, world, 0.0);
    }

    /// The heights are those of a body in the original's memory (de_vertigo, 20 pictures a second).
    #[test]
    fn a_dead_body_falls_until_a_floor_is_near() {
        let world = Floor { frames: 1 };
        let mut rng = FxRandom::new(1);
        let mut sounds = SoundQueue::default();
        let mut ents = TempEnts::default();
        let floor = -703.97;
        body(&mut ents, Vec3::Z * (-603.97 - floor), &world);
        let mut heights = Vec::new();
        for n in 1..12 {
            ents.update(clock(0.05 * f64::from(n)), &world, &mut rng, &mut sounds);
            heights.push(ents.active()[0].origin.z + floor);
        }
        let falls = [
            -603.97, -605.97, -609.97, -615.97, -623.97, -633.97, -645.97, -659.97, -675.97,
            -689.97, -689.97,
        ];
        assert_eq!(heights.len(), falls.len());
        for (at, wanted) in heights.iter().zip(falls) {
            assert!((at - wanted).abs() < 0.01, "{heights:?}");
        }
        let t = &ents.active()[0];
        assert!(t.has(ftent::NOPHYSICS) && t.velocity == Vec3::ZERO);
        assert_eq!(heights[9], heights[10]);
        assert!(heights[9] > floor && sounds.pending().is_empty());

        // Later it sinks 5 units a second.
        ents.active[0].corpse.as_mut().unwrap().stay_until = 0.0;
        ents.corpse_stay = 1.0;
        ents.update(clock(5.9), &world, &mut rng, &mut sounds);
        assert_eq!(ents.active()[0].origin.z + floor, heights[10]);
        ents.update(clock(6.0), &world, &mut rng, &mut sounds);
        assert!((ents.active()[0].origin.z + floor - heights[10] + 0.25).abs() < 1e-3);
    }

    #[test]
    fn a_new_round_removes_the_first_sixty_four_bodies() {
        let mut ents = TempEnts::default();
        for _ in 0..66 {
            body(&mut ents, Vec3::ZERO, &NoWorld);
        }
        ents.clear_round();
        assert_eq!(ents.corpses_mut().count(), 2);
    }

    #[test]
    fn an_entry_the_last_picture_could_not_see_goes_unless_it_persists() {
        struct Behind;
        impl FxWorld for Behind {
            fn in_view(&self, _model: &ModelRef, origin: Vec3) -> bool {
                origin.x > 0.0
            }
        }
        for frametime in [0.05, 0.0] {
            for (flags, left) in [
                (ftent::FADEOUT, frametime == 0.0),
                (ftent::FADEOUT | ftent::PERSIST, true),
                (ftent::NOMODEL, true),
            ] {
                let mut ents = entry(flags, Vec3::NEG_X, Vec3::ZERO);
                for time in [1.0, 1.1] {
                    let clock = TempEntClock {
                        frametime,
                        ..clock(time)
                    };
                    let mut sounds = SoundQueue::default();
                    ents.update(clock, &Behind, &mut FxRandom::new(1), &mut sounds);
                    let shown = ents.render_list().count();
                    assert_eq!(shown, usize::from(flags & ftent::NOMODEL != 0));
                }
                assert_eq!(!ents.active().is_empty(), left, "{flags:#x} {frametime}");
            }
        }
    }

    /// The sounds of `n` collisions of a piece of type `kind` moving at `velocity`.
    fn hits(kind: u8, velocity: Vec3, n: usize) -> Vec<SoundStart> {
        let mut t = TempEnts::default()
            .alloc(Vec3::ZERO, ModelRef::Client("models/x.mdl"), &NoWorld, 0.0)
            .unwrap()
            .clone();
        t.hit_sound = kind;
        t.velocity = velocity;
        let mut rng = FxRandom::new(3);
        let mut sounds = SoundQueue::default();
        for _ in 0..n {
            play_hit_sound(&t, &mut rng, &mut sounds);
        }
        sounds
            .pending()
            .iter()
            .map(|c| match c {
                SoundCommand::Start(s) => s.clone(),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn shell_uses_vertical_speed_and_layers() {
        let all = hits(bounce::SHELL, Vec3::new(900.0, 0.0, -245.9), 50);
        assert_eq!(all.len(), 50, "200 units/s and more always clinks");
        for s in &all {
            assert!(
                (s.volume - 245.0 / 350.0 * 0.8).abs() < 1e-6,
                "{}",
                s.volume
            );
            // AUTO never replaces, so shells do not cut each other.
            assert_eq!((s.channel, s.attenuation, s.pitch), (chan::AUTO, 1.0, 100));
        }
        let loud = hits(bounce::SHOTSHELL, Vec3::new(0.0, 0.0, 800.0), 1);
        assert_eq!(loud[0].volume, 0.5);
        assert!(
            loud[0]
                .name
                .as_deref()
                .unwrap()
                .starts_with("weapons/sshell")
        );
    }

    #[test]
    fn slow_shell_one_in_four_and_gib_one_in_six() {
        let shells = hits(bounce::SHELL, Vec3::new(500.0, 0.0, -199.0), 2_000).len();
        assert!((425..575).contains(&shells), "{shells}");
        let gibs = hits(bounce::FLESH, Vec3::new(0.0, 0.0, -450.0), 2_000);
        assert!((268..398).contains(&gibs.len()), "{}", gibs.len());
        assert!(gibs.iter().all(|s| s.volume == 0.8));
        let pitched = gibs.iter().filter(|s| s.pitch != 100).count() * 100 / gibs.len();
        assert!((15..36).contains(&pitched), "{pitched}%");
        assert!(
            gibs.iter()
                .all(|s| s.pitch == 100 || (90..=124).contains(&s.pitch))
        );
        let files: std::collections::BTreeSet<_> =
            gibs.iter().map(|s| s.name.clone().unwrap()).collect();
        assert_eq!(files.len(), 6, "{files:?}");
    }

    #[test]
    fn an_entry_without_fade_dies_at_its_time() {
        let world = NoWorld;
        let mut ents = TempEnts::default();
        let t = ents
            .alloc(Vec3::ZERO, ModelRef::Client("models/x.mdl"), &world, 10.0)
            .unwrap();
        assert_eq!(t.die, 10.0 + DEFAULT_LIFE);
        let mut rng = FxRandom::default();
        let mut sounds = SoundQueue::default();
        ents.update(clock(10.5), &world, &mut rng, &mut sounds);
        assert_eq!(ents.active().len(), 1);
        ents.update(clock(10.8), &world, &mut rng, &mut sounds);
        assert!(ents.active().is_empty());
    }

    #[test]
    fn persist_does_not_keep_an_entry_past_its_time() {
        let world = NoWorld;
        let mut ents = TempEnts::default();
        let t = ents
            .alloc(Vec3::ZERO, ModelRef::Client("models/x.mdl"), &world, 0.0)
            .unwrap();
        t.flags |= ftent::PERSIST;
        ents.update(
            clock(500.0),
            &world,
            &mut FxRandom::default(),
            &mut SoundQueue::default(),
        );
        assert!(ents.active().is_empty());
    }

    #[test]
    fn a_full_pool_refuses_low_and_evicts_for_high() {
        let world = NoWorld;
        let mut ents = TempEnts::with_capacity(3);
        for i in 0..3 {
            assert!(
                ents.alloc(Vec3::splat(i as f32), ModelRef::None, &world, 0.0)
                    .is_some()
            );
        }
        assert!(
            ents.alloc(Vec3::ZERO, ModelRef::None, &world, 0.0)
                .is_none()
        );
        assert_eq!(ents.overflows, 1);
        // The newest low priority entry is the one given up (the head of Xash3D's list).
        let high = ents.alloc_high(Vec3::splat(9.0), ModelRef::None, &world, 0.0);
        assert!(high.is_some());
        let origins: Vec<f32> = ents.active().iter().map(|t| t.origin.x).collect();
        assert_eq!(origins, vec![0.0, 1.0, 9.0]);
        // Now one is high; two lows left. Fill with highs until none can be evicted.
        assert!(
            ents.alloc_high(Vec3::ZERO, ModelRef::None, &world, 0.0)
                .is_some()
        );
        assert!(
            ents.alloc_high(Vec3::ZERO, ModelRef::None, &world, 0.0)
                .is_some()
        );
        assert!(
            ents.alloc_high(Vec3::ZERO, ModelRef::None, &world, 0.0)
                .is_none()
        );
        assert!(ents.active().iter().all(|t| t.priority == Priority::High));
    }

    #[test]
    fn a_sprite_effect_needs_a_precached_model() {
        let world = Floor { frames: 2 };
        let mut ents = TempEnts::default();
        spawn(
            &mut ents,
            &TempEffect::Sprite {
                position: Vec3::ZERO,
                sprite: 9,
                scale: 10,
                brightness: 128,
            },
            0.0,
            &PrecacheTables::default(),
            &world,
        );
        assert!(ents.active().is_empty());
        assert_eq!(ents.missing_models, 1);

        spawn(
            &mut ents,
            &TempEffect::Sprite {
                position: Vec3::ZERO,
                sprite: 9,
                scale: 10,
                brightness: 128,
            },
            0.0,
            &precache_with_models(&[9]),
            &world,
        );
        let t = &ents.active()[0];
        assert_eq!(t.render_mode, RenderMode::TransAdd);
        assert_eq!(t.scale, 1.0);
        assert!((t.render_amt - 128.0).abs() < 1e-3);
        assert_eq!(t.frame_max, 1);
        // `R_TempSprite` with no life: a tenth of a second for each frame, plus a second.
        assert!((t.die - (0.2 + 1.0)).abs() < 1e-6);
    }

    #[test]
    fn an_explosion_makes_a_sprite_two_lights_and_a_sound() {
        let world = Floor { frames: 10 };
        let precache = precache_with_models(&[3]);
        let mut ents = TempEnts::default();
        let sounds = spawn(
            &mut ents,
            &TempEffect::Explosion {
                position: Vec3::new(0.0, 0.0, 100.0),
                sprite: 3,
                scale: 30,
                framerate: 15,
                flags: 0,
            },
            5.0,
            &precache,
            &world,
        );
        let t = &ents.active()[0];
        assert_eq!(t.render_mode, RenderMode::TransAdd);
        assert_eq!(t.render_amt, 180.0);
        assert_eq!(t.origin.z, 110.0);
        assert_eq!(t.velocity.z, 8.0);
        assert_eq!(t.scale, 3.0);
        assert!((t.die - (5.0 + 10.0 / 15.0)).abs() < 1e-6);
        let effects = ents.take_effects();
        let lights = effects
            .iter()
            .filter(|e| matches!(e, RenderEffect::Light(_)))
            .count();
        assert_eq!(lights, 2);
        assert!(
            matches!(&sounds.pending()[0], SoundCommand::Start(s) if s.channel == chan::AUTO && s.attenuation == 0.3)
        );

        // The no-sound, no-light, no-particle flags.
        let mut quiet = TempEnts::default();
        let sounds = spawn(
            &mut quiet,
            &TempEffect::Explosion {
                position: Vec3::ZERO,
                sprite: 3,
                scale: 30,
                framerate: 15,
                flags: explflag::NOSOUND | explflag::NODLIGHTS | explflag::NOPARTICLES,
            },
            5.0,
            &precache,
            &world,
        );
        assert!(sounds.pending().is_empty());
        assert!(quiet.take_effects().is_empty());
    }

    #[test]
    fn a_sprite_animation_ends_the_entry() {
        let world = Floor { frames: 5 };
        let precache = precache_with_models(&[4]);
        let mut ents = TempEnts::default();
        spawn(
            &mut ents,
            &TempEffect::Smoke {
                position: Vec3::ZERO,
                sprite: 4,
                scale: 20,
                framerate: 10,
            },
            0.0,
            &precache,
            &world,
        );
        let t = &ents.active()[0];
        assert_eq!(t.render_mode, RenderMode::TransAlpha);
        assert_eq!(t.velocity.z, 30.0);
        assert_eq!(t.origin.z, 20.0);
        assert!((20..=35).contains(&t.render_color[0]));
        let mut rng = FxRandom::default();
        let mut sounds = SoundQueue::default();
        // Five frames at 10 per second: the last one shows until 0.5 s.
        for step in 1..=9 {
            ents.update(clock(f64::from(step) * 0.05), &world, &mut rng, &mut sounds);
        }
        assert_eq!(ents.active()[0].frame, 4.5);
        assert_eq!(ents.render_list().count(), 1);
        // The frame it ends in hides it, the next one frees it.
        ents.update(clock(0.5), &world, &mut rng, &mut sounds);
        assert_eq!(ents.render_list().count(), 0);
        ents.update(clock(0.55), &world, &mut rng, &mut sounds);
        assert!(ents.active().is_empty());
    }

    #[test]
    fn a_shell_with_no_velocity_only_falls() {
        let world = Floor { frames: 1 };
        let mut ents = TempEnts::default();
        let mut rng = FxRandom::new(3);
        let mut sounds = SoundQueue::default();
        assert!(ents.spawn_temp_model(
            Vec3::new(0.0, 0.0, 100.0),
            Vec3::ZERO,
            Vec3::ZERO,
            2.5,
            ModelRef::Client("models/rshell.mdl"),
            te_bounce::SHELL,
            &world,
            &mut rng,
            0.0,
        ));
        // It moves with the old speed first, so the first frame leaves it where it was made.
        ents.update(clock(1.0), &world, &mut rng, &mut sounds);
        assert_eq!(ents.active()[0].origin.z, 100.0);
        ents.update(clock(1.05), &world, &mut rng, &mut sounds);
        assert!((ents.active()[0].origin.z - 98.0).abs() < 1e-4);
        assert!(sounds.pending().is_empty());
        ents.update(clock(2.6), &world, &mut rng, &mut sounds);
        assert!(ents.active().is_empty());
    }

    #[test]
    fn blood_sprite_makes_one_large_sprite_and_a_spatter() {
        let world = Floor { frames: 6 };
        let precache = precache_with_models(&[10, 11]);
        let mut ents = TempEnts::default();
        spawn(
            &mut ents,
            &TempEffect::BloodSprite {
                position: Vec3::new(0.0, 0.0, 10.0),
                spray: 10,
                drop: 11,
                color: 247,
                scale: 4,
            },
            0.0,
            &precache,
            &world,
        );
        let big: Vec<_> = ents
            .active()
            .iter()
            .filter(|t| t.priority == Priority::High)
            .collect();
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].render_mode, RenderMode::Normal);
        assert_eq!(big[0].origin, Vec3::new(0.0, 0.0, 10.0));
        assert_eq!(big[0].framerate, 24.0);
        assert_eq!(big[0].bounce_factor, 0.0);
        assert!((248..=250).contains(&big[0].palette_color.unwrap()));
        assert!((big[0].die - 0.25).abs() < 1e-6);
        let drops = ents.active().len() - 1;
        // `size + two d8`: 4 + 2..=16.
        assert!((6..=20).contains(&drops), "{drops}");
        let d = ents
            .active()
            .iter()
            .find(|t| t.priority == Priority::Low)
            .unwrap();
        assert!(d.has(ftent::ROTATE | ftent::SLOWGRAVITY | ftent::COLLIDEWORLD));
        assert!(d.frame >= 1.0 && d.frame <= 5.0);
        assert_eq!(d.render_mode, RenderMode::Normal);
        assert_eq!(d.palette_color, big[0].palette_color.map(|c| c - 1));
        assert!((1.0..2.0).contains(&d.die), "{}", d.die);
    }

    #[test]
    fn break_model_fills_a_box_with_shards() {
        let world = Floor { frames: 3 };
        let precache = precache_with_models(&[20]);
        let mut ents = TempEnts::default();
        spawn(
            &mut ents,
            &TempEffect::BreakModel {
                position: Vec3::new(0.0, 0.0, 100.0),
                size: Vec3::new(40.0, 40.0, 40.0),
                velocity: Vec3::new(0.0, 0.0, 50.0),
                random_velocity: 3,
                model: 20,
                count: 12,
                life: 20,
                flags: bounce::GLASS,
            },
            0.0,
            &precache,
            &world,
        );
        assert_eq!(ents.active().len(), 12);
        for t in ents.active() {
            assert_eq!(t.render_mode, RenderMode::TransTexture);
            assert_eq!(t.base_render_amt, 128.0);
            assert_eq!(t.hit_sound, bounce::GLASS);
            assert!(t.has(ftent::FADEOUT | ftent::COLLIDEWORLD | ftent::SLOWGRAVITY));
            assert!(t.die >= 2.0 && t.die <= 3.0);
            assert!((t.origin - Vec3::new(0.0, 0.0, 100.0)).abs().max_element() <= 20.0);
        }
    }

    #[test]
    fn shards_draw_their_random_numbers_in_the_original_order() {
        let world = Floor { frames: 3 };
        let precache = precache_with_models(&[20]);
        let mut ents = TempEnts::default();
        let effect = TempEffect::BreakModel {
            position: Vec3::ZERO,
            size: Vec3::splat(40.0),
            velocity: Vec3::new(0.0, 0.0, 50.0),
            random_velocity: 3,
            model: 20,
            count: 40,
            life: 20,
            flags: bounce::SMOKE,
        };
        spawn(&mut ents, &effect, 0.0, &precache, &world);
        // `spawn` seeds its numbers with 7.
        let mut rng = FxRandom::new(7);
        let (mut turning, mut smoking) = (0, 0);
        assert_eq!(ents.active().len(), 40);
        for t in ents.active() {
            let at = Vec3::from([0; 3].map(|_| rng.float(-0.5, 0.5) * 40.0));
            assert_eq!(t.origin, at);
            assert_eq!(t.body, rng.long(0, 2) as u32);
            let turns = rng.long(0, 255) < 200;
            assert_eq!(t.has(ftent::ROTATE), turns);
            if turns {
                turning += 1;
                let speed = Vec3::from([0; 3].map(|_| rng.float(-256.0, 255.0)));
                assert_eq!(t.angular_velocity, speed);
            }
            let smokes = rng.long(0, 255) < 100;
            assert_eq!(t.has(ftent::SMOKETRAIL), smokes);
            smoking += i32::from(smokes);
            let away = Vec3::new(
                rng.float(-30.0, 30.0),
                rng.float(-30.0, 30.0),
                50.0 + rng.float(0.0, 30.0),
            );
            assert_eq!(t.velocity, away);
            assert_eq!(t.die, 2.0 + f64::from(rng.float(0.0, 1.0)));
        }
        assert!((1..40).contains(&turning) && (1..40).contains(&smoking));
    }

    /// A pool of water 64 x 32 and 100 high whose current runs along Y.
    struct Pool {
        color: [u8; 3],
    }

    impl FxWorld for Pool {
        fn frame_count(&self, _model: &ModelRef) -> u32 {
            4
        }

        fn is_sprite(&self, _model: &ModelRef) -> bool {
            true
        }

        fn fizz_source(&self, entity: u16) -> Option<FizzSource> {
            (entity == 77).then_some(FizzSource {
                mins: Vec3::new(100.0, 200.0, -50.0),
                maxs: Vec3::new(164.0, 232.0, 50.0),
                yaw: 90.0,
                color: self.color,
            })
        }
    }

    #[test]
    fn a_fizz_fills_the_floor_of_its_brush_with_rising_bubbles() {
        let precache = precache_with_models(&[20]);
        let fizz = |entity, model| TempEffect::Fizz {
            entity,
            model,
            density: 59,
        };
        for (color, current) in [([1, 4, 0], 260.0), ([0, 30, 1], -30.0), ([0, 0, 0], 0.0)] {
            let world = Pool { color };
            let mut ents = TempEnts::default();
            spawn(&mut ents, &fizz(77, 20), 3.0, &precache, &world);
            assert_eq!(ents.active().len(), 60, "one more than the density");
            let mut rng = FxRandom::new(7);
            for t in ents.active() {
                let x = 100.0 + rng.long(0, 63) as f32;
                let y = 200.0 + rng.long(0, 31) as f32;
                assert_eq!(t.origin, Vec3::new(x, y, -50.0));
                assert_eq!(t.wave_origin, t.origin.truncate());
                assert!(t.has(ftent::SINEWAVE));
                let rise = rng.long(80, 140) as f32;
                assert!((t.velocity - Vec3::new(0.0, current, rise)).length() < 1e-3);
                // Gone a tenth of a second before the top.
                assert_eq!(t.die, 3.0 + f64::from(100.0 / rise) - 0.1);
                assert_eq!(t.frame, rng.long(0, 3) as f32);
                assert_eq!(t.scale, 1.0 / rng.float(2.0, 5.0));
                assert_eq!(t.render_mode, RenderMode::TransAlpha);
                assert_eq!(t.render_amt, 255.0);
            }
            assert!(ents.take_effects().is_empty());
        }
        // An entity that is not there or has no brush model, and no sprite.
        let world = Pool { color: [0; 3] };
        let mut ents = TempEnts::default();
        for effect in [fizz(78, 20), fizz(77, 0)] {
            spawn(&mut ents, &effect, 3.0, &precache, &world);
        }
        assert!(ents.active().is_empty());
    }

    #[test]
    fn sparks_are_streaks_and_a_glow() {
        let mut ents = TempEnts::default();
        spawn(
            &mut ents,
            &TempEffect::Sparks {
                position: Vec3::new(1.0, 1.0, 1.0),
            },
            2.0,
            &PrecacheTables::default(),
            &Floor { frames: 1 },
        );
        assert!(matches!(
            ents.take_effects()[..],
            [RenderEffect::Particles(ParticleEffect::Sparks { .. })]
        ));
        let t = &ents.active()[0];
        assert_eq!(t.model, ModelRef::Client("sprites/richo1.spr"));
        assert_eq!((t.render_mode, t.render_fx), (RenderMode::Glow, 14));
        assert_eq!((t.render_amt, t.fade_speed, t.die), (200.0, 8.0, 2.0));
        assert!((0.5..1.0).contains(&t.scale));
        assert_eq!(t.angles.z % 45.0, 0.0);
        // int(200 * (1 - 8 * 0.0625)), and nothing after an eighth of a second.
        let (mut rng, mut sounds) = (FxRandom::new(1), SoundQueue::default());
        ents.update(clock(2.0625), &NoWorld, &mut rng, &mut sounds);
        assert_eq!(ents.active()[0].render_amt, 100.0);
        ents.update(clock(2.125), &NoWorld, &mut rng, &mut sounds);
        assert!(ents.active().is_empty());
    }

    /// An entry of a client model with these flags that lives for 100 s.
    fn entry(flags: u32, position: Vec3, velocity: Vec3) -> TempEnts {
        let mut ents = TempEnts::default();
        let t = ents
            .alloc(position, ModelRef::Client("models/x.mdl"), &NoWorld, 0.0)
            .unwrap();
        t.flags = flags;
        t.velocity = velocity;
        t.die = 100.0;
        ents
    }

    #[test]
    fn a_shell_of_the_brass_message_follows_the_yaw() {
        // The shooter looks along +y: left is -x.
        for (player, right_hand, side, push) in [
            (1, true, 9.0, -120.0),
            (2, false, 9.0, -120.0),
            (1, false, -9.0, 0.0),
        ] {
            let mut ents = TempEnts::default();
            assert!(ents.spawn_brass(
                Vec3::new(10.0, 20.0, 30.0),
                Vec3::X,
                Vec3::new(1.0, 2.0, 3.0),
                90.0,
                0,
                te_bounce::SHELL,
                player,
                1,
                right_hand,
                5.0,
                &PrecacheTables::default(),
                &NoWorld,
                &mut FxRandom::new(1),
            ));
            let t = &ents.active()[0];
            let at = Vec3::new(10.0 + side, 20.0, 30.0);
            assert!((t.origin - at).length() < 1e-4, "{:?}", t.origin);
            // 3.1416 is not quite pi.
            let speed = Vec3::new(1.0 + push, 2.0, 3.0);
            assert!((t.velocity - speed).length() < 1e-3, "{:?}", t.velocity);
            #[allow(clippy::approx_constant)]
            let turn = 90.0 * 3.1416 / 180.0;
            assert!((t.angles.y - turn).abs() < 1e-6);
            assert_eq!(t.die, 7.0);
        }
    }

    /// A shell from 20 units over the floor at 100 frames a second. The numbers are a separate
    /// evaluation of `HUD_TempEntUpdate`'s formula in single precision.
    #[test]
    fn a_shell_follows_retails_bounce_path() {
        let world = Floor { frames: 1 };
        let mut ents = entry(
            ftent::GRAVITY | ftent::COLLIDEWORLD | ftent::ROTATE,
            Vec3::new(0.0, 0.0, 20.0),
            Vec3::new(30.0, 0.0, 50.0),
        );
        ents.active[0].angles = Vec3::new(0.0, 90.0, 0.0);
        ents.active[0].angular_velocity = Vec3::new(100.0, -200.0, 50.0);
        // Frame, origin, velocity, angles.
        type Step = (usize, [f32; 3], [f32; 3], [f32; 3]);
        let want: [Step; 6] = [
            (1, [0.3, 0.0, 20.5], [30.0, 0.0, 42.0], [1.0, 88.0, 0.5]),
            (30, [9.0, 0.0, 0.2], [30.0, 0.0, -190.0], [30.0, 30.0, 15.0]),
            (
                31,
                [9.031_582, 0.0, 0.0],
                [15.0, 0.0, 87.0],
                [27.9, -25.2, 13.95],
            ),
            (
                40,
                [10.381_578, 0.0, 4.95],
                [15.0, 0.0, 15.0],
                [36.9, -43.2, 18.45],
            ),
            (
                60,
                [12.892_808, 0.0, 0.99],
                [7.5, 0.0, -11.5],
                [51.81, 52.08, 25.905],
            ),
            (
                120,
                [13.365_812, 0.0, 0.0],
                [0.0; 3],
                [0.0, -43.084_79, 0.0],
            ),
        ];
        let (mut rng, mut sounds) = (FxRandom::new(1), SoundQueue::default());
        let mut next = want.iter();
        let mut w = next.next();
        for i in 1..=120 {
            let step = TempEntClock {
                time: i as f64 * 0.01,
                frametime: 0.01,
                gravity: 800.0,
            };
            ents.update(step, &world, &mut rng, &mut sounds);
            if let Some((n, origin, velocity, angles)) = w
                && *n == i
            {
                let t = &ents.active()[0];
                for (got, want) in [
                    (t.origin, origin),
                    (t.velocity, velocity),
                    (t.angles, angles),
                ] {
                    let off = (got - Vec3::from(*want)).abs().max_element();
                    assert!(off < 1e-4, "frame {i}: {got} for {want:?}");
                }
                w = next.next();
            }
        }
        assert!(w.is_none());
        // At rest it neither falls nor turns.
        assert!(!ents.active()[0].has(ftent::GRAVITY | ftent::ROTATE | ftent::COLLIDEWORLD));
    }

    #[test]
    fn an_entry_waits_for_an_update_to_be_drawn() {
        let mut ents = entry(ftent::GRAVITY, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(ents.render_list().count(), 0);
        ents.update(
            clock(0.05),
            &NoWorld,
            &mut FxRandom::new(1),
            &mut SoundQueue::default(),
        );
        assert_eq!(ents.render_list().count(), 1);
    }

    #[test]
    fn a_spark_shower_throws_sparks_each_tenth_of_a_second() {
        let mut ents = entry(ftent::SPARKSHOWER, Vec3::ZERO, Vec3::new(300.0, 0.0, 0.0));
        ents.active[0].model = ModelRef::None;
        ents.active[0].framerate = 0.25;
        ents.active[0].die = 0.5;
        let (mut rng, mut sounds) = (FxRandom::new(1), SoundQueue::default());
        let mut thrown = Vec::new();
        for i in 1..=100 {
            let step = TempEntClock {
                time: f64::from(i) * 0.01,
                frametime: 0.01,
                gravity: 800.0,
            };
            ents.update(step, &NoWorld, &mut rng, &mut sounds);
            for fx in ents.take_effects() {
                let RenderEffect::Particles(ParticleEffect::Sparks { position }) = fx else {
                    panic!("{fx:?}");
                };
                assert_eq!(position, Vec3::ZERO, "the shower itself does not move");
                thrown.push(i);
            }
        }
        // 0.25, 0.15, 0.05 and then the rate is used up.
        assert_eq!(thrown.len(), 3, "{thrown:?}");
        assert!(
            thrown
                .windows(2)
                .all(|w| (10..=11).contains(&(w[1] - w[0])))
        );
        assert!(ents.active().is_empty());
    }

    #[test]
    fn a_flickering_piece_lights_one_frame_in_32() {
        let mut ents = entry(ftent::FLICKER, Vec3::ZERO, Vec3::ZERO);
        ents.active[0].piece = 5;
        let (mut rng, mut sounds) = (FxRandom::new(1), SoundQueue::default());
        let mut lit = Vec::new();
        for i in 1..=64 {
            let now = f64::from(i) * 0.01;
            ents.update(clock(now), &NoWorld, &mut rng, &mut sounds);
            for fx in ents.take_effects() {
                let RenderEffect::Light(l) = fx else {
                    panic!("{fx:?}");
                };
                assert_eq!((l.radius, l.color, l.decay), (60.0, [255, 120, 0], 0.0));
                assert!((l.die - now - 0.01).abs() < 1e-9);
                lit.push(i);
            }
        }
        assert_eq!(lit, [5, 37]);
    }

    #[test]
    fn a_multigunshot_spreads_sideways_and_upwards_by_its_own_noise() {
        struct Wall;
        impl FxWorld for Wall {
            fn trace_line(&self, from: Vec3, to: Vec3) -> Option<FxTrace> {
                let fraction = (100.0 - from.x) / (to.x - from.x);
                Some(FxTrace {
                    fraction,
                    end: from + (to - from) * fraction,
                    normal: Vec3::NEG_X,
                })
            }
        }
        let shoot = |direction: Vec3, x_noise, y_noise| {
            let effect = TempEffect::MultiGunshot {
                origin: Vec3::ZERO,
                direction: direction * 10.0,
                x_noise,
                y_noise,
                count: 50,
                decal: 9,
            };
            let mut ents = TempEnts::default();
            spawn(&mut ents, &effect, 1.0, &PrecacheTables::default(), &Wall);
            let hits = ents.take_effects();
            let hits = hits.iter().filter_map(|e| match e {
                RenderEffect::Decal { position, .. } => Some(*position),
                _ => None,
            });
            hits.fold(Vec3::ZERO, |wide, p| wide.max(p.abs()))
        };
        let level = shoot(Vec3::X, 20.0, 0.0);
        assert!(level.y > 10.0 && level.z < 1e-3, "{level}");
        let level = shoot(Vec3::X, 0.0, 20.0);
        assert!(level.z > 10.0 && level.y < 1e-3, "{level}");
        // Down by 45 degrees the upward noise only lengthens the shot.
        let slope = shoot(Vec3::new(1.0, 0.0, -1.0).normalize(), 0.0, 20.0);
        assert!((slope.z - 100.0).abs() < 1e-2 && slope.y < 1e-2, "{slope}");
    }

    #[test]
    fn gap_117_multigunshot_paints_its_decal_where_each_pellet_hits_the_world() {
        let mut precache = PrecacheTables::default();
        precache.add(&[ResourceEntry {
            res_type: crate::resources::res_type::DECAL,
            filename: "{shot3".into(),
            index: 9,
            download_size: 0,
            flags: 0,
            md5: None,
            reserved: None,
        }]);
        let mut ents = TempEnts::default();
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(5);
        // Shooting straight down at a floor 100 units below.
        let effect = TempEffect::MultiGunshot {
            origin: Vec3::new(0.0, 0.0, 100.0),
            direction: Vec3::NEG_Z * 10.0,
            x_noise: 20.0,
            y_noise: 20.0,
            count: 6,
            decal: 9,
        };
        ents.spawn_effect(
            &effect,
            1.0,
            &precache,
            &Floor { frames: 1 },
            &mut rng,
            &mut sounds,
        );
        let effects = ents.take_effects();
        let decals: Vec<_> = effects
            .iter()
            .filter_map(|e| match e {
                RenderEffect::Decal {
                    position,
                    decal,
                    decal_name,
                    ..
                } => Some((*position, *decal, decal_name.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(decals.len(), 6, "one decal per pellet: {effects:?}");
        for (pos, decal, name) in &decals {
            assert_eq!(*decal, 9);
            assert_eq!(name.as_deref(), Some("{shot3"));
            assert!(pos.z.abs() < 1e-3, "on the floor: {pos:?}");
            assert!(pos.truncate().length() <= 100.0 * 0.2 * 2.0 + 1.0);
        }
        assert!(
            decals.iter().any(|(p, ..)| p.truncate().length() > 0.5),
            "the noise spreads the pellets"
        );
        // Nothing to hit: the decals are not invented.
        let mut ents = TempEnts::default();
        ents.spawn_effect(&effect, 1.0, &precache, &NoWorld, &mut rng, &mut sounds);
        assert!(
            !ents
                .take_effects()
                .iter()
                .any(|e| matches!(e, RenderEffect::Decal { .. }))
        );
    }

    #[test]
    fn decals_lights_and_beams_leave_as_effects() {
        let mut precache = PrecacheTables::default();
        precache.add(&[ResourceEntry {
            res_type: crate::resources::res_type::DECAL,
            filename: "{shot1".into(),
            index: 42,
            download_size: 0,
            flags: 0,
            md5: None,
            reserved: None,
        }]);
        let mut ents = TempEnts::default();
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(11);
        let p = Vec3::new(8.0, 16.0, 24.0);
        for effect in [
            TempEffect::GunshotDecal {
                position: p,
                entity: 5,
                decal: 42,
            },
            TempEffect::DecalHigh {
                position: p,
                decal: 1,
                entity: 0,
            },
            TempEffect::Dlight {
                position: p,
                radius: 20,
                color: [1, 2, 3],
                life: 5,
                decay: 4,
            },
            TempEffect::Tracer { start: p, end: p },
        ] {
            ents.spawn_effect(&effect, 10.0, &precache, &NoWorld, &mut rng, &mut sounds);
        }
        let effects = ents.take_effects();
        assert!(ents.take_effects().is_empty());
        assert_eq!(
            effects[0],
            RenderEffect::Decal {
                position: p,
                decal: 42,
                decal_name: Some("{shot1".into()),
                entity: 5,
                model: 0,
                permanent: false,
            }
        );
        assert!(matches!(
            effects[1],
            RenderEffect::Particles(ParticleEffect::BulletImpact { .. })
        ));
        assert!(matches!(
            &effects[2],
            RenderEffect::Decal { decal: 257, .. }
        ));
        let RenderEffect::Light(l) = &effects[3] else {
            panic!("{:?}", effects[3]);
        };
        assert_eq!((l.radius, l.decay, l.color), (200.0, 40.0, [1, 2, 3]));
        assert!((l.die - 10.5).abs() < 1e-6);
        assert!(matches!(effects[4], RenderEffect::Beam { .. }));
    }

    #[test]
    fn wire_effects_decode_into_recipes() {
        // The same path the stream takes: bytes, `TempEffect::parse`, the recipe.
        let te = wire::explosion(Vec3::new(8.0, 8.0, 8.0), 3, 20, 10, 0);
        let effect = TempEffect::parse(te.te_type, &te.payload).unwrap();
        let mut ents = TempEnts::default();
        spawn(
            &mut ents,
            &effect,
            0.0,
            &precache_with_models(&[3]),
            &Floor { frames: 4 },
        );
        assert_eq!(ents.active().len(), 1);
        assert_eq!(ents.active()[0].scale, 2.0);
    }

    #[test]
    fn gap_118_smoke_puffs_go_with_the_round() {
        let mut ents = TempEnts::default();
        let mut rng = FxRandom::new(6);
        ents.spawn_smoke_clouds(Vec3::new(10.0, 20.0, 0.0), &NoWorld, &mut rng, 100.0);
        assert_eq!(ents.active().len(), 18);
        assert!(ents.active().iter().all(|t| t.round_scoped));
        ents.clear_round();
        assert!(ents.active().is_empty());
    }

    #[test]
    fn gap_118_smoke_burst_throws_18_retail_puffs_whatever_else_smokes() {
        let world = NoWorld;
        let mut rng = FxRandom::new(9);
        let mut ents = TempEnts::default();
        ents.spawn_smoke_clouds(Vec3::ZERO, &world, &mut rng, 10.0);
        let puffs: Vec<&TempEnt> = ents.active().iter().filter(|t| t.smoke.is_some()).collect();
        assert_eq!(puffs.len(), 18);
        // 8 outward at up 165, 8 at up 265, then yaw 45 and 270 at up 120; horizontal speed 375.
        let ups: Vec<i32> = puffs.iter().map(|t| t.velocity.z as i32).collect();
        assert_eq!(&ups[..8], &[165; 8]);
        assert_eq!(&ups[8..16], &[265; 8]);
        assert_eq!(&ups[16..], &[120, 120]);
        for t in &puffs {
            let h = (t.velocity.x * t.velocity.x + t.velocity.y * t.velocity.y).sqrt();
            assert!((h - 375.0).abs() < 0.01, "{h}");
            assert!((155..=175).contains(&t.render_color[0]));
            assert_eq!(t.render_color[0], t.render_color[2]);
            // `RandomFloat(175, 225)` units wide, the sprite is 64 pixels.
            assert!(
                (175.0 / 64.0..=225.0 / 64.0).contains(&t.scale),
                "{}",
                t.scale
            );
            assert_eq!(t.render_amt, 190.0);
        }
        assert_eq!(
            puffs
                .iter()
                .filter(|t| t.smoke.as_ref().unwrap().spawns_ring)
                .count(),
            1
        );

        // Ten grenades smoke as thick as one, and take no place from the shells and gibs.
        let mut many = TempEnts::with_capacity(4);
        for _ in 0..10 {
            many.spawn_smoke_clouds(Vec3::ZERO, &world, &mut rng, 10.0);
        }
        assert_eq!(many.active_smoke_puff_count(), 180);
        for _ in 0..4 {
            assert!(
                many.alloc(Vec3::ZERO, ModelRef::None, &world, 10.0)
                    .is_some()
            );
        }
        assert!(
            many.alloc(Vec3::ZERO, ModelRef::None, &world, 10.0)
                .is_none()
        );
        assert!(
            many.alloc_high(Vec3::ZERO, ModelRef::None, &world, 10.0)
                .is_some()
        );
        assert_eq!(many.active_smoke_puff_count(), 180);
        for _ in 0..100 {
            many.spawn_smoke_clouds(Vec3::ZERO, &world, &mut rng, 10.0);
        }
        assert_eq!(many.active_smoke_puff_count(), LIBRARY_PARTICLES);
    }

    #[test]
    fn a_smoke_sprite_counts_for_a_second_and_not_for_its_life() {
        let mut list = SmokeList::default();
        assert!(list.admit(5.0, 2));
        assert!(list.admit(5.5, 2));
        assert!(!list.admit(6.0, 2));
        assert!(list.admit(6.25, 2), "the first one is older than a second");
        assert!(!list.admit(6.5, 2));
        assert!(list.admit(1.0, 2), "a new map starts its clock anew");
    }

    fn gap_118_step(ents: &mut TempEnts, rng: &mut FxRandom, t: f64, dt: f32) {
        let clock = TempEntClock {
            time: t,
            frametime: dt,
            gravity: 800.0,
        };
        ents.update(clock, &NoWorld, rng, &mut SoundQueue::default());
        ents.update_smoke(clock, &NoWorld, rng);
    }

    #[test]
    fn a_smoke_burst_moves_and_shows_in_its_own_frame_and_its_ring_one_frame_later() {
        let mut rng = FxRandom::new(3);
        let mut ents = TempEnts::default();
        let clock = |time| TempEntClock {
            time,
            frametime: 0.01,
            gravity: 800.0,
        };
        // The events come between the two updates of a frame.
        ents.update(clock(10.0), &NoWorld, &mut rng, &mut SoundQueue::default());
        ents.spawn_smoke_clouds(Vec3::ZERO, &NoWorld, &mut rng, 10.0);
        ents.update_smoke(clock(10.0), &NoWorld, &mut rng);
        assert_eq!(ents.render_list().count(), 18);
        for t in ents.active() {
            assert!((t.origin - t.velocity * 0.01).length() < 1e-3);
        }
        gap_118_step(&mut ents, &mut rng, 10.01, 0.01);
        assert_eq!(ents.active_smoke_puff_count(), 18 + 19);
        assert_eq!(ents.render_list().count(), 18, "the ring waits");
        // A standing clock draws all of them and moves none.
        let places: Vec<Vec3> = ents.active().iter().map(|t| t.origin).collect();
        gap_118_step(&mut ents, &mut rng, 10.01, 0.0);
        assert_eq!(ents.render_list().count(), 18 + 19);
        assert!(ents.active().iter().map(|t| t.origin).eq(places));
        gap_118_step(&mut ents, &mut rng, 10.02, 0.01);
        assert_eq!(ents.render_list().count(), 18 + 19);
    }

    /// The end of a smoke cloud goes by steps, not by time: with one step a picture as in the
    /// original the view is free earlier the more pictures are drawn. With the steps of a client
    /// at 100 frames a second it is so at the same time for everybody.
    #[test]
    fn a_smoke_cloud_lasts_as_long_at_any_frame_rate_with_the_steps_of_100_frames() {
        let lasts = |fps: u32, even: bool| {
            let mut rng = FxRandom::new(3);
            let mut ents = TempEnts::default();
            ents.spawn_smoke_clouds(Vec3::ZERO, &NoWorld, &mut rng, 10.0);
            let dt = 1.0 / f64::from(fps);
            for i in 1..60 * fps {
                if even {
                    ents.steps = i * 100 / fps - (i - 1) * 100 / fps;
                }
                gap_118_step(&mut ents, &mut rng, 10.0 + f64::from(i) * dt, dt as f32);
                if ents.active_smoke_puff_count() == 0 {
                    return f64::from(i) * dt;
                }
            }
            panic!("it never ends");
        };
        let wanted = lasts(100, false);
        for fps in [30, 60, 100, 144, 240, 1000] {
            let (original, ours) = (lasts(fps, false), lasts(fps, true));
            println!("{fps:4} fps: {original:.2} s in the original, {ours:.2} s in steps");
            assert!((ours - wanted).abs() < 0.035, "{fps} fps: {ours} {wanted}");
        }
        assert!(wanted - lasts(1000, false) > 0.5);
    }

    #[test]
    fn gap_118_puffs_burst_out_then_slow_to_3_5_percent_and_the_flagged_one_adds_19_more() {
        let mut rng = FxRandom::new(3);
        let mut ents = TempEnts::default();
        ents.spawn_smoke_clouds(Vec3::ZERO, &NoWorld, &mut rng, 10.0);
        // First think (`+72 = now + 0.001`): the burst phase starts and the flagged puff
        // spawns the stationary second ring.
        gap_118_step(&mut ents, &mut rng, 10.01, 0.01);
        assert_eq!(ents.active_smoke_puff_count(), 18 + 19);
        let ring: Vec<&TempEnt> = ents
            .active()
            .iter()
            .filter(|t| t.smoke.as_ref().is_some_and(|s| s.stationary))
            .collect();
        assert_eq!(ring.len(), 19);
        assert!(ring.iter().all(|t| t.velocity == Vec3::ZERO));
        assert!(
            ring.iter().any(|t| t.origin == Vec3::ZERO),
            "the centre puff"
        );
        assert!(
            ring.iter()
                .filter(|t| (t.origin.z - 45.0).abs() < 1e-3)
                .count()
                == 8
        );
        // 0.2 s later every burst puff keeps 3.5% of its velocity.
        gap_118_step(&mut ents, &mut rng, 10.25, 0.24);
        let burst: Vec<&TempEnt> = ents
            .active()
            .iter()
            .filter(|t| t.smoke.as_ref().is_some_and(|s| !s.stationary))
            .collect();
        assert_eq!(burst.len(), 18);
        let h = burst[0].velocity.length();
        assert!(h < 0.035 * 700.0 && h > 0.035 * 300.0, "{h}");
        // They moved far from the origin during the burst.
        assert!(burst.iter().any(|t| t.origin.length() > 40.0));
    }

    #[test]
    fn smoke_puffs_grow_and_turn_as_long_as_they_live() {
        // `0x10004390`: `size + age * growth * 30`, growth 0.1 for the thrown puffs and 0.05 for
        // the ring. `0x100047b0`: `1 + age * |spin| * 30 * spin` degrees.
        let mut rng = FxRandom::new(12);
        let mut ents = TempEnts::default();
        ents.spawn_smoke_clouds(Vec3::ZERO, &NoWorld, &mut rng, 0.0);
        for i in 1..=100 {
            gap_118_step(&mut ents, &mut rng, f64::from(i) * 0.1, 0.1);
        }
        let mut turned = 0;
        for t in ents.active() {
            let s = t.smoke.as_ref().unwrap();
            let age = 10.0 - s.start as f32;
            let grown = t.scale * 64.0 - s.size;
            let rate = if s.stationary { 1.5 } else { 3.0 };
            assert!((grown - age * rate).abs() < 0.01, "{grown} after {age} s");
            assert!(s.spin.abs() <= if s.stationary { 0.8 } else { 1.0 });
            let angle = 1.0 + age * 30.0 * s.spin * s.spin.abs();
            assert!((t.angles.z + angle).abs() < 0.01, "{}", t.angles.z);
            turned += usize::from(angle.abs() > 10.0);
        }
        assert!(turned > 20, "only {turned} of 37 turned");
    }

    #[test]
    fn a_smoke_puff_stops_short_of_a_wall_and_one_made_in_it_does_not_turn() {
        /// Solid from x = 95 on.
        struct Wall;
        impl FxWorld for Wall {
            fn trace_line(&self, from: Vec3, to: Vec3) -> Option<FxTrace> {
                let fraction = (95.0 - from.x) / (to.x - from.x);
                (to.x > 95.0).then_some(FxTrace {
                    fraction,
                    end: from.lerp(to, fraction),
                    normal: Vec3::NEG_X,
                })
            }
            fn point_solid(&self, point: Vec3) -> bool {
                point.x > 95.0
            }
        }
        let mut rng = FxRandom::new(12);
        let mut ents = TempEnts::default();
        let step = |ents: &mut TempEnts, rng: &mut FxRandom, time: f64, frametime: f32| {
            let clock = TempEntClock {
                time,
                frametime,
                gravity: 800.0,
            };
            ents.update_smoke(clock, &Wall, rng);
        };
        ents.spawn_smoke_clouds(Vec3::ZERO, &Wall, &mut rng, 0.0);
        // The first puff flies at 375 units a second along x: 0.5 s would take it 187.5 units.
        step(&mut ents, &mut rng, 0.5, 0.5);
        let first = &ents.active()[0];
        let fraction = 95.0 / 187.5;
        assert!((first.origin.x - 375.0 * 0.6 * 0.5 * fraction).abs() < 0.01);
        // It is thrown back at half of 0.6 of its speed, and then slowed by the think.
        assert!(first.velocity.x < 0.0);
        step(&mut ents, &mut rng, 0.51, 0.01);
        let (mut inside, mut outside) = (0, 0);
        for t in ents.active() {
            let s = t.smoke.as_ref().unwrap();
            if s.stationary && t.origin.x > 95.0 {
                inside += 1;
                assert_eq!((s.spin, s.collides), (0.0, false));
            } else if s.stationary {
                outside += 1;
                assert!(s.spin != 0.0 && s.collides);
            }
        }
        assert!(inside > 0 && outside > 10, "{inside} {outside}");
        let before: Vec<f32> = ents.active().iter().map(|t| t.angles.z).collect();
        step(&mut ents, &mut rng, 5.0, 0.01);
        for (t, before) in ents.active().iter().zip(before) {
            let s = t.smoke.as_ref().unwrap();
            assert_eq!(s.spin == 0.0, t.angles.z == before);
        }
    }

    #[test]
    fn gap_118_puffs_live_20s_and_30s_fading_in_the_last_5s() {
        let mut rng = FxRandom::new(4);
        let mut ents = TempEnts::default();
        ents.spawn_smoke_clouds(Vec3::ZERO, &NoWorld, &mut rng, 0.0);
        let mut t = 0.0;
        while t < 14.9 {
            t += 0.1;
            gap_118_step(&mut ents, &mut rng, t, 0.1);
        }
        assert!(
            ents.active().iter().all(|e| e.render_amt == 190.0),
            "no fade before the last 5 s"
        );
        while t < 20.5 {
            t += 0.05;
            gap_118_step(&mut ents, &mut rng, t, 0.05);
        }
        // The 20 s burst puffs are gone, the 30 s ring puffs are still full.
        assert!(
            ents.active()
                .iter()
                .all(|e| e.smoke.as_ref().unwrap().stationary)
        );
        assert_eq!(ents.active_smoke_puff_count(), 19);
        while t < 31.0 {
            t += 0.05;
            gap_118_step(&mut ents, &mut rng, t, 0.05);
        }
        assert_eq!(ents.active_smoke_puff_count(), 0);
    }

    fn follow_up_args() -> EventArgs {
        EventArgs {
            origin: Vec3::new(100.0, 200.0, 50.0),
            fparam1: 3.0,
            fparam2: 4.0,
            iparam1: 250,
            iparam2: 4,
            ..Default::default()
        }
    }

    #[test]
    fn gap_118_follow_up_tick_makes_two_black_smoke_sprites_like_sub_100017d0() {
        let world = Floor { frames: 30 };
        let mut ents = TempEnts::default();
        let mut rng = FxRandom::new(11);
        ents.spawn_smoke_follow_up(
            &follow_up_args(),
            SmokeCloudConfig::default(),
            &world,
            &mut rng,
            5.0,
        );
        let puffs = ents.active();
        assert_eq!(puffs.len(), 2);
        let (a, b) = (&puffs[0], &puffs[1]);
        for p in puffs {
            let ModelRef::Client(name) = p.model else {
                panic!("a client sprite");
            };
            assert!(name.starts_with("sprites/black_smoke"), "{name}");
            // `0x100032a0`: one grey in 155..=175 for all channels and both sprites.
            assert!((155..=175).contains(&p.render_color[0]));
            assert_eq!(p.render_color, [p.render_color[0]; 3]);
            assert_eq!(p.render_mode, RenderMode::TransAlpha);
            assert_eq!(p.render_amt, 200.0);
            assert!(p.has(ftent::SPRANIMATE | ftent::COLLIDEWORLD | ftent::CLIENTCUSTOM));
            assert_eq!(p.origin, Vec3::new(100.0, 200.0, 50.0));
            assert_eq!(p.retail_puff.unwrap().kind, puff_kind::BLACK_SMOKE);
        }
        assert_eq!(a.render_color, b.render_color);
        // Scales: `a4 + RANDOM_FLOAT(0, a4 / 2)`.
        assert!((1.0..=1.5).contains(&a.scale), "{}", a.scale);
        assert!((1.2..=1.8).contains(&b.scale), "{}", b.scale);
        // Animation rates 25 and 20.
        assert_eq!(a.framerate, 25.0);
        assert_eq!(b.framerate, 20.0);
        // First velocity: (3, 4, 2.5) * ((int)RANDOM_FLOAT(5, 10) + RANDOM_LONG(0, 5)).
        let k = a.velocity.x / 3.0;
        assert!(
            (5.0..=15.0).contains(&k) && (k - k.round()).abs() < 1e-3,
            "{k}"
        );
        assert!((a.velocity.y - 4.0 * k).abs() < 1e-3 && (a.velocity.z - 2.5 * k).abs() < 1e-3);
        // Second: the drift turned 15 degrees, times 0.75, times (int)RANDOM_FLOAT(2, 5) + 0..5.
        let (s, c) = 15f32.to_radians().sin_cos();
        let turned = Vec3::new(
            (3.0 * c - 4.0 * s) * 0.75,
            (3.0 * s + 4.0 * c) * 0.75,
            2.5 * 0.75,
        );
        let k = b.velocity.x / turned.x;
        assert!(
            (2.0..=10.0).contains(&k) && (k - k.round()).abs() < 1e-3,
            "{k}"
        );
        assert!((b.velocity.y - turned.y * k).abs() < 1e-2);
        assert!((b.velocity.z - turned.z * k).abs() < 1e-2);
    }

    #[test]
    fn gap_118_kind_one_never_outgrows_its_limit_but_fades_in_steps() {
        let world = Floor { frames: 200 };
        let mut ents = TempEnts::default();
        let mut rng = FxRandom::new(3);
        ents.spawn_smoke_follow_up(
            &follow_up_args(),
            SmokeCloudConfig::default(),
            &world,
            &mut rng,
            0.0,
        );
        let first = ents.active()[0].scale;
        let mut t = 0.0;
        for _ in 0..30 {
            t += 0.02;
            gap_118_step(&mut ents, &mut rng, t, 0.02);
        }
        let p = &ents.active()[0];
        // The limit of a kind 1 sprite is 1.0 and the scale starts at 1.0 or more: no growth.
        assert_eq!(p.scale, first);
        // One point at most per frame, one frame in ten.
        assert!(p.render_amt <= 200.0 && p.render_amt >= 200.0 - 30.0);
    }

    #[test]
    fn gap_118_kind_zero_grows_to_8_5_and_ignores_the_list_cap() {
        let world = Floor { frames: 200 };
        let mut ents = TempEnts::default();
        let mut rng = FxRandom::new(8);
        let cfg = SmokeCloudConfig {
            max_smokepuffs: 1,
            ..SmokeCloudConfig::default()
        };
        let spec = |kind| RetailSmoke {
            origin: Vec3::ZERO,
            direction: Vec3::ZERO,
            speed: 0,
            scale: 2.0,
            grey: 160,
            kind,
            base_velocity: None,
            wobble: false,
            framerate: 4.0,
        };
        assert!(ents.spawn_retail_smoke(spec(puff_kind::BLACK_SMOKE), cfg, &world, &mut rng, 0.0));
        // The list is full: every kind but 0 is refused (`0x100017ff`).
        assert!(!ents.spawn_retail_smoke(spec(puff_kind::BLACK_SMOKE), cfg, &world, &mut rng, 0.0));
        assert!(!ents.spawn_retail_smoke(spec(puff_kind::WALL_PUFF), cfg, &world, &mut rng, 0.0));
        assert!(ents.spawn_retail_smoke(
            spec(puff_kind::BLACK_SMOKE_SLOW),
            cfg,
            &world,
            &mut rng,
            0.0
        ));
        let slow = ents.active()[1].clone();
        assert_eq!(slow.retail_puff.unwrap().max_scale, 8.5);
        let start = slow.scale;
        gap_118_step(&mut ents, &mut rng, 0.02, 0.02);
        let grown = ents.active()[1].scale;
        assert!((grown - start * (1.0 + 1.0 / 40.0)).abs() < 1e-5);
    }

    #[test]
    fn gap_118_other_kinds_pick_their_sprites_and_the_hit_callback_turns_the_velocity() {
        let world = Floor { frames: 50 };
        let mut ents = TempEnts::default();
        let mut rng = FxRandom::new(21);
        let cfg = SmokeCloudConfig {
            max_smokepuffs: 500,
            ..SmokeCloudConfig::default()
        };
        let mut names = std::collections::BTreeSet::new();
        for kind in [
            puff_kind::WALL_PUFF,
            puff_kind::PISTOL_SMOKE,
            puff_kind::RIFLE_SMOKE,
        ] {
            for _ in 0..40 {
                assert!(ents.spawn_retail_smoke(
                    RetailSmoke {
                        origin: Vec3::new(0.0, 0.0, 10.0),
                        direction: Vec3::new(1.0, 2.0, 3.0),
                        speed: 10,
                        scale: 1.0,
                        grey: 200,
                        kind,
                        base_velocity: Some(Vec3::new(10.0, 20.0, 30.0)),
                        wobble: false,
                        framerate: 35.0,
                    },
                    cfg,
                    &world,
                    &mut rng,
                    0.0,
                ));
            }
        }
        for p in ents.active() {
            assert_eq!(p.render_mode, RenderMode::TransAdd);
            assert_eq!(p.render_amt, 150.0);
            assert_eq!(p.render_fx, renderfx::FADE_SLOW);
            let ModelRef::Client(n) = p.model else {
                panic!()
            };
            names.insert(n);
            // direction * (10 + 0..5) + base * (0.9, 0.9, 0.5)
            let k = p.velocity.x - 9.0;
            assert!((10.0..=15.0).contains(&k), "{k}");
            assert!((p.velocity.y - (2.0 * k + 18.0)).abs() < 1e-3);
            assert!((p.velocity.z - (3.0 * k + 15.0)).abs() < 1e-3);
        }
        let expect: std::collections::BTreeSet<&str> = [
            "sprites/wall_puff1.spr",
            "sprites/wall_puff2.spr",
            "sprites/wall_puff3.spr",
            "sprites/wall_puff4.spr",
            "sprites/pistol_smoke1.spr",
            "sprites/pistol_smoke2.spr",
            "sprites/rifle_smoke1.spr",
            "sprites/rifle_smoke2.spr",
            "sprites/rifle_smoke3.spr",
        ]
        .into_iter()
        .collect();
        assert_eq!(names, expect);
        // `0x10002DC0`: speed * 1.5 times (u x N) x N (not normalised: sin of the angle to N).
        let v = puff_hit_velocity(Vec3::new(100.0, 0.0, -100.0), Vec3::Z);
        assert!((v - Vec3::new(-150.0, 0.0, 0.0)).length() < 0.01, "{v:?}");
        assert_eq!(puff_hit_velocity(Vec3::ZERO, Vec3::Z), Vec3::ZERO);
        // The speed is capped at 2000 before the 1.5.
        let fast = puff_hit_velocity(Vec3::new(5000.0, 0.0, -5000.0), Vec3::Z);
        assert!(
            (fast.length() - 3000.0 / 2f32.sqrt()).abs() < 1.0,
            "{fast:?}"
        );
    }

    #[test]
    fn gap_118_wall_puff_callbacks_damp_after_frame_7_and_wobble_after_frame_6() {
        let mut t = TempEnt::prepared(ModelRef::Client("sprites/wall_puff1.spr"), 30, 0.0);
        t.frame = 8.0;
        t.velocity = Vec3::new(100.0, 50.0, 80.0);
        let mut wobble = PuffWobble::default();
        let mut rng = FxRandom::new(2);
        let plain = RetailPuff {
            kind: puff_kind::WALL_PUFF,
            max_scale: 0.0,
            wobble: false,
        };
        puff_callback(&mut t, plain, &mut wobble, &mut rng);
        assert!((t.velocity.x - 97.0).abs() < 1e-3 && (t.velocity.y - 48.5).abs() < 1e-3);
        assert_eq!(t.velocity.z, 70.0);
        t.frame = 6.5;
        let v = t.velocity;
        let wobbling = RetailPuff {
            wobble: true,
            ..plain
        };
        puff_callback(&mut t, wobbling, &mut wobble, &mut rng);
        // Between frames 6 and 7 only the wobble acts: +0.075 on both axes (direction 1).
        assert!((t.velocity.x - (v.x + 0.075)).abs() < 1e-4);
        assert!((t.velocity.y - (v.y + 0.075)).abs() < 1e-4);
    }

    #[test]
    fn gap_120_blood_sprite_drops_spin_by_the_retail_minus_256_to_minus_255() {
        // hw.dll `R_BloodSprite` (`0x101b13b0`): `RandomFloat( -256, -255 )` for x, y and z.
        let precache = precache_with_models(&[10, 11]);
        let world = Floor { frames: 8 };
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(7);
        let mut ents = TempEnts::default();
        for _ in 0..20 {
            ents.spawn_effect(
                &TempEffect::BloodSprite {
                    position: Vec3::new(0.0, 0.0, 32.0),
                    spray: 10,
                    drop: 11,
                    color: 247,
                    scale: 12,
                },
                1.0,
                &precache,
                &world,
                &mut rng,
                &mut sounds,
            );
        }
        let spinning: Vec<_> = ents
            .active()
            .iter()
            .filter(|t| t.angular_velocity != Vec3::ZERO)
            .collect();
        assert!(spinning.len() > 20, "the drops carry an avelocity");
        for t in spinning {
            for c in [
                t.angular_velocity.x,
                t.angular_velocity.y,
                t.angular_velocity.z,
            ] {
                assert!((-256.0..=-255.0).contains(&c), "{c}");
            }
        }
    }

    #[test]
    fn gap_120_shells_spin_by_minus_256_to_255_on_y_and_z() {
        // hw.dll `R_TempModel` (`0x101b4660`): x `RandomFloat( -512, 511 )`, y and z
        // `RandomFloat( -256, 255 )`.
        let world = Floor { frames: 1 };
        let mut rng = FxRandom::new(9);
        let mut ents = TempEnts::default();
        for _ in 0..200 {
            assert!(ents.spawn_temp_model(
                Vec3::new(0.0, 0.0, 100.0),
                Vec3::ZERO,
                Vec3::ZERO,
                2.5,
                ModelRef::Client("models/rshell.mdl"),
                te_bounce::SHELL,
                &world,
                &mut rng,
                0.0,
            ));
        }
        let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
        for t in ents.active() {
            let a = t.angular_velocity;
            assert!((-512.0..=511.0).contains(&a.x), "{a:?}");
            assert!((-256.0..=255.0).contains(&a.y) && (-256.0..=255.0).contains(&a.z));
            min_y = min_y.min(a.y);
            max_y = max_y.max(a.y);
        }
        assert!(min_y < -240.0 && max_y > 240.0, "the whole range is used");
    }

    #[test]
    fn gap_120_explosion2_light_is_the_retail_black_350_unit_light() {
        // hw.dll case 12 of the temp entity switch (`0x101afaa0`): `R_AllocDlight( 0 )` has
        // zeroed the colour and the case leaves it alone.
        let precache = PrecacheTables::default();
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(1);
        let mut ents = TempEnts::default();
        ents.spawn_effect(
            &TempEffect::Explosion2 {
                position: Vec3::new(1.0, 2.0, 3.0),
                color: 3,
                count: 4,
            },
            10.0,
            &precache,
            &NoWorld,
            &mut rng,
            &mut sounds,
        );
        let lights: Vec<_> = ents
            .take_effects()
            .into_iter()
            .filter_map(|e| match e {
                RenderEffect::Light(l) => Some(l),
                _ => None,
            })
            .collect();
        assert_eq!(lights.len(), 1);
        let l = &lights[0];
        assert_eq!(l.color, [0, 0, 0]);
        assert_eq!(l.radius, 350.0);
        assert_eq!(l.decay, 300.0);
        assert!((l.die - 10.5).abs() < 1e-9);
        assert_eq!(l.origin, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn the_generator_is_deterministic_and_bounded() {
        let mut a = FxRandom::new(5);
        let mut b = FxRandom::new(5);
        for _ in 0..100 {
            let x = a.long(-3, 4);
            assert_eq!(x, b.long(-3, 4));
            assert!((-3..=4).contains(&x));
            let f = a.float(1.0, 2.0);
            assert_eq!(f, b.float(1.0, 2.0));
            assert!((1.0..2.0).contains(&f));
        }
        assert_eq!(a.long(5, 5), 5);
        assert_eq!(a.long(5, 1), 5);
    }

    fn shell_ent(ents: &mut TempEnts, world: &dyn FxWorld, pos: Vec3, vel: Vec3) {
        let mut rng = FxRandom::new(3);
        assert!(ents.spawn_temp_model(
            pos,
            vel,
            Vec3::ZERO,
            10.0,
            ModelRef::Client("models/rshell.mdl"),
            te_bounce::SHELL,
            world,
            &mut rng,
            0.0,
        ));
    }

    fn run(ents: &mut TempEnts, world: &dyn FxWorld, from: f64, steps: usize) -> SoundQueue {
        let mut rng = FxRandom::new(9);
        let mut sounds = SoundQueue::default();
        for i in 0..steps {
            ents.update(clock(from + 0.05 * i as f64), world, &mut rng, &mut sounds);
        }
        sounds
    }

    #[test]
    fn a_shell_falls_and_rests_on_the_floor() {
        let world = Floor { frames: 1 };
        let mut ents = TempEnts::default();
        shell_ent(
            &mut ents,
            &world,
            Vec3::new(0.0, 0.0, 20.0),
            Vec3::new(30.0, 0.0, 50.0),
        );
        let start_z = ents.active()[0].origin.z;
        run(&mut ents, &world, 0.0, 120);
        let t = &ents.active()[0];
        assert!(t.origin.z < start_z);
        assert!(
            t.origin.z >= -0.01 && t.origin.z < 1.0,
            "z = {}",
            t.origin.z
        );
        assert_eq!(t.velocity, Vec3::ZERO);
        assert!(!t.has(ftent::GRAVITY));
        assert!(t.origin.x > 0.0);
    }

    #[test]
    fn a_bounce_scales_speed_by_the_bounce_factor() {
        let world = Floor { frames: 1 };
        let mut ents = TempEnts::default();
        let mut rng = FxRandom::new(1);
        let mut sounds = SoundQueue::default();
        let t = ents
            .alloc(Vec3::new(0.0, 0.0, 1.0), ModelRef::None, &world, 0.0)
            .unwrap();
        t.flags = ftent::COLLIDEWORLD;
        t.bounce_factor = 0.4;
        t.velocity = Vec3::new(0.0, 0.0, -500.0);
        t.die = 100.0;
        ents.update(clock(0.0), &world, &mut rng, &mut sounds);
        let t = &ents.active()[0];
        assert!((t.velocity.z - 200.0).abs() < 0.01, "{:?}", t.velocity);
    }

    #[test]
    fn no_world_means_no_collision() {
        let mut ents = TempEnts::default();
        shell_ent(&mut ents, &NoWorld, Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        run(&mut ents, &NoWorld, 0.0, 20);
        let t = &ents.active()[0];
        assert!(t.origin.z < -10.0);
        assert!(t.velocity.z < 0.0);
    }

    #[test]
    fn a_fade_starts_at_die() {
        let world = NoWorld;
        let mut ents = TempEnts::default();
        let t = ents.alloc(Vec3::ZERO, ModelRef::None, &world, 0.0).unwrap();
        t.flags |= ftent::FADEOUT;
        t.die = 2.0;
        t.base_render_amt = 255.0;
        let mut rng = FxRandom::new(1);
        let mut sounds = SoundQueue::default();
        // An opaque entry becomes a translucent one when the fade starts.
        for (time, amt, mode) in [
            (1.0, 255.0, RenderMode::Normal),
            (2.0, 255.0, RenderMode::Normal),
            (2.5, 191.0, RenderMode::TransTexture),
            (3.0, 127.0, RenderMode::TransTexture),
            (3.75, 31.0, RenderMode::TransTexture),
        ] {
            ents.update(clock(time), &world, &mut rng, &mut sounds);
            let t = &ents.active()[0];
            assert_eq!((t.render_amt, t.render_mode), (amt, mode), "at {time}");
        }
        ents.update(clock(4.0), &world, &mut rng, &mut sounds);
        assert!(ents.active().is_empty());
    }

    #[test]
    fn a_shell_clinks_on_its_first_bounce() {
        let world = Floor { frames: 1 };
        let mut ents = TempEnts::default();
        shell_ent(
            &mut ents,
            &world,
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -300.0),
        );
        let sounds = run(&mut ents, &world, 0.0, 4);
        assert!(!sounds.pending().is_empty());
    }

    #[test]
    fn degenerate_inputs_give_no_nan() {
        struct ZeroNormal;
        impl FxWorld for ZeroNormal {
            fn trace_line(&self, from: Vec3, to: Vec3) -> Option<FxTrace> {
                Some(FxTrace {
                    fraction: 0.5,
                    end: (from + to) * 0.5,
                    normal: Vec3::ZERO,
                })
            }
        }
        let mut rng = FxRandom::new(1);
        let mut sounds = SoundQueue::default();
        for world in [&ZeroNormal as &dyn FxWorld, &NoWorld] {
            let mut ents = TempEnts::default();
            shell_ent(
                &mut ents,
                world,
                Vec3::new(0.0, 0.0, 5.0),
                Vec3::new(10.0, 0.0, -10.0),
            );
            for ft in [0.0_f32, 0.05, f32::NAN] {
                let c = TempEntClock {
                    time: 0.1,
                    frametime: ft,
                    gravity: 800.0,
                };
                ents.update(c, world, &mut rng, &mut sounds);
            }
            let t = &ents.active()[0];
            assert!(t.origin.is_finite() && t.velocity.is_finite() && t.angles.is_finite());
        }
    }

    fn sample_59_temp_effects() -> Vec<wire::TempEntity> {
        let p = Vec3::new(0.0, 0.0, 16.0);
        let q = Vec3::new(32.0, 16.0, 24.0);
        let beam = wire::BeamParams {
            sprite: 1,
            start_frame: 0,
            frame_rate: 10,
            life: 10,
            width: 8,
            noise: 2,
            color: [255, 128, 64],
            brightness: 255,
            speed: 5,
        };
        vec![
            wire::beam_points(p, q, &beam),
            wire::beam_ent_point(1, q, &beam),
            wire::gunshot(p),
            wire::explosion(p, 1, 10, 15, 0),
            wire::tar_explosion(p),
            wire::smoke(p, 1, 10, 10),
            wire::tracer(p, q),
            wire::lightning(p, q, 5, 10, 4, 1),
            wire::beam_ents(1, 2, &beam),
            wire::sparks(p),
            wire::lava_splash(p),
            wire::teleport(p),
            wire::explosion2(p, 10, 8),
            wire::bsp_decal(p, 1, 0, None),
            wire::implosion(p, 32, 12, 5),
            wire::sprite_trail(p, q, 1, 3, 5, 4, 2, 10),
            wire::sprite(p, 1, 10, 255),
            wire::beam_sprite(p, q, 1, 2),
            wire::beam_torus(p, q, &beam),
            wire::beam_disk(p, q, &beam),
            wire::beam_cylinder(p, q, &beam),
            wire::beam_follow(1, 1, 5, 4, [255, 0, 0], 200),
            wire::glow_sprite(p, 1, 5, 5, 255),
            wire::beam_ring(1, 2, &beam),
            wire::streak_splash(p, q, 4, 6, 100, 50),
            wire::dlight(p, 20, [255, 255, 200], 5, 10),
            wire::elight(1, p, 80.0, [255, 0, 0], 5, 10.0),
            wire::text_message(1, 0, 0, 0, [255; 4], [255; 4], 10, 10, 50, None, "hi"),
            wire::line(p, q, 10, [255, 0, 0]),
            wire::box_fx(p, q, 10, [0, 255, 0]),
            wire::kill_beam(1),
            wire::large_funnel(p, 1, 0),
            wire::blood_stream(p, q, 70, 50),
            wire::show_line(p, q),
            wire::blood(p, q, 70, 80),
            wire::decal(p, 1, 0),
            wire::fizz(1, 1, 10),
            wire::model(p, Vec3::Z, 0, 1, 1, 10),
            wire::explode_model(p, 50.0, 1, 3, 10),
            wire::break_model(p, Vec3::splat(8.0), Vec3::Z, 10, 1, 2, 10, 0),
            wire::gunshot_decal(p, 0, 1),
            wire::sprite_spray(p, q, 1, 3, 20, 5),
            wire::armor_ricochet(p, 5),
            wire::player_decal(1, p, 0, 0),
            wire::bubbles(p, q, 64.0, 1, 3, 8.0),
            wire::bubble_trail(p, q, 64.0, 1, 3, 8.0),
            wire::blood_sprite(p, 1, 2, 70, 4),
            wire::world_decal(p, 1),
            wire::world_decal_high(p, 1),
            wire::decal_high(p, 1, 0),
            wire::projectile(p, Vec3::X * 50.0, 1, 10, 1),
            wire::spray(p, Vec3::Z, 1, 3, 20, 5, 5),
            wire::player_sprites(1, 1, 2, 4),
            wire::particle_burst(p, 40, 70, 5),
            wire::fire_field(p, 32, 1, 3, 0, 10),
            wire::player_attachment(1, 35.0, 1, 15),
            wire::multi_gunshot(p, Vec3::X, 0.1, 0.1, 3, 1),
            wire::user_tracer(p, Vec3::X * 100.0, 5, 4, 20),
            wire::kill_player_attachments(1),
        ]
    }

    fn spawn_category(filter: fn(u8) -> bool) -> (TempEnts, Vec<RenderEffect>, usize) {
        let precache = precache_with_models(&[1, 2, 3]);
        let world = Floor { frames: 8 };
        let mut ents = TempEnts::default();
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(9);
        let mut count = 0usize;
        for item in &sample_59_temp_effects() {
            if !filter(item.te_type) {
                continue;
            }
            let eff = item.decode().unwrap();
            assert!(!matches!(eff, TempEffect::Other { .. }));
            ents.spawn_effect(&eff, 1.0, &precache, &world, &mut rng, &mut sounds);
            count += 1;
        }
        ents.update(clock(1.05), &world, &mut rng, &mut sounds);
        let effects = ents.take_effects();
        (ents, effects, count)
    }

    fn is_beam_or_line(id: u8) -> bool {
        use wire::te;
        matches!(
            id,
            te::BEAMPOINTS
                | te::BEAMENTPOINT
                | te::LIGHTNING
                | te::BEAMENTS
                | te::BEAMSPRITE
                | te::BEAMTORUS
                | te::BEAMDISK
                | te::BEAMCYLINDER
                | te::BEAMFOLLOW
                | te::BEAMRING
                | te::LINE
                | te::BOX
                | te::KILLBEAM
                | te::SHOWLINE
        )
    }

    fn is_explosion_or_light(id: u8) -> bool {
        use wire::te;
        matches!(
            id,
            te::EXPLOSION
                | te::TAREXPLOSION
                | te::SMOKE
                | te::SPARKS
                | te::LAVASPLASH
                | te::TELEPORT
                | te::EXPLOSION2
                | te::IMPLOSION
                | te::DLIGHT
                | te::ELIGHT
                | te::LARGEFUNNEL
                | te::FIZZ
                | te::EXPLODEMODEL
                | te::FIREFIELD
        )
    }

    fn is_gunshot_blood_or_tracer(id: u8) -> bool {
        use wire::te;
        matches!(
            id,
            te::GUNSHOT
                | te::TRACER
                | te::STREAK_SPLASH
                | te::BLOODSTREAM
                | te::BLOOD
                | te::MODEL
                | te::BREAKMODEL
                | te::GUNSHOTDECAL
                | te::ARMOR_RICOCHET
                | te::BLOODSPRITE
                | te::PROJECTILE
                | te::SPRAY
                | te::PARTICLEBURST
                | te::MULTIGUNSHOT
                | te::USERTRACER
        )
    }

    fn is_decal_sprite_hud_or_attachment(id: u8) -> bool {
        use wire::te;
        matches!(
            id,
            te::BSPDECAL
                | te::SPRITETRAIL
                | te::SPRITE
                | te::GLOWSPRITE
                | te::TEXTMESSAGE
                | te::DECAL
                | te::SPRITE_SPRAY
                | te::PLAYERDECAL
                | te::BUBBLES
                | te::BUBBLETRAIL
                | te::WORLDDECAL
                | te::WORLDDECALHIGH
                | te::DECALHIGH
                | te::PLAYERSPRITES
                | te::PLAYERATTACHMENT
                | te::KILLPLAYERATTACHMENTS
        )
    }

    #[test]
    fn te_beams_and_lines_produce_effects_and_kill_beam() {
        let (_ents, effects, count) = spawn_category(is_beam_or_line);
        assert_eq!(count, 14);
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, RenderEffect::Beam { .. }))
        );
        assert!(effects.iter().any(|e| matches!(
            e,
            RenderEffect::Beam {
                effect: TempEffect::KillBeam { entity: 1 },
                ..
            }
        )));
    }

    #[test]
    fn te_explosions_sparks_and_lights_produce_effects_and_dlights() {
        let (_ents, effects, count) = spawn_category(is_explosion_or_light);
        assert_eq!(count, 14);
        assert!(effects.iter().any(|e| matches!(e, RenderEffect::Light(_))));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, RenderEffect::Particles(_)))
        );
    }

    #[test]
    fn te_gunshots_blood_tracers_and_brass_drive_tempents() {
        let (mut ents, effects, count) = spawn_category(is_gunshot_blood_or_tracer);
        assert_eq!(count, 15);
        assert!(!effects.is_empty());
        assert!(!ents.active().is_empty());

        let precache = precache_with_models(&[1, 2, 3]);
        let world = Floor { frames: 8 };
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(9);
        let p = Vec3::new(0.0, 0.0, 16.0);
        let brass = wire::model(p, Vec3::Y * 40.0, 10, 1, 1, 10);
        ents.spawn_brass_usermsg(&brass.payload, 2.0, &precache, &world, &mut rng);
        ents.spawn_particle_msg(&cs_proto48::messages::ParticleMsg {
            origin: p,
            direction: [0, 0, 16],
            count: 25,
            color: 70,
        });
        ents.update(clock(2.1), &world, &mut rng, &mut sounds);
        assert!(!ents.take_effects().is_empty());
    }

    #[test]
    fn te_decals_sprites_hud_and_player_attachments_drive_tempents() {
        let (mut ents, effects, count) = spawn_category(is_decal_sprite_hud_or_attachment);
        assert_eq!(count, 16);
        assert!(!effects.is_empty());

        let precache = precache_with_models(&[1, 2, 3]);
        let world = Floor { frames: 8 };
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(9);
        ents.spawn_effect(
            &TempEffect::PlayerAttachment {
                entity: 2,
                offset_z: 30.0,
                model: 1,
                life: 20,
            },
            2.0,
            &precache,
            &world,
            &mut rng,
            &mut sounds,
        );
        assert!(ents.active().iter().any(|t| t.client_entity == 2));
        ents.kill_player_attachments(2);
        assert!(!ents.active().iter().any(|t| t.client_entity == 2));
    }

    #[test]
    fn temp_effects_cover_all_59_active_ids() {
        let mut seen = std::collections::BTreeSet::new();
        for f in [
            is_beam_or_line as fn(u8) -> bool,
            is_explosion_or_light,
            is_gunshot_blood_or_tracer,
            is_decal_sprite_hud_or_attachment,
        ] {
            for item in &sample_59_temp_effects() {
                if f(item.te_type) {
                    assert!(seen.insert(item.te_type), "duplicate TE {}", item.te_type);
                }
            }
        }
        assert_eq!(seen.len(), 59);
    }

    #[test]
    fn blood_sprite_populates_crimson_palette_rgb_not_white() {
        for idx in 247u8..=251u8 {
            let rgb = goldsrc_palette_rgb(idx);
            assert!(
                rgb[0] > 100 && rgb[1] < 30 && rgb[2] < 30,
                "expected crimson for palette index {idx}, got {rgb:?}"
            );
        }

        let mut ents = TempEnts::default();
        let precache = precache_with_models(&[10, 11]);
        let world = Floor { frames: 8 };
        let mut sounds = SoundQueue::default();
        let mut rng = FxRandom::new(42);
        ents.spawn_effect(
            &TempEffect::BloodSprite {
                position: Vec3::new(0.0, 0.0, 32.0),
                spray: 10,
                drop: 11,
                color: 247,
                scale: 12,
            },
            1.0,
            &precache,
            &world,
            &mut rng,
            &mut sounds,
        );
        assert!(!ents.active().is_empty(), "expected impact spray + drops");
        for t in ents.active() {
            assert!(
                t.palette_color.is_some(),
                "blood tempent must preserve palette_color"
            );
            assert!(
                t.render_color[0] > 100 && t.render_color[1] < 30 && t.render_color[2] < 30,
                "blood tempent render_color must be dark crimson, not white: {:?}",
                t.render_color
            );
        }
    }
}
