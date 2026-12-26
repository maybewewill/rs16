//! Values with a name that know how old they are.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::bridge::HostBridge;

/// A vault, by its name. It is there from the first use on, for all plugins, those of AMXX too
/// (`nvault`), and outlives the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vault<'a>(pub &'a str);

impl Vault<'_> {
    fn args<const N: usize>(self, more: [LiveValue; N]) -> Vec<LiveValue> {
        std::iter::once(self.0.into()).chain(more).collect()
    }

    pub fn get(self, host: &mut impl HostBridge, key: &str) -> Answer<Option<String>> {
        ask(host, "vault_get", &self.args([key.into()]))
    }

    /// Writes a value with the time of now.
    pub fn set(self, host: &mut impl HostBridge, key: &str, value: &str) -> Answer<()> {
        ask(host, "vault_set", &self.args([key.into(), value.into()]))
    }

    /// Writes a value that has no time: `prune` leaves it.
    pub fn keep(self, host: &mut impl HostBridge, key: &str, value: &str) -> Answer<()> {
        let args = [key.into(), value.into(), true.into()];
        ask(host, "vault_set", &self.args(args))
    }

    /// False if it was not there.
    pub fn remove(self, host: &mut impl HostBridge, key: &str) -> Answer<bool> {
        ask(host, "vault_remove", &self.args([key.into()]))
    }

    /// The names of the values in their order, at most 4096.
    pub fn keys(self, host: &mut impl HostBridge) -> Answer<Vec<String>> {
        ask(host, "vault_keys", &self.args([]))
    }

    /// When the value was written, in seconds since 1970, and 0 if it has no time.
    pub fn written(self, host: &mut impl HostBridge, key: &str) -> Answer<Option<i64>> {
        ask(host, "vault_written", &self.args([key.into()]))
    }

    /// Gives a value the time of now. False if it is not there.
    pub fn touch(self, host: &mut impl HostBridge, key: &str) -> Answer<bool> {
        ask(host, "vault_touch", &self.args([key.into()]))
    }

    /// Removes the values written before a time, in seconds since 1970. How many there were.
    pub fn prune(self, host: &mut impl HostBridge, before: i64) -> Answer<i32> {
        ask(host, "vault_prune", &self.args([before.into()]))
    }
}
