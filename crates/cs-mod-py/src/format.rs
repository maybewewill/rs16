//! The format language of `format()`, f-strings, `str.format` and `%`, as CPython has it.

use crate::bigint::BigInt;
use crate::vm::MAX_STR_LEN;

/// The most digits of a float after its point.
pub const MOST_DIGITS: usize = 65_535;

/// The error of a text that would be too long; the interpreter makes a MemoryError of it.
pub const TOO_LONG: &str = "the text is longer than the most a text can have";

/// `[[fill]align][sign]["z"]["#"]["0"][width][grouping]["." precision][type]`
#[derive(Debug, Clone, Default)]
pub struct Spec {
    pub fill: Option<char>,
    pub align: Option<char>,
    pub sign: Option<char>,
    /// `z`: no minus in front of a zero.
    pub plain_zero: bool,
    pub alt: bool,
    /// The `0` in front of the width.
    pub zero: bool,
    pub width: usize,
    pub grouping: Option<char>,
    pub precision: Option<usize>,
    pub kind: Option<char>,
}

fn number(chars: &[char], at: &mut usize) -> Result<Option<usize>, String> {
    let start = *at;
    let mut value = 0usize;
    while let Some(digit) = chars.get(*at).and_then(|c| c.to_digit(10)) {
        value = value.saturating_mul(10).saturating_add(digit as usize);
        *at += 1;
    }
    if value > i64::MAX as usize {
        return Err("Too many decimal digits in format string".to_string());
    }
    Ok((*at > start).then_some(value))
}

impl Spec {
    /// `of` is the type of the value, for the error.
    pub fn parse(text: &str, of: &str) -> Result<Self, String> {
        let wrong = || format!("Invalid format specifier '{text}' for object of type '{of}'");
        let chars: Vec<char> = text.chars().collect();
        let is_align = |c: Option<&char>| matches!(c, Some('<' | '>' | '=' | '^'));
        let mut spec = Self::default();
        let mut at = 0;
        if is_align(chars.get(1)) {
            (spec.fill, spec.align) = (Some(chars[0]), Some(chars[1]));
            at = 2;
        } else if is_align(chars.first()) {
            spec.align = Some(chars[0]);
            at = 1;
        }
        if let Some(sign @ ('+' | '-' | ' ')) = chars.get(at) {
            spec.sign = Some(*sign);
            at += 1;
        }
        if chars.get(at) == Some(&'z') {
            spec.plain_zero = true;
            at += 1;
        }
        if chars.get(at) == Some(&'#') {
            spec.alt = true;
            at += 1;
        }
        if chars.get(at) == Some(&'0') {
            spec.zero = true;
            at += 1;
        }
        spec.width = number(&chars, &mut at)?.unwrap_or(0);
        if spec.width > MAX_STR_LEN {
            return Err(TOO_LONG.to_string());
        }
        if let Some(sep @ (',' | '_')) = chars.get(at) {
            spec.grouping = Some(*sep);
            at += 1;
            if let Some(more @ (',' | '_')) = chars.get(at) {
                return Err(match more == sep {
                    true => format!("Cannot specify '{sep}' with '{sep}'."),
                    false => "Cannot specify both ',' and '_'.".to_string(),
                });
            }
        }
        if chars.get(at) == Some(&'.') {
            at += 1;
            let digits = number(&chars, &mut at)?;
            spec.precision = Some(digits.ok_or("Format specifier missing precision")?);
        }
        if let Some(kind) = chars.get(at) {
            spec.kind = Some(*kind);
            at += 1;
        }
        if at < chars.len() {
            return Err(wrong());
        }
        if let (Some(sep), Some(kind)) = (spec.grouping, spec.kind) {
            let fine = match kind {
                'd' | 'e' | 'f' | 'g' | 'E' | 'G' | 'F' | '%' => true,
                'b' | 'o' | 'x' | 'X' => sep == '_',
                _ => false,
            };
            if !fine {
                return Err(format!("Cannot specify '{sep}' with '{kind}'."));
            }
        }
        Ok(spec)
    }

    fn unknown(&self, of: &str) -> String {
        let kind = self.kind.unwrap_or(' ');
        format!("Unknown format code '{kind}' for object of type '{of}'")
    }

