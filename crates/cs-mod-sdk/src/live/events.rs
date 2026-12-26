//! Which of the many events a hook is for, and the log of the server.

use cs_mod_api::{HookId, LiveValue};

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;

/// The hook of this module is only for entities of this class, and of others named the same way.
/// For `Think`, `Touch` (either of the two), `EntityUse`, `SetModel`, `SpawnEntity` and
/// `MapKeyValues`, while the module is loaded. Without it the server calls the module for each
/// entity.
pub fn only_class(host: &mut impl HostBridge, hook: HookId, class: &str) -> Answer<()> {
    ask(host, "class_only", &[hook.as_name().into(), class.into()])
}

/// The parts of the line in the hook `HookId::LogEvent`, which is whole in `hook_arg_str(0)`:
/// `Team "CT" scored "3" with "5" players` has seven.
pub fn log_parts(host: &impl HostBridge) -> Vec<String> {
    let value = LiveValue::decode_all(&host.hook_arg_bytes()).and_then(|mut all| all.pop());
    value.and_then(Vec::from_live).unwrap_or_default()
}
