//! The class `Vault`: values with a name that know how old they are.

use super::made::fields;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    classes: &[Class {
        name: "Vault",
        new: Some(new),
        methods: &[
            Method("get", "vault_get", &["key", "default"], from_live),
            Method("set", "vault_set", &["key", "value", "keep"], from_live),
            Method("remove", "vault_remove", &["key"], yes_no),
            Method("keys", "vault_keys", &[], from_live),
            Method("written", "vault_written", &["key"], from_live),
            Method("touch", "vault_touch", &["key", "at"], yes_no),
            Method("prune", "vault_prune", &["before"], from_live),
        ],
        ..Class::EMPTY
    }],
    ..Topic::EMPTY
};

/// `Vault("name")`
fn new(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    _: Option<&mut HostBridge<'_>>,
) -> Result<LiveValue, PyError> {
    match fields(vm, "Vault", &[("name", None)], args, kwargs)?.pop() {
        Some(name @ LiveValue::Text(_)) => Ok(name),
        _ => Err(vm.runtime_err("TypeError", "Vault() needs the name of a vault")),
    }
}
