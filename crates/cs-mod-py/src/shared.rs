//! Tuples and the keys made of them. Nobody can change them, so all who have one share it: a copy
//! costs nothing. What has to be known about all that is inside is found out once, when it is made.

use std::cmp::Ordering;
use std::ops::Deref;
use std::sync::Arc;

use crate::builtins::{hash_members, hash_row};
use crate::value::{PyKey, PyVal, Same};

/// The values of a tuple.
#[derive(Debug, Clone)]
pub struct Tuple(Arc<Row>);

#[derive(Debug)]
struct Row {
    items: Vec<PyVal>,
    bytes: usize,
    levels: usize,
    handles: bool,
}

impl Tuple {
    pub fn new(items: Vec<PyVal>) -> Self {
        let (mut bytes, mut levels, mut handles) = (24usize, 0, false);
        for item in &items {
            bytes = bytes.saturating_add(item.approx_size());
            match item {
                PyVal::Tuple(inner) => {
                    levels = levels.max(inner.levels());
                    handles |= inner.has_handles();
                }
                PyVal::Handle(_) => handles = true,
                _ => {}
            }
        }
        Self(Arc::new(Row {
            items,
            bytes,
            levels: levels + 1,
            handles,
        }))
    }

    /// The bytes of it and of all that is inside, as if nothing were shared.
    pub fn bytes(&self) -> usize {
        self.0.bytes
    }

    /// The part of the bytes for one of all who have it.
    pub fn share(&self) -> usize {
        self.0.bytes / Arc::strong_count(&self.0)
    }

    /// How many tuples are inside each other, with this one.
    pub fn levels(&self) -> usize {
        self.0.levels
    }

    /// Whether there is an object of the heap in it.
    pub fn has_handles(&self) -> bool {
        self.0.handles
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The values for a list of their own.
    pub fn into_vec(self) -> Vec<PyVal> {
        match Arc::try_unwrap(self.0) {
            Ok(row) => row.items,
            Err(row) => row.items.clone(),
        }
    }
}

impl Deref for Tuple {
    type Target = [PyVal];

    fn deref(&self) -> &[PyVal] {
        &self.0.items
    }
}

impl<'a> IntoIterator for &'a Tuple {
    type Item = &'a PyVal;
    type IntoIter = std::slice::Iter<'a, PyVal>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.items.iter()
    }
}

/// The keys in a tuple or frozenset that is a key itself.
#[derive(Debug, Clone)]
pub struct Keys(Arc<KeyRow>);

#[derive(Debug)]
struct KeyRow {
    keys: Vec<PyKey>,
    /// The places of the members of a frozenset in the order of [`PyKey::order`].
    order: Vec<u32>,
    hash: i64,
    bytes: usize,
    levels: usize,
    asks: bool,
}

impl Keys {
    fn with(keys: Vec<PyKey>, order: Vec<u32>, hash: i64) -> Self {
        let (mut bytes, mut levels, mut asks) = (24 + order.len() * 4, 0, false);
        for key in &keys {
            bytes = bytes.saturating_add(key.approx_size());
            levels = levels.max(key.levels());
            asks |= key.asks();
        }
        Self(Arc::new(KeyRow {
            keys,
            order,
            hash,
            bytes,
            levels: levels + 1,
            asks,
        }))
    }

    /// Those of a tuple.
    pub fn row(keys: Vec<PyKey>) -> Self {
        let hash = hash_row(&keys);
        Self::with(keys, Vec::new(), hash)
    }

    /// Those of a frozenset.
    pub fn members(keys: Vec<PyKey>) -> Self {
        let mut order: Vec<u32> = (0..keys.len() as u32).collect();
        order.sort_by(|a, b| keys[*a as usize].order(&keys[*b as usize]));
        let hash = hash_members(&keys);
        Self::with(keys, order, hash)
    }

    pub fn bytes(&self) -> usize {
        self.0.bytes
    }

    pub fn levels(&self) -> usize {
        self.0.levels
    }

