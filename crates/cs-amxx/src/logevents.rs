//! `register_logevent`: plugins react to the lines the game writes to the server log.

use crate::natives::{AmxxHostState, AmxxNativeDispatch};
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

const MAX_ARGS: usize = 13;
const MAX_ARG: usize = 127;

#[derive(Debug, Clone)]
struct Condition {
    arg: usize,
    equal: bool,
    text: Vec<u8>,
}

#[derive(Debug, Clone)]
struct LogEvent {
    plugin: usize,
    callback: String,
    args: usize,
    conditions: Vec<Condition>,
    enabled: bool,
}

/// The registered events and the line that is handled now.
#[derive(Debug, Default)]
pub(crate) struct LogEvents {
    events: Vec<LogEvent>,
    line: Vec<u8>,
    args: Vec<Vec<u8>>,
}

impl LogEvents {
    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// The parts of a line of the server log: `World triggered "Round_Start"` has two.
pub fn log_parts(line: &str) -> Vec<String> {
    let parts = split(line.trim_end_matches('\n').as_bytes());
    let text = |part: Vec<u8>| String::from_utf8_lossy(&part).into_owned();
    parts.into_iter().map(text).collect()
}

/// Splits a line at its quotes and brackets: `World triggered "Round_Start"` has two arguments.
pub(crate) fn split(line: &[u8]) -> Vec<Vec<u8>> {
    let mut args = Vec::new();
    let mut rest = line;
    while let Some(&first) = rest.first() {
        if args.len() == MAX_ARGS {
            break;
        }
        let close = match first {
            b'"' => Some(b'"'),
            b'(' => Some(b')'),
            _ => None,
        };
        let (mut arg, after) = match close {
            Some(close) => {
                let inner = &rest[1..];
                let end = inner
                    .iter()
                    .position(|&c| c == close)
                    .unwrap_or(inner.len());
                // The space behind the closing one goes with it.
                (&inner[..end], inner.get(end + 2..).unwrap_or(&[]))
            }
            None => {
                let end = rest
                    .iter()
                    .position(|c| b"\"(".contains(c))
                    .unwrap_or(rest.len());
                let arg = &rest[..end];
                (arg.strip_suffix(b" ").unwrap_or(arg), &rest[end..])
            }
        };
        arg = &arg[..arg.len().min(MAX_ARG)];
        args.push(arg.to_vec());
        rest = after;
    }
    args
}

impl LogEvent {
    /// Of the conditions about the same argument one is enough.
    fn fits(&self, args: &[Vec<u8>]) -> bool {
        let holds = |c: &Condition| {
            let arg = args.get(c.arg).map_or(&b""[..], Vec::as_slice);
            if c.equal {
                arg == c.text
            } else {
                c.text.is_empty() || arg.windows(c.text.len()).any(|w| w == c.text)
            }
        };
        let of = |arg| self.conditions.iter().filter(move |c| c.arg == arg);
        self.enabled
            && self.args == args.len()
            && self.conditions.iter().all(|c| of(c.arg).any(holds))
    }
}

impl AmxxNativeDispatch<'_, '_> {
    /// The game logged a line.
    pub(crate) fn log_line(&mut self, vm: &mut PawnVm, line: &str) {
        let line = line.trim_end_matches('\n').as_bytes();
        let args = split(line);
        let events = self.state.log_events.events.iter();
        let fit: Vec<_> = events
            .filter(|e| e.fits(&args))
            .map(|e| (e.plugin, e.callback.clone()))
            .collect();
        let log = &mut self.state.log_events;
        let before = (
            std::mem::replace(&mut log.line, line.to_vec()),
            std::mem::replace(&mut log.args, args),
        );
        for (plugin, callback) in fit {
            self.call_public(vm, plugin, &callback, &mut []);
        }
        for i in 0..self.peers.len() {
            let handled = self.call_public(vm, i, "plugin_log", &mut []);
            if handled.is_some_and(|r| r > 0) {
                break;
            }
        }
        (self.state.log_events.line, self.state.log_events.args) = before;
    }
}

fn condition(text: &[u8]) -> Option<Condition> {
    let at = text.iter().position(|c| b"=&".contains(c))?;
    let arg = std::str::from_utf8(&text[..at]).ok()?.trim().parse().ok()?;
    Some(Condition {
        arg,
        equal: text[at] == b'=',
        text: text[at + 1..].to_vec(),
    })
}

fn switch(s: &mut AmxxHostState, vm: &PawnVm, p: i32, on: bool) -> Result<i32, AmxError> {
    let handle = vm.param(p, 1)?;
    let i = usize::try_from(handle.wrapping_sub(1)).unwrap_or(usize::MAX);
    match s.log_events.events.get_mut(i) {
        Some(e) => {
            e.enabled = on;
            Ok(1)
        }
        None => Err(AmxError::Native(format!(
            "Invalid log event handle: {handle}"
        ))),
    }
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[("register_logevent", |d, vm, p| {
    let callback = vm.param_string(p, 1)?;
    if vm.find_public(&callback).is_none() {
        return Err(AmxError::Native(format!(
            "Function \"{callback}\" was not found"
        )));
    }
    let mut conditions = Vec::new();
    for i in 3..=vm.param_count(p)? {
        conditions.extend(condition(&vm.param_bytes(p, i)?));
    }
    d.state.log_events.events.push(LogEvent {
        plugin: d.plugin_idx,
        callback,
        args: vm.param(p, 2)?.max(0) as usize,
        conditions,
        enabled: true,
    });
    Ok(d.state.log_events.events.len() as i32)
})];

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("enable_logevent", |s, vm, p| switch(s, vm, p, true)),
    ("disable_logevent", |s, vm, p| switch(s, vm, p, false)),
    ("read_logargc", |s, _, _| Ok(s.log_events.args.len() as i32)),
    ("read_logargv", |s, vm, p| {
        let i = usize::try_from(vm.param(p, 1)?).unwrap_or(usize::MAX);
        let arg = s.log_events.args.get(i).map_or(&b""[..], Vec::as_slice);
        crate::players::put(vm, p, 2, arg)
    }),
    ("read_logdata", |s, vm, p| {
        crate::players::put(vm, p, 1, &s.log_events.line)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_split_at_quotes_and_brackets() {
        let text = |l: &str| -> Vec<String> {
            let args = split(l.as_bytes());
            args.iter()
                .map(|a| String::from_utf8_lossy(a).into_owned())
                .collect()
        };
        assert_eq!(
            text("World triggered \"Round_Start\""),
            ["World triggered", "Round_Start"]
        );
        assert_eq!(
            text("Team \"CT\" triggered \"CTs_Win\" (CT \"1\") (T \"0\")"),
            ["Team", "CT", "triggered", "CTs_Win", "CT \"1\"", "T \"0\""]
        );
        assert_eq!(text("a\"b"), ["a", "b"]);
        assert_eq!(text(&"\"x\" ".repeat(50)).len(), MAX_ARGS);
    }

    #[test]
    fn conditions_choose_the_lines() {
        let event = |args, texts: &[&str]| LogEvent {
            plugin: 0,
            callback: String::new(),
            args,
            conditions: texts
                .iter()
                .filter_map(|t| condition(t.as_bytes()))
                .collect(),
            enabled: true,
        };
        let line = split(b"World triggered \"Round_Start\"");
        assert!(event(2, &["0=World triggered", "1=Round_Start"]).fits(&line));
        assert!(event(2, &["1&Round"]).fits(&line));
        assert!(!event(2, &["1=Round"]).fits(&line));
        assert!(!event(3, &[]).fits(&line));
    }
}
