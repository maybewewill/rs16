//! Calls of a plugin that are answered at once, in the middle of its callback: make an entity and
//! get its handle, read a field, trace a line. Everything else a plugin asks for waits until the
//! callback is over.
//!
//! A module cannot hold a table of functions of the game, so there is one entry for all of them:
//! a name and a list of [`LiveValue`]s in, one value out.

pub use cs_amxx::TOO_LOW;
pub use cs_mod_api::LiveValue;
use cs_mod_api::Permission;

use crate::natives::EngineOp;
use crate::view::Refresh;

/// Why a live call was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveError {
    Permission(Permission),
    /// Wrong arguments, an entity that is gone.
    Value(String),
    /// Not here: while the plugin is loaded, for example.
    Now(String),
}

impl LiveError {
    pub fn value(text: impl Into<String>) -> Self {
        Self::Value(text.into())
    }

    /// Where no live call is possible.
    pub fn nowhere(name: &str) -> Self {
        Self::Now(format!(
            "`{name}` works while the server runs, in hooks, timers, menus and commands: not while \
             the plugin is loaded, and not in a function that another plugin calls"
        ))
    }
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Permission(p) => write!(f, "missing required permission '{}'", p.as_str()),
            Self::Value(text) | Self::Now(text) => f.write_str(text),
        }
    }
}

/// The permission for a function that a plugin may call while it is loaded. It is done when the map
/// starts, and has no answer then.
pub fn at_load(name: &str) -> Option<Permission> {
    crate::server_host::at_load(name)
}

pub use crate::server_host::Trial;

/// Whether [`LiveHost`] knows a field of entities by this name.
pub fn is_entity_field(name: &str) -> bool {
    cs_amxx::entities::field(name).is_some()
}

/// The server, for the plugin whose callback is running.
pub trait LiveHost {
    /// Does `ops`, which the plugin asked for before, then calls `name`. The parts of the game
    /// that changed come with the answer.
    fn call(
        &self,
        ops: Vec<EngineOp>,
        name: &str,
        args: &[LiveValue],
    ) -> (Result<LiveValue, LiveError>, Refresh);
}
