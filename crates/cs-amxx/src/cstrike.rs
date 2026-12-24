//! `cstrike.inc`: what is one member of the player.

use cs_engine::MsgDest;

use crate::messages::own_message;
use crate::natives::AmxxNativeDispatch;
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

impl AmxxNativeDispatch<'_, '_> {
    /// A planted bomb.
    fn c4(&self, vm: &PawnVm, p: i32) -> Result<u16, AmxError> {
        let ent = vm.param(p, 1)?;
        let id = self
            .resolve_edict(ent)
            .filter(|id| id.index > u16::from(self.eng.max_clients()));
        let Some((id, v)) = id.and_then(|id| Some((id, self.eng.ent(id)?))) else {
            return Err(AmxError::Native(format!("Invalid non-player entity {ent}")));
        };
        match self.hooks.ent_data(id.index, self.eng, "m_bIsC4", 0) {
            Some(1) => Ok(id.index),
            _ => Err(AmxError::Native(format!(
                "Entity {ent} (\"{}\") is not C4!",
                v.classname
            ))),
        }
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("cs_get_c4_explode_time", |d, vm, p| {
        let ent = d.c4(vm, p)?;
        let time = d.hooks.ent_data(ent, d.eng, "m_flC4Blow", 0);
        Ok(time.unwrap_or(0))
    }),
    ("cs_set_c4_explode_time", |d, vm, p| {
        let ent = d.c4(vm, p)?;
        let time = vm.param(p, 2)?;
        let set = d.hooks.set_ent_data(ent, d.eng, "m_flC4Blow", 0, time);
        Ok(i32::from(set))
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
        d.set_member(vm, p, "m_bHasC4", i32::from(plant))?;
        if vm.param_or(p, 3, 1)? != 0 {
            let icon: &[u8] = if plant {
                b"\x01c4\0\0\xa0\0"
            } else {
                b"\0c4\0"
            };
            own_message(|| {
                d.eng
                    .send_raw_usermsg(MsgDest::One(slot), "StatusIcon", icon)
            });
        }
        Ok(1)
    }),
    ("cs_get_user_zoom", |d, vm, p| {
        Ok(match d.get_member(vm, p, "m_iFOV")? {
            40 => 2,
            10 | 15 => 3,
            55 => 4,
            _ => 0,
        })
    }),
];