    /// Puts `body` with what stands before it (sign and prefix) into the width.
    fn pad(&self, before: &str, body: &str, align: char) -> String {
        let len = before.chars().count() + body.chars().count();
        let missing = self.width.saturating_sub(len);
        let fill = self.fill.unwrap_or(if self.zero { '0' } else { ' ' });
        let many = |n: usize| std::iter::repeat_n(fill, n).collect::<String>();
        match self.align.unwrap_or(align) {
            '<' => format!("{before}{body}{}", many(missing)),
            '^' => {
                let left = missing / 2;
                format!("{}{before}{body}{}", many(left), many(missing - left))
            }
            '=' => format!("{before}{}{body}", many(missing)),
            _ => format!("{}{before}{body}", many(missing)),
        }
    }

    /// A number: its sign, a prefix as `0x`, the digits before the point and the rest.
    fn number(&self, neg: bool, prefix: &str, whole: &str, rest: &str) -> String {
        let sign = match (neg, self.sign) {
            (true, _) => "-",
            (false, Some('+')) => "+",
            (false, Some(' ')) => " ",
            _ => "",
        };
        let before = format!("{sign}{prefix}");
        let align = self.align.unwrap_or(if self.zero { '=' } else { '>' });
        let Some(sep) = self.grouping.filter(|_| !whole.is_empty()) else {
            return self.pad(&before, &format!("{whole}{rest}"), align);
        };
        let every = match self.kind {
            Some('b' | 'o' | 'x' | 'X') => 4,
            _ => 3,
        };
        // Zeros that fill the width belong to the groups.
        let fill = self.fill.unwrap_or(if self.zero { '0' } else { ' ' });
        let mut digits = whole.len();
        if align == '=' && fill == '0' {
            let room = self
                .width
                .saturating_sub(before.len() + rest.chars().count());
            while digits + (digits - 1) / every < room {
                digits += 1;
            }
        }
        let padded = format!("{whole:0>digits$}");
        let mut grouped = String::with_capacity(digits + digits / every);
        for (i, c) in padded.chars().enumerate() {
            if i > 0 && (digits - i).is_multiple_of(every) {
                grouped.push(sep);
            }
            grouped.push(c);
        }
        self.pad(&before, &format!("{grouped}{rest}"), align)
    }
}

pub fn format_str(text: &str, spec: &str) -> Result<String, String> {
    let spec = Spec::parse(spec, "str")?;
    if !matches!(spec.kind, None | Some('s')) {
        return Err(spec.unknown("str"));
    }
    if let Some(sep) = spec.grouping {
        return Err(format!("Cannot specify '{sep}' with 's'."));
    }
    if let Some(sign) = spec.sign {
        return Err(match sign {
            ' ' => "Space not allowed in string format specifier".to_string(),
            _ => "Sign not allowed in string format specifier".to_string(),
        });
    }
    if spec.plain_zero {
        let why = "Negative zero coercion (z) not allowed in string format specifier";
        return Err(why.to_string());
    }
    if spec.alt {
        return Err("Alternate form (#) not allowed in string format specifier".to_string());
    }
    if spec.align == Some('=') {
        return Err("'=' alignment not allowed in string format specifier".to_string());
    }
    match spec.precision {
        Some(most) => Ok(spec.pad("", &text.chars().take(most).collect::<String>(), '<')),
        None => Ok(spec.pad("", text, '<')),
    }
}

pub fn format_int(n: &BigInt, spec: &str, of: &str) -> Result<String, String> {
    let spec = Spec::parse(spec, of)?;
    if matches!(
        spec.kind,
        None | Some('d' | 'n' | 'b' | 'o' | 'x' | 'X' | 'c')
    ) {
        if spec.precision.is_some() {
            return Err("Precision not allowed in integer format specifier".to_string());
        }
        if spec.plain_zero {
            let why = "Negative zero coercion (z) not allowed in integer format specifier";
            return Err(why.to_string());
        }
    }
    let radix = match spec.kind {
        None | Some('d' | 'n') => 10,
        Some('b') => 2,
        Some('o') => 8,
        Some('x' | 'X') => 16,
        Some('c') => {
            if spec.sign.is_some() {
                return Err("Sign not allowed with integer format specifier 'c'".to_string());
            }
            if spec.alt {
                let why = "Alternate form (#) not allowed with integer format specifier 'c'";
                return Err(why.to_string());
            }
            let n = n
                .to_i64()
                .ok_or("Python int too large to convert to C long")?;
            let code = u32::try_from(n).ok();
            let letter = code.and_then(char::from_u32);
            let letter = letter.ok_or("%c arg not in range(0x110000)")?;
            return Ok(spec.pad("", &letter.to_string(), '>'));
        }
        Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%') => {
            let x = n.to_f64().ok_or("int too large to convert to float")?;
            return float_with(x, &spec, of);
        }
        _ => return Err(spec.unknown(of)),
    };
    let mut digits = n.digits(radix);
    let mut prefix = match (spec.alt, radix) {
        (true, 2) => "0b",
        (true, 8) => "0o",
        (true, 16) => "0x",
        _ => "",
    }
    .to_string();
    if spec.kind == Some('X') {
        digits.make_ascii_uppercase();
        prefix.make_ascii_uppercase();
    }
    Ok(spec.number(n.is_negative(), &prefix, &digits, ""))
}

