//! What texts need: which letters are what, formatting, and the change between texts and bytes.

use crate::bigint::BigInt;
use crate::builtins::Args;
use crate::error::PyError;
use crate::format::{self, Amount, Percent, PercentPiece, Piece, Step};
use crate::number::Num;
use crate::value::{HeapObj, Kind, PyVal};
use crate::vm::{Host, MAX_STR_LEN, PyVm, Res};

/// Where the digits of the scripts begin, each ten in a row.
const ZEROS: [u32; 49] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6,
    0x1e950, 0x1fbf0,
];

/// The value of a decimal digit of any script.
pub fn digit(c: char) -> Option<u32> {
    let code = c as u32;
    if code < 0x660 {
        return c.to_digit(10);
    }
    let zero = ZEROS.iter().rev().find(|zero| **zero <= code)?;
    Some(code - zero).filter(|n| *n < 10)
}

/// A digit that is not for counting on: `²`, `①`.
fn small_digit(c: char) -> bool {
    matches!(c as u32,
        0xb2 | 0xb3 | 0xb9 | 0x2070 | 0x2074..=0x2079 | 0x2080..=0x2089 | 0x1369..=0x1371
        | 0x19da | 0x2460..=0x2468 | 0x2474..=0x247c | 0x2488..=0x2490 | 0x24ea | 0x24f5..=0x24fd
        | 0x24ff | 0x2776..=0x277e | 0x2780..=0x2788 | 0x278a..=0x2792)
}

pub fn is_digit(c: char) -> bool {
    digit(c).is_some() || small_digit(c)
}

pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Whether `repr` shows the letter as it is.
pub fn is_printable(c: char) -> bool {
    match c.is_ascii() {
        true => (' '..='~').contains(&c),
        false => format!("a{c}").escape_debug().count() == 2,
    }
}

/// The text with all letters outside of ASCII written with a backslash.
pub fn ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c as u32 {
            0..=0x7f => out.push(c),
            n @ 0..=0xff => out.push_str(&format!("\\x{n:02x}")),
            n @ 0..=0xffff => out.push_str(&format!("\\u{n:04x}")),
            n => out.push_str(&format!("\\U{n:08x}")),
        }
    }
    out
}

/// The letter as the first one of a title.
pub fn title_letter(c: char, out: &mut String) {
    let special = match c {
        'Ǆ' | 'ǅ' | 'ǆ' => Some('ǅ'),
        'Ǉ' | 'ǈ' | 'ǉ' => Some('ǈ'),
        'Ǌ' | 'ǋ' | 'ǌ' => Some('ǋ'),
        'Ǳ' | 'ǲ' | 'ǳ' => Some('ǲ'),
        _ => None,
    };
    if let Some(c) = special {
        out.push(c);
        return;
    }
    let mut upper = c.to_uppercase();
    out.extend(upper.next());
    // `ß` is `Ss` in front of a word.
    out.extend(upper.flat_map(char::to_lowercase));
}

fn cased(c: char) -> bool {
    c.is_lowercase() || c.is_uppercase() || matches!(c, 'ǅ' | 'ǈ' | 'ǋ' | 'ǲ')
}

pub fn title(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for c in text.chars() {
        match inside {
            true => out.extend(c.to_lowercase()),
            false => title_letter(c, &mut out),
        }
        inside = cased(c);
    }
    out
}

pub fn is_title(text: &str) -> bool {
    let (mut inside, mut any) = (false, false);
    for c in text.chars() {
        let upper = c.is_uppercase() || matches!(c, 'ǅ' | 'ǈ' | 'ǋ' | 'ǲ');
        if upper && inside || c.is_lowercase() && !inside {
            return false;
        }
        inside = cased(c);
        any |= inside;
    }
    any
}

/// Whether there is a letter with two cases, and none that `other` holds of.
pub fn all_cased(text: &str, other: impl Fn(char) -> bool) -> bool {
    text.chars().any(cased) && !text.chars().any(other)
}

