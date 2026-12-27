//! The module `re`: regular expressions, run by the engine of the AMX Mod X `regex` natives.

use std::collections::BTreeMap;
use std::sync::Arc;

use cs_amxx::{Pattern, Places};

use crate::error::PyError;
use crate::value::{HeapObj, NativeObjKind, ObjId, PyKey, PyVal};
use crate::vm::{HostBridge, PyVm};

const IGNORECASE: i64 = 2;
const MULTILINE: i64 = 8;
const DOTALL: i64 = 16;
const VERBOSE: i64 = 64;
/// Most matches one call gives. A text with more is an error, never a short answer.
const MOST: usize = 4096;
/// Longest text searched, in bytes.
const LONGEST: usize = 64 * 1024;
/// Longest pattern, in bytes.
const LONGEST_PATTERN: usize = 8 * 1024;
/// The steps of the largest pattern the engine takes.
const MOST_STEPS: u64 = 100_000;
/// Steps of a search that one unit of fuel pays for.
const STEPS_PER_FUEL: u64 = 4;

/// What `re.compile` gives.
#[derive(Debug, Clone)]
pub struct PyPattern {
    regex: Arc<Pattern>,
    source: Arc<str>,
    flags: i64,
}

/// One match of a text.
#[derive(Debug, Clone)]
pub struct PyMatch {
    text: Arc<str>,
    places: Places,
    names: Arc<[(String, usize)]>,
    /// The pattern, for the group that ended last.
    source: Arc<str>,
}

const FUNCTIONS: [&str; 10] = [
    "compile",
    "search",
    "match",
    "fullmatch",
    "findall",
    "finditer",
    "split",
    "sub",
    "subn",
    "escape",
];
impl PyPattern {
    /// What it takes of a plugin's memory.
    pub(crate) fn bytes(&self) -> usize {
        // The sets and names grow with the source.
        128 + self.source.len() * 32 + self.regex.bytes()
    }

    /// Its `repr`.
    pub(crate) fn shown(&self) -> String {
        let mut out = "re.compile(".to_string();
        crate::object::write_text(&self.source, &mut out);
        let names = [
            (IGNORECASE, "re.IGNORECASE"),
            (MULTILINE, "re.MULTILINE"),
            (DOTALL, "re.DOTALL"),
            (VERBOSE, "re.VERBOSE"),
        ];
        let on = names.iter().filter(|(flag, _)| self.flags & flag != 0);
        let on: Vec<&str> = on.map(|(_, name)| *name).collect();
        if !on.is_empty() {
            out.push_str(", ");
            out.push_str(&on.join("|"));
        }
        out.push(')');
        out
    }
}

impl PyMatch {
    /// What it takes of a plugin's memory.
    pub(crate) fn bytes(&self) -> usize {
        // The text and the names are shared by the matches of one call, and by the call itself
        // while it runs: each match counts its part.
        let part = |len: usize, holders: usize| len.div_ceil(holders.saturating_sub(1).max(1));
        let names: usize = self.names.iter().map(|n| n.0.len() + 32).sum();
        64 + self.places.len() * size_of::<Option<(usize, usize)>>()
            + part(self.text.len(), Arc::strong_count(&self.text))
            + part(names, Arc::strong_count(&self.names))
    }

    /// The group that ended last.
    fn last(&self) -> Option<usize> {
        // Of two that end at the same place it is the one whose bracket closes later.
        let (mut open, mut closed, mut count) = (Vec::new(), Vec::new(), 0);
        let mut letters = self.source.char_indices().peekable();
        let mut in_set = false;
        while let Some((at, c)) = letters.next() {
            match c {
                '\\' => drop(letters.next()),
                '[' if !in_set => {
                    in_set = true;
                    letters.next_if(|(_, c)| *c == '^');
                    letters.next_if(|(_, c)| *c == ']');
                }
                ']' => in_set = false,
                '(' if !in_set => {
                    let rest = &self.source[at + 1..];
                    let group = !rest.starts_with('?') || rest.starts_with("?P<");
                    count += usize::from(group);
                    open.push(group.then_some(count));
                }
                ')' if !in_set => closed.extend(open.pop().flatten()),
                _ => {}
            }
        }
        let place = |group: &usize| self.places.get(*group).copied().flatten();
        let ended = closed
            .iter()
            .filter_map(|group| place(group).map(|(_, end)| (end, *group)));
        // Of equal ones `max_by_key` gives the last.
        ended.max_by_key(|(end, _)| *end).map(|(_, group)| group)
    }

