//! Buttons that are taken out of the commands of a client ([`EngineApi::take_buttons`]).

use cs_proto48::delta::GoldSrcUserCmd;

use crate::game::EngineApi;

/// What a client does with the buttons that were taken from it.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakenButtons {
    /// Which are taken.
    pub mask: u16,
    /// Which of them are down.
    pub held: u16,
    /// How often each was pressed since the first button was taken; wraps around.
    pub presses: [u16; 16],
}

#[derive(Default)]
pub(crate) struct Hands([TakenButtons; 32]);

impl Hands {
    pub fn mask(&self, slot: u8) -> u16 {
        self.0.get(usize::from(slot)).map_or(0, |t| t.mask)
    }

    pub fn held(&self, slot: u8) -> u16 {
        self.0.get(usize::from(slot)).map_or(0, |t| t.held)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn client_left(&mut self, slot: u8) {
        if let Some(taken) = self.0.get_mut(usize::from(slot)) {
            *taken = TakenButtons::default();
        }
    }

    /// The step of a command as the game gets it, when that is another one than `step`.
    pub fn take(&mut self, slot: u8, step: &GoldSrcUserCmd) -> Option<GoldSrcUserCmd> {
        let taken = self.0.get_mut(usize::from(slot)).filter(|t| t.mask != 0)?;
        let held = step.buttons & taken.mask;
        let pressed = held & !taken.held;
        for (n, count) in taken.presses.iter_mut().enumerate() {
            *count = count.wrapping_add(pressed >> n & 1);
        }
        taken.held = held;
        (held != 0).then(|| GoldSrcUserCmd {
            buttons: step.buttons & !taken.mask,
            ..step.clone()
        })
    }
}

impl EngineApi<'_> {
    /// Takes the buttons `mask` (`IN_*`) out of the commands of the client of `slot` before the
    /// game sees them; 0 gives all back, as do the client's leaving and the end of the map.
    ///
    /// The client does not know. It still predicts what it does with the buttons that move it, so
    /// a player whose jump, duck or walking keys are taken is pulled back all the time.
    pub fn take_buttons(&mut self, slot: u8, mask: u16) {
        // A button that is down already was not pressed for who takes it.
        let down = self
            .edicts
            .get(self.edicts.client(slot))
            .map_or(0, |e| e.vars.button as u16);
        let Some(taken) = self.outbox.hands.0.get_mut(usize::from(slot)) else {
            return;
        };
        taken.held = (taken.held | down) & mask;
        taken.mask = mask;
    }

    pub fn taken_buttons(&self, slot: u8) -> TakenButtons {
        let all = &self.outbox.hands.0;
        all.get(usize::from(slot)).copied().unwrap_or_default()
    }
}