/// Lines of a text, with their ends if `keep`.
pub fn lines(text: &str, keep: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let breaks = matches!(
            c,
            '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'..='\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if !breaks {
            continue;
        }
        if c == '\r' && chars.peek().is_some_and(|(_, c)| *c == '\n') {
            chars.next();
        }
        let next = chars.peek().map_or(text.len(), |(at, _)| *at);
        out.push(text[start..if keep { next } else { at }].to_string());
        start = next;
    }
    if start < text.len() {
        out.push(text[start..].to_string());
    }
    out
}

/// The codecs that plugins have.
#[derive(Clone, Copy, PartialEq)]
enum Codec {
    Utf8,
    Ascii,
    Latin1,
}

/// Where `str.format` takes its values from.
struct Fields<'a> {
    pos: &'a [PyVal],
    named: &'a [(crate::value::Name, PyVal)],
    /// Of `str.format_map`.
    map: Option<&'a PyVal>,
    /// The number of the next `{}`; `None` once a field had a number.
    next: Option<usize>,
    /// A field had none.
    counted: bool,
}

impl PyVm {
    fn codec(&self, name: &str) -> Res<Codec> {
        let plain = name.to_ascii_lowercase().replace(['_', ' '], "-");
        Ok(match plain.as_str() {
            "utf-8" | "utf8" | "u8" | "utf" | "cp65001" => Codec::Utf8,
            "ascii" | "us-ascii" | "646" => Codec::Ascii,
            "latin-1" | "latin1" | "iso-8859-1" | "iso8859-1" | "l1" | "8859" | "cp819"
            | "latin" => Codec::Latin1,
            _ => {
                let known = [
                    "utf", "cp", "windows", "koi", "iso", "mac", "gb", "big5", "euc", "shift",
                ];
                let more = match known.iter().any(|k| plain.starts_with(k)) {
                    true => " (plugins have utf-8, ascii and latin-1)",
                    false => "",
                };
                return Err(
                    self.runtime_err("LookupError", format!("unknown encoding: {name}{more}"))
                );
            }
        })
    }

    pub(crate) fn encode(&mut self, text: &str, name: &str, errors: &str) -> Res {
        let codec = self.codec(name)?;
        self.made(text.len())?;
        if codec == Codec::Utf8 || text.is_ascii() {
            return self.new_obj(HeapObj::Bytes(text.as_bytes().into()));
        }
        let (most, name) = match codec {
            Codec::Latin1 => (256, "latin-1"),
            _ => (128, "ascii"),
        };
        let mut out = Vec::with_capacity(text.len());
        let chars: Vec<char> = text.chars().collect();
        for (at, c) in chars.iter().enumerate() {
            let code = *c as u32;
            if code < most {
                out.push(code as u8);
                continue;
            }
            match errors {
                "strict" => {
                    let bad = chars[at..]
                        .iter()
                        .take_while(|c| **c as u32 >= most)
                        .count();
                    let what = match bad {
                        1 => format!("character '{}' in position {at}", ascii(&c.to_string())),
                        n => format!("characters in position {at}-{}", at + n - 1),
                    };
                    let why =
                        format!("'{name}' codec can't encode {what}: ordinal not in range({most})");
                    return Err(self.runtime_err("UnicodeEncodeError", why));
                }
                "ignore" => {}
                "replace" => out.push(b'?'),
                "backslashreplace" => out.extend(ascii(&c.to_string()).bytes()),
                "xmlcharrefreplace" => out.extend(format!("&#{code};").bytes()),
                other => return Err(self.no_handler(other)),
            }
        }
        self.new_obj(HeapObj::Bytes(out.into()))
    }

    fn no_handler(&self, name: &str) -> PyError {
        self.runtime_err(
            "LookupError",
            format!("unknown error handler name '{name}'"),
        )
    }

