//! `register_event`: plugins react to messages the server sends.

use crate::messages::AmxxMsgArg;
use cs_proto48::usermsg::UserMsgRegistry;

use crate::natives::AmxxNativeDispatch;
use crate::natives_modules::parse_amxx_flags;
use crate::strings::{strtof, strtol};
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

const GLOBAL: i32 = 1;
const SINGLE: i32 = 1 << 1;
const ONCE: i32 = 1 << 2;
const DEAD: i32 = 1 << 3;
const ALIVE: i32 = 1 << 4;
const HUMAN: i32 = 1 << 5;
const BOT: i32 = 1 << 6;

/// Names that are no messages; AMXX gives them numbers of their own.
const PSEUDO: [&str; 2] = ["CS_DeathMsg", "CS_WeapPickup"];

/// `"2!4"`: number of the argument, comparison, value.
#[derive(Debug, Clone, PartialEq)]
struct Condition {
    arg: usize,
    op: u8,
    value: String,
}

#[derive(Debug, Clone)]
pub(crate) struct EventHook {
    plugin: usize,
    pub(crate) event: String,
    callback: String,
    flags: i32,
    conditions: Vec<Condition>,
    pub(crate) enabled: bool,
    /// Server time of the last call, for the flag "once".
    last: Option<f64>,
}

/// The client a message goes to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Receiver {
    pub(crate) alive: bool,
    pub(crate) bot: bool,
}

fn condition(text: &str) -> Option<Condition> {
    let at = text.bytes().position(|b| !b.is_ascii_digit())?;
    Some(Condition {
        arg: text[..at].parse().unwrap_or(0),
        op: text.as_bytes()[at],
        value: text.get(at + 1..).filter(|v| !v.is_empty())?.to_string(),
    })
}

fn compare<T: PartialOrd>(op: u8, a: T, b: T) -> bool {
    match op {
        b'=' => a == b,
        b'!' => a != b,
        b'<' => a < b,
        b'>' => a > b,
        _ => false,
    }
}

impl Condition {
    fn holds(&self, arg: &AmxxMsgArg) -> bool {
        match arg {
            AmxxMsgArg::Str(s) => match self.op {
                b'=' => *s == self.value,
                b'!' => *s != self.value,
                b'&' => s.contains(&self.value),
                _ => false,
            },
            AmxxMsgArg::Angle(f) | AmxxMsgArg::Coord(f) => {
                compare(self.op, *f, strtof(self.value.as_bytes()).0)
            }
            _ => {
                let (a, b) = (arg.as_int(), strtol(self.value.as_bytes(), 10).0);
                if self.op == b'&' {
                    a & b != 0
                } else {
                    compare(self.op, a, b)
                }
            }
        }
    }
}

impl EventHook {
    /// One holding condition is enough for an argument, and one the message does not have is
    /// not looked at.
    fn fits(&self, to: Option<Receiver>, args: &[AmxxMsgArg]) -> bool {
        // Neither of a pair means both.
        let either = |yes: bool, a: i32, b: i32| match self.flags & (a | b) {
            0 => true,
            set => set & (if yes { a } else { b }) != 0,
        };
        let receiver = match to {
            Some(r) => {
                self.flags & SINGLE != 0
                    && either(r.alive, ALIVE, DEAD)
                    && either(r.bot, BOT, HUMAN)
            }
            None => self.flags & GLOBAL != 0,
        };
        self.enabled
            && receiver
            && args.iter().enumerate().all(|(i, arg)| {
                let mut of_arg = self.conditions.iter().filter(|c| c.arg == i + 1).peekable();
                of_arg.peek().is_none() || of_arg.any(|c| c.holds(arg))
            })
    }
}

/// The functions to call for a message.
pub(crate) fn callbacks(
    hooks: &mut [EventHook],
    now: f64,
    event: &str,
    to: Option<Receiver>,
    args: &[AmxxMsgArg],
) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for h in hooks.iter_mut().filter(|h| h.event == event) {
        if h.fits(to, args) && !(h.flags & ONCE != 0 && h.last == Some(now)) {
            h.last = Some(now);
            out.push((h.plugin, h.callback.clone()));
        }
    }
    out
}

