//! Members of the game's classes by the names of the original, for plugins (`get_ent_data`,
//! `get_pdata_int`).

use cs_amxx::natives_modules::{decode_weapon_ent, encode_weapon_ent};
use glam::Vec3;

use crate::GameState;
use crate::player::Player;
use crate::weapons::{Weapon, WeaponId};

/// What a member holds, as one cell.
pub(crate) trait Member {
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

macro_rules! whole_numbers {
    ($($of:ty),*) => {
        $(impl Member for $of {
            fn cell(&self) -> i32 {
                *self as i32
            }
            fn set(&mut self, cell: i32) {
                *self = cell as $of;
            }
        })*
    };
}

whole_numbers!(u8, u16, u32);

impl Member for usize {
    fn cell(&self) -> i32 {
        i32::try_from(*self).unwrap_or(i32::MAX)
    }
    fn set(&mut self, cell: i32) {
        *self = usize::try_from(cell).unwrap_or(0);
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
    ($read:ident, $write:ident, $of:ty, $($name:literal => $($field:ident).+,)*) => {
        pub(crate) fn $read(of: &$of, member: &str) -> Option<i32> {
            Some(match member {
                $($name => crate::amxx_members::Member::cell(&of.$($field).+),)*
                _ => return None,
            })
        }

        pub(crate) fn $write(of: &mut $of, member: &str, cell: i32) -> bool {
            match member {
                $($name => crate::amxx_members::Member::set(&mut of.$($field).+, cell),)*
                _ => return false,
            }
            true
        }
    };
}
pub(crate) use members;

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
    "random_seed" => random_seed,
    "m_bitsDamageType" => damage_bits,
    "m_bHighDamage" => high_damage,
    "m_bKilledByBomb" => killed_by_bomb,
    "m_bKilledByGrenade" => killed_by_grenade,
    "m_bShieldDrawn" => shield_drawn,
    "m_bEscaped" => escaped,
    "m_bMissionBriefing" => reads_briefing,
    "m_bVGUIMenus" => vgui_menus,
    "m_bShowHints" => show_hints,
    "m_bIgnoreRadio" => hud.ignore_radio,
    "m_flRadioTime" => hud.radio_time,
    "m_iRadioMessages" => hud.radio_messages,
    "m_tmNextRadarUpdate" => hud.next_radar_update,
    "m_flIdleCheckTime" => idle_check_time,
    "m_flLastAttackedTeammate" => last_attacked_teammate,
    "m_fNextSuicideTime" => next_suicide_time,
    "m_flNextVoteTime" => next_vote_time,
    "m_flNextDecalTime" => next_decal_time,
    "m_tmHandleSignals" => next_handle_signals,
    "m_iTimeCheckAllowed" => time_check_allowed,
    "m_iTeamKills" => team_kills,
    "m_flEjectBrass" => eject_brass,
    "m_fDeadTime" => dead_time,
    "m_fIntroCamTime" => intro_cam_time,
    "m_progressStart" => progress_start,
    "m_progressEnd" => progress_end,
    "m_flDisplayHistory" => display_history,
    "m_afButtonLast" => last_buttons,
    "m_afButtonPressed" => buttons_pressed,
    "m_afButtonReleased" => buttons_released,
    "m_idrowndmg" => drown_dmg,
    "m_idrownrestored" => drown_restored,
    "m_tbdPrev" => tbd_prev,
    "m_iClientHealth" => client_health,
    "m_iClientBattery" => client_battery,
    "m_iClientFOV" => client_fov,
    // Kept by the module itself in the original (`CPlayer::m_Zooming`).
    "m_Zooming" => held_zoom,
    "m_bitsHUDDamage" => hud_damage,
    "m_fInitHUD" => init_hud,
    "m_fGameHUDInitialized" => game_hud_initialized,
    "m_fWeapon" => f_weapon,
    "m_fLongJump" => long_jump,
    "m_iFlashBattery" => flash_battery,
    "m_flFlashLightTime" => flash_light_time,
    "m_flgeigerRange" => geiger_range,
    "m_flgeigerDelay" => geiger_delay,
    "m_igeigerRangePrev" => geiger_range_prev,
    "m_flSndRoomtype" => snd_roomtype,
    "m_flSndRange" => snd_range,
    "m_blindUntilTime" => blind_until_time,
    "m_blindStartTime" => blind_start_time,
    "m_blindHoldTime" => blind_hold_time,
    "m_blindFadeTime" => blind_fade_time,
    "m_blindAlpha" => blind_alpha,
    "m_iGaitsequence" => anim.gait_sequence,
    "m_flPitch" => anim.pitch,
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
    "m_flPumpTime" => pump_time,
    "m_flStartThrow" => start_throw,
    "m_flReleaseThrow" => release_throw,
    "m_iSwing" => swing,
}

/// One number of a vector.
pub(crate) fn axis(v: &Vec3, element: usize) -> Option<i32> {
    v.as_ref().get(element).map(Member::cell)
}

pub(crate) fn set_axis(v: &mut Vec3, element: usize, cell: i32) -> bool {
    v.as_mut().get_mut(element).map(|a| a.set(cell)).is_some()
}

fn read_list<T: Member>(list: &[T], element: usize) -> Option<i32> {
    list.get(element).map(Member::cell)
}

fn write_list<T: Member>(list: &mut [T], element: usize, cell: i32) -> bool {
    list.get_mut(element).map(|m| m.set(cell)).is_some()
}

/// `TRAIN_NEW`: the client has not been told `m_iTrain` yet.
const TRAIN_NEW: i32 = 0xc0;

/// A member of the weapon a weapon box gives first.
pub(crate) fn read_packed(w: &Weapon, member: &str) -> Option<i32> {
    match member {
        "m_iId" => Some(w.id as i32),
        "m_pPlayer" => Some(-1),
        _ => read_weapon(w, member),
    }
}

/// The number a plugin knows a carried weapon by; -1 for none.
fn weapon_ent(slot: u8, id: Option<WeaponId>) -> i32 {
    id.map_or(-1, |id| encode_weapon_ent(slot, id as u8))
}

/// A member of the player or the carried weapon with this number. `None`: not known here.
/// Number 0: the rules of the game (`CHalfLifeMultiplay`).
pub(crate) fn read(g: &GameState, ent: u16, member: &str, element: usize) -> Option<i32> {
    if ent == 0 {
        return match member {
            "m_iNumCTWins" => Some(g.num_ct_wins),
            "m_iNumTerroristWins" => Some(g.num_terrorist_wins),
            // A switch of the cstrike module, not of the rules.
            "NoKnivesMode" => Some(i32::from(g.no_knives)),
            _ => g.rules.member(member, element),
        };
    }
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
        "m_iTrain" => Some(i32::from(p.train) | if p.train_new { TRAIN_NEW } else { 0 }),
        "m_signals" => Some(i32::from(match element {
            0 => p.signals.state(),
            _ => p.signals.pending(),
        })),
        "m_pActiveItem" => Some(weapon_ent(slot, p.active_item)),
        "m_pLastItem" => Some(weapon_ent(slot, p.last_item)),
        "m_rgpPlayerItems" => {
            let first = p.items.get(element)?.first();
            Some(weapon_ent(slot, first.map(|w| w.weapon.id)))
        }
        "m_rgAmmo" => read_list(&p.ammo, element),
        "m_rgAmmoLast" => read_list(&p.ammo_last, element),
        "m_rgItems" => read_list(&p.rg_items, element),
        "m_rgbTimeBasedDamage" => read_list(&p.time_based_damage, element),
        "m_vBlastVector" => axis(&p.blast_vector, element),
        "m_vLastOrigin" => axis(&p.hud.last_origin, element),
        "m_pClientActiveItem" => Some(weapon_ent(slot, p.client_active_item)),
        "m_hObserverTarget" => Some(p.obs.target.map_or(-1, |s| i32::from(s) + 1)),
        "m_pentCurBombTarget" => Some(p.cur_bomb_target.map_or(-1, |id| i32::from(id.index))),
        _ => read_player(p, member),
    }
}