    pub(crate) fn decode(&mut self, bytes: &[u8], name: &str, errors: &str) -> Res {
        let codec = self.codec(name)?;
        self.made(bytes.len())?;
        if codec == Codec::Latin1 {
            return self.new_text(bytes.iter().map(|b| char::from(*b)).collect());
        }
        let mut out = String::with_capacity(bytes.len());
        let mut at = 0;
        while at < bytes.len() {
            let (good, bad, why) = match codec {
                Codec::Utf8 => match std::str::from_utf8(&bytes[at..]) {
                    Ok(_) => (bytes.len() - at, 0, ""),
                    Err(error) => {
                        let good = error.valid_up_to();
                        let first = bytes[at + good];
                        let why = match error.error_len() {
                            None => "unexpected end of data",
                            Some(_) if matches!(first, 0x80..=0xc1 | 0xf5..=0xff) => {
                                "invalid start byte"
                            }
                            Some(_) => "invalid continuation byte",
                        };
                        (
                            good,
                            error.error_len().unwrap_or(bytes.len() - at - good),
                            why,
                        )
                    }
                },
                _ => {
                    let good = bytes[at..].iter().take_while(|b| b.is_ascii()).count();
                    let bad = usize::from(at + good < bytes.len());
                    (good, bad, "ordinal not in range(128)")
                }
            };
            out.push_str(std::str::from_utf8(&bytes[at..at + good]).unwrap_or(""));
            at += good;
            if bad == 0 {
                continue;
            }
            match errors {
                "strict" => {
                    let name = if codec == Codec::Utf8 {
                        "utf-8"
                    } else {
                        "ascii"
                    };
                    let what = match bad {
                        1 => format!("byte 0x{:02x} in position {at}", bytes[at]),
                        n => format!("bytes in position {at}-{}", at + n - 1),
                    };
                    let why = format!("'{name}' codec can't decode {what}: {why}");
                    return Err(self.runtime_err("UnicodeDecodeError", why));
                }
                "ignore" => {}
                "replace" => out.push('\u{fffd}'),
                "backslashreplace" => {
                    for byte in &bytes[at..at + bad] {
                        out.push_str(&format!("\\x{byte:02x}"));
                    }
                }
                other => return Err(self.no_handler(other)),
            }
            at += bad;
        }
        self.new_text(out)
    }

    // Formatting

    /// `format(value, spec)`, with `!r` and the like done first.
    pub(crate) fn formatted(
        &mut self,
        value: PyVal,
        conversion: Option<char>,
        spec: &str,
        mut host: Host,
    ) -> Res<String> {
        let value = match conversion {
            None => value,
            Some('s') => PyVal::Str(self.text_of(&value, false, host.as_deref_mut())?),
            Some('r') => PyVal::Str(self.text_of(&value, true, host.as_deref_mut())?),
            Some('a') => PyVal::Str(ascii(&self.text_of(&value, true, host.as_deref_mut())?)),
            Some(other) => {
                return Err(self.value_err(format!("Unknown conversion specifier {other}")));
            }
        };
        if matches!(
            self.heap.of(&value),
            Some(HeapObj::Instance(_) | HeapObj::Class(_))
        ) {
            let args = vec![PyVal::text(spec)];
            if let Some(text) =
                self.call_special(&value, "__format__", args, host.as_deref_mut())?
            {
                return match self.plain(text) {
                    PyVal::Str(text) => Ok(text),
                    other => {
                        let of = self.type_name(&other);
                        Err(self.type_err(format!("__format__ must return a str, not {of}")))
                    }
                };
            }
        }
        self.format_plain(&value, spec, host)
    }

    /// The same without asking a `__format__`.
    pub(crate) fn format_plain(&mut self, value: &PyVal, spec: &str, host: Host) -> Res<String> {
        if spec.is_empty() {
            return self.text_of(value, false, host);
        }
        let inner = self.plain(value.clone());
        let done = match (&inner, self.num(&inner)) {
            (PyVal::Str(text), _) => {
                self.consume_fuel(text.len() as u64 / 4096)?;
                format::format_str(text, spec)
            }
            (_, Some(Num::Float(x))) => format::format_float(x, spec),
            (_, Some(n)) => {
                let of = if matches!(inner, PyVal::Bool(_)) {
                    "bool"
                } else {
                    "int"
                };
                let n = n.big().unwrap_or_default();
                self.consume_fuel(n.parts() as u64 * n.parts() as u64 / 256)?;
                format::format_int(&n, spec, of)
            }
            _ => {
                let of = self.type_name(value);
                let why = format!("unsupported format string passed to {of}.__format__");
                return Err(self.type_err(why));
            }
        };
        done.map_err(|why| match why.as_str() {
            "int too large to convert to float" | "Python int too large to convert to C long" => {
                self.runtime_err("OverflowError", why)
            }
            _ if why.starts_with("%c arg") => self.runtime_err("OverflowError", why),
            format::TOO_LONG => self.runtime_err("MemoryError", why),
            _ => self.value_err(why),
        })
    }

