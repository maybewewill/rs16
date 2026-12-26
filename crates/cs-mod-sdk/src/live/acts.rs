//! What the game does with entities, set off by a plugin: hurt, use, touch, think, walk, play a
//! sequence. And what an entity sees. Where an [`Entity`] is wanted, a [`Player`](crate::Player)
//! does it, too.

use cs_mod_api::LiveValue;

use super::entities::or_none;
use super::{Answer, Entity, FromLive, ask};
use crate::bridge::HostBridge;

/// The kind of damage of a grenade.
pub const DMG_BLAST: u32 = 1 << 6;

/// How an entity is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UseType {
    Off,
    On,
    Set,
    #[default]
    Toggle,
}

/// Who and what does the damage, and its kind: a sum of `DMG_` numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Harm {
    pub attacker: Option<Entity>,
    /// The thing that hits, a grenade for example; without it the attacker.
    pub inflictor: Option<Entity>,
    pub bits: u32,
}

impl Harm {
    pub fn by(attacker: impl Into<Entity>) -> Self {
        Self {
            attacker: Some(attacker.into()),
            ..Self::default()
        }
    }
}

/// A sequence of a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sequence {
    pub number: i32,
    /// How much of the 256 steps of `frame` pass in a second.
    pub frame_rate: f32,
    pub loops: bool,
    /// How fast it is made to walk, in units a second.
    pub ground_speed: f32,
}

impl FromLive for Sequence {
    fn from_live(value: LiveValue) -> Option<Self> {
        let mut all = Vec::<LiveValue>::from_live(value)?.into_iter();
        Some(Self {
            number: i32::from_live(all.next()?)?,
            frame_rate: f32::from_live(all.next()?)?,
            loops: bool::from_live(all.next()?)?,
            ground_speed: f32::from_live(all.next()?)?,
        })
    }
}

/// Hurts all within `radius` as a grenade does: less far away, through walls, not in or out of
/// water.
pub fn radius_damage(
    host: &mut impl HostBridge,
    origin: [f32; 3],
    damage: f32,
    radius: f32,
    by: Harm,
) -> Answer<()> {
    let args = [
        origin.into(),
        damage.into(),
        radius.into(),
        or_none(by.attacker),
        or_none(by.inflictor),
        LiveValue::Int(by.bits.into()),
    ];
    ask(host, "radius_damage", &args)
}

/// Whether no wall is between the eyes of the first and the eyes or the middle of the other. Where
/// it looks does not matter.
pub fn can_see(
    host: &mut impl HostBridge,
    from: impl Into<Entity>,
    other: impl Into<Entity>,
) -> Answer<bool> {
    let (from, other): (Entity, Entity) = (from.into(), other.into());
    ask(host, "ent_can_see", &[from.into(), other.into()])
}

/// Whether a point is within what it sees at once, walls or not. Without `height` the point may be
/// far above or below.
pub fn in_view_cone(
    host: &mut impl HostBridge,
    from: impl Into<Entity>,
    point: [f32; 3],
    height: bool,
) -> Answer<bool> {
    let from: Entity = from.into();
    let args = [from.into(), point.into(), height.into()];
    ask(host, "ent_in_cone", &args)
}

impl Entity {
    /// Hurts a hostage, a breakable, a player. Whether it was hurt.
    pub fn damage(self, host: &mut impl HostBridge, amount: f32, by: Harm) -> Answer<bool> {
        let args = [
            self.into(),
            amount.into(),
            or_none(by.attacker),
            or_none(by.inflictor),
            LiveValue::Int(by.bits.into()),
        ];
        ask(host, "ent_damage", &args)
    }

    /// As a player at a button does it; `by` is that player.
    pub fn use_it(
        self,
        host: &mut impl HostBridge,
        by: Option<Entity>,
        how: UseType,
        value: f32,
    ) -> Answer<()> {
        let how = LiveValue::Int(how as i64);
        ask(
            host,
            "ent_use",
            &[self.into(), or_none(by), how, value.into()],
        )
    }

    /// The game does what it does when `other` runs into the entity.
    pub fn touch(self, host: &mut impl HostBridge, other: impl Into<Entity>) -> Answer<()> {
        let other: Entity = other.into();
        ask(host, "ent_touch", &[self.into(), other.into()])
    }

    /// The game does what the entity does at its `nextthink`.
    pub fn think(self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "ent_think", &[self.into()])
    }

    /// Whether there was a floor within 256 units below.
    pub fn drop_to_floor(self, host: &mut impl HostBridge) -> Answer<bool> {
        ask(host, "ent_drop", &[self.into()])
    }

    /// A step on the ground in the direction `yaw`, stairs too. Whether there was room.
    pub fn walk(self, host: &mut impl HostBridge, yaw: f32, distance: f32) -> Answer<bool> {
        ask(
            host,
            "ent_walk",
            &[self.into(), yaw.into(), distance.into()],
        )
    }

    pub fn find_sequence(self, host: &mut impl HostBridge, name: &str) -> Answer<Option<Sequence>> {
        ask(host, "ent_sequence", &[self.into(), name.into()])
    }

    /// Plays a sequence of the model, by name or number, from its first frame. `speed` 1 is as it
    /// was made.
    pub fn play(
        self,
        host: &mut impl HostBridge,
        sequence: impl Into<LiveValue>,
        speed: f32,
    ) -> Answer<()> {
        ask(
            host,
            "ent_play",
            &[self.into(), sequence.into(), speed.into()],
        )
    }

    /// Turns a part of the model, controller 0 to 3, and says where it is now.
    pub fn set_controller(
        self,
        host: &mut impl HostBridge,
        controller: u8,
        value: f32,
    ) -> Answer<f32> {
        ask(
            host,
            "ent_controller",
            &[self.into(), controller.into(), value.into()],
        )
    }

    /// The box around one sequence, or the one of the whole model.
    pub fn model_box(
        self,
        host: &mut impl HostBridge,
        sequence: Option<i32>,
    ) -> Answer<Option<([f32; 3], [f32; 3])>> {
        let sequence = sequence.map_or(LiveValue::None, LiveValue::from);
        let corners: Option<Vec<[f32; 3]>> = ask(host, "ent_model_box", &[self.into(), sequence])?;
        Ok(corners.and_then(|c| Some((*c.first()?, *c.get(1)?))))
    }
}
