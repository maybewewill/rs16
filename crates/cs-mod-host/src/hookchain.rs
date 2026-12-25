//! Priority-ordered ReAPI-style pre/post hook chains across [`HookId`].

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use cs_mod_api::{HookId, HookPhase};

#[derive(Debug, Clone)]
pub struct HookSubscriber {
    pub mod_id: String,
    pub priority: i32,
    pub order: usize,
}

#[derive(Debug, Default)]
pub struct HookTable {
    entries: BTreeMap<(HookId, HookPhase), Vec<HookSubscriber>>,
    seq: usize,
}

impl HookTable {
    pub fn register(&mut self, mod_id: &str, hook: HookId, phase: HookPhase, priority: i32) {
        let list = self.entries.entry((hook, phase)).or_default();
        if let Some(existing) = list.iter_mut().find(|s| s.mod_id == mod_id) {
            existing.priority = priority;
        } else {
            self.seq += 1;
            list.push(HookSubscriber {
                mod_id: mod_id.to_string(),
                priority,
                order: self.seq,
            });
        }
        list.sort_by_key(|s| (s.priority, s.order));
    }

    pub fn unregister_mod(&mut self, mod_id: &str) {
        for list in self.entries.values_mut() {
            list.retain(|s| s.mod_id != mod_id);
        }
    }

    pub fn subscribers(&self, hook: HookId, phase: HookPhase) -> Vec<String> {
        self.entries
            .get(&(hook, phase))
            .map(|list| list.iter().map(|s| s.mod_id.clone()).collect())
            .unwrap_or_default()
    }

    pub fn has_any(&self, hook: HookId) -> bool {
        self.has_phase(hook, HookPhase::Pre) || self.has_phase(hook, HookPhase::Post)
    }

    pub fn has_phase(&self, hook: HookId, phase: HookPhase) -> bool {
        self.entries
            .get(&(hook, phase))
            .is_some_and(|list| !list.is_empty())
    }

    /// The hooks that a plugin for which `active` is true asked for.
    pub fn wanted(&self, mut active: impl FnMut(&str) -> bool) -> [u64; 2] {
        let mut wanted = [0u64; 2];
        for (&(hook, _), list) in &self.entries {
            if list.iter().any(|s| active(&s.mod_id)) {
                let bit = hook as usize;
                wanted[bit / 64] |= 1 << (bit % 64);
            }
        }
        wanted
    }
}

/// One bit for every hook: whether a running plugin asked for it. What happens for every player and
/// frame looks here first, without a lock.
#[derive(Debug, Default)]
pub struct HookMask([AtomicU64; 2]);

impl HookMask {
    pub fn set(&self, wanted: [u64; 2]) {
        for (word, bits) in self.0.iter().zip(wanted) {
            word.store(bits, Ordering::Release);
        }
    }

    #[inline]
    pub fn has(&self, hook: HookId) -> bool {
        let bit = hook as usize;
        self.0[bit / 64].load(Ordering::Acquire) & (1 << (bit % 64)) != 0
    }
}
