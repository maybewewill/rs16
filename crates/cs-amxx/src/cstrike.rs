//! `cstrike.inc`: what is one member of the player.

use cs_engine::consts::EF_NODRAW;
use cs_engine::{EdictId, EngineApi, MsgDest};

use crate::messages::own_message;
use crate::natives::{AmxxCsHooks, AmxxNativeDispatch};
use crate::natives_modules::{decode_packed_weapon, encode_packed_weapon};
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

impl AmxxNativeDispatch<'_, '_> {
    fn get_member(&self, vm: &PawnVm, p: i32, member: &str) -> Res {
        let ent = u16::from(self.player(vm, p, 1)?) + 1;
        Ok(self.hooks.ent_data(ent, self.eng, member, 0).unwrap_or(0))
    }

    fn set_member(&mut self, vm: &PawnVm, p: i32, member: &str, value: i32) -> Res {
        let ent = u16::from(self.player(vm, p, 1)?) + 1;
        Ok(i32::from(
            self.hooks.set_ent_data(ent, self.eng, member, 0, value),
        ))
    }
}

/// What `cs_get_armoury_type` calls the items of an armoury (`m_iItem`), as `CSW_*`.
const ARMOURY_ITEMS: [i32; 19] = [
    19, 23, 30, 7, 28, 27, 22, 8, 3, 24, 18, 21, 5, 20, 25, 4, 31, 32, 9,
];

fn fail<T>(text: String) -> Result<T, AmxError> {
    Err(AmxError::Native(text))
}

impl AmxxNativeDispatch<'_, '_> {
    /// An entity that is no player, and its class.
    fn thing(&self, vm: &PawnVm, p: i32) -> Result<(EdictId, &str), AmxError> {
        let ent = vm.param(p, 1)?;
        let id = self
            .resolve_edict(ent)
            .filter(|id| id.index > u16::from(self.eng.max_clients()));
        match id.and_then(|id| Some((id, self.eng.ent(id)?))) {
            Some((id, v)) => Ok((id, &v.classname)),
            None => fail(format!("Invalid non-player entity {ent}")),
        }
    }

    /// The bomb; the original takes every thrown grenade for one.
    fn c4(&self, vm: &PawnVm, p: i32) -> Result<EdictId, AmxError> {
        match self.thing(vm, p)? {
            (id, "grenade") => Ok(id),
            (id, class) => fail(format!("Entity {} (\"{class}\") is not C4!", id.index)),
        }
    }

    fn hostage(&self, vm: &PawnVm, p: i32) -> Result<EdictId, AmxError> {
        match self.thing(vm, p)? {
            (id, "hostage_entity" | "monster_scientist") => Ok(id),
            (id, class) => fail(format!(
                "Entity {} (\"{class}\") is not a hostage",
                id.index
            )),
        }
    }

    fn armoury(&self, vm: &PawnVm, p: i32) -> Result<EdictId, AmxError> {
        match self.thing(vm, p)? {
            (id, "armoury_entity") => Ok(id),
            (id, _) => fail(format!("Not an armoury_entity! ({})", id.index)),
        }
    }

    /// A member of an entity, or of the rules for number 0.
    fn data(&self, ent: u16, member: &str) -> Res {
        match self.hooks.ent_data(ent, self.eng, member, 0) {
            Some(value) => Ok(value),
            None => fail(format!("\"{member}\" of entity {ent} cannot be read now")),
        }
    }

    fn set_field(&mut self, ent: u16, member: &str, value: i32) -> Res {
        match self.hooks.set_ent_data(ent, self.eng, member, 0, value) {
            true => Ok(1),
            false => fail(format!(
                "\"{member}\" of entity {ent} cannot be changed now"
            )),
        }
    }

    /// A member of the weapon with this number when it lies in a weapon box.
    pub(crate) fn packed_data(&self, ent: i32, member: &str) -> Option<i32> {
        decode_packed_weapon(ent)?;
        let ent = u16::try_from(ent).ok()?;
        self.hooks.ent_data(ent, self.eng, member, 0)
    }

