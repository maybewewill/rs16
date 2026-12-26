//! A call of a plugin that holds the server up is named in the log. It is not cut: on a slow or
//! busy computer a good plugin takes long, too.

use super::*;

/// The log names a call that took longer: several frames were late because of it.
const SLOW_US: u64 = 100_000;
/// A plugin is named once in so many seconds.
const EVERY_SECS: f64 = 60.0;

/// Tells what a call took by itself, without the calls of other plugins that it has caused.
#[derive(Debug, Default)]
pub(super) struct CallClock {
    /// What the calls inside of the call that runs took until now.
    inside_us: u64,
    /// When each plugin was named last.
    named: BTreeMap<String, f64>,
}

impl CallClock {
    /// A call begins; what this gives goes to the end of the same call.
    pub(super) fn begin(&mut self) -> u64 {
        std::mem::take(&mut self.inside_us)
    }

    fn end(&mut self, before: u64, us: u64) -> u64 {
        let own = us.saturating_sub(self.inside_us);
        self.inside_us = before + us;
        own
    }

    fn names(&mut self, plugin: &str, own_us: u64, now: f64) -> bool {
        if own_us <= SLOW_US {
            return false;
        }
        // The clock starts anew with a map.
        let last = self.named.get(plugin);
        if last.is_some_and(|last| (0.0..EVERY_SECS).contains(&(now - last))) {
            return false;
        }
        self.named.insert(plugin.to_string(), now);
        true
    }
}

impl ServerModHostCore {
    /// A call has ended after `us`. `before` is from [`CallClock::begin`].
    pub(super) fn call_ended(
        &mut self,
        (before, us): (u64, u64),
        plugin: &str,
        instance: &dyn ModInstance,
        trigger: &InvocationTrigger,
        now: f64,
    ) {
        let own = self.clock.end(before, us);
        if let Some(watch) = &mut self.watch {
            watch.add(plugin, trigger.what(), own);
        }
        if self.clock.names(plugin, own, now) {
            let function = trigger.callback().and_then(|id| instance.function(id));
            let what = match function {
                Some(function) => format!("{} {function}", trigger.what()),
                None => trigger.label(),
            };
            let ms = own / 1000;
            warn!("[{plugin}] {what} took {ms} ms; the server stands still for so long");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_plugin_is_named_once_a_minute() {
        let mut clock = CallClock::default();
        assert!(!clock.names("shop", SLOW_US, 1.0));
        assert!(clock.names("shop", SLOW_US + 1, 1.0));
        assert!(!clock.names("shop", 900_000, 60.0));
        assert!(clock.names("other", 900_000, 60.0));
        assert!(clock.names("shop", 900_000, 61.0));
        assert!(clock.names("shop", 900_000, 2.0), "on the next map");
    }

    #[test]
    fn a_call_does_not_answer_for_the_calls_inside() {
        let mut clock = CallClock::default();
        for _ in 0..2 {
            let outer = clock.begin();
            for _ in 0..2 {
                let inner = clock.begin();
                let deepest = clock.begin();
                assert_eq!(clock.end(deepest, 5), 5);
                assert_eq!(clock.end(inner, 30), 25);
            }
            assert_eq!(clock.end(outer, 100), 40);
        }
    }
}
