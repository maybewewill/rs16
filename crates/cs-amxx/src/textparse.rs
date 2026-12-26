//! `textparse_smc.inc` and `textparse_ini.inc`: config files read line by line into callbacks.

use crate::containers::Handles;
use crate::natives::{AmxxHostState, AmxxNativeDispatch};
use crate::plugins::Arg;
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// The functions a plugin gave for one parser.
#[derive(Debug, Default, Clone)]
struct Callbacks {
    plugin: usize,
    start: String,
    end: String,
    raw_line: String,
    key_value: String,
    new_section: String,
    end_section: String,
}

#[derive(Debug)]
pub(crate) struct ParserStore {
    smc: Handles<Callbacks>,
    ini: Handles<Callbacks>,
}

impl Default for ParserStore {
    fn default() -> Self {
        Self {
            smc: Handles::new("SMC parser"),
            ini: Handles::new("INI parser"),
        }
    }
}

type Pick = fn(&mut ParserStore) -> &mut Handles<Callbacks>;

const SMC: Pick = |s| &mut s.smc;
const INI: Pick = |s| &mut s.ini;

fn create(s: &mut AmxxHostState, pick: Pick) -> Res {
    let plugin = s.calls.running.last().copied().unwrap_or(0);
    Ok(pick(&mut s.parsers).add(Callbacks {
        plugin,
        ..Callbacks::default()
    }))
}

/// Stores the function named by argument `index` (missing or empty: none).
fn set(
    s: &mut AmxxHostState,
    vm: &PawnVm,
    p: i32,
    pick: Pick,
    index: usize,
    field: fn(&mut Callbacks) -> &mut String,
) -> Res {
    let func = if vm.param_count(p)? >= index {
        vm.param_string(p, index)?
    } else {
        String::new()
    };
    if !func.is_empty() && vm.find_public(&func).is_none() {
        return Err(AmxError::Native(format!("Function not found: {func}")));
    }
    *field(pick(&mut s.parsers).get(vm.param(p, 1)?)?) = func;
    Ok(1)
}

/// `SMCError` of `textparse_smc.inc`.
mod smc_error {
    pub(super) const OKAY: i32 = 0;
    pub(super) const STREAM_OPEN: i32 = 1;
    pub(super) const CUSTOM: i32 = 3;
    pub(super) const EXTRA_AFTER_SECTION: i32 = 4;
    pub(super) const NO_SECTION_NAME: i32 = 5;
    pub(super) const TOKENS_BEFORE_END: i32 = 6;
    pub(super) const END_WITHOUT_BEGIN: i32 = 7;
    pub(super) const BEGIN_WITHOUT_END: i32 = 8;
    pub(super) const TOO_MANY_TOKENS: i32 = 9;
    pub(super) const PROPERTY_OUTSIDE: i32 = 11;
}

const SMC_ERRORS: [Option<&str>; 12] = [
    None,
    Some("Stream failed to open"),
    Some("The stream returned a read error"),
    None,
    Some("A section was declared without quotes, and had extra tokens"),
    Some("A section was declared without any header"),
    Some("A section ending was declared with too many unknown tokens"),
    Some("A section ending has no matching beginning"),
    Some("A section beginning has no matching ending"),
    Some("Line contained too many invalid tokens"),
    Some("The token buffer overflowed"),
    Some("A property was declared outside of a section"),
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    RawLine(Vec<u8>),
    Section(Vec<u8>),
    Pair(Vec<u8>, Vec<u8>),
    End,
}

fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C)
}

/// Reads one string at `*i`: in quotes, or up to one of `stop`. The flag tells about quotes.
fn token(text: &[u8], i: &mut usize, stop: fn(u8) -> bool) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    if text[*i] == b'"' {
        *i += 1;
        while let Some(&c) = text.get(*i) {
            *i += 1;
            match (c, text.get(*i)) {
                (b'"', _) => return (out, true),
                (b'\\', Some(b'"')) => {
                    out.push(b'"');
                    *i += 1;
                }
                _ => out.push(c),
            }
        }
        return (out, true);
    }
    while let Some(&c) = text.get(*i).filter(|&&c| !stop(c)) {
        out.push(c);
        *i += 1;
    }
    while out.last().is_some_and(|&c| space(c)) {
        out.pop();
    }
    (out, false)
}

