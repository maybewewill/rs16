//! Whole numbers that do not fit into 64 bits, up to [`MAX_BITS`].

use std::cmp::Ordering;

/// The most bits of a number: `2 ** 10 ** 9` would fill the memory of the server.
pub const MAX_BITS: u64 = 65_536;

/// A number of any size: its amount in parts of 32 bits, the lowest first and no zeros at the end.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct BigInt {
    neg: bool,
    mag: Vec<u32>,
}

fn trim(mag: &mut Vec<u32>) {
    while mag.last() == Some(&0) {
        mag.pop();
    }
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    let by_len = a.len().cmp(&b.len());
    by_len.then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(long.len() + 1);
    let mut carry = 0u64;
    for (i, x) in long.iter().enumerate() {
        let sum = u64::from(*x) + u64::from(short.get(i).copied().unwrap_or(0)) + carry;
        out.push(sum as u32);
        carry = sum >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

/// `a - b`, where `a` is not smaller.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, x) in a.iter().enumerate() {
        let mut diff = i64::from(*x) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
        borrow = i64::from(diff < 0);
        if diff < 0 {
            diff += 1 << 32;
        }
        out.push(diff as u32);
    }
    trim(&mut out);
    out
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, y) in b.iter().enumerate() {
            let sum = u64::from(*x) * u64::from(*y) + u64::from(out[i + j]) + carry;
            out[i + j] = sum as u32;
            carry = sum >> 32;
        }
        out[i + b.len()] = carry as u32;
    }
    trim(&mut out);
    out
}

fn div_small(a: &[u32], by: u32) -> (Vec<u32>, u32) {
    let mut out = vec![0u32; a.len()];
    let mut rest = 0u64;
    for i in (0..a.len()).rev() {
        let part = (rest << 32) | u64::from(a[i]);
        out[i] = (part / u64::from(by)) as u32;
        rest = part % u64::from(by);
    }
    trim(&mut out);
    (out, rest as u32)
}

fn shl_mag(a: &[u32], by: u64) -> Vec<u32> {
    if a.is_empty() {
        return Vec::new();
    }
    let (words, bits) = ((by / 32) as usize, (by % 32) as u32);
    let mut out = vec![0u32; words];
    let mut carry = 0u32;
    for x in a {
        out.push(if bits == 0 { *x } else { (x << bits) | carry });
        carry = if bits == 0 { 0 } else { x >> (32 - bits) };
    }
    out.push(carry);
    trim(&mut out);
    out
}

fn shr_mag(a: &[u32], by: u64) -> Vec<u32> {
    let (words, bits) = ((by / 32) as usize, (by % 32) as u32);
    let Some(rest) = a.get(words..) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(rest.len());
    for (i, x) in rest.iter().enumerate() {
        let high = rest.get(i + 1).copied().unwrap_or(0);
        out.push(if bits == 0 {
            *x
        } else {
            (x >> bits) | (high << (32 - bits))
        });
    }
    trim(&mut out);
    out
}

/// Knuth's algorithm D.
fn div_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if let [by] = b {
        let (q, r) = div_small(a, *by);
        return (q, if r == 0 { Vec::new() } else { vec![r] });
    }
    let shift = u64::from(b[b.len() - 1].leading_zeros());
    let b = shl_mag(b, shift);
    let mut a = shl_mag(a, shift);
    a.push(0);
    let n = b.len();
    if a.len() < n + 1 {
        a.resize(n + 1, 0);
    }
    let m = a.len() - n;
    let mut q = vec![0u32; m];
    let (top, next) = (u64::from(b[n - 1]), u64::from(b[n - 2]));
    for j in (0..m).rev() {
        let high = (u64::from(a.get(j + n).copied().unwrap_or(0)) << 32) | u64::from(a[j + n - 1]);
        let (mut guess, mut rest) = (high / top, high % top);
        while guess >> 32 != 0 || guess * next > ((rest << 32) | u64::from(a[j + n - 2])) {
            guess -= 1;
            rest += top;
            if rest >> 32 != 0 {
                break;
            }
        }
        let (mut borrow, mut carry) = (0i64, 0u64);
        for i in 0..n {
            let product = guess * u64::from(b[i]) + carry;
            carry = product >> 32;
            let diff = i64::from(a[i + j]) - borrow - (product & 0xffff_ffff) as i64;
            a[i + j] = diff as u32;
            borrow = i64::from(diff < 0);
        }
        let last = a.get(j + n).copied().unwrap_or(0);
        let diff = i64::from(last) - borrow - carry as i64;
        if let Some(place) = a.get_mut(j + n) {
            *place = diff as u32;
        }
        if diff < 0 {
            guess -= 1;
            let mut carry = 0u64;
            for i in 0..n {
                let sum = u64::from(a[i + j]) + u64::from(b[i]) + carry;
                a[i + j] = sum as u32;
                carry = sum >> 32;
            }
            if let Some(place) = a.get_mut(j + n) {
                *place = (u64::from(*place) + carry) as u32;
            }
        }
        q[j] = guess as u32;
    }
    trim(&mut q);
    a.truncate(n);
    trim(&mut a);
    (q, shr_mag(&a, shift))
}

