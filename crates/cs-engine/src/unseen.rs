//! Clients that are told less than the others ([`EngineApi::set_sees`]) or more
//! ([`EngineApi::set_hears_all`]).

use std::collections::HashMap;

use crate::edict::EdictId;
use crate::game::EngineApi;

#[derive(Default)]
pub(crate) struct Unseen {
    /// For each entity that is kept from somebody the slots of those clients (bit `n` for slot
    /// `n`). The serial number is part of the key, so another entity in the same place is seen.
    kept: HashMap<EdictId, u32>,
    /// The slots that hear and see effects wherever they are.
    everywhere: u32,
}

impl Unseen {
    /// The slots that are not told of `id`.
    #[inline]
    pub fn by(&self, id: EdictId) -> u32 {
        if self.kept.is_empty() {
            return 0;
        }
        self.kept.get(&id).copied().unwrap_or(0)
    }

    pub fn hears_all(&self, slot: usize) -> bool {
        self.everywhere & (1 << slot) != 0
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The HLTV proxy of `slot` hears and sees the effects of the whole map.
    pub fn proxy_joined(&mut self, slot: u8) {
        self.everywhere |= 1 << slot;
    }

    /// Whoever takes `slot` next sees everything and is seen.
    pub fn client_left(&mut self, slot: u8) {
        self.everywhere &= !(1 << slot);
        self.kept.retain(|id, slots| {
            *slots &= !(1 << slot);
            *slots != 0 && id.index != u16::from(slot) + 1
        });
    }
}

impl EngineApi<'_> {
    /// Whether the client of `slot` is told of entity `id`; see [`set_sees`](Self::set_sees).
    pub fn sees(&self, slot: u8, id: EdictId) -> bool {
        slot >= 32 || self.outbox.unseen.by(id) & (1 << slot) == 0
    }

    /// Keeps entity `id` from the client of `slot`, or shows it again: the client is not sent the
    /// entity and what is attached to it, its sounds and its events (the shots of a player), and
    /// does not see the past through its eyes. It ends with the entity, with the client and with
    /// the map. `false`: the client is not there, the entity is not there, or it is the client's
    /// own.
    pub fn set_sees(&mut self, slot: u8, id: EdictId, sees: bool) -> bool {
        if !self.is_client_active(slot)
            || self.edicts.client(slot) == id
            || self.edicts.get(id).is_none()
        {
            return false;
        }
        let kept = &mut self.outbox.unseen.kept;
        if sees {
            if let Some(slots) = kept.get_mut(&id) {
                *slots &= !(1 << slot);
                if *slots == 0 {
                    kept.remove(&id);
                }
            }
            return true;
        }
        if !kept.contains_key(&id) {
            // Those that are gone meanwhile.
            kept.retain(|id, _| self.edicts.get(*id).is_some());
        }
        *kept.entry(id).or_default() |= 1 << slot;
        if self.outbox.past.is_watching_through(slot, id.index) {
            self.stop_watching(slot);
        }
        true
    }

    /// Whether the client of `slot` is sent the sounds, shots and effects of the whole map, and not
    /// only what reaches the place it is at. It is for one that looks at the map from outside,
    /// where nothing would reach it. It ends with the client and with the map.
    pub fn set_hears_all(&mut self, slot: u8, all: bool) {
        if slot < 32 {
            let everywhere = &mut self.outbox.unseen.everywhere;
            *everywhere = *everywhere & !(1 << slot) | u32::from(all) << slot;
        }
    }
}
