//! Who hears whose voice, past the rules of the game.

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("voice_get", Permission::Entities, Live, |c| c.voice_get()),
    ("voice_set", Permission::Entities, Live, |c| c.voice_set()),
    ("voice_let_hear", Permission::Entities, Live, |c| {
        c.voice_let_hear()
    }),
];

impl Call<'_, '_> {
    /// `voice_get(player)`: 1 is muted, 2 is heard by everybody, 4 hears everybody.
    fn voice_get(&mut self) -> Answer {
        let slot = self.player(0)?;
        Ok(LiveValue::Int(self.eng.speak_flags(slot).into()))
    }

    /// `voice_set(player, flags)`
    fn voice_set(&mut self) -> Answer {
        let slot = self.player(0)?;
        let flags = self.int(1)?;
        if !(0..=7).contains(&flags) {
            return Err(self.wrong(1, "a sum of 1, 2 and 4"));
        }
        self.eng.set_speak_flags(slot, flags as i32);
        Ok(LiveValue::None)
    }

    /// `voice_let_hear(player, other, yes)`: as the rules of the game say without `yes`.
    fn voice_let_hear(&mut self) -> Answer {
        let (listener, talker) = (self.player(0)?, self.player(1)?);
        let hears = match self.arg(2) {
            LiveValue::None => None,
            _ => Some(self.int(2)? != 0),
        };
        self.eng.let_hear(listener, talker, hears);
        Ok(LiveValue::None)
    }
}
