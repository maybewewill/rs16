//! The weapon bar of the retail client (`CHudAmmo`, client.dll 0x10045740 to 0x10046010).

use crate::hud::{HIDEHUD_ALL, HIDEHUD_WEAPONS, HudState, WeaponInfo};

/// Bit 31 of the weapon bits: the suit. The keys do nothing without it.
const SUIT: u32 = 1 << 31;
const SLOTS: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponMenuSound {
    HudOn,
    MoveSelect,
    Select,
    HudOff,
}

impl WeaponMenuSound {
    pub fn vfs_path(self) -> &'static str {
        match self {
            Self::HudOn => "common/wpn_hudon.wav",
            Self::MoveSelect => "common/wpn_moveselect.wav",
            Self::Select => "common/wpn_select.wav",
            Self::HudOff => "common/wpn_hudoff.wav",
        }
    }
}

/// `gpActiveSel`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Selection {
    #[default]
    Closed,
    /// The value 1 in retail: the bar is shown, nothing is selected.
    Nothing,
    Weapon(u8),
}

/// What a key or [`WeaponMenu::think`] asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeaponMenuStep {
    pub sound: Option<WeaponMenuSound>,
    /// The weapon's name, sent to the server as a command.
    pub command: Option<String>,
    /// `weaponselect` of the next user command: the prediction switches the weapon at once. Only
    /// a selection from the bar sets it.
    pub weaponselect: u8,
}

/// The bar has no timeout: it stays until a weapon is selected, `cancelselect`, `ResetHUD` or
/// `HideWeapon`.
#[derive(Debug, Clone, Default)]
pub struct WeaponMenu {
    selection: Selection,
    hud_resets: u32,
}

impl WeaponMenu {
    pub fn is_open(&self) -> bool {
        self.selection != Selection::Closed
    }

    pub fn selected(&self) -> Option<u8> {
        match self.selection {
            Selection::Weapon(id) => Some(id),
            _ => None,
        }
    }

    /// The slot (0 to 4) whose weapons the bar shows (0x10044840). A slot other than the first
    /// that has lost all its weapons is not shown.
    pub fn open_slot(&self, hud: &HudState, bits: u32) -> Option<u8> {
        let slot = hud.weapons.get(&self.selected()?)?.slot;
        (slot == 0 || first_in(hud, bits, slot, 0).is_some()).then_some(slot)
    }

    /// `slot1` to `slot6` (0x10045740); `slot` counts from 1. Any `hud_fastswitch` other than 0
    /// selects the only weapon of a slot at once. `slot6` belongs to a row that has no weapons.
    pub fn on_slot(
        &mut self,
        hud: &HudState,
        bits: u32,
        slot: u8,
        fastswitch: f32,
    ) -> WeaponMenuStep {
        self.follow(hud, bits);
        if !(1..=SLOTS + 1).contains(&slot) || blocked(hud) || bits & SUIT == 0 || bits & !SUIT == 0
        {
            return WeaponMenuStep::default();
        }
        let slot = slot - 1;
        let first = first_in(hud, bits, slot, 0);
        let selected = self
            .selected()
            .and_then(|id| hud.weapons.get(&id))
            .filter(|w| w.slot == slot);
        let (sound, pick) = match selected {
            Some(w) => (
                WeaponMenuSound::MoveSelect,
                first_in(hud, bits, slot, w.position.saturating_add(1)).or(first),
            ),
            None => {
                if let Some(w) = first
                    && fastswitch != 0.0
                    && first_in(hud, bits, slot, w.position.saturating_add(1)).is_none()
                {
                    return WeaponMenuStep {
                        sound: Some(WeaponMenuSound::HudOn),
                        command: Some(w.name.clone()),
                        weaponselect: 0,
                    };
                }
                (WeaponMenuSound::HudOn, first)
            }
        };
        self.selection = match pick {
            Some(w) => Selection::Weapon(w.weapon_id),
            None if fastswitch == 0.0 => Selection::Nothing,
            None => Selection::Closed,
        };
        WeaponMenuStep {
            sound: Some(sound),
            ..Default::default()
        }
    }

