//! A brain that plays like a good person: it sees and hears what a player can, remembers it, plays
//! with its team after a plan and moves the mouse like a hand.
//!
//! It knows nothing of the server. A body (a bot of the server, the client that records films) says
//! what the player perceives ([`Me`], [`Mate`], [`Round`]) and shows the enemies to [`sight`], the
//! one place that decides whether they can be seen; the brain gives back an [`Act`].
//!
//! What everybody knows of a map is in [`map::MapSense`], shared by all; [`team::Team`] is what a team knows
//! and plans, [`mind::Mind`] one player. Both are small, can be copied, and put back later.

use glam::Vec3;

use crate::combat::{CombatInventory, angles_to};
use crate::nav_gen::NavWorld;
use crate::nav_mesh::NavMesh;
use crate::path::{PathObstacles, PathScratch};
use crate::profile::{BotTeam, BotWeapon};
use crate::tactics::{RadioMessage, SmokeCloud, SoundKind};

pub mod board;
pub mod fight;
pub mod hand;
pub mod legs;
pub mod map;
pub mod mind;
pub mod money;
pub mod sight;
pub mod skill;
pub mod team;
pub mod throw;

pub use mind::Mind;
pub use skill::{Dice, Skill};
pub use team::Team;

pub type Id = u8;

/// What players know of themselves.
#[derive(Debug, Clone)]
pub struct Me {
    pub id: Id,
    pub team: BotTeam,
    /// The middle of the body: 36 above the floor when standing.
    pub pos: Vec3,
    pub eye: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub punch: Vec3,
    pub fov: f32,
    pub ground: bool,
    pub ducked: bool,
    /// The ladder they hang on.
    pub ladder: Option<(Vec3, Vec3)>,
    pub health: f32,
    pub armor: f32,
    pub helmet: bool,
    pub money: i32,
    pub inv: CombatInventory,
    /// The weapon in the hands can fire now.
    pub ready: bool,
    pub reloading: bool,
    /// How fast they run with it.
    pub top: f32,
    pub bomb: bool,
    pub kit: bool,
    pub vip: bool,
    pub in_site: bool,
    /// How white the screen is, from 0 to 1.
    pub white: f32,
}

/// Whose screen is whiter than this sees nothing.
pub const BLIND: f32 = 0.7;

impl Me {
    pub fn feet(&self) -> Vec3 {
        self.pos - Vec3::Z * if self.ducked { 18.0 } else { 36.0 }
    }

    pub fn blind(&self) -> bool {
        self.white > BLIND
    }

    pub fn weapon(&self) -> BotWeapon {
        self.inv.active_weapon.unwrap_or(BotWeapon::Knife)
    }
}

/// A living teammate: the radar shows where they are.
#[derive(Debug, Clone, Copy)]
pub struct Mate {
    pub id: Id,
    pub pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub human: bool,
    pub bomb: bool,
    pub kit: bool,
    pub vip: bool,
    pub health: f32,
    pub weapon: Option<BotWeapon>,
    pub primary: Option<BotWeapon>,
    pub money: i32,
}

/// An enemy as the game has it. Only [`sight`] and [`mind::Mind`]'s eyes read this: what comes
/// out is what can be seen.
#[derive(Debug, Clone, Copy)]
pub struct Other {
    pub id: Id,
    pub pos: Vec3,
    pub eye: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub ducked: bool,
    pub weapon: Option<BotWeapon>,
    pub bomb: bool,
    pub vip: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Planted {
    /// `None` for CTs of whom nobody has seen or heard it yet: the screen only says that there is one.
    pub pos: Option<Vec3>,
    /// When it goes off.
    pub blows: f32,
    pub defuser: Option<Id>,
    /// When the running defusal is done.
    pub done: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hostage {
    pub id: u32,
    pub pos: Vec3,
    pub follows: Option<Id>,
}

/// A weapon on the floor; whether somebody sees it is up to the brain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lying {
    pub pos: Vec3,
    pub weapon: BotWeapon,
}

/// A sound at its place; who hears it, and how well, is up to the brain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Noise {
    pub from: Option<Id>,
    pub team: Option<BotTeam>,
    pub pos: Vec3,
    pub kind: SoundKind,
    /// How far a person hears it.
    pub reach: f32,
    pub time: f32,
}

/// What the screen shows of the round.
#[derive(Debug, Clone, Default)]
pub struct Round {
    pub now: f32,
    /// Counts the rounds, for everything that is decided once in each.
    pub number: u32,
    /// Seconds since the start, below 0 while everybody is frozen.
    pub age: f32,
    /// Seconds until the time is over.
    pub left: f32,
    pub planted: Option<Planted>,
    /// The bomb on the floor. Only terrorists are shown it.
    pub dropped: Option<Vec3>,
    /// CTs have them on their radar. Terrorists know where they last saw or heard them.
    pub hostages: Vec<Hostage>,
    /// The living terrorists and the living CTs: the score board shows them.
    pub alive: [Vec<Id>; 2],
    pub gravity: f32,
}

/// Something in the way that opens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub at: Vec3,
    /// From the body to its nearest side.
    pub far: f32,
    /// A door for the use key; else something to break.
    pub door: bool,
}

/// What somebody outside told the player: where to be, and where to look while nobody is in sight.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Order {
    pub go: Option<Vec3>,
    pub look: Option<(f32, f32)>,
}

/// Everything around that a mind needs to think.
pub struct Around<'a> {
    pub world: &'a dyn NavWorld,
    pub mesh: &'a NavMesh,
    pub map: &'a map::MapSense,
    pub round: &'a Round,
    pub smokes: &'a [SmokeCloud],
    pub noises: &'a [Noise],
    /// Living teammates without the player.
    pub mates: &'a [Mate],
    pub others: &'a [Other],
    pub obstacles: &'a PathObstacles,
    pub lying: &'a [Lying],
    pub block: Option<Block>,
    pub order: Option<Order>,
    pub skill: Skill,
}

/// What the player does until the next command.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Act {
    pub yaw: f32,
    pub pitch: f32,
    /// Direction in the world and how fast, at most 1.
    pub go: glam::Vec2,
    /// Where the legs want to go, also while the hands make them wait.
    pub way: glam::Vec2,
    /// With the walk key: no steps to hear.
    pub quiet: bool,
    pub jump: bool,
    pub duck: bool,
    pub fire: bool,
    pub fire2: bool,
    pub reload: bool,
    pub hold_use: bool,
    pub weapon: Option<BotWeapon>,
    /// Throws this one away, for a better one on the floor.
    pub drop: Option<BotWeapon>,
    pub say: Option<RadioMessage>,
}

/// Small helpers of the parts.
pub struct Smart;

impl Smart {
    pub fn angles(from: Vec3, to: Vec3) -> (f32, f32) {
        angles_to(from, to)
    }
}

/// Buffers that need not be made anew for every thought.
#[derive(Debug, Clone, Default)]
pub struct Scratch {
    pub path: PathScratch,
    /// Searches for a throw that are left in this frame: each costs some hundred traces.
    pub throws: u8,
}
