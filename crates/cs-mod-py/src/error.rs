//! Error types and Python-formatted tracebacks for `cs-mod-py`.

use std::fmt;
use std::sync::Arc;

use cs_mod_host::RuntimeError;

use crate::value::PyVal;

/// The name of a function in a traceback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuncName(pub Arc<str>);

impl FuncName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for FuncName {
    fn from(name: &str) -> Self {
        Self(name.into())
    }
}

impl From<String> for FuncName {
    fn from(name: String) -> Self {
        Self(name.into())
    }
}

impl PartialEq<str> for FuncName {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for FuncName {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl fmt::Display for FuncName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One stack frame recorded during Python execution for `ModFaultDump` diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallFrame {
    pub file: Arc<str>,
    pub func_name: FuncName,
    pub line: usize,
}

impl CallFrame {
    /// Stands for `count` calls that a very deep traceback leaves out.
    pub fn left_out(count: usize) -> Self {
        Self {
            file: "".into(),
            func_name: "...".into(),
            line: count,
        }
    }

    fn is_left_out(&self) -> bool {
        self.func_name == "..." && self.file.is_empty()
    }
}

/// The exception as an object, once there is one. It does not count in comparisons.
#[derive(Debug, Clone, Default)]
pub struct Raised(pub Option<PyVal>);

impl PartialEq for Raised {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Raised {}

/// Errors produced while lexing, parsing, or executing a Python plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PyError {
    Syntax {
        file: String,
        line: usize,
        col: usize,
        message: String,
    },
    OutOfFuel {
        budget: u64,
        /// The most milliseconds of the call, if it is the time that has run out.
        time: Option<u64>,
        frames: Vec<CallFrame>,
    },
    MemoryLimit {
        limit: usize,
        frames: Vec<CallFrame>,
    },
    Runtime {
        kind: String,
        message: String,
        frames: Vec<CallFrame>,
        value: Raised,
    },
}

impl PyError {
    pub fn syntax(
        file: impl Into<String>,
        line: usize,
        col: usize,
        msg: impl Into<String>,
    ) -> Self {
        Self::Syntax {
            file: file.into(),
            line,
            col,
            message: msg.into(),
        }
    }

    pub fn runtime(
        kind: impl Into<String>,
        message: impl Into<String>,
        frames: Vec<CallFrame>,
    ) -> Self {
        Self::Runtime {
            kind: kind.into(),
            message: message.into(),
            frames,
            value: Raised(None),
        }
    }

    pub fn is_out_of_fuel(&self) -> bool {
        matches!(self, Self::OutOfFuel { .. })
    }

    pub fn exception_kind(&self) -> &str {
        match self {
            Self::Syntax { .. } => "SyntaxError",
            Self::OutOfFuel { .. } => "OutOfFuel",
            Self::MemoryLimit { .. } => "MemoryError",
            Self::Runtime { kind, .. } => kind.as_str(),
        }
    }

    pub fn message_text(&self) -> String {
        match self {
            Self::Syntax { message, .. } => message.clone(),
            Self::OutOfFuel {
                time: Some(time), ..
            } => format!(
                "this call took longer than {} seconds, and all players waited for it",
                *time as f64 / 1000.0
            ),
            Self::OutOfFuel { budget, .. } => {
                format!("exceeded per-call instruction fuel budget ({budget})")
            }
            Self::MemoryLimit { limit, .. } => {
                format!("exceeded plugin memory limit ({limit} bytes)")
            }
            Self::Runtime { message, .. } => message.clone(),
        }
    }

    pub fn frames(&self) -> &[CallFrame] {
        match self {
            Self::Syntax { .. } => &[],
            Self::OutOfFuel { frames, .. }
            | Self::MemoryLimit { frames, .. }
            | Self::Runtime { frames, .. } => frames,
        }
    }

