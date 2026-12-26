//! What a player can take and do: zombies, scouts, bosses.

use cs_mod_api::LiveValue;

use super::call::{Args, Reply, with_func};
use super::{Answer, ask, or_none};
use crate::bridge::HostBridge;
use crate::player::Player;

/// A class of players by its name. What is `None` or empty is as in the game.
///
/// ```ignore
/// const ZOMBIE: PlayerClass = PlayerClass {
///     health: Some(1500.0),
///     weapons: Some(""),
///     ..PlayerClass::named("Zombie")
/// };
/// // While the module is loaded:
/// ZOMBIE.open(host)?;
/// ZOMBIE.ability(host, "Leap", "use", 8.0, |host, player| { /* ... */ })?;
/// // Later:
/// ZOMBIE.give(host, player)?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerClass {
    pub name: &'static str,
    pub health: Option<f32>,
    pub armor: Option<f32>,
    /// 250 is usual with the knife.
    pub speed: Option<f32>,
    /// 1.0 is usual.
    pub gravity: Option<f32>,
    /// The folder in `models/player`, or `"zombie"`: the server's own zombie, with claws.
    pub model: &'static str,
    pub glow: Option<[u8; 3]>,
    /// What each hit with the knife takes.
    pub knife_damage: Option<f32>,
    /// The file of the knife as the player sees it.
    pub knife: &'static str,
    /// The weapons they may have, like `"ak47 deagle"`. The knife is always one of them.
    pub weapons: Option<&'static str>,
    /// It is still theirs in the next life.
    pub keep: bool,
    /// A command for the chat; the classes with the same one are in one menu.
    pub menu: &'static str,
    /// `t`, `ct`, or empty for both.
    pub team: &'static str,
    /// Letters of admin flags; empty for everybody.
    pub access: &'static str,
    /// The pitch of their cries, 100 is usual. With less they groan, too. `None`: 60 for the
    /// model `"zombie"`, 100 for all others.
    pub voice: Option<f32>,
}

impl PlayerClass {
    pub const fn named(name: &'static str) -> Self {
        Self {
            name,
            health: None,
            armor: None,
            speed: None,
            gravity: None,
            model: "",
            glow: None,
            knife_damage: None,
            knife: "",
            weapons: None,
            keep: true,
            menu: "",
            team: "",
            access: "",
            voice: None,
        }
    }

    pub fn open(&self, host: &mut impl HostBridge) -> Answer<()> {
        let number = |x: Option<f32>| x.map_or(LiveValue::None, Into::into);
        let args = [
            self.name.into(),
            number(self.health),
            number(self.armor),
            number(self.speed),
            number(self.gravity),
            or_none(self.model),
            self.glow
                .map_or(LiveValue::None, |c| c.map(f32::from).into()),
            number(self.knife_damage),
            self.weapons.map_or(LiveValue::None, Into::into),
            self.keep.into(),
            or_none(self.menu),
            or_none(self.team),
            or_none(self.access),
            or_none(self.knife),
            number(self.voice),
        ];
        ask(host, "class_open", &args)
    }

    fn on<H: HostBridge, R: Into<Reply>>(
        &self,
        host: &mut H,
        call: &str,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<()> {
        let func = move |host: &mut H, args: &mut Args| func(host, args.player()).into();
        with_func(host, call, vec![self.name.into()], 1, func).map(|_| ())
    }

    /// A player becomes one of them.
    pub fn on_begin<H: HostBridge>(
        &self,
        host: &mut H,
        func: impl FnMut(&mut H, Player) + 'static,
    ) -> Answer<()> {
        self.on(host, "class_begin", func)
    }

    /// A player is not one of them any more.
    pub fn on_end<H: HostBridge>(
        &self,
        host: &mut H,
        func: impl FnMut(&mut H, Player) + 'static,
    ) -> Answer<()> {
        self.on(host, "class_end", func)
    }

    /// One of them begins a new life.
    pub fn on_spawn<H: HostBridge>(
        &self,
        host: &mut H,
        func: impl FnMut(&mut H, Player) + 'static,
    ) -> Answer<()> {
        self.on(host, "class_spawn", func)
    }

    /// `key`: `use`, `reload`, `attack2` or `duck`. When `func` gives back `false`, it does not
    /// have to wait `cooldown` seconds for the next time.
    pub fn ability<H: HostBridge, R: Into<Reply>>(
        &self,
        host: &mut H,
        name: &str,
        key: &str,
        cooldown: f32,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<()> {
        let args = vec![self.name.into(), name.into(), or_none(key), cooldown.into()];
        let func = move |host: &mut H, args: &mut Args| func(host, args.player()).into();
        with_func(host, "class_ability", args, 2, func).map(|_| ())
    }

    /// Makes the player one of them, at once.
    pub fn give(&self, host: &mut impl HostBridge, player: Player) -> Answer<()> {
        ask(host, "class_set", &[self.name.into(), player.into()])
    }

    /// Makes the player as in the game again. False when they were not one of them.
    pub fn take(&self, host: &mut impl HostBridge, player: Player) -> Answer<bool> {
        ask(host, "class_remove", &[self.name.into(), player.into()])
    }

    pub fn has(&self, host: &mut impl HostBridge, player: Player) -> Answer<bool> {
        ask(host, "class_has", &[self.name.into(), player.into()])
    }

    /// All of them, the dead ones, too.
    pub fn players(&self, host: &mut impl HostBridge) -> Answer<Vec<Player>> {
        ask(host, "class_players", &[self.name.into()])
    }

    /// Opens the menu that the class is in.
    pub fn show(&self, host: &mut impl HostBridge, player: Player) -> Answer<()> {
        ask(host, "class_show", &[self.name.into(), player.into()])
    }
}

impl Player {
    /// Jumps where they look, 600 and 300 are a good start. False in the air.
    pub fn leap(self, host: &mut impl HostBridge, speed: f32, up: f32) -> Answer<bool> {
        ask(host, "player_leap", &[self.into(), speed.into(), up.into()])
    }
}