impl BigInt {
    fn new(neg: bool, mut mag: Vec<u32>) -> Self {
        trim(&mut mag);
        Self {
            neg: neg && !mag.is_empty(),
            mag,
        }
    }

    pub fn from_i64(n: i64) -> Self {
        Self::from_i128(n.into())
    }

    pub fn from_i128(n: i128) -> Self {
        let mut rest = n.unsigned_abs();
        let mut mag = Vec::new();
        while rest > 0 {
            mag.push(rest as u32);
            rest >>= 32;
        }
        Self { neg: n < 0, mag }
    }

    pub fn to_i64(&self) -> Option<i64> {
        if self.mag.len() > 2 {
            return None;
        }
        let low = self
            .mag
            .iter()
            .rev()
            .fold(0i128, |n, x| (n << 32) | i128::from(*x));
        i64::try_from(if self.neg { -low } else { low }).ok()
    }

    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.neg
    }

    /// How many parts of 32 bits it has.
    pub fn parts(&self) -> usize {
        self.mag.len()
    }

    pub fn bits(&self) -> u64 {
        let top = self.mag.last().map_or(0, |x| 32 - x.leading_zeros());
        (self.mag.len().saturating_sub(1) * 32) as u64 + u64::from(top)
    }

    pub fn count_ones(&self) -> u64 {
        self.mag.iter().map(|x| u64::from(x.count_ones())).sum()
    }

    /// The number without a fraction; `None` for what is no number.
    pub fn from_f64(x: f64) -> Option<Self> {
        if !x.is_finite() {
            return None;
        }
        let bits = x.trunc().abs().to_bits();
        let exp = (bits >> 52) as i64 - 1075;
        let part = (bits & ((1 << 52) - 1)) | (1 << 52);
        if exp < -52 {
            return Some(Self::default());
        }
        let whole = Self::from_i128(part.into());
        let mag = if exp >= 0 {
            shl_mag(&whole.mag, exp as u64)
        } else {
            shr_mag(&whole.mag, -exp as u64)
        };
        Some(Self::new(x < 0.0, mag))
    }

    /// The nearest float; `None` when there is none so large.
    pub fn to_f64(&self) -> Option<f64> {
        let bits = self.bits();
        if bits > 1024 {
            return None;
        }
        let value = if bits <= 64 {
            let low = self
                .mag
                .iter()
                .rev()
                .fold(0u64, |n, x| (n << 32) | u64::from(*x));
            low as f64
        } else {
            // The highest 64 bits; the lowest of them stands for all that are left out.
            let shift = bits - 64;
            let top = shr_mag(&self.mag, shift);
            let mut high = (u64::from(top[1]) << 32) | u64::from(top[0]);
            if shl_mag(&top, shift) != self.mag {
                high |= 1;
            }
            high as f64 * 2f64.powi(shift as i32)
        };
        if value.is_infinite() {
            return None;
        }
        Some(if self.neg { -value } else { value })
    }

    /// Digits without a sign.
    pub fn parse(digits: &str, radix: u32) -> Option<Self> {
        if radix.is_power_of_two() {
            return Self::parse_bits(digits, radix);
        }
        let mut mag: Vec<u32> = Vec::new();
        for c in digits.chars() {
            let mut carry = u64::from(c.to_digit(radix)?);
            for x in &mut mag {
                let sum = u64::from(*x) * u64::from(radix) + carry;
                *x = sum as u32;
                carry = sum >> 32;
            }
            if carry > 0 {
                mag.push(carry as u32);
            }
            if mag.len() as u64 > MAX_BITS / 32 {
                return None;
            }
        }
        (!digits.is_empty()).then(|| Self::new(false, mag))
    }

    /// The same where each digit is some bits of its own.
    fn parse_bits(digits: &str, radix: u32) -> Option<Self> {
        let width = radix.trailing_zeros();
        let digits = match digits.trim_start_matches('0') {
            "" if digits.is_empty() => return None,
            rest => rest,
        };
        if digits.len() as u64 * u64::from(width) > MAX_BITS + u64::from(width) {
            return None;
        }
        let (mut mag, mut part, mut bits) = (Vec::new(), 0u64, 0);
        for c in digits.chars().rev() {
            part |= u64::from(c.to_digit(radix)?) << bits;
            bits += width;
            if bits >= 32 {
                mag.push(part as u32);
                part >>= 32;
                bits -= 32;
            }
        }
        mag.push(part as u32);
        let n = Self::new(false, mag);
        (n.bits() <= MAX_BITS).then_some(n)
    }

    /// The number with these parts, the lowest first.
    pub fn from_parts(parts: Vec<u32>) -> Self {
        Self::new(false, parts)
    }

    /// What is left of its amount when it is divided by a number below `2 ** 63`.
    pub fn rest_by(&self, by: u64) -> u64 {
        let by = u128::from(by);
        let step = |rest: u128, part: &u32| ((rest << 32) | u128::from(*part)) % by;
        self.mag.iter().rev().fold(0, step) as u64
    }

    /// Its digits, without the sign.
    pub fn digits(&self, radix: u32) -> String {
        if self.mag.is_empty() {
            return "0".to_string();
        }
        if radix.is_power_of_two() {
            let width = u64::from(radix.trailing_zeros());
            let digit = |at: u64| {
                let from = at * width;
                let (part, bit) = ((from / 32) as usize, from % 32);
                let next = self.mag.get(part + 1).copied().unwrap_or(0);
                let pair = u64::from(self.mag[part]) | u64::from(next) << 32;
                let value = (pair >> bit) as u32 & (radix - 1);
                char::from_digit(value, radix).unwrap_or('0')
            };
            return (0..self.bits().div_ceil(width)).rev().map(digit).collect();
        }
        let (mut chunk, mut len) = (radix, 1);
        while let Some(more) = chunk.checked_mul(radix) {
            chunk = more;
            len += 1;
        }
        let mut rest = self.mag.clone();
        let mut out: Vec<u8> = Vec::new();
        while !rest.is_empty() {
            let (next, mut part) = div_small(&rest, chunk);
            rest = next;
            for _ in 0..len {
                if rest.is_empty() && part == 0 {
                    break;
                }
                out.push(char::from_digit(part % radix, radix).unwrap_or('0') as u8);
                part /= radix;
            }
        }
        out.iter().rev().map(|b| char::from(*b)).collect()
    }

    pub fn neg(&self) -> Self {
        Self::new(!self.neg, self.mag.clone())
    }

    pub fn abs(&self) -> Self {
        Self::new(false, self.mag.clone())
    }

    pub fn add(&self, other: &Self) -> Self {
        if self.neg == other.neg {
            return Self::new(self.neg, add_mag(&self.mag, &other.mag));
        }
        match cmp_mag(&self.mag, &other.mag) {
            Ordering::Less => Self::new(other.neg, sub_mag(&other.mag, &self.mag)),
            _ => Self::new(self.neg, sub_mag(&self.mag, &other.mag)),
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Self) -> Self {
        Self::new(self.neg != other.neg, mul_mag(&self.mag, &other.mag))
    }

    /// As `//` and `%`: rounded down. `None` for a division by zero.
    pub fn div_rem(&self, by: &Self) -> Option<(Self, Self)> {
        if by.is_zero() {
            return None;
        }
        let (q, r) = div_mag(&self.mag, &by.mag);
        let q = Self::new(self.neg != by.neg, q);
        let r = Self::new(self.neg, r);
        if !r.is_zero() && r.neg != by.neg {
            return Some((q.sub(&Self::from_i64(1)), r.add(by)));
        }
        Some((q, r))
    }

    pub fn shl(&self, by: u64) -> Self {
        Self::new(self.neg, shl_mag(&self.mag, by))
    }

    /// Rounded down, as `>>`.
    pub fn shr(&self, by: u64) -> Self {
        let out = Self::new(self.neg, shr_mag(&self.mag, by));
        if self.neg && shl_mag(&out.mag, by) != self.mag {
            return out.sub(&Self::from_i64(1));
        }
        out
    }

    /// Two's complement in `len` parts.
    fn twos(&self, len: usize) -> Vec<u32> {
        let mut out = self.mag.clone();
        out.resize(len, 0);
        if self.neg {
            let mut carry = true;
            for x in &mut out {
                let (next, over) = (!*x).overflowing_add(u32::from(carry));
                *x = next;
                carry = over;
            }
        }
        out
    }

    pub fn bitwise(&self, other: &Self, op: impl Fn(u32, u32) -> u32) -> Self {
        let len = self.mag.len().max(other.mag.len()) + 1;
        let (a, b) = (self.twos(len), other.twos(len));
        let mut out: Vec<u32> = a.iter().zip(&b).map(|(x, y)| op(*x, *y)).collect();
        let neg = out[len - 1] >> 31 == 1;
        if neg {
            let mut carry = true;
            for x in &mut out {
                let (next, over) = (!*x).overflowing_add(u32::from(carry));
                *x = next;
                carry = over;
            }
        }
        Self::new(neg, out)
    }

    /// The whole part of the square root.
    pub fn isqrt(&self) -> Self {
        if self.is_zero() {
            return Self::default();
        }
        let mut x = Self::from_i64(1).shl(self.bits().div_ceil(2));
        loop {
            let q = Self::new(false, div_mag(&self.mag, &x.mag).0);
            let next = x.add(&q).shr(1);
            if next.cmp(&x) != Ordering::Less {
                return x;
            }
            x = next;
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.neg, other.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &other.mag),
            (true, true) => cmp_mag(&other.mag, &self.mag),
        }
    }
}

