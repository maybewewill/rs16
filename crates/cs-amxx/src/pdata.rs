//! Members of game classes: by name (`get_ent_data`) and by the offset they have in the original
//! game library (`get_pdata_int`). There is no such memory here: the game answers for the members
//! it has, and everything else is an error in the plugin.

use crate::natives::AmxxNativeDispatch;
use crate::natives_modules::decode_weapon_ent;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// Offset in bytes in the Windows build, name, and how many there are in a row.
type Known = (i32, &'static str, i32);

const PLAYER: &[Known] = &[
    (300, "m_LastHitGroup", 1),
    (332, "m_flNextAttack", 1),
    (392, "m_hObserverTarget", 1),
    (432, "m_flVelocityModifier", 1),
    (436, "m_iLastZoom", 1),
    (440, "m_bResumeZoom", 1),
    (448, "m_iKevlar", 1),
    (452, "m_bNotKilled", 1),
    (456, "m_iTeam", 1),
    (460, "m_iAccount", 1),
    (484, "m_iJoiningState", 1),
    (501, "m_bTeamChanged", 1),
    (516, "m_bHasNightVision", 1),
    (517, "m_bNightVisionOn", 1),
    (773, "m_bHasC4", 1),
    (774, "m_bHasDefuser", 1),
    (820, "m_iMenu", 1),
    (837, "m_bIsVIP", 1),
    (868, "m_iHostagesKilled", 1),
    (944, "m_pentCurBombTarget", 1),
    (1004, "m_flFallVelocity", 1),
    (1444, "m_iHideHUD", 1),
    (1452, "m_iFOV", 1),
    (1460, "m_iNumSpawns", 1),
    (1468, "m_rgpPlayerItems", 6),
    (1492, "m_pActiveItem", 1),
    (1500, "m_pLastItem", 1),
    (1504, "m_rgAmmo", 32),
    (1776, "m_iDeaths", 1),
];

const WEAPON: &[Known] = &[
    (164, "m_pPlayer", 1),
    (168, "m_pNext", 1),
    (172, "m_iId", 1),
    (184, "m_flNextPrimaryAttack", 1),
    (188, "m_flNextSecondaryAttack", 1),
    (192, "m_flTimeWeaponIdle", 1),
    (196, "m_iPrimaryAmmoType", 1),
    (204, "m_iClip", 1),
    (216, "m_fInReload", 1),
    (220, "m_fInSpecialReload", 1),
    (248, "m_flAccuracy", 1),
    (256, "m_iShotsFired", 1),
    (296, "m_iWeaponState", 1),
    (300, "m_flNextReload", 1),
    (304, "m_flDecreaseShotsFired", 1),
];

const GRENADE: &[Known] = &[
    (384, "m_bStartDefuse", 1),
    (385, "m_bIsC4", 1),
    (400, "m_flC4Blow", 1),
    (444, "m_pentCurBombTarget", 1),
];

fn at_offset(list: &[Known], bytes: i32) -> Option<(&'static str, usize)> {
    list.iter().find_map(|&(from, name, count)| {
        let into = bytes - from;
        let inside = into == 0 || (into > 0 && into % 4 == 0 && into / 4 < count);
        inside.then_some((name, (into / 4) as usize))
    })
}

fn fail<T>(text: String) -> Result<T, AmxError> {
    Err(AmxError::Native(text))
}

impl AmxxNativeDispatch<'_, '_> {
    fn data_entity(&self, vm: &PawnVm, p: i32) -> Result<u16, AmxError> {
        let ent = vm.param(p, 1)?;
        let there = decode_weapon_ent(ent).is_some() || self.resolve_edict(ent).is_some();
        match u16::try_from(ent) {
            Ok(e) if e > 0 && there => Ok(e),
            _ => fail(format!("Invalid entity {ent}")),
        }
    }

    /// The member an offset means. `unit`: bytes to one step of the offset.
    fn member_at(
        &self,
        vm: &PawnVm,
        p: i32,
        unit: i32,
    ) -> Result<(u16, &'static str, usize), AmxError> {
        let ent = self.data_entity(vm, p)?;
        let offset = vm.param(p, 2)?;
        let list = if decode_weapon_ent(i32::from(ent)).is_some() {
            WEAPON
        } else if self.valid_slot(i32::from(ent)).is_some() {
            PLAYER
        } else if self
            .resolve_edict(i32::from(ent))
            .and_then(|id| self.eng.ent(id))
            .is_some_and(|v| v.classname == "grenade")
        {
            GRENADE
        } else {
            &[]
        };
        match at_offset(list, offset.saturating_mul(unit)) {
            Some((name, element)) => Ok((ent, name, element)),
            None => fail(format!(
                "Offset {offset} of entity {ent} is not known to this server"
            )),
        }
    }

    fn get_pdata(&self, vm: &PawnVm, p: i32, unit: i32) -> Res {
        let (ent, name, element) = self.member_at(vm, p, unit)?;
        match self.hooks.ent_data(ent, self.eng, name, element) {
            Some(v) => Ok(v),
            None => fail(format!("Entity {ent} has no \"{name}\" now")),
        }
    }

    fn set_pdata(&mut self, vm: &PawnVm, p: i32, unit: i32) -> Res {
        let (ent, name, element) = self.member_at(vm, p, unit)?;
        match self
            .hooks
            .set_ent_data(ent, self.eng, name, element, vm.param(p, 3)?)
        {
            true => Ok(1),
            false => fail(format!(
                "\"{name}\" of entity {ent} cannot be changed on this server"
            )),
        }
    }

    fn named(&self, vm: &PawnVm, p: i32) -> Result<(u16, String), AmxError> {
        Ok((self.data_entity(vm, p)?, vm.param_string(p, 3)?))
    }

    fn unknown<T>(vm: &PawnVm, p: i32, member: &str) -> Result<T, AmxError> {
        let class = vm.param_string(p, 2)?;
        fail(format!(
            "Could not find \"{member}\" member in class \"{class}\""
        ))
    }

    fn get_ent_data(&self, vm: &PawnVm, p: i32) -> Res {
        let (ent, member) = self.named(vm, p)?;
        let element = vm.param_or(p, 4, 0)?.max(0) as usize;
        match self.hooks.ent_data(ent, self.eng, &member, element) {
            Some(v) => Ok(v),
            None => Self::unknown(vm, p, &member),
        }
    }

    fn set_ent_data(&mut self, vm: &PawnVm, p: i32) -> Res {
        let (ent, member) = self.named(vm, p)?;
        let element = vm.param_or(p, 5, 0)?.max(0) as usize;
        match self
            .hooks
            .set_ent_data(ent, self.eng, &member, element, vm.param(p, 4)?)
        {
            true => Ok(1),
            false => Self::unknown(vm, p, &member),
        }
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("get_ent_data", |d, vm, p| d.get_ent_data(vm, p)),
    ("get_ent_data_float", |d, vm, p| d.get_ent_data(vm, p)),
    ("get_ent_data_entity", |d, vm, p| d.get_ent_data(vm, p)),
    ("set_ent_data", |d, vm, p| d.set_ent_data(vm, p)),
    ("set_ent_data_float", |d, vm, p| d.set_ent_data(vm, p)),
    ("set_ent_data_entity", |d, vm, p| d.set_ent_data(vm, p)),
    ("get_pdata_int", |d, vm, p| d.get_pdata(vm, p, 4)),
    ("get_pdata_float", |d, vm, p| d.get_pdata(vm, p, 4)),
    ("get_pdata_cbase", |d, vm, p| d.get_pdata(vm, p, 4)),
    ("get_pdata_cbase_safe", |d, vm, p| d.get_pdata(vm, p, 4)),
    ("get_pdata_bool", |d, vm, p| d.get_pdata(vm, p, 1)),
    // The offset counts bytes. -1: nobody there.
    ("get_pdata_ent", |d, vm, p| d.get_pdata(vm, p, 1)),
    ("set_pdata_ent", |d, vm, p| d.set_pdata(vm, p, 1)),
    ("set_pdata_int", |d, vm, p| d.set_pdata(vm, p, 4)),
    ("set_pdata_float", |d, vm, p| d.set_pdata(vm, p, 4)),
    ("set_pdata_cbase", |d, vm, p| d.set_pdata(vm, p, 4)),
    ("set_pdata_bool", |d, vm, p| d.set_pdata(vm, p, 1)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_find_members_and_their_elements() {
        assert_eq!(at_offset(PLAYER, 114 * 4), Some(("m_iTeam", 0)));
        assert_eq!(at_offset(PLAYER, 380 * 4), Some(("m_rgAmmo", 4)));
        assert_eq!(at_offset(PLAYER, 373 * 4), Some(("m_pActiveItem", 0)));
        assert_eq!(at_offset(PLAYER, 517), Some(("m_bNightVisionOn", 0)));
        assert_eq!(at_offset(PLAYER, 114 * 4 + 1), None);
        assert_eq!(at_offset(GRENADE, 385), Some(("m_bIsC4", 0)));
        assert_eq!(at_offset(WEAPON, 51 * 4), Some(("m_iClip", 0)));
        assert_eq!(at_offset(WEAPON, 9999), None);
    }
}