pub fn format_float(x: f64, spec: &str) -> Result<String, String> {
    let spec = Spec::parse(spec, "float")?;
    float_with(x, &spec, "float")
}

/// `1.5e10` of Rust in the letters of C: `1.5e+10`.
fn with_exponent(x: f64, precision: usize, alt: bool) -> String {
    let text = format!("{x:.precision$e}");
    let (digits, exp) = text.split_once('e').unwrap_or((&text, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let point = if alt && !digits.contains('.') {
        "."
    } else {
        ""
    };
    let sign = if exp < 0 { '-' } else { '+' };
    format!("{digits}{point}e{sign}{:02}", exp.abs())
}

/// As `%g`: `precision` digits in all, without zeros at the end. `fraction`: a float without a
/// type, which keeps a digit behind the point.
fn general(x: f64, precision: usize, alt: bool, fraction: bool) -> String {
    let precision = precision.max(1);
    let shorter = |text: &str| match alt || !text.contains('.') {
        true => text.to_string(),
        false => text.trim_end_matches('0').trim_end_matches('.').to_string(),
    };
    let text = format!("{x:.*e}", precision - 1);
    let (digits, exp) = text.split_once('e').unwrap_or((&text, "0"));
    let exp: i64 = if x == 0.0 {
        0
    } else {
        exp.parse().unwrap_or(0)
    };
    // Without a type the last digit before the point needs one more.
    let limit = precision as i64 - i64::from(fraction);
    if exp < -4 || exp >= limit.max(i64::from(!fraction)) {
        let point = if alt && !digits.contains('.') {
            "."
        } else {
            ""
        };
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{}{point}e{sign}{:02}", shorter(digits), exp.abs());
    }
    let after = (precision as i64 - 1 - exp).max(0) as usize;
    let mut out = shorter(&format!("{x:.after$}"));
    if alt && !out.contains('.') {
        out.push('.');
    }
    if fraction && !out.contains('.') {
        out.push_str(".0");
    }
    out
}

fn float_with(x: f64, spec: &Spec, of: &str) -> Result<String, String> {
    let mut x = x;
    let amount = x.abs();
    let precision = spec.precision.unwrap_or(6);
    if precision > MOST_DIGITS {
        let too_big = precision > i32::MAX as usize;
        return Err(if too_big {
            "precision too big"
        } else {
            TOO_LONG
        }
        .to_string());
    }
    let mut body = if !x.is_finite() {
        if !matches!(
            spec.kind,
            None | Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'n' | '%')
        ) {
            return Err(spec.unknown(of));
        }
        let name = if x.is_nan() { "nan" } else { "inf" };
        name.to_string() + if spec.kind == Some('%') { "%" } else { "" }
    } else {
        match spec.kind {
            Some('f' | 'F') => {
                let point = if spec.alt && precision == 0 { "." } else { "" };
                format!("{amount:.precision$}{point}")
            }
            Some('%') => {
                let point = if spec.alt && precision == 0 { "." } else { "" };
                format!("{:.precision$}{point}%", amount * 100.0)
            }
            Some('e' | 'E') => with_exponent(amount, precision, spec.alt),
            Some('g' | 'G' | 'n') => general(amount, precision, spec.alt, false),
            None => match spec.precision {
                Some(precision) => general(amount, precision, spec.alt, true),
                None => match float_repr(amount) {
                    text if spec.alt && !text.contains('.') => text.replacen('e', ".e", 1),
                    text => text,
                },
            },
            _ => return Err(spec.unknown(of)),
        }
    };
    if matches!(spec.kind, Some('E' | 'F' | 'G')) {
        body.make_ascii_uppercase();
    }
    if spec.plain_zero && x.is_finite() && !body.contains(|c: char| ('1'..='9').contains(&c)) {
        x = 0.0;
    }
    let neg = x.is_sign_negative() && !x.is_nan();
    let whole = body.bytes().take_while(u8::is_ascii_digit).count();
    let (whole, rest) = body.split_at(whole);
    Ok(spec.number(neg, "", whole, rest))
}

/// The shortest digits that give the same float again.
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    if (1e-4..1e16).contains(&x.abs()) {
        let text = format!("{x}");
        return if text.contains('.') {
            text
        } else {
            text + ".0"
        };
    }
    let text = format!("{x:e}");
    let (digits, exp) = text.split_once('e').unwrap_or((&text, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let sign = if exp < 0 { '-' } else { '+' };
    format!("{digits}e{sign}{:02}", exp.abs())
}

/// `round(x, digits)`.
pub fn round_to(x: f64, digits: i64) -> f64 {
    if !x.is_finite() || digits > 323 {
        return x;
    }
    if digits >= 0 {
        let digits = digits as usize;
        return format!("{x:.digits$}").parse().unwrap_or(x);
    }
    if digits < -308 {
        return 0.0f64.copysign(x);
    }
    let by = 10f64.powi(-digits as i32);
    (x / by).round_ties_even() * by
}

/// A piece of the text that `str.format` fills in.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    /// What stands between `{` and `}`: the field, the letter after `!`, and the format, in which
    /// there may be more fields.
    Field {
        name: String,
        conversion: Option<char>,
        spec: String,
    },
}

pub fn pieces(text: &str) -> Result<Vec<Piece>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut at = 0;
    while let Some(c) = chars.get(at) {
        at += 1;
        match c {
            '{' if chars.get(at) == Some(&'{') => {
                plain.push('{');
                at += 1;
            }
            '}' if chars.get(at) == Some(&'}') => {
                plain.push('}');
                at += 1;
            }
            '}' => return Err("Single '}' encountered in format string".to_string()),
            '{' => {
                if at >= chars.len() {
                    return Err("Single '{' encountered in format string".to_string());
                }
                let start = at;
                let (mut depth, mut end) = (1, None);
                while let Some(c) = chars.get(at) {
                    match c {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        end = Some(at);
                        break;
                    }
                    at += 1;
                }
                let end = end.ok_or("expected '}' before end of string")?;
                at = end + 1;
                if !plain.is_empty() {
                    out.push(Piece::Text(std::mem::take(&mut plain)));
                }
                out.push(field(&chars[start..end])?);
            }
            c => plain.push(*c),
        }
    }
    if !plain.is_empty() {
        out.push(Piece::Text(plain));
    }
    Ok(out)
}