    /// `invnext` (0x10045e20) and `invprev` (0x10045f10). Only `hud_fastswitch 1` selects at
    /// once; moving through the bar makes no sound.
    pub fn cycle(
        &mut self,
        hud: &HudState,
        bits: u32,
        forward: bool,
        fastswitch: f32,
    ) -> WeaponMenuStep {
        self.follow(hud, bits);
        if blocked(hud) {
            return WeaponMenuStep::default();
        }
        let from = self
            .selected()
            .or(hud.current_weapon.map(|w| w.weapon_id))
            .and_then(|id| hud.weapons.get(&id));
        let at = |w: &WeaponInfo| (w.slot, w.position);
        let carried = || {
            hud.weapons
                .values()
                .filter(|w| w.slot < SLOTS && has(bits, w))
        };
        let pick = if forward {
            carried()
                .filter(|w| from.is_none_or(|f| at(w) > at(f)))
                .min_by_key(|w| at(w))
                .or_else(|| carried().min_by_key(|w| at(w)))
        } else {
            carried()
                .filter(|w| from.is_none_or(|f| at(w) < at(f)))
                .max_by_key(|w| at(w))
                .or_else(|| carried().max_by_key(|w| at(w)))
        };
        self.selection = Selection::Closed;
        match pick {
            Some(w) if fastswitch == 1.0 => WeaponMenuStep {
                sound: Some(WeaponMenuSound::HudOn),
                command: Some(w.name.clone()),
                weaponselect: 0,
            },
            Some(w) => {
                self.selection = Selection::Weapon(w.weapon_id);
                WeaponMenuStep::default()
            }
            None => WeaponMenuStep::default(),
        }
    }

    /// `CHudAmmo::Think` (0x100458c0), once a frame before the user command: `Some` when the
    /// attack button took the selection. The button then counts as released until it is pressed
    /// again, so the click does not fire.
    pub fn think(&mut self, hud: &HudState, bits: u32, attack: bool) -> Option<WeaponMenuStep> {
        self.follow(hud, bits);
        if !attack || !self.is_open() {
            return None;
        }
        let weapon = self.selected().and_then(|id| hud.weapons.get(&id));
        self.selection = Selection::Closed;
        Some(WeaponMenuStep {
            sound: Some(WeaponMenuSound::Select),
            command: weapon.map(|w| w.name.clone()),
            weaponselect: weapon.map_or(0, |w| w.weapon_id),
        })
    }

    /// `cancelselect` (0x10045de0): `None` when the bar was not open.
    pub fn cancel(&mut self) -> Option<WeaponMenuSound> {
        self.is_open().then(|| {
            self.selection = Selection::Closed;
            WeaponMenuSound::HudOff
        })
    }

    /// `ResetHUD` (0x100456e0) and `HideWeapon` (0x10046410) close the bar. Drawing it
    /// (0x100448a4) forgets the selection when its slot, other than the first, has lost all its
    /// weapons; without the suit nothing is drawn.
    fn follow(&mut self, hud: &HudState, bits: u32) {
        if self.hud_resets != hud.hud_resets || blocked(hud) {
            self.selection = Selection::Closed;
            self.hud_resets = hud.hud_resets;
        }
        if bits & SUIT != 0 && self.selected().is_some() && self.open_slot(hud, bits).is_none() {
            self.selection = Selection::Nothing;
        }
    }
}

fn blocked(hud: &HudState) -> bool {
    hud.hidden & (HIDEHUD_WEAPONS | HIDEHUD_ALL) != 0
}

fn has(bits: u32, w: &WeaponInfo) -> bool {
    w.weapon_id < 32 && bits & (1 << w.weapon_id) != 0
}

