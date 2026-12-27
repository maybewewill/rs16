//! Numbers: whole ones of any size and floats.

use std::cmp::Ordering;

use crate::ast::BinOp;
use crate::bigint::{BigInt, MAX_BITS};
use crate::error::PyError;
use crate::value::{HeapObj, Inner, PyInstance, PyVal};
use crate::vm::{PyVm, Res};

#[derive(Debug, Clone)]
pub(crate) enum Num {
    Int(i64),
    Big(BigInt),
    Float(f64),
}

impl Num {
    pub(crate) fn big(&self) -> Option<BigInt> {
        match self {
            Self::Int(n) => Some(BigInt::from_i64(*n)),
            Self::Big(n) => Some(n.clone()),
            Self::Float(_) => None,
        }
    }

    pub(crate) fn float(&self) -> Option<f64> {
        match self {
            Self::Int(n) => Some(*n as f64),
            Self::Big(n) => n.to_f64(),
            Self::Float(x) => Some(*x),
        }
    }

    /// `None` if one of them is not a number (`nan`).
    pub(crate) fn order(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => Some(a.cmp(b)),
            (Self::Float(a), Self::Float(b)) => a.partial_cmp(b),
            (Self::Float(a), b) => b.with_float(*a).map(Ordering::reverse),
            (a, Self::Float(b)) => a.with_float(*b),
            (a, b) => Some(a.big()?.cmp(&b.big()?)),
        }
    }

    /// A whole number and a float, without rounding either.
    fn with_float(&self, x: f64) -> Option<Ordering> {
        if x.is_nan() {
            return None;
        }
        if x.is_infinite() {
            return Some(if x > 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        if let Self::Int(n) = self
            && n.unsigned_abs() < 1 << 53
        {
            return (*n as f64).partial_cmp(&x);
        }
        let whole = BigInt::from_f64(x)?;
        let by_whole = self.big()?.cmp(&whole);
        Some(by_whole.then_with(|| match x.fract() {
            rest if rest > 0.0 => Ordering::Less,
            rest if rest < 0.0 => Ordering::Greater,
            _ => Ordering::Equal,
        }))
    }
}

/// `a % b` of floats, with the sign of `b`.
fn modulo(a: f64, b: f64) -> f64 {
    let rest = a % b;
    match rest {
        0.0 => 0f64.copysign(b),
        rest if (rest < 0.0) != (b < 0.0) => rest + b,
        rest => rest,
    }
}

fn floor_div(a: f64, b: f64) -> f64 {
    let mut rest = a % b;
    let mut div = (a - rest) / b;
    if rest != 0.0 && (rest < 0.0) != (b < 0.0) {
        rest += b;
        div -= 1.0;
    }
    let _ = rest;
    if div == 0.0 {
        return 0f64.copysign(a / b);
    }
    let floor = div.floor();
    if div - floor > 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// The float nearest to `a / b`.
fn true_div(a: &BigInt, b: &BigInt) -> Option<f64> {
    if a.is_zero() {
        return Some(if b.is_negative() { -0.0 } else { 0.0 });
    }
    let neg = a.is_negative() != b.is_negative();
    let (a, b) = (a.abs(), b.abs());
    let shift = 66 - (a.bits() as i64 - b.bits() as i64);
    let (n, d) = match shift >= 0 {
        true => (a.shl(shift as u64), b),
        false => (a, b.shl(-shift as u64)),
    };
    let (mut q, r) = n.div_rem(&d)?;
    if !r.is_zero() {
        // The rest only matters for the rounding.
        q = q.bitwise(&BigInt::from_i64(1), |a, b| a | b);
    }
    let mut value = q.to_f64()?;
    let mut left = -shift;
    while left != 0 {
        let part = left.clamp(-1000, 1000);
        value *= 2f64.powi(part as i32);
        left -= part;
    }
    if value.is_infinite() {
        return None;
    }
    Some(if neg { -value } else { value })
}

impl PyVm {
    pub(crate) fn num(&self, value: &PyVal) -> Option<Num> {
        match value {
            PyVal::Int(n) => Some(Num::Int(*n)),
            PyVal::Bool(b) => Some(Num::Int(i64::from(*b))),
            PyVal::Float(x) => Some(Num::Float(*x)),
            PyVal::Handle(id) => match self.heap.get(*id)? {
                HeapObj::BigInt(n) => Some(Num::Big(n.clone())),
                HeapObj::Instance(PyInstance {
                    inner: Inner::Value(inner),
                    ..
                }) => self.num(inner),
                _ => None,
            },
            _ => None,
        }
    }

    /// A whole number as a value.
    pub(crate) fn new_int(&mut self, n: BigInt) -> Res {
        if let Some(n) = n.to_i64() {
            return Ok(PyVal::Int(n));
        }
        if n.bits() > MAX_BITS {
            return Err(self.too_big());
        }
        self.consume_fuel(1 + n.parts() as u64 / 64)?;
        self.new_obj(HeapObj::BigInt(n))
    }

    pub(crate) fn too_big(&self) -> PyError {
        let why = format!("a whole number may have at most {MAX_BITS} bits here");
        self.runtime_err("OverflowError", why)
    }

    fn no_zero(&self) -> PyError {
        self.runtime_err("ZeroDivisionError", "division by zero")
    }

    fn too_large(&self) -> PyError {
        self.runtime_err("OverflowError", "int too large to convert to float")
    }

    pub(crate) fn float_of(&self, n: &Num) -> Res<f64> {
        n.float().ok_or_else(|| self.too_large())
    }

    /// `None` if there is no such operation for these numbers.
    pub(crate) fn arithmetic(&mut self, op: BinOp, a: &Num, b: &Num) -> Res<Option<PyVal>> {
        if let (Num::Float(_), _) | (_, Num::Float(_)) = (a, b) {
            let (a, b) = (self.float_of(a)?, self.float_of(b)?);
            return self.with_floats(op, a, b);
        }
        if let (Num::Int(x), Num::Int(y)) = (a, b)
            && let Some(value) = small(op, *x, *y)
        {
            return Ok(Some(PyVal::Int(value)));
        }
        let (Some(x), Some(y)) = (a.big(), b.big()) else {
            return Ok(None);
        };
        let work = (x.parts() as u64).saturating_mul(y.parts() as u64) / 512;
        Ok(Some(match op {
            BinOp::Add => self.new_int(x.add(&y))?,
            BinOp::Sub => self.new_int(x.sub(&y))?,
            BinOp::Mul => {
                if x.bits() + y.bits() > MAX_BITS + 1 {
                    return Err(self.too_big());
                }
                self.consume_fuel(work)?;
                self.new_int(x.mul(&y))?
            }
            BinOp::Div => {
                if y.is_zero() {
                    return Err(self.no_zero());
                }
                self.consume_fuel(work)?;
                match true_div(&x, &y) {
                    Some(value) => PyVal::Float(value),
                    None => {
                        let why = "integer division result too large for a float";
                        return Err(self.runtime_err("OverflowError", why));
                    }
                }
            }
            BinOp::FloorDiv | BinOp::Mod => {
                self.consume_fuel(work)?;
                let (q, r) = x.div_rem(&y).ok_or_else(|| self.no_zero())?;
                self.new_int(if op == BinOp::Mod { r } else { q })?
            }
            BinOp::Pow => return self.power(&x, &y).map(Some),
            BinOp::LShift => {
                if y.is_negative() {
                    return Err(self.value_err("negative shift count"));
                }
                let by = y.to_i64().unwrap_or(i64::MAX) as u64;
                if x.is_zero() {
                    return Ok(Some(PyVal::Int(0)));
                }
                if by > MAX_BITS || x.bits() + by > MAX_BITS {
                    return Err(self.too_big());
                }
                self.new_int(x.shl(by))?
            }
            BinOp::RShift => {
                if y.is_negative() {
                    return Err(self.value_err("negative shift count"));
                }
                let by = y.to_i64().map_or(MAX_BITS, |by| (by as u64).min(MAX_BITS));
                self.new_int(x.shr(by))?
            }
            BinOp::BitAnd => self.new_int(x.bitwise(&y, |a, b| a & b))?,
            BinOp::BitOr => self.new_int(x.bitwise(&y, |a, b| a | b))?,
            BinOp::BitXor => self.new_int(x.bitwise(&y, |a, b| a ^ b))?,
            BinOp::MatMul => return Ok(None),
        }))
    }

    fn with_floats(&mut self, op: BinOp, a: f64, b: f64) -> Res<Option<PyVal>> {
        if b == 0.0 && matches!(op, BinOp::Div | BinOp::FloorDiv | BinOp::Mod) {
            return Err(self.no_zero());
        }
        Ok(Some(PyVal::Float(match op {
            BinOp::Add => a + b,
            BinOp::Sub => a - b,
            BinOp::Mul => a * b,
            BinOp::Div => a / b,
            BinOp::FloorDiv => floor_div(a, b),
            BinOp::Mod => modulo(a, b),
            BinOp::Pow => return self.float_power(a, b).map(Some),
            _ => return Ok(None),
        })))
    }

    fn float_power(&mut self, a: f64, b: f64) -> Res {
        if a == 0.0 && b < 0.0 {
            let why = "zero to a negative power";
            return Err(self.runtime_err("ZeroDivisionError", why));
        }
        if a < 0.0 && a.is_finite() && b.is_finite() && b.fract() != 0.0 {
            let why = "a negative number to a fractional power is a complex number, \
                       which plugins do not have";
            return Err(self.value_err(why));
        }
        let value = a.powf(b);
        if value.is_infinite() && a.is_finite() && b.is_finite() {
            let args = vec![PyVal::Int(34), PyVal::text("Result too large")];
            return Err(self.err_with("OverflowError", args));
        }
        Ok(PyVal::Float(value))
    }

    fn power(&mut self, a: &BigInt, b: &BigInt) -> Res {
        if b.is_negative() {
            let floats = (a.to_f64(), b.to_f64());
            let (Some(a), Some(b)) = floats else {
                return Err(self.too_large());
            };
            return self.float_power(a, b);
        }
        // 0, 1 and -1 have a power of any size.
        if a.bits() <= 1 {
            let odd = b.bitwise(&BigInt::from_i64(1), |a, b| a & b);
            return Ok(PyVal::Int(match (a.is_zero(), a.is_negative()) {
                (true, _) => i64::from(b.is_zero()),
                (_, true) if odd.is_zero() => 1,
                (_, true) => -1,
                _ => 1,
            }));
        }
        let times = b.to_i64().unwrap_or(i64::MAX) as u64;
        // A number of n bits has at least (n - 1) * times + 1 of them after it.
        if (a.bits() - 1).saturating_mul(times) > MAX_BITS {
            return Err(self.too_big());
        }
        let parts = a.bits().saturating_mul(times) / 32 + 1;
        self.consume_fuel(parts.saturating_mul(parts) / 512)?;
        let (mut out, mut base, mut left) = (BigInt::from_i64(1), a.clone(), times);
        loop {
            if left & 1 == 1 {
                out = out.mul(&base);
            }
            left >>= 1;
            if left == 0 {
                break;
            }
            base = base.mul(&base);
        }
        self.new_int(out)
    }

    /// `pow(a, b, m)`.
    pub(crate) fn power_mod(&mut self, a: &Num, b: &Num, m: &Num) -> Res {
        let (Some(a), Some(b), Some(m)) = (a.big(), b.big(), m.big()) else {
            let why = "pow() 3rd argument not allowed unless all arguments are integers";
            return Err(self.type_err(why));
        };
        if m.is_zero() {
            return Err(self.value_err("pow() 3rd argument cannot be 0"));
        }
        let one = BigInt::from_i64(1);
        let rest = |n: &BigInt| n.div_rem(&m).map_or_else(BigInt::default, |(_, r)| r);
        let parts = m.parts() as u64;
        let (mut base, mut times) = (rest(&a), b);
        if times.is_negative() {
            // The number that gives 1 with `a`, by the algorithm of Euclid.
            let (mut r0, mut r1) = (m.abs(), base.abs());
            let (mut t0, mut t1) = (BigInt::default(), one.clone());
            while !r1.is_zero() {
                self.consume_fuel(1 + parts * parts / 512)?;
                let Some((q, r)) = r0.div_rem(&r1) else { break };
                let t = t0.sub(&q.mul(&t1));
                (r0, r1, t0, t1) = (r1, r, t1, t);
            }
            if r0 != one {
                return Err(self.value_err("base is not invertible for the given modulus"));
            }
            base = rest(&if base.is_negative() { t0.neg() } else { t0 });
            times = times.neg();
        }
        let mut out = rest(&one);
        while !times.is_zero() {
            self.consume_fuel(2 + parts * parts / 256)?;
            if !times.bitwise(&one, |a, b| a & b).is_zero() {
                out = rest(&out.mul(&base));
            }
            base = rest(&base.mul(&base));
            times = times.shr(1);
        }
        self.new_int(out)
    }

    /// A float without its fraction as a whole number.
    pub(crate) fn whole_of(&mut self, x: f64) -> Res {
        if x.is_nan() {
            return Err(self.value_err("cannot convert float NaN to integer"));
        }
        match BigInt::from_f64(x) {
            Some(n) => self.new_int(n),
            None => {
                let why = "cannot convert float infinity to integer";
                Err(self.runtime_err("OverflowError", why))
            }
        }
    }

    /// `round(x)` and `round(x, digits)`.
    pub(crate) fn rounded(&mut self, x: &Num, digits: Option<i64>) -> Res {
        match (x, digits) {
            (Num::Float(x), None) => self.whole_of(x.round_ties_even()),
            (Num::Float(x), Some(digits)) => {
                let value = crate::format::round_to(*x, digits);
                if value.is_infinite() && x.is_finite() {
                    let why = "rounded value too large to represent";
                    return Err(self.runtime_err("OverflowError", why));
                }
                Ok(PyVal::Float(value))
            }
            (n, None | Some(0..)) => self.new_int(n.big().unwrap_or_default()),
            (n, Some(digits)) => {
                let n = n.big().unwrap_or_default();
                // Nothing is left of a number with fewer digits.
                if digits.unsigned_abs() > n.bits() / 3 + 2 {
                    return Ok(PyVal::Int(0));
                }
                let mut by = BigInt::from_i64(1);
                for _ in 0..digits.unsigned_abs() {
                    self.consume_fuel(1)?;
                    by = by.mul(&BigInt::from_i64(10));
                }
                let (q, r) = n.div_rem(&by).ok_or_else(|| self.no_zero())?;
                let odd = !q.bitwise(&BigInt::from_i64(1), |a, b| a & b).is_zero();
                let up = match r.add(&r).cmp(&by) {
                    Ordering::Greater => true,
                    Ordering::Equal => odd,
                    Ordering::Less => false,
                };
                let q = if up { q.add(&BigInt::from_i64(1)) } else { q };
                self.new_int(q.mul(&by))
            }
        }
    }

    /// `int(text, radix)`.
    pub(crate) fn parse_int(&mut self, text: &str, radix: i64) -> Res {
        if radix != 0 && !(2..=36).contains(&radix) {
            return Err(self.value_err("int() base must be >= 2 and <= 36, or 0"));
        }
        self.consume_fuel(1 + text.len() as u64 / 64)?;
        let wrong = |vm: &Self| {
            let mut shown = String::new();
            crate::object::write_text(text, &mut shown);
            vm.value_err(format!(
                "invalid literal for int() with base {radix}: {shown}"
            ))
        };
        let body = text.trim();
        let (neg, body) = match body.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, body.strip_prefix('+').unwrap_or(body)),
        };
        let lower = body.get(..2).map(str::to_ascii_lowercase);
        let named = match lower.as_deref() {
            Some("0x") => 16,
            Some("0o") => 8,
            Some("0b") => 2,
            _ => 0,
        };
        let (radix_used, mut digits) = match (radix, named) {
            (0, 0) => (10, body),
            (0, n) => (n, &body[2..]),
            (r, n) if r == n => (r, &body[2..]),
            (r, _) => (r, body),
        };
        if named != 0 && digits.len() + 2 == body.len() {
            digits = digits.strip_prefix('_').unwrap_or(digits);
        }
        if digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
            return Err(wrong(self));
        }
        // Digits of other scripts are digits too.
        let plain: String = digits
            .chars()
            .filter(|c| *c != '_')
            .map(|c| {
                crate::text::digit(c)
                    .and_then(|d| char::from_digit(d, 10))
                    .unwrap_or(c)
            })
            .collect();
        if radix == 0 && named == 0 && plain.starts_with('0') && plain.contains(|c| c != '0') {
            return Err(wrong(self));
        }
        const MOST_DIGITS: usize = 4300;
        if plain.len() > MOST_DIGITS && !matches!(radix_used, 2 | 4 | 8 | 16 | 32) {
            let why = format!(
                "Exceeds the limit ({MOST_DIGITS} digits) for integer string conversion: value \
                 has {} digits; use sys.set_int_max_str_digits() to increase the limit",
                plain.len()
            );
            return Err(self.value_err(why));
        }
        if plain.len() < 18
            && let Ok(n) = i64::from_str_radix(&plain, radix_used as u32)
            && !plain.starts_with(['+', '-'])
        {
            return Ok(PyVal::Int(if neg { -n } else { n }));
        }
        if plain.is_empty() || !plain.chars().all(|c| c.is_digit(radix_used as u32)) {
            return Err(wrong(self));
        }
        let parts = plain.len() as u64 / 8;
        self.consume_fuel(parts * parts / 64)?;
        match BigInt::parse(&plain, radix_used as u32) {
            Some(n) => self.new_int(if neg { n.neg() } else { n }),
            None => Err(self.too_big()),
        }
    }

    /// `float(text)`.
    pub(crate) fn parse_float(&self, text: &str) -> Res<f64> {
        let wrong = || {
            let mut shown = String::new();
            crate::object::write_text(text, &mut shown);
            self.value_err(format!("could not convert string to float: {shown}"))
        };
        let body = text.trim();
        let apart = body.split('_');
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let mut before: Option<&str> = None;
        for part in apart {
            if let Some(before) = before
                && !(digit(before.chars().last()) && digit(part.chars().next()))
            {
                return Err(wrong());
            }
            before = Some(part);
        }
        let plain: String = body
            .chars()
            .filter(|c| *c != '_')
            .map(|c| {
                crate::text::digit(c)
                    .and_then(|d| char::from_digit(d, 10))
                    .unwrap_or(c)
            })
            .collect();
        let name = plain.trim_start_matches(['+', '-']).to_ascii_lowercase();
        let known = matches!(&name[..], "inf" | "infinity" | "nan");
        let other = name.contains(|c: char| c.is_ascii_alphabetic() && c != 'e');
        if other && !known {
            return Err(wrong());
        }
        plain.parse().map_err(|_| wrong())
    }

    /// The number of an index, a count or a width: `None` if it is no whole number.
    pub(crate) fn index_of(&self, value: &PyVal) -> Option<i64> {
        match self.num(value)? {
            Num::Int(n) => Some(n),
            // Behind the end of everything.
            Num::Big(n) => Some(if n.is_negative() { i64::MIN } else { i64::MAX }),
            Num::Float(_) => None,
        }
    }

    pub(crate) fn whole_arg(&self, value: &PyVal) -> Res<i64> {
        self.index_of(value).ok_or_else(|| {
            let of = self.type_name(value);
            self.type_err(format!("'{of}' object cannot be interpreted as an integer"))
        })
    }

    /// The same for a number that may be a float.
    pub(crate) fn float_arg(&self, value: &PyVal) -> Res<f64> {
        match self.num(value) {
            Some(n) => self.float_of(&n),
            None => {
                let of = self.type_name(value);
                Err(self.type_err(format!("must be real number, not {of}")))
            }
        }
    }
}

fn small(op: BinOp, a: i64, b: i64) -> Option<i64> {
    match op {
        BinOp::Add => a.checked_add(b),
        BinOp::Sub => a.checked_sub(b),
        BinOp::Mul => a.checked_mul(b),
        BinOp::FloorDiv if b != 0 => {
            let q = a.checked_div(b)?;
            Some(if a % b != 0 && (a < 0) != (b < 0) {
                q - 1
            } else {
                q
            })
        }
        BinOp::Mod if b != 0 => {
            let r = a.checked_rem(b)?;
            Some(if r != 0 && (r < 0) != (b < 0) {
                r + b
            } else {
                r
            })
        }
        BinOp::BitAnd => Some(a & b),
        BinOp::BitOr => Some(a | b),
        BinOp::BitXor => Some(a ^ b),
        BinOp::Pow if b >= 0 => a.checked_pow(u32::try_from(b).ok()?),
        _ => None,
    }
}
