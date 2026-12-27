//! The fields of events that a hook may change. The game takes nothing else from a hook, so a
//! value for any other field is refused where it is written.

use cs_mod_api::HookId;
use cs_mod_api::HookPhase::{self, Post, Pre};

use crate::error::PyError;
use crate::value::{HeapObj, NativeObjKind, ObjId, PyVal};
use crate::vm::PyVm;

/// What a field takes. The server has one place for a whole number, one for a number and one for a
/// text in each event, see [`crate::value::PyEventObj`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Takes {
    Float,
    /// A whole number, 0 at least and this at most.
    Int(i32),
    YesNo,
    Text,
    /// An entity, or its index.
    Entity,
}

type Field = (HookId, &'static [HookPhase], &'static str, Takes);

const WRITABLE: &[Field] = &[
    (
        HookId::AddToFullPack,
        &[Pre, Post],
        "included",
        Takes::YesNo,
    ),
    (HookId::CanBuyItem, &[Pre], "price", Takes::Int(i32::MAX)),
    (HookId::EntityTakeDamage, &[Pre], "damage", Takes::Float),
    (
        HookId::GetWeaponData,
        &[Pre, Post],
        "has_data",
        Takes::YesNo,
    ),
    (HookId::PlayerSay, &[Pre], "message", Takes::Text),
    (HookId::PlayerTakeDamage, &[Pre], "damage", Takes::Float),
    (HookId::PlayerTraceAttack, &[Pre], "damage", Takes::Float),
    (HookId::PlayerTraceAttack, &[Pre], "hitgroup", Takes::Int(8)),
    (
        HookId::PlayersShouldCollide,
        &[Pre],
        "should_collide",
        Takes::YesNo,
    ),
    (HookId::SpawnPoint, &[Pre], "spot", Takes::Entity),
    (HookId::UpdateClientData, &[Pre, Post], "fov", Takes::Float),
    (
        HookId::UpdateClientData,
        &[Pre, Post],
        "viewmodel",
        Takes::Int(i32::MAX),
    ),
];

/// `ev.name = value` in a hook.
pub(crate) fn set_field(
    vm: &mut PyVm,
    event: ObjId,
    (hook, phase): (HookId, HookPhase),
    name: &str,
    value: PyVal,
) -> Result<(), PyError> {
    let field = WRITABLE.iter().find(|f| f.0 == hook && f.2 == name);
    let Some((_, _, _, takes)) = field.filter(|f| f.1.contains(&phase)) else {
        let why = why_not(hook, phase, name, field.is_some());
        return Err(vm.runtime_err("AttributeError", why));
    };
    let wrong = |vm: &PyVm, what: &str| {
        let got = vm.val_to_str(&value);
        vm.runtime_err("TypeError", format!("ev.{name} is {what}, not {got}"))
    };
    let (mut int, mut float, mut text) = (None, None, None);
    let shown = match takes {
        Takes::Float => {
            let number = value.as_float().filter(|x| x.is_finite());
            let number = number.ok_or_else(|| wrong(vm, "a number"))?;
            float = Some(number as f32);
            PyVal::Float(number)
        }
        Takes::Int(most) => {
            let number = value.as_int();
            let number = number.ok_or_else(|| wrong(vm, "a whole number"))?;
            let fits = i32::try_from(number)
                .ok()
                .filter(|n| (0..=*most).contains(n));
            let number = fits.ok_or_else(|| {
                let why = format!("ev.{name} is a number from 0 to {most}, not {number}");
                vm.runtime_err("ValueError", why)
            })?;
            int = Some(number);
            PyVal::Int(number.into())
        }
        Takes::YesNo => {
            let yes = vm.is_truthy(&value);
            int = Some(yes.into());
            PyVal::Bool(yes)
        }
        Takes::Text => {
            let words = vm.val_to_str(&value);
            text = Some(words.clone());
            PyVal::Str(words)
        }
        Takes::Entity => {
            let index = match &value {
                PyVal::Handle(id) => match vm.heap.get(*id) {
                    // The low half of the handle is the index.
                    Some(HeapObj::Native(NativeObjKind::Entity(handle))) => Some(handle & 0xffff),
                    _ => None,
                },
                other => other.as_int().filter(|n| (1..=0xffff).contains(n)),
            };
            let index = index.ok_or_else(|| wrong(vm, "an entity"))?;
            int = Some(index as i32);
            value
        }
    };
    if let Some(HeapObj::Native(NativeObjKind::Event(ev))) = vm.heap.get_mut(event) {
        ev.fields.insert(name.to_string(), shown);
        ev.new_int = int.or(ev.new_int);
        ev.new_float = float.or(ev.new_float);
        ev.new_text = text.or(ev.new_text.take());
    }
    Ok(())
}

fn why_not(hook: HookId, phase: HookPhase, name: &str, other_phase: bool) -> String {
    let hook_name = hook.as_name();
    if other_phase {
        return format!("ev.{name} of {hook_name} can be changed in the phase \"pre\" only");
    }
    let mut can = WRITABLE
        .iter()
        .filter(|f| f.0 == hook && f.1.contains(&phase));
    let can: Vec<_> = can.by_ref().map(|f| format!("ev.{}", f.2)).collect();
    let instead = match (hook, name) {
        (HookId::PlayerTakeDamage, "hitgroup") => {
            "; the hit group already counted, change it in player_trace_attack".to_string()
        }
        _ if can.is_empty() => String::new(),
        _ => format!("; a hook can change {}", can.join(" and ")),
    };
    format!("ev.{name} of {hook_name} cannot be changed{instead}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two fields with one place on the server would overwrite each other.
    #[test]
    fn an_event_has_one_field_of_a_kind() {
        let place = |takes: Takes| match takes {
            Takes::Float => "float",
            Takes::Text => "text",
            Takes::Int(_) | Takes::YesNo | Takes::Entity => "int",
        };
        for (at, a) in WRITABLE.iter().enumerate() {
            for b in &WRITABLE[at + 1..] {
                assert!(
                    a.0 != b.0 || place(a.3) != place(b.3),
                    "{}: {} and {}",
                    a.0.as_name(),
                    a.2,
                    b.2
                );
            }
            assert!(a.1.iter().all(|phase| a.0.is_called(*phase)), "{}", a.2);
        }
    }
}
