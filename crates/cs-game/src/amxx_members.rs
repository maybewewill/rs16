//! Members of the game's classes by the names of the original, for plugins (`get_ent_data`,
//! `get_pdata_int`).

use cs_amxx::natives_modules::{decode_weapon_ent, encode_weapon_ent};

use crate::GameState;
use crate::player::Player;
use crate::weapons::{Weapon, WeaponId};

/// What a member holds, as one cell.
trait Member {
    fn cell(&self) -> i32;
    fn set(&mut self, cell: i32);
}

impl Member for i32 {
    fn cell(&self) -> i32 {
        *self
    }
    fn set(&mut self, cell: i32) {
        *self = cell;
    }
}

impl Member for f32 {
    fn cell(&self) -> i32 {
        self.to_bits() as i32
    }
    fn set(&mut self, cell: i32) {
        *self = f32::from_bits(cell as u32);
    }
}

impl Member for f64 {
    fn cell(&self) -> i32 {
        (*self as f32).cell()
    }
    fn set(&mut self, cell: i32) {
        *self = f64::from(f32::from_bits(cell as u32));
    }
}

impl Member for bool {
    fn cell(&self) -> i32 {
        i32::from(*self)
    }
    fn set(&mut self, cell: i32) {
        *self = cell != 0;
    }
}

macro_rules! members {
    ($read:ident, $write:ident, $of:ty, $($name:literal => $field:ident,)*) => {
        fn $read(of: &$of, member: &str) -> Option<i32> {
            Some(match member {
                $($name => of.$field.cell(),)*
                _ => return None,
            })
        }

        fn $write(of: &mut $of, member: &str, cell: i32) -> bool {
            match member {
                $($name => of.$field.set(cell),)*
                _ => return false,
            }
            true
        }
    };
}

members! { read_player, write_player, Player,
    "m_LastHitGroup" => last_hit_group,
    "m_flNextAttack" => next_attack,
    "m_flVelocityModifier" => velocity_modifier,
    "m_flFallVelocity" => fall_velocity,
    "m_fLastMovement" => last_movement,
    "m_iHideHUD" => hide_hud,
    "m_iClientHideHUD" => client_hide_hud,
    "m_iLastZoom" => last_zoom,
    "m_bResumeZoom" => resume_zoom,
    "m_bNotKilled" => not_killed,
    "m_bTeamChanged" => team_changed,
    "m_bNightVisionOn" => night_vision_on,
    "m_bHasC4" => has_c4,
    "m_bIsVIP" => is_vip,
    "m_bIsDefusing" => is_defusing,
    "m_bHasPrimary" => has_primary,
    "m_bOwnsShield" => owns_shield,
    "m_bCanShoot" => can_shoot,
    "m_bJustKilledTeammate" => just_killed_teammate,
    "m_bPunishedForTK" => punished_for_tk,
    "m_bReceivesNoMoneyNextRound" => receives_no_money_next_round,
    "m_iNumSpawns" => num_spawns,
    "m_iHostagesKilled" => hostages_killed,
}

members! { read_weapon, write_weapon, Weapon,
    "m_flNextPrimaryAttack" => next_primary_attack,
    "m_flNextSecondaryAttack" => next_secondary_attack,
    "m_flTimeWeaponIdle" => time_weapon_idle,
    "m_iPrimaryAmmoType" => primary_ammo_type,
    "m_iSecondaryAmmoType" => secondary_ammo_type,
    "m_iClip" => clip,
    "m_iClientClip" => client_clip,
    "m_iClientWeaponState" => client_weapon_state,
    "m_fInReload" => in_reload,
    "m_fInSpecialReload" => in_special_reload,
    "m_iDefaultAmmo" => default_ammo,
    "m_iShellId" => shell_id,
    "m_fMaxSpeed" => max_speed,
    "m_bDelayFire" => delay_fire,
    "m_iDirection" => direction,
    "m_bSecondarySilencerOn" => secondary_silencer_on,
    "m_flAccuracy" => accuracy,
    "m_flLastFire" => last_fire,
    "m_iShotsFired" => shots_fired,
    "m_flGlock18Shoot" => glock18_shoot,
    "m_iGlock18ShotsFired" => glock18_shots_fired,
    "m_flFamasShoot" => famas_shoot,
    "m_iFamasShotsFired" => famas_shots_fired,
    "m_fBurstSpread" => burst_spread,
    "m_iWeaponState" => weapon_state,
    "m_flNextReload" => next_reload,
    "m_flDecreaseShotsFired" => decrease_shots_fired,
    "m_flPrevPrimaryAttack" => prev_primary_attack,
    "m_flLastFireTime" => last_fire_time,
}