    /// `text.format(*args, **named)`.
    pub(crate) fn str_format(
        &mut self,
        text: &str,
        args: &Args,
        map: Option<&PyVal>,
        host: Host,
    ) -> Res {
        let mut fields = Fields {
            pos: &args.pos,
            named: &args.named,
            map,
            next: Some(0),
            counted: false,
        };
        let out = self.fill(text, &mut fields, 2, host)?;
        self.new_text(out)
    }

    fn fill(
        &mut self,
        text: &str,
        fields: &mut Fields<'_>,
        deep: usize,
        mut host: Host,
    ) -> Res<String> {
        if deep == 0 {
            return Err(self.value_err("Max string recursion exceeded"));
        }
        self.consume_fuel(text.len() as u64 / 64)?;
        let mut out = String::new();
        for piece in format::pieces(text).map_err(|why| self.value_err(why))? {
            let (name, conversion, spec) = match piece {
                Piece::Text(text) => {
                    out.push_str(&text);
                    continue;
                }
                Piece::Field {
                    name,
                    conversion,
                    spec,
                } => (name, conversion, spec),
            };
            self.consume_fuel(1)?;
            let value = self.field(&name, fields, host.as_deref_mut())?;
            let spec = match spec.contains(['{', '}']) {
                true => self.fill(&spec, fields, deep - 1, host.as_deref_mut())?,
                false => spec,
            };
            out.push_str(&self.formatted(value, conversion, &spec, host.as_deref_mut())?);
            if out.len() > MAX_STR_LEN {
                return Err(self.too_long(out.len()));
            }
        }
        Ok(out)
    }

    fn field(&mut self, name: &str, fields: &mut Fields<'_>, mut host: Host) -> Res {
        let (first, steps) = format::steps(name).map_err(|why| self.value_err(why))?;
        let by_number = !first.is_empty() && first.bytes().all(|b| b.is_ascii_digit());
        let place = if first.is_empty() {
            let Some(next) = fields.next else {
                let why = "cannot switch from manual field specification to automatic field \
                           numbering";
                return Err(self.value_err(why));
            };
            fields.counted = true;
            fields.next = Some(next + 1);
            Some(next)
        } else if by_number {
            if fields.counted {
                let why = "cannot switch from automatic field numbering to manual field \
                           specification";
                return Err(self.value_err(why));
            }
            fields.next = None;
            let place = first.parse::<usize>();
            Some(place.map_err(|_| self.value_err("Too many decimal digits in format string"))?)
        } else {
            None
        };
        let mut value = match (place, fields.map) {
            (Some(_), Some(_)) => {
                return Err(self.value_err("Format string contains positional fields"));
            }
            (Some(at), None) => match fields.pos.get(at) {
                Some(value) => value.clone(),
                None => {
                    let why =
                        format!("Replacement index {at} out of range for positional args tuple");
                    return Err(self.runtime_err("IndexError", why));
                }
            },
            (None, Some(map)) => self.get_item(map, &PyVal::Str(first), host.as_deref_mut())?,
            (None, None) => match fields.named.iter().find(|(n, _)| **n == *first) {
                Some((_, value)) => value.clone(),
                None => return Err(self.err_with("KeyError", vec![PyVal::Str(first)])),
            },
        };
        for step in steps {
            value = match step {
                Step::Attr(name) => self.get_attr(&value, &name, host.as_deref_mut())?,
                Step::Item(name) => {
                    let idx = match name.parse::<i64>() {
                        Ok(n) if name.bytes().all(|b| b.is_ascii_digit()) => PyVal::Int(n),
                        _ => PyVal::Str(name),
                    };
                    self.get_item(&value, &idx, host.as_deref_mut())?
                }
            };
        }
        Ok(value)
    }