fn register(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &PawnVm,
    p: i32,
    flags: i32,
) -> Result<i32, AmxError> {
    let mut event = vm.param_string(p, 1)?;
    // A number stands for the message itself, the engine's own ones included.
    let number = strtol(event.as_bytes(), 10).0;
    if number != 0 {
        let name = u8::try_from(number)
            .ok()
            .and_then(|n| d.eng.usermsg_registry().get_by_id(n));
        event = name.map_or_else(|| number.to_string(), |d| d.name.clone());
    }
    let known = number != 0
        || d.eng.usermsg_registry().id_for_name(&event).is_some()
        || UserMsgRegistry::cs16_default()
            .id_for_name(&event)
            .is_some()
        || PSEUDO.contains(&event.as_str());
    if !known {
        let plugin = &d.state.plugin_metas[d.plugin_idx].file_name;
        let text = format!("Invalid event (name \"{event}\") (plugin \"{plugin}\")");
        return Err(AmxError::Native(text));
    }
    let callback = vm.param_string(p, 2)?;
    d.need_public(vm, &callback)?;
    let mut conditions = Vec::new();
    for i in 4..=vm.param_count(p)? {
        conditions.extend(condition(&vm.param_string(p, i)?));
    }
    d.state.events.push(EventHook {
        plugin: d.plugin_idx,
        event,
        callback,
        flags,
        conditions,
        enabled: true,
        last: None,
    });
    Ok(d.state.events.len() as i32)
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("register_event", |d, vm, p| {
        let flags = parse_amxx_flags(&vm.param_string(p, 3)?);
        register(d, vm, p, flags)
    }),
    ("register_event_ex", |d, vm, p| {
        let flags = vm.param(p, 3)?;
        register(d, vm, p, flags)
    }),
];

fn switch(hooks: &mut [EventHook], handle: i32, on: bool) -> Result<i32, AmxError> {
    let i = usize::try_from(handle.wrapping_sub(1)).unwrap_or(usize::MAX);
    match hooks.get_mut(i) {
        Some(h) => {
            h.enabled = on;
            Ok(1)
        }
        None => Err(AmxError::Native(format!("Invalid event handle {handle}"))),
    }
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("enable_event", |s, vm, p| {
        switch(&mut s.events, vm.param(p, 1)?, true)
    }),
    ("disable_event", |s, vm, p| {
        switch(&mut s.events, vm.param(p, 1)?, false)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(flags: &str, conditions: &[&str]) -> EventHook {
        EventHook {
            plugin: 0,
            event: "X".into(),
            callback: "f".into(),
            flags: parse_amxx_flags(flags),
            conditions: conditions.iter().filter_map(|c| condition(c)).collect(),
            enabled: true,
            last: None,
        }
    }

    const ALIVE_MAN: Option<Receiver> = Some(Receiver {
        alive: true,
        bot: false,
    });
    const DEAD_BOT: Option<Receiver> = Some(Receiver {
        alive: false,
        bot: true,
    });

    #[test]
    fn flags_choose_the_receivers() {
        for (flags, all, man, bot) in [
            ("a", true, false, false),
            ("b", false, true, true),
            ("ab", true, true, true),
            ("be", false, true, false),
            ("bd", false, false, true),
            ("bde", false, true, true),
            ("bf", false, true, false),
            ("bg", false, false, true),
            ("e", false, false, false),
        ] {
            let h = hook(flags, &[]);
            let got = [None, ALIVE_MAN, DEAD_BOT].map(|to| h.fits(to, &[]));
            assert_eq!(got, [all, man, bot], "{flags}");
        }
    }

    #[test]
    fn conditions_of_one_argument_are_alternatives() {
        let args = [
            AmxxMsgArg::Byte(4),
            AmxxMsgArg::Str("#Buy_x".into()),
            AmxxMsgArg::Coord(1.5),
        ];
        for (conditions, fits) in [
            (&["1=4"][..], true),
            (&["1=3", "1=4"], true),
            (&["1=3", "1=5"], false),
            (&["1=4", "2=no"], false),
            (&["1&6", "2&Buy", "3>1.2"], true),
            (&["1!4"], false),
            (&["2!Buy"], true),
            (&["9=1"], true),
        ] {
            assert_eq!(
                hook("a", conditions).fits(None, &args),
                fits,
                "{conditions:?}"
            );
        }
    }

    #[test]
    fn once_is_one_call_in_a_frame() {
        let mut hooks = [hook("bc", &[]), hook("b", &[])];
        let mut calls = |now| callbacks(&mut hooks, now, "X", ALIVE_MAN, &[]).len();
        assert_eq!([calls(1.0), calls(1.0), calls(2.0)], [2, 1, 2]);
    }
}