fn field(chars: &[char]) -> Result<Piece, String> {
    let mut brackets = false;
    let end = chars.iter().position(|c| {
        match c {
            '[' => brackets = true,
            ']' => brackets = false,
            _ => {}
        }
        !brackets && matches!(c, ':' | '!')
    });
    let end = end.unwrap_or(chars.len());
    let name = chars[..end].iter().collect();
    let mut rest = &chars[end..];
    let mut conversion = None;
    if let Some(after) = rest.strip_prefix(&['!']) {
        let Some((letter, after)) = after.split_first() else {
            return Err("end of string while looking for conversion specifier".to_string());
        };
        conversion = Some(*letter);
        if !matches!(after.first(), None | Some(':')) {
            return Err("expected ':' after conversion specifier".to_string());
        }
        rest = after;
    }
    let spec = rest.strip_prefix(&[':']).unwrap_or(rest).iter().collect();
    Ok(Piece::Field {
        name,
        conversion,
        spec,
    })
}

/// A step from a field's first name to its value: `a.b[0]`.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Attr(String),
    Item(String),
}

/// The first name of a field, and the steps after it.
pub fn steps(name: &str) -> Result<(String, Vec<Step>), String> {
    let end = name.find(['.', '[']).unwrap_or(name.len());
    let (first, mut rest) = name.split_at(end);
    let mut out = Vec::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            if end == 0 {
                return Err("Empty attribute in format string".to_string());
            }
            out.push(Step::Attr(after[..end].to_string()));
            rest = &after[end..];
        } else if let Some(after) = rest.strip_prefix('[') {
            let end = after.find(']').ok_or("Missing ']' in format string")?;
            if end == 0 {
                return Err("Empty attribute in format string".to_string());
            }
            out.push(Step::Item(after[..end].to_string()));
            rest = &after[end + 1..];
        } else {
            return Err("Only '.' or '[' may follow ']' in format field specifier".to_string());
        }
    }
    Ok((first.to_string(), out))
}