/// Writes what [`read`] reads. `false`: not known here, or not to be changed.
pub(crate) fn write(g: &mut GameState, ent: u16, member: &str, element: usize, cell: i32) -> bool {
    if ent == 0 {
        match member {
            "m_iNumCTWins" => g.num_ct_wins = cell,
            "m_iNumTerroristWins" => g.num_terrorist_wins = cell,
            "NoKnivesMode" => g.no_knives = cell != 0,
            _ => return g.rules.set_member(member, element, cell),
        }
        return true;
    }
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
        "m_iTrain" => {
            p.train_new = cell & TRAIN_NEW != 0;
            p.train = (cell & 0x3f) as u8;
        }
        "m_hObserverTarget" => p.obs.target = followed,
        "m_rgAmmo" => return write_list(&mut p.ammo, element, cell),
        "m_rgAmmoLast" => return write_list(&mut p.ammo_last, element, cell),
        "m_rgItems" => return write_list(&mut p.rg_items, element, cell),
        "m_rgbTimeBasedDamage" => return write_list(&mut p.time_based_damage, element, cell),
        "m_vBlastVector" => return set_axis(&mut p.blast_vector, element, cell),
        "m_vLastOrigin" => return set_axis(&mut p.hud.last_origin, element, cell),
        _ => return write_player(p, member, cell),
    }
    true
}

fn player(g: &GameState, ent: u16) -> Option<&Player> {
    g.players.get(usize::from(ent.checked_sub(1)?))?.as_ref()
}

/// A member of a player that holds text.
pub(crate) fn read_text(g: &GameState, ent: u16, member: &str) -> Option<String> {
    let p = player(g, ent)?;
    Some(match member {
        "m_szAnimExtention" => p.anim_extension.clone(),
        "m_szTeamName" => crate::teams::team_name(p.team).to_string(),
        "m_autoBuyString" => p.autobuy.clone(),
        "m_rebuyString" => p.rebuy.clone(),
        "m_lastLocation" => p.chat.location.clone(),
        _ => return None,
    })
}

/// The name of the team follows the team and cannot be written.
pub(crate) fn write_text(g: &mut GameState, ent: u16, member: &str, text: &str) -> bool {
    let slot = usize::from(ent.wrapping_sub(1));
    let Some(p) = g.players.get_mut(slot).and_then(Option::as_mut) else {
        return false;
    };
    let field = match member {
        "m_szAnimExtention" => &mut p.anim_extension,
        "m_autoBuyString" => &mut p.autobuy,
        "m_rebuyString" => &mut p.rebuy,
        "m_lastLocation" => &mut p.chat.location,
        _ => return false,
    };
    *field = text.to_string();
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