    /// Its `repr`.
    pub(crate) fn shown(&self) -> String {
        let (from, to) = self.places.first().copied().flatten().unwrap_or((0, 0));
        let letters = |byte: usize| slice(&self.text, 0, byte).chars().count();
        let mut out = format!(
            "<re.Match object; span=({}, {}), match=",
            letters(from),
            letters(to)
        );
        crate::object::write_text(slice(&self.text, from, to), &mut out);
        out.push('>');
        out
    }
}

const PATTERN_METHODS: [&str; 8] = [
    "search",
    "match",
    "fullmatch",
    "findall",
    "finditer",
    "split",
    "sub",
    "subn",
];
const MATCH_METHODS: [&str; 6] = ["group", "groups", "groupdict", "start", "end", "span"];

/// Puts the module `re` into the VM.
pub(crate) fn install(vm: &mut PyVm) -> Result<(), PyError> {
    let mut attrs = BTreeMap::new();
    for name in FUNCTIONS {
        let id = vm.alloc(HeapObj::NativeFn(format!("re.{name}")))?;
        attrs.insert(name.to_string(), PyVal::Handle(id));
    }
    for (short, long, value) in [
        ("I", "IGNORECASE", IGNORECASE),
        ("M", "MULTILINE", MULTILINE),
        ("S", "DOTALL", DOTALL),
        ("X", "VERBOSE", VERBOSE),
    ] {
        attrs.insert(short.to_string(), PyVal::Int(value));
        attrs.insert(long.to_string(), PyVal::Int(value));
    }
    let error = PyVal::Handle(vm.make_exception_class("PatternError", "Exception", "re")?);
    attrs.insert("error".to_string(), error.clone());
    attrs.insert("PatternError".to_string(), error);
    let module = NativeObjKind::Module {
        name: "re".to_string(),
        attrs,
    };
    let id = vm.alloc(HeapObj::Native(module))?;
    vm.modules.insert("re".to_string(), PyVal::Handle(id));
    Ok(())
}

/// `re.error`: the pattern or the template is wrong, or the search is too much.
fn refuse(vm: &PyVm, why: impl Into<String>) -> PyError {
    vm.runtime_err("PatternError", why.into())
}

/// Runs a search within half of what the fuel left of this call pays for, and charges it.
fn charged<T>(
    vm: &mut PyVm,
    search: impl FnOnce(&mut u64) -> Result<T, String>,
) -> Result<T, PyError> {
    let most = vm.fuel_left().saturating_mul(STEPS_PER_FUEL) / 2;
    let mut left = most;
    let found = search(&mut left);
    vm.consume_fuel((most - left) / STEPS_PER_FUEL)?;
    found.map_err(|why| refuse(vm, why))
}

/// The matches of a text, at most `asked` of them.
fn find(
    vm: &mut PyVm,
    pattern: &PyPattern,
    text: &str,
    asked: Option<usize>,
) -> Result<Vec<Places>, PyError> {
    // One more than is given, to see that there is more.
    let most = asked.unwrap_or(MOST + 1).min(MOST + 1);
    let all = charged(vm, |n| pattern.regex.matches(text, most, n))?;
    if all.len() > MOST {
        return Err(refuse(vm, format!("re: more than {MOST} matches")));
    }
    Ok(all)
}

fn text_of(vm: &PyVm, value: &PyVal, of: &str) -> Result<Arc<str>, PyError> {
    match value {
        PyVal::Str(text) if text.len() <= LONGEST => Ok(text.as_str().into()),
        PyVal::Str(_) => Err(refuse(
            vm,
            format!("re.{of}: the text is longer than 65536"),
        )),
        other => {
            let why = format!("re.{of}: a text is needed, not {}", vm.type_name(other));
            Err(vm.runtime_err("TypeError", why))
        }
    }
}

