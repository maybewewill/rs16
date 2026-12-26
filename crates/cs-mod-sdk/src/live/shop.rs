//! A menu of things with prices.

use cs_mod_api::LiveValue;

use super::call::{Args, Reply, with_func};
use super::{Answer, ask, or_none};
use crate::bridge::HostBridge;
use crate::player::Player;

/// A shop by the command that opens it in the chat.
///
/// ```ignore
/// const SHOP: Shop = Shop("/shop");
/// // While the module is loaded:
/// SHOP.open(host, "Shop", None, false)?;
/// SHOP.item(host, Item::new("100 health", 1000), |host, player| {
///     player.set_health(host, 100);
/// })?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shop(pub &'static str);

/// Something to buy. `..Item::new(name, price)` leaves the rest out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item<'a> {
    pub name: &'a str,
    pub price: u32,
    /// How often one player can buy it in a round and on a map; 0 is without a limit.
    pub per_round: u32,
    pub per_map: u32,
    /// `"t"` or `"ct"`.
    pub team: &'a str,
    /// Letters of admin flags.
    pub access: &'a str,
    /// The name of a [`PlayerClass`](super::PlayerClass) of this module.
    pub class: &'a str,
}

impl<'a> Item<'a> {
    pub const fn new(name: &'a str, price: u32) -> Self {
        Self {
            name,
            price,
            per_round: 0,
            per_map: 0,
            team: "",
            access: "",
            class: "",
        }
    }
}

/// What players pay with: a whole number in [`PlayerData`](super::PlayerData), which has to be open
/// already. `data` is its name, empty for the module's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Currency<'a> {
    pub data: &'a str,
    pub field: &'a str,
}

impl From<Currency<'_>> for LiveValue {
    fn from(c: Currency<'_>) -> Self {
        vec![or_none(c.data), c.field.into()].into()
    }
}

impl Shop {
    /// Without a currency players pay with the money of the game. `dead`: the dead may buy, too.
    pub fn open(
        self,
        host: &mut impl HostBridge,
        title: &str,
        currency: Option<Currency<'_>>,
        dead: bool,
    ) -> Answer<()> {
        let currency = currency.map_or(LiveValue::None, LiveValue::from);
        let args = [title.into(), self.0.into(), currency, dead.into()];
        ask(host, "shop_open", &args)
    }

    /// `func` hands it out. `false` or a text for the player gives the price back.
    pub fn item<H: HostBridge, R: Into<Reply>>(
        self,
        host: &mut H,
        item: Item<'_>,
        mut func: impl FnMut(&mut H, Player) -> R + 'static,
    ) -> Answer<()> {
        let args = vec![
            self.0.into(),
            item.name.into(),
            item.price.into(),
            item.per_round.into(),
            item.per_map.into(),
            or_none(item.team),
            or_none(item.access),
            or_none(item.class),
        ];
        let func = move |host: &mut H, args: &mut Args| func(host, args.player()).into();
        with_func(host, "shop_item", args, 3, func).map(|_| ())
    }

    pub fn show(self, host: &mut impl HostBridge, player: Player) -> Answer<()> {
        ask(host, "shop_show", &[self.0.into(), player.into()])
    }

    /// As if the player had chosen it in the menu, with the next frame.
    pub fn buy(self, host: &mut impl HostBridge, player: Player, item: &str) -> Answer<()> {
        let args = [self.0.into(), player.into(), item.into()];
        ask(host, "shop_buy", &args)
    }
}