    /// `text % values`.
    pub(crate) fn percent(&mut self, text: &str, values: &PyVal, mut host: Host) -> Res<String> {
        self.consume_fuel(text.len() as u64 / 64)?;
        let pieces = format::percent_pieces(text).map_err(|why| self.value_err(why))?;
        let object = matches!(self.heap.of(values), Some(HeapObj::Instance(_)));
        let mapping = match self.kind_of(values) {
            Kind::Dict | Kind::List | Kind::Range | Kind::Bytes => true,
            Kind::Object => object && self.special(values, "__getitem__").is_some(),
            _ => false,
        };
        let row: Vec<PyVal> = match values {
            PyVal::Tuple(items) => items.clone(),
            other => vec![other.clone()],
        };
        let mut row = row.into_iter();
        let mut out = String::new();
        let mut by_name = false;
        for piece in pieces {
            let one = match piece {
                PercentPiece::Text(text) => {
                    out.push_str(&text);
                    continue;
                }
                PercentPiece::Value(one) => one,
            };
            self.consume_fuel(1)?;
            let few = "not enough arguments for format string";
            let mut star = |vm: &Self, amount: Option<Amount>| match amount {
                None => Ok(None),
                Some(Amount::Is(n)) => Ok(Some(n as i64)),
                Some(Amount::Star) => match row.next() {
                    Some(value) => match value.as_int() {
                        Some(n) if n.unsigned_abs() as usize <= MAX_STR_LEN => Ok(Some(n)),
                        Some(_) => Err(vm.runtime_err("OverflowError", "width too big")),
                        None => Err(vm.type_err("* wants int")),
                    },
                    None => Err(vm.type_err(few)),
                },
            };
            let width = star(self, one.width)?.unwrap_or(0);
            let precision = star(self, one.precision)?.map(|n| n.max(0) as usize);
            let value = match &one.key {
                Some(key) => {
                    if !mapping {
                        return Err(self.type_err("format requires a mapping"));
                    }
                    by_name = true;
                    self.get_item(values, &PyVal::text(key), host.as_deref_mut())?
                }
                None => row.next().ok_or_else(|| self.type_err(few))?,
            };
            let value = self.number_for(one.kind, value, host.as_deref_mut())?;
            let mut one = one;
            one.left |= width < 0;
            let width = width.unsigned_abs() as usize;
            let digits = precision
                .filter(|_| !matches!(one.kind, 's' | 'r' | 'a' | 'c'))
                .unwrap_or(0);
            if width.max(digits) > MAX_STR_LEN {
                return Err(self.too_long(width.max(digits)));
            }
            out.push_str(&self.percent_one(
                &mut one,
                width,
                precision,
                value,
                host.as_deref_mut(),
            )?);
            if out.len() > MAX_STR_LEN {
                return Err(self.too_long(out.len()));
            }
        }
        if row.next().is_some() && !by_name && !mapping {
            return Err(self.type_err("not all arguments converted during string formatting"));
        }
        Ok(out)
    }

    /// An object as the number that `%d` or `%f` wants, if it can be one.
    fn number_for(&mut self, kind: char, value: PyVal, mut host: Host) -> Res {
        let ways: &[&str] = match kind {
            'd' | 'i' | 'u' => &["__int__", "__index__"],
            'x' | 'X' | 'o' | 'c' => &["__index__"],
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' => &["__float__", "__index__"],
            _ => return Ok(value),
        };
        if self.num(&value).is_none() {
            for way in ways {
                let args = Vec::new();
                if let Some(number) = self.call_special(&value, way, args, host.as_deref_mut())? {
                    return Ok(number);
                }
            }
        }
        Ok(value)
    }