/// A pattern with its counts as the engine reads them: `a{,3}` is `a{0,3}` in Python and plain text
/// in PCRE. Nothing if one is larger than CPython can count, as in `a{99999999999}`.
fn with_counts(source: &str, verbose: bool) -> Option<String> {
    let (mut class, mut rest) = (false, source.chars());
    let mut out = String::with_capacity(source.len());
    while let Some(c) = rest.next() {
        out.push(c);
        match c {
            '\\' => out.extend(rest.next()),
            '[' if !class => {
                class = true;
                // As the first one a bracket is a sign like any other.
                for first in ['^', ']'] {
                    if let Some(inside) = rest.as_str().strip_prefix(first) {
                        out.push(first);
                        rest = inside.chars();
                    }
                }
            }
            ']' => class = false,
            '#' if verbose && !class => {
                let text = rest.as_str();
                let (comment, code) = text.split_at(text.find('\n').unwrap_or(text.len()));
                out.push_str(comment);
                rest = code.chars();
            }
            '{' if !class => {
                let Some((inside, _)) = rest.as_str().split_once('}') else {
                    continue;
                };
                let (least, most) = inside.split_once(',').unwrap_or((inside, ""));
                let number = |n: &str| n.bytes().all(|b| b.is_ascii_digit());
                let large = |n: &str| {
                    !n.is_empty() && n.parse::<u64>().map_or(true, |n| n >= u64::from(u32::MAX))
                };
                if number(least) && number(most) {
                    if large(least) || large(most) {
                        return None;
                    }
                    if least.is_empty() && !inside.is_empty() {
                        out.push('0');
                    }
                }
            }
            _ => {}
        }
    }
    Some(out)
}

fn compile(vm: &mut PyVm, source: &str, flags: i64) -> Result<PyPattern, PyError> {
    vm.consume_fuel(source.len() as u64)?;
    let on = |flag: i64| flags & flag != 0;
    let Some(counted) = with_counts(source, on(VERBOSE)) else {
        return Err(vm.runtime_err("OverflowError", "the repetition number is too large"));
    };
    let regex = Pattern::new(
        &counted,
        on(IGNORECASE),
        on(MULTILINE),
        on(DOTALL),
        on(VERBOSE),
    );
    // A short pattern may compile to a very large one, and that is what costs time: it is paid
    // for, also when it turns out too large.
    let steps = match &regex {
        Ok(regex) => regex.steps() as u64,
        Err(why) if why.contains("too large") => MOST_STEPS,
        Err(_) => 0,
    };
    vm.consume_fuel(steps)?;
    let regex = regex.map_err(|why| refuse(vm, format!("re: {why}")))?;
    Ok(PyPattern {
        regex: Arc::new(regex),
        source: source.into(),
        flags,
    })
}

/// The pattern an argument stands for: a text, or a compiled one.
fn pattern_of(vm: &mut PyVm, value: &PyVal, flags: i64) -> Result<PyPattern, PyError> {
    if let PyVal::Str(source) = value {
        if source.len() > LONGEST_PATTERN {
            let why = format!("re: the pattern is longer than {LONGEST_PATTERN} bytes");
            return Err(refuse(vm, why));
        }
        return compile(vm, source, flags);
    }
    if let PyVal::Handle(id) = value
        && let Some(HeapObj::Native(NativeObjKind::Pattern(pattern))) = vm.heap.get(*id)
    {
        return Ok(pattern.clone());
    }
    Err(vm.runtime_err(
        "TypeError",
        "re: the pattern is a text or a compiled pattern",
    ))
}

fn arg(args: &[PyVal], kwargs: &BTreeMap<String, PyVal>, at: usize, name: &str) -> PyVal {
    let given = args.get(at).or_else(|| kwargs.get(name));
    given.cloned().unwrap_or(PyVal::None)
}

/// A function of the module: `re.name(pattern, ...)`.
pub(crate) fn call_function(
    vm: &mut PyVm,
    name: &str,
    mut args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let first = arg(&args, &kwargs, 0, "pattern");
    if name == "escape" {
        let text = text_of(vm, &first, "escape")?;
        vm.consume_fuel(1 + text.len() as u64 / 16)?;
        return Ok(PyVal::Str(escape(&text)));
    }
    // Where the flags stand among the arguments.
    let at = match name {
        "compile" => 1,
        "split" => 3,
        "sub" | "subn" => 4,
        _ => 2,
    };
    let flags = arg(&args, &kwargs, at, "flags").as_int().unwrap_or(0);
    let pattern = pattern_of(vm, &first, flags)?;
    if name == "compile" {
        let pattern = NativeObjKind::Pattern(pattern);
        return Ok(PyVal::Handle(vm.alloc(HeapObj::Native(pattern))?));
    }
    args.truncate(at);
    if !args.is_empty() && !kwargs.contains_key("pattern") {
        args.remove(0);
    }
    run(vm, &pattern, name, args, kwargs, host)
}

