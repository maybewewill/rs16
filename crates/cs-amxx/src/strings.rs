//! `string.inc`, `core.inc` and `float.inc` natives. Strings are bytes, as in the original.

use std::sync::OnceLock;

use crate::natives::AmxxHostState;
use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm, fitting};

type Res = Result<i32, AmxError>;

/// C `isspace`.
pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | 9..=13)
}

fn len_param(vm: &PawnVm, p: i32, index: usize) -> Result<usize, AmxError> {
    Ok(vm.param(p, index)?.max(0) as usize)
}

/// C `strtol`: the value and how many bytes were read.
pub(crate) fn strtol(s: &[u8], base: u32) -> (i32, usize) {
    let mut i = s.iter().take_while(|&&b| is_space(b)).count();
    let neg = s.get(i) == Some(&b'-');
    if matches!(s.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let mut base = base;
    let hex = s.get(i) == Some(&b'0')
        && matches!(s.get(i + 1), Some(b'x' | b'X'))
        && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit);
    if hex && (base == 0 || base == 16) {
        i += 2;
        base = 16;
    } else if base == 0 {
        base = if s.get(i) == Some(&b'0') { 8 } else { 10 };
    }
    let start = i;
    let mut v = 0i64;
    while let Some(d) = s
        .get(i)
        .and_then(|&b| (b as char).to_digit(base.clamp(2, 36)))
    {
        v = (v * i64::from(base) + i64::from(d)).min(1 << 40);
        i += 1;
    }
    if i == start {
        return (0, 0);
    }
    let v = if neg { -v } else { v };
    (v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32, i)
}

/// C `strtod`: the value and how many bytes were read.
pub(crate) fn strtof(s: &[u8]) -> (f32, usize) {
    let lead = s.iter().take_while(|&&b| is_space(b)).count();
    let rest = &s[lead..];
    let mut end = usize::from(matches!(rest.first(), Some(b'-' | b'+')));
    let digits = |from: usize| {
        rest[from.min(rest.len())..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let int = digits(end);
    end += int;
    let mut frac = 0;
    if rest.get(end) == Some(&b'.') {
        frac = digits(end + 1);
        if int + frac > 0 {
            end += 1 + frac;
        }
    }
    if int + frac == 0 {
        return (0.0, 0);
    }
    if matches!(rest.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(rest.get(end + 1), Some(b'-' | b'+')));
        let exp = digits(end + 1 + sign);
        if exp > 0 {
            end += 1 + sign + exp;
        }
    }
    let v = std::str::from_utf8(&rest[..end])
        .ok()
        .and_then(|t| t.parse::<f64>().ok())
        .unwrap_or(0.0);
    (v as f32, lead + end)
}

/// The characters of a byte string with their length; bytes that are not UTF-8 stand alone.
fn chars(s: &[u8]) -> impl Iterator<Item = (Option<char>, usize)> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || {
        let rest = s.get(i..).filter(|r| !r.is_empty())?;
        let c = char_at(rest);
        let n = c.map_or(1, char::len_utf8);
        i += n;
        Some((c, n))
    })
}

fn char_at(s: &[u8]) -> Option<char> {
    (1..=4.min(s.len()))
        .find_map(|n| std::str::from_utf8(&s[..n]).ok())
        .and_then(|t| t.chars().next())
}