impl std::fmt::Display for BigInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.neg {
            f.write_str("-")?;
        }
        f.write_str(&self.digits(10))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digits by dividing over and over.
    fn slowly(n: &BigInt, radix: u32) -> String {
        let (by, mut rest, mut out) = (BigInt::from_i64(radix.into()), n.abs(), Vec::new());
        while !rest.is_zero() {
            let (next, digit) = rest.div_rem(&by).unwrap();
            assert_eq!(digit.to_i64().unwrap() as u64, rest.rest_by(radix.into()));
            out.push(char::from_digit(digit.to_i64().unwrap() as u32, radix).unwrap());
            rest = next;
        }
        match out.is_empty() {
            true => "0".to_string(),
            false => out.iter().rev().collect(),
        }
    }

    #[test]
    fn digits_of_some_bits_each_are_those_of_the_division() {
        let mut n = BigInt::from_i64(0x1234_5678_9abc_def1);
        let mut all = vec![BigInt::default(), BigInt::from_i64(1), BigInt::from_i64(-8)];
        for by in [1, 5, 31, 32, 33, 64, 200] {
            all.push(BigInt::from_i64(1).shl(by));
            n = n.mul(&n).add(&BigInt::from_i64(by as i64));
            all.push(n.clone());
        }
        for n in &all {
            for radix in [2, 4, 8, 16, 32] {
                let digits = n.digits(radix);
                assert_eq!(digits, slowly(n, radix));
                assert_eq!(BigInt::parse(&digits, radix), Some(n.abs()));
                assert_eq!(BigInt::parse(&format!("000{digits}"), radix), Some(n.abs()));
            }
        }
        assert_eq!(BigInt::parse("", 16), None);
        assert_eq!(BigInt::parse("12", 2), None);
        let most = MAX_BITS as usize / 4;
        let largest = BigInt::parse(&"f".repeat(most), 16).unwrap();
        assert_eq!(largest.bits(), MAX_BITS);
        assert_eq!(BigInt::parse(&"f".repeat(most + 1), 16), None);
    }
}
