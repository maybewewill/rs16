//! Ham hooks on the functions the game calls: the values of a call go to the hooks of the plugins,
//! and what they changed goes back to the game.

use cs_amxx::ham::{HamAnswer, HamCall, HamValue};
use cs_amxx::{AmxxCsHooks, AmxxRuntime, HAM_SUPERCEDE, HamFunction};
use cs_engine::{EdictId, EngineApi};
use cs_game::entity::{EntityUse, UseType};
use cs_game::mod_hooks::CallValues;
use cs_mod_api::{HookPhase, PlayerKilledCtx, PlayerTakeDamageCtx};
use glam::Vec3;

use super::resolve_edict;

/// The AMX Mod X side of one call.
pub(super) struct Ham<'a, 'e> {
    pub amxx: &'a mut AmxxRuntime,
    pub eng: &'a mut EngineApi<'e>,
    pub hooks: &'a mut dyn AmxxCsHooks,
}

/// The number of an entity; nobody is the world.
pub(super) fn number(id: Option<EdictId>) -> i32 {
    id.map_or(0, |id| i32::from(id.index))
}

fn entity(id: Option<EdictId>) -> HamValue {
    HamValue::Entity(number(id))
}

/// The entity that parameter `at` names now; `old` was given.
fn named(
    eng: &EngineApi<'_>,
    answer: &HamAnswer,
    at: usize,
    old: Option<EdictId>,
) -> Option<EdictId> {
    let new = answer.number(at);
    if new == number(old) {
        return old;
    }
    let index = u16::try_from(new).ok().filter(|index| *index > 0)?;
    resolve_edict(eng, index)
}

impl Ham<'_, '_> {
    fn ask(
        &mut self,
        function: HamFunction,
        classname: &str,
        args: Vec<HamValue>,
        phase: HookPhase,
        call: &mut CallValues,
    ) -> HamAnswer {
        let mut ham = HamCall::new(function, classname, args);
        ham.trace = call.trace;
        if phase == HookPhase::Post {
            ham = ham.returned(call.returned.unwrap_or(0));
        }
        let answer = self.amxx.ham_call(self.eng, self.hooks, ham);
        call.result = answer.result.or(call.result);
        call.trace = answer.trace.or(call.trace);
        answer
    }

    /// `Ham_TakeDamage`. Whether a hook changed something.
    pub(super) fn take_damage(
        &mut self,
        phase: HookPhase,
        ctx: &mut PlayerTakeDamageCtx,
        call: &mut CallValues,
    ) -> (i32, bool) {
        let args = vec![
            HamValue::Entity(i32::from(ctx.victim) + 1),
            entity(call.inflictor),
            entity(call.attacker),
            HamValue::Float(ctx.damage),
            HamValue::Int(ctx.damage_bits as i32),
        ];
        let before = args.clone();
        let answer = self.ask(HamFunction::TakeDamage, "player", args, phase, call);
        if phase == HookPhase::Pre && answer.args != before {
            call.inflictor = named(self.eng, &answer, 1, call.inflictor);
            call.attacker = named(self.eng, &answer, 2, call.attacker);
            if let Some(HamValue::Float(damage)) = answer.args.get(3) {
                ctx.damage = damage.max(0.0);
            }
            ctx.damage_bits = answer.number(4) as u32;
        }
        (answer.status, answer.args != before)
    }

    /// `Ham_TraceAttack`.
    pub(super) fn trace_attack(
        &mut self,
        phase: HookPhase,
        victim: u8,
        (damage, dir, bits): (&mut f32, &mut Vec3, &mut u32),
        call: &mut CallValues,
    ) -> i32 {
        let args = vec![
            HamValue::Entity(i32::from(victim) + 1),
            entity(call.attacker),
            HamValue::Float(*damage),
            HamValue::Vector(*dir),
            HamValue::Trace(0),
            HamValue::Int(*bits as i32),
        ];
        let answer = self.ask(HamFunction::TraceAttack, "player", args, phase, call);
        if phase == HookPhase::Pre {
            call.attacker = named(self.eng, &answer, 1, call.attacker);
            if let [_, _, HamValue::Float(d), HamValue::Vector(v), ..] = answer.args[..] {
                (*damage, *dir) = (d.max(0.0), v);
                *bits = answer.number(5) as u32;
            }
        }
        answer.status
    }