/// Case-folded bytes, and for every folded byte the offset in the source it came from.
fn fold(s: &[u8]) -> (Vec<u8>, Vec<usize>) {
    let mut out = Vec::with_capacity(s.len());
    let mut from = Vec::with_capacity(s.len() + 1);
    let mut pos = 0;
    let mut buf = [0u8; 4];
    for (c, n) in chars(s) {
        match c {
            Some(c) => {
                for l in c.to_lowercase() {
                    let e = l.encode_utf8(&mut buf).as_bytes();
                    out.extend_from_slice(e);
                    from.resize(out.len(), pos);
                }
            }
            None => {
                out.push(s[pos]);
                from.push(pos);
            }
        }
        pos += n;
    }
    from.push(s.len());
    (out, from)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Offset of `needle` and the offset behind it, both in `hay`.
fn find_range(hay: &[u8], needle: &[u8], ignore_case: bool) -> Option<(usize, usize)> {
    if !ignore_case {
        return find(hay, needle).map(|i| (i, i + needle.len()));
    }
    let (h, from) = fold(hay);
    let (n, _) = fold(needle);
    find(&h, &n).map(|i| (from[i], from[i + n.len()]))
}

/// `CSW`-style result of a comparison: -1, 0, 1.
pub(crate) fn compare(a: &[u8], b: &[u8], ignore_case: bool) -> i32 {
    let ord = if ignore_case {
        fold(a).0.cmp(&fold(b).0)
    } else {
        a.cmp(b)
    };
    ord as i32
}

fn write_back(vm: &mut PawnVm, p: i32, index: usize, s: &[u8], max: usize) -> Res {
    let addr = vm.param(p, index)?;
    Ok(vm.set_bytes(addr, s, max)? as i32)
}

fn contain(vm: &PawnVm, p: i32, ignore_case: bool) -> Res {
    let hay = vm.param_bytes(p, 1)?;
    let needle = vm.param_bytes(p, 2)?;
    if needle.is_empty() {
        return Ok(-1);
    }
    Ok(find_range(&hay, &needle, ignore_case).map_or(-1, |(i, _)| i as i32))
}

fn equal(vm: &PawnVm, p: i32, ignore_case: bool) -> Res {
    let mut a = vm.param_bytes(p, 1)?;
    let mut b = vm.param_bytes(p, 2)?;
    let n = vm.param_or(p, 3, 0)?;
    if n > 0 {
        a.truncate(n as usize);
        b.truncate(n as usize);
    }
    Ok(i32::from(compare(&a, &b, ignore_case) == 0))
}

fn replace_first(vm: &mut PawnVm, p: i32) -> Res {
    let mut text = vm.param_bytes(p, 1)?;
    let max = len_param(vm, p, 2)?;
    let what = vm.param_bytes(p, 3)?;
    let with = vm.param_bytes(p, 4)?;
    if what.is_empty() {
        return Err(AmxError::Native("No search string specified.".into()));
    }
    let new_len = (text.len() + with.len()).saturating_sub(what.len());
    if new_len > max {
        return Err(AmxError::Native(format!(
            "Buffer not big enough ({new_len}>={max})"
        )));
    }
    let Some(i) = find(&text, &what) else {
        return Ok(0);
    };
    text.splice(i..i + what.len(), with);
    write_back(vm, p, 1, &text, max)
}

/// `UTIL_ReplaceEx`: puts `with` in the place of `text[a..b]` and returns where it ends. What
/// follows moves to the end of the buffer; when there is no room for all of it, its first bytes
/// give way.
fn put_in_place(text: &mut Vec<u8>, (a, b): (usize, usize), with: &[u8], max: usize) -> usize {
    let end = a + with.len();
    let new_len = end + text.len() - b;
    if new_len <= max {
        text.splice(a..b, with.iter().copied());
        end
    } else if end >= max {
        text.truncate(a);
        text.extend_from_slice(with);
        text.truncate(fitting(text, max));
        text.len()
    } else {
        text.splice(a..b + new_len - max, with.iter().copied());
        end
    }
}

fn replace_all(vm: &mut PawnVm, p: i32) -> Res {
    let mut text = vm.param_bytes(p, 1)?;
    let max = len_param(vm, p, 2)?;
    let what = vm.param_bytes(p, 3)?;
    let with = vm.param_bytes(p, 4)?;
    let ignore_case = vm.param_or(p, 5, 1)? == 0;
    if what.is_empty() {
        return Err(AmxError::Native(
            "Cannot replace searches of empty strings.".into(),
        ));
    }
    let (mut from, mut count) = (0, 0);
    while let Some((a, b)) = find_range(&text[from..], &what, ignore_case) {
        from = put_in_place(&mut text, (from + a, from + b), &with, max);
        count += 1;
    }
    if count > 0 {
        write_back(vm, p, 1, &text, max)?;
    }
    Ok(count)
}

fn replace_stringex(vm: &mut PawnVm, p: i32) -> Res {
    let mut text = vm.param_bytes(p, 1)?;
    let max = len_param(vm, p, 2)?;
    let mut what = vm.param_bytes(p, 3)?;
    let mut with = vm.param_bytes(p, 4)?;
    if let Ok(n) = usize::try_from(vm.param_or(p, 5, -1)?) {
        what.truncate(n);
    }
    if let Ok(n) = usize::try_from(vm.param_or(p, 6, -1)?) {
        with.truncate(n);
    }
    let ignore_case = vm.param_or(p, 7, 1)? == 0;
    if what.is_empty() {
        return Err(AmxError::Native(
            "Cannot replace searches of empty strings.".into(),
        ));
    }
    let Some(at) = find_range(&text, &what, ignore_case) else {
        return Ok(-1);
    };
    let end = put_in_place(&mut text, at, &with, max);
    write_back(vm, p, 1, &text, max)?;
    Ok(end as i32)
}

fn strtok(vm: &mut PawnVm, p: i32) -> Res {
    let text = vm.param_bytes(p, 1)?;
    let token = vm.param_or(p, 6, i32::from(b' '))? as u8;
    let trim = vm.param_or(p, 7, 0)? != 0;
    let mut s = &text[..];
    if trim {
        s = &s[s.iter().take_while(|&&b| is_space(b)).count()..];
    }
    let at = s.iter().position(|&b| b == token);
    let (mut left, right) = at.map_or((s, &s[s.len()..]), |i| (&s[..i], &s[i + 1..]));
    if trim {
        left = trimmed(left, false, true);
    }
    let (ll, rl) = (len_param(vm, p, 3)?, len_param(vm, p, 5)?);
    write_back(vm, p, 2, left, ll)?;
    write_back(vm, p, 4, right, rl)?;
    Ok(1)
}

fn trimmed(mut s: &[u8], start: bool, end: bool) -> &[u8] {
    while start && s.first().is_some_and(|&b| is_space(b)) {
        s = &s[1..];
    }
    while end && s.last().is_some_and(|&b| is_space(b)) {
        s = &s[..s.len() - 1];
    }
    s
}

fn strtok2(vm: &mut PawnVm, p: i32) -> Res {
    let text = vm.param_bytes(p, 1)?;
    let token = vm.param_or(p, 6, i32::from(b' '))? as u8;
    let trim = vm.param_or(p, 7, 0)?;
    // The token is looked for behind the trimmed start, so " a b" splits after "a".
    let s = trimmed(&text, trim & 1 != 0, false);
    let skipped = text.len() - s.len();
    let at = s.iter().position(|&b| b == token);
    let (left, right) = at.map_or((s, &s[s.len()..]), |i| (&s[..i], &s[i + 1..]));
    let left = trimmed(left, false, trim & 2 != 0);
    let right = trimmed(right, trim & 4 != 0, trim & 8 != 0);
    let (ll, rl) = (len_param(vm, p, 3)?, len_param(vm, p, 5)?);
    write_back(vm, p, 2, left, ll)?;
    write_back(vm, p, 4, right, rl)?;
    Ok(at.map_or(-1, |i| (i + skipped) as i32))
}

/// Cuts the next argument out of `s`: the argument and what follows it. `None`: only spaces.
pub(crate) fn next_arg(s: &[u8], from: usize) -> Option<(Vec<u8>, usize)> {
    let mut i = from.min(s.len());
    while s.get(i).is_some_and(|&b| is_space(b)) {
        i += 1;
    }
    if i >= s.len() {
        return None;
    }
    let mut arg = Vec::new();
    let mut quoted = false;
    while let Some(&b) = s.get(i) {
        if b == b'"' {
            quoted = !quoted;
        } else if !quoted && is_space(b) {
            break;
        } else {
            arg.push(b);
        }
        i += 1;
    }
    Some((arg, i))
}

fn argparse(vm: &mut PawnVm, p: i32) -> Res {
    let text = vm.param_bytes(p, 1)?;
    let pos = vm.param(p, 2)?;
    let max = len_param(vm, p, 4)?;
    let found = usize::try_from(pos).ok().and_then(|i| next_arg(&text, i));
    let (arg, next) = found.map_or((Vec::new(), -1), |(a, i)| (a, i as i32));
    write_back(vm, p, 3, &arg, max)?;
    Ok(next)
}

/// `argbreak`, which `strbreak` is an alias of.
fn argbreak(vm: &mut PawnVm, p: i32) -> Res {
    let text = vm.param_bytes(p, 1)?;
    let (ll, rl) = (len_param(vm, p, 3)?, len_param(vm, p, 5)?);
    let Some((arg, mut i)) = next_arg(&text, 0) else {
        write_back(vm, p, 2, b"", ll)?;
        return Ok(-1);
    };
    while text.get(i).is_some_and(|&b| is_space(b)) {
        i += 1;
    }
    write_back(vm, p, 2, &arg, ll)?;
    write_back(vm, p, 4, &text[i..], rl)?;
    Ok(i as i32)
}

/// `parse(text, arg1, len1, ...)`: a quote starts an argument that ends at the next quote.
fn parse(vm: &mut PawnVm, p: i32) -> Res {
    let text = vm.param_bytes(p, 1)?;
    let argc = vm.param_count(p)?;
    let mut i = 0;
    let mut n = 0;
    let mut out = 2;
    while out < argc {
        while text.get(i).is_some_and(|&b| is_space(b)) {
            i += 1;
        }
        if i >= text.len() {
            break;
        }
        let mut arg = Vec::new();
        let mut quoted = false;
        while let Some(&b) = text.get(i) {
            if b == b'"' {
                quoted = !quoted;
            } else if is_space(b) && !quoted {
                break;
            } else {
                arg.push(b);
            }
            i += 1;
        }
        let max_addr = vm.param(p, out + 1)?;
        let max = vm.read_cell(max_addr)?.max(0) as usize;
        write_back(vm, p, out, &arg, max)?;
        n += 1;
        out += 2;
    }
    Ok(n)
}

fn split_string(vm: &mut PawnVm, p: i32) -> Res {
    let text = vm.param_bytes(p, 1)?;
    let split = vm.param_bytes(p, 2)?;
    let max = len_param(vm, p, 4)?;
    if split.is_empty() {
        return Ok(-1);
    }
    let Some(i) = find(&text, &split) else {
        return Ok(-1);
    };
    write_back(vm, p, 3, &text[..i], max)?;
    Ok((i + split.len()) as i32)
}

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Lower,
    Upper,
    Title,
    First,
}