/// `%[(key)][flags][width][.precision]type`; a star takes the number from the values.
#[derive(Debug, Clone, Default)]
pub struct Percent {
    pub key: Option<String>,
    pub left: bool,
    pub zero: bool,
    pub alt: bool,
    pub sign: Option<char>,
    pub width: Option<Amount>,
    pub precision: Option<Amount>,
    pub kind: char,
    /// Where the letter of the type is, for the error.
    pub at: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Amount {
    Is(usize),
    Star,
}

pub enum PercentPiece {
    Text(String),
    Value(Percent),
}

pub fn percent_pieces(text: &str) -> Result<Vec<PercentPiece>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut at = 0;
    while let Some(c) = chars.get(at) {
        at += 1;
        if *c != '%' {
            plain.push(*c);
            continue;
        }
        let mut one = Percent::default();
        if chars.get(at) == Some(&'(') {
            let start = at + 1;
            let mut depth = 1;
            at += 1;
            while depth > 0 {
                match chars.get(at) {
                    Some('(') => depth += 1,
                    Some(')') => depth -= 1,
                    Some(_) => {}
                    None => return Err("incomplete format key".to_string()),
                }
                at += 1;
            }
            one.key = Some(chars[start..at - 1].iter().collect());
        }
        while let Some(flag) = chars.get(at) {
            match flag {
                '-' => one.left = true,
                '+' => one.sign = Some('+'),
                ' ' => one.sign = one.sign.or(Some(' ')),
                '#' => one.alt = true,
                '0' => one.zero = true,
                _ => break,
            }
            at += 1;
        }
        let amount = |at: &mut usize| -> Result<Option<Amount>, String> {
            if chars.get(*at) == Some(&'*') {
                *at += 1;
                return Ok(Some(Amount::Star));
            }
            let value = number(&chars, at).map_err(|_| "width too big")?;
            Ok(value.map(Amount::Is))
        };
        one.width = amount(&mut at)?;
        if chars.get(at) == Some(&'.') {
            at += 1;
            one.precision = Some(amount(&mut at)?.unwrap_or(Amount::Is(0)));
        }
        while matches!(chars.get(at), Some('h' | 'l' | 'L')) {
            at += 1;
        }
        one.kind = *chars.get(at).ok_or("incomplete format")?;
        one.at = at;
        at += 1;
        if one.kind == '%' {
            plain.push('%');
            continue;
        }
        if !plain.is_empty() {
            out.push(PercentPiece::Text(std::mem::take(&mut plain)));
        }
        out.push(PercentPiece::Value(one));
    }
    if !plain.is_empty() {
        out.push(PercentPiece::Text(plain));
    }
    Ok(out)
}

/// The text of one value in its width.
pub fn percent_pad(one: &Percent, width: usize, before: &str, body: &str) -> String {
    let len = before.chars().count() + body.chars().count();
    let missing = width.saturating_sub(len);
    let blank = " ".repeat(missing);
    match (one.left, one.zero) {
        (true, _) => format!("{before}{body}{blank}"),
        (_, true) => format!("{before}{}{body}", "0".repeat(missing)),
        _ => format!("{blank}{before}{body}"),
    }
}

/// The digits of a float for `%e`, `%f` and `%g`, without the sign.
pub fn percent_float(x: f64, one: &Percent, precision: Option<usize>) -> String {
    let precision = precision.unwrap_or(6).min(MOST_DIGITS);
    let amount = x.abs();
    let mut body = if x.is_nan() {
        "nan".to_string()
    } else if x.is_infinite() {
        "inf".to_string()
    } else {
        match one.kind.to_ascii_lowercase() {
            'e' => with_exponent(amount, precision, one.alt),
            'g' => general(amount, precision, one.alt, false),
            _ => {
                let point = if one.alt && precision == 0 { "." } else { "" };
                format!("{amount:.precision$}{point}")
            }
        }
    };
    if one.kind.is_ascii_uppercase() {
        body.make_ascii_uppercase();
    }
    body
}