    /// Formats a standard Python traceback suitable for logs and `ModFaultDump`.
    pub fn format_traceback(&self) -> String {
        let what = match (self, self.message_text()) {
            (
                Self::Syntax {
                    file, line, col, ..
                },
                message,
            ) => {
                let hint = hint("SyntaxError", &message).map(|hint| format!("\n  {hint}"));
                return format!(
                    "  File \"{file}\", line {line}, column {col}\nSyntaxError: {message}{}",
                    hint.unwrap_or_default()
                );
            }
            (_, message) if message.is_empty() => self.exception_kind().to_string(),
            (_, message) => format!("{}: {message}", self.exception_kind()),
        };
        let mut out = String::from("Traceback (most recent call last):\n");
        let mut same = 0;
        let frames = self.frames();
        for (at, f) in frames.iter().enumerate() {
            same = match at > 0 && frames[at - 1] == *f {
                true => same + 1,
                false => 0,
            };
            // As in Python, a function that calls itself over and over is shown three times.
            if same < 3 {
                out.push_str(&match f.is_left_out() {
                    true => format!("  [{} more calls]\n", f.line),
                    false => format!(
                        "  File \"{}\", line {}, in {}\n",
                        f.file, f.line, f.func_name
                    ),
                });
            } else if frames.get(at + 1) != Some(f) {
                let more = same - 2;
                let s = if more == 1 { "" } else { "s" };
                out.push_str(&format!("  [Previous line repeated {more} more time{s}]\n"));
            }
        }
        out.push_str(&what);
        if let Some(hint) = hint(self.exception_kind(), &self.message_text()) {
            out.push_str("\n  ");
            out.push_str(&hint);
        }
        out
    }

    pub fn into_host_error(self, mod_id: &str) -> RuntimeError {
        match self {
            Self::Syntax { .. } => {
                RuntimeError::Compile(mod_id.to_string(), self.format_traceback())
            }
            other => RuntimeError::Fault(other.format_traceback()),
        }
    }
}

impl fmt::Display for PyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_traceback())
    }
}

impl std::error::Error for PyError {}

/// What a beginner does about an error whose text does not say it.
fn hint(kind: &str, message: &str) -> Option<String> {
    let name = |before: &str| message.strip_prefix(before)?.split('\'').next();
    match kind {
        "UnboundLocalError" => {
            let name = name("cannot access local variable '")?;
            Some(format!(
                "Hint: `{name}` is written to in this function, so it is a variable of the \
                 function. If the one outside is meant, write `global {name}` (or `nonlocal \
                 {name}`) in the first line of the function."
            ))
        }
        "OutOfFuel" if message.starts_with("this call took") => Some(
            "Hint: do less at once. A long work can go on a little in each call of a `@mod.timer(0.1)`."
                .to_string(),
        ),
        _ => habit(message).map(|better| format!("Hint: {better}")),
    }
}

/// What to write instead of what Python 2 and ReStrike up to 1.0.1 took.
fn habit(message: &str) -> Option<&'static str> {
    Some(match message {
        "dictionary changed size during iteration" | "Set changed size during iteration" => {
            "a loop goes on wrong when what it goes over grows or shrinks. Go over a copy: \
             `for key in list(d):`, for the items `for key, value in list(d.items()):`."
        }
        "'dict_keys' object is not subscriptable"
        | "'dict_values' object is not subscriptable"
        | "'dict_items' object is not subscriptable" => {
            "make a list of it first, as in `list(d.items())[0]`."
        }
        "'dict_keys' object has no attribute 'sort'"
        | "'dict_values' object has no attribute 'sort'"
        | "'dict_items' object has no attribute 'sort'" => {
            "`sorted(d.keys())` gives a sorted list."
        }
        "sort() takes no positional arguments" | "sorted expected 1 argument, got 2" => {
            "name a function that gives for each value what to sort by, as in \
             `key=lambda p: p.frags`. One that compares two values goes in as \
             `key=functools.cmp_to_key(f)`."
        }
        "not all arguments converted during string formatting" => {
            "a tuple after `%` holds one value for each `%s`. An f-string takes everything: \
             `f\"{value}\"`."
        }
        "can only concatenate str (not \"int\") to str"
        | "can only concatenate str (not \"float\") to str" => {
            "make a text of the number with `str(n)`, or write `f\"... {n}\"`."
        }
        "multiple exception types must be parenthesized" => {
            "`except ValueError as e:` keeps the error in `e`, and \
             `except (ValueError, KeyError):` catches both."
        }
        "'dict' object has no attribute 'has_key'" => "write `key in d`.",
        "'dict' object has no attribute 'iteritems'" => "write `d.items()`.",
        "'dict' object has no attribute 'itervalues'" => "write `d.values()`.",
        "'dict' object has no attribute 'iterkeys'" => "write `for key in d:`.",
        "name 'xrange' is not defined" => "write `range`.",
        "name 'unichr' is not defined" => "write `chr`.",
        "name 'unicode' is not defined" => "write `str`.",
        "name 'long' is not defined" => "write `int`.",
        "name 'reduce' is not defined" => "it is in a module: `from functools import reduce`.",
        _ => return None,
    })
}