/// Title case of the digraphs, the only letters where it differs from upper case.
fn title(c: char, out: &mut String) {
    match c {
        'Ǆ' | 'ǅ' | 'ǆ' => out.push('ǅ'),
        'Ǉ' | 'ǈ' | 'ǉ' => out.push('ǈ'),
        'Ǌ' | 'ǋ' | 'ǌ' => out.push('ǋ'),
        'Ǳ' | 'ǲ' | 'ǳ' => out.push('ǲ'),
        'ß' => out.push_str("Ss"),
        c => out.extend(c.to_uppercase()),
    }
}

fn mb_case(vm: &mut PawnVm, p: i32, case: Case) -> Res {
    let src = vm.param_bytes(p, 1)?;
    let max = match vm.param_or(p, 2, 0)? {
        n if n > 0 => n as usize,
        _ => src.len(),
    };
    let mut out = Vec::with_capacity(src.len());
    let (mut in_word, mut first) = (false, true);
    for chunk in src.utf8_chunks() {
        let mut changed = String::with_capacity(chunk.valid().len());
        let mut chars = chunk.valid().chars().peekable();
        while let Some(c) = chars.next() {
            let ends_word = in_word && !chars.peek().is_some_and(|c| c.is_alphabetic());
            let lower = |out: &mut String| match c {
                // A sigma that ends a word has its own small form.
                'Σ' if ends_word => out.push('ς'),
                c => out.extend(c.to_lowercase()),
            };
            match case {
                Case::Lower => lower(&mut changed),
                Case::Upper => changed.extend(c.to_uppercase()),
                Case::First if first => changed.extend(c.to_uppercase()),
                Case::First => changed.push(c),
                Case::Title if in_word => lower(&mut changed),
                Case::Title => title(c, &mut changed),
            }
            in_word = c.is_alphabetic();
            first = false;
        }
        out.extend_from_slice(changed.as_bytes());
        // Bytes that are no character stay as they are.
        out.extend_from_slice(chunk.invalid());
    }
    write_back(vm, p, 1, &out, max)
}