/// The number a plugin knows a carried weapon by; -1 for none.
fn weapon_ent(slot: u8, id: Option<WeaponId>) -> i32 {
    id.map_or(-1, |id| encode_weapon_ent(slot, id as u8))
}

/// A member of the player or the carried weapon with this number. `None`: not known here.
pub(crate) fn read(g: &GameState, ent: u16, member: &str, element: usize) -> Option<i32> {
    if let Some((slot, id)) = decode_weapon_ent(i32::from(ent)) {
        let p = g.players.get(usize::from(slot))?.as_ref()?;
        let (list, i) = p.find_item(WeaponId::from_i32(i32::from(id))?)?;
        return match member {
            "m_iId" => Some(i32::from(id)),
            "m_pPlayer" => Some(i32::from(slot) + 1),
            "m_pNext" => Some(weapon_ent(
                slot,
                p.items[list].get(i + 1).map(|w| w.weapon.id),
            )),
            _ => read_weapon(&p.items[list][i].weapon, member),
        };
    }
    let slot = u8::try_from(ent.checked_sub(1)?).ok()?;
    let p = g.players.get(usize::from(slot))?.as_ref()?;
    match member {
        "m_iMenu" => Some(p.menu.number()),
        "m_iJoiningState" => Some(p.joining as i32),
        "m_iFOV" => Some(i32::from(p.fov)),
        "m_signals" => Some(i32::from(p.signals.state())),
        "m_pActiveItem" => Some(weapon_ent(slot, p.active_item)),
        "m_pLastItem" => Some(weapon_ent(slot, p.last_item)),
        "m_rgpPlayerItems" => {
            let first = p.items.get(element)?.first();
            Some(weapon_ent(slot, first.map(|w| w.weapon.id)))
        }
        "m_rgAmmo" => p.ammo.get(element).copied(),
        "m_hObserverTarget" => Some(p.obs.target.map_or(-1, |s| i32::from(s) + 1)),
        "m_pentCurBombTarget" => Some(p.cur_bomb_target.map_or(-1, |id| i32::from(id.index))),
        _ => read_player(p, member),
    }
}

/// Writes what [`read`] reads. `false`: not known here, or not to be changed.
pub(crate) fn write(g: &mut GameState, ent: u16, member: &str, element: usize, cell: i32) -> bool {
    if let Some((slot, id)) = decode_weapon_ent(i32::from(ent)) {
        let p = g
            .players
            .get_mut(usize::from(slot))
            .and_then(Option::as_mut);
        let id = WeaponId::from_i32(i32::from(id));
        let Some((p, (list, i))) = p
            .and_then(|p| Some((p.find_item(id?)?, p)))
            .map(|(at, p)| (p, at))
        else {
            return false;
        };
        return write_weapon(&mut p.items[list][i].weapon, member, cell);
    }
    let slot = usize::from(ent.wrapping_sub(1));
    let followed = u8::try_from(cell.wrapping_sub(1))
        .ok()
        .filter(|&s| matches!(g.players.get(usize::from(s)), Some(Some(_))));
    let Some(p) = g.players.get_mut(slot).and_then(Option::as_mut) else {
        return false;
    };
    match member {
        "m_iMenu" => p.menu = crate::menus::Menu::from_number(cell),
        "m_iFOV" => p.fov = cell.clamp(0, 255) as u8,
        "m_hObserverTarget" => p.obs.target = followed,
        "m_rgAmmo" => match p.ammo.get_mut(element) {
            Some(a) => *a = cell,
            None => return false,
        },
        _ => return write_player(p, member, cell),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_go_there_and_back() {
        let mut w = Weapon::new(WeaponId::Ak47);
        assert!(write_weapon(
            &mut w,
            "m_flNextPrimaryAttack",
            1.5f32.to_bits() as i32
        ));
        assert_eq!(w.next_primary_attack, 1.5);
        assert!(write_weapon(&mut w, "m_fInReload", 1));
        assert_eq!(read_weapon(&w, "m_fInReload"), Some(1));
        assert_eq!(read_weapon(&w, "m_nothing"), None);
    }
}