    fn percent_one(
        &mut self,
        one: &mut Percent,
        width: usize,
        precision: Option<usize>,
        value: PyVal,
        host: Host,
    ) -> Res<String> {
        let kind = one.kind;
        let of = self.type_name(&value);
        let number = self.num(&value);
        let (neg, prefix, body) = match kind {
            's' | 'r' | 'a' => {
                let mut text = self.text_of(&value, kind != 's', host)?;
                if kind == 'a' {
                    text = ascii(&text);
                }
                if let Some(most) = precision {
                    text = text.chars().take(most).collect();
                }
                one.zero = false;
                return Ok(format::percent_pad(one, width, "", &text));
            }
            'c' => {
                let letter = match (&value, number) {
                    (PyVal::Str(text), _) if text.chars().count() == 1 => text.clone(),
                    (PyVal::Str(text), _) => {
                        let len = text.chars().count();
                        let why = format!(
                            "%c requires an int or a unicode character, not a string of length {len}"
                        );
                        return Err(self.type_err(why));
                    }
                    (_, Some(Num::Int(n))) => {
                        let letter = u32::try_from(n).ok().and_then(char::from_u32);
                        let why = "%c arg not in range(0x110000)";
                        letter
                            .ok_or_else(|| self.runtime_err("OverflowError", why))?
                            .to_string()
                    }
                    (_, Some(Num::Big(_))) => {
                        let why = "%c arg not in range(0x110000)";
                        return Err(self.runtime_err("OverflowError", why));
                    }
                    _ => {
                        let why = format!("%c requires an int or a unicode character, not {of}");
                        return Err(self.type_err(why));
                    }
                };
                one.zero = false;
                return Ok(format::percent_pad(one, width, "", &letter));
            }
            'd' | 'i' | 'u' | 'x' | 'X' | 'o' => {
                let whole = match number {
                    Some(Num::Float(x)) if matches!(kind, 'd' | 'i' | 'u') => {
                        let n = self.whole_of(x)?;
                        self.num(&n).as_ref().and_then(Num::big)
                    }
                    Some(Num::Float(_)) | None => None,
                    Some(n) => n.big(),
                };
                let Some(n) = whole else {
                    let what = match kind {
                        'd' | 'i' | 'u' => "a real number is required",
                        _ => "an integer is required",
                    };
                    return Err(self.type_err(format!("%{kind} format: {what}, not {of}")));
                };
                let (radix, prefix) = match kind {
                    'x' => (16, "0x"),
                    'X' => (16, "0X"),
                    'o' => (8, "0o"),
                    _ => (10, ""),
                };
                let mut digits = self.digits(&n, radix)?;
                if let Some(least) = precision {
                    digits = "0".repeat(least.saturating_sub(digits.len())) + &digits;
                }
                if kind == 'X' {
                    digits.make_ascii_uppercase();
                }
                (n.is_negative(), if one.alt { prefix } else { "" }, digits)
            }
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' => {
                let Some(n) = number else {
                    return Err(self.type_err(format!("must be real number, not {of}")));
                };
                let x = self.float_of(&n)?;
                if precision.is_some_and(|digits| digits > format::MOST_DIGITS) {
                    return Err(self.runtime_err("MemoryError", format::TOO_LONG));
                }
                let neg = x.is_sign_negative() && !x.is_nan();
                (neg, "", format::percent_float(x, one, precision))
            }
            other => {
                let shown = if (' '..='~').contains(&other) {
                    other
                } else {
                    '?'
                };
                let why = format!(
                    "unsupported format character '{shown}' ({:#x}) at index {}",
                    other as u32, one.at
                );
                return Err(self.value_err(why));
            }
        };
        let sign = match (neg, one.sign) {
            (true, _) => "-",
            (_, Some('+')) => "+",
            (_, Some(_)) => " ",
            _ => "",
        };
        Ok(format::percent_pad(
            one,
            width,
            &format!("{sign}{prefix}"),
            &body,
        ))
    }

    /// The digits of a whole number, of which a person can ask for so many.
    pub(crate) fn digits(&mut self, n: &BigInt, radix: u32) -> Res<String> {
        const MOST: u64 = 4300;
        if n.bits() > 64 {
            self.consume_fuel(n.parts() as u64 * n.parts() as u64 / 256)?;
        }
        let digits = n.digits(radix);
        if radix == 10 && digits.len() as u64 > MOST {
            return Err(self.too_many_digits());
        }
        Ok(digits)
    }

    pub(crate) fn too_many_digits(&self) -> PyError {
        self.value_err(
            "Exceeds the limit (4300 digits) for integer string conversion; use \
             sys.set_int_max_str_digits() to increase the limit",
        )
    }
}
