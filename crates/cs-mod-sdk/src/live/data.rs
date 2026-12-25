//! What a plugin keeps about players.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// Values with names for each player. They are saved under the id of the player; who has none (a
/// bot, everybody on a LAN server) keeps them until they leave.
///
/// ```ignore
/// const DATA: PlayerData = PlayerData::own();
/// // While the module is loaded: the fields with their defaults, which also give the types.
/// DATA.open(host, &[("points", 0.into()), ("skin", "".into())])?;
/// // Later:
/// DATA.add(host, player, "points", 10)?;
/// let points: i32 = DATA.get(host, player, "points")?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerData(Option<&'static str>);

impl PlayerData {
    /// The values of this plugin.
    pub const fn own() -> Self {
        Self(None)
    }

    /// Values that every plugin can open by this name.
    pub const fn shared(name: &'static str) -> Self {
        Self(Some(name))
    }

    fn store(self) -> LiveValue {
        self.0.map_or(LiveValue::None, LiveValue::from)
    }

    pub fn open(self, host: &mut impl HostBridge, fields: &[(&str, LiveValue)]) -> Answer<()> {
        let mut args = vec![self.store()];
        for (name, default) in fields {
            args.extend([(*name).into(), default.clone()]);
        }
        ask(host, "data_open", &args)
    }

    pub fn get<T: FromLive>(
        self,
        host: &mut impl HostBridge,
        player: Player,
        field: &str,
    ) -> Answer<T> {
        ask(
            host,
            "data_get",
            &[self.store(), player.into(), field.into()],
        )
    }

    pub fn set(
        self,
        host: &mut impl HostBridge,
        player: Player,
        field: &str,
        value: impl Into<LiveValue>,
    ) -> Answer<()> {
        let args = [self.store(), player.into(), field.into(), value.into()];
        ask(host, "data_set", &args)
    }

    /// Adds to a number and gives the new one.
    pub fn add<T: FromLive + Into<LiveValue>>(
        self,
        host: &mut impl HostBridge,
        player: Player,
        field: &str,
        amount: T,
    ) -> Answer<T> {
        let args = [self.store(), player.into(), field.into(), amount.into()];
        ask(host, "data_add", &args)
    }

    /// Whether the values are there when the player comes again.
    pub fn saved(self, host: &mut impl HostBridge, player: Player) -> Answer<bool> {
        ask(host, "data_saved", &[self.store(), player.into()])
    }
}