    /// 1 when there is such a weapon.
    pub(crate) fn set_packed_data(&mut self, ent: i32, member: &str, value: i32) -> i32 {
        let of = decode_packed_weapon(ent).and(u16::try_from(ent).ok());
        i32::from(of.is_some_and(|e| self.hooks.set_ent_data(e, self.eng, member, 0, value)))
    }

    fn set_armoury_type(&mut self, vm: &PawnVm, p: i32) -> Res {
        let id = self.armoury(vm, p)?;
        let (weapon, count) = (vm.param(p, 2)?, vm.param_or(p, 3, -1)?);
        set_armoury(self.eng, self.hooks, id, weapon, count).map_err(AmxError::Native)?;
        Ok(1)
    }

    fn set_zoom(&mut self, vm: &PawnVm, p: i32) -> Res {
        let slot = self.player(vm, p, 1)?;
        let (kind, mode) = (vm.param(p, 2)?, vm.param(p, 3)?);
        match set_zoom(self.eng, self.hooks, slot, kind, mode) {
            Ok(()) => Ok(1),
            Err(why) => fail(why),
        }
    }
}

/// What an `armoury_entity` gives (`CSW_*`) and how many there are of it.
pub fn armoury(
    eng: &EngineApi<'_>,
    hooks: &dyn AmxxCsHooks,
    ent: u16,
) -> Result<(i32, i32), String> {
    let member = |name| match hooks.ent_data(ent, eng, name, 0) {
        Some(value) => Ok(value),
        None => Err(format!("\"{name}\" of entity {ent} cannot be read now")),
    };
    let item = usize::try_from(member("m_iItem")?).ok();
    match item.and_then(|i| ARMOURY_ITEMS.get(i)) {
        Some(&weapon) => Ok((weapon, member("m_iCount")?)),
        None => Err(format!("Unexpected weapon type of {ent}!")),
    }
}

/// `cs_set_armoury_type`: a `count` below 0 leaves the number as it is.
pub fn set_armoury(
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    id: EdictId,
    weapon: i32,
    count: i32,
) -> Result<(), String> {
    let Some(item) = ARMOURY_ITEMS.iter().position(|&w| w == weapon) else {
        return Err(format!("Unsupported weapon type! ({weapon})"));
    };
    let counts = [("m_iCount", count), ("m_iInitialCount", count)];
    let counts = counts.into_iter().filter(|_| count >= 0);
    for (member, value) in [("m_iItem", item as i32)].into_iter().chain(counts) {
        if !hooks.set_ent_data(id.index, eng, member, 0, value) {
            let ent = id.index;
            return Err(format!(
                "\"{member}\" of entity {ent} cannot be changed now"
            ));
        }
    }
    if count >= 0
        && let Some(v) = eng.ent_mut(id)
    {
        v.effects &= !EF_NODRAW;
        if count == 0 {
            v.effects |= EF_NODRAW;
        }
    }
    Ok(())
}

const NO_ZOOM: i32 = 90;

/// `cs_set_user_zoom`: `kind` is a `CS_*_ZOOM`; with a `mode` of 0 the game holds the zoom over
/// shots and reloads.
pub fn set_zoom(
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    slot: u8,
    kind: i32,
    mode: i32,
) -> Result<(), String> {
    let ent = u16::from(slot) + 1;
    let fov = match kind {
        0 | 1 => NO_ZOOM,
        2 => 40,
        // The scout and the automatic sniper rifles do not come as near as the AWP.
        3 => match hooks.get_active_weapon(slot).0 {
            3 | 13 | 24 => 15,
            _ => 10,
        },
        4 => 55,
        _ => return Err(format!("Invalid zoom type {kind}")),
    };
    let held = if mode == 0 && kind != 0 { fov } else { 0 };
    for (member, value) in [("m_Zooming", held), ("m_iFOV", fov)] {
        if !hooks.set_ent_data(ent, eng, member, 0, value) {
            return Err(format!(
                "\"{member}\" of entity {ent} cannot be changed now"
            ));
        }
    }
    Ok(())
}

