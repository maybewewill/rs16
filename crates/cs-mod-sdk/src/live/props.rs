//! Things in the world that tell who touches and who uses them, and that move.

use cs_mod_api::LiveValue;

use super::call::{Args, Reply, with_func};
use super::entities::Entity;
use super::{Answer, ask, or_none};
use crate::bridge::HostBridge;
use crate::player::Player;

/// A kind of thing with a model, of which there may be many. They go when a round starts, with the
/// map and with the module.
///
/// ```ignore
/// const LOOT: Prop = Prop::of("models/w_ak47.mdl");
/// // While the module is loaded:
/// LOOT.open(host)?;
/// LOOT.on_touch(host, |host, player, entity| { /* give it and remove the entity */ })?;
/// // Later:
/// LOOT.add(host, [0.0, 0.0, 64.0], 90.0)?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    pub model: &'static str,
    /// Two kinds with the same model need different names; without one it is the model.
    pub name: &'static str,
    /// Players cannot walk through it.
    pub solid: bool,
    /// It falls to the ground.
    pub falls: bool,
    /// Width, depth and height; the middle of its bottom is where it is.
    pub size: [f32; 3],
    /// The name of a sequence of the model.
    pub animation: &'static str,
    /// It stays when a round starts.
    pub keep: bool,
}

impl Prop {
    pub const fn of(model: &'static str) -> Self {
        Self {
            model,
            name: "",
            solid: false,
            falls: false,
            size: [32.0; 3],
            animation: "",
            keep: false,
        }
    }

    fn key(&self) -> LiveValue {
        let name = if self.name.is_empty() {
            self.model
        } else {
            self.name
        };
        name.into()
    }

    pub fn open(&self, host: &mut impl HostBridge) -> Answer<()> {
        let args = [
            self.key(),
            self.model.into(),
            self.solid.into(),
            self.falls.into(),
            self.size.into(),
            or_none(self.animation),
            self.keep.into(),
        ];
        ask(host, "prop_open", &args)
    }

    /// Once for each time a player comes to it.
    pub fn on_touch<H: HostBridge, R: Into<Reply>>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Player, Entity) -> R + 'static,
    ) -> Answer<()> {
        let func = move |host: &mut H, args: &mut Args| {
            let (player, entity) = (args.player(), args.take().unwrap_or(Entity(0)));
            func(host, player, entity).into()
        };
        with_func(host, "prop_touch", vec![self.key()], 1, func).map(|_| ())
    }

    /// A player looks at it from near and presses the key to use things.
    pub fn on_use<H: HostBridge, R: Into<Reply>>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Player, Entity) -> R + 'static,
    ) -> Answer<()> {
        let func = move |host: &mut H, args: &mut Args| {
            let (player, entity) = (args.player(), args.take().unwrap_or(Entity(0)));
            func(host, player, entity).into()
        };
        with_func(host, "prop_use", vec![self.key()], 1, func).map(|_| ())
    }

    /// It is at the end of its way.
    pub fn on_arrive<H: HostBridge, R: Into<Reply>>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H, Entity) -> R + 'static,
    ) -> Answer<()> {
        let func = move |host: &mut H, args: &mut Args| {
            func(host, args.take().unwrap_or(Entity(0))).into()
        };
        with_func(host, "prop_arrive", vec![self.key()], 1, func).map(|_| ())
    }

    /// `None` when another plugin was against it.
    pub fn add(
        &self,
        host: &mut impl HostBridge,
        at: [f32; 3],
        yaw: f32,
    ) -> Answer<Option<Entity>> {
        ask(host, "prop_add", &[self.key(), at.into(), yaw.into()])
    }

    pub fn all(&self, host: &mut impl HostBridge) -> Answer<Vec<Entity>> {
        ask(host, "prop_all", &[self.key()])
    }

    /// Removes all of them.
    pub fn clear(&self, host: &mut impl HostBridge) -> Answer<()> {
        ask(host, "prop_clear", &[self.key()])
    }

    /// Plays a sequence of the model by its name. `speed` 1 is as it was made.
    pub fn animate(
        &self,
        host: &mut impl HostBridge,
        entity: Entity,
        animation: &str,
        speed: f32,
    ) -> Answer<()> {
        let args = [self.key(), entity.into(), animation.into(), speed.into()];
        ask(host, "prop_animate", &args)
    }

    /// Moves it along a curve through these places in this time, and turns it that way.
    /// `again`: from the last back to the first, without an end.
    pub fn go(
        &self,
        host: &mut impl HostBridge,
        entity: Entity,
        points: &[[f32; 3]],
        seconds: f32,
        again: bool,
    ) -> Answer<()> {
        let points: Vec<LiveValue> = points.iter().map(|p| (*p).into()).collect();
        let args = [
            self.key(),
            entity.into(),
            points.into(),
            seconds.into(),
            again.into(),
        ];
        ask(host, "prop_move", &args)
    }

    /// It stays where it is. False when it did not move.
    pub fn stop(&self, host: &mut impl HostBridge, entity: Entity) -> Answer<bool> {
        ask(host, "prop_stop", &[self.key(), entity.into()])
    }
}