/// `pattern.name(...)`.
pub(crate) fn call_pattern(
    vm: &mut PyVm,
    pattern: PyPattern,
    name: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    run(vm, &pattern, name, args, kwargs, host)
}

/// What the functions and the methods share; `args` start after the pattern.
fn run(
    vm: &mut PyVm,
    pattern: &PyPattern,
    name: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let replaces = matches!(name, "sub" | "subn");
    let text = arg(&args, &kwargs, usize::from(replaces), "string");
    let text = text_of(vm, &text, name)?;
    vm.consume_fuel(1 + text.len() as u64 / 16)?;
    let names: Arc<[(String, usize)]> = pattern.regex.names().into();
    let found = |mut places: Places| {
        // The engine leaves out the last groups if they matched nothing.
        places.resize(pattern.regex.groups() + 1, None);
        PyMatch {
            text: text.clone(),
            places,
            names: names.clone(),
            source: pattern.source.clone(),
        }
    };
    match name {
        "search" => {
            let all = charged(vm, |n| pattern.regex.matches(&text, 1, n))?;
            let first = all.into_iter().next();
            match_value(vm, first.map(found))
        }
        "match" => {
            let first = charged(vm, |n| pattern.regex.at_start(&text, n))?;
            match_value(vm, first.map(found))
        }
        "fullmatch" => {
            // A line end keeps a comment of a verbose pattern from taking the bracket.
            let end = if pattern.flags & VERBOSE != 0 {
                "\n"
            } else {
                ""
            };
            let whole = format!("(?:{}{end})\\z", pattern.source);
            let whole = compile(vm, &whole, pattern.flags)?;
            let first = charged(vm, |n| whole.regex.at_start(&text, n))?;
            match_value(vm, first.map(found))
        }
        "findall" | "finditer" => {
            let all = find(vm, pattern, &text, None)?;
            let mut out = Vec::with_capacity(all.len());
            // Groups may give the same text over and over: the list is checked while it grows.
            let mut bytes = 0;
            for places in all {
                vm.consume_fuel(1)?;
                if name == "finditer" {
                    out.push(match_value(vm, Some(found(places)))?);
                    continue;
                }
                bytes += 32
                    + (1..=pattern.regex.groups().max(1)).fold(0, |all, at| {
                        let at = at.min(pattern.regex.groups());
                        all + 32 + part(&text, &places, at).len()
                    });
                vm.check_memory_budget(bytes)?;
                let group = |at: usize| PyVal::Str(part(&text, &places, at).to_string());
                out.push(match pattern.regex.groups() {
                    0 => group(0),
                    1 => group(1),
                    n => PyVal::tuple((1..=n).map(group).collect::<Vec<_>>()),
                });
            }
            let list = PyVal::Handle(vm.alloc(HeapObj::List(out))?);
            match name {
                "finditer" => vm.new_iter(crate::value::PyIter::Seq { of: list, at: 0 }, &[]),
                _ => Ok(list),
            }
        }
        "split" => {
            let most = arg(&args, &kwargs, 1, "maxsplit").as_int().unwrap_or(0);
            let most = usize::try_from(most).ok().filter(|n| *n > 0);
            let all = find(vm, pattern, &text, most)?;
            let mut out = Vec::new();
            let mut last = 0;
            let mut bytes = 0;
            for places in all {
                vm.consume_fuel(1)?;
                let groups = places.iter().skip(1).flatten();
                bytes += 32 * places.len() + groups.map(|(a, b)| b - a).sum::<usize>();
                vm.check_memory_budget(bytes)?;
                let (from, to) = places[0].unwrap_or((last, last));
                out.push(PyVal::Str(slice(&text, last, from).to_string()));
                for group in places.iter().skip(1) {
                    let piece = group.map(|(a, b)| PyVal::Str(slice(&text, a, b).to_string()));
                    out.push(piece.unwrap_or(PyVal::None));
                }
                last = to;
            }
            out.push(PyVal::Str(slice(&text, last, text.len()).to_string()));
            Ok(PyVal::Handle(vm.alloc(HeapObj::List(out))?))
        }
        "sub" | "subn" => {
            let with = arg(&args, &kwargs, 0, "repl");
            let most = arg(&args, &kwargs, 2, "count").as_int().unwrap_or(0);
            let most = usize::try_from(most).ok().filter(|n| *n > 0);
            let all = find(vm, pattern, &text, most)?;
            let count = all.len();
            let mut out = String::new();
            let mut last = 0;
            let mut host = host;
            for places in all {
                vm.consume_fuel(1)?;
                let (from, to) = places[0].unwrap_or((last, last));
                out.push_str(slice(&text, last, from));
                if let PyVal::Str(template) = &with {
                    vm.consume_fuel(template.len() as u64 / 16)?;
                    expand(vm, template, &found(places), &mut out)?;
                } else {
                    let m = match_value(vm, Some(found(places)))?;
                    let host = host.as_deref_mut();
                    let said = vm.call_callback_flexible(with.clone(), vec![m], host)?;
                    out.push_str(&vm.val_to_str(&said));
                }
                if out.len() > LONGEST {
                    return Err(refuse(vm, "re.sub: the answer is longer than 65536"));
                }
                last = to;
            }
            out.push_str(slice(&text, last, text.len()));
            Ok(match name {
                "sub" => PyVal::Str(out),
                _ => PyVal::tuple(vec![PyVal::Str(out), PyVal::Int(count as i64)]),
            })
        }
        _ => {
            let why = format!("module 're' has no attribute '{name}'");
            Err(vm.runtime_err("AttributeError", why))
        }
    }
}