/// `GetFirstPos` (0x10044dc0) and `GetNextActivePos` (0x10044df0).
fn first_in(hud: &HudState, bits: u32, slot: u8, from_position: u8) -> Option<&WeaponInfo> {
    hud.weapons
        .values()
        .filter(|w| w.slot == slot && slot < SLOTS && w.position >= from_position && has(bits, w))
        .min_by_key(|w| w.position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::CurrentWeapon;

    const AK: u8 = 28;
    const USP: u8 = 16;
    const KNIFE: u8 = 29;
    const HE: u8 = 4;
    const FLASH: u8 = 25;

    fn sample() -> (HudState, u32) {
        let mut hud = HudState::default();
        let mut bits = SUIT;
        for (id, name, slot, position) in [
            (AK, "weapon_ak47", 0, 1),
            (USP, "weapon_usp", 1, 4),
            (KNIFE, "weapon_knife", 2, 1),
            (HE, "weapon_hegrenade", 3, 1),
            (FLASH, "weapon_flashbang", 3, 2),
        ] {
            bits |= 1 << id;
            hud.weapons.insert(
                id,
                WeaponInfo {
                    weapon_id: id,
                    name: name.into(),
                    slot,
                    position,
                    ammo1_type: 255,
                    ammo1_max: 255,
                    ammo2_type: 255,
                    ammo2_max: 255,
                    flags: 0,
                },
            );
        }
        hud.current_weapon = Some(CurrentWeapon {
            is_active: true,
            weapon_id: KNIFE,
            clip: -1,
        });
        (hud, bits)
    }

    fn sound(s: WeaponMenuSound) -> WeaponMenuStep {
        WeaponMenuStep {
            sound: Some(s),
            ..Default::default()
        }
    }

    fn at_once(name: &str) -> WeaponMenuStep {
        WeaponMenuStep {
            sound: Some(WeaponMenuSound::HudOn),
            command: Some(name.into()),
            weaponselect: 0,
        }
    }

    #[test]
    fn a_slot_key_opens_the_bar_and_attack_takes_the_weapon() {
        let (hud, bits) = sample();
        let mut m = WeaponMenu::default();
        assert_eq!(
            m.think(&hud, bits, true),
            None,
            "a closed bar leaves the button"
        );
        assert_eq!(m.on_slot(&hud, bits, 2, 0.0), sound(WeaponMenuSound::HudOn));
        assert_eq!(
            (m.selected(), m.open_slot(&hud, bits)),
            (Some(USP), Some(1))
        );
        assert_eq!(m.think(&hud, bits, false), None);
        assert!(m.is_open(), "the bar has no timeout");
        assert_eq!(
            m.think(&hud, bits, true),
            Some(WeaponMenuStep {
                sound: Some(WeaponMenuSound::Select),
                command: Some("weapon_usp".into()),
                weaponselect: USP,
            })
        );
        assert!(!m.is_open());
    }

    #[test]
    fn pressing_the_same_slot_again_goes_round() {
        let (hud, bits) = sample();
        let mut m = WeaponMenu::default();
        assert_eq!(m.on_slot(&hud, bits, 4, 1.0), sound(WeaponMenuSound::HudOn));
        assert_eq!(m.selected(), Some(HE));
        for want in [FLASH, HE] {
            let step = m.on_slot(&hud, bits, 4, 1.0);
            assert_eq!(step, sound(WeaponMenuSound::MoveSelect));
            assert_eq!(m.selected(), Some(want));
        }
        // The first weapon of the slot, also with another one of the slot in hand.
        let (mut hud, bits) = sample();
        hud.current_weapon.as_mut().unwrap().weapon_id = HE;
        let mut m = WeaponMenu::default();
        m.on_slot(&hud, bits, 4, 0.0);
        assert_eq!(m.selected(), Some(HE));
    }

    #[test]
    fn fast_switch_takes_the_only_weapon_of_a_slot() {
        let (hud, bits) = sample();
        for value in [1.0, 2.0] {
            let mut m = WeaponMenu::default();
            assert_eq!(m.on_slot(&hud, bits, 1, value), at_once("weapon_ak47"));
            assert!(!m.is_open());
        }
    }

    #[test]
    fn an_empty_slot_opens_an_empty_bar() {
        let (hud, bits) = sample();
        let mut m = WeaponMenu::default();
        assert_eq!(m.on_slot(&hud, bits, 5, 0.0), sound(WeaponMenuSound::HudOn));
        assert!(m.is_open());
        assert_eq!((m.selected(), m.open_slot(&hud, bits)), (None, None));
        assert_eq!(
            m.think(&hud, bits, true),
            Some(sound(WeaponMenuSound::Select)),
            "attack closes it and is used up"
        );
        assert_eq!(m.on_slot(&hud, bits, 5, 1.0), sound(WeaponMenuSound::HudOn));
        assert!(!m.is_open());
    }

    #[test]
    fn slot6_is_a_row_without_weapons() {
        let (hud, bits) = sample();
        let mut m = WeaponMenu::default();
        assert_eq!(m.on_slot(&hud, bits, 6, 0.0), sound(WeaponMenuSound::HudOn));
        assert!(m.is_open());
        assert_eq!(m.on_slot(&hud, bits, 6, 1.0), sound(WeaponMenuSound::HudOn));
        assert!(!m.is_open());
        assert_eq!(m.on_slot(&hud, bits, 7, 0.0), WeaponMenuStep::default());
    }

    #[test]
    fn fast_switch_keeps_the_selection_of_another_slot() {
        let (hud, bits) = sample();
        let mut m = WeaponMenu::default();
        m.on_slot(&hud, bits, 4, 1.0);
        assert_eq!(m.on_slot(&hud, bits, 1, 1.0), at_once("weapon_ak47"));
        assert_eq!(m.selected(), Some(HE));
    }

    #[test]
    fn a_selection_whose_slot_is_empty_now_is_forgotten() {
        let (hud, bits) = sample();
        let mut m = WeaponMenu::default();
        m.on_slot(&hud, bits, 2, 0.0);
        let bits = bits & !(1 << USP);
        assert_eq!(
            m.think(&hud, bits, true),
            Some(sound(WeaponMenuSound::Select)),
            "the bar closes and nothing is selected"
        );
        // The first slot and a slot with another weapon keep it; the server refuses.
        m.on_slot(&hud, bits, 1, 0.0);
        m.on_slot(&hud, bits, 4, 0.0);
        let bits = bits & !(1 << HE);
        assert_eq!(m.think(&hud, bits, false), None);
        assert_eq!(m.selected(), Some(HE));
        m.on_slot(&hud, bits, 1, 0.0);
        let step = m.think(&hud, bits & !(1 << AK), true).unwrap();
        assert_eq!(step.weaponselect, AK);
    }

    #[test]
    fn the_wheel_moves_without_a_sound_and_wraps() {
        let (mut hud, bits) = sample();
        let mut m = WeaponMenu::default();
        for want in [HE, FLASH, AK, USP, KNIFE] {
            assert_eq!(m.cycle(&hud, bits, true, 0.0), WeaponMenuStep::default());
            assert_eq!(m.selected(), Some(want));
        }
        for want in [USP, AK, FLASH] {
            m.cycle(&hud, bits, false, 2.0);
            assert_eq!(m.selected(), Some(want));
        }
        let mut m = WeaponMenu::default();
        assert_eq!(m.cycle(&hud, bits, true, 1.0), at_once("weapon_hegrenade"));
        assert_eq!(m.cycle(&hud, bits, false, 1.0), at_once("weapon_usp"));
        assert!(!m.is_open());
        hud.current_weapon = None;
        assert_eq!(m.cycle(&hud, bits, true, 1.0), at_once("weapon_ak47"));
    }

    #[test]
    fn cancel_reset_and_hidden_weapons_close_the_bar() {
        let (mut hud, bits) = sample();
        let mut m = WeaponMenu::default();
        assert_eq!(m.cancel(), None);
        m.on_slot(&hud, bits, 1, 0.0);
        assert_eq!(m.cancel(), Some(WeaponMenuSound::HudOff));
        assert!(!m.is_open());

        m.on_slot(&hud, bits, 1, 0.0);
        hud.hud_resets += 1;
        assert_eq!(m.think(&hud, bits, true), None);
        assert!(!m.is_open());

        m.on_slot(&hud, bits, 1, 0.0);
        hud.hidden = HIDEHUD_WEAPONS;
        assert_eq!(m.think(&hud, bits, false), None);
        assert!(!m.is_open());
        assert_eq!(m.on_slot(&hud, bits, 1, 0.0), WeaponMenuStep::default());
        assert_eq!(m.cycle(&hud, bits, true, 0.0), WeaponMenuStep::default());
        hud.hidden = 0;
        assert_eq!(
            m.on_slot(&hud, bits & !SUIT, 1, 0.0),
            WeaponMenuStep::default(),
            "no suit"
        );
    }
}