/// The line without comments; `block` tells whether a `/*` is still open.
fn strip_comments(line: &[u8], block: &mut bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len());
    let (mut i, mut quoted) = (0, false);
    while i < line.len() {
        let two = line.get(i..i + 2).unwrap_or(&[]);
        if *block {
            *block = two != b"*/";
            i += if *block { 1 } else { 2 };
            continue;
        }
        if !quoted {
            match (line[i], two) {
                (b';', _) | (_, b"//") => break,
                (_, b"/*") => {
                    *block = true;
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        if line[i] == b'"' && (i == 0 || line[i - 1] != b'\\') {
            quoted = !quoted;
        }
        out.push(line[i]);
        i += 1;
    }
    out
}

/// What an error of [`read_smc`] means.
pub(crate) fn smc_error_text(error: i32) -> String {
    let known = usize::try_from(error).ok();
    let text = known.and_then(|e| *SMC_ERRORS.get(e)?);
    text.unwrap_or("Unknown error").to_string()
}

/// Reads an SMC file; `event` returns `false` to stop. Result: error, last line, last column.
pub(crate) fn read_smc(
    data: &[u8],
    mut event: impl FnMut(Event, i32) -> Result<bool, i32>,
) -> (i32, i32, i32) {
    use smc_error::*;
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let mut lines = data.split(|&b| b == b'\n').peekable();
    let (mut level, mut block, mut number) = (0, false, 1);
    let mut waiting: Option<Vec<u8>> = None;
    let mut run = |raw: &[u8], ended: bool, number: i32| -> Result<bool, i32> {
        let line = strip_comments(raw, &mut block);
        let mut words: Vec<(Vec<u8>, bool)> = Vec::new();
        let mut i = 0;
        while i < line.len() {
            match line[i] {
                c if space(c) => i += 1,
                b'{' => {
                    i += 1;
                    let quoted = words.first().is_some_and(|w| w.1);
                    if words.len() > 1 && quoted || waiting.is_some() && !words.is_empty() {
                        return Err(EXTRA_AFTER_SECTION);
                    }
                    let name = match (waiting.take(), words.is_empty()) {
                        (Some(name), _) => name,
                        (None, true) => return Err(NO_SECTION_NAME),
                        (None, false) => {
                            let words: Vec<_> = words.drain(..).map(|w| w.0).collect();
                            words.join(&b' ')
                        }
                    };
                    level += 1;
                    if !event(Event::Section(name), number)? {
                        return Ok(false);
                    }
                }
                b'}' => {
                    i += 1;
                    if words.len() == 2 {
                        let value = words.pop().map(|w| w.0).unwrap_or_default();
                        let key = words.pop().map(|w| w.0).unwrap_or_default();
                        if !event(Event::Pair(key, value), number)? {
                            return Ok(false);
                        }
                    }
                    if waiting.is_some() || !words.is_empty() {
                        return Err(TOKENS_BEFORE_END);
                    }
                    if level == 0 {
                        return Err(END_WITHOUT_BEGIN);
                    }
                    level -= 1;
                    if !event(Event::End, number)? {
                        return Ok(false);
                    }
                }
                _ => {
                    let stop: fn(u8) -> bool = if words.is_empty() {
                        |c| space(c) || matches!(c, b'{' | b'}' | b'"')
                    } else {
                        |c| matches!(c, b'{' | b'}')
                    };
                    words.push(token(&line, &mut i, stop));
                }
            }
        }
        if ended && !event(Event::RawLine(raw.to_vec()), number)? {
            return Ok(false);
        }
        match words.len() {
            0 => {}
            1 if waiting.is_none() => waiting = words.pop().map(|w| w.0),
            2 if level == 0 => return Err(PROPERTY_OUTSIDE),
            2 if waiting.is_none() => {
                let value = words.pop().map(|w| w.0).unwrap_or_default();
                let key = words.pop().map(|w| w.0).unwrap_or_default();
                return event(Event::Pair(key, value), number);
            }
            _ => return Err(TOO_MANY_TOKENS),
        }
        Ok(true)
    };
    let mut col = 0;
    while let Some(line) = lines.next() {
        let ended = lines.peek().is_some();
        col = line.len() as i32 + 1;
        match run(line, ended, number) {
            Ok(true) => {}
            Ok(false) => return (OKAY, number, col),
            Err(e) => return (e, number, col),
        }
        if ended {
            number += 1;
        }
    }
    let error = if level > 0 { BEGIN_WITHOUT_END } else { OKAY };
    (error, number, col)
}

/// What a line of an INI file is.
#[derive(Debug, PartialEq, Eq)]
enum IniLine {
    Section {
        name: Vec<u8>,
        invalid: bool,
        closed: bool,
        extra: bool,
    },
    Pair {
        key: Vec<u8>,
        value: Vec<u8>,
        invalid: bool,
        equal: bool,
        quotes: bool,
        at: usize,
    },
}

/// The line without surrounding blanks and without its `;` comment.
fn clean_ini(line: &[u8]) -> &[u8] {
    let mut quoted = false;
    let end = line.iter().position(|&c| {
        quoted ^= c == b'"';
        c == b';' && !quoted
    });
    line[..end.unwrap_or(line.len())].trim_ascii()
}

fn identifier(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"_-,+.$?/".contains(&c)
}

fn parse_ini(line: &[u8]) -> IniLine {
    if let Some(rest) = line.strip_prefix(b"[") {
        let end = rest.iter().position(|&c| c == b']');
        let name = &rest[..end.unwrap_or(rest.len())];
        return IniLine::Section {
            name: name.to_vec(),
            invalid: !name.iter().all(|&c| identifier(c)),
            closed: end.is_some(),
            extra: end.is_some_and(|e| e + 1 < rest.len()),
        };
    }
    let equal = line.iter().position(|&c| c == b'=');
    let key = line[..equal.unwrap_or(line.len())].trim_ascii_end();
    let value = equal.map_or(&[][..], |e| line[e + 1..].trim_ascii_start());
    let bare = value
        .strip_prefix(b"\"")
        .and_then(|v| v.strip_suffix(b"\""));
    IniLine::Pair {
        key: key.to_vec(),
        value: bare.unwrap_or(value).to_vec(),
        invalid: !key.iter().all(|&c| identifier(c) || space(c)),
        equal: equal.is_some(),
        quotes: bare.is_some(),
        at: line.len() - value.len(),
    }
}

/// Calls one of the functions, if there is one.
fn call(
    d: &mut AmxxNativeDispatch<'_, '_>,
    vm: &mut PawnVm,
    plugin: usize,
    func: &str,
    args: &mut [Arg],
) -> Option<i32> {
    if func.is_empty() {
        return None;
    }
    Some(d.call_public(vm, plugin, func, args).unwrap_or(0))
}

fn put_position(vm: &mut PawnVm, p: i32, line: i32, col: i32) -> Result<(), AmxError> {
    for (index, v) in [(3, line), (4, col)] {
        if vm.param_count(p)? >= index {
            let out = vm.param(p, index)?;
            vm.write_cell(out, v)?;
        }
    }
    Ok(())
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("SMC_ParseFile", |d, vm, p| {
        let handle = vm.param(p, 1)?;
        let file = vm.param_string(p, 2)?;
        let data = Arg::Cell(vm.param_or(p, 5, 0)?);
        let me = Arg::Cell(handle);
        let f = d.state.parsers.smc.get(handle)?.clone();
        let Some(text) = d.state.fs().read(&file) else {
            return Ok(smc_error::STREAM_OPEN);
        };
        call(d, vm, f.plugin, &f.start, &mut [me.clone(), data.clone()]);
        let mut halted = false;
        let (error, line, col) = read_smc(&text, |event, line| {
            let (func, mut args) = match event {
                Event::RawLine(s) => (
                    &f.raw_line,
                    vec![
                        me.clone(),
                        Arg::text(&s, None),
                        Arg::Cell(line),
                        data.clone(),
                    ],
                ),
                Event::Section(s) => (
                    &f.new_section,
                    vec![me.clone(), Arg::text(&s, None), data.clone()],
                ),
                Event::Pair(k, v) => (
                    &f.key_value,
                    vec![
                        me.clone(),
                        Arg::text(&k, None),
                        Arg::text(&v, None),
                        data.clone(),
                    ],
                ),
                Event::End => (&f.end_section, vec![me.clone(), data.clone()]),
            };
            match call(d, vm, f.plugin, func, &mut args) {
                Some(1) => {
                    halted = true;
                    Ok(false)
                }
                Some(2) => Err(smc_error::CUSTOM),
                _ => Ok(true),
            }
        });
        put_position(vm, p, line, col)?;
        let failed = error != smc_error::OKAY;
        let mut args = [
            me,
            Arg::Cell(i32::from(halted || failed)),
            Arg::Cell(i32::from(failed)),
            data,
        ];
        call(d, vm, f.plugin, &f.end, &mut args);
        Ok(error)
    }),
    ("INI_ParseFile", |d, vm, p| {
        let handle = vm.param(p, 1)?;
        let file = vm.param_string(p, 2)?;
        let data = Arg::Cell(vm.param_or(p, 5, 0)?);
        let me = Arg::Cell(handle);
        let f = d.state.parsers.ini.get(handle)?.clone();
        let Some(text) = d.state.fs().read(&file) else {
            return Ok(0);
        };
        call(d, vm, f.plugin, &f.start, &mut [me.clone(), data.clone()]);
        let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&text);
        let (mut number, mut col, mut halted) = (0, 0, false);
        for raw in text.split_inclusive(|&b| b == b'\n') {
            number += 1;
            col = 0;
            let line = clean_ini(raw);
            if line.is_empty() {
                continue;
            }
            let mut args = [
                me.clone(),
                Arg::text(line, None),
                Arg::Cell(number),
                Arg::Cell(0),
                data.clone(),
            ];
            if call(d, vm, f.plugin, &f.raw_line, &mut args) == Some(0) {
                halted = true;
                break;
            }
            let flag = |b: bool| Arg::Cell(i32::from(b));
            let (func, mut args) = match parse_ini(line) {
                IniLine::Section {
                    name,
                    invalid,
                    closed,
                    extra,
                } => {
                    col = 1;
                    let (invalid, closed, extra) = (flag(invalid), flag(closed), flag(extra));
                    let name = Arg::text(&name, None);
                    let args = [me.clone(), name, invalid, closed, extra, Arg::Cell(1)];
                    (&f.new_section, args.to_vec())
                }
                IniLine::Pair {
                    key,
                    value,
                    invalid,
                    equal,
                    quotes,
                    at,
                } => {
                    col = at as i32;
                    let args = [
                        me.clone(),
                        Arg::text(&key, None),
                        Arg::text(&value, None),
                        flag(invalid),
                        flag(equal),
                        flag(quotes),
                        Arg::Cell(col),
                    ];
                    (&f.key_value, args.to_vec())
                }
            };
            args.push(data.clone());
            if call(d, vm, f.plugin, func, &mut args) == Some(0) {
                halted = true;
                break;
            }
        }
        put_position(vm, p, number, col)?;
        let mut args = [me, Arg::Cell(i32::from(halted)), data];
        call(d, vm, f.plugin, &f.end, &mut args);
        Ok(i32::from(!halted))
    }),
];

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("SMC_CreateParser", |s, _, _| create(s, SMC)),
    ("SMC_DestroyParser", |s, vm, p| s.parsers.smc.destroy(vm, p)),
    ("SMC_SetParseStart", |s, vm, p| {
        set(s, vm, p, SMC, 2, |c| &mut c.start)
    }),
    ("SMC_SetParseEnd", |s, vm, p| {
        set(s, vm, p, SMC, 2, |c| &mut c.end)
    }),
    ("SMC_SetReaders", |s, vm, p| {
        set(s, vm, p, SMC, 2, |c| &mut c.key_value)?;
        set(s, vm, p, SMC, 3, |c| &mut c.new_section)?;
        set(s, vm, p, SMC, 4, |c| &mut c.end_section)
    }),
    ("SMC_SetRawLine", |s, vm, p| {
        set(s, vm, p, SMC, 2, |c| &mut c.raw_line)
    }),
    ("SMC_GetErrorString", |_, vm, p| {
        let i = usize::try_from(vm.param(p, 1)?).ok();
        let Some(text) = i.and_then(|i| *SMC_ERRORS.get(i)?) else {
            return Ok(0);
        };
        let (out, max) = (vm.param(p, 2)?, vm.param(p, 3)?.max(0) as usize);
        vm.set_bytes(out, text.as_bytes(), max)?;
        Ok(1)
    }),
    ("INI_CreateParser", |s, _, _| create(s, INI)),
    ("INI_DestroyParser", |s, vm, p| s.parsers.ini.destroy(vm, p)),
    ("INI_SetParseStart", |s, vm, p| {
        set(s, vm, p, INI, 2, |c| &mut c.start)
    }),
    ("INI_SetParseEnd", |s, vm, p| {
        set(s, vm, p, INI, 2, |c| &mut c.end)
    }),
    ("INI_SetReaders", |s, vm, p| {
        set(s, vm, p, INI, 2, |c| &mut c.key_value)?;
        set(s, vm, p, INI, 3, |c| &mut c.new_section)
    }),
    ("INI_SetRawLine", |s, vm, p| {
        set(s, vm, p, INI, 2, |c| &mut c.raw_line)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn smc(text: &str) -> (Vec<Event>, i32) {
        let mut out = Vec::new();
        let (error, ..) = read_smc(text.as_bytes(), |e, _| {
            if !matches!(e, Event::RawLine(_)) {
                out.push(e);
            }
            Ok(true)
        });
        (out, error)
    }

    #[test]
    fn sections_and_pairs() {
        let text = "/* a\n b */ \"Core\"\n{\n \"key\" \"v \\\"1\\\"\" // no\n sub\n {\n a b c ; x\n }\n}\n";
        let pair = |k: &str, v: &str| Event::Pair(k.into(), v.into());
        let want = vec![
            Event::Section("Core".into()),
            pair("key", "v \"1\""),
            Event::Section("sub".into()),
            pair("a", "b c"),
            Event::End,
            Event::End,
        ];
        assert_eq!(smc(text), (want, smc_error::OKAY));
    }

    #[test]
    fn broken_files_give_their_error() {
        for (text, error) in [
            ("{", smc_error::NO_SECTION_NAME),
            ("a\n{", smc_error::BEGIN_WITHOUT_END),
            ("}", smc_error::END_WITHOUT_BEGIN),
            ("a b\n", smc_error::PROPERTY_OUTSIDE),
            ("\"a\" b {", smc_error::EXTRA_AFTER_SECTION),
            ("a\n{\nb }", smc_error::TOKENS_BEFORE_END),
        ] {
            assert_eq!(smc(text).1, error, "{text}");
        }
    }

    #[test]
    fn ini_lines() {
        assert_eq!(clean_ini(b" a = \"x;y\" ; z\r\n"), b"a = \"x;y\"");
        let line = parse_ini(b"a key = \"x;y\"");
        let IniLine::Pair {
            key, value, quotes, ..
        } = line
        else {
            panic!("a pair");
        };
        assert_eq!(
            (&key[..], &value[..], quotes),
            (&b"a key"[..], &b"x;y"[..], true)
        );
    }
}