/// Unicode general categories in the bit order of the `UTF8C_*` defines.
const CATEGORIES: [&str; 30] = [
    "Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Mc", "Me", "Nd", "Nl", "No", "Pc", "Pd", "Ps", "Pe", "Pi",
    "Pf", "Po", "Sm", "Sc", "Sk", "So", "Zs", "Zl", "Zp", "Cc", "Cf", "Cs", "Co", "Cn",
];

/// Character ranges of a Unicode general category, sorted.
pub(crate) fn category_ranges(name: &str) -> Vec<(char, char)> {
    use regex_syntax::hir::{Class, HirKind};
    let Ok(hir) = regex_syntax::parse(&format!("\\p{{{name}}}")) else {
        return Vec::new();
    };
    match hir.kind() {
        HirKind::Class(Class::Unicode(c)) => c.iter().map(|r| (r.start(), r.end())).collect(),
        _ => Vec::new(),
    }
}

fn category_bit(c: char) -> u32 {
    static TABLES: OnceLock<Vec<Vec<(char, char)>>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| CATEGORIES.iter().map(|n| category_ranges(n)).collect());
    let inside = |t: &Vec<(char, char)>| {
        t.binary_search_by(|&(a, b)| {
            if c < a {
                std::cmp::Ordering::Greater
            } else if c > b {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
    };
    tables.iter().position(inside).map_or(1 << 29, |i| 1 << i)
}

const UTF8C_COMPATIBILITY: u32 = 0x4000_0000;

/// The POSIX classes the `UTF8C_IS*` flags stand for in the Basic Latin range.
fn posix_class(c: char, flags: u32) -> bool {
    match flags & !UTF8C_COMPATIBILITY {
        0x0200_0000 => c.is_ascii_control(),
        0x0040_0000 => c.is_ascii() && is_space(c as u8),
        0x1040_0000 => matches!(c, ' ' | '\t'),
        0x1000_0700 => c.is_ascii_hexdigit(),
        0x0000_0700 => c.is_ascii_digit(),
        _ => category_bit(c) & flags != 0,
    }
}

fn is_string_category(vm: &mut PawnVm, p: i32) -> Res {
    let mut s = vm.param_bytes(p, 1)?;
    let size = len_param(vm, p, 2)?;
    let flags = vm.param(p, 3)? as u32;
    if size > 1 {
        s.truncate(size);
    }
    let mut ok = 0;
    let mut whole = s.len();
    for (c, n) in chars(&s) {
        let c = c.unwrap_or('\u{FFFD}');
        let hit = if flags & UTF8C_COMPATIBILITY != 0 && c.is_ascii() {
            posix_class(c, flags)
        } else {
            n > 0 && category_bit(c) & flags != 0
        };
        // The original gives a byte that is not UTF-8 no category at all.
        if !hit || (c == '\u{FFFD}' && n == 1) {
            break;
        }
        ok += n;
        if size == 1 {
            whole = n;
            break;
        }
    }
    if vm.param_count(p)? >= 4 {
        let addr = vm.param(p, 4)?;
        vm.write_cell(addr, ok as i32)?;
    }
    Ok(i32::from(ok == whole))
}

/// Bytes of the character that starts with `first` (`UTIL_GetUTF8CharBytes`); it does not look
/// whether a character can start with it.
fn lead_len(first: u8) -> i32 {
    match first {
        _ if first & 0x80 == 0 => 1,
        _ if first & 0x20 == 0 => 2,
        _ if first & 0x10 == 0 => 3,
        _ => 4,
    }
}

fn arg_addr(vm: &PawnVm, index: i32, offset: i32) -> Res {
    let base = vm.caller_params();
    let addr = vm.param(base, index.max(0) as usize + 1)?;
    Ok(addr.wrapping_add(offset.wrapping_mul(4)))
}

fn f(vm: &PawnVm, p: i32, index: usize) -> Result<f64, AmxError> {
    Ok(f64::from(vm.param_f32(p, index)?))
}

fn fret(v: f64) -> Res {
    Ok((v as f32).to_bits() as i32)
}

/// `anglemode`: 0 radian, 1 degrees, 2 grades.
fn to_radian(v: f64, mode: i32) -> f64 {
    match mode {
        1 => v.to_radians(),
        2 => v * std::f64::consts::PI / 200.0,
        _ => v,
    }
}

fn from_radian(v: f64, mode: i32) -> f64 {
    match mode {
        1 => v.to_degrees(),
        2 => v * 200.0 / std::f64::consts::PI,
        _ => v,
    }
}

fn trig(vm: &PawnVm, p: i32, g: fn(f64) -> f64) -> Res {
    fret(g(to_radian(f(vm, p, 1)?, vm.param_or(p, 2, 0)?)))
}

fn arc(vm: &PawnVm, p: i32, g: fn(f64) -> f64) -> Res {
    fret(from_radian(g(f(vm, p, 1)?), vm.param_or(p, 2, 0)?))
}

fn write_ref(vm: &mut PawnVm, p: i32, index: usize, v: i32) -> Result<(), AmxError> {
    if vm.param_count(p)? >= index {
        let a = vm.param(p, index)?;
        vm.write_cell(a, v)?;
    }
    Ok(())
}

fn ascii_test(vm: &PawnVm, p: i32, g: fn(u8) -> bool) -> Res {
    Ok(i32::from(u8::try_from(vm.param(p, 1)?).is_ok_and(g)))
}

fn map_ascii(vm: &mut PawnVm, p: i32, g: fn(&u8) -> u8) -> Res {
    let s: Vec<u8> = vm.param_bytes(p, 1)?.iter().map(g).collect();
    write_back(vm, p, 1, &s, s.len())
}

/// The block of arguments a `vformat` or `vdformat` works on starts at argument `first`.
pub(crate) fn check_vararg(vm: &PawnVm, base: i32, first: i32) -> Result<usize, AmxError> {
    let count = vm.param_count(base)? as i32;
    if first < 1 || first > count + 1 {
        return Err(AmxError::Native(format!(
            "Invalid vararg parameter passed: {first}"
        )));
    }
    Ok(first as usize)
}

fn vformat(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    let base = vm.caller_params();
    let first = check_vararg(vm, base, vm.param(p, 4)?)?;
    let template = vm.param_bytes(p, 3)?;
    let text = s.format_template(vm, &template, base, first, None)?;
    let max = len_param(vm, p, 2)?;
    write_back(vm, p, 1, &text, max)
}

fn format_args(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    let base = vm.caller_params();
    let pos = vm.param_or(p, 3, 0)?;
    let first = check_vararg(vm, base, pos + 1)?;
    let template = vm.param_bytes(base, first)?;
    let text = s.format_template(vm, &template, base, first + 1, None)?;
    let max = len_param(vm, p, 2)?;
    write_back(vm, p, 1, &text, max)
}

fn format(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    let text = s.format(vm, p, 3, 4, None)?;
    let max = len_param(vm, p, 2)?;
    write_back(vm, p, 1, &text, max)
}

/// `fmt` returns an array: the compiler passes its address behind the counted arguments.
fn fmt(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    let text = s.format(vm, p, 1, 2, None)?;
    let out = vm.param_count(p)? + 1;
    write_back(vm, p, out, &text, 255)
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("strlen", |_, vm, p| Ok(vm.param_bytes(p, 1)?.len() as i32)),
    ("contain", |_, vm, p| contain(vm, p, false)),
    ("containi", |_, vm, p| contain(vm, p, true)),
    ("strfind", |_, vm, p| {
        let hay = vm.param_bytes(p, 1)?;
        let needle = vm.param_bytes(p, 2)?;
        let ignore_case = vm.param_or(p, 3, 0)? != 0;
        let from = vm.param_or(p, 4, 0)?;
        let Some(rest) = usize::try_from(from).ok().and_then(|i| hay.get(i..)) else {
            return Ok(-1);
        };
        Ok(find_range(rest, &needle, ignore_case).map_or(-1, |(i, _)| i as i32 + from))
    }),
    ("replace", |_, vm, p| replace_first(vm, p)),
    ("replace_string", |_, vm, p| replace_all(vm, p)),
    ("replace_all", |_, vm, p| replace_all(vm, p)),
    ("replace_stringex", |_, vm, p| replace_stringex(vm, p)),
    ("add", |_, vm, p| {
        let mut text = vm.param_bytes(p, 1)?;
        let max = len_param(vm, p, 2)?;
        let mut src = vm.param_bytes(p, 3)?;
        if let n @ 1.. = vm.param_or(p, 4, 0)? {
            src.truncate(n as usize);
        }
        text.extend(src);
        write_back(vm, p, 1, &text, max)
    }),
    ("strcat", |_, vm, p| {
        let mut text = vm.param_bytes(p, 1)?;
        text.extend(vm.param_bytes(p, 2)?);
        let max = len_param(vm, p, 3)?;
        write_back(vm, p, 1, &text, max)
    }),
    ("copy", |_, vm, p| {
        let src = vm.param_bytes(p, 3)?;
        let max = len_param(vm, p, 2)?;
        write_back(vm, p, 1, &src, max)
    }),
    ("copyc", |_, vm, p| {
        let src = vm.param_bytes(p, 3)?;
        let stop = vm.param(p, 4)? as u8;
        let end = src.iter().position(|&b| b == stop).unwrap_or(src.len());
        let max = len_param(vm, p, 2)?;
        write_back(vm, p, 1, &src[..end], max)
    }),
    ("setc", |_, vm, p| {
        let (addr, n, c) = (vm.param(p, 1)?, vm.param(p, 2)?, vm.param(p, 3)?);
        for i in 0..n {
            vm.write_cell(addr.wrapping_add(i * 4), c)?;
        }
        Ok(1)
    }),
    ("equal", |_, vm, p| equal(vm, p, false)),
    ("equali", |_, vm, p| equal(vm, p, true)),
    ("strcmp", |_, vm, p| {
        let (a, b) = (vm.param_bytes(p, 1)?, vm.param_bytes(p, 2)?);
        Ok(compare(&a, &b, vm.param_or(p, 3, 0)? != 0))
    }),
    ("strncmp", |_, vm, p| {
        let (mut a, mut b) = (vm.param_bytes(p, 1)?, vm.param_bytes(p, 2)?);
        let n = len_param(vm, p, 3)?;
        a.truncate(n);
        b.truncate(n);
        Ok(compare(&a, &b, vm.param_or(p, 4, 0)? != 0))
    }),
    ("num_to_str", |_, vm, p| {
        let s = vm.param(p, 1)?.to_string();
        let max = len_param(vm, p, 3)?;
        write_back(vm, p, 2, s.as_bytes(), max)
    }),
    ("str_to_num", |_, vm, p| {
        Ok(strtol(&vm.param_bytes(p, 1)?, 10).0)
    }),
    ("strtol", |_, vm, p| {
        let base = vm.param_or(p, 3, 0)?;
        if base != 0 && !(2..=36).contains(&base) {
            return Err(AmxError::Native(format!(
                "Base \"{base}\" is not allowed. Must be between 2 and 36 (or 0)."
            )));
        }
        let (v, n) = strtol(&vm.param_bytes(p, 1)?, base as u32);
        write_ref(vm, p, 2, n as i32)?;
        Ok(v)
    }),
    ("strtof", |_, vm, p| {
        let (v, n) = strtof(&vm.param_bytes(p, 1)?);
        write_ref(vm, p, 2, n as i32)?;
        Ok(v.to_bits() as i32)
    }),
    ("float_to_str", |_, vm, p| {
        let s = format!("{:.6}", f(vm, p, 1)?);
        let max = len_param(vm, p, 3)?;
        write_back(vm, p, 2, s.as_bytes(), max)
    }),
    ("str_to_float", |_, vm, p| {
        Ok(strtof(&vm.param_bytes(p, 1)?).0.to_bits() as i32)
    }),
    ("floatstr", |_, vm, p| {
        Ok(strtof(&vm.param_bytes(p, 1)?).0.to_bits() as i32)
    }),
    ("parse", |_, vm, p| parse(vm, p)),
    ("strtok", |_, vm, p| strtok(vm, p)),
    ("strtok2", |_, vm, p| strtok2(vm, p)),
    ("argparse", |_, vm, p| argparse(vm, p)),
    ("argbreak", |_, vm, p| argbreak(vm, p)),
    ("strbreak", |_, vm, p| argbreak(vm, p)),
    ("split_string", |_, vm, p| split_string(vm, p)),
    ("trim", |_, vm, p| {
        let s = vm.param_bytes(p, 1)?;
        let kept = trimmed(&s, true, true);
        write_back(vm, p, 1, kept, s.len())?;
        // The include promises the bytes written; AMXX returns the bytes removed.
        Ok((s.len() - kept.len()) as i32)
    }),
    ("remove_quotes", |_, vm, p| {
        let s = vm.param_bytes(p, 1)?;
        let Some(rest) = s.strip_prefix(b"\"") else {
            return Ok(0);
        };
        // The end of a line of a file with CR LF goes, too, quote or not.
        let line = rest.strip_suffix(b"\r").unwrap_or(rest);
        let inner = line.strip_suffix(b"\"");
        if let Some(inner) = inner {
            write_back(vm, p, 1, inner, s.len())?;
        } else if line.len() < rest.len() {
            write_back(vm, p, 1, &s[..s.len() - 1], s.len())?;
        }
        Ok(i32::from(inner.is_some()))
    }),
    ("strtolower", |_, vm, p| {
        map_ascii(vm, p, u8::to_ascii_lowercase)
    }),
    ("strtoupper", |_, vm, p| {
        map_ascii(vm, p, u8::to_ascii_uppercase)
    }),
    ("mb_strtolower", |_, vm, p| mb_case(vm, p, Case::Lower)),
    ("mb_strtoupper", |_, vm, p| mb_case(vm, p, Case::Upper)),
    ("mb_strtotitle", |_, vm, p| mb_case(vm, p, Case::Title)),
    ("mb_ucfirst", |_, vm, p| mb_case(vm, p, Case::First)),
    ("ucfirst", |_, vm, p| {
        let a = vm.param(p, 1)?;
        match u8::try_from(vm.read_cell(a)?) {
            Ok(c) if c.is_ascii_alphabetic() => {
                vm.write_cell(a, i32::from(c.to_ascii_uppercase()))?;
                Ok(1)
            }
            _ => Ok(0),
        }
    }),
    ("is_string_category", |_, vm, p| is_string_category(vm, p)),
    ("isdigit", |_, vm, p| {
        ascii_test(vm, p, |b| b.is_ascii_digit())
    }),
    ("isalpha", |_, vm, p| {
        ascii_test(vm, p, |b| b.is_ascii_alphabetic())
    }),
    ("isalnum", |_, vm, p| {
        ascii_test(vm, p, |b| b.is_ascii_alphanumeric())
    }),
    ("isspace", |_, vm, p| ascii_test(vm, p, is_space)),
    ("is_char_upper", |_, vm, p| {
        ascii_test(vm, p, |b| b.is_ascii_uppercase())
    }),
    ("is_char_lower", |_, vm, p| {
        ascii_test(vm, p, |b| b.is_ascii_lowercase())
    }),
    ("is_char_mb", |_, vm, p| {
        let bytes = lead_len(vm.param(p, 1)? as u8);
        Ok(if bytes == 1 { 0 } else { bytes })
    }),
    ("get_char_bytes", |_, vm, p| {
        let first = vm.read_cell(vm.param(p, 1)?)? as u8;
        Ok(lead_len(first))
    }),
    ("format", format),
    ("formatex", format),
    ("fmt", fmt),
    ("vformat", vformat),
    ("format_args", format_args),
    // core.inc
    ("heapspace", |_, vm, _| Ok(vm.free_bytes())),
    ("funcidx", |_, vm, p| {
        let name = vm.param_string(p, 1)?;
        Ok(vm.find_public(&name).map_or(-1, |i| i as i32))
    }),
    ("numargs", |_, vm, _| {
        Ok(vm.param_count(vm.caller_params())? as i32)
    }),
    ("getarg", |_, vm, p| {
        let a = arg_addr(vm, vm.param(p, 1)?, vm.param_or(p, 2, 0)?)?;
        vm.read_cell(a)
    }),
    ("setarg", |_, vm, p| {
        let a = arg_addr(vm, vm.param(p, 1)?, vm.param(p, 2)?)?;
        let v = vm.param(p, 3)?;
        vm.write_cell(a, v)?;
        Ok(1)
    }),
    ("tolower", |_, vm, p| {
        let c = vm.param(p, 1)?;
        Ok(u8::try_from(c).map_or(c, |b| i32::from(b.to_ascii_lowercase())))
    }),
    ("toupper", |_, vm, p| {
        let c = vm.param(p, 1)?;
        Ok(u8::try_from(c).map_or(c, |b| i32::from(b.to_ascii_uppercase())))
    }),
    ("swapchars", |_, vm, p| Ok(vm.param(p, 1)?.swap_bytes())),
    ("random", |s, vm, p| {
        let max = vm.param(p, 1)?;
        let r = (s.next_rng_u64() >> 33) as i32;
        Ok(if max > 0 { r % max } else { r })
    }),
    ("min", |_, vm, p| Ok(vm.param(p, 1)?.min(vm.param(p, 2)?))),
    ("max", |_, vm, p| Ok(vm.param(p, 1)?.max(vm.param(p, 2)?))),
    ("clamp", |_, vm, p| {
        let (v, lo, hi) = (
            vm.param(p, 1)?,
            vm.param_or(p, 2, i32::MIN)?,
            vm.param_or(p, 3, i32::MAX)?,
        );
        if lo > hi {
            return Err(AmxError::Native("Invalid clamp range".into()));
        }
        Ok(v.clamp(lo, hi))
    }),
    ("power", |_, vm, p| {
        let (v, e) = (vm.param(p, 1)?, vm.param(p, 2)?);
        Ok(u32::try_from(e).map_or(0, |e| v.wrapping_pow(e)))
    }),
    ("sqroot", |_, vm, p| {
        Ok(f64::from(vm.param(p, 1)?.max(0)).sqrt() as i32)
    }),
    ("tickcount", |s, vm, p| {
        write_ref(vm, p, 1, 1000)?;
        Ok((s.started.elapsed_us() / 1000) as i32)
    }),
    // float.inc
    ("floatfract", |_, vm, p| {
        let v = f(vm, p, 1)?;
        fret(v - v.floor())
    }),
    ("floatlog", |_, vm, p| {
        let (v, b) = (f(vm, p, 1)?, f(vm, p, 2)?);
        if v <= 0.0 || b <= 0.0 {
            return Err(AmxError::Native("Invalid logarithm argument".into()));
        }
        fret(if b == 10.0 {
            v.log10()
        } else {
            v.ln() / b.ln()
        })
    }),
    ("floatsin", |_, vm, p| trig(vm, p, f64::sin)),
    ("floatcos", |_, vm, p| trig(vm, p, f64::cos)),
    ("floattan", |_, vm, p| trig(vm, p, f64::tan)),
    ("floatsinh", |_, vm, p| trig(vm, p, f64::sinh)),
    ("floatcosh", |_, vm, p| trig(vm, p, f64::cosh)),
    ("floattanh", |_, vm, p| trig(vm, p, f64::tanh)),
    ("floatasin", |_, vm, p| arc(vm, p, f64::asin)),
    ("floatacos", |_, vm, p| arc(vm, p, f64::acos)),
    ("floatatan", |_, vm, p| arc(vm, p, f64::atan)),
    ("floatatan2", |_, vm, p| {
        fret(from_radian(
            f(vm, p, 1)?.atan2(f(vm, p, 2)?),
            vm.param_or(p, 3, 0)?,
        ))
    }),
];