    pub fn hash(&self) -> i64 {
        self.0.hash
    }

    /// Whether a comparison of it can need an `__eq__`.
    pub fn asks(&self) -> bool {
        self.0.asks
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn in_order(&self) -> impl Iterator<Item = &PyKey> {
        self.0.order.iter().map(|at| &self.0.keys[*at as usize])
    }

    /// Whether two frozensets have the same members.
    pub fn same_members(&self, other: &Self) -> bool {
        self.is(other)
            || self.hash() == other.hash()
                && self.len() == other.len()
                && self
                    .in_order()
                    .zip(other.in_order())
                    .all(|(a, b)| a.order(b).is_eq())
    }

    fn order(&self, other: &Self) -> Ordering {
        if self.is(other) {
            return Ordering::Equal;
        }
        let first = (self.hash(), self.len()).cmp(&(other.hash(), other.len()));
        first.then_with(|| {
            let sorted = !self.0.order.is_empty();
            let mut pairs: Box<dyn Iterator<Item = (&PyKey, &PyKey)>> = match sorted {
                true => Box::new(self.in_order().zip(other.in_order())),
                false => Box::new(self.iter().zip(other.iter())),
            };
            let differs = pairs.find_map(|(a, b)| Some(a.order(b)).filter(|o| o.is_ne()));
            differs.unwrap_or(Ordering::Equal)
        })
    }
}

impl Deref for Keys {
    type Target = [PyKey];

    fn deref(&self) -> &[PyKey] {
        &self.0.keys
    }
}

impl<'a> IntoIterator for &'a Keys {
    type Item = &'a PyKey;
    type IntoIter = std::slice::Iter<'a, PyKey>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.keys.iter()
    }
}

impl PyKey {
    /// An order of all keys, in which the same key is equal and nothing else is. What only an
    /// `__eq__` can say does not count: such objects are the same if they are one object.
    pub fn order(&self, other: &Self) -> Ordering {
        let (a, b) = (self.core(), other.core());
        let rank = |key: &Self| match key {
            Self::None => 0,
            Self::Bool(_) | Self::Int(_) | Self::Whole(_) => 1,
            Self::FloatBits(_) => 2,
            Self::Str(_) => 3,
            Self::Tuple(_) => 4,
            Self::Object(key) => match key.same {
                Same::Player(_) => 5,
                Same::Entity(_) => 6,
                Same::Object(_) => 7,
                Same::Big(_) => 8,
                Same::Bytes(_) => 9,
                Same::Frozen(_) => 10,
                Same::Hashed(_) => 11,
                Same::Value(_) => 12,
            },
        };
        let whole = |key: &Self| match key {
            Self::Bool(b) => i64::from(*b),
            Self::Int(n) | Self::Whole(n) => *n,
            _ => 0,
        };
        match (a, b) {
            (Self::FloatBits(a), Self::FloatBits(b)) => a.cmp(b),
            (Self::Str(a), Self::Str(b)) => a.cmp(b),
            (Self::Tuple(a), Self::Tuple(b)) => a.order(b),
            (Self::Object(a), Self::Object(b)) => match (&a.same, &b.same) {
                (Same::Player(a), Same::Player(b)) => a.cmp(b),
                (Same::Entity(a), Same::Entity(b)) => a.cmp(b),
                (Same::Big(a), Same::Big(b)) => a.cmp(b),
                (Same::Bytes(a), Same::Bytes(b)) => a.cmp(b),
                (Same::Frozen(a), Same::Frozen(b)) => a.order(b),
                (Same::Object(_), Same::Object(_)) | (Same::Hashed(_), Same::Hashed(_)) => {
                    a.id.cmp(&b.id)
                }
                _ => rank(self.core()).cmp(&rank(other.core())),
            },
            _ => (rank(a), whole(a)).cmp(&(rank(b), whole(b))),
        }
    }

