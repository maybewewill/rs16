//! Models for players and weapons, chosen in a menu.

use cs_mod_api::LiveValue;

use super::shop::Currency;
use super::{Answer, ask, or_none};
use crate::bridge::HostBridge;
use crate::player::Player;

/// The skins behind one command for the chat. The server keeps what each player chooses.
///
/// ```ignore
/// const SKINS: Skins = Skins("/skins");
/// // While the module is loaded:
/// SKINS.open(host, "Skins")?;
/// SKINS.add(host, Skin { name: "Arctic", model: "arctic", team: "t", ..Skin::default() })?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skins(pub &'static str);

/// One skin: a player model, or models for a weapon. What is empty is as usual.
#[derive(Debug, Clone, Copy, Default)]
pub struct Skin<'a> {
    pub name: &'a str,
    /// The folder in `models/player`.
    pub model: &'a str,
    /// `ak47`
    pub weapon: &'a str,
    /// The weapon as the player sees it, as the others see it, and on the ground.
    pub view: &'a str,
    pub hand: &'a str,
    pub world: &'a str,
    /// `t`, `ct`, or empty for both.
    pub team: &'a str,
    /// Letters of admin flags; empty for everybody.
    pub access: &'a str,
    /// Players buy it once in the menu and keep it; 0 is for everybody.
    pub price: u32,
    /// Only [`Skins::give`] hands it out.
    pub prize: bool,
}

impl Skins {
    pub fn open(self, host: &mut impl HostBridge, title: &str) -> Answer<()> {
        ask(host, "skins_open", &[self.0.into(), title.into()])
    }

    /// Prices are paid with a number in [`PlayerData`](super::PlayerData), not with the money of
    /// the game.
    pub fn open_with(
        self,
        host: &mut impl HostBridge,
        title: &str,
        currency: Currency<'_>,
    ) -> Answer<()> {
        let args = [self.0.into(), title.into(), currency.into()];
        ask(host, "skins_open", &args)
    }

    pub fn add(self, host: &mut impl HostBridge, skin: Skin<'_>) -> Answer<()> {
        let args = [
            self.0.into(),
            skin.name.into(),
            or_none(skin.model),
            or_none(skin.weapon),
            or_none(skin.view),
            or_none(skin.hand),
            or_none(skin.world),
            or_none(skin.team),
            or_none(skin.access),
            skin.price.into(),
            skin.prize.into(),
        ];
        ask(host, "skins_add", &args)
    }

    /// Opens the menu.
    pub fn show(self, host: &mut impl HostBridge, player: Player) -> Answer<()> {
        ask(host, "skins_show", &[self.0.into(), player.into()])
    }

    /// Chooses for the player: `name` empty is the usual look, `weapon` empty the player model.
    pub fn choose(
        self,
        host: &mut impl HostBridge,
        player: Player,
        name: &str,
        weapon: &str,
    ) -> Answer<()> {
        let args: [LiveValue; 4] = [self.0.into(), player.into(), or_none(name), or_none(weapon)];
        ask(host, "skins_choose", &args)
    }

    /// The name of what the player chose.
    pub fn chosen(
        self,
        host: &mut impl HostBridge,
        player: Player,
        weapon: &str,
    ) -> Answer<Option<String>> {
        let args = [self.0.into(), player.into(), or_none(weapon)];
        ask(host, "skins_chosen", &args)
    }

    /// The skin is theirs from now on; whether it was not before.
    pub fn give(
        self,
        host: &mut impl HostBridge,
        player: Player,
        name: &str,
        weapon: &str,
    ) -> Answer<bool> {
        let args = [self.0.into(), player.into(), name.into(), or_none(weapon)];
        ask(host, "skins_give", &args)
    }

    /// The skin is not theirs any more; whether it was. Works also for the name of a skin that the
    /// module does not have any more.
    pub fn take(
        self,
        host: &mut impl HostBridge,
        player: Player,
        name: &str,
        weapon: &str,
    ) -> Answer<bool> {
        let args = [self.0.into(), player.into(), name.into(), or_none(weapon)];
        ask(host, "skins_take", &args)
    }

    /// Always true for a skin without a price.
    pub fn owns(
        self,
        host: &mut impl HostBridge,
        player: Player,
        name: &str,
        weapon: &str,
    ) -> Answer<bool> {
        let args = [self.0.into(), player.into(), name.into(), or_none(weapon)];
        ask(host, "skins_owns", &args)
    }
}
