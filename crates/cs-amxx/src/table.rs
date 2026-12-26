//! Every native by name: what the original keeps in `AMX_NATIVE_INFO` lists.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::natives::{AmxxHostState, AmxxNativeDispatch};
use crate::runtime::AmxxPlugin;
use crate::vm::{AmxError, PawnVm};

/// A native that needs the engine or the game: host, calling plugin's VM, address of `params[0]`.
pub(crate) type NativeFn =
    for<'a, 'e> fn(&mut AmxxNativeDispatch<'a, 'e>, &mut PawnVm, i32) -> Result<i32, AmxError>;

/// A native that only needs the plugin host's own state.
pub(crate) type StateFn = fn(&mut AmxxHostState, &mut PawnVm, i32) -> Result<i32, AmxError>;

/// A native that looks at the other plugins.
pub(crate) type PeerFn =
    fn(&mut AmxxHostState, &mut [AmxxPlugin], &mut PawnVm, i32) -> Result<i32, AmxError>;

#[derive(Clone, Copy)]
pub(crate) enum Native {
    Host(NativeFn),
    State(StateFn),
    Peers(PeerFn),
}

const HOST_LISTS: &[&[(&str, NativeFn)]] = &[
    crate::natives::base::NATIVES,
    crate::camera::NATIVES,
    crate::chat::NATIVES,
    crate::client_cvars::NATIVES,
    crate::clients::NATIVES,
    crate::commands::NATIVES,
    crate::cstrike::NATIVES,
    crate::csx::HOST_NATIVES,
    crate::cvars::NATIVES,
    crate::engine::NATIVES,
    crate::entvars::NATIVES,
    crate::events::HOST_NATIVES,
    crate::globals::NATIVES,
    crate::ham::NATIVES,
    crate::hud::NATIVES,
    crate::logevents::HOST_NATIVES,
    crate::menus::HOST_NATIVES,
    crate::models::NATIVES,
    crate::natives_modules::classic::NATIVES,
    crate::pdata::NATIVES,
    crate::players::HOST_NATIVES,
    crate::plugins::HOST_NATIVES,
    crate::sorting::HOST_NATIVES,
    crate::tasks::NATIVES,
    crate::textparse::HOST_NATIVES,
];

const STATE_LISTS: &[&[(&str, StateFn)]] = &[
    crate::containers::NATIVES,
    crate::csx::NATIVES,
    crate::engine::STATE_NATIVES,
    crate::events::NATIVES,
    crate::files::NATIVES,
    crate::gameconfig::NATIVES,
    crate::ham::STATE_NATIVES,
    crate::hashes::NATIVES,
    crate::items::NATIVES,
    crate::json::NATIVES,
    crate::lifecycle::NATIVES,
    crate::logevents::NATIVES,
    crate::pdata::STATE_NATIVES,
    crate::players::NATIVES,
    crate::plugins::NATIVES,
    crate::regex::NATIVES,
    crate::shared::NATIVES,
    crate::sorting::NATIVES,
    crate::strings::NATIVES,
    crate::structs::STATE_NATIVES,
    crate::textparse::NATIVES,
];

fn table() -> &'static HashMap<&'static str, Native> {
    static TABLE: OnceLock<HashMap<&'static str, Native>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let host = HOST_LISTS.iter().copied().flatten();
        let state = STATE_LISTS.iter().copied().flatten();
        let peers = crate::plugins::PEER_NATIVES.iter();
        host.map(|&(name, f)| (name, Native::Host(f)))
            .chain(state.map(|&(name, f)| (name, Native::State(f))))
            .chain(peers.map(|&(name, f)| (name, Native::Peers(f))))
            .collect()
    })
}

pub(crate) fn find(name: &str) -> Option<Native> {
    table().get(name).copied()
}

/// True when the host has the native itself (natives of other plugins are not counted).
pub fn is_known(name: &str) -> bool {
    table().contains_key(name)
}

/// All native names, sorted.
pub fn names() -> Vec<&'static str> {
    let mut v: Vec<_> = table().keys().copied().collect();
    v.sort_unstable();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_native_is_there_once() {
        let host = HOST_LISTS.iter().copied().flatten().map(|n| n.0);
        let state = STATE_LISTS.iter().copied().flatten().map(|n| n.0);
        let peers = crate::plugins::PEER_NATIVES.iter().map(|n| n.0);
        let mut all: Vec<_> = host.chain(state).chain(peers).collect();
        all.sort_unstable();
        let twice: Vec<_> = all
            .windows(2)
            .filter(|w| w[0] == w[1])
            .map(|w| w[0])
            .collect();
        assert!(twice.is_empty(), "{twice:?}");
    }
}
