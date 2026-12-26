//! The class `Vault`: values with a name that know how old they are. AMXX plugins have the same
//! vaults (`nvault`).

use cs_amxx::clock::unix_now;
use cs_mod_api::services::{MAX_PLUGIN_VAULT_BYTES, MAX_VAULTS_BYTES, NVaultStore};

use super::*;

/// The longest name of a vault, key and value.
const MAX_NAME: usize = 128;
const MAX_KEY: usize = 128;
const MAX_VALUE: usize = 4000;

pub(super) const FUNCTIONS: &[Function] = &[
    ("vault_get", Permission::Storage, Live, |c| {
        c.vault(|c, vaults, vault| {
            let value = vaults.get(vault, &c.vault_key()?);
            Ok(value.map_or_else(|| c.arg(2).clone(), LiveValue::from))
        })
    }),
    // When it was written, 0 for what is kept for ever.
    ("vault_written", Permission::Storage, Live, |c| {
        c.vault(|c, vaults, vault| {
            let found = vaults.lookup(vault, &c.vault_key()?);
            Ok(found.map_or(LiveValue::None, |(_, at)| LiveValue::Int(at)))
        })
    }),
    ("vault_set", Permission::Storage, Live, |c| {
        c.vault(|c, vaults, vault| {
            let key = c.vault_key()?;
            let value = match c.arg(2) {
                LiveValue::Text(value) if value.len() <= MAX_VALUE && !value.contains('\0') => {
                    value.clone()
                }
                _ => return Err(c.wrong(2, &format!("a text of at most {MAX_VALUE} bytes"))),
            };
            let at = match c.arg(3) {
                LiveValue::None | LiveValue::Int(0) => unix_now().max(1),
                _ => 0,
            };
            if !vaults.put(c.mod_id, vault, key, value, at) {
                return Err(LiveError::value(format!(
                    "vault_set: the vaults are full: a plugin keeps {MAX_PLUGIN_VAULT_BYTES} bytes \
                     in them, all together {MAX_VAULTS_BYTES} bytes"
                )));
            }
            Ok(LiveValue::None)
        })
    }),
    ("vault_remove", Permission::Storage, Live, |c| {
        c.vault(|c, vaults, vault| Ok(vaults.remove(vault, &c.vault_key()?).into()))
    }),
    ("vault_touch", Permission::Storage, Live, |c| {
        c.vault(|c, vaults, vault| {
            let (key, at) = (c.vault_key()?, c.moment(2)?);
            let value = vaults.get(vault, &key).map(str::to_string);
            let there =
                value.is_some_and(|value| vaults.put(c.mod_id, vault, key, value, at.max(1)));
            Ok(there.into())
        })
    }),
    ("vault_prune", Permission::Storage, Live, |c| {
        c.vault(|c, vaults, vault| {
            // An end of 0 would mean no end.
            let before = c.int(1)?;
            let gone = if before > 1 {
                vaults.prune(vault, 0, before - 1)
            } else {
                0
            };
            Ok(LiveValue::Int(gone as i64))
        })
    }),
    ("vault_keys", Permission::Storage, Live, |c| {
        c.vault(|_, vaults, vault| {
            let keys = vaults.vault_entries(vault).into_iter().flatten();
            let keys = keys.map(|(key, _)| LiveValue::Text(key.clone()));
            let keys: Vec<_> = keys.take(MAX_KEYS + 1).collect();
            if keys.len() > MAX_KEYS {
                return Err(LiveError::value(format!(
                    "vault_keys: the vault has more than {MAX_KEYS} keys"
                )));
            }
            Ok(LiveValue::List(keys))
        })
    }),
];

/// What a list of values may have.
const MAX_KEYS: usize = 4096;

impl Call<'_, '_> {
    /// The vault that the first argument names; it is there from the first use on.
    fn vault(&self, act: impl FnOnce(&Self, &mut NVaultStore, i32) -> Answer) -> Answer {
        let name = self.text(0)?;
        // The name is that of a file in the original.
        if name.trim().is_empty()
            || name.len() > MAX_NAME
            || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        {
            return Err(self.wrong(0, "the name of a vault"));
        }
        let services = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.services.clone()
        };
        let vaults = &mut services.lock().nvault;
        let vault = vaults.open(&name);
        act(self, vaults, vault)
    }

    fn vault_key(&self) -> Result<String, LiveError> {
        let key = self.text(1)?;
        if key.is_empty() || key.len() > MAX_KEY {
            return Err(self.wrong(1, &format!("a key of 1 to {MAX_KEY} bytes")));
        }
        Ok(key)
    }
}
