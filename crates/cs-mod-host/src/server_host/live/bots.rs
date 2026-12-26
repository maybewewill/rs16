//! Orders for bots.

use cs_game::bot_orders::{self, BotOrder};
use cs_mod_api::Permission::Entities;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("bot_go", Entities, Live, |c| c.bot_go()),
    ("bot_hold", Entities, Live, |c| c.bot_hold()),
    ("bot_attack", Entities, Live, |c| c.bot_attack()),
    ("bot_follow", Entities, Live, |c| c.bot_follow()),
    ("bot_free", Entities, Live, |c| c.bot_free()),
    ("bot_buy", Entities, Live, |c| c.bot_buy()),
    ("bot_task", Entities, Live, |c| c.bot_task()),
];

/// The names in the errors are those of the plugin's functions.
fn refuse(function: &str, why: &str) -> LiveError {
    LiveError::value(format!("`{function}`: {why}"))
}

impl Call<'_, '_> {
    /// The slot of the player in argument `at`.
    fn slot_for(&self, function: &str, at: usize) -> Result<u8, LiveError> {
        let index = self.entity(at)?.index;
        let slot = u8::try_from(index).ok().and_then(|n| n.checked_sub(1));
        slot.filter(|slot| *slot < self.eng.max_clients())
            .ok_or_else(|| refuse(function, &format!("the entity {index} is not a player")))
    }

    fn place_for(&self, function: &str, at: usize) -> Result<Vec3, LiveError> {
        let to = self.vec3(at)?;
        if to.abs().max_element() < 4096.0 {
            return Ok(to);
        }
        Err(refuse(function, "this place is outside of the map"))
    }

    fn order(&mut self, function: &str, order: BotOrder) -> Answer {
        let slot = self.slot_for(function, 0)?;
        let taken = match self.game.as_deref_mut() {
            Some(game) => bot_orders::give(game, self.eng, slot, order),
            None => Ok(false),
        };
        taken
            .map(LiveValue::from)
            .map_err(|why| refuse(function, why))
    }

    fn bot_go(&mut self) -> Answer {
        let to = self.place_for("bot_go", 1)?;
        self.order("bot_go", BotOrder::Go(to))
    }

    fn bot_hold(&mut self) -> Answer {
        let at = match self.arg(1) {
            LiveValue::None => None,
            _ => Some(self.place_for("bot_hold", 1)?),
        };
        self.order("bot_hold", BotOrder::Hold(at))
    }

    fn bot_attack(&mut self) -> Answer {
        let target = self.slot_for("bot_attack", 1)?;
        self.order("bot_attack", BotOrder::Attack(target))
    }

    fn bot_follow(&mut self) -> Answer {
        let leader = self.slot_for("bot_follow", 1)?;
        self.order("bot_follow", BotOrder::Follow(leader))
    }

    fn bot_free(&mut self) -> Answer {
        let slot = self.slot_for("bot_free", 0)?;
        let had = match self.game.as_deref_mut() {
            Some(game) => bot_orders::free(game, slot),
            None => Ok(false),
        };
        had.map(LiveValue::from)
            .map_err(|why| refuse("bot_free", why))
    }

    fn bot_buy(&mut self) -> Answer {
        let (slot, item) = (self.slot_for("bot_buy", 0)?, self.text(1)?);
        let paid = match self.game.as_deref_mut() {
            Some(game) => bot_orders::buy(game, self.eng, slot, &item),
            None => Ok(false),
        };
        self.touched.all = true;
        paid.map(LiveValue::from)
            .map_err(|why| refuse("bot_buy", why))
    }

    fn bot_task(&mut self) -> Answer {
        let slot = self.slot_for("bot_task", 0)?;
        let task = self.game.as_deref().and_then(|g| bot_orders::task(g, slot));
        Ok(task.map_or(LiveValue::None, |word| LiveValue::Text(word.into())))
    }
}