    /// Whether only a look at all of both can tell them apart.
    pub fn is_like(&self, other: &Self) -> bool {
        match (self.core(), other.core()) {
            (Self::Str(a), Self::Str(b)) => a.len() == b.len(),
            (Self::Tuple(a), Self::Tuple(b)) => !a.is(b) && a.hash() == b.hash(),
            (Self::Object(a), Self::Object(b)) => match (&a.same, &b.same) {
                (Same::Big(a), Same::Big(b)) => a.parts() == b.parts(),
                (Same::Bytes(a), Same::Bytes(b)) => a.len() == b.len(),
                (Same::Frozen(a), Same::Frozen(b)) => !a.is(b) && a.hash() == b.hash(),
                _ => false,
            },
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bigint::BigInt;
    use crate::value::{ObjId, ObjKey};

    fn object(same: Same, id: usize) -> PyKey {
        PyKey::Object(ObjKey {
            same,
            id: ObjId(id),
        })
    }

    #[test]
    fn a_tuple_is_shared() {
        let long = PyVal::tuple(vec![PyVal::Int(1); 1000]);
        let PyVal::Tuple(all) = &long else { panic!() };
        assert_eq!((all.bytes(), all.share()), (24_024, 24_024));
        let copy = all.clone();
        assert!(copy.is(all));
        assert_eq!((copy.bytes(), copy.share()), (24_024, 12_012));
        let outer = Tuple::new(vec![long.clone(), PyVal::Handle(ObjId(3))]);
        assert_eq!((outer.bytes(), outer.levels()), (24_072, 2));
        assert!(outer.has_handles() && !all.has_handles());
    }

    #[test]
    fn the_order_of_keys_says_the_same_as_their_comparison() {
        let big = |n: i64| Arc::new(BigInt::from_i64(n).mul(&BigInt::from_i64(i64::MAX)));
        let text = |t: &str| PyKey::Str(t.to_string());
        let mut all = vec![
            PyKey::None,
            PyKey::Bool(false),
            PyKey::Bool(true),
            PyKey::Int(0),
            PyKey::Int(1),
            PyKey::Whole(1),
            PyKey::Int(-7),
            PyKey::FloatBits(1.5f64.to_bits()),
            PyKey::FloatBits(2.5f64.to_bits()),
            text(""),
            text("a"),
            text("b"),
            object(Same::Player(1), 1),
            object(Same::Player(2), 2),
            object(Same::Player(1), 3),
            object(Same::Entity(1), 4),
            object(Same::Entity(2), 5),
            object(Same::Object(ObjId(6)), 6),
            object(Same::Object(ObjId(7)), 7),
            object(Same::Big(big(3)), 8),
            object(Same::Big(big(3)), 9),
            object(Same::Big(big(-3)), 10),
            object(Same::Bytes(b"a"[..].into()), 11),
            object(Same::Bytes(b"a"[..].into()), 12),
            object(Same::Bytes(b"b"[..].into()), 13),
            object(Same::Value(Box::new(PyKey::Int(1))), 14),
            object(Same::Value(Box::new(text("a"))), 15),
        ];
        let single = all.clone();
        for (at, key) in single.iter().enumerate() {
            let next = &single[(at + 1) % single.len()];
            all.push(PyKey::Tuple(Keys::row(vec![key.clone(), next.clone()])));
            let both = [
                vec![key.clone(), next.clone()],
                vec![next.clone(), key.clone()],
            ];
            for (n, both) in both.into_iter().enumerate() {
                let same = Same::Frozen(Keys::members(both));
                all.push(object(same, 100 + at * 2 + n));
            }
        }
        for a in &all {
            for b in &all {
                assert_eq!(a.order(b).is_eq(), a == b, "{a:?} {b:?}");
                assert_eq!(a.order(b), b.order(a).reverse(), "{a:?} {b:?}");
                for c in &all {
                    if a.order(b).is_le() && b.order(c).is_le() {
                        assert!(a.order(c).is_le(), "{a:?} {b:?} {c:?}");
                    }
                }
            }
        }
    }
}
