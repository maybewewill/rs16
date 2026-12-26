//! The map: what its entities are made of, and its light.

use super::{Answer, ask};
use crate::bridge::HostBridge;

/// The keys and values of the entity in the hook `HookId::MapKeyValues`, before it is made. Its
/// class is in `hook_arg_str(0)`, its number in `hook_arg_i32(0)`.
pub fn keys(host: &mut impl HostBridge) -> Answer<Vec<(String, String)>> {
    let texts: Vec<String> = ask(host, "map_keys", &[])?;
    let (pairs, _) = texts.as_chunks::<2>();
    Ok(pairs
        .iter()
        .map(|[key, value]| (key.clone(), value.clone()))
        .collect())
}

/// Changes, adds or, without a value, takes away a key in that hook.
pub fn set_key(host: &mut impl HostBridge, key: &str, value: Option<&str>) -> Answer<()> {
    let value = value.map_or(cs_mod_api::LiveValue::None, Into::into);
    ask(host, "map_key_set", &[key.into(), value])
}

/// The light of the whole map from `a`, dark, to `z`, bright, one letter for a tenth of a second;
/// `None` gives the map its own back.
pub fn set_lights(host: &mut impl HostBridge, pattern: Option<&str>) -> Answer<()> {
    set_light_style(host, 0, pattern)
}

/// The same for one light style, 0 to 63: lamps of the map can have their own.
pub fn set_light_style(host: &mut impl HostBridge, style: u8, pattern: Option<&str>) -> Answer<()> {
    let pattern = pattern.map_or(cs_mod_api::LiveValue::None, Into::into);
    ask(host, "light_style", &[pattern, style.into()])
}