    /// `Ham_Killed`.
    pub(super) fn killed(
        &mut self,
        phase: HookPhase,
        ctx: &PlayerKilledCtx,
        call: &mut CallValues,
    ) -> i32 {
        let args = vec![
            HamValue::Entity(i32::from(ctx.victim) + 1),
            entity(call.attacker),
            HamValue::Int(call.gib),
        ];
        let answer = self.ask(HamFunction::Killed, "player", args, phase, call);
        if phase == HookPhase::Pre {
            call.attacker = named(self.eng, &answer, 1, call.attacker);
            call.gib = answer.number(2);
        }
        answer.status
    }

    /// `Ham_Item_Deploy`.
    pub(super) fn deploy(
        &mut self,
        phase: HookPhase,
        weapon: u16,
        classname: &str,
        call: &mut CallValues,
    ) -> i32 {
        let args = vec![HamValue::Entity(i32::from(weapon))];
        self.ask(HamFunction::ItemDeploy, classname, args, phase, call)
            .status
    }

    /// `Ham_Item_AttachToPlayer` and `Ham_Item_AddToPlayer`; `player` is who gets the weapon.
    pub(super) fn attach(
        &mut self,
        phase: HookPhase,
        weapon: u16,
        classname: &str,
        player: &mut u8,
    ) -> i32 {
        let mut status = 0;
        for function in [
            HamFunction::ItemAttachToPlayer,
            HamFunction::ItemAddToPlayer,
        ] {
            let args = vec![
                HamValue::Entity(i32::from(weapon)),
                HamValue::Entity(i32::from(*player) + 1),
            ];
            let mut call = CallValues {
                returned: Some(1),
                ..CallValues::default()
            };
            let answer = self.ask(function, classname, args, phase, &mut call);
            status = status.max(answer.status);
            let slot = u8::try_from(answer.number(1) - 1).ok();
            if phase == HookPhase::Pre
                && let Some(slot) = slot.filter(|s| *s < self.eng.max_clients())
            {
                *player = slot;
            }
            if phase == HookPhase::Pre && status >= HAM_SUPERCEDE {
                break;
            }
        }
        status
    }

    /// `Ham_Weapon_SendWeaponAnim` and `Ham_CS_Weapon_SendWeaponAnim`.
    pub(super) fn send_weapon_anim(
        &mut self,
        phase: HookPhase,
        weapon: u16,
        classname: &str,
        call: &mut CallValues,
    ) -> i32 {
        let mut status = 0;
        for function in [
            HamFunction::WeaponSendWeaponAnim,
            HamFunction::CsWeaponSendWeaponAnim,
        ] {
            let mut args = vec![
                HamValue::Entity(i32::from(weapon)),
                HamValue::Int(call.anim),
                HamValue::Int(i32::from(call.skiplocal)),
            ];
            if function == HamFunction::WeaponSendWeaponAnim {
                args.push(HamValue::Int(0));
            }
            let answer = self.ask(function, classname, args, phase, call);
            status = status.max(answer.status);
            if phase == HookPhase::Pre {
                call.anim = answer.number(1);
                call.skiplocal = answer.number(2) != 0;
                if status >= HAM_SUPERCEDE {
                    break;
                }
            }
        }
        status
    }

    /// `Ham_Use`.
    pub(super) fn use_(&mut self, phase: HookPhase, used: &mut EntityUse) -> i32 {
        let class = self.eng.ent(used.entity).map(|v| v.classname.clone());
        let args = vec![
            entity(Some(used.entity)),
            entity(used.activator),
            entity(used.caller),
            HamValue::Int(used.use_type as i32),
            HamValue::Float(used.value),
        ];
        let call = &mut CallValues::default();
        let class = class.unwrap_or_default();
        let answer = self.ask(HamFunction::Use, &class, args, phase, call);
        if phase == HookPhase::Pre {
            used.activator = named(self.eng, &answer, 1, used.activator);
            used.caller = named(self.eng, &answer, 2, used.caller);
            used.use_type = UseType::from_i32(answer.number(3));
            if let Some(HamValue::Float(value)) = answer.args.get(4) {
                used.value = *value;
            }
        }
        answer.status
    }

    /// `Ham_Touch` and `Ham_Blocked`: the result and the other entity.
    pub(super) fn meet(
        &mut self,
        function: HamFunction,
        phase: HookPhase,
        id: EdictId,
        classname: &str,
        other: EdictId,
    ) -> (i32, EdictId) {
        let args = vec![entity(Some(id)), entity(Some(other))];
        let call = &mut CallValues::default();
        let answer = self.ask(function, classname, args, phase, call);
        let new = u16::try_from(answer.number(1)).ok();
        let new = new.and_then(|index| resolve_edict(self.eng, index));
        (answer.status, new.unwrap_or(other))
    }
}
