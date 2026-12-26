//! What a plugin takes away from a player: buttons, which it gets itself, the sight of entities, and
//! the body.

use std::collections::{BTreeMap, HashSet};

use cs_mod_api::Permission::Entities;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("take_buttons", Entities, Live, |c| c.take_buttons()),
    ("taken_buttons", Entities, Live, |c| c.taken_buttons()),
    ("sees", Entities, Live, |c| {
        let (slot, id) = (c.player(0)?, c.entity(1)?);
        Ok(c.eng.sees(slot, id).into())
    }),
    ("set_sees", Entities, Live, |c| c.set_sees()),
    ("observe", Entities, Live, |c| c.observe()),
];

/// The buttons that one plugin takes from one player.
struct Taken {
    mask: u16,
    /// How often each was pressed when the plugin asked last.
    presses: [u16; 16],
}

/// An entity, and the slot of a player who is not told of it.
type Hidden = (EdictId, u8);

#[derive(Default)]
pub(in crate::server_host) struct Control {
    taken: BTreeMap<(String, u8), Taken>,
    hidden: BTreeMap<String, HashSet<Hidden>>,
    /// Of plugins that went: the slots whose buttons, and what players see again.
    give_back: u32,
    show: Vec<Hidden>,
}

impl Control {
    /// What all plugins together take from `slot`.
    fn mask(&self, slot: u8) -> u16 {
        let of_slot = self.taken.iter().filter(|((_, s), _)| *s == slot);
        of_slot.fold(0, |mask, (_, taken)| mask | taken.mask)
    }

    fn is_hidden(&self, what: &Hidden) -> bool {
        self.hidden.values().any(|all| all.contains(what))
    }

    pub fn forget_mod(&mut self, mod_id: &str) {
        let slots = self.taken.keys().filter(|(owner, _)| owner == mod_id);
        self.give_back |= slots.fold(0, |all, (_, slot)| all | 1 << slot);
        self.taken.retain(|(owner, _), _| owner != mod_id);
        self.show
            .extend(self.hidden.remove(mod_id).into_iter().flatten());
    }

    /// The engine forgets by itself what it kept from that client, and that it was hidden.
    pub fn client_left(&mut self, slot: u8) {
        self.taken.retain(|(_, s), _| *s != slot);
        for all in self.hidden.values_mut() {
            all.retain(|(id, s)| *s != slot && id.index != u16::from(slot) + 1);
        }
    }

    pub fn map_end(&mut self) {
        *self = Self::default();
    }
}

/// Gives back what only plugins that went had taken.
pub(super) fn tick(core_arc: &Arc<Mutex<ServerModHostCore>>, eng: &mut EngineApi<'_>) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let control = &mut core.classes.control;
    let slots = std::mem::take(&mut control.give_back);
    for slot in (0..32).filter(|slot| slots & (1 << slot) != 0) {
        eng.take_buttons(slot, control.mask(slot));
    }
    for what in std::mem::take(&mut control.show) {
        if !control.is_hidden(&what) {
            eng.set_sees(what.1, what.0, true);
        }
    }
}

impl Call<'_, '_> {
    /// `player, buttons`: 0 gives them all back.
    fn take_buttons(&mut self) -> Answer {
        let slot = self.player(0)?;
        let wanted = "buttons, such as `Button.ATTACK | Button.USE`";
        let mask = u16::try_from(self.int(1)?).map_err(|_| self.wrong(1, wanted))?;
        let key = (self.mod_id.to_string(), slot);
        let presses = self.eng.taken_buttons(slot).presses;
        let all = self.classes(|classes| {
            let control = &mut classes.control;
            if mask == 0 {
                control.taken.remove(&key);
            } else {
                let new = Taken { mask, presses };
                let taken = control.taken.entry(key).or_insert(new);
                for (n, seen) in taken.presses.iter_mut().enumerate() {
                    if taken.mask & (1 << n) == 0 {
                        *seen = presses[n];
                    }
                }
                taken.mask = mask;
            }
            control.mask(slot)
        });
        self.eng.take_buttons(slot, all);
        Ok(LiveValue::None)
    }

    /// `player`: the buttons that are down, and those pressed since the plugin asked last.
    fn taken_buttons(&mut self) -> Answer {
        let slot = self.player(0)?;
        let now = self.eng.taken_buttons(slot);
        let key = (self.mod_id.to_string(), slot);
        let (held, pressed) = self.classes(|classes| {
            let Some(taken) = classes.control.taken.get_mut(&key) else {
                return (0, 0);
            };
            let before = std::mem::replace(&mut taken.presses, now.presses);
            let new = (0..16).filter(|n| before[*n] != now.presses[*n]);
            let pressed = new.fold(0, |all, n| all | 1_u16 << n);
            (now.held & taken.mask, pressed & taken.mask)
        });
        let both = [held, pressed].map(|b| LiveValue::Int(b.into()));
        Ok(LiveValue::List(both.into()))
    }

    /// `player, entity, sees`: whether the player is told of the entity.
    fn set_sees(&mut self) -> Answer {
        let (slot, id) = (self.player(0)?, self.entity(1)?);
        let sees = match self.arg(2) {
            LiveValue::None => true,
            _ => self.int(2)? != 0,
        };
        if self.eng.client_edict(slot) == id {
            return Err(self.wrong(1, "another entity than the player"));
        }
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let control = &mut core.classes.control;
        let all = control.hidden.entry(self.mod_id.to_string()).or_default();
        if sees {
            all.remove(&(id, slot));
        } else {
            // Now and then, for a plugin that makes and hides entities all the time.
            if all.len() % 256 == 255 {
                all.retain(|(id, _)| self.eng.ent(*id).is_some());
            }
            all.insert((id, slot));
        }
        let hidden = control.is_hidden(&(id, slot));
        Ok(self.eng.set_sees(slot, id, !hidden).into())
    }

    /// `player, origin, angles, keys`: without angles they stay as they are.
    fn observe(&mut self) -> Answer {
        let (slot, at) = (self.player(0)?, self.vec3(1)?);
        let angles = match self.arg(2) {
            LiveValue::None => {
                let v = self.eng.ent(self.eng.client_edict(slot));
                v.map_or(Vec3::ZERO, |v| v.v_angle)
            }
            _ => self.vec3(2)?,
        };
        let keys = !matches!(self.arg(3), LiveValue::None) && self.int(3)? != 0;
        self.touched.all = true;
        Ok(match self.game.as_deref_mut() {
            Some(g) => cs_game::observer::fly_about(g, self.eng, slot, at, angles, keys),
            None => false,
        }
        .into())
    }
}
