//! The last seconds of the game: the whole server goes back to them, or one player sees them
//! again through other eyes.

use std::collections::BTreeMap;

use cs_mod_api::Permission::Entities;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("past_keep", Entities, Load, |c| c.past_keep()),
    ("past_kept", Entities, Live, |c| c.past_kept()),
    ("past_back", Entities, Live, |c| c.past_back()),
    ("past_left", Entities, Live, |c| c.past_left()),
    ("past_stop", Entities, Live, |c| c.past_stop()),
    ("past_watch", Entities, Live, |c| c.past_watch()),
    ("past_watching", Entities, Live, |c| c.past_watching()),
    ("past_unwatch", Entities, Live, |c| c.past_unwatch()),
];

#[derive(Default)]
pub(in crate::server_host) struct Past {
    /// How many seconds each plugin wants to be kept.
    seconds: BTreeMap<String, f64>,
    /// What the engine was told last.
    told: f64,
    /// The way back was ended: the game goes on in a moment.
    stopped: bool,
    /// A plugin went: what it made of the game must not come back without it.
    close: bool,
}

impl Past {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.seconds.remove(mod_id);
        self.close = true;
    }
}

/// Lets the engine keep as much as the plugin that wants the most.
pub(super) fn tick(core_arc: &Arc<Mutex<ServerModHostCore>>, eng: &mut EngineApi<'_>) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let past = &mut core.classes.past;
    if std::mem::take(&mut past.close) {
        eng.close_past();
    }
    let wanted = past.seconds.values().copied().fold(0.0, f64::max);
    if wanted != past.told {
        past.told = wanted;
        eng.keep_past(wanted);
    }
}

fn seconds(left: Option<f64>) -> LiveValue {
    left.map_or(LiveValue::None, |x| LiveValue::Float(x as f32))
}

impl Call<'_, '_> {
    /// `seconds`: 0 for none any more.
    fn past_keep(&mut self) -> Answer {
        let most = cs_engine::MAX_PAST_SECONDS;
        let seconds = f64::from(self.float(0)?);
        if !(0.0..=most).contains(&seconds) {
            return Err(self.wrong(0, &format!("a time in seconds, from 0 to {most}")));
        }
        self.classes(|classes| {
            let all = &mut classes.past.seconds;
            match seconds > 0.0 {
                true => all.insert(self.mod_id.to_string(), seconds),
                false => all.remove(self.mod_id),
            }
        });
        Ok(LiveValue::None)
    }

    fn past_kept(&mut self) -> Answer {
        Ok(LiveValue::Float(self.eng.past_kept() as f32))
    }

    /// `seconds, speed`. Answers how many seconds it goes back, or nothing when it cannot.
    fn past_back(&mut self) -> Answer {
        let ago = self.positive(0, None)?;
        let speed = self.positive(1, Some(1.0))?;
        // No further than there is something to go back to.
        let ago = ago.min(self.eng.past_kept());
        let goes = self.eng.go_back(ago, speed);
        if goes.is_some() {
            self.classes(|c| c.past.stopped = false);
        }
        Ok(seconds(goes))
    }

    /// The seconds that are left; none once somebody has ended it.
    fn way_back(&self) -> Option<f64> {
        let left = self.eng.going_back();
        left.filter(|_| !self.classes(|c| c.past.stopped))
    }

    fn past_left(&mut self) -> Answer {
        Ok(seconds(self.way_back()))
    }

    fn past_stop(&mut self) -> Answer {
        let goes = self.way_back().is_some();
        self.eng.stop_going_back();
        self.classes(|c| c.past.stopped |= goes);
        Ok(goes.into())
    }

    /// `player, through, seconds, ago, speed`. Without `ago` it ends with the present.
    fn past_watch(&mut self) -> Answer {
        let (slot, through) = (self.player(0)?, self.player(1)?);
        let length = self.positive(2, None)?;
        let ago = self.positive(3, Some(length))?;
        let speed = self.positive(4, Some(1.0))?;
        Ok(self
            .eng
            .watch_past(slot, through, ago, length, speed)
            .into())
    }

    fn past_watching(&mut self) -> Answer {
        let slot = self.player(0)?;
        Ok(seconds(self.eng.watching_past(slot)))
    }

    fn past_unwatch(&mut self) -> Answer {
        let slot = self.player(0)?;
        let watched = self.eng.watching_past(slot).is_some();
        self.eng.stop_watching(slot);
        Ok(watched.into())
    }

    /// A number above 0, or `other` when it is left out.
    fn positive(&self, at: usize, other: Option<f64>) -> Result<f64, LiveError> {
        match (self.arg(at), other) {
            (LiveValue::None, Some(other)) => Ok(other),
            _ => match self.float(at)? {
                x if x > 0.0 => Ok(x.into()),
                _ => Err(self.wrong(at, "a number above 0")),
            },
        }
    }
}