fn match_value(vm: &mut PyVm, found: Option<PyMatch>) -> Result<PyVal, PyError> {
    let Some(found) = found else {
        return Ok(PyVal::None);
    };
    let found = NativeObjKind::Match(found);
    Ok(PyVal::Handle(vm.alloc(HeapObj::Native(found))?))
}

/// A piece of the text; empty for places that do not make one.
fn slice(text: &str, from: usize, to: usize) -> &str {
    text.get(from..to).unwrap_or("")
}

/// The text of group `at`, empty when it took no part.
fn part<'a>(text: &'a str, places: &Places, at: usize) -> &'a str {
    let place = places.get(at).copied().flatten();
    place.map_or("", |(a, b)| slice(text, a, b))
}

/// The replacement text of one match: `\1`, `\g<name>` and the usual escapes.
fn expand(vm: &PyVm, template: &str, m: &PyMatch, out: &mut String) -> Result<(), PyError> {
    let mut rest = template.chars().peekable();
    while let Some(c) = rest.next() {
        // A group named over and over would build a text of gigabytes before the check above.
        if out.len() > LONGEST {
            return Ok(());
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match rest.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some('g') => {
                if rest.next() != Some('<') {
                    return Err(refuse(vm, "re.sub: \\g is followed by <group>"));
                }
                let name: String = rest.by_ref().take_while(|c| *c != '>').collect();
                let at = name.parse().ok().or_else(|| group_named(m, &name));
                let at = at.filter(|at| *at < m.places.len());
                let at = at.ok_or_else(|| refuse(vm, format!("re.sub: no group '{name}'")))?;
                out.push_str(part(&m.text, &m.places, at));
            }
            Some(digit @ '1'..='9') => {
                let mut at = digit as usize - '0' as usize;
                if let Some(next @ '0'..='9') = rest.peek().copied() {
                    rest.next();
                    at = at * 10 + (next as usize - '0' as usize);
                }
                if at >= m.places.len() {
                    return Err(refuse(vm, format!("re.sub: no group {at}")));
                }
                out.push_str(part(&m.text, &m.places, at));
            }
            Some(other) if other.is_ascii_alphanumeric() => {
                return Err(refuse(vm, format!("re.sub: bad escape \\{other}")));
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => return Err(refuse(vm, "re.sub: the text ends with \\")),
        }
    }
    Ok(())
}

fn escape(text: &str) -> String {
    const SPECIAL: &str = "()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c";
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if SPECIAL.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn group_named(m: &PyMatch, name: &str) -> Option<usize> {
    m.names.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// The group an argument means, by number or name.
fn group_at(vm: &PyVm, m: &PyMatch, which: &PyVal) -> Result<usize, PyError> {
    let at = match which {
        PyVal::Str(name) => group_named(m, name),
        other => other.as_int().and_then(|x| usize::try_from(x).ok()),
    };
    at.filter(|at| *at < m.places.len())
        .ok_or_else(|| vm.runtime_err("IndexError", "no such group"))
}

/// `m[group]`.
pub(crate) fn item(vm: &PyVm, m: &PyMatch, which: &PyVal) -> Result<PyVal, PyError> {
    let at = group_at(vm, m, which)?;
    let place = m.places[at].map(|(a, b)| PyVal::Str(slice(&m.text, a, b).to_string()));
    Ok(place.unwrap_or(PyVal::None))
}

/// `m.name(...)`.
pub(crate) fn call_match(
    vm: &mut PyVm,
    m: PyMatch,
    name: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
) -> Result<PyVal, PyError> {
    let which = match args.first() {
        Some(value) => value.clone(),
        None => PyVal::Int(0),
    };
    // Python counts letters, not bytes.
    let letters = |byte: usize| PyVal::Int(slice(&m.text, 0, byte).chars().count() as i64);
    let span = |vm: &PyVm| -> Result<(PyVal, PyVal), PyError> {
        let at = group_at(vm, &m, &which)?;
        Ok(match m.places[at] {
            Some((a, b)) => (letters(a), letters(b)),
            None => (PyVal::Int(-1), PyVal::Int(-1)),
        })
    };
    let missing = args.first().or_else(|| kwargs.get("default"));
    let missing = missing.cloned().unwrap_or(PyVal::None);
    let group = |at: usize| {
        let place = m.places.get(at).copied().flatten();
        let text = |(a, b)| PyVal::Str(slice(&m.text, a, b).to_string());
        place.map_or_else(|| missing.clone(), text)
    };
    Ok(match name {
        "group" if args.len() > 1 => {
            let all: Result<Vec<PyVal>, PyError> = args.iter().map(|a| item(vm, &m, a)).collect();
            PyVal::tuple(all?)
        }
        "group" => item(vm, &m, &which)?,
        "groups" => PyVal::tuple((1..m.places.len()).map(group).collect::<Vec<_>>()),
        "groupdict" => {
            let entries = m.names.iter();
            let entries = entries.map(|(n, at)| (PyKey::Str(n.clone()), group(*at)));
            let entries = entries.collect();
            PyVal::Handle(vm.alloc(HeapObj::Dict(entries))?)
        }
        "start" => span(vm)?.0,
        "end" => span(vm)?.1,
        _ => {
            let (from, to) = span(vm)?;
            PyVal::tuple(vec![from, to])
        }
    })
}

/// `pattern.search`, `match.group` and the others as values.
pub(crate) fn get_attr(
    vm: &mut PyVm,
    obj_id: ObjId,
    kind: &NativeObjKind,
    attr: &str,
) -> Result<PyVal, PyError> {
    let (prefix, methods, name): (&str, &[&str], &str) = match kind {
        NativeObjKind::Pattern(p) => {
            match attr {
                "pattern" => return Ok(PyVal::Str(p.source.to_string())),
                "flags" => return Ok(PyVal::Int(p.flags)),
                "groups" => return Ok(PyVal::Int(p.regex.groups() as i64)),
                _ => {}
            }
            ("re.pattern", &PATTERN_METHODS, "Pattern")
        }
        NativeObjKind::Match(m) => {
            match attr {
                "string" => return Ok(PyVal::Str(m.text.to_string())),
                "lastindex" => return Ok(m.last().map_or(PyVal::None, |at| PyVal::Int(at as i64))),
                "lastgroup" => {
                    let last = m.last();
                    let name = m.names.iter().find(|(_, at)| Some(*at) == last);
                    return Ok(name.map_or(PyVal::None, |(name, _)| PyVal::Str(name.clone())));
                }
                "pos" => return Ok(PyVal::Int(0)),
                "endpos" => return Ok(PyVal::Int(m.text.chars().count() as i64)),
                _ => {}
            }
            ("re.match", &MATCH_METHODS, "Match")
        }
        _ => return Err(vm.runtime_err("TypeError", "expected a pattern or a match")),
    };
    if !methods.contains(&attr) {
        let why = format!("'{name}' has no attribute '{attr}'");
        return Err(vm.runtime_err("AttributeError", why));
    }
    let method = HeapObj::BoundNativeMethod {
        receiver: PyVal::Handle(obj_id),
        method: format!("{prefix}.{attr}"),
    };
    Ok(PyVal::Handle(vm.alloc(method)?))
}
