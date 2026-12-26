//! Compiled WASM modules. Compiling one takes long enough to hold the server up, so a plugin that is
//! started again is not compiled again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use wasmi::{Config, Engine, Module};

/// Each module by the SHA-256 of its bytes.
#[derive(Default)]
pub(crate) struct CompiledModules(Mutex<BTreeMap<String, Module>>);

impl CompiledModules {
    pub(crate) fn get(&self, sha256: &str, bytes: &[u8]) -> Result<Module, wasmi::Error> {
        let mut all = self.all();
        if let Some(module) = all.get(sha256) {
            return Ok(module.clone());
        }
        let module = compile(bytes)?;
        all.insert(sha256.to_string(), module.clone());
        Ok(module)
    }

    pub(crate) fn keep_only(&self, used: &BTreeSet<&str>) {
        self.all()
            .retain(|sha256, _| used.contains(sha256.as_str()));
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.all().keys().cloned().collect()
    }

    fn all(&self) -> MutexGuard<'_, BTreeMap<String, Module>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// An engine frees the code of its modules only when it goes away itself. So each module has one of
/// its own.
pub(crate) fn compile(bytes: &[u8]) -> Result<Module, wasmi::Error> {
    let mut config = Config::default();
    config.consume_fuel(true);
    config.set_max_recursion_depth(256);
    Module::new(&Engine::new(&config), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_is_compiled_once_while_it_is_used() {
        let modules = CompiledModules::default();
        let bytes = crate::compile_wat_to_wasm("(module (func (export \"f\")))").unwrap();
        let get = |name: &str| modules.get(name, &bytes).unwrap();
        let same = |a: &Module, b: &Module| Engine::same(a.engine(), b.engine());
        let first = get("a");
        assert!(same(&first, &get("a")));
        assert!(!same(&first, &get("b")), "another file");

        modules.keep_only(&BTreeSet::from(["a"]));
        assert_eq!(modules.names(), ["a"]);
        assert!(same(&first, &get("a")));
        modules.keep_only(&BTreeSet::new());
        assert!(!same(&first, &get("a")));
        assert!(modules.get("broken", b"no module").is_err());
        assert_eq!(modules.names(), ["a"]);
    }
}