/// The `CS_*_ZOOM` number of a field of view, as `cs_get_user_zoom` tells it.
pub fn zoom_of(fov: i32) -> i32 {
    match fov {
        40 => 2,
        10 | 15 => 3,
        55 => 4,
        _ => 0,
    }
}

/// `cs_set_user_plant`: gives or takes the right to plant, and the icon of the bomb.
pub fn set_plant(
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    slot: u8,
    plant: bool,
    icon: bool,
) -> bool {
    let ent = u16::from(slot) + 1;
    let done = hooks.set_ent_data(ent, eng, "m_bHasC4", 0, i32::from(plant));
    if done && icon {
        let message: &[u8] = if plant {
            b"\x01c4\0\0\xa0\0"
        } else {
            b"\0c4\0"
        };
        own_message(|| eng.send_raw_usermsg(MsgDest::One(slot), "StatusIcon", message));
    }
    done
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("cs_get_c4_explode_time", |d, vm, p| {
        d.data(d.c4(vm, p)?.index, "m_flC4Blow")
    }),
    ("cs_set_c4_explode_time", |d, vm, p| {
        let ent = d.c4(vm, p)?.index;
        d.set_field(ent, "m_flC4Blow", vm.param(p, 2)?)
    }),
    ("cs_set_user_vip", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        let on = |i| Ok::<_, AmxError>(vm.param_or(p, i, 1)? != 0);
        let (vip, model, scoreboard) = (on(2)?, on(3)?, on(4)?);
        d.hooks.set_user_vip(slot, d.eng, vip, model, scoreboard);
        Ok(1)
    }),
    ("cs_get_user_hostagekills", |d, vm, p| {
        d.get_member(vm, p, "m_iHostagesKilled")
    }),
    ("cs_set_user_hostagekills", |d, vm, p| {
        d.set_member(vm, p, "m_iHostagesKilled", vm.param(p, 2)?)
    }),
    ("cs_get_user_lastactivity", |d, vm, p| {
        d.get_member(vm, p, "m_fLastMovement")
    }),
    ("cs_set_user_lastactivity", |d, vm, p| {
        d.set_member(vm, p, "m_fLastMovement", vm.param(p, 2)?)
    }),
    ("cs_get_user_tked", |d, vm, p| {
        d.get_member(vm, p, "m_bJustKilledTeammate")
    }),
    ("cs_set_user_tked", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        d.set_member(
            vm,
            p,
            "m_bJustKilledTeammate",
            i32::from(vm.param_or(p, 2, 1)? != 0),
        )?;
        let subtract = vm.param_or(p, 3, 1)?;
        if subtract > 0 {
            let frags = d.hooks.get_user_frags(slot, d.eng);
            d.hooks.set_user_frags(slot, d.eng, frags - subtract);
        }
        Ok(1)
    }),
    ("cs_get_user_submodel", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        Ok(d.eng
            .ent(d.eng.client_edict(slot))
            .map_or(0, |v| i32::from(v.body)))
    }),
    ("cs_set_user_submodel", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        let body = vm.param(p, 2)?;
        if let Some(v) = d.eng.ent_mut(d.eng.client_edict(slot)) {
            v.body = body as _;
        }
        Ok(1)
    }),
    ("cs_get_user_mapzones", |d, vm, p| {
        d.get_member(vm, p, "m_signals")
    }),
    ("cs_set_user_plant", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        let plant = vm.param_or(p, 2, 1)? != 0;
        let icon = vm.param_or(p, 3, 1)? != 0;
        set_plant(d.eng, d.hooks, slot, plant, icon);
        Ok(1)
    }),
    ("cs_get_user_zoom", |d, vm, p| {
        Ok(zoom_of(d.get_member(vm, p, "m_iFOV")?))
    }),
    ("cs_set_user_zoom", |d, vm, p| d.set_zoom(vm, p)),
    ("cs_get_user_driving", |d, vm, p| {
        d.get_member(vm, p, "m_iTrain")
    }),
    ("cs_get_user_stationary", |d, vm, p| {
        d.get_member(vm, p, "m_iClientHideHUD")
    }),
    ("cs_get_c4_defusing", |d, vm, p| {
        d.data(d.c4(vm, p)?.index, "m_bStartDefuse")
    }),
    ("cs_set_c4_defusing", |d, vm, p| {
        let ent = d.c4(vm, p)?.index;
        d.set_field(ent, "m_bStartDefuse", i32::from(vm.param(p, 2)? != 0))
    }),
    ("cs_get_hostage_foll", |d, vm, p| {
        // -1: nobody.
        Ok(d.data(d.hostage(vm, p)?.index, "m_hTargetEnt")?.max(0))
    }),
    ("cs_set_hostage_foll", |d, vm, p| {
        let ent = d.hostage(vm, p)?.index;
        let followed = match vm.param_or(p, 2, 0)? {
            0 => -1,
            id if (1..=i32::from(d.eng.max_clients())).contains(&id) => {
                i32::from(d.player(vm, p, 2)?) + 1
            }
            _ => i32::from(d.entity(vm, p, 2)?.index),
        };
        d.set_field(ent, "m_hTargetEnt", followed)
    }),
    ("cs_get_hostage_id", |d, vm, p| {
        d.data(d.hostage(vm, p)?.index, "m_iHostageIndex")
    }),
    ("cs_get_hostage_lastuse", |d, vm, p| {
        d.data(d.hostage(vm, p)?.index, "m_flPathAcquired")
    }),
    ("cs_set_hostage_lastuse", |d, vm, p| {
        let ent = d.hostage(vm, p)?.index;
        d.set_field(ent, "m_flPathAcquired", vm.param(p, 2)?)
    }),
    ("cs_get_hostage_nextuse", |d, vm, p| {
        d.data(d.hostage(vm, p)?.index, "m_flNextChange")
    }),
    ("cs_set_hostage_nextuse", |d, vm, p| {
        let ent = d.hostage(vm, p)?.index;
        d.set_field(ent, "m_flNextChange", vm.param(p, 2)?)
    }),
    ("cs_get_armoury_type", |d, vm, p| {
        let ent = d.armoury(vm, p)?.index;
        let (weapon, count) = armoury(d.eng, d.hooks, ent).map_err(AmxError::Native)?;
        if vm.param_count(p)? >= 2 {
            vm.write_cell(vm.param(p, 2)?, count)?;
        }
        Ok(weapon)
    }),
    ("cs_set_armoury_type", |d, vm, p| d.set_armoury_type(vm, p)),
    ("cs_get_weaponbox_item", |d, vm, p| {
        let ent = match d.thing(vm, p)? {
            (id, "weaponbox") => id.index,
            (id, _) => return fail(format!("Not a weaponbox entity! ({})", id.index)),
        };
        // Fails when the box cannot be asked now.
        d.data(ent, "m_bIsBomb")?;
        let packed = encode_packed_weapon(ent);
        Ok(d.packed_data(packed, "m_iId").map_or(0, |_| packed))
    }),
    ("cs_get_no_knives", |d, _, _| d.data(0, "NoKnivesMode")),
    ("cs_set_no_knives", |d, vm, p| {
        let off = vm.param_or(p, 1, 0)? != 0;
        d.set_field(0, "NoKnivesMode", i32::from(off))
    }),
    ("cs_get_weapon_info", |d, vm, p| {
        let (weapon, kind) = (vm.param(p, 1)?, vm.param(p, 2)?);
        let known = u8::try_from(weapon).ok().filter(|w| (1..=30).contains(w));
        let Some(info) = known.and_then(|w| d.hooks.weapon_info(w)) else {
            return fail(format!("Invalid weapon id: {weapon}"));
        };
        match usize::try_from(kind).ok().and_then(|k| info.get(k)) {
            Some(&value) => Ok(value),
            None => fail(format!("Invalid info type: {kind}")),
        }
    }),
];
